use crate::AppState;
use crate::db::{
    AuditLogEntry, generate_id, lock_resources_ordered, to_utc_primitive, write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::notification_delivery::{
    CredentialDelivery, deliver_credential_now, password_link, render_password_email,
};
use crate::permissions::{
    ActionKey, AppRole, ViewKey, can_use_all_clinics, effective_roles, has_any_role,
};
use crate::security::{extract_client_ip, hash_password};
use crate::session::AuthContext;
use crate::uploads::{StoredFile, Submission, ensure_uploads_allowed, storage_root};
use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use time::format_description::well_known::Rfc3339;
use time::macros::{offset, time};
use time::{Date, Duration, Month, OffsetDateTime, PrimitiveDateTime, UtcOffset};
use tokio_postgres::error::SqlState;
use tokio_postgres::{IsolationLevel, Transaction};
use zeroize::Zeroizing;

const MUTABLE_SETTINGS_ROLES: &[AppRole] =
    &[AppRole::Owner, AppRole::AreaManager, AppRole::ClinicManager];

const MUTABLE_CRM_ROLES: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::Dentist,
    AppRole::Hygienist,
    AppRole::FrontDesk,
];

const STAFF_ROLE_PRIORITY: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::Dentist,
    AppRole::Hygienist,
    AppRole::FrontDesk,
    AppRole::Billing,
];

const RESERVED_TENANT_SLUGS: &[&str] = &[
    "admin",
    "api",
    "app",
    "assets",
    "billing",
    "demo",
    "docs",
    "mail",
    "odontogram",
    "status",
    "static",
    "support",
    "www",
];

const LEAD_STATUSES: &[&str] = &[
    "NEW",
    "CONTACTED",
    "CONSULT_BOOKED",
    "VISITED",
    "CONVERTED",
    "LOST",
    "RECALL",
];

const CRM_ACTIVITY_TYPES: &[&str] = &[
    "CALL",
    "ZALO",
    "SMS",
    "EMAIL",
    "NOTE",
    "TASK",
    "VISIT",
    "FOLLOW_UP",
];

const NOTIFICATION_CHANNELS: &[&str] = &["EMAIL", "SMS", "ZALO", "PUSH", "IN_APP", "PHONE"];
const TEST_NOTIFICATION_CHANNELS: &[&str] = &["EMAIL", "SMS", "ZALO"];
const MAX_AVATAR_BYTES: usize = 5 * 1024 * 1024;

const PATIENT_LEAD_SOURCES: &[&str] = &[
    "WALK_IN",
    "FACEBOOK_ADS",
    "GOOGLE_ADS",
    "TIKTOK",
    "SOCIAL",
    "TELESALE",
    "WEBSITE",
    "ZALO",
    "PATIENT_REFERRAL",
    "STAFF_REFERRAL",
    "PARTNER",
    "OTHER",
];

const MAX_ID_LEN: usize = 128;
const MAX_NAME_LEN: usize = 200;
const MAX_EMAIL_LEN: usize = 254;
const MAX_PHONE_LEN: usize = 64;
const MAX_TEXT_LEN: usize = 500;
const MAX_NOTE_LEN: usize = 2000;
const MAX_DECIMAL_VALUE: f64 = 9_999_999_999.99;

struct DefaultAccountingCategory {
    code: &'static str,
    name: &'static str,
    name_en: &'static str,
    kind: &'static str,
    target_percent: Option<&'static str>,
    warning_percent: Option<&'static str>,
    sort_order: i32,
}

const DEFAULT_ACCOUNTING_CATEGORIES: &[DefaultAccountingCategory] = &[
    DefaultAccountingCategory {
        code: "COLLECTIONS",
        name: "Tiền thu bệnh nhân",
        name_en: "Patient collections",
        kind: "INCOME",
        target_percent: None,
        warning_percent: None,
        sort_order: 10,
    },
    DefaultAccountingCategory {
        code: "MANUAL_INCOME",
        name: "Thu khác",
        name_en: "Other income",
        kind: "INCOME",
        target_percent: None,
        warning_percent: None,
        sort_order: 20,
    },
    DefaultAccountingCategory {
        code: "INTERNAL_TRANSFER",
        name: "Chuyển khoản nội bộ",
        name_en: "Internal transfer",
        kind: "TRANSFER",
        target_percent: None,
        warning_percent: None,
        sort_order: 30,
    },
    DefaultAccountingCategory {
        code: "CLINICAL_PAYROLL",
        name: "Lương chuyên môn",
        name_en: "Clinical payroll",
        kind: "EXPENSE",
        target_percent: Some("22.00"),
        warning_percent: Some("28.00"),
        sort_order: 110,
    },
    DefaultAccountingCategory {
        code: "OPS_PAYROLL",
        name: "Lương vận hành",
        name_en: "Operations payroll",
        kind: "EXPENSE",
        target_percent: Some("18.00"),
        warning_percent: Some("23.00"),
        sort_order: 120,
    },
    DefaultAccountingCategory {
        code: "BENEFITS_TAX",
        name: "BHXH, phúc lợi, thuế nhân sự",
        name_en: "Benefits and payroll tax",
        kind: "EXPENSE",
        target_percent: Some("4.00"),
        warning_percent: Some("6.00"),
        sort_order: 130,
    },
    DefaultAccountingCategory {
        code: "SUPPLIES",
        name: "Vật tư tiêu hao",
        name_en: "Dental supplies",
        kind: "EXPENSE",
        target_percent: Some("7.00"),
        warning_percent: Some("9.00"),
        sort_order: 210,
    },
    DefaultAccountingCategory {
        code: "LAB",
        name: "Lab / labo",
        name_en: "Lab fees",
        kind: "EXPENSE",
        target_percent: Some("8.00"),
        warning_percent: Some("12.00"),
        sort_order: 220,
    },
    DefaultAccountingCategory {
        code: "MARKETING",
        name: "Marketing / nguồn khách",
        name_en: "Marketing and acquisition",
        kind: "EXPENSE",
        target_percent: Some("6.00"),
        warning_percent: Some("10.00"),
        sort_order: 310,
    },
    DefaultAccountingCategory {
        code: "FACILITY",
        name: "Mặt bằng, điện nước",
        name_en: "Facility and utilities",
        kind: "EXPENSE",
        target_percent: Some("9.00"),
        warning_percent: Some("13.00"),
        sort_order: 410,
    },
    DefaultAccountingCategory {
        code: "EQUIPMENT",
        name: "Thiết bị, bảo trì, khấu hao",
        name_en: "Equipment and maintenance",
        kind: "EXPENSE",
        target_percent: Some("7.00"),
        warning_percent: Some("10.00"),
        sort_order: 420,
    },
    DefaultAccountingCategory {
        code: "SOFTWARE_ADMIN",
        name: "Phần mềm, kế toán, pháp lý",
        name_en: "Software, admin, legal",
        kind: "EXPENSE",
        target_percent: Some("5.00"),
        warning_percent: Some("7.00"),
        sort_order: 510,
    },
    DefaultAccountingCategory {
        code: "TRAINING_QA",
        name: "Đào tạo, kiểm soát chất lượng",
        name_en: "Training and quality",
        kind: "EXPENSE",
        target_percent: Some("2.00"),
        warning_percent: Some("3.00"),
        sort_order: 610,
    },
    DefaultAccountingCategory {
        code: "RESERVE",
        name: "Dự phòng hoàn tiền, bảo hành",
        name_en: "Refund and warranty reserve",
        kind: "EXPENSE",
        target_percent: Some("2.00"),
        warning_percent: Some("4.00"),
        sort_order: 710,
    },
    DefaultAccountingCategory {
        code: "OTHER_EXPENSE",
        name: "Chi phí khác",
        name_en: "Other expense",
        kind: "EXPENSE",
        target_percent: Some("2.00"),
        warning_percent: Some("5.00"),
        sort_order: 900,
    },
];

