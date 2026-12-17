use crate::language::text as t;
use crate::{Failure, HeaderMap, Markup, Pool, Result, State, auth, html, views};
use axum::extract::Query;

#[derive(Default, serde::Deserialize)]
#[serde(default)]
pub struct Filter {
    #[serde(alias = "patientId")]
    patient: String,
    q: String,
    page: u32,
    comments: u32,
    files: u32,
    notes: u32,
    progress: u32,
    plans: u32,
    chart: String,
    kind: String,
}

const TITLE: &str = "Hành trình điều trị";
const PAGE: usize = 50;

// One snapshot for authorization and all events. Appointments have no tenant
// column; their patient and clinic must both match the authorized profile.
const TIMELINE: &str = r#"
WITH profile AS (
    SELECT id,"fullName",phone,email,address,"visitReason","medicalAlerts",
      extract(year FROM age((now() AT TIME ZONE 'Asia/Ho_Chi_Minh')::date,("dateOfBirth"+interval '7 hours')::date))::int years,
      to_char("dateOfBirth"+interval '7 hours','DD/MM/YYYY') dob,
      (SELECT CASE WHEN d."expiresAt"<=now() AND d.status='GRANTED' THEN 'EXPIRED' ELSE d.status::text END
         FROM "PatientConsent" d WHERE d."patientId"=p.id AND d.purpose=$8 ORDER BY d."createdAt" DESC,d.id DESC LIMIT 1) consent,
      (SELECT count(*) FROM "Appointment" a WHERE $4 AND a."patientId"=p.id AND a."clinicId"=$2) visits
    FROM "Patient" p
    WHERE "organizationId"=$1 AND "clinicId"=$2 AND id=$3
), services AS (
    SELECT s.id, s."serviceName", s."createdAt", s.status, s."currentProgressPercent"
    FROM "TreatmentService" s JOIN profile p ON s."patientId"=p.id
    WHERE s."organizationId"=$1 AND s."clinicId"=$2
), events(kind,id,stamp,title,state,progress) AS (
    SELECT 'service', id, "createdAt", "serviceName", status::text,
           trim_scale("currentProgressPercent")::text || '%'
    FROM services
    UNION ALL
    SELECT 'progress', e.id, e."occurredAt", s."serviceName", NULL,
           trim_scale(e."fromProgressPercent")::text || '% → ' ||
           trim_scale(e."toProgressPercent")::text || '%'
    FROM "TreatmentServiceProgressEvent" e JOIN services s ON e."treatmentServiceId"=s.id
    WHERE e."organizationId"=$1 AND e."clinicId"=$2
    UNION ALL
    SELECT 'appointment', a.id, a."startsAt", a.reason, a.status::text, NULL
    FROM "Appointment" a JOIN profile p ON a."patientId"=p.id
    WHERE $4 AND a."clinicId"=$2
    UNION ALL
    SELECT 'clinical',n.id,n."createdAt",u."fullName",
           CASE WHEN n."lockedAt" IS NULL THEN 'DRAFT' ELSE 'LOCKED' END,NULL
    FROM "ClinicalNote" n JOIN profile p ON p.id=n."patientId"
    JOIN "User" u ON u.id=n."authorId" AND u."organizationId"=$1 WHERE $7
    UNION ALL
    SELECT 'billing',r.id,r."receivedAt",r."receiptNo",NULL,NULL
    FROM "Receipt" r JOIN profile p ON p.id=r."patientId"
    WHERE $10 AND r."organizationId"=$1 AND r."clinicId"=$2 AND r.method<>'credit_balance'
    UNION ALL
    SELECT 'files',f.id,f."createdAt",f.title,NULL,NULL
    FROM "PatientFile" f JOIN profile p ON p.id=f."patientId"
    WHERE $7 AND f."organizationId"=$1 AND f."clinicId"=$2 AND f."virusScanStatus"='CLEAN'
      AND (f."retentionUntil" IS NULL OR f."retentionUntil">now())
), page AS (
    SELECT * FROM events WHERE ($9='' OR kind=$9 OR ($9='treatment' AND kind IN ('service','progress'))) ORDER BY stamp DESC, kind, id LIMIT $5 OFFSET $6
)
SELECT p.*, e.kind, e.title, e.state, e.progress,
       to_char(e.stamp + interval '7 hours','HH24:MI') AS moment, to_char(e.stamp+interval '7 hours','DD/MM/YYYY') AS day,
       ev.note, ARRAY(SELECT u."fullName" FROM unnest(ARRAY[ev."consultantId",ev."performedById",ev."clinicalSupportId",ev."assistantPrimaryId",ev."assistantSecondaryId"]) WITH ORDINALITY AS person(uid,pos)
        LEFT JOIN "User" u ON u.id=person.uid AND u."organizationId"=$1 ORDER BY person.pos) participants
