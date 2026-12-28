use crate::AppState;
use crate::dates::{iso_utc, vietnam_date_key};
use crate::error::{ApiError, ApiResult};
use crate::input::non_empty;
use crate::labels::invoice_status_label;
use crate::money::cents_to_f64;
use crate::permissions::{AppRole, ViewKey, has_any_role};
use crate::routes::billing::due::load_service_refunds;
use crate::session::{AuthContext, unix_millis};
use axum::Json;
use axum::extract::{Query, State};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use time::{OffsetDateTime, PrimitiveDateTime};

const MUTABLE_BILLING_ROLES: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::FrontDesk,
    AppRole::Billing,
];

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BillingQuery {
    pub patient_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BillingPatientOption {
    pub id: String,
    pub patient_code: Option<String>,
    pub name: String,
    pub clinic_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BillingInvoiceSummary {
    pub id: String,
    pub patient: String,
    pub patient_id: String,
    pub clinic_id: String,
    pub amount: f64,
    pub paid_amount: f64,
    pub status: &'static str,
    pub due: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service_code: Option<String>,
    pub issued_at_ms: i64,
    pub refund_request_key: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BillingTreatmentServiceSummary {
    pub id: String,
    pub patient_id: String,
    pub patient_name: String,
    pub clinic_id: String,
    pub service_code: String,
    pub catalog_code: String,
    pub service_name: String,
    pub target_summary: Option<String>,
    pub teeth: Vec<String>,
    pub status: String,
    pub final_price: f64,
    pub current_progress_percent: f64,
    pub collected_amount: f64,
    pub credit_allocated_amount: f64,
    /// Given back; the treatment is owed for again by this much.
    pub refunded_amount: f64,
    pub invoiced_amount: f64,
    pub invoice_nos: Vec<String>,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BillingReceiptSummary {
    pub id: String,
    pub receipt_no: String,
    pub patient_id: String,
    pub patient_name: String,
    pub clinic_id: String,
    pub amount: f64,
    pub allocated_amount: f64,
    pub unallocated_amount: f64,
    pub method: String,
    pub reference: Option<String>,
    pub received_at: String,
    pub received_at_iso: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BillingCreditBalanceSummary {
    pub patient_id: String,
    pub clinic_id: String,
    pub amount: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BillingStatementLineSummary {
    pub id: String,
    pub patient_id: String,
    pub patient_name: String,
    pub clinic_id: String,
    pub date: String,
    pub occurred_at_iso: String,
    pub kind: &'static str,
    pub description: String,
    pub debit: f64,
    pub credit: f64,
    pub balance_after: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BillingPaymentPlanReminderSummary {
    pub id: String,
    pub patient_id: Option<String>,
    pub patient_name: Option<String>,
    pub clinic_id: Option<String>,
    pub recipient: String,
    pub subject: Option<String>,
    pub body: String,
    pub scheduled_at: Option<String>,
    pub status: String,
    pub amount: Option<f64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BillingPaymentPlanInstallmentSummary {
    pub id: String,
    pub sequence: i32,
    pub amount: f64,
    pub due_at: String,
    pub status: String,
    pub paid_at: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BillingPaymentPlanSummary {
    pub id: String,
    pub plan_no: String,
    pub patient_id: String,
    pub patient_name: String,
    pub clinic_id: String,
    pub status: String,
    pub total_amount: f64,
    pub note: Option<String>,
    pub created_at: String,
    pub installments: Vec<BillingPaymentPlanInstallmentSummary>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BillingWorkspace {
    pub source: &'static str,
    pub can_mutate: bool,
    pub message: Option<String>,
    pub patients: Vec<BillingPatientOption>,
    pub invoices: Vec<BillingInvoiceSummary>,
    pub treatment_services: Vec<BillingTreatmentServiceSummary>,
    pub receipts: Vec<BillingReceiptSummary>,
    pub credit_balances: Vec<BillingCreditBalanceSummary>,
    pub statement_lines: Vec<BillingStatementLineSummary>,
    pub payment_plan_reminders: Vec<BillingPaymentPlanReminderSummary>,
    pub payment_plans: Vec<BillingPaymentPlanSummary>,
}

struct RawInvoice {
    id: String,
    invoice_no: String,
    patient_id: String,
    patient_name: String,
    clinic_id: String,
    amount_cents: i64,
    paid_amount_cents: i64,
    status: String,
    due_date: OffsetDateTime,
    created_at: OffsetDateTime,
    payment_count: i64,
    service_id: Option<String>,
    service_code: Option<String>,
}

struct RawTreatmentService {
    id: String,
    patient_id: String,
    patient_name: String,
    clinic_id: String,
    service_code: String,
    catalog_code: String,
    service_name: String,
    target_summary: Option<String>,
    teeth: Vec<String>,
    status: String,
    final_price_cents: i64,
    progress_bp: i64,
    created_at: OffsetDateTime,
}

struct RawReceipt {
    id: String,
    receipt_no: String,
    patient_id: String,
    patient_name: String,
    clinic_id: String,
    amount_cents: i64,
    allocated_amount_cents: i64,
    unallocated_amount_cents: i64,
    method: String,
    reference: Option<String>,
    received_at: OffsetDateTime,
}

struct RawPayment {
    id: String,
    amount_cents: i64,
    method: String,
    reference: Option<String>,
    paid_at: OffsetDateTime,
    invoice_no: String,
    patient_id: String,
    clinic_id: String,
    patient_name: String,
}

struct RawStatementLine {
    id: String,
    patient_id: String,
    patient_name: String,
    clinic_id: String,
    occurred_at: OffsetDateTime,
    kind: &'static str,
    description: String,
    debit_cents: i64,
    credit_cents: i64,
}

pub async fn billing_workspace(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<BillingQuery>,
) -> Result<Json<BillingWorkspace>, ApiError> {
    auth.require_view(ViewKey::Billing)?;

    let patient_id = non_empty(query.patient_id.as_deref());
    let workspace = load_billing_workspace(&state, &auth, patient_id).await?;
    Ok(Json(workspace))
}

async fn load_billing_workspace(
    state: &AppState,
    auth: &AuthContext,
    patient_id: Option<&str>,
) -> ApiResult<BillingWorkspace> {
    let clinic_ids = &auth.accessible_clinic_ids;
    let org_id = &auth.session.organization_id;

    if clinic_ids.is_empty() {
        return Ok(BillingWorkspace {
            source: "database",
            can_mutate: false,
            message: Some("Chưa có dữ liệu trong phạm vi hiện tại.".to_owned()),
            patients: Vec::new(),
            invoices: Vec::new(),
            treatment_services: Vec::new(),
            receipts: Vec::new(),
            credit_balances: Vec::new(),
            statement_lines: Vec::new(),
            payment_plan_reminders: Vec::new(),
            payment_plans: Vec::new(),
        });
    }

    let now = OffsetDateTime::now_utc();
    let db = state.pool.get().await?;
    let scope = Scope {
        db: &db,
        org_id,
        clinic_ids,
        patient_id,
    };
    let patients = load_patients(&scope).await?;
    let raw_invoices = load_invoices(&scope).await?;
    let raw_services = load_services(&scope).await?;

    let service_ids: Vec<String> = raw_services.iter().map(|s| s.id.clone()).collect();
    let mut service_money = load_service_money(&scope, &service_ids).await?;
    let refunds = load_service_refunds(&db, &service_ids).await?;
    let raw_receipts = load_receipts(&scope).await?;
    let credit_balances = load_credit_balances(&scope).await?;
    let raw_payments = load_payments(&scope).await?;
    let payment_plan_reminders = load_payment_plan_reminders(&scope).await?;
    let payment_plans = load_payment_plans(&scope).await?;

    let statement_lines = build_statement_lines(
        &raw_invoices,
        &raw_services,
        &raw_receipts,
        &raw_payments,
        &service_money,
    );
    let receipts = list_receipts(&raw_receipts, &raw_payments);

    let invoices: Vec<BillingInvoiceSummary> = raw_invoices
        .into_iter()
        .map(|inv| BillingInvoiceSummary {
            id: inv.invoice_no,
            patient: inv.patient_name,
            patient_id: inv.patient_id,
            clinic_id: inv.clinic_id,
            amount: cents_to_f64(inv.amount_cents),
            paid_amount: cents_to_f64(inv.paid_amount_cents),
            status: invoice_status_label(&inv.status, inv.due_date, now),
            due: vietnam_date_key(inv.due_date),
            service_id: inv.service_id,
            service_code: inv.service_code,
            issued_at_ms: unix_millis(inv.created_at),
            refund_request_key: format!("{}:{}", inv.id, inv.payment_count),
        })
        .collect();

    let treatment_services: Vec<BillingTreatmentServiceSummary> = raw_services
        .into_iter()
        .map(|svc| {
            let collected = service_money.collected.get(&svc.id).copied().unwrap_or(0);
            let credit_alloc = service_money.from_credit.get(&svc.id).copied().unwrap_or(0);
            let invoiced = service_money.invoiced.get(&svc.id).copied().unwrap_or(0);
            let invoice_nos = service_money
                .invoice_nos
                .remove(&svc.id)
                .unwrap_or_default();
            BillingTreatmentServiceSummary {
                id: svc.id.clone(),
                patient_id: svc.patient_id,
                patient_name: svc.patient_name,
                clinic_id: svc.clinic_id,
                service_code: svc.service_code,
                catalog_code: svc.catalog_code,
                service_name: svc.service_name,
                target_summary: svc.target_summary,
                teeth: svc.teeth,
                status: svc.status,
                final_price: cents_to_f64(svc.final_price_cents),
                current_progress_percent: cents_to_f64(svc.progress_bp),
                collected_amount: cents_to_f64(collected),
                credit_allocated_amount: cents_to_f64(credit_alloc),
                refunded_amount: cents_to_f64(refunds.get(&svc.id).copied().unwrap_or(0)),
                invoiced_amount: cents_to_f64(invoiced),
                invoice_nos,
                created_at: vietnam_date_key(svc.created_at),
            }
        })
        .collect();

    let can_mutate =
        has_any_role(auth.session.role_context(), MUTABLE_BILLING_ROLES) && !patients.is_empty();
    let message = if patients.is_empty() {
        Some("Chưa có dữ liệu trong phạm vi hiện tại.".to_owned())
    } else {
        None
    };

    Ok(BillingWorkspace {
        source: "database",
        can_mutate,
        message,
        patients,
        invoices,
        treatment_services,
        receipts,
        credit_balances,
        statement_lines,
        payment_plan_reminders,
        payment_plans,
    })
}

/// Which records the screen shows.
struct Scope<'a> {
    db: &'a deadpool_postgres::Client,
    org_id: &'a String,
    clinic_ids: &'a Vec<String>,
    patient_id: Option<&'a str>,
}

impl Scope<'_> {
    /// One patient's money is read in full; the whole clinic only shows its latest rows.
    fn latest(&self, rows: i64) -> Option<i64> {
        self.patient_id.is_none().then_some(rows)
    }
}

async fn load_patients(scope: &Scope<'_>) -> ApiResult<Vec<BillingPatientOption>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        patient_id,
    } = *scope;
    let patient_rows = db
        .query(
            r#"SELECT "id", "fullName", "clinicId", "patientCode"
               FROM "Patient"
               WHERE "organizationId" = $1
                 AND "clinicId" = ANY($2)
                 AND ($3::text IS NULL OR "id" = $3)
               ORDER BY "fullName" ASC"#,
            &[org_id, clinic_ids, &patient_id],
        )
        .await?;

    Ok(patient_rows
        .into_iter()
        .map(|row| BillingPatientOption {
            id: row.get(0),
            patient_code: row.get(3),
            name: row.get(1),
            clinic_id: row.get(2),
        })
        .collect())
}

async fn load_invoices(scope: &Scope<'_>) -> ApiResult<Vec<RawInvoice>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        patient_id,
    } = *scope;
    let invoice_rows = db
        .query(
            r#"SELECT
                i."id",
                i."invoiceNo",
                i."patientId",
                p."fullName",
                i."clinicId",
                round(i."amount" * 100)::bigint,
                round(i."paidAmount" * 100)::bigint,
                i."status"::text,
                i."dueDate",
                i."createdAt",
                (SELECT COUNT(*) FROM "Payment" pay WHERE pay."invoiceId" = i."id")::bigint,
                svc."id",
                svc."serviceCode"
               FROM "Invoice" i
               JOIN "Patient" p ON p."id" = i."patientId"
               LEFT JOIN LATERAL (
                   SELECT ts."id", ts."serviceCode"
                   FROM "InvoiceItem" ii
                   JOIN "TreatmentService" ts ON ts."id" = ii."treatmentServiceId"
                   WHERE ii."invoiceId" = i."id"
                     AND ii."treatmentServiceId" IS NOT NULL
                   ORDER BY ii."createdAt" ASC, ii."id" ASC
                   LIMIT 1
               ) svc ON true
               WHERE i."clinicId" = ANY($2)
                 AND p."organizationId" = $1
                 AND ($3::text IS NULL OR p."id" = $3)
               ORDER BY i."dueDate" ASC"#,
            &[org_id, clinic_ids, &patient_id],
        )
        .await?;

    Ok(invoice_rows
        .into_iter()
        .map(|row| RawInvoice {
            id: row.get(0),
            invoice_no: row.get(1),
            patient_id: row.get(2),
            patient_name: row.get(3),
            clinic_id: row.get(4),
            amount_cents: row.get(5),
            paid_amount_cents: row.get(6),
            status: row.get(7),
            due_date: row.get::<_, PrimitiveDateTime>(8).assume_utc(),
            created_at: row.get::<_, PrimitiveDateTime>(9).assume_utc(),
            payment_count: row.get(10),
            service_id: row.get(11),
            service_code: row.get(12),
        })
        .collect())
}

async fn load_services(scope: &Scope<'_>) -> ApiResult<Vec<RawTreatmentService>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        patient_id,
    } = *scope;
    let service_rows = db
        .query(
            r#"SELECT
                ts."id",
                ts."patientId",
                p."fullName",
                ts."clinicId",
                ts."serviceCode",
                COALESCE(sci."code", ts."serviceCode"),
                ts."serviceName",
                ts."targetSummary",
                COALESCE(ts."teeth", ARRAY[]::text[]),
                ts."status"::text,
                round(ts."finalPrice" * 100)::bigint,
                round(ts."currentProgressPercent" * 100)::bigint,
                ts."createdAt"
               FROM "TreatmentService" ts
               JOIN "Patient" p ON p."id" = ts."patientId"
               LEFT JOIN "ServiceCatalogItem" sci ON sci."id" = ts."serviceCatalogItemId"
               WHERE ts."organizationId" = $1
                 AND ts."clinicId" = ANY($2)
                 AND ($3::text IS NULL OR ts."patientId" = $3)
               ORDER BY ts."createdAt" ASC, ts."id" ASC"#,
            &[org_id, clinic_ids, &patient_id],
        )
        .await?;

    Ok(service_rows
        .into_iter()
        .map(|row| RawTreatmentService {
            id: row.get(0),
            patient_id: row.get(1),
            patient_name: row.get(2),
            clinic_id: row.get(3),
            service_code: row.get(4),
            catalog_code: row.get(5),
            service_name: row.get(6),
            target_summary: row.get(7),
            teeth: row.get(8),
            status: row.get(9),
            final_price_cents: row.get(10),
            progress_bp: row.get(11),
            created_at: row.get::<_, PrimitiveDateTime>(12).assume_utc(),
        })
        .collect())
}

/// What was collected and invoiced for each treatment, by its id.
#[derive(Default)]
struct ServiceMoney {
    collected: HashMap<String, i64>,
    from_credit: HashMap<String, i64>,
    /// Has an entry for every treatment with an invoice that still counts.
    invoiced: HashMap<String, i64>,
    invoice_nos: HashMap<String, Vec<String>>,
}

async fn load_service_money(scope: &Scope<'_>, service_ids: &[String]) -> ApiResult<ServiceMoney> {
    let mut money = ServiceMoney::default();
    if service_ids.is_empty() {
        return Ok(money);
    }
    let Scope { db, org_id, .. } = *scope;
    let alloc_rows = db
        .query(
            r#"SELECT
                ra."treatmentServiceId",
                round(ra."amount" * 100)::bigint,
                r."method"
               FROM "ReceiptAllocation" ra
               JOIN "Receipt" r ON r."id" = ra."receiptId"
               WHERE ra."treatmentServiceId" = ANY($1)
                 AND ra."organizationId" = $2"#,
            &[&service_ids, org_id],
        )
        .await?;

    for row in alloc_rows {
        let svc_id: String = row.get(0);
        let amt_cents: i64 = row.get(1);
        let method: String = row.get(2);
        if method == "credit_balance" {
            let entry = money.from_credit.entry(svc_id).or_insert(0);
            *entry = entry.saturating_add(amt_cents);
        } else {
            let entry = money.collected.entry(svc_id).or_insert(0);
            *entry = entry.saturating_add(amt_cents);
        }
    }

    let inv_item_rows = db
        .query(
            r#"SELECT
                ii."treatmentServiceId",
                round(ii."amount" * 100)::bigint,
                inv."invoiceNo",
                inv."status"::text
               FROM "InvoiceItem" ii
               JOIN "Invoice" inv ON inv."id" = ii."invoiceId"
               WHERE ii."treatmentServiceId" = ANY($1)
                 AND ii."organizationId" = $2"#,
            &[&service_ids, org_id],
        )
        .await?;

    for row in inv_item_rows {
        let svc_id: String = row.get(0);
        let amt_cents: i64 = row.get(1);
        let inv_no: String = row.get(2);
        let inv_status: String = row.get(3);
        if inv_status != "VOID" {
            let entry = money.invoiced.entry(svc_id.clone()).or_insert(0);
            *entry = entry.saturating_add(amt_cents);
            let nos = money.invoice_nos.entry(svc_id).or_default();
            if !nos.contains(&inv_no) {
                nos.push(inv_no);
            }
        }
    }

    Ok(money)
}

async fn load_receipts(scope: &Scope<'_>) -> ApiResult<Vec<RawReceipt>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        patient_id,
    } = *scope;
    let receipt_rows = db
        .query(
            r#"SELECT
                r."id",
                r."receiptNo",
                r."patientId",
                p."fullName",
                r."clinicId",
                round(r."amount" * 100)::bigint,
                round(r."allocatedAmount" * 100)::bigint,
                round(r."unallocatedAmount" * 100)::bigint,
                r."method",
                r."reference",
                r."receivedAt"
               FROM "Receipt" r
               JOIN "Patient" p ON p."id" = r."patientId"
               WHERE r."organizationId" = $1
                 AND r."clinicId" = ANY($2)
                 AND ($3::text IS NULL OR r."patientId" = $3)
               ORDER BY r."receivedAt" DESC
               LIMIT $4"#,
            &[org_id, clinic_ids, &patient_id, &scope.latest(300)],
        )
        .await?;

    Ok(receipt_rows
        .into_iter()
        .map(|row| RawReceipt {
            id: row.get(0),
            receipt_no: row.get(1),
            patient_id: row.get(2),
            patient_name: row.get(3),
            clinic_id: row.get(4),
            amount_cents: row.get(5),
            allocated_amount_cents: row.get(6),
            unallocated_amount_cents: row.get(7),
            method: row.get(8),
            reference: row.get(9),
            received_at: row.get::<_, PrimitiveDateTime>(10).assume_utc(),
        })
        .collect())
}

async fn load_credit_balances(scope: &Scope<'_>) -> ApiResult<Vec<BillingCreditBalanceSummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        patient_id,
    } = *scope;
    let credit_rows = db
        .query(
            r#"SELECT "patientId", "clinicId", round("amount" * 100)::bigint
               FROM "PatientCreditBalance"
               WHERE "organizationId" = $1
                 AND "clinicId" = ANY($2)
                 AND ($3::text IS NULL OR "patientId" = $3)"#,
            &[org_id, clinic_ids, &patient_id],
        )
        .await?;

    Ok(credit_rows
        .into_iter()
        .map(|row| BillingCreditBalanceSummary {
            patient_id: row.get(0),
            clinic_id: row.get(1),
            amount: cents_to_f64(row.get(2)),
        })
        .collect())
}

async fn load_payments(scope: &Scope<'_>) -> ApiResult<Vec<RawPayment>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        patient_id,
    } = *scope;
    let payment_rows = db
        .query(
            r#"SELECT
                pay."id",
                round(pay."amount" * 100)::bigint,
                pay."method",
                pay."reference",
                pay."paidAt",
                inv."invoiceNo",
                inv."patientId",
                inv."clinicId",
                p."fullName"
               FROM "Payment" pay
               JOIN "Invoice" inv ON inv."id" = pay."invoiceId"
               JOIN "Patient" p ON p."id" = inv."patientId"
               WHERE inv."clinicId" = ANY($2)
                 AND p."organizationId" = $1
                 AND ($3::text IS NULL OR inv."patientId" = $3)
                 AND pay."method" <> 'service_receipt'
               ORDER BY pay."paidAt" DESC
               LIMIT $4"#,
            &[org_id, clinic_ids, &patient_id, &scope.latest(400)],
        )
        .await?;

    Ok(payment_rows
        .into_iter()
        .rev()
        .map(|row| RawPayment {
            id: row.get(0),
            amount_cents: row.get(1),
            method: row.get(2),
            reference: row.get(3),
            paid_at: row.get::<_, PrimitiveDateTime>(4).assume_utc(),
            invoice_no: row.get(5),
            patient_id: row.get(6),
            clinic_id: row.get(7),
            patient_name: row.get(8),
        })
        .collect())
}

async fn load_payment_plan_reminders(
    scope: &Scope<'_>,
) -> ApiResult<Vec<BillingPaymentPlanReminderSummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        patient_id,
    } = *scope;
    let reminder_rows = db
        .query(
            r#"SELECT
                n."id",
                n."patientId",
                p."fullName",
                n."clinicId",
                n."recipient",
                n."subject",
                n."body",
                n."scheduledAt",
                n."status"::text,
                n."metadata"
               FROM "Notification" n
               LEFT JOIN "Patient" p ON p."id" = n."patientId"
               WHERE n."organizationId" = $1
                 AND n."templateKey" IN ('PAYMENT_PLAN', 'PAYMENT_REMINDER')
                 AND n."status" <> 'CANCELLED'::"NotificationStatus"
                 AND (n."clinicId" IS NULL OR n."clinicId" = ANY($2))
                 AND ($3::text IS NULL OR n."patientId" = $3)
               ORDER BY n."scheduledAt" ASC
               LIMIT 120"#,
            &[org_id, clinic_ids, &patient_id],
        )
        .await?;

    Ok(reminder_rows
        .into_iter()
        .map(|row| {
            let scheduled_at = row
                .get::<_, Option<PrimitiveDateTime>>(7)
                .map(PrimitiveDateTime::assume_utc);
            let metadata: Option<Value> = row.get(9);
            BillingPaymentPlanReminderSummary {
                id: row.get(0),
                patient_id: row.get(1),
                patient_name: row.get(2),
                clinic_id: row.get(3),
                recipient: row.get(4),
                subject: row.get(5),
                body: row.get(6),
                scheduled_at: scheduled_at.map(vietnam_date_key),
                status: row.get(8),
                amount: notification_amount(metadata.as_ref()),
            }
        })
        .collect())
}

