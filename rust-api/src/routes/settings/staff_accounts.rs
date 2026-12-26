use super::clinics::find_scoped_clinic;
use super::invitations::{
    PasswordSetupInput, create_password_setup_artifacts_tx, hash_random_initial_password,
    normalize_email,
};
use super::responses::ActionMutationResponse;
use super::staff_access::{
    STAFF_ROLE_PRIORITY, ScopedUser, assert_can_manage_staff_target, can_assign_staff_roles,
    find_scoped_user,
};
use super::staff_profiles::default_employee_code;
use crate::AppState;
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, map_unique_violation,
    to_utc_primitive, write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{FlexibleBool, MAX_ID_LEN, MAX_NAME_LEN, optional_text, required_text};
use crate::notification_delivery::deliver_credential_now;
use crate::permissions::{ActionKey, AppRole, ViewKey, can_use_all_clinics};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashSet;
use time::OffsetDateTime;
use tokio_postgres::Transaction;

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum FlexibleStringList {
    List(Vec<String>),
    Single(String),
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateStaffRequest {
    pub full_name: String,
    pub email: String,
    pub title: Option<String>,
    pub clinic_id: String,
    #[serde(alias = "assignmentRole")]
    pub assignment_roles: FlexibleStringList,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateStaffPasswordSetupLinkRequest {
    pub user_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStaffRoleRequest {
    pub user_id: String,
    pub assignment_clinic_id: Option<String>,
    #[serde(alias = "assignmentRole")]
    pub assignment_roles: FlexibleStringList,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToggleStaffStatusRequest {
    pub user_id: String,
    pub active: FlexibleBool,
}

pub async fn create_staff(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateStaffRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    auth.require_view(ViewKey::Settings)?;
    auth.require_action(ActionKey::SettingsManage)?;

    let is_super_admin = auth.is_platform_operator(&state.config);
    let manages_all_clinics = can_use_all_clinics(auth.session.role_context());

    let full_name = required_text(&payload.full_name, MAX_NAME_LEN, "fullName is required.")?;
    let email = normalize_email(&payload.email)?;
    let title = optional_text(payload.title.as_deref(), MAX_NAME_LEN, "title is too long.")?;
    let clinic_id = required_text(&payload.clinic_id, MAX_ID_LEN, "clinicId is required.")?;
    let roles = parse_staff_profile_roles(&payload.assignment_roles)?;

    if !can_assign_staff_roles(&auth, is_super_admin, &roles) {
        return Err(ApiError::Forbidden);
    }
    if !manages_all_clinics
        && (!auth.accessible_clinic_ids.contains(&clinic_id)
            || roles.iter().any(|r| is_org_scoped_role(*r)))
    {
        return Err(ApiError::Forbidden);
    }

    let primary_role = primary_staff_role(&roles);
    let password_hash = hash_random_initial_password().await?;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let scoped_clinic = find_scoped_clinic(&tx, &auth, is_super_admin, &clinic_id, true)
        .await?
        .ok_or(ApiError::NotFound)?;

    if scoped_clinic.organization_id != auth.session.organization_id && !is_super_admin {
        return Err(ApiError::Forbidden);
    }
    let target_org_id = scoped_clinic.organization_id;

    let existing = tx
        .query_opt(r#"SELECT "id" FROM "User" WHERE "email" = $1"#, &[&email])
        .await?
        .is_some();
    if existing {
        return Err(ApiError::Conflict(
            "An account with this email already exists.",
        ));
    }

    let user_id = generate_id("usr_")?;
    let primary_role_str = primary_role.as_str();
    tx.execute(
        r#"INSERT INTO "User"
            ("id", "organizationId", "email", "fullName", "passwordHash", "role",
             "active", "operationalStatus", "mustChangePassword", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5, $6::text::"UserRole",
             true, 'READY', true, $7, $7
           )"#,
        &[
            &user_id,
            &target_org_id,
            &email,
            &full_name,
            &password_hash,
            &primary_role_str,
            &now_p,
        ],
    )
    .await
    .map_err(|err| map_unique_violation(err, "An account with this email already exists."))?;

    tx.execute(
        r#"INSERT INTO "UserClinic" ("userId", "clinicId")
           VALUES ($1, $2)
           ON CONFLICT DO NOTHING"#,
        &[&user_id, &clinic_id],
    )
    .await?;

    for assignment_role in &roles {
        let ra_id = generate_id("ura_")?;
        let scoped_cid: Option<&str> = if is_org_scoped_role(*assignment_role) {
            None
        } else {
            Some(clinic_id.as_str())
        };
        let scope_key = scoped_cid.unwrap_or("GLOBAL");
        let r_str = assignment_role.as_str();
        tx.execute(
            r#"INSERT INTO "UserRoleAssignment"
                ("id", "organizationId", "userId", "clinicId", "scopeKey", "role",
                 "active", "createdAt", "updatedAt")
               VALUES ($1, $2, $3, $4, $5, $6::text::"UserRole", true, $7, $7)
               ON CONFLICT ("userId", "role", "scopeKey") DO NOTHING"#,
            &[
                &ra_id,
                &target_org_id,
                &user_id,
                &scoped_cid,
                &scope_key,
                &r_str,
                &now_p,
            ],
        )
        .await?;
    }

    let profile_id = generate_id("sp_")?;
    let employee_code = default_employee_code(&user_id);
    let resolved_title = title.unwrap_or_else(|| role_label(primary_role).to_owned());
    tx.execute(
        r#"INSERT INTO "StaffProfile"
            ("id", "organizationId", "userId", "clinicId", "employeeCode",
             "title", "department", "contractType", "active", "createdAt", "updatedAt")
           VALUES ($1, $2, $3, $4, $5, $6, 'Clinic operations', 'FULL_TIME', true, $7, $7)"#,
        &[
            &profile_id,
            &target_org_id,
            &user_id,
            &clinic_id,
            &employee_code,
            &resolved_title,
            &now_p,
        ],
    )
    .await?;

    let setup_delivery = create_password_setup_artifacts_tx(
        &tx,
        PasswordSetupInput {
            organization_id: &target_org_id,
            user_id: &user_id,
            created_by_id: actor_id,
            email: &email,
            full_name: &full_name,
            clinic_id: Some(clinic_id.as_str()),
            app_base_url: &state.config.app_base_url,
            is_production: state.config.is_production,
        },
    )
    .await?;

    let role_names: Vec<&str> = roles.iter().map(|r| r.as_str()).collect();
    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &target_org_id,
            actor_id,
            action: "staff.created",
            entity_type: "User",
            entity_id: Some(&user_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "email": email,
                "derivedRole": primary_role_str,
                "assignmentRoles": role_names,
                "clinicId": clinic_id,
                "createdFromOrganizationId": auth.session.organization_id,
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
            id: user_id,
            status: Some(delivery_status.to_owned()),
            active: Some(true),
            domain: None,
            setup_email: Some(email),
            patient_id: None,
            created_count: None,
        }),
    ))
}

pub async fn create_staff_password_setup_link(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateStaffPasswordSetupLinkRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    auth.require_view(ViewKey::Settings)?;
    auth.require_action(ActionKey::SettingsManage)?;

    let user_id = required_text(&payload.user_id, MAX_ID_LEN, "userId is required.")?;
    if user_id == auth.session.user_id {
        return Err(ApiError::BadRequest(
            "You cannot create a password setup link for your own account.",
        ));
    }

    let is_super_admin = auth.is_platform_operator(&state.config);
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let target = find_scoped_user(&tx, &auth, &user_id)
        .await?
        .ok_or(ApiError::NotFound)?;

    assert_can_manage_staff_target(&auth, is_super_admin, &target)?;

    let clinic_id = target
        .clinic_ids
        .first()
        .cloned()
        .or_else(|| auth.session.active_clinic_id.clone())
        .or_else(|| auth.accessible_clinic_ids.first().cloned());

    let setup_delivery = create_password_setup_artifacts_tx(
        &tx,
        PasswordSetupInput {
            organization_id: org_id,
            user_id: &target.id,
            created_by_id: actor_id,
            email: &target.email,
            full_name: &target.full_name,
            clinic_id: clinic_id.as_deref(),
            app_base_url: &state.config.app_base_url,
            is_production: state.config.is_production,
        },
    )
    .await?;

    // An existing password keeps working until the new one is set, so an email
    // that never arrives cannot lock the person out.

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "staff.password_setup_link_created",
            entity_type: "User",
            entity_id: Some(&target.id),
            ip_address: client_ip.as_deref(),
            metadata: None,
        },
    )
    .await?;

    tx.commit().await?;
    drop(db);
    let delivery_status = deliver_credential_now(&state, setup_delivery).await;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse {
            ok: true,
            id: target.id,
            status: Some(delivery_status.to_owned()),
            active: None,
            domain: None,
            setup_email: Some(target.email),
            patient_id: None,
            created_count: None,
        }),
    ))
}

