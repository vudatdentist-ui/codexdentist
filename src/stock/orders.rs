use super::{Stock, units};
use crate::{Failure, Markup, Result, auth, html, patients::money};
use tokio_postgres::{Row, Transaction};

pub(crate) async fn panel(
    tx: &Transaction<'_>,
    a: &auth::Actor,
    suppliers: &[Row],
) -> Result<Markup> {
    let items=tx.query(r#"SELECT id,code,name,unit FROM "InventoryItem" WHERE "organizationId"=$1 AND "clinicId"=$2 AND active ORDER BY name,code"#,&[&a.org,&a.clinic]).await?;
    let orders=tx.query(r#"SELECT o.id,o."poNo",s.name,i.name,l.quantity::text,l."receivedQuantity"::text,
 (l.quantity-l."receivedQuantity")::text,i.unit,i."lotTracked",(l.quantity*l."unitCost")::bigint,to_char(o."expectedAt"+interval '7 hours','DD/MM/YYYY')
 FROM "PurchaseOrder" o JOIN "InventorySupplier" s ON s.id=o."supplierId" AND s."organizationId"=$1
 JOIN "PurchaseOrderLine" l ON l."purchaseOrderId"=o.id JOIN "InventoryItem" i ON i.id=l."itemId" AND i."organizationId"=$1 AND i."clinicId"=$2
 WHERE o."organizationId"=$1 AND o."clinicId"=$2 AND o.status IN ('ORDERED','PARTIAL')
 AND l.quantity>l."receivedQuantity" ORDER BY o."expectedAt",o."createdAt",o.id"#,&[&a.org,&a.clinic]).await?;
    Ok(html! {
    details.panel{
    summary{"Đơn mua hàng · " (orders.len()) " đang chờ nhận"}
    div.split{
    section{
    h2{"Đặt hàng"}
    @if items.is_empty()||suppliers.is_empty(){p{"Thêm nhà cung cấp và vật tư cho chi nhánh để đặt hàng."}}
    @else{
    form.stack method="post" action="/inventory"{
    input type="hidden" name="id" value=(auth::id()?);
    label{"Nhà cung cấp" select name="supplier" required{
    @for s in suppliers{option value=(s.get::<_,&str>(0)){(s.get::<_,&str>(1))}}
    }}
    label{"Vật tư" select name="item" required{
    @for i in items{option value=(i.get::<_,&str>(0)){(i.get::<_,&str>(1)) " · " (i.get::<_,&str>(2)) " (" (i.get::<_,&str>(3)) ")"}}
    }}
    label{"Số lượng" input name="quantity" type="number" min="0.01" step="0.01" required;}
    label{"Đơn giá (₫)" input name="cost" type="number" min="0" step="0.01" required;}
    label{"Ngày dự kiến nhận" input name="expected" type="date";}
    button name="op" value="order"{"Tạo đơn mua hàng"}
    }}}
    section{
    h2{"Nhận hàng"}
    @if orders.is_empty(){small{"Không có đơn chờ nhận."}}
    @for r in orders{
    details.note{
    summary{(r.get::<_,&str>(1)) " · " (r.get::<_,&str>(3))}
    p{(r.get::<_,&str>(2)) " · " (money(r.get(9)))}
    small{"Đã nhận " (r.get::<_,&str>(5)) " / " (r.get::<_,&str>(4)) " " (r.get::<_,&str>(7))
    @if let Some(date)=r.get::<_,Option<&str>>(10){" · Dự kiến " (date)}}
    form.stack method="post" action="/inventory"{
    input type="hidden" name="order" value=(r.get::<_,&str>(0));
    input type="hidden" name="id" value=(auth::id()?);
    input type="hidden" name="remaining" value=(r.get::<_,&str>(6));
    label{"Số lượng nhận lần này" input type="number" name="quantity" min="0.01" step="0.01" max=(r.get::<_,&str>(6)) value=(r.get::<_,&str>(6)) required;}
    label{"Số lô" input name="lot" maxlength="80" required[r.get::<_,bool>(8)];}
    label{"Hạn sử dụng" input name="expires" type="date";}
    button name="op" value="receive"{"Xác nhận nhập kho"}
    }
    }}
    }
    }}
    })
}

pub(super) async fn create(tx: &Transaction<'_>, a: &auth::Actor, f: &Stock) -> Result<u64> {
    let qty = units(&f.quantity)?;
    let cost = units(&f.cost)?;
    if qty == 0 || i128::from(qty) * i128::from(cost) > 99_999_999_999_900 {
        return Err(Failure::Invalid);
    }
    if !f.expected.is_empty()
        && !tx
            .query_one(
                "SELECT $1::text ~ '^[0-9]{4}-[0-9]{2}-[0-9]{2}$' AND pg_input_is_valid($1,'date')",
                &[&f.expected],
            )
            .await?
            .get::<_, bool>(0)
    {
        return Err(Failure::Invalid);
    }
    tx.query_opt(r#"SELECT i.id FROM "InventoryItem" i JOIN "InventorySupplier" s ON s.id=$4 AND s."organizationId"=$1 AND s.active
 WHERE i."organizationId"=$1 AND i."clinicId"=$2 AND i.id=$3 AND i.active FOR SHARE OF i"#,&[&a.org,&a.clinic,&f.item,&f.supplier]).await?.ok_or(Failure::Forbidden)?;
    let no = crate::billing::number(tx, &a.org, "PO").await?;
    if tx.execute(r#"INSERT INTO "PurchaseOrder"(id,"organizationId","clinicId","supplierId","poNo",status,"orderedAt","expectedAt","totalAmount","updatedAt")
 VALUES($1,$2,$3,$4,$5,'ORDERED',now(),nullif($6,'')::date-interval '7 hours',$7::bigint::numeric*$8::bigint/10000,now()) ON CONFLICT DO NOTHING"#,
 &[&f.id,&a.org,&a.clinic,&f.supplier,&no,&f.expected,&qty,&cost]).await?!=1{return Err(Failure::Stale)}
    Ok(tx.execute(r#"INSERT INTO "PurchaseOrderLine"(id,"purchaseOrderId","itemId",quantity,"unitCost","updatedAt")
 VALUES($1,$2,$3,$4::bigint/100.0,$5::bigint/100.0,now())"#,&[&auth::id()?,&f.id,&f.item,&qty,&cost]).await?)
}

pub(super) async fn receive(tx: &Transaction<'_>, a: &auth::Actor, f: &mut Stock) -> Result<()> {
    let qty = units(&f.quantity)?;
    let remain = units(&f.remaining)?;
    if qty == 0 || qty > remain {
        return Err(Failure::Stale);
    }
    let order=tx.query_opt(r#"SELECT "poNo",status FROM "PurchaseOrder" WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 FOR UPDATE"#,&[&f.order,&a.org,&a.clinic]).await?.ok_or(Failure::Forbidden)?;
    if !matches!(order.get::<_, &str>(1), "ORDERED" | "PARTIAL") {
        return Err(Failure::Stale);
    }
    let lines=tx.query(r#"SELECT id,"itemId","unitCost"::text FROM "PurchaseOrderLine" WHERE "purchaseOrderId"=$1 AND quantity>"receivedQuantity" FOR UPDATE"#,&[&f.order]).await?;
    let [line] = lines.as_slice() else {
        return Err(Failure::Stale);
    };
    // Preserve the original ledger date for quantities received before itemized movements.
    if order.get::<_, &str>(1) == "PARTIAL" {
        tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
        SELECT $1,$2,$3,'inventory.opening_receipt','PurchaseOrder',o.id,
            jsonb_build_object('amount',v.unrecorded,'occurredAt',coalesce(o."receivedAt",o."updatedAt"))
        FROM "PurchaseOrder" o CROSS JOIN LATERAL (
            SELECT sum(l."receivedQuantity"*l."unitCost")-coalesce((
                SELECT sum(m.quantity*m."unitCost") FROM "InventoryMovement" m
                WHERE m."referenceType"='PurchaseOrder' AND m."referenceId"=o.id AND m.type='PURCHASE'
                AND m."organizationId"=$2 AND m."clinicId"=$5),0) unrecorded
            FROM "PurchaseOrderLine" l WHERE l."purchaseOrderId"=o.id
        ) v WHERE o.id=$4 AND o."organizationId"=$2 AND o."clinicId"=$5 AND v.unrecorded>0
        AND NOT EXISTS(SELECT FROM "AuditLog" WHERE "organizationId"=$2 AND "entityId"=$4 AND action='inventory.opening_receipt')"#,
        &[&auth::id()?,&a.org,&a.user,&f.order,&a.clinic]).await?;
    }
    f.item = line.get(1);
    f.cost = line.get(2);
    f.note = order.get(0);
    f.kind = "PURCHASE".into();
    if tx.execute(r#"UPDATE "PurchaseOrderLine" SET "receivedQuantity"="receivedQuantity"+$2::bigint/100.0,"updatedAt"=now()
 WHERE id=$1 AND (quantity-"receivedQuantity")*100=$3::bigint"#,&[&line.get::<_,&str>(0),&qty,&remain]).await?!=1{return Err(Failure::Stale)}
    tx.execute(
        r#"UPDATE "PurchaseOrder" SET status=CASE WHEN $2 THEN 'RECEIVED' ELSE 'PARTIAL' END,
 "receivedAt"=CASE WHEN $2 THEN now() END,"updatedAt"=now() WHERE id=$1"#,
        &[&f.order, &(qty == remain)],
    )
    .await?;
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
 VALUES($1,$2,$3,'inventory.purchase_order_received','PurchaseOrder',$4,jsonb_build_object('movementId',$5::text,'quantity',$6::bigint/100.0,'lotNo',$7::text))"#,&[&auth::id()?,&a.org,&a.user,&f.order,&f.id,&qty,&f.lot.trim()]).await?;
    Ok(())
}
