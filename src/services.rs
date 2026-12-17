use crate::{
    Failure, Form, HeaderMap, Markup, Pool, Redirect, Result, State, auth, html, patients::money,
    views,
};
use axum::extract::Query;
use tokio_postgres::Row;

pub mod policies;
pub mod workflow;
pub const TITLE: &str = "Danh mục dịch vụ";
fn catalog_links(policies: bool) -> Markup {
    html! {div.workspace-tabs{
        @for (link,label,active) in [("/services",TITLE,!policies),("/services/policies","Chính sách thù lao",policies)]{
            a.workspace-tab href=(link) aria-current=[active.then_some("page")]{(crate::language::text(label))}
        }
    }}
}

const MODES: [(&str, &str); 5] = [
    ("TOOTH", "Răng"),
    ("TOOTH_OR_GROUP", "Răng hoặc nhóm răng"),
    ("ARCH", "Hàm"),
    ("MOUTH", "Toàn miệng"),
    ("QUADRANT", "Phần tư hàm"),
];
const STATES: [(&str, &str); 3] = [
    ("ACTIVE", "Đang dùng"),
    ("DRAFT", "Bản nháp"),
    ("RETIRED", "Ngừng dùng"),
];

pub fn allowed(a: &auth::Actor) -> bool {
    a.manages() || a.roles.iter().any(|r| r == "BILLING")
}
fn owner(a: &auth::Actor) -> bool {
    a.roles.iter().any(|r| r == "OWNER")
}

#[derive(serde::Deserialize, Default)]
#[serde(default)]
pub struct Filter {
    q: String,
    page: u32,
}

fn form(row: Option<&Row>, categories: &[Row], a: &auth::Actor) -> Markup {
    let val = |k: &str| row.and_then(|r| r.get::<_, Option<&str>>(k)).unwrap_or("");
    html! {
        form.stack method="post" action="/services"{
            @if row.is_some(){
                input type="hidden" name="id" value=(val("id"));
                input type="hidden" name="version" value=(val("revision"));
                label{"Trạng thái" select name="status"{
                    @for (key,label) in STATES{
                        @if key!="RETIRED" || owner(a) || val("state")==key{
                            option value=(key) selected[key==val("state")]{(label)}
                        }
                    }
                }}
            }@else{
                label{"Mã dịch vụ" input name="code" maxlength="48" required;}
                label{"Nhóm" select name="category" required{@for cat in categories{option value=(cat.get::<_,&str>(0)){(cat.get::<_,&str>(1))}}}}
                label{"Đối tượng" select name="target"{@for (key,label) in MODES{option value=(key){(label)}}}}
            }
            label{"Tên dịch vụ" input name="name" value=(val("name")) maxlength="180" required;}
            label{"Tên tiếng Anh" input name="english" value=(val("nameEn")) maxlength="180";}
            label{"Đơn giá (₫)" input type="number" name="price" min="0" max="9999999999" required value=(val("price"));}
            label{"Thời lượng (phút)" input type="number" name="minutes" min="1" max="1440" value=(val("minutes"));}
            button{"Lưu dịch vụ"}
        }
    }
}

