use crate::error::{ApiError, ApiResult};
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD as BASE64_STANDARD, URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::collections::BTreeMap;
use zeroize::Zeroizing;

const VAULT_NAMESPACE: &str = "codexdentist/integration-credentials/v1";

const VAULT_HKDF_INFO: &str = "credential-vault/aes-256-gcm";

pub(super) const VAULT_SECRET_REF: &str = "vault:v1";

const VAULT_MAX_PLAINTEXT_BYTES: usize = 32_768;

const VAULT_MAX_ENVELOPE_BYTES: usize = 45_000;

const TAG_BYTES: usize = 16;

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone, Copy)]
pub struct VaultScope<'a> {
    pub organization_id: &'a str,
    pub connection_id: &'a str,
    pub provider: &'a str,
}

pub(super) fn derive_vault_key(auth_secret: &str) -> ApiResult<Zeroizing<[u8; 32]>> {
    match std::env::var("INTEGRATION_SECRET_KEY") {
        Ok(configured) => derive_vault_key_from_material(Some(configured.as_str()), auth_secret),
        Err(_) => derive_vault_key_from_material(None, auth_secret),
    }
}

pub fn derive_vault_key_from_material(
    integration_secret_key: Option<&str>,
    auth_secret: &str,
) -> ApiResult<Zeroizing<[u8; 32]>> {
    let material: Zeroizing<Vec<u8>> = if let Some(configured) = integration_secret_key {
        let valid_shape = configured.len() == 44
            && configured.ends_with('=')
            && configured.as_bytes()[..43]
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || *b == b'+' || *b == b'/');
        if !valid_shape {
            return Err(ApiError::ServiceUnavailable);
        }
        let decoded = BASE64_STANDARD
            .decode(configured)
            .map_err(|_| ApiError::ServiceUnavailable)?;
        if decoded.len() != 32 || BASE64_STANDARD.encode(&decoded) != configured {
            return Err(ApiError::ServiceUnavailable);
        }
        Zeroizing::new(decoded)
    } else {
        if auth_secret.is_empty() {
            return Err(ApiError::ServiceUnavailable);
        }
        Zeroizing::new(auth_secret.as_bytes().to_vec())
    };

    // HKDF-SHA256 Extract: PRK = HMAC-SHA256(salt = VAULT_NAMESPACE, IKM = material)
    let mut extract = HmacSha256::new_from_slice(VAULT_NAMESPACE.as_bytes())
        .map_err(|err| ApiError::from_internal("vault_hkdf_extract", err))?;
    extract.update(&material);
    let mut prk = Zeroizing::new([0u8; 32]);
    prk.copy_from_slice(extract.finalize().into_bytes().as_slice());

    // HKDF-SHA256 Expand (L = 32 -> single block T(1) = HMAC-SHA256(PRK, info || 0x01))
    let mut expand = HmacSha256::new_from_slice(prk.as_slice())
        .map_err(|err| ApiError::from_internal("vault_hkdf_expand", err))?;
    expand.update(VAULT_HKDF_INFO.as_bytes());
    expand.update(&[0x01]);
    let okm = expand.finalize().into_bytes();

    let mut key = Zeroizing::new([0u8; 32]);
    key.copy_from_slice(okm.as_slice());
    Ok(key)
}

fn build_vault_aad(scope: VaultScope<'_>) -> ApiResult<Vec<u8>> {
    let fields = [
        (scope.organization_id, 256usize),
        (scope.connection_id, 256usize),
        (scope.provider, 64usize),
    ];
    for (value, max_len) in fields {
        if value.is_empty() || value.contains('\0') || value.len() > max_len {
            return Err(ApiError::BadRequest("Invalid credential vault scope."));
        }
    }
    serde_json::to_vec(&[
        VAULT_NAMESPACE,
        scope.organization_id,
        scope.connection_id,
        scope.provider,
    ])
    .map_err(|err| ApiError::from_internal("vault_aad_serialize", err))
}

