WITH oldest AS (
    SELECT DISTINCT ON (s."patientId") s."patientId", s.id, s."updatedAt",
        s."serviceCode",s."serviceName",s."currentProgressPercent"
    FROM "TreatmentService" s
    WHERE s."organizationId"=$1 AND s."clinicId"=$2 AND s.status IN ('PLANNED','IN_PROGRESS')
    ORDER BY s."patientId",s."updatedAt",s.id
), candidates AS MATERIALIZED (
    SELECT s.*,p."fullName",p.phone,p.email,
        (SELECT l.id FROM "CrmLead" l WHERE l."organizationId"=$1 AND l."clinicId"=$2
          AND l."patientId"=p.id ORDER BY l."updatedAt" DESC,l.id LIMIT 1) lead,
        now()+interval '24 hours' AS due
    FROM oldest s JOIN "Patient" p ON p.id=s."patientId" AND p."organizationId"=$1 AND p."clinicId"=$2
    WHERE NOT EXISTS(SELECT FROM "Appointment" WHERE "patientId"=p.id
        AND "startsAt">now() AND status NOT IN ('CANCELLED','NO_SHOW'))
    AND NOT EXISTS(SELECT FROM "CrmActivity" WHERE "organizationId"=$1 AND "patientId"=p.id
        AND type='FOLLOW_UP' AND "completedAt" IS NULL AND subject LIKE 'Recall:%')
    ORDER BY s."updatedAt",s.id LIMIT 300
), added AS (
    INSERT INTO "CrmLead"(id,"organizationId","clinicId","patientId","ownerId",status,source,
        name,phone,email,"campaignName","nextFollowUpAt","updatedAt")
    SELECT gen_random_uuid()::text,$1,$2,"patientId",$3,'RECALL','AUTO_RECALL',
        "fullName",phone,email,'Auto recall',due,now()
    FROM candidates WHERE lead IS NULL RETURNING id,"patientId"
), refreshed AS (
    UPDATE "CrmLead" l SET "nextFollowUpAt"=least(l."nextFollowUpAt",c.due),"updatedAt"=now()
    FROM candidates c WHERE l.id=c.lead AND l."organizationId"=$1 AND l."clinicId"=$2
        AND l."patientId"=c."patientId" RETURNING l.id,l."patientId"
)
INSERT INTO "CrmActivity"(id,"organizationId","clinicId","patientId","leadId","actorId",
    type,channel,subject,body,"dueAt",metadata,"updatedAt")
SELECT gen_random_uuid()::text,$1,$2,c."patientId",l.id,$3,'FOLLOW_UP','PHONE',
    concat('Recall: ',c."fullName"),concat(c."serviceCode",' · ',c."serviceName",' · ',c."currentProgressPercent",'%'),
    c.due,jsonb_build_object('source','AUTO_RECALL','treatmentServiceId',c.id),now()
FROM candidates c JOIN (SELECT * FROM added UNION ALL SELECT * FROM refreshed) l USING ("patientId")
