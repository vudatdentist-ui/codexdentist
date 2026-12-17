use crate::{Failure, Form, HeaderMap, Markup, Pool, Redirect, Result, State, auth, html, views};
use axum::extract::Query;
pub const TITLE: &str = "Biểu mẫu và đồng thuận";
const TYPES: [(&str, &str); 6] = [
    ("CONSENT", "Đồng thuận"),
    ("INTAKE", "Tiếp nhận"),
    ("MEDICAL_HISTORY", "Tiền sử bệnh"),
    ("POST_OP", "Sau điều trị"),
    ("FINANCIAL_POLICY", "Chính sách thanh toán"),
    ("CUSTOM", "Khác"),
];
#[derive(serde::Deserialize, Default)]
#[serde(default)]
pub struct Filter {
    patient: String,
    page: u32,
}

pub async fn index(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Query(f): Query<Filter>,
) -> Result<Markup> {
    let db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.schedule() {
        return Err(Failure::Forbidden);
    }
    let templates=db.query(r#"SELECT id,code,name,version,"requiresSignature",body FROM "FormTemplate" WHERE "organizationId"=$1 AND ("clinicId" IS NULL OR "clinicId"=$2) AND active ORDER BY name,version DESC"#,&[&a.org,&a.clinic]).await?;
    let patient = if f.patient.is_empty() {
        None
    } else {
        Some(db.query_opt(r#"SELECT "fullName" FROM "Patient" WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3"#,&[&f.patient,&a.org,&a.clinic]).await?.ok_or(Failure::Forbidden)?)
    };
    let rows=db.query(r#"SELECT f.id,f."formNo",p."fullName",t.name,t.version,t.body,f.status::text,t."requiresSignature",f.responses->>'notes',
 f."expiresAt"<=now(),to_char(f."expiresAt"+interval '7 hours','DD/MM/YYYY HH24:MI')
 FROM "PatientForm" f JOIN "Patient" p ON p.id=f."patientId" AND p."organizationId"=$1 AND p."clinicId"=$2
 JOIN "FormTemplate" t ON t.id=f."templateId" AND t."organizationId"=$1 AND (t."clinicId" IS NULL OR t."clinicId"=$2)
 WHERE f."organizationId"=$1 AND (f."clinicId" IS NULL OR f."clinicId"=$2) AND ($3='' OR p.id=$3)
 ORDER BY f."createdAt" DESC,f.id LIMIT 21 OFFSET $4"#,&[&a.org,&a.clinic,&f.patient,&(20*i64::from(f.page))]).await?;
    Ok(views::workspace(
        &a,
        TITLE,
        html! {
            (views::metrics([
                ("Mẫu đang dùng",templates.len() as i64),
                ("Phiếu trên trang",rows.len().min(20) as i64),
                ("Đã giao trên trang",rows.iter().take(20).filter(|r|r.get::<_,&str>(6)=="SENT").count() as i64),
                ("Đã hoàn tất trên trang",rows.iter().take(20).filter(|r|r.get::<_,&str>(6)=="COMPLETED").count() as i64)
            ]))
            div.workbench{
                div.split id="forms" data-tab=(crate::language::text("Phiếu bệnh nhân")) data-count=(rows.len().min(20)){
                section.panel.stack{
                    @if let Some(p)=patient{
                        h2{(p.get::<_,&str>(0))}
                        @if !templates.is_empty(){
                            form.stack method="post" action="/forms"{
                                input type="hidden" name="patient" value=(f.patient);
                                input type="hidden" name="id" value=(auth::id()?);
                                label{"Mẫu áp dụng" select name="template" required{
                                        option value=""{"Chọn biểu mẫu"}
                                        @for t in &templates{option value=(t.get::<_,&str>(0)){(t.get::<_,&str>(2)) " · " (t.get::<_,&str>(3)) @if t.get::<_,bool>(4){" · Cần ký"}}}
                                }}
                                label{"Ngày cuối tiếp nhận" input type="date" name="expires";}
                                button name="action" value="assign"{"Giao phiếu"}
                        }}
                        a href="/forms"{"Tất cả phiếu"}
                    }@else{a href="/patients"{"Chọn hồ sơ bệnh nhân để giao phiếu"}}
                }
                section.panel{
                    h2{"Phiếu bệnh nhân"}
                    @if rows.is_empty(){p{"Chưa có phiếu."}}
                    @for r in rows.iter().take(20){
                        @let state=r.get::<_,&str>(6);
                        @let expired=r.get::<_,Option<bool>>(9).unwrap_or(false);
                        @let label=match state{"VOID"=>"Đã hủy","COMPLETED"=>"Đã hoàn tất","EXPIRED"=>"Hết hạn",_ if expired=>"Hết hạn","SENT"=>"Đã giao",_=>"Nháp"};
                        details.note{
                            summary{(r.get::<_,&str>(2)) " · " (r.get::<_,&str>(3)) " · " (label)}
                            small{(r.get::<_,&str>(1)) " · Phiên bản " (r.get::<_,&str>(4)) @if let Some(date)=r.get::<_,Option<&str>>(10){" · Hết hạn lúc " (date)}}
                            p{(r.get::<_,Option<&str>>(5).unwrap_or_default())}
                            @if let Some(notes)=r.get::<_,Option<&str>>(8){p{(notes)}}
                            @if state!="VOID"{
                                @let identity=html!{input type="hidden" name="id" value=(r.get::<_,&str>(0));input type="hidden" name="previous" value=(state);};
                                @if !expired&&matches!(state,"DRAFT"|"SENT"){
                                    @if r.get::<_,bool>(7){p{"Phiếu cần chữ ký. Không thể hoàn tất thủ công."}}@else{
                                        form.stack method="post" action="/forms"{(identity) label{"Phản hồi" textarea name="notes" maxlength="8000" required{}}button name="action" value="complete"{"Hoàn tất phiếu"}}
                                }}
                                details{summary{"Hủy phiếu"}form.stack method="post" action="/forms"{(identity) label{"Lý do hủy" input name="reason" maxlength="500" required;}button name="action" value="void"{"Xác nhận hủy"}}}
                        }}
                    }
                    form.pager method="get" action="/forms"{input type="hidden" name="patient" value=(f.patient);
                        @if f.page>0{button name="page" value=(f.page-1){"Trang trước"}}
                        @if rows.len()>20{button name="page" value=(f.page+1){"Trang sau"}}}
                }
                }
                section.panel.stack id="templates" data-tab=(crate::language::text("Thư viện mẫu")) data-count=(templates.len()){
                    h2{"Thư viện mẫu"}
                    details.note{summary{"Tạo mẫu hoặc phiên bản mới"}
                        form.stack method="post" action="/forms"{
                            input type="hidden" name="id" value=(auth::id()?);
                            label{"Loại" select name="kind"{@for (k,v) in TYPES{option value=(k){(v)}}}}
                            @for (key,label) in [("code","Mã mẫu"),("name","Tên mẫu"),("version","Phiên bản")]{ label{(label) input name=(key) maxlength="120" required;} }
                            label{"Nội dung" textarea name="body" maxlength="8000" required{}}
                            label.confirm{input type="checkbox" name="signature";"Yêu cầu chữ ký"}
                            button name="action" value="create"{"Lưu phiên bản"}
                    }}
                    @for t in templates{details.note{summary{(t.get::<_,&str>(1)) " · " (t.get::<_,&str>(2)) " · " (t.get::<_,&str>(3))}p{(t.get::<_,Option<&str>>(5).unwrap_or_default())}a href={"/forms/template-print/" (t.get::<_,&str>(0))}{"In biểu mẫu"}}}
                }
                section.panel id="storage" data-tab=(crate::language::text("Lưu trữ & chữ ký")){
                    h2{"Lưu trữ & chữ ký"}
                    dl{
                        div{dt{"Hồ sơ"} dd{"Phiếu được lưu theo bệnh nhân và chi nhánh."}}
                        div{dt{"Chữ ký"} dd{"Phiếu cần chữ ký không thể hoàn tất thủ công."}}
                        div{dt{"Phiên bản"} dd{"Mỗi phiếu dùng phiên bản mẫu đã chọn khi giao."}}
                    }
                }
            }
        },
    ))
}

#[derive(serde::Deserialize, Default)]
#[serde(default)]
pub struct Entry {
    action: String,
    id: String,
    kind: String,
    code: String,
    name: String,
    version: String,
    body: String,
    signature: String,
    template: String,
    patient: String,
    expires: String,
    previous: String,
    notes: String,
    reason: String,
}
fn form_error(e: tokio_postgres::Error) -> Failure {
    if e.code() == Some(&tokio_postgres::error::SqlState::UNIQUE_VIOLATION) {
        Failure::Stale
    } else {
        e.into()
    }
}
pub async fn save(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Entry>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.schedule() {
        return Err(Failure::Forbidden);
    }
    if f.id.is_empty()
        || (matches!(f.action.as_str(), "create" | "assign")
            && (f.id.len() != 64 || !f.id.bytes().all(|b| b.is_ascii_hexdigit())))
    {
        return Err(Failure::Invalid);
    }
    let tx = db.transaction().await?;
    let mut reason = None;
    let (event, entity) = match f.action.as_str() {
        "create" => {
            if !TYPES.iter().any(|(k, _)| *k == f.kind)
                || [&f.code, &f.name, &f.version]
                    .iter()
                    .any(|v| v.trim().is_empty() || v.chars().count() > 120)
                || f.body.trim().is_empty()
                || f.body.chars().count() > 8000
                || !matches!(f.signature.as_str(), "" | "on")
            {
                return Err(Failure::Invalid);
            }
            tx.execute(r#"INSERT INTO "FormTemplate"(id,"organizationId","clinicId","createdById",type,code,name,version,schema,body,"requiresSignature","updatedAt")
 VALUES($1,$2,$3,$4,$5::text::"FormTemplateType",upper($6),$7,$8,'{"fields":[{"id":"notes","label":"Responses","type":"textarea","required":true}]}',$9,$10,now())"#,&[&f.id,&a.org,&a.clinic,&a.user,&f.kind,&f.code.trim(),&f.name.trim(),&f.version.trim(),&f.body.trim(),&(f.signature=="on")]).await.map_err(form_error)?;
            ("form_template.upserted", "FormTemplate")
        }
        "assign" => {
            if !f.expires.is_empty()&&!tx.query_one(r#"SELECT CASE WHEN $1::text ~ '^[0-9]{4}-[0-9]{2}-[0-9]{2}$' AND pg_input_is_valid($1,'date') THEN $1::text::date >= (now() AT TIME ZONE 'Asia/Ho_Chi_Minh')::date ELSE false END"#,&[&f.expires]).await?.get::<_,bool>(0){return Err(Failure::Invalid)}
            let number = crate::document::Series::Form.next(&tx).await?;
            let inserted=tx.execute(r#" INSERT INTO "PatientForm"(id,"organizationId","clinicId","patientId","templateId","requestedById","formNo",status,"sentAt","expiresAt","updatedAt")
 SELECT $1,$2,$3,p.id,t.id,$6,$8,'SENT',now(),nullif($7,'')::date+interval '17 hours',now()
 FROM "Patient" p,"FormTemplate" t WHERE p.id=$4 AND p."organizationId"=$2 AND p."clinicId"=$3
 AND t.id=$5 AND t."organizationId"=$2 AND (t."clinicId" IS NULL OR t."clinicId"=$3) AND t.active"#,
 &[&f.id,&a.org,&a.clinic,&f.patient,&f.template,&a.user,&f.expires,&number]).await.map_err(form_error)?;
            if inserted != 1 {
                return Err(Failure::Forbidden);
            }
            ("patient_form.sent", "PatientForm")
        }
        "complete" | "void" => {
            let void = f.action == "void";
            if void {
                if f.reason.trim().is_empty() || f.reason.chars().count() > 500 {
                    return Err(Failure::Invalid);
                }
                reason = Some(f.reason.trim());
            } else if f.notes.trim().is_empty() || f.notes.chars().count() > 8000 {
                return Err(Failure::Invalid);
            }
            tx.query_opt(r#"SELECT id FROM "PatientForm" WHERE id=$1 AND "organizationId"=$2 AND ("clinicId" IS NULL OR "clinicId"=$3) FOR UPDATE"#,&[&f.id,&a.org,&a.clinic]).await?.ok_or(Failure::Forbidden)?;
            let changed=tx.execute(r#"UPDATE "PatientForm" f SET status=CASE WHEN $5 THEN 'VOID' ELSE 'COMPLETED' END::"PatientFormStatus",
 responses=CASE WHEN $5 THEN f.responses ELSE jsonb_build_object('notes',$6::text,'completedBy',(SELECT "fullName" FROM "User" WHERE id=$7 AND "organizationId"=$2)) END,
 "completedAt"=CASE WHEN $5 THEN f."completedAt" ELSE now() END,"updatedAt"=now()
 FROM "Patient" p,"FormTemplate" t WHERE f.id=$1 AND f."organizationId"=$2 AND (f."clinicId" IS NULL OR f."clinicId"=$3)
 AND p.id=f."patientId" AND p."organizationId"=$2 AND p."clinicId"=$3 AND t.id=f."templateId" AND t."organizationId"=$2 AND (t."clinicId" IS NULL OR t."clinicId"=$3)
 AND f.status::text=$4 AND f.status<>'VOID' AND ($5 OR (f.status IN ('DRAFT','SENT') AND NOT t."requiresSignature" AND f."signatureUrl" IS NULL AND (f."expiresAt" IS NULL OR f."expiresAt">clock_timestamp())))"#,&[&f.id,&a.org,&a.clinic,&f.previous,&void,&f.notes.trim(),&a.user]).await?;
            if changed != 1 {
                return Err(Failure::Stale);
            }
            (
                if void {
                    "patient_form.voided"
                } else {
                    "patient_form.completed"
                },
                "PatientForm",
            )
        }
        _ => return Err(Failure::Invalid),
    };
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
 VALUES($1,$2,$3,$4,$5,$6,jsonb_strip_nulls(jsonb_build_object('clinicId',$7::text,'reason',$8::text)))"#,&[&auth::id()?,&a.org,&a.user,&event,&entity,&f.id,&a.clinic,&reason]).await?;
    tx.commit().await?;
    Ok(Redirect::to("/forms"))
}
