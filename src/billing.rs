use crate::language::text as t;
use crate::{
    Failure, Form, HeaderMap, Markup, Pool, Redirect, Result, State, auth, html, patients::money,
};
use serde::Deserialize;
mod direct_void;
pub mod export;
pub mod register;
const INVOICE_STATUS: &str = r#"CASE WHEN i.status NOT IN ('PAID','VOID') AND i."dueDate"<(now() AT TIME ZONE 'UTC')
         THEN 'Overdue' ELSE initcap(i.status::text) END"#;
mod service_invoice;
use tokio_postgres::Transaction;

// Form amounts are decimal VND. All billing arithmetic and bindings use hundredths.
fn parse_amount<E: serde::de::Error>(raw: String) -> std::result::Result<i64, E> {
    crate::stock::units(&raw).map_err(|_| E::custom("Invalid amount"))
}

pub(crate) fn hundredths<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<i64, D::Error> {
    parse_amount(String::deserialize(d)?)
}

fn optional_hundredths<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<i64>, D::Error> {
    Option::<String>::deserialize(d)?
        .map(parse_amount)
        .transpose()
}

fn decimal(value: i64) -> String {
    if value % 100 == 0 {
        (value / 100).to_string()
    } else {
        format!("{}.{:02}", value / 100, value % 100)
    }
}

pub(crate) fn exact(hundredths: i64) -> String {
    if hundredths % 100 == 0 {
        return money(hundredths / 100);
    }
    let absolute = hundredths.unsigned_abs();
    let whole = money((absolute / 100) as i64);
    format!(
        "{}{}",
        if hundredths < 0 { "-" } else { "" },
        whole.replace(" ₫", &format!(",{:02} ₫", absolute % 100))
    )
}

#[test]
fn formats_fractional_payments() {
    assert_eq!(exact(-1), "-0,01 ₫");
    assert_eq!(exact(-100050), "-1.000,50 ₫");
    assert_eq!(exact(200000000), "2.000.000 ₫");
}

#[derive(Deserialize)]
pub struct Statement {
    patient: String,
    #[serde(default)]
    page: u32,
}

pub async fn statement(
    State(pool): State<Pool>,
    headers: HeaderMap,
    axum::extract::Query(f): axum::extract::Query<Statement>,
) -> Result<Markup> {
    let db = pool.get().await?;
    let actor = auth::actor(&db, &headers).await?;
    if !actor.billing() {
        return Err(Failure::Forbidden);
    }
    if f.patient.is_empty()
        || f.patient.len() > 256
        || f.patient.contains(char::is_control)
        || f.page > 100000
    {
        return Err(Failure::Invalid);
    }
    let rows = db
        .query(
            include_str!("billing/statement.sql"),
            &[
                &actor.org,
                &actor.clinic,
                &f.patient,
                &(25 * i64::from(f.page)),
            ],
        )
        .await?;
    let first = rows.first().ok_or(Failure::Forbidden)?;
    Ok(crate::views::workspace(
        &actor,
        "Sao kê bệnh nhân",
        html! {
            section.panel.stack{
                form.pager method="get" action="/billing"{
                    h2.name{(first.get::<_,&str>("fullName"))}
                    button name="id" value=(f.patient){(t("Xem khoản thu"))}
                }
                dl{dt{(t("Số dư sao kê"))}dd{(exact(first.get("balance")))}}
                small{(t("Số dương là khoản chưa thu, số âm là khoản thu dư. Sao kê tính cả hóa đơn độc lập và phần dịch vụ chưa lập hóa đơn."))}
                @for row in rows.iter().take(25){
                    @if let Some(kind)=row.get::<_,Option<i32>>("kind"){
                        @let label=match kind{1=>"Hóa đơn",2=>"Dịch vụ chưa lập hóa đơn",3=>"Phiếu thu",4=>"Thanh toán trực tiếp",_=>"Hoàn tiền"};
                        article.statement-line{
                            small{(row.get::<_,&str>("moment")) " · " (row.get::<_,&str>("label"))}
                            strong{(t(label)) " · " (exact(row.get::<_,i64>("change").abs()))}
                            p{(t("Số dư sau giao dịch")) " · " (exact(row.get("running")))}
                        }
                    }@else{p{(t("Không có giao dịch trên trang này."))}}
                }
                @if f.page>0 || rows.len()>25{
                    form.pager method="get" action="/billing/statement"{
                        input type="hidden" name="patient" value=(f.patient);
                        @if f.page>0{button name="page" value=(f.page-1){(t("Mới hơn"))}}
                        small{(t("Trang ")) (f.page+1)}
                        @if rows.len()>25{button name="page" value=(f.page+1){(t("Cũ hơn"))}}
                    }
                }
            }
        },
    ))
}