// ============================================================================
// Flexible Input Deserializers
// ============================================================================

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum FlexibleBool {
    Bool(bool),
    String(String),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum FlexibleDecimal {
    Int(i64),
    Float(f64),
    String(String),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum FlexibleStringList {
    List(Vec<String>),
    Single(String),
}

// ============================================================================
// Settings Workspace Response Types (1:1 parity with src/lib/settings-types.ts)
// ============================================================================

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsChairOption {
    pub id: String,
    pub clinic_id: String,
    pub name: String,
    pub specialty: Option<String>,
    pub active: bool,
    pub operational_status: &'static str,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsClinicOption {
    pub id: String,
    pub organization_id: String,
    pub organization_name: String,
    pub chain_id: Option<String>,
    pub chain_name: Option<String>,
    pub name: String,
    pub city: String,
    pub address: String,
    pub phone: Option<String>,
    pub active: bool,
    pub chairs: Vec<SettingsChairOption>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsChainOption {
    pub id: String,
    pub owner_id: Option<String>,
    pub owner_name: Option<String>,
    pub owner_email: Option<String>,
    pub name: String,
    pub legal_name: Option<String>,
    pub brand_name: Option<String>,
    pub tax_code: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub website: Option<String>,
    pub specialty: String,
    pub active: bool,
    pub clinic_count: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsOrganizationOption {
    pub id: String,
    pub name: String,
    pub slug: Option<String>,
    pub primary_domain: Option<String>,
    pub owner_count: i64,
    pub clinic_count: i64,
    pub user_count: i64,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StaffRoleAssignmentSummary {
    pub id: String,
    pub role: AppRole,
    pub clinic_id: Option<String>,
    pub clinic_name: Option<String>,
    pub scope: &'static str,
    pub active: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StaffMemberSummary {
    pub id: String,
    pub full_name: String,
    pub email: String,
    pub phone: Option<String>,
    pub role: AppRole,
    pub role_assignments: Vec<StaffRoleAssignmentSummary>,
    pub active: bool,
    pub staff_profile_id: Option<String>,
    pub employee_code: Option<String>,
    pub title: Option<String>,
    pub department: Option<String>,
    pub contract_type: Option<String>,
    pub base_salary: Option<String>,
    pub hire_date: Option<String>,
    pub hire_date_iso: Option<String>,
    pub date_of_birth: Option<String>,
    pub date_of_birth_iso: Option<String>,
    pub gender: Option<String>,
    pub primary_clinic_id: Option<String>,
    pub avatar_url: Option<String>,
    pub can_create_password_setup: bool,
    pub must_change_password: bool,
    pub password_changed_at: Option<String>,
    pub has_pending_password_setup: bool,
    pub clinics: Vec<SettingsClinicOption>,
    pub last_login_at: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchivedClinicSummary {
    pub clinic_id: String,
    pub organization_id: String,
    pub organization_name: String,
    pub name: String,
    pub city: String,
    pub patient_count: i64,
    pub appointment_count: i64,
    pub invoice_count: i64,
    pub receipt_count: i64,
    pub staff_count: i64,
    pub latest_activity_at: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditLogSummary {
    pub id: String,
    pub actor: String,
    pub action: String,
    pub entity_type: String,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationSettingsSummary {
    pub delivery_mode: String,
    pub resend_from_email: Option<String>,
    pub recent_failed: i64,
    pub recent_sent: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceCommissionPolicySummary {
    pub id: String,
    pub source: String,
    pub name: String,
    pub owner_label: Option<String>,
    pub rate_percent: f64,
    pub fixed_amount: f64,
    pub monthly_budget: Option<f64>,
    pub trigger: String,
    pub active: bool,
    pub notes: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceCommissionAccrualSummary {
    pub id: String,
    pub clinic_id: String,
    pub clinic_name: String,
    pub patient_id: String,
    pub patient_name: String,
    pub receipt_no: String,
    pub source: String,
    pub base_amount: f64,
    pub commission_amount: f64,
    pub status: String,
    pub earned_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceCommissionWorkspaceSummary {
    pub policies: Vec<SourceCommissionPolicySummary>,
    pub accruals: Vec<SourceCommissionAccrualSummary>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsWorkspace {
    pub source: &'static str,
    pub can_mutate: bool,
    pub can_manage_systems: bool,
    pub message: Option<String>,
    pub chains: Vec<SettingsChainOption>,
    pub organizations: Vec<SettingsOrganizationOption>,
    pub clinics: Vec<SettingsClinicOption>,
    pub staff: Vec<StaffMemberSummary>,
    pub archived_clinics: Vec<ArchivedClinicSummary>,
    pub audit_logs: Vec<AuditLogSummary>,
    pub notification_settings: NotificationSettingsSummary,
    pub source_commission: SourceCommissionWorkspaceSummary,
}

// ============================================================================
// CRM Workspace Response Types (1:1 parity with src/lib/crm-types.ts)
// ============================================================================

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrmWorkspaceQuery {
    pub patient_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CrmPatientOption {
    pub id: String,
    pub name: String,
    pub phone: Option<String>,
    pub clinic_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CrmLeadSummary {
    pub id: String,
    pub clinic_id: Option<String>,
    pub patient_id: Option<String>,
    pub owner_name: Option<String>,
    pub status: String,
    pub source: Option<String>,
    pub name: String,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub campaign_name: Option<String>,
    pub next_follow_up_at: Option<String>,
    pub next_follow_up_at_iso: Option<String>,
    pub note: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CrmActivitySummary {
    pub id: String,
    pub clinic_id: Option<String>,
    pub patient_id: Option<String>,
    pub lead_id: Option<String>,
    pub actor_name: Option<String>,
    pub r#type: String,
    pub channel: Option<String>,
    pub subject: String,
    pub body: Option<String>,
    pub due_at: Option<String>,
    pub due_at_iso: Option<String>,
    pub completed_at: Option<String>,
    pub completed_at_iso: Option<String>,
    pub created_at: String,
    pub created_at_iso: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CrmWorkspace {
    pub source: &'static str,
    pub can_mutate: bool,
    pub message: Option<String>,
    pub patients: Vec<CrmPatientOption>,
    pub leads: Vec<CrmLeadSummary>,
    pub activities: Vec<CrmActivitySummary>,
}

// ============================================================================
// Settings & CRM Action Request / Response DTOs
// ============================================================================

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateOrganizationRequest {
    pub name: String,
    pub slug: String,
    pub owner_full_name: String,
    pub owner_email: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateStaffRequest {
    pub full_name: String,
    pub email: String,
    pub title: Option<String>,
    pub clinic_id: String,
    #[serde(alias = "assignmentRole")]
    pub assignment_roles: FlexibleStringList,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateStaffPasswordSetupLinkRequest {
    pub user_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateClinicRequest {
    pub name: String,
    pub organization_id: Option<String>,
    pub city: String,
    pub address: String,
    pub phone: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateClinicRequest {
    pub clinic_id: String,
    pub name: String,
    pub city: String,
    pub address: String,
    pub phone: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToggleClinicStatusRequest {
    pub clinic_id: String,
    pub active: FlexibleBool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateChairRequest {
    pub clinic_id: String,
    pub name: String,
    pub specialty: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateChairRequest {
    pub chair_id: String,
    pub clinic_id: String,
    pub name: String,
    pub specialty: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToggleChairStatusRequest {
    pub chair_id: String,
    pub clinic_id: String,
    pub active: FlexibleBool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateChainRequest {
    pub name: String,
    pub legal_name: Option<String>,
    pub brand_name: Option<String>,
    pub tax_code: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub website: Option<String>,
    pub specialty: Option<String>,
    pub owner_mode: Option<String>,
    pub owner_user_id: Option<String>,
    pub owner_full_name: Option<String>,
    pub owner_email: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateChainRequest {
    pub chain_id: String,
    pub name: String,
    pub legal_name: Option<String>,
    pub brand_name: Option<String>,
    pub tax_code: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub website: Option<String>,
    pub specialty: Option<String>,
    pub owner_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToggleChainStatusRequest {
    pub chain_id: String,
    pub active: FlexibleBool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStaffRoleRequest {
    pub user_id: String,
    pub assignment_clinic_id: Option<String>,
    #[serde(alias = "assignmentRole")]
    pub assignment_roles: FlexibleStringList,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStaffProfileRequest {
    pub user_id: String,
    pub full_name: String,
    pub phone: Option<String>,
    pub employee_code: Option<String>,
    pub title: Option<String>,
    pub department: Option<String>,
    pub contract_type: Option<String>,
    pub clinic_id: Option<String>,
    pub hire_date: Option<String>,
    pub date_of_birth: Option<String>,
    pub gender: Option<String>,
    pub base_salary: Option<FlexibleDecimal>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToggleStaffStatusRequest {
    pub user_id: String,
    pub active: FlexibleBool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateSourceCommissionPolicyRequest {
    pub source: String,
    pub name: String,
    pub owner_label: Option<String>,
    pub rate_percent: Option<FlexibleDecimal>,
    pub fixed_amount: Option<FlexibleDecimal>,
    pub monthly_budget: Option<FlexibleDecimal>,
    pub notes: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToggleSourceCommissionPolicyRequest {
    pub policy_id: String,
    pub active: FlexibleBool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSourceCommissionAccrualStatusRequest {
    pub accrual_id: String,
    pub status: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendNotificationTestRequest {
    pub channel: String,
    pub recipient: String,
    pub subject: Option<String>,
    pub body: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateCrmLeadRequest {
    pub name: String,
    pub clinic_id: Option<String>,
    pub patient_id: Option<String>,
    pub source: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub campaign_name: Option<String>,
    pub next_follow_up_at: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddCrmActivityRequest {
    pub subject: String,
    pub r#type: String,
    pub channel: Option<String>,
    pub lead_id: Option<String>,
    pub patient_id: Option<String>,
    pub due_at: Option<String>,
    pub body: Option<String>,
    pub completed: Option<FlexibleBool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCrmLeadStatusRequest {
    pub lead_id: String,
    pub status: String,
    pub lost_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvertCrmLeadToPatientRequest {
    pub lead_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionMutationResponse {
    pub ok: bool,
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub setup_email: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patient_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_count: Option<usize>,
}

impl ActionMutationResponse {
    fn id_only(id: String) -> Self {
        Self {
            ok: true,
            id,
            status: None,
            active: None,
            domain: None,
            setup_email: None,
            patient_id: None,
            created_count: None,
        }
    }
}

// ============================================================================
// Internal Scoped Helper Structs
// ============================================================================

struct ScopedClinic {
    id: String,
    organization_id: String,
}

struct ScopedUser {
    id: String,
    organization_id: String,
    email: String,
    full_name: String,
    role: AppRole,
    clinic_ids: Vec<String>,
    role_assignments: Vec<(Option<String>, AppRole)>,
}

struct ScopedCrmLead {
    id: String,
    clinic_id: Option<String>,
    patient_id: Option<String>,
    name: String,
    phone: Option<String>,
    email: Option<String>,
    source: Option<String>,
    next_follow_up_at: Option<PrimitiveDateTime>,
}

struct PasswordSetupInput<'a> {
    organization_id: &'a str,
    user_id: &'a str,
    created_by_id: Option<&'a str>,
    email: &'a str,
    full_name: &'a str,
    clinic_id: Option<&'a str>,
    app_base_url: &'a str,
    is_production: bool,
}

// ============================================================================
// GET /workspaces/settings (`getSettingsWorkspace`)
// ============================================================================

pub async fn settings_workspace(
    State(state): State<AppState>,
    auth: AuthContext,
) -> ApiResult<Json<SettingsWorkspace>> {
    auth.require_view(ViewKey::Settings)?;

    let can_manage_systems = state.config.is_super_admin_email(&auth.session.email);
    let manages_all_clinics = can_use_all_clinics(auth.session.role_context());
    let org_id = &auth.session.organization_id;
    let db = state.pool.get().await?;

    let settings_clinic_ids: Vec<String> = if manages_all_clinics {
        db.query(
            r#"SELECT "id" FROM "Clinic" WHERE "organizationId" = $1"#,
            &[org_id],
        )
        .await?
        .into_iter()
        .map(|r| r.get(0))
        .collect()
    } else {
        auth.accessible_clinic_ids.clone()
    };

    // 1. Organizations
    let org_rows = if can_manage_systems {
        db.query(
            r#"SELECT o."id", o."name", o."slug", o."primaryDomain", o."createdAt",
                      (SELECT COUNT(*) FROM "Clinic" c WHERE c."organizationId" = o."id"),
                      (SELECT COUNT(*) FROM "User" u WHERE u."organizationId" = o."id"),
                      (SELECT COUNT(*) FROM "User" u
                       WHERE u."organizationId" = o."id"
                         AND u."active" = true
                         AND (u."role" = 'OWNER'::"UserRole"
                              OR EXISTS (
                                SELECT 1 FROM "UserRoleAssignment" ura
                                WHERE ura."userId" = u."id"
                                  AND ura."active" = true
                                  AND ura."role" = 'OWNER'::"UserRole"
                              )))
               FROM "Organization" o
               ORDER BY o."createdAt" DESC"#,
            &[],
        )
        .await?
    } else {
        db.query(
            r#"SELECT o."id", o."name", o."slug", o."primaryDomain", o."createdAt",
                      (SELECT COUNT(*) FROM "Clinic" c WHERE c."organizationId" = o."id"),
                      (SELECT COUNT(*) FROM "User" u WHERE u."organizationId" = o."id"),
                      (SELECT COUNT(*) FROM "User" u
                       WHERE u."organizationId" = o."id"
                         AND u."active" = true
                         AND (u."role" = 'OWNER'::"UserRole"
                              OR EXISTS (
                                SELECT 1 FROM "UserRoleAssignment" ura
                                WHERE ura."userId" = u."id"
                                  AND ura."active" = true
                                  AND ura."role" = 'OWNER'::"UserRole"
                              )))
               FROM "Organization" o
               WHERE o."id" = $1
               ORDER BY o."createdAt" DESC"#,
            &[org_id],
        )
        .await?
    };

    let organizations: Vec<SettingsOrganizationOption> = org_rows
        .into_iter()
        .map(|r| {
            let created = r.get::<_, PrimitiveDateTime>(4).assume_utc();
            SettingsOrganizationOption {
                id: r.get(0),
                name: r.get(1),
                slug: r.get(2),
                primary_domain: r.get(3),
                clinic_count: r.get(5),
                user_count: r.get(6),
                owner_count: r.get(7),
                created_at: format_en_gb_vietnam_datetime(created),
            }
        })
        .collect();

    // 2. Chains
    let chain_rows = if manages_all_clinics {
        db.query(
            r#"SELECT ch."id", ch."ownerId", u."fullName", u."email", ch."name",
                      ch."legalName", ch."brandName", ch."taxCode", ch."phone",
                      ch."email", ch."website", ch."specialty", ch."active",
                      (SELECT COUNT(*) FROM "Clinic" c WHERE c."chainId" = ch."id")
               FROM "Chain" ch
               LEFT JOIN "User" u ON u."id" = ch."ownerId"
               WHERE ch."organizationId" = $1
               ORDER BY ch."name" ASC"#,
            &[org_id],
        )
        .await?
    } else {
        db.query(
            r#"SELECT ch."id", ch."ownerId", u."fullName", u."email", ch."name",
                      ch."legalName", ch."brandName", ch."taxCode", ch."phone",
                      ch."email", ch."website", ch."specialty", ch."active",
                      (SELECT COUNT(*) FROM "Clinic" c WHERE c."chainId" = ch."id")
               FROM "Chain" ch
               LEFT JOIN "User" u ON u."id" = ch."ownerId"
               WHERE ch."organizationId" = $1
                 AND EXISTS (
                   SELECT 1 FROM "Clinic" c2
                   WHERE c2."chainId" = ch."id" AND c2."id" = ANY($2)
                 )
               ORDER BY ch."name" ASC"#,
            &[org_id, &settings_clinic_ids],
        )
        .await?
    };

    let chains: Vec<SettingsChainOption> = chain_rows
        .into_iter()
        .map(|r| SettingsChainOption {
            id: r.get(0),
            owner_id: r.get(1),
            owner_name: r.get(2),
            owner_email: r.get(3),
            name: r.get(4),
            legal_name: r.get(5),
            brand_name: r.get(6),
            tax_code: r.get(7),
            phone: r.get(8),
            email: r.get(9),
            website: r.get(10),
            specialty: r.get(11),
            active: r.get(12),
            clinic_count: r.get(13),
        })
        .collect();

    // 3. Clinics & Chairs
    let clinic_rows = if can_manage_systems {
        db.query(
            r#"SELECT c."id", c."organizationId", o."name", c."chainId", ch."name",
                      c."name", c."city", c."address", c."phone", c."active"
               FROM "Clinic" c
               JOIN "Organization" o ON o."id" = c."organizationId"
               LEFT JOIN "Chain" ch ON ch."id" = c."chainId"
               ORDER BY c."name" ASC"#,
            &[],
        )
        .await?
    } else {
        db.query(
            r#"SELECT c."id", c."organizationId", o."name", c."chainId", ch."name",
                      c."name", c."city", c."address", c."phone", c."active"
               FROM "Clinic" c
               JOIN "Organization" o ON o."id" = c."organizationId"
               LEFT JOIN "Chain" ch ON ch."id" = c."chainId"
               WHERE c."organizationId" = $1
                 AND c."id" = ANY($2)
               ORDER BY c."name" ASC"#,
            &[org_id, &settings_clinic_ids],
        )
        .await?
    };

    let visible_clinic_ids: Vec<String> = clinic_rows.iter().map(|r| r.get(0)).collect();
    let mut chairs_by_clinic: HashMap<String, Vec<SettingsChairOption>> = HashMap::new();
    if !visible_clinic_ids.is_empty() {
        let chair_rows = db
            .query(
                r#"SELECT "id", "clinicId", "name", "specialty", "active", "operationalStatus"
                   FROM "Chair"
                   WHERE "clinicId" = ANY($1)
                   ORDER BY "name" ASC"#,
                &[&visible_clinic_ids],
            )
            .await?;
        for r in chair_rows {
            let cid: String = r.get(1);
            let op_raw: String = r.get(5);
            let op_status = if op_raw == "BUSY" { "BUSY" } else { "READY" };
            chairs_by_clinic
                .entry(cid.clone())
                .or_default()
                .push(SettingsChairOption {
                    id: r.get(0),
                    clinic_id: cid,
                    name: r.get(2),
                    specialty: r.get(3),
                    active: r.get(4),
                    operational_status: op_status,
                });
        }
    }

    let clinics: Vec<SettingsClinicOption> = clinic_rows
        .into_iter()
        .map(|r| {
            let id: String = r.get(0);
            let chairs = chairs_by_clinic.remove(&id).unwrap_or_default();
            SettingsClinicOption {
                id,
                organization_id: r.get(1),
                organization_name: r.get(2),
                chain_id: r.get(3),
                chain_name: r.get(4),
                name: r.get(5),
                city: r.get(6),
                address: r.get(7),
                phone: r.get(8),
                active: r.get(9),
                chairs,
            }
        })
        .collect();

    // 4. Staff members with profiles, memberships, role assignments, pending reset tokens
    let user_rows = if manages_all_clinics {
        db.query(
            r#"SELECT u."id", u."fullName", u."email", u."phone", u."role"::text, u."active",
                      u."mustChangePassword", u."passwordChangedAt", u."lastLoginAt",
                      sp."id", sp."employeeCode", sp."title", sp."department",
                      sp."contractType", sp."baseSalary"::text, sp."hireDate",
                      sp."dateOfBirth", sp."gender", sp."clinicId",
                      sp."avatarStorageKey", sp."avatarThumbnailStorageKey"
               FROM "User" u
               LEFT JOIN "StaffProfile" sp ON sp."userId" = u."id"
               WHERE u."organizationId" = $1
               ORDER BY u."fullName" ASC"#,
            &[org_id],
        )
        .await?
    } else {
        db.query(
            r#"SELECT u."id", u."fullName", u."email", u."phone", u."role"::text, u."active",
                      u."mustChangePassword", u."passwordChangedAt", u."lastLoginAt",
                      sp."id", sp."employeeCode", sp."title", sp."department",
                      sp."contractType", sp."baseSalary"::text, sp."hireDate",
                      sp."dateOfBirth", sp."gender", sp."clinicId",
                      sp."avatarStorageKey", sp."avatarThumbnailStorageKey"
               FROM "User" u
               LEFT JOIN "StaffProfile" sp ON sp."userId" = u."id"
               WHERE u."organizationId" = $1
                 AND EXISTS (
                   SELECT 1 FROM "UserClinic" uc
                   WHERE uc."userId" = u."id" AND uc."clinicId" = ANY($2)
                 )
               ORDER BY u."fullName" ASC"#,
            &[org_id, &settings_clinic_ids],
        )
        .await?
    };

    let staff_user_ids: Vec<String> = user_rows.iter().map(|r| r.get(0)).collect();
    let mut assignments_by_user: HashMap<String, Vec<StaffRoleAssignmentSummary>> = HashMap::new();
    let mut clinics_by_user: HashMap<String, Vec<SettingsClinicOption>> = HashMap::new();
    let mut pending_reset_users: HashSet<String> = HashSet::new();

    if !staff_user_ids.is_empty() {
        let ra_rows = db
            .query(
                r#"SELECT ura."id", ura."userId", ura."role"::text, ura."clinicId",
                          c."name", ura."active"
                   FROM "UserRoleAssignment" ura
                   LEFT JOIN "Clinic" c ON c."id" = ura."clinicId"
                   WHERE ura."userId" = ANY($1)
                     AND ura."organizationId" = $2
                   ORDER BY ura."role" ASC, ura."scopeKey" ASC"#,
                &[&staff_user_ids, org_id],
            )
            .await?;
        for r in ra_rows {
            let uid: String = r.get(1);
            let role_str: String = r.get(2);
            if let Some(role) = AppRole::from_db_str(&role_str) {
                let clinic_id: Option<String> = r.get(3);
                let scope = if clinic_id.is_some() {
                    "CLINIC"
                } else {
                    "GLOBAL"
                };
                assignments_by_user
                    .entry(uid)
                    .or_default()
                    .push(StaffRoleAssignmentSummary {
                        id: r.get(0),
                        role,
                        clinic_id,
                        clinic_name: r.get(4),
                        scope,
                        active: r.get(5),
                    });
            }
        }

        let uc_rows = db
            .query(
                r#"SELECT uc."userId", c."id", c."organizationId", o."name", c."chainId",
                          ch."name", c."name", c."city", c."address", c."phone", c."active"
                   FROM "UserClinic" uc
                   JOIN "Clinic" c ON c."id" = uc."clinicId"
                   JOIN "Organization" o ON o."id" = c."organizationId"
                   LEFT JOIN "Chain" ch ON ch."id" = c."chainId"
                   WHERE uc."userId" = ANY($1)
                   ORDER BY c."name" ASC"#,
                &[&staff_user_ids],
            )
            .await?;
        for r in uc_rows {
            let uid: String = r.get(0);
            clinics_by_user
                .entry(uid)
                .or_default()
                .push(SettingsClinicOption {
                    id: r.get(1),
                    organization_id: r.get(2),
                    organization_name: r.get(3),
                    chain_id: r.get(4),
                    chain_name: r.get(5),
                    name: r.get(6),
                    city: r.get(7),
                    address: r.get(8),
                    phone: r.get(9),
                    active: r.get(10),
                    chairs: Vec::new(),
                });
        }

        let now_p = to_utc_primitive(OffsetDateTime::now_utc());
        let reset_rows = db
            .query(
                r#"SELECT DISTINCT "userId"
                   FROM "PasswordResetToken"
                   WHERE "userId" = ANY($1)
                     AND "usedAt" IS NULL
                     AND "expiresAt" > $2"#,
                &[&staff_user_ids, &now_p],
            )
            .await?;
        for r in reset_rows {
            pending_reset_users.insert(r.get(0));
        }
    }

    let staff: Vec<StaffMemberSummary> = user_rows
        .into_iter()
        .map(|r| {
            let uid: String = r.get(0);
            let role_raw: String = r.get(4);
            let role = AppRole::from_db_str(&role_raw).unwrap_or(AppRole::FrontDesk);
            let pwd_changed: Option<OffsetDateTime> = r
                .get::<_, Option<PrimitiveDateTime>>(7)
                .map(PrimitiveDateTime::assume_utc);
            let last_login: Option<OffsetDateTime> = r
                .get::<_, Option<PrimitiveDateTime>>(8)
                .map(PrimitiveDateTime::assume_utc);
            let hire_date: Option<OffsetDateTime> = r
                .get::<_, Option<PrimitiveDateTime>>(15)
                .map(PrimitiveDateTime::assume_utc);
            let dob: Option<OffsetDateTime> = r
                .get::<_, Option<PrimitiveDateTime>>(16)
                .map(PrimitiveDateTime::assume_utc);
            let sp_clinic_id: Option<String> = r.get(18);
            let avatar_key: Option<String> = r.get(19);
            let thumb_key: Option<String> = r.get(20);
            let avatar_url = if thumb_key.is_some() || avatar_key.is_some() {
                Some(format!("/staff-avatars/{uid}?variant=thumbnail"))
            } else {
                None
            };
            let user_clinics = clinics_by_user.remove(&uid).unwrap_or_default();
            let primary_clinic_id =
                sp_clinic_id.or_else(|| user_clinics.first().map(|c| c.id.clone()));
            let role_assignments = assignments_by_user.remove(&uid).unwrap_or_default();
            let has_pending_password_setup = pending_reset_users.contains(&uid);
            let can_create_password_setup = uid != auth.session.user_id;

            StaffMemberSummary {
                id: uid,
                full_name: r.get(1),
                email: r.get(2),
                phone: r.get(3),
                role,
                role_assignments,
                active: r.get(5),
                staff_profile_id: r.get(9),
                employee_code: r.get(10),
                title: r.get(11),
                department: r.get(12),
                contract_type: r.get(13),
                base_salary: r.get(14),
                hire_date: hire_date.map(format_vi_date),
                hire_date_iso: hire_date.map(format_utc_ymd),
                date_of_birth: dob.map(format_vi_date),
                date_of_birth_iso: dob.map(format_utc_ymd),
                gender: r.get(17),
                primary_clinic_id,
                avatar_url,
                can_create_password_setup,
                must_change_password: r.get(6),
                password_changed_at: pwd_changed.map(format_en_gb_vietnam_datetime),
                has_pending_password_setup,
                clinics: user_clinics,
                last_login_at: last_login.map(format_en_gb_vietnam_datetime),
            }
        })
        .collect();

    // 5. Archived clinic summaries
    let mut archived_clinics = Vec::new();
    for clinic in clinics.iter().filter(|c| !c.active) {
        let row = db
            .query_one(
                r#"SELECT
                    (SELECT COUNT(*) FROM "Patient"
                     WHERE "clinicId" = $1 AND "organizationId" = $2),
                    (SELECT COUNT(*) FROM "Appointment" WHERE "clinicId" = $1),
                    (SELECT COUNT(*) FROM "Invoice" WHERE "clinicId" = $1),
                    (SELECT COUNT(*) FROM "Receipt"
                     WHERE "clinicId" = $1 AND "organizationId" = $2),
                    (SELECT COUNT(*) FROM "User" u
                     WHERE u."organizationId" = $2
                       AND EXISTS (
                         SELECT 1 FROM "UserClinic" uc
                         WHERE uc."userId" = u."id" AND uc."clinicId" = $1
                       )),
                    GREATEST(
                      (SELECT MAX("updatedAt") FROM "Appointment" WHERE "clinicId" = $1),
                      (SELECT MAX("updatedAt") FROM "Invoice" WHERE "clinicId" = $1),
                      (SELECT MAX("updatedAt") FROM "Receipt"
                       WHERE "clinicId" = $1 AND "organizationId" = $2)
                    )"#,
                &[&clinic.id, &clinic.organization_id],
            )
            .await?;
        let latest_dt: Option<OffsetDateTime> = row
            .get::<_, Option<PrimitiveDateTime>>(5)
            .map(PrimitiveDateTime::assume_utc);
        archived_clinics.push(ArchivedClinicSummary {
            clinic_id: clinic.id.clone(),
            organization_id: clinic.organization_id.clone(),
            organization_name: clinic.organization_name.clone(),
            name: clinic.name.clone(),
            city: clinic.city.clone(),
            patient_count: row.get(0),
            appointment_count: row.get(1),
            invoice_count: row.get(2),
            receipt_count: row.get(3),
            staff_count: row.get(4),
            latest_activity_at: latest_dt.map(format_en_gb_vietnam_datetime),
        });
    }

    // 6. Recent audit logs (limit 8)
    let audit_rows = db
        .query(
            r#"SELECT a."id", u."fullName", a."action", a."entityType", a."createdAt"
               FROM "AuditLog" a
               LEFT JOIN "User" u ON u."id" = a."actorId"
               WHERE a."organizationId" = $1
               ORDER BY a."createdAt" DESC
               LIMIT 8"#,
            &[org_id],
        )
        .await?;
    let audit_logs: Vec<AuditLogSummary> = audit_rows
        .into_iter()
        .map(|r| {
            let actor: Option<String> = r.get(1);
            let created = r.get::<_, PrimitiveDateTime>(4).assume_utc();
            AuditLogSummary {
                id: r.get(0),
                actor: actor.unwrap_or_else(|| "System".to_owned()),
                action: r.get(2),
                entity_type: r.get(3),
                created_at: format_en_gb_vietnam_datetime(created),
            }
        })
        .collect();

    // 7. Notification counts (last 7 days)
    let seven_days_ago = to_utc_primitive(OffsetDateTime::now_utc() - Duration::days(7));
    let notif_rows = db
        .query(
            r#"SELECT "status"::text, COUNT(*)
               FROM "Notification"
               WHERE "organizationId" = $1
                 AND "createdAt" >= $2
               GROUP BY "status""#,
            &[org_id, &seven_days_ago],
        )
        .await?;
    let mut recent_sent = 0i64;
    let mut recent_failed = 0i64;
    for r in notif_rows {
        let status: String = r.get(0);
        let cnt: i64 = r.get(1);
        if status == "SENT" {
            recent_sent = cnt;
        } else if status == "FAILED" {
            recent_failed = cnt;
        }
    }

    let notification_settings = NotificationSettingsSummary {
        delivery_mode: notification_delivery_mode(),
        resend_from_email: notification_from_email(),
        recent_failed,
        recent_sent,
    };

    // 8. Source commission workspace
    let policy_rows = db
        .query(
            r#"SELECT "id", "source", "name", "ownerLabel",
                      round("ratePercent" * 100)::bigint,
                      round("fixedAmount" * 100)::bigint,
                      round("monthlyBudget" * 100)::bigint,
                      "trigger", "active", "notes"
               FROM "SourceCommissionPolicy"
               WHERE "organizationId" = $1
               ORDER BY "active" DESC, "source" ASC"#,
            &[org_id],
        )
        .await?;
    let policies: Vec<SourceCommissionPolicySummary> = policy_rows
        .into_iter()
        .map(|r| SourceCommissionPolicySummary {
            id: r.get(0),
            source: r.get(1),
            name: r.get(2),
            owner_label: r.get(3),
            rate_percent: cents_to_f64(r.get::<_, i64>(4)),
            fixed_amount: cents_to_f64(r.get::<_, i64>(5)),
            monthly_budget: r.get::<_, Option<i64>>(6).map(cents_to_f64),
            trigger: r.get(7),
            active: r.get(8),
            notes: r.get(9),
        })
        .collect();

    let accrual_rows = db
        .query(
            r#"SELECT a."id", a."clinicId", c."name", a."patientId", p."fullName",
                      r."receiptNo", a."source",
                      round(a."baseAmount" * 100)::bigint,
                      round(a."commissionAmount" * 100)::bigint,
                      a."status", a."earnedAt"
               FROM "SourceCommissionAccrual" a
               JOIN "Clinic" c ON c."id" = a."clinicId"
               JOIN "Patient" p ON p."id" = a."patientId"
               JOIN "Receipt" r ON r."id" = a."receiptId"
               WHERE a."organizationId" = $1
                 AND a."clinicId" = ANY($2)
               ORDER BY a."earnedAt" DESC
               LIMIT 60"#,
            &[org_id, &auth.accessible_clinic_ids],
        )
        .await?;
    let accruals: Vec<SourceCommissionAccrualSummary> = accrual_rows
        .into_iter()
        .map(|r| {
            let earned = r.get::<_, PrimitiveDateTime>(10).assume_utc();
            SourceCommissionAccrualSummary {
                id: r.get(0),
                clinic_id: r.get(1),
                clinic_name: r.get(2),
                patient_id: r.get(3),
                patient_name: r.get(4),
                receipt_no: r.get(5),
                source: r.get(6),
                base_amount: cents_to_f64(r.get::<_, i64>(7)),
                commission_amount: cents_to_f64(r.get::<_, i64>(8)),
                status: r.get(9),
                earned_at: format_vi_date(earned),
            }
        })
        .collect();

    let can_mutate = has_any_role(auth.session.role_context(), MUTABLE_SETTINGS_ROLES);
    let message = if staff.is_empty() {
        Some("Chưa có dữ liệu trong phạm vi hiện tại.".to_owned())
    } else {
        None
    };

    Ok(Json(SettingsWorkspace {
        source: "database",
        can_mutate,
        can_manage_systems,
        message,
        chains,
        organizations,
        clinics,
        staff,
        archived_clinics,
        audit_logs,
        notification_settings,
        source_commission: SourceCommissionWorkspaceSummary { policies, accruals },
    }))
}

// ============================================================================
// 1. `createOrganizationAction` (Super-Admin ONLY)
// ============================================================================

pub async fn create_organization(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateOrganizationRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    auth.require_view(ViewKey::Settings)?;
    if !state.config.is_super_admin_email(&auth.session.email) {
        return Err(ApiError::Forbidden);
    }

    let name = require_trimmed(
        &payload.name,
        MAX_NAME_LEN,
        "Organization name is required.",
    )?;
    let slug = normalize_tenant_slug(&payload.slug);
    if !is_valid_tenant_slug(&slug) {
        return Err(ApiError::BadRequest(
            "Invalid or reserved organization slug.",
        ));
    }
    let owner_full_name = require_trimmed(
        &payload.owner_full_name,
        MAX_NAME_LEN,
        "ownerFullName is required.",
    )?;
    let owner_email = normalize_email(&payload.owner_email)?;
    let domain = format!("{slug}.{}", state.config.app_root_domain);

    let password_hash = hash_random_initial_password().await?;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let existing_email = tx
        .query_opt(
            r#"SELECT "id" FROM "User" WHERE "email" = $1"#,
            &[&owner_email],
        )
        .await?
        .is_some();
    if existing_email {
        return Err(ApiError::Conflict(
            "An account with this email already exists.",
        ));
    }

    let org_id = generate_id("org_")?;
    tx.execute(
        r#"INSERT INTO "Organization"
            ("id", "name", "legalName", "slug", "primaryDomain", "locale",
             "isDemo", "createdAt", "updatedAt")
           VALUES ($1, $2, $2, $3, $4, 'vi-VN', false, $5, $5)"#,
        &[&org_id, &name, &slug, &domain, &now_p],
    )
    .await
    .map_err(|err| map_unique_violation(err, "Organization slug or domain already exists."))?;

    let owner_id = generate_id("usr_")?;
    tx.execute(
        r#"INSERT INTO "User"
            ("id", "organizationId", "email", "fullName", "passwordHash", "role",
             "active", "operationalStatus", "mustChangePassword", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5, 'OWNER'::"UserRole",
             true, 'READY', true, $6, $6
           )"#,
        &[
            &owner_id,
            &org_id,
            &owner_email,
            &owner_full_name,
            &password_hash,
            &now_p,
        ],
    )
    .await
    .map_err(|err| map_unique_violation(err, "An account with this email already exists."))?;

    let assignment_id = generate_id("ura_")?;
    tx.execute(
        r#"INSERT INTO "UserRoleAssignment"
            ("id", "organizationId", "userId", "clinicId", "scopeKey", "role",
             "active", "createdAt", "updatedAt")
           VALUES ($1, $2, $3, NULL, 'GLOBAL', 'OWNER'::"UserRole", true, $4, $4)"#,
        &[&assignment_id, &org_id, &owner_id, &now_p],
    )
    .await?;

    let setup_delivery = create_password_setup_artifacts_tx(
        &tx,
        PasswordSetupInput {
            organization_id: &org_id,
            user_id: &owner_id,
            created_by_id: None,
            email: &owner_email,
            full_name: &owner_full_name,
            clinic_id: None,
            app_base_url: &state.config.app_base_url,
            is_production: state.config.is_production,
        },
    )
    .await?;

    seed_default_accounting_categories(&tx, &org_id, now_p).await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id: actor_id.as_deref(),
            action: "organization.created",
            entity_type: "Organization",
            entity_id: Some(&org_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "domain": domain,
                "ownerEmail": owner_email,
                "slug": slug,
            })),
        },
    )
    .await?;

    tx.commit().await?;
    drop(db);
    let delivery_status = deliver_credential_now(&state, setup_delivery).await;

    Ok((
        StatusCode::CREATED,
        Json(ActionMutationResponse {
            ok: true,
            id: org_id,
            status: Some(delivery_status.to_owned()),
            active: Some(true),
            domain: Some(domain),
            setup_email: Some(owner_email),
            patient_id: None,
            created_count: None,
        }),
    ))
}

// ============================================================================
// 2. `createStaffAction`
// ============================================================================

pub async fn create_staff(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateStaffRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    auth.require_view(ViewKey::Settings)?;
    auth.require_action(ActionKey::SettingsManage)?;

    let is_super_admin = state.config.is_super_admin_email(&auth.session.email);
    let manages_all_clinics = can_use_all_clinics(auth.session.role_context());

    let full_name = require_trimmed(&payload.full_name, MAX_NAME_LEN, "fullName is required.")?;
    let email = normalize_email(&payload.email)?;
    let title =
        normalize_optional_str(payload.title.as_deref(), MAX_NAME_LEN, "title is too long.")?;
    let clinic_id = require_trimmed(&payload.clinic_id, MAX_ID_LEN, "clinicId is required.")?;
    let roles = parse_staff_profile_roles(&payload.assignment_roles)?;

    if !can_assign_staff_roles(&auth, is_super_admin, &roles) {
        return Err(ApiError::Forbidden);
    }
    if !manages_all_clinics
        && (!auth.accessible_clinic_ids.contains(&clinic_id)
            || roles.iter().any(|r| is_org_scoped_role(*r)))
    {
        return Err(ApiError::Forbidden);
    }

    let primary_role = primary_staff_role(&roles);
    let password_hash = hash_random_initial_password().await?;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let scoped_clinic = find_scoped_clinic(&tx, &auth, is_super_admin, &clinic_id, true)
        .await?
        .ok_or(ApiError::NotFound)?;

    if scoped_clinic.organization_id != auth.session.organization_id && !is_super_admin {
        return Err(ApiError::Forbidden);
    }
    let target_org_id = scoped_clinic.organization_id;

    let existing = tx
        .query_opt(r#"SELECT "id" FROM "User" WHERE "email" = $1"#, &[&email])
        .await?
        .is_some();
    if existing {
        return Err(ApiError::Conflict(
            "An account with this email already exists.",
        ));
    }

    let user_id = generate_id("usr_")?;
    let primary_role_str = primary_role.as_str();
    tx.execute(
        r#"INSERT INTO "User"
            ("id", "organizationId", "email", "fullName", "passwordHash", "role",
             "active", "operationalStatus", "mustChangePassword", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5, $6::text::"UserRole",
             true, 'READY', true, $7, $7
           )"#,
        &[
            &user_id,
            &target_org_id,
            &email,
            &full_name,
            &password_hash,
            &primary_role_str,
            &now_p,
        ],
    )
    .await
    .map_err(|err| map_unique_violation(err, "An account with this email already exists."))?;

    tx.execute(
        r#"INSERT INTO "UserClinic" ("userId", "clinicId")
           VALUES ($1, $2)
           ON CONFLICT DO NOTHING"#,
        &[&user_id, &clinic_id],
    )
    .await?;

    for assignment_role in &roles {
        let ra_id = generate_id("ura_")?;
        let scoped_cid: Option<&str> = if is_org_scoped_role(*assignment_role) {
            None
        } else {
            Some(clinic_id.as_str())
        };
        let scope_key = scoped_cid.unwrap_or("GLOBAL");
        let r_str = assignment_role.as_str();
        tx.execute(
            r#"INSERT INTO "UserRoleAssignment"
                ("id", "organizationId", "userId", "clinicId", "scopeKey", "role",
                 "active", "createdAt", "updatedAt")
               VALUES ($1, $2, $3, $4, $5, $6::text::"UserRole", true, $7, $7)
               ON CONFLICT ("userId", "role", "scopeKey") DO NOTHING"#,
            &[
                &ra_id,
                &target_org_id,
                &user_id,
                &scoped_cid,
                &scope_key,
                &r_str,
                &now_p,
            ],
        )
        .await?;
    }

    let profile_id = generate_id("sp_")?;
    let employee_code = default_employee_code(&user_id);
    let resolved_title = title.unwrap_or_else(|| role_label(primary_role).to_owned());
    tx.execute(
        r#"INSERT INTO "StaffProfile"
            ("id", "organizationId", "userId", "clinicId", "employeeCode",
             "title", "department", "contractType", "active", "createdAt", "updatedAt")
           VALUES ($1, $2, $3, $4, $5, $6, 'Clinic operations', 'FULL_TIME', true, $7, $7)"#,
        &[
            &profile_id,
            &target_org_id,
            &user_id,
            &clinic_id,
            &employee_code,
            &resolved_title,
            &now_p,
        ],
    )
    .await?;

    let setup_delivery = create_password_setup_artifacts_tx(
        &tx,
        PasswordSetupInput {
            organization_id: &target_org_id,
            user_id: &user_id,
            created_by_id: actor_id.as_deref(),
            email: &email,
            full_name: &full_name,
            clinic_id: Some(clinic_id.as_str()),
            app_base_url: &state.config.app_base_url,
            is_production: state.config.is_production,
        },
    )
    .await?;

    let role_names: Vec<&str> = roles.iter().map(|r| r.as_str()).collect();
    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &target_org_id,
            actor_id: actor_id.as_deref(),
            action: "staff.created",
            entity_type: "User",
            entity_id: Some(&user_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "email": email,
                "derivedRole": primary_role_str,
                "assignmentRoles": role_names,
                "clinicId": clinic_id,
                "createdFromOrganizationId": auth.session.organization_id,
            })),
        },
    )
    .await?;

    tx.commit().await?;
    drop(db);
    let delivery_status = deliver_credential_now(&state, setup_delivery).await;

    Ok((
        StatusCode::CREATED,
        Json(ActionMutationResponse {
            ok: true,
            id: user_id,
            status: Some(delivery_status.to_owned()),
            active: Some(true),
            domain: None,
            setup_email: Some(email),
            patient_id: None,
            created_count: None,
        }),
    ))
}

// ============================================================================
// 3. `createStaffPasswordSetupLinkAction`
// ============================================================================

pub async fn create_staff_password_setup_link(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateStaffPasswordSetupLinkRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    auth.require_view(ViewKey::Settings)?;
    auth.require_action(ActionKey::SettingsManage)?;

    let user_id = require_trimmed(&payload.user_id, MAX_ID_LEN, "userId is required.")?;
    if user_id == auth.session.user_id {
        return Err(ApiError::BadRequest(
            "You cannot create a password setup link for your own account.",
        ));
    }

    let is_super_admin = state.config.is_super_admin_email(&auth.session.email);
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let target = find_scoped_user(&tx, &auth, &user_id)
        .await?
        .ok_or(ApiError::NotFound)?;

    assert_can_manage_staff_target(&auth, is_super_admin, &target)?;

    let clinic_id = target
        .clinic_ids
        .first()
        .cloned()
        .or_else(|| auth.session.active_clinic_id.clone())
        .or_else(|| auth.accessible_clinic_ids.first().cloned());

    let setup_delivery = create_password_setup_artifacts_tx(
        &tx,
        PasswordSetupInput {
            organization_id: org_id,
            user_id: &target.id,
            created_by_id: actor_id.as_deref(),
            email: &target.email,
            full_name: &target.full_name,
            clinic_id: clinic_id.as_deref(),
            app_base_url: &state.config.app_base_url,
            is_production: state.config.is_production,
        },
    )
    .await?;

    // An existing password keeps working until the new one is set, so an email
    // that never arrives cannot lock the person out.

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: actor_id.as_deref(),
            action: "staff.password_setup_link_created",
            entity_type: "User",
            entity_id: Some(&target.id),
            ip_address: client_ip.as_deref(),
            metadata: None,
        },
    )
    .await?;

    tx.commit().await?;
    drop(db);
    let delivery_status = deliver_credential_now(&state, setup_delivery).await;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse {
            ok: true,
            id: target.id,
            status: Some(delivery_status.to_owned()),
            active: None,
            domain: None,
            setup_email: Some(target.email),
            patient_id: None,
            created_count: None,
        }),
    ))
}

// ============================================================================
// 4. `createClinicAction`
// ============================================================================

pub async fn create_clinic(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateClinicRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    require_manage_clinics(&auth)?;

    let name = require_trimmed(&payload.name, MAX_NAME_LEN, "Clinic name is required.")?;
    let city = require_trimmed(&payload.city, MAX_NAME_LEN, "Clinic city is required.")?;
    let address = require_trimmed(
        &payload.address,
        MAX_TEXT_LEN,
        "Clinic address is required.",
    )?;
    let phone = normalize_optional_str(
        payload.phone.as_deref(),
        MAX_PHONE_LEN,
        "phone is too long.",
    )?;
    let org_input = normalize_optional_str(
        payload.organization_id.as_deref(),
        MAX_ID_LEN,
        "organizationId is too long.",
    )?;

    let is_super_admin = state.config.is_super_admin_email(&auth.session.email);
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let target_org_id = if is_super_admin {
        let candidate = org_input.unwrap_or_else(|| auth.session.organization_id.clone());
        let exists = tx
            .query_opt(
                r#"SELECT "id" FROM "Organization" WHERE "id" = $1"#,
                &[&candidate],
            )
            .await?
            .is_some();
        if !exists {
            return Err(ApiError::NotFound);
        }
        candidate
    } else {
        auth.session.organization_id.clone()
    };

    let clinic_id = generate_id("clinic_")?;
    tx.execute(
        r#"INSERT INTO "Clinic"
            ("id", "organizationId", "chainId", "name", "city", "address", "phone",
             "active", "createdAt", "updatedAt")
           VALUES ($1, $2, NULL, $3, $4, $5, $6, true, $7, $7)"#,
        &[
            &clinic_id,
            &target_org_id,
            &name,
            &city,
            &address,
            &phone,
            &now_p,
        ],
    )
    .await
    .map_err(|err| map_unique_violation(err, "A clinic with this name already exists."))?;

    if target_org_id == auth.session.organization_id
        && let Some(ref uid) = actor_id
    {
        tx.execute(
            r#"INSERT INTO "UserClinic" ("userId", "clinicId")
               VALUES ($1, $2)
               ON CONFLICT DO NOTHING"#,
            &[uid, &clinic_id],
        )
        .await?;
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &target_org_id,
            actor_id: actor_id.as_deref(),
            action: "clinic.created",
            entity_type: "Clinic",
            entity_id: Some(&clinic_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "name": name, "city": city })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(ActionMutationResponse::id_only(clinic_id)),
    ))
}

// ============================================================================
// 5. `updateClinicAction`
// ============================================================================

pub async fn update_clinic(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateClinicRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    require_manage_clinics(&auth)?;

    let clinic_id = require_trimmed(&payload.clinic_id, MAX_ID_LEN, "clinicId is required.")?;
    let name = require_trimmed(&payload.name, MAX_NAME_LEN, "Clinic name is required.")?;
    let city = require_trimmed(&payload.city, MAX_NAME_LEN, "Clinic city is required.")?;
    let address = require_trimmed(
        &payload.address,
        MAX_TEXT_LEN,
        "Clinic address is required.",
    )?;
    let phone = normalize_optional_str(
        payload.phone.as_deref(),
        MAX_PHONE_LEN,
        "phone is too long.",
    )?;

    let is_super_admin = state.config.is_super_admin_email(&auth.session.email);
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let scoped = find_scoped_clinic(&tx, &auth, is_super_admin, &clinic_id, false)
        .await?
        .ok_or(ApiError::NotFound)?;

    tx.execute(
        r#"UPDATE "Clinic"
           SET "chainId" = NULL,
               "name" = $1,
               "city" = $2,
               "address" = $3,
               "phone" = $4,
               "updatedAt" = $5
           WHERE "id" = $6
             AND "organizationId" = $7"#,
        &[
            &name,
            &city,
            &address,
            &phone,
            &now_p,
            &scoped.id,
            &scoped.organization_id,
        ],
    )
    .await
    .map_err(|err| map_unique_violation(err, "A clinic with this name already exists."))?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &scoped.organization_id,
            actor_id: actor_id.as_deref(),
            action: "clinic.updated",
            entity_type: "Clinic",
            entity_id: Some(&scoped.id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "name": name, "city": city })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse::id_only(scoped.id)),
    ))
}

// ============================================================================
// 6. `toggleClinicStatusAction`
// ============================================================================

pub async fn toggle_clinic_status(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<ToggleClinicStatusRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    require_manage_clinics(&auth)?;

    let clinic_id = require_trimmed(&payload.clinic_id, MAX_ID_LEN, "clinicId is required.")?;
    let active = parse_flexible_bool(&payload.active);
    let is_super_admin = state.config.is_super_admin_email(&auth.session.email);
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let scoped = find_scoped_clinic(&tx, &auth, is_super_admin, &clinic_id, false)
        .await?
        .ok_or(ApiError::NotFound)?;

    tx.execute(
        r#"UPDATE "Clinic"
           SET "active" = $1, "updatedAt" = $2
           WHERE "id" = $3 AND "organizationId" = $4"#,
        &[&active, &now_p, &scoped.id, &scoped.organization_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &scoped.organization_id,
            actor_id: actor_id.as_deref(),
            action: if active {
                "clinic.activated"
            } else {
                "clinic.deactivated"
            },
            entity_type: "Clinic",
            entity_id: Some(&scoped.id),
            ip_address: client_ip.as_deref(),
            metadata: None,
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse {
            ok: true,
            id: scoped.id,
            status: None,
            active: Some(active),
            domain: None,
            setup_email: None,
            patient_id: None,
            created_count: None,
        }),
    ))
}

// ============================================================================
// 7. `createChairAction`
// ============================================================================

pub async fn create_chair(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateChairRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    require_manage_clinics(&auth)?;

    let clinic_id = require_trimmed(&payload.clinic_id, MAX_ID_LEN, "clinicId is required.")?;
    let name = require_trimmed(&payload.name, MAX_NAME_LEN, "Chair name is required.")?;
    let specialty = normalize_optional_str(
        payload.specialty.as_deref(),
        MAX_NAME_LEN,
        "specialty is too long.",
    )?;

    let is_super_admin = state.config.is_super_admin_email(&auth.session.email);
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let scoped = find_scoped_clinic(&tx, &auth, is_super_admin, &clinic_id, false)
        .await?
        .ok_or(ApiError::NotFound)?;

    let chair_id = generate_id("chair_")?;
    tx.execute(
        r#"INSERT INTO "Chair"
            ("id", "clinicId", "name", "specialty", "active", "operationalStatus")
           VALUES ($1, $2, $3, $4, true, 'READY')"#,
        &[&chair_id, &scoped.id, &name, &specialty],
    )
    .await
    .map_err(|err| map_unique_violation(err, "A chair with this name already exists in clinic."))?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &scoped.organization_id,
            actor_id: actor_id.as_deref(),
            action: "chair.created",
            entity_type: "Chair",
            entity_id: Some(&chair_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "clinicId": scoped.id,
                "name": name,
                "specialty": specialty,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(ActionMutationResponse::id_only(chair_id)),
    ))
}

// ============================================================================
// 8. `updateChairAction`
// ============================================================================

pub async fn update_chair(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateChairRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    require_manage_clinics(&auth)?;

    let chair_id = require_trimmed(&payload.chair_id, MAX_ID_LEN, "chairId is required.")?;
    let clinic_id = require_trimmed(&payload.clinic_id, MAX_ID_LEN, "clinicId is required.")?;
    let name = require_trimmed(&payload.name, MAX_NAME_LEN, "Chair name is required.")?;
    let specialty = normalize_optional_str(
        payload.specialty.as_deref(),
        MAX_NAME_LEN,
        "specialty is too long.",
    )?;

    let is_super_admin = state.config.is_super_admin_email(&auth.session.email);
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let scoped = find_scoped_clinic(&tx, &auth, is_super_admin, &clinic_id, false)
        .await?
        .ok_or(ApiError::NotFound)?;

    let updated = tx
        .query_opt(
            r#"UPDATE "Chair"
               SET "name" = $1, "specialty" = $2
               WHERE "id" = $3 AND "clinicId" = $4
               RETURNING "id""#,
            &[&name, &specialty, &chair_id, &scoped.id],
        )
        .await
        .map_err(|err| {
            map_unique_violation(err, "A chair with this name already exists in clinic.")
        })?;
    if updated.is_none() {
        return Err(ApiError::NotFound);
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &scoped.organization_id,
            actor_id: actor_id.as_deref(),
            action: "chair.updated",
            entity_type: "Chair",
            entity_id: Some(&chair_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "clinicId": scoped.id,
                "name": name,
                "specialty": specialty,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse::id_only(chair_id)),
    ))
}

// ============================================================================
// 9. `toggleChairStatusAction`
// ============================================================================

pub async fn toggle_chair_status(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<ToggleChairStatusRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    require_manage_clinics(&auth)?;

    let chair_id = require_trimmed(&payload.chair_id, MAX_ID_LEN, "chairId is required.")?;
    let clinic_id = require_trimmed(&payload.clinic_id, MAX_ID_LEN, "clinicId is required.")?;
    let active = parse_flexible_bool(&payload.active);

    let is_super_admin = state.config.is_super_admin_email(&auth.session.email);
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let scoped = find_scoped_clinic(&tx, &auth, is_super_admin, &clinic_id, false)
        .await?
        .ok_or(ApiError::NotFound)?;

    let updated = tx
        .query_opt(
            r#"UPDATE "Chair"
               SET "active" = $1,
                   "operationalStatus" = 'READY',
                   "operationalStatusUpdatedAt" = $2
               WHERE "id" = $3 AND "clinicId" = $4
               RETURNING "id""#,
            &[&active, &now_p, &chair_id, &scoped.id],
        )
        .await?;
    if updated.is_none() {
        return Err(ApiError::NotFound);
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &scoped.organization_id,
            actor_id: actor_id.as_deref(),
            action: if active {
                "chair.activated"
            } else {
                "chair.deactivated"
            },
            entity_type: "Chair",
            entity_id: Some(&chair_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "clinicId": scoped.id })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse {
            ok: true,
            id: chair_id,
            status: None,
            active: Some(active),
            domain: None,
            setup_email: None,
            patient_id: None,
            created_count: None,
        }),
    ))
}

// ============================================================================
// 10. `createChainAction`
// ============================================================================

pub async fn create_chain(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateChainRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    require_manage_clinics(&auth)?;

    let name = require_trimmed(&payload.name, MAX_NAME_LEN, "Chain name is required.")?;
    let legal_name = normalize_optional_str(
        payload.legal_name.as_deref(),
        MAX_NAME_LEN,
        "legalName is too long.",
    )?;
    let brand_name = normalize_optional_str(
        payload.brand_name.as_deref(),
        MAX_NAME_LEN,
        "brandName is too long.",
    )?;
    let tax_code = normalize_optional_str(payload.tax_code.as_deref(), 64, "taxCode is too long.")?;
    let phone = normalize_optional_str(
        payload.phone.as_deref(),
        MAX_PHONE_LEN,
        "phone is too long.",
    )?;
    let email = normalize_optional_str(
        payload.email.as_deref(),
        MAX_EMAIL_LEN,
        "email is too long.",
    )?;
    let website = normalize_optional_str(
        payload.website.as_deref(),
        MAX_TEXT_LEN,
        "website is too long.",
    )?;
    let specialty =
        normalize_optional_str(payload.specialty.as_deref(), 64, "specialty is too long.")?
            .unwrap_or_else(|| "DENTAL".to_owned());
    let owner_mode =
        normalize_optional_str(payload.owner_mode.as_deref(), 32, "ownerMode is invalid.")?
            .unwrap_or_else(|| "none".to_owned());
    let owner_user_id = normalize_optional_str(
        payload.owner_user_id.as_deref(),
        MAX_ID_LEN,
        "ownerUserId is too long.",
    )?;
    let owner_full_name = normalize_optional_str(
        payload.owner_full_name.as_deref(),
        MAX_NAME_LEN,
        "ownerFullName is too long.",
    )?;
    let owner_email = match payload.owner_email.as_deref().map(str::trim) {
        Some(raw) if !raw.is_empty() => Some(normalize_email(raw)?),
        _ => None,
    };

    let is_super_admin = state.config.is_super_admin_email(&auth.session.email);
    let new_owner_hash = if owner_mode == "new" {
        if !can_assign_staff_roles(&auth, is_super_admin, &[AppRole::AreaManager]) {
            return Err(ApiError::Forbidden);
        }
        if owner_full_name.is_none() || owner_email.is_none() {
            return Err(ApiError::BadRequest(
                "ownerFullName and ownerEmail are required when creating a new chain owner.",
            ));
        }
        Some(hash_random_initial_password().await?)
    } else {
        None
    };

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let mut resolved_owner_id: Option<String> = None;
    let mut setup_email_out: Option<String> = None;
    let mut setup_delivery: Option<CredentialDelivery> = None;

    if owner_mode == "existing"
        && let Some(ref candidate_id) = owner_user_id
    {
        let valid_owner = find_chain_owner_candidate(&tx, org_id, candidate_id).await?;
        if valid_owner.is_none() {
            return Err(ApiError::BadRequest("Invalid chain owner user."));
        }
        resolved_owner_id = valid_owner;
    } else if owner_mode == "new"
        && let (Some(full_name), Some(o_email), Some(pwd_hash)) =
            (&owner_full_name, &owner_email, &new_owner_hash)
    {
        let exists = tx
            .query_opt(r#"SELECT "id" FROM "User" WHERE "email" = $1"#, &[o_email])
            .await?
            .is_some();
        if exists {
            return Err(ApiError::Conflict(
                "An account with this email already exists.",
            ));
        }

        let new_uid = generate_id("usr_")?;
        tx.execute(
            r#"INSERT INTO "User"
                ("id", "organizationId", "email", "fullName", "passwordHash", "role",
                 "active", "operationalStatus", "mustChangePassword", "createdAt", "updatedAt")
               VALUES (
                 $1, $2, $3, $4, $5, 'AREA_MANAGER'::"UserRole",
                 true, 'READY', true, $6, $6
               )"#,
            &[&new_uid, org_id, o_email, full_name, pwd_hash, &now_p],
        )
        .await
        .map_err(|err| map_unique_violation(err, "An account with this email already exists."))?;

        let ra_id = generate_id("ura_")?;
        tx.execute(
            r#"INSERT INTO "UserRoleAssignment"
                ("id", "organizationId", "userId", "clinicId", "scopeKey", "role",
                 "active", "createdAt", "updatedAt")
               VALUES ($1, $2, $3, NULL, 'GLOBAL', 'AREA_MANAGER'::"UserRole", true, $4, $4)"#,
            &[&ra_id, org_id, &new_uid, &now_p],
        )
        .await?;

        let clinic_for_notif = auth
            .session
            .active_clinic_id
            .as_deref()
            .or_else(|| auth.accessible_clinic_ids.first().map(String::as_str));

        let delivery = create_password_setup_artifacts_tx(
            &tx,
            PasswordSetupInput {
                organization_id: org_id,
                user_id: &new_uid,
                created_by_id: actor_id.as_deref(),
                email: o_email,
                full_name,
                clinic_id: clinic_for_notif,
                app_base_url: &state.config.app_base_url,
                is_production: state.config.is_production,
            },
        )
        .await?;

        setup_delivery = Some(delivery);
        resolved_owner_id = Some(new_uid);
        setup_email_out = Some(o_email.clone());
    }

    let chain_id = generate_id("chain_")?;
    tx.execute(
        r#"INSERT INTO "Chain"
            ("id", "organizationId", "ownerId", "name", "legalName", "brandName",
             "taxCode", "phone", "email", "website", "specialty", "active",
             "createdAt", "updatedAt")
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, true, $12, $12)"#,
        &[
            &chain_id,
            org_id,
            &resolved_owner_id,
            &name,
            &legal_name,
            &brand_name,
            &tax_code,
            &phone,
            &email,
            &website,
            &specialty,
            &now_p,
        ],
    )
    .await
    .map_err(|err| map_unique_violation(err, "A chain with this name already exists."))?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: actor_id.as_deref(),
            action: "chain.created",
            entity_type: "Chain",
            entity_id: Some(&chain_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "name": name,
                "specialty": specialty,
                "ownerId": resolved_owner_id,
            })),
        },
    )
    .await?;

    tx.commit().await?;
    drop(db);
    let delivery_status = match setup_delivery {
        Some(delivery) => Some(deliver_credential_now(&state, delivery).await.to_owned()),
        None => None,
    };

    Ok((
        StatusCode::CREATED,
        Json(ActionMutationResponse {
            ok: true,
            id: chain_id,
            status: delivery_status,
            active: Some(true),
            domain: None,
            setup_email: setup_email_out,
            patient_id: None,
            created_count: None,
        }),
    ))
}

// ============================================================================
// 11. `updateChainAction`
// ============================================================================

pub async fn update_chain(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateChainRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    require_manage_clinics(&auth)?;

    let chain_id = require_trimmed(&payload.chain_id, MAX_ID_LEN, "chainId is required.")?;
    let name = require_trimmed(&payload.name, MAX_NAME_LEN, "Chain name is required.")?;
    let legal_name = normalize_optional_str(
        payload.legal_name.as_deref(),
        MAX_NAME_LEN,
        "legalName is too long.",
    )?;
    let brand_name = normalize_optional_str(
        payload.brand_name.as_deref(),
        MAX_NAME_LEN,
        "brandName is too long.",
    )?;
    let tax_code = normalize_optional_str(payload.tax_code.as_deref(), 64, "taxCode is too long.")?;
    let phone = normalize_optional_str(
        payload.phone.as_deref(),
        MAX_PHONE_LEN,
        "phone is too long.",
    )?;
    let email = normalize_optional_str(
        payload.email.as_deref(),
        MAX_EMAIL_LEN,
        "email is too long.",
    )?;
    let website = normalize_optional_str(
        payload.website.as_deref(),
        MAX_TEXT_LEN,
        "website is too long.",
    )?;
    let specialty =
        normalize_optional_str(payload.specialty.as_deref(), 64, "specialty is too long.")?
            .unwrap_or_else(|| "DENTAL".to_owned());
    let owner_id_input = normalize_optional_str(
        payload.owner_id.as_deref(),
        MAX_ID_LEN,
        "ownerId is too long.",
    )?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let exists = tx
        .query_opt(
            r#"SELECT "id" FROM "Chain" WHERE "id" = $1 AND "organizationId" = $2"#,
            &[&chain_id, org_id],
        )
        .await?
        .is_some();
    if !exists {
        return Err(ApiError::NotFound);
    }

    let resolved_owner_id = if let Some(ref oid) = owner_id_input {
        let valid = find_chain_owner_candidate(&tx, org_id, oid).await?;
        if valid.is_none() {
            return Err(ApiError::BadRequest("Invalid chain owner user."));
        }
        valid
    } else {
        None
    };

    tx.execute(
        r#"UPDATE "Chain"
           SET "ownerId" = $1, "name" = $2, "legalName" = $3, "brandName" = $4,
               "taxCode" = $5, "phone" = $6, "email" = $7, "website" = $8,
               "specialty" = $9, "updatedAt" = $10
           WHERE "id" = $11 AND "organizationId" = $12"#,
        &[
            &resolved_owner_id,
            &name,
            &legal_name,
            &brand_name,
            &tax_code,
            &phone,
            &email,
            &website,
            &specialty,
            &now_p,
            &chain_id,
            org_id,
        ],
    )
    .await
    .map_err(|err| map_unique_violation(err, "A chain with this name already exists."))?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: actor_id.as_deref(),
            action: "chain.updated",
            entity_type: "Chain",
            entity_id: Some(&chain_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "name": name,
                "specialty": specialty,
                "ownerId": resolved_owner_id,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse::id_only(chain_id)),
    ))
}

// ============================================================================
// 12. `toggleChainStatusAction`
// ============================================================================

pub async fn toggle_chain_status(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<ToggleChainStatusRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    require_manage_clinics(&auth)?;

    let chain_id = require_trimmed(&payload.chain_id, MAX_ID_LEN, "chainId is required.")?;
    let active = parse_flexible_bool(&payload.active);
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let updated = tx
        .query_opt(
            r#"UPDATE "Chain"
               SET "active" = $1, "updatedAt" = $2
               WHERE "id" = $3 AND "organizationId" = $4
               RETURNING "id""#,
            &[&active, &now_p, &chain_id, org_id],
        )
        .await?;
    if updated.is_none() {
        return Err(ApiError::NotFound);
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: actor_id.as_deref(),
            action: if active {
                "chain.activated"
            } else {
                "chain.deactivated"
            },
            entity_type: "Chain",
            entity_id: Some(&chain_id),
            ip_address: client_ip.as_deref(),
            metadata: None,
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse {
            ok: true,
            id: chain_id,
            status: None,
            active: Some(active),
            domain: None,
            setup_email: None,
            patient_id: None,
            created_count: None,
        }),
    ))
}

// ============================================================================
// 13. `updateStaffRoleAction`
// ============================================================================

pub async fn update_staff_role(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateStaffRoleRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    auth.require_view(ViewKey::Settings)?;
    auth.require_action(ActionKey::SettingsManage)?;

    let user_id = require_trimmed(&payload.user_id, MAX_ID_LEN, "userId is required.")?;
    let roles = parse_staff_profile_roles(&payload.assignment_roles)?;
    let assignment_clinic_id = normalize_optional_str(
        payload.assignment_clinic_id.as_deref(),
        MAX_ID_LEN,
        "assignmentClinicId is too long.",
    )?;

    let is_super_admin = state.config.is_super_admin_email(&auth.session.email);
    let manages_all_clinics = can_use_all_clinics(auth.session.role_context());

    if !can_assign_staff_roles(&auth, is_super_admin, &roles) {
        return Err(ApiError::Forbidden);
    }
    if !manages_all_clinics && roles.iter().any(|r| is_org_scoped_role(*r)) {
        return Err(ApiError::Forbidden);
    }

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    lock_resources_ordered(&tx, &[("org_owners", org_id), ("user_roles", &user_id)]).await?;

    let target = find_scoped_user(&tx, &auth, &user_id)
        .await?
        .ok_or(ApiError::NotFound)?;

    assert_can_manage_staff_target(&auth, is_super_admin, &target)?;

    if user_has_role(&target, AppRole::Owner) && !roles.contains(&AppRole::Owner) {
        assert_another_active_owner(&tx, &target.organization_id, &target.id).await?;
    }

    let has_clinic_scoped_roles = roles.iter().any(|r| !is_org_scoped_role(*r));
    let resolved_clinic_id = assignment_clinic_id
        .or_else(|| target.clinic_ids.first().cloned())
        .or_else(|| auth.session.active_clinic_id.clone())
        .or_else(|| auth.accessible_clinic_ids.first().cloned());

    if has_clinic_scoped_roles {
        let Some(ref cid) = resolved_clinic_id else {
            return Err(ApiError::BadRequest(
                "A clinic assignment is required for clinic-scoped roles.",
            ));
        };
        let scoped_clinic = find_scoped_clinic(&tx, &auth, is_super_admin, cid, true).await?;
        match scoped_clinic {
            Some(c) if c.organization_id == target.organization_id => {}
            _ => return Err(ApiError::NotFound),
        }
    }

    let preserved_roles: Vec<AppRole> = if manages_all_clinics {
        Vec::new()
    } else {
        target
            .role_assignments
            .iter()
            .filter(|(cid, _)| {
                cid.as_ref()
                    .is_none_or(|id| !auth.accessible_clinic_ids.contains(id))
            })
            .map(|(_, role)| *role)
            .filter(|role| *role != AppRole::Patient)
            .collect()
    };

    let mut combined_roles = preserved_roles;
    combined_roles.extend_from_slice(&roles);
    let derived_role = primary_staff_role(&combined_roles);
    let derived_role_str = derived_role.as_str();

    tx.execute(
        r#"UPDATE "User"
           SET "role" = $1::text::"UserRole", "updatedAt" = $2
           WHERE "id" = $3 AND "organizationId" = $4"#,
        &[
            &derived_role_str,
            &now_p,
            &target.id,
            &target.organization_id,
        ],
    )
    .await?;

    if manages_all_clinics {
        tx.execute(
            r#"DELETE FROM "UserRoleAssignment"
               WHERE "userId" = $1 AND "organizationId" = $2"#,
            &[&target.id, &target.organization_id],
        )
        .await?;
    } else {
        tx.execute(
            r#"DELETE FROM "UserRoleAssignment"
               WHERE "userId" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)"#,
            &[
                &target.id,
                &target.organization_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?;
    }

    for assignment_role in &roles {
        let ra_id = generate_id("ura_")?;
        let scoped_cid = if is_org_scoped_role(*assignment_role) {
            None
        } else {
            resolved_clinic_id.as_deref()
        };
        let scope_key = scoped_cid.unwrap_or("GLOBAL");
        let r_str = assignment_role.as_str();
        tx.execute(
            r#"INSERT INTO "UserRoleAssignment"
                ("id", "organizationId", "userId", "clinicId", "scopeKey", "role",
                 "active", "createdAt", "updatedAt")
               VALUES ($1, $2, $3, $4, $5, $6::text::"UserRole", true, $7, $7)
               ON CONFLICT ("userId", "role", "scopeKey") DO NOTHING"#,
            &[
                &ra_id,
                &target.organization_id,
                &target.id,
                &scoped_cid,
                &scope_key,
                &r_str,
                &now_p,
            ],
        )
        .await?;
    }

    if manages_all_clinics {
        tx.execute(
            r#"DELETE FROM "UserClinic" WHERE "userId" = $1"#,
            &[&target.id],
        )
        .await?;
    } else {
        tx.execute(
            r#"DELETE FROM "UserClinic"
               WHERE "userId" = $1 AND "clinicId" = ANY($2)"#,
            &[&target.id, &auth.accessible_clinic_ids],
        )
        .await?;
    }

    if has_clinic_scoped_roles && let Some(ref cid) = resolved_clinic_id {
        tx.execute(
            r#"INSERT INTO "UserClinic" ("userId", "clinicId")
               VALUES ($1, $2)
               ON CONFLICT DO NOTHING"#,
            &[&target.id, cid],
        )
        .await?;

        if manages_all_clinics {
            tx.execute(
                r#"UPDATE "StaffProfile"
                   SET "clinicId" = $1, "updatedAt" = $2
                   WHERE "userId" = $3 AND "organizationId" = $4"#,
                &[cid, &now_p, &target.id, &target.organization_id],
            )
            .await?;
        } else {
            tx.execute(
                r#"UPDATE "StaffProfile"
                   SET "clinicId" = $1, "updatedAt" = $2
                   WHERE "userId" = $3
                     AND "organizationId" = $4
                     AND "clinicId" = ANY($5)"#,
                &[
                    cid,
                    &now_p,
                    &target.id,
                    &target.organization_id,
                    &auth.accessible_clinic_ids,
                ],
            )
            .await?;
        }
    }

    let role_names: Vec<&str> = roles.iter().map(|r| r.as_str()).collect();
    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: actor_id.as_deref(),
            action: "staff.role_updated",
            entity_type: "User",
            entity_id: Some(&target.id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "derivedRole": derived_role_str,
                "assignmentRoles": role_names,
                "assignmentClinicId": resolved_clinic_id,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse {
            ok: true,
            id: target.id,
            status: Some(derived_role_str.to_owned()),
            active: None,
            domain: None,
            setup_email: None,
            patient_id: None,
            created_count: None,
        }),
    ))
}

// ============================================================================
// 14. `updateStaffProfileAction`
// ============================================================================

pub async fn update_staff_profile(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    submission: Submission<UpdateStaffProfileRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    auth.require_view(ViewKey::Settings)?;
    auth.require_action(ActionKey::SettingsManage)?;
    let Submission {
        data: payload,
        mut files,
    } = submission;
    if files.len() > 1 {
        return Err(ApiError::BadRequest("Choose one profile photo."));
    }
    let avatar = files.pop();
    if let Some(ref file) = avatar {
        file.require_image(MAX_AVATAR_BYTES)?;
    }

    let user_id = require_trimmed(&payload.user_id, MAX_ID_LEN, "userId is required.")?;
    let full_name = require_trimmed(&payload.full_name, MAX_NAME_LEN, "fullName is required.")?;
    let phone = normalize_optional_str(
        payload.phone.as_deref(),
        MAX_PHONE_LEN,
        "phone is too long.",
    )?;
    let employee_code_in = normalize_optional_str(
        payload.employee_code.as_deref(),
        64,
        "employeeCode is too long.",
    )?;
    let title =
        normalize_optional_str(payload.title.as_deref(), MAX_NAME_LEN, "title is too long.")?;
    let department = normalize_optional_str(
        payload.department.as_deref(),
        MAX_NAME_LEN,
        "department is too long.",
    )?;
    let contract_type = normalize_optional_str(
        payload.contract_type.as_deref(),
        64,
        "contractType is too long.",
    )?
    .unwrap_or_else(|| "FULL_TIME".to_owned());
    let clinic_id = normalize_optional_str(
        payload.clinic_id.as_deref(),
        MAX_ID_LEN,
        "clinicId is too long.",
    )?;
    let gender = normalize_optional_str(payload.gender.as_deref(), 32, "gender is too long.")?;
    let hire_date = parse_optional_vietnam_date(payload.hire_date.as_deref())?;
    let date_of_birth = parse_optional_vietnam_date(payload.date_of_birth.as_deref())?;
    let base_salary = parse_optional_decimal(payload.base_salary.as_ref())?;

    let is_super_admin = state.config.is_super_admin_email(&auth.session.email);
    let manages_all_clinics = can_use_all_clinics(auth.session.role_context());

    if let Some(ref cid) = clinic_id
        && !manages_all_clinics
        && !auth.accessible_clinic_ids.contains(cid)
    {
        return Err(ApiError::Forbidden);
    }

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    if let Some(ref cid) = clinic_id {
        let scoped = find_scoped_clinic(&tx, &auth, is_super_admin, cid, true).await?;
        if scoped.is_none() {
            return Err(ApiError::BadRequest(
                "Selected clinic is inactive or unavailable.",
            ));
        }
    }

    let user_row = if manages_all_clinics {
        tx.query_opt(
            r#"SELECT u."id", sp."employeeCode", round(sp."baseSalary" * 100)::bigint
               FROM "User" u
               LEFT JOIN "StaffProfile" sp ON sp."userId" = u."id"
               WHERE u."id" = $1 AND u."organizationId" = $2"#,
            &[&user_id, org_id],
        )
        .await?
    } else {
        tx.query_opt(
            r#"SELECT u."id", sp."employeeCode", round(sp."baseSalary" * 100)::bigint
               FROM "User" u
               LEFT JOIN "StaffProfile" sp ON sp."userId" = u."id"
               WHERE u."id" = $1
                 AND u."organizationId" = $2
                 AND EXISTS (
                   SELECT 1 FROM "UserClinic" uc
                   WHERE uc."userId" = u."id" AND uc."clinicId" = ANY($3)
                 )"#,
            &[&user_id, org_id, &auth.accessible_clinic_ids],
        )
        .await?
    }
    .ok_or(ApiError::NotFound)?;

    if user_id != auth.session.user_id {
        let target = find_scoped_user(&tx, &auth, &user_id)
            .await?
            .ok_or(ApiError::NotFound)?;
        assert_can_edit_staff_profile(&auth, is_super_admin, &target)?;
    } else if !effective_roles(auth.session.role_context()).contains(&AppRole::Owner) {
        // The form always submits the salary, so compare instead of refusing it.
        let current: Option<i64> = user_row.get(2);
        let submitted = base_salary
            .as_deref()
            .and_then(|value| value.parse::<f64>().ok())
            .map(|value| (value * 100.0).round() as i64);
        if current.unwrap_or(0) != submitted.unwrap_or(0) {
            return Err(ApiError::Forbidden);
        }
    }

    let existing_code: Option<String> = user_row.get(1);
    let employee_code = employee_code_in
        .or(existing_code)
        .unwrap_or_else(|| default_employee_code(&user_id));

    tx.execute(
        r#"UPDATE "User"
           SET "fullName" = $1, "phone" = $2, "updatedAt" = $3
           WHERE "id" = $4 AND "organizationId" = $5"#,
        &[&full_name, &phone, &now_p, &user_id, org_id],
    )
    .await?;

    let new_profile_id = generate_id("sp_")?;
    let hire_p = hire_date.map(to_utc_primitive);
    let dob_p = date_of_birth.map(to_utc_primitive);

    tx.execute(
        r#"INSERT INTO "StaffProfile"
            ("id", "organizationId", "userId", "clinicId", "employeeCode",
             "title", "department", "contractType", "baseSalary",
             "hireDate", "dateOfBirth", "gender", "active", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5,
             $6, $7, $8, $9::text::numeric,
             $10, $11, $12, true, $13, $13
           )
           ON CONFLICT ("userId")
           DO UPDATE SET
             "clinicId" = EXCLUDED."clinicId",
             "employeeCode" = EXCLUDED."employeeCode",
             "title" = EXCLUDED."title",
             "department" = EXCLUDED."department",
             "contractType" = EXCLUDED."contractType",
             "baseSalary" = EXCLUDED."baseSalary",
             "hireDate" = EXCLUDED."hireDate",
             "dateOfBirth" = EXCLUDED."dateOfBirth",
             "gender" = EXCLUDED."gender",
             "updatedAt" = EXCLUDED."updatedAt""#,
        &[
            &new_profile_id,
            org_id,
            &user_id,
            &clinic_id,
            &employee_code,
            &title,
            &department,
            &contract_type,
            &base_salary,
            &hire_p,
            &dob_p,
            &gender,
            &now_p,
        ],
    )
    .await
    .map_err(|err| {
        map_unique_violation(
            err,
            "Employee code is already used by another staff member.",
        )
    })?;

    let mut stored = match avatar {
        Some(file) => {
            ensure_uploads_allowed(&tx, &auth).await?;
            let root = storage_root(&state)?;
            let stored = StoredFile::write(&root, "staff-profile", org_id, &user_id, file).await?;
            tx.execute(
                r#"UPDATE "StaffProfile"
                   SET "avatarFileName" = $1, "avatarMimeType" = $2, "avatarSizeBytes" = $3,
                       "avatarStorageProvider" = 'local', "avatarStorageKey" = $4,
                       "avatarThumbnailMimeType" = NULL, "avatarThumbnailStorageKey" = NULL
                   WHERE "userId" = $5 AND "organizationId" = $6"#,
                &[
                    &stored.file_name,
                    &stored.mime_type,
                    &stored.size_bytes,
                    &stored.storage_key,
                    &user_id,
                    org_id,
                ],
            )
            .await?;
            Some(stored)
        }
        None => None,
    };

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: actor_id.as_deref(),
            action: "staff.profile_updated",
            entity_type: "User",
            entity_id: Some(&user_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "employeeCode": employee_code,
                "avatarUploaded": stored.is_some(),
            })),
        },
    )
    .await?;

    if let Some(ref mut file) = stored {
        file.keep();
    }
    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse::id_only(user_id)),
    ))
}

