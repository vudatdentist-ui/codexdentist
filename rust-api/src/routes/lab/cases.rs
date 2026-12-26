use crate::AppState;
use crate::dates::{iso_utc, optional_timestamp};
use crate::db::{
    AuditLogEntry, database_actor_id, generate_dated_code, generate_id, lock_resources_ordered,
    to_utc_primitive, write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{StatusChange, non_empty, shortened_required_text, shortened_text};
use crate::permissions::ActionKey;
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::{OffsetDateTime, PrimitiveDateTime};
use tokio_postgres::Transaction;

pub const LAB_STATUSES: &[&str] = &[
    "DRAFT",
    "SENT",
    "IN_PROGRESS",
    "READY",
    "DELIVERED",
    "CANCELLED",
];

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListLabCasesQuery {
    pub patient_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateLabCaseRequest {
    pub patient_id: String,
    pub treatment_service_id: Option<String>,
    pub title: String,
    pub work_type: String,
    pub laboratory_name: Option<String>,
    pub due_at: Option<String>,
    pub notes: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchLabPatientsRequest {
    pub purpose: String,
    pub query: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LabCasePatientRef {
    pub full_name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LabCaseClinicRef {
    pub name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LabCaseRecord {
    pub id: String,
    pub clinic_id: String,
    pub patient_id: String,
    pub treatment_service_id: Option<String>,
    pub case_no: String,
    pub title: String,
    pub laboratory_name: Option<String>,
    pub work_type: String,
    pub status: String,
    pub due_at: Option<String>,
    pub sent_at: Option<String>,
    pub received_at: Option<String>,
    pub notes: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub patient: LabCasePatientRef,
    pub clinic: LabCaseClinicRef,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListLabCasesResponse {
    pub cases: Vec<LabCaseRecord>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LabCaseEnvelope {
    #[serde(rename = "case")]
    pub lab_case: LabCaseRecord,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LabPatientSearchItem {
    pub id: String,
    pub full_name: String,
    pub phone: String,
    pub clinic: LabCaseClinicRef,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchLabPatientsResponse {
    pub patients: Vec<LabPatientSearchItem>,
}

/// GET /api/v1/lab/cases
pub async fn list_lab_cases(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<ListLabCasesQuery>,
) -> ApiResult<Json<ListLabCasesResponse>> {
    auth.require_action(ActionKey::LabCaseView)?;

    let patient_filter = non_empty(query.patient_id.as_deref()).map(str::to_owned);
    let db = state.pool.get().await?;

    if let Some(ref pid) = patient_filter {
        let exists = db
            .query_opt(
                r#"SELECT "id"
                   FROM "Patient"
                   WHERE "id" = $1
                     AND "organizationId" = $2
                     AND "clinicId" = ANY($3)
                   LIMIT 1"#,
                &[
                    pid,
                    &auth.session.organization_id,
                    &auth.accessible_clinic_ids,
                ],
            )
            .await?;
        if exists.is_none() {
            return Err(ApiError::NotFound);
        }
    }

    let rows = db
        .query(
            r#"SELECT
                 lc."id",
                 lc."clinicId",
                 lc."patientId",
                 lc."treatmentServiceId",
                 lc."caseNo",
                 lc."title",
                 lc."laboratoryName",
                 lc."workType",
                 lc."status",
                 lc."dueAt",
                 lc."sentAt",
                 lc."receivedAt",
                 lc."notes",
                 lc."createdAt",
                 lc."updatedAt",
                 p."fullName",
                 c."name"
               FROM "LabCase" lc
               JOIN "Patient" p ON p."id" = lc."patientId"
               JOIN "Clinic" c ON c."id" = lc."clinicId"
               WHERE lc."organizationId" = $1
                 AND lc."clinicId" = ANY($2)
                 AND ($3::text IS NULL OR lc."patientId" = $3)
               ORDER BY lc."dueAt" ASC NULLS LAST, lc."createdAt" DESC
               LIMIT 200"#,
            &[
                &auth.session.organization_id,
                &auth.accessible_clinic_ids,
                &patient_filter,
            ],
        )
        .await?;

    let mut cases = Vec::with_capacity(rows.len());
    for row in rows {
        cases.push(map_lab_case_row(&row)?);
    }

    Ok(Json(ListLabCasesResponse { cases }))
}

/// POST /api/v1/lab/cases
pub async fn create_lab_case(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateLabCaseRequest>,
) -> ApiResult<(StatusCode, Json<LabCaseEnvelope>)> {
    auth.require_action(ActionKey::LabCaseCreate)?;

    let patient_id = payload.patient_id.trim().to_owned();
    let title = shortened_required_text(&payload.title, 200)
        .ok_or(ApiError::BadRequest("Lab case title is required."))?;
    let work_type = shortened_required_text(&payload.work_type, 200)
        .ok_or(ApiError::BadRequest("Lab case workType is required."))?;
    if patient_id.is_empty() {
        return Err(ApiError::BadRequest("patientId is required."));
    }

    let treatment_service_id =
        non_empty(payload.treatment_service_id.as_deref()).map(str::to_owned);
    let laboratory_name = shortened_text(payload.laboratory_name.as_deref(), 160);
    let notes = shortened_text(payload.notes.as_deref(), 4000);
    let due_at = optional_timestamp(payload.due_at.as_deref(), "Invalid dueAt date format.")?;

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let now = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now);
    let due_at_p = due_at.map(to_utc_primitive);
    let case_id = generate_id("lab_")?;
    let case_no = generate_dated_code("LAB", now)?;

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let patient_row = tx
        .query_opt(
            r#"SELECT "id", "clinicId"
               FROM "Patient"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)
               LIMIT 1"#,
            &[
                &patient_id,
                &auth.session.organization_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_patient_id: String = patient_row.get(0);
    let patient_clinic_id: String = patient_row.get(1);

    if let Some(ref ts_id) = treatment_service_id {
        let valid_service = tx
            .query_opt(
                r#"SELECT "id"
                   FROM "TreatmentService"
                   WHERE "id" = $1
                     AND "organizationId" = $2
                     AND "clinicId" = $3
                     AND "patientId" = $4
                   LIMIT 1"#,
                &[
                    ts_id,
                    &auth.session.organization_id,
                    &patient_clinic_id,
                    &found_patient_id,
                ],
            )
            .await?;
        if valid_service.is_none() {
            return Err(ApiError::NotFound);
        }
    }

    tx.execute(
        r#"INSERT INTO "LabCase"
            ("id", "organizationId", "clinicId", "patientId", "treatmentServiceId",
             "caseNo", "title", "laboratoryName", "workType", "status",
             "dueAt", "notes", "createdById", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5,
             $6, $7, $8, $9, 'DRAFT',
             $10, $11, $12, $13, $13
           )"#,
        &[
            &case_id,
            &auth.session.organization_id,
            &patient_clinic_id,
            &found_patient_id,
            &treatment_service_id,
            &case_no,
            &title,
            &laboratory_name,
            &work_type,
            &due_at_p,
            &notes,
            &actor_id,
            &now_p,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: "lab.case_created",
            entity_type: "LabCase",
            entity_id: Some(&case_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "caseNo": case_no,
                "patientId": found_patient_id,
                "clinicId": patient_clinic_id,
            })),
        },
    )
    .await?;

    let created_row = fetch_lab_case_by_id(&tx, &case_id, &auth.session.organization_id).await?;
    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(LabCaseEnvelope {
            lab_case: created_row,
        }),
    ))
}

/// POST /api/v1/lab/cases/{caseId}/status
pub async fn update_lab_case_status(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(case_id): Path<String>,
    headers: HeaderMap,
    Json(payload): Json<StatusChange>,
) -> ApiResult<Json<LabCaseEnvelope>> {
    auth.require_action(ActionKey::LabCaseUpdate)?;

    let trimmed_id = case_id.trim().to_owned();
    let next_status = payload.status.trim().to_owned();
    if trimmed_id.is_empty() {
        return Err(ApiError::NotFound);
    }

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("lab_case", &trimmed_id)]).await?;

    let current_row = tx
        .query_opt(
            r#"SELECT "id", "status", "caseNo", "patientId", "clinicId"
               FROM "LabCase"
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
    let current_status: String = current_row.get(1);
    let case_no: String = current_row.get(2);
    let patient_id: String = current_row.get(3);
    let clinic_id: String = current_row.get(4);

    validate_lab_transition(&current_status, &next_status)?;

    if next_status == current_status {
        let unchanged = fetch_lab_case_by_id(&tx, &found_id, &auth.session.organization_id).await?;
        tx.commit().await?;
        return Ok(Json(LabCaseEnvelope {
            lab_case: unchanged,
        }));
    }

    let now_p = to_utc_primitive(OffsetDateTime::now_utc());
    let set_sent = next_status == "SENT";
    let set_received = next_status == "READY";

    let affected = tx
        .execute(
            r#"UPDATE "LabCase"
               SET "status" = $1,
                   "sentAt" = CASE WHEN $2 THEN $3 ELSE "sentAt" END,
                   "receivedAt" = CASE WHEN $4 THEN $3 ELSE "receivedAt" END,
                   "updatedAt" = $3
               WHERE "id" = $5
                 AND "organizationId" = $6
                 AND "clinicId" = $7
                 AND "status" = $8"#,
            &[
                &next_status,
                &set_sent,
                &now_p,
                &set_received,
                &found_id,
                &auth.session.organization_id,
                &clinic_id,
                &current_status,
            ],
        )
        .await?;

    if affected != 1 {
        return Err(ApiError::Conflict(
            "Lab case status changed concurrently. Please retry.",
        ));
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: "lab.case_status_changed",
            entity_type: "LabCase",
            entity_id: Some(&found_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "caseNo": case_no,
                "patientId": patient_id,
                "clinicId": clinic_id,
                "from": current_status,
                "to": next_status,
            })),
        },
    )
    .await?;

    let updated = fetch_lab_case_by_id(&tx, &found_id, &auth.session.organization_id).await?;
    tx.commit().await?;

    Ok(Json(LabCaseEnvelope { lab_case: updated }))
}

/// POST /api/v1/lab/patients
pub async fn search_lab_patients(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(payload): Json<SearchLabPatientsRequest>,
) -> ApiResult<Json<SearchLabPatientsResponse>> {
    auth.require_action(ActionKey::LabCaseCreate)?;

    if payload.purpose != "lab" {
        return Err(ApiError::BadRequest("Invalid patient lookup purpose."));
    }

    let trimmed: String = payload.query.trim().chars().take(120).collect();
    let pattern = if trimmed.is_empty() {
        None
    } else {
        Some(format!("%{}%", escape_like_pattern(&trimmed)))
    };

    let db = state.pool.get().await?;
    let rows = db
        .query(
            r#"SELECT p."id", p."fullName", p."phone", c."name"
               FROM "Patient" p
               JOIN "Clinic" c ON c."id" = p."clinicId"
               WHERE p."organizationId" = $1
                 AND p."clinicId" = ANY($2)
                 AND (
                   $3::text IS NULL
                   OR p."fullName" ILIKE $3 ESCAPE '\'
                   OR p."phone" LIKE $3 ESCAPE '\'
                 )
               ORDER BY p."fullName" ASC, p."id" ASC
               LIMIT 50"#,
            &[
                &auth.session.organization_id,
                &auth.accessible_clinic_ids,
                &pattern,
            ],
        )
        .await?;

    let patients = rows
        .into_iter()
        .map(|row| LabPatientSearchItem {
            id: row.get(0),
            full_name: row.get(1),
            phone: row.get(2),
            clinic: LabCaseClinicRef { name: row.get(3) },
        })
        .collect();

    Ok(Json(SearchLabPatientsResponse { patients }))
}

async fn fetch_lab_case_by_id(
    tx: &Transaction<'_>,
    case_id: &str,
    organization_id: &str,
) -> ApiResult<LabCaseRecord> {
    let row = tx
        .query_opt(
            r#"SELECT
                 lc."id",
                 lc."clinicId",
                 lc."patientId",
                 lc."treatmentServiceId",
                 lc."caseNo",
                 lc."title",
                 lc."laboratoryName",
                 lc."workType",
                 lc."status",
                 lc."dueAt",
                 lc."sentAt",
                 lc."receivedAt",
                 lc."notes",
                 lc."createdAt",
                 lc."updatedAt",
                 p."fullName",
                 c."name"
               FROM "LabCase" lc
               JOIN "Patient" p ON p."id" = lc."patientId"
               JOIN "Clinic" c ON c."id" = lc."clinicId"
               WHERE lc."id" = $1
                 AND lc."organizationId" = $2
               LIMIT 1"#,
            &[&case_id, &organization_id],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    map_lab_case_row(&row)
}

fn map_lab_case_row(row: &tokio_postgres::Row) -> ApiResult<LabCaseRecord> {
    let due_at = row
        .get::<_, Option<PrimitiveDateTime>>(9)
        .map(|dt| iso_utc(dt.assume_utc()));
    let sent_at = row
        .get::<_, Option<PrimitiveDateTime>>(10)
        .map(|dt| iso_utc(dt.assume_utc()));
    let received_at = row
        .get::<_, Option<PrimitiveDateTime>>(11)
        .map(|dt| iso_utc(dt.assume_utc()));
    let created_at = iso_utc(row.get::<_, PrimitiveDateTime>(13).assume_utc());
    let updated_at = iso_utc(row.get::<_, PrimitiveDateTime>(14).assume_utc());

    Ok(LabCaseRecord {
        id: row.get(0),
        clinic_id: row.get(1),
        patient_id: row.get(2),
        treatment_service_id: row.get(3),
        case_no: row.get(4),
        title: row.get(5),
        laboratory_name: row.get(6),
        work_type: row.get(7),
        status: row.get(8),
        due_at,
        sent_at,
        received_at,
        notes: row.get(12),
        created_at,
        updated_at,
        patient: LabCasePatientRef {
            full_name: row.get(15),
        },
        clinic: LabCaseClinicRef { name: row.get(16) },
    })
}

pub fn validate_lab_transition(from: &str, to: &str) -> ApiResult<()> {
    if !LAB_STATUSES.contains(&from) || !LAB_STATUSES.contains(&to) {
        return Err(ApiError::BadRequest("Invalid lab case status."));
    }
    if from == to {
        return Ok(());
    }
    let allowed = matches!(
        (from, to),
        ("DRAFT", "SENT" | "CANCELLED")
            | ("SENT", "IN_PROGRESS" | "CANCELLED")
            | ("IN_PROGRESS", "READY" | "CANCELLED")
            | ("READY", "DELIVERED" | "CANCELLED")
    );
    if !allowed {
        return Err(ApiError::BadRequest("Invalid lab case status transition."));
    }
    Ok(())
}

fn escape_like_pattern(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' | '%' | '_' => {
                out.push('\\');
                out.push(ch);
            }
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn lab_status_transitions_enforce_state_machine() {
        assert!(validate_lab_transition("DRAFT", "SENT").is_ok());
        assert!(validate_lab_transition("DRAFT", "DRAFT").is_ok());
        assert!(validate_lab_transition("SENT", "IN_PROGRESS").is_ok());
        assert!(validate_lab_transition("IN_PROGRESS", "READY").is_ok());
        assert!(validate_lab_transition("READY", "DELIVERED").is_ok());
        assert!(validate_lab_transition("READY", "CANCELLED").is_ok());

        assert!(validate_lab_transition("DRAFT", "DELIVERED").is_err());
        assert!(validate_lab_transition("DELIVERED", "CANCELLED").is_err());
        assert!(validate_lab_transition("CANCELLED", "SENT").is_err());
        assert!(validate_lab_transition("DRAFT", "UNKNOWN").is_err());
    }
}
