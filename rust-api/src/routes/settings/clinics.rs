use super::responses::ActionMutationResponse;
use crate::AppState;
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, map_unique_violation, to_utc_primitive,
    write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{
    FlexibleBool, MAX_ID_LEN, MAX_NAME_LEN, MAX_PHONE_LEN, MAX_TEXT_LEN, optional_text,
    required_text,
};
use crate::permissions::{ActionKey, ViewKey, can_use_all_clinics};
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
pub struct CreateClinicRequest {
    pub name: String,
    pub organization_id: Option<String>,
    pub city: String,
    pub address: String,
    pub phone: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateClinicRequest {
    pub clinic_id: String,
    pub name: String,
    pub city: String,
    pub address: String,
    pub phone: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToggleClinicStatusRequest {
    pub clinic_id: String,
    pub active: FlexibleBool,
}

pub(super) struct ScopedClinic {
    pub(super) id: String,
    pub(super) organization_id: String,
}

pub async fn create_clinic(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateClinicRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    require_manage_clinics(&auth)?;

    let name = required_text(&payload.name, MAX_NAME_LEN, "Clinic name is required.")?;
    let city = required_text(&payload.city, MAX_NAME_LEN, "Clinic city is required.")?;
    let address = required_text(
        &payload.address,
        MAX_TEXT_LEN,
        "Clinic address is required.",
    )?;
    let phone = optional_text(
        payload.phone.as_deref(),
        MAX_PHONE_LEN,
        "phone is too long.",
    )?;
    let org_input = optional_text(
        payload.organization_id.as_deref(),
        MAX_ID_LEN,
        "organizationId is too long.",
    )?;

    let is_super_admin = auth.is_platform_operator(&state.config);
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let target_org_id = if is_super_admin {
        let candidate = org_input.unwrap_or_else(|| auth.session.organization_id.clone());
        let exists = tx
            .query_opt(
                r#"SELECT "id" FROM "Organization" WHERE "id" = $1"#,
                &[&candidate],
            )
            .await?
            .is_some();
        if !exists {
            return Err(ApiError::NotFound);
        }
        candidate
    } else {
        auth.session.organization_id.clone()
    };

    let clinic_id = generate_id("clinic_")?;
    tx.execute(
        r#"INSERT INTO "Clinic"
            ("id", "organizationId", "chainId", "name", "city", "address", "phone",
             "active", "createdAt", "updatedAt")
           VALUES ($1, $2, NULL, $3, $4, $5, $6, true, $7, $7)"#,
        &[
            &clinic_id,
            &target_org_id,
            &name,
            &city,
            &address,
            &phone,
            &now_p,
        ],
    )
    .await
    .map_err(|err| map_unique_violation(err, "A clinic with this name already exists."))?;

    if target_org_id == auth.session.organization_id
        && let Some(ref uid) = actor_id
    {
        tx.execute(
            r#"INSERT INTO "UserClinic" ("userId", "clinicId")
               VALUES ($1, $2)
               ON CONFLICT DO NOTHING"#,
            &[uid, &clinic_id],
        )
        .await?;
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &target_org_id,
            actor_id,
            action: "clinic.created",
            entity_type: "Clinic",
            entity_id: Some(&clinic_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "name": name, "city": city })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(ActionMutationResponse::id_only(clinic_id)),
    ))
}

pub async fn update_clinic(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateClinicRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    require_manage_clinics(&auth)?;

    let clinic_id = required_text(&payload.clinic_id, MAX_ID_LEN, "clinicId is required.")?;
    let name = required_text(&payload.name, MAX_NAME_LEN, "Clinic name is required.")?;
    let city = required_text(&payload.city, MAX_NAME_LEN, "Clinic city is required.")?;
    let address = required_text(
        &payload.address,
        MAX_TEXT_LEN,
        "Clinic address is required.",
    )?;
    let phone = optional_text(
        payload.phone.as_deref(),
        MAX_PHONE_LEN,
        "phone is too long.",
    )?;

    let is_super_admin = auth.is_platform_operator(&state.config);
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let scoped = find_scoped_clinic(&tx, &auth, is_super_admin, &clinic_id, false)
        .await?
        .ok_or(ApiError::NotFound)?;

    tx.execute(
        r#"UPDATE "Clinic"
           SET "chainId" = NULL,
               "name" = $1,
               "city" = $2,
               "address" = $3,
               "phone" = $4,
               "updatedAt" = $5
           WHERE "id" = $6
             AND "organizationId" = $7"#,
        &[
            &name,
            &city,
            &address,
            &phone,
            &now_p,
            &scoped.id,
            &scoped.organization_id,
        ],
    )
    .await
    .map_err(|err| map_unique_violation(err, "A clinic with this name already exists."))?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &scoped.organization_id,
            actor_id,
            action: "clinic.updated",
            entity_type: "Clinic",
            entity_id: Some(&scoped.id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "name": name, "city": city })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse::id_only(scoped.id)),
    ))
}

