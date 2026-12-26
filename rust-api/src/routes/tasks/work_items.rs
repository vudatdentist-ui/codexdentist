use crate::AppState;
use crate::access::ensure_active_clinic;
use crate::dates::end_of_day_or;
use crate::db::{AuditLogEntry, database_actor_id, generate_id, to_utc_primitive, write_audit_log};
use crate::error::{ApiError, ApiResult};
use crate::input::{MAX_ARTICLE_LEN, MAX_ID_LEN, MAX_TITLE_LEN, optional_text, required_text};
use crate::permissions::{MUTABLE_TASK_ROLES, ViewKey, can_use_all_clinics, has_any_role};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::OffsetDateTime;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateWorkItemRequest {
    pub title: String,
    pub detail: Option<String>,
    pub patient_id: Option<String>,
    pub assigned_to_id: Option<String>,
    pub clinic_id: Option<String>,
    pub priority: Option<String>,
    pub due_at: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateWorkItemResponse {
    pub ok: bool,
    pub work_item_id: String,
    pub clinic_id: Option<String>,
    pub priority: &'static str,
    pub status: &'static str,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompleteWorkItemRequest {
    pub work_item_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompleteWorkItemResponse {
    pub ok: bool,
    pub work_item_id: String,
    pub status: &'static str,
}

pub async fn create_work_item(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateWorkItemRequest>,
) -> ApiResult<(StatusCode, Json<CreateWorkItemResponse>)> {
    auth.require_view(ViewKey::Dashboard)?;
    let role_ctx = auth.session.role_context();
    if !has_any_role(role_ctx, MUTABLE_TASK_ROLES) {
        return Err(ApiError::Forbidden);
    }

    let title = required_text(&payload.title, MAX_TITLE_LEN, "Task title is required.")?;
    let detail = optional_text(
        payload.detail.as_deref(),
        MAX_ARTICLE_LEN,
        "Input field exceeds maximum length.",
    )?;
    let patient_id = optional_text(
        payload.patient_id.as_deref(),
        MAX_ID_LEN,
        "Input field exceeds maximum length.",
    )?;
    let assigned_to_id = optional_text(
        payload.assigned_to_id.as_deref(),
        MAX_ID_LEN,
        "Input field exceeds maximum length.",
    )?;
    let requested_clinic_id = optional_text(
        payload.clinic_id.as_deref(),
        MAX_ID_LEN,
        "Input field exceeds maximum length.",
    )?;
    let priority = normalize_priority(payload.priority.as_deref());

    let now_dt = OffsetDateTime::now_utc();
    let due_at_dt = end_of_day_or(payload.due_at.as_deref(), now_dt, "Invalid due date value.")?;
    let due_at = to_utc_primitive(due_at_dt);
    let now = to_utc_primitive(now_dt);

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let scoped_clinic_id: Option<String> = if let Some(ref pid) = patient_id {
        let patient_row = tx
            .query_opt(
                r#"SELECT "clinicId"
                   FROM "Patient"
                   WHERE "id" = $1
                     AND "organizationId" = $2
                     AND "clinicId" = ANY($3)"#,
                &[pid, org_id, clinic_ids],
            )
            .await?
            .ok_or(ApiError::NotFound)?;
        Some(patient_row.get(0))
    } else if let Some(ref cid) = requested_clinic_id {
        if !clinic_ids.iter().any(|allowed| allowed == cid) {
            return Err(ApiError::Forbidden);
        }
        ensure_active_clinic(&tx, org_id, cid).await?;
        Some(cid.clone())
    } else {
        auth.session
            .active_clinic_id
            .clone()
            .or_else(|| clinic_ids.first().cloned())
    };

    if scoped_clinic_id.is_none() && !can_use_all_clinics(role_ctx) {
        return Err(ApiError::Forbidden);
    }

    if let Some(ref assignee_id) = assigned_to_id {
        let assignee = tx
            .query_opt(
                r#"SELECT "id"
                   FROM "User"
                   WHERE "id" = $1
                     AND "organizationId" = $2
                     AND "active" = true"#,
                &[assignee_id, org_id],
            )
            .await?;
        if assignee.is_none() {
            return Err(ApiError::BadRequest("Assigned user was not found."));
        }
    }

    let work_item_id = generate_id("wrk_")?;
    tx.execute(
        r#"INSERT INTO "WorkItem" (
               "id", "organizationId", "clinicId", "patientId", "assignedToId",
               "createdById", "sourceKind", "priority", "status",
               "title", "detail", "dueAt", "createdAt", "updatedAt"
           )
           VALUES (
               $1, $2, $3, $4, $5,
               $6, 'manual', $7, 'OPEN',
               $8, $9, $10, $11, $11
           )"#,
        &[
            &work_item_id,
            org_id,
            &scoped_clinic_id,
            &patient_id,
            &assigned_to_id,
            &actor_id,
            &priority,
            &title,
            &detail,
            &due_at,
            &now,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "work_item.created",
            entity_type: "WorkItem",
            entity_id: Some(&work_item_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "patientId": patient_id,
                "assignedToId": assigned_to_id,
                "priority": priority,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(CreateWorkItemResponse {
            ok: true,
            work_item_id,
            clinic_id: scoped_clinic_id,
            priority,
            status: "OPEN",
        }),
    ))
}

pub async fn complete_work_item(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CompleteWorkItemRequest>,
) -> ApiResult<Json<CompleteWorkItemResponse>> {
    auth.require_view(ViewKey::Dashboard)?;
    if !has_any_role(auth.session.role_context(), MUTABLE_TASK_ROLES) {
        return Err(ApiError::Forbidden);
    }

    let work_item_id = required_text(
        &payload.work_item_id,
        MAX_ID_LEN,
        "Work item ID is required.",
    )?;

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let updated = tx
        .execute(
            r#"UPDATE "WorkItem"
               SET "status" = 'DONE',
                   "completedAt" = $1,
                   "completedById" = $2,
                   "updatedAt" = $1
               WHERE "id" = $3
                 AND "organizationId" = $4
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($5))"#,
            &[&now, &actor_id, &work_item_id, org_id, clinic_ids],
        )
        .await?;

    if updated != 1 {
        return Err(ApiError::NotFound);
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "work_item.completed",
            entity_type: "WorkItem",
            entity_id: Some(&work_item_id),
            ip_address: client_ip.as_deref(),
            metadata: None,
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(CompleteWorkItemResponse {
        ok: true,
        work_item_id,
        status: "DONE",
    }))
}

pub(super) fn normalize_priority(raw: Option<&str>) -> &'static str {
    match raw.map(str::trim) {
        Some("high") => "high",
        Some("low") => "low",
        _ => "medium",
    }
}
