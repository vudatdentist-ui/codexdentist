use crate::error::{ApiError, ApiResult};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD as BASE64_STANDARD, URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::collections::BTreeMap;
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

const VAULT_NAMESPACE: &str = "codexdentist/integration-credentials/v1";

const VAULT_HKDF_INFO: &str = "credential-vault/aes-256-gcm";

pub(super) const VAULT_SECRET_REF: &str = "vault:v1";

const VAULT_MAX_PLAINTEXT_BYTES: usize = 32_768;

const VAULT_MAX_ENVELOPE_BYTES: usize = 45_000;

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
    let (ciphertext, tag) = aes256_gcm_encrypt(key, nonce, &aad, &plaintext);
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
        aes256_gcm_decrypt(key, &nonce, &aad, &ct_vec, &tag).ok_or(ApiError::ServiceUnavailable)?;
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

#[rustfmt::skip]
const AES_SBOX: [u8; 256] = [
    0x63, 0x7c, 0x77, 0x7b, 0xf2, 0x6b, 0x6f, 0xc5, 0x30, 0x01, 0x67, 0x2b, 0xfe, 0xd7, 0xab, 0x76,
    0xca, 0x82, 0xc9, 0x7d, 0xfa, 0x59, 0x47, 0xf0, 0xad, 0xd4, 0xa2, 0xaf, 0x9c, 0xa4, 0x72, 0xc0,
    0xb7, 0xfd, 0x93, 0x26, 0x36, 0x3f, 0xf7, 0xcc, 0x34, 0xa5, 0xe5, 0xf1, 0x71, 0xd8, 0x31, 0x15,
    0x04, 0xc7, 0x23, 0xc3, 0x18, 0x96, 0x05, 0x9a, 0x07, 0x12, 0x80, 0xe2, 0xeb, 0x27, 0xb2, 0x75,
    0x09, 0x83, 0x2c, 0x1a, 0x1b, 0x6e, 0x5a, 0xa0, 0x52, 0x3b, 0xd6, 0xb3, 0x29, 0xe3, 0x2f, 0x84,
    0x53, 0xd1, 0x00, 0xed, 0x20, 0xfc, 0xb1, 0x5b, 0x6a, 0xcb, 0xbe, 0x39, 0x4a, 0x4c, 0x58, 0xcf,
    0xd0, 0xef, 0xaa, 0xfb, 0x43, 0x4d, 0x33, 0x85, 0x45, 0xf9, 0x02, 0x7f, 0x50, 0x3c, 0x9f, 0xa8,
    0x51, 0xa3, 0x40, 0x8f, 0x92, 0x9d, 0x38, 0xf5, 0xbc, 0xb6, 0xda, 0x21, 0x10, 0xff, 0xf3, 0xd2,
    0xcd, 0x0c, 0x13, 0xec, 0x5f, 0x97, 0x44, 0x17, 0xc4, 0xa7, 0x7e, 0x3d, 0x64, 0x5d, 0x19, 0x73,
    0x60, 0x81, 0x4f, 0xdc, 0x22, 0x2a, 0x90, 0x88, 0x46, 0xee, 0xb8, 0x14, 0xde, 0x5e, 0x0b, 0xdb,
    0xe0, 0x32, 0x3a, 0x0a, 0x49, 0x06, 0x24, 0x5c, 0xc2, 0xd3, 0xac, 0x62, 0x91, 0x95, 0xe4, 0x79,
    0xe7, 0xc8, 0x37, 0x6d, 0x8d, 0xd5, 0x4e, 0xa9, 0x6c, 0x56, 0xf4, 0xea, 0x65, 0x7a, 0xae, 0x08,
    0xba, 0x78, 0x25, 0x2e, 0x1c, 0xa6, 0xb4, 0xc6, 0xe8, 0xdd, 0x74, 0x1f, 0x4b, 0xbd, 0x8b, 0x8a,
    0x70, 0x3e, 0xb5, 0x66, 0x48, 0x03, 0xf6, 0x0e, 0x61, 0x35, 0x57, 0xb9, 0x86, 0xc1, 0x1d, 0x9e,
    0xe1, 0xf8, 0x98, 0x11, 0x69, 0xd9, 0x8e, 0x94, 0x9b, 0x1e, 0x87, 0xe9, 0xce, 0x55, 0x28, 0xdf,
    0x8c, 0xa1, 0x89, 0x0d, 0xbf, 0xe6, 0x42, 0x68, 0x41, 0x99, 0x2d, 0x0f, 0xb0, 0x54, 0xbb, 0x16,
];