fn encode_vault_plaintext(secrets: &BTreeMap<String, String>) -> ApiResult<Zeroizing<Vec<u8>>> {
    if secrets.len() > 32 {
        return Err(ApiError::BadRequest("Too many credential fields."));
    }
    for (name, val) in secrets {
        if name.is_empty()
            || name.len() > 128
            || matches!(name.as_str(), "__proto__" | "prototype" | "constructor")
            || val.len() > 8192
        {
            return Err(ApiError::BadRequest("Invalid credential field."));
        }
    }
    let encoded = serde_json::to_vec(secrets)
        .map_err(|err| ApiError::from_internal("vault_plaintext_serialize", err))?;
    if encoded.is_empty() || encoded.len() > VAULT_MAX_PLAINTEXT_BYTES {
        return Err(ApiError::BadRequest("Credential payload size is invalid."));
    }
    Ok(Zeroizing::new(encoded))
}

pub fn seal_integration_secrets(
    key: &[u8; 32],
    scope: VaultScope<'_>,
    secrets: &BTreeMap<String, String>,
) -> ApiResult<String> {
    let mut nonce = [0u8; 12];
    getrandom::fill(&mut nonce).map_err(|err| ApiError::from_internal("vault_nonce", err))?;
    seal_integration_secrets_with_nonce(key, scope, secrets, &nonce)
}

pub fn seal_integration_secrets_with_nonce(
    key: &[u8; 32],
    scope: VaultScope<'_>,
    secrets: &BTreeMap<String, String>,
    nonce: &[u8; 12],
) -> ApiResult<String> {
    let aad = build_vault_aad(scope)?;
    let plaintext = encode_vault_plaintext(secrets)?;
    let (ciphertext, tag) = encrypt(key, nonce, &aad, &plaintext)
        .ok_or_else(|| ApiError::from_internal("vault_encrypt", "encryption failed"))?;
    let envelope = format!(
        "v1.{}.{}.{}",
        URL_SAFE_NO_PAD.encode(nonce),
        URL_SAFE_NO_PAD.encode(&ciphertext),
        URL_SAFE_NO_PAD.encode(tag),
    );
    if envelope.len() > VAULT_MAX_ENVELOPE_BYTES {
        return Err(ApiError::BadRequest("Credential envelope exceeds limit."));
    }
    Ok(envelope)
}

pub fn open_integration_secrets(
    key: &[u8; 32],
    scope: VaultScope<'_>,
    envelope: &str,
) -> ApiResult<BTreeMap<String, String>> {
    let aad = build_vault_aad(scope)?;
    if envelope.len() > VAULT_MAX_ENVELOPE_BYTES {
        return Err(ApiError::ServiceUnavailable);
    }

    let mut pieces = envelope.split('.');
    let (Some(version), Some(nonce_b64), Some(ct_b64), Some(tag_b64), None) = (
        pieces.next(),
        pieces.next(),
        pieces.next(),
        pieces.next(),
        pieces.next(),
    ) else {
        return Err(ApiError::ServiceUnavailable);
    };

    if version != "v1" {
        return Err(ApiError::ServiceUnavailable);
    }

    let nonce_vec = decode_canonical_b64url(nonce_b64).ok_or(ApiError::ServiceUnavailable)?;
    let ct_vec = decode_canonical_b64url(ct_b64).ok_or(ApiError::ServiceUnavailable)?;
    let tag_vec = decode_canonical_b64url(tag_b64).ok_or(ApiError::ServiceUnavailable)?;

    if nonce_vec.len() != 12
        || tag_vec.len() != 16
        || ct_vec.is_empty()
        || ct_vec.len() > VAULT_MAX_PLAINTEXT_BYTES
    {
        return Err(ApiError::ServiceUnavailable);
    }

    let mut nonce = [0u8; 12];
    nonce.copy_from_slice(&nonce_vec);
    let mut tag = [0u8; 16];
    tag.copy_from_slice(&tag_vec);

    let plaintext =
        decrypt(key, &nonce, &aad, &ct_vec, &tag).ok_or(ApiError::ServiceUnavailable)?;
    let parsed: BTreeMap<String, String> =
        serde_json::from_slice(&plaintext).map_err(|_| ApiError::ServiceUnavailable)?;
    let _validated = encode_vault_plaintext(&parsed).map_err(|_| ApiError::ServiceUnavailable)?;

    Ok(parsed)
}

