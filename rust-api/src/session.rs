use crate::AppState;
use crate::config::AppConfig;
use crate::db::to_utc_primitive;
use crate::error::{ApiError, ApiResult};
use crate::permissions::{
    ActionKey, AppRole, RoleAssignment, RoleContext, ViewKey, accessible_clinic_ids,
    can_access_view, can_perform_action, can_use_all_clinics, default_clinic_id, effective_roles,
    has_any_role, normalize_role_assignments, primary_role_for_roles, roles_from_assignments,
};
use crate::security::{
    extract_hostname, is_neutral_app_hostname, is_shared_app_hostname,
    system_subdomain_from_hostname, tenant_slug_from_hostname,
};
use axum::extract::FromRequestParts;
use axum::http::HeaderMap;
use axum::http::header::COOKIE;
use axum::http::request::Parts;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use time::{OffsetDateTime, PrimitiveDateTime};

pub const SESSION_COOKIE_NAME: &str = "codexdentist_session";
pub const SESSION_TTL_SECONDS: i64 = 60 * 60 * 8;

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSessionClinic {
    pub id: String,
    pub name: String,
    pub city: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSession {
    pub session_id: String,
    pub user_id: String,
    pub email: String,
    pub full_name: String,
    pub role: AppRole,
    pub roles: Vec<AppRole>,
    pub role_assignments: Vec<RoleAssignment>,
    pub organization_id: String,
    pub organization_name: String,
    pub organization_slug: Option<String>,
    pub organization_domain: Option<String>,
    pub is_demo: bool,
    pub workspace_expires_at: Option<i64>,
    pub clinic_ids: Vec<String>,
    pub clinics: Vec<AppSessionClinic>,
    pub active_clinic_id: Option<String>,
    pub expires_at: i64,
}

impl AppSession {
    pub fn role_context(&self) -> RoleContext<'_> {
        RoleContext {
            legacy_role: self.role,
            roles: &self.roles,
            role_assignments: &self.role_assignments,
            organization_id: &self.organization_id,
            active_clinic_id: self.active_clinic_id.as_deref(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct AuthContext {
    pub session: AppSession,
    pub effective_roles: Vec<AppRole>,
    pub accessible_clinic_ids: Vec<String>,
}

impl AuthContext {
    /// The right to manage every organization. The address alone is not enough: it must
    /// belong to an Owner, and never to a workspace somebody opened for themselves.
    pub fn is_platform_operator(&self, config: &AppConfig) -> bool {
        let everywhere = RoleContext {
            active_clinic_id: None,
            ..self.session.role_context()
        };
        !self.session.is_demo
            && self.session.workspace_expires_at.is_none()
            && has_any_role(everywhere, &[AppRole::Owner])
            && config.is_super_admin_email(&self.session.email)
    }

    pub fn can_access_view(&self, view: ViewKey) -> bool {
        can_access_view(self.session.role_context(), view)
    }

    pub fn require_view(&self, view: ViewKey) -> ApiResult<()> {
        if self.can_access_view(view) {
            Ok(())
        } else {
            Err(ApiError::Forbidden)
        }
    }

    pub fn can_perform_action(&self, action: ActionKey) -> bool {
        can_perform_action(self.session.role_context(), action)
    }

    pub fn require_action(&self, action: ActionKey) -> ApiResult<()> {
        if self.can_perform_action(action) {
            Ok(())
        } else {
            Err(ApiError::Forbidden)
        }
    }
}

pub fn generate_session_id() -> ApiResult<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|err| ApiError::from_internal("session_id", err))?;
    Ok(hex::encode(bytes))
}

pub fn hash_session_token(session_id: &str) -> String {
    hex::encode(Sha256::digest(session_id.as_bytes()))
}

pub fn sign_session_cookie(session: &AppSession, auth_secret: &str) -> ApiResult<String> {
    let json = serde_json::to_string(session)
        .map_err(|err| ApiError::from_internal("session_serialize", err))?;
    let payload = URL_SAFE_NO_PAD.encode(json.as_bytes());
    let signature = compute_hmac_signature(&payload, auth_secret)?;
    Ok(format!("{payload}.{signature}"))
}

pub fn verify_session_cookie(raw_cookie: &str, auth_secret: &str) -> Option<AppSession> {
    let (payload, signature) = raw_cookie.split_once('.')?;
    if payload.is_empty() || signature.is_empty() || signature.contains('.') {
        return None;
    }

    let expected_signature = compute_hmac_signature(payload, auth_secret).ok()?;
    if !bool::from(signature.as_bytes().ct_eq(expected_signature.as_bytes())) {
        return None;
    }

    let decoded = URL_SAFE_NO_PAD.decode(payload).ok()?;
    serde_json::from_slice::<AppSession>(&decoded).ok()
}

fn compute_hmac_signature(payload: &str, auth_secret: &str) -> ApiResult<String> {
    let mut mac = HmacSha256::new_from_slice(auth_secret.as_bytes())
        .map_err(|err| ApiError::from_internal("hmac_init", err))?;
    mac.update(payload.as_bytes());
    let bytes = mac.finalize().into_bytes();
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

pub fn extract_session_cookie(headers: &HeaderMap) -> Option<String> {
    for header_val in headers.get_all(COOKIE) {
        let Ok(raw) = header_val.to_str() else {
            continue;
        };
        for part in raw.split(';') {
            let trimmed = part.trim();
            if let Some(value) = trimmed.strip_prefix("codexdentist_session=")
                && !value.is_empty()
            {
                return Some(value.to_owned());
            }
        }
    }
    None
}

pub fn format_session_set_cookie(cookie_value: &str, max_age_seconds: i64, secure: bool) -> String {
    let clamped_max_age = max_age_seconds.max(60);
    let secure_attr = if secure { "; Secure" } else { "" };
    format!(
        "{SESSION_COOKIE_NAME}={cookie_value}; HttpOnly; Path=/; Max-Age={clamped_max_age}; SameSite=Lax{secure_attr}"
    )
}

pub fn format_clear_session_cookie(secure: bool) -> String {
    let secure_attr = if secure { "; Secure" } else { "" };
    format!("{SESSION_COOKIE_NAME}=; HttpOnly; Path=/; Max-Age=0; SameSite=Lax{secure_attr}")
}

pub fn unix_millis(dt: OffsetDateTime) -> i64 {
    i64::try_from(dt.unix_timestamp_nanos() / 1_000_000).unwrap_or(0)
}

impl FromRequestParts<AppState> for AuthContext {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        resolve_auth_context(&parts.headers, state).await
    }
}

pub async fn resolve_auth_context(headers: &HeaderMap, state: &AppState) -> ApiResult<AuthContext> {
    let raw_cookie = extract_session_cookie(headers).ok_or(ApiError::Unauthorized)?;
    let cookie_session = verify_session_cookie(&raw_cookie, state.config.auth_secret.as_str())
        .ok_or(ApiError::Unauthorized)?;

    let now = OffsetDateTime::now_utc();
    let now_ms = unix_millis(now);
    if cookie_session.expires_at < now_ms {
        return Err(ApiError::Unauthorized);
    }

    let hostname = extract_hostname(headers, &state.config);
    let root_domain = &state.config.app_root_domain;
    let tenant_slug = tenant_slug_from_hostname(&hostname, root_domain);
    let system_subdomain = system_subdomain_from_hostname(&hostname, root_domain);

    if let Some(ref slug) = tenant_slug
        && cookie_session.organization_slug.as_deref() != Some(slug.as_str())
    {
        return Err(ApiError::Unauthorized);
    }

    if tenant_slug.is_none()
        && (is_neutral_app_hostname(&hostname, root_domain) || system_subdomain.is_some())
        && !is_shared_app_hostname(&hostname, root_domain)
        && !state.config.is_super_admin_email(&cookie_session.email)
        && !cookie_session.is_demo
    {
        return Err(ApiError::Unauthorized);
    }

    if cookie_session.is_demo
        && system_subdomain.is_some_and(|sub| sub != "demo")
        && !is_shared_app_hostname(&hostname, root_domain)
    {
        return Err(ApiError::Unauthorized);
    }

    let db = state.pool.get().await?;
    let token_hash = hash_session_token(&cookie_session.session_id);
    let now_primitive = to_utc_primitive(now);

    let row = db
        .query_opt(
            r#"SELECT
                s."activeClinicId",
                u."email",
                u."fullName",
                u."role"::text,
                u."organizationId",
                o."name",
                o."slug",
                o."primaryDomain",
                o."isDemo",
                o."demoExpiresAt",
                o."trialEndsAt"
               FROM "Session" s
               JOIN "User" u ON u."id" = s."userId"
               JOIN "Organization" o ON o."id" = u."organizationId"
               WHERE s."tokenHash" = $1
                 AND s."userId" = $2
                 AND s."expiresAt" > $3
                 AND u."active" = true
                 AND u."mustChangePassword" = false
                 AND u."organizationId" = $4
                 AND (u."passwordChangedAt" IS NULL OR u."passwordChangedAt" <= s."createdAt")"#,
            &[
                &token_hash,
                &cookie_session.user_id,
                &now_primitive,
                &cookie_session.organization_id,
            ],
        )
        .await?
        .ok_or(ApiError::Unauthorized)?;

    let stored_active_clinic_id: Option<String> = row.get(0);
    let email: String = row.get(1);
    let full_name: String = row.get(2);
    let legacy_role_raw: String = row.get(3);
    let organization_id: String = row.get(4);
    let organization_name: String = row.get(5);
    let organization_slug: Option<String> = row.get(6);
    let organization_domain: Option<String> = row.get(7);
    let is_demo: bool = row.get(8);
    let demo_expires_at: Option<OffsetDateTime> = row
        .get::<_, Option<PrimitiveDateTime>>(9)
        .map(PrimitiveDateTime::assume_utc);
    let trial_ends_at: Option<OffsetDateTime> = row
        .get::<_, Option<PrimitiveDateTime>>(10)
        .map(PrimitiveDateTime::assume_utc);

    if is_demo && demo_expires_at.is_none_or(|exp| exp <= now) {
        return Err(ApiError::Unauthorized);
    }
    if trial_ends_at.is_some_and(|exp| exp <= now) {
        return Err(ApiError::Unauthorized);
    }

    if let Some(ref slug) = tenant_slug
        && organization_slug.as_deref() != Some(slug.as_str())
    {
        return Err(ApiError::Unauthorized);
    }

    let legacy_role = AppRole::from_db_str(&legacy_role_raw).ok_or(ApiError::Unauthorized)?;

    let assignment_rows = db
        .query(
            r#"SELECT "role"::text, "organizationId", "clinicId"
               FROM "UserRoleAssignment"
               WHERE "userId" = $1
                 AND "organizationId" = $2
                 AND "active" = true"#,
            &[&cookie_session.user_id, &organization_id],
        )
        .await?;

    let mut raw_assignments = Vec::with_capacity(assignment_rows.len());
    for assignment_row in assignment_rows {
        let role_str: String = assignment_row.get(0);
        if let Some(role) = AppRole::from_db_str(&role_str) {
            raw_assignments.push(RoleAssignment {
                role,
                organization_id: assignment_row.get(1),
                clinic_id: assignment_row.get(2),
            });
        }
    }

    let role_assignments =
        normalize_role_assignments(legacy_role, &organization_id, raw_assignments);
    let roles = roles_from_assignments(&role_assignments);
    let primary_role = primary_role_for_roles(&roles);

    let all_clinics_allowed = can_use_all_clinics(RoleContext {
        legacy_role: primary_role,
        roles: &roles,
        role_assignments: &role_assignments,
        organization_id: &organization_id,
        active_clinic_id: None,
    });

    let clinic_rows = if all_clinics_allowed {
        db.query(
            r#"SELECT "id", "name", "city"
               FROM "Clinic"
               WHERE "organizationId" = $1 AND "active" = true
               ORDER BY "name" ASC"#,
            &[&organization_id],
        )
        .await?
    } else {
        db.query(
            r#"SELECT c."id", c."name", c."city"
               FROM "UserClinic" uc
               JOIN "Clinic" c ON c."id" = uc."clinicId"
               WHERE uc."userId" = $1
                 AND c."organizationId" = $2
                 AND c."active" = true
               ORDER BY c."name" ASC"#,
            &[&cookie_session.user_id, &organization_id],
        )
        .await?
    };

    let clinics: Vec<AppSessionClinic> = clinic_rows
        .into_iter()
        .map(|c| AppSessionClinic {
            id: c.get(0),
            name: c.get(1),
            city: c.get(2),
        })
        .collect();
    let clinic_ids: Vec<String> = clinics.iter().map(|c| c.id.clone()).collect();

    let active_clinic_id = if all_clinics_allowed {
        stored_active_clinic_id.filter(|id| clinic_ids.contains(id))
    } else {
        stored_active_clinic_id
            .filter(|id| clinic_ids.contains(id))
            .or_else(|| default_clinic_id(&role_assignments, &organization_id, &clinic_ids))
    };

    let workspace_expires_at = if is_demo {
        demo_expires_at.map(unix_millis)
    } else {
        trial_ends_at.map(unix_millis)
    };

    let live_session = AppSession {
        session_id: cookie_session.session_id,
        user_id: cookie_session.user_id,
        email,
        full_name,
        role: primary_role,
        roles,
        role_assignments,
        organization_id,
        organization_name,
        organization_slug,
        organization_domain,
        is_demo,
        workspace_expires_at,
        clinic_ids,
        clinics,
        active_clinic_id,
        expires_at: cookie_session.expires_at,
    };

    let role_ctx = live_session.role_context();
    let eff_roles = effective_roles(role_ctx);
    let scoped_clinic_ids = accessible_clinic_ids(role_ctx, &live_session.clinic_ids);

    Ok(AuthContext {
        session: live_session,
        effective_roles: eff_roles,
        accessible_clinic_ids: scoped_clinic_ids,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    const TEST_SECRET: &str = "test-auth-secret-with-at-least-32-characters";
    const NODE_SIGNED_COOKIE: &str = "eyJzZXNzaW9uSWQiOiIwMTIzNDU2Nzg5YWJjZGVmMDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWYwMTIzNDU2Nzg5YWJjZGVmIiwidXNlcklkIjoidXNlci1vd25lciIsImVtYWlsIjoib3duZXJAbmhhdmlzdGEudm4iLCJmdWxsTmFtZSI6Ik5ndXllbiBMYW4gQW5oIiwicm9sZSI6Ik9XTkVSIiwicm9sZXMiOlsiT1dORVIiXSwicm9sZUFzc2lnbm1lbnRzIjpbeyJyb2xlIjoiT1dORVIiLCJvcmdhbml6YXRpb25JZCI6Im9yZ19uaGF2aXN0YSIsImNsaW5pY0lkIjpudWxsfV0sIm9yZ2FuaXphdGlvbklkIjoib3JnX25oYXZpc3RhIiwib3JnYW5pemF0aW9uTmFtZSI6Ik5oYVZpc3RhIERlbnRhbCIsIm9yZ2FuaXphdGlvblNsdWciOiJuaGF2aXN0YSIsIm9yZ2FuaXphdGlvbkRvbWFpbiI6Im5oYXZpc3RhLmNvZGV4ZGVudGlzdC5jb20iLCJpc0RlbW8iOmZhbHNlLCJ3b3Jrc3BhY2VFeHBpcmVzQXQiOm51bGwsImNsaW5pY0lkcyI6WyJoY20tcTEiLCJobi10YXlobyJdLCJjbGluaWNzIjpbeyJpZCI6ImhjbS1xMSIsIm5hbWUiOiJTYWlnb24gRGlzdHJpY3QgMSIsImNpdHkiOiJIbyBDaGkgTWluaCBDaXR5In0seyJpZCI6ImhuLXRheWhvIiwibmFtZSI6IkhhIE5vaSBUYXkgSG8iLCJjaXR5IjoiSGEgTm9pIn1dLCJhY3RpdmVDbGluaWNJZCI6bnVsbCwiZXhwaXJlc0F0IjoxOTAwMDAwMDAwMDAwfQ.eP9AGIY340dbmkW2s0ZH9FhWiuvNbE5BimtcIs4SQWY";
    const NODE_TOKEN_HASH: &str =
        "a8ae6e6ee929abea3afcfc5258c8ccd6f85273e0d4626d26c7279f3250f77c8e";

    fn sample_session() -> AppSession {
        AppSession {
            session_id: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
                .to_owned(),
            user_id: "user-owner".to_owned(),
            email: "owner@nhavista.vn".to_owned(),
            full_name: "Nguyen Lan Anh".to_owned(),
            role: AppRole::Owner,
            roles: vec![AppRole::Owner],
            role_assignments: vec![RoleAssignment {
                role: AppRole::Owner,
                organization_id: "org_nhavista".to_owned(),
                clinic_id: None,
            }],
            organization_id: "org_nhavista".to_owned(),
            organization_name: "NhaVista Dental".to_owned(),
            organization_slug: Some("nhavista".to_owned()),
            organization_domain: Some("nhavista.codexdentist.com".to_owned()),
            is_demo: false,
            workspace_expires_at: None,
            clinic_ids: vec!["hcm-q1".to_owned(), "hn-tayho".to_owned()],
            clinics: vec![
                AppSessionClinic {
                    id: "hcm-q1".to_owned(),
                    name: "Saigon District 1".to_owned(),
                    city: "Ho Chi Minh City".to_owned(),
                },
                AppSessionClinic {
                    id: "hn-tayho".to_owned(),
                    name: "Ha Noi Tay Ho".to_owned(),
                    city: "Ha Noi".to_owned(),
                },
            ],
            active_clinic_id: None,
            expires_at: 1_900_000_000_000,
        }
    }

    #[test]
    fn cookie_signing_is_byte_for_byte_compatible_with_node_auth() {
        let session = sample_session();
        let signed = sign_session_cookie(&session, TEST_SECRET).unwrap();
        assert_eq!(signed, NODE_SIGNED_COOKIE);

        let verified = verify_session_cookie(NODE_SIGNED_COOKIE, TEST_SECRET).unwrap();
        assert_eq!(verified, session);

        assert_eq!(hash_session_token(&session.session_id), NODE_TOKEN_HASH);
    }

    #[test]
    fn tampered_or_wrong_secret_cookie_is_rejected() {
        let wrong = verify_session_cookie(NODE_SIGNED_COOKIE, "wrong-secret-0123456789abcdef0123");
        assert!(wrong.is_none());

        let tampered = format!("{NODE_SIGNED_COOKIE}x");
        assert!(verify_session_cookie(&tampered, TEST_SECRET).is_none());
        assert!(verify_session_cookie("not-a-valid-cookie", TEST_SECRET).is_none());
        assert!(verify_session_cookie("a.b.c", TEST_SECRET).is_none());
    }
}
