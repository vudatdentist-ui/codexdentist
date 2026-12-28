use super::lead_source::parse_lead_source;
use crate::AppState;
use crate::access::require_clinic_access;
use crate::dates::optional_day;
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, to_utc_primitive,
    write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{
    MAX_EMAIL_LEN, MAX_ID_LEN, MAX_NAME_LEN, MAX_PHONE_LEN, MAX_TEXT_LEN, optional_text,
    required_text,
};
use crate::permissions::{ActionKey, ViewKey};
use crate::phone::{self, STORED_PHONE};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::format_description::well_known::Rfc3339;
use time::{OffsetDateTime, PrimitiveDateTime};
use tokio_postgres::IsolationLevel;

const VALID_GENDERS: &[&str] = &["FEMALE", "MALE", "OTHER", "UNKNOWN"];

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
    /// `updatedAt` of the record the form was filled from.
    pub expected_updated_at: Option<String>,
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

pub async fn create_patient(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreatePatientRequest>,
) -> ApiResult<(StatusCode, Json<CreatePatientResponse>)> {
    auth.require_view(ViewKey::Patients)?;
    auth.require_action(ActionKey::PatientCreate)?;

    let clinic_id = required_text(&payload.clinic_id, MAX_ID_LEN, "Clinic ID is required.")?;
    let full_name = required_text(
        &payload.full_name,
        MAX_NAME_LEN,
        "Patient full name is required.",
    )?;
    let phone = phone::normalize(&required_text(
        &payload.phone,
        MAX_PHONE_LEN,
        "Patient phone number is required.",
    )?);

    require_clinic_access(&auth, &clinic_id)?;

    let email = optional_text(
        payload.email.as_deref(),
        MAX_EMAIL_LEN,
        "Email is too long.",
    )?;
    let gender = parse_gender(payload.gender.as_deref())?;
    let visit_reason = optional_text(
        payload.visit_reason.as_deref(),
        MAX_TEXT_LEN,
        "Visit reason is too long.",
    )?;
    let lead_source = parse_lead_source(payload.lead_source.as_deref(), true)?;
    let date_of_birth = parse_date_of_birth(payload.date_of_birth.as_deref())?;
    let guardian_name = optional_text(
        payload.guardian_name.as_deref(),
        MAX_NAME_LEN,
        "Guardian name is too long.",
    )?;
    let address = optional_text(
        payload.address.as_deref(),
        MAX_TEXT_LEN,
        "Address is too long.",
    )?;
    let national_id = optional_text(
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
            &format!(
                r#"SELECT 1 FROM "Patient" WHERE "organizationId" = $1 AND {STORED_PHONE} = $2"#
            ),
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

    let patient_id = required_text(&payload.patient_id, MAX_ID_LEN, "Patient ID is required.")?;
    let clinic_id = required_text(&payload.clinic_id, MAX_ID_LEN, "Clinic ID is required.")?;
    let full_name = required_text(
        &payload.full_name,
        MAX_NAME_LEN,
        "Patient full name is required.",
    )?;
    let phone = phone::normalize(&required_text(
        &payload.phone,
        MAX_PHONE_LEN,
        "Patient phone number is required.",
    )?);

    require_clinic_access(&auth, &clinic_id)?;

    let email = optional_text(
        payload.email.as_deref(),
        MAX_EMAIL_LEN,
        "Email is too long.",
    )?;
    let gender = parse_gender(payload.gender.as_deref())?;
    let visit_reason = optional_text(
        payload.visit_reason.as_deref(),
        MAX_TEXT_LEN,
        "Visit reason is too long.",
    )?;
    let date_of_birth = parse_date_of_birth(payload.date_of_birth.as_deref())?;
    let guardian_name = optional_text(
        payload.guardian_name.as_deref(),
        MAX_NAME_LEN,
        "Guardian name is too long.",
    )?;
    let address = optional_text(
        payload.address.as_deref(),
        MAX_TEXT_LEN,
        "Address is too long.",
    )?;
    let national_id = optional_text(
        payload.national_id.as_deref(),
        MAX_PHONE_LEN,
        "National ID is too long.",
    )?;
    let medical_alerts = normalize_medical_alerts(payload.medical_alerts)?;

    let expected_updated_at = payload
        .expected_updated_at
        .as_deref()
        .filter(|raw| !raw.trim().is_empty())
        .map(|raw| OffsetDateTime::parse(raw.trim(), &Rfc3339))
        .transpose()
        .map_err(|_| ApiError::BadRequest("Invalid record version."))?;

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
            r#"SELECT "updatedAt"
               FROM "Patient"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)
               FOR UPDATE"#,
            &[&patient_id, org_id, accessible_clinics],
        )
        .await?
        .ok_or(ApiError::NotFound)?;
    // The form holds every field. Saving one opened before somebody else's change would undo
    // that change, a new allergy included.
    let changed_at = existing_patient.get::<_, PrimitiveDateTime>(0).assume_utc();
    if expected_updated_at.is_some_and(|expected| expected != changed_at) {
        return Err(ApiError::Conflict(
            "This patient record was changed by someone else. Reload it and try again.",
        ));
    }

    let duplicate_phone = tx
        .query_opt(
            &format!(
                r#"SELECT 1 FROM "Patient"
                   WHERE "organizationId" = $1 AND {STORED_PHONE} = $2 AND "id" <> $3"#
            ),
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

pub(super) fn parse_gender(raw: Option<&str>) -> ApiResult<Option<&'static str>> {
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

fn parse_date_of_birth(raw: Option<&str>) -> ApiResult<Option<PrimitiveDateTime>> {
    let born = optional_day(raw, "Invalid date of birth format.")?;
    Ok(born.map(to_utc_primitive))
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
    use crate::routes::patients::consent::UpdatePatientConsentResponse;
    use time::macros::datetime;

    #[test]
    fn parses_vietnam_date_to_utc_primitive_and_rejects_invalid_calendar_dates() {
        let parsed = parse_date_of_birth(Some("2000-05-15")).unwrap().unwrap();
        assert_eq!(parsed, to_utc_primitive(datetime!(2000-05-14 17:00:00 UTC)));

        assert!(parse_date_of_birth(None).unwrap().is_none());
        assert!(parse_date_of_birth(Some("   ")).unwrap().is_none());

        assert!(matches!(
            parse_date_of_birth(Some("2025-02-29")),
            Err(ApiError::BadRequest(_))
        ));
        assert!(matches!(
            parse_date_of_birth(Some("2025-13-01")),
            Err(ApiError::BadRequest(_))
        ));
        assert!(matches!(
            parse_date_of_birth(Some("15/05/2000")),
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
}
