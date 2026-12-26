use super::clinics::require_manage_clinics;
use super::invitations::{
    PasswordSetupInput, create_password_setup_artifacts_tx, hash_random_initial_password,
    normalize_email,
};
use super::responses::ActionMutationResponse;
use super::staff_access::can_assign_staff_roles;
use crate::AppState;
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, map_unique_violation, to_utc_primitive,
    write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{
    FlexibleBool, MAX_EMAIL_LEN, MAX_ID_LEN, MAX_NAME_LEN, MAX_PHONE_LEN, MAX_TEXT_LEN,
    optional_text, required_text,
};
use crate::notification_delivery::{CredentialDelivery, deliver_credential_now};
use crate::permissions::AppRole;
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::json;
use time::OffsetDateTime;
use tokio_postgres::Transaction;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateChainRequest {
    pub name: String,
    pub legal_name: Option<String>,
    pub brand_name: Option<String>,
    pub tax_code: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub website: Option<String>,
    pub specialty: Option<String>,
    pub owner_mode: Option<String>,
    pub owner_user_id: Option<String>,
    pub owner_full_name: Option<String>,
    pub owner_email: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateChainRequest {
    pub chain_id: String,
    pub name: String,
    pub legal_name: Option<String>,
    pub brand_name: Option<String>,
    pub tax_code: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub website: Option<String>,
    pub specialty: Option<String>,
    pub owner_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToggleChainStatusRequest {
    pub chain_id: String,
    pub active: FlexibleBool,
}

pub async fn create_chain(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateChainRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    require_manage_clinics(&auth)?;

    let name = required_text(&payload.name, MAX_NAME_LEN, "Chain name is required.")?;
    let legal_name = optional_text(
        payload.legal_name.as_deref(),
        MAX_NAME_LEN,
        "legalName is too long.",
    )?;
    let brand_name = optional_text(
        payload.brand_name.as_deref(),
        MAX_NAME_LEN,
        "brandName is too long.",
    )?;
    let tax_code = optional_text(payload.tax_code.as_deref(), 64, "taxCode is too long.")?;
    let phone = optional_text(
        payload.phone.as_deref(),
        MAX_PHONE_LEN,
        "phone is too long.",
    )?;
    let email = optional_text(
        payload.email.as_deref(),
        MAX_EMAIL_LEN,
        "email is too long.",
    )?;
    let website = optional_text(
        payload.website.as_deref(),
        MAX_TEXT_LEN,
        "website is too long.",
    )?;
    let specialty = optional_text(payload.specialty.as_deref(), 64, "specialty is too long.")?
        .unwrap_or_else(|| "DENTAL".to_owned());
    let owner_mode = optional_text(payload.owner_mode.as_deref(), 32, "ownerMode is invalid.")?
        .unwrap_or_else(|| "none".to_owned());
    let owner_user_id = optional_text(
        payload.owner_user_id.as_deref(),
        MAX_ID_LEN,
        "ownerUserId is too long.",
    )?;
    let owner_full_name = optional_text(
        payload.owner_full_name.as_deref(),
        MAX_NAME_LEN,
        "ownerFullName is too long.",
    )?;
    let owner_email = match payload.owner_email.as_deref().map(str::trim) {
        Some(raw) if !raw.is_empty() => Some(normalize_email(raw)?),
        _ => None,
    };

    let is_super_admin = auth.is_platform_operator(&state.config);
    let new_owner_hash = if owner_mode == "new" {
        if !can_assign_staff_roles(&auth, is_super_admin, &[AppRole::AreaManager]) {
            return Err(ApiError::Forbidden);
        }
        if owner_full_name.is_none() || owner_email.is_none() {
            return Err(ApiError::BadRequest(
                "ownerFullName and ownerEmail are required when creating a new chain owner.",
            ));
        }
        Some(hash_random_initial_password().await?)
    } else {
        None
    };

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let mut resolved_owner_id: Option<String> = None;
    let mut setup_email_out: Option<String> = None;
    let mut setup_delivery: Option<CredentialDelivery> = None;

    if owner_mode == "existing"
        && let Some(ref candidate_id) = owner_user_id
    {
        let valid_owner = find_chain_owner_candidate(&tx, org_id, candidate_id).await?;
        if valid_owner.is_none() {
            return Err(ApiError::BadRequest("Invalid chain owner user."));
        }
        resolved_owner_id = valid_owner;
    } else if owner_mode == "new"
        && let (Some(full_name), Some(o_email), Some(pwd_hash)) =
            (&owner_full_name, &owner_email, &new_owner_hash)
    {
        let exists = tx
            .query_opt(r#"SELECT "id" FROM "User" WHERE "email" = $1"#, &[o_email])
            .await?
            .is_some();
        if exists {
            return Err(ApiError::Conflict(
                "An account with this email already exists.",
            ));
        }

        let new_uid = generate_id("usr_")?;
        tx.execute(
            r#"INSERT INTO "User"
                ("id", "organizationId", "email", "fullName", "passwordHash", "role",
                 "active", "operationalStatus", "mustChangePassword", "createdAt", "updatedAt")
               VALUES (
                 $1, $2, $3, $4, $5, 'AREA_MANAGER'::"UserRole",
                 true, 'READY', true, $6, $6
               )"#,
            &[&new_uid, org_id, o_email, full_name, pwd_hash, &now_p],
        )
        .await
        .map_err(|err| map_unique_violation(err, "An account with this email already exists."))?;

        let ra_id = generate_id("ura_")?;
        tx.execute(
            r#"INSERT INTO "UserRoleAssignment"
                ("id", "organizationId", "userId", "clinicId", "scopeKey", "role",
                 "active", "createdAt", "updatedAt")
               VALUES ($1, $2, $3, NULL, 'GLOBAL', 'AREA_MANAGER'::"UserRole", true, $4, $4)"#,
            &[&ra_id, org_id, &new_uid, &now_p],
        )
        .await?;

        let clinic_for_notif = auth
            .session
            .active_clinic_id
            .as_deref()
            .or_else(|| auth.accessible_clinic_ids.first().map(String::as_str));

        let delivery = create_password_setup_artifacts_tx(
            &tx,
            PasswordSetupInput {
                organization_id: org_id,
                user_id: &new_uid,
                created_by_id: actor_id,
                email: o_email,
                full_name,
                clinic_id: clinic_for_notif,
                app_base_url: &state.config.app_base_url,
                is_production: state.config.is_production,
            },
        )
        .await?;

        setup_delivery = Some(delivery);
        resolved_owner_id = Some(new_uid);
        setup_email_out = Some(o_email.clone());
    }

    let chain_id = generate_id("chain_")?;
    tx.execute(
        r#"INSERT INTO "Chain"
            ("id", "organizationId", "ownerId", "name", "legalName", "brandName",
             "taxCode", "phone", "email", "website", "specialty", "active",
             "createdAt", "updatedAt")
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, true, $12, $12)"#,
        &[
            &chain_id,
            org_id,
            &resolved_owner_id,
            &name,
            &legal_name,
            &brand_name,
            &tax_code,
            &phone,
            &email,
            &website,
            &specialty,
            &now_p,
        ],
    )
    .await
    .map_err(|err| map_unique_violation(err, "A chain with this name already exists."))?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "chain.created",
            entity_type: "Chain",
            entity_id: Some(&chain_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "name": name,
                "specialty": specialty,
                "ownerId": resolved_owner_id,
            })),
        },
    )
    .await?;

    tx.commit().await?;
    drop(db);
    let delivery_status = match setup_delivery {
        Some(delivery) => Some(deliver_credential_now(&state, delivery).await.to_owned()),
        None => None,
    };

    Ok((
        StatusCode::CREATED,
        Json(ActionMutationResponse {
            ok: true,
            id: chain_id,
            status: delivery_status,
            active: Some(true),
            domain: None,
            setup_email: setup_email_out,
            patient_id: None,
            created_count: None,
        }),
    ))
}

