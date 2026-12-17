use crate::language::text as t;
use crate::{Failure, Form, HeaderMap, Markup, Pool, Redirect, Result, State, auth, html, views};
use axum::extract::Query;
use serde::Deserialize;

pub const PERSONAL: &str = "Ca làm của tôi";
pub const TEAM: &str = "Nhân sự";
const LEAVE: [(&str, &str); 4] = [
    ("ANNUAL", "Nghỉ phép"),
    ("SICK", "Nghỉ ốm"),
    ("UNPAID", "Không lương"),
    ("TRAINING", "Đào tạo"),
];
const EXIT: [(&str, &str); 4] = [
    ("NORMAL", "Đúng giờ"),
    ("EARLY", "Về sớm"),
    ("OVERTIME", "Tăng ca"),
    ("EMERGENCY", "Khẩn cấp"),
];
const PROFILES: &str = r#"SELECT p.id,u."fullName",p."employeeCode" FROM "StaffProfile" p
JOIN "User" u ON u.id=p."userId" AND u."organizationId"=p."organizationId" AND u.active AND u.role<>'PATIENT'
JOIN "UserClinic" m ON m."userId"=u.id AND m."clinicId"=$2
WHERE p.active AND p."organizationId"=$1 AND (p."clinicId"=$2 OR p."clinicId" IS NULL)
AND ($3::text IS NULL OR p."userId"=$3) ORDER BY u."fullName",p.id"#;

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Filter {
    profile: String,
    shifts: u32,
    past: bool,
    logs: u32,
    leave: u32,
}

fn pager(
    path: &str,
    profile: &str,
    positions: [u32; 3],
    past: bool,
    slot: usize,
    more: bool,
) -> Markup {
    let current = positions[slot];
    let link = |page: u32| {
        let mut p = positions;
        p[slot] = page;
        format!(
            "{path}?profile={profile}&shifts={}&logs={}&leave={}&past={past}#{}",
            p[0],
            p[1],
            p[2],
            ["shifts", "logs", "leave"][slot]
        )
    };
    let (prev, next) = [
        ("Ca trước", "Ca tiếp theo"),
        ("Chấm công mới hơn", "Chấm công cũ hơn"),
        ("Đơn trước", "Đơn tiếp theo"),
    ][slot];
    html! {
        @if current>0 || more{
            div.actions{
                @if current>0{a href=(link(current-1)){(t(prev))}}
                small{(t("Trang ")) (current+1)}
                @if more && current<20000{a href=(link(current+1)){(t(next))}}
            }
        }
    }
}

