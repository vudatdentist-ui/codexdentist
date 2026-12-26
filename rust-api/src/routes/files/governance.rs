use super::download::resolve_object_provider;
use crate::AppState;
use crate::access::find_accessible_patient;
use crate::dates::{iso_utc, optional_timestamp};
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, to_utc_primitive,
    write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::non_empty;
use crate::permissions::{ActionKey, ViewKey};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::{OffsetDateTime, PrimitiveDateTime};
use tokio_postgres::Transaction;

const ALLOWED_SCAN_STATUSES: &[&str] = &[
    "NOT_SCANNED",
    "PENDING",
    "CLEAN",
    "QUARANTINED",
    "INFECTED",
    "EXTERNAL_URL",
];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePatientFileGovernanceRequest {
    pub file_id: String,
    pub virus_scan_status: String,
    pub retention_until: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PatientFileGovernanceResponse {
    pub ok: bool,
    pub file_id: String,
    pub patient_id: String,
    pub virus_scan_status: String,
    pub retention_until: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeletePatientFileRequest {
    pub file_id: String,
    pub reason: Option<String>,
    pub mode: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeletePatientFileResponse {
    pub ok: bool,
    pub file_id: String,
    pub patient_id: String,
    pub mode: &'static str,
    pub purge_manifest_id: Option<String>,
}

/// POST /api/v1/patient-files/governance
pub async fn update_patient_file_governance(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdatePatientFileGovernanceRequest>,
) -> ApiResult<Json<PatientFileGovernanceResponse>> {
    auth.require_view(ViewKey::Journey)?;
    auth.require_action(ActionKey::FileDelete)?;

    let file_id = payload.file_id.trim().to_owned();
    let virus_scan_status = if payload.virus_scan_status.trim().is_empty() {
        "NOT_SCANNED".to_owned()
    } else {
        payload.virus_scan_status.trim().to_uppercase()
    };

    if file_id.is_empty() || !ALLOWED_SCAN_STATUSES.contains(&virus_scan_status.as_str()) {
        return Err(ApiError::BadRequest(
            "Valid fileId and virusScanStatus are required.",
        ));
    }

    let retention_until = optional_timestamp(
        payload.retention_until.as_deref(),
        "Invalid retentionUntil date format.",
    )?;

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("patient_file", &file_id)]).await?;

    let row = tx
        .query_opt(
            r#"SELECT "id", "patientId", "virusScanStatus", "retentionUntil"
               FROM "PatientFile"
               WHERE "id" = $1
                 AND "organizationId" = $2
               FOR UPDATE"#,
            &[&file_id, &auth.session.organization_id],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_file_id: String = row.get(0);
    let patient_id: String = row.get(1);
    let prev_scan_status: String = row.get(2);
    let prev_retention: Option<OffsetDateTime> = row
        .get::<_, Option<PrimitiveDateTime>>(3)
        .map(PrimitiveDateTime::assume_utc);

    if find_accessible_patient(&tx, &auth, &patient_id)
        .await?
        .is_none()
    {
        return Err(ApiError::NotFound);
    }

    let now_p = to_utc_primitive(OffsetDateTime::now_utc());
    let retention_p = retention_until.map(to_utc_primitive);

    tx.execute(
        r#"UPDATE "PatientFile"
           SET "virusScanStatus" = $1,
               "retentionUntil" = $2,
               "updatedAt" = $3
           WHERE "id" = $4
             AND "organizationId" = $5"#,
        &[
            &virus_scan_status,
            &retention_p,
            &now_p,
            &found_file_id,
            &auth.session.organization_id,
        ],
    )
    .await?;

    let prev_ret_iso = prev_retention.map(iso_utc);
    let next_ret_iso = retention_until.map(iso_utc);

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: "patient_file.governance_updated",
            entity_type: "PatientFile",
            entity_id: Some(&found_file_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "patientId": patient_id,
                "previousVirusScanStatus": prev_scan_status,
                "virusScanStatus": virus_scan_status,
                "previousRetentionUntil": prev_ret_iso,
                "retentionUntil": next_ret_iso,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(PatientFileGovernanceResponse {
        ok: true,
        file_id: found_file_id,
        patient_id,
        virus_scan_status,
        retention_until: next_ret_iso,
    }))
}

/// POST /api/v1/patient-files/delete
/// Soft-deletes (`mode: "soft"`, expires retention immediately) or hard-deletes (`mode: "purge"`,
/// default) a patient file while recording a durable `"PatientFilePurgeManifest"` row in the same
/// transaction so physical storage objects are safely purged.
pub async fn delete_patient_file(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<DeletePatientFileRequest>,
) -> ApiResult<Json<DeletePatientFileResponse>> {
    auth.require_view(ViewKey::Journey)?;
    auth.require_action(ActionKey::FileDelete)?;

    let file_id = payload.file_id.trim().to_owned();
    if file_id.is_empty() {
        return Err(ApiError::BadRequest("fileId is required."));
    }

    let mode: &'static str = match payload.mode.as_deref().map(str::trim) {
        None | Some("") | Some("purge") => "purge",
        Some("soft") => "soft",
        _ => {
            return Err(ApiError::BadRequest(
                "Deletion mode must be 'soft' or 'purge'.",
            ));
        }
    };
    let reason = non_empty(payload.reason.as_deref()).map(str::to_owned);

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("patient_file", &file_id)]).await?;

    let row = tx
        .query_opt(
            r#"SELECT
                "id",
                "patientId",
                "sourceType",
                "sourceId",
                "storageProvider",
                "storageKey",
                "previewStorageKey",
                "thumbnailStorageKey"
               FROM "PatientFile"
               WHERE "id" = $1
                 AND "organizationId" = $2
               FOR UPDATE"#,
            &[&file_id, &auth.session.organization_id],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_file_id: String = row.get(0);
    let patient_id: String = row.get(1);
    let source_type: Option<String> = row.get(2);
    let source_id: Option<String> = row.get(3);
    let storage_provider: Option<String> = row.get(4);
    let storage_key: Option<String> = row.get(5);
    let preview_storage_key: Option<String> = row.get(6);
    let thumbnail_storage_key: Option<String> = row.get(7);

    if find_accessible_patient(&tx, &auth, &patient_id)
        .await?
        .is_none()
    {
        return Err(ApiError::NotFound);
    }

    let now_p = to_utc_primitive(OffsetDateTime::now_utc());
    let mut purge_manifest_id: Option<String> = None;

    if mode == "soft" {
        tx.execute(
            r#"UPDATE "PatientFile"
               SET "retentionUntil" = $1, "updatedAt" = $1
               WHERE "id" = $2 AND "organizationId" = $3"#,
            &[&now_p, &found_file_id, &auth.session.organization_id],
        )
        .await?;
    } else {
        let effective_provider =
            resolve_object_provider(storage_provider.as_deref(), source_type.as_deref());
        let effective_key = storage_key.as_deref().or(source_id.as_deref());

        if let (Some(provider), Some(key)) = (effective_provider, effective_key) {
            let manifest_id = insert_purge_manifest(
                &tx,
                &auth.session.organization_id,
                provider,
                key,
                preview_storage_key.as_deref(),
                thumbnail_storage_key.as_deref(),
                now_p,
            )
            .await?;
            purge_manifest_id = Some(manifest_id);
        }

        tx.execute(
            r#"DELETE FROM "PatientFile"
               WHERE "id" = $1 AND "organizationId" = $2"#,
            &[&found_file_id, &auth.session.organization_id],
        )
        .await?;
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: if mode == "soft" {
                "patient_file.soft_deleted"
            } else {
                "patient_file.deleted"
            },
            entity_type: "PatientFile",
            entity_id: Some(&found_file_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "patientId": patient_id,
                "mode": mode,
                "reason": reason,
                "purgeManifestId": purge_manifest_id,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(DeletePatientFileResponse {
        ok: true,
        file_id: found_file_id,
        patient_id,
        mode,
        purge_manifest_id,
    }))
}

async fn insert_purge_manifest(
    tx: &Transaction<'_>,
    organization_id: &str,
    storage_provider: &str,
    storage_key: &str,
    preview_storage_key: Option<&str>,
    thumbnail_storage_key: Option<&str>,
    available_at: PrimitiveDateTime,
) -> ApiResult<String> {
    let manifest_id = generate_id("pmnf_")?;
    tx.execute(
        r#"INSERT INTO "PatientFilePurgeManifest"
            ("id", "organizationId", "storageProvider", "storageKey",
             "previewStorageKey", "thumbnailStorageKey", "state",
             "availableAt", "createdAt", "updatedAt")
           VALUES ($1, $2, $3, $4, $5, $6, 'PENDING', $7, $7, $7)"#,
        &[
            &manifest_id,
            &organization_id,
            &storage_provider,
            &storage_key,
            &preview_storage_key,
            &thumbnail_storage_key,
            &available_at,
        ],
    )
    .await?;
    Ok(manifest_id)
}
