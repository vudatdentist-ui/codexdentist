use crate::language::text as t;
use crate::{
    Failure, Form, HeaderMap, Markup, Pool, Redirect, Result, State, auth, html,
    patients::{code, money},
};
use deadpool_postgres::Client;

fn allowed(a: &auth::Actor) -> bool {
    a.manages() || a.roles.iter().any(|r| r == "DENTIST")
}

pub async fn panel(
    db: &Client,
    a: &auth::Actor,
    patient: &str,
    page: u32,
) -> Result<(Markup, Markup)> {
    if !allowed(a) {
        return Ok((html! {}, html! {}));
    }
    let items=db.query(&db.prepare_cached(r#"SELECT id,code,name,"defaultPrice"::bigint FROM "ServiceCatalogItem"
    WHERE "organizationId"=$1 AND status='ACTIVE' AND "defaultPrice"=trunc("defaultPrice") AND "defaultPrice">=0 ORDER BY name,code"#).await?,&[&a.org]).await?;
    let planned = db
        .query(
            &format!("{PLANNED} ORDER BY s.\"createdAt\" DESC,s.id LIMIT 26 OFFSET $4"),
            &[&patient, &a.org, &a.clinic, &(i64::from(page) * 25)],
        )
        .await?;
    let adjustments = html! {
        @if !planned.is_empty() || page>0{
         details.note id="plans" open[page>0]{
            summary{(t("Điều chỉnh kế hoạch"))}
            @for r in planned.iter().take(25){
                @let price=r.get::<_,i64>(4);
                @let list=r.get::<_,i64>(5);
                details.note{
                    summary{(r.get::<_,&str>(2)) " · " (r.get::<_,&str>(3)) " · " (money(price))}
                    form.stack method="post" action="/journey/adjust"{
                        input type="hidden" name="patient" value=(patient);
                        input type="hidden" name="id" value=(r.get::<_,&str>(0));
                        input type="hidden" name="version" value=(r.get::<_,&str>(1));
                        input type="hidden" name="list" value=(list);
                        p{(t("Giá niêm yết ")) (money(list))}
                        @if r.get::<_,bool>(6){
                            label{(t("Giảm giá (₫)")) input type="number" min="0" max=(list) name="discount" value=((list-price).max(0)) required;}
                            button name="op" value="discount"{(t("Lưu mức giảm"))}
                        }@else{small{(t("Không thể điều chỉnh giá của dịch vụ này."))}}
                    }
                    @if a.roles.iter().any(|r|r=="OWNER") && r.get::<_,bool>(7){
                        form.stack method="post" action="/journey/adjust"{
                            input type="hidden" name="patient" value=(patient);
                            input type="hidden" name="id" value=(r.get::<_,&str>(0));
                            input type="hidden" name="version" value=(r.get::<_,&str>(1));
                            label.confirm{input type="checkbox" name="confirm" value="yes" required;(t("Xác nhận bỏ dịch vụ khỏi kế hoạch"))}
                            button name="op" value="cancel"{(t("Hủy dịch vụ"))}
                        }
                    }
                }
            }
            (crate::journey::service_pager(patient,"plans",page,planned.len()>25))
         }
        }
    };
    let planner = html! {
        @if !items.is_empty(){
            form.planner.stack aria-label=(t("Lập kế hoạch điều trị")) method="post" action="/journey"{
                div.targets hidden{
                    strong{(t("Chọn răng, nhóm răng hoặc toàn hàm"))}
                    div role="group" aria-label=(t("Vị trí điều trị")){
                        @for (key,label) in [("ARCH_UPPER","Hàm trên"),("ARCH_LOWER","Hàm dưới"),("ARCH_BOTH","Hai hàm"),("TOOTH_GROUP","Nhóm răng")]{
                            button type="button" data-target=(key) aria-pressed="false"{(t(label).to_uppercase())}
                        }
                    }
                    div.selection aria-live="polite" data-empty=(t("Chưa chọn răng hoặc đối tượng điều trị")){}
                }
                label{(t("Chẩn đoán")) input name="diagnosis" maxlength="500";}
                input type="hidden" name="nonce" value=(auth::id()?);
                input type="hidden" name="patient" value=(patient);
                label{(t("Dịch vụ từ thư viện")) select name="catalog" required{
                    option value=""{(t("Chọn dịch vụ"))}
                    @for row in items{
                        @let price=row.get::<_,i64>(3);
                        option value=(format!("{}:{price}",row.get::<_,&str>(0))){
                            (row.get::<_,&str>(1)) " · " (row.get::<_,&str>(2)) " · " (money(price))
                        }
                    }
                }}
                button type="submit"{(t("Thêm dịch vụ"))}
                details.manual open{
                    summary{(t("Vị trí điều trị"))}
                    textarea name="targets" aria-label=(t("Vị trí điều trị")) maxlength="1600" required{}
                    small{(t("Mỗi dòng tạo một dịch vụ riêng. Ghi các răng cùng nhóm trên một dòng, ví dụ R11 R12."))}
                }
            }
        }
    };
    Ok((adjustments, planner))
}

#[derive(serde::Deserialize)]
pub struct Plan {
    patient: String,
    catalog: String,
    diagnosis: String,
    targets: String,
    nonce: String,
}
fn teeth(target: &str) -> Vec<&str> {
    let mut found = Vec::new();
    for (i, _) in target.match_indices('R') {
        if let Some(key) = target.get(i..i + 3)
            && key.as_bytes()[1..].iter().all(u8::is_ascii_digit)
        {
            found.push(key);
        }
    }
    if found.is_empty() {
        found.push(target)
    }
    found
}

pub async fn create(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Plan>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !allowed(&a) {
        return Err(Failure::Forbidden);
    }
    let targets: Vec<_> = f
        .targets
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let (catalog, price) = f.catalog.rsplit_once(':').ok_or(Failure::Invalid)?;
    let price = price.parse::<i64>().map_err(|_| Failure::Invalid)?;
    if targets.is_empty()
        || targets.len() > 32
        || targets
            .iter()
            .any(|v| v.chars().count() > 150 || v.chars().any(char::is_control))
        || f.diagnosis.chars().count() > 500
        || f.diagnosis.chars().any(char::is_control)
        || f.patient.is_empty()
        || !f
            .patient
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        || f.nonce.len() != 64
        || !f.nonce.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(Failure::Invalid);
    }
    let tx = db.transaction().await?;
    tx.query_opt(r#"SELECT id FROM "Patient" WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 FOR UPDATE"#,&[&f.patient,&a.org,&a.clinic]).await?.ok_or(Failure::Forbidden)?;
    let item=tx.query_opt(r#"SELECT s.code,s.name,s."defaultPrice"=$3::bigint,r.id,r.code,r.name,r.version,
    (SELECT count(*) FROM "TreatmentService" WHERE "patientId"=$4 AND "serviceCatalogItemId"=s.id AND "organizationId"=$2)
    FROM "ServiceCatalogItem" s LEFT JOIN "ServiceCompensationRule" r ON r.id=s."defaultCompensationRuleId" AND r."organizationId"=$2
    WHERE s.id=$1 AND s."organizationId"=$2 AND s.status='ACTIVE' AND (s."defaultCompensationRuleId" IS NULL OR r.id IS NOT NULL)
    FOR SHARE OF s"#,&[&catalog,&a.org,&price,&f.patient]).await?.ok_or(Failure::Forbidden)?;
    if price < 0 || !item.get::<_, bool>(2) {
        return Err(Failure::Stale);
    }
    let patient_code = code(&f.patient);
    let prefix = item.get::<_, &str>(0);
    let name = item.get::<_, &str>(1);
    let existing = item.get::<_, i64>(7);
    let rule = |i: usize| item.get::<_, Option<&str>>(i);
    for (i, target) in targets.iter().enumerate() {
        let service_code = format!("{patient_code}-{prefix}{:02}", existing + i as i64 + 1);
        let id = if i == 0 { f.nonce.clone() } else { auth::id()? };
        if tx.execute(r#"INSERT INTO "TreatmentService"(id,"organizationId","clinicId","patientId","createdById","serviceCatalogItemId",
        "serviceCode","serviceName","finalPrice","targetSummary",teeth,"compensationRuleId","compensationRuleCode","compensationRuleName","compensationRuleVersion","updatedAt")
        VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9::bigint,nullif($10,''),$11,$12,$13,$14,$15,now()) ON CONFLICT(id) DO NOTHING"#,
        &[&id,&a.org,&a.clinic,&f.patient,&a.user,&catalog,&service_code,&name,&price,&f.diagnosis.trim(),&teeth(target),&rule(3),&rule(4),&rule(5),&rule(6)]).await?!=1{return Err(Failure::Stale)}
    }
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
    VALUES($1,$2,$3,'journey.treatment_services_created','TreatmentService',$4,jsonb_build_object('patientId',$5::text,'serviceCatalogItemId',$6::text,'count',$7::int))"#,
    &[&auth::id()?,&a.org,&a.user,&f.nonce,&f.patient,&catalog,&(targets.len() as i32)]).await?;
    tx.commit().await?;
    Ok(Redirect::to(&format!(
        "/journey?patient={}#chart-services",
        f.patient
    )))
}

