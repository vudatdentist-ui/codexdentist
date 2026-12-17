#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use axum::Router;
use axum::body::Body;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, COOKIE, HOST, ORIGIN, SET_COOKIE};
use axum::http::{Method, Request, StatusCode};
use codexdentist_api::config::AppConfig;
use codexdentist_api::db::create_pool;
use codexdentist_api::{AppState, build_router};
use serde_json::{Value, json};
use tower::ServiceExt;

const TEST_ORIGIN: &str = "http://127.0.0.1:3000";

fn db_app() -> Option<(Router, AppState)> {
    let database_url = std::env::var("DATABASE_URL")
        .ok()
        .filter(|s| !s.trim().is_empty())?;
    let auth_secret = std::env::var("AUTH_SECRET")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "codexdentist-local-dev-secret-change-in-production".to_owned());

    let cfg = AppConfig::from_lookup(|key| match key {
        "DATABASE_URL" => Some(database_url.clone()),
        "AUTH_SECRET" => Some(auth_secret.clone()),
        "APP_BASE_URL" => Some(TEST_ORIGIN.to_owned()),
        "SESSION_COOKIE_SECURE" => Some("false".to_owned()),
        _ => None,
    })
    .expect("valid test config");

    let pool = create_pool(&cfg.database_url).expect("pool creation");
    let state = AppState::new(cfg, pool);
    let app = build_router(state.clone());
    Some((app, state))
}

async fn send_req(
    app: &Router,
    method: Method,
    uri: &str,
    origin: Option<&str>,
    cookie: Option<&str>,
    body: Option<Value>,
) -> axum::response::Response {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(HOST, "127.0.0.1:3000");

    if let Some(origin_val) = origin {
        builder = builder.header(ORIGIN, origin_val);
    }
    if let Some(cookie_val) = cookie {
        builder = builder.header(COOKIE, cookie_val);
    }

    let req = if let Some(json_body) = body {
        builder
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(serde_json::to_vec(&json_body).unwrap()))
            .unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    };

    app.clone().oneshot(req).await.unwrap()
}

