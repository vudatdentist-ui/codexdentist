use crate::AppState;
use crate::db::to_utc_primitive;
use crate::error::ApiError;
use crate::permissions::{AppRole, ViewKey, has_any_role};
use crate::session::AuthContext;
use axum::Json;
use axum::extract::{Query, State};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use time::macros::offset;
use time::{Duration, Month, OffsetDateTime, PrimitiveDateTime, UtcOffset};
use tokio_postgres::Row;

const CLINICAL_WORKSPACE_VIEWS: &[ViewKey] =
    &[ViewKey::Clinical, ViewKey::Journey, ViewKey::Treatment];

const TREATMENT_WORKSPACE_VIEWS: &[ViewKey] =
    &[ViewKey::Treatment, ViewKey::Journey, ViewKey::Clinical];

const JOURNEY_WORKSPACE_VIEWS: &[ViewKey] =
    &[ViewKey::Journey, ViewKey::Clinical, ViewKey::Treatment];

const MUTABLE_CLINICAL_ROLES: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::Dentist,
    AppRole::Hygienist,
];

const MUTABLE_TREATMENT_ROLES: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::Dentist,
    AppRole::Hygienist,
    AppRole::FrontDesk,
];

const MUTABLE_JOURNEY_ROLES: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::Dentist,
    AppRole::Hygienist,
    AppRole::FrontDesk,
];

const APPOINTMENT_ACCESS_ROLES: &[AppRole] = &[AppRole::Dentist, AppRole::Hygienist];

