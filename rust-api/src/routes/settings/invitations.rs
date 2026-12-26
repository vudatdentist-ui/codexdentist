use crate::db::{generate_id, to_utc_primitive};
use crate::error::{ApiError, ApiResult};
use crate::input::MAX_EMAIL_LEN;
use crate::notification_delivery::{CredentialDelivery, password_link, render_password_email};
use crate::security::hash_password;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::json;
use sha2::{Digest, Sha256};
use time::{Duration, OffsetDateTime};
use tokio_postgres::Transaction;
use zeroize::Zeroizing;

pub(super) struct PasswordSetupInput<'a> {
    pub(super) organization_id: &'a str,
    pub(super) user_id: &'a str,
    pub(super) created_by_id: Option<&'a str>,
    pub(super) email: &'a str,
    pub(super) full_name: &'a str,
    pub(super) clinic_id: Option<&'a str>,
    pub(super) app_base_url: &'a str,
    pub(super) is_production: bool,
}

pub(super) async fn hash_random_initial_password() -> ApiResult<String> {
    let mut random_bytes = [0u8; 32];
    getrandom::fill(&mut random_bytes)
        .map_err(|err| ApiError::from_internal("initial_password_rng", err))?;
    let raw = Zeroizing::new(URL_SAFE_NO_PAD.encode(random_bytes));
    tokio::task::spawn_blocking(move || hash_password(&raw))
        .await
        .map_err(|err| ApiError::from_internal("hash_password_task", err))?
}

pub(super) async fn create_password_setup_artifacts_tx(
    tx: &Transaction<'_>,
    input: PasswordSetupInput<'_>,
) -> ApiResult<CredentialDelivery> {
    let mut raw_token = [0u8; 32];
    getrandom::fill(&mut raw_token)
        .map_err(|err| ApiError::from_internal("reset_token_rng", err))?;
    let token = Zeroizing::new(URL_SAFE_NO_PAD.encode(raw_token));
    let token_hash = hex::encode(Sha256::digest(token.as_bytes()));

    let now = OffsetDateTime::now_utc();
    let ttl = if input.is_production {
        Duration::hours(1)
    } else {
        Duration::hours(24)
    };
    let now_p = to_utc_primitive(now);
    let expires_p = to_utc_primitive(now + ttl);

    tx.execute(
        r#"UPDATE "PasswordResetToken"
           SET "usedAt" = $1
           WHERE "userId" = $2
             AND "usedAt" IS NULL
             AND "expiresAt" > $1"#,
        &[&now_p, &input.user_id],
    )
    .await?;

    let reset_id = generate_id("prt_")?;
    tx.execute(
        r#"INSERT INTO "PasswordResetToken"
            ("id", "organizationId", "userId", "createdById", "tokenHash",
             "purpose", "expiresAt", "createdAt")
           VALUES ($1, $2, $3, $4, $5, 'STAFF_PASSWORD_SETUP', $6, $7)"#,
        &[
            &reset_id,
            &input.organization_id,
            &input.user_id,
            &input.created_by_id,
            &token_hash,
            &expires_p,
            &now_p,
        ],
    )
    .await?;

    let notif_id = generate_id("notif_")?;
    let subject = format!("Set up your Codexdentist password ({})", input.full_name);
    let body = "A one-time password setup email was requested for this account.";
    let metadata = json!({ "purpose": "STAFF_PASSWORD_SETUP" });
    tx.execute(
        r#"INSERT INTO "Notification"
            ("id", "organizationId", "clinicId", "userId", "channel", "status",
             "templateKey", "recipient", "subject", "body", "scheduledAt", "metadata",
             "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, 'EMAIL'::"NotificationChannel", 'SCHEDULED'::"NotificationStatus",
             'STAFF_PASSWORD_SETUP', $5, $6, $7, $8, $9, $8, $8
           )"#,
        &[
            &notif_id,
            &input.organization_id,
            &input.clinic_id,
            &input.user_id,
            &input.email,
            &subject,
            &body,
            &now_p,
            &metadata,
        ],
    )
    .await?;

    // Only the redacted body above is stored; the link lives in memory until sent.
    Ok(CredentialDelivery {
        notification_id: notif_id,
        organization_id: input.organization_id.to_owned(),
        clinic_id: input.clinic_id.map(str::to_owned),
        user_id: input.user_id.to_owned(),
        recipient: input.email.to_owned(),
        subject,
        body: render_password_email(
            input.full_name,
            &password_link(input.app_base_url, &token),
            now + ttl,
            true,
        ),
        template_key: "STAFF_PASSWORD_SETUP",
    })
}

pub(super) fn normalize_email(raw: &str) -> ApiResult<String> {
    let trimmed = raw.trim().to_lowercase();
    if trimmed.is_empty() || trimmed.len() > MAX_EMAIL_LEN {
        return Err(ApiError::BadRequest("Valid email address is required."));
    }
    let Some((local, domain)) = trimmed.split_once('@') else {
        return Err(ApiError::BadRequest("Valid email address is required."));
    };
    if local.is_empty() || domain.is_empty() || !domain.contains('.') || domain.contains('@') {
        return Err(ApiError::BadRequest("Valid email address is required."));
    }
    Ok(trimmed)
}
