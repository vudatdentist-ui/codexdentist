use crate::AppState;
use crate::db::{
    AuditLogEntry, generate_id, lock_resources_ordered, to_utc_primitive, write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::permissions::{AppRole, ViewKey, has_any_role};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::{OffsetDateTime, PrimitiveDateTime};
use tokio_postgres::Transaction;
use tokio_postgres::error::SqlState;

const MUTABLE_SERVICE_ROLES: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::Billing,
];

const DELETE_SERVICE_ROLES: &[AppRole] = &[AppRole::Owner];

const SERVICE_STATUSES: &[&str] = &["DRAFT", "ACTIVE", "RETIRED"];

const MAX_CODE_LEN: usize = 64;
const MAX_NAME_LEN: usize = 200;
const MAX_TEXT_LEN: usize = 2000;
const MAX_DECIMAL_VALUE: f64 = 9_999_999_999.99;

// ============================================================================
// Flexible Input Deserializers
// ============================================================================

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum FlexibleNumber {
    Number(f64),
    String(String),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum FlexibleBool {
    Bool(bool),
    String(String),
}

// ============================================================================
// Request & Response Types (1:1 parity with src/app/(app)/services/actions.ts)
// ============================================================================

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateServiceCatalogItemRequest {
    pub code: String,
    pub name: String,
    pub name_en: Option<String>,
    pub category_id: String,
    pub default_compensation_rule_id: Option<String>,
    pub default_price: FlexibleNumber,
    pub default_duration_minutes: Option<FlexibleNumber>,
    pub target_mode: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateServiceCatalogItemRequest {
    pub service_id: String,
    pub name: String,
    pub name_en: Option<String>,
    pub default_price: FlexibleNumber,
    pub default_duration_minutes: Option<FlexibleNumber>,
    pub default_compensation_rule_id: Option<String>,
    pub status: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteServiceCatalogItemRequest {
    pub service_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddServiceStepRequest {
    pub service_id: String,
    pub name: String,
    pub description: Option<String>,
    pub default_progress: Option<FlexibleNumber>,
    pub expected_minutes: Option<FlexibleNumber>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateServiceStepRequest {
    pub step_id: String,
    pub name: String,
    pub description: Option<String>,
    pub default_progress: Option<FlexibleNumber>,
    pub expected_minutes: Option<FlexibleNumber>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddServiceMaterialRequest {
    pub service_id: String,
    pub inventory_item_id: Option<String>,
    pub item_code: Option<String>,
    pub name: String,
    pub quantity: FlexibleNumber,
    pub unit: Option<String>,
    pub required: Option<FlexibleBool>,
    pub note: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateCompensationPolicyRequest {
    pub code: String,
    pub name: String,
    pub version: Option<String>,
    pub doctor_pool_percent: Option<FlexibleNumber>,
    pub assistant_pool_percent: Option<FlexibleNumber>,
    pub consultant_share_percent: Option<FlexibleNumber>,
    pub operator_share_percent: Option<FlexibleNumber>,
    pub clinical_support_share_percent: Option<FlexibleNumber>,
    pub assistant_primary_share_percent: Option<FlexibleNumber>,
    pub assistant_secondary_share_percent: Option<FlexibleNumber>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteCompensationPolicyRequest {
    pub policy_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceMutationResponse {
    pub ok: bool,
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retired: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deleted: Option<bool>,
}

// ============================================================================
// 1. `createServiceCatalogItemAction`
// ============================================================================

pub async fn create_service_catalog_item(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateServiceCatalogItemRequest>,
) -> ApiResult<(StatusCode, Json<ServiceMutationResponse>)> {
    require_service_write(&auth)?;

    let code =
        require_trimmed(&payload.code, MAX_CODE_LEN, "Service code is required.")?.to_uppercase();
    let name = require_trimmed(&payload.name, MAX_NAME_LEN, "Service name is required.")?;
    let name_en = normalize_optional_str(
        payload.name_en.as_deref(),
        MAX_NAME_LEN,
        "nameEn is too long.",
    )?;
    let category_id =
        require_trimmed(&payload.category_id, 128, "Service categoryId is required.")?;
    let comp_rule_id = normalize_optional_str(
        payload.default_compensation_rule_id.as_deref(),
        128,
        "defaultCompensationRuleId is too long.",
    )?;
    let default_price = parse_non_negative_decimal(
        &payload.default_price,
        "defaultPrice must be a non-negative number.",
    )?;
    let default_duration_minutes =
        parse_optional_positive_int(payload.default_duration_minutes.as_ref());
    let target_mode = normalize_optional_str(
        payload.target_mode.as_deref(),
        64,
        "targetMode is too long.",
    )?
    .unwrap_or_else(|| "TOOTH".to_owned());

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let category_exists = tx
        .query_opt(
            r#"SELECT "id"
               FROM "ServiceCategory"
               WHERE "id" = $1
                 AND "organizationId" = $2"#,
            &[&category_id, org_id],
        )
        .await?
        .is_some();
    if !category_exists {
        return Err(ApiError::NotFound);
    }

    let resolved_policy_id = if let Some(ref pid) = comp_rule_id {
        let row = tx
            .query_opt(
                r#"SELECT "id"
                   FROM "ServiceCompensationRule"
                   WHERE "id" = $1
                     AND "organizationId" = $2
                     AND "active" = true"#,
                &[pid, org_id],
            )
            .await?
            .ok_or(ApiError::NotFound)?;
        Some(row.get::<_, String>(0))
    } else {
        None
    };

    let service_id = generate_id("svc_")?;
    let price_str = format_decimal_2(default_price);

    tx.execute(
        r#"INSERT INTO "ServiceCatalogItem"
            ("id", "organizationId", "categoryId", "code", "name", "nameEn",
             "defaultPrice", "defaultDurationMinutes", "targetMode",
             "defaultCompensationRuleId", "status", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5, $6,
             $7::text::numeric, $8, $9,
             $10, 'ACTIVE'::"ServiceCatalogStatus", $11, $11
           )"#,
        &[
            &service_id,
            org_id,
            &category_id,
            &code,
            &name,
            &name_en,
            &price_str,
            &default_duration_minutes,
            &target_mode,
            &resolved_policy_id,
            &now_p,
        ],
    )
    .await
    .map_err(|err| map_unique_violation(err, "A service with this code already exists."))?;

    let price_id = generate_id("sp_")?;
    tx.execute(
        r#"INSERT INTO "ServicePrice"
            ("id", "organizationId", "serviceId", "price", "currency",
             "effectiveFrom", "active", "note", "createdAt", "updatedAt")
           VALUES ($1, $2, $3, $4::text::numeric, 'VND', $5, true, 'Initial price', $5, $5)"#,
        &[&price_id, org_id, &service_id, &price_str, &now_p],
    )
    .await?;

    let default_steps: [(i32, &str, &str, i32, i32); 3] = [
        (
            1,
            "Tư vấn và chuẩn bị",
            "Xác nhận chỉ định, mục tiêu điều trị, chi phí và chuẩn bị bệnh nhân.",
            20,
            20,
        ),
        (
            2,
            "Thực hiện điều trị",
            "Thực hiện phần kỹ thuật chính của dịch vụ theo chỉ định chuyên môn.",
            70,
            45,
        ),
        (
            3,
            "Hoàn tất và dặn dò",
            "Kiểm tra kết quả, lưu hồ sơ, dặn chăm sóc và hẹn tái khám nếu cần.",
            100,
            30,
        ),
    ];

    for (sequence, step_name, description, progress, minutes) in default_steps {
        let step_id = generate_id("sstep_")?;
        tx.execute(
            r#"INSERT INTO "ServiceStep"
                ("id", "organizationId", "serviceId", "sequence", "name",
                 "description", "defaultProgress", "expectedMinutes", "createdAt", "updatedAt")
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $9)"#,
            &[
                &step_id,
                org_id,
                &service_id,
                &sequence,
                &step_name,
                &description,
                &progress,
                &minutes,
                &now_p,
            ],
        )
        .await?;
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "service.created",
            entity_type: "ServiceCatalogItem",
            entity_id: Some(&service_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "code": code,
                "name": name,
                "defaultPrice": default_price,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(ServiceMutationResponse {
            ok: true,
            id: service_id,
            code: Some(code),
            status: Some("ACTIVE".to_owned()),
            retired: None,
            deleted: None,
        }),
    ))
}

// ============================================================================
// 2. `updateServiceCatalogItemAction`
// ============================================================================

pub async fn update_service_catalog_item(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateServiceCatalogItemRequest>,
) -> ApiResult<Json<ServiceMutationResponse>> {
    require_service_write(&auth)?;

    let service_id = require_trimmed(&payload.service_id, 128, "serviceId is required.")?;
    let name = require_trimmed(&payload.name, MAX_NAME_LEN, "Service name is required.")?;
    let name_en = normalize_optional_str(
        payload.name_en.as_deref(),
        MAX_NAME_LEN,
        "nameEn is too long.",
    )?;
    let default_price = parse_non_negative_decimal(
        &payload.default_price,
        "defaultPrice must be a non-negative number.",
    )?;
    let default_duration_minutes =
        parse_optional_positive_int(payload.default_duration_minutes.as_ref());
    let comp_rule_id = normalize_optional_str(
        payload.default_compensation_rule_id.as_deref(),
        128,
        "defaultCompensationRuleId is too long.",
    )?;
    let status = parse_service_status(&payload.status)?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("service_catalog_item", &service_id)]).await?;

    let existing = tx
        .query_opt(
            r#"SELECT "id", "code", "status"::text
               FROM "ServiceCatalogItem"
               WHERE "id" = $1
                 AND "organizationId" = $2
               FOR UPDATE"#,
            &[&service_id, org_id],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_id: String = existing.get(0);
    let code: String = existing.get(1);
    let existing_status: String = existing.get(2);

    // Owner-only retirement transition guard (matches TS lines 184-186).
    if status == "RETIRED" && existing_status != "RETIRED" && !can_delete_services(&auth) {
        return Err(ApiError::Forbidden);
    }

    let resolved_policy_id = if let Some(ref pid) = comp_rule_id {
        let row = tx
            .query_opt(
                r#"SELECT "id"
                   FROM "ServiceCompensationRule"
                   WHERE "id" = $1
                     AND "organizationId" = $2
                     AND "active" = true"#,
                &[pid, org_id],
            )
            .await?
            .ok_or(ApiError::NotFound)?;
        Some(row.get::<_, String>(0))
    } else {
        None
    };

    let price_str = format_decimal_2(default_price);

    tx.execute(
        r#"UPDATE "ServiceCatalogItem"
           SET "name" = $1,
               "nameEn" = $2,
               "defaultPrice" = $3::text::numeric,
               "defaultDurationMinutes" = $4,
               "defaultCompensationRuleId" = $5,
               "status" = $6::text::"ServiceCatalogStatus",
               "updatedAt" = $7
           WHERE "id" = $8
             AND "organizationId" = $9"#,
        &[
            &name,
            &name_en,
            &price_str,
            &default_duration_minutes,
            &resolved_policy_id,
            &status,
            &now_p,
            &found_id,
            org_id,
        ],
    )
    .await?;

    let active_price = tx
        .query_opt(
            r#"SELECT "id", "price"::double precision
               FROM "ServicePrice"
               WHERE "organizationId" = $1
                 AND "serviceId" = $2
                 AND "clinicId" IS NULL
                 AND "active" = true
               ORDER BY "effectiveFrom" DESC
               LIMIT 1"#,
            &[org_id, &found_id],
        )
        .await?;

    match active_price {
        None => {
            let price_id = generate_id("sp_")?;
            tx.execute(
                r#"INSERT INTO "ServicePrice"
                    ("id", "organizationId", "serviceId", "price", "currency",
                     "effectiveFrom", "active", "note", "createdAt", "updatedAt")
                   VALUES ($1, $2, $3, $4::text::numeric, 'VND', $5, true, 'Default price', $5, $5)"#,
                &[&price_id, org_id, &found_id, &price_str, &now_p],
            )
            .await?;
        }
        Some(row) => {
            let price_row_id: String = row.get(0);
            let existing_price: f64 = row.get(1);
            if (existing_price - default_price).abs() > 0.001 {
                tx.execute(
                    r#"UPDATE "ServicePrice"
                       SET "price" = $1::text::numeric,
                           "updatedAt" = $2
                       WHERE "id" = $3"#,
                    &[&price_str, &now_p, &price_row_id],
                )
                .await?;
            }
        }
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "service.updated",
            entity_type: "ServiceCatalogItem",
            entity_id: Some(&found_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "name": name,
                "defaultPrice": default_price,
                "status": status,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(ServiceMutationResponse {
        ok: true,
        id: found_id,
        code: Some(code),
        status: Some(status.to_owned()),
        retired: None,
        deleted: None,
    }))
}

// ============================================================================
// 3. `deleteServiceCatalogItemAction` (OWNER ONLY)
// ============================================================================

pub async fn delete_service_catalog_item(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<DeleteServiceCatalogItemRequest>,
) -> ApiResult<Json<ServiceMutationResponse>> {
    auth.require_view(ViewKey::Services)?;
    if !can_delete_services(&auth) {
        return Err(ApiError::Forbidden);
    }

    let service_id = require_trimmed(&payload.service_id, 128, "serviceId is required.")?;
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("service_catalog_item", &service_id)]).await?;

    let existing = tx
        .query_opt(
            r#"SELECT "id", "code", "name"
               FROM "ServiceCatalogItem"
               WHERE "id" = $1
                 AND "organizationId" = $2
               FOR UPDATE"#,
            &[&service_id, org_id],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_id: String = existing.get(0);
    let code: String = existing.get(1);
    let name: String = existing.get(2);

    let has_historical_use: bool = tx
        .query_one(
            r#"SELECT EXISTS(
                SELECT 1
                FROM "TreatmentService"
                WHERE "serviceCatalogItemId" = $1
            )"#,
            &[&found_id],
        )
        .await?
        .get(0);

    if has_historical_use {
        tx.execute(
            r#"UPDATE "ServiceCatalogItem"
               SET "status" = 'RETIRED'::"ServiceCatalogStatus",
                   "updatedAt" = $1
               WHERE "id" = $2
                 AND "organizationId" = $3"#,
            &[&now_p, &found_id, org_id],
        )
        .await?;
        tx.execute(
            r#"UPDATE "ServicePrice"
               SET "active" = false,
                   "effectiveTo" = $1,
                   "updatedAt" = $1
               WHERE "organizationId" = $2
                 AND "serviceId" = $3
                 AND "active" = true"#,
            &[&now_p, org_id, &found_id],
        )
        .await?;
    } else {
        tx.execute(
            r#"DELETE FROM "ServiceCatalogItem"
               WHERE "id" = $1
                 AND "organizationId" = $2"#,
            &[&found_id, org_id],
        )
        .await?;
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: if has_historical_use {
                "service.retired"
            } else {
                "service.deleted"
            },
            entity_type: "ServiceCatalogItem",
            entity_id: Some(&found_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "code": code,
                "name": name,
                "historicalUse": has_historical_use,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(ServiceMutationResponse {
        ok: true,
        id: found_id,
        code: Some(code),
        status: if has_historical_use {
            Some("RETIRED".to_owned())
        } else {
            None
        },
        retired: Some(has_historical_use),
        deleted: Some(!has_historical_use),
    }))
}

// ============================================================================
// 4. `addServiceStepAction`
// ============================================================================

pub async fn add_service_step(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<AddServiceStepRequest>,
) -> ApiResult<(StatusCode, Json<ServiceMutationResponse>)> {
    require_service_write(&auth)?;

    let service_id = require_trimmed(&payload.service_id, 128, "serviceId is required.")?;
    let name = require_trimmed(&payload.name, MAX_NAME_LEN, "Step name is required.")?;
    let description = normalize_optional_str(
        payload.description.as_deref(),
        MAX_TEXT_LEN,
        "Step description is too long.",
    )?;
    let default_progress = parse_optional_positive_int(payload.default_progress.as_ref());
    let expected_minutes = parse_optional_positive_int(payload.expected_minutes.as_ref());

    if let Some(p) = default_progress
        && p > 100
    {
        return Err(ApiError::BadRequest("defaultProgress cannot exceed 100."));
    }

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("service_catalog_item", &service_id)]).await?;

    let service_exists = tx
        .query_opt(
            r#"SELECT "id"
               FROM "ServiceCatalogItem"
               WHERE "id" = $1
                 AND "organizationId" = $2
               FOR UPDATE"#,
            &[&service_id, org_id],
        )
        .await?
        .is_some();
    if !service_exists {
        return Err(ApiError::NotFound);
    }

    let step_id = generate_id("sstep_")?;
    let temp_sequence: i32 = 10_000;
    tx.execute(
        r#"INSERT INTO "ServiceStep"
            ("id", "organizationId", "serviceId", "sequence", "name",
             "description", "defaultProgress", "expectedMinutes", "createdAt", "updatedAt")
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $9)"#,
        &[
            &step_id,
            org_id,
            &service_id,
            &temp_sequence,
            &name,
            &description,
            &default_progress,
            &expected_minutes,
            &now_p,
        ],
    )
    .await?;

    reorder_service_steps(&tx, &service_id, now_p).await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "service.step_added",
            entity_type: "ServiceCatalogItem",
            entity_id: Some(&service_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "stepId": step_id,
                "name": name,
                "defaultProgress": default_progress,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(ServiceMutationResponse {
            ok: true,
            id: step_id,
            code: None,
            status: None,
            retired: None,
            deleted: None,
        }),
    ))
}

// ============================================================================
// 5. `updateServiceStepAction`
// ============================================================================

pub async fn update_service_step(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateServiceStepRequest>,
) -> ApiResult<Json<ServiceMutationResponse>> {
    require_service_write(&auth)?;

    let step_id = require_trimmed(&payload.step_id, 128, "stepId is required.")?;
    let name = require_trimmed(&payload.name, MAX_NAME_LEN, "Step name is required.")?;
    let description = normalize_optional_str(
        payload.description.as_deref(),
        MAX_TEXT_LEN,
        "Step description is too long.",
    )?;
    let default_progress = parse_optional_positive_int(payload.default_progress.as_ref());
    let expected_minutes = parse_optional_positive_int(payload.expected_minutes.as_ref());

    if let Some(p) = default_progress
        && p > 100
    {
        return Err(ApiError::BadRequest("defaultProgress cannot exceed 100."));
    }

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let step_row = tx
        .query_opt(
            r#"SELECT "id", "serviceId"
               FROM "ServiceStep"
               WHERE "id" = $1
                 AND "organizationId" = $2"#,
            &[&step_id, org_id],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_step_id: String = step_row.get(0);
    let service_id: String = step_row.get(1);

    lock_resources_ordered(&tx, &[("service_catalog_item", &service_id)]).await?;

    // Lock parent service to serialize concurrent step reorders.
    let _parent = tx
        .query_opt(
            r#"SELECT "id"
               FROM "ServiceCatalogItem"
               WHERE "id" = $1
                 AND "organizationId" = $2
               FOR UPDATE"#,
            &[&service_id, org_id],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    tx.execute(
        r#"UPDATE "ServiceStep"
           SET "name" = $1,
               "description" = $2,
               "defaultProgress" = $3,
               "expectedMinutes" = $4,
               "updatedAt" = $5
           WHERE "id" = $6
             AND "organizationId" = $7"#,
        &[
            &name,
            &description,
            &default_progress,
            &expected_minutes,
            &now_p,
            &found_step_id,
            org_id,
        ],
    )
    .await?;

    reorder_service_steps(&tx, &service_id, now_p).await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "service.step_updated",
            entity_type: "ServiceStep",
            entity_id: Some(&found_step_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "serviceId": service_id,
                "name": name,
                "defaultProgress": default_progress,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(ServiceMutationResponse {
        ok: true,
        id: found_step_id,
        code: None,
        status: None,
        retired: None,
        deleted: None,
    }))
}

// ============================================================================
// 6. `addServiceMaterialAction`
// ============================================================================

pub async fn add_service_material(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<AddServiceMaterialRequest>,
) -> ApiResult<(StatusCode, Json<ServiceMutationResponse>)> {
    require_service_write(&auth)?;

    let service_id = require_trimmed(&payload.service_id, 128, "serviceId is required.")?;
    let name = require_trimmed(&payload.name, MAX_NAME_LEN, "Material name is required.")?;
    let quantity = parse_positive_decimal(
        &payload.quantity,
        "Material quantity must be a positive number.",
    )?;
    let inventory_item_id = normalize_optional_str(
        payload.inventory_item_id.as_deref(),
        128,
        "inventoryItemId is too long.",
    )?;
    let item_code_input = normalize_optional_str(
        payload.item_code.as_deref(),
        MAX_CODE_LEN,
        "itemCode is too long.",
    )?;
    let unit_input = normalize_optional_str(payload.unit.as_deref(), 64, "unit is too long.")?;
    let required = parse_flexible_bool(payload.required.as_ref());
    let note = normalize_optional_str(payload.note.as_deref(), MAX_TEXT_LEN, "note is too long.")?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("service_catalog_item", &service_id)]).await?;

    let service_exists = tx
        .query_opt(
            r#"SELECT "id"
               FROM "ServiceCatalogItem"
               WHERE "id" = $1
                 AND "organizationId" = $2"#,
            &[&service_id, org_id],
        )
        .await?
        .is_some();
    if !service_exists {
        return Err(ApiError::NotFound);
    }

    let resolved_inv = if let Some(ref inv_id) = inventory_item_id {
        let row = tx
            .query_opt(
                r#"SELECT "id", "code", "name", "unit"
                   FROM "InventoryItem"
                   WHERE "id" = $1
                     AND "organizationId" = $2
                     AND ("clinicId" IS NULL OR "clinicId" = ANY($3))"#,
                &[inv_id, org_id, &auth.accessible_clinic_ids],
            )
            .await?
            .ok_or(ApiError::NotFound)?;
        Some((
            row.get::<_, String>(0),
            row.get::<_, String>(1),
            row.get::<_, String>(2),
            row.get::<_, String>(3),
        ))
    } else {
        None
    };

    let (final_inv_id, final_code, final_name, final_unit) = match resolved_inv {
        Some((id, code, inv_name, inv_unit)) => (Some(id), Some(code), inv_name, Some(inv_unit)),
        None => (None, item_code_input, name, unit_input),
    };

    let material_id = generate_id("smat_")?;
    let qty_str = format_decimal_2(quantity);

    tx.execute(
        r#"INSERT INTO "ServiceMaterial"
            ("id", "organizationId", "serviceId", "inventoryItemId", "itemCode",
             "name", "quantity", "unit", "required", "note", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5,
             $6, $7::text::numeric, $8, $9, $10, $11, $11
           )"#,
        &[
            &material_id,
            org_id,
            &service_id,
            &final_inv_id,
            &final_code,
            &final_name,
            &qty_str,
            &final_unit,
            &required,
            &note,
            &now_p,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "service.material_added",
            entity_type: "ServiceMaterial",
            entity_id: Some(&material_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "serviceId": service_id,
                "inventoryItemId": final_inv_id,
                "quantity": quantity,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(ServiceMutationResponse {
            ok: true,
            id: material_id,
            code: final_code,
            status: None,
            retired: None,
            deleted: None,
        }),
    ))
}

// ============================================================================
// 7. `createCompensationPolicyAction`
// ============================================================================

pub async fn create_compensation_policy(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateCompensationPolicyRequest>,
) -> ApiResult<(StatusCode, Json<ServiceMutationResponse>)> {
    require_service_write(&auth)?;

    let code =
        require_trimmed(&payload.code, MAX_CODE_LEN, "Policy code is required.")?.to_uppercase();
    let name = require_trimmed(&payload.name, MAX_NAME_LEN, "Policy name is required.")?;
    let version = normalize_optional_str(payload.version.as_deref(), 32, "version is too long.")?
        .unwrap_or_else(|| "1".to_owned());

    let percentages = CompensationPercentages {
        doctor_pool: parse_percent(payload.doctor_pool_percent.as_ref())?,
        assistant_pool: parse_percent(payload.assistant_pool_percent.as_ref())?,
        consultant_share: parse_percent(payload.consultant_share_percent.as_ref())?,
        operator_share: parse_percent(payload.operator_share_percent.as_ref())?,
        clinical_support_share: parse_percent(payload.clinical_support_share_percent.as_ref())?,
        assistant_primary_share: parse_percent(payload.assistant_primary_share_percent.as_ref())?,
        assistant_secondary_share: parse_percent(
            payload.assistant_secondary_share_percent.as_ref(),
        )?,
    };

    validate_compensation_shares(&percentages)?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let policy_id = generate_id("cpol_")?;
    tx.execute(
        r#"INSERT INTO "ServiceCompensationRule"
            ("id", "organizationId", "code", "name", "version",
             "active", "effectiveFrom", "createdAt", "updatedAt")
           VALUES ($1, $2, $3, $4, $5, true, $6, $6, $6)"#,
        &[&policy_id, org_id, &code, &name, &version, &now_p],
    )
    .await
    .map_err(|err| {
        map_unique_violation(
            err,
            "A compensation policy with this code and version already exists.",
        )
    })?;

    // DOCTOR pool + 3 shares
    let doctor_pool_id = generate_id("cpool_")?;
    let doctor_pool_str = format_decimal_2(percentages.doctor_pool);
    tx.execute(
        r#"INSERT INTO "ServiceCompensationPoolRule"
            ("id", "ruleId", "pool", "percentOfService", "createdAt", "updatedAt")
           VALUES ($1, $2, 'DOCTOR'::"ServiceCompensationPool", $3::text::numeric, $4, $4)"#,
        &[&doctor_pool_id, &policy_id, &doctor_pool_str, &now_p],
    )
    .await?;

    let doctor_shares: [(&str, f64, Option<&str>, bool); 3] = [
        ("CONSULTANT", percentages.consultant_share, None, false),
        ("OPERATOR", percentages.operator_share, None, true),
        (
            "CLINICAL_SUPPORT",
            percentages.clinical_support_share,
            Some("OPERATOR"),
            false,
        ),
    ];
    for (role, share_pct, fallback_role, required) in doctor_shares {
        let share_id = generate_id("cshr_")?;
        let share_str = format_decimal_2(share_pct);
        tx.execute(
            r#"INSERT INTO "ServiceCompensationShare"
                ("id", "poolRuleId", "role", "sharePercent", "fallbackRole", "required", "createdAt", "updatedAt")
               VALUES (
                 $1, $2, $3::text::"ServiceCompensationRole", $4::text::numeric,
                 $5::text::"ServiceCompensationRole", $6, $7, $7
               )"#,
            &[
                &share_id,
                &doctor_pool_id,
                &role,
                &share_str,
                &fallback_role,
                &required,
                &now_p,
            ],
        )
        .await?;
    }

    // ASSISTANT pool + 2 shares
    let assistant_pool_id = generate_id("cpool_")?;
    let assistant_pool_str = format_decimal_2(percentages.assistant_pool);
    tx.execute(
        r#"INSERT INTO "ServiceCompensationPoolRule"
            ("id", "ruleId", "pool", "percentOfService", "createdAt", "updatedAt")
           VALUES ($1, $2, 'ASSISTANT'::"ServiceCompensationPool", $3::text::numeric, $4, $4)"#,
        &[&assistant_pool_id, &policy_id, &assistant_pool_str, &now_p],
    )
    .await?;

    let assistant_shares: [(&str, f64, Option<&str>, bool); 2] = [
        (
            "ASSISTANT_PRIMARY",
            percentages.assistant_primary_share,
            Some("OPERATOR"),
            false,
        ),
        (
            "ASSISTANT_SECONDARY",
            percentages.assistant_secondary_share,
            Some("ASSISTANT_PRIMARY"),
            false,
        ),
    ];
    for (role, share_pct, fallback_role, required) in assistant_shares {
        let share_id = generate_id("cshr_")?;
        let share_str = format_decimal_2(share_pct);
        tx.execute(
            r#"INSERT INTO "ServiceCompensationShare"
                ("id", "poolRuleId", "role", "sharePercent", "fallbackRole", "required", "createdAt", "updatedAt")
               VALUES (
                 $1, $2, $3::text::"ServiceCompensationRole", $4::text::numeric,
                 $5::text::"ServiceCompensationRole", $6, $7, $7
               )"#,
            &[
                &share_id,
                &assistant_pool_id,
                &role,
                &share_str,
                &fallback_role,
                &required,
                &now_p,
            ],
        )
        .await?;
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "compensation_policy.created",
            entity_type: "ServiceCompensationRule",
            entity_id: Some(&policy_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "code": code,
                "name": name,
                "version": version,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(ServiceMutationResponse {
            ok: true,
            id: policy_id,
            code: Some(code),
            status: Some("ACTIVE".to_owned()),
            retired: None,
            deleted: None,
        }),
    ))
}

// ============================================================================
// 8. `deleteCompensationPolicyAction`
// ============================================================================

pub async fn delete_compensation_policy(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<DeleteCompensationPolicyRequest>,
) -> ApiResult<Json<ServiceMutationResponse>> {
    require_service_write(&auth)?;

    let policy_id = require_trimmed(&payload.policy_id, 128, "policyId is required.")?;
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("compensation_policy", &policy_id)]).await?;

    let existing = tx
        .query_opt(
            r#"SELECT "id", "code", "name"
               FROM "ServiceCompensationRule"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "serviceId" IS NULL
               FOR UPDATE"#,
            &[&policy_id, org_id],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_id: String = existing.get(0);
    let code: String = existing.get(1);
    let name: String = existing.get(2);

    let has_historical_use: bool = tx
        .query_one(
            r#"SELECT (
                EXISTS(SELECT 1 FROM "CompensationAccrual" WHERE "ruleId" = $1)
                OR EXISTS(SELECT 1 FROM "TreatmentService" WHERE "compensationRuleId" = $1)
            )"#,
            &[&found_id],
        )
        .await?
        .get(0);

    tx.execute(
        r#"UPDATE "ServiceCatalogItem"
           SET "defaultCompensationRuleId" = NULL,
               "updatedAt" = $1
           WHERE "organizationId" = $2
             AND "defaultCompensationRuleId" = $3"#,
        &[&now_p, org_id, &found_id],
    )
    .await?;

    if has_historical_use {
        tx.execute(
            r#"UPDATE "ServiceCompensationRule"
               SET "active" = false,
                   "effectiveTo" = $1,
                   "updatedAt" = $1
               WHERE "id" = $2
                 AND "organizationId" = $3"#,
            &[&now_p, &found_id, org_id],
        )
        .await?;
    } else {
        tx.execute(
            r#"DELETE FROM "ServiceCompensationRule"
               WHERE "id" = $1
                 AND "organizationId" = $2"#,
            &[&found_id, org_id],
        )
        .await?;
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: if has_historical_use {
                "compensation_policy.deactivated"
            } else {
                "compensation_policy.deleted"
            },
            entity_type: "ServiceCompensationRule",
            entity_id: Some(&found_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "code": code,
                "name": name,
                "historicalUse": has_historical_use,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(ServiceMutationResponse {
        ok: true,
        id: found_id,
        code: Some(code),
        status: if has_historical_use {
            Some("INACTIVE".to_owned())
        } else {
            None
        },
        retired: Some(has_historical_use),
        deleted: Some(!has_historical_use),
    }))
}

// ============================================================================
// Internal Helpers: RBAC, Reordering, Validation & Formatting
// ============================================================================

fn can_write_services(auth: &AuthContext) -> bool {
    has_any_role(auth.session.role_context(), MUTABLE_SERVICE_ROLES)
}

fn can_delete_services(auth: &AuthContext) -> bool {
    has_any_role(auth.session.role_context(), DELETE_SERVICE_ROLES)
}

fn require_service_write(auth: &AuthContext) -> ApiResult<()> {
    auth.require_view(ViewKey::Services)?;
    if !can_write_services(auth) {
        return Err(ApiError::Forbidden);
    }
    Ok(())
}

fn database_actor_id(user_id: &str) -> Option<&str> {
    if user_id.starts_with("demo-") {
        None
    } else {
        Some(user_id)
    }
}

struct StepSortRow {
    id: String,
    sequence: i32,
    default_progress: Option<i32>,
    created_at: PrimitiveDateTime,
}

async fn reorder_service_steps(
    tx: &Transaction<'_>,
    service_id: &str,
    now_p: PrimitiveDateTime,
) -> ApiResult<()> {
    let rows = tx
        .query(
            r#"SELECT "id", "sequence", "defaultProgress", "createdAt"
               FROM "ServiceStep"
               WHERE "serviceId" = $1"#,
            &[&service_id],
        )
        .await?;

    let mut steps: Vec<StepSortRow> = rows
        .into_iter()
        .map(|r| StepSortRow {
            id: r.get(0),
            sequence: r.get(1),
            default_progress: r.get(2),
            created_at: r.get(3),
        })
        .collect();

    steps.sort_by(|left, right| {
        let lp = left.default_progress.unwrap_or(i32::MAX);
        let rp = right.default_progress.unwrap_or(i32::MAX);
        lp.cmp(&rp)
            .then(left.sequence.cmp(&right.sequence))
            .then(left.created_at.cmp(&right.created_at))
    });

    // Stage to negative sequence numbers to avoid transient unique sequence collisions.
    for (index, step) in steps.iter().enumerate() {
        let staged = -(i32::try_from(index).unwrap_or(0) + 1);
        tx.execute(
            r#"UPDATE "ServiceStep"
               SET "sequence" = $1, "updatedAt" = $2
               WHERE "id" = $3"#,
            &[&staged, &now_p, &step.id],
        )
        .await?;
    }

    for (index, step) in steps.iter().enumerate() {
        let final_seq = i32::try_from(index).unwrap_or(0) + 1;
        tx.execute(
            r#"UPDATE "ServiceStep"
               SET "sequence" = $1, "updatedAt" = $2
               WHERE "id" = $3"#,
            &[&final_seq, &now_p, &step.id],
        )
        .await?;
    }

    Ok(())
}

pub fn parse_service_status(raw: &str) -> ApiResult<&'static str> {
    let trimmed = raw.trim();
    SERVICE_STATUSES
        .iter()
        .copied()
        .find(|&s| s == trimmed)
        .ok_or(ApiError::BadRequest(
            "Invalid service status (expected DRAFT, ACTIVE, or RETIRED).",
        ))
}

#[derive(Debug, Clone, Copy)]
pub struct CompensationPercentages {
    pub doctor_pool: f64,
    pub assistant_pool: f64,
    pub consultant_share: f64,
    pub operator_share: f64,
    pub clinical_support_share: f64,
    pub assistant_primary_share: f64,
    pub assistant_secondary_share: f64,
}

pub fn validate_compensation_shares(p: &CompensationPercentages) -> ApiResult<()> {
    let all = [
        p.doctor_pool,
        p.assistant_pool,
        p.consultant_share,
        p.operator_share,
        p.clinical_support_share,
        p.assistant_primary_share,
        p.assistant_secondary_share,
    ];
    if all
        .iter()
        .any(|&v| !v.is_finite() || !(0.0..=100.0).contains(&v))
    {
        return Err(ApiError::BadRequest(
            "Compensation percentages must be between 0 and 100.",
        ));
    }

    let doctor_share_total =
        round_2(p.consultant_share + p.operator_share + p.clinical_support_share);
    let assistant_share_total = round_2(p.assistant_primary_share + p.assistant_secondary_share);

    if doctor_share_total > 100.0 || assistant_share_total > 100.0 {
        return Err(ApiError::BadRequest(
            "Role share percentages within each compensation pool cannot exceed 100%.",
        ));
    }

    Ok(())
}

fn require_trimmed(value: &str, max_len: usize, empty_msg: &'static str) -> ApiResult<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(ApiError::BadRequest(empty_msg));
    }
    if trimmed.chars().count() > max_len {
        return Err(ApiError::BadRequest("Input field exceeds maximum length."));
    }
    Ok(trimmed.to_owned())
}

fn normalize_optional_str(
    value: Option<&str>,
    max_len: usize,
    too_long_msg: &'static str,
) -> ApiResult<Option<String>> {
    let Some(raw) = value else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > max_len {
        return Err(ApiError::BadRequest(too_long_msg));
    }
    Ok(Some(trimmed.to_owned()))
}

fn parse_flexible_bool(input: Option<&FlexibleBool>) -> bool {
    match input {
        None => false,
        Some(FlexibleBool::Bool(b)) => *b,
        Some(FlexibleBool::String(s)) => {
            matches!(
                s.trim().to_lowercase().as_str(),
                "on" | "true" | "1" | "yes"
            )
        }
    }
}

fn parse_flexible_number_value(input: &FlexibleNumber) -> Option<f64> {
    match input {
        FlexibleNumber::Number(n) => n.is_finite().then_some(*n),
        FlexibleNumber::String(raw) => parse_money_or_decimal_text(raw),
    }
}

fn parse_money_or_decimal_text(raw: &str) -> Option<f64> {
    let compact: String = raw
        .trim()
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let cleaned = compact
        .strip_suffix("vnd")
        .or_else(|| compact.strip_suffix('₫'))
        .or_else(|| compact.strip_suffix('đ'))
        .unwrap_or(&compact);
    if cleaned.is_empty() {
        return None;
    }

    let suffixes: &[(&str, f64)] = &[
        ("nghin", 1_000.0),
        ("ngan", 1_000.0),
        ("ngàn", 1_000.0),
        ("trieu", 1_000_000.0),
        ("triệu", 1_000_000.0),
        ("tr", 1_000_000.0),
        ("ty", 1_000_000_000.0),
        ("tỷ", 1_000_000_000.0),
        ("k", 1_000.0),
        ("m", 1_000_000.0),
    ];
    for &(suffix, mult) in suffixes {
        if let Some(num_part) = cleaned.strip_suffix(suffix)
            && !num_part.is_empty()
            && let Ok(val) = num_part.replace(',', ".").parse::<f64>()
            && val.is_finite()
        {
            return Some((val * mult).round());
        }
    }

    if is_thousand_grouped(cleaned, '.') || is_thousand_grouped(cleaned, ',') {
        let stripped: String = cleaned.chars().filter(|&c| c != '.' && c != ',').collect();
        return stripped.parse::<f64>().ok().filter(|v| v.is_finite());
    }

    cleaned
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

fn is_thousand_grouped(s: &str, sep: char) -> bool {
    if !s.contains(sep) {
        return false;
    }
    let parts: Vec<&str> = s.split(sep).collect();
    if parts.len() < 2 {
        return false;
    }
    let Some((first, rest)) = parts.split_first() else {
        return false;
    };
    if first.is_empty() || first.len() > 3 || !first.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    rest.iter()
        .all(|p| p.len() == 3 && p.bytes().all(|b| b.is_ascii_digit()))
}

fn parse_positive_decimal(input: &FlexibleNumber, msg: &'static str) -> ApiResult<f64> {
    let val = parse_flexible_number_value(input).ok_or(ApiError::BadRequest(msg))?;
    if !val.is_finite() || val <= 0.0 || val > MAX_DECIMAL_VALUE {
        return Err(ApiError::BadRequest(msg));
    }
    Ok(round_2(val))
}

fn parse_non_negative_decimal(input: &FlexibleNumber, msg: &'static str) -> ApiResult<f64> {
    let val = parse_flexible_number_value(input).ok_or(ApiError::BadRequest(msg))?;
    if !val.is_finite() || val < 0.0 || val > MAX_DECIMAL_VALUE {
        return Err(ApiError::BadRequest(msg));
    }
    Ok(round_2(val))
}

fn parse_percent(input: Option<&FlexibleNumber>) -> ApiResult<f64> {
    let Some(raw) = input else {
        return Ok(0.0);
    };
    match raw {
        FlexibleNumber::Number(n) => {
            if !n.is_finite() || !(0.0..=100.0).contains(n) {
                return Err(ApiError::BadRequest(
                    "Percentage must be between 0 and 100.",
                ));
            }
            Ok(round_2(*n))
        }
        FlexibleNumber::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return Ok(0.0);
            }
            let cleaned: String = trimmed
                .chars()
                .filter(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            if cleaned.is_empty() {
                return Ok(0.0);
            }
            let val: f64 = cleaned
                .parse()
                .map_err(|_| ApiError::BadRequest("Invalid percentage value."))?;
            if !val.is_finite() || !(0.0..=100.0).contains(&val) {
                return Err(ApiError::BadRequest(
                    "Percentage must be between 0 and 100.",
                ));
            }
            Ok(round_2(val))
        }
    }
}

fn parse_optional_positive_int(input: Option<&FlexibleNumber>) -> Option<i32> {
    match input? {
        FlexibleNumber::Number(n) if n.is_finite() && *n > 0.0 => {
            let trunc = n.trunc();
            if trunc > f64::from(i32::MAX) {
                return None;
            }
            #[allow(clippy::cast_possible_truncation)]
            Some(trunc as i32)
        }
        FlexibleNumber::String(s) => {
            let digits: String = s.chars().filter(char::is_ascii_digit).collect();
            if digits.is_empty() {
                return None;
            }
            let parsed = digits.parse::<i32>().ok()?;
            (parsed > 0).then_some(parsed)
        }
        _ => None,
    }
}

fn round_2(val: f64) -> f64 {
    (val * 100.0).round() / 100.0
}

fn format_decimal_2(val: f64) -> String {
    format!("{:.2}", round_2(val))
}

fn map_unique_violation(err: tokio_postgres::Error, conflict_msg: &'static str) -> ApiError {
    if err.code() == Some(&SqlState::UNIQUE_VIOLATION) {
        ApiError::Conflict(conflict_msg)
    } else {
        ApiError::from(err)
    }
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn service_status_and_rbac_constants_match_spec() {
        assert_eq!(parse_service_status("ACTIVE").unwrap(), "ACTIVE");
        assert_eq!(parse_service_status("DRAFT").unwrap(), "DRAFT");
        assert_eq!(parse_service_status("RETIRED").unwrap(), "RETIRED");
        assert!(matches!(
            parse_service_status("ARCHIVED"),
            Err(ApiError::BadRequest(_))
        ));

        assert_eq!(
            MUTABLE_SERVICE_ROLES,
            &[
                AppRole::Owner,
                AppRole::AreaManager,
                AppRole::ClinicManager,
                AppRole::Billing
            ]
        );
        assert_eq!(DELETE_SERVICE_ROLES, &[AppRole::Owner]);
    }

    #[test]
    fn compensation_share_validation_enforces_100_percent_cap() {
        let valid = CompensationPercentages {
            doctor_pool: 25.0,
            assistant_pool: 10.0,
            consultant_share: 20.0,
            operator_share: 60.0,
            clinical_support_share: 20.0,
            assistant_primary_share: 70.0,
            assistant_secondary_share: 30.0,
        };
        assert!(validate_compensation_shares(&valid).is_ok());

        // Doctor pool shares exceed 100%
        let over_doctor = CompensationPercentages {
            consultant_share: 30.0,
            ..valid
        };
        assert!(matches!(
            validate_compensation_shares(&over_doctor),
            Err(ApiError::BadRequest(_))
        ));

        // Assistant pool shares exceed 100%
        let over_assistant = CompensationPercentages {
            assistant_secondary_share: 35.0,
            ..valid
        };
        assert!(matches!(
            validate_compensation_shares(&over_assistant),
            Err(ApiError::BadRequest(_))
        ));

        // Negative percentage rejected
        let negative = CompensationPercentages {
            doctor_pool: -1.0,
            ..valid
        };
        assert!(matches!(
            validate_compensation_shares(&negative),
            Err(ApiError::BadRequest(_))
        ));
    }

    #[test]
    fn mutation_response_serializes_exact_camel_case_fields() {
        let resp = ServiceMutationResponse {
            ok: true,
            id: "svc_123".to_owned(),
            code: Some("IMP-01".to_owned()),
            status: Some("RETIRED".to_owned()),
            retired: Some(true),
            deleted: Some(false),
        };
        let value = serde_json::to_value(&resp).unwrap();
        assert_eq!(value["ok"], true);
        assert_eq!(value["id"], "svc_123");
        assert_eq!(value["code"], "IMP-01");
        assert_eq!(value["status"], "RETIRED");
        assert_eq!(value["retired"], true);
        assert_eq!(value["deleted"], false);
    }
}