// ============================================================================
// 15. `toggleStaffStatusAction`
// ============================================================================

pub async fn toggle_staff_status(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<ToggleStaffStatusRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    auth.require_view(ViewKey::Settings)?;
    auth.require_action(ActionKey::SettingsManage)?;

    let user_id = require_trimmed(&payload.user_id, MAX_ID_LEN, "userId is required.")?;
    if user_id == auth.session.user_id {
        return Err(ApiError::BadRequest(
            "You cannot change the active status of your own account.",
        ));
    }

    let active = parse_flexible_bool(&payload.active);
    let is_super_admin = state.config.is_super_admin_email(&auth.session.email);
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    lock_resources_ordered(&tx, &[("org_owners", org_id), ("user_status", &user_id)]).await?;

    let target = find_scoped_user(&tx, &auth, &user_id)
        .await?
        .ok_or(ApiError::NotFound)?;

    assert_can_manage_staff_target(&auth, is_super_admin, &target)?;

    if !active && user_has_role(&target, AppRole::Owner) {
        assert_another_active_owner(&tx, &target.organization_id, &target.id).await?;
    }

    tx.execute(
        r#"UPDATE "User"
           SET "active" = $1, "updatedAt" = $2
           WHERE "id" = $3 AND "organizationId" = $4"#,
        &[&active, &now_p, &target.id, &target.organization_id],
    )
    .await?;

    if !active {
        tx.execute(
            r#"DELETE FROM "Session" WHERE "userId" = $1"#,
            &[&target.id],
        )
        .await?;
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: actor_id.as_deref(),
            action: if active {
                "staff.activated"
            } else {
                "staff.deactivated"
            },
            entity_type: "User",
            entity_id: Some(&target.id),
            ip_address: client_ip.as_deref(),
            metadata: None,
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse {
            ok: true,
            id: target.id,
            status: None,
            active: Some(active),
            domain: None,
            setup_email: None,
            patient_id: None,
            created_count: None,
        }),
    ))
}