#[cfg(test)]
mod tests {
    #[test]
    fn groups_preserve_labels_and_tooth_order() {
        assert_eq!(super::teeth("Hàm trên"), ["Hàm trên"]);
        assert_eq!(super::teeth("R11, R12"), ["R11", "R12"]);
    }
}

const PLANNED: &str = r#"SELECT s.id,s.xmin::text,s."serviceCode",s."serviceName",s."finalPrice"::bigint,
 coalesce(c."defaultPrice",s."finalPrice")::bigint,
 coalesce(c."defaultPrice"=trunc(c."defaultPrice") AND c."defaultPrice">=0,false)
    AND NOT EXISTS(SELECT FROM "InvoiceItem" i JOIN "Invoice" b ON b.id=i."invoiceId" WHERE i."treatmentServiceId"=s.id AND b.status<>'VOID'),
 NOT EXISTS(SELECT FROM "InvoiceItem" WHERE "treatmentServiceId"=s.id)
    AND NOT EXISTS(SELECT FROM "LabCase" WHERE "treatmentServiceId"=s.id)
 FROM "TreatmentService" s LEFT JOIN "ServiceCatalogItem" c ON c.id=s."serviceCatalogItemId" AND c."organizationId"=$2
 WHERE s."patientId"=$1 AND s."organizationId"=$2 AND s."clinicId"=$3 AND s.status='PLANNED'
 AND s."treatmentPlanId" IS NULL AND s."currentProgressPercent"=0 AND s."finalPrice"=trunc(s."finalPrice")
 AND NOT EXISTS(SELECT FROM "ReceiptAllocation" WHERE "treatmentServiceId"=s.id)
 AND NOT EXISTS(SELECT FROM "TreatmentServiceProgressEvent" WHERE "treatmentServiceId"=s.id)
 AND NOT EXISTS(SELECT FROM "CompensationAccrual" WHERE "treatmentServiceId"=s.id)"#;

