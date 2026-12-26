use crate::retry::RetryableConflict;
use axum::Json;
use axum::http::StatusCode;
use axum::http::header::CACHE_CONTROL;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use tokio_postgres::error::SqlState;

pub type ApiResult<T> = Result<T, ApiError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiError {
    Unauthorized,
    Forbidden,
    CsrfRejected,
    NotFound,
    BadRequest(&'static str),
    Conflict(&'static str),
    FileTooLarge,
    UnsupportedFile,
    RateLimited,
    PasswordChangeRequired,
    WorkspaceExpired,
    TrialExpired,
    ServiceUnavailable,
    /// PostgreSQL rolled the transaction back because of a concurrent one.
    TransactionConflict,
    Internal,
}

#[derive(Debug, Serialize)]
struct ErrorBody {
    error: &'static str,
    message: &'static str,
}

impl ApiError {
    pub fn from_internal<E>(context: &'static str, _err: E) -> Self {
        eprintln!("api_internal_error context={context}");
        Self::Internal
    }

    pub fn status_code(self) -> StatusCode {
        match self {
            Self::Unauthorized => StatusCode::UNAUTHORIZED,
            Self::Forbidden
            | Self::CsrfRejected
            | Self::PasswordChangeRequired
            | Self::WorkspaceExpired
            | Self::TrialExpired => StatusCode::FORBIDDEN,
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::BadRequest(_) => StatusCode::BAD_REQUEST,
            Self::Conflict(_) => StatusCode::CONFLICT,
            Self::FileTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            Self::UnsupportedFile => StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Self::RateLimited => StatusCode::TOO_MANY_REQUESTS,
            Self::ServiceUnavailable | Self::TransactionConflict => StatusCode::SERVICE_UNAVAILABLE,
            Self::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    pub fn error_code(self) -> &'static str {
        match self {
            Self::Unauthorized => "unauthorized",
            Self::Forbidden => "forbidden",
            Self::CsrfRejected => "csrf_origin_mismatch",
            Self::NotFound => "not_found",
            Self::BadRequest(_) => "bad_request",
            Self::Conflict(_) => "conflict",
            Self::FileTooLarge => "file_too_large",
            Self::UnsupportedFile => "unsupported_file",
            Self::RateLimited => "rate_limited",
            Self::PasswordChangeRequired => "password_change_required",
            Self::WorkspaceExpired => "workspace_expired",
            Self::TrialExpired => "trial_expired",
            Self::ServiceUnavailable | Self::TransactionConflict => "service_unavailable",
            Self::Internal => "internal_error",
        }
    }

    pub fn safe_message(self) -> &'static str {
        match self {
            Self::Unauthorized => "Authentication is required.",
            Self::Forbidden => "You do not have permission to perform this action.",
            Self::CsrfRejected => "Request origin is not allowed.",
            Self::NotFound => "The requested resource was not found.",
            Self::BadRequest(msg) | Self::Conflict(msg) => msg,
            Self::FileTooLarge => "The file is too large.",
            Self::UnsupportedFile => "This file type is not supported.",
            Self::RateLimited => "Too many attempts. Please try again later.",
            Self::PasswordChangeRequired => "Password change is required before signing in.",
            Self::WorkspaceExpired => "This workspace has expired.",
            Self::TrialExpired => "The trial of this clinic has ended.",
            Self::ServiceUnavailable => "Service is temporarily unavailable.",
            Self::TransactionConflict => {
                "Another change was being saved at the same time. Please try again."
            }
            Self::Internal => "An unexpected error occurred.",
        }
    }
}

impl From<tokio_postgres::Error> for ApiError {
    fn from(error: tokio_postgres::Error) -> Self {
        if let Some(code) = error.code() {
            eprintln!("postgres_error sqlstate={}", code.code());
            if *code == SqlState::T_R_SERIALIZATION_FAILURE
                || *code == SqlState::T_R_DEADLOCK_DETECTED
            {
                return Self::TransactionConflict;
            }
        } else {
            eprintln!("postgres_error kind=connection_or_protocol");
        }
        Self::ServiceUnavailable
    }
}

impl From<deadpool_postgres::PoolError> for ApiError {
    fn from(_error: deadpool_postgres::PoolError) -> Self {
        eprintln!("postgres_pool_error");
        Self::ServiceUnavailable
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = ErrorBody {
            error: self.error_code(),
            message: self.safe_message(),
        };
        let mut response = (
            self.status_code(),
            [(CACHE_CONTROL, "no-store")],
            Json(body),
        )
            .into_response();
        if self == Self::TransactionConflict {
            response.extensions_mut().insert(RetryableConflict);
        }
        response
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use axum::body::to_bytes;

    #[tokio::test]
    async fn internal_error_never_leaks_phi_or_sql() {
        let sensitive = "SQL error on Patient fullName='Nguyen Minh Anh' phone='+84901234567'";
        let err = ApiError::from_internal("patient_lookup", sensitive);
        let response = err.into_response();

        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let cache_control = response
            .headers()
            .get(CACHE_CONTROL)
            .and_then(|v| v.to_str().ok());
        assert_eq!(cache_control, Some("no-store"));

        let bytes = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
        let body = String::from_utf8(bytes.to_vec()).unwrap();
        assert!(!body.contains("Nguyen Minh Anh"));
        assert!(!body.contains("+84901234567"));
        assert!(!body.contains("SQL"));
        assert!(!body.contains("Patient"));

        let parsed: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(parsed["error"], "internal_error");
        assert_eq!(parsed["message"], "An unexpected error occurred.");
    }
}
