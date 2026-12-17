use crate::language::text as t;
use crate::{Failure, HeaderMap, Markup, Pool, Result, State, auth, billing::exact, html, views};
use axum::extract::Query;

#[derive(serde::Deserialize, Default)]
#[serde(default)]
pub struct Period {
    from: String,
    to: String,
}

// Prisma's timestamp columns hold UTC without a zone. Construct [start, next midnight)
// in UTC once, so a report, its default dates and its totals share one DB snapshot.
const SUMMARY: &str = r#"WITH clock AS (
    SELECT now() AT TIME ZONE 'UTC' AS utc
), local_day AS (
    SELECT utc, (utc + interval '7 hours')::date AS today FROM clock
), requested AS (
    SELECT *,
      CASE WHEN $3::text ~ '^[0-9]{4}-[0-9]{2}-[0-9]{2}$' AND pg_input_is_valid($3,'date')
           THEN $3::text::date ELSE date_trunc('month',today::timestamp)::date END AS first_day,
      CASE WHEN $4::text ~ '^[0-9]{4}-[0-9]{2}-[0-9]{2}$' AND pg_input_is_valid($4,'date')
           THEN $4::text::date ELSE today END AS last_day
    FROM local_day
), period AS (
    SELECT utc, today, least(first_day,last_day) AS lo, greatest(first_day,last_day) AS hi
    FROM requested
), bounds AS (
    SELECT *, lo - interval '7 hours' AS invoice_start,
      (CASE WHEN $5::boolean THEN today ELSE lo END) - interval '7 hours' AS activity_start,
      hi + 1 - interval '7 hours' AS stop
    FROM period
)
SELECT to_char(lo,'YYYY-MM-DD') AS from_key, to_char(hi,'YYYY-MM-DD') AS to_key,
       to_char(hi,'DD/MM/YYYY') AS through_day, visits.*, receipts.*, invoices.*
FROM bounds b
CROSS JOIN LATERAL (
    SELECT count(*) AS visits,
      count(*) FILTER (WHERE a.status='IN_CHAIR') AS in_chair,
      count(*) FILTER (WHERE a.status = 'COMPLETED') AS completed,
      count(*) FILTER (WHERE a.status IN ('ARRIVED','IN_CHAIR')) AS active,
      count(*) FILTER (WHERE a.status IN ('CANCELLED','NO_SHOW')) AS missed
    FROM "Appointment" a JOIN "Patient" p ON p.id=a."patientId" AND p."organizationId"=$1
    WHERE a."clinicId"=$2 AND a."startsAt">=b.activity_start AND a."startsAt"<b.stop
) visits
CROSS JOIN LATERAL (
    SELECT (100*coalesce(sum(r.amount),0))::bigint AS collected
    FROM "Receipt" r JOIN "Patient" p ON p.id=r."patientId" AND p."organizationId"=$1
    WHERE r."organizationId"=$1 AND r."clinicId"=$2 AND r.method<>'credit_balance'
      AND r."receivedAt">=b.activity_start AND r."receivedAt"<b.stop
) receipts
CROSS JOIN LATERAL (
    SELECT (100*coalesce(sum(i.amount) FILTER (WHERE i."createdAt">=b.invoice_start AND i."createdAt"<b.stop),0))::bigint AS production,
      (100*coalesce(sum(greatest(i.amount-i."paidAmount",0)) FILTER (WHERE i.status<>'PAID'),0))::bigint AS outstanding,
      count(*) FILTER (WHERE i.status<>'PAID' AND i."dueDate"<b.utc) AS overdue
    FROM "Invoice" i JOIN "Patient" p ON p.id=i."patientId" AND p."organizationId"=$1
    WHERE i."organizationId"=$1 AND i."clinicId"=$2 AND i.status<>'VOID'
) invoices"#;

pub async fn index(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Query(period): Query<Period>,
) -> Result<Markup> {
    render(pool, headers, Some(period)).await
}

pub async fn dashboard(State(pool): State<Pool>, headers: HeaderMap) -> Result<Markup> {
    render(pool, headers, None).await
}

