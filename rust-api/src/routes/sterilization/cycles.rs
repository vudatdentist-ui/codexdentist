use super::instruments::resolve_sterilization_clinic;
use crate::AppState;
use crate::dates::iso_utc;
use crate::db::{
    AuditLogEntry, database_actor_id, generate_dated_code, generate_id, lock_resources_ordered,
    to_utc_primitive, write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{StatusChange, shortened_required_text, shortened_text};
use crate::permissions::ActionKey;
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use time::{OffsetDateTime, PrimitiveDateTime};
use tokio_postgres::Transaction;

pub const STERILIZATION_STATUSES: &[&str] =
    &["PREPARING", "RUNNING", "PASSED", "FAILED", "RELEASED"];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateSterilizationCycleRequest {
    pub clinic_id: Option<String>,
    #[serde(default)]
    pub instrument_ids: Vec<String>,
    pub method: String,
    pub machine_name: Option<String>,
    pub notes: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SterilizationCycleInstrumentInfo {
    pub code: String,
    pub name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SterilizationCycleInstrumentLink {
    pub instrument_id: String,
    pub instrument: SterilizationCycleInstrumentInfo,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SterilizationCycleRecord {
    pub id: String,
    pub clinic_id: String,
    pub cycle_no: String,
    pub status: String,
    pub method: String,
    pub machine_name: Option<String>,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
    pub released_at: Option<String>,
    pub notes: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub instruments: Vec<SterilizationCycleInstrumentLink>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListSterilizationCyclesResponse {
    pub cycles: Vec<SterilizationCycleRecord>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SterilizationCycleEnvelope {
    pub cycle: SterilizationCycleRecord,
}

/// GET /api/v1/sterilization/cycles
pub async fn list_sterilization_cycles(
    State(state): State<AppState>,
    auth: AuthContext,
) -> ApiResult<Json<ListSterilizationCyclesResponse>> {
    auth.require_action(ActionKey::SterilizationView)?;

    let db = state.pool.get().await?;
    let cycle_rows = db
        .query(
            r#"SELECT
                 "id", "clinicId", "cycleNo", "status", "method", "machineName",
                 "startedAt", "completedAt", "releasedAt", "notes", "createdAt", "updatedAt"
               FROM "SterilizationCycle"
               WHERE "organizationId" = $1
                 AND "clinicId" = ANY($2)
               ORDER BY "createdAt" DESC
               LIMIT 200"#,
            &[&auth.session.organization_id, &auth.accessible_clinic_ids],
        )
        .await?;

    let cycle_ids: Vec<String> = cycle_rows.iter().map(|r| r.get(0)).collect();
    let mut links_by_cycle: HashMap<String, Vec<SterilizationCycleInstrumentLink>> = HashMap::new();

    if !cycle_ids.is_empty() {
        let link_rows = db
            .query(
                r#"SELECT sci."cycleId", sci."instrumentId", si."code", si."name"
                   FROM "SterilizationCycleInstrument" sci
                   JOIN "SterilizationInstrument" si
                     ON si."id" = sci."instrumentId"
                    AND si."organizationId" = sci."organizationId"
                    AND si."clinicId" = sci."clinicId"
                   WHERE sci."organizationId" = $1
                     AND sci."cycleId" = ANY($2)
                   ORDER BY si."code" ASC, si."id" ASC"#,
                &[&auth.session.organization_id, &cycle_ids],
            )
            .await?;

        for row in link_rows {
            let cycle_id: String = row.get(0);
            links_by_cycle
                .entry(cycle_id)
                .or_default()
                .push(SterilizationCycleInstrumentLink {
                    instrument_id: row.get(1),
                    instrument: SterilizationCycleInstrumentInfo {
                        code: row.get(2),
                        name: row.get(3),
                    },
                });
        }
    }

    let mut cycles = Vec::with_capacity(cycle_rows.len());
    for row in cycle_rows {
        let id: String = row.get(0);
        let instruments = links_by_cycle.remove(&id).unwrap_or_default();
        cycles.push(map_sterilization_cycle_row(&row, instruments)?);
    }

    Ok(Json(ListSterilizationCyclesResponse { cycles }))
}

/// POST /api/v1/sterilization/cycles
pub async fn create_sterilization_cycle(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateSterilizationCycleRequest>,
) -> ApiResult<(StatusCode, Json<SterilizationCycleEnvelope>)> {
    auth.require_action(ActionKey::SterilizationCreate)?;

    let clinic_id = resolve_sterilization_clinic(&auth, payload.clinic_id.as_deref())?;
    if payload.instrument_ids.len() > 100 {
        return Err(ApiError::BadRequest(
            "At most 100 instruments may be included in a sterilization cycle.",
        ));
    }

    let mut seen = HashSet::new();
    let mut instrument_ids = Vec::new();
    for raw_id in payload.instrument_ids {
        let trimmed = raw_id.trim().to_owned();
        if !trimmed.is_empty() && seen.insert(trimmed.clone()) {
            instrument_ids.push(trimmed);
        }
    }
    if instrument_ids.is_empty() {
        return Err(ApiError::BadRequest(
            "At least one instrument is required to start a sterilization cycle.",
        ));
    }

    let method = shortened_required_text(&payload.method, 200)
        .ok_or(ApiError::BadRequest("Sterilization method is required."))?;
    let machine_name = shortened_text(payload.machine_name.as_deref(), 160);
    let notes = shortened_text(payload.notes.as_deref(), 4000);

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let now = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now);
    let cycle_id = generate_id("stzc_")?;
    let cycle_no = generate_dated_code("STZ", now)?;

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let lock_keys: Vec<String> = instrument_ids
        .iter()
        .map(|inst_id| format!("{}:{clinic_id}:{inst_id}", auth.session.organization_id))
        .collect();
    let lock_refs: Vec<(&str, &str)> = lock_keys
        .iter()
        .map(|k| ("sterilization_instrument", k.as_str()))
        .collect();
    lock_resources_ordered(&tx, &lock_refs).await?;

    let found_instruments = tx
        .query(
            r#"SELECT "id"
               FROM "SterilizationInstrument"
               WHERE "id" = ANY($1)
                 AND "organizationId" = $2
                 AND "clinicId" = $3
                 AND "status" = 'ACTIVE'"#,
            &[&instrument_ids, &auth.session.organization_id, &clinic_id],
        )
        .await?;

    if found_instruments.len() != instrument_ids.len() {
        return Err(ApiError::BadRequest(
            "One or more instruments are invalid or outside the selected clinic.",
        ));
    }

    let busy_row = tx
        .query_opt(
            r#"SELECT sci."instrumentId"
               FROM "SterilizationCycleInstrument" sci
               JOIN "SterilizationCycle" sc
                 ON sc."id" = sci."cycleId"
                AND sc."organizationId" = sci."organizationId"
                AND sc."clinicId" = sci."clinicId"
               WHERE sci."organizationId" = $1
                 AND sci."clinicId" = $2
                 AND sci."instrumentId" = ANY($3)
                 AND sc."status" IN ('PREPARING', 'RUNNING', 'PASSED')
               LIMIT 1"#,
            &[&auth.session.organization_id, &clinic_id, &instrument_ids],
        )
        .await?;

    if busy_row.is_some() {
        return Err(ApiError::Conflict(
            "One or more instruments are already assigned to an active sterilization cycle.",
        ));
    }

    tx.execute(
        r#"INSERT INTO "SterilizationCycle"
            ("id", "organizationId", "clinicId", "cycleNo", "status",
             "method", "machineName", "notes", "createdById", "createdAt", "updatedAt")
           VALUES ($1, $2, $3, $4, 'PREPARING', $5, $6, $7, $8, $9, $9)"#,
        &[
            &cycle_id,
            &auth.session.organization_id,
            &clinic_id,
            &cycle_no,
            &method,
            &machine_name,
            &notes,
            &actor_id,
            &now_p,
        ],
    )
    .await?;

    for inst_row in &found_instruments {
        let inst_id: String = inst_row.get(0);
        tx.execute(
            r#"INSERT INTO "SterilizationCycleInstrument"
                ("cycleId", "instrumentId", "organizationId", "clinicId", "includedAt")
               VALUES ($1, $2, $3, $4, $5)"#,
            &[
                &cycle_id,
                &inst_id,
                &auth.session.organization_id,
                &clinic_id,
                &now_p,
            ],
        )
        .await?;
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: "sterilization.cycle_created",
            entity_type: "SterilizationCycle",
            entity_id: Some(&cycle_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "cycleNo": cycle_no,
                "clinicId": clinic_id,
                "instrumentCount": found_instruments.len(),
            })),
        },
    )
    .await?;

    let created =
        fetch_sterilization_cycle_by_id(&tx, &cycle_id, &auth.session.organization_id).await?;
    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(SterilizationCycleEnvelope { cycle: created }),
    ))
}