pub async fn update_staff_role(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateStaffRoleRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    auth.require_view(ViewKey::Settings)?;
    auth.require_action(ActionKey::SettingsManage)?;

    let user_id = required_text(&payload.user_id, MAX_ID_LEN, "userId is required.")?;
    let roles = parse_staff_profile_roles(&payload.assignment_roles)?;
    let assignment_clinic_id = optional_text(
        payload.assignment_clinic_id.as_deref(),
        MAX_ID_LEN,
        "assignmentClinicId is too long.",
    )?;

    let is_super_admin = auth.is_platform_operator(&state.config);
    let manages_all_clinics = can_use_all_clinics(auth.session.role_context());

    if !can_assign_staff_roles(&auth, is_super_admin, &roles) {
        return Err(ApiError::Forbidden);
    }
    if !manages_all_clinics && roles.iter().any(|r| is_org_scoped_role(*r)) {
        return Err(ApiError::Forbidden);
    }

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    lock_resources_ordered(&tx, &[("org_owners", org_id), ("user_roles", &user_id)]).await?;

    let target = find_scoped_user(&tx, &auth, &user_id)
        .await?
        .ok_or(ApiError::NotFound)?;

    assert_can_manage_staff_target(&auth, is_super_admin, &target)?;

    if user_has_role(&target, AppRole::Owner) && !roles.contains(&AppRole::Owner) {
        assert_another_active_owner(&tx, &target.organization_id, &target.id).await?;
    }

    let has_clinic_scoped_roles = roles.iter().any(|r| !is_org_scoped_role(*r));
    let resolved_clinic_id = assignment_clinic_id
        .or_else(|| target.clinic_ids.first().cloned())
        .or_else(|| auth.session.active_clinic_id.clone())
        .or_else(|| auth.accessible_clinic_ids.first().cloned());

    if has_clinic_scoped_roles {
        let Some(ref cid) = resolved_clinic_id else {
            return Err(ApiError::BadRequest(
                "A clinic assignment is required for clinic-scoped roles.",
            ));
        };
        let scoped_clinic = find_scoped_clinic(&tx, &auth, is_super_admin, cid, true).await?;
        match scoped_clinic {
            Some(c) if c.organization_id == target.organization_id => {}
            _ => return Err(ApiError::NotFound),
        }
    }

    let preserved_roles: Vec<AppRole> = if manages_all_clinics {
        Vec::new()
    } else {
        target
            .role_assignments
            .iter()
            .filter(|(cid, _)| {
                cid.as_ref()
                    .is_none_or(|id| !auth.accessible_clinic_ids.contains(id))
            })
            .map(|(_, role)| *role)
            .filter(|role| *role != AppRole::Patient)
            .collect()
    };

    let mut combined_roles = preserved_roles;
    combined_roles.extend_from_slice(&roles);
    let derived_role = primary_staff_role(&combined_roles);
    let derived_role_str = derived_role.as_str();

    tx.execute(
        r#"UPDATE "User"
           SET "role" = $1::text::"UserRole", "updatedAt" = $2
           WHERE "id" = $3 AND "organizationId" = $4"#,
        &[
            &derived_role_str,
            &now_p,
            &target.id,
            &target.organization_id,
        ],
    )
    .await?;

    if manages_all_clinics {
        tx.execute(
            r#"DELETE FROM "UserRoleAssignment"
               WHERE "userId" = $1 AND "organizationId" = $2"#,
            &[&target.id, &target.organization_id],
        )
        .await?;
    } else {
        tx.execute(
            r#"DELETE FROM "UserRoleAssignment"
               WHERE "userId" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)"#,
            &[
                &target.id,
                &target.organization_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?;
    }

    for assignment_role in &roles {
        let ra_id = generate_id("ura_")?;
        let scoped_cid = if is_org_scoped_role(*assignment_role) {
            None
        } else {
            resolved_clinic_id.as_deref()
        };
        let scope_key = scoped_cid.unwrap_or("GLOBAL");
        let r_str = assignment_role.as_str();
        tx.execute(
            r#"INSERT INTO "UserRoleAssignment"
                ("id", "organizationId", "userId", "clinicId", "scopeKey", "role",
                 "active", "createdAt", "updatedAt")
               VALUES ($1, $2, $3, $4, $5, $6::text::"UserRole", true, $7, $7)
               ON CONFLICT ("userId", "role", "scopeKey") DO NOTHING"#,
            &[
                &ra_id,
                &target.organization_id,
                &target.id,
                &scoped_cid,
                &scope_key,
                &r_str,
                &now_p,
            ],
        )
        .await?;
    }

    if manages_all_clinics {
        tx.execute(
            r#"DELETE FROM "UserClinic" WHERE "userId" = $1"#,
            &[&target.id],
        )
        .await?;
    } else {
        tx.execute(
            r#"DELETE FROM "UserClinic"
               WHERE "userId" = $1 AND "clinicId" = ANY($2)"#,
            &[&target.id, &auth.accessible_clinic_ids],
        )
        .await?;
    }

    if has_clinic_scoped_roles && let Some(ref cid) = resolved_clinic_id {
        tx.execute(
            r#"INSERT INTO "UserClinic" ("userId", "clinicId")
               VALUES ($1, $2)
               ON CONFLICT DO NOTHING"#,
            &[&target.id, cid],
        )
        .await?;

        if manages_all_clinics {
            tx.execute(
                r#"UPDATE "StaffProfile"
                   SET "clinicId" = $1, "updatedAt" = $2
                   WHERE "userId" = $3 AND "organizationId" = $4"#,
                &[cid, &now_p, &target.id, &target.organization_id],
            )
            .await?;
        } else {
            tx.execute(
                r#"UPDATE "StaffProfile"
                   SET "clinicId" = $1, "updatedAt" = $2
                   WHERE "userId" = $3
                     AND "organizationId" = $4
                     AND "clinicId" = ANY($5)"#,
                &[
                    cid,
                    &now_p,
                    &target.id,
                    &target.organization_id,
                    &auth.accessible_clinic_ids,
                ],
            )
            .await?;
        }
    }

    let role_names: Vec<&str> = roles.iter().map(|r| r.as_str()).collect();
    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "staff.role_updated",
            entity_type: "User",
            entity_id: Some(&target.id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "derivedRole": derived_role_str,
                "assignmentRoles": role_names,
                "assignmentClinicId": resolved_clinic_id,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse {
            ok: true,
            id: target.id,
            status: Some(derived_role_str.to_owned()),
            active: None,
            domain: None,
            setup_email: None,
            patient_id: None,
            created_count: None,
        }),
    ))
}

