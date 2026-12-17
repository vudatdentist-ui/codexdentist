use crate::{Failure, HeaderMap, Markup, Pool, Result, State, auth, html, views};
use axum::extract::Query;
use tokio_postgres::{IsolationLevel, Row, types::ToSql};

#[derive(serde::Deserialize)]
pub struct Filter {
    #[serde(default)]
    q: String,
}

pub fn allowed(a: &auth::Actor) -> bool {
    a.manages() || a.roles.iter().any(|r| r == "FRONT_DESK")
}

// Historical movements and lots with stock remain relevant after an item is retired.
const SCOPE: &str = r#"
WITH items AS (
    SELECT i.id, i.name, i.code, i.unit, i.active, i."supplierId", i."clinicId",
           i."onHandQuantity" AS stock, i."minimumStock" AS minimum,
           i."minimumStock" > 0 AND i."onHandQuantity" <= i."minimumStock" AS low
    FROM "InventoryItem" i
    LEFT JOIN "InventorySupplier" s ON s.id = i."supplierId" AND s."organizationId" = $1
    WHERE i."organizationId" = $1 AND (i."clinicId" IS NULL OR i."clinicId" = $2)
      AND ($3 = '' OR strpos(lower(concat_ws(' ', i.name, i.code, i.sku, i.category, s.code, s.name)
          COLLATE "unicode"), lower($3 COLLATE "unicode")) > 0)
)
"#;

const STOCK: &str = r#"
SELECT id, name, code, unit, low, "clinicId" IS NULL AS shared,
       trim_scale(stock)::text AS qty, trim_scale(minimum)::text AS minimum,
       count(*) OVER () AS total, count(*) FILTER (WHERE low) OVER () AS low_count, count(*) FILTER (WHERE stock<=0) OVER () AS empty_count
FROM items WHERE active
ORDER BY low DESC, stock - minimum, code, id LIMIT 50"#;

const LOTS: &str = r#"
SELECT i.name, i.unit, l."lotNo", trim_scale(l."quantityOnHand")::text AS qty,
       to_char(d.expiry,'DD/MM/YYYY') AS day,
       d.expiry - (now() AT TIME ZONE 'Asia/Ho_Chi_Minh')::date AS days,
       count(*) OVER () AS total
FROM "InventoryLot" l JOIN items i ON i.id = l."itemId"
CROSS JOIN LATERAL (SELECT (l."expiresAt" AT TIME ZONE 'UTC' AT TIME ZONE 'Asia/Ho_Chi_Minh')::date AS expiry) d
WHERE l."organizationId" = $1 AND (l."clinicId" IS NULL OR l."clinicId" = $2)
  AND l."quantityOnHand" > 0 AND l."expiresAt" IS NOT NULL
ORDER BY l."expiresAt", l.id LIMIT 50"#;

const SUPPLIERS: &str = r#"
SELECT s.name, s.code, count(i.id) AS supplied,
       count(*) FILTER (WHERE i.low) AS low_count, count(*) OVER () AS total
FROM "InventorySupplier" s LEFT JOIN items i ON i."supplierId" = s.id AND i.active
WHERE s."organizationId" = $1 AND s.active
GROUP BY s.id
HAVING $3 = '' OR count(i.id) > 0
    OR strpos(lower(concat_ws(' ', s.code, s.name) COLLATE "unicode"), lower($3 COLLATE "unicode")) > 0
ORDER BY low_count DESC, s.name, s.id LIMIT 50"#;

const MOVEMENTS: &str = r#"
SELECT i.name, i.unit, m.type::text AS kind, trim_scale(m.quantity)::text AS qty,
       to_char(m."createdAt" AT TIME ZONE 'UTC' AT TIME ZONE 'Asia/Ho_Chi_Minh',
               'DD/MM/YYYY HH24:MI') AS recorded
FROM "InventoryMovement" m JOIN items i ON i.id = m."itemId"
WHERE m."organizationId" = $1 AND (m."clinicId" IS NULL OR m."clinicId" = $2)
ORDER BY m."createdAt" DESC, m.id DESC LIMIT 100"#;

pub fn movement(kind: &str) -> &str {
    match kind {
        "PURCHASE" => "Nhập mua",
        "TRANSFER_IN" => "Chuyển vào",
        "TRANSFER_OUT" => "Chuyển ra",
        "CONSUMPTION" => "Tiêu hao",
        "ADJUSTMENT" => "Điều chỉnh",
        "WASTE" => "Hủy hao",
        "RETURN" => "Trả hàng",
        other => other,
    }
}

fn quantity(r: &Row) -> Markup {
    html! { (r.get::<_, &str>("qty").replace('.', ",")) " " (r.get::<_, &str>("unit")) }
}

fn summary(rows: &[Row]) -> Markup {
    match rows.first().map(|r| r.get::<_, i64>("total")) {
        None => html! { p { "Không có kết quả." } },
        Some(n) if n > rows.len() as i64 => {
            html! { small { "Hiển thị " (rows.len()) " trong " (n) " kết quả" } }
        }
        Some(_) => html! {},
    }
}

