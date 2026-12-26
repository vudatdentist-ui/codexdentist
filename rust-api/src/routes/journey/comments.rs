use crate::AppState;
use crate::access::find_accessible_patient;
use crate::db::{AuditLogEntry, database_actor_id, generate_id, to_utc_primitive, write_audit_log};
use crate::error::{ApiError, ApiResult};
use crate::input::non_empty;
use crate::permissions::{ActionKey, ViewKey};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use crate::uploads::{
    PatientFileDetails, PatientFileOwner, StagedPatientFile, Submission,
    commit_staged_patient_file, ensure_uploads_allowed, release_failed_upload, stage_patient_file,
    storage_root,
};
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use time::OffsetDateTime;

const MAX_JOURNEY_COMMENT_FILES: usize = 10;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateJourneyCommentRequest {
    pub patient_id: String,
    pub body: Option<String>,
    #[serde(default)]
    pub patient_file_ids: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateJourneyCommentResponse {
    pub ok: bool,
    pub comment_id: String,
    pub patient_id: String,
    pub patient_file_ids: Vec<String>,
}

/// POST /api/v1/journey/comments
pub async fn create_journey_comment(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    submission: Submission<CreateJourneyCommentRequest>,
) -> ApiResult<(StatusCode, Json<CreateJourneyCommentResponse>)> {
    auth.require_view(ViewKey::Journey)?;
    auth.require_action(ActionKey::PatientUpdate)?;

    let Submission {
        data: payload,
        files,
    } = submission;

    let patient_id = payload.patient_id.trim().to_owned();
    let body = non_empty(payload.body.as_deref()).map(str::to_owned);
    let mut file_ids: Vec<String> = Vec::new();
    for raw_id in payload.patient_file_ids {
        let trimmed = raw_id.trim();
        if !trimmed.is_empty() && !file_ids.iter().any(|existing| existing == trimmed) {
            file_ids.push(trimmed.to_owned());
        }
    }

    if patient_id.is_empty() || (body.is_none() && file_ids.is_empty() && files.is_empty()) {
        return Err(ApiError::BadRequest(
            "Patient ID and either comment body or attachments are required.",
        ));
    }
    if file_ids.len() + files.len() > MAX_JOURNEY_COMMENT_FILES {
        return Err(ApiError::BadRequest(
            "A journey comment can attach at most 10 files.",
        ));
    }

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let mut db = state.pool.get().await?;

    let mut staged = Vec::with_capacity(files.len());
    if !files.is_empty() {
        ensure_uploads_allowed(&db, &auth).await?;
        let root = storage_root(&state)?;
        let tx = db.transaction().await?;
        let patient = find_accessible_patient(&tx, &auth, &patient_id)
            .await?
            .ok_or(ApiError::NotFound)?;
        tx.rollback().await?;
        for file in files {
            let owner = PatientFileOwner {
                organization_id: &auth.session.organization_id,
                clinic_id: &patient.clinic_id,
                patient_id: &patient.id,
                uploaded_by_id: actor_id,
            };
            match stage_patient_file(&db, &root, owner, file).await {
                Ok(file) => staged.push(file),
                Err(err) => {
                    release_staged_files(&db, &staged, "patient-file-object-write-failed").await;
                    return Err(err);
                }
            }
        }
    }

    let saved = save_journey_comment(
        &mut db,
        &auth,
        NewJourneyComment {
            patient_id: &patient_id,
            body,
            file_ids,
            staged: &staged,
            client_ip: client_ip.as_deref(),
        },
    )
    .await;
    match saved {
        Ok(response) => Ok((StatusCode::CREATED, Json(response))),
        Err(err) => {
            // Never unlink here: the commit may have succeeded with only its reply
            // lost, and cleanup deletes an object only while its stage is uncommitted.
            release_staged_files(&db, &staged, "patient-file-domain-commit-failed").await;
            Err(err)
        }
    }
}

async fn release_staged_files(
    db: &deadpool_postgres::Object,
    staged: &[StagedPatientFile],
    error_code: &str,
) {
    for file in staged {
        release_failed_upload(db, &file.stage_id, error_code).await;
    }
}

struct NewJourneyComment<'a> {
    patient_id: &'a str,
    body: Option<String>,
    file_ids: Vec<String>,
    staged: &'a [StagedPatientFile],
    client_ip: Option<&'a str>,
}

