use crate::AppState;
use crate::config::{AppConfig, TrustedProxyProvider};
use crate::error::{ApiError, ApiResult};
use axum::extract::{Request, State};
use axum::http::header::{
    CACHE_CONTROL, CONTENT_SECURITY_POLICY, HOST, HeaderName, HeaderValue, ORIGIN, REFERRER_POLICY,
    STRICT_TRANSPORT_SECURITY, X_CONTENT_TYPE_OPTIONS, X_FRAME_OPTIONS,
};
use axum::http::{HeaderMap, Method, Uri};
use axum::middleware::Next;
use axum::response::{IntoResponse, Redirect, Response};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

pub const PASSWORD_HASH_ITERATIONS: u32 = 600_000;
const LEGACY_PASSWORD_ITERATIONS: u32 = 310_000;

const SYSTEM_SUBDOMAINS: &[&str] = &[
    "admin",
    "app",
    "demo",
    "docs",
    "odontogram",
    "status",
    "www",
];

/// Hosts under the root domain that belong to other services and keep their own pages.
const SERVICE_SUBDOMAINS: &[&str] = &["api", "assets", "billing", "mail", "static", "support"];

pub fn hash_password(password: &str) -> ApiResult<String> {
    let mut salt_bytes = [0u8; 16];
    getrandom::fill(&mut salt_bytes)
        .map_err(|err| ApiError::from_internal("password_salt", err))?;
    let salt = hex::encode(salt_bytes);
    let mut derived = Zeroizing::new([0u8; 32]);
    pbkdf2::pbkdf2_hmac::<Sha256>(
        password.as_bytes(),
        salt.as_bytes(),
        PASSWORD_HASH_ITERATIONS,
        &mut *derived,
    );
    Ok(format!(
        "pbkdf2_sha256${PASSWORD_HASH_ITERATIONS}${salt}${}",
        hex::encode(derived.as_slice())
    ))
}

pub fn verify_password(password: &str, password_hash: &str) -> bool {
    let mut parts = password_hash.split('$');
    let (Some(algorithm), Some(iterations_raw), Some(salt), Some(expected_hex), None) = (
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
    ) else {
        return false;
    };

    if algorithm != "pbkdf2_sha256" || salt.is_empty() {
        return false;
    }

    let iterations = match iterations_raw {
        "310000" => LEGACY_PASSWORD_ITERATIONS,
        "600000" => PASSWORD_HASH_ITERATIONS,
        _ => return false,
    };

    let mut expected = Zeroizing::new([0u8; 32]);
    if hex::decode_to_slice(expected_hex, &mut *expected).is_err() {
        return false;
    }

    let mut derived = Zeroizing::new([0u8; 32]);
    pbkdf2::pbkdf2_hmac::<Sha256>(
        password.as_bytes(),
        salt.as_bytes(),
        iterations,
        &mut *derived,
    );

    bool::from(derived.ct_eq(&*expected))
}

pub async fn verify_password_async(
    password: Zeroizing<String>,
    password_hash: String,
) -> ApiResult<bool> {
    tokio::task::spawn_blocking(move || verify_password(&password, &password_hash))
        .await
        .map_err(|err| ApiError::from_internal("verify_password_task", err))
}

pub fn verify_same_origin(
    headers: &HeaderMap,
    expected_origin: &str,
    app_root_domain: &str,
) -> ApiResult<()> {
    let mut origin_values = headers.get_all(ORIGIN).iter();
    let Some(first) = origin_values.next() else {
        return Err(ApiError::CsrfRejected);
    };
    if origin_values.next().is_some() {
        return Err(ApiError::CsrfRejected);
    }

    let Ok(origin_raw) = first.to_str() else {
        return Err(ApiError::CsrfRejected);
    };
    let origin = origin_raw.trim().trim_end_matches('/');
    let expected = expected_origin.trim().trim_end_matches('/');

    if origin.eq_ignore_ascii_case(expected) {
        return Ok(());
    }

    // Permit valid tenant subdomains under the configured root domain when matching Host.
    if let Some((expected_scheme, _)) = expected.split_once("://")
        && let Some((origin_scheme, origin_authority)) = origin.split_once("://")
        && origin_scheme.eq_ignore_ascii_case(expected_scheme)
        && !origin_authority.contains('/')
    {
        let origin_host = normalize_hostname(origin_authority);
        if tenant_slug_from_hostname(&origin_host, app_root_domain).is_some() {
            let host_matches = headers
                .get(HOST)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|h| normalize_hostname(h) == origin_host);
            if host_matches {
                return Ok(());
            }
        }
    }

    Err(ApiError::CsrfRejected)
}

