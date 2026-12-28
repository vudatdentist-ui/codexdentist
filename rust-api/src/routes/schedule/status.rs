use super::booking::{Slot, is_before_today_in_vietnam};
use crate::AppState;
use crate::dates::iso_utc;
use crate::db::{
    AuditLogEntry, database_actor_id, lock_resources_ordered, to_utc_primitive, write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{MAX_ID_LEN, optional_text, required_text};
use crate::permissions::{ActionKey, ViewKey};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::{OffsetDateTime, PrimitiveDateTime};
use tokio_postgres::IsolationLevel;

const ALLOWED_STATUS_UPDATES: &[&str] = &[
    "REQUESTED",
    "CONFIRMED",
    "ARRIVED",
    "IN_CHAIR",
    "COMPLETED",
    "NO_SHOW",
];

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

pub async fn update_appointment_status(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateAppointmentStatusRequest>,
) -> ApiResult<Json<UpdateAppointmentStatusResponse>> {
    auth.require_view(ViewKey::Schedule)?;
    auth.require_action(ActionKey::AppointmentUpdate)?;

    let appointment_id = required_text(
        &payload.appointment_id,
        MAX_ID_LEN,
        "Appointment ID is required.",
    )?;
    let next_status = parse_allowed_appointment_status(&payload.status)?;
    let requested_chair_id = optional_text(
        payload.chair_id.as_deref(),
        MAX_ID_LEN,
        "Input field exceeds maximum length.",
    )?;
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
        existing_chair_id.clone()
    };

    // While it was cancelled its time was free for others.
    if gave_up_its_time(&previous_status) && !gave_up_its_time(next_status) {
        let slot = Slot {
            starts_at: starts_at_p,
            ends_at: ends_at_p,
            provider_id: &provider_id,
            chair_id: next_chair_id.as_deref(),
            patient_id: &patient_id,
        };
        if slot.is_taken(&tx, org_id, Some(&appointment_id)).await? {
            return Err(ApiError::Conflict(
                "This patient, provider or chair already has an overlapping appointment.",
            ));
        }
    }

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

    if previous_status == "IN_CHAIR" {
        free_after_visit(
            &tx,
            org_id,
            &clinic_id,
            existing_chair_id.as_deref(),
            &provider_id,
            now_p,
        )
        .await?;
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
        starts_at: iso_utc(starts_at),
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

    let appointment_id = required_text(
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
            r#"SELECT a."clinicId", a."patientId", a."startsAt", a."status"::text,
                      a."providerId", a."chairId"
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
    if previous_status == "IN_CHAIR" {
        let provider_id: String = row.get(4);
        let chair_id: Option<String> = row.get(5);
        free_after_visit(
            &tx,
            org_id,
            &clinic_id,
            chair_id.as_deref(),
            &provider_id,
            now_p,
        )
        .await?;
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
        starts_at: iso_utc(starts_at),
    }))
}

fn gave_up_its_time(status: &str) -> bool {
    matches!(status, "CANCELLED" | "NO_SHOW")
}

/// The chair and the provider were marked busy when the visit began. They are ready again
/// unless they are busy with another visit or someone set another state by hand.
async fn free_after_visit(
    tx: &tokio_postgres::Transaction<'_>,
    org_id: &str,
    clinic_id: &str,
    chair_id: Option<&str>,
    provider_id: &str,
    now: PrimitiveDateTime,
) -> ApiResult<()> {
    if let Some(chair_id) = chair_id {
        tx.execute(
            r#"UPDATE "Chair"
               SET "operationalStatus" = 'READY',
                   "operationalStatusUpdatedAt" = $1
               WHERE "id" = $2
                 AND "clinicId" = $3
                 AND "operationalStatus" = 'BUSY'
                 AND NOT EXISTS (
                     SELECT 1 FROM "Appointment"
                     WHERE "chairId" = $2 AND "status" = 'IN_CHAIR'::"AppointmentStatus"
                 )"#,
            &[&now, &chair_id, &clinic_id],
        )
        .await?;
    }
    tx.execute(
        r#"UPDATE "User"
           SET "operationalStatus" = 'READY',
               "operationalStatusUpdatedAt" = $1,
               "updatedAt" = $1
           WHERE "id" = $2
             AND "organizationId" = $3
             AND "operationalStatus" = 'BUSY'
             AND NOT EXISTS (
                 SELECT 1 FROM "Appointment"
                 WHERE "providerId" = $2 AND "status" = 'IN_CHAIR'::"AppointmentStatus"
             )"#,
        &[&now, &provider_id, &org_id],
    )
    .await?;
    Ok(())
}

fn parse_allowed_appointment_status(raw: &str) -> ApiResult<&'static str> {
    let upper = raw.trim().to_ascii_uppercase();
    ALLOWED_STATUS_UPDATES
        .iter()
        .copied()
        .find(|&candidate| candidate == upper)
        .ok_or(ApiError::BadRequest("Invalid appointment status."))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::routes::schedule::availability::{
        UpdateChairOperationalStatusRequest, parse_operational_status,
    };
    use crate::routes::schedule::booking::CreateAppointmentResponse;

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