// ============================================================================
// 16. `createSourceCommissionPolicyAction`
// ============================================================================

pub async fn create_source_commission_policy(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateSourceCommissionPolicyRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    auth.require_view(ViewKey::Settings)?;
    auth.require_action(ActionKey::SettingsManage)?;

    let source = require_trimmed(&payload.source, 64, "source is required.")?.to_uppercase();
    let name = require_trimmed(&payload.name, MAX_NAME_LEN, "name is required.")?;
    let owner_label = normalize_optional_str(
        payload.owner_label.as_deref(),
        MAX_NAME_LEN,
        "ownerLabel is too long.",
    )?;
    let rate_percent =
        parse_optional_decimal(payload.rate_percent.as_ref())?.unwrap_or_else(|| "0".to_owned());
    let fixed_amount =
        parse_optional_decimal(payload.fixed_amount.as_ref())?.unwrap_or_else(|| "0".to_owned());
    let monthly_budget = parse_optional_decimal(payload.monthly_budget.as_ref())?;
    let notes =
        normalize_optional_str(payload.notes.as_deref(), MAX_NOTE_LEN, "notes is too long.")?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let new_id = generate_id("scp_")?;
    let row = tx
        .query_one(
            r#"INSERT INTO "SourceCommissionPolicy"
                ("id", "organizationId", "source", "name", "ownerLabel",
                 "ratePercent", "fixedAmount", "monthlyBudget", "trigger",
                 "active", "notes", "createdAt", "updatedAt")
               VALUES (
                 $1, $2, $3, $4, $5,
                 $6::text::numeric, $7::text::numeric, $8::text::numeric, 'COLLECTION_RECEIVED',
                 true, $9, $10, $10
               )
               ON CONFLICT ("organizationId", "source")
               DO UPDATE SET
                 "name" = EXCLUDED."name",
                 "ownerLabel" = EXCLUDED."ownerLabel",
                 "ratePercent" = EXCLUDED."ratePercent",
                 "fixedAmount" = EXCLUDED."fixedAmount",
                 "monthlyBudget" = EXCLUDED."monthlyBudget",
                 "notes" = EXCLUDED."notes",
                 "active" = true,
                 "updatedAt" = EXCLUDED."updatedAt"
               RETURNING "id""#,
            &[
                &new_id,
                org_id,
                &source,
                &name,
                &owner_label,
                &rate_percent,
                &fixed_amount,
                &monthly_budget,
                &notes,
                &now_p,
            ],
        )
        .await?;
    let policy_id: String = row.get(0);

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: actor_id.as_deref(),
            action: "source_commission_policy.upserted",
            entity_type: "SourceCommissionPolicy",
            entity_id: Some(&policy_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "source": source,
                "ratePercent": rate_percent,
                "fixedAmount": fixed_amount,
                "monthlyBudget": monthly_budget,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse::id_only(policy_id)),
    ))
}