/// A clinic's own server is opened from other machines by its address on the local
/// network, which `APP_BASE_URL` does not name: the page must come from that same address.
/// Public names are left out, so a foreign site cannot point its own name at the server.
fn is_same_local_network_origin(headers: &HeaderMap) -> bool {
    let (Some(origin), Some(host)) = (
        headers.get(ORIGIN).and_then(|v| v.to_str().ok()),
        headers.get(HOST).and_then(|v| v.to_str().ok()),
    ) else {
        return false;
    };
    let Some((scheme, authority)) = origin.trim().split_once("://") else {
        return false;
    };
    let name = normalize_hostname(host);
    let literal = name.trim_start_matches('[').trim_end_matches(']');
    matches!(scheme, "http" | "https")
        && authority.eq_ignore_ascii_case(host.trim())
        && (literal.parse::<std::net::IpAddr>().is_ok()
            || (!name.is_empty() && !name.contains('.'))
            || [".local", ".lan", ".internal", ".home.arpa"]
                .iter()
                .any(|suffix| name.ends_with(suffix)))
}

pub fn verify_request_origin(headers: &HeaderMap, config: &AppConfig) -> ApiResult<()> {
    if config.self_hosted
        && headers.get_all(ORIGIN).iter().count() == 1
        && is_same_local_network_origin(headers)
    {
        return Ok(());
    }
    verify_same_origin(headers, config.expected_origin(), &config.app_root_domain)
}

pub fn is_mutating_method(method: &Method) -> bool {
    matches!(
        *method,
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE
    )
}

pub fn normalize_hostname(host: &str) -> String {
    let trimmed = host.trim().to_lowercase();
    if let Some((without_port, port)) = trimmed.rsplit_once(':')
        && !without_port.is_empty()
        && port.bytes().all(|b| b.is_ascii_digit())
    {
        return without_port.to_owned();
    }
    trimmed
}

pub fn is_local_hostname(hostname: &str) -> bool {
    let host = normalize_hostname(hostname);
    host.is_empty()
        || host == "localhost"
        || host == "127.0.0.1"
        || host == "[::1]"
        || host.ends_with(".localhost")
}

pub fn system_subdomain_from_hostname<'a>(hostname: &str, root_domain: &str) -> Option<&'a str> {
    let host = normalize_hostname(hostname);
    let suffix = format!(".{}", root_domain.to_lowercase());
    let prefix = host.strip_suffix(&suffix)?;
    SYSTEM_SUBDOMAINS
        .iter()
        .copied()
        .find(|subdomain| *subdomain == prefix)
}

pub fn tenant_slug_from_hostname(hostname: &str, root_domain: &str) -> Option<String> {
    let host = normalize_hostname(hostname);
    let root = root_domain.to_lowercase();

    if host.is_empty()
        || is_local_hostname(&host)
        || host == root
        || system_subdomain_from_hostname(&host, &root).is_some()
    {
        return None;
    }

    let suffix = format!(".{root}");
    let slug = host.strip_suffix(&suffix)?;
    if slug.is_empty() || slug.contains('.') {
        return None;
    }
    Some(slug.to_owned())
}

pub fn is_neutral_app_hostname(hostname: &str, root_domain: &str) -> bool {
    let host = normalize_hostname(hostname);
    let root = root_domain.to_lowercase();
    host == root || host == format!("app.{root}") || host == format!("admin.{root}")
}

pub fn is_shared_app_hostname(hostname: &str, root_domain: &str) -> bool {
    let host = normalize_hostname(hostname);
    let root = root_domain.to_lowercase();
    host == root || host == format!("www.{root}") || host == format!("app.{root}")
}

