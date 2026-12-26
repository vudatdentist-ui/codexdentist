use crate::AppState;
use crate::db::{
    AuditLogEntry, generate_id, lock_resources_ordered, to_utc_primitive, write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::permissions::{ActionKey, AppRole, ViewKey, has_any_role};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use crate::uploads::{
    PatientFileDetails, PatientFileOwner, StagedPatientFile, Submission,
    commit_staged_patient_file, ensure_uploads_allowed, release_failed_upload, stage_patient_file,
    storage_root,
};
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use time::format_description::well_known::Rfc3339;
use time::{Duration, OffsetDateTime, PrimitiveDateTime};
use tokio_postgres::Transaction;
use tokio_postgres::error::SqlState;

const APPOINTMENT_ACCESS_ROLES: &[AppRole] = &[AppRole::Dentist, AppRole::Hygienist];
const MAX_ODONTOGRAM_SNAPSHOT_BYTES: usize = 64 * 1024;
const MAX_ODONTOGRAM_ENTRIES: usize = 900;
const MAX_JOURNEY_COMMENT_FILES: usize = 10;

const ADULT_UPPER_TEETH: &[&str] = &[
    "18", "17", "16", "15", "14", "13", "12", "11", "21", "22", "23", "24", "25", "26", "27", "28",
];
const ADULT_LOWER_TEETH: &[&str] = &[
    "48", "47", "46", "45", "44", "43", "42", "41", "31", "32", "33", "34", "35", "36", "37", "38",
];
const PRIMARY_UPPER_TEETH: &[&str] = &["55", "54", "53", "52", "51", "61", "62", "63", "64", "65"];
const PRIMARY_LOWER_TEETH: &[&str] = &["85", "84", "83", "82", "81", "71", "72", "73", "74", "75"];
const ARCHES: &[&[&str]] = &[
    ADULT_UPPER_TEETH,
    ADULT_LOWER_TEETH,
    PRIMARY_UPPER_TEETH,
    PRIMARY_LOWER_TEETH,
];

const CONDITION_IDS: &[&str] = &["caries", "existing", "inlayOnlay", "planned", "watch"];
const ENTRY_KINDS: &[&str] = &["condition", "restoration", "procedure", "prosthesis"];
const ENTRY_STATUSES: &[&str] = &["observed", "existing", "planned", "monitoring"];
const MARKER_IDS: &[&str] = &[
    "caries",
    "pulpitis",
    "periodontitis",
    "boneLoss",
    "periapical",
    "implant",
    "rootCanal",
    "crown",
    "missing",
    "extraction",
    "fracture",
];

// ============================================================================
// Request & Response Types
// ============================================================================

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateClinicalNoteRequest {
    pub patient_id: String,
    pub subjective: Option<String>,
    pub objective: Option<String>,
    pub medical_history: Option<String>,
    pub temperature: Option<String>,
    pub blood_pressure: Option<String>,
    pub heart_rate: Option<String>,
    pub assessment: Option<String>,
    pub prognosis: Option<String>,
    pub plan: Option<String>,
    pub treatment_goal: Option<String>,
    pub treatment_plan: Option<String>,
    #[serde(default)]
    pub odontogram_teeth: Vec<String>,
    pub update_treatment_plan: Option<bool>,
    pub finalize: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClinicalNoteMutationResponse {
    pub ok: bool,
    pub note_id: String,
    pub patient_id: String,
    pub locked_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub journey_state_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub already_locked: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LockClinicalNoteRequest {
    pub note_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AmendClinicalNoteRequest {
    pub note_id: String,
    pub reason: String,
    pub subjective: Option<String>,
    pub objective: Option<String>,
    pub assessment: Option<String>,
    pub prognosis: Option<String>,
    pub plan: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AmendClinicalNoteResponse {
    pub ok: bool,
    pub original_note_id: String,
    pub amendment_note_id: String,
    pub patient_id: String,
    pub locked_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum OdontogramStage {
    Initial,
    Expected,
    Current,
}

impl OdontogramStage {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Initial => "INITIAL",
            Self::Expected => "EXPECTED",
            Self::Current => "CURRENT",
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveOdontogramRequest {
    pub patient_id: String,
    pub stage: OdontogramStage,
    pub expected_revision: Option<i32>,
    pub data: Value,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveOdontogramResponse {
    pub ok: bool,
    pub stage: OdontogramStage,
    pub revision: i32,
    pub updated_at: String,
    pub initialized_current: bool,
}

#[derive(Debug, Deserialize)]
pub struct ExpectedOdontogramRevisions {
    #[serde(rename = "INITIAL")]
    pub initial: i32,
    #[serde(rename = "CURRENT")]
    pub current: i32,
    #[serde(rename = "EXPECTED")]
    pub expected: i32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResetOdontogramStagesRequest {
    pub patient_id: String,
    pub expected_revisions: ExpectedOdontogramRevisions,
}

#[derive(Debug, Serialize)]
pub struct OdontogramRevisionsOutput {
    #[serde(rename = "INITIAL")]
    pub initial: i32,
    #[serde(rename = "CURRENT")]
    pub current: i32,
    #[serde(rename = "EXPECTED")]
    pub expected: i32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResetOdontogramStagesResponse {
    pub ok: bool,
    pub revisions: OdontogramRevisionsOutput,
    pub updated_at: String,
}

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

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateTreatmentServicesRequest {
    pub patient_id: String,
    pub service_catalog_item_id: String,
    pub treatment_plan_id: Option<String>,
    pub diagnosis: Option<String>,
    #[serde(default)]
    pub targets: Vec<String>,
    pub targets_text: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateTreatmentServicesResponse {
    pub ok: bool,
    pub patient_id: String,
    pub service_ids: Vec<String>,
    pub service_codes: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateTreatmentServiceDiscountRequest {
    pub treatment_service_id: String,
    pub discount: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateTreatmentServiceDiscountResponse {
    pub ok: bool,
    pub treatment_service_id: String,
    pub patient_id: String,
    pub list_price: f64,
    pub discount: f64,
    pub final_price: f64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteTreatmentServiceRequest {
    pub treatment_service_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteTreatmentServiceResponse {
    pub ok: bool,
    pub treatment_service_id: String,
    pub patient_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordServiceProgressRequest {
    pub treatment_service_id: String,
    #[serde(default, deserialize_with = "deserialize_optional_nullable_string")]
    pub consultant_id: Option<Option<String>>,
    pub performed_by_id: Option<String>,
    pub clinical_support_id: Option<String>,
    pub assistant_primary_id: Option<String>,
    pub assistant_secondary_id: Option<String>,
    pub note: Option<String>,
    pub to_progress_percent: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordServiceProgressResponse {
    pub ok: bool,
    pub progress_event_id: String,
    pub treatment_service_id: String,
    pub patient_id: String,
    pub from_progress_percent: f64,
    pub to_progress_percent: f64,
    pub status: String,
}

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

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateJourneyCommentRequest {
    pub patient_id: String,
    pub body: Option<String>,
    #[serde(default)]
    pub patient_file_ids: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateJourneyCommentResponse {
    pub ok: bool,
    pub comment_id: String,
    pub patient_id: String,
    pub patient_file_ids: Vec<String>,
}

// ============================================================================
// Clinical Note Handlers (Create, Sign/Lock, Immutable Amend)
// ============================================================================

/// POST /api/v1/clinical/notes
pub async fn create_clinical_note(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateClinicalNoteRequest>,
) -> ApiResult<(StatusCode, Json<ClinicalNoteMutationResponse>)> {
    auth.require_view(ViewKey::Clinical)?;
    auth.require_action(ActionKey::ClinicalNoteCreate)?;

    let finalize = payload.finalize.unwrap_or(true);
    if finalize {
        auth.require_action(ActionKey::ClinicalNoteSign)?;
    }

    let treatment_goal = normalize_optional_str(payload.treatment_goal.as_deref());
    let treatment_plan = normalize_optional_str(payload.treatment_plan.as_deref());
    let update_treatment_plan = payload
        .update_treatment_plan
        .unwrap_or(treatment_goal.is_some() || treatment_plan.is_some());

    if update_treatment_plan {
        auth.require_action(ActionKey::TreatmentPlanCreate)?;
    }

    let patient_id = payload.patient_id.trim().to_owned();
    let subjective = normalize_optional_str(payload.subjective.as_deref());
    let objective = compose_objective(
        normalize_optional_str(payload.objective.as_deref()).as_deref(),
        normalize_optional_str(payload.medical_history.as_deref()).as_deref(),
        normalize_optional_str(payload.heart_rate.as_deref()).as_deref(),
        normalize_optional_str(payload.temperature.as_deref()).as_deref(),
        normalize_optional_str(payload.blood_pressure.as_deref()).as_deref(),
    );
    let assessment = normalize_optional_str(payload.assessment.as_deref());
    let prognosis = normalize_optional_str(payload.prognosis.as_deref());
    let plan = compose_plan(
        normalize_optional_str(payload.plan.as_deref()).as_deref(),
        treatment_goal.as_deref(),
        treatment_plan.as_deref(),
    );

    if patient_id.is_empty()
        || (subjective.is_none()
            && objective.is_none()
            && assessment.is_none()
            && prognosis.is_none()
            && plan.is_none())
    {
        return Err(ApiError::BadRequest(
            "Patient ID and at least one clinical note section are required.",
        ));
    }

    let odontogram_teeth: Vec<String> = payload
        .odontogram_teeth
        .into_iter()
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty())
        .collect();

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let patient = find_accessible_patient(&tx, &auth, &patient_id)
        .await?
        .ok_or(ApiError::NotFound)?;

    let author_exists = tx
        .query_opt(
            r#"SELECT "id"
               FROM "User"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "active" = true"#,
            &[&auth.session.user_id, &auth.session.organization_id],
        )
        .await?;
    if author_exists.is_none() {
        return Err(ApiError::Forbidden);
    }

    let now = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now);
    let locked_at_p = if finalize { Some(now_p) } else { None };
    let note_id = generate_id("note_")?;

    tx.execute(
        r#"INSERT INTO "ClinicalNote"
            ("id", "patientId", "authorId", "subjective", "objective", "assessment",
             "prognosis", "plan", "lockedAt", "createdAt", "updatedAt")
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $10)"#,
        &[
            &note_id,
            &patient.id,
            &auth.session.user_id,
            &subjective,
            &objective,
            &assessment,
            &prognosis,
            &plan,
            &locked_at_p,
            &now_p,
        ],
    )
    .await?;

    if let Some(ref subj) = subjective {
        tx.execute(
            r#"UPDATE "Patient"
               SET "visitReason" = $1, "updatedAt" = $2
               WHERE "id" = $3 AND "organizationId" = $4"#,
            &[subj, &now_p, &patient.id, &auth.session.organization_id],
        )
        .await?;
    }

    let mut journey_state_id: Option<String> = None;
    if update_treatment_plan {
        let state_id = upsert_journey_state_row(
            &tx,
            &auth.session.organization_id,
            &patient.clinic_id,
            &patient.id,
            treatment_goal.as_deref(),
            treatment_plan.as_deref(),
            &odontogram_teeth,
            Some(&auth.session.user_id),
            now_p,
        )
        .await?;

        write_audit_log(
            &tx,
            AuditLogEntry {
                organization_id: &auth.session.organization_id,
                actor_id: Some(&auth.session.user_id),
                action: "journey.state_updated",
                entity_type: "PatientJourneyState",
                entity_id: Some(&state_id),
                ip_address: client_ip.as_deref(),
                metadata: Some(json!({
                    "patientId": patient.id,
                    "odontogramTeeth": odontogram_teeth,
                    "source": "clinical_timeline",
                })),
            },
        )
        .await?;
        journey_state_id = Some(state_id);
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id: Some(&auth.session.user_id),
            action: "clinical_note.created",
            entity_type: "ClinicalNote",
            entity_id: Some(&note_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "patientId": patient.id,
                "finalized": finalize,
                "journeyStateId": journey_state_id,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(ClinicalNoteMutationResponse {
            ok: true,
            note_id,
            patient_id: patient.id,
            locked_at: if finalize {
                Some(format_iso_utc(now)?)
            } else {
                None
            },
            journey_state_id,
            already_locked: None,
        }),
    ))
}

/// POST /api/v1/clinical/notes/lock
pub async fn lock_clinical_note(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<LockClinicalNoteRequest>,
) -> ApiResult<Json<ClinicalNoteMutationResponse>> {
    auth.require_view(ViewKey::Clinical)?;
    auth.require_action(ActionKey::ClinicalNoteSign)?;

    let note_id = payload.note_id.trim().to_owned();
    if note_id.is_empty() {
        return Err(ApiError::BadRequest("Clinical note ID is required."));
    }

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("clinical_note", &note_id)]).await?;

    let note = find_accessible_clinical_note_for_update(&tx, &auth, &note_id)
        .await?
        .ok_or(ApiError::NotFound)?;

    if let Some(existing_locked_at) = note.locked_at {
        tx.commit().await?;
        return Ok(Json(ClinicalNoteMutationResponse {
            ok: true,
            note_id: note.id,
            patient_id: note.patient_id,
            locked_at: Some(format_iso_utc(existing_locked_at.assume_utc())?),
            journey_state_id: None,
            already_locked: Some(true),
        }));
    }

    let now = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now);

    let updated = tx
        .execute(
            r#"UPDATE "ClinicalNote"
               SET "lockedAt" = $1, "updatedAt" = $1
               WHERE "id" = $2 AND "lockedAt" IS NULL"#,
            &[&now_p, &note.id],
        )
        .await?;

    if updated != 1 {
        return Err(ApiError::Conflict(
            "Clinical note was already signed or locked.",
        ));
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id: database_actor_id(&auth.session.user_id),
            action: "clinical_note.locked",
            entity_type: "ClinicalNote",
            entity_id: Some(&note.id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "patientId": note.patient_id,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(ClinicalNoteMutationResponse {
        ok: true,
        note_id: note.id,
        patient_id: note.patient_id,
        locked_at: Some(format_iso_utc(now)?),
        journey_state_id: None,
        already_locked: Some(false),
    }))
}

/// POST /api/v1/clinical/notes/amend
///
/// Clinical immutability invariant: NEVER overwrites a signed/locked clinical note in place.
/// Creates a linked, immediately locked amendment record and writes an immutable audit log
/// in the same database transaction.
pub async fn amend_clinical_note(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<AmendClinicalNoteRequest>,
) -> ApiResult<(StatusCode, Json<AmendClinicalNoteResponse>)> {
    auth.require_view(ViewKey::Clinical)?;
    auth.require_action(ActionKey::ClinicalNoteAmend)?;

    let original_note_id = payload.note_id.trim().to_owned();
    let reason = payload.reason.trim().to_owned();
    let subjective = normalize_optional_str(payload.subjective.as_deref());
    let objective = normalize_optional_str(payload.objective.as_deref());
    let assessment = normalize_optional_str(payload.assessment.as_deref());
    let prognosis = normalize_optional_str(payload.prognosis.as_deref());
    let plan = normalize_optional_str(payload.plan.as_deref());

    if original_note_id.is_empty() || reason.is_empty() || reason.len() > 1000 {
        return Err(ApiError::BadRequest(
            "Original note ID and an amendment reason (1-1000 chars) are required.",
        ));
    }

    if subjective.is_none()
        && objective.is_none()
        && assessment.is_none()
        && prognosis.is_none()
        && plan.is_none()
    {
        return Err(ApiError::BadRequest(
            "At least one clinical note section must be provided in an amendment.",
        ));
    }

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("clinical_note", &original_note_id)]).await?;

    let original = find_accessible_clinical_note_for_update(&tx, &auth, &original_note_id)
        .await?
        .ok_or(ApiError::NotFound)?;

    if original.locked_at.is_none() {
        return Err(ApiError::Conflict(
            "Only signed/locked clinical notes can be amended.",
        ));
    }

    let author_exists = tx
        .query_opt(
            r#"SELECT "id"
               FROM "User"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "active" = true"#,
            &[&auth.session.user_id, &auth.session.organization_id],
        )
        .await?;
    if author_exists.is_none() {
        return Err(ApiError::Forbidden);
    }

    let now = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now);
    let amendment_note_id = generate_id("note_")?;

    let amendment_header = format!("[Amendment to {original_note_id}] Reason: {reason}");
    let amended_assessment = match assessment.as_deref() {
        Some(text) => Some(format!("{amendment_header}\n\n{text}")),
        None => Some(amendment_header),
    };

    let mut amended_fields: Vec<&'static str> = Vec::new();
    if subjective.is_some() {
        amended_fields.push("subjective");
    }
    if objective.is_some() {
        amended_fields.push("objective");
    }
    if assessment.is_some() {
        amended_fields.push("assessment");
    }
    if prognosis.is_some() {
        amended_fields.push("prognosis");
    }
    if plan.is_some() {
        amended_fields.push("plan");
    }

    // Insert a brand-new, signed revision row; the original row is never modified.
    tx.execute(
        r#"INSERT INTO "ClinicalNote"
            ("id", "patientId", "authorId", "subjective", "objective", "assessment",
             "prognosis", "plan", "lockedAt", "createdAt", "updatedAt")
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $9, $9)"#,
        &[
            &amendment_note_id,
            &original.patient_id,
            &auth.session.user_id,
            &subjective,
            &objective,
            &amended_assessment,
            &prognosis,
            &plan,
            &now_p,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id: Some(&auth.session.user_id),
            action: "clinical_note.amended",
            entity_type: "ClinicalNote",
            entity_id: Some(&amendment_note_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "originalNoteId": original.id,
                "amendmentNoteId": amendment_note_id,
                "patientId": original.patient_id,
                "reason": reason,
                "amendedFields": amended_fields,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(AmendClinicalNoteResponse {
            ok: true,
            original_note_id: original.id,
            amendment_note_id,
            patient_id: original.patient_id,
            locked_at: format_iso_utc(now)?,
        }),
    ))
}

// ============================================================================
// Odontogram Handlers (Save Snapshot + Revision History, Reset All Stages)
// ============================================================================

/// POST /api/v1/journey/odontogram
pub async fn save_patient_odontogram(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<SaveOdontogramRequest>,
) -> ApiResult<Json<SaveOdontogramResponse>> {
    auth.require_view(ViewKey::Journey)?;
    auth.require_action(ActionKey::ClinicalOdontogramUpdate)?;

    let patient_id = payload.patient_id.trim().to_owned();
    if patient_id.is_empty() {
        return Err(ApiError::BadRequest("Patient ID is required."));
    }
    if let Some(expected_rev) = payload.expected_revision
        && expected_rev < 0
    {
        return Err(ApiError::BadRequest(
            "Expected odontogram revision must be non-negative.",
        ));
    }

    let snapshot = normalize_odontogram_data(&payload.data)
        .map_err(|_| ApiError::BadRequest("Odontogram contains invalid data."))?;

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let patient = find_accessible_patient(&tx, &auth, &patient_id)
        .await?
        .ok_or(ApiError::NotFound)?;

    lock_resources_ordered(&tx, &[("patient_odontogram", &patient.id)]).await?;

    let current = tx
        .query_opt(
            r#"SELECT "id", "initialRevision", "expectedRevision", "currentRevision"
               FROM "PatientOdontogram"
               WHERE "organizationId" = $1
                 AND "patientId" = $2
               FOR UPDATE"#,
            &[&auth.session.organization_id, &patient.id],
        )
        .await?;

    let now = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now);

    let (revision, initialized_current) = match current {
        None => {
            if payload.stage != OdontogramStage::Initial
                || !matches!(payload.expected_revision, None | Some(0))
            {
                return Err(ApiError::Conflict(
                    "Odontogram was updated elsewhere. Please reload the record.",
                ));
            }

            let odontogram_id = generate_id("odo_")?;
            tx.execute(
                r#"INSERT INTO "PatientOdontogram"
                    ("id", "organizationId", "clinicId", "patientId",
                     "initialSnapshot", "expectedSnapshot", "currentSnapshot",
                     "initialRevision", "expectedRevision", "currentRevision",
                     "initialUpdatedAt", "expectedUpdatedAt", "currentUpdatedAt",
                     "updatedById", "createdAt", "updatedAt")
                   VALUES ($1, $2, $3, $4, $5, NULL, $5, 1, 0, 1, $6, NULL, $6, $7, $6, $6)"#,
                &[
                    &odontogram_id,
                    &auth.session.organization_id,
                    &patient.clinic_id,
                    &patient.id,
                    &snapshot,
                    &now_p,
                    &actor_id,
                ],
            )
            .await
            .map_err(map_unique_to_conflict)?;

            for rev_stage in [OdontogramStage::Initial, OdontogramStage::Current] {
                let rev_id = generate_id("odorev_")?;
                let stage_str = rev_stage.as_str();
                tx.execute(
                    r#"INSERT INTO "PatientOdontogramRevision"
                        ("id", "organizationId", "clinicId", "patientId", "odontogramId",
                         "stage", "revision", "snapshot", "createdById", "createdAt")
                       VALUES ($1, $2, $3, $4, $5, $6::text::"OdontogramStage", 1, $7, $8, $9)"#,
                    &[
                        &rev_id,
                        &auth.session.organization_id,
                        &patient.clinic_id,
                        &patient.id,
                        &odontogram_id,
                        &stage_str,
                        &snapshot,
                        &actor_id,
                        &now_p,
                    ],
                )
                .await
                .map_err(map_unique_to_conflict)?;
            }

            write_audit_log(
                &tx,
                AuditLogEntry {
                    organization_id: &auth.session.organization_id,
                    actor_id,
                    action: "patient.odontogram.updated",
                    entity_type: "PatientOdontogram",
                    entity_id: Some(&odontogram_id),
                    ip_address: client_ip.as_deref(),
                    metadata: Some(json!({
                        "patientId": patient.id,
                        "stage": payload.stage.as_str(),
                        "revision": 1,
                    })),
                },
            )
            .await?;

            (1, true)
        }
        Some(row) => {
            let odontogram_id: String = row.get(0);
            let initial_rev: i32 = row.get(1);
            let expected_rev: i32 = row.get(2);
            let current_rev: i32 = row.get(3);

            let current_stage_rev = match payload.stage {
                OdontogramStage::Initial => initial_rev,
                OdontogramStage::Expected => expected_rev,
                OdontogramStage::Current => current_rev,
            };

            if payload.expected_revision != Some(current_stage_rev) {
                return Err(ApiError::Conflict(
                    "Odontogram was updated elsewhere. Please reload the record.",
                ));
            }

            let next_rev = current_stage_rev + 1;
            let update_sql = match payload.stage {
                OdontogramStage::Initial => {
                    r#"UPDATE "PatientOdontogram"
                       SET "clinicId" = $1,
                           "initialSnapshot" = $2,
                           "initialRevision" = $3,
                           "initialUpdatedAt" = $4,
                           "updatedById" = $5,
                           "updatedAt" = $4
                       WHERE "id" = $6
                         AND "organizationId" = $7
                         AND "initialRevision" = $8"#
                }
                OdontogramStage::Expected => {
                    r#"UPDATE "PatientOdontogram"
                       SET "clinicId" = $1,
                           "expectedSnapshot" = $2,
                           "expectedRevision" = $3,
                           "expectedUpdatedAt" = $4,
                           "updatedById" = $5,
                           "updatedAt" = $4
                       WHERE "id" = $6
                         AND "organizationId" = $7
                         AND "expectedRevision" = $8"#
                }
                OdontogramStage::Current => {
                    r#"UPDATE "PatientOdontogram"
                       SET "clinicId" = $1,
                           "currentSnapshot" = $2,
                           "currentRevision" = $3,
                           "currentUpdatedAt" = $4,
                           "updatedById" = $5,
                           "updatedAt" = $4
                       WHERE "id" = $6
                         AND "organizationId" = $7
                         AND "currentRevision" = $8"#
                }
            };

            let updated = tx
                .execute(
                    update_sql,
                    &[
                        &patient.clinic_id,
                        &snapshot,
                        &next_rev,
                        &now_p,
                        &actor_id,
                        &odontogram_id,
                        &auth.session.organization_id,
                        &current_stage_rev,
                    ],
                )
                .await
                .map_err(map_unique_to_conflict)?;

            if updated != 1 {
                return Err(ApiError::Conflict(
                    "Odontogram was updated elsewhere. Please reload the record.",
                ));
            }

            let rev_id = generate_id("odorev_")?;
            let stage_str = payload.stage.as_str();
            tx.execute(
                r#"INSERT INTO "PatientOdontogramRevision"
                    ("id", "organizationId", "clinicId", "patientId", "odontogramId",
                     "stage", "revision", "snapshot", "createdById", "createdAt")
                   VALUES ($1, $2, $3, $4, $5, $6::text::"OdontogramStage", $7, $8, $9, $10)"#,
                &[
                    &rev_id,
                    &auth.session.organization_id,
                    &patient.clinic_id,
                    &patient.id,
                    &odontogram_id,
                    &stage_str,
                    &next_rev,
                    &snapshot,
                    &actor_id,
                    &now_p,
                ],
            )
            .await
            .map_err(map_unique_to_conflict)?;

            write_audit_log(
                &tx,
                AuditLogEntry {
                    organization_id: &auth.session.organization_id,
                    actor_id,
                    action: "patient.odontogram.updated",
                    entity_type: "PatientOdontogram",
                    entity_id: Some(&odontogram_id),
                    ip_address: client_ip.as_deref(),
                    metadata: Some(json!({
                        "patientId": patient.id,
                        "stage": stage_str,
                        "revision": next_rev,
                    })),
                },
            )
            .await?;

            (next_rev, false)
        }
    };

    tx.commit().await?;

    Ok(Json(SaveOdontogramResponse {
        ok: true,
        stage: payload.stage,
        revision,
        updated_at: format_iso_utc(now)?,
        initialized_current,
    }))
}

/// POST /api/v1/journey/odontogram/reset
pub async fn reset_patient_odontogram_stages(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<ResetOdontogramStagesRequest>,
) -> ApiResult<Json<ResetOdontogramStagesResponse>> {
    auth.require_view(ViewKey::Journey)?;
    auth.require_action(ActionKey::ClinicalOdontogramUpdate)?;

    let patient_id = payload.patient_id.trim().to_owned();
    if patient_id.is_empty()
        || payload.expected_revisions.initial < 0
        || payload.expected_revisions.current < 0
        || payload.expected_revisions.expected < 0
    {
        return Err(ApiError::BadRequest("Invalid odontogram reset parameters."));
    }

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);
    let blank_snapshot = empty_odontogram_snapshot();

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let patient = find_accessible_patient(&tx, &auth, &patient_id)
        .await?
        .ok_or(ApiError::NotFound)?;

    lock_resources_ordered(&tx, &[("patient_odontogram", &patient.id)]).await?;

    let current = tx
        .query_opt(
            r#"SELECT "id", "initialRevision", "currentRevision", "expectedRevision"
               FROM "PatientOdontogram"
               WHERE "organizationId" = $1
                 AND "patientId" = $2
               FOR UPDATE"#,
            &[&auth.session.organization_id, &patient.id],
        )
        .await?;

    let Some(row) = current else {
        return Err(ApiError::Conflict(
            "Odontogram was updated elsewhere. Please reload the record.",
        ));
    };

    let odontogram_id: String = row.get(0);
    let cur_initial: i32 = row.get(1);
    let cur_current: i32 = row.get(2);
    let cur_expected: i32 = row.get(3);

    if cur_initial != payload.expected_revisions.initial
        || cur_current != payload.expected_revisions.current
        || cur_expected != payload.expected_revisions.expected
    {
        return Err(ApiError::Conflict(
            "Odontogram was updated elsewhere. Please reload the record.",
        ));
    }

    let next_initial = cur_initial + 1;
    let next_current = cur_current + 1;
    let next_expected = cur_expected + 1;
    let now = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now);

    let updated = tx
        .execute(
            r#"UPDATE "PatientOdontogram"
               SET "clinicId" = $1,
                   "initialSnapshot" = $2,
                   "currentSnapshot" = $2,
                   "expectedSnapshot" = $2,
                   "initialRevision" = $3,
                   "currentRevision" = $4,
                   "expectedRevision" = $5,
                   "initialUpdatedAt" = $6,
                   "currentUpdatedAt" = $6,
                   "expectedUpdatedAt" = $6,
                   "updatedById" = $7,
                   "updatedAt" = $6
               WHERE "id" = $8
                 AND "organizationId" = $9
                 AND "initialRevision" = $10
                 AND "currentRevision" = $11
                 AND "expectedRevision" = $12"#,
            &[
                &patient.clinic_id,
                &blank_snapshot,
                &next_initial,
                &next_current,
                &next_expected,
                &now_p,
                &actor_id,
                &odontogram_id,
                &auth.session.organization_id,
                &cur_initial,
                &cur_current,
                &cur_expected,
            ],
        )
        .await
        .map_err(map_unique_to_conflict)?;

    if updated != 1 {
        return Err(ApiError::Conflict(
            "Odontogram was updated elsewhere. Please reload the record.",
        ));
    }

    for (stage, rev) in [
        (OdontogramStage::Initial, next_initial),
        (OdontogramStage::Current, next_current),
        (OdontogramStage::Expected, next_expected),
    ] {
        let rev_id = generate_id("odorev_")?;
        let stage_str = stage.as_str();
        tx.execute(
            r#"INSERT INTO "PatientOdontogramRevision"
                ("id", "organizationId", "clinicId", "patientId", "odontogramId",
                 "stage", "revision", "snapshot", "createdById", "createdAt")
               VALUES ($1, $2, $3, $4, $5, $6::text::"OdontogramStage", $7, $8, $9, $10)"#,
            &[
                &rev_id,
                &auth.session.organization_id,
                &patient.clinic_id,
                &patient.id,
                &odontogram_id,
                &stage_str,
                &rev,
                &blank_snapshot,
                &actor_id,
                &now_p,
            ],
        )
        .await
        .map_err(map_unique_to_conflict)?;

        write_audit_log(
            &tx,
            AuditLogEntry {
                organization_id: &auth.session.organization_id,
                actor_id,
                action: "patient.odontogram.updated",
                entity_type: "PatientOdontogram",
                entity_id: Some(&odontogram_id),
                ip_address: client_ip.as_deref(),
                metadata: Some(json!({
                    "patientId": patient.id,
                    "stage": stage_str,
                    "revision": rev,
                })),
            },
        )
        .await?;
    }

    tx.commit().await?;

    Ok(Json(ResetOdontogramStagesResponse {
        ok: true,
        revisions: OdontogramRevisionsOutput {
            initial: next_initial,
            current: next_current,
            expected: next_expected,
        },
        updated_at: format_iso_utc(now)?,
    }))
}

// ============================================================================
// Treatment Plan Handlers (Create, Accept)
// ============================================================================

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
    let total_str = format_decimal_2(total_amount);
    let due_str = format_decimal_2(patient_due);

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
        let est_str = format_decimal_2(phase.estimated_amount);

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

// ============================================================================
// Treatment Service Handlers (Create, Update Discount, Delete, Record Progress)
// ============================================================================

/// POST /api/v1/journey/treatment-services
pub async fn create_journey_treatment_services(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateTreatmentServicesRequest>,
) -> ApiResult<(StatusCode, Json<CreateTreatmentServicesResponse>)> {
    auth.require_view(ViewKey::Journey)?;
    auth.require_action(ActionKey::TreatmentPlanCreate)?;

    if auth.session.user_id.starts_with("demo-") {
        return Err(ApiError::Forbidden);
    }

    let patient_id = payload.patient_id.trim().to_owned();
    let catalog_item_id = payload.service_catalog_item_id.trim().to_owned();
    let diagnosis = payload
        .diagnosis
        .as_deref()
        .map(str::trim)
        .unwrap_or_default()
        .to_owned();

    let mut targets: Vec<String> = payload
        .targets
        .into_iter()
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty())
        .collect();
    if targets.is_empty()
        && let Some(ref raw) = payload.targets_text
    {
        targets = raw
            .lines()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
            .collect();
    }

    if patient_id.is_empty() || catalog_item_id.is_empty() || targets.is_empty() {
        return Err(ApiError::BadRequest(
            "Patient ID, service catalog item ID, and at least one target are required.",
        ));
    }

    let treatment_plan_id = normalize_optional_str(payload.treatment_plan_id.as_deref());
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let patient = find_accessible_patient(&tx, &auth, &patient_id)
        .await?
        .ok_or(ApiError::NotFound)?;

    let catalog_row = tx
        .query_opt(
            r#"SELECT
                s."id",
                s."code",
                s."name",
                s."defaultPrice"::double precision,
                s."defaultCompensationRuleId",
                r."code",
                r."name",
                r."version"
               FROM "ServiceCatalogItem" s
               LEFT JOIN "ServiceCompensationRule" r ON r."id" = s."defaultCompensationRuleId"
               WHERE s."id" = $1
                 AND s."organizationId" = $2
                 AND s."status" = 'ACTIVE'::"ServiceCatalogStatus""#,
            &[&catalog_item_id, &auth.session.organization_id],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    if let Some(ref plan_id) = treatment_plan_id {
        let plan_ok = tx
            .query_opt(
                r#"SELECT 1 FROM "TreatmentPlan" WHERE "id" = $1 AND "patientId" = $2"#,
                &[plan_id, &patient.id],
            )
            .await?;
        if plan_ok.is_none() {
            return Err(ApiError::NotFound);
        }
    }

    let catalog_id: String = catalog_row.get(0);
    let catalog_code: String = catalog_row.get(1);
    let catalog_name: String = catalog_row.get(2);
    let default_price: f64 = catalog_row.get(3);
    let comp_rule_id: Option<String> = catalog_row.get(4);
    let comp_rule_code: Option<String> = catalog_row.get(5);
    let comp_rule_name: Option<String> = catalog_row.get(6);
    let comp_rule_version: Option<String> = catalog_row.get(7);

    lock_resources_ordered(&tx, &[("patient_treatment_services", &patient.id)]).await?;

    let existing_count: i64 = tx
        .query_one(
            r#"SELECT COUNT(*)::bigint
               FROM "TreatmentService"
               WHERE "patientId" = $1
                 AND "serviceCatalogItemId" = $2"#,
            &[&patient.id, &catalog_id],
        )
        .await?
        .get(0);

    let now_p = to_utc_primitive(OffsetDateTime::now_utc());
    let patient_code = patient_code_from_id(&patient.id);
    let price_str = format_decimal_2(default_price);
    let mut service_ids = Vec::with_capacity(targets.len());
    let mut service_codes = Vec::with_capacity(targets.len());

    for (index, target) in targets.iter().enumerate() {
        let sequence = existing_count + i64::try_from(index).unwrap_or(0) + 1;
        let service_code = format!("{patient_code}-{catalog_code}{sequence:02}");
        let service_id = generate_id("tsvc_")?;
        let teeth = target_to_teeth(target);

        tx.execute(
            r#"INSERT INTO "TreatmentService"
                ("id", "organizationId", "clinicId", "patientId", "treatmentPlanId",
                 "serviceCatalogItemId", "compensationRuleId", "compensationRuleCode",
                 "compensationRuleName", "compensationRuleVersion", "createdById",
                 "serviceCode", "serviceName", "targetSummary", "teeth", "status",
                 "finalPrice", "currentProgressPercent", "createdAt", "updatedAt")
               VALUES (
                 $1, $2, $3, $4, $5,
                 $6, $7, $8,
                 $9, $10, $11,
                 $12, $13, $14, $15, 'PLANNED'::"TreatmentServiceStatus",
                 $16::text::numeric, 0, $17, $17
               )"#,
            &[
                &service_id,
                &auth.session.organization_id,
                &patient.clinic_id,
                &patient.id,
                &treatment_plan_id,
                &catalog_id,
                &comp_rule_id,
                &comp_rule_code,
                &comp_rule_name,
                &comp_rule_version,
                &auth.session.user_id,
                &service_code,
                &catalog_name,
                &diagnosis,
                &teeth,
                &price_str,
                &now_p,
            ],
        )
        .await?;

        service_ids.push(service_id);
        service_codes.push(service_code);
    }

    let empty_teeth: Vec<String> = Vec::new();
    let empty_selected = json!({ "selectedTargets": [] });
    tx.execute(
        r#"UPDATE "PatientJourneyState"
           SET "odontogramTeeth" = $1,
               "odontogramSnapshot" = $2,
               "updatedById" = $3,
               "updatedAt" = $4
           WHERE "patientId" = $5
             AND "organizationId" = $6"#,
        &[
            &empty_teeth,
            &empty_selected,
            &actor_id,
            &now_p,
            &patient.id,
            &auth.session.organization_id,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: "journey.treatment_services_created",
            entity_type: "TreatmentService",
            entity_id: Some(&patient.id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "serviceCatalogItemId": catalog_id,
                "targets": targets,
                "diagnosis": diagnosis,
                "serviceIds": service_ids,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(CreateTreatmentServicesResponse {
            ok: true,
            patient_id: patient.id,
            service_ids,
            service_codes,
        }),
    ))
}

/// POST /api/v1/journey/treatment-services/discount
pub async fn update_journey_treatment_service_discount(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateTreatmentServiceDiscountRequest>,
) -> ApiResult<Json<UpdateTreatmentServiceDiscountResponse>> {
    auth.require_view(ViewKey::Journey)?;
    auth.require_action(ActionKey::TreatmentPlanCreate)?;

    let service_id = payload.treatment_service_id.trim().to_owned();
    if service_id.is_empty() || !payload.discount.is_finite() || payload.discount < 0.0 {
        return Err(ApiError::BadRequest(
            "Valid treatmentServiceId and non-negative discount are required.",
        ));
    }

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("treatment_service", &service_id)]).await?;

    let service_row = tx
        .query_opt(
            r#"SELECT
                ts."id",
                ts."patientId",
                ts."finalPrice"::double precision,
                sc."defaultPrice"::double precision
               FROM "TreatmentService" ts
               LEFT JOIN "ServiceCatalogItem" sc ON sc."id" = ts."serviceCatalogItemId"
               WHERE ts."id" = $1
                 AND ts."organizationId" = $2
                 AND ts."clinicId" = ANY($3)
               FOR UPDATE OF ts"#,
            &[
                &service_id,
                &auth.session.organization_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_service_id: String = service_row.get(0);
    let patient_id: String = service_row.get(1);
    let current_final_price: f64 = service_row.get(2);
    let catalog_default_price: Option<f64> = service_row.get(3);

    let active_invoice_total: f64 = tx
        .query_one(
            r#"SELECT COALESCE(SUM(ii."amount"), 0)::double precision
               FROM "InvoiceItem" ii
               JOIN "Invoice" inv ON inv."id" = ii."invoiceId"
               WHERE ii."treatmentServiceId" = $1
                 AND inv."status" <> 'VOID'::"InvoiceStatus""#,
            &[&found_service_id],
        )
        .await?
        .get(0);

    let receipt_alloc_count: i64 = tx
        .query_one(
            r#"SELECT COUNT(*)::bigint
               FROM "ReceiptAllocation"
               WHERE "treatmentServiceId" = $1"#,
            &[&found_service_id],
        )
        .await?
        .get(0);

    if active_invoice_total > 0.0 || receipt_alloc_count > 0 {
        return Err(ApiError::Conflict(
            "Treatment service price is locked by existing invoices or receipts.",
        ));
    }

    let list_price = catalog_default_price.unwrap_or(current_final_price);
    let applied_discount = payload.discount.min(list_price).max(0.0);
    let final_price = (list_price - applied_discount).max(0.0);
    let final_price_str = format_decimal_2(final_price);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    tx.execute(
        r#"UPDATE "TreatmentService"
           SET "finalPrice" = $1::text::numeric, "updatedAt" = $2
           WHERE "id" = $3 AND "organizationId" = $4"#,
        &[
            &final_price_str,
            &now_p,
            &found_service_id,
            &auth.session.organization_id,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: "journey.treatment_service_discount_updated",
            entity_type: "TreatmentService",
            entity_id: Some(&found_service_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "patientId": patient_id,
                "listPrice": list_price,
                "discount": applied_discount,
                "finalPrice": final_price,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(UpdateTreatmentServiceDiscountResponse {
        ok: true,
        treatment_service_id: found_service_id,
        patient_id,
        list_price,
        discount: applied_discount,
        final_price,
    }))
}

/// POST /api/v1/journey/treatment-services/delete
///
/// Enforces `ActionKey::TreatmentServiceDelete` (OWNER only) and blocks deletion
/// whenever any clinical or financial history exists on the service.
pub async fn delete_journey_treatment_service(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<DeleteTreatmentServiceRequest>,
) -> ApiResult<Json<DeleteTreatmentServiceResponse>> {
    auth.require_view(ViewKey::Journey)?;
    auth.require_action(ActionKey::TreatmentServiceDelete)?;

    let service_id = payload.treatment_service_id.trim().to_owned();
    if service_id.is_empty() {
        return Err(ApiError::BadRequest("treatmentServiceId is required."));
    }

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("treatment_service", &service_id)]).await?;

    let service_row = tx
        .query_opt(
            r#"SELECT
                "id",
                "patientId",
                "serviceCode",
                "serviceName",
                "status"::text,
                "currentProgressPercent"::double precision
               FROM "TreatmentService"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)
               FOR UPDATE"#,
            &[
                &service_id,
                &auth.session.organization_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_service_id: String = service_row.get(0);
    let patient_id: String = service_row.get(1);
    let service_code: String = service_row.get(2);
    let service_name: String = service_row.get(3);
    let status: String = service_row.get(4);
    let progress_pct: f64 = service_row.get(5);

    let history_row = tx
        .query_one(
            r#"SELECT
                EXISTS(SELECT 1 FROM "InvoiceItem" WHERE "treatmentServiceId" = $1),
                EXISTS(SELECT 1 FROM "ReceiptAllocation" WHERE "treatmentServiceId" = $1),
                EXISTS(SELECT 1 FROM "TreatmentServiceProgressEvent" WHERE "treatmentServiceId" = $1),
                EXISTS(SELECT 1 FROM "CompensationAccrual" WHERE "treatmentServiceId" = $1)"#,
            &[&found_service_id],
        )
        .await?;

    let has_invoice_items: bool = history_row.get(0);
    let has_receipt_allocs: bool = history_row.get(1);
    let has_progress_events: bool = history_row.get(2);
    let has_accruals: bool = history_row.get(3);

    let has_history = status != "PLANNED"
        || progress_pct > 0.0
        || has_invoice_items
        || has_receipt_allocs
        || has_progress_events
        || has_accruals;

    if has_history {
        return Err(ApiError::Conflict(
            "Treatment service cannot be deleted because it has clinical or financial history.",
        ));
    }

    tx.execute(
        r#"DELETE FROM "TreatmentService"
           WHERE "id" = $1 AND "organizationId" = $2"#,
        &[&found_service_id, &auth.session.organization_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: "journey.treatment_service_deleted",
            entity_type: "TreatmentService",
            entity_id: Some(&found_service_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "patientId": patient_id,
                "serviceCode": service_code,
                "serviceName": service_name,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(DeleteTreatmentServiceResponse {
        ok: true,
        treatment_service_id: found_service_id,
        patient_id,
    }))
}

/// POST /api/v1/journey/treatment-services/progress
pub async fn record_journey_service_progress(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<RecordServiceProgressRequest>,
) -> ApiResult<Json<RecordServiceProgressResponse>> {
    auth.require_view(ViewKey::Journey)?;
    auth.require_action(ActionKey::TreatmentServiceProgress)?;

    let service_id = payload.treatment_service_id.trim().to_owned();
    let performed_by_id = normalize_optional_str(payload.performed_by_id.as_deref())
        .unwrap_or_else(|| auth.session.user_id.clone());
    let clinical_support_id = normalize_optional_str(payload.clinical_support_id.as_deref());
    let assistant_primary_id = normalize_optional_str(payload.assistant_primary_id.as_deref());
    let assistant_secondary_id = normalize_optional_str(payload.assistant_secondary_id.as_deref());
    let note = normalize_optional_str(payload.note.as_deref());

    let to_progress_percent = parse_progress(payload.to_progress_percent).ok_or(
        ApiError::BadRequest("Progress percent must be between 0 and 100."),
    )?;

    if service_id.is_empty() || performed_by_id.is_empty() {
        return Err(ApiError::BadRequest(
            "treatmentServiceId and performedById are required.",
        ));
    }

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("treatment_service", &service_id)]).await?;

    let service_row = tx
        .query_opt(
            r#"SELECT
                "id",
                "clinicId",
                "patientId",
                "serviceCatalogItemId",
                "compensationRuleId",
                "compensationRuleCode",
                "compensationRuleName",
                "compensationRuleVersion",
                "createdById",
                "serviceCode",
                "serviceName",
                "finalPrice"::double precision,
                "currentProgressPercent"::double precision
               FROM "TreatmentService"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)
               FOR UPDATE"#,
            &[
                &service_id,
                &auth.session.organization_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_service_id: String = service_row.get(0);
    let service_clinic_id: String = service_row.get(1);
    let patient_id: String = service_row.get(2);
    let catalog_item_id: Option<String> = service_row.get(3);
    let comp_rule_id: Option<String> = service_row.get(4);
    let comp_rule_code: Option<String> = service_row.get(5);
    let comp_rule_name: Option<String> = service_row.get(6);
    let comp_rule_version: Option<String> = service_row.get(7);
    let created_by_id: String = service_row.get(8);
    let service_code: String = service_row.get(9);
    let service_name: String = service_row.get(10);
    let final_price: f64 = service_row.get(11);
    let from_progress_percent: f64 = service_row.get(12);

    let consultant_id = match payload.consultant_id {
        Some(explicit) => explicit,
        None => Some(created_by_id),
    };

    let mut unique_participants: Vec<String> = Vec::new();
    for candidate in [
        consultant_id.as_deref(),
        Some(performed_by_id.as_str()),
        clinical_support_id.as_deref(),
        assistant_primary_id.as_deref(),
        assistant_secondary_id.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        if !unique_participants.iter().any(|p| p == candidate) {
            unique_participants.push(candidate.to_owned());
        }
    }

    let valid_participant_count: i64 = tx
        .query_one(
            r#"SELECT COUNT(DISTINCT u."id")::bigint
               FROM "User" u
               JOIN "UserRoleAssignment" ura ON ura."userId" = u."id"
               WHERE u."id" = ANY($1)
                 AND u."organizationId" = $2
                 AND u."active" = true
                 AND ura."active" = true
                 AND ura."role" <> 'PATIENT'::"UserRole"
                 AND (ura."clinicId" IS NULL OR ura."clinicId" = $3)"#,
            &[
                &unique_participants,
                &auth.session.organization_id,
                &service_clinic_id,
            ],
        )
        .await?
        .get(0);

    if usize::try_from(valid_participant_count).unwrap_or(0) != unique_participants.len() {
        return Err(ApiError::BadRequest(
            "One or more treatment progress participants are invalid or outside clinic scope.",
        ));
    }

    if to_progress_percent < from_progress_percent {
        return Err(ApiError::Conflict(
            "Treatment progress percentage cannot regress.",
        ));
    }

    let progress_delta_percent = (to_progress_percent - from_progress_percent).max(0.0);
    let next_status = if to_progress_percent >= 100.0 {
        "COMPLETED"
    } else if to_progress_percent > 0.0 {
        "IN_PROGRESS"
    } else {
        "PLANNED"
    };

    let next_step_sequence: Option<i32> = if let Some(ref cat_id) = catalog_item_id {
        let target_pct = to_progress_percent.round() as i32;
        tx.query_opt(
            r#"SELECT "sequence"
               FROM "ServiceStep"
               WHERE "serviceId" = $1
                 AND "defaultProgress" = $2
               ORDER BY "sequence" ASC
               LIMIT 1"#,
            &[cat_id, &target_pct],
        )
        .await?
        .map(|r| r.get(0))
    } else {
        None
    };

    let now_p = to_utc_primitive(OffsetDateTime::now_utc());
    let progress_event_id = generate_id("pevt_")?;
    let from_str = format_decimal_2(from_progress_percent);
    let to_str = format_decimal_2(to_progress_percent);
    let delta_str = format_decimal_2(progress_delta_percent);

    tx.execute(
        r#"INSERT INTO "TreatmentServiceProgressEvent"
            ("id", "organizationId", "clinicId", "treatmentServiceId",
             "consultantId", "performedById", "clinicalSupportId",
             "assistantPrimaryId", "assistantSecondaryId",
             "fromProgressPercent", "toProgressPercent", "progressDeltaPercent",
             "note", "occurredAt", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4,
             $5, $6, $7,
             $8, $9,
             $10::text::numeric, $11::text::numeric, $12::text::numeric,
             $13, $14, $14, $14
           )"#,
        &[
            &progress_event_id,
            &auth.session.organization_id,
            &service_clinic_id,
            &found_service_id,
            &consultant_id,
            &performed_by_id,
            &clinical_support_id,
            &assistant_primary_id,
            &assistant_secondary_id,
            &from_str,
            &to_str,
            &delta_str,
            &note,
            &now_p,
        ],
    )
    .await?;

    if progress_delta_percent > 0.0 {
        let rule = load_compensation_rule(&tx, comp_rule_id.as_deref()).await?;
        let compensation = calculate_service_progress_compensation(
            final_price,
            progress_delta_percent,
            CompensationParticipants {
                consultant_id: consultant_id.as_deref(),
                operator_id: &performed_by_id,
                clinical_support_id: clinical_support_id.as_deref(),
                assistant_primary_id: assistant_primary_id.as_deref(),
                assistant_secondary_id: assistant_secondary_id.as_deref(),
            },
            &rule,
        );

        if compensation.total_compensation_amount > 0.0 {
            let accrual_id = generate_id("cacc_")?;
            let rule_snapshot = serde_json::to_value(&rule)
                .map_err(|err| ApiError::from_internal("comp_rule_snapshot", err))?;
            let svc_amt_str = format_decimal_2(final_price);
            let doc_pool_str = format_decimal_2(compensation.doctor_pool_amount);
            let asst_pool_str = format_decimal_2(compensation.assistant_pool_amount);
            let total_comp_str = format_decimal_2(compensation.total_compensation_amount);

            tx.execute(
                r#"INSERT INTO "CompensationAccrual"
                    ("id", "organizationId", "clinicId", "treatmentServiceId", "progressEventId",
                     "ruleId", "ruleCode", "ruleName", "ruleVersion", "ruleSnapshot",
                     "status", "serviceAmount", "earnedProgressPercent",
                     "doctorPoolAmount", "assistantPoolAmount", "totalAmount",
                     "createdAt", "updatedAt")
                   VALUES (
                     $1, $2, $3, $4, $5,
                     $6, $7, $8, $9, $10,
                     'EARNED'::"CompensationAccrualStatus", $11::text::numeric, $12::text::numeric,
                     $13::text::numeric, $14::text::numeric, $15::text::numeric,
                     $16, $16
                   )"#,
                &[
                    &accrual_id,
                    &auth.session.organization_id,
                    &service_clinic_id,
                    &found_service_id,
                    &progress_event_id,
                    &comp_rule_id,
                    &comp_rule_code,
                    &comp_rule_name,
                    &comp_rule_version,
                    &rule_snapshot,
                    &svc_amt_str,
                    &delta_str,
                    &doc_pool_str,
                    &asst_pool_str,
                    &total_comp_str,
                    &now_p,
                ],
            )
            .await?;

            for line in &compensation.lines {
                let line_id = generate_id("caccl_")?;
                let share_str = format_decimal_2(line.share_percent);
                let amt_str = format_decimal_2(line.amount);
                tx.execute(
                    r#"INSERT INTO "CompensationAccrualLine"
                        ("id", "organizationId", "clinicId", "accrualId", "userId",
                         "pool", "role", "sharePercent", "amount",
                         "resolvedFromFallback", "sourceRole", "createdAt", "updatedAt")
                       VALUES (
                         $1, $2, $3, $4, $5,
                         $6::text::"ServiceCompensationPool", $7::text::"ServiceCompensationRole",
                         $8::text::numeric, $9::text::numeric,
                         $10, $11::text::"ServiceCompensationRole", $12, $12
                       )"#,
                    &[
                        &line_id,
                        &auth.session.organization_id,
                        &service_clinic_id,
                        &accrual_id,
                        &line.participant_id,
                        &line.pool,
                        &line.role,
                        &share_str,
                        &amt_str,
                        &line.resolved_from_fallback,
                        &line.source_role,
                        &now_p,
                    ],
                )
                .await?;
            }
        }

        if let Some(ref cat_id) = catalog_item_id {
            consume_service_materials(
                &tx,
                &auth.session.organization_id,
                &service_clinic_id,
                cat_id,
                &service_code,
                &service_name,
                &progress_event_id,
                progress_delta_percent,
                &performed_by_id,
                now_p,
            )
            .await?;
        }
    }

    tx.execute(
        r#"UPDATE "TreatmentService"
           SET "currentProgressPercent" = $1::text::numeric,
               "currentStepSequence" = $2,
               "status" = $3::text::"TreatmentServiceStatus",
               "updatedAt" = $4
           WHERE "id" = $5 AND "organizationId" = $6"#,
        &[
            &to_str,
            &next_step_sequence,
            &next_status,
            &now_p,
            &found_service_id,
            &auth.session.organization_id,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: "journey.treatment_service_progress_recorded",
            entity_type: "TreatmentServiceProgressEvent",
            entity_id: Some(&progress_event_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "patientId": patient_id,
                "treatmentServiceId": found_service_id,
                "fromProgressPercent": from_progress_percent,
                "toProgressPercent": to_progress_percent,
                "progressDeltaPercent": progress_delta_percent,
                "status": next_status,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(RecordServiceProgressResponse {
        ok: true,
        progress_event_id,
        treatment_service_id: found_service_id,
        patient_id,
        from_progress_percent,
        to_progress_percent,
        status: next_status.to_owned(),
    }))
}

// ============================================================================
// Journey State & Comment Handlers
// ============================================================================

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

    let treatment_goal = normalize_optional_str(payload.treatment_goal.as_deref());
    let treatment_plan = normalize_optional_str(payload.treatment_plan.as_deref());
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

/// POST /api/v1/journey/comments
pub async fn create_journey_comment(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    submission: Submission<CreateJourneyCommentRequest>,
) -> ApiResult<(StatusCode, Json<CreateJourneyCommentResponse>)> {
    auth.require_view(ViewKey::Journey)?;
    auth.require_action(ActionKey::PatientUpdate)?;

    let Submission {
        data: payload,
        files,
    } = submission;

    let patient_id = payload.patient_id.trim().to_owned();
    let body = normalize_optional_str(payload.body.as_deref());
    let mut file_ids: Vec<String> = Vec::new();
    for raw_id in payload.patient_file_ids {
        let trimmed = raw_id.trim();
        if !trimmed.is_empty() && !file_ids.iter().any(|existing| existing == trimmed) {
            file_ids.push(trimmed.to_owned());
        }
    }

    if patient_id.is_empty() || (body.is_none() && file_ids.is_empty() && files.is_empty()) {
        return Err(ApiError::BadRequest(
            "Patient ID and either comment body or attachments are required.",
        ));
    }
    if file_ids.len() + files.len() > MAX_JOURNEY_COMMENT_FILES {
        return Err(ApiError::BadRequest(
            "A journey comment can attach at most 10 files.",
        ));
    }

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let mut db = state.pool.get().await?;

    let mut staged = Vec::with_capacity(files.len());
    if !files.is_empty() {
        ensure_uploads_allowed(&db, &auth).await?;
        let root = storage_root(&state)?;
        let tx = db.transaction().await?;
        let patient = find_accessible_patient(&tx, &auth, &patient_id)
            .await?
            .ok_or(ApiError::NotFound)?;
        tx.rollback().await?;
        for file in files {
            let owner = PatientFileOwner {
                organization_id: &auth.session.organization_id,
                clinic_id: &patient.clinic_id,
                patient_id: &patient.id,
                uploaded_by_id: actor_id,
            };
            match stage_patient_file(&db, &root, owner, file).await {
                Ok(file) => staged.push(file),
                Err(err) => {
                    release_staged_files(&db, &staged, "patient-file-object-write-failed").await;
                    return Err(err);
                }
            }
        }
    }

    let saved = save_journey_comment(
        &mut db,
        &auth,
        NewJourneyComment {
            patient_id: &patient_id,
            body,
            file_ids,
            staged: &staged,
            client_ip: client_ip.as_deref(),
        },
    )
    .await;
    match saved {
        Ok(response) => Ok((StatusCode::CREATED, Json(response))),
        Err(err) => {
            // Never unlink here: the commit may have succeeded with only its reply
            // lost, and cleanup deletes an object only while its stage is uncommitted.
            release_staged_files(&db, &staged, "patient-file-domain-commit-failed").await;
            Err(err)
        }
    }
}

async fn release_staged_files(
    db: &deadpool_postgres::Object,
    staged: &[StagedPatientFile],
    error_code: &str,
) {
    for file in staged {
        release_failed_upload(db, &file.stage_id, error_code).await;
    }
}

struct NewJourneyComment<'a> {
    patient_id: &'a str,
    body: Option<String>,
    file_ids: Vec<String>,
    staged: &'a [StagedPatientFile],
    client_ip: Option<&'a str>,
}

async fn save_journey_comment(
    db: &mut deadpool_postgres::Object,
    auth: &AuthContext,
    comment: NewJourneyComment<'_>,
) -> ApiResult<CreateJourneyCommentResponse> {
    let NewJourneyComment {
        patient_id,
        body,
        mut file_ids,
        staged,
        client_ip,
    } = comment;
    let actor_id = database_actor_id(&auth.session.user_id);
    let tx = db.transaction().await?;

    let patient = find_accessible_patient(&tx, auth, patient_id)
        .await?
        .ok_or(ApiError::NotFound)?;

    if !staged.is_empty() {
        let names: Vec<&str> = staged.iter().map(|file| file.file_name.as_str()).collect();
        let text = body.clone().unwrap_or_else(|| names.join(", "));
        let title: String = text.chars().take(80).collect();
        for file in staged {
            let owner = PatientFileOwner {
                organization_id: &auth.session.organization_id,
                clinic_id: &patient.clinic_id,
                patient_id: &patient.id,
                uploaded_by_id: actor_id,
            };
            let details = PatientFileDetails {
                category: "TIMELINE_COMMENT",
                title: &title,
                notes: Some(&text),
            };
            commit_staged_patient_file(&tx, owner, file, details).await?;
            file_ids.push(file.file_id.clone());
        }
    }

    struct AttachedFile {
        id: String,
        url: String,
        file_name: Option<String>,
        mime_type: Option<String>,
        size_bytes: Option<i32>,
        preview_url: Option<String>,
        thumbnail_url: Option<String>,
    }

    let mut attached_files: Vec<AttachedFile> = Vec::new();
    if !file_ids.is_empty() {
        let rows = tx
            .query(
                r#"SELECT "id", "url", "fileName", "mimeType", "sizeBytes",
                          "previewUrl", "thumbnailUrl"
                   FROM "PatientFile"
                   WHERE "id" = ANY($1)
                     AND "organizationId" = $2
                     AND "patientId" = $3"#,
                &[&file_ids, &auth.session.organization_id, &patient.id],
            )
            .await?;

        let mut by_id: HashMap<String, AttachedFile> = HashMap::with_capacity(rows.len());
        for row in rows {
            let id: String = row.get(0);
            by_id.insert(
                id.clone(),
                AttachedFile {
                    id,
                    url: row.get(1),
                    file_name: row.get(2),
                    mime_type: row.get(3),
                    size_bytes: row.get(4),
                    preview_url: row.get(5),
                    thumbnail_url: row.get(6),
                },
            );
        }

        for id in &file_ids {
            let Some(file) = by_id.remove(id) else {
                return Err(ApiError::NotFound);
            };
            attached_files.push(file);
        }
    }

    let comment_body = body.unwrap_or_else(|| {
        let names: Vec<&str> = attached_files
            .iter()
            .filter_map(|f| f.file_name.as_deref())
            .filter(|n| !n.is_empty())
            .collect();
        if names.is_empty() {
            "File đính kèm".to_owned()
        } else {
            names.join(", ")
        }
    });

    let first = attached_files.first();
    let comment_id = generate_id("jcmt_")?;
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    tx.execute(
        r#"INSERT INTO "JourneyComment"
            ("id", "organizationId", "clinicId", "patientId", "authorId",
             "body", "attachmentUrl", "attachmentName", "attachmentMime",
             "patientFileId", "createdAt", "updatedAt")
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $11)"#,
        &[
            &comment_id,
            &auth.session.organization_id,
            &patient.clinic_id,
            &patient.id,
            &actor_id,
            &comment_body,
            &first.map(|f| f.url.as_str()),
            &first.and_then(|f| f.file_name.as_deref()),
            &first.and_then(|f| f.mime_type.as_deref()),
            &first.map(|f| f.id.as_str()),
            &now_p,
        ],
    )
    .await?;

    for (index, file) in attached_files.iter().enumerate() {
        let attachment_id = generate_id("jatt_")?;
        let sort_order = i32::try_from(index).unwrap_or(0);
        tx.execute(
            r#"INSERT INTO "JourneyCommentAttachment"
                ("id", "commentId", "patientFileId", "url", "name", "mimeType",
                 "sizeBytes", "previewUrl", "thumbnailUrl", "sortOrder", "createdAt")
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)"#,
            &[
                &attachment_id,
                &comment_id,
                &file.id,
                &file.url,
                &file.file_name,
                &file.mime_type,
                &file.size_bytes,
                &file.preview_url,
                &file.thumbnail_url,
                &sort_order,
                &now_p,
            ],
        )
        .await?;
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: "journey.comment_created",
            entity_type: "JourneyComment",
            entity_id: Some(&comment_id),
            ip_address: client_ip,
            metadata: Some(json!({
                "patientId": patient.id,
                "patientFileIds": file_ids,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(CreateJourneyCommentResponse {
        ok: true,
        comment_id,
        patient_id: patient.id,
        patient_file_ids: file_ids,
    })
}

// ============================================================================
// Database Scope & Helper Functions
// ============================================================================

struct ScopedPatient {
    id: String,
    clinic_id: String,
}

struct ScopedClinicalNote {
    id: String,
    patient_id: String,
    locked_at: Option<PrimitiveDateTime>,
}

async fn find_accessible_patient(
    tx: &Transaction<'_>,
    auth: &AuthContext,
    patient_id: &str,
) -> ApiResult<Option<ScopedPatient>> {
    let org_id = &auth.session.organization_id;
    let user_id = &auth.session.user_id;

    let row = if auth.session.role == AppRole::Patient {
        tx.query_opt(
            r#"SELECT "id", "clinicId"
               FROM "Patient"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "portalUserId" = $3"#,
            &[&patient_id, org_id, user_id],
        )
        .await?
    } else if has_any_role(auth.session.role_context(), APPOINTMENT_ACCESS_ROLES) {
        let now = OffsetDateTime::now_utc();
        let window_from = to_utc_primitive(now - Duration::days(30));
        let window_to = to_utc_primitive(now + Duration::days(7));
        tx.query_opt(
            r#"SELECT p."id", p."clinicId"
               FROM "Patient" p
               WHERE p."id" = $1
                 AND p."organizationId" = $2
                 AND (
                     p."clinicId" = ANY($3)
                     OR EXISTS (
                         SELECT 1
                         FROM "Appointment" a
                         WHERE a."patientId" = p."id"
                           AND a."providerId" = $4
                           AND a."startsAt" >= $5
                           AND a."startsAt" <= $6
                           AND a."status" NOT IN (
                               'CANCELLED'::"AppointmentStatus",
                               'NO_SHOW'::"AppointmentStatus"
                           )
                     )
                     OR EXISTS (
                         SELECT 1
                         FROM "TreatmentService" ts
                         WHERE ts."patientId" = p."id"
                           AND ts."createdById" = $4
                     )
                     OR EXISTS (
                         SELECT 1
                         FROM "TreatmentService" ts
                         JOIN "TreatmentServiceProgressEvent" pe
                           ON pe."treatmentServiceId" = ts."id"
                         WHERE ts."patientId" = p."id"
                           AND (
                               pe."consultantId" = $4
                               OR pe."performedById" = $4
                               OR pe."clinicalSupportId" = $4
                               OR pe."assistantPrimaryId" = $4
                               OR pe."assistantSecondaryId" = $4
                           )
                     )
                 )"#,
            &[
                &patient_id,
                org_id,
                &auth.accessible_clinic_ids,
                user_id,
                &window_from,
                &window_to,
            ],
        )
        .await?
    } else {
        tx.query_opt(
            r#"SELECT "id", "clinicId"
               FROM "Patient"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)"#,
            &[&patient_id, org_id, &auth.accessible_clinic_ids],
        )
        .await?
    };

    Ok(row.map(|r| ScopedPatient {
        id: r.get(0),
        clinic_id: r.get(1),
    }))
}

async fn find_accessible_clinical_note_for_update(
    tx: &Transaction<'_>,
    auth: &AuthContext,
    note_id: &str,
) -> ApiResult<Option<ScopedClinicalNote>> {
    let row = tx
        .query_opt(
            r#"SELECT n."id", n."patientId", n."lockedAt"
               FROM "ClinicalNote" n
               JOIN "Patient" p ON p."id" = n."patientId"
               WHERE n."id" = $1
                 AND p."organizationId" = $2
               FOR UPDATE OF n"#,
            &[&note_id, &auth.session.organization_id],
        )
        .await?;

    let Some(row) = row else {
        return Ok(None);
    };

    let note = ScopedClinicalNote {
        id: row.get(0),
        patient_id: row.get(1),
        locked_at: row.get(2),
    };

    if find_accessible_patient(tx, auth, &note.patient_id)
        .await?
        .is_none()
    {
        return Ok(None);
    }

    Ok(Some(note))
}

#[allow(clippy::too_many_arguments)]
async fn upsert_journey_state_row(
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

// ============================================================================
// Compensation & Inventory Material Consumption (Exact TS Parity)
// ============================================================================

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct CompensationRuleInput {
    doctor_pool_percent: f64,
    assistant_pool_percent: f64,
    doctor_shares: DoctorShares,
    assistant_shares: AssistantShares,
    fallback_missing_clinical_support_to_operator: bool,
    fallback_missing_assistant_primary_to_operator: bool,
    fallback_missing_assistant_secondary_to_primary: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DoctorShares {
    consultant_percent: f64,
    operator_percent: f64,
    clinical_support_percent: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct AssistantShares {
    primary_percent: f64,
    secondary_percent: f64,
}

impl Default for CompensationRuleInput {
    fn default() -> Self {
        Self {
            doctor_pool_percent: 10.0,
            assistant_pool_percent: 2.0,
            doctor_shares: DoctorShares {
                consultant_percent: 20.0,
                operator_percent: 50.0,
                clinical_support_percent: 30.0,
            },
            assistant_shares: AssistantShares {
                primary_percent: 70.0,
                secondary_percent: 30.0,
            },
            fallback_missing_clinical_support_to_operator: true,
            fallback_missing_assistant_primary_to_operator: true,
            fallback_missing_assistant_secondary_to_primary: true,
        }
    }
}

struct CompensationParticipants<'a> {
    consultant_id: Option<&'a str>,
    operator_id: &'a str,
    clinical_support_id: Option<&'a str>,
    assistant_primary_id: Option<&'a str>,
    assistant_secondary_id: Option<&'a str>,
}

struct CompensationLine {
    participant_id: String,
    pool: &'static str,
    role: &'static str,
    share_percent: f64,
    amount: f64,
    resolved_from_fallback: bool,
    source_role: Option<&'static str>,
}

struct CompensationResult {
    doctor_pool_amount: f64,
    assistant_pool_amount: f64,
    total_compensation_amount: f64,
    lines: Vec<CompensationLine>,
}

async fn load_compensation_rule(
    tx: &Transaction<'_>,
    rule_id: Option<&str>,
) -> ApiResult<CompensationRuleInput> {
    let Some(rule_id) = rule_id else {
        return Ok(CompensationRuleInput::default());
    };

    let pool_rows = tx
        .query(
            r#"SELECT "id", "pool"::text, "percentOfService"::double precision
               FROM "ServiceCompensationPoolRule"
               WHERE "ruleId" = $1"#,
            &[&rule_id],
        )
        .await?;

    if pool_rows.is_empty() {
        return Ok(CompensationRuleInput::default());
    }

    let mut doctor_pool_id: Option<String> = None;
    let mut assistant_pool_id: Option<String> = None;
    let mut doctor_pool_percent = 0.0_f64;
    let mut assistant_pool_percent = 0.0_f64;
    let mut pool_ids: Vec<String> = Vec::with_capacity(pool_rows.len());

    for row in pool_rows {
        let id: String = row.get(0);
        let pool: String = row.get(1);
        let pct: f64 = row.get(2);
        pool_ids.push(id.clone());
        match pool.as_str() {
            "DOCTOR" => {
                doctor_pool_id = Some(id);
                doctor_pool_percent = pct;
            }
            "ASSISTANT" => {
                assistant_pool_id = Some(id);
                assistant_pool_percent = pct;
            }
            _ => {}
        }
    }

    let share_rows = tx
        .query(
            r#"SELECT "poolRuleId", "role"::text, "sharePercent"::double precision, "fallbackRole"::text
               FROM "ServiceCompensationShare"
               WHERE "poolRuleId" = ANY($1)"#,
            &[&pool_ids],
        )
        .await?;

    let mut consultant_percent = 0.0_f64;
    let mut operator_percent = 0.0_f64;
    let mut clinical_support_percent = 0.0_f64;
    let mut primary_percent = 0.0_f64;
    let mut secondary_percent = 0.0_f64;
    let mut fallback_cs = false;
    let mut fallback_ap_op = false;
    let mut fallback_as_ap = false;

    for row in share_rows {
        let pool_id: String = row.get(0);
        let role: String = row.get(1);
        let pct: f64 = row.get(2);
        let fallback_role: Option<String> = row.get(3);

        if doctor_pool_id.as_deref() == Some(pool_id.as_str()) {
            match role.as_str() {
                "CONSULTANT" => consultant_percent = pct,
                "OPERATOR" => operator_percent = pct,
                "CLINICAL_SUPPORT" => {
                    clinical_support_percent = pct;
                    fallback_cs = fallback_role.is_some();
                }
                _ => {}
            }
        } else if assistant_pool_id.as_deref() == Some(pool_id.as_str()) {
            match role.as_str() {
                "ASSISTANT_PRIMARY" => {
                    primary_percent = pct;
                    fallback_ap_op = fallback_role.as_deref() == Some("OPERATOR");
                }
                "ASSISTANT_SECONDARY" => {
                    secondary_percent = pct;
                    fallback_as_ap = fallback_role.is_some();
                }
                _ => {}
            }
        }
    }

    Ok(CompensationRuleInput {
        doctor_pool_percent,
        assistant_pool_percent,
        doctor_shares: DoctorShares {
            consultant_percent,
            operator_percent,
            clinical_support_percent,
        },
        assistant_shares: AssistantShares {
            primary_percent,
            secondary_percent,
        },
        fallback_missing_clinical_support_to_operator: fallback_cs,
        fallback_missing_assistant_primary_to_operator: fallback_ap_op,
        fallback_missing_assistant_secondary_to_primary: fallback_as_ap,
    })
}

fn calculate_service_progress_compensation(
    service_amount: f64,
    progress_delta_percent: f64,
    participants: CompensationParticipants<'_>,
    rule: &CompensationRuleInput,
) -> CompensationResult {
    let earned_service_amount = (service_amount * (progress_delta_percent / 100.0)).round();
    let doctor_pool_amount = (earned_service_amount * (rule.doctor_pool_percent / 100.0)).round();
    let assistant_pool_amount =
        (earned_service_amount * (rule.assistant_pool_percent / 100.0)).round();
    let mut lines = Vec::new();

    let mut push_line = |participant_id: Option<&str>,
                         pool: &'static str,
                         pool_amount: f64,
                         role: &'static str,
                         share_percent: f64,
                         resolved_from_fallback: bool,
                         source_role: Option<&'static str>| {
        let Some(uid) = participant_id else {
            return;
        };
        let amount = (pool_amount * (share_percent / 100.0)).round();
        lines.push(CompensationLine {
            participant_id: uid.to_owned(),
            pool,
            role,
            share_percent,
            amount,
            resolved_from_fallback,
            source_role,
        });
    };

    push_line(
        participants.consultant_id,
        "DOCTOR",
        doctor_pool_amount,
        "CONSULTANT",
        rule.doctor_shares.consultant_percent,
        false,
        None,
    );
    push_line(
        Some(participants.operator_id),
        "DOCTOR",
        doctor_pool_amount,
        "OPERATOR",
        rule.doctor_shares.operator_percent,
        false,
        None,
    );

    let cs_participant = participants.clinical_support_id.or_else(|| {
        rule.fallback_missing_clinical_support_to_operator
            .then_some(participants.operator_id)
    });
    push_line(
        cs_participant,
        "DOCTOR",
        doctor_pool_amount,
        "CLINICAL_SUPPORT",
        rule.doctor_shares.clinical_support_percent,
        participants.clinical_support_id.is_none(),
        participants
            .clinical_support_id
            .is_none()
            .then_some("OPERATOR"),
    );

    let ap_participant = participants
        .assistant_primary_id
        .or(participants.assistant_secondary_id)
        .or_else(|| {
            rule.fallback_missing_assistant_primary_to_operator
                .then_some(participants.operator_id)
        });
    let ap_source_role = if participants.assistant_primary_id.is_some() {
        None
    } else if participants.assistant_secondary_id.is_some() {
        Some("ASSISTANT_SECONDARY")
    } else if ap_participant.is_some() {
        Some("OPERATOR")
    } else {
        None
    };
    push_line(
        ap_participant,
        "ASSISTANT",
        assistant_pool_amount,
        "ASSISTANT_PRIMARY",
        rule.assistant_shares.primary_percent,
        ap_source_role.is_some(),
        ap_source_role,
    );

    let as_participant = participants.assistant_secondary_id.or_else(|| {
        if rule.fallback_missing_assistant_secondary_to_primary {
            participants.assistant_primary_id.or_else(|| {
                rule.fallback_missing_assistant_primary_to_operator
                    .then_some(participants.operator_id)
            })
        } else {
            None
        }
    });
    let as_source_role = if participants.assistant_secondary_id.is_some() {
        None
    } else if participants.assistant_primary_id.is_some() {
        Some("ASSISTANT_PRIMARY")
    } else if as_participant.is_some() {
        Some("OPERATOR")
    } else {
        None
    };
    push_line(
        as_participant,
        "ASSISTANT",
        assistant_pool_amount,
        "ASSISTANT_SECONDARY",
        rule.assistant_shares.secondary_percent,
        as_source_role.is_some(),
        as_source_role,
    );

    CompensationResult {
        doctor_pool_amount,
        assistant_pool_amount,
        total_compensation_amount: doctor_pool_amount + assistant_pool_amount,
        lines,
    }
}

#[allow(clippy::too_many_arguments)]
async fn consume_service_materials(
    tx: &Transaction<'_>,
    organization_id: &str,
    clinic_id: &str,
    catalog_item_id: &str,
    service_code: &str,
    service_name: &str,
    progress_event_id: &str,
    progress_delta_percent: f64,
    performed_by_id: &str,
    now_p: PrimitiveDateTime,
) -> ApiResult<()> {
    let material_rows = tx
        .query(
            r#"SELECT
                m."inventoryItemId",
                m."name",
                m."quantity"::double precision,
                m."unit",
                i."name",
                i."unit",
                i."onHandQuantity"::double precision,
                i."minimumStock"::double precision
               FROM "ServiceMaterial" m
               LEFT JOIN "InventoryItem" i ON i."id" = m."inventoryItemId"
               WHERE m."serviceId" = $1
                 AND m."inventoryItemId" IS NOT NULL
                 AND m."quantity" IS NOT NULL"#,
            &[&catalog_item_id],
        )
        .await?;

    let performed_by = database_actor_id(performed_by_id);
    let movement_note = format!("{service_code} · {service_name}");

    for row in material_rows {
        let Some(item_id): Option<String> = row.get(0) else {
            continue;
        };
        let mat_name: String = row.get(1);
        let Some(mat_qty): Option<f64> = row.get(2) else {
            continue;
        };
        let mat_unit: Option<String> = row.get(3);
        let item_name: Option<String> = row.get(4);
        let item_unit: Option<String> = row.get(5);
        let on_hand: f64 = row.get::<_, Option<f64>>(6).unwrap_or(0.0);
        let min_stock: f64 = row.get::<_, Option<f64>>(7).unwrap_or(0.0);

        let quantity = (mat_qty * progress_delta_percent) / 100.0;
        if !quantity.is_finite() || quantity <= 0.0 {
            continue;
        }

        let lot_rows = tx
            .query(
                r#"SELECT "id", "quantityOnHand"::double precision
                   FROM "InventoryLot"
                   WHERE "itemId" = $1
                     AND "quantityOnHand" > 0
                   ORDER BY "expiresAt" ASC NULLS LAST, "receivedAt" ASC
                   FOR UPDATE"#,
                &[&item_id],
            )
            .await?;

        let mut remaining = quantity;
        for lot_row in lot_rows {
            if remaining <= 0.0 {
                break;
            }
            let lot_id: String = lot_row.get(0);
            let lot_qty: f64 = lot_row.get(1);
            let consumed = lot_qty.min(remaining);
            if consumed <= 0.0 {
                continue;
            }
            let mov_id = generate_id("imov_")?;
            let consumed_str = format_decimal_2(consumed);
            tx.execute(
                r#"INSERT INTO "InventoryMovement"
                    ("id", "organizationId", "clinicId", "itemId", "lotId",
                     "performedById", "type", "quantity", "referenceType",
                     "referenceId", "note", "createdAt")
                   VALUES (
                     $1, $2, $3, $4, $5,
                     $6, 'CONSUMPTION'::"InventoryMovementType", $7::text::numeric,
                     'TreatmentServiceProgressEvent', $8, $9, $10
                   )"#,
                &[
                    &mov_id,
                    &organization_id,
                    &clinic_id,
                    &item_id,
                    &lot_id,
                    &performed_by,
                    &consumed_str,
                    &progress_event_id,
                    &movement_note,
                    &now_p,
                ],
            )
            .await?;

            tx.execute(
                r#"UPDATE "InventoryLot"
                   SET "quantityOnHand" = "quantityOnHand" - $1::text::numeric,
                       "updatedAt" = $2
                   WHERE "id" = $3"#,
                &[&consumed_str, &now_p, &lot_id],
            )
            .await?;

            remaining -= consumed;
        }

        if remaining > 0.0 {
            let mov_id = generate_id("imov_")?;
            let rem_str = format_decimal_2(remaining);
            tx.execute(
                r#"INSERT INTO "InventoryMovement"
                    ("id", "organizationId", "clinicId", "itemId", "lotId",
                     "performedById", "type", "quantity", "referenceType",
                     "referenceId", "note", "createdAt")
                   VALUES (
                     $1, $2, $3, $4, NULL,
                     $5, 'CONSUMPTION'::"InventoryMovementType", $6::text::numeric,
                     'TreatmentServiceProgressEvent', $7, $8, $9
                   )"#,
                &[
                    &mov_id,
                    &organization_id,
                    &clinic_id,
                    &item_id,
                    &performed_by,
                    &rem_str,
                    &progress_event_id,
                    &movement_note,
                    &now_p,
                ],
            )
            .await?;
        }

        let qty_str = format_decimal_2(quantity);
        tx.execute(
            r#"UPDATE "InventoryItem"
               SET "onHandQuantity" = "onHandQuantity" - $1::text::numeric,
                   "updatedAt" = $2
               WHERE "id" = $3"#,
            &[&qty_str, &now_p, &item_id],
        )
        .await?;

        let next_on_hand = on_hand - quantity;
        if next_on_hand <= min_stock {
            let work_item_id = generate_id("wi_")?;
            let priority = if next_on_hand <= 0.0 {
                "high"
            } else {
                "medium"
            };
            let title = format!("Low stock: {}", item_name.as_deref().unwrap_or(&mat_name));
            let unit = item_unit.as_deref().or(mat_unit.as_deref()).unwrap_or("");
            let detail = format!("{next_on_hand:.2}/{min_stock:.2} {unit}")
                .trim()
                .to_owned();

            tx.execute(
                r#"INSERT INTO "WorkItem"
                    ("id", "organizationId", "clinicId", "sourceKind", "sourceId",
                     "priority", "status", "title", "detail", "createdAt", "updatedAt")
                   VALUES ($1, $2, $3, 'inventory', $4, $5, 'OPEN', $6, $7, $8, $8)"#,
                &[
                    &work_item_id,
                    &organization_id,
                    &clinic_id,
                    &item_id,
                    &priority,
                    &title,
                    &detail,
                    &now_p,
                ],
            )
            .await?;
        }
    }

    Ok(())
}

// ============================================================================
// Odontogram Validation & Normalization (Exact TS Parity)
// ============================================================================

pub fn empty_odontogram_snapshot() -> Value {
    json!({
        "version": 2,
        "entries": [],
        "generalAssessment": {
            "both": {},
            "upper": {},
            "lower": {},
            "notes": {
                "both": "",
                "upper": "",
                "lower": "",
            },
        },
    })
}

pub fn normalize_odontogram_data(value: &Value) -> Result<Value, &'static str> {
    let Some(obj) = value.as_object() else {
        return Err("Invalid odontogram object.");
    };

    let version = obj.get("version").and_then(Value::as_u64);
    if !matches!(version, Some(1 | 2)) {
        return Err("Invalid odontogram version.");
    }

    let serialized = serde_json::to_string(value).map_err(|_| "Serialization error.")?;
    if serialized.len() > MAX_ODONTOGRAM_SNAPSHOT_BYTES {
        return Err("Odontogram snapshot exceeds 64 KiB limit.");
    }

    if version == Some(1) {
        return migrate_legacy_odontogram(obj);
    }

    let entries = normalize_odontogram_entries(obj.get("entries"))?;
    let general_assessment = normalize_general_assessment(obj.get("generalAssessment"))?;

    Ok(json!({
        "version": 2,
        "entries": entries,
        "generalAssessment": general_assessment,
    }))
}

fn migrate_legacy_odontogram(obj: &Map<String, Value>) -> Result<Value, &'static str> {
    let mut entries: Vec<Value> = Vec::new();

    if let Some(surfaces) = obj.get("surfaceState").and_then(Value::as_object) {
        if surfaces.len() > 260 {
            return Err("Invalid odontogram surfaces.");
        }
        for (key, cond_val) in surfaces {
            let mut parts = key.split('.');
            let (Some(tooth), Some(surface), None) = (parts.next(), parts.next(), parts.next())
            else {
                return Err("Invalid odontogram surface key.");
            };
            let Some(cond) = cond_val.as_str() else {
                return Err("Invalid odontogram surface condition.");
            };
            if !is_tooth(tooth)
                || !is_surface_for_tooth(tooth, surface)
                || !CONDITION_IDS.contains(&cond)
            {
                return Err("Invalid odontogram surface entry.");
            }
            entries.push(json!({
                "id": format!("surface:{tooth}:{surface}"),
                "conceptId": condition_concept(cond),
                "kind": condition_kind(cond),
                "status": condition_status(cond),
                "target": {
                    "scope": "surface",
                    "teeth": [tooth],
                    "surface": surface,
                    "dentition": dentition_for_tooth(tooth),
                },
                "attributes": { "conditionId": cond },
            }));
        }
    } else {
        return Err("Missing legacy surfaceState.");
    }

    if let Some(anatomy_val) = obj.get("anatomyState") {
        let Some(anatomy) = anatomy_val.as_object() else {
            return Err("Invalid odontogram anatomy.");
        };
        if anatomy.len() > 104 {
            return Err("Invalid odontogram anatomy.");
        }
        for (key, cond_val) in anatomy {
            let mut parts = key.split('.');
            let (Some(tooth), Some(zone), None) = (parts.next(), parts.next(), parts.next()) else {
                return Err("Invalid odontogram anatomy key.");
            };
            let Some(cond) = cond_val.as_str() else {
                return Err("Invalid odontogram anatomy condition.");
            };
            if !is_tooth(tooth)
                || !matches!(zone, "crown" | "root")
                || !CONDITION_IDS.contains(&cond)
            {
                return Err("Invalid odontogram anatomy entry.");
            }
            entries.push(json!({
                "id": format!("region:{tooth}:{zone}:condition"),
                "conceptId": condition_concept(cond),
                "kind": condition_kind(cond),
                "status": condition_status(cond),
                "target": {
                    "scope": "region",
                    "teeth": [tooth],
                    "region": zone,
                    "dentition": dentition_for_tooth(tooth),
                },
                "attributes": { "conditionId": cond },
            }));
        }
    }

    if let Some(markers) = obj.get("markerState").and_then(Value::as_object) {
        if markers.len() > 520 {
            return Err("Invalid odontogram markers.");
        }
        for (key, enabled) in markers {
            let mut parts = key.split('.');
            let (Some(tooth), Some(marker), None) = (parts.next(), parts.next(), parts.next())
            else {
                return Err("Invalid odontogram marker key.");
            };
            if !is_tooth(tooth) || !MARKER_IDS.contains(&marker) || enabled.as_bool() != Some(true)
            {
                return Err("Invalid odontogram marker entry.");
            }
            let target_zone = default_marker_target(marker);
            let mut target = Map::new();
            target.insert(
                "scope".to_owned(),
                Value::String(
                    if target_zone == "tooth" {
                        "tooth"
                    } else {
                        "region"
                    }
                    .to_owned(),
                ),
            );
            target.insert("teeth".to_owned(), json!([tooth]));
            if target_zone != "tooth" {
                target.insert("region".to_owned(), Value::String(target_zone.to_owned()));
            }
            target.insert(
                "dentition".to_owned(),
                Value::String(dentition_for_tooth(tooth).to_owned()),
            );

            entries.push(json!({
                "id": format!("marker:{tooth}:{marker}"),
                "conceptId": format!("marker.{marker}"),
                "kind": marker_kind(marker),
                "status": marker_status(marker),
                "target": Value::Object(target),
                "attributes": { "markerId": marker },
            }));
        }
    } else {
        return Err("Missing legacy markerState.");
    }

    if let Some(bridges) = obj.get("bridges").and_then(Value::as_array) {
        if bridges.len() > 32 {
            return Err("Invalid odontogram bridges.");
        }
        let mut seen: HashSet<String> = HashSet::new();
        for bridge in bridges {
            let Some(b_obj) = bridge.as_object() else {
                return Err("Invalid odontogram bridge.");
            };
            let Some(dentition) = b_obj.get("dentition").and_then(Value::as_str) else {
                return Err("Invalid bridge dentition.");
            };
            if !matches!(dentition, "adult" | "primary") {
                return Err("Invalid bridge dentition.");
            }
            let Some(teeth_arr) = b_obj.get("teeth").and_then(Value::as_array) else {
                return Err("Invalid bridge teeth.");
            };
            let teeth: Vec<&str> = teeth_arr
                .iter()
                .filter_map(Value::as_str)
                .filter(|t| is_tooth(t))
                .collect();
            if teeth.len() != teeth_arr.len() || teeth.len() < 2 {
                return Err("Bridge requires valid teeth.");
            }
            let first_tooth = teeth[0];
            if dentition != dentition_for_tooth(first_tooth) {
                return Err("Bridge teeth must share dentition.");
            }
            let normalized_teeth = normalize_contiguous_span(&teeth)?;
            let id = format!("{dentition}:{}", normalized_teeth.join("-"));
            if !seen.insert(id.clone()) {
                return Err("Duplicate odontogram bridge.");
            }
            entries.push(json!({
                "id": format!("bridge:{id}"),
                "conceptId": "bridge",
                "kind": "prosthesis",
                "status": "existing",
                "target": {
                    "scope": "span",
                    "teeth": normalized_teeth,
                    "dentition": dentition,
                },
            }));
        }
    } else {
        return Err("Missing legacy bridges.");
    }

    let general_assessment = normalize_general_assessment(obj.get("quickDiagnosis"))?;
    Ok(json!({
        "version": 2,
        "entries": entries,
        "generalAssessment": general_assessment,
    }))
}

fn normalize_odontogram_entries(value: Option<&Value>) -> Result<Vec<Value>, &'static str> {
    let Some(arr) = value.and_then(Value::as_array) else {
        return Err("Invalid odontogram entries.");
    };
    if arr.len() > MAX_ODONTOGRAM_ENTRIES {
        return Err("Too many odontogram entries.");
    }

    let mut seen_ids: HashSet<String> = HashSet::with_capacity(arr.len());
    let mut result = Vec::with_capacity(arr.len());

    for candidate in arr {
        let Some(obj) = candidate.as_object() else {
            return Err("Invalid odontogram entry.");
        };

        let Some(id) = obj.get("id").and_then(Value::as_str) else {
            return Err("Missing entry id.");
        };
        let Some(concept_id) = obj.get("conceptId").and_then(Value::as_str) else {
            return Err("Missing conceptId.");
        };
        let Some(kind) = obj.get("kind").and_then(Value::as_str) else {
            return Err("Missing entry kind.");
        };
        let Some(status) = obj.get("status").and_then(Value::as_str) else {
            return Err("Missing entry status.");
        };

        if id.is_empty()
            || id.len() > 160
            || !seen_ids.insert(id.to_owned())
            || !is_safe_identifier(concept_id, 80)
            || !ENTRY_KINDS.contains(&kind)
            || !ENTRY_STATUSES.contains(&status)
        {
            return Err("Invalid odontogram entry fields.");
        }

        let target = normalize_entry_target(obj.get("target"))?;
        let attributes = normalize_entry_attributes(obj.get("attributes"))?;

        let mut normalized = Map::new();
        normalized.insert("id".to_owned(), Value::String(id.to_owned()));
        normalized.insert("conceptId".to_owned(), Value::String(concept_id.to_owned()));
        normalized.insert("kind".to_owned(), Value::String(kind.to_owned()));
        normalized.insert("status".to_owned(), Value::String(status.to_owned()));
        normalized.insert("target".to_owned(), target);
        if let Some(attrs) = attributes {
            normalized.insert("attributes".to_owned(), Value::Object(attrs));
        }

        result.push(Value::Object(normalized));
    }

    Ok(result)
}

fn normalize_entry_target(value: Option<&Value>) -> Result<Value, &'static str> {
    let Some(obj) = value.and_then(Value::as_object) else {
        return Err("Invalid odontogram target.");
    };
    let Some(teeth_arr) = obj.get("teeth").and_then(Value::as_array) else {
        return Err("Invalid odontogram target teeth.");
    };

    let mut teeth: Vec<&str> = Vec::with_capacity(teeth_arr.len());
    let mut unique: HashSet<&str> = HashSet::with_capacity(teeth_arr.len());
    for item in teeth_arr {
        let Some(tooth) = item.as_str() else {
            return Err("Invalid tooth value.");
        };
        if !is_tooth(tooth) || !unique.insert(tooth) {
            return Err("Invalid or duplicate tooth in target.");
        }
        teeth.push(tooth);
    }

    let Some(scope) = obj.get("scope").and_then(Value::as_str) else {
        return Err("Invalid target scope.");
    };
    if !matches!(scope, "tooth" | "surface" | "region" | "span") {
        return Err("Invalid target scope.");
    }
    if scope != "span" && teeth.len() != 1 {
        return Err("Non-span target requires exactly one tooth.");
    }
    if scope == "span" && teeth.len() < 2 {
        return Err("Span target requires at least two teeth.");
    }

    let dentition = match obj.get("dentition") {
        None => None,
        Some(v) => {
            let Some(d) = v.as_str() else {
                return Err("Invalid dentition.");
            };
            if !matches!(d, "adult" | "primary") {
                return Err("Invalid dentition.");
            }
            if teeth.iter().any(|t| dentition_for_tooth(t) != d) {
                return Err("Dentition mismatch.");
            }
            Some(d)
        }
    };

    let mut target = Map::new();
    target.insert("scope".to_owned(), Value::String(scope.to_owned()));
    target.insert("teeth".to_owned(), json!(teeth));

    if scope == "surface" {
        let Some(surface) = obj.get("surface").and_then(Value::as_str) else {
            return Err("Missing surface.");
        };
        if !is_surface_for_tooth(teeth[0], surface) {
            return Err("Invalid surface for tooth.");
        }
        target.insert("surface".to_owned(), Value::String(surface.to_owned()));
    } else if scope == "region" {
        let Some(region) = obj.get("region").and_then(Value::as_str) else {
            return Err("Missing region.");
        };
        if !matches!(region, "crown" | "root") {
            return Err("Invalid region.");
        }
        target.insert("region".to_owned(), Value::String(region.to_owned()));
    } else if scope == "span" {
        let _ = normalize_contiguous_span(&teeth)?;
    }

    if let Some(d) = dentition {
        target.insert("dentition".to_owned(), Value::String(d.to_owned()));
    }

    Ok(Value::Object(target))
}

fn normalize_entry_attributes(
    value: Option<&Value>,
) -> Result<Option<Map<String, Value>>, &'static str> {
    let Some(val) = value else {
        return Ok(None);
    };
    let Some(obj) = val.as_object() else {
        return Err("Invalid odontogram attributes.");
    };
    if obj.len() > 12 {
        return Err("Too many odontogram attributes.");
    }

    let mut result = Map::with_capacity(obj.len());
    for (key, entry) in obj {
        if !is_safe_identifier(key, 48) {
            return Err("Invalid attribute key.");
        }
        match entry {
            Value::String(s) if s.len() <= 500 => {
                result.insert(key.clone(), Value::String(s.clone()));
            }
            Value::Number(n) if n.as_f64().is_some_and(f64::is_finite) => {
                result.insert(key.clone(), Value::Number(n.clone()));
            }
            Value::Bool(b) => {
                result.insert(key.clone(), Value::Bool(*b));
            }
            _ => return Err("Invalid odontogram attribute value."),
        }
    }

    Ok(Some(result))
}

fn normalize_general_assessment(value: Option<&Value>) -> Result<Value, &'static str> {
    let Some(obj) = value.and_then(Value::as_object) else {
        return Err("Invalid generalAssessment.");
    };

    let mut both_map = Map::new();
    let mut upper_map = Map::new();
    let mut lower_map = Map::new();

    for (scope, target_map) in [
        ("both", &mut both_map),
        ("upper", &mut upper_map),
        ("lower", &mut lower_map),
    ] {
        let Some(scope_obj) = obj.get(scope).and_then(Value::as_object) else {
            return Err("Invalid generalAssessment scope.");
        };
        for (group, selected_val) in scope_obj {
            let Some(selected) = selected_val.as_str() else {
                return Err("Invalid assessment selection.");
            };
            if !is_allowed_quick_diagnosis(scope, group, selected) {
                return Err("Invalid assessment entry.");
            }
            target_map.insert(group.clone(), Value::String(selected.to_owned()));
        }
    }

    let mut notes_both = String::new();
    let mut notes_upper = String::new();
    let mut notes_lower = String::new();

    if let Some(notes_val) = obj.get("notes") {
        let Some(notes_obj) = notes_val.as_object() else {
            return Err("Invalid assessment notes.");
        };
        for (scope, dest) in [
            ("both", &mut notes_both),
            ("upper", &mut notes_upper),
            ("lower", &mut notes_lower),
        ] {
            let Some(note) = notes_obj.get(scope).and_then(Value::as_str) else {
                return Err("Invalid assessment note.");
            };
            if note.len() > 500 {
                return Err("Assessment note too long.");
            }
            *dest = note.to_owned();
        }
    }

    Ok(json!({
        "both": Value::Object(both_map),
        "upper": Value::Object(upper_map),
        "lower": Value::Object(lower_map),
        "notes": {
            "both": notes_both,
            "upper": notes_upper,
            "lower": notes_lower,
        },
    }))
}

fn is_allowed_quick_diagnosis(scope: &str, group: &str, selected: &str) -> bool {
    let allowed: &[&str] = match (scope, group) {
        ("both", "gingiva") => &["healthy", "localized", "generalized"],
        ("both", "calculus") => &["none", "light", "moderate", "heavy"],
        ("both", "plaque") => &["low", "moderate", "high"],
        ("both", "oral-hygiene") => &["good", "fair", "poor"],
        ("both", "angle") => &["class-i", "class-ii-1", "class-ii-2", "class-iii"],
        ("both", "overjet") => &["normal", "increased", "reverse"],
        ("both", "overbite") => &["normal", "deep", "open"],
        ("both", "crossbite") => &["present"],
        ("both", "midline") => &["deviated"],
        ("upper" | "lower", "crowding") => &["mild", "moderate", "severe"],
        ("upper" | "lower", "spacing") => &["mild", "moderate", "severe"],
        ("upper" | "lower", "narrow") => &["present"],
        ("upper" | "lower", "asymmetry") => &["present"],
        _ => return false,
    };
    allowed.contains(&selected)
}

fn normalize_contiguous_span(teeth: &[&str]) -> Result<Vec<&'static str>, &'static str> {
    let first = *teeth.first().ok_or("Empty span.")?;
    let arch = ARCHES
        .iter()
        .copied()
        .find(|candidate| candidate.contains(&first))
        .ok_or("Span teeth must share an arch.")?;

    let mut indexes: Vec<usize> = Vec::with_capacity(teeth.len());
    for tooth in teeth {
        let Some(pos) = arch.iter().position(|t| t == tooth) else {
            return Err("Span teeth must share an arch.");
        };
        indexes.push(pos);
    }
    indexes.sort_unstable();
    let dedup_len = {
        let mut copy = indexes.clone();
        copy.dedup();
        copy.len()
    };
    if dedup_len != indexes.len() {
        return Err("Duplicate teeth in span.");
    }
    for window in indexes.windows(2) {
        if window[1] != window[0] + 1 {
            return Err("Span teeth must be contiguous.");
        }
    }

    Ok(indexes.into_iter().map(|i| arch[i]).collect())
}

fn is_tooth(value: &str) -> bool {
    ARCHES.iter().any(|arch| arch.contains(&value))
}

fn dentition_for_tooth(tooth: &str) -> &'static str {
    match tooth.as_bytes().first().copied() {
        Some(b'5'..=b'8') => "primary",
        _ => "adult",
    }
}

fn is_surface_for_tooth(tooth: &str, surface: &str) -> bool {
    if matches!(surface, "M" | "D" | "B" | "L") {
        return true;
    }
    match tooth.as_bytes().get(1).copied() {
        Some(b'1'..=b'3') => surface == "I",
        Some(b'4'..=b'8') => surface == "O",
        _ => false,
    }
}

fn is_safe_identifier(value: &str, max_len: usize) -> bool {
    !value.is_empty()
        && value.len() <= max_len
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn condition_concept(cond: &str) -> &str {
    match cond {
        "existing" => "restoration",
        "inlayOnlay" => "inlay-onlay",
        "planned" => "treatment",
        _ => cond,
    }
}

fn condition_kind(cond: &str) -> &'static str {
    match cond {
        "existing" | "inlayOnlay" => "restoration",
        "planned" => "procedure",
        _ => "condition",
    }
}

fn condition_status(cond: &str) -> &'static str {
    match cond {
        "existing" | "inlayOnlay" => "existing",
        "planned" => "planned",
        "watch" => "monitoring",
        _ => "observed",
    }
}

fn default_marker_target(marker: &str) -> &'static str {
    match marker {
        "caries" | "crown" | "fracture" => "crown",
        "rootCanal" | "periapical" => "root",
        _ => "tooth",
    }
}

fn marker_kind(marker: &str) -> &'static str {
    match marker {
        "implant" | "crown" => "prosthesis",
        "rootCanal" | "extraction" => "procedure",
        _ => "condition",
    }
}

fn marker_status(marker: &str) -> &'static str {
    match marker {
        "implant" | "crown" | "rootCanal" => "existing",
        "extraction" => "planned",
        _ => "observed",
    }
}

// ============================================================================
// Pure Formatting & Parsing Helpers
// ============================================================================

fn normalize_optional_str(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn database_actor_id(user_id: &str) -> Option<&str> {
    if user_id.starts_with("demo-") {
        None
    } else {
        Some(user_id)
    }
}

fn compose_objective(
    objective: Option<&str>,
    medical_history: Option<&str>,
    heart_rate: Option<&str>,
    temperature: Option<&str>,
    blood_pressure: Option<&str>,
) -> Option<String> {
    let mut vitals: Vec<String> = Vec::new();
    if let Some(hr) = heart_rate {
        vitals.push(format!("Mạch: {hr}"));
    }
    if let Some(temp) = temperature {
        vitals.push(format!("Nhiệt độ: {temp}"));
    }
    if let Some(bp) = blood_pressure {
        vitals.push(format!("Huyết áp: {bp}"));
    }
    let vitals_str = if vitals.is_empty() {
        None
    } else {
        Some(format!("Sinh hiệu: {}", vitals.join("; ")))
    };

    let mut sections: Vec<String> = Vec::new();
    if let Some(obj) = objective {
        sections.push(obj.to_owned());
    }
    if let Some(mh) = medical_history {
        sections.push(format!("Bệnh sử: {mh}"));
    }
    if let Some(v) = vitals_str {
        sections.push(v);
    }

    if sections.is_empty() {
        None
    } else {
        Some(sections.join("\n\n"))
    }
}

fn compose_plan(
    legacy_plan: Option<&str>,
    treatment_goal: Option<&str>,
    treatment_plan: Option<&str>,
) -> Option<String> {
    let mut sections: Vec<String> = Vec::new();
    if let Some(p) = legacy_plan {
        sections.push(p.to_owned());
    }
    if let Some(g) = treatment_goal {
        sections.push(format!("Mục tiêu điều trị: {g}"));
    }
    if let Some(tp) = treatment_plan {
        sections.push(format!("Kế hoạch điều trị: {tp}"));
    }
    if sections.is_empty() {
        None
    } else {
        Some(sections.join("\n\n"))
    }
}

fn target_to_teeth(target: &str) -> Vec<String> {
    let bytes = target.as_bytes();
    let mut matches: Vec<String> = Vec::new();
    let mut i = 0;
    while i + 2 < bytes.len() {
        if bytes[i] == b'R' && bytes[i + 1].is_ascii_digit() && bytes[i + 2].is_ascii_digit() {
            if let Ok(token) = std::str::from_utf8(&bytes[i..i + 3]) {
                matches.push(token.to_owned());
            }
            i += 3;
        } else {
            i += 1;
        }
    }
    if matches.is_empty() {
        vec![target.to_owned()]
    } else {
        matches
    }
}

fn patient_code_from_id(patient_id: &str) -> String {
    let digits: String = patient_id
        .chars()
        .filter(|ch| ch.is_ascii_digit())
        .collect();
    let seq: u64 = if !digits.is_empty() {
        let start = digits.len().saturating_sub(6);
        digits[start..].parse::<u64>().unwrap_or(0)
    } else {
        stable_number_from_text(patient_id, 999_999)
    };
    format!("PT{seq:06}")
}

fn stable_number_from_text(value: &str, max: u64) -> u64 {
    let mut hash: u64 = 0;
    for unit in value.encode_utf16() {
        hash = (hash * 31 + u64::from(unit)) % max;
    }
    hash + 1
}

fn parse_progress(value: f64) -> Option<f64> {
    if !value.is_finite() || !(0.0..=100.0).contains(&value) {
        return None;
    }
    Some(value.round())
}

fn format_decimal_2(value: f64) -> String {
    format!("{value:.2}")
}

fn format_iso_utc(dt: OffsetDateTime) -> ApiResult<String> {
    dt.format(&Rfc3339)
        .map_err(|err| ApiError::from_internal("format_iso_utc", err))
}

fn map_unique_to_conflict(err: tokio_postgres::Error) -> ApiError {
    if err.code() == Some(&SqlState::UNIQUE_VIOLATION) {
        ApiError::Conflict("Odontogram was updated elsewhere. Please reload the record.")
    } else {
        ApiError::from(err)
    }
}

fn deserialize_optional_nullable_string<'de, D>(
    deserializer: D,
) -> Result<Option<Option<String>>, D::Error>
where
    D: Deserializer<'de>,
{
    let opt = Option::<String>::deserialize(deserializer)?;
    let normalized = opt.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
    Ok(Some(normalized))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn odontogram_v2_validation_and_v1_migration() {
        let v2 = json!({
            "version": 2,
            "entries": [
                {
                    "id": "entry-1",
                    "conceptId": "caries",
                    "kind": "condition",
                    "status": "observed",
                    "target": {
                        "scope": "surface",
                        "teeth": ["16"],
                        "surface": "O",
                        "dentition": "adult"
                    },
                    "attributes": { "severity": "moderate" }
                },
                {
                    "id": "span-1",
                    "conceptId": "bridge",
                    "kind": "prosthesis",
                    "status": "existing",
                    "target": {
                        "scope": "span",
                        "teeth": ["15", "16", "17"],
                        "dentition": "adult"
                    }
                }
            ],
            "generalAssessment": {
                "both": { "gingiva": "healthy", "angle": "class-i" },
                "upper": { "crowding": "mild" },
                "lower": {},
                "notes": { "both": "Good", "upper": "", "lower": "" }
            }
        });
        let normalized = normalize_odontogram_data(&v2).unwrap();
        assert_eq!(normalized["version"], 2);
        assert_eq!(normalized["entries"].as_array().unwrap().len(), 2);

        // Reject invalid surface for anterior tooth (11 takes I, not O)
        let bad_surface = json!({
            "version": 2,
            "entries": [{
                "id": "e1",
                "conceptId": "caries",
                "kind": "condition",
                "status": "observed",
                "target": { "scope": "surface", "teeth": ["11"], "surface": "O" }
            }],
            "generalAssessment": { "both": {}, "upper": {}, "lower": {} }
        });
        assert!(normalize_odontogram_data(&bad_surface).is_err());

        // Reject non-contiguous bridge span
        let bad_span = json!({
            "version": 2,
            "entries": [{
                "id": "e1",
                "conceptId": "bridge",
                "kind": "prosthesis",
                "status": "existing",
                "target": { "scope": "span", "teeth": ["14", "16"] }
            }],
            "generalAssessment": { "both": {}, "upper": {}, "lower": {} }
        });
        assert!(normalize_odontogram_data(&bad_span).is_err());

        // Migrate v1 snapshot cleanly
        let v1 = json!({
            "version": 1,
            "surfaceState": { "16.O": "caries" },
            "markerState": { "16.rootCanal": true },
            "bridges": [{ "dentition": "adult", "teeth": ["15", "16"] }],
            "quickDiagnosis": { "both": {}, "upper": {}, "lower": {} }
        });
        let migrated = normalize_odontogram_data(&v1).unwrap();
        assert_eq!(migrated["version"], 2);
        assert_eq!(migrated["entries"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn compensation_calculation_matches_default_rule_and_fallbacks() {
        let rule = CompensationRuleInput::default();
        let result = calculate_service_progress_compensation(
            10_000_000.0,
            50.0,
            CompensationParticipants {
                consultant_id: Some("doc_c"),
                operator_id: "doc_o",
                clinical_support_id: None,
                assistant_primary_id: None,
                assistant_secondary_id: None,
            },
            &rule,
        );
        // Earned = 5,000,000 -> doctorPool = 500,000 (10%), assistantPool = 100,000 (2%)
        assert_eq!(result.doctor_pool_amount, 500_000.0);
        assert_eq!(result.assistant_pool_amount, 100_000.0);
        assert_eq!(result.total_compensation_amount, 600_000.0);
        assert_eq!(result.lines.len(), 5);
        // Clinical support falls back to operator
        let cs = result
            .lines
            .iter()
            .find(|l| l.role == "CLINICAL_SUPPORT")
            .unwrap();
        assert_eq!(cs.participant_id, "doc_o");
        assert!(cs.resolved_from_fallback);
        assert_eq!(cs.source_role, Some("OPERATOR"));
        assert_eq!(cs.amount, 150_000.0);
    }

    #[test]
    fn target_to_teeth_and_patient_code_match_ts() {
        assert_eq!(target_to_teeth("R16 R17 sâu mặt nhai"), vec!["R16", "R17"]);
        assert_eq!(target_to_teeth("Toàn hàm"), vec!["Toàn hàm"]);
        assert_eq!(patient_code_from_id("patient-42"), "PT000042");
    }

    #[test]
    fn compose_objective_and_plan_format_sections() {
        let obj = compose_objective(
            Some("Khám trong miệng"),
            Some("Không dị ứng"),
            Some("78"),
            Some("36.8"),
            Some("120/80"),
        )
        .unwrap();
        assert!(obj.contains("Khám trong miệng"));
        assert!(obj.contains("Bệnh sử: Không dị ứng"));
        assert!(obj.contains("Sinh hiệu: Mạch: 78; Nhiệt độ: 36.8; Huyết áp: 120/80"));

        let plan = compose_plan(None, Some("Bảo tồn răng"), Some("Trám composite")).unwrap();
        assert_eq!(
            plan,
            "Mục tiêu điều trị: Bảo tồn răng\n\nKế hoạch điều trị: Trám composite"
        );
    }

    #[test]
    fn optional_nullable_consultant_deserialization_distinguishes_omitted_and_null() {
        let omitted: RecordServiceProgressRequest =
            serde_json::from_str(r#"{"treatmentServiceId":"ts1","toProgressPercent":50}"#).unwrap();
        assert!(omitted.consultant_id.is_none());

        let explicit_null: RecordServiceProgressRequest = serde_json::from_str(
            r#"{"treatmentServiceId":"ts1","consultantId":null,"toProgressPercent":50}"#,
        )
        .unwrap();
        assert_eq!(explicit_null.consultant_id, Some(None));

        let explicit_val: RecordServiceProgressRequest = serde_json::from_str(
            r#"{"treatmentServiceId":"ts1","consultantId":"u_1","toProgressPercent":50}"#,
        )
        .unwrap();
        assert_eq!(explicit_val.consultant_id, Some(Some("u_1".to_owned())));
    }
}
