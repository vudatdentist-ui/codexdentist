use super::access::{ServiceMutationResponse, require_service_write};
use crate::AppState;
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, to_utc_primitive,
    write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{
    FlexibleBool, FlexibleNumber, MAX_CODE_LEN, MAX_NAME_LEN, MAX_NOTE_LEN, decimal_text,
    is_ticked, optional_text, positive_decimal, required_text,
};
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

pub async fn add_service_material(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<AddServiceMaterialRequest>,
) -> ApiResult<(StatusCode, Json<ServiceMutationResponse>)> {
    require_service_write(&auth)?;

    let service_id = required_text(&payload.service_id, 128, "serviceId is required.")?;
    let name = required_text(&payload.name, MAX_NAME_LEN, "Material name is required.")?;
    let quantity = positive_decimal(
        &payload.quantity,
        "Material quantity must be a positive number.",
    )?;
    let inventory_item_id = optional_text(
        payload.inventory_item_id.as_deref(),
        128,
        "inventoryItemId is too long.",
    )?;
    let item_code_input = optional_text(
        payload.item_code.as_deref(),
        MAX_CODE_LEN,
        "itemCode is too long.",
    )?;
    let unit_input = optional_text(payload.unit.as_deref(), 64, "unit is too long.")?;
    let required = is_ticked(payload.required.as_ref());
    let note = optional_text(payload.note.as_deref(), MAX_NOTE_LEN, "note is too long.")?;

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
    let qty_str = decimal_text(quantity);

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