const AES_RCON: [u8; 8] = [0x00, 0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40];

fn aes256_expand_key(key: &[u8; 32]) -> Zeroizing<[[u8; 16]; 15]> {
    let mut words = Zeroizing::new([0u32; 60]);
    for (i, word) in words[..8].iter_mut().enumerate() {
        let base = i * 4;
        *word = u32::from_be_bytes([key[base], key[base + 1], key[base + 2], key[base + 3]]);
    }

    for i in 8..60 {
        let mut temp = words[i - 1];
        if i % 8 == 0 {
            temp = aes_sub_word(temp.rotate_left(8)) ^ (u32::from(AES_RCON[i / 8]) << 24);
        } else if i % 8 == 4 {
            temp = aes_sub_word(temp);
        }
        words[i] = words[i - 8] ^ temp;
    }

    let mut round_keys = Zeroizing::new([[0u8; 16]; 15]);
    for (round, rk) in round_keys.iter_mut().enumerate() {
        for (col, chunk) in rk.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            chunk.copy_from_slice(&words[round * 4 + col].to_be_bytes());
        }
    }
    round_keys
}

fn aes_sub_word(word: u32) -> u32 {
    let [b0, b1, b2, b3] = word.to_be_bytes();
    u32::from_be_bytes([
        AES_SBOX[usize::from(b0)],
        AES_SBOX[usize::from(b1)],
        AES_SBOX[usize::from(b2)],
        AES_SBOX[usize::from(b3)],
    ])
}

fn aes_xtime(x: u8) -> u8 {
    let shifted = x << 1;
    let mask = 0u8.wrapping_sub(x >> 7);
    shifted ^ (0x1b & mask)
}

fn aes256_encrypt_block(round_keys: &[[u8; 16]; 15], input: [u8; 16]) -> [u8; 16] {
    let mut state = input;
    for (s, k) in state.iter_mut().zip(round_keys[0].iter()) {
        *s ^= *k;
    }

    for rk in &round_keys[1..14] {
        for byte in &mut state {
            *byte = AES_SBOX[usize::from(*byte)];
        }
        aes_shift_rows(&mut state);
        aes_mix_columns(&mut state);
        for (s, k) in state.iter_mut().zip(rk.iter()) {
            *s ^= *k;
        }
    }

    for byte in &mut state {
        *byte = AES_SBOX[usize::from(*byte)];
    }
    aes_shift_rows(&mut state);
    for (s, k) in state.iter_mut().zip(round_keys[14].iter()) {
        *s ^= *k;
    }

    state
}

fn aes_shift_rows(s: &mut [u8; 16]) {
    let orig = *s;
    s[1] = orig[5];
    s[5] = orig[9];
    s[9] = orig[13];
    s[13] = orig[1];

    s[2] = orig[10];
    s[6] = orig[14];
    s[10] = orig[2];
    s[14] = orig[6];

    s[3] = orig[15];
    s[7] = orig[3];
    s[11] = orig[7];
    s[15] = orig[11];
}

fn aes_mix_columns(s: &mut [u8; 16]) {
    for col in s.as_chunks_mut::<4>().0 {
        let s0 = col[0];
        let s1 = col[1];
        let s2 = col[2];
        let s3 = col[3];

        let m2_0 = aes_xtime(s0);
        let m2_1 = aes_xtime(s1);
        let m2_2 = aes_xtime(s2);
        let m2_3 = aes_xtime(s3);

        col[0] = m2_0 ^ (m2_1 ^ s1) ^ s2 ^ s3;
        col[1] = s0 ^ m2_1 ^ (m2_2 ^ s2) ^ s3;
        col[2] = s0 ^ s1 ^ m2_2 ^ (m2_3 ^ s3);
        col[3] = (m2_0 ^ s0) ^ s1 ^ s2 ^ m2_3;
    }
}

