use super::{Failure, Result, Revision, Transaction, add_credit, auth};

pub(super) async fn save(tx: &Transaction<'_>, a: &auth::Actor, f: &Revision) -> Result<()> {
    let paid = f
        .amount
        .filter(|n| (1..=999_999_999_999).contains(n))
        .ok_or(Failure::Invalid)?;
    let keys: &[&(dyn tokio_postgres::types::ToSql + Sync)] =
        &[&f.invoice, &a.org, &a.clinic, &f.patient];
    let row=tx.query_opt(r#"SELECT "invoiceNo",xmin::text=$5 AND "paidAmount"=$6::bigint/100.0 AND amount>="paidAmount"
 AND status IN ('PAID','PARTIAL','OVERDUE') AND (status='PAID')=(amount="paidAmount")
 FROM "Invoice" WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 AND "patientId"=$4 FOR UPDATE"#,
 &[&f.invoice,&a.org,&a.clinic,&f.patient,&f.version,&paid]).await?.ok_or(Failure::Forbidden)?;
    let no: &str = row.get(0);
    if !row.get::<_,bool>(1) || !tx.query_one(r#"SELECT
  (SELECT coalesce(sum(amount),0)=$5::bigint/100.0 AND bool_and(amount>0 AND method NOT LIKE 'refund:%' AND method<>'void_reversal') FROM "Payment" WHERE "invoiceId"=$1)
  AND (SELECT coalesce(sum(amount),0)=$5::bigint/100.0 AND bool_and("organizationId"=$2 AND "clinicId"=$3 AND "patientId"=$4 AND "treatmentServiceId" IS NULL)
       FROM "ReceiptAllocation" WHERE "invoiceId"=$1)
  AND NOT EXISTS(SELECT FROM "InvoiceItem" WHERE "invoiceId"=$1 AND "treatmentServiceId" IS NOT NULL)"#,
 &[&f.invoice,&a.org,&a.clinic,&f.patient,&paid]).await?.get::<_,bool>(0){return Err(Failure::Stale)}
    // Lock in the same order as refunds, then re-read the ledger after any wait.
    let receipts = tx
        .query(
            r#"SELECT id FROM "Receipt" WHERE id IN
 (SELECT "receiptId" FROM "ReceiptAllocation" WHERE "invoiceId"=$1)
 AND "organizationId"=$2 AND "clinicId"=$3 AND "patientId"=$4 ORDER BY id COLLATE "C" FOR UPDATE"#,
            keys,
        )
        .await?;
    let rows = tx.query(include_str!("../refund.sql"), keys).await?;
    if receipts.len() != rows.len() || rows.iter().map(|r| r.get::<_, i64>(1)).sum::<i64>() != paid
    {
        return Err(Failure::Stale);
    }
    let mut ids = Vec::new();
    let mut shares = Vec::new();
    let mut bases = Vec::new();
    for r in &rows {
        let id: &str = r.get(0);
        let share: i64 = r.get(1);
        let base: i64 = r.get(2);
        let refunded: i64 = r.get(3);
        if share <= 0 || base < refunded {
            return Err(Failure::Stale);
        }
        let commissions=tx.query(r#"SELECT "organizationId"=$2 AND "clinicId"=$3 AND "patientId"=$4
 AND "baseAmount"*100=$5::bigint FROM "SourceCommissionAccrual" WHERE "receiptId"=$1 ORDER BY id FOR UPDATE"#,
 &[&id,&a.org,&a.clinic,&f.patient,&(base-refunded)]).await?;
        if commissions
            .iter()
            .any(|c| c.get::<_, Option<bool>>(0) != Some(true))
        {
            return Err(Failure::Stale);
        }
        if tx.execute(r#"UPDATE "Receipt" r SET "allocatedAmount"="allocatedAmount"-$2::bigint/100.0,
 "unallocatedAmount"="unallocatedAmount"+$2::bigint/100.0,"updatedAt"=now()
 WHERE r.id=$1 AND amount="allocatedAmount"+"unallocatedAmount" AND "allocatedAmount"*100>=$2::bigint
 AND "allocatedAmount"=(SELECT sum(l.amount) FROM "ReceiptAllocation" l WHERE l."receiptId"=r.id
 AND l."organizationId"=r."organizationId" AND l."clinicId"=r."clinicId" AND l."patientId"=r."patientId")"#,&[&id,&share]).await?!=1{return Err(Failure::Stale)}
        ids.push(id);
        shares.push(share);
        bases.push(base);
    }
    let released=tx.query_one(r#"WITH released AS (DELETE FROM "ReceiptAllocation" WHERE "invoiceId"=$1
 AND "organizationId"=$2 AND "clinicId"=$3 AND "patientId"=$4 AND "treatmentServiceId" IS NULL RETURNING amount)
 SELECT coalesce(sum(amount),0)=$5::bigint/100.0 FROM released"#,&[&f.invoice,&a.org,&a.clinic,&f.patient,&paid]).await?;
    if !released.get::<_, bool>(0) {
        return Err(Failure::Stale);
    }
    add_credit(tx, a, &f.patient, paid).await?;
    let reversal = auth::id()?;
    tx.execute(r#"INSERT INTO "Payment"(id,"invoiceId",amount,method,reference) VALUES($1,$2,-$3::bigint/100.0,'void_reversal',$4)"#,&[&reversal,&f.invoice,&paid,&no]).await?;
    tx.execute(
        r#"UPDATE "Invoice" SET status='VOID',"paidAmount"=0,"updatedAt"=now() WHERE id=$1"#,
        &[&f.invoice],
    )
    .await?;
    tx.execute(r#"WITH released AS (SELECT * FROM unnest($8::text[],$9::bigint[],$10::bigint[]) AS t(receipt,share,base))
 INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
 VALUES($1,$2,$3,'invoice.voided','Invoice',$4,jsonb_build_object('invoiceNo',$5::text,'reason',$6::text,
 'serviceAllocationsReleased',0,'paymentReversed',$7::bigint/100.0,'voidReversalPaymentId',$11::text,
 'invoiceVoidLedgerVersion',1,'commissionBasisLedgerVersion',1,'directReceiptAmountReleased',$7::bigint/100.0,
 'commissionBasisSnapshots',coalesce((SELECT jsonb_agg(jsonb_build_object('accrualId',c.id,'receiptId',receipt,'grossBase',base/100.0) ORDER BY c.id)
 FROM released JOIN "SourceCommissionAccrual" c ON c."receiptId"=receipt),'[]'::jsonb),
 'directReceiptReleases',(SELECT jsonb_agg(jsonb_build_object('receiptId',receipt,'amount',share/100.0) ORDER BY receipt) FROM released)))"#,
 &[&auth::id()?,&a.org,&a.user,&f.invoice,&no,&f.reason.trim(),&paid,&ids,&shares,&bases,&reversal]).await?;
    Ok(())
}
