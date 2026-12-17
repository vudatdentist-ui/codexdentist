use crate::language::text as t;
use crate::{Failure, Form, HeaderMap, Markup, Pool, Redirect, Result, State, auth, html};
use deadpool_postgres::Client;
use tokio_postgres::Transaction;

const STAFF: &str = r#"SELECT u.id,u."fullName" FROM "User" u JOIN "UserClinic" m ON m."userId"=u.id
WHERE m."clinicId"=$2 AND u."organizationId"=$1 AND u.active AND u.role<>'PATIENT'
AND (NOT EXISTS(SELECT FROM "UserRoleAssignment" WHERE "userId"=u.id)
OR EXISTS(SELECT FROM "UserRoleAssignment" WHERE active AND "userId"=u.id AND "organizationId"=$1 AND role<>'PATIENT' AND ("clinicId" IS NULL OR "clinicId"=$2)))
ORDER BY u."fullName",u.id"#;

pub const ROLES: [&str; 5] = [
    "Tư vấn",
    "Người thực hiện",
    "Hỗ trợ lâm sàng",
    "Phụ tá chính",
    "Phụ tá phụ",
];

pub async fn panel(db: &Client, a: &auth::Actor, patient: &str, page: u32) -> Result<Markup> {
    if !a.clinical() {
        return Ok(html! {});
    }
    let services=db.query(&db.prepare_cached(r#"SELECT id,"serviceCode","serviceName","currentProgressPercent"::int,"createdById",array_to_string(teeth,', '),
    coalesce(steps.percents,ARRAY[10,20,40,55,70]),coalesce(steps.names,ARRAY[]::text[]),
    CASE WHEN $5 THEN ("finalPrice"*100)::bigint END,
    CASE WHEN $5 THEN (SELECT (least(s."finalPrice",coalesce(sum(r.amount),0))*100)::bigint
    FROM "ReceiptAllocation" r WHERE r."treatmentServiceId"=s.id AND r."patientId"=$1
      AND r."organizationId"=$2 AND r."clinicId"=$3) END, s."targetSummary",
    CASE WHEN $5 THEN (SELECT (c."defaultPrice"*100)::bigint FROM "ServiceCatalogItem" c
      WHERE c.id=s."serviceCatalogItemId" AND c."organizationId"=$2) END
    FROM "TreatmentService" s LEFT JOIN LATERAL (
        SELECT array_agg(p ORDER BY p) percents,array_agg(name ORDER BY p) names FROM (
            SELECT DISTINCT ON ("defaultProgress") "defaultProgress" p,name FROM "ServiceStep"
            WHERE "serviceId"=s."serviceCatalogItemId" AND "organizationId"=$2 AND "defaultProgress" BETWEEN 1 AND 100
            ORDER BY "defaultProgress",sequence
        ) configured
    ) steps ON true WHERE "patientId"=$1 AND "organizationId"=$2 AND "clinicId"=$3 AND status IN ('PLANNED','IN_PROGRESS')
    AND "currentProgressPercent"=trunc("currentProgressPercent") ORDER BY "createdAt" DESC,id LIMIT 26 OFFSET $4"#).await?,&[&patient,&a.org,&a.clinic,&(i64::from(page)*25),&a.billing()]).await?;
    if services.is_empty() && page == 0 {
        return Ok(html! {p.empty-care{(t("Chưa có dịch vụ đang điều trị"))}});
    }
    let owner = a.roles.iter().any(|r| r == "OWNER");
    let staff = db
        .query(&db.prepare_cached(STAFF).await?, &[&a.org, &a.clinic])
        .await?;
    Ok(
        html! {details.note id="progress" open{summary{(t("Cập nhật tiến độ"))}
            div.service-line.columns.priced[a.billing()].owner[owner]{
                @for title in ["Mã dịch vụ","Đối tượng","Tên dịch vụ","Chẩn đoán","Tiến độ"]{span{(t(title))}}
                @if a.billing(){
                    @for title in ["Giá niêm yết","Giảm giá","Giá cuối","Đã thu"]{span{(t(title))}}
                }
                @if owner{span{(t("Thao tác"))}}
            }
            @for (index,s) in services.iter().take(25).enumerate(){
                @let previous=s.get::<_,i32>(3);
                details.note{summary{span.service-line.priced[a.billing()].owner[owner]{
                    span.chip{(s.get::<_,&str>(1))}
                    span{(s.get::<_,Option<&str>>(5).unwrap_or(""))}
                    strong{(s.get::<_,&str>(2))}
                    span.diagnosis{small{(t("Chẩn đoán"))}(s.get::<_,Option<&str>>(10).filter(|d|!d.is_empty()).unwrap_or("—"))}
                    span.meter{progress max="100" value=(previous){} b{(previous) "%"}}
                    @if a.billing(){
                        @let price=s.get::<_,i64>(8);
                        @let list=s.get::<_,Option<i64>>(11);
                        @for (amount,label) in [(list,"Giá niêm yết"),(list.map(|p|(p-price).max(0)),"Giảm giá"),(Some(price),"Giá cuối"),(Some(s.get::<_,i64>(9)),"Đã thu")]{
                            span.price.discount[label=="Giảm giá"]{small{(t(label))}
                                @if let Some(value)=amount{(crate::billing::exact(value))}@else{"—"}
                            }
                        }
                    }
                    @if owner{span.service-action{button type="button" disabled title=(t("Hủy dịch vụ")) aria-label=(t("Hủy dịch vụ")){
                        svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true"{
                            path d="M3 6h18M9 6V3h6v3M6 6l1 15h10l1-15M10 10v7m4-7v7"{}
                        }
                    }}}
                }}
                    div.progress-editor{
                    h3{(t("Ghi nhận tiến độ"))}
                    p{(s.get::<_,&str>(1)) " · " (s.get::<_,&str>(2)) " · " (s.get::<_,Option<&str>>(5).unwrap_or(""))}
                    form.stack method="post" action="/journey/progress"{
                        input type="hidden" name="service" value=(s.get::<_,&str>(0));
                        input type="hidden" name="patient" value=(patient);
                        input type="hidden" name="previous" value=(previous);
                        @let percents=s.get::<_,Vec<i32>>(6);
                        @let names=s.get::<_,Vec<&str>>(7);
                        label{(t("Tiến độ mới (%)")) input type="number" list={"steps-" (index)} min=(previous+1) max="100" name="percent" required;}
                        datalist id={"steps-" (index)}{
                            @for (i,p) in percents.iter().enumerate(){
                                @if *p>previous{option value=(p){(p) "%" @if let Some(name)=names.get(i){" · " (name)}}}
                            }
                            @if !percents.contains(&100){option value="100"{"100%"}}
                        }
                        @if !names.is_empty(){
                            small{@for (i,(percent,name)) in percents.iter().zip(&names).enumerate(){
                                @if i>0{" / "}(percent) "% · " (name)
                            }}
                        }
                        @for ((field,default),label) in [("consultant",s.get::<_,&str>(4)),("operator",&a.user),("support",""),("primary",""),("secondary","")].into_iter().zip(ROLES){
                            label{(t(label)) select name=(field) required[!default.is_empty()]{
                                option value=""{(t("Chọn nhân viên"))}
                                @for person in &staff{
                                    @let id=person.get::<_,&str>(0);
                                    option value=(id) selected[id==default]{(person.get::<_,&str>(1))}
                                }
                            }}
                        }
                        label{(t("Ghi chú")) textarea name="note" maxlength="500"{}}
                        div.progress-actions{
                            button.dismiss type="button" hidden{(t("Hủy"))}
                            button{(t("Lưu tiến độ"))}
                        }
                    }
                    }
                }
            }
            (crate::journey::service_pager(patient,"progress",page,services.len()>25))
        }},
    )
}
#[derive(serde::Deserialize)]
pub struct Change {
    patient: String,
    service: String,
    previous: i32,
    percent: i32,
    consultant: String,
    operator: String,
    support: String,
    primary: String,
    secondary: String,
    note: String,
}
pub async fn save(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Change>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.clinical() {
        return Err(Failure::Forbidden);
    }
    if f.consultant.is_empty()
        || f.operator.is_empty()
        || !(1..=100).contains(&f.percent)
        || !(0..100).contains(&f.previous)
        || f.note.chars().count() > 500
        || f.patient.is_empty()
        || !f
            .patient
            .bytes()
            .all(|v| v.is_ascii_alphanumeric() || matches!(v, b'_' | b'-'))
    {
        return Err(Failure::Invalid);
    }
    let tx = db.transaction().await?;
    tx.query_opt(r#"SELECT id FROM "Patient" WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 FOR UPDATE"#,&[&f.patient,&a.org,&a.clinic]).await?.ok_or(Failure::Forbidden)?;
    let staff = tx.query(STAFF, &[&a.org, &a.clinic]).await?;
    for id in [
        &f.consultant,
        &f.operator,
        &f.support,
        &f.primary,
        &f.secondary,
    ] {
        if !id.is_empty() && !staff.iter().any(|r| r.get::<_, &str>(0) == id) {
            return Err(Failure::Forbidden);
        }
    }
    let service=tx.query_opt(r#"SELECT s."serviceCatalogItemId",s."currentStepSequence",
        (SELECT sequence FROM "ServiceStep" WHERE "serviceId"=s."serviceCatalogItemId" AND "organizationId"=$2 AND "defaultProgress"=$5 ORDER BY sequence LIMIT 1),
        s.status IN ('PLANNED','IN_PROGRESS') AND s."currentProgressPercent"=$6::int AND s."finalPrice">=0
        FROM "TreatmentService" s WHERE s.id=$1 AND s."organizationId"=$2 AND s."clinicId"=$3 AND s."patientId"=$4
        AND (s."compensationRuleId" IS NULL OR EXISTS(SELECT FROM "ServiceCompensationRule" WHERE id=s."compensationRuleId" AND "organizationId"=$2))
        FOR UPDATE"#,&[&f.service,&a.org,&a.clinic,&f.patient,&f.percent,&f.previous]).await?.ok_or(Failure::Forbidden)?;
    let delta = f.percent - f.previous;
    if !service.get::<_, bool>(3) || delta <= 0 {
        return Err(Failure::Stale);
    }
    let event = auth::id()?;
    let step = service.get::<_, Option<i32>>(2);
    tx.execute(r#"INSERT INTO "TreatmentServiceProgressEvent"(id,"organizationId","clinicId","treatmentServiceId","consultantId","performedById","clinicalSupportId","assistantPrimaryId","assistantSecondaryId",
    "fromProgressPercent","toProgressPercent","progressDeltaPercent","fromStepSequence","toStepSequence",note,"updatedAt")
    VALUES($1,$2,$3,$4,$5,$6,nullif($7,''),nullif($8,''),nullif($9,''),$10::int,$11::int,$12::int,$13,$14,nullif($15,''),now())"#,
    &[&event,&a.org,&a.clinic,&f.service,&f.consultant,&f.operator,&f.support,&f.primary,&f.secondary,&f.previous,&f.percent,&delta,&service.get::<_,Option<i32>>(1),&step,&f.note.trim()]).await?;
    tx.execute(
        include_str!("accrual.sql"),
        &[
            &a.org,
            &a.clinic,
            &f.service,
            &event,
            &delta,
            &auth::id()?,
            &f.consultant,
            &f.operator,
            &f.support,
            &f.primary,
            &f.secondary,
        ],
    )
    .await?;
    if let Some(catalog) = service.get::<_, Option<&str>>(0) {
        consume(&tx, &a, catalog, &event, &f.operator, delta).await?;
    }
    tx.execute(r#"UPDATE "TreatmentService" SET "currentProgressPercent"=$2::int,"currentStepSequence"=$3,
    status=CASE WHEN $2=100 THEN 'COMPLETED' ELSE 'IN_PROGRESS' END::"TreatmentServiceStatus","updatedAt"=now() WHERE id=$1"#,&[&f.service,&f.percent,&step]).await?;
    tx.execute(
        r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId")
    VALUES($1,$2,$3,'journey.progress_recorded','TreatmentServiceProgressEvent',$4)"#,
        &[&auth::id()?, &a.org, &a.user, &event],
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to(&format!(
        "/journey?patient={}#chart-services",
        f.patient
    )))
}

async fn consume(
    tx: &Transaction<'_>,
    a: &auth::Actor,
    catalog: &str,
    event: &str,
    operator: &str,
    delta: i32,
) -> Result<()> {
    // Quantities use hundredths of an inventory unit. Lock items in the same order for every visit.
    let materials = tx
        .query(
            r#"SELECT "inventoryItemId",round(sum(quantity)*$3::int)::bigint FROM "ServiceMaterial" m
    WHERE m."organizationId"=$1 AND "serviceId"=$2 AND "inventoryItemId" IS NOT NULL AND quantity>0
    AND NOT EXISTS(SELECT FROM "InventoryItem" i WHERE i.id=m."inventoryItemId"
        AND i."organizationId"=$1 AND i."clinicId"<>$4)
    GROUP BY "inventoryItemId" ORDER BY "inventoryItemId""#,
            &[&a.org, &catalog, &delta,&a.clinic],
        )
        .await?;
    for row in materials {
        let item = row.get::<_, &str>(0);
        let mut remaining = row.get::<_, i64>(1);
        if remaining == 0 {
            continue;
        }
        let tracked=tx.query_opt(r#"UPDATE "InventoryItem" SET "onHandQuantity"="onHandQuantity"-$4::bigint/100.0,"updatedAt"=now()
        WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 AND active AND "onHandQuantity"*100>=$4::bigint RETURNING "lotTracked" OR EXISTS(SELECT 1 FROM "InventoryLot" WHERE "itemId"=$1)"#,&[&item,&a.org,&a.clinic,&remaining]).await?.ok_or(Failure::Stale)?.get::<_,bool>(0);
        let lots=tx.query(r#"SELECT id,("quantityOnHand"*100)::bigint FROM "InventoryLot"
        WHERE "itemId"=$1 AND "organizationId"=$2 AND "clinicId"=$3 AND "quantityOnHand">0
        AND ("expiresAt" IS NULL OR "expiresAt">now()) ORDER BY "expiresAt" NULLS LAST,"receivedAt",id FOR UPDATE"#,&[&item,&a.org,&a.clinic]).await?;
        for lot in lots.iter().map(Some).chain(std::iter::once(None)) {
            if remaining == 0 {
                break;
            }
            let mut used = remaining;
            let mut id = None;
            if let Some(lot) = lot {
                id = Some(lot.get::<_, &str>(0));
                used = remaining.min(lot.get::<_, i64>(1));
                tx.execute(r#"UPDATE "InventoryLot" SET "quantityOnHand"="quantityOnHand"-$2::bigint/100.0,"updatedAt"=now() WHERE id=$1"#,&[&id,&used]).await?;
            } else if tracked {
                return Err(Failure::Stale);
            }
            tx.execute(r#"INSERT INTO "InventoryMovement"(id,"organizationId","clinicId","itemId","lotId","performedById",type,quantity,"referenceType","referenceId")
            VALUES($1,$2,$3,$4,$5,$6,'CONSUMPTION',$7::bigint/100.0,'TreatmentServiceProgressEvent',$8)"#,&[&auth::id()?,&a.org,&a.clinic,&item,&id,&operator,&used,&event]).await?;
            remaining -= used;
        }
    }
    Ok(())
}