async fn load_payment_plans(scope: &Scope<'_>) -> ApiResult<Vec<BillingPaymentPlanSummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        patient_id,
    } = *scope;
    let plan_rows = db
        .query(
            r#"SELECT
                pp."id",
                pp."planNo",
                pp."patientId",
                p."fullName",
                pp."clinicId",
                pp."status",
                round(pp."totalAmount" * 100)::bigint,
                pp."note",
                pp."createdAt"
               FROM "PaymentPlan" pp
               JOIN "Patient" p ON p."id" = pp."patientId"
               WHERE pp."organizationId" = $1
                 AND pp."clinicId" = ANY($2)
                 AND ($3::text IS NULL OR pp."patientId" = $3)
               ORDER BY pp."createdAt" DESC
               LIMIT 120"#,
            &[org_id, clinic_ids, &patient_id],
        )
        .await?;

    let mut installments_by_plan: HashMap<String, Vec<BillingPaymentPlanInstallmentSummary>> =
        HashMap::new();
    if !plan_rows.is_empty() {
        let plan_ids: Vec<String> = plan_rows.iter().map(|r| r.get(0)).collect();
        let inst_rows = db
            .query(
                r#"SELECT
                    "id",
                    "paymentPlanId",
                    "sequence",
                    round("amount" * 100)::bigint,
                    "dueAt",
                    "status",
                    "paidAt"
                   FROM "PaymentPlanInstallment"
                   WHERE "paymentPlanId" = ANY($1)
                   ORDER BY "paymentPlanId" ASC, "sequence" ASC"#,
                &[&plan_ids],
            )
            .await?;

        for inst in inst_rows {
            let plan_id: String = inst.get(1);
            let due_at = inst.get::<_, PrimitiveDateTime>(4).assume_utc();
            let paid_at = inst
                .get::<_, Option<PrimitiveDateTime>>(6)
                .map(PrimitiveDateTime::assume_utc);
            installments_by_plan.entry(plan_id).or_default().push(
                BillingPaymentPlanInstallmentSummary {
                    id: inst.get(0),
                    sequence: inst.get(2),
                    amount: cents_to_f64(inst.get(3)),
                    due_at: vietnam_date_key(due_at),
                    status: inst.get(5),
                    paid_at: paid_at.map(vietnam_date_key),
                },
            );
        }
    }

    Ok(plan_rows
        .into_iter()
        .map(|row| {
            let id: String = row.get(0);
            let created_at = row.get::<_, PrimitiveDateTime>(8).assume_utc();
            let installments = installments_by_plan.remove(&id).unwrap_or_default();
            BillingPaymentPlanSummary {
                id,
                plan_no: row.get(1),
                patient_id: row.get(2),
                patient_name: row.get(3),
                clinic_id: row.get(4),
                status: row.get(5),
                total_amount: cents_to_f64(row.get(6)),
                note: row.get(7),
                created_at: vietnam_date_key(created_at),
                installments,
            }
        })
        .collect())
}