pub async fn update_chain(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateChainRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    require_manage_clinics(&auth)?;

    let chain_id = required_text(&payload.chain_id, MAX_ID_LEN, "chainId is required.")?;
    let name = required_text(&payload.name, MAX_NAME_LEN, "Chain name is required.")?;
    let legal_name = optional_text(
        payload.legal_name.as_deref(),
        MAX_NAME_LEN,
        "legalName is too long.",
    )?;
    let brand_name = optional_text(
        payload.brand_name.as_deref(),
        MAX_NAME_LEN,
        "brandName is too long.",
    )?;
    let tax_code = optional_text(payload.tax_code.as_deref(), 64, "taxCode is too long.")?;
    let phone = optional_text(
        payload.phone.as_deref(),
        MAX_PHONE_LEN,
        "phone is too long.",
    )?;
    let email = optional_text(
        payload.email.as_deref(),
        MAX_EMAIL_LEN,
        "email is too long.",
    )?;
    let website = optional_text(
        payload.website.as_deref(),
        MAX_TEXT_LEN,
        "website is too long.",
    )?;
    let specialty = optional_text(payload.specialty.as_deref(), 64, "specialty is too long.")?
        .unwrap_or_else(|| "DENTAL".to_owned());
    let owner_id_input = optional_text(
        payload.owner_id.as_deref(),
        MAX_ID_LEN,
        "ownerId is too long.",
    )?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let exists = tx
        .query_opt(
            r#"SELECT "id" FROM "Chain" WHERE "id" = $1 AND "organizationId" = $2"#,
            &[&chain_id, org_id],
        )
        .await?
        .is_some();
    if !exists {
        return Err(ApiError::NotFound);
    }

    let resolved_owner_id = if let Some(ref oid) = owner_id_input {
        let valid = find_chain_owner_candidate(&tx, org_id, oid).await?;
        if valid.is_none() {
            return Err(ApiError::BadRequest("Invalid chain owner user."));
        }
        valid
    } else {
        None
    };

    tx.execute(
        r#"UPDATE "Chain"
           SET "ownerId" = $1, "name" = $2, "legalName" = $3, "brandName" = $4,
               "taxCode" = $5, "phone" = $6, "email" = $7, "website" = $8,
               "specialty" = $9, "updatedAt" = $10
           WHERE "id" = $11 AND "organizationId" = $12"#,
        &[
            &resolved_owner_id,
            &name,
            &legal_name,
            &brand_name,
            &tax_code,
            &phone,
            &email,
            &website,
            &specialty,
            &now_p,
            &chain_id,
            org_id,
        ],
    )
    .await
    .map_err(|err| map_unique_violation(err, "A chain with this name already exists."))?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "chain.updated",
            entity_type: "Chain",
            entity_id: Some(&chain_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "name": name,
                "specialty": specialty,
                "ownerId": resolved_owner_id,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse::id_only(chain_id)),
    ))
}

