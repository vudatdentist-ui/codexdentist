use crate::AppState;
use crate::db::{
    AuditLogEntry, generate_id, lock_resources_ordered, to_utc_primitive, write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::permissions::{ActionKey, AppRole, ViewKey, has_any_role};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::body::Body;
use axum::extract::{Multipart, Path, Query, State};
use axum::http::header::{
    CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_TYPE, HeaderValue,
    X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path as FsPath, PathBuf};
use subtle::ConstantTimeEq;
use time::format_description::well_known::Rfc3339;
use time::macros::{offset, time};
use time::{Date, Duration, Month, OffsetDateTime, PrimitiveDateTime};
use tokio_postgres::Transaction;

const MUTABLE_FORMS_ROLES: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::Dentist,
    AppRole::Hygienist,
    AppRole::FrontDesk,
];

const FILE_ADMIN_ROLES: &[AppRole] =
    &[AppRole::Owner, AppRole::AreaManager, AppRole::ClinicManager];

const APPOINTMENT_ACCESS_ROLES: &[AppRole] = &[AppRole::Dentist, AppRole::Hygienist];

const ALLOWED_FORM_TYPES: &[&str] = &[
    "CONSENT",
    "INTAKE",
    "MEDICAL_HISTORY",
    "POST_OP",
    "FINANCIAL_POLICY",
    "CUSTOM",
];

const ALLOWED_SCAN_STATUSES: &[&str] = &[
    "NOT_SCANNED",
    "PENDING",
    "CLEAN",
    "QUARANTINED",
    "INFECTED",
    "EXTERNAL_URL",
];

const MB: usize = 1024 * 1024;
const LIMIT_IMAGE_BYTES: usize = 15 * MB;
const LIMIT_DOCUMENT_BYTES: usize = 25 * MB;
const LIMIT_PDF_BYTES: usize = 50 * MB;
const LIMIT_MODEL3D_BYTES: usize = 100 * MB;
const LIMIT_VIDEO_BYTES: usize = 100 * MB;

