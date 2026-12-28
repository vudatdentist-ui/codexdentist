use crate::AppState;
use crate::dates::{VIETNAM, vietnam_datetime_short, vietnam_time};
use crate::db::to_utc_primitive;
use crate::error::ApiResult;
use crate::money::format_vnd;
use crate::permissions::ViewKey;
use crate::routes::billing::due::CASH_REFUNDS;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use serde::Serialize;
use std::collections::HashMap;
use time::macros::time;
use time::{Date, OffsetDateTime, PrimitiveDateTime};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DashboardMetric {
    pub label: String,
    pub value: String,
    pub detail: Option<String>,
    pub tone: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DashboardFlowStep {
    pub key: &'static str,
    pub label: &'static str,
    pub count: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DashboardClinicSummary {
    pub clinic_id: String,
    pub chain_id: Option<String>,
    pub chain_name: Option<String>,
    pub name: String,
    pub city: String,
    pub chairs: usize,
    pub providers: usize,
    pub today_appointments: usize,
    pub in_chair: usize,
    pub completed: usize,
    pub utilization: u32,
    pub production: f64,
    pub collected_today: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DashboardRiskSignal {
    pub label: &'static str,
    pub value: String,
    pub detail: String,
    pub tone: &'static str,
    pub href: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DashboardProviderLoad {
    pub provider_id: String,
    pub name: String,
    pub role: String,
    pub appointment_count: usize,
    pub active_count: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DashboardAppointmentSummary {
    pub id: String,
    pub clinic_id: String,
    pub time: String,
    pub patient_name: String,
    pub provider_name: String,
    pub clinic_name: String,
    pub procedure: String,
    pub status: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DashboardWorkspace {
    pub source: &'static str,
    pub message: Option<String>,
    pub generated_at: String,
    pub metrics: Vec<DashboardMetric>,
    pub flow: Vec<DashboardFlowStep>,
    pub clinic_summaries: Vec<DashboardClinicSummary>,
    pub risks: Vec<DashboardRiskSignal>,
    pub provider_loads: Vec<DashboardProviderLoad>,
    pub appointments: Vec<DashboardAppointmentSummary>,
}

struct DashboardClinicRow {
    id: String,
    chain_id: Option<String>,
    chain_name: Option<String>,
    name: String,
    city: String,
}

struct DashboardAppointmentRow {
    id: String,
    clinic_id: String,
    clinic_name: String,
    patient_name: String,
    provider_id: String,
    provider_name: String,
    starts_at: OffsetDateTime,
    reason: String,
    status: String,
}

struct DashboardProviderRow {
    id: String,
    full_name: String,
    role: String,
}

pub async fn dashboard(
    State(state): State<AppState>,
    auth: AuthContext,
) -> ApiResult<Json<DashboardWorkspace>> {
    auth.require_view(ViewKey::Dashboard)?;

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let now = OffsetDateTime::now_utc();
    let (day_start, day_end, month_start) = vietnam_day_and_month_bounds(now);
    let day_start_p = to_utc_primitive(day_start);
    let day_end_p = to_utc_primitive(day_end);

    let db = state.pool.get().await?;
    let scope = Scope {
        db: &db,
        org_id,
        clinic_ids,
        now,
        day_end,
        month_start,
        day_start_p,
        day_end_p,
    };
    let clinics = load_clinics(&scope).await?;
    let (chairs_by_clinic, total_chairs) = count_chairs(&scope).await?;
    let appointments = load_appointments(&scope).await?;
    let (collected_by_clinic, collected_today, receipt_count) =
        load_collections_today(&scope).await?;
    let (production_by_clinic, open_balance, overdue_invoices) =
        load_invoice_totals(&scope).await?;
    let patients_missing_consent = count_patients_missing_consent(&scope).await?;
    let low_stock_items = count_low_stock_items(&scope).await?;
    let pending_notifications = count_pending_notifications(&scope).await?;
    let failed_notifications = count_failed_notifications(&scope).await?;
    let open_work_items = count_open_work_items(&scope).await?;
    let open_crm_activities = count_open_crm_activities(&scope).await?;
    let open_attendance_logs = count_open_attendance_logs(&scope).await?;
    let providers = load_providers(&scope).await?;

    let active_appointments = appointments
        .iter()
        .filter(|a| matches!(a.status.as_str(), "ARRIVED" | "IN_CHAIR"))
        .count();
    let utilization = compute_utilization(active_appointments, total_chairs);

    let flow_statuses: &[(&str, &str)] = &[
        ("REQUESTED", "Yêu cầu"),
        ("CONFIRMED", "Đã hẹn"),
        ("ARRIVED", "Đã đến"),
        ("IN_CHAIR", "Đang điều trị"),
        ("COMPLETED", "Hoàn tất"),
    ];

    let flow: Vec<DashboardFlowStep> = flow_statuses
        .iter()
        .map(|&(key, label)| DashboardFlowStep {
            key,
            label,
            count: appointments.iter().filter(|a| a.status == key).count(),
        })
        .collect();
    let provider_loads = summarize_provider_loads(&appointments, &providers);

    let provider_count = providers.len();
    let clinic_summaries = summarize_clinics(
        &clinics,
        &chairs_by_clinic,
        &appointments,
        &collected_by_clinic,
        &production_by_clinic,
        provider_count,
    );

    let metrics = vec![
        DashboardMetric {
            label: "Lịch hẹn hôm nay".to_owned(),
            value: appointments.len().to_string(),
            detail: Some(format!("{active_appointments} đang xử lý")),
            tone: "blue",
        },
        DashboardMetric {
            label: "Hiệu suất ghế".to_owned(),
            value: format!("{utilization}%"),
            detail: Some(format!(
                "{active_appointments}/{total_chairs} ghế đang dùng"
            )),
            tone: "teal",
        },
        DashboardMetric {
            label: "Đã thu hôm nay".to_owned(),
            value: format_vnd(collected_today),
            detail: Some(format!("{receipt_count} phiếu thu")),
            tone: "green",
        },
        DashboardMetric {
            label: "Công nợ mở".to_owned(),
            value: format_vnd(open_balance),
            detail: Some(format!("{overdue_invoices} hóa đơn quá hạn")),
            tone: if overdue_invoices > 0 {
                "rose"
            } else {
                "violet"
            },
        },
    ];

    let risks = vec![
        DashboardRiskSignal {
            label: "Hóa đơn quá hạn",
            value: overdue_invoices.to_string(),
            detail: "Cần gọi thu hoặc lập kế hoạch thanh toán".to_owned(),
            tone: if overdue_invoices > 0 {
                "rose"
            } else {
                "green"
            },
            href: "/billing",
        },
        DashboardRiskSignal {
            label: "Đồng thuận cần xử lý",
            value: patients_missing_consent.to_string(),
            detail: "Bệnh nhân chưa có consent hợp lệ".to_owned(),
            tone: if patients_missing_consent > 0 {
                "amber"
            } else {
                "green"
            },
            href: "/patients",
        },
        DashboardRiskSignal {
            label: "Tồn kho thấp",
            value: low_stock_items.to_string(),
            detail: "Vật tư bằng hoặc dưới định mức".to_owned(),
            tone: if low_stock_items > 0 {
                "amber"
            } else {
                "green"
            },
            href: "/inventory",
        },
        DashboardRiskSignal {
            label: "Thông báo lỗi",
            value: failed_notifications.to_string(),
            detail: format!("{pending_notifications} thông báo đang chờ"),
            tone: if failed_notifications > 0 {
                "rose"
            } else {
                "blue"
            },
            href: "/dashboard",
        },
        DashboardRiskSignal {
            label: "Công việc đang mở",
            value: open_work_items.to_string(),
            detail: format!("{open_crm_activities} việc CRM, {open_attendance_logs} chấm công mở"),
            tone: if open_work_items + open_crm_activities > 0 {
                "violet"
            } else {
                "green"
            },
            href: "/dashboard",
        },
    ];

    let appointment_summaries: Vec<DashboardAppointmentSummary> = appointments
        .iter()
        .take(10)
        .map(|appt| DashboardAppointmentSummary {
            id: appt.id.clone(),
            clinic_id: appt.clinic_id.clone(),
            time: vietnam_time(appt.starts_at),
            patient_name: appt.patient_name.clone(),
            provider_name: appt.provider_name.clone(),
            clinic_name: appt.clinic_name.clone(),
            procedure: appt.reason.clone(),
            status: appt.status.clone(),
        })
        .collect();

    Ok(Json(DashboardWorkspace {
        source: "database",
        message: if clinics.is_empty() {
            Some("Chưa có dữ liệu trong phạm vi hiện tại.".to_owned())
        } else {
            None
        },
        generated_at: vietnam_datetime_short(now),
        metrics,
        flow,
        clinic_summaries,
        risks,
        provider_loads,
        appointments: appointment_summaries,
    }))
}

fn summarize_clinics(
    clinics: &[DashboardClinicRow],
    chairs_by_clinic: &HashMap<String, usize>,
    appointments: &[DashboardAppointmentRow],
    collected_by_clinic: &HashMap<String, f64>,
    production_by_clinic: &HashMap<String, f64>,
    provider_count: usize,
) -> Vec<DashboardClinicSummary> {
    clinics
        .iter()
        .map(|clinic| {
            let mut today_appointments = 0usize;
            let mut clinic_active = 0usize;
            let mut in_chair = 0usize;
            let mut completed = 0usize;
            for appt in appointments {
                if appt.clinic_id == clinic.id {
                    today_appointments += 1;
                    if matches!(appt.status.as_str(), "ARRIVED" | "IN_CHAIR") {
                        clinic_active += 1;
                    }
                    if appt.status == "IN_CHAIR" {
                        in_chair += 1;
                    }
                    if appt.status == "COMPLETED" {
                        completed += 1;
                    }
                }
            }
            let clinic_chairs = chairs_by_clinic.get(&clinic.id).copied().unwrap_or(0);
            DashboardClinicSummary {
                clinic_id: clinic.id.clone(),
                chain_id: clinic.chain_id.clone(),
                chain_name: clinic.chain_name.clone(),
                name: clinic.name.clone(),
                city: clinic.city.clone(),
                chairs: clinic_chairs,
                providers: provider_count,
                today_appointments,
                in_chair,
                completed,
                utilization: compute_utilization(clinic_active, clinic_chairs),
                production: production_by_clinic.get(&clinic.id).copied().unwrap_or(0.0),
                collected_today: collected_by_clinic.get(&clinic.id).copied().unwrap_or(0.0),
            }
        })
        .collect()
}

/// Which records the screen shows, and as of when.
struct Scope<'a> {
    db: &'a deadpool_postgres::Client,
    org_id: &'a String,
    clinic_ids: &'a Vec<String>,
    now: OffsetDateTime,
    day_end: OffsetDateTime,
    month_start: OffsetDateTime,
    day_start_p: PrimitiveDateTime,
    day_end_p: PrimitiveDateTime,
}

async fn load_clinics(scope: &Scope<'_>) -> ApiResult<Vec<DashboardClinicRow>> {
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
            &[org_id, clinic_ids],
        )
        .await?;

    Ok(clinic_rows
        .into_iter()
        .map(|row| DashboardClinicRow {
            id: row.get(0),
            chain_id: row.get(1),
            chain_name: row.get(2),
            name: row.get(3),
            city: row.get(4),
        })
        .collect())
}

async fn count_chairs(scope: &Scope<'_>) -> ApiResult<(HashMap<String, usize>, usize)> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        ..
    } = *scope;
    let chair_rows = db
        .query(
            r#"SELECT ch."clinicId"
               FROM "Chair" ch
               JOIN "Clinic" c ON c."id" = ch."clinicId"
               WHERE c."organizationId" = $1
                 AND ch."clinicId" = ANY($2)
                 AND ch."active" = true"#,
            &[org_id, clinic_ids],
        )
        .await?;
    let mut chairs_by_clinic: HashMap<String, usize> = HashMap::new();
    for row in &chair_rows {
        let cid: String = row.get(0);
        *chairs_by_clinic.entry(cid).or_insert(0) += 1;
    }
    let total_chairs = chair_rows.len();

    Ok((chairs_by_clinic, total_chairs))
}

async fn load_appointments(scope: &Scope<'_>) -> ApiResult<Vec<DashboardAppointmentRow>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        day_start_p,
        day_end_p,
        ..
    } = *scope;
    let appt_rows = db
        .query(
            r#"SELECT
                a."id",
                a."clinicId",
                c."name",
                p."fullName",
                u."id",
                u."fullName",
                a."startsAt",
                a."reason",
                a."status"::text
               FROM "Appointment" a
               JOIN "Clinic" c ON c."id" = a."clinicId"
               JOIN "Patient" p ON p."id" = a."patientId"
               JOIN "User" u ON u."id" = a."providerId"
               WHERE c."organizationId" = $1
                 AND p."organizationId" = $1
                 AND a."clinicId" = ANY($2)
                 AND a."startsAt" >= $3
                 AND a."startsAt" <= $4
               ORDER BY a."startsAt" ASC"#,
            &[org_id, clinic_ids, &day_start_p, &day_end_p],
        )
        .await?;

    Ok(appt_rows
        .into_iter()
        .map(|row| DashboardAppointmentRow {
            id: row.get(0),
            clinic_id: row.get(1),
            clinic_name: row.get(2),
            patient_name: row.get(3),
            provider_id: row.get(4),
            provider_name: row.get(5),
            starts_at: row.get::<_, PrimitiveDateTime>(6).assume_utc(),
            reason: row.get(7),
            status: row.get(8),
        })
        .collect())
}

async fn load_collections_today(
    scope: &Scope<'_>,
) -> ApiResult<(HashMap<String, f64>, f64, usize)> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        day_start_p,
        day_end_p,
        ..
    } = *scope;
    let receipt_rows = db
        .query(
            r#"SELECT "clinicId", "amount"::double precision
               FROM "Receipt"
               WHERE "organizationId" = $1
                 AND "clinicId" = ANY($2)
                 AND "method" <> 'credit_balance'
                 AND "receivedAt" >= $3
                 AND "receivedAt" <= $4"#,
            &[org_id, clinic_ids, &day_start_p, &day_end_p],
        )
        .await?;

    let mut collected_today: f64 = 0.0;
    let mut collected_by_clinic: HashMap<String, f64> = HashMap::new();
    let receipt_count = receipt_rows.len();
    for row in receipt_rows {
        let cid: String = row.get(0);
        let amount: f64 = row.get(1);
        collected_today += amount;
        *collected_by_clinic.entry(cid).or_insert(0.0) += amount;
    }

    let refund_rows = db
        .query(
            CASH_REFUNDS,
            &[org_id, clinic_ids, &day_start_p, &day_end_p],
        )
        .await?;
    for row in refund_rows {
        let amount: f64 = row.get(1);
        collected_today -= amount;
        *collected_by_clinic.entry(row.get(0)).or_insert(0.0) -= amount;
    }

    Ok((collected_by_clinic, collected_today, receipt_count))
}