pub async fn toggle_staff_status(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<ToggleStaffStatusRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    auth.require_view(ViewKey::Settings)?;
    auth.require_action(ActionKey::SettingsManage)?;

    let user_id = required_text(&payload.user_id, MAX_ID_LEN, "userId is required.")?;
    if user_id == auth.session.user_id {
        return Err(ApiError::BadRequest(
            "You cannot change the active status of your own account.",
        ));
    }

    let active = payload.active.as_bool();
    let is_super_admin = auth.is_platform_operator(&state.config);
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    lock_resources_ordered(&tx, &[("org_owners", org_id), ("user_status", &user_id)]).await?;

    let target = find_scoped_user(&tx, &auth, &user_id)
        .await?
        .ok_or(ApiError::NotFound)?;

    assert_can_manage_staff_target(&auth, is_super_admin, &target)?;

    if !active && user_has_role(&target, AppRole::Owner) {
        assert_another_active_owner(&tx, &target.organization_id, &target.id).await?;
    }

    tx.execute(
        r#"UPDATE "User"
           SET "active" = $1, "updatedAt" = $2
           WHERE "id" = $3 AND "organizationId" = $4"#,
        &[&active, &now_p, &target.id, &target.organization_id],
    )
    .await?;

    if !active {
        tx.execute(
            r#"DELETE FROM "Session" WHERE "userId" = $1"#,
            &[&target.id],
        )
        .await?;
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: if active {
                "staff.activated"
            } else {
                "staff.deactivated"
            },
            entity_type: "User",
            entity_id: Some(&target.id),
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
            id: target.id,
            status: None,
            active: Some(active),
            domain: None,
            setup_email: None,
            patient_id: None,
            created_count: None,
        }),
    ))
}

