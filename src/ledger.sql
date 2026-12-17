WITH bounds AS (
    SELECT ($3::text||'-01')::date - interval '7 hours' AS start_at,
           ($3::text||'-01')::date + interval '1 month' - interval '7 hours' AS end_at
), ledger(code,kind,amount,day,label,origin,key) AS (
    SELECT c.code,e.kind,e.amount,e."occurredAt",concat_ws(' · ',e.description,e.vendor,e."paymentMethod",e.reference),'manual',e.id
    FROM "AccountingEntry" e JOIN "AccountingCategory" c ON c.id=e."categoryId" AND c."organizationId"=$1
    CROSS JOIN bounds WHERE e."organizationId"=$1 AND (e."clinicId"=$2 OR e."clinicId" IS NULL)
        AND e."occurredAt">=start_at AND e."occurredAt"<end_at
    UNION ALL
    SELECT 'COLLECTIONS','INCOME',r.amount,r."receivedAt",'Phiếu thu '||r."receiptNo",'receipt',r.id
    FROM "Receipt" r CROSS JOIN bounds WHERE r."organizationId"=$1 AND r."clinicId"=$2
        AND r.method<>'credit_balance' AND r."receivedAt">=start_at AND r."receivedAt"<end_at
    UNION ALL
    SELECT 'CLINICAL_PAYROLL','EXPENSE',p."netAmount",p."paidAt",'Trả lương','payroll',p.id
    FROM "PayrollRun" p CROSS JOIN bounds WHERE p."organizationId"=$1 AND (p."clinicId"=$2 OR p."clinicId" IS NULL)
        AND p.status='PAID' AND p."paidAt">=start_at AND p."paidAt"<end_at
    UNION ALL
    SELECT 'SUPPLIES','EXPENSE',(a.metadata->>'amount')::numeric,(a.metadata->>'occurredAt')::timestamp,
           'Nhập hàng '||o."poNo",'purchase',o.id
    FROM "AuditLog" a JOIN "PurchaseOrder" o ON o.id=a."entityId" AND o."organizationId"=$1 AND o."clinicId"=$2 CROSS JOIN bounds
    WHERE a."organizationId"=$1 AND a."entityType"='PurchaseOrder' AND a.action='inventory.opening_receipt'
        AND (a.metadata->>'occurredAt')::timestamp>=start_at AND (a.metadata->>'occurredAt')::timestamp<end_at
    UNION ALL
    SELECT 'SUPPLIES','EXPENSE',m.quantity*m."unitCost",m."createdAt",
           'Nhập hàng '||o."poNo",'purchase',m.id
    FROM "InventoryMovement" m JOIN "PurchaseOrder" o ON o.id=m."referenceId" AND o."organizationId"=$1 CROSS JOIN bounds
    WHERE m."organizationId"=$1 AND m."clinicId"=$2 AND (o."clinicId" IS NULL OR o."clinicId"=$2)
        AND m.type='PURCHASE' AND m."referenceType"='PurchaseOrder' AND m."unitCost" IS NOT NULL
        AND m."createdAt">=start_at AND m."createdAt"<end_at
    UNION ALL
    SELECT 'SUPPLIES','EXPENSE',sum(l."receivedQuantity"*l."unitCost"),coalesce(o."receivedAt",o."updatedAt"),
           'Nhập hàng '||o."poNo",'purchase',o.id
    FROM "PurchaseOrder" o JOIN "PurchaseOrderLine" l ON l."purchaseOrderId"=o.id CROSS JOIN bounds
    WHERE o."organizationId"=$1 AND (o."clinicId"=$2 OR o."clinicId" IS NULL)
        AND (o.status='PARTIAL' OR (o.status='RECEIVED' AND o."receivedAt" IS NOT NULL))
        AND coalesce(o."receivedAt",o."updatedAt")>=start_at AND coalesce(o."receivedAt",o."updatedAt")<end_at
        AND NOT EXISTS(SELECT FROM "InventoryMovement" m WHERE m."referenceType"='PurchaseOrder' AND m."referenceId"=o.id
            AND m."organizationId"=$1 AND m.type='PURCHASE' AND m."unitCost" IS NOT NULL)
    GROUP BY o.id
)