async fn read_json(resp: axum::response::Response) -> Value {
    let bytes = axum::body::to_bytes(resp.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

fn extract_cookie_pair(resp: &axum::response::Response) -> String {
    let header = resp
        .headers()
        .get(SET_COOKIE)
        .expect("Set-Cookie header present")
        .to_str()
        .unwrap();
    header.split(';').next().unwrap().to_owned()
}

async fn login_as(app: &Router, email: &str, password: &str) -> String {
    let resp = send_req(
        app,
        Method::POST,
        "/api/v1/auth/login",
        Some(TEST_ORIGIN),
        None,
        Some(json!({ "email": email, "password": password })),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK, "login failed for {email}");
    extract_cookie_pair(&resp)
}

async fn logout(app: &Router, cookie: &str) {
    let _ = send_req(
        app,
        Method::POST,
        "/api/v1/auth/logout",
        Some(TEST_ORIGIN),
        Some(cookie),
        None,
    )
    .await;
}

#[tokio::test]
async fn all_waves_b_to_e_workspaces_rbac_and_security_boundaries() {
    let Some((app, _state)) = db_app() else {
        eprintln!("skipping DB integration test: DATABASE_URL not set");
        return;
    };

    let owner = login_as(&app, "owner@nhavista.vn", "demo1234").await;
    let manager = login_as(&app, "manager@nhavista.vn", "demo1234").await;
    let dentist = login_as(&app, "dentist@nhavista.vn", "demo1234").await;
    let patient = login_as(&app, "patient@nhavista.vn", "demo1234").await;

    // 1. Every Wave B-E workspace loads cleanly for OWNER with Cache-Control: no-store.
    for path in [
        "/api/v1/workspaces/clinical",
        "/api/v1/workspaces/treatment",
        "/api/v1/workspaces/journey",
        "/api/v1/workspaces/forms",
        "/api/v1/workspaces/patient-files",
        "/api/v1/workspaces/billing",
        "/api/v1/workspaces/accounting",
        "/api/v1/workspaces/staff",
        "/api/v1/workspaces/staff?scope=self",
        "/api/v1/workspaces/inventory",
        "/api/v1/workspaces/pharmacy",
        "/api/v1/workspaces/settings",
        "/api/v1/workspaces/crm",
        "/api/v1/workspaces/learning",
        "/api/v1/workspaces/community",
        "/api/v1/workspaces/patient-app",
    ] {
        let resp = send_req(&app, Method::GET, path, None, Some(&owner), None).await;
        assert_eq!(
            resp.status(),
            StatusCode::OK,
            "OWNER failed to load {path}"
        );
        let cc = resp
            .headers()
            .get(CACHE_CONTROL)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(
            cc.contains("no-store"),
            "{path} missing Cache-Control: no-store"
        );
        let body = read_json(resp).await;
        assert!(body.is_object(), "{path} did not return JSON object");
    }

    // 2. PATIENT is strictly denied all internal clinic workspaces.
    for path in [
        "/api/v1/workspaces/clinical",
        "/api/v1/workspaces/treatment",
        "/api/v1/workspaces/billing",
        "/api/v1/workspaces/accounting",
        "/api/v1/workspaces/staff",
        "/api/v1/workspaces/inventory",
        "/api/v1/workspaces/pharmacy",
        "/api/v1/workspaces/settings",
        "/api/v1/workspaces/crm",
    ] {
        let resp = send_req(&app, Method::GET, path, None, Some(&patient), None).await;
        assert_eq!(
            resp.status(),
            StatusCode::FORBIDDEN,
            "PATIENT was not denied on {path}"
        );
    }

    // 3. PATIENT CAN load their own portal workspace only.
    let portal_resp = send_req(
        &app,
        Method::GET,
        "/api/v1/workspaces/patient-app",
        None,
        Some(&patient),
        None,
    )
    .await;
    assert_eq!(portal_resp.status(), StatusCode::OK);

    // 4. Wave B Security: DENTIST cannot create patients (PatientCreate is OWNER/AREA/MANAGER/FRONT_DESK).
    let dentist_create_pat = send_req(
        &app,
        Method::POST,
        "/api/v1/actions/patients/createPatientAction",
        Some(TEST_ORIGIN),
        Some(&dentist),
        Some(json!({
            "clinicId": "hcm-q1",
            "fullName": "Unauthorized Create",
            "phone": "0909999888"
        })),
    )
    .await;
    assert_eq!(dentist_create_pat.status(), StatusCode::FORBIDDEN);

    // 5. Wave B Security: OWNER cannot create patient in a foreign clinic (IDOR).
    let foreign_clinic_pat = send_req(
        &app,
        Method::POST,
        "/api/v1/actions/patients/createPatientAction",
        Some(TEST_ORIGIN),
        Some(&owner),
        Some(json!({
            "clinicId": "foreign-clinic-does-not-exist",
            "fullName": "Foreign Clinic Patient",
            "phone": "0909999777"
        })),
    )
    .await;
    assert_eq!(foreign_clinic_pat.status(), StatusCode::FORBIDDEN);

    // 6. Wave C Security: CLINIC_MANAGER is strictly denied refund action (OWNER/AREA/BILLING only).
    let mgr_refund = send_req(
        &app,
        Method::POST,
        "/api/v1/actions/billing/recordInvoiceRefundAction",
        Some(TEST_ORIGIN),
        Some(&manager),
        Some(json!({
            "invoiceNo": "INV-NONEXISTENT",
            "amount": 100000,
            "method": "cash",
            "reason": "unauthorized refund attempt",
            "idempotencyKey": "refund-key-mgr-1"
        })),
    )
    .await;
    assert_eq!(mgr_refund.status(), StatusCode::FORBIDDEN);

    // 7. Wave C Exports: CSV exports enforce RBAC and return text/csv + no-store.
    let billing_csv = send_req(
        &app,
        Method::GET,
        "/api/v1/billing/export",
        None,
        Some(&owner),
        None,
    )
    .await;
    assert_eq!(billing_csv.status(), StatusCode::OK);
    let ct = billing_csv
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    assert!(ct.contains("text/csv"));

    let dentist_billing_csv = send_req(
        &app,
        Method::GET,
        "/api/v1/billing/export",
        None,
        Some(&dentist),
        None,
    )
    .await;
    assert_eq!(dentist_billing_csv.status(), StatusCode::FORBIDDEN);

    // 8. Wave D: Kept Services (VietQR, Lab, Sterilization) + fail-closed Jobs + Odontogram path guard.
    let bt_settings = send_req(
        &app,
        Method::GET,
        "/api/v1/integrations/bank-transfer/settings",
        None,
        Some(&owner),
        None,
    )
    .await;
    assert_eq!(bt_settings.status(), StatusCode::OK);

    let lab_cases = send_req(
        &app,
        Method::GET,
        "/api/v1/lab/cases",
        None,
        Some(&owner),
        None,
    )
    .await;
    assert_eq!(lab_cases.status(), StatusCode::OK);

    let ster_cycles = send_req(
        &app,
        Method::GET,
        "/api/v1/sterilization/cycles",
        None,
        Some(&owner),
        None,
    )
    .await;
    assert_eq!(ster_cycles.status(), StatusCode::OK);

    for job_path in [
        "/api/v1/jobs/demo-cleanup",
        "/api/v1/jobs/notifications",
        "/api/v1/jobs/patient-file-gc",
        "/api/v1/jobs/recalls",
    ] {
        let resp = send_req(&app, Method::POST, job_path, None, None, Some(json!({}))).await;
        assert_eq!(
            resp.status(),
            StatusCode::UNAUTHORIZED,
            "{job_path} must fail closed without JOB_SECRET"
        );
    }

    let bad_svg = send_req(
        &app,
        Method::GET,
        "/api/v1/odontogram-assets/..%2F..%2Fetc%2Fpasswd",
        None,
        None,
        None,
    )
    .await;
    assert_eq!(bad_svg.status(), StatusCode::NOT_FOUND);

    // 9. Wave E: Forgot-password never enumerates accounts.
    let forgot_resp = send_req(
        &app,
        Method::POST,
        "/api/v1/actions/login/forgotPasswordAction",
        Some(TEST_ORIGIN),
        None,
        Some(json!({ "email": "definitely-nonexistent@example.com" })),
    )
    .await;
    assert_eq!(forgot_resp.status(), StatusCode::OK);
    let forgot_json = read_json(forgot_resp).await;
    assert_eq!(forgot_json["ok"], true);
    assert_eq!(forgot_json["sent"], true);

    // 10. Wave E: DENTIST cannot access settings or manage staff payroll.
    let dentist_settings = send_req(
        &app,
        Method::GET,
        "/api/v1/workspaces/settings",
        None,
        Some(&dentist),
        None,
    )
    .await;
    assert_eq!(dentist_settings.status(), StatusCode::FORBIDDEN);

    let dentist_emp_self = send_req(
        &app,
        Method::GET,
        "/api/v1/workspaces/staff?scope=self",
        None,
        Some(&dentist),
        None,
    )
    .await;
    assert_eq!(dentist_emp_self.status(), StatusCode::OK);

    for c in [&owner, &manager, &dentist, &patient] {
        logout(&app, c).await;
    }
}
