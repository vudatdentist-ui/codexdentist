use crate::error::{ApiError, ApiResult};
use crate::input::MAX_EMAIL_LEN;
use crate::security::hash_password;
use zeroize::Zeroizing;

pub(super) const MAX_PASSWORD_LEN: usize = 512;

pub(super) const MIN_SIGNUP_PASSWORD_LEN: usize = 12;

pub(super) async fn hash_password_async(password: Zeroizing<String>) -> ApiResult<String> {
    tokio::task::spawn_blocking(move || hash_password(&password))
        .await
        .map_err(|err| ApiError::from_internal("hash_password_task", err))?
}

pub(super) fn random_hex(num_bytes: usize) -> ApiResult<String> {
    let mut bytes = vec![0u8; num_bytes];
    getrandom::fill(&mut bytes).map_err(|err| ApiError::from_internal("random_hex", err))?;
    Ok(hex::encode(bytes))
}

pub fn is_valid_email(email: &str) -> bool {
    if email.is_empty() || email.len() > MAX_EMAIL_LEN || email.chars().any(char::is_whitespace) {
        return false;
    }
    let Some((local, domain)) = email.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && !domain.is_empty()
        && !domain.contains('@')
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
}
