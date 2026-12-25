//! Automatic retry for handlers whose work runs in one Serializable transaction.
//!
//! PostgreSQL aborts one side of a conflicting pair with SQLSTATE 40001 (or 40P01
//! for deadlocks) and guarantees that nothing was written, so running the whole
//! request again is the documented recovery. Only attach this to handlers with no
//! side effect outside that transaction.

use crate::AppState;
use crate::error::ApiError;
use axum::body::{Body, to_bytes};
use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use std::time::Duration;

const MAX_RETRIES: u32 = 6;
const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;

/// Response marker set by [`ApiError::TransactionConflict`].
#[derive(Debug, Clone, Copy)]
pub struct RetryableConflict;

pub async fn retry_serialization_conflicts(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    let (parts, body) = request.into_parts();
    let Ok(bytes) = to_bytes(body, MAX_BODY_BYTES).await else {
        return ApiError::BadRequest("Request body could not be read.").into_response();
    };
    let attempt = || {
        let request = Request::from_parts(parts.clone(), Body::from(bytes.clone()));
        next.clone().run(request)
    };

    let mut response = attempt().await;
    if !is_conflict(&response) {
        return response;
    }
    // Retries run one at a time so a burst drains instead of colliding again.
    let _turn = state.retry_gate.lock().await;
    for retry in 1..=MAX_RETRIES {
        response = attempt().await;
        if !is_conflict(&response) {
            return response;
        }
        tokio::time::sleep(Duration::from_millis(u64::from(retry) * 20)).await;
    }
    eprintln!("serialization_retry_exhausted attempts={MAX_RETRIES}");
    response
}

fn is_conflict(response: &Response) -> bool {
    response.extensions().get::<RetryableConflict>().is_some()
}
