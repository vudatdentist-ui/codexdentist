#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::header::{
    CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, COOKIE, HOST, HeaderName, ORIGIN,
    REFERRER_POLICY, SET_COOKIE, X_CONTENT_TYPE_OPTIONS, X_FRAME_OPTIONS,
};
use axum::http::{Method, Request, Response, StatusCode};
use codexdentist_api::config::{AppConfig, TrustedProxyProvider};
use codexdentist_api::db::create_pool;
use codexdentist_api::permissions::{
    ALL_ACTIONS, ALL_ROLES, ALL_VIEWS, AppRole, RoleAssignment, RoleContext, ViewKey,
    can_access_view, can_perform_action, can_use_all_clinics,
};
use codexdentist_api::security::{LoginRateLimiter, verify_password};
use codexdentist_api::session::{
    AppSession, AppSessionClinic, sign_session_cookie, verify_session_cookie,
};
use codexdentist_api::{AppState, build_router};
use serde_json::{Value, json};
use std::env;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;
use tower::ServiceExt;
use zeroize::Zeroizing;

const TEST_ORIGIN: &str = "http://127.0.0.1:8080";
const TEST_HOST: &str = "127.0.0.1:8080";
const TEST_AUTH_SECRET: &str = "test-auth-secret-with-at-least-32-characters";

fn test_config(database_url: String) -> AppConfig {
    AppConfig {
        is_production: false,
        database_url: Zeroizing::new(database_url),
        auth_secret: Zeroizing::new(TEST_AUTH_SECRET.to_owned()),
        bind_addr: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 8080),
        app_base_url: TEST_ORIGIN.to_owned(),
        app_root_domain: "codexdentist.com".to_owned(),
        trusted_proxy: TrustedProxyProvider::None,
        static_ui_dir: None,
        session_cookie_secure: false,
        super_admin_emails: Vec::new(),
        patient_file_storage_dir: None,
        durable_files_required: false,
        self_hosted: false,
    }
}

fn db_app() -> Option<(Router, AppState)> {
    let database_url = env::var("DATABASE_URL").ok()?;
    if database_url.trim().is_empty() {
        return None;
    }
    let config = test_config(database_url);
    let pool = create_pool(config.database_url.as_str()).unwrap();
    let state = AppState::new(config, pool);
    let router = build_router(state.clone());
    Some((router, state))
}

async fn send_json(
    app: &Router,
    method: Method,
    path: &str,
    origin: Option<&str>,
    cookie: Option<&str>,
    body: Option<Value>,
) -> Response<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header(HOST, TEST_HOST);

    if let Some(origin_val) = origin {
        builder = builder.header(ORIGIN, origin_val);
    }
    if let Some(cookie_val) = cookie {
        builder = builder.header(COOKIE, cookie_val);
    }

    let req = if let Some(payload) = body {
        builder
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(payload.to_string()))
            .unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    };

    app.clone().oneshot(req).await.unwrap()
}