// ============================================================================
// 17. `toggleSourceCommissionPolicyAction`
// ============================================================================

pub async fn toggle_source_commission_policy(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<ToggleSourceCommissionPolicyRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    auth.require_view(ViewKey::Settings)?;
    auth.require_action(ActionKey::SettingsManage)?;

    let policy_id = require_trimmed(&payload.policy_id, MAX_ID_LEN, "policyId is required.")?;
    let active = parse_flexible_bool(&payload.active);
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let updated = tx
        .query_opt(
            r#"UPDATE "SourceCommissionPolicy"
               SET "active" = $1, "updatedAt" = $2
               WHERE "id" = $3 AND "organizationId" = $4
               RETURNING "id""#,
            &[&active, &now_p, &policy_id, org_id],
        )
        .await?;
    if updated.is_none() {
        return Err(ApiError::NotFound);
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: actor_id.as_deref(),
            action: if active {
                "source_commission_policy.activated"
            } else {
                "source_commission_policy.deactivated"
            },
            entity_type: "SourceCommissionPolicy",
            entity_id: Some(&policy_id),
            ip_address: client_ip.as_deref(),
            metadata: None,
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse {
            ok: true,
            id: policy_id,
            status: None,
            active: Some(active),
            domain: None,
            setup_email: None,
            patient_id: None,
            created_count: None,
        }),
    ))
}

// ============================================================================
// 18. `generateSourceCommissionAccrualsAction`
// ============================================================================

pub async fn generate_source_commission_accruals(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    auth.require_view(ViewKey::Settings)?;
    auth.require_action(ActionKey::SettingsManage)?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::Serializable)
        .start()
        .await?;

    lock_resources_ordered(&tx, &[("source_commission", org_id)]).await?;

    let policy_rows = tx
        .query(
            r#"SELECT "id", "source",
                      round("ratePercent" * 100)::bigint,
                      round("fixedAmount" * 100)::bigint
               FROM "SourceCommissionPolicy"
               WHERE "organizationId" = $1
                 AND "active" = true"#,
            &[org_id],
        )
        .await?;

    if policy_rows.is_empty() {
        tx.commit().await?;
        return Ok((
            StatusCode::OK,
            Json(ActionMutationResponse {
                ok: true,
                id: "batch".to_owned(),
                status: None,
                active: None,
                domain: None,
                setup_email: None,
                patient_id: None,
                created_count: Some(0),
            }),
        ));
    }

    struct PolicyEntry {
        id: String,
        rate_percent: f64,
        fixed_amount: f64,
    }
    let mut policy_by_source: HashMap<String, PolicyEntry> = HashMap::new();
    let mut active_sources: Vec<String> = Vec::new();
    for r in policy_rows {
        let src: String = r.get(1);
        active_sources.push(src.clone());
        policy_by_source.insert(
            src,
            PolicyEntry {
                id: r.get(0),
                rate_percent: cents_to_f64(r.get::<_, i64>(2)),
                fixed_amount: cents_to_f64(r.get::<_, i64>(3)),
            },
        );
    }

    let receipt_rows = tx
        .query(
            r#"SELECT r."id", r."clinicId", r."patientId", r."receivedAt",
                      round(r."allocatedAmount" * 100)::bigint, p."leadSource"
               FROM "Receipt" r
               JOIN "Patient" p ON p."id" = r."patientId"
               JOIN "SourceCommissionPolicy" scp
                 ON scp."organizationId" = r."organizationId"
                AND scp."source" = p."leadSource"
                AND scp."active" = true
               WHERE r."organizationId" = $1
                 AND r."clinicId" = ANY($2)
                 AND p."leadSource" = ANY($3)
                 AND NOT EXISTS (
                   SELECT 1 FROM "SourceCommissionAccrual" sca
                   WHERE sca."receiptId" = r."id" AND sca."policyId" = scp."id"
                 )
               ORDER BY r."receivedAt" ASC, r."id" ASC
               LIMIT 1000"#,
            &[org_id, &auth.accessible_clinic_ids, &active_sources],
        )
        .await?;

    let receipt_ids: Vec<String> = receipt_rows.iter().map(|r| r.get(0)).collect();
    let (refunded_by_receipt, gross_bases) =
        load_receipt_refund_ledger(&tx, org_id, &receipt_ids).await?;

    let mut created = 0usize;
    for r in receipt_rows {
        let receipt_id: String = r.get(0);
        let clinic_id: String = r.get(1);
        let patient_id: String = r.get(2);
        let received_at: PrimitiveDateTime = r.get(3);
        let allocated_cents: i64 = r.get(4);
        let source: String = r.get(5);

        let Some(policy) = policy_by_source.get(&source) else {
            continue;
        };

        let gross_cents = gross_bases
            .get(&receipt_id)
            .copied()
            .unwrap_or(allocated_cents);
        let refunded_cents = refunded_by_receipt.get(&receipt_id).copied().unwrap_or(0);
        let base_amount = cents_to_f64((gross_cents - refunded_cents).max(0));
        let commission_amount =
            receipt_commission(base_amount, policy.rate_percent, policy.fixed_amount);
        if commission_amount <= 0.0 {
            continue;
        }

        let new_id = generate_id("sca_")?;
        let base_str = format_decimal_2(base_amount);
        let rate_str = format_decimal_2(policy.rate_percent);
        let fixed_str = format_decimal_2(policy.fixed_amount);
        let comm_str = format_decimal_2(commission_amount);

        let accrual_row = tx
            .query_one(
                r#"INSERT INTO "SourceCommissionAccrual"
                    ("id", "organizationId", "clinicId", "patientId", "receiptId",
                     "policyId", "source", "baseAmount", "ratePercent", "fixedAmount",
                     "commissionAmount", "status", "earnedAt", "createdAt", "updatedAt")
                   VALUES (
                     $1, $2, $3, $4, $5,
                     $6, $7, $8::text::numeric, $9::text::numeric, $10::text::numeric,
                     $11::text::numeric, 'EARNED', $12, $13, $13
                   )
                   ON CONFLICT ("receiptId", "policyId")
                   DO UPDATE SET "updatedAt" = EXCLUDED."updatedAt"
                   RETURNING "id""#,
                &[
                    &new_id,
                    org_id,
                    &clinic_id,
                    &patient_id,
                    &receipt_id,
                    &policy.id,
                    &source,
                    &base_str,
                    &rate_str,
                    &fixed_str,
                    &comm_str,
                    &received_at,
                    &now_p,
                ],
            )
            .await?;
        let accrual_id: String = accrual_row.get(0);

        write_audit_log(
            &tx,
            AuditLogEntry {
                organization_id: org_id,
                actor_id: actor_id.as_deref(),
                action: "source_commission.accrued",
                entity_type: "SourceCommissionAccrual",
                entity_id: Some(&accrual_id),
                ip_address: client_ip.as_deref(),
                metadata: Some(json!({
                    "commissionBasisLedgerVersion": 1,
                    "commissionBasisSnapshots": [{
                        "accrualId": accrual_id,
                        "receiptId": receipt_id,
                        "grossBase": cents_to_f64(gross_cents),
                    }],
                })),
            },
        )
        .await?;

        created += 1;
        if created >= 1000 {
            break;
        }
    }

    if created > 0 {
        write_audit_log(
            &tx,
            AuditLogEntry {
                organization_id: org_id,
                actor_id: actor_id.as_deref(),
                action: "source_commission.generated",
                entity_type: "SourceCommissionAccrual",
                entity_id: Some("batch"),
                ip_address: client_ip.as_deref(),
                metadata: Some(json!({ "created": created })),
            },
        )
        .await?;
    }

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse {
            ok: true,
            id: "batch".to_owned(),
            status: None,
            active: None,
            domain: None,
            setup_email: None,
            patient_id: None,
            created_count: Some(created),
        }),
    ))
}

// ============================================================================
// 19. `updateSourceCommissionAccrualStatusAction`
// ============================================================================

pub async fn update_source_commission_accrual_status(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateSourceCommissionAccrualStatusRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    auth.require_view(ViewKey::Settings)?;
    auth.require_action(ActionKey::SettingsManage)?;

    let accrual_id = require_trimmed(&payload.accrual_id, MAX_ID_LEN, "accrualId is required.")?;
    let next_status = match payload.status.trim() {
        "APPROVED" => "APPROVED",
        "PAID" => "PAID",
        "VOID" => "VOID",
        _ => {
            return Err(ApiError::BadRequest(
                "status must be APPROVED, PAID, or VOID.",
            ));
        }
    };

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());
    let paid_at: Option<PrimitiveDateTime> = if next_status == "PAID" {
        Some(now_p)
    } else {
        None
    };

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let required_prior: Option<&str> = match next_status {
        "APPROVED" => Some("EARNED"),
        "PAID" => Some("APPROVED"),
        _ => None,
    };

    let updated = if let Some(prior) = required_prior {
        tx.query_opt(
            r#"UPDATE "SourceCommissionAccrual"
               SET "status" = $1, "paidAt" = $2, "updatedAt" = $3
               WHERE "id" = $4
                 AND "organizationId" = $5
                 AND "clinicId" = ANY($6)
                 AND "status" = $7
               RETURNING "id""#,
            &[
                &next_status,
                &paid_at,
                &now_p,
                &accrual_id,
                org_id,
                &auth.accessible_clinic_ids,
                &prior,
            ],
        )
        .await?
    } else {
        tx.query_opt(
            r#"UPDATE "SourceCommissionAccrual"
               SET "status" = $1, "paidAt" = $2, "updatedAt" = $3
               WHERE "id" = $4
                 AND "organizationId" = $5
                 AND "clinicId" = ANY($6)
               RETURNING "id""#,
            &[
                &next_status,
                &paid_at,
                &now_p,
                &accrual_id,
                org_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?
    };

    if updated.is_none() {
        return Err(ApiError::Conflict(
            "Commission accrual not found or transition is not allowed.",
        ));
    }

    let action = match next_status {
        "PAID" => "source_commission_accrual.paid",
        "VOID" => "source_commission_accrual.voided",
        _ => "source_commission_accrual.approved",
    };

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: actor_id.as_deref(),
            action,
            entity_type: "SourceCommissionAccrual",
            entity_id: Some(&accrual_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "status": next_status })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse {
            ok: true,
            id: accrual_id,
            status: Some(next_status.to_owned()),
            active: None,
            domain: None,
            setup_email: None,
            patient_id: None,
            created_count: None,
        }),
    ))
}

