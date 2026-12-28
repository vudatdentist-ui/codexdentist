use crate::AppState;
use crate::dates::{vietnam_date_short, vietnam_datetime_short};
use crate::db::to_utc_primitive;
use crate::error::ApiResult;
use crate::money::format_vnd;
use crate::notification_delivery::CREDENTIAL_TEMPLATE_KEYS;
use crate::permissions::{MUTABLE_TASK_ROLES, has_any_role};
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use serde::Serialize;
use serde_json::Value;
use time::{Duration, OffsetDateTime, PrimitiveDateTime};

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
    pub patient_code: Option<String>,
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
    let scope = Scope {
        db: &db,
        org_id,
        clinic_ids,
        user_id,
        now,
        now_p,
        tomorrow_p,
    };
    items.extend(work_items(&scope).await?);
    items.extend(crm_follow_ups(&scope).await?);
    items.extend(unpaid_invoices(&scope).await?);
    items.extend(low_stock(&scope).await?);
    items.extend(leave_to_decide(&scope).await?);
    items.extend(upcoming_appointments(&scope).await?);
    items.extend(learning_to_finish(&scope).await?);
    items.extend(notifications_to_send(&scope).await?);

    items.sort_by_key(|item| priority_rank(item.priority));
    items.truncate(60);
    let chains = load_chains(&scope).await?;
    let clinics = load_clinics(&scope).await?;
    let patients = load_patients(&scope).await?;
    let users = load_users(&scope).await?;

    let can_mutate = has_any_role(auth.session.role_context(), MUTABLE_TASK_ROLES);

    Ok(Json(TaskInboxWorkspace {
        source: "database",
        can_mutate,
        message: None,
        generated_at: vietnam_datetime_short(now),
        chains,
        clinics,
        patients,
        users,
        items,
    }))
}

/// Whose tasks the inbox shows, and as of when.
struct Scope<'a> {
    db: &'a deadpool_postgres::Client,
    org_id: &'a String,
    clinic_ids: &'a Vec<String>,
    user_id: &'a String,
    now: OffsetDateTime,
    now_p: PrimitiveDateTime,
    tomorrow_p: PrimitiveDateTime,
}

async fn work_items(scope: &Scope<'_>) -> ApiResult<Vec<TaskInboxItemSummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        user_id,
        ..
    } = *scope;
    let mut items = Vec::new();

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
            .map(|dt| vietnam_datetime_short(dt.assume_utc()));
        let created_at = vietnam_datetime_short(row.get::<_, PrimitiveDateTime>(6).assume_utc());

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
    Ok(items)
}

async fn crm_follow_ups(scope: &Scope<'_>) -> ApiResult<Vec<TaskInboxItemSummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        now,
        tomorrow_p,
        ..
    } = *scope;
    let mut items = Vec::new();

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
            due_at: due_opt.map(vietnam_datetime_short),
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
    Ok(items)
}

async fn unpaid_invoices(scope: &Scope<'_>) -> ApiResult<Vec<TaskInboxItemSummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        now_p,
        ..
    } = *scope;
    let mut items = Vec::new();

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
            due_at: Some(vietnam_date_short(due_date)),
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
    Ok(items)
}

async fn low_stock(scope: &Scope<'_>) -> ApiResult<Vec<TaskInboxItemSummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        ..
    } = *scope;
    let mut items = Vec::new();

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
    Ok(items)
}

async fn leave_to_decide(scope: &Scope<'_>) -> ApiResult<Vec<TaskInboxItemSummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        ..
    } = *scope;
    let mut items = Vec::new();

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
                vietnam_date_short(starts_at),
                vietnam_date_short(ends_at)
            ),
            href: "/staff".to_owned(),
            due_at: Some(vietnam_date_short(starts_at)),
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
    Ok(items)
}

async fn upcoming_appointments(scope: &Scope<'_>) -> ApiResult<Vec<TaskInboxItemSummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        tomorrow_p,
        ..
    } = *scope;
    let mut items = Vec::new();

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
            due_at: Some(vietnam_datetime_short(starts_at)),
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
    Ok(items)
}

async fn learning_to_finish(scope: &Scope<'_>) -> ApiResult<Vec<TaskInboxItemSummary>> {
    let Scope {
        db,
        org_id,
        user_id,
        ..
    } = *scope;
    let mut items = Vec::new();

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
            due_at: Some(vietnam_date_short(assigned_at)),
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
    Ok(items)
}

async fn notifications_to_send(scope: &Scope<'_>) -> ApiResult<Vec<TaskInboxItemSummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        user_id,
        ..
    } = *scope;
    let mut items = Vec::new();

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
            .map(|dt| vietnam_datetime_short(dt.assume_utc()));
        let created_at = vietnam_datetime_short(row.get::<_, PrimitiveDateTime>(7).assume_utc());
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
    Ok(items)
}

async fn load_chains(scope: &Scope<'_>) -> ApiResult<Vec<TaskInboxOption>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        ..
    } = *scope;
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
    Ok(chain_rows
        .into_iter()
        .map(|row| TaskInboxOption {
            id: row.get(0),
            name: row.get(1),
        })
        .collect())
}

async fn load_clinics(scope: &Scope<'_>) -> ApiResult<Vec<TaskInboxOption>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        ..
    } = *scope;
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
    Ok(clinic_rows
        .into_iter()
        .map(|row| TaskInboxOption {
            id: row.get(0),
            name: row.get(1),
        })
        .collect())
}

async fn load_patients(scope: &Scope<'_>) -> ApiResult<Vec<TaskInboxPatientOption>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        ..
    } = *scope;
    let patient_rows = db
        .query(
            r#"SELECT "id", "fullName", "phone", "clinicId", "patientCode"
               FROM "Patient"
               WHERE "organizationId" = $1
                 AND "clinicId" = ANY($2)
               ORDER BY "fullName" ASC
               LIMIT 400"#,
            &[org_id, clinic_ids],
        )
        .await?;
    Ok(patient_rows
        .into_iter()
        .map(|row| TaskInboxPatientOption {
            id: row.get(0),
            patient_code: row.get(4),
            name: row.get(1),
            phone: row.get(2),
            clinic_id: row.get(3),
        })
        .collect())
}

async fn load_users(scope: &Scope<'_>) -> ApiResult<Vec<TaskInboxUserOption>> {
    let Scope { db, org_id, .. } = *scope;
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
    Ok(user_rows
        .into_iter()
        .map(|row| TaskInboxUserOption {
            id: row.get(0),
            full_name: row.get(1),
            role: row.get(2),
            clinic_ids: row.get(3),
        })
        .collect())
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
