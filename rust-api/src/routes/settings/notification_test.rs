use super::responses::ActionMutationResponse;
use crate::AppState;
use crate::db::{AuditLogEntry, database_actor_id, generate_id, to_utc_primitive, write_audit_log};
use crate::error::{ApiError, ApiResult};
use crate::input::{MAX_EMAIL_LEN, MAX_NAME_LEN, MAX_NOTE_LEN, optional_text, required_text};
use crate::permissions::{ActionKey, ViewKey};
use crate::routes::jobs::notifications::notification_delivery_mode;
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::json;
use time::OffsetDateTime;

const TEST_NOTIFICATION_CHANNELS: &[&str] = &["EMAIL", "SMS", "ZALO"];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendNotificationTestRequest {
    pub channel: String,
    pub recipient: String,
    pub subject: Option<String>,
    pub body: Option<String>,
}

pub async fn send_notification_test(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<SendNotificationTestRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    auth.require_view(ViewKey::Settings)?;
    auth.require_action(ActionKey::SettingsManage)?;

    let channel_upper = payload.channel.trim().to_uppercase();
    let channel = TEST_NOTIFICATION_CHANNELS
        .iter()
        .copied()
        .find(|c| *c == channel_upper)
        .ok_or(ApiError::BadRequest("channel must be EMAIL, SMS, or ZALO."))?;
    let recipient = required_text(&payload.recipient, MAX_EMAIL_LEN, "recipient is required.")?;
    let subject = optional_text(
        payload.subject.as_deref(),
        MAX_NAME_LEN,
        "subject is too long.",
    )?
    .unwrap_or_else(|| "Codexdentist notification test".to_owned());
    let body = optional_text(payload.body.as_deref(), MAX_NOTE_LEN, "body is too long.")?
        .unwrap_or_else(|| "This is a safe delivery test from Codexdentist settings.".to_owned());

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());
    let delivery_mode = notification_delivery_mode(state.config.is_production)
        .unwrap_or_else(|_| "disabled".to_owned());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let notif_id = generate_id("notif_")?;
    let metadata = json!({ "source": "settings_test", "mode": delivery_mode });
    tx.execute(
        r#"INSERT INTO "Notification"
            ("id", "organizationId", "clinicId", "userId", "channel", "status",
             "templateKey", "recipient", "subject", "body", "sentAt", "metadata",
             "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5::text::"NotificationChannel", 'SENT'::"NotificationStatus",
             'SETTINGS_TEST', $6, $7, $8, $9, $10, $9, $9
           )"#,
        &[
            &notif_id,
            org_id,
            &auth.session.active_clinic_id,
            &actor_id,
            &channel,
            &recipient,
            &subject,
            &body,
            &now_p,
            &metadata,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "notification.test_sent",
            entity_type: "Notification",
            entity_id: Some(&notif_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "channel": channel,
                "recipient": recipient,
                "mode": delivery_mode,
                "result": "sent",
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(ActionMutationResponse {
            ok: true,
            id: notif_id,
            status: Some("SENT".to_owned()),
            active: None,
            domain: None,
            setup_email: None,
            patient_id: None,
            created_count: None,
        }),
    ))
}
