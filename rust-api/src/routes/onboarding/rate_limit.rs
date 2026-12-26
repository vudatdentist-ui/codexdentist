use crate::db::to_utc_primitive;
use crate::error::{ApiError, ApiResult};
use sha2::{Digest, Sha256};
use time::{Duration, OffsetDateTime};
use tokio_postgres::Client;

pub(super) async fn consume_persistent_rate_limit(
    db: &Client,
    namespace: &str,
    key: &str,
    max_attempts: i32,
    window_seconds: i64,
) -> ApiResult<()> {
    let now_dt = OffsetDateTime::now_utc();
    let reset_dt = now_dt + Duration::seconds(window_seconds);
    let now_p = to_utc_primitive(now_dt);
    let reset_p = to_utc_primitive(reset_dt);
    let key_hash = rate_limit_bucket_hash(namespace, key);

    let row = db
        .query_one(
            r#"INSERT INTO "SecurityRateLimitBucket"
                   ("keyHash", "count", "resetAt", "createdAt", "updatedAt")
               VALUES ($1, 1, $2, $3, $3)
               ON CONFLICT ("keyHash") DO UPDATE SET
                   "count" = CASE
                       WHEN "SecurityRateLimitBucket"."resetAt" <= $3 THEN 1
                       ELSE "SecurityRateLimitBucket"."count" + 1
                   END,
                   "resetAt" = CASE
                       WHEN "SecurityRateLimitBucket"."resetAt" <= $3 THEN $2
                       ELSE "SecurityRateLimitBucket"."resetAt"
                   END,
                   "updatedAt" = $3
               RETURNING "count""#,
            &[&key_hash, &reset_p, &now_p],
        )
        .await
        .map_err(|_| ApiError::RateLimited)?;

    let count: i32 = row.get(0);
    if count > max_attempts {
        return Err(ApiError::RateLimited);
    }

    Ok(())
}

fn rate_limit_bucket_hash(namespace: &str, key: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(namespace.as_bytes());
    hasher.update(b"\0");
    hasher.update(key.as_bytes());
    hex::encode(hasher.finalize())
}
