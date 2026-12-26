use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AppRole {
    Owner,
    AreaManager,
    ClinicManager,
    Dentist,
    Hygienist,
    FrontDesk,
    Billing,
    Patient,
}

pub const ALL_ROLES: [AppRole; 8] = [
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::Dentist,
    AppRole::Hygienist,
    AppRole::FrontDesk,
    AppRole::Billing,
    AppRole::Patient,
];

impl AppRole {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Owner => "OWNER",
            Self::AreaManager => "AREA_MANAGER",
            Self::ClinicManager => "CLINIC_MANAGER",
            Self::Dentist => "DENTIST",
            Self::Hygienist => "HYGIENIST",
            Self::FrontDesk => "FRONT_DESK",
            Self::Billing => "BILLING",
            Self::Patient => "PATIENT",
        }
    }

    pub fn from_db_str(value: &str) -> Option<Self> {
        match value {
            "OWNER" => Some(Self::Owner),
            "AREA_MANAGER" => Some(Self::AreaManager),
            "CLINIC_MANAGER" => Some(Self::ClinicManager),
            "DENTIST" => Some(Self::Dentist),
            "HYGIENIST" => Some(Self::Hygienist),
            "FRONT_DESK" => Some(Self::FrontDesk),
            "BILLING" => Some(Self::Billing),
            "PATIENT" => Some(Self::Patient),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ViewKey {
    Dashboard,
    Schedule,
    Patients,
    Journey,
    Clinical,
    Treatment,
    Billing,
    Accounting,
    Services,
    Staff,
    Crm,
    Inventory,
    Pharmacy,
    Forms,
    Learning,
    EmployeeApp,
    Reports,
    Community,
    PatientApp,
    Settings,
    Lab,
    Sterilization,
}

pub const ALL_VIEWS: [ViewKey; 22] = [
    ViewKey::Dashboard,
    ViewKey::Schedule,
    ViewKey::Patients,
    ViewKey::Journey,
    ViewKey::Clinical,
    ViewKey::Treatment,
    ViewKey::Billing,
    ViewKey::Accounting,
    ViewKey::Services,
    ViewKey::Staff,
    ViewKey::Crm,
    ViewKey::Inventory,
    ViewKey::Pharmacy,
    ViewKey::Forms,
    ViewKey::Learning,
    ViewKey::EmployeeApp,
    ViewKey::Reports,
    ViewKey::Community,
    ViewKey::PatientApp,
    ViewKey::Settings,
    ViewKey::Lab,
    ViewKey::Sterilization,
];

impl ViewKey {
    pub const fn allowed_roles(self) -> &'static [AppRole] {
        use AppRole::*;
        match self {
            Self::Dashboard | Self::Accounting | Self::Staff | Self::Reports | Self::Settings => {
                &[Owner, AreaManager, ClinicManager]
            }
            Self::Schedule | Self::Crm | Self::Forms | Self::Lab | Self::Sterilization => &[
                Owner,
                AreaManager,
                ClinicManager,
                Dentist,
                Hygienist,
                FrontDesk,
            ],
            Self::Patients
            | Self::Journey
            | Self::Learning
            | Self::EmployeeApp
            | Self::Community => &[
                Owner,
                AreaManager,
                ClinicManager,
                Dentist,
                Hygienist,
                FrontDesk,
                Billing,
            ],
            Self::Clinical | Self::Pharmacy => {
                &[Owner, AreaManager, ClinicManager, Dentist, Hygienist]
            }
            Self::Treatment => &[
                Owner,
                AreaManager,
                ClinicManager,
                Dentist,
                FrontDesk,
                Billing,
            ],
            Self::Billing => &[Owner, AreaManager, ClinicManager, FrontDesk, Billing],
            Self::Services => &[Owner, AreaManager, ClinicManager, Billing],
            Self::Inventory => &[Owner, AreaManager, ClinicManager, FrontDesk],
            Self::PatientApp => &[Owner, AreaManager, ClinicManager, FrontDesk, Patient],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ActionKey {
    AppointmentCreate,
    AppointmentUpdate,
    AppointmentCancel,
    PatientCreate,
    PatientUpdate,
    PatientArchive,
    ClinicalNoteCreate,
    ClinicalNoteSign,
    ClinicalNoteAmend,
    ClinicalOdontogramUpdate,
    TreatmentPlanCreate,
    TreatmentPlanAccept,
    TreatmentServiceDelete,
    TreatmentServiceProgress,
    BillingReceiptRecord,
    BillingBalanceAllocate,
    BillingInvoiceCreate,
    BillingInvoiceIssue,
    BillingInvoiceVoid,
    BillingPaymentRecord,
    BillingPaymentRefund,
    FileUpload,
    FileDelete,
    FileExport,
    LabCaseView,
    LabCaseCreate,
    LabCaseUpdate,
    SterilizationView,
    SterilizationCreate,
    SterilizationUpdate,
    StaffManage,
    PayrollManage,
    SettingsManage,
}

pub const ALL_ACTIONS: [ActionKey; 33] = [
    ActionKey::AppointmentCreate,
    ActionKey::AppointmentUpdate,
    ActionKey::AppointmentCancel,
    ActionKey::PatientCreate,
    ActionKey::PatientUpdate,
    ActionKey::PatientArchive,
    ActionKey::ClinicalNoteCreate,
    ActionKey::ClinicalNoteSign,
    ActionKey::ClinicalNoteAmend,
    ActionKey::ClinicalOdontogramUpdate,
    ActionKey::TreatmentPlanCreate,
    ActionKey::TreatmentPlanAccept,
    ActionKey::TreatmentServiceDelete,
    ActionKey::TreatmentServiceProgress,
    ActionKey::BillingReceiptRecord,
    ActionKey::BillingBalanceAllocate,
    ActionKey::BillingInvoiceCreate,
    ActionKey::BillingInvoiceIssue,
    ActionKey::BillingInvoiceVoid,
    ActionKey::BillingPaymentRecord,
    ActionKey::BillingPaymentRefund,
    ActionKey::FileUpload,
    ActionKey::FileDelete,
    ActionKey::FileExport,
    ActionKey::LabCaseView,
    ActionKey::LabCaseCreate,
    ActionKey::LabCaseUpdate,
    ActionKey::SterilizationView,
    ActionKey::SterilizationCreate,
    ActionKey::SterilizationUpdate,
    ActionKey::StaffManage,
    ActionKey::PayrollManage,
    ActionKey::SettingsManage,
];

impl ActionKey {
    pub const fn allowed_roles(self) -> &'static [AppRole] {
        use AppRole::*;
        match self {
            Self::AppointmentCreate
            | Self::AppointmentUpdate
            | Self::AppointmentCancel
            | Self::PatientUpdate
            | Self::FileUpload
            | Self::LabCaseView
            | Self::SterilizationView => &[
                Owner,
                AreaManager,
                ClinicManager,
                Dentist,
                Hygienist,
                FrontDesk,
            ],
            Self::PatientCreate | Self::TreatmentPlanAccept => {
                &[Owner, AreaManager, ClinicManager, FrontDesk]
            }
            Self::PatientArchive
            | Self::FileDelete
            | Self::StaffManage
            | Self::PayrollManage
            | Self::SettingsManage => &[Owner, AreaManager, ClinicManager],
            Self::ClinicalNoteCreate
            | Self::ClinicalNoteSign
            | Self::ClinicalOdontogramUpdate
            | Self::TreatmentServiceProgress
            | Self::FileExport
            | Self::LabCaseUpdate => &[Owner, AreaManager, ClinicManager, Dentist, Hygienist],
            Self::ClinicalNoteAmend | Self::TreatmentPlanCreate | Self::LabCaseCreate => {
                &[Owner, AreaManager, ClinicManager, Dentist]
            }
            Self::TreatmentServiceDelete => &[Owner],
            Self::BillingReceiptRecord
            | Self::BillingBalanceAllocate
            | Self::BillingPaymentRecord => {
                &[Owner, AreaManager, ClinicManager, FrontDesk, Billing]
            }
            Self::BillingInvoiceCreate | Self::BillingInvoiceIssue | Self::BillingInvoiceVoid => {
                &[Owner, AreaManager, ClinicManager, Billing]
            }
            Self::BillingPaymentRefund => &[Owner, AreaManager, Billing],
            Self::SterilizationCreate | Self::SterilizationUpdate => {
                &[Owner, AreaManager, ClinicManager, Hygienist]
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleAssignment {
    pub role: AppRole,
    pub organization_id: String,
    pub clinic_id: Option<String>,
}

#[derive(Debug, Clone, Copy)]
pub struct RoleContext<'a> {
    pub legacy_role: AppRole,
    pub roles: &'a [AppRole],
    pub role_assignments: &'a [RoleAssignment],
    pub organization_id: &'a str,
    pub active_clinic_id: Option<&'a str>,
}

pub fn effective_roles(ctx: RoleContext<'_>) -> Vec<AppRole> {
    let mut set = HashSet::new();

    if !ctx.role_assignments.is_empty() {
        for assignment in ctx.role_assignments {
            let same_org = assignment.organization_id == ctx.organization_id;
            let scope_matches = assignment.clinic_id.is_none()
                || assignment.clinic_id.as_deref() == ctx.active_clinic_id;
            if same_org && scope_matches {
                set.insert(assignment.role);
            }
        }
    } else {
        set.insert(ctx.legacy_role);
        for &role in ctx.roles {
            set.insert(role);
        }
    }

    ALL_ROLES
        .into_iter()
        .filter(|role| set.contains(role))
        .collect()
}

pub fn primary_role_for_roles(roles: &[AppRole]) -> AppRole {
    for candidate in ALL_ROLES {
        if roles.contains(&candidate) {
            return candidate;
        }
    }
    AppRole::Patient
}

pub fn has_any_role(ctx: RoleContext<'_>, allowed: &[AppRole]) -> bool {
    effective_roles(ctx)
        .iter()
        .any(|role| allowed.contains(role))
}

pub fn can_use_all_clinics(ctx: RoleContext<'_>) -> bool {
    let global_ctx = RoleContext {
        active_clinic_id: None,
        ..ctx
    };
    has_any_role(global_ctx, &[AppRole::Owner, AppRole::AreaManager])
}

pub fn can_access_view(ctx: RoleContext<'_>, view: ViewKey) -> bool {
    has_any_role(ctx, view.allowed_roles())
}

pub fn can_perform_action(ctx: RoleContext<'_>, action: ActionKey) -> bool {
    has_any_role(ctx, action.allowed_roles())
}

pub fn accessible_clinic_ids(ctx: RoleContext<'_>, session_clinic_ids: &[String]) -> Vec<String> {
    if can_use_all_clinics(ctx) {
        return session_clinic_ids.to_vec();
    }

    if let Some(active_id) = ctx.active_clinic_id
        && session_clinic_ids.iter().any(|id| id == active_id)
    {
        return vec![active_id.to_owned()];
    }

    session_clinic_ids.to_vec()
}

/// The clinic a session starts in: the first one where this person has a role.
/// Membership alone grants nothing, so starting there would lock them out.
pub fn default_clinic_id(
    assignments: &[RoleAssignment],
    organization_id: &str,
    clinic_ids: &[String],
) -> Option<String> {
    clinic_ids
        .iter()
        .find(|id| {
            assignments.iter().any(|assignment| {
                assignment.organization_id == organization_id
                    && assignment
                        .clinic_id
                        .as_ref()
                        .is_none_or(|clinic_id| clinic_id == *id)
            })
        })
        .or_else(|| clinic_ids.first())
        .cloned()
}

pub fn normalize_role_assignments(
    legacy_role: AppRole,
    organization_id: &str,
    assignments: Vec<RoleAssignment>,
) -> Vec<RoleAssignment> {
    if assignments.is_empty() {
        return vec![RoleAssignment {
            role: legacy_role,
            organization_id: organization_id.to_owned(),
            clinic_id: None,
        }];
    }
    assignments
}

pub fn roles_from_assignments(assignments: &[RoleAssignment]) -> Vec<AppRole> {
    let mut set = HashSet::new();
    for assignment in assignments {
        set.insert(assignment.role);
    }
    ALL_ROLES
        .into_iter()
        .filter(|role| set.contains(role))
        .collect()
}

/// Who also reaches patients through their own appointments and treatments.
pub const APPOINTMENT_ACCESS_ROLES: &[AppRole] = &[AppRole::Dentist, AppRole::Hygienist];

pub const MUTABLE_FORMS_ROLES: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::Dentist,
    AppRole::Hygienist,
    AppRole::FrontDesk,
];

pub const MUTABLE_SERVICE_ROLES: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::Billing,
];

pub const MUTABLE_TASK_ROLES: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::Dentist,
    AppRole::Hygienist,
    AppRole::FrontDesk,
    AppRole::Billing,
];

pub const MANAGER_ROLES: &[AppRole] =
    &[AppRole::Owner, AppRole::AreaManager, AppRole::ClinicManager];

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::error::ApiError;
    use crate::session::{AppSession, AppSessionClinic, AuthContext};

    fn single_role_ctx(role: AppRole) -> RoleContext<'static> {
        RoleContext {
            legacy_role: role,
            roles: &[],
            role_assignments: &[],
            organization_id: "org_1",
            active_clinic_id: Some("clinic_1"),
        }
    }

    #[test]
    fn a_session_starts_in_a_clinic_where_the_person_has_a_role() {
        let clinics = ["a", "b", "c"].map(str::to_owned);
        let at = |organization_id: &str, clinic_id: Option<&str>| RoleAssignment {
            role: AppRole::Billing,
            organization_id: organization_id.to_owned(),
            clinic_id: clinic_id.map(str::to_owned),
        };
        let start =
            |assignments: &[RoleAssignment]| default_clinic_id(assignments, "org", &clinics);

        assert_eq!(start(&[at("org", Some("b"))]).as_deref(), Some("b"));
        assert_eq!(start(&[at("org", None)]).as_deref(), Some("a"));
        // Neither another organization's role nor a clinic outside the membership counts.
        assert_eq!(start(&[at("other", Some("b"))]).as_deref(), Some("a"));
        assert_eq!(start(&[at("org", Some("z"))]).as_deref(), Some("a"));
        assert_eq!(default_clinic_id(&[at("org", None)], "org", &[]), None);
    }

    #[test]
    fn the_published_permission_table_is_the_one_enforced() {
        let table = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../contracts/permissions.csv"),
        )
        .unwrap();
        let mut lines = table
            .lines()
            .map(|line| line.split(',').collect::<Vec<_>>());
        let roles: Vec<AppRole> = lines.next().unwrap()[2..]
            .iter()
            .map(|role| AppRole::from_db_str(role).unwrap())
            .collect();
        assert_eq!(roles.len(), ALL_ROLES.len());

        let key = |name: String| name.replace(['.', '-'], "").to_lowercase();
        let mut enforced: std::collections::BTreeMap<_, _> = ALL_VIEWS
            .iter()
            .map(|view| (("view", key(format!("{view:?}"))), view.allowed_roles()))
            .chain(
                ALL_ACTIONS
                    .iter()
                    .map(|act| (("action", key(format!("{act:?}"))), act.allowed_roles())),
            )
            .collect();
        for line in lines {
            let allowed = enforced
                .remove(&(line[0], key(line[1].to_owned())))
                .unwrap_or_else(|| panic!("the server has no {} {}", line[0], line[1]));
            for (role, cell) in roles.iter().zip(&line[2..]) {
                assert_eq!(*cell == "1", allowed.contains(role), "{} {role:?}", line[1]);
            }
        }
        assert!(enforced.is_empty(), "missing from the table: {enforced:?}");
    }

    #[test]
    fn exhaustive_view_matrix_matches_spec() {
        assert_eq!(ALL_ROLES.len(), 8);
        assert_eq!(ALL_VIEWS.len(), 22);

        for role in ALL_ROLES {
            let ctx = single_role_ctx(role);
            for view in ALL_VIEWS {
                let expected = view.allowed_roles().contains(&role);
                assert_eq!(
                    can_access_view(ctx, view),
                    expected,
                    "role={role:?} view={view:?}"
                );
            }
        }

        assert!(can_access_view(
            single_role_ctx(AppRole::Owner),
            ViewKey::Dashboard
        ));
        assert!(!can_access_view(
            single_role_ctx(AppRole::Dentist),
            ViewKey::Dashboard
        ));
        assert!(!can_access_view(
            single_role_ctx(AppRole::Patient),
            ViewKey::Dashboard
        ));
        assert!(can_access_view(
            single_role_ctx(AppRole::Patient),
            ViewKey::PatientApp
        ));
        assert!(!can_access_view(
            single_role_ctx(AppRole::Patient),
            ViewKey::Patients
        ));
    }

    #[test]
    fn exhaustive_action_matrix_matches_spec() {
        assert_eq!(ALL_ACTIONS.len(), 33);

        for role in ALL_ROLES {
            let ctx = single_role_ctx(role);
            for action in ALL_ACTIONS {
                let expected = action.allowed_roles().contains(&role);
                assert_eq!(
                    can_perform_action(ctx, action),
                    expected,
                    "role={role:?} action={action:?}"
                );
            }
        }

        let owner = single_role_ctx(AppRole::Owner);
        let area = single_role_ctx(AppRole::AreaManager);
        let billing = single_role_ctx(AppRole::Billing);
        let manager = single_role_ctx(AppRole::ClinicManager);
        assert!(can_perform_action(owner, ActionKey::TreatmentServiceDelete));
        assert!(!can_perform_action(area, ActionKey::TreatmentServiceDelete));
        assert!(can_perform_action(billing, ActionKey::BillingPaymentRefund));
        assert!(!can_perform_action(
            manager,
            ActionKey::BillingPaymentRefund
        ));
    }

    #[test]
    fn clinic_scoped_assignment_does_not_leak_to_other_clinics_or_orgs() {
        let assignments = vec![
            RoleAssignment {
                role: AppRole::ClinicManager,
                organization_id: "org_1".to_owned(),
                clinic_id: Some("clinic_a".to_owned()),
            },
            RoleAssignment {
                role: AppRole::Dentist,
                organization_id: "org_1".to_owned(),
                clinic_id: Some("clinic_b".to_owned()),
            },
        ];

        let in_clinic_a = RoleContext {
            legacy_role: AppRole::Owner,
            roles: &[AppRole::Owner],
            role_assignments: &assignments,
            organization_id: "org_1",
            active_clinic_id: Some("clinic_a"),
        };
        assert_eq!(effective_roles(in_clinic_a), vec![AppRole::ClinicManager]);
        assert!(can_access_view(in_clinic_a, ViewKey::Dashboard));
        assert!(!can_use_all_clinics(in_clinic_a));

        let in_clinic_b = RoleContext {
            active_clinic_id: Some("clinic_b"),
            ..in_clinic_a
        };
        assert_eq!(effective_roles(in_clinic_b), vec![AppRole::Dentist]);
        assert!(!can_access_view(in_clinic_b, ViewKey::Dashboard));
        assert!(can_access_view(in_clinic_b, ViewKey::Clinical));

        let in_clinic_c = RoleContext {
            active_clinic_id: Some("clinic_c"),
            ..in_clinic_a
        };
        assert!(effective_roles(in_clinic_c).is_empty());
        assert!(!can_access_view(in_clinic_c, ViewKey::Schedule));

        let in_other_org = RoleContext {
            organization_id: "org_2",
            active_clinic_id: Some("clinic_a"),
            ..in_clinic_a
        };
        assert!(effective_roles(in_other_org).is_empty());
    }

    #[test]
    fn clinic_scoped_owner_assignment_does_not_grant_all_clinics() {
        let assignments = vec![RoleAssignment {
            role: AppRole::Owner,
            organization_id: "org_1".to_owned(),
            clinic_id: Some("clinic_a".to_owned()),
        }];
        let ctx = RoleContext {
            legacy_role: AppRole::Owner,
            roles: &[AppRole::Owner],
            role_assignments: &assignments,
            organization_id: "org_1",
            active_clinic_id: Some("clinic_a"),
        };
        assert!(!can_use_all_clinics(ctx));

        let global_assignments = vec![RoleAssignment {
            role: AppRole::Owner,
            organization_id: "org_1".to_owned(),
            clinic_id: None,
        }];
        let global_ctx = RoleContext {
            role_assignments: &global_assignments,
            ..ctx
        };
        assert!(can_use_all_clinics(global_ctx));
    }

    #[test]
    fn refund_permission_boundary_blocks_clinic_manager_and_front_desk() {
        let role_ctx = |role: AppRole| RoleContext {
            legacy_role: role,
            roles: &[],
            role_assignments: &[],
            organization_id: "org_1",
            active_clinic_id: Some("clinic_1"),
        };

        assert!(can_perform_action(
            role_ctx(AppRole::Owner),
            ActionKey::BillingPaymentRefund
        ));
        assert!(can_perform_action(
            role_ctx(AppRole::AreaManager),
            ActionKey::BillingPaymentRefund
        ));
        assert!(can_perform_action(
            role_ctx(AppRole::Billing),
            ActionKey::BillingPaymentRefund
        ));
        assert!(!can_perform_action(
            role_ctx(AppRole::ClinicManager),
            ActionKey::BillingPaymentRefund
        ));
        assert!(!can_perform_action(
            role_ctx(AppRole::FrontDesk),
            ActionKey::BillingPaymentRefund
        ));
        assert!(!can_perform_action(
            role_ctx(AppRole::Dentist),
            ActionKey::BillingPaymentRefund
        ));
    }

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
    fn rbac_enforces_staff_payroll_and_employee_app_boundaries() {
        let owner = make_auth(AppRole::Owner, "u_owner", &["c1", "c2"]);
        let manager = make_auth(AppRole::ClinicManager, "u_mgr", &["c1"]);
        let dentist = make_auth(AppRole::Dentist, "u_doc", &["c1"]);
        let patient = make_auth(AppRole::Patient, "u_pat", &["c1"]);

        assert!(owner.require_view(ViewKey::Staff).is_ok());
        assert!(owner.require_action(ActionKey::StaffManage).is_ok());
        assert!(owner.require_action(ActionKey::PayrollManage).is_ok());

        assert!(manager.require_view(ViewKey::Staff).is_ok());
        assert!(manager.require_action(ActionKey::StaffManage).is_ok());
        assert!(manager.require_action(ActionKey::PayrollManage).is_ok());

        // Clinical staff cannot manage staff/payroll, but CAN use EmployeeApp
        assert_eq!(
            dentist.require_view(ViewKey::Staff),
            Err(ApiError::Forbidden)
        );
        assert_eq!(
            dentist.require_action(ActionKey::StaffManage),
            Err(ApiError::Forbidden)
        );
        assert_eq!(
            dentist.require_action(ActionKey::PayrollManage),
            Err(ApiError::Forbidden)
        );
        assert!(dentist.require_view(ViewKey::EmployeeApp).is_ok());

        // Patients cannot access EmployeeApp or Staff
        assert_eq!(
            patient.require_view(ViewKey::EmployeeApp),
            Err(ApiError::Forbidden)
        );
    }
}
