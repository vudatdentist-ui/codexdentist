use super::access::{InventoryMutationResponse, require_inventory_mutation};
use super::codes::{supplier_code_base, unique_supplier_code};
use crate::AppState;
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, to_utc_primitive,
    write_audit_log,
};
use crate::error::ApiResult;
use crate::input::{MAX_DESCRIPTION_LEN, MAX_NAME_LEN, optional_text, required_text};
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
pub struct CreateInventorySupplierRequest {
    pub name: String,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub address: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeactivateInventorySupplierRequest {
    pub supplier_id: String,
}

/// 1. `createInventorySupplierAction`
pub async fn create_inventory_supplier(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateInventorySupplierRequest>,
) -> ApiResult<(StatusCode, Json<InventoryMutationResponse>)> {
    require_inventory_mutation(&auth)?;

    let name = required_text(&payload.name, MAX_NAME_LEN, "Supplier name is required.")?;
    let phone = optional_text(payload.phone.as_deref(), 64, "Phone is too long.")?;
    let email = optional_text(payload.email.as_deref(), 254, "Email is too long.")?;
    let address = optional_text(
        payload.address.as_deref(),
        MAX_DESCRIPTION_LEN,
        "Address is too long.",
    )?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("inventory_supplier_org", org_id)]).await?;

    let existing = tx
        .query_opt(
            r#"SELECT "id", "code"
               FROM "InventorySupplier"
               WHERE "organizationId" = $1
                 AND "name" = $2"#,
            &[org_id, &name],
        )
        .await?;

    let (supplier_id, supplier_code) = if let Some(row) = existing {
        let id: String = row.get(0);
        let code: String = row.get(1);
        tx.execute(
            r#"UPDATE "InventorySupplier"
               SET "phone" = $1,
                   "email" = $2,
                   "address" = $3,
                   "active" = true,
                   "updatedAt" = $4
               WHERE "id" = $5
                 AND "organizationId" = $6"#,
            &[&phone, &email, &address, &now_p, &id, org_id],
        )
        .await?;
        (id, code)
    } else {
        let base = supplier_code_base(&name);
        let code = unique_supplier_code(&tx, org_id, &base).await?;
        let new_id = generate_id("sup_")?;
        let row = tx
            .query_one(
                r#"INSERT INTO "InventorySupplier"
                    ("id", "organizationId", "code", "name", "phone", "email", "address", "active", "createdAt", "updatedAt")
                   VALUES ($1, $2, $3, $4, $5, $6, $7, true, $8, $8)
                   ON CONFLICT ("organizationId", "code") DO UPDATE
                     SET "name" = EXCLUDED."name",
                         "phone" = EXCLUDED."phone",
                         "email" = EXCLUDED."email",
                         "address" = EXCLUDED."address",
                         "active" = true,
                         "updatedAt" = EXCLUDED."updatedAt"
                   RETURNING "id", "code""#,
                &[&new_id, org_id, &code, &name, &phone, &email, &address, &now_p],
            )
            .await?;
        (row.get(0), row.get(1))
    };

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "inventory.supplier_saved",
            entity_type: "InventorySupplier",
            entity_id: Some(&supplier_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "code": supplier_code, "name": name })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(InventoryMutationResponse {
            ok: true,
            id: supplier_id,
            code: Some(supplier_code),
            status: None,
            on_hand_quantity: None,
            po_no: None,
        }),
    ))
}

/// 6. `deactivateInventorySupplierAction`
pub async fn deactivate_inventory_supplier(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<DeactivateInventorySupplierRequest>,
) -> ApiResult<Json<InventoryMutationResponse>> {
    require_inventory_mutation(&auth)?;

    let supplier_id = required_text(&payload.supplier_id, 128, "supplierId is required.")?;
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    tx.execute(
        r#"UPDATE "InventorySupplier"
           SET "active" = false, "updatedAt" = $1
           WHERE "id" = $2
             AND "organizationId" = $3"#,
        &[&now_p, &supplier_id, org_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "inventory.supplier_deactivated",
            entity_type: "InventorySupplier",
            entity_id: Some(&supplier_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "supplierId": supplier_id })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(InventoryMutationResponse {
        ok: true,
        id: supplier_id,
        code: None,
        status: Some("INACTIVE".to_owned()),
        on_hand_quantity: None,
        po_no: None,
    }))
}
