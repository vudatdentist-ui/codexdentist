//! Provider-neutral reads and deletes for protected stored objects.
//!
//! New uploads are written to private local storage. Existing Cloudflare R2
//! objects stay readable (and purgeable once a durable purge row selects them)
//! whenever the R2 credentials are configured, regardless of the write driver.

use crate::error::{ApiError, ApiResult};
use crate::routes::forms_files_actions::{delete_private_local_file, read_private_local_file};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use time::OffsetDateTime;
use time::macros::format_description;

const MAX_OBJECT_BYTES: u64 = 105 * 1024 * 1024;
const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

pub async fn read_object(
    provider: &str,
    local_root: Option<PathBuf>,
    key: String,
) -> ApiResult<Vec<u8>> {
    match provider {
        "local" => {
            let root = local_root.ok_or(ApiError::NotFound)?;
            tokio::task::spawn_blocking(move || read_private_local_file(&root, &key))
                .await
                .map_err(|err| ApiError::from_internal("stored_object_read_join", err))?
        }
        "r2" => R2Config::from_env()?.get(&key).await,
        _ => Err(ApiError::NotFound),
    }
}

/// Deletes one object; an object that is already gone counts as deleted.
pub async fn delete_object(
    provider: &str,
    local_root: Option<PathBuf>,
    key: String,
) -> Result<(), &'static str> {
    match provider {
        "local" => {
            let root = local_root.ok_or("patient-file-storage-root-unconfigured")?;
            tokio::task::spawn_blocking(move || match delete_private_local_file(&root, &key) {
                Ok(()) | Err(ApiError::NotFound) => Ok(()),
                Err(_) => Err("patient-file-local-delete-failed"),
            })
            .await
            .map_err(|_| "patient-file-gc-worker-failed")?
        }
        "r2" => {
            let config = R2Config::from_env().map_err(|_| "patient-file-r2-unconfigured")?;
            config
                .delete(&key)
                .await
                .map_err(|_| "patient-file-r2-delete-failed")
        }
        _ => Err("patient-file-provider-unsupported"),
    }
}

struct R2Config {
    endpoint: reqwest::Url,
    bucket: String,
    access_key_id: String,
    secret_access_key: String,
}

impl R2Config {
    fn from_env() -> ApiResult<Self> {
        let get = |key: &str| {
            std::env::var(key)
                .ok()
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
        };
        let endpoint = get("R2_ENDPOINT").or_else(|| {
            get("R2_ACCOUNT_ID").map(|id| format!("https://{id}.r2.cloudflarestorage.com"))
        });
        let (Some(endpoint), Some(bucket), Some(access_key_id), Some(secret_access_key)) = (
            endpoint,
            get("R2_BUCKET_NAME"),
            get("R2_ACCESS_KEY_ID"),
            get("R2_SECRET_ACCESS_KEY"),
        ) else {
            eprintln!("r2_storage_not_configured");
            return Err(ApiError::ServiceUnavailable);
        };
        let endpoint = reqwest::Url::parse(&endpoint).map_err(|_| ApiError::ServiceUnavailable)?;
        let is_production = get("NODE_ENV").as_deref() == Some("production")
            || get("RUST_ENV").as_deref() == Some("production");
        if is_production && endpoint.scheme() != "https" {
            return Err(ApiError::ServiceUnavailable);
        }
        Ok(Self {
            endpoint,
            bucket,
            access_key_id,
            secret_access_key,
        })
    }

    async fn get(&self, key: &str) -> ApiResult<Vec<u8>> {
        let mut response = self.send(reqwest::Method::GET, key).await?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Err(ApiError::NotFound);
        }
        if !response.status().is_success() {
            eprintln!("r2_read_failed status={}", response.status().as_u16());
            return Err(ApiError::ServiceUnavailable);
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| ApiError::ServiceUnavailable)?
        {
            if (bytes.len() + chunk.len()) as u64 > MAX_OBJECT_BYTES {
                return Err(ApiError::ServiceUnavailable);
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }

    async fn delete(&self, key: &str) -> ApiResult<()> {
        let response = self.send(reqwest::Method::DELETE, key).await?;
        if response.status().is_success() || response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(());
        }
        eprintln!("r2_delete_failed status={}", response.status().as_u16());
        Err(ApiError::ServiceUnavailable)
    }

