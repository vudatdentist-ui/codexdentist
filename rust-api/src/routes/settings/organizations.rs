use super::invitations::{
    PasswordSetupInput, create_password_setup_artifacts_tx, hash_random_initial_password,
    normalize_email,
};
use super::responses::ActionMutationResponse;
use crate::AppState;
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, map_unique_violation, to_utc_primitive,
    write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{MAX_NAME_LEN, required_text};
use crate::notification_delivery::deliver_credential_now;
use crate::permissions::ViewKey;
use crate::routes::accounting::categories::ensure_accounting_categories;
use crate::routes::services::categories::add_service_categories;
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use crate::tenant_slug::is_valid_tenant_slug;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::json;
use time::OffsetDateTime;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateOrganizationRequest {
    pub name: String,
    pub slug: String,
    pub owner_full_name: String,
    pub owner_email: String,
}

pub async fn create_organization(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateOrganizationRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    auth.require_view(ViewKey::Settings)?;
    if !auth.is_platform_operator(&state.config) {
        return Err(ApiError::Forbidden);
    }

    let name = required_text(
        &payload.name,
        MAX_NAME_LEN,
        "Organization name is required.",
    )?;
    let slug = payload.slug.trim().to_lowercase();
    if !is_valid_tenant_slug(&slug) {
        return Err(ApiError::BadRequest(
            "Invalid or reserved organization slug.",
        ));
    }
    let owner_full_name = required_text(
        &payload.owner_full_name,
        MAX_NAME_LEN,
        "ownerFullName is required.",
    )?;
    let owner_email = normalize_email(&payload.owner_email)?;
    let domain = format!("{slug}.{}", state.config.app_root_domain);

    let password_hash = hash_random_initial_password().await?;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let existing_email = tx
        .query_opt(
            r#"SELECT "id" FROM "User" WHERE "email" = $1"#,
            &[&owner_email],
        )
        .await?
        .is_some();
    if existing_email {
        return Err(ApiError::Conflict(
            "An account with this email already exists.",
        ));
    }

    let org_id = generate_id("org_")?;
    tx.execute(
        r#"INSERT INTO "Organization"
            ("id", "name", "legalName", "slug", "primaryDomain", "locale",
             "isDemo", "createdAt", "updatedAt")
           VALUES ($1, $2, $2, $3, $4, 'vi-VN', false, $5, $5)"#,
        &[&org_id, &name, &slug, &domain, &now_p],
    )
    .await
    .map_err(|err| map_unique_violation(err, "Organization slug or domain already exists."))?;

    let owner_id = generate_id("usr_")?;
    tx.execute(
        r#"INSERT INTO "User"
            ("id", "organizationId", "email", "fullName", "passwordHash", "role",
             "active", "operationalStatus", "mustChangePassword", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5, 'OWNER'::"UserRole",
             true, 'READY', true, $6, $6
           )"#,
        &[
            &owner_id,
            &org_id,
            &owner_email,
            &owner_full_name,
            &password_hash,
            &now_p,
        ],
    )
    .await
    .map_err(|err| map_unique_violation(err, "An account with this email already exists."))?;

    let assignment_id = generate_id("ura_")?;
    tx.execute(
        r#"INSERT INTO "UserRoleAssignment"
            ("id", "organizationId", "userId", "clinicId", "scopeKey", "role",
             "active", "createdAt", "updatedAt")
           VALUES ($1, $2, $3, NULL, 'GLOBAL', 'OWNER'::"UserRole", true, $4, $4)"#,
        &[&assignment_id, &org_id, &owner_id, &now_p],
    )
    .await?;

    let setup_delivery = create_password_setup_artifacts_tx(
        &tx,
        PasswordSetupInput {
            organization_id: &org_id,
            user_id: &owner_id,
            created_by_id: None,
            email: &owner_email,
            full_name: &owner_full_name,
            clinic_id: None,
            app_base_url: &state.config.app_base_url,
            is_production: state.config.is_production,
        },
    )
    .await?;

    ensure_accounting_categories(&tx, &org_id, now_p).await?;
    add_service_categories(&tx, &org_id, now_p).await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: "organization.created",
            entity_type: "Organization",
            entity_id: Some(&org_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "domain": domain,
                "ownerEmail": owner_email,
                "slug": slug,
            })),
        },
    )
    .await?;

    tx.commit().await?;
    drop(db);
    let delivery_status = deliver_credential_now(&state, setup_delivery).await;

    Ok((
        StatusCode::CREATED,
        Json(ActionMutationResponse {
            ok: true,
            id: org_id,
            status: Some(delivery_status.to_owned()),
            active: Some(true),
            domain: Some(domain),
            setup_email: Some(owner_email),
            patient_id: None,
            created_count: None,
        }),
    ))
}
