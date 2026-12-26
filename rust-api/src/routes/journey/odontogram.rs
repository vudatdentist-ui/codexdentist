use crate::AppState;
use crate::access::find_accessible_patient;
use crate::dates::iso_utc;
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, to_utc_primitive,
    write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::odontogram::{OdontogramData, normalize_odontogram_data};
use crate::permissions::{ActionKey, ViewKey};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use time::OffsetDateTime;
use tokio_postgres::error::SqlState;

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
        .and_then(|chart| serde_json::to_value(chart).ok())
        .ok_or(ApiError::BadRequest("Odontogram contains invalid data."))?;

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
        updated_at: iso_utc(now),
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
    let blank_snapshot = json!(OdontogramData::empty());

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
        updated_at: iso_utc(now),
    }))
}

fn map_unique_to_conflict(err: tokio_postgres::Error) -> ApiError {
    if err.code() == Some(&SqlState::UNIQUE_VIOLATION) {
        ApiError::Conflict("Odontogram was updated elsewhere. Please reload the record.")
    } else {
        ApiError::from(err)
    }
}
