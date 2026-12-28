use crate::AppState;
use crate::access::require_clinic_access;
use crate::dates::{VIETNAM, iso_utc, parse_clock_time, parse_date};
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, to_utc_primitive,
    write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{MAX_ID_LEN, optional_text, required_text};
use crate::permissions::{ActionKey, ViewKey};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::format_description::well_known::Rfc3339;
use time::{Duration, OffsetDateTime, PrimitiveDateTime};
use tokio_postgres::IsolationLevel;

const DEFAULT_DURATION_MINUTES: i64 = 30;

const MIN_DURATION_MINUTES: i64 = 15;

const MAX_DURATION_MINUTES: i64 = 240;

const MAX_REASON_LEN: usize = 500;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateAppointmentRequest {
    pub clinic_id: String,
    pub patient_id: String,
    pub provider_id: String,
    pub chair_id: Option<String>,
    pub date: Option<String>,
    pub start_time: Option<String>,
    pub duration: Option<i64>,
    pub starts_at: Option<String>,
    pub ends_at: Option<String>,
    pub reason: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RescheduleAppointmentRequest {
    pub appointment_id: String,
    pub expected_starts_at: String,
    pub expected_ends_at: String,
    pub date: Option<String>,
    pub start_time: Option<String>,
    pub duration: Option<i64>,
    pub starts_at: Option<String>,
    pub ends_at: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateAppointmentResponse {
    pub ok: bool,
    pub id: String,
    pub clinic_id: String,
    pub patient_id: String,
    pub provider_id: String,
    pub chair_id: Option<String>,
    pub status: &'static str,
    pub starts_at: String,
    pub ends_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RescheduleAppointmentResponse {
    pub ok: bool,
    pub id: String,
    pub clinic_id: String,
    pub patient_id: String,
    pub provider_id: String,
    pub chair_id: Option<String>,
    pub starts_at: String,
    pub ends_at: String,
}

pub async fn create_appointment(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateAppointmentRequest>,
) -> ApiResult<(StatusCode, Json<CreateAppointmentResponse>)> {
    auth.require_view(ViewKey::Schedule)?;
    auth.require_action(ActionKey::AppointmentCreate)?;

    let clinic_id = required_text(&payload.clinic_id, MAX_ID_LEN, "Clinic ID is required.")?;
    let patient_id = required_text(&payload.patient_id, MAX_ID_LEN, "Patient ID is required.")?;
    let provider_id = required_text(&payload.provider_id, MAX_ID_LEN, "Provider ID is required.")?;
    let chair_id = optional_text(
        payload.chair_id.as_deref(),
        MAX_ID_LEN,
        "Input field exceeds maximum length.",
    )?;
    let reason = required_text(
        &payload.reason,
        MAX_REASON_LEN,
        "Appointment reason is required.",
    )?;

    require_clinic_access(&auth, &clinic_id)?;

    let (starts_at, ends_at) = resolve_appointment_window(
        payload.starts_at.as_deref(),
        payload.ends_at.as_deref(),
        payload.date.as_deref(),
        payload.start_time.as_deref(),
        payload.duration,
    )?;

    let starts_at_p = to_utc_primitive(starts_at);
    let ends_at_p = to_utc_primitive(ends_at);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let org_id = &auth.session.organization_id;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);

    let mut db = state.pool.get().await?;
    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::ReadCommitted)
        .start()
        .await?;

    // Acquire deterministic sorted transaction-scoped advisory locks BEFORE checking
    // overlapping active appointments to prevent provider/chair double-booking races
    // and lock-order deadlocks.
    let provider_lock = format!("{org_id}:{provider_id}");
    let patient_lock = format!("{org_id}:{patient_id}");
    let chair_lock = chair_id.as_deref().map(|cid| format!("{org_id}:{cid}"));
    let mut lock_keys = vec![
        ("appointment_provider", provider_lock.as_str()),
        ("appointment_patient", patient_lock.as_str()),
    ];
    if let Some(ref clk) = chair_lock {
        lock_keys.push(("appointment_chair", clk.as_str()));
    }
    lock_resources_ordered(&tx, &lock_keys).await?;

    let clinic_valid = tx
        .query_opt(
            r#"SELECT 1
               FROM "Clinic"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "active" = true"#,
            &[&clinic_id, org_id],
        )
        .await?;
    if clinic_valid.is_none() {
        return Err(ApiError::BadRequest(
            "Selected clinic is inactive or unavailable.",
        ));
    }

    let patient_valid = tx
        .query_opt(
            r#"SELECT 1
               FROM "Patient"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = $3"#,
            &[&patient_id, org_id, &clinic_id],
        )
        .await?;
    if patient_valid.is_none() {
        return Err(ApiError::NotFound);
    }

    validate_booking_resources(&tx, org_id, &clinic_id, &provider_id, chair_id.as_deref()).await?;

    let slot = Slot {
        starts_at: starts_at_p,
        ends_at: ends_at_p,
        provider_id: &provider_id,
        chair_id: chair_id.as_deref(),
        patient_id: &patient_id,
    };
    if slot.is_taken(&tx, org_id, None).await? {
        return Err(ApiError::Conflict(
            "This patient, provider or chair already has an overlapping appointment.",
        ));
    }

    let appointment_id = generate_id("appt_")?;
    let initial_status = "CONFIRMED";
    let source = "staff";

    tx.execute(
        r#"INSERT INTO "Appointment" (
               "id",
               "clinicId",
               "patientId",
               "providerId",
               "chairId",
               "status",
               "startsAt",
               "endsAt",
               "reason",
               "source",
               "createdAt",
               "updatedAt"
           )
           VALUES (
               $1,
               $2,
               $3,
               $4,
               $5,
               $6::text::"AppointmentStatus",
               $7,
               $8,
               $9,
               $10,
               $11,
               $11
           )"#,
        &[
            &appointment_id,
            &clinic_id,
            &patient_id,
            &provider_id,
            &chair_id,
            &initial_status,
            &starts_at_p,
            &ends_at_p,
            &reason,
            &source,
            &now_p,
        ],
    )
    .await?;

    let starts_iso = iso_utc(starts_at);
    let ends_iso = iso_utc(ends_at);

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: database_actor_id(&auth.session.user_id),
            action: "appointment.created",
            entity_type: "Appointment",
            entity_id: Some(&appointment_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "clinicId": clinic_id,
                "patientId": patient_id,
                "providerId": provider_id,
                "chairId": chair_id,
                "startsAt": starts_iso,
                "endsAt": ends_iso,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(CreateAppointmentResponse {
            ok: true,
            id: appointment_id,
            clinic_id,
            patient_id,
            provider_id,
            chair_id,
            status: initial_status,
            starts_at: starts_iso,
            ends_at: ends_iso,
        }),
    ))
}

