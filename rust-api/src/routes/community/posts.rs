use crate::AppState;
use crate::access::{ensure_active_clinic, requested_clinic_id};
use crate::db::{AuditLogEntry, database_actor_id, generate_id, to_utc_primitive, write_audit_log};
use crate::error::{ApiError, ApiResult};
use crate::input::{MAX_ARTICLE_LEN, MAX_ID_LEN, MAX_TITLE_LEN, required_text};
use crate::permissions::{AppRole, MANAGER_ROLES, ViewKey, has_any_role};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashSet;
use time::OffsetDateTime;

pub(super) const MUTABLE_COMMUNITY_ROLES: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::Dentist,
    AppRole::Hygienist,
    AppRole::FrontDesk,
    AppRole::Billing,
];

const COMMUNITY_POST_TYPES: &[&str] = &[
    "ANNOUNCEMENT",
    "CASE_DISCUSSION",
    "SHIFT_HANDOFF",
    "TRAINING",
    "POLICY",
];

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum TagsInput {
    List(Vec<String>),
    Text(String),
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateCommunityPostRequest {
    pub title: String,
    pub body: String,
    #[serde(rename = "type")]
    pub post_type: String,
    pub tags: Option<TagsInput>,
    pub clinic_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateCommunityPostResponse {
    pub ok: bool,
    pub post_id: String,
    #[serde(rename = "type")]
    pub post_type: &'static str,
    pub clinic_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddCommunityCommentRequest {
    pub post_id: String,
    pub body: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddCommunityCommentResponse {
    pub ok: bool,
    pub comment_id: String,
    pub post_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteCommunityPostRequest {
    pub post_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteCommunityPostResponse {
    pub ok: bool,
    pub post_id: String,
}

pub async fn create_community_post(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateCommunityPostRequest>,
) -> ApiResult<(StatusCode, Json<CreateCommunityPostResponse>)> {
    auth.require_view(ViewKey::Community)?;
    if !has_any_role(auth.session.role_context(), MUTABLE_COMMUNITY_ROLES) {
        return Err(ApiError::Forbidden);
    }

    let title = required_text(&payload.title, MAX_TITLE_LEN, "Post title is required.")?;
    let body = required_text(&payload.body, MAX_ARTICLE_LEN, "Post body is required.")?;
    let post_type = normalize_post_type(&payload.post_type)
        .ok_or(ApiError::BadRequest("Unsupported community post type."))?;
    let tags = parse_lowercase_tags(payload.tags.as_ref(), 6);
    let clinic_id = requested_clinic_id(payload.clinic_id.as_deref(), &auth)?;

    let org_id = &auth.session.organization_id;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    if let Some(ref cid) = clinic_id {
        ensure_active_clinic(&tx, org_id, cid).await?;
    }

    let author_exists = tx
        .query_opt(
            r#"SELECT "id"
               FROM "User"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "active" = true"#,
            &[&auth.session.user_id, org_id],
        )
        .await?;
    if author_exists.is_none() {
        return Err(ApiError::Unauthorized);
    }

    let post_id = generate_id("post_")?;
    tx.execute(
        r#"INSERT INTO "CommunityPost" (
               "id", "organizationId", "clinicId", "authorId", "type",
               "title", "body", "tags", "createdAt", "updatedAt"
           )
           VALUES (
               $1, $2, $3, $4, $5::text::"PostType",
               $6, $7, $8, $9, $9
           )"#,
        &[
            &post_id,
            org_id,
            &clinic_id,
            &auth.session.user_id,
            &post_type,
            &title,
            &body,
            &tags,
            &now,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: Some(&auth.session.user_id),
            action: "community_post.created",
            entity_type: "CommunityPost",
            entity_id: Some(&post_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "clinicId": clinic_id,
                "type": post_type,
                "tags": tags,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(CreateCommunityPostResponse {
            ok: true,
            post_id,
            post_type,
            clinic_id,
        }),
    ))
}

pub async fn add_community_comment(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<AddCommunityCommentRequest>,
) -> ApiResult<(StatusCode, Json<AddCommunityCommentResponse>)> {
    auth.require_view(ViewKey::Community)?;
    if !has_any_role(auth.session.role_context(), MUTABLE_COMMUNITY_ROLES) {
        return Err(ApiError::Forbidden);
    }

    let post_id = required_text(&payload.post_id, MAX_ID_LEN, "Post ID is required.")?;
    let body = required_text(&payload.body, MAX_ARTICLE_LEN, "Comment body is required.")?;

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let post_exists = tx
        .query_opt(
            r#"SELECT "id"
               FROM "CommunityPost"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($3))"#,
            &[&post_id, org_id, clinic_ids],
        )
        .await?;
    if post_exists.is_none() {
        return Err(ApiError::NotFound);
    }

    let author_exists = tx
        .query_opt(
            r#"SELECT "id"
               FROM "User"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "active" = true"#,
            &[&auth.session.user_id, org_id],
        )
        .await?;
    if author_exists.is_none() {
        return Err(ApiError::Unauthorized);
    }

    let comment_id = generate_id("cmt_")?;
    tx.execute(
        r#"INSERT INTO "PostComment" ("id", "postId", "authorId", "body", "createdAt")
           VALUES ($1, $2, $3, $4, $5)"#,
        &[&comment_id, &post_id, &auth.session.user_id, &body, &now],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: Some(&auth.session.user_id),
            action: "community_comment.created",
            entity_type: "PostComment",
            entity_id: Some(&comment_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "postId": post_id })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(AddCommunityCommentResponse {
            ok: true,
            comment_id,
            post_id,
        }),
    ))
}

pub async fn delete_community_post(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<DeleteCommunityPostRequest>,
) -> ApiResult<Json<DeleteCommunityPostResponse>> {
    auth.require_view(ViewKey::Community)?;
    let role_ctx = auth.session.role_context();
    if !has_any_role(role_ctx, MUTABLE_COMMUNITY_ROLES) {
        return Err(ApiError::Forbidden);
    }

    let post_id = required_text(&payload.post_id, MAX_ID_LEN, "Post ID is required.")?;

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let post_row = tx
        .query_opt(
            r#"SELECT "id", "authorId"
               FROM "CommunityPost"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($3))"#,
            &[&post_id, org_id, clinic_ids],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let author_id: String = post_row.get(1);
    let is_manager = has_any_role(role_ctx, MANAGER_ROLES);
    if !is_manager && author_id != auth.session.user_id {
        return Err(ApiError::Forbidden);
    }

    tx.execute(
        r#"DELETE FROM "PostComment" WHERE "postId" = $1"#,
        &[&post_id],
    )
    .await?;
    tx.execute(
        r#"DELETE FROM "CommunityPost" WHERE "id" = $1 AND "organizationId" = $2"#,
        &[&post_id, org_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "community_post.deleted",
            entity_type: "CommunityPost",
            entity_id: Some(&post_id),
            ip_address: client_ip.as_deref(),
            metadata: None,
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(DeleteCommunityPostResponse { ok: true, post_id }))
}

fn normalize_post_type(raw: &str) -> Option<&'static str> {
    let trimmed = raw.trim();
    COMMUNITY_POST_TYPES.iter().copied().find(|&t| t == trimmed)
}

pub(crate) fn parse_lowercase_tags(input: Option<&TagsInput>, limit: usize) -> Vec<String> {
    let raw_items: Vec<String> = match input {
        None => return Vec::new(),
        Some(TagsInput::List(items)) => items.clone(),
        Some(TagsInput::Text(text)) => text.split(',').map(str::to_owned).collect(),
    };

    let mut seen = HashSet::new();
    let mut tags = Vec::new();
    for item in raw_items {
        let normalized = item.trim().to_lowercase();
        if normalized.is_empty() || normalized.chars().count() > 64 {
            continue;
        }
        if seen.insert(normalized.clone()) {
            tags.push(normalized);
            if tags.len() >= limit {
                break;
            }
        }
    }
    tags
}
