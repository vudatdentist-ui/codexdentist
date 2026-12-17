WITH profile AS (
    SELECT id,"fullName" FROM "Patient" WHERE id=$3 AND "organizationId"=$1 AND "clinicId"=$2
), invoices AS (
    SELECT i.id,i."invoiceNo",i."createdAt",i.amount FROM "Invoice" i
    JOIN profile p ON p.id=i."patientId"
    WHERE i."organizationId"=$1 AND i."clinicId"=$2 AND i.status NOT IN ('VOID','DRAFT')
), receipts AS (
    SELECT r.id,r."receiptNo",r."receivedAt",r.amount,r.method FROM "Receipt" r
    JOIN profile p ON p.id=r."patientId" WHERE r."organizationId"=$1 AND r."clinicId"=$2
), allocations AS (
    SELECT a."invoiceId",a."treatmentServiceId",a.amount FROM "ReceiptAllocation" a
    JOIN receipts r ON r.id=a."receiptId"
    WHERE a."organizationId"=$1 AND a."clinicId"=$2 AND a."patientId"=$3
), billed AS (
    SELECT x."treatmentServiceId" service,sum(x.amount) amount FROM "InvoiceItem" x
    JOIN invoices i ON i.id=x."invoiceId"
    WHERE x."organizationId"=$1 AND x."clinicId"=$2 AND x."patientId"=$3
    GROUP BY x."treatmentServiceId"
),
-- A payment may mirror a receipt, including older rows linked only by receipt number.
payment_sources AS (
    SELECT y.id,y."paidAt",i."invoiceNo",y.amount,y.method,i.id invoice,
        (y.method IN ('credit_balance','service_receipt') OR EXISTS(
            SELECT 1 FROM receipts r WHERE r."receiptNo"=y.reference
        )) mirrored
    FROM "Payment" y JOIN invoices i ON i.id=y."invoiceId"
    WHERE y.method<>'void_reversal'
), payments AS (
    SELECT y.*,
        coalesce(sum(y.amount) FILTER(WHERE y.amount>0 AND NOT mirrored) OVER (
            PARTITION BY invoice ORDER BY y."paidAt",y.id ROWS UNBOUNDED PRECEDING),0) cumulative,
        greatest(0,coalesce(a.covered,0)-coalesce(sum(y.amount) FILTER(
            WHERE y.amount>0 AND mirrored) OVER (PARTITION BY invoice),0)) covered
    FROM payment_sources y
    LEFT JOIN (SELECT "invoiceId",sum(amount) covered FROM allocations GROUP BY "invoiceId") a
      ON a."invoiceId"=y.invoice
), events(stamp,kind,id,label,delta) AS (
    SELECT "createdAt",1,id,"invoiceNo",amount FROM invoices
    UNION ALL
    SELECT s."createdAt",2,s.id,concat(s."serviceCode",' · ',s."serviceName"),s."finalPrice"-coalesce(b.amount,0)
    FROM "TreatmentService" s JOIN profile p ON p.id=s."patientId"
    LEFT JOIN billed b ON b.service=s.id
    WHERE s."organizationId"=$1 AND s."clinicId"=$2 AND s.status<>'CANCELLED'
      AND s."finalPrice">coalesce(b.amount,0)
      AND (s."currentProgressPercent">0 OR EXISTS(SELECT FROM allocations WHERE "treatmentServiceId"=s.id))
    UNION ALL
    SELECT "receivedAt",3,id,"receiptNo",-amount FROM receipts WHERE method<>'credit_balance'
    UNION ALL
    SELECT "paidAt",4,id,"invoiceNo",-least(amount,cumulative-covered) FROM payments
    WHERE amount>0 AND cumulative>covered AND NOT mirrored
    UNION ALL
    SELECT "paidAt",5,id,"invoiceNo",-amount FROM payments WHERE amount<0
), lines AS (
    SELECT *,sum(delta) OVER (ORDER BY stamp,kind,id ROWS UNBOUNDED PRECEDING) running
    FROM events
), page AS (
    SELECT * FROM lines ORDER BY stamp DESC,kind DESC,id DESC LIMIT 26 OFFSET $4
)
SELECT p."fullName", (coalesce((SELECT sum(delta) FROM events),0)*100)::bigint balance,
       to_char(stamp+interval '7 hours','DD/MM/YYYY HH24:MI') moment,kind,label,
       (delta*100)::bigint change,(running*100)::bigint running
FROM profile p LEFT JOIN page ON true ORDER BY stamp DESC,kind DESC,page.id DESC