/// Who and what an appointment keeps occupied, and when.
pub(super) struct Slot<'a> {
    pub(super) starts_at: PrimitiveDateTime,
    pub(super) ends_at: PrimitiveDateTime,
    pub(super) provider_id: &'a str,
    pub(super) chair_id: Option<&'a str>,
    pub(super) patient_id: &'a str,
}

impl Slot<'_> {
    /// Whether another appointment that still stands needs the same person or chair then.
    pub(super) async fn is_taken(
        &self,
        tx: &tokio_postgres::Transaction<'_>,
        org_id: &str,
        own_appointment_id: Option<&str>,
    ) -> ApiResult<bool> {
        let other = tx
            .query_opt(
                r#"SELECT 1
                   FROM "Appointment" a
                   JOIN "Clinic" c ON c."id" = a."clinicId"
                   WHERE c."organizationId" = $1
                     AND a."id" IS DISTINCT FROM $2
                     AND a."status" NOT IN (
                         'CANCELLED'::"AppointmentStatus",
                         'NO_SHOW'::"AppointmentStatus"
                     )
                     AND a."startsAt" < $3
                     AND a."endsAt" > $4
                     AND (a."providerId" = $5 OR a."chairId" = $6 OR a."patientId" = $7)
                   LIMIT 1"#,
                &[
                    &org_id,
                    &own_appointment_id,
                    &self.ends_at,
                    &self.starts_at,
                    &self.provider_id,
                    &self.chair_id,
                    &self.patient_id,
                ],
            )
            .await?;
        Ok(other.is_some())
    }
}

