use super::demo::seed_demo_workspace_data_tx;
use super::passwords::random_hex;
use crate::AppState;
use crate::dates::iso_utc;
use crate::db::{AuditLogEntry, generate_id, to_utc_primitive, write_audit_log};
use crate::error::{ApiError, ApiResult};
use crate::permissions::{AppRole, RoleAssignment};
use crate::security::extract_hostname;
use crate::session::{
    AppSession, AppSessionClinic, SESSION_TTL_SECONDS, format_session_set_cookie,
    generate_session_id, hash_session_token, sign_session_cookie, unix_millis,
};
use axum::Json;
use axum::http::header::{HeaderValue, SET_COOKIE, USER_AGENT};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde_json::json;
use time::{Duration, OffsetDateTime, PrimitiveDateTime};
use tokio_postgres::Transaction;

const FIRST_RUN_LOCK_ID: i64 = 2_026_072_701;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProvisionedWorkspaceResponse {
    pub ok: bool,
    pub session: AppSession,
    pub organization_id: String,
    pub organization_slug: String,
    pub clinic_id: String,
    pub workspace_expires_at: Option<i64>,
}

pub(super) struct WorkspaceCreationInput<'a> {
    pub(super) org_name: &'a str,
    pub(super) slug: &'a str,
    pub(super) owner_email: &'a str,
    pub(super) owner_full_name: &'a str,
    pub(super) password_hash: &'a str,
    pub(super) clinic_name: &'a str,
    pub(super) city: &'a str,
    pub(super) address: &'a str,
    pub(super) is_demo: bool,
    pub(super) demo_expires_at: Option<OffsetDateTime>,
    pub(super) trial_ends_at: Option<OffsetDateTime>,
    pub(super) seed_demo_data: bool,
    pub(super) require_empty_database: bool,
    pub(super) ip_address: Option<&'a str>,
}

pub(super) struct ProvisionedWorkspace {
    pub(super) organization_id: String,
    pub(super) organization_name: String,
    pub(super) organization_slug: String,
    pub(super) clinic_id: String,
    pub(super) clinic_name: String,
    pub(super) clinic_city: String,
    pub(super) owner_id: String,
    pub(super) owner_email: String,
    pub(super) owner_full_name: String,
    pub(super) is_demo: bool,
    pub(super) workspace_expires_at: Option<OffsetDateTime>,
}

pub(super) enum WorkspaceProvisionError {
    AlreadyInitialized,
    EmailConflict,
    SlugConflict,
    Api(ApiError),
}

impl From<ApiError> for WorkspaceProvisionError {
    fn from(err: ApiError) -> Self {
        Self::Api(err)
    }
}

impl From<tokio_postgres::Error> for WorkspaceProvisionError {
    fn from(err: tokio_postgres::Error) -> Self {
        if let Some(db_err) = err.as_db_error()
            && db_err.code().code() == "23505"
        {
            let constraint = db_err.constraint().unwrap_or_default().to_lowercase();
            if constraint.contains("email") {
                return Self::EmailConflict;
            }
            if constraint.contains("slug") {
                return Self::SlugConflict;
            }
        }
        Self::Api(ApiError::from(err))
    }
}

