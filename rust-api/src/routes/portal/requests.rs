use super::access::resolve_strict_portal_patient_id;
use crate::AppState;
use crate::db::{AuditLogEntry, database_actor_id, generate_id, to_utc_primitive, write_audit_log};
use crate::error::{ApiError, ApiResult};
use crate::input::{MAX_ID_LEN, required_text};
use crate::permissions::ViewKey;
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::{Duration, OffsetDateTime};
use tokio_postgres::IsolationLevel;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfirmPortalAppointmentRequest {
    pub appointment_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfirmPortalAppointmentResponse {
    pub ok: bool,
    pub appointment_id: String,
    pub status: &'static str,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcceptPortalTreatmentRequest {
    pub plan_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AcceptPortalTreatmentResponse {
    pub ok: bool,
    pub plan_id: String,
    pub status: &'static str,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenewPortalConsentRequest {
    pub patient_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenewPortalConsentResponse {
    pub ok: bool,
    pub consent_id: String,
    pub patient_id: String,
    pub status: &'static str,
}

pub async fn confirm_portal_appointment(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<ConfirmPortalAppointmentRequest>,
) -> ApiResult<Json<ConfirmPortalAppointmentResponse>> {
    auth.require_view(ViewKey::PatientApp)?;

    let appointment_id = required_text(
        &payload.appointment_id,
        MAX_ID_LEN,
        "Appointment ID is required.",
    )?;

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::Serializable)
        .start()
        .await?;

    let linked_patient_id = resolve_strict_portal_patient_id(&tx, &auth).await?;

    let updated = if let Some(ref strictly_linked_pid) = linked_patient_id {
        tx.execute(
            r#"UPDATE "Appointment" a
               SET "status" = 'CONFIRMED'::"AppointmentStatus",
                   "updatedAt" = $1
               FROM "Patient" p
               WHERE a."patientId" = p."id"
                 AND a."id" = $2
                 AND a."status" = 'REQUESTED'::"AppointmentStatus"
                 AND p."id" = $3
                 AND p."organizationId" = $4
                 AND p."clinicId" = ANY($5)
                 AND p."portalUserId" = $6"#,
            &[
                &now,
                &appointment_id,
                strictly_linked_pid,
                org_id,
                clinic_ids,
                &auth.session.user_id,
            ],
        )
        .await?
    } else {
        tx.execute(
            r#"UPDATE "Appointment" a
               SET "status" = 'CONFIRMED'::"AppointmentStatus",
                   "updatedAt" = $1
               FROM "Patient" p
               WHERE a."patientId" = p."id"
                 AND a."id" = $2
                 AND a."status" = 'REQUESTED'::"AppointmentStatus"
                 AND p."organizationId" = $3
                 AND p."clinicId" = ANY($4)"#,
            &[&now, &appointment_id, org_id, clinic_ids],
        )
        .await?
    };

    if updated != 1 {
        return Err(ApiError::NotFound);
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "patient_portal.appointment_confirmed",
            entity_type: "Appointment",
            entity_id: Some(&appointment_id),
            ip_address: client_ip.as_deref(),
            metadata: None,
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(ConfirmPortalAppointmentResponse {
        ok: true,
        appointment_id,
        status: "CONFIRMED",
    }))
}

pub async fn pay_portal_invoice(auth: AuthContext) -> ApiResult<()> {
    auth.require_view(ViewKey::PatientApp)?;
    // The portal may ask for a payment but never writes the financial ledger:
    // billing staff record and reconcile the actual collection in Billing.
    Err(ApiError::Forbidden)
}

pub async fn accept_portal_treatment(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<AcceptPortalTreatmentRequest>,
) -> ApiResult<Json<AcceptPortalTreatmentResponse>> {
    auth.require_view(ViewKey::PatientApp)?;

    let plan_id = required_text(
        &payload.plan_id,
        MAX_ID_LEN,
        "Treatment plan ID is required.",
    )?;

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::Serializable)
        .start()
        .await?;

    let linked_patient_id = resolve_strict_portal_patient_id(&tx, &auth).await?;

    let updated = if let Some(ref strictly_linked_pid) = linked_patient_id {
        tx.execute(
            r#"UPDATE "TreatmentPlan" tp
               SET "status" = 'ACCEPTED'::"TreatmentStatus",
                   "updatedAt" = $1
               FROM "Patient" p
               WHERE tp."patientId" = p."id"
                 AND tp."id" = $2
                 AND tp."status" = 'PRESENTED'::"TreatmentStatus"
                 AND p."id" = $3
                 AND p."organizationId" = $4
                 AND p."clinicId" = ANY($5)
                 AND p."portalUserId" = $6"#,
            &[
                &now,
                &plan_id,
                strictly_linked_pid,
                org_id,
                clinic_ids,
                &auth.session.user_id,
            ],
        )
        .await?
    } else {
        tx.execute(
            r#"UPDATE "TreatmentPlan" tp
               SET "status" = 'ACCEPTED'::"TreatmentStatus",
                   "updatedAt" = $1
               FROM "Patient" p
               WHERE tp."patientId" = p."id"
                 AND tp."id" = $2
                 AND tp."status" = 'PRESENTED'::"TreatmentStatus"
                 AND p."organizationId" = $3
                 AND p."clinicId" = ANY($4)"#,
            &[&now, &plan_id, org_id, clinic_ids],
        )
        .await?
    };

    if updated != 1 {
        return Err(ApiError::NotFound);
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "patient_portal.treatment_accepted",
            entity_type: "TreatmentPlan",
            entity_id: Some(&plan_id),
            ip_address: client_ip.as_deref(),
            metadata: None,
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(AcceptPortalTreatmentResponse {
        ok: true,
        plan_id,
        status: "ACCEPTED",
    }))
}

pub async fn renew_portal_consent(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<RenewPortalConsentRequest>,
) -> ApiResult<(StatusCode, Json<RenewPortalConsentResponse>)> {
    auth.require_view(ViewKey::PatientApp)?;

    let patient_id = required_text(&payload.patient_id, MAX_ID_LEN, "Patient ID is required.")?;

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_dt = OffsetDateTime::now_utc();
    let now = to_utc_primitive(now_dt);
    let expires_at = to_utc_primitive(now_dt + Duration::days(365));

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let linked_patient_id = resolve_strict_portal_patient_id(&tx, &auth).await?;

    let patient_row = if let Some(ref strictly_linked_pid) = linked_patient_id {
        if strictly_linked_pid != &patient_id {
            return Err(ApiError::Forbidden);
        }
        tx.query_opt(
            r#"SELECT "id"
               FROM "Patient"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)
                 AND "portalUserId" = $4"#,
            &[&patient_id, org_id, clinic_ids, &auth.session.user_id],
        )
        .await?
    } else {
        tx.query_opt(
            r#"SELECT "id"
               FROM "Patient"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)"#,
            &[&patient_id, org_id, clinic_ids],
        )
        .await?
    };

    if patient_row.is_none() {
        return Err(ApiError::NotFound);
    }

    let consent_id = generate_id("cns_")?;
    tx.execute(
        r#"INSERT INTO "PatientConsent" (
               "id", "patientId", "status", "purpose", "channel",
               "signedAt", "expiresAt", "version", "createdAt"
           )
           VALUES (
               $1, $2, 'GRANTED'::"ConsentStatus",
               'Health data processing for dental care', 'patient_portal',
               $3, $4, 'vn-simple-v1', $3
           )"#,
        &[&consent_id, &patient_id, &now, &expires_at],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "patient_portal.consent_renewed",
            entity_type: "PatientConsent",
            entity_id: Some(&consent_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "patientId": patient_id })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(RenewPortalConsentResponse {
            ok: true,
            consent_id,
            patient_id,
            status: "GRANTED",
        }),
    ))
}
