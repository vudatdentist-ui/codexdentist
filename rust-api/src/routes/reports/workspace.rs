use super::figures::{
    ClinicReport, ReportAgingBucket, ReportAppointmentRow, ReportChainSummary,
    ReportInvoiceItemRow, ReportInvoiceRow, ReportPatientRow, ReportPatientSourceMixItem,
    ReportPeriod, ReportProviderPerformance, ReportReceiptRow, ReportServiceMixItem,
    ReportSourceAccrualRow, ReportSourcePolicyRow, ReportSummary, ReportTrendPoint, build_aging,
    build_chain_summaries, build_patient_source_mix, build_provider_performance, build_service_mix,
    build_summary, build_trend, compute_ratio_percent, is_within,
};
use crate::AppState;
use crate::dates::{VIETNAM, date_key, parse_date, vietnam_date_short, vietnam_datetime_short};
use crate::db::to_utc_primitive;
use crate::error::{ApiError, ApiResult};
use crate::money::format_vnd;
use crate::permissions::ViewKey;
use crate::routes::billing::due::CASH_REFUNDS;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::{Query, State};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use time::macros::time;
use time::{Date, Duration, OffsetDateTime, PrimitiveDateTime};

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
pub struct ReportSignal {
    pub title: &'static str,
    pub value: String,
    pub detail: Option<String>,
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

struct ReportClinicRow {
    id: String,
    chain_id: Option<String>,
    chain_name: Option<String>,
    name: String,
    city: String,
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
    let trend_start = OffsetDateTime::new_in_offset(trend_start_date, time!(00:00:00), VIETNAM);
    let appointment_start = period.start.min(trend_start);

    let period_start_p = to_utc_primitive(period.start);
    let period_end_p = to_utc_primitive(period.end);
    let appointment_start_p = to_utc_primitive(appointment_start);

    let db = state.pool.get().await?;
    let scope = Scope {
        db: &db,
        org_id,
        clinic_ids: &clinic_ids,
        period_start_p,
        period_end_p,
        appointment_start_p,
    };
    let db_clinics = load_clinics(&scope).await?;
    let invoices = load_invoices(&scope).await?;
    let receipts = load_receipts(&scope).await?;
    let appointments = load_appointments(&scope).await?;
    let patients = load_patients(&scope).await?;
    let invoice_items = load_invoice_items(&scope).await?;
    let crm_lead_count = count_crm_leads(&scope).await?;
    let open_crm_activity_count = count_open_crm_activities(&scope).await?;
    let low_stock_count = count_low_stock_items(&scope).await?;
    let open_attendance_count = count_open_attendance_logs(&scope).await?;
    let patient_file_count = count_patient_files(&scope).await?;
    let community_count = count_community_posts(&scope).await?;
    let source_policies = load_source_policies(&scope).await?;
    let source_accruals = load_source_accruals(&scope).await?;
    let expense_rows = load_expenses(&scope).await?;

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
    let clinic_reports = build_clinic_reports(
        ReportRecords {
            db_clinics: &db_clinics,
            invoices: &invoices,
            patients: &patients,
            expense_rows: &expense_rows,
            active_period_invoices: &active_period_invoices,
            period_appointments: &period_appointments,
            period_patients: &period_patients,
            actual_receipts: &actual_receipts,
        },
        now,
    );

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
        generated_at: vietnam_datetime_short(now),
        period_label: format!(
            "{} - {}",
            vietnam_date_short(period.start),
            vietnam_date_short(period.end)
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

/// Everything a clinic's figures are made of.
#[derive(Clone, Copy)]
struct ReportRecords<'a> {
    db_clinics: &'a [ReportClinicRow],
    invoices: &'a [ReportInvoiceRow],
    patients: &'a [ReportPatientRow],
    expense_rows: &'a [ReportExpenseRow],
    active_period_invoices: &'a [&'a ReportInvoiceRow],
    period_appointments: &'a [&'a ReportAppointmentRow],
    period_patients: &'a [&'a ReportPatientRow],
    actual_receipts: &'a [&'a ReportReceiptRow],
}

fn build_clinic_reports(records: ReportRecords<'_>, now: OffsetDateTime) -> Vec<ClinicReport> {
    let ReportRecords {
        db_clinics,
        invoices,
        patients,
        expense_rows,
        active_period_invoices,
        period_appointments,
        period_patients,
        actual_receipts,
    } = records;
    let mut production_by_clinic: HashMap<&str, f64> = HashMap::new();
    for inv in active_period_invoices {
        *production_by_clinic
            .entry(inv.clinic_id.as_str())
            .or_insert(0.0) += inv.amount;
    }

    db_clinics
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
        .collect()
}

