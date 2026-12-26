use super::access::{ServiceMutationResponse, parse_optional_positive_int, require_service_write};
use crate::AppState;
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, map_unique_violation,
    to_utc_primitive, write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{
    FlexibleNumber, MAX_CODE_LEN, MAX_NAME_LEN, decimal_text, non_negative_decimal, optional_text,
    required_text,
};
use crate::permissions::{AppRole, ViewKey, has_any_role};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::json;
use time::OffsetDateTime;

const DELETE_SERVICE_ROLES: &[AppRole] = &[AppRole::Owner];

const SERVICE_STATUSES: &[&str] = &["DRAFT", "ACTIVE", "RETIRED"];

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

pub async fn create_service_catalog_item(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateServiceCatalogItemRequest>,
) -> ApiResult<(StatusCode, Json<ServiceMutationResponse>)> {
    require_service_write(&auth)?;

    let code =
        required_text(&payload.code, MAX_CODE_LEN, "Service code is required.")?.to_uppercase();
    let name = required_text(&payload.name, MAX_NAME_LEN, "Service name is required.")?;
    let name_en = optional_text(
        payload.name_en.as_deref(),
        MAX_NAME_LEN,
        "nameEn is too long.",
    )?;
    let category_id = required_text(&payload.category_id, 128, "Service categoryId is required.")?;
    let comp_rule_id = optional_text(
        payload.default_compensation_rule_id.as_deref(),
        128,
        "defaultCompensationRuleId is too long.",
    )?;
    let default_price = non_negative_decimal(
        &payload.default_price,
        "defaultPrice must be a non-negative number.",
    )?;
    let default_duration_minutes =
        parse_optional_positive_int(payload.default_duration_minutes.as_ref());
    let target_mode = optional_text(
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
    let price_str = decimal_text(default_price);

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

pub async fn update_service_catalog_item(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateServiceCatalogItemRequest>,
) -> ApiResult<Json<ServiceMutationResponse>> {
    require_service_write(&auth)?;

    let service_id = required_text(&payload.service_id, 128, "serviceId is required.")?;
    let name = required_text(&payload.name, MAX_NAME_LEN, "Service name is required.")?;
    let name_en = optional_text(
        payload.name_en.as_deref(),
        MAX_NAME_LEN,
        "nameEn is too long.",
    )?;
    let default_price = non_negative_decimal(
        &payload.default_price,
        "defaultPrice must be a non-negative number.",
    )?;
    let default_duration_minutes =
        parse_optional_positive_int(payload.default_duration_minutes.as_ref());
    let comp_rule_id = optional_text(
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

    let price_str = decimal_text(default_price);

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

    let service_id = required_text(&payload.service_id, 128, "serviceId is required.")?;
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

fn can_delete_services(auth: &AuthContext) -> bool {
    has_any_role(auth.session.role_context(), DELETE_SERVICE_ROLES)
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::permissions::MUTABLE_SERVICE_ROLES;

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
}
