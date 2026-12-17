use crate::{
    Failure, Form, HeaderMap, Markup, Pool, Redirect, Result, State, auth, html, intake::SOURCES,
    patients::money, views,
};
use axum::extract::Query;
use std::collections::HashMap;
use tokio_postgres::Transaction;

const PATH: &str = "/settings/commissions";
pub fn sources(current: &str) -> Markup {
    html! {label{(crate::language::text("Nguồn khách")) select name="source" required{
       option value=""{(crate::language::text("Chọn nguồn"))}
       @for (key,name) in SOURCES{option value=(key) selected[current==key]{(crate::language::text(name))}}
    }}}
}
fn label(key: &str) -> &str {
    SOURCES.iter().find(|(k, _)| *k == key).map_or(key, |v| v.1)
}

#[derive(serde::Deserialize, Default)]
#[serde(default)]
pub struct Filter {
    page: u32,
}
pub async fn index(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Query(filter): Query<Filter>,
) -> Result<Markup> {
    let db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.manages() {
        return Err(Failure::Forbidden);
    }
    if filter.page > 100000 {
        return Err(Failure::Invalid);
    }
    let policies=db.query(r#"SELECT id,xmin::text,source,name,"ownerLabel",trim_scale("ratePercent")::text,"fixedAmount"::bigint,"monthlyBudget"::bigint,notes,active
 FROM "SourceCommissionPolicy" WHERE "organizationId"=$1 ORDER BY active DESC,source"#,&[&a.org]).await?;
    let rows=db.query(r#"SELECT c.id,c.xmin::text,c.source,p."fullName",r."receiptNo",trim_scale(c."baseAmount")::text,c."commissionAmount"::bigint,c.status,
 to_char(c."earnedAt"+interval '7 hours','DD/MM/YYYY'),to_char(c."paidAt"+interval '7 hours','DD/MM/YYYY')
 FROM "SourceCommissionAccrual" c JOIN "Receipt" r ON r.id=c."receiptId" AND r."organizationId"=$1 AND r."clinicId"=$2 AND r."patientId"=c."patientId"
 JOIN "Patient" p ON p.id=c."patientId" AND p."organizationId"=$1 AND p."clinicId"=$2
 WHERE c."organizationId"=$1 AND c."clinicId"=$2 ORDER BY c."earnedAt" DESC,c.id LIMIT 41 OFFSET $3"#,&[&a.org,&a.clinic,&(40*i64::from(filter.page))]).await?;
    Ok(views::workspace(
        &a,
        "Hoa hồng nguồn khách",
        html! {
            (crate::settings::sections("/settings/commissions",crate::locations::allowed(&db,&a).await?))
           div.split{
            section.panel{
               h2{"Chính sách toàn hệ thống"}
               details.note{
                   summary{"Thêm chính sách"}
                   form.stack method="post" action=(PATH){
                       (sources(""))
                       label{"Tên chính sách" input name="name" required maxlength="150";}
                       label{"Người phụ trách" input name="owner" maxlength="150";}
                       label{"Tỷ lệ (%)" input type="number" name="rate" required min="0" max="100" step="0.01" value="0";}
                       label{"Cố định mỗi phiếu (₫)" input type="number" name="fixed" required min="0" max="9999999999" value="0";}
                       label{"Ngân sách tháng (₫)" input type="number" name="budget" min="0" max="9999999999";}
                       label{"Ghi chú" textarea name="notes" maxlength="500"{}}
                       button name="op" value="create"{"Lưu chính sách"}
                   }
               }
               @for r in policies{
                   @let active=r.get::<_,bool>(9);
                   details.note{
                       summary{(label(r.get(2))) " · " (r.get::<_,&str>(3)) @if !active{" · Tạm ngừng"}}
                       p{(r.get::<_,&str>(5)) "% + " (money(r.get(6)))}
                       @if let Some(owner)=r.get::<_,Option<&str>>(4){p{(owner)}}
                       @if let Some(budget)=r.get::<_,Option<i64>>(7){p{"Ngân sách tháng " (money(budget))}}
                       @if let Some(note)=r.get::<_,Option<&str>>(8){p{(note)}}
                       form method="post" action=(PATH){
                           input type="hidden" name="id" value=(r.get::<_,&str>(0));
                           input type="hidden" name="version" value=(r.get::<_,&str>(1));
                           button name="op" value="toggle"{@if active{"Tạm ngừng"}@else{"Áp dụng lại"}}
                       }
                   }
               }
            }
            section.panel{
               h2{"Hoa hồng tại chi nhánh"}
               p{"Tính trên khoản đã phân bổ sau hoàn tiền. Mỗi lần xử lý tối đa 1.000 phiếu thu."}
               form method="post" action=(PATH){button name="op" value="generate"{"Tính hoa hồng"}}
               @for r in rows.iter().take(40){
                 @let state=r.get::<_,&str>(7);
                 @let amount=r.get::<_,i64>(6);
                 details.note{
                   summary{(r.get::<_,&str>(3)) " · " (money(amount)) " · " (match state{"APPROVED"=>"Đã duyệt","PAID"=>"Đã chi","EARNED"=>"Chờ duyệt","VOID"=>"Đã hủy",s=>s})}
                   p{(r.get::<_,&str>(4)) " · " (r.get::<_,&str>(8)) " · " (label(r.get(2)))}
                   p{"Căn cứ tính " (r.get::<_,&str>(5)) " ₫"}
                   @if let Some(paid)=r.get::<_,Option<&str>>(9){small{"Ngày chi " (paid)}}
                   @if matches!(state,"APPROVED"|"EARNED"){
                     form.stack method="post" action=(PATH){
                       input type="hidden" name="id" value=(r.get::<_,&str>(0));
                       input type="hidden" name="version" value=(r.get::<_,&str>(1));
                       @if amount>0{
                           @if state=="EARNED"{button name="op" value="APPROVED"{"Duyệt"}}
                           @else{button name="op" value="PAID"{"Ghi nhận đã chi"}}
                       }
                       button name="op" value="VOID"{"Hủy khoản hoa hồng"}
                     }
                   }
                 }
               }
               form.pager method="get" action=(PATH){
                   @if filter.page>0{button name="page" value=(filter.page-1){"Trước"}}
                   @if rows.len()>40{button name="page" value=(filter.page+1){"Tiếp"}}
               }
            }
           }
        },
    ))
}

async fn generate(tx: &Transaction<'_>, a: &auth::Actor) -> Result<i64> {
    // Serialize with policy and source changes. Refunds lock the same receipt IDs in byte order.
    let mut count = 0;
    let mut cursor = String::new();
    loop {
        let rows=tx.query(r#"SELECT r.id,r."patientId",p.id,(r."allocatedAmount"*100)::bigint,
 (SELECT l."invoiceId" FROM "ReceiptAllocation" l WHERE l."receiptId"=r.id AND l."invoiceId" IS NOT NULL LIMIT 1)
 FROM "Receipt" r JOIN "Patient" t ON t.id=r."patientId" AND t."organizationId"=$1 AND t."clinicId"=$2
 JOIN "SourceCommissionPolicy" p ON p."organizationId"=$1 AND p.source=t."leadSource" AND p.active AND p.trigger='COLLECTION_RECEIVED'
 WHERE r."organizationId"=$1 AND r."clinicId"=$2 AND r."allocatedAmount">0
 AND NOT EXISTS(SELECT FROM "SourceCommissionAccrual" c WHERE c."receiptId"=r.id)
 AND r."allocatedAmount"=(SELECT sum(l.amount) FROM "ReceiptAllocation" l WHERE l."receiptId"=r.id AND l."organizationId"=$1 AND l."clinicId"=$2 AND l."patientId"=r."patientId")
 AND r.id COLLATE "C">$3
 ORDER BY r.id COLLATE "C" LIMIT 1000 FOR UPDATE OF r"#,&[&a.org,&a.clinic,&cursor]).await?;
        let Some(last) = rows.last() else { break };
        cursor = last.get(0);
        let more = rows.len() == 1000;
        let mut bases = HashMap::new();
        for row in rows {
            let receipt = row.get::<_, &str>(0);
            let patient = row.get::<_, &str>(1);
            let policy = row.get::<_, &str>(2);
            let (gross, refund) = if let Some(invoice) = row.get::<_, Option<&str>>(4) {
                if !bases.contains_key(receipt) {
                    for r in tx
                        .query(
                            include_str!("refund.sql"),
                            &[&invoice, &a.org, &a.clinic, &patient],
                        )
                        .await?
                    {
                        bases.insert(
                            r.get::<_, String>(0),
                            (r.get::<_, i64>(2), r.get::<_, i64>(3)),
                        );
                    }
                }
                *bases.get(receipt).ok_or(Failure::Stale)?
            } else {
                (row.get::<_, i64>(3), 0)
            };
            if gross < refund || refund < 0 {
                return Err(Failure::Stale);
            }
            if gross == refund {
                continue;
            }
            let id = auth::id()?;
            let n=tx.execute(r#"INSERT INTO "SourceCommissionAccrual"(id,"organizationId","clinicId","patientId","receiptId","policyId",source,"baseAmount","ratePercent","fixedAmount","commissionAmount","earnedAt","updatedAt")
        SELECT $1,$2,$3,$4,r.id,p.id,p.source,$7::bigint/100.0,p."ratePercent",p."fixedAmount",round($7::bigint*p."ratePercent"/10000+p."fixedAmount"),r."receivedAt",now()
        FROM "Receipt" r JOIN "SourceCommissionPolicy" p ON p.id=$6 AND p."organizationId"=$2
        WHERE r.id=$5 AND r."organizationId"=$2 AND r."clinicId"=$3 AND r."patientId"=$4
        AND round($7::bigint*p."ratePercent"/10000+p."fixedAmount")>0 ON CONFLICT DO NOTHING"#,&[&id,&a.org,&a.clinic,&patient,&receipt,&policy,&(gross-refund)]).await?;
            if n == 1 {
                tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
        VALUES($1,$2,$3,'source_commission.accrued','SourceCommissionAccrual',$4,jsonb_build_object('commissionBasisLedgerVersion',1,'commissionBasisSnapshots',jsonb_build_array(jsonb_build_object('accrualId',$4::text,'receiptId',$5::text,'grossBase',$6::bigint/100.0))))"#,
        &[&auth::id()?,&a.org,&a.user,&id,&receipt,&gross]).await?;
                count += 1;
                if count == 1000 {
                    break;
                }
            }
        }
        if !more || count == 1000 {
            break;
        }
    }
    Ok(count)
}

pub async fn save(
    State(pool): State<Pool>,
    headers: HeaderMap,
    Form(f): Form<HashMap<String, String>>,
) -> Result<Redirect> {
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !a.manages() {
        return Err(Failure::Forbidden);
    }
    let get = |k: &str| f.get(k).map_or("", |s| s.trim());
    let (op, source, version) = (get("op"), get("source"), get("version"));
    if matches!(op, "create" | "source") && !SOURCES.iter().any(|(k, _)| *k == source)
        || f.values()
            .any(|s| s.contains('\0') || s.chars().count() > 500)
    {
        return Err(Failure::Invalid);
    }
    let tx = db.transaction().await?;
    tx.query_one(
        "SELECT pg_advisory_xact_lock(hashtextextended($1,0))",
        &[&format!("source-commission/{}", a.org)],
    )
    .await?;
    let mut id = get("id").to_owned();
    let mut meta = serde_json::json!({"clinicId":a.clinic});
    let (entity, action, n) = match op {
        "source" => {
            id = get("patient").to_owned();
            if !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                || get("reason").is_empty()
                || get("reason").chars().count() > 300
            {
                return Err(Failure::Invalid);
            }
            let n=tx.execute(r#"UPDATE "Patient" SET "leadSource"=$4,"updatedAt"=now() WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 AND "leadSource"=$5 AND "leadSource"<>$4"#,&[&id,&a.org,&a.clinic,&source,&get("previous")]).await?;
            meta = serde_json::json!({"previousLeadSource":get("previous"),"leadSource":source,"reason":get("reason")});
            ("Patient", "patient.lead_source_updated", n)
        }
        "create" => {
            let number = |s: &str| {
                s.parse::<i64>()
                    .ok()
                    .filter(|v| (0..=9_999_999_999).contains(v))
                    .ok_or(Failure::Invalid)
            };
            let rate = crate::stock::units(get("rate"))?;
            let fixed = number(get("fixed"))?;
            let budget = (!get("budget").is_empty())
                .then(|| number(get("budget")))
                .transpose()?;
            if get("name").is_empty()
                || get("name").chars().count() > 150
                || get("owner").chars().count() > 150
                || rate > 10000
                || rate + fixed == 0
            {
                return Err(Failure::Invalid);
            }
            id = auth::id()?;
            let n=tx.execute(r#"INSERT INTO "SourceCommissionPolicy"(id,"organizationId",source,name,"ownerLabel","ratePercent","fixedAmount","monthlyBudget",notes,"updatedAt")
            VALUES($1,$2,$3,$4,nullif($5,''),$6::bigint/100.0,$7::bigint,$8::bigint,nullif($9,''),now()) ON CONFLICT DO NOTHING"#,
            &[&id,&a.org,&source,&get("name"),&get("owner"),&rate,&fixed,&budget,&get("notes")]).await?;
            (
                "SourceCommissionPolicy",
                "source_commission_policy.created",
                n,
            )
        }
        "toggle" => {
            let n=tx.execute(r#"UPDATE "SourceCommissionPolicy" SET active=NOT active,"updatedAt"=now() WHERE id=$1 AND "organizationId"=$2 AND xmin::text=$3"#,&[&id,&a.org,&version]).await?;
            (
                "SourceCommissionPolicy",
                "source_commission_policy.toggled",
                n,
            )
        }
        "generate" => {
            meta["created"] = generate(&tx, &a).await?.into();
            id = a.clinic.clone();
            ("Clinic", "source_commission.generated", 1)
        }
        "PAID" | "APPROVED" | "VOID" => {
            let n=tx.execute(r#"UPDATE "SourceCommissionAccrual" SET status=$4,"paidAt"=CASE WHEN $4='PAID' THEN now() END,"updatedAt"=now()
          WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 AND xmin::text=$5 AND "paidAt" IS NULL AND
          (($4='VOID' AND status IN ('APPROVED','EARNED')) OR ("commissionAmount">0 AND (($4='PAID' AND status='APPROVED') OR ($4='APPROVED' AND status='EARNED'))))"#,
          &[&id,&a.org,&a.clinic,&op,&version]).await?;
            (
                "SourceCommissionAccrual",
                match op {
                    "PAID" => "source_commission_accrual.paid",
                    "APPROVED" => "source_commission_accrual.approved",
                    _ => "source_commission_accrual.voided",
                },
                n,
            )
        }
        _ => return Err(Failure::Invalid),
    };
    if n != 1 {
        return Err(Failure::Stale);
    }
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata) VALUES($1,$2,$3,$4,$5,$6,$7::text::jsonb)"#,
 &[&auth::id()?,&a.org,&a.user,&action,&entity,&id,&meta.to_string()]).await?;
    tx.commit().await?;
    Ok(if op == "source" {
        Redirect::to(&format!("/patients?q={id}"))
    } else {
        Redirect::to(PATH)
    })
}
