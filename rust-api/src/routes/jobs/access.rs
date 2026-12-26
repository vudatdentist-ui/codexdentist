use crate::error::{ApiError, ApiResult};
use axum::http::HeaderMap;
use axum::http::header::{AUTHORIZATION, HeaderName};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

pub fn verify_job_secret(headers: &HeaderMap) -> ApiResult<()> {
    let configured = std::env::var("JOB_SECRET").ok();
    verify_job_secret_headers(headers, configured.as_deref())
}

pub fn verify_job_secret_headers(
    headers: &HeaderMap,
    configured_secret: Option<&str>,
) -> ApiResult<()> {
    let expected = configured_secret
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or(ApiError::Unauthorized)?;

    let bearer = headers
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|raw| {
            let trimmed = raw.trim();
            if trimmed.len() > 7 && trimmed[..7].eq_ignore_ascii_case("bearer ") {
                let token = trimmed[7..].trim();
                if token.is_empty() { None } else { Some(token) }
            } else {
                None
            }
        });

    let header_token = headers
        .get(HeaderName::from_static("x-job-secret"))
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let provided = bearer.or(header_token).ok_or(ApiError::Unauthorized)?;

    if !constant_time_secret_eq(provided, expected) {
        return Err(ApiError::Unauthorized);
    }

    Ok(())
}

fn constant_time_secret_eq(provided: &str, expected: &str) -> bool {
    let provided_digest = Sha256::digest(provided.as_bytes());
    let expected_digest = Sha256::digest(expected.as_bytes());
    let digest_match = provided_digest.ct_eq(&expected_digest);
    let raw_match = provided.as_bytes().ct_eq(expected.as_bytes());
    bool::from(digest_match & raw_match)
}

pub(super) fn parse_optional_json<T: Default + for<'de> Deserialize<'de>>(
    bytes: &[u8],
) -> ApiResult<T> {
    if bytes.is_empty() {
        return Ok(T::default());
    }
    serde_json::from_slice(bytes).map_err(|_| ApiError::BadRequest("Invalid JSON request body."))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use axum::http::header::HeaderValue;

    #[test]
    fn job_secret_verification_fails_closed_and_matches_constant_time() {
        let mut headers = HeaderMap::new();
        // Fails closed when env secret is unset or empty.
        assert_eq!(
            verify_job_secret_headers(&headers, None),
            Err(ApiError::Unauthorized)
        );
        assert_eq!(
            verify_job_secret_headers(&headers, Some("   ")),
            Err(ApiError::Unauthorized)
        );

        let secret = "super-strong-job-secret-at-least-32-bytes";
        assert_eq!(
            verify_job_secret_headers(&headers, Some(secret)),
            Err(ApiError::Unauthorized)
        );

        // Bearer token works case-insensitively on scheme.
        headers.insert(
            AUTHORIZATION,
            HeaderValue::from_str(&format!("Bearer {secret}")).unwrap(),
        );
        assert!(verify_job_secret_headers(&headers, Some(secret)).is_ok());

        // Wrong token rejected.
        headers.insert(
            AUTHORIZATION,
            HeaderValue::from_static("Bearer wrong-secret"),
        );
        assert_eq!(
            verify_job_secret_headers(&headers, Some(secret)),
            Err(ApiError::Unauthorized)
        );

        // Fallback x-job-secret header works when Authorization is absent.
        headers.clear();
        headers.insert(
            HeaderName::from_static("x-job-secret"),
            HeaderValue::from_str(secret).unwrap(),
        );
        assert!(verify_job_secret_headers(&headers, Some(secret)).is_ok());
    }
}
