use crate::error::{ApiError, ApiResult};
use crate::permissions::{AppRole, can_use_all_clinics, effective_roles};
use crate::session::AuthContext;
use tokio_postgres::Transaction;

pub(super) const STAFF_ROLE_PRIORITY: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::Dentist,
    AppRole::Hygienist,
    AppRole::FrontDesk,
    AppRole::Billing,
];

pub(super) struct ScopedUser {
    pub(super) id: String,
    pub(super) organization_id: String,
    pub(super) email: String,
    pub(super) full_name: String,
    pub(super) role: AppRole,
    pub(super) clinic_ids: Vec<String>,
    pub(super) role_assignments: Vec<(Option<String>, AppRole)>,
}

fn role_rank(role: AppRole) -> usize {
    STAFF_ROLE_PRIORITY
        .iter()
        .position(|candidate| *candidate == role)
        .unwrap_or(usize::MAX)
}

fn strongest_role_rank(roles: &[AppRole]) -> usize {
    roles
        .iter()
        .map(|role| role_rank(*role))
        .min()
        .unwrap_or(usize::MAX)
}

pub(super) fn can_assign_staff_roles(
    auth: &AuthContext,
    is_super_admin: bool,
    roles: &[AppRole],
) -> bool {
    if roles.is_empty() || roles.contains(&AppRole::Patient) {
        return false;
    }
    if is_super_admin {
        return true;
    }
    let actor_rank = strongest_role_rank(&effective_roles(auth.session.role_context()));
    roles.iter().all(|role| actor_rank < role_rank(*role))
}

pub(super) fn assert_can_manage_staff_target(
    auth: &AuthContext,
    is_super_admin: bool,
    target: &ScopedUser,
) -> ApiResult<()> {
    if is_super_admin && target.id != auth.session.user_id {
        return Ok(());
    }
    let actor_rank = strongest_role_rank(&effective_roles(auth.session.role_context()));
    let mut target_roles = vec![target.role];
    target_roles.extend(target.role_assignments.iter().map(|(_, r)| *r));
    let target_rank = strongest_role_rank(&target_roles);
    if actor_rank >= target_rank {
        return Err(ApiError::Forbidden);
    }
    Ok(())
}

pub(super) async fn find_scoped_user(
    tx: &Transaction<'_>,
    auth: &AuthContext,
    user_id: &str,
) -> ApiResult<Option<ScopedUser>> {
    let org_id = &auth.session.organization_id;
    let row = if can_use_all_clinics(auth.session.role_context()) {
        tx.query_opt(
            r#"SELECT "id", "organizationId", "email", "fullName", "role"::text
               FROM "User"
               WHERE "id" = $1 AND "organizationId" = $2"#,
            &[&user_id, org_id],
        )
        .await?
    } else {
        tx.query_opt(
            r#"SELECT u."id", u."organizationId", u."email", u."fullName", u."role"::text
               FROM "User" u
               WHERE u."id" = $1
                 AND u."organizationId" = $2
                 AND EXISTS (
                   SELECT 1 FROM "UserClinic" uc
                   WHERE uc."userId" = u."id" AND uc."clinicId" = ANY($3)
                 )"#,
            &[&user_id, org_id, &auth.accessible_clinic_ids],
        )
        .await?
    };

    let Some(r) = row else {
        return Ok(None);
    };
    let uid: String = r.get(0);
    let user_org_id: String = r.get(1);
    let role_str: String = r.get(4);
    let role = AppRole::from_db_str(&role_str).unwrap_or(AppRole::FrontDesk);

    let clinic_rows = tx
        .query(
            r#"SELECT "clinicId" FROM "UserClinic" WHERE "userId" = $1"#,
            &[&uid],
        )
        .await?;
    let clinic_ids: Vec<String> = clinic_rows.into_iter().map(|cr| cr.get(0)).collect();

    let ra_rows = tx
        .query(
            r#"SELECT "clinicId", "role"::text
               FROM "UserRoleAssignment"
               WHERE "userId" = $1
                 AND "organizationId" = $2
                 AND "active" = true"#,
            &[&uid, &user_org_id],
        )
        .await?;
    let mut role_assignments = Vec::with_capacity(ra_rows.len());
    for ra in ra_rows {
        let r_raw: String = ra.get(1);
        if let Some(parsed) = AppRole::from_db_str(&r_raw) {
            role_assignments.push((ra.get::<_, Option<String>>(0), parsed));
        }
    }

    Ok(Some(ScopedUser {
        id: uid,
        organization_id: user_org_id,
        email: r.get(2),
        full_name: r.get(3),
        role,
        clinic_ids,
        role_assignments,
    }))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::permissions::RoleAssignment;
    use crate::routes::settings::staff_accounts::is_org_scoped_role;
    use crate::session::{AppSession, AppSessionClinic};

    fn make_auth(role: AppRole, email: &str, clinics: &[&str]) -> AuthContext {
        let session = AppSession {
            session_id: "sess_1".to_owned(),
            user_id: "usr_actor".to_owned(),
            email: email.to_owned(),
            full_name: "Actor User".to_owned(),
            role,
            roles: vec![role],
            role_assignments: vec![RoleAssignment {
                role,
                organization_id: "org_1".to_owned(),
                clinic_id: if is_org_scoped_role(role) {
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
    fn role_hierarchy_and_super_admin_rules_prevent_privilege_escalation() {
        let owner = make_auth(AppRole::Owner, "owner@clinic.vn", &["c1"]);
        let manager = make_auth(AppRole::ClinicManager, "mgr@clinic.vn", &["c1"]);

        // Non-super-admin owner cannot assign OWNER, can assign AREA_MANAGER..BILLING
        assert!(!can_assign_staff_roles(&owner, false, &[AppRole::Owner]));
        assert!(can_assign_staff_roles(
            &owner,
            false,
            &[AppRole::AreaManager]
        ));
        assert!(can_assign_staff_roles(&owner, false, &[AppRole::Dentist]));

        // Super-admin CAN assign OWNER, never PATIENT
        assert!(can_assign_staff_roles(&owner, true, &[AppRole::Owner]));
        assert!(!can_assign_staff_roles(&owner, true, &[AppRole::Patient]));

        // ClinicManager cannot assign ClinicManager or higher
        assert!(!can_assign_staff_roles(
            &manager,
            false,
            &[AppRole::ClinicManager]
        ));
        assert!(!can_assign_staff_roles(
            &manager,
            false,
            &[AppRole::AreaManager]
        ));
        assert!(can_assign_staff_roles(
            &manager,
            false,
            &[AppRole::Dentist, AppRole::FrontDesk]
        ));

        // ClinicManager cannot manage another ClinicManager or Owner
        let peer_mgr = ScopedUser {
            id: "usr_peer".to_owned(),
            organization_id: "org_1".to_owned(),
            email: "peer@clinic.vn".to_owned(),
            full_name: "Peer".to_owned(),
            role: AppRole::ClinicManager,
            clinic_ids: vec!["c1".to_owned()],
            role_assignments: vec![],
        };
        assert_eq!(
            assert_can_manage_staff_target(&manager, false, &peer_mgr),
            Err(ApiError::Forbidden)
        );
        assert!(assert_can_manage_staff_target(&owner, false, &peer_mgr).is_ok());
    }
}