pub(super) async fn create_organization_workspace_tx(
    tx: &Transaction<'_>,
    input: WorkspaceCreationInput<'_>,
) -> Result<ProvisionedWorkspace, WorkspaceProvisionError> {
    if input.require_empty_database {
        tx.execute("SELECT pg_advisory_xact_lock($1)", &[&FIRST_RUN_LOCK_ID])
            .await?;

        let counts = tx
            .query_one(
                r#"SELECT
                       (SELECT COUNT(*) FROM "Organization")::bigint,
                       (SELECT COUNT(*) FROM "User")::bigint"#,
                &[],
            )
            .await?;
        let org_count: i64 = counts.get(0);
        let user_count: i64 = counts.get(1);
        if org_count > 0 || user_count > 0 {
            return Err(WorkspaceProvisionError::AlreadyInitialized);
        }
    }

    let now_dt = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now_dt);
    let demo_exp_p = input.demo_expires_at.map(to_utc_primitive);
    let trial_end_p = input.trial_ends_at.map(to_utc_primitive);

    let org_id = generate_id("org_")?;
    let chain_id = generate_id("chn_")?;
    let clinic_id = generate_id("cln_")?;
    let owner_id = generate_id("usr_")?;
    let role_assign_id = generate_id("ura_")?;
    let chair1_id = generate_id("chr_")?;
    let chair2_id = generate_id("chr_")?;

    tx.execute(
        r#"INSERT INTO "Organization" (
               "id", "name", "slug", "primaryDomain", "locale",
               "isDemo", "demoExpiresAt", "trialEndsAt", "createdAt", "updatedAt"
           )
           VALUES ($1, $2, $3, NULL, 'vi-VN', $4, $5, $6, $7, $7)"#,
        &[
            &org_id,
            &input.org_name,
            &input.slug,
            &input.is_demo,
            &demo_exp_p,
            &trial_end_p,
            &now_p,
        ],
    )
    .await?;

    tx.execute(
        r#"INSERT INTO "Chain" (
               "id", "organizationId", "name", "brandName", "specialty", "active",
               "createdAt", "updatedAt"
           )
           VALUES ($1, $2, $3, $3, 'DENTAL', true, $4, $4)"#,
        &[&chain_id, &org_id, &input.org_name, &now_p],
    )
    .await?;

    tx.execute(
        r#"INSERT INTO "Clinic" (
               "id", "organizationId", "chainId", "name", "city", "address",
               "active", "createdAt", "updatedAt"
           )
           VALUES ($1, $2, $3, $4, $5, $6, true, $7, $7)"#,
        &[
            &clinic_id,
            &org_id,
            &chain_id,
            &input.clinic_name,
            &input.city,
            &input.address,
            &now_p,
        ],
    )
    .await?;

    tx.execute(
        r#"INSERT INTO "User" (
               "id", "organizationId", "email", "fullName", "passwordHash",
               "role", "active", "operationalStatus", "mustChangePassword",
               "createdAt", "updatedAt"
           )
           VALUES (
               $1, $2, $3, $4, $5,
               'OWNER'::"UserRole", true, 'READY', false,
               $6, $6
           )"#,
        &[
            &owner_id,
            &org_id,
            &input.owner_email,
            &input.owner_full_name,
            &input.password_hash,
            &now_p,
        ],
    )
    .await?;

    tx.execute(
        r#"UPDATE "Chain" SET "ownerId" = $1, "updatedAt" = $2 WHERE "id" = $3"#,
        &[&owner_id, &now_p, &chain_id],
    )
    .await?;

    tx.execute(
        r#"INSERT INTO "UserClinic" ("userId", "clinicId") VALUES ($1, $2)"#,
        &[&owner_id, &clinic_id],
    )
    .await?;

    tx.execute(
        r#"INSERT INTO "UserRoleAssignment" (
               "id", "organizationId", "userId", "clinicId", "scopeKey",
               "role", "active", "createdAt", "updatedAt"
           )
           VALUES ($1, $2, $3, NULL, 'GLOBAL', 'OWNER'::"UserRole", true, $4, $4)"#,
        &[&role_assign_id, &org_id, &owner_id, &now_p],
    )
    .await?;

    tx.execute(
        r#"INSERT INTO "Chair" ("id", "clinicId", "name", "specialty", "active", "operationalStatus")
           VALUES
               ($1, $3, 'Ghế 01', 'Tổng quát', true, 'READY'),
               ($2, $3, 'Ghế 02', 'Phẫu thuật', true, 'READY')"#,
        &[&chair1_id, &chair2_id, &clinic_id],
    )
    .await?;

    let audit_action = if input.is_demo {
        "demo.workspace_created"
    } else if input.trial_ends_at.is_some() {
        "trial.workspace_created"
    } else {
        "organization.setup_completed"
    };
    let source = if input.is_demo {
        "public-demo"
    } else if input.trial_ends_at.is_some() {
        "public-trial"
    } else {
        "first-run"
    };
    let expires_iso = input.demo_expires_at.or(input.trial_ends_at).map(iso_utc);

    write_audit_log(
        tx,
        AuditLogEntry {
            organization_id: &org_id,
            actor_id: Some(&owner_id),
            action: audit_action,
            entity_type: "Organization",
            entity_id: Some(&org_id),
            ip_address: input.ip_address,
            metadata: Some(json!({
                "expiresAt": expires_iso,
                "source": source,
            })),
        },
    )
    .await?;

    seed_bootstrap_defaults_tx(tx, &org_id, &owner_id, now_p).await?;

    if input.seed_demo_data {
        let suffix = random_hex(5)?;
        seed_demo_workspace_data_tx(
            tx,
            &org_id,
            &clinic_id,
            &chair1_id,
            &chair2_id,
            input.password_hash,
            &suffix,
            now_dt,
        )
        .await?;
    }

    Ok(ProvisionedWorkspace {
        organization_id: org_id,
        organization_name: input.org_name.to_owned(),
        organization_slug: input.slug.to_owned(),
        clinic_id,
        clinic_name: input.clinic_name.to_owned(),
        clinic_city: input.city.to_owned(),
        owner_id,
        owner_email: input.owner_email.to_owned(),
        owner_full_name: input.owner_full_name.to_owned(),
        is_demo: input.is_demo,
        workspace_expires_at: if input.is_demo {
            input.demo_expires_at
        } else {
            input.trial_ends_at
        },
    })
}

