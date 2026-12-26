use super::enrollments::{MUTABLE_LEARNING_ROLES, SELF_LEARNING_ROLES};
use crate::AppState;
use crate::dates::{vietnam_date, vietnam_datetime};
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
pub struct LearningClinicOption {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LearningUserOption {
    pub id: String,
    pub full_name: String,
    pub role: String,
    pub active: bool,
    pub clinic_ids: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LearningAssetSummary {
    pub id: String,
    pub content_id: String,
    pub uploaded_by_name: Option<String>,
    pub kind: &'static str,
    pub title: String,
    pub file_name: Option<String>,
    pub mime_type: Option<String>,
    pub url: String,
    pub size_bytes: Option<i32>,
    pub preview_url: Option<String>,
    pub thumbnail_url: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LearningContentSummary {
    pub id: String,
    pub clinic_id: Option<String>,
    pub author_name: Option<String>,
    pub code: String,
    #[serde(rename = "type")]
    pub content_type: String,
    pub title: String,
    pub summary: Option<String>,
    pub body: Option<String>,
    pub media_url: Option<String>,
    pub duration_minutes: Option<i32>,
    pub published_at: Option<String>,
    pub active: bool,
    pub assets: Vec<LearningAssetSummary>,
    pub enrollment_count: usize,
    pub completed_count: usize,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LearningEnrollmentSummary {
    pub id: String,
    pub clinic_id: Option<String>,
    pub content_id: String,
    pub content_code: String,
    pub content_title: String,
    pub content_type: String,
    pub user_id: String,
    pub user_name: String,
    pub assigned_by_name: Option<String>,
    pub status: String,
    pub assigned_at: String,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
    pub score: Option<f64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LearningWorkspace {
    pub source: &'static str,
    pub can_mutate: bool,
    pub can_self_update: bool,
    pub message: Option<String>,
    pub clinics: Vec<LearningClinicOption>,
    pub users: Vec<LearningUserOption>,
    pub contents: Vec<LearningContentSummary>,
    pub enrollments: Vec<LearningEnrollmentSummary>,
}

pub async fn learning_workspace(
    State(state): State<AppState>,
    auth: AuthContext,
) -> ApiResult<Json<LearningWorkspace>> {
    auth.require_view(ViewKey::Learning)?;

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let role_ctx = auth.session.role_context();

    let db = state.pool.get().await?;
    let scope = Scope {
        db: &db,
        org_id,
        clinic_ids,
    };
    let clinics = load_clinics(&scope).await?;
    let users = load_users(&scope).await?;
    let contents = load_contents(&scope).await?;
    let enrollments = load_enrollments(&scope).await?;

    Ok(Json(LearningWorkspace {
        source: "database",
        can_mutate: has_any_role(role_ctx, MUTABLE_LEARNING_ROLES),
        can_self_update: has_any_role(role_ctx, SELF_LEARNING_ROLES),
        message: None,
        clinics,
        users,
        contents,
        enrollments,
    }))
}

async fn load_contents(scope: &Scope<'_>) -> ApiResult<Vec<LearningContentSummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
    } = *scope;
    let content_rows = db
        .query(
            r#"SELECT
                   lc."id",
                   lc."clinicId",
                   a."fullName",
                   lc."code",
                   lc."type"::text,
                   lc."title",
                   lc."summary",
                   lc."body",
                   lc."mediaUrl",
                   lc."durationMinutes",
                   lc."publishedAt",
                   lc."active",
                   lc."createdAt"
               FROM "LearningContent" lc
               LEFT JOIN "User" a ON a."id" = lc."authorId"
               WHERE lc."organizationId" = $1
                 AND (lc."clinicId" IS NULL OR lc."clinicId" = ANY($2))
               ORDER BY lc."active" DESC, lc."createdAt" DESC
               LIMIT 120"#,
            &[org_id, clinic_ids],
        )
        .await?;

    let content_ids: Vec<String> = content_rows.iter().map(|r| r.get(0)).collect();
    let mut assets_by_content: HashMap<String, Vec<LearningAssetSummary>> = HashMap::new();
    let mut enrollment_counts: HashMap<String, (usize, usize)> = HashMap::new();

    if !content_ids.is_empty() {
        let asset_rows = db
            .query(
                r#"SELECT
                       la."id",
                       la."contentId",
                       u."fullName",
                       la."kind",
                       la."title",
                       la."fileName",
                       la."mimeType",
                       la."url",
                       la."sizeBytes",
                       la."previewUrl",
                       la."thumbnailUrl",
                       la."createdAt"
                   FROM "LearningAsset" la
                   LEFT JOIN "User" u ON u."id" = la."uploadedById"
                   WHERE la."organizationId" = $1
                     AND la."contentId" = ANY($2)
                   ORDER BY la."createdAt" ASC"#,
                &[org_id, &content_ids],
            )
            .await?;

        for row in asset_rows {
            let content_id: String = row.get(1);
            let kind_raw: String = row.get(3);
            let created_at: PrimitiveDateTime = row.get(11);
            assets_by_content
                .entry(content_id.clone())
                .or_default()
                .push(LearningAssetSummary {
                    id: row.get(0),
                    content_id,
                    uploaded_by_name: row.get(2),
                    kind: normalize_asset_kind(&kind_raw),
                    title: row.get(4),
                    file_name: row.get(5),
                    mime_type: row.get(6),
                    url: row.get(7),
                    size_bytes: row.get(8),
                    preview_url: row.get(9),
                    thumbnail_url: row.get(10),
                    created_at: vietnam_datetime(created_at.assume_utc()),
                });
        }

        let count_rows = db
            .query(
                r#"SELECT
                       "contentId",
                       COUNT(*)::bigint,
                       COUNT(*) FILTER (WHERE "status" = 'COMPLETED'::"LearningEnrollmentStatus")::bigint
                   FROM "LearningEnrollment"
                   WHERE "organizationId" = $1
                     AND "contentId" = ANY($2)
                   GROUP BY "contentId""#,
                &[org_id, &content_ids],
            )
            .await?;

        for row in count_rows {
            let cid: String = row.get(0);
            let total: i64 = row.get(1);
            let completed: i64 = row.get(2);
            enrollment_counts.insert(
                cid,
                (
                    usize::try_from(total).unwrap_or(0),
                    usize::try_from(completed).unwrap_or(0),
                ),
            );
        }
    }

    Ok(content_rows
        .into_iter()
        .map(|row| {
            let id: String = row.get(0);
            let published_at: Option<PrimitiveDateTime> = row.get(10);
            let created_at: PrimitiveDateTime = row.get(12);
            let (enrollment_count, completed_count) =
                enrollment_counts.get(&id).copied().unwrap_or((0, 0));
            let assets = assets_by_content.remove(&id).unwrap_or_default();
            LearningContentSummary {
                id,
                clinic_id: row.get(1),
                author_name: row.get(2),
                code: row.get(3),
                content_type: row.get(4),
                title: row.get(5),
                summary: row.get(6),
                body: row.get(7),
                media_url: row.get(8),
                duration_minutes: row.get(9),
                published_at: published_at.map(|dt| vietnam_date(dt.assume_utc())),
                active: row.get(11),
                assets,
                enrollment_count,
                completed_count,
                created_at: vietnam_datetime(created_at.assume_utc()),
            }
        })
        .collect())
}

/// Which records the screen shows.
struct Scope<'a> {
    db: &'a deadpool_postgres::Client,
    org_id: &'a String,
    clinic_ids: &'a Vec<String>,
}

async fn load_clinics(scope: &Scope<'_>) -> ApiResult<Vec<LearningClinicOption>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
    } = *scope;
    let clinic_rows = db
        .query(
            r#"SELECT "id", "name"
               FROM "Clinic"
               WHERE "organizationId" = $1
                 AND "id" = ANY($2)
               ORDER BY "name" ASC"#,
            &[org_id, clinic_ids],
        )
        .await?;

    Ok(clinic_rows
        .into_iter()
        .map(|row| LearningClinicOption {
            id: row.get(0),
            name: row.get(1),
        })
        .collect())
}

async fn load_users(scope: &Scope<'_>) -> ApiResult<Vec<LearningUserOption>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
    } = *scope;
    let user_rows = db
        .query(
            r#"SELECT u."id", u."fullName", u."role"::text, u."active"
               FROM "User" u
               WHERE u."organizationId" = $1
                 AND u."active" = true
                 AND u."role" <> 'PATIENT'::"UserRole"
                 AND EXISTS (
                     SELECT 1
                     FROM "UserClinic" uc
                     WHERE uc."userId" = u."id"
                       AND uc."clinicId" = ANY($2)
                 )
               ORDER BY u."fullName" ASC"#,
            &[org_id, clinic_ids],
        )
        .await?;