/// Receipts, and the older payments that never had one.
fn list_receipts(
    raw_receipts: &[RawReceipt],
    raw_payments: &[RawPayment],
) -> Vec<BillingReceiptSummary> {
    let receipt_nos: HashSet<&str> = raw_receipts.iter().map(|r| r.receipt_no.as_str()).collect();

    let mut receipts: Vec<BillingReceiptSummary> = Vec::with_capacity(raw_receipts.len());
    for r in raw_receipts {
        receipts.push(BillingReceiptSummary {
            id: r.id.clone(),
            receipt_no: r.receipt_no.clone(),
            patient_id: r.patient_id.clone(),
            patient_name: r.patient_name.clone(),
            clinic_id: r.clinic_id.clone(),
            amount: cents_to_f64(r.amount_cents),
            allocated_amount: cents_to_f64(r.allocated_amount_cents),
            unallocated_amount: cents_to_f64(r.unallocated_amount_cents),
            method: r.method.clone(),
            reference: r.reference.clone(),
            received_at: vietnam_date_key(r.received_at),
            received_at_iso: iso_utc(r.received_at),
        });
    }
    for p in raw_payments {
        let already_receipted = p
            .reference
            .as_deref()
            .is_some_and(|reference| receipt_nos.contains(reference));
        if p.amount_cents > 0 && !already_receipted {
            let suffix = tail_upper(&p.id, 6);
            let amount = cents_to_f64(p.amount_cents);
            receipts.push(BillingReceiptSummary {
                id: format!("legacy-payment-{}", p.id),
                receipt_no: format!("PMT-{}-{suffix}", p.invoice_no),
                patient_id: p.patient_id.clone(),
                patient_name: p.patient_name.clone(),
                clinic_id: p.clinic_id.clone(),
                amount,
                allocated_amount: amount,
                unallocated_amount: 0.0,
                method: p.method.clone(),
                reference: Some(p.reference.clone().unwrap_or_else(|| p.invoice_no.clone())),
                received_at: vietnam_date_key(p.paid_at),
                received_at_iso: iso_utc(p.paid_at),
            });
        }
    }
    receipts.sort_by(|left, right| right.received_at.cmp(&left.received_at));

    receipts
}

