use super::access::{parse_optional_json, verify_job_secret};
use crate::AppState;
use crate::dates::iso_utc;
use crate::db::{
    AuditLogEntry, generate_id, lock_resources_ordered, to_utc_primitive, write_audit_log,
};
use crate::error::ApiResult;
use crate::object_storage::delete_object;
use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::HeaderMap;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::PathBuf;
use time::{Duration, OffsetDateTime, PrimitiveDateTime};

const DEFAULT_GC_RETRY_DELAY_SECONDS: i64 = 60;

const DEFAULT_GC_LEASE_SECONDS: i64 = 60;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatientFileGcRequest {
    pub limit: Option<i64>,
    pub organization_id: Option<String>,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GcPhaseSummary {
    pub claimed: usize,
    pub deleted: usize,
    pub failed: usize,
    pub lost_lease: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PatientFileGcResponse {
    pub claimed: usize,
    pub deleted: usize,
    pub failed: usize,
    pub lost_lease: usize,
    pub purge: GcPhaseSummary,
    pub staged: GcPhaseSummary,
    pub expired: usize,
    pub expired_staged: usize,
}

/// POST /api/v1/jobs/patient-file-gc
pub async fn run_patient_file_gc_job(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<PatientFileGcResponse>> {
    verify_job_secret(&headers)?;

    let req = parse_optional_json::<PatientFileGcRequest>(&body)?;
    let org_filter = req
        .organization_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    let purge_limit = req.limit.unwrap_or(50).clamp(1, 200);
    let stage_limit = req.limit.unwrap_or(25).clamp(1, 100);

    let purge = reconcile_purge_manifests(&state, purge_limit, org_filter.as_deref(), None).await?;
    let (expired, expired_staged) =
        stage_expired_patient_files(&state, stage_limit, org_filter.as_deref()).await?;
    let staged = reconcile_staged_objects(&state, stage_limit, org_filter.as_deref()).await?;

    Ok(Json(PatientFileGcResponse {
        claimed: purge.claimed + staged.claimed,
        deleted: purge.deleted + staged.deleted,
        failed: purge.failed + staged.failed,
        lost_lease: purge.lost_lease + staged.lost_lease,
        purge,
        staged,
        expired,
        expired_staged,
    }))
}

pub(super) async fn reconcile_purge_manifests(
    state: &AppState,
    limit: i64,
    organization_id: Option<&str>,
    ids: Option<&[String]>,
) -> ApiResult<GcPhaseSummary> {
    if let Some(id_list) = ids
        && id_list.is_empty()
    {
        return Ok(GcPhaseSummary::default());
    }

    let lease_token = generate_id("purge-lease:")?;
    let now = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now);
    let lease_until_p = to_utc_primitive(now + Duration::seconds(DEFAULT_GC_LEASE_SECONDS));
    let id_slice: Option<Vec<String>> = ids.map(<[String]>::to_vec);

    let db = state.pool.get().await?;
    let claimed = db
        .query(
            r#"WITH picked AS (
                 SELECT "id"
                 FROM "PatientFilePurgeManifest"
                 WHERE "state" IN ('PENDING', 'PROCESSING')
                   AND "availableAt" <= $1
                   AND ($2::text IS NULL OR "organizationId" = $2)
                   AND ($3::text[] IS NULL OR "id" = ANY($3))
                 ORDER BY "createdAt"
                 FOR UPDATE SKIP LOCKED
                 LIMIT $4
               )
               UPDATE "PatientFilePurgeManifest" AS manifest
               SET "state" = 'PROCESSING',
                   "availableAt" = $5,
                   "lastErrorCode" = $6,
                   "updatedAt" = $1
               FROM picked
               WHERE manifest."id" = picked."id"
               RETURNING manifest."id", manifest."organizationId", manifest."storageProvider",
                         manifest."storageKey", manifest."previewStorageKey",
                         manifest."thumbnailStorageKey""#,
            &[
                &now_p,
                &organization_id,
                &id_slice,
                &limit,
                &lease_until_p,
                &lease_token,
            ],
        )
        .await?;

    drop(db);

    if claimed.is_empty() {
        return Ok(GcPhaseSummary::default());
    }

    let mut deleted = 0usize;
    let mut failed = 0usize;
    let mut lost_lease = 0usize;

    for row in &claimed {
        let manifest_id: String = row.get(0);
        let org_id: String = row.get(1);
        let storage_provider: String = row.get(2);
        let storage_key: String = row.get(3);
        let preview_key: Option<String> = row.get(4);
        let thumbnail_key: Option<String> = row.get(5);

        let delete_res = delete_object_set(
            state.config.patient_file_storage_dir.clone(),
            &storage_provider,
            &storage_key,
            preview_key.as_deref(),
            thumbnail_key.as_deref(),
        )
        .await;

        let mut conn = state.pool.get().await?;
        let tx = conn.transaction().await?;
        let finish_now = to_utc_primitive(OffsetDateTime::now_utc());

        match delete_res {
            Ok(()) => {
                let updated = tx
                    .execute(
                        r#"UPDATE "PatientFilePurgeManifest"
                           SET "state" = 'DELETED',
                               "deletedAt" = $1,
                               "lastErrorCode" = NULL,
                               "updatedAt" = $1
                           WHERE "id" = $2
                             AND "state" = 'PROCESSING'
                             AND "lastErrorCode" = $3
                             AND "availableAt" > $1"#,
                        &[&finish_now, &manifest_id, &lease_token],
                    )
                    .await?;

                if updated == 1 {
                    let org_exists = tx
                        .query_opt(
                            r#"SELECT "id" FROM "Organization" WHERE "id" = $1 LIMIT 1 FOR KEY SHARE"#,
                            &[&org_id],
                        )
                        .await?;
                    if org_exists.is_some() {
                        write_audit_log(
                            &tx,
                            AuditLogEntry {
                                organization_id: &org_id,
                                actor_id: None,
                                action: "patient_file.purge_object_deleted",
                                entity_type: "PatientFilePurgeManifest",
                                entity_id: Some(&manifest_id),
                                ip_address: None,
                                metadata: Some(json!({
                                    "storageProvider": storage_provider,
                                })),
                            },
                        )
                        .await?;
                    }
                    tx.commit().await?;
                    deleted += 1;
                } else {
                    tx.commit().await?;
                    lost_lease += 1;
                }
            }
            Err(error_code) => {
                let retry_at = to_utc_primitive(
                    OffsetDateTime::now_utc() + Duration::seconds(DEFAULT_GC_RETRY_DELAY_SECONDS),
                );
                let retried = tx
                    .execute(
                        r#"UPDATE "PatientFilePurgeManifest"
                           SET "state" = 'PENDING',
                               "availableAt" = $1,
                               "lastErrorCode" = $2,
                               "updatedAt" = $3
                           WHERE "id" = $4
                             AND "state" = 'PROCESSING'
                             AND "lastErrorCode" = $5
                             AND "availableAt" > $3"#,
                        &[
                            &retry_at,
                            &error_code,
                            &finish_now,
                            &manifest_id,
                            &lease_token,
                        ],
                    )
                    .await?;
                tx.commit().await?;
                if retried == 1 {
                    failed += 1;
                } else {
                    lost_lease += 1;
                }
            }
        }
    }

    Ok(GcPhaseSummary {
        claimed: claimed.len(),
        deleted,
        failed,
        lost_lease,
    })
}

async fn stage_expired_patient_files(
    state: &AppState,
    limit: i64,
    organization_id: Option<&str>,
) -> ApiResult<(usize, usize)> {
    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("patient_file_retention_global", "global")]).await?;

    let now_p = to_utc_primitive(OffsetDateTime::now_utc());
    let expired_rows = tx
        .query(
            r#"SELECT
                 file."id",
                 file."organizationId",
                 file."clinicId",
                 file."patientId",
                 file."uploadedById",
                 file."title",
                 file."fileName",
                 file."mimeType",
                 file."sizeBytes",
                 file."storageProvider",
                 file."storageKey",
                 file."sourceType",
                 file."sourceId",
                 file."previewStorageKey",
                 file."thumbnailStorageKey",
                 file."checksumSha256",
                 file."retentionUntil",
                 file."createdAt",
                 stage."id",
                 stage."state",
                 stage."storageProvider",
                 stage."storageKey"
               FROM "PatientFile" AS file
               LEFT JOIN "PatientFileObjectStage" AS stage
                 ON stage."targetPatientFileId" = file."id"
               WHERE file."retentionUntil" IS NOT NULL
                 AND file."retentionUntil" <= $1
                 AND ($2::text IS NULL OR file."organizationId" = $2)
               ORDER BY file."retentionUntil", file."createdAt"
               FOR UPDATE OF file SKIP LOCKED
               LIMIT $3"#,
            &[&now_p, &organization_id, &limit],
        )
        .await?;

    let mut staged_count = 0usize;
    for row in &expired_rows {
        let file_id: String = row.get(0);
        let org_id: String = row.get(1);
        let clinic_id: String = row.get(2);
        let patient_id: String = row.get(3);
        let uploaded_by_id: Option<String> = row.get(4);
        let title: String = row.get(5);
        let file_name: Option<String> = row.get(6);
        let mime_type: Option<String> = row.get(7);
        let size_bytes: Option<i32> = row.get(8);
        let storage_provider: Option<String> = row.get(9);
        let storage_key: Option<String> = row.get(10);
        let source_type: Option<String> = row.get(11);
        let source_id: Option<String> = row.get(12);
        let preview_key: Option<String> = row.get(13);
        let thumbnail_key: Option<String> = row.get(14);
        let checksum_sha256: Option<String> = row.get(15);
        let retention_until: PrimitiveDateTime = row.get(16);
        let created_at: PrimitiveDateTime = row.get(17);
        let stage_id: Option<String> = row.get(18);
        let stage_state: Option<String> = row.get(19);
        let stage_provider: Option<String> = row.get(20);
        let stage_key: Option<String> = row.get(21);

        let mut staged_for_object_gc = false;
        let is_object_backed = source_type.as_deref() != Some("EXTERNAL_URL")
            && (matches!(storage_provider.as_deref(), Some("local" | "r2"))
                || storage_key.is_some()
                || source_id.is_some());

        if stage_id.is_none() && is_object_backed {
            let resolved_provider = storage_provider
                .as_deref()
                .filter(|p| matches!(*p, "local" | "r2"))
                .or(match source_type.as_deref() {
                    Some("LOCAL_UPLOAD") => Some("local"),
                    Some("R2_UPLOAD") => Some("r2"),
                    _ => None,
                });
            let resolved_key = storage_key.as_deref().or(source_id.as_deref());
            if let (Some(prov), Some(key)) = (resolved_provider, resolved_key) {
                let new_stage_id = generate_id("pfstg_")?;
                let eff_name = file_name.as_deref().unwrap_or(&title);
                let eff_mime = mime_type.as_deref().unwrap_or("application/octet-stream");
                let eff_size = size_bytes.unwrap_or(0).max(0);
                let reason = "patient-file-retention-expired";
                tx.execute(
                    r#"INSERT INTO "PatientFileObjectStage"
                        ("id", "organizationId", "clinicId", "patientId", "uploadedById",
                         "targetPatientFileId", "fileName", "mimeType", "sizeBytes",
                         "storageProvider", "storageKey", "previewStorageKey",
                         "thumbnailStorageKey", "checksumSha256", "state", "storedAt",
                         "gcAfter", "lastErrorCode", "createdAt", "updatedAt")
                       VALUES (
                         $1, $2, $3, $4, $5,
                         $6, $7, $8, $9,
                         $10, $11, $12,
                         $13, $14, 'GC_PENDING', $15,
                         $16, $17, $16, $16
                       )"#,
                    &[
                        &new_stage_id,
                        &org_id,
                        &clinic_id,
                        &patient_id,
                        &uploaded_by_id,
                        &file_id,
                        &eff_name,
                        &eff_mime,
                        &eff_size,
                        &prov,
                        &key,
                        &preview_key,
                        &thumbnail_key,
                        &checksum_sha256,
                        &created_at,
                        &now_p,
                        &reason,
                    ],
                )
                .await?;
                staged_count += 1;
                staged_for_object_gc = true;
            }
        } else if let Some(ref existing_stage_id) = stage_id
            && stage_state.as_deref() != Some("DELETED")
            && matches!(stage_provider.as_deref(), Some("local" | "r2"))
            && stage_key.is_some()
        {
            let reason = "patient-file-retention-expired";
            tx.execute(
                r#"UPDATE "PatientFileObjectStage"
                   SET "state" = 'GC_PENDING',
                       "gcAfter" = $1,
                       "lastErrorCode" = $2,
                       "updatedAt" = $1
                   WHERE "id" = $3
                     AND "state" <> 'DELETED'"#,
                &[&now_p, &reason, existing_stage_id],
            )
            .await?;
            staged_count += 1;
            staged_for_object_gc = true;
        }

        tx.execute(
            r#"DELETE FROM "PatientFile" WHERE "id" = $1 AND "organizationId" = $2"#,
            &[&file_id, &org_id],
        )
        .await?;

        let retention_iso = iso_utc(retention_until.assume_utc());
        write_audit_log(
            &tx,
            AuditLogEntry {
                organization_id: &org_id,
                actor_id: None,
                action: "patient_file.expired_deleted",
                entity_type: "PatientFile",
                entity_id: Some(&file_id),
                ip_address: None,
                metadata: Some(json!({
                    "clinicId": clinic_id,
                    "patientId": patient_id,
                    "storageProvider": storage_provider,
                    "stagedForObjectGc": staged_for_object_gc,
                    "retentionUntil": retention_iso,
                })),
            },
        )
        .await?;
    }

    tx.commit().await?;
    Ok((expired_rows.len(), staged_count))
}