async fn load_invoice_totals(scope: &Scope<'_>) -> ApiResult<(HashMap<String, f64>, f64, usize)> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        now,
        day_end,
        month_start,
        ..
    } = *scope;
    let invoice_rows = db
        .query(
            r#"SELECT
                i."clinicId",
                i."createdAt",
                i."amount"::double precision,
                i."paidAmount"::double precision,
                i."dueDate",
                i."status"::text
               FROM "Invoice" i
               JOIN "Patient" p ON p."id" = i."patientId"
               WHERE i."organizationId" = $1
                 AND i."clinicId" = ANY($2)
                 AND p."organizationId" = $1"#,
            &[org_id, clinic_ids],
        )
        .await?;

    let mut production_by_clinic: HashMap<String, f64> = HashMap::new();
    let mut open_balance: f64 = 0.0;
    let mut overdue_invoices: usize = 0;

    for row in invoice_rows {
        let cid: String = row.get(0);
        let created_at = row.get::<_, PrimitiveDateTime>(1).assume_utc();
        let amount: f64 = row.get(2);
        let paid_amount: f64 = row.get(3);
        let due_date = row.get::<_, PrimitiveDateTime>(4).assume_utc();
        let status: String = row.get(5);

        if status != "VOID" && created_at >= month_start && created_at <= day_end {
            *production_by_clinic.entry(cid).or_insert(0.0) += amount;
        }
        if status != "PAID" && status != "VOID" {
            open_balance += amount - paid_amount;
            if due_date < now {
                overdue_invoices += 1;
            }
        }
    }

    Ok((production_by_clinic, open_balance, overdue_invoices))
}

