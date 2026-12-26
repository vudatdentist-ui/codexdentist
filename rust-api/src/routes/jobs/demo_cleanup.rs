use super::access::{parse_optional_json, verify_job_secret};
use super::file_cleanup::reconcile_purge_manifests;
use crate::AppState;
use crate::db::{generate_id, lock_resources_ordered, to_utc_primitive};
use crate::error::ApiResult;
use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::HeaderMap;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use time::{OffsetDateTime, PrimitiveDateTime};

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
