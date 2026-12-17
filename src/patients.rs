use crate::language::text as t;
use crate::{Failure, HeaderMap, Markup, Pool, Result, State, auth, html, views};
use axum::extract::Query;
use tokio_postgres::{Row, types::Type};
pub(crate) const DIRECTORY_TYPES: [Type; 6] = [
    Type::TEXT,
    Type::TEXT,
    Type::TEXT,
    Type::INT8,
    Type::BOOL,
    Type::TEXT,
];

#[derive(serde::Deserialize, Default)]
#[serde(default)]
pub struct Filter {
    pub(crate) q: String,
    pub(crate) invoice: String,
    pub(crate) invoices: u32,
    pub(crate) services: u32,
    pub(crate) receipts: u32,
    page: u32,
    #[serde(alias = "patientId")]
    id: String,
}

pub(crate) fn code(id: &str) -> String {
    let digits: String = id.chars().filter(char::is_ascii_digit).collect();
    let n = if digits.is_empty() {
        id.encode_utf16()
            .fold(0u32, |x, c| (31 * x + u32::from(c)) % 999999)
            + 1
    } else {
        digits[digits.len().saturating_sub(6)..]
            .parse()
            .unwrap_or_default()
    };
    format!("PT{n:06}")
}
pub(crate) fn money(n: i64) -> String {
    let s = n.unsigned_abs().to_string();
    let mut result = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            result.push('.')
        }
        result.push(c);
    }
    format!("{}{result} ₫", if n < 0 { "-" } else { "" })
}
fn amount(r: &Row) -> Markup {
    html! {@if let Some(due)=r.get::<_,Option<i64>>("due"){
    span.amount{(t("Còn phải thu ")) strong{(crate::billing::exact(due))}}
    }}
}
pub(crate) async fn patient_due(
    db: &deadpool_postgres::Client,
    actor: &auth::Actor,
    id: &str,
) -> Result<Option<i64>> {
    if !actor.billing() {
        return Ok(None);
    }
    let statement = db
        .prepare_typed_cached(include_str!("patients.sql"), &DIRECTORY_TYPES)
        .await?;
    let rows = db
        .query(
            &statement,
            &[&actor.org, &actor.clinic, &id, &0_i64, &true, &id],
        )
        .await?;
    let row = rows
        .iter()
        .find(|row| row.get::<_, &str>("id") == id)
        .ok_or(Failure::Forbidden)?;
    Ok(row.get("due"))
}

