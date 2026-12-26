use crate::AppState;
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, to_utc_primitive,
    write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{MAX_ID_LEN, required_text};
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

const VALID_CONSENT_STATUSES: &[&str] = &["GRANTED", "REVOKED", "EXPIRED"];

const DEFAULT_CONSENT_PURPOSE: &str = "Health data processing for dental care";

const DEFAULT_CONSENT_CHANNEL: &str = "staff";

const DEFAULT_CONSENT_VERSION: &str = "vn-simple-v1";

const REMINDER_CONSENT_PURPOSE: &str = "Appointment reminder email";

const REMINDER_CONSENT_CHANNEL: &str = "email";

const REMINDER_CONSENT_VERSION: &str = "email-reminder-v1";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePatientConsentRequest {
    pub patient_id: String,
    pub status: String,
    pub reminder_email: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePatientConsentResponse {
    pub ok: bool,
    pub id: String,
    pub patient_id: String,
    pub status: &'static str,
}

pub async fn update_patient_consent(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdatePatientConsentRequest>,
) -> ApiResult<Json<UpdatePatientConsentResponse>> {
    auth.require_view(ViewKey::Patients)?;
    auth.require_action(ActionKey::PatientUpdate)?;

    let patient_id = required_text(&payload.patient_id, MAX_ID_LEN, "Patient ID is required.")?;
    let status = parse_consent_status(&payload.status)?;

    let org_id = &auth.session.organization_id;
    let accessible_clinics = &auth.accessible_clinic_ids;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());
    let signed_at = if status == "GRANTED" { Some(now) } else { None };

    let mut db = state.pool.get().await?;
    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::ReadCommitted)
        .start()
        .await?;

    let patient_lock_key = format!("{org_id}:{patient_id}");
    lock_resources_ordered(&tx, &[("patient", patient_lock_key.as_str())]).await?;

    let patient = tx
        .query_opt(
            r#"SELECT 1
               FROM "Patient"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)"#,
            &[&patient_id, org_id, accessible_clinics],
        )
        .await?;
    if patient.is_none() {
        return Err(ApiError::NotFound);
    }

    let consent_id = generate_id("consent_")?;
    let is_reminder = payload.reminder_email.is_some();
    if let Some(address) = payload.reminder_email {
        let grant = status == "GRANTED";
        let count = tx.execute(
            r#"UPDATE "Patient" SET "reminderEmail" = CASE WHEN $1 THEN email END, "updatedAt" = $2
               WHERE "id" = $3 AND "organizationId" = $4 AND "clinicId" = ANY($5)
                 AND (NOT $1 OR (email = $6 AND email ~ '^[^@,;[:space:]]+@[^@,;[:space:]]+[.][^@,;[:space:]]+$'))"#,
            &[&grant, &now, &patient_id, org_id, accessible_clinics, &address],
        ).await?;
        if count != 1 {
            return Err(ApiError::Conflict(
                "Check the patient email before recording consent.",
            ));
        }
        tx.execute(
            r#"INSERT INTO "PatientConsent" ("id", "patientId", "status", "purpose", "channel", "signedAt", "version", "createdAt")
               VALUES ($1, $2, $3::text::"ConsentStatus", $4, $5, $6, $7, $8)"#,
            &[&consent_id, &patient_id, &status, &REMINDER_CONSENT_PURPOSE,
              &REMINDER_CONSENT_CHANNEL, &signed_at, &REMINDER_CONSENT_VERSION, &now],
        ).await?;
    } else {
        tx.execute(
            r#"INSERT INTO "PatientConsent" (
               "id",
               "patientId",
               "status",
               "purpose",
               "channel",
               "signedAt",
               "version",
               "createdAt"
           )
           VALUES ($1, $2, $3::text::"ConsentStatus", $4, $5, $6, $7, $8)"#,
            &[
                &consent_id,
                &patient_id,
                &status,
                &DEFAULT_CONSENT_PURPOSE,
                &DEFAULT_CONSENT_CHANNEL,
                &signed_at,
                &DEFAULT_CONSENT_VERSION,
                &now,
            ],
        )
        .await?;
    }
    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: database_actor_id(&auth.session.user_id),
            action: if is_reminder {
                "patient.appointment_email_consent"
            } else {
                "patient.consent_updated"
            },
            entity_type: "Patient",
            entity_id: Some(&patient_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "status": status,
                "consentId": consent_id,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(UpdatePatientConsentResponse {
        ok: true,
        id: consent_id,
        patient_id,
        status,
    }))
}

pub(super) fn parse_consent_status(raw: &str) -> ApiResult<&'static str> {
    let trimmed = raw.trim();
    let upper = trimmed.to_ascii_uppercase();
    VALID_CONSENT_STATUSES
        .iter()
        .copied()
        .find(|&candidate| candidate == upper)
        .ok_or(ApiError::BadRequest("Invalid consent status."))
}
