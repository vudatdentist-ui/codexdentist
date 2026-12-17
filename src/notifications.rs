use crate::{Failure, Form, HeaderMap, Markup, Pool, Redirect, Result, State, auth, html, views};
use axum::extract::Query;
use std::collections::{BTreeMap, HashMap};
use tokio_postgres::Client;

const LINKS: [(&str, &str); 5] = [
    ("", "Không đính kèm"),
    ("/schedule", "Lịch hẹn"),
    ("/tasks", "Công việc"),
    ("/employee-app", "Ca làm của tôi"),
    ("/community", "Cộng đồng"),
];
struct Recipient {
    user: String,
    clinic: String,
    email: String,
}
#[derive(Default)]
struct Audience {
    people: Vec<Recipient>,
    groups: BTreeMap<String, (String, Vec<usize>)>,
}
impl Audience {
    fn add(&mut self, key: String, name: &str) {
        self.groups
            .entry(key)
            .or_insert_with(|| (name.to_owned(), vec![]))
            .1
            .push(self.people.len());
    }
}

async fn audience(db: &Client, a: &auth::Actor) -> Result<Audience> {
    if !a.manages() {
        return Err(Failure::Forbidden);
    }
    let wide = crate::locations::allowed(db, a).await?;
    let mut out = Audience::default();
    let rows=db.query(r#"SELECT u.id,u."fullName",u.email,c.id,c.name,ch.id,ch.name,
 CASE WHEN EXISTS(SELECT FROM "UserRoleAssignment" WHERE "userId"=u.id)
 THEN ARRAY(SELECT role::text FROM "UserRoleAssignment" WHERE "userId"=u.id AND active AND "organizationId"=$1 AND ("clinicId" IS NULL OR "clinicId"=c.id))
 ELSE ARRAY[u.role::text] END
 FROM "User" u JOIN "UserClinic" m ON m."userId"=u.id JOIN "Clinic" c ON c.id=m."clinicId"
 LEFT JOIN "Chain" ch ON ch.id=c."chainId" AND ch."organizationId"=$1 AND ch.active
 WHERE u.active AND u.role<>'PATIENT' AND u."organizationId"=$1 AND c.active AND c."organizationId"=$1 AND (c.id=$2 OR $3)
 AND NOT EXISTS(SELECT FROM "UserRoleAssignment" WHERE "userId"=u.id AND active AND role='PATIENT')
 ORDER BY (c.id=$2) DESC,c.id,u.id"#,&[&a.org,&a.clinic,&wide]).await?;
    for r in rows {
        let roles: Vec<String> = r.get(7);
        if roles.is_empty() {
            continue;
        }
        let user: String = r.get(0);
        let clinic: String = r.get(3);
        out.add(
            "all".into(),
            if wide {
                "Toàn bộ nhân viên"
            } else {
                "Tất cả nhân viên chi nhánh"
            },
        );
        out.add(
            format!("user_{user}"),
            &format!("{} · {}", r.get::<_, &str>(1), r.get::<_, &str>(2)),
        );
        if wide {
            out.add(format!("clinic_{clinic}"), r.get(4));
            if let Some(chain) = r.get::<_, Option<&str>>(5) {
                out.add(format!("chain_{chain}"), r.get(6));
            }
        }
        for (role, _, label) in crate::accounts::ROLES.into_iter().chain([
            ("OWNER", "", "Chủ phòng khám"),
            ("AREA_MANAGER", "", "Quản lý vùng"),
        ]) {
            if roles.iter().any(|v| v == role) {
                out.add(format!("role_{role}"), label);
            }
        }
        out.people.push(Recipient {
            user,
            clinic,
            email: r.get(2),
        });
    }
    Ok(out)
}

#[derive(serde::Deserialize)]
pub struct Page {
    #[serde(default)]
    page: u32,
}

pub async fn index(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Query(Page { page }): Query<Page>,
) -> Result<Markup> {
    let db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if page > 20000 {
        return Err(Failure::Invalid);
    }
    let rows=db.query(r#"SELECT coalesce(subject,'Thông báo'),body,metadata->>'actionUrl',metadata->>'priority',
 to_char("createdAt"+interval '7 hours','DD/MM/YYYY HH24:MI') FROM "Notification"
 WHERE "organizationId"=$1 AND "clinicId"=$2 AND "userId"=$3 AND channel='IN_APP' AND status='SENT' AND "patientId" IS NULL
 ORDER BY "createdAt" DESC,id LIMIT 31 OFFSET $4"#,&[&a.org,&a.clinic,&a.user,&(i64::from(page)*30)]).await?;
    Ok(views::workspace(
        &a,
        "Thông báo",
        html! {
        @if a.manages(){
        @let choices=audience(&db,&a).await?;
        @let failed=db.query(r#"SELECT n.id,coalesce(n.subject,'Thông báo'),u."fullName" FROM "Notification" n
 JOIN "User" u ON u.id=n."userId" AND u."organizationId"=n."organizationId" AND u.active AND u.role<>'PATIENT'
 JOIN "UserClinic" m ON m."userId"=u.id AND m."clinicId"=n."clinicId"
 WHERE n."organizationId"=$1 AND n."clinicId"=$2 AND n."patientId" IS NULL AND n.channel='IN_APP' AND n.status='FAILED'
 ORDER BY n."createdAt",n.id LIMIT 30"#,&[&a.org,&a.clinic]).await?;
        @if !failed.is_empty(){section.panel{h2{"Thông báo nội bộ chưa gửi được"}
        @for r in failed{
            form.pager method="post" action="/notifications/retry"{
                span{(r.get::<_,&str>(1)) " · " (r.get::<_,&str>(2))}
                button name="id" value=(r.get::<_,&str>(0)){"Gửi lại"}
            }
        }}}

        details.panel{summary{"Soạn thông báo nội bộ"}
        form.stack method="post" action="/notifications"{
        input type="hidden" name="id" value=(auth::id()?);
        label{"Tiêu đề" input name="subject" required maxlength="160";}
        label{"Nội dung" textarea name="body" required maxlength="4000"{}}
        label{"Ưu tiên" select name="priority"{option value="medium"{"Vừa"} option value="high"{"Cao"} option value="low"{"Thấp"}}}
        label{"Liên kết" select name="link"{@for (url,label) in LINKS{option value=(url){(label)}}}}
        h3{"Người nhận"} small{"Chọn một hoặc nhiều nhóm. Mỗi người chỉ nhận một bản."}
        @for (prefix,title) in [("all",""),("chain_","Chuỗi"),("clinic_","Chi nhánh"),("role_","Vai trò"),("user_","Nhân viên")]{
        @if choices.groups.keys().any(|k|k.starts_with(prefix)){
        @if !title.is_empty(){strong{(title)}}
        @for (key,(name,_)) in choices.groups.iter().filter(|(k,_)|k.starts_with(prefix)){
        label.confirm{input type="checkbox" name=(key); " "(name)}
        }
        }}
        button{"Gửi thông báo"}
        }}}
        @if rows.is_empty(){p.panel{"Chưa có thông báo tại chi nhánh này."}}
        @for r in rows.iter().take(30){
        article.panel{small{(r.get::<_,&str>(4)) " · " (match r.get::<_,Option<&str>>(3){Some("high")=>"Ưu tiên cao",Some("low")=>"Ưu tiên thấp",_=>"Ưu tiên vừa"})}
        h2{(r.get::<_,&str>(0))}
        @for line in r.get::<_,&str>(1).lines(){(line) br;}
        @if let Some((url,label))=LINKS.iter().find(|(url,_)|!url.is_empty()&&Some(*url)==r.get::<_,Option<&str>>(2)){a href=(url){(label)}}
        }}
        @if page>0{a href=(format!("?page={}",page-1)){"Trang trước"}}
        @if rows.len()>30{a href=(format!("?page={}",page+1)){"Trang sau"}}
        },
    ))
}

pub async fn send(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(mut f): Form<HashMap<String, String>>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    let choices = audience(&db, &a).await?;
    let tx = db.transaction().await?;
    let mut take = |key: &str| f.remove(key).unwrap_or_default();
    let id = take("id");
    let subject = take("subject");
    let body = take("body");
    let priority = take("priority");
    let link = take("link");
    if id.len() != 64
        || !id.bytes().all(|c| c.is_ascii_hexdigit())
        || subject.trim().is_empty()
        || subject.chars().count() > 160
        || body.trim().is_empty()
        || body.chars().count() > 4000
        || !matches!(priority.as_str(), "low" | "medium" | "high")
        || !LINKS.iter().any(|(p, _)| *p == link)
        || f.is_empty()
    {
        return Err(Failure::Invalid);
    }
    let mut selected = vec![false; choices.people.len()];
    for (key, v) in f {
        if v != "on" {
            return Err(Failure::Invalid);
        }
        for &i in &choices.groups.get(&key).ok_or(Failure::Forbidden)?.1 {
            selected[i] = true;
        }
    }
    let mut recipients = BTreeMap::new();
    for (p, yes) in choices.people.into_iter().zip(selected) {
        if yes {
            recipients.entry(p.user).or_insert((p.clinic, p.email));
        }
    }
    if tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
 VALUES($1,$2,$3,'notification.in_app_broadcast','Notification',$1,jsonb_build_object('count',$4::bigint)) ON CONFLICT DO NOTHING"#,&[&id,&a.org,&a.user,&(recipients.len() as i64)]).await?!=1{return Err(Failure::Stale)}
    for (user, (clinic, email)) in recipients {
        tx.execute(r#"INSERT INTO "Notification"(id,"organizationId","clinicId","userId",channel,status,recipient,subject,body,"sentAt","updatedAt",metadata)
 VALUES($1,$2,$3,$4,'IN_APP','SENT',$5,$6,$7,now(),now(),jsonb_build_object('type','IN_APP_ANNOUNCEMENT','priority',$8::text,'actionUrl',$9::text,'broadcastId',$10::text))"#,&[&auth::id()?,&a.org,&clinic,&user,&email,&subject.trim(),&body.trim(),&priority,&link,&id]).await?;
    }
    tx.commit().await?;
    Ok(Redirect::to("/notifications"))
}

#[derive(serde::Deserialize)]
pub struct Retry {
    id: String,
}

pub async fn retry(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Retry>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.manages() {
        return Err(Failure::Forbidden);
    }
    let tx = db.transaction().await?;
    if tx.execute(r#"UPDATE "Notification" n SET status='SENT',"sentAt"=now(),"failedReason"=NULL,"updatedAt"=now()
 WHERE n.id=$1 AND n."organizationId"=$2 AND n."clinicId"=$3 AND n."patientId" IS NULL AND n.channel='IN_APP' AND n.status='FAILED'
 AND EXISTS(SELECT FROM "User" u JOIN "UserClinic" m ON m."userId"=u.id AND m."clinicId"=$3
 WHERE u.id=n."userId" AND u."organizationId"=$2 AND u.active AND u.role<>'PATIENT'
 AND NOT EXISTS(SELECT FROM "UserRoleAssignment" WHERE "userId"=u.id AND active AND role='PATIENT'))"#,&[&f.id,&a.org,&a.clinic]).await?!=1{return Err(Failure::Stale)}
    tx.execute(
        r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId")
 VALUES($1,$2,$3,'notification.in_app_retried','Notification',$4)"#,
        &[&auth::id()?, &a.org, &a.user, &f.id],
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to("/notifications"))
}
