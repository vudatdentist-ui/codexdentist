//! Outbound notification transport shared by the batch job and by immediate
//! one-time credential delivery.
//!
//! Credential links are never persisted: the `Notification` row keeps a redacted
//! body, the caller that minted the token renders the link in memory and hands it
//! to [`deliver_credential_now`], and the batch worker skips credential templates.

use crate::AppState;
use crate::db::to_utc_primitive;
use crate::error::ApiResult;
use hmac::{Hmac, Mac};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::Sha256;
use std::fs;
use std::path::PathBuf;
use time::format_description::well_known::Rfc3339;
use time::{Duration, OffsetDateTime, PrimitiveDateTime};

/// Templates whose stored body is redacted. They need a fresh one-time link.
pub const CREDENTIAL_TEMPLATE_KEYS: &[&str] = &["PASSWORD_RESET", "STAFF_PASSWORD_SETUP"];

pub const AWAITING_RECONCILIATION: &str = "Email delivery awaits authenticated reconciliation.";
const DEMO_BLOCKED: &str = "External delivery is disabled for demo workspaces.";
const HTTP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

pub struct OutboundNotification<'a> {
    pub id: &'a str,
    pub organization_id: &'a str,
    pub clinic_id: Option<&'a str>,
    pub patient_id: Option<&'a str>,
    pub user_id: Option<&'a str>,
    pub campaign_id: Option<&'a str>,
    pub channel: &'a str,
    pub recipient: &'a str,
    pub subject: Option<&'a str>,
    pub body: &'a str,
    pub template_key: Option<&'a str>,
    pub metadata: Option<&'a Value>,
    pub expires_at: PrimitiveDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeliveryOutcome {
    /// The provider accepted the message.
    Sent,
    /// The provider may have accepted it; never resend blindly.
    Pending,
    /// The message was definitely not accepted.
    Failed(String),
}

fn env_value(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

pub fn password_link(app_base_url: &str, token: &str) -> String {
    // Tokens are hex or base64url, so no percent-encoding is required.
    format!(
        "{}/reset-password?token={token}",
        app_base_url.trim_end_matches('/')
    )
}

pub fn render_password_email(
    full_name: &str,
    link: &str,
    expires_at: OffsetDateTime,
    is_setup: bool,
) -> String {
    let expires = expires_at
        .replace_nanosecond(0)
        .unwrap_or(expires_at)
        .format(&Rfc3339)
        .unwrap_or_default();
    let (vi, en) = if is_setup {
        ("đặt mật khẩu", "set")
    } else {
        ("đặt lại mật khẩu", "reset")
    };
    format!(
        "Xin chào {full_name},\n\n\
         Dùng liên kết một lần dưới đây để {vi} Codexdentist:\n\
         Use this one-time link to {en} your Codexdentist password:\n\n\
         {link}\n\n\
         Liên kết hết hạn lúc / This link expires at: {expires}\n\n\
         Nếu bạn không yêu cầu email này, hãy bỏ qua.\n\
         If you did not request this email, you can ignore it."
    )
}

pub struct CredentialDelivery {
    pub notification_id: String,
    pub organization_id: String,
    pub clinic_id: Option<String>,
    pub user_id: String,
    pub recipient: String,
    pub subject: String,
    pub body: String,
    pub template_key: &'static str,
}

/// Sends a one-time credential link after its token transaction committed.
///
/// Returns `sent`, `pending`, `failed` or `disabled`. It never returns an error:
/// the token already exists, so the caller reports the state and the operator can
/// issue a fresh link.
pub async fn deliver_credential_now(state: &AppState, item: CredentialDelivery) -> &'static str {
    match deliver_credential(state, &item).await {
        Ok(status) => status,
        Err(_) => {
            eprintln!(
                "credential_delivery_state_error notification={}",
                item.notification_id
            );
            "failed"
        }
    }
}

