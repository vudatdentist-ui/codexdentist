use crate::error::ApiError;
use crate::object_storage::read_object;
use crate::routes::files::download::encode_rfc5987;
use axum::body::Body;
use axum::http::StatusCode;
use axum::http::header::{
    CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_TYPE, HeaderValue,
    X_CONTENT_TYPE_OPTIONS,
};
use axum::response::Response;
use serde::Deserialize;
use std::path::PathBuf;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BinaryVariantQuery {
    pub variant: Option<String>,
}

pub(super) async fn serve_stored_binary(
    provider: &str,
    storage_dir: Option<PathBuf>,
    storage_key: String,
    raw_mime: &str,
    download_name: &str,
) -> Result<Response, ApiError> {
    let bytes = read_object(provider, storage_dir, storage_key).await?;

    let (effective_mime, disposition_kind) = safe_binary_mime_and_disposition(raw_mime);
    let encoded_name = encode_rfc5987(download_name);
    let disposition_val = format!("{disposition_kind}; filename*=UTF-8''{encoded_name}");
    let content_len = bytes.len();

    Response::builder()
        .status(StatusCode::OK)
        .header(CACHE_CONTROL, HeaderValue::from_static("private, no-store"))
        .header(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"))
        .header(
            CONTENT_DISPOSITION,
            HeaderValue::from_str(&disposition_val)
                .map_err(|err| ApiError::from_internal("binary_content_disposition", err))?,
        )
        .header(
            CONTENT_TYPE,
            HeaderValue::from_str(&effective_mime)
                .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream")),
        )
        .header(
            CONTENT_LENGTH,
            HeaderValue::from_str(&content_len.to_string())
                .map_err(|err| ApiError::from_internal("binary_content_length", err))?,
        )
        .body(Body::from(bytes))
        .map_err(|err| ApiError::from_internal("binary_response_build", err))
}

fn safe_binary_mime_and_disposition(raw_mime: &str) -> (String, &'static str) {
    let normalized = raw_mime
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();

    // Never serve active HTML/SVG/JS documents inline.
    if normalized.is_empty()
        || matches!(
            normalized.as_str(),
            "text/html"
                | "application/xhtml+xml"
                | "image/svg+xml"
                | "application/javascript"
                | "text/javascript"
        )
    {
        return ("application/octet-stream".to_owned(), "attachment");
    }

    let is_inline_safe = matches!(
        normalized.as_str(),
        "image/jpeg" | "image/png" | "image/gif" | "image/webp" | "image/heic" | "application/pdf"
    );

    if is_inline_safe {
        (normalized, "inline")
    } else {
        (normalized, "attachment")
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::uploads::{parse_safe_storage_segments, resolve_existing_contained_file};

    #[test]
    fn binary_downloads_reject_path_traversal_and_active_web_content() {
        assert!(parse_safe_storage_segments("../etc/passwd").is_err());
        assert!(parse_safe_storage_segments("org/../../secret.txt").is_err());
        assert!(parse_safe_storage_segments("/etc/passwd").is_err());
        assert!(parse_safe_storage_segments("C:\\Windows\\win.ini").is_err());
        assert!(parse_safe_storage_segments("org/file\0.png").is_err());
        assert!(
            resolve_existing_contained_file(std::path::Path::new("."), "../../Cargo.toml").is_err()
        );

        assert_eq!(
            safe_binary_mime_and_disposition("image/svg+xml"),
            ("application/octet-stream".to_owned(), "attachment")
        );
        assert_eq!(
            safe_binary_mime_and_disposition("text/html; charset=utf-8"),
            ("application/octet-stream".to_owned(), "attachment")
        );
        assert_eq!(
            safe_binary_mime_and_disposition("image/jpeg"),
            ("image/jpeg".to_owned(), "inline")
        );
        assert_eq!(
            safe_binary_mime_and_disposition("application/pdf"),
            ("application/pdf".to_owned(), "inline")
        );
    }
}