FROM profile p LEFT JOIN page e ON true
LEFT JOIN "TreatmentServiceProgressEvent" ev ON $7::boolean AND e.kind='progress' AND ev.id=e.id AND ev."organizationId"=$1 AND ev."clinicId"=$2
ORDER BY e.stamp DESC, e.kind, e.id"#;

pub fn service_pager(patient: &str, key: &str, page: u32, more: bool) -> Markup {
    html! {
        @if page>0 || more{
            form.pager method="get" action={"/journey#" (key)}{
                input type="hidden" name="patient" value=(patient);
                @if page>0{button name=(key) value=(page-1){(t("Mới hơn"))}}
                @if more{button name=(key) value=(page+1){(t("Cũ hơn"))}}
            }
        }
    }
}

fn heading(label: &'static str, path: &'static str) -> Markup {
    html! {h2.record-title{
        svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"{path d=(path){}}
        (t(label))
    }}
}

fn status(value: &str) -> &'static str {
    t(match value {
        "DRAFT" => "Bản nháp",
        "LOCKED" => "Đã khóa",
        "REQUESTED" => "Chờ xác nhận",
        "CONFIRMED" => "Đã xác nhận",
        "ARRIVED" => "Đã đến",
        "IN_CHAIR" => "Đang khám",
        "NO_SHOW" => "Không đến",
        "CANCELLED" => {
            return if crate::language::code() == "en" {
                "Cancelled"
            } else {
                "Đã hủy"
            };
        }
        "COMPLETED" => "Hoàn tất",
        "PLANNED" => "Đã lên kế hoạch",
        "IN_PROGRESS" => "Đang điều trị",
        _ => "Chưa rõ trạng thái",
    })
}

