use crate::error::{ApiError, ApiResult};
use deadpool_postgres::{Manager, Pool, Runtime};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::time::Duration;
use time::{OffsetDateTime, PrimitiveDateTime, UtcOffset};
use tokio_postgres::{Config, NoTls, Transaction};

pub fn create_pool(database_url: &str) -> Result<Pool, String> {
    let pg_config = parse_database_url(database_url)?;
    let manager = Manager::new(pg_config, NoTls);

    Pool::builder(manager)
        .max_size(16)
        .runtime(Runtime::Tokio1)
        .wait_timeout(Some(Duration::from_secs(5)))
        .build()
        .map_err(|_| "Failed to construct PostgreSQL connection pool.".to_owned())
}

pub fn parse_database_url(database_url: &str) -> Result<Config, String> {
    let (cleaned_url, schema) = extract_prisma_schema(database_url)?;
    let mut config: Config = cleaned_url
        .parse()
        .map_err(|_| "Invalid DATABASE_URL format.".to_owned())?;

    let search_path = format!(
        "-c timezone=UTC -c search_path=pg_catalog,{schema} -c statement_timeout=10000 -c lock_timeout=5000 -c idle_in_transaction_session_timeout=30000"
    );

    config
        .application_name("codexdentist-api")
        .connect_timeout(Duration::from_secs(5))
        .options(&search_path);

    Ok(config)
}

fn extract_prisma_schema(url: &str) -> Result<(String, String), String> {
    let Some((base, query)) = url.split_once('?') else {
        return Ok((url.to_owned(), "public".to_owned()));
    };

    let mut schema = "public".to_owned();
    let mut remaining = Vec::new();

    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        if let Some((key, value)) = pair.split_once('=')
            && key.eq_ignore_ascii_case("schema")
        {
            if !is_valid_pg_identifier(value) {
                return Err("DATABASE_URL schema parameter is invalid.".to_owned());
            }
            schema = value.to_owned();
            continue;
        }
        remaining.push(pair);
    }

    let cleaned = if remaining.is_empty() {
        base.to_owned()
    } else {
        format!("{base}?{}", remaining.join("&"))
    };

    Ok((cleaned, schema))
}

fn is_valid_pg_identifier(value: &str) -> bool {
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    value.len() <= 63 && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

pub fn generate_id(prefix: &str) -> ApiResult<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|err| ApiError::from_internal("generate_id", err))?;
    Ok(format!("{prefix}{}", hex::encode(bytes)))
}

/// Whole milliseconds, as the columns keep them: a finer value would be rounded when
/// stored, often to a moment later than the value it is compared with.
pub fn to_utc_primitive(dt: OffsetDateTime) -> PrimitiveDateTime {
    let utc = dt.to_offset(UtcOffset::UTC);
    PrimitiveDateTime::new(utc.date(), utc.time().truncate_to_millisecond())
}

/// Demo sessions have no user row to point at.
pub fn database_actor_id(user_id: &str) -> Option<&str> {
    if user_id.starts_with("demo-") {
        None
    } else {
        Some(user_id)
    }
}

pub fn map_unique_violation(err: tokio_postgres::Error, conflict_msg: &'static str) -> ApiError {
    if err.code() == Some(&tokio_postgres::error::SqlState::UNIQUE_VIOLATION) {
        ApiError::Conflict(conflict_msg)
    } else {
        ApiError::from(err)
    }
}

pub struct AuditLogEntry<'a> {
    pub organization_id: &'a str,
    pub actor_id: Option<&'a str>,
    pub action: &'a str,
    pub entity_type: &'a str,
    pub entity_id: Option<&'a str>,
    pub ip_address: Option<&'a str>,
    pub metadata: Option<Value>,
}

pub async fn write_audit_log(tx: &Transaction<'_>, entry: AuditLogEntry<'_>) -> ApiResult<()> {
    let id = generate_id("audit_")?;
    let now = to_utc_primitive(OffsetDateTime::now_utc());

    tx.execute(
        r#"INSERT INTO "AuditLog"
            ("id", "organizationId", "actorId", "action", "entityType", "entityId", "ipAddress", "metadata", "createdAt")
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)"#,
        &[
            &id,
            &entry.organization_id,
            &entry.actor_id,
            &entry.action,
            &entry.entity_type,
            &entry.entity_id,
            &entry.ip_address,
            &entry.metadata,
            &now,
        ],
    )
    .await?;

    Ok(())
}