// ============================================================================
// Request & Response Types
// ============================================================================

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateFormTemplateRequest {
    #[serde(rename = "type")]
    pub template_type: String,
    pub code: String,
    pub name: String,
    pub version: Option<String>,
    pub body: Option<String>,
    #[serde(default)]
    pub requires_signature: bool,
    pub schema: Option<Value>,
    pub clinic_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FormTemplateResponse {
    pub ok: bool,
    pub template_id: String,
    pub code: String,
    pub version: String,
}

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

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatePatientFileRequest {
    pub patient_id: String,
    pub title: String,
    pub url: String,
    pub category: Option<String>,
    pub file_name: Option<String>,
    pub mime_type: Option<String>,
    pub notes: Option<String>,
    pub source_type: Option<String>,
    pub source_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PatientFileCreatedResponse {
    pub ok: bool,
    pub file_id: String,
    pub patient_id: String,
    pub url: String,
    pub storage_provider: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mime_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checksum_sha256: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePatientFileGovernanceRequest {
    pub file_id: String,
    pub virus_scan_status: String,
    pub retention_until: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PatientFileGovernanceResponse {
    pub ok: bool,
    pub file_id: String,
    pub patient_id: String,
    pub virus_scan_status: String,
    pub retention_until: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeletePatientFileRequest {
    pub file_id: String,
    pub reason: Option<String>,
    pub mode: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeletePatientFileResponse {
    pub ok: bool,
    pub file_id: String,
    pub patient_id: String,
    pub mode: &'static str,
    pub purge_manifest_id: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadPatientFileQuery {
    pub variant: Option<String>,
}

// ============================================================================
// Forms Handlers
// ============================================================================

/// POST /api/v1/forms/templates
pub async fn create_form_template(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateFormTemplateRequest>,
) -> ApiResult<Json<FormTemplateResponse>> {
    auth.require_view(ViewKey::Forms)?;
    if !can_mutate_forms(&auth) {
        return Err(ApiError::Forbidden);
    }

    let template_type = payload.template_type.trim().to_uppercase();
    let code = payload.code.trim().to_uppercase();
    let name = payload.name.trim().to_owned();
    let version =
        normalize_optional_str(payload.version.as_deref()).unwrap_or_else(|| "1.0".to_owned());
    let body = normalize_optional_str(payload.body.as_deref());
    let clinic_id = normalize_optional_str(payload.clinic_id.as_deref());

    if !ALLOWED_FORM_TYPES.contains(&template_type.as_str())
        || code.is_empty()
        || code.len() > 64
        || name.is_empty()
        || name.len() > 200
        || version.len() > 32
    {
        return Err(ApiError::BadRequest(
            "Valid form template type, code, and name are required.",
        ));
    }

    if let Some(ref cid) = clinic_id
        && !auth
            .accessible_clinic_ids
            .iter()
            .any(|allowed| allowed == cid)
    {
        return Err(ApiError::Forbidden);
    }

    let schema = payload.schema.unwrap_or_else(|| {
        json!({
            "fields": [
                {
                    "id": "notes",
                    "label": "Responses",
                    "type": "textarea",
                    "required": true,
                }
            ]
        })
    });

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    if let Some(ref cid) = clinic_id {
        let valid_clinic = tx
            .query_opt(
                r#"SELECT 1
                   FROM "Clinic"
                   WHERE "id" = $1
                     AND "organizationId" = $2
                     AND "active" = true"#,
                &[cid, &auth.session.organization_id],
            )
            .await?;
        if valid_clinic.is_none() {
            return Err(ApiError::NotFound);
        }
    }

    let new_id = generate_id("ftpl_")?;
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let row = tx
        .query_one(
            r#"INSERT INTO "FormTemplate"
                ("id", "organizationId", "clinicId", "createdById", "type", "code", "name",
                 "version", "schema", "body", "requiresSignature", "active", "createdAt", "updatedAt")
               VALUES (
                 $1, $2, $3, $4, $5::text::"FormTemplateType", $6, $7,
                 $8, $9, $10, $11, true, $12, $12
               )
               ON CONFLICT ("organizationId", "code", "version") DO UPDATE SET
                 "type" = EXCLUDED."type",
                 "name" = EXCLUDED."name",
                 "body" = EXCLUDED."body",
                 "requiresSignature" = EXCLUDED."requiresSignature",
                 "active" = true,
                 "schema" = EXCLUDED."schema",
                 "updatedAt" = EXCLUDED."updatedAt"
               RETURNING "id""#,
            &[
                &new_id,
                &auth.session.organization_id,
                &clinic_id,
                &actor_id,
                &template_type,
                &code,
                &name,
                &version,
                &schema,
                &body,
                &payload.requires_signature,
                &now_p,
            ],
        )
        .await?;

    let template_id: String = row.get(0);

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: "form_template.upserted",
            entity_type: "FormTemplate",
            entity_id: Some(&template_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "code": code,
                "version": version,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(FormTemplateResponse {
        ok: true,
        template_id,
        code,
        version,
    }))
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

    let expires_at = match normalize_optional_str(payload.expires_at.as_deref()) {
        None => None,
        Some(raw) => Some(
            parse_optional_timestamp_vietnam(&raw)
                .ok_or(ApiError::BadRequest("Invalid expiresAt date format."))?,
        ),
    };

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
    let form_no = next_global_document_no(&tx, "FRM", now.year()).await?;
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

    let signature_url = match normalize_optional_str(payload.signature_url.as_deref()) {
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
        completed_at: Some(format_iso_utc(now)?),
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

// ============================================================================
// Patient File Write & Governance Handlers
// ============================================================================

/// POST /api/v1/patient-files
/// Registers an external URL patient file record (JSON).
pub async fn create_patient_file(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreatePatientFileRequest>,
) -> ApiResult<(StatusCode, Json<PatientFileCreatedResponse>)> {
    auth.require_view(ViewKey::Journey)?;
    auth.require_action(ActionKey::FileUpload)?;

    let patient_id = payload.patient_id.trim().to_owned();
    let title = payload.title.trim().to_owned();
    let category = normalize_optional_str(payload.category.as_deref())
        .unwrap_or_else(|| "CLINICAL_IMAGE".to_owned());
    let safe_url = normalize_external_file_url(&payload.url).ok_or(ApiError::BadRequest(
        "Only valid http:// or https:// URLs are allowed.",
    ))?;

    if patient_id.is_empty() || title.is_empty() || title.len() > 200 {
        return Err(ApiError::BadRequest(
            "patientId, title (1-200 chars), and a valid external URL are required.",
        ));
    }

    let file_name = normalize_optional_str(payload.file_name.as_deref());
    let mime_type = normalize_optional_str(payload.mime_type.as_deref());
    let notes = normalize_optional_str(payload.notes.as_deref());
    let source_type = normalize_optional_str(payload.source_type.as_deref())
        .unwrap_or_else(|| "EXTERNAL_URL".to_owned());
    let source_id = normalize_optional_str(payload.source_id.as_deref());

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let patient = find_accessible_patient(&tx, &auth, &patient_id)
        .await?
        .ok_or(ApiError::NotFound)?;

    let file_id = generate_id("pfile_")?;
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    tx.execute(
        r#"INSERT INTO "PatientFile"
            ("id", "organizationId", "clinicId", "patientId", "uploadedById",
             "category", "title", "url", "fileName", "mimeType", "notes",
             "sourceType", "sourceId", "storageProvider", "storageKey",
             "virusScanStatus", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5,
             $6, $7, $8, $9, $10, $11,
             $12, $13, 'external', $8,
             'EXTERNAL_URL', $14, $14
           )"#,
        &[
            &file_id,
            &auth.session.organization_id,
            &patient.clinic_id,
            &patient.id,
            &actor_id,
            &category,
            &title,
            &safe_url,
            &file_name,
            &mime_type,
            &notes,
            &source_type,
            &source_id,
            &now_p,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: "patient_file.created",
            entity_type: "PatientFile",
            entity_id: Some(&file_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "patientId": patient.id,
                "category": category,
                "sourceType": "EXTERNAL_URL",
                "sizeBytes": Value::Null,
                "checksumSha256": Value::Null,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(PatientFileCreatedResponse {
            ok: true,
            file_id,
            patient_id: patient.id,
            url: safe_url,
            storage_provider: "external".to_owned(),
            file_name,
            mime_type,
            size_bytes: None,
            checksum_sha256: None,
        }),
    ))
}

/// POST /api/v1/patient-files/upload
/// Multipart upload with magic-byte/MIME validation, SHA-256 checksum, path-traversal prevention,
/// and mode 0600 private local storage under `config.patient_file_storage_dir`.
pub async fn upload_patient_file(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    mut multipart: Multipart,
) -> ApiResult<(StatusCode, Json<PatientFileCreatedResponse>)> {
    auth.require_view(ViewKey::Journey)?;
    auth.require_action(ActionKey::FileUpload)?;

    if auth.session.is_demo {
        return Err(ApiError::Forbidden);
    }

    let storage_root = state
        .config
        .patient_file_storage_dir
        .clone()
        .ok_or(ApiError::ServiceUnavailable)?;

    let mut patient_id = String::new();
    let mut title = String::new();
    let mut category = "CLINICAL_IMAGE".to_owned();
    let mut notes: Option<String> = None;
    let mut explicit_file_name: Option<String> = None;
    let mut explicit_mime_type: Option<String> = None;
    let mut uploaded_bytes: Option<Vec<u8>> = None;
    let mut upload_part_name: Option<String> = None;
    let mut upload_part_mime: Option<String> = None;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|_| ApiError::BadRequest("Malformed multipart upload payload."))?
    {
        let field_name = field.name().unwrap_or_default().to_owned();
        match field_name.as_str() {
            "patientId" => {
                patient_id = field
                    .text()
                    .await
                    .map_err(|_| ApiError::BadRequest("Invalid patientId field."))?
                    .trim()
                    .to_owned();
            }
            "title" => {
                title = field
                    .text()
                    .await
                    .map_err(|_| ApiError::BadRequest("Invalid title field."))?
                    .trim()
                    .to_owned();
            }
            "category" => {
                let raw = field
                    .text()
                    .await
                    .map_err(|_| ApiError::BadRequest("Invalid category field."))?;
                if !raw.trim().is_empty() {
                    category = raw.trim().to_owned();
                }
            }
            "notes" => {
                let raw = field
                    .text()
                    .await
                    .map_err(|_| ApiError::BadRequest("Invalid notes field."))?;
                notes = normalize_optional_str(Some(&raw));
            }
            "fileName" => {
                let raw = field
                    .text()
                    .await
                    .map_err(|_| ApiError::BadRequest("Invalid fileName field."))?;
                explicit_file_name = normalize_optional_str(Some(&raw));
            }
            "mimeType" => {
                let raw = field
                    .text()
                    .await
                    .map_err(|_| ApiError::BadRequest("Invalid mimeType field."))?;
                explicit_mime_type = normalize_optional_str(Some(&raw));
            }
            "file" => {
                upload_part_name = field.file_name().map(str::to_owned);
                upload_part_mime = field.content_type().map(str::to_owned);
                let data = field
                    .bytes()
                    .await
                    .map_err(|_| ApiError::BadRequest("Failed to read uploaded file bytes."))?;
                uploaded_bytes = Some(data.to_vec());
            }
            _ => {}
        }
    }

    let bytes = uploaded_bytes.ok_or(ApiError::BadRequest("Uploaded file is required."))?;
    if patient_id.is_empty() || title.is_empty() || title.len() > 200 || bytes.is_empty() {
        return Err(ApiError::BadRequest(
            "patientId, title (1-200 chars), and non-empty file are required.",
        ));
    }

    let raw_name = explicit_file_name
        .or(upload_part_name)
        .unwrap_or_else(|| "patient-file".to_owned());
    let sanitized_name = sanitize_file_name(&raw_name);
    let mime_type = explicit_mime_type
        .or(upload_part_mime)
        .unwrap_or_else(|| "application/octet-stream".to_owned())
        .to_lowercase();

    let file_kind = classify_patient_file(&sanitized_name, &mime_type)
        .ok_or(ApiError::BadRequest("Unsupported file type."))?;
    if bytes.len() > file_kind.max_bytes() {
        return Err(ApiError::BadRequest(
            "Uploaded file exceeds allowed size limit.",
        ));
    }

    validate_upload_content(&bytes, file_kind, &sanitized_name, &mime_type)
        .map_err(ApiError::BadRequest)?;

    let size_bytes =
        i32::try_from(bytes.len()).map_err(|_| ApiError::BadRequest("File size out of range."))?;
    let checksum_sha256 = compute_sha256_hex(&bytes);

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    // Pre-check org demo status & patient access before writing bytes to disk.
    let db_check = state.pool.get().await?;
    let org_row = db_check
        .query_opt(
            r#"SELECT "isDemo" FROM "Organization" WHERE "id" = $1"#,
            &[&auth.session.organization_id],
        )
        .await?
        .ok_or(ApiError::NotFound)?;
    if org_row.get::<_, bool>(0) {
        return Err(ApiError::Forbidden);
    }
    drop(db_check);

    let mut db = state.pool.get().await?;
    let tx_check = db.transaction().await?;
    let patient = find_accessible_patient(&tx_check, &auth, &patient_id)
        .await?
        .ok_or(ApiError::NotFound)?;
    tx_check.rollback().await?;

    let file_id = generate_id("pfile_")?;
    let rand_suffix = generate_id("")?;
    let extension = extension_for(&sanitized_name, &mime_type);
    let safe_org = sanitize_path_segment(&auth.session.organization_id);
    let safe_patient = sanitize_path_segment(&patient.id);
    let storage_name = format!("{file_id}-{rand_suffix}{extension}");
    let storage_key = format!("patient-files/{safe_org}/{safe_patient}/{storage_name}");

    // Commit a discoverable stage before any byte reaches disk. If this process
    // dies between the write and the database commit, cleanup finds the object.
    let stage_id = generate_id("pfst_")?;
    let staged_at = OffsetDateTime::now_utc();
    db.execute(
        r#"INSERT INTO "PatientFileObjectStage"
            ("id", "organizationId", "clinicId", "patientId", "uploadedById",
             "targetPatientFileId", "fileName", "mimeType", "sizeBytes",
             "storageProvider", "storageKey", "checksumSha256", "state",
             "gcAfter", "createdAt", "updatedAt")
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, 'local', $10, $11, 'STAGED',
                   $12, $13, $13)"#,
        &[
            &stage_id,
            &auth.session.organization_id,
            &patient.clinic_id,
            &patient.id,
            &actor_id,
            &file_id,
            &sanitized_name,
            &mime_type,
            &size_bytes,
            &storage_key,
            &checksum_sha256,
            &to_utc_primitive(staged_at + time::Duration::hours(24)),
            &to_utc_primitive(staged_at),
        ],
    )
    .await?;

    let root_for_write = storage_root.clone();
    let key_for_write = storage_key.clone();
    let bytes_for_write = bytes;
    let write_result = tokio::task::spawn_blocking(move || {
        write_private_local_file(&root_for_write, &key_for_write, &bytes_for_write)
    })
    .await
    .map_err(|err| ApiError::from_internal("patient_file_write_join", err))
    .and_then(|result| result);
    if let Err(err) = write_result {
        release_failed_upload(&db, &stage_id, "patient-file-object-write-failed").await;
        return Err(err);
    }

    let file_url = format!("/patient-files/{file_id}");
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let commit_result: ApiResult<()> = async {
        let tx = db.transaction().await?;
        let verified_patient = find_accessible_patient(&tx, &auth, &patient.id)
            .await?
            .ok_or(ApiError::NotFound)?;

        tx.execute(
            r#"INSERT INTO "PatientFile"
                ("id", "organizationId", "clinicId", "patientId", "uploadedById",
                 "category", "title", "url", "fileName", "mimeType", "sizeBytes",
                 "notes", "sourceType", "sourceId", "storageProvider", "storageKey",
                 "checksumSha256", "virusScanStatus", "createdAt", "updatedAt")
               VALUES (
                 $1, $2, $3, $4, $5,
                 $6, $7, $8, $9, $10, $11,
                 $12, 'LOCAL_UPLOAD', $13, 'local', $13,
                 $14, 'NOT_SCANNED', $15, $15
               )"#,
            &[
                &file_id,
                &auth.session.organization_id,
                &verified_patient.clinic_id,
                &verified_patient.id,
                &actor_id,
                &category,
                &title,
                &file_url,
                &sanitized_name,
                &mime_type,
                &size_bytes,
                &notes,
                &storage_key,
                &checksum_sha256,
                &now_p,
            ],
        )
        .await?;

        write_audit_log(
            &tx,
            AuditLogEntry {
                organization_id: &auth.session.organization_id,
                actor_id,
                action: "patient_file.created",
                entity_type: "PatientFile",
                entity_id: Some(&file_id),
                ip_address: client_ip.as_deref(),
                metadata: Some(json!({
                    "patientId": verified_patient.id,
                    "category": category,
                    "sourceType": "LOCAL_UPLOAD",
                    "sizeBytes": size_bytes,
                    "checksumSha256": checksum_sha256,
                })),
            },
        )
        .await?;

        let committed = tx
            .execute(
                r#"UPDATE "PatientFileObjectStage"
                   SET "state" = 'COMMITTED',
                       "committedPatientFileId" = $2,
                       "storedAt" = $3,
                       "committedAt" = $3,
                       "lastErrorCode" = NULL,
                       "updatedAt" = $3
                   WHERE "id" = $1
                     AND "state" = 'STAGED'
                     AND "targetPatientFileId" = $2
                     AND "clinicId" = $4"#,
                &[&stage_id, &file_id, &now_p, &verified_patient.clinic_id],
            )
            .await?;
        if committed != 1 {
            return Err(ApiError::Conflict(
                "The patient record changed during the upload. Please upload the file again.",
            ));
        }

        tx.commit().await?;
        Ok(())
    }
    .await;

    if let Err(err) = commit_result {
        // The commit may have succeeded with only its reply lost, so never unlink
        // here: cleanup deletes the object only while its stage is uncommitted.
        release_failed_upload(&db, &stage_id, "patient-file-domain-commit-failed").await;
        return Err(err);
    }

    Ok((
        StatusCode::CREATED,
        Json(PatientFileCreatedResponse {
            ok: true,
            file_id,
            patient_id: patient.id,
            url: file_url,
            storage_provider: "local".to_owned(),
            file_name: Some(sanitized_name),
            mime_type: Some(mime_type),
            size_bytes: Some(size_bytes),
            checksum_sha256: Some(checksum_sha256),
        }),
    ))
}

/// POST /api/v1/patient-files/governance
pub async fn update_patient_file_governance(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdatePatientFileGovernanceRequest>,
) -> ApiResult<Json<PatientFileGovernanceResponse>> {
    auth.require_view(ViewKey::Journey)?;
    auth.require_action(ActionKey::FileDelete)?;

    let file_id = payload.file_id.trim().to_owned();
    let virus_scan_status = if payload.virus_scan_status.trim().is_empty() {
        "NOT_SCANNED".to_owned()
    } else {
        payload.virus_scan_status.trim().to_uppercase()
    };

    if file_id.is_empty() || !ALLOWED_SCAN_STATUSES.contains(&virus_scan_status.as_str()) {
        return Err(ApiError::BadRequest(
            "Valid fileId and virusScanStatus are required.",
        ));
    }

    let retention_until = match normalize_optional_str(payload.retention_until.as_deref()) {
        None => None,
        Some(raw) => Some(
            parse_optional_timestamp_vietnam(&raw)
                .ok_or(ApiError::BadRequest("Invalid retentionUntil date format."))?,
        ),
    };

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("patient_file", &file_id)]).await?;

    let row = tx
        .query_opt(
            r#"SELECT "id", "patientId", "virusScanStatus", "retentionUntil"
               FROM "PatientFile"
               WHERE "id" = $1
                 AND "organizationId" = $2
               FOR UPDATE"#,
            &[&file_id, &auth.session.organization_id],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_file_id: String = row.get(0);
    let patient_id: String = row.get(1);
    let prev_scan_status: String = row.get(2);
    let prev_retention: Option<OffsetDateTime> = row
        .get::<_, Option<PrimitiveDateTime>>(3)
        .map(PrimitiveDateTime::assume_utc);

    if find_accessible_patient(&tx, &auth, &patient_id)
        .await?
        .is_none()
    {
        return Err(ApiError::NotFound);
    }

    let now_p = to_utc_primitive(OffsetDateTime::now_utc());
    let retention_p = retention_until.map(to_utc_primitive);

    tx.execute(
        r#"UPDATE "PatientFile"
           SET "virusScanStatus" = $1,
               "retentionUntil" = $2,
               "updatedAt" = $3
           WHERE "id" = $4
             AND "organizationId" = $5"#,
        &[
            &virus_scan_status,
            &retention_p,
            &now_p,
            &found_file_id,
            &auth.session.organization_id,
        ],
    )
    .await?;

    let prev_ret_iso = prev_retention.map(format_iso_utc).transpose()?;
    let next_ret_iso = retention_until.map(format_iso_utc).transpose()?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: "patient_file.governance_updated",
            entity_type: "PatientFile",
            entity_id: Some(&found_file_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "patientId": patient_id,
                "previousVirusScanStatus": prev_scan_status,
                "virusScanStatus": virus_scan_status,
                "previousRetentionUntil": prev_ret_iso,
                "retentionUntil": next_ret_iso,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(PatientFileGovernanceResponse {
        ok: true,
        file_id: found_file_id,
        patient_id,
        virus_scan_status,
        retention_until: next_ret_iso,
    }))
}

/// POST /api/v1/patient-files/delete
/// Soft-deletes (`mode: "soft"`, expires retention immediately) or hard-deletes (`mode: "purge"`,
/// default) a patient file while recording a durable `"PatientFilePurgeManifest"` row in the same
/// transaction so physical storage objects are safely purged.
pub async fn delete_patient_file(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<DeletePatientFileRequest>,
) -> ApiResult<Json<DeletePatientFileResponse>> {
    auth.require_view(ViewKey::Journey)?;
    auth.require_action(ActionKey::FileDelete)?;

    let file_id = payload.file_id.trim().to_owned();
    if file_id.is_empty() {
        return Err(ApiError::BadRequest("fileId is required."));
    }

    let mode: &'static str = match payload.mode.as_deref().map(str::trim) {
        None | Some("") | Some("purge") => "purge",
        Some("soft") => "soft",
        _ => {
            return Err(ApiError::BadRequest(
                "Deletion mode must be 'soft' or 'purge'.",
            ));
        }
    };
    let reason = normalize_optional_str(payload.reason.as_deref());

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("patient_file", &file_id)]).await?;

    let row = tx
        .query_opt(
            r#"SELECT
                "id",
                "patientId",
                "sourceType",
                "sourceId",
                "storageProvider",
                "storageKey",
                "previewStorageKey",
                "thumbnailStorageKey"
               FROM "PatientFile"
               WHERE "id" = $1
                 AND "organizationId" = $2
               FOR UPDATE"#,
            &[&file_id, &auth.session.organization_id],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_file_id: String = row.get(0);
    let patient_id: String = row.get(1);
    let source_type: Option<String> = row.get(2);
    let source_id: Option<String> = row.get(3);
    let storage_provider: Option<String> = row.get(4);
    let storage_key: Option<String> = row.get(5);
    let preview_storage_key: Option<String> = row.get(6);
    let thumbnail_storage_key: Option<String> = row.get(7);

    if find_accessible_patient(&tx, &auth, &patient_id)
        .await?
        .is_none()
    {
        return Err(ApiError::NotFound);
    }

    let now_p = to_utc_primitive(OffsetDateTime::now_utc());
    let mut purge_manifest_id: Option<String> = None;

    if mode == "soft" {
        tx.execute(
            r#"UPDATE "PatientFile"
               SET "retentionUntil" = $1, "updatedAt" = $1
               WHERE "id" = $2 AND "organizationId" = $3"#,
            &[&now_p, &found_file_id, &auth.session.organization_id],
        )
        .await?;
    } else {
        let effective_provider =
            resolve_object_provider(storage_provider.as_deref(), source_type.as_deref());
        let effective_key = storage_key.as_deref().or(source_id.as_deref());

        if let (Some(provider), Some(key)) = (effective_provider, effective_key) {
            let manifest_id = insert_purge_manifest(
                &tx,
                &auth.session.organization_id,
                provider,
                key,
                preview_storage_key.as_deref(),
                thumbnail_storage_key.as_deref(),
                now_p,
            )
            .await?;
            purge_manifest_id = Some(manifest_id);
        }

        tx.execute(
            r#"DELETE FROM "PatientFile"
               WHERE "id" = $1 AND "organizationId" = $2"#,
            &[&found_file_id, &auth.session.organization_id],
        )
        .await?;
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: if mode == "soft" {
                "patient_file.soft_deleted"
            } else {
                "patient_file.deleted"
            },
            entity_type: "PatientFile",
            entity_id: Some(&found_file_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "patientId": patient_id,
                "mode": mode,
                "reason": reason,
                "purgeManifestId": purge_manifest_id,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(DeletePatientFileResponse {
        ok: true,
        file_id: found_file_id,
        patient_id,
        mode,
        purge_manifest_id,
    }))
}

// ============================================================================
// Patient File Authenticated Download Handler
// ============================================================================

/// GET /api/v1/patient-files/{file_id}
///
/// Mirrors `src/app/(app)/patient-files/[fileId]/route.ts`:
/// - Enforces RBAC (`ViewKey::Journey` or `ViewKey::PatientApp`)
/// - Verifies org/clinic/patient IDOR scope (including portal patient ownership)
/// - Enforces retention expiration (`retentionUntil <= now` -> 404)
/// - Enforces virus scan status policy (`QUARANTINED`/`INFECTED` or unscanned for non-admins -> 423 + audit log)
/// - Enforces canonical path containment inside `config.patient_file_storage_dir` (no traversal/symlinks)
/// - Verifies SHA-256 checksum on original file downloads before streaming bytes
/// - Sets `Content-Disposition`, `X-Content-Type-Options: nosniff`, `Cache-Control: private, no-store`
pub async fn download_patient_file(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(file_id): Path<String>,
    Query(query): Query<DownloadPatientFileQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    if !auth.can_access_view(ViewKey::Journey) && !auth.can_access_view(ViewKey::PatientApp) {
        return Err(ApiError::Forbidden);
    }

    let trimmed_file_id = file_id.trim().to_owned();
    if trimmed_file_id.is_empty() {
        return Err(ApiError::NotFound);
    }

    let variant = match query.variant.as_deref().map(str::trim) {
        Some("preview") => Some("preview"),
        Some("thumbnail") => Some("thumbnail"),
        None | Some("") => None,
        Some(_) => return Err(ApiError::BadRequest("Unsupported file variant.")),
    };

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let row = tx
        .query_opt(
            r#"SELECT
                "id",
                "organizationId",
                "clinicId",
                "patientId",
                "title",
                "fileName",
                "mimeType",
                "previewMimeType",
                "previewStorageKey",
                "thumbnailMimeType",
                "thumbnailStorageKey",
                "sourceId",
                "sourceType",
                "storageProvider",
                "storageKey",
                "checksumSha256",
                "virusScanStatus",
                "retentionUntil"
               FROM "PatientFile"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND (
                     "sourceType" IN ('LOCAL_UPLOAD', 'R2_UPLOAD')
                     OR "storageProvider" IN ('local', 'r2')
                 )"#,
            &[&trimmed_file_id, &auth.session.organization_id],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_id: String = row.get(0);
    let org_id: String = row.get(1);
    let clinic_id: String = row.get(2);
    let patient_id: String = row.get(3);
    let title: String = row.get(4);
    let file_name: Option<String> = row.get(5);
    let mime_type: Option<String> = row.get(6);
    let preview_mime_type: Option<String> = row.get(7);
    let preview_storage_key: Option<String> = row.get(8);
    let thumbnail_mime_type: Option<String> = row.get(9);
    let thumbnail_storage_key: Option<String> = row.get(10);
    let source_id: Option<String> = row.get(11);
    let source_type: Option<String> = row.get(12);
    let storage_provider: Option<String> = row.get(13);
    let storage_key: Option<String> = row.get(14);
    let checksum_sha256: Option<String> = row.get(15);
    let virus_scan_status: String = row.get(16);
    let retention_until: Option<OffsetDateTime> = row
        .get::<_, Option<PrimitiveDateTime>>(17)
        .map(PrimitiveDateTime::assume_utc);

    if find_accessible_patient(&tx, &auth, &patient_id)
        .await?
        .is_none()
    {
        return Err(ApiError::NotFound);
    }

    if source_id.is_none() && storage_key.is_none() {
        return Err(ApiError::NotFound);
    }

    let now = OffsetDateTime::now_utc();
    if retention_until.is_some_and(|ret| ret <= now) {
        return Err(ApiError::NotFound);
    }

    if !can_serve_patient_file(&auth, &virus_scan_status) {
        write_audit_log(
            &tx,
            AuditLogEntry {
                organization_id: &org_id,
                actor_id,
                action: "patient_file.blocked",
                entity_type: "PatientFile",
                entity_id: Some(&found_id),
                ip_address: client_ip.as_deref(),
                metadata: Some(json!({
                    "clinicId": clinic_id,
                    "patientId": patient_id,
                    "virusScanStatus": virus_scan_status,
                    "variant": variant.unwrap_or("original"),
                })),
            },
        )
        .await?;
        tx.commit().await?;

        let mut blocked_resp =
            (StatusCode::LOCKED, "File is not cleared for access.").into_response();
        blocked_resp
            .headers_mut()
            .insert(CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
        blocked_resp
            .headers_mut()
            .insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
        return Ok(blocked_resp);
    }

    let provider = resolve_object_provider(storage_provider.as_deref(), source_type.as_deref())
        .ok_or(ApiError::NotFound)?;

    let (selected_key, selected_mime, verify_original_checksum) = match variant {
        Some("preview") => {
            if let Some(ref pk) = preview_storage_key {
                (
                    pk.as_str(),
                    preview_mime_type.as_deref().or(mime_type.as_deref()),
                    false,
                )
            } else {
                (
                    storage_key
                        .as_deref()
                        .or(source_id.as_deref())
                        .ok_or(ApiError::NotFound)?,
                    mime_type.as_deref(),
                    true,
                )
            }
        }
        Some("thumbnail") => {
            if let Some(ref tk) = thumbnail_storage_key {
                (
                    tk.as_str(),
                    thumbnail_mime_type.as_deref().or(mime_type.as_deref()),
                    false,
                )
            } else {
                (
                    storage_key
                        .as_deref()
                        .or(source_id.as_deref())
                        .ok_or(ApiError::NotFound)?,
                    mime_type.as_deref(),
                    true,
                )
            }
        }
        _ => (
            storage_key
                .as_deref()
                .or(source_id.as_deref())
                .ok_or(ApiError::NotFound)?,
            mime_type.as_deref(),
            true,
        ),
    };

    let bytes = crate::object_storage::read_object(
        provider,
        state.config.patient_file_storage_dir.clone(),
        selected_key.to_owned(),
    )
    .await?;

    if verify_original_checksum
        && let Some(ref expected_hex) = checksum_sha256
        && !verify_sha256_constant_time(&bytes, expected_hex)
    {
        return Err(ApiError::from_internal(
            "patient_file_checksum_mismatch",
            "stored object digest mismatch",
        ));
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &org_id,
            actor_id,
            action: "patient_file.viewed",
            entity_type: "PatientFile",
            entity_id: Some(&found_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "clinicId": clinic_id,
                "patientId": patient_id,
                "variant": variant.unwrap_or("original"),
                "virusScanStatus": virus_scan_status,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    let effective_mime = selected_mime.unwrap_or("application/octet-stream");
    let disposition_kind = content_disposition_for(Some(effective_mime));
    let download_name = file_name.as_deref().unwrap_or(&title);
    let encoded_name = encode_rfc5987(download_name);
    let disposition_val = format!("{disposition_kind}; filename*=UTF-8''{encoded_name}");
    let content_len = bytes.len();

    let mut response = Response::builder()
        .status(StatusCode::OK)
        .header(CACHE_CONTROL, HeaderValue::from_static("private, no-store"))
        .header(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"))
        .header(
            CONTENT_DISPOSITION,
            HeaderValue::from_str(&disposition_val)
                .map_err(|err| ApiError::from_internal("content_disposition_header", err))?,
        )
        .header(
            CONTENT_TYPE,
            HeaderValue::from_str(effective_mime)
                .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream")),
        )
        .header(
            CONTENT_LENGTH,
            HeaderValue::from_str(&content_len.to_string())
                .map_err(|err| ApiError::from_internal("content_length_header", err))?,
        )
        .body(Body::from(bytes))
        .map_err(|err| ApiError::from_internal("download_response_build", err))?;

    // Ensure strict no-store header even if middleware does not wrap this handler.
    response
        .headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("private, no-store"));

    Ok(response)
}

// ============================================================================
// Private Local Storage & Containment Helpers
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatientFileKind {
    Image,
    Pdf,
    Video,
    Model3d,
    Document,
}

impl PatientFileKind {
    pub const fn max_bytes(self) -> usize {
        match self {
            Self::Image => LIMIT_IMAGE_BYTES,
            Self::Pdf => LIMIT_PDF_BYTES,
            Self::Video => LIMIT_VIDEO_BYTES,
            Self::Model3d => LIMIT_MODEL3D_BYTES,
            Self::Document => LIMIT_DOCUMENT_BYTES,
        }
    }
}

pub fn classify_patient_file(file_name: &str, mime_type: &str) -> Option<PatientFileKind> {
    let mime = mime_type.trim().to_lowercase();
    let ext = extension_from_name(file_name);

    if matches!(
        mime.as_str(),
        "image/gif" | "image/heic" | "image/jpeg" | "image/png" | "image/webp"
    ) {
        return Some(PatientFileKind::Image);
    }

    if mime == "application/pdf" || ext == ".pdf" {
        return Some(PatientFileKind::Pdf);
    }

    if mime.starts_with("video/") || matches!(ext.as_str(), ".mov" | ".mp4") {
        return Some(PatientFileKind::Video);
    }

    if mime.starts_with("model/")
        || matches!(
            ext.as_str(),
            ".3mf" | ".glb" | ".gltf" | ".obj" | ".ply" | ".stl" | ".zip"
        )
    {
        return Some(PatientFileKind::Model3d);
    }

    if matches!(
        ext.as_str(),
        ".doc" | ".docx" | ".ppt" | ".pptx" | ".xls" | ".xlsx"
    ) || mime.starts_with("application/vnd.openxmlformats-officedocument.")
        || mime == "application/msword"
    {
        return Some(PatientFileKind::Document);
    }

    None
}

pub fn validate_upload_content(
    bytes: &[u8],
    file_kind: PatientFileKind,
    file_name: &str,
    mime_type: &str,
) -> Result<(), &'static str> {
    if bytes.is_empty() {
        return Err("Empty file is not allowed.");
    }

    let prefix_len = bytes.len().min(512);
    let leading_raw = String::from_utf8_lossy(&bytes[..prefix_len]);
    let leading = leading_raw
        .trim_start_matches('\u{feff}')
        .trim_start()
        .to_lowercase();

    if leading.starts_with("<svg")
        || leading.starts_with("<!doctype html")
        || leading.starts_with("<html")
        || leading.starts_with("<script")
    {
        return Err("Active web content is not allowed.");
    }

    match file_kind {
        PatientFileKind::Image => {
            let detected = detect_image_mime_type(bytes);
            if detected != Some(mime_type) {
                return Err("Image content does not match its declared MIME type.");
            }
        }
        PatientFileKind::Pdf => {
            if bytes.len() < 5 || &bytes[..5] != b"%PDF-" {
                return Err("Invalid PDF file signature.");
            }
        }
        PatientFileKind::Video => {
            if !has_iso_base_media_signature(bytes) {
                return Err("Invalid video file signature.");
            }
        }
        PatientFileKind::Document => {
            let ext = extension_from_name(file_name);
            if matches!(ext.as_str(), ".docx" | ".pptx" | ".xlsx") && !has_zip_signature(bytes) {
                return Err("Invalid Open XML document signature.");
            }
            if matches!(ext.as_str(), ".doc" | ".ppt" | ".xls")
                && !has_ole_compound_signature(bytes)
            {
                return Err("Invalid legacy Office document signature.");
            }
        }
        PatientFileKind::Model3d => {}
    }

    Ok(())
}

fn detect_image_mime_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 3 && bytes[0] == 0xff && bytes[1] == 0xd8 && bytes[2] == 0xff {
        return Some("image/jpeg");
    }
    if bytes.len() >= 8 && bytes[..8] == [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a] {
        return Some("image/png");
    }
    if bytes.len() >= 6 && (&bytes[..6] == b"GIF87a" || &bytes[..6] == b"GIF89a") {
        return Some("image/gif");
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if has_iso_base_media_signature(bytes) {
        let brand = std::str::from_utf8(&bytes[8..12])
            .ok()?
            .to_ascii_lowercase();
        if matches!(
            brand.as_str(),
            "heic" | "heix" | "hevc" | "hevx" | "mif1" | "msf1"
        ) {
            return Some("image/heic");
        }
    }
    None
}

fn has_iso_base_media_signature(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && &bytes[4..8] == b"ftyp"
}

fn has_zip_signature(bytes: &[u8]) -> bool {
    bytes.len() >= 4
        && bytes[0] == 0x50
        && bytes[1] == 0x4b
        && matches!(bytes[2], 0x03 | 0x05 | 0x07)
        && matches!(bytes[3], 0x04 | 0x06 | 0x08)
}

fn has_ole_compound_signature(bytes: &[u8]) -> bool {
    bytes.len() >= 8 && bytes[..8] == [0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1]
}

pub fn parse_safe_storage_segments(storage_key: &str) -> Result<Vec<String>, ApiError> {
    let normalized = storage_key.replace('\\', "/");
    let stripped = normalized
        .strip_prefix("patient-files/")
        .unwrap_or(&normalized);

    if stripped.is_empty() || stripped.starts_with('/') {
        return Err(ApiError::NotFound);
    }

    let mut segments = Vec::new();
    for part in stripped.split('/') {
        if part.is_empty()
            || part == "."
            || part == ".."
            || part
                .bytes()
                .any(|b| b <= 0x1f || b == 0x7f || b == b':' || b == b'\\')
        {
            return Err(ApiError::NotFound);
        }
        segments.push(part.to_owned());
    }

    if segments.is_empty() {
        return Err(ApiError::NotFound);
    }

    Ok(segments)
}

pub fn write_private_local_file(
    storage_root: &FsPath,
    storage_key: &str,
    bytes: &[u8],
) -> ApiResult<PathBuf> {
    let segments = parse_safe_storage_segments(storage_key)?;
    ensure_private_dir(storage_root)?;
    let canonical_root = fs::canonicalize(storage_root)
        .map_err(|err| ApiError::from_internal("storage_root_canonicalize", err))?;

    let mut current = canonical_root.clone();
    let dir_count = segments.len().saturating_sub(1);
    for segment in &segments[..dir_count] {
        current.push(segment);
        match fs::symlink_metadata(&current) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.is_dir() {
                    return Err(ApiError::Forbidden);
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                create_single_private_dir(&current)?;
            }
            Err(err) => {
                return Err(ApiError::from_internal("storage_dir_stat", err));
            }
        }
    }

    let canonical_parent = fs::canonicalize(&current)
        .map_err(|err| ApiError::from_internal("storage_parent_canonicalize", err))?;
    if !canonical_parent.starts_with(&canonical_root) {
        return Err(ApiError::Forbidden);
    }

    let file_segment = segments
        .last()
        .ok_or(ApiError::BadRequest("Invalid storage key."))?;
    let target = canonical_parent.join(file_segment);
    if !target.starts_with(&canonical_root) || target == canonical_root {
        return Err(ApiError::Forbidden);
    }

    let mut open_opts = OpenOptions::new();
    open_opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open_opts.mode(0o600);
    }

    let mut file = open_opts
        .open(&target)
        .map_err(|err| ApiError::from_internal("storage_file_create", err))?;
    file.write_all(bytes)
        .map_err(|err| ApiError::from_internal("storage_file_write", err))?;
    file.sync_all()
        .map_err(|err| ApiError::from_internal("storage_file_sync", err))?;

    Ok(target)
}

pub fn read_private_local_file(storage_root: &FsPath, storage_key: &str) -> ApiResult<Vec<u8>> {
    let target = resolve_existing_contained_file(storage_root, storage_key)?;
    fs::read(&target).map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            ApiError::NotFound
        } else {
            ApiError::from_internal("storage_file_read", err)
        }
    })
}

pub fn delete_private_local_file(storage_root: &FsPath, storage_key: &str) -> ApiResult<()> {
    let target = resolve_existing_contained_file(storage_root, storage_key)?;
    match fs::remove_file(&target) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(ApiError::from_internal("storage_file_delete", err)),
    }
}

pub fn resolve_existing_contained_file(
    storage_root: &FsPath,
    storage_key: &str,
) -> ApiResult<PathBuf> {
    let segments = parse_safe_storage_segments(storage_key)?;
    let root_meta = fs::symlink_metadata(storage_root).map_err(|_| ApiError::NotFound)?;
    if root_meta.file_type().is_symlink() || !root_meta.is_dir() {
        return Err(ApiError::NotFound);
    }
    let canonical_root = fs::canonicalize(storage_root).map_err(|_| ApiError::NotFound)?;

    let mut walk = canonical_root.clone();
    for (idx, segment) in segments.iter().enumerate() {
        walk.push(segment);
        let meta = fs::symlink_metadata(&walk).map_err(|_| ApiError::NotFound)?;
        if meta.file_type().is_symlink() {
            return Err(ApiError::NotFound);
        }
        let is_last = idx + 1 == segments.len();
        if is_last {
            if !meta.is_file() {
                return Err(ApiError::NotFound);
            }
        } else if !meta.is_dir() {
            return Err(ApiError::NotFound);
        }
    }

    let canonical_target = fs::canonicalize(&walk).map_err(|_| ApiError::NotFound)?;
    if canonical_target == canonical_root || !canonical_target.starts_with(&canonical_root) {
        return Err(ApiError::NotFound);
    }

    // Double check there are no relative parent components remaining.
    if canonical_target
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return Err(ApiError::NotFound);
    }

    Ok(canonical_target)
}

fn ensure_private_dir(path: &FsPath) -> ApiResult<()> {
    if path.exists() {
        let meta = fs::symlink_metadata(path)
            .map_err(|err| ApiError::from_internal("storage_root_stat", err))?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err(ApiError::ServiceUnavailable);
        }
        return Ok(());
    }
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .create(path)
        .map_err(|err| ApiError::from_internal("storage_root_mkdir", err))
}

#[allow(unused_mut)]
fn create_single_private_dir(path: &FsPath) -> ApiResult<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    match builder.create(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(err) => Err(ApiError::from_internal("storage_subdir_mkdir", err)),
    }
}