async fn seed_bootstrap_defaults_tx(
    tx: &Transaction<'_>,
    org_id: &str,
    owner_id: &str,
    now_p: PrimitiveDateTime,
) -> Result<(), WorkspaceProvisionError> {
    let learning_defaults: &[(&str, &str, &str, &str, &str, i32)] = &[
        (
            "POL-STERILE-01",
            "POLICY",
            "Quy trình tiệt khuẩn dụng cụ",
            "Luồng dụng cụ bẩn-sạch, đóng gói, nhật ký hấp và kiểm tra ghế sau mỗi ca.",
            "Dùng checklist này để kiểm tra luồng dụng cụ bẩn-sạch, chu kỳ hấp, túi đóng gói còn nguyên và việc vệ sinh ghế trước bệnh nhân tiếp theo.",
            20,
        ),
        (
            "CHK-ENDO-01",
            "CHECKLIST",
            "Checklist chuẩn bị nội nha",
            "Chuẩn bị đê cao su, file, dung dịch bơm rửa, máy định vị chóp và vật liệu tạm.",
            "Xác nhận consent, phim X-quang, cô lập, dung dịch bơm rửa, file máy, côn chính, sealer, vật liệu tạm và hướng dẫn sau điều trị.",
            15,
        ),
        (
            "COURSE-FRONTDESK-01",
            "COURSE",
            "Bàn giao thu phí từ Journey",
            "Cách đọc dịch vụ Journey, thu cọc và xuất hóa đơn từng phần đúng quy trình.",
            "Dùng tiến độ dịch vụ Journey và thẻ dịch vụ trong Billing để tách phiếu thu khỏi hóa đơn. Không xuất hóa đơn cho dịch vụ chỉ mới planned nếu chưa có thu tiền hoặc chính sách chưa yêu cầu.",
            30,
        ),
    ];

    for &(code, kind, title, summary, body, duration) in learning_defaults {
        let id = generate_id("lrn_")?;
        tx.execute(
            r#"INSERT INTO "LearningContent" (
                   "id", "organizationId", "authorId", "code", "type",
                   "title", "summary", "body", "durationMinutes",
                   "publishedAt", "active", "createdAt", "updatedAt"
               )
               VALUES (
                   $1, $2, $3, $4, $5::text::"LearningContentType",
                   $6, $7, $8, $9,
                   $10, true, $10, $10
               )
               ON CONFLICT ("organizationId", "code") DO NOTHING"#,
            &[
                &id, &org_id, &owner_id, &code, &kind, &title, &summary, &body, &duration, &now_p,
            ],
        )
        .await?;
    }

    let form_defaults: &[(&str, &str, &str, &str)] = &[
        (
            "CONSENT",
            "CONSENT-TX",
            "Đồng ý điều trị",
            "Bệnh nhân xác nhận đã hiểu chẩn đoán, điều trị đề xuất, lựa chọn thay thế, rủi ro, chi phí và trách nhiệm tái khám/chăm sóc sau điều trị.",
        ),
        (
            "MEDICAL_HISTORY",
            "MED-HX",
            "Cập nhật tiền sử y khoa",
            "Bệnh nhân cập nhật dị ứng, thuốc đang dùng, bệnh toàn thân, tình trạng thai kỳ và tiền sử nha khoa liên quan.",
        ),
        (
            "FINANCIAL_POLICY",
            "FIN-POL",
            "Xác nhận chính sách tài chính",
            "Bệnh nhân xác nhận đã hiểu báo giá, tiền cọc, thanh toán từng phần, số dư còn lại, xử lý hoàn tiền và quy định xuất hóa đơn.",
        ),
    ];

    let empty_schema = json!({ "fields": [] });
    for &(ftype, code, name, body) in form_defaults {
        let id = generate_id("ftpl_")?;
        tx.execute(
            r#"INSERT INTO "FormTemplate" (
                   "id", "organizationId", "createdById", "type", "code", "name",
                   "version", "schema", "body", "requiresSignature", "active",
                   "createdAt", "updatedAt"
               )
               VALUES (
                   $1, $2, $3, $4::text::"FormTemplateType", $5, $6,
                   '1.0', $7, $8, true, true,
                   $9, $9
               )
               ON CONFLICT ("organizationId", "code", "version") DO NOTHING"#,
            &[
                &id,
                &org_id,
                &owner_id,
                &ftype,
                &code,
                &name,
                &empty_schema,
                &body,
                &now_p,
            ],
        )
        .await?;
    }

    type AccountingCategorySeed = (
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        Option<f64>,
        Option<f64>,
        i32,
    );
    let accounting_categories: &[AccountingCategorySeed] = &[
        (
            "COLLECTIONS",
            "Tiền thu bệnh nhân",
            "Patient collections",
            "INCOME",
            None,
            None,
            10,
        ),
        (
            "MANUAL_INCOME",
            "Thu khác",
            "Other income",
            "INCOME",
            None,
            None,
            20,
        ),
        (
            "INTERNAL_TRANSFER",
            "Chuyển khoản nội bộ",
            "Internal transfer",
            "TRANSFER",
            None,
            None,
            30,
        ),
        (
            "CLINICAL_PAYROLL",
            "Lương chuyên môn",
            "Clinical payroll",
            "EXPENSE",
            Some(22.0),
            Some(28.0),
            110,
        ),
        (
            "OPS_PAYROLL",
            "Lương vận hành",
            "Operations payroll",
            "EXPENSE",
            Some(18.0),
            Some(23.0),
            120,
        ),
        (
            "SUPPLIES",
            "Vật tư tiêu hao",
            "Dental supplies",
            "EXPENSE",
            Some(7.0),
            Some(9.0),
            210,
        ),
        (
            "LAB",
            "Lab / labo",
            "Lab fees",
            "EXPENSE",
            Some(8.0),
            Some(12.0),
            220,
        ),
        (
            "FACILITY",
            "Mặt bằng, điện nước",
            "Facility and utilities",
            "EXPENSE",
            Some(9.0),
            Some(13.0),
            410,
        ),
        (
            "OTHER_EXPENSE",
            "Chi phí khác",
            "Other expense",
            "EXPENSE",
            Some(2.0),
            Some(5.0),
            900,
        ),
    ];

    for &(code, name, name_en, kind, target_pct, warn_pct, sort_order) in accounting_categories {
        let id = generate_id("acat_")?;
        tx.execute(
            r#"INSERT INTO "AccountingCategory" (
                   "id", "organizationId", "code", "name", "nameEn", "kind",
                   "targetPercent", "warningPercent", "sortOrder", "active",
                   "createdAt", "updatedAt"
               )
               VALUES (
                   $1, $2, $3, $4, $5, $6,
                   $7::float8::numeric(5, 2), $8::float8::numeric(5, 2), $9, true,
                   $10, $10
               )
               ON CONFLICT ("organizationId", "code") DO NOTHING"#,
            &[
                &id,
                &org_id,
                &code,
                &name,
                &name_en,
                &kind,
                &target_pct,
                &warn_pct,
                &sort_order,
                &now_p,
            ],
        )
        .await?;
    }

    Ok(())
}