pub async fn toggle_clinic_status(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<ToggleClinicStatusRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    require_manage_clinics(&auth)?;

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

    tx.execute(
        r#"UPDATE "Clinic"
           SET "active" = $1, "updatedAt" = $2
           WHERE "id" = $3 AND "organizationId" = $4"#,
        &[&active, &now_p, &scoped.id, &scoped.organization_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &scoped.organization_id,
            actor_id,
            action: if active {
                "clinic.activated"
            } else {
                "clinic.deactivated"
            },
            entity_type: "Clinic",
            entity_id: Some(&scoped.id),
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
            id: scoped.id,
            status: None,
            active: Some(active),
            domain: None,
            setup_email: None,
            patient_id: None,
            created_count: None,
        }),
    ))
}

pub(super) fn require_manage_clinics(auth: &AuthContext) -> ApiResult<()> {
    auth.require_view(ViewKey::Settings)?;
    auth.require_action(ActionKey::SettingsManage)?;
    if !can_use_all_clinics(auth.session.role_context()) {
        return Err(ApiError::Forbidden);
    }
    Ok(())
}

pub(super) async fn find_scoped_clinic(
    tx: &Transaction<'_>,
    auth: &AuthContext,
    is_super_admin: bool,
    clinic_id: &str,
    active_only: bool,
) -> ApiResult<Option<ScopedClinic>> {
    let row = if is_super_admin {
        tx.query_opt(
            r#"SELECT "id", "organizationId"
               FROM "Clinic"
               WHERE "id" = $1
                 AND ($2::boolean = false OR "active" = true)"#,
            &[&clinic_id, &active_only],
        )
        .await?
    } else if can_use_all_clinics(auth.session.role_context()) {
        tx.query_opt(
            r#"SELECT "id", "organizationId"
               FROM "Clinic"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND ($3::boolean = false OR "active" = true)"#,
            &[&clinic_id, &auth.session.organization_id, &active_only],
        )
        .await?
    } else {
        tx.query_opt(
            r#"SELECT "id", "organizationId"
               FROM "Clinic"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "id" = ANY($3)
                 AND ($4::boolean = false OR "active" = true)"#,
            &[
                &clinic_id,
                &auth.session.organization_id,
                &auth.accessible_clinic_ids,
                &active_only,
            ],
        )
        .await?
    };

    Ok(row.map(|r| ScopedClinic {
        id: r.get(0),
        organization_id: r.get(1),
    }))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::permissions::{AppRole, RoleAssignment};
    use crate::routes::settings::staff_accounts::is_org_scoped_role;
    use crate::session::{AppSession, AppSessionClinic};
    use crate::tenant_slug::is_valid_tenant_slug;

    fn make_auth(role: AppRole, email: &str, clinics: &[&str]) -> AuthContext {
        let session = AppSession {
            session_id: "sess_1".to_owned(),
            user_id: "usr_actor".to_owned(),
            email: email.to_owned(),
            full_name: "Actor User".to_owned(),
            role,
            roles: vec![role],
            role_assignments: vec![RoleAssignment {
                role,
                organization_id: "org_1".to_owned(),
                clinic_id: if is_org_scoped_role(role) {
                    None
                } else {
                    clinics.first().map(|s| (*s).to_owned())
                },
            }],
            organization_id: "org_1".to_owned(),
            organization_name: "Test Dental".to_owned(),
            organization_slug: Some("testdental".to_owned()),
            organization_domain: Some("testdental.codexdentist.com".to_owned()),
            is_demo: false,
            workspace_expires_at: None,
            clinic_ids: clinics.iter().map(|s| (*s).to_owned()).collect(),
            clinics: clinics
                .iter()
                .map(|id| AppSessionClinic {
                    id: (*id).to_owned(),
                    name: (*id).to_owned(),
                    city: "HCMC".to_owned(),
                })
                .collect(),
            active_clinic_id: clinics.first().map(|s| (*s).to_owned()),
            expires_at: 2_000_000_000_000,
        };
        AuthContext {
            effective_roles: vec![role],
            accessible_clinic_ids: clinics.iter().map(|s| (*s).to_owned()).collect(),
            session,
        }
    }

    #[test]
    fn tenant_slug_and_clinic_management_validation() {
        assert!(is_valid_tenant_slug("nhavista-dental"));
        assert!(is_valid_tenant_slug("abc"));
        assert!(!is_valid_tenant_slug("ab"));
        assert!(!is_valid_tenant_slug("admin"));
        assert!(!is_valid_tenant_slug("demo"));
        assert!(!is_valid_tenant_slug("bad--slug"));
        assert!(!is_valid_tenant_slug("-leading"));

        let owner = make_auth(AppRole::Owner, "owner@clinic.vn", &["c1"]);
        let manager = make_auth(AppRole::ClinicManager, "mgr@clinic.vn", &["c1"]);
        assert!(require_manage_clinics(&owner).is_ok());
        assert_eq!(require_manage_clinics(&manager), Err(ApiError::Forbidden));
    }
}
