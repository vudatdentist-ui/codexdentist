use std::env;
use std::net::SocketAddr;
use std::path::PathBuf;
use zeroize::Zeroizing;

const DEFAULT_DATABASE_URL: &str =
    "postgresql://postgres:postgres@localhost:5432/vietnam_dental_suite?schema=public";
const DEFAULT_AUTH_SECRET: &str = "development-only-nhavista-auth-secret";
const DEFAULT_BIND_ADDR: &str = "127.0.0.1:8080";
const DEFAULT_APP_BASE_URL: &str = "http://127.0.0.1:3000";
const DEFAULT_APP_ROOT_DOMAIN: &str = "codexdentist.com";

const WEAK_AUTH_SECRETS: &[&str] = &[
    DEFAULT_AUTH_SECRET,
    "replace-with-a-long-random-secret-before-production",
    "local-development-nhavista-secret-change-before-production",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrustedProxyProvider {
    None,
    Cloudflare,
    ReverseProxy,
}

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub is_production: bool,
    pub self_hosted: bool,
    pub database_url: Zeroizing<String>,
    pub auth_secret: Zeroizing<String>,
    pub bind_addr: SocketAddr,
    pub app_base_url: String,
    pub app_root_domain: String,
    pub trusted_proxy: TrustedProxyProvider,
    pub static_ui_dir: Option<PathBuf>,
    pub session_cookie_secure: bool,
    pub super_admin_emails: Vec<String>,
    pub patient_file_storage_dir: Option<PathBuf>,
    /// Files may only be kept on a mounted private volume.
    pub durable_files_required: bool,
}

impl AppConfig {
    pub fn from_env() -> Result<Self, String> {
        Self::from_lookup(|key| env::var(key).ok())
    }

    pub fn from_lookup<F>(lookup: F) -> Result<Self, String>
    where
        F: Fn(&str) -> Option<String>,
    {
        let get = |key: &str| -> Option<String> {
            lookup(key)
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
        };

        let is_production = matches!(get("NODE_ENV").as_deref(), Some("production"))
            || matches!(get("RUST_ENV").as_deref(), Some("production"));

        let database_url = match get("DATABASE_URL") {
            Some(url) => Zeroizing::new(url),
            None if is_production => {
                return Err("DATABASE_URL is required in production.".to_owned());
            }
            None => Zeroizing::new(DEFAULT_DATABASE_URL.to_owned()),
        };

        let auth_secret = match get("AUTH_SECRET") {
            Some(secret) => Zeroizing::new(secret),
            None if is_production => {
                return Err("AUTH_SECRET is required in production.".to_owned());
            }
            None => Zeroizing::new(DEFAULT_AUTH_SECRET.to_owned()),
        };

        if is_production
            && (auth_secret.len() < 32
                || WEAK_AUTH_SECRETS
                    .iter()
                    .any(|weak| auth_secret.as_str() == *weak))
        {
            return Err(
                "AUTH_SECRET must be a strong unique secret of at least 32 characters in production."
                    .to_owned(),
            );
        }

        let bind_raw = get("BIND_ADDR").unwrap_or_else(|| DEFAULT_BIND_ADDR.to_owned());
        let bind_addr: SocketAddr = bind_raw
            .parse()
            .map_err(|_| "BIND_ADDR must be a valid host:port socket address.".to_owned())?;

        let allow_non_loopback = parse_bool(get("ALLOW_NON_LOOPBACK_BIND").as_deref());
        if !bind_addr.ip().is_loopback() && !allow_non_loopback {
            return Err(
                "Refusing non-loopback BIND_ADDR without explicit ALLOW_NON_LOOPBACK_BIND=true."
                    .to_owned(),
            );
        }

        let app_base_url = get("APP_BASE_URL")
            .unwrap_or_else(|| DEFAULT_APP_BASE_URL.to_owned())
            .trim_end_matches('/')
            .to_owned();

        if !app_base_url.starts_with("http://") && !app_base_url.starts_with("https://") {
            return Err("APP_BASE_URL must start with http:// or https://.".to_owned());
        }

        let self_hosted = get("DEPLOYMENT_MODE").as_deref() == Some("self-hosted");
        // A clinic's own computer serves its trusted local network over plain HTTP.
        if is_production && !self_hosted && !app_base_url.starts_with("https://") {
            return Err("APP_BASE_URL must use https:// in production.".to_owned());
        }

        let app_root_domain = get("APP_ROOT_DOMAIN")
            .unwrap_or_else(|| DEFAULT_APP_ROOT_DOMAIN.to_owned())
            .to_lowercase();

        let trusted_proxy = match get("TRUSTED_PROXY_PROVIDER")
            .unwrap_or_else(|| "none".to_owned())
            .to_lowercase()
            .as_str()
        {
            "none" => TrustedProxyProvider::None,
            "cloudflare" => TrustedProxyProvider::Cloudflare,
            "reverse-proxy" => TrustedProxyProvider::ReverseProxy,
            _ => {
                return Err(
                    "TRUSTED_PROXY_PROVIDER must be none, cloudflare, or reverse-proxy.".to_owned(),
                );
            }
        };

        let static_ui_dir = get("STATIC_UI_DIR").map(PathBuf::from);

        let session_cookie_secure = match get("SESSION_COOKIE_SECURE") {
            Some(val) => parse_bool(Some(val.as_str())),
            None => is_production,
        };

        let super_admin_emails = get("SUPER_ADMIN_EMAILS")
            .map(|raw| {
                raw.split(',')
                    .map(|email| email.trim().to_lowercase())
                    .filter(|email| !email.is_empty())
                    .collect()
            })
            .unwrap_or_default();

        let patient_file_storage_dir = get("PATIENT_FILE_STORAGE_DIR")
            .or_else(|| get("PATIENT_FILE_STORAGE_ROOT"))
            .map(PathBuf::from);

        Ok(Self {
            is_production,
            self_hosted,
            database_url,
            auth_secret,
            bind_addr,
            app_base_url,
            app_root_domain,
            trusted_proxy,
            static_ui_dir,
            session_cookie_secure,
            super_admin_emails,
            patient_file_storage_dir,
            durable_files_required: get("PATIENT_FILE_LOCAL_DURABLE").as_deref() == Some("true")
                || (is_production && !self_hosted),
        })
    }