async fn validate_booking_resources(
    tx: &tokio_postgres::Transaction<'_>,
    org_id: &str,
    clinic_id: &str,
    provider_id: &str,
    chair_id: Option<&str>,
) -> ApiResult<()> {
    let provider_valid = tx
        .query_opt(
            r#"SELECT 1
               FROM "User" u
               WHERE u."id" = $1
                 AND u."organizationId" = $2
                 AND u."active" = true
                 AND EXISTS (
                     SELECT 1
                     FROM "UserClinic" uc
                     WHERE uc."userId" = u."id"
                       AND uc."clinicId" = $3
                 )
                 AND (
                     u."role" IN (
                         'DENTIST'::"UserRole",
                         'HYGIENIST'::"UserRole",
                         'CLINIC_MANAGER'::"UserRole"
                     )
                     OR EXISTS (
                         SELECT 1
                         FROM "UserRoleAssignment" ura
                         WHERE ura."userId" = u."id"
                           AND ura."organizationId" = $2
                           AND ura."active" = true
                           AND ura."role" IN (
                               'DENTIST'::"UserRole",
                               'HYGIENIST'::"UserRole",
                               'CLINIC_MANAGER'::"UserRole"
                           )
                           AND (ura."clinicId" IS NULL OR ura."clinicId" = $3)
                     )
                 )"#,
            &[&provider_id, &org_id, &clinic_id],
        )
        .await?;
    if provider_valid.is_none() {
        return Err(ApiError::NotFound);
    }

    if let Some(cid) = chair_id {
        let chair_valid = tx
            .query_opt(
                r#"SELECT 1
                   FROM "Chair" chr
                   JOIN "Clinic" c ON c."id" = chr."clinicId"
                   WHERE chr."id" = $1
                     AND chr."clinicId" = $2
                     AND c."organizationId" = $3
                     AND chr."active" = true"#,
                &[&cid, &clinic_id, &org_id],
            )
            .await?;
        if chair_valid.is_none() {
            return Err(ApiError::NotFound);
        }
    }

    Ok(())
}

