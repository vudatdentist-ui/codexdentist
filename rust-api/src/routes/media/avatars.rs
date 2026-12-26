use super::stored_file::{BinaryVariantQuery, serve_stored_binary};
use crate::AppState;
use crate::error::ApiError;
use crate::permissions::ViewKey;
use crate::session::AuthContext;
use axum::extract::{Path, Query, State};
use axum::response::Response;

/// GET /api/v1/staff-avatars/{userId}
pub async fn download_staff_avatar(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(user_id): Path<String>,
    Query(query): Query<BinaryVariantQuery>,
) -> Result<Response, ApiError> {
    if !auth.can_access_view(ViewKey::Settings)
        && !auth.can_access_view(ViewKey::Staff)
        && !auth.can_access_view(ViewKey::EmployeeApp)
    {
        return Err(ApiError::Forbidden);
    }

    let trimmed_id = user_id.trim().to_owned();
    if trimmed_id.is_empty() {
        return Err(ApiError::NotFound);
    }

    let variant = match query.variant.as_deref().map(str::trim) {
        Some("thumbnail") => Some("thumbnail"),
        None | Some("") => None,
        Some(_) => return Err(ApiError::BadRequest("Unsupported avatar variant.")),
    };

    let db = state.pool.get().await?;
    let row = db
        .query_opt(
            r#"SELECT
                 sp."avatarFileName",
                 sp."avatarMimeType",
                 sp."avatarStorageKey",
                 sp."avatarStorageProvider",
                 sp."avatarThumbnailMimeType",
                 sp."avatarThumbnailStorageKey",
                 u."fullName"
               FROM "StaffProfile" sp
               JOIN "User" u ON u."id" = sp."userId"
               WHERE sp."userId" = $1
                 AND sp."organizationId" = $2
                 AND sp."avatarStorageProvider" IN ('local', 'r2')
                 AND EXISTS (
                   SELECT 1
                   FROM "UserClinic" uc
                   WHERE uc."userId" = sp."userId"
                     AND uc."clinicId" = ANY($3)
                 )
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
    let full_name: String = row.get(6);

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

    let fallback_name = format!("{full_name}-avatar");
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
