use crate::{
    Failure, Form, HeaderMap, Markup, Pool, Redirect, Result, State, auth, billing::exact, html,
    stock::units, views,
};
use axum::extract::Query;
pub const TITLE: &str = "Sổ thu chi";
const LEDGER: &str = include_str!("ledger.sql");

#[derive(serde::Deserialize, Default)]
#[serde(default)]
pub struct Filter {
    month: String,
    page: u32,
}
pub(crate) fn valid_month(s: &str) -> bool {
    s.len() == 7
        && s.is_ascii()
        && s[..4].bytes().all(|b| b.is_ascii_digit())
        && &s[..4] != "0000"
        && s.as_bytes()[4] == b'-'
        && matches!(s[5..].parse::<u8>(), Ok(1..=12))
        && s[5..].bytes().all(|b| b.is_ascii_digit())
}
fn kind(s: &str) -> &'static str {
    match s {
        "INCOME" => "Thu",
        "EXPENSE" => "Chi",
        "TRANSFER" => "Chuyển nội bộ",
        _ => "Khác",
    }
}

pub async fn index(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Query(f): Query<Filter>,
) -> Result<Markup> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.manages() {
        return Err(Failure::Forbidden);
    }
    let tx = db
        .build_transaction()
        .read_only(true)
        .isolation_level(tokio_postgres::IsolationLevel::RepeatableRead)
        .start()
        .await?;
    let today: String = tx
        .query_one(
            &tx.prepare_cached(
                "SELECT to_char(now() AT TIME ZONE 'Asia/Ho_Chi_Minh','YYYY-MM-DD')",
            )
            .await?,
            &[],
        )
        .await?
        .get(0);
    let month = if f.month.is_empty() {
        &today[..7]
    } else {
        &f.month
    };
    if !valid_month(month) {
        return Err(Failure::Invalid);
    }
    let summary = format!(
        r#"{LEDGER}, totals AS (
        SELECT coalesce(sum(amount) FILTER(WHERE kind='INCOME'),0) income,
               coalesce(sum(amount) FILTER(WHERE kind='EXPENSE'),0) expense,
               coalesce(sum(amount) FILTER(WHERE code='COLLECTIONS'),0) collections FROM ledger
    ), groups AS (SELECT code,sum(amount) amount FROM ledger GROUP BY code)
    SELECT (income*100)::bigint,(expense*100)::bigint,((income-expense)*100)::bigint,(collections*100)::bigint,c.code,c.name,c.kind,
        (coalesce(g.amount,0)*100)::bigint,coalesce(b."targetPercent",c."targetPercent")::text,
        coalesce(b."warningPercent",c."warningPercent")::text,b.revision,
        round(100*coalesce(g.amount,0)/nullif(collections,0),2)::text,
        CASE WHEN 100*g.amount>coalesce(b."warningPercent",c."warningPercent")*collections THEN 'Vượt ngưỡng cảnh báo'
             WHEN 100*g.amount>coalesce(b."targetPercent",c."targetPercent")*collections THEN 'Vượt mục tiêu' END
    FROM totals LEFT JOIN "AccountingCategory" c ON c."organizationId"=$1 AND c.active
        LEFT JOIN groups g ON g.code=c.code
        LEFT JOIN LATERAL (SELECT CASE WHEN t."clinicId" IS NOT NULL THEN t.xmin::text END revision,t."targetPercent",t."warningPercent" FROM "AccountingBudgetTarget" t
            WHERE t."categoryId"=c.id AND t."organizationId"=$1 AND (t."clinicId"=$2 OR t."clinicId" IS NULL)
              AND t."periodMonth"=$3 ORDER BY t."clinicId" NULLS LAST,t."updatedAt" DESC,t.id LIMIT 1) b ON true
    ORDER BY c."sortOrder",c.code"#
    );
    let list = format!(
        r#"{LEDGER} SELECT to_char(day+interval '7 hours','DD/MM/YYYY'),label,(amount*100)::bigint,kind FROM ledger
        ORDER BY day DESC,origin,key LIMIT 41 OFFSET $4"#
    );
    let (categories, rows) = crate::timed_read("ledger", async {
        tokio::try_join!(
            async {
                tx.query(
                    &tx.prepare_cached(&summary).await?,
                    &[&a.org, &a.clinic, &month],
                )
                .await
            },
            async {
                tx.query(
                    &tx.prepare_cached(&list).await?,
                    &[&a.org, &a.clinic, &month, &(40 * i64::from(f.page))],
                )
                .await
            }
        )
    })
    .await?;
    tx.commit().await?;
    let first = categories.first().ok_or(Failure::Database)?;
    let active = first.get::<_, Option<&str>>(4).is_some();
    Ok(views::workspace(
        &a,
        TITLE,
        html! {
            form.search method="get" action="/accounting"{
                label{"Tháng" input type="month" name="month" value=(month) required;}
                button{"Xem sổ"}
            }
            p{"Bao gồm các khoản chung của tổ chức. Chuyển nội bộ không tính vào thu chi."}
            dl.metrics{@for (i,label) in [(0,"Tổng thu"),(3,"Trong đó thu bệnh nhân"),(1,"Tổng chi"),(2,"Chênh lệch thu chi")]{
                        div{dt{(label)}dd{(exact(first.get(i)))}}
                    }}
            @if active{
                        details.new-entry data-dialog=(crate::language::text("Đóng")){summary{"Ghi khoản thu chi"}
                            form.stack method="post" action="/accounting"{
                                input type="hidden" name="id" value=(auth::id()?);
                                label{"Danh mục" select name="code" required{
                                    option value=""{"Chọn danh mục"}
                                    @for r in &categories{
                                        option value=(r.get::<_,&str>(4)){(kind(r.get(6))) " · " (r.get::<_,&str>(5))}
                                    }
                                }}
                                label{"Ngày giao dịch" input type="date" name="date" value=[today.starts_with(month).then_some(&today)] required;}
                                label{"Số tiền (₫)" input type="number" min="0.01" max="9999999999.99" step="0.01" name="amount" required;}
                                @for (k,label) in [("description","Nội dung"),("vendor","Đối tác"),("method","Phương thức"),("reference","Mã tham chiếu")]{
                                    label{(label) input name=(k) maxlength="500" required[k=="description"];}
                                }
                                button name="action" value="entry"{"Ghi sổ"}
                            }
                        }
            }
            div.workbench{
                section.panel.stack id="pnl" data-tab=(crate::language::text("P&L tháng")){
                    h2{"Tổng hợp tháng " (month)}
                    @if active{
                        @for r in &categories{
                            div.item{
                                small{(kind(r.get(6)))}
                                b{(r.get::<_,&str>(5))}
                                span{(exact(r.get(7)))}
                                @if let Some(w)=r.get::<_,Option<&str>>(12){strong{(w)}}
                            }
                        }
                    }@else{
                        form method="post" action="/accounting"{button name="action" value="init"{"Khởi tạo danh mục thu chi"}}
                    }
                }
                section.panel id="ledger" data-tab=(crate::language::text("Sổ thu chi")) data-selected[f.page>0] data-count=(rows.len().min(40)){
                    h2{"Giao dịch"}
                    @if rows.is_empty(){p{"Chưa có giao dịch trong tháng."}}
                    @for r in rows.iter().take(40){
                        div.item{small{(r.get::<_,&str>(0)) " · " (kind(r.get(3)))}b{(exact(r.get(2)))}p{(r.get::<_,&str>(1))}}
                    }
                    form.pager method="get" action="/accounting#ledger"{
                        input type="hidden" name="month" value=(month);
                        @if f.page>0{button name="page" value=(f.page-1){"Trang trước"}}
                        @if rows.len()>40{button name="page" value=(f.page+1){"Trang sau"}}
                    }
                }
                section.panel.stack id="budget" data-tab=(crate::language::text("Ngân sách")){
                    @if !active{p{"Chưa khởi tạo danh mục thu chi."}}@else{
                        h2{"Ngân sách chi nhánh"}
                        small{"Tỷ lệ so với tiền thu bệnh nhân"}
                        @for r in categories.iter().filter(|r|r.get::<_,&str>(6)=="EXPENSE"){
                            details.note{
                                summary{(r.get::<_,&str>(5)) " · " (exact(r.get(7))) @if let Some(p)=r.get::<_,Option<&str>>(11){" · " (p) "%"}}
                                @if let Some(w)=r.get::<_,Option<&str>>(12){b{(w)}}
                                form.stack method="post" action="/accounting"{
                                    input type="hidden" name="id" value=(auth::id()?);
                                    input type="hidden" name="month" value=(month);
                                    input type="hidden" name="code" value=(r.get::<_,&str>(4));
                                    input type="hidden" name="previous" value=(r.get::<_,Option<&str>>(10).unwrap_or_default());
                                    @for (k,label,col) in [("target","Mục tiêu (%)",8),("warning","Cảnh báo (%)",9)]{
                                        label{(label) input type="number" min="0" max="100" step="0.01" name=(k) value=[r.get::<_,Option<&str>>(col)] required[col==8];}
                                    }
                                    button name="action" value="budget"{"Lưu ngân sách"}
                                }
                            }
                        }
                    }
                }
            }
        },
    ))
}

