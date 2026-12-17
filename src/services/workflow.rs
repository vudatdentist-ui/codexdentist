use super::{
    Failure, Form, HeaderMap, Markup, Pool, Redirect, Result, Row, State, allowed, auth, html,
    views,
};
use axum::extract::Path;

fn step_form(version: &str, step: Option<&Row>) -> Markup {
    let val = |key: &str| {
        step.and_then(|r| r.get::<_, Option<&str>>(key))
            .unwrap_or("")
    };
    html! {
        form.stack method="post" {
            input type="hidden" name="kind" value="step";
            input type="hidden" name="version" value=(version);
            @if step.is_some(){input type="hidden" name="step" value=(val("id"));}
            label{"Tên bước" input required name="name" maxlength="180" value=(val("name"));}
            label{"Tiến độ (%)" input type="number" name="progress" min="1" max="100" value=(val("progress"));}
            label{"Thời lượng (phút)" input type="number" name="minutes" min="1" max="1440" value=(val("minutes"));}
            label{"Mô tả" textarea name="description" maxlength="2000"{(val("description"))}}
            button{"Lưu bước"}
        }
    }
}

pub async fn index(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Markup> {
    let db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !allowed(&a) {
        return Err(Failure::Forbidden);
    }
    let service=db.query_opt(r#"SELECT name,xmin::text FROM "ServiceCatalogItem" WHERE id=$1 AND "organizationId"=$2"#,&[&id,&a.org]).await?.ok_or(Failure::Forbidden)?;
    let version = service.get::<_, &str>(1);
    let steps=db.query(r#"SELECT id,name,description,"expectedMinutes"::text minutes,"defaultProgress"::text progress,
        concat(sequence,'. ',name,CASE WHEN "defaultProgress" IS NOT NULL THEN concat(' · ',"defaultProgress",'%') END) title
        FROM "ServiceStep" WHERE "serviceId"=$1 AND "organizationId"=$2 ORDER BY sequence"#,&[&id,&a.org]).await?;
    let items = db
        .query(
            r#"SELECT id,concat(code,' · ',name,' (',unit,')') FROM "InventoryItem"
        WHERE "organizationId"=$1 AND "clinicId"=$2 AND active ORDER BY name,id"#,
            &[&a.org, &a.clinic],
        )
        .await?;
    let materials=db.query(r#"SELECT concat(m.name,' · ',trim_scale(m.quantity),' ',m.unit),m.required,m."inventoryItemId" IS NOT NULL
        FROM "ServiceMaterial" m LEFT JOIN "InventoryItem" i ON i.id=m."inventoryItemId" AND i."organizationId"=$2
        WHERE m."serviceId"=$1 AND m."organizationId"=$2 AND (m."inventoryItemId" IS NULL OR i."clinicId"=$3)
        ORDER BY m.name,m.id"#,&[&id,&a.org,&a.clinic]).await?;
    Ok(views::workspace(
        &a,
        "Quy trình và vật tư",
        html! {
            a href="/services"{"← Danh mục dịch vụ"}
            section.panel{
                h2{(service.get::<_,&str>(0))}
                p{"Các bước được sắp theo tiến độ tăng dần. Bước chưa có tiến độ nằm cuối danh sách."}
                @for step in &steps{details.note{summary{(step.get::<_,&str>("title"))}(step_form(version,Some(step)))}}
                details.note{summary{"Thêm bước"}(step_form(version,None))}
            }
            section.panel{
                h2{"Định mức vật tư"}
                @for row in materials{p{(row.get::<_,&str>(0)) @if row.get::<_,bool>(1){" · Bắt buộc"} @if row.get::<_,bool>(2){" · Trừ kho"}}}
                details.note{
                    summary{"Thêm vật tư"}
                    p{"Chọn vật tư trong kho để tự động trừ theo tiến độ. Định mức áp dụng cho một dịch vụ hoàn tất."}
                    form.stack method="post"{
                        input type="hidden" name="kind" value="material";
                        input type="hidden" name="version" value=(version);
                        label{"Kho chi nhánh" select name="item"{
                            option value=""{"Ghi chú, không trừ kho"}
                            @for item in items{option value=(item.get::<_,&str>(0)){(item.get::<_,&str>(1))}}
                        }}
                        label{"Tên nếu không trừ kho" input name="name" maxlength="180";}
                        label{"Đơn vị nếu không trừ kho" input name="unit" maxlength="40";}
                        label{"Số lượng" input required type="number" name="quantity" step="0.01" min="0.01" max="9999999999.99";}
                        label{input type="checkbox" name="required";" Bắt buộc"}
                        button{"Lưu vật tư"}
                    }
                }
            }
        },
    ))
}

#[derive(serde::Deserialize, Default)]
#[serde(default)]
pub struct Change {
    version: String,
    kind: String,
    step: Option<String>,
    name: String,
    description: String,
    minutes: String,
    progress: String,
    item: String,
    unit: String,
    quantity: String,
    required: Option<String>,
}

fn number(value: &str, max: i32) -> Result<Option<i32>> {
    if value.is_empty() {
        return Ok(None);
    }
    value
        .parse()
        .ok()
        .filter(|v| (1..=max).contains(v))
        .map(Some)
        .ok_or(Failure::Invalid)
}

pub async fn save(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<Change>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !allowed(&a) {
        return Err(Failure::Forbidden);
    }
    let name = f.name.trim();
    if id.is_empty()
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        || name.chars().count() > 180
        || name.chars().any(char::is_control)
        || f.description.chars().count() > 2000
        || f.unit.chars().count() > 40
        || f.unit.chars().any(char::is_control)
    {
        return Err(Failure::Invalid);
    }
    let tx = db.transaction().await?;
    let row=tx.query_opt(r#"SELECT xmin::text FROM "ServiceCatalogItem" WHERE id=$1 AND "organizationId"=$2 FOR UPDATE"#,&[&id,&a.org]).await?.ok_or(Failure::Forbidden)?;
    if row.get::<_, &str>(0) != f.version {
        return Err(Failure::Stale);
    }
    let child = auth::id()?;
    let (action, target) = match f.kind.as_str() {
        "step" if !name.is_empty() => {
            let minutes = number(&f.minutes, 1440)?;
            let progress = number(&f.progress, 100)?;
            let description = f.description.trim();
            let change = if let Some(step) = &f.step {
                if tx.execute(r#"UPDATE "ServiceStep" SET name=$4,description=nullif($5,''),"expectedMinutes"=$6,
                    "defaultProgress"=$7,"updatedAt"=now() WHERE id=$1 AND "organizationId"=$2 AND "serviceId"=$3"#,
                    &[step,&a.org,&id,&name,&description,&minutes,&progress]).await?!=1{return Err(Failure::Forbidden)}
                ("service.step_updated", step)
            } else {
                tx.execute(r#"INSERT INTO "ServiceStep"(id,"organizationId","serviceId",name,description,"expectedMinutes","defaultProgress",sequence,"updatedAt")
                    VALUES($1,$2,$3,$4,nullif($5,''),$6,$7,0,now())"#,&[&child,&a.org,&id,&name,&description,&minutes,&progress]).await?;
                ("service.step_added", &child)
            };
            // Stage ranks below zero to avoid transient collisions with the unique service sequence.
            tx.execute(r#"WITH ranks AS (SELECT id,row_number() OVER(ORDER BY "defaultProgress" NULLS LAST, nullif(sequence,0) NULLS LAST,id) n
                FROM "ServiceStep" WHERE "serviceId"=$1 AND "organizationId"=$2)
                UPDATE "ServiceStep" s SET sequence=-r.n,"updatedAt"=now() FROM ranks r WHERE s.id=r.id"#,&[&id,&a.org]).await?;
            tx.execute(r#"UPDATE "ServiceStep" SET sequence=-sequence WHERE "serviceId"=$1 AND "organizationId"=$2"#,&[&id,&a.org]).await?;
            change
        }
        "material" => {
            let qty = crate::stock::units(&f.quantity)?;
            if qty == 0 {
                return Err(Failure::Invalid);
            }
            let required = f.required.as_deref() == Some("on");
            let unit = f.unit.trim();
            if f.item.is_empty() {
                if name.is_empty() || unit.is_empty() {
                    return Err(Failure::Invalid);
                }
                tx.execute(r#"INSERT INTO "ServiceMaterial"(id,"organizationId","serviceId",name,unit,quantity,required,"updatedAt")
                    VALUES($1,$2,$3,$4,$5,$6::bigint/100.0,$7,now())"#,&[&child,&a.org,&id,&name,&unit,&qty,&required]).await?;
            } else {
                if tx.query_opt(r#"SELECT id FROM "InventoryItem" WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 AND active FOR SHARE"#,&[&f.item,&a.org,&a.clinic]).await?.is_none(){return Err(Failure::Forbidden)}
                if tx.execute(r#"INSERT INTO "ServiceMaterial"(id,"organizationId","serviceId","inventoryItemId","itemCode",name,unit,quantity,required,"updatedAt")
                    SELECT $1,$2,$3,id,code,name,unit,$5::bigint/100.0,$6,now() FROM "InventoryItem" WHERE id=$4 AND "organizationId"=$2
                    AND NOT EXISTS(SELECT 1 FROM "ServiceMaterial" WHERE "serviceId"=$3 AND "inventoryItemId"=$4)"#,&[&child,&a.org,&id,&f.item,&qty,&required]).await?!=1{return Err(Failure::Stale)}
            }
            ("service.material_added", &child)
        }
        _ => return Err(Failure::Invalid),
    };
    tx.execute(
        r#"UPDATE "ServiceCatalogItem" SET "updatedAt"=now() WHERE id=$1 AND "organizationId"=$2"#,
        &[&id, &a.org],
    )
    .await?;
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
        VALUES($1,$2,$3,$4,'ServiceCatalogItem',$5,jsonb_build_object('child',$6::text))"#,&[&auth::id()?,&a.org,&a.user,&action,&id,target]).await?;
    tx.commit().await?;
    Ok(Redirect::to(&format!("/services/{id}/workflow")))
}
