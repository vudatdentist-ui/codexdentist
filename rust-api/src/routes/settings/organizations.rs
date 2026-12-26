use super::invitations::{
    PasswordSetupInput, create_password_setup_artifacts_tx, hash_random_initial_password,
    normalize_email,
};
use super::responses::ActionMutationResponse;
use crate::AppState;
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, map_unique_violation, to_utc_primitive,
    write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{MAX_NAME_LEN, required_text};
use crate::notification_delivery::deliver_credential_now;
use crate::permissions::ViewKey;
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use crate::tenant_slug::is_valid_tenant_slug;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::json;
use time::{OffsetDateTime, PrimitiveDateTime};
use tokio_postgres::Transaction;

struct DefaultAccountingCategory {
    code: &'static str,
    name: &'static str,
    name_en: &'static str,
    kind: &'static str,
    target_percent: Option<&'static str>,
    warning_percent: Option<&'static str>,
    sort_order: i32,
}

const DEFAULT_ACCOUNTING_CATEGORIES: &[DefaultAccountingCategory] = &[
    DefaultAccountingCategory {
        code: "COLLECTIONS",
        name: "Tiền thu bệnh nhân",
        name_en: "Patient collections",
        kind: "INCOME",
        target_percent: None,
        warning_percent: None,
        sort_order: 10,
    },
    DefaultAccountingCategory {
        code: "MANUAL_INCOME",
        name: "Thu khác",
        name_en: "Other income",
        kind: "INCOME",
        target_percent: None,
        warning_percent: None,
        sort_order: 20,
    },
    DefaultAccountingCategory {
        code: "INTERNAL_TRANSFER",
        name: "Chuyển khoản nội bộ",
        name_en: "Internal transfer",
        kind: "TRANSFER",
        target_percent: None,
        warning_percent: None,
        sort_order: 30,
    },
    DefaultAccountingCategory {
        code: "CLINICAL_PAYROLL",
        name: "Lương chuyên môn",
        name_en: "Clinical payroll",
        kind: "EXPENSE",
        target_percent: Some("22.00"),
        warning_percent: Some("28.00"),
        sort_order: 110,
    },
    DefaultAccountingCategory {
        code: "OPS_PAYROLL",
        name: "Lương vận hành",
        name_en: "Operations payroll",
        kind: "EXPENSE",
        target_percent: Some("18.00"),
        warning_percent: Some("23.00"),
        sort_order: 120,
    },
    DefaultAccountingCategory {
        code: "BENEFITS_TAX",
        name: "BHXH, phúc lợi, thuế nhân sự",
        name_en: "Benefits and payroll tax",
        kind: "EXPENSE",
        target_percent: Some("4.00"),
        warning_percent: Some("6.00"),
        sort_order: 130,
    },
    DefaultAccountingCategory {
        code: "SUPPLIES",
        name: "Vật tư tiêu hao",
        name_en: "Dental supplies",
        kind: "EXPENSE",
        target_percent: Some("7.00"),
        warning_percent: Some("9.00"),
        sort_order: 210,
    },
    DefaultAccountingCategory {
        code: "LAB",
        name: "Lab / labo",
        name_en: "Lab fees",
        kind: "EXPENSE",
        target_percent: Some("8.00"),
        warning_percent: Some("12.00"),
        sort_order: 220,
    },
    DefaultAccountingCategory {
        code: "MARKETING",
        name: "Marketing / nguồn khách",
        name_en: "Marketing and acquisition",
        kind: "EXPENSE",
        target_percent: Some("6.00"),
        warning_percent: Some("10.00"),
        sort_order: 310,
    },
    DefaultAccountingCategory {
        code: "FACILITY",
        name: "Mặt bằng, điện nước",
        name_en: "Facility and utilities",
        kind: "EXPENSE",
        target_percent: Some("9.00"),
        warning_percent: Some("13.00"),
        sort_order: 410,
    },
    DefaultAccountingCategory {
        code: "EQUIPMENT",
        name: "Thiết bị, bảo trì, khấu hao",
        name_en: "Equipment and maintenance",
        kind: "EXPENSE",
        target_percent: Some("7.00"),
        warning_percent: Some("10.00"),
        sort_order: 420,
    },
    DefaultAccountingCategory {
        code: "SOFTWARE_ADMIN",
        name: "Phần mềm, kế toán, pháp lý",
        name_en: "Software, admin, legal",
        kind: "EXPENSE",
        target_percent: Some("5.00"),
        warning_percent: Some("7.00"),
        sort_order: 510,
    },
    DefaultAccountingCategory {
        code: "TRAINING_QA",
        name: "Đào tạo, kiểm soát chất lượng",
        name_en: "Training and quality",
        kind: "EXPENSE",
        target_percent: Some("2.00"),
        warning_percent: Some("3.00"),
        sort_order: 610,
    },
    DefaultAccountingCategory {
        code: "RESERVE",
        name: "Dự phòng hoàn tiền, bảo hành",
        name_en: "Refund and warranty reserve",
        kind: "EXPENSE",
        target_percent: Some("2.00"),
        warning_percent: Some("4.00"),
        sort_order: 710,
    },
    DefaultAccountingCategory {
        code: "OTHER_EXPENSE",
        name: "Chi phí khác",
        name_en: "Other expense",
        kind: "EXPENSE",
        target_percent: Some("2.00"),
        warning_percent: Some("5.00"),
        sort_order: 900,
    },
];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateOrganizationRequest {
    pub name: String,
    pub slug: String,
    pub owner_full_name: String,
    pub owner_email: String,
}

