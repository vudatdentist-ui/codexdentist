use crate::language::text as t;
use crate::{Failure, Form, HeaderMap, Markup, Pool, Redirect, Result, State, auth, html, views};
use axum::extract::Query;
const STATES: [(&str, &str, &str); 7] = [
    ("REQUESTED", "Requested", "Chờ xác nhận"),
    ("CONFIRMED", "Confirmed", "Đã xác nhận"),
    ("ARRIVED", "Arrived", "Đã đến"),
    ("IN_CHAIR", "In chair", "Đang trên ghế"),
    ("COMPLETED", "Completed", "Hoàn tất"),
    ("NO_SHOW", "No-show", "Không đến"),
    ("CANCELLED", "Cancelled", "Đã hủy lịch"),
];
pub(crate) fn state_label(status: &str) -> &'static str {
    STATES.iter().find(|v| v.0 == status).map_or("", |v| {
        if crate::language::code() == "en" {
            v.1
        } else {
            v.2
        }
    })
}

#[derive(serde::Deserialize, Default)]
#[serde(default)]
pub struct Schedule {
    #[serde(alias = "patientId")]
    patient: String,
    #[serde(alias = "dateFrom", alias = "date")]
    from: String,
    #[serde(rename = "dateTo")]
    to: String,
    #[serde(alias = "providerId")]
    provider: String,
    chair: String,
    status: String,
    page: u32,
    q: String,
}

const PROVIDERS: &str = r#"SELECT u.id,u."fullName",u."operationalStatus",u.xmin::text FROM "User" u
 JOIN "UserClinic" m ON m."userId"=u.id AND m."clinicId"=$2
 WHERE u.active AND u."organizationId"=$1 AND ($3 OR u."operationalStatus"='READY')
 AND CASE WHEN EXISTS(SELECT FROM "UserRoleAssignment" WHERE "userId"=u.id)
 THEN EXISTS(SELECT FROM "UserRoleAssignment" WHERE "userId"=u.id AND active
 AND "organizationId"=$1 AND ("clinicId"=$2 OR "clinicId" IS NULL) AND role IN ('DENTIST','HYGIENIST','CLINIC_MANAGER'))
 ELSE u.role IN ('DENTIST','HYGIENIST','CLINIC_MANAGER') END ORDER BY u."fullName""#;