#[derive(serde::Deserialize, Default)]
#[serde(default)]
pub struct Entry {
    action: String,
    id: String,
    code: String,
    date: String,
    amount: String,
    description: String,
    vendor: String,
    method: String,
    reference: String,
    month: String,
    previous: String,
    target: String,
    warning: String,
}
pub(crate) fn percent(s: &str) -> Result<i64> {
    let n = units(&s.replace(',', "."))?;
    if n > 10000 {
        return Err(Failure::Invalid);
    }
    Ok(n)
}
pub async fn save(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<Entry>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.manages() {
        return Err(Failure::Forbidden);
    }
    let tx = db.transaction().await?;
    if f.action != "init" && (f.id.len() != 64 || !f.id.bytes().all(|b| b.is_ascii_hexdigit())) {
        return Err(Failure::Invalid);
    }
    let (event, entity, id, month) = match f.action.as_str() {
        "init" => {
            if tx
                .execute(include_str!("categories.sql"), &[&a.org])
                .await?
                == 0
            {
                tx.rollback().await?;
                return Ok(Redirect::to("/accounting"));
            }
            (
                "accounting.categories_initialized",
                "Organization",
                a.org.clone(),
                "",
            )
        }
        "entry" => {
            let amount = units(&f.amount)?;
            if !(1..=999_999_999_999).contains(&amount)||f.description.trim().is_empty()||
            [&f.description,&f.vendor,&f.method,&f.reference].iter().any(|s|s.chars().count()>500)||
            !tx.query_one(r#"SELECT $1::text ~ '^[0-9]{4}-[0-9]{2}-[0-9]{2}$' AND pg_input_is_valid($1,'date')"#,&[&f.date]).await?.get::<_,bool>(0){return Err(Failure::Invalid)}
            let category=tx.query_opt(r#"SELECT id,kind FROM "AccountingCategory" WHERE "organizationId"=$1 AND code=$2 AND active AND kind IN ('INCOME','EXPENSE','TRANSFER')"#,&[&a.org,&f.code]).await?.ok_or(Failure::Forbidden)?;
            let count=tx.execute(r#"INSERT INTO "AccountingEntry"(id,"organizationId","clinicId","categoryId",kind,amount,"occurredAt",description,vendor,"paymentMethod",reference,"createdById","updatedAt")
                VALUES($1,$2,$3,$4,$5,$6::bigint/100.0,$7::text::date-interval '7 hours',$8,nullif($9,''),nullif($10,''),nullif($11,''),$12,now()) ON CONFLICT DO NOTHING"#,
                &[&f.id,&a.org,&a.clinic,&category.get::<_,&str>(0),&category.get::<_,&str>(1),&amount,&f.date,&f.description.trim(),&f.vendor.trim(),&f.method.trim(),&f.reference.trim(),&a.user]).await?;
            if count != 1 {
                return Err(Failure::Stale);
            }
            (
                "accounting.entry_created",
                "AccountingEntry",
                f.id,
                &f.date[..7],
            )
        }
        "budget" => {
            if !valid_month(&f.month) {
                return Err(Failure::Invalid);
            }
            let target = percent(&f.target)?;
            let warning = (!f.warning.is_empty())
                .then(|| percent(&f.warning))
                .transpose()?;
            let cat=tx.query_opt(r#"SELECT id FROM "AccountingCategory" WHERE "organizationId"=$1 AND code=$2 AND active AND kind='EXPENSE'"#,&[&a.org,&f.code]).await?.ok_or(Failure::Forbidden)?;
            let category = cat.get::<_, &str>(0);
            let row = if f.previous.is_empty() {
                tx.query_opt(r#"INSERT INTO "AccountingBudgetTarget"(id,"organizationId","clinicId","categoryId","periodMonth","targetPercent","warningPercent","updatedAt")
                    VALUES($1,$2,$3,$4,$5,$6::bigint/100.0,$7::bigint/100.0,now()) ON CONFLICT DO NOTHING RETURNING id"#,
                    &[&f.id,&a.org,&a.clinic,&category,&f.month,&target,&warning]).await?
            } else {
                tx.query_opt(r#"UPDATE "AccountingBudgetTarget" SET "targetPercent"=$6::bigint/100.0,"warningPercent"=$7::bigint/100.0,"updatedAt"=now()
                    WHERE xmin::text=$1 AND "organizationId"=$2 AND "clinicId"=$3 AND "categoryId"=$4 AND "periodMonth"=$5 RETURNING id"#,
                    &[&f.previous,&a.org,&a.clinic,&category,&f.month,&target,&warning]).await?
            };
            (
                "accounting.budget_target_updated",
                "AccountingBudgetTarget",
                row.ok_or(Failure::Stale)?.get(0),
                f.month.as_str(),
            )
        }
        _ => return Err(Failure::Invalid),
    };
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
        VALUES($1,$2,$3,$4,$5,$6,jsonb_build_object('clinicId',$7::text,'periodMonth',$8::text,'categoryCode',$9::text))"#,&[&auth::id()?,&a.org,&a.user,&event,&entity,&id,&a.clinic,&month,&f.code]).await?;
    tx.commit().await?;
    Ok(Redirect::to(&format!("/accounting?month={month}")))
}
