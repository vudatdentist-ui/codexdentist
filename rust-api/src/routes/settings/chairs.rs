use super::clinics::{find_scoped_clinic, require_manage_clinics};
use super::responses::ActionMutationResponse;
use crate::AppState;
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, map_unique_violation, to_utc_primitive,
    write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{FlexibleBool, MAX_ID_LEN, MAX_NAME_LEN, optional_text, required_text};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::json;
use time::OffsetDateTime;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateChairRequest {
    pub clinic_id: String,
    pub name: String,
    pub specialty: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateChairRequest {
    pub chair_id: String,
    pub clinic_id: String,
    pub name: String,
    pub specialty: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToggleChairStatusRequest {
    pub chair_id: String,
    pub clinic_id: String,
    pub active: FlexibleBool,
}

pub async fn create_chair(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateChairRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    require_manage_clinics(&auth)?;

    let clinic_id = required_text(&payload.clinic_id, MAX_ID_LEN, "clinicId is required.")?;
    let name = required_text(&payload.name, MAX_NAME_LEN, "Chair name is required.")?;
    let specialty = optional_text(
        payload.specialty.as_deref(),
        MAX_NAME_LEN,
        "specialty is too long.",
    )?;

    let is_super_admin = auth.is_platform_operator(&state.config);
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let scoped = find_scoped_clinic(&tx, &auth, is_super_admin, &clinic_id, false)
        .await?
        .ok_or(ApiError::NotFound)?;

    let chair_id = generate_id("chair_")?;
    tx.execute(
        r#"INSERT INTO "Chair"
            ("id", "clinicId", "name", "specialty", "active", "operationalStatus")
           VALUES ($1, $2, $3, $4, true, 'READY')"#,
        &[&chair_id, &scoped.id, &name, &specialty],
    )
    .await
    .map_err(|err| map_unique_violation(err, "A chair with this name already exists in clinic."))?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &scoped.organization_id,
            actor_id,
            action: "chair.created",
            entity_type: "Chair",
            entity_id: Some(&chair_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "clinicId": scoped.id,
                "name": name,
                "specialty": specialty,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(ActionMutationResponse::id_only(chair_id)),
    ))
}

pub async fn update_chair(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateChairRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    require_manage_clinics(&auth)?;

    let chair_id = required_text(&payload.chair_id, MAX_ID_LEN, "chairId is required.")?;
    let clinic_id = required_text(&payload.clinic_id, MAX_ID_LEN, "clinicId is required.")?;
    let name = required_text(&payload.name, MAX_NAME_LEN, "Chair name is required.")?;
    let specialty = optional_text(
        payload.specialty.as_deref(),
        MAX_NAME_LEN,
        "specialty is too long.",
    )?;

    let is_super_admin = auth.is_platform_operator(&state.config);
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let scoped = find_scoped_clinic(&tx, &auth, is_super_admin, &clinic_id, false)
        .await?
        .ok_or(ApiError::NotFound)?;

    let updated = tx
        .query_opt(
            r#"UPDATE "Chair"
               SET "name" = $1, "specialty" = $2
               WHERE "id" = $3 AND "clinicId" = $4
               RETURNING "id""#,
            &[&name, &specialty, &chair_id, &scoped.id],
        )
        .await
        .map_err(|err| {
            map_unique_violation(err, "A chair with this name already exists in clinic.")
        })?;
    if updated.is_none() {
        return Err(ApiError::NotFound);
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &scoped.organization_id,
            actor_id,
            action: "chair.updated",
            entity_type: "Chair",
            entity_id: Some(&chair_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "clinicId": scoped.id,
                "name": name,
                "specialty": specialty,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse::id_only(chair_id)),
    ))
}

pub async fn toggle_chair_status(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<ToggleChairStatusRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    require_manage_clinics(&auth)?;

    let chair_id = required_text(&payload.chair_id, MAX_ID_LEN, "chairId is required.")?;
    let clinic_id = required_text(&payload.clinic_id, MAX_ID_LEN, "clinicId is required.")?;
    let active = payload.active.as_bool();

    let is_super_admin = auth.is_platform_operator(&state.config);
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let scoped = find_scoped_clinic(&tx, &auth, is_super_admin, &clinic_id, false)
        .await?
        .ok_or(ApiError::NotFound)?;

    let updated = tx
        .query_opt(
            r#"UPDATE "Chair"
               SET "active" = $1,
                   "operationalStatus" = 'READY',
                   "operationalStatusUpdatedAt" = $2
               WHERE "id" = $3 AND "clinicId" = $4
               RETURNING "id""#,
            &[&active, &now_p, &chair_id, &scoped.id],
        )
        .await?;
    if updated.is_none() {
        return Err(ApiError::NotFound);
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &scoped.organization_id,
            actor_id,
            action: if active {
                "chair.activated"
            } else {
                "chair.deactivated"
            },
            entity_type: "Chair",
            entity_id: Some(&chair_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "clinicId": scoped.id })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse {
            ok: true,
            id: chair_id,
            status: None,
            active: Some(active),
            domain: None,
            setup_email: None,
            patient_id: None,
            created_count: None,
        }),
    ))
}
