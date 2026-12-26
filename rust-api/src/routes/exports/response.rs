use crate::error::ApiError;
use axum::body::Body;
use axum::http::StatusCode;
use axum::http::header::{
    CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE, HeaderValue, X_CONTENT_TYPE_OPTIONS,
};
use axum::response::Response;

pub(super) fn build_csv_response(body: String, disposition: &str) -> Result<Response, ApiError> {
    Response::builder()
        .status(StatusCode::OK)
        .header(
            CONTENT_TYPE,
            HeaderValue::from_static("text/csv; charset=utf-8"),
        )
        .header(
            CONTENT_DISPOSITION,
            HeaderValue::from_str(disposition)
                .map_err(|err| ApiError::from_internal("csv_content_disposition", err))?,
        )
        .header(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"))
        .header(CACHE_CONTROL, HeaderValue::from_static("private, no-store"))
        .body(Body::from(body))
        .map_err(|err| ApiError::from_internal("csv_response_build", err))
}
