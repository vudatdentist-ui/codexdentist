use crate::AppState;
use crate::db::{
    AuditLogEntry, generate_id, lock_resources_ordered, to_utc_primitive, write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::permissions::ViewKey;
use crate::routes::forms_files_actions::{
    delete_private_local_file, encode_rfc5987, read_private_local_file,
};
use crate::routes::reports_ws::{ReportsQuery, reports_workspace};
use crate::session::AuthContext;
use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::{Path, Query, State};
use axum::http::header::{
    AUTHORIZATION, CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_TYPE, HeaderName,
    HeaderValue, X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use subtle::ConstantTimeEq;
use time::format_description::well_known::Rfc3339;
use time::macros::offset;
use time::{Duration, OffsetDateTime, PrimitiveDateTime, UtcOffset};

const DEFAULT_GC_RETRY_DELAY_SECONDS: i64 = 60;
const DEFAULT_GC_LEASE_SECONDS: i64 = 60;

// Dynamic FK-dependency-aware organization purge matching `src/lib/organization-purge.ts`.
const ORGANIZATION_PURGE_DO_SQL: &str = r#"
DO $purge$
DECLARE
  target_org_id text;
  relation_record record;
  fk_record record;
  organization_guard text;
  deleted_count integer;
  pending_count integer;
  made_progress boolean;
  remaining_summary text;
BEGIN
  SELECT "organizationId" INTO target_org_id FROM "_organization_purge_target" LIMIT 1;

  LOOP
    FOR relation_record IN
      SELECT DISTINCT cls.oid AS table_oid, ns.nspname AS schema_name, cls.relname AS table_name
      FROM pg_class cls
      JOIN pg_namespace ns ON ns.oid = cls.relnamespace
      JOIN pg_attribute attr ON attr.attrelid = cls.oid
      WHERE ns.nspname = 'public'
        AND cls.relkind = 'r'
        AND cls.relname <> 'PatientFilePurgeManifest'
        AND attr.attname = 'organizationId'
        AND NOT attr.attisdropped
    LOOP
      EXECUTE format(
        'INSERT INTO "_organization_purge_rows" (table_oid, table_name, row_tid, depth)
         SELECT %s, %L, ctid, 1 FROM %I.%I WHERE "organizationId" = $1
         ON CONFLICT DO NOTHING',
        relation_record.table_oid,
        relation_record.table_name,
        relation_record.schema_name,
        relation_record.table_name
      ) USING target_org_id;
    END LOOP;

    LOOP
      deleted_count := 0;

      FOR fk_record IN
        SELECT
          constraint_row.conrelid AS child_oid,
          child_ns.nspname AS child_schema,
          child_cls.relname AS child_table,
          constraint_row.confrelid AS parent_oid,
          parent_ns.nspname AS parent_schema,
          parent_cls.relname AS parent_table,
          string_agg(
            format(
              'child.%I IS NOT DISTINCT FROM parent.%I',
              child_attr.attname,
              parent_attr.attname
            ),
            ' AND ' ORDER BY key_position.ordinality
          ) AS join_condition
        FROM pg_constraint constraint_row
        JOIN pg_class child_cls ON child_cls.oid = constraint_row.conrelid
        JOIN pg_namespace child_ns ON child_ns.oid = child_cls.relnamespace
        JOIN pg_class parent_cls ON parent_cls.oid = constraint_row.confrelid
        JOIN pg_namespace parent_ns ON parent_ns.oid = parent_cls.relnamespace
        JOIN LATERAL unnest(constraint_row.conkey) WITH ORDINALITY AS key_position(attnum, ordinality)
          ON true
        JOIN pg_attribute child_attr
          ON child_attr.attrelid = constraint_row.conrelid
         AND child_attr.attnum = key_position.attnum
        JOIN pg_attribute parent_attr
          ON parent_attr.attrelid = constraint_row.confrelid
         AND parent_attr.attnum = constraint_row.confkey[key_position.ordinality]
        WHERE constraint_row.contype = 'f'
          AND child_ns.nspname = 'public'
          AND parent_ns.nspname = 'public'
        GROUP BY
          constraint_row.conrelid,
          child_ns.nspname,
          child_cls.relname,
          constraint_row.confrelid,
          parent_ns.nspname,
          parent_cls.relname
      LOOP
        SELECT CASE
          WHEN EXISTS (
            SELECT 1 FROM pg_attribute
            WHERE attrelid = fk_record.child_oid
              AND attname = 'organizationId'
              AND NOT attisdropped
          ) THEN format(' AND child."organizationId" = %L', target_org_id)
          ELSE ''
        END INTO organization_guard;
        EXECUTE format(
          'INSERT INTO "_organization_purge_rows" (table_oid, table_name, row_tid, depth)
           SELECT %s, %L, child.ctid, parent_marker.depth + 1
           FROM %I.%I child
           JOIN %I.%I parent ON %s
           %s
           JOIN "_organization_purge_rows" parent_marker
             ON parent_marker.table_oid = %s
            AND parent_marker.row_tid = parent.ctid
           ON CONFLICT DO NOTHING',
          fk_record.child_oid,
          fk_record.child_table,
          fk_record.child_schema,
          fk_record.child_table,
          fk_record.parent_schema,
          fk_record.parent_table,
          fk_record.join_condition,
          organization_guard,
          fk_record.parent_oid
        );
        GET DIAGNOSTICS pending_count = ROW_COUNT;
        deleted_count := deleted_count + pending_count;
      END LOOP;

      EXIT WHEN deleted_count = 0;
    END LOOP;

    SELECT count(*) INTO pending_count FROM "_organization_purge_rows";
    EXIT WHEN pending_count = 0;
    made_progress := false;

    FOR relation_record IN
      SELECT table_oid, table_name, max(depth) AS max_depth
      FROM "_organization_purge_rows"
      GROUP BY table_oid, table_name
      ORDER BY max(depth) DESC, table_name
    LOOP
      BEGIN
        EXECUTE format(
          'WITH deleted AS (
             DELETE FROM %s target
             USING "_organization_purge_rows" marker
             WHERE marker.table_oid = %s
               AND target.ctid = marker.row_tid
             RETURNING 1
           )
           SELECT count(*) FROM deleted',
          relation_record.table_oid::regclass,
          relation_record.table_oid
        ) INTO deleted_count;

        DELETE FROM "_organization_purge_rows"
        WHERE table_oid = relation_record.table_oid;
        made_progress := true;
      EXCEPTION WHEN foreign_key_violation OR check_violation THEN
        NULL;
      END;
    END LOOP;

    IF NOT made_progress THEN
      SELECT string_agg(summary.table_name || ':' || summary.row_count, ', ' ORDER BY summary.table_name)
      INTO remaining_summary
      FROM (
        SELECT table_name, count(*)::text AS row_count
        FROM "_organization_purge_rows"
        GROUP BY table_name
      ) summary;

      RAISE EXCEPTION
        'Unable to purge organization % because dependent rows remain: %',
        target_org_id,
        remaining_summary;
    END IF;
  END LOOP;
END
$purge$;
"#;

// ============================================================================
// Request & Response Types
// ============================================================================

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DemoCleanupRequest {
    pub limit: Option<i64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DemoCleanupResponse {
    pub deleted_count: usize,
    pub deleted_organization_ids: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationsJobRequest {
    #[serde(default)]
    pub reminders_only: bool,
    pub limit: Option<i64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationDeliveryResult {
    pub id: String,
    pub channel: String,
    pub recipient: String,
    pub status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationsJobResponse {
    pub mode: String,
    pub processed: usize,
    pub generated: usize,
    pub sent: usize,
    pub failed: usize,
    pub skipped: usize,
    pub results: Vec<NotificationDeliveryResult>,
}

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

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecallsJobRequest {
    pub organization_id: Option<String>,
    pub clinic_ids: Option<Vec<String>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecallOrgResult {
    pub organization_id: String,
    pub clinic_ids: Vec<String>,
    pub created_count: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecallsJobResponse {
    pub processed_organizations: usize,
    pub created_count: usize,
    pub results: Vec<RecallOrgResult>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BinaryVariantQuery {
    pub variant: Option<String>,
}

// ============================================================================
// Constant-Time Job Secret Authentication (Fail Closed)
// ============================================================================

pub fn verify_job_secret(headers: &HeaderMap) -> ApiResult<()> {
    let configured = std::env::var("JOB_SECRET").ok();
    verify_job_secret_headers(headers, configured.as_deref())
}

pub fn verify_job_secret_headers(
    headers: &HeaderMap,
    configured_secret: Option<&str>,
) -> ApiResult<()> {
    let expected = configured_secret
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or(ApiError::Unauthorized)?;

    let bearer = headers
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|raw| {
            let trimmed = raw.trim();
            if trimmed.len() > 7 && trimmed[..7].eq_ignore_ascii_case("bearer ") {
                let token = trimmed[7..].trim();
                if token.is_empty() { None } else { Some(token) }
            } else {
                None
            }
        });

    let header_token = headers
        .get(HeaderName::from_static("x-job-secret"))
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let provided = bearer.or(header_token).ok_or(ApiError::Unauthorized)?;

    if !constant_time_secret_eq(provided, expected) {
        return Err(ApiError::Unauthorized);
    }

    Ok(())
}

fn constant_time_secret_eq(provided: &str, expected: &str) -> bool {
    let provided_digest = Sha256::digest(provided.as_bytes());
    let expected_digest = Sha256::digest(expected.as_bytes());
    let digest_match = provided_digest.ct_eq(&expected_digest);
    let raw_match = provided.as_bytes().ct_eq(expected.as_bytes());
    bool::from(digest_match & raw_match)
}

// ============================================================================
// Background Job Handlers (/api/v1/jobs/*)
// ============================================================================

/// POST /api/v1/jobs/demo-cleanup
pub async fn run_demo_cleanup_job(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<DemoCleanupResponse>> {
    verify_job_secret(&headers)?;

    let req = parse_optional_json::<DemoCleanupRequest>(&body)?;
    let limit = req.limit.unwrap_or(20).clamp(1, 100);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let db = state.pool.get().await?;
    let expired_rows = db
        .query(
            r#"SELECT "id"
               FROM "Organization"
               WHERE "isDemo" = true
                 AND "demoExpiresAt" IS NOT NULL
                 AND "demoExpiresAt" <= $1
               ORDER BY "demoExpiresAt" ASC
               LIMIT $2"#,
            &[&now_p, &limit],
        )
        .await?;

    drop(db);

    let mut deleted_organization_ids = Vec::with_capacity(expired_rows.len());
    for row in expired_rows {
        let org_id: String = row.get(0);
        let manifest_ids = purge_organization_in_tx(&state, &org_id).await?;
        if !manifest_ids.is_empty() {
            let _ = reconcile_purge_manifests(
                &state,
                manifest_ids.len() as i64,
                Some(&org_id),
                Some(&manifest_ids),
            )
            .await?;
        }
        deleted_organization_ids.push(org_id);
    }

    Ok(Json(DemoCleanupResponse {
        deleted_count: deleted_organization_ids.len(),
        deleted_organization_ids,
    }))
}

struct PendingPurgeObject {
    organization_id: String,
    storage_provider: String,
    storage_key: String,
    preview_storage_key: Option<String>,
    thumbnail_storage_key: Option<String>,
    available_at: PrimitiveDateTime,
}

async fn purge_organization_in_tx(state: &AppState, org_id: &str) -> ApiResult<Vec<String>> {
    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    lock_resources_ordered(
        &tx,
        &[
            ("patient_file_retention_global", "global"),
            ("patient_file_organization", org_id),
        ],
    )
    .await?;

    let mut objects: Vec<PendingPurgeObject> = Vec::new();

    let pf_rows = tx
        .query(
            r#"SELECT "storageProvider", "storageKey", "sourceType", "sourceId",
                      "previewStorageKey", "thumbnailStorageKey"
               FROM "PatientFile"
               WHERE "organizationId" = $1"#,
            &[&org_id],
        )
        .await?;
    for row in pf_rows {
        let source_type: Option<String> = row.get(2);
        if source_type.as_deref() == Some("EXTERNAL_URL") {
            continue;
        }
        let provider_raw: Option<String> = row.get(0);
        let provider = provider_raw.or_else(|| match source_type.as_deref() {
            Some("R2_UPLOAD") => Some("r2".to_owned()),
            Some("LOCAL_UPLOAD") => Some("local".to_owned()),
            _ => None,
        });
        let storage_key: Option<String> = row.get::<_, Option<String>>(1).or_else(|| row.get(3));
        if let (Some(prov), Some(key)) = (provider, storage_key)
            && matches!(prov.as_str(), "local" | "r2")
        {
            objects.push(PendingPurgeObject {
                organization_id: org_id.to_owned(),
                storage_provider: prov,
                storage_key: key,
                preview_storage_key: row.get(4),
                thumbnail_storage_key: row.get(5),
                available_at: now_p,
            });
        }
    }

    let stage_rows = tx
        .query(
            r#"SELECT "storageProvider", "storageKey", "previewStorageKey",
                      "thumbnailStorageKey", "state", "gcAfter"
               FROM "PatientFileObjectStage"
               WHERE "organizationId" = $1
                 AND "state" <> 'DELETED'"#,
            &[&org_id],
        )
        .await?;
    for row in stage_rows {
        let prov: String = row.get(0);
        let key: String = row.get(1);
        let state_str: String = row.get(4);
        let gc_after: PrimitiveDateTime = row.get(5);
        if matches!(prov.as_str(), "local" | "r2") {
            objects.push(PendingPurgeObject {
                organization_id: org_id.to_owned(),
                storage_provider: prov,
                storage_key: key,
                preview_storage_key: row.get(2),
                thumbnail_storage_key: row.get(3),
                available_at: if state_str == "STAGED" {
                    gc_after
                } else {
                    now_p
                },
            });
        }
    }

    let avatar_rows = tx
        .query(
            r#"SELECT "avatarStorageProvider", "avatarStorageKey", "avatarThumbnailStorageKey"
               FROM "StaffProfile"
               WHERE "organizationId" = $1
                 AND "avatarStorageProvider" IN ('local', 'r2')
                 AND "avatarStorageKey" IS NOT NULL"#,
            &[&org_id],
        )
        .await?;
    for row in avatar_rows {
        if let (Some(prov), Some(key)) = (
            row.get::<_, Option<String>>(0),
            row.get::<_, Option<String>>(1),
        ) {
            objects.push(PendingPurgeObject {
                organization_id: org_id.to_owned(),
                storage_provider: prov,
                storage_key: key,
                preview_storage_key: None,
                thumbnail_storage_key: row.get(2),
                available_at: now_p,
            });
        }
    }

    let asset_rows = tx
        .query(
            r#"SELECT "storageProvider", "storageKey", "previewStorageKey", "thumbnailStorageKey"
               FROM "LearningAsset"
               WHERE "organizationId" = $1
                 AND "storageProvider" IN ('local', 'r2')
                 AND "storageKey" IS NOT NULL"#,
            &[&org_id],
        )
        .await?;
    for row in asset_rows {
        if let (Some(prov), Some(key)) = (
            row.get::<_, Option<String>>(0),
            row.get::<_, Option<String>>(1),
        ) {
            objects.push(PendingPurgeObject {
                organization_id: org_id.to_owned(),
                storage_provider: prov,
                storage_key: key,
                preview_storage_key: row.get(2),
                thumbnail_storage_key: row.get(3),
                available_at: now_p,
            });
        }
    }

    let acct_rows = tx
        .query(
            r#"SELECT "attachmentStorageProvider", "attachmentStorageKey", "attachmentThumbnailStorageKey"
               FROM "AccountingEntry"
               WHERE "organizationId" = $1
                 AND "attachmentStorageProvider" IN ('local', 'r2')
                 AND "attachmentStorageKey" IS NOT NULL"#,
            &[&org_id],
        )
        .await?;
    for row in acct_rows {
        if let (Some(prov), Some(key)) = (
            row.get::<_, Option<String>>(0),
            row.get::<_, Option<String>>(1),
        ) {
            objects.push(PendingPurgeObject {
                organization_id: org_id.to_owned(),
                storage_provider: prov,
                storage_key: key,
                preview_storage_key: None,
                thumbnail_storage_key: row.get(2),
                available_at: now_p,
            });
        }
    }

    // Deduplicate storage objects before inserting durable purge manifests.
    let mut unique_objects: BTreeMap<String, PendingPurgeObject> = BTreeMap::new();
    for obj in objects {
        let dedupe_key = format!(
            "{}\0{}\0{}\0{}\0{}",
            obj.organization_id,
            obj.storage_provider,
            obj.storage_key,
            obj.preview_storage_key.as_deref().unwrap_or(""),
            obj.thumbnail_storage_key.as_deref().unwrap_or(""),
        );
        unique_objects.insert(dedupe_key, obj);
    }

    let mut manifest_ids = Vec::with_capacity(unique_objects.len());
    for obj in unique_objects.into_values() {
        let manifest_id = generate_id("pmnf_")?;
        tx.execute(
            r#"INSERT INTO "PatientFilePurgeManifest"
                ("id", "organizationId", "storageProvider", "storageKey",
                 "previewStorageKey", "thumbnailStorageKey", "state",
                 "availableAt", "createdAt", "updatedAt")
               VALUES ($1, $2, $3, $4, $5, $6, 'PENDING', $7, $8, $8)"#,
            &[
                &manifest_id,
                &obj.organization_id,
                &obj.storage_provider,
                &obj.storage_key,
                &obj.preview_storage_key,
                &obj.thumbnail_storage_key,
                &obj.available_at,
                &now_p,
            ],
        )
        .await?;
        manifest_ids.push(manifest_id);
    }

    tx.batch_execute(
        r#"
        CREATE TEMP TABLE "_organization_purge_target" (
          "organizationId" text NOT NULL
        ) ON COMMIT DROP;
        CREATE TEMP TABLE "_organization_purge_rows" (
          table_oid oid NOT NULL,
          table_name text NOT NULL,
          row_tid tid NOT NULL,
          depth integer NOT NULL,
          PRIMARY KEY (table_oid, row_tid)
        ) ON COMMIT DROP;
        "#,
    )
    .await?;

    tx.execute(
        r#"INSERT INTO "_organization_purge_target" ("organizationId") VALUES ($1)"#,
        &[&org_id],
    )
    .await?;

    tx.execute(
        r#"INSERT INTO "_organization_purge_rows" (table_oid, table_name, row_tid, depth)
           SELECT 'public."Organization"'::regclass::oid, 'Organization', ctid, 0
           FROM "Organization"
           WHERE "id" = $1"#,
        &[&org_id],
    )
    .await?;

    tx.batch_execute(ORGANIZATION_PURGE_DO_SQL).await?;
    tx.commit().await?;

    Ok(manifest_ids)
}

/// POST /api/v1/jobs/notifications
pub async fn run_notifications_job(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<NotificationsJobResponse>> {
    verify_job_secret(&headers)?;

    let req = parse_optional_json::<NotificationsJobRequest>(&body)?;
    let max_batch = notification_batch_limit();
    let limit = req
        .limit
        .map(|l| l.clamp(1, max_batch))
        .unwrap_or(max_batch);
    let mode = notification_delivery_mode(state.config.is_production)?;
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let generated = if req.reminders_only && mode == "owned-mail" {
        generate_appointment_reminders(&state, now_p, limit).await?
    } else {
        0
    };

    let db = state.pool.get().await?;
    let due_rows = db
        .query(
            r#"SELECT
                 n."id",
                 n."organizationId",
                 n."channel"::text,
                 n."recipient",
                 n."templateKey",
                 n."subject",
                 n."body",
                 n."createdAt",
                 n."scheduledAt",
                 o."isDemo"
               FROM "Notification" n
               JOIN "Organization" o ON o."id" = n."organizationId"
               WHERE n."status" IN (
                   'DRAFT'::"NotificationStatus",
                   'SCHEDULED'::"NotificationStatus"
                 )
                 AND CASE WHEN $3 THEN
                     n."templateKey"='APPOINTMENT_REMINDER' AND n.channel='EMAIL'
                     AND n.status='SCHEDULED' AND n.metadata->>'source'='confirmed-24h-v1'
                     AND n."scheduledAt" > $1::timestamp - interval '1 hour'
                   ELSE n."templateKey" IS DISTINCT FROM 'APPOINTMENT_REMINDER' END
                 AND (n."scheduledAt" IS NULL OR n."scheduledAt" <= $1)
               ORDER BY n."scheduledAt" ASC NULLS FIRST, n."createdAt" ASC
               LIMIT $2"#,
            &[&now_p, &limit, &req.reminders_only],
        )
        .await?;

    let mut affected_org_ids: Vec<String> = Vec::new();
    let mut seen_orgs: HashSet<String> = HashSet::new();

    if mode == "disabled" {
        let mut results = Vec::with_capacity(due_rows.len());
        for row in due_rows {
            let org_id: String = row.get(1);
            if seen_orgs.insert(org_id.clone()) {
                affected_org_ids.push(org_id);
            }
            results.push(NotificationDeliveryResult {
                id: row.get(0),
                channel: row.get(2),
                recipient: row.get(3),
                status: "skipped",
                reason: Some("Notification delivery is disabled.".to_owned()),
            });
        }
        drop(db);
        write_notification_batch_audits(&state, &affected_org_ids, 0, 0, 0, results.len(), &mode)
            .await?;

        return Ok(Json(NotificationsJobResponse {
            mode,
            processed: 0,
            generated,
            sent: 0,
            failed: 0,
            skipped: results.len(),
            results,
        }));
    }

    let mut results = Vec::with_capacity(due_rows.len());
    let mut sent = 0usize;
    let mut failed = 0usize;
    let mut skipped = 0usize;

    for row in due_rows {
        let id: String = row.get(0);
        let org_id: String = row.get(1);
        let channel: String = row.get(2);
        let recipient: String = row.get(3);
        let template_key: Option<String> = row.get(4);
        let subject: Option<String> = row.get(5);
        let body_text: String = row.get(6);
        let created_at: PrimitiveDateTime = row.get(7);
        let scheduled_at: Option<PrimitiveDateTime> = row.get(8);
        let is_demo: bool = row.get(9);

        if seen_orgs.insert(org_id.clone()) {
            affected_org_ids.push(org_id.clone());
        }

        let claim_now = to_utc_primitive(OffsetDateTime::now_utc());
        let claimed = db
            .execute(
                r#"UPDATE "Notification" n
                   SET "status" = 'PROCESSING'::"NotificationStatus",
                       "updatedAt" = $1
                   WHERE "id" = $2
                     AND "status" IN (
                       'DRAFT'::"NotificationStatus",
                       'SCHEDULED'::"NotificationStatus"
                     )
                     AND ("scheduledAt" IS NULL OR "scheduledAt" <= $1)
                     AND (NOT $3 OR EXISTS (
                        SELECT 1 FROM "Appointment" a
                        JOIN "Patient" p ON p.id=a."patientId"
                        JOIN "Clinic" c ON c.id=a."clinicId" AND c."organizationId"=p."organizationId"
                        JOIN "Organization" o ON o.id=p."organizationId"
                        WHERE a.id=n.metadata->>'appointmentId' AND a.status='CONFIRMED'
                          AND a."clinicId"=n."clinicId" AND p."clinicId"=c.id AND c.active
                          AND p.id=n."patientId" AND p."organizationId"=n."organizationId"
                          AND p.email=n.recipient AND p."reminderEmail"=p.email AND NOT o."isDemo"
                          AND (o."trialEndsAt" IS NULL OR o."trialEndsAt">$1)
                          AND to_char(a."startsAt",'YYYYMMDDHH24MISSMS')=n.metadata->>'occurrence'
                          AND a."startsAt">$1 AND n.channel='EMAIL' AND n.status='SCHEDULED'
                          AND n."templateKey"='APPOINTMENT_REMINDER' AND n.metadata->>'source'='confirmed-24h-v1'
                          AND n.recipient=$4 AND n.body=$5 AND n.subject=$6
                     ))"#,
                &[&claim_now, &id,&req.reminders_only,&recipient,&body_text,&subject],
            )
            .await?;

        if claimed != 1 {
            skipped += 1;
            results.push(NotificationDeliveryResult {
                id,
                channel,
                recipient,
                status: "skipped",
                reason: Some("Notification is not due or has already been claimed.".to_owned()),
            });
            continue;
        }

        if is_demo && channel != "IN_APP" {
            let reason = "External delivery is disabled for demo workspaces.";
            db.execute(
                r#"UPDATE "Notification"
                   SET "status" = 'CANCELLED'::"NotificationStatus",
                       "failedReason" = $1,
                       "updatedAt" = $2
                   WHERE "id" = $3"#,
                &[&reason, &claim_now, &id],
            )
            .await?;
            skipped += 1;
            results.push(NotificationDeliveryResult {
                id,
                channel,
                recipient,
                status: "skipped",
                reason: Some(reason.to_owned()),
            });
            continue;
        }

        if channel == "IN_APP" || mode == "log" {
            let sent_now = to_utc_primitive(OffsetDateTime::now_utc());
            db.execute(
                r#"UPDATE "Notification"
                   SET "status" = 'SENT'::"NotificationStatus",
                       "sentAt" = $1,
                       "failedReason" = NULL,
                       "updatedAt" = $1
                   WHERE "id" = $2"#,
                &[&sent_now, &id],
            )
            .await?;
            sent += 1;
            results.push(NotificationDeliveryResult {
                id,
                channel,
                recipient,
                status: "sent",
                reason: None,
            });
        } else if mode == "owned-mail" && channel == "EMAIL" {
            let expires_at = scheduled_at.unwrap_or(created_at)
                + Duration::hours(if req.reminders_only { 1 } else { 24 });
            match deliver_owned_mail(
                &id,
                &org_id,
                &recipient,
                subject.as_deref(),
                &body_text,
                template_key.as_deref(),
                expires_at,
            )
            .await
            {
                Ok(OwnedMailState::Sent) => {
                    let sent_now = to_utc_primitive(OffsetDateTime::now_utc());
                    db.execute(
                        r#"UPDATE "Notification"
                           SET "status" = 'SENT'::"NotificationStatus",
                               "sentAt" = $1, "failedReason" = NULL, "updatedAt" = $1
                           WHERE "id" = $2"#,
                        &[&sent_now, &id],
                    )
                    .await?;
                    sent += 1;
                    results.push(NotificationDeliveryResult {
                        id,
                        channel,
                        recipient,
                        status: "sent",
                        reason: None,
                    });
                }
                Ok(OwnedMailState::Pending) => {
                    db.execute(
                        r#"UPDATE "Notification"
                           SET "status" = 'PROCESSING'::"NotificationStatus",
                               "failedReason" = $1, "updatedAt" = $2
                           WHERE "id" = $3"#,
                        &[
                            &"Email delivery awaits authenticated reconciliation.",
                            &claim_now,
                            &id,
                        ],
                    )
                    .await?;
                    skipped += 1;
                    results.push(NotificationDeliveryResult {
                        id,
                        channel,
                        recipient,
                        status: "skipped",
                        reason: Some(
                            "Email delivery awaits authenticated reconciliation.".to_owned(),
                        ),
                    });
                }
                Err(reason) => {
                    let fail_now = to_utc_primitive(OffsetDateTime::now_utc());
                    db.execute(
                        r#"UPDATE "Notification"
                           SET "status" = 'FAILED'::"NotificationStatus",
                               "failedReason" = $1, "updatedAt" = $2
                           WHERE "id" = $3"#,
                        &[&reason, &fail_now, &id],
                    )
                    .await?;
                    failed += 1;
                    results.push(NotificationDeliveryResult {
                        id,
                        channel,
                        recipient,
                        status: "failed",
                        reason: Some(reason),
                    });
                }
            }
        } else {
            let fail_reason = if mode == "owned-mail" {
                "notification-channel-not-configured"
            } else {
                "External notification HTTP transport is not configured in the Rust runtime."
            };
            let fail_now = to_utc_primitive(OffsetDateTime::now_utc());
            db.execute(
                r#"UPDATE "Notification"
                   SET "status" = 'FAILED'::"NotificationStatus",
                       "failedReason" = $1,
                       "updatedAt" = $2
                   WHERE "id" = $3"#,
                &[&fail_reason, &fail_now, &id],
            )
            .await?;
            failed += 1;
            results.push(NotificationDeliveryResult {
                id,
                channel,
                recipient,
                status: "failed",
                reason: Some(fail_reason.to_owned()),
            });
        }
    }

    drop(db);

    let processed = results.len();
    write_notification_batch_audits(
        &state,
        &affected_org_ids,
        processed,
        sent,
        failed,
        skipped,
        &mode,
    )
    .await?;

    Ok(Json(NotificationsJobResponse {
        mode,
        processed,
        generated,
        sent,
        failed,
        skipped,
        results,
    }))
}

async fn generate_appointment_reminders(
    state: &AppState,
    now: PrimitiveDateTime,
    limit: i64,
) -> ApiResult<usize> {
    let db = state.pool.get().await?;
    let count=db.execute(r#"WITH eligible AS (
        SELECT a.id, a."startsAt", a."clinicId", p."organizationId", p.id AS patient, p.email,
               to_char(a."startsAt",'YYYYMMDDHH24MISSMS') AS occurrence
        FROM "Appointment" a
        JOIN "Patient" p ON p.id=a."patientId" AND p."clinicId"=a."clinicId"
        JOIN "Clinic" c ON c.id=a."clinicId" AND c."organizationId"=p."organizationId"
        JOIN "Organization" o ON o.id=p."organizationId"
        WHERE a.status='CONFIRMED' AND c.active AND NOT o."isDemo"
          AND (o."trialEndsAt" IS NULL OR o."trialEndsAt">$1::timestamp)
          AND a."startsAt" > $1::timestamp + interval '23 hours'
          AND a."startsAt" <= $1::timestamp + interval '24 hours'
          AND p."reminderEmail"=p.email AND p.email<>''
    )
    INSERT INTO "Notification" (id,"organizationId","clinicId","patientId",channel,status,"templateKey",
        recipient,subject,body,"scheduledAt",metadata,"createdAt","updatedAt")
    SELECT 'ntf_'||md5(random()::text || clock_timestamp()::text),e."organizationId",e."clinicId",patient,'EMAIL','SCHEDULED','APPOINTMENT_REMINDER',
        email,'Nhắc lịch hẹn',
        'Bạn có lịch hẹn lúc '||to_char(e."startsAt"+interval '7 hours','HH24 "ngày" DD/MM/YYYY')||
        ' (giờ Việt Nam). Vui lòng liên hệ phòng khám nếu cần đổi lịch hoặc ngừng nhận email nhắc lịch.',
        $1,jsonb_build_object('source','confirmed-24h-v1','appointmentId',e.id,'occurrence',e.occurrence),$1,$1
    FROM eligible e WHERE NOT EXISTS (
        SELECT 1 FROM "Notification" n WHERE n."organizationId"=e."organizationId"
          AND n."templateKey"='APPOINTMENT_REMINDER' AND n.metadata->>'source'='confirmed-24h-v1'
          AND n.metadata->>'appointmentId'=e.id AND n.metadata->>'occurrence'=e.occurrence
    ) ORDER BY e."startsAt",e.id LIMIT $2 ON CONFLICT DO NOTHING"#,&[&now,&limit]).await?;
    Ok(count as usize)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OwnedMailReceipt {
    id: String,
    #[serde(rename = "organizationId")]
    organization_id: String,
    state: String,
    #[allow(dead_code)]
    delivery_id: Option<String>,
}

enum OwnedMailState {
    Sent,
    Pending,
}

async fn deliver_owned_mail(
    id: &str,
    organization_id: &str,
    recipient: &str,
    subject: Option<&str>,
    body: &str,
    template_key: Option<&str>,
    expires_at: PrimitiveDateTime,
) -> Result<OwnedMailState, String> {
    let base_url = std::env::var("OWNED_MAIL_BASE_URL")
        .ok()
        .map(|value| value.trim().trim_end_matches('/').to_owned())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "owned-mail-configuration-invalid".to_owned())?;
    let secret = std::env::var("OWNED_MAIL_SIGNING_SECRET")
        .ok()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "owned-mail-configuration-invalid".to_owned())?;
    let from = std::env::var("OWNED_MAIL_FROM")
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "owned-mail-configuration-invalid".to_owned())?;
    let envelope = json!({
        "id": id,
        "organizationId": organization_id,
        "channel": "EMAIL",
        "from": from,
        "recipient": recipient,
        "subject": subject.unwrap_or("Codexdentist notification"),
        "body": body,
        "templateKey": template_key,
        "expiresAt": expires_at.assume_utc().unix_timestamp() * 1000,
    });
    let body_bytes =
        serde_json::to_vec(&envelope).map_err(|_| "owned-mail-request-invalid".to_owned())?;
    if body_bytes.len() > 64 * 1024 {
        return Err("owned-mail-content-too-large".to_owned());
    }
    let timestamp = OffsetDateTime::now_utc().unix_timestamp().to_string();
    let key = format!("notification/{id}");
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes())
        .map_err(|_| "owned-mail-configuration-invalid".to_owned())?;
    mac.update(format!("{timestamp}\nPOST\n/v1/deliver\n{key}\n").as_bytes());
    mac.update(&body_bytes);
    let signature = hex::encode(mac.finalize().into_bytes());

    let mut client_builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(30));
    if let Some(ca_file) = std::env::var("OWNED_MAIL_CA_FILE")
        .ok()
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
    {
        let pem =
            fs::read(ca_file).map_err(|_| "owned-mail-tls-configuration-invalid".to_owned())?;
        let cert = reqwest::Certificate::from_pem(&pem)
            .map_err(|_| "owned-mail-tls-configuration-invalid".to_owned())?;
        client_builder = client_builder.add_root_certificate(cert);
    }
    let client = client_builder
        .build()
        .map_err(|_| "owned-mail-client-invalid".to_owned())?;
    let response = client
        .post(format!("{base_url}/v1/deliver"))
        .header("content-type", "application/json")
        .header("idempotency-key", &key)
        .header("x-codexdentist-timestamp", &timestamp)
        .header("x-codexdentist-signature", signature)
        .body(body_bytes)
        .send()
        .await
        .map_err(|_| "owned-mail-response-uncertain".to_owned())?;
    let status = response.status();
    let bytes = response
        .bytes()
        .await
        .map_err(|_| "owned-mail-response-invalid".to_owned())?;
    if bytes.len() > 4096
        || !(status == reqwest::StatusCode::OK
            || status == reqwest::StatusCode::ACCEPTED
            || status == reqwest::StatusCode::UNPROCESSABLE_ENTITY)
    {
        return Err(
            if status.is_server_error() || status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                "owned-mail-response-uncertain".to_owned()
            } else {
                "owned-mail-response-unavailable".to_owned()
            },
        );
    }
    let receipt: OwnedMailReceipt =
        serde_json::from_slice(&bytes).map_err(|_| "owned-mail-receipt-invalid".to_owned())?;
    if receipt.id != id || receipt.organization_id != organization_id {
        return Err("owned-mail-receipt-invalid".to_owned());
    }
    match receipt.state.as_str() {
        "SENT" => Ok(OwnedMailState::Sent),
        "QUEUED" | "DISPATCHING" | "UNCERTAIN" => Ok(OwnedMailState::Pending),
        "REJECTED" => Err("owned-mail-rejected".to_owned()),
        _ => Err("owned-mail-receipt-invalid".to_owned()),
    }
}

async fn write_notification_batch_audits(
    state: &AppState,
    org_ids: &[String],
    processed: usize,
    sent: usize,
    failed: usize,
    skipped: usize,
    mode: &str,
) -> ApiResult<()> {
    if org_ids.is_empty() {
        return Ok(());
    }
    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    for org_id in org_ids {
        write_audit_log(
            &tx,
            AuditLogEntry {
                organization_id: org_id,
                actor_id: None,
                action: "notification.batch_processed",
                entity_type: "Notification",
                entity_id: Some(org_id),
                ip_address: None,
                metadata: Some(json!({
                    "processed": processed,
                    "sent": sent,
                    "failed": failed,
                    "skipped": skipped,
                    "mode": mode,
                })),
            },
        )
        .await?;
    }
    tx.commit().await?;
    Ok(())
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

async fn reconcile_purge_manifests(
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

        let delete_res = delete_local_object_set(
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

        let retention_iso = format_iso_utc(retention_until.assume_utc())?;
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

        let delete_res = delete_local_object_set(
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

async fn delete_local_object_set(
    storage_dir: Option<PathBuf>,
    storage_provider: &str,
    storage_key: &str,
    preview_key: Option<&str>,
    thumbnail_key: Option<&str>,
) -> Result<(), &'static str> {
    if storage_provider != "local" {
        return Err("r2-gc-not-configured-in-rust-api");
    }
    let root = storage_dir.ok_or("patient-file-storage-root-unconfigured")?;

    let mut keys = Vec::with_capacity(3);
    keys.push(storage_key.to_owned());
    if let Some(pk) = preview_key
        && !pk.is_empty()
    {
        keys.push(pk.to_owned());
    }
    if let Some(tk) = thumbnail_key
        && !tk.is_empty()
    {
        keys.push(tk.to_owned());
    }

    tokio::task::spawn_blocking(move || {
        for key in keys {
            match delete_private_local_file(&root, &key) {
                Ok(()) | Err(ApiError::NotFound) => {}
                Err(_) => return Err("patient-file-local-delete-failed"),
            }
        }
        Ok(())
    })
    .await
    .map_err(|_| "patient-file-gc-worker-failed")?
}

/// POST /api/v1/jobs/recalls
pub async fn run_recalls_job(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<Json<RecallsJobResponse>> {
    verify_job_secret(&headers)?;

    let req = parse_optional_json::<RecallsJobRequest>(&body)?;
    let org_filter = req
        .organization_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let requested_clinic_set: Option<HashSet<String>> = req.clinic_ids.map(|ids| {
        ids.into_iter()
            .map(|id| id.trim().to_owned())
            .filter(|id| !id.is_empty())
            .collect()
    });

    let db = state.pool.get().await?;
    let org_rows = db
        .query(
            r#"SELECT "id"
               FROM "Organization"
               WHERE ($1::text IS NULL OR "id" = $1)
               ORDER BY "createdAt" ASC"#,
            &[&org_filter],
        )
        .await?;

    let mut results = Vec::with_capacity(org_rows.len());
    let mut total_created = 0usize;

    for org_row in org_rows {
        let org_id: String = org_row.get(0);
        let clinic_rows = db
            .query(
                r#"SELECT "id" FROM "Clinic" WHERE "organizationId" = $1 ORDER BY "id" ASC"#,
                &[&org_id],
            )
            .await?;

        let clinic_ids: Vec<String> = clinic_rows
            .into_iter()
            .map(|r| r.get::<_, String>(0))
            .filter(|cid| {
                requested_clinic_set
                    .as_ref()
                    .is_none_or(|allowed| allowed.contains(cid))
            })
            .collect();

        let created_count = generate_crm_recalls_for_org(&state, &org_id, &clinic_ids).await?;
        total_created += created_count;
        results.push(RecallOrgResult {
            organization_id: org_id,
            clinic_ids,
            created_count,
        });
    }

    Ok(Json(RecallsJobResponse {
        processed_organizations: results.len(),
        created_count: total_created,
        results,
    }))
}

struct RecallCandidate {
    service_id: String,
    service_code: String,
    service_name: String,
    progress_percent: f64,
    patient_id: String,
    patient_name: String,
    patient_phone: String,
    patient_email: Option<String>,
    clinic_id: String,
}

async fn generate_crm_recalls_for_org(
    state: &AppState,
    organization_id: &str,
    clinic_ids: &[String],
) -> ApiResult<usize> {
    if clinic_ids.is_empty() {
        return Ok(0);
    }

    let now = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now);
    let due_at_p = to_utc_primitive(now + Duration::hours(24));
    let clinic_vec = clinic_ids.to_vec();

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("crm_recall", organization_id)]).await?;
    let service_rows = tx
        .query(
            r#"SELECT
                 ts."id",
                 ts."serviceCode",
                 ts."serviceName",
                 ts."currentProgressPercent"::float8,
                 p."id",
                 p."fullName",
                 p."phone",
                 p."email",
                 p."clinicId"
               FROM "TreatmentService" ts
               JOIN "Patient" p ON p."id" = ts."patientId"
               WHERE ts."organizationId" = $1
                 AND ts."clinicId" = ANY($2)
                 AND p."organizationId" = $1
                 AND p."clinicId" = ts."clinicId"
                 AND ts."status" IN (
                   'PLANNED'::"TreatmentServiceStatus",
                   'IN_PROGRESS'::"TreatmentServiceStatus"
                 )
               ORDER BY ts."updatedAt" ASC
               LIMIT 300"#,
            &[&organization_id, &clinic_vec],
        )
        .await?;

    if service_rows.is_empty() {
        return Ok(0);
    }

    let mut unique_patient_ids: Vec<String> = Vec::new();
    let mut seen_patients: HashSet<String> = HashSet::new();
    let mut candidates = Vec::with_capacity(service_rows.len());

    for row in service_rows {
        let patient_id: String = row.get(4);
        if seen_patients.insert(patient_id.clone()) {
            unique_patient_ids.push(patient_id.clone());
        }
        candidates.push(RecallCandidate {
            service_id: row.get(0),
            service_code: row.get(1),
            service_name: row.get(2),
            progress_percent: row.get(3),
            patient_id,
            patient_name: row.get(5),
            patient_phone: row.get(6),
            patient_email: row.get(7),
            clinic_id: row.get(8),
        });
    }

    let future_appt_rows = tx
        .query(
            r#"SELECT DISTINCT a."patientId"
               FROM "Appointment" a
               JOIN "Patient" p ON p."id" = a."patientId"
               WHERE a."patientId" = ANY($1)
                 AND p."organizationId" = $2
                 AND a."startsAt" > $3
                 AND a."status" NOT IN (
                   'CANCELLED'::"AppointmentStatus",
                   'NO_SHOW'::"AppointmentStatus"
                 )"#,
            &[&unique_patient_ids, &organization_id, &now_p],
        )
        .await?;
    let patients_with_future_appt: HashSet<String> =
        future_appt_rows.into_iter().map(|r| r.get(0)).collect();

    let open_recall_rows = tx
        .query(
            r#"SELECT DISTINCT "patientId"
               FROM "CrmActivity"
               WHERE "organizationId" = $1
                 AND "patientId" = ANY($2)
                 AND "type" = 'FOLLOW_UP'::"CrmActivityType"
                 AND "completedAt" IS NULL
                 AND "subject" LIKE 'Recall:%'"#,
            &[&organization_id, &unique_patient_ids],
        )
        .await?;
    let patients_with_open_recall: HashSet<String> = open_recall_rows
        .into_iter()
        .filter_map(|r| r.get::<_, Option<String>>(0))
        .collect();

    let lead_rows = tx
        .query(
            r#"SELECT "id", "patientId"
               FROM "CrmLead"
               WHERE "organizationId" = $1
                 AND "patientId" = ANY($2)
                 AND "clinicId" = ANY($3)
                 AND "status" NOT IN (
                   'CONVERTED'::"LeadStatus",
                   'LOST'::"LeadStatus"
                 )"#,
            &[&organization_id, &unique_patient_ids, &clinic_vec],
        )
        .await?;
    let mut lead_by_patient: HashMap<String, String> = HashMap::new();
    for row in lead_rows {
        let lead_id: String = row.get(0);
        if let Some(pid) = row.get::<_, Option<String>>(1) {
            lead_by_patient.insert(pid, lead_id);
        }
    }

    let mut selected_by_patient: Vec<RecallCandidate> = Vec::new();
    let mut selected_ids: HashSet<String> = HashSet::new();
    for candidate in candidates {
        if patients_with_future_appt.contains(&candidate.patient_id)
            || patients_with_open_recall.contains(&candidate.patient_id)
            || !selected_ids.insert(candidate.patient_id.clone())
        {
            continue;
        }
        selected_by_patient.push(candidate);
    }

    let created_count = selected_by_patient.len();
    for item in selected_by_patient {
        let lead_id = if let Some(existing_lead) = lead_by_patient.get(&item.patient_id) {
            existing_lead.clone()
        } else {
            let new_lead_id = generate_id("lead_")?;
            let note = format!("Auto recall from treatment service {}", item.service_code);
            tx.execute(
                r#"INSERT INTO "CrmLead"
                    ("id", "organizationId", "clinicId", "patientId", "ownerId",
                     "status", "source", "name", "phone", "email",
                     "campaignName", "nextFollowUpAt", "note", "createdAt", "updatedAt")
                   VALUES (
                     $1, $2, $3, $4, NULL,
                     'RECALL'::"LeadStatus", 'AUTO_RECALL', $5, $6, $7,
                     'Auto recall', $8, $9, $10, $10
                   )"#,
                &[
                    &new_lead_id,
                    &organization_id,
                    &item.clinic_id,
                    &item.patient_id,
                    &item.patient_name,
                    &item.patient_phone,
                    &item.patient_email,
                    &due_at_p,
                    &note,
                    &now_p,
                ],
            )
            .await?;
            new_lead_id
        };

        let activity_id = generate_id("cact_")?;
        let subject = format!("Recall: {}", item.patient_name);
        let body = format!(
            "{} - {} - {}%",
            item.service_code,
            item.service_name,
            format_csv_number(item.progress_percent)
        );
        let metadata = json!({
            "source": "AUTO_RECALL",
            "treatmentServiceId": item.service_id,
        });

        tx.execute(
            r#"INSERT INTO "CrmActivity"
                ("id", "organizationId", "clinicId", "patientId", "leadId",
                 "actorId", "type", "channel", "subject", "body",
                 "dueAt", "metadata", "createdAt", "updatedAt")
               VALUES (
                 $1, $2, $3, $4, $5,
                 NULL, 'FOLLOW_UP'::"CrmActivityType", 'PHONE'::"NotificationChannel",
                 $6, $7, $8, $9, $10, $10
               )"#,
            &[
                &activity_id,
                &organization_id,
                &item.clinic_id,
                &item.patient_id,
                &lead_id,
                &subject,
                &body,
                &due_at_p,
                &metadata,
                &now_p,
            ],
        )
        .await?;
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id,
            actor_id: None,
            action: "crm.recall_tasks_generated",
            entity_type: "CrmActivity",
            entity_id: Some(organization_id),
            ip_address: None,
            metadata: Some(json!({
                "createdCount": created_count,
                "clinicIds": clinic_ids,
            })),
        },
    )
    .await?;

    tx.commit().await?;
    Ok(created_count)
}

// ============================================================================
// CSV Exports (Formula-Injection Neutralized)
// ============================================================================

/// Neutralizes spreadsheet formula injection (`=`, `+`, `-`, `@`, `\t`, `\r`)
/// and applies RFC 4180 quoting, matching `src/lib/csv.ts`.
pub fn csv_cell(value: &str) -> String {
    let needs_formula_escape = value
        .chars()
        .next()
        .is_some_and(|ch| matches!(ch, '=' | '+' | '-' | '@' | '\t' | '\r'));

    let safe = if needs_formula_escape {
        format!("'{value}")
    } else {
        value.to_owned()
    };

    if !safe.contains(['"', ',', '\r', '\n']) {
        return safe;
    }

    format!("\"{}\"", safe.replace('"', "\"\""))
}

fn format_csv_row(cells: &[String]) -> String {
    cells
        .iter()
        .map(|cell| csv_cell(cell))
        .collect::<Vec<_>>()
        .join(",")
}

/// GET /api/v1/reports/export
pub async fn export_reports_csv(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<ReportsQuery>,
) -> Result<Response, ApiError> {
    auth.require_view(ViewKey::Reports)?;

    let Json(workspace) = reports_workspace(State(state), auth, Query(query)).await?;

    let vn_now = OffsetDateTime::now_utc().to_offset(offset!(+07:00));
    let vn_date = vn_now.date();
    let vn_month: u8 = vn_date.month().into();
    let generated_at = format!("{:04}-{vn_month:02}-{:02}", vn_date.year(), vn_date.day());

    let mut rows: Vec<Vec<String>> = Vec::new();
    rows.push(vec![
        "section".to_owned(),
        "clinic_or_group".to_owned(),
        "metric".to_owned(),
        "value".to_owned(),
        "amount_vnd".to_owned(),
        "source".to_owned(),
        "period".to_owned(),
        "exported_at".to_owned(),
    ]);

    for clinic in &workspace.clinic_reports {
        rows.push(vec![
            "clinic".to_owned(),
            clinic.name.clone(),
            "production".to_owned(),
            clinic.today_visits.to_string(),
            format_csv_number(clinic.production),
            workspace.source.to_owned(),
            workspace.period_label.clone(),
            generated_at.clone(),
        ]);
        rows.push(vec![
            "clinic".to_owned(),
            clinic.name.clone(),
            "collection".to_owned(),
            clinic.collection_ratio.to_string(),
            format_csv_number(clinic.collection),
            workspace.source.to_owned(),
            workspace.period_label.clone(),
            generated_at.clone(),
        ]);
        rows.push(vec![
            "clinic".to_owned(),
            clinic.name.clone(),
            "open_balance".to_owned(),
            clinic.overdue_invoices.to_string(),
            format_csv_number(clinic.open_balance),
            workspace.source.to_owned(),
            workspace.period_label.clone(),
            generated_at.clone(),
        ]);
    }

    for item in &workspace.service_mix {
        rows.push(vec![
            "service_mix".to_owned(),
            item.label.clone(),
            item.service_code.clone().unwrap_or_default(),
            format_csv_number(item.quantity),
            format_csv_number(item.production),
            workspace.source.to_owned(),
            workspace.period_label.clone(),
            generated_at.clone(),
        ]);
    }

    for item in &workspace.patient_source_mix {
        let roi_label = match item.roi_percent {
            Some(pct) => format!("roi_{pct}"),
            None => "roi_na".to_owned(),
        };
        rows.push(vec![
            "patient_source".to_owned(),
            item.source.clone(),
            roi_label,
            item.new_patient_count.to_string(),
            format_csv_number(item.collection),
            workspace.source.to_owned(),
            workspace.period_label.clone(),
            generated_at.clone(),
        ]);
    }

    for bucket in &workspace.aging {
        rows.push(vec![
            "aging".to_owned(),
            bucket.label.to_owned(),
            "open_balance".to_owned(),
            bucket.count.to_string(),
            format_csv_number(bucket.amount),
            workspace.source.to_owned(),
            workspace.period_label.clone(),
            generated_at.clone(),
        ]);
    }

    let body = format!(
        "\u{FEFF}{}",
        rows.iter()
            .map(|r| format_csv_row(r))
            .collect::<Vec<_>>()
            .join("\r\n")
    );
    let disposition = format!("attachment; filename=\"codexmed-reports-{generated_at}.csv\"");

    build_csv_response(body, &disposition)
}

/// GET /api/v1/settings/source-commission-export
pub async fn export_source_commission_csv(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Response, ApiError> {
    auth.require_view(ViewKey::Settings)?;

    let db = state.pool.get().await?;
    let accrual_rows = db
        .query(
            r#"SELECT
                 a."source",
                 pol."name",
                 pol."ownerLabel",
                 c."name",
                 p."fullName",
                 p."phone",
                 r."receiptNo",
                 a."baseAmount"::float8,
                 a."ratePercent"::float8,
                 a."fixedAmount"::float8,
                 a."commissionAmount"::float8,
                 a."status",
                 a."earnedAt",
                 a."paidAt"
               FROM "SourceCommissionAccrual" a
               JOIN "Clinic" c ON c."id" = a."clinicId"
               JOIN "Patient" p ON p."id" = a."patientId"
               JOIN "Receipt" r ON r."id" = a."receiptId"
               JOIN "SourceCommissionPolicy" pol ON pol."id" = a."policyId"
               WHERE a."organizationId" = $1
                 AND a."clinicId" = ANY($2)
               ORDER BY a."earnedAt" DESC"#,
            &[&auth.session.organization_id, &auth.accessible_clinic_ids],
        )
        .await?;

    let mut rows: Vec<Vec<String>> = Vec::with_capacity(accrual_rows.len() + 1);
    rows.push(vec![
        "source".to_owned(),
        "policy".to_owned(),
        "owner".to_owned(),
        "clinic".to_owned(),
        "patient".to_owned(),
        "phone".to_owned(),
        "receipt_no".to_owned(),
        "base_amount".to_owned(),
        "rate_percent".to_owned(),
        "fixed_amount".to_owned(),
        "commission_amount".to_owned(),
        "status".to_owned(),
        "earned_at".to_owned(),
        "paid_at".to_owned(),
    ]);

    for row in accrual_rows {
        let earned_iso = format_iso_utc(row.get::<_, PrimitiveDateTime>(12).assume_utc())?;
        let paid_iso = row
            .get::<_, Option<PrimitiveDateTime>>(13)
            .map(|dt| format_iso_utc(dt.assume_utc()))
            .transpose()?
            .unwrap_or_default();

        rows.push(vec![
            row.get(0),
            row.get(1),
            row.get::<_, Option<String>>(2).unwrap_or_default(),
            row.get(3),
            row.get(4),
            row.get::<_, Option<String>>(5).unwrap_or_default(),
            row.get(6),
            format_csv_number(row.get(7)),
            format_csv_number(row.get(8)),
            format_csv_number(row.get(9)),
            format_csv_number(row.get(10)),
            row.get(11),
            earned_iso,
            paid_iso,
        ]);
    }

    let body = rows
        .iter()
        .map(|r| format_csv_row(r))
        .collect::<Vec<_>>()
        .join("\r\n");

    build_csv_response(body, "attachment; filename=\"source-commission.csv\"")
}

fn build_csv_response(body: String, disposition: &str) -> Result<Response, ApiError> {
    Response::builder()
        .status(StatusCode::OK)
        .header(
            CONTENT_TYPE,
            HeaderValue::from_static("text/csv; charset=utf-8"),
        )
        .header(
            CONTENT_DISPOSITION,
            HeaderValue::from_str(disposition)
                .map_err(|err| ApiError::from_internal("csv_content_disposition", err))?,
        )
        .header(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"))
        .header(CACHE_CONTROL, HeaderValue::from_static("private, no-store"))
        .body(Body::from(body))
        .map_err(|err| ApiError::from_internal("csv_response_build", err))
}

// ============================================================================
// Protected Binary Downloads
// ============================================================================

/// GET /api/v1/accounting-attachments/{entryId}
pub async fn download_accounting_attachment(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(entry_id): Path<String>,
    Query(query): Query<BinaryVariantQuery>,
) -> Result<Response, ApiError> {
    auth.require_view(ViewKey::Accounting)?;

    let trimmed_id = entry_id.trim().to_owned();
    if trimmed_id.is_empty() {
        return Err(ApiError::NotFound);
    }

    let variant = match query.variant.as_deref().map(str::trim) {
        Some("thumbnail") => Some("thumbnail"),
        None | Some("") => None,
        Some(_) => return Err(ApiError::BadRequest("Unsupported attachment variant.")),
    };

    let db = state.pool.get().await?;
    let row = db
        .query_opt(
            r#"SELECT
                 "attachmentFileName",
                 "attachmentMimeType",
                 "attachmentStorageKey",
                 "attachmentStorageProvider",
                 "attachmentThumbnailMimeType",
                 "attachmentThumbnailStorageKey",
                 "description"
               FROM "AccountingEntry"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($3))
               LIMIT 1"#,
            &[
                &trimmed_id,
                &auth.session.organization_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let file_name: Option<String> = row.get(0);
    let mime_type: Option<String> = row.get(1);
    let storage_key: String = row
        .get::<_, Option<String>>(2)
        .filter(|s| !s.is_empty())
        .ok_or(ApiError::NotFound)?;
    let storage_provider: Option<String> = row.get(3);
    let thumb_mime: Option<String> = row.get(4);
    let thumb_key: Option<String> = row.get(5);
    let description: String = row.get(6);

    if !matches!(storage_provider.as_deref(), None | Some("local")) {
        return Err(ApiError::NotFound);
    }

    let (selected_key, selected_mime) = if variant == Some("thumbnail")
        && let Some(ref tk) = thumb_key
        && !tk.is_empty()
    {
        (
            tk.clone(),
            thumb_mime
                .as_deref()
                .or(mime_type.as_deref())
                .unwrap_or("image/jpeg")
                .to_owned(),
        )
    } else {
        (
            storage_key,
            mime_type.unwrap_or_else(|| "image/jpeg".to_owned()),
        )
    };

    let fallback_name = format!("{description}-attachment");
    let download_name = file_name.as_deref().unwrap_or(&fallback_name);

    serve_contained_local_binary(
        state.config.patient_file_storage_dir.clone(),
        selected_key,
        &selected_mime,
        download_name,
    )
    .await
}

/// GET /api/v1/learning-assets/{assetId}
pub async fn download_learning_asset(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(asset_id): Path<String>,
    Query(query): Query<BinaryVariantQuery>,
) -> Result<Response, ApiError> {
    if !auth.can_access_view(ViewKey::Learning) && !auth.can_access_view(ViewKey::EmployeeApp) {
        return Err(ApiError::Forbidden);
    }

    let trimmed_id = asset_id.trim().to_owned();
    if trimmed_id.is_empty() {
        return Err(ApiError::NotFound);
    }

    let variant = match query.variant.as_deref().map(str::trim) {
        Some("preview") => Some("preview"),
        Some("thumbnail") => Some("thumbnail"),
        None | Some("") => None,
        Some(_) => return Err(ApiError::BadRequest("Unsupported asset variant.")),
    };

    let db = state.pool.get().await?;
    let row = db
        .query_opt(
            r#"SELECT
                 "fileName",
                 "mimeType",
                 "previewMimeType",
                 "previewStorageKey",
                 "thumbnailMimeType",
                 "thumbnailStorageKey",
                 "storageProvider",
                 "storageKey",
                 "title"
               FROM "LearningAsset"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($3))
                 AND "storageProvider" IN ('local', 'r2')
               LIMIT 1"#,
            &[
                &trimmed_id,
                &auth.session.organization_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let file_name: Option<String> = row.get(0);
    let mime_type: Option<String> = row.get(1);
    let preview_mime: Option<String> = row.get(2);
    let preview_key: Option<String> = row.get(3);
    let thumb_mime: Option<String> = row.get(4);
    let thumb_key: Option<String> = row.get(5);
    let storage_provider: Option<String> = row.get(6);
    let storage_key: String = row
        .get::<_, Option<String>>(7)
        .filter(|s| !s.is_empty())
        .ok_or(ApiError::NotFound)?;
    let title: String = row.get(8);

    if storage_provider.as_deref() != Some("local") {
        return Err(ApiError::NotFound);
    }

    let (selected_key, selected_mime) = match variant {
        Some("preview") => match preview_key.filter(|k| !k.is_empty()) {
            Some(pk) => (
                pk,
                preview_mime
                    .as_deref()
                    .or(mime_type.as_deref())
                    .unwrap_or("application/octet-stream")
                    .to_owned(),
            ),
            None => (
                storage_key,
                mime_type.unwrap_or_else(|| "application/octet-stream".to_owned()),
            ),
        },
        Some("thumbnail") => match thumb_key.filter(|k| !k.is_empty()) {
            Some(tk) => (
                tk,
                thumb_mime
                    .as_deref()
                    .or(mime_type.as_deref())
                    .unwrap_or("application/octet-stream")
                    .to_owned(),
            ),
            None => (
                storage_key,
                mime_type.unwrap_or_else(|| "application/octet-stream".to_owned()),
            ),
        },
        _ => (
            storage_key,
            mime_type.unwrap_or_else(|| "application/octet-stream".to_owned()),
        ),
    };

    let download_name = file_name.as_deref().unwrap_or(&title);

    serve_contained_local_binary(
        state.config.patient_file_storage_dir.clone(),
        selected_key,
        &selected_mime,
        download_name,
    )
    .await
}

/// GET /api/v1/staff-avatars/{userId}
pub async fn download_staff_avatar(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(user_id): Path<String>,
    Query(query): Query<BinaryVariantQuery>,
) -> Result<Response, ApiError> {
    if !auth.can_access_view(ViewKey::Settings)
        && !auth.can_access_view(ViewKey::Staff)
        && !auth.can_access_view(ViewKey::EmployeeApp)
    {
        return Err(ApiError::Forbidden);
    }

    let trimmed_id = user_id.trim().to_owned();
    if trimmed_id.is_empty() {
        return Err(ApiError::NotFound);
    }

    let variant = match query.variant.as_deref().map(str::trim) {
        Some("thumbnail") => Some("thumbnail"),
        None | Some("") => None,
        Some(_) => return Err(ApiError::BadRequest("Unsupported avatar variant.")),
    };

    let db = state.pool.get().await?;
    let row = db
        .query_opt(
            r#"SELECT
                 sp."avatarFileName",
                 sp."avatarMimeType",
                 sp."avatarStorageKey",
                 sp."avatarStorageProvider",
                 sp."avatarThumbnailMimeType",
                 sp."avatarThumbnailStorageKey",
                 u."fullName"
               FROM "StaffProfile" sp
               JOIN "User" u ON u."id" = sp."userId"
               WHERE sp."userId" = $1
                 AND sp."organizationId" = $2
                 AND sp."avatarStorageProvider" IN ('local', 'r2')
                 AND EXISTS (
                   SELECT 1
                   FROM "UserClinic" uc
                   WHERE uc."userId" = sp."userId"
                     AND uc."clinicId" = ANY($3)
                 )
               LIMIT 1"#,
            &[
                &trimmed_id,
                &auth.session.organization_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let file_name: Option<String> = row.get(0);
    let mime_type: Option<String> = row.get(1);
    let storage_key: String = row
        .get::<_, Option<String>>(2)
        .filter(|s| !s.is_empty())
        .ok_or(ApiError::NotFound)?;
    let storage_provider: Option<String> = row.get(3);
    let thumb_mime: Option<String> = row.get(4);
    let thumb_key: Option<String> = row.get(5);
    let full_name: String = row.get(6);

    if storage_provider.as_deref() != Some("local") {
        return Err(ApiError::NotFound);
    }

    let (selected_key, selected_mime) = if variant == Some("thumbnail")
        && let Some(ref tk) = thumb_key
        && !tk.is_empty()
    {
        (
            tk.clone(),
            thumb_mime
                .as_deref()
                .or(mime_type.as_deref())
                .unwrap_or("image/jpeg")
                .to_owned(),
        )
    } else {
        (
            storage_key,
            mime_type.unwrap_or_else(|| "image/jpeg".to_owned()),
        )
    };

    let fallback_name = format!("{full_name}-avatar");
    let download_name = file_name.as_deref().unwrap_or(&fallback_name);

    serve_contained_local_binary(
        state.config.patient_file_storage_dir.clone(),
        selected_key,
        &selected_mime,
        download_name,
    )
    .await
}

async fn serve_contained_local_binary(
    storage_dir: Option<PathBuf>,
    storage_key: String,
    raw_mime: &str,
    download_name: &str,
) -> Result<Response, ApiError> {
    let storage_root = storage_dir.ok_or(ApiError::NotFound)?;
    let bytes =
        tokio::task::spawn_blocking(move || read_private_local_file(&storage_root, &storage_key))
            .await
            .map_err(|err| ApiError::from_internal("binary_read_join", err))??;

    let (effective_mime, disposition_kind) = safe_binary_mime_and_disposition(raw_mime);
    let encoded_name = encode_rfc5987(download_name);
    let disposition_val = format!("{disposition_kind}; filename*=UTF-8''{encoded_name}");
    let content_len = bytes.len();

    Response::builder()
        .status(StatusCode::OK)
        .header(CACHE_CONTROL, HeaderValue::from_static("private, no-store"))
        .header(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"))
        .header(
            CONTENT_DISPOSITION,
            HeaderValue::from_str(&disposition_val)
                .map_err(|err| ApiError::from_internal("binary_content_disposition", err))?,
        )
        .header(
            CONTENT_TYPE,
            HeaderValue::from_str(&effective_mime)
                .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream")),
        )
        .header(
            CONTENT_LENGTH,
            HeaderValue::from_str(&content_len.to_string())
                .map_err(|err| ApiError::from_internal("binary_content_length", err))?,
        )
        .body(Body::from(bytes))
        .map_err(|err| ApiError::from_internal("binary_response_build", err))
}

fn safe_binary_mime_and_disposition(raw_mime: &str) -> (String, &'static str) {
    let normalized = raw_mime
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();

    // Never serve active HTML/SVG/JS documents inline.
    if normalized.is_empty()
        || matches!(
            normalized.as_str(),
            "text/html"
                | "application/xhtml+xml"
                | "image/svg+xml"
                | "application/javascript"
                | "text/javascript"
        )
    {
        return ("application/octet-stream".to_owned(), "attachment");
    }

    let is_inline_safe = matches!(
        normalized.as_str(),
        "image/jpeg" | "image/png" | "image/gif" | "image/webp" | "image/heic" | "application/pdf"
    );

    if is_inline_safe {
        (normalized, "inline")
    } else {
        (normalized, "attachment")
    }
}

// ============================================================================
// Utility Helpers
// ============================================================================

fn parse_optional_json<T: Default + for<'de> Deserialize<'de>>(bytes: &[u8]) -> ApiResult<T> {
    if bytes.is_empty() {
        return Ok(T::default());
    }
    serde_json::from_slice(bytes).map_err(|_| ApiError::BadRequest("Invalid JSON request body."))
}

fn notification_delivery_mode(is_production: bool) -> ApiResult<String> {
    let raw = std::env::var("NOTIFICATION_DELIVERY_MODE")
        .ok()
        .map(|v| v.trim().to_ascii_lowercase())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| {
            if is_production {
                "disabled".to_owned()
            } else {
                "log".to_owned()
            }
        });

    if matches!(
        raw.as_str(),
        "disabled" | "log" | "webhook" | "resend" | "owned-mail"
    ) {
        Ok(raw)
    } else {
        Err(ApiError::ServiceUnavailable)
    }
}

fn notification_batch_limit() -> i64 {
    std::env::var("NOTIFICATION_BATCH_LIMIT")
        .ok()
        .and_then(|v| v.trim().parse::<i64>().ok())
        .map(|v| v.clamp(1, 500))
        .unwrap_or(50)
}

fn format_csv_number(val: f64) -> String {
    if !val.is_finite() || val == 0.0 {
        return "0".to_owned();
    }
    val.to_string()
}

fn format_iso_utc(dt: OffsetDateTime) -> ApiResult<String> {
    dt.to_offset(UtcOffset::UTC)
        .format(&Rfc3339)
        .map_err(|err| ApiError::from_internal("iso_utc_format", err))
}

pub fn is_allowed_odontogram_asset(file_name: &str) -> bool {
    let Some(stem) = file_name.strip_suffix(".svg") else {
        return false;
    };
    let mut parts = stem.split('-');
    let Some(tooth) = parts.next() else {
        return false;
    };
    let Some(dentition) = parts.next() else {
        return false;
    };
    let variant = parts.next();
    if parts.next().is_some() {
        return false;
    }
    if !matches!(tooth, "11" | "13" | "14" | "16") {
        return false;
    }
    if !matches!(dentition, "adult" | "primary") {
        return false;
    }
    match variant {
        None => true,
        Some(v) => matches!(
            v,
            "implant"
                | "bone"
                | "boneLoss"
                | "boneLossOnly"
                | "implantBoneLoss"
                | "pulpitis"
                | "periodontitis"
                | "periapical"
                | "rootCanal"
                | "crown"
                | "extraction"
        ),
    }
}

pub async fn odontogram_asset(
    State(state): State<AppState>,
    Path(file_name): Path<String>,
) -> Result<Response, ApiError> {
    if !is_allowed_odontogram_asset(&file_name) {
        return Err(ApiError::NotFound);
    }

    let base_dir = std::env::var("ODONTOGRAM_ASSETS_DIR")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            state
                .config
                .static_ui_dir
                .as_ref()
                .map(|dir| dir.join("odontogram-assets"))
        })
        .unwrap_or_else(|| PathBuf::from("public").join("odontogram-assets"));

    let asset_path = base_dir.join(&file_name);
    let bytes = tokio::fs::read(&asset_path)
        .await
        .map_err(|_| ApiError::NotFound)?;

    let mut response = Response::builder()
        .status(StatusCode::OK)
        .body(Body::from(bytes))
        .map_err(|err| ApiError::from_internal("odontogram_asset_response", err))?;

    let headers = response.headers_mut();
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("image/svg+xml; charset=utf-8"),
    );
    headers.insert(
        CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=31536000, immutable"),
    );
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    Ok(response)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::routes::forms_files_actions::{
        parse_safe_storage_segments, resolve_existing_contained_file,
    };

    #[test]
    fn job_secret_verification_fails_closed_and_matches_constant_time() {
        let mut headers = HeaderMap::new();
        // Fails closed when env secret is unset or empty.
        assert_eq!(
            verify_job_secret_headers(&headers, None),
            Err(ApiError::Unauthorized)
        );
        assert_eq!(
            verify_job_secret_headers(&headers, Some("   ")),
            Err(ApiError::Unauthorized)
        );

        let secret = "super-strong-job-secret-at-least-32-bytes";
        assert_eq!(
            verify_job_secret_headers(&headers, Some(secret)),
            Err(ApiError::Unauthorized)
        );

        // Bearer token works case-insensitively on scheme.
        headers.insert(
            AUTHORIZATION,
            HeaderValue::from_str(&format!("Bearer {secret}")).unwrap(),
        );
        assert!(verify_job_secret_headers(&headers, Some(secret)).is_ok());

        // Wrong token rejected.
        headers.insert(
            AUTHORIZATION,
            HeaderValue::from_static("Bearer wrong-secret"),
        );
        assert_eq!(
            verify_job_secret_headers(&headers, Some(secret)),
            Err(ApiError::Unauthorized)
        );

        // Fallback x-job-secret header works when Authorization is absent.
        headers.clear();
        headers.insert(
            HeaderName::from_static("x-job-secret"),
            HeaderValue::from_str(secret).unwrap(),
        );
        assert!(verify_job_secret_headers(&headers, Some(secret)).is_ok());
    }

    #[test]
    fn csv_cell_neutralizes_formula_injection_and_quotes_special_chars() {
        assert_eq!(csv_cell("plain"), "plain");
        assert_eq!(csv_cell("=CMD|' /C calc'!A0"), "'=CMD|' /C calc'!A0");
        assert_eq!(csv_cell("+1+2"), "'+1+2");
        assert_eq!(csv_cell("-2+3"), "'-2+3");
        assert_eq!(csv_cell("@SUM(A1:A2)"), "'@SUM(A1:A2)");
        assert_eq!(csv_cell("\t=1"), "'\t=1");
        assert_eq!(csv_cell("\r=1"), "\"'\r=1\"");
        assert_eq!(csv_cell("hello, \"world\""), "\"hello, \"\"world\"\"\"");
        assert_eq!(csv_cell("=1,2"), "\"'=1,2\"");
    }

    #[test]
    fn binary_downloads_reject_path_traversal_and_active_web_content() {
        assert!(parse_safe_storage_segments("../etc/passwd").is_err());
        assert!(parse_safe_storage_segments("org/../../secret.txt").is_err());
        assert!(parse_safe_storage_segments("/etc/passwd").is_err());
        assert!(parse_safe_storage_segments("C:\\Windows\\win.ini").is_err());
        assert!(parse_safe_storage_segments("org/file\0.png").is_err());
        assert!(
            resolve_existing_contained_file(std::path::Path::new("."), "../../Cargo.toml").is_err()
        );

        assert_eq!(
            safe_binary_mime_and_disposition("image/svg+xml"),
            ("application/octet-stream".to_owned(), "attachment")
        );
        assert_eq!(
            safe_binary_mime_and_disposition("text/html; charset=utf-8"),
            ("application/octet-stream".to_owned(), "attachment")
        );
        assert_eq!(
            safe_binary_mime_and_disposition("image/jpeg"),
            ("image/jpeg".to_owned(), "inline")
        );
        assert_eq!(
            safe_binary_mime_and_disposition("application/pdf"),
            ("application/pdf".to_owned(), "inline")
        );
    }
}
