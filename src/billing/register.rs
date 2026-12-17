use super::{
    Deserialize, Failure, HeaderMap, Markup, Pool, Result, State, auth, exact as amount, html, t,
};
use axum::extract::Query;

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Filter {
    q: String,
    period: String,
    kind: String,
    page: u32,
}

const TYPES: [(&str, &str); 8] = [
    ("all", "Tất cả hóa đơn"),
    ("service_linked", "Gắn với dịch vụ"),
    ("standalone", "Hóa đơn độc lập"),
    ("open_balance", "Còn phải thu"),
    ("overdue", "Quá hạn"),
    ("partial", "Đã thu một phần"),
    ("paid", "Đã thanh toán đủ"),
    ("void", "Đã hủy"),
];
const PERIODS: [(&str, &str); 6] = [
    ("all", "Mọi thời điểm"),
    ("today", "Đã đến hôm nay"),
    ("week", "Tuần này"),
    ("last_week", "Tuần trước"),
    ("month", "Tháng này"),
    ("last_month", "Tháng trước"),
];

pub async fn list(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Query(mut f): Query<Filter>,
) -> Result<Markup> {
    let db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.billing() {
        return Err(Failure::Forbidden);
    }
    if f.period.is_empty() {
        f.period = "all".into()
    }
    if f.kind.is_empty() {
        f.kind = "all".into()
    }
    if f.q.len() > 256
        || f.q.contains(char::is_control)
        || f.page > 100000
        || !PERIODS.iter().any(|x| x.0 == f.period)
    {
        return Err(Failure::Invalid);
    }
    let index = TYPES
        .iter()
        .position(|x| x.0 == f.kind)
        .ok_or(Failure::Invalid)?;
    let offset = i64::from(f.page) * 25;
    let rows = db
        .query(
            &include_str!("register.sql").replace("{status}", super::INVOICE_STATUS),
            &[
                &a.org,
                &a.clinic,
                &f.q.trim(),
                &f.period,
                &(index as i32 + 1),
                &offset,
            ],
        )
        .await?;
    let counts = rows[0].get::<_, Vec<i64>>("counts");
    Ok(crate::views::workspace(
        &a,
        "Danh sách hóa đơn chi nhánh",
        html! {
            section.panel.stack{
                div.pager{
                    a href="/billing"{(t("Thanh toán"))}
                    a href="/billing/export" download{(t("Xuất hóa đơn chi nhánh (CSV)"))}
                }
                form.search.invoice-search method="get" action="/billing/invoices"{
                    label{(t("Tìm hóa đơn")) input type="search" name="q" maxlength="256" value=(f.q) placeholder=(t("Số hóa đơn, tên, điện thoại, dịch vụ"));}
                    label{(t("Thời gian")) select name="period"{
                        @for (key,label) in PERIODS{option value=(key) selected[key==f.period]{(t(label))}}
                    }}
                    label{(t("Loại hóa đơn")) select name="kind"{
                        @for ((key,label),count) in TYPES.into_iter().zip(&counts){
                            option value=(key) selected[key==f.kind]{(t(label)) " · " (count)}
                        }
                    }}
                    button{(t("Tìm kiếm"))} a href="/billing/invoices"{(t("Xóa lọc"))}
                }
                @if matches!(f.period.as_str(),"week"|"last_week"|"month"|"last_month"){
                    small{(t("Theo ngày lập, hạn thanh toán hoặc lịch hẹn hợp lệ trong kỳ."))}
                }
                @for row in rows{
                    @if let Some(id)=row.get::<_,Option<&str>>("id"){
                        @let total=row.get::<_,i64>("total");
                        @let paid=row.get::<_,i64>("paid");
                        @let state=row.get::<_,&str>("state");
                        form.item method="get" action="/billing#invoices"{
                            input type="hidden" name="id" value=(row.get::<_,&str>("patientId"));
                            b{(row.get::<_,&str>("invoiceNo")) " · " (row.get::<_,&str>("fullName"))}
                            small{(row.get::<_,&str>("issued")) " · " (t("Hạn ")) (row.get::<_,&str>("due")) " · "
                                (t(if row.get("linked"){"Gắn với dịch vụ"}else{"Hóa đơn độc lập"}))}
                            span{(t(match state{"Draft"=>"Bản nháp","Paid"=>"Đã thanh toán đủ","Partial"=>"Đã thu một phần","Overdue"=>"Quá hạn","Void"=>"Đã hủy",_=>"Chưa thanh toán"}))
                                " · " (amount(total)) " · " (t("Đã thu ")) (amount(paid))}
                            @if matches!(state,"Open"|"Overdue"|"Partial"){
                                strong{(t("Còn phải thu ")) (amount(total-paid))}
                            }
                            div{button name="invoice" value=(id){(t("Mở hóa đơn"))}}
                        }
                    }@else{p{(t("Trang này không còn hóa đơn."))}}
                }
                @if f.page>0 || counts[index]>offset+25{
                    form.pager method="get" action="/billing/invoices"{
                        input type="hidden" name="q" value=(f.q);
                        input type="hidden" name="period" value=(f.period);
                        input type="hidden" name="kind" value=(f.kind);
                        @if f.page>0{button name="page" value=(f.page-1){(t("Trước"))}}
                        small{(t("Trang ")) (f.page+1)}
                        @if counts[index]>offset+25{button name="page" value=(f.page+1){(t("Tiếp"))}}
                    }
                }
            }
        },
    ))
}