async fn deliver_credential(
    state: &AppState,
    item: &CredentialDelivery,
) -> ApiResult<&'static str> {
    let mode = crate::routes::jobs_exports::notification_delivery_mode(state.config.is_production)?;
    if mode == "disabled" {
        return Ok("disabled");
    }
    let now = to_utc_primitive(OffsetDateTime::now_utc());
    let claimed = {
        let db = state.pool.get().await?;
        db.query_opt(
            r#"UPDATE "Notification" n
               SET "status" = CASE WHEN o."isDemo"
                       THEN 'CANCELLED'::"NotificationStatus"
                       ELSE 'PROCESSING'::"NotificationStatus" END,
                   "failedReason" = CASE WHEN o."isDemo" THEN $4 ELSE NULL END,
                   "updatedAt" = $1
               FROM "Organization" o
               WHERE n."id" = $2
                 AND n."organizationId" = $3
                 AND o."id" = n."organizationId"
                 AND n."status" = 'SCHEDULED'::"NotificationStatus"
               RETURNING o."isDemo", n."createdAt""#,
            &[
                &now,
                &item.notification_id,
                &item.organization_id,
                &DEMO_BLOCKED,
            ],
        )
        .await?
    };
    let Some(row) = claimed else {
        return Ok("failed");
    };
    if row.get::<_, bool>(0) {
        return Ok("disabled");
    }
    let created_at: PrimitiveDateTime = row.get(1);

    // No database connection is held while talking to the provider.
    let outcome = deliver(
        &mode,
        &OutboundNotification {
            id: &item.notification_id,
            organization_id: &item.organization_id,
            clinic_id: item.clinic_id.as_deref(),
            patient_id: None,
            user_id: Some(&item.user_id),
            campaign_id: None,
            channel: "EMAIL",
            recipient: &item.recipient,
            subject: Some(&item.subject),
            body: &item.body,
            template_key: Some(item.template_key),
            metadata: None,
            expires_at: created_at + Duration::hours(24),
        },
        state.config.is_production,
    )
    .await;
    record_outcome(state, &item.notification_id, &outcome).await?;
    Ok(match outcome {
        DeliveryOutcome::Sent => "sent",
        DeliveryOutcome::Pending => "pending",
        DeliveryOutcome::Failed(_) => "failed",
    })
}

/// Persists the result of a delivery that this worker has claimed.
pub async fn record_outcome(
    state: &AppState,
    notification_id: &str,
    outcome: &DeliveryOutcome,
) -> ApiResult<bool> {
    let now = to_utc_primitive(OffsetDateTime::now_utc());
    let (status, reason, sent_at) = match outcome {
        DeliveryOutcome::Sent => ("SENT", None, Some(now)),
        DeliveryOutcome::Pending => ("PROCESSING", Some(AWAITING_RECONCILIATION), None),
        DeliveryOutcome::Failed(reason) => ("FAILED", Some(reason.as_str()), None),
    };
    let db = state.pool.get().await?;
    let updated = db
        .execute(
            r#"UPDATE "Notification"
               SET "status" = $1::text::"NotificationStatus",
                   "failedReason" = $2,
                   "sentAt" = COALESCE($3, "sentAt"),
                   "updatedAt" = $4
               WHERE "id" = $5
                 AND "status" = 'PROCESSING'::"NotificationStatus""#,
            &[&status, &reason, &sent_at, &now, &notification_id],
        )
        .await?;
    Ok(updated == 1)
}

pub async fn deliver(
    mode: &str,
    item: &OutboundNotification<'_>,
    is_production: bool,
) -> DeliveryOutcome {
    if item.channel == "IN_APP" || mode == "log" {
        return DeliveryOutcome::Sent;
    }
    match mode {
        "owned-mail" | "resend" if item.channel != "EMAIL" => {
            DeliveryOutcome::Failed("notification-channel-not-configured".to_owned())
        }
        "owned-mail" => deliver_owned_mail(item).await,
        "resend" => deliver_resend(item).await,
        "webhook" => deliver_webhook(item, is_production).await,
        _ => DeliveryOutcome::Failed("notification-mode-not-configured".to_owned()),
    }
}

