use crate::AppState;
use crate::dates::iso_utc;
use crate::db::{AuditLogEntry, database_actor_id, generate_id, to_utc_primitive, write_audit_log};
use crate::error::{ApiError, ApiResult};
use crate::input::{non_empty, shortened_required_text};
use crate::permissions::ActionKey;
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::{OffsetDateTime, PrimitiveDateTime};
use tokio_postgres::error::SqlState;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateSterilizationInstrumentRequest {
    pub clinic_id: Option<String>,
    pub code: String,
    pub name: String,
    pub category: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SterilizationInstrumentRecord {
    pub id: String,
    pub clinic_id: String,
    pub code: String,
    pub name: String,
    pub category: String,
    pub status: String,
    pub created_at: String,
    pub updated_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub busy: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListSterilizationInstrumentsResponse {
    pub instruments: Vec<SterilizationInstrumentRecord>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SterilizationInstrumentEnvelope {
    pub instrument: SterilizationInstrumentRecord,
}

/// GET /api/v1/sterilization/instruments
pub async fn list_sterilization_instruments(
    State(state): State<AppState>,
    auth: AuthContext,
) -> ApiResult<Json<ListSterilizationInstrumentsResponse>> {
    auth.require_action(ActionKey::SterilizationView)?;

    let db = state.pool.get().await?;
    let rows = db
        .query(
            r#"SELECT
                 si."id",
                 si."clinicId",
                 si."code",
                 si."name",
                 si."category",
                 si."status",
                 si."createdAt",
                 si."updatedAt",
                 EXISTS (
                   SELECT 1
                   FROM "SterilizationCycleInstrument" sci
                   JOIN "SterilizationCycle" sc
                     ON sc."id" = sci."cycleId"
                    AND sc."organizationId" = sci."organizationId"
                    AND sc."clinicId" = sci."clinicId"
                   WHERE sci."instrumentId" = si."id"
                     AND sci."organizationId" = si."organizationId"
                     AND sci."clinicId" = si."clinicId"
                     AND sc."status" IN ('PREPARING', 'RUNNING', 'PASSED')
                 ) AS "busy"
               FROM "SterilizationInstrument" si
               WHERE si."organizationId" = $1
                 AND si."clinicId" = ANY($2)
                 AND si."status" = 'ACTIVE'
               ORDER BY si."code" ASC, si."id" ASC"#,
            &[&auth.session.organization_id, &auth.accessible_clinic_ids],
        )
        .await?;

    let mut instruments = Vec::with_capacity(rows.len());
    for row in rows {
        let created_at = iso_utc(row.get::<_, PrimitiveDateTime>(6).assume_utc());
        let updated_at = iso_utc(row.get::<_, PrimitiveDateTime>(7).assume_utc());
        let busy: bool = row.get(8);
        instruments.push(SterilizationInstrumentRecord {
            id: row.get(0),
            clinic_id: row.get(1),
            code: row.get(2),
            name: row.get(3),
            category: row.get(4),
            status: row.get(5),
            created_at,
            updated_at,
            busy: Some(busy),
        });
    }

    Ok(Json(ListSterilizationInstrumentsResponse { instruments }))
}

/// POST /api/v1/sterilization/instruments
pub async fn create_sterilization_instrument(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateSterilizationInstrumentRequest>,
) -> ApiResult<(StatusCode, Json<SterilizationInstrumentEnvelope>)> {
    auth.require_action(ActionKey::SterilizationCreate)?;

    let code = shortened_required_text(&payload.code, 200)
        .ok_or(ApiError::BadRequest("Instrument code is required."))?;
    let name = shortened_required_text(&payload.name, 200)
        .ok_or(ApiError::BadRequest("Instrument name is required."))?;
    let category = shortened_required_text(&payload.category, 200)
        .ok_or(ApiError::BadRequest("Instrument category is required."))?;
    let clinic_id = resolve_sterilization_clinic(&auth, payload.clinic_id.as_deref())?;

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let now = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now);
    let instrument_id = generate_id("stzi_")?;

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let insert_res = tx
        .execute(
            r#"INSERT INTO "SterilizationInstrument"
                ("id", "organizationId", "clinicId", "code", "name",
                 "category", "status", "createdAt", "updatedAt")
               VALUES ($1, $2, $3, $4, $5, $6, 'ACTIVE', $7, $7)"#,
            &[
                &instrument_id,
                &auth.session.organization_id,
                &clinic_id,
                &code,
                &name,
                &category,
                &now_p,
            ],
        )
        .await;

    if let Err(err) = insert_res {
        if err.code() == Some(&SqlState::UNIQUE_VIOLATION) {
            return Err(ApiError::Conflict(
                "An instrument with this code already exists in this clinic.",
            ));
        }
        return Err(ApiError::from(err));
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: "sterilization.instrument_created",
            entity_type: "SterilizationInstrument",
            entity_id: Some(&instrument_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "code": code,
                "clinicId": clinic_id,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    let timestamp = iso_utc(now);
    Ok((
        StatusCode::CREATED,
        Json(SterilizationInstrumentEnvelope {
            instrument: SterilizationInstrumentRecord {
                id: instrument_id,
                clinic_id,
                code,
                name,
                category,
                status: "ACTIVE".to_owned(),
                created_at: timestamp.clone(),
                updated_at: timestamp,
                busy: None,
            },
        }),
    ))
}

pub(super) fn resolve_sterilization_clinic(
    auth: &AuthContext,
    requested_clinic_id: Option<&str>,
) -> ApiResult<String> {
    let requested = non_empty(requested_clinic_id).map(str::to_owned);
    let candidate = requested
        .or_else(|| auth.session.active_clinic_id.clone())
        .or_else(|| {
            if auth.accessible_clinic_ids.len() == 1 {
                auth.accessible_clinic_ids.first().cloned()
            } else {
                None
            }
        })
        .ok_or(ApiError::BadRequest(
            "A clinic must be selected for sterilization operations.",
        ))?;

    if !auth
        .accessible_clinic_ids
        .iter()
        .any(|allowed| allowed == &candidate)
    {
        return Err(ApiError::Forbidden);
    }

    Ok(candidate)
}
