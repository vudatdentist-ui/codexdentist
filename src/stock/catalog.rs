use crate::{
    Failure, Form, HeaderMap, Markup, Pool, Redirect, Result, State, auth, html, inventory,
    stock::units, views,
};
use axum::extract::Query;
use std::collections::HashMap;
use tokio_postgres::{Row, Transaction};

const STATES: [(&str, &str); 4] = [
    ("ACTIVE", "Đang sử dụng"),
    ("MAINTENANCE", "Bảo trì"),
    ("RETIRED", "Ngừng sử dụng"),
    ("LOST", "Thất lạc"),
];
const URL: &str = "/inventory/catalog";
type Fields = HashMap<String, String>;
fn value<'a>(f: &'a Fields, key: &str) -> &'a str {
    f.get(key).map_or("", |s| s.trim())
}

fn identity(id: &str, op: &str) -> Markup {
    html! {input type="hidden" name="id" value=(id);input type="hidden" name="op" value=(op);}
}
fn asset(row: Option<&Row>) -> Result<Markup> {
    let id = auth::id()?;
    let text = |n: usize| {
        row.and_then(|r| r.get::<_, Option<&str>>(n))
            .unwrap_or_default()
    };
    Ok(html! {
    form.stack method="post" action=(URL){
    (identity(if row.is_some(){text(0)}else{&id},"asset"))
    input type="hidden" name="version" value=(text(1));
    @for (n,label,key) in [(2,"Mã thiết bị","code"),(3,"Tên thiết bị","name"),(4,"Loại thiết bị","category"),(5,"Số sê-ri","serial")]{
    label{(label) input name=(key) value=(text(n)) required[n!=5] maxlength="120";}
    }
    label{"Giá mua (₫)" input type="number" name="cost" min="0" step="0.01" value=(text(6));}
    label{"Ngày mua" input type="date" name="purchased" value=(text(7));}
    label{"Hết bảo hành" input type="date" name="warranty" value=(text(8));}
    label{"Trạng thái" select name="status"{@for (key,label) in STATES{option selected[text(9)==key] value=(key){(label)}}}}
    button{"Lưu thiết bị"}
    }
    })
}

