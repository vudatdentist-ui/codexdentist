WITH matching AS NOT MATERIALIZED (
 SELECT p.id, p."fullName", p.phone, p."visitReason",p.gender,p."leadSource",c.city,
        extract(year from age((now() AT TIME ZONE 'Asia/Ho_Chi_Minh')::date,(p."dateOfBirth"+interval '7 hours')::date))::int years,
        to_char(p."dateOfBirth"+interval '7 hours', 'DD/MM/YYYY') dob
 FROM "Patient" p JOIN "Clinic" c ON c.id=p."clinicId" AND c."organizationId"=p."organizationId"
 WHERE p."organizationId"=$1 AND p."clinicId"=$2
   AND ($3='' OR cd_search.fold(p."fullName") LIKE cd_search.pattern(cd_search.fold($3)) OR p.phone LIKE cd_search.pattern($3) OR p.id=$3)
), location AS MATERIALIZED (
 SELECT CASE WHEN $6='' THEN $4::bigint
 ELSE (SELECT count(*)/50*50 FROM matching m JOIN matching chosen ON chosen.id=$6
       WHERE (m."fullName",m.id)<(chosen."fullName",chosen.id)) END AS skip
), page AS MATERIALIZED (
 SELECT m.*, (SELECT skip/50 FROM location) current_page FROM matching m
 ORDER BY m."fullName",m.id LIMIT 51 OFFSET (SELECT skip FROM location)
), service AS (
 SELECT s."patientId", s.id, s."finalPrice" price,
        s.status<>'CANCELLED' AND s."currentProgressPercent">0 started,
        greatest(sum(a.amount) FILTER (WHERE r.method='credit_balance'),0)
        + greatest(sum(a.amount) FILTER (WHERE r.method<>'credit_balance'),0) applied
 FROM page p JOIN "TreatmentService" s ON s."patientId"=p.id
 LEFT JOIN "ReceiptAllocation" a ON a."treatmentServiceId"=s.id AND a."organizationId"=$1
   AND a."clinicId"=$2 AND a."patientId"=p.id
 LEFT JOIN "Receipt" r ON r.id=a."receiptId" AND r."organizationId"=$1
   AND r."clinicId"=$2 AND r."patientId"=p.id
 WHERE $5 AND s."organizationId"=$1 AND s."clinicId"=$2 GROUP BY s.id
), totals AS (
 SELECT "patientId", coalesce(sum(price) FILTER (WHERE started),0) minimum,
        sum(least(price,applied)) paid
 FROM service GROUP BY "patientId"
), plans AS (
 SELECT t."patientId",round(avg(CASE t.status WHEN 'DRAFT' THEN 10 WHEN 'PRESENTED' THEN 25
          WHEN 'ACCEPTED' THEN 45 WHEN 'IN_PROGRESS' THEN 70 WHEN 'COMPLETED' THEN 100 ELSE 0 END))::int progress
 FROM "TreatmentPlan" t JOIN page p ON p.id=t."patientId" GROUP BY t."patientId"
), visits AS (
 SELECT a."patientId",
        max(a."startsAt") FILTER (WHERE a."startsAt"<now() AND a.status NOT IN ('CANCELLED','NO_SHOW')) past,
        min(a."startsAt") FILTER (WHERE a."startsAt">now() AND a.status IN ('REQUESTED','CONFIRMED')) future
 FROM "Appointment" a JOIN page p ON p.id=a."patientId" WHERE a."clinicId"=$2 GROUP BY a."patientId"
)
SELECT p.*, CASE WHEN $5 THEN (greatest(t.minimum-t.paid,0)*100)::bigint END due,
       (100*t.minimum)::bigint minimum, (100*t.paid)::bigint paid,
       to_char(v.past+interval '7 hours','DD/MM/YYYY HH24:MI') last_visit,
       coalesce(plans.progress,0) progress,
       to_char(v.future+interval '7 hours','DD/MM/YYYY HH24:MI') upcoming
FROM page p LEFT JOIN totals t ON t."patientId"=p.id
LEFT JOIN plans ON plans."patientId"=p.id LEFT JOIN visits v ON v."patientId"=p.id
ORDER BY p."fullName",p.id;
