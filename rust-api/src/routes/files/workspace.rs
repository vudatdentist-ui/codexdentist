use crate::AppState;
use crate::access::PatientScopeQuery;
use crate::dates::{iso_utc, vietnam_date_key, vietnam_date_short, vietnam_datetime_short};
use crate::db::to_utc_primitive;
use crate::error::ApiError;
use crate::input::non_empty;
use crate::permissions::{APPOINTMENT_ACCESS_ROLES, AppRole, ViewKey, has_any_role};
use crate::routes::files::download::can_serve_patient_file;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::{Query, State};
use serde::Serialize;
use time::{Duration, OffsetDateTime, PrimitiveDateTime};

const PATIENT_FILES_WORKSPACE_VIEWS: &[ViewKey] = &[
    ViewKey::Journey,
    ViewKey::Clinical,
    ViewKey::Treatment,
    ViewKey::Patients,
];

const MUTABLE_FILE_ROLES: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::Dentist,
    AppRole::Hygienist,
    AppRole::FrontDesk,
];

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PatientFileSummary {
    pub id: String,
    pub patient_id: String,
    pub patient_name: String,
    pub clinic_id: String,
    pub uploaded_by_name: Option<String>,
    pub category: String,
    pub title: String,
    pub file_name: Option<String>,
    pub mime_type: Option<String>,
    pub url: String,
    pub size_bytes: Option<i32>,
    pub preview_url: Option<String>,
    pub thumbnail_url: Option<String>,
    pub virus_scan_status: String,
    /// Whether the person asking may open it; the download decides by the same rule.
    pub can_open: bool,
    pub retention_until: Option<String>,
    pub retention_until_iso: Option<String>,
    pub source_type: Option<String>,
    pub source_id: Option<String>,
    pub notes: Option<String>,
    pub created_at: String,
    pub created_at_iso: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PatientFilesWorkspace {
    pub source: &'static str,
    pub can_mutate: bool,
    pub message: Option<String>,
    pub files: Vec<PatientFileSummary>,
}

pub async fn patient_files_workspace(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<PatientScopeQuery>,
) -> Result<Json<PatientFilesWorkspace>, ApiError> {
    if !PATIENT_FILES_WORKSPACE_VIEWS
        .iter()
        .any(|&view| auth.can_access_view(view))
    {
        return Err(ApiError::Forbidden);
    }

    let org_id = &auth.session.organization_id;
    let user_id = &auth.session.user_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let patient_id = non_empty(query.patient_id.as_deref());
    let now = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now);
    let db = state.pool.get().await?;

    let file_rows = if auth.session.role == AppRole::Patient {
        db.query(
            r#"SELECT
                pf."id",
                pf."patientId",
                p."fullName",
                pf."clinicId",
                u."fullName",
                pf."category",
                pf."title",
                pf."fileName",
                pf."mimeType",
                pf."url",
                pf."sizeBytes",
                pf."previewUrl",
                pf."thumbnailUrl",
                pf."virusScanStatus",
                pf."retentionUntil",
                pf."sourceType",
                pf."sourceId",
                pf."notes",
                pf."createdAt"
               FROM "PatientFile" pf
               JOIN "Patient" p ON p."id" = pf."patientId"
               LEFT JOIN "User" u ON u."id" = pf."uploadedById"
               WHERE pf."organizationId" = $1
                 AND (pf."retentionUntil" IS NULL OR pf."retentionUntil" > $2)
                 AND ($3::text IS NULL OR pf."patientId" = $3)
                 AND p."organizationId" = $1
                 AND p."portalUserId" = $4
               ORDER BY pf."createdAt" DESC
               LIMIT 200"#,
            &[org_id, &now_p, &patient_id, user_id],
        )
        .await?
    } else if has_any_role(auth.session.role_context(), APPOINTMENT_ACCESS_ROLES) {
        let window_from = to_utc_primitive(now - Duration::days(30));
        let window_to = to_utc_primitive(now + Duration::days(7));
        db.query(
            r#"SELECT
                pf."id",
                pf."patientId",
                p."fullName",
                pf."clinicId",
                u."fullName",
                pf."category",
                pf."title",
                pf."fileName",
                pf."mimeType",
                pf."url",
                pf."sizeBytes",
                pf."previewUrl",
                pf."thumbnailUrl",
                pf."virusScanStatus",
                pf."retentionUntil",
                pf."sourceType",
                pf."sourceId",
                pf."notes",
                pf."createdAt"
               FROM "PatientFile" pf
               JOIN "Patient" p ON p."id" = pf."patientId"
               LEFT JOIN "User" u ON u."id" = pf."uploadedById"
               WHERE pf."organizationId" = $1
                 AND (pf."retentionUntil" IS NULL OR pf."retentionUntil" > $2)
                 AND ($3::text IS NULL OR pf."patientId" = $3)
                 AND p."organizationId" = $1
                 AND (
                     p."clinicId" = ANY($4)
                     OR EXISTS (
                         SELECT 1
                         FROM "Appointment" a
                         WHERE a."patientId" = p."id"
                           AND a."providerId" = $5
                           AND a."startsAt" >= $6
                           AND a."startsAt" <= $7
                           AND a."status" NOT IN (
                               'CANCELLED'::"AppointmentStatus",
                               'NO_SHOW'::"AppointmentStatus"
                           )
                     )
                     OR EXISTS (
                         SELECT 1
                         FROM "TreatmentService" ts
                         WHERE ts."patientId" = p."id"
                           AND ts."createdById" = $5
                     )
                     OR EXISTS (
                         SELECT 1
                         FROM "TreatmentService" ts
                         JOIN "TreatmentServiceProgressEvent" pe
                           ON pe."treatmentServiceId" = ts."id"
                         WHERE ts."patientId" = p."id"
                           AND (
                               pe."consultantId" = $5
                               OR pe."performedById" = $5
                               OR pe."clinicalSupportId" = $5
                               OR pe."assistantPrimaryId" = $5
                               OR pe."assistantSecondaryId" = $5
                           )
                     )
                 )
               ORDER BY pf."createdAt" DESC
               LIMIT 200"#,
            &[
                org_id,
                &now_p,
                &patient_id,
                clinic_ids,
                user_id,
                &window_from,
                &window_to,
            ],
        )
        .await?
    } else {
        db.query(
            r#"SELECT
                pf."id",
                pf."patientId",
                p."fullName",
                pf."clinicId",
                u."fullName",
                pf."category",
                pf."title",
                pf."fileName",
                pf."mimeType",
                pf."url",
                pf."sizeBytes",
                pf."previewUrl",
                pf."thumbnailUrl",
                pf."virusScanStatus",
                pf."retentionUntil",
                pf."sourceType",
                pf."sourceId",
                pf."notes",
                pf."createdAt"
               FROM "PatientFile" pf
               JOIN "Patient" p ON p."id" = pf."patientId"
               LEFT JOIN "User" u ON u."id" = pf."uploadedById"
               WHERE pf."organizationId" = $1
                 AND (pf."retentionUntil" IS NULL OR pf."retentionUntil" > $2)
                 AND ($3::text IS NULL OR pf."patientId" = $3)
                 AND p."organizationId" = $1
                 AND p."clinicId" = ANY($4)
               ORDER BY pf."createdAt" DESC
               LIMIT 200"#,
            &[org_id, &now_p, &patient_id, clinic_ids],
        )
        .await?
    };

    let files: Vec<PatientFileSummary> = file_rows
        .into_iter()
        .map(|row| {
            let retention_until = row
                .get::<_, Option<PrimitiveDateTime>>(14)
                .map(PrimitiveDateTime::assume_utc);
            let created_at = row.get::<_, PrimitiveDateTime>(18).assume_utc();

            let file_name: Option<String> = row.get(7);
            let mime_type: Option<String> = row.get(8);
            let virus_scan_status: String = row.get(13);

            PatientFileSummary {
                id: row.get(0),
                patient_id: row.get(1),
                patient_name: row.get(2),
                clinic_id: row.get(3),
                uploaded_by_name: row.get(4),
                category: row.get(5),
                title: row.get(6),
                can_open: can_serve_patient_file(
                    &auth,
                    &virus_scan_status,
                    file_name.as_deref(),
                    mime_type.as_deref(),
                ),
                file_name,
                mime_type,
                url: row.get(9),
                size_bytes: row.get(10),
                preview_url: row.get(11),
                thumbnail_url: row.get(12),
                virus_scan_status,
                retention_until: retention_until.map(vietnam_date_short),
                retention_until_iso: retention_until.map(vietnam_date_key),
                source_type: row.get(15),
                source_id: row.get(16),
                notes: row.get(17),
                created_at: vietnam_datetime_short(created_at),
                created_at_iso: iso_utc(created_at),
            }
        })
        .collect();

    let can_mutate = has_any_role(auth.session.role_context(), MUTABLE_FILE_ROLES);

    Ok(Json(PatientFilesWorkspace {
        source: "database",
        can_mutate,
        message: None,
        files,
    }))
}