pub(crate) fn can_issue(a: &auth::Actor) -> bool {
    a.manages() || a.roles.iter().any(|r| r == "BILLING")
}

fn fields(patient: &str, operation: &str) -> Result<Markup> {
    let nonce = auth::id()?;
    Ok(html! {
        input type="hidden" name="patient" value=(patient);
        input type="hidden" name="nonce" value=(nonce);
        input type="hidden" name="operation" value=(operation);
        label{(t("Số tiền (₫)")) input type="number" min="0.01" max="9999999999.99" step="0.01" name="amount" required;}
        @if operation=="invoice"{
            label{(t("Hạn thanh toán")) input type="date" name="due" required;}
        }@else{
            label{(t("Phương thức")) select name="method" required{
                @if operation=="service"{option value="credit_balance"{(t("Trừ số dư trả trước"))}}
                option value="cash"{(t("Tiền mặt"))} option value="card"{(t("Thẻ"))} option value="bank_transfer"{(t("Chuyển khoản"))}
            }}
        }
    })
}

const SERVICES: &str = r#"SELECT s.id,s."serviceName",s."serviceCode",(s."finalPrice"*100)::bigint,
    ((s."finalPrice"-coalesce(sum(r.amount),0))*100)::bigint AS remaining
    FROM "TreatmentService" s
    LEFT JOIN "ReceiptAllocation" r ON r."treatmentServiceId"=s.id AND r."patientId"=$1 AND r."organizationId"=$2 AND r."clinicId"=$3
    WHERE s."patientId"=$1 AND s."organizationId"=$2 AND s."clinicId"=$3 AND s.status<>'CANCELLED'
    AND ($4::text IS NULL OR s.id=$4)
    GROUP BY s.id HAVING s."finalPrice">coalesce(sum(r.amount),0)
    ORDER BY s."createdAt" DESC,s.id LIMIT 101 OFFSET $5"#;