fn failed(reason: &str) -> DeliveryOutcome {
    DeliveryOutcome::Failed(reason.to_owned())
}

// ---------------------------------------------------------------------------
// Owned mail gateway
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct OwnedMailReceipt {
    id: String,
    #[serde(rename = "organizationId")]
    organization_id: String,
    state: String,
}

struct OwnedMailClient {
    base_url: String,
    secret: String,
    client: reqwest::Client,
}

enum GatewayError {
    /// The request never reached the gateway or was refused outright.
    Definite(&'static str),
    /// The gateway may have accepted the message.
    Uncertain,
}

impl OwnedMailClient {
    fn from_env() -> Result<Self, &'static str> {
        let base_url = env_value("OWNED_MAIL_BASE_URL")
            .map(|value| value.trim_end_matches('/').to_owned())
            .ok_or("owned-mail-configuration-invalid")?;
        let secret = std::env::var("OWNED_MAIL_SIGNING_SECRET")
            .ok()
            .filter(|value| !value.is_empty())
            .ok_or("owned-mail-configuration-invalid")?;
        let mut builder = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(HTTP_TIMEOUT);
        // NODE_EXTRA_CA_CERTS is what the Node runtime used for the same private CA.
        if let Some(ca_file) =
            env_value("OWNED_MAIL_CA_FILE").or_else(|| env_value("NODE_EXTRA_CA_CERTS"))
        {
            let pem = fs::read(PathBuf::from(ca_file))
                .map_err(|_| "owned-mail-tls-configuration-invalid")?;
            let certificate = reqwest::Certificate::from_pem(&pem)
                .map_err(|_| "owned-mail-tls-configuration-invalid")?;
            builder = builder.add_root_certificate(certificate);
        }
        Ok(Self {
            base_url,
            secret,
            client: builder.build().map_err(|_| "owned-mail-client-invalid")?,
        })
    }

    /// `Ok(None)` means the gateway has no record of this notification.
    async fn post(
        &self,
        path: &str,
        id: &str,
        organization_id: &str,
        payload: &Value,
    ) -> Result<Option<String>, GatewayError> {
        let body = serde_json::to_vec(payload)
            .map_err(|_| GatewayError::Definite("owned-mail-request-invalid"))?;
        if body.len() > 64 * 1024 {
            return Err(GatewayError::Definite("owned-mail-content-too-large"));
        }
        let timestamp = OffsetDateTime::now_utc().unix_timestamp().to_string();
        let key = format!("notification/{id}");
        let mut mac = Hmac::<Sha256>::new_from_slice(self.secret.as_bytes())
            .map_err(|_| GatewayError::Definite("owned-mail-configuration-invalid"))?;
        mac.update(format!("{timestamp}\nPOST\n{path}\n{key}\n").as_bytes());
        mac.update(&body);
        let signature = hex::encode(mac.finalize().into_bytes());
        let response = self
            .client
            .post(format!("{}{path}", self.base_url))
            .header("content-type", "application/json")
            .header("idempotency-key", &key)
            .header("x-codexdentist-timestamp", &timestamp)
            .header("x-codexdentist-signature", signature)
            .body(body)
            .send()
            .await
            .map_err(|error| {
                if error.is_connect() || error.is_builder() {
                    GatewayError::Definite("owned-mail-unreachable")
                } else {
                    GatewayError::Uncertain
                }
            })?;
        let status = response.status();
        if path == "/v1/status" && status == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !matches!(status.as_u16(), 200 | 202 | 422) {
            return Err(
                if status.is_server_error() || status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                    GatewayError::Uncertain
                } else {
                    GatewayError::Definite("owned-mail-response-unavailable")
                },
            );
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|_| GatewayError::Uncertain)?;
        if bytes.len() > 4096 {
            return Err(GatewayError::Uncertain);
        }
        let receipt: OwnedMailReceipt =
            serde_json::from_slice(&bytes).map_err(|_| GatewayError::Uncertain)?;
        if receipt.id != id || receipt.organization_id != organization_id {
            return Err(GatewayError::Uncertain);
        }
        Ok(Some(receipt.state))
    }
}