/// Where an old workspace link (`clinic.example.com/patients?...`) lives now: the same page on
/// the shared host. `None` for the shared host itself, for service hosts and for files.
pub fn shared_host_location(hostname: &str, root_domain: &str, uri: &Uri) -> Option<String> {
    let host = normalize_hostname(hostname);
    let root = root_domain.to_lowercase();
    let is_page_alias = host == format!("app.{root}") || host == format!("www.{root}");
    let is_workspace = tenant_slug_from_hostname(&host, &root)
        .is_some_and(|slug| !SERVICE_SUBDOMAINS.contains(&slug.as_str()));
    if !is_page_alias && !is_workspace {
        return None;
    }

    let path = uri.path();
    let last_segment = path.rsplit('/').next().unwrap_or_default();
    if path == "/api" || path.starts_with("/api/") || last_segment.contains('.') {
        return None;
    }
    let path = if path == "/" { "/login" } else { path };
    let query = uri.query().map(|q| format!("?{q}")).unwrap_or_default();
    Some(format!("https://{root}{path}{query}"))
}

pub async fn shared_host_redirect_middleware(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    if matches!(*req.method(), Method::GET | Method::HEAD)
        && let Some(location) = shared_host_location(
            &extract_hostname(req.headers(), &state.config),
            &state.config.app_root_domain,
            req.uri(),
        )
    {
        return Redirect::temporary(&location).into_response();
    }
    next.run(req).await
}

pub fn extract_hostname(headers: &HeaderMap, config: &AppConfig) -> String {
    let direct = headers
        .get(HOST)
        .and_then(|v| v.to_str().ok())
        .map(normalize_hostname)
        .unwrap_or_default();

    let forwarded = headers
        .get(HeaderName::from_static("x-forwarded-host"))
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map(normalize_hostname)
        .unwrap_or_default();

    let can_trust_forwarded = config.trusted_proxy != TrustedProxyProvider::None
        || (!config.is_production && is_local_hostname(&direct));

    if can_trust_forwarded && !forwarded.is_empty() {
        forwarded
    } else {
        direct
    }
}

pub fn extract_client_ip(
    headers: &HeaderMap,
    trusted_proxy: TrustedProxyProvider,
) -> Option<String> {
    match trusted_proxy {
        TrustedProxyProvider::Cloudflare => headers
            .get(HeaderName::from_static("cf-connecting-ip"))
            .and_then(|v| v.to_str().ok())
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty() && v.len() <= 64),
        TrustedProxyProvider::ReverseProxy => headers
            .get(HeaderName::from_static("x-forwarded-for"))
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(',').next())
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty() && v.len() <= 64),
        TrustedProxyProvider::None => None,
    }
}

#[derive(Debug, Clone)]
struct RateBucket {
    count: u32,
    window_start: Instant,
}

#[derive(Debug, Clone)]
pub struct LoginRateLimiter {
    inner: Arc<Mutex<HashMap<[u8; 32], RateBucket>>>,
    max_attempts: u32,
    window: Duration,
    max_buckets: usize,
}

impl LoginRateLimiter {
    pub fn new(max_attempts: u32, window: Duration, max_buckets: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(HashMap::new())),
            max_attempts,
            window,
            max_buckets: max_buckets.max(1),
        }
    }

    pub fn default_limiter() -> Self {
        Self::new(8, Duration::from_secs(600), 10_000)
    }

    /// Attempts per client address across all emails. Generous enough for a clinic
    /// whose whole staff signs in from one address.
    pub fn per_ip_limiter() -> Self {
        Self::new(60, Duration::from_secs(600), 10_000)
    }

    pub fn check_and_record(&self, ip: &str, normalized_email: &str) -> ApiResult<()> {
        let key = bucket_key(ip, normalized_email);
        let now = Instant::now();
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        if let Some(bucket) = guard.get_mut(&key) {
            if now.duration_since(bucket.window_start) >= self.window {
                bucket.count = 1;
                bucket.window_start = now;
                return Ok(());
            }
            if bucket.count >= self.max_attempts {
                return Err(ApiError::RateLimited);
            }
            bucket.count += 1;
            return Ok(());
        }

        if guard.len() >= self.max_buckets {
            let window = self.window;
            guard.retain(|_, b| now.duration_since(b.window_start) < window);
            if guard.len() >= self.max_buckets
                && let Some(oldest_key) = guard
                    .iter()
                    .min_by_key(|(_, b)| b.window_start)
                    .map(|(k, _)| *k)
            {
                guard.remove(&oldest_key);
            }
        }

        guard.insert(
            key,
            RateBucket {
                count: 1,
                window_start: now,
            },
        );
        Ok(())
    }

    pub fn reset(&self, ip: &str, normalized_email: &str) {
        let key = bucket_key(ip, normalized_email);
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.remove(&key);
    }

    pub fn bucket_count(&self) -> usize {
        let guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.len()
    }
}