// ============================================================================
// 20. `sendNotificationTestAction`
// ============================================================================

pub async fn send_notification_test(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<SendNotificationTestRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    auth.require_view(ViewKey::Settings)?;
    auth.require_action(ActionKey::SettingsManage)?;

    let channel_upper = payload.channel.trim().to_uppercase();
    let channel = TEST_NOTIFICATION_CHANNELS
        .iter()
        .copied()
        .find(|c| *c == channel_upper)
        .ok_or(ApiError::BadRequest("channel must be EMAIL, SMS, or ZALO."))?;
    let recipient = require_trimmed(&payload.recipient, MAX_EMAIL_LEN, "recipient is required.")?;
    let subject = normalize_optional_str(
        payload.subject.as_deref(),
        MAX_NAME_LEN,
        "subject is too long.",
    )?
    .unwrap_or_else(|| "Codexdentist notification test".to_owned());
    let body = normalize_optional_str(payload.body.as_deref(), MAX_NOTE_LEN, "body is too long.")?
        .unwrap_or_else(|| "This is a safe delivery test from Codexdentist settings.".to_owned());

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());
    let delivery_mode = notification_delivery_mode();

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let notif_id = generate_id("notif_")?;
    let metadata = json!({ "source": "settings_test", "mode": delivery_mode });
    tx.execute(
        r#"INSERT INTO "Notification"
            ("id", "organizationId", "clinicId", "userId", "channel", "status",
             "templateKey", "recipient", "subject", "body", "sentAt", "metadata",
             "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5::text::"NotificationChannel", 'SENT'::"NotificationStatus",
             'SETTINGS_TEST', $6, $7, $8, $9, $10, $9, $9
           )"#,
        &[
            &notif_id,
            org_id,
            &auth.session.active_clinic_id,
            &actor_id,
            &channel,
            &recipient,
            &subject,
            &body,
            &now_p,
            &metadata,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: actor_id.as_deref(),
            action: "notification.test_sent",
            entity_type: "Notification",
            entity_id: Some(&notif_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "channel": channel,
                "recipient": recipient,
                "mode": delivery_mode,
                "result": "sent",
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(ActionMutationResponse {
            ok: true,
            id: notif_id,
            status: Some("SENT".to_owned()),
            active: None,
            domain: None,
            setup_email: None,
            patient_id: None,
            created_count: None,
        }),
    ))
}

// ============================================================================
// GET /workspaces/crm (`getCrmWorkspace`)
// ============================================================================

pub async fn crm_workspace(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<CrmWorkspaceQuery>,
) -> ApiResult<Json<CrmWorkspace>> {
    auth.require_view(ViewKey::Crm)?;

    let patient_filter = normalize_optional_str(
        query.patient_id.as_deref(),
        MAX_ID_LEN,
        "patientId is too long.",
    )?;
    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let db = state.pool.get().await?;

    let patient_rows = if let Some(ref pid) = patient_filter {
        db.query(
            r#"SELECT "id", "fullName", "phone", "clinicId"
               FROM "Patient"
               WHERE "organizationId" = $1
                 AND "clinicId" = ANY($2)
                 AND "id" = $3
               ORDER BY "fullName" ASC"#,
            &[org_id, clinic_ids, pid],
        )
        .await?
    } else {
        db.query(
            r#"SELECT "id", "fullName", "phone", "clinicId"
               FROM "Patient"
               WHERE "organizationId" = $1
                 AND "clinicId" = ANY($2)
               ORDER BY "fullName" ASC"#,
            &[org_id, clinic_ids],
        )
        .await?
    };

    let patients: Vec<CrmPatientOption> = patient_rows
        .into_iter()
        .map(|r| CrmPatientOption {
            id: r.get(0),
            name: r.get(1),
            phone: Some(r.get::<_, String>(2)),
            clinic_id: r.get(3),
        })
        .collect();

    let lead_rows = if let Some(ref pid) = patient_filter {
        db.query(
            r#"SELECT l."id", l."clinicId", l."patientId", u."fullName", l."status"::text,
                      l."source", l."name", l."phone", l."email", l."campaignName",
                      l."nextFollowUpAt", l."note", l."createdAt"
               FROM "CrmLead" l
               LEFT JOIN "User" u ON u."id" = l."ownerId"
               WHERE l."organizationId" = $1
                 AND (l."clinicId" IS NULL OR l."clinicId" = ANY($2))
                 AND l."patientId" = $3
               ORDER BY l."updatedAt" DESC
               LIMIT 120"#,
            &[org_id, clinic_ids, pid],
        )
        .await?
    } else {
        db.query(
            r#"SELECT l."id", l."clinicId", l."patientId", u."fullName", l."status"::text,
                      l."source", l."name", l."phone", l."email", l."campaignName",
                      l."nextFollowUpAt", l."note", l."createdAt"
               FROM "CrmLead" l
               LEFT JOIN "User" u ON u."id" = l."ownerId"
               WHERE l."organizationId" = $1
                 AND (l."clinicId" IS NULL OR l."clinicId" = ANY($2))
               ORDER BY l."updatedAt" DESC
               LIMIT 120"#,
            &[org_id, clinic_ids],
        )
        .await?
    };

    let leads: Vec<CrmLeadSummary> = lead_rows
        .into_iter()
        .map(|r| {
            let next_follow_up: Option<OffsetDateTime> = r
                .get::<_, Option<PrimitiveDateTime>>(10)
                .map(PrimitiveDateTime::assume_utc);
            let created = r.get::<_, PrimitiveDateTime>(12).assume_utc();
            CrmLeadSummary {
                id: r.get(0),
                clinic_id: r.get(1),
                patient_id: r.get(2),
                owner_name: r.get(3),
                status: r.get(4),
                source: r.get(5),
                name: r.get(6),
                phone: r.get(7),
                email: r.get(8),
                campaign_name: r.get(9),
                next_follow_up_at: next_follow_up.map(format_vi_datetime),
                next_follow_up_at_iso: next_follow_up.map(format_iso_utc),
                note: r.get(11),
                created_at: format_vi_datetime(created),
            }
        })
        .collect();

    let activity_rows = if let Some(ref pid) = patient_filter {
        db.query(
            r#"SELECT a."id", a."clinicId", a."patientId", a."leadId", u."fullName",
                      a."type"::text, a."channel"::text, a."subject", a."body",
                      a."dueAt", a."completedAt", a."createdAt"
               FROM "CrmActivity" a
               LEFT JOIN "User" u ON u."id" = a."actorId"
               WHERE a."organizationId" = $1
                 AND (a."clinicId" IS NULL OR a."clinicId" = ANY($2))
                 AND a."patientId" = $3
               ORDER BY a."createdAt" DESC
               LIMIT 150"#,
            &[org_id, clinic_ids, pid],
        )
        .await?
    } else {
        db.query(
            r#"SELECT a."id", a."clinicId", a."patientId", a."leadId", u."fullName",
                      a."type"::text, a."channel"::text, a."subject", a."body",
                      a."dueAt", a."completedAt", a."createdAt"
               FROM "CrmActivity" a
               LEFT JOIN "User" u ON u."id" = a."actorId"
               WHERE a."organizationId" = $1
                 AND (a."clinicId" IS NULL OR a."clinicId" = ANY($2))
               ORDER BY a."createdAt" DESC
               LIMIT 150"#,
            &[org_id, clinic_ids],
        )
        .await?
    };

    let activities: Vec<CrmActivitySummary> = activity_rows
        .into_iter()
        .map(|r| {
            let due_at: Option<OffsetDateTime> = r
                .get::<_, Option<PrimitiveDateTime>>(9)
                .map(PrimitiveDateTime::assume_utc);
            let completed_at: Option<OffsetDateTime> = r
                .get::<_, Option<PrimitiveDateTime>>(10)
                .map(PrimitiveDateTime::assume_utc);
            let created = r.get::<_, PrimitiveDateTime>(11).assume_utc();
            CrmActivitySummary {
                id: r.get(0),
                clinic_id: r.get(1),
                patient_id: r.get(2),
                lead_id: r.get(3),
                actor_name: r.get(4),
                r#type: r.get(5),
                channel: r.get(6),
                subject: r.get(7),
                body: r.get(8),
                due_at: due_at.map(format_vi_datetime),
                due_at_iso: due_at.map(format_iso_utc),
                completed_at: completed_at.map(format_vi_datetime),
                completed_at_iso: completed_at.map(format_iso_utc),
                created_at: format_vi_datetime(created),
                created_at_iso: format_iso_utc(created),
            }
        })
        .collect();

    Ok(Json(CrmWorkspace {
        source: "database",
        can_mutate: has_any_role(auth.session.role_context(), MUTABLE_CRM_ROLES),
        message: None,
        patients,
        leads,
        activities,
    }))
}

// ============================================================================
// 21. `createCrmLeadAction`
// ============================================================================

pub async fn create_crm_lead(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateCrmLeadRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    require_crm_write(&auth)?;

    let name = require_trimmed(&payload.name, MAX_NAME_LEN, "Lead name is required.")?;
    let resolved_clinic = normalize_crm_clinic_id(payload.clinic_id.as_deref(), &auth)?;
    let patient_id = normalize_optional_str(
        payload.patient_id.as_deref(),
        MAX_ID_LEN,
        "patientId is too long.",
    )?;
    let next_follow_up_at = parse_optional_vietnam_date(payload.next_follow_up_at.as_deref())?;
    let source_in = normalize_optional_str(payload.source.as_deref(), 64, "source is too long.")?;
    let phone_in = normalize_optional_str(
        payload.phone.as_deref(),
        MAX_PHONE_LEN,
        "phone is too long.",
    )?;
    let email_in = normalize_optional_str(
        payload.email.as_deref(),
        MAX_EMAIL_LEN,
        "email is too long.",
    )?;
    let campaign_name = normalize_optional_str(
        payload.campaign_name.as_deref(),
        MAX_NAME_LEN,
        "campaignName is too long.",
    )?;
    let note = normalize_optional_str(payload.note.as_deref(), MAX_NOTE_LEN, "note is too long.")?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let (lead_clinic_id, linked_patient_id, final_name, final_phone, final_email, final_source) =
        if let Some(ref pid) = patient_id {
            let prow = tx
                .query_opt(
                    r#"SELECT "id", "clinicId", "fullName", "phone", "email", "leadSource"
                       FROM "Patient"
                       WHERE "id" = $1
                         AND "organizationId" = $2
                         AND "clinicId" = ANY($3)"#,
                    &[pid, org_id, &auth.accessible_clinic_ids],
                )
                .await?
                .ok_or(ApiError::NotFound)?;
            let p_id: String = prow.get(0);
            let p_cid: String = prow.get(1);
            let p_name: String = prow.get(2);
            let p_phone: String = prow.get(3);
            let p_email: Option<String> = prow.get(4);
            let p_source: String = prow.get(5);
            (
                Some(p_cid),
                Some(p_id),
                p_name,
                Some(p_phone),
                p_email.or(email_in),
                source_in.or(Some(p_source)),
            )
        } else {
            (resolved_clinic, None, name, phone_in, email_in, source_in)
        };

    let lead_id = generate_id("lead_")?;
    let follow_up_p = next_follow_up_at.map(to_utc_primitive);

    tx.execute(
        r#"INSERT INTO "CrmLead"
            ("id", "organizationId", "clinicId", "patientId", "ownerId", "status",
             "source", "name", "phone", "email", "campaignName", "nextFollowUpAt",
             "note", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5, 'NEW'::"LeadStatus",
             $6, $7, $8, $9, $10, $11,
             $12, $13, $13
           )"#,
        &[
            &lead_id,
            org_id,
            &lead_clinic_id,
            &linked_patient_id,
            &actor_id,
            &final_source,
            &final_name,
            &final_phone,
            &final_email,
            &campaign_name,
            &follow_up_p,
            &note,
            &now_p,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: actor_id.as_deref(),
            action: "crm_lead.created",
            entity_type: "CrmLead",
            entity_id: Some(&lead_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "clinicId": lead_clinic_id,
                "patientId": linked_patient_id,
                "source": final_source,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(ActionMutationResponse {
            ok: true,
            id: lead_id,
            status: Some("NEW".to_owned()),
            active: None,
            domain: None,
            setup_email: None,
            patient_id: linked_patient_id,
            created_count: None,
        }),
    ))
}

// ============================================================================
// 22. `addCrmActivityAction`
// ============================================================================

pub async fn add_crm_activity(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<AddCrmActivityRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    require_crm_write(&auth)?;

    let subject = require_trimmed(&payload.subject, MAX_NAME_LEN, "subject is required.")?;
    let activity_type = CRM_ACTIVITY_TYPES
        .iter()
        .copied()
        .find(|t| *t == payload.r#type.trim())
        .ok_or(ApiError::BadRequest("Invalid CRM activity type."))?;
    let channel: Option<&str> = match payload.channel.as_deref().map(str::trim) {
        Some(raw) if !raw.is_empty() => NOTIFICATION_CHANNELS.iter().copied().find(|c| *c == raw),
        _ => None,
    };
    let lead_id_in = normalize_optional_str(
        payload.lead_id.as_deref(),
        MAX_ID_LEN,
        "leadId is too long.",
    )?;
    let patient_id_in = normalize_optional_str(
        payload.patient_id.as_deref(),
        MAX_ID_LEN,
        "patientId is too long.",
    )?;
    let due_at = parse_optional_vietnam_date(payload.due_at.as_deref())?;
    let body = normalize_optional_str(payload.body.as_deref(), MAX_NOTE_LEN, "body is too long.")?;
    let completed = payload.completed.as_ref().is_some_and(parse_flexible_bool);

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let scoped_lead = if let Some(ref lid) = lead_id_in {
        Some(
            find_scoped_crm_lead(&tx, &auth, lid)
                .await?
                .ok_or(ApiError::NotFound)?,
        )
    } else {
        None
    };

    let scoped_patient: Option<(String, String)> = if let Some(ref pid) = patient_id_in {
        let row = tx
            .query_opt(
                r#"SELECT "id", "clinicId"
                   FROM "Patient"
                   WHERE "id" = $1
                     AND "organizationId" = $2
                     AND "clinicId" = ANY($3)"#,
                &[pid, org_id, &auth.accessible_clinic_ids],
            )
            .await?
            .ok_or(ApiError::NotFound)?;
        Some((row.get(0), row.get(1)))
    } else {
        None
    };

    let resolved_clinic_id = scoped_patient
        .as_ref()
        .map(|(_, cid)| cid.clone())
        .or_else(|| scoped_lead.as_ref().and_then(|l| l.clinic_id.clone()))
        .or_else(|| auth.session.active_clinic_id.clone());
    let resolved_patient_id = scoped_patient
        .as_ref()
        .map(|(pid, _)| pid.clone())
        .or_else(|| scoped_lead.as_ref().and_then(|l| l.patient_id.clone()));
    let resolved_lead_id = scoped_lead.as_ref().map(|l| l.id.clone());

    let activity_id = generate_id("cact_")?;
    let due_p = due_at.map(to_utc_primitive);
    let completed_p: Option<PrimitiveDateTime> = if completed { Some(now_p) } else { None };

    tx.execute(
        r#"INSERT INTO "CrmActivity"
            ("id", "organizationId", "clinicId", "patientId", "leadId", "actorId",
             "type", "channel", "subject", "body", "dueAt", "completedAt",
             "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5, $6,
             $7::text::"CrmActivityType", $8::text::"NotificationChannel",
             $9, $10, $11, $12,
             $13, $13
           )"#,
        &[
            &activity_id,
            org_id,
            &resolved_clinic_id,
            &resolved_patient_id,
            &resolved_lead_id,
            &actor_id,
            &activity_type,
            &channel,
            &subject,
            &body,
            &due_p,
            &completed_p,
            &now_p,
        ],
    )
    .await?;

    if let Some(ref lead) = scoped_lead {
        let next_lead_status = if activity_type == "VISIT" {
            "VISITED"
        } else {
            "CONTACTED"
        };
        let next_follow_up = due_p.or(lead.next_follow_up_at);
        tx.execute(
            r#"UPDATE "CrmLead"
               SET "status" = $1::text::"LeadStatus",
                   "nextFollowUpAt" = $2,
                   "updatedAt" = $3
               WHERE "id" = $4 AND "organizationId" = $5"#,
            &[&next_lead_status, &next_follow_up, &now_p, &lead.id, org_id],
        )
        .await?;
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: actor_id.as_deref(),
            action: "crm_activity.created",
            entity_type: "CrmActivity",
            entity_id: Some(&activity_id),
            ip_address: client_ip.as_deref(),
            metadata: None,
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(ActionMutationResponse::id_only(activity_id)),
    ))
}

// ============================================================================
// 23. `updateCrmLeadStatusAction`
// ============================================================================

pub async fn update_crm_lead_status(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateCrmLeadStatusRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    require_crm_write(&auth)?;

    let lead_id = require_trimmed(&payload.lead_id, MAX_ID_LEN, "leadId is required.")?;
    let status = LEAD_STATUSES
        .iter()
        .copied()
        .find(|s| *s == payload.status.trim())
        .ok_or(ApiError::BadRequest("Invalid lead status."))?;
    let lost_reason = if status == "LOST" {
        normalize_optional_str(
            payload.lost_reason.as_deref(),
            MAX_TEXT_LEN,
            "lostReason is too long.",
        )?
    } else {
        None
    };

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());
    let converted_at: Option<PrimitiveDateTime> = if status == "CONVERTED" {
        Some(now_p)
    } else {
        None
    };

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let lead = find_scoped_crm_lead(&tx, &auth, &lead_id)
        .await?
        .ok_or(ApiError::NotFound)?;

    tx.execute(
        r#"UPDATE "CrmLead"
           SET "status" = $1::text::"LeadStatus",
               "convertedAt" = $2,
               "lostReason" = $3,
               "updatedAt" = $4
           WHERE "id" = $5 AND "organizationId" = $6"#,
        &[
            &status,
            &converted_at,
            &lost_reason,
            &now_p,
            &lead.id,
            org_id,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: actor_id.as_deref(),
            action: "crm_lead.status_updated",
            entity_type: "CrmLead",
            entity_id: Some(&lead.id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "status": status })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse {
            ok: true,
            id: lead.id,
            status: Some(status.to_owned()),
            active: None,
            domain: None,
            setup_email: None,
            patient_id: None,
            created_count: None,
        }),
    ))
}

// ============================================================================
// 24. `convertCrmLeadToPatientAction`
// ============================================================================