pub fn compute_sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

pub fn verify_sha256_constant_time(bytes: &[u8], expected_hex: &str) -> bool {
    let expected_lower = expected_hex.trim().to_ascii_lowercase();
    if expected_lower.len() != 64 {
        return false;
    }
    let actual = compute_sha256_hex(bytes);
    bool::from(actual.as_bytes().ct_eq(expected_lower.as_bytes()))
}

// ============================================================================
// Database & Policy Helpers
// ============================================================================

struct ScopedPatient {
    id: String,
    clinic_id: String,
}

async fn find_accessible_patient(
    tx: &Transaction<'_>,
    auth: &AuthContext,
    patient_id: &str,
) -> ApiResult<Option<ScopedPatient>> {
    let org_id = &auth.session.organization_id;
    let user_id = &auth.session.user_id;

    let row = if auth.session.role == AppRole::Patient {
        tx.query_opt(
            r#"SELECT "id", "clinicId"
               FROM "Patient"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "portalUserId" = $3"#,
            &[&patient_id, org_id, user_id],
        )
        .await?
    } else if has_any_role(auth.session.role_context(), APPOINTMENT_ACCESS_ROLES) {
        let now = OffsetDateTime::now_utc();
        let window_from = to_utc_primitive(now - Duration::days(30));
        let window_to = to_utc_primitive(now + Duration::days(7));
        tx.query_opt(
            r#"SELECT p."id", p."clinicId"
               FROM "Patient" p
               WHERE p."id" = $1
                 AND p."organizationId" = $2
                 AND (
                     p."clinicId" = ANY($3)
                     OR EXISTS (
                         SELECT 1
                         FROM "Appointment" a
                         WHERE a."patientId" = p."id"
                           AND a."providerId" = $4
                           AND a."startsAt" >= $5
                           AND a."startsAt" <= $6
                           AND a."status" NOT IN (
                               'CANCELLED'::"AppointmentStatus",
                               'NO_SHOW'::"AppointmentStatus"
                           )
                     )
                     OR EXISTS (
                         SELECT 1
                         FROM "TreatmentService" ts
                         WHERE ts."patientId" = p."id"
                           AND ts."createdById" = $4
                     )
                     OR EXISTS (
                         SELECT 1
                         FROM "TreatmentService" ts
                         JOIN "TreatmentServiceProgressEvent" pe
                           ON pe."treatmentServiceId" = ts."id"
                         WHERE ts."patientId" = p."id"
                           AND (
                               pe."consultantId" = $4
                               OR pe."performedById" = $4
                               OR pe."clinicalSupportId" = $4
                               OR pe."assistantPrimaryId" = $4
                               OR pe."assistantSecondaryId" = $4
                           )
                     )
                 )"#,
            &[
                &patient_id,
                org_id,
                &auth.accessible_clinic_ids,
                user_id,
                &window_from,
                &window_to,
            ],
        )
        .await?
    } else {
        tx.query_opt(
            r#"SELECT "id", "clinicId"
               FROM "Patient"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)"#,
            &[&patient_id, org_id, &auth.accessible_clinic_ids],
        )
        .await?
    };

    Ok(row.map(|r| ScopedPatient {
        id: r.get(0),
        clinic_id: r.get(1),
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

/// Makes a failed upload eligible for the next cleanup run. If this update is lost
/// too, the stage still expires after 24 hours.
async fn release_failed_upload(db: &deadpool_postgres::Object, stage_id: &str, error_code: &str) {
    let now = to_utc_primitive(OffsetDateTime::now_utc());
    let released = db
        .execute(
            r#"UPDATE "PatientFileObjectStage"
               SET "state" = 'GC_PENDING', "gcAfter" = $2, "lastErrorCode" = $3, "updatedAt" = $2
               WHERE "id" = $1 AND "state" = 'STAGED'"#,
            &[&stage_id, &now, &error_code],
        )
        .await;
    if released.is_err() {
        eprintln!("patient_file_stage_release_failed stage={stage_id}");
    }
}

async fn insert_purge_manifest(
    tx: &Transaction<'_>,
    organization_id: &str,
    storage_provider: &str,
    storage_key: &str,
    preview_storage_key: Option<&str>,
    thumbnail_storage_key: Option<&str>,
    available_at: PrimitiveDateTime,
) -> ApiResult<String> {
    let manifest_id = generate_id("pmnf_")?;
    tx.execute(
        r#"INSERT INTO "PatientFilePurgeManifest"
            ("id", "organizationId", "storageProvider", "storageKey",
             "previewStorageKey", "thumbnailStorageKey", "state",
             "availableAt", "createdAt", "updatedAt")
           VALUES ($1, $2, $3, $4, $5, $6, 'PENDING', $7, $7, $7)"#,
        &[
            &manifest_id,
            &organization_id,
            &storage_provider,
            &storage_key,
            &preview_storage_key,
            &thumbnail_storage_key,
            &available_at,
        ],
    )
    .await?;
    Ok(manifest_id)
}

fn can_mutate_forms(auth: &AuthContext) -> bool {
    has_any_role(auth.session.role_context(), MUTABLE_FORMS_ROLES)
}

pub fn can_serve_patient_file(auth: &AuthContext, virus_scan_status: &str) -> bool {
    let status = if virus_scan_status.is_empty() {
        "NOT_SCANNED"
    } else {
        virus_scan_status
    };

    if matches!(status, "QUARANTINED" | "INFECTED") {
        return false;
    }

    if matches!(status, "CLEAN" | "EXTERNAL_URL") {
        return true;
    }

    has_any_role(auth.session.role_context(), FILE_ADMIN_ROLES)
}

fn resolve_object_provider(
    storage_provider: Option<&str>,
    source_type: Option<&str>,
) -> Option<&'static str> {
    match storage_provider {
        Some("local") => Some("local"),
        Some("r2") => Some("r2"),
        Some(_) => None,
        None => match source_type {
            Some("LOCAL_UPLOAD") => Some("local"),
            Some("R2_UPLOAD") => Some("r2"),
            _ => None,
        },
    }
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

pub fn normalize_external_file_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 || trimmed.bytes().any(|b| b <= 0x20 || b == 0x7f)
    {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        let rest = if lower.starts_with("https://") {
            &trimmed[8..]
        } else {
            &trimmed[7..]
        };
        let host_part = rest.split('/').next().unwrap_or_default();
        if host_part.is_empty() || host_part.starts_with('.') {
            return None;
        }
        Some(trimmed.to_owned())
    } else {
        None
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

fn sanitize_file_name(file_name: &str) -> String {
    let filtered: String = file_name
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | '-' | ' '))
        .collect();
    let collapsed = filtered.split_whitespace().collect::<Vec<_>>().join("-");
    let truncated: String = collapsed.chars().take(120).collect();
    if truncated.is_empty() || truncated == "." || truncated == ".." {
        "patient-file".to_owned()
    } else {
        truncated
    }
}

fn sanitize_path_segment(value: &str) -> String {
    let cleaned: String = value
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
                ch
            } else {
                '_'
            }
        })
        .take(80)
        .collect();
    if cleaned.is_empty() {
        "unknown".to_owned()
    } else {
        cleaned
    }
}

