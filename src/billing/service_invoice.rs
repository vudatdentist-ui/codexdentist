use crate::language::text as t;
use crate::{
    Failure, Markup, Result, auth,
    billing::{Input, decimal, exact, number},
    html,
};
use tokio_postgres::{Client, Transaction};

const PENDING: &str = r#"SELECT s.id,s."serviceName",s."serviceCode",
 concat_ws(' - ',s."serviceCode",s."serviceName",coalesce(nullif(array_to_string(s.teeth,', '),''),s."targetSummary")),
 (sum(l.amount)*100)::bigint
 FROM "TreatmentService" s JOIN "ReceiptAllocation" l ON l."treatmentServiceId"=s.id
 JOIN "Receipt" r ON r.id=l."receiptId" AND r."organizationId"=$1 AND r."clinicId"=$2 AND r."patientId"=$3
 WHERE s."organizationId"=$1 AND s."clinicId"=$2 AND s."patientId"=$3 AND s.status<>'CANCELLED'
 AND l."organizationId"=$1 AND l."clinicId"=$2 AND l."patientId"=$3 AND l."invoiceId" IS NULL AND l."invoiceItemId" IS NULL
 AND ($4::text IS NULL OR s.id=$4) AND ($5::text IS NULL OR r.id=$5)
 GROUP BY s.id HAVING sum(l.amount)>0
 AND sum(l.amount)<=s."finalPrice"-coalesce((
 SELECT sum(t.amount) FROM "InvoiceItem" t JOIN "Invoice" i ON i.id=t."invoiceId"
 WHERE t."treatmentServiceId"=s.id AND i.status<>'VOID' AND i."organizationId"=$1
 AND i."clinicId"=$2 AND i."patientId"=$3),0)
 ORDER BY s."createdAt" DESC,s.id"#;

pub(super) async fn panel(db: &Client, a: &auth::Actor, patient: &str) -> Result<Markup> {
    let rows = db
        .query(
            PENDING,
            &[
                &a.org,
                &a.clinic,
                &patient,
                &None::<String>,
                &None::<String>,
            ],
        )
        .await?;
    Ok(html! {
    @if !rows.is_empty(){
    h3{(t("Đã thu, chưa xuất hóa đơn"))}
    @for r in rows{
    details.note{
    summary{(r.get::<_,&str>(1)) " · " (exact(r.get(4)))}
    form.stack method="post" action="/billing"{
    input type="hidden" name="operation" value="issue";
    input type="hidden" name="patient" value=(patient);
    input type="hidden" name="service" value=(r.get::<_,&str>(0));
    input type="hidden" name="nonce" value=(auth::id()?);
    input type="hidden" name="amount" value=(decimal(r.get::<_,i64>(4)));
    small{(r.get::<_,&str>(3)) (t(" · Dùng các phiếu thu đã có."))}
    button{(t("Xuất hóa đơn"))}
    }
    }
    }}
    })
}

// The caller holds the patient row lock until the receipt and invoice both commit.
pub(super) async fn issue(
    tx: &Transaction<'_>,
    a: &auth::Actor,
    f: &Input,
    new_receipt: Option<(i64, &str, &str)>,
) -> Result<()> {
    let service = f.service.as_deref().ok_or(Failure::Invalid)?;
    tx.query_opt(r#"SELECT id FROM "TreatmentService" WHERE id=$1 AND "organizationId"=$2 AND "clinicId"=$3 AND "patientId"=$4 FOR UPDATE"#,
 &[&service,&a.org,&a.clinic,&f.patient]).await?.ok_or(Failure::Forbidden)?;
    let receipt = new_receipt.map(|_| f.nonce.as_str());
    let row = tx
        .query_opt(
            PENDING,
            &[&a.org, &a.clinic, &f.patient, &service, &receipt],
        )
        .await?
        .ok_or(Failure::Stale)?;
    let (amount, method, reference) =
        new_receipt.unwrap_or((f.amount, "service_receipt", row.get(2)));
    if row.get::<_, i64>(4) != amount {
        return Err(Failure::Stale);
    }
    let invoice = if receipt.is_some() {
        auth::id()?
    } else {
        f.nonce.clone()
    };
    let item = auth::id()?;
    let no = number(tx, &a.org, "INV").await?;
    if tx.execute(r#"INSERT INTO "Invoice"(id,"organizationId","clinicId","patientId","invoiceNo",amount,"paidAmount",status,"dueDate","updatedAt")
 VALUES($1,$2,$3,$4,$5,$6::bigint/100.0,$6::bigint/100.0,'PAID',now(),now()) ON CONFLICT(id) DO NOTHING"#,
 &[&invoice,&a.org,&a.clinic,&f.patient,&no,&amount]).await?!=1{return Err(Failure::Stale)}
    tx.execute(r#"INSERT INTO "InvoiceItem"(id,"organizationId","clinicId","patientId","invoiceId","treatmentServiceId",description,quantity,"unitPrice",amount,"updatedAt")
 VALUES($1,$2,$3,$4,$5,$6,$7,1,$8::bigint/100.0,$8::bigint/100.0,now())"#,&[&item,&a.org,&a.clinic,&f.patient,&invoice,&service,&row.get::<_,&str>(3),&amount]).await?;
    let linked: bool = tx
        .query_one(
            r#"WITH linked AS (
 UPDATE "ReceiptAllocation" SET "invoiceId"=$1,"invoiceItemId"=$2,"updatedAt"=now()
 WHERE "organizationId"=$3 AND "clinicId"=$4 AND "patientId"=$5 AND "treatmentServiceId"=$6
 AND "invoiceId" IS NULL AND "invoiceItemId" IS NULL AND ($7::text IS NULL OR "receiptId"=$7)
 RETURNING amount) SELECT coalesce(sum(amount),0)=$8::bigint/100.0 FROM linked"#,
            &[
                &invoice, &item, &a.org, &a.clinic, &f.patient, &service, &receipt, &amount,
            ],
        )
        .await?
        .get(0);
    if !linked {
        return Err(Failure::Stale);
    }
    tx.execute(r#"INSERT INTO "Payment"(id,"invoiceId",amount,method,reference) VALUES($1,$2,$3::bigint/100.0,$4,$5)"#,&[&auth::id()?,&invoice,&amount,&method,&reference]).await?;
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
 VALUES($1,$2,$3,'service.invoice_issued','Invoice',$4,jsonb_build_object('invoiceNo',$5::text,'treatmentServiceId',$6::text,'serviceCode',$7::text,'amount',$8::bigint/100.0))"#,
 &[&auth::id()?,&a.org,&a.user,&invoice,&no,&service,&row.get::<_,&str>(2),&amount]).await?;
    Ok(())
}