pub async fn convert_crm_lead_to_patient(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<ConvertCrmLeadToPatientRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    require_crm_write(&auth)?;

    let lead_id = require_trimmed(&payload.lead_id, MAX_ID_LEN, "leadId is required.")?;
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    lock_resources_ordered(&tx, &[("crm_lead", &lead_id)]).await?;

    let lead = find_scoped_crm_lead(&tx, &auth, &lead_id)
        .await?
        .ok_or(ApiError::NotFound)?;

    if let Some(existing_pid) = lead.patient_id {
        tx.execute(
            r#"UPDATE "CrmLead"
               SET "status" = 'CONVERTED'::"LeadStatus",
                   "convertedAt" = $1,
                   "updatedAt" = $1
               WHERE "id" = $2 AND "organizationId" = $3"#,
            &[&now_p, &lead.id, org_id],
        )
        .await?;

        write_audit_log(
            &tx,
            AuditLogEntry {
                organization_id: org_id,
                actor_id: actor_id.as_deref(),
                action: "crm_lead.converted",
                entity_type: "CrmLead",
                entity_id: Some(&lead.id),
                ip_address: client_ip.as_deref(),
                metadata: Some(json!({
                    "patientId": existing_pid,
                    "linkedExistingPatient": true,
                })),
            },
        )
        .await?;

        tx.commit().await?;

        return Ok((
            StatusCode::OK,
            Json(ActionMutationResponse {
                ok: true,
                id: lead.id,
                status: Some("CONVERTED".to_owned()),
                active: None,
                domain: None,
                setup_email: None,
                patient_id: Some(existing_pid),
                created_count: None,
            }),
        ));
    }

    let phone = lead
        .phone
        .filter(|p| !p.trim().is_empty())
        .ok_or(ApiError::BadRequest(
            "Lead phone number is required to convert to a patient.",
        ))?;

    let clinic_id = lead
        .clinic_id
        .or_else(|| auth.session.active_clinic_id.clone())
        .or_else(|| auth.accessible_clinic_ids.first().cloned())
        .ok_or(ApiError::Forbidden)?;

    if !auth.accessible_clinic_ids.contains(&clinic_id) {
        return Err(ApiError::Forbidden);
    }

    let active_clinic = tx
        .query_opt(
            r#"SELECT "id"
               FROM "Clinic"
               WHERE "id" = $1 AND "organizationId" = $2 AND "active" = true"#,
            &[&clinic_id, org_id],
        )
        .await?
        .is_some();
    if !active_clinic {
        return Err(ApiError::NotFound);
    }

    let existing_patient = tx
        .query_opt(
            r#"SELECT "id", "clinicId"
               FROM "Patient"
               WHERE "organizationId" = $1 AND "phone" = $2"#,
            &[org_id, &phone],
        )
        .await?;

    let (patient_id, reused_existing) = if let Some(prow) = existing_patient {
        let p_id: String = prow.get(0);
        let p_cid: String = prow.get(1);
        if !auth.accessible_clinic_ids.contains(&p_cid) {
            return Err(ApiError::Forbidden);
        }
        (p_id, true)
    } else {
        let new_pid = generate_id("pat_")?;
        let lead_source = crm_lead_source_to_patient_source(lead.source.as_deref());
        let empty_alerts: Vec<String> = Vec::new();
        tx.execute(
            r#"INSERT INTO "Patient"
                ("id", "organizationId", "clinicId", "fullName", "phone", "email",
                 "leadSource", "medicalAlerts", "createdAt", "updatedAt")
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $9)"#,
            &[
                &new_pid,
                org_id,
                &clinic_id,
                &lead.name,
                &phone,
                &lead.email,
                &lead_source,
                &empty_alerts,
                &now_p,
            ],
        )
        .await?;
        (new_pid, false)
    };

    tx.execute(
        r#"UPDATE "CrmLead"
           SET "patientId" = $1,
               "clinicId" = $2,
               "status" = 'CONVERTED'::"LeadStatus",
               "convertedAt" = $3,
               "updatedAt" = $3
           WHERE "id" = $4 AND "organizationId" = $5"#,
        &[&patient_id, &clinic_id, &now_p, &lead.id, org_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: actor_id.as_deref(),
            action: "crm_lead.converted",
            entity_type: "CrmLead",
            entity_id: Some(&lead.id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "patientId": patient_id,
                "reusedExistingPatient": reused_existing,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse {
            ok: true,
            id: lead.id,
            status: Some("CONVERTED".to_owned()),
            active: None,
            domain: None,
            setup_email: None,
            patient_id: Some(patient_id),
            created_count: None,
        }),
    ))
}

// ============================================================================
// 25. `generateCrmRecallTasksAction`
// ============================================================================

pub async fn generate_crm_recall_tasks(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    require_crm_write(&auth)?;

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    if clinic_ids.is_empty() {
        return Ok((
            StatusCode::OK,
            Json(ActionMutationResponse {
                ok: true,
                id: org_id.clone(),
                status: None,
                active: None,
                domain: None,
                setup_email: None,
                patient_id: None,
                created_count: Some(0),
            }),
        ));
    }

    let now = OffsetDateTime::now_utc();
    let due_at = now + Duration::hours(24);
    let now_p = to_utc_primitive(now);
    let due_p = to_utc_primitive(due_at);
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    lock_resources_ordered(&tx, &[("crm_recall", org_id)]).await?;

    let svc_rows = tx
        .query(
            r#"SELECT ts."id", ts."patientId", ts."serviceCode", ts."serviceName",
                      round(ts."currentProgressPercent" * 100)::bigint,
                      p."fullName", p."phone", p."email", p."clinicId"
               FROM "TreatmentService" ts
               JOIN "Patient" p ON p."id" = ts."patientId"
               WHERE ts."organizationId" = $1
                 AND ts."clinicId" = ANY($2)
                 AND ts."status" IN (
                   'PLANNED'::"TreatmentServiceStatus",
                   'IN_PROGRESS'::"TreatmentServiceStatus"
                 )
               ORDER BY ts."updatedAt" ASC
               LIMIT 300"#,
            &[org_id, clinic_ids],
        )
        .await?;

    if svc_rows.is_empty() {
        tx.commit().await?;
        return Ok((
            StatusCode::OK,
            Json(ActionMutationResponse {
                ok: true,
                id: org_id.clone(),
                status: None,
                active: None,
                domain: None,
                setup_email: None,
                patient_id: None,
                created_count: Some(0),
            }),
        ));
    }

    let mut patient_ids: Vec<String> = svc_rows.iter().map(|r| r.get(1)).collect();
    patient_ids.sort();
    patient_ids.dedup();

    let future_appt_rows = tx
        .query(
            r#"SELECT DISTINCT a."patientId"
               FROM "Appointment" a
               JOIN "Patient" p ON p."id" = a."patientId"
               WHERE p."organizationId" = $1
                 AND a."patientId" = ANY($2)
                 AND a."startsAt" > $3
                 AND a."status" NOT IN (
                   'CANCELLED'::"AppointmentStatus",
                   'NO_SHOW'::"AppointmentStatus"
                 )"#,
            &[org_id, &patient_ids, &now_p],
        )
        .await?;
    let has_future_appt: HashSet<String> = future_appt_rows.into_iter().map(|r| r.get(0)).collect();

    let open_recall_rows = tx
        .query(
            r#"SELECT DISTINCT "patientId"
               FROM "CrmActivity"
               WHERE "organizationId" = $1
                 AND "patientId" = ANY($2)
                 AND "type" = 'FOLLOW_UP'::"CrmActivityType"
                 AND "completedAt" IS NULL
                 AND "subject" LIKE 'Recall:%'"#,
            &[org_id, &patient_ids],
        )
        .await?;
    let has_open_recall: HashSet<String> = open_recall_rows
        .into_iter()
        .filter_map(|r| r.get::<_, Option<String>>(0))
        .collect();

    let existing_lead_rows = tx
        .query(
            r#"SELECT "id", "patientId"
               FROM "CrmLead"
               WHERE "organizationId" = $1
                 AND "patientId" = ANY($2)
                 AND "status" NOT IN ('CONVERTED'::"LeadStatus", 'LOST'::"LeadStatus")"#,
            &[org_id, &patient_ids],
        )
        .await?;
    let mut lead_by_patient: HashMap<String, String> = HashMap::new();
    for r in existing_lead_rows {
        if let Some(pid) = r.get::<_, Option<String>>(1) {
            lead_by_patient.insert(pid, r.get(0));
        }
    }

    let mut seen_patients: HashSet<String> = HashSet::new();
    let mut created_count = 0usize;

    for r in svc_rows {
        let service_id: String = r.get(0);
        let pid: String = r.get(1);
        if has_future_appt.contains(&pid)
            || has_open_recall.contains(&pid)
            || !seen_patients.insert(pid.clone())
        {
            continue;
        }

        let service_code: String = r.get(2);
        let service_name: String = r.get(3);
        let progress = cents_to_f64(r.get::<_, i64>(4));
        let full_name: String = r.get(5);
        let phone: String = r.get(6);
        let email: Option<String> = r.get(7);
        let p_clinic_id: String = r.get(8);

        let lead_id = if let Some(existing_lid) = lead_by_patient.get(&pid) {
            existing_lid.clone()
        } else {
            let new_lid = generate_id("lead_")?;
            let note = format!("Auto recall from treatment service {service_code}");
            tx.execute(
                r#"INSERT INTO "CrmLead"
                    ("id", "organizationId", "clinicId", "patientId", "ownerId",
                     "status", "source", "name", "phone", "email", "campaignName",
                     "nextFollowUpAt", "note", "createdAt", "updatedAt")
                   VALUES (
                     $1, $2, $3, $4, $5,
                     'RECALL'::"LeadStatus", 'AUTO_RECALL', $6, $7, $8, 'Auto recall',
                     $9, $10, $11, $11
                   )"#,
                &[
                    &new_lid,
                    org_id,
                    &p_clinic_id,
                    &pid,
                    &actor_id,
                    &full_name,
                    &phone,
                    &email,
                    &due_p,
                    &note,
                    &now_p,
                ],
            )
            .await?;
            new_lid
        };

        let act_id = generate_id("cact_")?;
        let subject = format!("Recall: {full_name}");
        let body = format!("{service_code} - {service_name} - {progress}%");
        let meta = json!({
            "source": "AUTO_RECALL",
            "treatmentServiceId": service_id,
        });
        tx.execute(
            r#"INSERT INTO "CrmActivity"
                ("id", "organizationId", "clinicId", "patientId", "leadId", "actorId",
                 "type", "channel", "subject", "body", "dueAt", "metadata",
                 "createdAt", "updatedAt")
               VALUES (
                 $1, $2, $3, $4, $5, $6,
                 'FOLLOW_UP'::"CrmActivityType", 'PHONE'::"NotificationChannel",
                 $7, $8, $9, $10, $11, $11
               )"#,
            &[
                &act_id,
                org_id,
                &p_clinic_id,
                &pid,
                &lead_id,
                &actor_id,
                &subject,
                &body,
                &due_p,
                &meta,
                &now_p,
            ],
        )
        .await?;

        created_count += 1;
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: actor_id.as_deref(),
            action: "crm.recall_tasks_generated",
            entity_type: "CrmActivity",
            entity_id: Some(org_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "createdCount": created_count,
                "clinicIds": clinic_ids,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse {
            ok: true,
            id: org_id.clone(),
            status: None,
            active: None,
            domain: None,
            setup_email: None,
            patient_id: None,
            created_count: Some(created_count),
        }),
    ))
}

// ============================================================================
// Authorization, Hierarchy & Scoped Query Helpers
// ============================================================================

fn require_manage_clinics(auth: &AuthContext) -> ApiResult<()> {
    auth.require_view(ViewKey::Settings)?;
    auth.require_action(ActionKey::SettingsManage)?;
    if !can_use_all_clinics(auth.session.role_context()) {
        return Err(ApiError::Forbidden);
    }
    Ok(())
}

fn require_crm_write(auth: &AuthContext) -> ApiResult<()> {
    auth.require_view(ViewKey::Crm)?;
    if has_any_role(auth.session.role_context(), MUTABLE_CRM_ROLES) {
        Ok(())
    } else {
        Err(ApiError::Forbidden)
    }
}