pub async fn index(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Query(filter): Query<Filter>,
) -> Result<Markup> {
    let mut db = pool.get().await?;
    let actor = auth::actor(&db, &headers).await?;
    if !allowed(&actor) {
        return Err(Failure::Forbidden);
    }
    if filter.q.len() > 160 || filter.q.contains('\0') {
        return Err(Failure::Invalid);
    }
    let q = filter.q.trim();
    let tx = db
        .build_transaction()
        .read_only(true)
        .isolation_level(IsolationLevel::RepeatableRead)
        .start()
        .await?;
    let args: &[&(dyn ToSql + Sync)] = &[&actor.org, &actor.clinic, &q];
    let load = |suffix: &'static str| {
        let tx = &tx;
        async move {
            let statement = tx.prepare_cached(&format!("{SCOPE}{suffix}")).await?;
            tx.query(&statement, args).await
        }
    };
    let (stock, lots, suppliers, movements, choices) = crate::timed_read("stock",async { tokio::try_join!(
        load(STOCK),
        load(LOTS),
        load(SUPPLIERS),
        load(MOVEMENTS),
        async {
            let statement = tx.prepare_cached(r#"SELECT id,name FROM "InventorySupplier" WHERE active AND "organizationId"=$1 ORDER BY name"#).await?;
            tx.query(&statement, &[&actor.org]).await
        }
    ) }).await?;
    let orders = crate::stock::orders::panel(&tx, &actor, &choices).await?;
    tx.commit().await?;
    let low = stock.first().map_or(0, |r| r.get::<_, i64>("low_count"));
    Ok(views::workspace(
        &actor,
        "Vật tư và thiết bị",
        html! {
            (views::metrics([
                ("Mặt hàng",stock.first().map_or(0,|r|r.get("total"))),
                ("Cần bổ sung",low),
                ("Hết hàng",stock.first().map_or(0,|r|r.get("empty_count"))),
                ("Nhà cung cấp",suppliers.first().map_or(0,|r|r.get("total")))
            ]))
            div.pager{a href="/inventory/catalog"{"Danh mục kho và thiết bị"} a href="/inventory/catalog#equipment"{(crate::language::text("Thiết bị"))}}
            form.search method="get" action="/inventory" {
                input type="search" name="q" aria-label="Tìm vật tư" value=(q) placeholder="Tìm tên hoặc mã";
                button { "Tìm kiếm" }
                @if !q.is_empty() { a href="/inventory" { "Xóa lọc" } }
            }
            div.workbench{
                section.panel.list id="stock" data-tab=(crate::language::text("Tồn kho")) data-count=(stock.first().map_or(0,|r|r.get::<_,i64>("total"))){
                        h2 { "Tồn kho · " (low) " mặt hàng cần bổ sung" }
                        (summary(&stock))
                        @for r in stock {
                            div.item {
                                small { (r.get::<_, &str>("code")) @if r.get::<_, bool>("shared") { " · Kho chung" } }
                                b { (r.get::<_, &str>("name")) }
                                span.amount { (quantity(&r)) " · Tối thiểu " (r.get::<_, &str>("minimum").replace('.', ",")) }
                                @if r.get::<_, bool>("low") { strong { "Cần bổ sung" } }
                                @if !r.get::<_, bool>("shared"){form action="/inventory/catalog" method="get"{button name="item" value=(r.get::<_,&str>("id")){"Sửa vật tư"}}(crate::stock::movement(r.get("id"))?)}
                            }
                        }
                    }

                div.stack id="procurement" data-tab=(crate::language::text("Nhập hàng")){(orders)}
                div.split id="operations" data-tab=(crate::language::text("Lô & hạn dùng")){
                    section.panel.list {
                        h2 { "Hạn dùng các lô còn hàng" }
                        (summary(&lots))
                        @for r in lots {
                            div.item {
                                small { "Lô " (r.get::<_, &str>("lotNo")) " · " (quantity(&r)) }
                                b { (r.get::<_, &str>("name")) }
                                span.amount {
                                    (r.get::<_, &str>("day"))
                                    @match r.get::<_, i32>("days") {
                                        ..0 => strong { "Đã hết hạn" },
                                        0 => strong { "Hết hạn hôm nay" },
                                        days => span { "Còn " (days) " ngày" },
                                    }
                                }
                            }
                        }
                    }
                    section.panel.list {
                        h2 { "Biến động kho gần nhất" }
                        @if movements.is_empty() { p { "Không có kết quả." } }
                        @for r in movements {
                            div.item {
                                small { (r.get::<_, &str>("recorded")) }
                                b { (r.get::<_, &str>("name")) }
                                span.amount { (movement(r.get("kind"))) strong { (quantity(&r)) } }
                            }
                        }
                    }
                }
                div.stack id="settings" data-tab=(crate::language::text("Cài đặt")){
                    (crate::stock::setup(&choices)?)
                    section.panel.list {
                        h2 { "Nhà cung cấp" }
                        (summary(&suppliers))
                        @for r in suppliers {
                            div.item {
                                small { (r.get::<_, &str>("code")) }
                                b { (r.get::<_, &str>("name")) }
                                span { (r.get::<_, i64>("supplied")) " mặt hàng · " (r.get::<_, i64>("low_count")) " cần bổ sung" }
                            }
                        }
                    }
                }
            }
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inventory_requires_management_or_front_desk() {
        let mut actor = auth::Actor {
            user: String::new(),
            org: String::new(),
            clinic: String::new(),
            clinic_name: String::new(),
            display_name: String::new(),
            roles: vec!["DENTIST".into(), "BILLING".into()],
        };
        assert!(!allowed(&actor));
        for role in ["OWNER", "AREA_MANAGER", "CLINIC_MANAGER", "FRONT_DESK"] {
            actor.roles.push(role.into());
            assert!(allowed(&actor));
            actor.roles.pop();
        }
    }
}
