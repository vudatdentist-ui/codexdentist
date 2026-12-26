use crate::AppState;
use crate::access::find_accessible_patient;
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, to_utc_primitive,
    write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::decimal_text;
use crate::permissions::{ActionKey, AppRole, ViewKey};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::OffsetDateTime;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateTreatmentPhaseInput {
    pub name: String,
    pub sequence: i32,
    #[serde(default)]
    pub procedures: Vec<String>,
    pub estimated_amount: f64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateTreatmentPlanRequest {
    pub patient_id: String,
    pub title: String,
    pub status: Option<String>,
    pub total_amount: Option<f64>,
    pub patient_due: Option<f64>,
    #[serde(default)]
    pub phases: Vec<CreateTreatmentPhaseInput>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TreatmentPlanResponse {
    pub ok: bool,
    pub plan_id: String,
    pub patient_id: String,
    pub status: String,
    pub total_amount: f64,
    pub patient_due: f64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcceptTreatmentPlanRequest {
    pub plan_id: String,
}

/// POST /api/v1/treatment/plans
pub async fn create_treatment_plan(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateTreatmentPlanRequest>,
) -> ApiResult<(StatusCode, Json<TreatmentPlanResponse>)> {
    let has_view = auth.can_access_view(ViewKey::Treatment)
        || auth.can_access_view(ViewKey::Journey)
        || auth.can_access_view(ViewKey::Clinical);
    if !has_view {
        return Err(ApiError::Forbidden);
    }
    auth.require_action(ActionKey::TreatmentPlanCreate)?;

    let patient_id = payload.patient_id.trim().to_owned();
    let title = payload.title.trim().to_owned();
    if patient_id.is_empty() || title.is_empty() || title.len() > 200 {
        return Err(ApiError::BadRequest(
            "Patient ID and treatment plan title (1-200 chars) are required.",
        ));
    }

    let status_str = match payload.status.as_deref().map(str::trim) {
        None | Some("") | Some("DRAFT") => "DRAFT",
        Some("PRESENTED") => "PRESENTED",
        _ => {
            return Err(ApiError::BadRequest(
                "New treatment plans must start in DRAFT or PRESENTED status.",
            ));
        }
    };

    let mut phases_total = 0.0_f64;
    for phase in &payload.phases {
        if phase.name.trim().is_empty()
            || phase.sequence < 1
            || !phase.estimated_amount.is_finite()
            || phase.estimated_amount < 0.0
        {
            return Err(ApiError::BadRequest("Invalid treatment phase payload."));
        }
        phases_total += phase.estimated_amount;
    }

    let total_amount = payload.total_amount.unwrap_or(phases_total);
    let patient_due = payload.patient_due.unwrap_or(total_amount);

    if !total_amount.is_finite()
        || total_amount < 0.0
        || !patient_due.is_finite()
        || patient_due < 0.0
        || patient_due > total_amount
    {
        return Err(ApiError::BadRequest(
            "Treatment plan amounts must be non-negative and patientDue cannot exceed totalAmount.",
        ));
    }

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let patient = find_accessible_patient(&tx, &auth, &patient_id)
        .await?
        .ok_or(ApiError::NotFound)?;

    let now_p = to_utc_primitive(OffsetDateTime::now_utc());
    let plan_id = generate_id("tplan_")?;
    let total_str = decimal_text(total_amount);
    let due_str = decimal_text(patient_due);

    tx.execute(
        r#"INSERT INTO "TreatmentPlan"
            ("id", "patientId", "title", "status", "totalAmount", "patientDue",
             "createdAt", "updatedAt")
           VALUES ($1, $2, $3, $4::text::"TreatmentStatus", $5::text::numeric, $6::text::numeric, $7, $7)"#,
        &[
            &plan_id,
            &patient.id,
            &title,
            &status_str,
            &total_str,
            &due_str,
            &now_p,
        ],
    )
    .await?;

    for phase in &payload.phases {
        let phase_id = generate_id("tphase_")?;
        let phase_name = phase.name.trim().to_owned();
        let procedures: Vec<String> = phase
            .procedures
            .iter()
            .map(|p| p.trim().to_owned())
            .filter(|p| !p.is_empty())
            .collect();
        let est_str = decimal_text(phase.estimated_amount);

        tx.execute(
            r#"INSERT INTO "TreatmentPhase"
                ("id", "treatmentPlanId", "name", "sequence", "procedures", "estimatedAmount")
               VALUES ($1, $2, $3, $4, $5, $6::text::numeric)"#,
            &[
                &phase_id,
                &plan_id,
                &phase_name,
                &phase.sequence,
                &procedures,
                &est_str,
            ],
        )
        .await?;
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: "treatment_plan.created",
            entity_type: "TreatmentPlan",
            entity_id: Some(&plan_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "patientId": patient.id,
                "status": status_str,
                "totalAmount": total_amount,
                "patientDue": patient_due,
                "phaseCount": payload.phases.len(),
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(TreatmentPlanResponse {
            ok: true,
            plan_id,
            patient_id: patient.id,
            status: status_str.to_owned(),
            total_amount,
            patient_due,
        }),
    ))
}

/// POST /api/v1/treatment/plans/accept
pub async fn accept_treatment_plan(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<AcceptTreatmentPlanRequest>,
) -> ApiResult<Json<TreatmentPlanResponse>> {
    let is_portal_patient =
        auth.session.role == AppRole::Patient && auth.can_access_view(ViewKey::PatientApp);
    if !is_portal_patient {
        let has_view =
            auth.can_access_view(ViewKey::Treatment) || auth.can_access_view(ViewKey::Journey);
        if !has_view {
            return Err(ApiError::Forbidden);
        }
        auth.require_action(ActionKey::TreatmentPlanAccept)?;
    }

    let plan_id = payload.plan_id.trim().to_owned();
    if plan_id.is_empty() {
        return Err(ApiError::BadRequest("Treatment plan ID is required."));
    }

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("treatment_plan", &plan_id)]).await?;

    let row = tx
        .query_opt(
            r#"SELECT tp."id", tp."patientId", tp."status"::text,
                      tp."totalAmount"::double precision,
                      tp."patientDue"::double precision
               FROM "TreatmentPlan" tp
               JOIN "Patient" p ON p."id" = tp."patientId"
               WHERE tp."id" = $1
                 AND p."organizationId" = $2
               FOR UPDATE OF tp"#,
            &[&plan_id, &auth.session.organization_id],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_plan_id: String = row.get(0);
    let patient_id: String = row.get(1);
    let current_status: String = row.get(2);
    let total_amount: f64 = row.get(3);
    let patient_due: f64 = row.get(4);

    // Verify patient access scope (org + clinic/care/portal owner)
    if find_accessible_patient(&tx, &auth, &patient_id)
        .await?
        .is_none()
    {
        return Err(ApiError::NotFound);
    }

    let can_transition = if is_portal_patient {
        current_status == "PRESENTED"
    } else {
        matches!(current_status.as_str(), "DRAFT" | "PRESENTED")
    };

    if !can_transition {
        return Err(ApiError::Conflict(
            "Treatment plan cannot be accepted from its current status.",
        ));
    }

    let now_p = to_utc_primitive(OffsetDateTime::now_utc());
    tx.execute(
        r#"UPDATE "TreatmentPlan"
           SET "status" = 'ACCEPTED'::"TreatmentStatus", "updatedAt" = $1
           WHERE "id" = $2"#,
        &[&now_p, &found_plan_id],
    )
    .await?;

    let audit_action = if is_portal_patient {
        "patient_portal.treatment_accepted"
    } else {
        "treatment_plan.accepted"
    };

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: audit_action,
            entity_type: "TreatmentPlan",
            entity_id: Some(&found_plan_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "patientId": patient_id,
                "previousStatus": current_status,
                "status": "ACCEPTED",
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(TreatmentPlanResponse {
        ok: true,
        plan_id: found_plan_id,
        patient_id,
        status: "ACCEPTED".to_owned(),
        total_amount,
        patient_due,
    }))
}