    async fn send(&self, method: reqwest::Method, key: &str) -> ApiResult<reqwest::Response> {
        let path = object_path(&self.bucket, key)?;
        let mut url = self.endpoint.clone();
        url.set_path(&path);
        let host = match (url.host_str(), url.port()) {
            (Some(host), Some(port)) => format!("{host}:{port}"),
            (Some(host), None) => host.to_owned(),
            _ => return Err(ApiError::ServiceUnavailable),
        };
        let signed = sign(
            method.as_str(),
            &host,
            &path,
            &self.access_key_id,
            &self.secret_access_key,
            OffsetDateTime::now_utc(),
        )?;
        reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(std::time::Duration::from_secs(60))
            .build()
            .map_err(|_| ApiError::ServiceUnavailable)?
            .request(method, url)
            .header("x-amz-date", signed.amz_date)
            .header("x-amz-content-sha256", EMPTY_SHA256)
            .header("authorization", signed.authorization)
            .send()
            .await
            .map_err(|_| {
                eprintln!("r2_request_failed");
                ApiError::ServiceUnavailable
            })
    }
}

/// Path-style `/{bucket}/{key}` with S3 canonical encoding. Relative segments
/// are refused so a stored key can never address another object.
fn object_path(bucket: &str, key: &str) -> ApiResult<String> {
    let mut path = format!("/{}", encode_segment(bucket));
    for segment in key.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(ApiError::NotFound);
        }
        path.push('/');
        path.push_str(&encode_segment(segment));
    }
    Ok(path)
}

fn encode_segment(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

struct SignedHeaders {
    amz_date: String,
    authorization: String,
}

fn hmac_sha256(key: &[u8], value: &str) -> ApiResult<Vec<u8>> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key)
        .map_err(|err| ApiError::from_internal("r2_sign_key", err))?;
    mac.update(value.as_bytes());
    Ok(mac.finalize().into_bytes().to_vec())
}

/// AWS Signature Version 4 for a body-less request in R2's `auto` region.
fn sign(
    method: &str,
    host: &str,
    path: &str,
    access_key_id: &str,
    secret_access_key: &str,
    now: OffsetDateTime,
) -> ApiResult<SignedHeaders> {
    let amz_date = now
        .format(format_description!(
            "[year][month][day]T[hour][minute][second]Z"
        ))
        .map_err(|err| ApiError::from_internal("r2_sign_date", err))?;
    let date = &amz_date[..8];
    let scope = format!("{date}/auto/s3/aws4_request");
    let signed_headers = "host;x-amz-content-sha256;x-amz-date";
    let canonical = format!(
        "{method}\n{path}\n\nhost:{host}\nx-amz-content-sha256:{EMPTY_SHA256}\nx-amz-date:{amz_date}\n\n{signed_headers}\n{EMPTY_SHA256}"
    );
    let to_sign = format!(
        "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
        hex::encode(Sha256::digest(canonical.as_bytes()))
    );
    let mut key = hmac_sha256(format!("AWS4{secret_access_key}").as_bytes(), date)?;
    for part in ["auto", "s3", "aws4_request"] {
        key = hmac_sha256(&key, part)?;
    }
    let signature = hex::encode(hmac_sha256(&key, &to_sign)?);
    Ok(SignedHeaders {
        authorization: format!(
            "AWS4-HMAC-SHA256 Credential={access_key_id}/{scope}, SignedHeaders={signed_headers}, Signature={signature}"
        ),
        amz_date,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn object_paths_are_encoded_and_contained() {
        assert_eq!(
            object_path("private", "patient-files/org/ảnh 1.png").unwrap(),
            "/private/patient-files/org/%E1%BA%A3nh%201.png"
        );
        for key in ["", "a//b", "../secret", "a/../b", "a/./b", "/a"] {
            assert!(object_path("private", key).is_err(), "{key}");
        }
    }

    // Expected value produced by @aws-sdk's SignatureV4 for the same request.
    #[test]
    fn signature_matches_the_aws_sdk() {
        let signed = sign(
            "GET",
            "acct.r2.cloudflarestorage.com",
            "/private/patient-files/org/a%20b.png",
            "AKIDEXAMPLE",
            "wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY",
            datetime!(2026-12-25 10:11:12 UTC),
        )
        .unwrap();
        assert_eq!(signed.amz_date, "20261225T101112Z");
        assert!(
            signed.authorization.ends_with(
                "Signature=39850a3689090c1659158aa90004f48a4c41940139d153ae354f39b9d6c75f53"
            ),
            "{}",
            signed.authorization
        );
    }
}