    let user_ids: Vec<String> = user_rows.iter().map(|r| r.get(0)).collect();
    let mut user_clinic_map: HashMap<String, Vec<String>> = HashMap::new();
    if !user_ids.is_empty() {
        let uc_rows = db
            .query(
                r#"SELECT "userId", "clinicId"
                   FROM "UserClinic"
                   WHERE "userId" = ANY($1)"#,
                &[&user_ids],
            )
            .await?;
        for row in uc_rows {
            let uid: String = row.get(0);
            let cid: String = row.get(1);
            user_clinic_map.entry(uid).or_default().push(cid);
        }
    }

    Ok(user_rows
        .into_iter()
        .map(|row| {
            let id: String = row.get(0);
            let cids = user_clinic_map.remove(&id).unwrap_or_default();
            LearningUserOption {
                id,
                full_name: row.get(1),
                role: row.get(2),
                active: row.get(3),
                clinic_ids: cids,
            }
        })
        .collect())
}

async fn load_enrollments(scope: &Scope<'_>) -> ApiResult<Vec<LearningEnrollmentSummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
    } = *scope;
    let enrollment_rows = db
        .query(
            r#"SELECT
                   le."id",
                   le."clinicId",
                   le."contentId",
                   lc."code",
                   lc."title",
                   lc."type"::text,
                   le."userId",
                   u."fullName",
                   ab."fullName",
                   le."status"::text,
                   le."assignedAt",
                   le."startedAt",
                   le."completedAt",
                   le."score"::float8
               FROM "LearningEnrollment" le
               JOIN "LearningContent" lc ON lc."id" = le."contentId"
               JOIN "User" u ON u."id" = le."userId"
               LEFT JOIN "User" ab ON ab."id" = le."assignedById"
               WHERE le."organizationId" = $1
                 AND (le."clinicId" IS NULL OR le."clinicId" = ANY($2))
               ORDER BY le."assignedAt" DESC
               LIMIT 200"#,
            &[org_id, clinic_ids],
        )
        .await?;

    Ok(enrollment_rows
        .into_iter()
        .map(|row| {
            let assigned_at: PrimitiveDateTime = row.get(10);
            let started_at: Option<PrimitiveDateTime> = row.get(11);
            let completed_at: Option<PrimitiveDateTime> = row.get(12);
            LearningEnrollmentSummary {
                id: row.get(0),
                clinic_id: row.get(1),
                content_id: row.get(2),
                content_code: row.get(3),
                content_title: row.get(4),
                content_type: row.get(5),
                user_id: row.get(6),
                user_name: row.get(7),
                assigned_by_name: row.get(8),
                status: row.get(9),
                assigned_at: vietnam_datetime(assigned_at.assume_utc()),
                started_at: started_at.map(|dt| vietnam_datetime(dt.assume_utc())),
                completed_at: completed_at.map(|dt| vietnam_datetime(dt.assume_utc())),
                score: row.get(13),
            }
        })
        .collect())
}

fn normalize_asset_kind(kind: &str) -> &'static str {
    match kind {
        "image" => "image",
        "video" => "video",
        "pdf" => "pdf",
        "model3d" => "model3d",
        _ => "document",
    }
}
