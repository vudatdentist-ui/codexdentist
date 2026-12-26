use super::payroll_inputs::parse_optional_money;
use super::profiles::{ScopedStaffProfile, ensure_staff_profiles, preferred_clinic_id};
use super::responses::StaffActionResponse;
use crate::AppState;
use crate::dates::{end_of_day, parse_date, start_of_day};
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, to_utc_primitive,
    write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{FlexibleNumber, MAX_NOTE_LEN, decimal_text, optional_text};
use crate::permissions::ViewKey;
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::json;
use time::OffsetDateTime;
use tokio_postgres::Transaction;

const SELF_LEAVE_TYPES: &[&str] = &["ANNUAL", "SICK", "UNPAID", "TRAINING"];

const SELF_OUT_STATUSES: &[&str] = &["NORMAL", "EARLY", "OVERTIME", "EMERGENCY"];

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClockInCurrentStaffRequest {
    pub note: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClockOutCurrentStaffRequest {
    pub out_status: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateCurrentStaffLeaveRequest {
    pub starts_at: String,
    pub ends_at: Option<String>,
    pub leave_type: String,
    pub hours: Option<FlexibleNumber>,
    pub reason: Option<String>,
}

pub async fn clock_in_current_staff(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<ClockInCurrentStaffRequest>,
) -> ApiResult<(StatusCode, Json<StaffActionResponse>)> {
    auth.require_view(ViewKey::EmployeeApp)?;

    let note = optional_text(payload.note.as_deref(), MAX_NOTE_LEN, "note is too long.")?;
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let profile = find_current_staff_profile(&tx, &auth)
        .await?
        .ok_or(ApiError::NotFound)?;

    let clinic_id = preferred_clinic_id(&auth, profile.clinic_id.as_deref()).ok_or(
        ApiError::BadRequest("No active clinic assigned to staff profile."),
    )?;

    lock_resources_ordered(&tx, &[("staff_attendance", &profile.id)]).await?;

    let has_open = tx
        .query_opt(
            r#"SELECT "id"
               FROM "AttendanceLog"
               WHERE "staffProfileId" = $1
                 AND "organizationId" = $2
                 AND "clockOutAt" IS NULL
               LIMIT 1"#,
            &[&profile.id, org_id],
        )
        .await?
        .is_some();
    if has_open {
        return Err(ApiError::Conflict(
            "You already have an open attendance session.",
        ));
    }

    let log_id = generate_id("att_")?;
    tx.execute(
        r#"INSERT INTO "AttendanceLog"
            ("id", "organizationId", "clinicId", "staffProfileId", "clockInAt",
             "source", "note", "adjusted", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5,
             'STAFF'::"MobileAppType", $6, false, $5, $5
           )"#,
        &[&log_id, org_id, &clinic_id, &profile.id, &now_p, &note],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "employee_app.clock_in",
            entity_type: "AttendanceLog",
            entity_id: Some(&log_id),
            ip_address: client_ip.as_deref(),
            metadata: None,
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(StaffActionResponse::simple(log_id, None)),
    ))
}

pub async fn clock_out_current_staff(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<ClockOutCurrentStaffRequest>,
) -> ApiResult<(StatusCode, Json<StaffActionResponse>)> {
    auth.require_view(ViewKey::EmployeeApp)?;

    let out_status = normalize_self_out_status(payload.out_status.as_deref());
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let profile = find_current_staff_profile(&tx, &auth)
        .await?
        .ok_or(ApiError::NotFound)?;

    lock_resources_ordered(&tx, &[("staff_attendance", &profile.id)]).await?;

    let open_row = tx
        .query_opt(
            r#"SELECT "id"
               FROM "AttendanceLog"
               WHERE "organizationId" = $1
                 AND "staffProfileId" = $2
                 AND "clinicId" = ANY($3)
                 AND "clockOutAt" IS NULL
               ORDER BY "clockInAt" DESC
               LIMIT 1
               FOR UPDATE"#,
            &[org_id, &profile.id, &auth.accessible_clinic_ids],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let log_id: String = open_row.get(0);
    tx.execute(
        r#"UPDATE "AttendanceLog"
           SET "clockOutAt" = $1,
               "outStatus" = $2,
               "updatedAt" = $1
           WHERE "id" = $3
             AND "staffProfileId" = $4
             AND "organizationId" = $5"#,
        &[&now_p, &out_status, &log_id, &profile.id, org_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "employee_app.clock_out",
            entity_type: "AttendanceLog",
            entity_id: Some(&log_id),
            ip_address: client_ip.as_deref(),
            metadata: None,
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(StaffActionResponse::simple(
            log_id,
            Some(out_status.to_owned()),
        )),
    ))
}

pub async fn create_current_staff_leave_request(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateCurrentStaffLeaveRequest>,
) -> ApiResult<(StatusCode, Json<StaffActionResponse>)> {
    auth.require_view(ViewKey::EmployeeApp)?;

    let leave_type = normalize_self_leave_type(&payload.leave_type)
        .ok_or(ApiError::BadRequest("Invalid leaveType."))?;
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

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let profile = find_current_staff_profile(&tx, &auth)
        .await?
        .ok_or(ApiError::NotFound)?;

    let leave_id = generate_id("leave_")?;
    let hours_str = hours.map(decimal_text);

    tx.execute(
        r#"INSERT INTO "LeaveRequest"
            ("id", "organizationId", "clinicId", "staffProfileId", "leaveType",
             "status", "startsAt", "endsAt", "hours", "reason", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5,
             'REQUESTED'::"LeaveStatus", $6, $7, $8::text::numeric, $9, $10, $10
           )"#,
        &[
            &leave_id,
            org_id,
            &profile.clinic_id,
            &profile.id,
            &leave_type,
            &starts_at_p,
            &ends_at_p,
            &hours_str,
            &reason,
            &now_p,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "employee_app.leave_requested",
            entity_type: "LeaveRequest",
            entity_id: Some(&leave_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "leaveType": leave_type })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(StaffActionResponse::simple(
            leave_id,
            Some("REQUESTED".to_owned()),
        )),
    ))
}

async fn find_current_staff_profile(
    tx: &Transaction<'_>,
    auth: &AuthContext,
) -> ApiResult<Option<ScopedStaffProfile>> {
    ensure_staff_profiles(tx, auth, true).await?;

    let row = tx
        .query_opt(
            r#"SELECT sp."id", sp."clinicId"
               FROM "StaffProfile" sp
               JOIN "User" u ON u."id" = sp."userId"
               WHERE sp."organizationId" = $1
                 AND sp."userId" = $2
                 AND sp."active" = true
                 AND u."active" = true
                 AND (sp."clinicId" IS NULL OR sp."clinicId" = ANY($3))
               LIMIT 1"#,
            &[
                &auth.session.organization_id,
                &auth.session.user_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?;

    Ok(row.map(|r| ScopedStaffProfile {
        id: r.get(0),
        clinic_id: r.get(1),
    }))
}

fn normalize_self_leave_type(value: &str) -> Option<&'static str> {
    let normalized = value.trim().to_uppercase();
    SELF_LEAVE_TYPES
        .iter()
        .copied()
        .find(|candidate| *candidate == normalized)
}

fn normalize_self_out_status(value: Option<&str>) -> &'static str {
    let Some(raw) = value else {
        return "NORMAL";
    };
    let normalized = raw.trim().to_uppercase();
    SELF_OUT_STATUSES
        .iter()
        .copied()
        .find(|candidate| *candidate == normalized)
        .unwrap_or("NORMAL")
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn self_service_request_dtos_cannot_target_other_users() {
        // Extra userId / staffProfileId fields from untrusted clients are ignored.
        let clock_in: ClockInCurrentStaffRequest =
            serde_json::from_str(r#"{"staffProfileId":"sp_victim","note":"Morning shift"}"#)
                .unwrap();
        assert_eq!(clock_in.note.as_deref(), Some("Morning shift"));

        let leave_json = concat!(
            r#"{"staffProfileId":"sp_victim","startsAt":"2026-05-10","#,
            r#""endsAt":"2026-05-11","leaveType":"annual","hours":8}"#,
        );
        let leave: CreateCurrentStaffLeaveRequest = serde_json::from_str(leave_json).unwrap();
        assert_eq!(normalize_self_leave_type(&leave.leave_type), Some("ANNUAL"));
        assert_eq!(normalize_self_leave_type("INVALID"), None);
        assert_eq!(normalize_self_out_status(Some("overtime")), "OVERTIME");
        assert_eq!(normalize_self_out_status(Some("HACKED")), "NORMAL");
    }
}