pub async fn toggle_chain_status(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<ToggleChainStatusRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    require_manage_clinics(&auth)?;

    let chain_id = required_text(&payload.chain_id, MAX_ID_LEN, "chainId is required.")?;
    let active = payload.active.as_bool();
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let updated = tx
        .query_opt(
            r#"UPDATE "Chain"
               SET "active" = $1, "updatedAt" = $2
               WHERE "id" = $3 AND "organizationId" = $4
               RETURNING "id""#,
            &[&active, &now_p, &chain_id, org_id],
        )
        .await?;
    if updated.is_none() {
        return Err(ApiError::NotFound);
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: if active {
                "chain.activated"
            } else {
                "chain.deactivated"
            },
            entity_type: "Chain",
            entity_id: Some(&chain_id),
            ip_address: client_ip.as_deref(),
            metadata: None,
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse {
            ok: true,
            id: chain_id,
            status: None,
            active: Some(active),
            domain: None,
            setup_email: None,
            patient_id: None,
            created_count: None,
        }),
    ))
}

async fn find_chain_owner_candidate(
    tx: &Transaction<'_>,
    org_id: &str,
    user_id: &str,
) -> ApiResult<Option<String>> {
    let row = tx
        .query_opt(
            r#"SELECT u."id"
               FROM "User" u
               WHERE u."id" = $1
                 AND u."organizationId" = $2
                 AND u."active" = true
                 AND (
                   u."role" IN ('OWNER'::"UserRole", 'AREA_MANAGER'::"UserRole")
                   OR EXISTS (
                     SELECT 1 FROM "UserRoleAssignment" ura
                     WHERE ura."userId" = u."id"
                       AND ura."active" = true
                       AND ura."role" IN ('OWNER'::"UserRole", 'AREA_MANAGER'::"UserRole")
                   )
                 )
               LIMIT 1"#,
            &[&user_id, &org_id],
        )
        .await?;
    Ok(row.map(|r| r.get(0)))
}