fn is_org_scoped_role(role: AppRole) -> bool {
    matches!(role, AppRole::Owner | AppRole::AreaManager)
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

fn can_assign_staff_roles(auth: &AuthContext, is_super_admin: bool, roles: &[AppRole]) -> bool {
    if roles.is_empty() || roles.contains(&AppRole::Patient) {
        return false;
    }
    if is_super_admin {
        return true;
    }
    let actor_rank = strongest_role_rank(&effective_roles(auth.session.role_context()));
    roles.iter().all(|role| actor_rank < role_rank(*role))
}

fn assert_can_manage_staff_target(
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

/// Profiles carry salary. Peers cannot edit each other, except that Owners may
/// maintain one another's profiles.
fn assert_can_edit_staff_profile(
    auth: &AuthContext,
    is_super_admin: bool,
    target: &ScopedUser,
) -> ApiResult<()> {
    if effective_roles(auth.session.role_context()).contains(&AppRole::Owner) {
        return Ok(());
    }
    assert_can_manage_staff_target(auth, is_super_admin, target)
}

fn user_has_role(target: &ScopedUser, role: AppRole) -> bool {
    target.role == role || target.role_assignments.iter().any(|(_, r)| *r == role)
}

fn primary_staff_role(roles: &[AppRole]) -> AppRole {
    for candidate in STAFF_ROLE_PRIORITY {
        if roles.contains(candidate) {
            return *candidate;
        }
    }
    AppRole::FrontDesk
}

async fn assert_another_active_owner(
    tx: &Transaction<'_>,
    organization_id: &str,
    excluded_user_id: &str,
) -> ApiResult<()> {
    let exists = tx
        .query_opt(
            r#"SELECT u."id"
               FROM "User" u
               WHERE u."organizationId" = $1
                 AND u."id" <> $2
                 AND u."active" = true
                 AND (
                   u."role" = 'OWNER'::"UserRole"
                   OR EXISTS (
                     SELECT 1 FROM "UserRoleAssignment" ura
                     WHERE ura."userId" = u."id"
                       AND ura."active" = true
                       AND ura."role" = 'OWNER'::"UserRole"
                   )
                 )
               LIMIT 1"#,
            &[&organization_id, &excluded_user_id],
        )
        .await?
        .is_some();

    if !exists {
        return Err(ApiError::Forbidden);
    }
    Ok(())
}

async fn find_scoped_clinic(
    tx: &Transaction<'_>,
    auth: &AuthContext,
    is_super_admin: bool,
    clinic_id: &str,
    active_only: bool,
) -> ApiResult<Option<ScopedClinic>> {
    let row = if is_super_admin {
        tx.query_opt(
            r#"SELECT "id", "organizationId"
               FROM "Clinic"
               WHERE "id" = $1
                 AND ($2::boolean = false OR "active" = true)"#,
            &[&clinic_id, &active_only],
        )
        .await?
    } else if can_use_all_clinics(auth.session.role_context()) {
        tx.query_opt(
            r#"SELECT "id", "organizationId"
               FROM "Clinic"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND ($3::boolean = false OR "active" = true)"#,
            &[&clinic_id, &auth.session.organization_id, &active_only],
        )
        .await?
    } else {
        tx.query_opt(
            r#"SELECT "id", "organizationId"
               FROM "Clinic"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "id" = ANY($3)
                 AND ($4::boolean = false OR "active" = true)"#,
            &[
                &clinic_id,
                &auth.session.organization_id,
                &auth.accessible_clinic_ids,
                &active_only,
            ],
        )
        .await?
    };

    Ok(row.map(|r| ScopedClinic {
        id: r.get(0),
        organization_id: r.get(1),
    }))
}

async fn find_scoped_user(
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

async fn find_chain_owner_candidate(
    tx: &Transaction<'_>,
    org_id: &str,
    user_id: &str,
) -> ApiResult<Option<String>> {
    let row = tx
        .query_opt(
            r#"SELECT u."id"
               FROM "User" u
               WHERE u."id" = $1
                 AND u."organizationId" = $2
                 AND u."active" = true
                 AND (
                   u."role" IN ('OWNER'::"UserRole", 'AREA_MANAGER'::"UserRole")
                   OR EXISTS (
                     SELECT 1 FROM "UserRoleAssignment" ura
                     WHERE ura."userId" = u."id"
                       AND ura."active" = true
                       AND ura."role" IN ('OWNER'::"UserRole", 'AREA_MANAGER'::"UserRole")
                   )
                 )
               LIMIT 1"#,
            &[&user_id, &org_id],
        )
        .await?;
    Ok(row.map(|r| r.get(0)))
}

async fn find_scoped_crm_lead(
    tx: &Transaction<'_>,
    auth: &AuthContext,
    lead_id: &str,
) -> ApiResult<Option<ScopedCrmLead>> {
    let row = tx
        .query_opt(
            r#"SELECT "id", "clinicId", "patientId", "name", "phone", "email",
                      "source", "nextFollowUpAt"
               FROM "CrmLead"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($3))"#,
            &[
                &lead_id,
                &auth.session.organization_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?;

    Ok(row.map(|r| ScopedCrmLead {
        id: r.get(0),
        clinic_id: r.get(1),
        patient_id: r.get(2),
        name: r.get(3),
        phone: r.get(4),
        email: r.get(5),
        source: r.get(6),
        next_follow_up_at: r.get(7),
    }))
}

// ============================================================================
// Password Setup, Provisioning & Refund Ledger Helpers
// ============================================================================

async fn hash_random_initial_password() -> ApiResult<String> {
    let mut random_bytes = [0u8; 32];
    getrandom::fill(&mut random_bytes)
        .map_err(|err| ApiError::from_internal("initial_password_rng", err))?;
    let raw = Zeroizing::new(URL_SAFE_NO_PAD.encode(random_bytes));
    tokio::task::spawn_blocking(move || hash_password(&raw))
        .await
        .map_err(|err| ApiError::from_internal("hash_password_task", err))?
}

async fn create_password_setup_artifacts_tx(
    tx: &Transaction<'_>,
    input: PasswordSetupInput<'_>,
) -> ApiResult<CredentialDelivery> {
    let mut raw_token = [0u8; 32];
    getrandom::fill(&mut raw_token)
        .map_err(|err| ApiError::from_internal("reset_token_rng", err))?;
    let token = Zeroizing::new(URL_SAFE_NO_PAD.encode(raw_token));
    let token_hash = hex::encode(Sha256::digest(token.as_bytes()));

    let now = OffsetDateTime::now_utc();
    let ttl = if input.is_production {
        Duration::hours(1)
    } else {
        Duration::hours(24)
    };
    let now_p = to_utc_primitive(now);
    let expires_p = to_utc_primitive(now + ttl);

    tx.execute(
        r#"UPDATE "PasswordResetToken"
           SET "usedAt" = $1
           WHERE "userId" = $2
             AND "usedAt" IS NULL
             AND "expiresAt" > $1"#,
        &[&now_p, &input.user_id],
    )
    .await?;

    let reset_id = generate_id("prt_")?;
    tx.execute(
        r#"INSERT INTO "PasswordResetToken"
            ("id", "organizationId", "userId", "createdById", "tokenHash",
             "purpose", "expiresAt", "createdAt")
           VALUES ($1, $2, $3, $4, $5, 'STAFF_PASSWORD_SETUP', $6, $7)"#,
        &[
            &reset_id,
            &input.organization_id,
            &input.user_id,
            &input.created_by_id,
            &token_hash,
            &expires_p,
            &now_p,
        ],
    )
    .await?;

    let notif_id = generate_id("notif_")?;
    let subject = format!("Set up your Codexdentist password ({})", input.full_name);
    let body = "A one-time password setup email was requested for this account.";
    let metadata = json!({ "purpose": "STAFF_PASSWORD_SETUP" });
    tx.execute(
        r#"INSERT INTO "Notification"
            ("id", "organizationId", "clinicId", "userId", "channel", "status",
             "templateKey", "recipient", "subject", "body", "scheduledAt", "metadata",
             "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, 'EMAIL'::"NotificationChannel", 'SCHEDULED'::"NotificationStatus",
             'STAFF_PASSWORD_SETUP', $5, $6, $7, $8, $9, $8, $8
           )"#,
        &[
            &notif_id,
            &input.organization_id,
            &input.clinic_id,
            &input.user_id,
            &input.email,
            &subject,
            &body,
            &now_p,
            &metadata,
        ],
    )
    .await?;

    // Only the redacted body above is stored; the link lives in memory until sent.
    Ok(CredentialDelivery {
        notification_id: notif_id,
        organization_id: input.organization_id.to_owned(),
        clinic_id: input.clinic_id.map(str::to_owned),
        user_id: input.user_id.to_owned(),
        recipient: input.email.to_owned(),
        subject,
        body: render_password_email(
            input.full_name,
            &password_link(input.app_base_url, &token),
            now + ttl,
            true,
        ),
        template_key: "STAFF_PASSWORD_SETUP",
    })
}

async fn seed_default_accounting_categories(
    tx: &Transaction<'_>,
    organization_id: &str,
    now_p: PrimitiveDateTime,
) -> ApiResult<()> {
    for cat in DEFAULT_ACCOUNTING_CATEGORIES {
        let id = generate_id("acat_")?;
        tx.execute(
            r#"INSERT INTO "AccountingCategory"
                ("id", "organizationId", "code", "name", "nameEn", "kind",
                 "targetPercent", "warningPercent", "sortOrder", "active",
                 "createdAt", "updatedAt")
               VALUES (
                 $1, $2, $3, $4, $5, $6,
                 $7::text::numeric, $8::text::numeric, $9, true,
                 $10, $10
               )
               ON CONFLICT ("organizationId", "code") DO NOTHING"#,
            &[
                &id,
                &organization_id,
                &cat.code,
                &cat.name,
                &cat.name_en,
                &cat.kind,
                &cat.target_percent,
                &cat.warning_percent,
                &cat.sort_order,
                &now_p,
            ],
        )
        .await?;
    }
    Ok(())
}

async fn load_receipt_refund_ledger(
    tx: &Transaction<'_>,
    organization_id: &str,
    receipt_ids: &[String],
) -> ApiResult<(HashMap<String, i64>, HashMap<String, i64>)> {
    if receipt_ids.is_empty() {
        return Ok((HashMap::new(), HashMap::new()));
    }

    let receipt_set: HashSet<&str> = receipt_ids.iter().map(String::as_str).collect();
    let alloc_rows = tx
        .query(
            r#"SELECT DISTINCT "invoiceId"
               FROM "ReceiptAllocation"
               WHERE "organizationId" = $1
                 AND "receiptId" = ANY($2)
                 AND "invoiceId" IS NOT NULL"#,
            &[&organization_id, &receipt_ids],
        )
        .await?;

    let mut invoice_ids: HashSet<String> = alloc_rows
        .into_iter()
        .filter_map(|r| r.get::<_, Option<String>>(0))
        .collect();

    let audit_seed_rows = tx
        .query(
            r#"SELECT "entityId", "metadata"
               FROM "AuditLog"
               WHERE "organizationId" = $1
                 AND "action" = 'invoice.refund_recorded'
                 AND "entityType" = 'Invoice'"#,
            &[&organization_id],
        )
        .await?;

    let mut audits_by_invoice: HashMap<String, Vec<Value>> = HashMap::new();
    for row in audit_seed_rows {
        let Some(inv_id) = row.get::<_, Option<String>>(0) else {
            continue;
        };
        let Some(meta) = row.get::<_, Option<Value>>(1) else {
            continue;
        };
        let touches_receipt = meta
            .get("refundShares")
            .and_then(Value::as_array)
            .is_some_and(|shares| {
                shares.iter().any(|s| {
                    s.get("receiptId")
                        .and_then(Value::as_str)
                        .is_some_and(|rid| receipt_set.contains(rid))
                })
            });
        if touches_receipt || invoice_ids.contains(&inv_id) {
            invoice_ids.insert(inv_id.clone());
            audits_by_invoice.entry(inv_id).or_default().push(meta);
        }
    }

    if invoice_ids.is_empty() {
        return Ok((HashMap::new(), HashMap::new()));
    }

    let inv_vec: Vec<String> = invoice_ids.into_iter().collect();
    let refund_payments = tx
        .query(
            r#"SELECT p."id", p."invoiceId", round(p."amount" * 100)::bigint
               FROM "Payment" p
               JOIN "Invoice" i ON i."id" = p."invoiceId"
               WHERE i."organizationId" = $1
                 AND p."invoiceId" = ANY($2)
                 AND p."amount" < 0
                 AND p."method" LIKE 'refund:%'"#,
            &[&organization_id, &inv_vec],
        )
        .await?;

    let mut by_receipt: HashMap<String, i64> = HashMap::new();
    let mut gross_bases: HashMap<String, i64> = HashMap::new();

    for prow in refund_payments {
        let payment_id: String = prow.get(0);
        let invoice_id: String = prow.get(1);
        let amount_cents: i64 = prow.get(2);

        let matching: Vec<&Value> = audits_by_invoice
            .get(&invoice_id)
            .into_iter()
            .flatten()
            .filter(|m| m.get("paymentId").and_then(Value::as_str) == Some(payment_id.as_str()))
            .collect();
        if matching.len() != 1 {
            return Err(ApiError::Conflict("Refund ledger history is unreconciled."));
        }
        let meta = matching[0];
        let version_ok = meta.get("refundLedgerVersion").and_then(Value::as_i64) == Some(1);
        let (Some(shares), Some(bases)) = (
            meta.get("refundShares").and_then(Value::as_array),
            meta.get("receiptGrossBases").and_then(Value::as_array),
        ) else {
            return Err(ApiError::Conflict("Refund ledger history is unreconciled."));
        };
        if !version_ok {
            return Err(ApiError::Conflict("Refund ledger history is unreconciled."));
        }

        let mut total_cents = 0i64;
        for share in shares {
            let Some(rid) = share.get("receiptId").and_then(Value::as_str) else {
                return Err(ApiError::Conflict("Refund ledger history is unreconciled."));
            };
            let cents = value_to_cents(share.get("amount"))
                .ok_or(ApiError::Conflict("Refund ledger history is unreconciled."))?;
            if cents <= 0 {
                return Err(ApiError::Conflict("Refund ledger history is unreconciled."));
            }
            let base_cents = bases
                .iter()
                .find(|b| b.get("receiptId").and_then(Value::as_str) == Some(rid))
                .and_then(|b| value_to_cents(b.get("amount")))
                .ok_or(ApiError::Conflict("Refund ledger history is unreconciled."))?;
            gross_bases.insert(rid.to_owned(), base_cents);
            *by_receipt.entry(rid.to_owned()).or_insert(0) += cents;
            total_cents += cents;
        }

        if total_cents != -amount_cents {
            return Err(ApiError::Conflict("Refund ledger history is unreconciled."));
        }
    }

    Ok((by_receipt, gross_bases))
}

fn receipt_commission(base_amount: f64, rate_percent: f64, fixed_amount: f64) -> f64 {
    if base_amount > 0.0 {
        ((base_amount * rate_percent) / 100.0 + fixed_amount)
            .round()
            .max(0.0)
    } else {
        0.0
    }
}

fn value_to_cents(val: Option<&Value>) -> Option<i64> {
    let f = match val? {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => s.trim().parse::<f64>().ok()?,
        _ => return None,
    };
    if !f.is_finite() {
        return None;
    }
    #[allow(clippy::cast_possible_truncation)]
    Some((f * 100.0).round() as i64)
}

// ============================================================================
// Validation, Formatting & Normalization Helpers
// ============================================================================

fn database_actor_id(user_id: &str) -> Option<String> {
    if user_id.starts_with("demo-") {
        None
    } else {
        Some(user_id.to_owned())
    }
}

fn default_employee_code(user_id: &str) -> String {
    let alnum: String = user_id
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    let suffix_start = alnum.len().saturating_sub(6);
    format!("NV-{}", alnum[suffix_start..].to_uppercase())
}

fn role_label(role: AppRole) -> &'static str {
    match role {
        AppRole::Owner => "Owner",
        AppRole::AreaManager => "Area manager",
        AppRole::ClinicManager => "Clinic manager",
        AppRole::Dentist => "Dentist",
        AppRole::Hygienist => "Hygienist",
        AppRole::FrontDesk => "Front desk",
        AppRole::Billing => "Billing",
        AppRole::Patient => "Patient",
    }
}

fn normalize_tenant_slug(raw: &str) -> String {
    raw.trim().to_lowercase()
}

fn is_valid_tenant_slug(slug: &str) -> bool {
    let bytes = slug.as_bytes();
    if bytes.len() < 3 || bytes.len() > 40 {
        return false;
    }
    let first = bytes[0];
    let last = bytes[bytes.len() - 1];
    if !first.is_ascii_lowercase() && !first.is_ascii_digit() {
        return false;
    }
    if !last.is_ascii_lowercase() && !last.is_ascii_digit() {
        return false;
    }
    if slug.contains("--") || RESERVED_TENANT_SLUGS.contains(&slug) {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

fn normalize_email(raw: &str) -> ApiResult<String> {
    let trimmed = raw.trim().to_lowercase();
    if trimmed.is_empty() || trimmed.len() > MAX_EMAIL_LEN {
        return Err(ApiError::BadRequest("Valid email address is required."));
    }
    let Some((local, domain)) = trimmed.split_once('@') else {
        return Err(ApiError::BadRequest("Valid email address is required."));
    };
    if local.is_empty() || domain.is_empty() || !domain.contains('.') || domain.contains('@') {
        return Err(ApiError::BadRequest("Valid email address is required."));
    }
    Ok(trimmed)
}

fn parse_staff_profile_roles(input: &FlexibleStringList) -> ApiResult<Vec<AppRole>> {
    let raw_items: Vec<&str> = match input {
        FlexibleStringList::List(items) => items.iter().map(String::as_str).collect(),
        FlexibleStringList::Single(single) => vec![single.as_str()],
    };
    let mut seen = HashSet::new();
    let mut roles = Vec::new();
    for raw in raw_items {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some(role) = AppRole::from_db_str(trimmed) else {
            return Err(ApiError::BadRequest("Invalid staff role."));
        };
        if role == AppRole::Patient {
            return Err(ApiError::BadRequest(
                "PATIENT role cannot be assigned to staff.",
            ));
        }
        if seen.insert(role) {
            roles.push(role);
        }
    }
    if roles.is_empty() {
        return Err(ApiError::BadRequest("At least one staff role is required."));
    }
    Ok(roles)
}

fn normalize_crm_clinic_id(raw: Option<&str>, auth: &AuthContext) -> ApiResult<Option<String>> {
    let candidate = raw.map(str::trim).unwrap_or("");
    if candidate.is_empty() || candidate.eq_ignore_ascii_case("all") {
        if can_use_all_clinics(auth.session.role_context()) {
            return Ok(None);
        }
        return Ok(auth
            .session
            .active_clinic_id
            .clone()
            .or_else(|| auth.accessible_clinic_ids.first().cloned()));
    }
    if candidate.len() > MAX_ID_LEN {
        return Err(ApiError::BadRequest("clinicId is too long."));
    }
    if !auth.accessible_clinic_ids.iter().any(|id| id == candidate) {
        return Err(ApiError::Forbidden);
    }
    Ok(Some(candidate.to_owned()))
}

fn crm_lead_source_to_patient_source(source: Option<&str>) -> &'static str {
    let raw = source.unwrap_or("").trim().to_uppercase();
    let mut normalized = String::with_capacity(raw.len());
    let mut prev_underscore = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            normalized.push(ch);
            prev_underscore = false;
        } else if !prev_underscore && !normalized.is_empty() {
            normalized.push('_');
            prev_underscore = true;
        }
    }
    let cleaned = normalized.trim_end_matches('_');
    PATIENT_LEAD_SOURCES
        .iter()
        .copied()
        .find(|candidate| *candidate == cleaned)
        .unwrap_or("OTHER")
}

fn notification_delivery_mode() -> String {
    if let Ok(mode) = std::env::var("NOTIFICATION_DELIVERY_MODE") {
        let trimmed = mode.trim().to_ascii_lowercase();
        if !trimmed.is_empty() {
            return trimmed;
        }
    }
    let is_prod = std::env::var("NODE_ENV")
        .ok()
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("production"));
    if is_prod {
        "disabled".to_owned()
    } else {
        "log".to_owned()
    }
}

fn notification_from_email() -> Option<String> {
    for key in ["RESEND_FROM_EMAIL", "MAIL_FROM", "SMTP_FROM"] {
        if let Ok(val) = std::env::var(key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
    }
    None
}

fn require_trimmed(value: &str, max_len: usize, missing_msg: &'static str) -> ApiResult<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(ApiError::BadRequest(missing_msg));
    }
    if trimmed.len() > max_len {
        return Err(ApiError::BadRequest("Input exceeds maximum length."));
    }
    Ok(trimmed.to_owned())
}

fn normalize_optional_str(
    value: Option<&str>,
    max_len: usize,
    too_long_msg: &'static str,
) -> ApiResult<Option<String>> {
    let Some(raw) = value else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.len() > max_len {
        return Err(ApiError::BadRequest(too_long_msg));
    }
    Ok(Some(trimmed.to_owned()))
}

fn parse_flexible_bool(value: &FlexibleBool) -> bool {
    match value {
        FlexibleBool::Bool(b) => *b,
        FlexibleBool::String(s) => matches!(
            s.trim().to_lowercase().as_str(),
            "true" | "1" | "yes" | "on"
        ),
    }
}

fn parse_optional_decimal(value: Option<&FlexibleDecimal>) -> ApiResult<Option<String>> {
    match value {
        None => Ok(None),
        Some(FlexibleDecimal::Int(n)) => {
            if *n < 0 || (*n as f64) > MAX_DECIMAL_VALUE {
                return Err(ApiError::BadRequest("Invalid decimal value."));
            }
            Ok(Some(n.to_string()))
        }
        Some(FlexibleDecimal::Float(n)) => {
            if !n.is_finite() || *n < 0.0 || *n > MAX_DECIMAL_VALUE {
                return Err(ApiError::BadRequest("Invalid decimal value."));
            }
            Ok(Some(format_decimal_2(*n)))
        }
        Some(FlexibleDecimal::String(raw)) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            let normalized = normalize_decimal_str(trimmed)
                .ok_or(ApiError::BadRequest("Invalid decimal value."))?;
            let parsed = normalized
                .parse::<f64>()
                .map_err(|_| ApiError::BadRequest("Invalid decimal value."))?;
            if !parsed.is_finite() || parsed < 0.0 || parsed > MAX_DECIMAL_VALUE {
                return Err(ApiError::BadRequest("Decimal value out of range."));
            }
            Ok(Some(normalized))
        }
    }
}

fn normalize_decimal_str(text: &str) -> Option<String> {
    if text.is_empty() {
        return None;
    }
    let sep_count = text.chars().filter(|c| *c == '.' || *c == ',').count();
    if text
        .chars()
        .all(|c| c.is_ascii_digit() || c == '.' || c == ',')
    {
        if sep_count == 0 {
            return Some(text.to_owned());
        }
        if sep_count == 1
            && let Some((int_part, frac_part)) = text.split_once(['.', ','])
            && !int_part.is_empty()
            && !frac_part.is_empty()
        {
            if frac_part.len() <= 2 {
                return Some(format!("{int_part}.{frac_part}"));
            }
            if frac_part.len() == 3 && int_part.len() <= 3 {
                return Some(format!("{int_part}{frac_part}"));
            }
        }
        // Grouped thousands e.g. 1.000.000 or 1,000,000
        let groups: Vec<&str> = text.split(['.', ',']).collect();
        if groups.len() >= 2
            && !groups[0].is_empty()
            && groups[0].len() <= 3
            && groups[1..].iter().all(|g| g.len() == 3)
        {
            return Some(groups.concat());
        }
    }
    None
}

fn vietnam_offset() -> UtcOffset {
    offset!(+07:00)
}

fn parse_optional_vietnam_date(raw: Option<&str>) -> ApiResult<Option<OffsetDateTime>> {
    let Some(text) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let mut parts = text.split('-');
    let year: i32 = parts
        .next()
        .and_then(|s| s.parse().ok())
        .ok_or(ApiError::BadRequest(
            "Invalid date format (expected YYYY-MM-DD).",
        ))?;
    let month_num: u8 = parts
        .next()
        .and_then(|s| s.parse().ok())
        .ok_or(ApiError::BadRequest(
            "Invalid date format (expected YYYY-MM-DD).",
        ))?;
    let day: u8 = parts
        .next()
        .and_then(|s| s.parse().ok())
        .ok_or(ApiError::BadRequest(
            "Invalid date format (expected YYYY-MM-DD).",
        ))?;
    if parts.next().is_some() {
        return Err(ApiError::BadRequest(
            "Invalid date format (expected YYYY-MM-DD).",
        ));
    }
    let month =
        Month::try_from(month_num).map_err(|_| ApiError::BadRequest("Invalid calendar month."))?;
    let date = Date::from_calendar_date(year, month, day)
        .map_err(|_| ApiError::BadRequest("Invalid calendar date."))?;
    Ok(Some(
        PrimitiveDateTime::new(date, time!(00:00:00)).assume_offset(vietnam_offset()),
    ))
}

fn format_en_gb_vietnam_datetime(dt: OffsetDateTime) -> String {
    let vn = dt.to_offset(vietnam_offset());
    let mon = match vn.month() {
        Month::January => "Jan",
        Month::February => "Feb",
        Month::March => "Mar",
        Month::April => "Apr",
        Month::May => "May",
        Month::June => "Jun",
        Month::July => "Jul",
        Month::August => "Aug",
        Month::September => "Sep",
        Month::October => "Oct",
        Month::November => "Nov",
        Month::December => "Dec",
    };
    format!(
        "{} {} {}, {:02}:{:02}",
        vn.day(),
        mon,
        vn.year(),
        vn.hour(),
        vn.minute()
    )
}

fn format_vi_date(dt: OffsetDateTime) -> String {
    let vn = dt.to_offset(vietnam_offset());
    format!("{:02}/{:02}/{:04}", vn.day(), vn.month() as u8, vn.year())
}

fn format_vi_datetime(dt: OffsetDateTime) -> String {
    let vn = dt.to_offset(vietnam_offset());
    format!(
        "{:02}:{:02} {:02}/{:02}/{:04}",
        vn.hour(),
        vn.minute(),
        vn.day(),
        vn.month() as u8,
        vn.year()
    )
}

fn format_utc_ymd(dt: OffsetDateTime) -> String {
    let utc = dt.to_offset(UtcOffset::UTC);
    format!(
        "{:04}-{:02}-{:02}",
        utc.year(),
        utc.month() as u8,
        utc.day()
    )
}

fn format_iso_utc(dt: OffsetDateTime) -> String {
    dt.to_offset(UtcOffset::UTC)
        .format(&Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".to_owned())
}

fn cents_to_f64(cents: i64) -> f64 {
    (cents as f64) / 100.0
}

fn format_decimal_2(val: f64) -> String {
    format!("{:.2}", (val * 100.0).round() / 100.0)
}

fn map_unique_violation(err: tokio_postgres::Error, conflict_msg: &'static str) -> ApiError {
    if err.code() == Some(&SqlState::UNIQUE_VIOLATION) {
        ApiError::Conflict(conflict_msg)
    } else {
        ApiError::from(err)
    }
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::permissions::RoleAssignment;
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

    #[test]
    fn tenant_slug_and_clinic_management_validation() {
        assert!(is_valid_tenant_slug("nhavista-dental"));
        assert!(is_valid_tenant_slug("abc"));
        assert!(!is_valid_tenant_slug("ab"));
        assert!(!is_valid_tenant_slug("admin"));
        assert!(!is_valid_tenant_slug("demo"));
        assert!(!is_valid_tenant_slug("bad--slug"));
        assert!(!is_valid_tenant_slug("-leading"));

        let owner = make_auth(AppRole::Owner, "owner@clinic.vn", &["c1"]);
        let manager = make_auth(AppRole::ClinicManager, "mgr@clinic.vn", &["c1"]);
        assert!(require_manage_clinics(&owner).is_ok());
        assert_eq!(require_manage_clinics(&manager), Err(ApiError::Forbidden));
    }

    #[test]
    fn crm_rbac_and_lead_source_mapping() {
        let billing = make_auth(AppRole::Billing, "bill@clinic.vn", &["c1"]);
        let front_desk = make_auth(AppRole::FrontDesk, "fd@clinic.vn", &["c1"]);
        let patient = make_auth(AppRole::Patient, "p@clinic.vn", &["c1"]);

        // Billing works in the patient record but neither reads nor changes CRM
        assert_eq!(billing.require_view(ViewKey::Crm), Err(ApiError::Forbidden));
        assert_eq!(require_crm_write(&billing), Err(ApiError::Forbidden));

        // FrontDesk can read and mutate CRM
        assert!(front_desk.require_view(ViewKey::Crm).is_ok());
        assert!(require_crm_write(&front_desk).is_ok());

        // Patient denied both
        assert_eq!(patient.require_view(ViewKey::Crm), Err(ApiError::Forbidden));

        assert_eq!(
            crm_lead_source_to_patient_source(Some("facebook ads")),
            "FACEBOOK_ADS"
        );
        assert_eq!(crm_lead_source_to_patient_source(Some("unknown")), "OTHER");
        assert_eq!(receipt_commission(1_000_000.0, 5.0, 50_000.0), 100_000.0);
        assert_eq!(receipt_commission(0.0, 5.0, 50_000.0), 0.0);
    }

    #[test]
    fn workspaces_and_action_responses_serialize_camel_case() {
        let resp = ActionMutationResponse {
            ok: true,
            id: "org_123".to_owned(),
            status: Some("CONVERTED".to_owned()),
            active: Some(true),
            domain: Some("acme.codexdentist.com".to_owned()),
            setup_email: Some("owner@acme.vn".to_owned()),
            patient_id: Some("pat_1".to_owned()),
            created_count: Some(4),
        };
        let val = serde_json::to_value(&resp).unwrap();
        assert_eq!(val["ok"], true);
        assert_eq!(val["setupEmail"], "owner@acme.vn");
        assert_eq!(val["patientId"], "pat_1");
        assert_eq!(val["createdCount"], 4);

        let crm = CrmWorkspace {
            source: "database",
            can_mutate: true,
            message: None,
            patients: vec![],
            leads: vec![],
            activities: vec![],
        };
        let crm_val = serde_json::to_value(&crm).unwrap();
        assert_eq!(crm_val["source"], "database");
        assert_eq!(crm_val["canMutate"], true);
    }
}
