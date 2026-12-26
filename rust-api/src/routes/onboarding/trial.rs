use super::first_run::deployment_mode_from;
use super::passwords::{
    MAX_PASSWORD_LEN, MIN_SIGNUP_PASSWORD_LEN, hash_password_async, is_valid_email, random_hex,
};
use super::provisioning::{
    ProvisionedWorkspace, WorkspaceCreationInput, WorkspaceProvisionError,
    create_organization_workspace_tx, issue_provisioned_session_response,
};
use super::rate_limit::consume_persistent_rate_limit;
use crate::AppState;
use crate::error::{ApiError, ApiResult};
use crate::input::MAX_NAME_LEN;
use crate::security::extract_client_ip;
use crate::tenant_slug::{is_valid_tenant_slug, slugify};
use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use serde::Deserialize;
use time::{Duration, OffsetDateTime};
use zeroize::Zeroizing;

const TRIAL_DURATION_DAYS: i64 = 30;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignupTrialRequest {
    pub clinic_name: String,
    pub city: String,
    pub owner_full_name: String,
    pub owner_email: String,
    pub password: String,
    pub password_confirmation: String,
}

pub async fn signup_trial_action(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<SignupTrialRequest>,
) -> ApiResult<Response> {
    if !trial_signup_enabled() {
        return Err(ApiError::Forbidden);
    }

    let clinic_name = payload.clinic_name.trim().to_owned();
    let city = payload.city.trim().to_owned();
    let owner_full_name = payload.owner_full_name.trim().to_owned();
    let owner_email = payload.owner_email.trim().to_lowercase();
    let password = Zeroizing::new(payload.password);
    let password_confirmation = Zeroizing::new(payload.password_confirmation);

    validate_trial_signup_input(
        &clinic_name,
        &city,
        &owner_full_name,
        &owner_email,
        &password,
        &password_confirmation,
    )?;

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let ip_key = client_ip.as_deref().unwrap_or("direct");

    let mut db = state.pool.get().await?;
    consume_persistent_rate_limit(&db, "trial-signup", ip_key, 3, 86_400).await?;

    if state.config.is_super_admin_email(&owner_email) {
        return Err(ApiError::Conflict(
            "An account already exists for this email.",
        ));
    }

    let existing_user = db
        .query_opt(
            r#"SELECT "id" FROM "User" WHERE "email" = $1"#,
            &[&owner_email],
        )
        .await?;
    if existing_user.is_some() {
        return Err(ApiError::Conflict(
            "An account already exists for this email.",
        ));
    }

    let password_hash = hash_password_async(password).await?;
    let now_dt = OffsetDateTime::now_utc();
    let trial_ends_at = now_dt + Duration::days(TRIAL_DURATION_DAYS);

    let mut created: Option<ProvisionedWorkspace> = None;
    for _attempt in 0..3 {
        let slug = generate_trial_slug(&clinic_name)?;
        let tx = db.transaction().await?;
        let res = create_organization_workspace_tx(
            &tx,
            WorkspaceCreationInput {
                org_name: &clinic_name,
                slug: &slug,
                owner_email: &owner_email,
                owner_full_name: &owner_full_name,
                password_hash: &password_hash,
                clinic_name: &clinic_name,
                city: &city,
                address: "Chưa cập nhật",
                is_demo: false,
                demo_expires_at: None,
                trial_ends_at: Some(trial_ends_at),
                seed_demo_data: false,
                require_empty_database: false,
                ip_address: client_ip.as_deref(),
            },
        )
        .await;

        match res {
            Ok(ws) => {
                tx.commit().await?;
                created = Some(ws);
                break;
            }
            Err(WorkspaceProvisionError::EmailConflict) => {
                return Err(ApiError::Conflict(
                    "An account already exists for this email.",
                ));
            }
            Err(WorkspaceProvisionError::SlugConflict) => {
                continue;
            }
            Err(WorkspaceProvisionError::AlreadyInitialized) => {
                return Err(ApiError::Conflict("Workspace already initialized."));
            }
            Err(WorkspaceProvisionError::Api(err)) => {
                return Err(err);
            }
        }
    }

    let Some(workspace) = created else {
        return Err(ApiError::ServiceUnavailable);
    };

    issue_provisioned_session_response(&state, &mut db, &headers, client_ip.as_deref(), workspace)
        .await
}

fn trial_signup_enabled() -> bool {
    trial_signup_enabled_from(|k| std::env::var(k).ok())
}

pub(super) fn trial_signup_enabled_from<F: Fn(&str) -> Option<String>>(lookup: F) -> bool {
    if let Some(explicit) = lookup("TRIAL_SIGNUP_ENABLED")
        .map(|v| v.trim().to_lowercase())
        .filter(|v| !v.is_empty())
    {
        return matches!(explicit.as_str(), "1" | "true" | "yes");
    }
    deployment_mode_from(lookup) == "hosted"
}

pub(super) fn validate_trial_signup_input(
    clinic_name: &str,
    city: &str,
    owner_full_name: &str,
    owner_email: &str,
    password: &str,
    password_confirmation: &str,
) -> ApiResult<()> {
    if clinic_name.chars().count() < 2
        || clinic_name.chars().count() > MAX_NAME_LEN
        || city.chars().count() < 2
        || city.chars().count() > 120
        || owner_full_name.chars().count() < 2
        || owner_full_name.chars().count() > MAX_NAME_LEN
        || !is_valid_email(owner_email)
    {
        return Err(ApiError::BadRequest("Invalid trial signup details."));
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

fn generate_trial_slug(clinic_name: &str) -> ApiResult<String> {
    let base_full = slugify(clinic_name);
    let base: String = base_full
        .chars()
        .take(30)
        .collect::<String>()
        .trim_end_matches('-')
        .to_owned();
    let effective_base = if base.is_empty() {
        "phong-kham".to_owned()
    } else {
        base
    };
    let suffix = random_hex(3)?;
    let candidate = format!("{effective_base}-{suffix}");
    if is_valid_tenant_slug(&candidate) {
        Ok(candidate)
    } else {
        Ok(format!("clinic-{}", random_hex(6)?))
    }
}
