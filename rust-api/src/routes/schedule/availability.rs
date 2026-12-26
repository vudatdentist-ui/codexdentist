use crate::AppState;
use crate::db::{
    AuditLogEntry, database_actor_id, lock_resources_ordered, to_utc_primitive, write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{MAX_ID_LEN, optional_text, required_text};
use crate::permissions::{ActionKey, ViewKey};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::OffsetDateTime;
use tokio_postgres::IsolationLevel;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateChairOperationalStatusRequest {
    pub chair_id: String,
    #[serde(alias = "status")]
    pub operational_status: String,
    pub appointment_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProviderOperationalStatusRequest {
    pub provider_id: String,
    #[serde(alias = "status")]
    pub operational_status: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationalStatusResponse {
    pub ok: bool,
    pub id: String,
    pub operational_status: &'static str,
}

pub async fn update_chair_operational_status(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateChairOperationalStatusRequest>,
) -> ApiResult<Json<OperationalStatusResponse>> {
    auth.require_view(ViewKey::Schedule)?;
    auth.require_action(ActionKey::AppointmentUpdate)?;

    let chair_id = required_text(&payload.chair_id, MAX_ID_LEN, "Chair ID is required.")?;
    let operational_status = parse_operational_status(&payload.operational_status)?;
    let appointment_id = optional_text(
        payload.appointment_id.as_deref(),
        MAX_ID_LEN,
        "Input field exceeds maximum length.",
    )?;

    let org_id = &auth.session.organization_id;
    let accessible_clinics = &auth.accessible_clinic_ids;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::ReadCommitted)
        .start()
        .await?;

    let chair_lock = format!("{org_id}:{chair_id}");
    lock_resources_ordered(&tx, &[("appointment_chair", chair_lock.as_str())]).await?;

    let row = tx
        .query_opt(
            r#"SELECT chr."clinicId"
               FROM "Chair" chr
               JOIN "Clinic" c ON c."id" = chr."clinicId"
               WHERE chr."id" = $1
                 AND c."organizationId" = $2
                 AND chr."clinicId" = ANY($3)
               FOR UPDATE OF chr"#,
            &[&chair_id, org_id, accessible_clinics],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let clinic_id: String = row.get(0);

    tx.execute(
        r#"UPDATE "Chair"
           SET "operationalStatus" = $1,
               "operationalStatusUpdatedAt" = $2
           WHERE "id" = $3
             AND "clinicId" = $4"#,
        &[&operational_status, &now_p, &chair_id, &clinic_id],
    )
    .await?;

    if operational_status == "READY"
        && let Some(ref appt_id) = appointment_id
    {
        tx.execute(
            r#"UPDATE "Appointment"
               SET "chairId" = NULL,
                   "updatedAt" = $1
               WHERE "id" = $2
                 AND "chairId" = $3
                 AND "clinicId" = $4"#,
            &[&now_p, appt_id, &chair_id, &clinic_id],
        )
        .await?;
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: database_actor_id(&auth.session.user_id),
            action: "chair.operational_status_updated",
            entity_type: "Chair",
            entity_id: Some(&chair_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "status": operational_status,
                "clinicId": clinic_id,
                "appointmentId": appointment_id,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(OperationalStatusResponse {
        ok: true,
        id: chair_id,
        operational_status,
    }))
}

pub async fn update_provider_operational_status(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateProviderOperationalStatusRequest>,
) -> ApiResult<Json<OperationalStatusResponse>> {
    auth.require_view(ViewKey::Schedule)?;
    auth.require_action(ActionKey::AppointmentUpdate)?;

    let provider_id = required_text(&payload.provider_id, MAX_ID_LEN, "Provider ID is required.")?;
    let operational_status = parse_operational_status(&payload.operational_status)?;

    let org_id = &auth.session.organization_id;
    let accessible_clinics = &auth.accessible_clinic_ids;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::ReadCommitted)
        .start()
        .await?;

    let provider_lock = format!("{org_id}:{provider_id}");
    lock_resources_ordered(&tx, &[("appointment_provider", provider_lock.as_str())]).await?;

    let provider = tx
        .query_opt(
            r#"SELECT u."id"
               FROM "User" u
               WHERE u."id" = $1
                 AND u."organizationId" = $2
                 AND u."active" = true
                 AND EXISTS (
                     SELECT 1
                     FROM "UserClinic" uc
                     WHERE uc."userId" = u."id"
                       AND uc."clinicId" = ANY($3)
                 )
                 AND (
                     u."role" IN (
                         'DENTIST'::"UserRole",
                         'HYGIENIST'::"UserRole",
                         'CLINIC_MANAGER'::"UserRole"
                     )
                     OR EXISTS (
                         SELECT 1
                         FROM "UserRoleAssignment" ura
                         WHERE ura."userId" = u."id"
                           AND ura."organizationId" = $2
                           AND ura."active" = true
                           AND ura."role" IN (
                               'DENTIST'::"UserRole",
                               'HYGIENIST'::"UserRole",
                               'CLINIC_MANAGER'::"UserRole"
                           )
                           AND (ura."clinicId" IS NULL OR ura."clinicId" = ANY($3))
                     )
                 )
               FOR UPDATE OF u"#,
            &[&provider_id, org_id, accessible_clinics],
        )
        .await?;

    if provider.is_none() {
        return Err(ApiError::NotFound);
    }

    tx.execute(
        r#"UPDATE "User"
           SET "operationalStatus" = $1,
               "operationalStatusUpdatedAt" = $2,
               "updatedAt" = $2
           WHERE "id" = $3
             AND "organizationId" = $4"#,
        &[&operational_status, &now_p, &provider_id, org_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: database_actor_id(&auth.session.user_id),
            action: "user.operational_status_updated",
            entity_type: "User",
            entity_id: Some(&provider_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "status": operational_status,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(OperationalStatusResponse {
        ok: true,
        id: provider_id,
        operational_status,
    }))
}

pub(super) fn parse_operational_status(raw: &str) -> ApiResult<&'static str> {
    match raw.trim().to_ascii_uppercase().as_str() {
        "READY" => Ok("READY"),
        "BUSY" => Ok("BUSY"),
        _ => Err(ApiError::BadRequest("Invalid operational status.")),
    }
}