pub async fn index(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Query(f): Query<Filter>,
) -> Result<Markup> {
    let db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !allowed(&a) {
        return Err(Failure::Forbidden);
    }
    if f.q.len() > 200 || f.page > 10000 {
        return Err(Failure::Invalid);
    }
    let summary = db
        .query_one(
            &db.prepare_cached(
                r#"SELECT count(*),count(*) FILTER(WHERE status='ACTIVE'),
        (SELECT count(*) FROM "ServiceCompensationRule" WHERE "organizationId"=$1 AND active),
        (SELECT count(*) FROM "ServiceStep" WHERE "organizationId"=$1)
        FROM "ServiceCatalogItem" WHERE "organizationId"=$1"#,
            )
            .await?,
            &[&a.org],
        )
        .await?;
    let policies = db
        .query(
            r#"SELECT id,concat(code,' · ',name,' · v',version) FROM "ServiceCompensationRule"
        WHERE "organizationId"=$1 AND active AND "serviceId" IS NULL ORDER BY code,version"#,
            &[&a.org],
        )
        .await?;
    let categories=db.query(r#"SELECT id,name FROM "ServiceCategory" WHERE "organizationId"=$1 AND active ORDER BY "sortOrder",name"#,&[&a.org]).await?;
    let rows=db.query(r#"WITH items AS (
        SELECT s.id,s.xmin::text revision,s."defaultCompensationRuleId" policy,s.code,s.name,s."nameEn",s.status::text state,s."defaultPrice"::bigint amount,
        trim_scale(s."defaultPrice")::text price,s."defaultDurationMinutes"::text minutes,c.name category
        FROM "ServiceCatalogItem" s LEFT JOIN "ServiceCategory" c ON c.id=s."categoryId" AND c."organizationId"=$1
        WHERE s."organizationId"=$1 AND strpos(lower(concat_ws(' ',s.code,s.name,s."nameEn",c.name)),lower($2))>0
        ORDER BY s.code,s.id LIMIT 26 OFFSET $3)
        SELECT i.*,EXISTS(SELECT FROM "TreatmentService" WHERE "serviceCatalogItemId"=i.id) used,
        ARRAY(SELECT concat(sequence,'. ',name,' · ',"defaultProgress",'%') FROM "ServiceStep" WHERE "organizationId"=$1 AND "serviceId"=i.id ORDER BY sequence) steps,
        ARRAY(SELECT price::bigint FROM "ServicePrice" WHERE "organizationId"=$1 AND "serviceId"=i.id AND "clinicId" IS NULL AND currency='VND' AND NOT active ORDER BY "effectiveFrom" DESC LIMIT 5) history
        FROM items i ORDER BY i.code,i.id"#,&[&a.org,&f.q.trim(),&(i64::from(f.page)*25)]).await?;
    Ok(views::workspace(
        &a,
        TITLE,
        html! {
            (views::metrics([
                ("Dịch vụ",summary.get(0)),
                ("Đang áp dụng",summary.get(1)),
                ("Chính sách",summary.get(2)),
                ("Bước điều trị",summary.get(3))
            ]))
            (catalog_links(false))
            @if !categories.is_empty(){details.new-service data-dialog="Đóng"{summary{"Thêm dịch vụ"} (form(None,&categories,&a))}}
            form.search method="get" action="/services"{
                input type="search" name="q" aria-label="Tìm dịch vụ" placeholder="Mã, tên hoặc nhóm" value=(f.q);
                button{"Tìm kiếm"}
            }
            section.panel{
                @if rows.is_empty(){p{"Không tìm thấy dịch vụ."}}
                @for r in rows.iter().take(25){
                    details.note{
                        summary{(r.get::<_,&str>("code")) " · " (r.get::<_,&str>("name")) " · " (money(r.get("amount")))}
                        small{(r.get::<_,Option<&str>>("category").unwrap_or("Chưa phân nhóm"))}
                        @for step in r.get::<_,Vec<String>>("steps"){p{(step)}}
                        @for price in r.get::<_,Vec<i64>>("history"){small{"Giá cũ " (money(price))}br;}
                        a href=(format!("/services/{}/workflow",r.get::<_,&str>("id"))){"Quy trình và vật tư"}
                        (form(Some(r),&categories,&a))
                        @if owner(&a) && (!r.get::<_,bool>("used") || r.get::<_,&str>("state")!="RETIRED"){
                            form.stack method="post" action="/services/remove"{
                                input type="hidden" name="id" value=(r.get::<_,&str>("id"));
                                input type="hidden" name="version" value=(r.get::<_,&str>("revision"));
                                label.confirm{input type="checkbox" name="confirm" value="yes" required;
                                    @if r.get::<_,bool>("used"){"Ngừng dùng ở mọi chi nhánh, giữ lịch sử điều trị."}
                                    @else{"Xóa dịch vụ chưa dùng cùng quy trình, giá và định mức vật tư."}
                                }
                                button{ @if r.get::<_,bool>("used"){"Ngừng dịch vụ"}@else{"Xóa dịch vụ"} }
                            }
                        }
                        @let current=r.get::<_,Option<&str>>("policy");
                        @if current.is_none()||policies.iter().any(|p|Some(p.get::<_,&str>(0))==current){
                          form.stack method="post" action="/services/policies"{
                            input type="hidden" name="service" value=(r.get::<_,&str>("id"));
                            input type="hidden" name="revision" value=(r.get::<_,&str>("revision"));
                            label{"Thù lao cho ca mới" select name="rule"{
                                option value=""{"Mặc định"}
                                @for policy in &policies{
                                    @let id=policy.get::<_,&str>(0);
                                    option value=(id) selected[Some(id)==current]{(policy.get::<_,&str>(1))}
                                }
                            }}
                            button name="op" value="bind"{"Áp dụng chính sách"}
                          }
                        }
                    }
                }
                form.pager method="get" action="/services"{input type="hidden" name="q" value=(f.q);
                    @if f.page>0{button name="page" value=(f.page-1){"Trước"}}
                    @if rows.len()>25{button name="page" value=(f.page+1){"Tiếp"}}
                }
            }
        },
    ))
}

#[derive(serde::Deserialize)]
pub struct Service {
    id: Option<String>,
    version: Option<String>,
    status: Option<String>,
    code: Option<String>,
    category: Option<String>,
    target: Option<String>,
    name: String,
    english: String,
    price: i64,
    minutes: String,
}

pub async fn save(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Service>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !allowed(&a) {
        return Err(Failure::Forbidden);
    }
    let name = f.name.trim();
    let english = f.english.trim();
    if name.is_empty()
        || [name, english]
            .iter()
            .any(|v| v.chars().count() > 180 || v.chars().any(char::is_control))
        || !(0..=9_999_999_999).contains(&f.price)
    {
        return Err(Failure::Invalid);
    }
    let minutes = if f.minutes.is_empty() {
        None
    } else {
        Some(
            f.minutes
                .parse::<i32>()
                .ok()
                .filter(|n| (1..=1440).contains(n))
                .ok_or(Failure::Invalid)?,
        )
    };
    let tx = db.transaction().await?;
    let (id, action, price_changed) = if let Some(id) = f.id {
        let status = f.status.ok_or(Failure::Invalid)?;
        if !STATES.iter().any(|(key, _)| *key == status) {
            return Err(Failure::Invalid);
        }
        let old=tx.query_opt(r#"SELECT xmin::text,status::text,"defaultPrice"<>$3::bigint FROM "ServiceCatalogItem" WHERE id=$1 AND "organizationId"=$2 FOR UPDATE"#,&[&id,&a.org,&f.price]).await?.ok_or(Failure::Forbidden)?;
        if status == "RETIRED" && old.get::<_, &str>(1) != "RETIRED" && !owner(&a) {
            return Err(Failure::Forbidden);
        }
        if f.version.as_deref() != Some(old.get::<_, &str>(0)) {
            return Err(Failure::Stale);
        }
        tx.execute(r#"UPDATE "ServiceCatalogItem" SET name=$3,"nameEn"=nullif($4,''),"defaultPrice"=$5::bigint,"defaultDurationMinutes"=$6,status=$7::text::"ServiceCatalogStatus","updatedAt"=now() WHERE id=$1 AND "organizationId"=$2"#,&[&id,&a.org,&name,&english,&f.price,&minutes,&status]).await?;
        (id, "service.updated", old.get::<_, bool>(2))
    } else {
        let id = auth::id()?;
        let code = f.code.ok_or(Failure::Invalid)?.trim().to_uppercase();
        let target = f.target.ok_or(Failure::Invalid)?;
        if code.is_empty()
            || code.len() > 48
            || code.chars().any(char::is_control)
            || !MODES.iter().any(|(m, _)| *m == target)
        {
            return Err(Failure::Invalid);
        }
        let cat = f.category.ok_or(Failure::Invalid)?;
        if tx
            .query_opt(
                r#"SELECT 1 FROM "ServiceCategory" WHERE "organizationId"=$1 AND id=$2 AND active"#,
                &[&a.org, &cat],
            )
            .await?
            .is_none()
        {
            return Err(Failure::Forbidden);
        }
        if tx.execute(r#"INSERT INTO "ServiceCatalogItem"(id,"organizationId","categoryId",code,name,"nameEn","defaultPrice","defaultDurationMinutes","targetMode","updatedAt")
        VALUES($1,$2,$3,$4,$5,nullif($6,''),$7::bigint,$8,$9,now()) ON CONFLICT("organizationId",code) DO NOTHING"#,&[&id,&a.org,&cat,&code,&name,&english,&f.price,&minutes,&target]).await?!=1{return Err(Failure::Stale)}
        for (sequence, label, progress, expected) in [
            (1, "Tư vấn và chuẩn bị", 20, 20),
            (2, "Thực hiện điều trị", 70, 45),
            (3, "Hoàn tất và dặn dò", 100, 30),
        ] {
            tx.execute(r#"INSERT INTO "ServiceStep"(id,"organizationId","serviceId",sequence,name,"defaultProgress","expectedMinutes","updatedAt") VALUES($1,$2,$3,$4,$5,$6,$7,now())"#,&[&auth::id()?,&a.org,&id,&sequence,&label,&progress,&expected]).await?;
        }
        (id, "service.created", true)
    };
    if price_changed {
        tx.execute(r#"UPDATE "ServicePrice" SET active=false,"effectiveTo"=now(),"updatedAt"=now() WHERE "organizationId"=$1 AND "serviceId"=$2 AND "clinicId" IS NULL AND active AND currency='VND'"#,&[&a.org,&id]).await?;
        tx.execute(r#"INSERT INTO "ServicePrice"(id,"organizationId","serviceId",price,"updatedAt") VALUES($1,$2,$3,$4::bigint,now())"#,&[&auth::id()?,&a.org,&id,&f.price]).await?;
    }
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
    VALUES($1,$2,$3,$4,'ServiceCatalogItem',$5,jsonb_build_object('price',$6::bigint))"#,&[&auth::id()?,&a.org,&a.user,&action,&id,&f.price]).await?;
    tx.commit().await?;
    Ok(Redirect::to("/services"))
}

#[derive(serde::Deserialize)]
pub struct Removal {
    id: String,
    version: String,
    confirm: Option<String>,
}

pub async fn remove(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Removal>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !owner(&a) {
        return Err(Failure::Forbidden);
    }
    if f.confirm.as_deref() != Some("yes") {
        return Err(Failure::Invalid);
    }
    let tx = db.transaction().await?;
    let args: &[&(dyn tokio_postgres::types::ToSql + Sync)] = &[&f.id, &a.org];
    let row=tx.query_opt(r#"SELECT code,name,xmin::text FROM "ServiceCatalogItem" WHERE id=$1 AND "organizationId"=$2 FOR UPDATE"#,args).await?.ok_or(Failure::Stale)?;
    if row.get::<_, &str>(2) != f.version {
        return Err(Failure::Stale);
    }
    let used = tx
        .query_one(
            r#"SELECT EXISTS(SELECT FROM "TreatmentService" WHERE "serviceCatalogItemId"=$1)"#,
            &[&f.id],
        )
        .await?
        .get::<_, bool>(0);
    if used {
        tx.execute(r#"UPDATE "ServiceCatalogItem" SET status='RETIRED',"updatedAt"=now() WHERE id=$1 AND "organizationId"=$2"#,args).await?;
        tx.execute(r#"UPDATE "ServicePrice" SET active=false,"effectiveTo"=now(),"updatedAt"=now() WHERE "serviceId"=$1 AND "organizationId"=$2 AND active"#,args).await?;
    } else {
        tx.execute(
            r#"DELETE FROM "ServiceCatalogItem" WHERE id=$1 AND "organizationId"=$2"#,
            args,
        )
        .await?;
    }
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
 VALUES($1,$2,$3,$4,'ServiceCatalogItem',$5,jsonb_build_object('code',$6::text,'name',$7::text,'historicalUse',$8::boolean))"#,
 &[&auth::id()?,&a.org,&a.user,&if used{"service.retired"}else{"service.deleted"},&f.id,&row.get::<_,&str>(0),&row.get::<_,&str>(1),&used]).await?;
    tx.commit().await?;
    Ok(Redirect::to("/services"))
}
