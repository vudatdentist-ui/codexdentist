//! Taking stock out. What an item has on hand and what its lots hold go down together.
use crate::dates::start_of_today;
use crate::db::{generate_id, to_utc_primitive};
use crate::error::ApiResult;
use crate::input::{decimal_text, round_2};
use time::OffsetDateTime;
use tokio_postgres::Transaction;

/// Which lots are taken from, and in which order. The lot that expires first always goes first.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lots {
    /// Never an expired lot: what goes into a patient.
    Usable,
    /// Expired lots last.
    UsableFirst,
    /// Expired lots first: what is thrown away.
    ExpiredFirst,
}

pub(crate) struct StockOut<'a> {
    pub(crate) organization_id: &'a str,
    pub(crate) clinic_id: &'a str,
    pub(crate) item_id: &'a str,
    pub(crate) movement_type: &'a str,
    pub(crate) performed_by: Option<&'a str>,
    pub(crate) reference_type: Option<&'a str>,
    pub(crate) reference_id: Option<&'a str>,
    pub(crate) note: Option<&'a str>,
}

pub(crate) struct StockTaken {
    /// The first movement written, one per lot; none when there was nothing to take.
    pub(crate) movement_id: Option<String>,
    pub(crate) taken: f64,
    pub(crate) left: f64,
}

/// Takes up to `quantity`; stock never goes below zero. The caller holds the item's lock.
pub(crate) async fn take_stock(
    tx: &Transaction<'_>,
    out: StockOut<'_>,
    quantity: f64,
    lots: Lots,
    now: OffsetDateTime,
) -> ApiResult<StockTaken> {
    let now_p = to_utc_primitive(now);
    let on_hand: f64 = tx
        .query_one(
            r#"SELECT "onHandQuantity"::double precision FROM "InventoryItem"
               WHERE "id" = $1 AND "organizationId" = $2 FOR UPDATE"#,
            &[&out.item_id, &out.organization_id],
        )
        .await?
        .get(0);
    let rows = tx
        .query(
            r#"SELECT "id", "quantityOnHand"::double precision,
                      COALESCE("expiresAt" < $2, false) AS expired
               FROM "InventoryLot"
               WHERE "itemId" = $1 AND "quantityOnHand" > 0
               ORDER BY expired, "expiresAt" ASC NULLS LAST, "receivedAt" ASC
               FOR UPDATE"#,
            &[&out.item_id, &to_utc_primitive(start_of_today(now))],
        )
        .await?;
    let mut held: Vec<(String, f64, bool)> = rows
        .iter()
        .map(|row| (row.get(0), row.get(1), row.get(2)))
        .collect();

    let mut available = on_hand;
    match lots {
        Lots::Usable => {
            available -= held
                .iter()
                .filter(|lot| lot.2)
                .map(|lot| lot.1)
                .sum::<f64>();
            held.retain(|lot| !lot.2);
        }
        Lots::UsableFirst => {}
        Lots::ExpiredFirst => held.sort_by_key(|lot| !lot.2),
    }
    let taken = round_2(quantity.min(available).max(0.0));

    let mut movement_id = None;
    let mut remaining = taken;
    let sources = held
        .into_iter()
        .map(|(id, amount, _)| (Some(id), amount))
        .chain([(None, f64::INFINITY)]);
    for (lot_id, amount) in sources {
        let part = round_2(remaining.min(amount));
        if part <= 0.0 {
            break;
        }
        remaining = round_2(remaining - part);
        let part_text = decimal_text(part);
        let id = generate_id("imov_")?;
        tx.execute(
            r#"INSERT INTO "InventoryMovement"
                ("id", "organizationId", "clinicId", "itemId", "lotId", "performedById",
                 "type", "quantity", "referenceType", "referenceId", "note", "createdAt")
               VALUES (
                 $1, $2, $3, $4, $5, $6,
                 $7::text::"InventoryMovementType", $8::text::numeric, $9, $10, $11, $12
               )"#,
            &[
                &id,
                &out.organization_id,
                &out.clinic_id,
                &out.item_id,
                &lot_id,
                &out.performed_by,
                &out.movement_type,
                &part_text,
                &out.reference_type,
                &out.reference_id,
                &out.note,
                &now_p,
            ],
        )
        .await?;
        if let Some(lot_id) = lot_id {
            tx.execute(
                r#"UPDATE "InventoryLot"
                   SET "quantityOnHand" = "quantityOnHand" - $1::text::numeric, "updatedAt" = $2
                   WHERE "id" = $3"#,
                &[&part_text, &now_p, &lot_id],
            )
            .await?;
        }
        movement_id.get_or_insert(id);
    }

    if taken > 0.0 {
        tx.execute(
            r#"UPDATE "InventoryItem"
               SET "onHandQuantity" = "onHandQuantity" - $1::text::numeric, "updatedAt" = $2
               WHERE "id" = $3"#,
            &[&decimal_text(taken), &now_p, &out.item_id],
        )
        .await?;
    }
    Ok(StockTaken {
        movement_id,
        taken,
        left: round_2(on_hand - taken),
    })
}