async fn read_json(response: Response<Body>) -> Value {
    let bytes = to_bytes(response.into_body(), 2 * 1024 * 1024)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

fn header_str(response: &Response<Body>, name: HeaderName) -> Option<&str> {
    response.headers().get(name).and_then(|v| v.to_str().ok())
}

fn extract_cookie_pair(response: &Response<Body>) -> String {
    let set_cookie = header_str(response, SET_COOKIE).unwrap();
    assert!(set_cookie.contains("HttpOnly"));
    assert!(set_cookie.contains("SameSite=Lax"));
    assert!(set_cookie.contains("Path=/"));
    set_cookie.split(';').next().unwrap().to_owned()
}

async fn login_as(app: &Router, email: &str, password: &str) -> (String, Value) {
    let response = send_json(
        app,
        Method::POST,
        "/api/v1/auth/login",
        Some(TEST_ORIGIN),
        None,
        Some(json!({ "email": email, "password": password })),
    )
    .await;
    assert_eq!(
        response.status(),
        StatusCode::OK,
        "login failed for {email}"
    );
    let cookie = extract_cookie_pair(&response);
    let body = read_json(response).await;
    assert_eq!(body["ok"], true);
    (cookie, body)
}

#[test]
fn cookie_signing_matches_node_auth_vector_and_rejects_tampering() {
    let expected_node_cookie = "eyJzZXNzaW9uSWQiOiIwMTIzNDU2Nzg5YWJjZGVmMDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWYwMTIzNDU2Nzg5YWJjZGVmIiwidXNlcklkIjoidXNlci1vd25lciIsImVtYWlsIjoib3duZXJAbmhhdmlzdGEudm4iLCJmdWxsTmFtZSI6Ik5ndXllbiBMYW4gQW5oIiwicm9sZSI6Ik9XTkVSIiwicm9sZXMiOlsiT1dORVIiXSwicm9sZUFzc2lnbm1lbnRzIjpbeyJyb2xlIjoiT1dORVIiLCJvcmdhbml6YXRpb25JZCI6Im9yZ19uaGF2aXN0YSIsImNsaW5pY0lkIjpudWxsfV0sIm9yZ2FuaXphdGlvbklkIjoib3JnX25oYXZpc3RhIiwib3JnYW5pemF0aW9uTmFtZSI6Ik5oYVZpc3RhIERlbnRhbCIsIm9yZ2FuaXphdGlvblNsdWciOiJuaGF2aXN0YSIsIm9yZ2FuaXphdGlvbkRvbWFpbiI6Im5oYXZpc3RhLmNvZGV4ZGVudGlzdC5jb20iLCJpc0RlbW8iOmZhbHNlLCJ3b3Jrc3BhY2VFeHBpcmVzQXQiOm51bGwsImNsaW5pY0lkcyI6WyJoY20tcTEiLCJobi10YXlobyJdLCJjbGluaWNzIjpbeyJpZCI6ImhjbS1xMSIsIm5hbWUiOiJTYWlnb24gRGlzdHJpY3QgMSIsImNpdHkiOiJIbyBDaGkgTWluaCBDaXR5In0seyJpZCI6ImhuLXRheWhvIiwibmFtZSI6IkhhIE5vaSBUYXkgSG8iLCJjaXR5IjoiSGEgTm9pIn1dLCJhY3RpdmVDbGluaWNJZCI6bnVsbCwiZXhwaXJlc0F0IjoxOTAwMDAwMDAwMDAwfQ.eP9AGIY340dbmkW2s0ZH9FhWiuvNbE5BimtcIs4SQWY";

    let session = AppSession {
        session_id: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".to_owned(),
        user_id: "user-owner".to_owned(),
        email: "owner@nhavista.vn".to_owned(),
        full_name: "Nguyen Lan Anh".to_owned(),
        role: AppRole::Owner,
        roles: vec![AppRole::Owner],
        role_assignments: vec![RoleAssignment {
            role: AppRole::Owner,
            organization_id: "org_nhavista".to_owned(),
            clinic_id: None,
        }],
        organization_id: "org_nhavista".to_owned(),
        organization_name: "NhaVista Dental".to_owned(),
        organization_slug: Some("nhavista".to_owned()),
        organization_domain: Some("nhavista.codexdentist.com".to_owned()),
        is_demo: false,
        workspace_expires_at: None,
        clinic_ids: vec!["hcm-q1".to_owned(), "hn-tayho".to_owned()],
        clinics: vec![
            AppSessionClinic {
                id: "hcm-q1".to_owned(),
                name: "Saigon District 1".to_owned(),
                city: "Ho Chi Minh City".to_owned(),
            },
            AppSessionClinic {
                id: "hn-tayho".to_owned(),
                name: "Ha Noi Tay Ho".to_owned(),
                city: "Ha Noi".to_owned(),
            },
        ],
        active_clinic_id: None,
        expires_at: 1_900_000_000_000,
    };

    let signed = sign_session_cookie(&session, TEST_AUTH_SECRET).unwrap();
    assert_eq!(signed, expected_node_cookie);
    assert_eq!(
        verify_session_cookie(expected_node_cookie, TEST_AUTH_SECRET),
        Some(session)
    );
    let wrong = verify_session_cookie(expected_node_cookie, "different-secret-32-chars-minimum");
    assert!(wrong.is_none());
}

#[test]
fn password_and_rbac_invariants_hold() {
    let hash_310k = "pbkdf2_sha256$310000$0123456789abcdef0123456789abcdef$c6121d22f30305704a0909551887b14f1e42cd8c0ad18476f393b5e66c6c9075";
    let hash_600k = "pbkdf2_sha256$600000$0123456789abcdef0123456789abcdef$90786d104b9d6b1a6871a44e1b4ab36e116228f573f1d945b7e48c3fe43e8c68";
    assert!(verify_password("demo1234", hash_310k));
    assert!(verify_password("demo1234", hash_600k));
    assert!(!verify_password("bad-password", hash_310k));

    assert_eq!(ALL_ROLES.len(), 8);
    assert_eq!(ALL_VIEWS.len(), 22);
    assert_eq!(ALL_ACTIONS.len(), 33);

    for role in ALL_ROLES {
        let ctx = RoleContext {
            legacy_role: role,
            roles: &[role],
            role_assignments: &[],
            organization_id: "org_nhavista",
            active_clinic_id: Some("hcm-q1"),
        };
        for view in ALL_VIEWS {
            assert_eq!(
                can_access_view(ctx, view),
                view.allowed_roles().contains(&role)
            );
        }
        for action in ALL_ACTIONS {
            assert_eq!(
                can_perform_action(ctx, action),
                action.allowed_roles().contains(&role)
            );
        }
    }

    let scoped = vec![RoleAssignment {
        role: AppRole::ClinicManager,
        organization_id: "org_nhavista".to_owned(),
        clinic_id: Some("hcm-q1".to_owned()),
    }];
    let other_clinic_ctx = RoleContext {
        legacy_role: AppRole::Owner,
        roles: &[AppRole::Owner],
        role_assignments: &scoped,
        organization_id: "org_nhavista",
        active_clinic_id: Some("hn-tayho"),
    };
    assert!(!can_access_view(other_clinic_ctx, ViewKey::Dashboard));
    assert!(!can_use_all_clinics(other_clinic_ctx));

    let limiter = LoginRateLimiter::new(2, Duration::from_secs(60), 4);
    assert!(
        limiter
            .check_and_record("10.0.0.1", "user@example.com")
            .is_ok()
    );
    assert!(
        limiter
            .check_and_record("10.0.0.1", "user@example.com")
            .is_ok()
    );
    assert!(
        limiter
            .check_and_record("10.0.0.1", "user@example.com")
            .is_err()
    );
}

#[tokio::test]
async fn health_readiness_and_csrf_middleware_integration() {
    let Some((app, _state)) = db_app() else {
        eprintln!("skipping DB integration test: DATABASE_URL not set");
        return;
    };

    let health_resp = send_json(&app, Method::GET, "/api/v1/health", None, None, None).await;
    assert_eq!(health_resp.status(), StatusCode::OK);
    assert_eq!(header_str(&health_resp, CACHE_CONTROL), Some("no-store"));
    assert_eq!(
        header_str(&health_resp, X_CONTENT_TYPE_OPTIONS),
        Some("nosniff")
    );
    assert_eq!(header_str(&health_resp, X_FRAME_OPTIONS), Some("DENY"));
    assert_eq!(
        header_str(&health_resp, REFERRER_POLICY),
        Some("same-origin")
    );
    let health_json = read_json(health_resp).await;
    assert_eq!(health_json["status"], "ok");
    assert_eq!(health_json["runtime"], "rust");

    let ready_resp = send_json(&app, Method::GET, "/api/v1/readiness", None, None, None).await;
    assert_eq!(ready_resp.status(), StatusCode::OK);
    let ready_json = read_json(ready_resp).await;
    assert_eq!(ready_json["status"], "ok");
    assert_eq!(ready_json["runtime"], "rust");
    assert!(ready_json["appliedMigrations"].as_i64().unwrap() > 0);

    // Missing Origin must be rejected on mutating requests.
    let missing_origin = send_json(
        &app,
        Method::POST,
        "/api/v1/auth/login",
        None,
        None,
        Some(json!({ "email": "owner@nhavista.vn", "password": "demo1234" })),
    )
    .await;
    assert_eq!(missing_origin.status(), StatusCode::FORBIDDEN);
    let missing_body = read_json(missing_origin).await;
    assert_eq!(missing_body["error"], "csrf_origin_mismatch");

    // Foreign Origin must be rejected on mutating requests.
    let foreign_origin = send_json(
        &app,
        Method::POST,
        "/api/v1/auth/login",
        Some("https://evil.example"),
        None,
        Some(json!({ "email": "owner@nhavista.vn", "password": "demo1234" })),
    )
    .await;
    assert_eq!(foreign_origin.status(), StatusCode::FORBIDDEN);

    // Unauthenticated protected endpoints must return 401.
    let unauth_me = send_json(&app, Method::GET, "/api/v1/auth/me", None, None, None).await;
    assert_eq!(unauth_me.status(), StatusCode::UNAUTHORIZED);

    let unauth_dash = send_json(
        &app,
        Method::GET,
        "/api/v1/workspaces/dashboard",
        None,
        None,
        None,
    )
    .await;
    assert_eq!(unauth_dash.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn end_to_end_owner_auth_clinic_switch_workspaces_and_logout() {
    let Some((app, state)) = db_app() else {
        eprintln!("skipping DB integration test: DATABASE_URL not set");
        return;
    };

    let (owner_cookie, login_body) = login_as(&app, "owner@nhavista.vn", "demo1234").await;
    assert_eq!(login_body["session"]["role"], "OWNER");
    assert_eq!(login_body["session"]["organizationId"], "org_nhavista");
    assert!(login_body["session"]["activeClinicId"].is_null());

    let me_resp = send_json(
        &app,
        Method::GET,
        "/api/v1/auth/me",
        None,
        Some(&owner_cookie),
        None,
    )
    .await;
    assert_eq!(me_resp.status(), StatusCode::OK);
    let me_json = read_json(me_resp).await;
    assert_eq!(me_json["session"]["email"], "owner@nhavista.vn");
    assert_eq!(me_json["session"]["role"], "OWNER");

    // OWNER can access dashboard and task-inbox.
    let dash_resp = send_json(
        &app,
        Method::GET,
        "/api/v1/workspaces/dashboard",
        None,
        Some(&owner_cookie),
        None,
    )
    .await;
    assert_eq!(dash_resp.status(), StatusCode::OK);
    let dash_json = read_json(dash_resp).await;
    assert_eq!(dash_json["source"], "database");
    assert_eq!(dash_json["metrics"].as_array().unwrap().len(), 4);
    assert_eq!(dash_json["flow"].as_array().unwrap().len(), 5);
    assert!(!dash_json["clinicSummaries"].as_array().unwrap().is_empty());
    assert_eq!(dash_json["risks"].as_array().unwrap().len(), 5);

    let inbox_resp = send_json(
        &app,
        Method::GET,
        "/api/v1/workspaces/task-inbox",
        None,
        Some(&owner_cookie),
        None,
    )
    .await;
    assert_eq!(inbox_resp.status(), StatusCode::OK);
    let inbox_json = read_json(inbox_resp).await;
    assert_eq!(inbox_json["source"], "database");
    assert_eq!(inbox_json["canMutate"], true);

    // Cross-tenant / nonexistent clinic switch is denied (IDOR protection).
    let bad_switch = send_json(
        &app,
        Method::POST,
        "/api/v1/auth/switch-clinic",
        Some(TEST_ORIGIN),
        Some(&owner_cookie),
        Some(json!({ "clinicId": "foreign-org-clinic-999" })),
    )
    .await;
    assert_eq!(bad_switch.status(), StatusCode::FORBIDDEN);

    // Valid clinic switch succeeds and rotates the signed cookie.
    let switch_resp = send_json(
        &app,
        Method::POST,
        "/api/v1/auth/switch-clinic",
        Some(TEST_ORIGIN),
        Some(&owner_cookie),
        Some(json!({ "clinicId": "hcm-q1" })),
    )
    .await;
    assert_eq!(switch_resp.status(), StatusCode::OK);
    let rotated_cookie = extract_cookie_pair(&switch_resp);
    let switch_json = read_json(switch_resp).await;
    assert_eq!(switch_json["session"]["activeClinicId"], "hcm-q1");

    // Verify /auth/me reflects DB-persisted activeClinicId.
    let me_after_switch = send_json(
        &app,
        Method::GET,
        "/api/v1/auth/me",
        None,
        Some(&rotated_cookie),
        None,
    )
    .await;
    assert_eq!(me_after_switch.status(), StatusCode::OK);
    let me_after_json = read_json(me_after_switch).await;
    assert_eq!(me_after_json["session"]["activeClinicId"], "hcm-q1");

    // Logout must invalidate the DB session so reusing the old cookie returns 401.
    let logout_resp = send_json(
        &app,
        Method::POST,
        "/api/v1/auth/logout",
        Some(TEST_ORIGIN),
        Some(&rotated_cookie),
        None,
    )
    .await;
    assert_eq!(logout_resp.status(), StatusCode::OK);
    let clear_cookie = header_str(&logout_resp, SET_COOKIE).unwrap();
    assert!(clear_cookie.contains("Max-Age=0"));

    let me_after_logout = send_json(
        &app,
        Method::GET,
        "/api/v1/auth/me",
        None,
        Some(&rotated_cookie),
        None,
    )
    .await;
    assert_eq!(me_after_logout.status(), StatusCode::UNAUTHORIZED);

    // Verify AuditLog captured login_success, switch_clinic, and logout.
    let db = state.pool.get().await.unwrap();
    let audit_count: i64 = db
        .query_one(
            r#"SELECT COUNT(*)::bigint
               FROM "AuditLog"
               WHERE "organizationId" = 'org_nhavista'
                 AND "actorId" = 'user-owner'
                 AND "action" IN ('auth.login_success', 'auth.switch_clinic', 'auth.logout')"#,
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert!(audit_count >= 3);
}

#[tokio::test]
async fn rbac_and_clinic_isolation_denied_for_dentist_and_patient() {
    let Some((app, _state)) = db_app() else {
        eprintln!("skipping DB integration test: DATABASE_URL not set");
        return;
    };

    // DENTIST is assigned only to hcm-q1 and cannot view dashboard.
    let (dentist_cookie, dentist_login) = login_as(&app, "dentist@nhavista.vn", "demo1234").await;
    assert_eq!(dentist_login["session"]["role"], "DENTIST");
    assert_eq!(dentist_login["session"]["activeClinicId"], "hcm-q1");

    let dentist_dash = send_json(
        &app,
        Method::GET,
        "/api/v1/workspaces/dashboard",
        None,
        Some(&dentist_cookie),
        None,
    )
    .await;
    assert_eq!(dentist_dash.status(), StatusCode::FORBIDDEN);

    // DENTIST cannot switch to unassigned clinic hn-tayho or escalate to all clinics (null).
    let dentist_other_clinic = send_json(
        &app,
        Method::POST,
        "/api/v1/auth/switch-clinic",
        Some(TEST_ORIGIN),
        Some(&dentist_cookie),
        Some(json!({ "clinicId": "hn-tayho" })),
    )
    .await;
    assert_eq!(dentist_other_clinic.status(), StatusCode::FORBIDDEN);

    let dentist_all_clinics = send_json(
        &app,
        Method::POST,
        "/api/v1/auth/switch-clinic",
        Some(TEST_ORIGIN),
        Some(&dentist_cookie),
        Some(json!({ "clinicId": null })),
    )
    .await;
    assert_eq!(dentist_all_clinics.status(), StatusCode::FORBIDDEN);

    // DENTIST task-inbox must only expose hcm-q1 clinics.
    let dentist_inbox = send_json(
        &app,
        Method::GET,
        "/api/v1/workspaces/task-inbox",
        None,
        Some(&dentist_cookie),
        None,
    )
    .await;
    assert_eq!(dentist_inbox.status(), StatusCode::OK);
    let dentist_inbox_json = read_json(dentist_inbox).await;
    assert_eq!(dentist_inbox_json["canMutate"], true);
    let clinic_ids: Vec<&str> = dentist_inbox_json["clinics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(clinic_ids, vec!["hcm-q1"]);

    // PATIENT cannot view dashboard and has canMutate == false in task-inbox.
    let (patient_cookie, patient_login) = login_as(&app, "patient@nhavista.vn", "demo1234").await;
    assert_eq!(patient_login["session"]["role"], "PATIENT");

    let patient_dash = send_json(
        &app,
        Method::GET,
        "/api/v1/workspaces/dashboard",
        None,
        Some(&patient_cookie),
        None,
    )
    .await;
    assert_eq!(patient_dash.status(), StatusCode::FORBIDDEN);

    let patient_inbox = send_json(
        &app,
        Method::GET,
        "/api/v1/workspaces/task-inbox",
        None,
        Some(&patient_cookie),
        None,
    )
    .await;
    assert_eq!(patient_inbox.status(), StatusCode::OK);
    let patient_inbox_json = read_json(patient_inbox).await;
    assert_eq!(patient_inbox_json["canMutate"], false);

    // Clean up test sessions.
    let _ = send_json(
        &app,
        Method::POST,
        "/api/v1/auth/logout",
        Some(TEST_ORIGIN),
        Some(&dentist_cookie),
        None,
    )
    .await;
    let _ = send_json(
        &app,
        Method::POST,
        "/api/v1/auth/logout",
        Some(TEST_ORIGIN),
        Some(&patient_cookie),
        None,
    )
    .await;
}

#[tokio::test]
async fn wave_a_workspaces_rbac_and_shapes() {
    let Some((app, _state)) = db_app() else {
        eprintln!("skipping DB integration test: DATABASE_URL not set");
        return;
    };

    let (owner_cookie, _) = login_as(&app, "owner@nhavista.vn", "demo1234").await;
    let (dentist_cookie, _) = login_as(&app, "dentist@nhavista.vn", "demo1234").await;
    let (patient_cookie, _) = login_as(&app, "patient@nhavista.vn", "demo1234").await;

    // 1. Patients workspace (with amountDue for OWNER, omitted for DENTIST, forbidden for PATIENT)
    let owner_patients = send_json(
        &app,
        Method::GET,
        "/api/v1/workspaces/patients?includeAmountDue=true",
        None,
        Some(&owner_cookie),
        None,
    )
    .await;
    assert_eq!(owner_patients.status(), StatusCode::OK);
    let owner_patients_json = read_json(owner_patients).await;
    assert_eq!(owner_patients_json["source"], "database");
    assert!(
        !owner_patients_json["patients"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(owner_patients_json["amountDueByPatient"].is_object());

    let dentist_patients = send_json(
        &app,
        Method::GET,
        "/api/v1/workspaces/patients?includeAmountDue=true",
        None,
        Some(&dentist_cookie),
        None,
    )
    .await;
    assert_eq!(dentist_patients.status(), StatusCode::OK);
    let dentist_patients_json = read_json(dentist_patients).await;
    assert!(dentist_patients_json.get("amountDueByPatient").is_none());

    let patient_patients = send_json(
        &app,
        Method::GET,
        "/api/v1/workspaces/patients",
        None,
        Some(&patient_cookie),
        None,
    )
    .await;
    assert_eq!(patient_patients.status(), StatusCode::FORBIDDEN);

    // 2. Staff directory (OWNER & DENTIST allowed, PATIENT forbidden)
    let owner_staff = send_json(
        &app,
        Method::GET,
        "/api/v1/workspaces/staff-directory",
        None,
        Some(&owner_cookie),
        None,
    )
    .await;
    assert_eq!(owner_staff.status(), StatusCode::OK);
    let owner_staff_json = read_json(owner_staff).await;
    assert!(!owner_staff_json.as_array().unwrap().is_empty());

    let patient_staff = send_json(
        &app,
        Method::GET,
        "/api/v1/workspaces/staff-directory",
        None,
        Some(&patient_cookie),
        None,
    )
    .await;
    assert_eq!(patient_staff.status(), StatusCode::FORBIDDEN);

    // 3. Schedule workspace (today & all scopes; PATIENT forbidden)
    let owner_sched = send_json(
        &app,
        Method::GET,
        "/api/v1/workspaces/schedule?scope=all",
        None,
        Some(&owner_cookie),
        None,
    )
    .await;
    assert_eq!(owner_sched.status(), StatusCode::OK);
    let owner_sched_json = read_json(owner_sched).await;
    assert_eq!(owner_sched_json["source"], "database");
    assert!(!owner_sched_json["providers"].as_array().unwrap().is_empty());

    let patient_sched = send_json(
        &app,
        Method::GET,
        "/api/v1/workspaces/schedule",
        None,
        Some(&patient_cookie),
        None,
    )
    .await;
    assert_eq!(patient_sched.status(), StatusCode::FORBIDDEN);

    // 4. Services workspace (OWNER canMutate+canDelete, DENTIST read-only, PATIENT forbidden)
    let owner_svc = send_json(
        &app,
        Method::GET,
        "/api/v1/workspaces/services",
        None,
        Some(&owner_cookie),
        None,
    )
    .await;
    assert_eq!(owner_svc.status(), StatusCode::OK);
    let owner_svc_json = read_json(owner_svc).await;
    assert_eq!(owner_svc_json["source"], "database");
    assert_eq!(owner_svc_json["canMutate"], true);
    assert_eq!(owner_svc_json["canDelete"], true);

    let dentist_svc = send_json(
        &app,
        Method::GET,
        "/api/v1/workspaces/services",
        None,
        Some(&dentist_cookie),
        None,
    )
    .await;
    assert_eq!(dentist_svc.status(), StatusCode::OK);
    let dentist_svc_json = read_json(dentist_svc).await;
    assert_eq!(dentist_svc_json["canMutate"], false);
    assert_eq!(dentist_svc_json["canDelete"], false);

    let patient_svc = send_json(
        &app,
        Method::GET,
        "/api/v1/workspaces/services",
        None,
        Some(&patient_cookie),
        None,
    )
    .await;
    assert_eq!(patient_svc.status(), StatusCode::FORBIDDEN);

    // 5. Reports workspace (OWNER allowed, DENTIST & PATIENT forbidden)
    let owner_rep = send_json(
        &app,
        Method::GET,
        "/api/v1/workspaces/reports?from=2026-01-01&to=2026-12-31",
        None,
        Some(&owner_cookie),
        None,
    )
    .await;
    assert_eq!(owner_rep.status(), StatusCode::OK);
    let owner_rep_json = read_json(owner_rep).await;
    assert_eq!(owner_rep_json["source"], "database");
    assert_eq!(owner_rep_json["trend"].as_array().unwrap().len(), 7);
    assert_eq!(owner_rep_json["aging"].as_array().unwrap().len(), 5);
    assert_eq!(owner_rep_json["signals"].as_array().unwrap().len(), 6);

    let dentist_rep = send_json(
        &app,
        Method::GET,
        "/api/v1/workspaces/reports",
        None,
        Some(&dentist_cookie),
        None,
    )
    .await;
    assert_eq!(dentist_rep.status(), StatusCode::FORBIDDEN);

    let patient_rep = send_json(
        &app,
        Method::GET,
        "/api/v1/workspaces/reports",
        None,
        Some(&patient_cookie),
        None,
    )
    .await;
    assert_eq!(patient_rep.status(), StatusCode::FORBIDDEN);

    for cookie in [&owner_cookie, &dentist_cookie, &patient_cookie] {
        let _ = send_json(
            &app,
            Method::POST,
            "/api/v1/auth/logout",
            Some(TEST_ORIGIN),
            Some(cookie),
            None,
        )
        .await;
    }
}

#[tokio::test]
async fn direct_root_aliases_and_static_spa_routing_work_without_db() {
    let unique = format!("codexdentist_router_spa_test_{}", std::process::id());
    let temp_dir = env::temp_dir().join(unique);
    let _ = std::fs::remove_dir_all(&temp_dir);
    std::fs::create_dir_all(temp_dir.join("assets")).unwrap();
    std::fs::write(
        temp_dir.join("index.html"),
        "<!doctype html><html><body>CodexDentist SPA</body></html>",
    )
    .unwrap();
    std::fs::write(temp_dir.join("assets/main.js"), "console.log('spa');").unwrap();

    let mut cfg = test_config("postgresql://postgres:postgres@127.0.0.1:5432/unused".to_owned());
    cfg.static_ui_dir = Some(temp_dir.clone());
    let pool = create_pool(cfg.database_url.as_str()).unwrap();
    let app = build_router(AppState::new(cfg, pool));

    // 1. Direct /api/health works and includes CSP + no-store
    let health_resp = send_json(&app, Method::GET, "/api/health", None, None, None).await;
    assert_eq!(health_resp.status(), StatusCode::OK);
    assert_eq!(header_str(&health_resp, CACHE_CONTROL), Some("no-store"));
    let csp = header_str(&health_resp, CONTENT_SECURITY_POLICY).unwrap();
    assert!(csp.contains("script-src 'self'"));
    assert!(csp.contains("frame-ancestors 'none'"));
    let health_json = read_json(health_resp).await;
    assert_eq!(health_json["status"], "ok");

    // 2. Direct /api/lab/cases POST enforces CSRF origin check
    let lab_no_origin = send_json(
        &app,
        Method::POST,
        "/api/lab/cases",
        None,
        None,
        Some(json!({})),
    )
    .await;
    assert_eq!(lab_no_origin.status(), StatusCode::FORBIDDEN);
    let lab_body = read_json(lab_no_origin).await;
    assert_eq!(lab_body["error"], "csrf_origin_mismatch");

    // 3. Direct /api/jobs/recalls POST bypasses CSRF origin check (uses JOB_SECRET)
    let job_no_origin = send_json(
        &app,
        Method::POST,
        "/api/jobs/recalls",
        None,
        None,
        Some(json!({})),
    )
    .await;
    let job_body = read_json(job_no_origin).await;
    assert_ne!(job_body["error"], "csrf_origin_mismatch");

    // 4. Unknown /api/* and /api/v1/* return JSON 404 (not index.html)
    for unknown in ["/api/does-not-exist", "/api/v1/does-not-exist"] {
        let res = send_json(&app, Method::GET, unknown, None, None, None).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        let body = read_json(res).await;
        assert_eq!(body["error"], "not_found");
    }

    // 5. Root download/export aliases are mounted (return 401 unauthorized, not SPA HTML)
    for root_alias in [
        "/patient-files/file_1",
        "/accounting-attachments/entry_1",
        "/learning-assets/asset_1",
        "/staff-avatars/user_1",
        "/billing/export",
        "/reports/export",
        "/settings/source-commission-export",
        "/staff/payroll-export",
        "/staff/payroll-policy-export",
    ] {
        let res = send_json(&app, Method::GET, root_alias, None, None, None).await;
        assert_eq!(
            res.status(),
            StatusCode::UNAUTHORIZED,
            "expected 401 for root alias {root_alias}"
        );
    }

    // 6. Static asset & SPA fallback serve files with CSP header
    let spa_res = send_json(&app, Method::GET, "/dashboard", None, None, None).await;
    assert_eq!(spa_res.status(), StatusCode::OK);
    assert!(header_str(&spa_res, CONTENT_SECURITY_POLICY).is_some());
    assert_eq!(
        header_str(&spa_res, CACHE_CONTROL),
        Some("no-cache, no-store, must-revalidate")
    );
    let spa_bytes = to_bytes(spa_res.into_body(), 64 * 1024).await.unwrap();
    assert!(
        String::from_utf8(spa_bytes.to_vec())
            .unwrap()
            .contains("CodexDentist SPA")
    );

    let _ = std::fs::remove_dir_all(&temp_dir);
}
