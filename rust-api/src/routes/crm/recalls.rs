use super::leads::require_crm_write;
use super::recall_tasks::{RecallRequest, create_recall_tasks};
use crate::AppState;
use crate::db::database_actor_id;
use crate::error::ApiResult;
use crate::routes::settings::responses::ActionMutationResponse;
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};

pub async fn generate_crm_recall_tasks(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    require_crm_write(&auth)?;

    let org_id = &auth.session.organization_id;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    let created_count = create_recall_tasks(
        &tx,
        RecallRequest {
            organization_id: org_id,
            clinic_ids: &auth.accessible_clinic_ids,
            actor_id: database_actor_id(&auth.session.user_id),
            ip_address: client_ip.as_deref(),
        },
    )
    .await?;
    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse {
            ok: true,
            id: org_id.clone(),
            status: None,
            active: None,
            domain: None,
            setup_email: None,
            patient_id: None,
            created_count: Some(created_count),
        }),
    ))
}