#[derive(serde::Deserialize)]
pub struct Adjustment {
    patient: String,
    id: String,
    version: String,
    op: String,
    list: Option<i64>,
    discount: Option<i64>,
    confirm: Option<String>,
}

pub async fn adjust(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Adjustment>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !allowed(&a) || f.op == "cancel" && !a.roles.iter().any(|r| r == "OWNER") {
        return Err(Failure::Forbidden);
    }
    if !f
        .patient
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(Failure::Invalid);
    }
    let tx = db.transaction().await?;
    tx.query_opt(r#"SELECT id FROM "Patient" WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 FOR UPDATE"#,&[&f.patient,&a.org,&a.clinic]).await?.ok_or(Failure::Forbidden)?;
    let row = tx
        .query_opt(
            &format!("{PLANNED} AND s.id=$4 AND s.xmin::text=$5 FOR UPDATE OF s"),
            &[&f.patient, &a.org, &a.clinic, &f.id, &f.version],
        )
        .await?
        .ok_or(Failure::Stale)?;
    let list = row.get::<_, i64>(5);
    let before = row.get::<_, i64>(4);
    let (action, after) = match f.op.as_str() {
        "discount" => {
            if !row.get::<_, bool>(6) || f.list != Some(list) {
                return Err(Failure::Stale);
            }
            let discount = f
                .discount
                .filter(|d| (0..=list).contains(d))
                .ok_or(Failure::Invalid)?;
            let price = list - discount;
            tx.execute(r#"UPDATE "TreatmentService" SET "finalPrice"=$2::bigint,"updatedAt"=now() WHERE id=$1"#,&[&f.id,&price]).await?;
            ("journey.treatment_service_discount_updated", Some(price))
        }
        "cancel" if f.confirm.as_deref() == Some("yes") => {
            if !row.get::<_, bool>(7) {
                return Err(Failure::Stale);
            }
            tx.execute(
                r#"UPDATE "TreatmentService" SET status='CANCELLED',"updatedAt"=now() WHERE id=$1"#,
                &[&f.id],
            )
            .await?;
            ("journey.treatment_service_cancelled", None)
        }
        _ => return Err(Failure::Invalid),
    };
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
 VALUES($1,$2,$3,$4,'TreatmentService',$5,jsonb_build_object('listPrice',$6::bigint,'previousPrice',$7::bigint,'finalPrice',$8::bigint))"#,
 &[&auth::id()?,&a.org,&a.user,&action,&f.id,&list,&before,&after]).await?;
    tx.commit().await?;
    Ok(Redirect::to(&format!(
        "/journey?patient={}#chart-services",
        f.patient
    )))
}
