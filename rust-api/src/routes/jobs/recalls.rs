use super::access::{parse_optional_json, verify_job_secret};
use crate::AppState;
use crate::csv::csv_number;
use crate::db::{
    AuditLogEntry, generate_id, lock_resources_ordered, to_utc_primitive, write_audit_log,
};
use crate::error::ApiResult;
use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::HeaderMap;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use time::{Duration, OffsetDateTime};

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecallsJobRequest {
    pub organization_id: Option<String>,
    pub clinic_ids: Option<Vec<String>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecallOrgResult {
    pub organization_id: String,
    pub clinic_ids: Vec<String>,
    pub created_count: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecallsJobResponse {
    pub processed_organizations: usize,
    pub created_count: usize,
    pub results: Vec<RecallOrgResult>,
}

/// POST /api/v1/jobs/recalls
pub async fn run_recalls_job(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<RecallsJobResponse>> {
    verify_job_secret(&headers)?;

    let req = parse_optional_json::<RecallsJobRequest>(&body)?;
    let org_filter = req
        .organization_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let requested_clinic_set: Option<HashSet<String>> = req.clinic_ids.map(|ids| {
        ids.into_iter()
            .map(|id| id.trim().to_owned())
            .filter(|id| !id.is_empty())
            .collect()
    });

    let db = state.pool.get().await?;
    let org_rows = db
        .query(
            r#"SELECT "id"
               FROM "Organization"
               WHERE ($1::text IS NULL OR "id" = $1)
               ORDER BY "createdAt" ASC"#,
            &[&org_filter],
        )
        .await?;

    let mut results = Vec::with_capacity(org_rows.len());
    let mut total_created = 0usize;

    for org_row in org_rows {
        let org_id: String = org_row.get(0);
        let clinic_rows = db
            .query(
                r#"SELECT "id" FROM "Clinic" WHERE "organizationId" = $1 ORDER BY "id" ASC"#,
                &[&org_id],
            )
            .await?;

        let clinic_ids: Vec<String> = clinic_rows
            .into_iter()
            .map(|r| r.get::<_, String>(0))
            .filter(|cid| {
                requested_clinic_set
                    .as_ref()
                    .is_none_or(|allowed| allowed.contains(cid))
            })
            .collect();

        let created_count = generate_crm_recalls_for_org(&state, &org_id, &clinic_ids).await?;
        total_created += created_count;
        results.push(RecallOrgResult {
            organization_id: org_id,
            clinic_ids,
            created_count,
        });
    }

    Ok(Json(RecallsJobResponse {
        processed_organizations: results.len(),
        created_count: total_created,
        results,
    }))
}

struct RecallCandidate {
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

async fn generate_crm_recalls_for_org(
    state: &AppState,
    organization_id: &str,
    clinic_ids: &[String],
) -> ApiResult<usize> {
    if clinic_ids.is_empty() {
        return Ok(0);
    }

    let now = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now);
    let due_at_p = to_utc_primitive(now + Duration::hours(24));
    let clinic_vec = clinic_ids.to_vec();

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("crm_recall", organization_id)]).await?;
    let service_rows = tx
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
                 AND p."clinicId" = ts."clinicId"
                 AND ts."status" IN (
                   'PLANNED'::"TreatmentServiceStatus",
                   'IN_PROGRESS'::"TreatmentServiceStatus"
                 )
               ORDER BY ts."updatedAt" ASC
               LIMIT 300"#,
            &[&organization_id, &clinic_vec],
        )
        .await?;

    if service_rows.is_empty() {
        return Ok(0);
    }

    let mut unique_patient_ids: Vec<String> = Vec::new();
    let mut seen_patients: HashSet<String> = HashSet::new();
    let mut candidates = Vec::with_capacity(service_rows.len());

    for row in service_rows {
        let patient_id: String = row.get(4);
        if seen_patients.insert(patient_id.clone()) {
            unique_patient_ids.push(patient_id.clone());
        }
        candidates.push(RecallCandidate {
            service_id: row.get(0),
            service_code: row.get(1),
            service_name: row.get(2),
            progress_percent: row.get(3),
            patient_id,
            patient_name: row.get(5),
            patient_phone: row.get(6),
            patient_email: row.get(7),
            clinic_id: row.get(8),
        });
    }

    let future_appt_rows = tx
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
            &[&unique_patient_ids, &organization_id, &now_p],
        )
        .await?;
    let patients_with_future_appt: HashSet<String> =
        future_appt_rows.into_iter().map(|r| r.get(0)).collect();

    let open_recall_rows = tx
        .query(
            r#"SELECT DISTINCT "patientId"
               FROM "CrmActivity"
               WHERE "organizationId" = $1
                 AND "patientId" = ANY($2)
                 AND "type" = 'FOLLOW_UP'::"CrmActivityType"
                 AND "completedAt" IS NULL
                 AND "subject" LIKE 'Recall:%'"#,
            &[&organization_id, &unique_patient_ids],
        )
        .await?;
    let patients_with_open_recall: HashSet<String> = open_recall_rows
        .into_iter()
        .filter_map(|r| r.get::<_, Option<String>>(0))
        .collect();

    let lead_rows = tx
        .query(
            r#"SELECT "id", "patientId"
               FROM "CrmLead"
               WHERE "organizationId" = $1
                 AND "patientId" = ANY($2)
                 AND "clinicId" = ANY($3)
                 AND "status" NOT IN (
                   'CONVERTED'::"LeadStatus",
                   'LOST'::"LeadStatus"
                 )"#,
            &[&organization_id, &unique_patient_ids, &clinic_vec],
        )
        .await?;
    let mut lead_by_patient: HashMap<String, String> = HashMap::new();
    for row in lead_rows {
        let lead_id: String = row.get(0);
        if let Some(pid) = row.get::<_, Option<String>>(1) {
            lead_by_patient.insert(pid, lead_id);
        }
    }

    let mut selected_by_patient: Vec<RecallCandidate> = Vec::new();
    let mut selected_ids: HashSet<String> = HashSet::new();
    for candidate in candidates {
        if patients_with_future_appt.contains(&candidate.patient_id)
            || patients_with_open_recall.contains(&candidate.patient_id)
            || !selected_ids.insert(candidate.patient_id.clone())
        {
            continue;
        }
        selected_by_patient.push(candidate);
    }

    let created_count = selected_by_patient.len();
    for item in selected_by_patient {
        let lead_id = if let Some(existing_lead) = lead_by_patient.get(&item.patient_id) {
            existing_lead.clone()
        } else {
            let new_lead_id = generate_id("lead_")?;
            let note = format!("Auto recall from treatment service {}", item.service_code);
            tx.execute(
                r#"INSERT INTO "CrmLead"
                    ("id", "organizationId", "clinicId", "patientId", "ownerId",
                     "status", "source", "name", "phone", "email",
                     "campaignName", "nextFollowUpAt", "note", "createdAt", "updatedAt")
                   VALUES (
                     $1, $2, $3, $4, NULL,
                     'RECALL'::"LeadStatus", 'AUTO_RECALL', $5, $6, $7,
                     'Auto recall', $8, $9, $10, $10
                   )"#,
                &[
                    &new_lead_id,
                    &organization_id,
                    &item.clinic_id,
                    &item.patient_id,
                    &item.patient_name,
                    &item.patient_phone,
                    &item.patient_email,
                    &due_at_p,
                    &note,
                    &now_p,
                ],
            )
            .await?;
            new_lead_id
        };

        let activity_id = generate_id("cact_")?;
        let subject = format!("Recall: {}", item.patient_name);
        let body = format!(
            "{} - {} - {}%",
            item.service_code,
            item.service_name,
            csv_number(item.progress_percent)
        );
        let metadata = json!({
            "source": "AUTO_RECALL",
            "treatmentServiceId": item.service_id,
        });

        tx.execute(
            r#"INSERT INTO "CrmActivity"
                ("id", "organizationId", "clinicId", "patientId", "leadId",
                 "actorId", "type", "channel", "subject", "body",
                 "dueAt", "metadata", "createdAt", "updatedAt")
               VALUES (
                 $1, $2, $3, $4, $5,
                 NULL, 'FOLLOW_UP'::"CrmActivityType", 'PHONE'::"NotificationChannel",
                 $6, $7, $8, $9, $10, $10
               )"#,
            &[
                &activity_id,
                &organization_id,
                &item.clinic_id,
                &item.patient_id,
                &lead_id,
                &subject,
                &body,
                &due_at_p,
                &metadata,
                &now_p,
            ],
        )
        .await?;
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id,
            actor_id: None,
            action: "crm.recall_tasks_generated",
            entity_type: "CrmActivity",
            entity_id: Some(organization_id),
            ip_address: None,
            metadata: Some(json!({
                "createdCount": created_count,
                "clinicIds": clinic_ids,
            })),
        },
    )
    .await?;

    tx.commit().await?;
    Ok(created_count)
}
