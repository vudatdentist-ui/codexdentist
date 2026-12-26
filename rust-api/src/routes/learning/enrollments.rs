use crate::AppState;
use crate::db::{AuditLogEntry, database_actor_id, generate_id, to_utc_primitive, write_audit_log};
use crate::error::{ApiError, ApiResult};
use crate::input::{FlexibleNumber, MAX_ID_LEN, optional_number, required_text, round_2};
use crate::permissions::{AppRole, ViewKey, has_any_role};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::{OffsetDateTime, PrimitiveDateTime};

pub(super) const MUTABLE_LEARNING_ROLES: &[AppRole] =
    &[AppRole::Owner, AppRole::AreaManager, AppRole::ClinicManager];

pub(super) const SELF_LEARNING_ROLES: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::Dentist,
    AppRole::Hygienist,
    AppRole::FrontDesk,
    AppRole::Billing,
];

const ENROLLMENT_STATUSES: &[&str] = &["ASSIGNED", "IN_PROGRESS", "COMPLETED", "EXPIRED"];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssignLearningContentRequest {
    pub content_id: String,
    pub user_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssignLearningContentResponse {
    pub ok: bool,
    pub enrollment_id: String,
    pub content_id: String,
    pub user_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateLearningEnrollmentStatusRequest {
    pub enrollment_id: String,
    pub status: String,
    pub score: Option<FlexibleNumber>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateLearningEnrollmentStatusResponse {
    pub ok: bool,
    pub enrollment_id: String,
    pub status: &'static str,
    pub score: Option<f64>,
}

pub async fn assign_learning_content(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<AssignLearningContentRequest>,
) -> ApiResult<(StatusCode, Json<AssignLearningContentResponse>)> {
    auth.require_view(ViewKey::Learning)?;
    if !has_any_role(auth.session.role_context(), MUTABLE_LEARNING_ROLES) {
        return Err(ApiError::Forbidden);
    }

    let content_id = required_text(&payload.content_id, MAX_ID_LEN, "Content ID is required.")?;
    let user_id = required_text(&payload.user_id, MAX_ID_LEN, "User ID is required.")?;

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let content_row = tx
        .query_opt(
            r#"SELECT "id", "clinicId", "title"
               FROM "LearningContent"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "active" = true
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($3))"#,
            &[&content_id, org_id, clinic_ids],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let content_clinic_id: Option<String> = content_row.get(1);
    let content_title: String = content_row.get(2);

    let user_row = tx
        .query_opt(
            r#"SELECT
                   u."id",
                   u."email",
                   (
                       SELECT uc."clinicId"
                       FROM "UserClinic" uc
                       WHERE uc."userId" = u."id"
                         AND uc."clinicId" = ANY($3)
                       ORDER BY uc."clinicId" ASC
                       LIMIT 1
                   )
               FROM "User" u
               WHERE u."id" = $1
                 AND u."organizationId" = $2
                 AND u."active" = true
                 AND EXISTS (
                     SELECT 1
                     FROM "UserClinic" uc
                     WHERE uc."userId" = u."id"
                       AND uc."clinicId" = ANY($3)
                 )"#,
            &[&user_id, org_id, clinic_ids],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let user_email: String = user_row.get(1);
    let user_clinic_id: Option<String> = user_row.get(2);
    let resolved_clinic_id = content_clinic_id
        .or(user_clinic_id)
        .or_else(|| auth.session.active_clinic_id.clone());

    let new_enrollment_id = generate_id("lenr_")?;
    let enrollment_row = tx
        .query_one(
            r#"INSERT INTO "LearningEnrollment" (
                   "id", "organizationId", "clinicId", "contentId", "userId",
                   "assignedById", "status", "assignedAt"
               )
               VALUES (
                   $1, $2, $3, $4, $5,
                   $6, 'ASSIGNED'::"LearningEnrollmentStatus", $7
               )
               ON CONFLICT ("contentId", "userId") DO UPDATE
               SET "clinicId" = EXCLUDED."clinicId",
                   "status" = 'ASSIGNED'::"LearningEnrollmentStatus",
                   "assignedById" = EXCLUDED."assignedById",
                   "assignedAt" = $7,
                   "startedAt" = NULL,
                   "completedAt" = NULL,
                   "score" = NULL
               RETURNING "id""#,
            &[
                &new_enrollment_id,
                org_id,
                &resolved_clinic_id,
                &content_id,
                &user_id,
                &actor_id,
                &now,
            ],
        )
        .await?;
    let enrollment_id: String = enrollment_row.get(0);

    let notification_id = generate_id("ntf_")?;
    let subject = "Bài đào tạo mới";
    let body = format!("Bạn được giao bài đào tạo: {content_title}.");
    let notif_meta = json!({
        "contentId": content_id,
        "enrollmentId": enrollment_id,
    });
    tx.execute(
        r#"INSERT INTO "Notification" (
               "id", "organizationId", "clinicId", "userId", "channel", "status",
               "templateKey", "recipient", "subject", "body", "scheduledAt",
               "metadata", "createdAt", "updatedAt"
           )
           VALUES (
               $1, $2, $3, $4, 'IN_APP'::"NotificationChannel", 'SCHEDULED'::"NotificationStatus",
               'LEARNING_ASSIGNMENT', $5, $6, $7, $8,
               $9, $8, $8
           )"#,
        &[
            &notification_id,
            org_id,
            &resolved_clinic_id,
            &user_id,
            &user_email,
            &subject,
            &body,
            &now,
            &notif_meta,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "learning.content_assigned",
            entity_type: "LearningEnrollment",
            entity_id: Some(&enrollment_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "contentId": content_id,
                "userId": user_id,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(AssignLearningContentResponse {
            ok: true,
            enrollment_id,
            content_id,
            user_id,
        }),
    ))
}

pub async fn update_learning_enrollment_status(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateLearningEnrollmentStatusRequest>,
) -> ApiResult<Json<UpdateLearningEnrollmentStatusResponse>> {
    auth.require_view(ViewKey::Learning)?;
    let role_ctx = auth.session.role_context();
    if !has_any_role(role_ctx, SELF_LEARNING_ROLES) {
        return Err(ApiError::Forbidden);
    }

    let enrollment_id = required_text(
        &payload.enrollment_id,
        MAX_ID_LEN,
        "Enrollment ID is required.",
    )?;
    let status = normalize_enrollment_status(&payload.status)
        .ok_or(ApiError::BadRequest("Invalid enrollment status."))?;
    let score = parse_optional_score(payload.score.as_ref())?;

    let can_mutate = has_any_role(role_ctx, MUTABLE_LEARNING_ROLES);
    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let existing = if can_mutate {
        tx.query_opt(
            r#"SELECT "id", "startedAt", "completedAt", "score"::float8
               FROM "LearningEnrollment"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($3) OR "userId" = $4)"#,
            &[&enrollment_id, org_id, clinic_ids, &auth.session.user_id],
        )
        .await?
    } else {
        tx.query_opt(
            r#"SELECT "id", "startedAt", "completedAt", "score"::float8
               FROM "LearningEnrollment"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "userId" = $3"#,
            &[&enrollment_id, org_id, &auth.session.user_id],
        )
        .await?
    }
    .ok_or(ApiError::NotFound)?;

    let prev_started_at: Option<PrimitiveDateTime> = existing.get(1);
    let prev_completed_at: Option<PrimitiveDateTime> = existing.get(2);
    let prev_score: Option<f64> = existing.get(3);

    let next_started_at = if status == "IN_PROGRESS" {
        Some(now)
    } else {
        prev_started_at
    };
    let next_completed_at = match status {
        "COMPLETED" => Some(now),
        "ASSIGNED" => None,
        _ => prev_completed_at,
    };
    let next_score = if status == "COMPLETED" {
        score.or(prev_score)
    } else {
        prev_score
    };

    tx.execute(
        r#"UPDATE "LearningEnrollment"
           SET "status" = $1::text::"LearningEnrollmentStatus",
               "startedAt" = $2,
               "completedAt" = $3,
               "score" = $4::float8::numeric(5, 2)
           WHERE "id" = $5
             AND "organizationId" = $6"#,
        &[
            &status,
            &next_started_at,
            &next_completed_at,
            &next_score,
            &enrollment_id,
            org_id,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "learning.enrollment_updated",
            entity_type: "LearningEnrollment",
            entity_id: Some(&enrollment_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "status": status,
                "score": score,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(UpdateLearningEnrollmentStatusResponse {
        ok: true,
        enrollment_id,
        status,
        score: next_score,
    }))
}

fn normalize_enrollment_status(raw: &str) -> Option<&'static str> {
    let trimmed = raw.trim();
    ENROLLMENT_STATUSES.iter().copied().find(|&s| s == trimmed)
}

fn parse_optional_score(input: Option<&FlexibleNumber>) -> ApiResult<Option<f64>> {
    match optional_number(input, "Score must be a valid number.")? {
        Some(score) if !(0.0..=100.0).contains(&score) => {
            Err(ApiError::BadRequest("Score must be between 0 and 100."))
        }
        score => Ok(score.map(round_2)),
    }
}
