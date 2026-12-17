use crate::{
    Failure, Form, HeaderMap, Markup, Pool, Redirect, Result, State, auth, html, intake::SOURCES,
    views,
};
use axum::extract::Query;
use serde::Deserialize;
pub const TITLE: &str = "Chăm sóc khách hàng";
const STATES: [(&str, &str); 7] = [
    ("NEW", "Mới"),
    ("CONTACTED", "Đã liên hệ"),
    ("CONSULT_BOOKED", "Đã hẹn tư vấn"),
    ("VISITED", "Đã đến"),
    ("LOST", "Không tiếp tục"),
    ("RECALL", "Hẹn lại"),
    ("CONVERTED", "Đã chuyển đổi"),
];
const KINDS: [(&str, &str); 8] = [
    ("CALL", "Gọi điện"),
    ("ZALO", "Zalo"),
    ("SMS", "Tin nhắn"),
    ("EMAIL", "Email"),
    ("NOTE", "Ghi chú"),
    ("TASK", "Công việc"),
    ("VISIT", "Đến khám"),
    ("FOLLOW_UP", "Chăm sóc sau hẹn"),
];
fn label<'a>(options: &'a [(&str, &str)], key: &'a str) -> &'a str {
    options.iter().find(|(k, _)| *k == key).map_or(key, |x| x.1)
}
#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Filter {
    q: String,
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
    if f.q.len() > 180 || f.page > 20000 {
        return Err(Failure::Invalid);
    }
    let rows=db.query(r#"SELECT l.id,l.name,l.phone,l.status::text,l.source,l.note,l."patientId",to_char(l."nextFollowUpAt"+interval '7 hours','DD/MM/YYYY'),l."lostReason",l.xmin::text
        FROM "CrmLead" l WHERE l."organizationId"=$1 AND l."clinicId"=$2
        AND (l."patientId" IS NULL OR EXISTS(SELECT FROM "Patient" WHERE id=l."patientId" AND "organizationId"=$1 AND "clinicId"=$2))
        AND strpos(lower(concat_ws(' ',l.name,l.phone,l.email)),lower($3))>0
        ORDER BY l."nextFollowUpAt" NULLS LAST,l."updatedAt" DESC,l.id LIMIT 26 OFFSET $4"#,&[&a.org,&a.clinic,&f.q.trim(),&(25*i64::from(f.page))]).await?;
    let ids: Vec<&str> = rows.iter().take(25).map(|r| r.get(0)).collect();
    let activities=db.query(r#"SELECT * FROM (SELECT id,"leadId",type::text,subject,body,to_char("dueAt"+interval '7 hours','DD/MM/YYYY') due,
        "completedAt" IS NULL AS pending,row_number() OVER(PARTITION BY "leadId" ORDER BY "completedAt" NULLS FIRST,"createdAt" DESC) pos
        FROM "CrmActivity" WHERE "organizationId"=$1 AND "clinicId"=$2 AND "leadId"=ANY($3)) x WHERE pos<=20 ORDER BY pos"#,&[&a.org,&a.clinic,&ids]).await?;
    Ok(views::workspace(
        &a,
        TITLE,
        html! {
            details.panel{summary{"Nhắc hẹn điều trị"}
                p{"Tạo một việc gọi lại trong 24 giờ cho mỗi bệnh nhân còn điều trị, chưa có lịch sắp tới và chưa có việc nhắc hẹn đang mở. Tối đa 300 hồ sơ mỗi lần."}
                form method="post" action="/crm/recall"{button name="confirm" value="yes"{"Tạo việc nhắc hẹn"}}
            }
            @let pending_count=activities.iter().filter(|r|r.get::<_,bool>(6)).count();
            (views::metrics([
                ("Lead trên trang",ids.len() as i64),
                ("Hẹn lại",rows.iter().take(25).filter(|r|r.get::<_,&str>(3)=="RECALL").count() as i64),
                ("Hoạt động trên trang",activities.len() as i64),
                ("Cần chăm sóc",pending_count as i64)
            ]))
            div.crm-actions{
            details.new-entry data-dialog=(crate::language::text("Đóng")){summary{"Thêm khách hàng"}
                form.stack method="post" action="/crm"{
                    input type="hidden" name="id" value=(auth::id()?);
                    label{"Họ tên" input name="name" required maxlength="150";}
                    label{"Điện thoại" input type="tel" name="phone" maxlength="32";}
                    label{"Email" input type="email" name="email" maxlength="254";}
                    label{"Nguồn khách" select name="source"{@for (key,text) in SOURCES{option value=(key){(text)}}}}
                    label{"Liên hệ lại" input type="date" name="due";}
                    label{"Ghi chú" textarea name="note" maxlength="1000"{}}
                    button name="op" value="new"{"Thêm khách"}
                }
            }
            @if !ids.is_empty(){
                        details.new-entry data-dialog=(crate::language::text("Đóng")){summary{"Thêm hoạt động"}
                            form.stack method="post" action="/crm"{
                                label{"Khách hàng" select name="lead" required{
                                    option value=""{"Chọn khách hàng"}
                                    @for r in rows.iter().take(25){
                                        option value=(r.get::<_,&str>(0)){(r.get::<_,&str>(1)) " · " (r.get::<_,Option<&str>>(2).unwrap_or(""))}
                                    }
                                }}
                                input type="hidden" name="id" value=(auth::id()?);
                                label{"Loại" select name="kind"{@for (key,text) in KINDS{option value=(key){(text)}}}}
                                label{"Tiêu đề" input name="subject" maxlength="200" required;}
                                label{"Nội dung" textarea name="note" maxlength="1000"{}}
                                label{"Hạn theo dõi" input type="date" name="due";}
                                button name="op" value="log"{"Lưu hoạt động"}
                            }
                        }
            }
            }
            form.search method="get" action="/crm"{
                input type="search" name="q" aria-label="Tìm khách" value=(f.q) placeholder="Họ tên, điện thoại, email";
                button{"Tìm kiếm"}
            }
            @let task_list=|pending:bool|html!{
                @if !activities.iter().any(|row|row.get::<_,bool>(6)==pending){p{"Chưa có hoạt động trên trang này."}}
                @for r in rows.iter().take(25){
                    @let id=r.get::<_,&str>(0);
                        @for task in activities.iter().filter(|t|t.get::<_,&str>(1)==id && t.get::<_,bool>(6)==pending){
                            div.item{b{(r.get::<_,&str>(1))}small{(r.get::<_,Option<&str>>(2).unwrap_or(""))}p{b{(label(&KINDS,task.get(2))) " · " (task.get::<_,&str>(3))} " " (task.get::<_,Option<&str>>(4).unwrap_or(""))}
                            @if task.get::<_,bool>(6){
                                form method="post" action="/crm"{
                                    input type="hidden" name="lead" value=(id);
                                    input type="hidden" name="id" value=(task.get::<_,&str>(0));
                                    small{(task.get::<_,Option<&str>>(5).unwrap_or(""))}
                                    button name="op" value="finish"{"Hoàn tất"}
                                }
                            }@else{small{"Đã hoàn tất"}}}
                        }
                }
            };
            div.workbench{
                section.panel id="queue" data-tab=(crate::language::text("Cần chăm sóc")) data-count=(pending_count){
                    (task_list(true))
                }
            section.panel id="leads" data-tab="Lead" data-count=(ids.len()) data-selected[!f.q.is_empty()]{
                @if rows.is_empty(){p{"Chưa có khách hàng phù hợp."}}
                @for r in rows.iter().take(25){
                    @let id=r.get::<_,&str>(0);
                    @let status=r.get::<_,&str>(3);
                    details.note{
                        summary{(r.get::<_,&str>(1)) " · " (label(&STATES,status)) @if let Some(due)=r.get::<_,Option<&str>>(7){" · Hẹn " (due)}}
                        p{(r.get::<_,Option<&str>>(2).unwrap_or("")) " · " (label(&SOURCES,r.get::<_,Option<&str>>(4).unwrap_or("")))}
                        p{(r.get::<_,Option<&str>>(5).unwrap_or(""))}
                        @if let Some(reason)=r.get::<_,Option<&str>>(8){p{(reason)}}
                        @if let Some(patient)=r.get::<_,Option<&str>>(6){
                            form action="/patients" method="get"{button name="q" value=(patient){"Xem hồ sơ"}}
                        }@else{
                            form.stack method="post" action="/crm"{
                                input type="hidden" name="id" value=(id);
                                input type="hidden" name="version" value=(r.get::<_,&str>(9));
                                label{"Trạng thái" select name="kind"{@for (key,text) in STATES{ @if key!="CONVERTED"{option value=(key) selected[key==status]{(text)}}}}}
                                label{"Lý do không tiếp tục" input name="note" maxlength="300";}
                                button name="op" value="status"{"Cập nhật"}
                                @if r.get::<_,Option<&str>>(2).is_some(){button name="op" value="convert"{"Chuyển thành bệnh nhân"}}
                            }
                        }
                    }
                }
            }
                section.panel id="activities" data-tab=(crate::language::text("Lịch sử hoạt động")) data-count=(activities.len()-pending_count){
                    (task_list(false))
                }
                form.pager method="get" action="/crm"{
                    input type="hidden" name="q" value=(f.q);
                    @if f.page>0{button name="page" value=(f.page-1){"Trước"}}
                    @if rows.len()>25{button name="page" value=(f.page+1){"Tiếp"}}
                }
            }
        },
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Op {
    New,
    Log,
    Finish,
    Status,
    Convert,
}
#[derive(Deserialize)]
pub struct Input {
    op: Op,
    id: String,
    #[serde(default)]
    lead: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    phone: String,
    #[serde(default)]
    source: String,
    #[serde(default)]
    email: String,
    #[serde(default)]
    note: String,
    #[serde(default)]
    subject: String,
    #[serde(default)]
    due: String,
    #[serde(default)]
    version: String,
}

pub async fn save(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Input>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.schedule() {
        return Err(Failure::Forbidden);
    }
    if f.note.chars().count() > 1000
        || f.subject.chars().count() > 200
        || f.name.chars().count() > 150
        || f.phone.len() > 32
        || f.email.len() > 254
        || matches!(f.op, Op::New | Op::Log)
            && (f.id.len() != 64 || !f.id.bytes().all(|v| v.is_ascii_hexdigit()))
    {
        return Err(Failure::Invalid);
    }
    let tx = db.transaction().await?;
    if !f.due.is_empty()
        && !tx
            .query_one(
                "SELECT $1::text ~ '^[0-9]{4}-[0-9]{2}-[0-9]{2}$' AND pg_input_is_valid($1,'date')",
                &[&f.due],
            )
            .await?
            .get::<_, bool>(0)
    {
        return Err(Failure::Invalid);
    }
    let mut entity = "CrmLead";
    let action = if matches!(f.op, Op::New) {
        if f.name.trim().is_empty() || !SOURCES.iter().any(|(key, _)| *key == f.source) {
            return Err(Failure::Invalid);
        }
        if tx.execute(r#"INSERT INTO "CrmLead"(id,"organizationId","clinicId","ownerId",name,phone,email,source,note,"nextFollowUpAt","updatedAt")
        VALUES($1,$2,$3,$4,$5,nullif($6,''),nullif($7,''),$8,nullif($9,''),nullif($10,'')::date-interval '7 hours',now()) ON CONFLICT DO NOTHING"#,
        &[&f.id,&a.org,&a.clinic,&a.user,&f.name.trim(),&f.phone.trim(),&f.email.trim(),&f.source,&f.note.trim(),&f.due]).await?!=1{return Err(Failure::Stale)}
        "crm_lead.created"
    } else {
        let lead = if matches!(f.op, Op::Log | Op::Finish) {
            entity = "CrmActivity";
            &f.lead
        } else {
            &f.id
        };
        let row = tx
            .query_opt(
                r#"SELECT l."patientId",l.name,l.phone,l.email,l.source FROM "CrmLead" l
        WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 FOR UPDATE"#,
                &[lead, &a.org, &a.clinic],
            )
            .await?
            .ok_or(Failure::Forbidden)?;
        let patient = row.get::<_, Option<&str>>(0);
        // A concurrent conversion can create its patient while we wait for the lead lock.
        // Check that link in a fresh read-committed snapshot.
        if let Some(id)=patient && tx.query_opt(r#"SELECT id FROM "Patient" WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3"#,&[&id,&a.org,&a.clinic]).await?.is_none(){
            return Err(Failure::Forbidden)
        }
        match f.op {
            Op::Log | Op::Finish => {
                let log = matches!(f.op, Op::Log);
                if log{
                    if !KINDS.iter().any(|(key,_)|*key==f.kind)||f.subject.trim().is_empty(){return Err(Failure::Invalid)}
                    if tx.execute(r#"INSERT INTO "CrmActivity"(id,"organizationId","clinicId","leadId","patientId","actorId",type,subject,body,"dueAt","completedAt","updatedAt")
                    VALUES($1,$2,$3,$4,$5,$6,$7::text::"CrmActivityType",$8,nullif($9,''),nullif($10,'')::date-interval '7 hours',CASE WHEN $10='' THEN now() END,now()) ON CONFLICT DO NOTHING"#,
                    &[&f.id,&a.org,&a.clinic,lead,&patient,&a.user,&f.kind,&f.subject.trim(),&f.note.trim(),&f.due]).await?!=1{return Err(Failure::Stale)}
                }else if tx.execute(r#"UPDATE "CrmActivity" SET "completedAt"=now(),"updatedAt"=now() WHERE id=$1 AND "leadId"=$2 AND "organizationId"=$3 AND "clinicId"=$4 AND "completedAt" IS NULL"#,&[&f.id,lead,&a.org,&a.clinic]).await?!=1{return Err(Failure::Stale)}
                tx.execute(r#"UPDATE "CrmLead" SET "nextFollowUpAt"=(SELECT min("dueAt") FROM "CrmActivity" WHERE "leadId"=$1 AND "organizationId"=$2 AND "clinicId"=$3 AND "completedAt" IS NULL),
                status=CASE WHEN NOT $4::boolean OR status='CONVERTED' THEN status WHEN $5::text='VISIT' THEN 'VISITED' ELSE 'CONTACTED' END,"updatedAt"=now() WHERE id=$1"#,&[lead,&a.org,&a.clinic,&log,&f.kind]).await?;
                if log {
                    "crm_activity.created"
                } else {
                    "crm_activity.completed"
                }
            }
            Op::Status => {
                if patient.is_some()
                    || f.kind == "CONVERTED"
                    || !STATES.iter().any(|(k, _)| *k == f.kind)
                {
                    return Err(Failure::Invalid);
                }
                if tx.execute(r#"UPDATE "CrmLead" SET status=$2::text::"LeadStatus","lostReason"=CASE WHEN $2='LOST' THEN nullif($3,'') END,"updatedAt"=now() WHERE id=$1 AND xmin::text=$4"#,&[lead,&f.kind,&f.note.trim(),&f.version]).await?!=1{return Err(Failure::Stale)}
                "crm_lead.status_updated"
            }
            Op::Convert => {
                if patient.is_some() {
                    return Err(Failure::Stale);
                }
                let phone = row
                    .get::<_, Option<&str>>(2)
                    .filter(|s| !s.is_empty())
                    .ok_or(Failure::Invalid)?;
                let source = row
                    .get::<_, Option<&str>>(4)
                    .filter(|s| SOURCES.iter().any(|(k, _)| k == s))
                    .unwrap_or("OTHER");
                let id = auth::id()?;
                tx.execute(r#"INSERT INTO "Patient"(id,"organizationId","clinicId","fullName",phone,email,"leadSource","updatedAt") VALUES($1,$2,$3,$4,$5,$6,$7,now()) ON CONFLICT("organizationId",phone) DO NOTHING"#,
                &[&id,&a.org,&a.clinic,&row.get::<_,&str>(1),&phone,&row.get::<_,Option<&str>>(3),&source]).await?;
                let p=tx.query_opt(r#"SELECT id FROM "Patient" WHERE "organizationId"=$1 AND "clinicId"=$2 AND phone=$3 FOR UPDATE"#,&[&a.org,&a.clinic,&phone]).await?.ok_or(Failure::Forbidden)?;
                tx.execute(r#"UPDATE "CrmLead" SET "patientId"=$2,status='CONVERTED',"convertedAt"=now(),"lostReason"=NULL,"updatedAt"=now() WHERE id=$1"#,&[lead,&p.get::<_,&str>(0)]).await?;
                "crm_lead.converted"
            }
            Op::New => return Err(Failure::Invalid),
        }
    };
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId") VALUES($1,$2,$3,$4,$5,$6)"#,&[&auth::id()?,&a.org,&a.user,&action,&entity,&f.id]).await?;
    tx.commit().await?;
    Ok(Redirect::to("/crm"))
}

#[derive(Deserialize)]
pub struct Recall {
    confirm: String,
}

pub async fn recall(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Recall>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.schedule() {
        return Err(Failure::Forbidden);
    }
    if f.confirm != "yes" {
        return Err(Failure::Invalid);
    }
    let tx = db.transaction().await?;
    // The following statement must see recalls committed while waiting for another batch.
    tx.query_one(
        "SELECT pg_advisory_xact_lock(hashtextextended($1,0))",
        &[&format!("recalls/{}", a.clinic)],
    )
    .await?;
    let count = tx
        .execute(include_str!("recall.sql"), &[&a.org, &a.clinic, &a.user])
        .await? as i64;
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
   VALUES($1,$2,$3,'crm.recall_tasks_generated','CrmActivity',$4,jsonb_build_object('createdCount',$5::bigint))"#,
   &[&auth::id()?,&a.org,&a.user,&a.clinic,&count]).await?;
    tx.commit().await?;
    Ok(Redirect::to("/crm"))
}
