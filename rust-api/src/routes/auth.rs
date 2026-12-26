use crate::AppState;
use crate::db::{AuditLogEntry, generate_id, to_utc_primitive, write_audit_log};
use crate::error::{ApiError, ApiResult};
use crate::notification_delivery::{
    CredentialDelivery, deliver_credential_now, password_link, render_password_email,
};
use crate::permissions::{
    AppRole, RoleAssignment, RoleContext, can_use_all_clinics, default_clinic_id,
    normalize_role_assignments, primary_role_for_roles, roles_from_assignments,
};
use crate::security::{
    extract_client_ip, extract_hostname, is_neutral_app_hostname, is_shared_app_hostname,
    tenant_slug_from_hostname, verify_password_async,
};
use crate::session::{
    AppSession, AppSessionClinic, AuthContext, SESSION_TTL_SECONDS, extract_session_cookie,
    format_clear_session_cookie, format_session_set_cookie, generate_session_id,
    hash_session_token, resolve_auth_context, sign_session_cookie, unix_millis,
    verify_session_cookie,
};
use axum::Json;
use axum::extract::State;
use axum::http::header::{HeaderValue, SET_COOKIE, USER_AGENT};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::{Duration, OffsetDateTime, PrimitiveDateTime};
use zeroize::Zeroizing;

