use super::passwords::{MAX_PASSWORD_LEN, hash_password_async};
use super::rate_limit::consume_persistent_rate_limit;
use crate::AppState;
use crate::db::{AuditLogEntry, to_utc_primitive, write_audit_log};
use crate::error::{ApiError, ApiResult};
use crate::security::extract_client_ip;
use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use time::{OffsetDateTime, PrimitiveDateTime};
use tokio_postgres::IsolationLevel;
use zeroize::Zeroizing;

const MIN_RESET_PASSWORD_LEN: usize = 10;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResetPasswordRequest {
    pub token: String,
    pub password: String,
    pub confirm_password: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResetPasswordResponse {
    pub ok: bool,
}

pub async fn reset_password_action(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<ResetPasswordRequest>,
) -> ApiResult<Json<ResetPasswordResponse>> {
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let ip_key = client_ip.as_deref().unwrap_or("direct");
    let token_prefix: String = payload.token.chars().take(16).collect();
    let net_key = format!("network:{ip_key}:reset:{token_prefix}");
    let tok_key = format!("token:{token_prefix}");

    let mut db = state.pool.get().await?;

    consume_persistent_rate_limit(&db, "password-reset", &net_key, 5, 3600).await?;
    consume_persistent_rate_limit(&db, "password-reset", &tok_key, 5, 3600).await?;

    let token = payload.token.trim();
    let password = Zeroizing::new(payload.password.trim().to_owned());
    let confirm_password = Zeroizing::new(payload.confirm_password.trim().to_owned());

    validate_reset_password_input(token, &password, &confirm_password)?;

    let computed_hash = hash_sha256_hex(token);
    let now_dt = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now_dt);

    let token_row = db
        .query_opt(
            r#"SELECT
                   prt."id",
                   prt."organizationId",
                   prt."userId",
                   prt."tokenHash",
                   prt."purpose",
                   prt."expiresAt",
                   prt."usedAt",
                   u."active"
               FROM "PasswordResetToken" prt
               JOIN "User" u ON u."id" = prt."userId"
               WHERE prt."tokenHash" = $1"#,
            &[&computed_hash],
        )
        .await?;

    let Some(token_row) = token_row else {
        return Err(ApiError::BadRequest(
            "Password reset token is invalid or expired.",
        ));
    };

    let reset_id: String = token_row.get(0);
    let organization_id: String = token_row.get(1);
    let user_id: String = token_row.get(2);
    let stored_hash: String = token_row.get(3);
    let purpose: String = token_row.get(4);
    let expires_at = token_row.get::<_, PrimitiveDateTime>(5).assume_utc();
    let used_at: Option<PrimitiveDateTime> = token_row.get(6);
    let user_active: bool = token_row.get(7);

    let hash_matches = bool::from(stored_hash.as_bytes().ct_eq(computed_hash.as_bytes()));
    let is_used = used_at.is_some();
    let is_expired = expires_at <= now_dt;

    if !hash_matches || is_used || is_expired || !user_active {
        let tx = db.transaction().await?;
        write_audit_log(
            &tx,
            AuditLogEntry {
                organization_id: &organization_id,
                actor_id: None,
                action: "staff.password_reset_failed",
                entity_type: "User",
                entity_id: Some(&user_id),
                ip_address: client_ip.as_deref(),
                metadata: Some(json!({
                    "purpose": purpose,
                    "used": is_used,
                    "expired": is_expired,
                    "inactiveUser": !user_active,
                })),
            },
        )
        .await?;
        tx.commit().await?;
        return Err(ApiError::BadRequest(
            "Password reset token is invalid or expired.",
        ));
    }

    let password_hash = hash_password_async(password).await?;

    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::Serializable)
        .start()
        .await?;

    let claimed = tx
        .execute(
            r#"UPDATE "PasswordResetToken" prt
               SET "usedAt" = $1
               FROM "User" u
               WHERE prt."id" = $2
                 AND prt."userId" = u."id"
                 AND prt."usedAt" IS NULL
                 AND prt."expiresAt" > $1
                 AND u."active" = true"#,
            &[&now_p, &reset_id],
        )
        .await?;

    if claimed != 1 {
        return Err(ApiError::BadRequest(
            "Password reset token is invalid or expired.",
        ));
    }

    tx.execute(
        r#"UPDATE "User"
           SET "passwordHash" = $1,
               "mustChangePassword" = false,
               "passwordChangedAt" = $2,
               "updatedAt" = $2
           WHERE "id" = $3"#,
        &[&password_hash, &now_p, &user_id],
    )
    .await?;

    tx.execute(r#"DELETE FROM "Session" WHERE "userId" = $1"#, &[&user_id])
        .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &organization_id,
            actor_id: None,
            action: "staff.password_set",
            entity_type: "User",
            entity_id: Some(&user_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "purpose": purpose })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(ResetPasswordResponse { ok: true }))
}

fn hash_sha256_hex(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))
}

fn validate_reset_password_input(
    token: &str,
    password: &str,
    confirm_password: &str,
) -> ApiResult<()> {
    if token.is_empty() || token.len() > 256 {
        return Err(ApiError::BadRequest("Reset token is required."));
    }
    if password.len() < MIN_RESET_PASSWORD_LEN || password.len() > MAX_PASSWORD_LEN {
        return Err(ApiError::BadRequest(
            "Password must be between 10 and 512 characters.",
        ));
    }
    if password != confirm_password {
        return Err(ApiError::BadRequest(
            "Password confirmation does not match.",
        ));
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::routes::onboarding::trial::validate_trial_signup_input;

    #[test]
    fn signup_and_reset_password_validation_rules() {
        assert!(validate_reset_password_input("tok123", "abcdefghij", "abcdefghij").is_ok());
        assert!(validate_reset_password_input("", "abcdefghij", "abcdefghij").is_err());
        assert!(validate_reset_password_input("tok123", "short9999", "short9999").is_err());
        assert!(validate_reset_password_input("tok123", "abcdefghij", "different1").is_err());

        assert!(
            validate_trial_signup_input(
                "Nha Khoa Minh Anh",
                "TP. HCM",
                "Nguyễn Văn A",
                "owner@clinic.vn",
                "StrongPass1234",
                "StrongPass1234",
            )
            .is_ok()
        );
        // Trial signup requires >= 12 char password.
        assert!(
            validate_trial_signup_input(
                "Nha Khoa Minh Anh",
                "TP. HCM",
                "Nguyễn Văn A",
                "owner@clinic.vn",
                "11charsPass",
                "11charsPass",
            )
            .is_err()
        );
        // Invalid email rejected.
        assert!(
            validate_trial_signup_input(
                "Nha Khoa Minh Anh",
                "TP. HCM",
                "Nguyễn Văn A",
                "not-an-email",
                "StrongPass1234",
                "StrongPass1234",
            )
            .is_err()
        );
    }
}
