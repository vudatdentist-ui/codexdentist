use crate::AppState;
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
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

    let mut checks = Vec::with_capacity(2);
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

    let migration_row = db
        .query_one(
            r#"SELECT
                COUNT(*) FILTER (WHERE "finished_at" IS NOT NULL AND "rolled_back_at" IS NULL)::bigint,
                COUNT(*) FILTER (WHERE "finished_at" IS NULL AND "rolled_back_at" IS NULL)::bigint
               FROM "_prisma_migrations""#,
            &[],
        )
        .await;

    match migration_row {
        Ok(row) => {
            applied_migrations = row.get(0);
            let unfinished: i64 = row.get(1);
            if unfinished == 0 && applied_migrations > 0 {
                checks.push(ReadinessCheck {
                    name: "migrations",
                    status: "ok",
                    details: Some(format!("{applied_migrations} migrations verified")),
                });
            } else {
                checks.push(ReadinessCheck {
                    name: "migrations",
                    status: "fail",
                    details: Some(format!(
                        "applied={applied_migrations}, unfinished={unfinished}"
                    )),
                });
            }
        }
        Err(_) => {
            checks.push(ReadinessCheck {
                name: "migrations",
                status: "fail",
                details: Some("Migration table unavailable".to_owned()),
            });
        }
    }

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