pub(super) async fn issue_provisioned_session_response(
    state: &AppState,
    db: &mut deadpool_postgres::Client,
    headers: &HeaderMap,
    client_ip: Option<&str>,
    workspace: ProvisionedWorkspace,
) -> ApiResult<Response> {
    let now_dt = OffsetDateTime::now_utc();
    let ttl_seconds = if workspace.is_demo {
        workspace
            .workspace_expires_at
            .map_or(60, |exp| (exp - now_dt).whole_seconds().max(60))
    } else if let Some(exp) = workspace.workspace_expires_at {
        (exp - now_dt)
            .whole_seconds()
            .clamp(60, SESSION_TTL_SECONDS)
    } else {
        SESSION_TTL_SECONDS
    };

    let session_id = generate_session_id()?;
    let expires_dt = now_dt + Duration::seconds(ttl_seconds);
    let workspace_expires_ms = workspace.workspace_expires_at.map(unix_millis);

    let session = AppSession {
        session_id: session_id.clone(),
        user_id: workspace.owner_id.clone(),
        email: workspace.owner_email.clone(),
        full_name: workspace.owner_full_name.clone(),
        role: AppRole::Owner,
        roles: vec![AppRole::Owner],
        role_assignments: vec![RoleAssignment {
            role: AppRole::Owner,
            organization_id: workspace.organization_id.clone(),
            clinic_id: None,
        }],
        organization_id: workspace.organization_id.clone(),
        organization_name: workspace.organization_name.clone(),
        organization_slug: Some(workspace.organization_slug.clone()),
        organization_domain: None,
        is_demo: workspace.is_demo,
        workspace_expires_at: workspace_expires_ms,
        clinic_ids: vec![workspace.clinic_id.clone()],
        clinics: vec![AppSessionClinic {
            id: workspace.clinic_id.clone(),
            name: workspace.clinic_name.clone(),
            city: workspace.clinic_city.clone(),
        }],
        active_clinic_id: None,
        expires_at: unix_millis(expires_dt),
    };

    let db_session_id = generate_id("sess_")?;
    let token_hash = hash_session_token(&session_id);
    let now_p = to_utc_primitive(now_dt);
    let expires_p = to_utc_primitive(expires_dt);
    let hostname = extract_hostname(headers, &state.config);
    let user_agent = headers
        .get(USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);

    let tx = db.transaction().await?;
    tx.execute(
        r#"INSERT INTO "Session"
            ("id", "userId", "tokenHash", "activeClinicId", "expiresAt", "createdAt", "lastSeenAt")
           VALUES ($1, $2, $3, NULL, $4, $5, $5)"#,
        &[
            &db_session_id,
            &workspace.owner_id,
            &token_hash,
            &expires_p,
            &now_p,
        ],
    )
    .await?;

    tx.execute(
        r#"UPDATE "User" SET "lastLoginAt" = $1, "updatedAt" = $1 WHERE "id" = $2"#,
        &[&now_p, &workspace.owner_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &workspace.organization_id,
            actor_id: Some(&workspace.owner_id),
            action: "auth.login_success",
            entity_type: "User",
            entity_id: Some(&workspace.owner_id),
            ip_address: client_ip,
            metadata: Some(json!({
                "actorRole": AppRole::Owner.as_str(),
                "hostname": hostname,
                "userAgent": user_agent,
            })),
        },
    )
    .await?;
    tx.commit().await?;

    let signed_cookie = sign_session_cookie(&session, state.config.auth_secret.as_str())?;
    let cookie_header = format_session_set_cookie(
        &signed_cookie,
        ttl_seconds,
        state.config.session_cookie_secure,
    );
    let header_value = HeaderValue::from_str(&cookie_header)
        .map_err(|err| ApiError::from_internal("set_cookie_header", err))?;

    let mut response = (
        StatusCode::CREATED,
        Json(ProvisionedWorkspaceResponse {
            ok: true,
            session,
            organization_id: workspace.organization_id,
            organization_slug: workspace.organization_slug,
            clinic_id: workspace.clinic_id,
            workspace_expires_at: workspace_expires_ms,
        }),
    )
        .into_response();
    response.headers_mut().insert(SET_COOKIE, header_value);
    Ok(response)
}
