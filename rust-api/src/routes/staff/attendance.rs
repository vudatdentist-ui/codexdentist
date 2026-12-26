use super::profiles::find_scoped_staff_profile;
use super::responses::StaffActionResponse;
use crate::AppState;
use crate::dates::{VIETNAM, parse_clock_time, parse_date};
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, to_utc_primitive,
    write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{MAX_ID_LEN, MAX_NOTE_LEN, MAX_TEXT_LEN, optional_text, required_text};
use crate::permissions::{ActionKey, ViewKey};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::json;
use time::{OffsetDateTime, PrimitiveDateTime};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateStaffShiftRequest {
    pub staff_profile_id: String,
    pub clinic_id: String,
    pub date: String,
    pub start_time: String,
    pub end_time: String,
    pub role_on_shift: Option<String>,
    pub notes: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClockInStaffRequest {
    pub staff_profile_id: String,
    pub clinic_id: String,
    pub note: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClockOutStaffRequest {
    pub attendance_log_id: String,
    pub out_status: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdjustAttendanceLogRequest {
    pub attendance_log_id: String,
    pub clock_in_date: String,
    pub clock_in_time: String,
    pub clock_out_date: Option<String>,
    pub clock_out_time: Option<String>,
    pub out_status: Option<String>,
    pub note: Option<String>,
}

pub async fn create_staff_shift(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateStaffShiftRequest>,
) -> ApiResult<(StatusCode, Json<StaffActionResponse>)> {
    auth.require_view(ViewKey::Staff)?;
    auth.require_action(ActionKey::StaffManage)?;

    let staff_profile_id = required_text(
        &payload.staff_profile_id,
        MAX_ID_LEN,
        "staffProfileId is required.",
    )?;
    let clinic_id = required_text(&payload.clinic_id, MAX_ID_LEN, "clinicId is required.")?;
    let starts_at = parse_vietnam_date_time(&payload.date, &payload.start_time)
        .ok_or(ApiError::BadRequest("Invalid shift start date or time."))?;
    let ends_at = parse_vietnam_date_time(&payload.date, &payload.end_time)
        .ok_or(ApiError::BadRequest("Invalid shift end date or time."))?;
    if starts_at >= ends_at {
        return Err(ApiError::BadRequest(
            "Shift start must be before shift end.",
        ));
    }
    if !auth.accessible_clinic_ids.contains(&clinic_id) {
        return Err(ApiError::Forbidden);
    }

    let role_on_shift = optional_text(
        payload.role_on_shift.as_deref(),
        MAX_TEXT_LEN,
        "roleOnShift is too long.",
    )?;
    let notes = optional_text(payload.notes.as_deref(), MAX_NOTE_LEN, "notes is too long.")?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let starts_at_p = to_utc_primitive(starts_at);
    let ends_at_p = to_utc_primitive(ends_at);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let profile = find_scoped_staff_profile(&tx, &auth, &staff_profile_id)
        .await?
        .ok_or(ApiError::NotFound)?;

    let shift_id = generate_id("shift_")?;
    tx.execute(
        r#"INSERT INTO "StaffShift"
            ("id", "organizationId", "clinicId", "staffProfileId", "status",
             "roleOnShift", "startsAt", "endsAt", "notes", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, 'SCHEDULED'::"StaffShiftStatus",
             $5, $6, $7, $8, $9, $9
           )"#,
        &[
            &shift_id,
            org_id,
            &clinic_id,
            &profile.id,
            &role_on_shift,
            &starts_at_p,
            &ends_at_p,
            &notes,
            &now_p,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "staff_shift.created",
            entity_type: "StaffShift",
            entity_id: Some(&shift_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "staffProfileId": profile.id,
                "clinicId": clinic_id,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(StaffActionResponse::simple(
            shift_id,
            Some("SCHEDULED".to_owned()),
        )),
    ))
}

pub async fn clock_in_staff(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<ClockInStaffRequest>,
) -> ApiResult<(StatusCode, Json<StaffActionResponse>)> {
    auth.require_view(ViewKey::Staff)?;
    auth.require_action(ActionKey::StaffManage)?;

    let staff_profile_id = required_text(
        &payload.staff_profile_id,
        MAX_ID_LEN,
        "staffProfileId is required.",
    )?;
    let clinic_id = required_text(&payload.clinic_id, MAX_ID_LEN, "clinicId is required.")?;
    if !auth.accessible_clinic_ids.contains(&clinic_id) {
        return Err(ApiError::Forbidden);
    }
    let note = optional_text(payload.note.as_deref(), MAX_NOTE_LEN, "note is too long.")?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let profile = find_scoped_staff_profile(&tx, &auth, &staff_profile_id)
        .await?
        .ok_or(ApiError::NotFound)?;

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
            "Staff member already has an open attendance session.",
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
            action: "attendance.clock_in",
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

pub async fn clock_out_staff(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<ClockOutStaffRequest>,
) -> ApiResult<(StatusCode, Json<StaffActionResponse>)> {
    auth.require_view(ViewKey::Staff)?;
    auth.require_action(ActionKey::StaffManage)?;

    let attendance_log_id = required_text(
        &payload.attendance_log_id,
        MAX_ID_LEN,
        "attendanceLogId is required.",
    )?;
    let out_status = optional_text(payload.out_status.as_deref(), 64, "outStatus is too long.")?
        .unwrap_or_else(|| "NORMAL".to_owned());

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    lock_resources_ordered(&tx, &[("attendance_log", &attendance_log_id)]).await?;

    let updated = tx
        .query_opt(
            r#"UPDATE "AttendanceLog"
               SET "clockOutAt" = $1,
                   "outStatus" = $2,
                   "updatedAt" = $1
               WHERE "id" = $3
                 AND "organizationId" = $4
                 AND "clinicId" = ANY($5)
                 AND "clockOutAt" IS NULL
               RETURNING "id""#,
            &[
                &now_p,
                &out_status,
                &attendance_log_id,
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
            action: "attendance.clock_out",
            entity_type: "AttendanceLog",
            entity_id: Some(&attendance_log_id),
            ip_address: client_ip.as_deref(),
            metadata: None,
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(StaffActionResponse::simple(
            attendance_log_id,
            Some(out_status),
        )),
    ))
}

pub async fn adjust_attendance_log(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<AdjustAttendanceLogRequest>,
) -> ApiResult<(StatusCode, Json<StaffActionResponse>)> {
    auth.require_view(ViewKey::Staff)?;
    auth.require_action(ActionKey::StaffManage)?;

    let attendance_log_id = required_text(
        &payload.attendance_log_id,
        MAX_ID_LEN,
        "attendanceLogId is required.",
    )?;
    let clock_in_at = parse_vietnam_date_time(&payload.clock_in_date, &payload.clock_in_time)
        .ok_or(ApiError::BadRequest("Invalid clockIn date or time."))?;

    let out_date = payload
        .clock_out_date
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty());
    let out_time = payload
        .clock_out_time
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty());

    let clock_out_at = match (out_date, out_time) {
        (Some(d), Some(t)) => {
            let parsed = parse_vietnam_date_time(d, t)
                .ok_or(ApiError::BadRequest("Invalid clockOut date or time."))?;
            if clock_in_at >= parsed {
                return Err(ApiError::BadRequest(
                    "clockInAt must be earlier than clockOutAt.",
                ));
            }
            Some(parsed)
        }
        (None, None) => None,
        _ => {
            return Err(ApiError::BadRequest(
                "Both clockOutDate and clockOutTime are required when setting clock out.",
            ));
        }
    };

    let out_status = optional_text(payload.out_status.as_deref(), 64, "outStatus is too long.")?
        .unwrap_or_else(|| "ADJUSTED".to_owned());
    let note = optional_text(payload.note.as_deref(), MAX_NOTE_LEN, "note is too long.")?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let clock_in_p = to_utc_primitive(clock_in_at);
    let clock_out_p = clock_out_at.map(to_utc_primitive);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    lock_resources_ordered(&tx, &[("attendance_log", &attendance_log_id)]).await?;

    let updated = tx
        .query_opt(
            r#"UPDATE "AttendanceLog"
               SET "clockInAt" = $1,
                   "clockOutAt" = $2,
                   "outStatus" = $3,
                   "note" = $4,
                   "adjusted" = true,
                   "updatedAt" = $5
               WHERE "id" = $6
                 AND "organizationId" = $7
                 AND "clinicId" = ANY($8)
               RETURNING "id""#,
            &[
                &clock_in_p,
                &clock_out_p,
                &out_status,
                &note,
                &now_p,
                &attendance_log_id,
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
            action: "attendance.adjusted",
            entity_type: "AttendanceLog",
            entity_id: Some(&attendance_log_id),
            ip_address: client_ip.as_deref(),
            metadata: None,
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(StaffActionResponse::simple(
            attendance_log_id,
            Some(out_status),
        )),
    ))
}

fn parse_vietnam_date_time(date_raw: &str, time_raw: &str) -> Option<OffsetDateTime> {
    let date = parse_date(date_raw)?;
    let time = parse_clock_time(time_raw)?;
    Some(PrimitiveDateTime::new(date, time).assume_offset(VIETNAM))
}
