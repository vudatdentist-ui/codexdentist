use crate::AppState;
use crate::access::PatientScopeQuery;
use crate::dates::iso_utc;
use crate::error::ApiError;
use crate::input::non_empty;
use crate::labels::treatment_status_label;
use crate::permissions::{AppRole, ViewKey, has_any_role};
use crate::routes::clinical::patient_scope::query_with_access;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::{Query, State};
use serde::Serialize;
use std::collections::HashMap;
use time::{OffsetDateTime, PrimitiveDateTime};

const TREATMENT_WORKSPACE_VIEWS: &[ViewKey] =
    &[ViewKey::Treatment, ViewKey::Journey, ViewKey::Clinical];

const MUTABLE_TREATMENT_ROLES: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::Dentist,
    AppRole::Hygienist,
    AppRole::FrontDesk,
];

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TreatmentPatientOption {
    pub id: String,
    pub patient_code: Option<String>,
    pub name: String,
    pub clinic_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TreatmentPlanSummary {
    pub id: String,
    pub patient: String,
    pub patient_id: String,
    pub clinic_id: String,
    pub title: String,
    pub phase: String,
    pub status: &'static str,
    pub estimated_cost: f64,
    pub patient_share: f64,
    pub tasks: Vec<String>,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TreatmentWorkspace {
    pub source: &'static str,
    pub can_mutate: bool,
    pub message: Option<String>,
    pub patients: Vec<TreatmentPatientOption>,
    pub plans: Vec<TreatmentPlanSummary>,
}

struct RawTreatmentPlan {
    id: String,
    patient_id: String,
    patient_name: String,
    clinic_id: String,
    title: String,
    status: String,
    total_amount: f64,
    patient_due: f64,
    created_at: OffsetDateTime,
}

struct RawTreatmentPhase {
    name: String,
    procedures: Vec<String>,
}

pub async fn treatment_workspace(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<PatientScopeQuery>,
) -> Result<Json<TreatmentWorkspace>, ApiError> {
    if !TREATMENT_WORKSPACE_VIEWS
        .iter()
        .any(|&view| auth.can_access_view(view))
    {
        return Err(ApiError::Forbidden);
    }

    let now = OffsetDateTime::now_utc();
    let patient_id = non_empty(query.patient_id.as_deref());
    let db = state.pool.get().await?;

    let patient_rows = query_with_access(
        &db,
        &auth,
        now,
        patient_id,
        r#"SELECT p."id", p."fullName", p."clinicId", p."patientCode"
           FROM "Patient" p"#,
        None,
        r#"ORDER BY p."fullName" ASC"#,
    )
    .await?;

    let mut patient_ids = Vec::with_capacity(patient_rows.len());
    let patients: Vec<TreatmentPatientOption> = patient_rows
        .into_iter()
        .map(|row| {
            let id: String = row.get(0);
            patient_ids.push(id.clone());
            TreatmentPatientOption {
                id,
                patient_code: row.get(3),
                name: row.get(1),
                clinic_id: row.get(2),
            }
        })
        .collect();

    let plans = if patient_ids.is_empty() {
        Vec::new()
    } else {
        let plan_rows = db
            .query(
                r#"SELECT
                    tp."id",
                    tp."patientId",
                    p."fullName",
                    p."clinicId",
                    tp."title",
                    tp."status"::text,
                    tp."totalAmount"::double precision,
                    tp."patientDue"::double precision,
                    tp."createdAt"
                   FROM "TreatmentPlan" tp
                   JOIN "Patient" p ON p."id" = tp."patientId"
                   WHERE tp."patientId" = ANY($1)
                   ORDER BY tp."updatedAt" DESC"#,
                &[&patient_ids],
            )
            .await?;

        let raw_plans: Vec<RawTreatmentPlan> = plan_rows
            .into_iter()
            .map(|row| RawTreatmentPlan {
                id: row.get(0),
                patient_id: row.get(1),
                patient_name: row.get(2),
                clinic_id: row.get(3),
                title: row.get(4),
                status: row.get(5),
                total_amount: row.get(6),
                patient_due: row.get(7),
                created_at: row.get::<_, PrimitiveDateTime>(8).assume_utc(),
            })
            .collect();

        let mut phases_by_plan: HashMap<String, Vec<RawTreatmentPhase>> = HashMap::new();
        if !raw_plans.is_empty() {
            let plan_ids: Vec<String> = raw_plans.iter().map(|p| p.id.clone()).collect();
            let phase_rows = db
                .query(
                    r#"SELECT ph."treatmentPlanId", ph."name", COALESCE(ph."procedures", ARRAY[]::text[])
                       FROM "TreatmentPhase" ph
                       WHERE ph."treatmentPlanId" = ANY($1)
                       ORDER BY ph."treatmentPlanId" ASC, ph."sequence" ASC"#,
                    &[&plan_ids],
                )
                .await?;

            for row in phase_rows {
                let plan_id: String = row.get(0);
                let phase = RawTreatmentPhase {
                    name: row.get(1),
                    procedures: row.get(2),
                };
                phases_by_plan.entry(plan_id).or_default().push(phase);
            }
        }

        raw_plans
            .into_iter()
            .map(|plan| {
                let phases = phases_by_plan.remove(&plan.id).unwrap_or_default();
                let phase = phases
                    .first()
                    .map_or_else(|| "Unphased".to_owned(), |first| first.name.clone());
                let procedures: Vec<String> =
                    phases.into_iter().flat_map(|ph| ph.procedures).collect();
                let tasks = if procedures.is_empty() {
                    vec!["No procedures added".to_owned()]
                } else {
                    procedures
                };

                TreatmentPlanSummary {
                    id: plan.id,
                    patient: plan.patient_name,
                    patient_id: plan.patient_id,
                    clinic_id: plan.clinic_id,
                    title: plan.title,
                    phase,
                    status: treatment_status_label(&plan.status),
                    estimated_cost: plan.total_amount,
                    patient_share: plan.patient_due,
                    tasks,
                    created_at: iso_utc(plan.created_at),
                }
            })
            .collect()
    };

    let can_mutate =
        has_any_role(auth.session.role_context(), MUTABLE_TREATMENT_ROLES) && !patients.is_empty();
    let message = if patients.is_empty() {
        Some("Chưa có dữ liệu trong phạm vi hiện tại.".to_owned())
    } else {
        None
    };

    Ok(Json(TreatmentWorkspace {
        source: "database",
        can_mutate,
        message,
        patients,
        plans,
    }))
}
