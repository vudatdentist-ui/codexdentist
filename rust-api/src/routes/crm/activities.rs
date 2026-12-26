use super::leads::{find_scoped_crm_lead, require_crm_write};
use crate::AppState;
use crate::dates::optional_day;
use crate::db::{AuditLogEntry, database_actor_id, generate_id, to_utc_primitive, write_audit_log};
use crate::error::{ApiError, ApiResult};
use crate::input::{
    FlexibleBool, MAX_ID_LEN, MAX_NAME_LEN, MAX_NOTE_LEN, optional_text, required_text,
};
use crate::routes::settings::responses::ActionMutationResponse;
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use time::{OffsetDateTime, PrimitiveDateTime};

const CRM_ACTIVITY_TYPES: &[&str] = &[
    "CALL",
    "ZALO",
    "SMS",
    "EMAIL",
    "NOTE",
    "TASK",
    "VISIT",
    "FOLLOW_UP",
];

const NOTIFICATION_CHANNELS: &[&str] = &["EMAIL", "SMS", "ZALO", "PUSH", "IN_APP", "PHONE"];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddCrmActivityRequest {
    pub subject: String,
    pub r#type: String,
    pub channel: Option<String>,
    pub lead_id: Option<String>,
    pub patient_id: Option<String>,
    pub due_at: Option<String>,
    pub body: Option<String>,
    pub completed: Option<FlexibleBool>,
}

pub async fn add_crm_activity(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<AddCrmActivityRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    require_crm_write(&auth)?;

    let subject = required_text(&payload.subject, MAX_NAME_LEN, "subject is required.")?;
    let activity_type = CRM_ACTIVITY_TYPES
        .iter()
        .copied()
        .find(|t| *t == payload.r#type.trim())
        .ok_or(ApiError::BadRequest("Invalid CRM activity type."))?;
    let channel: Option<&str> = match payload.channel.as_deref().map(str::trim) {
        Some(raw) if !raw.is_empty() => NOTIFICATION_CHANNELS.iter().copied().find(|c| *c == raw),
        _ => None,
    };
    let lead_id_in = optional_text(
        payload.lead_id.as_deref(),
        MAX_ID_LEN,
        "leadId is too long.",
    )?;
    let patient_id_in = optional_text(
        payload.patient_id.as_deref(),
        MAX_ID_LEN,
        "patientId is too long.",
    )?;
    let due_at = optional_day(payload.due_at.as_deref(), "Invalid calendar date.")?;
    let body = optional_text(payload.body.as_deref(), MAX_NOTE_LEN, "body is too long.")?;
    let completed = payload
        .completed
        .as_ref()
        .is_some_and(FlexibleBool::as_bool);

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let scoped_lead = if let Some(ref lid) = lead_id_in {
        Some(
            find_scoped_crm_lead(&tx, &auth, lid)
                .await?
                .ok_or(ApiError::NotFound)?,
        )
    } else {
        None
    };

    let scoped_patient: Option<(String, String)> = if let Some(ref pid) = patient_id_in {
        let row = tx
            .query_opt(
                r#"SELECT "id", "clinicId"
                   FROM "Patient"
                   WHERE "id" = $1
                     AND "organizationId" = $2
                     AND "clinicId" = ANY($3)"#,
                &[pid, org_id, &auth.accessible_clinic_ids],
            )
            .await?
            .ok_or(ApiError::NotFound)?;
        Some((row.get(0), row.get(1)))
    } else {
        None
    };

    let resolved_clinic_id = scoped_patient
        .as_ref()
        .map(|(_, cid)| cid.clone())
        .or_else(|| scoped_lead.as_ref().and_then(|l| l.clinic_id.clone()))
        .or_else(|| auth.session.active_clinic_id.clone());
    let resolved_patient_id = scoped_patient
        .as_ref()
        .map(|(pid, _)| pid.clone())
        .or_else(|| scoped_lead.as_ref().and_then(|l| l.patient_id.clone()));
    let resolved_lead_id = scoped_lead.as_ref().map(|l| l.id.clone());

    let activity_id = generate_id("cact_")?;
    let due_p = due_at.map(to_utc_primitive);
    let completed_p: Option<PrimitiveDateTime> = if completed { Some(now_p) } else { None };

    tx.execute(
        r#"INSERT INTO "CrmActivity"
            ("id", "organizationId", "clinicId", "patientId", "leadId", "actorId",
             "type", "channel", "subject", "body", "dueAt", "completedAt",
             "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5, $6,
             $7::text::"CrmActivityType", $8::text::"NotificationChannel",
             $9, $10, $11, $12,
             $13, $13
           )"#,
        &[
            &activity_id,
            org_id,
            &resolved_clinic_id,
            &resolved_patient_id,
            &resolved_lead_id,
            &actor_id,
            &activity_type,
            &channel,
            &subject,
            &body,
            &due_p,
            &completed_p,
            &now_p,
        ],
    )
    .await?;

    if let Some(ref lead) = scoped_lead {
        let next_lead_status = if activity_type == "VISIT" {
            "VISITED"
        } else {
            "CONTACTED"
        };
        let next_follow_up = due_p.or(lead.next_follow_up_at);
        tx.execute(
            r#"UPDATE "CrmLead"
               SET "status" = $1::text::"LeadStatus",
                   "nextFollowUpAt" = $2,
                   "updatedAt" = $3
               WHERE "id" = $4 AND "organizationId" = $5"#,
            &[&next_lead_status, &next_follow_up, &now_p, &lead.id, org_id],
        )
        .await?;
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "crm_activity.created",
            entity_type: "CrmActivity",
            entity_id: Some(&activity_id),
            ip_address: client_ip.as_deref(),
            metadata: None,
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(ActionMutationResponse::id_only(activity_id)),
    ))
}
