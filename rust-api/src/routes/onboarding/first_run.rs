use super::passwords::{
    MAX_PASSWORD_LEN, MIN_SIGNUP_PASSWORD_LEN, hash_password_async, is_valid_email,
};
use super::provisioning::{
    WorkspaceCreationInput, WorkspaceProvisionError, create_organization_workspace_tx,
    issue_provisioned_session_response,
};
use crate::AppState;
use crate::error::{ApiError, ApiResult};
use crate::input::{MAX_NAME_LEN, MAX_TITLE_LEN};
use crate::security::extract_client_ip;
use crate::tenant_slug::{is_valid_tenant_slug, slugify};
use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use serde::Deserialize;
use zeroize::Zeroizing;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupInitialRequest {
    pub organization_name: String,
    pub clinic_name: String,
    pub city: String,
    pub address: String,
    pub owner_full_name: String,
    pub owner_email: String,
    pub password: String,
    pub password_confirmation: String,
}

pub async fn setup_initial_action(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<SetupInitialRequest>,
) -> ApiResult<Response> {
    if deployment_mode() != "self-hosted" {
        return Err(ApiError::Forbidden);
    }

    let organization_name = payload.organization_name.trim().to_owned();
    let clinic_name = payload.clinic_name.trim().to_owned();
    let city = payload.city.trim().to_owned();
    let address = payload.address.trim().to_owned();
    let owner_full_name = payload.owner_full_name.trim().to_owned();
    let owner_email = payload.owner_email.trim().to_lowercase();
    let password = Zeroizing::new(payload.password);
    let password_confirmation = Zeroizing::new(payload.password_confirmation);

    let slug = slugify(&organization_name);
    validate_initial_setup_input(
        &organization_name,
        &clinic_name,
        &city,
        &address,
        &owner_full_name,
        &owner_email,
        &slug,
        &password,
        &password_confirmation,
    )?;

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let mut db = state.pool.get().await?;

    let existing_counts = db
        .query_one(
            r#"SELECT
                   (SELECT COUNT(*) FROM "Organization")::bigint,
                   (SELECT COUNT(*) FROM "User")::bigint"#,
            &[],
        )
        .await?;
    let org_count: i64 = existing_counts.get(0);
    let user_count: i64 = existing_counts.get(1);
    if org_count > 0 || user_count > 0 {
        return Err(ApiError::Conflict(
            "Initial setup has already been completed.",
        ));
    }

    let password_hash = hash_password_async(password).await?;

    let tx = db.transaction().await?;
    let res = create_organization_workspace_tx(
        &tx,
        WorkspaceCreationInput {
            org_name: &organization_name,
            slug: &slug,
            owner_email: &owner_email,
            owner_full_name: &owner_full_name,
            password_hash: &password_hash,
            clinic_name: &clinic_name,
            city: &city,
            address: &address,
            is_demo: false,
            demo_expires_at: None,
            trial_ends_at: None,
            seed_demo_data: false,
            require_empty_database: true,
            ip_address: client_ip.as_deref(),
        },
    )
    .await;

    let workspace = match res {
        Ok(ws) => {
            tx.commit().await?;
            ws
        }
        Err(WorkspaceProvisionError::AlreadyInitialized) => {
            return Err(ApiError::Conflict(
                "Initial setup has already been completed.",
            ));
        }
        Err(WorkspaceProvisionError::EmailConflict) => {
            return Err(ApiError::Conflict(
                "An account already exists for this email.",
            ));
        }
        Err(WorkspaceProvisionError::SlugConflict) => {
            return Err(ApiError::Conflict("Organization slug is already in use."));
        }
        Err(WorkspaceProvisionError::Api(err)) => {
            return Err(err);
        }
    };

    issue_provisioned_session_response(&state, &mut db, &headers, client_ip.as_deref(), workspace)
        .await
}

fn deployment_mode() -> &'static str {
    deployment_mode_from(|k| std::env::var(k).ok())
}

pub(super) fn deployment_mode_from<F: Fn(&str) -> Option<String>>(lookup: F) -> &'static str {
    match lookup("DEPLOYMENT_MODE").as_deref().map(str::trim) {
        Some("self-hosted") => "self-hosted",
        _ => "hosted",
    }
}

#[allow(clippy::too_many_arguments)]
fn validate_initial_setup_input(
    organization_name: &str,
    clinic_name: &str,
    city: &str,
    address: &str,
    owner_full_name: &str,
    owner_email: &str,
    slug: &str,
    password: &str,
    password_confirmation: &str,
) -> ApiResult<()> {
    if organization_name.is_empty()
        || organization_name.chars().count() > MAX_NAME_LEN
        || clinic_name.is_empty()
        || clinic_name.chars().count() > MAX_NAME_LEN
        || city.is_empty()
        || city.chars().count() > 120
        || address.is_empty()
        || address.chars().count() > MAX_TITLE_LEN
        || owner_full_name.is_empty()
        || owner_full_name.chars().count() > MAX_NAME_LEN
        || !is_valid_email(owner_email)
        || !is_valid_tenant_slug(slug)
    {
        return Err(ApiError::BadRequest("Invalid initial setup details."));
    }
    if password.len() < MIN_SIGNUP_PASSWORD_LEN || password.len() > MAX_PASSWORD_LEN {
        return Err(ApiError::BadRequest(
            "Password must be at least 12 characters.",
        ));
    }
    if password != password_confirmation {
        return Err(ApiError::BadRequest(
            "Password confirmation does not match.",
        ));
    }
    Ok(())
}
