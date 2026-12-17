use crate::language::text as t;
use crate::{
    Failure, Form, HeaderMap, IntoResponse, Markup, Pool, Redirect, Response, Result, State, html,
    views,
};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

#[derive(serde::Deserialize)]
pub struct Credentials {
    pub(crate) email: String,
    pub(crate) password: String,
    #[serde(default)]
    pub(crate) clinic: String,
}

pub async fn form() -> Markup {
    views::landing(
        "Đăng nhập",
        html! { main.login.panel{
         b.brand{(crate::icons::brand()) "Codexdentist"} h1{(t("Đăng nhập"))}
         form.stack method="post" action="/login" {
          label{"Email" input type="email" name="email" autocomplete="username" required;}
          label{(t("Mật khẩu")) input type="password" name="password" autocomplete="current-password" required;}
          label{(t("Tên chi nhánh (nếu có nhiều chi nhánh)")) input name="clinic";}
          button{(t("Đăng nhập"))}
         }
         a href="/reset-password"{(t("Đặt mật khẩu bằng mã"))}
         a href="/signup"{(t("Đăng ký dùng thử"))}
         (crate::language::switcher())
        }},
    )
}
pub struct Actor {
    pub user: String,
    pub org: String,
    pub clinic: String,
    pub clinic_name: String,
    pub display_name: String,
    pub roles: Vec<String>,
}
impl Actor {
    pub fn manages(&self) -> bool {
        self.roles
            .iter()
            .any(|r| matches!(r.as_str(), "OWNER" | "AREA_MANAGER" | "CLINIC_MANAGER"))
    }
    pub fn intake(&self) -> bool {
        self.manages() || self.roles.iter().any(|role| role == "FRONT_DESK")
    }
    pub fn billing(&self) -> bool {
        self.manages()
            || self
                .roles
                .iter()
                .any(|r| matches!(r.as_str(), "FRONT_DESK" | "BILLING"))
    }
    pub fn clinical(&self) -> bool {
        self.manages()
            || self
                .roles
                .iter()
                .any(|r| matches!(r.as_str(), "DENTIST" | "HYGIENIST"))
    }
    pub fn schedule(&self) -> bool {
        self.manages()
            || self
                .roles
                .iter()
                .any(|r| matches!(r.as_str(), "FRONT_DESK" | "DENTIST" | "HYGIENIST"))
    }
}
pub fn valid_email(email: &str) -> bool {
    email.len() <= 254
        && !email.chars().any(|c| c.is_control() || c.is_whitespace())
        && email.split_once('@').is_some_and(|(user, domain)| {
            !user.is_empty() && !domain.is_empty() && !domain.contains('@')
        })
}
pub(crate) fn digest(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}
fn session(headers: &HeaderMap) -> Result<String> {
    let value = headers
        .get("cookie")
        .and_then(|c| c.to_str().ok())
        .and_then(|cookies| {
            cookies
                .split(';')
                .find_map(|p| p.trim().strip_prefix(session_prefix()))
        })
        .ok_or(Failure::Login)?;
    if value.len() != 64 || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Failure::Login);
    }
    Ok(digest(value))
}
// An explicit organization-wide assignment covers every active clinic in that organization.
macro_rules! clinic_scope {
    ($query:literal) => {
        concat!(r#"WITH scope AS (
 SELECT "userId","clinicId" FROM "UserClinic"
 UNION
 SELECT r."userId",branch.id FROM "UserRoleAssignment" r
 JOIN "Clinic" branch ON branch."organizationId"=r."organizationId" AND branch.active
 WHERE r.active AND r."clinicId" IS NULL AND r."scopeKey"='GLOBAL' AND r.role IN ('OWNER','AREA_MANAGER')
) "#,$query)
    };
}
pub async fn identity(
    db: &impl deadpool_postgres::GenericClient,
    headers: &HeaderMap,
) -> Result<Actor> {
    let key = session(headers)?;
    let statement=db.prepare_cached(r#"SELECT u.id,u."organizationId",c.id,c.name,
 CASE WHEN EXISTS(SELECT FROM "UserRoleAssignment" WHERE "userId"=u.id)
 THEN ARRAY(SELECT role::text FROM "UserRoleAssignment" WHERE active AND "userId"=u.id AND "organizationId"=c."organizationId" AND ("clinicId" IS NULL OR "clinicId"=c.id))
 ELSE ARRAY[u.role::text] END,u."fullName"
 FROM "Session" s JOIN "User" u ON s."userId"=u.id
 JOIN "Organization" o ON o.id=u."organizationId"
 JOIN "Clinic" c ON c.id=s."activeClinicId" AND c."organizationId"=o.id
 WHERE s."tokenHash"=$1 AND s.id LIKE 'rust:%' AND s."expiresAt">now() AND u.active AND c.active AND NOT u."mustChangePassword"
 AND (EXISTS(SELECT FROM "UserClinic" WHERE "userId"=u.id AND "clinicId"=c.id)
   OR EXISTS(SELECT FROM "UserRoleAssignment" WHERE "userId"=u.id AND "organizationId"=o.id
     AND "clinicId" IS NULL AND active AND "scopeKey"='GLOBAL' AND role IN ('OWNER','AREA_MANAGER')))
 AND (u."passwordChangedAt" IS NULL OR u."passwordChangedAt"<=s."createdAt")
 AND (NOT o."isDemo" OR o."demoExpiresAt">now()) AND (o."trialEndsAt" IS NULL OR o."trialEndsAt">now())"#).await?;
    let r = db
        .query_opt(&statement, &[&key])
        .await?
        .ok_or(Failure::Login)?;
    let a = Actor {
        user: r.get(0),
        org: r.get(1),
        clinic: r.get(2),
        clinic_name: r.get(3),
        display_name: r.get(5),
        roles: r.get(4),
    };
    Ok(a)
}
pub async fn actor(
    db: &impl deadpool_postgres::GenericClient,
    headers: &HeaderMap,
) -> Result<Actor> {
    let a = identity(db, headers).await?;
    if !a.schedule() && !a.billing() {
        return Err(Failure::Forbidden);
    }
    Ok(a)
}
fn verify(password: &str, hash: &str) -> bool {
    let fields: Vec<_> = hash.split('$').collect();
    let ["pbkdf2_sha256", rounds, salt, expected] = fields.as_slice() else {
        return false;
    };
    let rounds = match *rounds {
        "310000" => 310000,
        "600000" => 600000,
        _ => return false,
    };
    let mut bytes = Zeroizing::new([0u8; 32]);
    let mut target = Zeroizing::new([0u8; 32]);
    if hex::decode_to_slice(expected, &mut *target).is_err() {
        return false;
    }
    pbkdf2::pbkdf2_hmac::<Sha256>(password.as_bytes(), salt.as_bytes(), rounds, &mut *bytes);
    bool::from(bytes.ct_eq(&*target))
}
pub(crate) async fn hash_password(password: Zeroizing<String>) -> Result<String> {
    let salt = id()?;
    tokio::task::spawn_blocking(move || {
        let mut bytes = Zeroizing::new([0u8; 32]);
        pbkdf2::pbkdf2_hmac::<Sha256>(password.as_bytes(), salt.as_bytes(), 600000, &mut *bytes);
        format!(
            "pbkdf2_sha256$600000${salt}${}",
            hex::encode(bytes.as_slice())
        )
    })
    .await
    .map_err(|_| Failure::Busy)
}
pub fn id() -> Result<String> {
    let mut data = [0u8; 32];
    getrandom::fill(&mut data).map_err(|_| Failure::Database)?;
    Ok(hex::encode(data))
}
pub(crate) async fn limit(db: &tokio_postgres::Client, key: &str) -> Result<()> {
    let count:i32=db.query_one(r#"INSERT INTO "SecurityRateLimitBucket" AS b ("keyHash",count,"resetAt","updatedAt")
 VALUES($1,1,now()+interval '10 min',now()) ON CONFLICT ("keyHash") DO UPDATE SET
 count=CASE WHEN b."resetAt"<=now() THEN 1 ELSE b.count+1 END,
 "resetAt"=CASE WHEN b."resetAt"<=now() THEN now()+interval '10 min' ELSE b."resetAt" END,"updatedAt"=now()
 RETURNING count"#,&[&digest(key)]).await?.get(0);
    if count > 8 {
        return Err(Failure::Busy);
    }
    Ok(())
}
pub async fn login(State(pool): State<Pool>, Form(input): Form<Credentials>) -> Result<Response> {
    let password = Zeroizing::new(input.password);
    let email = input.email.trim().to_lowercase();
    if password.len() > 512 || email.len() > 254 || email.is_empty() {
        return Err(Failure::Invalid);
    }
    let db = pool.get().await?;
    limit(&db, &format!("login:{email}")).await?;
    let rows=db.query(clinic_scope!(r#"SELECT u.id,u."passwordHash",c.id,
 CASE WHEN EXISTS(SELECT FROM "UserRoleAssignment" WHERE "userId"=u.id)
 THEN EXISTS(SELECT FROM "UserRoleAssignment" WHERE "userId"=u.id AND "organizationId"=u."organizationId" AND active AND ("clinicId"=c.id OR "clinicId" IS NULL) AND role='PATIENT')
 ELSE u.role='PATIENT' END,u.xmin::text FROM "User" u JOIN scope m ON m."userId"=u.id
 JOIN "Clinic" c ON c.id=m."clinicId" AND c."organizationId"=u."organizationId"
 JOIN "Organization" o ON o.id=u."organizationId"
 WHERE (NOT o."isDemo" OR o."demoExpiresAt">now()) AND (o."trialEndsAt" IS NULL OR o."trialEndsAt">now())
 AND u.email=$1 AND u.active AND NOT u."mustChangePassword" AND c.active AND ($2='' OR c.name=$2) LIMIT 2"#),&[&email,&input.clinic.trim()]).await?;
    let hash = rows
        .first()
        .map(|r| r.get::<_, String>(1))
        .unwrap_or_else(|| format!("pbkdf2_sha256$310000$missing${}", "0".repeat(64)));
    let valid = tokio::task::spawn_blocking(move || verify(&password, &hash))
        .await
        .map_err(|_| Failure::Busy)?;
    if !valid || rows.len() != 1 {
        return Err(Failure::Forbidden);
    }
    let user: &str = rows[0].get(0);
    let clinic: &str = rows[0].get(2);
    let token = id()?;
    let inserted=db.execute(r#"INSERT INTO "Session" (id,"userId","tokenHash","activeClinicId","expiresAt")
 SELECT $1,id,$3,$4,now()+interval '8 hours' FROM "User" WHERE id=$2 AND "passwordHash"=$5 AND active AND NOT "mustChangePassword" AND xmin::text=$6 AND EXISTS(SELECT FROM "Clinic" WHERE id=$4 AND active FOR SHARE) FOR SHARE"#,
 &[&format!("rust:{}",id()?),&user,&digest(&token),&clinic,&rows[0].get::<_,&str>(1),&rows[0].get::<_,&str>(4)]).await?;
    if inserted != 1 {
        return Err(Failure::Forbidden);
    }
    Ok((
        [("set-cookie", cookie(&token))],
        Redirect::to(if rows[0].get::<_, bool>(3) {
            "/patient-app"
        } else {
            "/patients"
        }),
    )
        .into_response())
}
pub async fn logout(State(pool): State<Pool>, headers: HeaderMap) -> Result<Response> {
    pool.get()
        .await?
        .execute(
            r#"DELETE FROM "Session" WHERE "tokenHash"=$1 AND id LIKE 'rust:%'"#,
            &[&session(&headers)?],
        )
        .await?;
    Ok(([("set-cookie", cookie(""))], Redirect::to("/login")).into_response())
}

fn session_prefix() -> &'static str {
    if crate::proxied() {
        "__Host-cd_session="
    } else {
        "cd_local="
    }
}
fn cookie(token: &str) -> String {
    let ttl = if token.is_empty() { 0 } else { 28800 };
    format!(
        "{}{token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={ttl}{}",
        session_prefix(),
        crate::cookie_suffix()
    )
}
const CLINICS: &str = clinic_scope!(
    r#"SELECT c.id,c.name,c.city FROM "Clinic" c JOIN scope m ON m."clinicId"=c.id
    WHERE c.active AND c."organizationId"=$1 AND m."userId"=$2
    AND (NOT EXISTS(SELECT 1 FROM "UserRoleAssignment" WHERE "userId"=$2)
        OR EXISTS(SELECT 1 FROM "UserRoleAssignment" WHERE "userId"=$2 AND "organizationId"=$1
        AND active AND role<>'PATIENT' AND ("clinicId" IS NULL OR "clinicId"=c.id))) ORDER BY c.name,c.id"#
);

pub async fn clinics(State(pool): State<Pool>, headers: HeaderMap) -> Result<Markup> {
    let db = pool.get().await?;
    let a = actor(&db, &headers).await?;
    let choices = db.query(CLINICS, &[&a.org, &a.user]).await?;
    Ok(views::workspace(
        &a,
        "Đổi chi nhánh",
        html! {
            section.panel{
                form.stack method="post" action="/clinics"{
                    @for c in choices{
                        @let id=c.get::<_,&str>(0);
                        @if id==a.clinic{p{(t("Đang làm việc tại ")) (c.get::<_,&str>(1))}}
                        @else{button name="clinic" value=(id){(c.get::<_,&str>(1)) " · " (c.get::<_,&str>(2))}}
                    }
                }
            }
        },
    ))
}
#[derive(serde::Deserialize)]
pub struct Choice {
    clinic: String,
}
pub async fn switch(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Choice>,
) -> Result<Response> {
    let mut db = pool.get().await?;
    let a = actor(&db, &headers).await?;
    let tx = db.transaction().await?;
    tx.query_one(r#"SELECT id FROM "User" WHERE id=$1 FOR SHARE"#, &[&a.user])
        .await?;
    if !tx
        .query(&format!("{CLINICS} FOR SHARE OF c"), &[&a.org, &a.user])
        .await?
        .iter()
        .any(|c| c.get::<_, &str>(0) == f.clinic)
    {
        return Err(Failure::Forbidden);
    }
    let token = id()?;
    if tx.execute(r#"WITH old AS (DELETE FROM "Session" WHERE "tokenHash"=$1 AND id LIKE 'rust:%' AND "userId"=$2 AND "expiresAt">now() RETURNING "expiresAt","createdAt")
        INSERT INTO "Session"(id,"userId","tokenHash","activeClinicId","expiresAt","createdAt")
        SELECT $3,$2,$4,$5,"expiresAt","createdAt" FROM old"#,&[&session(&headers)?,&a.user,&format!("rust:{}",id()?),&digest(&token),&f.clinic]).await?!=1{return Err(Failure::Login)}
    tx.execute(
        r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId")
        VALUES($1,$2,$3,'session.clinic_changed','Clinic',$4)"#,
        &[&id()?, &a.org, &a.user, &f.clinic],
    )
    .await?;
    tx.commit().await?;
    Ok(([("set-cookie", cookie(&token))], Redirect::to("/patients")).into_response())
}