fn build_statement_lines(
    invoices: &[RawInvoice],
    services: &[RawTreatmentService],
    receipts: &[RawReceipt],
    payments: &[RawPayment],
    service_money: &ServiceMoney,
) -> Vec<BillingStatementLineSummary> {
    let receipt_nos: HashSet<&str> = receipts.iter().map(|r| r.receipt_no.as_str()).collect();
    let mut raw_lines: Vec<RawStatementLine> = Vec::new();

    for inv in invoices {
        if inv.status != "VOID" {
            raw_lines.push(RawStatementLine {
                id: format!("invoice-{}", inv.id),
                patient_id: inv.patient_id.clone(),
                patient_name: inv.patient_name.clone(),
                clinic_id: inv.clinic_id.clone(),
                occurred_at: inv.created_at,
                kind: "INVOICE",
                description: inv.invoice_no.clone(),
                debit_cents: inv.amount_cents,
                credit_cents: 0,
            });
        }
    }

    for svc in services {
        let applied_cents = service_money
            .collected
            .get(&svc.id)
            .copied()
            .unwrap_or(0)
            .saturating_add(service_money.from_credit.get(&svc.id).copied().unwrap_or(0));
        if !service_money.invoiced.contains_key(&svc.id)
            && (applied_cents > 0 || svc.progress_bp > 0)
        {
            raw_lines.push(RawStatementLine {
                id: format!("service-charge-{}", svc.id),
                patient_id: svc.patient_id.clone(),
                patient_name: svc.patient_name.clone(),
                clinic_id: svc.clinic_id.clone(),
                occurred_at: svc.created_at,
                kind: "SERVICE_CHARGE",
                description: format!("{} · {}", svc.service_code, svc.service_name),
                debit_cents: svc.final_price_cents,
                credit_cents: 0,
            });
        }
    }

    for r in receipts {
        if r.amount_cents > 0 && r.method != "credit_balance" {
            raw_lines.push(RawStatementLine {
                id: format!("receipt-{}", r.id),
                patient_id: r.patient_id.clone(),
                patient_name: r.patient_name.clone(),
                clinic_id: r.clinic_id.clone(),
                occurred_at: r.received_at,
                kind: "RECEIPT",
                description: r.receipt_no.clone(),
                debit_cents: 0,
                credit_cents: r.amount_cents,
            });
        }
    }

    for p in payments {
        let already_receipted = p
            .reference
            .as_deref()
            .is_some_and(|reference| receipt_nos.contains(reference));
        // Positive payments with a receipt reference are already represented by
        // the receipt line. Negative refund payments are separate ledger debits
        // even when they carry that same reference.
        if p.method != "void_reversal" && (p.amount_cents < 0 || !already_receipted) {
            raw_lines.push(RawStatementLine {
                id: format!("payment-{}", p.id),
                patient_id: p.patient_id.clone(),
                patient_name: p.patient_name.clone(),
                clinic_id: p.clinic_id.clone(),
                occurred_at: p.paid_at,
                kind: "PAYMENT",
                description: format!("{} · {}", p.invoice_no, p.method),
                debit_cents: if p.amount_cents < 0 {
                    p.amount_cents.saturating_neg()
                } else {
                    0
                },
                credit_cents: if p.amount_cents > 0 {
                    p.amount_cents
                } else {
                    0
                },
            });
        }
    }

    raw_lines.sort_by(|left, right| {
        left.patient_id
            .cmp(&right.patient_id)
            .then_with(|| left.occurred_at.cmp(&right.occurred_at))
    });

    let mut balance_by_patient_cents: HashMap<String, i64> = HashMap::new();
    raw_lines
        .into_iter()
        .map(|line| {
            let prev = balance_by_patient_cents
                .get(&line.patient_id)
                .copied()
                .unwrap_or(0);
            let next_cents = prev
                .saturating_add(line.debit_cents)
                .saturating_sub(line.credit_cents);
            balance_by_patient_cents.insert(line.patient_id.clone(), next_cents);

            let patient_name = if line.patient_name.is_empty() {
                line.patient_id.clone()
            } else {
                line.patient_name
            };

            BillingStatementLineSummary {
                id: line.id,
                patient_id: line.patient_id,
                patient_name,
                clinic_id: line.clinic_id,
                date: vietnam_date_key(line.occurred_at),
                occurred_at_iso: iso_utc(line.occurred_at),
                kind: line.kind,
                description: line.description,
                debit: cents_to_f64(line.debit_cents),
                credit: cents_to_f64(line.credit_cents),
                balance_after: cents_to_f64(next_cents),
            }
        })
        .collect()
}

