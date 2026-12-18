use crate::AppState;
use crate::db::to_utc_primitive;
use crate::error::ApiResult;
use crate::permissions::{AppRole, ViewKey, has_any_role};
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use time::macros::{offset, time};
use time::{Date, Duration, OffsetDateTime, PrimitiveDateTime};

const MUTABLE_TASK_ROLES: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::Dentist,
    AppRole::Hygienist,
    AppRole::FrontDesk,
    AppRole::Billing,
];

const CREDENTIAL_TEMPLATE_KEYS: &[&str] = &["PASSWORD_RESET", "STAFF_PASSWORD_SETUP"];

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

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskInboxItemSummary {
    pub id: String,
    pub source_id: Option<String>,
    pub kind: &'static str,
    pub priority: &'static str,
    pub title: String,
    pub detail: String,
    pub href: String,
    pub due_at: Option<String>,
    pub patient_name: Option<String>,
    pub clinic_name: Option<String>,
    pub status: String,
    pub assigned_to_name: Option<String>,
    pub actionable: bool,
    pub created_at: Option<String>,
    pub channel: Option<String>,
    pub action_url: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskInboxOption {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskInboxPatientOption {
    pub id: String,
    pub name: String,
    pub phone: String,
    pub clinic_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskInboxUserOption {
    pub id: String,
    pub full_name: String,
    pub role: String,
    pub clinic_ids: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskInboxWorkspace {
    pub source: &'static str,
    pub can_mutate: bool,
    pub message: Option<String>,
    pub generated_at: String,
    pub chains: Vec<TaskInboxOption>,
    pub clinics: Vec<TaskInboxOption>,
    pub patients: Vec<TaskInboxPatientOption>,
    pub users: Vec<TaskInboxUserOption>,
    pub items: Vec<TaskInboxItemSummary>,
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

    let clinics: Vec<DashboardClinicRow> = clinic_rows
        .into_iter()
        .map(|row| DashboardClinicRow {
            id: row.get(0),
            chain_id: row.get(1),
            chain_name: row.get(2),
            name: row.get(3),
            city: row.get(4),
        })
        .collect();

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

    let appointments: Vec<DashboardAppointmentRow> = appt_rows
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
        .collect();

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

    let patients_missing_consent: i64 = db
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
        .get(0);

    let low_stock_items: i64 = db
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
        .get(0);

    let pending_notifications: i64 = db
        .query_one(
            r#"SELECT COUNT(*)::bigint
               FROM "Notification"
               WHERE "organizationId" = $1
                 AND "status" IN ('DRAFT'::"NotificationStatus", 'SCHEDULED'::"NotificationStatus")"#,
            &[org_id],
        )
        .await?
        .get(0);

    let failed_notifications: i64 = db
        .query_one(
            r#"SELECT COUNT(*)::bigint
               FROM "Notification"
               WHERE "organizationId" = $1
                 AND "status" = 'FAILED'::"NotificationStatus""#,
            &[org_id],
        )
        .await?
        .get(0);

    let open_work_items: i64 = db
        .query_one(
            r#"SELECT COUNT(*)::bigint
               FROM "WorkItem"
               WHERE "organizationId" = $1
                 AND "status" <> 'DONE'
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($2))"#,
            &[org_id, clinic_ids],
        )
        .await?
        .get(0);

    let open_crm_activities: i64 = db
        .query_one(
            r#"SELECT COUNT(*)::bigint
               FROM "CrmActivity"
               WHERE "organizationId" = $1
                 AND "completedAt" IS NULL
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($2))"#,
            &[org_id, clinic_ids],
        )
        .await?
        .get(0);

    let open_attendance_logs: i64 = db
        .query_one(
            r#"SELECT COUNT(*)::bigint
               FROM "AttendanceLog"
               WHERE "organizationId" = $1
                 AND "clinicId" = ANY($2)
                 AND "clockOutAt" IS NULL"#,
            &[org_id, clinic_ids],
        )
        .await?
        .get(0);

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

    let providers: Vec<DashboardProviderRow> = provider_rows
        .into_iter()
        .map(|row| DashboardProviderRow {
            id: row.get(0),
            full_name: row.get(1),
            role: row.get(2),
        })
        .collect();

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

    let mut provider_loads: Vec<DashboardProviderLoad> = providers
        .iter()
        .filter_map(|provider| {
            let mut appointment_count = 0usize;
            let mut active_count = 0usize;
            for appt in &appointments {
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

    let provider_count = providers.len();
    let clinic_summaries: Vec<DashboardClinicSummary> = clinics
        .iter()
        .map(|clinic| {
            let mut today_appointments = 0usize;
            let mut clinic_active = 0usize;
            let mut in_chair = 0usize;
            let mut completed = 0usize;
            for appt in &appointments {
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
        .collect();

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
            time: format_vietnam_time(appt.starts_at),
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
        generated_at: format_vietnam_datetime(now),
        metrics,
        flow,
        clinic_summaries,
        risks,
        provider_loads,
        appointments: appointment_summaries,
    }))
}

pub async fn task_inbox(
    State(state): State<AppState>,
    auth: AuthContext,
) -> ApiResult<Json<TaskInboxWorkspace>> {
    let org_id = &auth.session.organization_id;
    let user_id = &auth.session.user_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let now = OffsetDateTime::now_utc();
    let tomorrow = now + Duration::hours(24);
    let now_p = to_utc_primitive(now);
    let tomorrow_p = to_utc_primitive(tomorrow);

    let db = state.pool.get().await?;
    let mut items: Vec<TaskInboxItemSummary> = Vec::new();

    let work_rows = db
        .query(
            r#"SELECT
                w."id",
                w."priority",
                w."title",
                w."detail",
                w."dueAt",
                w."status",
                w."createdAt",
                p."fullName",
                c."name",
                u."fullName"
               FROM "WorkItem" w
               LEFT JOIN "Patient" p ON p."id" = w."patientId"
               LEFT JOIN "Clinic" c ON c."id" = w."clinicId"
               LEFT JOIN "User" u ON u."id" = w."assignedToId"
               WHERE w."organizationId" = $1
                 AND w."status" <> 'DONE'
                 AND (w."clinicId" IS NULL OR w."clinicId" = ANY($2) OR w."assignedToId" = $3)
               ORDER BY w."dueAt" ASC NULLS LAST, w."createdAt" ASC
               LIMIT 60"#,
            &[org_id, clinic_ids, user_id],
        )
        .await?;

    for row in work_rows {
        let id: String = row.get(0);
        let priority_raw: String = row.get(1);
        let priority = match priority_raw.as_str() {
            "high" => "high",
            "low" => "low",
            _ => "medium",
        };
        let due_at = row
            .get::<_, Option<PrimitiveDateTime>>(4)
            .map(|dt| format_vietnam_datetime(dt.assume_utc()));
        let created_at = format_vietnam_datetime(row.get::<_, PrimitiveDateTime>(6).assume_utc());

        items.push(TaskInboxItemSummary {
            id: format!("work-{id}"),
            source_id: Some(id),
            kind: "notification",
            priority,
            title: row.get(2),
            detail: row
                .get::<_, Option<String>>(3)
                .unwrap_or_else(|| "Manual task".to_owned()),
            href: "/dashboard".to_owned(),
            due_at,
            patient_name: row.get(7),
            clinic_name: row.get(8),
            status: row.get(5),
            assigned_to_name: row.get(9),
            actionable: true,
            created_at: Some(created_at),
            channel: Some("IN_APP".to_owned()),
            action_url: Some("/dashboard".to_owned()),
        });
    }

    let crm_rows = db
        .query(
            r#"SELECT
                a."id",
                a."subject",
                a."type"::text,
                a."channel"::text,
                a."dueAt",
                p."fullName",
                l."name",
                c."name"
               FROM "CrmActivity" a
               LEFT JOIN "Patient" p ON p."id" = a."patientId"
               LEFT JOIN "CrmLead" l ON l."id" = a."leadId"
               LEFT JOIN "Clinic" c ON c."id" = a."clinicId"
               WHERE a."organizationId" = $1
                 AND a."completedAt" IS NULL
                 AND (a."clinicId" IS NULL OR a."clinicId" = ANY($2))
                 AND a."dueAt" <= $3
               ORDER BY a."dueAt" ASC
               LIMIT 20"#,
            &[org_id, clinic_ids, &tomorrow_p],
        )
        .await?;

    for row in crm_rows {
        let id: String = row.get(0);
        let act_type: String = row.get(2);
        let channel: Option<String> = row.get(3);
        let due_opt = row
            .get::<_, Option<PrimitiveDateTime>>(4)
            .map(PrimitiveDateTime::assume_utc);
        let priority = if due_opt.is_some_and(|dt| dt < now) {
            "high"
        } else {
            "medium"
        };
        let patient_name = row
            .get::<_, Option<String>>(5)
            .or_else(|| row.get::<_, Option<String>>(6));
        let detail = match channel {
            Some(ch) if !ch.is_empty() => format!("{act_type} {ch}"),
            _ => act_type,
        };

        items.push(TaskInboxItemSummary {
            id: format!("crm-{id}"),
            source_id: Some(id),
            kind: "crm",
            priority,
            title: row.get(1),
            detail,
            href: "/crm".to_owned(),
            due_at: due_opt.map(format_vietnam_datetime),
            patient_name,
            clinic_name: row.get(7),
            status: "OPEN".to_owned(),
            assigned_to_name: None,
            actionable: false,
            created_at: None,
            channel: None,
            action_url: Some("/crm".to_owned()),
        });
    }

    let invoice_rows = db
        .query(
            r#"SELECT
                i."id",
                i."invoiceNo",
                i."amount"::double precision,
                i."paidAmount"::double precision,
                i."dueDate",
                i."status"::text,
                p."fullName",
                c."name"
               FROM "Invoice" i
               JOIN "Patient" p ON p."id" = i."patientId"
               JOIN "Clinic" c ON c."id" = i."clinicId"
               WHERE i."organizationId" = $1
                 AND p."organizationId" = $1
                 AND i."clinicId" = ANY($2)
                 AND i."status" NOT IN ('PAID'::"InvoiceStatus", 'VOID'::"InvoiceStatus")
                 AND i."dueDate" < $3
               ORDER BY i."dueDate" ASC
               LIMIT 20"#,
            &[org_id, clinic_ids, &now_p],
        )
        .await?;

    for row in invoice_rows {
        let id: String = row.get(0);
        let invoice_no: String = row.get(1);
        let amount: f64 = row.get(2);
        let paid_amount: f64 = row.get(3);
        let due_date = row.get::<_, PrimitiveDateTime>(4).assume_utc();

        items.push(TaskInboxItemSummary {
            id: format!("billing-{id}"),
            source_id: Some(id),
            kind: "billing",
            priority: "high",
            title: format!("Overdue {invoice_no}"),
            detail: format_vnd((amount - paid_amount).max(0.0)),
            href: "/billing".to_owned(),
            due_at: Some(format_vietnam_date(due_date)),
            patient_name: Some(row.get(6)),
            clinic_name: Some(row.get(7)),
            status: row.get(5),
            assigned_to_name: None,
            actionable: false,
            created_at: None,
            channel: None,
            action_url: Some("/billing".to_owned()),
        });
    }

    let inventory_rows = db
        .query(
            r#"SELECT
                i."id",
                i."code",
                i."name",
                i."onHandQuantity"::double precision,
                i."minimumStock"::double precision,
                i."unit",
                c."name"
               FROM "InventoryItem" i
               LEFT JOIN "Clinic" c ON c."id" = i."clinicId"
               WHERE i."organizationId" = $1
                 AND i."active" = true
                 AND (i."clinicId" IS NULL OR i."clinicId" = ANY($2))
                 AND i."onHandQuantity" <= i."minimumStock"
               ORDER BY i."code" ASC
               LIMIT 20"#,
            &[org_id, clinic_ids],
        )
        .await?;

    for row in inventory_rows {
        let id: String = row.get(0);
        let code: String = row.get(1);
        let name: String = row.get(2);
        let on_hand: f64 = row.get(3);
        let min_stock: f64 = row.get(4);
        let unit: String = row.get(5);

        items.push(TaskInboxItemSummary {
            id: format!("inventory-{id}"),
            source_id: Some(id),
            kind: "inventory",
            priority: if on_hand <= 0.0 { "high" } else { "medium" },
            title: format!("Low stock: {code}"),
            detail: format!("{name}: {on_hand}/{min_stock} {unit}"),
            href: "/inventory".to_owned(),
            due_at: None,
            patient_name: None,
            clinic_name: row.get(6),
            status: "LOW_STOCK".to_owned(),
            assigned_to_name: None,
            actionable: false,
            created_at: None,
            channel: None,
            action_url: Some("/inventory".to_owned()),
        });
    }

    let leave_rows = db
        .query(
            r#"SELECT
                lr."id",
                lr."leaveType",
                lr."status"::text,
                lr."startsAt",
                lr."endsAt",
                u."fullName",
                c."name"
               FROM "LeaveRequest" lr
               JOIN "StaffProfile" sp ON sp."id" = lr."staffProfileId"
               JOIN "User" u ON u."id" = sp."userId"
               LEFT JOIN "Clinic" c ON c."id" = lr."clinicId"
               WHERE lr."organizationId" = $1
                 AND lr."status" = 'REQUESTED'::"LeaveStatus"
                 AND (lr."clinicId" IS NULL OR lr."clinicId" = ANY($2))
               ORDER BY lr."startsAt" ASC
               LIMIT 20"#,
            &[org_id, clinic_ids],
        )
        .await?;

    for row in leave_rows {
        let id: String = row.get(0);
        let leave_type: String = row.get(1);
        let starts_at = row.get::<_, PrimitiveDateTime>(3).assume_utc();
        let ends_at = row.get::<_, PrimitiveDateTime>(4).assume_utc();
        let staff_name: String = row.get(5);

        items.push(TaskInboxItemSummary {
            id: format!("leave-{id}"),
            source_id: Some(id),
            kind: "hr",
            priority: "medium",
            title: format!("Leave request: {staff_name}"),
            detail: format!(
                "{leave_type} {} - {}",
                format_vietnam_date(starts_at),
                format_vietnam_date(ends_at)
            ),
            href: "/staff".to_owned(),
            due_at: Some(format_vietnam_date(starts_at)),
            patient_name: None,
            clinic_name: row.get(6),
            status: row.get(2),
            assigned_to_name: None,
            actionable: false,
            created_at: None,
            channel: None,
            action_url: Some("/staff".to_owned()),
        });
    }

    let appt_rows = db
        .query(
            r#"SELECT
                a."id",
                a."reason",
                a."status"::text,
                a."startsAt",
                p."fullName",
                c."name"
               FROM "Appointment" a
               JOIN "Patient" p ON p."id" = a."patientId"
               JOIN "Clinic" c ON c."id" = a."clinicId"
               WHERE p."organizationId" = $1
                 AND c."organizationId" = $1
                 AND a."clinicId" = ANY($2)
                 AND a."status" = 'REQUESTED'::"AppointmentStatus"
                 AND a."startsAt" <= $3
               ORDER BY a."startsAt" ASC
               LIMIT 20"#,
            &[org_id, clinic_ids, &tomorrow_p],
        )
        .await?;

    for row in appt_rows {
        let id: String = row.get(0);
        let starts_at = row.get::<_, PrimitiveDateTime>(3).assume_utc();
        let patient_name: String = row.get(4);

        items.push(TaskInboxItemSummary {
            id: format!("schedule-{id}"),
            source_id: Some(id),
            kind: "schedule",
            priority: "medium",
            title: format!("Appointment request: {patient_name}"),
            detail: row.get(1),
            href: "/schedule".to_owned(),
            due_at: Some(format_vietnam_datetime(starts_at)),
            patient_name: Some(patient_name),
            clinic_name: Some(row.get(5)),
            status: row.get(2),
            assigned_to_name: None,
            actionable: false,
            created_at: None,
            channel: None,
            action_url: Some("/schedule".to_owned()),
        });
    }

    let learning_rows = db
        .query(
            r#"SELECT
                le."id",
                le."status"::text,
                le."assignedAt",
                lc."title",
                c."name"
               FROM "LearningEnrollment" le
               JOIN "LearningContent" lc ON lc."id" = le."contentId"
               LEFT JOIN "Clinic" c ON c."id" = le."clinicId"
               WHERE le."organizationId" = $1
                 AND le."userId" = $2
                 AND le."status" IN (
                     'ASSIGNED'::"LearningEnrollmentStatus",
                     'IN_PROGRESS'::"LearningEnrollmentStatus"
                 )
               ORDER BY le."assignedAt" ASC
               LIMIT 20"#,
            &[org_id, user_id],
        )
        .await?;

    for row in learning_rows {
        let id: String = row.get(0);
        let assigned_at = row.get::<_, PrimitiveDateTime>(2).assume_utc();

        items.push(TaskInboxItemSummary {
            id: format!("learning-{id}"),
            source_id: Some(id),
            kind: "learning",
            priority: "low",
            title: row.get(3),
            detail: "Learning assignment".to_owned(),
            href: "/learning".to_owned(),
            due_at: Some(format_vietnam_date(assigned_at)),
            patient_name: None,
            clinic_name: row.get(4),
            status: row.get(1),
            assigned_to_name: None,
            actionable: false,
            created_at: None,
            channel: None,
            action_url: Some("/learning".to_owned()),
        });
    }

    let excluded_templates: Vec<String> = CREDENTIAL_TEMPLATE_KEYS
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let notification_rows = db
        .query(
            r#"SELECT
                n."id",
                n."subject",
                n."templateKey",
                n."body",
                n."status"::text,
                n."channel"::text,
                n."scheduledAt",
                n."createdAt",
                n."metadata",
                p."fullName",
                c."name"
               FROM "Notification" n
               LEFT JOIN "Patient" p ON p."id" = n."patientId"
               LEFT JOIN "Clinic" c ON c."id" = n."clinicId"
               WHERE n."organizationId" = $1
                 AND (n."templateKey" IS NULL OR NOT (n."templateKey" = ANY($4)))
                 AND (
                     n."userId" = $2
                     OR (n."userId" IS NULL AND n."clinicId" = ANY($3))
                     OR (n."userId" IS NULL AND n."clinicId" IS NULL)
                 )
                 AND (
                     n."status" IN (
                         'DRAFT'::"NotificationStatus",
                         'SCHEDULED'::"NotificationStatus",
                         'FAILED'::"NotificationStatus"
                     )
                     OR (n."channel" = 'IN_APP'::"NotificationChannel" AND n."status" = 'SENT'::"NotificationStatus")
                 )
               ORDER BY n."createdAt" DESC
               LIMIT 30"#,
            &[org_id, user_id, clinic_ids, &excluded_templates],
        )
        .await?;

    for row in notification_rows {
        let id: String = row.get(0);
        let subject: Option<String> = row.get(1);
        let template_key: Option<String> = row.get(2);
        let body: String = row.get(3);
        let status: String = row.get(4);
        let channel: String = row.get(5);
        let scheduled_at = row
            .get::<_, Option<PrimitiveDateTime>>(6)
            .map(|dt| format_vietnam_datetime(dt.assume_utc()));
        let created_at = format_vietnam_datetime(row.get::<_, PrimitiveDateTime>(7).assume_utc());
        let metadata: Option<Value> = row.get(8);

        let action_url = metadata_action_url(metadata.as_ref());
        let priority = if status == "FAILED" {
            "high"
        } else {
            metadata_priority(metadata.as_ref())
        };
        let href = action_url.clone().unwrap_or_else(|| {
            if template_key.as_deref() == Some("PAYMENT_PLAN") {
                "/billing".to_owned()
            } else {
                "/dashboard".to_owned()
            }
        });
        let title = subject
            .or(template_key)
            .unwrap_or_else(|| "Notification".to_owned());

        items.push(TaskInboxItemSummary {
            id: format!("notification-{id}"),
            source_id: Some(id),
            kind: "notification",
            priority,
            title,
            detail: body,
            href,
            due_at: scheduled_at,
            patient_name: row.get(9),
            clinic_name: row.get(10),
            status,
            assigned_to_name: None,
            actionable: action_url.is_some(),
            created_at: Some(created_at),
            channel: Some(channel),
            action_url,
        });
    }

    items.sort_by_key(|item| priority_rank(item.priority));
    items.truncate(60);

    let chain_rows = db
        .query(
            r#"SELECT ch."id", ch."name"
               FROM "Chain" ch
               WHERE ch."organizationId" = $1
                 AND ch."active" = true
                 AND EXISTS (
                     SELECT 1 FROM "Clinic" c
                     WHERE c."chainId" = ch."id"
                       AND c."id" = ANY($2)
                 )
               ORDER BY ch."name" ASC"#,
            &[org_id, clinic_ids],
        )
        .await?;
    let chains: Vec<TaskInboxOption> = chain_rows
        .into_iter()
        .map(|row| TaskInboxOption {
            id: row.get(0),
            name: row.get(1),
        })
        .collect();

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
    let clinics: Vec<TaskInboxOption> = clinic_rows
        .into_iter()
        .map(|row| TaskInboxOption {
            id: row.get(0),
            name: row.get(1),
        })
        .collect();

    let patient_rows = db
        .query(
            r#"SELECT "id", "fullName", "phone", "clinicId"
               FROM "Patient"
               WHERE "organizationId" = $1
                 AND "clinicId" = ANY($2)
               ORDER BY "fullName" ASC
               LIMIT 400"#,
            &[org_id, clinic_ids],
        )
        .await?;
    let patients: Vec<TaskInboxPatientOption> = patient_rows
        .into_iter()
        .map(|row| TaskInboxPatientOption {
            id: row.get(0),
            name: row.get(1),
            phone: row.get(2),
            clinic_id: row.get(3),
        })
        .collect();

    let user_rows = db
        .query(
            r#"SELECT
                u."id",
                u."fullName",
                u."role"::text,
                COALESCE(
                    ARRAY(
                        SELECT uc."clinicId"
                        FROM "UserClinic" uc
                        WHERE uc."userId" = u."id"
                        ORDER BY uc."clinicId" ASC
                    ),
                    ARRAY[]::text[]
                )
               FROM "User" u
               WHERE u."organizationId" = $1
                 AND u."active" = true
                 AND u."role" <> 'PATIENT'::"UserRole"
               ORDER BY u."fullName" ASC"#,
            &[org_id],
        )
        .await?;
    let users: Vec<TaskInboxUserOption> = user_rows
        .into_iter()
        .map(|row| TaskInboxUserOption {
            id: row.get(0),
            full_name: row.get(1),
            role: row.get(2),
            clinic_ids: row.get(3),
        })
        .collect();

    let can_mutate = has_any_role(auth.session.role_context(), MUTABLE_TASK_ROLES);

    Ok(Json(TaskInboxWorkspace {
        source: "database",
        can_mutate,
        message: None,
        generated_at: format_vietnam_datetime(now),
        chains,
        clinics,
        patients,
        users,
        items,
    }))
}

fn vietnam_day_and_month_bounds(
    now_utc: OffsetDateTime,
) -> (OffsetDateTime, OffsetDateTime, OffsetDateTime) {
    let vn = now_utc.to_offset(offset!(+7));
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

fn format_vietnam_time(dt: OffsetDateTime) -> String {
    let vn = dt.to_offset(offset!(+7));
    format!("{:02}:{:02}", vn.hour(), vn.minute())
}

fn format_vietnam_date(dt: OffsetDateTime) -> String {
    let vn = dt.to_offset(offset!(+7));
    format!(
        "{}/{}/{:02}",
        vn.day(),
        u8::from(vn.month()),
        vn.year() % 100
    )
}

fn format_vietnam_datetime(dt: OffsetDateTime) -> String {
    let vn = dt.to_offset(offset!(+7));
    format!(
        "{:02}:{:02} {}/{}/{:02}",
        vn.hour(),
        vn.minute(),
        vn.day(),
        u8::from(vn.month()),
        vn.year() % 100
    )
}

fn metadata_action_url(metadata: Option<&Value>) -> Option<String> {
    let value = metadata?.get("actionUrl")?.as_str()?;
    if value.starts_with('/') {
        Some(value.to_owned())
    } else {
        None
    }
}

fn metadata_priority(metadata: Option<&Value>) -> &'static str {
    match metadata
        .and_then(|m| m.get("priority"))
        .and_then(Value::as_str)
    {
        Some("high") => "high",
        Some("medium") => "medium",
        _ => "low",
    }
}

fn priority_rank(priority: &str) -> u8 {
    match priority {
        "high" => 0,
        "medium" => 1,
        "low" => 2,
        _ => 3,
    }
}