async fn count_patients_missing_consent(scope: &Scope<'_>) -> ApiResult<i64> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        ..
    } = *scope;
    Ok(db
        .query_one(
            r#"SELECT COUNT(*)::bigint
               FROM "Patient" p
               WHERE p."organizationId" = $1
                 AND p."clinicId" = ANY($2)
                 AND (
                     NOT EXISTS (
                         SELECT 1 FROM "PatientConsent" pc WHERE pc."patientId" = p."id"
                     )
                     OR EXISTS (
                         SELECT 1 FROM "PatientConsent" pc
                         WHERE pc."patientId" = p."id"
                           AND pc."status" <> 'GRANTED'::"ConsentStatus"
                     )
                 )"#,
            &[org_id, clinic_ids],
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
            &[org_id, clinic_ids],
        )
        .await?
        .get(0))
}

async fn count_pending_notifications(scope: &Scope<'_>) -> ApiResult<i64> {
    let Scope { db, org_id, .. } = *scope;
    Ok(db
        .query_one(
            r#"SELECT COUNT(*)::bigint
               FROM "Notification"
               WHERE "organizationId" = $1
                 AND "status" IN ('DRAFT'::"NotificationStatus", 'SCHEDULED'::"NotificationStatus")"#,
            &[org_id],
        )
        .await?
        .get(0))
}

