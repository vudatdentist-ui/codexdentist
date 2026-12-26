use super::enrollments::MUTABLE_LEARNING_ROLES;
use crate::AppState;
use crate::access::{ensure_active_clinic, requested_clinic_id};
use crate::db::{AuditLogEntry, database_actor_id, generate_id, to_utc_primitive, write_audit_log};
use crate::error::{ApiError, ApiResult};
use crate::input::{
    FlexibleBool, FlexibleNumber, MAX_ARTICLE_LEN, MAX_CODE_LEN, MAX_NAME_LEN, MAX_TITLE_LEN,
    MAX_URL_LEN, optional_number, optional_text, required_text, validate_optional_safe_url,
};
use crate::permissions::{ViewKey, has_any_role};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use crate::uploads::{StoredFile, Submission, ensure_uploads_allowed, storage_root};
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::OffsetDateTime;
use tokio_postgres::Transaction;

const LEARNING_TYPES: &[&str] = &["BOOK", "ARTICLE", "VIDEO", "COURSE", "CHECKLIST", "POLICY"];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LearningResourceInput {
    pub kind: Option<String>,
    pub title: Option<String>,
    pub url: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateLearningContentRequest {
    #[serde(rename = "type")]
    pub content_type: String,
    pub title: String,
    pub code: Option<String>,
    pub clinic_id: Option<String>,
    pub summary: Option<String>,
    pub body: Option<String>,
    pub media_url: Option<String>,
    pub duration_minutes: Option<FlexibleNumber>,
    pub published: Option<FlexibleBool>,
    pub resources: Option<Vec<LearningResourceInput>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateLearningContentResponse {
    pub ok: bool,
    pub content_id: String,
    pub code: String,
    #[serde(rename = "type")]
    pub content_type: &'static str,
}

pub async fn create_learning_content(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    submission: Submission<CreateLearningContentRequest>,
) -> ApiResult<(StatusCode, Json<CreateLearningContentResponse>)> {
    auth.require_view(ViewKey::Learning)?;
    if !has_any_role(auth.session.role_context(), MUTABLE_LEARNING_ROLES) {
        return Err(ApiError::Forbidden);
    }

    let Submission {
        data: payload,
        files,
    } = submission;

    let content_type = normalize_learning_type(&payload.content_type)
        .ok_or(ApiError::BadRequest("Unsupported learning content type."))?;
    let title = required_text(&payload.title, MAX_TITLE_LEN, "Content title is required.")?;
    let summary = optional_text(
        payload.summary.as_deref(),
        MAX_ARTICLE_LEN,
        "Input field exceeds maximum length.",
    )?;
    let duration_minutes = parse_optional_nonneg_i32(payload.duration_minutes.as_ref())?;
    let (resource_lines, first_resource_url) =
        format_learning_resources(payload.resources.as_deref().unwrap_or(&[]))?;
    let base_body = optional_text(
        payload.body.as_deref(),
        MAX_ARTICLE_LEN,
        "Input field exceeds maximum length.",
    )?;
    let combined_body = combine_learning_body(base_body, resource_lines);
    let raw_media_url = optional_text(
        payload.media_url.as_deref(),
        MAX_URL_LEN,
        "Input field exceeds maximum length.",
    )?
    .or(first_resource_url);
    let media_url = validate_optional_safe_url(raw_media_url)?;
    let clinic_id = requested_clinic_id(payload.clinic_id.as_deref(), &auth)?;

    let raw_code = optional_text(
        payload.code.as_deref(),
        MAX_CODE_LEN,
        "Input field exceeds maximum length.",
    )?
    .map(|s| s.to_uppercase());
    let published = payload
        .published
        .as_ref()
        .is_some_and(FlexibleBool::as_bool);

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());
    let published_at = if published { Some(now) } else { None };

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    if let Some(ref cid) = clinic_id {
        ensure_active_clinic(&tx, org_id, cid).await?;
    }

    let code = match raw_code {
        Some(explicit) => explicit,
        None => next_learning_content_code(&tx, org_id, content_type).await?,
    };

    let content_id = generate_id("lrn_")?;
    let row = tx
        .query_one(
            r#"INSERT INTO "LearningContent" (
                   "id", "organizationId", "clinicId", "authorId", "code", "type",
                   "title", "summary", "body", "mediaUrl", "durationMinutes",
                   "publishedAt", "active", "createdAt", "updatedAt"
               )
               VALUES (
                   $1, $2, $3, $4, $5, $6::text::"LearningContentType",
                   $7, $8, $9, $10, $11,
                   $12, true, $13, $13
               )
               ON CONFLICT ("organizationId", "code") DO UPDATE
               SET "clinicId" = EXCLUDED."clinicId",
                   "type" = EXCLUDED."type",
                   "title" = EXCLUDED."title",
                   "summary" = EXCLUDED."summary",
                   "body" = EXCLUDED."body",
                   "mediaUrl" = EXCLUDED."mediaUrl",
                   "durationMinutes" = EXCLUDED."durationMinutes",
                   "publishedAt" = EXCLUDED."publishedAt",
                   "active" = true,
                   "updatedAt" = $13
               RETURNING "id""#,
            &[
                &content_id,
                org_id,
                &clinic_id,
                &actor_id,
                &code,
                &content_type,
                &title,
                &summary,
                &combined_body,
                &media_url,
                &duration_minutes,
                &published_at,
                &now,
            ],
        )
        .await?;
    let saved_id: String = row.get(0);

    if !files.is_empty() {
        ensure_uploads_allowed(&tx, &auth).await?;
    }
    let mut assets = Vec::with_capacity(files.len());
    for file in files {
        let root = storage_root(&state)?;
        let stored = StoredFile::write(&root, "learning-assets", org_id, &saved_id, file).await?;
        let asset_id = generate_id("lasset_")?;
        tx.execute(
            r#"INSERT INTO "LearningAsset" (
                   "id", "organizationId", "clinicId", "contentId", "uploadedById",
                   "kind", "title", "fileName", "mimeType", "url", "sizeBytes",
                   "storageProvider", "storageKey", "checksumSha256", "createdAt", "updatedAt"
               )
               VALUES ($1, $2, $3, $4, $5, $6, $7, $7, $8, $9, $10, 'local', $11, $12, $13, $13)"#,
            &[
                &asset_id,
                org_id,
                &clinic_id,
                &saved_id,
                &actor_id,
                &stored.kind.as_str(),
                &stored.file_name,
                &stored.mime_type,
                &format!("/learning-assets/{asset_id}"),
                &stored.size_bytes,
                &stored.storage_key,
                &stored.checksum_sha256,
                &now,
            ],
        )
        .await?;
        assets.push(stored);
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "learning.content_upserted",
            entity_type: "LearningContent",
            entity_id: Some(&saved_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "code": code,
                "type": content_type,
                "assetCount": assets.len(),
            })),
        },
    )
    .await?;

    assets.iter_mut().for_each(StoredFile::keep);
    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(CreateLearningContentResponse {
            ok: true,
            content_id: saved_id,
            code,
            content_type,
        }),
    ))
}

