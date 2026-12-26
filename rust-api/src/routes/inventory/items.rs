use super::access::{InventoryMutationResponse, require_inventory_mutation};
use super::codes::{normalized_code, supplier_code_base, unique_supplier_code};
use crate::AppState;
use crate::access::requested_clinic_id;
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, to_utc_primitive,
    write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{
    FlexibleBool, FlexibleNumber, MAX_NAME_LEN, decimal_text, is_ticked,
    optional_non_negative_decimal, optional_text, required_text,
};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashSet;
use time::{OffsetDateTime, PrimitiveDateTime};
use tokio_postgres::Transaction;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateInventoryItemRequest {
    pub name: String,
    pub category: Option<String>,
    pub unit: Option<String>,
    pub minimum_stock: Option<FlexibleNumber>,
    pub on_hand_quantity: Option<FlexibleNumber>,
    pub average_unit_cost: Option<FlexibleNumber>,
    pub clinic_id: Option<String>,
    pub supplier_id: Option<String>,
    pub supplier_name: Option<String>,
    pub group_id: Option<String>,
    #[serde(default)]
    pub tag_ids: Vec<String>,
    pub sku: Option<String>,
    pub lot_tracked: Option<FlexibleBool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInventoryItemRequest {
    pub item_id: String,
    pub name: String,
    pub category: Option<String>,
    pub unit: Option<String>,
    pub minimum_stock: Option<FlexibleNumber>,
    pub average_unit_cost: Option<FlexibleNumber>,
    pub clinic_id: Option<String>,
    pub supplier_id: Option<String>,
    pub supplier_name: Option<String>,
    pub group_id: Option<String>,
    #[serde(default)]
    pub tag_ids: Vec<String>,
    pub lot_tracked: Option<FlexibleBool>,
}

/// 7. `createInventoryItemAction`
pub async fn create_inventory_item(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateInventoryItemRequest>,
) -> ApiResult<(StatusCode, Json<InventoryMutationResponse>)> {
    require_inventory_mutation(&auth)?;

    let name = required_text(&payload.name, MAX_NAME_LEN, "Item name is required.")?;
    let category_input = optional_text(payload.category.as_deref(), 120, "Category is too long.")?
        .unwrap_or_else(|| "Consumable".to_owned());
    let unit = optional_text(payload.unit.as_deref(), 64, "Unit is too long.")?
        .unwrap_or_else(|| "unit".to_owned());
    let minimum_stock = optional_non_negative_decimal(
        payload.minimum_stock.as_ref(),
        "minimumStock must be a non-negative number.",
    )?
    .unwrap_or(0.0);
    let on_hand_quantity = optional_non_negative_decimal(
        payload.on_hand_quantity.as_ref(),
        "onHandQuantity must be a non-negative number.",
    )?
    .unwrap_or(0.0);
    let average_unit_cost = optional_non_negative_decimal(
        payload.average_unit_cost.as_ref(),
        "averageUnitCost must be a non-negative number.",
    )?;
    let clinic_scope = requested_clinic_id(payload.clinic_id.as_deref(), &auth)?;
    let supplier_id = optional_text(
        payload.supplier_id.as_deref(),
        128,
        "supplierId is too long.",
    )?;
    let supplier_name = optional_text(
        payload.supplier_name.as_deref(),
        MAX_NAME_LEN,
        "supplierName is too long.",
    )?;
    let group_id = optional_text(payload.group_id.as_deref(), 128, "groupId is too long.")?;
    let tag_ids = dedupe_non_empty_ids(payload.tag_ids);
    let sku = optional_text(payload.sku.as_deref(), 128, "SKU is too long.")?;
    let lot_tracked = is_ticked(payload.lot_tracked.as_ref());

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("inventory_item_org", org_id)]).await?;

    let resolved_supplier_id = resolve_scoped_supplier(
        &tx,
        org_id,
        supplier_id.as_deref(),
        supplier_name.as_deref(),
        now_p,
    )
    .await?;
    if supplier_id.is_some() && resolved_supplier_id.is_none() {
        return Err(ApiError::NotFound);
    }

    let resolved_group = resolve_scoped_item_group(&tx, org_id, group_id.as_deref()).await?;
    if group_id.is_some() && resolved_group.is_none() {
        return Err(ApiError::NotFound);
    }

    let resolved_tags = resolve_scoped_tags(&tx, org_id, &tag_ids).await?;
    if resolved_tags.len() != tag_ids.len() {
        return Err(ApiError::NotFound);
    }

    let final_category = resolved_group
        .as_ref()
        .map_or(category_input, |(_, group_name)| group_name.clone());
    let group_id_final = resolved_group.as_ref().map(|(id, _)| id.as_str());
    let base_raw = format!("{final_category}-{name}");
    let code_base = normalized_code(&base_raw, 32);
    let code_base = if code_base.is_empty() {
        "ITEM".to_owned()
    } else {
        code_base
    };
    let code = unique_inventory_item_code(&tx, org_id, &code_base).await?;

    let item_id = generate_id("item_")?;
    let min_str = decimal_text(minimum_stock);
    let on_hand_str = decimal_text(on_hand_quantity);
    let avg_cost_str = average_unit_cost.map(decimal_text);

    tx.execute(
        r#"INSERT INTO "InventoryItem"
            ("id", "organizationId", "clinicId", "supplierId", "groupId",
             "code", "sku", "name", "category", "unit",
             "minimumStock", "onHandQuantity", "averageUnitCost",
             "lotTracked", "active", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5,
             $6, $7, $8, $9, $10,
             $11::text::numeric, $12::text::numeric, $13::text::numeric,
             $14, true, $15, $15
           )"#,
        &[
            &item_id,
            org_id,
            &clinic_scope,
            &resolved_supplier_id,
            &group_id_final,
            &code,
            &sku,
            &name,
            &final_category,
            &unit,
            &min_str,
            &on_hand_str,
            &avg_cost_str,
            &lot_tracked,
            &now_p,
        ],
    )
    .await?;

    sync_inventory_item_tags(&tx, org_id, &item_id, &resolved_tags, now_p).await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "inventory.item_created",
            entity_type: "InventoryItem",
            entity_id: Some(&item_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "code": code, "name": name })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(InventoryMutationResponse {
            ok: true,
            id: item_id,
            code: Some(code),
            status: None,
            on_hand_quantity: Some(on_hand_quantity),
            po_no: None,
        }),
    ))
}

