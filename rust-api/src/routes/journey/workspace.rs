use crate::AppState;
use crate::access::PatientScopeQuery;
use crate::dates::{iso_utc, vietnam_datetime_short};
use crate::db::to_utc_primitive;
use crate::error::{ApiError, ApiResult};
use crate::input::non_empty;
use crate::odontogram::{OdontogramData, normalize_odontogram_data};
use crate::permissions::{AppRole, ViewKey, has_any_role};
use crate::routes::clinical::patient_scope::query_with_access;
use crate::routes::files::download::can_serve_patient_file;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::{Query, State};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use time::{OffsetDateTime, PrimitiveDateTime};

const JOURNEY_WORKSPACE_VIEWS: &[ViewKey] =
    &[ViewKey::Journey, ViewKey::Clinical, ViewKey::Treatment];

const MUTABLE_JOURNEY_ROLES: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::Dentist,
    AppRole::Hygienist,
    AppRole::FrontDesk,
];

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
    /// Whether the person asking may open it; the download decides by the same rule.
    pub can_open: bool,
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
    let patient_id = non_empty(query.patient_id.as_deref());
    let db = state.pool.get().await?;
    let scope = Scope {
        db: &db,
        auth: &auth,
        now,
        patient_id,
    };
    let states = load_states(&scope).await?;
    let odontograms = load_odontograms(&scope).await?;
    let comments = load_comments(&scope).await?;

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

/// Who is asking, for which patient, and as of when.
struct Scope<'a> {
    db: &'a deadpool_postgres::Client,
    auth: &'a AuthContext,
    now: OffsetDateTime,
    patient_id: Option<&'a str>,
}

async fn load_states(scope: &Scope<'_>) -> ApiResult<Vec<PatientJourneyStateSummary>> {
    let Scope {
        db,
        auth,
        now,
        patient_id,
    } = *scope;
    let state_rows = query_with_access(
        db,
        auth,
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

    Ok(state_rows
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
                updated_at: vietnam_datetime_short(updated_at),
                updated_by_name: row.get(7),
            }
        })
        .collect())
}

async fn load_odontograms(scope: &Scope<'_>) -> ApiResult<Vec<PatientOdontogramSummary>> {
    let Scope {
        db,
        auth,
        now,
        patient_id,
    } = *scope;
    let odontogram_rows = query_with_access(
        db,
        auth,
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

    Ok(odontogram_rows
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
                    updated_at: vietnam_datetime_short(updated_at),
                    updated_at_iso: iso_utc(updated_at),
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
                        updated_at: vietnam_datetime_short(initial_updated_at),
                        updated_at_iso: iso_utc(initial_updated_at),
                    },
                    expected: expected_stage,
                    current: PatientOdontogramStageSummary {
                        snapshot: current_snapshot,
                        revision: row.get(8),
                        updated_at: vietnam_datetime_short(current_updated_at),
                        updated_at_iso: iso_utc(current_updated_at),
                    },
                },
                updated_by_name: row.get(12),
            })
        })
        .collect())
}

async fn load_comments(scope: &Scope<'_>) -> ApiResult<Vec<JourneyCommentSummary>> {
    let Scope {
        db,
        auth,
        now,
        patient_id,
    } = *scope;
    let comment_rows = query_with_access(
        db,
        auth,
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
                    jca."patientFileId",
                    pf."virusScanStatus",
                    pf."fileName",
                    pf."mimeType",
                    COALESCE(pf."retentionUntil" <= $2, false)
                   FROM "JourneyCommentAttachment" jca
                   LEFT JOIN "PatientFile" pf ON pf."id" = jca."patientFileId"
                   WHERE jca."commentId" = ANY($1)
                   ORDER BY jca."commentId" ASC, jca."sortOrder" ASC"#,
                &[&comment_ids, &to_utc_primitive(now)],
            )
            .await?;

        for row in attachment_rows {
            let comment_id: String = row.get(1);
            let scan_status: Option<String> = row.get(10);
            let expired: bool = row.get(13);
            let can_open = !expired
                && scan_status.is_none_or(|status| {
                    can_serve_patient_file(auth, &status, row.get(11), row.get(12))
                });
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
                can_open,
            };
            attachments_by_comment
                .entry(comment_id)
                .or_default()
                .push(attachment);
        }
    }

    Ok(raw_comments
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
                    can_open: true,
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
                created_at: vietnam_datetime_short(comment.created_at),
                created_at_iso: iso_utc(comment.created_at),
            }
        })
        .collect())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::routes::clinical::workspace::ClinicalWorkspace;
    use crate::routes::treatment::workspace::TreatmentWorkspace;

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

        let empty_snap = OdontogramData::empty();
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
