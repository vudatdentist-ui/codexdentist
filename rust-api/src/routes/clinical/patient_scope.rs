use crate::db::to_utc_primitive;
use crate::error::ApiError;
use crate::permissions::{APPOINTMENT_ACCESS_ROLES, AppRole, has_any_role};
use crate::session::AuthContext;
use time::{Duration, OffsetDateTime};
use tokio_postgres::Row;

#[derive(Clone, Copy)]
enum PatientAccessMode {
    PatientPortal,
    ClinicalWindow,
    ClinicScoped,
}

fn resolve_access_mode(auth: &AuthContext) -> PatientAccessMode {
    if auth.session.role == AppRole::Patient {
        PatientAccessMode::PatientPortal
    } else if has_any_role(auth.session.role_context(), APPOINTMENT_ACCESS_ROLES) {
        PatientAccessMode::ClinicalWindow
    } else {
        PatientAccessMode::ClinicScoped
    }
}

pub(crate) async fn query_with_access(
    db: &deadpool_postgres::Object,
    auth: &AuthContext,
    now: OffsetDateTime,
    patient_id: Option<&str>,
    select_and_from: &'static str,
    extra_where: Option<&'static str>,
    order_and_limit: &'static str,
) -> Result<Vec<Row>, ApiError> {
    let org_id = &auth.session.organization_id;
    let user_id = &auth.session.user_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let extra_clause = extra_where.map_or_else(String::new, |clause| format!("{clause} AND "));

    let rows = match resolve_access_mode(auth) {
        PatientAccessMode::PatientPortal => {
            let sql = format!(
                r#"{select_and_from}
                   WHERE {extra_clause}p."organizationId" = $1
                     AND p."portalUserId" = $2
                     AND ($3::text IS NULL OR p."id" = $3)
                   {order_and_limit}"#
            );
            db.query(&sql, &[org_id, user_id, &patient_id]).await?
        }
        PatientAccessMode::ClinicalWindow => {
            let window_from = to_utc_primitive(now - Duration::days(30));
            let window_to = to_utc_primitive(now + Duration::days(7));
            let sql = format!(
                r#"{select_and_from}
                   WHERE {extra_clause}p."organizationId" = $1
                     AND (
                         p."clinicId" = ANY($2)
                         OR EXISTS (
                             SELECT 1
                             FROM "Appointment" a
                             WHERE a."patientId" = p."id"
                               AND a."providerId" = $3
                               AND a."startsAt" >= $4
                               AND a."startsAt" <= $5
                               AND a."status" NOT IN (
                                   'CANCELLED'::"AppointmentStatus",
                                   'NO_SHOW'::"AppointmentStatus"
                               )
                         )
                         OR EXISTS (
                             SELECT 1
                             FROM "TreatmentService" ts
                             WHERE ts."patientId" = p."id"
                               AND ts."createdById" = $3
                         )
                         OR EXISTS (
                             SELECT 1
                             FROM "TreatmentService" ts
                             JOIN "TreatmentServiceProgressEvent" pe
                               ON pe."treatmentServiceId" = ts."id"
                             WHERE ts."patientId" = p."id"
                               AND (
                                   pe."consultantId" = $3
                                   OR pe."performedById" = $3
                                   OR pe."clinicalSupportId" = $3
                                   OR pe."assistantPrimaryId" = $3
                                   OR pe."assistantSecondaryId" = $3
                               )
                         )
                     )
                     AND ($6::text IS NULL OR p."id" = $6)
                   {order_and_limit}"#
            );
            db.query(
                &sql,
                &[
                    org_id,
                    clinic_ids,
                    user_id,
                    &window_from,
                    &window_to,
                    &patient_id,
                ],
            )
            .await?
        }
        PatientAccessMode::ClinicScoped => {
            let sql = format!(
                r#"{select_and_from}
                   WHERE {extra_clause}p."organizationId" = $1
                     AND p."clinicId" = ANY($2)
                     AND ($3::text IS NULL OR p."id" = $3)
                   {order_and_limit}"#
            );
            db.query(&sql, &[org_id, clinic_ids, &patient_id]).await?
        }
    };

    Ok(rows)
}
