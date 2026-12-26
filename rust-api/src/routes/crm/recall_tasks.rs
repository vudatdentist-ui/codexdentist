//! Follow-up calls for patients whose treatment is unfinished and who have nothing booked. Staff
//! ask for them from the CRM screen, and a scheduled job asks for them for every clinic.

use crate::csv::csv_number;
use crate::db::{
    AuditLogEntry, generate_id, lock_resources_ordered, to_utc_primitive, write_audit_log,
};
use crate::error::ApiResult;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use time::{Duration, OffsetDateTime, PrimitiveDateTime};
use tokio_postgres::Transaction;

/// For whom the calls are made. Only the given clinics' patients get one.
#[derive(Clone, Copy)]
pub(crate) struct RecallRequest<'a> {
    pub(crate) organization_id: &'a str,
    pub(crate) clinic_ids: &'a [String],
    pub(crate) actor_id: Option<&'a str>,
    pub(crate) ip_address: Option<&'a str>,
}

struct UnfinishedTreatment {
    service_id: String,
    service_code: String,
    service_name: String,
    progress_percent: f64,
    patient_id: String,
    patient_name: String,
    patient_phone: String,
    patient_email: Option<String>,
    clinic_id: String,
}

/// Creates at most one call for each patient and returns how many were created.
pub(crate) async fn create_recall_tasks(
    tx: &Transaction<'_>,
    request: RecallRequest<'_>,
) -> ApiResult<usize> {
    if request.clinic_ids.is_empty() {
        return Ok(0);
    }
    let now = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now);
    let due_at = to_utc_primitive(now + Duration::hours(24));

    lock_resources_ordered(tx, &[("crm_recall", request.organization_id)]).await?;
    let treatments = load_unfinished_treatments(tx, request).await?;
    if treatments.is_empty() {
        return Ok(0);
    }
    let mut patient_ids: Vec<&str> = treatments.iter().map(|t| t.patient_id.as_str()).collect();
    patient_ids.sort_unstable();
    patient_ids.dedup();

    let mut not_needed = load_patients_with_plans(tx, request, &patient_ids, now_p).await?;
    let leads = load_open_leads(tx, request, &patient_ids).await?;

    let mut created_count = 0;
    for treatment in &treatments {
        if !not_needed.insert(treatment.patient_id.clone()) {
            continue;
        }
        let lead_id = match leads.get(&treatment.patient_id) {
            Some(existing) => existing.clone(),
            None => insert_recall_lead(tx, request, treatment, due_at, now_p).await?,
        };
        insert_recall_call(tx, request, treatment, &lead_id, due_at, now_p).await?;
        created_count += 1;
    }

    write_audit_log(
        tx,
        AuditLogEntry {
            organization_id: request.organization_id,
            actor_id: request.actor_id,
            action: "crm.recall_tasks_generated",
            entity_type: "CrmActivity",
            entity_id: Some(request.organization_id),
            ip_address: request.ip_address,
            metadata: Some(json!({
                "createdCount": created_count,
                "clinicIds": request.clinic_ids,
            })),
        },
    )
    .await?;
    Ok(created_count)
}

async fn load_unfinished_treatments(
    tx: &Transaction<'_>,
    request: RecallRequest<'_>,
) -> ApiResult<Vec<UnfinishedTreatment>> {
    let rows = tx
        .query(
            r#"SELECT
                 ts."id",
                 ts."serviceCode",
                 ts."serviceName",
                 ts."currentProgressPercent"::float8,
                 p."id",
                 p."fullName",
                 p."phone",
                 p."email",
                 p."clinicId"
               FROM "TreatmentService" ts
               JOIN "Patient" p ON p."id" = ts."patientId"
               WHERE ts."organizationId" = $1
                 AND ts."clinicId" = ANY($2)
                 AND p."organizationId" = $1
                 AND p."clinicId" = ANY($2)
                 AND ts."status" IN (
                   'PLANNED'::"TreatmentServiceStatus",
                   'IN_PROGRESS'::"TreatmentServiceStatus"
                 )
               ORDER BY ts."updatedAt" ASC
               LIMIT 300"#,
            &[&request.organization_id, &request.clinic_ids],
        )
        .await?;
    Ok(rows
        .into_iter()
        .map(|row| UnfinishedTreatment {
            service_id: row.get(0),
            service_code: row.get(1),
            service_name: row.get(2),
            progress_percent: row.get(3),
            patient_id: row.get(4),
            patient_name: row.get(5),
            patient_phone: row.get(6),
            patient_email: row.get(7),
            clinic_id: row.get(8),
        })
        .collect())
}