fn outcome_from_receipt(state: &str) -> DeliveryOutcome {
    match state {
        "SENT" => DeliveryOutcome::Sent,
        "REJECTED" => failed("owned-mail-rejected"),
        _ => DeliveryOutcome::Pending,
    }
}

async fn deliver_owned_mail(item: &OutboundNotification<'_>) -> DeliveryOutcome {
    let gateway = match OwnedMailClient::from_env() {
        Ok(gateway) => gateway,
        Err(reason) => return failed(reason),
    };
    let Some(from) = env_value("OWNED_MAIL_FROM") else {
        return failed("owned-mail-configuration-invalid");
    };
    let envelope = json!({
        "id": item.id,
        "organizationId": item.organization_id,
        "channel": "EMAIL",
        "from": from,
        "recipient": item.recipient,
        "subject": item.subject.unwrap_or("Codexdentist notification"),
        "body": item.body,
        "templateKey": item.template_key,
        "expiresAt": item.expires_at.assume_utc().unix_timestamp() * 1000,
    });
    match gateway
        .post("/v1/deliver", item.id, item.organization_id, &envelope)
        .await
    {
        Ok(Some(state)) => outcome_from_receipt(&state),
        Ok(None) | Err(GatewayError::Uncertain) => DeliveryOutcome::Pending,
        Err(GatewayError::Definite(reason)) => failed(reason),
    }
}

/// Resolves uncertain owned-mail rows from the gateway's authenticated journal.
/// Missing evidence never releases a row for resending.
pub async fn reconcile_owned_mail(state: &AppState, limit: i64) -> ApiResult<usize> {
    let rows = {
        let db = state.pool.get().await?;
        db.query(
            r#"SELECT "id", "organizationId"
               FROM "Notification"
               WHERE "channel" = 'EMAIL'::"NotificationChannel"
                 AND "status" = 'PROCESSING'::"NotificationStatus"
               ORDER BY "updatedAt" ASC
               LIMIT $1"#,
            &[&limit],
        )
        .await?
    };
    if rows.is_empty() {
        return Ok(0);
    }
    let Ok(gateway) = OwnedMailClient::from_env() else {
        return Ok(0);
    };
    let mut resolved = 0;
    for row in rows {
        let id: String = row.get(0);
        let organization_id: String = row.get(1);
        let identity = json!({ "id": id, "organizationId": organization_id });
        match gateway
            .post("/v1/status", &id, &organization_id, &identity)
            .await
        {
            Ok(Some(receipt)) => {
                let outcome = outcome_from_receipt(&receipt);
                if outcome != DeliveryOutcome::Pending
                    && record_outcome(state, &id, &outcome).await?
                {
                    resolved += 1;
                }
            }
            Ok(None) => {}
            // An unreachable gateway answers nothing for the remaining rows either.
            Err(_) => break,
        }
    }
    Ok(resolved)
}

// ---------------------------------------------------------------------------
// Resend and signed webhooks
// ---------------------------------------------------------------------------

fn external_client() -> Result<reqwest::Client, DeliveryOutcome> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(HTTP_TIMEOUT)
        .build()
        .map_err(|_| failed("notification-client-invalid"))
}

fn escape_html(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#039;")
}

async fn deliver_resend(item: &OutboundNotification<'_>) -> DeliveryOutcome {
    let (Some(api_key), Some(from)) = (env_value("RESEND_API_KEY"), env_value("RESEND_FROM_EMAIL"))
    else {
        return failed("resend-configuration-invalid");
    };
    let client = match external_client() {
        Ok(client) => client,
        Err(outcome) => return outcome,
    };
    let html = escape_html(item.body)
        .replace("\r\n", "\n")
        .replace('\n', "<br />");
    let payload = json!({
        "from": from,
        "to": [item.recipient],
        "subject": item.subject.unwrap_or("Codexdentist notification"),
        "text": item.body,
        "html": format!(
            "<div style=\"font-family:Arial,sans-serif;line-height:1.5;color:#102027\"><p>{html}</p></div>"
        ),
    });
    let result = client
        .post("https://api.resend.com/emails")
        .bearer_auth(api_key)
        .header("Idempotency-Key", format!("notification/{}", item.id))
        .json(&payload)
        .send()
        .await;
    http_outcome("Resend", result)
}