pub async fn index(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Query(mut filter): Query<Schedule>,
) -> Result<Markup> {
    let db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.schedule() {
        return Err(Failure::Forbidden);
    }
    if filter.q.len() > 160
        || filter.page > 100_000
        || filter.patient.len() > 256
        || filter.provider.len() > 256
        || filter.chair.len() > 256
    {
        return Err(Failure::Invalid);
    }
    for key in [&mut filter.provider, &mut filter.status, &mut filter.chair] {
        if key == "all" {
            key.clear();
        }
    }
    let status = if filter.status.is_empty() {
        ""
    } else {
        STATES
            .iter()
            .find(|s| filter.status == s.0 || filter.status == s.1)
            .ok_or(Failure::Invalid)?
            .0
    };
    let daily = filter.patient.is_empty() && filter.from.is_empty() && filter.to.is_empty();
    let today: &str = &db
        .query_one(
            &db.prepare_cached(
                "SELECT to_char(now() AT TIME ZONE 'Asia/Ho_Chi_Minh','YYYY-MM-DD')",
            )
            .await?,
            &[],
        )
        .await?
        .get::<_, String>(0);
    if daily {
        filter.from = today.to_string()
    }
    if filter.from.is_empty() {
        filter.from = filter.to.clone()
    }
    if filter.to.is_empty() {
        filter.to = filter.from.clone()
    }
    let upcoming = filter.from.is_empty();
    let valid_date = |v: &str| {
        v.len() == 10
            && v.bytes().enumerate().all(|(i, b)| {
                if matches!(i, 4 | 7) {
                    b == b'-'
                } else {
                    b.is_ascii_digit()
                }
            })
    };
    if !upcoming
        && (!valid_date(&filter.from) || !valid_date(&filter.to) || filter.from > filter.to)
    {
        return Err(Failure::Invalid);
    }
    let records=crate::timed_read("calendar",db.query(r#"SELECT p."fullName",u."fullName",to_char(s."startsAt"+interval '7 hours','DD/MM/YYYY HH24:MI'),s.reason,s.id,s.status::text,s."chairId",
 to_char(s."endsAt"+interval '7 hours','DD/MM/YYYY HH24:MI'),c.name,s."startsAt">=$9::text::date-interval '7 hours' OR s.status IN ('ARRIVED','IN_CHAIR'),p.id
 FROM "Appointment" s JOIN "Patient" p ON p.id=s."patientId" AND p."organizationId"=$1 AND p."clinicId"=$2
 JOIN "User" u ON u.id=s."providerId" AND u."organizationId"=$1
 LEFT JOIN "Chair" c ON c.id=s."chairId" AND c."clinicId"=$2
 WHERE s."clinicId"=$2 AND ($3='' OR p.id=$3) AND ($4='' OR s."providerId"=$4)
 AND ($5='' OR s."chairId"=$5) AND ($6='' OR s.status::text=$6)
 AND CASE WHEN $7='' THEN s.status IN ('ARRIVED','IN_CHAIR') OR
    (s."startsAt">=$9::text::date-interval '7 hours' AND (s.status IN ('REQUESTED','CONFIRMED') OR $6<>''))
 ELSE (s."startsAt">=nullif($7,'')::date-interval '7 hours' AND s."startsAt"<nullif($8,'')::date+interval '17 hours')
 OR ($10 AND s.status IN ('ARRIVED','IN_CHAIR') AND s."startsAt"<$9::text::date-interval '7 hours') END
 ORDER BY s."startsAt",s.id LIMIT 101 OFFSET $11"#,&[&a.org,&a.clinic,&filter.patient,&filter.provider,&filter.chair,&status,&filter.from,&filter.to,&today,&daily,&(i64::from(filter.page)*100)])).await
 .map_err(|e|match e.code().map(|c|c.code()){Some("22007"|"22008")=>Failure::Invalid,_=>e.into()})?;
    let (all_chairs, all_providers) = crate::timed_read("resources",async { tokio::try_join!(
        async {
            db.query(&db.prepare_cached(r#"SELECT id,name,"operationalStatus",xmin::text FROM "Chair" WHERE "clinicId"=$1 AND active ORDER BY name"#).await?,&[&a.clinic]).await
        },
        async {
            db.query(
                &db.prepare_cached(PROVIDERS).await?,
                &[&a.org, &a.clinic, &true],
            )
            .await
        }
    ) }).await?;
    let ready = |r: &&tokio_postgres::Row| r.get::<_, &str>(2) == "READY";
    let chairs = all_chairs.iter().filter(ready).collect::<Vec<_>>();
    let kept = html! {
        @for (name,value) in [("dateFrom",if daily{""}else{filter.from.as_str()}),("dateTo",if daily{""}else{filter.to.as_str()}),("providerId",&filter.provider),("chair",&filter.chair),("status",status)]{
            input type="hidden" name=(name) value=(value);
        }
    };
    let booking = if filter.patient.is_empty() {
        crate::patients::picker(&db, &a, filter.q.trim(), "/schedule", &kept).await?
    } else {
        let p=db.query_opt(r#"SELECT "fullName" FROM "Patient" WHERE id=$3 AND "organizationId"=$1 AND "clinicId"=$2"#,&[&a.org,&a.clinic,&filter.patient]).await?.ok_or(Failure::Forbidden)?;
        let providers = all_providers.iter().filter(ready);
        html! {section.panel{
        form method="get" action="/schedule"{(kept) button{(t("Đổi bệnh nhân"))}}
        h2{(t("Đặt lịch · ")) (p.get::<_,&str>(0))}
        form.stack method="post" action="/schedule"{
        input type="hidden" name="patient" value=(filter.patient);
        label{(t("Bác sĩ")) select name="provider" required{option value=""{(t("Chọn bác sĩ"))} @for r in providers{option value=(r.get::<_,&str>(0)) selected[r.get::<_,&str>(0)==filter.provider]{(r.get::<_,&str>(1))}} }}
        label{(t("Ghế")) select name="chair"{option value=""{(t("Chưa phân ghế"))} @for r in &chairs{option value=(r.get::<_,&str>(0)) selected[r.get::<_,&str>(0)==filter.chair]{(r.get::<_,&str>(1))}} }}
        label{(t("Bắt đầu (giờ Việt Nam)")) input type="datetime-local" name="start" required;}
        label{(t("Thời lượng (phút)")) input type="number" name="minutes" min="5" max="480" value="30" required;}
        label{(t("Lý do khám")) input name="reason" maxlength="240" required;}
        button{(t("Đặt lịch"))}
        }}}
    };
    Ok(views::workspace(
        &a,
        "Lịch hẹn",
        html! {
        @if filter.page==0 && records.len()<=100{
            dl.panel.metrics.schedule-counts{
                @for (label,key) in [("Lịch hẹn",""),("Đang chờ","ARRIVED"),("Đang bận","IN_CHAIR")]{
                    div{dt{(t(label))}dd{(records.iter().filter(|r|key.is_empty()||r.get::<_,&str>(5)==key).count())}}
                }
            }
        }
        details.booking data-dialog=(t("Đóng")) open[!filter.q.is_empty()]{
            summary{(crate::icons::icon("/schedule")) (t("Đặt lịch"))}
            (booking)
        }
        form.panel.calendar method="get" action="/schedule" data-today=(today){
            div.ranges role="group" aria-label=(t("Khoảng nhanh")) hidden{
                @for (key,label) in [("today","Hôm nay"),("week","Tuần này"),("week-prev","Tuần trước"),("month","Tháng này"),("month-prev","Tháng trước"),("custom","Tùy chọn")]{
                    button.preset type="button" data-range=(key){(t(label))}
                }
            }
            input type="hidden" name="patient" value=(filter.patient);
            label{(t("Từ ngày")) input type="date" name="dateFrom" value=(filter.from);}
            label{(t("Đến ngày")) input type="date" name="dateTo" value=(filter.to);}
            label{(t("Bác sĩ")) select name="providerId"{
                option value=""{(t("Tất cả"))}
                @for p in &all_providers{option value=(p.get::<_,&str>(0)) selected[p.get::<_,&str>(0)==filter.provider]{(p.get::<_,&str>(1))}}
            }}
            label{(t("Ghế")) select name="chair"{
                option value=""{(t("Tất cả"))}
                @for c in &all_chairs{option value=(c.get::<_,&str>(0)) selected[c.get::<_,&str>(0)==filter.chair]{(c.get::<_,&str>(1))}}
            }}
            label{(t("Trạng thái")) select name="status"{
                option value=""{(t("Tất cả"))}
                @for (code,_,_) in STATES{option value=(code) selected[code==status]{(state_label(code))}}
            }}
            button{(t("Lọc lịch"))}
        }
        div.schedule-board{
        section.panel{
        h2{@if upcoming{(t("Lịch đang theo dõi"))}@else{(t("Lịch theo ngày"))}}
        @if records.is_empty(){p{(t("Chưa có lịch hẹn."))}}
        @if !records.is_empty(){div.schedule-head{
            @for label in ["Thời gian","Bệnh nhân","Bác sĩ","Ghế","Trạng thái","Thao tác"]{span{(t(label))}}
        }}
        @for r in records.iter().take(100){div.item{
        @let state=r.get::<_,&str>(5);
        @let start=r.get::<_,&str>(2);
        @let end=r.get::<_,&str>(7);
        small{(start)" – "(if start.get(..10)==end.get(..10){end.get(11..).unwrap_or(end)}else{end})}
        div{b{(r.get::<_,&str>(0))} small{(r.get::<_,&str>(3))}}
        span{(r.get::<_,&str>(1))}
        span{(r.get::<_,Option<&str>>(8).unwrap_or(t("Chưa phân ghế")))}
        span.chip{(state_label(state))}
        div.visit-actions{
        form method="get" action="/journey"{button name="patient" value=(r.get::<_,&str>(10)){(t("Hành trình điều trị"))}}
        @if r.get::<_,bool>(9)&&matches!(state,"REQUESTED"|"CONFIRMED"|"ARRIVED"|"IN_CHAIR"){
        form.stack method="post" action="/schedule/status"{
            input type="hidden" name="appointment" value=(r.get::<_,&str>(4));
            @match state{
                "REQUESTED"=>{button name="next" value="CONFIRMED"{(t("Xác nhận lịch"))}}
                "CONFIRMED"=>{button name="next" value="ARRIVED"{(t("Tiếp nhận"))} button name="next" value="NO_SHOW"{(t("Đánh dấu vắng mặt"))}}
                "ARRIVED"=>{label{(t("Ghế điều trị")) select name="chair" required{
                    option value=""{(t("Chọn ghế"))}
                    @for chair in &chairs{
                        @let id=chair.get::<_,&str>(0);
                        option value=(id) selected[r.get::<_,Option<&str>>(6)==Some(id)]{(chair.get::<_,&str>(1))}
                    }
                }} button name="next" value="IN_CHAIR"{(t("Vào ghế"))}}
                "IN_CHAIR"=>{button name="next" value="COMPLETED"{(t("Hoàn tất và trả ghế"))}}
                _=>{}
            }
        }
        @if matches!(r.get::<_,&str>(5),"REQUESTED"|"CONFIRMED"){
        details{summary{(t("Hủy lịch hẹn"))}
        form method="post" action="/schedule/cancel"{
            input type="hidden" name="appointment" value=(r.get::<_,&str>(4));
            button name="confirm" value="yes"{(t("Xác nhận hủy lịch"))}
        }}
        }
        }}}}
        @if filter.page>0||records.len()>100{
            form.pager method="get" action="/schedule"{
                (kept)
                input type="hidden" name="patient" value=(filter.patient);
                input type="hidden" name="q" value=(filter.q);
                @if filter.page>0{button name="page" value=(filter.page-1){(t("Trước"))}}
                small{(t("Trang ")) (filter.page+1)}
                @if records.len()>100{button name="page" value=(filter.page+1){(t("Tiếp"))}}
            }
        }
        }
        details.panel{
            summary{(t("Trạng thái ghế và bác sĩ"))}
            p{(t("Trạng thái bác sĩ áp dụng ở mọi chi nhánh. Hoàn tất lượt đang điều trị trước khi trả ghế."))}
            @for (kind,title,resources) in [("chair","Ghế điều trị",&all_chairs),("provider","Bác sĩ",&all_providers)]{
                h2{(t(title))}
                @for r in resources{
                    @let free=r.get::<_,&str>(2)=="READY";
                    form.item method="post" action="/schedule/resource"{
                        input type="hidden" name="resource" value=(format!("{kind}:{}",r.get::<_,&str>(0)));
                        input type="hidden" name="revision" value=(r.get::<_,&str>(3));
                        input type="hidden" name="patient" value=(filter.patient);
                        b{(r.get::<_,&str>(1))}
                        @if free{span{(t("Sẵn sàng"))} button name="next" value="BUSY"{(t("Đánh dấu bận"))}}
                        @else{span{(t("Đang bận"))} button name="next" value="READY"{(t("Đánh dấu sẵn sàng"))}}
                    }
                }
            }
        }
        }},
    ))
}
#[derive(serde::Deserialize)]
pub struct Booking {
    patient: String,
    provider: String,
    chair: String,
    start: String,
    reason: String,
    minutes: i32,
}
pub async fn book(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(b): Form<Booking>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.schedule() {
        return Err(Failure::Forbidden);
    }
    let reason = b.reason.trim();
    if !crate::files::valid_id(&b.patient)
        || reason.is_empty()
        || reason.chars().count() > 240
        || !(5..=480).contains(&b.minutes)
        || b.start.len() != 16
        || !b.start.bytes().zip(b"0000-00-00T00:00").all(|(c, &m)| {
            if m == b'0' {
                c.is_ascii_digit()
            } else {
                c == m
            }
        })
    {
        return Err(Failure::Invalid);
    }
    let tx = db
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::ReadCommitted)
        .start()
        .await?;
    lock_resources(&tx, &a.org, &b.chair, &b.provider).await?;
    if !tx
        .query(PROVIDERS, &[&a.org, &a.clinic, &false])
        .await?
        .iter()
        .any(|r| r.get::<_, &str>(0) == b.provider)
    {
        return Err(Failure::Forbidden);
    }
    if tx.query_opt(r#"SELECT 1 FROM "Patient" p WHERE p.id=$1 AND p."organizationId"=$2 AND p."clinicId"=$3
 AND ($4='' OR EXISTS(SELECT FROM "Chair" WHERE id=$4 AND "clinicId"=$3 AND active AND "operationalStatus"='READY'))"#,&[&b.patient,&a.org,&a.clinic,&b.chair]).await?.is_none(){return Err(Failure::Forbidden)}
    let id = auth::id()?;
    let created=tx.execute(r#"WITH slot AS (SELECT $5::text::timestamp - interval '7 hours' AS start_at,
 $5::text::timestamp - interval '7 hours' + make_interval(mins=>$6) AS end_at)
 INSERT INTO "Appointment" (id,"clinicId","patientId","providerId","chairId","startsAt","endsAt",reason,"updatedAt",status)
 SELECT $1,$2,$3,$4,nullif($7,''),start_at,end_at,$8,now(),'CONFIRMED' FROM slot WHERE start_at>now() AND NOT EXISTS(
 SELECT FROM "Appointment" s INNER JOIN "Clinic" c ON c.id=s."clinicId" AND c."organizationId"=$9
 WHERE (s."providerId"=$4 OR s."chairId"=nullif($7,'')) AND status NOT IN ('CANCELLED','NO_SHOW')
 AND s."startsAt"<end_at AND s."endsAt">start_at)"#,&[&id,&a.clinic,&b.patient,&b.provider,&b.start,&b.minutes,&b.chair,&reason,&a.org]).await
 .map_err(|e|match e.code().map(|c|c.code()){Some("22007"|"22008")=>Failure::Invalid,_=>e.into()})?;
    if created == 0 {
        return Err(Failure::Conflict);
    }
    tx.execute(
        r#"INSERT INTO "AuditLog" (id,"organizationId","actorId",action,"entityType","entityId")
 VALUES($1,$2,$3,'appointment.created','Appointment',$4)"#,
        &[&auth::id()?, &a.org, &a.user, &id],
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to(&format!(
        "/schedule?patient={}&date={}",
        b.patient,
        &b.start[..10]
    )))
}

#[derive(serde::Deserialize)]
pub struct Cancellation {
    appointment: String,
    confirm: String,
}
pub async fn cancel(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(input): Form<Cancellation>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.schedule() {
        return Err(Failure::Forbidden);
    }
    if input.confirm != "yes" || input.appointment.is_empty() {
        return Err(Failure::Invalid);
    }
    let tx = db.transaction().await?;
    let changed = tx
        .execute(
            r#"UPDATE "Appointment" AS s SET status='CANCELLED',"updatedAt"=now()
 FROM "Patient" p WHERE s.id=$1 AND s."clinicId"=$2 AND s."patientId"=p.id
 AND p."organizationId"=$3 AND p."clinicId"=$2 AND s.status IN ('REQUESTED','CONFIRMED')
 AND (s."startsAt"+interval '7 hours')::date >= (now() AT TIME ZONE 'Asia/Ho_Chi_Minh')::date"#,
            &[&input.appointment, &a.clinic, &a.org],
        )
        .await?;
    if changed != 1 {
        return Err(Failure::Stale);
    }
    tx.execute(
        r#"INSERT INTO "AuditLog" (id,"organizationId","actorId",action,"entityType","entityId")
 VALUES($1,$2,$3,'appointment.cancelled','Appointment',$4)"#,
        &[&auth::id()?, &a.org, &a.user, &input.appointment],
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to("/schedule"))
}

pub(crate) async fn lock_resources(
    tx: &tokio_postgres::Transaction<'_>,
    org: &str,
    chair: &str,
    provider: &str,
) -> Result<()> {
    for (kind, id) in [("chair", chair), ("provider", provider)] {
        if !id.is_empty() {
            tx.query_one(
                "SELECT pg_advisory_xact_lock(hashtextextended($1,0))",
                &[&format!("appointment/{kind}/{}/{id}", org)],
            )
            .await?;
        }
    }
    Ok(())
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum Step {
    Confirmed,
    Arrived,
    NoShow,
    InChair,
    Completed,
}
#[derive(serde::Deserialize)]
pub struct Transition {
    appointment: String,
    next: Step,
    #[serde(default)]
    chair: String,
}

pub async fn status(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Transition>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.schedule() {
        return Err(Failure::Forbidden);
    }
    let tx = db.transaction().await?;
    let row=tx.query_opt(r#"SELECT s.status::text,s."providerId",coalesce(s."chairId",'')
        FROM "Appointment" s JOIN "Patient" p ON p.id=s."patientId" AND p."clinicId"=s."clinicId"
        JOIN "User" u ON u.id=s."providerId" AND u."organizationId"=p."organizationId"
        WHERE s.id=$1 AND s."clinicId"=$2 AND p."organizationId"=$3
        AND (s."startsAt">=(now() AT TIME ZONE 'Asia/Ho_Chi_Minh')::date-interval '7 hours' OR s.status IN ('ARRIVED','IN_CHAIR')) FOR UPDATE OF s"#,
        &[&f.appointment,&a.clinic,&a.org]).await?.ok_or(Failure::Forbidden)?;
    let previous = row.get::<_, &str>(0);
    let provider = row.get::<_, &str>(1);
    let mut chair = row.get::<_, &str>(2);
    let next = match (previous, f.next) {
        ("REQUESTED", Step::Confirmed) => "CONFIRMED",
        ("CONFIRMED", Step::Arrived) => "ARRIVED",
        ("CONFIRMED", Step::NoShow) => "NO_SHOW",
        ("ARRIVED", Step::InChair) => {
            chair = &f.chair;
            if chair.is_empty() {
                return Err(Failure::Invalid);
            }
            lock_resources(&tx, &a.org, chair, provider).await?;
            if !tx
                .query(PROVIDERS, &[&a.org, &a.clinic, &false])
                .await?
                .iter()
                .any(|u| u.get::<_, &str>(0) == provider)
            {
                return Err(Failure::Conflict);
            }
            let busy=tx.query_one(r#"SELECT EXISTS(SELECT FROM "Appointment" other JOIN "Appointment" target ON target.id=$1
            WHERE other.id<>target.id AND (other."chairId"=$2 OR other."providerId"=target."providerId") AND
            (other.status='IN_CHAIR' OR (other.status IN ('REQUESTED','CONFIRMED','ARRIVED') AND other."startsAt"<target."endsAt" AND other."endsAt">target."startsAt")))"#,&[&f.appointment,&chair]).await?.get::<_,bool>(0);
            if busy {
                return Err(Failure::Conflict);
            }
            if tx.execute(r#"UPDATE "Chair" SET "operationalStatus"='BUSY',"operationalStatusUpdatedAt"=now()
            WHERE id=$1 AND "clinicId"=$2 AND active AND "operationalStatus"='READY'"#,&[&chair,&a.clinic]).await?!=1{return Err(Failure::Forbidden)}
            if tx.execute(r#"UPDATE "User" SET "operationalStatus"='BUSY',"operationalStatusUpdatedAt"=now()
            WHERE id=$1 AND "organizationId"=$2 AND active AND "operationalStatus"='READY'"#,&[&provider,&a.org]).await?!=1{return Err(Failure::Conflict)}
            "IN_CHAIR"
        }
        ("IN_CHAIR", Step::Completed) => {
            lock_resources(&tx, &a.org, chair, provider).await?;
            tx.execute(r#"UPDATE "Chair" SET "operationalStatus"='READY',"operationalStatusUpdatedAt"=now()
            WHERE id=$1 AND "clinicId"=$2 AND "operationalStatus"='BUSY' AND NOT EXISTS(SELECT FROM "Appointment" WHERE "chairId"=$1 AND id<>$3 AND status='IN_CHAIR')"#,&[&chair,&a.clinic,&f.appointment]).await?;
            tx.execute(r#"UPDATE "User" SET "operationalStatus"='READY',"operationalStatusUpdatedAt"=now()
            WHERE id=$1 AND "organizationId"=$2 AND "operationalStatus"='BUSY' AND NOT EXISTS(SELECT FROM "Appointment" WHERE "providerId"=$1 AND id<>$3 AND status='IN_CHAIR')"#,&[&provider,&a.org,&f.appointment]).await?;
            "COMPLETED"
        }
        _ => return Err(Failure::Stale),
    };
    tx.execute(r#"UPDATE "Appointment" SET status=$2::text::"AppointmentStatus","chairId"=nullif($3,''),"updatedAt"=now() WHERE id=$1"#,&[&f.appointment,&next,&chair]).await?;
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
    VALUES($1,$2,$3,'appointment.status_updated','Appointment',$4,jsonb_build_object('previous',$5::text,'status',$6::text,'chairId',nullif($7::text,'')))"#,&[&auth::id()?,&a.org,&a.user,&f.appointment,&previous,&next,&chair]).await?;
    tx.commit().await?;
    Ok(Redirect::to("/schedule"))
}

#[derive(serde::Deserialize)]
pub struct Availability {
    resource: String,
    revision: String,
    next: String,
    patient: String,
}

pub async fn resource(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Availability>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.schedule() {
        return Err(Failure::Forbidden);
    }
    let (kind, id) = f.resource.split_once(':').ok_or(Failure::Invalid)?;
    if id.is_empty()
        || id.len() > 160
        || !matches!(f.next.as_str(), "READY" | "BUSY")
        || !f
            .patient
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(Failure::Invalid);
    }
    let tx = db.transaction().await?;
    let (entity, count) = match kind {
        "chair" => {
            lock_resources(&tx, &a.org, id, "").await?;
            ("Chair",tx.execute(r#"UPDATE "Chair" SET "operationalStatus"=$3,"operationalStatusUpdatedAt"=now()
                WHERE id=$1 AND "clinicId"=$2 AND active AND xmin::text=$4 AND "operationalStatus"<>$3
                AND NOT EXISTS(SELECT FROM "Appointment" WHERE "chairId"=$1 AND status='IN_CHAIR')"#,
                &[&id,&a.clinic,&f.next,&f.revision]).await?)
        }
        "provider" => {
            lock_resources(&tx, &a.org, "", id).await?;
            if !tx
                .query(PROVIDERS, &[&a.org, &a.clinic, &true])
                .await?
                .iter()
                .any(|r| r.get::<_, &str>(0) == id)
            {
                return Err(Failure::Forbidden);
            }
            ("User",tx.execute(r#"UPDATE "User" SET "operationalStatus"=$3,"operationalStatusUpdatedAt"=now()
                WHERE id=$1 AND "organizationId"=$2 AND active AND xmin::text=$4 AND "operationalStatus"<>$3
                AND NOT EXISTS(SELECT FROM "Appointment" WHERE "providerId"=$1 AND status='IN_CHAIR')"#,
                &[&id,&a.org,&f.next,&f.revision]).await?)
        }
        _ => return Err(Failure::Invalid),
    };
    if count != 1 {
        return Err(Failure::Stale);
    }
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
        VALUES($1,$2,$3,'schedule.availability_changed',$4,$5,jsonb_build_object('status',$6::text,'clinicId',$7::text))"#,
        &[&auth::id()?,&a.org,&a.user,&entity,&id,&f.next,&a.clinic]).await?;
    tx.commit().await?;
    Ok(Redirect::to(&format!("/schedule?patient={}", f.patient)))
}