pub async fn index(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Query(f): Query<Filter>,
) -> Result<Markup> {
    list(pool, headers, f, false).await
}
pub async fn billing(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Query(f): Query<Filter>,
) -> Result<Markup> {
    list(pool, headers, f, true).await
}
async fn list(pool: Pool, headers: HeaderMap, f: Filter, billing: bool) -> Result<Markup> {
    let db = pool.get().await?;
    let actor = auth::actor(&db, &headers).await?;
    if billing && !actor.billing() {
        return Err(Failure::Forbidden);
    }
    if f.invoice.len() > 256
        || (!f.invoice.is_empty() && (!billing || f.id.is_empty() || f.invoices != 0))
        || f.id.len() > 256
        || f.q.len() > 160
        || f.page > 20000
    {
        return Err(Failure::Invalid);
    }
    let statement = db
        .prepare_typed_cached(include_str!("patients.sql"), &DIRECTORY_TYPES)
        .await?;
    let rows = crate::timed_read(
        "patient_directory",
        db.query(
            &statement,
            &[
                &actor.org,
                &actor.clinic,
                &f.q.trim(),
                &(i64::from(f.page) * 50),
                &actor.billing(),
                &f.id,
            ],
        ),
    )
    .await?;
    let current = rows
        .first()
        .map_or(i64::from(f.page), |r| r.get::<_, i64>("current_page"));
    let page = &rows[..rows.len().min(50)];
    let selected = if f.id.is_empty() {
        page.first()
    } else {
        Some(
            page.iter()
                .find(|r| r.get::<_, &str>("id") == f.id)
                .ok_or(Failure::Forbidden)?,
        )
    };
    let panel = match selected {
        Some(row) if billing => crate::billing::panel(&db, row.get("id"), &actor, &f).await?,
        Some(row) if !billing && actor.schedule() => {
            let (consent, editor) = tokio::try_join!(
                crate::consent::panel(&db, row.get("id"), &actor),
                crate::intake::editor(&db, row.get("id"), &actor)
            )?;
            html! {(consent)(editor)}
        }
        _ => html! {},
    };
    let title = if billing {
        "Thanh toán"
    } else {
        "Hồ sơ bệnh nhân"
    };
    let path = if billing { "/billing" } else { "/patients" };
    let body = html! {
     @if !billing && actor.intake(){(crate::intake::form())}
     form.search method="get" action=(path){
     input type="search" aria-label=(t("Tìm bệnh nhân")) name="q" value=(f.q) placeholder=(t("Tên hoặc số điện thoại"));
     button{(t("Tìm kiếm"))} @if !f.q.is_empty(){a href=(path){(t("Xóa lọc"))}}
     }
     @if billing{div.pager{a href="/billing/invoices"{(t("Danh sách hóa đơn chi nhánh"))}a href="/billing/export" download{(t("Xuất hóa đơn chi nhánh (CSV)"))}}}
     @if let Some(record)=selected{
     div.split.directory{
     section.panel.list{h2{(crate::icons::icon("/staff"))(t("Danh sách bệnh nhân")) span{(page.len()) @if rows.len()>50{"+"}}}
     form method="get" action=(path){
     input type="hidden" name="q" value=(f.q);input type="hidden" name="page" value=(current);
     @for row in page{
     @let id=row.get::<_,&str>("id");
     button.item type="submit" name="id" value=(id) aria-pressed=(id==record.get::<_,&str>("id")){
     b{(row.get::<_,&str>("fullName"))}
     small{(code(id)) " · " (row.get::<_,&str>("phone")) " · " (row.get::<_,&str>("city"))}
     @if !billing{small{(row.get::<_,Option<&str>>("upcoming").unwrap_or(t("Chưa có lịch hẹn")))}}
     (amount(row))
     }}
     }
    form.pager method="get" action=(path){input type="hidden" name="q" value=(f.q);
     @if current>0{button name="page" value=(current-1){(t("Trước"))}}
     @if rows.len()>50{button name="page" value=(current+1){(t("Tiếp"))}}
     }
     }
     article.panel.profile[!billing]{
     small{(code(record.get("id")))} h2.name{(record.get::<_,&str>("fullName"))}
     @if billing{dl{
     dt{(t("Tối thiểu phải thu"))} dd{(crate::billing::exact(record.get::<_,Option<i64>>("minimum").unwrap_or_default()))}
     dt{(t("Đã thanh toán"))} dd{(crate::billing::exact(record.get::<_,Option<i64>>("paid").unwrap_or_default()))}
     }}@else{dl{
     div{dt{(t("Điện thoại"))} dd{(record.get::<_,&str>("phone"))}}
     div{dt{(t("Ngày sinh"))} dd{(record.get::<_,Option<&str>>("dob").unwrap_or(t("Chưa ghi nhận")))}}
     div{dt{(t("Tuổi"))} dd{@if let Some(years)=record.get::<_,Option<i32>>("years"){(years)}@else{(t("Chưa ghi nhận"))}}}
     div{dt{(t("Giới tính"))} dd{(match record.get::<_,Option<&str>>("gender").unwrap_or(t("Chưa ghi nhận")){
        "FEMALE"|"female"=>t("Nữ"),"MALE"|"male"=>t("Nam"),"OTHER"|"other"=>t("Khác"),other=>other
     })}}
     @let source=record.get::<_,&str>("leadSource");
     div{dt{(t("Nguồn khách"))} dd{(crate::intake::SOURCES.iter().find(|(k,_)|*k==source).map_or(source,|s|t(s.1)))}}
     div{dt{(t("Lý do khám"))} dd{(record.get::<_,Option<&str>>("visitReason").unwrap_or(t("Chưa ghi nhận")))}}
     } h3{(t("Lần hẹn và điều trị"))} dl.visits{
     div{dt{(t("Lần khám gần nhất"))} dd{(record.get::<_,Option<&str>>("last_visit").unwrap_or(t("Chưa ghi nhận lần khám")))}}
     div{dt{(t("Lịch hẹn tiếp theo"))} dd{(record.get::<_,Option<&str>>("upcoming").unwrap_or(t("Chưa có lịch hẹn")))}}
     div{dt{(t("Tiến độ điều trị"))} dd{(record.get::<_,i32>("progress")) "%"}}
     div{(amount(record))}
     }}
     @if billing{(amount(record))}
     div.profile-actions{
     form method="get" action="/journey"{button name="patient" value=(record.get::<_,&str>("id")){(t("Tiếp tục chăm sóc")) " →"}}
     @if actor.billing(){
        form method="get" action=(if billing{"/patients"}else{"/billing"}){
            input type="hidden" name="q" value=(record.get::<_,&str>("id"));
            button.secondary name="id" value=(record.get::<_,&str>("id")){(crate::icons::icon(if billing{"/patients"}else{"/billing"})) (if billing{t("Xem hồ sơ")}else{t("Xem khoản thu")})}
        }
     }
     @if actor.schedule(){form method="get" action="/schedule"{button.secondary name="patient" value=(record.get::<_,&str>("id")){(crate::icons::icon("/schedule")) (t("Xem lịch hẹn"))}}}
     }
     @if !billing&&actor.manages(){
        details.note{summary{(t("Đổi nguồn khách"))}
          form.stack method="post" action="/settings/commissions"{
            input type="hidden" name="patient" value=(record.get::<_,&str>("id"));
            input type="hidden" name="previous" value=(record.get::<_,&str>("leadSource"));
            (crate::commissions::sources(record.get("leadSource")))
            label{(t("Lý do")) input required name="reason" maxlength="300";}
            button name="op" value="source"{(t("Lưu nguồn khách"))}
          }
        }
     }
     (panel)
     @if actor.clinical(){form method="get" action="/pharmacy"{button name="patient" value=(record.get::<_,&str>("id")){(t("Đơn thuốc"))}}}
     @if actor.schedule(){form method="get" action="/forms"{button name="patient" value=(record.get::<_,&str>("id")){(t("Biểu mẫu"))}} form method="get" action="/lab"{button name="patient" value=(record.get::<_,&str>("id")){(t("Ca labo"))}} }
     }
     }
     }@else{p.panel{(t("Không tìm thấy bệnh nhân."))}}
     };
    Ok(views::workspace(&actor, title, body))
}
pub(crate) async fn picker(
    db: &deadpool_postgres::Client,
    a: &auth::Actor,
    search: &str,
    path: &str,
    kept: &Markup,
) -> Result<Markup> {
    let found = if search.is_empty() {
        vec![]
    } else {
        db.query(&db.prepare_cached(r#"SELECT id,"fullName",phone FROM "Patient" WHERE "organizationId"=$1 AND "clinicId"=$2
            AND (cd_search.fold("fullName") LIKE cd_search.pattern(cd_search.fold($3)) OR phone LIKE cd_search.pattern($3) OR id=$3)
            ORDER BY id=$3 DESC,phone=$3 DESC,"fullName",id LIMIT 21"#).await?,&[&a.org,&a.clinic,&search]).await?
    };
    Ok(html! {section.panel.stack.picker{
        h2{(t("Chọn hồ sơ bệnh nhân"))}
        form.stack method="get" action=(path){
            (kept)
            label{(t("Tìm bệnh nhân")) input type="search" name="q" value=(search) required maxlength="160" placeholder=(t("Tên hoặc số điện thoại"));}
            button{(t("Tìm kiếm"))}
        }
        @if !search.is_empty(){
            @if found.is_empty(){p{(t("Không tìm thấy bệnh nhân."))}}
            form method="get" action=(path){
                (kept)
                @for p in found.iter().take(20){
                    button.item name="patient" value=(p.get::<_,&str>(0)){
                        b{(p.get::<_,&str>(1))} small{(crate::patients::code(p.get(0)))" · "(p.get::<_,&str>(2))}
                    }
                }
            }
            @if found.len()>20{small{(t("Nhập thêm ký tự để thu hẹp kết quả."))}}
        }
        a href="/patients"{(t("Hồ sơ bệnh nhân"))}
    }})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn formatting() {
        assert_eq!(money(2_000_000), "2.000.000 ₫");
        assert_eq!(money(-123), "-123 ₫");
        assert_eq!(money(0), "0 ₫");
        assert_eq!(code("a200x1234"), "PT001234");
    }
}