async fn count_failed_notifications(scope: &Scope<'_>) -> ApiResult<i64> {
    let Scope { db, org_id, .. } = *scope;
    Ok(db
        .query_one(
            r#"SELECT COUNT(*)::bigint
               FROM "Notification"
               WHERE "organizationId" = $1
                 AND "status" = 'FAILED'::"NotificationStatus""#,
            &[org_id],
        )
        .await?
        .get(0))
}

async fn count_open_work_items(scope: &Scope<'_>) -> ApiResult<i64> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        ..
    } = *scope;
    Ok(db
        .query_one(
            r#"SELECT COUNT(*)::bigint
               FROM "WorkItem"
               WHERE "organizationId" = $1
                 AND "status" <> 'DONE'
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($2))"#,
            &[org_id, clinic_ids],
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
            &[org_id, clinic_ids],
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
            &[org_id, clinic_ids],
        )
        .await?
        .get(0))
}

async fn load_providers(scope: &Scope<'_>) -> ApiResult<Vec<DashboardProviderRow>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        ..
    } = *scope;
    let provider_rows = db
        .query(
            r#"SELECT u."id", u."fullName", u."role"::text
               FROM "User" u
               WHERE u."organizationId" = $1
                 AND u."active" = true
                 AND u."role" IN (
                     'DENTIST'::"UserRole",
                     'HYGIENIST'::"UserRole",
                     'CLINIC_MANAGER'::"UserRole"
                 )
                 AND EXISTS (
                     SELECT 1 FROM "UserClinic" uc
                     WHERE uc."userId" = u."id"
                       AND uc."clinicId" = ANY($2)
                 )"#,
            &[org_id, clinic_ids],
        )
        .await?;

    Ok(provider_rows
        .into_iter()
        .map(|row| DashboardProviderRow {
            id: row.get(0),
            full_name: row.get(1),
            role: row.get(2),
        })
        .collect())
}

