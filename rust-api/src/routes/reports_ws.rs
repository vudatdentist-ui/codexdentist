use crate::AppState;
use crate::db::to_utc_primitive;
use crate::error::ApiError;
use crate::permissions::ViewKey;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::{Query, State};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use time::macros::{offset, time};
use time::{Date, Duration, Month, OffsetDateTime, PrimitiveDateTime};

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportsQuery {
    pub clinic_id: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportsFilters {
    pub from: String,
    pub to: String,
    pub clinic_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClinicReport {
    pub clinic_id: String,
    pub chain_id: Option<String>,
    pub chain_name: Option<String>,
    pub name: String,
    pub city: String,
    pub today_visits: usize,
    pub production: f64,
    pub collection: f64,
    pub open_balance: f64,
    pub overdue_invoices: usize,
    pub consent_renewals: usize,
    pub patient_count: usize,
    pub new_patients: usize,
    pub collection_ratio: i64,
    pub operating_expenses: f64,
    pub operating_profit: f64,
    pub profit_percent: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportChainSummary {
    pub chain_id: Option<String>,
    pub chain_name: String,
    pub clinic_count: usize,
    pub visits: usize,
    pub production: f64,
    pub collection: f64,
    pub operating_expenses: f64,
    pub operating_profit: f64,
    pub profit_percent: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportSignal {
    pub title: &'static str,
    pub value: String,
    pub detail: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportSummary {
    pub production: f64,
    pub collection: f64,
    pub open_balance: f64,
    pub collection_ratio: i64,
    pub visits: usize,
    pub new_patients: usize,
    pub overdue_invoices: usize,
    pub operating_expenses: f64,
    pub operating_profit: f64,
    pub profit_percent: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportTrendPoint {
    pub label: String,
    pub visits: usize,
    pub production: f64,
    pub collection: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportAgingBucket {
    pub label: &'static str,
    pub amount: f64,
    pub count: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportServiceMixItem {
    pub label: String,
    pub service_code: Option<String>,
    pub quantity: f64,
    pub production: f64,
    pub collected: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportProviderPerformance {
    pub provider_id: String,
    pub name: String,
    pub role: String,
    pub visits: usize,
    pub completed: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportPatientSourceMixItem {
    pub source: String,
    pub patient_count: usize,
    pub new_patient_count: usize,
    pub production: f64,
    pub collection: f64,
    pub manual_cost: f64,
    pub roi_percent: Option<i64>,
    pub commission_due: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportsWorkspace {
    pub source: &'static str,
    pub message: Option<String>,
    pub generated_at: String,
    pub period_label: String,
    pub filters: ReportsFilters,
    pub summary: ReportSummary,
    pub clinic_reports: Vec<ClinicReport>,
    pub chain_summaries: Vec<ReportChainSummary>,
    pub signals: Vec<ReportSignal>,
    pub trend: Vec<ReportTrendPoint>,
    pub aging: Vec<ReportAgingBucket>,
    pub service_mix: Vec<ReportServiceMixItem>,
    pub provider_performance: Vec<ReportProviderPerformance>,
    pub patient_source_mix: Vec<ReportPatientSourceMixItem>,
}

struct ReportPeriod {
    from_key: String,
    to_key: String,
    to_date: Date,
    start: OffsetDateTime,
    end: OffsetDateTime,
}

struct ReportClinicRow {
    id: String,
    chain_id: Option<String>,
    chain_name: Option<String>,
    name: String,
    city: String,
}

struct ReportInvoiceRow {
    clinic_id: String,
    status: String,
    amount: f64,
    paid_amount: f64,
    due_date: OffsetDateTime,
    created_at: OffsetDateTime,
    lead_source: Option<String>,
}

struct ReportReceiptRow {
    clinic_id: String,
    method: String,
    amount: f64,
    unallocated_amount: f64,
    received_at: OffsetDateTime,
    lead_source: Option<String>,
}

struct ReportAppointmentRow {
    clinic_id: String,
    status: String,
    starts_at: OffsetDateTime,
    provider_id: String,
    provider_name: String,
    provider_role: String,
}

struct ReportPatientRow {
    clinic_id: String,
    lead_source: Option<String>,
    created_at: OffsetDateTime,
    latest_consent_status: Option<String>,
    latest_consent_expires_at: Option<OffsetDateTime>,
}

struct ReportInvoiceItemRow {
    description: String,
    quantity: f64,
    amount: f64,
    invoice_status: String,
    service_code: Option<String>,
    service_name: Option<String>,
    allocated_amount: f64,
}

struct ReportSourcePolicyRow {
    source: String,
    monthly_budget: Option<f64>,
}

struct ReportSourceAccrualRow {
    source: String,
    commission_amount: f64,
}

struct ReportExpenseRow {
    clinic_id: Option<String>,
    kind: &'static str,
    amount: f64,
}

pub async fn reports_workspace(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<ReportsQuery>,
) -> Result<Json<ReportsWorkspace>, ApiError> {
    auth.require_view(ViewKey::Reports)?;

    let org_id = &auth.session.organization_id;
    let requested_clinic_id = query.clinic_id.as_deref().filter(|s| !s.is_empty());
    let (clinic_ids, filter_clinic_id) = match requested_clinic_id {
        Some(cid) if auth.accessible_clinic_ids.iter().any(|id| id == cid) => {
            (vec![cid.to_owned()], Some(cid.to_owned()))
        }
        _ => (auth.accessible_clinic_ids.clone(), None),
    };

    let now = OffsetDateTime::now_utc();
    let period = resolve_report_period(query.from.as_deref(), query.to.as_deref(), now);
    let trend_start_date = period
        .to_date
        .checked_sub(Duration::days(6))
        .unwrap_or(period.to_date);
    let trend_start = OffsetDateTime::new_in_offset(trend_start_date, time!(00:00:00), offset!(+7));
    let appointment_start = period.start.min(trend_start);

    let period_start_p = to_utc_primitive(period.start);
    let period_end_p = to_utc_primitive(period.end);
    let appointment_start_p = to_utc_primitive(appointment_start);

    let db = state.pool.get().await?;

    let clinic_rows = db
        .query(
            r#"SELECT c."id", c."chainId", ch."name", c."name", c."city"
               FROM "Clinic" c
               LEFT JOIN "Chain" ch ON ch."id" = c."chainId"
               WHERE c."organizationId" = $1
                 AND c."id" = ANY($2)
               ORDER BY c."name" ASC"#,
            &[org_id, &clinic_ids],
        )
        .await?;

    let db_clinics: Vec<ReportClinicRow> = clinic_rows
        .into_iter()
        .map(|row| ReportClinicRow {
            id: row.get(0),
            chain_id: row.get(1),
            chain_name: row.get(2),
            name: row.get(3),
            city: row.get(4),
        })
        .collect();

    let invoice_rows = db
        .query(
            r#"SELECT
                i."clinicId",
                i."status"::text,
                i."amount"::double precision,
                i."paidAmount"::double precision,
                i."dueDate",
                i."createdAt",
                p."leadSource"
               FROM "Invoice" i
               JOIN "Patient" p ON p."id" = i."patientId"
               WHERE i."organizationId" = $1
                 AND i."clinicId" = ANY($2)
                 AND p."organizationId" = $1"#,
            &[org_id, &clinic_ids],
        )
        .await?;

    let invoices: Vec<ReportInvoiceRow> = invoice_rows
        .into_iter()
        .map(|row| ReportInvoiceRow {
            clinic_id: row.get(0),
            status: row.get(1),
            amount: row.get(2),
            paid_amount: row.get(3),
            due_date: row.get::<_, PrimitiveDateTime>(4).assume_utc(),
            created_at: row.get::<_, PrimitiveDateTime>(5).assume_utc(),
            lead_source: row.get(6),
        })
        .collect();

    let receipt_rows = db
        .query(
            r#"SELECT
                r."clinicId",
                r."method",
                r."amount"::double precision,
                r."unallocatedAmount"::double precision,
                r."receivedAt",
                p."leadSource"
               FROM "Receipt" r
               JOIN "Patient" p ON p."id" = r."patientId"
               WHERE r."organizationId" = $1
                 AND r."clinicId" = ANY($2)
                 AND r."receivedAt" >= $3
                 AND r."receivedAt" <= $4"#,
            &[org_id, &clinic_ids, &period_start_p, &period_end_p],
        )
        .await?;

    let receipts: Vec<ReportReceiptRow> = receipt_rows
        .into_iter()
        .map(|row| ReportReceiptRow {
            clinic_id: row.get(0),
            method: row.get(1),
            amount: row.get(2),
            unallocated_amount: row.get(3),
            received_at: row.get::<_, PrimitiveDateTime>(4).assume_utc(),
            lead_source: row.get(5),
        })
        .collect();

    let appt_rows = db
        .query(
            r#"SELECT
                a."clinicId",
                a."status"::text,
                a."startsAt",
                u."id",
                u."fullName",
                u."role"::text
               FROM "Appointment" a
               JOIN "Patient" p ON p."id" = a."patientId"
               JOIN "User" u ON u."id" = a."providerId"
               WHERE p."organizationId" = $1
                 AND a."clinicId" = ANY($2)
                 AND a."startsAt" >= $3
                 AND a."startsAt" <= $4"#,
            &[org_id, &clinic_ids, &appointment_start_p, &period_end_p],
        )
        .await?;

    let appointments: Vec<ReportAppointmentRow> = appt_rows
        .into_iter()
        .map(|row| ReportAppointmentRow {
            clinic_id: row.get(0),
            status: row.get(1),
            starts_at: row.get::<_, PrimitiveDateTime>(2).assume_utc(),
            provider_id: row.get(3),
            provider_name: row.get(4),
            provider_role: row.get(5),
        })
        .collect();

    let patient_rows = db
        .query(
            r#"SELECT
                p."clinicId",
                p."leadSource",
                p."createdAt",
                lc."status"::text,
                lc."expiresAt"
               FROM "Patient" p
               LEFT JOIN LATERAL (
                   SELECT pc."status", pc."expiresAt"
                   FROM "PatientConsent" pc
                   WHERE pc."patientId" = p."id"
                   ORDER BY pc."createdAt" DESC
                   LIMIT 1
               ) lc ON true
               WHERE p."organizationId" = $1
                 AND p."clinicId" = ANY($2)"#,
            &[org_id, &clinic_ids],
        )
        .await?;

    let patients: Vec<ReportPatientRow> = patient_rows
        .into_iter()
        .map(|row| ReportPatientRow {
            clinic_id: row.get(0),
            lead_source: row.get(1),
            created_at: row.get::<_, PrimitiveDateTime>(2).assume_utc(),
            latest_consent_status: row.get(3),
            latest_consent_expires_at: row
                .get::<_, Option<PrimitiveDateTime>>(4)
                .map(PrimitiveDateTime::assume_utc),
        })
        .collect();

    let invoice_item_rows = db
        .query(
            r#"SELECT
                ii."description",
                ii."quantity"::double precision,
                ii."amount"::double precision,
                i."status"::text,
                ts."serviceCode",
                ts."serviceName",
                alloc.allocated_sum
               FROM "InvoiceItem" ii
               JOIN "Invoice" i ON i."id" = ii."invoiceId"
               LEFT JOIN "TreatmentService" ts ON ts."id" = ii."treatmentServiceId"
               LEFT JOIN LATERAL (
                   SELECT COALESCE(SUM(ra."amount"), 0)::double precision AS allocated_sum
                   FROM "ReceiptAllocation" ra
                   WHERE ra."invoiceItemId" = ii."id"
               ) alloc ON true
               WHERE ii."organizationId" = $1
                 AND ii."clinicId" = ANY($2)
                 AND ii."createdAt" >= $3
                 AND ii."createdAt" <= $4"#,
            &[org_id, &clinic_ids, &period_start_p, &period_end_p],
        )
        .await?;

    let invoice_items: Vec<ReportInvoiceItemRow> = invoice_item_rows
        .into_iter()
        .map(|row| ReportInvoiceItemRow {
            description: row.get(0),
            quantity: row.get(1),
            amount: row.get(2),
            invoice_status: row.get(3),
            service_code: row.get(4),
            service_name: row.get(5),
            allocated_amount: row.get(6),
        })
        .collect();

    let crm_lead_count: i64 = db
        .query_one(
            r#"SELECT COUNT(*)::bigint
               FROM "CrmLead"
               WHERE "organizationId" = $1
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($2))"#,
            &[org_id, &clinic_ids],
        )
        .await?
        .get(0);

    let open_crm_activity_count: i64 = db
        .query_one(
            r#"SELECT COUNT(*)::bigint
               FROM "CrmActivity"
               WHERE "organizationId" = $1
                 AND "completedAt" IS NULL
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($2))"#,
            &[org_id, &clinic_ids],
        )
        .await?
        .get(0);

    let low_stock_count: i64 = db
        .query_one(
            r#"SELECT COUNT(*)::bigint
               FROM "InventoryItem"
               WHERE "organizationId" = $1
                 AND "active" = true
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($2))
                 AND "onHandQuantity" <= "minimumStock""#,
            &[org_id, &clinic_ids],
        )
        .await?
        .get(0);

    let open_attendance_count: i64 = db
        .query_one(
            r#"SELECT COUNT(*)::bigint
               FROM "AttendanceLog"
               WHERE "organizationId" = $1
                 AND "clinicId" = ANY($2)
                 AND "clockOutAt" IS NULL"#,
            &[org_id, &clinic_ids],
        )
        .await?
        .get(0);

    let patient_file_count: i64 = db
        .query_one(
            r#"SELECT COUNT(*)::bigint
               FROM "PatientFile"
               WHERE "organizationId" = $1
                 AND "clinicId" = ANY($2)"#,
            &[org_id, &clinic_ids],
        )
        .await?
        .get(0);

    let community_count: i64 = db
        .query_one(
            r#"SELECT COUNT(*)::bigint
               FROM "CommunityPost"
               WHERE "organizationId" = $1
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($2))"#,
            &[org_id, &clinic_ids],
        )
        .await?
        .get(0);

    let policy_rows = db
        .query(
            r#"SELECT "source", "monthlyBudget"::double precision
               FROM "SourceCommissionPolicy"
               WHERE "organizationId" = $1"#,
            &[org_id],
        )
        .await?;

    let source_policies: Vec<ReportSourcePolicyRow> = policy_rows
        .into_iter()
        .map(|row| ReportSourcePolicyRow {
            source: row.get(0),
            monthly_budget: row.get(1),
        })
        .collect();

    let accrual_rows = db
        .query(
            r#"SELECT "source", "commissionAmount"::double precision
               FROM "SourceCommissionAccrual"
               WHERE "organizationId" = $1
                 AND "clinicId" = ANY($2)
                 AND "earnedAt" >= $3
                 AND "earnedAt" <= $4
                 AND "status" IN ('EARNED', 'APPROVED')"#,
            &[org_id, &clinic_ids, &period_start_p, &period_end_p],
        )
        .await?;

    let source_accruals: Vec<ReportSourceAccrualRow> = accrual_rows
        .into_iter()
        .map(|row| ReportSourceAccrualRow {
            source: row.get(0),
            commission_amount: row.get(1),
        })
        .collect();

    let accounting_rows = db
        .query(
            r#"SELECT "clinicId", "kind", "amount"::double precision
               FROM "AccountingEntry"
               WHERE "organizationId" = $1
                 AND "kind" IN ('INCOME', 'EXPENSE')
                 AND "occurredAt" >= $2
                 AND "occurredAt" <= $3
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($4))"#,
            &[org_id, &period_start_p, &period_end_p, &clinic_ids],
        )
        .await?;

    let mut expense_rows: Vec<ReportExpenseRow> = accounting_rows
        .into_iter()
        .map(|row| {
            let kind: String = row.get(1);
            ReportExpenseRow {
                clinic_id: row.get(0),
                kind: if kind == "INCOME" {
                    "INCOME"
                } else {
                    "EXPENSE"
                },
                amount: row.get(2),
            }
        })
        .collect();

    let payroll_rows = db
        .query(
            r#"SELECT "clinicId", "netAmount"::double precision
               FROM "PayrollRun"
               WHERE "organizationId" = $1
                 AND "status"::text = 'PAID'
                 AND "paidAt" >= $2
                 AND "paidAt" <= $3
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($4))"#,
            &[org_id, &period_start_p, &period_end_p, &clinic_ids],
        )
        .await?;

    expense_rows.extend(payroll_rows.into_iter().map(|row| ReportExpenseRow {
        clinic_id: row.get(0),
        kind: "EXPENSE",
        amount: row.get(1),
    }));

    let purchase_rows = db
        .query(
            r#"SELECT po."clinicId",
                      COALESCE(SUM(pol."receivedQuantity" * pol."unitCost"), 0)::double precision
               FROM "PurchaseOrder" po
               JOIN "PurchaseOrderLine" pol ON pol."purchaseOrderId" = po."id"
               WHERE po."organizationId" = $1
                 AND po."status" IN ('RECEIVED', 'PARTIAL')
                 AND (
                   (po."receivedAt" >= $2 AND po."receivedAt" <= $3)
                   OR (po."status" = 'PARTIAL' AND po."receivedAt" IS NULL
                       AND po."updatedAt" >= $2 AND po."updatedAt" <= $3)
                 )
                 AND (po."clinicId" IS NULL OR po."clinicId" = ANY($4))
               GROUP BY po."id", po."clinicId""#,
            &[org_id, &period_start_p, &period_end_p, &clinic_ids],
        )
        .await?;

    expense_rows.extend(purchase_rows.into_iter().map(|row| ReportExpenseRow {
        clinic_id: row.get(0),
        kind: "EXPENSE",
        amount: row.get(1),
    }));

    let active_period_invoices: Vec<&ReportInvoiceRow> = invoices
        .iter()
        .filter(|inv| inv.status != "VOID" && is_within(inv.created_at, period.start, period.end))
        .collect();
    let period_appointments: Vec<&ReportAppointmentRow> = appointments
        .iter()
        .filter(|appt| is_within(appt.starts_at, period.start, period.end))
        .collect();
    let period_patients: Vec<&ReportPatientRow> = patients
        .iter()
        .filter(|pat| is_within(pat.created_at, period.start, period.end))
        .collect();
    let actual_receipts: Vec<&ReportReceiptRow> = receipts
        .iter()
        .filter(|receipt| receipt.method != "credit_balance")
        .collect();

    let mut production_by_clinic: HashMap<&str, f64> = HashMap::new();
    for inv in &active_period_invoices {
        *production_by_clinic
            .entry(inv.clinic_id.as_str())
            .or_insert(0.0) += inv.amount;
    }

    let clinic_reports: Vec<ClinicReport> = db_clinics
        .iter()
        .map(|clinic| {
            let production = production_by_clinic
                .get(clinic.id.as_str())
                .copied()
                .unwrap_or(0.0);
            let collection: f64 = actual_receipts
                .iter()
                .filter(|r| r.clinic_id == clinic.id)
                .map(|r| r.amount)
                .sum();
            let operating_expenses: f64 = expense_rows
                .iter()
                .filter(|row| {
                    row.kind == "EXPENSE" && row.clinic_id.as_deref() == Some(clinic.id.as_str())
                })
                .map(|row| row.amount)
                .sum();
            let manual_income: f64 = expense_rows
                .iter()
                .filter(|row| {
                    row.kind == "INCOME" && row.clinic_id.as_deref() == Some(clinic.id.as_str())
                })
                .map(|row| row.amount)
                .sum();
            let operating_profit = collection + manual_income - operating_expenses;
            let mut open_balance: f64 = 0.0;
            let mut overdue_invoices: usize = 0;
            for inv in invoices.iter().filter(|i| i.clinic_id == clinic.id) {
                if inv.status != "PAID" && inv.status != "VOID" {
                    open_balance += (inv.amount - inv.paid_amount).max(0.0);
                    if inv.due_date < now {
                        overdue_invoices += 1;
                    }
                }
            }
            let mut patient_count: usize = 0;
            let mut consent_renewals: usize = 0;
            for pat in patients.iter().filter(|p| p.clinic_id == clinic.id) {
                patient_count += 1;
                let needs_renewal = match pat.latest_consent_status.as_deref() {
                    Some("GRANTED") => pat.latest_consent_expires_at.is_some_and(|exp| exp < now),
                    _ => true,
                };
                if needs_renewal {
                    consent_renewals += 1;
                }
            }
            let today_visits = period_appointments
                .iter()
                .filter(|a| a.clinic_id == clinic.id)
                .count();
            let new_patients = period_patients
                .iter()
                .filter(|p| p.clinic_id == clinic.id)
                .count();
            let collection_ratio = compute_ratio_percent(collection, production);

            ClinicReport {
                clinic_id: clinic.id.clone(),
                chain_id: clinic.chain_id.clone(),
                chain_name: clinic.chain_name.clone(),
                name: clinic.name.clone(),
                city: clinic.city.clone(),
                today_visits,
                production,
                collection,
                open_balance,
                overdue_invoices,
                consent_renewals,
                patient_count,
                new_patients,
                collection_ratio,
                operating_expenses,
                operating_profit,
                profit_percent: compute_ratio_percent(operating_profit, collection),
            }
        })
        .collect();

    let organization_expenses: f64 = expense_rows
        .iter()
        .filter(|row| row.kind == "EXPENSE" && row.clinic_id.is_none())
        .map(|row| row.amount)
        .sum();
    let organization_manual_income: f64 = expense_rows
        .iter()
        .filter(|row| row.kind == "INCOME" && row.clinic_id.is_none())
        .map(|row| row.amount)
        .sum();
    let total_collections: f64 = actual_receipts.iter().map(|receipt| receipt.amount).sum();

    let summary = build_summary(
        &clinic_reports,
        period_appointments.len(),
        period_patients.len(),
        organization_expenses,
        organization_manual_income,
        total_collections,
    );
    let chain_summaries = build_chain_summaries(&clinic_reports);
    let aging = build_aging(&invoices, now);
    let trend = build_trend(
        trend_start_date,
        period.to_date,
        &appointments,
        &active_period_invoices,
        &actual_receipts,
    );
    let service_mix = build_service_mix(&invoice_items);
    let provider_performance = build_provider_performance(&period_appointments);
    let patient_source_mix = build_patient_source_mix(
        &patients,
        &active_period_invoices,
        &actual_receipts,
        &source_policies,
        &source_accruals,
        &period,
    );

    let unapplied_credit: f64 = actual_receipts.iter().map(|r| r.unallocated_amount).sum();

    let signals = vec![
        ReportSignal {
            title: "Open balance",
            value: format_vnd(summary.open_balance),
            detail: Some(format!("{} overdue", summary.overdue_invoices)),
        },
        ReportSignal {
            title: "Unapplied credit",
            value: format_vnd(unapplied_credit),
            detail: Some("Patient advance balance".to_owned()),
        },
        ReportSignal {
            title: "CRM follow-ups",
            value: open_crm_activity_count.to_string(),
            detail: Some(format!("{crm_lead_count} leads")),
        },
        ReportSignal {
            title: "Low stock items",
            value: low_stock_count.to_string(),
            detail: Some("At or below minimum".to_owned()),
        },
        ReportSignal {
            title: "Open attendance",
            value: open_attendance_count.to_string(),
            detail: Some("Clock-ins without clock-out".to_owned()),
        },
        ReportSignal {
            title: "Patient files",
            value: patient_file_count.to_string(),
            detail: Some(format!("{community_count} community posts")),
        },
    ];

    let message = if clinic_reports.is_empty() {
        Some("Chưa có dữ liệu trong phạm vi hiện tại.".to_owned())
    } else {
        None
    };

    Ok(Json(ReportsWorkspace {
        source: "database",
        message,
        generated_at: format_vietnam_datetime_short(now),
        period_label: format!(
            "{} - {}",
            format_vietnam_date_short(period.start),
            format_vietnam_date_short(period.end)
        ),
        filters: ReportsFilters {
            from: period.from_key,
            to: period.to_key,
            clinic_id: filter_clinic_id,
        },
        summary,
        clinic_reports,
        chain_summaries,
        signals,
        trend,
        aging,
        service_mix,
        provider_performance,
        patient_source_mix,
    }))
}

fn resolve_report_period(
    from_raw: Option<&str>,
    to_raw: Option<&str>,
    now_utc: OffsetDateTime,
) -> ReportPeriod {
    let today_date = now_utc.to_offset(offset!(+7)).date();
    let month_start =
        Date::from_calendar_date(today_date.year(), today_date.month(), 1).unwrap_or(today_date);

    let parsed_from = from_raw
        .and_then(parse_vietnam_date_key)
        .unwrap_or(month_start);
    let parsed_to = to_raw
        .and_then(parse_vietnam_date_key)
        .unwrap_or(today_date);

    let (from_date, to_date) = if parsed_from <= parsed_to {
        (parsed_from, parsed_to)
    } else {
        (parsed_to, parsed_from)
    };

    let start = OffsetDateTime::new_in_offset(from_date, time!(00:00:00), offset!(+7));
    let end = OffsetDateTime::new_in_offset(to_date, time!(23:59:59.999), offset!(+7));

    ReportPeriod {
        from_key: format_date_key(from_date),
        to_key: format_date_key(to_date),
        to_date,
        start,
        end,
    }
}

fn parse_vietnam_date_key(value: &str) -> Option<Date> {
    let bytes = value.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    if !bytes[..4].iter().all(u8::is_ascii_digit)
        || !bytes[5..7].iter().all(u8::is_ascii_digit)
        || !bytes[8..10].iter().all(u8::is_ascii_digit)
    {
        return None;
    }
    let year: i32 = value[..4].parse().ok()?;
    let month_num: u8 = value[5..7].parse().ok()?;
    let day: u8 = value[8..10].parse().ok()?;
    let month = Month::try_from(month_num).ok()?;
    Date::from_calendar_date(year, month, day).ok()
}

fn build_summary(
    clinic_reports: &[ClinicReport],
    period_appointment_count: usize,
    period_patient_count: usize,
    organization_expenses: f64,
    organization_manual_income: f64,
    total_collections: f64,
) -> ReportSummary {
    let production: f64 = clinic_reports.iter().map(|c| c.production).sum();
    let collection: f64 = clinic_reports.iter().map(|c| c.collection).sum();
    let open_balance: f64 = clinic_reports.iter().map(|c| c.open_balance).sum();
    let overdue_invoices: usize = clinic_reports.iter().map(|c| c.overdue_invoices).sum();
    let operating_expenses: f64 = clinic_reports
        .iter()
        .map(|c| c.operating_expenses)
        .sum::<f64>()
        + organization_expenses;
    let operating_profit: f64 = clinic_reports
        .iter()
        .map(|c| c.operating_profit - c.collection + c.operating_expenses)
        .sum::<f64>()
        + total_collections
        + organization_manual_income
        - operating_expenses;
    let visits = if period_appointment_count > 0 {
        period_appointment_count
    } else {
        clinic_reports.iter().map(|c| c.today_visits).sum()
    };
    let new_patients = if period_patient_count > 0 {
        period_patient_count
    } else {
        clinic_reports.iter().map(|c| c.new_patients).sum()
    };

    ReportSummary {
        production,
        collection,
        open_balance,
        collection_ratio: compute_ratio_percent(collection, production),
        visits,
        new_patients,
        overdue_invoices,
        operating_expenses,
        operating_profit,
        profit_percent: compute_ratio_percent(operating_profit, total_collections),
    }
}

fn build_chain_summaries(clinic_reports: &[ClinicReport]) -> Vec<ReportChainSummary> {
    let mut chains: HashMap<String, ReportChainSummary> = HashMap::new();

    for clinic in clinic_reports {
        let key = clinic
            .chain_id
            .clone()
            .unwrap_or_else(|| "unassigned".to_owned());
        let entry = chains.entry(key).or_insert_with(|| ReportChainSummary {
            chain_id: clinic.chain_id.clone(),
            chain_name: clinic
                .chain_name
                .clone()
                .unwrap_or_else(|| "Chưa gán chuỗi".to_owned()),
            clinic_count: 0,
            visits: 0,
            production: 0.0,
            collection: 0.0,
            operating_expenses: 0.0,
            operating_profit: 0.0,
            profit_percent: 0,
        });

        entry.clinic_count += 1;
        entry.visits += clinic.today_visits;
        entry.production += clinic.production;
        entry.collection += clinic.collection;
        entry.operating_expenses += clinic.operating_expenses;
        entry.operating_profit += clinic.operating_profit;
        entry.profit_percent = compute_ratio_percent(entry.operating_profit, entry.collection);
    }

    let mut result: Vec<_> = chains.into_values().collect();
    result.sort_by(|left, right| {
        right
            .operating_profit
            .partial_cmp(&left.operating_profit)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    result
}

fn build_trend(
    start_date: Date,
    end_date: Date,
    appointments: &[ReportAppointmentRow],
    active_period_invoices: &[&ReportInvoiceRow],
    actual_receipts: &[&ReportReceiptRow],
) -> Vec<ReportTrendPoint> {
    let mut visits_by_day: HashMap<Date, usize> = HashMap::new();
    for appt in appointments {
        let day = appt.starts_at.to_offset(offset!(+7)).date();
        *visits_by_day.entry(day).or_insert(0) += 1;
    }

    let mut production_by_day: HashMap<Date, f64> = HashMap::new();
    for inv in active_period_invoices {
        let day = inv.created_at.to_offset(offset!(+7)).date();
        *production_by_day.entry(day).or_insert(0.0) += inv.amount;
    }

    let mut collection_by_day: HashMap<Date, f64> = HashMap::new();
    for receipt in actual_receipts {
        let day = receipt.received_at.to_offset(offset!(+7)).date();
        *collection_by_day.entry(day).or_insert(0.0) += receipt.amount;
    }

    let mut points = Vec::new();
    let mut cursor = start_date;
    while cursor <= end_date {
        points.push(ReportTrendPoint {
            label: format!("{:02}-{:02}", cursor.day(), u8::from(cursor.month())),
            visits: visits_by_day.get(&cursor).copied().unwrap_or(0),
            production: production_by_day.get(&cursor).copied().unwrap_or(0.0),
            collection: collection_by_day.get(&cursor).copied().unwrap_or(0.0),
        });
        let Some(next) = cursor.next_day() else {
            break;
        };
        cursor = next;
    }
    points
}

fn build_aging(invoices: &[ReportInvoiceRow], now: OffsetDateTime) -> Vec<ReportAgingBucket> {
    let mut buckets = vec![
        ReportAgingBucket {
            label: "Current",
            amount: 0.0,
            count: 0,
        },
        ReportAgingBucket {
            label: "1-30",
            amount: 0.0,
            count: 0,
        },
        ReportAgingBucket {
            label: "31-60",
            amount: 0.0,
            count: 0,
        },
        ReportAgingBucket {
            label: "61-90",
            amount: 0.0,
            count: 0,
        },
        ReportAgingBucket {
            label: "90+",
            amount: 0.0,
            count: 0,
        },
    ];

    for inv in invoices {
        if inv.status == "PAID" || inv.status == "VOID" {
            continue;
        }
        let balance = (inv.amount - inv.paid_amount).max(0.0);
        if balance <= 0.0 {
            continue;
        }
        let diff_ms = (now - inv.due_date).whole_milliseconds() as f64;
        let days_past_due = (diff_ms / 86_400_000.0).floor() as i64;
        let idx = if days_past_due <= 0 {
            0
        } else if days_past_due <= 30 {
            1
        } else if days_past_due <= 60 {
            2
        } else if days_past_due <= 90 {
            3
        } else {
            4
        };
        buckets[idx].amount += balance;
        buckets[idx].count += 1;
    }

    buckets
}

fn build_service_mix(invoice_items: &[ReportInvoiceItemRow]) -> Vec<ReportServiceMixItem> {
    let mut groups: HashMap<String, ReportServiceMixItem> = HashMap::new();

    for item in invoice_items {
        if item.invoice_status == "VOID" {
            continue;
        }
        let service_code = item.service_code.clone();
        let label = item
            .service_name
            .clone()
            .unwrap_or_else(|| item.description.clone());
        let key = format!("{}:{label}", service_code.as_deref().unwrap_or("manual"));
        let entry = groups.entry(key).or_insert_with(|| ReportServiceMixItem {
            label,
            service_code,
            quantity: 0.0,
            production: 0.0,
            collected: 0.0,
        });
        entry.quantity += item.quantity;
        entry.production += item.amount;
        entry.collected += item.allocated_amount;
    }

    let mut result: Vec<ReportServiceMixItem> = groups.into_values().collect();
    result.sort_by(|left, right| right.production.total_cmp(&left.production));
    result.truncate(8);
    result
}

fn build_provider_performance(
    period_appointments: &[&ReportAppointmentRow],
) -> Vec<ReportProviderPerformance> {
    let mut index_by_id: HashMap<&str, usize> = HashMap::new();
    let mut result: Vec<ReportProviderPerformance> = Vec::new();

    for appt in period_appointments {
        let pid = appt.provider_id.as_str();
        let idx = if let Some(&existing) = index_by_id.get(pid) {
            existing
        } else {
            let next_idx = result.len();
            index_by_id.insert(pid, next_idx);
            result.push(ReportProviderPerformance {
                provider_id: appt.provider_id.clone(),
                name: appt.provider_name.clone(),
                role: appt.provider_role.clone(),
                visits: 0,
                completed: 0,
            });
            next_idx
        };
        if let Some(entry) = result.get_mut(idx) {
            entry.visits += 1;
            if appt.status == "COMPLETED" {
                entry.completed += 1;
            }
        }
    }

    result.sort_by_key(|item| std::cmp::Reverse(item.visits));
    result.truncate(8);
    result
}

fn build_patient_source_mix(
    patients: &[ReportPatientRow],
    active_period_invoices: &[&ReportInvoiceRow],
    actual_receipts: &[&ReportReceiptRow],
    source_policies: &[ReportSourcePolicyRow],
    source_accruals: &[ReportSourceAccrualRow],
    period: &ReportPeriod,
) -> Vec<ReportPatientSourceMixItem> {
    let mut sources: HashMap<String, ReportPatientSourceMixItem> = HashMap::new();

    for pat in patients {
        let entry = ensure_source_entry(&mut sources, pat.lead_source.as_deref());
        entry.patient_count += 1;
        if is_within(pat.created_at, period.start, period.end) {
            entry.new_patient_count += 1;
        }
    }

    for inv in active_period_invoices {
        let entry = ensure_source_entry(&mut sources, inv.lead_source.as_deref());
        entry.production += inv.amount;
    }

    for receipt in actual_receipts {
        let entry = ensure_source_entry(&mut sources, receipt.lead_source.as_deref());
        entry.collection += receipt.amount;
    }

    for policy in source_policies {
        let entry = ensure_source_entry(&mut sources, Some(policy.source.as_str()));
        entry.manual_cost += policy.monthly_budget.unwrap_or(0.0);
    }

    for accrual in source_accruals {
        let entry = ensure_source_entry(&mut sources, Some(accrual.source.as_str()));
        entry.commission_due += accrual.commission_amount;
    }

    let mut result: Vec<ReportPatientSourceMixItem> = sources
        .into_values()
        .map(|mut item| {
            item.roi_percent = if item.manual_cost > 0.0 {
                Some(((item.collection / item.manual_cost) * 100.0).round() as i64)
            } else {
                None
            };
            item
        })
        .collect();

    result.sort_by(|left, right| {
        right
            .collection
            .total_cmp(&left.collection)
            .then_with(|| right.production.total_cmp(&left.production))
            .then_with(|| right.new_patient_count.cmp(&left.new_patient_count))
            .then_with(|| right.patient_count.cmp(&left.patient_count))
    });
    result.truncate(8);
    result
}

fn ensure_source_entry<'a>(
    sources: &'a mut HashMap<String, ReportPatientSourceMixItem>,
    raw_source: Option<&str>,
) -> &'a mut ReportPatientSourceMixItem {
    let source = raw_source
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Không rõ")
        .to_owned();
    sources
        .entry(source.clone())
        .or_insert_with(|| ReportPatientSourceMixItem {
            source,
            patient_count: 0,
            new_patient_count: 0,
            production: 0.0,
            collection: 0.0,
            manual_cost: 0.0,
            roi_percent: None,
            commission_due: 0.0,
        })
}

fn is_within(dt: OffsetDateTime, start: OffsetDateTime, end: OffsetDateTime) -> bool {
    dt >= start && dt <= end
}

fn compute_ratio_percent(numerator: f64, denominator: f64) -> i64 {
    if denominator > 0.0 {
        ((numerator / denominator) * 100.0).round() as i64
    } else {
        0
    }
}

fn format_date_key(date: Date) -> String {
    format!(
        "{:04}-{:02}-{:02}",
        date.year(),
        u8::from(date.month()),
        date.day()
    )
}

fn format_vietnam_date_short(dt: OffsetDateTime) -> String {
    let vn = dt.to_offset(offset!(+7));
    format!(
        "{}/{}/{:02}",
        vn.day(),
        u8::from(vn.month()),
        vn.year().rem_euclid(100)
    )
}

fn format_vietnam_datetime_short(dt: OffsetDateTime) -> String {
    let vn = dt.to_offset(offset!(+7));
    format!(
        "{:02}:{:02} {}/{}/{:02}",
        vn.hour(),
        vn.minute(),
        vn.day(),
        u8::from(vn.month()),
        vn.year().rem_euclid(100)
    )
}

fn format_vnd(amount: f64) -> String {
    let rounded = amount.round() as i64;
    let negative = rounded < 0;
    let digits = rounded.unsigned_abs().to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (idx, ch) in digits.chars().rev().enumerate() {
        if idx > 0 && idx % 3 == 0 {
            grouped.push('.');
        }
        grouped.push(ch);
    }
    let formatted: String = grouped.chars().rev().collect();
    if negative {
        format!("-{formatted}\u{00a0}₫")
    } else {
        format!("{formatted}\u{00a0}₫")
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn resolves_report_period_and_swaps_reversed_dates() {
        let now = datetime!(2026-04-15 03:00:00 UTC);
        let default_period = resolve_report_period(None, None, now);
        assert_eq!(default_period.from_key, "2026-04-01");
        assert_eq!(default_period.to_key, "2026-04-15");

        let swapped = resolve_report_period(Some("2026-04-20"), Some("2026-04-10"), now);
        assert_eq!(swapped.from_key, "2026-04-10");
        assert_eq!(swapped.to_key, "2026-04-20");

        let invalid = resolve_report_period(Some("2026-02-30"), Some("bad"), now);
        assert_eq!(invalid.from_key, "2026-04-01");
        assert_eq!(invalid.to_key, "2026-04-15");
    }

    #[test]
    fn formats_vietnam_short_dates_and_vnd_matching_node() {
        let dt = datetime!(2026-04-05 02:07:00 UTC);
        assert_eq!(format_vietnam_date_short(dt), "5/4/26");
        assert_eq!(format_vietnam_datetime_short(dt), "09:07 5/4/26");
        assert_eq!(format_vnd(12_345_678.0), "12.345.678\u{00a0}₫");
    }

    #[test]
    fn buckets_aging_invoices_matching_ts() {
        let now = datetime!(2026-04-15 00:00:00 UTC);
        let invoices = vec![
            ReportInvoiceRow {
                clinic_id: "c1".to_owned(),
                status: "OPEN".to_owned(),
                amount: 100.0,
                paid_amount: 0.0,
                due_date: datetime!(2026-04-16 00:00:00 UTC),
                created_at: now,
                lead_source: None,
            },
            ReportInvoiceRow {
                clinic_id: "c1".to_owned(),
                status: "PARTIAL".to_owned(),
                amount: 200.0,
                paid_amount: 50.0,
                due_date: datetime!(2026-04-05 00:00:00 UTC),
                created_at: now,
                lead_source: None,
            },
            ReportInvoiceRow {
                clinic_id: "c1".to_owned(),
                status: "VOID".to_owned(),
                amount: 500.0,
                paid_amount: 0.0,
                due_date: datetime!(2025-01-01 00:00:00 UTC),
                created_at: now,
                lead_source: None,
            },
        ];

        let buckets = build_aging(&invoices, now);
        assert_eq!(buckets[0].label, "Current");
        assert_eq!(buckets[0].amount, 100.0);
        assert_eq!(buckets[0].count, 1);
        assert_eq!(buckets[1].label, "1-30");
        assert_eq!(buckets[1].amount, 150.0);
        assert_eq!(buckets[1].count, 1);
        assert_eq!(buckets[4].count, 0);
    }

    #[test]
    fn builds_actual_profit_and_chain_rollups() {
        let clinics = vec![
            ClinicReport {
                clinic_id: "c1".to_owned(),
                chain_id: Some("chain-a".to_owned()),
                chain_name: Some("Chuỗi A".to_owned()),
                name: "Cơ sở 1".to_owned(),
                city: "Hà Nội".to_owned(),
                today_visits: 4,
                production: 500.0,
                collection: 400.0,
                open_balance: 100.0,
                overdue_invoices: 1,
                consent_renewals: 0,
                patient_count: 5,
                new_patients: 2,
                collection_ratio: 80,
                operating_expenses: 120.0,
                operating_profit: 280.0,
                profit_percent: 70,
            },
            ClinicReport {
                clinic_id: "c2".to_owned(),
                chain_id: Some("chain-a".to_owned()),
                chain_name: Some("Chuỗi A".to_owned()),
                name: "Cơ sở 2".to_owned(),
                city: "Hồ Chí Minh".to_owned(),
                today_visits: 3,
                production: 300.0,
                collection: 200.0,
                open_balance: 100.0,
                overdue_invoices: 0,
                consent_renewals: 1,
                patient_count: 4,
                new_patients: 1,
                collection_ratio: 67,
                operating_expenses: 50.0,
                operating_profit: 150.0,
                profit_percent: 75,
            },
        ];

        let summary = build_summary(&clinics, 7, 3, 30.0, 10.0, 600.0);
        assert_eq!(summary.operating_expenses, 200.0);
        assert_eq!(summary.operating_profit, 410.0);
        assert_eq!(summary.profit_percent, 68);

        let chains = build_chain_summaries(&clinics);
        assert_eq!(chains.len(), 1);
        assert_eq!(chains[0].chain_name, "Chuỗi A");
        assert_eq!(chains[0].clinic_count, 2);
        assert_eq!(chains[0].operating_profit, 430.0);
        assert_eq!(chains[0].profit_percent, 72);
    }
}