pub async fn personal(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Query(f): Query<Filter>,
) -> Result<Markup> {
    page(pool, headers, f, false).await
}
pub async fn manage(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Query(f): Query<Filter>,
) -> Result<Markup> {
    page(pool, headers, f, true).await
}
fn fields(profile: &str, id: &str) -> Markup {
    html! {input type="hidden" name="profile" value=(profile);input type="hidden" name="id" value=(id);}
}
async fn page(pool: Pool, headers: HeaderMap, filter: Filter, team: bool) -> Result<Markup> {
    let db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    let positions = [filter.shifts, filter.logs, filter.leave];
    if positions.iter().any(|v| *v > 20000) {
        return Err(Failure::Invalid);
    }
    if team && !a.manages() {
        return Err(Failure::Forbidden);
    }
    let title = if team { TEAM } else { PERSONAL };
    let path = if team { "/staff" } else { "/employee-app" };
    let profiles = db
        .query(PROFILES, &[&a.org, &a.clinic, &(!team).then_some(&a.user)])
        .await?;
    let selected = filter.profile;
    let Some(row) = profiles
        .iter()
        .find(|r| selected.is_empty() || r.get::<_, &str>(0) == selected)
    else {
        if !selected.is_empty() {
            return Err(Failure::Forbidden);
        }
        return Ok(views::workspace(
            &a,
            title,
            html! {p.panel{(t("Chưa có hồ sơ nhân viên tại chi nhánh này."))}},
        ));
    };
    let profile = row.get::<_, &str>(0);
    let shifts=db.query(r#"SELECT to_char("startsAt"+interval '7 hours','DD/MM/YYYY HH24:MI'),to_char("endsAt"+interval '7 hours','DD/MM/YYYY HH24:MI'),"roleOnShift",notes
        FROM "StaffShift" WHERE "organizationId"=$1 AND "clinicId"=$2 AND "staffProfileId"=$3 AND status<>'CANCELLED'
        AND ("endsAt"<=now() AT TIME ZONE 'UTC')=$5::bool
        ORDER BY CASE WHEN $5 THEN "startsAt" END DESC,"startsAt",id LIMIT 31 OFFSET $4"#,&[&a.org,&a.clinic,&profile,&(i64::from(filter.shifts)*30),&filter.past]).await?;
    let logs=db.query(r#"SELECT id,to_char("clockInAt"+interval '7 hours','DD/MM/YYYY HH24:MI'),to_char("clockOutAt"+interval '7 hours','DD/MM/YYYY HH24:MI'),
        to_char("clockInAt"+interval '7 hours','YYYY-MM-DD"T"HH24:MI:SS.MS'),
        to_char("clockOutAt"+interval '7 hours','YYYY-MM-DD"T"HH24:MI:SS.MS'),"outStatus",xmin::text,adjusted,note
        FROM "AttendanceLog" WHERE "organizationId"=$1 AND "clinicId"=$2 AND "staffProfileId"=$3 ORDER BY "clockOutAt" IS NULL DESC,"clockInAt" DESC,id LIMIT 11 OFFSET $4"#,&[&a.org,&a.clinic,&profile,&(i64::from(filter.logs)*10)]).await?;
    let leave=db.query(r#"SELECT id,"leaveType",status::text,to_char("startsAt"+interval '7 hours','DD/MM/YYYY'),to_char("endsAt"+interval '7 hours','DD/MM/YYYY'),reason,"decisionNote",hours::text
        FROM "LeaveRequest" WHERE "organizationId"=$1 AND "clinicId"=$2 AND "staffProfileId"=$3 ORDER BY status='REQUESTED' DESC,"createdAt" DESC,id LIMIT 31 OFFSET $4"#,&[&a.org,&a.clinic,&profile,&(i64::from(filter.leave)*30)]).await?;
    Ok(views::workspace(
        &a,
        title,
        html! {
            @if team{a href="/staff/payroll"{(t("Bảng lương"))} form.search method="get" action="/staff#time"{
                select name="profile" aria-label=(t("Nhân viên")){@for p in &profiles{
                    option value=(p.get::<_,&str>(0)) selected[p.get::<_,&str>(0)==profile]{(p.get::<_,&str>(2)) " · " (p.get::<_,&str>(1))}
                }}
                button{(t("Xem lịch"))}
            }}
            @let time=html!{
            div.split{
                section.panel.stack{
                    h2{(row.get::<_,&str>(1)) " · " (row.get::<_,&str>(2))}
                    @if !team{a href="/employee-app/income"{(t("Thu nhập của tôi"))}}
                    form.stack method="post" action=(path){
                        @if filter.logs>0{a href=(format!("{path}?profile={profile}")){(t("Về chấm công hiện tại"))}}
                        @else if let Some(open)=logs.first().filter(|l|l.get::<_,Option<&str>>(2).is_none()){
                            (fields(profile,open.get(0)))
                            label{(t("Trạng thái ra ca")) select name="kind"{@for (key,label) in EXIT{option value=(key){(t(label))}}}}
                            button name="action" value="exit"{(t("Ra ca"))}
                        }@else{
                            (fields(profile,&auth::id()?))
                            label{(t("Ghi chú")) input name="note" maxlength="300";}
                            button name="action" value="enter"{(t("Vào ca"))}
                        }
                    }
                    h3 id="logs"{(t("Lịch sử chấm công"))}
                    @if logs.is_empty(){p{(t("Chưa có lần chấm công."))}}
                    @for log in logs.iter().take(10){
                        div.note{
                            p{(log.get::<_,&str>(1)) " – " (log.get::<_,Option<&str>>(2).unwrap_or(t("Đang làm việc")))}
                            @if log.get::<_,bool>(7){small{(t("Đã điều chỉnh · ")) (log.get::<_,Option<&str>>(8).unwrap_or(""))}}
                            @if team{
                                details{summary{(t("Sửa chấm công"))}
                                    form.stack method="post" action="/staff"{
                                        (fields(profile,log.get(0)))
                                        input type="hidden" name="version" value=(log.get::<_,&str>(6));
                                        label{(t("Vào ca")) input type="datetime-local" name="start" step="0.001" required value=(log.get::<_,&str>(3));}
                                        label{(t("Ra ca")) input type="datetime-local" name="end" step="0.001" value=(log.get::<_,Option<&str>>(4).unwrap_or(""));}
                                        label{(t("Trạng thái ra ca")) select name="kind"{@for (key,label) in EXIT{
                                            option value=(key) selected[log.get::<_,Option<&str>>(5)==Some(key)]{(t(label))}
                                        }}}
                                        label{(t("Lý do sửa")) input required maxlength="300" name="note";}
                                        small{(t("Giờ Việt Nam. Để trống giờ ra nếu đang làm việc. Không sửa được kỳ đã lập lương."))}
                                        button name="action" value="adjust"{(t("Lưu điều chỉnh"))}
                                    }
                                }
                            }
                        }
                    }
                    (pager(path,profile,positions,filter.past,1,logs.len()>10))
                }
                section.panel.stack{
                    @let (heading,switch,empty)=if filter.past{("Ca đã qua","Ca sắp tới","Chưa có ca đã qua.")}else{("Ca sắp tới","Ca đã qua","Chưa có ca sắp tới.")};
                    h2 id="shifts"{(t(heading))}
                    a href=(format!("{path}?profile={profile}&past={}&logs={}&leave={}#shifts",!filter.past,filter.logs,filter.leave)){(t(switch))}
                    @if team{details.note{summary{(t("Phân ca"))} form.stack method="post" action=(path){
                        (fields(profile,&auth::id()?))
                        label{(t("Bắt đầu")) input type="datetime-local" name="start" required;}
                        label{(t("Kết thúc")) input type="datetime-local" name="end" required;}
                        label{(t("Vai trò trong ca")) input name="kind" maxlength="100";}
                        label{(t("Ghi chú")) input name="note" maxlength="300";}
                        button name="action" value="shift"{(t("Lưu ca"))}
                    }}}
                    @if shifts.is_empty(){p{(t(empty))}}
                    @for s in shifts.iter().take(30){p{b{(s.get::<_,&str>(0)) " – " (s.get::<_,&str>(1))}br;
                        (s.get::<_,Option<&str>>(2).unwrap_or("")) " " (s.get::<_,Option<&str>>(3).unwrap_or(""))}}
                    (pager(path,profile,positions,filter.past,0,shifts.len()>30))
                }
            }
            };
            @let requests=html!{
                    h2 id="leave"{(t("Nghỉ phép"))}
                    details.note{summary{(t("Tạo đơn nghỉ"))}form.stack method="post" action=(path){
                        (fields(profile,&auth::id()?))
                        label{(t("Loại nghỉ")) select name="kind"{@for (key,label) in LEAVE{option value=(key){(t(label))}}}}
                        label{(t("Từ ngày")) input type="date" name="start" required;}
                        label{(t("Đến ngày")) input type="date" name="end" required;}
                        label{(t("Số giờ nghỉ")) input name="hours" inputmode="decimal" maxlength="9";}
                        label{(t("Lý do")) input name="note" maxlength="300";}
                        button name="action" value="leave"{(t("Gửi đơn"))}
                    }}
                    @for r in leave.iter().take(30){
                        @let state=r.get::<_,&str>(2);
                        @let kind=r.get::<_,&str>(1);
                        details.note{
                            summary{(r.get::<_,&str>(3)) " – " (r.get::<_,&str>(4)) " · "
                                (t(match state{"APPROVED"=>"Đã duyệt","REJECTED"=>"Bị từ chối","CANCELLED"=>"Đã hủy",_=>"Chờ duyệt"}))}
                            p{(LEAVE.iter().find(|(key,_)|*key==kind).map_or(kind,|p|t(p.1))) " · " (r.get::<_,Option<&str>>(5).unwrap_or(""))}
                            @if let Some(hours)=r.get::<_,Option<&str>>(7){p{(t("Số giờ nghỉ")) " · " (hours)}}
                            @if let Some(note)=r.get::<_,Option<&str>>(6){p{(note)}}
                            @if team && state=="REQUESTED"{form.stack method="post" action=(path){
                                (fields(profile,r.get(0)))
                                label{(t("Ý kiến quản lý")) input name="note" maxlength="300";}
                                button name="action" value="approve"{(t("Duyệt đơn"))}
                                button name="action" value="reject"{(t("Từ chối"))}
                            }}
                        }
                    }
                    (pager(path,profile,positions,filter.past,2,leave.len()>30))

            };
            @if team{
                div.workbench{
                    section.panel id="overview" data-tab=(t("Tổng quan")) data-count=(profiles.len()){
                        @for p in &profiles{
                            form method="get" action="/staff#time"{
                                button.item name="profile" value=(p.get::<_,&str>(0)){
                                    b{(p.get::<_,&str>(1))}
                                    small{(p.get::<_,&str>(2))}
                                }
                            }
                        }
                    }
                    div id="time" data-tab=(t("Ca & chấm công")) data-selected[!selected.is_empty()]{(time)}
                    section.panel.stack id="requests" data-tab=(t("Nghỉ phép")) data-count=(leave.len().min(30)){
                        h2{(row.get::<_,&str>(1))}
                        (requests)
                    }
                }
            }@else{
                (time)
                section.panel.stack{(requests)}
            }
        },
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Adjust,
    Enter,
    Exit,
    Shift,
    Leave,
    Approve,
    Reject,
}
#[derive(Deserialize)]
pub struct Change {
    action: Action,
    #[serde(default)]
    version: String,
    id: String,
    profile: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    note: String,
    #[serde(default)]
    start: String,
    #[serde(default)]
    end: String,
    #[serde(default)]
    hours: String,
}
pub async fn submit(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Change>,
) -> Result<Redirect> {
    save(pool, headers, f, false).await
}
pub async fn update(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Change>,
) -> Result<Redirect> {
    save(pool, headers, f, true).await
}
async fn save(pool: Pool, headers: HeaderMap, f: Change, team: bool) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if (team && !a.manages())
        || (!team
            && matches!(
                f.action,
                Action::Approve | Action::Reject | Action::Shift | Action::Adjust
            ))
    {
        return Err(Failure::Forbidden);
    }
    if f.note.chars().count() > 300
        || f.kind.chars().count() > 100
        || f.profile.is_empty()
        || !f
            .profile
            .bytes()
            .all(|v| v.is_ascii_alphanumeric() || matches!(v, b'-' | b'_'))
    {
        return Err(Failure::Invalid);
    }
    if matches!(f.action, Action::Enter | Action::Leave | Action::Shift)
        && (f.id.len() != 64 || !f.id.bytes().all(|v| v.is_ascii_hexdigit()))
    {
        return Err(Failure::Invalid);
    }
    let tx = db.transaction().await?;
    tx.query_one(
        "SELECT pg_advisory_xact_lock(hashtextextended($1,0))",
        &[&format!("attendance/{}", f.profile)],
    )
    .await?;
    if !tx
        .query(PROFILES, &[&a.org, &a.clinic, &(!team).then_some(&a.user)])
        .await?
        .iter()
        .any(|r| r.get::<_, &str>(0) == f.profile)
    {
        return Err(Failure::Forbidden);
    }
    let note = f.note.trim();
    let args: &[&(dyn tokio_postgres::types::ToSql + Sync)] =
        &[&f.id, &a.org, &a.clinic, &f.profile, &note];
    let (count,action,kind)=match f.action{
        Action::Adjust=>{
            if note.is_empty()||note.chars().any(char::is_control)||!EXIT.iter().any(|(k,_)|*k==f.kind){return Err(Failure::Invalid)}
            tx.query_one("SELECT pg_advisory_xact_lock(hashtextextended($1,0))",&[&format!("payroll:{}",a.org)]).await?;
            if !tx.query_one(r#"WITH data AS (SELECT $1::text lo,nullif($2,'') hi,'^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}(:[0-9]{2}([.][0-9]{1,3})?)?$' re)
            SELECT CASE WHEN lo~re AND pg_input_is_valid(lo,'timestamp') AND (hi IS NULL OR hi~re AND pg_input_is_valid(hi,'timestamp'))
                THEN lo::timestamp<=now()+interval '7 hours' AND (hi IS NULL OR (hi::timestamp>lo::timestamp AND hi::timestamp<=now()+interval '7 hours'))
                ELSE false END FROM data"#,&[&f.start,&f.end]).await?.get::<_,bool>(0){return Err(Failure::Invalid)}
            let n=tx.execute(r#"WITH times AS (SELECT $6::text::timestamp-interval '7 hours' lo,nullif($7,'')::timestamp-interval '7 hours' hi),
            old AS (SELECT l.* FROM "AttendanceLog" l WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 AND "staffProfileId"=$4 AND xmin::text=$5 FOR UPDATE),
            changed AS (UPDATE "AttendanceLog" l SET "clockInAt"=t.lo,"clockOutAt"=t.hi,"outStatus"=CASE WHEN t.hi IS NOT NULL THEN $8::text END,
              note=$9,adjusted=true,"updatedAt"=now() FROM old o,times t WHERE l.id=o.id
              AND NOT EXISTS(SELECT FROM "PayrollRun" WHERE "organizationId"=$2 AND ("clinicId"=$3 OR "clinicId" IS NULL) AND status<>'VOID'
                AND (o."clockInAt" BETWEEN "periodStart" AND "periodEnd" OR t.lo BETWEEN "periodStart" AND "periodEnd"))
              AND NOT EXISTS(SELECT FROM "AttendanceLog" x WHERE x."organizationId"=$2 AND x."staffProfileId"=$4 AND x.id<>$1
                AND x."clockInAt"<coalesce(t.hi,'infinity') AND coalesce(x."clockOutAt",'infinity')>t.lo)
              RETURNING o."clockInAt" start_before,o."clockOutAt" end_before,o."outStatus" kind_before,o.note note_before,
                l."clockInAt" start_after,l."clockOutAt" end_after,l."outStatus" kind_after,l.note note_after)
            INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
            SELECT $10,$2,$11,'attendance.adjusted','AttendanceLog',$1,to_jsonb(changed) FROM changed"#,
            &[&f.id,&a.org,&a.clinic,&f.profile,&f.version,&f.start,&f.end,&f.kind,&note,&auth::id()?,&a.user]).await?;
            if n!=1{return Err(Failure::Stale)}
            tx.commit().await?;
            return Ok(Redirect::to(&format!("/staff?profile={}",f.profile)))
        }
        Action::Enter=>(tx.execute(r#"INSERT INTO "AttendanceLog"(id,"organizationId","clinicId","staffProfileId","clockInAt",note,"updatedAt")
            SELECT $1,$2,$3,$4,now(),nullif($5,''),now() WHERE NOT EXISTS(SELECT FROM "AttendanceLog" WHERE "organizationId"=$2 AND "staffProfileId"=$4 AND "clockOutAt" IS NULL) ON CONFLICT DO NOTHING"#,args).await?,
            if team{"attendance.clock_in"}else{"employee_app.clock_in"},"AttendanceLog"),
        Action::Exit=>{
            if !EXIT.iter().any(|(k,_)|*k==f.kind){return Err(Failure::Invalid)}
            (tx.execute(r#"UPDATE "AttendanceLog" SET "clockOutAt"=now(),"outStatus"=$5,"updatedAt"=now() WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 AND "staffProfileId"=$4 AND "clockOutAt" IS NULL AND "clockInAt"<=now()"#,&[&f.id,&a.org,&a.clinic,&f.profile,&f.kind]).await?,
            if team{"attendance.clock_out"}else{"employee_app.clock_out"},"AttendanceLog")
        }
        Action::Approve|Action::Reject=>{
            let (status,event)=if matches!(f.action,Action::Approve){("APPROVED","leave_request.approved")}else{("REJECTED","leave_request.rejected")};
            (tx.execute(r#"UPDATE "LeaveRequest" SET status=$6::text::"LeaveStatus","decisionNote"=nullif($5,''),"updatedAt"=now() WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 AND "staffProfileId"=$4 AND status='REQUESTED'"#,&[&f.id,&a.org,&a.clinic,&f.profile,&note,&status]).await?,event,"LeaveRequest")
        }
        Action::Shift|Action::Leave=>{
            let shift=matches!(f.action,Action::Shift);
            if !shift&&!LEAVE.iter().any(|(k,_)|*k==f.kind){return Err(Failure::Invalid)}
            let valid=tx.query_one(r#"SELECT CASE WHEN $3::boolean THEN
            $1::text ~ '^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-2][0-9]:[0-5][0-9]$' AND $2::text ~ '^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-2][0-9]:[0-5][0-9]$'
            AND pg_input_is_valid($1,'timestamp') AND pg_input_is_valid($2,'timestamp') AND $1<$2
            ELSE $1 ~ '^[0-9]{4}-[0-9]{2}-[0-9]{2}$' AND $2 ~ '^[0-9]{4}-[0-9]{2}-[0-9]{2}$'
            AND pg_input_is_valid($1,'date') AND pg_input_is_valid($2,'date') AND $1<=$2 END"#,&[&f.start,&f.end,&shift]).await?.get::<_,bool>(0);
            if !valid{return Err(Failure::Invalid)}
            let hours=f.hours.trim().replace(',',".");
            if shift {
                if !hours.is_empty() || !tx.query_one("SELECT $2::text::timestamp-$1::text::timestamp BETWEEN interval '1 minute' AND interval '24 hours'", &[&f.start,&f.end]).await?.get::<_,bool>(0){return Err(Failure::Invalid)}
            }else if !hours.is_empty() && !tx.query_one(r#"SELECT CASE WHEN $1::text ~ '^[0-9]{1,6}([.][0-9]{1,2})?$'
                THEN $1::numeric>0 AND $1::numeric<=24*($3::text::date-$2::text::date+1) ELSE false END"#,&[&hours,&f.start,&f.end]).await?.get::<_,bool>(0){return Err(Failure::Invalid)}
            let mut args:Vec<&(dyn tokio_postgres::types::ToSql+Sync)>=vec![&f.id,&a.org,&a.clinic,&f.profile,&note,&f.kind,&f.start,&f.end];
            let (sql,event,kind)=if shift{
                (r#"INSERT INTO "StaffShift"(id,"organizationId","clinicId","staffProfileId",notes,"roleOnShift","startsAt","endsAt","updatedAt")
                SELECT $1,$2,$3,$4,nullif($5,''),nullif($6,''),$7::text::timestamp-interval '7 hours',$8::text::timestamp-interval '7 hours',now()
                WHERE NOT EXISTS(SELECT FROM "StaffShift" WHERE "staffProfileId"=$4 AND status<>'CANCELLED' AND "startsAt"<$8::text::timestamp-interval '7 hours' AND "endsAt">$7::text::timestamp-interval '7 hours') ON CONFLICT DO NOTHING"#,"staff_shift.created","StaffShift")
            }else{
                args.push(&hours);
                (r#"INSERT INTO "LeaveRequest"(id,"organizationId","clinicId","staffProfileId",reason,"leaveType","startsAt","endsAt",hours,"updatedAt")
                VALUES($1,$2,$3,$4,nullif($5,''),$6,$7::text::date-interval '7 hours',$8::text::date+interval '17 hours'-interval '1 millisecond',nullif($9::text,'')::numeric,now()) ON CONFLICT DO NOTHING"#,if team{"leave_request.created"}else{"employee_app.leave_requested"},"LeaveRequest")
            };
            (tx.execute(sql,&args).await?,event,kind)
        }
    };
    if count != 1 {
        return Err(Failure::Stale);
    }
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId") VALUES($1,$2,$3,$4,$5,$6)"#,&[&auth::id()?,&a.org,&a.user,&action,&kind,&f.id]).await?;
    tx.commit().await?;
    Ok(if team {
        Redirect::to(&format!("/staff?profile={}", f.profile))
    } else {
        Redirect::to("/employee-app")
    })
}
