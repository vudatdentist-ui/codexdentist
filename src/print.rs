use crate::{Failure, HeaderMap, Markup, Pool, Result, State, auth, billing::exact, html, views};
use axum::extract::Path;
use tokio_postgres::Row;

fn sheet(title: &str, clinic: &str, back: &str, body: Markup) -> Markup {
    views::page(
        title,
        html! {main.paper{
        div.no-print.search{a href=(back){"Quay lại"} small{"Dùng lệnh In của trình duyệt để in hoặc lưu PDF."}}
        section.panel{
        small{(clinic)}
        h1{(title)}
        (body)
        }
        }},
    )
}

fn amount(label: &str, n: i64) -> Markup {
    html! {div.note.amount{span{(label)} strong{(exact(n))}}}
}
fn method(name: &str) -> &str {
    match name {
        "cash" => "Tiền mặt",
        "card" => "Thẻ",
        "bank_transfer" => "Chuyển khoản",
        "credit_balance" => "Số dư trả trước",
        "service_receipt" => "Phiếu thu dịch vụ",
        "void_reversal" => "Đảo thanh toán",
        m if m.starts_with("refund:") => "Hoàn tiền",
        other => other,
    }
}

pub async fn invoice(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Path(no): Path<String>,
) -> Result<Markup> {
    let mut db = pool.get().await?;
    let tx = db
        .build_transaction()
        .isolation_level(tokio_postgres::IsolationLevel::RepeatableRead)
        .read_only(true)
        .start()
        .await?;
    let a = auth::actor(&tx, &headers).await?;
    if !a.billing() {
        return Err(Failure::Forbidden);
    }
    let r=tx.query_opt(r#"SELECT i.id,p."fullName",i.status::text,to_char(i."createdAt"+interval '7 hours','DD/MM/YYYY'),
 to_char(i."dueDate"+interval '7 hours','DD/MM/YYYY'),(i.amount*100)::bigint,(i."paidAmount"*100)::bigint,c.address,c.phone
 FROM "Invoice" i JOIN "Patient" p ON p.id=i."patientId" AND p."organizationId"=$1 AND p."clinicId"=$2
 JOIN "Clinic" c ON c.id=i."clinicId" AND c."organizationId"=$1
 WHERE i."organizationId"=$1 AND i."clinicId"=$2 AND i."invoiceNo"=$3
 AND NOT EXISTS(SELECT FROM "InvoiceItem" t WHERE t."invoiceId"=i.id AND
 (t."organizationId"<>$1 OR t."clinicId"<>$2 OR t."patientId"<>p.id))"#,&[&a.org,&a.clinic,&no]).await?.ok_or(Failure::Forbidden)?;
    let id: &str = r.get(0);
    let items=tx.query(r#"SELECT description,(amount*100)::bigint FROM "InvoiceItem" WHERE "invoiceId"=$1 ORDER BY "createdAt",id"#,&[&id]).await?;
    let payments=tx.query(r#"SELECT method,(amount*100)::bigint,to_char("paidAt"+interval '7 hours','DD/MM/YYYY HH24:MI')
 FROM "Payment" WHERE "invoiceId"=$1 ORDER BY "paidAt",id"#,&[&id]).await?;
    tx.commit().await?;
    let status: &str = r.get(2);
    let total: i64 = r.get(5);
    let paid: i64 = r.get(6);
    Ok(sheet(
        "Hóa đơn",
        &a.clinic_name,
        "/billing",
        html! {
        p{(r.get::<_,&str>(7)) " " (r.get::<_,Option<&str>>(8).unwrap_or_default())}
        h2{(no) " · " (match status{"PAID"=>"Đã thanh toán","VOID"=>"Đã hủy","OVERDUE"=>"Quá hạn","DRAFT"=>"Bản nháp","PARTIAL"=>"Thanh toán một phần",_=>"Chưa thanh toán"})}
        p{"Bệnh nhân · " b{(r.get::<_,&str>(1))}}
        small{"Ngày lập " (r.get::<_,&str>(3)) @if !matches!(status,"VOID"|"DRAFT"){" · Hạn " (r.get::<_,&str>(4))}}
        h2{"Nội dung"}
        @if items.is_empty(){(amount("Dịch vụ nha khoa",total))}
        @for t in items{(amount(t.get(0),t.get(1)))}
        @if !payments.is_empty(){
        h2{"Lịch sử thanh toán"}
        @for p in payments{(amount(&format!("{} · {}",p.get::<_,&str>(2),method(p.get(0))),p.get(1)))}
        }
        (amount("Tổng hóa đơn",total))
        @if !matches!(status,"VOID"|"DRAFT"){
        (amount("Đã thanh toán",paid))
        (amount("Còn phải thu trên hóa đơn",total-paid))
        }
        },
    ))
}

pub async fn form(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Markup> {
    let db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.schedule() {
        return Err(Failure::Forbidden);
    }
    let r = db
        .query_opt(
            r#"SELECT name,code,version,body,"requiresSignature" FROM "FormTemplate"
 WHERE id=$1 AND "organizationId"=$2 AND ("clinicId" IS NULL OR "clinicId"=$3) AND active"#,
            &[&id, &a.org, &a.clinic],
        )
        .await?
        .ok_or(Failure::Forbidden)?;
    Ok(sheet(
        r.get(0),
        &a.clinic_name,
        "/forms",
        html! {
        small{(r.get::<_,&str>(1)) " · Phiên bản " (r.get::<_,&str>(2))}
        p.note{"Họ tên bệnh nhân __________________________________"}
        p.post-copy{(r.get::<_,Option<&str>>(3).unwrap_or_default())}
        h2{"Nội dung trả lời"}
        @for _ in 0..4{div.note{}}
        p{"Ngày ____ / ____ / ________"}
        @if r.get::<_,bool>(4){h2{"Chữ ký và họ tên"} div.signature{}}
        },
    ))
}

fn notes(r: &Row, n: usize, label: &str) -> Markup {
    html! {@if let Some(s)=r.get::<_,Option<&str>>(n).filter(|v|!v.trim().is_empty()){
    p.post-copy{b{(label) " "}(s)}
    }}
}
pub async fn template(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Markup> {
    let db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.clinical() {
        return Err(Failure::Forbidden);
    }
    let r=db.query_opt(r#"SELECT name,code,diagnosis,instructions,
 ARRAY(SELECT concat_ws(' · ',"drugName",sig,quantity,"durationDays"||' ngày',
 CASE WHEN refills>0 THEN 'Cấp lại '||refills||' lần' END,instructions)
 FROM "PrescriptionTemplateItem" WHERE "templateId"=t.id ORDER BY "drugName",id)
 FROM "PrescriptionTemplate" t WHERE id=$1 AND "organizationId"=$2 AND ("clinicId" IS NULL OR "clinicId"=$3) AND active"#,&[&id,&a.org,&a.clinic]).await?.ok_or(Failure::Forbidden)?;
    Ok(sheet(
        "Mẫu đơn thuốc",
        &a.clinic_name,
        "/pharmacy",
        html! {
        b{"Mẫu tham khảo · Chưa kê cho bệnh nhân"}
        h2{(r.get::<_,&str>(1)) " · " (r.get::<_,&str>(0))}
        (notes(&r,2,"Chẩn đoán"))
        ol{@for item in r.get::<_,Vec<String>>(4){li.note.post-copy{(item)}}}
        (notes(&r,3,"Dặn dò"))
        },
    ))
}
