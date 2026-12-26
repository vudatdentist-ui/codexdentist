use super::stored_file::{BinaryVariantQuery, serve_stored_binary};
use crate::AppState;
use crate::error::ApiError;
use crate::permissions::ViewKey;
use crate::session::AuthContext;
use axum::extract::{Path, Query, State};
use axum::response::Response;

/// GET /api/v1/accounting-attachments/{entryId}
pub async fn download_accounting_attachment(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(entry_id): Path<String>,
    Query(query): Query<BinaryVariantQuery>,
) -> Result<Response, ApiError> {
    auth.require_view(ViewKey::Accounting)?;

    let trimmed_id = entry_id.trim().to_owned();
    if trimmed_id.is_empty() {
        return Err(ApiError::NotFound);
    }

    let variant = match query.variant.as_deref().map(str::trim) {
        Some("thumbnail") => Some("thumbnail"),
        None | Some("") => None,
        Some(_) => return Err(ApiError::BadRequest("Unsupported attachment variant.")),
    };

    let db = state.pool.get().await?;
    let row = db
        .query_opt(
            r#"SELECT
                 "attachmentFileName",
                 "attachmentMimeType",
                 "attachmentStorageKey",
                 "attachmentStorageProvider",
                 "attachmentThumbnailMimeType",
                 "attachmentThumbnailStorageKey",
                 "description"
               FROM "AccountingEntry"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($3))
               LIMIT 1"#,
            &[
                &trimmed_id,
                &auth.session.organization_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let file_name: Option<String> = row.get(0);
    let mime_type: Option<String> = row.get(1);
    let storage_key: String = row
        .get::<_, Option<String>>(2)
        .filter(|s| !s.is_empty())
        .ok_or(ApiError::NotFound)?;
    let storage_provider: Option<String> = row.get(3);
    let thumb_mime: Option<String> = row.get(4);
    let thumb_key: Option<String> = row.get(5);
    let description: String = row.get(6);

    let (selected_key, selected_mime) = if variant == Some("thumbnail")
        && let Some(ref tk) = thumb_key
        && !tk.is_empty()
    {
        (
            tk.clone(),
            thumb_mime
                .as_deref()
                .or(mime_type.as_deref())
                .unwrap_or("image/jpeg")
                .to_owned(),
        )
    } else {
        (
            storage_key,
            mime_type.unwrap_or_else(|| "image/jpeg".to_owned()),
        )
    };

    let fallback_name = format!("{description}-attachment");
    let download_name = file_name.as_deref().unwrap_or(&fallback_name);

    serve_stored_binary(
        storage_provider.as_deref().unwrap_or("local"),
        state.config.patient_file_storage_dir.clone(),
        selected_key,
        &selected_mime,
        download_name,
    )
    .await
}

/// GET /api/v1/learning-assets/{assetId}
pub async fn download_learning_asset(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(asset_id): Path<String>,
    Query(query): Query<BinaryVariantQuery>,
) -> Result<Response, ApiError> {
    if !auth.can_access_view(ViewKey::Learning) && !auth.can_access_view(ViewKey::EmployeeApp) {
        return Err(ApiError::Forbidden);
    }

    let trimmed_id = asset_id.trim().to_owned();
    if trimmed_id.is_empty() {
        return Err(ApiError::NotFound);
    }

    let variant = match query.variant.as_deref().map(str::trim) {
        Some("preview") => Some("preview"),
        Some("thumbnail") => Some("thumbnail"),
        None | Some("") => None,
        Some(_) => return Err(ApiError::BadRequest("Unsupported asset variant.")),
    };

    let db = state.pool.get().await?;
    let row = db
        .query_opt(
            r#"SELECT
                 "fileName",
                 "mimeType",
                 "previewMimeType",
                 "previewStorageKey",
                 "thumbnailMimeType",
                 "thumbnailStorageKey",
                 "storageProvider",
                 "storageKey",
                 "title"
               FROM "LearningAsset"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($3))
                 AND "storageProvider" IN ('local', 'r2')
               LIMIT 1"#,
            &[
                &trimmed_id,
                &auth.session.organization_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let file_name: Option<String> = row.get(0);
    let mime_type: Option<String> = row.get(1);
    let preview_mime: Option<String> = row.get(2);
    let preview_key: Option<String> = row.get(3);
    let thumb_mime: Option<String> = row.get(4);
    let thumb_key: Option<String> = row.get(5);
    let storage_provider: Option<String> = row.get(6);
    let storage_key: String = row
        .get::<_, Option<String>>(7)
        .filter(|s| !s.is_empty())
        .ok_or(ApiError::NotFound)?;
    let title: String = row.get(8);

    let (selected_key, selected_mime) = match variant {
        Some("preview") => match preview_key.filter(|k| !k.is_empty()) {
            Some(pk) => (
                pk,
                preview_mime
                    .as_deref()
                    .or(mime_type.as_deref())
                    .unwrap_or("application/octet-stream")
                    .to_owned(),
            ),
            None => (
                storage_key,
                mime_type.unwrap_or_else(|| "application/octet-stream".to_owned()),
            ),
        },
        Some("thumbnail") => match thumb_key.filter(|k| !k.is_empty()) {
            Some(tk) => (
                tk,
                thumb_mime
                    .as_deref()
                    .or(mime_type.as_deref())
                    .unwrap_or("application/octet-stream")
                    .to_owned(),
            ),
            None => (
                storage_key,
                mime_type.unwrap_or_else(|| "application/octet-stream".to_owned()),
            ),
        },
        _ => (
            storage_key,
            mime_type.unwrap_or_else(|| "application/octet-stream".to_owned()),
        ),
    };

    let download_name = file_name.as_deref().unwrap_or(&title);

    serve_stored_binary(
        storage_provider.as_deref().unwrap_or("local"),
        state.config.patient_file_storage_dir.clone(),
        selected_key,
        &selected_mime,
        download_name,
    )
    .await
}
