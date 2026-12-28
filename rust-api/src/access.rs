//! Which clinics and patients a signed-in person may work with.

use crate::db::to_utc_primitive;
use crate::error::{ApiError, ApiResult};
use crate::input::MAX_ID_LEN;
use crate::permissions::{APPOINTMENT_ACCESS_ROLES, AppRole, can_use_all_clinics, has_any_role};
use crate::session::AuthContext;
use serde::Deserialize;
use time::{Duration, OffsetDateTime};
use tokio_postgres::Transaction;

pub struct ScopedPatient {
    pub id: String,
    pub clinic_id: String,
    pub code: String,
}
/// Patients see themselves. Clinicians see their clinics' patients and the people they
/// treat elsewhere; everyone else sees their clinics' patients.
pub async fn find_accessible_patient(
    tx: &Transaction<'_>,
    auth: &AuthContext,
    patient_id: &str,
) -> ApiResult<Option<ScopedPatient>> {
    let org_id = &auth.session.organization_id;
    let user_id = &auth.session.user_id;

    let row = if auth.session.role == AppRole::Patient {
        tx.query_opt(
            r#"SELECT "id", "clinicId", COALESCE("patientCode", '')
               FROM "Patient"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "portalUserId" = $3"#,
            &[&patient_id, org_id, user_id],
        )
        .await?
    } else if has_any_role(auth.session.role_context(), APPOINTMENT_ACCESS_ROLES) {
        let now = OffsetDateTime::now_utc();
        let window_from = to_utc_primitive(now - Duration::days(30));
        let window_to = to_utc_primitive(now + Duration::days(7));
        tx.query_opt(
            r#"SELECT p."id", p."clinicId", COALESCE(p."patientCode", '')
               FROM "Patient" p
               WHERE p."id" = $1
                 AND p."organizationId" = $2
                 AND (
                     p."clinicId" = ANY($3)
                     OR EXISTS (
                         SELECT 1
                         FROM "Appointment" a
                         WHERE a."patientId" = p."id"
                           AND a."providerId" = $4
                           AND a."startsAt" >= $5
                           AND a."startsAt" <= $6
                           AND a."status" NOT IN (
                               'CANCELLED'::"AppointmentStatus",
                               'NO_SHOW'::"AppointmentStatus"
                           )
                     )
                     OR EXISTS (
                         SELECT 1
                         FROM "TreatmentService" ts
                         WHERE ts."patientId" = p."id"
                           AND ts."createdById" = $4
                     )
                     OR EXISTS (
                         SELECT 1
                         FROM "TreatmentService" ts
                         JOIN "TreatmentServiceProgressEvent" pe
                           ON pe."treatmentServiceId" = ts."id"
                         WHERE ts."patientId" = p."id"
                           AND (
                               pe."consultantId" = $4
                               OR pe."performedById" = $4
                               OR pe."clinicalSupportId" = $4
                               OR pe."assistantPrimaryId" = $4
                               OR pe."assistantSecondaryId" = $4
                           )
                     )
                 )"#,
            &[
                &patient_id,
                org_id,
                &auth.accessible_clinic_ids,
                user_id,
                &window_from,
                &window_to,
            ],
        )
        .await?
    } else {
        tx.query_opt(
            r#"SELECT "id", "clinicId", COALESCE("patientCode", '')
               FROM "Patient"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)"#,
            &[&patient_id, org_id, &auth.accessible_clinic_ids],
        )
        .await?
    };

    Ok(row.map(|r| ScopedPatient {
        id: r.get(0),
        clinic_id: r.get(1),
        code: r.get(2),
    }))
}
/// Work that belongs to one of the reader's own clinics.
pub async fn find_accessible_patient_in_clinics(
    tx: &Transaction<'_>,
    auth: &AuthContext,
    patient_id: &str,
) -> ApiResult<Option<ScopedPatient>> {
    let org_id = &auth.session.organization_id;
    let user_id = &auth.session.user_id;

    let row = if auth.session.role == AppRole::Patient {
        tx.query_opt(
            r#"SELECT "id", "clinicId", COALESCE("patientCode", '')
               FROM "Patient"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)
                 AND "portalUserId" = $4"#,
            &[&patient_id, org_id, &auth.accessible_clinic_ids, user_id],
        )
        .await?
    } else {
        tx.query_opt(
            r#"SELECT "id", "clinicId", COALESCE("patientCode", '')
               FROM "Patient"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)"#,
            &[&patient_id, org_id, &auth.accessible_clinic_ids],
        )
        .await?
    };

    Ok(row.map(|r| ScopedPatient {
        id: r.get(0),
        clinic_id: r.get(1),
        code: r.get(2),
    }))
}

/// The clinic a form names. "All clinics" is for people who reach every clinic; others
/// then get the clinic they are working in.
pub fn requested_clinic_id(raw: Option<&str>, auth: &AuthContext) -> ApiResult<Option<String>> {
    let parsed = raw.map_or("", str::trim);
    if parsed.is_empty() || parsed == "all" {
        if can_use_all_clinics(auth.session.role_context()) {
            return Ok(None);
        }
        return match auth.session.active_clinic_id.as_deref() {
            Some(active) if !active.is_empty() => Ok(Some(active.to_owned())),
            _ => Err(ApiError::Forbidden),
        };
    }
    if parsed.chars().count() > MAX_ID_LEN {
        return Err(ApiError::BadRequest("Clinic ID exceeds maximum length."));
    }
    if !auth.accessible_clinic_ids.iter().any(|id| id == parsed) {
        return Err(ApiError::Forbidden);
    }
    Ok(Some(parsed.to_owned()))
}

pub async fn ensure_active_clinic(
    tx: &Transaction<'_>,
    org_id: &str,
    clinic_id: &str,
) -> ApiResult<()> {
    let exists = tx
        .query_opt(
            r#"SELECT 1
               FROM "Clinic"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "active" = true"#,
            &[&clinic_id, &org_id],
        )
        .await?;
    if exists.is_none() {
        return Err(ApiError::BadRequest(
            "Selected clinic is inactive or unavailable.",
        ));
    }
    Ok(())
}

pub fn require_clinic_access(auth: &AuthContext, clinic_id: &str) -> ApiResult<()> {
    if auth.accessible_clinic_ids.iter().any(|id| id == clinic_id) {
        Ok(())
    } else {
        Err(ApiError::Forbidden)
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatientScopeQuery {
    pub patient_id: Option<String>,
}