/// Acquires PostgreSQL transaction-scoped advisory locks in deterministic sorted order
/// to prevent lock-order deadlocks across concurrent financial and clinical mutations.
pub async fn lock_resources_ordered(
    tx: &Transaction<'_>,
    resources: &[(&str, &str)],
) -> ApiResult<()> {
    let mut lock_keys: Vec<i64> = resources
        .iter()
        .map(|(namespace, id)| advisory_lock_key(namespace, id))
        .collect();
    lock_keys.sort_unstable();
    lock_keys.dedup();

    for key in lock_keys {
        tx.execute("SELECT pg_advisory_xact_lock($1)", &[&key])
            .await?;
    }

    Ok(())
}

pub fn advisory_lock_key(namespace: &str, resource_id: &str) -> i64 {
    let mut hasher = Sha256::new();
    hasher.update(namespace.as_bytes());
    hasher.update(b":");
    hasher.update(resource_id.as_bytes());
    let digest = hasher.finalize();
    let bytes: [u8; 8] = [
        digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7],
    ];
    i64::from_be_bytes(bytes)
}

/// `LAB-20260105-1A2B3C4D`
pub fn generate_dated_code(prefix: &str, now: OffsetDateTime) -> ApiResult<String> {
    let mut bytes = [0u8; 4];
    getrandom::fill(&mut bytes).map_err(|err| ApiError::from_internal("dated_code_random", err))?;
    let suffix = hex::encode_upper(bytes);
    let date = now.to_offset(crate::dates::VIETNAM).date();
    let month: u8 = date.month().into();
    Ok(format!(
        "{prefix}-{:04}{month:02}{:02}-{suffix}",
        date.year(),
        date.day()
    ))
}

/// A transaction that behaves as if it ran alone; money operations use it.
pub async fn begin_serializable(
    client: &mut deadpool_postgres::Client,
) -> ApiResult<deadpool_postgres::Transaction<'_>> {
    Ok(client
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::Serializable)
        .start()
        .await?)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn stored_moments_are_never_later_than_the_moment_itself() {
        let moment = OffsetDateTime::from_unix_timestamp_nanos(1_700_000_000_318_900_000).unwrap();
        let stored = to_utc_primitive(moment);
        assert_eq!(stored.nanosecond(), 318_000_000);
        assert!(stored.assume_utc() <= moment);
    }

    #[test]
    fn strips_prisma_schema_query_parameter() {
        let (clean, schema) = extract_prisma_schema(
            "postgresql://codexdentist:codexdentist@127.0.0.1:5432/codexdentist?schema=public",
        )
        .unwrap();
        assert_eq!(
            clean,
            "postgresql://codexdentist:codexdentist@127.0.0.1:5432/codexdentist"
        );
        assert_eq!(schema, "public");

        let parsed = parse_database_url(
            "postgresql://codexdentist:codexdentist@127.0.0.1:5432/codexdentist?schema=public&connect_timeout=5",
        );
        assert!(parsed.is_ok());
    }

    #[test]
    fn rejects_invalid_schema_name() {
        let err = extract_prisma_schema("postgresql://u:p@127.0.0.1:5432/db?schema=public;DROP")
            .unwrap_err();
        assert!(err.contains("schema"));
    }

    #[test]
    fn advisory_lock_key_is_deterministic() {
        let first = advisory_lock_key("invoice", "inv_1");
        let second = advisory_lock_key("invoice", "inv_1");
        let other = advisory_lock_key("invoice", "inv_2");
        assert_eq!(first, second);
        assert_ne!(first, other);
    }

    #[test]
    fn database_actor_id_strips_demo_prefix() {
        assert_eq!(database_actor_id("demo-owner"), None);
        assert_eq!(database_actor_id("user-123"), Some("user-123"));
    }
}