fn extension_from_name(file_name: &str) -> String {
    let lower = file_name.to_ascii_lowercase();
    let Some((_, ext)) = lower.rsplit_once('.') else {
        return String::new();
    };
    if (1..=8).contains(&ext.len()) && ext.bytes().all(|b| b.is_ascii_alphanumeric()) {
        format!(".{ext}")
    } else {
        String::new()
    }
}

fn extension_for(file_name: &str, mime_type: &str) -> String {
    let mapped = match mime_type {
        "application/3mf" => ".3mf",
        "application/msword" => ".doc",
        "application/pdf" => ".pdf",
        "application/vnd.ms-excel" => ".xls",
        "application/vnd.ms-powerpoint" => ".ppt",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation" => ".pptx",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => ".xlsx",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => ".docx",
        "image/gif" => ".gif",
        "image/heic" => ".heic",
        "image/jpeg" => ".jpg",
        "image/png" => ".png",
        "image/webp" => ".webp",
        "model/gltf-binary" => ".glb",
        "model/gltf+json" => ".gltf",
        "model/obj" => ".obj",
        "model/stl" => ".stl",
        "video/mp4" => ".mp4",
        "video/quicktime" => ".mov",
        _ => "",
    };
    if !mapped.is_empty() {
        return mapped.to_owned();
    }
    extension_from_name(file_name)
}

