use crate::language::text as t;
use crate::{
    Failure, Form, HeaderMap, IntoResponse, Markup, Pool, Redirect, Response, Result, State, auth,
    html, views,
};
use zeroize::Zeroizing;

pub(crate) const ROLES: [(&str, &str, &str); 5] = [
    ("CLINIC_MANAGER", "manager", "Quản lý chi nhánh"),
    ("DENTIST", "dentist", "Bác sĩ"),
    ("HYGIENIST", "hygienist", "Vệ sinh viên nha khoa"),
    ("FRONT_DESK", "front", "Lễ tân"),
    ("BILLING", "billing", "Thu ngân"),
];

fn allowed(a: &auth::Actor) -> Result<&'static [(&'static str, &'static str, &'static str)]> {
    if !a.manages() {
        return Err(Failure::Forbidden);
    }
    Ok(
        if a.roles
            .iter()
            .any(|r| matches!(r.as_str(), "OWNER" | "AREA_MANAGER"))
        {
            &ROLES
        } else {
            &ROLES[1..]
        },
    )
}
pub(crate) fn assignable(a: &auth::Actor) -> Result<Vec<&'static str>> {
    Ok(allowed(a)?.iter().map(|r| r.0).collect())
}
pub(crate) const TARGET: &str = r#"FROM "User" u JOIN "UserClinic" m ON m."userId"=u.id AND m."clinicId"=$2
 WHERE u."organizationId"=$1 AND u.id<>$3 AND u.role::text=ANY($4)
 AND NOT EXISTS(SELECT FROM "UserClinic" x JOIN "Clinic" c ON c.id=x."clinicId" WHERE x."userId"=u.id AND c."organizationId"<>$1)
 AND (NOT EXISTS(SELECT FROM "UserClinic" x WHERE x."userId"=u.id AND x."clinicId"<>$2)
      OR (EXISTS(SELECT FROM "StaffProfile" p WHERE p."userId"=u.id AND p."clinicId"=$2 AND p."organizationId"=$1)
      AND EXISTS(SELECT FROM "User" admin WHERE admin.id=$3 AND admin."organizationId"=$1 AND admin.active
        AND CASE WHEN EXISTS(SELECT FROM "UserRoleAssignment" WHERE "userId"=$3)
        THEN EXISTS(SELECT FROM "UserRoleAssignment" WHERE "userId"=$3 AND active AND "organizationId"=$1 AND "clinicId" IS NULL AND role IN ('OWNER','AREA_MANAGER'))
        ELSE admin.role IN ('OWNER','AREA_MANAGER') END)))
 AND NOT EXISTS(SELECT FROM "UserRoleAssignment" r WHERE r."userId"=u.id AND
 (r."organizationId"<>$1 OR r."clinicId" IS NULL OR r."scopeKey"<>r."clinicId" OR NOT r.role::text=ANY($4)
 OR (r.active AND NOT EXISTS(SELECT FROM "UserClinic" x WHERE x."userId"=u.id AND x."clinicId"=r."clinicId"))))
 AND NOT EXISTS(SELECT FROM "StaffProfile" p WHERE p."userId"=u.id AND (p."organizationId"<>$1 OR p."clinicId" IS DISTINCT FROM $2))
 AND NOT EXISTS(SELECT FROM "Patient" p WHERE p."portalUserId"=u.id)"#;

const CONTRACTS: [(&str, &str); 4] = [
    ("FULL_TIME", "Toàn thời gian"),
    ("PART_TIME", "Bán thời gian"),
    ("CONTRACTOR", "Cộng tác viên"),
    ("INTERN", "Thực tập"),
];
const GENDERS: [&str; 4] = ["", "Nam", "Nữ", "Khác"];

