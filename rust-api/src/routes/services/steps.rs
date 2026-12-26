use super::access::{ServiceMutationResponse, parse_optional_positive_int, require_service_write};
use crate::AppState;
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, to_utc_primitive,
    write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{FlexibleNumber, MAX_NAME_LEN, MAX_NOTE_LEN, optional_text, required_text};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::json;
use time::{OffsetDateTime, PrimitiveDateTime};
use tokio_postgres::Transaction;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddServiceStepRequest {
    pub service_id: String,
    pub name: String,
    pub description: Option<String>,
    pub default_progress: Option<FlexibleNumber>,
    pub expected_minutes: Option<FlexibleNumber>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateServiceStepRequest {
    pub step_id: String,
    pub name: String,
    pub description: Option<String>,
    pub default_progress: Option<FlexibleNumber>,
    pub expected_minutes: Option<FlexibleNumber>,
}

pub async fn add_service_step(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<AddServiceStepRequest>,
) -> ApiResult<(StatusCode, Json<ServiceMutationResponse>)> {
    require_service_write(&auth)?;

    let service_id = required_text(&payload.service_id, 128, "serviceId is required.")?;
    let name = required_text(&payload.name, MAX_NAME_LEN, "Step name is required.")?;
    let description = optional_text(
        payload.description.as_deref(),
        MAX_NOTE_LEN,
        "Step description is too long.",
    )?;
    let default_progress = parse_optional_positive_int(payload.default_progress.as_ref());
    let expected_minutes = parse_optional_positive_int(payload.expected_minutes.as_ref());

    if let Some(p) = default_progress
        && p > 100
    {
        return Err(ApiError::BadRequest("defaultProgress cannot exceed 100."));
    }

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("service_catalog_item", &service_id)]).await?;

    let service_exists = tx
        .query_opt(
            r#"SELECT "id"
               FROM "ServiceCatalogItem"
               WHERE "id" = $1
                 AND "organizationId" = $2
               FOR UPDATE"#,
            &[&service_id, org_id],
        )
        .await?
        .is_some();
    if !service_exists {
        return Err(ApiError::NotFound);
    }

    let step_id = generate_id("sstep_")?;
    let temp_sequence: i32 = 10_000;
    tx.execute(
        r#"INSERT INTO "ServiceStep"
            ("id", "organizationId", "serviceId", "sequence", "name",
             "description", "defaultProgress", "expectedMinutes", "createdAt", "updatedAt")
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $9)"#,
        &[
            &step_id,
            org_id,
            &service_id,
            &temp_sequence,
            &name,
            &description,
            &default_progress,
            &expected_minutes,
            &now_p,
        ],
    )
    .await?;

    reorder_service_steps(&tx, &service_id, now_p).await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "service.step_added",
            entity_type: "ServiceCatalogItem",
            entity_id: Some(&service_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "stepId": step_id,
                "name": name,
                "defaultProgress": default_progress,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(ServiceMutationResponse {
            ok: true,
            id: step_id,
            code: None,
            status: None,
            retired: None,
            deleted: None,
        }),
    ))
}

pub async fn update_service_step(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateServiceStepRequest>,
) -> ApiResult<Json<ServiceMutationResponse>> {
    require_service_write(&auth)?;

    let step_id = required_text(&payload.step_id, 128, "stepId is required.")?;
    let name = required_text(&payload.name, MAX_NAME_LEN, "Step name is required.")?;
    let description = optional_text(
        payload.description.as_deref(),
        MAX_NOTE_LEN,
        "Step description is too long.",
    )?;
    let default_progress = parse_optional_positive_int(payload.default_progress.as_ref());
    let expected_minutes = parse_optional_positive_int(payload.expected_minutes.as_ref());

    if let Some(p) = default_progress
        && p > 100
    {
        return Err(ApiError::BadRequest("defaultProgress cannot exceed 100."));
    }

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let step_row = tx
        .query_opt(
            r#"SELECT "id", "serviceId"
               FROM "ServiceStep"
               WHERE "id" = $1
                 AND "organizationId" = $2"#,
            &[&step_id, org_id],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_step_id: String = step_row.get(0);
    let service_id: String = step_row.get(1);

    lock_resources_ordered(&tx, &[("service_catalog_item", &service_id)]).await?;

    // Lock parent service to serialize concurrent step reorders.
    let _parent = tx
        .query_opt(
            r#"SELECT "id"
               FROM "ServiceCatalogItem"
               WHERE "id" = $1
                 AND "organizationId" = $2
               FOR UPDATE"#,
            &[&service_id, org_id],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    tx.execute(
        r#"UPDATE "ServiceStep"
           SET "name" = $1,
               "description" = $2,
               "defaultProgress" = $3,
               "expectedMinutes" = $4,
               "updatedAt" = $5
           WHERE "id" = $6
             AND "organizationId" = $7"#,
        &[
            &name,
            &description,
            &default_progress,
            &expected_minutes,
            &now_p,
            &found_step_id,
            org_id,
        ],
    )
    .await?;

    reorder_service_steps(&tx, &service_id, now_p).await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "service.step_updated",
            entity_type: "ServiceStep",
            entity_id: Some(&found_step_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "serviceId": service_id,
                "name": name,
                "defaultProgress": default_progress,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(ServiceMutationResponse {
        ok: true,
        id: found_step_id,
        code: None,
        status: None,
        retired: None,
        deleted: None,
    }))
}

struct StepSortRow {
    id: String,
    sequence: i32,
    default_progress: Option<i32>,
    created_at: PrimitiveDateTime,
}

async fn reorder_service_steps(
    tx: &Transaction<'_>,
    service_id: &str,
    now_p: PrimitiveDateTime,
) -> ApiResult<()> {
    let rows = tx
        .query(
            r#"SELECT "id", "sequence", "defaultProgress", "createdAt"
               FROM "ServiceStep"
               WHERE "serviceId" = $1"#,
            &[&service_id],
        )
        .await?;

    let mut steps: Vec<StepSortRow> = rows
        .into_iter()
        .map(|r| StepSortRow {
            id: r.get(0),
            sequence: r.get(1),
            default_progress: r.get(2),
            created_at: r.get(3),
        })
        .collect();

    steps.sort_by(|left, right| {
        let lp = left.default_progress.unwrap_or(i32::MAX);
        let rp = right.default_progress.unwrap_or(i32::MAX);
        lp.cmp(&rp)
            .then(left.sequence.cmp(&right.sequence))
            .then(left.created_at.cmp(&right.created_at))
    });

    // Stage to negative sequence numbers to avoid transient unique sequence collisions.
    for (index, step) in steps.iter().enumerate() {
        let staged = -(i32::try_from(index).unwrap_or(0) + 1);
        tx.execute(
            r#"UPDATE "ServiceStep"
               SET "sequence" = $1, "updatedAt" = $2
               WHERE "id" = $3"#,
            &[&staged, &now_p, &step.id],
        )
        .await?;
    }

    for (index, step) in steps.iter().enumerate() {
        let final_seq = i32::try_from(index).unwrap_or(0) + 1;
        tx.execute(
            r#"UPDATE "ServiceStep"
               SET "sequence" = $1, "updatedAt" = $2
               WHERE "id" = $3"#,
            &[&final_seq, &now_p, &step.id],
        )
        .await?;
    }

    Ok(())
}
