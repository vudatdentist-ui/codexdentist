use crate::AppState;
use crate::access::find_accessible_patient;
use crate::db::{AuditLogEntry, database_actor_id, generate_id, to_utc_primitive, write_audit_log};
use crate::error::{ApiError, ApiResult};
use crate::input::non_empty;
use crate::permissions::{ActionKey, ViewKey};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::{OffsetDateTime, PrimitiveDateTime};
use tokio_postgres::Transaction;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateJourneyStateRequest {
    pub patient_id: String,
    pub treatment_goal: Option<String>,
    pub treatment_plan: Option<String>,
    #[serde(default)]
    pub odontogram_teeth: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateJourneyStateResponse {
    pub ok: bool,
    pub journey_state_id: String,
    pub patient_id: String,
}

/// POST /api/v1/journey/state
pub async fn update_journey_state(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateJourneyStateRequest>,
) -> ApiResult<Json<UpdateJourneyStateResponse>> {
    auth.require_view(ViewKey::Journey)?;
    auth.require_action(ActionKey::TreatmentPlanCreate)?;

    let patient_id = payload.patient_id.trim().to_owned();
    if patient_id.is_empty() {
        return Err(ApiError::BadRequest("Patient ID is required."));
    }

    let treatment_goal = non_empty(payload.treatment_goal.as_deref()).map(str::to_owned);
    let treatment_plan = non_empty(payload.treatment_plan.as_deref()).map(str::to_owned);
    let odontogram_teeth: Vec<String> = payload
        .odontogram_teeth
        .into_iter()
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty())
        .collect();

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let patient = find_accessible_patient(&tx, &auth, &patient_id)
        .await?
        .ok_or(ApiError::NotFound)?;

    let now_p = to_utc_primitive(OffsetDateTime::now_utc());
    let state_id = upsert_journey_state_row(
        &tx,
        &auth.session.organization_id,
        &patient.clinic_id,
        &patient.id,
        treatment_goal.as_deref(),
        treatment_plan.as_deref(),
        &odontogram_teeth,
        actor_id,
        now_p,
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: "journey.state_updated",
            entity_type: "PatientJourneyState",
            entity_id: Some(&state_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "patientId": patient.id,
                "odontogramTeeth": odontogram_teeth,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(UpdateJourneyStateResponse {
        ok: true,
        journey_state_id: state_id,
        patient_id: patient.id,
    }))
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn upsert_journey_state_row(
    tx: &Transaction<'_>,
    organization_id: &str,
    clinic_id: &str,
    patient_id: &str,
    treatment_goal: Option<&str>,
    treatment_plan: Option<&str>,
    odontogram_teeth: &[String],
    updated_by_id: Option<&str>,
    now_p: PrimitiveDateTime,
) -> ApiResult<String> {
    let new_id = generate_id("jstate_")?;
    let snapshot = json!({ "selectedTargets": odontogram_teeth });

    let row = tx
        .query_one(
            r#"INSERT INTO "PatientJourneyState"
                ("id", "organizationId", "clinicId", "patientId",
                 "treatmentGoal", "treatmentPlan", "odontogramTeeth",
                 "odontogramSnapshot", "updatedById", "createdAt", "updatedAt")
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $10)
               ON CONFLICT ("patientId") DO UPDATE SET
                 "clinicId" = EXCLUDED."clinicId",
                 "treatmentGoal" = EXCLUDED."treatmentGoal",
                 "treatmentPlan" = EXCLUDED."treatmentPlan",
                 "odontogramTeeth" = EXCLUDED."odontogramTeeth",
                 "odontogramSnapshot" = EXCLUDED."odontogramSnapshot",
                 "updatedById" = EXCLUDED."updatedById",
                 "updatedAt" = EXCLUDED."updatedAt"
               RETURNING "id""#,
            &[
                &new_id,
                &organization_id,
                &clinic_id,
                &patient_id,
                &treatment_goal,
                &treatment_plan,
                &odontogram_teeth,
                &snapshot,
                &updated_by_id,
                &now_p,
            ],
        )
        .await?;

    Ok(row.get(0))
}