/// 8. `updateInventoryItemAction`
pub async fn update_inventory_item(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateInventoryItemRequest>,
) -> ApiResult<Json<InventoryMutationResponse>> {
    require_inventory_mutation(&auth)?;

    let item_id = required_text(&payload.item_id, 128, "itemId is required.")?;
    let name = required_text(&payload.name, MAX_NAME_LEN, "Item name is required.")?;
    let category_input = optional_text(payload.category.as_deref(), 120, "Category is too long.")?
        .unwrap_or_else(|| "Consumable".to_owned());
    let unit = optional_text(payload.unit.as_deref(), 64, "Unit is too long.")?
        .unwrap_or_else(|| "unit".to_owned());
    let minimum_stock = optional_non_negative_decimal(
        payload.minimum_stock.as_ref(),
        "minimumStock must be a non-negative number.",
    )?
    .unwrap_or(0.0);
    let average_unit_cost = optional_non_negative_decimal(
        payload.average_unit_cost.as_ref(),
        "averageUnitCost must be a non-negative number.",
    )?;
    let clinic_scope = requested_clinic_id(payload.clinic_id.as_deref(), &auth)?;
    let supplier_id = optional_text(
        payload.supplier_id.as_deref(),
        128,
        "supplierId is too long.",
    )?;
    let supplier_name = optional_text(
        payload.supplier_name.as_deref(),
        MAX_NAME_LEN,
        "supplierName is too long.",
    )?;
    let group_id = optional_text(payload.group_id.as_deref(), 128, "groupId is too long.")?;
    let tag_ids = dedupe_non_empty_ids(payload.tag_ids);
    let lot_tracked = is_ticked(payload.lot_tracked.as_ref());

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("inventory_item", &item_id)]).await?;

    let existing = tx
        .query_opt(
            r#"SELECT "id", "code", "onHandQuantity"::double precision
               FROM "InventoryItem"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($3))
               FOR UPDATE"#,
            &[&item_id, org_id, &auth.accessible_clinic_ids],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_id: String = existing.get(0);
    let item_code: String = existing.get(1);
    let on_hand: f64 = existing.get(2);

    let resolved_supplier_id = resolve_scoped_supplier(
        &tx,
        org_id,
        supplier_id.as_deref(),
        supplier_name.as_deref(),
        now_p,
    )
    .await?;
    if supplier_id.is_some() && resolved_supplier_id.is_none() {
        return Err(ApiError::NotFound);
    }

    let resolved_group = resolve_scoped_item_group(&tx, org_id, group_id.as_deref()).await?;
    if group_id.is_some() && resolved_group.is_none() {
        return Err(ApiError::NotFound);
    }

    let resolved_tags = resolve_scoped_tags(&tx, org_id, &tag_ids).await?;
    if resolved_tags.len() != tag_ids.len() {
        return Err(ApiError::NotFound);
    }

    let final_category = resolved_group
        .as_ref()
        .map_or(category_input, |(_, group_name)| group_name.clone());
    let group_id_final = resolved_group.as_ref().map(|(id, _)| id.as_str());
    let min_str = decimal_text(minimum_stock);
    let avg_cost_str = average_unit_cost.map(decimal_text);

    tx.execute(
        r#"UPDATE "InventoryItem"
           SET "clinicId" = $1,
               "supplierId" = $2,
               "groupId" = $3,
               "name" = $4,
               "category" = $5,
               "unit" = $6,
               "minimumStock" = $7::text::numeric,
               "averageUnitCost" = $8::text::numeric,
               "lotTracked" = $9,
               "active" = true,
               "updatedAt" = $10
           WHERE "id" = $11
             AND "organizationId" = $12"#,
        &[
            &clinic_scope,
            &resolved_supplier_id,
            &group_id_final,
            &name,
            &final_category,
            &unit,
            &min_str,
            &avg_cost_str,
            &lot_tracked,
            &now_p,
            &found_id,
            org_id,
        ],
    )
    .await?;

    sync_inventory_item_tags(&tx, org_id, &found_id, &resolved_tags, now_p).await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "inventory.item_updated",
            entity_type: "InventoryItem",
            entity_id: Some(&found_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "code": item_code })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(InventoryMutationResponse {
        ok: true,
        id: found_id,
        code: Some(item_code),
        status: None,
        on_hand_quantity: Some(on_hand),
        po_no: None,
    }))
}

