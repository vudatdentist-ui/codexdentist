#![forbid(unsafe_code)]
mod accounting;
mod accounts;
mod auth;
mod billing;
mod chart;
mod clinical;
mod commissions;
mod community;
mod consent;
mod crm;
mod csv_export;
mod document;
mod files;
mod forms;
mod icons;
mod installments;
mod intake;
mod inventory;
mod journey;
mod lab;
mod language;
mod learning;
mod locations;
mod notifications;
mod patients;
mod payroll;
mod pharmacy;
mod policies;
mod portal;
mod print;
mod progress;
mod refund;
mod reports;
mod schedule;
mod services;
mod settings;
mod signup;
mod staff;
mod sterilization;
mod stock;
mod tasks;
mod teeth;
mod treatment;
mod views;

use axum::{
    Form, Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{HeaderMap, Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use deadpool_postgres::{Manager, Pool};
use maud::{Markup, html};
use std::{env, time::Duration};
use tokio_postgres::{Config, NoTls};

type Result<T> = std::result::Result<T, Failure>;
#[derive(Debug)]
enum Failure {
    Login,
    Forbidden,
    Conflict,
    AssignedProvider,
    Duplicate,
    DuplicateId,
    Registration,
    Stale,
    Invalid,
    Busy,
    Database,
}
impl From<tokio_postgres::Error> for Failure {
    fn from(error: tokio_postgres::Error) -> Self {
        if let Some(code) = error.code() {
            eprintln!("postgres {}", code.code())
        }
        Self::Database
    }
}
impl From<deadpool_postgres::PoolError> for Failure {
    fn from(_: deadpool_postgres::PoolError) -> Self {
        Self::Database
    }
}
impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            Self::Login => return Redirect::to("/login").into_response(),
            Self::Forbidden => (
                StatusCode::FORBIDDEN,
                "Không có quyền truy cập hoặc thông tin đăng nhập không đúng.",
            ),
            Self::Stale => (
                StatusCode::CONFLICT,
                "Dữ liệu đã thay đổi. Hãy tải lại và kiểm tra trước khi lưu.",
            ),
            Self::Registration => (StatusCode::CONFLICT, "Không thể đăng ký bằng email này."),
            Self::DuplicateId => (StatusCode::CONFLICT, "Số giấy tờ đã được sử dụng."),
            Self::Duplicate => (
                StatusCode::CONFLICT,
                "Số điện thoại đã có hồ sơ. Hãy tìm theo số này.",
            ),
            Self::AssignedProvider => (
                StatusCode::CONFLICT,
                "Nhân viên còn lịch hẹn tại chi nhánh này. Hãy xử lý các lịch hẹn trước khi thu hồi quyền khám.",
            ),
            Self::Conflict => (
                StatusCode::CONFLICT,
                "Bác sĩ hoặc ghế đã có lịch trong khoảng thời gian này.",
            ),
            Self::Invalid => (StatusCode::BAD_REQUEST, "Kiểm tra lại thông tin đã nhập."),
            Self::Busy => (StatusCode::TOO_MANY_REQUESTS, "Vui lòng thử lại sau."),
            Self::Database => (
                StatusCode::SERVICE_UNAVAILABLE,
                "Không thể kết nối dữ liệu. Vui lòng thử lại.",
            ),
        };
        (status,views::page("Thông báo",html!{main.panel{h1{"Codexdentist"} p{(language::text(message))} a href="/patients"{(language::text("Hồ sơ bệnh nhân"))}}})).into_response()
    }
}
async fn timed_read<T>(name: &'static str, read: impl Future<Output = T>) -> T {
    let start = std::time::Instant::now();
    let result = read.await;
    let ms = start.elapsed().as_millis();
    if ms >= 100 {
        eprintln!(
            "{}",
            serde_json::json!({"event":"slow_db_read","operation":name,"duration_ms":ms})
        );
    }
    result
}