pub async fn panel(
    db: &deadpool_postgres::Client,
    patient: &str,
    a: &auth::Actor,
    f: &crate::patients::Filter,
) -> Result<Markup> {
    let pages = [
        ("services", f.services),
        ("invoices", f.invoices),
        ("receipts", f.receipts),
    ];
    if pages.iter().any(|(_, n)| *n > 100_000) {
        return Err(Failure::Invalid);
    }
    let pager = |index: usize, more: bool| {
        let (section, page) = pages[index];
        html! {
          @if page>0||more{
            form.pager method="get" action=(format!("/billing#{section}")){
                input type="hidden" name="id" value=(patient);
                input type="hidden" name="q" value=(f.q);
                @if !f.invoice.is_empty(){input type="hidden" name="invoice" value=(f.invoice);}
                @for (key,value) in pages{
                    @if key!=section && value>0{input type="hidden" name=(key) value=(value);}
                }
                @if page>0{button name=(section) value=(page-1){(t("Trước"))}}
                small{(t("Trang ")) (page+1)}
                @if more{button name=(section) value=(page+1){(t("Tiếp"))}}
            }
          }
        }
    };
    let args: &[&(dyn tokio_postgres::types::ToSql + Sync)] = &[&patient, &a.org, &a.clinic];
    let credit=db.query_opt(&db.prepare_cached(r#"SELECT (amount*100)::bigint FROM "PatientCreditBalance" WHERE "patientId"=$1 AND "organizationId"=$2 AND "clinicId"=$3"#).await?,args).await?.map_or(0,|r|r.get(0));
    let services = db
        .query(
            &db.prepare_cached(SERVICES).await?,
            &[
                &patient,
                &a.org,
                &a.clinic,
                &None::<String>,
                &(i64::from(f.services) * 100),
            ],
        )
        .await?;
    let bills=db.query(&db.prepare_cached(r#"SELECT id,"invoiceNo",status::text,(amount*100)::bigint,("paidAmount"*100)::bigint,to_char("dueDate"+interval '7 hours','DD/MM/YYYY'),xmin::text,
    EXISTS(SELECT FROM "ReceiptAllocation" l WHERE l."invoiceId"=i.id AND l."treatmentServiceId" IS NOT NULL),
    NOT EXISTS(SELECT FROM "Payment" x WHERE x."invoiceId"=i.id AND (x.method LIKE 'refund:%' OR x.amount<=0))
    AND EXISTS(SELECT FROM "ReceiptAllocation" l WHERE l."invoiceId"=i.id)
    FROM "Invoice" i WHERE "patientId"=$1 AND "organizationId"=$2 AND "clinicId"=$3
    AND ($5='' OR i.id=$5)
    ORDER BY status IN ('OPEN','PARTIAL','OVERDUE') DESC,"createdAt" DESC,id LIMIT 51 OFFSET $4"#).await?,&[&patient,&a.org,&a.clinic,&(i64::from(f.invoices)*50),&f.invoice]).await?;
    if !f.invoice.is_empty() && bills.is_empty() {
        return Err(Failure::Forbidden);
    }
    let receipts=db.query(&db.prepare_cached(r#"SELECT "receiptNo",(amount*100)::bigint,to_char("receivedAt"+interval '7 hours','DD/MM/YYYY HH24:MI'),("unallocatedAmount"*100)::bigint,method
    FROM "Receipt" WHERE "patientId"=$1 AND "organizationId"=$2 AND "clinicId"=$3 ORDER BY "receivedAt" DESC,id LIMIT 21 OFFSET $4"#).await?,&[&patient,&a.org,&a.clinic,&(i64::from(f.receipts)*20)]).await?;
    Ok(html! {
        form method="get" action="/billing/statement"{button name="patient" value=(patient){(t("Sao kê bệnh nhân"))}}
        dl{dt{(t("Số dư trả trước"))} dd{(exact(credit))}}
        div.workbench{
        div id="services-panel" data-tab=(t("Thu tiền")){
        details.note{summary{(t("Thu vào số dư"))} form.stack method="post" action="/billing"{
            (fields(patient,"deposit")?)
            small{(t("Tiền trả trước chưa được phân bổ cho dịch vụ."))}
            button{(t("Xác nhận đã thu"))}
        }}
        @if can_issue(a){
            details.note{summary{(t("Lập hóa đơn thủ công"))} form.stack method="post" action="/billing"{
                (fields(patient,"invoice")?)
                small{(t("Hóa đơn độc lập với khoản phải thu theo dịch vụ."))}
                button{(t("Lập hóa đơn"))}
            }}
        }
        (crate::installments::panel(db,a,patient).await?)
        @if !services.is_empty()||f.services>0{
            h3 id="services"{(t("Thu theo dịch vụ"))}
            @for row in services.iter().take(100){
                details.note{
                    summary{(row.get::<_,&str>(1)) " · " (row.get::<_,&str>(2))}
                    p{(t("Giá dịch vụ ")) (exact(row.get(3))) (t(" · Chưa phân bổ ")) (exact(row.get(4)))}
                    form.stack method="post" action="/billing"{
                        input type="hidden" name="service" value=(row.get::<_,&str>(0));
                        input type="hidden" name="remaining" value=(decimal(row.get::<_,i64>(4)));
                        (fields(patient,"service")?)
                        small{(t("Tiền thu vượt giá dịch vụ được chuyển vào số dư trả trước."))}
                        @if can_issue(a){label.confirm{input type="checkbox" name="issue";(t("Xuất hóa đơn cho phần vừa phân bổ"))}}
                        button{(t("Ghi nhận phân bổ"))}
                    }
                }
            }
        }
        (pager(0,services.len()>100))
        @if can_issue(a){(service_invoice::panel(db,a,patient).await?)}
        }
        div id="invoices-panel" data-tab=(t("Hóa đơn")) data-selected[!f.invoice.is_empty()]{
        h3 id="invoices"{(t("Hóa đơn"))}
        @if !f.invoice.is_empty(){form method="get" action="/billing#invoices"{button name="id" value=(patient){(t("Tất cả hóa đơn của bệnh nhân"))}}}
        @if bills.is_empty(){p{(if f.invoices==0{t("Chưa có hóa đơn.")}else{t("Trang này không còn hóa đơn.")})}}
        @for row in bills.iter().take(50){
            @let paid=row.get::<_,i64>(4);
            @let total=row.get::<_,i64>(3);
            @let status=row.get::<_,&str>(2);
            details.note open[!f.invoice.is_empty()]{
                summary{(row.get::<_,&str>(1)) " · " @match status{
                    "VOID"=>{(t("Đã hủy"))} "DRAFT"=>{(t("Bản nháp"))} "PAID"=>{(t("Đã thanh toán đủ"))}
                    _=>{(t("Còn ")) (exact(total-paid))}
                }}
                a href={"/billing/print/" (row.get::<_,&str>(1))}{(t("Bản in hóa đơn"))}
                p{(t("Hạn ")) (row.get::<_,&str>(5)) (t(" · Tổng ")) (exact(total)) (t(" · Đã trả ")) (exact(paid))}
                @if row.get::<_,bool>(7){
                    @if status=="PAID"&&can_issue(a){
                        details.note{summary{(t("Hủy hóa đơn dịch vụ"))}
                            form.stack method="post" action="/billing/revise"{
                                input type="hidden" name="patient" value=(patient);
                                input type="hidden" name="invoice" value=(row.get::<_,&str>(0));
                                input type="hidden" name="version" value=(row.get::<_,&str>(6));
                                small{(t("Tiền vẫn được phân bổ cho dịch vụ. Có thể xuất lại hóa đơn sau khi hủy."))}
                                label{(t("Lý do hủy")) input name="reason" required maxlength="500";}
                                button name="action" value="void_service"{(t("Xác nhận hủy hóa đơn dịch vụ"))}
                            }
                        }
                    }
                }@else if paid>0&&status!="VOID"&&crate::refund::allowed(a){
                    details.note{
                        summary{(t("Ghi nhận hoàn tiền"))}
                        form.stack method="post" action="/billing/refund"{
                            input type="hidden" name="invoice" value=(row.get::<_,&str>(0));
                            input type="hidden" name="version" value=(row.get::<_,&str>(6));
                            input type="hidden" name="nonce" value=(auth::id()?);
                            input type="hidden" name="patient" value=(patient);
                            label{(t("Số tiền đã hoàn (₫)")) input name="amount" type="number" min="0.01" step="0.01" max=(decimal(paid)) required;}
                            label{(t("Phương thức")) select name="method" required{
                                option value=""{"Chọn phương thức"}
                                option value="cash"{(t("Tiền mặt"))}
                                option value="card"{(t("Thẻ"))}
                                option value="bank_transfer"{(t("Chuyển khoản"))}
                            }}
                            label{(t("Mã tham chiếu")) input name="reference" maxlength="150";}
                            small{(t("Chỉ ghi sổ sau khi đã trả tiền cho bệnh nhân. Thao tác này không chuyển tiền."))}
                            button{(t("Xác nhận đã hoàn tiền"))}
                        }
                    }
                }
                @if !row.get::<_,bool>(7)&&row.get::<_,bool>(8)&&paid>0&&matches!(status,"PARTIAL"|"PAID"|"OVERDUE")&&can_issue(a){
                    details.note{summary{(t("Hủy hóa đơn và chuyển vào số dư"))}
                        form.stack method="post" action="/billing/revise"{
                            input type="hidden" name="invoice" value=(row.get::<_,&str>(0));
                            input type="hidden" name="patient" value=(patient);
                            input type="hidden" name="version" value=(row.get::<_,&str>(6));
                            input type="hidden" name="amount" value=(decimal(paid));
                            small{(t("Sau khi hủy, ")) (exact(paid)) (t(" sẽ chuyển vào số dư trả trước của bệnh nhân. Phiếu thu được giữ lại. Bệnh nhân chưa nhận lại tiền."))}
                            label{(t("Lý do hủy")) input name="reason" required maxlength="500";}
                            button name="action" value="void_direct"{(t("Xác nhận hủy và chuyển số dư"))}
                        }
                    }
                }
                @if matches!(status,"OPEN"|"PARTIAL"|"OVERDUE") && paid<total{
                    form.stack method="post" action="/billing"{
                        input type="hidden" name="invoice" value=(row.get::<_,&str>(0));
                        input type="hidden" name="total" value=(decimal(total));
                        input type="hidden" name="paid" value=(decimal(paid));
                        (fields(patient,"pay")?)
                        small{(t("Phần vượt số cần thanh toán sẽ chuyển vào số dư trả trước."))}
                        button{(t("Xác nhận đã thu"))}
                    }
                    @if paid==0&&can_issue(a){
                        details.note{
                            summary{(t("Điều chỉnh hoặc hủy hóa đơn chưa thu"))}
                            form.stack method="post" action="/billing/revise"{
                                input type="hidden" name="invoice" value=(row.get::<_,&str>(0));
                                input type="hidden" name="patient" value=(patient);
                                input type="hidden" name="version" value=(row.get::<_,&str>(6));
                                label{(t("Lý do")) input name="reason" required maxlength="500";}
                                label{(t("Tổng mới nếu điều chỉnh (₫)")) input name="amount" type="number" min="0.01" max="9999999999.99" step="0.01" value=(decimal(total)) required;}
                                button name="action" value="adjust"{(t("Điều chỉnh tổng"))}
                                button name="action" value="void"{(t("Xác nhận hủy hóa đơn"))}
                            }
                        }
                    }
                }
            }
        }
        (pager(1,bills.len()>50))
        }
        div id="receipts-panel" data-tab=(t("Phiếu thu")){
        @if !receipts.is_empty()||f.receipts>0{details.note id="receipts" open{summary{(t("Lịch sử phiếu thu"))}
            @for r in receipts.iter().take(20){
                @let method=match r.get::<_,&str>(4){"cash"=>t("Tiền mặt"),"card"=>t("Thẻ"),"bank_transfer"=>t("Chuyển khoản"),"credit_balance"=>t("Từ số dư"),s=>s};
                p{b{(r.get::<_,&str>(0)) " · " (exact(r.get(1)))} br; (r.get::<_,&str>(2)) " · " (method)
                @if r.get::<_,i64>(3)>0{br;(t("Vào số dư ")) (exact(r.get(3)))}}
            }
            (pager(2,receipts.len()>20))
        }}@else{p{(t("Chưa có phiếu thu."))}}
        }
        }
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Method {
    Cash,
    Card,
    BankTransfer,
    CreditBalance,
}
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Operation {
    Invoice,
    Issue,
    Deposit,
    Pay,
    Service,
}
#[derive(Deserialize)]
pub struct Input {
    patient: String,
    #[serde(deserialize_with = "hundredths")]
    amount: i64,
    operation: Operation,
    nonce: String,
    method: Option<Method>,
    invoice: Option<String>,
    #[serde(default, deserialize_with = "optional_hundredths")]
    paid: Option<i64>,
    #[serde(default, deserialize_with = "optional_hundredths")]
    total: Option<i64>,
    due: Option<String>,
    service: Option<String>,
    #[serde(default, deserialize_with = "optional_hundredths")]
    remaining: Option<i64>,
    issue: Option<String>,
}

pub(crate) async fn number(tx: &Transaction<'_>, org: &str, kind: &str) -> Result<String> {
    let row=tx.query_one(r#"INSERT INTO "DocumentSequence"(id,"organizationId","scopeKey",type,year,"currentValue","updatedAt")
    VALUES($1,$2,'organization',$3,extract(year from now() AT TIME ZONE 'Asia/Ho_Chi_Minh')::int,
    CASE WHEN $3='INV' THEN 2401+(SELECT count(*) FROM "Invoice" WHERE "organizationId"=$2)
    WHEN $3='PO' THEN 1+(SELECT count(*) FROM "PurchaseOrder" WHERE "organizationId"=$2)
    WHEN $3='PP' THEN 2601+(SELECT count(*) FROM "PaymentPlan" WHERE "organizationId"=$2)
    ELSE 1001+(SELECT count(*) FROM "Receipt" WHERE "organizationId"=$2) END,now())
    ON CONFLICT ("organizationId","scopeKey",type,year) DO UPDATE
    SET "currentValue"=greatest("DocumentSequence"."currentValue"+1,excluded."currentValue"),"updatedAt"=now()
    RETURNING year,"currentValue""#,&[&auth::id()?,&org,&kind]).await?;
    Ok(format!(
        "{kind}-{}-{:06}",
        row.get::<_, i32>(0),
        row.get::<_, i32>(1)
    ))
}

pub async fn save(
    State(pool): State<Pool>,
    headers: HeaderMap,
    form: std::result::Result<Form<Input>, axum::extract::rejection::FormRejection>,
) -> Result<Redirect> {
    let Form(f) = form.map_err(|_| Failure::Invalid)?;
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.billing()
        || (matches!(f.operation, Operation::Invoice | Operation::Issue) || f.issue.is_some())
            && !can_issue(&a)
    {
        return Err(Failure::Forbidden);
    }
    if (matches!(f.method, Some(Method::CreditBalance))
        && !matches!(f.operation, Operation::Service))
        || !(1..=999_999_999_999).contains(&f.amount)
        || f.nonce.len() != 64
        || !f.nonce.bytes().all(|b| b.is_ascii_hexdigit())
        || f.patient.is_empty()
        || !f
            .patient
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(Failure::Invalid);
    }
    let tx = db.transaction().await?;
    tx.query_opt(r#"SELECT id FROM "Patient" WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 FOR UPDATE"#,&[&f.patient,&a.org,&a.clinic]).await?.ok_or(Failure::Forbidden)?;
    let redirect = Redirect::to(&format!("/billing?q={}&id={}", f.patient, f.patient));
    let (action, entity, no) = match f.operation {
        Operation::Issue => {
            service_invoice::issue(&tx, &a, &f, None).await?;
            tx.commit().await?;
            return Ok(redirect);
        }
        Operation::Invoice => {
            let due = f.due.as_deref().ok_or(Failure::Invalid)?;
            let no = number(&tx, &a.org, "INV").await?;
            let inserted=tx.execute(r#"INSERT INTO "Invoice"(id,"organizationId","clinicId","patientId","invoiceNo",amount,"paidAmount","dueDate","updatedAt")
            SELECT $1,$2,$3,$4,$5,$6::bigint/100.0,0,$7::text::date+interval '17 hours' - interval '1 millisecond',now()
            WHERE $7::text ~ '^[0-9]{4}-[0-9]{2}-[0-9]{2}$' AND pg_input_is_valid($7,'date')
            ON CONFLICT(id) DO NOTHING"#,&[&f.nonce,&a.org,&a.clinic,&f.patient,&no,&f.amount,&due]).await?;
            if inserted == 0 {
                if !tx.query_one("SELECT $1::text ~ '^[0-9]{4}-[0-9]{2}-[0-9]{2}$' AND pg_input_is_valid($1,'date')",&[&due]).await?.get::<_,bool>(0){return Err(Failure::Invalid)}
                return Err(Failure::Stale);
            }
            tx.execute(r#"INSERT INTO "InvoiceItem"(id,"organizationId","clinicId","patientId","invoiceId",description,quantity,"unitPrice",amount,"updatedAt")
            VALUES($1,$2,$3,$4,$5,'Hóa đơn thủ công',1,$6::bigint/100.0,$6::bigint/100.0,now())"#,&[&auth::id()?,&a.org,&a.clinic,&f.patient,&f.nonce,&f.amount]).await?;
            ("invoice.created", "Invoice", no)
        }
        Operation::Service | Operation::Deposit | Operation::Pay => collect(&tx, &a, &f).await?,
    };
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
    VALUES($1,$2,$3,$4,$5,$6,jsonb_build_object('patientId',$7::text,'amount',$8::bigint/100.0,'documentNo',$9::text))"#,
    &[&auth::id()?,&a.org,&a.user,&action,&entity,&f.nonce,&f.patient,&f.amount,&no]).await?;
    tx.commit().await?;
    Ok(redirect)
}

async fn collect(
    tx: &Transaction<'_>,
    a: &auth::Actor,
    f: &Input,
) -> Result<(&'static str, &'static str, String)> {
    let method = match f.method.as_ref().ok_or(Failure::Invalid)? {
        Method::CreditBalance if matches!(f.operation, Operation::Service | Operation::Pay) => {
            "credit_balance"
        }
        Method::CreditBalance => return Err(Failure::Invalid),
        Method::Cash => "cash",
        Method::Card => "card",
        Method::BankTransfer => "bank_transfer",
    };
    let mut allocated = 0;
    let mut reference = None;
    let invoice = if matches!(f.operation, Operation::Pay) {
        let id = f.invoice.as_deref().ok_or(Failure::Invalid)?;
        let bill=tx.query_opt(r#"SELECT "invoiceNo",((amount-"paidAmount")*100)::bigint,
        status IN ('OPEN','OVERDUE','PARTIAL') AND "paidAmount"=$5::bigint/100.0 AND amount=$6::bigint/100.0
        FROM "Invoice" WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 AND "patientId"=$4 FOR UPDATE"#,
        &[&id,&a.org,&a.clinic,&f.patient,&f.paid.ok_or(Failure::Invalid)?,&f.total.ok_or(Failure::Invalid)?]).await?.ok_or(Failure::Forbidden)?;
        let balance = bill.get::<_, i64>(1);
        if !bill.get::<_, bool>(2) || balance <= 0 {
            return Err(Failure::Stale);
        }
        allocated = f.amount.min(balance);
        reference = Some(bill.get::<_, String>(0));
        Some(id)
    } else {
        None
    };
    let service = if matches!(f.operation, Operation::Service) {
        let id = f.service.as_deref().ok_or(Failure::Invalid)?;
        let row = tx
            .query_opt(SERVICES, &[&f.patient, &a.org, &a.clinic, &id, &0i64])
            .await?
            .ok_or(Failure::Forbidden)?;
        let left = row.get::<_, i64>(4);
        if Some(left) != f.remaining {
            return Err(Failure::Stale);
        }
        allocated = f.amount.min(left);
        Some(id)
    } else {
        None
    };
    if method=="credit_balance" && (allocated!=f.amount || tx.execute(r#"UPDATE "PatientCreditBalance" SET amount=amount-$4::bigint/100.0,"updatedAt"=now()
        WHERE "patientId"=$1 AND "organizationId"=$2 AND "clinicId"=$3 AND amount>=$4::bigint/100.0"#,&[&f.patient,&a.org,&a.clinic,&allocated]).await?!=1){
            return Err(Failure::Stale)
        }
    let credit = f.amount - allocated;
    let no = number(tx, &a.org, "RCT").await?;
    if tx.execute(r#"INSERT INTO "Receipt"(id,"organizationId","clinicId","patientId","receiptNo",amount,"allocatedAmount","unallocatedAmount",method,reference,"updatedAt")
    VALUES($1,$2,$3,$4,$5,$6::bigint/100.0,$7::bigint/100.0,$8::bigint/100.0,$9,$10,now()) ON CONFLICT(id) DO NOTHING"#,
    &[&f.nonce,&a.org,&a.clinic,&f.patient,&no,&f.amount,&allocated,&credit,&method,&reference]).await?==0{return Err(Failure::Stale)}
    if allocated > 0 {
        tx.execute(r#"INSERT INTO "ReceiptAllocation"(id,"organizationId","clinicId","patientId","receiptId","invoiceId","treatmentServiceId",amount,"updatedAt")
        VALUES($1,$2,$3,$4,$5,$6,$7,$8::bigint/100.0,now())"#,&[&auth::id()?,&a.org,&a.clinic,&f.patient,&f.nonce,&invoice,&service,&allocated]).await?;
    }
    if f.issue.as_deref() == Some("on") && service.is_some() {
        service_invoice::issue(tx, a, f, Some((allocated, method, &no))).await?;
    }
    if let Some(id) = invoice {
        tx.execute(r#"INSERT INTO "Payment"(id,"invoiceId",amount,method,reference) VALUES($1,$2,$3::bigint/100.0,$4,$5)"#,&[&auth::id()?,&id,&allocated,&method,&no]).await?;
        tx.execute(r#"UPDATE "Invoice" SET "paidAmount"="paidAmount"+$2::bigint/100.0,"updatedAt"=now(),
        status=CASE WHEN "paidAmount"+$2::bigint/100.0=amount THEN 'PAID' ELSE 'PARTIAL' END::"InvoiceStatus" WHERE id=$1"#,&[&id,&allocated]).await?;
    }
    add_credit(tx, a, &f.patient, credit).await?;
    Ok((
        if service.is_some() {
            "service.receipt_recorded"
        } else if invoice.is_some() {
            "invoice.receipt_recorded"
        } else {
            "patient.receipt_recorded_to_balance"
        },
        "Receipt",
        no,
    ))
}

#[derive(Deserialize)]
pub struct Revision {
    patient: String,
    invoice: String,
    version: String,
    action: String,
    #[serde(default, deserialize_with = "optional_hundredths")]
    amount: Option<i64>,
    reason: String,
}

pub async fn revise(
    State(pool): State<Pool>,
    headers: HeaderMap,
    form: std::result::Result<Form<Revision>, axum::extract::rejection::FormRejection>,
) -> Result<Redirect> {
    let Form(change) = form.map_err(|_| Failure::Invalid)?;
    let mut db = pool.get().await?;
    let actor = auth::actor(&db, &headers).await?;
    if !can_issue(&actor) {
        return Err(Failure::Forbidden);
    }
    let patient = &change.patient;
    let invoice = &change.invoice;
    if change.reason.trim().is_empty()
        || change.reason.chars().count() > 500
        || !patient
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(Failure::Invalid);
    }
    let tx = db.transaction().await?;
    tx.query_opt(r#"SELECT id FROM "Patient" WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 FOR UPDATE"#,&[patient,&actor.org,&actor.clinic]).await?.ok_or(Failure::Forbidden)?;
    if matches!(change.action.as_str(), "void_service" | "void_direct") {
        if change.action == "void_direct" {
            direct_void::save(&tx, &actor, &change).await?;
        } else {
            service_invoice::void(&tx, &actor, &change).await?;
        }
        tx.commit().await?;
        return Ok(Redirect::to(&format!("/billing?q={patient}&id={patient}")));
    }
    let row=tx.query_opt(r#"SELECT "invoiceNo",(amount*100)::bigint,
        xmin::text=$5 AND status IN ('OPEN','OVERDUE') AND "paidAmount"=0
        FROM "Invoice" WHERE id=$1 AND "patientId"=$2 AND "organizationId"=$3 AND "clinicId"=$4 FOR UPDATE"#,
        &[invoice,patient,&actor.org,&actor.clinic,&change.version]).await?.ok_or(Failure::Forbidden)?;
    let no = row.get::<_, &str>(0);
    let old = row.get::<_, i64>(1);
    if !row.get::<_, bool>(2)
        || tx
            .query_one(
                r#"SELECT EXISTS(SELECT FROM "Payment" WHERE "invoiceId"=$1)
        OR EXISTS(SELECT FROM "ReceiptAllocation" WHERE "invoiceId"=$1)"#,
                &[invoice],
            )
            .await?
            .get::<_, bool>(0)
    {
        return Err(Failure::Stale);
    }
    let (event, amount) = match change.action.as_str() {
        "void" => {
            tx.execute(
                r#"UPDATE "Invoice" SET status='VOID',"updatedAt"=now() WHERE id=$1"#,
                &[invoice],
            )
            .await?;
            ("invoice.voided", old)
        }
        "adjust" => {
            let amount = change
                .amount
                .filter(|n| (1..=999_999_999_999).contains(n) && *n != old)
                .ok_or(Failure::Invalid)?;
            let items = tx
                .query(
                    r#"SELECT id,quantity=1 AND amount=$2::bigint/100.0 AND "unitPrice"=amount
                AND "organizationId"=$3 AND "clinicId"=$4 AND "patientId"=$5
                FROM "InvoiceItem" WHERE "invoiceId"=$1 FOR UPDATE"#,
                    &[invoice, &old, &actor.org, &actor.clinic, patient],
                )
                .await?;
            if items.len() != 1 || !items[0].get::<_, bool>(1) {
                return Err(Failure::Stale);
            }
            tx.execute(r#"UPDATE "InvoiceItem" SET "unitPrice"=$2::bigint/100.0,amount=$2::bigint/100.0,"updatedAt"=now() WHERE id=$1"#,&[&items[0].get::<_,&str>(0),&amount]).await?;
            tx.execute(r#"UPDATE "Invoice" SET amount=$2::bigint/100.0,status='OPEN',"updatedAt"=now() WHERE id=$1"#,&[invoice,&amount]).await?;
            ("invoice.amount_adjusted", amount)
        }
        _ => return Err(Failure::Invalid),
    };
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
        VALUES($1,$2,$3,$4,'Invoice',$5,jsonb_build_object('invoiceNo',$6::text,'previousAmount',$7::bigint/100.0,'amount',$8::bigint/100.0,'reason',$9::text)
        || CASE WHEN $4='invoice.voided' THEN '{"serviceAllocationsReleased":0,"directReceiptAmountReleased":0,"paymentReversed":0,
        "invoiceVoidLedgerVersion":1,"commissionBasisLedgerVersion":1,"commissionBasisSnapshots":[],"voidReversalPaymentId":null,"directReceiptReleases":[]}'::jsonb
        ELSE '{}'::jsonb END)"#,&[&auth::id()?,&actor.org,&actor.user,&event,invoice,&no,&old,&amount,&change.reason.trim()]).await?;
    tx.commit().await?;
    Ok(Redirect::to(&format!("/billing?q={patient}&id={patient}")))
}

async fn add_credit(
    tx: &Transaction<'_>,
    a: &auth::Actor,
    patient: &str,
    credit: i64,
) -> Result<()> {
    if credit>0 && tx.execute(r#"INSERT INTO "PatientCreditBalance" AS c(id,"organizationId","clinicId","patientId",amount,"updatedAt")
    VALUES($1,$2,$3,$4,$5::bigint/100.0,now()) ON CONFLICT("patientId") DO UPDATE SET amount=c.amount+excluded.amount,"updatedAt"=now()
    WHERE c."organizationId"=excluded."organizationId" AND c."clinicId"=excluded."clinicId" AND c.amount+excluded.amount<10000000000"#,&[&auth::id()?,&a.org,&a.clinic,&patient,&credit]).await?!=1{return Err(Failure::Stale)}
    Ok(())
}

// The portal can spend existing credit only, never attest to an external payment.
pub(crate) async fn spend_credit(
    tx: &Transaction<'_>,
    a: &auth::Actor,
    patient: &str,
    id: &str,
    version: &str,
) -> Result<()> {
    let row=tx.query_opt(r#"SELECT (amount*100)::bigint,("paidAmount"*100)::bigint,xmin::text=$5 AND
 NOT EXISTS(SELECT FROM "ReceiptAllocation" WHERE "invoiceId"=$1 AND "treatmentServiceId" IS NOT NULL)
 FROM "Invoice" WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 AND "patientId"=$4 FOR UPDATE"#,&[&id,&a.org,&a.clinic,&patient,&version]).await?.ok_or(Failure::Forbidden)?;
    let (total, paid) = (row.get::<_, i64>(0), row.get::<_, i64>(1));
    if !row.get::<_, bool>(2) || total <= paid || paid < 0 {
        return Err(Failure::Stale);
    }
    let input = Input {
        patient: patient.into(),
        amount: total - paid,
        operation: Operation::Pay,
        nonce: auth::id()?,
        method: Some(Method::CreditBalance),
        invoice: Some(id.into()),
        paid: Some(paid),
        total: Some(total),
        due: None,
        service: None,
        remaining: None,
        issue: None,
    };
    let (_, _, no) = collect(tx, a, &input).await?;
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
 VALUES($1,$2,$3,'portal.credit_applied','Invoice',$4,jsonb_build_object('receiptId',$5::text,'receiptNo',$6::text,'amount',$7::bigint/100.0))"#,&[&auth::id()?,&a.org,&a.user,&id,&input.nonce,&no,&input.amount]).await?;
    Ok(())
}