fn notification_amount(metadata: Option<&Value>) -> Option<f64> {
    let obj = metadata?.as_object()?;
    obj.get("amount").and_then(Value::as_f64)
}

fn tail_upper(value: &str, count: usize) -> String {
    let chars: Vec<char> = value.chars().collect();
    let start = chars.len().saturating_sub(count);
    chars[start..]
        .iter()
        .collect::<String>()
        .to_ascii_uppercase()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn statement_lines_maintain_exact_running_cent_balance() {
        let t1 = datetime!(2026-03-01 02:00:00 UTC);
        let t2 = datetime!(2026-03-02 02:00:00 UTC);
        let t3 = datetime!(2026-03-03 02:00:00 UTC);

        let invoices = vec![RawInvoice {
            id: "inv1".to_owned(),
            invoice_no: "INV-2026-002401".to_owned(),
            patient_id: "pat1".to_owned(),
            patient_name: "Tran Thi B".to_owned(),
            clinic_id: "c1".to_owned(),
            amount_cents: 150_000_033, // 1,500,000.33
            paid_amount_cents: 50_000_011,
            status: "PARTIAL".to_owned(),
            due_date: t3,
            created_at: t1,
            payment_count: 1,
            service_id: None,
            service_code: None,
        }];
        let receipts = vec![RawReceipt {
            id: "rct1".to_owned(),
            receipt_no: "RCT-2026-001001".to_owned(),
            patient_id: "pat1".to_owned(),
            patient_name: "Tran Thi B".to_owned(),
            clinic_id: "c1".to_owned(),
            amount_cents: 50_000_011, // 500,000.11
            allocated_amount_cents: 50_000_011,
            unallocated_amount_cents: 0,
            method: "cash".to_owned(),
            reference: Some("INV-2026-002401".to_owned()),
            received_at: t2,
        }];

        let lines = build_statement_lines(&invoices, &[], &receipts, &[], &ServiceMoney::default());
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].kind, "INVOICE");
        assert_eq!(lines[0].balance_after, 1_500_000.33);
        assert_eq!(lines[1].kind, "RECEIPT");
        assert_eq!(lines[1].balance_after, 1_000_000.22);
    }

    #[test]
    fn billing_workspace_serializes_camel_case() {
        let ws = BillingWorkspace {
            source: "database",
            can_mutate: true,
            message: None,
            patients: vec![BillingPatientOption {
                patient_code: None,
                id: "p1".to_owned(),
                name: "Le Van A".to_owned(),
                clinic_id: "c1".to_owned(),
            }],
            invoices: Vec::new(),
            treatment_services: Vec::new(),
            receipts: Vec::new(),
            credit_balances: Vec::new(),
            statement_lines: Vec::new(),
            payment_plan_reminders: Vec::new(),
            payment_plans: Vec::new(),
        };
        let value = serde_json::to_value(&ws).unwrap();
        assert_eq!(value["canMutate"], true);
        assert_eq!(value["patients"][0]["clinicId"], "c1");
        assert!(value.get("treatmentServices").is_some());
        assert!(value.get("creditBalances").is_some());
        assert!(value.get("statementLines").is_some());
        assert!(value.get("paymentPlanReminders").is_some());
        assert!(value.get("paymentPlans").is_some());
    }
}
