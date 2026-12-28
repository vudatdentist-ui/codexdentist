use crate::db::{database_actor_id, generate_id, lock_resources_ordered, to_utc_primitive};
use crate::error::ApiResult;
use crate::input::round_2;
use crate::routes::inventory::stock::{Lots, StockOut, take_stock};
use time::OffsetDateTime;
use tokio_postgres::Transaction;

/// The treatment that used the materials and how far it got.
pub(super) struct MaterialUse<'a> {
    pub(super) organization_id: &'a str,
    pub(super) clinic_id: &'a str,
    pub(super) catalog_item_id: &'a str,
    pub(super) service_code: &'a str,
    pub(super) service_name: &'a str,
    pub(super) progress_event_id: &'a str,
    pub(super) from_percent: f64,
    pub(super) to_percent: f64,
    pub(super) performed_by_id: &'a str,
}

/// Takes what the treatment used out of its own clinic's stock. A service is shared by all
/// clinics, so a material kept elsewhere stands for the item of the same name here. Treatment is
/// never held up by the stock count: what is not there is not taken, and a task asks for more.
pub(super) async fn consume_service_materials(
    tx: &Transaction<'_>,
    treatment: MaterialUse<'_>,
    now: OffsetDateTime,
) -> ApiResult<()> {
    let materials = tx
        .query(
            r#"SELECT here."id", here."name", here."unit", here."minimumStock"::double precision,
                      m."quantity"::double precision
               FROM "ServiceMaterial" m
               JOIN "InventoryItem" named ON named."id" = m."inventoryItemId"
               JOIN LATERAL (
                   SELECT i."id", i."name", i."unit", i."minimumStock"
                   FROM "InventoryItem" i
                   WHERE i."organizationId" = $2
                     AND (i."clinicId" IS NULL OR i."clinicId" = $3)
                     AND (
                         i."id" = named."id"
                         OR (
                             i."active"
                             AND lower(i."name") = lower(named."name")
                             AND i."unit" = named."unit"
                         )
                     )
                   ORDER BY i."id" <> named."id", i."clinicId" IS NULL, i."createdAt"
                   LIMIT 1
               ) here ON true
               WHERE m."serviceId" = $1
                 AND m."organizationId" = $2
                 AND m."quantity" > 0
               ORDER BY here."id""#,
            &[
                &treatment.catalog_item_id,
                &treatment.organization_id,
                &treatment.clinic_id,
            ],
        )
        .await?;

    let item_ids: Vec<String> = materials.iter().map(|row| row.get(0)).collect();
    let locks: Vec<(&str, &str)> = item_ids
        .iter()
        .map(|id| ("inventory_item", id.as_str()))
        .collect();
    lock_resources_ordered(tx, &locks).await?;

    let note = format!("{} · {}", treatment.service_code, treatment.service_name);
    for row in &materials {
        let item_id: String = row.get(0);
        let name: String = row.get(1);
        let unit: String = row.get(2);
        let minimum: f64 = row.get(3);
        let per_service: f64 = row.get(4);
        // Rounded at both ends, so that many small steps add up to exactly one service.
        let quantity = round_2(
            round_2(per_service * treatment.to_percent / 100.0)
                - round_2(per_service * treatment.from_percent / 100.0),
        );
        if quantity <= 0.0 {
            continue;
        }
        let out = StockOut {
            organization_id: treatment.organization_id,
            clinic_id: treatment.clinic_id,
            item_id: &item_id,
            movement_type: "CONSUMPTION",
            performed_by: database_actor_id(treatment.performed_by_id),
            reference_type: Some("TreatmentServiceProgressEvent"),
            reference_id: Some(treatment.progress_event_id),
            note: Some(&note),
        };
        let stock = take_stock(tx, out, quantity, Lots::Usable, now).await?;
        if stock.left <= minimum || stock.taken < quantity {
            let short = stock.taken < quantity || stock.left <= 0.0;
            let detail = format!("{:.2}/{minimum:.2} {unit}", stock.left);
            ask_for_stock(tx, &treatment, &item_id, &name, detail.trim(), short, now).await?;
        }
    }
    Ok(())
}

/// One open task per item; it keeps the latest count.
async fn ask_for_stock(
    tx: &Transaction<'_>,
    treatment: &MaterialUse<'_>,
    item_id: &str,
    name: &str,
    detail: &str,
    short: bool,
    now: OffsetDateTime,
) -> ApiResult<()> {
    let now_p = to_utc_primitive(now);
    let priority = if short { "high" } else { "medium" };
    let updated = tx
        .execute(
            r#"UPDATE "WorkItem"
               SET "priority" = $1, "detail" = $2, "updatedAt" = $3
               WHERE "organizationId" = $4
                 AND "sourceKind" = 'inventory'
                 AND "sourceId" = $5
                 AND "status" = 'OPEN'"#,
            &[
                &priority,
                &detail,
                &now_p,
                &treatment.organization_id,
                &item_id,
            ],
        )
        .await?;
    if updated > 0 {
        return Ok(());
    }
    let id = generate_id("wi_")?;
    let title = format!("Low stock: {name}");
    tx.execute(
        r#"INSERT INTO "WorkItem"
            ("id", "organizationId", "clinicId", "sourceKind", "sourceId",
             "priority", "status", "title", "detail", "createdAt", "updatedAt")
           VALUES ($1, $2, $3, 'inventory', $4, $5, 'OPEN', $6, $7, $8, $8)"#,
        &[
            &id,
            &treatment.organization_id,
            &treatment.clinic_id,
            &item_id,
            &priority,
            &title,
            &detail,
            &now_p,
        ],
    )
    .await?;
    Ok(())
}
