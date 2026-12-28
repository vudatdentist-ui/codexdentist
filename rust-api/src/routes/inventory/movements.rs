use super::access::{
    InventoryMutationResponse, require_inventory_mutation, resolve_inventory_clinic_id,
};
use super::stock::{Lots, StockOut, take_stock};
use crate::AppState;
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, to_utc_primitive,
    write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{
    FlexibleNumber, MAX_DECIMAL, MAX_DESCRIPTION_LEN, decimal_text, optional_non_negative_decimal,
    optional_text, positive_decimal, required_text, round_2,
};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::json;
use time::OffsetDateTime;

const MOVEMENT_TYPES: &[&str] = &[
    "PURCHASE",
    "TRANSFER_IN",
    "TRANSFER_OUT",
    "CONSUMPTION",
    "ADJUSTMENT",
    "WASTE",
    "RETURN",
];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordInventoryMovementRequest {
    pub item_id: String,
    #[serde(rename = "type")]
    pub movement_type: String,
    pub quantity: FlexibleNumber,
    pub unit_cost: Option<FlexibleNumber>,
    pub reference_type: Option<String>,
    pub reference_id: Option<String>,
    pub note: Option<String>,
}

/// 10. `recordInventoryMovementAction`
///
/// Concurrency invariant: acquires PostgreSQL transaction-scoped advisory lock on
/// `inventory_item:<item_id>` AND row-level `SELECT ... FOR UPDATE` before computing
/// the stock delta and updating `onHandQuantity`, preventing negative stock under
/// concurrent stock-out requests.
pub async fn record_inventory_movement(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<RecordInventoryMovementRequest>,
) -> ApiResult<(StatusCode, Json<InventoryMutationResponse>)> {
    require_inventory_mutation(&auth)?;

    let item_id = required_text(&payload.item_id, 128, "itemId is required.")?;
    let movement_type = parse_movement_type(&payload.movement_type)?;
    let quantity = positive_decimal(
        &payload.quantity,
        "Movement quantity must be a positive number.",
    )?;
    let unit_cost = optional_non_negative_decimal(
        payload.unit_cost.as_ref(),
        "unitCost must be a non-negative number.",
    )?;
    let reference_type = optional_text(
        payload.reference_type.as_deref(),
        128,
        "referenceType is too long.",
    )?;
    let reference_id = optional_text(
        payload.reference_id.as_deref(),
        128,
        "referenceId is too long.",
    )?;
    let note = optional_text(
        payload.note.as_deref(),
        MAX_DESCRIPTION_LEN,
        "Note is too long.",
    )?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    // Strict concurrency control: advisory lock + FOR UPDATE on the inventory item.
    lock_resources_ordered(&tx, &[("inventory_item", &item_id)]).await?;

    let item_row = tx
        .query_opt(
            r#"SELECT "id", "clinicId", "onHandQuantity"::double precision
               FROM "InventoryItem"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($3))
               FOR UPDATE"#,
            &[&item_id, org_id, &auth.accessible_clinic_ids],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_item_id: String = item_row.get(0);
    let item_clinic_id: Option<String> = item_row.get(1);
    let current_on_hand: f64 = item_row.get(2);

    let (signed_delta, next_on_hand) =
        compute_next_stock_quantity(current_on_hand, movement_type, quantity)?;

    let movement_clinic_id = resolve_inventory_clinic_id(&auth, item_clinic_id.as_deref(), None)
        .ok_or(ApiError::BadRequest(
            "Unable to resolve clinic for inventory movement.",
        ))?;

    let movement_id = if signed_delta < 0.0 {
        let out = StockOut {
            organization_id: org_id,
            clinic_id: &movement_clinic_id,
            item_id: &found_item_id,
            movement_type,
            performed_by: actor_id,
            reference_type: reference_type.as_deref(),
            reference_id: reference_id.as_deref(),
            note: note.as_deref(),
        };
        let lots = if movement_type == "WASTE" {
            Lots::ExpiredFirst
        } else {
            Lots::UsableFirst
        };
        take_stock(&tx, out, -signed_delta, lots, now)
            .await?
            .movement_id
            .ok_or(ApiError::Conflict("Nothing in stock to take."))?
    } else {
        let movement_id = generate_id("imv_")?;
        let unit_cost_str = unit_cost.map(decimal_text);
        tx.execute(
            r#"UPDATE "InventoryItem"
               SET "averageUnitCost" = CASE WHEN $2::text IS NULL OR $1::text::numeric = 0
                       THEN "averageUnitCost"
                       ELSE round(
                           (GREATEST("onHandQuantity", 0) * COALESCE("averageUnitCost", $2::text::numeric)
                             + $1::text::numeric * $2::text::numeric)
                           / (GREATEST("onHandQuantity", 0) + $1::text::numeric), 2) END,
                   "onHandQuantity" = "onHandQuantity" + $1::text::numeric,
                   "updatedAt" = $3
               WHERE "id" = $4
                 AND "organizationId" = $5"#,
            &[
                &decimal_text(signed_delta),
                &unit_cost_str,
                &now_p,
                &found_item_id,
                org_id,
            ],
        )
        .await?;
        tx.execute(
            r#"INSERT INTO "InventoryMovement"
                ("id", "organizationId", "clinicId", "itemId", "performedById",
                 "type", "quantity", "unitCost", "referenceType", "referenceId", "note", "createdAt")
               VALUES (
                 $1, $2, $3, $4, $5,
                 $6::text::"InventoryMovementType", $7::text::numeric, $8::text::numeric,
                 $9, $10, $11, $12
               )"#,
            &[
                &movement_id,
                org_id,
                &movement_clinic_id,
                &found_item_id,
                &actor_id,
                &movement_type,
                &decimal_text(quantity),
                &unit_cost_str,
                &reference_type,
                &reference_id,
                &note,
                &now_p,
            ],
        )
        .await?;
        movement_id
    };

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "inventory.movement_recorded",
            entity_type: "InventoryItem",
            entity_id: Some(&found_item_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "movementId": movement_id,
                "type": movement_type,
                "quantity": quantity,
                "nextOnHandQuantity": next_on_hand,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(InventoryMutationResponse {
            ok: true,
            id: movement_id,
            code: None,
            status: Some(movement_type.to_owned()),
            on_hand_quantity: Some(next_on_hand),
            po_no: None,
        }),
    ))
}