fn content_disposition_for(mime_type: Option<&str>) -> &'static str {
    match mime_type {
        Some(m) if m.starts_with("image/") || m == "application/pdf" => "inline",
        _ => "attachment",
    }
}

pub fn encode_rfc5987(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        let is_attr_char = byte.is_ascii_alphanumeric()
            || matches!(
                *byte,
                b'!' | b'#' | b'$' | b'&' | b'+' | b'-' | b'.' | b'^' | b'_' | b'`' | b'|' | b'~'
            );
        if is_attr_char {
            out.push(char::from(*byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn parse_optional_timestamp_vietnam(raw: &str) -> Option<OffsetDateTime> {
    if let Ok(dt) = OffsetDateTime::parse(raw, &Rfc3339) {
        return Some(dt);
    }
    let parts: Vec<&str> = raw.split('-').collect();
    if parts.len() != 3 {
        return None;
    }
    let year: i32 = parts[0].parse().ok()?;
    let month_u8: u8 = parts[1].parse().ok()?;
    let day: u8 = parts[2].parse().ok()?;
    let month = Month::try_from(month_u8).ok()?;
    let date = Date::from_calendar_date(year, month, day).ok()?;
    Some(
        date.with_time(time!(00:00:00))
            .assume_offset(offset!(+07:00)),
    )
}

fn normalize_optional_str(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn database_actor_id(user_id: &str) -> Option<&str> {
    if user_id.starts_with("demo-") {
        None
    } else {
        Some(user_id)
    }
}

fn format_iso_utc(dt: OffsetDateTime) -> ApiResult<String> {
    dt.format(&Rfc3339)
        .map_err(|err| ApiError::from_internal("format_iso_utc", err))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::permissions::RoleAssignment;
    use crate::session::AppSession;

    fn auth_for_role(role: AppRole) -> AuthContext {
        let session = AppSession {
            session_id: "sid_1".to_owned(),
            user_id: "user_1".to_owned(),
            email: "user@example.com".to_owned(),
            full_name: "Test User".to_owned(),
            role,
            roles: vec![role],
            role_assignments: vec![RoleAssignment {
                role,
                organization_id: "org_1".to_owned(),
                clinic_id: None,
            }],
            organization_id: "org_1".to_owned(),
            organization_name: "Test Org".to_owned(),
            organization_slug: Some("test".to_owned()),
            organization_domain: None,
            is_demo: false,
            workspace_expires_at: None,
            clinic_ids: vec!["clinic_1".to_owned()],
            clinics: Vec::new(),
            active_clinic_id: Some("clinic_1".to_owned()),
            expires_at: 1_900_000_000_000,
        };
        AuthContext {
            session,
            effective_roles: vec![role],
            accessible_clinic_ids: vec!["clinic_1".to_owned()],
        }
    }

    #[test]
    fn magic_byte_and_active_content_validation_blocks_spoofed_uploads() {
        let valid_png = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00];
        assert!(
            validate_upload_content(&valid_png, PatientFileKind::Image, "xray.png", "image/png")
                .is_ok()
        );
        assert!(
            validate_upload_content(&valid_png, PatientFileKind::Image, "xray.jpg", "image/jpeg")
                .is_err()
        );

        let svg_payload =
            b"<svg xmlns='http://www.w3.org/2000/svg'><script>alert(1)</script></svg>";
        assert!(
            validate_upload_content(svg_payload, PatientFileKind::Image, "x.png", "image/png")
                .is_err()
        );

        let html_payload = b"  <!DOCTYPE html><html><script>evil()</script></html>";
        assert!(
            validate_upload_content(
                html_payload,
                PatientFileKind::Pdf,
                "consent.pdf",
                "application/pdf"
            )
            .is_err()
        );

        let valid_pdf = b"%PDF-1.7\n1 0 obj\n<<>>\nendobj\n";
        assert!(
            validate_upload_content(
                valid_pdf,
                PatientFileKind::Pdf,
                "consent.pdf",
                "application/pdf"
            )
            .is_ok()
        );

        let fake_pdf = b"NOT-A-PDF-HEADER";
        assert!(
            validate_upload_content(
                fake_pdf,
                PatientFileKind::Pdf,
                "consent.pdf",
                "application/pdf"
            )
            .is_err()
        );
    }

    #[test]
    fn path_traversal_segments_are_rejected_and_local_roundtrip_verifies_sha256() {
        assert!(parse_safe_storage_segments("../etc/passwd").is_err());
        assert!(parse_safe_storage_segments("patient-files/../../secret").is_err());
        assert!(parse_safe_storage_segments("/absolute/path.png").is_err());
        assert!(parse_safe_storage_segments("org_1/pat_1/file\0.png").is_err());
        assert!(parse_safe_storage_segments("C:/Windows/win.ini").is_err());

        let unique = generate_id("test_pf_").unwrap();
        let root = std::env::temp_dir().join(unique);
        fs::create_dir_all(&root).unwrap();

        let key = "patient-files/org_1/pat_1/pfile_1-abc.pdf";
        let payload = b"%PDF-1.7\npatient-record-bytes";
        let written = write_private_local_file(&root, key, payload).unwrap();
        assert!(written.starts_with(fs::canonicalize(&root).unwrap()));

        let read_back = read_private_local_file(&root, key).unwrap();
        assert_eq!(read_back, payload);

        let digest = compute_sha256_hex(payload);
        assert!(verify_sha256_constant_time(&read_back, &digest));
        assert!(!verify_sha256_constant_time(b"tampered", &digest));

        delete_private_local_file(&root, key).unwrap();
        assert!(read_private_local_file(&root, key).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn virus_scan_policy_blocks_quarantined_and_unscanned_for_non_admins() {
        let dentist = auth_for_role(AppRole::Dentist);
        let owner = auth_for_role(AppRole::Owner);

        assert!(can_serve_patient_file(&dentist, "CLEAN"));
        assert!(!can_serve_patient_file(&dentist, "NOT_SCANNED"));
        assert!(can_serve_patient_file(&owner, "NOT_SCANNED"));
        assert!(!can_serve_patient_file(&owner, "QUARANTINED"));
        assert!(!can_serve_patient_file(&owner, "INFECTED"));
    }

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

    #[test]
    fn rfc5987_encoding_and_vietnam_date_parsing_work() {
        let encoded = encode_rfc5987("Hồ sơ (1).pdf");
        assert!(encoded.contains("%281%29.pdf"));
        assert!(!encoded.contains(' '));

        let parsed = parse_optional_timestamp_vietnam("2026-12-31").unwrap();
        assert_eq!(parsed.year(), 2026);
        assert_eq!(parsed.offset(), offset!(+07:00));
        assert!(parse_optional_timestamp_vietnam("2026-02-30").is_none());
    }
}
