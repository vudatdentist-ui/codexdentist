use crate::AppState;
use crate::db::{
    AuditLogEntry, generate_id, lock_resources_ordered, to_utc_primitive, write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::permissions::{AppRole, ViewKey, can_use_all_clinics, has_any_role};
use crate::routes::staff_employee_actions::ensure_staff_profiles;
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use crate::uploads::{StoredFile, Submission, ensure_uploads_allowed, storage_root};
use axum::Json;
use axum::extract::{Query, State};
use axum::http::header::{
    CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE, HeaderValue, X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use time::macros::{offset, time};
use time::{Date, Month, OffsetDateTime, PrimitiveDateTime, UtcOffset};
use tokio_postgres::{IsolationLevel, Transaction};

const MAX_ATTACHMENT_BYTES: usize = 15 * 1024 * 1024;
const MUTABLE_ACCOUNTING_ROLES: &[AppRole] =
    &[AppRole::Owner, AppRole::AreaManager, AppRole::ClinicManager];

const MUTABLE_STAFF_ROLES: &[AppRole] =
    &[AppRole::Owner, AppRole::AreaManager, AppRole::ClinicManager];

const MAX_ID_LEN: usize = 128;
const MAX_TEXT_LEN: usize = 500;
const MAX_MONEY_CENTS: i64 = 999_999_999_999;

struct DefaultAccountingCategory {
    code: &'static str,
    name: &'static str,
    name_en: &'static str,
    kind: &'static str,
    target_percent: Option<i64>,
    warning_percent: Option<i64>,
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
        target_percent: Some(2200),
        warning_percent: Some(2800),
        sort_order: 110,
    },
    DefaultAccountingCategory {
        code: "OPS_PAYROLL",
        name: "Lương vận hành",
        name_en: "Operations payroll",
        kind: "EXPENSE",
        target_percent: Some(1800),
        warning_percent: Some(2300),
        sort_order: 120,
    },
    DefaultAccountingCategory {
        code: "BENEFITS_TAX",
        name: "BHXH, phúc lợi, thuế nhân sự",
        name_en: "Benefits and payroll tax",
        kind: "EXPENSE",
        target_percent: Some(400),
        warning_percent: Some(600),
        sort_order: 130,
    },
    DefaultAccountingCategory {
        code: "SUPPLIES",
        name: "Vật tư tiêu hao",
        name_en: "Dental supplies",
        kind: "EXPENSE",
        target_percent: Some(700),
        warning_percent: Some(900),
        sort_order: 210,
    },
    DefaultAccountingCategory {
        code: "LAB",
        name: "Lab / labo",
        name_en: "Lab fees",
        kind: "EXPENSE",
        target_percent: Some(800),
        warning_percent: Some(1200),
        sort_order: 220,
    },
    DefaultAccountingCategory {
        code: "MARKETING",
        name: "Marketing / nguồn khách",
        name_en: "Marketing and acquisition",
        kind: "EXPENSE",
        target_percent: Some(600),
        warning_percent: Some(1000),
        sort_order: 310,
    },
    DefaultAccountingCategory {
        code: "FACILITY",
        name: "Mặt bằng, điện nước",
        name_en: "Facility and utilities",
        kind: "EXPENSE",
        target_percent: Some(900),
        warning_percent: Some(1300),
        sort_order: 410,
    },
    DefaultAccountingCategory {
        code: "EQUIPMENT",
        name: "Thiết bị, bảo trì, khấu hao",
        name_en: "Equipment and maintenance",
        kind: "EXPENSE",
        target_percent: Some(700),
        warning_percent: Some(1000),
        sort_order: 420,
    },
    DefaultAccountingCategory {
        code: "SOFTWARE_ADMIN",
        name: "Phần mềm, kế toán, pháp lý",
        name_en: "Software, admin, legal",
        kind: "EXPENSE",
        target_percent: Some(500),
        warning_percent: Some(700),
        sort_order: 510,
    },
    DefaultAccountingCategory {
        code: "TRAINING_QA",
        name: "Đào tạo, kiểm soát chất lượng",
        name_en: "Training and quality",
        kind: "EXPENSE",
        target_percent: Some(200),
        warning_percent: Some(300),
        sort_order: 610,
    },
    DefaultAccountingCategory {
        code: "RESERVE",
        name: "Dự phòng hoàn tiền, bảo hành",
        name_en: "Refund and warranty reserve",
        kind: "EXPENSE",
        target_percent: Some(200),
        warning_percent: Some(400),
        sort_order: 710,
    },
    DefaultAccountingCategory {
        code: "OTHER_EXPENSE",
        name: "Chi phí khác",
        name_en: "Other expense",
        kind: "EXPENSE",
        target_percent: Some(200),
        warning_percent: Some(500),
        sort_order: 900,
    },
];

// ============================================================================
// Accounting DTOs
// ============================================================================

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountingQuery {
    pub period_month: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum NumericInput {
    Int(i64),
    Float(f64),
    Text(String),
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountingCategorySummary {
    pub id: String,
    pub code: String,
    pub name: String,
    pub name_en: Option<String>,
    pub kind: &'static str,
    pub target_percent: Option<f64>,
    pub warning_percent: Option<f64>,
    pub sort_order: i32,
    pub active: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountingEntrySummary {
    pub id: String,
    pub clinic_id: Option<String>,
    pub clinic_name: Option<String>,
    pub category_id: String,
    pub category_code: String,
    pub category_name: String,
    pub kind: &'static str,
    pub amount: f64,
    pub occurred_at: String,
    pub occurred_at_iso: String,
    pub vendor: Option<String>,
    pub description: String,
    pub payment_method: Option<String>,
    pub reference: Option<String>,
    pub attachment_file_name: Option<String>,
    pub attachment_mime_type: Option<String>,
    pub attachment_size_bytes: Option<i32>,
    pub attachment_url: Option<String>,
    pub attachment_thumbnail_url: Option<String>,
    pub source_type: String,
    pub source_id: Option<String>,
    pub locked: bool,
    #[serde(skip_serializing)]
    amount_cents: i64,
    #[serde(skip_serializing)]
    occurred_at_ts: i128,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountingBudgetTargetSummary {
    pub id: String,
    pub clinic_id: Option<String>,
    pub category_id: String,
    pub period_month: String,
    pub target_percent: f64,
    pub warning_percent: Option<f64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountingPnLLine {
    pub category_id: String,
    pub category_code: String,
    pub category_name: String,
    pub kind: &'static str,
    pub amount: f64,
    pub percent_of_collections: f64,
    pub target_percent: Option<f64>,
    pub warning_percent: Option<f64>,
    pub status: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountingSummary {
    pub period_month: String,
    pub collections: f64,
    pub manual_income: f64,
    pub total_income: f64,
    pub total_expenses: f64,
    pub operating_profit: f64,
    pub profit_percent: f64,
    pub expense_percent: f64,
    pub clinical_payroll_percent: f64,
    pub ops_payroll_percent: f64,
    pub marketing_percent: f64,
    pub lab_and_supplies_percent: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountingWorkspace {
    pub source: &'static str,
    pub can_mutate: bool,
    pub message: Option<String>,
    pub generated_at: String,
    pub period_month: String,
    pub categories: Vec<AccountingCategorySummary>,
    pub entries: Vec<AccountingEntrySummary>,
    pub budget_targets: Vec<AccountingBudgetTargetSummary>,
    pub pnl_lines: Vec<AccountingPnLLine>,
    pub summary: AccountingSummary,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateAccountingEntryRequest {
    pub clinic_id: Option<String>,
    pub category_id: String,
    pub kind: String,
    pub amount: NumericInput,
    pub occurred_at: String,
    pub vendor: Option<String>,
    pub description: String,
    pub payment_method: Option<String>,
    pub reference: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateAccountingEntryResponse {
    pub ok: bool,
    pub id: String,
    pub category_id: String,
    pub kind: &'static str,
    pub amount: f64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateAccountingBudgetTargetRequest {
    pub clinic_id: Option<String>,
    pub category_id: String,
    pub period_month: String,
    pub target_percent: NumericInput,
    pub warning_percent: Option<NumericInput>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateAccountingBudgetTargetResponse {
    pub ok: bool,
    pub id: String,
    pub category_id: String,
    pub period_month: String,
    pub target_percent: f64,
    pub warning_percent: Option<f64>,
}

// ============================================================================
// Payroll DTOs
// ============================================================================

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PayrollQuery {
    pub scope: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PayrollExportQuery {
    pub run_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PayrollStaffSummary {
    pub id: String,
    pub user_id: String,
    pub employee_code: String,
    pub full_name: String,
    pub role: String,
    pub clinic_id: Option<String>,
    pub clinic_name: Option<String>,
    pub base_salary: Option<f64>,
    pub active: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompensationAccrualLineSummary {
    pub id: String,
    pub user_id: String,
    pub user_name: String,
    pub pool: String,
    pub role: String,
    pub amount: f64,
    pub payroll_line_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompensationAccrualSummary {
    pub id: String,
    pub clinic_id: String,
    pub status: String,
    pub patient_name: String,
    pub service_code: String,
    pub service_name: String,
    pub service_amount: f64,
    pub earned_progress_percent: f64,
    pub doctor_pool_amount: f64,
    pub assistant_pool_amount: f64,
    pub total_amount: f64,
    pub rule_name: Option<String>,
    pub created_at: String,
    pub created_at_iso: String,
    pub lines: Vec<CompensationAccrualLineSummary>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PayrollRunSummary {
    pub id: String,
    pub clinic_id: Option<String>,
    pub status: String,
    pub clinic_name: Option<String>,
    pub period_start: String,
    pub period_end: String,
    pub gross_amount: f64,
    pub deduction_amount: f64,
    pub net_amount: f64,
    pub line_count: i64,
    pub generated_at: String,
    pub approved_at: Option<String>,
    pub paid_at: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PayrollPolicySummary {
    pub id: String,
    pub clinic_id: Option<String>,
    pub clinic_name: Option<String>,
    pub scope_key: String,
    pub name: String,
    pub include_base_salary: bool,
    pub standard_workdays: i32,
    pub tax_percent: f64,
    pub insurance_percent: f64,
    pub other_deduction_amount: f64,
    pub role_overrides_json: Option<String>,
    pub staff_overrides_json: Option<String>,
    pub active: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StaffShiftSummary {
    pub id: String,
    pub staff_profile_id: String,
    pub staff_name: String,
    pub clinic_id: String,
    pub clinic_name: String,
    pub status: String,
    pub role_on_shift: Option<String>,
    pub starts_at: String,
    pub starts_at_iso: String,
    pub ends_at: String,
    pub ends_at_iso: String,
    pub notes: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttendanceLogSummary {
    pub id: String,
    pub staff_profile_id: String,
    pub staff_name: String,
    pub clinic_id: String,
    pub clinic_name: String,
    pub clock_in_at: String,
    pub clock_in_at_iso: String,
    pub clock_out_at: Option<String>,
    pub clock_out_at_iso: Option<String>,
    pub out_status: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LeaveRequestSummary {
    pub id: String,
    pub staff_profile_id: String,
    pub staff_name: String,
    pub clinic_id: Option<String>,
    pub clinic_name: Option<String>,
    pub leave_type: String,
    pub status: String,
    pub starts_at: String,
    pub starts_at_iso: String,
    pub ends_at: String,
    pub ends_at_iso: String,
    pub hours: Option<f64>,
    pub reason: Option<String>,
    pub decision_note: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StaffPayrollWorkspace {
    pub source: &'static str,
    pub can_mutate: bool,
    pub can_manage_all_clinics: bool,
    pub message: Option<String>,
    pub staff: Vec<PayrollStaffSummary>,
    pub accruals: Vec<CompensationAccrualSummary>,
    pub payroll_runs: Vec<PayrollRunSummary>,
    pub payroll_policies: Vec<PayrollPolicySummary>,
    pub shifts: Vec<StaffShiftSummary>,
    pub attendance_logs: Vec<AttendanceLogSummary>,
    pub leave_requests: Vec<LeaveRequestSummary>,
}

// ============================================================================
// Accounting Workspace (GET)
// ============================================================================

pub async fn accounting_workspace(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<AccountingQuery>,
) -> Result<Json<AccountingWorkspace>, ApiError> {
    auth.require_view(ViewKey::Accounting)?;

    let now = OffsetDateTime::now_utc();
    let period_month = normalize_accounting_period_month(query.period_month.as_deref(), now);
    let (start_utc, end_utc) = month_bounds_utc(&period_month)?;
    let start_prim = to_utc_primitive(start_utc);
    let end_prim = to_utc_primitive(end_utc);
    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;

    let db = state.pool.get().await?;

    let category_rows = db
        .query(
            r#"SELECT
                "id", "code", "name", "nameEn", "kind",
                round("targetPercent" * 100)::bigint,
                round("warningPercent" * 100)::bigint,
                "sortOrder", "active"
               FROM "AccountingCategory"
               WHERE "organizationId" = $1
                 AND "active" = true
               ORDER BY "sortOrder" ASC"#,
            &[org_id],
        )
        .await?;

    let categories: Vec<AccountingCategorySummary> = category_rows
        .into_iter()
        .map(|row| {
            let kind_raw: String = row.get(4);
            let target_bp: Option<i64> = row.get(5);
            let warning_bp: Option<i64> = row.get(6);
            AccountingCategorySummary {
                id: row.get(0),
                code: row.get(1),
                name: row.get(2),
                name_en: row.get(3),
                kind: normalize_accounting_kind(&kind_raw),
                target_percent: target_bp.map(cents_to_f64),
                warning_percent: warning_bp.map(cents_to_f64),
                sort_order: row.get(7),
                active: row.get(8),
            }
        })
        .collect();

    let category_by_code: HashMap<&str, (&str, &str, &str)> = categories
        .iter()
        .map(|c| {
            (
                c.code.as_str(),
                (c.id.as_str(), c.code.as_str(), c.name.as_str()),
            )
        })
        .collect();

    let entry_rows = db
        .query(
            r#"SELECT
                e."id",
                e."clinicId",
                c."name",
                e."categoryId",
                cat."code",
                cat."name",
                e."kind",
                round(e."amount" * 100)::bigint,
                e."occurredAt",
                e."vendor",
                e."description",
                e."paymentMethod",
                e."reference",
                e."attachmentFileName",
                e."attachmentMimeType",
                e."attachmentSizeBytes",
                e."attachmentStorageKey",
                e."attachmentThumbnailStorageKey",
                e."sourceType",
                e."sourceId",
                e."locked"
               FROM "AccountingEntry" e
               JOIN "AccountingCategory" cat ON cat."id" = e."categoryId"
               LEFT JOIN "Clinic" c ON c."id" = e."clinicId"
               WHERE e."organizationId" = $1
                 AND e."occurredAt" >= $2
                 AND e."occurredAt" < $3
                 AND (e."clinicId" IS NULL OR e."clinicId" = ANY($4))
               ORDER BY e."occurredAt" DESC
               LIMIT 400"#,
            &[org_id, &start_prim, &end_prim, clinic_ids],
        )
        .await?;

    let mut all_entries: Vec<AccountingEntrySummary> = Vec::with_capacity(entry_rows.len());
    for row in entry_rows {
        let id: String = row.get(0);
        let kind_raw: String = row.get(6);
        let amount_cents: i64 = row.get(7);
        let occurred_at = row.get::<_, PrimitiveDateTime>(8).assume_utc();
        let storage_key: Option<String> = row.get(16);
        let thumb_key: Option<String> = row.get(17);

        all_entries.push(AccountingEntrySummary {
            attachment_url: storage_key
                .as_ref()
                .map(|_| format!("/accounting-attachments/{id}")),
            attachment_thumbnail_url: thumb_key
                .as_ref()
                .map(|_| format!("/accounting-attachments/{id}?variant=thumbnail")),
            id,
            clinic_id: row.get(1),
            clinic_name: row.get(2),
            category_id: row.get(3),
            category_code: row.get(4),
            category_name: row.get(5),
            kind: normalize_accounting_kind(&kind_raw),
            amount: cents_to_f64(amount_cents),
            occurred_at: format_vietnam_date_iso(occurred_at),
            occurred_at_iso: format_iso_utc(occurred_at),
            vendor: row.get(9),
            description: row.get(10),
            payment_method: row.get(11),
            reference: row.get(12),
            attachment_file_name: row.get(13),
            attachment_mime_type: row.get(14),
            attachment_size_bytes: row.get(15),
            source_type: row.get(18),
            source_id: row.get(19),
            locked: row.get(20),
            amount_cents,
            occurred_at_ts: occurred_at.unix_timestamp_nanos(),
        });
    }

    if !clinic_ids.is_empty()
        && let Some(&(cat_id, cat_code, cat_name)) = category_by_code.get("COLLECTIONS")
    {
        let receipt_rows = db
            .query(
                r#"SELECT
                    r."id",
                    r."clinicId",
                    c."name",
                    r."receiptNo",
                    p."fullName",
                    round(r."amount" * 100)::bigint,
                    r."receivedAt",
                    r."method",
                    r."reference"
                   FROM "Receipt" r
                   JOIN "Patient" p ON p."id" = r."patientId"
                   JOIN "Clinic" c ON c."id" = r."clinicId"
                   WHERE r."organizationId" = $1
                     AND r."clinicId" = ANY($2)
                     AND r."method" <> 'credit_balance'
                     AND r."receivedAt" >= $3
                     AND r."receivedAt" < $4
                   ORDER BY r."receivedAt" DESC
                   LIMIT 500"#,
                &[org_id, clinic_ids, &start_prim, &end_prim],
            )
            .await?;

        for row in receipt_rows {
            let receipt_id: String = row.get(0);
            let receipt_no: String = row.get(3);
            let patient_name: String = row.get(4);
            let amount_cents: i64 = row.get(5);
            if amount_cents <= 0 {
                continue;
            }
            let received_at = row.get::<_, PrimitiveDateTime>(6).assume_utc();
            all_entries.push(AccountingEntrySummary {
                id: format!("receipt-{receipt_id}"),
                clinic_id: Some(row.get(1)),
                clinic_name: Some(row.get(2)),
                category_id: cat_id.to_owned(),
                category_code: cat_code.to_owned(),
                category_name: cat_name.to_owned(),
                kind: "INCOME",
                amount: cents_to_f64(amount_cents),
                occurred_at: format_vietnam_date_iso(received_at),
                occurred_at_iso: format_iso_utc(received_at),
                vendor: None,
                description: format!("Phiếu thu {receipt_no} - {patient_name}"),
                payment_method: Some(row.get(7)),
                reference: row.get(8),
                attachment_file_name: None,
                attachment_mime_type: None,
                attachment_size_bytes: None,
                attachment_url: None,
                attachment_thumbnail_url: None,
                source_type: "billing_receipt".to_owned(),
                source_id: Some(receipt_id),
                locked: true,
                amount_cents,
                occurred_at_ts: received_at.unix_timestamp_nanos(),
            });
        }
    }

    if let Some(&(cat_id, cat_code, cat_name)) = category_by_code.get("CLINICAL_PAYROLL") {
        let payroll_rows = db
            .query(
                r#"SELECT
                    pr."id",
                    pr."clinicId",
                    c."name",
                    round(pr."netAmount" * 100)::bigint,
                    COALESCE(pr."paidAt", pr."generatedAt"),
                    pr."periodStart",
                    pr."periodEnd"
                   FROM "PayrollRun" pr
                   LEFT JOIN "Clinic" c ON c."id" = pr."clinicId"
                   WHERE pr."organizationId" = $1
                     AND pr."status" = 'PAID'::"PayrollStatus"
                     AND pr."paidAt" >= $2
                     AND pr."paidAt" < $3
                     AND (pr."clinicId" IS NULL OR pr."clinicId" = ANY($4))"#,
                &[org_id, &start_prim, &end_prim, clinic_ids],
            )
            .await?;

        for row in payroll_rows {
            let run_id: String = row.get(0);
            let net_cents: i64 = row.get(3);
            if net_cents <= 0 {
                continue;
            }
            let occurred_at = row.get::<_, PrimitiveDateTime>(4).assume_utc();
            let period_start = row.get::<_, PrimitiveDateTime>(5).assume_utc();
            let period_end = row.get::<_, PrimitiveDateTime>(6).assume_utc();
            all_entries.push(AccountingEntrySummary {
                id: format!("payroll-{run_id}"),
                clinic_id: row.get(1),
                clinic_name: row.get(2),
                category_id: cat_id.to_owned(),
                category_code: cat_code.to_owned(),
                category_name: cat_name.to_owned(),
                kind: "EXPENSE",
                amount: cents_to_f64(net_cents),
                occurred_at: format_vietnam_date_iso(occurred_at),
                occurred_at_iso: format_iso_utc(occurred_at),
                vendor: None,
                description: format!(
                    "Payroll {} - {}",
                    format_vietnam_date_iso(period_start),
                    format_vietnam_date_iso(period_end)
                ),
                payment_method: Some("payroll".to_owned()),
                reference: Some(run_id.clone()),
                attachment_file_name: None,
                attachment_mime_type: None,
                attachment_size_bytes: None,
                attachment_url: None,
                attachment_thumbnail_url: None,
                source_type: "payroll_run".to_owned(),
                source_id: Some(run_id),
                locked: true,
                amount_cents: net_cents,
                occurred_at_ts: occurred_at.unix_timestamp_nanos(),
            });
        }
    }

    if let Some(&(cat_id, cat_code, cat_name)) = category_by_code.get("SUPPLIES") {
        let po_rows = db
            .query(
                r#"SELECT
                    po."id",
                    po."clinicId",
                    c."name",
                    po."poNo",
                    s."name",
                    COALESCE(po."receivedAt", po."updatedAt"),
                    COALESCE(round(SUM(pol."receivedQuantity" * pol."unitCost") * 100), 0)::bigint
                   FROM "PurchaseOrder" po
                   JOIN "InventorySupplier" s ON s."id" = po."supplierId"
                   LEFT JOIN "Clinic" c ON c."id" = po."clinicId"
                   LEFT JOIN "PurchaseOrderLine" pol ON pol."purchaseOrderId" = po."id"
                   WHERE po."organizationId" = $1
                     AND po."status" IN ('RECEIVED', 'PARTIAL')
                     AND (
                         (po."receivedAt" >= $2 AND po."receivedAt" < $3)
                         OR (
                             po."status" = 'PARTIAL'
                             AND po."receivedAt" IS NULL
                             AND po."updatedAt" >= $2
                             AND po."updatedAt" < $3
                         )
                     )
                     AND (po."clinicId" IS NULL OR po."clinicId" = ANY($4))
                   GROUP BY po."id", c."name", s."name""#,
                &[org_id, &start_prim, &end_prim, clinic_ids],
            )
            .await?;

        for row in po_rows {
            let po_id: String = row.get(0);
            let po_no: String = row.get(3);
            let supplier_name: String = row.get(4);
            let amount_cents: i64 = row.get(6);
            if amount_cents <= 0 {
                continue;
            }
            let occurred_at = row.get::<_, PrimitiveDateTime>(5).assume_utc();
            all_entries.push(AccountingEntrySummary {
                id: format!("purchase-{po_id}"),
                clinic_id: row.get(1),
                clinic_name: row.get(2),
                category_id: cat_id.to_owned(),
                category_code: cat_code.to_owned(),
                category_name: cat_name.to_owned(),
                kind: "EXPENSE",
                amount: cents_to_f64(amount_cents),
                occurred_at: format_vietnam_date_iso(occurred_at),
                occurred_at_iso: format_iso_utc(occurred_at),
                vendor: None,
                description: format!("{po_no} - {supplier_name}"),
                payment_method: Some("purchase_order".to_owned()),
                reference: Some(po_no),
                attachment_file_name: None,
                attachment_mime_type: None,
                attachment_size_bytes: None,
                attachment_url: None,
                attachment_thumbnail_url: None,
                source_type: "purchase_order".to_owned(),
                source_id: Some(po_id),
                locked: true,
                amount_cents,
                occurred_at_ts: occurred_at.unix_timestamp_nanos(),
            });
        }
    }

    all_entries.sort_by_key(|left| std::cmp::Reverse(left.occurred_at_ts));

    let budget_rows = db
        .query(
            r#"SELECT
                "id",
                "clinicId",
                "categoryId",
                "periodMonth",
                round("targetPercent" * 100)::bigint,
                round("warningPercent" * 100)::bigint
               FROM "AccountingBudgetTarget"
               WHERE "organizationId" = $1
                 AND "periodMonth" = $2
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($3))"#,
            &[org_id, &period_month, clinic_ids],
        )
        .await?;

    let budget_targets: Vec<AccountingBudgetTargetSummary> = budget_rows
        .into_iter()
        .map(|row| {
            let target_bp: i64 = row.get(4);
            let warning_bp: Option<i64> = row.get(5);
            AccountingBudgetTargetSummary {
                id: row.get(0),
                clinic_id: row.get(1),
                category_id: row.get(2),
                period_month: row.get(3),
                target_percent: cents_to_f64(target_bp),
                warning_percent: warning_bp.map(cents_to_f64),
            }
        })
        .collect();

    let clinics_count: i64 = if clinic_ids.is_empty() {
        0
    } else {
        db.query_one(
            r#"SELECT COUNT(*)::bigint
               FROM "Clinic"
               WHERE "organizationId" = $1
                 AND "id" = ANY($2)"#,
            &[org_id, clinic_ids],
        )
        .await?
        .get(0)
    };

    let (summary, collections_cents) = build_accounting_summary(&period_month, &all_entries);
    let pnl_lines = build_pnl_lines(
        &all_entries,
        &categories,
        &budget_targets,
        collections_cents,
    );

    let can_mutate =
        has_any_role(auth.session.role_context(), MUTABLE_ACCOUNTING_ROLES) && clinics_count > 0;
    let message = if clinics_count == 0 {
        Some("Chưa có dữ liệu trong phạm vi hiện tại.".to_owned())
    } else {
        None
    };

    Ok(Json(AccountingWorkspace {
        source: "database",
        can_mutate,
        message,
        generated_at: format_en_gb_vietnam_datetime(now),
        period_month,
        categories,
        entries: all_entries,
        budget_targets,
        pnl_lines,
        summary,
    }))
}

// ============================================================================
// Accounting Actions (2 exported actions from src/app/(app)/accounting/actions.ts)
// ============================================================================

pub async fn create_accounting_entry(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    submission: Submission<CreateAccountingEntryRequest>,
) -> ApiResult<(StatusCode, Json<CreateAccountingEntryResponse>)> {
    auth.require_view(ViewKey::Accounting)?;
    if !has_any_role(auth.session.role_context(), MUTABLE_ACCOUNTING_ROLES) {
        return Err(ApiError::Forbidden);
    }
    let Submission {
        data: payload,
        mut files,
    } = submission;
    if files.len() > 1 {
        return Err(ApiError::BadRequest("Attach one picture to an entry."));
    }
    let attachment = files.pop();
    if let Some(ref file) = attachment {
        file.require_image(MAX_ATTACHMENT_BYTES)?;
    }

    let clinic_id = normalize_optional(
        payload.clinic_id.as_deref(),
        MAX_ID_LEN,
        "Clinic ID is too long.",
    )?;
    if let Some(ref cid) = clinic_id
        && !auth.accessible_clinic_ids.iter().any(|id| id == cid)
    {
        return Err(ApiError::Forbidden);
    }

    let category_id =
        require_non_empty(&payload.category_id, MAX_ID_LEN, "Category ID is required.")?;
    let kind = parse_accounting_kind(&payload.kind)?;
    let amount_cents = parse_money_cents(&payload.amount)?;
    if amount_cents <= 0 {
        return Err(ApiError::BadRequest(
            "Accounting entry amount must be positive.",
        ));
    }
    let occurred_at_utc = parse_vietnam_date_midnight(&payload.occurred_at)?;
    let description = require_non_empty(
        &payload.description,
        MAX_TEXT_LEN,
        "Description is required.",
    )?;
    let vendor = normalize_optional(
        payload.vendor.as_deref(),
        MAX_TEXT_LEN,
        "Vendor is too long.",
    )?;
    let payment_method = normalize_optional(
        payload.payment_method.as_deref(),
        MAX_ID_LEN,
        "Payment method is too long.",
    )?;
    let reference = normalize_optional(
        payload.reference.as_deref(),
        MAX_TEXT_LEN,
        "Reference is too long.",
    )?;

    let org_id = &auth.session.organization_id;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());
    let occurred_at = to_utc_primitive(occurred_at_utc);

    let mut db = state.pool.get().await?;
    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::ReadCommitted)
        .start()
        .await?;

    ensure_accounting_categories(&tx, org_id, now).await?;

    let category = tx
        .query_opt(
            r#"SELECT "id", "kind"
               FROM "AccountingCategory"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "active" = true"#,
            &[&category_id, org_id],
        )
        .await?
        .ok_or(ApiError::BadRequest(
            "Selected accounting category was not found.",
        ))?;

    let category_kind: String = category.get(1);
    if category_kind != kind {
        return Err(ApiError::BadRequest(
            "Entry kind does not match the selected accounting category.",
        ));
    }

    let entry_id = generate_id("acc_")?;
    let actor_id = database_actor_id(&auth.session.user_id);
    let mut stored = match attachment {
        Some(file) => {
            ensure_uploads_allowed(&tx, &auth).await?;
            let root = storage_root(&state)?;
            Some(StoredFile::write(&root, "accounting-attachments", org_id, &entry_id, file).await?)
        }
        None => None,
    };
    let attachment_size = stored.as_ref().map(|file| file.size_bytes);

    tx.execute(
        r#"INSERT INTO "AccountingEntry" (
               "id", "organizationId", "clinicId", "categoryId", "kind", "amount",
               "occurredAt", "vendor", "description", "paymentMethod", "reference",
               "sourceType", "locked", "createdById", "createdAt", "updatedAt",
               "attachmentFileName", "attachmentMimeType", "attachmentSizeBytes",
               "attachmentStorageProvider", "attachmentStorageKey"
           )
           VALUES (
               $1, $2, $3, $4, $5, $6::bigint / 100.0,
               $7, $8, $9, $10, $11,
               'manual', false, $12, $13, $13,
               $14, $15, $16, $17, $18
           )"#,
        &[
            &entry_id,
            org_id,
            &clinic_id,
            &category_id,
            &kind,
            &amount_cents,
            &occurred_at,
            &vendor,
            &description,
            &payment_method,
            &reference,
            &actor_id,
            &now,
            &stored.as_ref().map(|file| &file.file_name),
            &stored.as_ref().map(|file| &file.mime_type),
            &attachment_size,
            &stored.as_ref().map(|_| "local"),
            &stored.as_ref().map(|file| &file.storage_key),
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "accounting.entry_created",
            entity_type: "AccountingEntry",
            entity_id: Some(&entry_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "clinicId": clinic_id,
                "categoryId": category_id,
                "kind": kind,
                "amount": cents_to_f64(amount_cents),
                "attachmentSizeBytes": attachment_size,
                "hasAttachment": attachment_size.is_some(),
            })),
        },
    )
    .await?;

    if let Some(ref mut file) = stored {
        file.keep();
    }
    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(CreateAccountingEntryResponse {
            ok: true,
            id: entry_id,
            category_id,
            kind,
            amount: cents_to_f64(amount_cents),
        }),
    ))
}

pub async fn update_accounting_budget_target(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateAccountingBudgetTargetRequest>,
) -> ApiResult<Json<UpdateAccountingBudgetTargetResponse>> {
    auth.require_view(ViewKey::Accounting)?;
    if !has_any_role(auth.session.role_context(), MUTABLE_ACCOUNTING_ROLES) {
        return Err(ApiError::Forbidden);
    }

    let clinic_id = normalize_optional(
        payload.clinic_id.as_deref(),
        MAX_ID_LEN,
        "Clinic ID is too long.",
    )?;
    if let Some(ref cid) = clinic_id
        && !auth.accessible_clinic_ids.iter().any(|id| id == cid)
    {
        return Err(ApiError::Forbidden);
    }

    let category_id =
        require_non_empty(&payload.category_id, MAX_ID_LEN, "Category ID is required.")?;
    let period_month = payload.period_month.trim().to_owned();
    if !is_valid_period_month(&period_month) {
        return Err(ApiError::BadRequest(
            "Period month must be in YYYY-MM format.",
        ));
    }
    let target_bp = parse_percent_bp(&payload.target_percent)?;
    let warning_bp = match payload.warning_percent {
        Some(ref value) => parse_optional_percent_bp(value)?,
        None => None,
    };

    let org_id = &auth.session.organization_id;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::ReadCommitted)
        .start()
        .await?;

    let lock_key = format!("{org_id}:{category_id}:{period_month}");
    lock_resources_ordered(&tx, &[("accounting_budget", lock_key.as_str())]).await?;

    ensure_accounting_categories(&tx, org_id, now).await?;

    let category_exists = tx
        .query_opt(
            r#"SELECT 1
               FROM "AccountingCategory"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "active" = true"#,
            &[&category_id, org_id],
        )
        .await?;
    if category_exists.is_none() {
        return Err(ApiError::BadRequest(
            "Selected accounting category was not found.",
        ));
    }

    let existing = tx
        .query_opt(
            r#"SELECT "id"
               FROM "AccountingBudgetTarget"
               WHERE "organizationId" = $1
                 AND "clinicId" IS NOT DISTINCT FROM $2
                 AND "categoryId" = $3
                 AND "periodMonth" = $4
               FOR UPDATE"#,
            &[org_id, &clinic_id, &category_id, &period_month],
        )
        .await?;

    let target_id = if let Some(row) = existing {
        let id: String = row.get(0);
        tx.execute(
            r#"UPDATE "AccountingBudgetTarget"
               SET "targetPercent" = $1::bigint / 100.0,
                   "warningPercent" = $2::bigint / 100.0,
                   "updatedAt" = $3
               WHERE "id" = $4"#,
            &[&target_bp, &warning_bp, &now, &id],
        )
        .await?;
        id
    } else {
        let id = generate_id("abt_")?;
        tx.execute(
            r#"INSERT INTO "AccountingBudgetTarget" (
                   "id", "organizationId", "clinicId", "categoryId", "periodMonth",
                   "targetPercent", "warningPercent", "createdAt", "updatedAt"
               )
               VALUES (
                   $1, $2, $3, $4, $5,
                   $6::bigint / 100.0, $7::bigint / 100.0, $8, $8
               )"#,
            &[
                &id,
                org_id,
                &clinic_id,
                &category_id,
                &period_month,
                &target_bp,
                &warning_bp,
                &now,
            ],
        )
        .await?;
        id
    };

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: database_actor_id(&auth.session.user_id),
            action: "accounting.budget_target_updated",
            entity_type: "AccountingBudgetTarget",
            entity_id: Some(&target_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "clinicId": clinic_id,
                "categoryId": category_id,
                "periodMonth": period_month,
                "targetPercent": cents_to_f64(target_bp),
                "warningPercent": warning_bp.map(cents_to_f64),
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(UpdateAccountingBudgetTargetResponse {
        ok: true,
        id: target_id,
        category_id,
        period_month,
        target_percent: cents_to_f64(target_bp),
        warning_percent: warning_bp.map(cents_to_f64),
    }))
}

async fn ensure_accounting_categories(
    tx: &Transaction<'_>,
    org_id: &str,
    now: PrimitiveDateTime,
) -> ApiResult<()> {
    for cat in DEFAULT_ACCOUNTING_CATEGORIES {
        let id = generate_id("acat_")?;
        tx.execute(
            r#"INSERT INTO "AccountingCategory" (
                   "id", "organizationId", "code", "name", "nameEn", "kind",
                   "targetPercent", "warningPercent", "sortOrder", "active", "createdAt", "updatedAt"
               )
               VALUES (
                   $1, $2, $3, $4, $5, $6,
                   $7::bigint / 100.0, $8::bigint / 100.0, $9, true, $10, $10
               )
               ON CONFLICT ("organizationId", "code") DO NOTHING"#,
            &[
                &id,
                &org_id,
                &cat.code,
                &cat.name,
                &cat.name_en,
                &cat.kind,
                &cat.target_percent,
                &cat.warning_percent,
                &cat.sort_order,
                &now,
            ],
        )
        .await?;
    }
    Ok(())
}

// ============================================================================
// Payroll Workspace (GET) — Management (ViewKey::Staff) & Self (ViewKey::EmployeeApp)
// ============================================================================

pub async fn payroll_workspace(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<PayrollQuery>,
) -> Result<Json<StaffPayrollWorkspace>, ApiError> {
    let self_scope = query
        .scope
        .as_deref()
        .is_some_and(|s| s.trim().eq_ignore_ascii_case("self"));

    if self_scope {
        auth.require_view(ViewKey::EmployeeApp)?;
    } else {
        auth.require_view(ViewKey::Staff)?;
    }

    let org_id = &auth.session.organization_id;
    let user_id = &auth.session.user_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let now = OffsetDateTime::now_utc();

    let mut db = state.pool.get().await?;
    {
        let tx = db.transaction().await?;
        ensure_staff_profiles(&tx, &auth, self_scope).await?;
        tx.commit().await?;
    }
    reject_stale_leave_requests(&mut db, &auth, self_scope, now).await?;

    let staff_rows = db
        .query(
            r#"SELECT
                sp."id",
                sp."userId",
                sp."employeeCode",
                u."fullName",
                u."role"::text,
                u."active",
                c."id",
                c."name",
                round(sp."baseSalary" * 100)::bigint,
                sp."active"
               FROM "StaffProfile" sp
               JOIN "User" u ON u."id" = sp."userId"
               LEFT JOIN "Clinic" c ON c."id" = sp."clinicId"
               WHERE sp."organizationId" = $1
                 AND ($2::boolean = false OR sp."userId" = $3)
                 AND (sp."clinicId" IS NULL OR sp."clinicId" = ANY($4))
               ORDER BY sp."employeeCode" ASC"#,
            &[org_id, &self_scope, user_id, clinic_ids],
        )
        .await?;

    let staff: Vec<PayrollStaffSummary> = staff_rows
        .into_iter()
        .map(|row| {
            let user_active: bool = row.get(5);
            let profile_active: bool = row.get(9);
            let base_salary_cents: Option<i64> = row.get(8);
            PayrollStaffSummary {
                id: row.get(0),
                user_id: row.get(1),
                employee_code: row.get(2),
                full_name: row.get(3),
                role: row.get(4),
                clinic_id: row.get(6),
                clinic_name: row.get(7),
                base_salary: base_salary_cents.map(cents_to_f64),
                active: profile_active && user_active,
            }
        })
        .collect();

    let accrual_limit: i64 = if self_scope { 500 } else { 100 };
    let accrual_rows = db
        .query(
            r#"SELECT
                ca."id",
                ca."clinicId",
                ca."status"::text,
                p."fullName",
                ts."serviceCode",
                ts."serviceName",
                round(ca."serviceAmount" * 100)::bigint,
                round(ca."earnedProgressPercent" * 100)::bigint,
                round(ca."doctorPoolAmount" * 100)::bigint,
                round(ca."assistantPoolAmount" * 100)::bigint,
                round(ca."totalAmount" * 100)::bigint,
                ca."ruleName",
                ca."createdAt"
               FROM "CompensationAccrual" ca
               JOIN "TreatmentService" ts ON ts."id" = ca."treatmentServiceId"
               JOIN "Patient" p ON p."id" = ts."patientId"
               WHERE ca."organizationId" = $1
                 AND ca."clinicId" = ANY($2)
                 AND (
                     $3::boolean = false
                     OR EXISTS (
                         SELECT 1
                         FROM "CompensationAccrualLine" cal
                         WHERE cal."accrualId" = ca."id"
                           AND cal."userId" = $4
                     )
                 )
               ORDER BY ca."createdAt" DESC
               LIMIT $5"#,
            &[org_id, clinic_ids, &self_scope, user_id, &accrual_limit],
        )
        .await?;

    let mut lines_by_accrual: HashMap<String, Vec<CompensationAccrualLineSummary>> = HashMap::new();
    if !accrual_rows.is_empty() {
        let accrual_ids: Vec<String> = accrual_rows.iter().map(|r| r.get(0)).collect();
        let line_rows = db
            .query(
                r#"SELECT
                    cal."id",
                    cal."accrualId",
                    cal."userId",
                    u."fullName",
                    cal."pool"::text,
                    cal."role"::text,
                    round(cal."amount" * 100)::bigint,
                    cal."payrollLineId"
                   FROM "CompensationAccrualLine" cal
                   JOIN "User" u ON u."id" = cal."userId"
                   WHERE cal."accrualId" = ANY($1)
                     AND ($2::boolean = false OR cal."userId" = $3)
                   ORDER BY cal."amount" DESC"#,
                &[&accrual_ids, &self_scope, user_id],
            )
            .await?;

        for row in line_rows {
            let accrual_id: String = row.get(1);
            lines_by_accrual
                .entry(accrual_id)
                .or_default()
                .push(CompensationAccrualLineSummary {
                    id: row.get(0),
                    user_id: row.get(2),
                    user_name: row.get(3),
                    pool: row.get(4),
                    role: row.get(5),
                    amount: cents_to_f64(row.get(6)),
                    payroll_line_id: row.get(7),
                });
        }
    }

    let accruals: Vec<CompensationAccrualSummary> = accrual_rows
        .into_iter()
        .map(|row| {
            let id: String = row.get(0);
            let created_at = row.get::<_, PrimitiveDateTime>(12).assume_utc();
            let lines = lines_by_accrual.remove(&id).unwrap_or_default();
            CompensationAccrualSummary {
                id,
                clinic_id: row.get(1),
                status: row.get(2),
                patient_name: row.get(3),
                service_code: row.get(4),
                service_name: row.get(5),
                service_amount: cents_to_f64(row.get(6)),
                earned_progress_percent: cents_to_f64(row.get(7)),
                doctor_pool_amount: cents_to_f64(row.get(8)),
                assistant_pool_amount: cents_to_f64(row.get(9)),
                total_amount: cents_to_f64(row.get(10)),
                rule_name: row.get(11),
                created_at: format_en_gb_vietnam_datetime(created_at),
                created_at_iso: format_iso_utc(created_at),
                lines,
            }
        })
        .collect();

    // Organization-wide runs list every clinic's pay.
    let can_manage_all = can_use_all_clinics(auth.session.role_context());
    let run_rows = db
        .query(
            r#"SELECT
                pr."id",
                pr."clinicId",
                pr."status"::text,
                c."name",
                pr."periodStart",
                pr."periodEnd",
                round(pr."grossAmount" * 100)::bigint,
                round(pr."deductionAmount" * 100)::bigint,
                round(pr."netAmount" * 100)::bigint,
                (SELECT COUNT(*)::bigint FROM "PayrollLine" pl WHERE pl."payrollRunId" = pr."id"),
                pr."generatedAt",
                pr."approvedAt",
                pr."paidAt"
               FROM "PayrollRun" pr
               LEFT JOIN "Clinic" c ON c."id" = pr."clinicId"
               WHERE pr."organizationId" = $1
                 AND (
                     (pr."clinicId" IS NULL AND ($3::boolean OR $5::boolean))
                     OR pr."clinicId" = ANY($2)
                 )
                 AND (
                     $3::boolean = false
                     OR EXISTS (
                         SELECT 1
                         FROM "PayrollLine" pl
                         JOIN "StaffProfile" sp ON sp."id" = pl."staffProfileId"
                         WHERE pl."payrollRunId" = pr."id"
                           AND sp."userId" = $4
                     )
                 )
               ORDER BY pr."generatedAt" DESC
               LIMIT 12"#,
            &[org_id, clinic_ids, &self_scope, user_id, &can_manage_all],
        )
        .await?;

    let payroll_runs: Vec<PayrollRunSummary> = run_rows
        .into_iter()
        .map(|row| {
            let period_start = row.get::<_, PrimitiveDateTime>(4).assume_utc();
            let period_end = row.get::<_, PrimitiveDateTime>(5).assume_utc();
            let generated_at = row.get::<_, PrimitiveDateTime>(10).assume_utc();
            let approved_at = row
                .get::<_, Option<PrimitiveDateTime>>(11)
                .map(PrimitiveDateTime::assume_utc);
            let paid_at = row
                .get::<_, Option<PrimitiveDateTime>>(12)
                .map(PrimitiveDateTime::assume_utc);
            PayrollRunSummary {
                id: row.get(0),
                clinic_id: row.get(1),
                status: row.get(2),
                clinic_name: row.get(3),
                period_start: format_vietnam_date_iso(period_start),
                period_end: format_vietnam_date_iso(period_end),
                gross_amount: cents_to_f64(row.get(6)),
                deduction_amount: cents_to_f64(row.get(7)),
                net_amount: cents_to_f64(row.get(8)),
                line_count: row.get(9),
                generated_at: format_en_gb_vietnam_datetime(generated_at),
                approved_at: approved_at.map(format_en_gb_vietnam_datetime),
                paid_at: paid_at.map(format_en_gb_vietnam_datetime),
            }
        })
        .collect();

    let policy_rows = db
        .query(
            r#"SELECT
                pp."id",
                pp."clinicId",
                c."name",
                pp."scopeKey",
                pp."name",
                pp."includeBaseSalary",
                pp."standardWorkdays",
                round(pp."taxPercent" * 100)::bigint,
                round(pp."insurancePercent" * 100)::bigint,
                round(pp."otherDeductionAmount" * 100)::bigint,
                pp."roleOverrides",
                pp."staffOverrides",
                pp."active"
               FROM "PayrollPolicy" pp
               LEFT JOIN "Clinic" c ON c."id" = pp."clinicId"
               WHERE pp."organizationId" = $1
                 AND (pp."scopeKey" = 'all' OR pp."clinicId" = ANY($2))
               ORDER BY pp."clinicId" ASC, pp."updatedAt" DESC"#,
            &[org_id, clinic_ids],
        )
        .await?;

    let payroll_policies: Vec<PayrollPolicySummary> = policy_rows
        .into_iter()
        .map(|row| {
            let role_overrides: Option<Value> = row.get(10);
            let staff_overrides: Option<Value> = row.get(11);
            PayrollPolicySummary {
                id: row.get(0),
                clinic_id: row.get(1),
                clinic_name: row.get(2),
                scope_key: row.get(3),
                name: row.get(4),
                include_base_salary: row.get(5),
                standard_workdays: row.get(6),
                tax_percent: cents_to_f64(row.get(7)),
                insurance_percent: cents_to_f64(row.get(8)),
                other_deduction_amount: cents_to_f64(row.get(9)),
                role_overrides_json: role_overrides
                    .as_ref()
                    .and_then(|v| serde_json::to_string_pretty(v).ok()),
                staff_overrides_json: staff_overrides
                    .as_ref()
                    .and_then(|v| serde_json::to_string_pretty(v).ok()),
                active: row.get(12),
            }
        })
        .collect();

    let shift_limit: i64 = if self_scope { 120 } else { 40 };
    let shift_rows = db
        .query(
            r#"SELECT
                sh."id",
                sh."staffProfileId",
                u."fullName",
                c."id",
                c."name",
                sh."status"::text,
                sh."roleOnShift",
                sh."startsAt",
                sh."endsAt",
                sh."notes"
               FROM "StaffShift" sh
               JOIN "StaffProfile" sp ON sp."id" = sh."staffProfileId"
               JOIN "User" u ON u."id" = sp."userId"
               JOIN "Clinic" c ON c."id" = sh."clinicId"
               WHERE sh."organizationId" = $1
                 AND sh."clinicId" = ANY($2)
                 AND ($3::boolean = false OR sp."userId" = $4)
               ORDER BY sh."startsAt" DESC
               LIMIT $5"#,
            &[org_id, clinic_ids, &self_scope, user_id, &shift_limit],
        )
        .await?;

    let shifts: Vec<StaffShiftSummary> = shift_rows
        .into_iter()
        .map(|row| {
            let starts_at = row.get::<_, PrimitiveDateTime>(7).assume_utc();
            let ends_at = row.get::<_, PrimitiveDateTime>(8).assume_utc();
            StaffShiftSummary {
                id: row.get(0),
                staff_profile_id: row.get(1),
                staff_name: row.get(2),
                clinic_id: row.get(3),
                clinic_name: row.get(4),
                status: row.get(5),
                role_on_shift: row.get(6),
                starts_at: format_en_gb_vietnam_datetime(starts_at),
                starts_at_iso: format_iso_utc(starts_at),
                ends_at: format_en_gb_vietnam_datetime(ends_at),
                ends_at_iso: format_iso_utc(ends_at),
                notes: row.get(9),
            }
        })
        .collect();

    let attendance_limit: i64 = if self_scope { 120 } else { 40 };
    let attendance_rows = db
        .query(
            r#"SELECT
                al."id",
                al."staffProfileId",
                u."fullName",
                c."id",
                c."name",
                al."clockInAt",
                al."clockOutAt",
                al."outStatus",
                al."note"
               FROM "AttendanceLog" al
               JOIN "StaffProfile" sp ON sp."id" = al."staffProfileId"
               JOIN "User" u ON u."id" = sp."userId"
               JOIN "Clinic" c ON c."id" = al."clinicId"
               WHERE al."organizationId" = $1
                 AND al."clinicId" = ANY($2)
                 AND ($3::boolean = false OR sp."userId" = $4)
               ORDER BY al."clockInAt" DESC
               LIMIT $5"#,
            &[org_id, clinic_ids, &self_scope, user_id, &attendance_limit],
        )
        .await?;

    let attendance_logs: Vec<AttendanceLogSummary> = attendance_rows
        .into_iter()
        .map(|row| {
            let clock_in = row.get::<_, PrimitiveDateTime>(5).assume_utc();
            let clock_out = row
                .get::<_, Option<PrimitiveDateTime>>(6)
                .map(PrimitiveDateTime::assume_utc);
            AttendanceLogSummary {
                id: row.get(0),
                staff_profile_id: row.get(1),
                staff_name: row.get(2),
                clinic_id: row.get(3),
                clinic_name: row.get(4),
                clock_in_at: format_en_gb_vietnam_datetime(clock_in),
                clock_in_at_iso: format_iso_utc(clock_in),
                clock_out_at: clock_out.map(format_en_gb_vietnam_datetime),
                clock_out_at_iso: clock_out.map(format_iso_utc),
                out_status: row.get(7),
                note: row.get(8),
            }
        })
        .collect();

    let leave_rows = db
        .query(
            r#"SELECT
                lr."id",
                lr."staffProfileId",
                u."fullName",
                c."id",
                c."name",
                lr."leaveType",
                lr."status"::text,
                lr."startsAt",
                lr."endsAt",
                round(lr."hours" * 100)::bigint,
                lr."reason",
                lr."decisionNote"
               FROM "LeaveRequest" lr
               JOIN "StaffProfile" sp ON sp."id" = lr."staffProfileId"
               JOIN "User" u ON u."id" = sp."userId"
               LEFT JOIN "Clinic" c ON c."id" = lr."clinicId"
               WHERE lr."organizationId" = $1
                 AND (lr."clinicId" IS NULL OR lr."clinicId" = ANY($2))
                 AND ($3::boolean = false OR sp."userId" = $4)
               ORDER BY lr."createdAt" DESC
               LIMIT 40"#,
            &[org_id, clinic_ids, &self_scope, user_id],
        )
        .await?;

    let leave_requests: Vec<LeaveRequestSummary> = leave_rows
        .into_iter()
        .map(|row| {
            let starts_at = row.get::<_, PrimitiveDateTime>(7).assume_utc();
            let ends_at = row.get::<_, PrimitiveDateTime>(8).assume_utc();
            let hours_bp: Option<i64> = row.get(9);
            LeaveRequestSummary {
                id: row.get(0),
                staff_profile_id: row.get(1),
                staff_name: row.get(2),
                clinic_id: row.get(3),
                clinic_name: row.get(4),
                leave_type: row.get(5),
                status: row.get(6),
                starts_at: format_vietnam_date_iso(starts_at),
                starts_at_iso: format_iso_utc(starts_at),
                ends_at: format_vietnam_date_iso(ends_at),
                ends_at_iso: format_iso_utc(ends_at),
                hours: hours_bp.map(cents_to_f64),
                reason: row.get(10),
                decision_note: row.get(11),
            }
        })
        .collect();

    let can_mutate = if self_scope {
        auth.session.role != AppRole::Patient
    } else {
        has_any_role(auth.session.role_context(), MUTABLE_STAFF_ROLES)
    };
    let message = if staff.is_empty() {
        Some("Chưa có dữ liệu trong phạm vi hiện tại.".to_owned())
    } else {
        None
    };

    Ok(Json(StaffPayrollWorkspace {
        source: "database",
        can_mutate,
        can_manage_all_clinics: can_manage_all,
        message,
        staff,
        accruals,
        payroll_runs,
        payroll_policies,
        shifts,
        attendance_logs,
        leave_requests,
    }))
}

async fn reject_stale_leave_requests(
    db: &mut deadpool_postgres::Object,
    auth: &AuthContext,
    self_scope: bool,
    now: OffsetDateTime,
) -> ApiResult<()> {
    let today_start = to_utc_primitive(vietnam_start_of_today(now));
    let org_id = &auth.session.organization_id;
    let user_id = &auth.session.user_id;
    let clinic_ids = &auth.accessible_clinic_ids;

    let stale_rows = db
        .query(
            r#"SELECT lr."id"
               FROM "LeaveRequest" lr
               JOIN "StaffProfile" sp ON sp."id" = lr."staffProfileId"
               WHERE lr."organizationId" = $1
                 AND lr."status" = 'REQUESTED'::"LeaveStatus"
                 AND lr."startsAt" <= $2
                 AND (lr."clinicId" IS NULL OR lr."clinicId" = ANY($3))
                 AND ($4::boolean = false OR sp."userId" = $5)"#,
            &[org_id, &today_start, clinic_ids, &self_scope, user_id],
        )
        .await?;

    if stale_rows.is_empty() {
        return Ok(());
    }

    let stale_ids: Vec<String> = stale_rows.into_iter().map(|r| r.get(0)).collect();
    let now_prim = to_utc_primitive(now);
    let decision_note = concat!(
        "Tự động từ chối vì đơn chưa được duyệt trước ngày bắt đầu. ",
        "Nghỉ khẩn cấp trong ngày cần quản lý tạo/duyệt trực tiếp."
    );

    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::ReadCommitted)
        .start()
        .await?;

    let updated_rows = tx
        .query(
            r#"UPDATE "LeaveRequest"
               SET "status" = 'REJECTED'::"LeaveStatus",
                   "decisionNote" = $1,
                   "updatedAt" = $2
               WHERE "id" = ANY($3)
                 AND "organizationId" = $4
                 AND "status" = 'REQUESTED'::"LeaveStatus"
               RETURNING "id""#,
            &[&decision_note, &now_prim, &stale_ids, org_id],
        )
        .await?;

    let actor_id = database_actor_id(&auth.session.user_id);
    for row in updated_rows {
        let req_id: String = row.get(0);
        write_audit_log(
            &tx,
            AuditLogEntry {
                organization_id: org_id,
                actor_id,
                action: "leave_request.auto_rejected_stale",
                entity_type: "LeaveRequest",
                entity_id: Some(&req_id),
                ip_address: None,
                metadata: None,
            },
        )
        .await?;
    }

    tx.commit().await?;
    Ok(())
}

// ============================================================================
// Payroll CSV Exports (ViewKey::Staff)
// ============================================================================

pub async fn export_payroll_csv(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<PayrollExportQuery>,
) -> Result<Response, ApiError> {
    auth.require_view(ViewKey::Staff)?;

    let run_id = query
        .run_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or(ApiError::NotFound)?;

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let db = state.pool.get().await?;

    let run_row = db
        .query_opt(
            r#"SELECT
                pr."id",
                pr."status"::text,
                c."name",
                pr."periodStart",
                pr."periodEnd"
               FROM "PayrollRun" pr
               LEFT JOIN "Clinic" c ON c."id" = pr."clinicId"
               WHERE pr."id" = $1
                 AND pr."organizationId" = $2
                 AND ((pr."clinicId" IS NULL AND $4) OR pr."clinicId" = ANY($3))
               LIMIT 1"#,
            &[
                &run_id,
                org_id,
                clinic_ids,
                &can_use_all_clinics(auth.session.role_context()),
            ],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let payroll_run_id: String = run_row.get(0);
    let run_status: String = run_row.get(1);
    let clinic_name: String = run_row
        .get::<_, Option<String>>(2)
        .unwrap_or_else(|| "All clinics".to_owned());
    let period_start = format_vietnam_date_iso(run_row.get::<_, PrimitiveDateTime>(3).assume_utc());
    let period_end = format_vietnam_date_iso(run_row.get::<_, PrimitiveDateTime>(4).assume_utc());

    let line_rows = db
        .query(
            r#"SELECT
                pl."employeeCode",
                u."fullName",
                u."email",
                round(pl."baseAmount" * 100)::bigint,
                round(pl."commissionAmount" * 100)::bigint,
                round(pl."bonusAmount" * 100)::bigint,
                round(pl."deductionAmount" * 100)::bigint,
                round(pl."netAmount" * 100)::bigint,
                pl."metrics"
               FROM "PayrollLine" pl
               JOIN "StaffProfile" sp ON sp."id" = pl."staffProfileId"
               JOIN "User" u ON u."id" = sp."userId"
               WHERE pl."payrollRunId" = $1
               ORDER BY pl."employeeCode" ASC"#,
            &[&payroll_run_id],
        )
        .await?;

    let mut csv_lines: Vec<String> = Vec::with_capacity(line_rows.len() + 1);
    csv_lines.push(
        [
            "payroll_run_id",
            "status",
            "clinic",
            "period_start",
            "period_end",
            "employee_code",
            "employee_name",
            "email",
            "base_vnd",
            "commission_vnd",
            "bonus_vnd",
            "deduction_vnd",
            "net_vnd",
            "worked_days",
            "standard_workdays",
            "monthly_base_salary_vnd",
            "tax_vnd",
            "insurance_vnd",
            "other_deduction_vnd",
        ]
        .into_iter()
        .map(csv_cell)
        .collect::<Vec<_>>()
        .join(","),
    );

    for row in line_rows {
        let employee_code: String = row.get(0);
        let full_name: String = row.get(1);
        let email: String = row.get(2);
        let base_str = format_cents_csv(row.get(3));
        let commission_str = format_cents_csv(row.get(4));
        let bonus_str = format_cents_csv(row.get(5));
        let deduction_str = format_cents_csv(row.get(6));
        let net_str = format_cents_csv(row.get(7));
        let metrics: Option<Value> = row.get(8);

        let worked_days = payroll_metric(metrics.as_ref(), "workedDays");
        let standard_workdays = payroll_metric(metrics.as_ref(), "standardWorkdays");
        let monthly_base = payroll_metric(metrics.as_ref(), "monthlyBaseSalary");
        let tax_amount = payroll_metric(metrics.as_ref(), "taxAmount");
        let insurance_amount = payroll_metric(metrics.as_ref(), "insuranceAmount");
        let other_deduction = payroll_metric(metrics.as_ref(), "otherDeductionAmount");

        let line = [
            payroll_run_id.as_str(),
            run_status.as_str(),
            clinic_name.as_str(),
            period_start.as_str(),
            period_end.as_str(),
            employee_code.as_str(),
            full_name.as_str(),
            email.as_str(),
            base_str.as_str(),
            commission_str.as_str(),
            bonus_str.as_str(),
            deduction_str.as_str(),
            net_str.as_str(),
            worked_days.as_str(),
            standard_workdays.as_str(),
            monthly_base.as_str(),
            tax_amount.as_str(),
            insurance_amount.as_str(),
            other_deduction.as_str(),
        ]
        .into_iter()
        .map(csv_cell)
        .collect::<Vec<_>>()
        .join(",");
        csv_lines.push(line);
    }

    let body = format!("\u{FEFF}{}", csv_lines.join("\r\n"));
    let safe_id = sanitize_filename_segment(&payroll_run_id);
    let disposition = format!("attachment; filename=\"codexmed-payroll-{safe_id}.csv\"");
    let disposition_header = HeaderValue::from_str(&disposition)
        .map_err(|err| ApiError::from_internal("payroll_csv_disposition", err))?;

    Ok((
        [
            (
                CONTENT_TYPE,
                HeaderValue::from_static("text/csv; charset=utf-8"),
            ),
            (CONTENT_DISPOSITION, disposition_header),
            (CACHE_CONTROL, HeaderValue::from_static("no-store")),
            (X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
        ],
        body,
    )
        .into_response())
}

pub async fn export_payroll_policy_csv(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Response, ApiError> {
    auth.require_view(ViewKey::Staff)?;

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let db = state.pool.get().await?;

    let policy_rows = db
        .query(
            r#"SELECT
                pp."scopeKey",
                c."name",
                pp."name",
                pp."includeBaseSalary",
                pp."standardWorkdays",
                round(pp."taxPercent" * 100)::bigint,
                round(pp."insurancePercent" * 100)::bigint,
                round(pp."otherDeductionAmount" * 100)::bigint,
                pp."roleOverrides",
                pp."staffOverrides",
                pp."active"
               FROM "PayrollPolicy" pp
               LEFT JOIN "Clinic" c ON c."id" = pp."clinicId"
               WHERE pp."organizationId" = $1
                 AND (pp."scopeKey" = 'all' OR pp."clinicId" = ANY($2))
               ORDER BY pp."clinicId" ASC, pp."updatedAt" DESC"#,
            &[org_id, clinic_ids],
        )
        .await?;

    let mut csv_lines: Vec<String> = Vec::with_capacity(policy_rows.len() + 1);
    csv_lines.push(
        [
            "scope_key",
            "clinic_name",
            "policy_name",
            "include_base_salary",
            "standard_workdays",
            "tax_percent",
            "insurance_percent",
            "other_deduction_vnd",
            "role_overrides_json",
            "staff_overrides_json",
            "active",
        ]
        .into_iter()
        .map(csv_cell)
        .collect::<Vec<_>>()
        .join(","),
    );

    for row in policy_rows {
        let scope_key: String = row.get(0);
        let clinic_name = row
            .get::<_, Option<String>>(1)
            .unwrap_or_else(|| "All clinics".to_owned());
        let policy_name: String = row.get(2);
        let include_base: bool = row.get(3);
        let standard_workdays: i32 = row.get(4);
        let tax_str = format_cents_csv(row.get(5));
        let insurance_str = format_cents_csv(row.get(6));
        let other_deduction_str = format_cents_csv(row.get(7));
        let role_overrides: Option<Value> = row.get(8);
        let staff_overrides: Option<Value> = row.get(9);
        let active: bool = row.get(10);

        let workdays_str = standard_workdays.to_string();
        let role_json = role_overrides
            .as_ref()
            .and_then(|v| serde_json::to_string(v).ok())
            .unwrap_or_default();
        let staff_json = staff_overrides
            .as_ref()
            .and_then(|v| serde_json::to_string(v).ok())
            .unwrap_or_default();

        let line = [
            scope_key.as_str(),
            clinic_name.as_str(),
            policy_name.as_str(),
            if include_base { "true" } else { "false" },
            workdays_str.as_str(),
            tax_str.as_str(),
            insurance_str.as_str(),
            other_deduction_str.as_str(),
            role_json.as_str(),
            staff_json.as_str(),
            if active { "true" } else { "false" },
        ]
        .into_iter()
        .map(csv_cell)
        .collect::<Vec<_>>()
        .join(",");
        csv_lines.push(line);
    }

    let body = format!("\u{FEFF}{}", csv_lines.join("\r\n"));

    Ok((
        [
            (
                CONTENT_TYPE,
                HeaderValue::from_static("text/csv; charset=utf-8"),
            ),
            (
                CONTENT_DISPOSITION,
                HeaderValue::from_static("attachment; filename=\"codexmed-payroll-policies.csv\""),
            ),
            (CACHE_CONTROL, HeaderValue::from_static("no-store")),
            (X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
        ],
        body,
    )
        .into_response())
}

// ============================================================================
// Accounting Aggregation & Helpers
// ============================================================================

fn build_accounting_summary(
    period_month: &str,
    entries: &[AccountingEntrySummary],
) -> (AccountingSummary, i64) {
    let collections_cents = sum_by_category_cents(entries, "COLLECTIONS");
    let manual_income_cents: i64 = entries
        .iter()
        .filter(|e| e.kind == "INCOME" && e.category_code != "COLLECTIONS")
        .map(|e| e.amount_cents)
        .sum();
    let total_income_cents: i64 = entries
        .iter()
        .filter(|e| e.kind == "INCOME")
        .map(|e| e.amount_cents)
        .sum();
    let total_expenses_cents: i64 = entries
        .iter()
        .filter(|e| e.kind == "EXPENSE")
        .map(|e| e.amount_cents)
        .sum();
    let operating_profit_cents = total_income_cents.saturating_sub(total_expenses_cents);

    let lab_and_supplies_cents = sum_by_category_cents(entries, "LAB")
        .saturating_add(sum_by_category_cents(entries, "SUPPLIES"));

    let summary = AccountingSummary {
        period_month: period_month.to_owned(),
        collections: cents_to_f64(collections_cents),
        manual_income: cents_to_f64(manual_income_cents),
        total_income: cents_to_f64(total_income_cents),
        total_expenses: cents_to_f64(total_expenses_cents),
        operating_profit: cents_to_f64(operating_profit_cents),
        profit_percent: percent_of_cents(operating_profit_cents, collections_cents),
        expense_percent: percent_of_cents(total_expenses_cents, collections_cents),
        clinical_payroll_percent: percent_of_cents(
            sum_by_category_cents(entries, "CLINICAL_PAYROLL"),
            collections_cents,
        ),
        ops_payroll_percent: percent_of_cents(
            sum_by_category_cents(entries, "OPS_PAYROLL"),
            collections_cents,
        ),
        marketing_percent: percent_of_cents(
            sum_by_category_cents(entries, "MARKETING"),
            collections_cents,
        ),
        lab_and_supplies_percent: percent_of_cents(lab_and_supplies_cents, collections_cents),
    };

    (summary, collections_cents)
}

fn build_pnl_lines(
    entries: &[AccountingEntrySummary],
    categories: &[AccountingCategorySummary],
    budget_targets: &[AccountingBudgetTargetSummary],
    collections_cents: i64,
) -> Vec<AccountingPnLLine> {
    let target_by_cat: HashMap<&str, &AccountingBudgetTargetSummary> = budget_targets
        .iter()
        .map(|t| (t.category_id.as_str(), t))
        .collect();

    let mut amount_by_cat: HashMap<&str, i64> = HashMap::new();
    for entry in entries {
        let total = amount_by_cat.entry(entry.category_id.as_str()).or_insert(0);
        *total = total.saturating_add(entry.amount_cents);
    }

    categories
        .iter()
        .filter_map(|cat| {
            let amount_cents = amount_by_cat.get(cat.id.as_str()).copied().unwrap_or(0);
            if amount_cents <= 0 && cat.kind != "EXPENSE" {
                return None;
            }
            let override_target = target_by_cat.get(cat.id.as_str()).copied();
            let target_percent =
                override_target.map_or(cat.target_percent, |t| Some(t.target_percent));
            let warning_percent = override_target
                .and_then(|t| t.warning_percent)
                .or(cat.warning_percent);
            let pct = percent_of_cents(amount_cents, collections_cents);

            let status = if cat.kind != "EXPENSE" {
                "INFO"
            } else if let Some(warn) = warning_percent.filter(|w| *w > 0.0) {
                if pct > warn {
                    "OVER"
                } else if let Some(target) = target_percent.filter(|t| *t > 0.0)
                    && pct > target
                {
                    "WATCH"
                } else {
                    "OK"
                }
            } else {
                "INFO"
            };

            Some(AccountingPnLLine {
                category_id: cat.id.clone(),
                category_code: cat.code.clone(),
                category_name: cat.name.clone(),
                kind: cat.kind,
                amount: cents_to_f64(amount_cents),
                percent_of_collections: pct,
                target_percent,
                warning_percent,
                status,
            })
        })
        .collect()
}

fn sum_by_category_cents(entries: &[AccountingEntrySummary], category_code: &str) -> i64 {
    entries
        .iter()
        .filter(|e| e.category_code == category_code)
        .map(|e| e.amount_cents)
        .sum()
}

fn percent_of_cents(amount_cents: i64, collections_cents: i64) -> f64 {
    if collections_cents <= 0 {
        return 0.0;
    }
    ((amount_cents as f64 / collections_cents as f64) * 1000.0).round() / 10.0
}

fn normalize_accounting_kind(kind: &str) -> &'static str {
    match kind {
        "INCOME" => "INCOME",
        "TRANSFER" => "TRANSFER",
        _ => "EXPENSE",
    }
}

fn parse_accounting_kind(raw: &str) -> ApiResult<&'static str> {
    match raw.trim().to_ascii_uppercase().as_str() {
        "INCOME" => Ok("INCOME"),
        "EXPENSE" => Ok("EXPENSE"),
        "TRANSFER" => Ok("TRANSFER"),
        _ => Err(ApiError::BadRequest("Invalid accounting kind.")),
    }
}

pub fn normalize_accounting_period_month(raw: Option<&str>, now: OffsetDateTime) -> String {
    if let Some(candidate) = raw.map(str::trim)
        && is_valid_period_month(candidate)
    {
        return candidate.to_owned();
    }
    let date_str = format_vietnam_date_iso(now);
    date_str[..7].to_owned()
}

pub fn is_valid_period_month(value: &str) -> bool {
    if value.len() != 7 || !value.is_ascii() {
        return false;
    }
    let bytes = value.as_bytes();
    if bytes[4] != b'-' {
        return false;
    }
    let Ok(year) = value[..4].parse::<i32>() else {
        return false;
    };
    let Ok(month) = value[5..].parse::<u8>() else {
        return false;
    };
    (2020..=2100).contains(&year) && (1..=12).contains(&month)
}

pub fn month_bounds_utc(period_month: &str) -> ApiResult<(OffsetDateTime, OffsetDateTime)> {
    if !is_valid_period_month(period_month) {
        return Err(ApiError::BadRequest("Invalid period month."));
    }
    let year: i32 = period_month[..4]
        .parse()
        .map_err(|_| ApiError::BadRequest("Invalid period year."))?;
    let month_num: u8 = period_month[5..]
        .parse()
        .map_err(|_| ApiError::BadRequest("Invalid period month."))?;
    let month =
        Month::try_from(month_num).map_err(|_| ApiError::BadRequest("Invalid period month."))?;
    let start_date = Date::from_calendar_date(year, month, 1)
        .map_err(|_| ApiError::BadRequest("Invalid period month."))?;
    let (next_year, next_month_num) = if month_num == 12 {
        (year + 1, 1)
    } else {
        (year, month_num + 1)
    };
    let next_month = Month::try_from(next_month_num)
        .map_err(|_| ApiError::BadRequest("Invalid period month."))?;
    let end_date = Date::from_calendar_date(next_year, next_month, 1)
        .map_err(|_| ApiError::BadRequest("Invalid period month."))?;

    let vn = offset!(+7);
    let start = start_date
        .with_time(time!(00:00:00))
        .assume_offset(vn)
        .to_offset(UtcOffset::UTC);
    let end = end_date
        .with_time(time!(00:00:00))
        .assume_offset(vn)
        .to_offset(UtcOffset::UTC);
    Ok((start, end))
}

fn parse_vietnam_date_midnight(raw: &str) -> ApiResult<OffsetDateTime> {
    let trimmed = raw.trim();
    let parts: Vec<&str> = trimmed.split('-').collect();
    if parts.len() != 3 || parts[0].len() != 4 || parts[1].len() != 2 || parts[2].len() != 2 {
        return Err(ApiError::BadRequest(
            "Occurred date must be in YYYY-MM-DD format.",
        ));
    }
    let year: i32 = parts[0]
        .parse()
        .map_err(|_| ApiError::BadRequest("Invalid occurred date."))?;
    let month_num: u8 = parts[1]
        .parse()
        .map_err(|_| ApiError::BadRequest("Invalid occurred date."))?;
    let day: u8 = parts[2]
        .parse()
        .map_err(|_| ApiError::BadRequest("Invalid occurred date."))?;
    let month =
        Month::try_from(month_num).map_err(|_| ApiError::BadRequest("Invalid occurred date."))?;
    let date = Date::from_calendar_date(year, month, day)
        .map_err(|_| ApiError::BadRequest("Invalid occurred date."))?;
    Ok(date
        .with_time(time!(00:00:00))
        .assume_offset(offset!(+7))
        .to_offset(UtcOffset::UTC))
}

fn vietnam_start_of_today(now: OffsetDateTime) -> OffsetDateTime {
    let local = now.to_offset(offset!(+7));
    local
        .date()
        .with_time(time!(00:00:00))
        .assume_offset(offset!(+7))
        .to_offset(UtcOffset::UTC)
}

fn parse_money_cents(input: &NumericInput) -> ApiResult<i64> {
    match input {
        NumericInput::Int(val) => {
            if *val < 0 {
                return Err(ApiError::BadRequest("Amount must not be negative."));
            }
            let cents = val
                .checked_mul(100)
                .ok_or(ApiError::BadRequest("Amount is out of range."))?;
            if cents > MAX_MONEY_CENTS {
                return Err(ApiError::BadRequest("Amount exceeds maximum limit."));
            }
            Ok(cents)
        }
        NumericInput::Float(val) => {
            if !val.is_finite() || *val < 0.0 {
                return Err(ApiError::BadRequest("Amount is invalid."));
            }
            let scaled = val * 100.0;
            let rounded = scaled.round();
            if (scaled - rounded).abs() > 1e-4 {
                return Err(ApiError::BadRequest(
                    "Amount must have at most two decimal places.",
                ));
            }
            if rounded > MAX_MONEY_CENTS as f64 {
                return Err(ApiError::BadRequest("Amount exceeds maximum limit."));
            }
            Ok(rounded as i64)
        }
        NumericInput::Text(raw) => {
            let trimmed = raw.trim();
            let compact: String = trimmed
                .chars()
                .filter(|ch| !ch.is_whitespace())
                .collect::<String>()
                .to_lowercase();
            let stripped = compact
                .strip_suffix("vnd")
                .or_else(|| compact.strip_suffix('₫'))
                .or_else(|| compact.strip_suffix('đ'))
                .unwrap_or(&compact);
            if stripped.is_empty() || stripped.starts_with('-') {
                return Err(ApiError::BadRequest("Amount is invalid."));
            }
            if let Some(cents) = parse_decimal_cents(stripped)
                && cents <= MAX_MONEY_CENTS
            {
                return Ok(cents);
            }
            let no_seps = stripped.replace(['.', ','], "");
            let whole: i64 = no_seps
                .parse()
                .map_err(|_| ApiError::BadRequest("Amount is invalid."))?;
            let cents = whole
                .checked_mul(100)
                .ok_or(ApiError::BadRequest("Amount is out of range."))?;
            if cents > MAX_MONEY_CENTS {
                return Err(ApiError::BadRequest("Amount exceeds maximum limit."));
            }
            Ok(cents)
        }
    }
}

fn parse_percent_bp(input: &NumericInput) -> ApiResult<i64> {
    let val: f64 = match input {
        NumericInput::Int(v) => *v as f64,
        NumericInput::Float(v) => *v,
        NumericInput::Text(s) => s
            .trim()
            .replace(',', ".")
            .parse::<f64>()
            .map_err(|_| ApiError::BadRequest("Percent value is invalid."))?,
    };
    if !val.is_finite() || !(0.0..=100.0).contains(&val) {
        return Err(ApiError::BadRequest("Percent must be between 0 and 100."));
    }
    Ok((val * 100.0).round() as i64)
}

fn parse_optional_percent_bp(input: &NumericInput) -> ApiResult<Option<i64>> {
    if let NumericInput::Text(ref s) = *input
        && s.trim().is_empty()
    {
        return Ok(None);
    }
    parse_percent_bp(input).map(Some)
}

fn parse_decimal_cents(text: &str) -> Option<i64> {
    let (whole_str, frac_str) = match text.split_once('.') {
        Some((w, f)) => (w, f),
        None => (text, ""),
    };
    if whole_str.is_empty()
        || !whole_str.bytes().all(|b| b.is_ascii_digit())
        || !frac_str.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    if frac_str.len() > 2 {
        return None;
    }
    let whole: i128 = whole_str.parse().ok()?;
    let frac_bytes = frac_str.as_bytes();
    let d1 = i128::from(frac_bytes.first().map_or(0, |b| b - b'0'));
    let d2 = i128::from(frac_bytes.get(1).map_or(0, |b| b - b'0'));
    let total = whole.checked_mul(100)?.checked_add(d1 * 10 + d2)?;
    i64::try_from(total).ok()
}

fn payroll_metric(metrics: Option<&Value>, key: &str) -> String {
    let Some(obj) = metrics.and_then(Value::as_object) else {
        return String::new();
    };
    match obj.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

pub fn csv_cell(value: &str) -> String {
    let needs_formula_guard = value.starts_with(['=', '+', '-', '@', '\t', '\r', '\n'])
        || value.trim_start().starts_with(['=', '+', '-', '@']);
    let safe_text = if needs_formula_guard {
        format!("'{value}")
    } else {
        value.to_owned()
    };

    if safe_text.contains([',', '"', '\r', '\n']) {
        format!("\"{}\"", safe_text.replace('"', "\"\""))
    } else {
        safe_text
    }
}

fn format_cents_csv(cents: i64) -> String {
    let negative = cents < 0;
    let abs = cents.unsigned_abs();
    let whole = abs / 100;
    let frac = abs % 100;
    let sign = if negative { "-" } else { "" };
    if frac == 0 {
        format!("{sign}{whole}")
    } else if frac.is_multiple_of(10) {
        format!("{sign}{whole}.{}", frac / 10)
    } else {
        format!("{sign}{whole}.{frac:02}")
    }
}

fn sanitize_filename_segment(value: &str) -> String {
    value
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_'))
        .collect()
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

fn normalize_optional(
    raw: Option<&str>,
    max_chars: usize,
    too_long_msg: &'static str,
) -> ApiResult<Option<String>> {
    let Some(value) = raw else {
        return Ok(None);
    };
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > max_chars {
        return Err(ApiError::BadRequest(too_long_msg));
    }
    Ok(Some(trimmed.to_owned()))
}

fn cents_to_f64(cents: i64) -> f64 {
    cents as f64 / 100.0
}

fn database_actor_id(user_id: &str) -> Option<&str> {
    if user_id.starts_with("demo-") {
        None
    } else {
        Some(user_id)
    }
}

fn format_vietnam_date_iso(dt: OffsetDateTime) -> String {
    let local = dt.to_offset(offset!(+7));
    format!(
        "{:04}-{:02}-{:02}",
        local.year(),
        u8::from(local.month()),
        local.day()
    )
}

fn format_en_gb_vietnam_datetime(dt: OffsetDateTime) -> String {
    let local = dt.to_offset(offset!(+7));
    let month_abbr = match local.month() {
        Month::January => "Jan",
        Month::February => "Feb",
        Month::March => "Mar",
        Month::April => "Apr",
        Month::May => "May",
        Month::June => "Jun",
        Month::July => "Jul",
        Month::August => "Aug",
        Month::September => "Sept",
        Month::October => "Oct",
        Month::November => "Nov",
        Month::December => "Dec",
    };
    format!(
        "{} {} {:04}, {:02}:{:02}",
        local.day(),
        month_abbr,
        local.year(),
        local.hour(),
        local.minute()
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
    use time::macros::datetime;

    #[test]
    fn period_month_parsing_and_vietnam_month_bounds() {
        let now = datetime!(2026-06-15 10:00:00 UTC);
        assert_eq!(
            normalize_accounting_period_month(Some("2026-03"), now),
            "2026-03"
        );
        assert_eq!(
            normalize_accounting_period_month(Some("2026-13"), now),
            "2026-06"
        );
        assert_eq!(
            normalize_accounting_period_month(Some("1999-01"), now),
            "2026-06"
        );
        assert_eq!(normalize_accounting_period_month(None, now), "2026-06");

        let (start, end) = month_bounds_utc("2026-12").unwrap();
        assert_eq!(start, datetime!(2026-11-30 17:00:00 UTC));
        assert_eq!(end, datetime!(2026-12-31 17:00:00 UTC));
    }

    #[test]
    fn accounting_summary_and_pnl_status_thresholds() {
        let categories = vec![
            AccountingCategorySummary {
                id: "c_col".to_owned(),
                code: "COLLECTIONS".to_owned(),
                name: "Collections".to_owned(),
                name_en: None,
                kind: "INCOME",
                target_percent: None,
                warning_percent: None,
                sort_order: 10,
                active: true,
            },
            AccountingCategorySummary {
                id: "c_mkt".to_owned(),
                code: "MARKETING".to_owned(),
                name: "Marketing".to_owned(),
                name_en: None,
                kind: "EXPENSE",
                target_percent: Some(6.0),
                warning_percent: Some(10.0),
                sort_order: 310,
                active: true,
            },
            AccountingCategorySummary {
                id: "c_fac".to_owned(),
                code: "FACILITY".to_owned(),
                name: "Facility".to_owned(),
                name_en: None,
                kind: "EXPENSE",
                target_percent: Some(9.0),
                warning_percent: Some(13.0),
                sort_order: 410,
                active: true,
            },
        ];

        let entries = vec![
            AccountingEntrySummary {
                id: "e1".to_owned(),
                clinic_id: Some("cl1".to_owned()),
                clinic_name: Some("Clinic 1".to_owned()),
                category_id: "c_col".to_owned(),
                category_code: "COLLECTIONS".to_owned(),
                category_name: "Collections".to_owned(),
                kind: "INCOME",
                amount: 100_000_000.0,
                occurred_at: "2026-03-10".to_owned(),
                occurred_at_iso: "2026-03-10T00:00:00.000Z".to_owned(),
                vendor: None,
                description: "Receipts".to_owned(),
                payment_method: Some("cash".to_owned()),
                reference: None,
                attachment_file_name: None,
                attachment_mime_type: None,
                attachment_size_bytes: None,
                attachment_url: None,
                attachment_thumbnail_url: None,
                source_type: "billing_receipt".to_owned(),
                source_id: None,
                locked: true,
                amount_cents: 10_000_000_000,
                occurred_at_ts: 1,
            },
            AccountingEntrySummary {
                id: "e2".to_owned(),
                clinic_id: Some("cl1".to_owned()),
                clinic_name: Some("Clinic 1".to_owned()),
                category_id: "c_mkt".to_owned(),
                category_code: "MARKETING".to_owned(),
                category_name: "Marketing".to_owned(),
                kind: "EXPENSE",
                amount: 12_000_000.0,
                occurred_at: "2026-03-11".to_owned(),
                occurred_at_iso: "2026-03-11T00:00:00.000Z".to_owned(),
                vendor: None,
                description: "Ads".to_owned(),
                payment_method: None,
                reference: None,
                attachment_file_name: None,
                attachment_mime_type: None,
                attachment_size_bytes: None,
                attachment_url: None,
                attachment_thumbnail_url: None,
                source_type: "manual".to_owned(),
                source_id: None,
                locked: false,
                amount_cents: 1_200_000_000,
                occurred_at_ts: 2,
            },
            AccountingEntrySummary {
                id: "e3".to_owned(),
                clinic_id: Some("cl1".to_owned()),
                clinic_name: Some("Clinic 1".to_owned()),
                category_id: "c_fac".to_owned(),
                category_code: "FACILITY".to_owned(),
                category_name: "Facility".to_owned(),
                kind: "EXPENSE",
                amount: 10_000_000.0,
                occurred_at: "2026-03-12".to_owned(),
                occurred_at_iso: "2026-03-12T00:00:00.000Z".to_owned(),
                vendor: None,
                description: "Rent".to_owned(),
                payment_method: None,
                reference: None,
                attachment_file_name: None,
                attachment_mime_type: None,
                attachment_size_bytes: None,
                attachment_url: None,
                attachment_thumbnail_url: None,
                source_type: "manual".to_owned(),
                source_id: None,
                locked: false,
                amount_cents: 1_000_000_000,
                occurred_at_ts: 3,
            },
        ];

        let (summary, collections_cents) = build_accounting_summary("2026-03", &entries);
        assert_eq!(collections_cents, 10_000_000_000);
        assert_eq!(summary.total_expenses, 22_000_000.0);
        assert_eq!(summary.operating_profit, 78_000_000.0);
        assert_eq!(summary.profit_percent, 78.0);
        assert_eq!(summary.marketing_percent, 12.0);

        let pnl = build_pnl_lines(&entries, &categories, &[], collections_cents);
        assert_eq!(pnl.len(), 3);
        assert_eq!(pnl[0].status, "INFO");
        assert_eq!(pnl[1].status, "OVER");
        assert_eq!(pnl[2].status, "WATCH");
    }

    #[test]
    fn payroll_csv_sanitizes_formula_injection_and_serializes_camel_case() {
        assert_eq!(
            csv_cell("=HYPERLINK(\"http://evil\")"),
            "\"'=HYPERLINK(\"\"http://evil\"\")\""
        );
        assert_eq!(csv_cell("+84901234567"), "'+84901234567");
        assert_eq!(csv_cell("@admin"), "'@admin");
        assert_eq!(csv_cell("NV000001"), "NV000001");

        let ws = StaffPayrollWorkspace {
            source: "database",
            can_mutate: false,
            can_manage_all_clinics: false,
            message: None,
            staff: Vec::new(),
            accruals: Vec::new(),
            payroll_runs: Vec::new(),
            payroll_policies: Vec::new(),
            shifts: Vec::new(),
            attendance_logs: Vec::new(),
            leave_requests: Vec::new(),
        };
        let value = serde_json::to_value(&ws).unwrap();
        assert!(value.get("payrollRuns").is_some());
        assert!(value.get("payrollPolicies").is_some());
        assert!(value.get("attendanceLogs").is_some());
        assert!(value.get("leaveRequests").is_some());
    }
}
