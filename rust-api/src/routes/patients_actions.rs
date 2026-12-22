use crate::AppState;
use crate::db::{
    AuditLogEntry, generate_id, lock_resources_ordered, to_utc_primitive, write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::permissions::{ActionKey, AppRole, ViewKey, has_any_role};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::macros::{offset, time};
use time::{Date, Month, OffsetDateTime, PrimitiveDateTime};
use tokio_postgres::IsolationLevel;

const PATIENT_LEAD_SOURCE_ROLES: &[AppRole] =
    &[AppRole::Owner, AppRole::AreaManager, AppRole::ClinicManager];

const VALID_GENDERS: &[&str] = &["FEMALE", "MALE", "OTHER", "UNKNOWN"];

const VALID_LEAD_SOURCES: &[&str] = &[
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

const VALID_CONSENT_STATUSES: &[&str] = &["GRANTED", "REVOKED", "EXPIRED"];

const DEFAULT_CONSENT_PURPOSE: &str = "Health data processing for dental care";
const DEFAULT_CONSENT_CHANNEL: &str = "staff";
const DEFAULT_CONSENT_VERSION: &str = "vn-simple-v1";
const REMINDER_CONSENT_PURPOSE: &str = "Appointment reminder email";
const REMINDER_CONSENT_CHANNEL: &str = "email";
const REMINDER_CONSENT_VERSION: &str = "email-reminder-v1";

const MAX_ID_LEN: usize = 128;
const MAX_NAME_LEN: usize = 200;
const MAX_PHONE_LEN: usize = 64;
const MAX_EMAIL_LEN: usize = 254;
const MAX_TEXT_LEN: usize = 500;
const MAX_ALERTS_COUNT: usize = 50;
const MAX_ALERT_ITEM_LEN: usize = 160;

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum MedicalAlertsInput {
    List(Vec<String>),
    Text(String),
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatePatientRequest {
    pub clinic_id: String,
    pub full_name: String,
    pub phone: String,
    pub email: Option<String>,
    pub gender: Option<String>,
    pub visit_reason: Option<String>,
    pub lead_source: Option<String>,
    pub date_of_birth: Option<String>,
    pub guardian_name: Option<String>,
    pub address: Option<String>,
    pub national_id: Option<String>,
    #[serde(default)]
    pub medical_alerts: Option<MedicalAlertsInput>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePatientRequest {
    pub patient_id: String,
    pub clinic_id: String,
    pub full_name: String,
    pub phone: String,
    pub email: Option<String>,
    pub gender: Option<String>,
    pub visit_reason: Option<String>,
    pub date_of_birth: Option<String>,
    pub guardian_name: Option<String>,
    pub address: Option<String>,
    pub national_id: Option<String>,
    #[serde(default)]
    pub medical_alerts: Option<MedicalAlertsInput>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePatientConsentRequest {
    pub patient_id: String,
    pub status: String,
    pub reminder_email: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePatientLeadSourceRequest {
    pub patient_id: String,
    pub lead_source: String,
    pub reason: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatePatientResponse {
    pub ok: bool,
    pub id: String,
    pub clinic_id: String,
    pub lead_source: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePatientResponse {
    pub ok: bool,
    pub id: String,
    pub clinic_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePatientConsentResponse {
    pub ok: bool,
    pub id: String,
    pub patient_id: String,
    pub status: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePatientLeadSourceResponse {
    pub ok: bool,
    pub id: String,
    pub previous_lead_source: String,
    pub lead_source: &'static str,
}

pub async fn create_patient(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreatePatientRequest>,
) -> ApiResult<(StatusCode, Json<CreatePatientResponse>)> {
    auth.require_view(ViewKey::Patients)?;
    auth.require_action(ActionKey::PatientCreate)?;

    let clinic_id = require_non_empty(&payload.clinic_id, MAX_ID_LEN, "Clinic ID is required.")?;
    let full_name = require_non_empty(
        &payload.full_name,
        MAX_NAME_LEN,
        "Patient full name is required.",
    )?;
    let phone = require_non_empty(
        &payload.phone,
        MAX_PHONE_LEN,
        "Patient phone number is required.",
    )?;

    require_clinic_access(&auth, &clinic_id)?;

    let email = normalize_optional(
        payload.email.as_deref(),
        MAX_EMAIL_LEN,
        "Email is too long.",
    )?;
    let gender = parse_gender(payload.gender.as_deref())?;
    let visit_reason = normalize_optional(
        payload.visit_reason.as_deref(),
        MAX_TEXT_LEN,
        "Visit reason is too long.",
    )?;
    let lead_source = parse_lead_source(payload.lead_source.as_deref(), true)?;
    let date_of_birth = parse_date_in_vietnam(payload.date_of_birth.as_deref())?;
    let guardian_name = normalize_optional(
        payload.guardian_name.as_deref(),
        MAX_NAME_LEN,
        "Guardian name is too long.",
    )?;
    let address = normalize_optional(
        payload.address.as_deref(),
        MAX_TEXT_LEN,
        "Address is too long.",
    )?;
    let national_id = normalize_optional(
        payload.national_id.as_deref(),
        MAX_PHONE_LEN,
        "National ID is too long.",
    )?;
    let medical_alerts = normalize_medical_alerts(payload.medical_alerts)?;

    let org_id = &auth.session.organization_id;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::ReadCommitted)
        .start()
        .await?;

    let phone_lock_key = format!("{org_id}:{phone}");
    let national_id_lock_key = national_id.as_deref().map(|nid| format!("{org_id}:{nid}"));
    let mut lock_resources = vec![("patient_phone", phone_lock_key.as_str())];
    if let Some(ref nid_key) = national_id_lock_key {
        lock_resources.push(("patient_national_id", nid_key.as_str()));
    }
    lock_resources_ordered(&tx, &lock_resources).await?;

    let clinic_active = tx
        .query_opt(
            r#"SELECT 1
               FROM "Clinic"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "active" = true"#,
            &[&clinic_id, org_id],
        )
        .await?;
    if clinic_active.is_none() {
        return Err(ApiError::BadRequest(
            "Selected clinic is inactive or unavailable.",
        ));
    }

    let existing_phone = tx
        .query_opt(
            r#"SELECT 1
               FROM "Patient"
               WHERE "organizationId" = $1
                 AND "phone" = $2"#,
            &[org_id, &phone],
        )
        .await?;
    if existing_phone.is_some() {
        return Err(ApiError::Conflict(
            "A patient with this phone number already exists.",
        ));
    }

    if let Some(ref nid) = national_id {
        let existing_national_id = tx
            .query_opt(
                r#"SELECT 1
                   FROM "Patient"
                   WHERE "organizationId" = $1
                     AND "nationalId" = $2"#,
                &[org_id, nid],
            )
            .await?;
        if existing_national_id.is_some() {
            return Err(ApiError::Conflict(
                "A patient with this national ID already exists.",
            ));
        }
    }

    let patient_id = generate_id("pat_")?;

    tx.execute(
        r#"INSERT INTO "Patient" (
               "id",
               "organizationId",
               "clinicId",
               "fullName",
               "dateOfBirth",
               "phone",
               "email",
               "gender",
               "visitReason",
               "leadSource",
               "nationalId",
               "address",
               "guardianName",
               "medicalAlerts",
               "createdAt",
               "updatedAt"
           )
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $15)"#,
        &[
            &patient_id,
            org_id,
            &clinic_id,
            &full_name,
            &date_of_birth,
            &phone,
            &email,
            &gender,
            &visit_reason,
            &lead_source,
            &national_id,
            &address,
            &guardian_name,
            &medical_alerts,
            &now,
        ],
    )
    .await
    .map_err(map_patient_write_error)?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: database_actor_id(&auth.session.user_id),
            action: "patient.created",
            entity_type: "Patient",
            entity_id: Some(&patient_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "clinicId": clinic_id,
                "phone": phone,
                "nationalId": national_id,
                "leadSource": lead_source,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(CreatePatientResponse {
            ok: true,
            id: patient_id,
            clinic_id,
            lead_source,
        }),
    ))
}

pub async fn update_patient(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdatePatientRequest>,
) -> ApiResult<Json<UpdatePatientResponse>> {
    auth.require_view(ViewKey::Patients)?;
    auth.require_action(ActionKey::PatientUpdate)?;

    let patient_id = require_non_empty(&payload.patient_id, MAX_ID_LEN, "Patient ID is required.")?;
    let clinic_id = require_non_empty(&payload.clinic_id, MAX_ID_LEN, "Clinic ID is required.")?;
    let full_name = require_non_empty(
        &payload.full_name,
        MAX_NAME_LEN,
        "Patient full name is required.",
    )?;
    let phone = require_non_empty(
        &payload.phone,
        MAX_PHONE_LEN,
        "Patient phone number is required.",
    )?;

    require_clinic_access(&auth, &clinic_id)?;

    let email = normalize_optional(
        payload.email.as_deref(),
        MAX_EMAIL_LEN,
        "Email is too long.",
    )?;
    let gender = parse_gender(payload.gender.as_deref())?;
    let visit_reason = normalize_optional(
        payload.visit_reason.as_deref(),
        MAX_TEXT_LEN,
        "Visit reason is too long.",
    )?;
    let date_of_birth = parse_date_in_vietnam(payload.date_of_birth.as_deref())?;
    let guardian_name = normalize_optional(
        payload.guardian_name.as_deref(),
        MAX_NAME_LEN,
        "Guardian name is too long.",
    )?;
    let address = normalize_optional(
        payload.address.as_deref(),
        MAX_TEXT_LEN,
        "Address is too long.",
    )?;
    let national_id = normalize_optional(
        payload.national_id.as_deref(),
        MAX_PHONE_LEN,
        "National ID is too long.",
    )?;
    let medical_alerts = normalize_medical_alerts(payload.medical_alerts)?;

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
    let phone_lock_key = format!("{org_id}:{phone}");
    let national_id_lock_key = national_id.as_deref().map(|nid| format!("{org_id}:{nid}"));
    let mut lock_resources = vec![
        ("patient", patient_lock_key.as_str()),
        ("patient_phone", phone_lock_key.as_str()),
    ];
    if let Some(ref nid_key) = national_id_lock_key {
        lock_resources.push(("patient_national_id", nid_key.as_str()));
    }
    lock_resources_ordered(&tx, &lock_resources).await?;

    let clinic_active = tx
        .query_opt(
            r#"SELECT 1
               FROM "Clinic"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "active" = true"#,
            &[&clinic_id, org_id],
        )
        .await?;
    if clinic_active.is_none() {
        return Err(ApiError::BadRequest(
            "Selected clinic is inactive or unavailable.",
        ));
    }

    let existing_patient = tx
        .query_opt(
            r#"SELECT 1
               FROM "Patient"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)
               FOR UPDATE"#,
            &[&patient_id, org_id, accessible_clinics],
        )
        .await?;
    if existing_patient.is_none() {
        return Err(ApiError::NotFound);
    }

    let duplicate_phone = tx
        .query_opt(
            r#"SELECT 1
               FROM "Patient"
               WHERE "organizationId" = $1
                 AND "phone" = $2
                 AND "id" <> $3"#,
            &[org_id, &phone, &patient_id],
        )
        .await?;
    if duplicate_phone.is_some() {
        return Err(ApiError::Conflict(
            "A patient with this phone number already exists.",
        ));
    }

    if let Some(ref nid) = national_id {
        let duplicate_national_id = tx
            .query_opt(
                r#"SELECT 1
                   FROM "Patient"
                   WHERE "organizationId" = $1
                     AND "nationalId" = $2
                     AND "id" <> $3"#,
                &[org_id, nid, &patient_id],
            )
            .await?;
        if duplicate_national_id.is_some() {
            return Err(ApiError::Conflict(
                "A patient with this national ID already exists.",
            ));
        }
    }

    let updated = tx
        .execute(
            r#"UPDATE "Patient"
               SET "clinicId" = $1,
                   "fullName" = $2,
                   "phone" = $3,
                   "reminderEmail" = CASE WHEN email=$4 THEN "reminderEmail" END,
                   "email" = $4,
                   "gender" = $5,
                   "visitReason" = $6,
                   "dateOfBirth" = $7,
                   "guardianName" = $8,
                   "address" = $9,
                   "nationalId" = $10,
                   "medicalAlerts" = $11,
                   "updatedAt" = $12
               WHERE "id" = $13
                 AND "organizationId" = $14
                 AND "clinicId" = ANY($15)"#,
            &[
                &clinic_id,
                &full_name,
                &phone,
                &email,
                &gender,
                &visit_reason,
                &date_of_birth,
                &guardian_name,
                &address,
                &national_id,
                &medical_alerts,
                &now,
                &patient_id,
                org_id,
                accessible_clinics,
            ],
        )
        .await
        .map_err(map_patient_write_error)?;

    if updated != 1 {
        return Err(ApiError::NotFound);
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: database_actor_id(&auth.session.user_id),
            action: "patient.updated",
            entity_type: "Patient",
            entity_id: Some(&patient_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "clinicId": clinic_id,
                "phone": phone,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(UpdatePatientResponse {
        ok: true,
        id: patient_id,
        clinic_id,
    }))
}

pub async fn update_patient_consent(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdatePatientConsentRequest>,
) -> ApiResult<Json<UpdatePatientConsentResponse>> {
    auth.require_view(ViewKey::Patients)?;
    auth.require_action(ActionKey::PatientUpdate)?;

    let patient_id = require_non_empty(&payload.patient_id, MAX_ID_LEN, "Patient ID is required.")?;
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

    let patient_id = require_non_empty(&payload.patient_id, MAX_ID_LEN, "Patient ID is required.")?;
    let lead_source = parse_lead_source(Some(&payload.lead_source), false)?;
    let reason = require_non_empty(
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

fn require_clinic_access(auth: &AuthContext, clinic_id: &str) -> ApiResult<()> {
    if auth.accessible_clinic_ids.iter().any(|id| id == clinic_id) {
        Ok(())
    } else {
        Err(ApiError::Forbidden)
    }
}

fn require_non_empty(raw: &str, max_chars: usize, empty_msg: &'static str) -> ApiResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ApiError::BadRequest(empty_msg));
    }
    if trimmed.chars().count() > max_chars {
        return Err(ApiError::BadRequest("Input field exceeds maximum length."));
    }
    Ok(trimmed.to_owned())
}

fn normalize_optional(
    raw: Option<&str>,
    max_chars: usize,
    too_long_msg: &'static str,
) -> ApiResult<Option<String>> {
    let Some(value) = raw else {
        return Ok(None);
    };
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > max_chars {
        return Err(ApiError::BadRequest(too_long_msg));
    }
    Ok(Some(trimmed.to_owned()))
}

fn parse_gender(raw: Option<&str>) -> ApiResult<Option<&'static str>> {
    let Some(value) = raw else {
        return Ok(None);
    };
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let upper = trimmed.to_ascii_uppercase();
    VALID_GENDERS
        .iter()
        .copied()
        .find(|&candidate| candidate == upper)
        .map(Some)
        .ok_or(ApiError::BadRequest("Invalid gender value."))
}

fn parse_lead_source(raw: Option<&str>, allow_default: bool) -> ApiResult<&'static str> {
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
    VALID_LEAD_SOURCES
        .iter()
        .copied()
        .find(|&candidate| candidate == upper)
        .ok_or(ApiError::BadRequest("Invalid patient lead source."))
}

fn parse_consent_status(raw: &str) -> ApiResult<&'static str> {
    let trimmed = raw.trim();
    let upper = trimmed.to_ascii_uppercase();
    VALID_CONSENT_STATUSES
        .iter()
        .copied()
        .find(|&candidate| candidate == upper)
        .ok_or(ApiError::BadRequest("Invalid consent status."))
}

fn normalize_medical_alerts(input: Option<MedicalAlertsInput>) -> ApiResult<Vec<String>> {
    let items: Vec<String> = match input {
        None => Vec::new(),
        Some(MedicalAlertsInput::List(list)) => list
            .into_iter()
            .map(|item| item.trim().to_owned())
            .filter(|item| !item.is_empty())
            .collect(),
        Some(MedicalAlertsInput::Text(text)) => text
            .split([',', '\n'])
            .map(|item| item.trim().to_owned())
            .filter(|item| !item.is_empty())
            .collect(),
    };

    if items.len() > MAX_ALERTS_COUNT {
        return Err(ApiError::BadRequest("Too many medical alerts provided."));
    }
    if items
        .iter()
        .any(|item| item.chars().count() > MAX_ALERT_ITEM_LEN)
    {
        return Err(ApiError::BadRequest("Medical alert item is too long."));
    }
    Ok(items)
}

fn parse_date_in_vietnam(raw: Option<&str>) -> ApiResult<Option<PrimitiveDateTime>> {
    let Some(value) = raw else {
        return Ok(None);
    };
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }

    let date = parse_calendar_date(trimmed)
        .ok_or(ApiError::BadRequest("Invalid date of birth format."))?;
    let dt = PrimitiveDateTime::new(date, time!(00:00:00)).assume_offset(offset!(+7));
    Ok(Some(to_utc_primitive(dt)))
}

fn parse_calendar_date(raw: &str) -> Option<Date> {
    if raw.len() != 10 {
        return None;
    }
    let bytes = raw.as_bytes();
    if bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') {
        return None;
    }
    let year: i32 = raw.get(0..4)?.parse().ok()?;
    let month_num: u8 = raw.get(5..7)?.parse().ok()?;
    let day: u8 = raw.get(8..10)?.parse().ok()?;
    let month = Month::try_from(month_num).ok()?;
    Date::from_calendar_date(year, month, day).ok()
}

fn database_actor_id(user_id: &str) -> Option<&str> {
    if user_id.starts_with("demo-") {
        None
    } else {
        Some(user_id)
    }
}

fn map_patient_write_error(err: tokio_postgres::Error) -> ApiError {
    if err.code().is_some_and(|code| code.code() == "23505") {
        return ApiError::Conflict("A patient with this phone number already exists.");
    }
    ApiError::from(err)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn parses_vietnam_date_to_utc_primitive_and_rejects_invalid_calendar_dates() {
        let parsed = parse_date_in_vietnam(Some("2000-05-15")).unwrap().unwrap();
        assert_eq!(parsed, to_utc_primitive(datetime!(2000-05-14 17:00:00 UTC)));

        assert!(parse_date_in_vietnam(None).unwrap().is_none());
        assert!(parse_date_in_vietnam(Some("   ")).unwrap().is_none());

        assert!(matches!(
            parse_date_in_vietnam(Some("2025-02-29")),
            Err(ApiError::BadRequest(_))
        ));
        assert!(matches!(
            parse_date_in_vietnam(Some("2025-13-01")),
            Err(ApiError::BadRequest(_))
        ));
        assert!(matches!(
            parse_date_in_vietnam(Some("15/05/2000")),
            Err(ApiError::BadRequest(_))
        ));
    }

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

    #[test]
    fn parses_medical_alerts_from_either_array_or_delimited_text() {
        let from_text = normalize_medical_alerts(Some(MedicalAlertsInput::Text(
            "Penicillin allergy, Asthma\nDiabetes , ".to_owned(),
        )))
        .unwrap();
        assert_eq!(from_text, vec!["Penicillin allergy", "Asthma", "Diabetes"]);

        let from_list = normalize_medical_alerts(Some(MedicalAlertsInput::List(vec![
            " Latex ".to_owned(),
            "".to_owned(),
            "Hypertension".to_owned(),
        ])))
        .unwrap();
        assert_eq!(from_list, vec!["Latex", "Hypertension"]);

        let json_arr: CreatePatientRequest = serde_json::from_value(json!({
            "clinicId": "hcm-q1",
            "fullName": "Nguyen Van A",
            "phone": "0901234567",
            "medicalAlerts": ["Penicillin", "Asthma"]
        }))
        .unwrap();
        assert_eq!(
            normalize_medical_alerts(json_arr.medical_alerts).unwrap(),
            vec!["Penicillin", "Asthma"]
        );

        let json_str: CreatePatientRequest = serde_json::from_value(json!({
            "clinicId": "hcm-q1",
            "fullName": "Nguyen Van A",
            "phone": "0901234567",
            "medicalAlerts": "Penicillin, Asthma"
        }))
        .unwrap();
        assert_eq!(
            normalize_medical_alerts(json_str.medical_alerts).unwrap(),
            vec!["Penicillin", "Asthma"]
        );
    }

    #[test]
    fn response_structs_serialize_camel_case_contracts() {
        let created = CreatePatientResponse {
            ok: true,
            id: "pat_123".to_owned(),
            clinic_id: "hcm-q1".to_owned(),
            lead_source: "ZALO",
        };
        let value = serde_json::to_value(&created).unwrap();
        assert_eq!(value["ok"], true);
        assert_eq!(value["id"], "pat_123");
        assert_eq!(value["clinicId"], "hcm-q1");
        assert_eq!(value["leadSource"], "ZALO");

        let consent = UpdatePatientConsentResponse {
            ok: true,
            id: "consent_123".to_owned(),
            patient_id: "pat_123".to_owned(),
            status: "GRANTED",
        };
        let cval = serde_json::to_value(&consent).unwrap();
        assert_eq!(cval["ok"], true);
        assert_eq!(cval["id"], "consent_123");
        assert_eq!(cval["patientId"], "pat_123");
        assert_eq!(cval["status"], "GRANTED");
    }

    #[test]
    fn database_actor_id_strips_demo_prefix() {
        assert_eq!(database_actor_id("demo-owner"), None);
        assert_eq!(database_actor_id("user-123"), Some("user-123"));
    }
}