fn options(a: &auth::Actor, current: &[String]) -> Markup {
    html! {@for &(role,key,label) in allowed(a).unwrap_or_default(){
    label.confirm{input type="checkbox" name=(key) checked[current.iter().any(|r|r==role)];(t(label))}
    }}
}
pub async fn index(State(pool): State<Pool>, headers: HeaderMap) -> Result<Markup> {
    let db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    let roles: Vec<_> = assignable(&a)?;
    let sql = format!(
        r#"SELECT u.id,u."fullName",u.email,u.active,u.xmin::text,u."mustChangePassword",
 CASE WHEN EXISTS(SELECT FROM "UserRoleAssignment" WHERE "userId"=u.id)
 THEN ARRAY(SELECT role::text FROM "UserRoleAssignment" WHERE "userId"=u.id AND active AND "clinicId"=$2)
 ELSE ARRAY[u.role::text] END, u.phone,
 (SELECT ARRAY[p."updatedAt"::text,p."employeeCode",coalesce(title,''),coalesce(department,''),"contractType",coalesce(to_char("hireDate",'YYYY-MM-DD'),''),coalesce(to_char("dateOfBirth",'YYYY-MM-DD'),''),coalesce(gender,''),CASE WHEN p."avatarStorageProvider"='local' AND p."avatarStorageKey" IS NOT NULL THEN 'yes' ELSE '' END]
 FROM "StaffProfile" p WHERE p."userId"=u.id AND p."organizationId"=$1 AND p."clinicId"=$2 AND p.active)
 {TARGET} ORDER BY u.active DESC,u."fullName",u.id"#
    );
    let rows = db
        .query(&sql, &[&a.org, &a.clinic, &a.user, &roles])
        .await?;
    let wide = crate::locations::allowed(&db, &a).await?;
    let clinics = if wide {
        db.query(r#"SELECT id,name FROM "Clinic" WHERE "organizationId"=$1 AND id<>$2 AND active ORDER BY name,id"#,&[&a.org,&a.clinic]).await?
    } else {
        vec![]
    };
    let extra = if wide {
        db.query(r#"SELECT x."userId",c.id,c.name,
        CASE WHEN EXISTS(SELECT FROM "UserRoleAssignment" WHERE "userId"=x."userId")
        THEN ARRAY(SELECT role::text FROM "UserRoleAssignment" WHERE "userId"=x."userId" AND active AND "clinicId"=c.id AND "organizationId"=$1)
        ELSE ARRAY[u.role::text] END,c.active
        FROM "UserClinic" x JOIN "Clinic" c ON c.id=x."clinicId" JOIN "User" u ON u.id=x."userId"
        WHERE c."organizationId"=$1 AND c.id<>$2 AND x."userId"=ANY($3) ORDER BY c.name,c.id"#,
        &[&a.org,&a.clinic,&rows.iter().map(|r|r.get::<_,&str>(0)).collect::<Vec<_>>()]).await?
    } else {
        vec![]
    };
    Ok(views::workspace(
        &a,
        "Tài khoản nhân viên",
        html! {
            (crate::settings::sections("/settings/accounts",crate::locations::allowed(&db,&a).await?))
        div.split{
        section.panel{
        h2{(t("Thêm nhân viên"))}
        form.stack method="post" action="/settings/accounts"{
        label{(t("Họ và tên")) input name="name" minlength="2" maxlength="120" required;}
        label{"Email" input type="email" name="email" maxlength="254" required;}
        b{(t("Vai trò tại chi nhánh"))}(options(&a,&[]))
        button name="action" value="create"{(t("Tạo tài khoản"))}
        }
        }
        section.panel{
        h2{(t("Nhân viên tại ")) (a.clinic_name)}
        @if rows.is_empty(){p{(t("Chưa có tài khoản thuộc phạm vi quản lý."))}}
        @for r in rows{
        @let active=r.get::<_,bool>(3);
        @let current=r.get::<_,Vec<String>>(6);
        article.item{
        @if crate::files::configured() && r.get::<_,Option<Vec<String>>>(8).is_some_and(|p|p[8]=="yes"){
            a href=(format!("/staff-avatars/{}",r.get::<_,&str>(0))) {img class="avatar" loading="lazy" alt=(t("Ảnh đại diện")) width="72" height="72" src=(format!("/staff-avatars/{}?variant=thumbnail",r.get::<_,&str>(0)));}
        }
        b{(r.get::<_,&str>(1))}
        small{(r.get::<_,&str>(2))}
        small{@if !active{(t("Đã khóa"))}@else if r.get::<_,bool>(5){(t("Chờ đặt mật khẩu"))}@else{(t("Đang hoạt động"))}}
        p{(ROLES.iter().filter_map(|(role,_,label)|current.iter().any(|v|v==role).then_some(t(label))).collect::<Vec<_>>().join(" · "))}
        @if active && let Some(p)=r.get::<_,Option<Vec<String>>>(8){
        details{summary{(t("Hồ sơ nhân viên · ")) (p[1])}
        @if crate::files::configured(){
        form.stack method="post" enctype="multipart/form-data" action=(format!("/staff-avatars/{}",r.get::<_,&str>(0))){
            input type="hidden" name="version" value=(p[0]);
            label{(t("Ảnh đại diện · tối đa 5 MiB")) input type="file" name="file" required accept="image/png,image/jpeg,image/webp,image/gif";}
            button{(t("Lưu ảnh đại diện"))}
        }}
        form.stack method="post" action="/settings/accounts"{
        input type="hidden" name="id" value=(r.get::<_,&str>(0));
        input type="hidden" name="version" value=(r.get::<_,&str>(4));
        input type="hidden" name="previous" value=(p[0]);
        label{(t("Họ và tên")) input name="name" minlength="2" maxlength="120" required value=(r.get::<_,&str>(1));}
        label{(t("Điện thoại")) input type="tel" name="phone" maxlength="32" value=(r.get::<_,Option<&str>>(7).unwrap_or("")); }
        label{(t("Mã nhân viên")) input name="code" required maxlength="64" value=(p[1]);}
        label{(t("Chức danh")) input name="title" maxlength="120" value=(p[2]);}
        label{(t("Bộ phận")) input name="department" maxlength="120" value=(p[3]);}
        label{(t("Hợp đồng")) select name="contract" required{
         @for (key,label) in CONTRACTS{option value=(key) selected[p[4]==key]{(t(label))}}
        }}
        label{(t("Ngày vào làm")) input type="date" name="hire" value=(p[5]);}
        label{(t("Ngày sinh")) input type="date" name="birth" value=(p[6]);}
        label{(t("Giới tính")) select name="gender"{
         @for g in GENDERS{option value=(g) selected[p[7]==g]{(if g.is_empty(){t("Chưa cung cấp")}else{t(g)})}}
        }}
        button name="action" value="profile"{(t("Lưu hồ sơ nhân viên"))}
        }}}
        @if active && wide && r.get::<_,Option<Vec<String>>>(8).is_some(){
            @let id=r.get::<_,&str>(0);
            @let version=r.get::<_,&str>(4);
            @let assigned=extra.iter().filter(|x|x.get::<_,&str>(0)==id).collect::<Vec<_>>();
            @if !assigned.is_empty()||!clinics.is_empty(){
                details.note{summary{(t("Quyền tại chi nhánh khác · ")) (assigned.len())}
                small{(t("Hồ sơ nhân sự và lương vẫn ở chi nhánh chính. Thay đổi sẽ đăng xuất nhân viên khỏi mọi phiên."))}
                @for x in &assigned{
                    form.stack.note method="post" action="/settings/accounts"{
                        input type="hidden" name="id" value=(id);
                        input type="hidden" name="version" value=(version);
                        input type="hidden" name="branch" value=(x.get::<_,&str>(1));
                        b{(x.get::<_,&str>(2))}
                        @if x.get::<_,bool>(4){
                            (options(&a,&x.get::<_,Vec<String>>(3)))
                            button name="action" value="branch"{(t("Lưu quyền chi nhánh"))}
                        }@else{small{(t("Chi nhánh đã đóng"))}}
                        button name="action" value="revoke"{(t("Thu hồi quyền tại ")) (x.get::<_,&str>(2))}
                    }
                }
                @let available=clinics.iter().filter(|c|!assigned.iter().any(|x|x.get::<_,&str>(1)==c.get::<_,&str>(0))).collect::<Vec<_>>();
                @if !available.is_empty(){
                    form.stack.note method="post" action="/settings/accounts"{
                        input type="hidden" name="id" value=(id);
                        input type="hidden" name="version" value=(version);
                        label{(t("Chi nhánh bổ sung")) select name="branch" required{
                            option value=""{(t("Chọn chi nhánh"))}
                            @for c in available{option value=(c.get::<_,&str>(0)){(c.get::<_,&str>(1))}}
                        }}
                        (options(&a,&[]))
                        button name="action" value="branch"{(t("Cấp quyền chi nhánh"))}
                    }
                }}
            }
        }
        details{summary{(t("Quản lý tài khoản"))}
        form.stack method="post" action="/settings/accounts"{
        input type="hidden" name="id" value=(r.get::<_,&str>(0));
        input type="hidden" name="version" value=(r.get::<_,&str>(4));
        @if active{
        (options(&a,&current))
        small{(t("Đổi vai trò hoặc khóa tài khoản sẽ kết thúc các phiên đăng nhập."))}
        button name="action" value="roles"{(t("Lưu vai trò"))}
        button name="action" value="issue"{(t("Cấp mã đặt mật khẩu"))}
        button name="action" value="disable"{(t("Khóa tài khoản"))}
        }@else{button name="action" value="enable"{(t("Mở khóa tài khoản"))}}
        }}
        }}
        }}
        },
    ))
}

#[derive(Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Change {
    action: String,
    id: String,
    version: String,
    branch: String,
    email: String,
    name: String,
    previous: String,
    phone: String,
    code: String,
    title: String,
    department: String,
    contract: String,
    hire: String,
    birth: String,
    gender: String,
    manager: String,
    dentist: String,
    hygienist: String,
    front: String,
    billing: String,
}