/// Which clinics and which period the report covers.
struct Scope<'a> {
    db: &'a deadpool_postgres::Client,
    org_id: &'a String,
    clinic_ids: &'a Vec<String>,
    period_start_p: PrimitiveDateTime,
    period_end_p: PrimitiveDateTime,
    appointment_start_p: PrimitiveDateTime,
}

async fn load_clinics(scope: &Scope<'_>) -> ApiResult<Vec<ReportClinicRow>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        ..
    } = *scope;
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

    Ok(clinic_rows
        .into_iter()
        .map(|row| ReportClinicRow {
            id: row.get(0),
            chain_id: row.get(1),
            chain_name: row.get(2),
            name: row.get(3),
            city: row.get(4),
        })
        .collect())
}

async fn load_invoices(scope: &Scope<'_>) -> ApiResult<Vec<ReportInvoiceRow>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        ..
    } = *scope;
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

    Ok(invoice_rows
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
        .collect())
}

async fn load_receipts(scope: &Scope<'_>) -> ApiResult<Vec<ReportReceiptRow>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        period_start_p,
        period_end_p,
        ..
    } = *scope;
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

    // Money given back lowers what was collected on the day it was given back.
    let refund_rows = db
        .query(
            &format!(
                r#"SELECT refund.*, p."leadSource"
                   FROM ({CASH_REFUNDS}) refund
                   JOIN "Patient" p ON p."id" = refund."patientId""#
            ),
            &[org_id, &clinic_ids, &period_start_p, &period_end_p],
        )
        .await?;
    let refunds = refund_rows.into_iter().map(|row| ReportReceiptRow {
        clinic_id: row.get(0),
        method: "refund".to_owned(),
        amount: -row.get::<_, f64>(1),
        unallocated_amount: 0.0,
        received_at: row.get::<_, PrimitiveDateTime>(2).assume_utc(),
        lead_source: row.get("leadSource"),
    });

    Ok(receipt_rows
        .into_iter()
        .map(|row| ReportReceiptRow {
            clinic_id: row.get(0),
            method: row.get(1),
            amount: row.get(2),
            unallocated_amount: row.get(3),
            received_at: row.get::<_, PrimitiveDateTime>(4).assume_utc(),
            lead_source: row.get(5),
        })
        .chain(refunds)
        .collect())
}

async fn load_appointments(scope: &Scope<'_>) -> ApiResult<Vec<ReportAppointmentRow>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        period_end_p,
        appointment_start_p,
        ..
    } = *scope;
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
                 AND a."status" NOT IN (
                     'CANCELLED'::"AppointmentStatus",
                     'NO_SHOW'::"AppointmentStatus"
                 )
                 AND a."startsAt" >= $3
                 AND a."startsAt" <= $4"#,
            &[org_id, &clinic_ids, &appointment_start_p, &period_end_p],
        )
        .await?;

    Ok(appt_rows
        .into_iter()
        .map(|row| ReportAppointmentRow {
            clinic_id: row.get(0),
            status: row.get(1),
            starts_at: row.get::<_, PrimitiveDateTime>(2).assume_utc(),
            provider_id: row.get(3),
            provider_name: row.get(4),
            provider_role: row.get(5),
        })
        .collect())
}

async fn load_patients(scope: &Scope<'_>) -> ApiResult<Vec<ReportPatientRow>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        ..
    } = *scope;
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

    Ok(patient_rows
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
        .collect())
}

async fn load_invoice_items(scope: &Scope<'_>) -> ApiResult<Vec<ReportInvoiceItemRow>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        period_start_p,
        period_end_p,
        ..
    } = *scope;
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
                   SELECT GREATEST(COALESCE(SUM(ra."amount"), 0) - COALESCE((
                     SELECT SUM(-pay."amount") * ii."amount" / NULLIF(i."amount", 0)
                     FROM "Payment" pay
                     WHERE pay."invoiceId" = i."id"
                       AND pay."amount" < 0
                       AND pay."method" <> 'void_reversal'
                 ), 0), 0)::double precision AS allocated_sum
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

    Ok(invoice_item_rows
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
        .collect())
}

async fn count_crm_leads(scope: &Scope<'_>) -> ApiResult<i64> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        ..
    } = *scope;
    Ok(db
        .query_one(
            r#"SELECT COUNT(*)::bigint
               FROM "CrmLead"
               WHERE "organizationId" = $1
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($2))"#,
            &[org_id, &clinic_ids],
        )
        .await?
        .get(0))
}