const DUMMY_PASSWORD_HASH: &str = "pbkdf2_sha256$600000$00000000000000000000000000000000$0000000000000000000000000000000000000000000000000000000000000000";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
    pub assertion: Option<webauthn_rs::prelude::PublicKeyCredential>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AuthSessionResponse {
    ok: bool,
    session: AppSession,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct MeResponse {
    session: AppSession,
}

#[derive(Debug, Serialize)]
struct OkResponse {
    ok: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SwitchClinicRequest {
    pub clinic_id: Option<String>,
}

pub async fn login(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<LoginRequest>,
) -> ApiResult<Response> {
    let normalized_email = payload.email.trim().to_lowercase();
    let password = Zeroizing::new(payload.password);

    if normalized_email.is_empty()
        || normalized_email.len() > 254
        || password.is_empty()
        || password.len() > 512
    {
        return Err(ApiError::BadRequest("Invalid credentials payload."));
    }

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let rate_limit_ip = client_ip.as_deref().unwrap_or("direct");
    state
        .rate_limiter
        .check_and_record(rate_limit_ip, &normalized_email)?;
    // Password spraying uses many emails from one address. Without a trusted
    // client address every caller would share one bucket, so skip it there.
    if let Some(ip) = client_ip.as_deref() {
        state.login_ip_limiter.check_and_record(ip, "")?;
    }

    let hostname = extract_hostname(&headers, &state.config);
    let root_domain = &state.config.app_root_domain;
    let tenant_slug = tenant_slug_from_hostname(&hostname, root_domain);
    let user_agent = headers
        .get(USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);

    let db = state.pool.get().await?;

    let tenant_org_id: Option<String> = if let Some(ref slug) = tenant_slug {
        let row = db
            .query_opt(
                r#"SELECT "id" FROM "Organization" WHERE "slug" = $1"#,
                &[slug],
            )
            .await?;
        let Some(org_row) = row else {
            return Err(ApiError::Unauthorized);
        };
        Some(org_row.get(0))
    } else {
        None
    };

    let user_row = db
        .query_opt(
            r#"SELECT
                u."id",
                u."email",
                u."fullName",
                u."passwordHash",
                u."role"::text,
                u."active",
                u."mustChangePassword",
                u."organizationId",
                o."name",
                o."slug",
                o."primaryDomain",
                o."isDemo",
                o."demoExpiresAt",
                o."trialEndsAt"
               FROM "User" u
               JOIN "Organization" o ON o."id" = u."organizationId"
               WHERE u."email" = $1"#,
            &[&normalized_email],
        )
        .await?;

    let password_hash = user_row
        .as_ref()
        .map(|row| row.get::<_, String>(3))
        .unwrap_or_else(|| DUMMY_PASSWORD_HASH.to_owned());

    // Hashing takes hundreds of milliseconds; do not occupy a pooled connection.
    drop(db);
    let password_valid = verify_password_async(password, password_hash).await?;
    let mut db = state.pool.get().await?;

    let Some(user_row) = user_row else {
        return Err(ApiError::Unauthorized);
    };

    let user_id: String = user_row.get(0);
    let email: String = user_row.get(1);
    let full_name: String = user_row.get(2);
    let legacy_role_raw: String = user_row.get(4);
    let active: bool = user_row.get(5);
    let must_change_password: bool = user_row.get(6);
    let organization_id: String = user_row.get(7);
    let organization_name: String = user_row.get(8);
    let organization_slug: Option<String> = user_row.get(9);
    let organization_domain: Option<String> = user_row.get(10);
    let is_demo: bool = user_row.get(11);
    let demo_expires_at: Option<OffsetDateTime> = user_row
        .get::<_, Option<PrimitiveDateTime>>(12)
        .map(PrimitiveDateTime::assume_utc);
    let trial_ends_at: Option<OffsetDateTime> = user_row
        .get::<_, Option<PrimitiveDateTime>>(13)
        .map(PrimitiveDateTime::assume_utc);

    let failure_reason = if !active {
        "inactive"
    } else {
        "invalid-password"
    };
    if !active || !password_valid {
        record_login_failure(
            &mut db,
            &organization_id,
            &user_id,
            client_ip.as_deref(),
            failure_reason,
            &hostname,
            user_agent.as_deref(),
        )
        .await?;
        return Err(ApiError::Unauthorized);
    }

    let now = OffsetDateTime::now_utc();
    if is_demo && demo_expires_at.is_none_or(|exp| exp <= now) {
        return Err(ApiError::WorkspaceExpired);
    }
    if trial_ends_at.is_some_and(|exp| exp <= now) {
        return Err(ApiError::WorkspaceExpired);
    }

    if let Some(ref expected_org_id) = tenant_org_id
        && expected_org_id != &organization_id
    {
        record_login_failure(
            &mut db,
            &organization_id,
            &user_id,
            client_ip.as_deref(),
            "wrong-tenant",
            &hostname,
            user_agent.as_deref(),
        )
        .await?;
        return Err(ApiError::Unauthorized);
    }

    if tenant_org_id.is_none()
        && is_neutral_app_hostname(&hostname, root_domain)
        && !is_shared_app_hostname(&hostname, root_domain)
        && !state.config.is_super_admin_email(&normalized_email)
        && !is_demo
    {
        record_login_failure(
            &mut db,
            &organization_id,
            &user_id,
            client_ip.as_deref(),
            "neutral-host-denied",
            &hostname,
            user_agent.as_deref(),
        )
        .await?;
        return Err(ApiError::Unauthorized);
    }

    if must_change_password {
        record_login_failure(
            &mut db,
            &organization_id,
            &user_id,
            client_ip.as_deref(),
            "password-change-required",
            &hostname,
            user_agent.as_deref(),
        )
        .await?;
        return Err(ApiError::PasswordChangeRequired);
    }

    let tx = db.transaction().await?;
    let keys =
        super::passkeys::lock_account(&tx, &user_id, &organization_id, user_row.get(3)).await?;
    if let Some(assertion) = payload.assertion {
        super::passkeys::verify(
            &tx,
            &state,
            &headers,
            (&user_id, &organization_id),
            &assertion,
            &keys,
            "login",
        )
        .await?;
    } else if !keys.is_empty() {
        let response =
            super::passkeys::start_login(&tx, &state, &headers, &user_id, &organization_id, &keys)
                .await?;
        tx.commit().await?;
        return Ok(response);
    }

    let legacy_role = AppRole::from_db_str(&legacy_role_raw).ok_or(ApiError::Unauthorized)?;

    let assignment_rows = tx
        .query(
            r#"SELECT "role"::text, "organizationId", "clinicId"
               FROM "UserRoleAssignment"
               WHERE "userId" = $1
                 AND "organizationId" = $2
                 AND "active" = true"#,
            &[&user_id, &organization_id],
        )
        .await?;

    let mut raw_assignments = Vec::with_capacity(assignment_rows.len());
    for row in assignment_rows {
        let role_str: String = row.get(0);
        if let Some(role) = AppRole::from_db_str(&role_str) {
            raw_assignments.push(RoleAssignment {
                role,
                organization_id: row.get(1),
                clinic_id: row.get(2),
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
        tx.query(
            r#"SELECT "id", "name", "city"
               FROM "Clinic"
               WHERE "organizationId" = $1 AND "active" = true
               ORDER BY "name" ASC"#,
            &[&organization_id],
        )
        .await?
    } else {
        tx.query(
            r#"SELECT c."id", c."name", c."city"
               FROM "UserClinic" uc
               JOIN "Clinic" c ON c."id" = uc."clinicId"
               WHERE uc."userId" = $1
                 AND c."organizationId" = $2
                 AND c."active" = true
               ORDER BY c."name" ASC"#,
            &[&user_id, &organization_id],
        )
        .await?
    };

    let clinics: Vec<AppSessionClinic> = clinic_rows
        .into_iter()
        .map(|row| AppSessionClinic {
            id: row.get(0),
            name: row.get(1),
            city: row.get(2),
        })
        .collect();
    let clinic_ids: Vec<String> = clinics.iter().map(|c| c.id.clone()).collect();
    let active_clinic_id = if all_clinics_allowed {
        None
    } else {
        default_clinic_id(&role_assignments, &organization_id, &clinic_ids)
    };

    let workspace_expires = if is_demo {
        demo_expires_at
    } else {
        trial_ends_at
    };

    let ttl_seconds = if is_demo {
        workspace_expires
            .map(|exp| (exp - now).whole_seconds().max(60))
            .unwrap_or(60)
    } else if let Some(exp) = workspace_expires {
        (exp - now).whole_seconds().clamp(60, SESSION_TTL_SECONDS)
    } else {
        SESSION_TTL_SECONDS
    };

    let session_id = generate_session_id()?;
    let expires_dt = now + Duration::seconds(ttl_seconds);
    let session = AppSession {
        session_id: session_id.clone(),
        user_id: user_id.clone(),
        email,
        full_name,
        role: primary_role,
        roles,
        role_assignments,
        organization_id: organization_id.clone(),
        organization_name,
        organization_slug,
        organization_domain,
        is_demo,
        workspace_expires_at: workspace_expires.map(unix_millis),
        clinic_ids,
        clinics,
        active_clinic_id: active_clinic_id.clone(),
        expires_at: unix_millis(expires_dt),
    };

    let db_session_id = generate_id("sess_")?;
    let token_hash = hash_session_token(&session_id);
    let now_primitive = to_utc_primitive(now);
    let expires_primitive = to_utc_primitive(expires_dt);

    tx.execute(
        r#"INSERT INTO "Session"
            ("id", "userId", "tokenHash", "activeClinicId", "expiresAt", "createdAt", "lastSeenAt")
           VALUES ($1, $2, $3, $4, $5, $6, $6)"#,
        &[
            &db_session_id,
            &user_id,
            &token_hash,
            &active_clinic_id,
            &expires_primitive,
            &now_primitive,
        ],
    )
    .await?;

    tx.execute(
        r#"UPDATE "User" SET "lastLoginAt" = $1, "updatedAt" = $1 WHERE "id" = $2"#,
        &[&now_primitive, &user_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &organization_id,
            actor_id: Some(&user_id),
            action: "auth.login_success",
            entity_type: "User",
            entity_id: Some(&user_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "actorRole": primary_role.as_str(),
                "passkey": !keys.is_empty(),
                "hostname": hostname,
                "userAgent": user_agent,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    state.rate_limiter.reset(rate_limit_ip, &normalized_email);

    let signed_cookie = sign_session_cookie(&session, state.config.auth_secret.as_str())?;
    let cookie_header = format_session_set_cookie(
        &signed_cookie,
        ttl_seconds,
        state.config.session_cookie_secure,
    );
    let header_value = HeaderValue::from_str(&cookie_header)
        .map_err(|err| ApiError::from_internal("set_cookie_header", err))?;

    let mut response = (
        StatusCode::OK,
        Json(AuthSessionResponse { ok: true, session }),
    )
        .into_response();
    response.headers_mut().insert(SET_COOKIE, header_value);
    Ok(response)
}

pub async fn logout(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Response> {
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let user_agent = headers
        .get(USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);

    if let Ok(auth) = resolve_auth_context(&headers, &state).await {
        let mut db = state.pool.get().await?;
        let token_hash = hash_session_token(&auth.session.session_id);
        let tx = db.transaction().await?;
        tx.execute(
            r#"DELETE FROM "Session" WHERE "tokenHash" = $1"#,
            &[&token_hash],
        )
        .await?;
        write_audit_log(
            &tx,
            AuditLogEntry {
                organization_id: &auth.session.organization_id,
                actor_id: Some(&auth.session.user_id),
                action: "auth.logout",
                entity_type: "User",
                entity_id: Some(&auth.session.user_id),
                ip_address: client_ip.as_deref(),
                metadata: Some(json!({
                    "actorRole": auth.session.role.as_str(),
                    "userAgent": user_agent,
                })),
            },
        )
        .await?;
        tx.commit().await?;
    } else if let Some(raw_cookie) = extract_session_cookie(&headers)
        && let Some(cookie_session) =
            verify_session_cookie(&raw_cookie, state.config.auth_secret.as_str())
    {
        let db = state.pool.get().await?;
        let token_hash = hash_session_token(&cookie_session.session_id);
        let _ = db
            .execute(
                r#"DELETE FROM "Session" WHERE "tokenHash" = $1"#,
                &[&token_hash],
            )
            .await;
    }

    let clear_header = format_clear_session_cookie(state.config.session_cookie_secure);
    let header_value = HeaderValue::from_str(&clear_header)
        .map_err(|err| ApiError::from_internal("clear_cookie_header", err))?;

    let mut response = (StatusCode::OK, Json(OkResponse { ok: true })).into_response();
    response.headers_mut().insert(SET_COOKIE, header_value);
    Ok(response)
}

pub async fn me(auth: AuthContext) -> impl IntoResponse {
    Json(MeResponse {
        session: auth.session,
    })
}

pub async fn switch_clinic(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<SwitchClinicRequest>,
) -> ApiResult<Response> {
    let target_clinic_id = payload
        .clinic_id
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());

    let role_ctx = auth.session.role_context();
    let all_clinics_allowed = can_use_all_clinics(role_ctx);

    match target_clinic_id.as_deref() {
        None => {
            if !all_clinics_allowed {
                return Err(ApiError::Forbidden);
            }
        }
        Some(clinic_id) => {
            if !auth.session.clinic_ids.iter().any(|id| id == clinic_id) {
                return Err(ApiError::Forbidden);
            }
        }
    }

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let user_agent = headers
        .get(USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    if let Some(ref clinic_id) = target_clinic_id {
        let valid_clinic = tx
            .query_opt(
                r#"SELECT 1
                   FROM "Clinic"
                   WHERE "id" = $1
                     AND "organizationId" = $2
                     AND "active" = true"#,
                &[clinic_id, &auth.session.organization_id],
            )
            .await?;
        if valid_clinic.is_none() {
            return Err(ApiError::Forbidden);
        }
    }

    let now = OffsetDateTime::now_utc();
    let now_primitive = to_utc_primitive(now);
    let token_hash = hash_session_token(&auth.session.session_id);

    let updated = tx
        .execute(
            r#"UPDATE "Session"
               SET "activeClinicId" = $1, "lastSeenAt" = $2
               WHERE "tokenHash" = $3 AND "userId" = $4"#,
            &[
                &target_clinic_id,
                &now_primitive,
                &token_hash,
                &auth.session.user_id,
            ],
        )
        .await?;

    if updated != 1 {
        return Err(ApiError::Unauthorized);
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id: Some(&auth.session.user_id),
            action: "auth.switch_clinic",
            entity_type: "Session",
            entity_id: target_clinic_id.as_deref(),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "actorRole": auth.session.role.as_str(),
                "activeClinicId": target_clinic_id,
                "userAgent": user_agent,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    let mut updated_session = auth.session;
    updated_session.active_clinic_id = target_clinic_id;

    let remaining_seconds = ((updated_session.expires_at - unix_millis(now)) / 1000).max(60);
    let signed_cookie = sign_session_cookie(&updated_session, state.config.auth_secret.as_str())?;
    let cookie_header = format_session_set_cookie(
        &signed_cookie,
        remaining_seconds,
        state.config.session_cookie_secure,
    );
    let header_value = HeaderValue::from_str(&cookie_header)
        .map_err(|err| ApiError::from_internal("rotate_cookie_header", err))?;

    let mut response = (
        StatusCode::OK,
        Json(AuthSessionResponse {
            ok: true,
            session: updated_session,
        }),
    )
        .into_response();
    response.headers_mut().insert(SET_COOKIE, header_value);
    Ok(response)
}

async fn record_login_failure(
    db: &mut deadpool_postgres::Client,
    organization_id: &str,
    user_id: &str,
    ip_address: Option<&str>,
    reason: &str,
    hostname: &str,
    user_agent: Option<&str>,
) -> ApiResult<()> {
    let tx = db.transaction().await?;
    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id,
            actor_id: None,
            action: "auth.login_failed",
            entity_type: "User",
            entity_id: Some(user_id),
            ip_address,
            metadata: Some(json!({
                "reason": reason,
                "hostname": hostname,
                "userAgent": user_agent,
            })),
        },
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForgotPasswordRequest {
    pub email: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ForgotPasswordResponse {
    pub ok: bool,
    pub sent: bool,
}

/// Request a password reset link without revealing whether the account exists.
pub async fn forgot_password(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<ForgotPasswordRequest>,
) -> ApiResult<Json<ForgotPasswordResponse>> {
    let normalized_email = payload.email.trim().to_ascii_lowercase();
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let rate_ip = client_ip.as_deref().unwrap_or("unknown");

    // Always return the same success payload to prevent account enumeration.
    let generic_ok = Json(ForgotPasswordResponse {
        ok: true,
        sent: true,
    });

    if normalized_email.is_empty()
        || !normalized_email.contains('@')
        || state
            .rate_limiter
            .check_and_record(rate_ip, &format!("forgot:{normalized_email}"))
            .is_err()
    {
        return Ok(generic_ok);
    }

    let hostname = extract_hostname(&headers, &state.config);
    let tenant_slug = tenant_slug_from_hostname(&hostname, &state.config.app_root_domain);

    let Ok(mut db) = state.pool.get().await else {
        return Ok(generic_ok);
    };

    let tenant_org_id = if let Some(slug) = tenant_slug.as_deref() {
        match db
            .query_opt(
                r#"SELECT "id" FROM "Organization" WHERE "slug" = $1 LIMIT 1"#,
                &[&slug],
            )
            .await
        {
            Ok(Some(row)) => Some(row.get::<_, String>(0)),
            _ => return Ok(generic_ok),
        }
    } else {
        None
    };

    let Ok(Some(user_row)) = db
        .query_opt(
            r#"
            SELECT u."id", u."organizationId", u."email", u."active",
                   (SELECT uc."clinicId" FROM "UserClinic" uc
                    WHERE uc."userId" = u."id" LIMIT 1) AS clinic_id,
                   u."fullName"
            FROM "User" u
            WHERE lower(u."email") = $1
            LIMIT 1
            "#,
            &[&normalized_email],
        )
        .await
    else {
        return Ok(generic_ok);
    };

    let user_id: String = user_row.get(0);
    let org_id: String = user_row.get(1);
    let user_email: String = user_row.get(2);
    let active: bool = user_row.get(3);
    let clinic_id: Option<String> = user_row.get(4);
    let full_name: String = user_row.get(5);

    let domain_allowed = tenant_org_id
        .as_deref()
        .is_none_or(|expected| expected == org_id);
    if !active || !domain_allowed {
        return Ok(generic_ok);
    }

    let Ok(raw_token) = generate_session_id() else {
        return Ok(generic_ok);
    };
    let token_hash = hash_session_token(&raw_token);
    let Ok(token_id) = generate_id("prt_") else {
        return Ok(generic_ok);
    };
    let Ok(notif_id) = generate_id("ntf_") else {
        return Ok(generic_ok);
    };
    let now = OffsetDateTime::now_utc();
    let now_ts = to_utc_primitive(now);
    let expires_ts = to_utc_primitive(now + Duration::hours(1));

    if let Ok(tx) = db.transaction().await {
        // A new reset request retires older live tokens for this account.
        // Keeping this in the same transaction prevents two valid reset links
        // from being issued during concurrent requests.
        if tx
            .execute(
                r#"
                UPDATE "PasswordResetToken"
                   SET "usedAt" = $1
                 WHERE "userId" = $2
                   AND "purpose" = 'PASSWORD_RESET'
                   AND "usedAt" IS NULL
                   AND "expiresAt" > $1
                "#,
                &[&now_ts, &user_id],
            )
            .await
            .is_err()
        {
            return Ok(generic_ok);
        }
        let inserted_token = tx
            .execute(
                r#"
                INSERT INTO "PasswordResetToken" (
                    "id", "organizationId", "userId", "tokenHash", "purpose",
                    "expiresAt", "createdAt"
                ) VALUES ($1, $2, $3, $4, 'PASSWORD_RESET', $5, $6)
                "#,
                &[
                    &token_id,
                    &org_id,
                    &user_id,
                    &token_hash,
                    &expires_ts,
                    &now_ts,
                ],
            )
            .await;

        if inserted_token.is_ok() {
            let meta = json!({ "purpose": "PASSWORD_RESET" });
            let inserted_notification = tx
                .execute(
                    r#"
                    INSERT INTO "Notification" (
                        "id", "organizationId", "clinicId", "userId", "channel",
                        "status", "templateKey", "recipient", "subject", "body",
                        "scheduledAt", "metadata", "createdAt", "updatedAt"
                    ) VALUES (
                        $1, $2, $3, $4, 'EMAIL'::"NotificationChannel",
                        'SCHEDULED'::"NotificationStatus", 'PASSWORD_RESET', $5,
                        'Đặt lại mật khẩu Codexdentist',
                        'A password reset email was requested for this account.',
                        $6, $7, $6, $6
                    )
                    "#,
                    &[
                        &notif_id,
                        &org_id,
                        &clinic_id,
                        &user_id,
                        &user_email,
                        &now_ts,
                        &meta,
                    ],
                )
                .await;

            let _ = write_audit_log(
                &tx,
                AuditLogEntry {
                    organization_id: &org_id,
                    actor_id: None,
                    action: "user.password_reset_requested",
                    entity_type: "User",
                    entity_id: Some(&user_id),
                    ip_address: client_ip.as_deref(),
                    metadata: Some(json!({ "notificationId": notif_id })),
                },
            )
            .await;
            let committed = tx.commit().await.is_ok();
            if committed && inserted_notification.is_ok() {
                // Deliver in the background so response time does not reveal
                // whether the account exists. The link is never stored.
                let link = password_link(&state.config.app_base_url, &raw_token);
                let delivery = CredentialDelivery {
                    notification_id: notif_id,
                    organization_id: org_id,
                    clinic_id,
                    user_id,
                    recipient: user_email,
                    subject: "Đặt lại mật khẩu Codexdentist".to_owned(),
                    body: render_password_email(&full_name, &link, now + Duration::hours(1), false),
                    template_key: "PASSWORD_RESET",
                };
                tokio::spawn(async move {
                    deliver_credential_now(&state, delivery).await;
                });
            }
        }
    }

    Ok(generic_ok)
}