pub async fn reschedule_appointment(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<RescheduleAppointmentRequest>,
) -> ApiResult<Json<RescheduleAppointmentResponse>> {
    auth.require_view(ViewKey::Schedule)?;
    auth.require_action(ActionKey::AppointmentUpdate)?;

    let appointment_id = required_text(
        &payload.appointment_id,
        MAX_ID_LEN,
        "Appointment ID is required.",
    )?;
    let expected_start = OffsetDateTime::parse(&payload.expected_starts_at, &Rfc3339)
        .map_err(|_| ApiError::BadRequest("Invalid original appointment time."))?;
    let expected_end = OffsetDateTime::parse(&payload.expected_ends_at, &Rfc3339)
        .map_err(|_| ApiError::BadRequest("Invalid original appointment time."))?;
    let (starts_at, ends_at) = resolve_appointment_window(
        payload.starts_at.as_deref(),
        payload.ends_at.as_deref(),
        payload.date.as_deref(),
        payload.start_time.as_deref(),
        payload.duration,
    )?;
    let starts_at_p = to_utc_primitive(starts_at);
    let ends_at_p = to_utc_primitive(ends_at);
    let org_id = &auth.session.organization_id;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let mut db = state.pool.get().await?;
    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::ReadCommitted)
        .start()
        .await?;

    let accessible_clinics = &auth.accessible_clinic_ids;
    let preview = tx
        .query_opt(
            r#"SELECT a."patientId", a."providerId", a."chairId"
               FROM "Appointment" a
               JOIN "Clinic" c ON c."id" = a."clinicId"
               JOIN "Patient" p ON p."id" = a."patientId"
               WHERE a."id" = $1
                 AND c."organizationId" = $2
                 AND p."organizationId" = $2
                 AND a."clinicId" = ANY($3)"#,
            &[&appointment_id, org_id, accessible_clinics],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let preview_patient_id: String = preview.get(0);
    let preview_provider_id: String = preview.get(1);
    let preview_chair_id: Option<String> = preview.get(2);

    let provider_lock = format!("{org_id}:{preview_provider_id}");
    let patient_lock = format!("{org_id}:{preview_patient_id}");
    let existing_chair_lock = preview_chair_id
        .as_deref()
        .map(|cid| format!("{org_id}:{cid}"));
    let mut lock_keys = vec![
        ("appointment_provider", provider_lock.as_str()),
        ("appointment_patient", patient_lock.as_str()),
    ];
    if let Some(ref key) = existing_chair_lock {
        lock_keys.push(("appointment_chair", key.as_str()));
    }
    lock_resources_ordered(&tx, &lock_keys).await?;

    let row = tx
        .query_opt(
            r#"SELECT
                   a."clinicId",
                   a."patientId",
                   a."providerId",
                   a."chairId",
                   a."startsAt",
                   a."endsAt",
                   a."status"::text
               FROM "Appointment" a
               JOIN "Clinic" c ON c."id" = a."clinicId"
               JOIN "Patient" p ON p."id" = a."patientId"
               WHERE a."id" = $1
                 AND c."organizationId" = $2
                 AND p."organizationId" = $2
                 AND a."clinicId" = ANY($3)
               AND c."active" AND p."clinicId" = a."clinicId"
               FOR UPDATE OF a"#,
            &[&appointment_id, org_id, accessible_clinics],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let clinic_id: String = row.get(0);
    let patient_id: String = row.get(1);
    let provider_id: String = row.get(2);
    let chair_id: Option<String> = row.get(3);
    let original_start: PrimitiveDateTime = row.get(4);
    let original_end: PrimitiveDateTime = row.get(5);
    let previous_status: String = row.get(6);
    let now_utc = OffsetDateTime::now_utc();
    if patient_id != preview_patient_id
        || provider_id != preview_provider_id
        || chair_id != preview_chair_id
        || original_start.assume_utc() != expected_start
        || original_end.assume_utc() != expected_end
        || !matches!(previous_status.as_str(), "REQUESTED" | "CONFIRMED")
        || is_before_today_in_vietnam(expected_start, now_utc)
        || starts_at <= now_utc
    {
        return Err(ApiError::Conflict(
            "Appointment changed, closed or in the past.",
        ));
    }
    validate_booking_resources(&tx, org_id, &clinic_id, &provider_id, chair_id.as_deref()).await?;
    let slot = Slot {
        starts_at: starts_at_p,
        ends_at: ends_at_p,
        provider_id: &provider_id,
        chair_id: chair_id.as_deref(),
        patient_id: &patient_id,
    };
    if slot.is_taken(&tx, org_id, Some(&appointment_id)).await? {
        return Err(ApiError::Conflict("Overlapping appointment."));
    }

    let now = to_utc_primitive(OffsetDateTime::now_utc());
    tx.execute(
        r#"UPDATE "Appointment" SET "startsAt" = $1, "endsAt" = $2, "updatedAt" = $3
           WHERE "id" = $4 AND "clinicId" = $5"#,
        &[&starts_at_p, &ends_at_p, &now, &appointment_id, &clinic_id],
    )
    .await?;

    let starts_iso = iso_utc(starts_at);
    let ends_iso = iso_utc(ends_at);
    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: database_actor_id(&auth.session.user_id),
            action: "appointment.rescheduled",
            entity_type: "Appointment",
            entity_id: Some(&appointment_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "clinicId": clinic_id,
                "patientId": patient_id,
                "providerId": provider_id,
                "chairId": chair_id,
                "previousStartsAt": iso_utc(expected_start),
                "previousEndsAt": iso_utc(expected_end),
                "startsAt": starts_iso,
                "endsAt": ends_iso,
            })),
        },
    )
    .await?;
    tx.commit().await?;

    Ok(Json(RescheduleAppointmentResponse {
        ok: true,
        id: appointment_id,
        clinic_id,
        patient_id,
        provider_id,
        chair_id,
        starts_at: starts_iso,
        ends_at: ends_iso,
    }))
}

fn resolve_appointment_window(
    starts_at_iso: Option<&str>,
    ends_at_iso: Option<&str>,
    date_vn: Option<&str>,
    start_time_vn: Option<&str>,
    duration_minutes: Option<i64>,
) -> ApiResult<(OffsetDateTime, OffsetDateTime)> {
    let starts_iso_clean = starts_at_iso.map(str::trim).filter(|s| !s.is_empty());
    let ends_iso_clean = ends_at_iso.map(str::trim).filter(|s| !s.is_empty());

    if let Some(raw_start) = starts_iso_clean {
        let starts_at = OffsetDateTime::parse(raw_start, &Rfc3339)
            .map_err(|_| ApiError::BadRequest("Invalid appointment start time."))?;
        let ends_at = if let Some(raw_end) = ends_iso_clean {
            let parsed_end = OffsetDateTime::parse(raw_end, &Rfc3339)
                .map_err(|_| ApiError::BadRequest("Invalid appointment end time."))?;
            let secs = (parsed_end - starts_at).whole_seconds();
            if !(MIN_DURATION_MINUTES * 60..=MAX_DURATION_MINUTES * 60).contains(&secs) {
                return Err(ApiError::BadRequest(
                    "Appointment duration must be between 15 and 240 minutes.",
                ));
            }
            parsed_end
        } else {
            let minutes = validate_duration(duration_minutes)?;
            starts_at + Duration::minutes(minutes)
        };
        return Ok((starts_at, ends_at));
    }

    let date_str = date_vn
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or(ApiError::BadRequest("Appointment date is required."))?;
    let time_str = start_time_vn
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or(ApiError::BadRequest("Appointment start time is required."))?;

    let minutes = validate_duration(duration_minutes)?;
    let starts_at = parse_datetime_in_vietnam(date_str, time_str)?;
    let ends_at = starts_at + Duration::minutes(minutes);
    Ok((starts_at, ends_at))
}

