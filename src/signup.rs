use crate::language::text as t;
use crate::{
    Failure, Form, IntoResponse, Markup, Pool, Redirect, Response, Result, State, auth, html, views,
};
use std::env;
use zeroize::Zeroizing;

pub fn enabled() -> bool {
    env::var("CD_TRIAL_PASSWORD").is_ok_and(|s| !s.is_empty())
        && env::var("SUPER_ADMIN_EMAILS").is_ok()
}
fn nav() -> Markup {
    html! {
        header{nav{(crate::language::switcher())
            a.brand href="/"{"Codexdentist"}
            a href="/features"{(t("Tính năng"))}
            a href="/login"{(t("Đăng nhập"))}
            @if enabled(){a href="/signup"{(t("Dùng thử 30 ngày"))}}
        }}
    }
}
pub async fn home() -> Markup {
    views::landing(
        "Codexdentist",
        html! {(nav())
            main{
                section.panel.stack{
                    small{(t("Quản lý phòng khám nha khoa"))}
                    h1{(t("Từ lịch hẹn đến lần tái khám"))}
                    p{(t("Tra cứu hồ sơ, theo dõi điều trị và đối chiếu các khoản đã thu trong cùng một ứng dụng."))}
                    div.search{
                        form action="/login"{button{(t("Đăng nhập phòng khám"))}}
                        a href="/features"{(t("Khám phá tính năng"))}
                    }
                }
            }
        },
    )
}
pub async fn features() -> Markup {
    views::landing(
        "Tính năng",
        html! {(nav())
            main{
                h1{(t("Công việc tại phòng khám"))}
                div.split{
                    @for (title,text) in [
                        ("Lịch hẹn và tiếp đón","Sắp xếp lịch cho bác sĩ và ghế, xác nhận khách đến và theo dõi từng lần khám."),
                        ("Hồ sơ và điều trị","Xem sơ đồ răng, ghi nhận diễn biến, theo dõi dịch vụ và lập đơn thuốc."),
                        ("Thanh toán","Đối chiếu số còn phải thu, số dư trả trước, phiếu thu và các kỳ thanh toán."),
                        ("Vận hành","Kiểm tra tồn kho theo lô, chu trình vô trùng, ca trực và sổ thu chi.")
                    ]{section.panel{h2{(t(title))}p{(t(text))}}}
                }
            }
        },
    )
}
pub async fn form() -> Markup {
    views::landing(
        "Đăng ký dùng thử",
        html! {(nav())
            main.login.panel{
                h1{(t("Dùng thử 30 ngày"))}
                @if enabled(){
                    p{(t("Tạo phòng khám riêng cho nhóm của bạn. Bản thử chỉ dùng dữ liệu giả lập."))}
                    form.stack method="post" action="/signup"{
                        @for (name,label) in [("clinic","Tên phòng khám"),("city","Tỉnh hoặc thành phố"),("owner","Họ tên chủ phòng khám")]{
                            label{(t(label)) input name=(name) minlength="2" maxlength="150" required;}
                        }
                        label{"Email" input type="email" name="email" autocomplete="username" maxlength="254" required;}
                        @for (name,label) in [("password","Mật khẩu từ 12 ký tự"),("confirmation","Nhập lại mật khẩu")]{
                            label{(t(label)) input type="password" name=(name) autocomplete="new-password" minlength="12" maxlength="128" required;}
                        }
                        button{(t("Tạo phòng khám"))}
                    }
                }@else{p{(t("Đăng ký dùng thử đang đóng."))}a href="/login"{(t("Đăng nhập tài khoản có sẵn"))}}
            }
        },
    )
}

#[derive(serde::Deserialize, Default)]
#[serde(default)]
pub struct Trial {
    clinic: String,
    owner: String,
    city: String,
    email: String,
    password: String,
    confirmation: String,
}

