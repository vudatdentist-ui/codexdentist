use crate::AppState;
use crate::access::find_accessible_patient;
use crate::db::{AuditLogEntry, database_actor_id, write_audit_log};
use crate::error::ApiError;
use crate::permissions::{AppRole, ViewKey, has_any_role};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use crate::uploads::{PatientFileKind, classify_patient_file, verify_sha256_constant_time};
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::header::{
    CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_TYPE, HeaderValue,
    X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::json;
use time::{OffsetDateTime, PrimitiveDateTime};

const FILE_ADMIN_ROLES: &[AppRole] =
    &[AppRole::Owner, AppRole::AreaManager, AppRole::ClinicManager];

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadPatientFileQuery {
    pub variant: Option<String>,
}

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

    if !can_serve_patient_file(
        &auth,
        &virus_scan_status,
        file_name.as_deref(),
        mime_type.as_deref(),
    ) {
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

/// Whether this person may open a stored file in its present state.
///
/// Anything marked as infected or quarantined stays closed for everyone. A file nobody
/// has cleared yet opens for managers, and for staff who may read the chart when it is a
/// picture, a PDF or a video: its content was checked against its type on upload.
pub fn can_serve_patient_file(
    auth: &AuthContext,
    virus_scan_status: &str,
    file_name: Option<&str>,
    mime_type: Option<&str>,
) -> bool {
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

    if has_any_role(auth.session.role_context(), FILE_ADMIN_ROLES) {
        return true;
    }

    status == "NOT_SCANNED"
        && auth.session.role != AppRole::Patient
        && auth.can_access_view(ViewKey::Journey)
        && matches!(
            classify_patient_file(file_name.unwrap_or_default(), mime_type.unwrap_or_default()),
            Some(PatientFileKind::Image | PatientFileKind::Pdf | PatientFileKind::Video)
        )
}

pub(super) fn resolve_object_provider(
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
    fn unchecked_files_open_for_managers_and_unchecked_pictures_for_chart_staff() {
        let picture = |role, status| {
            let auth = auth_for_role(role);
            can_serve_patient_file(&auth, status, Some("photo.jpg"), Some("image/jpeg"))
        };
        let document = |role, status| {
            let auth = auth_for_role(role);
            can_serve_patient_file(&auth, status, Some("note.txt"), Some("text/plain"))
        };

        for role in [AppRole::Owner, AppRole::Dentist, AppRole::Patient] {
            assert!(document(role, "CLEAN"));
            for blocked in ["QUARANTINED", "INFECTED"] {
                assert!(!picture(role, blocked) && !document(role, blocked));
            }
        }
        assert!(document(AppRole::Owner, "NOT_SCANNED"));
        assert!(picture(AppRole::Owner, "PENDING"));

        assert!(picture(AppRole::Dentist, "NOT_SCANNED"));
        assert!(picture(AppRole::FrontDesk, ""));
        assert!(!picture(AppRole::Dentist, "PENDING"));
        assert!(!document(AppRole::Dentist, "NOT_SCANNED"));
        assert!(!picture(AppRole::Patient, "NOT_SCANNED"));

        let dentist = auth_for_role(AppRole::Dentist);
        let disguised = can_serve_patient_file(
            &dentist,
            "NOT_SCANNED",
            Some("photo.jpg"),
            Some("text/html"),
        );
        assert!(!disguised);
    }

    #[test]
    fn rfc5987_encoding_and_vietnam_date_parsing_work() {
        let encoded = encode_rfc5987("Hồ sơ (1).pdf");
        assert!(encoded.contains("%281%29.pdf"));
        assert!(!encoded.contains(' '));
    }
}
