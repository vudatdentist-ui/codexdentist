use super::*;
use axum::body::{Body, to_bytes};
use tower::ServiceExt;

#[test]
fn database_boundary() {
    let live = "thegnebd_codexdentist";
    let host = "172.16.3.2";
    let origin = "https://codexdentist.com";
    assert_eq!(
        database_host("app_copy", "cd_test", "", "", false),
        Some("127.0.0.1".into())
    );
    assert_eq!(
        database_host("app_copy", "cd_test", host, origin, true),
        None
    );
    assert_eq!(
        database_host(live, "cd_rust", host, origin, true),
        Some(host.into())
    );
    for bad in [
        "",
        "127.0.0.1",
        "8.8.8.8",
        "db",
        "localhost",
        "169.254.169.254",
    ] {
        assert_eq!(database_host(live, "cd_rust", bad, origin, true), None);
    }
    assert_eq!(database_host(live, "cd_rust", host, origin, false), None);
    assert_eq!(database_host(live, "cd_rust", host, "", true), None);
    assert_eq!(database_host(live, "postgres", host, origin, true), None);
    assert_eq!(database_host("other", "cd_rust", host, origin, true), None);
}

async fn request(app: &Router, path: &str, cookie: &str, form: Option<&str>) -> Response {
    let mut req = Request::builder()
        .uri(path)
        .header("host", "127.0.0.1:3187")
        .header("cookie", cookie);
    if form.is_some() {
        req = req
            .method("POST")
            .header("origin", "http://127.0.0.1:3187")
            .header("content-type", "application/x-www-form-urlencoded");
    }
    app.clone()
        .oneshot(
            req.body(Body::from(form.unwrap_or_default().to_owned()))
                .unwrap(),
        )
        .await
        .unwrap()
}
async fn login(app: &Router, user: &str) -> String {
    let form = format!("email={user}%40example.invalid&password=clinic_fixture");
    let res = request(app, "/login", "", Some(&form)).await;
    assert_eq!(res.status(), 303);
    let cookie = res.headers()["set-cookie"].to_str().unwrap();
    assert!(cookie.contains("SameSite=Strict") && cookie.contains("HttpOnly"));
    cookie.split(';').next().unwrap().to_owned()
}
async fn html_body(app: &Router, path: &str, cookie: &str) -> String {
    let r = request(app, path, cookie, None).await;
    assert_eq!(r.status(), 200, "{path}");
    assert_eq!(r.headers()["cache-control"], "private, no-store");
    String::from_utf8(to_bytes(r.into_body(), 1_000_000).await.unwrap().to_vec()).unwrap()
}
#[tokio::test]
async fn language_preference() {
    let app = router(pool().unwrap());
    let response = request(
        &app,
        "/language",
        "",
        Some("lang=en&back=%2Fpatients%3FpatientId%3Dp002"),
    )
    .await;
    assert_eq!(response.status(), 303);
    assert_eq!(response.headers()["location"], "/patients?patientId=p002");
    assert!(
        response.headers()["set-cookie"]
            .to_str()
            .unwrap()
            .contains("cd_lang=en;")
    );
    for form in [
        "lang=en&back=%2F%2Fexample.invalid",
        "lang=en&back=%2F%5Cexample.invalid",
        "lang=en&back=https%3A%2F%2Fexample.invalid",
        "lang=zz&back=%2Flogin",
        "lang=en&back=%2Flogin%0A",
    ] {
        assert_eq!(
            request(&app, "/language", "", Some(form)).await.status(),
            400
        );
    }
    for (path, title) in [
        ("/reset-password", "Set password"),
        ("/signup", "30-day trial"),
        ("/features", "Clinic workflows"),
        ("/", "From booking to follow-up"),
    ] {
        let body = html_body(&app, path, "cd_lang=en").await;
        assert!(
            body.contains(title) && body.contains("Tiếng Việt"),
            "{path}"
        );
    }
    let (en, vi) = tokio::join!(
        html_body(&app, "/login", "cd_lang=en"),
        html_body(&app, "/login", "cd_lang=vi")
    );
    assert!(
        en.contains(r#"<html lang="en">"#) && en.contains("Sign in") && !en.contains("Đăng nhập")
    );
    assert!(
        vi.contains(r#"<html lang="vi">"#) && vi.contains("Đăng nhập") && !vi.contains("Sign in")
    );
}

#[tokio::test]
async fn clinic_workflows() {
    assert_eq!(env::var("PGDATABASE").as_deref(), Ok("app_copy"));
    assert_eq!(env::var("PGUSER").as_deref(), Ok("cd_test"));
    let app = router(pool().unwrap());
    assert_eq!(request(&app, "/patients", "", None).await.status(), 303);
    let global = login(&app, "globalowner").await;
    let create_org = "clinic=North&slug=north-branch&city=Hanoi&owner=Doctor&email=initialowner%40example.invalid";
    let onboard = async |session: &str| {
        request(&app, "/settings/organizations", session, Some(create_org)).await
    };
    assert_eq!(onboard(&global).await.status(), 403);
    if env::var("SUPER_ADMIN_EMAILS").as_deref() == Ok("reserved@example.invalid") {
        let platform = login(&app, "reserved").await;
        let key = token(onboard(&platform).await).await;
        assert_eq!(onboard(&platform).await.status(), 409);
        let setup = format!("code={key}&password=clinic_fixture&confirmation=clinic_fixture");
        let activate = async || {
            request(&app, "/reset-password", "", Some(&setup))
                .await
                .status()
        };
        assert_eq!(activate().await, 303);
        assert_eq!(activate().await, 403);
        let fresh = login(&app, "initialowner").await;
        let page = html_body(&app, "/patients", &fresh).await;
        assert!(page.contains("North") && !page.contains("An Bình"));
    }
    let choices = html_body(&app, "/clinics", &global).await;
    assert!(choices.contains("Đà Nẵng") && !choices.contains("Hà Nội"));
    assert_eq!(
        request(&app, "/clinics", &global, Some("clinic=a"))
            .await
            .status(),
        403
    );
    assert_eq!(
        request(
            &app,
            "/login",
            "",
            Some("email=revokedowner%40example.invalid&password=clinic_fixture")
        )
        .await
        .status(),
        403
    );
    let health = request(&app, "/api/health", "", None).await;
    assert_eq!(health.status(), 200);
    let report: serde_json::Value =
        serde_json::from_slice(&to_bytes(health.into_body(), 512).await.unwrap()).unwrap();
    assert_eq!(
        report,
        serde_json::json!({"status":"ok","database":"ok","schema":"ok"})
    );
    let hostile = Request::builder()
        .method("POST")
        .uri("/logout")
        .header("host", "127.0.0.1:3187")
        .header("origin", "https://example.invalid")
        .body(Body::empty())
        .unwrap();
    assert_eq!(app.clone().oneshot(hostile).await.unwrap().status(), 403);
    assert_eq!(
        request(
            &app,
            "/login",
            "",
            Some("email=owner%40example.invalid&password=wrong")
        )
        .await
        .status(),
        403
    );
    for path in ["/", "/features", "/signup"] {
        assert_eq!(request(&app, path, "", None).await.status(), 200)
    }
    if crate::signup::enabled() {
        let email = format!("{}@example.invalid", &auth::id().unwrap()[..16]);
        let form = format!(
            "clinic=Trial&owner=Doctor&city=Hanoi&email={email}&password=clinic_fixture&confirmation=clinic_fixture"
        );
        let register = async |s: &str| request(&app, "/signup", "", Some(s)).await;
        assert_eq!(
            register(&form.replace("confirmation=clinic_fixture", "confirmation=wrong"))
                .await
                .status(),
            400
        );
        assert_eq!(
            register(&form.replace(&email, "owner@example.invalid"))
                .await
                .status(),
            409
        );
        if let Ok(list) = std::env::var("SUPER_ADMIN_EMAILS")
            && list == "reserved@example.invalid"
        {
            assert_eq!(register(&form.replace(&email, &list)).await.status(), 409);
        }
        let (a, b) = tokio::join!(register(&form), register(&form));
        let (ok, duplicate) = if a.status() == 303 { (a, b) } else { (b, a) };
        assert_eq!(ok.status(), 303);
        assert_eq!(duplicate.status(), 409);
        let cookie = ok.headers()["set-cookie"]
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap();
        let isolated = html_body(&app, "/patients", cookie).await;
        assert!(isolated.contains("Trial") && !isolated.contains("An Bình"));
        assert_eq!(
            request(&app, "/journey?patient=p001", cookie, None)
                .await
                .status(),
            403
        );
        let db = pool().unwrap().get().await.unwrap();
        let verified:bool=db.query_one(r#"SELECT count(*)=2 AND bool_and(o."trialEndsAt" BETWEEN now()+interval '29 days' AND now()+interval '30 days')
        FROM "Organization" o JOIN "User" u ON u."organizationId"=o.id JOIN "Clinic" c ON c."organizationId"=o.id JOIN "Chair" ch ON ch."clinicId"=c.id WHERE u.email=$1"#,&[&email]).await.unwrap().get(0);
        assert!(verified);
        let defaults = db
            .query_one(
                r#"SELECT
            (SELECT count(*) FROM "InventoryItem" i WHERE i."organizationId"=u."organizationId"),
            (SELECT count(*) FROM "InventoryLot" l JOIN "InventoryItem" i ON i.id=l."itemId"
             WHERE i."organizationId"=u."organizationId" AND l."organizationId"=i."organizationId"
             AND i."lotTracked" AND l."quantityOnHand"=i."onHandQuantity" AND l."expiresAt">now()),
            (SELECT count(*) FROM "LearningContent" c WHERE c."organizationId"=u."organizationId"
             AND c."authorId"=u.id AND c.active AND c."publishedAt"<=now()),
            (SELECT count(*) FROM "FormTemplate" f WHERE f."organizationId"=u."organizationId"
             AND f."createdById"=u.id AND f.active AND f."requiresSignature"
             AND f.code IN ('CONSENT-TX','MED-HX','FIN-POL') AND f.version='1.0')
            FROM "User" u WHERE u.email=$1"#,
                &[&email],
            )
            .await
            .unwrap();
        assert_eq!(
            [0, 1, 2, 3].map(|n| defaults.get::<_, i64>(n)),
            [17, 5, 3, 3]
        );
        assert!(
            html_body(&app, "/inventory", cookie)
                .await
                .contains("Bông cuộn nha khoa")
        );
        assert!(
            html_body(&app, "/learning", cookie)
                .await
                .contains("Checklist chuẩn bị nội nha")
        );
        let catalog=db.query_one(r#"SELECT count(DISTINCT s.id),count(st.id),count(DISTINCT r.id),
            count(DISTINCT c.id),count(DISTINCT p.id)
            FROM "User" u JOIN "ServiceCatalogItem" s ON s."organizationId"=u."organizationId"
            JOIN "ServiceCategory" c ON c.id=s."categoryId" AND c."organizationId"=u."organizationId"
            JOIN "ServicePrice" p ON p."serviceId"=s.id AND p."organizationId"=u."organizationId" AND p.price=s."defaultPrice"
            JOIN "ServiceStep" st ON st."serviceId"=s.id AND st."organizationId"=u."organizationId"
            JOIN "ServiceCompensationRule" r ON r.id=s."defaultCompensationRuleId" AND r."organizationId"=u."organizationId"
            WHERE u.email=$1 AND (SELECT count(*) FROM "ServiceCompensationPoolRule" pool
                WHERE pool."ruleId"=r.id AND (SELECT sum("sharePercent") FROM "ServiceCompensationShare"
                WHERE "poolRuleId"=pool.id)=100)=2"#,&[&email]).await.unwrap();
        assert_eq!(
            [0, 1, 2, 3, 4].map(|n| catalog.get::<_, i64>(n)),
            [52, 299, 4, 11, 52]
        );
        let pharmacy=db.query_one(r#"SELECT count(DISTINCT m.id),count(DISTINCT t.id),count(i.id)
            FROM "User" u JOIN "MedicationCatalogItem" m ON m."organizationId"=u."organizationId"
            LEFT JOIN "PrescriptionTemplateItem" i ON i."medicationId"=m.id
            LEFT JOIN "PrescriptionTemplate" t ON t.id=i."templateId" AND t."organizationId"=u."organizationId"
            AND t."createdById"=u.id WHERE u.email=$1"#,&[&email]).await.unwrap();
        assert_eq!([0, 1, 2].map(|n| pharmacy.get::<_, i64>(n)), [31, 12, 25]);
        salary_flow(&app, cookie).await;
        let relogin = login(&app, email.split('@').next().unwrap()).await;
        assert!(
            html_body(&app, "/dashboard", &relogin)
                .await
                .contains("Trial")
        );
    } else {
        assert_eq!(request(&app, "/signup", "", Some("")).await.status(), 403)
    }
    let owner = login(&app, "owner").await;
    let staff = login(&app, "staff").await;
    if std::env::var("SUPER_ADMIN_EMAILS").is_ok() {
        accounts(&app, &owner, &staff).await;
    }
    let portal = login(&app, "portal").await;
    let patient_view = html_body(&app, "/patient-app", &format!("{portal}; cd_lang=en")).await;
    assert!(
        patient_view.contains("Treatment plans")
            && patient_view.contains("Bảo Minh")
            && !patient_view.contains("An Bình")
    );
    for path in [
        "/patients",
        "/billing",
        "/journey?patient=p002",
        "/schedule",
        "/reports",
        "/forms",
        "/pharmacy",
    ] {
        assert_eq!(request(&app, path, &portal, None).await.status(), 403);
    }
    assert_eq!(
        request(&app, "/patient-app", &owner, None).await.status(),
        403
    );
    assert_eq!(
        request(&app, "/patient-files/local-test", &portal, None)
            .await
            .status(),
        403
    );
    assert_eq!(
        request(&app, "/patient-files/absent", &owner, None)
            .await
            .status(),
        403
    );
    let files = html_body(&app, "/journey?patient=p001", &owner).await;
    assert!(files.contains("Synthetic"));
    let download = request(&app, "/patient-files/local-test", &owner, None).await;
    if cfg!(target_os = "linux") && std::env::var_os("CD_PRIVATE_ROOT").is_some() {
        assert_eq!(download.status(), 200);
        assert_eq!(download.headers()["cache-control"], "private, no-store");
        assert!(
            download.headers()["content-disposition"]
                .to_str()
                .unwrap()
                .starts_with("attachment")
        );
        assert_eq!(
            to_bytes(download.into_body(), 64).await.unwrap().as_ref(),
            b"synthetic"
        );
    } else {
        assert_eq!(download.status(), 503)
    }
    let record = html_body(&app, "/journey?patient=p001", &owner).await;
    assert!(
        record.contains("chart-admin")
            && record.contains("ARCH_BOTH")
            && record.contains("TOOTH_GROUP")
            && record.contains("Dịch vụ từ thư viện")
            && record.contains("chart-timeline")
            && record.contains("Còn phải thu")
    );
    let restricted = html_body(&app, "/journey?patient=p001", &staff).await;
    assert!(!restricted.contains("Còn phải thu"));
    assert!(record.contains("data-event=\"billing\""));
    assert!(!restricted.contains("data-event=\"billing\""));
    let receipts = html_body(&app, "/journey?patient=p001&kind=billing", &owner).await;
    assert!(
        receipts.contains("data-event=\"billing\"") && !receipts.contains("data-event=\"service\"")
    );
    let denied = html_body(&app, "/journey?patient=p001&kind=billing", &staff).await;
    assert!(!denied.contains("data-event=\"billing\""));
    assert_eq!(
        request(&app, "/journey?patient=p001&kind=bad", &owner, None)
            .await
            .status(),
        400
    );
    let only = html_body(&app, "/journey?patient=p001&kind=appointment", &owner).await;
    assert!(!only.contains("data-event=\"service\"") && !only.contains("data-event=\"progress\""));
    patient_files(&app, &owner, &staff, &portal).await;
    let visit = html_body(
        &app,
        "/journey?patientId=p001",
        &format!("{staff}; cd_lang=en"),
    )
    .await;
    assert!(
        visit.contains("Patient files")
            && visit.contains("Treatment timeline")
            && visit.contains("Internal discussion")
    );
    assert_eq!(
        request(&app, "/journey?patientId=p001&files=20001", &owner, None)
            .await
            .status(),
        400
    );
    let comment = auth::id().unwrap();
    let message =
        format!("patient=p001&id={comment}&body={comment}PrivateNote%3Cb%3E&file_local-test=on");
    let send = async |cookie: &str, data: &str| {
        request(&app, "/journey/comment", cookie, Some(data))
            .await
            .status()
            .as_u16()
    };
    assert_eq!(send(&portal, &message).await, 403);
    assert_eq!(send(&staff, &message.replace("p001", "p002")).await, 403);
    assert_eq!(send(&staff, &message.replace("p001", "p003")).await, 403);
    assert_eq!(
        send(&staff, &format!("patient=p001&id={comment}")).await,
        400
    );
    let (a, b) = tokio::join!(send(&staff, &message), send(&staff, &message));
    assert!(matches!((a, b), (303, 409) | (409, 303)));
    let page = html_body(&app, "/journey?patient=p001", &owner).await;
    assert_eq!(
        page.matches(&format!("{comment}PrivateNote&lt;b&gt;"))
            .count(),
        1
    );
    assert!(page.contains("Tệp · Synthetic"));
    assert!(
        !html_body(&app, "/journey?patient=p002", &owner)
            .await
            .contains("PrivateNote")
    );
    let own = html_body(&app, "/patient-app?patient=p001", &portal).await;
    assert!(
        own.contains("Bảo Minh")
            && own.contains("Portal Plan")
            && !own.contains("Private Plan")
            && !own.contains("An Bình")
    );
    let act = async |data: &str| {
        request(&app, "/patient-app", &portal, Some(data))
            .await
            .status()
            .as_u16()
    };
    assert_eq!(act("kind=plan&id=theirs&version=0").await, 409);
    let consent_id = auth::id().unwrap();
    let agree = format!("kind=consent&id={consent_id}&confirm=yes");
    assert_eq!(act(&agree).await, 303);
    assert_eq!(act(&agree).await, 409);
    for (kind, id, label) in [
        ("appointment", "request", "Xác nhận lịch hẹn"),
        ("plan", "mine", "Chấp nhận kế hoạch"),
    ] {
        if own.contains(label) {
            let rev = own
                .split(&format!("name=\"id\" value=\"{id}\""))
                .nth(1)
                .unwrap()
                .split("name=\"version\" value=\"")
                .nth(1)
                .unwrap()
                .split('"')
                .next()
                .unwrap();
            let accept = format!("kind={kind}&id={id}&version={rev}");
            assert_eq!(act(&accept).await, 303);
            assert_eq!(act(&accept).await, 409);
        }
    }
    let current = html_body(&app, "/patient-app", &portal).await;
    assert!(
        current.contains("Đã xác nhận")
            && current.contains("Đã chấp nhận")
            && current.contains("Đã đồng ý")
    );
    for route in [
        "patients",
        "billing",
        "schedule",
        "journey",
        "treatment",
        "clinical",
    ] {
        let link = format!("/{route}?patientId=p002");
        let view = html_body(&app, &link, &owner).await;
        if matches!(route, "patients" | "billing") {
            assert!(
                view.contains(r#"<h2 class="name">Bảo Minh</h2>"#),
                "{route}"
            );
        } else {
            assert!(view.contains("Bảo Minh"), "{route}");
        }
        assert_eq!(
            request(&app, &format!("/{route}?patientId=p004"), &owner, None)
                .await
                .status(),
            403,
            "{route}"
        );
    }
    assert_eq!(
        request(&app, "/patients?patientId=p002&id=p001", &owner, None)
            .await
            .status(),
        400
    );
    let english = format!("{owner}; cd_lang=en");
    for route in ["patients", "billing", "schedule"] {
        for q in ["AN%20BINH", "Bi%CC%80nh", "0900000000"] {
            let page = html_body(&app, &format!("/{route}?q={q}"), &owner).await;
            assert!(page.contains("An Bình"), "{route}");
            assert!(!page.contains("Bảo Minh"));
        }
        for q in ["%25", "%5F", "%5C", "%CC%80", "chi%20nhanh", "to%20chuc"] {
            let page = html_body(&app, &format!("/{route}?q={q}"), &owner).await;
            assert!(!page.contains("Chi nhánh khác") && !page.contains("Tổ chức khác"));
            assert!(!page.contains("An Bình") && !page.contains("Bảo Minh"));
        }
    }
    let search_db = pool().unwrap().get().await.unwrap();
    let check = search_db.query_one("SELECT cd_search.fold('ĐẶNG Thị HƯƠNG'),has_schema_privilege(current_user,'cd_search','CREATE')", &[]).await.unwrap();
    assert_eq!(check.get::<_, &str>(0), "dang thi huong");
    assert!(!check.get::<_, bool>(1));
    let directory = search_db
        .prepare(include_str!("patients.sql"))
        .await
        .unwrap();
    use tokio_postgres::types::Type;
    assert_eq!(directory.params(), crate::patients::DIRECTORY_TYPES);
    for field in ["minimum", "due", "paid", "current_page"] {
        assert!(
            directory
                .columns()
                .iter()
                .any(|c| c.name() == field && c.type_() == &Type::INT8)
        );
    }
    assert!(search_db.query_one("SELECT NOT has_table_privilege(current_user,'public.\"Patient\"','DELETE') AND NOT has_any_column_privilege(current_user,'public.\"AuditLog\"','UPDATE')", &[]).await.unwrap().get::<_,bool>(0));
    drop(search_db);
    for path in ["/patients?id=p001", "/billing?id=p001"] {
        let en = html_body(&app, path, &english).await;
        assert_eq!(
            en.matches("Remaining due <strong>2.000.000 ₫</strong>")
                .count(),
            2
        );
        assert!(en.contains("An Bình") && en.contains("2.000.000 ₫") && en.contains("Sign out"));
        assert!(!en.contains("Còn phải thu"));
        let view = html_body(&app, path, &owner).await;
        assert_eq!(view.matches("2.000.000 ₫").count(), 2);
        assert!(!view.contains("Chi nhánh khác") && !view.contains("Tổ chức khác"));
    }
    assert_eq!(
        request(&app, "/patients?id=p004", &owner, None)
            .await
            .status(),
        403
    );
    assert_eq!(request(&app, "/billing", &staff, None).await.status(), 403);
    for denied in [&staff, &portal] {
        assert_eq!(
            request(&app, "/billing/export", denied, None)
                .await
                .status(),
            403
        );
    }
    assert!(
        !html_body(&app, "/patients", &staff)
            .await
            .contains("Còn phải thu")
    );
    assert!(
        html_body(&app, "/schedule?patient=p001", &staff)
            .await
            .contains("Ghế 1")
    );
    let inventory = html_body(&app, "/inventory?q=VT01", &owner).await;
    assert!(
        inventory.contains("Găng tay")
            && inventory.contains("LOT01")
            && inventory.contains("Nhập mua")
    );
    assert!(
        !html_body(&app, "/inventory", &owner)
            .await
            .contains("Vật tư Huế")
    );
    for path in ["/dashboard", "/reports", "/inventory"] {
        let _ = html_body(&app, path, &owner).await;
        assert_eq!(request(&app, path, &staff, None).await.status(), 403);
    }
    let total:i64=pool().unwrap().get().await.unwrap().query_one(r#"SELECT (100*coalesce(sum(amount),0))::bigint FROM "Receipt"
    WHERE "clinicId"='a' AND method<>'credit_balance' AND ("receivedAt"+interval '7 hours')::date
    BETWEEN date_trunc('month',now() AT TIME ZONE 'Asia/Ho_Chi_Minh')::date AND (now() AT TIME ZONE 'Asia/Ho_Chi_Minh')::date"#,&[]).await.unwrap().get(0);
    assert!(
        html_body(&app, "/reports?from=2025-02-30", &owner)
            .await
            .contains(&billing::exact(total))
    );
    assert!(
        html_body(&app, "/journey?patient=p001", &staff)
            .await
            .contains("Dịch vụ s1")
    );
    assert_eq!(
        request(&app, "/journey?patient=p003", &owner, None)
            .await
            .status(),
        403
    );
    let note = "patient=p001&subjective=Example&objective=&assessment=%3Cb%3Etest%3C%2Fb%3E&plan=&prognosis=&confirm=yes";
    assert_eq!(
        request(
            &app,
            "/clinical",
            &staff,
            Some(&note.replace("p001", "p004"))
        )
        .await
        .status(),
        403
    );
    assert_eq!(
        request(&app, "/clinical", &staff, Some(note))
            .await
            .status(),
        303
    );
    let history = html_body(&app, "/journey?patient=p001", &staff).await;
    assert!(history.contains("Đã khóa") && history.contains("&lt;b&gt;test&lt;/b&gt;"));
    locations(&app, &owner, &staff).await;
    assert_eq!(
        request(&app, "/staff/payroll-policy-export", &staff, None)
            .await
            .status(),
        403
    );
    announcements(&app, &owner, &staff, &portal).await;
    work_items(&app, &staff, &owner, &portal).await;
    clinical_records(&app, &staff, &portal, &history).await;
    let epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let intake = format!(
        "name=Minh+Anh&phone=08{epoch}&birth=2000-02-29&source=ZALO&reason=Test&alert=&email=&guardian=&national=&gender=&address="
    );
    assert_eq!(
        request(&app, "/patients", &staff, Some(&intake))
            .await
            .status(),
        403
    );
    assert_eq!(
        request(
            &app,
            "/patients",
            &owner,
            Some(&intake.replace("2000-", "2001-"))
        )
        .await
        .status(),
        400
    );
    let created = request(&app, "/patients", &owner, Some(&intake)).await;
    assert_eq!(created.status(), 303);
    assert!(
        html_body(
            &app,
            created.headers()["location"].to_str().unwrap(),
            &owner
        )
        .await
        .contains("29/02/2000")
    );
    assert_eq!(
        request(&app, "/patients", &owner, Some(&intake))
            .await
            .status(),
        409
    );
    assert_eq!(request(&app, "/services", &staff, None).await.status(), 403);
    let service = format!(
        "code=KT{epoch}&name=Exam&english=&category=basic&price=250000&minutes=25&target=TOOTH"
    );
    let write = async |body: &str| {
        request(&app, "/services", &owner, Some(body))
            .await
            .status()
            .as_u16()
    };
    assert_eq!(
        request(&app, "/services", &staff, Some(&service))
            .await
            .status(),
        403
    );
    assert_eq!(write(&service.replace("basic", "outside")).await, 403);
    assert_eq!(write(&service).await, 303);
    assert_eq!(write(&service).await, 409);
    let catalog = html_body(&app, &format!("/services?q=KT{epoch}"), &owner).await;
    let value = |name: &str| {
        catalog
            .split(&format!("name=\"{name}\" value=\""))
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap()
    };
    assert!(catalog.contains("id=\"menu-search\""));
    assert!(catalog.contains("class=\"utility\"") && catalog.contains("class=\"account\""));
    assert_eq!(write(&service.replace("KT", "REMOVE")).await, 303);
    let unused = pool()
        .unwrap()
        .get()
        .await
        .unwrap()
        .query_one(
            r#"SELECT id,xmin::text FROM "ServiceCatalogItem" WHERE code=$1"#,
            &[&format!("REMOVE{epoch}")],
        )
        .await
        .unwrap();
    let remove = format!(
        "id={}&version={}&confirm=yes",
        unused.get::<_, &str>(0),
        unused.get::<_, &str>(1)
    );
    let delete = async |who: &str, body: &str| {
        request(&app, "/services/remove", who, Some(body))
            .await
            .status()
            .as_u16()
    };
    assert_eq!(delete(&staff, &remove).await, 403);
    assert_eq!(delete(&owner, &remove.replace("yes", "no")).await, 400);
    let (first, second) = tokio::join!(delete(&owner, &remove), delete(&owner, &remove));
    assert!(matches!((first, second), (303, 409) | (409, 303)));
    let edit_service = format!(
        "id={}&version={}&name=Exam&english=&price=300000&minutes=30&status=ACTIVE",
        value("id"),
        value("version")
    );
    assert_eq!(write(&edit_service).await, 303);
    assert_eq!(write(&edit_service).await, 409);
    let catalog = html_body(&app, &format!("/services?q=KT{epoch}"), &owner).await;
    assert!(
        catalog.contains("300.000 ₫") && catalog.contains("250.000 ₫") && catalog.contains("70%")
    );
    let flow = format!("/services/{}/workflow", value("id"));
    service_workflow(&app, &owner, &staff, &flow).await;
    let location = created.headers()["location"].to_str().unwrap();
    let patient = location.strip_prefix("/patients?q=").unwrap();
    let journey = format!("/journey?patient={patient}");
    pool().unwrap().get().await.unwrap().execute(r#"INSERT INTO "ClinicalNote"(id,"patientId","authorId",objective,"updatedAt")
        SELECT $1::text||'-note-'||i,$1,'staff','<Exam '||i||'>',now() FROM generate_series(10,35) i"#,&[&patient]).await.unwrap();
    let recent = html_body(&app, &journey, &staff).await;
    assert_eq!(recent.matches("&lt;Exam ").count(), 25);
    assert!(recent.contains("&lt;Exam 35&gt;") && !recent.contains("&lt;Exam 10&gt;"));
    let older = html_body(
        &app,
        &format!("{journey}&notes=1"),
        &format!("{staff}; cd_lang=en"),
    )
    .await;
    assert_eq!(older.matches("&lt;Exam ").count(), 1);
    for label in [
        "Clinical notes",
        "&lt;Exam 10&gt;",
        "Treatment goals and sites",
        "Lock note",
        "Examination",
        "Medical history",
        "Blood pressure (mmHg)",
    ] {
        assert!(older.contains(label), "Missing {label}");
    }
    assert!(
        !html_body(&app, "/journey?patient=p002&notes=1", &staff)
            .await
            .contains("&lt;Exam 10&gt;")
    );
    assert_eq!(
        request(&app, "/journey?patient=p003&notes=1", &staff, None)
            .await
            .status(),
        403
    );
    assert_eq!(
        request(&app, &format!("{journey}&notes=20001"), &staff, None)
            .await
            .status(),
        400
    );
    let view = html_body(&app, &journey, &staff).await;
    assert!(view.contains(&format!("KT{epoch}")));
    let nonce = auth::id().unwrap();
    let plan = format!(
        "patient={patient}&catalog={}%3A300000&targets=R11%0AR12&diagnosis=Test&nonce={nonce}",
        value("id")
    );
    let start = async |input: &str| {
        request(&app, "/journey", &staff, Some(input))
            .await
            .status()
            .as_u16()
    };
    assert_eq!(start(&plan.replace(patient, "p003")).await, 403);
    assert_eq!(start(&plan.replace("%3A300000", "%3A250000")).await, 409);
    let (a, b) = tokio::join!(start(&plan), start(&plan));
    let mut pair = [a, b];
    pair.sort();
    assert_eq!(pair, [303, 409]);
    let change_plan = async |cookie: &str, input: &str| {
        request(&app, "/journey/adjust", cookie, Some(input))
            .await
            .status()
            .as_u16()
    };
    let price_version = async |id: &str| {
        pool()
            .unwrap()
            .get()
            .await
            .unwrap()
            .query_one(
                r#"SELECT xmin::text FROM "TreatmentService" WHERE id=$1"#,
                &[&id],
            )
            .await
            .unwrap()
            .get::<_, String>(0)
    };
    let price_form = async |id: &str| {
        format!(
            "patient={patient}&id={id}&version={}&list=300000&discount=45000&op=discount",
            price_version(id).await
        )
    };
    let discount = price_form(&nonce).await;
    assert_eq!(change_plan(&portal, &discount).await, 403);
    assert_eq!(
        change_plan(&staff, &discount.replace("45000", "300001")).await,
        400
    );
    assert_eq!(
        change_plan(&staff, &discount.replace("300000", "299999")).await,
        409
    );
    let (a, b) = tokio::join!(
        change_plan(&staff, &discount),
        change_plan(&staff, &discount)
    );
    assert!(matches!((a, b), (303, 409) | (409, 303)));
    assert!(
        html_body(&app, &journey, &staff)
            .await
            .contains("255.000 ₫")
    );
    assert_eq!(
        change_plan(&staff, &price_form(&nonce).await.replace("45000", "0")).await,
        303
    );
    let extra = auth::id().unwrap();
    assert_eq!(
        start(&plan.replace(&nonce, &extra).replace("R11%0AR12", "R13")).await,
        303
    );
    let cancel = format!(
        "patient={patient}&id={extra}&version={}&op=cancel&confirm=yes",
        price_version(&extra).await
    );
    assert_eq!(change_plan(&staff, &cancel).await, 403);
    assert_eq!(change_plan(&owner, &cancel).await, 303);
    assert_eq!(change_plan(&owner, &cancel).await, 409);
    assert!(
        !html_body(&app, &format!("/billing?q={patient}"), &owner)
            .await
            .contains(&format!("KT{epoch}03"))
    );
    let recall = async |cookie: &str| {
        request(&app, "/crm/recall", cookie, Some("confirm=yes"))
            .await
            .status()
            .as_u16()
    };
    assert_eq!(recall(&portal).await, 403);
    let (a, b) = tokio::join!(recall(&staff), recall(&owner));
    assert_eq!((a, b), (303, 303));
    let recall_view = html_body(&app, &format!("/crm?q=08{epoch}"), &staff).await;
    assert_eq!(recall_view.matches("Recall:").count(), 1);
    let row=pool().unwrap().get().await.unwrap().query_one(r#"SELECT count(*) FILTER(WHERE "patientId"=$1),count(*) FILTER(WHERE "patientId"='p002') FROM "CrmActivity"
       WHERE type='FOLLOW_UP' AND "completedAt" IS NULL AND subject LIKE 'Recall:%'"#,&[&patient]).await.unwrap();
    assert_eq!((row.get::<_, i64>(0), row.get::<_, i64>(1)), (1, 0));
    let bill_view = html_body(&app, &format!("/billing?q={patient}"), &owner).await;
    assert_eq!(bill_view.matches("Còn phải thu <strong>0 ₫").count(), 2);
    assert!(
        bill_view.contains(&format!("KT{epoch}01")) && bill_view.contains(&format!("KT{epoch}02"))
    );
    let change = format!(
        "patient={patient}&service={nonce}&previous=0&percent=20&consultant=staff&operator=doc&support=&primary=&secondary=&note=Test"
    );
    let progress = async |data: &str| {
        request(&app, "/journey/progress", &staff, Some(data))
            .await
            .status()
            .as_u16()
    };
    assert_eq!(
        progress(&change.replace("operator=doc", "operator=outside")).await,
        403
    );
    assert_eq!(
        progress(&change.replace("percent=20", "percent=120")).await,
        400
    );
    let workflow = html_body(&app, &journey, &format!("{staff}; cd_lang=en")).await;
    for label in [
        "Create treatment plan",
        "Treatment sites",
        "Adjust plan",
        "Save progress",
        "45% · Review",
        "90% · Prep",
        "100%",
    ] {
        assert!(workflow.contains(label), "Missing {label}");
    }
    let change = change.replace("note=Test", "note=%3CProgressTest%3E");
    let (a, b) = tokio::join!(progress(&change), progress(&change));
    let updated = html_body(&app, &journey, &staff).await;
    assert!(updated.contains("&lt;ProgressTest&gt;"));
    let desk = login(&app, "desk").await;
    let public_summary = html_body(&app, &journey, &desk).await;
    assert!(public_summary.contains("0% → 20%"));
    assert!(
        !public_summary.contains("ProgressTest") && !public_summary.contains("Chi tiết tiến độ")
    );
    assert!(!public_summary.contains("data-event=\"clinical\""));
    assert!(!public_summary.contains("action=\"/journey/progress\""));
    assert_eq!(
        request(&app, "/journey/progress", &desk, Some(&change))
            .await
            .status(),
        403
    );
    assert!(updated.contains("<dt>Người thực hiện</dt><dd>Bác sĩ Minh</dd>"));
    assert!(updated.contains("<dt>Tư vấn</dt><dd>Bác sĩ An</dd>"));
    assert!(
        !html_body(&app, "/journey?patient=p002", &staff)
            .await
            .contains("&lt;ProgressTest&gt;")
    );
    let mut pair = [a, b];
    pair.sort();
    assert_eq!(pair, [303, 409]);
    let bill = html_body(&app, &format!("/billing?q={patient}"), &owner).await;
    assert_eq!(bill.matches("Còn phải thu <strong>300.000 ₫").count(), 2);
    let regress = change
        .replace("previous=0", "previous=20")
        .replace("percent=20", "percent=10");
    assert_eq!(progress(&regress).await, 409);
    assert_eq!(change_plan(&staff, &price_form(&nonce).await).await, 409);
    assert_eq!(
        change_plan(
            &owner,
            &format!(
                "patient={patient}&id={nonce}&version={}&op=cancel&confirm=yes",
                price_version(&nonce).await
            )
        )
        .await,
        409
    );
    let finish_service = regress.replace("percent=10", "percent=100");
    assert_eq!(progress(&finish_service).await, 303);
    assert_eq!(progress(&finish_service).await, 409);
    compensation_rules(&app, &owner, &staff, value("id"), epoch, patient).await;
    let link = async || {
        let page = html_body(&app, &flow, &owner).await;
        let ver = page
            .split("name=\"version\" value=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        request(
            &app,
            &flow,
            &owner,
            Some(&format!(
                "kind=material&version={ver}&item=item&quantity=0.25"
            )),
        )
        .await
        .status()
    };
    assert_eq!(link().await, 303);
    assert_eq!(link().await, 409);
    assert!(
        html_body(&app, &flow, &owner)
            .await
            .contains("Găng tay · 0.25 hộp")
    );
    let db = pool().unwrap().get().await.unwrap();
    let stock = async || {
        db.query_one(r#"SELECT ("onHandQuantity"*100)::bigint,("quantityOnHand"*100)::bigint FROM "InventoryItem" i JOIN "InventoryLot" l ON i.id=l."itemId" WHERE i.id='item' AND l.id='lot'"#,&[]).await.unwrap()
    };
    let old = stock().await;
    for (catalog, expected) in [("short", 409), ("used", 303)] {
        let id = auth::id().unwrap();
        let extra = format!(
            "patient={patient}&catalog={catalog}%3A100000&targets=R21&diagnosis=&nonce={id}"
        );
        assert_eq!(start(&extra).await, 303);
        assert_eq!(progress(&change.replace(&nonce, &id)).await, expected);
        let events:i64=db.query_one(r#"SELECT count(*) FROM "TreatmentServiceProgressEvent" WHERE "treatmentServiceId"=$1"#,&[&id]).await.unwrap().get(0);
        assert_eq!(events, i64::from(expected == 303));
        let new = stock().await;
        for i in 0..2 {
            assert_eq!(old.get::<_, i64>(i) - new.get::<_, i64>(i), events);
        }
    }
    payroll_workflow(&app, &owner, &staff).await;
    let summary = html_body(&app, "/patients?q=p002", &owner).await;
    assert!(
        summary.contains("45%")
            && summary.contains("Vãng lai")
            && summary.contains("Xem khoản thu")
    );
    let marker = format!("patient={patient}&stage=INITIAL&revision=0&tooth=11&marker=caries");
    let chart = async |data: &str| {
        request(&app, "/clinical/chart", &staff, Some(data))
            .await
            .status()
            .as_u16()
    };
    let source=serde_json::json!({"version":1,"surfaceState":{"55.O":"watch"},"anatomyState":{"11.root":"planned"},"markerState":{"43.implant":true},"bridges":[{"dentition":"adult","teeth":["21","11","12"]}],"quickDiagnosis":{"upper":{"crowding":"mild"},"lower":{},"both":{},"notes":{"upper":"<prior>","lower":"","both":""}}}).to_string();
    db.execute(r#"WITH seeded AS (
        INSERT INTO "PatientOdontogram"(id,"organizationId","clinicId","patientId","initialSnapshot","currentSnapshot","updatedAt")
        VALUES('imported-chart','o','a','p002',$1::text::jsonb,$1::text::jsonb,now()) ON CONFLICT DO NOTHING RETURNING id)
        INSERT INTO "PatientOdontogramRevision"(id,"organizationId","clinicId","patientId","odontogramId",stage,revision,snapshot)
        SELECT id||s,'o','a','p002',id,s::"OdontogramStage",1,$1::text::jsonb FROM seeded CROSS JOIN unnest(ARRAY['INITIAL','CURRENT']) s"#,&[&source]).await.unwrap();
    let imported = html_body(&app, "/journey?patient=p002&chart=INITIAL", &staff).await;
    for text in [
        "R55 · Mặt nhai · Theo dõi",
        "R11 · Chân răng · Dự kiến điều trị",
        "R43 · Implant",
        "R12 · R11 · R21 · Cầu răng",
        "&lt;prior&gt;",
    ] {
        assert!(imported.contains(text), "{text}");
    }
    let rev: i32 = db
        .query_one(
            r#"SELECT "currentRevision" FROM "PatientOdontogram" WHERE id='imported-chart'"#,
            &[],
        )
        .await
        .unwrap()
        .get(0);
    if rev == 1 {
        assert_eq!(
            chart("patient=p002&stage=CURRENT&revision=1&tooth=24&marker=crown").await,
            303
        );
    }
    assert!(db.query_one(r#"SELECT o."initialSnapshot"=$1::text::jsonb AND r.snapshot=$1::text::jsonb
        AND o."currentSnapshot"->>'version'='2' AND jsonb_array_length(o."currentSnapshot"->'entries')=5
        AND o."currentSnapshot"->'generalAssessment'=$1::text::jsonb->'quickDiagnosis'
        FROM "PatientOdontogram" o JOIN "PatientOdontogramRevision" r ON o.id=r."odontogramId"
        WHERE o.id='imported-chart' AND r.stage='CURRENT' AND r.revision=1"#,&[&source]).await.unwrap().get::<_,bool>(0));
    let prior = html_body(
        &app,
        "/clinical/chart/history?patient=p002&stage=CURRENT",
        &staff,
    )
    .await;
    assert_eq!(prior.matches("R43 · Implant").count(), 2);
    assert_eq!(prior.matches("R24 · Mão răng").count(), 1);
    assert_eq!(chart(&marker.replace("11&", "89&")).await, 400);
    assert_eq!(chart(&marker.replace(patient, "p003")).await, 403);
    let (a, b) = tokio::join!(chart(&marker), chart(&marker));
    let mut pair = [a, b];
    pair.sort();
    assert_eq!(pair, [303, 409]);
    let active = marker
        .replace("INITIAL", "CURRENT")
        .replace("revision=0", "revision=1");
    assert_eq!(chart(&active.replace("caries", "crown")).await, 303);
    assert_eq!(chart(&active).await, 409);
    assert_eq!(
        chart(
            &marker
                .replace("INITIAL", "EXPECTED")
                .replace("caries", "implant")
        )
        .await,
        303
    );
    let view = html_body(&app, &journey, &staff).await;
    assert!(
        view.contains("R11 · Sâu răng")
            && view.contains("R11 · Mão răng")
            && view.contains("R11 · Implant")
    );
    let remove = format!(
        "{}&remove=yes",
        active
            .replace("revision=1", "revision=2")
            .replace("caries", "crown")
    );
    assert_eq!(chart(&remove).await, 303);
    assert_eq!(chart(&remove).await, 409);
    let revised = html_body(&app, &journey, &staff).await;
    assert!(
        !revised.contains("R11 · Mão răng")
            && revised.contains("R11 · Implant")
            && revised.contains("Phiên bản 3")
    );
    assert!(revised.contains("/teeth/11-adult-implant.svg"));
    let img = request(&app, "/teeth/11-adult-implant.svg", &staff, None).await;
    assert_eq!(img.status(), 200);
    assert_eq!(img.headers()["content-type"], "image/svg+xml");
    assert_eq!(
        request(&app, "/teeth/invalid.svg", &staff, None)
            .await
            .status(),
        404
    );
    let copy = format!("patient={patient}&stage=EXPECTED&revision=1&copy=3&confirm=yes");
    assert_eq!(chart(&copy.replace("copy=3", "copy=2")).await, 409);
    assert_eq!(chart(&copy.replace("EXPECTED", "INITIAL")).await, 400);
    assert_eq!(
        request(&app, "/clinical/chart", &portal, Some(&copy))
            .await
            .status(),
        403
    );
    let (one, two) = tokio::join!(chart(&copy), chart(&copy));
    assert!(matches!((one, two), (303, 409) | (409, 303)));
    let copied = html_body(&app, &journey, &staff).await;
    assert!(!copied.contains("R11 · Implant"));
    assert_eq!(copied.matches("R11 · Sâu răng").count(), 3);
    let clear = format!("patient={patient}&stage=ALL&revision=1&current=3&expected=2&confirm=yes");
    assert_eq!(chart(&clear.replace("current=3", "current=2")).await, 409);
    assert_eq!(
        chart(&clear.replace("confirm=yes", "confirm=no")).await,
        400
    );
    let (one, two) = tokio::join!(chart(&clear), chart(&clear));
    assert!(matches!((one, two), (303, 409) | (409, 303)));
    let blank = html_body(&app, &journey, &staff).await;
    assert!(!blank.contains("R11 · Sâu răng"));
    assert!(blank.contains("Phiên bản 4"));
    let assessment = format!(
        "patient={patient}&stage=CURRENT&revision=4&scope=upper&crowding=mild&spacing=&asymmetry=present&narrow=&note=%3Cupper%3E&confirm=yes"
    );
    assert_eq!(chart(&assessment.replace("mild", "bad")).await, 400);
    assert_eq!(
        chart(&assessment.replace("scope=upper", "scope=both")).await,
        400
    );
    assert_eq!(chart(&assessment.replace("spacing=&", "")).await, 400);
    assert_eq!(chart(&assessment).await, 303);
    assert_eq!(chart(&assessment).await, 409);
    let all = format!(
        "patient={patient}&stage=CURRENT&revision=5&scope=both&gingiva=healthy&calculus=none&plaque=low&oral-hygiene=good&angle=class-i&overjet=normal&overbite=normal&crossbite=&midline=&note=Example&confirm=yes"
    );
    let result = request(&app, "/clinical/chart", &staff, Some(&all)).await;
    assert_eq!(result.status(), 303);
    assert_eq!(
        result.headers()["location"],
        format!("/journey?patient={patient}&chart=CURRENT#chart-CURRENT")
    );
    let open = html_body(&app, &format!("{journey}&chart=CURRENT"), &staff).await;
    assert!(open.contains("id=\"chart-CURRENT\" open"));
    let assessed = html_body(&app, &journey, &staff).await;
    assert!(
        assessed.contains("&lt;upper&gt;")
            && assessed.contains("value=\"mild\" selected")
            && assessed.contains("value=\"class-i\" selected")
    );
    let surface = format!(
        "patient={patient}&stage=CURRENT&revision=6&tooth=11&marker=area&area=I&finding=watch"
    );
    assert_eq!(chart(&surface.replace("area=I", "area=O")).await, 400);
    assert_eq!(chart(&surface.replace("tooth=11", "tooth=55")).await, 400);
    assert_eq!(chart(&surface).await, 303);
    let bridge =
        format!("patient={patient}&stage=CURRENT&revision=7&tooth=12&marker=bridge&end=21");
    for end in ["12", "45", "53", "90"] {
        assert_eq!(
            chart(&bridge.replace("end=21", &format!("end={end}"))).await,
            400
        );
    }
    assert_eq!(chart(&bridge).await, 303);
    let recorded = html_body(&app, &journey, &staff).await;
    assert!(recorded.contains("R12 · R11 · R21 · Cầu răng"));
    assert!(recorded.contains("Răng thay đổi · R11, R12, R21"));
    assert!(recorded.contains("Đã thay đổi đánh giá tổng quát"));
    let english = html_body(&app, &journey, &format!("{staff}; cd_lang=en")).await;
    for label in [
        "Dental chart",
        "Replace Current with revision ",
        "Create a blank revision for all three stages.",
        "Tooth 11 Incisal edge · Monitor · Dental bridge",
        "Changed teeth · R11, R12, R21",
        "General assessment changed",
        "R11 · Incisal edge · Monitor",
        "R12 · R11 · R21 · Dental bridge",
        "Angle classification",
        "Upper arch",
        "&lt;upper&gt;",
    ] {
        assert!(english.contains(label), "Missing {label}");
    }
    assert!(!english.contains("Cầu răng"));
    assert!(recorded.contains("R11 · Rìa cắn · Theo dõi"));
    assert_eq!(
        chart(&format!(
            "{}&remove=yes",
            bridge.replace("revision=7", "revision=8")
        ))
        .await,
        303
    );
    let update = surface
        .replace("revision=6", "revision=9")
        .replace("watch", "existing");
    assert_eq!(chart(&update).await, 303);
    let corrected = html_body(&app, &journey, &staff).await;
    assert!(corrected.contains("R11 · Rìa cắn · Đã phục hồi"));
    assert!(!corrected.contains("Răng thay đổi · R11, R12, R21"));
    assert!(!corrected.contains("R11 · Rìa cắn · Theo dõi"));
    assert!(!corrected.contains("R12 · R11 · R21 · Cầu răng"));
    let reset_one =
        format!("patient={patient}&stage=CURRENT&revision=10&clear=CURRENT&confirm=yes");
    for bad in [
        reset_one.replace("clear=CURRENT", "clear=ALL"),
        reset_one.replace("&confirm=yes", ""),
        format!("{reset_one}&copy=2"),
        format!("{reset_one}&marker=crown&tooth=11"),
        format!("{reset_one}&scope=upper"),
    ] {
        assert_eq!(chart(&bad).await, 400);
    }
    assert_eq!(chart(&reset_one.replace(patient, "p003")).await, 403);
    assert_eq!(
        request(&app, "/clinical/chart", &portal, Some(&reset_one))
            .await
            .status(),
        403
    );
    let other = format!("patient={patient}&stage=EXPECTED&revision=3&tooth=23&marker=crown");
    assert_eq!(chart(&other).await, 303);
    let (one, two) = tokio::join!(chart(&reset_one), chart(&reset_one));
    assert!(matches!((one, two), (303, 409) | (409, 303)));
    let after = html_body(&app, &journey, &staff).await;
    assert!(
        after.contains("R23 · Mão răng")
            && after.contains("Phiên bản 11")
            && after.contains("Phiên bản 2")
    );
    assert!(!after.contains("R11 · Rìa cắn · Đã phục hồi") && !after.contains("&lt;upper&gt;"));
    assert_eq!(
        chart(&reset_one.replace("revision=10", "revision=11")).await,
        409
    );
    let history = format!("/clinical/chart/history?patient={patient}&stage=CURRENT");
    assert!(after.contains("/clinical/chart/history?"));
    assert_eq!(request(&app, &history, &portal, None).await.status(), 403);
    assert_eq!(
        request(&app, &history.replace(patient, "p003"), &staff, None)
            .await
            .status(),
        403
    );
    assert_eq!(
        request(&app, &history.replace("CURRENT", "ALL"), &staff, None)
            .await
            .status(),
        400
    );
    let log = html_body(&app, &history, &staff).await;
    assert!(
        log.contains("Phiên bản 11")
            && log.contains("Phiên bản 10")
            && log.contains("R11 · Rìa cắn · Đã phục hồi")
    );
    assert!(
        log.contains("&lt;upper&gt;")
            && !log.contains("<upper>")
            && log.contains("R12 · R11 · R21 · Cầu răng")
    );
    assert!(
        !log.contains("R23 · Mão răng") && !log.contains("Phiên bản 6") && log.contains("Cũ hơn")
    );
    let older = html_body(
        &app,
        &format!("{history}&page=1"),
        &format!("{staff}; cd_lang=en"),
    )
    .await;
    assert!(
        older.contains("Revision 6")
            && older.contains("Dental chart history")
            && !older.contains("Revision 7")
    );
    assert!(older.contains("Angle classification") && older.contains("Class I"));

    let case = auth::id().unwrap();
    let send = format!(
        "patient={patient}&service={nonce}&id={case}&title=Bridge&kind=Prosthesis&lab=Example&due=2090-01-15&notes=Test"
    );
    let open = async |data: &str| {
        request(&app, "/lab", &staff, Some(data))
            .await
            .status()
            .as_u16()
    };
    assert_eq!(open(&send.replace(&nonce, "s1")).await, 403);
    assert_eq!(open(&send.replace("2090-01-15", "2090-02-30")).await, 400);
    assert_eq!(open(&send).await, 303);
    assert_eq!(open(&send).await, 409);
    let advance = async |from: &str, to: &str| {
        let body = format!("id={case}&previous={from}&next={to}");
        request(&app, "/lab/status", &staff, Some(&body))
            .await
            .status()
            .as_u16()
    };
    assert_eq!(advance("DRAFT", "READY").await, 400);
    for (from, to) in [
        ("DRAFT", "SENT"),
        ("SENT", "IN_PROGRESS"),
        ("IN_PROGRESS", "READY"),
        ("READY", "DELIVERED"),
    ] {
        let (a, b) = tokio::join!(advance(from, to), advance(from, to));
        let mut pair = [a, b];
        pair.sort();
        assert_eq!(pair, [303, 409]);
    }
    let lab = html_body(&app, &format!("/lab?patient={patient}"), &owner).await;
    assert!(lab.contains("Bridge") && lab.contains("Đã nhận") && lab.contains("15/01/2090"));
    assert_eq!(
        request(&app, "/lab?patient=p003", &staff, None)
            .await
            .status(),
        403
    );
    assert_eq!(request(&app, "/staff", &staff, None).await.status(), 403);
    let me = async |data: &str| {
        request(&app, "/employee-app", &staff, Some(data))
            .await
            .status()
            .as_u16()
    };
    let manage = async |data: &str| {
        request(&app, "/staff", &owner, Some(data))
            .await
            .status()
            .as_u16()
    };
    assert_eq!(
        me(&format!(
            "profile=emp3&action=enter&id={}",
            auth::id().unwrap()
        ))
        .await,
        403
    );
    assert_eq!(
        request(&app, "/employee-app/income", &portal, None)
            .await
            .status(),
        403
    );
    let earnings = html_body(&app, "/employee-app/income", &staff).await;
    let amount:i64=pool().unwrap().get().await.unwrap().query_one(r#"SELECT coalesce(sum(l.amount),0)::bigint FROM "CompensationAccrualLine" l JOIN "CompensationAccrual" a ON a.id=l."accrualId"
        WHERE l."userId"='staff' AND a.status<>'VOID' AND a."organizationId"='o' AND a."clinicId"='a'
        AND date_trunc('month',a."createdAt"+interval '7 hours')=date_trunc('month',now() AT TIME ZONE 'Asia/Ho_Chi_Minh')"#,&[]).await.unwrap().get(0);
    assert!(
        amount > 0
            && earnings.contains(&format!("<dt>Thù lao</dt><dd>{}", patients::money(amount)))
    );
    let total:i64=db.query_one(r#"SELECT (sum(l.amount)*100)::bigint FROM "CompensationAccrualLine" l JOIN "CompensationAccrual" a ON l."accrualId"=a.id WHERE l."userId"='staff' AND a."organizationId"='o' AND a."clinicId"='a' AND a.status<>'VOID'"#,&[]).await.unwrap().get(0);
    let older = html_body(&app, "/employee-app/income?month=1998-01", &staff).await;
    for page in [&older, &earnings] {
        assert!(page.contains(&format!(
            "Thù lao tích lũy tại chi nhánh · {}",
            billing::exact(total)
        )));
    }
    let own = html_body(&app, "/employee-app", &staff).await;
    assert!(own.contains("/employee-app/income"));
    assert!(own.contains("NV02") && !own.contains("NV03"));
    let enter = format!("profile=emp2&action=enter&id={}", auth::id().unwrap());
    let (a, b) = tokio::join!(me(&enter), me(&enter));
    let mut pair = [a, b];
    pair.sort();
    assert_eq!(pair, [303, 409]);
    let exit = enter.replace("action=enter", "action=exit&kind=NORMAL");
    assert_eq!(me(&exit).await, 303);
    assert_eq!(me(&exit).await, 409);
    let log = enter.split("id=").nth(1).unwrap();
    let revision = db
        .query_one(
            r#"SELECT xmin::text FROM "AttendanceLog" WHERE id=$1"#,
            &[&log],
        )
        .await
        .unwrap()
        .get::<_, String>(0);
    let day=db.query_one(r#"SELECT to_char(d,'YYYY-MM-DD') FROM generate_series(date '2005-01-01',date '2010-01-01',interval '1 day') d WHERE NOT EXISTS(SELECT FROM "AttendanceLog" WHERE "staffProfileId"='emp2' AND ("clockInAt"+interval '7 hours')::date=d::date) LIMIT 1"#,&[]).await.unwrap().get::<_,String>(0);
    let amend = format!(
        "action=adjust&profile=emp2&id={log}&version={revision}&start={day}T08%3A00&end={day}T17%3A00&note=Correction&kind=NORMAL"
    );
    assert_eq!(me(&amend).await, 403);
    assert_eq!(manage(&amend.replace("17%3A00", "07%3A30")).await, 400);
    assert_eq!(manage(&amend.replace("Correction", "")).await, 400);
    let (a, b) = tokio::join!(manage(&amend), manage(&amend));
    assert!(matches!((a, b), (303, 409) | (409, 303)));
    assert!(db.query_one(r#"SELECT adjusted AND "clockOutAt"-"clockInAt"=interval '9 hours' AND note='Correction' FROM "AttendanceLog" WHERE id=$1"#,&[&log]).await.unwrap().get::<_,bool>(0));
    let leave = format!(
        "profile=emp2&action=leave&kind=ANNUAL&start=2090-05-15&end=2090-05-16&id={}",
        auth::id().unwrap()
    );
    assert_eq!(me(&leave.replace("05-16", "05-12")).await, 400);
    for invalid in ["0", "1.001", "-1", "abc", "48.01", "1e4"] {
        assert_eq!(me(&format!("{leave}&hours={invalid}")).await, 400);
    }
    assert_eq!(me(&format!("{leave}&hours=3%2C25")).await, 303);
    assert!(
        html_body(&app, "/staff?profile=emp2", &owner)
            .await
            .contains("Số giờ nghỉ · 3.25")
    );
    let approve = leave.replace("action=leave", "action=approve");
    assert_eq!(me(&approve).await, 403);
    assert_eq!(manage(&approve).await, 303);
    assert_eq!(manage(&approve).await, 409);
    assert!(
        html_body(&app, "/employee-app", &staff)
            .await
            .contains("Đã duyệt")
    );
    let year:i32=db.query_one(r#"SELECT y FROM generate_series(2100,8099) y
    WHERE NOT EXISTS(SELECT FROM "StaffShift" WHERE "staffProfileId"='emp2' AND "startsAt"::date=make_date(y,5,11))
    ORDER BY y LIMIT 1"#,&[]).await.unwrap().get(0);
    let shift = format!(
        "profile=emp2&action=shift&start={year}-05-11T08%3A00&end={year}-05-11T17%3A00&kind=Team&id={}",
        auth::id().unwrap()
    );
    assert_eq!(me(&shift).await, 403);
    assert_eq!(manage(&shift).await, 303);
    assert_eq!(manage(&shift).await, 409);
    let mut last = year;
    while last < 2130 {
        last += 1;
        let item = format!(
            "profile=emp2&action=shift&start={last}-05-11T08%3A00&end={last}-05-11T17%3A00&kind=Team&id={}",
            auth::id().unwrap()
        );
        assert_eq!(manage(&item).await, 303);
    }
    let first = html_body(&app, "/employee-app", &staff).await;
    assert!(first.contains("Ca tiếp theo"));
    assert!(
        html_body(&app, "/employee-app", &staff)
            .await
            .contains("Số giờ nghỉ · 3.25")
    );
    let past_year = 4000 - year;
    let past = format!(
        "profile=emp2&action=shift&start={past_year}-05-11T22%3A00&end={past_year}-05-12T05%3A00&kind=Night&id={}",
        auth::id().unwrap()
    );
    assert_eq!(manage(&past.replace("05-12T05", "05-12T23")).await, 400);
    assert_eq!(manage(&past).await, 303);
    assert!(
        !html_body(&app, "/employee-app", &staff)
            .await
            .contains("Night")
    );
    for (path, actor) in [("/employee-app", &staff), ("/staff", &owner)] {
        let history = html_body(
            &app,
            &format!("{path}?profile=emp2&past=true"),
            &format!("{actor}; cd_lang=en"),
        )
        .await;
        assert!(history.contains("Past shifts") && history.contains("Attendance history"));
        assert!(history.contains(&format!(
            "11/05/{past_year} 22:00 – 12/05/{past_year} 05:00"
        )));
        assert!(!history.contains(&format!("11/05/{year} 08:00")));
        assert!(!history.contains("Nghỉ phép"));
    }
    assert_eq!(
        request(&app, "/employee-app?profile=emp3&shifts=1", &staff, None)
            .await
            .status(),
        403
    );
    assert_eq!(
        request(&app, "/employee-app?shifts=20001", &staff, None)
            .await
            .status(),
        400
    );
    for y in [year, last] {
        let offset:i64=db.query_one(r#"SELECT count(*)/30 FROM "StaffShift" WHERE "staffProfileId"='emp2' AND status<>'CANCELLED' AND "endsAt">now() AND "startsAt"<make_date($1,5,11)+interval '1 hour'"#,&[&y]).await.unwrap().get(0);
        for (path, actor) in [("/employee-app", &staff), ("/staff", &owner)] {
            let result =
                html_body(&app, &format!("{path}?profile=emp2&shifts={offset}"), actor).await;
            assert!(result.contains(&format!("11/05/{y} 08:00")));
            if offset > 0 {
                assert!(result.contains("Ca trước"));
            }
        }
    }
    let lead = auth::id().unwrap();
    let new = format!("op=new&id={lead}&name=LeadTest&phone=07{epoch}&source=ZALO&due=2090-01-01");
    let crm = async |data: &str| {
        request(&app, "/crm", &staff, Some(data))
            .await
            .status()
            .as_u16()
    };
    assert_eq!(crm(&new).await, 303);
    assert_eq!(crm(&new).await, 409);
    let task = auth::id().unwrap();
    let activity =
        format!("op=log&id={task}&lead={lead}&kind=CALL&subject=Callback&due=2090-01-02");
    assert_eq!(crm(&activity).await, 303);
    assert_eq!(crm(&activity).await, 409);
    let finish = format!("op=finish&id={task}&lead={lead}");
    assert_eq!(crm(&finish).await, 303);
    assert_eq!(crm(&finish).await, 409);
    let convert = format!("op=convert&id={lead}");
    let (a, b) = tokio::join!(crm(&convert), crm(&convert));
    let mut pair = [a, b];
    pair.sort();
    assert_eq!(pair, [303, 409]);
    let view = html_body(&app, &format!("/patients?q=07{epoch}"), &staff).await;
    assert!(view.contains("LeadTest"));
    let view = html_body(&app, &format!("/crm?q=07{epoch}"), &staff).await;
    assert!(view.contains("Đã chuyển đổi") && view.contains("Callback"));
    let regional = request(
        &app,
        "/login",
        "",
        Some("email=regional%40example.invalid&password=clinic_fixture&clinic=H%C3%A0+N%E1%BB%99i"),
    )
    .await;
    let old_cookie = regional.headers()["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    assert_eq!(
        request(&app, "/clinics", old_cookie, Some("clinic=c"))
            .await
            .status(),
        403
    );
    let sw = request(&app, "/clinics", old_cookie, Some("clinic=b")).await;
    assert_eq!(sw.status(), 303);
    let new_cookie = sw.headers()["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    assert_ne!(old_cookie, new_cookie);
    assert_eq!(
        request(&app, "/patients", old_cookie, None).await.status(),
        303
    );
    let clinic = html_body(&app, "/patients", new_cookie).await;
    assert!(clinic.contains("Chi nhánh khác") && !clinic.contains("An Bình"));
    assert_eq!(request(&app, "/settings", &staff, None).await.status(), 403);
    let chair = auth::id().unwrap();
    let add = format!("op=add&id={chair}&name=Chair{epoch}&specialty=Exam");
    assert_eq!(
        request(&app, "/settings", &staff, Some(&add))
            .await
            .status(),
        403
    );
    assert_eq!(
        request(&app, "/settings", &owner, Some(&add))
            .await
            .status(),
        303
    );
    assert_eq!(
        request(&app, "/settings", &owner, Some(&add))
            .await
            .status(),
        409
    );
    let settings = html_body(&app, "/settings", &owner).await;
    let rev = settings
        .split(&format!("name=\"id\" value=\"{chair}\""))
        .nth(1)
        .unwrap()
        .split("name=\"version\" value=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap();
    let hide = format!("op=disable&id={chair}&version={rev}");
    assert_eq!(
        request(&app, "/settings", &owner, Some(&hide))
            .await
            .status(),
        303
    );
    assert_eq!(
        request(&app, "/settings", &owner, Some(&hide))
            .await
            .status(),
        409
    );
    assert!(
        !html_body(&app, "/schedule?patient=p001", &owner)
            .await
            .contains(&format!("Chair{epoch}"))
    );
    let stock_id = auth::id().unwrap();
    let supplier = auth::id().unwrap();
    let stock = async |data: &str| {
        request(&app, "/inventory", &owner, Some(data))
            .await
            .status()
            .as_u16()
    };
    assert_eq!(
        stock(&format!(
            "op=supplier&id={supplier}&name=Supply&code=N{epoch}"
        ))
        .await,
        303
    );
    let add = format!(
        "op=item&id={stock_id}&supplier={supplier}&code=I{epoch}&name=Gloves&category=Test&unit=Box&minimum=2&tracked=yes"
    );
    assert_eq!(
        request(&app, "/inventory", &staff, Some(&add))
            .await
            .status(),
        403
    );
    assert_eq!(stock(&add).await, 303);
    let buy = format!(
        "op=movement&id={}&item={stock_id}&kind=PURCHASE&quantity=2.50&lot=ABC&expires=2090-02-28&cost=75000",
        auth::id().unwrap()
    );
    assert_eq!(stock(&buy.replace(&stock_id, "hidden")).await, 403);
    assert_eq!(stock(&buy.replace("2.50", "-3")).await, 400);
    assert_eq!(stock(&buy).await, 303);
    assert_eq!(stock(&buy).await, 409);
    let consume = |id: String| {
        format!("op=movement&id={id}&item={stock_id}&kind=CONSUMPTION&quantity=2&lot=ABC")
    };
    let (a, b) = (consume(auth::id().unwrap()), consume(auth::id().unwrap()));
    let (a, b) = tokio::join!(stock(&a), stock(&b));
    let mut pair = [a, b];
    pair.sort();
    assert_eq!(pair, [303, 409]);
    let view = html_body(&app, &format!("/inventory?q=I{epoch}"), &owner).await;
    assert!(view.contains("0,5 Box") && view.contains("ABC"));
    let old_lot = buy
        .replace(
            buy.split('&').nth(1).unwrap(),
            &format!("id={}", auth::id().unwrap()),
        )
        .replace("ABC", "OLD")
        .replace("2090-02-28", "2020-02-28");
    assert_eq!(stock(&old_lot).await, 303);
    assert_eq!(
        stock(&consume(auth::id().unwrap()).replace("ABC", "OLD")).await,
        409
    );
    let reconciled=db.query_one(r#"SELECT i."onHandQuantity"=sum(l."quantityOnHand") AND i."onHandQuantity"=3 FROM "InventoryItem" i JOIN "InventoryLot" l ON l."itemId"=i.id WHERE i.id=$1 GROUP BY i.id"#,&[&stock_id]).await.unwrap();
    assert!(reconciled.get::<_, bool>(0));
    let order = auth::id().unwrap();
    let buy = format!(
        "op=order&id={order}&item={stock_id}&supplier={supplier}&quantity=3.50&cost=10000&expected=2090-02-28"
    );
    assert_eq!(stock(&buy.replace("2090-02-28", "2090-02-29")).await, 400);
    assert_eq!(stock(&buy.replace(&supplier, "outside")).await, 403);
    assert_eq!(
        request(&app, "/inventory", &staff, Some(&buy))
            .await
            .status(),
        403
    );
    assert_eq!(stock(&buy).await, 303);
    assert_eq!(stock(&buy).await, 409);
    let receive_id = auth::id().unwrap();
    let half = format!(
        "op=receive&id={receive_id}&order={order}&remaining=3.50&quantity=1.50&lot=PO1&expires=2091-01-01"
    );
    let concurrent = half.replace(&receive_id, &auth::id().unwrap());
    let (x, y) = tokio::join!(stock(&half), stock(&concurrent));
    let mut results = [x, y];
    results.sort();
    assert_eq!(results, [303, 409]);
    let finish = format!(
        "op=receive&id={}&order={order}&remaining=2.00&quantity=2&lot=PO1&expires=2091-01-01",
        auth::id().unwrap()
    );
    assert_eq!(
        stock(&finish.replace("quantity=2", "quantity=3")).await,
        409
    );
    assert_eq!(stock(&finish.replace("2091", "2092")).await, 409);
    assert_eq!(stock(&finish).await, 303);
    assert_eq!(stock(&finish).await, 409);
    let row=db.query_one(r#"SELECT o.status='RECEIVED' AND o."totalAmount"=35000 AND l."receivedQuantity"=3.5
        AND i."onHandQuantity"=6.5 AND b."quantityOnHand"=3.5 AND count(m.id)=2 AND sum(m.quantity*m."unitCost")=35000
        FROM "PurchaseOrder" o JOIN "PurchaseOrderLine" l ON l."purchaseOrderId"=o.id
        JOIN "InventoryItem" i ON i.id=l."itemId" JOIN "InventoryLot" b ON b."itemId"=i.id AND b."lotNo"='PO1'
        JOIN "InventoryMovement" m ON m."referenceId"=o.id AND m."lotId"=b.id AND m."referenceType"='PurchaseOrder'
        WHERE o.id=$1 GROUP BY o.id,l.id,i.id,b.id"#,&[&order]).await.unwrap();
    assert!(row.get::<_, bool>(0));
    let catalog = async |body: &str| {
        request(&app, "/inventory/catalog", &owner, Some(body))
            .await
            .status()
            .as_u16()
    };
    let group = auth::id().unwrap();
    let tag = auth::id().unwrap();
    let asset = auth::id().unwrap();
    let add_group = format!("op=group&id={group}&name=Testing&code=G{epoch}");
    assert_eq!(
        request(&app, "/inventory/catalog", &staff, Some(&add_group))
            .await
            .status(),
        403
    );
    assert_eq!(catalog(&add_group).await, 303);
    assert_eq!(catalog(&add_group).await, 409);
    assert_eq!(
        catalog(&format!(
            "op=tag&id={tag}&name=Label{epoch}&code=T{epoch}&color=%23123456"
        ))
        .await,
        303
    );
    let item_ver: String = db
        .query_one(
            r#"SELECT xmin::text FROM "InventoryItem" WHERE id=$1"#,
            &[&stock_id],
        )
        .await
        .unwrap()
        .get(0);
    let update = format!(
        "op=item&id={stock_id}&version={item_ver}&name=Updated&category=Demo&unit=Box&minimum=1.75&cost=55000&group={group}&supplier={supplier}&tag_{tag}=on&tracked=on"
    );
    assert_eq!(catalog(&update.replace(&tag, "outside")).await, 403);
    assert_eq!(catalog(&update.replace("&tracked=on", "")).await, 409);
    assert_eq!(catalog(&update).await, 303);
    assert_eq!(catalog(&update).await, 409);
    assert!(db.query_one(r#"SELECT i."onHandQuantity"=6.5 AND i."minimumStock"=1.75 AND i."groupId"=$2 AND t."tagId"=$3
        FROM "InventoryItem" i JOIN "InventoryItemTag" t ON t."itemId"=i.id WHERE i.id=$1"#,&[&stock_id,&group,&tag]).await.unwrap().get::<_,bool>(0));
    let equipment = format!(
        "op=asset&id={asset}&name=Scanner&category=Device&code=A{epoch}&serial=Test&cost=20000&status=ACTIVE&purchased=2020-03-01&warranty=2022-03-01"
    );
    assert_eq!(catalog(&equipment.replace("2022", "2019")).await, 400);
    assert_eq!(catalog(&equipment).await, 303);
    let revision: String = db
        .query_one(
            r#"SELECT xmin::text FROM "EquipmentAsset" WHERE id=$1"#,
            &[&asset],
        )
        .await
        .unwrap()
        .get(0);
    let edit_asset = format!(
        "{}&version={revision}",
        equipment.replace("ACTIVE", "MAINTENANCE")
    );
    assert_eq!(catalog(&edit_asset).await, 303);
    assert_eq!(catalog(&edit_asset).await, 409);
    assert!(
        html_body(&app, "/inventory/catalog", &owner)
            .await
            .contains("Scanner")
    );
    for (kind, id) in [("group", &group), ("tag", &tag), ("supplier", &supplier)] {
        let disable = format!("op=disable_{kind}&id={id}");
        assert_eq!(catalog(&disable).await, 303);
        assert_eq!(catalog(&disable).await, 409);
    }
    let partial = db
        .query_one(
            r#"SELECT status FROM "PurchaseOrder" WHERE id='order-test'"#,
            &[],
        )
        .await
        .unwrap();
    if partial.get::<_, &str>(0) == "PARTIAL" {
        let last = format!(
            "op=receive&id={}&order=order-test&remaining=3.5&quantity=3.5&lot=HISTORY",
            auth::id().unwrap()
        );
        assert_eq!(stock(&last).await, 303);
    }
    let history = db
        .query_one(
            r#"SELECT count(*)=1 AND sum((metadata->>'amount')::numeric)=15000 FROM "AuditLog"
        WHERE action='inventory.opening_receipt' AND "entityId"='order-test'"#,
            &[],
        )
        .await
        .unwrap();
    assert!(history.get::<_, bool>(0));
    let submit = async |body: &str| {
        request(&app, "/forms", &owner, Some(body))
            .await
            .status()
            .as_u16()
    };
    let template = auth::id().unwrap();
    let create = format!(
        "action=create&id={template}&code={}&version=1.0&kind=INTAKE&name=Reception&body=Example",
        &template[..12]
    );
    assert_eq!(submit(&create).await, 303);
    assert_eq!(submit(&create).await, 409);
    let doc = auth::id().unwrap();
    let printable = format!("/forms/template-print/{template}");
    assert!(
        html_body(&app, &printable, &owner)
            .await
            .contains("Example")
    );
    assert_eq!(request(&app, &printable, &portal, None).await.status(), 403);
    let assign = format!("action=assign&id={doc}&template={template}&patient=p001");
    assert_eq!(submit(&assign.replace("p001", "p003")).await, 403);
    assert_eq!(submit(&assign).await, 303);
    assert_eq!(submit(&assign).await, 409);
    let finish = format!("action=complete&id={doc}&previous=SENT&notes=Test%3Cscript%3E");
    let (x, y) = tokio::join!(submit(&finish), submit(&finish));
    assert!(matches!((x, y), (303, 409) | (409, 303)));
    let attribution:bool=db.query_one(r#"SELECT responses->>'completedBy'=(SELECT "fullName" FROM "User" WHERE id='owner') FROM "PatientForm" WHERE id=$1"#,&[&doc]).await.unwrap().get(0);
    assert!(attribution);
    let screen = html_body(&app, "/forms?patient=p001", &owner).await;
    assert!(screen.contains("Test&lt;script&gt;") && screen.contains("FRM-"));
    let cancel = format!("action=void&id={doc}&previous=COMPLETED");
    assert_eq!(submit(&cancel).await, 400);
    assert_eq!(submit(&format!("{cancel}&reason=duplicate")).await, 303);
    assert_eq!(submit(&finish).await, 409);
    let signed = auth::id().unwrap();
    assert_eq!(
        submit(&format!(
            "{}&signature=on",
            create.replace(&template, &signed).replace("1.0", "2.0")
        ))
        .await,
        303
    );
    let pending = auth::id().unwrap();
    assert_eq!(
        submit(&assign.replace(&template, &signed).replace(&doc, &pending)).await,
        303
    );
    assert_eq!(submit(&finish.replace(&doc, &pending)).await, 409);
    let dated = assign.replace(&doc, &auth::id().unwrap());
    for date in ["2000-01-01", "2026-02-30", "abc"] {
        assert_eq!(submit(&format!("{dated}&expires={date}")).await, 400);
    }
    assert_eq!(submit(&format!("{dated}&expires=2099-12-31")).await, 303);
    let long_doc = auth::id().unwrap();
    assert_eq!(submit(&assign.replace(&doc, &long_doc)).await, 303);
    let long_answer = format!(
        "action=complete&id={long_doc}&previous=SENT&notes={}",
        "%E1%BA%A1".repeat(8000)
    );
    assert_eq!(submit(&format!("{long_answer}a")).await, 400);
    assert_eq!(submit(&long_answer).await, 303);
    assert_eq!(
        request(&app, "/login", "", Some(&long_answer))
            .await
            .status(),
        413
    );
    assert_eq!(submit(&long_answer.repeat(2)).await, 413);
    let rx = async |body: &str| {
        request(&app, "/pharmacy", &owner, Some(body))
            .await
            .status()
            .as_u16()
    };
    let med = auth::id().unwrap();
    let drug = format!(
        "action=med&id={med}&code={}&name=Sample&strength=Test",
        &med[..12]
    );
    assert_eq!(
        request(&app, "/pharmacy", &portal, Some(&drug))
            .await
            .status(),
        403
    );
    assert_eq!(rx(&drug).await, 303);
    assert_eq!(rx(&drug).await, 409);
    let template_id = auth::id().unwrap();
    let line = format!("med0={med}&sig0=Example&quantity0=One&days0=3&refills0=0");
    let tpl = format!(
        "action=template&id={template_id}&name=Demo&code={}&{line}",
        &template_id[..12]
    );
    assert_eq!(rx(&tpl).await, 303);
    let printable = format!("/pharmacy/template-print/{template_id}");
    let sample = html_body(&app, &printable, &staff).await;
    assert!(sample.contains("Example") && sample.contains("3 ngày") && !sample.contains("An Bình"));
    assert_eq!(request(&app, &printable, &portal, None).await.status(), 403);
    let script = auth::id().unwrap();
    let draft = format!("action=draft&id={script}&patient=p001&{line}&name1=Synthetic&sig1=Second");
    assert_eq!(rx(&draft.replace("p001", "p004")).await, 403);
    assert_eq!(
        rx(&draft.replace("name1=Synthetic", &format!("med1={med}"))).await,
        400
    );
    assert_eq!(rx(&draft.replace("days0=3", "days0=-1")).await, 400);
    assert_eq!(rx(&draft.replace(&med, "unknown")).await, 403);
    assert_eq!(
        rx(&format!("{draft}&name12=Overflow&sig12=Extra")).await,
        400
    );
    assert_eq!(rx(&draft).await, 303);
    assert_eq!(rx(&draft).await, 409);
    let preview = html_body(
        &app,
        &format!("/pharmacy?patient=p001&template={template_id}"),
        &owner,
    )
    .await;
    assert!(
        preview.contains("Synthetic") && preview.contains("Example") && preview.contains("RX-")
    );
    let print = format!("action=print&id={script}");
    assert_eq!(rx(&print).await, 409);
    let number: String = db
        .query_one(
            r#"SELECT "prescriptionNo" FROM "Prescription" WHERE id=$1"#,
            &[&script],
        )
        .await
        .unwrap()
        .get(0);
    let path = format!("/pharmacy/print/{number}");
    assert_eq!(request(&app, &path, &owner, None).await.status(), 403);
    let sign = format!("action=sign&id={script}");
    assert_eq!(
        request(&app, "/pharmacy", &staff, Some(&sign))
            .await
            .status(),
        409
    );
    let (x, y) = tokio::join!(rx(&sign), rx(&sign));
    assert!(matches!((x, y), (303, 409) | (409, 303)));
    let copy = html_body(&app, &format!("/pharmacy?print={script}"), &staff).await;
    assert_eq!(html_body(&app, &path, &staff).await, copy);
    assert_eq!(request(&app, &path, &portal, None).await.status(), 403);
    assert!(
        copy.contains("Xác nhận đã in")
            && copy.contains("Second")
            && !copy.contains("Lịch sử kê đơn")
    );
    assert_eq!(rx(&print).await, 303);
    assert_eq!(rx(&print).await, 409);
    assert_eq!(
        request(&app, "/pharmacy?patient=p003", &owner, None)
            .await
            .status(),
        403
    );
    let book = async |data: &str| {
        request(&app, "/accounting", &owner, Some(data))
            .await
            .status()
            .as_u16()
    };
    assert_eq!(
        request(&app, "/accounting", &staff, None).await.status(),
        403
    );
    assert_eq!(
        request(&app, "/accounting", &staff, Some("action=init"))
            .await
            .status(),
        403
    );
    assert_eq!(book("action=init").await, 303);
    let ledger_id = auth::id().unwrap();
    let entry = format!(
        "action=entry&id={ledger_id}&code=OTHER_EXPENSE&date=2001-02-28&amount=12000&description=Trial"
    );
    assert_eq!(book(&entry.replace("2001-02-28", "2001-02-29")).await, 400);
    assert_eq!(book(&entry.replace("12000", "-12000")).await, 400);
    assert_eq!(book(&entry.replace("OTHER_EXPENSE", "MISSING")).await, 403);
    let (x, y) = tokio::join!(book(&entry), book(&entry));
    assert!(matches!((x, y), (303, 409) | (409, 303)));
    let fraction = entry
        .replace(&ledger_id, &auth::id().unwrap())
        .replace("12000", "12000.05");
    assert_eq!(book(&fraction).await, 303);
    let transfer = entry
        .replace(&ledger_id, &auth::id().unwrap())
        .replace("OTHER_EXPENSE", "INTERNAL_TRANSFER")
        .replace("12000", "98765");
    assert_eq!(book(&transfer).await, 303);
    let rev:Option<String>=db.query_opt(r#"SELECT b.xmin::text FROM "AccountingBudgetTarget" b JOIN "AccountingCategory" c ON c.id=b."categoryId" WHERE b."clinicId"='a' AND b."periodMonth"='2001-02' AND c.code='LAB'"#,&[]).await.unwrap().map(|r|r.get(0));
    let previous = rev.unwrap_or_default();
    let budget = format!(
        "action=budget&previous={previous}&id={}&month=2001-02&code=LAB&target=8.25&warning=12",
        auth::id().unwrap()
    );
    assert_eq!(book(&budget.replace("8.25", "101")).await, 400);
    assert_eq!(book(&budget).await, 303);
    assert_eq!(book(&budget).await, 409);
    let mut ledger = html_body(&app, "/accounting?month=2001-02", &owner).await;
    let mut page = 1;
    while ledger.contains("Trang sau") && page <= 100 {
        let more = html_body(
            &app,
            &format!("/accounting?month=2001-02&page={page}"),
            &owner,
        )
        .await;
        let last = !more.contains("Trang sau");
        assert!(more.contains("Trang trước"));
        ledger.push_str(&more);
        if last {
            break;
        }
        page += 1;
    }
    assert!(
        ledger.contains("8.25")
            && ledger.contains("PARTIAL-TEST")
            && ledger.contains("12.000,05 ₫")
            && ledger.contains("15.000 ₫")
            && ledger.contains("17.000 ₫")
            && ledger.contains("98.765 ₫")
    );
    let spend:i64=db.query_one(r#"SELECT ((sum(amount)+32000)*100)::bigint FROM "AccountingEntry" WHERE "clinicId"='a' AND kind='EXPENSE' AND "occurredAt" BETWEEN '2001-01-31 17:00' AND '2001-02-28 16:59:59'"#,&[]).await.unwrap().get(0);
    assert!(ledger.contains(&billing::exact(-spend)));
    let collected:i64=db.query_one(r#"SELECT (coalesce(sum(amount),0)*100)::bigint FROM "Receipt" WHERE "clinicId"='a' AND method<>'credit_balance' AND date_trunc('month',"receivedAt"+interval '7 hours')=date_trunc('month',now() AT TIME ZONE 'Asia/Ho_Chi_Minh')"#,&[]).await.unwrap().get(0);
    assert!(
        html_body(&app, "/accounting", &owner)
            .await
            .contains(&billing::exact(collected))
    );
    assert_eq!(
        request(&app, "/accounting?month=2001-13", &owner, None)
            .await
            .status(),
        400
    );
    let post_id = auth::id().unwrap();
    let post = format!(
        "action=post&id={post_id}&kind=SHIFT_HANDOFF&title=Shift-{post_id}&body=Hello%3Cscript%3E&tags=Info%2Cinfo"
    );
    let comment = format!(
        "action=comment&id={}&post={post_id}&body=Reply-{post_id}",
        auth::id().unwrap()
    );
    let remove = format!("action=delete&post={post_id}&confirm=yes");
    let board = async |cookie: &str, body: &str| {
        request(&app, "/community", cookie, Some(body))
            .await
            .status()
            .as_u16()
    };
    assert_eq!(board(&portal, &post).await, 403);
    assert_eq!(board(&staff, &format!("{post}&scope=all")).await, 403);
    assert_eq!(board(&owner, &post).await, 303);
    assert_eq!(board(&owner, &post).await, 409);
    assert_eq!(board(&staff, &comment).await, 303);
    assert_eq!(board(&staff, &comment).await, 409);
    assert_eq!(board(&staff, &remove).await, 403);
    let feed = html_body(&app, "/community?q=Shift", &staff).await;
    assert!(feed.contains(&format!("Reply-{post_id}")) && feed.contains("Hello&lt;script&gt;"));
    assert_eq!(board(&owner, &remove).await, 303);
    assert!(
        !html_body(&app, "/community", &owner)
            .await
            .contains(&post_id)
    );
    let study = async |cookie: &str, body: &str| {
        request(&app, "/learning", cookie, Some(body))
            .await
            .status()
            .as_u16()
    };
    let lesson = auth::id().unwrap();
    let publish = format!(
        "action=publish&id={lesson}&kind=CHECKLIST&title=Study-{lesson}&code={}&body=Exercise",
        &lesson[..12]
    );
    assert_eq!(study(&staff, &publish).await, 403);
    assert_eq!(study(&owner, &publish).await, 303);
    assert_eq!(study(&owner, &publish).await, 409);
    let enrolled = auth::id().unwrap();
    let assign = format!("action=assign&id={enrolled}&content={lesson}&user=staff");
    assert_eq!(
        study(&owner, &assign.replace("user=staff", "user=portal")).await,
        403
    );
    assert_eq!(study(&owner, &assign).await, 303);
    assert_eq!(study(&owner, &assign).await, 409);
    let begin = format!("action=progress&id={enrolled}&previous=ASSIGNED&status=IN_PROGRESS");
    assert_eq!(study(&staff, &begin).await, 303);
    assert_eq!(study(&staff, &begin).await, 409);
    let done =
        format!("action=progress&id={enrolled}&previous=IN_PROGRESS&status=COMPLETED&score=95");
    assert_eq!(study(&staff, &done.replace("95", "105")).await, 400);
    assert_eq!(study(&staff, &done).await, 303);
    let account = html_body(&app, "/learning", &staff).await;
    assert!(account.contains(&lesson) && account.contains("95.00"));
    let other = auth::id().unwrap();
    assert_eq!(
        study(
            &owner,
            &assign
                .replace("user=staff", "user=doc")
                .replace(&enrolled, &other)
        )
        .await,
        303
    );
    assert_eq!(study(&staff, &begin.replace(&enrolled, &other)).await, 409);
    assert!(!html_body(&app, "/learning", &staff).await.contains(&other));
    let post_cycle = async |form: &str| {
        request(&app, "/sterilization", &owner, Some(form))
            .await
            .status()
            .as_u16()
    };
    let first = auth::id().unwrap();
    let second = auth::id().unwrap();
    for id in [&first, &second] {
        let add = format!(
            "action=add&id={id}&code={}&name=Kit&category=Demo",
            &id[..12]
        );
        assert_eq!(
            request(&app, "/sterilization", &staff, Some(&add))
                .await
                .status(),
            403
        );
        assert_eq!(post_cycle(&add).await, 303);
        assert_eq!(post_cycle(&add).await, 409);
    }
    let id = auth::id().unwrap();
    let cycle =
        format!("action=create&id={id}&method=Example&instrument={first}&instrument={second}");
    assert_eq!(post_cycle(&cycle.replace(&second, "unknown")).await, 403);
    assert_eq!(post_cycle(&cycle).await, 303);
    let other = cycle.replace(&id, &auth::id().unwrap());
    assert_eq!(post_cycle(&other).await, 409);
    let advance = async |prev: &str, next: &str| {
        post_cycle(&format!(
            "action=advance&id={id}&previous={prev}&next={next}"
        ))
        .await
    };
    assert_eq!(advance("PREPARING", "RELEASED").await, 400);
    let (a, b) = tokio::join!(
        advance("PREPARING", "RUNNING"),
        advance("PREPARING", "RUNNING")
    );
    let mut pair = [a, b];
    pair.sort();
    assert_eq!(pair, [303, 409]);
    assert_eq!(advance("RUNNING", "PASSED").await, 303);
    assert_eq!(post_cycle(&other).await, 409);
    assert_eq!(advance("PASSED", "RELEASED").await, 303);
    assert_eq!(post_cycle(&other).await, 303);
    let cycles = html_body(&app, "/sterilization", &staff).await;
    assert!(
        cycles.contains("STZ-")
            && cycles.contains("Đã bàn giao")
            && !cycles.contains("Tạo chu trình")
    );
    let hour = epoch % 22;
    let day = (epoch / 22) % 28 + 1;
    let month = (epoch / 616) % 12 + 1;
    let body = format!(
        "patient=p001&provider=doc&chair=one&minutes=30&reason=Test&start=2090-{month:02}-{day:02}T{hour:02}%3A00"
    );
    let book = async |data: &str| request(&app, "/schedule", &owner, Some(data)).await;
    assert_eq!(book(&body.replace("one", "two")).await.status(), 403);
    assert_eq!(book(&body.replace("p001", "p004")).await.status(), 403);
    let (one, two) = tokio::join!(book(&body), book(&body));
    let mut statuses = [one.status().as_u16(), two.status().as_u16()];
    statuses.sort();
    assert_eq!(statuses, [303, 409]);
    assert_eq!(
        book(&body.replace("provider=doc", "provider=staff"))
            .await
            .status(),
        409
    );
    let booked = book(&body.replace("%3A00", "%3A30")).await;
    assert_eq!(booked.status(), 303);
    assert_eq!(
        booked.headers()["location"],
        format!("/schedule?patient=p001&date=2090-{month:02}-{day:02}")
    );
    let profile = html_body(&app, location, &staff).await;
    let version = profile
        .split("name=\"version\" value=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap();
    let edit = format!(
        "patient={patient}&version={version}&name=Test+Edited&phone=08{epoch}&birth=2000-02-29&reason=Test&alert=One%0D%0ATwo&email=test%40example.invalid&gender=FEMALE&address=HN&guardian=&national="
    );
    let save = async |data: &str| {
        request(&app, "/patients/edit", &staff, Some(data))
            .await
            .status()
            .as_u16()
    };
    assert_eq!(save(&edit.replace(patient, "p004")).await, 403);
    assert_eq!(
        save(&edit.replace(&format!("phone=08{epoch}"), "phone=0900000000")).await,
        409
    );
    let (a, b) = tokio::join!(save(&edit), save(&edit));
    let mut pair = [a, b];
    pair.sort();
    assert_eq!(pair, [303, 409]);
    let modified = html_body(&app, location, &staff).await;
    assert!(
        modified.contains("Nữ")
            && modified.contains("Test Edited")
            && modified.contains("One")
            && modified.contains("Two")
    );
    let issue = format!(
        "patient={patient}&amount=100000&operation=invoice&due=2090-01-01&nonce={}",
        auth::id().unwrap()
    );
    let submit = async |data: &str| {
        request(&app, "/billing", &owner, Some(data))
            .await
            .status()
            .as_u16()
    };
    assert_eq!(
        request(&app, "/billing", &staff, Some(&issue))
            .await
            .status(),
        403
    );
    assert_eq!(submit(&issue.replace(patient, "p003")).await, 403);
    assert_eq!(
        submit(&issue.replace("2090-01-01", "2090-02-30")).await,
        400
    );
    assert_eq!(submit(&issue.replace("100000", "-1")).await, 400);
    let (a, b) = tokio::join!(submit(&issue), submit(&issue));
    let mut pair = [a, b];
    pair.sort();
    assert_eq!(pair, [303, 409]);
    let bill = issue.split("nonce=").nth(1).unwrap();
    let amend = async |data: &str| {
        request(&app, "/billing/revise", &owner, Some(data))
            .await
            .status()
            .as_u16()
    };
    let revise_id = auth::id().unwrap();
    assert_eq!(submit(&issue.replace(bill, &revise_id)).await, 303);
    let version = async |id: &str| {
        db.query_one(r#"SELECT xmin::text FROM "Invoice" WHERE id=$1"#, &[&id])
            .await
            .unwrap()
            .get::<_, String>(0)
    };
    let edit = format!(
        "patient={patient}&invoice={revise_id}&version={}&action=adjust&amount=81000&reason=Correction",
        version(&revise_id).await
    );
    assert_eq!(
        request(&app, "/billing/revise", &staff, Some(&edit))
            .await
            .status(),
        403
    );
    assert_eq!(amend(&edit.replace(patient, "p003")).await, 403);
    let (a, b) = tokio::join!(amend(&edit), amend(&edit));
    assert!(matches!((a, b), (303, 409) | (409, 303)));
    let item_total: i64 = db
        .query_one(
            r#"SELECT amount::bigint FROM "InvoiceItem" WHERE "invoiceId"=$1"#,
            &[&revise_id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(item_total, 81000);
    let stale_payment = format!(
        "patient={patient}&operation=pay&total=100000&invoice={revise_id}&paid=0&amount=100000&method=cash&nonce={}",
        auth::id().unwrap()
    );
    assert_eq!(submit(&stale_payment).await, 409);
    let void = format!(
        "patient={patient}&invoice={revise_id}&version={}&action=void&reason=Duplicate",
        version(&revise_id).await
    );
    assert_eq!(amend(&void).await, 303);
    assert_eq!(amend(&void).await, 409);
    assert_eq!(
        submit(&stale_payment.replace("total=100000", "total=81000")).await,
        409
    );
    let pay = format!(
        "patient={patient}&operation=pay&total=100000&invoice={bill}&paid=0&amount=60000&method=cash&nonce={}",
        auth::id().unwrap()
    );
    assert_eq!(submit(&pay.replace(patient, "p002")).await, 403);
    let other = pay.replace(pay.split("nonce=").nth(1).unwrap(), &auth::id().unwrap());
    let (a, b) = tokio::join!(submit(&pay), submit(&other));
    let mut pair = [a, b];
    pair.sort();
    assert_eq!(pair, [303, 409]);
    let view = html_body(&app, &format!("/billing?q={patient}"), &owner).await;
    assert!(view.contains("40.000 ₫") && view.contains("RCT-") && view.contains("INV-"));
    let finish = format!(
        "patient={patient}&operation=pay&total=100000&invoice={bill}&paid=60000&amount=55000&method=card&nonce={}",
        auth::id().unwrap()
    );
    assert_eq!(submit(&finish).await, 303);
    assert_eq!(submit(&finish).await, 409);
    assert_eq!(
        amend(&format!(
            "patient={patient}&invoice={bill}&version={}&action=void&reason=Duplicate",
            version(bill).await
        ))
        .await,
        409
    );
    let deposit = format!(
        "patient={patient}&operation=deposit&amount=7000&method=bank_transfer&nonce={}",
        auth::id().unwrap()
    );
    assert_eq!(submit(&deposit).await, 303);
    assert_eq!(submit(&deposit).await, 409);
    let view = html_body(&app, &format!("/billing?q={patient}"), &owner).await;
    assert!(view.contains("22.000 ₫") && view.contains("Đã thanh toán đủ"));
    let plan_post = async |body: &str| {
        request(&app, "/billing/plan", &owner, Some(body))
            .await
            .status()
            .as_u16()
    };
    let intent = auth::id().unwrap();
    let plan = format!(
        "id={intent}&patient=p002&amount=100000&count=3&days=1&first=2092-02-28&note=Plan-{intent}&action=plan"
    );
    assert_eq!(
        request(&app, "/billing/plan", &staff, Some(&plan))
            .await
            .status(),
        403
    );
    assert_eq!(plan_post(&plan.replace("p002", "p003")).await, 403);
    for bad in [
        plan.replace("count=3", "count=25"),
        plan.replace("amount=100000", "amount=2"),
        plan.replace("2092-02-28", "2092-02-30"),
    ] {
        assert_eq!(plan_post(&bad).await, 400);
    }
    let (x, y) = tokio::join!(plan_post(&plan), plan_post(&plan));
    assert!(matches!((x, y), (303, 409) | (409, 303)));
    assert!(db.query_one(r#"SELECT count(*)=3 AND sum(i.amount)=100000 AND max(i.amount) FILTER(WHERE sequence=3)=33334 AND
        bool_and(i."dueAt"=n."scheduledAt" AND n."patientId"='p002' AND n.status='SCHEDULED') AND max(i."dueAt")='2092-03-01 16:59:59.999'
        FROM "PaymentPlanInstallment" i JOIN "Notification" n ON i."notificationId"=n.id WHERE i."paymentPlanId"=$1"#,&[&intent]).await.unwrap().get::<_,bool>(0));
    let one = auth::id().unwrap();
    let reminder = format!(
        "id={one}&patient=p002&amount=80000&first=2020-01-01&note=Reminder-{one}&action=remind"
    );
    assert_eq!(plan_post(&reminder).await, 303);
    assert_eq!(plan_post(&reminder).await, 409);
    assert_eq!(
        plan_post(
            &reminder
                .replace("p002", "p001")
                .replace(&one, &auth::id().unwrap())
                .replace("Reminder", "PrivateNote")
        )
        .await,
        303
    );
    let inbox = html_body(&app, "/patient-app", &portal).await;
    assert!(inbox.contains(&one) && !inbox.contains(&intent) && !inbox.contains("PrivateNote"));
    let payment_view = html_body(&app, "/billing?id=p002", &owner).await;
    assert!(payment_view.contains("33.334 ₫") && payment_view.contains("29/02/2092"));
    let refund = async |data: &str| {
        request(&app, "/billing/refund", &owner, Some(data))
            .await
            .status()
            .as_u16()
    };
    let nonce = auth::id().unwrap();
    for (id, expected) in [("inv-ref-1", 303), ("inv-ref-2", 409)] {
        let data = format!(
            "patient=p002&invoice={id}&amount=2500&method=cash&version={}&nonce={}",
            version(id).await,
            if expected == 303 {
                "a".repeat(64)
            } else {
                "b".repeat(64)
            }
        );
        assert_eq!(refund(&data).await, expected);
    }
    assert!(db.query_one(r#"SELECT count(*)=2 AND bool_and(
        CASE WHEN c.status='PAID' THEN c."baseAmount"=10000 AND c."commissionAmount"=1100 AND i."paidAmount"=10000
        ELSE c."baseAmount"=7500 AND c."commissionAmount"=850 AND i."paidAmount"=7500 END)
        FROM "SourceCommissionAccrual" c JOIN "ReceiptAllocation" a ON a."receiptId"=c."receiptId"
        JOIN "Invoice" i ON i.id=a."invoiceId" WHERE c.id IN ('commission-1','commission-2')"#,&[]).await.unwrap().get::<_,bool>(0));
    let back = format!(
        "invoice={bill}&patient={patient}&amount=33333&method=cash&reference=Example&nonce={nonce}&version={}",
        version(bill).await
    );
    assert_eq!(
        request(&app, "/billing/refund", &staff, Some(&back))
            .await
            .status(),
        403
    );
    assert_eq!(refund(&back.replace(patient, "p003")).await, 403);
    assert_eq!(refund(&back.replace("33333", "100001")).await, 409);
    assert_eq!(refund(&back.replace("cash", "credit_balance")).await, 400);
    let (x, y) = tokio::join!(refund(&back), refund(&back));
    assert_eq!((x, y), (303, 303));
    assert_eq!(refund(&back.replace("cash", "card")).await, 409);
    assert_eq!(
        refund(&back.replace(&nonce, &auth::id().unwrap())).await,
        409
    );
    let shares=db.query_one(r#"SELECT (metadata->'refundShares'->0->>'amount')::numeric::text,(metadata->'refundShares'->1->>'amount')::numeric::text FROM "AuditLog" WHERE "entityId"=$1 AND action='invoice.refund_recorded'"#,&[&bill]).await.unwrap();
    let mut parts = [shares.get::<_, String>(0), shares.get::<_, String>(1)];
    parts.sort();
    assert_eq!(parts, ["13333.20", "19999.80"]);
    let statement = html_body(
        &app,
        &format!("/billing/statement?patient={patient}"),
        &owner,
    )
    .await;
    assert_eq!(statement.matches("Hoàn tiền · 33.333 ₫").count(), 1);
    assert_eq!(amend(&format!("patient={patient}&invoice={bill}&version={}&action=void_direct&reason=Test&amount=66667",version(bill).await)).await,409);
    source_commission(&app, &owner, &staff, patient, bill).await;
    let rest = format!(
        "invoice={bill}&patient={patient}&amount=66667&method=bank_transfer&nonce={}&version={}",
        auth::id().unwrap(),
        version(bill).await
    );
    assert_eq!(refund(&rest).await, 303);
    assert!(db.query_one(r#"SELECT count(*)=2 AND sum(c."commissionAmount")=0 FROM "SourceCommissionAccrual" c JOIN "ReceiptAllocation" r ON r."receiptId"=c."receiptId" WHERE r."invoiceId"=$1"#,&[&bill]).await.unwrap().get::<_,bool>(0));
    assert!(db.query_one(r#"SELECT i.status='OPEN' AND i."paidAmount"=0 AND sum(p.amount)=0 AND count(*)=4 FROM "Invoice" i JOIN "Payment" p ON p."invoiceId"=i.id WHERE i.id=$1 GROUP BY i.id"#,&[&bill]).await.unwrap().get::<_,bool>(0));
    let before = html_body(&app, "/billing?q=p002", &owner).await;
    let left: i64 = before
        .split("name=\"remaining\" value=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    let balance = async || {
        let view = html_body(&app, "/billing/statement?patient=p002", &owner).await;
        view.split("Số dư sao kê</dt><dd>")
            .nth(1)
            .unwrap()
            .split("</dd>")
            .next()
            .unwrap()
            .to_owned()
    };
    let fund = format!(
        "patient=p002&operation=deposit&amount=1000&method=cash&nonce={}",
        auth::id().unwrap()
    );
    assert_eq!(submit(&fund).await, 303);
    let deposited = balance().await;
    let apply = format!(
        "patient=p002&operation=service&service=consult&remaining={left}&amount=1000&method=credit_balance&nonce={}",
        auth::id().unwrap()
    );
    assert_eq!(submit(&apply.replace("p002", "p001")).await, 403);
    assert_eq!(
        submit(&apply.replace("amount=1000", "amount=1100")).await,
        409
    );
    let (a, b) = tokio::join!(submit(&apply), submit(&apply));
    let mut outcomes = [a, b];
    outcomes.sort();
    assert_eq!(outcomes, [303, 409]);
    let pending = async || {
        db.query_one(r#"SELECT coalesce(sum(amount),0)::bigint FROM "ReceiptAllocation" WHERE "treatmentServiceId"='consult' AND "invoiceId" IS NULL"#,&[]).await.unwrap().get::<_,i64>(0)
    };
    assert_eq!(balance().await, deposited);
    let credit_amount = pending().await;
    assert!(credit_amount >= 1000);
    let issued = auth::id().unwrap();
    let issue = format!(
        "patient=p002&operation=issue&service=consult&amount={credit_amount}&nonce={issued}"
    );
    assert_eq!(submit(&issue.replace("p002", "p001")).await, 403);
    assert_eq!(
        submit(&issue.replace(&format!("amount={credit_amount}"), "amount=1")).await,
        409
    );
    assert_eq!(
        request(&app, "/billing", &staff, Some(&issue))
            .await
            .status(),
        403
    );
    let receipts = async || {
        db.query_one(
            r#"SELECT sum(amount)::text FROM "Receipt" WHERE "patientId"='p002'"#,
            &[],
        )
        .await
        .unwrap()
        .get::<_, String>(0)
    };
    let collected_before = receipts().await;
    let (x, y) = tokio::join!(submit(&issue), submit(&issue));
    let mut result = [x, y];
    result.sort();
    assert_eq!(result, [303, 409]);
    assert_eq!(receipts().await, collected_before);
    assert_eq!(pending().await, 0);
    let valid = async |id: &str, amount: i64, method: &str| {
        db.query_one(r#"SELECT EXISTS(
        SELECT FROM "Invoice" i JOIN "InvoiceItem" t ON t."invoiceId"=i.id
        JOIN "Payment" p ON p."invoiceId"=i.id JOIN "ReceiptAllocation" l ON l."invoiceId"=i.id AND l."invoiceItemId"=t.id
        WHERE i.id=$1 AND i.status='PAID' AND i."paidAmount"=i.amount AND i.amount=$2::bigint AND p.method=$3
        AND t."treatmentServiceId"='consult' AND t.amount=i.amount AND p.amount=i.amount AND l."treatmentServiceId"='consult'
        GROUP BY i.id HAVING sum(l.amount)=i.amount)"#,&[&id,&amount,&method]).await.unwrap().get::<_,bool>(0)
    };
    assert!(valid(&issued, credit_amount, "service_receipt").await);
    assert_eq!(balance().await, deposited);
    let cash = format!(
        "patient=p002&operation=service&issue=on&service=consult&remaining={}&amount=1000&method=cash&nonce={}",
        left - 1000,
        auth::id().unwrap()
    );
    assert_eq!(submit(&cash).await, 303);
    assert_eq!(submit(&cash).await, 409);
    assert_eq!(pending().await, 0);
    let receipt = cash.split("nonce=").nth(1).unwrap();
    let invoice: String = db
        .query_one(
            r#"SELECT "invoiceId" FROM "ReceiptAllocation" WHERE "receiptId"=$1"#,
            &[&receipt],
        )
        .await
        .unwrap()
        .get(0);
    assert!(valid(&invoice, 1000, "cash").await);
    let no: String = db
        .query_one(
            r#"SELECT "invoiceNo" FROM "Invoice" WHERE id=$1"#,
            &[&invoice],
        )
        .await
        .unwrap()
        .get(0);
    let printable = format!("/billing/print/{no}");
    let paid = html_body(&app, &printable, &owner).await;
    assert!(
        paid.contains("Bảo Minh") && paid.contains("Khám tổng quát") && paid.contains("1.000 ₫")
    );
    assert_eq!(request(&app, &printable, &staff, None).await.status(), 403);
    assert_eq!(request(&app, &printable, &portal, None).await.status(), 403);
    let void = format!(
        "action=void_service&invoice={invoice}&patient=p002&reason=Reissue&version={}",
        version(&invoice).await
    );
    let before_void = receipts().await;
    let paid_balance = balance().await;
    assert_ne!(paid_balance, deposited);
    let (a, b) = tokio::join!(amend(&void), amend(&void));
    let mut result = [a, b];
    result.sort();
    assert_eq!(result, [303, 409]);
    assert_eq!(pending().await, 1000);
    assert_eq!(receipts().await, before_void);
    assert_eq!(balance().await, paid_balance);
    assert!(
        db.query_one(
            r#"SELECT sum(amount)=0 AND count(*)=2 FROM "Payment" WHERE "invoiceId"=$1"#,
            &[&invoice]
        )
        .await
        .unwrap()
        .get::<_, bool>(0)
    );
    let cancelled = html_body(&app, &printable, &owner).await;
    assert!(
        cancelled.contains("Đã hủy")
            && cancelled.contains("Đảo thanh toán")
            && !cancelled.contains("Còn phải thu")
    );
    let reissued = auth::id().unwrap();
    assert_eq!(
        submit(&format!(
            "patient=p002&operation=issue&service=consult&amount=1000&nonce={reissued}"
        ))
        .await,
        303
    );
    assert!(valid(&reissued, 1000, "service_receipt").await);
    assert_eq!(receipts().await, before_void);
    assert_eq!(balance().await, paid_balance);
    for path in ["/billing?q=p002", "/patients?q=p002"] {
        let after = html_body(&app, path, &owner).await;
        assert_eq!(
            after
                .matches(&format!(
                    "Còn phải thu <strong>{}",
                    patients::money(left - 2000)
                ))
                .count(),
            2
        );
    }
    let consent = format!("patient={patient}&previous=&decision=GRANTED&confirm=yes");
    let record = async || request(&app, "/patients/consent", &staff, Some(&consent)).await;
    let (a, b) = tokio::join!(record(), record());
    let mut results = [a.status().as_u16(), b.status().as_u16()];
    results.sort();
    assert_eq!(results, [303, 409]);
    assert!(
        html_body(&app, location, &staff)
            .await
            .contains("Đã đồng ý")
    );
    schedule_history(&app, &owner, &staff).await;
    fractional_billing(&app, &owner, &portal).await;
    let sid = value("id");
    let check = pool().unwrap().get().await.unwrap();
    let rev: String = check
        .query_one(
            r#"SELECT xmin::text FROM "ServiceCatalogItem" WHERE id=$1"#,
            &[&sid],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        delete(&owner, &format!("id={sid}&version={rev}&confirm=yes")).await,
        303
    );
    assert!(check.query_one(r#"SELECT status='RETIRED' AND NOT EXISTS(SELECT FROM "ServicePrice" WHERE "serviceId"=$1 AND active) AND EXISTS(SELECT FROM "TreatmentService" WHERE "serviceCatalogItemId"=$1) FROM "ServiceCatalogItem" WHERE id=$1"#,&[&sid]).await.unwrap().get::<_,bool>(0));
    let schedule = html_body(&app, "/schedule?patient=p001", &owner).await;
    let key = schedule
        .split("name=\"appointment\" value=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap();
    let transition = async |id: &str, state: &str, chair: &str| {
        let data = format!("appointment={id}&next={state}&chair={chair}");
        request(&app, "/schedule/status", &staff, Some(&data))
            .await
            .status()
            .as_u16()
    };
    assert_eq!(transition(key, "COMPLETED", "").await, 409);
    let cancel = format!("appointment={key}&confirm=yes");
    let (first, second) = tokio::join!(
        request(&app, "/schedule/cancel", &owner, Some(&cancel)),
        request(&app, "/schedule/cancel", &owner, Some(&cancel))
    );
    let mut outcomes = [first.status().as_u16(), second.status().as_u16()];
    outcomes.sort();
    assert_eq!(outcomes, [303, 409]);
    assert_eq!(transition(key, "ARRIVED", "").await, 409);
    let schedule = html_body(&app, "/schedule?patient=p001", &owner).await;
    let second_id = schedule
        .split("name=\"appointment\" value=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap();
    assert_eq!(transition(second_id, "ARRIVED", "").await, 303);
    assert_eq!(transition(second_id, "IN_CHAIR", "two").await, 403);
    let (a, b) = tokio::join!(
        transition(second_id, "IN_CHAIR", "one"),
        transition(second_id, "IN_CHAIR", "one")
    );
    let mut pair = [a, b];
    pair.sort();
    assert_eq!(pair, [303, 409]);
    let busy_view = html_body(&app, "/schedule?patient=p001", &staff).await;
    let calendar = busy_view.split_once("class=\"panel calendar\"").unwrap().1;
    let (filters, actions) = calendar.split_once("</form>").unwrap();
    assert!(filters.contains("value=\"one\""));
    assert!(!actions.contains("value=\"one\""));
    let operation = async |cookie: &str, form: &str| {
        request(&app, "/schedule/resource", cookie, Some(form))
            .await
            .status()
            .as_u16()
    };
    let toggle = async |key: &str, next: &str| {
        let page = html_body(&app, "/schedule", &owner).await;
        let version = page
            .split(&format!("name=\"resource\" value=\"{key}\""))
            .nth(1)
            .unwrap()
            .split("name=\"revision\" value=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        format!("resource={key}&revision={version}&next={next}&patient=p001")
    };
    for key in ["chair:one", "provider:doc"] {
        assert_eq!(operation(&owner, &toggle(key, "READY").await).await, 409);
    }
    let overnight = auth::id().unwrap();
    let db = pool().unwrap().get().await.unwrap();
    db.execute(r#"INSERT INTO "Appointment"(id,"clinicId","patientId","providerId","chairId","startsAt","endsAt",reason,status,"updatedAt")
        VALUES($1,'a','p002','doc','one',now()-interval '1 day',now()-interval '20 hours','Overnight test','IN_CHAIR',now())"#,&[&overnight]).await.unwrap();
    assert!(
        html_body(&app, "/schedule", &owner)
            .await
            .contains("Overnight test")
    );
    for path in ["/schedule?status=COMPLETED", "/schedule?date=1998-01-01"] {
        assert!(
            !html_body(&app, path, &owner)
                .await
                .contains("Overnight test")
        );
    }
    assert_eq!(transition(&overnight, "COMPLETED", "").await, 303);
    assert!(
        !html_body(&app, "/schedule", &owner)
            .await
            .contains("Overnight test")
    );
    assert_eq!(
        operation(&owner, &toggle("chair:one", "READY").await).await,
        409
    );
    assert_eq!(transition(second_id, "COMPLETED", "").await, 303);
    for key in ["chair:one", "provider:doc"] {
        let data = toggle(key, "BUSY").await;
        assert_eq!(operation(&portal, &data).await, 403);
        let (a, b) = tokio::join!(operation(&staff, &data), operation(&owner, &data));
        assert!(matches!((a, b), (303, 409) | (409, 303)));
        assert_eq!(book(&body).await.status(), 403);
        assert_eq!(operation(&owner, &toggle(key, "READY").await).await, 303);
    }
    assert_eq!(
        operation(
            &owner,
            &toggle("chair:one", "BUSY")
                .await
                .replace("chair:one", "chair:two")
        )
        .await,
        409
    );
    assert_eq!(transition(second_id, "COMPLETED", "").await, 409);
    assert!(
        html_body(&app, "/schedule?patient=p001", &staff)
            .await
            .contains("value=\"one\"")
    );
    pool().unwrap().get().await.unwrap().execute(r#"INSERT INTO "Patient"(id,"fullName",phone,"organizationId","clinicId","updatedAt")
    SELECT 'page'||n,'ZZ Test '||n,'0811111'||n,'o','a',now() FROM generate_series(100,151) n ON CONFLICT DO NOTHING"#,&[]).await.unwrap();
    for route in ["patients", "billing"] {
        for key in ["id", "patientId"] {
            let view = html_body(&app, &format!("/{route}?q=ZZ+Test&{key}=page151"), &owner).await;
            assert!(view.contains(r#"<h2 class="name">ZZ Test 151</h2>"#));
            assert!(view.contains(r#"name="page" value="1""#));
            assert!(view.contains(r#"value="page151" aria-pressed="true""#));
            assert!(!view.contains("ZZ Test 100"));
        }
    }
    pool().unwrap().get().await.unwrap().batch_execute(r#"
    INSERT INTO "TreatmentService"(id,"organizationId","clinicId","patientId","createdById","serviceCode","serviceName","finalPrice","createdAt","updatedAt")
    SELECT 'history'||n,'o','a','page151','doc','SC'||n,'History service '||n,5000,'1998-01-01',now() FROM generate_series(100,200) n ON CONFLICT DO NOTHING;
    INSERT INTO "Invoice"(id,"organizationId","clinicId","patientId","invoiceNo",status,amount,"paidAmount","dueDate","createdAt","updatedAt")
    SELECT 'hist-inv'||n,'o','a','page151','INV-HIST-'||n,'PAID',5000,5000,'1998-01-01','1998-01-01',now() FROM generate_series(100,150) n ON CONFLICT DO NOTHING;
    INSERT INTO "Payment"(id,"invoiceId",amount,method,"paidAt")
    SELECT 'hist-pay'||n,'hist-inv'||n,5000,'cash','1998-01-01' FROM generate_series(100,150) n ON CONFLICT DO NOTHING;
    INSERT INTO "Receipt"(id,"organizationId","clinicId","patientId","receiptNo",method,amount,"allocatedAmount","receivedAt","updatedAt")
    SELECT 'hist-r'||n,'o','a','page151','REC-HIST-'||n,'cash',5000,5000,'1998-01-01',now() FROM generate_series(100,150) n ON CONFLICT DO NOTHING;
    INSERT INTO "ReceiptAllocation"(id,"organizationId","clinicId","patientId","receiptId","invoiceId",amount,"updatedAt")
    SELECT 'hist-alloc'||n,'o','a','page151','hist-r'||n,'hist-inv'||n,5000,now() FROM generate_series(100,150) n ON CONFLICT DO NOTHING;
    "#).await.unwrap();
    let active = html_body(&app, "/journey?patientId=page151", &owner).await;
    assert_eq!(active.matches("action=\"/journey/progress\"").count(), 25);
    assert!(active.contains("name=\"service\" value=\"history100\""));
    assert!(!active.contains("name=\"service\" value=\"history200\""));
    let past = html_body(
        &app,
        "/journey?patientId=page151&progress=4&plans=4",
        &owner,
    )
    .await;
    assert_eq!(past.matches("action=\"/journey/progress\"").count(), 1);
    assert!(past.contains("name=\"service\" value=\"history200\""));
    assert!(past.contains("name=\"id\" value=\"history200\""));
    assert!(
        past.contains("Giá niêm yết") && past.contains("Giảm giá") && past.contains("Thao tác")
    );
    assert!(past.contains("<option value=\"55\">55%</option>"));
    assert_eq!(
        request(&app, "/journey?patient=p003&progress=4", &owner, None)
            .await
            .status(),
        403
    );
    assert_eq!(
        request(&app, "/journey?patient=page151&plans=20001", &owner, None)
            .await
            .status(),
        400
    );
    pool().unwrap().get().await.unwrap().batch_execute(r#"
    INSERT INTO "Invoice"(id,"organizationId","clinicId","patientId","invoiceNo",status,amount,"paidAmount","dueDate","updatedAt")
    VALUES ('csv-branch','o','b','p003','CSV-OTHER-BRANCH','VOID',1,0,'1998-01-01',now()),
    ('csv-org','other','c','p004','CSV-OTHER-ORG','VOID',1,0,'1998-01-01',now()),
    ('csv-decimal','o','a','page150',' =test,"quoted"','PARTIAL',123.45,23.01,'1998-01-01 18:00',now())
    ON CONFLICT DO NOTHING"#).await.unwrap();
    let first = html_body(&app, "/billing?id=page151", &owner).await;
    assert!(first.contains("action=\"/billing/statement\""));
    for denied in [&staff, &portal] {
        assert_eq!(
            request(&app, "/billing/statement?patient=page151", denied, None)
                .await
                .status(),
            403
        );
    }
    for id in ["p003", "p004", "unknown"] {
        assert_eq!(
            request(
                &app,
                &format!("/billing/statement?patient={id}"),
                &owner,
                None
            )
            .await
            .status(),
            403
        );
    }
    let statement = html_body(&app, "/billing/statement?patient=page151", &owner).await;
    assert!(statement.contains("Số dư sao kê</dt><dd>0 ₫"));
    assert!(statement.contains("REC-HIST-150"));
    assert_eq!(statement.matches("class=\"statement-line\"").count(), 25);
    let older = html_body(
        &app,
        "/billing/statement?patient=page151&page=4",
        &format!("{owner}; cd_lang=en"),
    )
    .await;
    assert_eq!(older.matches("class=\"statement-line\"").count(), 2);
    assert!(older.contains("INV-HIST-100") && older.contains("Statement balance"));
    pool().unwrap().get().await.unwrap().batch_execute(r#"
    INSERT INTO "Receipt"(id,"organizationId","clinicId","patientId","receiptNo",method,amount,"allocatedAmount","updatedAt")
    VALUES ('statement-r','o','a','page150','STATEMENT-R','cash',20,20,now()) ON CONFLICT DO NOTHING;
    INSERT INTO "Payment"(id,"invoiceId",amount,method,reference)
    VALUES ('statement-p','csv-decimal',20,'cash','STATEMENT-R'),('statement-direct','csv-decimal',3.01,'cash',null)
    ON CONFLICT DO NOTHING"#).await.unwrap();
    let partial = html_body(&app, "/billing/statement?patient=page150", &owner).await;
    assert!(partial.contains("123,45 ₫"));
    assert!(partial.contains("100,44 ₫"));
    assert!(first.contains("href=\"/billing/export\""));
    for cookie in [&staff, &portal] {
        assert_eq!(
            request(&app, "/billing/invoices", cookie, None)
                .await
                .status(),
            403
        );
    }
    let register = html_body(&app, "/billing/invoices?q=INV-HIST-&kind=paid", &owner).await;
    assert_eq!(register.matches("action=\"/billing#invoices\"").count(), 25);
    assert!(register.contains("INV-HIST-100") && !register.contains("INV-HIST-150"));
    assert!(register.contains("Đã thanh toán đủ · 51"));
    let last = html_body(
        &app,
        "/billing/invoices?q=INV-HIST-&kind=standalone&page=2",
        &owner,
    )
    .await;
    assert_eq!(last.matches("action=\"/billing#invoices\"").count(), 1);
    assert!(last.contains("INV-HIST-150"));
    let selected = html_body(&app, "/billing?id=page151&invoice=hist-inv150", &owner).await;
    assert!(selected.contains("INV-HIST-150") && !selected.contains("INV-HIST-100"));
    for path in [
        "/billing?id=page150&invoice=csv-decimal",
        "/billing/print/%20%3Dtest%2C%22quoted%22",
    ] {
        let detail = html_body(&app, path, &owner).await;
        for exact in ["100,44 ₫", "23,01 ₫", "123,45 ₫"] {
            assert!(detail.contains(exact), "Missing {exact} at {path}");
        }
    }
    let decimal = html_body(
        &app,
        "/billing/invoices?q=ZZ+Test+150&kind=overdue&period=month",
        &format!("{owner}; cd_lang=en"),
    )
    .await;
    assert!(
        decimal.contains("100,44 ₫")
            && decimal.contains("Overdue · 1")
            && decimal.contains("123,45 ₫")
    );
    for url in [
        "/billing/invoices?q=CSV-OTHER",
        "/billing/invoices?q=INV-HIST-&kind=service_linked",
        "/billing/invoices?q=INV-HIST-&period=today",
        "/billing/invoices?q=INV-HIST-&period=last_month",
    ] {
        assert!(
            !html_body(&app, url, &owner)
                .await
                .contains("action=\"/billing#invoices\"")
        );
    }
    for url in [
        "/billing/invoices?kind=unknown",
        "/billing/invoices?period=tomorrow",
        "/billing/invoices?page=100001",
    ] {
        assert_eq!(request(&app, url, &owner, None).await.status(), 400);
    }
    assert_eq!(
        request(&app, "/billing?id=p001&invoice=hist-inv150", &owner, None)
            .await
            .status(),
        403
    );
    let export = request(&app, "/billing/export", &owner, None).await;
    assert_eq!(export.status(), 200);
    assert_eq!(export.headers()["content-type"], "text/csv; charset=utf-8");
    assert_eq!(export.headers()["cache-control"], "private, no-store");
    let name = export.headers()["content-disposition"]
        .to_str()
        .unwrap()
        .to_owned();
    let csv = to_bytes(export.into_body(), 16 * 1024 * 1024)
        .await
        .unwrap();
    assert!(csv.starts_with(b"\xef\xbb\xbfinvoice_no,clinic,city,patient,due_date,status,amount_vnd,paid_vnd,balance_vnd,source,exported_at\r\n"));
    let rows = csv::Reader::from_reader(&csv[..])
        .records()
        .collect::<std::result::Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(
        rows.iter()
            .filter(|r| r[0].starts_with("INV-HIST-"))
            .count(),
        51
    );
    assert!(!rows.iter().any(|r| r[0].starts_with("CSV-OTHER-")));
    let sample = rows.iter().find(|r| &r[0] == "' =test,\"quoted\"").unwrap();
    assert_eq!(
        sample.iter().take(10).skip(1).collect::<Vec<_>>(),
        [
            "Hà Nội",
            "Hà Nội",
            "ZZ Test 150",
            "1998-01-02",
            "Overdue",
            "123.45",
            "23.01",
            "100.44",
            "database"
        ]
    );
    assert_eq!(
        name,
        format!(
            "attachment; filename=codexdentist-invoices-{}.csv",
            &sample[10]
        )
    );
    let oldest = html_body(
        &app,
        "/billing?id=page151&invoices=1&receipts=2&services=1",
        &owner,
    )
    .await;
    for (new, old) in [
        ("History service 100", "History service 200"),
        ("INV-HIST-100", "INV-HIST-150"),
        ("REC-HIST-100", "REC-HIST-150"),
    ] {
        assert!(first.contains(new) && !first.contains(old), "{new}");
        assert!(oldest.contains(old) && !oldest.contains(new), "{old}");
    }
    assert_eq!(
        request(&app, "/billing?id=p004&invoices=1", &owner, None)
            .await
            .status(),
        403
    );
    assert_eq!(
        request(&app, "/logout", &owner, Some("")).await.status(),
        303
    );
    assert_eq!(request(&app, "/patients", &owner, None).await.status(), 303);
}
async fn schedule_history(app: &Router, owner: &str, staff: &str) {
    let db = pool().unwrap().get().await.unwrap();
    db.batch_execute(r#"INSERT INTO "Appointment"(id,"clinicId","patientId","providerId","startsAt","endsAt",reason,status,"updatedAt")
        SELECT 'hist-'||n,'a','p002','doc','1997-12-31 17:00'::timestamp+n*interval '10 minutes','1997-12-31 17:05'::timestamp+n*interval '10 minutes','Visit-'||n||'-end','COMPLETED',now()
        FROM generate_series(-1,144)n ON CONFLICT DO NOTHING"#).await.unwrap();
    let selection = html_body(
        app,
        "/schedule?patientId=p002&providerId=doc&chair=one",
        owner,
    )
    .await;
    let booking = selection
        .split_once(r#"method="post" action="/schedule""#)
        .unwrap()
        .1
        .split("</form>")
        .next()
        .unwrap();
    assert!(
        booking.contains(r#"value="doc" selected"#) && booking.contains(r#"value="one" selected"#)
    );
    let search = html_body(app, "/schedule?q=0900000001&date=1998-01-01", staff).await;
    assert!(search.contains(r#"name="patient" value="p002""#) && search.contains("0900000001"));
    let foreign = html_body(app, "/schedule?q=p004", owner).await;
    assert!(!foreign.contains("Tổ chức khác") && foreign.contains("Không tìm thấy bệnh nhân."));
    let first = html_body(
        app,
        "/schedule?date=1998-01-01&provider=doc&status=COMPLETED",
        staff,
    )
    .await;
    assert!(
        first.contains("Visit-0-end")
            && first.contains("Visit-99-end")
            && first.contains("01/01/1998 00:00")
    );
    assert!(
        !first.contains("Visit--1-end")
            && !first.contains("Visit-100-end")
            && !first.contains("/schedule/status")
    );
    let last = html_body(
        app,
        "/schedule?dateFrom=1998-01-01&dateTo=1998-01-01&page=1&patientId=p002",
        owner,
    )
    .await;
    assert!(
        last.contains("Visit-143-end")
            && !last.contains("Visit-144-end")
            && !last.contains("Visit-99-end")
    );
    assert!(
        html_body(
            app,
            "/schedule?dateFrom=1998-01-01&dateTo=1998-01-02&page=1",
            &format!("{owner}; cd_lang=en")
        )
        .await
        .contains("Completed")
    );
    for filters in [
        "patientId=p001",
        "status=NO_SHOW",
        "provider=owner",
        "chair=one",
    ] {
        assert!(
            !html_body(app, &format!("/schedule?date=1998-01-01&{filters}"), staff)
                .await
                .contains("Visit-0-end")
        );
    }
    for filters in [
        "date=1998-02-29",
        "dateFrom=2020-10-05&dateTo=2020-10-01",
        "status=unknown",
        "date=tomorrow",
    ] {
        assert_eq!(
            request(app, &format!("/schedule?{filters}"), owner, None)
                .await
                .status(),
            400
        );
    }
}

async fn token(r: Response) -> String {
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()["cache-control"], "private, no-store");
    let page = String::from_utf8(to_bytes(r.into_body(), 100000).await.unwrap().to_vec()).unwrap();
    page.split(r#"<code class="setup">"#)
        .nth(1)
        .unwrap()
        .split('<')
        .next()
        .unwrap()
        .to_owned()
}

async fn accounts(app: &Router, owner: &str, staff: &str) {
    let path = "/settings/accounts";
    let translated = html_body(app, path, &format!("{owner}; cd_lang=en")).await;
    for label in [
        "Staff accounts",
        "Add employee",
        "Clinic manager",
        "Full-time",
        "Manage account",
        "Employee code",
    ] {
        assert!(translated.contains(label), "{label}");
    }
    assert!(!translated.contains("Tạo tài khoản"));
    let name = &auth::id().unwrap()[..14];
    let email = format!("{name}@example.invalid");
    let add = format!("action=create&name=Test+User&email={email}&dentist=on&billing=on");
    let post = async |f: &str| request(app, path, owner, Some(f)).await;
    assert_eq!(request(app, path, staff, Some(&add)).await.status(), 403);
    assert_eq!(
        post(&add.replace("dentist=on", "manager=on&owner=on"))
            .await
            .status(),
        422
    );
    let (a, b) = tokio::join!(post(&add), post(&add));
    let (ok, duplicate) = if a.status() == 200 { (a, b) } else { (b, a) };
    assert_eq!(ok.status(), 200);
    assert_eq!(duplicate.status(), 409);
    let first = token(ok).await;
    let db = pool().unwrap().get().await.unwrap();
    let state = async || {
        let row = db
            .query_one(
                r#"SELECT id,xmin::text FROM "User" WHERE email=$1"#,
                &[&email],
            )
            .await
            .unwrap();
        format!(
            "id={}&version={}",
            row.get::<_, &str>(0),
            row.get::<_, &str>(1)
        )
    };
    let previous:String=db.query_one(r#"SELECT p."updatedAt"::text FROM "StaffProfile" p JOIN "User" u ON u.id=p."userId" WHERE u.email=$1"#,&[&email]).await.unwrap().get(0);
    let info = format!(
        "action=profile&{}&previous={previous}&name=Test+Profile&code=E{name}&phone=0123456789&contract=PART_TIME&birth=1996-02-29&hire=2020-01-01&department=Clinic&gender=Nam",
        state().await
    );
    assert_eq!(request(app, path, staff, Some(&info)).await.status(), 403);
    assert_eq!(post(&info.replace("1996", "1997")).await.status(), 400);
    assert_eq!(
        post(&info.replace("2020-01-01", "1990-01-01"))
            .await
            .status(),
        400
    );
    let (x, y) = tokio::join!(post(&info), post(&info));
    assert!(
        matches!(
            (x.status().as_u16(), y.status().as_u16()),
            (303, 409) | (409, 303)
        ),
        "{} {}",
        x.status(),
        y.status()
    );
    assert!(
        html_body(app, path, owner)
            .await
            .contains(&format!("Hồ sơ nhân viên · E{name}"))
    );
    let record=db.query_one(r#"SELECT u.id,p."updatedAt"::text FROM "StaffProfile" p JOIN "User" u ON u.id=p."userId" WHERE u.email=$1"#,&[&email]).await.unwrap();
    let id = record.get::<_, &str>(0);
    let url = format!("/staff-avatars/{id}");
    let send = async |cookie: &str, file: &[u8]| {
        let mut body=format!("--avatar\r\nContent-Disposition: form-data; name=\"version\"\r\n\r\n{}\r\n--avatar\r\nContent-Disposition: form-data; name=\"file\"; filename=\"avatar.png\"\r\nContent-Type: image/png\r\n\r\n",record.get::<_,&str>(1)).into_bytes();
        body.extend_from_slice(file);
        body.extend_from_slice(b"\r\n--avatar--\r\n");
        app.clone()
            .oneshot(
                Request::builder()
                    .uri(&url)
                    .method("POST")
                    .header("cookie", cookie)
                    .header("host", "127.0.0.1:3187")
                    .header("origin", "http://127.0.0.1:3187")
                    .header("content-type", "multipart/form-data; boundary=avatar")
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap()
            .status()
            .as_u16()
    };
    let png=hex::decode("89504e470d0a1a0a0000000d4948445200000001000000010804000000b51c0c020000000b4944415478da6364f80f00010501012718e3660000000049454e44ae426082").unwrap();
    assert_eq!(send(staff, &png).await, 403);
    assert_eq!(send(owner, b"<svg/>").await, 400);
    assert_eq!(send(owner, &png[..32]).await, 400);
    if files::configured() {
        let results = tokio::join!(send(owner, &png), send(owner, &png));
        assert!(matches!(results, (303, 409) | (409, 303)), "{results:?}");
        for suffix in ["", "?variant=thumbnail"] {
            let image = request(app, &format!("{url}{suffix}"), staff, None).await;
            assert_eq!(image.status(), 200);
            assert_eq!(image.headers()["cache-control"], "private, no-store");
            assert_eq!(image.headers()["content-type"], "image/png");
            assert!(
                to_bytes(image.into_body(), 1024)
                    .await
                    .unwrap()
                    .starts_with(b"\x89PNG")
            );
        }
        assert!(
            html_body(app, path, owner)
                .await
                .contains(&format!("{url}?variant=thumbnail"))
        );
    } else {
        assert_eq!(send(owner, &png).await, 503)
    }
    let change = async |action: &str| post(&format!("action={action}&{}", state().await)).await;
    assert_eq!(
        post("id=owner&version=1&action=disable").await.status(),
        403
    );
    assert_eq!(
        post("id=staff&version=1&action=disable").await.status(),
        403
    );
    let second = token(change("issue").await).await;
    let redeem = async |code: &str| {
        request(
            app,
            "/reset-password",
            "",
            Some(&format!(
                "code={code}&password=clinic_fixture&confirmation=clinic_fixture"
            )),
        )
        .await
        .status()
        .as_u16()
    };
    assert_eq!(redeem(&first).await, 403);
    let (a, b) = tokio::join!(redeem(&second), redeem(&second));
    let mut pair = [a, b];
    pair.sort();
    assert_eq!(pair, [303, 403]);
    let cookie = login(app, name).await;
    assert_eq!(request(app, "/billing", &cookie, None).await.status(), 200);
    assert_eq!(request(app, path, &cookie, None).await.status(), 403);
    let edit = format!("action=roles&dentist=on&{}", state().await);
    assert_eq!(post(&edit).await.status(), 303);
    assert_eq!(post(&edit).await.status(), 409);
    assert_eq!(request(app, "/patients", &cookie, None).await.status(), 303);
    let cookie = login(app, name).await;
    assert_eq!(request(app, "/billing", &cookie, None).await.status(), 403);
    assert_eq!(change("disable").await.status(), 303);
    assert_eq!(request(app, &url, staff, None).await.status(), 403);
    assert_eq!(request(app, "/patients", &cookie, None).await.status(), 303);
    assert_eq!(change("enable").await.status(), 303);
    assert_eq!(request(app, "/patients", &cookie, None).await.status(), 303);
    assert!(html_body(app, path, owner).await.contains(&email));
    let original = login(app, name).await;
    let body = format!("action=branch&branch=b&billing=on&{}", state().await);
    assert_eq!(request(app, path, staff, Some(&body)).await.status(), 403);
    assert_eq!(
        post(&body.replace("branch=b", "branch=c")).await.status(),
        403
    );
    assert_eq!(
        post(&body.replace("branch=b", "branch=a")).await.status(),
        403
    );
    assert_eq!(
        post(&body.replace("billing=on", "owner=on")).await.status(),
        422
    );
    let (one, two) = tokio::join!(post(&body), post(&body));
    assert!(matches!(
        (one.status().as_u16(), two.status().as_u16()),
        (303, 409) | (409, 303)
    ));
    assert_eq!(
        request(app, "/patients", &original, None).await.status(),
        303
    );
    let member = html_body(app, path, owner).await;
    assert!(member.contains(&email) && member.contains("Thu hồi quyền tại Huế"));
    let login_at = async |clinic: &str| {
        let form = format!("email={email}&password=clinic_fixture&clinic={clinic}");
        request(app, "/login", "", Some(&form)).await
    };
    let login_a = login_at("H%C3%A0+N%E1%BB%99i").await;
    assert_eq!(login_a.status(), 303);
    let home = login_a.headers()["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    assert_eq!(request(app, "/billing", home, None).await.status(), 403);
    assert!(html_body(app, "/clinics", home).await.contains("Huế"));
    let sw = request(app, "/clinics", home, Some("clinic=b")).await;
    assert_eq!(sw.status(), 303);
    let away = sw.headers()["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    assert_eq!(request(app, "/billing", away, None).await.status(), 200);
    if files::configured() {
        assert_eq!(request(app, &url, away, None).await.status(), 200)
    }
    assert_eq!(request(app, "/pharmacy", away, None).await.status(), 403);
    assert_eq!(request(app, path, away, None).await.status(), 403);
    let change_extra = format!("action=branch&branch=b&dentist=on&{}", state().await);
    assert_eq!(post(&change_extra).await.status(), 303);
    assert_eq!(request(app, "/patients", away, None).await.status(), 303);
    let new = login_at("Hu%E1%BA%BF").await;
    assert_eq!(new.status(), 303);
    let other = new.headers()["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    assert_eq!(request(app, "/pharmacy", other, None).await.status(), 200);
    assert_eq!(request(app, "/billing", other, None).await.status(), 403);
    let home_change = format!("action=roles&billing=on&{}", state().await);
    let home_booking = auth::id().unwrap();
    db.execute(r#"INSERT INTO "Appointment"(id,"clinicId","patientId","providerId","startsAt","endsAt",reason,status,"updatedAt")
        VALUES($1,'a','p002',$2,now()+interval '1 day',now()+interval '2 days','Test','CONFIRMED',now())"#,&[&home_booking,&id]).await.unwrap();
    let blocked = post(&home_change).await;
    assert_eq!(blocked.status(), 409);
    assert!(
        String::from_utf8(to_bytes(blocked.into_body(), 8192).await.unwrap().to_vec())
            .unwrap()
            .contains("còn lịch hẹn")
    );
    assert_eq!(request(app, "/pharmacy", other, None).await.status(), 200);
    db.execute(
        r#"UPDATE "Appointment" SET status='CANCELLED',"updatedAt"=now() WHERE id=$1"#,
        &[&home_booking],
    )
    .await
    .unwrap();
    let remove = format!("action=revoke&branch=b&{}", state().await);
    let booking = auth::id().unwrap();
    db.execute(r#"INSERT INTO "Appointment"(id,"clinicId","patientId","providerId","startsAt","endsAt",reason,status,"updatedAt")
        SELECT $1,'b','p003',id,now()+interval '1 day',now()+interval '2 days','Test','CONFIRMED',now() FROM "User" WHERE email=$2"#,&[&booking,&email]).await.unwrap();
    assert_eq!(post(&remove).await.status(), 409);
    assert_eq!(
        post(&remove.replace("action=revoke", "action=branch&billing=on"))
            .await
            .status(),
        409
    );
    assert_eq!(request(app, "/pharmacy", other, None).await.status(), 200);
    db.execute(
        r#"UPDATE "Appointment" SET status='CANCELLED',"updatedAt"=now() WHERE id=$1"#,
        &[&booking],
    )
    .await
    .unwrap();
    assert_eq!(
        post(&remove.replace("branch=b", "branch=a")).await.status(),
        403
    );
    assert_eq!(post(&remove).await.status(), 303);
    assert_eq!(post(&remove).await.status(), 409);
    assert_eq!(request(app, "/patients", other, None).await.status(), 303);
    assert_eq!(login_at("Hu%E1%BA%BF").await.status(), 403);
    let restored = login(app, name).await;
    assert_eq!(
        request(app, "/clinics", &restored, Some("clinic=b"))
            .await
            .status(),
        403
    );
    assert_eq!(
        request(app, "/pharmacy", &restored, None).await.status(),
        200
    );
    assert!(db.query_one(r#"SELECT count(*)=3 FROM "AuditLog" WHERE "entityId"=(SELECT id FROM "User" WHERE email=$1) AND action IN ('staff.branch','staff.revoke') AND metadata->>'clinicId'='b'"#,&[&email]).await.unwrap().get::<_,bool>(0));
}

async fn payroll_workflow(app: &Router, owner: &str, staff: &str) {
    let db = pool().unwrap().get().await.unwrap();
    let row=db.query_one(r#"SELECT to_char(now() AT TIME ZONE 'Asia/Ho_Chi_Minh','YYYY-MM'),sum(l.amount)::text
 FROM "CompensationAccrual" a JOIN "CompensationAccrualLine" l ON l."accrualId"=a.id
 WHERE a."organizationId"='o' AND a."clinicId"='a' AND a.status='EARNED'
 AND date_trunc('month',a."createdAt"+interval '7 hours')=date_trunc('month',now() AT TIME ZONE 'Asia/Ho_Chi_Minh')"#,&[]).await.unwrap();
    let month: &str = row.get(0);
    let expected: &str = row.get(1);
    let path = "/staff/payroll";
    let post = async |body: &str| {
        request(app, path, owner, Some(body))
            .await
            .status()
            .as_u16()
    };
    let body = format!("action=draft&month={month}");
    assert_eq!(request(app, path, staff, Some(&body)).await.status(), 403);
    assert_eq!(request(app, path, staff, None).await.status(), 403);
    assert_eq!(post("action=draft&month=2001-01").await, 409);
    assert_eq!(post("action=draft&month=2024-13").await, 400);
    let (a, b) = tokio::join!(post(&body), post(&body));
    let mut pair = [a, b];
    pair.sort();
    assert_eq!(pair, [303, 409]);
    let r=db.query_one(r#"SELECT id,"netAmount"::text FROM "PayrollRun" WHERE "organizationId"='o' AND "clinicId"='a' AND status='DRAFT'"#,&[]).await.unwrap();
    assert_eq!(r.get::<_, &str>(1), expected);
    let id: &str = r.get(0);
    db.batch_execute(r#"INSERT INTO "PayrollRun"(id,"organizationId","clinicId",status,"periodStart","periodEnd","updatedAt")
        SELECT 'past-run-'||n,'o','a','VOID','2002-01-01'::date+n*interval '1 month','2002-01-31'::date+n*interval '1 month',now()
        FROM generate_series(0,35)n ON CONFLICT DO NOTHING"#).await.unwrap();
    let report = html_body(app, path, owner).await;
    assert!(report.contains(id));
    assert!(report.contains("name=\"page\" value=\"1\""));
    let older = html_body(app, "/staff/payroll?page=1", owner).await;
    assert!(older.contains("01/01/2002"));
    let flagged = html_body(app, "/staff/payroll?review=true", owner).await;
    assert!(
        flagged.contains("01/01/2001") && flagged.contains("Số liệu cần đối chiếu. Tổng lương")
    );
    assert!(!flagged.contains(id));
    assert_eq!(
        request(app, "/staff/payroll?review=true", staff, None)
            .await
            .status(),
        403
    );
    assert!(report.contains("Số liệu cần đối chiếu"));
    let change = async |action: &str, previous: &str| {
        post(&format!(
            "id={id}&action={action}&previous={previous}&reason=Test"
        ))
        .await
    };
    assert_eq!(change("pay", "DRAFT").await, 409);
    assert_eq!(change("approve", "DRAFT").await, 303);
    assert_eq!(change("void", "DRAFT").await, 409);
    assert_eq!(change("void", "APPROVED").await, 303);
    assert_eq!(change("pay", "APPROVED").await, 409);
    let released:bool=db.query_one(r#"SELECT NOT EXISTS(SELECT FROM "CompensationAccrual" WHERE "payrollRunId"=$1)
 AND NOT EXISTS(SELECT FROM "CompensationAccrualLine" l JOIN "PayrollLine" p ON p.id=l."payrollLineId" WHERE p."payrollRunId"=$1)"#,&[&id]).await.unwrap().get(0);
    assert!(released);
    let english = html_body(app, path, &format!("{owner}; cd_lang=en")).await;
    for text in [
        "Monthly payroll",
        "Review discrepancies",
        "Payroll periods",
        "Standard workdays",
        "Import policies from CSV",
    ] {
        assert!(english.contains(text), "Missing {text}");
    }
    assert!(!english.contains("installments"));
    // The discrepancies cancel out at run level. Neither run may advance.
    for (prev, action) in [("DRAFT", "approve"), ("APPROVED", "pay")] {
        let run = auth::id().unwrap();
        db.execute(r#"INSERT INTO "PayrollRun"(id,"organizationId","clinicId",status,"periodStart","periodEnd","grossAmount","netAmount","updatedAt")
          VALUES($1,'o','a',$2::text::"PayrollStatus",'2009-01-01','2009-01-31',200,200,now())"#,&[&run,&prev]).await.unwrap();
        db.execute(r#"INSERT INTO "PayrollLine"(id,"payrollRunId","staffProfileId","employeeCode","baseAmount","bonusAmount","netAmount","updatedAt")
          VALUES($1::text||'a',$1,'emp1','NV01',95.50,4.50,99.75,now()),
                ($1||'b',$1,'emp2','NV02',100,0,100.25,now())"#,&[&run]).await.unwrap();
        let review = html_body(app, "/staff/payroll?review=true", owner).await;
        assert!(
            review.contains(&run) && review.contains("99,75 ₫") && review.contains("Thưởng 4,50 ₫")
        );
        assert!(!review.contains(&format!("name=\"action\" value=\"{action}\"")));
        assert_eq!(
            post(&format!(
                "id={run}&action={action}&previous={prev}&confirmed=on"
            ))
            .await,
            409
        );
        assert_eq!(
            post(&format!(
                "id={run}&action=void&previous={prev}&reason=Mismatch"
            ))
            .await,
            303
        );
    }
}

async fn salary_flow(app: &Router, owner: &str) {
    let email = format!("{}@example.invalid", auth::id().unwrap());
    let user = format!("action=create&name=Test+Salary&email={email}&front=on");
    let code = token(request(app, "/settings/accounts", owner, Some(&user)).await).await;
    assert_eq!(
        request(
            app,
            "/reset-password",
            "",
            Some(&format!(
                "code={code}&password=clinic_fixture&confirmation=clinic_fixture"
            ))
        )
        .await
        .status(),
        303
    );
    let employee = login(app, email.split('@').next().unwrap()).await;
    let db = pool().unwrap().get().await.unwrap();
    let r=db.query_one(r#"SELECT p.id,p."updatedAt"::text,to_char(now() AT TIME ZONE 'Asia/Ho_Chi_Minh','YYYY-MM'),p."organizationId"
 FROM "StaffProfile" p JOIN "User" u ON p."userId"=u.id WHERE u.email=$1"#,&[&email]).await.unwrap();
    let profile: &str = r.get(0);
    let ver: &str = r.get(1);
    let month: &str = r.get(2);
    let org: &str = r.get(3);
    let post = async |s: &str| {
        request(app, "/staff/payroll", owner, Some(s))
            .await
            .status()
            .as_u16()
    };
    let salary = format!("action=salary&id={profile}&previous={ver}&amount=6000000");
    assert_eq!(post(&salary.replace(profile, "emp1")).await, 409);
    assert_eq!(post(&salary).await, 303);
    assert_eq!(post(&salary).await, 409);
    let policy = "action=policy&previous=new&days=20&tax=10&insurance=2.5&amount=10000&base=on";
    assert_eq!(post(&policy.replace("tax=10", "tax=101")).await, 400);
    assert_eq!(post(policy).await, 303);
    assert_eq!(post(policy).await, 409);
    let page = html_body(app, "/staff/payroll", owner).await;
    let revision = page
        .split("name=\"revision\" value=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap();
    let path = "/staff/payroll-policy-export";
    let csv = html_body(app, path, owner).await;
    let new=csv.replace("10000.00,,,true",&format!(r#"10000.00,"{{""FRONT_DESK"":{{""taxPercent"":20}}}}","{{""{profile}"":{{""taxPercent"":10}}}}",true"#));
    assert_ne!(csv, new);
    let import = format!("action=import&confirmed=yes&revision={revision}&csv={new}");
    assert_eq!(
        post(&import.replace("taxPercent\"\":10", "taxPercent\"\":101")).await,
        400
    );
    assert_eq!(post(&import.replace(profile, "unknown")).await, 403);
    assert_eq!(
        post(&format!("{import}{}", new.lines().nth(1).unwrap())).await,
        400
    );
    assert_eq!(html_body(app, path, owner).await, csv);
    let (one, two) = tokio::join!(post(&import), post(&import));
    assert!(matches!((one, two), (303, 409) | (409, 303)), "{one} {two}");
    assert!(html_body(app, path, owner).await.contains(profile));
    for _ in 0..2 {
        let enter = format!("action=enter&profile={profile}&id={}", auth::id().unwrap());
        for f in [
            &enter,
            &enter.replace("action=enter", "action=exit&kind=NORMAL"),
        ] {
            assert_eq!(request(app, "/staff", owner, Some(f)).await.status(), 303);
        }
    }
    let income = "/employee-app/income";
    let preview = html_body(app, income, &employee).await;
    for value in [
        "Thu nhập tạm tính",
        "Tổng trước khấu trừ</dt><dd>300.000 ₫",
        "47.500 ₫",
        "252.500 ₫",
    ] {
        assert!(preview.contains(value), "Missing {value}");
    }
    assert!(!preview.contains("Phiếu lương đã duyệt"));
    assert_eq!(
        request(app, "/employee-app/income?month=2026-13", &employee, None)
            .await
            .status(),
        400
    );
    assert_eq!(
        request(app, "/employee-app/income?profile=emp1", &employee, None)
            .await
            .status(),
        400
    );
    assert_eq!(
        post(&format!("action=draft&base=on&month={month}")).await,
        303
    );
    let time = db
        .query_one(
            r#"SELECT id,xmin::text FROM "AttendanceLog" WHERE "organizationId"=$1 LIMIT 1"#,
            &[&org],
        )
        .await
        .unwrap();
    let adjust = format!(
        "action=adjust&profile={profile}&id={}&version={}&start=2000-01-01T08%3A00&end=2000-01-01T09%3A00&note=Correction&kind=NORMAL",
        time.get::<_, &str>(0),
        time.get::<_, &str>(1)
    );
    assert_eq!(
        request(app, "/staff", owner, Some(&adjust)).await.status(),
        409
    );
    let row=db.query_one(r#"SELECT id,"grossAmount"::bigint,"deductionAmount"::bigint,"netAmount"::bigint FROM "PayrollRun" WHERE "organizationId"=$1"#,&[&org]).await.unwrap();
    assert_eq!(
        [1, 2, 3].map(|n| row.get::<_, i64>(n)),
        [300000, 47500, 252500]
    );
    let id: &str = row.get(0);
    assert_eq!(
        post(&format!("action=approve&previous=DRAFT&id={id}")).await,
        303
    );
    let approved = html_body(app, income, &employee).await;
    assert!(approved.contains("Phiếu lương đã duyệt") && approved.contains("252.500 ₫"));
    assert_eq!(request(app, income, owner, None).await.status(), 403);
    let pay = format!("action=pay&previous=APPROVED&id={id}");
    assert_eq!(post(&pay).await, 409);
    let pay = format!("{pay}&confirmed=on");
    let (a, b) = tokio::join!(post(&pay), post(&pay));
    let mut results = [a, b];
    results.sort();
    assert_eq!(results, [303, 409]);
    let paid = html_body(app, income, &format!("{employee}; cd_lang=en")).await;
    assert!(
        paid.contains("Paid payslip")
            && paid.contains("252.500 ₫")
            && !paid.contains("Estimated income")
    );
    assert_eq!(
        post(&format!("action=void&previous=PAID&reason=Test&id={id}")).await,
        409
    );
    let ledger = html_body(app, &format!("/accounting?month={month}"), owner).await;
    assert!(ledger.contains("252.500") && ledger.contains("Trả lương"));
}

async fn service_workflow(app: &Router, owner: &str, staff: &str, path: &str) {
    fn field<'a>(page: &'a str, key: &str) -> &'a str {
        page.split(&format!("name=\"{key}\" value=\""))
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap()
    }
    let page = html_body(app, path, owner).await;
    assert!(!page.contains("Vật tư Huế"));
    let submit = async |data: &str| {
        request(app, path, owner, Some(data))
            .await
            .status()
            .as_u16()
    };
    let data = format!(
        "kind=step&version={}&name=Review&progress=45&minutes=10&description=Check",
        field(&page, "version")
    );
    assert_eq!(request(app, path, staff, Some(&data)).await.status(), 403);
    assert_eq!(
        submit(&data.replace("45&minutes", "101&minutes")).await,
        400
    );
    let (a, b) = tokio::join!(submit(&data), submit(&data));
    assert!(matches!((a, b), (303, 409) | (409, 303)));
    let page = html_body(app, path, owner).await;
    assert!(page.contains("2. Review · 45%"));
    let change = format!(
        "kind=step&version={}&name=Prep&progress=90&minutes=15&step={}",
        field(&page, "version"),
        field(&page, "step")
    );
    assert_eq!(submit(&change).await, 303);
    let page = html_body(app, path, owner).await;
    assert!(page.contains("3. Prep · 90%"));
    let supply = format!(
        "kind=material&version={}&item=hidden&quantity=0.25",
        field(&page, "version")
    );
    assert_eq!(submit(&supply).await, 403);
    assert_eq!(
        submit(&supply.replace("hidden", "item").replace("0.25", "0.001")).await,
        400
    );
    let manual = format!(
        "kind=material&version={}&name=Cloth&unit=Piece&quantity=0.25&required=on",
        field(&page, "version")
    );
    assert_eq!(submit(&manual).await, 303);
    assert!(
        html_body(app, path, owner)
            .await
            .contains("Cloth · 0.25 Piece")
    );
}

async fn clinical_records(app: &Router, staff: &str, portal: &str, history: &str) {
    let rev = history
        .split("name=\"journey_version\" value=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap();
    let fields = format!(
        "patient=p001&revision={rev}&goal=Demo&strategy=Test&targets=R11+R12%0AR21&confirm=yes"
    );
    let submit = async |actor: &str, s: &str| {
        request(app, "/journey/plan", actor, Some(s))
            .await
            .status()
            .as_u16()
    };
    assert_eq!(submit(portal, &fields).await, 403);
    assert_eq!(submit(staff, &fields.replace("R21", "R11+R12")).await, 400);
    let (x, y) = tokio::join!(submit(staff, &fields), submit(staff, &fields));
    assert!(matches!((x, y), (303, 409) | (409, 303)), "{x} {y}");
    let history = html_body(app, "/journey?patient=p001", staff).await;
    let rev = history
        .split("name=\"journey_version\" value=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap();
    let data = format!(
        "patient=p001&subjective=&objective=&assessment=&plan=&prognosis=&confirm=yes&history=Prior&pulse=72&pressure=Example&temperature=36.5&update_plan=yes&goal=TestGoal&strategy=TestPlan&journey_version={rev}"
    );
    let save = async || {
        request(app, "/clinical", staff, Some(&data))
            .await
            .status()
            .as_u16()
    };
    let (a, b) = tokio::join!(save(), save());
    assert!(matches!((a, b), (303, 409) | (409, 303)));
    let page = html_body(app, "/journey?patient=p001", staff).await;
    for text in [
        "R11 R12\nR21",
        "Bệnh sử: Prior",
        "Mạch: 72",
        "Nhiệt độ: 36.5",
        "Huyết áp: Example",
        "Mục tiêu điều trị: TestGoal",
        "Kế hoạch điều trị: TestPlan",
    ] {
        assert!(page.contains(text));
    }
    let db = pool().unwrap().get().await.unwrap();
    let id = auth::id().unwrap();
    let row=db.query_one(r#"INSERT INTO "ClinicalNote"(id,"patientId","authorId",objective,"updatedAt") VALUES($1,'p001','staff','Review',now()) RETURNING xmin::text"#,&[&id]).await.unwrap();
    let data = format!(
        "patient=p001&id={id}&version={}&confirm=yes",
        row.get::<_, &str>(0)
    );
    let lock = async |actor: &str, data: &str| {
        request(app, "/clinical/lock", actor, Some(data))
            .await
            .status()
            .as_u16()
    };
    assert_eq!(lock(portal, &data).await, 403);
    assert_eq!(lock(staff, &data.replace("p001", "p004")).await, 409);
    let (a, b) = tokio::join!(lock(staff, &data), lock(staff, &data));
    assert!(matches!((a, b), (303, 409) | (409, 303)));
    assert_eq!(lock(staff, &data).await, 409);
}

async fn work_items(app: &Router, staff: &str, owner: &str, portal: &str) {
    let save = async |who: &str, data: &str| {
        request(app, "/tasks", who, Some(data))
            .await
            .status()
            .as_u16()
    };
    let id = auth::id().unwrap();
    let data = format!(
        "op=create&id={id}&title=Task-{id}&detail=%3Ctest%3E&patient=p001&assignee=doc&priority=high&due=2092-02-29"
    );
    assert_eq!(save(portal, &data).await, 403);
    assert_eq!(save(staff, &data.replace("p001", "p004")).await, 403);
    assert_eq!(save(staff, &data.replace("=doc", "=portal")).await, 403);
    assert_eq!(save(staff, &data.replace("2092", "2091")).await, 400);
    let (a, b) = tokio::join!(save(staff, &data), save(staff, &data));
    assert!(matches!((a, b), (303, 409) | (409, 303)));
    let page = html_body(app, "/tasks?patient=p001", staff).await;
    assert!(page.contains(&id) && page.contains("&lt;test&gt;") && page.contains("29/02/2092"));
    let done = format!("op=done&id={id}");
    let (a, b) = tokio::join!(save(owner, &done), save(staff, &done));
    assert!(matches!((a, b), (303, 409) | (409, 303)));
    assert!(!html_body(app, "/tasks", staff).await.contains(&id));
    assert!(
        html_body(app, "/tasks?done=true", owner)
            .await
            .contains(&id)
    );
}

async fn compensation_rules(
    app: &Router,
    owner: &str,
    staff: &str,
    service: &str,
    epoch: u64,
    patient: &str,
) {
    let path = "/services/policies";
    let submit = async |s: &str| request(app, path, owner, Some(s)).await.status().as_u16();
    let create = format!(
        "op=create&code=P{epoch}&name=Pool&version=1&doctor=15.25&assistant=5&consult=20&operator=75&support=5&primary=60&secondary=40"
    );
    assert_eq!(request(app, path, staff, Some(&create)).await.status(), 403);
    for invalid in [
        create.replace("operator=75", "operator=75.01"),
        create.replace("primary=60", "primary=61"),
        create.replace("15.25", "95.01"),
        create.replace("15.25", "15.255"),
    ] {
        assert_eq!(submit(&invalid).await, 400);
    }
    let (a, b) = tokio::join!(submit(&create), submit(&create));
    assert!(matches!((a, b), (303, 409) | (409, 303)));
    let db = pool().unwrap().get().await.unwrap();
    let rule=db.query_one(r#"SELECT r.id,s.xmin::text,(SELECT count(*) FROM "ServiceCompensationPoolRule" p JOIN "ServiceCompensationShare" h ON h."poolRuleId"=p.id WHERE p."ruleId"=r.id)
 FROM "ServiceCompensationRule" r JOIN "ServiceCatalogItem" s ON s."organizationId"=r."organizationId" WHERE r.code=$1 AND s.id=$2"#,&[&format!("P{epoch}"),&service]).await.unwrap();
    assert_eq!(rule.get::<_, i64>(2), 5);
    let id = rule.get::<_, &str>(0);
    let bind = format!(
        "op=bind&service={service}&rule={id}&revision={}",
        rule.get::<_, &str>(1)
    );
    assert_eq!(submit(&bind.replace(id, "outside")).await, 403);
    assert_eq!(submit(&bind).await, 303);
    assert_eq!(submit(&bind).await, 409);
    assert!(html_body(app, path, owner).await.contains("15.25%"));
    let treatment = auth::id().unwrap();
    let plan = format!(
        "patient={patient}&catalog={service}%3A300000&targets=R16&diagnosis=Test&nonce={treatment}"
    );
    assert_eq!(
        request(app, "/journey", staff, Some(&plan)).await.status(),
        303
    );
    let retire = format!("op=retire&rule={id}&confirm=yes");
    assert_eq!(submit(&retire.replace("yes", "no")).await, 400);
    assert_eq!(submit(&retire).await, 303);
    assert_eq!(submit(&retire).await, 409);
    assert!(db.query_one(r#"SELECT "compensationRuleId"=$2 AND "compensationRuleVersion"='1' FROM "TreatmentService" WHERE id=$1"#,&[&treatment,&id]).await.unwrap().get::<_,bool>(0));
    assert!(
        db.query_one(
            r#"SELECT "defaultCompensationRuleId" IS NULL FROM "ServiceCatalogItem" WHERE id=$1"#,
            &[&service]
        )
        .await
        .unwrap()
        .get::<_, bool>(0)
    );
}

async fn locations(app: &Router, owner: &str, staff: &str) {
    let path = "/settings/locations";
    let post = async |data: &str| {
        request(app, path, owner, Some(data))
            .await
            .status()
            .as_u16()
    };
    let db = pool().unwrap().get().await.unwrap();
    let chain = auth::id().unwrap();
    let clinic = auth::id().unwrap();
    let name = &chain[..12];
    let new = format!("op=chain&id={chain}&name=Group{name}&owner=owner&specialty=DENTAL");
    assert_eq!(request(app, path, staff, Some(&new)).await.status(), 403);
    assert_eq!(post(&new.replace("owner=owner", "owner=staff")).await, 403);
    let (a, b) = tokio::join!(post(&new), post(&new));
    assert!(matches!((a, b), (303, 409) | (409, 303)));
    let version = async |id: &str| {
        db.query_one(r#"SELECT xmin::text FROM "Chain" WHERE id=$1 UNION ALL SELECT xmin::text FROM "Clinic" WHERE id=$1"#,&[&id]).await.unwrap().get::<_,String>(0)
    };
    let edit = format!("{new}&version={}&brand=NewBrand", version(&chain).await);
    assert_eq!(post(&edit).await, 303);
    assert_eq!(post(&edit).await, 409);
    let branch =
        format!("op=clinic&id={clinic}&name=Branch{name}&city=Hue&address=Central&chain={chain}");
    assert_eq!(post(&branch.replace(&chain, "other")).await, 403);
    assert_eq!(post(&branch).await, 303);
    assert!(html_body(app, "/clinics", owner).await.contains(&clinic));
    let toggle = async |op: &str, id: &str, active: &str| {
        format!(
            "op={op}&id={id}&version={}&active={active}",
            version(id).await
        )
    };
    assert_eq!(
        post(&toggle("clinic_status", "a", "false").await).await,
        409
    );
    assert_eq!(
        post(&toggle("clinic_status", "c", "false").await).await,
        409
    );
    assert_eq!(
        post(&toggle("chain_status", &chain, "false").await).await,
        409
    );
    let login = request(
        app,
        "/login",
        "",
        Some(&format!(
            "email=owner%40example.invalid&password=clinic_fixture&clinic=Branch{name}"
        )),
    )
    .await;
    assert_eq!(login.status(), 303);
    let cookie = login.headers()["set-cookie"]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    let disable = toggle("clinic_status", &clinic, "false").await;
    let (a, b) = tokio::join!(post(&disable), post(&disable));
    assert!(matches!((a, b), (303, 409) | (409, 303)));
    assert_eq!(
        post(&toggle("chain_status", &chain, "false").await).await,
        303
    );
    assert_eq!(
        post(&toggle("clinic_status", &clinic, "true").await).await,
        409
    );
    assert_eq!(
        post(&toggle("chain_status", &chain, "true").await).await,
        303
    );
    assert_eq!(
        post(&toggle("clinic_status", &clinic, "true").await).await,
        303
    );
    assert_eq!(request(app, "/settings", cookie, None).await.status(), 303);
    assert_eq!(
        post(&toggle("clinic_status", &clinic, "false").await).await,
        303
    );
    assert!(!html_body(app, "/clinics", owner).await.contains(&clinic));
    assert!(
        html_body(app, path, owner)
            .await
            .contains(&format!("Branch{name}"))
    );
}

async fn patient_files(app: &Router, owner: &str, staff: &str, portal: &str) {
    let db = pool().unwrap().get().await.unwrap();
    let version = async |id: &str| {
        db.query_one(
            r#"SELECT xmin::text FROM "PatientFile" WHERE id=$1"#,
            &[&id],
        )
        .await
        .unwrap()
        .get::<_, String>(0)
    };
    let update = async |cookie: &str, body: &str| {
        request(app, "/patient-files/review", cookie, Some(body))
            .await
            .status()
            .as_u16()
    };
    let data = format!(
        "id=local-test&patient=p001&version={}&status=QUARANTINED&until=",
        version("local-test").await
    );
    assert_eq!(update(staff, &data).await, 403);
    assert_eq!(update(owner, &data.replace("p001", "p004")).await, 409);
    assert_eq!(update(owner, &format!("{data}2091-02-29")).await, 400);
    let (a, b) = tokio::join!(update(owner, &data), update(owner, &data));
    assert!(matches!((a, b), (303, 409) | (409, 303)));
    assert_eq!(
        request(app, "/patient-files/local-test", owner, None)
            .await
            .status(),
        423
    );
    let review = async |id: &str| {
        format!(
            "id={id}&patient=p001&version={}&status=CLEAN&until=",
            version(id).await
        )
    };
    let restore = review("local-test").await;
    assert_eq!(update(owner, &restore).await, 400);
    assert_eq!(update(owner, &format!("{restore}&verified=yes")).await, 303);
    let expiry = format!("{}2001-01-01&verified=yes", review("local-test").await);
    assert_eq!(update(owner, &expiry).await, 303);
    assert_eq!(
        request(app, "/patient-files/local-test", owner, None)
            .await
            .status(),
        403
    );
    assert_eq!(
        update(
            owner,
            &format!("{}&verified=yes", review("local-test").await)
        )
        .await,
        303
    );
    let id = auth::id().unwrap();
    let media = async |cookie: &str, patient: &str, id: &str, name: &str, file: &[u8]| {
        let mut body = String::new();
        for (key, value) in [
            ("id", id),
            ("patient", patient),
            ("title", "Test PDF"),
            ("category", "DOCUMENT"),
        ] {
            body.push_str(&format!(
                "--test\r\nContent-Disposition: form-data; name=\"{key}\"\r\n\r\n{value}\r\n"
            ));
        }
        body.push_str(&format!("--test\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"));
        let mut body = body.into_bytes();
        body.extend_from_slice(file);
        body.extend_from_slice(b"\r\n--test--\r\n");
        app.clone()
            .oneshot(
                Request::builder()
                    .uri("/patient-files")
                    .method("POST")
                    .header("cookie", cookie)
                    .header("host", "127.0.0.1:3187")
                    .header("origin", "http://127.0.0.1:3187")
                    .header("content-type", "multipart/form-data; boundary=test")
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap()
            .status()
            .as_u16()
    };
    let upload = async |cookie: &str, patient: &str, file: &str| {
        media(cookie, patient, &id, "doc.pdf", file.as_bytes()).await
    };
    let bytes = "%PDF-1.4\n%synthetic\n%%EOF";
    assert_eq!(upload(portal, "p001", bytes).await, 403);
    assert_eq!(upload(staff, "p003", bytes).await, 403);
    assert_eq!(upload(staff, "p001", "invalid").await, 400);
    if cfg!(target_os = "linux") && std::env::var_os("CD_PRIVATE_ROOT").is_some() {
        let (a, b) = tokio::join!(upload(staff, "p001", bytes), upload(staff, "p001", bytes));
        assert!(matches!((a, b), (303, 409) | (409, 303)));
        let path = format!("/patient-files/{id}");
        assert_eq!(request(app, &path, owner, None).await.status(), 423);
        assert_eq!(
            update(owner, &format!("{}&verified=yes", review(&id).await)).await,
            303
        );
        assert_eq!(request(app, &path, portal, None).await.status(), 403);
        assert_eq!(
            request(app, &format!("{path}/preview"), staff, None)
                .await
                .status(),
            415
        );
        for (name, data, _) in files::model_samples() {
            let file = auth::id().unwrap();
            let path = format!("/patient-files/{file}");
            assert_eq!(media(staff, "p001", &file, name, &data).await, 303);
            assert_eq!(request(app, &path, staff, None).await.status(), 423);
            assert_eq!(
                update(owner, &format!("{}&verified=yes", review(&file).await)).await,
                303
            );
            let download = request(app, &path, staff, None).await;
            let ext = name.rsplit('.').next().unwrap().to_ascii_lowercase();
            assert_eq!(
                download.headers()["content-disposition"],
                format!("attachment; filename=\"patient-file.{ext}\"")
            );
            assert_eq!(
                to_bytes(download.into_body(), 1024).await.unwrap().as_ref(),
                data
            );
        }
        let mesh = auth::id().unwrap();
        let obj = b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf 1 2 3 4\n";
        assert_eq!(media(staff, "p001", &mesh, "test.obj", obj).await, 303);
        let model = format!("/patient-files/{mesh}/model");
        let geometry = format!("/patient-files/{mesh}/mesh");
        assert_eq!(request(app, &geometry, staff, None).await.status(), 423);
        assert_eq!(request(app, &model, staff, None).await.status(), 403);
        assert_eq!(
            update(owner, &format!("{}&verified=yes", review(&mesh).await)).await,
            303
        );
        assert_eq!(request(app, &geometry, portal, None).await.status(), 403);
        assert_eq!(request(app, &model, portal, None).await.status(), 403);
        let english = html_body(app, &model, &format!("{staff}; cd_lang=en")).await;
        assert!(english.contains("Rotate left") && english.contains("Loading model"));
        let document = request(app, &model, staff, None).await;
        assert_eq!(document.status(), 200);
        assert!(
            document.headers()["content-security-policy"]
                .to_str()
                .unwrap()
                .contains("script-src 'self'")
        );
        let response = request(app, &geometry, staff, None).await;
        assert_eq!(response.status(), 200);
        assert_eq!(response.headers()["cache-control"], "private, no-store");
        assert_eq!(to_bytes(response.into_body(), 100).await.unwrap().len(), 72);
        assert_eq!(
            request(app, &format!("{path}/mesh"), staff, None)
                .await
                .status(),
            415
        );
        let image = auth::id().unwrap();
        let png=hex::decode("89504e470d0a1a0a0000000d4948445200000001000000010804000000b51c0c020000000b4944415478da6364f80f00010501012718e3660000000049454e44ae426082").unwrap();
        assert_eq!(media(staff, "p001", &image, "test.png", &png).await, 303);
        let preview = format!("/patient-files/{image}/preview");
        assert_eq!(request(app, &preview, staff, None).await.status(), 423);
        assert_eq!(
            update(owner, &format!("{}&verified=yes", review(&image).await)).await,
            303
        );
        assert_eq!(request(app, &preview, portal, None).await.status(), 403);
        let response = request(app, &preview, staff, None).await;
        assert_eq!(response.status(), 200);
        assert_eq!(response.headers()["content-type"], "image/png");
        assert_eq!(response.headers()["content-disposition"], "inline");
        assert_eq!(response.headers()["cache-control"], "private, no-store");
        assert_eq!(
            to_bytes(response.into_body(), 100).await.unwrap().as_ref(),
            png
        );
        let response = request(app, &path, staff, None).await;
        assert_eq!(response.status(), 200);
        assert_eq!(
            to_bytes(response.into_body(), 100).await.unwrap().as_ref(),
            bytes.as_bytes()
        );
    } else {
        assert_eq!(upload(staff, "p001", bytes).await, 503);
        assert!(
            db.query_opt(r#"SELECT id FROM "PatientFile" WHERE id=$1"#, &[&id])
                .await
                .unwrap()
                .is_none()
        );
    }
}

async fn source_commission(app: &Router, owner: &str, staff: &str, patient: &str, bill: &str) {
    let path = "/settings/commissions";
    let post = async |s: &str| request(app, path, owner, Some(s)).await.status().as_u16();
    let change =
        format!("op=source&patient={patient}&previous=ZALO&source=PARTNER&reason=Correction");
    assert_eq!(request(app, path, staff, Some(&change)).await.status(), 403);
    assert_eq!(post(&change).await, 303);
    assert_eq!(post(&change).await, 409);
    let create = "op=create&source=PARTNER&name=TestPolicy&rate=10&fixed=100";
    assert_eq!(post(&create.replace("rate=10", "rate=101")).await, 400);
    let db = pool().unwrap().get().await.unwrap();
    if db.query_opt(r#"SELECT id FROM "SourceCommissionPolicy" WHERE "organizationId"='o' AND source='PARTNER'"#,&[]).await.unwrap().is_none(){
    assert_eq!(post(create).await,303);
 }
    assert_eq!(post(create).await, 409);
    let (a, b) = tokio::join!(post("op=generate"), post("op=generate"));
    assert_eq!((a, b), (303, 303));
    let rows=db.query(r#"SELECT c.id,c.xmin::text,c."baseAmount"::text,c."commissionAmount"::bigint FROM "SourceCommissionAccrual" c JOIN "ReceiptAllocation" r ON r."receiptId"=c."receiptId" WHERE r."invoiceId"=$1 ORDER BY c."baseAmount""#,&[&bill]).await.unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].get::<_, &str>(2), "26666.80");
    assert_eq!(rows[1].get::<_, &str>(2), "40000.20");
    assert_eq!(rows[0].get::<_, i64>(3), 2767);
    assert_eq!(rows[1].get::<_, i64>(3), 4100);
    let id = rows[0].get::<_, &str>(0);
    let approve = format!("op=APPROVED&id={id}&version={}", rows[0].get::<_, &str>(1));
    assert_eq!(post(&approve.replace("APPROVED", "PAID")).await, 409);
    let (a, b) = tokio::join!(post(&approve), post(&approve));
    assert!(matches!((a, b), (303, 409) | (409, 303)));
    assert!(html_body(app, path, owner).await.contains("TestPolicy"));
    let invoice = auth::id().unwrap();
    let receipt = auth::id().unwrap();
    for body in [
        format!("patient={patient}&amount=10000&operation=invoice&due=2090-01-01&nonce={invoice}"),
        format!(
            "patient={patient}&operation=pay&total=10000&invoice={invoice}&paid=0&amount=10000&method=cash&nonce={receipt}"
        ),
    ] {
        assert_eq!(
            request(app, "/billing", owner, Some(&body)).await.status(),
            303
        );
    }
    assert_eq!(post("op=generate").await, 303);
    let transition = async |op: &str| {
        let r = db
            .query_one(
                r#"SELECT id,xmin::text FROM "SourceCommissionAccrual" WHERE "receiptId"=$1"#,
                &[&receipt],
            )
            .await
            .unwrap();
        format!(
            "op={op}&id={}&version={}",
            r.get::<_, &str>(0),
            r.get::<_, &str>(1)
        )
    };
    assert_eq!(post(&transition("APPROVED").await).await, 303);
    let pay = transition("PAID").await;
    let (a, b) = tokio::join!(post(&pay), post(&pay));
    assert!(matches!((a, b), (303, 409) | (409, 303)));
    assert_eq!(post(&transition("VOID").await).await, 409);
    let version = db
        .query_one(
            r#"SELECT xmin::text FROM "Invoice" WHERE id=$1"#,
            &[&invoice],
        )
        .await
        .unwrap()
        .get::<_, String>(0);
    let refund = format!(
        "patient={patient}&invoice={invoice}&amount=1000&method=cash&version={version}&nonce={}",
        auth::id().unwrap()
    );
    assert_eq!(
        request(app, "/billing/refund", owner, Some(&refund))
            .await
            .status(),
        409
    );
    let amend = async |actor: &str, body: &str| {
        request(app, "/billing/revise", actor, Some(body))
            .await
            .status()
            .as_u16()
    };
    let data = format!(
        "patient={patient}&invoice={invoice}&version={version}&action=void_direct&reason=Correction&amount=10000"
    );
    assert_eq!(amend(staff, &data).await, 403);
    assert_eq!(
        amend(owner, &data.replace("amount=10000", "amount=9999")).await,
        409
    );
    assert_eq!(amend(owner, &data.replace(patient, "p003")).await, 403);
    let (x, y) = tokio::join!(amend(owner, &data), amend(owner, &data));
    assert!(matches!((x, y), (303, 409) | (409, 303)), "{x} {y}");
    assert!(db.query_one(r#"SELECT i.status='VOID' AND i."paidAmount"=0 AND
      (SELECT sum(amount)=0 AND count(*)=2 FROM "Payment" WHERE "invoiceId"=i.id) AND
      NOT EXISTS(SELECT FROM "ReceiptAllocation" WHERE "invoiceId"=i.id) AND
      (SELECT amount=32000 FROM "PatientCreditBalance" WHERE "patientId"=i."patientId") AND
      (SELECT "allocatedAmount"=0 AND "unallocatedAmount"=10000 FROM "Receipt" WHERE id=$2) AND
      (SELECT status='PAID' AND "baseAmount"=10000 AND "commissionAmount"=1100 FROM "SourceCommissionAccrual" WHERE "receiptId"=$2) AND
      (SELECT count(*)=1 FROM "AuditLog" WHERE "entityId"=i.id AND action='invoice.voided'
        AND metadata->'commissionBasisSnapshots'->0->>'receiptId'=$2 AND (metadata->'directReceiptReleases'->0->>'amount')::numeric=10000
        AND metadata->>'voidReversalPaymentId'=(SELECT id FROM "Payment" WHERE "invoiceId"=i.id AND method='void_reversal'))
      FROM "Invoice" i WHERE i.id=$1"#,&[&invoice,&receipt]).await.unwrap().get::<_,bool>(0));
    let partial = auth::id().unwrap();
    for body in [
        format!("patient={patient}&amount=20000&operation=invoice&due=2090-01-01&nonce={partial}"),
        format!(
            "patient={patient}&operation=pay&total=20000&invoice={partial}&paid=0&amount=7000&method=cash&nonce={}",
            auth::id().unwrap()
        ),
        format!(
            "patient={patient}&operation=pay&total=20000&invoice={partial}&paid=7000&amount=2000&method=card&nonce={}",
            auth::id().unwrap()
        ),
    ] {
        assert_eq!(
            request(app, "/billing", owner, Some(&body)).await.status(),
            303
        );
    }
    let rev: String = db
        .query_one(
            r#"SELECT xmin::text FROM "Invoice" WHERE id=$1"#,
            &[&partial],
        )
        .await
        .unwrap()
        .get(0);
    let body = format!(
        "patient={patient}&invoice={partial}&version={rev}&action=void_direct&reason=Test&amount=9000"
    );
    assert_eq!(amend(owner, &body).await, 303);
    assert!(db.query_one(r#"SELECT amount=41000 AND (SELECT jsonb_array_length(metadata->'directReceiptReleases')=2 FROM "AuditLog" WHERE "entityId"=$1 AND action='invoice.voided') FROM "PatientCreditBalance" WHERE "patientId"=$2"#,&[&partial,&patient]).await.unwrap().get::<_,bool>(0));
}

async fn announcements(app: &Router, owner: &str, staff: &str, portal: &str) {
    let failed = auth::id().unwrap();
    pool().unwrap().get().await.unwrap().execute(r#"INSERT INTO "Notification"(id,"organizationId","clinicId","userId",channel,status,recipient,subject,body,"updatedAt") VALUES($1,'o','a','staff','IN_APP','FAILED','staff@example.invalid','Retry local','Test',now())"#,&[&failed]).await.unwrap();
    let data = format!("id={failed}");
    let retry = async |who: &str| {
        request(app, "/notifications/retry", who, Some(&data))
            .await
            .status()
            .as_u16()
    };
    assert_eq!(retry(staff).await, 403);
    assert!(
        html_body(app, "/notifications", owner)
            .await
            .contains("Retry local")
    );
    let (x, y) = tokio::join!(retry(owner), retry(owner));
    assert!(matches!((x, y), (303, 409) | (409, 303)));
    assert!(
        html_body(app, "/notifications", staff)
            .await
            .contains("Retry local")
    );

    let path = "/notifications";
    let id = auth::id().unwrap();
    let post = async |s: &str| request(app, path, owner, Some(s)).await.status().as_u16();
    let data = format!(
        "id={id}&priority=high&subject=Demo{id}&body=%3Ctest%3E&user_staff=on&role_DENTIST=on&link=%2Fschedule"
    );
    assert_eq!(request(app, path, staff, Some(&data)).await.status(), 403);
    assert_eq!(request(app, path, portal, None).await.status(), 403);
    assert_eq!(post(&data.replace("user_staff", "user_portal")).await, 403);
    assert_eq!(post(&data.replace("user_staff", "clinic_c")).await, 403);
    assert_eq!(
        post(&data.replace("%2Fschedule", "%2F%2Foutside.invalid")).await,
        400
    );
    let (a, b) = tokio::join!(post(&data), post(&data));
    assert!(matches!((a, b), (303, 409) | (409, 303)));
    let inbox = html_body(app, path, staff).await;
    assert_eq!(inbox.matches(&format!("Demo{id}")).count(), 1);
    assert!(inbox.contains("&lt;test&gt;"));
    assert!(
        !html_body(app, path, owner)
            .await
            .contains(&format!("Demo{id}"))
    );
    let db = pool().unwrap().get().await.unwrap();
    assert!(db.query_one(r#"SELECT count(*)=count(DISTINCT "userId") AND bool_and("userId"<>'portal' AND "patientId" IS NULL AND "organizationId"='o') FROM "Notification" WHERE subject=$1"#,&[&format!("Demo{id}")]).await.unwrap().get::<_,bool>(0));
}

async fn fractional_billing(app: &Router, owner: &str, portal: &str) {
    let db = pool().unwrap().get().await.unwrap();
    let patient = auth::id().unwrap();
    let service = auth::id().unwrap();
    db.execute(
        r#"INSERT INTO "Patient"(id,"fullName",phone,"organizationId","clinicId","updatedAt")
    VALUES ($1,'Decimal Test',$2,'o','a',now())"#,
        &[&patient, &&patient[..12]],
    )
    .await
    .unwrap();
    db.execute(r#"INSERT INTO "TreatmentService"(id,"organizationId","clinicId","patientId","createdById","serviceCode","serviceName","finalPrice","currentProgressPercent",status,"updatedAt")
    VALUES ($1,'o','a',$2,'doc','DC','Fractional',1000.25,50,'IN_PROGRESS',now())"#,&[&service,&patient]).await.unwrap();
    let post = async |path: &str, data: &str| {
        request(app, path, owner, Some(data))
            .await
            .status()
            .as_u16()
    };
    let version = async |id: &str| {
        db.query_one(r#"SELECT xmin::text FROM "Invoice" WHERE id=$1"#, &[&id])
            .await
            .unwrap()
            .get::<_, String>(0)
    };
    let collect = format!(
        "patient={patient}&operation=service&service={service}&remaining=1000.25&amount=1000.24&method=cash&issue=on&nonce={}",
        auth::id().unwrap()
    );
    for bad in ["1000.241", "1e3", "1,000.24", "-1", "10000000000", "NaN"] {
        assert_eq!(
            post("/billing", &collect.replace("1000.24", bad)).await,
            400
        );
    }
    let (x, y) = tokio::join!(post("/billing", &collect), post("/billing", &collect));
    assert!(matches!((x, y), (303, 409) | (409, 303)));
    for route in ["patients", "billing"] {
        let html = html_body(app, &format!("/{route}?q={patient}"), owner).await;
        assert_eq!(html.matches("Còn phải thu <strong>0,01 ₫").count(), 2);
        if route == "billing" {
            assert!(
                html.contains("name=\"remaining\" value=\"0.01\"") && html.contains("1.000,24 ₫")
            )
        }
    }
    let sid:String=db.query_one(r#"SELECT id FROM "Invoice" WHERE "patientId"=$1 AND amount=1000.24 AND "paidAmount"=amount"#,&[&patient]).await.unwrap().get(0);
    assert_eq!(
        post(
            "/billing/revise",
            &format!(
                "patient={patient}&invoice={sid}&version={}&action=void_service&reason=Correction",
                version(&sid).await
            )
        )
        .await,
        303
    );
    assert_eq!(
        post(
            "/billing",
            &format!(
                "patient={patient}&operation=issue&service={service}&amount=1000.24&nonce={}",
                auth::id().unwrap()
            )
        )
        .await,
        303
    );
    for reverse in [false, true] {
        let id = auth::id().unwrap();
        assert_eq!(
            post(
                "/billing",
                &format!(
                    "patient={patient}&operation=invoice&amount=20.02&due=2090-01-01&nonce={id}"
                )
            )
            .await,
            303
        );
        assert_eq!(post("/billing/revise",&format!("patient={patient}&invoice={id}&version={}&action=adjust&amount=20.01&reason=Correction",version(&id).await)).await,303);
        assert_eq!(post("/billing",&format!("patient={patient}&operation=pay&invoice={id}&total=20.01&paid=0&amount=20.02&method=cash&nonce={}",auth::id().unwrap())).await,303);
        if reverse {
            let undo = format!(
                "patient={patient}&invoice={id}&version={}&action=void_direct&amount=20.01&reason=Correction",
                version(&id).await
            );
            assert_eq!(post("/billing/revise", &undo).await, 303);
            assert_eq!(post("/billing/revise", &undo).await, 409);
        } else {
            let refund = format!(
                "patient={patient}&invoice={id}&version={}&amount=0.01&method=cash&nonce={}",
                version(&id).await,
                auth::id().unwrap()
            );
            let (a, b) = tokio::join!(
                post("/billing/refund", &refund),
                post("/billing/refund", &refund)
            );
            assert_eq!((a, b), (303, 303));
            assert_eq!(
                post("/billing/refund", &refund.replace("0.01", "0.02")).await,
                409
            );
            assert!(db.query_one(r#"SELECT "paidAmount"=20 AND status='PARTIAL' AND (SELECT sum(amount) FROM "Payment" WHERE "invoiceId"=$1)=20 FROM "Invoice" WHERE id=$1"#,&[&id]).await.unwrap().get::<_,bool>(0));
        }
    }
    assert!(
        db.query_one(
            r#"SELECT amount=20.03 FROM "PatientCreditBalance" WHERE "patientId"=$1"#,
            &[&patient]
        )
        .await
        .unwrap()
        .get::<_, bool>(0)
    );
    let plan = auth::id().unwrap();
    assert_eq!(post("/billing/plan",&format!("id={plan}&patient={patient}&action=plan&amount=100.05&first=2090-01-01&count=3&days=30")).await,303);
    assert!(db.query_one(r#"SELECT sum(i.amount)=100.05 AND count(*)=3 AND max(i.amount) FILTER (WHERE i.sequence=3)=34.05
        AND bool_and((n.metadata->>'amount')::numeric=i.amount)
        FROM "PaymentPlanInstallment" i JOIN "Notification" n ON n.id=i."notificationId" WHERE i."paymentPlanId"=$1"#,&[&plan]).await.unwrap().get::<_,bool>(0));
    let portal_invoice = auth::id().unwrap();
    assert_eq!(post("/billing",&format!("patient=p002&operation=invoice&amount=1500.02&due=1990-01-01&nonce={portal_invoice}")).await,303);
    assert!(
        html_body(app, "/patient-app", portal)
            .await
            .contains("1.500,02 ₫")
    );
    assert_eq!(
        post(
            "/billing",
            &format!(
                "patient=p002&operation=deposit&amount=1500.02&method=cash&nonce={}",
                auth::id().unwrap()
            )
        )
        .await,
        303
    );
    let version: String = db
        .query_one(
            r#"SELECT xmin::text FROM "Invoice" WHERE id=$1"#,
            &[&portal_invoice],
        )
        .await
        .unwrap()
        .get(0);
    let pay = async |id: &str, rev: &str| {
        request(
            app,
            "/patient-app",
            portal,
            Some(&format!("kind=credit&id={id}&version={rev}&confirm=yes")),
        )
        .await
        .status()
        .as_u16()
    };
    assert_eq!(pay("outside", &version).await, 403);
    assert_eq!(pay(&portal_invoice, "0").await, 409);
    let (a, b) = tokio::join!(
        pay(&portal_invoice, &version),
        pay(&portal_invoice, &version)
    );
    assert!(matches!((a, b), (303, 409) | (409, 303)));
    assert!(db.query_one(r#"SELECT status='PAID' AND "paidAmount"=1500.02 AND (SELECT count(*)=1 FROM "Payment" WHERE "invoiceId"=$1 AND method='credit_balance') FROM "Invoice" WHERE id=$1"#,&[&portal_invoice]).await.unwrap().get::<_,bool>(0));
    let outstanding:i64=db.query_one(r#"SELECT (sum(greatest(amount-"paidAmount",0))*100)::bigint FROM "Invoice" WHERE "clinicId"='a' AND "organizationId"='o' AND status NOT IN ('PAID','VOID')"#,&[]).await.unwrap().get(0);
    assert!(html_body(app, "/reports", owner).await.contains(&format!(
        "Dư nợ hóa đơn mọi kỳ</dt><dd>{}",
        billing::exact(outstanding)
    )));
}

#[tokio::test]
async fn proxy_boundary() {
    let app = router_for(pool().unwrap(), Endpoint::Proxy);
    let submit =
        async |path: &str, host: &str, proto: &str, origin: &str, body: &str, cookie: &str| {
            let req = Request::builder()
                .method("POST")
                .uri(path)
                .header("host", host)
                .header("origin", origin)
                .header("x-forwarded-proto", proto)
                .header("cookie", cookie)
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(body.to_owned()))
                .unwrap();
            app.clone().oneshot(req).await.unwrap()
        };
    let host = "codexdentist.com";
    let origin = "https://codexdentist.com";
    for (h, p, o) in [
        (host, "http", origin),
        (host, "https,http", origin),
        ("other.invalid", "https", origin),
        (host, "https", "https://other.invalid"),
        (host, "https", "null"),
    ] {
        assert_eq!(
            submit("/language", h, p, o, "lang=en&back=/", "")
                .await
                .status(),
            403
        );
    }
    let changed = submit("/language", host, "https", origin, "lang=en&back=/", "").await;
    assert_eq!(changed.status(), 303);
    let cookie = changed.headers()["set-cookie"].to_str().unwrap();
    assert!(cookie.starts_with("__Host-cd_lang=en;") && cookie.contains("; Secure"));
    let response = submit(
        "/login",
        host,
        "https",
        origin,
        "email=staff%40example.invalid&password=clinic_fixture",
        "",
    )
    .await;
    assert_eq!(response.status(), 303);
    let cookie = response.headers()["set-cookie"].to_str().unwrap();
    assert!(
        cookie.starts_with("__Host-cd_session=")
            && cookie.contains("; Secure")
            && cookie.contains("HttpOnly")
    );
    let token = cookie.split(';').next().unwrap();
    let denied = submit(
        "/logout",
        host,
        "https",
        origin,
        "",
        &token.replace("__Host-cd_session", "cd_local"),
    )
    .await;
    assert!(denied.headers().get("set-cookie").is_none());
    let logout = submit("/logout", host, "https", origin, "", token).await;
    let expired = logout.headers()["set-cookie"].to_str().unwrap();
    assert!(
        expired.starts_with("__Host-cd_session=;")
            && expired.contains("Max-Age=0")
            && expired.contains("; Secure")
    );
}

#[tokio::test]
async fn asset_boundary() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use sha2::{Digest, Sha256};
    let app = router(pool().unwrap());
    let response = request(&app, "/login", "", None).await;
    assert_eq!(response.headers()["cache-control"], "private, no-store");
    let policy = response.headers()["content-security-policy"]
        .to_str()
        .unwrap()
        .to_owned();
    let html = String::from_utf8(
        to_bytes(response.into_body(), 100000)
            .await
            .unwrap()
            .to_vec(),
    )
    .unwrap();
    assert!(!html.contains("rel=\"stylesheet\""));
    let css = html
        .split_once("<style>")
        .unwrap()
        .1
        .split_once("</style>")
        .unwrap()
        .0;
    assert!(!css.is_empty() && !policy.contains("unsafe-inline"));
    assert!(policy.contains(&format!(
        "'sha256-{}'",
        STANDARD.encode(Sha256::digest(css))
    )));
    let font = request(&app, "/fonts/v1/be-vietnam-pro-400.woff2", "", None).await;
    assert_eq!(font.headers()["content-type"], "font/woff2");
    assert_eq!(
        font.headers()["cache-control"],
        "public, max-age=31536000, immutable"
    );
    let unknown = request(&app, "/fonts/v1/unknown.woff2", "", None).await;
    assert_eq!(unknown.status(), 404);
    assert_eq!(unknown.headers()["cache-control"], "private, no-store");
    for route in ["/menu.js", "/app.css", "/model.js", "/teeth/11-adult.svg"] {
        let path = views::asset(route);
        let r = request(&app, &path, "", None).await;
        assert_eq!(r.status(), 200);
        assert_eq!(
            r.headers()["cache-control"],
            "public, max-age=31536000, immutable"
        );
        assert!(r.headers().get("set-cookie").is_none());
        assert_eq!(
            request(&app, &format!("{route}?v=wrong"), "", None)
                .await
                .headers()["cache-control"],
            "private, no-store"
        );
    }
    for route in [
        "/teeth/invalid.svg",
        "/login",
        "/patients",
        "/patient-files/private",
        "/api/health",
    ] {
        assert_eq!(
            request(&app, &views::asset(route), "", None)
                .await
                .headers()["cache-control"],
            "private, no-store"
        );
    }
}
