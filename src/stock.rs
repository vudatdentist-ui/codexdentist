use crate::{
    Failure, Form, HeaderMap, Markup, Pool, Redirect, Result, State, auth, html, inventory,
};
use serde::Deserialize;
pub(crate) mod catalog;
pub(crate) mod orders;
use tokio_postgres::Row;

pub fn setup(suppliers: &[Row]) -> Result<Markup> {
    Ok(html! {
        details.panel{summary{"Thêm vật tư hoặc nhà cung cấp"}
            div.split{
                form.stack method="post" action="/inventory"{
                    h3{"Vật tư mới"}
                    input type="hidden" name="id" value=(auth::id()?);
                    label{"Mã" input name="code" maxlength="60" required;}
                    label{"Tên vật tư" input name="name" maxlength="180" required;}
                    label{"Nhóm" input name="category" maxlength="100" required;}
                    label{"Đơn vị" input name="unit" maxlength="40" required;}
                    label{"Tồn tối thiểu" input type="number" name="minimum" value="0" step="0.01" min="0" required;}
                    label{"Nhà cung cấp" select name="supplier"{option value=""{"Chưa chọn"} @for r in suppliers{
                        option value=(r.get::<_,&str>(0)){(r.get::<_,&str>(1))}
                    }}}
                    label.confirm{input type="checkbox" name="tracked" value="yes";"Theo dõi theo lô"}
                    button name="op" value="item"{"Thêm vật tư"}
                }
                form.stack method="post" action="/inventory"{
                    h3{"Nhà cung cấp mới"}
                    input type="hidden" name="id" value=(auth::id()?);
                    label{"Mã" input name="code" maxlength="60" required;}
                    label{"Tên nhà cung cấp" input name="name" maxlength="180" required;}
                    label{"Điện thoại" input name="phone" maxlength="32";}
                    label{"Email" input type="email" name="email" maxlength="254";}
                    button name="op" value="supplier"{"Thêm nhà cung cấp"}
                }
            }
        }
    })
}
const TYPES: [&str; 7] = [
    "PURCHASE",
    "TRANSFER_IN",
    "TRANSFER_OUT",
    "CONSUMPTION",
    "ADJUSTMENT",
    "WASTE",
    "RETURN",
];
pub fn movement(id: &str) -> Result<Markup> {
    Ok(
        html! {details{summary{"Ghi biến động"} form.stack method="post" action="/inventory"{
            input type="hidden" name="id" value=(auth::id()?);
            input type="hidden" name="item" value=(id);
            label{"Loại" select name="kind"{@for k in TYPES{option value=(k){(inventory::movement(k))}}}}
            label{"Số lượng" input name="quantity" type="number" min="0.01" step="0.01" required;}
            label{"Đơn giá (₫)" input name="cost" type="number" min="0" step="0.01";}
            label{"Số lô" input name="lot" maxlength="80";}
            label{"Hạn dùng của lô" input name="expires" type="date";}
            label{"Ghi chú" input name="note" maxlength="300";}
            small{"Điều chỉnh chỉ ghi nhận biến động, không đổi tồn kho."}
            button name="op" value="movement"{"Lưu biến động"}
        }}},
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Op {
    Order,
    Receive,
    Item,
    Supplier,
    Movement,
}
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Stock {
    op: Option<Op>,
    expected: String,
    order: String,
    remaining: String,
    id: String,
    code: String,
    name: String,
    phone: String,
    email: String,
    category: String,
    unit: String,
    supplier: String,
    minimum: String,
    tracked: String,
    item: String,
    kind: String,
    quantity: String,
    cost: String,
    lot: String,
    expires: String,
    note: String,
}
pub(crate) fn units(value: &str) -> Result<i64> {
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    if whole.is_empty()
        || whole.len() > 10
        || fraction.len() > 2
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|v| v.is_ascii_digit())
    {
        return Err(Failure::Invalid);
    }
    format!("{whole}{fraction:0<2}")
        .parse()
        .map_err(|_| Failure::Invalid)
}

pub async fn save(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(mut f): Form<Stock>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !inventory::allowed(&a) {
        return Err(Failure::Forbidden);
    }
    if f.id.len() != 64
        || !f.id.bytes().all(|b| b.is_ascii_hexdigit())
        || f.note.chars().count() > 300
        || f.lot.chars().count() > 80
    {
        return Err(Failure::Invalid);
    }
    let name = f.name.trim();
    let code = f.code.trim().to_uppercase();
    let op = f.op.take().ok_or(Failure::Invalid)?;
    if matches!(op, Op::Item | Op::Supplier)
        && (name.is_empty()
            || name.chars().count() > 180
            || code.is_empty()
            || code.chars().count() > 60)
    {
        return Err(Failure::Invalid);
    }
    let tx = db.transaction().await?;
    let (count, entity, action) = match op {
        Op::Supplier => {
            if f.phone.len() > 32 || f.email.len() > 254 {
                return Err(Failure::Invalid);
            }
            (tx.execute(r#"INSERT INTO "InventorySupplier"(id,"organizationId",code,name,phone,email,"updatedAt")
            VALUES($1,$2,$3,$4,nullif($5,''),nullif($6,''),now()) ON CONFLICT DO NOTHING"#,&[&f.id,&a.org,&code,&name,&f.phone.trim(),&f.email.trim()]).await?,"InventorySupplier","inventory.supplier_created")
        }
        Op::Item => {
            if f.category.trim().is_empty()
                || f.unit.trim().is_empty()
                || f.category.chars().count() > 100
                || f.unit.chars().count() > 40
            {
                return Err(Failure::Invalid);
            }
            if !f.supplier.is_empty()&&tx.query_opt(r#"SELECT id FROM "InventorySupplier" WHERE id=$1 AND "organizationId"=$2 AND active"#,&[&f.supplier,&a.org]).await?.is_none(){return Err(Failure::Forbidden)}
            (tx.execute(r#"INSERT INTO "InventoryItem"(id,"organizationId","clinicId",code,name,category,unit,"minimumStock","supplierId","lotTracked","updatedAt")
            VALUES($1,$2,$3,$4,$5,$6,$7,$8::bigint/100.0,nullif($9,''),$10,now()) ON CONFLICT DO NOTHING"#,
            &[&f.id,&a.org,&a.clinic,&code,&name,&f.category.trim(),&f.unit.trim(),&units(&f.minimum)?,&f.supplier,&(f.tracked=="yes")]).await?,"InventoryItem","inventory.item_created")
        }
        Op::Order => (
            orders::create(&tx, &a, &f).await?,
            "PurchaseOrder",
            "inventory.purchase_order_created",
        ),
        Op::Movement | Op::Receive => {
            let receiving = matches!(op, Op::Receive);
            if receiving {
                orders::receive(&tx, &a, &mut f).await?;
            }
            let reference = receiving.then_some(&f.order);
            let qty = units(&f.quantity)?;
            let cost = if f.cost.is_empty() {
                None
            } else {
                Some(units(&f.cost)?)
            };
            if !TYPES.contains(&f.kind.as_str()) || qty == 0 {
                return Err(Failure::Invalid);
            }
            let delta = match f.kind.as_str() {
                "PURCHASE" | "TRANSFER_IN" | "RETURN" => qty,
                "ADJUSTMENT" => 0,
                _ => -qty,
            };
            let item=tx.query_opt(r#"SELECT "lotTracked" FROM "InventoryItem" WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 AND active FOR UPDATE"#,&[&f.item,&a.org,&a.clinic]).await?.ok_or(Failure::Forbidden)?;
            let lot = f.lot.trim();
            let batch = if lot.is_empty() {
                if item.get::<_, bool>(0)
                    || !f.expires.is_empty()
                    || tx
                        .query_opt(
                            r#"SELECT id FROM "InventoryLot" WHERE "itemId"=$1 LIMIT 1"#,
                            &[&f.item],
                        )
                        .await?
                        .is_some()
                {
                    return Err(Failure::Invalid);
                }
                None
            } else {
                if !f.expires.is_empty()&&!tx.query_one("SELECT $1::text ~ '^[0-9]{4}-[0-9]{2}-[0-9]{2}$' AND pg_input_is_valid($1,'date')",&[&f.expires]).await?.get::<_,bool>(0){return Err(Failure::Invalid)}
                if delta > 0 {
                    tx.execute(r#"INSERT INTO "InventoryLot"(id,"organizationId","clinicId","itemId","lotNo","expiresAt","quantityOnHand","updatedAt")
                    VALUES($1,$2,$3,$4,$5,nullif($6,'')::date+interval '17 hours'-interval '1 millisecond',0,now()) ON CONFLICT DO NOTHING"#,&[&auth::id()?,&a.org,&a.clinic,&f.item,&lot,&f.expires]).await?;
                }
                Some(tx.query_opt(r#"UPDATE "InventoryLot" SET "quantityOnHand"="quantityOnHand"+$5::bigint/100.0,"updatedAt"=now()
                WHERE "organizationId"=$1 AND "clinicId"=$2 AND "itemId"=$3 AND "lotNo"=$4 AND "quantityOnHand"*100+$5::bigint BETWEEN 0 AND 999999999999
                AND ($6='' OR ("expiresAt"+interval '7 hours')::date=nullif($6,'')::date)
                AND ($7::text<>'CONSUMPTION' OR "expiresAt" IS NULL OR "expiresAt">now()) RETURNING id"#,
                &[&a.org,&a.clinic,&f.item,&lot,&delta,&f.expires,&f.kind]).await?.ok_or(Failure::Stale)?.get::<_,String>(0))
            };
            if tx.execute(r#"UPDATE "InventoryItem" SET "onHandQuantity"="onHandQuantity"+$2::bigint/100.0,
            "averageUnitCost"=coalesce($3::bigint/100.0,"averageUnitCost"),"updatedAt"=now()
            WHERE id=$1 AND "onHandQuantity"*100+$2::bigint BETWEEN 0 AND 999999999999"#,&[&f.item,&delta,&cost]).await?!=1{return Err(Failure::Stale)}
            (tx.execute(r#"INSERT INTO "InventoryMovement"(id,"organizationId","clinicId","itemId","lotId","performedById",type,quantity,"unitCost",note,"referenceId","referenceType")
            VALUES($1,$2,$3,$4,$5,$6,$7::text::"InventoryMovementType",$8::bigint/100.0,$9::bigint/100.0,nullif($10,''),$11,CASE WHEN $11::text IS NOT NULL THEN 'PurchaseOrder' END) ON CONFLICT DO NOTHING"#,&[&f.id,&a.org,&a.clinic,&f.item,&batch,&a.user,&f.kind,&qty,&cost,&f.note.trim(),&reference]).await?,"InventoryMovement","inventory.movement_recorded")
        }
    };
    if count != 1 {
        return Err(Failure::Stale);
    }
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId") VALUES($1,$2,$3,$4,$5,$6)"#,&[&auth::id()?,&a.org,&a.user,&action,&entity,&f.id]).await?;
    tx.commit().await?;
    Ok(Redirect::to("/inventory"))
}

#[cfg(test)]
mod tests {
    use super::units;
    #[test]
    fn exact_hundredths() {
        assert_eq!(units("1.2").unwrap(), 120);
        assert_eq!(units("0.01").unwrap(), 1);
        for invalid in ["-1", "1.003", "NaN", "1e3", "10000000000"] {
            assert!(units(invalid).is_err())
        }
    }
}
