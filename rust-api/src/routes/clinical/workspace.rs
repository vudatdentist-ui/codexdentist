use super::patient_scope::query_with_access;
use crate::AppState;
use crate::access::PatientScopeQuery;
use crate::dates::{age_in_years, iso_utc, vietnam_date_key, vietnam_datetime_english};
use crate::error::ApiError;
use crate::input::non_empty;
use crate::permissions::{AppRole, ViewKey, has_any_role};
use crate::session::AuthContext;
use axum::Json;
use axum::extract::{Query, State};
use serde::Serialize;
use time::{OffsetDateTime, PrimitiveDateTime};

const CLINICAL_WORKSPACE_VIEWS: &[ViewKey] =
    &[ViewKey::Clinical, ViewKey::Journey, ViewKey::Treatment];

const MUTABLE_CLINICAL_ROLES: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::Dentist,
    AppRole::Hygienist,
];

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClinicalPatientSummary {
    pub id: String,
    pub patient_code: Option<String>,
    pub name: String,
    pub age: u32,
    pub phone: String,
    pub email: Option<String>,
    pub city: String,
    pub clinic_id: String,
    pub date_of_birth: Option<String>,
    pub guardian_name: Option<String>,
    pub address: Option<String>,
    pub national_id: Option<String>,
    pub next_visit: &'static str,
    pub last_visit: &'static str,
    pub balance: i64,
    pub consent: &'static str,
    pub consent_version: Option<String>,
    pub consent_signed_at: Option<String>,
    pub flags: Vec<String>,
    pub treatment_progress: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClinicalNoteSummary {
    pub id: String,
    pub patient_id: String,
    pub patient: String,
    pub author: String,
    pub subjective: Option<String>,
    pub objective: Option<String>,
    pub assessment: Option<String>,
    pub prognosis: Option<String>,
    pub plan: Option<String>,
    pub locked_at: Option<String>,
    pub created_at: String,
    pub created_at_iso: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClinicalWorkspace {
    pub source: &'static str,
    pub can_mutate: bool,
    pub message: Option<String>,
    pub patients: Vec<ClinicalPatientSummary>,
    pub notes: Vec<ClinicalNoteSummary>,
}

pub async fn clinical_workspace(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<PatientScopeQuery>,
) -> Result<Json<ClinicalWorkspace>, ApiError> {
    if !CLINICAL_WORKSPACE_VIEWS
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
        r#"SELECT
            p."id",
            p."fullName",
            p."dateOfBirth",
            p."phone",
            p."email",
            c."city",
            p."clinicId",
            p."guardianName",
            p."address",
            p."nationalId",
            COALESCE(p."medicalAlerts", ARRAY[]::text[]),
            lc."status",
            lc."version",
            lc."signedAt",
            p."patientCode"
           FROM "Patient" p
           JOIN "Clinic" c ON c."id" = p."clinicId"
           LEFT JOIN LATERAL (
               SELECT pc."status"::text AS status, pc."version", pc."signedAt"
               FROM "PatientConsent" pc
               WHERE pc."patientId" = p."id"
               ORDER BY pc."createdAt" DESC
               LIMIT 1
           ) lc ON true"#,
        None,
        r#"ORDER BY p."fullName" ASC"#,
    )
    .await?;

    let mut patient_ids = Vec::with_capacity(patient_rows.len());
    let patients: Vec<ClinicalPatientSummary> = patient_rows
        .into_iter()
        .map(|row| {
            let id: String = row.get(0);
            patient_ids.push(id.clone());

            let dob = row
                .get::<_, Option<PrimitiveDateTime>>(2)
                .map(PrimitiveDateTime::assume_utc);
            let medical_alerts: Vec<String> =
                row.get::<_, Option<Vec<String>>>(10).unwrap_or_default();
            let consent_status: Option<String> = row.get(11);
            let consent_version: Option<String> = row.get(12);
            let consent_signed_at = row
                .get::<_, Option<PrimitiveDateTime>>(13)
                .map(PrimitiveDateTime::assume_utc);

            let flags = if medical_alerts.is_empty() {
                vec!["No medical alerts recorded".to_owned()]
            } else {
                medical_alerts
            };

            ClinicalPatientSummary {
                id,
                patient_code: row.get(14),
                name: row.get(1),
                age: dob.map_or(0, |d| age_in_years(d, now)),
                phone: row.get(3),
                email: row.get(4),
                city: row.get(5),
                clinic_id: row.get(6),
                date_of_birth: dob.map(vietnam_date_key),
                guardian_name: row.get(7),
                address: row.get(8),
                national_id: row.get(9),
                next_visit: "Clinical queue",
                last_visit: "Open chart",
                balance: 0,
                consent: if consent_status.as_deref() == Some("GRANTED") {
                    "Granted"
                } else {
                    "Needs renewal"
                },
                consent_version,
                consent_signed_at: consent_signed_at.map(vietnam_date_key),
                flags,
                treatment_progress: 0,
            }
        })
        .collect();

    let notes = if patient_ids.is_empty() {
        Vec::new()
    } else {
        // One patient's chart shows every visit; without a patient the list is only a glimpse.
        let note_limit: Option<i64> = patient_id.is_none().then_some(12);
        let note_rows = db
            .query(
                r#"SELECT
                    n."id",
                    n."patientId",
                    p."fullName",
                    a."fullName",
                    n."subjective",
                    n."objective",
                    n."assessment",
                    n."prognosis",
                    n."plan",
                    n."lockedAt",
                    n."createdAt"
                   FROM "ClinicalNote" n
                   JOIN "Patient" p ON p."id" = n."patientId"
                   JOIN "User" a ON a."id" = n."authorId"
                   WHERE n."patientId" = ANY($1)
                   ORDER BY n."createdAt" DESC
                   LIMIT $2"#,
                &[&patient_ids, &note_limit],
            )
            .await?;

        note_rows
            .into_iter()
            .map(|row| {
                let locked_at = row
                    .get::<_, Option<PrimitiveDateTime>>(9)
                    .map(PrimitiveDateTime::assume_utc);
                let created_at = row.get::<_, PrimitiveDateTime>(10).assume_utc();

                ClinicalNoteSummary {
                    id: row.get(0),
                    patient_id: row.get(1),
                    patient: row.get(2),
                    author: row.get(3),
                    subjective: row.get(4),
                    objective: row.get(5),
                    assessment: row.get(6),
                    prognosis: row.get(7),
                    plan: row.get(8),
                    locked_at: locked_at.map(vietnam_datetime_english),
                    created_at: vietnam_datetime_english(created_at),
                    created_at_iso: Some(iso_utc(created_at)),
                }
            })
            .collect()
    };

    let can_mutate =
        has_any_role(auth.session.role_context(), MUTABLE_CLINICAL_ROLES) && !patients.is_empty();
    let message = if patients.is_empty() {
        Some("Chưa có dữ liệu trong phạm vi hiện tại.".to_owned())
    } else {
        None
    };

    Ok(Json(ClinicalWorkspace {
        source: "database",
        can_mutate,
        message,
        patients,
        notes,
    }))
}