fn gf128_mul(x: u128, y: u128) -> u128 {
    const R: u128 = 0xe100_0000_0000_0000_0000_0000_0000_0000;
    let mut z: u128 = 0;
    let mut v: u128 = y;
    for i in 0..128 {
        let bit_mask = 0u128.wrapping_sub((x >> (127 - i)) & 1);
        z ^= v & bit_mask;
        let lsb_mask = 0u128.wrapping_sub(v & 1);
        v = (v >> 1) ^ (R & lsb_mask);
    }
    z
}

fn ghash(h: u128, aad: &[u8], ciphertext: &[u8]) -> [u8; 16] {
    let mut acc: u128 = 0;
    for chunk in aad.chunks(16) {
        let mut block = [0u8; 16];
        block[..chunk.len()].copy_from_slice(chunk);
        acc = gf128_mul(acc ^ u128::from_be_bytes(block), h);
    }
    for chunk in ciphertext.chunks(16) {
        let mut block = [0u8; 16];
        block[..chunk.len()].copy_from_slice(chunk);
        acc = gf128_mul(acc ^ u128::from_be_bytes(block), h);
    }
    let aad_bits = (aad.len() as u64).wrapping_mul(8);
    let ct_bits = (ciphertext.len() as u64).wrapping_mul(8);
    let len_block = (u128::from(aad_bits) << 64) | u128::from(ct_bits);
    acc = gf128_mul(acc ^ len_block, h);
    acc.to_be_bytes()
}

fn aes256_gcm_ctr_xor(round_keys: &[[u8; 16]; 15], nonce: &[u8; 12], input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    let mut counter: u32 = 2;
    let mut cb = [0u8; 16];
    cb[..12].copy_from_slice(nonce);

    for chunk in input.chunks(16) {
        cb[12..16].copy_from_slice(&counter.to_be_bytes());
        let keystream = aes256_encrypt_block(round_keys, cb);
        for (plain, ks) in chunk.iter().zip(keystream.iter()) {
            out.push(*plain ^ *ks);
        }
        counter = counter.wrapping_add(1);
    }
    out
}

fn aes256_gcm_encrypt(
    key: &[u8; 32],
    nonce: &[u8; 12],
    aad: &[u8],
    plaintext: &[u8],
) -> (Vec<u8>, [u8; 16]) {
    let round_keys = aes256_expand_key(key);
    let h = u128::from_be_bytes(aes256_encrypt_block(&round_keys, [0u8; 16]));
    let mut j0 = [0u8; 16];
    j0[..12].copy_from_slice(nonce);
    j0[15] = 1;
    let tag_mask = Zeroizing::new(aes256_encrypt_block(&round_keys, j0));

    let ciphertext = aes256_gcm_ctr_xor(&round_keys, nonce, plaintext);
    let mut tag = ghash(h, aad, &ciphertext);
    for (t, m) in tag.iter_mut().zip(tag_mask.iter()) {
        *t ^= *m;
    }
    (ciphertext, tag)
}

fn aes256_gcm_decrypt(
    key: &[u8; 32],
    nonce: &[u8; 12],
    aad: &[u8],
    ciphertext: &[u8],
    expected_tag: &[u8; 16],
) -> Option<Zeroizing<Vec<u8>>> {
    let round_keys = aes256_expand_key(key);
    let h = u128::from_be_bytes(aes256_encrypt_block(&round_keys, [0u8; 16]));
    let mut j0 = [0u8; 16];
    j0[..12].copy_from_slice(nonce);
    j0[15] = 1;
    let tag_mask = Zeroizing::new(aes256_encrypt_block(&round_keys, j0));

    let mut computed_tag = ghash(h, aad, ciphertext);
    for (t, m) in computed_tag.iter_mut().zip(tag_mask.iter()) {
        *t ^= *m;
    }

    if !bool::from(computed_tag.ct_eq(expected_tag)) {
        return None;
    }

    let plaintext = aes256_gcm_ctr_xor(&round_keys, nonce, ciphertext);
    Some(Zeroizing::new(plaintext))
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
