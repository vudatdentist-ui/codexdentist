use super::access::{InventoryMutationResponse, require_inventory_mutation};
use super::codes::normalized_code;
use crate::AppState;
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, map_unique_violation,
    to_utc_primitive, write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{MAX_NAME_LEN, optional_text, required_text};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::json;
use time::OffsetDateTime;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateInventoryItemGroupRequest {
    pub name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateInventoryTagRequest {
    pub name: String,
    pub color: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeactivateInventoryItemGroupRequest {
    pub group_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeactivateInventoryTagRequest {
    pub tag_id: String,
}

/// 2. `createInventoryItemGroupAction`
pub async fn create_inventory_item_group(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateInventoryItemGroupRequest>,
) -> ApiResult<(StatusCode, Json<InventoryMutationResponse>)> {
    require_inventory_mutation(&auth)?;

    let name = required_text(&payload.name, MAX_NAME_LEN, "Item group name is required.")?;
    let code = normalized_code(&name, 32);
    if code.is_empty() {
        return Err(ApiError::BadRequest(
            "Item group name must contain alphanumeric characters.",
        ));
    }

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("inventory_group_org", org_id)]).await?;

    let max_sort: Option<i32> = tx
        .query_one(
            r#"SELECT MAX("sortOrder")
               FROM "InventoryItemGroup"
               WHERE "organizationId" = $1"#,
            &[org_id],
        )
        .await?
        .get(0);
    let next_sort_order = max_sort.unwrap_or(0).saturating_add(10);

    let new_id = generate_id("igrp_")?;
    let row = tx
        .query_one(
            r#"INSERT INTO "InventoryItemGroup"
                ("id", "organizationId", "code", "name", "sortOrder", "active", "createdAt", "updatedAt")
               VALUES ($1, $2, $3, $4, $5, true, $6, $6)
               ON CONFLICT ("organizationId", "code") DO UPDATE
                 SET "name" = EXCLUDED."name",
                     "active" = true,
                     "updatedAt" = EXCLUDED."updatedAt"
               RETURNING "id", "code""#,
            &[&new_id, org_id, &code, &name, &next_sort_order, &now_p],
        )
        .await?;
    let group_id: String = row.get(0);
    let group_code: String = row.get(1);

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "inventory.group_saved",
            entity_type: "InventoryItemGroup",
            entity_id: Some(&group_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "code": group_code, "name": name })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(InventoryMutationResponse {
            ok: true,
            id: group_id,
            code: Some(group_code),
            status: None,
            on_hand_quantity: None,
            po_no: None,
        }),
    ))
}

/// 3. `createInventoryTagAction`
pub async fn create_inventory_tag(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateInventoryTagRequest>,
) -> ApiResult<(StatusCode, Json<InventoryMutationResponse>)> {
    require_inventory_mutation(&auth)?;

    let name = required_text(&payload.name, MAX_NAME_LEN, "Tag name is required.")?;
    let code = normalized_code(&name, 32);
    if code.is_empty() {
        return Err(ApiError::BadRequest(
            "Tag name must contain alphanumeric characters.",
        ));
    }
    let color = optional_text(payload.color.as_deref(), 32, "Tag color is too long.")?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("inventory_tag_org", org_id)]).await?;

    let new_id = generate_id("itag_")?;
    let row = tx
        .query_one(
            r#"INSERT INTO "InventoryTag"
                ("id", "organizationId", "code", "name", "color", "sortOrder", "active", "createdAt", "updatedAt")
               VALUES ($1, $2, $3, $4, $5, 0, true, $6, $6)
               ON CONFLICT ("organizationId", "code") DO UPDATE
                 SET "name" = EXCLUDED."name",
                     "color" = EXCLUDED."color",
                     "active" = true,
                     "updatedAt" = EXCLUDED."updatedAt"
               RETURNING "id", "code""#,
            &[&new_id, org_id, &code, &name, &color, &now_p],
        )
        .await
        .map_err(|err| {
            map_unique_violation(err, "An inventory tag with this name already exists.")
        })?;
    let tag_id: String = row.get(0);
    let tag_code: String = row.get(1);

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "inventory.tag_saved",
            entity_type: "InventoryTag",
            entity_id: Some(&tag_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "code": tag_code, "name": name })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(InventoryMutationResponse {
            ok: true,
            id: tag_id,
            code: Some(tag_code),
            status: None,
            on_hand_quantity: None,
            po_no: None,
        }),
    ))
}

/// 4. `deactivateInventoryItemGroupAction`
pub async fn deactivate_inventory_item_group(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<DeactivateInventoryItemGroupRequest>,
) -> ApiResult<Json<InventoryMutationResponse>> {
    require_inventory_mutation(&auth)?;

    let group_id = required_text(&payload.group_id, 128, "groupId is required.")?;
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    tx.execute(
        r#"UPDATE "InventoryItemGroup"
           SET "active" = false, "updatedAt" = $1
           WHERE "id" = $2
             AND "organizationId" = $3"#,
        &[&now_p, &group_id, org_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "inventory.group_deactivated",
            entity_type: "InventoryItemGroup",
            entity_id: Some(&group_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "groupId": group_id })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(InventoryMutationResponse {
        ok: true,
        id: group_id,
        code: None,
        status: Some("INACTIVE".to_owned()),
        on_hand_quantity: None,
        po_no: None,
    }))
}

/// 5. `deactivateInventoryTagAction`
pub async fn deactivate_inventory_tag(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<DeactivateInventoryTagRequest>,
) -> ApiResult<Json<InventoryMutationResponse>> {
    require_inventory_mutation(&auth)?;

    let tag_id = required_text(&payload.tag_id, 128, "tagId is required.")?;
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    tx.execute(
        r#"UPDATE "InventoryTag"
           SET "active" = false, "updatedAt" = $1
           WHERE "id" = $2
             AND "organizationId" = $3"#,
        &[&now_p, &tag_id, org_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "inventory.tag_deactivated",
            entity_type: "InventoryTag",
            entity_id: Some(&tag_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "tagId": tag_id })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(InventoryMutationResponse {
        ok: true,
        id: tag_id,
        code: None,
        status: Some("INACTIVE".to_owned()),
        on_hand_quantity: None,
        po_no: None,
    }))
}
