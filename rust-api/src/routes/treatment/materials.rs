use crate::db::{database_actor_id, generate_id};
use crate::error::ApiResult;
use crate::input::decimal_text;
use time::PrimitiveDateTime;
use tokio_postgres::Transaction;

#[allow(clippy::too_many_arguments)]
pub(super) async fn consume_service_materials(
    tx: &Transaction<'_>,
    organization_id: &str,
    clinic_id: &str,
    catalog_item_id: &str,
    service_code: &str,
    service_name: &str,
    progress_event_id: &str,
    progress_delta_percent: f64,
    performed_by_id: &str,
    now_p: PrimitiveDateTime,
) -> ApiResult<()> {
    let material_rows = tx
        .query(
            r#"SELECT
                m."inventoryItemId",
                m."name",
                m."quantity"::double precision,
                m."unit",
                i."name",
                i."unit",
                i."onHandQuantity"::double precision,
                i."minimumStock"::double precision
               FROM "ServiceMaterial" m
               LEFT JOIN "InventoryItem" i ON i."id" = m."inventoryItemId"
               WHERE m."serviceId" = $1
                 AND m."inventoryItemId" IS NOT NULL
                 AND m."quantity" IS NOT NULL"#,
            &[&catalog_item_id],
        )
        .await?;

    let performed_by = database_actor_id(performed_by_id);
    let movement_note = format!("{service_code} · {service_name}");

    for row in material_rows {
        let Some(item_id): Option<String> = row.get(0) else {
            continue;
        };
        let mat_name: String = row.get(1);
        let Some(mat_qty): Option<f64> = row.get(2) else {
            continue;
        };
        let mat_unit: Option<String> = row.get(3);
        let item_name: Option<String> = row.get(4);
        let item_unit: Option<String> = row.get(5);
        let on_hand: f64 = row.get::<_, Option<f64>>(6).unwrap_or(0.0);
        let min_stock: f64 = row.get::<_, Option<f64>>(7).unwrap_or(0.0);

        let quantity = (mat_qty * progress_delta_percent) / 100.0;
        if !quantity.is_finite() || quantity <= 0.0 {
            continue;
        }

        let lot_rows = tx
            .query(
                r#"SELECT "id", "quantityOnHand"::double precision
                   FROM "InventoryLot"
                   WHERE "itemId" = $1
                     AND "quantityOnHand" > 0
                   ORDER BY "expiresAt" ASC NULLS LAST, "receivedAt" ASC
                   FOR UPDATE"#,
                &[&item_id],
            )
            .await?;

        let mut remaining = quantity;
        for lot_row in lot_rows {
            if remaining <= 0.0 {
                break;
            }
            let lot_id: String = lot_row.get(0);
            let lot_qty: f64 = lot_row.get(1);
            let consumed = lot_qty.min(remaining);
            if consumed <= 0.0 {
                continue;
            }
            let mov_id = generate_id("imov_")?;
            let consumed_str = decimal_text(consumed);
            tx.execute(
                r#"INSERT INTO "InventoryMovement"
                    ("id", "organizationId", "clinicId", "itemId", "lotId",
                     "performedById", "type", "quantity", "referenceType",
                     "referenceId", "note", "createdAt")
                   VALUES (
                     $1, $2, $3, $4, $5,
                     $6, 'CONSUMPTION'::"InventoryMovementType", $7::text::numeric,
                     'TreatmentServiceProgressEvent', $8, $9, $10
                   )"#,
                &[
                    &mov_id,
                    &organization_id,
                    &clinic_id,
                    &item_id,
                    &lot_id,
                    &performed_by,
                    &consumed_str,
                    &progress_event_id,
                    &movement_note,
                    &now_p,
                ],
            )
            .await?;

            tx.execute(
                r#"UPDATE "InventoryLot"
                   SET "quantityOnHand" = "quantityOnHand" - $1::text::numeric,
                       "updatedAt" = $2
                   WHERE "id" = $3"#,
                &[&consumed_str, &now_p, &lot_id],
            )
            .await?;

            remaining -= consumed;
        }

        if remaining > 0.0 {
            let mov_id = generate_id("imov_")?;
            let rem_str = decimal_text(remaining);
            tx.execute(
                r#"INSERT INTO "InventoryMovement"
                    ("id", "organizationId", "clinicId", "itemId", "lotId",
                     "performedById", "type", "quantity", "referenceType",
                     "referenceId", "note", "createdAt")
                   VALUES (
                     $1, $2, $3, $4, NULL,
                     $5, 'CONSUMPTION'::"InventoryMovementType", $6::text::numeric,
                     'TreatmentServiceProgressEvent', $7, $8, $9
                   )"#,
                &[
                    &mov_id,
                    &organization_id,
                    &clinic_id,
                    &item_id,
                    &performed_by,
                    &rem_str,
                    &progress_event_id,
                    &movement_note,
                    &now_p,
                ],
            )
            .await?;
        }

        let qty_str = decimal_text(quantity);
        tx.execute(
            r#"UPDATE "InventoryItem"
               SET "onHandQuantity" = "onHandQuantity" - $1::text::numeric,
                   "updatedAt" = $2
               WHERE "id" = $3"#,
            &[&qty_str, &now_p, &item_id],
        )
        .await?;

        let next_on_hand = on_hand - quantity;
        if next_on_hand <= min_stock {
            let work_item_id = generate_id("wi_")?;
            let priority = if next_on_hand <= 0.0 {
                "high"
            } else {
                "medium"
            };
            let title = format!("Low stock: {}", item_name.as_deref().unwrap_or(&mat_name));
            let unit = item_unit.as_deref().or(mat_unit.as_deref()).unwrap_or("");
            let detail = format!("{next_on_hand:.2}/{min_stock:.2} {unit}")
                .trim()
                .to_owned();

            tx.execute(
                r#"INSERT INTO "WorkItem"
                    ("id", "organizationId", "clinicId", "sourceKind", "sourceId",
                     "priority", "status", "title", "detail", "createdAt", "updatedAt")
                   VALUES ($1, $2, $3, 'inventory', $4, $5, 'OPEN', $6, $7, $8, $8)"#,
                &[
                    &work_item_id,
                    &organization_id,
                    &clinic_id,
                    &item_id,
                    &priority,
                    &title,
                    &detail,
                    &now_p,
                ],
            )
            .await?;
        }
    }

    Ok(())
}
