use crate::dates::VIETNAM;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use time::{Date, OffsetDateTime};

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

pub(super) struct ReportPeriod {
    pub(super) from_key: String,
    pub(super) to_key: String,
    pub(super) to_date: Date,
    pub(super) start: OffsetDateTime,
    pub(super) end: OffsetDateTime,
}

pub(super) struct ReportInvoiceRow {
    pub(super) clinic_id: String,
    pub(super) status: String,
    pub(super) amount: f64,
    pub(super) paid_amount: f64,
    pub(super) due_date: OffsetDateTime,
    pub(super) created_at: OffsetDateTime,
    pub(super) lead_source: Option<String>,
}

pub(super) struct ReportReceiptRow {
    pub(super) clinic_id: String,
    pub(super) method: String,
    pub(super) amount: f64,
    pub(super) unallocated_amount: f64,
    pub(super) received_at: OffsetDateTime,
    pub(super) lead_source: Option<String>,
}

pub(super) struct ReportAppointmentRow {
    pub(super) clinic_id: String,
    pub(super) status: String,
    pub(super) starts_at: OffsetDateTime,
    pub(super) provider_id: String,
    pub(super) provider_name: String,
    pub(super) provider_role: String,
}

pub(super) struct ReportPatientRow {
    pub(super) clinic_id: String,
    pub(super) lead_source: Option<String>,
    pub(super) created_at: OffsetDateTime,
    pub(super) latest_consent_status: Option<String>,
    pub(super) latest_consent_expires_at: Option<OffsetDateTime>,
}

pub(super) struct ReportInvoiceItemRow {
    pub(super) description: String,
    pub(super) quantity: f64,
    pub(super) amount: f64,
    pub(super) invoice_status: String,
    pub(super) service_code: Option<String>,
    pub(super) service_name: Option<String>,
    pub(super) allocated_amount: f64,
}

pub(super) struct ReportSourcePolicyRow {
    pub(super) source: String,
    pub(super) monthly_budget: Option<f64>,
}

pub(super) struct ReportSourceAccrualRow {
    pub(super) source: String,
    pub(super) commission_amount: f64,
}

pub(super) fn build_summary(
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

pub(super) fn build_chain_summaries(clinic_reports: &[ClinicReport]) -> Vec<ReportChainSummary> {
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

pub(super) fn build_trend(
    start_date: Date,
    end_date: Date,
    appointments: &[ReportAppointmentRow],
    active_period_invoices: &[&ReportInvoiceRow],
    actual_receipts: &[&ReportReceiptRow],
) -> Vec<ReportTrendPoint> {
    let mut visits_by_day: HashMap<Date, usize> = HashMap::new();
    for appt in appointments {
        let day = appt.starts_at.to_offset(VIETNAM).date();
        *visits_by_day.entry(day).or_insert(0) += 1;
    }

    let mut production_by_day: HashMap<Date, f64> = HashMap::new();
    for inv in active_period_invoices {
        let day = inv.created_at.to_offset(VIETNAM).date();
        *production_by_day.entry(day).or_insert(0.0) += inv.amount;
    }

    let mut collection_by_day: HashMap<Date, f64> = HashMap::new();
    for receipt in actual_receipts {
        let day = receipt.received_at.to_offset(VIETNAM).date();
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

pub(super) fn build_aging(
    invoices: &[ReportInvoiceRow],
    now: OffsetDateTime,
) -> Vec<ReportAgingBucket> {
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

pub(super) fn build_service_mix(
    invoice_items: &[ReportInvoiceItemRow],
) -> Vec<ReportServiceMixItem> {
    // Ordered, so that equal amounts keep the same order from one report to the next.
    let mut groups: BTreeMap<String, ReportServiceMixItem> = BTreeMap::new();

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

pub(super) fn build_provider_performance(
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

pub(super) fn build_patient_source_mix(
    patients: &[ReportPatientRow],
    active_period_invoices: &[&ReportInvoiceRow],
    actual_receipts: &[&ReportReceiptRow],
    source_policies: &[ReportSourcePolicyRow],
    source_accruals: &[ReportSourceAccrualRow],
    period: &ReportPeriod,
) -> Vec<ReportPatientSourceMixItem> {
    let mut sources: BTreeMap<String, ReportPatientSourceMixItem> = BTreeMap::new();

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
    sources: &'a mut BTreeMap<String, ReportPatientSourceMixItem>,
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

pub(super) fn is_within(dt: OffsetDateTime, start: OffsetDateTime, end: OffsetDateTime) -> bool {
    dt >= start && dt <= end
}

pub(super) fn compute_ratio_percent(numerator: f64, denominator: f64) -> i64 {
    if denominator > 0.0 {
        ((numerator / denominator) * 100.0).round() as i64
    } else {
        0
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use time::macros::datetime;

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
