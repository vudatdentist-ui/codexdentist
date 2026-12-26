use super::access::can_mutate_inventory;
use crate::AppState;
use crate::dates::{vietnam_date_key, vietnam_date_short, vietnam_datetime_short};
use crate::error::ApiResult;
use crate::permissions::ViewKey;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use serde::Serialize;
use std::collections::HashMap;
use time::{OffsetDateTime, PrimitiveDateTime};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryClinicOption {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InventorySupplierSummary {
    pub id: String,
    pub code: String,
    pub name: String,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub active: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryItemGroupSummary {
    pub id: String,
    pub code: String,
    pub name: String,
    pub sort_order: i32,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryTagSummary {
    pub id: String,
    pub code: String,
    pub name: String,
    pub color: Option<String>,
    pub sort_order: i32,
    pub active: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryItemSummary {
    pub id: String,
    pub clinic_id: Option<String>,
    pub supplier_id: Option<String>,
    pub group_id: Option<String>,
    pub group_name: Option<String>,
    pub code: String,
    pub sku: Option<String>,
    pub name: String,
    pub category: String,
    pub unit: String,
    pub minimum_stock: f64,
    pub on_hand_quantity: f64,
    pub average_unit_cost: Option<f64>,
    pub lot_tracked: bool,
    pub active: bool,
    pub tags: Vec<InventoryTagSummary>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryMovementSummary {
    pub id: String,
    pub clinic_id: Option<String>,
    pub item_id: String,
    pub item_name: String,
    pub performed_by_name: Option<String>,
    #[serde(rename = "type")]
    pub movement_type: String,
    pub quantity: f64,
    pub unit_cost: Option<f64>,
    pub reference_type: Option<String>,
    pub reference_id: Option<String>,
    pub note: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryLotSummary {
    pub id: String,
    pub clinic_id: Option<String>,
    pub item_id: String,
    pub item_code: String,
    pub item_name: String,
    pub item_unit: String,
    pub lot_no: String,
    pub expires_at: Option<String>,
    pub received_at: String,
    pub quantity_on_hand: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PurchaseOrderLineSummary {
    pub id: String,
    pub item_id: String,
    pub item_code: String,
    pub item_name: String,
    pub quantity: f64,
    pub unit_cost: f64,
    pub received_quantity: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PurchaseOrderSummary {
    pub id: String,
    pub clinic_id: Option<String>,
    pub clinic_name: Option<String>,
    pub supplier_id: String,
    pub supplier_name: String,
    pub po_no: String,
    pub status: String,
    pub ordered_at: Option<String>,
    pub expected_at: Option<String>,
    pub received_at: Option<String>,
    pub total_amount: f64,
    pub lines: Vec<PurchaseOrderLineSummary>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EquipmentAssetSummary {
    pub id: String,
    pub clinic_id: Option<String>,
    pub code: String,
    pub name: String,
    pub category: String,
    pub serial_no: Option<String>,
    pub purchased_at: Option<String>,
    pub purchased_at_iso: Option<String>,
    pub cost: Option<f64>,
    pub warranty_ends_at: Option<String>,
    pub warranty_ends_at_iso: Option<String>,
    pub status: String,
    pub next_maintenance_at: Option<String>,
    pub open_maintenance_count: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaintenanceTaskSummary {
    pub id: String,
    pub clinic_id: Option<String>,
    pub asset_id: String,
    pub asset_name: String,
    pub title: String,
    pub due_at: String,
    pub completed_at: Option<String>,
    pub cost: Option<f64>,
    pub notes: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryWorkspace {
    pub source: &'static str,
    pub can_mutate: bool,
    pub message: Option<String>,
    pub clinics: Vec<InventoryClinicOption>,
    pub suppliers: Vec<InventorySupplierSummary>,
    pub item_groups: Vec<InventoryItemGroupSummary>,
    pub tags: Vec<InventoryTagSummary>,
    pub items: Vec<InventoryItemSummary>,
    pub movements: Vec<InventoryMovementSummary>,
    pub lots: Vec<InventoryLotSummary>,
    pub purchase_orders: Vec<PurchaseOrderSummary>,
    pub equipment_assets: Vec<EquipmentAssetSummary>,
    pub maintenance_tasks: Vec<MaintenanceTaskSummary>,
}

pub async fn inventory_workspace(
    State(state): State<AppState>,
    auth: AuthContext,
) -> ApiResult<Json<InventoryWorkspace>> {
    auth.require_view(ViewKey::Inventory)?;

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let db = state.pool.get().await?;
    let scope = Scope {
        db: &db,
        org_id,
        clinic_ids,
    };
    let clinics = load_clinics(&scope).await?;
    let suppliers = load_suppliers(&scope).await?;
    let item_groups = load_item_groups(&scope).await?;
    let tags = load_tags(&scope).await?;
    let items = load_items(&scope).await?;
    let movements = load_movements(&scope).await?;
    let lots = load_lots(&scope).await?;
    let purchase_orders = load_purchase_orders(&scope).await?;
    let equipment_assets = load_equipment(&scope).await?;
    let maintenance_tasks = load_maintenance_tasks(&scope).await?;

    let can_mutate = can_mutate_inventory(&auth);

    Ok(Json(InventoryWorkspace {
        source: "database",
        can_mutate,
        message: None,
        clinics,
        suppliers,
        item_groups,
        tags,
        items,
        movements,
        lots,
        purchase_orders,
        equipment_assets,
        maintenance_tasks,
    }))
}

/// Which records the screen shows.
struct Scope<'a> {
    db: &'a deadpool_postgres::Client,
    org_id: &'a String,
    clinic_ids: &'a Vec<String>,
}

async fn load_clinics(scope: &Scope<'_>) -> ApiResult<Vec<InventoryClinicOption>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
    } = *scope;
    let clinic_rows = db
        .query(
            r#"SELECT "id", "name"
               FROM "Clinic"
               WHERE "organizationId" = $1
                 AND "id" = ANY($2)
               ORDER BY "name" ASC"#,
            &[org_id, clinic_ids],
        )
        .await?;
    Ok(clinic_rows
        .into_iter()
        .map(|row| InventoryClinicOption {
            id: row.get(0),
            name: row.get(1),
        })
        .collect())
}

async fn load_suppliers(scope: &Scope<'_>) -> ApiResult<Vec<InventorySupplierSummary>> {
    let Scope { db, org_id, .. } = *scope;
    let supplier_rows = db
        .query(
            r#"SELECT "id", "code", "name", "phone", "email", "active"
               FROM "InventorySupplier"
               WHERE "organizationId" = $1
               ORDER BY "name" ASC"#,
            &[org_id],
        )
        .await?;
    Ok(supplier_rows
        .into_iter()
        .map(|row| InventorySupplierSummary {
            id: row.get(0),
            code: row.get(1),
            name: row.get(2),
            phone: row.get(3),
            email: row.get(4),
            active: row.get(5),
        })
        .collect())
}

async fn load_item_groups(scope: &Scope<'_>) -> ApiResult<Vec<InventoryItemGroupSummary>> {
    let Scope { db, org_id, .. } = *scope;
    let group_rows = db
        .query(
            r#"SELECT "id", "code", "name", "sortOrder", "active"
               FROM "InventoryItemGroup"
               WHERE "organizationId" = $1
               ORDER BY "sortOrder" ASC, "name" ASC"#,
            &[org_id],
        )
        .await?;
    Ok(group_rows
        .into_iter()
        .map(|row| InventoryItemGroupSummary {
            id: row.get(0),
            code: row.get(1),
            name: row.get(2),
            sort_order: row.get(3),
            active: row.get(4),
        })
        .collect())
}

async fn load_tags(scope: &Scope<'_>) -> ApiResult<Vec<InventoryTagSummary>> {
    let Scope { db, org_id, .. } = *scope;
    let tag_rows = db
        .query(
            r#"SELECT "id", "code", "name", "color", "sortOrder", "active"
               FROM "InventoryTag"
               WHERE "organizationId" = $1
               ORDER BY "sortOrder" ASC, "name" ASC"#,
            &[org_id],
        )
        .await?;
    Ok(tag_rows
        .into_iter()
        .map(|row| InventoryTagSummary {
            id: row.get(0),
            code: row.get(1),
            name: row.get(2),
            color: row.get(3),
            sort_order: row.get(4),
            active: row.get(5),
        })
        .collect())
}

async fn load_items(scope: &Scope<'_>) -> ApiResult<Vec<InventoryItemSummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
    } = *scope;
    let item_rows = db
        .query(
            r#"SELECT
                i."id",
                i."clinicId",
                i."supplierId",
                i."groupId",
                g."name",
                i."code",
                i."sku",
                i."name",
                i."category",
                i."unit",
                i."minimumStock"::double precision,
                i."onHandQuantity"::double precision,
                i."averageUnitCost"::double precision,
                i."lotTracked",
                i."active"
               FROM "InventoryItem" i
               LEFT JOIN "InventoryItemGroup" g ON g."id" = i."groupId"
               WHERE i."organizationId" = $1
                 AND (i."clinicId" IS NULL OR i."clinicId" = ANY($2))
               ORDER BY i."code" ASC"#,
            &[org_id, clinic_ids],
        )
        .await?;

    let item_ids: Vec<String> = item_rows.iter().map(|r| r.get(0)).collect();
    let mut tags_by_item: HashMap<String, Vec<InventoryTagSummary>> = HashMap::new();
    if !item_ids.is_empty() {
        let link_rows = db
            .query(
                r#"SELECT
                    l."itemId",
                    t."id",
                    t."code",
                    t."name",
                    t."color",
                    t."sortOrder",
                    t."active"
                   FROM "InventoryItemTag" l
                   JOIN "InventoryTag" t ON t."id" = l."tagId"
                   WHERE l."itemId" = ANY($1)
                     AND l."organizationId" = $2
                   ORDER BY t."sortOrder" ASC, t."name" ASC"#,
                &[&item_ids, org_id],
            )
            .await?;

        for row in link_rows {
            let item_id: String = row.get(0);
            tags_by_item
                .entry(item_id)
                .or_default()
                .push(InventoryTagSummary {
                    id: row.get(1),
                    code: row.get(2),
                    name: row.get(3),
                    color: row.get(4),
                    sort_order: row.get(5),
                    active: row.get(6),
                });
        }
    }

    Ok(item_rows
        .into_iter()
        .map(|row| {
            let id: String = row.get(0);
            let item_tags = tags_by_item.remove(&id).unwrap_or_default();
            InventoryItemSummary {
                id,
                clinic_id: row.get(1),
                supplier_id: row.get(2),
                group_id: row.get(3),
                group_name: row.get(4),
                code: row.get(5),
                sku: row.get(6),
                name: row.get(7),
                category: row.get(8),
                unit: row.get(9),
                minimum_stock: row.get(10),
                on_hand_quantity: row.get(11),
                average_unit_cost: row.get(12),
                lot_tracked: row.get(13),
                active: row.get(14),
                tags: item_tags,
            }
        })
        .collect())
}

async fn load_movements(scope: &Scope<'_>) -> ApiResult<Vec<InventoryMovementSummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
    } = *scope;
    let movement_rows = db
        .query(
            r#"SELECT
                m."id",
                m."clinicId",
                m."itemId",
                i."name",
                u."fullName",
                m."type"::text,
                m."quantity"::double precision,
                m."unitCost"::double precision,
                m."referenceType",
                m."referenceId",
                m."note",
                m."createdAt"
               FROM "InventoryMovement" m
               JOIN "InventoryItem" i ON i."id" = m."itemId"
               LEFT JOIN "User" u ON u."id" = m."performedById"
               WHERE m."organizationId" = $1
                 AND (m."clinicId" IS NULL OR m."clinicId" = ANY($2))
               ORDER BY m."createdAt" DESC
               LIMIT 100"#,
            &[org_id, clinic_ids],
        )
        .await?;
    Ok(movement_rows
        .into_iter()
        .map(|row| {
            let created_at = row.get::<_, PrimitiveDateTime>(11).assume_utc();
            InventoryMovementSummary {
                id: row.get(0),
                clinic_id: row.get(1),
                item_id: row.get(2),
                item_name: row.get(3),
                performed_by_name: row.get(4),
                movement_type: row.get(5),
                quantity: row.get(6),
                unit_cost: row.get(7),
                reference_type: row.get(8),
                reference_id: row.get(9),
                note: row.get(10),
                created_at: vietnam_datetime_short(created_at),
            }
        })
        .collect())
}

async fn load_lots(scope: &Scope<'_>) -> ApiResult<Vec<InventoryLotSummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
    } = *scope;
    let lot_rows = db
        .query(
            r#"SELECT
                l."id",
                l."clinicId",
                l."itemId",
                i."code",
                i."name",
                i."unit",
                l."lotNo",
                l."expiresAt",
                l."receivedAt",
                l."quantityOnHand"::double precision
               FROM "InventoryLot" l
               JOIN "InventoryItem" i ON i."id" = l."itemId"
               WHERE l."organizationId" = $1
                 AND (l."clinicId" IS NULL OR l."clinicId" = ANY($2))
               ORDER BY l."expiresAt" ASC NULLS LAST, l."receivedAt" DESC
               LIMIT 100"#,
            &[org_id, clinic_ids],
        )
        .await?;
    Ok(lot_rows
        .into_iter()
        .map(|row| {
            let expires_at = row
                .get::<_, Option<PrimitiveDateTime>>(7)
                .map(PrimitiveDateTime::assume_utc);
            let received_at = row.get::<_, PrimitiveDateTime>(8).assume_utc();
            InventoryLotSummary {
                id: row.get(0),
                clinic_id: row.get(1),
                item_id: row.get(2),
                item_code: row.get(3),
                item_name: row.get(4),
                item_unit: row.get(5),
                lot_no: row.get(6),
                expires_at: expires_at.map(vietnam_date_short),
                received_at: vietnam_date_short(received_at),
                quantity_on_hand: row.get(9),
            }
        })
        .collect())
}

async fn load_purchase_orders(scope: &Scope<'_>) -> ApiResult<Vec<PurchaseOrderSummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
    } = *scope;
    let po_rows = db
        .query(
            r#"SELECT
                po."id",
                po."clinicId",
                c."name",
                po."supplierId",
                s."name",
                po."poNo",
                po."status",
                po."orderedAt",
                po."expectedAt",
                po."receivedAt",
                po."totalAmount"::double precision
               FROM "PurchaseOrder" po
               JOIN "InventorySupplier" s ON s."id" = po."supplierId"
               LEFT JOIN "Clinic" c ON c."id" = po."clinicId"
               WHERE po."organizationId" = $1
                 AND (po."clinicId" IS NULL OR po."clinicId" = ANY($2))
               ORDER BY po."createdAt" DESC
               LIMIT 80"#,
            &[org_id, clinic_ids],
        )
        .await?;

    let po_ids: Vec<String> = po_rows.iter().map(|r| r.get(0)).collect();
    let mut lines_by_po: HashMap<String, Vec<PurchaseOrderLineSummary>> = HashMap::new();
    if !po_ids.is_empty() {
        let line_rows = db
            .query(
                r#"SELECT
                    l."purchaseOrderId",
                    l."id",
                    l."itemId",
                    i."code",
                    i."name",
                    l."quantity"::double precision,
                    l."unitCost"::double precision,
                    l."receivedQuantity"::double precision
                   FROM "PurchaseOrderLine" l
                   JOIN "InventoryItem" i ON i."id" = l."itemId"
                   WHERE l."purchaseOrderId" = ANY($1)
                   ORDER BY l."createdAt" ASC"#,
                &[&po_ids],
            )
            .await?;

        for row in line_rows {
            let po_id: String = row.get(0);
            lines_by_po
                .entry(po_id)
                .or_default()
                .push(PurchaseOrderLineSummary {
                    id: row.get(1),
                    item_id: row.get(2),
                    item_code: row.get(3),
                    item_name: row.get(4),
                    quantity: row.get(5),
                    unit_cost: row.get(6),
                    received_quantity: row.get(7),
                });
        }
    }

    Ok(po_rows
        .into_iter()
        .map(|row| {
            let id: String = row.get(0);
            let ordered_at = row
                .get::<_, Option<PrimitiveDateTime>>(7)
                .map(PrimitiveDateTime::assume_utc);
            let expected_at = row
                .get::<_, Option<PrimitiveDateTime>>(8)
                .map(PrimitiveDateTime::assume_utc);
            let received_at = row
                .get::<_, Option<PrimitiveDateTime>>(9)
                .map(PrimitiveDateTime::assume_utc);
            let lines = lines_by_po.remove(&id).unwrap_or_default();
            PurchaseOrderSummary {
                id,
                clinic_id: row.get(1),
                clinic_name: row.get(2),
                supplier_id: row.get(3),
                supplier_name: row.get(4),
                po_no: row.get(5),
                status: row.get(6),
                ordered_at: ordered_at.map(vietnam_date_short),
                expected_at: expected_at.map(vietnam_date_short),
                received_at: received_at.map(vietnam_date_short),
                total_amount: row.get(10),
                lines,
            }
        })
        .collect())
}

async fn load_equipment(scope: &Scope<'_>) -> ApiResult<Vec<EquipmentAssetSummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
    } = *scope;
    let asset_rows = db
        .query(
            r#"SELECT
                a."id",
                a."clinicId",
                a."code",
                a."name",
                a."category",
                a."serialNo",
                a."purchasedAt",
                a."cost"::double precision,
                a."warrantyEndsAt",
                a."status"::text
               FROM "EquipmentAsset" a
               WHERE a."organizationId" = $1
                 AND (a."clinicId" IS NULL OR a."clinicId" = ANY($2))
               ORDER BY a."status" ASC, a."code" ASC
               LIMIT 80"#,
            &[org_id, clinic_ids],
        )
        .await?;

    let asset_ids: Vec<String> = asset_rows.iter().map(|r| r.get(0)).collect();
    let mut open_tasks_by_asset: HashMap<String, Vec<OffsetDateTime>> = HashMap::new();
    if !asset_ids.is_empty() {
        let open_rows = db
            .query(
                r#"SELECT "assetId", "dueAt"
                   FROM (
                       SELECT
                           "assetId",
                           "dueAt",
                           ROW_NUMBER() OVER (PARTITION BY "assetId" ORDER BY "dueAt" ASC) AS rn
                       FROM "MaintenanceTask"
                       WHERE "assetId" = ANY($1)
                         AND "organizationId" = $2
                         AND "completedAt" IS NULL
                   ) ranked
                   WHERE rn <= 3
                   ORDER BY "assetId", rn ASC"#,
                &[&asset_ids, org_id],
            )
            .await?;

        for row in open_rows {
            let asset_id: String = row.get(0);
            let due_at = row.get::<_, PrimitiveDateTime>(1).assume_utc();
            open_tasks_by_asset
                .entry(asset_id)
                .or_default()
                .push(due_at);
        }
    }

    Ok(asset_rows
        .into_iter()
        .map(|row| {
            let id: String = row.get(0);
            let purchased_at = row
                .get::<_, Option<PrimitiveDateTime>>(6)
                .map(PrimitiveDateTime::assume_utc);
            let warranty_ends_at = row
                .get::<_, Option<PrimitiveDateTime>>(8)
                .map(PrimitiveDateTime::assume_utc);
            let raw_status: String = row.get(9);
            let open_tasks = open_tasks_by_asset.remove(&id).unwrap_or_default();
            let next_maintenance_at = open_tasks.first().copied().map(vietnam_date_short);
            let open_maintenance_count = open_tasks.len();

            EquipmentAssetSummary {
                id,
                clinic_id: row.get(1),
                code: row.get(2),
                name: row.get(3),
                category: row.get(4),
                serial_no: row.get(5),
                purchased_at: purchased_at.map(vietnam_date_short),
                purchased_at_iso: purchased_at.map(vietnam_date_key),
                cost: row.get(7),
                warranty_ends_at: warranty_ends_at.map(vietnam_date_short),
                warranty_ends_at_iso: warranty_ends_at.map(vietnam_date_key),
                status: normalize_asset_status_or_active(&raw_status).to_owned(),
                next_maintenance_at,
                open_maintenance_count,
            }
        })
        .collect())
}

async fn load_maintenance_tasks(scope: &Scope<'_>) -> ApiResult<Vec<MaintenanceTaskSummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
    } = *scope;
    let task_rows = db
        .query(
            r#"SELECT
                t."id",
                t."clinicId",
                t."assetId",
                a."name",
                t."title",
                t."dueAt",
                t."completedAt",
                t."cost"::double precision,
                t."notes"
               FROM "MaintenanceTask" t
               JOIN "EquipmentAsset" a ON a."id" = t."assetId"
               WHERE t."organizationId" = $1
                 AND t."completedAt" IS NULL
                 AND (t."clinicId" IS NULL OR t."clinicId" = ANY($2))
               ORDER BY t."dueAt" ASC
               LIMIT 80"#,
            &[org_id, clinic_ids],
        )
        .await?;
    Ok(task_rows
        .into_iter()
        .map(|row| {
            let due_at = row.get::<_, PrimitiveDateTime>(5).assume_utc();
            let completed_at = row
                .get::<_, Option<PrimitiveDateTime>>(6)
                .map(PrimitiveDateTime::assume_utc);
            MaintenanceTaskSummary {
                id: row.get(0),
                clinic_id: row.get(1),
                asset_id: row.get(2),
                asset_name: row.get(3),
                title: row.get(4),
                due_at: vietnam_date_short(due_at),
                completed_at: completed_at.map(vietnam_date_short),
                cost: row.get(7),
                notes: row.get(8),
            }
        })
        .collect())
}

fn normalize_asset_status_or_active(status: &str) -> &'static str {
    match status {
        "MAINTENANCE" => "MAINTENANCE",
        "RETIRED" => "RETIRED",
        "LOST" => "LOST",
        _ => "ACTIVE",
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::routes::pharmacy::workspace::PharmacyWorkspace;

    #[test]
    fn workspaces_serialize_exact_camel_case_fields() {
        let inv = InventoryWorkspace {
            source: "database",
            can_mutate: true,
            message: None,
            clinics: Vec::new(),
            suppliers: Vec::new(),
            item_groups: Vec::new(),
            tags: Vec::new(),
            items: Vec::new(),
            movements: vec![InventoryMovementSummary {
                id: "m1".to_owned(),
                clinic_id: Some("c1".to_owned()),
                item_id: "i1".to_owned(),
                item_name: "Gạc".to_owned(),
                performed_by_name: Some("Admin".to_owned()),
                movement_type: "PURCHASE".to_owned(),
                quantity: 10.0,
                unit_cost: Some(50_000.0),
                reference_type: None,
                reference_id: None,
                note: None,
                created_at: "09:00 1/1/26".to_owned(),
            }],
            lots: Vec::new(),
            purchase_orders: Vec::new(),
            equipment_assets: Vec::new(),
            maintenance_tasks: Vec::new(),
        };
        let iv = serde_json::to_value(&inv).unwrap();
        assert_eq!(iv["canMutate"], true);
        assert!(iv["itemGroups"].is_array());
        assert!(iv["purchaseOrders"].is_array());
        assert!(iv["equipmentAssets"].is_array());
        assert!(iv["maintenanceTasks"].is_array());
        assert_eq!(iv["movements"][0]["type"], "PURCHASE");
        assert!(iv["movements"][0].get("movementType").is_none());

        let pharm = PharmacyWorkspace {
            source: "database",
            can_mutate: false,
            message: None,
            patients: Vec::new(),
            medications: Vec::new(),
            templates: Vec::new(),
            prescriptions: Vec::new(),
        };
        let pv = serde_json::to_value(&pharm).unwrap();
        assert_eq!(pv["source"], "database");
        assert_eq!(pv["canMutate"], false);
        assert!(pv["medications"].is_array());
        assert!(pv["templates"].is_array());
        assert!(pv["prescriptions"].is_array());
    }
}