fn decode_canonical_b64url(piece: &str) -> Option<Vec<u8>> {
    if piece.is_empty()
        || !piece
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return None;
    }
    let decoded = URL_SAFE_NO_PAD.decode(piece).ok()?;
    if URL_SAFE_NO_PAD.encode(&decoded) != piece {
        return None;
    }
    Some(decoded)
}

fn encrypt(
    key: &[u8; 32],
    nonce: &[u8; 12],
    aad: &[u8],
    plaintext: &[u8],
) -> Option<(Vec<u8>, [u8; TAG_BYTES])> {
    let cipher = Aes256Gcm::new(&Key::<Aes256Gcm>::from(*key));
    let msg = plaintext;
    let mut sealed = cipher
        .encrypt(&Nonce::from(*nonce), Payload { msg, aad })
        .ok()?;
    let tag = sealed.split_off(sealed.len().checked_sub(TAG_BYTES)?);
    Some((sealed, tag.try_into().ok()?))
}

fn decrypt(
    key: &[u8; 32],
    nonce: &[u8; 12],
    aad: &[u8],
    ciphertext: &[u8],
    tag: &[u8; TAG_BYTES],
) -> Option<Zeroizing<Vec<u8>>> {
    let cipher = Aes256Gcm::new(&Key::<Aes256Gcm>::from(*key));
    let msg = &[ciphertext, tag].concat();
    cipher
        .decrypt(&Nonce::from(*nonce), Payload { msg, aad })
        .ok()
        .map(Zeroizing::new)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn credential_vault_is_byte_for_byte_compatible_with_node_aes_256_gcm() {
        let key =
            derive_vault_key_from_material(None, "test-auth-secret-with-at-least-32-characters")
                .unwrap();
        assert_eq!(
            hex::encode(key.as_slice()),
            "edcd8d007da8588593991a2562a64b8160eff37c9343e66f209d7b5b067887ca"
        );

        let scope = VaultScope {
            organization_id: "org_1",
            connection_id: "conn_1",
            provider: "bank-transfer",
        };
        let mut secrets = BTreeMap::new();
        secrets.insert("bankBin".to_owned(), "970436".to_owned());
        secrets.insert("accountNumber".to_owned(), "0123456789".to_owned());
        secrets.insert("recipientName".to_owned(), "Nha Khoa NhaVista".to_owned());

        let nonce = [0u8, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
        let sealed = seal_integration_secrets_with_nonce(&key, scope, &secrets, &nonce).unwrap();
        let node_envelope = "v1.AAECAwQFBgcICQoL.RmzWfyjSx7Owzu2amBCXZ1HeprFsevTNbbubr4i-GqYSICdzuP4vgziVTPT7B2bgcPKFdd7zCFO_HKxNKejky19ENdfbctDfhP5rN0dtnPy0bQAFAw.ivT_PHT8R5VCdMzcL7L7Xw";
        assert_eq!(sealed, node_envelope);

        let opened = open_integration_secrets(&key, scope, node_envelope).unwrap();
        assert_eq!(opened, secrets);

        // Wrong AAD scope must fail authentication.
        let wrong_scope = VaultScope {
            organization_id: "org_2",
            connection_id: "conn_1",
            provider: "bank-transfer",
        };
        assert!(open_integration_secrets(&key, wrong_scope, node_envelope).is_err());

        // Tampered ciphertext/tag must fail authentication.
        let tampered = format!("{node_envelope}A");
        assert!(open_integration_secrets(&key, scope, &tampered).is_err());
    }
}