pub(crate) fn is_org_scoped_role(role: AppRole) -> bool {
    matches!(role, AppRole::Owner | AppRole::AreaManager)
}

fn user_has_role(target: &ScopedUser, role: AppRole) -> bool {
    target.role == role || target.role_assignments.iter().any(|(_, r)| *r == role)
}

fn primary_staff_role(roles: &[AppRole]) -> AppRole {
    for candidate in STAFF_ROLE_PRIORITY {
        if roles.contains(candidate) {
            return *candidate;
        }
    }
    AppRole::FrontDesk
}

async fn assert_another_active_owner(
    tx: &Transaction<'_>,
    organization_id: &str,
    excluded_user_id: &str,
) -> ApiResult<()> {
    let exists = tx
        .query_opt(
            r#"SELECT u."id"
               FROM "User" u
               WHERE u."organizationId" = $1
                 AND u."id" <> $2
                 AND u."active" = true
                 AND (
                   u."role" = 'OWNER'::"UserRole"
                   OR EXISTS (
                     SELECT 1 FROM "UserRoleAssignment" ura
                     WHERE ura."userId" = u."id"
                       AND ura."active" = true
                       AND ura."role" = 'OWNER'::"UserRole"
                   )
                 )
               LIMIT 1"#,
            &[&organization_id, &excluded_user_id],
        )
        .await?
        .is_some();

    if !exists {
        return Err(ApiError::Forbidden);
    }
    Ok(())
}

