use super::leads::require_crm_write;
use crate::AppState;
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, to_utc_primitive,
    write_audit_log,
};
use crate::error::ApiResult;
use crate::money::cents_to_f64;
use crate::routes::settings::responses::ActionMutationResponse;
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use time::{Duration, OffsetDateTime};

pub async fn generate_crm_recall_tasks(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    require_crm_write(&auth)?;

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    if clinic_ids.is_empty() {
        return Ok((
            StatusCode::OK,
            Json(ActionMutationResponse {
                ok: true,
                id: org_id.clone(),
                status: None,
                active: None,
                domain: None,
                setup_email: None,
                patient_id: None,
                created_count: Some(0),
            }),
        ));
    }

    let now = OffsetDateTime::now_utc();
    let due_at = now + Duration::hours(24);
    let now_p = to_utc_primitive(now);
    let due_p = to_utc_primitive(due_at);
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    lock_resources_ordered(&tx, &[("crm_recall", org_id)]).await?;

    let svc_rows = tx
        .query(
            r#"SELECT ts."id", ts."patientId", ts."serviceCode", ts."serviceName",
                      round(ts."currentProgressPercent" * 100)::bigint,
                      p."fullName", p."phone", p."email", p."clinicId"
               FROM "TreatmentService" ts
               JOIN "Patient" p ON p."id" = ts."patientId"
               WHERE ts."organizationId" = $1
                 AND ts."clinicId" = ANY($2)
                 AND ts."status" IN (
                   'PLANNED'::"TreatmentServiceStatus",
                   'IN_PROGRESS'::"TreatmentServiceStatus"
                 )
               ORDER BY ts."updatedAt" ASC
               LIMIT 300"#,
            &[org_id, clinic_ids],
        )
        .await?;

    if svc_rows.is_empty() {
        tx.commit().await?;
        return Ok((
            StatusCode::OK,
            Json(ActionMutationResponse {
                ok: true,
                id: org_id.clone(),
                status: None,
                active: None,
                domain: None,
                setup_email: None,
                patient_id: None,
                created_count: Some(0),
            }),
        ));
    }

    let mut patient_ids: Vec<String> = svc_rows.iter().map(|r| r.get(1)).collect();
    patient_ids.sort();
    patient_ids.dedup();

    let future_appt_rows = tx
        .query(
            r#"SELECT DISTINCT a."patientId"
               FROM "Appointment" a
               JOIN "Patient" p ON p."id" = a."patientId"
               WHERE p."organizationId" = $1
                 AND a."patientId" = ANY($2)
                 AND a."startsAt" > $3
                 AND a."status" NOT IN (
                   'CANCELLED'::"AppointmentStatus",
                   'NO_SHOW'::"AppointmentStatus"
                 )"#,
            &[org_id, &patient_ids, &now_p],
        )
        .await?;
    let has_future_appt: HashSet<String> = future_appt_rows.into_iter().map(|r| r.get(0)).collect();

    let open_recall_rows = tx
        .query(
            r#"SELECT DISTINCT "patientId"
               FROM "CrmActivity"
               WHERE "organizationId" = $1
                 AND "patientId" = ANY($2)
                 AND "type" = 'FOLLOW_UP'::"CrmActivityType"
                 AND "completedAt" IS NULL
                 AND "subject" LIKE 'Recall:%'"#,
            &[org_id, &patient_ids],
        )
        .await?;
    let has_open_recall: HashSet<String> = open_recall_rows
        .into_iter()
        .filter_map(|r| r.get::<_, Option<String>>(0))
        .collect();

    let existing_lead_rows = tx
        .query(
            r#"SELECT "id", "patientId"
               FROM "CrmLead"
               WHERE "organizationId" = $1
                 AND "patientId" = ANY($2)
                 AND "status" NOT IN ('CONVERTED'::"LeadStatus", 'LOST'::"LeadStatus")"#,
            &[org_id, &patient_ids],
        )
        .await?;
    let mut lead_by_patient: HashMap<String, String> = HashMap::new();
    for r in existing_lead_rows {
        if let Some(pid) = r.get::<_, Option<String>>(1) {
            lead_by_patient.insert(pid, r.get(0));
        }
    }

    let mut seen_patients: HashSet<String> = HashSet::new();
    let mut created_count = 0usize;

    for r in svc_rows {
        let service_id: String = r.get(0);
        let pid: String = r.get(1);
        if has_future_appt.contains(&pid)
            || has_open_recall.contains(&pid)
            || !seen_patients.insert(pid.clone())
        {
            continue;
        }

        let service_code: String = r.get(2);
        let service_name: String = r.get(3);
        let progress = cents_to_f64(r.get::<_, i64>(4));
        let full_name: String = r.get(5);
        let phone: String = r.get(6);
        let email: Option<String> = r.get(7);
        let p_clinic_id: String = r.get(8);

        let lead_id = if let Some(existing_lid) = lead_by_patient.get(&pid) {
            existing_lid.clone()
        } else {
            let new_lid = generate_id("lead_")?;
            let note = format!("Auto recall from treatment service {service_code}");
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
                    &new_lid,
                    org_id,
                    &p_clinic_id,
                    &pid,
                    &actor_id,
                    &full_name,
                    &phone,
                    &email,
                    &due_p,
                    &note,
                    &now_p,
                ],
            )
            .await?;
            new_lid
        };

        let act_id = generate_id("cact_")?;
        let subject = format!("Recall: {full_name}");
        let body = format!("{service_code} - {service_name} - {progress}%");
        let meta = json!({
            "source": "AUTO_RECALL",
            "treatmentServiceId": service_id,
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
                &act_id,
                org_id,
                &p_clinic_id,
                &pid,
                &lead_id,
                &actor_id,
                &subject,
                &body,
                &due_p,
                &meta,
                &now_p,
            ],
        )
        .await?;

        created_count += 1;
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "crm.recall_tasks_generated",
            entity_type: "CrmActivity",
            entity_id: Some(org_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "createdCount": created_count,
                "clinicIds": clinic_ids,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse {
            ok: true,
            id: org_id.clone(),
            status: None,
            active: None,
            domain: None,
            setup_email: None,
            patient_id: None,
            created_count: Some(created_count),
        }),
    ))
}