pub(crate) fn protected(email: &str) -> bool {
    std::env::var("SUPER_ADMIN_EMAILS").map_or(true, |reserved| {
        reserved
            .split(',')
            .any(|r| r.trim().to_lowercase() == email.to_lowercase())
    })
}
pub async fn save(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Change>,
) -> Result<Response> {
    let mut db = pool.get().await?;
    let actor = auth::actor(&db, &headers).await?;
    allowed(&actor)?;
    let tx = db.transaction().await?;
    tx.query_one(
        r#"SELECT id FROM "User" WHERE id=$1 FOR UPDATE"#,
        &[&actor.user],
    )
    .await?;
    let a = auth::actor(&tx, &headers).await?;
    let allowed: Vec<_> = assignable(&a)?;
    let mut roles: Vec<_> = ROLES
        .iter()
        .zip([&f.manager, &f.dentist, &f.hygienist, &f.front, &f.billing])
        .filter_map(|(r, val)| (val == "on").then_some(r.0))
        .collect();
    if f.action == "revoke" {
        roles.clear();
    }
    let create = f.action == "create";
    let branch = matches!(f.action.as_str(), "branch" | "revoke");
    if branch
        && (f.branch.is_empty()
            || f.branch == a.clinic
            || !crate::locations::allowed(tx.client(), &a).await?)
    {
        return Err(Failure::Forbidden);
    }
    if !branch && !f.branch.is_empty() {
        return Err(Failure::Invalid);
    }
    let scope = if branch { &f.branch } else { &a.clinic };
    let assign = create || f.action == "roles" || f.action == "branch";
    let issue = create || f.action == "issue";
    if assign && (roles.is_empty() || roles.iter().any(|r| !allowed.contains(r))) {
        return Err(Failure::Forbidden);
    }
    let id = if create { auth::id()? } else { f.id.clone() };
    if create {
        let name = f.name.trim();
        let email = f.email.trim().to_lowercase();
        if !(2..=120).contains(&name.chars().count())
            || name.chars().any(char::is_control)
            || !auth::valid_email(&email)
        {
            return Err(Failure::Invalid);
        }
        if protected(&email) {
            return Err(Failure::Registration);
        }
        if tx.execute(r#"INSERT INTO "User"(id,"organizationId",email,"fullName","passwordHash",role,"mustChangePassword","updatedAt")
 VALUES($1,$2,$3,$4,$5,$6::text::"UserRole",true,now()) ON CONFLICT DO NOTHING"#,
 &[&id,&a.org,&email,&name,&auth::id()?,&roles[0]]).await?!=1{return Err(Failure::Registration)}
        tx.execute(
            r#"INSERT INTO "UserClinic"("userId","clinicId") VALUES($1,$2)"#,
            &[&id, &a.clinic],
        )
        .await?;
        tx.execute(r#"INSERT INTO "StaffProfile"(id,"organizationId","userId","clinicId","employeeCode","updatedAt")
 VALUES($1,$2,$3,$4,$5,now())"#,&[&auth::id()?,&a.org,&id,&a.clinic,&format!("NV-{}",&id[..12])]).await?;
    } else {
        if branch || assign {
            crate::schedule::lock_resources(&tx, &a.org, "", &id).await?;
        }
        let sql =
            format!(r#"SELECT u.email,u.active,u.xmin::text {TARGET} AND u.id=$5 FOR UPDATE OF u"#);
        let row = tx
            .query_opt(&sql, &[&a.org, &a.clinic, &a.user, &allowed, &id])
            .await?
            .ok_or(Failure::Forbidden)?;
        if protected(row.get(0)) {
            return Err(Failure::Forbidden);
        }
        if row.get::<_, &str>(2) != f.version || row.get::<_, bool>(1) == (f.action == "enable") {
            return Err(Failure::Stale);
        }
        if f.action == "profile" {
            profile(&tx, &a, &f).await?;
            tx.commit().await?;
            return Ok(Redirect::to("/settings/accounts").into_response());
        }
        if branch || assign {
            materialize(&tx, &a, &id).await?;
        }
        if branch {
            membership(&tx, &a, &id, scope, f.action == "revoke").await?;
        }
        if branch || assign {
            check_appointments(&tx, &id, scope, &roles).await?;
        }
        let active = f.action != "disable";
        if !matches!(
            f.action.as_str(),
            "enable" | "disable" | "roles" | "issue" | "branch" | "revoke"
        ) {
            return Err(Failure::Invalid);
        }
        tx.execute(r#"UPDATE "User" SET active=$2,role=coalesce($3::text::"UserRole",role),"updatedAt"=now() WHERE id=$1"#,&[&id,&active,&((assign&&!branch).then(||roles[0]))]).await?;
        if matches!(f.action.as_str(), "enable" | "disable") {
            tx.execute(r#"UPDATE "StaffProfile" SET active=$2,"updatedAt"=now() WHERE "userId"=$1 AND "organizationId"=$3 AND "clinicId"=$4"#,&[&id,&active,&a.org,&a.clinic]).await?;
        }
        if !issue {
            tx.execute(r#"DELETE FROM "Session" WHERE "userId"=$1"#, &[&id])
                .await?;
        }
    }
    if assign {
        tx.execute(r#"UPDATE "UserRoleAssignment" SET active=false,"updatedAt"=now() WHERE "userId"=$1 AND "organizationId"=$2 AND "clinicId"=$3"#,&[&id,&a.org,scope]).await?;
        for role in &roles {
            tx.execute(r#"INSERT INTO "UserRoleAssignment"(id,"organizationId","userId","clinicId","scopeKey",role,"updatedAt")
 VALUES($1,$2,$3,$4,$4,$5::text::"UserRole",now()) ON CONFLICT ("userId",role,"scopeKey") DO UPDATE SET active=true,"updatedAt"=now()"#,&[&auth::id()?,&a.org,&id,scope,role]).await?;
        }
    }
    tx.execute(r#"UPDATE "PasswordResetToken" SET "usedAt"=now() WHERE "userId"=$1 AND "organizationId"=$2 AND "usedAt" IS NULL"#,&[&id,&a.org]).await?;
    let response = if issue {
        let code = Zeroizing::new(auth::id()?);
        tx.execute(r#"INSERT INTO "PasswordResetToken"(id,"organizationId","userId","createdById","tokenHash",purpose,"expiresAt")
 VALUES($1,$2,$3,$4,$5,'STAFF_PASSWORD_SETUP',now()+interval '1 hour')"#,&[&auth::id()?,&a.org,&id,&a.user,&auth::digest(&code)]).await?;
        views::workspace(&a,"Đặt mật khẩu nhân viên",html!{
 section.panel.stack{p{(t("Trao riêng mã này cho nhân viên. Mã chỉ hiển thị một lần, dùng được trong 60 phút."))}
 code.setup{(code.as_str())}
 p{(t("Tại trang đăng nhập, chọn “Đặt mật khẩu bằng mã”."))}
 a href="/settings/accounts"{(t("Trở về danh sách"))}}
 }).into_response()
    } else {
        Redirect::to("/settings/accounts").into_response()
    };
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
 VALUES($1,$2,$3,$4,'User',$5,jsonb_build_object('clinicId',$6::text,'roles',$7::text[]))"#,&[&auth::id()?,&a.org,&a.user,&format!("staff.{}",f.action),&id,scope,&roles]).await?;
    tx.commit().await?;
    Ok(response)
}

async fn materialize(
    tx: &tokio_postgres::Transaction<'_>,
    a: &auth::Actor,
    id: &str,
) -> Result<()> {
    // Materialize inherited roles before the first scoped assignment disables fallback.
    tx.execute(r#"INSERT INTO "UserRoleAssignment"(id,"organizationId","userId","clinicId","scopeKey",role,"updatedAt")
        SELECT $3::text||':'||m."clinicId",$1,u.id,m."clinicId",m."clinicId",u.role,now()
        FROM "User" u JOIN "UserClinic" m ON m."userId"=u.id
        WHERE u.id=$2 AND u."organizationId"=$1 AND NOT EXISTS(SELECT FROM "UserRoleAssignment" WHERE "userId"=$2)"#,
        &[&a.org,&id,&auth::id()?]).await?;
    Ok(())
}

async fn check_appointments(
    tx: &tokio_postgres::Transaction<'_>,
    id: &str,
    clinic: &str,
    roles: &[&str],
) -> Result<()> {
    let provider = roles
        .iter()
        .any(|r| matches!(*r, "DENTIST" | "HYGIENIST" | "CLINIC_MANAGER"));
    if !provider && tx.query_one(r#"SELECT EXISTS(SELECT FROM "Appointment" WHERE "providerId"=$1 AND "clinicId"=$2 AND
        (status IN ('ARRIVED','IN_CHAIR') OR (status IN ('REQUESTED','CONFIRMED') AND "endsAt">now())))"#,&[&id,&clinic]).await?.get::<_,bool>(0){
        return Err(Failure::AssignedProvider)
    }
    Ok(())
}

async fn membership(
    tx: &tokio_postgres::Transaction<'_>,
    a: &auth::Actor,
    id: &str,
    clinic: &str,
    revoke: bool,
) -> Result<()> {
    if tx.query_opt(r#"SELECT id FROM "Clinic" WHERE id=$1 AND "organizationId"=$2 AND (active OR $3)
        AND EXISTS(SELECT FROM "StaffProfile" WHERE "userId"=$4 AND "organizationId"=$2 AND "clinicId"=$5 AND active) FOR SHARE"#,
        &[&clinic,&a.org,&revoke,&id,&a.clinic]).await?.is_none(){return Err(Failure::Forbidden)}
    if revoke {
        if tx
            .execute(
                r#"DELETE FROM "UserClinic" WHERE "userId"=$1 AND "clinicId"=$2"#,
                &[&id, &clinic],
            )
            .await?
            != 1
        {
            return Err(Failure::Stale);
        }
        tx.execute(r#"UPDATE "UserRoleAssignment" SET active=false,"updatedAt"=now() WHERE "userId"=$1 AND "clinicId"=$2 AND "organizationId"=$3"#,&[&id,&clinic,&a.org]).await?;
    } else {
        tx.execute(
            r#"INSERT INTO "UserClinic"("userId","clinicId") VALUES($1,$2) ON CONFLICT DO NOTHING"#,
            &[&id, &clinic],
        )
        .await?;
    }
    Ok(())
}

async fn profile(tx: &tokio_postgres::Transaction<'_>, a: &auth::Actor, f: &Change) -> Result<()> {
    let name = f.name.trim();
    let code = f.code.trim();
    if name.chars().count() < 2
        || [name, &f.department, &f.title]
            .iter()
            .any(|v| v.chars().count() > 120 || v.chars().any(char::is_control))
        || code.is_empty()
        || code.len() > 64
        || !code
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
        || f.phone.len() > 32
        || !f
            .phone
            .chars()
            .all(|c| c.is_ascii_digit() || " +().-".contains(c))
        || !CONTRACTS.iter().any(|(k, _)| *k == f.contract)
        || !GENDERS.contains(&f.gender.as_str())
    {
        return Err(Failure::Invalid);
    }
    if !tx
        .query_one(
            r#"SELECT NOT EXISTS(SELECT FROM unnest(ARRAY[$1::text,$2::text]) d WHERE d<>'' AND
 (d!~'^[0-9]{4}-[0-9]{2}-[0-9]{2}$' OR NOT pg_input_is_valid(d,'date')))
 AND $1<=to_char(now() AT TIME ZONE 'Asia/Ho_Chi_Minh','YYYY-MM-DD') AND ($2='' OR $1<$2)"#,
            &[&f.birth, &f.hire],
        )
        .await?
        .get::<_, bool>(0)
    {
        return Err(Failure::Invalid);
    }
    tx.query_one(
        "SELECT pg_advisory_xact_lock(hashtextextended($1,0))",
        &[&format!("payroll:{}", a.org)],
    )
    .await?;
    let n=tx.execute(r#"UPDATE "StaffProfile" p SET "employeeCode"=$5,title=nullif($6,''),department=nullif($7,''),"contractType"=$8,
 "hireDate"=CASE WHEN coalesce(to_char("hireDate",'YYYY-MM-DD'),'')=$9 THEN "hireDate" ELSE nullif($9,'')::date END,
 "dateOfBirth"=CASE WHEN coalesce(to_char("dateOfBirth",'YYYY-MM-DD'),'')=$10 THEN "dateOfBirth" ELSE nullif($10,'')::date END,
 gender=nullif($11,''),"updatedAt"=clock_timestamp()
 WHERE p."organizationId"=$1 AND p."clinicId"=$2 AND p."userId"=$3 AND p."updatedAt"::text=$4 AND p.active
 AND (p."employeeCode"=$5 OR NOT EXISTS(SELECT FROM "PayrollPolicy" k WHERE k."organizationId"=$1 AND
 (k."staffOverrides" ? p."employeeCode" OR k."staffOverrides" ? $5)))"#,&[&a.org,&a.clinic,&f.id,&f.previous,&code,&f.title.trim(),&f.department.trim(),&f.contract,&f.hire,&f.birth,&f.gender]).await?;
    if n != 1 {
        return Err(Failure::Stale);
    }
    tx.execute(r#"UPDATE "User" SET "fullName"=$2,phone=nullif($3,''),"updatedAt"=clock_timestamp() WHERE id=$1"#,&[&f.id,&name,&f.phone.trim()]).await?;
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
 VALUES($1,$2,$3,'staff.profile','User',$4,jsonb_build_object('clinicId',$5::text))"#,&[&auth::id()?,&a.org,&a.user,&f.id,&a.clinic]).await?;
    Ok(())
}
pub async fn form() -> Markup {
    views::landing(
        "Đặt mật khẩu",
        html! {main.login.panel{
        h1{(t("Đặt mật khẩu"))}
        form.stack method="post" action="/reset-password" {
        label{(t("Mã dùng một lần")) input name="code" autocomplete="one-time-code" maxlength="64" required;}
        @for (key,title) in [("password","Mật khẩu mới (12–128 ký tự)"),("confirmation","Nhập lại mật khẩu")]{
        label{(t(title)) input name=(key) type="password" autocomplete="new-password" minlength="12" maxlength="128" required;}
        }
        button{(t("Lưu mật khẩu"))}
        }
        a href="/login"{(t("Đăng nhập"))}
        (crate::language::switcher())
        }},
    )
}
#[derive(serde::Deserialize)]
pub struct Reset {
    code: String,
    password: String,
    confirmation: String,
}
pub async fn redeem(State(pool): State<Pool>, Form(f): Form<Reset>) -> Result<Redirect> {
    let password = Zeroizing::new(f.password);
    let confirm = Zeroizing::new(f.confirmation);
    let code = Zeroizing::new(f.code);
    if !(12..=128).contains(&password.chars().count())
        || password != confirm
        || code.len() != 64
        || !code.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(Failure::Invalid);
    }
    let key = auth::digest(&code);
    let mut db = pool.get().await?;
    auth::limit(&db, "staff-setup:loopback").await?;
    let row = db
        .query_opt(
            r#"SELECT t."userId",t."organizationId",t.purpose FROM "PasswordResetToken" t
 JOIN "User" u ON t."userId"=u.id AND t."organizationId"=u."organizationId"
 WHERE t."tokenHash"=$1 AND t."usedAt" IS NULL
 AND t."expiresAt">now() AND u.active AND ((t.purpose='STAFF_PASSWORD_SETUP' AND u.role NOT IN ('OWNER','AREA_MANAGER','PATIENT')) OR (t.purpose='OWNER_INITIAL' AND u.role='OWNER' AND u."mustChangePassword" AND u."passwordChangedAt" IS NULL))"#,
            &[&key],
        )
        .await?
        .ok_or(Failure::Forbidden)?;
    let user: &str = row.get(0);
    let org: &str = row.get(1);
    let purpose: &str = row.get(2);
    let hash = Zeroizing::new(auth::hash_password(password).await?);
    let tx = db.transaction().await?;
    tx.query_opt(r#"SELECT id FROM "User" WHERE id=$1 AND "organizationId"=$2 AND active AND (($3='STAFF_PASSWORD_SETUP' AND role NOT IN ('OWNER','AREA_MANAGER','PATIENT')) OR ($3='OWNER_INITIAL' AND role='OWNER' AND "mustChangePassword" AND "passwordChangedAt" IS NULL)) FOR UPDATE"#,&[&user,&org,&purpose]).await?.ok_or(Failure::Forbidden)?;
    if tx
        .execute(
            r#"UPDATE "PasswordResetToken" SET "usedAt"=clock_timestamp()
 WHERE "tokenHash"=$1 AND "userId"=$2 AND "organizationId"=$3 AND purpose=$4
 AND "usedAt" IS NULL AND "expiresAt">clock_timestamp()"#,
            &[&key, &user, &org, &purpose],
        )
        .await?
        != 1
    {
        return Err(Failure::Forbidden);
    }
    tx.execute(
        r#"UPDATE "PasswordResetToken" SET "usedAt"=now() WHERE "userId"=$1 AND "usedAt" IS NULL"#,
        &[&user],
    )
    .await?;
    tx.execute(r#"UPDATE "User" SET "passwordHash"=$2,"mustChangePassword"=false,"passwordChangedAt"=clock_timestamp(),"updatedAt"=now() WHERE id=$1"#,&[&user,&*hash]).await?;
    tx.execute(r#"DELETE FROM "Session" WHERE "userId"=$1"#, &[&user])
        .await?;
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId") VALUES($1,$2,$3,'staff.password_set','User',$3)"#,&[&auth::id()?,&org,&user]).await?;
    tx.commit().await?;
    Ok(Redirect::to("/login"))
}
