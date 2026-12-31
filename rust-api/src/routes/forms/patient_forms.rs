use super::templates::can_mutate_forms;
use crate::AppState;
use crate::dates::{iso_utc, optional_timestamp, vietnam_year};
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, to_utc_primitive,
    write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::non_empty;
use crate::permissions::ViewKey;
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use time::{OffsetDateTime, PrimitiveDateTime};
use tokio_postgres::Transaction;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssignPatientFormRequest {
    pub patient_id: String,
    pub template_id: String,
    pub expires_at: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PatientFormMutationResponse {
    pub ok: bool,
    pub patient_form_id: String,
    pub form_no: String,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patient_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompletePatientFormRequest {
    pub patient_form_id: String,
    pub responses: Value,
    pub signature_url: Option<String>,
    #[serde(default)]
    pub attachments: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoidPatientFormRequest {
    pub patient_form_id: String,
    pub void_reason: String,
}

/// POST /api/v1/forms/patient-forms
pub async fn assign_patient_form(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<AssignPatientFormRequest>,
) -> ApiResult<(StatusCode, Json<PatientFormMutationResponse>)> {
    auth.require_view(ViewKey::Forms)?;
    if !can_mutate_forms(&auth) {
        return Err(ApiError::Forbidden);
    }

    let patient_id = payload.patient_id.trim().to_owned();
    let template_id = payload.template_id.trim().to_owned();
    if patient_id.is_empty() || template_id.is_empty() {
        return Err(ApiError::BadRequest(
            "patientId and templateId are required.",
        ));
    }

    let expires_at = optional_timestamp(
        payload.expires_at.as_deref(),
        "Invalid expiresAt date format.",
    )?;

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let patient_row = tx
        .query_opt(
            r#"SELECT "id", "clinicId"
               FROM "Patient"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)"#,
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

    let template_row = tx
        .query_opt(
            r#"SELECT "id"
               FROM "FormTemplate"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "active" = true
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($3))"#,
            &[
                &template_id,
                &auth.session.organization_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?
        .ok_or(ApiError::NotFound)?;
    let found_template_id: String = template_row.get(0);

    let now = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now);
    let expires_at_p = expires_at.map(to_utc_primitive);
    let form_no = next_global_document_no(&tx, "FRM", vietnam_year(now)).await?;
    let patient_form_id = generate_id("pform_")?;
    let empty_attachments: Vec<String> = Vec::new();

    tx.execute(
        r#"INSERT INTO "PatientForm"
            ("id", "organizationId", "clinicId", "patientId", "templateId",
             "requestedById", "formNo", "status", "attachments",
             "sentAt", "expiresAt", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5,
             $6, $7, 'SENT'::"PatientFormStatus", $8,
             $9, $10, $9, $9
           )"#,
        &[
            &patient_form_id,
            &auth.session.organization_id,
            &patient_clinic_id,
            &found_patient_id,
            &found_template_id,
            &actor_id,
            &form_no,
            &empty_attachments,
            &now_p,
            &expires_at_p,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: "patient_form.sent",
            entity_type: "PatientForm",
            entity_id: Some(&patient_form_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "formNo": form_no,
                "patientId": found_patient_id,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(PatientFormMutationResponse {
            ok: true,
            patient_form_id,
            form_no,
            status: "SENT".to_owned(),
            patient_id: Some(found_patient_id),
            completed_at: None,
        }),
    ))
}

/// POST /api/v1/forms/patient-forms/complete
///
/// Enforces form immutability (cannot re-complete COMPLETED/VOID/EXPIRED forms),
/// expiry enforcement (`expiresAt <= now` rejected), and required signature check.
pub async fn complete_patient_form(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CompletePatientFormRequest>,
) -> ApiResult<Json<PatientFormMutationResponse>> {
    auth.require_view(ViewKey::Forms)?;
    if !can_mutate_forms(&auth) {
        return Err(ApiError::Forbidden);
    }

    let patient_form_id = payload.patient_form_id.trim().to_owned();
    let responses_json = normalize_form_responses(&payload.responses, &auth.session.full_name)
        .ok_or(ApiError::BadRequest(
            "patientFormId and non-empty responses are required.",
        ))?;
    if patient_form_id.is_empty() {
        return Err(ApiError::BadRequest("patientFormId is required."));
    }

    let signature_url = match non_empty(payload.signature_url.as_deref()).map(str::to_owned) {
        None => None,
        Some(raw) => Some(
            normalize_signature_url(&raw)
                .ok_or(ApiError::BadRequest("Invalid signatureUrl format."))?,
        ),
    };

    let attachments: Vec<String> = payload
        .attachments
        .into_iter()
        .map(|a| a.trim().to_owned())
        .filter(|a| !a.is_empty())
        .collect();

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("patient_form", &patient_form_id)]).await?;

    let row = tx
        .query_opt(
            r#"SELECT
                pf."id",
                pf."formNo",
                pf."patientId",
                pf."status"::text,
                pf."expiresAt",
                ft."requiresSignature"
               FROM "PatientForm" pf
               JOIN "FormTemplate" ft ON ft."id" = pf."templateId"
               WHERE pf."id" = $1
                 AND pf."organizationId" = $2
                 AND (pf."clinicId" IS NULL OR pf."clinicId" = ANY($3))
               FOR UPDATE OF pf"#,
            &[
                &patient_form_id,
                &auth.session.organization_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_id: String = row.get(0);
    let form_no: String = row.get(1);
    let patient_id: String = row.get(2);
    let status: String = row.get(3);
    let expires_at: Option<OffsetDateTime> = row
        .get::<_, Option<PrimitiveDateTime>>(4)
        .map(PrimitiveDateTime::assume_utc);
    let requires_signature: bool = row.get(5);

    if matches!(status.as_str(), "VOID" | "COMPLETED" | "EXPIRED") {
        return Err(ApiError::Conflict(
            "Patient form is already finalized or void and cannot be modified.",
        ));
    }

    let now = OffsetDateTime::now_utc();
    if expires_at.is_some_and(|exp| exp <= now) {
        return Err(ApiError::Conflict(
            "Patient form has expired and can no longer be completed.",
        ));
    }

    if requires_signature && signature_url.is_none() {
        return Err(ApiError::BadRequest(
            "A signature is required to complete this form.",
        ));
    }

    let now_p = to_utc_primitive(now);
    tx.execute(
        r#"UPDATE "PatientForm"
           SET "status" = 'COMPLETED'::"PatientFormStatus",
               "completedAt" = $1,
               "responses" = $2,
               "signatureUrl" = $3,
               "attachments" = $4,
               "updatedAt" = $1
           WHERE "id" = $5
             AND "organizationId" = $6"#,
        &[
            &now_p,
            &responses_json,
            &signature_url,
            &attachments,
            &found_id,
            &auth.session.organization_id,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: "patient_form.completed",
            entity_type: "PatientForm",
            entity_id: Some(&found_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "formNo": form_no,
                "patientId": patient_id,
                "signed": signature_url.is_some(),
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(PatientFormMutationResponse {
        ok: true,
        patient_form_id: found_id,
        form_no,
        status: "COMPLETED".to_owned(),
        patient_id: Some(patient_id),
        completed_at: Some(iso_utc(now)),
    }))
}

/// POST /api/v1/forms/patient-forms/void
pub async fn void_patient_form(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<VoidPatientFormRequest>,
) -> ApiResult<Json<PatientFormMutationResponse>> {
    auth.require_view(ViewKey::Forms)?;
    if !can_mutate_forms(&auth) {
        return Err(ApiError::Forbidden);
    }

    let patient_form_id = payload.patient_form_id.trim().to_owned();
    let void_reason = payload.void_reason.trim().to_owned();
    if patient_form_id.is_empty() || void_reason.is_empty() || void_reason.len() > 1000 {
        return Err(ApiError::BadRequest(
            "patientFormId and voidReason (1-1000 chars) are required.",
        ));
    }

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("patient_form", &patient_form_id)]).await?;

    let row = tx
        .query_opt(
            r#"SELECT "id", "formNo", "patientId", "status"::text
               FROM "PatientForm"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($3))
               FOR UPDATE"#,
            &[
                &patient_form_id,
                &auth.session.organization_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_id: String = row.get(0);
    let form_no: String = row.get(1);
    let patient_id: String = row.get(2);
    let status: String = row.get(3);

    if status == "VOID" {
        return Err(ApiError::Conflict("Patient form is already void."));
    }

    let now_p = to_utc_primitive(OffsetDateTime::now_utc());
    tx.execute(
        r#"UPDATE "PatientForm"
           SET "status" = 'VOID'::"PatientFormStatus",
               "updatedAt" = $1
           WHERE "id" = $2
             AND "organizationId" = $3"#,
        &[&now_p, &found_id, &auth.session.organization_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: "patient_form.voided",
            entity_type: "PatientForm",
            entity_id: Some(&found_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "formNo": form_no,
                "patientId": patient_id,
                "reason": void_reason,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(PatientFormMutationResponse {
        ok: true,
        patient_form_id: found_id,
        form_no,
        status: "VOID".to_owned(),
        patient_id: Some(patient_id),
        completed_at: None,
    }))
}

async fn next_global_document_no(
    tx: &Transaction<'_>,
    doc_type: &str,
    year: i32,
) -> ApiResult<String> {
    let lock_key = format!("{doc_type}:{year}");
    lock_resources_ordered(tx, &[("global_document_sequence", &lock_key)]).await?;

    let prefix = format!("{doc_type}-{year}-");
    let existing = tx
        .query_opt(
            r#"SELECT "currentValue"
               FROM "GlobalDocumentSequence"
               WHERE "type" = $1 AND "year" = $2"#,
            &[&doc_type, &year],
        )
        .await?;

    let mut seed: i32 = 0;
    if existing.is_none() {
        let like_pattern = format!("{prefix}%");
        let existing_rows = tx
            .query(
                r#"SELECT "formNo"
                   FROM "PatientForm"
                   WHERE "formNo" LIKE $1"#,
                &[&like_pattern],
            )
            .await?;
        for row in existing_rows {
            let num: String = row.get(0);
            if let Some(suffix) = num.strip_prefix(&prefix)
                && !suffix.is_empty()
                && suffix.bytes().all(|b| b.is_ascii_digit())
                && let Ok(parsed) = suffix.parse::<i32>()
            {
                seed = seed.max(parsed);
            }
        }
    }

    let initial_next = seed.saturating_add(1);
    let row = tx
        .query_one(
            r#"INSERT INTO "GlobalDocumentSequence" ("type", "year", "currentValue")
               VALUES ($1, $2, $3)
               ON CONFLICT ("type", "year") DO UPDATE
                 SET "currentValue" = "GlobalDocumentSequence"."currentValue" + 1
               RETURNING "currentValue""#,
            &[&doc_type, &year, &initial_next],
        )
        .await?;
    let current_value: i32 = row.get(0);
    Ok(format!("{prefix}{current_value:06}"))
}

fn normalize_form_responses(value: &Value, completed_by: &str) -> Option<Value> {
    match value {
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(json!({
                    "notes": trimmed,
                    "completedBy": completed_by,
                }))
            }
        }
        Value::Object(map) => {
            if map.is_empty() {
                return None;
            }
            let mut copy = map.clone();
            copy.entry("completedBy".to_owned())
                .or_insert_with(|| Value::String(completed_by.to_owned()));
            Some(Value::Object(copy))
        }
        _ => None,
    }
}

fn normalize_signature_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 200_000
        || trimmed.bytes().any(|b| b < 0x20 || b == 0x7f)
    {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("data:image/png;base64,")
        || lower.starts_with("data:image/jpeg;base64,")
        || lower.starts_with("data:image/webp;base64,")
        || (trimmed.starts_with('/') && !trimmed.starts_with("//"))
    {
        Some(trimmed.to_owned())
    } else {
        None
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::routes::files::uploads::normalize_external_file_url;

    #[test]
    fn external_and_signature_urls_reject_javascript_and_schemes() {
        assert!(normalize_external_file_url("https://cdn.example.com/xray.png").is_some());
        assert!(normalize_external_file_url("javascript:alert(1)").is_none());
        assert!(normalize_external_file_url("file:///etc/passwd").is_none());

        assert!(normalize_signature_url("data:image/png;base64,iVBORw0KGgo=").is_some());
        assert!(normalize_signature_url("/patient-files/sig-1").is_some());
        assert!(normalize_signature_url("//evil.example/sig.png").is_none());
        assert!(normalize_signature_url("javascript:alert(1)").is_none());
    }
}