fn bucket_key(ip: &str, normalized_email: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(ip.as_bytes());
    hasher.update(b"\0");
    hasher.update(normalized_email.as_bytes());
    hasher.finalize().into()
}

const SPA_CONTENT_SECURITY_POLICY: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: https:; font-src 'self' data:; connect-src 'self'; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'";

pub async fn security_headers_middleware(req: Request, next: Next) -> Response {
    let path = req.uri().path();
    let is_api_path = path == "/api" || path.starts_with("/api/");
    let mut response = next.run(req).await;
    let headers = response.headers_mut();

    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(REFERRER_POLICY, HeaderValue::from_static("same-origin"));
    headers.insert(
        CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(SPA_CONTENT_SECURITY_POLICY),
    );
    // Browsers ignore this header on plain-HTTP responses such as LAN installs.
    headers.insert(
        STRICT_TRANSPORT_SECURITY,
        HeaderValue::from_static("max-age=31536000"),
    );

    if is_api_path {
        headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }

    response
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    const NODE_VECTOR_310K: &str = "pbkdf2_sha256$310000$0123456789abcdef0123456789abcdef$c6121d22f30305704a0909551887b14f1e42cd8c0ad18476f393b5e66c6c9075";
    const NODE_VECTOR_600K: &str = "pbkdf2_sha256$600000$0123456789abcdef0123456789abcdef$90786d104b9d6b1a6871a44e1b4ab36e116228f573f1d945b7e48c3fe43e8c68";

    #[test]
    fn old_workspace_links_open_the_same_page_on_the_shared_host() {
        let to = |host: &str, uri: &str| {
            shared_host_location(host, "example.com", &uri.parse::<Uri>().unwrap())
        };
        assert_eq!(
            to("clinic.example.com", "/reset-password?token=a%2Fb").as_deref(),
            Some("https://example.com/reset-password?token=a%2Fb")
        );
        assert_eq!(
            to("www.example.com", "/").as_deref(),
            Some("https://example.com/login")
        );
        for (host, uri) in [
            ("example.com", "/dashboard"),
            ("status.example.com", "/dashboard"),
            ("mail.example.com", "/dashboard"),
            ("a.b.example.com", "/dashboard"),
            ("clinic.other.test", "/dashboard"),
            ("localhost", "/dashboard"),
            ("clinic.example.com", "/api/v1/health"),
            ("clinic.example.com", "/assets/app.js"),
        ] {
            assert_eq!(to(host, uri), None, "{host}{uri}");
        }
    }

    #[test]
    fn verifies_node_pbkdf2_vectors_for_310k_and_600k() {
        assert!(verify_password("demo1234", NODE_VECTOR_310K));
        assert!(verify_password("demo1234", NODE_VECTOR_600K));
        assert!(!verify_password("wrong-password", NODE_VECTOR_310K));
        assert!(!verify_password("wrong-password", NODE_VECTOR_600K));
    }

    #[test]
    fn rejects_malformed_or_unsupported_password_hashes() {
        assert!(!verify_password("demo1234", ""));
        assert!(!verify_password("demo1234", "bcrypt$10$salt$hash"));
        let bad_rounds = "pbkdf2_sha256$1000$salt$0000000000000000000000000000000000000000000000000000000000000000";
        let empty_salt = "pbkdf2_sha256$310000$$c6121d22f30305704a0909551887b14f1e42cd8c0ad18476f393b5e66c6c9075";
        assert!(!verify_password("demo1234", bad_rounds));
        assert!(!verify_password(
            "demo1234",
            "pbkdf2_sha256$310000$salt$not-hex"
        ));
        assert!(!verify_password("demo1234", empty_salt));
    }

    #[test]
    fn hash_password_roundtrips_at_600k() {
        let hashed = hash_password("s3cret-dental-pass").unwrap();
        assert!(hashed.starts_with("pbkdf2_sha256$600000$"));
        assert!(verify_password("s3cret-dental-pass", &hashed));
        assert!(!verify_password("other-pass", &hashed));
    }

    #[test]
    fn csrf_same_origin_enforcement() {
        let expected = "https://codexdentist.com";
        let root = "codexdentist.com";

        let empty = HeaderMap::new();
        assert_eq!(
            verify_same_origin(&empty, expected, root),
            Err(ApiError::CsrfRejected)
        );

        let mut foreign = HeaderMap::new();
        foreign.insert(ORIGIN, HeaderValue::from_static("https://evil.example"));
        assert_eq!(
            verify_same_origin(&foreign, expected, root),
            Err(ApiError::CsrfRejected)
        );

        let mut matching = HeaderMap::new();
        matching.insert(ORIGIN, HeaderValue::from_static("https://codexdentist.com"));
        assert!(verify_same_origin(&matching, expected, root).is_ok());

        let mut tenant = HeaderMap::new();
        tenant.insert(
            ORIGIN,
            HeaderValue::from_static("https://nhavista.codexdentist.com"),
        );
        tenant.insert(HOST, HeaderValue::from_static("nhavista.codexdentist.com"));
        assert!(verify_same_origin(&tenant, expected, root).is_ok());

        let mut mismatched = HeaderMap::new();
        mismatched.insert(
            ORIGIN,
            HeaderValue::from_static("https://nhavista.codexdentist.com"),
        );
        mismatched.insert(HOST, HeaderValue::from_static("other.codexdentist.com"));
        let res = verify_same_origin(&mismatched, expected, root);
        assert_eq!(res, Err(ApiError::CsrfRejected));
    }

    #[test]
    fn only_a_self_hosted_server_accepts_its_own_local_network_address() {
        let config = |mode: &str| {
            AppConfig::from_lookup(|key| match key {
                "DEPLOYMENT_MODE" => Some(mode.to_owned()),
                "APP_BASE_URL" => Some("http://127.0.0.1:3000".to_owned()),
                _ => None,
            })
            .unwrap()
        };
        let check = |mode: &str, origin: &str, host: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(ORIGIN, HeaderValue::from_str(origin).unwrap());
            headers.insert(HOST, HeaderValue::from_str(host).unwrap());
            verify_request_origin(&headers, &config(mode)).is_ok()
        };
        for host in [
            "192.168.1.10:3000",
            "[fd00::5]:3000",
            "nas:3000",
            "nas.local",
        ] {
            let origin = format!("http://{host}");
            assert!(check("self-hosted", &origin, host), "{host}");
            assert!(!check("hosted", &origin, host), "{host}");
        }
        assert!(check(
            "self-hosted",
            "http://127.0.0.1:3000",
            "127.0.0.1:3000"
        ));
        for (origin, host) in [
            ("http://evil.example", "192.168.1.10:3000"),
            ("http://192.168.1.11:3000", "192.168.1.10:3000"),
            ("http://192.168.1.10:9000", "192.168.1.10:3000"),
            ("http://evil.example:3000", "evil.example:3000"),
            ("null", "192.168.1.10:3000"),
        ] {
            assert!(!check("self-hosted", origin, host), "{origin} -> {host}");
        }
    }

    #[test]
    fn login_rate_limiter_enforces_threshold_and_bounded_memory() {
        let limiter = LoginRateLimiter::new(3, Duration::from_secs(60), 2);
        assert!(
            limiter
                .check_and_record("127.0.0.1", "a@example.com")
                .is_ok()
        );
        assert!(
            limiter
                .check_and_record("127.0.0.1", "a@example.com")
                .is_ok()
        );
        assert!(
            limiter
                .check_and_record("127.0.0.1", "a@example.com")
                .is_ok()
        );
        let blocked = limiter.check_and_record("127.0.0.1", "a@example.com");
        assert_eq!(blocked, Err(ApiError::RateLimited));

        assert!(
            limiter
                .check_and_record("127.0.0.1", "b@example.com")
                .is_ok()
        );
        assert!(
            limiter
                .check_and_record("127.0.0.1", "c@example.com")
                .is_ok()
        );
        assert!(limiter.bucket_count() <= 2);

        limiter.reset("127.0.0.1", "b@example.com");
        assert!(
            limiter
                .check_and_record("127.0.0.1", "b@example.com")
                .is_ok()
        );
    }
}