/// Patients who already have an appointment ahead or a recall that nobody has made yet.
async fn load_patients_with_plans(
    tx: &Transaction<'_>,
    request: RecallRequest<'_>,
    patient_ids: &[&str],
    now: PrimitiveDateTime,
) -> ApiResult<HashSet<String>> {
    let booked = tx
        .query(
            r#"SELECT DISTINCT a."patientId"
               FROM "Appointment" a
               JOIN "Patient" p ON p."id" = a."patientId"
               WHERE a."patientId" = ANY($1)
                 AND p."organizationId" = $2
                 AND a."startsAt" > $3
                 AND a."status" NOT IN (
                   'CANCELLED'::"AppointmentStatus",
                   'NO_SHOW'::"AppointmentStatus"
                 )"#,
            &[&patient_ids, &request.organization_id, &now],
        )
        .await?;
    let recalled = tx
        .query(
            r#"SELECT DISTINCT "patientId"
               FROM "CrmActivity"
               WHERE "organizationId" = $1
                 AND "patientId" = ANY($2)
                 AND "type" = 'FOLLOW_UP'::"CrmActivityType"
                 AND "completedAt" IS NULL
                 AND "subject" LIKE 'Recall:%'"#,
            &[&request.organization_id, &patient_ids],
        )
        .await?;
    Ok(booked
        .iter()
        .chain(&recalled)
        .map(|row| row.get(0))
        .collect())
}

async fn load_open_leads(
    tx: &Transaction<'_>,
    request: RecallRequest<'_>,
    patient_ids: &[&str],
) -> ApiResult<HashMap<String, String>> {
    let rows = tx
        .query(
            r#"SELECT "patientId", "id"
               FROM "CrmLead"
               WHERE "organizationId" = $1
                 AND "patientId" = ANY($2)
                 AND "clinicId" = ANY($3)
                 AND "status" NOT IN ('CONVERTED'::"LeadStatus", 'LOST'::"LeadStatus")"#,
            &[&request.organization_id, &patient_ids, &request.clinic_ids],
        )
        .await?;
    Ok(rows.iter().map(|row| (row.get(0), row.get(1))).collect())
}

async fn insert_recall_lead(
    tx: &Transaction<'_>,
    request: RecallRequest<'_>,
    treatment: &UnfinishedTreatment,
    due_at: PrimitiveDateTime,
    now: PrimitiveDateTime,
) -> ApiResult<String> {
    let id = generate_id("lead_")?;
    let note = format!(
        "Auto recall from treatment service {}",
        treatment.service_code
    );
    tx.execute(
        r#"INSERT INTO "CrmLead"
                    ("id", "organizationId", "clinicId", "patientId", "ownerId",
                     "status", "source", "name", "phone", "email", "campaignName",
                     "nextFollowUpAt", "note", "createdAt", "updatedAt")
                   VALUES (
                     $1, $2, $3, $4, $5,
                     'RECALL'::"LeadStatus", 'AUTO_RECALL', $6, $7, $8, 'Auto recall',
                     $9, $10, $11, $11
                   )"#,
        &[
            &id,
            &request.organization_id,
            &treatment.clinic_id,
            &treatment.patient_id,
            &request.actor_id,
            &treatment.patient_name,
            &treatment.patient_phone,
            &treatment.patient_email,
            &due_at,
            &note,
            &now,
        ],
    )
    .await?;
    Ok(id)
}

async fn insert_recall_call(
    tx: &Transaction<'_>,
    request: RecallRequest<'_>,
    treatment: &UnfinishedTreatment,
    lead_id: &str,
    due_at: PrimitiveDateTime,
    now: PrimitiveDateTime,
) -> ApiResult<()> {
    let subject = format!("Recall: {}", treatment.patient_name);
    let body = format!(
        "{} - {} - {}%",
        treatment.service_code,
        treatment.service_name,
        csv_number(treatment.progress_percent)
    );
    let metadata = json!({
        "source": "AUTO_RECALL",
        "treatmentServiceId": treatment.service_id,
    });
    tx.execute(
        r#"INSERT INTO "CrmActivity"
                ("id", "organizationId", "clinicId", "patientId", "leadId", "actorId",
                 "type", "channel", "subject", "body", "dueAt", "metadata",
                 "createdAt", "updatedAt")
               VALUES (
                 $1, $2, $3, $4, $5, $6,
                 'FOLLOW_UP'::"CrmActivityType", 'PHONE'::"NotificationChannel",
                 $7, $8, $9, $10, $11, $11
               )"#,
        &[
            &generate_id("cact_")?,
            &request.organization_id,
            &treatment.clinic_id,
            &treatment.patient_id,
            &lead_id,
            &request.actor_id,
            &subject,
            &body,
            &due_at,
            &metadata,
            &now,
        ],
    )
    .await?;
    Ok(())
}
