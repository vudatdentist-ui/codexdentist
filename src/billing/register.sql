WITH calendar AS (
    SELECT now() AT TIME ZONE 'Asia/Ho_Chi_Minh' AS local_now
), dates AS (
    SELECT CASE $4::text
        WHEN 'today' THEN date_trunc('day',local_now)
        WHEN 'week' THEN date_trunc('week',local_now)
        WHEN 'last_week' THEN date_trunc('week',local_now)-interval '1 week'
        WHEN 'month' THEN date_trunc('month',local_now)
        WHEN 'last_month' THEN date_trunc('month',local_now)-interval '1 month'
    END AS first_day
    FROM calendar
), bounds AS (
    SELECT first_day - interval '7 hours' AS lo,
           first_day + CASE
               WHEN $4='today' THEN interval '1 day'
               WHEN $4 IN ('week','last_week') THEN interval '1 week'
               ELSE interval '1 month' END - interval '7 hours' AS hi
    FROM dates
), scoped AS (
    SELECT i.id,i."invoiceNo",i."patientId",i."createdAt",i."dueDate",p."fullName",
        i.amount,i."paidAmount", {status} AS state,
        EXISTS (SELECT 1 FROM "InvoiceItem" x
            WHERE x."invoiceId"=i.id AND x."organizationId"=$1 AND x."clinicId"=$2
            AND x."patientId"=p.id AND x."treatmentServiceId" IS NOT NULL) AS linked
    FROM "Invoice" i JOIN "Patient" p ON p.id=i."patientId" AND p."organizationId"=$1 AND p."clinicId"=$2
    CROSS JOIN bounds
    WHERE i."organizationId"=$1 AND i."clinicId"=$2
    AND ($3='' OR strpos(lower(concat_ws(' ',i."invoiceNo",p."fullName",p.phone)),lower($3))>0
        OR EXISTS (SELECT 1 FROM "InvoiceItem" x
            WHERE x."invoiceId"=i.id AND x."organizationId"=$1 AND x."clinicId"=$2 AND x."patientId"=p.id
            AND strpos(lower(x.description),lower($3))>0))
    AND (lo IS NULL OR ($4<>'today' AND (
        (i."createdAt">=lo AND i."createdAt"<hi) OR (i."dueDate">=lo AND i."dueDate"<hi)))
        OR EXISTS (SELECT 1 FROM "Appointment" a WHERE a."patientId"=p.id AND a."clinicId"=$2
            AND a."startsAt">=lo AND a."startsAt"<hi
            AND CASE WHEN $4='today' THEN a.status IN ('ARRIVED','IN_CHAIR','COMPLETED')
                ELSE a.status NOT IN ('CANCELLED','NO_SHOW') END))
), classified AS (
    SELECT *, ARRAY[true,linked,NOT linked,
        state IN ('Open','Partial','Overdue') AND amount>"paidAmount",
        state='Overdue',state='Partial',state='Paid',state='Void'] AS filters
    FROM scoped
), totals AS (
    SELECT ARRAY[count(*),count(*) FILTER (WHERE filters[2]),count(*) FILTER (WHERE filters[3]),
        count(*) FILTER (WHERE filters[4]),count(*) FILTER (WHERE filters[5]),count(*) FILTER (WHERE filters[6]),
        count(*) FILTER (WHERE filters[7]),count(*) FILTER (WHERE filters[8])] AS counts FROM classified
), selected AS (
    SELECT * FROM classified WHERE filters[$5::integer] ORDER BY "createdAt" DESC,id LIMIT 25 OFFSET $6
)
SELECT counts,id,"invoiceNo","patientId","fullName",state,linked,
    to_char("dueDate"+interval '7 hours','DD/MM/YYYY') AS due,
    to_char("createdAt"+interval '7 hours','DD/MM/YYYY') AS issued,
    (amount*100)::bigint AS total,("paidAmount"*100)::bigint AS paid
FROM totals LEFT JOIN selected ON true ORDER BY "createdAt" DESC,id
