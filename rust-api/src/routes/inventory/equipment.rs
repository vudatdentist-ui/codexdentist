use super::access::{InventoryMutationResponse, require_inventory_mutation};
use crate::AppState;
use crate::access::requested_clinic_id;
use crate::dates::optional_day;
use crate::db::{
    AuditLogEntry, database_actor_id, lock_resources_ordered, to_utc_primitive, write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{
    FlexibleNumber, MAX_NAME_LEN, decimal_text, optional_non_negative_decimal, optional_text,
    required_text,
};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use serde::Deserialize;
use serde_json::json;
use time::{OffsetDateTime, PrimitiveDateTime};

const ASSET_STATUSES: &[&str] = &["ACTIVE", "MAINTENANCE", "RETIRED", "LOST"];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateEquipmentAssetRequest {
    pub asset_id: String,
    pub name: String,
    pub category: Option<String>,
    pub status: String,
    pub clinic_id: Option<String>,
    pub purchased_at: Option<String>,
    pub warranty_ends_at: Option<String>,
    pub serial_no: Option<String>,
    pub cost: Option<FlexibleNumber>,
}

/// 9. `updateEquipmentAssetAction`
pub async fn update_equipment_asset(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateEquipmentAssetRequest>,
) -> ApiResult<Json<InventoryMutationResponse>> {
    require_inventory_mutation(&auth)?;

    let asset_id = required_text(&payload.asset_id, 128, "assetId is required.")?;
    let name = required_text(&payload.name, MAX_NAME_LEN, "Equipment name is required.")?;
    let category = optional_text(payload.category.as_deref(), 120, "Category is too long.")?
        .unwrap_or_else(|| "Thiết bị".to_owned());
    let status = parse_asset_status(&payload.status)?;
    let clinic_scope = requested_clinic_id(payload.clinic_id.as_deref(), &auth)?;
    let purchased_at = optional_day(payload.purchased_at.as_deref(), "Invalid calendar date.")?;
    let warranty_ends_at = optional_day(
        payload.warranty_ends_at.as_deref(),
        "Invalid calendar date.",
    )?;
    let serial_no = optional_text(
        payload.serial_no.as_deref(),
        128,
        "Serial number is too long.",
    )?;
    let cost = optional_non_negative_decimal(
        payload.cost.as_ref(),
        "Equipment cost must be a non-negative number.",
    )?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("equipment_asset", &asset_id)]).await?;

    let existing = tx
        .query_opt(
            r#"SELECT "id", "code", "purchasedAt", "warrantyEndsAt"
               FROM "EquipmentAsset"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($3))
               FOR UPDATE"#,
            &[&asset_id, org_id, &auth.accessible_clinic_ids],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_id: String = existing.get(0);
    let code: String = existing.get(1);
    let existing_purchased: Option<PrimitiveDateTime> = existing.get(2);
    let existing_warranty: Option<PrimitiveDateTime> = existing.get(3);

    let next_purchased = purchased_at.map(to_utc_primitive).or(existing_purchased);
    let next_warranty = warranty_ends_at.map(to_utc_primitive).or(existing_warranty);
    let cost_str = cost.map(decimal_text);

    tx.execute(
        r#"UPDATE "EquipmentAsset"
           SET "clinicId" = $1,
               "name" = $2,
               "category" = $3,
               "serialNo" = $4,
               "purchasedAt" = $5,
               "cost" = $6::text::numeric,
               "warrantyEndsAt" = $7,
               "status" = $8::text::"AssetStatus",
               "updatedAt" = $9
           WHERE "id" = $10
             AND "organizationId" = $11"#,
        &[
            &clinic_scope,
            &name,
            &category,
            &serial_no,
            &next_purchased,
            &cost_str,
            &next_warranty,
            &status,
            &now_p,
            &found_id,
            org_id,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "inventory.equipment_updated",
            entity_type: "EquipmentAsset",
            entity_id: Some(&found_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "code": code, "status": status })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(InventoryMutationResponse {
        ok: true,
        id: found_id,
        code: Some(code),
        status: Some(status.to_owned()),
        on_hand_quantity: None,
        po_no: None,
    }))
}

pub fn parse_asset_status(raw: &str) -> ApiResult<&'static str> {
    let trimmed = raw.trim();
    ASSET_STATUSES
        .iter()
        .copied()
        .find(|&allowed| allowed == trimmed)
        .ok_or(ApiError::BadRequest("Invalid equipment asset status."))
}
