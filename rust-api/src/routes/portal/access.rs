use crate::error::{ApiError, ApiResult};
use crate::permissions::AppRole;
use crate::session::AuthContext;
use tokio_postgres::Transaction;

const PORTAL_STAFF_ROLES: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::FrontDesk,
];

/// Returns `true` when the caller MUST be strictly bound to a single `"Patient"`
/// row via `"Patient"."portalUserId" = auth.session.user_id`.
///
/// Any user with `PATIENT` role (or lacking a staff portal role) is strictly
/// isolated to their directly linked patient record so cross-patient IDOR is
/// structurally impossible.
pub fn requires_direct_patient_link(session_role: AppRole, effective_roles: &[AppRole]) -> bool {
    let has_staff_portal_role = effective_roles
        .iter()
        .any(|role| PORTAL_STAFF_ROLES.contains(role));
    session_role == AppRole::Patient || !has_staff_portal_role
}

pub(super) async fn resolve_strict_portal_patient_id(
    tx: &Transaction<'_>,
    auth: &AuthContext,
) -> ApiResult<Option<String>> {
    if !requires_direct_patient_link(auth.session.role, &auth.effective_roles) {
        return Ok(None);
    }

    let row = tx
        .query_opt(
            r#"SELECT "id"
               FROM "Patient"
               WHERE "organizationId" = $1
                 AND "clinicId" = ANY($2)
                 AND "portalUserId" = $3
               LIMIT 1"#,
            &[
                &auth.session.organization_id,
                &auth.accessible_clinic_ids,
                &auth.session.user_id,
            ],
        )
        .await?;

    match row {
        Some(r) => Ok(Some(r.get(0))),
        None => Err(ApiError::Forbidden),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn patient_portal_direct_link_guard_isolates_patient_role() {
        assert!(requires_direct_patient_link(
            AppRole::Patient,
            &[AppRole::Patient]
        ));
        assert!(requires_direct_patient_link(AppRole::Patient, &[]));
        // Even if effective_roles somehow had a non-portal staff role, Patient stays isolated.
        assert!(requires_direct_patient_link(
            AppRole::Dentist,
            &[AppRole::Dentist]
        ));
        assert!(requires_direct_patient_link(
            AppRole::Billing,
            &[AppRole::Billing]
        ));
        // Authorized staff portal roles can preview clinic-scoped portal data.
        assert!(!requires_direct_patient_link(
            AppRole::Owner,
            &[AppRole::Owner]
        ));
        assert!(!requires_direct_patient_link(
            AppRole::FrontDesk,
            &[AppRole::FrontDesk]
        ));
        assert!(!requires_direct_patient_link(
            AppRole::ClinicManager,
            &[AppRole::ClinicManager]
        ));
    }
}