fn pool() -> std::result::Result<Pool, Box<dyn std::error::Error>> {
    connection_pool(&env::var("PGUSER")?, "PGPASSWORD")
}
fn database_host(name: &str, user: &str, ip: &str, origin: &str, live: bool) -> Option<String> {
    if !live {
        return (name.ends_with("_copy") && ip.is_empty()).then(|| "127.0.0.1".into());
    }
    (name == "thegnebd_codexdentist"
        && user == "cd_rust"
        && origin == "https://codexdentist.com"
        && ip
            .parse::<std::net::Ipv4Addr>()
            .is_ok_and(|addr| addr.is_private()))
    .then(|| ip.to_owned())
}
fn connection_pool(
    user: &str,
    password_key: &str,
) -> std::result::Result<Pool, Box<dyn std::error::Error>> {
    let mut db = Config::new();
    let name = env::var("PGDATABASE")?;
    let live = match env::var("CD_DEPLOYMENT") {
        Err(env::VarError::NotPresent) => false,
        Ok(s) if s == "production" => true,
        _ => return Err("Unsupported deployment".into()),
    };
    let host = database_host(
        &name,
        user,
        &env::var("CD_DB_IPV4").unwrap_or_default(),
        &env::var("CD_ORIGIN").unwrap_or_default(),
        live,
    )
    .ok_or("Invalid database boundary")?;
    if live
        && (cfg!(test)
            || !cfg!(target_os = "linux")
            || env::var_os("CD_TRIAL_PASSWORD").is_some()
            || !env::var("SUPER_ADMIN_EMAILS").is_ok_and(|v| !v.trim().is_empty())
            || !files::private_storage_ready()
            || env::var("PGPORT").as_deref() != Ok("5432"))
    {
        return Err("Production prerequisites missing".into());
    }
    let password = zeroize::Zeroizing::new(env::var(password_key)?);
    db.host(&host).port(env::var("PGPORT")?.parse()?).dbname(&name)
   .application_name("codexdentist").user(user).password(password.as_bytes()).connect_timeout(Duration::from_secs(3))
   .options("-c idle_in_transaction_session_timeout=30000 -c timezone=UTC -c statement_timeout=5000 -c lock_timeout=3000 -c search_path=pg_catalog,public");
    Ok(Pool::builder(Manager::new(db, NoTls))
        .max_size(12)
        .runtime(deadpool_postgres::Runtime::Tokio1)
        .wait_timeout(Some(Duration::from_secs(3)))
        .build()?)
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Endpoint {
    Local,
    Proxy,
}
tokio::task_local! {static ENDPOINT:Endpoint;}
fn proxied() -> bool {
    ENDPOINT.with(|e| *e == Endpoint::Proxy)
}
fn cookie_suffix() -> &'static str {
    if proxied() { "; Secure" } else { "" }
}