pub fn parse_movement_type(raw: &str) -> ApiResult<&'static str> {
    let trimmed = raw.trim();
    MOVEMENT_TYPES
        .iter()
        .copied()
        .find(|&allowed| allowed == trimmed)
        .ok_or(ApiError::BadRequest("Invalid inventory movement type."))
}

pub fn signed_movement_quantity(movement_type: &str, quantity: f64) -> f64 {
    match movement_type {
        "PURCHASE" | "TRANSFER_IN" | "RETURN" => quantity,
        "ADJUSTMENT" => 0.0,
        _ => -quantity,
    }
}

/// Computes `(signed_delta, next_on_hand)` enforcing the non-negative stock invariant.
pub fn compute_next_stock_quantity(
    current_on_hand: f64,
    movement_type: &str,
    quantity: f64,
) -> ApiResult<(f64, f64)> {
    if !quantity.is_finite() || quantity <= 0.0 || quantity > MAX_DECIMAL {
        return Err(ApiError::BadRequest(
            "Movement quantity must be a positive finite number.",
        ));
    }
    let validated_type = parse_movement_type(movement_type)?;
    let qty_rounded = round_2(quantity);
    let delta = signed_movement_quantity(validated_type, qty_rounded);
    let next = round_2(current_on_hand + delta);
    if next < 0.0 {
        return Err(ApiError::Conflict(
            "Insufficient stock: movement would result in negative inventory.",
        ));
    }
    if next > MAX_DECIMAL {
        return Err(ApiError::BadRequest(
            "Resulting stock quantity exceeds maximum allowed value.",
        ));
    }
    Ok((delta, next))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn stock_movement_validation_and_non_negative_invariant() {
        // Stock-in types increase stock
        let (delta, next) = compute_next_stock_quantity(10.0, "PURCHASE", 5.5).unwrap();
        assert_eq!(delta, 5.5);
        assert_eq!(next, 15.5);

        let (delta_ret, next_ret) = compute_next_stock_quantity(2.0, "RETURN", 3.0).unwrap();
        assert_eq!(delta_ret, 3.0);
        assert_eq!(next_ret, 5.0);

        // ADJUSTMENT records movement with zero delta (exact TS parity)
        let (delta_adj, next_adj) = compute_next_stock_quantity(8.0, "ADJUSTMENT", 4.0).unwrap();
        assert_eq!(delta_adj, 0.0);
        assert_eq!(next_adj, 8.0);

        // Stock-out to exact zero succeeds
        let (delta_out, next_out) = compute_next_stock_quantity(5.0, "CONSUMPTION", 5.0).unwrap();
        assert_eq!(delta_out, -5.0);
        assert_eq!(next_out, 0.0);

        // Stock-out below zero is rejected with Conflict
        let err = compute_next_stock_quantity(5.0, "CONSUMPTION", 5.01).unwrap_err();
        assert!(matches!(err, ApiError::Conflict(_)));

        let waste_err = compute_next_stock_quantity(0.0, "WASTE", 1.0).unwrap_err();
        assert!(matches!(waste_err, ApiError::Conflict(_)));

        // Non-positive or invalid movement type rejected with BadRequest
        assert!(matches!(
            compute_next_stock_quantity(10.0, "PURCHASE", 0.0),
            Err(ApiError::BadRequest(_))
        ));
        assert!(matches!(
            compute_next_stock_quantity(10.0, "PURCHASE", -2.0),
            Err(ApiError::BadRequest(_))
        ));
        assert!(matches!(
            compute_next_stock_quantity(10.0, "UNKNOWN", 1.0),
            Err(ApiError::BadRequest(_))
        ));
    }
}