async fn count_open_crm_activities(scope: &Scope<'_>) -> ApiResult<i64> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        ..
    } = *scope;
    Ok(db
        .query_one(
            r#"SELECT COUNT(*)::bigint
               FROM "CrmActivity"
               WHERE "organizationId" = $1
                 AND "completedAt" IS NULL
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($2))"#,
            &[org_id, &clinic_ids],
        )
        .await?
        .get(0))
}

async fn count_low_stock_items(scope: &Scope<'_>) -> ApiResult<i64> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        ..
    } = *scope;
    Ok(db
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
        .get(0))
}

async fn count_open_attendance_logs(scope: &Scope<'_>) -> ApiResult<i64> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        ..
    } = *scope;
    Ok(db
        .query_one(
            r#"SELECT COUNT(*)::bigint
               FROM "AttendanceLog"
               WHERE "organizationId" = $1
                 AND "clinicId" = ANY($2)
                 AND "clockOutAt" IS NULL"#,
            &[org_id, &clinic_ids],
        )
        .await?
        .get(0))
}

async fn count_patient_files(scope: &Scope<'_>) -> ApiResult<i64> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        ..
    } = *scope;
    Ok(db
        .query_one(
            r#"SELECT COUNT(*)::bigint
               FROM "PatientFile"
               WHERE "organizationId" = $1
                 AND "clinicId" = ANY($2)"#,
            &[org_id, &clinic_ids],
        )
        .await?
        .get(0))
}

async fn count_community_posts(scope: &Scope<'_>) -> ApiResult<i64> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        ..
    } = *scope;
    Ok(db
        .query_one(
            r#"SELECT COUNT(*)::bigint
               FROM "CommunityPost"
               WHERE "organizationId" = $1
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($2))"#,
            &[org_id, &clinic_ids],
        )
        .await?
        .get(0))
}

async fn load_source_policies(scope: &Scope<'_>) -> ApiResult<Vec<ReportSourcePolicyRow>> {
    let Scope { db, org_id, .. } = *scope;
    let policy_rows = db
        .query(
            r#"SELECT "source", "monthlyBudget"::double precision
               FROM "SourceCommissionPolicy"
               WHERE "organizationId" = $1"#,
            &[org_id],
        )
        .await?;

    Ok(policy_rows
        .into_iter()
        .map(|row| ReportSourcePolicyRow {
            source: row.get(0),
            monthly_budget: row.get(1),
        })
        .collect())
}

async fn load_source_accruals(scope: &Scope<'_>) -> ApiResult<Vec<ReportSourceAccrualRow>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        period_start_p,
        period_end_p,
        ..
    } = *scope;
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

    Ok(accrual_rows
        .into_iter()
        .map(|row| ReportSourceAccrualRow {
            source: row.get(0),
            commission_amount: row.get(1),
        })
        .collect())
}

async fn load_expenses(scope: &Scope<'_>) -> ApiResult<Vec<ReportExpenseRow>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        period_start_p,
        period_end_p,
        ..
    } = *scope;
    let accounting_rows = db
        .query(
            r#"SELECT "clinicId", "kind", "amount"::double precision
               FROM "AccountingEntry"
               WHERE "organizationId" = $1
                 AND "kind" IN ('INCOME', 'EXPENSE')
                 AND "voidedAt" IS NULL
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

    Ok(expense_rows)
}

fn resolve_report_period(
    from_raw: Option<&str>,
    to_raw: Option<&str>,
    now_utc: OffsetDateTime,
) -> ReportPeriod {
    let today_date = now_utc.to_offset(VIETNAM).date();
    let month_start =
        Date::from_calendar_date(today_date.year(), today_date.month(), 1).unwrap_or(today_date);

    let parsed_from = from_raw.and_then(parse_date).unwrap_or(month_start);
    let parsed_to = to_raw.and_then(parse_date).unwrap_or(today_date);

    let (from_date, to_date) = if parsed_from <= parsed_to {
        (parsed_from, parsed_to)
    } else {
        (parsed_to, parsed_from)
    };

    let start = OffsetDateTime::new_in_offset(from_date, time!(00:00:00), VIETNAM);
    let end = OffsetDateTime::new_in_offset(to_date, time!(23:59:59.999), VIETNAM);

    ReportPeriod {
        from_key: date_key(from_date),
        to_key: date_key(to_date),
        to_date,
        start,
        end,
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
}