const MAX_ODONTOGRAM_SNAPSHOT_BYTES: usize = 64 * 1024;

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

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatientScopeQuery {
    pub patient_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClinicalPatientSummary {
    pub id: String,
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

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TreatmentPatientOption {
    pub id: String,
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

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PatientJourneyStateSummary {
    pub id: String,
    pub patient_id: String,
    pub clinic_id: String,
    pub treatment_goal: String,
    pub treatment_plan: String,
    pub odontogram_teeth: Vec<String>,
    pub updated_at: String,
    pub updated_by_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum OdontogramAttributeValue {
    String(String),
    Number(serde_json::Number),
    Bool(bool),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OdontogramEntryTarget {
    pub scope: String,
    pub teeth: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dentition: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OdontogramEntry {
    pub id: String,
    pub concept_id: String,
    pub kind: String,
    pub status: String,
    pub target: OdontogramEntryTarget,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attributes: Option<BTreeMap<String, OdontogramAttributeValue>>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneralAssessmentNotes {
    pub both: String,
    pub upper: String,
    pub lower: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GeneralAssessmentState {
    pub both: BTreeMap<String, String>,
    pub upper: BTreeMap<String, String>,
    pub lower: BTreeMap<String, String>,
    pub notes: GeneralAssessmentNotes,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OdontogramData {
    pub version: u8,
    pub entries: Vec<OdontogramEntry>,
    pub general_assessment: GeneralAssessmentState,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PatientOdontogramStageSummary {
    pub snapshot: OdontogramData,
    pub revision: i32,
    pub updated_at: String,
    pub updated_at_iso: String,
}

#[derive(Debug, Serialize)]
pub struct PatientOdontogramStages {
    #[serde(rename = "INITIAL")]
    pub initial: PatientOdontogramStageSummary,
    #[serde(rename = "EXPECTED")]
    pub expected: Option<PatientOdontogramStageSummary>,
    #[serde(rename = "CURRENT")]
    pub current: PatientOdontogramStageSummary,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PatientOdontogramSummary {
    pub id: String,
    pub patient_id: String,
    pub clinic_id: String,
    pub stages: PatientOdontogramStages,
    pub updated_by_name: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JourneyCommentAttachmentSummary {
    pub id: String,
    pub url: String,
    pub name: Option<String>,
    pub mime_type: Option<String>,
    pub file_kind: Option<String>,
    pub size_bytes: Option<i32>,
    pub preview_url: Option<String>,
    pub thumbnail_url: Option<String>,
    pub patient_file_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JourneyCommentSummary {
    pub id: String,
    pub patient_id: String,
    pub clinic_id: String,
    pub author_name: String,
    pub body: String,
    pub attachment_url: Option<String>,
    pub attachment_name: Option<String>,
    pub attachment_mime: Option<String>,
    pub attachments: Vec<JourneyCommentAttachmentSummary>,
    pub created_at: String,
    pub created_at_iso: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JourneyRecordsWorkspace {
    pub source: &'static str,
    pub can_mutate: bool,
    pub message: Option<String>,
    pub states: Vec<PatientJourneyStateSummary>,
    pub odontograms: Vec<PatientOdontogramSummary>,
    pub comments: Vec<JourneyCommentSummary>,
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

struct RawJourneyComment {
    id: String,
    patient_id: String,
    clinic_id: String,
    author_name: Option<String>,
    body: String,
    attachment_url: Option<String>,
    attachment_name: Option<String>,
    attachment_mime: Option<String>,
    created_at: OffsetDateTime,
}

#[derive(Clone, Copy)]
enum PatientAccessMode {
    PatientPortal,
    ClinicalWindow,
    ClinicScoped,
}

fn resolve_patient_access_mode(auth: &AuthContext) -> PatientAccessMode {
    if auth.session.role == AppRole::Patient {
        PatientAccessMode::PatientPortal
    } else if has_any_role(auth.session.role_context(), APPOINTMENT_ACCESS_ROLES) {
        PatientAccessMode::ClinicalWindow
    } else {
        PatientAccessMode::ClinicScoped
    }
}

fn normalize_patient_id(patient_id: Option<&str>) -> Option<&str> {
    patient_id.map(str::trim).filter(|id| !id.is_empty())
}

async fn query_with_patient_access(
    db: &deadpool_postgres::Object,
    auth: &AuthContext,
    now: OffsetDateTime,
    patient_id: Option<&str>,
    select_and_from: &'static str,
    extra_where: Option<&'static str>,
    order_and_limit: &'static str,
) -> Result<Vec<Row>, ApiError> {
    let org_id = &auth.session.organization_id;
    let user_id = &auth.session.user_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let extra_clause = extra_where.map_or_else(String::new, |clause| format!("{clause} AND "));

    let rows = match resolve_patient_access_mode(auth) {
        PatientAccessMode::PatientPortal => {
            let sql = format!(
                r#"{select_and_from}
                   WHERE {extra_clause}p."organizationId" = $1
                     AND p."portalUserId" = $2
                     AND ($3::text IS NULL OR p."id" = $3)
                   {order_and_limit}"#
            );
            db.query(&sql, &[org_id, user_id, &patient_id]).await?
        }
        PatientAccessMode::ClinicalWindow => {
            let window_from = to_utc_primitive(now - Duration::days(30));
            let window_to = to_utc_primitive(now + Duration::days(7));
            let sql = format!(
                r#"{select_and_from}
                   WHERE {extra_clause}p."organizationId" = $1
                     AND (
                         p."clinicId" = ANY($2)
                         OR EXISTS (
                             SELECT 1
                             FROM "Appointment" a
                             WHERE a."patientId" = p."id"
                               AND a."providerId" = $3
                               AND a."startsAt" >= $4
                               AND a."startsAt" <= $5
                               AND a."status" NOT IN (
                                   'CANCELLED'::"AppointmentStatus",
                                   'NO_SHOW'::"AppointmentStatus"
                               )
                         )
                         OR EXISTS (
                             SELECT 1
                             FROM "TreatmentService" ts
                             WHERE ts."patientId" = p."id"
                               AND ts."createdById" = $3
                         )
                         OR EXISTS (
                             SELECT 1
                             FROM "TreatmentService" ts
                             JOIN "TreatmentServiceProgressEvent" pe
                               ON pe."treatmentServiceId" = ts."id"
                             WHERE ts."patientId" = p."id"
                               AND (
                                   pe."consultantId" = $3
                                   OR pe."performedById" = $3
                                   OR pe."clinicalSupportId" = $3
                                   OR pe."assistantPrimaryId" = $3
                                   OR pe."assistantSecondaryId" = $3
                               )
                         )
                     )
                     AND ($6::text IS NULL OR p."id" = $6)
                   {order_and_limit}"#
            );
            db.query(
                &sql,
                &[
                    org_id,
                    clinic_ids,
                    user_id,
                    &window_from,
                    &window_to,
                    &patient_id,
                ],
            )
            .await?
        }
        PatientAccessMode::ClinicScoped => {
            let sql = format!(
                r#"{select_and_from}
                   WHERE {extra_clause}p."organizationId" = $1
                     AND p."clinicId" = ANY($2)
                     AND ($3::text IS NULL OR p."id" = $3)
                   {order_and_limit}"#
            );
            db.query(&sql, &[org_id, clinic_ids, &patient_id]).await?
        }
    };

    Ok(rows)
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
    let patient_id = normalize_patient_id(query.patient_id.as_deref());
    let db = state.pool.get().await?;

    let patient_rows = query_with_patient_access(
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
            lc."signedAt"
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
                name: row.get(1),
                age: dob.map_or(0, |d| age_from_dob(d, now)),
                phone: row.get(3),
                email: row.get(4),
                city: row.get(5),
                clinic_id: row.get(6),
                date_of_birth: dob.map(format_vietnam_date_iso),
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
                consent_signed_at: consent_signed_at.map(format_vietnam_date_iso),
                flags,
                treatment_progress: 0,
            }
        })
        .collect();

    let notes = if patient_ids.is_empty() {
        Vec::new()
    } else {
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
                   LIMIT 12"#,
                &[&patient_ids],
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
                    locked_at: locked_at.map(format_en_gb_vietnam_datetime),
                    created_at: format_en_gb_vietnam_datetime(created_at),
                    created_at_iso: Some(format_iso_utc(created_at)),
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
    let patient_id = normalize_patient_id(query.patient_id.as_deref());
    let db = state.pool.get().await?;

    let patient_rows = query_with_patient_access(
        &db,
        &auth,
        now,
        patient_id,
        r#"SELECT p."id", p."fullName", p."clinicId"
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
                    created_at: format_iso_utc(plan.created_at),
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

pub async fn journey_records_workspace(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<PatientScopeQuery>,
) -> Result<Json<JourneyRecordsWorkspace>, ApiError> {
    if !JOURNEY_WORKSPACE_VIEWS
        .iter()
        .any(|&view| auth.can_access_view(view))
    {
        return Err(ApiError::Forbidden);
    }

    let now = OffsetDateTime::now_utc();
    let patient_id = normalize_patient_id(query.patient_id.as_deref());
    let db = state.pool.get().await?;

    let state_rows = query_with_patient_access(
        &db,
        &auth,
        now,
        patient_id,
        r#"SELECT
            s."id",
            s."patientId",
            s."clinicId",
            s."treatmentGoal",
            s."treatmentPlan",
            COALESCE(s."odontogramTeeth", ARRAY[]::text[]),
            s."updatedAt",
            u."fullName"
           FROM "PatientJourneyState" s
           JOIN "Patient" p ON p."id" = s."patientId"
           LEFT JOIN "User" u ON u."id" = s."updatedById""#,
        Some(r#"s."organizationId" = $1"#),
        r#"ORDER BY s."updatedAt" DESC LIMIT 400"#,
    )
    .await?;

    let states: Vec<PatientJourneyStateSummary> = state_rows
        .into_iter()
        .map(|row| {
            let updated_at = row.get::<_, PrimitiveDateTime>(6).assume_utc();
            PatientJourneyStateSummary {
                id: row.get(0),
                patient_id: row.get(1),
                clinic_id: row.get(2),
                treatment_goal: row.get::<_, Option<String>>(3).unwrap_or_default(),
                treatment_plan: row.get::<_, Option<String>>(4).unwrap_or_default(),
                odontogram_teeth: row.get(5),
                updated_at: format_vietnam_datetime_short(updated_at),
                updated_by_name: row.get(7),
            }
        })
        .collect();

    let odontogram_rows = query_with_patient_access(
        &db,
        &auth,
        now,
        patient_id,
        r#"SELECT
            o."id",
            o."patientId",
            o."clinicId",
            o."initialSnapshot",
            o."expectedSnapshot",
            o."currentSnapshot",
            o."initialRevision",
            o."expectedRevision",
            o."currentRevision",
            o."initialUpdatedAt",
            o."expectedUpdatedAt",
            o."currentUpdatedAt",
            u."fullName"
           FROM "PatientOdontogram" o
           JOIN "Patient" p ON p."id" = o."patientId"
           LEFT JOIN "User" u ON u."id" = o."updatedById""#,
        Some(r#"o."organizationId" = $1"#),
        r#"ORDER BY o."updatedAt" DESC LIMIT 400"#,
    )
    .await?;

    let odontograms: Vec<PatientOdontogramSummary> = odontogram_rows
        .into_iter()
        .filter_map(|row| {
            let initial_raw: Value = row.get(3);
            let expected_raw: Option<Value> = row.get(4);
            let current_raw: Value = row.get(5);

            let initial_snapshot = normalize_odontogram_data(&initial_raw)?;
            let expected_snapshot = match expected_raw {
                None | Some(Value::Null) => None,
                Some(ref val) => Some(normalize_odontogram_data(val)?),
            };
            let current_snapshot = normalize_odontogram_data(&current_raw)?;

            let initial_updated_at = row.get::<_, PrimitiveDateTime>(9).assume_utc();
            let expected_updated_at = row
                .get::<_, Option<PrimitiveDateTime>>(10)
                .map(PrimitiveDateTime::assume_utc);
            let current_updated_at = row.get::<_, PrimitiveDateTime>(11).assume_utc();

            let expected_stage = match (expected_snapshot, expected_updated_at) {
                (Some(snapshot), Some(updated_at)) => Some(PatientOdontogramStageSummary {
                    snapshot,
                    revision: row.get(7),
                    updated_at: format_vietnam_datetime_short(updated_at),
                    updated_at_iso: format_iso_utc(updated_at),
                }),
                _ => None,
            };

            Some(PatientOdontogramSummary {
                id: row.get(0),
                patient_id: row.get(1),
                clinic_id: row.get(2),
                stages: PatientOdontogramStages {
                    initial: PatientOdontogramStageSummary {
                        snapshot: initial_snapshot,
                        revision: row.get(6),
                        updated_at: format_vietnam_datetime_short(initial_updated_at),
                        updated_at_iso: format_iso_utc(initial_updated_at),
                    },
                    expected: expected_stage,
                    current: PatientOdontogramStageSummary {
                        snapshot: current_snapshot,
                        revision: row.get(8),
                        updated_at: format_vietnam_datetime_short(current_updated_at),
                        updated_at_iso: format_iso_utc(current_updated_at),
                    },
                },
                updated_by_name: row.get(12),
            })
        })
        .collect();

    let comment_rows = query_with_patient_access(
        &db,
        &auth,
        now,
        patient_id,
        r#"SELECT
            jc."id",
            jc."patientId",
            jc."clinicId",
            u."fullName",
            jc."body",
            jc."attachmentUrl",
            jc."attachmentName",
            jc."attachmentMime",
            jc."createdAt"
           FROM "JourneyComment" jc
           JOIN "Patient" p ON p."id" = jc."patientId"
           LEFT JOIN "User" u ON u."id" = jc."authorId""#,
        Some(r#"jc."organizationId" = $1"#),
        r#"ORDER BY jc."createdAt" DESC LIMIT 400"#,
    )
    .await?;

    let raw_comments: Vec<RawJourneyComment> = comment_rows
        .into_iter()
        .map(|row| RawJourneyComment {
            id: row.get(0),
            patient_id: row.get(1),
            clinic_id: row.get(2),
            author_name: row.get(3),
            body: row.get(4),
            attachment_url: row.get(5),
            attachment_name: row.get(6),
            attachment_mime: row.get(7),
            created_at: row.get::<_, PrimitiveDateTime>(8).assume_utc(),
        })
        .collect();

    let mut attachments_by_comment: HashMap<String, Vec<JourneyCommentAttachmentSummary>> =
        HashMap::new();
    if !raw_comments.is_empty() {
        let comment_ids: Vec<String> = raw_comments.iter().map(|c| c.id.clone()).collect();
        let attachment_rows = db
            .query(
                r#"SELECT
                    jca."id",
                    jca."commentId",
                    jca."url",
                    jca."name",
                    jca."mimeType",
                    jca."fileKind",
                    jca."sizeBytes",
                    jca."previewUrl",
                    jca."thumbnailUrl",
                    jca."patientFileId"
                   FROM "JourneyCommentAttachment" jca
                   WHERE jca."commentId" = ANY($1)
                   ORDER BY jca."commentId" ASC, jca."sortOrder" ASC"#,
                &[&comment_ids],
            )
            .await?;

        for row in attachment_rows {
            let comment_id: String = row.get(1);
            let attachment = JourneyCommentAttachmentSummary {
                id: row.get(0),
                url: row.get(2),
                name: row.get(3),
                mime_type: row.get(4),
                file_kind: row.get(5),
                size_bytes: row.get(6),
                preview_url: row.get(7),
                thumbnail_url: row.get(8),
                patient_file_id: row.get(9),
            };
            attachments_by_comment
                .entry(comment_id)
                .or_default()
                .push(attachment);
        }
    }

    let comments: Vec<JourneyCommentSummary> = raw_comments
        .into_iter()
        .map(|comment| {
            let mut attachments = attachments_by_comment
                .remove(&comment.id)
                .unwrap_or_default();
            if attachments.is_empty()
                && let Some(ref url) = comment.attachment_url
                && !url.is_empty()
            {
                attachments.push(JourneyCommentAttachmentSummary {
                    id: format!("{}-legacy-attachment", comment.id),
                    url: url.clone(),
                    name: comment.attachment_name.clone(),
                    mime_type: comment.attachment_mime.clone(),
                    file_kind: None,
                    size_bytes: None,
                    preview_url: None,
                    thumbnail_url: None,
                    patient_file_id: None,
                });
            }

            JourneyCommentSummary {
                id: comment.id,
                patient_id: comment.patient_id,
                clinic_id: comment.clinic_id,
                author_name: comment.author_name.unwrap_or_else(|| "System".to_owned()),
                body: comment.body,
                attachment_url: comment.attachment_url,
                attachment_name: comment.attachment_name,
                attachment_mime: comment.attachment_mime,
                attachments,
                created_at: format_vietnam_datetime_short(comment.created_at),
                created_at_iso: format_iso_utc(comment.created_at),
            }
        })
        .collect();

    let can_mutate = has_any_role(auth.session.role_context(), MUTABLE_JOURNEY_ROLES);

    Ok(Json(JourneyRecordsWorkspace {
        source: "database",
        can_mutate,
        message: None,
        states,
        odontograms,
        comments,
    }))
}

fn treatment_status_label(status: &str) -> &'static str {
    match status {
        "DRAFT" => "Draft",
        "PRESENTED" => "Presented",
        "ACCEPTED" => "Accepted",
        "IN_PROGRESS" => "In progress",
        "COMPLETED" => "Completed",
        "DECLINED" => "Declined",
        _ => "Draft",
    }
}

fn age_from_dob(dob: OffsetDateTime, now: OffsetDateTime) -> u32 {
    let mut age = now.year() - dob.year();
    let month_delta = i32::from(u8::from(now.month())) - i32::from(u8::from(dob.month()));
    if month_delta < 0 || (month_delta == 0 && now.day() < dob.day()) {
        age -= 1;
    }
    u32::try_from(age.max(0)).unwrap_or(0)
}

fn format_vietnam_date_iso(dt: OffsetDateTime) -> String {
    let vn = dt.to_offset(offset!(+7));
    format!(
        "{:04}-{:02}-{:02}",
        vn.year(),
        u8::from(vn.month()),
        vn.day()
    )
}

fn format_en_gb_vietnam_datetime(dt: OffsetDateTime) -> String {
    let vn = dt.to_offset(offset!(+7));
    let month_short = match vn.month() {
        Month::January => "Jan",
        Month::February => "Feb",
        Month::March => "Mar",
        Month::April => "Apr",
        Month::May => "May",
        Month::June => "Jun",
        Month::July => "Jul",
        Month::August => "Aug",
        Month::September => "Sept",
        Month::October => "Oct",
        Month::November => "Nov",
        Month::December => "Dec",
    };
    format!(
        "{} {} {}, {:02}:{:02}",
        vn.day(),
        month_short,
        vn.year(),
        vn.hour(),
        vn.minute()
    )
}

fn format_vietnam_datetime_short(dt: OffsetDateTime) -> String {
    let vn = dt.to_offset(offset!(+7));
    format!(
        "{:02}:{:02} {}/{}/{:02}",
        vn.hour(),
        vn.minute(),
        vn.day(),
        u8::from(vn.month()),
        vn.year().rem_euclid(100)
    )
}

fn format_iso_utc(dt: OffsetDateTime) -> String {
    let utc = dt.to_offset(UtcOffset::UTC);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        utc.year(),
        u8::from(utc.month()),
        utc.day(),
        utc.hour(),
        utc.minute(),
        utc.second(),
        utc.millisecond()
    )
}

pub(crate) fn normalize_odontogram_data(value: &Value) -> Option<OdontogramData> {
    let obj = value.as_object()?;
    let version = obj.get("version")?.as_u64()?;
    if version != 1 && version != 2 {
        return None;
    }

    let serialized = serde_json::to_string(value).ok()?;
    if serialized.len() > MAX_ODONTOGRAM_SNAPSHOT_BYTES {
        return None;
    }

    if version == 1 {
        return migrate_legacy_odontogram(obj);
    }

    let entries = normalize_entries(obj.get("entries")?)?;
    let general_assessment = normalize_general_assessment(obj.get("generalAssessment")?)?;

    Some(OdontogramData {
        version: 2,
        entries,
        general_assessment,
    })
}

fn migrate_legacy_odontogram(obj: &Map<String, Value>) -> Option<OdontogramData> {
    let surface_state = normalize_surface_state(obj.get("surfaceState")?)?;
    let anatomy_state = match obj.get("anatomyState") {
        None => Vec::new(),
        Some(val) => normalize_anatomy_state(val)?,
    };
    let marker_state = normalize_marker_state(obj.get("markerState")?)?;
    let bridges = normalize_bridges(obj.get("bridges")?)?;
    let general_assessment = normalize_general_assessment(obj.get("quickDiagnosis")?)?;

    let mut entries = Vec::with_capacity(
        surface_state.len() + anatomy_state.len() + marker_state.len() + bridges.len(),
    );

    for (tooth, surface, condition) in surface_state {
        let id = format!("surface:{tooth}:{surface}");
        let concept_id = condition_concept(&condition).to_owned();
        let kind = condition_kind(&condition).to_owned();
        let status = condition_status(&condition).to_owned();
        let dentition = dentition_for_tooth(&tooth).to_owned();
        let mut attrs = BTreeMap::new();
        attrs.insert(
            "conditionId".to_owned(),
            OdontogramAttributeValue::String(condition),
        );
        entries.push(OdontogramEntry {
            id,
            concept_id,
            kind,
            status,
            target: OdontogramEntryTarget {
                scope: "surface".to_owned(),
                teeth: vec![tooth],
                surface: Some(surface),
                region: None,
                dentition: Some(dentition),
            },
            attributes: Some(attrs),
        });
    }

    for (tooth, region, condition) in anatomy_state {
        let id = format!("region:{tooth}:{region}:condition");
        let concept_id = condition_concept(&condition).to_owned();
        let kind = condition_kind(&condition).to_owned();
        let status = condition_status(&condition).to_owned();
        let dentition = dentition_for_tooth(&tooth).to_owned();
        let mut attrs = BTreeMap::new();
        attrs.insert(
            "conditionId".to_owned(),
            OdontogramAttributeValue::String(condition),
        );
        entries.push(OdontogramEntry {
            id,
            concept_id,
            kind,
            status,
            target: OdontogramEntryTarget {
                scope: "region".to_owned(),
                teeth: vec![tooth],
                surface: None,
                region: Some(region),
                dentition: Some(dentition),
            },
            attributes: Some(attrs),
        });
    }

    for (tooth, marker) in marker_state {
        let id = format!("marker:{tooth}:{marker}");
        let concept_id = format!("marker.{marker}");
        let kind = marker_kind(&marker).to_owned();
        let status = marker_status(&marker).to_owned();
        let target_kind = default_marker_target(&marker);
        let (scope, region) = if target_kind == "tooth" {
            ("tooth".to_owned(), None)
        } else {
            ("region".to_owned(), Some(target_kind.to_owned()))
        };
        let dentition = dentition_for_tooth(&tooth).to_owned();
        let mut attrs = BTreeMap::new();
        attrs.insert(
            "markerId".to_owned(),
            OdontogramAttributeValue::String(marker),
        );
        entries.push(OdontogramEntry {
            id,
            concept_id,
            kind,
            status,
            target: OdontogramEntryTarget {
                scope,
                teeth: vec![tooth],
                surface: None,
                region,
                dentition: Some(dentition),
            },
            attributes: Some(attrs),
        });
    }

    for (id, dentition, teeth) in bridges {
        entries.push(OdontogramEntry {
            id: format!("bridge:{id}"),
            concept_id: "bridge".to_owned(),
            kind: "prosthesis".to_owned(),
            status: "existing".to_owned(),
            target: OdontogramEntryTarget {
                scope: "span".to_owned(),
                teeth,
                surface: None,
                region: None,
                dentition: Some(dentition),
            },
            attributes: None,
        });
    }

    Some(OdontogramData {
        version: 2,
        entries,
        general_assessment,
    })
}

fn normalize_entries(value: &Value) -> Option<Vec<OdontogramEntry>> {
    let arr = value.as_array()?;
    if arr.len() > 900 {
        return None;
    }

    let mut seen_ids = HashSet::with_capacity(arr.len());
    let mut result = Vec::with_capacity(arr.len());

    for candidate in arr {
        let obj = candidate.as_object()?;
        let id = obj.get("id")?.as_str()?;
        let id_len = id.encode_utf16().count();
        if !(1..=160).contains(&id_len) || !seen_ids.insert(id) {
            return None;
        }

        let concept_id = obj.get("conceptId")?.as_str()?;
        if !is_valid_token(concept_id, 80) {
            return None;
        }

        let kind = obj.get("kind")?.as_str()?;
        if !ENTRY_KINDS.contains(&kind) {
            return None;
        }

        let status = obj.get("status")?.as_str()?;
        if !ENTRY_STATUSES.contains(&status) {
            return None;
        }

        let target = normalize_entry_target(obj.get("target")?)?;
        let attributes = match obj.get("attributes") {
            None => None,
            Some(attr_val) => Some(normalize_entry_attributes(attr_val)?),
        };

        result.push(OdontogramEntry {
            id: id.to_owned(),
            concept_id: concept_id.to_owned(),
            kind: kind.to_owned(),
            status: status.to_owned(),
            target,
            attributes,
        });
    }

    Some(result)
}

fn normalize_entry_target(value: &Value) -> Option<OdontogramEntryTarget> {
    let obj = value.as_object()?;
    let raw_teeth = obj.get("teeth")?.as_array()?;
    let mut teeth = Vec::with_capacity(raw_teeth.len());
    let mut seen_teeth = HashSet::with_capacity(raw_teeth.len());
    for item in raw_teeth {
        let tooth = item.as_str()?;
        if !is_tooth(tooth) || !seen_teeth.insert(tooth) {
            return None;
        }
        teeth.push(tooth.to_owned());
    }

    let scope = obj.get("scope")?.as_str()?;
    if !matches!(scope, "tooth" | "surface" | "region" | "span") {
        return None;
    }
    if scope != "span" && teeth.len() != 1 {
        return None;
    }
    if scope == "span" && teeth.len() < 2 {
        return None;
    }

    let dentition = match obj.get("dentition") {
        None => None,
        Some(val) => {
            let s = val.as_str()?;
            if s != "adult" && s != "primary" {
                return None;
            }
            if teeth.iter().any(|t| dentition_for_tooth(t) != s) {
                return None;
            }
            Some(s.to_owned())
        }
    };

    let surface = if scope == "surface" {
        let first_tooth = teeth.first()?;
        let s = obj.get("surface")?.as_str()?;
        if !is_surface_for_tooth(first_tooth, s) {
            return None;
        }
        Some(s.to_owned())
    } else {
        None
    };

    let region = if scope == "region" {
        let r = obj.get("region")?.as_str()?;
        if r != "crown" && r != "root" {
            return None;
        }
        Some(r.to_owned())
    } else {
        None
    };

    if scope == "span" && !is_contiguous_span(&teeth) {
        return None;
    }

    Some(OdontogramEntryTarget {
        scope: scope.to_owned(),
        teeth,
        surface,
        region,
        dentition,
    })
}

fn normalize_entry_attributes(value: &Value) -> Option<BTreeMap<String, OdontogramAttributeValue>> {
    let obj = value.as_object()?;
    if obj.len() > 12 {
        return None;
    }

    let mut result = BTreeMap::new();
    for (key, entry) in obj {
        if !is_valid_token(key, 48) {
            return None;
        }
        let attr = match entry {
            Value::String(s) => {
                if s.encode_utf16().count() > 500 {
                    return None;
                }
                OdontogramAttributeValue::String(s.clone())
            }
            Value::Number(n) => {
                if !n.as_f64().is_some_and(f64::is_finite) {
                    return None;
                }
                OdontogramAttributeValue::Number(n.clone())
            }
            Value::Bool(b) => OdontogramAttributeValue::Bool(*b),
            _ => return None,
        };
        result.insert(key.clone(), attr);
    }

    Some(result)
}

fn normalize_surface_state(value: &Value) -> Option<Vec<(String, String, String)>> {
    let obj = value.as_object()?;
    if obj.len() > 260 {
        return None;
    }

    let mut result = Vec::with_capacity(obj.len());
    for (key, cond_val) in obj {
        let mut parts = key.split('.');
        let tooth = parts.next()?;
        let surface = parts.next()?;
        if parts.next().is_some() {
            return None;
        }
        let condition = cond_val.as_str()?;
        if !is_tooth(tooth)
            || !is_surface_for_tooth(tooth, surface)
            || !CONDITION_IDS.contains(&condition)
        {
            return None;
        }
        result.push((tooth.to_owned(), surface.to_owned(), condition.to_owned()));
    }

    Some(result)
}

fn normalize_anatomy_state(value: &Value) -> Option<Vec<(String, String, String)>> {
    let obj = value.as_object()?;
    if obj.len() > 104 {
        return None;
    }

    let mut result = Vec::with_capacity(obj.len());
    for (key, cond_val) in obj {
        let mut parts = key.split('.');
        let tooth = parts.next()?;
        let zone = parts.next()?;
        if parts.next().is_some() {
            return None;
        }
        let condition = cond_val.as_str()?;
        if !is_tooth(tooth)
            || (zone != "crown" && zone != "root")
            || !CONDITION_IDS.contains(&condition)
        {
            return None;
        }
        result.push((tooth.to_owned(), zone.to_owned(), condition.to_owned()));
    }

    Some(result)
}

fn normalize_marker_state(value: &Value) -> Option<Vec<(String, String)>> {
    let obj = value.as_object()?;
    if obj.len() > 520 {
        return None;
    }

    let mut result = Vec::with_capacity(obj.len());
    for (key, enabled_val) in obj {
        let mut parts = key.split('.');
        let tooth = parts.next()?;
        let marker = parts.next()?;
        if parts.next().is_some() {
            return None;
        }
        if !is_tooth(tooth) || !MARKER_IDS.contains(&marker) || enabled_val.as_bool() != Some(true)
        {
            return None;
        }
        result.push((tooth.to_owned(), marker.to_owned()));
    }

    Some(result)
}

fn normalize_bridges(value: &Value) -> Option<Vec<(String, String, Vec<String>)>> {
    let arr = value.as_array()?;
    if arr.len() > 32 {
        return None;
    }

    let mut seen = HashSet::with_capacity(arr.len());
    let mut result = Vec::with_capacity(arr.len());

    for item in arr {
        let obj = item.as_object()?;
        let dentition = obj.get("dentition")?.as_str()?;
        if dentition != "adult" && dentition != "primary" {
            return None;
        }

        let raw_teeth = obj.get("teeth")?.as_array()?;
        if raw_teeth.len() < 2 {
            return None;
        }

        let mut teeth = Vec::with_capacity(raw_teeth.len());
        let mut unique_teeth = HashSet::with_capacity(raw_teeth.len());
        for t_val in raw_teeth {
            let t = t_val.as_str()?;
            if !is_tooth(t) || !unique_teeth.insert(t) {
                return None;
            }
            teeth.push(t);
        }

        let first = *teeth.first()?;
        let arch = find_arch(first)?;
        if dentition_for_tooth(first) != dentition {
            return None;
        }

        let mut indexes = Vec::with_capacity(teeth.len());
        for tooth in &teeth {
            let idx = arch.iter().position(|candidate| candidate == tooth)?;
            indexes.push(idx);
        }
        indexes.sort_unstable();
        for pair in indexes.windows(2) {
            if pair[1] != pair[0] + 1 {
                return None;
            }
        }

        let normalized_teeth: Vec<String> = indexes
            .into_iter()
            .filter_map(|idx| arch.get(idx).map(|s| (*s).to_owned()))
            .collect();
        if normalized_teeth.len() != teeth.len() {
            return None;
        }

        let id = format!("{dentition}:{}", normalized_teeth.join("-"));
        if !seen.insert(id.clone()) {
            return None;
        }

        result.push((id, dentition.to_owned(), normalized_teeth));
    }

    Some(result)
}

fn normalize_general_assessment(value: &Value) -> Option<GeneralAssessmentState> {
    let obj = value.as_object()?;

    let both = normalize_assessment_scope("both", obj.get("both")?)?;
    let upper = normalize_assessment_scope("upper", obj.get("upper")?)?;
    let lower = normalize_assessment_scope("lower", obj.get("lower")?)?;

    let mut notes = GeneralAssessmentNotes {
        both: String::new(),
        upper: String::new(),
        lower: String::new(),
    };

    if let Some(notes_val) = obj.get("notes") {
        let notes_obj = notes_val.as_object()?;
        notes.both = validate_assessment_note(notes_obj.get("both")?)?;
        notes.upper = validate_assessment_note(notes_obj.get("upper")?)?;
        notes.lower = validate_assessment_note(notes_obj.get("lower")?)?;
    }

    Some(GeneralAssessmentState {
        both,
        upper,
        lower,
        notes,
    })
}

fn normalize_assessment_scope(scope: &str, value: &Value) -> Option<BTreeMap<String, String>> {
    let obj = value.as_object()?;
    let mut result = BTreeMap::new();
    for (group, selected_val) in obj {
        let selected = selected_val.as_str()?;
        let allowed = allowed_quick_diagnosis_options(scope, group)?;
        if !allowed.contains(&selected) {
            return None;
        }
        result.insert(group.clone(), selected.to_owned());
    }
    Some(result)
}

fn validate_assessment_note(value: &Value) -> Option<String> {
    let s = value.as_str()?;
    if s.encode_utf16().count() > 500 {
        return None;
    }
    Some(s.to_owned())
}

fn allowed_quick_diagnosis_options(scope: &str, group: &str) -> Option<&'static [&'static str]> {
    match scope {
        "both" => match group {
            "gingiva" => Some(&["healthy", "localized", "generalized"]),
            "calculus" => Some(&["none", "light", "moderate", "heavy"]),
            "plaque" => Some(&["low", "moderate", "high"]),
            "oral-hygiene" => Some(&["good", "fair", "poor"]),
            "angle" => Some(&["class-i", "class-ii-1", "class-ii-2", "class-iii"]),
            "overjet" => Some(&["normal", "increased", "reverse"]),
            "overbite" => Some(&["normal", "deep", "open"]),
            "crossbite" => Some(&["present"]),
            "midline" => Some(&["deviated"]),
            _ => None,
        },
        "upper" | "lower" => match group {
            "crowding" | "spacing" => Some(&["mild", "moderate", "severe"]),
            "narrow" | "asymmetry" => Some(&["present"]),
            _ => None,
        },
        _ => None,
    }
}

fn condition_concept(condition: &str) -> &str {
    match condition {
        "existing" => "restoration",
        "inlayOnlay" => "inlay-onlay",
        "planned" => "treatment",
        other => other,
    }
}

fn condition_kind(condition: &str) -> &'static str {
    match condition {
        "existing" | "inlayOnlay" => "restoration",
        "planned" => "procedure",
        _ => "condition",
    }
}

fn condition_status(condition: &str) -> &'static str {
    match condition {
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

fn dentition_for_tooth(tooth: &str) -> &'static str {
    match tooth.as_bytes().first().copied() {
        Some(b) if b > b'4' => "primary",
        _ => "adult",
    }
}

fn find_arch(tooth: &str) -> Option<&'static [&'static str]> {
    ARCHES.iter().copied().find(|arch| arch.contains(&tooth))
}

fn is_tooth(value: &str) -> bool {
    find_arch(value).is_some()
}

fn is_surface_for_tooth(tooth: &str, surface: &str) -> bool {
    if matches!(surface, "M" | "D" | "B" | "L") {
        return true;
    }
    match tooth.as_bytes().get(1).copied() {
        Some(b) if b <= b'3' => surface == "I",
        Some(_) => surface == "O",
        None => false,
    }
}

fn is_contiguous_span(teeth: &[String]) -> bool {
    let Some(first) = teeth.first() else {
        return false;
    };
    let Some(arch) = find_arch(first) else {
        return false;
    };

    let mut indexes = Vec::with_capacity(teeth.len());
    for tooth in teeth {
        let Some(idx) = arch
            .iter()
            .position(|candidate| *candidate == tooth.as_str())
        else {
            return false;
        };
        indexes.push(idx);
    }
    indexes.sort_unstable();
    indexes.windows(2).all(|pair| pair[1] == pair[0] + 1)
}

fn is_valid_token(value: &str, max_len: usize) -> bool {
    !value.is_empty()
        && value.len() <= max_len
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use serde_json::json;
    use time::macros::datetime;

    #[test]
    fn date_and_time_formatters_match_node_intl() {
        let jan = datetime!(2026-01-05 01:05:00 UTC);
        assert_eq!(format_vietnam_date_iso(jan), "2026-01-05");
        assert_eq!(format_en_gb_vietnam_datetime(jan), "5 Jan 2026, 08:05");
        assert_eq!(format_vietnam_datetime_short(jan), "08:05 5/1/26");
        assert_eq!(format_iso_utc(jan), "2026-01-05T01:05:00.000Z");

        let sept = datetime!(2026-09-15 14:30:00 UTC);
        assert_eq!(format_en_gb_vietnam_datetime(sept), "15 Sept 2026, 21:30");
        assert_eq!(format_vietnam_datetime_short(sept), "21:30 15/9/26");

        let year_2005 = datetime!(2005-03-04 00:05:00 UTC);
        assert_eq!(format_vietnam_datetime_short(year_2005), "07:05 4/3/05");

        let rollover = datetime!(2026-12-31 17:00:00 UTC);
        assert_eq!(format_vietnam_date_iso(rollover), "2027-01-01");
        assert_eq!(format_en_gb_vietnam_datetime(rollover), "1 Jan 2027, 00:00");
        assert_eq!(format_vietnam_datetime_short(rollover), "00:00 1/1/27");
    }

    #[test]
    fn treatment_status_labels_match_ts() {
        assert_eq!(treatment_status_label("DRAFT"), "Draft");
        assert_eq!(treatment_status_label("PRESENTED"), "Presented");
        assert_eq!(treatment_status_label("ACCEPTED"), "Accepted");
        assert_eq!(treatment_status_label("IN_PROGRESS"), "In progress");
        assert_eq!(treatment_status_label("COMPLETED"), "Completed");
        assert_eq!(treatment_status_label("DECLINED"), "Declined");
        assert_eq!(treatment_status_label("UNKNOWN"), "Draft");
    }

    #[test]
    fn normalizes_v2_odontogram_and_rejects_malformed_snapshots() {
        let valid_v2 = json!({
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
                    "attributes": {
                        "severity": "deep",
                        "depthMm": 3,
                        "verified": true
                    }
                },
                {
                    "id": "entry-2",
                    "conceptId": "bridge",
                    "kind": "prosthesis",
                    "status": "existing",
                    "target": {
                        "scope": "span",
                        "teeth": ["13", "12", "11"]
                    }
                }
            ],
            "generalAssessment": {
                "both": { "gingiva": "healthy", "oral-hygiene": "good" },
                "upper": { "crowding": "mild" },
                "lower": {}
            }
        });

        let normalized = normalize_odontogram_data(&valid_v2).unwrap();
        assert_eq!(normalized.version, 2);
        assert_eq!(normalized.entries.len(), 2);
        assert_eq!(normalized.general_assessment.notes.both, "");

        let serialized = serde_json::to_value(&normalized).unwrap();
        assert_eq!(serialized["entries"][0]["target"]["surface"], "O");
        assert!(serialized["entries"][0]["target"].get("region").is_none());
        assert!(serialized["entries"][1].get("attributes").is_none());
        assert!(
            serialized["entries"][1]["target"]
                .get("dentition")
                .is_none()
        );

        // Non-contiguous span must fail
        let bad_span = json!({
            "version": 2,
            "entries": [{
                "id": "b1",
                "conceptId": "bridge",
                "kind": "prosthesis",
                "status": "existing",
                "target": { "scope": "span", "teeth": ["14", "11"] }
            }],
            "generalAssessment": { "both": {}, "upper": {}, "lower": {} }
        });
        assert!(normalize_odontogram_data(&bad_span).is_none());

        // Incisor with occlusal surface must fail (anterior teeth use "I", not "O")
        let bad_surface = json!({
            "version": 2,
            "entries": [{
                "id": "s1",
                "conceptId": "caries",
                "kind": "condition",
                "status": "observed",
                "target": { "scope": "surface", "teeth": ["11"], "surface": "O" }
            }],
            "generalAssessment": { "both": {}, "upper": {}, "lower": {} }
        });
        assert!(normalize_odontogram_data(&bad_surface).is_none());
    }

    #[test]
    fn migrates_v1_legacy_odontogram_to_v2() {
        let v1 = json!({
            "version": 1,
            "surfaceState": { "11.I": "caries" },
            "anatomyState": { "16.crown": "inlayOnlay" },
            "markerState": { "36.rootCanal": true, "46.missing": true },
            "bridges": [{ "dentition": "adult", "teeth": ["12", "11"] }],
            "quickDiagnosis": {
                "both": { "calculus": "light" },
                "upper": {},
                "lower": { "narrow": "present" },
                "notes": { "both": "ok", "upper": "", "lower": "tight" }
            }
        });

        let migrated = normalize_odontogram_data(&v1).unwrap();
        assert_eq!(migrated.version, 2);
        assert_eq!(migrated.entries.len(), 5);
        assert_eq!(migrated.entries[0].id, "surface:11:I");
        assert_eq!(migrated.entries[1].id, "region:16:crown:condition");
        assert_eq!(migrated.entries[1].concept_id, "inlay-onlay");
        assert_eq!(migrated.entries[4].id, "bridge:adult:12-11");
        assert_eq!(migrated.general_assessment.notes.lower, "tight");
    }

    #[test]
    fn workspace_structs_serialize_exact_camel_case_and_stage_keys() {
        let clinical = ClinicalWorkspace {
            source: "database",
            can_mutate: true,
            message: None,
            patients: Vec::new(),
            notes: Vec::new(),
        };
        let cv = serde_json::to_value(&clinical).unwrap();
        assert_eq!(cv["source"], "database");
        assert_eq!(cv["canMutate"], true);
        assert!(cv["message"].is_null());

        let treatment = TreatmentWorkspace {
            source: "database",
            can_mutate: false,
            message: Some("empty".to_owned()),
            patients: Vec::new(),
            plans: Vec::new(),
        };
        let tv = serde_json::to_value(&treatment).unwrap();
        assert_eq!(tv["canMutate"], false);
        assert_eq!(tv["message"], "empty");

        let empty_snap = OdontogramData {
            version: 2,
            entries: Vec::new(),
            general_assessment: GeneralAssessmentState {
                both: BTreeMap::new(),
                upper: BTreeMap::new(),
                lower: BTreeMap::new(),
                notes: GeneralAssessmentNotes {
                    both: String::new(),
                    upper: String::new(),
                    lower: String::new(),
                },
            },
        };
        let odo = PatientOdontogramSummary {
            id: "odo_1".to_owned(),
            patient_id: "pat_1".to_owned(),
            clinic_id: "hcm-q1".to_owned(),
            stages: PatientOdontogramStages {
                initial: PatientOdontogramStageSummary {
                    snapshot: empty_snap.clone(),
                    revision: 1,
                    updated_at: "08:05 5/1/26".to_owned(),
                    updated_at_iso: "2026-01-05T01:05:00.000Z".to_owned(),
                },
                expected: None,
                current: PatientOdontogramStageSummary {
                    snapshot: empty_snap,
                    revision: 2,
                    updated_at: "08:05 5/1/26".to_owned(),
                    updated_at_iso: "2026-01-05T01:05:00.000Z".to_owned(),
                },
            },
            updated_by_name: None,
        };
        let ov = serde_json::to_value(&odo).unwrap();
        assert!(ov["stages"]["INITIAL"].is_object());
        assert!(ov["stages"]["EXPECTED"].is_null());
        assert!(ov["stages"]["CURRENT"].is_object());
        assert_eq!(ov["stages"]["CURRENT"]["revision"], 2);
        assert_eq!(ov["patientId"], "pat_1");
    }
}
