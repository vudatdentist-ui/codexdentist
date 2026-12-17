-- Validate prior refunds before allocating another cent. Gross allocations never change.
WITH allocations AS (
    SELECT "receiptId" receipt,sum(amount) gross
    FROM "ReceiptAllocation" WHERE "invoiceId"=$1 GROUP BY "receiptId"
), related AS (
    SELECT "invoiceId" invoice FROM "ReceiptAllocation"
    WHERE "receiptId" IN (SELECT receipt FROM allocations) AND "invoiceId" IS NOT NULL
    UNION
    SELECT "entityId" FROM "AuditLog" a
    WHERE a."organizationId"=$2 AND a.action='invoice.refund_recorded' AND a."entityType"='Invoice'
      AND EXISTS(SELECT FROM allocations WHERE a.metadata->'refundShares' @> jsonb_build_array(jsonb_build_object('receiptId',receipt)))
), history AS (
    SELECT p.id,p."invoiceId" invoice,-p.amount amount,a.metadata
    FROM "Payment" p LEFT JOIN "AuditLog" a ON a."entityId"=p."invoiceId" AND a."organizationId"=$2
      AND a.action='invoice.refund_recorded' AND a."entityType"='Invoice' AND a.metadata->>'paymentId'=p.id
    WHERE p."invoiceId" IN (SELECT invoice FROM related) AND p.method LIKE 'refund:%'
), shares AS (
    SELECT h.id,h.invoice,s."receiptId" receipt,s.amount,b.amount base
    FROM history h CROSS JOIN LATERAL jsonb_to_recordset(h.metadata->'refundShares') s("receiptId" text,amount numeric)
    LEFT JOIN LATERAL jsonb_to_recordset(h.metadata->'receiptGrossBases') b("receiptId" text,amount numeric)
      ON b."receiptId"=s."receiptId"
), validated AS (
    SELECT NOT EXISTS(
        SELECT FROM history h WHERE (h.metadata->'refundLedgerVersion'='1'::jsonb
            AND h.amount>0 AND h.amount=(SELECT sum(s.amount) FROM shares s WHERE s.id=h.id)) IS NOT TRUE
    ) AND NOT EXISTS(
        SELECT FROM shares GROUP BY id,receipt
        HAVING count(*)<>1 OR receipt IS NULL OR receipt='' OR
            bool_and(coalesce(amount>0 AND amount=round(amount,2) AND base>=amount AND base=round(base,2),false)) IS NOT TRUE
    ) AND NOT EXISTS(
        SELECT FROM shares GROUP BY receipt HAVING min(base)<>max(base) OR sum(amount)>min(base)
    ) AND NOT EXISTS(
        SELECT FROM shares WHERE invoice=$1 AND receipt NOT IN (SELECT receipt FROM allocations)
    ) ok
), prior AS (
    SELECT receipt,sum(amount) refunded,sum(amount) FILTER(WHERE invoice=$1) returned,min(base) base
    FROM shares GROUP BY receipt
), snapshots AS (
    SELECT c."receiptId" receipt,min(s."grossBase") base,
      bool_and(coalesce(h.metadata->'commissionBasisLedgerVersion'='1'::jsonb
          AND s."receiptId"=c."receiptId" AND s."grossBase">=0 AND s."grossBase"=round(s."grossBase",2)
          AND (h.action='invoice.voided' OR (h."entityType"='SourceCommissionAccrual' AND h."entityId"=c.id)),false))
      AND min(s."grossBase")=max(s."grossBase") ok
    FROM "SourceCommissionAccrual" c JOIN "AuditLog" h ON h."organizationId"=$2
      AND h.action IN ('invoice.voided','source_commission.accrued')
      AND h.metadata->'commissionBasisSnapshots' @> jsonb_build_array(jsonb_build_object('accrualId',c.id))
    CROSS JOIN LATERAL jsonb_to_recordset(h.metadata->'commissionBasisSnapshots') s("accrualId" text,"receiptId" text,"grossBase" numeric)
    WHERE c."receiptId" IN (SELECT receipt FROM allocations) AND c.id=s."accrualId"
    GROUP BY c."receiptId"
)
SELECT a.receipt,((a.gross-coalesce(p.returned,0))*100)::bigint,
    (coalesce(p.base,s.base,r."allocatedAmount")*100)::bigint,
    (coalesce(p.refunded,0)*100)::bigint
FROM allocations a JOIN "Receipt" r ON r.id=a.receipt LEFT JOIN prior p ON p.receipt=a.receipt
LEFT JOIN snapshots s ON s.receipt=a.receipt
WHERE (SELECT ok FROM validated) AND (s.receipt IS NULL OR (s.ok AND (p.base IS NULL OR p.base=s.base)))
AND coalesce(p.base,s.base,r."allocatedAmount")<=r.amount AND r."organizationId"=$2 AND r."clinicId"=$3 AND r."patientId"=$4
ORDER BY a.receipt COLLATE "C"