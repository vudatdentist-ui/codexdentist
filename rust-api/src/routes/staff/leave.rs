use super::payroll_inputs::parse_optional_money;
use super::profiles::find_scoped_staff_profile;
use super::responses::StaffActionResponse;
use crate::AppState;
use crate::dates::{end_of_day, parse_date, start_of_day, start_of_today};
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, to_utc_primitive,
    write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{
    FlexibleNumber, MAX_ID_LEN, MAX_NOTE_LEN, decimal_text, optional_text, required_text,
};
use crate::permissions::{ActionKey, ViewKey};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use time::OffsetDateTime;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateLeaveRequestRequest {
    pub staff_profile_id: String,
    pub starts_at: String,
    pub ends_at: Option<String>,
    pub leave_type: Option<String>,
    pub hours: Option<FlexibleNumber>,
    pub reason: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateLeaveRequestStatusRequest {
    pub leave_request_id: String,
    pub status: String,
    pub decision_note: Option<String>,
}

pub async fn create_leave_request(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateLeaveRequestRequest>,
) -> ApiResult<(StatusCode, Json<StaffActionResponse>)> {
    auth.require_view(ViewKey::Staff)?;
    auth.require_action(ActionKey::StaffManage)?;

    let staff_profile_id = required_text(
        &payload.staff_profile_id,
        MAX_ID_LEN,
        "staffProfileId is required.",
    )?;
    let now = OffsetDateTime::now_utc();
    let starts_at = parse_date(&payload.starts_at)
        .map(start_of_day)
        .ok_or(ApiError::BadRequest("Invalid startsAt date."))?;
    let ends_at = match payload.ends_at.as_deref().map(str::trim) {
        Some(raw) if !raw.is_empty() => parse_date(raw)
            .map(end_of_day)
            .ok_or(ApiError::BadRequest("Invalid endsAt date."))?,
        _ => now,
    };
    if starts_at > ends_at {
        return Err(ApiError::BadRequest(
            "startsAt must be on or before endsAt.",
        ));
    }

    let leave_type = optional_text(payload.leave_type.as_deref(), 64, "leaveType is too long.")?
        .unwrap_or_else(|| "ANNUAL".to_owned());
    let hours = parse_optional_money(payload.hours.as_ref())?;
    if let Some(h) = hours
        && h <= 0.0
    {
        return Err(ApiError::BadRequest("hours must be greater than zero."));
    }
    let reason = optional_text(
        payload.reason.as_deref(),
        MAX_NOTE_LEN,
        "reason is too long.",
    )?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let starts_at_p = to_utc_primitive(starts_at);
    let ends_at_p = to_utc_primitive(ends_at);
    let now_p = to_utc_primitive(now);

    let should_approve_immediately = starts_at <= start_of_today(now);
    let status = if should_approve_immediately {
        "APPROVED"
    } else {
        "REQUESTED"
    };
    let decision_note: Option<&str> = if should_approve_immediately {
        Some(concat!(
            "Quản lý tạo nghỉ khẩn cấp trong ngày ",
            "nên hệ thống ghi nhận đã duyệt.",
        ))
    } else {
        None
    };

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let profile = find_scoped_staff_profile(&tx, &auth, &staff_profile_id)
        .await?
        .ok_or(ApiError::NotFound)?;

    let leave_id = generate_id("leave_")?;
    let hours_str = hours.map(decimal_text);

    tx.execute(
        r#"INSERT INTO "LeaveRequest"
            ("id", "organizationId", "clinicId", "staffProfileId", "leaveType",
             "status", "startsAt", "endsAt", "hours", "reason", "decisionNote",
             "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5,
             $6::text::"LeaveStatus", $7, $8, $9::text::numeric, $10, $11,
             $12, $12
           )"#,
        &[
            &leave_id,
            org_id,
            &profile.clinic_id,
            &profile.id,
            &leave_type,
            &status,
            &starts_at_p,
            &ends_at_p,
            &hours_str,
            &reason,
            &decision_note,
            &now_p,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: if should_approve_immediately {
                "leave_request.created_approved_same_day"
            } else {
                "leave_request.created"
            },
            entity_type: "LeaveRequest",
            entity_id: Some(&leave_id),
            ip_address: client_ip.as_deref(),
            metadata: None,
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(StaffActionResponse::simple(
            leave_id,
            Some(status.to_owned()),
        )),
    ))
}

pub async fn update_leave_request_status(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateLeaveRequestStatusRequest>,
) -> ApiResult<(StatusCode, Json<StaffActionResponse>)> {
    auth.require_view(ViewKey::Staff)?;
    auth.require_action(ActionKey::StaffManage)?;

    let leave_request_id = required_text(
        &payload.leave_request_id,
        MAX_ID_LEN,
        "leaveRequestId is required.",
    )?;
    let next_status = match payload.status.trim() {
        "APPROVED" => "APPROVED",
        "REJECTED" => "REJECTED",
        _ => {
            return Err(ApiError::BadRequest("status must be APPROVED or REJECTED."));
        }
    };
    let decision_note = optional_text(
        payload.decision_note.as_deref(),
        MAX_NOTE_LEN,
        "decisionNote is too long.",
    )?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    lock_resources_ordered(&tx, &[("leave_request", &leave_request_id)]).await?;

    let updated = tx
        .query_opt(
            r#"UPDATE "LeaveRequest"
               SET "status" = $1::text::"LeaveStatus",
                   "decisionNote" = $2,
                   "updatedAt" = $3
               WHERE "id" = $4
                 AND "organizationId" = $5
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($6))
               RETURNING "id""#,
            &[
                &next_status,
                &decision_note,
                &now_p,
                &leave_request_id,
                org_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?;

    if updated.is_none() {
        return Err(ApiError::NotFound);
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: if next_status == "APPROVED" {
                "leave_request.approved"
            } else {
                "leave_request.rejected"
            },
            entity_type: "LeaveRequest",
            entity_id: Some(&leave_request_id),
            ip_address: client_ip.as_deref(),
            metadata: None,
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(StaffActionResponse::simple(
            leave_request_id,
            Some(next_status.to_owned()),
        )),
    ))
}
