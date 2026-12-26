use crate::AppState;
use crate::db::{
    AuditLogEntry, generate_id, lock_resources_ordered, to_utc_primitive, write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::permissions::{AppRole, RoleAssignment, ViewKey, can_use_all_clinics, has_any_role};
use crate::security::{extract_client_ip, extract_hostname, hash_password};
use crate::session::{
    AppSession, AppSessionClinic, AuthContext, SESSION_TTL_SECONDS, format_session_set_cookie,
    generate_session_id, hash_session_token, sign_session_cookie, unix_millis,
};
use axum::Json;
use axum::extract::State;
use axum::http::header::{HeaderValue, SET_COOKIE, USER_AGENT};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use subtle::ConstantTimeEq;
use time::macros::{offset, time};
use time::{Date, Duration, Month, OffsetDateTime, PrimitiveDateTime, UtcOffset};
use tokio_postgres::{Client, IsolationLevel, Transaction};
use zeroize::Zeroizing;

const MAX_ID_LEN: usize = 128;
const MAX_CODE_LEN: usize = 64;
const MAX_SHORT_TEXT_LEN: usize = 200;
const MAX_TITLE_LEN: usize = 300;
const MAX_BODY_LEN: usize = 10_000;
const MAX_URL_LEN: usize = 2_000;
const MAX_EMAIL_LEN: usize = 254;
const MAX_PASSWORD_LEN: usize = 512;
const MIN_RESET_PASSWORD_LEN: usize = 10;
const MIN_SIGNUP_PASSWORD_LEN: usize = 12;
const TRIAL_DURATION_DAYS: i64 = 30;
const FIRST_RUN_LOCK_ID: i64 = 2_026_072_701;

const MUTABLE_LEARNING_ROLES: &[AppRole] =
    &[AppRole::Owner, AppRole::AreaManager, AppRole::ClinicManager];

const SELF_LEARNING_ROLES: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::Dentist,
    AppRole::Hygienist,
    AppRole::FrontDesk,
    AppRole::Billing,
];

const MUTABLE_COMMUNITY_ROLES: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::Dentist,
    AppRole::Hygienist,
    AppRole::FrontDesk,
    AppRole::Billing,
];

const MANAGER_ROLES: &[AppRole] = &[AppRole::Owner, AppRole::AreaManager, AppRole::ClinicManager];

const PORTAL_STAFF_ROLES: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::FrontDesk,
];

const PORTAL_MUTATE_ROLES: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::FrontDesk,
    AppRole::Patient,
];

const MUTABLE_TASK_ROLES: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::Dentist,
    AppRole::Hygienist,
    AppRole::FrontDesk,
    AppRole::Billing,
];

const LEARNING_TYPES: &[&str] = &["BOOK", "ARTICLE", "VIDEO", "COURSE", "CHECKLIST", "POLICY"];

const ENROLLMENT_STATUSES: &[&str] = &["ASSIGNED", "IN_PROGRESS", "COMPLETED", "EXPIRED"];

const COMMUNITY_POST_TYPES: &[&str] = &[
    "ANNOUNCEMENT",
    "CASE_DISCUSSION",
    "SHIFT_HANDOFF",
    "TRAINING",
    "POLICY",
];

