use crate::AppState;
use crate::access::find_accessible_patient;
use crate::db::{AuditLogEntry, database_actor_id, generate_id, to_utc_primitive, write_audit_log};
use crate::error::{ApiError, ApiResult};
use crate::input::non_empty;
use crate::permissions::{ActionKey, ViewKey};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use crate::uploads::{
    PatientFileDetails, PatientFileOwner, UploadedFile, commit_staged_patient_file,
    ensure_uploads_allowed, release_failed_upload, stage_patient_file, storage_root,
};
use axum::Json;
use axum::extract::{Multipart, State};
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use time::OffsetDateTime;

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
    let category = non_empty(payload.category.as_deref())
        .map(str::to_owned)
        .unwrap_or_else(|| "CLINICAL_IMAGE".to_owned());
    let safe_url = normalize_external_file_url(&payload.url).ok_or(ApiError::BadRequest(
        "Only valid http:// or https:// URLs are allowed.",
    ))?;

    if patient_id.is_empty() || title.is_empty() || title.len() > 200 {
        return Err(ApiError::BadRequest(
            "patientId, title (1-200 chars), and a valid external URL are required.",
        ));
    }

    let file_name = non_empty(payload.file_name.as_deref()).map(str::to_owned);
    let mime_type = non_empty(payload.mime_type.as_deref()).map(str::to_owned);
    let notes = non_empty(payload.notes.as_deref()).map(str::to_owned);
    let source_type = non_empty(payload.source_type.as_deref())
        .map(str::to_owned)
        .unwrap_or_else(|| "EXTERNAL_URL".to_owned());
    let source_id = non_empty(payload.source_id.as_deref()).map(str::to_owned);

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

    let storage_root = storage_root(&state)?;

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
                notes = non_empty(Some(&raw)).map(str::to_owned);
            }
            "fileName" => {
                let raw = field
                    .text()
                    .await
                    .map_err(|_| ApiError::BadRequest("Invalid fileName field."))?;
                explicit_file_name = non_empty(Some(&raw)).map(str::to_owned);
            }
            "mimeType" => {
                let raw = field
                    .text()
                    .await
                    .map_err(|_| ApiError::BadRequest("Invalid mimeType field."))?;
                explicit_mime_type = non_empty(Some(&raw)).map(str::to_owned);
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
    let file = UploadedFile::checked(
        &explicit_file_name.or(upload_part_name).unwrap_or_default(),
        explicit_mime_type.or(upload_part_mime).as_deref(),
        bytes,
    )?;

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let mut db = state.pool.get().await?;
    ensure_uploads_allowed(&db, &auth).await?;
    let tx_check = db.transaction().await?;
    let patient = find_accessible_patient(&tx_check, &auth, &patient_id)
        .await?
        .ok_or(ApiError::NotFound)?;
    tx_check.rollback().await?;

    let owner = PatientFileOwner {
        organization_id: &auth.session.organization_id,
        clinic_id: &patient.clinic_id,
        patient_id: &patient.id,
        uploaded_by_id: actor_id,
    };
    let staged = stage_patient_file(&db, &storage_root, owner, file).await?;

    let commit_result: ApiResult<()> = async {
        let tx = db.transaction().await?;
        let verified_patient = find_accessible_patient(&tx, &auth, &patient.id)
            .await?
            .ok_or(ApiError::NotFound)?;
        let owner = PatientFileOwner {
            clinic_id: &verified_patient.clinic_id,
            ..owner
        };
        let details = PatientFileDetails {
            category: &category,
            title: &title,
            notes: notes.as_deref(),
        };
        commit_staged_patient_file(&tx, owner, &staged, details).await?;

        write_audit_log(
            &tx,
            AuditLogEntry {
                organization_id: &auth.session.organization_id,
                actor_id,
                action: "patient_file.created",
                entity_type: "PatientFile",
                entity_id: Some(&staged.file_id),
                ip_address: client_ip.as_deref(),
                metadata: Some(json!({
                    "patientId": verified_patient.id,
                    "category": category,
                    "sourceType": "LOCAL_UPLOAD",
                    "sizeBytes": staged.size_bytes,
                    "checksumSha256": staged.checksum_sha256,
                })),
            },
        )
        .await?;

        tx.commit().await?;
        Ok(())
    }
    .await;

    if let Err(err) = commit_result {
        // The commit may have succeeded with only its reply lost, so never unlink
        // here: cleanup deletes the object only while its stage is uncommitted.
        release_failed_upload(&db, &staged.stage_id, "patient-file-domain-commit-failed").await;
        return Err(err);
    }

    Ok((
        StatusCode::CREATED,
        Json(PatientFileCreatedResponse {
            ok: true,
            url: staged.url(),
            file_id: staged.file_id,
            patient_id: patient.id,
            storage_provider: "local".to_owned(),
            file_name: Some(staged.file_name),
            mime_type: Some(staged.mime_type),
            size_bytes: Some(staged.size_bytes),
            checksum_sha256: Some(staged.checksum_sha256),
        }),
    ))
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
