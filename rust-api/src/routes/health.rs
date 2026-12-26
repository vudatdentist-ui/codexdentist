use crate::AppState;
use crate::durable_storage::storage_problem;
use crate::migrate::{HistoryDifference, shipped_history_difference};
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use std::collections::HashMap;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

#[derive(Debug, Serialize)]
struct HealthResponse {
    status: &'static str,
    runtime: &'static str,
}

#[derive(Debug, Serialize)]
struct ReadinessCheck {
    name: &'static str,
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    details: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReadinessResponse {
    status: &'static str,
    runtime: &'static str,
    applied_migrations: i64,
    checks: Vec<ReadinessCheck>,
    timestamp: String,
}

pub async fn health() -> impl IntoResponse {
    Json(HealthResponse {
        status: "ok",
        runtime: "rust",
    })
}

pub async fn readiness(State(state): State<AppState>) -> Response {
    let timestamp = OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".to_owned());

    let mut checks = Vec::with_capacity(3);
    let mut applied_migrations: i64 = 0;

    let db_conn = state.pool.get().await;
    let Ok(db) = db_conn else {
        checks.push(ReadinessCheck {
            name: "database",
            status: "fail",
            details: Some("Database unavailable".to_owned()),
        });
        checks.push(ReadinessCheck {
            name: "migrations",
            status: "fail",
            details: Some("Migration table unavailable".to_owned()),
        });
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(ReadinessResponse {
                status: "fail",
                runtime: "rust",
                applied_migrations,
                checks,
                timestamp,
            }),
        )
            .into_response();
    };

    let ping_ok = db.query_one("SELECT 1", &[]).await.is_ok();
    if ping_ok {
        checks.push(ReadinessCheck {
            name: "database",
            status: "ok",
            details: None,
        });
    } else {
        checks.push(ReadinessCheck {
            name: "database",
            status: "fail",
            details: Some("Database ping failed".to_owned()),
        });
    }

    let migrations = match applied_migration_history(&db).await {
        Ok(applied) => {
            applied_migrations = i64::try_from(applied.len()).unwrap_or(i64::MAX);
            migration_problem(applied, state.config.is_production)
        }
        Err(problem) => Some(problem),
    };
    checks.push(match migrations {
        None => ReadinessCheck {
            name: "migrations",
            status: "ok",
            details: Some(format!("{applied_migrations} migrations verified")),
        },
        Some(problem) => ReadinessCheck {
            name: "migrations",
            status: "fail",
            details: Some(problem),
        },
    });

    let storage = storage_problem(&state.config);
    checks.push(ReadinessCheck {
        name: "private-files",
        status: if storage.is_some() { "fail" } else { "ok" },
        details: storage.map(str::to_owned),
    });

    let has_failure = checks.iter().any(|check| check.status == "fail");
    let status_code = if has_failure {
        StatusCode::SERVICE_UNAVAILABLE
    } else {
        StatusCode::OK
    };

    (
        status_code,
        Json(ReadinessResponse {
            status: if has_failure { "fail" } else { "ok" },
            runtime: "rust",
            applied_migrations,
            checks,
            timestamp,
        }),
    )
        .into_response()
}

async fn applied_migration_history(
    db: &deadpool_postgres::Object,
) -> Result<HashMap<String, String>, String> {
    let rows = db
        .query(
            r#"SELECT "migration_name", "checksum", "finished_at" IS NOT NULL
               FROM "_prisma_migrations"
               WHERE "rolled_back_at" IS NULL"#,
            &[],
        )
        .await
        .map_err(|_| "Migration table unavailable".to_owned())?;
    if let Some(row) = rows.iter().find(|row| !row.get::<_, bool>(2)) {
        return Err(format!("Unfinished migration {}", row.get::<_, String>(0)));
    }
    Ok(rows.iter().map(|row| (row.get(0), row.get(1))).collect())
}

fn migration_problem(applied: HashMap<String, String>, is_production: bool) -> Option<String> {
    if applied.is_empty() {
        return Some("No migration has been applied".to_owned());
    }
    match shipped_history_difference(applied) {
        Ok(difference) if difference == HistoryDifference::default() => None,
        Ok(difference) => Some(format!(
            "missing={}, changed={}, unexpected={}",
            difference.missing.len(),
            difference.changed.len(),
            difference.unexpected.len()
        )),
        Err(_) if is_production => Some("The release carries no migrations".to_owned()),
        Err(_) => None,
    }
}
