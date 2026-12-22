use crate::{
    AppState,
    db::{AuditLogEntry, write_audit_log},
    error::{ApiError, ApiResult},
    security::{extract_client_ip, extract_hostname, verify_password_async},
    session::{AuthContext, generate_session_id, hash_session_token},
};
use axum::{
    Json,
    extract::State,
    http::{
        HeaderMap, StatusCode,
        header::{COOKIE, ORIGIN, SET_COOKIE},
    },
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use tokio_postgres::Transaction;
use webauthn_rs::prelude::*;
use zeroize::Zeroizing;

fn webauthn(state: &AppState, headers: &HeaderMap) -> ApiResult<Webauthn> {
    let origin = Url::parse(
        headers
            .get(ORIGIN)
            .and_then(|h| h.to_str().ok())
            .ok_or(ApiError::Forbidden)?,
    )
    .map_err(|_| ApiError::Forbidden)?;
    let host = extract_hostname(headers, &state.config);
    if origin.host_str() != Some(host.as_str())
        || (origin.scheme() != "https" && (state.config.is_production || host != "localhost"))
    {
        return Err(ApiError::Forbidden);
    }
    WebauthnBuilder::new(&state.config.app_root_domain, &origin)
        .and_then(|builder| builder.rp_name("Codexdentist").build())
        .map_err(|_| ApiError::Forbidden)
}

fn decode<T: DeserializeOwned>(value: Value) -> ApiResult<T> {
    serde_json::from_value(value).map_err(|e| ApiError::from_internal("passkey_decode", e))
}

pub(super) async fn lock_account(
    tx: &Transaction<'_>,
    uid: &str,
    org: &str,
    password_hash: &str,
) -> ApiResult<Vec<Passkey>> {
    tx.query_opt(r#"SELECT 1 FROM "User" WHERE id=$1 AND "organizationId"=$2 AND active AND NOT "mustChangePassword" AND "passwordHash"=$3 FOR UPDATE"#,&[&uid,&org,&password_hash]).await?.ok_or(ApiError::Unauthorized)?;
    tx.query(
        r#"SELECT credential FROM "PasskeyCredential" WHERE "userId"=$1 AND "organizationId"=$2"#,
        &[&uid, &org],
    )
    .await?
    .iter()
    .map(|r| decode(r.get(0)))
    .collect()
}

const COOKIE_NAME: &str = "codexdentist_webauthn";
async fn challenge(
    tx: &Transaction<'_>,
    session: (&str, &str),
    kind: &str,
    pending: impl Serialize,
    options: impl Serialize,
    secure: bool,
) -> ApiResult<Response> {
    let (uid, org) = session;
    let token = generate_session_id()?;
    let value =
        serde_json::to_value(pending).map_err(|e| ApiError::from_internal("passkey_state", e))?;
    tx.execute(
        r#"DELETE FROM "PasskeyChallenge" WHERE "expiresAt" <= NOW() AT TIME ZONE 'UTC'"#,
        &[],
    )
    .await?;
    tx.execute(r#"INSERT INTO "PasskeyChallenge"(id,"userId","organizationId",kind,state,"expiresAt") VALUES ($1,$2,$3,$4,$5,(NOW() AT TIME ZONE 'UTC')+interval '5 minutes')"#,&[&hash_session_token(&token),&uid,&org,&kind,&value]).await?;
    let cookie = format!(
        "{COOKIE_NAME}={token}; HttpOnly; SameSite=Strict; Path=/api/v1/; Max-Age=300{}",
        if secure { "; Secure" } else { "" }
    );
    let (status, body) = if kind.starts_with("register/") {
        (StatusCode::OK, json!({"options":options}))
    } else {
        (
            StatusCode::UNAUTHORIZED,
            json!({"error":"passkey_required","options":options}),
        )
    };
    Ok((status, [(SET_COOKIE, cookie)], Json(body)).into_response())
}

async fn consume<T: DeserializeOwned>(
    tx: &Transaction<'_>,
    headers: &HeaderMap,
    uid: &str,
    org: &str,
    kind: &str,
) -> ApiResult<T> {
    let token = headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|h| h.to_str().ok())
        .flat_map(|s| s.split(';'))
        .filter_map(|s| s.trim().split_once('='))
        .find(|(name, _)| *name == COOKIE_NAME)
        .ok_or(ApiError::Unauthorized)?
        .1;
    let row=tx.query_opt(r#"DELETE FROM "PasskeyChallenge" WHERE id=$1 AND "userId"=$2 AND "organizationId"=$3 AND kind=$4 AND "expiresAt">NOW() AT TIME ZONE 'UTC' RETURNING state"#,&[&hash_session_token(token),&uid,&org,&kind]).await?.ok_or(ApiError::Unauthorized)?;
    decode(row.get(0))
}

pub(super) async fn start_login(
    tx: &Transaction<'_>,
    state: &AppState,
    headers: &HeaderMap,
    uid: &str,
    org: &str,
    keys: &[Passkey],
) -> ApiResult<Response> {
    let (options, pending) = webauthn(state, headers)?
        .start_passkey_authentication(keys)
        .map_err(|_| ApiError::Unauthorized)?;
    challenge(
        tx,
        (uid, org),
        "login",
        pending,
        options,
        state.config.session_cookie_secure,
    )
    .await
}

pub(super) async fn verify(
    tx: &Transaction<'_>,
    state: &AppState,
    headers: &HeaderMap,
    account: (&str, &str),
    assertion: &PublicKeyCredential,
    keys: &[Passkey],
    kind: &str,
) -> ApiResult<()> {
    let (uid, org) = account;
    let pending: PasskeyAuthentication = consume(tx, headers, uid, org, kind).await?;
    let result = webauthn(state, headers)?
        .finish_passkey_authentication(assertion, &pending)
        .map_err(|_| ApiError::Unauthorized)?;
    if !result.user_verified() {
        return Err(ApiError::Unauthorized);
    }
    let mut key = keys
        .iter()
        .find(|k| k.cred_id() == result.cred_id())
        .ok_or(ApiError::Unauthorized)?
        .clone();
    key.update_credential(&result);
    let counter = i64::from(result.counter());
    let value =
        serde_json::to_value(&key).map_err(|e| ApiError::from_internal("passkey_update", e))?;
    let changed=tx.execute(r#"UPDATE "PasskeyCredential" SET credential=$1,counter=$2,"lastUsedAt"=NOW() WHERE id=$3 AND "userId"=$4 AND "organizationId"=$5 AND (counter=0 OR counter<$2)"#,&[&value,&counter,&hex::encode(key.cred_id().as_slice()),&uid,&org]).await?;
    if changed != 1 {
        return Err(ApiError::Unauthorized);
    }
    Ok(())
}

#[derive(Deserialize)]
pub struct Change {
    password: String,
    assertion: Option<PublicKeyCredential>,
    id: Option<String>,
}

pub async fn list(State(state): State<AppState>, auth: AuthContext) -> ApiResult<Json<Value>> {
    let rows=state.pool.get().await?.query(r#"SELECT id,"createdAt"::text FROM "PasskeyCredential" WHERE "userId"=$1 AND "organizationId"=$2 ORDER BY "createdAt""#,&[&auth.session.user_id,&auth.session.organization_id]).await?;
    Ok(Json(
        json!({"keys":rows.iter().map(|r|json!({"id":r.get::<_,String>(0),"created":r.get::<_,String>(1)})).collect::<Vec<_>>()}),
    ))
}

pub async fn register_start(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(change): Json<Change>,
) -> ApiResult<Response> {
    change_keys(state, auth, headers, change, None).await
}
pub async fn remove(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(mut change): Json<Change>,
) -> ApiResult<Response> {
    let id = change
        .id
        .take()
        .ok_or(ApiError::BadRequest("Select a passkey."))?;
    change_keys(state, auth, headers, change, Some(id)).await
}
async fn change_keys(
    state: AppState,
    auth: AuthContext,
    headers: HeaderMap,
    change: Change,
    remove: Option<String>,
) -> ApiResult<Response> {
    let s = &auth.session;
    let uid = &s.user_id;
    let org = &s.organization_id;
    let ip = extract_client_ip(&headers, state.config.trusted_proxy);
    state
        .rate_limiter
        .check_and_record(ip.as_deref().unwrap_or("direct"), &s.email)?;
    let mut db = state.pool.get().await?;
    let hash: String = db
        .query_one(
            r#"SELECT "passwordHash" FROM "User" WHERE id=$1 AND "organizationId"=$2"#,
            &[uid, org],
        )
        .await?
        .get(0);
    if change.password.len() > 512
        || !verify_password_async(Zeroizing::new(change.password), hash.clone()).await?
    {
        return Err(ApiError::Unauthorized);
    }
    let tx = db.transaction().await?;
    let keys = lock_account(&tx, uid, org, &hash).await?;
    let session = check_session(&tx, s).await?;
    let rp = webauthn(&state, &headers)?;
    let kind = format!("manage/{session}/{}", remove.as_deref().unwrap_or("add"));
    if !keys.is_empty() {
        if let Some(assertion) = change.assertion {
            verify(&tx, &state, &headers, (uid, org), &assertion, &keys, &kind).await?;
        } else {
            let (options, pending) = rp
                .start_passkey_authentication(&keys)
                .map_err(|_| ApiError::Unauthorized)?;
            let response = challenge(
                &tx,
                (uid, org),
                &kind,
                pending,
                options,
                state.config.session_cookie_secure,
            )
            .await?;
            tx.commit().await?;
            return Ok(response);
        }
    }
    let response = if let Some(id) = remove {
        if tx.execute(r#"DELETE FROM "PasskeyCredential" WHERE "userId"=$1 AND "organizationId"=$2 AND id=$3"#,&[uid,org,&id]).await?!=1{return Err(ApiError::NotFound)}
        changed(&tx, s, "auth.passkey_removed").await?;
        Json(json!({"ok":true})).into_response()
    } else {
        if keys.len() >= 8 {
            return Err(ApiError::Conflict("Passkey limit reached."));
        }
        let exclusions = keys.iter().map(|k| k.cred_id().clone()).collect();
        let handle =
            Uuid::parse_str(&hash_session_token(uid)[..32]).map_err(|_| ApiError::Internal)?;
        let (options, pending) = rp
            .start_passkey_registration(handle, &s.email, &s.full_name, Some(exclusions))
            .map_err(|_| ApiError::Forbidden)?;
        challenge(
            &tx,
            (uid, org),
            &format!("register/{session}"),
            pending,
            options,
            state.config.session_cookie_secure,
        )
        .await?
    };
    tx.commit().await?;
    state
        .rate_limiter
        .reset(ip.as_deref().unwrap_or("direct"), &s.email);
    Ok(response)
}

async fn check_session(tx: &Transaction<'_>, s: &crate::session::AppSession) -> ApiResult<String> {
    let session = hash_session_token(&s.session_id);
    tx.query_opt(r#"SELECT 1 FROM "Session" WHERE "userId"=$1 AND "tokenHash"=$2 AND "expiresAt">NOW() AT TIME ZONE 'UTC' FOR UPDATE"#,&[&s.user_id,&session]).await?.ok_or(ApiError::Unauthorized)?;
    Ok(session)
}

async fn changed(
    tx: &Transaction<'_>,
    s: &crate::session::AppSession,
    action: &'static str,
) -> ApiResult<()> {
    tx.execute(
        r#"DELETE FROM "Session" WHERE "userId"=$1 AND "tokenHash"<>$2"#,
        &[&s.user_id, &hash_session_token(&s.session_id)],
    )
    .await?;
    tx.execute(
        r#"DELETE FROM "PasskeyChallenge" WHERE "userId"=$1"#,
        &[&s.user_id],
    )
    .await?;
    write_audit_log(
        tx,
        AuditLogEntry {
            organization_id: &s.organization_id,
            actor_id: Some(&s.user_id),
            action,
            entity_type: "User",
            entity_id: Some(&s.user_id),
            metadata: None,
            ip_address: None,
        },
    )
    .await
}

pub async fn register_finish(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(credential): Json<RegisterPublicKeyCredential>,
) -> ApiResult<Json<Value>> {
    let s = &auth.session;
    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    tx.query_opt(r#"SELECT 1 FROM "User" WHERE id=$1 AND "organizationId"=$2 AND active AND NOT "mustChangePassword" FOR UPDATE"#,&[&s.user_id,&s.organization_id]).await?.ok_or(ApiError::Unauthorized)?;
    let session = check_session(&tx, s).await?;
    let pending: PasskeyRegistration = consume(
        &tx,
        &headers,
        &s.user_id,
        &s.organization_id,
        &format!("register/{session}"),
    )
    .await?;
    let key = webauthn(&state, &headers)?
        .finish_passkey_registration(&credential, &pending)
        .map_err(|_| ApiError::Forbidden)?;
    let id = hex::encode(key.cred_id().as_slice());
    let value =
        serde_json::to_value(key).map_err(|e| ApiError::from_internal("passkey_serialize", e))?;
    if tx.execute(r#"INSERT INTO "PasskeyCredential"(id,"userId","organizationId",credential) VALUES ($1,$2,$3,$4) ON CONFLICT DO NOTHING"#,&[&id,&s.user_id,&s.organization_id,&value]).await?!=1{return Err(ApiError::Conflict("Passkey already in use."))}
    changed(&tx, s, "auth.passkey_added").await?;
    tx.commit().await?;
    Ok(Json(json!({"ok":true})))
}
