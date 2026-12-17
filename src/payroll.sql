WITH period AS (
    SELECT "periodStart" lo,"periodEnd" hi FROM "PayrollRun" WHERE id=$3 AND "organizationId"=$1 AND "clinicId"=$2
    UNION ALL
    SELECT ($6::text||'-01')::date-interval '7 hours',
           ($6::text||'-01')::date+interval '1 month'-interval '7 hours 1 millisecond'
    WHERE $3 IS NULL
), policy AS (
    SELECT * FROM "PayrollPolicy" WHERE "organizationId"=$1 AND active
        AND (("clinicId"=$2 AND "scopeKey"=$2) OR ("clinicId" IS NULL AND "scopeKey"='all'))
    ORDER BY "clinicId" NULLS LAST LIMIT 1
), earnings AS (
    SELECT l."userId",sum(l.amount) commission,count(*) n,
        coalesce(sum(l.amount) FILTER (WHERE a.status IN ('APPROVED','PAID')),0) approved
    FROM "CompensationAccrualLine" l JOIN "CompensationAccrual" a ON a.id=l."accrualId"
    CROSS JOIN period
    WHERE a."organizationId"=$1 AND a."clinicId"=$2 AND l."organizationId"=$1 AND l."clinicId"=$2
        AND ((a."payrollRunId"=$3 AND l."payrollLineId" IS NULL)
          OR ($3 IS NULL AND l."userId"=$5 AND a.status<>'VOID' AND a."createdAt" BETWEEN lo AND hi))
    GROUP BY l."userId"
), days AS (
    SELECT "staffProfileId",count(DISTINCT ("clockInAt"+interval '7 hours')::date) worked
    FROM "AttendanceLog",period WHERE "organizationId"=$1 AND "clinicId"=$2 AND "clockInAt" BETWEEN lo AND hi
    GROUP BY "staffProfileId"
), staff AS (
    SELECT p.id,p."employeeCode",coalesce(e.commission,0) commission,coalesce(e.n,0) n,coalesce(e.approved,0) approved,
        CASE WHEN coalesce($4::boolean,k."includeBaseSalary",true) AND p.active AND u.active THEN coalesce(p."baseSalary",0) ELSE 0 END salary,
        coalesce(d.worked,0) worked,coalesce(k."standardWorkdays",26) standard,
        coalesce(k."insurancePercent",0) insurance,coalesce(k."taxPercent",0) tax,coalesce(k."otherDeductionAmount",0) other,
        coalesce(k."staffOverrides"->p.id,k."staffOverrides"->p."employeeCode",k."roleOverrides"->(u.role::text)) spec,
        CASE WHEN k."staffOverrides" ? p.id OR k."staffOverrides" ? p."employeeCode" THEN 'staff'
             WHEN k."roleOverrides" ? (u.role::text) THEN 'role' ELSE 'base' END source
    FROM "StaffProfile" p JOIN "User" u ON u.id=p."userId" AND u."organizationId"=$1
    LEFT JOIN earnings e ON e."userId"=u.id LEFT JOIN days d ON d."staffProfileId"=p.id LEFT JOIN policy k ON true
    WHERE p."organizationId"=$1 AND p."clinicId"=$2 AND (
        ($5::text IS NULL AND (e.n>0 OR ($4 AND p.active AND u.active))) OR
        (p."userId"=$5 AND u.active AND p.active))
), rates AS (
    SELECT *,coalesce((spec->>'standardWorkdays')::integer,standard) units,
        coalesce((spec->>'insurancePercent')::numeric,insurance) ins,
        coalesce((spec->>'taxPercent')::numeric,tax) rate,
        coalesce((spec->>'otherDeductionAmount')::numeric,other) fixed FROM staff
), gross AS (
    SELECT *,round(salary*least(worked,units)/units) base FROM rates
), deductions AS (
    SELECT *,round((base+commission)*rate/100) withholding,round((base+commission)*ins/100) premium FROM gross
), totals AS (
    SELECT *,least(base+commission,withholding+premium+fixed) withheld FROM deductions
)
