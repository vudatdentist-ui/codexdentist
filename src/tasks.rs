use crate::{Failure, Form, HeaderMap, Markup, Pool, Redirect, Result, State, auth, html, views};
use axum::extract::Query;
use serde::Deserialize;

pub fn allowed(a: &auth::Actor) -> bool {
    a.schedule() || a.billing()
}
const STAFF: &str = r#"SELECT u.id,u."fullName" FROM "User" u JOIN "UserClinic" m ON m."userId"=u.id AND m."clinicId"=$2
WHERE u."organizationId"=$1 AND u.active AND u.role<>'PATIENT' AND NOT EXISTS(SELECT FROM "UserRoleAssignment" WHERE "userId"=u.id AND active AND role='PATIENT')
AND (NOT EXISTS(SELECT FROM "UserRoleAssignment" WHERE "userId"=u.id) OR EXISTS(SELECT FROM "UserRoleAssignment"
 WHERE "userId"=u.id AND active AND "organizationId"=$1 AND ("clinicId"=$2 OR "clinicId" IS NULL)))
ORDER BY u."fullName",u.id"#;
const LEVELS: [(&str, &str); 3] = [("high", "Cao"), ("medium", "Vừa"), ("low", "Thấp")];

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Filter {
    patient: String,
    done: bool,
    mine: bool,
    page: u32,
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
    if f.page > 20000 || f.patient.len() > 160 {
        return Err(Failure::Invalid);
    }
    let patient = if f.patient.is_empty() {
        None
    } else {
        Some(db.query_opt(r#"SELECT "fullName" FROM "Patient" WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3"#,&[&f.patient,&a.org,&a.clinic]).await?.ok_or(Failure::Forbidden)?)
    };
    let staff = db.query(STAFF, &[&a.org, &a.clinic]).await?;
    let status = if f.done { "DONE" } else { "OPEN" };
    let tasks=db.query(r#"SELECT w.id,w.title,w.detail,w.priority,p."fullName",u."fullName",
 to_char(w."dueAt"+interval '7 hours','DD/MM/YYYY'),coalesce(w."dueAt"<now(),false),
 to_char(w."completedAt"+interval '7 hours','DD/MM/YYYY HH24:MI'),c."fullName"
 FROM "WorkItem" w LEFT JOIN "Patient" p ON p.id=w."patientId" AND p."organizationId"=$1 AND p."clinicId"=$2
 LEFT JOIN "User" u ON u.id=w."assignedToId" AND u."organizationId"=$1
 LEFT JOIN "User" c ON c.id=w."completedById" AND c."organizationId"=$1
 WHERE w."organizationId"=$1 AND w."clinicId"=$2 AND (w."patientId" IS NULL OR p.id IS NOT NULL)
 AND ($3='' OR p.id=$3) AND w.status=$4 AND (NOT $5 OR w."assignedToId"=$6)
 ORDER BY w."completedAt" DESC NULLS LAST,w."dueAt",CASE w.priority WHEN 'high' THEN 0 WHEN 'medium' THEN 1 ELSE 2 END,w."createdAt" DESC,w.id
 LIMIT 31 OFFSET $7"#,&[&a.org,&a.clinic,&f.patient,&status,&f.mine,&a.user,&(i64::from(f.page)*30)]).await?;
    Ok(views::workspace(
        &a,
        "Công việc",
        html! {
           @if let Some(p)=patient{section.panel{h2{(p.get::<_,&str>(0))} a href="/tasks"{"Tất cả hồ sơ"}}}
           details.panel{
             summary{"Giao công việc"}
             form.stack method="post" action="/tasks"{
               input type="hidden" name="op" value="create";
               input type="hidden" name="id" value=(auth::id()?);
               input type="hidden" name="patient" value=(f.patient);
               @if f.patient.is_empty(){small{"Để gắn việc với bệnh nhân, mở Công việc của hồ sơ trong Hành trình điều trị."}}
               label{"Tiêu đề" input name="title" required maxlength="180";}
               label{"Chi tiết" textarea name="detail" maxlength="2000"{}}
               label{"Người phụ trách" select name="assignee"{option value=""{"Chưa phân công"} @for r in staff{option value=(r.get::<_,&str>(0)){(r.get::<_,&str>(1))}}}}
               label{"Ưu tiên" select name="priority"{@for (key,label) in LEVELS{option value=(key) selected[key=="medium"]{(label)}}}}
               label{"Hạn hoàn thành" input type="date" name="due" required;}
               button{"Giao việc"}
             }
           }
           section.panel{
             form.search method="get" action="/tasks"{
               input type="hidden" name="patient" value=(f.patient);
               label{"Trạng thái" select name="done"{option value="false" selected[!f.done]{"Đang mở"} option value="true" selected[f.done]{"Đã hoàn thành"}}}
               label.confirm{input type="checkbox" name="mine" value="true" checked[f.mine];"Việc của tôi"}
               button{"Lọc"}
             }
             @if tasks.is_empty(){p{"Không có công việc phù hợp."}}
             @for r in tasks.iter().take(30){
               @let field=|i:usize|r.get::<_,Option<&str>>(i).unwrap_or("");
               article.note{
                 h2{(field(1))}
                 @if !field(4).is_empty(){p{"Bệnh nhân · " (field(4))}}
                 p{(field(2))}
                 p{@if field(5).is_empty(){"Chưa phân công"}@else{(field(5))}
                   @for (k,label) in LEVELS{@if k==field(3){" · Ưu tiên " (label)}}
                   @if !field(6).is_empty(){" · Hạn " (field(6))}}
                 @if f.done{small{"Đã hoàn thành · " (field(8)) " · " (field(9))}}
                 @else{
                   @if r.get::<_,bool>(7){strong{"Quá hạn"}}
                   form method="post" action="/tasks"{
                       input type="hidden" name="id" value=(field(0));
                       input type="hidden" name="patient" value=(f.patient);
                       button name="op" value="done"{"Hoàn thành"}
                   }
                 }
               }
             }
             form.pager method="get" action="/tasks"{
               input type="hidden" name="patient" value=(f.patient);
               input type="hidden" name="done" value=(f.done);
               input type="hidden" name="mine" value=(f.mine);
               @if f.page>0{button name="page" value=(f.page-1){"Trước"}}
               @if tasks.len()>30{button name="page" value=(f.page+1){"Tiếp"}}
             }
           }
        },
    ))
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Work {
    op: String,
    id: String,
    patient: String,
    assignee: String,
    title: String,
    detail: String,
    due: String,
    priority: String,
}

pub async fn save(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Work>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !allowed(&a) {
        return Err(Failure::Forbidden);
    }
    if f.id.is_empty()
        || f.id.len() > 160
        || !f
            .patient
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(Failure::Invalid);
    }
    let tx = db.transaction().await?;
    let action = match f.op.as_str() {
        "create" => {
            if f.id.len()!=64||!f.id.bytes().all(|b|b.is_ascii_hexdigit())||f.title.trim().is_empty()||f.title.chars().count()>180||f.title.chars().any(char::is_control)||f.detail.chars().count()>2000||f.detail.contains('\0')||!LEVELS.iter().any(|(k,_)|*k==f.priority)
 ||!tx.query_one("SELECT $1::text ~ '^[0-9]{4}-[0-9]{2}-[0-9]{2}$' AND pg_input_is_valid($1,'date')",&[&f.due]).await?.get::<_,bool>(0){return Err(Failure::Invalid)}
            if !f.assignee.is_empty()
                && !tx
                    .query(STAFF, &[&a.org, &a.clinic])
                    .await?
                    .iter()
                    .any(|r| r.get::<_, &str>(0) == f.assignee)
            {
                return Err(Failure::Forbidden);
            }
            if !f.patient.is_empty()&&tx.query_opt(r#"SELECT id FROM "Patient" WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 FOR SHARE"#,&[&f.patient,&a.org,&a.clinic]).await?.is_none(){return Err(Failure::Forbidden)}
            if tx.execute(r#"INSERT INTO "WorkItem"(id,"organizationId","clinicId","patientId","assignedToId","createdById","sourceKind",priority,title,detail,"dueAt","updatedAt")
 VALUES($1,$2,$3,nullif($4,''),nullif($5,''),$6,'manual',$7,$8,nullif($9,''),$10::text::date+interval '17 hours' - interval '1 millisecond',now()) ON CONFLICT DO NOTHING"#,
 &[&f.id,&a.org,&a.clinic,&f.patient,&f.assignee,&a.user,&f.priority,&f.title.trim(),&f.detail.trim(),&f.due]).await?!=1{return Err(Failure::Stale)}
            "work_item.created"
        }
        "done" => {
            if tx.execute(r#"UPDATE "WorkItem" w SET status='DONE',"completedById"=$4,"completedAt"=now(),"updatedAt"=now()
 WHERE w.id=$1 AND w."organizationId"=$2 AND w."clinicId"=$3 AND w.status='OPEN' AND ($5='' OR w."patientId"=$5)
 AND (w."patientId" IS NULL OR EXISTS(SELECT FROM "Patient" p WHERE p.id=w."patientId" AND p."organizationId"=$2 AND p."clinicId"=$3))"#,
 &[&f.id,&a.org,&a.clinic,&a.user,&f.patient]).await?!=1{return Err(Failure::Stale)}
            "work_item.completed"
        }
        _ => return Err(Failure::Invalid),
    };
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId") VALUES($1,$2,$3,$4,'WorkItem',$5)"#,&[&auth::id()?,&a.org,&a.user,&action,&f.id]).await?;
    tx.commit().await?;
    Ok(Redirect::to(&format!("/tasks?patient={}", f.patient)))
}