/// POST /api/v1/sterilization/cycles/{cycleId}/status
pub async fn update_sterilization_cycle_status(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(cycle_id): Path<String>,
    headers: HeaderMap,
    Json(payload): Json<StatusChange>,
) -> ApiResult<Json<SterilizationCycleEnvelope>> {
    auth.require_action(ActionKey::SterilizationUpdate)?;

    let trimmed_id = cycle_id.trim().to_owned();
    let next_status = payload.status.trim().to_owned();
    if trimmed_id.is_empty() {
        return Err(ApiError::NotFound);
    }

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("sterilization_cycle", &trimmed_id)]).await?;

    let current_row = tx
        .query_opt(
            r#"SELECT "id", "clinicId", "cycleNo", "status"
               FROM "SterilizationCycle"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)
               FOR UPDATE"#,
            &[
                &trimmed_id,
                &auth.session.organization_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_id: String = current_row.get(0);
    let clinic_id: String = current_row.get(1);
    let cycle_no: String = current_row.get(2);
    let current_status: String = current_row.get(3);

    validate_sterilization_transition(&current_status, &next_status)?;

    if next_status == current_status {
        let unchanged =
            fetch_sterilization_cycle_by_id(&tx, &found_id, &auth.session.organization_id).await?;
        tx.commit().await?;
        return Ok(Json(SterilizationCycleEnvelope { cycle: unchanged }));
    }

    if next_status == "RUNNING" {
        let count_row = tx
            .query_one(
                r#"SELECT COUNT(*)::bigint
                   FROM "SterilizationCycleInstrument"
                   WHERE "cycleId" = $1
                     AND "organizationId" = $2
                     AND "clinicId" = $3"#,
                &[&found_id, &auth.session.organization_id, &clinic_id],
            )
            .await?;
        let count: i64 = count_row.get(0);
        if count <= 0 {
            return Err(ApiError::BadRequest(
                "At least one instrument is required before running a sterilization cycle.",
            ));
        }
    }

    let now_p = to_utc_primitive(OffsetDateTime::now_utc());
    let set_started = next_status == "RUNNING";
    let set_completed = matches!(next_status.as_str(), "PASSED" | "FAILED");
    let set_released = next_status == "RELEASED";

    let affected = tx
        .execute(
            r#"UPDATE "SterilizationCycle"
               SET "status" = $1,
                   "startedAt" = CASE WHEN $2 THEN $3 ELSE "startedAt" END,
                   "completedAt" = CASE WHEN $4 THEN $3 ELSE "completedAt" END,
                   "releasedAt" = CASE WHEN $5 THEN $3 ELSE "releasedAt" END,
                   "updatedAt" = $3
               WHERE "id" = $6
                 AND "organizationId" = $7
                 AND "clinicId" = $8
                 AND "status" = $9"#,
            &[
                &next_status,
                &set_started,
                &now_p,
                &set_completed,
                &set_released,
                &found_id,
                &auth.session.organization_id,
                &clinic_id,
                &current_status,
            ],
        )
        .await?;

    if affected != 1 {
        return Err(ApiError::Conflict(
            "Sterilization cycle status changed concurrently. Please retry.",
        ));
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: "sterilization.cycle_status_changed",
            entity_type: "SterilizationCycle",
            entity_id: Some(&found_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "cycleNo": cycle_no,
                "clinicId": clinic_id,
                "from": current_status,
                "to": next_status,
            })),
        },
    )
    .await?;

    let updated =
        fetch_sterilization_cycle_by_id(&tx, &found_id, &auth.session.organization_id).await?;
    tx.commit().await?;

    Ok(Json(SterilizationCycleEnvelope { cycle: updated }))
}

