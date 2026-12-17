use crate::{Failure, Form, HeaderMap, Markup, Pool, Redirect, Result, State, auth, html, views};
use axum::extract::Query;
pub const TITLE: &str = "Ca labo";

fn stages(state: &str) -> (&'static str, &'static [&'static str]) {
    match state {
        "DRAFT" => ("Nháp", &["SENT", "CANCELLED"]),
        "SENT" => ("Đã gửi labo", &["IN_PROGRESS", "CANCELLED"]),
        "IN_PROGRESS" => ("Đang thực hiện", &["READY", "CANCELLED"]),
        "READY" => ("Sẵn sàng giao", &["DELIVERED", "CANCELLED"]),
        "DELIVERED" => ("Đã nhận", &[]),
        "CANCELLED" => ("Đã hủy", &[]),
        _ => ("Chưa xác định", &[]),
    }
}
fn can_create(a: &auth::Actor) -> bool {
    a.manages() || a.roles.iter().any(|r| r == "DENTIST")
}
#[derive(serde::Deserialize, Default)]
#[serde(default)]
pub struct Filter {
    patient: String,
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
    let intake = if f.patient.is_empty() {
        html! {a href="/patients"{"Chọn bệnh nhân từ hồ sơ"}}
    } else {
        let patient=db.query_opt(r#"SELECT "fullName" FROM "Patient" WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3"#,&[&f.patient,&a.org,&a.clinic]).await?.ok_or(Failure::Forbidden)?;
        let services=db.query(r#"SELECT id,"serviceCode","serviceName" FROM "TreatmentService" WHERE "patientId"=$1 AND "organizationId"=$2 AND "clinicId"=$3 AND status<>'CANCELLED' ORDER BY "createdAt" DESC"#,&[&f.patient,&a.org,&a.clinic]).await?;
        html! {h2{(patient.get::<_,&str>(0))}a href="/lab"{"Tất cả ca labo"}
            @if can_create(&a){
                details.note{summary{"Tạo phiếu labo"}
                    form.stack method="post" action="/lab"{
                        input type="hidden" name="id" value=(auth::id()?);
                        input type="hidden" name="patient" value=(f.patient);
                        label{"Dịch vụ liên quan" select name="service"{option value=""{"Không liên kết"}
                            @for s in services{option value=(s.get::<_,&str>(0)){(s.get::<_,&str>(1)) " · " (s.get::<_,&str>(2))}}
                        }}
                        label{"Tên ca" input name="title" maxlength="200" required;}
                        label{"Loại công việc" input name="kind" maxlength="200" required;}
                        label{"Tên labo" input name="lab" maxlength="160";}
                        label{"Hạn giao" input type="date" name="due";}
                        label{"Ghi chú" textarea name="notes" maxlength="4000"{}}
                        button{"Tạo phiếu"}
                    }
                }
            }
        }
    };
    let rows=db.query(r#"SELECT l.id,l."caseNo",p."fullName",l.title,l."workType",l."laboratoryName",l.status,l.notes,
    to_char(l."dueAt"+interval '7 hours','DD/MM/YYYY'),to_char(l."sentAt"+interval '7 hours','DD/MM/YYYY HH24:MI'),
    to_char(l."receivedAt"+interval '7 hours','DD/MM/YYYY HH24:MI'),s."serviceName"
    FROM "LabCase" l JOIN "Patient" p ON p.id=l."patientId" AND p."organizationId"=$1 AND p."clinicId"=$2
    LEFT JOIN "TreatmentService" s ON s.id=l."treatmentServiceId" AND s."patientId"=p.id AND s."organizationId"=$1 AND s."clinicId"=$2
    WHERE l."organizationId"=$1 AND l."clinicId"=$2 AND ($3='' OR p.id=$3)
    AND strpos(lower(concat_ws(' ',l."caseNo",p."fullName",l.title,l."laboratoryName",p.phone)),lower($4))>0
    ORDER BY l.status IN ('DELIVERED','CANCELLED'),l."dueAt" NULLS LAST,l."createdAt" DESC,l.id LIMIT 51 OFFSET $5"#,
    &[&a.org,&a.clinic,&f.patient,&f.q.trim(),&(i64::from(f.page)*50)]).await?;
    Ok(views::workspace(
        &a,
        TITLE,
        html! {
            section.panel{(intake)}
            form.search method="get" action="/lab"{
                input type="hidden" name="patient" value=(f.patient);
                input type="search" name="q" value=(f.q) placeholder="Mã ca, tên bệnh nhân, labo" aria-label="Tìm ca labo";
                button{"Tìm kiếm"}
            }
            section.panel{
                @if rows.is_empty(){p{"Chưa có ca labo."}}
                @for row in rows.iter().take(50){
                    @let state=row.get::<_,&str>(6);
                    @let (label,options)=stages(state);
                    details.note{summary{(row.get::<_,&str>(2)) " · " (row.get::<_,&str>(3)) " · " (label)}
                        small{(row.get::<_,&str>(1)) " · " (row.get::<_,&str>(4))}
                        dl{@for (i,key) in [(5,"Labo"),(11,"Dịch vụ"),(8,"Hạn giao"),(9,"Đã gửi"),(10,"Sẵn sàng"),(7,"Ghi chú")]{
                            @if let Some(v)=row.get::<_,Option<&str>>(i){dt{(key)}dd{(v)}}
                        }}
                        @if a.clinical()&&!options.is_empty(){
                            form.stack method="post" action="/lab/status"{
                                input type="hidden" name="id" value=(row.get::<_,&str>(0));
                                input type="hidden" name="previous" value=(state);
                                label{"Trạng thái mới" select name="next" required{option value=""{"Chọn trạng thái"}
                                    @for next in options{option value=(next){(stages(next).0)}}
                                }}
                                button{"Cập nhật"}
                            }
                        }
                    }
                }
                form.pager method="get" action="/lab"{input type="hidden" name="patient" value=(f.patient);input type="hidden" name="q" value=(f.q);
                    @if f.page>0{button name="page" value=(f.page-1){"Trước"}}
                    @if rows.len()>50{button name="page" value=(f.page+1){"Tiếp"}}
                }
            }
        },
    ))
}

#[derive(serde::Deserialize)]
pub struct Case {
    id: String,
    patient: String,
    service: String,
    title: String,
    kind: String,
    lab: String,
    due: String,
    notes: String,
}
pub async fn create(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Case>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !can_create(&a) {
        return Err(Failure::Forbidden);
    }
    if f.id.len() != 64
        || !f.id.bytes().all(|b| b.is_ascii_hexdigit())
        || f.title.trim().is_empty()
        || f.kind.trim().is_empty()
        || f.title.chars().count() > 200
        || f.kind.chars().count() > 200
        || f.lab.chars().count() > 160
        || f.notes.chars().count() > 4000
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
    if tx.query_opt(r#"SELECT id FROM "Patient" WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 FOR UPDATE"#,&[&f.patient,&a.org,&a.clinic]).await?.is_none(){return Err(Failure::Forbidden)}
    if !f.service.is_empty()&&tx.query_opt(r#"SELECT id FROM "TreatmentService" WHERE id=$4 AND "patientId"=$1 AND "organizationId"=$2 AND "clinicId"=$3 AND status<>'CANCELLED' FOR SHARE"#,&[&f.patient,&a.org,&a.clinic,&f.service]).await?.is_none(){return Err(Failure::Forbidden)}
    if tx.execute(r#"INSERT INTO "LabCase"(id,"organizationId","clinicId","patientId","treatmentServiceId","caseNo",title,"workType","laboratoryName","dueAt",notes,"createdById","updatedAt")
    VALUES($1,$2,$3,$4,nullif($5,''),'LAB-'||to_char(now(),'YYYYMMDD')||'-'||upper(left($1,8)),$6,$7,nullif($8,''),nullif($9,'')::date-interval '7 hours',nullif($10,''),$11,now()) ON CONFLICT DO NOTHING"#,
    &[&f.id,&a.org,&a.clinic,&f.patient,&f.service,&f.title.trim(),&f.kind.trim(),&f.lab.trim(),&f.due,&f.notes.trim(),&a.user]).await?!=1{return Err(Failure::Stale)}
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId") VALUES($1,$2,$3,'lab.case_created','LabCase',$4)"#,&[&auth::id()?,&a.org,&a.user,&f.id]).await?;
    tx.commit().await?;
    Ok(Redirect::to("/lab"))
}

#[derive(serde::Deserialize)]
pub struct Transition {
    id: String,
    previous: String,
    next: String,
}
pub async fn advance(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Transition>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.clinical() {
        return Err(Failure::Forbidden);
    }
    if !stages(&f.previous).1.contains(&f.next.as_str()) {
        return Err(Failure::Invalid);
    }
    let tx = db.transaction().await?;
    if tx.execute(r#"UPDATE "LabCase" SET status=$5,"updatedAt"=now(),
    "sentAt"=CASE WHEN $5='SENT' THEN now() ELSE "sentAt" END,"receivedAt"=CASE WHEN $5='READY' THEN now() ELSE "receivedAt" END
    WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 AND status=$4"#,&[&f.id,&a.org,&a.clinic,&f.previous,&f.next]).await?!=1{return Err(Failure::Stale)}
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
    VALUES($1,$2,$3,'lab.case_status_changed','LabCase',$4,jsonb_build_object('from',$5::text,'to',$6::text))"#,&[&auth::id()?,&a.org,&a.user,&f.id,&f.previous,&f.next]).await?;
    tx.commit().await?;
    Ok(Redirect::to("/lab"))
}
