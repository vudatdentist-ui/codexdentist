use crate::{Failure, Form, HeaderMap, Pool, Redirect, Result, State, auth};

pub fn allowed(a: &auth::Actor) -> bool {
    a.roles
        .iter()
        .any(|r| matches!(r.as_str(), "OWNER" | "AREA_MANAGER" | "BILLING"))
}

#[derive(serde::Deserialize)]
pub struct Refund {
    invoice: String,
    patient: String,
    version: String,
    nonce: String,
    #[serde(deserialize_with = "crate::billing::hundredths")]
    amount: i64,
    method: String,
    reference: Option<String>,
}

// Largest remainder in hundredths of a dong. The input order is the stable tie breaker.
fn allocate(capacities: &[i64], total: i64, requested: i64) -> Result<Vec<i64>> {
    if requested <= 0
        || requested > total
        || capacities.iter().any(|n| *n < 0)
        || capacities.iter().try_fold(0i64, |s, n| s.checked_add(*n)) != Some(total)
    {
        return Err(Failure::Stale);
    }
    let mut shares = Vec::new();
    let mut rank = Vec::new();
    for (i, n) in capacities.iter().enumerate() {
        let product = i128::from(requested) * i128::from(*n);
        shares.push((product / i128::from(total)) as i64);
        rank.push((-(product % i128::from(total)), i));
    }
    rank.sort_unstable();
    let extra = requested - shares.iter().sum::<i64>();
    for (_, index) in rank.into_iter().take(extra as usize) {
        shares[index] += 1
    }
    Ok(shares)
}

