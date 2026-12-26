use crate::AppState;
use crate::access::find_accessible_patient;
use crate::dates::iso_utc;
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, to_utc_primitive,
    write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::non_empty;
use crate::permissions::{ActionKey, ViewKey};
use crate::routes::journey::state::upsert_journey_state_row;
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::{OffsetDateTime, PrimitiveDateTime};
use tokio_postgres::Transaction;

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

    let treatment_goal = non_empty(payload.treatment_goal.as_deref()).map(str::to_owned);
    let treatment_plan = non_empty(payload.treatment_plan.as_deref()).map(str::to_owned);
    let update_treatment_plan = payload
        .update_treatment_plan
        .unwrap_or(treatment_goal.is_some() || treatment_plan.is_some());

    if update_treatment_plan {
        auth.require_action(ActionKey::TreatmentPlanCreate)?;
    }

    let patient_id = payload.patient_id.trim().to_owned();
    let subjective = non_empty(payload.subjective.as_deref()).map(str::to_owned);
    let objective = compose_objective(
        non_empty(payload.objective.as_deref())
            .map(str::to_owned)
            .as_deref(),
        non_empty(payload.medical_history.as_deref())
            .map(str::to_owned)
            .as_deref(),
        non_empty(payload.heart_rate.as_deref())
            .map(str::to_owned)
            .as_deref(),
        non_empty(payload.temperature.as_deref())
            .map(str::to_owned)
            .as_deref(),
        non_empty(payload.blood_pressure.as_deref())
            .map(str::to_owned)
            .as_deref(),
    );
    let assessment = non_empty(payload.assessment.as_deref()).map(str::to_owned);
    let prognosis = non_empty(payload.prognosis.as_deref()).map(str::to_owned);
    let plan = compose_plan(
        non_empty(payload.plan.as_deref())
            .map(str::to_owned)
            .as_deref(),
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
            locked_at: if finalize { Some(iso_utc(now)) } else { None },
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
            locked_at: Some(iso_utc(existing_locked_at.assume_utc())),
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
        locked_at: Some(iso_utc(now)),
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
    let subjective = non_empty(payload.subjective.as_deref()).map(str::to_owned);
    let objective = non_empty(payload.objective.as_deref()).map(str::to_owned);
    let assessment = non_empty(payload.assessment.as_deref()).map(str::to_owned);
    let prognosis = non_empty(payload.prognosis.as_deref()).map(str::to_owned);
    let plan = non_empty(payload.plan.as_deref()).map(str::to_owned);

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
            locked_at: iso_utc(now),
        }),
    ))
}

struct ScopedClinicalNote {
    id: String,
    patient_id: String,
    locked_at: Option<PrimitiveDateTime>,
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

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
}