async fn protect(State(endpoint): State<Endpoint>, req: Request, next: Next) -> Response {
    let headers = req.headers();
    let one = |name: &str, expected: &str| {
        let mut values = headers.get_all(name).iter();
        values.next().is_some_and(|v| v == expected) && values.next().is_none()
    };
    let (host, origin) = match endpoint {
        Endpoint::Local => ("127.0.0.1:3187", "http://127.0.0.1:3187"),
        Endpoint::Proxy => ("codexdentist.com", "https://codexdentist.com"),
    };
    if !one("host", host)
        || (endpoint == Endpoint::Proxy && !one("x-forwarded-proto", "https"))
        || (req.method() == Method::POST && !one("origin", origin))
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let versioned = req.method() == Method::GET && views::versioned(req.uri());
    let landing = req.method() == Method::GET
        && matches!(
            req.uri().path(),
            "/" | "/login" | "/features" | "/signup" | "/reset-password"
        );
    let viewer =
        req.uri().path().starts_with("/patient-files/") && req.uri().path().ends_with("/model");
    let tooth = req.uri().path().starts_with("/teeth/");
    // Only router templates may enter diagnostics, never user-supplied paths or query strings.
    let route = req
        .extensions()
        .get::<axum::extract::MatchedPath>()
        .cloned();
    let start = std::time::Instant::now();
    let mut response = ENDPOINT.scope(endpoint, language::render(req, next)).await;
    let elapsed = start.elapsed().as_millis();
    if elapsed >= 250
        && let Some(route) = route
    {
        eprintln!(
            "{}",
            serde_json::json!({"event":"slow_request","route":route.as_str(),"duration_ms":elapsed,"status":response.status().as_u16()})
        );
    }
    let illustration = tooth
        && response
            .headers()
            .get("content-type")
            .is_some_and(|v| v == "image/svg+xml");
    for (name, value) in [
        (
            "cache-control",
            if versioned && response.status() == StatusCode::OK && (!tooth || illustration) {
                "public, max-age=31536000, immutable"
            } else {
                "private, no-store"
            },
        ),
        ("x-content-type-options", "nosniff"),
        ("referrer-policy", "strict-origin"),
        (
            "content-security-policy",
            if landing && response.status() == StatusCode::OK {
                views::LANDING_POLICY.as_str()
            } else if viewer {
                "default-src 'none'; script-src 'self'; connect-src 'self'; style-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'"
            } else if illustration {
                "default-src 'none'; style-src 'unsafe-inline'; sandbox; frame-ancestors 'none'; base-uri 'none'"
            } else {
                "default-src 'none'; img-src 'self'; font-src 'self'; script-src 'self'; style-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'"
            },
        ),
    ] {
        response
            .headers_mut()
            .insert(name, axum::http::HeaderValue::from_static(value));
    }
    response
}
async fn ready(pool: &Pool) -> Result<()> {
    let mut client = pool.get().await?;
    let db = client.transaction().await?;
    db.batch_execute("SET LOCAL search_path = pg_catalog")
        .await?;
    let name = env::var("PGDATABASE").map_err(|_| Failure::Database)?;
    let valid: bool = db
        .query_one(include_str!("../shape.sql"), &[&name])
        .await?
        .get(0);
    if !valid {
        return Err(Failure::Database);
    }
    if !db
        .query_one(
            r#"SELECT cd_search.fold('ĐẶNG')='dang', EXISTS(SELECT 1 FROM public."Patient")"#,
            &[],
        )
        .await?
        .get::<_, bool>(0)
    {
        return Err(Failure::Database);
    }
    db.commit().await?;
    Ok(())
}
async fn health(State(pool): State<Pool>) -> Result<&'static str> {
    ready(&pool).await?;
    Ok("ok")
}
async fn api_health(State(pool): State<Pool>) -> Response {
    if ready(&pool).await.is_ok() {
        axum::Json(serde_json::json!({"status":"ok","database":"ok","schema":"ok"})).into_response()
    } else {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            axum::Json(serde_json::json!({"status":"unavailable"})),
        )
            .into_response()
    }
}
#[cfg(test)]
fn router(pool: Pool) -> Router {
    router_for(pool, Endpoint::Local)
}
fn router_for(pool: Pool, endpoint: Endpoint) -> Router {
    Router::new()
        .route(
            "/language",
            post(language::switch).layer(DefaultBodyLimit::max(8192)),
        )
        .route("/", get(signup::home))
        .route("/features", get(signup::features))
        .route(
            "/signup",
            get(signup::form)
                .post(signup::create)
                .layer(DefaultBodyLimit::max(8192)),
        )
        .route("/settings/organizations", post(settings::provision))
        .route("/patient-app", get(portal::index).post(portal::save))
        .route(
            "/login",
            get(auth::form)
                .post(auth::login)
                .layer(DefaultBodyLimit::max(8192)),
        )
        .route(
            "/patient-files",
            post(files::upload).layer(DefaultBodyLimit::max(101 * 1024 * 1024)),
        )
        .route(
            "/staff-avatars/{id}",
            get(files::avatar::show)
                .post(files::avatar::save)
                .layer(DefaultBodyLimit::max(5 * 1024 * 1024 + 8192)),
        )
        .route("/patient-files/review", post(files::review))
        .route(
            "/model.js",
            get(|| async {
                (
                    [("content-type", "text/javascript; charset=utf-8")],
                    include_str!("files/model.js"),
                )
            }),
        )
        .route("/patient-files/{id}/model", get(files::model))
        .route("/patient-files/{id}/mesh", get(files::geometry))
        .route("/patient-files/{id}/preview", get(files::preview))
        .route("/patient-files/{id}", get(files::download))
        .route("/patients/edit", post(intake::edit))
        .route("/patients/consent", post(consent::save))
        .route("/teeth/{name}", get(teeth::asset))
        .route("/clinical/chart", post(chart::save))
        .route("/clinical/chart/history", get(chart::history))
        .route("/clinical/lock", post(clinical::lock))
        .route("/clinical", get(journey::index).post(clinical::finalize))
        .route("/treatment", get(journey::index))
        .route("/logout", post(auth::logout))
        .route(
            "/services/{id}/workflow",
            get(services::workflow::index).post(services::workflow::save),
        )
        .route(
            "/services/policies",
            get(services::policies::index).post(services::policies::save),
        )
        .route("/services/remove", post(services::remove))
        .route(
            "/menu.js",
            get(|| async {
                (
                    [("content-type", "text/javascript; charset=utf-8")],
                    include_str!("menu.js"),
                )
            }),
        )
        .route("/fonts/v1/{file}", get(views::font))
        .route("/services", get(services::index).post(services::save))
        .route("/pharmacy/print/{no}", get(pharmacy::printable))
        .route("/billing/print/{no}", get(print::invoice))
        .route("/forms/template-print/{id}", get(print::form))
        .route("/pharmacy/template-print/{id}", get(print::template))
        .route("/pharmacy", get(pharmacy::index).post(pharmacy::save))
        .route("/forms", get(forms::index).post(forms::save))
        .route("/lab", get(lab::index).post(lab::create))
        .route("/lab/status", post(lab::advance))
        .route("/staff/payroll-policy-export", get(policies::export))
        .route("/staff/payroll", get(payroll::index).post(payroll::save))
        .route("/staff", get(staff::manage).post(staff::update))
        .route("/employee-app/income", get(payroll::income))
        .route("/employee-app", get(staff::personal).post(staff::submit))
        .route("/crm/recall", post(crm::recall))
        .route("/crm", get(crm::index).post(crm::save))
        .route(
            "/sterilization",
            get(sterilization::index).post(sterilization::save),
        )
        .route(
            "/settings/accounts",
            get(accounts::index).post(accounts::save),
        )
        .route(
            "/reset-password",
            get(accounts::form).post(accounts::redeem),
        )
        .route(
            "/settings/locations",
            get(locations::index).post(locations::save),
        )
        .route(
            "/settings/commissions",
            get(commissions::index).post(commissions::save),
        )
        .route("/settings", get(settings::index).post(settings::save))
        .route("/clinics", get(auth::clinics).post(auth::switch))
        .route("/community", get(community::index).post(community::save))
        .route("/learning", get(learning::index).post(learning::save))
        .route(
            "/inventory/catalog",
            get(stock::catalog::index).post(stock::catalog::save),
        )
        .route("/inventory", get(inventory::index).post(stock::save))
        .route("/journey/plan", post(clinical::plan))
        .route("/journey/comment", post(journey::comment))
        .route("/journey/adjust", post(treatment::adjust))
        .route("/journey/progress", post(progress::save))
        .route("/journey", get(journey::index).post(treatment::create))
        .route("/accounting", get(accounting::index).post(accounting::save))
        .route("/reports", get(reports::index))
        .route(
            "/notifications",
            get(notifications::index).post(notifications::send),
        )
        .route("/tasks", get(tasks::index).post(tasks::save))
        .route("/notifications/retry", post(notifications::retry))
        .route("/dashboard", get(reports::dashboard))
        .route("/patients", get(patients::index).post(intake::create))
        .route("/billing/invoices", get(billing::register::list))
        .route("/billing/statement", get(billing::statement))
        .route("/billing/export", get(billing::export::invoices))
        .route("/billing/plan", post(installments::save))
        .route("/billing/refund", post(refund::save))
        .route("/billing/revise", post(billing::revise))
        .route("/billing", get(patients::billing).post(billing::save))
        .route("/schedule/resource", post(schedule::resource))
        .route("/schedule/status", post(schedule::status))
        .route("/schedule/cancel", post(schedule::cancel))
        .route("/schedule", get(schedule::index).post(schedule::book))
        .route("/api/health", get(api_health))
        .route("/health", get(health))
        .route(
            "/app.css",
            get(|| async {
                (
                    [("content-type", "text/css; charset=utf-8")],
                    views::WORKSPACE_CSS,
                )
            }),
        )
        // A Vietnamese character may use nine bytes in URL-encoded forms.
        .layer(DefaultBodyLimit::max(128 * 1024))
        .layer(middleware::from_fn_with_state(endpoint, protect))
        .with_state(pool)
}
#[tokio::main]
async fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let db = pool()?;
    let row=db.get().await?.query_one("SELECT rolsuper OR rolbypassrls OR rolcreatedb OR rolcreaterole OR pg_has_role(current_user,(SELECT relowner FROM pg_class WHERE oid='public.\"Patient\"'::regclass),'USAGE') FROM pg_roles WHERE rolname=current_user",&[]).await?;
    if row.get::<_, bool>(0) {
        return Err("Use a restricted runtime role".into());
    }
    ready(&db)
        .await
        .map_err(|_| "Schema or runtime role check failed")?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3187").await?;
    let endpoint = match env::var("CD_ORIGIN") {
        Err(env::VarError::NotPresent) => Endpoint::Local,
        Ok(v) if v == "https://codexdentist.com" => Endpoint::Proxy,
        _ => return Err("Unsupported CD_ORIGIN".into()),
    };
    axum::serve(listener, router_for(db, endpoint))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests;
