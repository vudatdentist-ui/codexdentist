use super::invoices::next_document_no;
use crate::AppState;
use crate::dates::{VIETNAM, end_of_day_or, iso_utc};
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, to_utc_primitive,
    write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{MAX_DESCRIPTION_LEN, MAX_ID_LEN, optional_text, required_text};
use crate::money::{MoneyInput, cents_to_f64, parse_money_cents};
use crate::permissions::{ActionKey, ViewKey};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::{Duration, OffsetDateTime};
use tokio_postgres::IsolationLevel;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatePaymentPlanReminderRequest {
    pub patient_id: String,
    pub amount: MoneyInput,
    pub scheduled_at: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatePaymentPlanReminderResponse {
    pub ok: bool,
    pub notification_id: String,
    pub patient_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatePaymentPlanRequest {
    pub patient_id: String,
    pub amount: MoneyInput,
    pub installment_count: i32,
    pub interval_days: Option<i32>,
    pub first_due_at: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatePaymentPlanResponse {
    pub ok: bool,
    pub payment_plan_id: String,
    pub plan_no: String,
    pub patient_id: String,
    pub installment_count: i32,
    pub total_amount: f64,
}

pub async fn create_payment_plan_reminder(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreatePaymentPlanReminderRequest>,
) -> ApiResult<(StatusCode, Json<CreatePaymentPlanReminderResponse>)> {
    auth.require_view(ViewKey::Billing)?;
    auth.require_action(ActionKey::BillingInvoiceCreate)?;

    let patient_id = required_text(&payload.patient_id, MAX_ID_LEN, "Patient ID is required.")?;
    let amount_cents = parse_money_cents(&payload.amount)?;
    if amount_cents <= 0 {
        return Err(ApiError::BadRequest("Reminder amount must be positive."));
    }
    let now_utc = OffsetDateTime::now_utc();
    let scheduled_at_utc = end_of_day_or(
        payload.scheduled_at.as_deref(),
        now_utc,
        "Invalid date value.",
    )?;
    let note = optional_text(
        payload.note.as_deref(),
        MAX_DESCRIPTION_LEN,
        "Note is too long.",
    )?;

    let org_id = &auth.session.organization_id;
    let accessible_clinics = &auth.accessible_clinic_ids;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(now_utc);
    let scheduled_at = to_utc_primitive(scheduled_at_utc);

    let mut db = state.pool.get().await?;
    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::ReadCommitted)
        .start()
        .await?;

    lock_resources_ordered(&tx, &[("patient", patient_id.as_str())]).await?;

    let patient = tx
        .query_opt(
            r#"SELECT "clinicId", "fullName", "phone", "email"
               FROM "Patient"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)
               FOR SHARE"#,
            &[&patient_id, org_id, accessible_clinics],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let clinic_id: String = patient.get(0);
    let full_name: String = patient.get(1);
    let phone: Option<String> = patient.get(2);
    let email: Option<String> = patient.get(3);
    let recipient = phone.or(email).unwrap_or_else(|| full_name.clone());

    let subject = "Nhắc thanh toán".to_owned();
    let default_body = format!(
        "Xin chào {}, khoản cần thanh toán {} đến hạn vào {}.",
        full_name,
        format_vnd_notification(amount_cents),
        format_vietnam_short_date(scheduled_at_utc)
    );
    let body = note.clone().unwrap_or(default_body);
    let notification_id = generate_id("ntf_")?;
    let metadata = json!({
        "amount": cents_to_f64(amount_cents),
        "note": note,
    });

    tx.execute(
        r#"INSERT INTO "Notification" (
               "id", "organizationId", "clinicId", "patientId", "channel", "status",
               "templateKey", "recipient", "subject", "body", "scheduledAt", "metadata",
               "createdAt", "updatedAt"
           )
           VALUES (
               $1, $2, $3, $4, 'IN_APP'::"NotificationChannel", 'SCHEDULED'::"NotificationStatus",
               'PAYMENT_REMINDER', $5, $6, $7, $8, $9, $10, $10
           )"#,
        &[
            &notification_id,
            org_id,
            &clinic_id,
            &patient_id,
            &recipient,
            &subject,
            &body,
            &scheduled_at,
            &metadata,
            &now,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: database_actor_id(&auth.session.user_id),
            action: "billing.payment_plan_reminder_created",
            entity_type: "Notification",
            entity_id: Some(&notification_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "patientId": patient_id,
                "amount": cents_to_f64(amount_cents),
                "scheduledAt": iso_utc(scheduled_at_utc),
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(CreatePaymentPlanReminderResponse {
            ok: true,
            notification_id,
            patient_id,
        }),
    ))
}

pub async fn create_payment_plan(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreatePaymentPlanRequest>,
) -> ApiResult<(StatusCode, Json<CreatePaymentPlanResponse>)> {
    auth.require_view(ViewKey::Billing)?;
    auth.require_action(ActionKey::BillingInvoiceCreate)?;

    let patient_id = required_text(&payload.patient_id, MAX_ID_LEN, "Patient ID is required.")?;
    let total_amount_cents = parse_money_cents(&payload.amount)?;
    if total_amount_cents <= 0 {
        return Err(ApiError::BadRequest(
            "Payment plan total amount must be positive.",
        ));
    }
    if !(1..=24).contains(&payload.installment_count) {
        return Err(ApiError::BadRequest(
            "Installment count must be between 1 and 24.",
        ));
    }
    let interval_days = payload.interval_days.unwrap_or(30);
    if !(1..=3650).contains(&interval_days) {
        return Err(ApiError::BadRequest(
            "Interval days must be between 1 and 3650.",
        ));
    }
    let now_utc = OffsetDateTime::now_utc();
    let first_due_utc = end_of_day_or(
        payload.first_due_at.as_deref(),
        now_utc,
        "Invalid date value.",
    )?;
    let note = optional_text(
        payload.note.as_deref(),
        MAX_DESCRIPTION_LEN,
        "Note is too long.",
    )?;

    let org_id = &auth.session.organization_id;
    let accessible_clinics = &auth.accessible_clinic_ids;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(now_utc);

    let mut db = state.pool.get().await?;
    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::Serializable)
        .start()
        .await?;

    lock_resources_ordered(&tx, &[("patient", patient_id.as_str())]).await?;

    let patient = tx
        .query_opt(
            r#"SELECT "clinicId", "fullName", "phone", "email"
               FROM "Patient"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)
               FOR SHARE"#,
            &[&patient_id, org_id, accessible_clinics],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let clinic_id: String = patient.get(0);
    let full_name: String = patient.get(1);
    let phone: Option<String> = patient.get(2);
    let email: Option<String> = patient.get(3);
    let recipient = phone.or(email).unwrap_or_else(|| full_name.clone());

    let plan_no = next_document_no(&tx, org_id, "PP", now).await?;
    let plan_id = generate_id("pp_")?;
    let actor_id = database_actor_id(&auth.session.user_id);

    tx.execute(
        r#"INSERT INTO "PaymentPlan" (
               "id", "organizationId", "clinicId", "patientId", "createdById",
               "planNo", "status", "totalAmount", "note", "createdAt", "updatedAt"
           )
           VALUES (
               $1, $2, $3, $4, $5,
               $6, 'ACTIVE', $7::bigint / 100.0, $8, $9, $9
           )"#,
        &[
            &plan_id,
            org_id,
            &clinic_id,
            &patient_id,
            &actor_id,
            &plan_no,
            &total_amount_cents,
            &note,
            &now,
        ],
    )
    .await?;

    let installments_cents =
        split_installments_cents(total_amount_cents, payload.installment_count);
    for (idx, inst_cents) in installments_cents.iter().enumerate() {
        let sequence = i32::try_from(idx + 1)
            .map_err(|err| ApiError::from_internal("installment_seq", err))?;
        let offset_days = i64::from(sequence - 1) * i64::from(interval_days);
        let due_utc = first_due_utc + Duration::days(offset_days);
        let due_primitive = to_utc_primitive(due_utc);

        let subject = format!("Nhắc thanh toán {sequence}/{}", payload.installment_count);
        let default_body = format!(
            "Xin chào {}, khoản cần thanh toán {} đến hạn vào {}.",
            full_name,
            format_vnd_notification(*inst_cents),
            format_vietnam_short_date(due_utc)
        );
        let body = note.clone().unwrap_or(default_body);
        let notification_id = generate_id("ntf_")?;
        let inst_id = generate_id("ppi_")?;
        let notif_meta = json!({
            "amount": cents_to_f64(*inst_cents),
            "planNo": plan_no,
            "sequence": sequence,
        });

        tx.execute(
            r#"INSERT INTO "Notification" (
                   "id", "organizationId", "clinicId", "patientId", "channel", "status",
                   "templateKey", "recipient", "subject", "body", "scheduledAt", "metadata",
                   "createdAt", "updatedAt"
               )
               VALUES (
                   $1, $2, $3, $4, 'IN_APP'::"NotificationChannel", 'SCHEDULED'::"NotificationStatus",
                   'PAYMENT_REMINDER', $5, $6, $7, $8, $9, $10, $10
               )"#,
            &[
                &notification_id,
                org_id,
                &clinic_id,
                &patient_id,
                &recipient,
                &subject,
                &body,
                &due_primitive,
                &notif_meta,
                &now,
            ],
        )
        .await?;

        tx.execute(
            r#"INSERT INTO "PaymentPlanInstallment" (
                   "id", "paymentPlanId", "sequence", "amount", "dueAt",
                   "status", "notificationId", "createdAt", "updatedAt"
               )
               VALUES (
                   $1, $2, $3, $4::bigint / 100.0, $5,
                   'SCHEDULED', $6, $7, $7
               )"#,
            &[
                &inst_id,
                &plan_id,
                &sequence,
                inst_cents,
                &due_primitive,
                &notification_id,
                &now,
            ],
        )
        .await?;
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "billing.payment_plan_created",
            entity_type: "PaymentPlan",
            entity_id: Some(&plan_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "patientId": patient_id,
                "planNo": plan_no,
                "totalAmount": cents_to_f64(total_amount_cents),
                "installmentCount": payload.installment_count,
                "intervalDays": interval_days,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(CreatePaymentPlanResponse {
            ok: true,
            payment_plan_id: plan_id,
            plan_no,
            patient_id,
            installment_count: payload.installment_count,
            total_amount: cents_to_f64(total_amount_cents),
        }),
    ))
}

