use crate::AppState;
use crate::db::{
    AuditLogEntry, database_actor_id, lock_resources_ordered, to_utc_primitive, write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{MAX_ID_LEN, MAX_TEXT_LEN, required_text};
use crate::permissions::{ActionKey, AppRole, ViewKey, has_any_role};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::OffsetDateTime;
use tokio_postgres::IsolationLevel;

const PATIENT_LEAD_SOURCE_ROLES: &[AppRole] =
    &[AppRole::Owner, AppRole::AreaManager, AppRole::ClinicManager];

pub(crate) const PATIENT_LEAD_SOURCES: &[&str] = &[
    "WALK_IN",
    "FACEBOOK_ADS",
    "GOOGLE_ADS",
    "TIKTOK",
    "SOCIAL",
    "TELESALE",
    "WEBSITE",
    "ZALO",
    "PATIENT_REFERRAL",
    "STAFF_REFERRAL",
    "PARTNER",
    "OTHER",
];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePatientLeadSourceRequest {
    pub patient_id: String,
    pub lead_source: String,
    pub reason: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePatientLeadSourceResponse {
    pub ok: bool,
    pub id: String,
    pub previous_lead_source: String,
    pub lead_source: &'static str,
}

pub async fn update_patient_lead_source(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdatePatientLeadSourceRequest>,
) -> ApiResult<Json<UpdatePatientLeadSourceResponse>> {
    auth.require_view(ViewKey::Patients)?;
    auth.require_action(ActionKey::PatientUpdate)?;
    if !has_any_role(auth.session.role_context(), PATIENT_LEAD_SOURCE_ROLES) {
        return Err(ApiError::Forbidden);
    }

    let patient_id = required_text(&payload.patient_id, MAX_ID_LEN, "Patient ID is required.")?;
    let lead_source = parse_lead_source(Some(&payload.lead_source), false)?;
    let reason = required_text(
        &payload.reason,
        MAX_TEXT_LEN,
        "A reason is required to update the patient lead source.",
    )?;

    let org_id = &auth.session.organization_id;
    let accessible_clinics = &auth.accessible_clinic_ids;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::ReadCommitted)
        .start()
        .await?;

    let patient_lock_key = format!("{org_id}:{patient_id}");
    lock_resources_ordered(&tx, &[("patient", patient_lock_key.as_str())]).await?;

    let row = tx
        .query_opt(
            r#"SELECT "leadSource"
               FROM "Patient"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)
               FOR UPDATE"#,
            &[&patient_id, org_id, accessible_clinics],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let previous_lead_source: String = row.get(0);
    if previous_lead_source == lead_source {
        return Err(ApiError::Conflict(
            "Patient lead source is already set to this value.",
        ));
    }

    let updated = tx
        .execute(
            r#"UPDATE "Patient"
               SET "leadSource" = $1,
                   "updatedAt" = $2
               WHERE "id" = $3
                 AND "organizationId" = $4
                 AND "clinicId" = ANY($5)"#,
            &[&lead_source, &now, &patient_id, org_id, accessible_clinics],
        )
        .await?;

    if updated != 1 {
        return Err(ApiError::NotFound);
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: database_actor_id(&auth.session.user_id),
            action: "patient.lead_source_updated",
            entity_type: "Patient",
            entity_id: Some(&patient_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "previousLeadSource": previous_lead_source,
                "leadSource": lead_source,
                "reason": reason,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(UpdatePatientLeadSourceResponse {
        ok: true,
        id: patient_id,
        previous_lead_source,
        lead_source,
    }))
}

pub(super) fn parse_lead_source(raw: Option<&str>, allow_default: bool) -> ApiResult<&'static str> {
    let Some(value) = raw else {
        return if allow_default {
            Ok("WALK_IN")
        } else {
            Err(ApiError::BadRequest("Lead source is required."))
        };
    };
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return if allow_default {
            Ok("WALK_IN")
        } else {
            Err(ApiError::BadRequest("Lead source is required."))
        };
    }
    let upper = trimmed.to_ascii_uppercase();
    PATIENT_LEAD_SOURCES
        .iter()
        .copied()
        .find(|&candidate| candidate == upper)
        .ok_or(ApiError::BadRequest("Invalid patient lead source."))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::routes::patients::consent::parse_consent_status;
    use crate::routes::patients::records::parse_gender;

    #[test]
    fn normalizes_gender_lead_source_and_consent_status() {
        assert_eq!(parse_gender(None).unwrap(), None);
        assert_eq!(parse_gender(Some("")).unwrap(), None);
        assert_eq!(parse_gender(Some("female")).unwrap(), Some("FEMALE"));
        assert!(matches!(
            parse_gender(Some("INVALID")),
            Err(ApiError::BadRequest(_))
        ));

        assert_eq!(parse_lead_source(None, true).unwrap(), "WALK_IN");
        assert_eq!(parse_lead_source(Some("  "), true).unwrap(), "WALK_IN");
        assert_eq!(
            parse_lead_source(Some("facebook_ads"), false).unwrap(),
            "FACEBOOK_ADS"
        );
        assert!(matches!(
            parse_lead_source(None, false),
            Err(ApiError::BadRequest(_))
        ));
        assert!(matches!(
            parse_lead_source(Some("UNKNOWN_CHANNEL"), true),
            Err(ApiError::BadRequest(_))
        ));

        assert_eq!(parse_consent_status("granted").unwrap(), "GRANTED");
        assert_eq!(parse_consent_status("REVOKED").unwrap(), "REVOKED");
        assert_eq!(parse_consent_status("EXPIRED").unwrap(), "EXPIRED");
        assert!(matches!(
            parse_consent_status("PENDING"),
            Err(ApiError::BadRequest(_))
        ));
    }
}
