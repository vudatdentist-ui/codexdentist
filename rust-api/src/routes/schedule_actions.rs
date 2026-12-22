use crate::AppState;
use crate::db::{
    AuditLogEntry, generate_id, lock_resources_ordered, to_utc_primitive, write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::permissions::{ActionKey, ViewKey};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::format_description::well_known::Rfc3339;
use time::macros::offset;
use time::{Date, Duration, Month, OffsetDateTime, PrimitiveDateTime, Time, UtcOffset};
use tokio_postgres::IsolationLevel;

const ALLOWED_STATUS_UPDATES: &[&str] = &[
    "REQUESTED",
    "CONFIRMED",
    "ARRIVED",
    "IN_CHAIR",
    "COMPLETED",
    "NO_SHOW",
];

const DEFAULT_DURATION_MINUTES: i64 = 30;
const MIN_DURATION_MINUTES: i64 = 15;
const MAX_DURATION_MINUTES: i64 = 240;

const MAX_ID_LEN: usize = 128;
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
    pub provider_id: Option<String>,
    pub chair_id: Option<String>,
    pub date: Option<String>,
    pub start_time: Option<String>,
    pub duration: Option<i64>,
    pub starts_at: Option<String>,
    pub ends_at: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateAppointmentStatusRequest {
    pub appointment_id: String,
    pub status: String,
    #[serde(alias = "requestedChairId")]
    pub chair_id: Option<String>,
    #[serde(default)]
    pub release_chair: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelAppointmentRequest {
    pub appointment_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateChairOperationalStatusRequest {
    pub chair_id: String,
    #[serde(alias = "status")]
    pub operational_status: String,
    pub appointment_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProviderOperationalStatusRequest {
    pub provider_id: String,
    #[serde(alias = "status")]
    pub operational_status: String,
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

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateAppointmentStatusResponse {
    pub ok: bool,
    pub id: String,
    pub clinic_id: String,
    pub patient_id: String,
    pub status: &'static str,
    pub chair_id: Option<String>,
    pub starts_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelAppointmentResponse {
    pub ok: bool,
    pub id: String,
    pub clinic_id: String,
    pub patient_id: String,
    pub status: &'static str,
    pub starts_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationalStatusResponse {
    pub ok: bool,
    pub id: String,
    pub operational_status: &'static str,
}

pub async fn create_appointment(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateAppointmentRequest>,
) -> ApiResult<(StatusCode, Json<CreateAppointmentResponse>)> {
    auth.require_view(ViewKey::Schedule)?;
    auth.require_action(ActionKey::AppointmentCreate)?;

    let clinic_id = require_non_empty(&payload.clinic_id, MAX_ID_LEN, "Clinic ID is required.")?;
    let patient_id = require_non_empty(&payload.patient_id, MAX_ID_LEN, "Patient ID is required.")?;
    let provider_id =
        require_non_empty(&payload.provider_id, MAX_ID_LEN, "Provider ID is required.")?;
    let chair_id = normalize_optional(payload.chair_id.as_deref(), MAX_ID_LEN)?;
    let reason = require_non_empty(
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
            &[&provider_id, org_id, &clinic_id],
        )
        .await?;
    if provider_valid.is_none() {
        return Err(ApiError::NotFound);
    }

    if let Some(ref cid) = chair_id {
        let chair_valid = tx
            .query_opt(
                r#"SELECT 1
                   FROM "Chair" chr
                   JOIN "Clinic" c ON c."id" = chr."clinicId"
                   WHERE chr."id" = $1
                     AND chr."clinicId" = $2
                     AND c."organizationId" = $3
                     AND chr."active" = true"#,
                &[cid, &clinic_id, org_id],
            )
            .await?;
        if chair_valid.is_none() {
            return Err(ApiError::NotFound);
        }
    }

    let conflict = if let Some(ref cid) = chair_id {
        tx.query_opt(
            r#"SELECT a."id"
               FROM "Appointment" a
               JOIN "Clinic" c ON c."id" = a."clinicId"
               WHERE c."organizationId" = $1
                 AND a."status" NOT IN (
                     'CANCELLED'::"AppointmentStatus",
                     'NO_SHOW'::"AppointmentStatus"
                 )
                 AND a."startsAt" < $2
                 AND a."endsAt" > $3
                 AND (a."providerId" = $4 OR a."chairId" = $5)
               LIMIT 1"#,
            &[org_id, &ends_at_p, &starts_at_p, &provider_id, cid],
        )
        .await?
    } else {
        tx.query_opt(
            r#"SELECT a."id"
               FROM "Appointment" a
               JOIN "Clinic" c ON c."id" = a."clinicId"
               WHERE c."organizationId" = $1
                 AND a."status" NOT IN (
                     'CANCELLED'::"AppointmentStatus",
                     'NO_SHOW'::"AppointmentStatus"
                 )
                 AND a."startsAt" < $2
                 AND a."endsAt" > $3
                 AND a."providerId" = $4
               LIMIT 1"#,
            &[org_id, &ends_at_p, &starts_at_p, &provider_id],
        )
        .await?
    };

    if conflict.is_some() {
        return Err(ApiError::Conflict(
            "This provider or chair already has an overlapping appointment.",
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

    let starts_iso = format_iso_utc(starts_at);
    let ends_iso = format_iso_utc(ends_at);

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

/// Move an existing appointment to a new time and optionally assign a different
/// provider or chair. The appointment remains the same record so reminder
/// deduplication, audit history and patient links stay intact.
pub async fn reschedule_appointment(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<RescheduleAppointmentRequest>,
) -> ApiResult<Json<RescheduleAppointmentResponse>> {
    auth.require_view(ViewKey::Schedule)?;
    auth.require_action(ActionKey::AppointmentUpdate)?;

    let appointment_id = require_non_empty(
        &payload.appointment_id,
        MAX_ID_LEN,
        "Appointment ID is required.",
    )?;
    let requested_provider = normalize_optional(payload.provider_id.as_deref(), MAX_ID_LEN)?;
    let requested_chair = if payload.chair_id.is_some() {
        normalize_optional(payload.chair_id.as_deref(), MAX_ID_LEN)?
    } else {
        None
    };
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

    let appointment = tx
        .query_opt(
            r#"SELECT a."clinicId", a."patientId", a."providerId", a."chairId",
                      a."status"::text, a."startsAt", a."endsAt"
               FROM "Appointment" a
               JOIN "Clinic" c ON c."id" = a."clinicId"
               WHERE a."id" = $1
                 AND c."organizationId" = $2
                 AND a."clinicId" = ANY($3)
               FOR UPDATE"#,
            &[&appointment_id, org_id, &auth.accessible_clinic_ids],
        )
        .await?
        .ok_or(ApiError::NotFound)?;
    let clinic_id: String = appointment.get(0);
    let patient_id: String = appointment.get(1);
    let current_provider_id: String = appointment.get(2);
    let current_chair_id: Option<String> = appointment.get(3);
    let status: String = appointment.get(4);
    if matches!(status.as_str(), "COMPLETED" | "CANCELLED" | "NO_SHOW") {
        return Err(ApiError::Conflict(
            "Completed, cancelled or no-show appointments cannot be rescheduled.",
        ));
    }
    let provider_id = requested_provider.unwrap_or(current_provider_id);
    let chair_id = if payload.chair_id.is_some() {
        requested_chair
    } else {
        current_chair_id
    };

    let provider_lock = format!("{org_id}:{provider_id}");
    let patient_lock = format!("{org_id}:{patient_id}");
    let chair_lock = chair_id.as_deref().map(|id| format!("{org_id}:{id}"));
    let mut lock_keys = vec![
        ("appointment_patient", patient_lock.as_str()),
        ("appointment_provider", provider_lock.as_str()),
    ];
    if let Some(ref key) = chair_lock {
        lock_keys.push(("appointment_chair", key.as_str()));
    }
    lock_resources_ordered(&tx, &lock_keys).await?;

    let clinic_valid = tx
        .query_opt(
            r#"SELECT 1 FROM "Clinic"
               WHERE "id" = $1 AND "organizationId" = $2 AND "active" = true"#,
            &[&clinic_id, org_id],
        )
        .await?;
    if clinic_valid.is_none() {
        return Err(ApiError::BadRequest(
            "The appointment clinic is inactive or unavailable.",
        ));
    }

    let provider_valid = tx
        .query_opt(
            r#"SELECT 1
               FROM "User" u
               WHERE u."id" = $1
                 AND u."organizationId" = $2
                 AND u."active" = true
                 AND EXISTS (
                     SELECT 1 FROM "UserClinic" uc
                     WHERE uc."userId" = u."id" AND uc."clinicId" = $3
                 )
                 AND (
                     u."role" IN ('DENTIST'::"UserRole", 'HYGIENIST'::"UserRole", 'CLINIC_MANAGER'::"UserRole")
                     OR EXISTS (
                         SELECT 1 FROM "UserRoleAssignment" ura
                         WHERE ura."userId" = u."id" AND ura."organizationId" = $2
                           AND ura."active" = true
                           AND ura."role" IN ('DENTIST'::"UserRole", 'HYGIENIST'::"UserRole", 'CLINIC_MANAGER'::"UserRole")
                           AND (ura."clinicId" IS NULL OR ura."clinicId" = $3)
                     )
                 )"#,
            &[&provider_id, org_id, &clinic_id],
        )
        .await?;
    if provider_valid.is_none() {
        return Err(ApiError::NotFound);
    }

    if let Some(ref chair) = chair_id {
        let chair_valid = tx
            .query_opt(
                r#"SELECT 1
                   FROM "Chair" chr JOIN "Clinic" c ON c."id" = chr."clinicId"
                   WHERE chr."id" = $1 AND chr."clinicId" = $2
                     AND c."organizationId" = $3 AND chr."active" = true"#,
                &[chair, &clinic_id, org_id],
            )
            .await?;
        if chair_valid.is_none() {
            return Err(ApiError::NotFound);
        }
    }

    let conflict = if let Some(ref chair) = chair_id {
        tx.query_opt(
            r#"SELECT a."id" FROM "Appointment" a JOIN "Clinic" c ON c."id" = a."clinicId"
               WHERE c."organizationId" = $1 AND a."id" <> $2
                 AND a."status" NOT IN ('CANCELLED'::"AppointmentStatus", 'NO_SHOW'::"AppointmentStatus")
                 AND a."startsAt" < $3 AND a."endsAt" > $4
                 AND (a."providerId" = $5 OR a."chairId" = $6) LIMIT 1"#,
            &[org_id, &appointment_id, &ends_at_p, &starts_at_p, &provider_id, chair],
        )
        .await?
    } else {
        tx.query_opt(
            r#"SELECT a."id" FROM "Appointment" a JOIN "Clinic" c ON c."id" = a."clinicId"
               WHERE c."organizationId" = $1 AND a."id" <> $2
                 AND a."status" NOT IN ('CANCELLED'::"AppointmentStatus", 'NO_SHOW'::"AppointmentStatus")
                 AND a."startsAt" < $3 AND a."endsAt" > $4
                 AND a."providerId" = $5 LIMIT 1"#,
            &[&org_id, &appointment_id, &ends_at_p, &starts_at_p, &provider_id],
        )
        .await?
    };
    if conflict.is_some() {
        return Err(ApiError::Conflict(
            "This provider or chair already has an overlapping appointment.",
        ));
    }

    let now = to_utc_primitive(OffsetDateTime::now_utc());
    tx.execute(
        r#"UPDATE "Appointment"
           SET "providerId" = $1, "chairId" = $2, "startsAt" = $3,
               "endsAt" = $4, "updatedAt" = $5
           WHERE "id" = $6"#,
        &[&provider_id, &chair_id, &starts_at_p, &ends_at_p, &now, &appointment_id],
    )
    .await?;

    let starts_iso = format_iso_utc(starts_at);
    let ends_iso = format_iso_utc(ends_at);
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

pub async fn update_appointment_status(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateAppointmentStatusRequest>,
) -> ApiResult<Json<UpdateAppointmentStatusResponse>> {
    auth.require_view(ViewKey::Schedule)?;
    auth.require_action(ActionKey::AppointmentUpdate)?;

    let appointment_id = require_non_empty(
        &payload.appointment_id,
        MAX_ID_LEN,
        "Appointment ID is required.",
    )?;
    let next_status = parse_allowed_appointment_status(&payload.status)?;
    let requested_chair_id = normalize_optional(payload.chair_id.as_deref(), MAX_ID_LEN)?;
    let release_chair = payload.release_chair;

    if next_status == "IN_CHAIR" && requested_chair_id.is_none() {
        return Err(ApiError::BadRequest(
            "A chair must be selected when moving an appointment to IN_CHAIR.",
        ));
    }

    let org_id = &auth.session.organization_id;
    let accessible_clinics = &auth.accessible_clinic_ids;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now);

    let mut db = state.pool.get().await?;
    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::ReadCommitted)
        .start()
        .await?;

    // Read resource IDs without taking row locks first so advisory locks are always acquired
    // before any row locks, eliminating lock-order deadlocks.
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
    let requested_chair_lock = requested_chair_id
        .as_deref()
        .map(|cid| format!("{org_id}:{cid}"));

    let mut lock_keys = vec![
        ("appointment_provider", provider_lock.as_str()),
        ("appointment_patient", patient_lock.as_str()),
    ];
    if let Some(ref key) = existing_chair_lock {
        lock_keys.push(("appointment_chair", key.as_str()));
    }
    if let Some(ref key) = requested_chair_lock {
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
               FOR UPDATE OF a"#,
            &[&appointment_id, org_id, accessible_clinics],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let clinic_id: String = row.get(0);
    let patient_id: String = row.get(1);
    let provider_id: String = row.get(2);
    let existing_chair_id: Option<String> = row.get(3);
    let starts_at_p: PrimitiveDateTime = row.get(4);
    let ends_at_p: PrimitiveDateTime = row.get(5);
    let previous_status: String = row.get(6);
    let starts_at = starts_at_p.assume_utc();

    if is_before_today_in_vietnam(starts_at, now) {
        return Err(ApiError::Conflict("Past appointments cannot be modified."));
    }

    let assigned_chair_id = if next_status == "IN_CHAIR" {
        let target_chair_id = requested_chair_id.ok_or(ApiError::BadRequest(
            "A chair must be selected when moving an appointment to IN_CHAIR.",
        ))?;

        let chair_valid = tx
            .query_opt(
                r#"SELECT 1
                   FROM "Chair" chr
                   JOIN "Clinic" c ON c."id" = chr."clinicId"
                   WHERE chr."id" = $1
                     AND chr."clinicId" = $2
                     AND c."organizationId" = $3
                     AND chr."active" = true"#,
                &[&target_chair_id, &clinic_id, org_id],
            )
            .await?;
        if chair_valid.is_none() {
            return Err(ApiError::NotFound);
        }

        let chair_conflict = tx
            .query_opt(
                r#"SELECT other."id"
                   FROM "Appointment" other
                   JOIN "Clinic" c ON c."id" = other."clinicId"
                   WHERE c."organizationId" = $1
                     AND other."id" <> $2
                     AND other."chairId" = $3
                     AND (
                         other."status" = 'IN_CHAIR'::"AppointmentStatus"
                         OR (
                             other."status" NOT IN (
                                 'CANCELLED'::"AppointmentStatus",
                                 'NO_SHOW'::"AppointmentStatus"
                             )
                             AND other."startsAt" < $4
                             AND other."endsAt" > $5
                         )
                     )
                   LIMIT 1"#,
                &[
                    org_id,
                    &appointment_id,
                    &target_chair_id,
                    &ends_at_p,
                    &starts_at_p,
                ],
            )
            .await?;
        if chair_conflict.is_some() {
            return Err(ApiError::Conflict(
                "Selected chair is already occupied or booked for this time slot.",
            ));
        }

        Some(target_chair_id)
    } else {
        None
    };

    let next_chair_id: Option<String> = if release_chair {
        None
    } else if let Some(ref cid) = assigned_chair_id {
        Some(cid.clone())
    } else {
        existing_chair_id
    };

    let updated = tx
        .execute(
            r#"UPDATE "Appointment"
               SET "status" = $1::text::"AppointmentStatus",
                   "chairId" = $2,
                   "updatedAt" = $3
               WHERE "id" = $4
                 AND "clinicId" = $5"#,
            &[
                &next_status,
                &next_chair_id,
                &now_p,
                &appointment_id,
                &clinic_id,
            ],
        )
        .await?;
    if updated != 1 {
        return Err(ApiError::NotFound);
    }

    if next_status == "IN_CHAIR"
        && let Some(ref cid) = assigned_chair_id
    {
        tx.execute(
            r#"UPDATE "Chair"
               SET "operationalStatus" = 'BUSY',
                   "operationalStatusUpdatedAt" = $1
               WHERE "id" = $2
                 AND "clinicId" = $3"#,
            &[&now_p, cid, &clinic_id],
        )
        .await?;

        tx.execute(
            r#"UPDATE "User"
               SET "operationalStatus" = 'BUSY',
                   "operationalStatusUpdatedAt" = $1,
                   "updatedAt" = $1
               WHERE "id" = $2
                 AND "organizationId" = $3"#,
            &[&now_p, &provider_id, org_id],
        )
        .await?;
    }

    let audit_chair_id = if release_chair {
        None
    } else {
        assigned_chair_id.as_deref()
    };

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: database_actor_id(&auth.session.user_id),
            action: "appointment.status_updated",
            entity_type: "Appointment",
            entity_id: Some(&appointment_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "previousStatus": previous_status,
                "status": next_status,
                "chairId": audit_chair_id,
                "releaseChair": release_chair,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(UpdateAppointmentStatusResponse {
        ok: true,
        id: appointment_id,
        clinic_id,
        patient_id,
        status: next_status,
        chair_id: next_chair_id,
        starts_at: format_iso_utc(starts_at),
    }))
}

pub async fn cancel_appointment(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CancelAppointmentRequest>,
) -> ApiResult<Json<CancelAppointmentResponse>> {
    auth.require_view(ViewKey::Schedule)?;
    auth.require_action(ActionKey::AppointmentCancel)?;

    let appointment_id = require_non_empty(
        &payload.appointment_id,
        MAX_ID_LEN,
        "Appointment ID is required.",
    )?;

    let org_id = &auth.session.organization_id;
    let accessible_clinics = &auth.accessible_clinic_ids;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now);

    let mut db = state.pool.get().await?;
    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::ReadCommitted)
        .start()
        .await?;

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
    let chair_lock = preview_chair_id
        .as_deref()
        .map(|cid| format!("{org_id}:{cid}"));
    let mut lock_keys = vec![
        ("appointment_provider", provider_lock.as_str()),
        ("appointment_patient", patient_lock.as_str()),
    ];
    if let Some(ref key) = chair_lock {
        lock_keys.push(("appointment_chair", key.as_str()));
    }
    lock_resources_ordered(&tx, &lock_keys).await?;

    let row = tx
        .query_opt(
            r#"SELECT a."clinicId", a."patientId", a."startsAt", a."status"::text
               FROM "Appointment" a
               JOIN "Clinic" c ON c."id" = a."clinicId"
               JOIN "Patient" p ON p."id" = a."patientId"
               WHERE a."id" = $1
                 AND c."organizationId" = $2
                 AND p."organizationId" = $2
                 AND a."clinicId" = ANY($3)
               FOR UPDATE OF a"#,
            &[&appointment_id, org_id, accessible_clinics],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let clinic_id: String = row.get(0);
    let patient_id: String = row.get(1);
    let starts_at = row.get::<_, PrimitiveDateTime>(2).assume_utc();
    let previous_status: String = row.get(3);

    if is_before_today_in_vietnam(starts_at, now) {
        return Err(ApiError::Conflict("Past appointments cannot be cancelled."));
    }

    let updated = tx
        .execute(
            r#"UPDATE "Appointment"
               SET "status" = 'CANCELLED'::"AppointmentStatus",
                   "updatedAt" = $1
               WHERE "id" = $2
                 AND "clinicId" = $3"#,
            &[&now_p, &appointment_id, &clinic_id],
        )
        .await?;
    if updated != 1 {
        return Err(ApiError::NotFound);
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: database_actor_id(&auth.session.user_id),
            action: "appointment.cancelled",
            entity_type: "Appointment",
            entity_id: Some(&appointment_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "previousStatus": previous_status,
                "clinicId": clinic_id,
                "patientId": patient_id,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(CancelAppointmentResponse {
        ok: true,
        id: appointment_id,
        clinic_id,
        patient_id,
        status: "CANCELLED",
        starts_at: format_iso_utc(starts_at),
    }))
}

pub async fn update_chair_operational_status(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateChairOperationalStatusRequest>,
) -> ApiResult<Json<OperationalStatusResponse>> {
    auth.require_view(ViewKey::Schedule)?;
    auth.require_action(ActionKey::AppointmentUpdate)?;

    let chair_id = require_non_empty(&payload.chair_id, MAX_ID_LEN, "Chair ID is required.")?;
    let operational_status = parse_operational_status(&payload.operational_status)?;
    let appointment_id = normalize_optional(payload.appointment_id.as_deref(), MAX_ID_LEN)?;

    let org_id = &auth.session.organization_id;
    let accessible_clinics = &auth.accessible_clinic_ids;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::ReadCommitted)
        .start()
        .await?;

    let chair_lock = format!("{org_id}:{chair_id}");
    lock_resources_ordered(&tx, &[("appointment_chair", chair_lock.as_str())]).await?;

    let row = tx
        .query_opt(
            r#"SELECT chr."clinicId"
               FROM "Chair" chr
               JOIN "Clinic" c ON c."id" = chr."clinicId"
               WHERE chr."id" = $1
                 AND c."organizationId" = $2
                 AND chr."clinicId" = ANY($3)
               FOR UPDATE OF chr"#,
            &[&chair_id, org_id, accessible_clinics],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let clinic_id: String = row.get(0);

    tx.execute(
        r#"UPDATE "Chair"
           SET "operationalStatus" = $1,
               "operationalStatusUpdatedAt" = $2
           WHERE "id" = $3
             AND "clinicId" = $4"#,
        &[&operational_status, &now_p, &chair_id, &clinic_id],
    )
    .await?;

    if operational_status == "READY"
        && let Some(ref appt_id) = appointment_id
    {
        tx.execute(
            r#"UPDATE "Appointment"
               SET "chairId" = NULL,
                   "updatedAt" = $1
               WHERE "id" = $2
                 AND "chairId" = $3
                 AND "clinicId" = $4"#,
            &[&now_p, appt_id, &chair_id, &clinic_id],
        )
        .await?;
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: database_actor_id(&auth.session.user_id),
            action: "chair.operational_status_updated",
            entity_type: "Chair",
            entity_id: Some(&chair_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "status": operational_status,
                "clinicId": clinic_id,
                "appointmentId": appointment_id,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(OperationalStatusResponse {
        ok: true,
        id: chair_id,
        operational_status,
    }))
}

pub async fn update_provider_operational_status(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateProviderOperationalStatusRequest>,
) -> ApiResult<Json<OperationalStatusResponse>> {
    auth.require_view(ViewKey::Schedule)?;
    auth.require_action(ActionKey::AppointmentUpdate)?;

    let provider_id =
        require_non_empty(&payload.provider_id, MAX_ID_LEN, "Provider ID is required.")?;
    let operational_status = parse_operational_status(&payload.operational_status)?;

    let org_id = &auth.session.organization_id;
    let accessible_clinics = &auth.accessible_clinic_ids;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::ReadCommitted)
        .start()
        .await?;

    let provider_lock = format!("{org_id}:{provider_id}");
    lock_resources_ordered(&tx, &[("appointment_provider", provider_lock.as_str())]).await?;

    let provider = tx
        .query_opt(
            r#"SELECT u."id"
               FROM "User" u
               WHERE u."id" = $1
                 AND u."organizationId" = $2
                 AND u."active" = true
                 AND EXISTS (
                     SELECT 1
                     FROM "UserClinic" uc
                     WHERE uc."userId" = u."id"
                       AND uc."clinicId" = ANY($3)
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
                           AND (ura."clinicId" IS NULL OR ura."clinicId" = ANY($3))
                     )
                 )
               FOR UPDATE OF u"#,
            &[&provider_id, org_id, accessible_clinics],
        )
        .await?;

    if provider.is_none() {
        return Err(ApiError::NotFound);
    }

    tx.execute(
        r#"UPDATE "User"
           SET "operationalStatus" = $1,
               "operationalStatusUpdatedAt" = $2,
               "updatedAt" = $2
           WHERE "id" = $3
             AND "organizationId" = $4"#,
        &[&operational_status, &now_p, &provider_id, org_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: database_actor_id(&auth.session.user_id),
            action: "user.operational_status_updated",
            entity_type: "User",
            entity_id: Some(&provider_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "status": operational_status,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(OperationalStatusResponse {
        ok: true,
        id: provider_id,
        operational_status,
    }))
}

fn require_clinic_access(auth: &AuthContext, clinic_id: &str) -> ApiResult<()> {
    if auth.accessible_clinic_ids.iter().any(|id| id == clinic_id) {
        Ok(())
    } else {
        Err(ApiError::Forbidden)
    }
}

fn require_non_empty(raw: &str, max_chars: usize, empty_msg: &'static str) -> ApiResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ApiError::BadRequest(empty_msg));
    }
    if trimmed.chars().count() > max_chars {
        return Err(ApiError::BadRequest("Input field exceeds maximum length."));
    }
    Ok(trimmed.to_owned())
}

fn normalize_optional(raw: Option<&str>, max_chars: usize) -> ApiResult<Option<String>> {
    let Some(value) = raw else {
        return Ok(None);
    };
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > max_chars {
        return Err(ApiError::BadRequest("Input field exceeds maximum length."));
    }
    Ok(Some(trimmed.to_owned()))
}

fn parse_allowed_appointment_status(raw: &str) -> ApiResult<&'static str> {
    let upper = raw.trim().to_ascii_uppercase();
    ALLOWED_STATUS_UPDATES
        .iter()
        .copied()
        .find(|&candidate| candidate == upper)
        .ok_or(ApiError::BadRequest("Invalid appointment status."))
}

fn parse_operational_status(raw: &str) -> ApiResult<&'static str> {
    match raw.trim().to_ascii_uppercase().as_str() {
        "READY" => Ok("READY"),
        "BUSY" => Ok("BUSY"),
        _ => Err(ApiError::BadRequest("Invalid operational status.")),
    }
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
    let date = parse_calendar_date(date_raw)
        .ok_or(ApiError::BadRequest("Invalid appointment date format."))?;
    let clock = parse_clock_time(time_raw).ok_or(ApiError::BadRequest(
        "Invalid appointment start time format.",
    ))?;
    Ok(PrimitiveDateTime::new(date, clock).assume_offset(offset!(+7)))
}

fn parse_calendar_date(raw: &str) -> Option<Date> {
    if raw.len() != 10 {
        return None;
    }
    let bytes = raw.as_bytes();
    if bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') {
        return None;
    }
    let year: i32 = raw.get(0..4)?.parse().ok()?;
    let month_num: u8 = raw.get(5..7)?.parse().ok()?;
    let day: u8 = raw.get(8..10)?.parse().ok()?;
    let month = Month::try_from(month_num).ok()?;
    Date::from_calendar_date(year, month, day).ok()
}

fn parse_clock_time(raw: &str) -> Option<Time> {
    if raw.len() != 5 {
        return None;
    }
    let bytes = raw.as_bytes();
    if bytes.get(2) != Some(&b':') {
        return None;
    }
    let hour: u8 = raw.get(0..2)?.parse().ok()?;
    let minute: u8 = raw.get(3..5)?.parse().ok()?;
    Time::from_hms(hour, minute, 0).ok()
}

fn is_before_today_in_vietnam(starts_at_utc: OffsetDateTime, now_utc: OffsetDateTime) -> bool {
    starts_at_utc.to_offset(offset!(+7)).date() < now_utc.to_offset(offset!(+7)).date()
}

fn format_iso_utc(dt: OffsetDateTime) -> String {
    let utc = dt.to_offset(UtcOffset::UTC);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        utc.year(),
        u8::from(utc.month()),
        utc.day(),
        utc.hour(),
        utc.minute(),
        utc.second(),
        utc.millisecond()
    )
}

fn database_actor_id(user_id: &str) -> Option<&str> {
    if user_id.starts_with("demo-") {
        None
    } else {
        Some(user_id)
    }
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

    #[test]
    fn validates_appointment_and_operational_statuses() {
        for valid in ALLOWED_STATUS_UPDATES {
            assert_eq!(parse_allowed_appointment_status(valid).unwrap(), *valid);
        }
        // CANCELLED must go through cancel_appointment (AppointmentCancel permission)
        assert!(matches!(
            parse_allowed_appointment_status("CANCELLED"),
            Err(ApiError::BadRequest(_))
        ));
        assert!(matches!(
            parse_allowed_appointment_status("UNKNOWN"),
            Err(ApiError::BadRequest(_))
        ));

        assert_eq!(parse_operational_status("ready").unwrap(), "READY");
        assert_eq!(parse_operational_status("BUSY").unwrap(), "BUSY");
        assert!(matches!(
            parse_operational_status("OFFLINE"),
            Err(ApiError::BadRequest(_))
        ));
    }

    #[test]
    fn supports_serde_aliases_and_camel_case_serialization() {
        let status_req: UpdateAppointmentStatusRequest = serde_json::from_value(json!({
            "appointmentId": "appt_1",
            "status": "IN_CHAIR",
            "requestedChairId": "chair_1",
            "releaseChair": false
        }))
        .unwrap();
        assert_eq!(status_req.chair_id.as_deref(), Some("chair_1"));

        let chair_req: UpdateChairOperationalStatusRequest = serde_json::from_value(json!({
            "chairId": "chair_1",
            "status": "READY",
            "appointmentId": "appt_1"
        }))
        .unwrap();
        assert_eq!(chair_req.operational_status, "READY");

        let resp = CreateAppointmentResponse {
            ok: true,
            id: "appt_1".to_owned(),
            clinic_id: "hcm-q1".to_owned(),
            patient_id: "pat_1".to_owned(),
            provider_id: "doc_1".to_owned(),
            chair_id: Some("chair_1".to_owned()),
            status: "CONFIRMED",
            starts_at: "2026-06-15T02:30:00.000Z".to_owned(),
            ends_at: "2026-06-15T03:00:00.000Z".to_owned(),
        };
        let val = serde_json::to_value(&resp).unwrap();
        assert_eq!(val["ok"], true);
        assert_eq!(val["clinicId"], "hcm-q1");
        assert_eq!(val["patientId"], "pat_1");
        assert_eq!(val["providerId"], "doc_1");
        assert_eq!(val["chairId"], "chair_1");
        assert_eq!(val["startsAt"], "2026-06-15T02:30:00.000Z");
        assert_eq!(val["endsAt"], "2026-06-15T03:00:00.000Z");
    }
}