async fn deliver_webhook(item: &OutboundNotification<'_>, is_production: bool) -> DeliveryOutcome {
    let Some(url) = env_value(&format!("NOTIFICATION_{}_WEBHOOK_URL", item.channel))
        .or_else(|| env_value("NOTIFICATION_WEBHOOK_URL"))
    else {
        return failed("notification-webhook-url-missing");
    };
    let Ok(parsed) = reqwest::Url::parse(&url) else {
        return failed("notification-webhook-url-invalid");
    };
    if is_production && parsed.scheme() != "https" {
        return failed("notification-webhook-https-required");
    }
    let client = match external_client() {
        Ok(client) => client,
        Err(outcome) => return outcome,
    };
    let payload = json!({
        "id": item.id,
        "organizationId": item.organization_id,
        "clinicId": item.clinic_id,
        "patientId": item.patient_id,
        "userId": item.user_id,
        "campaignId": item.campaign_id,
        "channel": item.channel,
        "recipient": item.recipient,
        "subject": item.subject,
        "body": item.body,
        "templateKey": item.template_key,
        "metadata": item.metadata,
    })
    .to_string();
    let mut request = client
        .post(parsed)
        .header("content-type", "application/json")
        .header("x-nhavista-event", "notification.delivery")
        .header("x-nhavista-channel", item.channel)
        .header("Idempotency-Key", format!("notification/{}", item.id));
    if let Some(secret) = env_value(&format!("NOTIFICATION_{}_WEBHOOK_SECRET", item.channel))
        .or_else(|| env_value("NOTIFICATION_WEBHOOK_SECRET"))
    {
        let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret.as_bytes()) else {
            return failed("notification-webhook-secret-invalid");
        };
        mac.update(payload.as_bytes());
        request = request.header(
            "x-nhavista-signature",
            hex::encode(mac.finalize().into_bytes()),
        );
    }
    http_outcome("Notification webhook", request.body(payload).send().await)
}

/// These receivers deduplicate on `Idempotency-Key`, so a failed or ambiguous
/// request stays retryable by an operator under the same key.
fn http_outcome(label: &str, result: Result<reqwest::Response, reqwest::Error>) -> DeliveryOutcome {
    match result {
        Ok(response) if response.status().is_success() => DeliveryOutcome::Sent,
        Ok(response) => DeliveryOutcome::Failed(format!(
            "{label} returned HTTP {}",
            response.status().as_u16()
        )),
        Err(_) => DeliveryOutcome::Failed(format!("{label} request failed")),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn password_email_contains_a_usable_link() {
        let link = password_link("https://codexdentist.com/", "abc_DEF-123");
        assert_eq!(
            link,
            "https://codexdentist.com/reset-password?token=abc_DEF-123"
        );
        let body = render_password_email("Lan", &link, OffsetDateTime::UNIX_EPOCH, true);
        assert!(body.contains(&link));
        assert!(body.contains("1970-01-01T00:00:00Z"));
    }

    #[test]
    fn only_terminal_receipts_leave_processing() {
        assert_eq!(outcome_from_receipt("SENT"), DeliveryOutcome::Sent);
        for state in ["QUEUED", "DISPATCHING", "UNCERTAIN", "anything"] {
            assert_eq!(outcome_from_receipt(state), DeliveryOutcome::Pending);
        }
        assert_eq!(
            outcome_from_receipt("REJECTED"),
            failed("owned-mail-rejected")
        );
    }

    #[test]
    fn html_body_is_escaped() {
        assert_eq!(
            escape_html("<a href=\"x\">&'"),
            "&lt;a href=&quot;x&quot;&gt;&amp;&#039;"
        );
    }
}