pub(super) async fn void(tx: &Transaction<'_>, a: &auth::Actor, f: &super::Revision) -> Result<()> {
    let id = &f.invoice;
    let row=tx.query_opt(r#"SELECT i."invoiceNo",(i.amount*100)::bigint FROM "Invoice" i
 WHERE i.id=$1 AND i."organizationId"=$2 AND i."clinicId"=$3 AND i."patientId"=$4 AND i.xmin::text=$5
 AND i.status='PAID' AND i."paidAmount"=i.amount AND i.amount>0
 AND (SELECT sum(amount)=i.amount AND bool_and(amount>0 AND method NOT LIKE 'refund:%')
      FROM "Payment" WHERE "invoiceId"=i.id)
 AND (SELECT sum(amount)=i.amount FROM "InvoiceItem" WHERE "invoiceId"=i.id)
 AND (SELECT sum(amount)=i.amount FROM "ReceiptAllocation" WHERE "invoiceId"=i.id)
 FOR UPDATE"#,&[id,&a.org,&a.clinic,&f.patient,&f.version]).await?.ok_or(Failure::Stale)?;
    let no: &str = row.get(0);
    let amount: i64 = row.get(1);
    let released=tx.query_one(r#"WITH released AS (
 UPDATE "ReceiptAllocation" l SET "invoiceId"=NULL,"invoiceItemId"=NULL,"updatedAt"=now()
 FROM "InvoiceItem" t JOIN "TreatmentService" s ON s.id=t."treatmentServiceId","Receipt" r
 WHERE l."invoiceId"=$1 AND t."invoiceId"=$1 AND l."invoiceItemId"=t.id AND l."treatmentServiceId"=s.id
 AND l."receiptId"=r.id AND l."organizationId"=$2 AND l."clinicId"=$3 AND l."patientId"=$4
 AND t."organizationId"=$2 AND t."clinicId"=$3 AND t."patientId"=$4
 AND s."organizationId"=$2 AND s."clinicId"=$3 AND s."patientId"=$4
 AND r."organizationId"=$2 AND r."clinicId"=$3 AND r."patientId"=$4 RETURNING l.amount)
 SELECT count(*),coalesce(sum(amount),0)=$5::bigint/100.0 FROM released"#,&[id,&a.org,&a.clinic,&f.patient,&amount]).await?;
    if !released.get::<_, bool>(1) {
        return Err(Failure::Stale);
    }
    let reversal = auth::id()?;
    tx.execute(
        r#"INSERT INTO "Payment"(id,"invoiceId",amount,method,reference)
 VALUES($1,$2,-$3::bigint/100.0,'void_reversal',$4)"#,
        &[&reversal, id, &amount, &no],
    )
    .await?;
    tx.execute(
        r#"UPDATE "Invoice" SET status='VOID',"paidAmount"=0,"updatedAt"=now() WHERE id=$1"#,
        &[id],
    )
    .await?;
    tx.execute(r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId",metadata)
 VALUES($1,$2,$3,'invoice.voided','Invoice',$4,jsonb_build_object('invoiceNo',$5::text,'reason',$6::text,
 'serviceAllocationsReleased',$7::bigint,'paymentReversed',$8::bigint/100.0,'voidReversalPaymentId',$9::text,
 'invoiceVoidLedgerVersion',1,'commissionBasisLedgerVersion',1,'directReceiptAmountReleased',0,
 'commissionBasisSnapshots','[]'::jsonb,'directReceiptReleases','[]'::jsonb))"#,
 &[&auth::id()?,&a.org,&a.user,id,&no,&f.reason.trim(),&released.get::<_,i64>(0),&amount,&reversal]).await?;
    Ok(())
}