fn role_label(role: AppRole) -> &'static str {
    match role {
        AppRole::Owner => "Owner",
        AppRole::AreaManager => "Area manager",
        AppRole::ClinicManager => "Clinic manager",
        AppRole::Dentist => "Dentist",
        AppRole::Hygienist => "Hygienist",
        AppRole::FrontDesk => "Front desk",
        AppRole::Billing => "Billing",
        AppRole::Patient => "Patient",
    }
}

fn parse_staff_profile_roles(input: &FlexibleStringList) -> ApiResult<Vec<AppRole>> {
    let raw_items: Vec<&str> = match input {
        FlexibleStringList::List(items) => items.iter().map(String::as_str).collect(),
        FlexibleStringList::Single(single) => vec![single.as_str()],
    };
    let mut seen = HashSet::new();
    let mut roles = Vec::new();
    for raw in raw_items {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some(role) = AppRole::from_db_str(trimmed) else {
            return Err(ApiError::BadRequest("Invalid staff role."));
        };
        if role == AppRole::Patient {
            return Err(ApiError::BadRequest(
                "PATIENT role cannot be assigned to staff.",
            ));
        }
        if seen.insert(role) {
            roles.push(role);
        }
    }
    if roles.is_empty() {
        return Err(ApiError::BadRequest("At least one staff role is required."));
    }
    Ok(roles)
}