pub async fn index(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Query(f): Query<Filter>,
) -> Result<Markup> {
    let db = pool.get().await?;
    let actor = auth::actor(&db, &headers).await?;
    if f.q.len() > 160
        || f.q.contains('\0')
        || f.patient.len() > 160
        || f.patient.contains('\0')
        || !matches!(
            f.kind.as_str(),
            "" | "service"
                | "progress"
                | "appointment"
                | "clinical"
                | "billing"
                | "files"
                | "treatment"
        )
        || f.page > 20000
        || f.comments > 20000
        || f.files > 20000
        || f.notes > 20000
        || f.progress > 20000
        || f.plans > 20000
    {
        return Err(Failure::Invalid);
    }
    if f.patient.is_empty() {
        return Ok(views::workspace(
            &actor,
            TITLE,
            crate::patients::picker(&db, &actor, f.q.trim(), "/journey", &html! {}).await?,
        ));
    }
    let rows = db
        .query(
            &db.prepare_cached(TIMELINE).await?,
            &[
                &actor.org,
                &actor.clinic,
                &f.patient,
                &actor.schedule(),
                &(PAGE as i64 + 1),
                &(i64::from(f.page) * PAGE as i64),
                &actor.clinical(),
                &crate::consent::PURPOSE,
                &f.kind,
                &actor.billing(),
            ],
        )
        .await?;
    let profile = rows.first().ok_or(Failure::Forbidden)?;
    let (chart, progress, (planning, planner), clinical, files, comments, due) = tokio::try_join!(
        crate::chart::panel(&db, &actor, &f.patient, &f.chart),
        crate::progress::panel(&db, &actor, &f.patient, f.progress),
        crate::treatment::panel(&db, &actor, &f.patient, f.plans),
        crate::clinical::history(&db, &actor, &f.patient, f.notes),
        crate::files::panel(&db, &actor, &f.patient, f.files),
        async {
            if actor.schedule() {
                discussion(&db, &actor, &f).await
            } else {
                Ok(html! {})
            }
        },
        crate::patients::patient_due(&db, &actor, &f.patient)
    )?;
    let name = profile.get::<_, &str>("fullName");
    let initials = {
        let mut words = name.split_whitespace();
        words.next().into_iter().chain(words.next_back())
    }
    .filter_map(|w| w.chars().next())
    .collect::<String>()
    .to_uppercase();
    let services = actor.clinical() || !planning.0.is_empty();
    let links = [
        ("chart-admin", "Hành chính", true),
        ("chart-note", "Khám & kế hoạch", actor.clinical()),
        ("chart-odontogram", "Odontogram", actor.clinical()),
        ("chart-services", "Dịch vụ", services),
        ("chart-timeline", "Timeline", true),
    ];
    let body = html! {
        div.stack.record {
            details.switch-profile{summary{(t("Chọn hồ sơ bệnh nhân"))}
                (crate::patients::picker(&db,&actor,"","/journey",&html!{}).await?)
            }
            nav.record-nav aria-label=(t("Mục bệnh án")) {
                @for (i,(id,label,visible)) in links.iter().enumerate(){
                    @if *visible{a href={"#" (id)} {span{"0" (i+1)} (t(label))}}
                }
            }
            section.panel id="chart-admin" {
                (heading("Thông tin hành chính","M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2M9 11a4 4 0 1 0 0-8 4 4 0 0 0 0 8M22 21v-2a4 4 0 0 0-3-3.9M16 3.1a4 4 0 0 1 0 7.8"))
                div.identity{
                    span.monogram aria-hidden="true"{(initials)}
                    div{
                        small{(t("Hồ sơ bệnh nhân"))}
                        h2.name{(name)}
                        div.meta{
                            span.chip{(crate::patients::code(&f.patient))}
                            span{(profile.get::<_,&str>("phone"))}
                            @if let Some(email)=profile.get::<_,Option<&str>>("email").filter(|s|!s.is_empty()){span{(email)}}
                            span{(actor.clinic_name)}
                        }
                    }
                }
                div.statistics{
                    div{small{(t("Tuổi"))}strong{@if let Some(years)=profile.get::<_,Option<i32>>("years"){(years)}@else{"—"}}}
                    div{small{(t("Đồng ý xử lý dữ liệu"))}strong{(t(match profile.get::<_,Option<&str>>("consent"){Some("GRANTED")=>"Đã đồng ý",Some("REVOKED")=>"Đã thu hồi",None=>"Chưa ghi nhận",_=>"Hết hạn"}))}}
                    @if actor.schedule(){div{small{(t("Buổi hẹn"))}strong{(profile.get::<_,i64>("visits"))}}}
                    @if let Some(due)=due{div{small{(t("Còn phải thu"))}strong{(crate::billing::exact(due))}}}
                }
                details.note{
                    summary{(t("Thông tin mở rộng"))}
                    dl{
                        @for (label,key) in [("Ngày sinh","dob"),("Địa chỉ","address"),("Lý do khám","visitReason")]{
                            dt{(t(label))}dd{(profile.get::<_,Option<&str>>(key).filter(|s|!s.is_empty()).unwrap_or("—"))}
                        }
                    }
                }
                @if actor.clinical(){
                    @for alert in profile.get::<_,Option<Vec<Option<&str>>>>("medicalAlerts").unwrap_or_default().into_iter().flatten(){
                        @if !alert.is_empty(){span.alert-flag{(alert)}}
                    }
                }
                div.record-actions{
                    @for (href,label,enabled) in [("/patients","Xem hồ sơ",true),("/tasks","Công việc của hồ sơ",crate::tasks::allowed(&actor)),("/schedule","Xem lịch hẹn",actor.schedule())]{
                        @if enabled{form method="get" action=(href){button name=(if href=="/patients"{"q"}else{"patient"}) value=(f.patient){(t(label))}}}
                    }
                }
            }
            @if actor.clinical(){
                section.panel id="chart-note"{
                    (heading("Khám và kế hoạch điều trị","M4 3v5a5 5 0 0 0 10 0V3M4 3h2M12 3h2M9 13v3a5 5 0 0 0 10 0v-3M19 13a2 2 0 1 0 0-4 2 2 0 0 0 0 4"))
                    (clinical)
                }
                section.panel id="chart-odontogram"{
                    (heading("Odontogram","M2 12h5l3-9 4 18 3-9h5"))
                    (chart)
                    (planner)
                }
            }
            @if services{
                section.panel id="chart-services"{
                    (heading("Dịch vụ điều trị","M4 6h2m4 0h10M4 12h2m4 0h10M4 18h2m4 0h10"))
                    (progress)
                    (planning)
                }
            }
            section.panel id="chart-timeline"{
                (heading("Timeline bệnh án","M3 11a9 9 0 1 1 2 7M3 4v7h7M12 7v6l3 2"))
                form.event-filters data-local[f.kind.is_empty() && f.page==0 && rows.len()<=PAGE] method="get" action="/journey#chart-timeline"{
                    input type="hidden" name="patient" value=(f.patient);
                    @for (key,label,visible) in [("","Tất cả",true),("appointment","Lịch hẹn",actor.schedule()),("clinical","Lâm sàng",actor.clinical()),("treatment","Điều trị",true),("billing","Thanh toán",actor.billing()),("files","Tệp",actor.clinical()),("service","Dịch vụ",f.kind=="service"),("progress","Tiến độ",f.kind=="progress")]{
                        @if visible{
                            button name="kind" value=(key) aria-pressed=(key==f.kind){(t(label))}
                        }
                    }
                }
                p.empty-filter hidden{(t("Chưa có mốc điều trị trên trang này."))}
                @for (index,row) in rows.iter().take(PAGE).enumerate(){
                    @if let Some(kind) = row.get::<_, Option<&str>>("kind") {
                        @let date=row.get::<_,&str>("day");
                        @if index==0 || rows[index-1].get::<_,&str>("day")!=date{h3.day{(date)}}
                        div.event data-event=(kind) {
                            small { (row.get::<_, &str>("moment")) " · "
                                @match kind {
                                    "clinical" => { (t("Ghi chú lâm sàng")) },
                                    "billing" => { (t("Phiếu thu")) },
                                    "files" => { (t("Tệp bệnh nhân")) },
                                    "service" => { (t("Tạo dịch vụ")) },
                                    "progress" => { (t("Cập nhật tiến độ")) },
                                    _ => { (t("Lịch hẹn")) },
                                }
                            }
                            b { (row.get::<_, &str>("title")) }
                            @if let Some(state) = row.get::<_, Option<&str>>("state") {
                                span {
                                    @if kind == "service" { (t("Hiện tại · ")) }
                                    (status(state))
                                }
                            }
                            @if let Some(progress) = row.get::<_, Option<&str>>("progress") {
                                span { (t("Tiến độ ")) (progress) }
                            }
                            @if kind=="progress" && actor.clinical(){
                                details.note{
                                    summary{(t("Chi tiết tiến độ"))}
                                    dl{
                                        @for (label,name) in crate::progress::ROLES.iter().zip(row.get::<_,Vec<Option<&str>>>("participants")){
                                            @if let Some(name)=name{dt{(t(label))}dd{(name)}}
                                        }
                                        @if let Some(note)=row.get::<_,Option<&str>>("note"){dt{(t("Ghi chú"))}dd{(note)}}
                                    }
                                }
                            }
                        }
                    } @else {
                        p { (t("Chưa có mốc điều trị trên trang này.")) }
                    }
                }
                @if f.page > 0 || rows.len() > PAGE {
                    form.pager method="get" action="/journey#chart-timeline" {
                        input type="hidden" name="kind" value=(f.kind);
                        input type="hidden" name="patient" value=(f.patient);
                        @if f.page > 0 { button name="page" value=(f.page-1) { (t("Mới hơn")) } }
                        @if rows.len() > PAGE { button name="page" value=(f.page+1) { (t("Cũ hơn")) } }
                    }
                }
                (comments)
                (files)
            }
        }
    };
    Ok(views::workspace(&actor, TITLE, body))
}

