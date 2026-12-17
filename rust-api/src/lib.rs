pub mod config;
pub mod db;
pub mod error;
pub mod permissions;
pub mod routes;
pub mod security;
pub mod session;
pub mod static_ui;

use crate::config::AppConfig;
use crate::error::ApiError;
use crate::security::{
    LoginRateLimiter, is_mutating_method, security_headers_middleware, verify_same_origin,
};
use axum::Router;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use deadpool_postgres::Pool;
use std::sync::Arc;
use tower_http::limit::RequestBodyLimitLayer;

const MAX_REQUEST_BODY_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<AppConfig>,
    pub pool: Pool,
    pub rate_limiter: LoginRateLimiter,
}

impl AppState {
    pub fn new(config: AppConfig, pool: Pool) -> Self {
        Self {
            config: Arc::new(config),
            pool,
            rate_limiter: LoginRateLimiter::default_limiter(),
        }
    }
}

pub fn build_router(state: AppState) -> Router {
    let api_v1 = Router::new()
        .route("/health", get(routes::health::health))
        .route("/readiness", get(routes::health::readiness))
        .route("/auth/login", post(routes::auth::login))
        .route("/auth/logout", post(routes::auth::logout))
        .route("/auth/me", get(routes::auth::me))
        .route("/auth/switch-clinic", post(routes::auth::switch_clinic))
        .route("/workspaces/dashboard", get(routes::workspaces::dashboard))
        .route(
            "/workspaces/task-inbox",
            get(routes::workspaces::task_inbox),
        )
        .route(
            "/workspaces/patients",
            get(routes::patients_ws::patients_workspace),
        )
        .route(
            "/workspaces/staff-directory",
            get(routes::patients_ws::staff_directory),
        )
        .route(
            "/workspaces/schedule",
            get(routes::schedule_ws::schedule_workspace),
        )
        .route(
            "/workspaces/services",
            get(routes::services_ws::services_workspace),
        )
        .route(
            "/workspaces/reports",
            get(routes::reports_ws::reports_workspace),
        )
        .fallback(api_not_found)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            csrf_origin_middleware,
        ));

    let mut router = Router::new()
        .nest("/api/v1", api_v1)
        .layer(DefaultBodyLimit::max(MAX_REQUEST_BODY_BYTES))
        .layer(RequestBodyLimitLayer::new(MAX_REQUEST_BODY_BYTES))
        .layer(middleware::from_fn(security_headers_middleware));

    if let Some(ref static_dir) = state.config.static_ui_dir {
        router = static_ui::attach_static_ui(router, static_dir);
    }

    router.with_state(state)
}

async fn api_not_found() -> ApiError {
    ApiError::NotFound
}

async fn csrf_origin_middleware(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    if is_mutating_method(req.method())
        && let Err(err) = verify_same_origin(
            req.headers(),
            state.config.expected_origin(),
            &state.config.app_root_domain,
        )
    {
        return err.into_response();
    }
    next.run(req).await
}
