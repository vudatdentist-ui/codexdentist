use super::access::{
    InventoryMutationResponse, require_inventory_mutation, resolve_inventory_clinic_id,
};
use crate::AppState;
use crate::access::requested_clinic_id;
use crate::dates::{optional_day, vietnam_year};
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, to_utc_primitive,
    write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{
    FlexibleNumber, MAX_DECIMAL, decimal_text, non_negative_decimal, optional_text,
    positive_decimal, required_text, round_2,
};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::json;
use time::OffsetDateTime;
use tokio_postgres::Transaction;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatePurchaseOrderRequest {
    pub supplier_id: String,
    pub item_id: String,
    pub quantity: FlexibleNumber,
    pub unit_cost: FlexibleNumber,
    pub clinic_id: Option<String>,
    pub expected_at: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReceivePurchaseOrderRequest {
    pub purchase_order_id: String,
    pub receive_quantity: Option<FlexibleNumber>,
    pub lot_no: Option<String>,
    pub expires_at: Option<String>,
}

/// 11. `createPurchaseOrderAction`
pub async fn create_purchase_order(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreatePurchaseOrderRequest>,
) -> ApiResult<(StatusCode, Json<InventoryMutationResponse>)> {
    require_inventory_mutation(&auth)?;

    let supplier_id = required_text(&payload.supplier_id, 128, "supplierId is required.")?;
    let item_id = required_text(&payload.item_id, 128, "itemId is required.")?;
    let quantity = positive_decimal(
        &payload.quantity,
        "Purchase order quantity must be positive.",
    )?;
    let unit_cost = non_negative_decimal(
        &payload.unit_cost,
        "Purchase order unitCost must be non-negative.",
    )?;
    let clinic_scope = requested_clinic_id(payload.clinic_id.as_deref(), &auth)?;
    let expected_at = optional_day(payload.expected_at.as_deref(), "Invalid calendar date.")?;

    let total_amount = round_2(quantity * unit_cost);
    if !total_amount.is_finite() || total_amount > MAX_DECIMAL {
        return Err(ApiError::BadRequest(
            "Purchase order total exceeds maximum limit.",
        ));
    }

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now);
    let expected_at_p = expected_at.map(to_utc_primitive);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("purchase_order_seq", org_id)]).await?;

    let supplier_exists = tx
        .query_opt(
            r#"SELECT "id"
               FROM "InventorySupplier"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "active" = true"#,
            &[&supplier_id, org_id],
        )
        .await?
        .is_some();
    if !supplier_exists {
        return Err(ApiError::NotFound);
    }

    let item_row = tx
        .query_opt(
            r#"SELECT "id", "clinicId"
               FROM "InventoryItem"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($3))"#,
            &[&item_id, org_id, &auth.accessible_clinic_ids],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_item_id: String = item_row.get(0);
    let item_clinic_id: Option<String> = item_row.get(1);

    let scoped_clinic_id = clinic_scope
        .or(item_clinic_id)
        .or_else(|| auth.session.active_clinic_id.clone());

    let po_no = next_purchase_order_no(&tx, org_id, vietnam_year(now)).await?;
    let po_id = generate_id("po_")?;
    let line_id = generate_id("pol_")?;
    let qty_str = decimal_text(quantity);
    let cost_str = decimal_text(unit_cost);
    let total_str = decimal_text(total_amount);

    tx.execute(
        r#"INSERT INTO "PurchaseOrder"
            ("id", "organizationId", "clinicId", "supplierId", "poNo",
             "status", "orderedAt", "expectedAt", "totalAmount", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5,
             'ORDERED', $6, $7, $8::text::numeric, $6, $6
           )"#,
        &[
            &po_id,
            org_id,
            &scoped_clinic_id,
            &supplier_id,
            &po_no,
            &now_p,
            &expected_at_p,
            &total_str,
        ],
    )
    .await?;

    tx.execute(
        r#"INSERT INTO "PurchaseOrderLine"
            ("id", "purchaseOrderId", "itemId", "quantity", "unitCost", "receivedQuantity", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4::text::numeric, $5::text::numeric, 0, $6, $6
           )"#,
        &[&line_id, &po_id, &found_item_id, &qty_str, &cost_str, &now_p],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "inventory.purchase_order_created",
            entity_type: "PurchaseOrder",
            entity_id: Some(&po_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "poNo": po_no,
                "itemId": found_item_id,
                "quantity": quantity,
                "totalAmount": total_amount,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(InventoryMutationResponse {
            ok: true,
            id: po_id,
            code: None,
            status: Some("ORDERED".to_owned()),
            on_hand_quantity: None,
            po_no: Some(po_no),
        }),
    ))
}

