WITH rules AS (
    SELECT s.*,round(s."finalPrice" * $5::int / 100) earned,
        CASE WHEN s."compensationRuleId" IS NULL THEN 10 ELSE coalesce(d."percentOfService",0) END doctor,
        CASE WHEN s."compensationRuleId" IS NULL THEN 2 ELSE coalesce(a."percentOfService",0) END assistant,
        CASE WHEN s."compensationRuleId" IS NULL THEN 20 ELSE coalesce(c."sharePercent",0) END consult,
        CASE WHEN s."compensationRuleId" IS NULL THEN 50 ELSE coalesce(op."sharePercent",0) END operate,
        CASE WHEN s."compensationRuleId" IS NULL THEN 30 ELSE coalesce(h."sharePercent",0) END support,
        CASE WHEN s."compensationRuleId" IS NULL THEN 70 ELSE coalesce(p."sharePercent",0) END first_share,
        CASE WHEN s."compensationRuleId" IS NULL THEN 30 ELSE coalesce(q."sharePercent",0) END second_share,
        s."compensationRuleId" IS NULL OR h."fallbackRole" IS NOT NULL support_fallback,
        s."compensationRuleId" IS NULL OR coalesce(p."fallbackRole"='OPERATOR',false) first_fallback,
        s."compensationRuleId" IS NULL OR q."fallbackRole" IS NOT NULL second_fallback
    FROM "TreatmentService" s
    LEFT JOIN "ServiceCompensationRule" r ON r.id=s."compensationRuleId" AND r."organizationId"=$1
    LEFT JOIN "ServiceCompensationPoolRule" d ON d."ruleId"=r.id AND d.pool='DOCTOR'
    LEFT JOIN "ServiceCompensationPoolRule" a ON a."ruleId"=r.id AND a.pool='ASSISTANT'
    LEFT JOIN "ServiceCompensationShare" c ON c."poolRuleId"=d.id AND c.role='CONSULTANT'
    LEFT JOIN "ServiceCompensationShare" op ON op."poolRuleId"=d.id AND op.role='OPERATOR'
    LEFT JOIN "ServiceCompensationShare" h ON h."poolRuleId"=d.id AND h.role='CLINICAL_SUPPORT'
    LEFT JOIN "ServiceCompensationShare" p ON p."poolRuleId"=a.id AND p.role='ASSISTANT_PRIMARY'
    LEFT JOIN "ServiceCompensationShare" q ON q."poolRuleId"=a.id AND q.role='ASSISTANT_SECONDARY'
    WHERE s."organizationId"=$1 AND s."clinicId"=$2 AND s.id=$3
), pools AS (
    SELECT *,round(earned*doctor/100) d,round(earned*assistant/100) a FROM rules
), accrual AS (
    INSERT INTO "CompensationAccrual"(id,"organizationId","clinicId","treatmentServiceId","progressEventId","ruleId","ruleCode","ruleName","ruleVersion",
        "serviceAmount","earnedProgressPercent","doctorPoolAmount","assistantPoolAmount","totalAmount","ruleSnapshot","updatedAt")
    SELECT $6,$1,$2,$3,$4,"compensationRuleId","compensationRuleCode","compensationRuleName","compensationRuleVersion",
        "finalPrice",$5::int,d,a,d+a,jsonb_build_object(
        'doctorPoolPercent',doctor,'assistantPoolPercent',assistant,
        'doctorShares',jsonb_build_object('consultantPercent',consult,'operatorPercent',operate,'clinicalSupportPercent',support),
        'assistantShares',jsonb_build_object('primaryPercent',first_share,'secondaryPercent',second_share),
        'fallbackMissingClinicalSupportToOperator',support_fallback,
        'fallbackMissingAssistantPrimaryToOperator',first_fallback,
        'fallbackMissingAssistantSecondaryToPrimary',second_fallback),now()
    FROM pools WHERE d+a>0 RETURNING id
), inputs AS (
    SELECT *,nullif($9::text,'') helper,nullif($10::text,'') first_id,nullif($11::text,'') second_id FROM pools
)
INSERT INTO "CompensationAccrualLine"(id,"organizationId","clinicId","accrualId","userId",pool,role,"sharePercent",amount,"resolvedFromFallback","sourceRole","updatedAt")
SELECT accrual.id||'-'||v.role,$1,$2,accrual.id,v.staff,v.pool::"ServiceCompensationPool",v.role::"ServiceCompensationRole",
    v.share,round(v.base*v.share/100),v.source IS NOT NULL,v.source::"ServiceCompensationRole",now()
FROM inputs CROSS JOIN accrual CROSS JOIN LATERAL (VALUES
    ('DOCTOR','CONSULTANT',d,consult,$7::text,NULL),
    ('DOCTOR','OPERATOR',d,operate,$8::text,NULL),
    ('DOCTOR','CLINICAL_SUPPORT',d,support,coalesce(helper,CASE WHEN support_fallback THEN $8 END),
        CASE WHEN helper IS NULL THEN 'OPERATOR' END),
    ('ASSISTANT','ASSISTANT_PRIMARY',a,first_share,coalesce(first_id,second_id,CASE WHEN first_fallback THEN $8 END),
        CASE WHEN first_id IS NULL THEN CASE WHEN second_id IS NULL THEN 'OPERATOR' ELSE 'ASSISTANT_SECONDARY' END END),
    ('ASSISTANT','ASSISTANT_SECONDARY',a,second_share,coalesce(second_id,CASE WHEN second_fallback THEN coalesce(first_id,CASE WHEN first_fallback THEN $8 END) END),
        CASE WHEN second_id IS NULL THEN CASE WHEN first_id IS NULL THEN 'OPERATOR' ELSE 'ASSISTANT_PRIMARY' END END)
) v(pool,role,base,share,staff,source) WHERE v.staff IS NOT NULL;