async fn reconcile_staged_objects(
    state: &AppState,
    limit: i64,
    organization_id: Option<&str>,
) -> ApiResult<GcPhaseSummary> {
    let lease_token = generate_id("gc-lease:")?;
    let now = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now);
    let lease_until_p = to_utc_primitive(now + Duration::seconds(DEFAULT_GC_LEASE_SECONDS));

    let db = state.pool.get().await?;
    let claimed = db
        .query(
            r#"WITH picked AS (
                 SELECT "id"
                 FROM "PatientFileObjectStage"
                 WHERE "state" IN ('STAGED', 'GC_PENDING')
                   AND "gcAfter" <= $1
                   AND ($2::text IS NULL OR "organizationId" = $2)
                 ORDER BY "createdAt"
                 FOR UPDATE SKIP LOCKED
                 LIMIT $3
               )
               UPDATE "PatientFileObjectStage" AS stage
               SET "state" = 'GC_PENDING',
                   "gcAfter" = $4,
                   "lastErrorCode" = $5,
                   "updatedAt" = $1
               FROM picked
               WHERE stage."id" = picked."id"
                 AND stage."state" <> 'COMMITTED'
               RETURNING stage."id", stage."organizationId", stage."patientId",
                         stage."targetPatientFileId", stage."storageProvider",
                         stage."storageKey", stage."previewStorageKey",
                         stage."thumbnailStorageKey""#,
            &[
                &now_p,
                &organization_id,
                &limit,
                &lease_until_p,
                &lease_token,
            ],
        )
        .await?;

    drop(db);

    if claimed.is_empty() {
        return Ok(GcPhaseSummary::default());
    }

    let mut deleted = 0usize;
    let mut failed = 0usize;
    let mut lost_lease = 0usize;

    for row in &claimed {
        let stage_id: String = row.get(0);
        let org_id: String = row.get(1);
        let patient_id: String = row.get(2);
        let target_file_id: String = row.get(3);
        let storage_provider: String = row.get(4);
        let storage_key: String = row.get(5);
        let preview_key: Option<String> = row.get(6);
        let thumbnail_key: Option<String> = row.get(7);

        let delete_res = delete_object_set(
            state.config.patient_file_storage_dir.clone(),
            &storage_provider,
            &storage_key,
            preview_key.as_deref(),
            thumbnail_key.as_deref(),
        )
        .await;

        let mut conn = state.pool.get().await?;
        let tx = conn.transaction().await?;
        let finish_now = to_utc_primitive(OffsetDateTime::now_utc());

        match delete_res {
            Ok(()) => {
                let updated = tx
                    .execute(
                        r#"UPDATE "PatientFileObjectStage"
                           SET "state" = 'DELETED',
                               "deletedAt" = $1,
                               "lastErrorCode" = NULL,
                               "updatedAt" = $1
                           WHERE "id" = $2
                             AND "state" = 'GC_PENDING'
                             AND "lastErrorCode" = $3
                             AND "gcAfter" > $1"#,
                        &[&finish_now, &stage_id, &lease_token],
                    )
                    .await?;
                if updated == 1 {
                    write_audit_log(
                        &tx,
                        AuditLogEntry {
                            organization_id: &org_id,
                            actor_id: None,
                            action: "patient_file.stage_deleted",
                            entity_type: "PatientFileObjectStage",
                            entity_id: Some(&stage_id),
                            ip_address: None,
                            metadata: Some(json!({
                                "patientId": patient_id,
                                "targetPatientFileId": target_file_id,
                                "errorCode": serde_json::Value::Null,
                            })),
                        },
                    )
                    .await?;
                    tx.commit().await?;
                    deleted += 1;
                } else {
                    tx.commit().await?;
                    lost_lease += 1;
                }
            }
            Err(error_code) => {
                let retry_at = to_utc_primitive(
                    OffsetDateTime::now_utc() + Duration::seconds(DEFAULT_GC_RETRY_DELAY_SECONDS),
                );
                let retried = tx
                    .execute(
                        r#"UPDATE "PatientFileObjectStage"
                           SET "gcAfter" = $1,
                               "lastErrorCode" = $2,
                               "updatedAt" = $3
                           WHERE "id" = $4
                             AND "state" = 'GC_PENDING'
                             AND "lastErrorCode" = $5
                             AND "gcAfter" > $3"#,
                        &[&retry_at, &error_code, &finish_now, &stage_id, &lease_token],
                    )
                    .await?;
                if retried == 1 {
                    write_audit_log(
                        &tx,
                        AuditLogEntry {
                            organization_id: &org_id,
                            actor_id: None,
                            action: "patient_file.stage_gc_retry",
                            entity_type: "PatientFileObjectStage",
                            entity_id: Some(&stage_id),
                            ip_address: None,
                            metadata: Some(json!({
                                "patientId": patient_id,
                                "targetPatientFileId": target_file_id,
                                "errorCode": error_code,
                            })),
                        },
                    )
                    .await?;
                    tx.commit().await?;
                    failed += 1;
                } else {
                    tx.commit().await?;
                    lost_lease += 1;
                }
            }
        }
    }

    Ok(GcPhaseSummary {
        claimed: claimed.len(),
        deleted,
        failed,
        lost_lease,
    })
}

async fn delete_object_set(
    storage_dir: Option<PathBuf>,
    storage_provider: &str,
    storage_key: &str,
    preview_key: Option<&str>,
    thumbnail_key: Option<&str>,
) -> Result<(), &'static str> {
    for key in [Some(storage_key), preview_key, thumbnail_key]
        .into_iter()
        .flatten()
        .filter(|key| !key.is_empty())
    {
        delete_object(storage_provider, storage_dir.clone(), key.to_owned()).await?;
    }
    Ok(())
}