/// 12. `receivePurchaseOrderAction`
pub async fn receive_purchase_order(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<ReceivePurchaseOrderRequest>,
) -> ApiResult<Json<InventoryMutationResponse>> {
    require_inventory_mutation(&auth)?;

    let purchase_order_id = required_text(
        &payload.purchase_order_id,
        128,
        "purchaseOrderId is required.",
    )?;
    let requested_qty = match payload.receive_quantity.as_ref() {
        None => None,
        Some(raw) => Some(positive_decimal(
            raw,
            "receiveQuantity must be a positive number.",
        )?),
    };
    let lot_no = optional_text(payload.lot_no.as_deref(), 80, "lotNo is too long.")?;
    let expires_at = optional_day(payload.expires_at.as_deref(), "Invalid calendar date.")?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());
    let expires_at_p = expires_at.map(to_utc_primitive);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("purchase_order", &purchase_order_id)]).await?;

    let order_row = tx
        .query_opt(
            r#"SELECT "id", "clinicId", "poNo", "status"
               FROM "PurchaseOrder"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($3))
               FOR UPDATE"#,
            &[&purchase_order_id, org_id, &auth.accessible_clinic_ids],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let order_id: String = order_row.get(0);
    let order_clinic_id: Option<String> = order_row.get(1);
    let po_no: String = order_row.get(2);
    let order_status: String = order_row.get(3);

    if order_status == "RECEIVED" {
        return Err(ApiError::Conflict(
            "Purchase order has already been received.",
        ));
    }

    let line_rows = tx
        .query(
            r#"SELECT
                l."id",
                l."itemId",
                l."quantity"::double precision,
                l."unitCost"::double precision,
                l."receivedQuantity"::double precision,
                i."clinicId",
                i."lotTracked"
               FROM "PurchaseOrderLine" l
               JOIN "InventoryItem" i ON i."id" = l."itemId"
               WHERE l."purchaseOrderId" = $1
               ORDER BY l."createdAt" ASC
               FOR UPDATE OF l"#,
            &[&order_id],
        )
        .await?;

    if line_rows.is_empty() {
        return Err(ApiError::BadRequest(
            "Purchase order has no lines to receive.",
        ));
    }

    struct PoLineRow {
        id: String,
        item_id: String,
        quantity: f64,
        unit_cost: f64,
        received_quantity: f64,
        item_clinic_id: Option<String>,
        item_lot_tracked: bool,
    }

    let lines: Vec<PoLineRow> = line_rows
        .into_iter()
        .map(|row| PoLineRow {
            id: row.get(0),
            item_id: row.get(1),
            quantity: row.get(2),
            unit_cost: row.get(3),
            received_quantity: row.get(4),
            item_clinic_id: row.get(5),
            item_lot_tracked: row.get(6),
        })
        .collect();

    // Acquire ordered advisory locks for all referenced inventory items to avoid deadlocks.
    let item_lock_refs: Vec<(&str, &str)> = lines
        .iter()
        .map(|line| ("inventory_item", line.item_id.as_str()))
        .collect();
    lock_resources_ordered(&tx, &item_lock_refs).await?;

    let mut remaining_after_receive = 0.0_f64;

    for line in &lines {
        let remaining_line_qty = round_2(line.quantity - line.received_quantity);
        let qty_to_receive = match requested_qty {
            None => remaining_line_qty,
            Some(req) => req.min(remaining_line_qty),
        };

        if qty_to_receive <= 0.0 {
            remaining_after_receive += remaining_line_qty.max(0.0);
            continue;
        }

        let receiving_clinic_id = resolve_inventory_clinic_id(
            &auth,
            order_clinic_id.as_deref(),
            line.item_clinic_id.as_deref(),
        )
        .ok_or(ApiError::BadRequest(
            "Unable to resolve clinic for receiving purchase order.",
        ))?;

        // Lock the inventory item row FOR UPDATE.
        let item_locked = tx
            .query_opt(
                r#"SELECT "id"
                   FROM "InventoryItem"
                   WHERE "id" = $1
                     AND "organizationId" = $2
                   FOR UPDATE"#,
                &[&line.item_id, org_id],
            )
            .await?;
        if item_locked.is_none() {
            return Err(ApiError::NotFound);
        }

        let qty_str = decimal_text(qty_to_receive);
        let cost_str = decimal_text(line.unit_cost);

        let lot_id = if lot_no.is_some() || line.item_lot_tracked {
            let resolved_lot_no = lot_no.clone().unwrap_or_else(|| {
                let tail: String = line
                    .item_id
                    .chars()
                    .rev()
                    .take(4)
                    .collect::<String>()
                    .chars()
                    .rev()
                    .collect();
                format!("{po_no}-{tail}")
            });
            let new_lot_id = generate_id("lot_")?;
            let lot_row = tx
                .query_one(
                    r#"INSERT INTO "InventoryLot"
                        ("id", "organizationId", "clinicId", "itemId", "lotNo",
                         "expiresAt", "receivedAt", "quantityOnHand", "createdAt", "updatedAt")
                       VALUES (
                         $1, $2, $3, $4, $5,
                         $6, $7, $8::text::numeric, $7, $7
                       )
                       ON CONFLICT ("itemId", "lotNo") DO UPDATE
                         SET "quantityOnHand" = "InventoryLot"."quantityOnHand" + EXCLUDED."quantityOnHand",
                             "expiresAt" = COALESCE(EXCLUDED."expiresAt", "InventoryLot"."expiresAt"),
                             "updatedAt" = EXCLUDED."updatedAt"
                       RETURNING "id""#,
                    &[
                        &new_lot_id,
                        org_id,
                        &receiving_clinic_id,
                        &line.item_id,
                        &resolved_lot_no,
                        &expires_at_p,
                        &now_p,
                        &qty_str,
                    ],
                )
                .await?;
            Some(lot_row.get::<_, String>(0))
        } else {
            None
        };

        let movement_id = generate_id("imv_")?;
        tx.execute(
            r#"INSERT INTO "InventoryMovement"
                ("id", "organizationId", "clinicId", "itemId", "lotId", "performedById",
                 "type", "quantity", "unitCost", "referenceType", "referenceId", "note", "createdAt")
               VALUES (
                 $1, $2, $3, $4, $5, $6,
                 'PURCHASE'::"InventoryMovementType", $7::text::numeric, $8::text::numeric,
                 'PurchaseOrder', $9, $10, $11
               )"#,
            &[
                &movement_id,
                org_id,
                &receiving_clinic_id,
                &line.item_id,
                &lot_id,
                &actor_id,
                &qty_str,
                &cost_str,
                &order_id,
                &po_no,
                &now_p,
            ],
        )
        .await?;

        tx.execute(
            r#"UPDATE "InventoryItem"
               SET "averageUnitCost" = round(
                       (GREATEST("onHandQuantity", 0) * COALESCE("averageUnitCost", $2::text::numeric)
                         + $1::text::numeric * $2::text::numeric)
                       / (GREATEST("onHandQuantity", 0) + $1::text::numeric), 2),
                   "onHandQuantity" = "onHandQuantity" + $1::text::numeric,
                   "updatedAt" = $3
               WHERE "id" = $4
                 AND "organizationId" = $5"#,
            &[&qty_str, &cost_str, &now_p, &line.item_id, org_id],
        )
        .await?;

        tx.execute(
            r#"UPDATE "PurchaseOrderLine"
               SET "receivedQuantity" = "receivedQuantity" + $1::text::numeric,
                   "updatedAt" = $2
               WHERE "id" = $3"#,
            &[&qty_str, &now_p, &line.id],
        )
        .await?;

        remaining_after_receive += (remaining_line_qty - qty_to_receive).max(0.0);
    }

    let next_status = if remaining_after_receive > 0.0001 {
        "PARTIAL"
    } else {
        "RECEIVED"
    };
    let received_at_p = if next_status == "RECEIVED" {
        Some(now_p)
    } else {
        None
    };

    tx.execute(
        r#"UPDATE "PurchaseOrder"
           SET "status" = $1,
               "receivedAt" = $2,
               "updatedAt" = $3
           WHERE "id" = $4
             AND "organizationId" = $5"#,
        &[&next_status, &received_at_p, &now_p, &order_id, org_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "inventory.purchase_order_received",
            entity_type: "PurchaseOrder",
            entity_id: Some(&order_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "poNo": po_no,
                "lotNo": lot_no,
                "status": next_status,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(InventoryMutationResponse {
        ok: true,
        id: order_id,
        code: None,
        status: Some(next_status.to_owned()),
        on_hand_quantity: None,
        po_no: Some(po_no),
    }))
}

async fn next_purchase_order_no(
    tx: &Transaction<'_>,
    org_id: &str,
    year: i32,
) -> ApiResult<String> {
    let prefix = format!("PO-{year}-");
    let count: i64 = tx
        .query_one(
            r#"SELECT COUNT(*) FROM "PurchaseOrder" WHERE "organizationId" = $1"#,
            &[&org_id],
        )
        .await?
        .get(0);

    let mut next_seq = count.saturating_add(1);
    loop {
        let candidate = format!("{prefix}{next_seq:05}");
        let exists = tx
            .query_opt(
                r#"SELECT "id"
                   FROM "PurchaseOrder"
                   WHERE "organizationId" = $1 AND "poNo" = $2"#,
                &[&org_id, &candidate],
            )
            .await?
            .is_some();
        if !exists {
            return Ok(candidate);
        }
        next_seq = next_seq.saturating_add(1);
    }
}