pub async fn save(
    State(pool): State<Pool>,
    headers: HeaderMap,
    form: std::result::Result<Form<Refund>, axum::extract::rejection::FormRejection>,
) -> Result<Redirect> {
    let Form(f) = form.map_err(|_| Failure::Invalid)?;
    let mut db = pool.get().await?;
    let a = auth::actor(&db, &headers).await?;
    if !allowed(&a) {
        return Err(Failure::Forbidden);
    }
    let reference = f
        .reference
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if f.nonce.len() != 64
        || !f.nonce.bytes().all(|b| b.is_ascii_hexdigit())
        || !f
            .patient
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        || !(1..=999_999_999_999).contains(&f.amount)
        || !matches!(f.method.as_str(), "cash" | "card" | "bank_transfer")
        || reference.is_some_and(|s| s.chars().count() > 150)
    {
        return Err(Failure::Invalid);
    }
    let redirect = Redirect::to(&format!("/billing?q={}&id={}", f.patient, f.patient));
    let tx = db.transaction().await?;
    tx.query_opt(r#"SELECT id FROM "Patient" WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 FOR UPDATE"#,&[&f.patient,&a.org,&a.clinic]).await?.ok_or(Failure::Forbidden)?;
    let bill=tx.query_opt(r#"SELECT "invoiceNo",("paidAmount"*100)::bigint,xmin::text=$5 AND status IN ('PAID','PARTIAL','OVERDUE')
        FROM "Invoice" WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 AND "patientId"=$4 FOR UPDATE"#,
        &[&f.invoice,&a.org,&a.clinic,&f.patient,&f.version]).await?.ok_or(Failure::Forbidden)?;
    let paid = bill.get::<_, i64>(1);
    if let Some(previous) = tx
        .query_opt(
            r#"SELECT (metadata->>'requestedAmount')::numeric=$4::bigint/100.0
        AND metadata->>'method'=$5 AND (metadata->>'reference') IS NOT DISTINCT FROM $6::text
        FROM "AuditLog" WHERE "organizationId"=$1 AND "entityId"=$2 AND "entityType"='Invoice'
        AND action='invoice.refund_recorded' AND metadata->>'idempotencyKey'=$3"#,
            &[
                &a.org, &f.invoice, &f.nonce, &f.amount, &f.method, &reference,
            ],
        )
        .await?
    {
        if previous.get::<_, Option<bool>>(0) != Some(true) {
            return Err(Failure::Stale);
        }
        tx.rollback().await?;
        return Ok(redirect);
    }
    if !bill.get::<_, bool>(2) || paid < f.amount {
        return Err(Failure::Stale);
    }
    let keys: &[&(dyn tokio_postgres::types::ToSql + Sync)] =
        &[&f.invoice, &a.org, &a.clinic, &f.patient];
    if tx.query_one(r#"SELECT EXISTS(SELECT FROM "ReceiptAllocation" WHERE "invoiceId"=$1 AND
        ("treatmentServiceId" IS NOT NULL OR "organizationId"<>$2 OR "clinicId"<>$3 OR "patientId"<>$4))
        OR (SELECT coalesce(sum(amount),0)*100 FROM "Payment" WHERE "invoiceId"=$1)<>$5::bigint"#,
        &[&f.invoice,&a.org,&a.clinic,&f.patient,&paid]).await?.get::<_,bool>(0){return Err(Failure::Stale)}
    let receipts=tx.query(r#"SELECT id FROM "Receipt" WHERE id IN
        (SELECT "receiptId" FROM "ReceiptAllocation" WHERE "invoiceId"=$1)
        AND "organizationId"=$2 AND "clinicId"=$3 AND "patientId"=$4 ORDER BY id COLLATE "C" FOR UPDATE"#,keys).await?;
    let rows = tx.query(include_str!("refund.sql"), keys).await?;
    if rows.len() != receipts.len() {
        return Err(Failure::Stale);
    }
    let capacities: Vec<i64> = rows.iter().map(|r| r.get(1)).collect();
    let amounts = allocate(&capacities, paid, f.amount)?;
    let mut ids = Vec::new();
    let mut shares = Vec::new();
    let mut bases = Vec::new();
    for (r, share) in rows.iter().zip(amounts) {
        if share == 0 {
            continue;
        }
        let id = r.get::<_, &str>(0);
        let gross = r.get::<_, i64>(2);
        let refunded = r.get::<_, i64>(3);
        if gross < refunded + share {
            return Err(Failure::Stale);
        }
        let commissions=tx.query(r#"SELECT id,("baseAmount"*100)::bigint=$2::bigint
            AND status<>'PAID' AND "paidAt" IS NULL AND "organizationId"=$3 AND "clinicId"=$4 AND "patientId"=$5
            AND "commissionAmount"=CASE WHEN "baseAmount">0 THEN greatest(round("baseAmount"*"ratePercent"/100+"fixedAmount"),0) ELSE 0 END
            FROM "SourceCommissionAccrual" WHERE "receiptId"=$1 ORDER BY id FOR UPDATE"#,
            &[&id,&(gross-refunded),&a.org,&a.clinic,&f.patient]).await?;
        for c in commissions {
            if !c.get::<_, bool>(1) {
                return Err(Failure::Stale);
            }
            tx.execute(r#"UPDATE "SourceCommissionAccrual" SET "baseAmount"=$2::bigint/100.0,
                status=CASE WHEN $2::bigint=0 THEN 'VOID' WHEN status='APPROVED' THEN 'EARNED' ELSE status END,
                "commissionAmount"=CASE WHEN $2::bigint=0 THEN 0 ELSE greatest(round($2::bigint*"ratePercent"/10000+"fixedAmount"),0) END,
                "updatedAt"=now() WHERE id=$1"#,&[&c.get::<_,&str>(0),&(gross-refunded-share)]).await?;
        }
        ids.push(id);
        shares.push(share);
        bases.push(gross);
    }
    tx.execute(
        r#"UPDATE "Receipt" SET "updatedAt"=now() WHERE id=ANY($1)"#,
        &[&ids],
    )
    .await?;
    let payment = auth::id()?;
    tx.execute(r#"INSERT INTO "Payment"(id,"invoiceId",amount,method,reference) VALUES($1,$2,-$3::bigint/100.0,'refund:'||$4,$5)"#,
        &[&payment,&f.invoice,&f.amount,&f.method,&reference]).await?;
    tx.execute(r#"UPDATE "Invoice" SET "paidAmount"="paidAmount"-$2::bigint/100.0,
        status=CASE WHEN "paidAmount"=$2::bigint/100.0 THEN 'OPEN' ELSE 'PARTIAL' END::"InvoiceStatus","updatedAt"=now() WHERE id=$1"#,&[&f.invoice,&f.amount]).await?;
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
        SELECT $1,$2,$3,'invoice.refund_recorded','Invoice',$4,jsonb_build_object(
            'invoiceNo',$5::text,'amount',$6::bigint/100.0,'requestedAmount',$6::bigint/100.0,'method',$7::text,'reference',$8::text,
            'refundLedgerVersion',1,'paymentId',$9::text,'idempotencyKey',$10::text,
            'refundShares',jsonb_agg(jsonb_build_object('receiptId',receipt,'amount',round(share/100.0,2)) ORDER BY pos),
            'receiptGrossBases',jsonb_agg(jsonb_build_object('receiptId',receipt,'amount',round(base/100.0,2)) ORDER BY pos))
        FROM unnest($11::text[],$12::bigint[],$13::bigint[]) WITH ORDINALITY AS x(receipt,share,base,pos)"#,
        &[&auth::id()?,&a.org,&a.user,&f.invoice,&bill.get::<_,&str>(0),&f.amount,&f.method,&reference,&payment,&f.nonce,&ids,&shares,&bases]).await?;
    tx.commit().await?;
    Ok(redirect)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn conserves_every_cent() {
        for a in 0..10 {
            for b in 0..10 {
                for n in 1..=a + b {
                    let v = allocate(&[a, b], a + b, n).unwrap();
                    assert!(v[0] <= a && v[1] <= b);
                    assert_eq!(v.iter().sum::<i64>(), n);
                }
            }
        }
        assert_eq!(allocate(&[1, 1], 2, 1).unwrap(), [1, 0]);
        assert!(allocate(&[1, 2], 4, 1).is_err());
    }
}
