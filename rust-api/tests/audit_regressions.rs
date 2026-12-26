//! End-to-end regressions for credential email, payroll scope and separation,
//! salary authority, serialization retries, staged uploads and R2 objects.
//! The real binary runs as a child process against a local mail/object stub.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{Method, StatusCode, Uri};
use reqwest::header::{COOKIE, ORIGIN, SET_COOKIE};
use serde_json::{Value, json};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const ORIGIN_URL: &str = "http://127.0.0.1:3000";
const JOB_SECRET: &str = "audit-regression-job-secret-0123456789";
const PASSWORD: &str = "demo1234";
const OBJECT: &[u8] = b"%PDF-1.4 stored in r2";

#[derive(Default)]
struct Stub {
    mails: Vec<Value>,
    deleted: Vec<String>,
    mail_unavailable: bool,
}
type Shared = Arc<Mutex<Stub>>;

async fn stub_handler(
    State(stub): State<Shared>,
    method: Method,
    uri: Uri,
    body: Bytes,
) -> (StatusCode, Vec<u8>) {
    let mut stub = stub.lock().unwrap();
    if uri.path().starts_with("/private-bucket/") {
        if method == Method::DELETE {
            stub.deleted.push(uri.path().to_owned());
            return (StatusCode::NO_CONTENT, Vec::new());
        }
        return (StatusCode::OK, OBJECT.to_vec());
    }
    let mail: Value = serde_json::from_slice(&body).unwrap();
    let receipt =
        json!({ "id": mail["id"], "organizationId": mail["organizationId"], "state": "SENT" });
    if uri.path() == "/v1/deliver" {
        stub.mails.push(mail);
        if stub.mail_unavailable {
            return (StatusCode::BAD_GATEWAY, Vec::new());
        }
    }
    (StatusCode::OK, receipt.to_string().into_bytes())
}

struct Server {
    child: Child,
    base: String,
    http: reqwest::Client,
    stub: Shared,
    db: deadpool_postgres::Pool,
    files: std::path::PathBuf,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.files);
    }
}

