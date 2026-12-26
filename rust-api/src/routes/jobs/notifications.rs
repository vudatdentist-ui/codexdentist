use super::access::{parse_optional_json, verify_job_secret};
use crate::AppState;
use crate::db::{AuditLogEntry, to_utc_primitive, write_audit_log};
use crate::error::{ApiError, ApiResult};
use crate::notification_delivery::{
    AWAITING_RECONCILIATION, CREDENTIAL_TEMPLATE_KEYS, DeliveryOutcome, OutboundNotification,
    deliver, reconcile_owned_mail, record_outcome,
};
use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::HeaderMap;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashSet;
use time::{Duration, OffsetDateTime, PrimitiveDateTime};

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationsJobRequest {
    #[serde(default)]
    pub reminders_only: bool,
    pub limit: Option<i64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationDeliveryResult {
    pub id: String,
    pub channel: String,
    pub recipient: String,
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationsJobResponse {
    pub mode: String,
    pub processed: usize,
    pub generated: usize,
    pub sent: usize,
    pub failed: usize,
    pub skipped: usize,
    pub results: Vec<NotificationDeliveryResult>,
}

/// POST /api/v1/jobs/notifications
pub async fn run_notifications_job(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<NotificationsJobResponse>> {
    verify_job_secret(&headers)?;

    let req = parse_optional_json::<NotificationsJobRequest>(&body)?;
    let max_batch = notification_batch_limit();
    let limit = req
        .limit
        .map(|l| l.clamp(1, max_batch))
        .unwrap_or(max_batch);
    let mode = notification_delivery_mode(state.config.is_production)?;
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let generated = if req.reminders_only && mode == "owned-mail" {
        generate_appointment_reminders(&state, now_p, limit).await?
    } else {
        0
    };

    // Settle earlier uncertain sends before claiming new work.
    if mode == "owned-mail" {
        reconcile_owned_mail(&state, limit).await?;
    }

    let due_rows = state
        .pool
        .get()
        .await?
        .query(
            r#"SELECT
                 n."id",
                 n."organizationId",
                 n."channel"::text,
                 n."recipient",
                 n."templateKey",
                 n."subject",
                 n."body",
                 n."createdAt",
                 n."scheduledAt",
                 o."isDemo",
                 n."clinicId",
                 n."patientId",
                 n."userId",
                 n."campaignId",
                 n."metadata"
               FROM "Notification" n
               JOIN "Organization" o ON o."id" = n."organizationId"
               WHERE n."status" IN (
                   'DRAFT'::"NotificationStatus",
                   'SCHEDULED'::"NotificationStatus"
                 )
                 AND CASE WHEN $3 THEN
                     n."templateKey"='APPOINTMENT_REMINDER' AND n.channel='EMAIL'
                     AND n.status='SCHEDULED' AND n.metadata->>'source'='confirmed-24h-v1'
                     AND n."scheduledAt" > $1::timestamp - interval '1 hour'
                   ELSE n."templateKey" IS DISTINCT FROM 'APPOINTMENT_REMINDER' END
                 AND (n."templateKey" IS NULL OR n."templateKey" <> ALL($4))
                 AND (n."scheduledAt" IS NULL OR n."scheduledAt" <= $1)
               ORDER BY n."scheduledAt" ASC NULLS FIRST, n."createdAt" ASC
               LIMIT $2"#,
            &[
                &now_p,
                &limit,
                &req.reminders_only,
                &CREDENTIAL_TEMPLATE_KEYS,
            ],
        )
        .await?;

    let mut affected_org_ids: Vec<String> = Vec::new();
    let mut seen_orgs: HashSet<String> = HashSet::new();

    if mode == "disabled" {
        let mut results = Vec::with_capacity(due_rows.len());
        for row in due_rows {
            let org_id: String = row.get(1);
            if seen_orgs.insert(org_id.clone()) {
                affected_org_ids.push(org_id);
            }
            results.push(NotificationDeliveryResult {
                id: row.get(0),
                channel: row.get(2),
                recipient: row.get(3),
                status: "skipped",
                reason: Some("Notification delivery is disabled.".to_owned()),
            });
        }
        write_notification_batch_audits(&state, &affected_org_ids, 0, 0, 0, results.len(), &mode)
            .await?;

        return Ok(Json(NotificationsJobResponse {
            mode,
            processed: 0,
            generated,
            sent: 0,
            failed: 0,
            skipped: results.len(),
            results,
        }));
    }

    let mut results = Vec::with_capacity(due_rows.len());
    let mut sent = 0usize;
    let mut failed = 0usize;
    let mut skipped = 0usize;
    let mut resend_sent = false;

    for row in due_rows {
        let id: String = row.get(0);
        let org_id: String = row.get(1);
        let channel: String = row.get(2);
        let recipient: String = row.get(3);
        let template_key: Option<String> = row.get(4);
        let subject: Option<String> = row.get(5);
        let body_text: String = row.get(6);
        let created_at: PrimitiveDateTime = row.get(7);
        let scheduled_at: Option<PrimitiveDateTime> = row.get(8);
        let is_demo: bool = row.get(9);
        let metadata: Option<serde_json::Value> = row.get(14);

        if seen_orgs.insert(org_id.clone()) {
            affected_org_ids.push(org_id.clone());
        }

        let claim_now = to_utc_primitive(OffsetDateTime::now_utc());
        // Never hold a pooled connection while waiting on the mail provider.
        let db = state.pool.get().await?;
        let claimed = db
            .execute(
                r#"UPDATE "Notification" n
                   SET "status" = 'PROCESSING'::"NotificationStatus",
                       "updatedAt" = $1
                   WHERE "id" = $2
                     AND "status" IN (
                       'DRAFT'::"NotificationStatus",
                       'SCHEDULED'::"NotificationStatus"
                     )
                     AND ("scheduledAt" IS NULL OR "scheduledAt" <= $1)
                     AND (NOT $3 OR EXISTS (
                        SELECT 1 FROM "Appointment" a
                        JOIN "Patient" p ON p.id=a."patientId"
                        JOIN "Clinic" c ON c.id=a."clinicId" AND c."organizationId"=p."organizationId"
                        JOIN "Organization" o ON o.id=p."organizationId"
                        WHERE a.id=n.metadata->>'appointmentId' AND a.status='CONFIRMED'
                          AND a."clinicId"=n."clinicId" AND p."clinicId"=c.id AND c.active
                          AND p.id=n."patientId" AND p."organizationId"=n."organizationId"
                          AND p.email=n.recipient AND p."reminderEmail"=p.email AND NOT o."isDemo"
                          AND (o."trialEndsAt" IS NULL OR o."trialEndsAt">$1)
                          AND to_char(a."startsAt",'YYYYMMDDHH24MISSMS')=n.metadata->>'occurrence'
                          AND a."startsAt">$1 AND n.channel='EMAIL' AND n.status='SCHEDULED'
                          AND n."templateKey"='APPOINTMENT_REMINDER' AND n.metadata->>'source'='confirmed-24h-v1'
                          AND n.recipient=$4 AND n.body=$5 AND n.subject=$6
                     ))"#,
                &[&claim_now, &id,&req.reminders_only,&recipient,&body_text,&subject],
            )
            .await?;

        if claimed != 1 {
            skipped += 1;
            results.push(NotificationDeliveryResult {
                id,
                channel,
                recipient,
                status: "skipped",
                reason: Some("Notification is not due or has already been claimed.".to_owned()),
            });
            continue;
        }

        if is_demo && channel != "IN_APP" {
            let reason = "External delivery is disabled for demo workspaces.";
            db.execute(
                r#"UPDATE "Notification"
                   SET "status" = 'CANCELLED'::"NotificationStatus",
                       "failedReason" = $1,
                       "updatedAt" = $2
                   WHERE "id" = $3"#,
                &[&reason, &claim_now, &id],
            )
            .await?;
            skipped += 1;
            results.push(NotificationDeliveryResult {
                id,
                channel,
                recipient,
                status: "skipped",
                reason: Some(reason.to_owned()),
            });
            continue;
        }
        drop(db);

        let expires_at = scheduled_at.unwrap_or(created_at)
            + Duration::hours(if req.reminders_only { 1 } else { 24 });
        if mode == "resend" && channel == "EMAIL" {
            // Resend accepts two requests per second by default.
            if resend_sent {
                tokio::time::sleep(std::time::Duration::from_millis(600)).await;
            }
            resend_sent = true;
        }
        let outcome = deliver(
            &mode,
            &OutboundNotification {
                id: &id,
                organization_id: &org_id,
                clinic_id: row.get(10),
                patient_id: row.get(11),
                user_id: row.get(12),
                campaign_id: row.get(13),
                channel: &channel,
                recipient: &recipient,
                subject: subject.as_deref(),
                body: &body_text,
                template_key: template_key.as_deref(),
                metadata: metadata.as_ref(),
                expires_at,
            },
            state.config.is_production,
        )
        .await;
        record_outcome(&state, &id, &outcome).await?;
        let (status, reason) = match outcome {
            DeliveryOutcome::Sent => {
                sent += 1;
                ("sent", None)
            }
            DeliveryOutcome::Pending => {
                skipped += 1;
                ("skipped", Some(AWAITING_RECONCILIATION.to_owned()))
            }
            DeliveryOutcome::Failed(reason) => {
                failed += 1;
                ("failed", Some(reason))
            }
        };
        results.push(NotificationDeliveryResult {
            id,
            channel,
            recipient,
            status,
            reason,
        });
    }

    let processed = results.len();
    write_notification_batch_audits(
        &state,
        &affected_org_ids,
        processed,
        sent,
        failed,
        skipped,
        &mode,
    )
    .await?;

    Ok(Json(NotificationsJobResponse {
        mode,
        processed,
        generated,
        sent,
        failed,
        skipped,
        results,
    }))
}

async fn generate_appointment_reminders(
    state: &AppState,
    now: PrimitiveDateTime,
    limit: i64,
) -> ApiResult<usize> {
    let db = state.pool.get().await?;
    let count=db.execute(r#"WITH eligible AS (
        SELECT a.id, a."startsAt", a."clinicId", p."organizationId", p.id AS patient, p.email,
               to_char(a."startsAt",'YYYYMMDDHH24MISSMS') AS occurrence
        FROM "Appointment" a
        JOIN "Patient" p ON p.id=a."patientId" AND p."clinicId"=a."clinicId"
        JOIN "Clinic" c ON c.id=a."clinicId" AND c."organizationId"=p."organizationId"
        JOIN "Organization" o ON o.id=p."organizationId"
        WHERE a.status='CONFIRMED' AND c.active AND NOT o."isDemo"
          AND (o."trialEndsAt" IS NULL OR o."trialEndsAt">$1::timestamp)
          AND a."startsAt" > $1::timestamp + interval '23 hours'
          AND a."startsAt" <= $1::timestamp + interval '24 hours'
          AND p."reminderEmail"=p.email AND p.email<>''
    )
    INSERT INTO "Notification" (id,"organizationId","clinicId","patientId",channel,status,"templateKey",
        recipient,subject,body,"scheduledAt",metadata,"createdAt","updatedAt")
    SELECT 'ntf_'||md5(random()::text || clock_timestamp()::text),e."organizationId",e."clinicId",patient,'EMAIL','SCHEDULED','APPOINTMENT_REMINDER',
        email,'Nhắc lịch hẹn',
        'Bạn có lịch hẹn lúc '||to_char(e."startsAt"+interval '7 hours','HH24 "ngày" DD/MM/YYYY')||
        ' (giờ Việt Nam). Vui lòng liên hệ phòng khám nếu cần đổi lịch hoặc ngừng nhận email nhắc lịch.',
        $1,jsonb_build_object('source','confirmed-24h-v1','appointmentId',e.id,'occurrence',e.occurrence),$1,$1
    FROM eligible e WHERE NOT EXISTS (
        SELECT 1 FROM "Notification" n WHERE n."organizationId"=e."organizationId"
          AND n."templateKey"='APPOINTMENT_REMINDER' AND n.metadata->>'source'='confirmed-24h-v1'
          AND n.metadata->>'appointmentId'=e.id AND n.metadata->>'occurrence'=e.occurrence
    ) ORDER BY e."startsAt",e.id LIMIT $2 ON CONFLICT DO NOTHING"#,&[&now,&limit]).await?;
    Ok(count as usize)
}

async fn write_notification_batch_audits(
    state: &AppState,
    org_ids: &[String],
    processed: usize,
    sent: usize,
    failed: usize,
    skipped: usize,
    mode: &str,
) -> ApiResult<()> {
    if org_ids.is_empty() {
        return Ok(());
    }
    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    for org_id in org_ids {
        write_audit_log(
            &tx,
            AuditLogEntry {
                organization_id: org_id,
                actor_id: None,
                action: "notification.batch_processed",
                entity_type: "Notification",
                entity_id: Some(org_id),
                ip_address: None,
                metadata: Some(json!({
                    "processed": processed,
                    "sent": sent,
                    "failed": failed,
                    "skipped": skipped,
                    "mode": mode,
                })),
            },
        )
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

pub fn notification_delivery_mode(is_production: bool) -> ApiResult<String> {
    let raw = std::env::var("NOTIFICATION_DELIVERY_MODE")
        .ok()
        .map(|v| v.trim().to_ascii_lowercase())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| {
            if is_production {
                "disabled".to_owned()
            } else {
                "log".to_owned()
            }
        });

    if matches!(
        raw.as_str(),
        "disabled" | "log" | "webhook" | "resend" | "owned-mail"
    ) {
        Ok(raw)
    } else {
        Err(ApiError::ServiceUnavailable)
    }
}

fn notification_batch_limit() -> i64 {
    std::env::var("NOTIFICATION_BATCH_LIMIT")
        .ok()
        .and_then(|v| v.trim().parse::<i64>().ok())
        .map(|v| v.clamp(1, 500))
        .unwrap_or(50)
}