async fn render(pool: Pool, headers: HeaderMap, filter: Option<Period>) -> Result<Markup> {
    let db = pool.get().await?;
    let actor = auth::actor(&db, &headers).await?;
    if !actor.manages() {
        return Err(Failure::Forbidden);
    }
    let today = filter.is_none();
    let period = filter.unwrap_or_default();
    let row = db
        .query_one(
            &db.prepare_cached(SUMMARY).await?,
            &[&actor.org, &actor.clinic, &period.from, &period.to, &today],
        )
        .await?;
    let number = |key: &str| row.get::<_, i64>(key);
    let title = if today { "Hôm nay" } else { "Báo cáo" };
    let opening = if today {
        let appointments=db.prepare_cached(r#"SELECT p.id,p."fullName",a.reason,a.status::text,
          to_char(a."startsAt"+interval '7 hours','HH24:MI')
          FROM "Appointment" a JOIN "Patient" p ON p.id=a."patientId" AND p."organizationId"=$1 AND p."clinicId"=$2
          WHERE a."clinicId"=$2 AND a."startsAt">=$3::text::date-interval '7 hours'
            AND a."startsAt"<$3::text::date+interval '17 hours'
          ORDER BY a."startsAt",a.id LIMIT 6"#).await?;
        let work=db.prepare_cached(r#"SELECT w.title,to_char(w."dueAt"+interval '7 hours','DD/MM/YYYY')
          FROM "WorkItem" w LEFT JOIN "Patient" p ON p.id=w."patientId" AND p."organizationId"=$1 AND p."clinicId"=$2
          WHERE w."organizationId"=$1 AND w."clinicId"=$2 AND w.status='OPEN'
            AND (w."patientId" IS NULL OR p.id IS NOT NULL)
          ORDER BY w."dueAt",w."createdAt" DESC,w.id LIMIT 6"#).await?;
        let date = row.get::<_, &str>("to_key");
        let args: &[&(dyn tokio_postgres::types::ToSql + Sync)] =
            &[&actor.org, &actor.clinic, &date];
        let (visits, tasks) =
            tokio::try_join!(db.query(&appointments, args), db.query(&work, &args[..2]))?;
        html! {
          dl.day-pulse{
            @for (label,key) in [("Lịch hẹn hôm nay","visits"),("Đang trên ghế","in_chair"),("Lượt hẹn hoàn tất","completed")]{
                div{dt{(t(label))}dd{(number(key))}}
            }
          }
          div.day-work-grid{
            section.panel{
              div.day-heading{h2{(t("Lịch hẹn"))}a href="/schedule"{(t("Xem lịch hẹn")) " →"}}
              @if visits.is_empty(){small{(t("Chưa có lịch hẹn."))}}
              @for r in visits{
                form.day-row method="get" action="/journey"{
                    time{(r.get::<_,&str>(4))}
                    button name="patient" value=(r.get::<_,&str>(0)){(r.get::<_,&str>(1)) small{(r.get::<_,&str>(2))}}
                    small{(crate::schedule::state_label(r.get(3)))}
                }
              }
            }
            section.panel{
              div.day-heading{h2{(t("Công việc"))}a href="/tasks"{"Giao và theo dõi công việc →"}}
              @if tasks.is_empty(){small{(t("Chưa có công việc."))}}
              @for r in tasks{div.day-row{strong{(r.get::<_,&str>(0))}small{(r.get::<_,Option<&str>>(1).unwrap_or(""))}}}
            }
          }
        }
    } else {
        html! {}
    };
    let body = html! {
        (opening)
        @if !today {
            form.search method="get" action="/reports" {
                label { "Từ ngày" input type="date" name="from" value=(row.get::<_,&str>("from_key")); }
                label { "Đến ngày" input type="date" name="to" value=(row.get::<_,&str>("to_key")); }
                button { "Xem báo cáo" }
                a href="/reports" { "Từ đầu tháng" }
            }
        }
        div.split.daily-review[today] {
            @if !today{section.panel.stack {
                h2 { "Lịch hẹn" }
                @for (label, field) in [("Tổng số", "visits"), ("Đã đến hoặc đang điều trị", "active"),
                                        ("Hoàn tất", "completed"), ("Đã hủy hoặc vắng mặt", "missed")] {
                    div.amount { (label) strong { (number(field)) } }
                }
                a href="/schedule" { "Xem lịch hẹn" }
            }}
            section.panel.stack {
                h2 { "Tài chính" }
                div.amount {
                    @if today { "Doanh thu từ đầu tháng" } @else { "Doanh thu trong kỳ" }
                    strong { (exact(number("production"))) }
                }
                div.amount {
                    @if today { "Đã thu hôm nay" } @else { "Đã thu trong kỳ" }
                    strong { (exact(number("collected"))) }
                }
                small { "Tổng phiếu thu trước hoàn tiền, không tính phân bổ từ số dư." }
                dl {
                    div { dt { "Dư nợ hóa đơn mọi kỳ" } dd { (exact(number("outstanding"))) } }
                    div { dt { "Hóa đơn quá hạn" } dd { (number("overdue")) } }
                }
                a href="/billing" { "Xem thanh toán" }
            }
        }
        p { small { "Đến hết ngày " (row.get::<_,&str>("through_day")) " · Giờ Việt Nam (UTC+7)" } }
    };
    Ok(views::workspace(&actor, title, body))
}