impl Server {
    async fn start() -> Option<Self> {
        let database_url = std::env::var("DATABASE_URL")
            .ok()
            .filter(|value| !value.trim().is_empty())?;
        let stub = Shared::default();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let stub_url = format!("http://{}", listener.local_addr().unwrap());
        let router = Router::new()
            .fallback(stub_handler)
            .with_state(stub.clone());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let files = std::env::temp_dir().join(format!("cdx-audit-{}-{port}", std::process::id()));
        std::fs::create_dir_all(&files).unwrap();
        let child = Command::new(env!("CARGO_BIN_EXE_codexdentist-api"))
            .env("DATABASE_URL", &database_url)
            .env("NODE_ENV", "test")
            .env(
                "AUTH_SECRET",
                "audit-regression-auth-secret-0123456789abcdef",
            )
            .env("APP_BASE_URL", ORIGIN_URL)
            .env("SESSION_COOKIE_SECURE", "false")
            .env("BIND_ADDR", format!("127.0.0.1:{port}"))
            .env("NO_PROXY", "127.0.0.1")
            .env("no_proxy", "127.0.0.1")
            .env("JOB_SECRET", JOB_SECRET)
            .env("NOTIFICATION_DELIVERY_MODE", "owned-mail")
            .env("OWNED_MAIL_BASE_URL", &stub_url)
            .env("OWNED_MAIL_SIGNING_SECRET", "audit-regression-mail-secret")
            .env("OWNED_MAIL_FROM", "noreply@example.test")
            .env("PATIENT_FILE_STORAGE_DIR", &files)
            .env("R2_ENDPOINT", &stub_url)
            .env("R2_BUCKET_NAME", "private-bucket")
            .env("R2_ACCESS_KEY_ID", "test-key")
            .env("R2_SECRET_ACCESS_KEY", "test-secret")
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let server = Self {
            child,
            base: format!("http://127.0.0.1:{port}/api/v1"),
            http: reqwest::Client::builder().no_proxy().build().unwrap(),
            stub,
            db: codexdentist_api::db::create_pool(&database_url).unwrap(),
            files,
        };
        for _ in 0..100 {
            if server
                .http
                .get(format!("{}/health", server.base))
                .send()
                .await
                .is_ok()
            {
                return Some(server);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("server did not start");
    }

    async fn sql(&self, statement: &str) {
        let db = self.db.get().await.unwrap();
        db.batch_execute(statement).await.unwrap();
    }

    async fn text(&self, query: &str) -> String {
        let db = self.db.get().await.unwrap();
        db.query_one(query, &[]).await.unwrap().get(0)
    }

    async fn post(&self, path: &str, cookie: &str, body: Value) -> (u16, Value) {
        let response = self
            .http
            .post(format!("{}{path}", self.base))
            .header(ORIGIN, ORIGIN_URL)
            .header(COOKIE, cookie)
            .json(&body)
            .send()
            .await
            .unwrap();
        let status = response.status().as_u16();
        (status, response.json().await.unwrap_or(Value::Null))
    }

    async fn get(&self, path: &str, cookie: &str) -> (u16, Vec<u8>) {
        let response = self
            .http
            .get(format!("{}{path}", self.base))
            .header(COOKIE, cookie)
            .send()
            .await
            .unwrap();
        let status = response.status().as_u16();
        (status, response.bytes().await.unwrap().to_vec())
    }

    async fn login(&self, email: &str, password: &str) -> (u16, String) {
        let response = self
            .http
            .post(format!("{}/auth/login", self.base))
            .header(ORIGIN, ORIGIN_URL)
            .json(&json!({ "email": email, "password": password }))
            .send()
            .await
            .unwrap();
        let cookie = response
            .headers()
            .get(SET_COOKIE)
            .map(|value| {
                value
                    .to_str()
                    .unwrap()
                    .split(';')
                    .next()
                    .unwrap()
                    .to_owned()
            })
            .unwrap_or_default();
        (response.status().as_u16(), cookie)
    }

    async fn signed_in(&self, email: &str) -> String {
        let (status, cookie) = self.login(email, PASSWORD).await;
        assert_eq!(status, 200, "login {email}");
        cookie
    }

    async fn job(&self, name: &str) -> Value {
        let response = self
            .http
            .post(format!("{}/jobs/{name}", self.base))
            .bearer_auth(JOB_SECRET)
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status().as_u16(), 200, "job {name}");
        response.json().await.unwrap()
    }

    async fn last_mail_to(&self, recipient: &str) -> Value {
        for _ in 0..50 {
            let found = self
                .stub
                .lock()
                .unwrap()
                .mails
                .iter()
                .rev()
                .find(|mail| mail["recipient"] == recipient)
                .cloned();
            if let Some(mail) = found {
                return mail;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("no email reached {recipient}");
    }

    /// Adds a colleague who shares the seeded demo password.
    async fn add_user(&self, tag: &str, role: &str, clinics: &[&str], salary: i64) -> String {
        let id = format!("audit-{tag}");
        let clinic = clinics[0];
        self.sql(&format!(
            r#"INSERT INTO "User" ("id","organizationId","email","fullName","passwordHash","role","active","mustChangePassword","createdAt","updatedAt")
               SELECT '{id}',"organizationId",'{id}@nhavista.vn','Audit {tag}',"passwordHash",'{role}',true,false,now(),now()
               FROM "User" WHERE "id"='user-owner';
               INSERT INTO "StaffProfile" ("id","organizationId","userId","clinicId","employeeCode","contractType","baseSalary","active","createdAt","updatedAt")
               VALUES ('sp-{id}','org_nhavista','{id}','{clinic}','E-{id}','FULL_TIME',{salary},true,now(),now());"#
        ))
        .await;
        for clinic in clinics {
            self.sql(&format!(
                r#"INSERT INTO "UserClinic" ("userId","clinicId") VALUES ('{id}','{clinic}');"#
            ))
            .await;
        }
        format!("{id}@nhavista.vn")
    }

    /// A clinic of its own keeps parallel tests and the seed data apart.
    async fn add_clinic(&self, id: &str) {
        self.sql(&format!(
            r#"INSERT INTO "Clinic" ("id","organizationId","name","city","address","phone","active","createdAt","updatedAt")
               VALUES ('{id}','org_nhavista','{id}','HCM','1 Test','0900000000',true,now(),now());
               INSERT INTO "UserClinic" ("userId","clinicId") VALUES ('user-owner','{id}');"#
        ))
        .await;
    }
}

fn unique(prefix: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("{prefix}{:x}", nanos % 0xffff_ffff_ffff)
}

fn token_in(mail: &Value) -> String {
    let body = mail["body"].as_str().unwrap();
    let marker = format!("{ORIGIN_URL}/reset-password?token=");
    let start = body.find(&marker).expect("link in email") + marker.len();
    body[start..].split_whitespace().next().unwrap().to_owned()
}

macro_rules! server_or_skip {
    () => {
        match Server::start().await {
            Some(server) => server,
            None => {
                eprintln!("skipping DB integration test: DATABASE_URL not set");
                return;
            }
        }
    };
}

#[tokio::test]
async fn password_emails_carry_a_working_link_that_is_never_stored() {
    let server = server_or_skip!();
    let owner = server.signed_in("owner@nhavista.vn").await;
    let tag = unique("mail");
    let email = server.add_user(&tag, "DENTIST", &["hcm-q1"], 0).await;
    let user_id = format!("audit-{tag}");

    let (status, body) = server
        .post(
            "/actions/settings/createStaffPasswordSetupLinkAction",
            &owner,
            json!({ "userId": user_id }),
        )
        .await;
    assert_eq!((status, &body["status"]), (200, &json!("sent")));
    assert_eq!(
        server.login(&email, PASSWORD).await.0,
        200,
        "a link must not lock the account"
    );
    let setup_token = token_in(&server.last_mail_to(&email).await);

    let latest = format!(
        r#"SELECT "status"::text || '|' || "body" FROM "Notification"
           WHERE "userId"='{user_id}' ORDER BY "createdAt" DESC LIMIT 1"#
    );
    let stored = server.text(&latest).await;
    assert!(stored.starts_with("SENT|"), "{stored}");
    assert!(!stored.contains("token=") && !stored.contains(&setup_token));

    let reset = json!({ "token": setup_token, "password": "New-Pass-2026!", "confirmPassword": "New-Pass-2026!" });
    let path = "/actions/reset-password/resetPasswordAction";
    let (status, body) = server.post(path, "", reset.clone()).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(server.login(&email, "New-Pass-2026!").await.0, 200);
    assert_ne!(server.post(path, "", reset).await.0, 200, "single use");

    // Self-service reset while the gateway cannot confirm: never resent blindly,
    // resolved later from the gateway's own record.
    server.stub.lock().unwrap().mails.clear();
    server.stub.lock().unwrap().mail_unavailable = true;
    let forgot = "/actions/login/forgotPasswordAction";
    assert_eq!(
        server.post(forgot, "", json!({ "email": email })).await.0,
        200
    );
    let reset_token = token_in(&server.last_mail_to(&email).await);
    for _ in 0..50 {
        if server.text(&latest).await.starts_with("PROCESSING|") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    server.stub.lock().unwrap().mail_unavailable = false;
    server.job("notifications").await;
    let stored = server.text(&latest).await;
    assert!(stored.starts_with("SENT|"), "{stored}");
    let attempts = server
        .stub
        .lock()
        .unwrap()
        .mails
        .iter()
        .filter(|mail| mail["recipient"] == email.as_str())
        .count();
    assert_eq!(attempts, 1);
    let reset = json!({ "token": reset_token, "password": "Other-Pass-2026!", "confirmPassword": "Other-Pass-2026!" });
    assert_eq!(server.post(path, "", reset).await.0, 200);
}

#[tokio::test]
async fn payroll_scope_overlap_and_separation_are_enforced() {
    let server = server_or_skip!();
    let clinic = unique("pay");
    server.add_clinic(&clinic).await;
    let tag = unique("mgr");
    let manager_email = server
        .add_user(&tag, "CLINIC_MANAGER", &[&clinic, "hn-tayho"], 26_000_000)
        .await;
    server
        .sql(&format!(
            r#"INSERT INTO "AttendanceLog" ("id","organizationId","clinicId","staffProfileId","clockInAt","createdAt","updatedAt")
               VALUES ('att-{tag}','org_nhavista','{clinic}','sp-audit-{tag}','2020-03-10 02:00',now(),now());"#
        ))
        .await;
    let owner = server.signed_in("owner@nhavista.vn").await;
    let manager = server.signed_in(&manager_email).await;
    let (status, _) = server
        .post(
            "/auth/switch-clinic",
            &manager,
            json!({ "clinicId": clinic }),
        )
        .await;
    assert_eq!(status, 200);

    let create = "/actions/staff/createPayrollRunFromAccrualsAction";
    let run = |clinic: &str, start: &str, end: &str| json!({ "clinicId": clinic, "periodStart": start, "periodEnd": end, "includeBaseSalary": true });
    let act = |id: &str| json!({ "payrollRunId": id });

    // Organization-wide payroll belongs to roles that manage every clinic.
    let all = run("all", "2020-02-01", "2020-02-29");
    assert_eq!(server.post(create, &manager, all.clone()).await.0, 403);
    let policy = json!({ "clinicId": "all", "taxPercent": "0" });
    assert_eq!(
        server
            .post(
                "/actions/staff/updatePayrollPolicyAction",
                &manager,
                policy.clone()
            )
            .await
            .0,
        403
    );
    let csv = json!({ "csvText": "scope_key,tax_percent\nall,50" });
    assert_eq!(
        server
            .post("/actions/staff/importPayrollPoliciesAction", &manager, csv)
            .await
            .0,
        400
    );
    let (status, body) = server.post(create, &owner, all).await;
    assert_eq!(status, 201, "{body}");
    let org_run = body["id"].as_str().unwrap().to_owned();
    let export = format!("/staff/payroll-export?runId={org_run}");
    assert_eq!(server.get(&export, &manager).await.0, 404);
    assert_eq!(server.get(&export, &owner).await.0, 200);
    for action in ["approvePayrollRunAction", "voidPayrollRunAction"] {
        let path = format!("/actions/staff/{action}");
        assert_eq!(server.post(&path, &manager, act(&org_run)).await.0, 404);
    }
    let (_, workspace) = server.get("/workspaces/staff", &manager).await;
    let workspace: Value = serde_json::from_slice(&workspace).unwrap();
    assert_eq!(workspace["canManageAllClinics"], false);
    assert!(
        workspace["payrollRuns"]
            .as_array()
            .unwrap()
            .iter()
            .all(|entry| entry["id"] != org_run.as_str())
    );

    // Two simultaneous requests for one period: base salary is paid once.
    let march = run(&clinic, "2020-03-01", "2020-03-31");
    let (first, second) = tokio::join!(
        server.post(create, &manager, march.clone()),
        server.post(create, &manager, march)
    );
    let mut statuses = [first.0, second.0];
    statuses.sort_unstable();
    assert_eq!(statuses, [201, 409]);
    let clinic_run = [first.1, second.1]
        .iter()
        .find_map(|body| body["id"].as_str().map(str::to_owned))
        .unwrap();
    let overlap = run("all", "2020-03-05", "2020-04-30");
    let (status, _) = server.post(create, &owner, overlap).await;
    assert_eq!(status, 409, "organization-wide run overlaps a clinic run");

    // The manager's own pay needs an Owner.
    let approve = "/actions/staff/approvePayrollRunAction";
    let pay = "/actions/staff/markPayrollRunPaidAction";
    assert_eq!(
        server.post(approve, &manager, act(&clinic_run)).await.0,
        403
    );
    assert_eq!(server.post(approve, &owner, act(&clinic_run)).await.0, 200);
    assert_eq!(server.post(pay, &manager, act(&clinic_run)).await.0, 403);

    // Voiding releases the period.
    let void = "/actions/staff/voidPayrollRunAction";
    assert_eq!(server.post(void, &manager, act(&clinic_run)).await.0, 200);
    let again = run(&clinic, "2020-03-01", "2020-03-31");
    let (status, body) = server.post(create, &manager, again).await;
    assert_eq!(status, 201, "{body}");
    for id in [org_run.as_str(), body["id"].as_str().unwrap()] {
        assert_eq!(server.post(void, &owner, act(id)).await.0, 200);
    }
}

#[tokio::test]
async fn managers_cannot_raise_their_own_or_a_superior_salary() {
    let server = server_or_skip!();
    let clinic = unique("sal");
    server.add_clinic(&clinic).await;
    let tag = unique("boss");
    let staff = unique("den");
    let manager_email = server
        .add_user(&tag, "CLINIC_MANAGER", &[&clinic], 1000)
        .await;
    server.add_user(&staff, "DENTIST", &[&clinic], 1000).await;
    let manager = server.signed_in(&manager_email).await;
    let owner = server.signed_in("owner@nhavista.vn").await;
    let own_id = format!("audit-{tag}");
    let staff_id = format!("audit-{staff}");
    let path = "/actions/settings/updateStaffProfileAction";
    let edit = |id: &str, salary: &str| json!({ "userId": id, "fullName": "Audit", "clinicId": clinic, "baseSalary": salary });

    for (cookie, id, salary, expected) in [
        (&manager, own_id.as_str(), "99000000", 403),
        (&manager, own_id.as_str(), "", 403),
        (&manager, own_id.as_str(), "1000", 200),
        (&manager, "user-owner", "99000000", 403),
        (&manager, staff_id.as_str(), "2000", 200),
        (&owner, own_id.as_str(), "3000", 200),
    ] {
        let (status, body) = server.post(path, cookie, edit(id, salary)).await;
        assert_eq!(status, expected, "{id} {salary}: {body}");
    }
}

#[tokio::test]
async fn concurrent_invoices_all_succeed_with_distinct_numbers() {
    let server = server_or_skip!();
    let owner = server.signed_in("owner@nhavista.vn").await;
    for size in [2_usize, 10] {
        let tasks: Vec<_> = (0..size)
            .map(|index| {
                let patient = ["patient-minh-anh", "patient-quoc-bao"][index % 2];
                let request = server
                    .http
                    .post(format!(
                        "{}/actions/billing/createInvoiceAction",
                        server.base
                    ))
                    .header(ORIGIN, ORIGIN_URL)
                    .header(COOKIE, &owner)
                    .json(&json!({ "patientId": patient, "amount": "100000" }));
                tokio::spawn(async move { request.send().await.unwrap().status().as_u16() })
            })
            .collect();
        for task in tasks {
            assert_eq!(task.await.unwrap(), 201, "burst of {size}");
        }
    }
    let duplicates = server
        .text(r#"SELECT (count(*) - count(DISTINCT "invoiceNo"))::text FROM "Invoice""#)
        .await;
    assert_eq!(duplicates, "0");
}

#[tokio::test]
async fn simultaneous_payroll_reads_create_missing_profiles_once() {
    let server = server_or_skip!();
    let clinic = unique("prof");
    server.add_clinic(&clinic).await;
    let tag = unique("new");
    for index in 0..4 {
        let id = format!("{tag}-{index}");
        server.add_user(&id, "HYGIENIST", &[&clinic], 0).await;
        server
            .sql(&format!(
                r#"DELETE FROM "StaffProfile" WHERE "id"='sp-audit-{id}'"#
            ))
            .await;
    }
    // The next generated employee code is already in use by someone else.
    server
        .sql(&format!(
            r#"INSERT INTO "StaffProfile" ("id","organizationId","userId","clinicId","employeeCode","contractType","active","createdAt","updatedAt")
               SELECT 'taken-{tag}','org_nhavista','audit-{tag}-3','{clinic}',
                      'NV' || lpad((count(*) + 2)::text, 6, '0'),'FULL_TIME',true,now(),now()
               FROM "StaffProfile" WHERE "organizationId"='org_nhavista'
               ON CONFLICT DO NOTHING;"#
        ))
        .await;
    let owner = server.signed_in("owner@nhavista.vn").await;
    let reads: Vec<_> = (0..6)
        .map(|_| {
            let request = server
                .http
                .get(format!("{}/workspaces/staff", server.base))
                .header(COOKIE, &owner);
            tokio::spawn(async move { request.send().await.unwrap().status().as_u16() })
        })
        .collect();
    for read in reads {
        assert_eq!(read.await.unwrap(), 200);
    }
    let profiles = server
        .text(&format!(
            r#"SELECT count(*)::text FROM "StaffProfile" WHERE "userId" LIKE 'audit-{tag}-%'"#
        ))
        .await;
    assert_eq!(profiles, "4");
}

#[tokio::test]
async fn uploads_are_staged_and_r2_objects_stay_readable_and_purgeable() {
    let server = server_or_skip!();
    let owner = server.signed_in("owner@nhavista.vn").await;
    // Hand-built multipart keeps the client dependency features unchanged.
    let boundary = "auditboundary";
    let form = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"patientId\"\r\n\r\npatient-minh-anh\r\n\
         --{boundary}\r\nContent-Disposition: form-data; name=\"title\"\r\n\r\nAudit upload\r\n\
         --{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.pdf\"\r\nContent-Type: application/pdf\r\n\r\n%PDF-1.4\n%%EOF\r\n--{boundary}--\r\n"
    );
    let response = server
        .http
        .post(format!(
            "{}/actions/patient-files/uploadPatientFileAction",
            server.base
        ))
        .header(ORIGIN, ORIGIN_URL)
        .header(COOKIE, &owner)
        .header(
            "content-type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(form)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status().as_u16(), 201);
    let body: Value = response.json().await.unwrap();
    let file_id = body["fileId"].as_str().unwrap();
    let state = server
        .text(&format!(
            r#"SELECT "state" || '|' || "committedPatientFileId" FROM "PatientFileObjectStage" WHERE "targetPatientFileId"='{file_id}'"#
        ))
        .await;
    assert_eq!(state, format!("COMMITTED|{file_id}"));

    let id = unique("r2file");
    let key = format!("patient-files/org/{id}.pdf");
    server
        .sql(&format!(
            r#"INSERT INTO "PatientFile" ("id","organizationId","clinicId","patientId","category","title","url","fileName","mimeType","sourceType","storageProvider","storageKey","virusScanStatus","createdAt","updatedAt")
               VALUES ('{id}','org_nhavista','hcm-q1','patient-minh-anh','DOCUMENT','R2','/patient-files/{id}','r2.pdf','application/pdf','R2_UPLOAD','r2','{key}','CLEAN',now(),now());
               INSERT INTO "PatientFilePurgeManifest" ("id","organizationId","storageProvider","storageKey","state","availableAt","createdAt","updatedAt")
               VALUES ('pm-{id}','org_nhavista','r2','{key}','PENDING','2020-01-01',now(),now());"#
        ))
        .await;
    let (status, bytes) = server.get(&format!("/patient-files/{id}"), &owner).await;
    assert_eq!((status, bytes.as_slice()), (200, OBJECT));
    server.job("patient-file-gc").await;
    assert_eq!(
        server
            .text(&format!(
                r#"SELECT "state" FROM "PatientFilePurgeManifest" WHERE "id"='pm-{id}'"#
            ))
            .await,
        "DELETED"
    );
    assert!(
        server
            .stub
            .lock()
            .unwrap()
            .deleted
            .contains(&format!("/private-bucket/{key}"))
    );
}

/// Rows written before the Rust server may hold NULL in list columns. They read
/// as an empty list; one such row must not take a whole screen down.
#[tokio::test]
async fn unset_list_columns_read_as_empty_lists() {
    let server = server_or_skip!();
    let id = unique("unset-list");
    server
        .sql(&format!(
            r#"INSERT INTO "Patient" ("id","organizationId","clinicId","fullName","phone","updatedAt")
                 SELECT '{id}',"organizationId","id",'Synthetic','{id}',now()
                   FROM "Clinic" WHERE "id"='hcm-q1';
               INSERT INTO "PatientJourneyState" ("id","organizationId","clinicId","patientId","updatedAt")
                 SELECT '{id}',"organizationId","clinicId","id",now() FROM "Patient" WHERE "id"='{id}';
               INSERT INTO "FormTemplate" ("id","organizationId","type","code","name","version","schema","updatedAt")
                 SELECT '{id}',"organizationId",'CONSENT','{id}','Synthetic','1','{{}}',now() FROM "Patient" WHERE "id"='{id}';
               INSERT INTO "PatientForm" ("id","organizationId","clinicId","patientId","templateId","formNo","updatedAt")
                 SELECT '{id}',"organizationId","clinicId","id",'{id}','{id}',now() FROM "Patient" WHERE "id"='{id}';
               INSERT INTO "MedicationCatalogItem" ("id","organizationId","code","genericName","updatedAt")
                 SELECT '{id}',"organizationId",'{id}','Synthetic',now() FROM "Patient" WHERE "id"='{id}';"#
        ))
        .await;

    let owner = server.signed_in("owner@nhavista.vn").await;
    let mut broken = Vec::new();
    for view in ["patients", "clinical", "journey", "forms", "pharmacy"] {
        let (status, _) = server
            .get(&format!("/workspaces/{view}?patientId={id}"), &owner)
            .await;
        if status != 200 {
            broken.push((view, status));
        }
    }
    server
        .sql(&format!(
            r#"DELETE FROM "PatientForm" WHERE "id"='{id}';
               DELETE FROM "FormTemplate" WHERE "id"='{id}';
               DELETE FROM "MedicationCatalogItem" WHERE "id"='{id}';
               DELETE FROM "PatientJourneyState" WHERE "id"='{id}';
               DELETE FROM "Patient" WHERE "id"='{id}';"#
        ))
        .await;
    assert!(broken.is_empty(), "unset lists broke {broken:?}");
}
