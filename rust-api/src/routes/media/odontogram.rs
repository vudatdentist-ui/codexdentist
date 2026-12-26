use crate::AppState;
use crate::error::ApiError;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, HeaderValue, X_CONTENT_TYPE_OPTIONS};
use axum::response::Response;
use std::path::PathBuf;

pub fn is_allowed_odontogram_asset(file_name: &str) -> bool {
    let Some(stem) = file_name.strip_suffix(".svg") else {
        return false;
    };
    let mut parts = stem.split('-');
    let Some(tooth) = parts.next() else {
        return false;
    };
    let Some(dentition) = parts.next() else {
        return false;
    };
    let variant = parts.next();
    if parts.next().is_some() {
        return false;
    }
    if !matches!(tooth, "11" | "13" | "14" | "16") {
        return false;
    }
    if !matches!(dentition, "adult" | "primary") {
        return false;
    }
    match variant {
        None => true,
        Some(v) => matches!(
            v,
            "implant"
                | "bone"
                | "boneLoss"
                | "boneLossOnly"
                | "implantBoneLoss"
                | "pulpitis"
                | "periodontitis"
                | "periapical"
                | "rootCanal"
                | "crown"
                | "extraction"
        ),
    }
}

pub async fn odontogram_asset(
    State(state): State<AppState>,
    Path(file_name): Path<String>,
) -> Result<Response, ApiError> {
    if !is_allowed_odontogram_asset(&file_name) {
        return Err(ApiError::NotFound);
    }

    let base_dir = std::env::var("ODONTOGRAM_ASSETS_DIR")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            state
                .config
                .static_ui_dir
                .as_ref()
                .map(|dir| dir.join("odontogram-assets"))
        })
        .unwrap_or_else(|| PathBuf::from("public").join("odontogram-assets"));

    let asset_path = base_dir.join(&file_name);
    let bytes = tokio::fs::read(&asset_path)
        .await
        .map_err(|_| ApiError::NotFound)?;

    let mut response = Response::builder()
        .status(StatusCode::OK)
        .body(Body::from(bytes))
        .map_err(|err| ApiError::from_internal("odontogram_asset_response", err))?;

    let headers = response.headers_mut();
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("image/svg+xml; charset=utf-8"),
    );
    headers.insert(
        CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=31536000, immutable"),
    );
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    Ok(response)
}