const STAFF_ROLE_STRINGS: &[&str] = &[
    "OWNER",
    "AREA_MANAGER",
    "CLINIC_MANAGER",
    "DENTIST",
    "HYGIENIST",
    "FRONT_DESK",
    "BILLING",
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

// ============================================================================
// Flexible Input Helpers
// ============================================================================

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum FlexibleNumber {
    Int(i64),
    Float(f64),
    Text(String),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum FlexibleBool {
    Bool(bool),
    Text(String),
}

impl FlexibleBool {
    fn as_bool(&self) -> bool {
        match self {
            Self::Bool(v) => *v,
            Self::Text(raw) => matches!(
                raw.trim().to_lowercase().as_str(),
                "on" | "true" | "1" | "yes"
            ),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum TagsInput {
    List(Vec<String>),
    Text(String),
}

// ============================================================================
// 1. Learning Workspace & Actions DTOs
// ============================================================================

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LearningClinicOption {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LearningUserOption {
    pub id: String,
    pub full_name: String,
    pub role: String,
    pub active: bool,
    pub clinic_ids: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LearningAssetSummary {
    pub id: String,
    pub content_id: String,
    pub uploaded_by_name: Option<String>,
    pub kind: &'static str,
    pub title: String,
    pub file_name: Option<String>,
    pub mime_type: Option<String>,
    pub url: String,
    pub size_bytes: Option<i32>,
    pub preview_url: Option<String>,
    pub thumbnail_url: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LearningContentSummary {
    pub id: String,
    pub clinic_id: Option<String>,
    pub author_name: Option<String>,
    pub code: String,
    #[serde(rename = "type")]
    pub content_type: String,
    pub title: String,
    pub summary: Option<String>,
    pub body: Option<String>,
    pub media_url: Option<String>,
    pub duration_minutes: Option<i32>,
    pub published_at: Option<String>,
    pub active: bool,
    pub assets: Vec<LearningAssetSummary>,
    pub enrollment_count: usize,
    pub completed_count: usize,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LearningEnrollmentSummary {
    pub id: String,
    pub clinic_id: Option<String>,
    pub content_id: String,
    pub content_code: String,
    pub content_title: String,
    pub content_type: String,
    pub user_id: String,
    pub user_name: String,
    pub assigned_by_name: Option<String>,
    pub status: String,
    pub assigned_at: String,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
    pub score: Option<f64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LearningWorkspace {
    pub source: &'static str,
    pub can_mutate: bool,
    pub can_self_update: bool,
    pub message: Option<String>,
    pub clinics: Vec<LearningClinicOption>,
    pub users: Vec<LearningUserOption>,
    pub contents: Vec<LearningContentSummary>,
    pub enrollments: Vec<LearningEnrollmentSummary>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LearningResourceInput {
    pub kind: Option<String>,
    pub title: Option<String>,
    pub url: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateLearningContentRequest {
    #[serde(rename = "type")]
    pub content_type: String,
    pub title: String,
    pub code: Option<String>,
    pub clinic_id: Option<String>,
    pub summary: Option<String>,
    pub body: Option<String>,
    pub media_url: Option<String>,
    pub duration_minutes: Option<FlexibleNumber>,
    pub published: Option<FlexibleBool>,
    pub resources: Option<Vec<LearningResourceInput>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateLearningContentResponse {
    pub ok: bool,
    pub content_id: String,
    pub code: String,
    #[serde(rename = "type")]
    pub content_type: &'static str,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssignLearningContentRequest {
    pub content_id: String,
    pub user_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssignLearningContentResponse {
    pub ok: bool,
    pub enrollment_id: String,
    pub content_id: String,
    pub user_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateLearningEnrollmentStatusRequest {
    pub enrollment_id: String,
    pub status: String,
    pub score: Option<FlexibleNumber>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateLearningEnrollmentStatusResponse {
    pub ok: bool,
    pub enrollment_id: String,
    pub status: &'static str,
    pub score: Option<f64>,
}

// ============================================================================
// 2. Community Workspace & Actions DTOs
// ============================================================================

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommunityClinicOption {
    pub id: String,
    pub name: String,
    pub city: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommunityCommentSummary {
    pub id: String,
    pub author: String,
    pub body: String,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommunityPostSummary {
    pub id: String,
    #[serde(rename = "type")]
    pub post_type: &'static str,
    pub author: String,
    pub clinic: String,
    pub clinic_id: Option<String>,
    pub title: String,
    pub body: String,
    pub tags: Vec<String>,
    pub replies: usize,
    pub created_at: String,
    pub comments: Vec<CommunityCommentSummary>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommunityWorkspace {
    pub source: &'static str,
    pub can_mutate: bool,
    pub message: Option<String>,
    pub clinics: Vec<CommunityClinicOption>,
    pub posts: Vec<CommunityPostSummary>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateCommunityPostRequest {
    pub title: String,
    pub body: String,
    #[serde(rename = "type")]
    pub post_type: String,
    pub tags: Option<TagsInput>,
    pub clinic_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateCommunityPostResponse {
    pub ok: bool,
    pub post_id: String,
    #[serde(rename = "type")]
    pub post_type: &'static str,
    pub clinic_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddCommunityCommentRequest {
    pub post_id: String,
    pub body: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddCommunityCommentResponse {
    pub ok: bool,
    pub comment_id: String,
    pub post_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteCommunityPostRequest {
    pub post_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteCommunityPostResponse {
    pub ok: bool,
    pub post_id: String,
}

// ============================================================================
// 3. Patient Portal Workspace & Actions DTOs
// ============================================================================

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortalPatientSummary {
    pub id: String,
    pub name: String,
    pub clinic_id: String,
    pub clinic: String,
    pub phone: String,
    pub email: Option<String>,
    pub consent: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortalAppointmentSummary {
    pub id: String,
    pub time: String,
    pub patient: String,
    pub patient_id: String,
    pub clinic_id: String,
    pub provider: String,
    pub provider_id: String,
    pub room: String,
    pub chair_id: Option<String>,
    pub procedure: String,
    pub status: &'static str,
    pub duration: i64,
    pub starts_at: String,
    pub ends_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortalInvoiceSummary {
    pub id: String,
    pub patient: String,
    pub patient_id: String,
    pub clinic_id: String,
    pub amount: f64,
    pub paid_amount: f64,
    pub status: &'static str,
    pub due: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortalTreatmentPlanSummary {
    pub id: String,
    pub patient: String,
    pub patient_id: String,
    pub clinic_id: String,
    pub title: String,
    pub phase: String,
    pub status: &'static str,
    pub estimated_cost: f64,
    pub patient_share: f64,
    pub tasks: Vec<String>,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortalPatientFileSummary {
    pub id: String,
    pub category: String,
    pub title: String,
    pub file_name: Option<String>,
    pub mime_type: Option<String>,
    pub url: String,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortalTreatmentServiceSummary {
    pub id: String,
    pub service_code: String,
    pub service_name: String,
    pub target_summary: Option<String>,
    pub status: String,
    pub final_price: f64,
    pub current_progress_percent: f64,
    pub collected_amount: f64,
    pub remaining_amount: f64,
    pub updated_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PatientPortalWorkspace {
    pub source: &'static str,
    pub can_mutate: bool,
    pub message: Option<String>,
    pub patient: Option<PortalPatientSummary>,
    pub appointments: Vec<PortalAppointmentSummary>,
    pub invoices: Vec<PortalInvoiceSummary>,
    pub outstanding_balance: f64,
    pub treatment_plans: Vec<PortalTreatmentPlanSummary>,
    pub patient_files: Vec<PortalPatientFileSummary>,
    pub treatment_services: Vec<PortalTreatmentServiceSummary>,
}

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
pub struct PayPortalInvoiceRequest {
    pub invoice_no: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PayPortalInvoiceResponse {
    pub ok: bool,
    pub invoice_no: String,
    pub receipt_no: String,
    pub amount: f64,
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

// ============================================================================
// 4. Notifications & Dashboard Actions DTOs
// ============================================================================

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateInAppNotificationRequest {
    pub subject: String,
    pub body: String,
    pub action_url: Option<String>,
    pub priority: Option<String>,
    #[serde(default)]
    pub target_user_ids: Vec<String>,
    #[serde(default)]
    pub target_roles: Vec<String>,
    #[serde(default)]
    pub target_clinic_ids: Vec<String>,
    #[serde(default)]
    pub target_chain_ids: Vec<String>,
    pub target_system: Option<FlexibleBool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateInAppNotificationResponse {
    pub ok: bool,
    pub recipient_count: usize,
    pub priority: &'static str,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateWorkItemRequest {
    pub title: String,
    pub detail: Option<String>,
    pub patient_id: Option<String>,
    pub assigned_to_id: Option<String>,
    pub clinic_id: Option<String>,
    pub priority: Option<String>,
    pub due_at: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateWorkItemResponse {
    pub ok: bool,
    pub work_item_id: String,
    pub clinic_id: Option<String>,
    pub priority: &'static str,
    pub status: &'static str,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompleteWorkItemRequest {
    pub work_item_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompleteWorkItemResponse {
    pub ok: bool,
    pub work_item_id: String,
    pub status: &'static str,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetryFailedNotificationRequest {
    pub notification_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RetryFailedNotificationResponse {
    pub ok: bool,
    pub notification_id: String,
    pub status: &'static str,
}

// ============================================================================
// 5. Public Auth & Provisioning DTOs
// ============================================================================

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResetPasswordRequest {
    pub token: String,
    pub password: String,
    pub confirm_password: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResetPasswordResponse {
    pub ok: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignupTrialRequest {
    pub clinic_name: String,
    pub city: String,
    pub owner_full_name: String,
    pub owner_email: String,
    pub password: String,
    pub password_confirmation: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupInitialRequest {
    pub organization_name: String,
    pub clinic_name: String,
    pub city: String,
    pub address: String,
    pub owner_full_name: String,
    pub owner_email: String,
    pub password: String,
    pub password_confirmation: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvisionedWorkspaceResponse {
    pub ok: bool,
    pub session: AppSession,
    pub organization_id: String,
    pub organization_slug: String,
    pub clinic_id: String,
    pub workspace_expires_at: Option<i64>,
}

// ============================================================================
// SECTION 1: LEARNING WORKSPACE & ACTIONS
// ============================================================================

pub async fn learning_workspace(
    State(state): State<AppState>,
    auth: AuthContext,
) -> ApiResult<Json<LearningWorkspace>> {
    auth.require_view(ViewKey::Learning)?;

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let role_ctx = auth.session.role_context();

    let db = state.pool.get().await?;

    let clinic_rows = db
        .query(
            r#"SELECT "id", "name"
               FROM "Clinic"
               WHERE "organizationId" = $1
                 AND "id" = ANY($2)
               ORDER BY "name" ASC"#,
            &[org_id, clinic_ids],
        )
        .await?;

    let clinics: Vec<LearningClinicOption> = clinic_rows
        .into_iter()
        .map(|row| LearningClinicOption {
            id: row.get(0),
            name: row.get(1),
        })
        .collect();

    let user_rows = db
        .query(
            r#"SELECT u."id", u."fullName", u."role"::text, u."active"
               FROM "User" u
               WHERE u."organizationId" = $1
                 AND u."active" = true
                 AND u."role" <> 'PATIENT'::"UserRole"
                 AND EXISTS (
                     SELECT 1
                     FROM "UserClinic" uc
                     WHERE uc."userId" = u."id"
                       AND uc."clinicId" = ANY($2)
                 )
               ORDER BY u."fullName" ASC"#,
            &[org_id, clinic_ids],
        )
        .await?;

    let user_ids: Vec<String> = user_rows.iter().map(|r| r.get(0)).collect();
    let mut user_clinic_map: HashMap<String, Vec<String>> = HashMap::new();
    if !user_ids.is_empty() {
        let uc_rows = db
            .query(
                r#"SELECT "userId", "clinicId"
                   FROM "UserClinic"
                   WHERE "userId" = ANY($1)"#,
                &[&user_ids],
            )
            .await?;
        for row in uc_rows {
            let uid: String = row.get(0);
            let cid: String = row.get(1);
            user_clinic_map.entry(uid).or_default().push(cid);
        }
    }

    let users: Vec<LearningUserOption> = user_rows
        .into_iter()
        .map(|row| {
            let id: String = row.get(0);
            let cids = user_clinic_map.remove(&id).unwrap_or_default();
            LearningUserOption {
                id,
                full_name: row.get(1),
                role: row.get(2),
                active: row.get(3),
                clinic_ids: cids,
            }
        })
        .collect();

    let content_rows = db
        .query(
            r#"SELECT
                   lc."id",
                   lc."clinicId",
                   a."fullName",
                   lc."code",
                   lc."type"::text,
                   lc."title",
                   lc."summary",
                   lc."body",
                   lc."mediaUrl",
                   lc."durationMinutes",
                   lc."publishedAt",
                   lc."active",
                   lc."createdAt"
               FROM "LearningContent" lc
               LEFT JOIN "User" a ON a."id" = lc."authorId"
               WHERE lc."organizationId" = $1
                 AND (lc."clinicId" IS NULL OR lc."clinicId" = ANY($2))
               ORDER BY lc."active" DESC, lc."createdAt" DESC
               LIMIT 120"#,
            &[org_id, clinic_ids],
        )
        .await?;

    let content_ids: Vec<String> = content_rows.iter().map(|r| r.get(0)).collect();
    let mut assets_by_content: HashMap<String, Vec<LearningAssetSummary>> = HashMap::new();
    let mut enrollment_counts: HashMap<String, (usize, usize)> = HashMap::new();

    if !content_ids.is_empty() {
        let asset_rows = db
            .query(
                r#"SELECT
                       la."id",
                       la."contentId",
                       u."fullName",
                       la."kind",
                       la."title",
                       la."fileName",
                       la."mimeType",
                       la."url",
                       la."sizeBytes",
                       la."previewUrl",
                       la."thumbnailUrl",
                       la."createdAt"
                   FROM "LearningAsset" la
                   LEFT JOIN "User" u ON u."id" = la."uploadedById"
                   WHERE la."organizationId" = $1
                     AND la."contentId" = ANY($2)
                   ORDER BY la."createdAt" ASC"#,
                &[org_id, &content_ids],
            )
            .await?;

        for row in asset_rows {
            let content_id: String = row.get(1);
            let kind_raw: String = row.get(3);
            let created_at: PrimitiveDateTime = row.get(11);
            assets_by_content
                .entry(content_id.clone())
                .or_default()
                .push(LearningAssetSummary {
                    id: row.get(0),
                    content_id,
                    uploaded_by_name: row.get(2),
                    kind: normalize_asset_kind(&kind_raw),
                    title: row.get(4),
                    file_name: row.get(5),
                    mime_type: row.get(6),
                    url: row.get(7),
                    size_bytes: row.get(8),
                    preview_url: row.get(9),
                    thumbnail_url: row.get(10),
                    created_at: format_vietnam_short_datetime(created_at.assume_utc()),
                });
        }

        let count_rows = db
            .query(
                r#"SELECT
                       "contentId",
                       COUNT(*)::bigint,
                       COUNT(*) FILTER (WHERE "status" = 'COMPLETED'::"LearningEnrollmentStatus")::bigint
                   FROM "LearningEnrollment"
                   WHERE "organizationId" = $1
                     AND "contentId" = ANY($2)
                   GROUP BY "contentId""#,
                &[org_id, &content_ids],
            )
            .await?;

        for row in count_rows {
            let cid: String = row.get(0);
            let total: i64 = row.get(1);
            let completed: i64 = row.get(2);
            enrollment_counts.insert(
                cid,
                (
                    usize::try_from(total).unwrap_or(0),
                    usize::try_from(completed).unwrap_or(0),
                ),
            );
        }
    }

    let contents: Vec<LearningContentSummary> = content_rows
        .into_iter()
        .map(|row| {
            let id: String = row.get(0);
            let published_at: Option<PrimitiveDateTime> = row.get(10);
            let created_at: PrimitiveDateTime = row.get(12);
            let (enrollment_count, completed_count) =
                enrollment_counts.get(&id).copied().unwrap_or((0, 0));
            let assets = assets_by_content.remove(&id).unwrap_or_default();
            LearningContentSummary {
                id,
                clinic_id: row.get(1),
                author_name: row.get(2),
                code: row.get(3),
                content_type: row.get(4),
                title: row.get(5),
                summary: row.get(6),
                body: row.get(7),
                media_url: row.get(8),
                duration_minutes: row.get(9),
                published_at: published_at.map(|dt| format_vietnam_short_date(dt.assume_utc())),
                active: row.get(11),
                assets,
                enrollment_count,
                completed_count,
                created_at: format_vietnam_short_datetime(created_at.assume_utc()),
            }
        })
        .collect();

    let enrollment_rows = db
        .query(
            r#"SELECT
                   le."id",
                   le."clinicId",
                   le."contentId",
                   lc."code",
                   lc."title",
                   lc."type"::text,
                   le."userId",
                   u."fullName",
                   ab."fullName",
                   le."status"::text,
                   le."assignedAt",
                   le."startedAt",
                   le."completedAt",
                   le."score"::float8
               FROM "LearningEnrollment" le
               JOIN "LearningContent" lc ON lc."id" = le."contentId"
               JOIN "User" u ON u."id" = le."userId"
               LEFT JOIN "User" ab ON ab."id" = le."assignedById"
               WHERE le."organizationId" = $1
                 AND (le."clinicId" IS NULL OR le."clinicId" = ANY($2))
               ORDER BY le."assignedAt" DESC
               LIMIT 200"#,
            &[org_id, clinic_ids],
        )
        .await?;

    let enrollments: Vec<LearningEnrollmentSummary> = enrollment_rows
        .into_iter()
        .map(|row| {
            let assigned_at: PrimitiveDateTime = row.get(10);
            let started_at: Option<PrimitiveDateTime> = row.get(11);
            let completed_at: Option<PrimitiveDateTime> = row.get(12);
            LearningEnrollmentSummary {
                id: row.get(0),
                clinic_id: row.get(1),
                content_id: row.get(2),
                content_code: row.get(3),
                content_title: row.get(4),
                content_type: row.get(5),
                user_id: row.get(6),
                user_name: row.get(7),
                assigned_by_name: row.get(8),
                status: row.get(9),
                assigned_at: format_vietnam_short_datetime(assigned_at.assume_utc()),
                started_at: started_at.map(|dt| format_vietnam_short_datetime(dt.assume_utc())),
                completed_at: completed_at.map(|dt| format_vietnam_short_datetime(dt.assume_utc())),
                score: row.get(13),
            }
        })
        .collect();

    Ok(Json(LearningWorkspace {
        source: "database",
        can_mutate: has_any_role(role_ctx, MUTABLE_LEARNING_ROLES),
        can_self_update: has_any_role(role_ctx, SELF_LEARNING_ROLES),
        message: None,
        clinics,
        users,
        contents,
        enrollments,
    }))
}

pub async fn create_learning_content(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateLearningContentRequest>,
) -> ApiResult<(StatusCode, Json<CreateLearningContentResponse>)> {
    auth.require_view(ViewKey::Learning)?;
    if !has_any_role(auth.session.role_context(), MUTABLE_LEARNING_ROLES) {
        return Err(ApiError::Forbidden);
    }

    let content_type = normalize_learning_type(&payload.content_type)
        .ok_or(ApiError::BadRequest("Unsupported learning content type."))?;
    let title = require_non_empty(&payload.title, MAX_TITLE_LEN, "Content title is required.")?;
    let summary = normalize_optional(payload.summary.as_deref(), MAX_BODY_LEN)?;
    let duration_minutes = parse_optional_nonneg_i32(payload.duration_minutes.as_ref())?;
    let (resource_lines, first_resource_url) =
        format_learning_resources(payload.resources.as_deref().unwrap_or(&[]))?;
    let base_body = normalize_optional(payload.body.as_deref(), MAX_BODY_LEN)?;
    let combined_body = combine_learning_body(base_body, resource_lines);
    let raw_media_url =
        normalize_optional(payload.media_url.as_deref(), MAX_URL_LEN)?.or(first_resource_url);
    let media_url = validate_optional_safe_url(raw_media_url)?;
    let clinic_id = normalize_scoped_clinic_id(payload.clinic_id.as_deref(), &auth)?;

    let raw_code =
        normalize_optional(payload.code.as_deref(), MAX_CODE_LEN)?.map(|s| s.to_uppercase());
    let published = payload
        .published
        .as_ref()
        .is_some_and(FlexibleBool::as_bool);

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());
    let published_at = if published { Some(now) } else { None };

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    if let Some(ref cid) = clinic_id {
        ensure_active_clinic(&tx, org_id, cid).await?;
    }

    let code = match raw_code {
        Some(explicit) => explicit,
        None => next_learning_content_code(&tx, org_id, content_type).await?,
    };

    let content_id = generate_id("lrn_")?;
    let row = tx
        .query_one(
            r#"INSERT INTO "LearningContent" (
                   "id", "organizationId", "clinicId", "authorId", "code", "type",
                   "title", "summary", "body", "mediaUrl", "durationMinutes",
                   "publishedAt", "active", "createdAt", "updatedAt"
               )
               VALUES (
                   $1, $2, $3, $4, $5, $6::"LearningContentType",
                   $7, $8, $9, $10, $11,
                   $12, true, $13, $13
               )
               ON CONFLICT ("organizationId", "code") DO UPDATE
               SET "clinicId" = EXCLUDED."clinicId",
                   "type" = EXCLUDED."type",
                   "title" = EXCLUDED."title",
                   "summary" = EXCLUDED."summary",
                   "body" = EXCLUDED."body",
                   "mediaUrl" = EXCLUDED."mediaUrl",
                   "durationMinutes" = EXCLUDED."durationMinutes",
                   "publishedAt" = EXCLUDED."publishedAt",
                   "active" = true,
                   "updatedAt" = $13
               RETURNING "id""#,
            &[
                &content_id,
                org_id,
                &clinic_id,
                &actor_id,
                &code,
                &content_type,
                &title,
                &summary,
                &combined_body,
                &media_url,
                &duration_minutes,
                &published_at,
                &now,
            ],
        )
        .await?;
    let saved_id: String = row.get(0);

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "learning.content_upserted",
            entity_type: "LearningContent",
            entity_id: Some(&saved_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "code": code,
                "type": content_type,
                "assetCount": 0,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(CreateLearningContentResponse {
            ok: true,
            content_id: saved_id,
            code,
            content_type,
        }),
    ))
}

pub async fn assign_learning_content(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<AssignLearningContentRequest>,
) -> ApiResult<(StatusCode, Json<AssignLearningContentResponse>)> {
    auth.require_view(ViewKey::Learning)?;
    if !has_any_role(auth.session.role_context(), MUTABLE_LEARNING_ROLES) {
        return Err(ApiError::Forbidden);
    }

    let content_id = require_non_empty(&payload.content_id, MAX_ID_LEN, "Content ID is required.")?;
    let user_id = require_non_empty(&payload.user_id, MAX_ID_LEN, "User ID is required.")?;

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let content_row = tx
        .query_opt(
            r#"SELECT "id", "clinicId", "title"
               FROM "LearningContent"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "active" = true
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($3))"#,
            &[&content_id, org_id, clinic_ids],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let content_clinic_id: Option<String> = content_row.get(1);
    let content_title: String = content_row.get(2);

    let user_row = tx
        .query_opt(
            r#"SELECT
                   u."id",
                   u."email",
                   (
                       SELECT uc."clinicId"
                       FROM "UserClinic" uc
                       WHERE uc."userId" = u."id"
                         AND uc."clinicId" = ANY($3)
                       ORDER BY uc."clinicId" ASC
                       LIMIT 1
                   )
               FROM "User" u
               WHERE u."id" = $1
                 AND u."organizationId" = $2
                 AND u."active" = true
                 AND EXISTS (
                     SELECT 1
                     FROM "UserClinic" uc
                     WHERE uc."userId" = u."id"
                       AND uc."clinicId" = ANY($3)
                 )"#,
            &[&user_id, org_id, clinic_ids],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let user_email: String = user_row.get(1);
    let user_clinic_id: Option<String> = user_row.get(2);
    let resolved_clinic_id = content_clinic_id
        .or(user_clinic_id)
        .or_else(|| auth.session.active_clinic_id.clone());

    let new_enrollment_id = generate_id("lenr_")?;
    let enrollment_row = tx
        .query_one(
            r#"INSERT INTO "LearningEnrollment" (
                   "id", "organizationId", "clinicId", "contentId", "userId",
                   "assignedById", "status", "assignedAt"
               )
               VALUES (
                   $1, $2, $3, $4, $5,
                   $6, 'ASSIGNED'::"LearningEnrollmentStatus", $7
               )
               ON CONFLICT ("contentId", "userId") DO UPDATE
               SET "clinicId" = EXCLUDED."clinicId",
                   "status" = 'ASSIGNED'::"LearningEnrollmentStatus",
                   "assignedById" = EXCLUDED."assignedById",
                   "assignedAt" = $7,
                   "startedAt" = NULL,
                   "completedAt" = NULL,
                   "score" = NULL
               RETURNING "id""#,
            &[
                &new_enrollment_id,
                org_id,
                &resolved_clinic_id,
                &content_id,
                &user_id,
                &actor_id,
                &now,
            ],
        )
        .await?;
    let enrollment_id: String = enrollment_row.get(0);

    let notification_id = generate_id("ntf_")?;
    let subject = "Bài đào tạo mới";
    let body = format!("Bạn được giao bài đào tạo: {content_title}.");
    let notif_meta = json!({
        "contentId": content_id,
        "enrollmentId": enrollment_id,
    });
    tx.execute(
        r#"INSERT INTO "Notification" (
               "id", "organizationId", "clinicId", "userId", "channel", "status",
               "templateKey", "recipient", "subject", "body", "scheduledAt",
               "metadata", "createdAt", "updatedAt"
           )
           VALUES (
               $1, $2, $3, $4, 'IN_APP'::"NotificationChannel", 'SCHEDULED'::"NotificationStatus",
               'LEARNING_ASSIGNMENT', $5, $6, $7, $8,
               $9, $8, $8
           )"#,
        &[
            &notification_id,
            org_id,
            &resolved_clinic_id,
            &user_id,
            &user_email,
            &subject,
            &body,
            &now,
            &notif_meta,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "learning.content_assigned",
            entity_type: "LearningEnrollment",
            entity_id: Some(&enrollment_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "contentId": content_id,
                "userId": user_id,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(AssignLearningContentResponse {
            ok: true,
            enrollment_id,
            content_id,
            user_id,
        }),
    ))
}

pub async fn update_learning_enrollment_status(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateLearningEnrollmentStatusRequest>,
) -> ApiResult<Json<UpdateLearningEnrollmentStatusResponse>> {
    auth.require_view(ViewKey::Learning)?;
    let role_ctx = auth.session.role_context();
    if !has_any_role(role_ctx, SELF_LEARNING_ROLES) {
        return Err(ApiError::Forbidden);
    }

    let enrollment_id = require_non_empty(
        &payload.enrollment_id,
        MAX_ID_LEN,
        "Enrollment ID is required.",
    )?;
    let status = normalize_enrollment_status(&payload.status)
        .ok_or(ApiError::BadRequest("Invalid enrollment status."))?;
    let score = parse_optional_score(payload.score.as_ref())?;

    let can_mutate = has_any_role(role_ctx, MUTABLE_LEARNING_ROLES);
    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let existing = if can_mutate {
        tx.query_opt(
            r#"SELECT "id", "startedAt", "completedAt", "score"::float8
               FROM "LearningEnrollment"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($3) OR "userId" = $4)"#,
            &[&enrollment_id, org_id, clinic_ids, &auth.session.user_id],
        )
        .await?
    } else {
        tx.query_opt(
            r#"SELECT "id", "startedAt", "completedAt", "score"::float8
               FROM "LearningEnrollment"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "userId" = $3"#,
            &[&enrollment_id, org_id, &auth.session.user_id],
        )
        .await?
    }
    .ok_or(ApiError::NotFound)?;

    let prev_started_at: Option<PrimitiveDateTime> = existing.get(1);
    let prev_completed_at: Option<PrimitiveDateTime> = existing.get(2);
    let prev_score: Option<f64> = existing.get(3);

    let next_started_at = if status == "IN_PROGRESS" {
        Some(now)
    } else {
        prev_started_at
    };
    let next_completed_at = match status {
        "COMPLETED" => Some(now),
        "ASSIGNED" => None,
        _ => prev_completed_at,
    };
    let next_score = if status == "COMPLETED" {
        score.or(prev_score)
    } else {
        prev_score
    };

    tx.execute(
        r#"UPDATE "LearningEnrollment"
           SET "status" = $1::"LearningEnrollmentStatus",
               "startedAt" = $2,
               "completedAt" = $3,
               "score" = $4::float8::numeric(5, 2)
           WHERE "id" = $5
             AND "organizationId" = $6"#,
        &[
            &status,
            &next_started_at,
            &next_completed_at,
            &next_score,
            &enrollment_id,
            org_id,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "learning.enrollment_updated",
            entity_type: "LearningEnrollment",
            entity_id: Some(&enrollment_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "status": status,
                "score": score,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(UpdateLearningEnrollmentStatusResponse {
        ok: true,
        enrollment_id,
        status,
        score: next_score,
    }))
}

// ============================================================================
// SECTION 2: COMMUNITY WORKSPACE & ACTIONS
// ============================================================================

pub async fn community_workspace(
    State(state): State<AppState>,
    auth: AuthContext,
) -> ApiResult<Json<CommunityWorkspace>> {
    auth.require_view(ViewKey::Community)?;

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let role_ctx = auth.session.role_context();

    let db = state.pool.get().await?;

    let clinic_rows = db
        .query(
            r#"SELECT "id", "name", "city"
               FROM "Clinic"
               WHERE "organizationId" = $1
                 AND "id" = ANY($2)
               ORDER BY "name" ASC"#,
            &[org_id, clinic_ids],
        )
        .await?;

    let clinics: Vec<CommunityClinicOption> = clinic_rows
        .into_iter()
        .map(|row| CommunityClinicOption {
            id: row.get(0),
            name: row.get(1),
            city: row.get(2),
        })
        .collect();

    let post_rows = db
        .query(
            r#"SELECT
                   p."id",
                   p."type"::text,
                   u."fullName",
                   c."name",
                   p."clinicId",
                   p."title",
                   p."body",
                   COALESCE(p."tags", ARRAY[]::text[]),
                   p."createdAt"
               FROM "CommunityPost" p
               JOIN "User" u ON u."id" = p."authorId"
               LEFT JOIN "Clinic" c ON c."id" = p."clinicId"
               WHERE p."organizationId" = $1
                 AND (p."clinicId" IS NULL OR p."clinicId" = ANY($2))
               ORDER BY p."createdAt" DESC
               LIMIT 24"#,
            &[org_id, clinic_ids],
        )
        .await?;

    let post_ids: Vec<String> = post_rows.iter().map(|r| r.get(0)).collect();
    let mut comments_by_post: HashMap<String, Vec<CommunityCommentSummary>> = HashMap::new();

    if !post_ids.is_empty() {
        let comment_rows = db
            .query(
                r#"SELECT sub."id", sub."postId", sub."authorName", sub."body", sub."createdAt"
                   FROM (
                       SELECT
                           pc."id",
                           pc."postId",
                           u."fullName" AS "authorName",
                           pc."body",
                           pc."createdAt",
                           ROW_NUMBER() OVER (
                               PARTITION BY pc."postId"
                               ORDER BY pc."createdAt" DESC
                           ) AS rn
                       FROM "PostComment" pc
                       JOIN "User" u ON u."id" = pc."authorId"
                       WHERE pc."postId" = ANY($1)
                   ) sub
                   WHERE sub.rn <= 3
                   ORDER BY sub."createdAt" DESC"#,
                &[&post_ids],
            )
            .await?;

        for row in comment_rows {
            let pid: String = row.get(1);
            let created_at: PrimitiveDateTime = row.get(4);
            comments_by_post
                .entry(pid)
                .or_default()
                .push(CommunityCommentSummary {
                    id: row.get(0),
                    author: row.get(2),
                    body: row.get(3),
                    created_at: format_vietnam_medium_datetime(created_at.assume_utc()),
                });
        }
    }

    let posts: Vec<CommunityPostSummary> = post_rows
        .into_iter()
        .map(|row| {
            let id: String = row.get(0);
            let post_type_raw: String = row.get(1);
            let clinic_name: Option<String> = row.get(3);
            let created_at: PrimitiveDateTime = row.get(8);
            let comments = comments_by_post.remove(&id).unwrap_or_default();
            let replies = comments.len();
            CommunityPostSummary {
                id,
                post_type: post_type_label(&post_type_raw),
                author: row.get(2),
                clinic: clinic_name.unwrap_or_else(|| "All clinics".to_owned()),
                clinic_id: row.get(4),
                title: row.get(5),
                body: row.get(6),
                tags: row.get(7),
                replies,
                created_at: format_vietnam_medium_datetime(created_at.assume_utc()),
                comments,
            }
        })
        .collect();

    let message = if posts.is_empty() {
        Some("Chưa có dữ liệu trong phạm vi hiện tại.".to_owned())
    } else {
        None
    };

    Ok(Json(CommunityWorkspace {
        source: "database",
        can_mutate: has_any_role(role_ctx, MUTABLE_COMMUNITY_ROLES),
        message,
        clinics,
        posts,
    }))
}

pub async fn create_community_post(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateCommunityPostRequest>,
) -> ApiResult<(StatusCode, Json<CreateCommunityPostResponse>)> {
    auth.require_view(ViewKey::Community)?;
    if !has_any_role(auth.session.role_context(), MUTABLE_COMMUNITY_ROLES) {
        return Err(ApiError::Forbidden);
    }

    let title = require_non_empty(&payload.title, MAX_TITLE_LEN, "Post title is required.")?;
    let body = require_non_empty(&payload.body, MAX_BODY_LEN, "Post body is required.")?;
    let post_type = normalize_post_type(&payload.post_type)
        .ok_or(ApiError::BadRequest("Unsupported community post type."))?;
    let tags = parse_lowercase_tags(payload.tags.as_ref(), 6);
    let clinic_id = normalize_scoped_clinic_id(payload.clinic_id.as_deref(), &auth)?;

    let org_id = &auth.session.organization_id;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    if let Some(ref cid) = clinic_id {
        ensure_active_clinic(&tx, org_id, cid).await?;
    }

    let author_exists = tx
        .query_opt(
            r#"SELECT "id"
               FROM "User"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "active" = true"#,
            &[&auth.session.user_id, org_id],
        )
        .await?;
    if author_exists.is_none() {
        return Err(ApiError::Unauthorized);
    }

    let post_id = generate_id("post_")?;
    tx.execute(
        r#"INSERT INTO "CommunityPost" (
               "id", "organizationId", "clinicId", "authorId", "type",
               "title", "body", "tags", "createdAt", "updatedAt"
           )
           VALUES (
               $1, $2, $3, $4, $5::"PostType",
               $6, $7, $8, $9, $9
           )"#,
        &[
            &post_id,
            org_id,
            &clinic_id,
            &auth.session.user_id,
            &post_type,
            &title,
            &body,
            &tags,
            &now,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: Some(&auth.session.user_id),
            action: "community_post.created",
            entity_type: "CommunityPost",
            entity_id: Some(&post_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "clinicId": clinic_id,
                "type": post_type,
                "tags": tags,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(CreateCommunityPostResponse {
            ok: true,
            post_id,
            post_type,
            clinic_id,
        }),
    ))
}

pub async fn add_community_comment(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<AddCommunityCommentRequest>,
) -> ApiResult<(StatusCode, Json<AddCommunityCommentResponse>)> {
    auth.require_view(ViewKey::Community)?;
    if !has_any_role(auth.session.role_context(), MUTABLE_COMMUNITY_ROLES) {
        return Err(ApiError::Forbidden);
    }

    let post_id = require_non_empty(&payload.post_id, MAX_ID_LEN, "Post ID is required.")?;
    let body = require_non_empty(&payload.body, MAX_BODY_LEN, "Comment body is required.")?;

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let post_exists = tx
        .query_opt(
            r#"SELECT "id"
               FROM "CommunityPost"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($3))"#,
            &[&post_id, org_id, clinic_ids],
        )
        .await?;
    if post_exists.is_none() {
        return Err(ApiError::NotFound);
    }

    let author_exists = tx
        .query_opt(
            r#"SELECT "id"
               FROM "User"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "active" = true"#,
            &[&auth.session.user_id, org_id],
        )
        .await?;
    if author_exists.is_none() {
        return Err(ApiError::Unauthorized);
    }

    let comment_id = generate_id("cmt_")?;
    tx.execute(
        r#"INSERT INTO "PostComment" ("id", "postId", "authorId", "body", "createdAt")
           VALUES ($1, $2, $3, $4, $5)"#,
        &[&comment_id, &post_id, &auth.session.user_id, &body, &now],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: Some(&auth.session.user_id),
            action: "community_comment.created",
            entity_type: "PostComment",
            entity_id: Some(&comment_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "postId": post_id })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(AddCommunityCommentResponse {
            ok: true,
            comment_id,
            post_id,
        }),
    ))
}

pub async fn delete_community_post(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<DeleteCommunityPostRequest>,
) -> ApiResult<Json<DeleteCommunityPostResponse>> {
    auth.require_view(ViewKey::Community)?;
    let role_ctx = auth.session.role_context();
    if !has_any_role(role_ctx, MUTABLE_COMMUNITY_ROLES) {
        return Err(ApiError::Forbidden);
    }

    let post_id = require_non_empty(&payload.post_id, MAX_ID_LEN, "Post ID is required.")?;

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let post_row = tx
        .query_opt(
            r#"SELECT "id", "authorId"
               FROM "CommunityPost"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($3))"#,
            &[&post_id, org_id, clinic_ids],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let author_id: String = post_row.get(1);
    let is_manager = has_any_role(role_ctx, MANAGER_ROLES);
    if !is_manager && author_id != auth.session.user_id {
        return Err(ApiError::Forbidden);
    }

    tx.execute(
        r#"DELETE FROM "PostComment" WHERE "postId" = $1"#,
        &[&post_id],
    )
    .await?;
    tx.execute(
        r#"DELETE FROM "CommunityPost" WHERE "id" = $1 AND "organizationId" = $2"#,
        &[&post_id, org_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "community_post.deleted",
            entity_type: "CommunityPost",
            entity_id: Some(&post_id),
            ip_address: client_ip.as_deref(),
            metadata: None,
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(DeleteCommunityPostResponse { ok: true, post_id }))
}

// ============================================================================
// SECTION 3: PATIENT PORTAL WORKSPACE & ACTIONS (STRICT DIRECT-LINK GUARD)
// ============================================================================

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

async fn resolve_strict_portal_patient_id(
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

pub async fn patient_portal_workspace(
    State(state): State<AppState>,
    auth: AuthContext,
) -> ApiResult<Json<PatientPortalWorkspace>> {
    auth.require_view(ViewKey::PatientApp)?;

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let direct_link_required =
        requires_direct_patient_link(auth.session.role, &auth.effective_roles);

    let db = state.pool.get().await?;

    let patient_row = if direct_link_required {
        db.query_opt(
            r#"SELECT
                   p."id",
                   p."fullName",
                   p."clinicId",
                   c."name",
                   p."phone",
                   p."email",
                   (
                       SELECT pc."status"::text
                       FROM "PatientConsent" pc
                       WHERE pc."patientId" = p."id"
                       ORDER BY pc."createdAt" DESC
                       LIMIT 1
                   )
               FROM "Patient" p
               JOIN "Clinic" c ON c."id" = p."clinicId"
               WHERE p."organizationId" = $1
                 AND p."clinicId" = ANY($2)
                 AND p."portalUserId" = $3
               ORDER BY p."fullName" ASC
               LIMIT 1"#,
            &[org_id, clinic_ids, &auth.session.user_id],
        )
        .await?
    } else {
        db.query_opt(
            r#"SELECT
                   p."id",
                   p."fullName",
                   p."clinicId",
                   c."name",
                   p."phone",
                   p."email",
                   (
                       SELECT pc."status"::text
                       FROM "PatientConsent" pc
                       WHERE pc."patientId" = p."id"
                       ORDER BY pc."createdAt" DESC
                       LIMIT 1
                   )
               FROM "Patient" p
               JOIN "Clinic" c ON c."id" = p."clinicId"
               WHERE p."organizationId" = $1
                 AND p."clinicId" = ANY($2)
               ORDER BY p."fullName" ASC
               LIMIT 1"#,
            &[org_id, clinic_ids],
        )
        .await?
    };

    let Some(patient_row) = patient_row else {
        let message = if direct_link_required {
            "Tài khoản này chưa được liên kết với hồ sơ bệnh nhân."
        } else {
            "Chưa có dữ liệu trong phạm vi hiện tại."
        };
        return Ok(Json(PatientPortalWorkspace {
            source: "database",
            can_mutate: false,
            message: Some(message.to_owned()),
            patient: None,
            appointments: Vec::new(),
            invoices: Vec::new(),
            outstanding_balance: 0.0,
            treatment_plans: Vec::new(),
            patient_files: Vec::new(),
            treatment_services: Vec::new(),
        }));
    };

    let patient_id: String = patient_row.get(0);
    let patient_name: String = patient_row.get(1);
    let patient_clinic_id: String = patient_row.get(2);
    let clinic_name: String = patient_row.get(3);
    let phone: String = patient_row.get(4);
    let email: Option<String> = patient_row.get(5);
    let latest_consent_status: Option<String> = patient_row.get(6);

    let now_dt = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now_dt);

    let appt_rows = db
        .query(
            r#"SELECT
                   a."id",
                   a."startsAt",
                   a."endsAt",
                   a."providerId",
                   u."fullName",
                   a."chairId",
                   ch."name",
                   a."reason",
                   a."status"::text
               FROM "Appointment" a
               JOIN "User" u ON u."id" = a."providerId"
               LEFT JOIN "Chair" ch ON ch."id" = a."chairId"
               WHERE a."patientId" = $1
                 AND a."startsAt" >= $2
                 AND a."status" NOT IN (
                     'CANCELLED'::"AppointmentStatus",
                     'COMPLETED'::"AppointmentStatus",
                     'NO_SHOW'::"AppointmentStatus"
                 )
               ORDER BY a."startsAt" ASC
               LIMIT 6"#,
            &[&patient_id, &now_p],
        )
        .await?;

    let appointments: Vec<PortalAppointmentSummary> = appt_rows
        .into_iter()
        .map(|row| {
            let starts: OffsetDateTime = row.get::<_, PrimitiveDateTime>(1).assume_utc();
            let ends: OffsetDateTime = row.get::<_, PrimitiveDateTime>(2).assume_utc();
            let status_raw: String = row.get(8);
            let chair_name: Option<String> = row.get(6);
            let duration = ((ends - starts).whole_seconds() + 30) / 60;
            PortalAppointmentSummary {
                id: row.get(0),
                time: format_vietnam_medium_datetime(starts),
                patient: patient_name.clone(),
                patient_id: patient_id.clone(),
                clinic_id: patient_clinic_id.clone(),
                provider_id: row.get(3),
                provider: row.get(4),
                chair_id: row.get(5),
                room: chair_name.unwrap_or_else(|| "Unassigned".to_owned()),
                procedure: row.get(7),
                status: appointment_status_label(&status_raw),
                duration: duration.max(0),
                starts_at: format_iso_utc(starts),
                ends_at: format_iso_utc(ends),
            }
        })
        .collect();

    let invoice_rows = db
        .query(
            r#"SELECT "invoiceNo", "amount"::float8, "paidAmount"::float8, "status"::text, "dueDate"
               FROM "Invoice"
               WHERE "patientId" = $1
                 AND "organizationId" = $2
               ORDER BY "dueDate" ASC
               LIMIT 6"#,
            &[&patient_id, org_id],
        )
        .await?;

    let invoices: Vec<PortalInvoiceSummary> = invoice_rows
        .into_iter()
        .map(|row| {
            let status_raw: String = row.get(3);
            let due_dt = row.get::<_, PrimitiveDateTime>(4).assume_utc();
            PortalInvoiceSummary {
                id: row.get(0),
                patient: patient_name.clone(),
                patient_id: patient_id.clone(),
                clinic_id: patient_clinic_id.clone(),
                amount: row.get(1),
                paid_amount: row.get(2),
                status: invoice_status_label(&status_raw, due_dt, now_dt),
                due: format_vietnam_iso_date(due_dt),
            }
        })
        .collect();

    let totals_row = db
        .query_one(
            r#"SELECT
                   COALESCE(SUM("amount"), 0)::float8,
                   COALESCE(SUM("paidAmount"), 0)::float8
               FROM "Invoice"
               WHERE "patientId" = $1
                 AND "organizationId" = $2
                 AND "status" NOT IN ('PAID'::"InvoiceStatus", 'VOID'::"InvoiceStatus")"#,
            &[&patient_id, org_id],
        )
        .await?;
    let total_amount: f64 = totals_row.get(0);
    let total_paid: f64 = totals_row.get(1);
    let outstanding_balance = (total_amount - total_paid).max(0.0);

    let plan_rows = db
        .query(
            r#"SELECT "id", "title", "status"::text, "totalAmount"::float8, "patientDue"::float8, "createdAt"
               FROM "TreatmentPlan"
               WHERE "patientId" = $1
               ORDER BY "updatedAt" DESC
               LIMIT 4"#,
            &[&patient_id],
        )
        .await?;

    let plan_ids: Vec<String> = plan_rows.iter().map(|r| r.get(0)).collect();
    let mut phases_by_plan: HashMap<String, Vec<(String, Vec<String>)>> = HashMap::new();
    if !plan_ids.is_empty() {
        let phase_rows = db
            .query(
                r#"SELECT "treatmentPlanId", "name", COALESCE("procedures", ARRAY[]::text[])
                   FROM "TreatmentPhase"
                   WHERE "treatmentPlanId" = ANY($1)
                   ORDER BY "sequence" ASC"#,
                &[&plan_ids],
            )
            .await?;
        for row in phase_rows {
            let pid: String = row.get(0);
            let name: String = row.get(1);
            let procs: Vec<String> = row.get(2);
            phases_by_plan.entry(pid).or_default().push((name, procs));
        }
    }

    let treatment_plans: Vec<PortalTreatmentPlanSummary> = plan_rows
        .into_iter()
        .map(|row| {
            let pid: String = row.get(0);
            let status_raw: String = row.get(2);
            let created_dt = row.get::<_, PrimitiveDateTime>(5).assume_utc();
            let phases = phases_by_plan.remove(&pid).unwrap_or_default();
            let first_phase = phases
                .first()
                .map(|(n, _)| n.clone())
                .unwrap_or_else(|| "Unphased".to_owned());
            let mut tasks: Vec<String> = phases.into_iter().flat_map(|(_, procs)| procs).collect();
            if tasks.is_empty() {
                tasks.push("No procedures added".to_owned());
            }
            PortalTreatmentPlanSummary {
                id: pid,
                patient: patient_name.clone(),
                patient_id: patient_id.clone(),
                clinic_id: patient_clinic_id.clone(),
                title: row.get(1),
                phase: first_phase,
                status: treatment_status_label(&status_raw),
                estimated_cost: row.get(3),
                patient_share: row.get(4),
                tasks,
                created_at: format_iso_utc(created_dt),
            }
        })
        .collect();

    let file_rows = db
        .query(
            r#"SELECT "id", "category", "title", "fileName", "mimeType", "sourceType", "url", "createdAt"
               FROM "PatientFile"
               WHERE "patientId" = $1
                 AND "organizationId" = $2
               ORDER BY "createdAt" DESC
               LIMIT 8"#,
            &[&patient_id, org_id],
        )
        .await?;

    let patient_files: Vec<PortalPatientFileSummary> = file_rows
        .into_iter()
        .map(|row| {
            let id: String = row.get(0);
            let source_type: Option<String> = row.get(5);
            let raw_url: String = row.get(6);
            let url = if source_type.as_deref() == Some("LOCAL_UPLOAD") {
                format!("/patient-files/{id}")
            } else {
                raw_url
            };
            let created_dt = row.get::<_, PrimitiveDateTime>(7).assume_utc();
            PortalPatientFileSummary {
                id,
                category: row.get(1),
                title: row.get(2),
                file_name: row.get(3),
                mime_type: row.get(4),
                url,
                created_at: format_vietnam_medium_datetime(created_dt),
            }
        })
        .collect();

    let service_rows = db
        .query(
            r#"SELECT
                   ts."id",
                   ts."serviceCode",
                   ts."serviceName",
                   ts."targetSummary",
                   ts."status"::text,
                   ts."finalPrice"::float8,
                   ts."currentProgressPercent"::float8,
                   COALESCE((
                       SELECT SUM(ra."amount")::float8
                       FROM "ReceiptAllocation" ra
                       WHERE ra."treatmentServiceId" = ts."id"
                   ), 0.0),
                   ts."updatedAt"
               FROM "TreatmentService" ts
               WHERE ts."patientId" = $1
                 AND ts."organizationId" = $2
               ORDER BY ts."updatedAt" DESC
               LIMIT 8"#,
            &[&patient_id, org_id],
        )
        .await?;

    let treatment_services: Vec<PortalTreatmentServiceSummary> = service_rows
        .into_iter()
        .map(|row| {
            let status_raw: String = row.get(4);
            let final_price: f64 = row.get(5);
            let collected_amount: f64 = row.get(7);
            let updated_dt = row.get::<_, PrimitiveDateTime>(8).assume_utc();
            PortalTreatmentServiceSummary {
                id: row.get(0),
                service_code: row.get(1),
                service_name: row.get(2),
                target_summary: row.get(3),
                status: treatment_service_status_label(&status_raw),
                final_price,
                current_progress_percent: row.get(6),
                collected_amount,
                remaining_amount: (final_price - collected_amount).max(0.0),
                updated_at: format_vietnam_medium_datetime(updated_dt),
            }
        })
        .collect();

    let can_mutate = has_any_role(auth.session.role_context(), PORTAL_MUTATE_ROLES);

    Ok(Json(PatientPortalWorkspace {
        source: "database",
        can_mutate,
        message: None,
        patient: Some(PortalPatientSummary {
            id: patient_id,
            name: patient_name,
            clinic_id: patient_clinic_id,
            clinic: clinic_name,
            phone,
            email,
            consent: if latest_consent_status.as_deref() == Some("GRANTED") {
                "Granted"
            } else {
                "Needs renewal"
            },
        }),
        appointments,
        invoices,
        outstanding_balance,
        treatment_plans,
        patient_files,
        treatment_services,
    }))
}

pub async fn confirm_portal_appointment(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<ConfirmPortalAppointmentRequest>,
) -> ApiResult<Json<ConfirmPortalAppointmentResponse>> {
    auth.require_view(ViewKey::PatientApp)?;

    let appointment_id = require_non_empty(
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

pub async fn pay_portal_invoice(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<PayPortalInvoiceRequest>,
) -> ApiResult<Json<PayPortalInvoiceResponse>> {
    auth.require_view(ViewKey::PatientApp)?;

    // Patient portal actions may request a payment, but they must never write
    // the clinic's financial ledger on the patient's own authority. A billing
    // staff member records and reconciles the actual collection in Billing.
    if auth.session.role == AppRole::Patient {
        return Err(ApiError::Forbidden);
    }

    let invoice_no = require_non_empty(
        &payload.invoice_no,
        MAX_CODE_LEN,
        "Invoice number is required.",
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

    let lock_key = format!("{org_id}:{invoice_no}");
    lock_resources_ordered(&tx, &[("invoice_no", lock_key.as_str())]).await?;

    let linked_patient_id = resolve_strict_portal_patient_id(&tx, &auth).await?;

    let invoice_row = if let Some(ref strictly_linked_pid) = linked_patient_id {
        tx.query_opt(
            r#"SELECT
                   i."id",
                   i."clinicId",
                   i."patientId",
                   ROUND(i."amount" * 100)::bigint,
                   ROUND(i."paidAmount" * 100)::bigint
               FROM "Invoice" i
               JOIN "Patient" p ON p."id" = i."patientId"
               WHERE i."invoiceNo" = $1
                 AND i."organizationId" = $2
                 AND i."status" IN ('OPEN'::"InvoiceStatus", 'PARTIAL'::"InvoiceStatus")
                 AND p."id" = $3
                 AND p."organizationId" = $2
                 AND p."clinicId" = ANY($4)
                 AND p."portalUserId" = $5
               FOR UPDATE OF i"#,
            &[
                &invoice_no,
                org_id,
                strictly_linked_pid,
                clinic_ids,
                &auth.session.user_id,
            ],
        )
        .await?
    } else {
        tx.query_opt(
            r#"SELECT
                   i."id",
                   i."clinicId",
                   i."patientId",
                   ROUND(i."amount" * 100)::bigint,
                   ROUND(i."paidAmount" * 100)::bigint
               FROM "Invoice" i
               JOIN "Patient" p ON p."id" = i."patientId"
               WHERE i."invoiceNo" = $1
                 AND i."organizationId" = $2
                 AND i."status" IN ('OPEN'::"InvoiceStatus", 'PARTIAL'::"InvoiceStatus")
                 AND p."organizationId" = $2
                 AND p."clinicId" = ANY($3)
               FOR UPDATE OF i"#,
            &[&invoice_no, org_id, clinic_ids],
        )
        .await?
    }
    .ok_or(ApiError::NotFound)?;

    let invoice_id: String = invoice_row.get(0);
    let invoice_clinic_id: String = invoice_row.get(1);
    let invoice_patient_id: String = invoice_row.get(2);
    let amount_cents: i64 = invoice_row.get(3);
    let paid_cents: i64 = invoice_row.get(4);

    let due_cents = (amount_cents - paid_cents).max(0);
    if due_cents <= 0 {
        return Err(ApiError::Conflict("Invoice is already paid."));
    }

    let receipt_no = next_portal_receipt_no(&tx, org_id, now).await?;
    let receipt_id = generate_id("rct_")?;
    let payment_id = generate_id("pay_")?;
    let allocation_id = generate_id("ral_")?;
    let next_paid_cents = paid_cents + due_cents;
    let next_status = if next_paid_cents >= amount_cents {
        "PAID"
    } else {
        "PARTIAL"
    };

    tx.execute(
        r#"INSERT INTO "Receipt" (
               "id", "organizationId", "clinicId", "patientId", "receiptNo",
               "amount", "allocatedAmount", "unallocatedAmount", "method",
               "reference", "note", "receivedAt", "createdAt", "updatedAt"
           )
           VALUES (
               $1, $2, $3, $4, $5,
               $6::bigint / 100.0, $6::bigint / 100.0, 0, 'patient_portal',
               $7, 'Patient portal invoice payment', $8, $8, $8
           )"#,
        &[
            &receipt_id,
            org_id,
            &invoice_clinic_id,
            &invoice_patient_id,
            &receipt_no,
            &due_cents,
            &invoice_no,
            &now,
        ],
    )
    .await?;

    tx.execute(
        r#"INSERT INTO "Payment" ("id", "invoiceId", "amount", "method", "reference", "paidAt")
           VALUES ($1, $2, $3::bigint / 100.0, 'patient_portal', $4, $5)"#,
        &[&payment_id, &invoice_id, &due_cents, &receipt_no, &now],
    )
    .await?;

    tx.execute(
        r#"INSERT INTO "ReceiptAllocation" (
               "id", "organizationId", "clinicId", "patientId", "receiptId",
               "invoiceId", "amount", "note", "createdAt", "updatedAt"
           )
           VALUES (
               $1, $2, $3, $4, $5,
               $6, $7::bigint / 100.0, 'Patient portal invoice payment', $8, $8
           )"#,
        &[
            &allocation_id,
            org_id,
            &invoice_clinic_id,
            &invoice_patient_id,
            &receipt_id,
            &invoice_id,
            &due_cents,
            &now,
        ],
    )
    .await?;

    tx.execute(
        r#"UPDATE "Invoice"
           SET "paidAmount" = $1::bigint / 100.0,
               "status" = $2::"InvoiceStatus",
               "updatedAt" = $3
           WHERE "id" = $4"#,
        &[&next_paid_cents, &next_status, &now, &invoice_id],
    )
    .await?;

    let due_amount = due_cents as f64 / 100.0;
    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "patient_portal.invoice_paid",
            entity_type: "Invoice",
            entity_id: Some(&invoice_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "invoiceNo": invoice_no,
                "receiptNo": receipt_no,
                "amount": due_amount,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(PayPortalInvoiceResponse {
        ok: true,
        invoice_no,
        receipt_no,
        amount: due_amount,
        status: next_status,
    }))
}

pub async fn accept_portal_treatment(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<AcceptPortalTreatmentRequest>,
) -> ApiResult<Json<AcceptPortalTreatmentResponse>> {
    auth.require_view(ViewKey::PatientApp)?;

    let plan_id = require_non_empty(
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

    let patient_id = require_non_empty(&payload.patient_id, MAX_ID_LEN, "Patient ID is required.")?;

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

// ============================================================================
// SECTION 4: NOTIFICATIONS & DASHBOARD ACTIONS
// ============================================================================

pub async fn create_in_app_notification(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateInAppNotificationRequest>,
) -> ApiResult<(StatusCode, Json<CreateInAppNotificationResponse>)> {
    auth.require_view(ViewKey::Dashboard)?;
    let role_ctx = auth.session.role_context();
    if !has_any_role(role_ctx, MANAGER_ROLES) {
        return Err(ApiError::Forbidden);
    }

    let subject = require_non_empty(
        &payload.subject,
        MAX_TITLE_LEN,
        "Notification subject is required.",
    )?;
    let body = require_non_empty(
        &payload.body,
        MAX_BODY_LEN,
        "Notification body is required.",
    )?;
    let raw_action_url = normalize_optional(payload.action_url.as_deref(), MAX_URL_LEN)?;
    let safe_action_url = raw_action_url.filter(|u| is_safe_relative_path(u));
    let priority = normalize_priority(payload.priority.as_deref());

    let target_user_ids = dedup_non_empty(&payload.target_user_ids, MAX_ID_LEN);
    let target_roles: Vec<String> = dedup_non_empty(&payload.target_roles, 32)
        .into_iter()
        .filter(|r| STAFF_ROLE_STRINGS.contains(&r.as_str()))
        .collect();
    let target_clinic_ids = dedup_non_empty(&payload.target_clinic_ids, MAX_ID_LEN);
    let target_chain_ids = dedup_non_empty(&payload.target_chain_ids, MAX_ID_LEN);
    let send_to_system = payload
        .target_system
        .as_ref()
        .is_some_and(FlexibleBool::as_bool);

    if target_user_ids.is_empty()
        && target_roles.is_empty()
        && target_clinic_ids.is_empty()
        && target_chain_ids.is_empty()
        && !send_to_system
    {
        return Err(ApiError::BadRequest(
            "At least one notification target must be specified.",
        ));
    }

    let org_id = &auth.session.organization_id;
    let can_target_all = can_use_all_clinics(role_ctx);
    let allowed_clinic_set: HashSet<&str> = auth
        .accessible_clinic_ids
        .iter()
        .map(String::as_str)
        .collect();
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let chain_clinic_ids: Vec<String> = if !target_chain_ids.is_empty() {
        let rows = if can_target_all {
            tx.query(
                r#"SELECT "id"
                   FROM "Clinic"
                   WHERE "organizationId" = $1
                     AND "active" = true
                     AND "chainId" = ANY($2)"#,
                &[org_id, &target_chain_ids],
            )
            .await?
        } else {
            tx.query(
                r#"SELECT "id"
                   FROM "Clinic"
                   WHERE "organizationId" = $1
                     AND "active" = true
                     AND "chainId" = ANY($2)
                     AND "id" = ANY($3)"#,
                &[org_id, &target_chain_ids, &auth.accessible_clinic_ids],
            )
            .await?
        };
        rows.into_iter().map(|r| r.get(0)).collect()
    } else {
        Vec::new()
    };

    let mut clinic_targets: Vec<String> = target_clinic_ids
        .iter()
        .filter(|id| allowed_clinic_set.contains(id.as_str()))
        .cloned()
        .collect();
    for cid in chain_clinic_ids {
        if !clinic_targets.contains(&cid) {
            clinic_targets.push(cid);
        }
    }

    let candidate_rows = tx
        .query(
            r#"SELECT u."id", u."email"
               FROM "User" u
               WHERE u."organizationId" = $1
                 AND u."active" = true
                 AND u."role" <> 'PATIENT'::"UserRole"
                 AND (
                     $2 = true
                     OR (cardinality($3::text[]) > 0 AND u."id" = ANY($3))
                     OR (cardinality($4::text[]) > 0 AND u."role"::text = ANY($4))
                     OR (
                         cardinality($5::text[]) > 0
                         AND EXISTS (
                             SELECT 1
                             FROM "UserClinic" uc
                             WHERE uc."userId" = u."id"
                               AND uc."clinicId" = ANY($5)
                         )
                     )
                 )
               ORDER BY u."fullName" ASC"#,
            &[
                org_id,
                &send_to_system,
                &target_user_ids,
                &target_roles,
                &clinic_targets,
            ],
        )
        .await?;

    let candidate_ids: Vec<String> = candidate_rows.iter().map(|r| r.get(0)).collect();
    let mut clinics_by_user: HashMap<String, Vec<String>> = HashMap::new();
    if !candidate_ids.is_empty() {
        let uc_rows = tx
            .query(
                r#"SELECT "userId", "clinicId"
                   FROM "UserClinic"
                   WHERE "userId" = ANY($1)
                   ORDER BY "clinicId" ASC"#,
                &[&candidate_ids],
            )
            .await?;
        for row in uc_rows {
            clinics_by_user
                .entry(row.get(0))
                .or_default()
                .push(row.get(1));
        }
    }

    let mut recipients: Vec<(String, String, Option<String>)> = Vec::new();
    for row in candidate_rows {
        let uid: String = row.get(0);
        let email: String = row.get(1);
        let user_clinics = clinics_by_user.get(&uid).map(Vec::as_slice).unwrap_or(&[]);

        let eligible = can_target_all
            || user_clinics.is_empty()
            || user_clinics
                .iter()
                .any(|cid| allowed_clinic_set.contains(cid.as_str()));
        if !eligible {
            continue;
        }

        let primary_clinic_id = if can_target_all {
            user_clinics.first().cloned()
        } else {
            user_clinics
                .iter()
                .find(|cid| allowed_clinic_set.contains(cid.as_str()))
                .cloned()
        };
        recipients.push((uid, email, primary_clinic_id));
    }

    if recipients.is_empty() {
        return Err(ApiError::BadRequest(
            "No eligible recipients matched the selected targets.",
        ));
    }

    let targets_meta = json!({
        "system": send_to_system,
        "chainIds": target_chain_ids,
        "clinicIds": target_clinic_ids,
        "roles": target_roles,
        "userIds": target_user_ids,
    });
    let metadata = json!({
        "actionUrl": safe_action_url,
        "createdById": auth.session.user_id,
        "createdByName": auth.session.full_name,
        "priority": priority,
        "targets": targets_meta,
        "type": "IN_APP_ANNOUNCEMENT",
    });

    for (uid, email, primary_clinic_id) in &recipients {
        let notif_id = generate_id("ntf_")?;
        tx.execute(
            r#"INSERT INTO "Notification" (
                   "id", "organizationId", "clinicId", "userId", "channel", "status",
                   "recipient", "subject", "body", "sentAt", "metadata", "createdAt", "updatedAt"
               )
               VALUES (
                   $1, $2, $3, $4, 'IN_APP'::"NotificationChannel", 'SENT'::"NotificationStatus",
                   $5, $6, $7, $8, $9, $8, $8
               )"#,
            &[
                &notif_id,
                org_id,
                primary_clinic_id,
                uid,
                email,
                &subject,
                &body,
                &now,
                &metadata,
            ],
        )
        .await?;
    }

    let recipient_count = recipients.len();
    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "notification.in_app_broadcast",
            entity_type: "Notification",
            entity_id: None,
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "priority": priority,
                "recipientCount": recipient_count,
                "subject": subject,
                "targets": targets_meta,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(CreateInAppNotificationResponse {
            ok: true,
            recipient_count,
            priority,
        }),
    ))
}

pub async fn create_work_item(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateWorkItemRequest>,
) -> ApiResult<(StatusCode, Json<CreateWorkItemResponse>)> {
    auth.require_view(ViewKey::Dashboard)?;
    let role_ctx = auth.session.role_context();
    if !has_any_role(role_ctx, MUTABLE_TASK_ROLES) {
        return Err(ApiError::Forbidden);
    }

    let title = require_non_empty(&payload.title, MAX_TITLE_LEN, "Task title is required.")?;
    let detail = normalize_optional(payload.detail.as_deref(), MAX_BODY_LEN)?;
    let patient_id = normalize_optional(payload.patient_id.as_deref(), MAX_ID_LEN)?;
    let assigned_to_id = normalize_optional(payload.assigned_to_id.as_deref(), MAX_ID_LEN)?;
    let requested_clinic_id = normalize_optional(payload.clinic_id.as_deref(), MAX_ID_LEN)?;
    let priority = normalize_priority(payload.priority.as_deref());

    let now_dt = OffsetDateTime::now_utc();
    let due_at_dt = parse_end_of_date_vietnam(payload.due_at.as_deref(), || now_dt)?;
    let due_at = to_utc_primitive(due_at_dt);
    let now = to_utc_primitive(now_dt);

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let scoped_clinic_id: Option<String> = if let Some(ref pid) = patient_id {
        let patient_row = tx
            .query_opt(
                r#"SELECT "clinicId"
                   FROM "Patient"
                   WHERE "id" = $1
                     AND "organizationId" = $2
                     AND "clinicId" = ANY($3)"#,
                &[pid, org_id, clinic_ids],
            )
            .await?
            .ok_or(ApiError::NotFound)?;
        Some(patient_row.get(0))
    } else if let Some(ref cid) = requested_clinic_id {
        if !clinic_ids.iter().any(|allowed| allowed == cid) {
            return Err(ApiError::Forbidden);
        }
        ensure_active_clinic(&tx, org_id, cid).await?;
        Some(cid.clone())
    } else {
        auth.session
            .active_clinic_id
            .clone()
            .or_else(|| clinic_ids.first().cloned())
    };

    if scoped_clinic_id.is_none() && !can_use_all_clinics(role_ctx) {
        return Err(ApiError::Forbidden);
    }

    if let Some(ref assignee_id) = assigned_to_id {
        let assignee = tx
            .query_opt(
                r#"SELECT "id"
                   FROM "User"
                   WHERE "id" = $1
                     AND "organizationId" = $2
                     AND "active" = true"#,
                &[assignee_id, org_id],
            )
            .await?;
        if assignee.is_none() {
            return Err(ApiError::BadRequest("Assigned user was not found."));
        }
    }

    let work_item_id = generate_id("wrk_")?;
    tx.execute(
        r#"INSERT INTO "WorkItem" (
               "id", "organizationId", "clinicId", "patientId", "assignedToId",
               "createdById", "sourceKind", "priority", "status",
               "title", "detail", "dueAt", "createdAt", "updatedAt"
           )
           VALUES (
               $1, $2, $3, $4, $5,
               $6, 'manual', $7, 'OPEN',
               $8, $9, $10, $11, $11
           )"#,
        &[
            &work_item_id,
            org_id,
            &scoped_clinic_id,
            &patient_id,
            &assigned_to_id,
            &actor_id,
            &priority,
            &title,
            &detail,
            &due_at,
            &now,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "work_item.created",
            entity_type: "WorkItem",
            entity_id: Some(&work_item_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "patientId": patient_id,
                "assignedToId": assigned_to_id,
                "priority": priority,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(CreateWorkItemResponse {
            ok: true,
            work_item_id,
            clinic_id: scoped_clinic_id,
            priority,
            status: "OPEN",
        }),
    ))
}

pub async fn complete_work_item(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CompleteWorkItemRequest>,
) -> ApiResult<Json<CompleteWorkItemResponse>> {
    auth.require_view(ViewKey::Dashboard)?;
    if !has_any_role(auth.session.role_context(), MUTABLE_TASK_ROLES) {
        return Err(ApiError::Forbidden);
    }

    let work_item_id = require_non_empty(
        &payload.work_item_id,
        MAX_ID_LEN,
        "Work item ID is required.",
    )?;

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let updated = tx
        .execute(
            r#"UPDATE "WorkItem"
               SET "status" = 'DONE',
                   "completedAt" = $1,
                   "completedById" = $2,
                   "updatedAt" = $1
               WHERE "id" = $3
                 AND "organizationId" = $4
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($5))"#,
            &[&now, &actor_id, &work_item_id, org_id, clinic_ids],
        )
        .await?;

    if updated != 1 {
        return Err(ApiError::NotFound);
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "work_item.completed",
            entity_type: "WorkItem",
            entity_id: Some(&work_item_id),
            ip_address: client_ip.as_deref(),
            metadata: None,
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(CompleteWorkItemResponse {
        ok: true,
        work_item_id,
        status: "DONE",
    }))
}

pub async fn retry_failed_notification(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<RetryFailedNotificationRequest>,
) -> ApiResult<Json<RetryFailedNotificationResponse>> {
    auth.require_view(ViewKey::Dashboard)?;
    if !has_any_role(auth.session.role_context(), MUTABLE_TASK_ROLES) {
        return Err(ApiError::Forbidden);
    }

    let notification_id = require_non_empty(
        &payload.notification_id,
        MAX_ID_LEN,
        "Notification ID is required.",
    )?;

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let updated = tx
        .execute(
            r#"UPDATE "Notification"
               SET "status" = 'SCHEDULED'::"NotificationStatus",
                   "scheduledAt" = $1,
                   "sentAt" = NULL,
                   "failedReason" = NULL,
                   "updatedAt" = $1
               WHERE "id" = $2
                 AND "organizationId" = $3
                 AND "status" = 'FAILED'::"NotificationStatus"
                 AND ("templateKey" IS NULL OR "templateKey" <> ALL($5))
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($4))"#,
            &[
                &now,
                &notification_id,
                org_id,
                clinic_ids,
                // Credential links are never stored, so they need a fresh request.
                &crate::notification_delivery::CREDENTIAL_TEMPLATE_KEYS,
            ],
        )
        .await?;

    if updated != 1 {
        return Err(ApiError::NotFound);
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "notification.retry_scheduled",
            entity_type: "Notification",
            entity_id: Some(&notification_id),
            ip_address: client_ip.as_deref(),
            metadata: None,
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(RetryFailedNotificationResponse {
        ok: true,
        notification_id,
        status: "SCHEDULED",
    }))
}

// ============================================================================
// SECTION 5: PUBLIC AUTH & PROVISIONING ACTIONS
// ============================================================================

pub async fn reset_password_action(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<ResetPasswordRequest>,
) -> ApiResult<Json<ResetPasswordResponse>> {
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let ip_key = client_ip.as_deref().unwrap_or("direct");
    let token_prefix: String = payload.token.chars().take(16).collect();
    let net_key = format!("network:{ip_key}:reset:{token_prefix}");
    let tok_key = format!("token:{token_prefix}");

    let mut db = state.pool.get().await?;

    consume_persistent_rate_limit(&db, "password-reset", &net_key, 5, 3600).await?;
    consume_persistent_rate_limit(&db, "password-reset", &tok_key, 5, 3600).await?;

    let token = payload.token.trim();
    let password = Zeroizing::new(payload.password.trim().to_owned());
    let confirm_password = Zeroizing::new(payload.confirm_password.trim().to_owned());

    validate_reset_password_input(token, &password, &confirm_password)?;

    let computed_hash = hash_sha256_hex(token);
    let now_dt = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now_dt);

    let token_row = db
        .query_opt(
            r#"SELECT
                   prt."id",
                   prt."organizationId",
                   prt."userId",
                   prt."tokenHash",
                   prt."purpose",
                   prt."expiresAt",
                   prt."usedAt",
                   u."active"
               FROM "PasswordResetToken" prt
               JOIN "User" u ON u."id" = prt."userId"
               WHERE prt."tokenHash" = $1"#,
            &[&computed_hash],
        )
        .await?;

    let Some(token_row) = token_row else {
        return Err(ApiError::BadRequest(
            "Password reset token is invalid or expired.",
        ));
    };

    let reset_id: String = token_row.get(0);
    let organization_id: String = token_row.get(1);
    let user_id: String = token_row.get(2);
    let stored_hash: String = token_row.get(3);
    let purpose: String = token_row.get(4);
    let expires_at = token_row.get::<_, PrimitiveDateTime>(5).assume_utc();
    let used_at: Option<PrimitiveDateTime> = token_row.get(6);
    let user_active: bool = token_row.get(7);

    let hash_matches = bool::from(stored_hash.as_bytes().ct_eq(computed_hash.as_bytes()));
    let is_used = used_at.is_some();
    let is_expired = expires_at <= now_dt;

    if !hash_matches || is_used || is_expired || !user_active {
        let tx = db.transaction().await?;
        write_audit_log(
            &tx,
            AuditLogEntry {
                organization_id: &organization_id,
                actor_id: None,
                action: "staff.password_reset_failed",
                entity_type: "User",
                entity_id: Some(&user_id),
                ip_address: client_ip.as_deref(),
                metadata: Some(json!({
                    "purpose": purpose,
                    "used": is_used,
                    "expired": is_expired,
                    "inactiveUser": !user_active,
                })),
            },
        )
        .await?;
        tx.commit().await?;
        return Err(ApiError::BadRequest(
            "Password reset token is invalid or expired.",
        ));
    }

    let password_hash = hash_password_async(password).await?;

    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::Serializable)
        .start()
        .await?;

    let claimed = tx
        .execute(
            r#"UPDATE "PasswordResetToken" prt
               SET "usedAt" = $1
               FROM "User" u
               WHERE prt."id" = $2
                 AND prt."userId" = u."id"
                 AND prt."usedAt" IS NULL
                 AND prt."expiresAt" > $1
                 AND u."active" = true"#,
            &[&now_p, &reset_id],
        )
        .await?;

    if claimed != 1 {
        return Err(ApiError::BadRequest(
            "Password reset token is invalid or expired.",
        ));
    }

    tx.execute(
        r#"UPDATE "User"
           SET "passwordHash" = $1,
               "mustChangePassword" = false,
               "passwordChangedAt" = $2,
               "updatedAt" = $2
           WHERE "id" = $3"#,
        &[&password_hash, &now_p, &user_id],
    )
    .await?;

    tx.execute(r#"DELETE FROM "Session" WHERE "userId" = $1"#, &[&user_id])
        .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &organization_id,
            actor_id: None,
            action: "staff.password_set",
            entity_type: "User",
            entity_id: Some(&user_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "purpose": purpose })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(ResetPasswordResponse { ok: true }))
}

pub async fn signup_trial_action(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<SignupTrialRequest>,
) -> ApiResult<Response> {
    if !trial_signup_enabled() {
        return Err(ApiError::Forbidden);
    }

    let clinic_name = payload.clinic_name.trim().to_owned();
    let city = payload.city.trim().to_owned();
    let owner_full_name = payload.owner_full_name.trim().to_owned();
    let owner_email = payload.owner_email.trim().to_lowercase();
    let password = Zeroizing::new(payload.password);
    let password_confirmation = Zeroizing::new(payload.password_confirmation);

    validate_trial_signup_input(
        &clinic_name,
        &city,
        &owner_full_name,
        &owner_email,
        &password,
        &password_confirmation,
    )?;

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let ip_key = client_ip.as_deref().unwrap_or("direct");

    let mut db = state.pool.get().await?;
    consume_persistent_rate_limit(&db, "trial-signup", ip_key, 3, 86_400).await?;

    if state.config.is_super_admin_email(&owner_email) {
        return Err(ApiError::Conflict(
            "An account already exists for this email.",
        ));
    }

    let existing_user = db
        .query_opt(
            r#"SELECT "id" FROM "User" WHERE "email" = $1"#,
            &[&owner_email],
        )
        .await?;
    if existing_user.is_some() {
        return Err(ApiError::Conflict(
            "An account already exists for this email.",
        ));
    }

    let password_hash = hash_password_async(password).await?;
    let now_dt = OffsetDateTime::now_utc();
    let trial_ends_at = now_dt + Duration::days(TRIAL_DURATION_DAYS);

    let mut created: Option<ProvisionedWorkspace> = None;
    for _attempt in 0..3 {
        let slug = generate_trial_slug(&clinic_name)?;
        let tx = db.transaction().await?;
        let res = create_organization_workspace_tx(
            &tx,
            WorkspaceCreationInput {
                org_name: &clinic_name,
                slug: &slug,
                owner_email: &owner_email,
                owner_full_name: &owner_full_name,
                password_hash: &password_hash,
                clinic_name: &clinic_name,
                city: &city,
                address: "Chưa cập nhật",
                is_demo: false,
                demo_expires_at: None,
                trial_ends_at: Some(trial_ends_at),
                seed_demo_data: false,
                require_empty_database: false,
                ip_address: client_ip.as_deref(),
            },
        )
        .await;

        match res {
            Ok(ws) => {
                tx.commit().await?;
                created = Some(ws);
                break;
            }
            Err(WorkspaceProvisionError::EmailConflict) => {
                return Err(ApiError::Conflict(
                    "An account already exists for this email.",
                ));
            }
            Err(WorkspaceProvisionError::SlugConflict) => {
                continue;
            }
            Err(WorkspaceProvisionError::AlreadyInitialized) => {
                return Err(ApiError::Conflict("Workspace already initialized."));
            }
            Err(WorkspaceProvisionError::Api(err)) => {
                return Err(err);
            }
        }
    }

    let Some(workspace) = created else {
        return Err(ApiError::ServiceUnavailable);
    };

    issue_provisioned_session_response(&state, &mut db, &headers, client_ip.as_deref(), workspace)
        .await
}

pub async fn setup_initial_action(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<SetupInitialRequest>,
) -> ApiResult<Response> {
    if deployment_mode() != "self-hosted" {
        return Err(ApiError::Forbidden);
    }

    let organization_name = payload.organization_name.trim().to_owned();
    let clinic_name = payload.clinic_name.trim().to_owned();
    let city = payload.city.trim().to_owned();
    let address = payload.address.trim().to_owned();
    let owner_full_name = payload.owner_full_name.trim().to_owned();
    let owner_email = payload.owner_email.trim().to_lowercase();
    let password = Zeroizing::new(payload.password);
    let password_confirmation = Zeroizing::new(payload.password_confirmation);

    let slug = slugify(&organization_name);
    validate_initial_setup_input(
        &organization_name,
        &clinic_name,
        &city,
        &address,
        &owner_full_name,
        &owner_email,
        &slug,
        &password,
        &password_confirmation,
    )?;

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let mut db = state.pool.get().await?;

    let existing_counts = db
        .query_one(
            r#"SELECT
                   (SELECT COUNT(*) FROM "Organization")::bigint,
                   (SELECT COUNT(*) FROM "User")::bigint"#,
            &[],
        )
        .await?;
    let org_count: i64 = existing_counts.get(0);
    let user_count: i64 = existing_counts.get(1);
    if org_count > 0 || user_count > 0 {
        return Err(ApiError::Conflict(
            "Initial setup has already been completed.",
        ));
    }

    let password_hash = hash_password_async(password).await?;

    let tx = db.transaction().await?;
    let res = create_organization_workspace_tx(
        &tx,
        WorkspaceCreationInput {
            org_name: &organization_name,
            slug: &slug,
            owner_email: &owner_email,
            owner_full_name: &owner_full_name,
            password_hash: &password_hash,
            clinic_name: &clinic_name,
            city: &city,
            address: &address,
            is_demo: false,
            demo_expires_at: None,
            trial_ends_at: None,
            seed_demo_data: false,
            require_empty_database: true,
            ip_address: client_ip.as_deref(),
        },
    )
    .await;

    let workspace = match res {
        Ok(ws) => {
            tx.commit().await?;
            ws
        }
        Err(WorkspaceProvisionError::AlreadyInitialized) => {
            return Err(ApiError::Conflict(
                "Initial setup has already been completed.",
            ));
        }
        Err(WorkspaceProvisionError::EmailConflict) => {
            return Err(ApiError::Conflict(
                "An account already exists for this email.",
            ));
        }
        Err(WorkspaceProvisionError::SlugConflict) => {
            return Err(ApiError::Conflict("Organization slug is already in use."));
        }
        Err(WorkspaceProvisionError::Api(err)) => {
            return Err(err);
        }
    };

    issue_provisioned_session_response(&state, &mut db, &headers, client_ip.as_deref(), workspace)
        .await
}

pub async fn start_demo_action(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    if !demo_workspace_enabled() {
        return Err(ApiError::Forbidden);
    }

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let ip_key = client_ip.as_deref().unwrap_or("direct");

    let mut db = state.pool.get().await?;
    consume_persistent_rate_limit(&db, "demo-workspace", ip_key, 3, 86_400).await?;

    let now_dt = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now_dt);

    let active_row = db
        .query_one(
            r#"SELECT COUNT(*)::bigint
               FROM "Organization"
               WHERE "isDemo" = true
                 AND "demoExpiresAt" > $1"#,
            &[&now_p],
        )
        .await?;
    let active_count: i64 = active_row.get(0);
    if active_count >= i64::from(demo_workspace_limit()) {
        return Err(ApiError::ServiceUnavailable);
    }

    let token = random_hex(6)?;
    let slug = format!("demo-{token}");
    let owner_email = format!("owner+{token}@demo.codexdentist.local");
    let raw_password = Zeroizing::new(random_base64url(24)?);
    let password_hash = hash_password_async(raw_password).await?;
    let expires_at = now_dt + Duration::hours(i64::from(demo_workspace_ttl_hours()));

    let tx = db.transaction().await?;
    let res = create_organization_workspace_tx(
        &tx,
        WorkspaceCreationInput {
            org_name: "Phòng khám Demo Codexdentist",
            slug: &slug,
            owner_email: &owner_email,
            owner_full_name: "Chủ phòng khám Demo",
            password_hash: &password_hash,
            clinic_name: "Codexdentist Demo",
            city: "TP. Hồ Chí Minh",
            address: "Dữ liệu giả lập, không phải địa chỉ thật",
            is_demo: true,
            demo_expires_at: Some(expires_at),
            trial_ends_at: None,
            seed_demo_data: true,
            require_empty_database: false,
            ip_address: client_ip.as_deref(),
        },
    )
    .await;

    let workspace = match res {
        Ok(ws) => {
            tx.commit().await?;
            ws
        }
        Err(WorkspaceProvisionError::Api(err)) => return Err(err),
        Err(_) => return Err(ApiError::ServiceUnavailable),
    };

    issue_provisioned_session_response(&state, &mut db, &headers, client_ip.as_deref(), workspace)
        .await
}

// ============================================================================
// Workspace Provisioning & Session Issuance Helpers
// ============================================================================

struct WorkspaceCreationInput<'a> {
    org_name: &'a str,
    slug: &'a str,
    owner_email: &'a str,
    owner_full_name: &'a str,
    password_hash: &'a str,
    clinic_name: &'a str,
    city: &'a str,
    address: &'a str,
    is_demo: bool,
    demo_expires_at: Option<OffsetDateTime>,
    trial_ends_at: Option<OffsetDateTime>,
    seed_demo_data: bool,
    require_empty_database: bool,
    ip_address: Option<&'a str>,
}

struct ProvisionedWorkspace {
    organization_id: String,
    organization_name: String,
    organization_slug: String,
    clinic_id: String,
    clinic_name: String,
    clinic_city: String,
    owner_id: String,
    owner_email: String,
    owner_full_name: String,
    is_demo: bool,
    workspace_expires_at: Option<OffsetDateTime>,
}

enum WorkspaceProvisionError {
    AlreadyInitialized,
    EmailConflict,
    SlugConflict,
    Api(ApiError),
}

impl From<ApiError> for WorkspaceProvisionError {
    fn from(err: ApiError) -> Self {
        Self::Api(err)
    }
}

impl From<tokio_postgres::Error> for WorkspaceProvisionError {
    fn from(err: tokio_postgres::Error) -> Self {
        if let Some(db_err) = err.as_db_error()
            && db_err.code().code() == "23505"
        {
            let constraint = db_err.constraint().unwrap_or_default().to_lowercase();
            if constraint.contains("email") {
                return Self::EmailConflict;
            }
            if constraint.contains("slug") {
                return Self::SlugConflict;
            }
        }
        Self::Api(ApiError::from(err))
    }
}

async fn create_organization_workspace_tx(
    tx: &Transaction<'_>,
    input: WorkspaceCreationInput<'_>,
) -> Result<ProvisionedWorkspace, WorkspaceProvisionError> {
    if input.require_empty_database {
        tx.execute("SELECT pg_advisory_xact_lock($1)", &[&FIRST_RUN_LOCK_ID])
            .await?;

        let counts = tx
            .query_one(
                r#"SELECT
                       (SELECT COUNT(*) FROM "Organization")::bigint,
                       (SELECT COUNT(*) FROM "User")::bigint"#,
                &[],
            )
            .await?;
        let org_count: i64 = counts.get(0);
        let user_count: i64 = counts.get(1);
        if org_count > 0 || user_count > 0 {
            return Err(WorkspaceProvisionError::AlreadyInitialized);
        }
    }

    let now_dt = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now_dt);
    let demo_exp_p = input.demo_expires_at.map(to_utc_primitive);
    let trial_end_p = input.trial_ends_at.map(to_utc_primitive);

    let org_id = generate_id("org_")?;
    let chain_id = generate_id("chn_")?;
    let clinic_id = generate_id("cln_")?;
    let owner_id = generate_id("usr_")?;
    let role_assign_id = generate_id("ura_")?;
    let chair1_id = generate_id("chr_")?;
    let chair2_id = generate_id("chr_")?;

    tx.execute(
        r#"INSERT INTO "Organization" (
               "id", "name", "slug", "primaryDomain", "locale",
               "isDemo", "demoExpiresAt", "trialEndsAt", "createdAt", "updatedAt"
           )
           VALUES ($1, $2, $3, NULL, 'vi-VN', $4, $5, $6, $7, $7)"#,
        &[
            &org_id,
            &input.org_name,
            &input.slug,
            &input.is_demo,
            &demo_exp_p,
            &trial_end_p,
            &now_p,
        ],
    )
    .await?;

    tx.execute(
        r#"INSERT INTO "Chain" (
               "id", "organizationId", "name", "brandName", "specialty", "active",
               "createdAt", "updatedAt"
           )
           VALUES ($1, $2, $3, $3, 'DENTAL', true, $4, $4)"#,
        &[&chain_id, &org_id, &input.org_name, &now_p],
    )
    .await?;

    tx.execute(
        r#"INSERT INTO "Clinic" (
               "id", "organizationId", "chainId", "name", "city", "address",
               "active", "createdAt", "updatedAt"
           )
           VALUES ($1, $2, $3, $4, $5, $6, true, $7, $7)"#,
        &[
            &clinic_id,
            &org_id,
            &chain_id,
            &input.clinic_name,
            &input.city,
            &input.address,
            &now_p,
        ],
    )
    .await?;

    tx.execute(
        r#"INSERT INTO "User" (
               "id", "organizationId", "email", "fullName", "passwordHash",
               "role", "active", "operationalStatus", "mustChangePassword",
               "createdAt", "updatedAt"
           )
           VALUES (
               $1, $2, $3, $4, $5,
               'OWNER'::"UserRole", true, 'READY', false,
               $6, $6
           )"#,
        &[
            &owner_id,
            &org_id,
            &input.owner_email,
            &input.owner_full_name,
            &input.password_hash,
            &now_p,
        ],
    )
    .await?;

    tx.execute(
        r#"UPDATE "Chain" SET "ownerId" = $1, "updatedAt" = $2 WHERE "id" = $3"#,
        &[&owner_id, &now_p, &chain_id],
    )
    .await?;

    tx.execute(
        r#"INSERT INTO "UserClinic" ("userId", "clinicId") VALUES ($1, $2)"#,
        &[&owner_id, &clinic_id],
    )
    .await?;

    tx.execute(
        r#"INSERT INTO "UserRoleAssignment" (
               "id", "organizationId", "userId", "clinicId", "scopeKey",
               "role", "active", "createdAt", "updatedAt"
           )
           VALUES ($1, $2, $3, NULL, 'GLOBAL', 'OWNER'::"UserRole", true, $4, $4)"#,
        &[&role_assign_id, &org_id, &owner_id, &now_p],
    )
    .await?;

    tx.execute(
        r#"INSERT INTO "Chair" ("id", "clinicId", "name", "specialty", "active", "operationalStatus")
           VALUES
               ($1, $3, 'Ghế 01', 'Tổng quát', true, 'READY'),
               ($2, $3, 'Ghế 02', 'Phẫu thuật', true, 'READY')"#,
        &[&chair1_id, &chair2_id, &clinic_id],
    )
    .await?;

    let audit_action = if input.is_demo {
        "demo.workspace_created"
    } else if input.trial_ends_at.is_some() {
        "trial.workspace_created"
    } else {
        "organization.setup_completed"
    };
    let source = if input.is_demo {
        "public-demo"
    } else if input.trial_ends_at.is_some() {
        "public-trial"
    } else {
        "first-run"
    };
    let expires_iso = input
        .demo_expires_at
        .or(input.trial_ends_at)
        .map(format_iso_utc);

    write_audit_log(
        tx,
        AuditLogEntry {
            organization_id: &org_id,
            actor_id: Some(&owner_id),
            action: audit_action,
            entity_type: "Organization",
            entity_id: Some(&org_id),
            ip_address: input.ip_address,
            metadata: Some(json!({
                "expiresAt": expires_iso,
                "source": source,
            })),
        },
    )
    .await?;

    seed_bootstrap_defaults_tx(tx, &org_id, &owner_id, now_p).await?;

    if input.seed_demo_data {
        let suffix = random_hex(5)?;
        seed_demo_workspace_data_tx(
            tx,
            &org_id,
            &clinic_id,
            &chair1_id,
            &chair2_id,
            input.password_hash,
            &suffix,
            now_dt,
        )
        .await?;
    }

    Ok(ProvisionedWorkspace {
        organization_id: org_id,
        organization_name: input.org_name.to_owned(),
        organization_slug: input.slug.to_owned(),
        clinic_id,
        clinic_name: input.clinic_name.to_owned(),
        clinic_city: input.city.to_owned(),
        owner_id,
        owner_email: input.owner_email.to_owned(),
        owner_full_name: input.owner_full_name.to_owned(),
        is_demo: input.is_demo,
        workspace_expires_at: if input.is_demo {
            input.demo_expires_at
        } else {
            input.trial_ends_at
        },
    })
}

async fn seed_bootstrap_defaults_tx(
    tx: &Transaction<'_>,
    org_id: &str,
    owner_id: &str,
    now_p: PrimitiveDateTime,
) -> Result<(), WorkspaceProvisionError> {
    let learning_defaults: &[(&str, &str, &str, &str, &str, i32)] = &[
        (
            "POL-STERILE-01",
            "POLICY",
            "Quy trình tiệt khuẩn dụng cụ",
            "Luồng dụng cụ bẩn-sạch, đóng gói, nhật ký hấp và kiểm tra ghế sau mỗi ca.",
            "Dùng checklist này để kiểm tra luồng dụng cụ bẩn-sạch, chu kỳ hấp, túi đóng gói còn nguyên và việc vệ sinh ghế trước bệnh nhân tiếp theo.",
            20,
        ),
        (
            "CHK-ENDO-01",
            "CHECKLIST",
            "Checklist chuẩn bị nội nha",
            "Chuẩn bị đê cao su, file, dung dịch bơm rửa, máy định vị chóp và vật liệu tạm.",
            "Xác nhận consent, phim X-quang, cô lập, dung dịch bơm rửa, file máy, côn chính, sealer, vật liệu tạm và hướng dẫn sau điều trị.",
            15,
        ),
        (
            "COURSE-FRONTDESK-01",
            "COURSE",
            "Bàn giao thu phí từ Journey",
            "Cách đọc dịch vụ Journey, thu cọc và xuất hóa đơn từng phần đúng quy trình.",
            "Dùng tiến độ dịch vụ Journey và thẻ dịch vụ trong Billing để tách phiếu thu khỏi hóa đơn. Không xuất hóa đơn cho dịch vụ chỉ mới planned nếu chưa có thu tiền hoặc chính sách chưa yêu cầu.",
            30,
        ),
    ];

    for &(code, kind, title, summary, body, duration) in learning_defaults {
        let id = generate_id("lrn_")?;
        tx.execute(
            r#"INSERT INTO "LearningContent" (
                   "id", "organizationId", "authorId", "code", "type",
                   "title", "summary", "body", "durationMinutes",
                   "publishedAt", "active", "createdAt", "updatedAt"
               )
               VALUES (
                   $1, $2, $3, $4, $5::"LearningContentType",
                   $6, $7, $8, $9,
                   $10, true, $10, $10
               )
               ON CONFLICT ("organizationId", "code") DO NOTHING"#,
            &[
                &id, &org_id, &owner_id, &code, &kind, &title, &summary, &body, &duration, &now_p,
            ],
        )
        .await?;
    }

    let form_defaults: &[(&str, &str, &str, &str)] = &[
        (
            "CONSENT",
            "CONSENT-TX",
            "Đồng ý điều trị",
            "Bệnh nhân xác nhận đã hiểu chẩn đoán, điều trị đề xuất, lựa chọn thay thế, rủi ro, chi phí và trách nhiệm tái khám/chăm sóc sau điều trị.",
        ),
        (
            "MEDICAL_HISTORY",
            "MED-HX",
            "Cập nhật tiền sử y khoa",
            "Bệnh nhân cập nhật dị ứng, thuốc đang dùng, bệnh toàn thân, tình trạng thai kỳ và tiền sử nha khoa liên quan.",
        ),
        (
            "FINANCIAL_POLICY",
            "FIN-POL",
            "Xác nhận chính sách tài chính",
            "Bệnh nhân xác nhận đã hiểu báo giá, tiền cọc, thanh toán từng phần, số dư còn lại, xử lý hoàn tiền và quy định xuất hóa đơn.",
        ),
    ];

    let empty_schema = json!({ "fields": [] });
    for &(ftype, code, name, body) in form_defaults {
        let id = generate_id("ftpl_")?;
        tx.execute(
            r#"INSERT INTO "FormTemplate" (
                   "id", "organizationId", "createdById", "type", "code", "name",
                   "version", "schema", "body", "requiresSignature", "active",
                   "createdAt", "updatedAt"
               )
               VALUES (
                   $1, $2, $3, $4::"FormTemplateType", $5, $6,
                   '1.0', $7, $8, true, true,
                   $9, $9
               )
               ON CONFLICT ("organizationId", "code", "version") DO NOTHING"#,
            &[
                &id,
                &org_id,
                &owner_id,
                &ftype,
                &code,
                &name,
                &empty_schema,
                &body,
                &now_p,
            ],
        )
        .await?;
    }

    type AccountingCategorySeed = (
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        Option<f64>,
        Option<f64>,
        i32,
    );
    let accounting_categories: &[AccountingCategorySeed] = &[
        (
            "COLLECTIONS",
            "Tiền thu bệnh nhân",
            "Patient collections",
            "INCOME",
            None,
            None,
            10,
        ),
        (
            "MANUAL_INCOME",
            "Thu khác",
            "Other income",
            "INCOME",
            None,
            None,
            20,
        ),
        (
            "INTERNAL_TRANSFER",
            "Chuyển khoản nội bộ",
            "Internal transfer",
            "TRANSFER",
            None,
            None,
            30,
        ),
        (
            "CLINICAL_PAYROLL",
            "Lương chuyên môn",
            "Clinical payroll",
            "EXPENSE",
            Some(22.0),
            Some(28.0),
            110,
        ),
        (
            "OPS_PAYROLL",
            "Lương vận hành",
            "Operations payroll",
            "EXPENSE",
            Some(18.0),
            Some(23.0),
            120,
        ),
        (
            "SUPPLIES",
            "Vật tư tiêu hao",
            "Dental supplies",
            "EXPENSE",
            Some(7.0),
            Some(9.0),
            210,
        ),
        (
            "LAB",
            "Lab / labo",
            "Lab fees",
            "EXPENSE",
            Some(8.0),
            Some(12.0),
            220,
        ),
        (
            "FACILITY",
            "Mặt bằng, điện nước",
            "Facility and utilities",
            "EXPENSE",
            Some(9.0),
            Some(13.0),
            410,
        ),
        (
            "OTHER_EXPENSE",
            "Chi phí khác",
            "Other expense",
            "EXPENSE",
            Some(2.0),
            Some(5.0),
            900,
        ),
    ];

    for &(code, name, name_en, kind, target_pct, warn_pct, sort_order) in accounting_categories {
        let id = generate_id("acat_")?;
        tx.execute(
            r#"INSERT INTO "AccountingCategory" (
                   "id", "organizationId", "code", "name", "nameEn", "kind",
                   "targetPercent", "warningPercent", "sortOrder", "active",
                   "createdAt", "updatedAt"
               )
               VALUES (
                   $1, $2, $3, $4, $5, $6,
                   $7::float8::numeric(5, 2), $8::float8::numeric(5, 2), $9, true,
                   $10, $10
               )
               ON CONFLICT ("organizationId", "code") DO NOTHING"#,
            &[
                &id,
                &org_id,
                &code,
                &name,
                &name_en,
                &kind,
                &target_pct,
                &warn_pct,
                &sort_order,
                &now_p,
            ],
        )
        .await?;
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn seed_demo_workspace_data_tx(
    tx: &Transaction<'_>,
    org_id: &str,
    clinic_id: &str,
    chair1_id: &str,
    chair2_id: &str,
    password_hash: &str,
    suffix: &str,
    now_dt: OffsetDateTime,
) -> Result<(), WorkspaceProvisionError> {
    let now_p = to_utc_primitive(now_dt);
    let dentist_id = generate_id("usr_")?;
    let front_desk_id = generate_id("usr_")?;
    let dentist_email = format!("dentist+{suffix}@demo.codexdentist.local");
    let front_desk_email = format!("frontdesk+{suffix}@demo.codexdentist.local");

    tx.execute(
        r#"INSERT INTO "User" (
               "id", "organizationId", "email", "fullName", "passwordHash",
               "role", "active", "operationalStatus", "mustChangePassword",
               "createdAt", "updatedAt"
           )
           VALUES
               ($1, $3, $4, 'BS. Nguyễn Minh Anh', $6, 'DENTIST'::"UserRole", true, 'READY', false, $7, $7),
               ($2, $3, $5, 'Trần Thu Hà', $6, 'FRONT_DESK'::"UserRole", true, 'READY', false, $7, $7)"#,
        &[
            &dentist_id,
            &front_desk_id,
            &org_id,
            &dentist_email,
            &front_desk_email,
            &password_hash,
            &now_p,
        ],
    )
    .await?;

    tx.execute(
        r#"INSERT INTO "UserClinic" ("userId", "clinicId")
           VALUES ($1, $3), ($2, $3)"#,
        &[&dentist_id, &front_desk_id, &clinic_id],
    )
    .await?;

    let ura1 = generate_id("ura_")?;
    let ura2 = generate_id("ura_")?;
    tx.execute(
        r#"INSERT INTO "UserRoleAssignment" (
               "id", "organizationId", "userId", "clinicId", "scopeKey",
               "role", "active", "createdAt", "updatedAt"
           )
           VALUES
               ($1, $3, $4, $6, $6, 'DENTIST'::"UserRole", true, $7, $7),
               ($2, $3, $5, $6, $6, 'FRONT_DESK'::"UserRole", true, $7, $7)"#,
        &[
            &ura1,
            &ura2,
            &org_id,
            &dentist_id,
            &front_desk_id,
            &clinic_id,
            &now_p,
        ],
    )
    .await?;

    let sp1 = generate_id("stf_")?;
    let sp2 = generate_id("stf_")?;
    let short_suffix: String = suffix.chars().take(6).collect();
    let code_bs = format!("BS-{short_suffix}");
    let code_lt = format!("LT-{short_suffix}");
    tx.execute(
        r#"INSERT INTO "StaffProfile" (
               "id", "organizationId", "userId", "clinicId", "employeeCode",
               "title", "department", "contractType", "active", "createdAt", "updatedAt"
           )
           VALUES
               ($1, $3, $4, $6, $7, 'Bác sĩ', 'Lâm sàng', 'FULL_TIME', true, $9, $9),
               ($2, $3, $5, $6, $8, 'Lễ tân', 'Vận hành', 'FULL_TIME', true, $9, $9)"#,
        &[
            &sp1,
            &sp2,
            &org_id,
            &dentist_id,
            &front_desk_id,
            &clinic_id,
            &code_bs,
            &code_lt,
            &now_p,
        ],
    )
    .await?;

    let p1 = generate_id("pat_")?;
    let p2 = generate_id("pat_")?;
    let p3 = generate_id("pat_")?;
    let dob1 = Date::from_calendar_date(1989, Month::April, 12)
        .ok()
        .map(|d| d.with_time(time!(00:00:00)));
    let dob2 = Date::from_calendar_date(1996, Month::September, 28)
        .ok()
        .map(|d| d.with_time(time!(00:00:00)));
    let dob3 = Date::from_calendar_date(2014, Month::February, 8)
        .ok()
        .map(|d| d.with_time(time!(00:00:00)));
    let alerts1: Vec<String> = vec!["Dị ứng Penicillin".to_owned()];
    let alerts_empty: Vec<String> = Vec::new();

    tx.execute(
        r#"INSERT INTO "Patient" (
               "id", "organizationId", "clinicId", "fullName", "dateOfBirth", "phone",
               "gender", "visitReason", "leadSource", "guardianName", "medicalAlerts",
               "createdAt", "updatedAt"
           )
           VALUES
               ($1, $4, $5, 'Nguyễn Hoàng Nam', $6, '0901000001', 'Nam', 'Khám tổng quát và cạo vôi', 'FACEBOOK', NULL, $9, $11, $11),
               ($2, $4, $5, 'Lê Bảo Ngọc', $7, '0901000002', 'Nữ', 'Tư vấn chỉnh nha', 'REFERRAL', NULL, $10, $11, $11),
               ($3, $4, $5, 'Phạm Gia Huy', $8, '0901000003', 'Nam', 'Khám răng trẻ em', 'WALK_IN', 'Phạm Quốc Tuấn', $10, $11, $11)"#,
        &[
            &p1,
            &p2,
            &p3,
            &org_id,
            &clinic_id,
            &dob1,
            &dob2,
            &dob3,
            &alerts1,
            &alerts_empty,
            &now_p,
        ],
    )
    .await?;

    let a1 = generate_id("apt_")?;
    let a2 = generate_id("apt_")?;
    let a3 = generate_id("apt_")?;
    let a1_start = to_utc_primitive(now_dt + Duration::hours(1));
    let a1_end = to_utc_primitive(now_dt + Duration::hours(2));
    let a2_start = to_utc_primitive(now_dt - Duration::minutes(30));
    let a2_end = to_utc_primitive(now_dt + Duration::minutes(30));
    let a3_start = to_utc_primitive(now_dt + Duration::hours(25));
    let a3_end = to_utc_primitive(now_dt + Duration::hours(25) + Duration::minutes(45));

    tx.execute(
        r#"INSERT INTO "Appointment" (
               "id", "clinicId", "patientId", "providerId", "chairId",
               "status", "startsAt", "endsAt", "reason", "source",
               "createdAt", "updatedAt"
           )
           VALUES
               ($1, $4, $5, $8, $9, 'CONFIRMED'::"AppointmentStatus", $11, $12, 'Khám tổng quát', 'demo', $17, $17),
               ($2, $4, $6, $8, $10, 'ARRIVED'::"AppointmentStatus", $13, $14, 'Tư vấn chỉnh nha', 'demo', $17, $17),
               ($3, $4, $7, $8, $9, 'REQUESTED'::"AppointmentStatus", $15, $16, 'Khám răng trẻ em', 'demo', $17, $17)"#,
        &[
            &a1, &a2, &a3, &clinic_id, &p1, &p2, &p3, &dentist_id, &chair1_id, &chair2_id,
            &a1_start, &a1_end, &a2_start, &a2_end, &a3_start, &a3_end, &now_p,
        ],
    )
    .await?;

    let note_id = generate_id("not_")?;
    tx.execute(
        r#"INSERT INTO "ClinicalNote" (
               "id", "patientId", "authorId", "subjective", "objective",
               "assessment", "plan", "lockedAt", "createdAt", "updatedAt"
           )
           VALUES (
               $1, $2, $3,
               'Ê buốt nhẹ khi uống lạnh.',
               'Cao răng mức độ trung bình, nướu viêm nhẹ.',
               'Viêm nướu do mảng bám.',
               'Cạo vôi, đánh bóng và hướng dẫn vệ sinh răng miệng.',
               $4, $4, $4
           )"#,
        &[&note_id, &p1, &dentist_id, &now_p],
    )
    .await?;

    Ok(())
}

async fn issue_provisioned_session_response(
    state: &AppState,
    db: &mut deadpool_postgres::Client,
    headers: &HeaderMap,
    client_ip: Option<&str>,
    workspace: ProvisionedWorkspace,
) -> ApiResult<Response> {
    let now_dt = OffsetDateTime::now_utc();
    let ttl_seconds = if workspace.is_demo {
        workspace
            .workspace_expires_at
            .map_or(60, |exp| (exp - now_dt).whole_seconds().max(60))
    } else if let Some(exp) = workspace.workspace_expires_at {
        (exp - now_dt)
            .whole_seconds()
            .clamp(60, SESSION_TTL_SECONDS)
    } else {
        SESSION_TTL_SECONDS
    };

    let session_id = generate_session_id()?;
    let expires_dt = now_dt + Duration::seconds(ttl_seconds);
    let workspace_expires_ms = workspace.workspace_expires_at.map(unix_millis);

    let session = AppSession {
        session_id: session_id.clone(),
        user_id: workspace.owner_id.clone(),
        email: workspace.owner_email.clone(),
        full_name: workspace.owner_full_name.clone(),
        role: AppRole::Owner,
        roles: vec![AppRole::Owner],
        role_assignments: vec![RoleAssignment {
            role: AppRole::Owner,
            organization_id: workspace.organization_id.clone(),
            clinic_id: None,
        }],
        organization_id: workspace.organization_id.clone(),
        organization_name: workspace.organization_name.clone(),
        organization_slug: Some(workspace.organization_slug.clone()),
        organization_domain: None,
        is_demo: workspace.is_demo,
        workspace_expires_at: workspace_expires_ms,
        clinic_ids: vec![workspace.clinic_id.clone()],
        clinics: vec![AppSessionClinic {
            id: workspace.clinic_id.clone(),
            name: workspace.clinic_name.clone(),
            city: workspace.clinic_city.clone(),
        }],
        active_clinic_id: None,
        expires_at: unix_millis(expires_dt),
    };

    let db_session_id = generate_id("sess_")?;
    let token_hash = hash_session_token(&session_id);
    let now_p = to_utc_primitive(now_dt);
    let expires_p = to_utc_primitive(expires_dt);
    let hostname = extract_hostname(headers, &state.config);
    let user_agent = headers
        .get(USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);

    let tx = db.transaction().await?;
    tx.execute(
        r#"INSERT INTO "Session"
            ("id", "userId", "tokenHash", "activeClinicId", "expiresAt", "createdAt", "lastSeenAt")
           VALUES ($1, $2, $3, NULL, $4, $5, $5)"#,
        &[
            &db_session_id,
            &workspace.owner_id,
            &token_hash,
            &expires_p,
            &now_p,
        ],
    )
    .await?;

    tx.execute(
        r#"UPDATE "User" SET "lastLoginAt" = $1, "updatedAt" = $1 WHERE "id" = $2"#,
        &[&now_p, &workspace.owner_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &workspace.organization_id,
            actor_id: Some(&workspace.owner_id),
            action: "auth.login_success",
            entity_type: "User",
            entity_id: Some(&workspace.owner_id),
            ip_address: client_ip,
            metadata: Some(json!({
                "actorRole": AppRole::Owner.as_str(),
                "hostname": hostname,
                "userAgent": user_agent,
            })),
        },
    )
    .await?;
    tx.commit().await?;

    let signed_cookie = sign_session_cookie(&session, state.config.auth_secret.as_str())?;
    let cookie_header = format_session_set_cookie(
        &signed_cookie,
        ttl_seconds,
        state.config.session_cookie_secure,
    );
    let header_value = HeaderValue::from_str(&cookie_header)
        .map_err(|err| ApiError::from_internal("set_cookie_header", err))?;

    let mut response = (
        StatusCode::CREATED,
        Json(ProvisionedWorkspaceResponse {
            ok: true,
            session,
            organization_id: workspace.organization_id,
            organization_slug: workspace.organization_slug,
            clinic_id: workspace.clinic_id,
            workspace_expires_at: workspace_expires_ms,
        }),
    )
        .into_response();
    response.headers_mut().insert(SET_COOKIE, header_value);
    Ok(response)
}

// ============================================================================
// Persistent Rate Limiter & Sequence Helpers
// ============================================================================

async fn consume_persistent_rate_limit(
    db: &Client,
    namespace: &str,
    key: &str,
    max_attempts: i32,
    window_seconds: i64,
) -> ApiResult<()> {
    let now_dt = OffsetDateTime::now_utc();
    let reset_dt = now_dt + Duration::seconds(window_seconds);
    let now_p = to_utc_primitive(now_dt);
    let reset_p = to_utc_primitive(reset_dt);
    let key_hash = rate_limit_bucket_hash(namespace, key);

    let row = db
        .query_one(
            r#"INSERT INTO "SecurityRateLimitBucket"
                   ("keyHash", "count", "resetAt", "createdAt", "updatedAt")
               VALUES ($1, 1, $2, $3, $3)
               ON CONFLICT ("keyHash") DO UPDATE SET
                   "count" = CASE
                       WHEN "SecurityRateLimitBucket"."resetAt" <= $3 THEN 1
                       ELSE "SecurityRateLimitBucket"."count" + 1
                   END,
                   "resetAt" = CASE
                       WHEN "SecurityRateLimitBucket"."resetAt" <= $3 THEN $2
                       ELSE "SecurityRateLimitBucket"."resetAt"
                   END,
                   "updatedAt" = $3
               RETURNING "count""#,
            &[&key_hash, &reset_p, &now_p],
        )
        .await
        .map_err(|_| ApiError::RateLimited)?;

    let count: i32 = row.get(0);
    if count > max_attempts {
        return Err(ApiError::RateLimited);
    }

    Ok(())
}

fn rate_limit_bucket_hash(namespace: &str, key: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(namespace.as_bytes());
    hasher.update(b"\0");
    hasher.update(key.as_bytes());
    hex::encode(hasher.finalize())
}

async fn next_portal_receipt_no(
    tx: &Transaction<'_>,
    org_id: &str,
    now: PrimitiveDateTime,
) -> ApiResult<String> {
    let seq_id = generate_id("seq_")?;
    let row = tx
        .query_one(
            r#"INSERT INTO "DocumentSequence" (
                   "id", "organizationId", "clinicId", "scopeKey", "type", "year",
                   "currentValue", "createdAt", "updatedAt"
               )
               VALUES (
                   $1,
                   $2,
                   NULL,
                   'organization',
                   'RCT',
                   EXTRACT(YEAR FROM ($3::timestamp AT TIME ZONE 'UTC') AT TIME ZONE 'Asia/Ho_Chi_Minh')::int,
                   1001 + (SELECT COUNT(*)::int FROM "Receipt" WHERE "organizationId" = $2),
                   $3,
                   $3
               )
               ON CONFLICT ("organizationId", "scopeKey", "type", "year") DO UPDATE
               SET "currentValue" = GREATEST("DocumentSequence"."currentValue" + 1, EXCLUDED."currentValue"),
                   "updatedAt" = $3
               RETURNING "year", "currentValue""#,
            &[&seq_id, &org_id, &now],
        )
        .await?;

    let year: i32 = row.get(0);
    let current_value: i32 = row.get(1);
    Ok(format!("RCT-{year}-{current_value:06}"))
}

async fn next_learning_content_code(
    tx: &Transaction<'_>,
    org_id: &str,
    content_type: &str,
) -> ApiResult<String> {
    let prefix: String = content_type
        .chars()
        .take(3)
        .collect::<String>()
        .to_uppercase();
    let like_pattern = format!("{prefix}-%");
    let row = tx
        .query_one(
            r#"SELECT COUNT(*)::bigint
               FROM "LearningContent"
               WHERE "organizationId" = $1
                 AND "code" LIKE $2"#,
            &[&org_id, &like_pattern],
        )
        .await?;
    let count: i64 = row.get(0);
    Ok(format!("{prefix}-{:04}", count + 1))
}

async fn ensure_active_clinic(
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

// ============================================================================
// Environment Flag Helpers (Parity with src/lib/env.ts)
// ============================================================================

fn deployment_mode() -> &'static str {
    deployment_mode_from(|k| std::env::var(k).ok())
}

fn deployment_mode_from<F: Fn(&str) -> Option<String>>(lookup: F) -> &'static str {
    match lookup("DEPLOYMENT_MODE").as_deref().map(str::trim) {
        Some("self-hosted") => "self-hosted",
        _ => "hosted",
    }
}

fn trial_signup_enabled() -> bool {
    trial_signup_enabled_from(|k| std::env::var(k).ok())
}

fn trial_signup_enabled_from<F: Fn(&str) -> Option<String>>(lookup: F) -> bool {
    if let Some(explicit) = lookup("TRIAL_SIGNUP_ENABLED")
        .map(|v| v.trim().to_lowercase())
        .filter(|v| !v.is_empty())
    {
        return matches!(explicit.as_str(), "1" | "true" | "yes");
    }
    deployment_mode_from(lookup) == "hosted"
}

fn demo_workspace_enabled() -> bool {
    demo_workspace_enabled_from(|k| std::env::var(k).ok())
}

fn demo_workspace_enabled_from<F: Fn(&str) -> Option<String>>(lookup: F) -> bool {
    lookup("DEMO_WORKSPACE_ENABLED").as_deref().map(str::trim) == Some("true")
}

fn demo_workspace_ttl_hours() -> u32 {
    demo_workspace_ttl_hours_from(|k| std::env::var(k).ok())
}

fn demo_workspace_ttl_hours_from<F: Fn(&str) -> Option<String>>(lookup: F) -> u32 {
    lookup("DEMO_WORKSPACE_TTL_HOURS")
        .and_then(|v| v.trim().parse::<i64>().ok())
        .map(|n| n.clamp(1, 72) as u32)
        .unwrap_or(24)
}

fn demo_workspace_limit() -> u32 {
    demo_workspace_limit_from(|k| std::env::var(k).ok())
}

fn demo_workspace_limit_from<F: Fn(&str) -> Option<String>>(lookup: F) -> u32 {
    lookup("DEMO_WORKSPACE_LIMIT")
        .and_then(|v| v.trim().parse::<i64>().ok())
        .map(|n| n.clamp(1, 250) as u32)
        .unwrap_or(30)
}

// ============================================================================
// Validation, Normalization & Formatting Helpers
// ============================================================================

async fn hash_password_async(password: Zeroizing<String>) -> ApiResult<String> {
    tokio::task::spawn_blocking(move || hash_password(&password))
        .await
        .map_err(|err| ApiError::from_internal("hash_password_task", err))?
}

fn hash_sha256_hex(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))
}

fn random_hex(num_bytes: usize) -> ApiResult<String> {
    let mut bytes = vec![0u8; num_bytes];
    getrandom::fill(&mut bytes).map_err(|err| ApiError::from_internal("random_hex", err))?;
    Ok(hex::encode(bytes))
}

fn random_base64url(num_bytes: usize) -> ApiResult<String> {
    let mut bytes = vec![0u8; num_bytes];
    getrandom::fill(&mut bytes).map_err(|err| ApiError::from_internal("random_base64url", err))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn database_actor_id(user_id: &str) -> Option<&str> {
    if user_id.starts_with("demo-") {
        None
    } else {
        Some(user_id)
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

fn dedup_non_empty(values: &[String], max_chars: usize) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for value in values {
        let trimmed = value.trim();
        if trimmed.is_empty() || trimmed.chars().count() > max_chars {
            continue;
        }
        if seen.insert(trimmed.to_owned()) {
            out.push(trimmed.to_owned());
        }
    }
    out
}

fn is_safe_relative_path(value: &str) -> bool {
    value.starts_with('/')
        && !value.starts_with("//")
        && !value.contains('\r')
        && !value.contains('\n')
}

fn validate_optional_safe_url(raw: Option<String>) -> ApiResult<Option<String>> {
    let Some(url) = raw else {
        return Ok(None);
    };
    if is_safe_relative_path(&url) || url.starts_with("https://") || url.starts_with("http://") {
        Ok(Some(url))
    } else {
        Err(ApiError::BadRequest(
            "URL must use http, https, or a relative path.",
        ))
    }
}

fn normalize_scoped_clinic_id(raw: Option<&str>, auth: &AuthContext) -> ApiResult<Option<String>> {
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

fn normalize_learning_type(raw: &str) -> Option<&'static str> {
    let trimmed = raw.trim();
    LEARNING_TYPES.iter().copied().find(|&t| t == trimmed)
}

fn normalize_enrollment_status(raw: &str) -> Option<&'static str> {
    let trimmed = raw.trim();
    ENROLLMENT_STATUSES.iter().copied().find(|&s| s == trimmed)
}

fn normalize_asset_kind(kind: &str) -> &'static str {
    match kind {
        "image" => "image",
        "video" => "video",
        "pdf" => "pdf",
        "model3d" => "model3d",
        _ => "document",
    }
}

fn normalize_post_type(raw: &str) -> Option<&'static str> {
    let trimmed = raw.trim();
    COMMUNITY_POST_TYPES.iter().copied().find(|&t| t == trimmed)
}

fn post_type_label(raw: &str) -> &'static str {
    match raw {
        "ANNOUNCEMENT" => "Announcement",
        "CASE_DISCUSSION" => "Case discussion",
        "SHIFT_HANDOFF" => "Shift handoff",
        "TRAINING" => "Training",
        "POLICY" => "Policy",
        _ => "Announcement",
    }
}

fn normalize_priority(raw: Option<&str>) -> &'static str {
    match raw.map(str::trim) {
        Some("high") => "high",
        Some("low") => "low",
        _ => "medium",
    }
}

fn parse_lowercase_tags(input: Option<&TagsInput>, limit: usize) -> Vec<String> {
    let raw_items: Vec<String> = match input {
        None => return Vec::new(),
        Some(TagsInput::List(items)) => items.clone(),
        Some(TagsInput::Text(text)) => text.split(',').map(str::to_owned).collect(),
    };

    let mut seen = HashSet::new();
    let mut tags = Vec::new();
    for item in raw_items {
        let normalized = item.trim().to_lowercase();
        if normalized.is_empty() || normalized.chars().count() > 64 {
            continue;
        }
        if seen.insert(normalized.clone()) {
            tags.push(normalized);
            if tags.len() >= limit {
                break;
            }
        }
    }
    tags
}

fn parse_optional_nonneg_i32(input: Option<&FlexibleNumber>) -> ApiResult<Option<i32>> {
    let Some(num) = input else {
        return Ok(None);
    };
    let parsed: i64 = match num {
        FlexibleNumber::Int(v) => *v,
        FlexibleNumber::Float(v) => {
            if !v.is_finite() {
                return Err(ApiError::BadRequest("Duration must be a valid number."));
            }
            v.round() as i64
        }
        FlexibleNumber::Text(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            let f: f64 = trimmed
                .parse()
                .map_err(|_| ApiError::BadRequest("Duration must be a valid number."))?;
            if !f.is_finite() {
                return Err(ApiError::BadRequest("Duration must be a valid number."));
            }
            f.round() as i64
        }
    };
    if parsed < 0 || parsed > i64::from(i32::MAX) {
        return Err(ApiError::BadRequest(
            "Duration must be a non-negative integer.",
        ));
    }
    Ok(Some(parsed as i32))
}

fn parse_optional_score(input: Option<&FlexibleNumber>) -> ApiResult<Option<f64>> {
    let Some(num) = input else {
        return Ok(None);
    };
    let val = match num {
        FlexibleNumber::Int(v) => *v as f64,
        FlexibleNumber::Float(v) => *v,
        FlexibleNumber::Text(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            trimmed
                .parse::<f64>()
                .map_err(|_| ApiError::BadRequest("Score must be a valid number."))?
        }
    };
    if !val.is_finite() || !(0.0..=100.0).contains(&val) {
        return Err(ApiError::BadRequest("Score must be between 0 and 100."));
    }
    Ok(Some((val * 100.0).round() / 100.0))
}

fn format_learning_resources(
    resources: &[LearningResourceInput],
) -> ApiResult<(Option<String>, Option<String>)> {
    let mut lines = Vec::new();
    let mut first_url: Option<String> = None;

    for item in resources.iter().take(20) {
        let Some(url) = normalize_optional(item.url.as_deref(), MAX_URL_LEN)? else {
            continue;
        };
        let Some(safe_url) = validate_optional_safe_url(Some(url))? else {
            continue;
        };
        let kind_raw = item
            .kind
            .as_deref()
            .map(|s| s.trim().to_uppercase())
            .unwrap_or_default();
        let kind = match kind_raw.as_str() {
            "VIDEO" => "VIDEO",
            "IMAGE" => "IMAGE",
            "DOCUMENT" => "DOCUMENT",
            _ => "LINK",
        };
        let title = normalize_optional(item.title.as_deref(), MAX_SHORT_TEXT_LEN)?
            .unwrap_or_else(|| safe_url.clone());
        lines.push(format!("[{kind}] {title} | {safe_url}"));
        if first_url.is_none() {
            first_url = Some(safe_url);
        }
    }

    let joined = if lines.is_empty() {
        None
    } else {
        Some(lines.join("\n"))
    };
    Ok((joined, first_url))
}

fn combine_learning_body(base: Option<String>, resources: Option<String>) -> Option<String> {
    match (base, resources) {
        (Some(b), Some(r)) => Some(format!("{b}\n\n{r}")),
        (Some(b), None) => Some(b),
        (None, Some(r)) => Some(r),
        (None, None) => None,
    }
}

fn validate_reset_password_input(
    token: &str,
    password: &str,
    confirm_password: &str,
) -> ApiResult<()> {
    if token.is_empty() || token.len() > 256 {
        return Err(ApiError::BadRequest("Reset token is required."));
    }
    if password.len() < MIN_RESET_PASSWORD_LEN || password.len() > MAX_PASSWORD_LEN {
        return Err(ApiError::BadRequest(
            "Password must be between 10 and 512 characters.",
        ));
    }
    if password != confirm_password {
        return Err(ApiError::BadRequest(
            "Password confirmation does not match.",
        ));
    }
    Ok(())
}

fn validate_trial_signup_input(
    clinic_name: &str,
    city: &str,
    owner_full_name: &str,
    owner_email: &str,
    password: &str,
    password_confirmation: &str,
) -> ApiResult<()> {
    if clinic_name.chars().count() < 2
        || clinic_name.chars().count() > MAX_SHORT_TEXT_LEN
        || city.chars().count() < 2
        || city.chars().count() > 120
        || owner_full_name.chars().count() < 2
        || owner_full_name.chars().count() > MAX_SHORT_TEXT_LEN
        || !is_valid_email(owner_email)
    {
        return Err(ApiError::BadRequest("Invalid trial signup details."));
    }
    if password.len() < MIN_SIGNUP_PASSWORD_LEN || password.len() > MAX_PASSWORD_LEN {
        return Err(ApiError::BadRequest(
            "Password must be at least 12 characters.",
        ));
    }
    if password != password_confirmation {
        return Err(ApiError::BadRequest(
            "Password confirmation does not match.",
        ));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn validate_initial_setup_input(
    organization_name: &str,
    clinic_name: &str,
    city: &str,
    address: &str,
    owner_full_name: &str,
    owner_email: &str,
    slug: &str,
    password: &str,
    password_confirmation: &str,
) -> ApiResult<()> {
    if organization_name.is_empty()
        || organization_name.chars().count() > MAX_SHORT_TEXT_LEN
        || clinic_name.is_empty()
        || clinic_name.chars().count() > MAX_SHORT_TEXT_LEN
        || city.is_empty()
        || city.chars().count() > 120
        || address.is_empty()
        || address.chars().count() > MAX_TITLE_LEN
        || owner_full_name.is_empty()
        || owner_full_name.chars().count() > MAX_SHORT_TEXT_LEN
        || !is_valid_email(owner_email)
        || !is_valid_tenant_slug(slug)
    {
        return Err(ApiError::BadRequest("Invalid initial setup details."));
    }
    if password.len() < MIN_SIGNUP_PASSWORD_LEN || password.len() > MAX_PASSWORD_LEN {
        return Err(ApiError::BadRequest(
            "Password must be at least 12 characters.",
        ));
    }
    if password != password_confirmation {
        return Err(ApiError::BadRequest(
            "Password confirmation does not match.",
        ));
    }
    Ok(())
}

pub fn is_valid_email(email: &str) -> bool {
    if email.is_empty() || email.len() > MAX_EMAIL_LEN || email.chars().any(char::is_whitespace) {
        return false;
    }
    let Some((local, domain)) = email.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && !domain.is_empty()
        && !domain.contains('@')
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
}

pub fn is_valid_tenant_slug(value: &str) -> bool {
    let slug = value.trim().to_lowercase();
    let len = slug.len();
    if !(3..=40).contains(&len)
        || slug.contains("--")
        || RESERVED_TENANT_SLUGS.contains(&slug.as_str())
    {
        return false;
    }
    let bytes = slug.as_bytes();
    let starts_alnum = bytes.first().is_some_and(u8::is_ascii_alphanumeric);
    let ends_alnum = bytes.last().is_some_and(u8::is_ascii_alphanumeric);
    starts_alnum
        && ends_alnum
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

pub fn slugify(value: &str) -> String {
    let mut raw = String::with_capacity(value.len());
    let mut prev_dash = true;
    for ch in value.chars() {
        let mapped = fold_vietnamese_char(ch);
        if mapped.is_ascii_alphanumeric() {
            raw.push(mapped.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash {
            raw.push('-');
            prev_dash = true;
        }
    }
    let trimmed = raw.trim_matches('-');
    trimmed
        .chars()
        .take(40)
        .collect::<String>()
        .trim_end_matches('-')
        .to_owned()
}

fn generate_trial_slug(clinic_name: &str) -> ApiResult<String> {
    let base_full = slugify(clinic_name);
    let base: String = base_full
        .chars()
        .take(30)
        .collect::<String>()
        .trim_end_matches('-')
        .to_owned();
    let effective_base = if base.is_empty() {
        "phong-kham".to_owned()
    } else {
        base
    };
    let suffix = random_hex(3)?;
    let candidate = format!("{effective_base}-{suffix}");
    if is_valid_tenant_slug(&candidate) {
        Ok(candidate)
    } else {
        Ok(format!("clinic-{}", random_hex(6)?))
    }
}

fn fold_vietnamese_char(ch: char) -> char {
    match ch {
        'à' | 'á' | 'ả' | 'ã' | 'ạ' | 'ă' | 'ằ' | 'ắ' | 'ẳ' | 'ẵ' | 'ặ' | 'â' | 'ầ' | 'ấ' | 'ẩ'
        | 'ẫ' | 'ậ' | 'À' | 'Á' | 'Ả' | 'Ã' | 'Ạ' | 'Ă' | 'Ằ' | 'Ắ' | 'Ẳ' | 'Ẵ' | 'Ặ' | 'Â'
        | 'Ầ' | 'Ấ' | 'Ẩ' | 'Ẫ' | 'Ậ' => 'a',
        'è' | 'é' | 'ẻ' | 'ẽ' | 'ẹ' | 'ê' | 'ề' | 'ế' | 'ể' | 'ễ' | 'ệ' | 'È' | 'É' | 'Ẻ' | 'Ẽ'
        | 'Ẹ' | 'Ê' | 'Ề' | 'Ế' | 'Ể' | 'Ễ' | 'Ệ' => 'e',
        'ì' | 'í' | 'ỉ' | 'ĩ' | 'ị' | 'Ì' | 'Í' | 'Ỉ' | 'Ĩ' | 'Ị' => 'i',
        'ò' | 'ó' | 'ỏ' | 'õ' | 'ọ' | 'ô' | 'ồ' | 'ố' | 'ổ' | 'ỗ' | 'ộ' | 'ơ' | 'ờ' | 'ớ' | 'ở'
        | 'ỡ' | 'ợ' | 'Ò' | 'Ó' | 'Ỏ' | 'Õ' | 'Ọ' | 'Ô' | 'Ồ' | 'Ố' | 'Ổ' | 'Ỗ' | 'Ộ' | 'Ơ'
        | 'Ờ' | 'Ớ' | 'Ở' | 'Ỡ' | 'Ợ' => 'o',
        'ù' | 'ú' | 'ủ' | 'ũ' | 'ụ' | 'ư' | 'ừ' | 'ứ' | 'ử' | 'ữ' | 'ự' | 'Ù' | 'Ú' | 'Ủ' | 'Ũ'
        | 'Ụ' | 'Ư' | 'Ừ' | 'Ứ' | 'Ử' | 'Ữ' | 'Ự' => 'u',
        'ỳ' | 'ý' | 'ỷ' | 'ỹ' | 'ỵ' | 'Ỳ' | 'Ý' | 'Ỷ' | 'Ỹ' | 'Ỵ' => 'y',
        'đ' | 'Đ' => 'd',
        other => other,
    }
}

fn appointment_status_label(status: &str) -> &'static str {
    match status {
        "REQUESTED" => "Requested",
        "CONFIRMED" => "Confirmed",
        "ARRIVED" => "Arrived",
        "IN_CHAIR" => "In chair",
        "COMPLETED" => "Completed",
        "CANCELLED" => "Cancelled",
        "NO_SHOW" => "No-show",
        _ => "Confirmed",
    }
}

fn invoice_status_label(
    status: &str,
    due_date: OffsetDateTime,
    now: OffsetDateTime,
) -> &'static str {
    if status != "PAID" && status != "VOID" && due_date < now {
        return "Overdue";
    }
    match status {
        "DRAFT" => "Draft",
        "OPEN" => "Open",
        "PARTIAL" => "Partial",
        "PAID" => "Paid",
        "OVERDUE" => "Overdue",
        "VOID" => "Void",
        _ => "Open",
    }
}

fn treatment_status_label(status: &str) -> &'static str {
    match status {
        "DRAFT" => "Draft",
        "PRESENTED" => "Presented",
        "ACCEPTED" => "Accepted",
        "IN_PROGRESS" => "In progress",
        "COMPLETED" => "Completed",
        "DECLINED" => "Declined",
        _ => "Draft",
    }
}

fn treatment_service_status_label(status: &str) -> String {
    match status {
        "PLANNED" => "Planned".to_owned(),
        "IN_PROGRESS" => "In progress".to_owned(),
        "COMPLETED" => "Completed".to_owned(),
        "CANCELLED" => "Cancelled".to_owned(),
        other => other.to_owned(),
    }
}

fn parse_end_of_date_vietnam<F>(raw: Option<&str>, fallback: F) -> ApiResult<OffsetDateTime>
where
    F: FnOnce() -> OffsetDateTime,
{
    let Some(value) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(fallback());
    };
    let date = parse_calendar_date(value).ok_or(ApiError::BadRequest("Invalid due date value."))?;
    let local = date.with_time(time!(23:59:00)).assume_offset(offset!(+7));
    Ok(local.to_offset(UtcOffset::UTC))
}

fn parse_calendar_date(value: &str) -> Option<Date> {
    let parts: Vec<&str> = value.split('-').collect();
    if parts.len() != 3 || parts[0].len() != 4 || parts[1].len() != 2 || parts[2].len() != 2 {
        return None;
    }
    let year: i32 = parts[0].parse().ok()?;
    let month_num: u8 = parts[1].parse().ok()?;
    let day: u8 = parts[2].parse().ok()?;
    let month = Month::try_from(month_num).ok()?;
    Date::from_calendar_date(year, month, day).ok()
}

fn format_vietnam_short_date(dt: OffsetDateTime) -> String {
    let local = dt.to_offset(offset!(+7));
    format!(
        "{:02}/{:02}/{:04}",
        local.day(),
        u8::from(local.month()),
        local.year()
    )
}

fn format_vietnam_short_datetime(dt: OffsetDateTime) -> String {
    let local = dt.to_offset(offset!(+7));
    format!(
        "{:02}:{:02} {:02}/{:02}/{:04}",
        local.hour(),
        local.minute(),
        local.day(),
        u8::from(local.month()),
        local.year()
    )
}

fn format_vietnam_medium_datetime(dt: OffsetDateTime) -> String {
    let local = dt.to_offset(offset!(+7));
    let month_short = match local.month() {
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
        local.day(),
        month_short,
        local.year(),
        local.hour(),
        local.minute()
    )
}

fn format_vietnam_iso_date(dt: OffsetDateTime) -> String {
    let local = dt.to_offset(offset!(+7));
    format!(
        "{:04}-{:02}-{:02}",
        local.year(),
        u8::from(local.month()),
        local.day()
    )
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

    #[test]
    fn vietnamese_slugify_and_tenant_slug_validation_match_ts() {
        assert_eq!(
            slugify("Nha Khoa Sài Gòn Đệ Nhất"),
            "nha-khoa-sai-gon-de-nhat"
        );
        assert_eq!(slugify("  Phòng Khám 123!! "), "phong-kham-123");
        assert!(is_valid_tenant_slug("nha-khoa-sai-gon"));
        assert!(!is_valid_tenant_slug("ab"));
        assert!(!is_valid_tenant_slug("admin"));
        assert!(!is_valid_tenant_slug("demo"));
        assert!(!is_valid_tenant_slug("bad--slug"));
        assert!(!is_valid_tenant_slug("-leading"));
        assert!(!is_valid_tenant_slug("trailing-"));
    }

    #[test]
    fn signup_and_reset_password_validation_rules() {
        assert!(validate_reset_password_input("tok123", "abcdefghij", "abcdefghij").is_ok());
        assert!(validate_reset_password_input("", "abcdefghij", "abcdefghij").is_err());
        assert!(validate_reset_password_input("tok123", "short9999", "short9999").is_err());
        assert!(validate_reset_password_input("tok123", "abcdefghij", "different1").is_err());

        assert!(
            validate_trial_signup_input(
                "Nha Khoa Minh Anh",
                "TP. HCM",
                "Nguyễn Văn A",
                "owner@clinic.vn",
                "StrongPass1234",
                "StrongPass1234",
            )
            .is_ok()
        );
        // Trial signup requires >= 12 char password.
        assert!(
            validate_trial_signup_input(
                "Nha Khoa Minh Anh",
                "TP. HCM",
                "Nguyễn Văn A",
                "owner@clinic.vn",
                "11charsPass",
                "11charsPass",
            )
            .is_err()
        );
        // Invalid email rejected.
        assert!(
            validate_trial_signup_input(
                "Nha Khoa Minh Anh",
                "TP. HCM",
                "Nguyễn Văn A",
                "not-an-email",
                "StrongPass1234",
                "StrongPass1234",
            )
            .is_err()
        );
    }

    #[test]
    fn env_gating_helpers_match_ts_defaults_and_bounds() {
        let map_lookup = |pairs: &[(&str, &str)]| {
            let map: HashMap<String, String> = pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect();
            move |k: &str| map.get(k).cloned()
        };

        assert_eq!(deployment_mode_from(map_lookup(&[])), "hosted");
        assert_eq!(
            deployment_mode_from(map_lookup(&[("DEPLOYMENT_MODE", "self-hosted")])),
            "self-hosted"
        );
        assert!(trial_signup_enabled_from(map_lookup(&[])));
        assert!(!trial_signup_enabled_from(map_lookup(&[(
            "DEPLOYMENT_MODE",
            "self-hosted"
        )])));
        assert!(trial_signup_enabled_from(map_lookup(&[
            ("DEPLOYMENT_MODE", "self-hosted"),
            ("TRIAL_SIGNUP_ENABLED", "true"),
        ])));
        assert!(!demo_workspace_enabled_from(map_lookup(&[])));
        assert!(demo_workspace_enabled_from(map_lookup(&[(
            "DEMO_WORKSPACE_ENABLED",
            "true"
        )])));
        assert_eq!(demo_workspace_ttl_hours_from(map_lookup(&[])), 24);
        assert_eq!(
            demo_workspace_ttl_hours_from(map_lookup(&[("DEMO_WORKSPACE_TTL_HOURS", "999")])),
            72
        );
        assert_eq!(
            demo_workspace_limit_from(map_lookup(&[("DEMO_WORKSPACE_LIMIT", "0")])),
            1
        );
    }

    #[test]
    fn workspace_and_action_responses_serialize_in_camel_case() {
        let portal = PatientPortalWorkspace {
            source: "database",
            can_mutate: true,
            message: None,
            patient: Some(PortalPatientSummary {
                id: "pat_1".to_owned(),
                name: "Nguyen Van A".to_owned(),
                clinic_id: "cln_1".to_owned(),
                clinic: "Saigon Q1".to_owned(),
                phone: "0901000001".to_owned(),
                email: Some("a@example.com".to_owned()),
                consent: "Granted",
            }),
            appointments: Vec::new(),
            invoices: Vec::new(),
            outstanding_balance: 1_500_000.0,
            treatment_plans: Vec::new(),
            patient_files: Vec::new(),
            treatment_services: Vec::new(),
        };
        let v = serde_json::to_value(&portal).unwrap();
        assert_eq!(v["canMutate"], true);
        assert_eq!(v["outstandingBalance"], 1_500_000.0);
        assert_eq!(v["patient"]["clinicId"], "cln_1");
        assert!(v.get("treatmentPlans").is_some());
        assert!(v.get("patientFiles").is_some());
        assert!(v.get("treatmentServices").is_some());

        let learning = LearningWorkspace {
            source: "database",
            can_mutate: true,
            can_self_update: true,
            message: None,
            clinics: Vec::new(),
            users: Vec::new(),
            contents: Vec::new(),
            enrollments: Vec::new(),
        };
        let lv = serde_json::to_value(&learning).unwrap();
        assert_eq!(lv["canMutate"], true);
        assert_eq!(lv["canSelfUpdate"], true);

        let tags = parse_lowercase_tags(
            Some(&TagsInput::Text(" Endo, endo, Implant,  , VIP ".to_owned())),
            6,
        );
        assert_eq!(tags, vec!["endo", "implant", "vip"]);
    }
}