async fn next_learning_content_code(
    tx: &Transaction<'_>,
    org_id: &str,
    content_type: &str,
) -> ApiResult<String> {
    let prefix: String = content_type
        .chars()
        .take(3)
        .collect::<String>()
        .to_uppercase();
    let like_pattern = format!("{prefix}-%");
    let row = tx
        .query_one(
            r#"SELECT COUNT(*)::bigint
               FROM "LearningContent"
               WHERE "organizationId" = $1
                 AND "code" LIKE $2"#,
            &[&org_id, &like_pattern],
        )
        .await?;
    let count: i64 = row.get(0);
    Ok(format!("{prefix}-{:04}", count + 1))
}

fn normalize_learning_type(raw: &str) -> Option<&'static str> {
    let trimmed = raw.trim();
    LEARNING_TYPES.iter().copied().find(|&t| t == trimmed)
}

fn parse_optional_nonneg_i32(input: Option<&FlexibleNumber>) -> ApiResult<Option<i32>> {
    let Some(minutes) = optional_number(input, "Duration must be a valid number.")? else {
        return Ok(None);
    };
    let rounded = minutes.round();
    if !(0.0..=f64::from(i32::MAX)).contains(&rounded) {
        return Err(ApiError::BadRequest(
            "Duration must be a non-negative integer.",
        ));
    }
    #[allow(clippy::cast_possible_truncation)]
    Ok(Some(rounded as i32))
}

fn format_learning_resources(
    resources: &[LearningResourceInput],
) -> ApiResult<(Option<String>, Option<String>)> {
    let mut lines = Vec::new();
    let mut first_url: Option<String> = None;

    for item in resources.iter().take(20) {
        let Some(url) = optional_text(
            item.url.as_deref(),
            MAX_URL_LEN,
            "Input field exceeds maximum length.",
        )?
        else {
            continue;
        };
        let Some(safe_url) = validate_optional_safe_url(Some(url))? else {
            continue;
        };
        let kind_raw = item
            .kind
            .as_deref()
            .map(|s| s.trim().to_uppercase())
            .unwrap_or_default();
        let kind = match kind_raw.as_str() {
            "VIDEO" => "VIDEO",
            "IMAGE" => "IMAGE",
            "DOCUMENT" => "DOCUMENT",
            _ => "LINK",
        };
        let title = optional_text(
            item.title.as_deref(),
            MAX_NAME_LEN,
            "Input field exceeds maximum length.",
        )?
        .unwrap_or_else(|| safe_url.clone());
        lines.push(format!("[{kind}] {title} | {safe_url}"));
        if first_url.is_none() {
            first_url = Some(safe_url);
        }
    }

    let joined = if lines.is_empty() {
        None
    } else {
        Some(lines.join("\n"))
    };
    Ok((joined, first_url))
}

fn combine_learning_body(base: Option<String>, resources: Option<String>) -> Option<String> {
    match (base, resources) {
        (Some(b), Some(r)) => Some(format!("{b}\n\n{r}")),
        (Some(b), None) => Some(b),
        (None, Some(r)) => Some(r),
        (None, None) => None,
    }
}
