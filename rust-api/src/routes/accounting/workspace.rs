use super::entries::MUTABLE_ACCOUNTING_ROLES;
use super::periods::{month_bounds_utc, normalize_accounting_period_month};
use crate::AppState;
use crate::dates::{iso_utc, vietnam_date_key, vietnam_datetime_english};
use crate::db::to_utc_primitive;
use crate::error::{ApiError, ApiResult};
use crate::money::cents_to_f64;
use crate::permissions::{ViewKey, has_any_role};
use crate::routes::billing::due::CASH_REFUNDS;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::{Query, State};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use time::{Duration, OffsetDateTime, PrimitiveDateTime};

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountingQuery {
    pub period_month: Option<String>,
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
    pub amount_cents: i64,
    #[serde(skip_serializing)]
    pub occurred_at_ts: i128,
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
    let scope = Scope {
        db: &db,
        org_id,
        clinic_ids,
        period_month: &period_month,
        start_prim,
        end_prim,
    };
    let categories = load_categories(&scope).await?;

    let category_by_code: CategoryByCode<'_> = categories
        .iter()
        .map(|c| {
            (
                c.code.as_str(),
                (c.id.as_str(), c.code.as_str(), c.name.as_str()),
            )
        })
        .collect();
    let mut all_entries = load_manual_entries(&scope).await?;
    all_entries.extend(receipt_income(&scope, &category_by_code).await?);
    all_entries.extend(payroll_expenses(&scope, &category_by_code).await?);
    all_entries.extend(purchase_expenses(&scope, &category_by_code).await?);

    all_entries.sort_by_key(|left| std::cmp::Reverse(left.occurred_at_ts));
    let budget_targets = load_budget_targets(&scope).await?;
    let clinics_count = count_clinics(&scope).await?;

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
        generated_at: vietnam_datetime_english(now),
        period_month,
        categories,
        entries: all_entries,
        budget_targets,
        pnl_lines,
        summary,
    }))
}

/// Category id, code and name, by code.
type CategoryByCode<'a> = HashMap<&'a str, (&'a str, &'a str, &'a str)>;

/// Whose books, and for which month.
struct Scope<'a> {
    db: &'a deadpool_postgres::Client,
    org_id: &'a String,
    clinic_ids: &'a Vec<String>,
    period_month: &'a String,
    start_prim: PrimitiveDateTime,
    end_prim: PrimitiveDateTime,
}

async fn load_categories(scope: &Scope<'_>) -> ApiResult<Vec<AccountingCategorySummary>> {
    let Scope { db, org_id, .. } = *scope;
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

    Ok(category_rows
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
        .collect())
}

/// Every entry of the month: the totals are added up from these rows, so none may be left out.
async fn load_manual_entries(scope: &Scope<'_>) -> ApiResult<Vec<AccountingEntrySummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        start_prim,
        end_prim,
        ..
    } = *scope;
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
                 AND e."voidedAt" IS NULL
                 AND e."occurredAt" >= $2
                 AND e."occurredAt" < $3
                 AND (e."clinicId" IS NULL OR e."clinicId" = ANY($4))
               ORDER BY e."occurredAt" DESC"#,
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
            occurred_at: vietnam_date_key(occurred_at),
            occurred_at_iso: iso_utc(occurred_at),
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

    Ok(all_entries)
}

/// Money received, as income of the month.
async fn receipt_income(
    scope: &Scope<'_>,
    category_by_code: &CategoryByCode<'_>,
) -> ApiResult<Vec<AccountingEntrySummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        start_prim,
        end_prim,
        ..
    } = *scope;
    let mut all_entries = Vec::new();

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
                   ORDER BY r."receivedAt" DESC"#,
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
                occurred_at: vietnam_date_key(received_at),
                occurred_at_iso: iso_utc(received_at),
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

        // A refund is income taken back, on the day it was paid out.
        let last_moment = end_prim.saturating_sub(Duration::milliseconds(1));
        let refund_rows = db
            .query(
                &format!(
                    r#"SELECT refund.*, p."fullName", c."name"
                       FROM ({CASH_REFUNDS}) refund
                       JOIN "Patient" p ON p."id" = refund."patientId"
                       JOIN "Clinic" c ON c."id" = refund."clinicId""#
                ),
                &[org_id, clinic_ids, &start_prim, &last_moment],
            )
            .await?;
        for row in refund_rows {
            let payment_id: String = row.get(6);
            let invoice_no: String = row.get(4);
            let patient_name: String = row.get(7);
            let amount_cents = -(row.get::<_, f64>(1) * 100.0).round() as i64;
            let paid_at = row.get::<_, PrimitiveDateTime>(2).assume_utc();
            all_entries.push(AccountingEntrySummary {
                id: format!("refund-{payment_id}"),
                clinic_id: Some(row.get(0)),
                clinic_name: Some(row.get(8)),
                category_id: cat_id.to_owned(),
                category_code: cat_code.to_owned(),
                category_name: cat_name.to_owned(),
                kind: "INCOME",
                amount: cents_to_f64(amount_cents),
                occurred_at: vietnam_date_key(paid_at),
                occurred_at_iso: iso_utc(paid_at),
                vendor: None,
                description: format!("Hoàn tiền {invoice_no} - {patient_name}"),
                payment_method: Some(row.get(5)),
                reference: Some(invoice_no),
                attachment_file_name: None,
                attachment_mime_type: None,
                attachment_size_bytes: None,
                attachment_url: None,
                attachment_thumbnail_url: None,
                source_type: "billing_refund".to_owned(),
                source_id: Some(payment_id),
                locked: true,
                amount_cents,
                occurred_at_ts: paid_at.unix_timestamp_nanos(),
            });
        }
    }
    Ok(all_entries)
}

/// Payroll of the month, as expenses.
async fn payroll_expenses(
    scope: &Scope<'_>,
    category_by_code: &CategoryByCode<'_>,
) -> ApiResult<Vec<AccountingEntrySummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        start_prim,
        end_prim,
        ..
    } = *scope;
    let mut all_entries = Vec::new();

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
                occurred_at: vietnam_date_key(occurred_at),
                occurred_at_iso: iso_utc(occurred_at),
                vendor: None,
                description: format!(
                    "Payroll {} - {}",
                    vietnam_date_key(period_start),
                    vietnam_date_key(period_end)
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
    Ok(all_entries)
}

/// Stock bought in the month, as expenses.
async fn purchase_expenses(
    scope: &Scope<'_>,
    category_by_code: &CategoryByCode<'_>,
) -> ApiResult<Vec<AccountingEntrySummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        start_prim,
        end_prim,
        ..
    } = *scope;
    let mut all_entries = Vec::new();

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
                occurred_at: vietnam_date_key(occurred_at),
                occurred_at_iso: iso_utc(occurred_at),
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
    Ok(all_entries)
}

async fn load_budget_targets(scope: &Scope<'_>) -> ApiResult<Vec<AccountingBudgetTargetSummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        period_month,
        ..
    } = *scope;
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

    Ok(budget_rows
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
        .collect())
}

async fn count_clinics(scope: &Scope<'_>) -> ApiResult<i64> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        ..
    } = *scope;
    Ok(if clinic_ids.is_empty() {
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
    })
}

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
            if amount_cents == 0 && cat.kind != "EXPENSE" {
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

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
}
