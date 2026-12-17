use crate::{Failure, Form, HeaderMap, Markup, Pool, Redirect, Result, State, auth, html, views};
pub(crate) fn sections(active: &str, locations: bool) -> Markup {
    html! {div.workspace-tabs{
        @for (path,label) in [("/settings","Cài đặt"),("/settings/locations","Chuỗi và chi nhánh"),("/settings/commissions","Hoa hồng nguồn khách"),("/settings/accounts","Tài khoản nhân viên")]{
            @if locations||path!="/settings/locations"{
                a.workspace-tab href=(path) aria-current=[(path==active).then_some("page")]{(crate::language::text(label))}
            }
        }
    }}
}

fn writable(a: &auth::Actor) -> bool {
    a.roles
        .iter()
        .any(|r| matches!(r.as_str(), "OWNER" | "AREA_MANAGER"))
}

pub async fn index(State(pool): State<Pool>, headers: HeaderMap) -> Result<Markup> {
    let db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.manages() {
        return Err(Failure::Forbidden);
    }
    let clinic=db.query_one(r#"SELECT name,city,address,coalesce(phone,''),xmin::text FROM "Clinic" WHERE id=$1 AND "organizationId"=$2"#,&[&a.clinic,&a.org]).await?;
    let chairs=db.query(r#"SELECT id,name,coalesce(specialty,''),active,"operationalStatus",xmin::text FROM "Chair" WHERE "clinicId"=$1 ORDER BY active DESC,name"#,&[&a.clinic]).await?;
    let edit = writable(&a);
    Ok(views::workspace(
        &a,
        "Cài đặt",
        html! {
            (views::metrics([
                ("Ghế điều trị",chairs.len() as i64),
                ("Đang hoạt động",chairs.iter().filter(|r|r.get::<_,bool>(3)).count() as i64),
                ("Sẵn sàng",chairs.iter().filter(|r|r.get::<_,bool>(3)&&r.get::<_,&str>(4)=="READY").count() as i64),
                ("Tạm ngừng",chairs.iter().filter(|r|!r.get::<_,bool>(3)).count() as i64)
            ]))
            @if platform(&db,&a).await?{
             details.panel{summary{"Tạo tổ chức"}
              form.stack method="post" action="/settings/organizations"{
               label{"Tên phòng khám" input name="clinic" minlength="2" maxlength="150" required;}
               label{"Mã tổ chức" input name="slug" placeholder="phong-kham" minlength="3" maxlength="63" required;}
               label{"Tỉnh, thành phố" input name="city" minlength="2" maxlength="150" required;}
               label{"Tên chủ phòng khám" input name="owner" minlength="2" maxlength="150" required;}
               label{"Email chủ phòng khám" input type="email" name="email" maxlength="254" required;}
               button{"Tạo và cấp mã thiết lập"}
              }
             }
            }
            (sections("/settings",crate::locations::allowed(&db,&a).await?))
            div.split{
                section.panel{
                    h2{"Chi nhánh"}
                    form.stack method="post" action="/settings"{
                        input type="hidden" name="id" value=(a.clinic);
                        input type="hidden" name="version" value=(clinic.get::<_,&str>(4));
                        @for (i,label,key,limit) in [(0,"Tên chi nhánh","name",150),(1,"Tỉnh, thành phố","city",120),(2,"Địa chỉ","address",300),(3,"Điện thoại","phone",32)]{
                            label{(label) input name=(key) maxlength=(limit) value=(clinic.get::<_,&str>(i)) required[i!=3] readonly[!edit];}
                        }
                        @if edit{button name="op" value="clinic"{"Lưu chi nhánh"}}
                    }
                }
                section.panel{
                    h2{"Ghế điều trị"}
                    @if edit{details.note{summary{"Thêm ghế"}form.stack method="post" action="/settings"{
                        input type="hidden" name="id" value=(auth::id()?);
                        label{"Tên ghế" input name="name" required maxlength="150";}
                        label{"Chuyên khoa" input name="specialty" maxlength="120";}
                        button name="op" value="add"{"Thêm ghế"}
                    }}}
                    @for r in chairs{
                        @let active=r.get::<_,bool>(3);
                        @let ready=r.get::<_,&str>(4)=="READY";
                        details.note{
                            summary{(r.get::<_,&str>(1)) " · " (if !active{"Tạm ngừng"}else if ready{"Sẵn sàng"}else{"Đang bận"})}
                            @if edit{
                                form.stack method="post" action="/settings"{
                                    input type="hidden" name="id" value=(r.get::<_,&str>(0));
                                    input type="hidden" name="version" value=(r.get::<_,&str>(5));
                                    label{"Tên ghế" input name="name" required maxlength="150" value=(r.get::<_,&str>(1));}
                                    label{"Chuyên khoa" input name="specialty" maxlength="120" value=(r.get::<_,&str>(2));}
                                    button name="op" value="rename"{"Cập nhật"}
                                    @if active && ready{button name="op" value="disable"{"Tạm ngừng sử dụng"}}
                                    @if !active{button name="op" value="enable"{"Kích hoạt"}}
                                }
                            }@else{p{(r.get::<_,&str>(2))}}
                        }
                    }
                }
            }
        },
    ))
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Op {
    Clinic,
    Add,
    Rename,
    Enable,
    Disable,
}
#[derive(serde::Deserialize)]
pub struct Change {
    op: Op,
    id: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    city: String,
    #[serde(default)]
    address: String,
    #[serde(default)]
    phone: String,
    #[serde(default)]
    specialty: String,
}
pub async fn save(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Change>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !writable(&a) {
        return Err(Failure::Forbidden);
    }
    let name = f.name.trim();
    if matches!(f.op, Op::Clinic | Op::Add | Op::Rename) && name.is_empty()
        || name.chars().count() > 150
        || f.specialty.chars().count() > 120
        || f.address.chars().count() > 300
        || f.city.chars().count() > 120
        || f.phone.len() > 32
    {
        return Err(Failure::Invalid);
    }
    let tx = db.transaction().await?;
    let (count,action,kind)=match f.op{
        Op::Clinic=>{
            if f.id!=a.clinic{return Err(Failure::Forbidden)}
            if f.address.trim().is_empty()||f.city.trim().is_empty(){return Err(Failure::Invalid)}
            (tx.execute(r#"UPDATE "Clinic" SET name=$4,city=$5,address=$6,phone=nullif($7,''),"updatedAt"=now()
            WHERE id=$1 AND "organizationId"=$2 AND xmin::text=$3 AND active"#,&[&a.clinic,&a.org,&f.version,&name,&f.city.trim(),&f.address.trim(),&f.phone.trim()]).await?,"clinic.updated","Clinic")
        }
        Op::Add=>{
            if f.id.len()!=64||!f.id.bytes().all(|c|c.is_ascii_hexdigit()){return Err(Failure::Invalid)}
            (tx.execute(r#"INSERT INTO "Chair"(id,"clinicId",name,specialty) VALUES($1,$2,$3,nullif($4,'')) ON CONFLICT DO NOTHING"#,&[&f.id,&a.clinic,&name,&f.specialty.trim()]).await?,"chair.created","Chair")
        }
        Op::Rename=>(tx.execute(r#"UPDATE "Chair" SET name=$4,specialty=nullif($5,'') WHERE id=$1 AND "clinicId"=$2 AND xmin::text=$3"#,
            &[&f.id,&a.clinic,&f.version,&name,&f.specialty.trim()]).await.map_err(|e|if e.code()==Some(&tokio_postgres::error::SqlState::UNIQUE_VIOLATION){Failure::Stale}else{e.into()})?,"chair.updated","Chair"),
        Op::Enable|Op::Disable=>{
            let enable=matches!(f.op,Op::Enable);
            crate::schedule::lock_resources(&tx,&a.org,&f.id,"").await?;
            (tx.execute(r#"UPDATE "Chair" SET active=$4,"operationalStatus"='READY',"operationalStatusUpdatedAt"=now()
            WHERE id=$1 AND "clinicId"=$2 AND xmin::text=$3 AND active<>$4 AND ($4 OR ("operationalStatus"='READY' AND NOT EXISTS(
            SELECT FROM "Appointment" WHERE "chairId"=$1 AND "clinicId"=$2 AND (status IN ('ARRIVED','IN_CHAIR') OR (status IN ('REQUESTED','CONFIRMED') AND "endsAt">now())))))"#,&[&f.id,&a.clinic,&f.version,&enable]).await?,
            if enable{"chair.activated"}else{"chair.deactivated"},"Chair")
        }
    };
    if count != 1 {
        return Err(Failure::Stale);
    }
    tx.execute(
        r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId")
    VALUES($1,$2,$3,$4,$5,$6)"#,
        &[&auth::id()?, &a.org, &a.user, &action, &kind, &f.id],
    )
    .await?;
    tx.commit().await?;
    Ok(Redirect::to("/settings"))
}

async fn platform(db: &tokio_postgres::Client, a: &auth::Actor) -> Result<bool> {
    if !a.roles.iter().any(|r| r == "OWNER") {
        return Ok(false);
    }
    let row=db.query_opt(r#"SELECT email FROM "User" WHERE id=$1 AND "organizationId"=$2 AND active AND role='OWNER'"#,&[&a.user,&a.org]).await?;
    Ok(row.is_some_and(|r| {
        std::env::var("SUPER_ADMIN_EMAILS").is_ok_and(|list| {
            list.split(',')
                .any(|s| !s.trim().is_empty() && s.trim().eq_ignore_ascii_case(r.get(0)))
        })
    }))
}
#[derive(serde::Deserialize)]
pub struct Organization {
    clinic: String,
    slug: String,
    city: String,
    owner: String,
    email: String,
}

pub async fn provision(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Organization>,
) -> Result<Markup> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !platform(&db, &a).await? {
        return Err(Failure::Forbidden);
    }
    let (clinic, city, owner, email, slug) = (
        f.clinic.trim(),
        f.city.trim(),
        f.owner.trim(),
        f.email.trim().to_lowercase(),
        f.slug.trim().to_ascii_lowercase(),
    );
    if [clinic, city, owner]
        .iter()
        .any(|v| !(2..=150).contains(&v.chars().count()) || v.chars().any(char::is_control))
        || !auth::valid_email(&email)
        || crate::accounts::protected(&email)
        || !(3..=63).contains(&slug.len())
        || slug
            .split('-')
            .any(|s| s.is_empty() || !s.bytes().all(|b| b.is_ascii_alphanumeric()))
    {
        return Err(Failure::Invalid);
    }
    let (org, user, code) = (
        auth::id()?,
        auth::id()?,
        zeroize::Zeroizing::new(auth::id()?),
    );
    let hash = auth::hash_password(zeroize::Zeroizing::new(auth::id()?)).await?;
    let active = auth::actor(&db, &headers).await?;
    if active.user != a.user || !platform(&db, &active).await? {
        return Err(Failure::Forbidden);
    }
    let tx = db.transaction().await?;
    tx.query_opt(r#"SELECT id FROM "User" WHERE id=$1 AND active AND role='OWNER' AND "organizationId"=$2 FOR SHARE"#,&[&a.user,&a.org]).await?.ok_or(Failure::Forbidden)?;
    if tx.execute(r#"INSERT INTO "Organization"(id,name,"legalName",slug,"updatedAt") VALUES($1,$2,$2,$3,now()) ON CONFLICT DO NOTHING"#,&[&org,&clinic,&slug]).await?!=1{return Err(Failure::Stale)}
    if tx.execute(r#"INSERT INTO "User"(id,"organizationId",email,"fullName","passwordHash",role,"mustChangePassword","updatedAt") VALUES($1,$2,$3,$4,$5,'OWNER',true,now()) ON CONFLICT DO NOTHING"#,&[&user,&org,&email,&owner,&hash]).await?!=1{return Err(Failure::Stale)}
    crate::signup::initialize(&tx, &org, &user, clinic, city).await?;
    tx.execute(r#"INSERT INTO "ServiceCategory"(id,"organizationId",code,name,"updatedAt") VALUES($1,$2,'GENERAL','Tổng quát',now())"#,&[&auth::id()?,&org]).await?;
    tx.execute(r#"INSERT INTO "PasswordResetToken"(id,"organizationId","userId","tokenHash",purpose,"expiresAt") VALUES($1,$2,$3,$4,'OWNER_INITIAL',now()+interval '1 hour')"#,&[&auth::id()?,&org,&user,&auth::digest(&code)]).await?;
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId") VALUES($1,$2,$3,'organization.created','Organization',$4)"#,&[&auth::id()?,&a.org,&a.user,&org]).await?;
    tx.commit().await?;
    Ok(views::workspace(
        &a,
        "Cài đặt",
        html! {section.panel{h2{(clinic)}p{"Gửi riêng mã này cho chủ phòng khám. Mã chỉ dùng một lần và hết hạn sau một giờ."}code.setup{(code.as_str())}p{a href="/reset-password"{"Đặt mật khẩu bằng mã"}}}},
    ))
}