async fn unique_inventory_item_code(
    tx: &Transaction<'_>,
    org_id: &str,
    code_base: &str,
) -> ApiResult<String> {
    for index in 0..100usize {
        let suffix = if index == 0 {
            String::new()
        } else {
            format!("-{}", index + 1)
        };
        let prefix_max = 32usize.saturating_sub(suffix.len());
        let prefix: String = code_base.chars().take(prefix_max).collect();
        let candidate = format!("{prefix}{suffix}");
        let exists = tx
            .query_opt(
                r#"SELECT "id"
                   FROM "InventoryItem"
                   WHERE "organizationId" = $1 AND "code" = $2"#,
                &[&org_id, &candidate],
            )
            .await?
            .is_some();
        if !exists {
            return Ok(candidate);
        }
    }
    let tail = generate_id("")?;
    let short_tail: String = tail.chars().take(6).collect();
    let prefix: String = code_base.chars().take(24).collect();
    Ok(format!("{prefix}-{short_tail}"))
}

async fn resolve_scoped_supplier(
    tx: &Transaction<'_>,
    org_id: &str,
    supplier_id: Option<&str>,
    supplier_name: Option<&str>,
    now_p: PrimitiveDateTime,
) -> ApiResult<Option<String>> {
    if let Some(sid) = supplier_id {
        let row = tx
            .query_opt(
                r#"SELECT "id"
                   FROM "InventorySupplier"
                   WHERE "id" = $1
                     AND "organizationId" = $2
                     AND "active" = true"#,
                &[&sid, &org_id],
            )
            .await?;
        return Ok(row.map(|r| r.get(0)));
    }

    let Some(name) = supplier_name.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let code_base = supplier_code_base(name);
    let existing = tx
        .query_opt(
            r#"SELECT "id"
               FROM "InventorySupplier"
               WHERE "organizationId" = $1
                 AND "active" = true
                 AND ("code" = $2 OR "name" = $3)
               LIMIT 1"#,
            &[&org_id, &code_base, &name],
        )
        .await?;
    if let Some(row) = existing {
        return Ok(Some(row.get(0)));
    }

    let code = unique_supplier_code(tx, org_id, &code_base).await?;
    let new_id = generate_id("sup_")?;
    tx.execute(
        r#"INSERT INTO "InventorySupplier"
            ("id", "organizationId", "code", "name", "active", "createdAt", "updatedAt")
           VALUES ($1, $2, $3, $4, true, $5, $5)"#,
        &[&new_id, &org_id, &code, &name, &now_p],
    )
    .await?;
    Ok(Some(new_id))
}