async fn discussion(db: &deadpool_postgres::Client, a: &auth::Actor, f: &Filter) -> Result<Markup> {
    let args: &[&(dyn tokio_postgres::types::ToSql + Sync)] = &[&a.org, &a.clinic, &f.patient];
    let selectable=db.query(&db.prepare_cached(r#"SELECT id,title FROM "PatientFile" WHERE "organizationId"=$1 AND "clinicId"=$2 AND "patientId"=$3
 AND "storageProvider"='local' AND "virusScanStatus"='CLEAN' AND ("retentionUntil" IS NULL OR "retentionUntil">now()) ORDER BY "createdAt" DESC,id LIMIT 100"#).await?,args).await?;
    let rows=db.query(&db.prepare_cached(r#"SELECT c.id,coalesce(u."fullName",'Nhân viên'),c.body,to_char(c."createdAt"+interval '7 hours','DD/MM/YYYY HH24:MI')
 FROM "JourneyComment" c LEFT JOIN "User" u ON u.id=c."authorId" AND u."organizationId"=$1
 WHERE c."organizationId"=$1 AND c."clinicId"=$2 AND c."patientId"=$3 ORDER BY c."createdAt" DESC,c.id LIMIT 21 OFFSET $4"#).await?,&[&a.org,&a.clinic,&f.patient,&(i64::from(f.comments)*20)]).await?;
    let ids: Vec<&str> = rows.iter().take(20).map(|r| r.get(0)).collect();
    let files=db.query(&db.prepare_cached(r#"WITH attached AS (
 SELECT "commentId" cid,"patientFileId" fid,"sortOrder" pos FROM "JourneyCommentAttachment" WHERE "commentId"=ANY($4)
 UNION ALL SELECT id,"patientFileId",-1 FROM "JourneyComment" WHERE id=ANY($4) AND "organizationId"=$1 AND "clinicId"=$2 AND "patientId"=$3)
 SELECT cid,f.id,f.title FROM attached JOIN "PatientFile" f ON f.id=fid AND f."organizationId"=$1 AND f."clinicId"=$2 AND f."patientId"=$3
 WHERE f."storageProvider"='local' AND f."virusScanStatus"='CLEAN' AND (f."retentionUntil" IS NULL OR f."retentionUntil">now())
 GROUP BY cid,f.id,f.title ORDER BY cid,min(pos),f.id"#).await?,&[&a.org,&a.clinic,&f.patient,&ids]).await?;
    Ok(html! {
       details.note open[f.comments>0]{
           summary{(t("Trao đổi nội bộ"))}
           form.stack method="post" action="/journey/comment"{
               input type="hidden" name="id" value=(auth::id()?);
               input type="hidden" name="patient" value=(f.patient);
               label{(t("Nội dung")) textarea name="body" maxlength="4000" rows="3"{}}
               @if !selectable.is_empty(){
                   details{summary{(t("Đính kèm từ hồ sơ (tối đa 10 tệp)"))}
                       @for file in selectable{
                           label.confirm{input type="checkbox" name=(format!("file_{}",file.get::<_,&str>(0)));(file.get::<_,&str>(1))}
                       }
                   }
               }
               button{(t("Ghi trao đổi"))}
           }
           @for row in rows.iter().take(20){
               article.note{
                   b{(row.get::<_,&str>(1))} small{" · " (row.get::<_,&str>(3))}
                   p.post-copy{(row.get::<_,&str>(2))}
                   @for file in files.iter().filter(|r|r.get::<_,&str>(0)==row.get::<_,&str>(0)){
                       @let id=file.get::<_,&str>(1);
                       p{(t("Tệp · ")) (file.get::<_,&str>(2))
                          @if a.clinical()&&crate::files::configured()&&crate::files::valid_id(id){a href=(format!("/patient-files/{id}")){(t(" Tải bản gốc"))}}
                       }
                   }
               }
           }
           form.pager method="get" action="/journey"{
             input type="hidden" name="patient" value=(f.patient);
             @if f.comments>0{button name="comments" value=(f.comments-1){(t("Mới hơn"))}}
             @if rows.len()>20{button name="comments" value=(f.comments+1){(t("Cũ hơn"))}}
           }
       }
    })
}

pub async fn comment(
    State(pool): State<Pool>,
    headers: HeaderMap,
    crate::Form(data): crate::Form<std::collections::BTreeMap<String, String>>,
) -> Result<crate::Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.schedule() {
        return Err(Failure::Forbidden);
    }
    let get = |key: &str| data.get(key).map_or("", |v| v.trim());
    let (id, patient, body) = (get("id"), get("patient"), get("body"));
    let files: Vec<&str> = data
        .keys()
        .filter_map(|key| key.strip_prefix("file_"))
        .collect();
    if !crate::files::valid_id(patient)
        || id.len() != 64
        || !id.bytes().all(|b| b.is_ascii_hexdigit())
        || body.chars().count() > 4000
        || body.contains('\0')
        || files.len() > 10
        || files.is_empty() && body.is_empty()
    {
        return Err(Failure::Invalid);
    }
    let tx = db.transaction().await?;
    tx.query_opt(r#"SELECT id FROM "Patient" WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 FOR SHARE"#,&[&patient,&a.org,&a.clinic]).await?.ok_or(Failure::Forbidden)?;
    if tx.execute(r#"INSERT INTO "JourneyComment"(id,"organizationId","clinicId","patientId","authorId",body,"updatedAt")
    VALUES($1,$2,$3,$4,$5,$6,now()) ON CONFLICT DO NOTHING"#,&[&id,&a.org,&a.clinic,&patient,&a.user,&body]).await?!=1{return Err(Failure::Stale)}
    for (pos, file) in files.iter().enumerate() {
        if !crate::files::valid_id(file) {
            return Err(Failure::Invalid);
        }
        let n=tx.execute(r#"INSERT INTO "JourneyCommentAttachment"(id,"commentId","patientFileId",url,name,"mimeType","sizeBytes","sortOrder")
        SELECT $1,$2,id,'/patient-files/'||id,title,"mimeType","sizeBytes",$7 FROM "PatientFile"
        WHERE id=$3 AND "organizationId"=$4 AND "clinicId"=$5 AND "patientId"=$6 AND "storageProvider"='local'
        AND "virusScanStatus"='CLEAN' AND ("retentionUntil" IS NULL OR "retentionUntil">clock_timestamp()) FOR SHARE"#,
        &[&auth::id()?,&id,file,&a.org,&a.clinic,&patient,&(pos as i32)]).await?;
        if n != 1 {
            return Err(Failure::Forbidden);
        }
    }
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
    VALUES($1,$2,$3,'journey.comment_created','JourneyComment',$4,jsonb_build_object('patientId',$5::text,'fileCount',$6::int))"#,
    &[&auth::id()?,&a.org,&a.user,&id,&patient,&(files.len() as i32)]).await?;
    tx.commit().await?;
    Ok(crate::Redirect::to(&format!("/journey?patient={patient}")))
}