pub async fn create(State(pool): State<Pool>, Form(input): Form<Trial>) -> Result<Response> {
    let password = Zeroizing::new(input.password);
    let confirmation = Zeroizing::new(input.confirmation);
    if !enabled() {
        return Err(Failure::Forbidden);
    }
    let email = input.email.trim().to_lowercase();
    let clinic = input.clinic.trim();
    let city = input.city.trim();
    let owner = input.owner.trim();
    if [clinic, city, owner]
        .iter()
        .any(|s| !(2..=150).contains(&s.chars().count()) || s.chars().any(char::is_control))
        || !auth::valid_email(&email)
        || !(12..=128).contains(&password.chars().count())
        || password != confirmation
    {
        return Err(Failure::Invalid);
    }
    {
        let db = pool.get().await?;
        auth::limit(&db, "signup:loopback").await?;
    }
    if env::var("SUPER_ADMIN_EMAILS")
        .map_err(|_| Failure::Forbidden)?
        .split(',')
        .any(|e| e.trim().to_lowercase() == email)
    {
        return Err(Failure::Registration);
    }
    let hash = Zeroizing::new(auth::hash_password(confirmation).await?);
    let trial =
        crate::connection_pool("cd_trial", "CD_TRIAL_PASSWORD").map_err(|_| Failure::Database)?;
    let mut db = trial.get().await?;
    let tx = db.transaction().await?;
    let (org, user) = (auth::id()?, auth::id()?);
    let slug = format!("clinic-{}", &org[..16]);
    tx.execute(r#"INSERT INTO "Organization"(id,name,slug,"trialEndsAt","updatedAt") VALUES($1,$2,$3,now()+interval '30 days',now())"#,
        &[&org,&clinic,&slug]).await?;
    if tx.execute(r#"INSERT INTO "User"(id,"organizationId",email,"fullName","passwordHash",role,"updatedAt")
        VALUES($1,$2,$3,$4,$5,'OWNER',now()) ON CONFLICT DO NOTHING"#,&[&user,&org,&email,&owner,&*hash]).await?!=1{return Err(Failure::Registration)}
    initialize(&tx, &org, &user, clinic, city).await?;
    tx.execute(include_str!("trial_pharmacy.sql"), &[&org, &user])
        .await?;
    tx.execute(include_str!("trial_services.sql"), &[&org])
        .await?;
    tx.execute(include_str!("trial_defaults.sql"), &[&org, &user])
        .await?;
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
        VALUES($1,$2,$3,'trial.workspace_created','Organization',$2,jsonb_build_object('expiresAt',now()+interval '30 days','source','public-trial'))"#,
        &[&auth::id()?,&org,&user]).await?;
    tx.commit().await?;
    let login = auth::Credentials {
        email,
        password: password.to_string(),
        clinic: String::new(),
    };
    match auth::login(State(pool), Form(login)).await {
        Ok(response) => Ok(response),
        Err(_) => Ok(Redirect::to("/login").into_response()),
    }
}

pub(crate) async fn initialize(
    tx: &tokio_postgres::Transaction<'_>,
    org: &str,
    user: &str,
    clinic: &str,
    city: &str,
) -> Result<()> {
    let (chain, site) = (auth::id()?, auth::id()?);
    tx.execute(r#"INSERT INTO "Chain"(id,"organizationId",name,"brandName","ownerId","updatedAt") VALUES($1,$2,$3,$3,$4,now())"#,
        &[&chain,&org,&clinic,&user]).await?;
    tx.execute(
        r#"INSERT INTO "Clinic"(id,"organizationId","chainId",name,city,address,"updatedAt")
        VALUES($1,$2,$3,$4,$5,'Chưa cập nhật',now())"#,
        &[&site, &org, &chain, &clinic, &city],
    )
    .await?;
    tx.execute(
        r#"INSERT INTO "UserClinic"("userId","clinicId") VALUES($1,$2)"#,
        &[&user, &site],
    )
    .await?;
    tx.execute(r#"INSERT INTO "UserRoleAssignment"(id,"organizationId","userId",role,"updatedAt") VALUES($1,$2,$3,'OWNER',now())"#,
        &[&auth::id()?,&org,&user]).await?;
    tx.execute(r#"INSERT INTO "Chair"(id,"clinicId",name,specialty) VALUES($1,$3,'Ghế 01','Tổng quát'),($2,$3,'Ghế 02','Phẫu thuật')"#,
        &[&auth::id()?,&auth::id()?,&site]).await?;
    tx.execute(include_str!("categories.sql"), &[&org]).await?;
    Ok(())
}
