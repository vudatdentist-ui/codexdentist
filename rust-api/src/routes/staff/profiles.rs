use crate::db::{generate_id, to_utc_primitive};
use crate::error::ApiResult;
use crate::permissions::AppRole;
use crate::session::AuthContext;
use time::OffsetDateTime;
use tokio_postgres::Transaction;

const PAYROLL_USER_ROLES: &[&str] = &[
    "OWNER",
    "AREA_MANAGER",
    "CLINIC_MANAGER",
    "DENTIST",
    "HYGIENIST",
    "FRONT_DESK",
    "BILLING",
];

pub(super) struct ScopedStaffProfile {
    pub(super) id: String,
    pub(super) clinic_id: Option<String>,
}

pub(super) async fn find_scoped_staff_profile(
    tx: &Transaction<'_>,
    auth: &AuthContext,
    staff_profile_id: &str,
) -> ApiResult<Option<ScopedStaffProfile>> {
    let row = tx
        .query_opt(
            r#"SELECT "id", "clinicId"
               FROM "StaffProfile"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($3))"#,
            &[
                &staff_profile_id,
                &auth.session.organization_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?;

    Ok(row.map(|r| ScopedStaffProfile {
        id: r.get(0),
        clinic_id: r.get(1),
    }))
}

pub(crate) async fn ensure_staff_profiles(
    tx: &Transaction<'_>,
    auth: &AuthContext,
    self_only: bool,
) -> ApiResult<()> {
    let org_id = &auth.session.organization_id;
    let user_id = &auth.session.user_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let payroll_roles: Vec<String> = PAYROLL_USER_ROLES.iter().map(|r| (*r).to_owned()).collect();

    let missing_rows = tx
        .query(
            r#"SELECT u."id", u."role"::text, u."active",
                      (SELECT uc."clinicId"
                       FROM "UserClinic" uc
                       WHERE uc."userId" = u."id"
                         AND uc."clinicId" = ANY($4)
                       LIMIT 1)
               FROM "User" u
               LEFT JOIN "StaffProfile" sp ON sp."userId" = u."id"
               WHERE u."organizationId" = $1
                 AND sp."id" IS NULL
                 AND u."role"::text = ANY($2)
                 AND ($3::boolean = false OR u."id" = $5)
                 AND EXISTS (
                   SELECT 1
                   FROM "UserClinic" uc2
                   WHERE uc2."userId" = u."id"
                     AND uc2."clinicId" = ANY($4)
                 )
               ORDER BY u."fullName" ASC"#,
            &[org_id, &payroll_roles, &self_only, clinic_ids, user_id],
        )
        .await?;

    if missing_rows.is_empty() {
        return Ok(());
    }

    let count_row = tx
        .query_one(
            r#"SELECT COUNT(*)
               FROM "StaffProfile"
               WHERE "organizationId" = $1"#,
            &[org_id],
        )
        .await?;
    let mut count: i64 = count_row.get(0);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    for row in missing_rows {
        let uid: String = row.get(0);
        let role_str: String = row.get(1);
        let active: bool = row.get(2);
        let first_clinic_id: Option<String> = row.get(3);
        let clinic_id = first_clinic_id.or_else(|| auth.session.active_clinic_id.clone());

        let profile_id = generate_id("sp_")?;
        let title = role_title(&role_str);

        // Another request may create the same profile, or the next employee code
        // may already be taken; only the second case needs another number.
        loop {
            count += 1;
            let employee_code = format!("NV{count:06}");
            let created = tx
                .execute(
                    r#"INSERT INTO "StaffProfile"
                ("id", "organizationId", "userId", "clinicId", "employeeCode",
                 "title", "department", "contractType", "active", "createdAt", "updatedAt")
               VALUES ($1, $2, $3, $4, $5, $6, 'Clinic operations', 'FULL_TIME', $7, $8, $8)
               ON CONFLICT DO NOTHING"#,
                    &[
                        &profile_id,
                        org_id,
                        &uid,
                        &clinic_id,
                        &employee_code,
                        &title,
                        &active,
                        &now_p,
                    ],
                )
                .await?;
            if created > 0
                || tx
                    .query_opt(
                        r#"SELECT 1 FROM "StaffProfile" WHERE "userId" = $1"#,
                        &[&uid],
                    )
                    .await?
                    .is_some()
            {
                break;
            }
        }
    }

    Ok(())
}

pub(super) fn preferred_clinic_id(
    auth: &AuthContext,
    profile_clinic_id: Option<&str>,
) -> Option<String> {
    if let Some(cid) = profile_clinic_id
        && auth
            .accessible_clinic_ids
            .iter()
            .any(|allowed| allowed == cid)
    {
        return Some(cid.to_owned());
    }

    auth.session
        .active_clinic_id
        .clone()
        .filter(|cid| auth.accessible_clinic_ids.contains(cid))
        .or_else(|| auth.accessible_clinic_ids.first().cloned())
}

fn role_title(role: &str) -> &'static str {
    match AppRole::from_db_str(role) {
        Some(AppRole::Owner) => "Owner",
        Some(AppRole::AreaManager) => "Area manager",
        Some(AppRole::ClinicManager) => "Clinic manager",
        Some(AppRole::Dentist) => "Dentist",
        Some(AppRole::Hygienist) => "Hygienist",
        Some(AppRole::FrontDesk) => "Front desk",
        Some(AppRole::Billing) => "Billing",
        Some(AppRole::Patient) => "Patient",
        None => "Staff",
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::permissions::RoleAssignment;
    use crate::session::{AppSession, AppSessionClinic};

    fn make_auth(role: AppRole, user_id: &str, clinics: &[&str]) -> AuthContext {
        let session = AppSession {
            session_id: "sess_1".to_owned(),
            user_id: user_id.to_owned(),
            email: format!("{user_id}@clinic.vn"),
            full_name: "Test Staff".to_owned(),
            role,
            roles: vec![role],
            role_assignments: vec![RoleAssignment {
                role,
                organization_id: "org_1".to_owned(),
                clinic_id: if matches!(role, AppRole::Owner | AppRole::AreaManager) {
                    None
                } else {
                    clinics.first().map(|s| (*s).to_owned())
                },
            }],
            organization_id: "org_1".to_owned(),
            organization_name: "Test Dental".to_owned(),
            organization_slug: Some("testdental".to_owned()),
            organization_domain: Some("testdental.codexdentist.com".to_owned()),
            is_demo: false,
            workspace_expires_at: None,
            clinic_ids: clinics.iter().map(|s| (*s).to_owned()).collect(),
            clinics: clinics
                .iter()
                .map(|id| AppSessionClinic {
                    id: (*id).to_owned(),
                    name: (*id).to_owned(),
                    city: "HCMC".to_owned(),
                })
                .collect(),
            active_clinic_id: clinics.first().map(|s| (*s).to_owned()),
            expires_at: 2_000_000_000_000,
        };
        AuthContext {
            effective_roles: vec![role],
            accessible_clinic_ids: clinics.iter().map(|s| (*s).to_owned()).collect(),
            session,
        }
    }

    #[test]
    fn preferred_clinic_id_enforces_accessible_scope() {
        let auth = make_auth(AppRole::Dentist, "u_doc", &["c1"]);
        // Profile clinic outside accessible scope falls back to active clinic
        assert_eq!(
            preferred_clinic_id(&auth, Some("c_other")),
            Some("c1".to_owned())
        );
        assert_eq!(
            preferred_clinic_id(&auth, Some("c1")),
            Some("c1".to_owned())
        );
    }
}