fn split_installments_cents(total_cents: i64, count: i32) -> Vec<i64> {
    let count_i64 = i64::from(count.max(1));
    let base_cents = if total_cents >= count_i64 * 100 {
        (total_cents / 100 / count_i64) * 100
    } else {
        total_cents / count_i64
    };
    let remainder = total_cents - base_cents * count_i64;
    let count_usize = usize::try_from(count.max(1)).unwrap_or(1);
    let mut out = vec![base_cents; count_usize];
    if let Some(last) = out.last_mut() {
        *last += remainder;
    }
    out
}

fn format_vnd_notification(cents: i64) -> String {
    let whole = cents / 100;
    let digits = whole.abs().to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    let len = digits.len();
    for (idx, ch) in digits.chars().enumerate() {
        if idx > 0 && (len - idx).is_multiple_of(3) {
            grouped.push('.');
        }
        grouped.push(ch);
    }
    if cents < 0 {
        format!("-{grouped} ₫")
    } else {
        format!("{grouped} ₫")
    }
}

fn format_vietnam_short_date(dt: OffsetDateTime) -> String {
    let local = dt.to_offset(VIETNAM);
    format!(
        "{}/{}/{}",
        local.day(),
        u8::from(local.month()),
        local.year()
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn split_installments_always_sums_to_total_cents() {
        let parts = split_installments_cents(100_000_000, 3);
        assert_eq!(parts.len(), 3);
        assert_eq!(parts.iter().sum::<i64>(), 100_000_000);
        assert_eq!(parts, vec![33_333_300, 33_333_300, 33_333_400]);

        let tiny = split_installments_cents(5, 3);
        assert_eq!(tiny.iter().sum::<i64>(), 5);
    }
}