async fn resolve_scoped_item_group(
    tx: &Transaction<'_>,
    org_id: &str,
    group_id: Option<&str>,
) -> ApiResult<Option<(String, String)>> {
    let Some(gid) = group_id else {
        return Ok(None);
    };
    let row = tx
        .query_opt(
            r#"SELECT "id", "name"
               FROM "InventoryItemGroup"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "active" = true"#,
            &[&gid, &org_id],
        )
        .await?;
    Ok(row.map(|r| (r.get(0), r.get(1))))
}

async fn resolve_scoped_tags(
    tx: &Transaction<'_>,
    org_id: &str,
    tag_ids: &[String],
) -> ApiResult<Vec<String>> {
    if tag_ids.is_empty() {
        return Ok(Vec::new());
    }
    let rows = tx
        .query(
            r#"SELECT "id"
               FROM "InventoryTag"
               WHERE "id" = ANY($1)
                 AND "organizationId" = $2
                 AND "active" = true"#,
            &[&tag_ids, &org_id],
        )
        .await?;
    Ok(rows.into_iter().map(|r| r.get(0)).collect())
}

async fn sync_inventory_item_tags(
    tx: &Transaction<'_>,
    org_id: &str,
    item_id: &str,
    tag_ids: &[String],
    now_p: PrimitiveDateTime,
) -> ApiResult<()> {
    if tag_ids.is_empty() {
        tx.execute(
            r#"DELETE FROM "InventoryItemTag"
               WHERE "organizationId" = $1
                 AND "itemId" = $2"#,
            &[&org_id, &item_id],
        )
        .await?;
        return Ok(());
    }

    tx.execute(
        r#"DELETE FROM "InventoryItemTag"
           WHERE "organizationId" = $1
             AND "itemId" = $2
             AND NOT ("tagId" = ANY($3))"#,
        &[&org_id, &item_id, &tag_ids],
    )
    .await?;

    for tag_id in tag_ids {
        let link_id = generate_id("iit_")?;
        tx.execute(
            r#"INSERT INTO "InventoryItemTag"
                ("id", "organizationId", "itemId", "tagId", "createdAt")
               VALUES ($1, $2, $3, $4, $5)
               ON CONFLICT ("itemId", "tagId") DO NOTHING"#,
            &[&link_id, &org_id, &item_id, tag_id, &now_p],
        )
        .await?;
    }
    Ok(())
}

fn dedupe_non_empty_ids(ids: Vec<String>) -> Vec<String> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for id in ids {
        let trimmed = id.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_owned()) {
            out.push(trimmed.to_owned());
        }
    }
    out
}