fn validate_duration(duration: Option<i64>) -> ApiResult<i64> {
    let minutes = duration.unwrap_or(DEFAULT_DURATION_MINUTES);
    if !(MIN_DURATION_MINUTES..=MAX_DURATION_MINUTES).contains(&minutes) {
        return Err(ApiError::BadRequest(
            "Appointment duration must be between 15 and 240 minutes.",
        ));
    }
    Ok(minutes)
}

fn parse_datetime_in_vietnam(date_raw: &str, time_raw: &str) -> ApiResult<OffsetDateTime> {
    let date =
        parse_date(date_raw).ok_or(ApiError::BadRequest("Invalid appointment date format."))?;
    let clock = parse_clock_time(time_raw).ok_or(ApiError::BadRequest(
        "Invalid appointment start time format.",
    ))?;
    Ok(PrimitiveDateTime::new(date, clock).assume_offset(VIETNAM))
}

pub(super) fn is_before_today_in_vietnam(
    starts_at_utc: OffsetDateTime,
    now_utc: OffsetDateTime,
) -> bool {
    starts_at_utc.to_offset(VIETNAM).date() < now_utc.to_offset(VIETNAM).date()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn resolves_vietnam_date_time_and_iso_appointment_windows() {
        let (start, end) =
            resolve_appointment_window(None, None, Some("2026-06-15"), Some("09:30"), Some(45))
                .unwrap();
        assert_eq!(start, datetime!(2026-06-15 02:30:00 UTC));
        assert_eq!(end, datetime!(2026-06-15 03:15:00 UTC));

        let (iso_start, iso_end) = resolve_appointment_window(
            Some("2026-06-15T09:30:00+07:00"),
            Some("2026-06-15T10:00:00+07:00"),
            None,
            None,
            None,
        )
        .unwrap();
        assert_eq!(iso_start, datetime!(2026-06-15 02:30:00 UTC));
        assert_eq!(iso_end, datetime!(2026-06-15 03:00:00 UTC));

        // Duration bounds: 15..=240 minutes
        assert!(matches!(
            resolve_appointment_window(None, None, Some("2026-06-15"), Some("09:30"), Some(10)),
            Err(ApiError::BadRequest(_))
        ));
        assert!(matches!(
            resolve_appointment_window(None, None, Some("2026-06-15"), Some("09:30"), Some(300)),
            Err(ApiError::BadRequest(_))
        ));
        assert!(matches!(
            resolve_appointment_window(None, None, Some("2026-02-30"), Some("09:30"), Some(30)),
            Err(ApiError::BadRequest(_))
        ));
        assert!(matches!(
            resolve_appointment_window(None, None, Some("2026-06-15"), Some("24:00"), Some(30)),
            Err(ApiError::BadRequest(_))
        ));
    }

    #[test]
    fn checks_vietnam_midnight_boundary_for_past_appointment_lock() {
        // 2026-06-15 17:30 UTC is 2026-06-16 00:30 in Vietnam (+07:00).
        let now_utc = datetime!(2026-06-15 17:30:00 UTC);

        // 2026-06-15 16:30 UTC is 2026-06-15 23:30 VN -> yesterday in VN -> locked.
        let yesterday_vn = datetime!(2026-06-15 16:30:00 UTC);
        assert!(is_before_today_in_vietnam(yesterday_vn, now_utc));

        // 2026-06-15 17:00 UTC is 2026-06-16 00:00 VN -> today in VN -> allowed.
        let today_vn = datetime!(2026-06-15 17:00:00 UTC);
        assert!(!is_before_today_in_vietnam(today_vn, now_utc));
    }
}
