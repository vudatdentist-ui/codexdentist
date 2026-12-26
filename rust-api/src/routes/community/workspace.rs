use super::posts::MUTABLE_COMMUNITY_ROLES;
use crate::AppState;
use crate::dates::vietnam_datetime_english;
use crate::error::ApiResult;
use crate::permissions::{ViewKey, has_any_role};
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use serde::Serialize;
use std::collections::HashMap;
use time::PrimitiveDateTime;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommunityClinicOption {
    pub id: String,
    pub name: String,
    pub city: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommunityCommentSummary {
    pub id: String,
    pub author: String,
    pub body: String,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommunityPostSummary {
    pub id: String,
    #[serde(rename = "type")]
    pub post_type: &'static str,
    pub author: String,
    pub clinic: String,
    pub clinic_id: Option<String>,
    pub title: String,
    pub body: String,
    pub tags: Vec<String>,
    pub replies: usize,
    pub created_at: String,
    pub comments: Vec<CommunityCommentSummary>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommunityWorkspace {
    pub source: &'static str,
    pub can_mutate: bool,
    pub message: Option<String>,
    pub clinics: Vec<CommunityClinicOption>,
    pub posts: Vec<CommunityPostSummary>,
}

pub async fn community_workspace(
    State(state): State<AppState>,
    auth: AuthContext,
) -> ApiResult<Json<CommunityWorkspace>> {
    auth.require_view(ViewKey::Community)?;

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let role_ctx = auth.session.role_context();

    let db = state.pool.get().await?;

    let clinic_rows = db
        .query(
            r#"SELECT "id", "name", "city"
               FROM "Clinic"
               WHERE "organizationId" = $1
                 AND "id" = ANY($2)
               ORDER BY "name" ASC"#,
            &[org_id, clinic_ids],
        )
        .await?;

    let clinics: Vec<CommunityClinicOption> = clinic_rows
        .into_iter()
        .map(|row| CommunityClinicOption {
            id: row.get(0),
            name: row.get(1),
            city: row.get(2),
        })
        .collect();

    let post_rows = db
        .query(
            r#"SELECT
                   p."id",
                   p."type"::text,
                   u."fullName",
                   c."name",
                   p."clinicId",
                   p."title",
                   p."body",
                   COALESCE(p."tags", ARRAY[]::text[]),
                   p."createdAt"
               FROM "CommunityPost" p
               JOIN "User" u ON u."id" = p."authorId"
               LEFT JOIN "Clinic" c ON c."id" = p."clinicId"
               WHERE p."organizationId" = $1
                 AND (p."clinicId" IS NULL OR p."clinicId" = ANY($2))
               ORDER BY p."createdAt" DESC
               LIMIT 24"#,
            &[org_id, clinic_ids],
        )
        .await?;

    let post_ids: Vec<String> = post_rows.iter().map(|r| r.get(0)).collect();
    let mut comments_by_post: HashMap<String, Vec<CommunityCommentSummary>> = HashMap::new();

    if !post_ids.is_empty() {
        let comment_rows = db
            .query(
                r#"SELECT sub."id", sub."postId", sub."authorName", sub."body", sub."createdAt"
                   FROM (
                       SELECT
                           pc."id",
                           pc."postId",
                           u."fullName" AS "authorName",
                           pc."body",
                           pc."createdAt",
                           ROW_NUMBER() OVER (
                               PARTITION BY pc."postId"
                               ORDER BY pc."createdAt" DESC
                           ) AS rn
                       FROM "PostComment" pc
                       JOIN "User" u ON u."id" = pc."authorId"
                       WHERE pc."postId" = ANY($1)
                   ) sub
                   WHERE sub.rn <= 3
                   ORDER BY sub."createdAt" DESC"#,
                &[&post_ids],
            )
            .await?;

        for row in comment_rows {
            let pid: String = row.get(1);
            let created_at: PrimitiveDateTime = row.get(4);
            comments_by_post
                .entry(pid)
                .or_default()
                .push(CommunityCommentSummary {
                    id: row.get(0),
                    author: row.get(2),
                    body: row.get(3),
                    created_at: vietnam_datetime_english(created_at.assume_utc()),
                });
        }
    }

    let posts: Vec<CommunityPostSummary> = post_rows
        .into_iter()
        .map(|row| {
            let id: String = row.get(0);
            let post_type_raw: String = row.get(1);
            let clinic_name: Option<String> = row.get(3);
            let created_at: PrimitiveDateTime = row.get(8);
            let comments = comments_by_post.remove(&id).unwrap_or_default();
            let replies = comments.len();
            CommunityPostSummary {
                id,
                post_type: post_type_label(&post_type_raw),
                author: row.get(2),
                clinic: clinic_name.unwrap_or_else(|| "All clinics".to_owned()),
                clinic_id: row.get(4),
                title: row.get(5),
                body: row.get(6),
                tags: row.get(7),
                replies,
                created_at: vietnam_datetime_english(created_at.assume_utc()),
                comments,
            }
        })
        .collect();

    let message = if posts.is_empty() {
        Some("Chưa có dữ liệu trong phạm vi hiện tại.".to_owned())
    } else {
        None
    };

    Ok(Json(CommunityWorkspace {
        source: "database",
        can_mutate: has_any_role(role_ctx, MUTABLE_COMMUNITY_ROLES),
        message,
        clinics,
        posts,
    }))
}

fn post_type_label(raw: &str) -> &'static str {
    match raw {
        "ANNOUNCEMENT" => "Announcement",
        "CASE_DISCUSSION" => "Case discussion",
        "SHIFT_HANDOFF" => "Shift handoff",
        "TRAINING" => "Training",
        "POLICY" => "Policy",
        _ => "Announcement",
    }
}