    pub fn is_super_admin_email(&self, email: &str) -> bool {
        let normalized = email.trim().to_lowercase();
        self.super_admin_emails
            .iter()
            .any(|candidate| candidate == &normalized)
    }

    pub fn expected_origin(&self) -> &str {
        &self.app_base_url
    }
}

fn parse_bool(value: Option<&str>) -> bool {
    matches!(
        value.map(|v| v.trim().to_lowercase()).as_deref(),
        Some("1" | "true" | "yes")
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn lookup_from(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        move |key: &str| map.get(key).cloned()
    }

    #[test]
    fn development_defaults_use_loopback() {
        let config = AppConfig::from_lookup(lookup_from(&[])).unwrap();
        assert!(!config.is_production);
        assert!(config.bind_addr.ip().is_loopback());
        assert_eq!(config.bind_addr.port(), 8080);
        assert!(!config.session_cookie_secure);
    }

    #[test]
    fn non_loopback_bind_requires_explicit_opt_in() {
        let err =
            AppConfig::from_lookup(lookup_from(&[("BIND_ADDR", "0.0.0.0:8080")])).unwrap_err();
        assert!(err.contains("non-loopback"));

        let ok = AppConfig::from_lookup(lookup_from(&[
            ("BIND_ADDR", "0.0.0.0:8080"),
            ("ALLOW_NON_LOOPBACK_BIND", "true"),
        ]))
        .unwrap();
        assert_eq!(ok.bind_addr.to_string(), "0.0.0.0:8080");
    }

    #[test]
    fn production_rejects_short_or_weak_auth_secret() {
        let err = AppConfig::from_lookup(lookup_from(&[
            ("NODE_ENV", "production"),
            ("DATABASE_URL", "postgresql://u:p@127.0.0.1:5432/db"),
            ("AUTH_SECRET", "too-short"),
            ("APP_BASE_URL", "https://codexdentist.com"),
        ]))
        .unwrap_err();
        assert!(err.contains("AUTH_SECRET"));

        let weak = AppConfig::from_lookup(lookup_from(&[
            ("NODE_ENV", "production"),
            ("DATABASE_URL", "postgresql://u:p@127.0.0.1:5432/db"),
            ("AUTH_SECRET", DEFAULT_AUTH_SECRET),
            ("APP_BASE_URL", "https://codexdentist.com"),
        ]))
        .unwrap_err();
        assert!(weak.contains("AUTH_SECRET"));
    }

    #[test]
    fn production_accepts_strong_configuration() {
        let cfg = AppConfig::from_lookup(lookup_from(&[
            ("NODE_ENV", "production"),
            (
                "DATABASE_URL",
                "postgresql://u:p@127.0.0.1:5432/db?schema=public",
            ),
            (
                "AUTH_SECRET",
                "a-very-strong-production-secret-at-least-32-chars",
            ),
            ("APP_BASE_URL", "https://codexdentist.com/"),
            ("SUPER_ADMIN_EMAILS", "Admin@Example.com, ops@example.com"),
        ]))
        .unwrap();

        assert!(cfg.is_production);
        assert!(cfg.session_cookie_secure);
        assert_eq!(cfg.app_base_url, "https://codexdentist.com");
        assert!(cfg.is_super_admin_email("admin@example.com"));
        assert!(!cfg.is_super_admin_email("other@example.com"));
    }

    #[test]
    fn only_a_clinic_owned_server_may_use_plain_http_and_unmounted_files() {
        let config = |deployment: &str, url: &str| {
            AppConfig::from_lookup(lookup_from(&[
                ("NODE_ENV", "production"),
                ("DATABASE_URL", "postgresql://u:p@127.0.0.1:5432/db"),
                (
                    "AUTH_SECRET",
                    "a-very-strong-production-secret-at-least-32-chars",
                ),
                ("DEPLOYMENT_MODE", deployment),
                ("APP_BASE_URL", url),
            ]))
        };
        assert!(config("hosted", "http://192.168.1.10:3000").is_err());
        assert!(config("", "http://127.0.0.1:3000").is_err());
        assert!(
            config("hosted", "https://codexdentist.com")
                .unwrap()
                .durable_files_required
        );
        let own = config("self-hosted", "http://192.168.1.10:3000").unwrap();
        assert!(!own.durable_files_required);
    }
}