pub async fn create_organization(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateOrganizationRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    auth.require_view(ViewKey::Settings)?;
    if !auth.is_platform_operator(&state.config) {
        return Err(ApiError::Forbidden);
    }

    let name = required_text(
        &payload.name,
        MAX_NAME_LEN,
        "Organization name is required.",
    )?;
    let slug = payload.slug.trim().to_lowercase();
    if !is_valid_tenant_slug(&slug) {
        return Err(ApiError::BadRequest(
            "Invalid or reserved organization slug.",
        ));
    }
    let owner_full_name = required_text(
        &payload.owner_full_name,
        MAX_NAME_LEN,
        "ownerFullName is required.",
    )?;
    let owner_email = normalize_email(&payload.owner_email)?;
    let domain = format!("{slug}.{}", state.config.app_root_domain);

    let password_hash = hash_random_initial_password().await?;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let existing_email = tx
        .query_opt(
            r#"SELECT "id" FROM "User" WHERE "email" = $1"#,
            &[&owner_email],
        )
        .await?
        .is_some();
    if existing_email {
        return Err(ApiError::Conflict(
            "An account with this email already exists.",
        ));
    }

    let org_id = generate_id("org_")?;
    tx.execute(
        r#"INSERT INTO "Organization"
            ("id", "name", "legalName", "slug", "primaryDomain", "locale",
             "isDemo", "createdAt", "updatedAt")
           VALUES ($1, $2, $2, $3, $4, 'vi-VN', false, $5, $5)"#,
        &[&org_id, &name, &slug, &domain, &now_p],
    )
    .await
    .map_err(|err| map_unique_violation(err, "Organization slug or domain already exists."))?;

    let owner_id = generate_id("usr_")?;
    tx.execute(
        r#"INSERT INTO "User"
            ("id", "organizationId", "email", "fullName", "passwordHash", "role",
             "active", "operationalStatus", "mustChangePassword", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5, 'OWNER'::"UserRole",
             true, 'READY', true, $6, $6
           )"#,
        &[
            &owner_id,
            &org_id,
            &owner_email,
            &owner_full_name,
            &password_hash,
            &now_p,
        ],
    )
    .await
    .map_err(|err| map_unique_violation(err, "An account with this email already exists."))?;

    let assignment_id = generate_id("ura_")?;
    tx.execute(
        r#"INSERT INTO "UserRoleAssignment"
            ("id", "organizationId", "userId", "clinicId", "scopeKey", "role",
             "active", "createdAt", "updatedAt")
           VALUES ($1, $2, $3, NULL, 'GLOBAL', 'OWNER'::"UserRole", true, $4, $4)"#,
        &[&assignment_id, &org_id, &owner_id, &now_p],
    )
    .await?;

    let setup_delivery = create_password_setup_artifacts_tx(
        &tx,
        PasswordSetupInput {
            organization_id: &org_id,
            user_id: &owner_id,
            created_by_id: None,
            email: &owner_email,
            full_name: &owner_full_name,
            clinic_id: None,
            app_base_url: &state.config.app_base_url,
            is_production: state.config.is_production,
        },
    )
    .await?;

    seed_default_accounting_categories(&tx, &org_id, now_p).await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: "organization.created",
            entity_type: "Organization",
            entity_id: Some(&org_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "domain": domain,
                "ownerEmail": owner_email,
                "slug": slug,
            })),
        },
    )
    .await?;

    tx.commit().await?;
    drop(db);
    let delivery_status = deliver_credential_now(&state, setup_delivery).await;

    Ok((
        StatusCode::CREATED,
        Json(ActionMutationResponse {
            ok: true,
            id: org_id,
            status: Some(delivery_status.to_owned()),
            active: Some(true),
            domain: Some(domain),
            setup_email: Some(owner_email),
            patient_id: None,
            created_count: None,
        }),
    ))
}

async fn seed_default_accounting_categories(
    tx: &Transaction<'_>,
    organization_id: &str,
    now_p: PrimitiveDateTime,
) -> ApiResult<()> {
    for cat in DEFAULT_ACCOUNTING_CATEGORIES {
        let id = generate_id("acat_")?;
        tx.execute(
            r#"INSERT INTO "AccountingCategory"
                ("id", "organizationId", "code", "name", "nameEn", "kind",
                 "targetPercent", "warningPercent", "sortOrder", "active",
                 "createdAt", "updatedAt")
               VALUES (
                 $1, $2, $3, $4, $5, $6,
                 $7::text::numeric, $8::text::numeric, $9, true,
                 $10, $10
               )
               ON CONFLICT ("organizationId", "code") DO NOTHING"#,
            &[
                &id,
                &organization_id,
                &cat.code,
                &cat.name,
                &cat.name_en,
                &cat.kind,
                &cat.target_percent,
                &cat.warning_percent,
                &cat.sort_order,
                &now_p,
            ],
        )
        .await?;
    }
    Ok(())
}