async fn save_journey_comment(
    db: &mut deadpool_postgres::Object,
    auth: &AuthContext,
    comment: NewJourneyComment<'_>,
) -> ApiResult<CreateJourneyCommentResponse> {
    let NewJourneyComment {
        patient_id,
        body,
        mut file_ids,
        staged,
        client_ip,
    } = comment;
    let actor_id = database_actor_id(&auth.session.user_id);
    let tx = db.transaction().await?;

    let patient = find_accessible_patient(&tx, auth, patient_id)
        .await?
        .ok_or(ApiError::NotFound)?;

    if !staged.is_empty() {
        let names: Vec<&str> = staged.iter().map(|file| file.file_name.as_str()).collect();
        let text = body.clone().unwrap_or_else(|| names.join(", "));
        let title: String = text.chars().take(80).collect();
        for file in staged {
            let owner = PatientFileOwner {
                organization_id: &auth.session.organization_id,
                clinic_id: &patient.clinic_id,
                patient_id: &patient.id,
                uploaded_by_id: actor_id,
            };
            let details = PatientFileDetails {
                category: "TIMELINE_COMMENT",
                title: &title,
                notes: Some(&text),
            };
            commit_staged_patient_file(&tx, owner, file, details).await?;
            file_ids.push(file.file_id.clone());
        }
    }

    struct AttachedFile {
        id: String,
        url: String,
        file_name: Option<String>,
        mime_type: Option<String>,
        size_bytes: Option<i32>,
        preview_url: Option<String>,
        thumbnail_url: Option<String>,
    }

    let mut attached_files: Vec<AttachedFile> = Vec::new();
    if !file_ids.is_empty() {
        let rows = tx
            .query(
                r#"SELECT "id", "url", "fileName", "mimeType", "sizeBytes",
                          "previewUrl", "thumbnailUrl"
                   FROM "PatientFile"
                   WHERE "id" = ANY($1)
                     AND "organizationId" = $2
                     AND "patientId" = $3"#,
                &[&file_ids, &auth.session.organization_id, &patient.id],
            )
            .await?;

        let mut by_id: HashMap<String, AttachedFile> = HashMap::with_capacity(rows.len());
        for row in rows {
            let id: String = row.get(0);
            by_id.insert(
                id.clone(),
                AttachedFile {
                    id,
                    url: row.get(1),
                    file_name: row.get(2),
                    mime_type: row.get(3),
                    size_bytes: row.get(4),
                    preview_url: row.get(5),
                    thumbnail_url: row.get(6),
                },
            );
        }

        for id in &file_ids {
            let Some(file) = by_id.remove(id) else {
                return Err(ApiError::NotFound);
            };
            attached_files.push(file);
        }
    }

    let comment_body = body.unwrap_or_else(|| {
        let names: Vec<&str> = attached_files
            .iter()
            .filter_map(|f| f.file_name.as_deref())
            .filter(|n| !n.is_empty())
            .collect();
        if names.is_empty() {
            "File đính kèm".to_owned()
        } else {
            names.join(", ")
        }
    });

    let first = attached_files.first();
    let comment_id = generate_id("jcmt_")?;
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    tx.execute(
        r#"INSERT INTO "JourneyComment"
            ("id", "organizationId", "clinicId", "patientId", "authorId",
             "body", "attachmentUrl", "attachmentName", "attachmentMime",
             "patientFileId", "createdAt", "updatedAt")
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $11)"#,
        &[
            &comment_id,
            &auth.session.organization_id,
            &patient.clinic_id,
            &patient.id,
            &actor_id,
            &comment_body,
            &first.map(|f| f.url.as_str()),
            &first.and_then(|f| f.file_name.as_deref()),
            &first.and_then(|f| f.mime_type.as_deref()),
            &first.map(|f| f.id.as_str()),
            &now_p,
        ],
    )
    .await?;

    for (index, file) in attached_files.iter().enumerate() {
        let attachment_id = generate_id("jatt_")?;
        let sort_order = i32::try_from(index).unwrap_or(0);
        tx.execute(
            r#"INSERT INTO "JourneyCommentAttachment"
                ("id", "commentId", "patientFileId", "url", "name", "mimeType",
                 "sizeBytes", "previewUrl", "thumbnailUrl", "sortOrder", "createdAt")
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)"#,
            &[
                &attachment_id,
                &comment_id,
                &file.id,
                &file.url,
                &file.file_name,
                &file.mime_type,
                &file.size_bytes,
                &file.preview_url,
                &file.thumbnail_url,
                &sort_order,
                &now_p,
            ],
        )
        .await?;
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: "journey.comment_created",
            entity_type: "JourneyComment",
            entity_id: Some(&comment_id),
            ip_address: client_ip,
            metadata: Some(json!({
                "patientId": patient.id,
                "patientFileIds": file_ids,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(CreateJourneyCommentResponse {
        ok: true,
        comment_id,
        patient_id: patient.id,
        patient_file_ids: file_ids,
    })
}
