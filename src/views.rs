use crate::icons::icon;
use crate::language::text as t;
use crate::{Markup, auth::Actor, html};
use maud::DOCTYPE;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use std::sync::LazyLock;

pub const WORKSPACE_CSS: &str = concat!(include_str!("app.css"), "\n", include_str!("record.css"));
static VERSION: LazyLock<String> = LazyLock::new(|| {
    let mut hash = Sha256::new();
    for bytes in [
        WORKSPACE_CSS.as_bytes(),
        include_bytes!("menu.js"),
        include_bytes!("files/model.js"),
    ]
    .into_iter()
    .chain(crate::teeth::illustrations().map(|(_, bytes)| bytes))
    {
        hash.update(Sha256::digest(bytes));
    }
    format!("v={}", hex::encode(hash.finalize()))
});
pub fn asset(path: &str) -> String {
    format!("{path}?{}", *VERSION)
}
pub async fn font(
    axum::extract::Path(file): axum::extract::Path<String>,
) -> impl axum::response::IntoResponse {
    let bytes: &'static [u8] = match file.as_str() {
        "be-vietnam-pro-400.woff2" => include_bytes!("fonts/be-vietnam-pro-400.woff2"),
        "be-vietnam-pro-500.woff2" => include_bytes!("fonts/be-vietnam-pro-500.woff2"),
        "be-vietnam-pro-600.woff2" => include_bytes!("fonts/be-vietnam-pro-600.woff2"),
        "be-vietnam-pro-700.woff2" => include_bytes!("fonts/be-vietnam-pro-700.woff2"),
        "noto-serif-400.woff2" => include_bytes!("fonts/noto-serif-400.woff2"),
        _ => return Err(axum::http::StatusCode::NOT_FOUND),
    };
    Ok(([("content-type", "font/woff2")], bytes))
}
pub fn versioned(uri: &axum::http::Uri) -> bool {
    if uri.path().starts_with("/fonts/v1/") {
        return uri.query().is_none();
    }
    (matches!(uri.path(), "/app.css" | "/menu.js" | "/model.js")
        || uri.path().starts_with("/teeth/"))
        && uri.query() == Some(VERSION.as_str())
}
// Browsers normalize CRLF before verifying inline stylesheet hashes.
static CSS: LazyLock<String> = LazyLock::new(|| include_str!("app.css").replace("\r\n", "\n"));
pub static LANDING_POLICY: LazyLock<String> = LazyLock::new(|| {
    format!(
        "default-src 'none'; img-src 'self'; font-src 'self'; style-src 'sha256-{}'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'",
        STANDARD.encode(Sha256::digest(CSS.as_bytes()))
    )
});

pub fn landing(title: &str, body: Markup) -> Markup {
    document(title, body, true)
}
pub fn page(title: &str, body: Markup) -> Markup {
    document(title, body, false)
}
fn document(title: &str, body: Markup, inline: bool) -> Markup {
    html! {(DOCTYPE) html lang=(crate::language::code()){
    head{meta charset="utf-8"; meta name="viewport" content="width=device-width,initial-scale=1";
    title{(t(title))" · Codexdentist"} @if inline {style{(maud::PreEscaped(CSS.as_str()))}}@else{link rel="stylesheet" href=(asset("/app.css"));}}
    body{(body)}
    }}
}
pub fn metrics(values: [(&str, i64); 4]) -> Markup {
    html! {dl.metrics{
        @for (label,value) in values {div{dt{(t(label))}dd{(value)}}}
    }}
}

pub fn workspace(a: &Actor, title: &str, body: Markup) -> Markup {
    page(
        title,
        html! {
        header.sidebar{nav aria-label=(t("Điều hướng phòng khám")){
            a.brand href="/patients"{(crate::icons::brand()) "Codexdentist"}
            input id="navigation" type="checkbox" aria-label=(t("Hiện hoặc ẩn danh mục"));
            label for="navigation"{(icon("menu")) span{(t("Danh mục"))}}
            div.links{
                div.menu-search{(icon("search")) input id="menu-search" type="search" placeholder=(t("Tìm công việc…")) aria-label=(t("Tìm trong menu")) autocomplete="off";}
                small id="menu-empty" role="status" hidden{(t("Không tìm thấy mục phù hợp."))}
                script defer src=(asset("/menu.js")){}
                @for (group,items) in [
                    ("Ngày làm việc",&[("Hôm nay","/dashboard",a.manages()),("Lịch hẹn","/schedule",a.schedule()),(crate::staff::PERSONAL,"/employee-app",true)][..]),
                    ("Hành trình chăm sóc",&[("Hồ sơ bệnh nhân","/patients",true),("Hành trình điều trị","/journey",true),(crate::lab::TITLE,"/lab",a.schedule()),("Thanh toán","/billing",a.billing()),(crate::crm::TITLE,"/crm",a.schedule()),(crate::pharmacy::TITLE,"/pharmacy",a.clinical()),(crate::forms::TITLE,"/forms",a.schedule())][..]),
                    ("Vận hành phòng khám",&[(crate::services::TITLE,"/services",crate::services::allowed(a)),("Vật tư và thiết bị","/inventory",crate::inventory::allowed(a)),(crate::sterilization::TITLE,"/sterilization",a.schedule()),(crate::accounting::TITLE,"/accounting",a.manages()),("Báo cáo","/reports",a.manages()),("Cài đặt","/settings",a.manages()), ][..]),
                    ("Cùng đội ngũ",&[(crate::staff::TEAM,"/staff",a.manages()),(crate::learning::TITLE,"/learning",true),(crate::community::TITLE,"/community",true),("Công việc","/tasks",crate::tasks::allowed(a)),("Thông báo","/notifications",true),("Đổi chi nhánh","/clinics",true)][..])
                ]{
                    @if items.iter().any(|i|i.2){
                        small{(t(group))}
                        @for &(label,url,allowed) in items{
                            @if allowed{a href=(url) aria-current=[(crate::language::current_section(url)).then_some("page")]{(icon(url))(t(label))}}
                        }
                    }
                }
            }
        }}
        main{
            div.utility{
                small{(a.clinic_name)}
                div.tools{
                    (crate::language::switcher())
                    @if crate::tasks::allowed(a){a href="/tasks" title=(t("Công việc")) aria-label=(t("Công việc")){(icon("/tasks"))}}
                    a href="/notifications" title=(t("Thông báo")) aria-label=(t("Thông báo")){(icon("/notifications"))}
                    details.account{
                        summary aria-label=(t("Tài khoản của tôi")){(icon("/employee-app")) span{(a.display_name)} (icon("down"))}
                        div{
                            strong{(a.display_name)}
                            small{(a.clinic_name)}
                            a href="/clinics"{(icon("/clinics"))(t("Đổi chi nhánh"))}
                            form method="post" action="/logout"{button{(icon("logout"))(t("Đăng xuất"))}}
                        }
                    }
                }
            }
            h1{(t(title))} (body)
        }
        },
    )
}