async fn fetch_sterilization_cycle_by_id(
    tx: &Transaction<'_>,
    cycle_id: &str,
    organization_id: &str,
) -> ApiResult<SterilizationCycleRecord> {
    let row = tx
        .query_opt(
            r#"SELECT
                 "id", "clinicId", "cycleNo", "status", "method", "machineName",
                 "startedAt", "completedAt", "releasedAt", "notes", "createdAt", "updatedAt"
               FROM "SterilizationCycle"
               WHERE "id" = $1
                 AND "organizationId" = $2
               LIMIT 1"#,
            &[&cycle_id, &organization_id],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let link_rows = tx
        .query(
            r#"SELECT sci."instrumentId", si."code", si."name"
               FROM "SterilizationCycleInstrument" sci
               JOIN "SterilizationInstrument" si
                 ON si."id" = sci."instrumentId"
                AND si."organizationId" = sci."organizationId"
                AND si."clinicId" = sci."clinicId"
               WHERE sci."cycleId" = $1
                 AND sci."organizationId" = $2
               ORDER BY si."code" ASC, si."id" ASC"#,
            &[&cycle_id, &organization_id],
        )
        .await?;

    let instruments = link_rows
        .into_iter()
        .map(|link| SterilizationCycleInstrumentLink {
            instrument_id: link.get(0),
            instrument: SterilizationCycleInstrumentInfo {
                code: link.get(1),
                name: link.get(2),
            },
        })
        .collect();

    map_sterilization_cycle_row(&row, instruments)
}

fn map_sterilization_cycle_row(
    row: &tokio_postgres::Row,
    instruments: Vec<SterilizationCycleInstrumentLink>,
) -> ApiResult<SterilizationCycleRecord> {
    let started_at = row
        .get::<_, Option<PrimitiveDateTime>>(6)
        .map(|dt| iso_utc(dt.assume_utc()));
    let completed_at = row
        .get::<_, Option<PrimitiveDateTime>>(7)
        .map(|dt| iso_utc(dt.assume_utc()));
    let released_at = row
        .get::<_, Option<PrimitiveDateTime>>(8)
        .map(|dt| iso_utc(dt.assume_utc()));
    let created_at = iso_utc(row.get::<_, PrimitiveDateTime>(10).assume_utc());
    let updated_at = iso_utc(row.get::<_, PrimitiveDateTime>(11).assume_utc());

    Ok(SterilizationCycleRecord {
        id: row.get(0),
        clinic_id: row.get(1),
        cycle_no: row.get(2),
        status: row.get(3),
        method: row.get(4),
        machine_name: row.get(5),
        started_at,
        completed_at,
        released_at,
        notes: row.get(9),
        created_at,
        updated_at,
        instruments,
    })
}

pub fn validate_sterilization_transition(from: &str, to: &str) -> ApiResult<()> {
    if !STERILIZATION_STATUSES.contains(&from) || !STERILIZATION_STATUSES.contains(&to) {
        return Err(ApiError::BadRequest("Invalid sterilization cycle status."));
    }
    if from == to {
        return Ok(());
    }
    let allowed = matches!(
        (from, to),
        ("PREPARING", "RUNNING") | ("RUNNING", "PASSED" | "FAILED") | ("PASSED", "RELEASED")
    );
    if !allowed {
        return Err(ApiError::BadRequest(
            "Invalid sterilization cycle status transition.",
        ));
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn sterilization_status_transitions_enforce_state_machine() {
        assert!(validate_sterilization_transition("PREPARING", "RUNNING").is_ok());
        assert!(validate_sterilization_transition("RUNNING", "PASSED").is_ok());
        assert!(validate_sterilization_transition("RUNNING", "FAILED").is_ok());
        assert!(validate_sterilization_transition("PASSED", "RELEASED").is_ok());
        assert!(validate_sterilization_transition("PASSED", "PASSED").is_ok());

        assert!(validate_sterilization_transition("PREPARING", "PASSED").is_err());
        assert!(validate_sterilization_transition("FAILED", "RUNNING").is_err());
        assert!(validate_sterilization_transition("RELEASED", "FAILED").is_err());
        assert!(validate_sterilization_transition("RUNNING", "BOGUS").is_err());
    }
}