fn summarize_provider_loads(
    appointments: &[DashboardAppointmentRow],
    providers: &[DashboardProviderRow],
) -> Vec<DashboardProviderLoad> {
    let mut provider_loads: Vec<DashboardProviderLoad> = providers
        .iter()
        .filter_map(|provider| {
            let mut appointment_count = 0usize;
            let mut active_count = 0usize;
            for appt in appointments {
                if appt.provider_id == provider.id {
                    appointment_count += 1;
                    if matches!(appt.status.as_str(), "ARRIVED" | "IN_CHAIR") {
                        active_count += 1;
                    }
                }
            }
            if appointment_count == 0 {
                return None;
            }
            Some(DashboardProviderLoad {
                provider_id: provider.id.clone(),
                name: provider.full_name.clone(),
                role: provider.role.clone(),
                appointment_count,
                active_count,
            })
        })
        .collect();
    provider_loads.sort_by_key(|left| std::cmp::Reverse(left.appointment_count));
    provider_loads.truncate(8);

    provider_loads
}

fn vietnam_day_and_month_bounds(
    now_utc: OffsetDateTime,
) -> (OffsetDateTime, OffsetDateTime, OffsetDateTime) {
    let vn = now_utc.to_offset(VIETNAM);
    let day_start = vn.replace_time(time!(00:00:00));
    let day_end = vn.replace_time(time!(23:59:59.999));
    let first_of_month = Date::from_calendar_date(vn.year(), vn.month(), 1)
        .map(|date| vn.replace_date(date).replace_time(time!(00:00:00)))
        .unwrap_or(day_start);
    (day_start, day_end, first_of_month)
}

fn compute_utilization(active: usize, chairs: usize) -> u32 {
    let denom = chairs.max(1) as f64;
    let pct = ((active as f64 / denom) * 100.0).round();
    if pct <= 0.0 {
        0
    } else if pct >= 100.0 {
        100
    } else {
        pct as u32
    }
}
