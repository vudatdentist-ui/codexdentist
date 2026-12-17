use crate::{
    Failure, Form, HeaderMap, Markup, Pool, Redirect, Result, State, auth, document::Series, html,
    views,
};
use axum::extract::Query;
use std::collections::{HashMap, HashSet};
use tokio_postgres::Transaction;
pub const TITLE: &str = "Đơn thuốc";
const SLOTS: usize = 12;
type Fields = HashMap<String, String>;
fn field<'a>(data: &'a Fields, key: &str) -> &'a str {
    data.get(key).map_or("", |s| s.trim())
}

struct Line<'a> {
    medication: Option<&'a str>,
    name: String,
    strength: Option<String>,
    sig: &'a str,
    quantity: &'a str,
    refills: i32,
    days: Option<i32>,
    instructions: &'a str,
}
async fn lines<'a>(tx: &Transaction<'_>, org: &str, f: &'a Fields) -> Result<Vec<Line<'a>>> {
    let mut seen = HashSet::new();
    // Never silently discard a prescription line from a stale editor.
    for key in f.keys() {
        let base = key.trim_end_matches(|c: char| c.is_ascii_digit());
        if base.len() != key.len() {
            let index = key[base.len()..]
                .parse::<usize>()
                .map_err(|_| Failure::Invalid)?;
            if index >= SLOTS
                || key != &format!("{base}{index}")
                || !matches!(
                    base,
                    "med" | "name" | "sig" | "quantity" | "days" | "refills" | "instructions"
                )
            {
                return Err(Failure::Invalid);
            }
        }
    }
    let mut items = Vec::new();
    for i in 0..SLOTS {
        let value = |k: &str| field(f, &format!("{k}{i}"));
        let medication = value("med");
        let manual = value("name");
        let sig = value("sig");
        if [
            "med",
            "name",
            "sig",
            "quantity",
            "days",
            "refills",
            "instructions",
        ]
        .iter()
        .all(|k| value(k).is_empty())
        {
            continue;
        }
        if sig.is_empty() || medication.is_empty() == manual.is_empty() {
            return Err(Failure::Invalid);
        }
        let (name, strength) = if medication.is_empty() {
            (manual.to_owned(), None)
        } else {
            let r = tx
                .query_opt(
                    r#"SELECT "genericName",strength FROM "MedicationCatalogItem"
                WHERE id=$1 AND "organizationId"=$2 AND active"#,
                    &[&medication, &org],
                )
                .await?
                .ok_or(Failure::Forbidden)?;
            (r.get(0), r.get(1))
        };
        if !seen.insert(
            name.split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase(),
        ) {
            return Err(Failure::Invalid);
        }
        let number = |key: &str, min: i32| -> Result<Option<i32>> {
            let s = value(key);
            if s.is_empty() {
                return Ok(None);
            }
            let n = s.parse().map_err(|_| Failure::Invalid)?;
            if n < min {
                return Err(Failure::Invalid);
            }
            Ok(Some(n))
        };
        items.push(Line {
            medication: (!medication.is_empty()).then_some(medication),
            name,
            strength,
            sig,
            quantity: value("quantity"),
            days: number("days", 1)?,
            refills: number("refills", 0)?.unwrap_or_default(),
            instructions: value("instructions"),
        });
    }
    if items.is_empty() {
        return Err(Failure::Invalid);
    }
    Ok(items)
}
async fn store_lines(
    tx: &Transaction<'_>,
    id: &str,
    items: Vec<Line<'_>>,
    template: bool,
) -> Result<()> {
    for r in items {
        let key = auth::id()?;
        if template {
            tx.execute(r#"INSERT INTO "PrescriptionTemplateItem"(id,"templateId","medicationId","drugName",sig,quantity,refills,"durationDays",instructions)
                VALUES($1,$2,$3,$4,$5,nullif($6,''),$7,$8,nullif($9,''))"#,
                &[&key,&id,&r.medication,&r.name,&r.sig,&r.quantity,&r.refills,&r.days,&r.instructions]).await?;
        } else {
            tx.execute(r#"INSERT INTO "PrescriptionItem"(id,"prescriptionId","medicationId","drugName",sig,quantity,refills,"durationDays",instructions,strength)
                VALUES($1,$2,$3,$4,$5,nullif($6,''),$7,$8,nullif($9,''),$10)"#,
                &[&key,&id,&r.medication,&r.name,&r.sig,&r.quantity,&r.refills,&r.days,&r.instructions,&r.strength]).await?;
        }
    }
    Ok(())
}
pub async fn save(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Fields>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.clinical() {
        return Err(Failure::Forbidden);
    }
    let v = |key: &str| field(&f, key);
    let (action, id, patient, code, name) =
        (v("action"), v("id"), v("patient"), v("code"), v("name"));
    if id.is_empty()
        || f.values().any(|s| s.chars().count() > 2000)
        || (!matches!(action, "sign" | "print")
            && (id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit())))
        || (matches!(action, "med" | "template") && (code.is_empty() || name.is_empty()))
    {
        return Err(Failure::Invalid);
    }
    let tx = db.transaction().await?;
    let (event, kind) = match action {
        "med" => {
            let warnings: Vec<_> = v("warnings")
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect();
            let count=tx.execute(r#"INSERT INTO "MedicationCatalogItem"(id,"organizationId",code,"genericName","brandName",strength,form,warnings,"updatedAt")
                VALUES($1,$2,upper($3),$4,nullif($5,''),nullif($6,''),nullif($7,''),$8,now()) ON CONFLICT DO NOTHING"#,
                &[&id,&a.org,&code,&name,&v("brand"),&v("strength"),&v("form"),&warnings]).await?;
            if count != 1 {
                return Err(Failure::Stale);
            }
            ("medication.upserted", "MedicationCatalogItem")
        }
        "template" | "draft" => {
            let items = lines(&tx, &a.org, &f).await?;
            let template = action == "template";
            let event = if template {
                let count=tx.execute(r#"INSERT INTO "PrescriptionTemplate"(id,"organizationId","clinicId","createdById",code,name,diagnosis,instructions,"updatedAt")
                    VALUES($1,$2,$3,$4,upper($5),$6,nullif($7,''),nullif($8,''),now()) ON CONFLICT DO NOTHING"#,
                    &[&id,&a.org,&a.clinic,&a.user,&code,&name,&v("diagnosis"),&v("notes")]).await?;
                if count != 1 {
                    return Err(Failure::Stale);
                }
                ("prescription_template.upserted", "PrescriptionTemplate")
            } else {
                tx.query_opt(r#"SELECT id FROM "Patient" WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 FOR SHARE"#,&[&patient,&a.org,&a.clinic]).await?.ok_or(Failure::Forbidden)?;
                let number = Series::Prescription.next(&tx).await?;
                let count=tx.execute(r#"INSERT INTO "Prescription"(id,"organizationId","clinicId","patientId","prescriberId","prescriptionNo",diagnosis,notes,"updatedAt")
                    VALUES($1,$2,$3,$4,$5,$6,nullif($7,''),nullif($8,''),now()) ON CONFLICT DO NOTHING"#,
                    &[&id,&a.org,&a.clinic,&patient,&a.user,&number,&v("diagnosis"),&v("notes")]).await?;
                if count != 1 {
                    return Err(Failure::Stale);
                }
                ("prescription.created", "Prescription")
            };
            store_lines(&tx, id, items, template).await?;
            event
        }
        "sign" | "print" => {
            let sign = action == "sign";
            let count=tx.execute(r#"UPDATE "Prescription" r SET
                status=CASE WHEN $5 THEN 'SIGNED' ELSE r.status END,
                "signedAt"=CASE WHEN $5 THEN now() ELSE r."signedAt" END,
                "printedAt"=CASE WHEN $5 THEN r."printedAt" ELSE now() END,"updatedAt"=now()
                FROM "Patient" p WHERE r.id=$1 AND r."organizationId"=$2 AND r."clinicId"=$3 AND p.id=r."patientId"
                AND p."organizationId"=$2 AND p."clinicId"=$3 AND r."printedAt" IS NULL
                AND (($5 AND r.status='DRAFT' AND r."prescriberId"=$4) OR (NOT $5 AND r.status='SIGNED'))
                AND EXISTS(SELECT FROM "PrescriptionItem" WHERE "prescriptionId"=r.id)"#,&[&id,&a.org,&a.clinic,&a.user,&sign]).await?;
            if count != 1 {
                return Err(Failure::Stale);
            }
            (
                if sign {
                    "prescription.signed"
                } else {
                    "prescription.printed"
                },
                "Prescription",
            )
        }
        _ => return Err(Failure::Invalid),
    };
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
        VALUES($1,$2,$3,$4,$5,$6,jsonb_build_object('clinicId',$7::text))"#,&[&auth::id()?,&a.org,&a.user,&event,&kind,&id,&a.clinic]).await?;
    tx.commit().await?;
    Ok(Redirect::to("/pharmacy"))
}

#[derive(Default, serde::Deserialize)]
#[serde(default)]
pub struct Filter {
    patient: String,
    template: String,
    page: u32,
    print: String,
}

pub async fn printable(
    State(pool): State<Pool>,
    headers: HeaderMap,
    axum::extract::Path(no): axum::extract::Path<String>,
) -> Result<Markup> {
    let id = {
        let db = pool.get().await?;
        let a = auth::actor(&db, &headers).await?;
        if !a.clinical() {
            return Err(Failure::Forbidden);
        }
        db.query_opt(r#"SELECT id FROM "Prescription" WHERE "organizationId"=$1 AND "clinicId"=$2 AND "prescriptionNo"=$3 AND status='SIGNED'"#,&[&a.org,&a.clinic,&no]).await?.ok_or(Failure::Forbidden)?.get(0)
    };
    index(
        State(pool),
        headers,
        Query(Filter {
            print: id,
            ..Default::default()
        }),
    )
    .await
}
pub async fn index(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Query(f): Query<Filter>,
) -> Result<Markup> {
    let db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.clinical() {
        return Err(Failure::Forbidden);
    }
    let records=db.query(r#"SELECT r.id,r."prescriptionNo",r.status::text,p."fullName",u."fullName",r."prescriberId"=$3,
        r.diagnosis,r.notes,to_char(r."signedAt"+interval '7 hours','DD/MM/YYYY HH24:MI'),r."printedAt" IS NOT NULL,
        array(SELECT concat_ws(' · ',i."drugName",i.strength,i.sig,i.quantity,i."durationDays"||' ngày',
            CASE WHEN i.refills>0 THEN 'Cấp lại '||i.refills||' lần' END,i.instructions)
            FROM "PrescriptionItem" i WHERE i."prescriptionId"=r.id ORDER BY i."drugName",i.id),
        coalesce(p."medicalAlerts",'{}'),to_char(r."createdAt"+interval '7 hours','DD/MM/YYYY')
        FROM "Prescription" r JOIN "Patient" p ON p.id=r."patientId" AND p."organizationId"=$1 AND p."clinicId"=$2
        JOIN "User" u ON u.id=r."prescriberId" AND u."organizationId"=$1
        WHERE r."organizationId"=$1 AND r."clinicId"=$2 AND ($4='' OR r."patientId"=$4)
        AND ($5='' OR (r.id=$5 AND r.status='SIGNED'))
        ORDER BY r."createdAt" DESC,r.id LIMIT 21 OFFSET $6"#,&[&a.org,&a.clinic,&a.user,&f.patient,&f.print,&(20*i64::from(f.page))]).await?;
    if !f.print.is_empty() {
        let r = records.first().ok_or(Failure::Forbidden)?;
        return Ok(views::page(
            TITLE,
            html! {
                main.paper{h1{(TITLE)}p{(a.clinic_name)}(detail(r))
                    div.no-print{p{"Dùng chức năng in của trình duyệt, sau đó xác nhận nếu đã in thành công."}
                        @if !r.get::<_,bool>(9){(action("print",r.get(0),"Xác nhận đã in"))}
                        a href="/pharmacy"{"Quay lại đơn thuốc"}
                    }
                }
            },
        ));
    }
    let patient = if f.patient.is_empty() {
        None
    } else {
        Some(db.query_opt(r#"SELECT "fullName",coalesce("medicalAlerts",'{}') FROM "Patient" WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3"#,&[&f.patient,&a.org,&a.clinic]).await?.ok_or(Failure::Forbidden)?)
    };
    let meds=db.query(r#"SELECT id,concat_ws(' · ',code,"genericName",strength,form,"brandName",array_to_string(warnings,', '))
        FROM "MedicationCatalogItem" WHERE "organizationId"=$1 AND active ORDER BY "genericName",code"#,&[&a.org]).await?;
    let templates=db.query(r#"SELECT id,name,diagnosis,instructions,code FROM "PrescriptionTemplate"
        WHERE "organizationId"=$1 AND ("clinicId" IS NULL OR "clinicId"=$2) AND active ORDER BY name,code"#,&[&a.org,&a.clinic]).await?;
    let chosen = templates.iter().find(|r| r.get::<_, &str>(0) == f.template);
    if !f.template.is_empty() && chosen.is_none() {
        return Err(Failure::Forbidden);
    }
    let preset = if chosen.is_some() {
        let rows=db.query(r#"SELECT "medicationId","drugName",sig,quantity,"durationDays"::text,refills::text,instructions
            FROM "PrescriptionTemplateItem" WHERE "templateId"=$1 ORDER BY "drugName",id"#,&[&f.template]).await?;
        if rows.len() > SLOTS
            || rows.iter().any(|r| {
                r.get::<_, Option<&str>>(0)
                    .is_some_and(|id| !meds.iter().any(|m| m.get::<_, &str>(0) == id))
            })
        {
            return Err(Failure::Stale);
        }
        rows
    } else {
        Vec::new()
    };
    Ok(views::workspace(
        &a,
        TITLE,
        html! {
            (views::metrics([
                ("Thuốc",meds.len() as i64),
                ("Mẫu đơn",templates.len() as i64),
                ("Đơn trên trang",records.len().min(20) as i64),
                ("Đã ký trên trang",records.iter().take(20).filter(|r|r.get::<_,&str>(2)=="SIGNED").count() as i64)
            ]))
            div.workbench{
                div.split id="prescriptions" data-tab=(crate::language::text("Đơn thuốc")){
                section.panel.stack{
                    @if let Some(p)=patient{
                        h2{(p.get::<_,&str>(0))}
                        @for note in p.get::<_,Vec<String>>(1){b{(note)}}
                        a href="/pharmacy"{"Tất cả đơn thuốc"}
                    }@else{a href="/patients"{"Chọn hồ sơ bệnh nhân để kê đơn"}}
                    @if !templates.is_empty(){
                        form.stack method="get" action="/pharmacy"{
                            input type="hidden" name="patient" value=(f.patient);
                            label{"Đơn mẫu" select name="template"{
                                option value=""{"Đơn trống"}
                                @for t in &templates{
                                    option value=(t.get::<_,&str>(0)) selected[t.get::<_,&str>(0)==f.template]{(t.get::<_,&str>(4)) " · " (t.get::<_,&str>(1))}
                                }
                            }}
                            button{"Nạp mẫu"}
                        }
                    }
                    @if let Some(r)=chosen{a href={"/pharmacy/template-print/" (r.get::<_,&str>(0))}{"In mẫu đơn thuốc"}}
                    details.note id="new-template" open[chosen.is_some()]{
                        summary{@if f.patient.is_empty(){"Tạo đơn mẫu"}@else{"Lập đơn thuốc"}}
                        form.stack method="post" action="/pharmacy"{
                            input type="hidden" name="id" value=(auth::id()?);
                            input type="hidden" name="patient" value=(f.patient);
                            @if f.patient.is_empty(){
                                label{"Mã mẫu" input name="code" required;}
                                label{"Tên đơn mẫu" input name="name" required;}
                            }
                            @for (key,label,col) in [("diagnosis","Chẩn đoán",2),("notes","Lời dặn",3)]{
                                label{(label) textarea name=(key) maxlength="2000"{(chosen.and_then(|r|r.get::<_,Option<&str>>(col)).unwrap_or_default())}}
                            }
                            @for i in 0..SLOTS{
                                @let value=|col:usize|preset.get(i).and_then(|r|r.get::<_,Option<&str>>(col)).unwrap_or_default();
                                details.note open[i==0||i<preset.len()]{
                                    summary{"Thuốc " (i+1) " " (value(1))}
                                    label{"Danh mục và cảnh báo" select name=(format!("med{i}")){
                                        option value=""{"Nhập tên thủ công"}
                                        @for m in &meds{
                                            option value=(m.get::<_,&str>(0)) selected[m.get::<_,&str>(0)==value(0)]{(m.get::<_,&str>(1))}
                                        }
                                    }}
                                    label{"Tên thuốc ngoài danh mục" input name=(format!("name{i}")) value=(if value(0).is_empty(){value(1)}else{""});}
                                    @for (key,label,col) in [("sig","Cách dùng",2),("quantity","Số lượng",3),("days","Số ngày",4),("refills","Số lần cấp lại",5),("instructions","Hướng dẫn thêm",6)]{
                                        label{(label) input name=(format!("{key}{i}")) maxlength="2000" value=(value(col));}
                                    }
                                }
                            }
                            @if f.patient.is_empty(){button name="action" value="template"{"Lưu đơn mẫu"}}@else{button name="action" value="draft"{"Lưu nháp để kiểm tra"}}
                        }
                    }
                }
                section.panel{
                    h2{"Lịch sử kê đơn"}
                    @if records.is_empty(){p{"Chưa có đơn thuốc."}}
                    @for r in records.iter().take(20){
                        @let status=r.get::<_,&str>(2);
                        @let state=match status{"DRAFT"=>"Nháp","SIGNED" if r.get::<_,bool>(9)=>"Đã in","SIGNED"=>"Đã ký","DISPENSED"=>"Đã cấp",_=>"Đã hủy"};
                        details.note{
                            summary{(r.get::<_,&str>(3)) " · " (r.get::<_,&str>(12)) " · " (state)}
                            (detail(r))
                            @if status=="DRAFT"&&r.get::<_,bool>(5){
                                @for note in r.get::<_,Vec<String>>(11){p{b{(note)}}}
                                (action("sign",r.get(0),"Xác nhận ký đơn"))
                            }
                            @if status=="SIGNED"{
                                form method="get" action="/pharmacy"{button name="print" value=(r.get::<_,&str>(0)){"Mở bản in"}}
                            }
                        }
                    }
                    form.pager method="get" action="/pharmacy"{
                        input type="hidden" name="patient" value=(f.patient);
                        @if f.page>0{button name="page" value=(f.page-1){"Trang trước"}}
                        @if records.len()>20{button name="page" value=(f.page+1){"Trang sau"}}
                    }
                }
                }
                section.panel.stack id="medications" data-tab=(crate::language::text("Thư viện thuốc")){
                    h2{"Thư viện thuốc"}
                    details.note{summary{"Thêm thuốc vào danh mục"}
                        form.stack method="post" action="/pharmacy"{
                            input type="hidden" name="id" value=(auth::id()?);
                            @for (key,label) in [("code","Mã thuốc"),("name","Tên hoạt chất"),("brand","Tên thương mại"),("strength","Hàm lượng"),("form","Dạng bào chế")]{
                                label{(label) input name=(key) required[matches!(key,"code"|"name")];}
                            }
                            label{"Cảnh báo, mỗi dòng một mục" textarea name="warnings" maxlength="2000"{}}
                            button name="action" value="med"{"Lưu thuốc"}
                        }
                    }
                    @for m in &meds{div.item{(m.get::<_,&str>(1))}}
                }
                section.panel.stack id="templates" data-tab=(crate::language::text("Mẫu đơn thuốc")){
                    h2{"Mẫu đơn thuốc"}
                    a href="/pharmacy#new-template"{"Tạo đơn mẫu"}
                    @for template in &templates{
                        div.item{
                            b{(template.get::<_,&str>(4)) " · " (template.get::<_,&str>(1))}
                            a href={"/pharmacy/template-print/" (template.get::<_,&str>(0))}{"In mẫu đơn thuốc"}
                            form method="get" action="/pharmacy"{
                                input type="hidden" name="patient" value=(f.patient);
                                button name="template" value=(template.get::<_,&str>(0)){"Nạp mẫu"}
                            }
                        }
                    }
                }
            }
        },
    ))
}
fn detail(r: &tokio_postgres::Row) -> Markup {
    html! {
        h3{(r.get::<_,&str>(1)) " · " (r.get::<_,&str>(3))}
        @if let Some(v)=r.get::<_,Option<&str>>(6){p{"Chẩn đoán · " (v)}}
        ol{@for item in r.get::<_,Vec<String>>(10){li{(item)}}}
        @if let Some(v)=r.get::<_,Option<&str>>(7){p{"Lời dặn · " (v)}}
        p{"Người kê đơn · " (r.get::<_,&str>(4)) @if let Some(date)=r.get::<_,Option<&str>>(8){br;"Đã ký lúc " (date)}}
    }
}
fn action(kind: &str, id: &str, label: &str) -> Markup {
    html! {form method="post" action="/pharmacy"{
        input type="hidden" name="id" value=(id);
        button name="action" value=(kind){(label)}
    }}
}