pub async fn index(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Query(f): Query<Fields>,
) -> Result<Markup> {
    let db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !inventory::allowed(&a) {
        return Err(Failure::Forbidden);
    }
    let labels=db.query(r#"SELECT id,name,'group' AS kind FROM "InventoryItemGroup" WHERE "organizationId"=$1 AND active
 UNION ALL SELECT id,name,'tag' FROM "InventoryTag" WHERE "organizationId"=$1 AND active
 UNION ALL SELECT id,name,'supplier' FROM "InventorySupplier" WHERE "organizationId"=$1 AND active ORDER BY name"#,&[&a.org]).await?;
    let items=db.query(r#"SELECT id,code,name FROM "InventoryItem" WHERE "organizationId"=$1 AND "clinicId"=$2 AND active ORDER BY name,code"#,&[&a.org,&a.clinic]).await?;
    let selected = value(&f, "item");
    let item = if selected.is_empty() {
        None
    } else {
        Some(db.query_opt(r#"SELECT i.xmin::text,i.name,i.category,i.unit,i."minimumStock"::text,i."averageUnitCost"::text,
 i."lotTracked",i."supplierId",i."groupId",ARRAY(SELECT t."tagId" FROM "InventoryItemTag" t WHERE t."itemId"=i.id AND t."organizationId"=$1)
 FROM "InventoryItem" i WHERE i."organizationId"=$1 AND i."clinicId"=$2 AND i.id=$3 AND i.active"#,&[&a.org,&a.clinic,&selected]).await?.ok_or(Failure::Forbidden)?)
    };
    let assets=db.query(r#"SELECT id,xmin::text,code,name,category,"serialNo",cost::text,to_char("purchasedAt"+interval '7 hours','YYYY-MM-DD'),
 to_char("warrantyEndsAt"+interval '7 hours','YYYY-MM-DD'),status::text,"clinicId" IS NULL FROM "EquipmentAsset"
 WHERE "organizationId"=$1 AND ("clinicId"=$2 OR "clinicId" IS NULL) ORDER BY name,code"#,&[&a.org,&a.clinic]).await?;
    Ok(views::workspace(
        &a,
        "Danh mục kho và thiết bị",
        html! {
        a href="/inventory"{"Về kho vật tư"}
        div.split{
        section.panel.stack{
        h2{"Vật tư chi nhánh"}
        @if !items.is_empty(){
        form.stack method="get" action=(URL){
        label{"Chọn vật tư" select name="item"{@for i in items{option value=(i.get::<_,&str>(0)) selected[i.get::<_,&str>(0)==selected]{(i.get::<_,&str>(1)) " · " (i.get::<_,&str>(2))}}}}
        button{"Mở thông tin"}
        }}
        @if let Some(i)=item{
        form.stack method="post" action=(URL){
        (identity(selected,"item"))
        input type="hidden" name="version" value=(i.get::<_,&str>(0));
        @for (key,label,n) in [("name","Tên",1),("category","Loại",2),("unit","Đơn vị",3)]{
        label{(label) input name=(key) value=(i.get::<_,&str>(n)) maxlength="180" required;}
        }
        label{"Tồn tối thiểu" input name="minimum" type="number" min="0" step="0.01" value=(i.get::<_,&str>(4)) required;}
        label{"Giá vốn (₫)" input name="cost" type="number" min="0" step="0.01" value=(i.get::<_,Option<&str>>(5).unwrap_or_default());}
        label.confirm{input type="checkbox" name="tracked" checked[i.get::<_,bool>(6)];"Theo dõi lô"}
        @for (k,title,n) in [("supplier","Nhà cung cấp",7),("group","Nhóm",8)]{
        label{(title) select name=(k){option value=""{"Chưa chọn"}
        @for r in labels.iter().filter(|r|r.get::<_,&str>(2)==k){
        option value=(r.get::<_,&str>(0)) selected[Some(r.get::<_,&str>(0))==i.get::<_,Option<&str>>(n)]{(r.get::<_,&str>(1))}
        }}}
        }
        @let tags=i.get::<_,Vec<String>>(9);
        @for r in labels.iter().filter(|r|r.get::<_,&str>(2)=="tag"){
        label.confirm{input type="checkbox" name={"tag_" (r.get::<_,&str>(0))} checked[tags.iter().any(|t|t==r.get::<_,&str>(0))];(r.get::<_,&str>(1))}
        }
        button{"Lưu vật tư"}
        }}
        h2{"Danh mục toàn tổ chức"}
        @for (k,title) in [("group","Nhóm vật tư"),("tag","Nhãn"),("supplier","Nhà cung cấp")]{
        details.note{summary{(title)}
        @if k!="supplier"{form.stack method="post" action=(URL){
        (identity(&auth::id()?,k))
        label{"Mã" input name="code" maxlength="60" required;}
        label{"Tên" input name="name" maxlength="120" required;}
        @if k=="tag"{label{"Màu" input type="color" name="color" value="#246749";}}
        button{"Thêm"}
        }}
        @for r in labels.iter().filter(|r|r.get::<_,&str>(2)==k){
        details.note{summary{(r.get::<_,&str>(1))}
        form.stack method="post" action=(URL){
        (identity(r.get(0),&format!("disable_{k}")))
        small{"Áp dụng cho toàn tổ chức."}
        button{"Ngừng sử dụng"}
        }}
        }}
        }
        }
        section.panel.stack id="equipment"{
        h2{"Thiết bị"}
        details.note{summary{"Thêm thiết bị"}(asset(None)?)}
        @for r in assets{
        details.note{
        summary{(r.get::<_,&str>(2)) " · " (r.get::<_,&str>(3)) " · " (STATES.iter().find(|s|s.0==r.get::<_,&str>(9)).map_or("",|s|s.1))}
        @if r.get::<_,bool>(10){p{"Thiết bị dùng chung"}}@else{(asset(Some(&r))?)}
        }}
        }
        }
        },
    ))
}

async fn update_item(
    tx: &Transaction<'_>,
    a: &auth::Actor,
    f: &Fields,
    cost: Option<i64>,
) -> Result<()> {
    let get = |key: &str| value(f, key);
    let id = get("id");
    let tags: Vec<&str> = f
        .iter()
        .filter_map(|(k, v)| k.strip_prefix("tag_").filter(|_| v == "on"))
        .collect();
    if get("unit").is_empty() || get("category").is_empty() || tags.len() > 100 {
        return Err(Failure::Invalid);
    }
    if !tx.query_one(r#"SELECT ($2='' OR EXISTS(SELECT FROM "InventorySupplier" WHERE id=$2 AND active AND "organizationId"=$1))
 AND ($3='' OR EXISTS(SELECT FROM "InventoryItemGroup" WHERE id=$3 AND active AND "organizationId"=$1))
 AND cardinality($4::text[])=(SELECT count(*) FROM "InventoryTag" WHERE "organizationId"=$1 AND active AND id=ANY($4))"#,&[&a.org,&get("supplier"),&get("group"),&tags]).await?.get::<_,bool>(0){return Err(Failure::Forbidden)}
    if tx.execute(r#"UPDATE "InventoryItem" i SET name=$5,category=$6,unit=$7,"minimumStock"=$8::bigint/100.0,
 "averageUnitCost"=$9::bigint/100.0,"lotTracked"=$10,"supplierId"=nullif($11,''),"groupId"=nullif($12,''),"updatedAt"=now()
 WHERE i.id=$1 AND i."organizationId"=$2 AND i."clinicId"=$3 AND i.xmin::text=$4 AND i.active
 AND (i.unit=$7 OR NOT EXISTS(SELECT FROM "ServiceMaterial" WHERE "inventoryItemId"=i.id))
 AND ((i."lotTracked"=$10 AND i.unit=$7) OR (i."onHandQuantity"=0 AND NOT EXISTS(
 SELECT FROM "PurchaseOrderLine" l JOIN "PurchaseOrder" o ON o.id=l."purchaseOrderId"
 WHERE l."itemId"=i.id AND o.status IN ('ORDERED','PARTIAL'))))"#,
 &[&id,&a.org,&a.clinic,&get("version"),&get("name"),&get("category"),&get("unit"),&units(get("minimum"))?,&cost,&(get("tracked")=="on"),&get("supplier"),&get("group")]).await?!=1{return Err(Failure::Stale)}
    tx.execute(r#"DELETE FROM "InventoryItemTag" WHERE "itemId"=$1 AND "organizationId"=$2 AND NOT ("tagId"=ANY($3))"#,&[&id,&a.org,&tags]).await?;
    tx.execute(
        r#"INSERT INTO "InventoryItemTag"(id,"organizationId","itemId","tagId")
 SELECT gen_random_uuid()::text,$1,$2,t FROM unnest($3::text[]) t ON CONFLICT DO NOTHING"#,
        &[&a.org, &id, &tags],
    )
    .await?;
    Ok(())
}

pub async fn save(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Fields>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !inventory::allowed(&a) {
        return Err(Failure::Forbidden);
    }
    let get = |key: &str| value(&f, key);
    let op = get("op");
    let id = get("id");
    let name = get("name");
    let code = get("code").to_uppercase();
    if id.is_empty()
        || f.values()
            .any(|v| v.chars().count() > 180 || v.chars().any(char::is_control))
        || (!op.starts_with("disable_") && (name.is_empty() || (op != "item" && code.is_empty())))
    {
        return Err(Failure::Invalid);
    }
    let cost = if get("cost").is_empty() {
        None
    } else {
        Some(units(get("cost"))?)
    };
    let tx = db.transaction().await?;
    let (entity,count)=match op{
 "item"=>{update_item(&tx,&a,&f,cost).await?;("InventoryItem",1)}
 "group"=>("InventoryItemGroup",tx.execute(r#"INSERT INTO "InventoryItemGroup"(id,"organizationId",code,name,"sortOrder","updatedAt")
 SELECT $1,$2,$3,$4,coalesce(max("sortOrder"),0)+10,now() FROM "InventoryItemGroup" WHERE "organizationId"=$2 ON CONFLICT DO NOTHING"#,&[&id,&a.org,&code,&name]).await?),
 "tag"=>{
 let color=get("color");
 if color.len()!=7||!color.starts_with('#')||!color[1..].bytes().all(|b|b.is_ascii_hexdigit()){return Err(Failure::Invalid)}
 ("InventoryTag",tx.execute(r#"INSERT INTO "InventoryTag"(id,"organizationId",code,name,color,"updatedAt") VALUES($1,$2,$3,$4,$5,now()) ON CONFLICT DO NOTHING"#,&[&id,&a.org,&code,&name,&color]).await?)
 }
 "disable_tag"|"disable_group"|"disable_supplier"=>{
 let table=match op{"disable_tag"=>"InventoryTag","disable_group"=>"InventoryItemGroup",_=>"InventorySupplier"};
 (table,tx.execute(&format!(r#"UPDATE "{table}" SET active=false,"updatedAt"=now() WHERE id=$1 AND "organizationId"=$2 AND active"#),&[&id,&a.org]).await?)
 }
 "asset"=>{
 let bought=get("purchased");let end=get("warranty");let state=get("status");let category=get("category");
 if category.is_empty() || !STATES.iter().any(|s|s.0==state) || (!end.is_empty()&&end<bought)
 || !tx.query_one(r#"SELECT NOT EXISTS(SELECT FROM unnest(ARRAY[$1::text,$2::text]) d WHERE d<>'' AND (d!~'^[0-9]{4}-[0-9]{2}-[0-9]{2}$' OR NOT pg_input_is_valid(d,'date')))"#,&[&bought,&end]).await?.get::<_,bool>(0){return Err(Failure::Invalid)}
 let version=get("version");
 let sql=if version.is_empty(){r#"INSERT INTO "EquipmentAsset"(id,"organizationId","clinicId",code,name,category,"serialNo",cost,"purchasedAt","warrantyEndsAt",status,"updatedAt")
 VALUES($1,$2,$3,$4,$5,$6,nullif($7,''),$8::bigint/100.0,nullif($9,'')::date-interval '7 hours',nullif($10,'')::date-interval '7 hours',$11::text::"AssetStatus",now()) ON CONFLICT DO NOTHING"#}
 else{r#"UPDATE "EquipmentAsset" SET code=$4,name=$5,category=$6,"serialNo"=nullif($7,''),cost=$8::bigint/100.0,
 "purchasedAt"=nullif($9,'')::date-interval '7 hours',"warrantyEndsAt"=nullif($10,'')::date-interval '7 hours',status=$11::text::"AssetStatus","updatedAt"=now()
 WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 AND xmin::text=$12"#};
 let serial=get("serial");
 let mut args:Vec<&(dyn tokio_postgres::types::ToSql+Sync)>=vec![&id,&a.org,&a.clinic,&code,&name,&category,&serial,&cost,&bought,&end,&state];
 if !version.is_empty(){args.push(&version)}
 ("EquipmentAsset",tx.execute(sql,&args).await.map_err(|e|if e.code()==Some(&tokio_postgres::error::SqlState::UNIQUE_VIOLATION){Failure::Stale}else{Failure::Database})?)
 }
 _=>return Err(Failure::Invalid)
 };
    if count != 1 {
        return Err(Failure::Stale);
    }
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
 VALUES($1,$2,$3,$4,$5,$6,jsonb_build_object('clinicId',$7::text,'code',$8::text,'status',$9::text))"#,
 &[&auth::id()?,&a.org,&a.user,&format!("inventory.{op}"),&entity,&id,&a.clinic,&code,&get("status")]).await?;
    tx.commit().await?;
    Ok(Redirect::to(URL))
}
