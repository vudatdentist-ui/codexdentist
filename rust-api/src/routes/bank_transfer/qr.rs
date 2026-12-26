use super::settings::{
    BANK_TRANSFER_PROVIDER, BankTransferAccount, validate_bank_transfer_account,
};
use super::vault::{VAULT_SECRET_REF, VaultScope, derive_vault_key, open_integration_secrets};
use crate::AppState;
use crate::access::find_accessible_patient_in_clinics;
use crate::dates::iso_utc;
use crate::error::{ApiError, ApiResult};
use crate::permissions::{ActionKey, RoleContext, can_perform_action};
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use time::OffsetDateTime;

pub const MAX_BANK_TRANSFER_VND: i64 = 499_999_999;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerateBankTransferQrRequest {
    pub patient_id: String,
    pub invoice_no: String,
    pub amount: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankTransferInstructionsResponse {
    pub bank_bin: String,
    pub account_number: String,
    pub recipient_name: String,
    pub payload: String,
    pub amount: i64,
    pub balance: f64,
    pub memo: String,
    pub generated_at: String,
    pub bank_account_verified: bool,
}

/// POST /api/v1/integrations/bank-transfer/qr
pub async fn generate_bank_transfer_qr(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(payload): Json<GenerateBankTransferQrRequest>,
) -> ApiResult<Json<BankTransferInstructionsResponse>> {
    auth.require_action(ActionKey::BillingReceiptRecord)?;
    if auth.session.is_demo {
        return Err(ApiError::Forbidden);
    }

    let patient_id = payload.patient_id.as_str();
    let invoice_no = payload.invoice_no.as_str();
    let amount = payload.amount;

    if patient_id.is_empty()
        || patient_id.len() > 128
        || invoice_no.is_empty()
        || invoice_no.len() > 128
        || amount <= 0
        || amount > MAX_BANK_TRANSFER_VND
    {
        return Err(ApiError::BadRequest(
            "Valid patientId, invoiceNo, and VND amount are required.",
        ));
    }

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    tx.execute("SET TRANSACTION ISOLATION LEVEL SERIALIZABLE", &[])
        .await?;

    let patient = find_accessible_patient_in_clinics(&tx, &auth, patient_id)
        .await?
        .ok_or(ApiError::NotFound)?;

    let clinic_ctx = RoleContext {
        active_clinic_id: Some(&patient.clinic_id),
        ..auth.session.role_context()
    };
    if !can_perform_action(clinic_ctx, ActionKey::BillingReceiptRecord) {
        return Err(ApiError::Forbidden);
    }

    let invoice_row = tx
        .query_opt(
            r#"SELECT
                 "id",
                 ROUND("amount" * 100)::bigint,
                 ROUND("paidAmount" * 100)::bigint,
                 "status"::text
               FROM "Invoice"
               WHERE "organizationId" = $1
                 AND "clinicId" = $2
                 AND "patientId" = $3
                 AND "invoiceNo" = $4
               LIMIT 1"#,
            &[
                &auth.session.organization_id,
                &patient.clinic_id,
                &patient.id,
                &invoice_no,
            ],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let invoice_id: String = invoice_row.get(0);
    let amount_cents: i64 = invoice_row.get(1);
    let paid_cents: i64 = invoice_row.get(2);
    let invoice_status: String = invoice_row.get(3);

    if invoice_status == "VOID" {
        return Err(ApiError::NotFound);
    }

    let balance_cents = amount_cents.saturating_sub(paid_cents);
    let requested_cents = amount.saturating_mul(100);
    if balance_cents <= 0 || requested_cents > balance_cents {
        return Err(ApiError::Conflict(
            "Invoice balance changed or transfer amount exceeds remaining balance.",
        ));
    }

    // A disabled clinic override must not silently fall back to a global account.
    let connection_row = tx
        .query_opt(
            r#"SELECT "id", "organizationId", "clinicId", "provider", "status", "secretRef"
               FROM "IntegrationConnection"
               WHERE "organizationId" = $1
                 AND "provider" = $2
                 AND ("clinicId" = $3 OR "clinicId" IS NULL)
               ORDER BY CASE WHEN "clinicId" = $3 THEN 0 ELSE 1 END
               LIMIT 1"#,
            &[
                &auth.session.organization_id,
                &BANK_TRANSFER_PROVIDER,
                &patient.clinic_id,
            ],
        )
        .await?
        .ok_or(ApiError::Conflict("Bank transfer is not configured."))?;

    let conn_id: String = connection_row.get(0);
    let conn_org_id: String = connection_row.get(1);
    let conn_clinic_id: Option<String> = connection_row.get(2);
    let conn_provider: String = connection_row.get(3);
    let conn_status: String = connection_row.get(4);
    let conn_secret_ref: Option<String> = connection_row.get(5);

    if conn_org_id != auth.session.organization_id
        || conn_provider != BANK_TRANSFER_PROVIDER
        || (conn_clinic_id.is_some() && conn_clinic_id.as_deref() != Some(&patient.clinic_id))
        || conn_status != "ACTIVE"
        || conn_secret_ref.as_deref() != Some(VAULT_SECRET_REF)
    {
        return Err(ApiError::Conflict("Bank transfer is not configured."));
    }

    let cred_row = tx
        .query_opt(
            r#"SELECT s."ciphertext"
               FROM "IntegrationConnection" c
               LEFT JOIN "IntegrationCredential" s
                 ON s."connectionId" = c."id"
                AND s."organizationId" = c."organizationId"
               WHERE c."id" = $1
                 AND c."organizationId" = $2
                 AND c."provider" = $3
               LIMIT 1"#,
            &[
                &conn_id,
                &auth.session.organization_id,
                &BANK_TRANSFER_PROVIDER,
            ],
        )
        .await?
        .ok_or(ApiError::Conflict("Bank transfer is not configured."))?;

    let ciphertext: String = cred_row
        .get::<_, Option<String>>(0)
        .ok_or(ApiError::Conflict("Bank transfer is not configured."))?;

    let scope = VaultScope {
        organization_id: &auth.session.organization_id,
        connection_id: &conn_id,
        provider: BANK_TRANSFER_PROVIDER,
    };
    let vault_key = derive_vault_key(state.config.auth_secret.as_str())?;
    let secrets = open_integration_secrets(&vault_key, scope, &ciphertext)?;

    let account = BankTransferAccount {
        bank_bin: secrets.get("bankBin").cloned().unwrap_or_default(),
        account_number: secrets.get("accountNumber").cloned().unwrap_or_default(),
        recipient_name: secrets.get("recipientName").cloned().unwrap_or_default(),
    };
    validate_bank_transfer_account(&account)?;

    let memo = build_bank_transfer_memo(&auth.session.organization_id, &invoice_id)?;
    let qr_payload = create_bank_transfer_payload(&account, amount, &memo)?;

    tx.commit().await?;

    let generated_at = iso_utc(OffsetDateTime::now_utc());

    Ok(Json(BankTransferInstructionsResponse {
        bank_bin: account.bank_bin,
        account_number: account.account_number,
        recipient_name: account.recipient_name,
        payload: qr_payload,
        amount,
        balance: (balance_cents as f64) / 100.0,
        memo,
        generated_at,
        bank_account_verified: false,
    }))
}

pub fn bank_transfer_tlv(tag: &str, value: &str) -> ApiResult<String> {
    if tag.len() != 2 || !tag.bytes().all(|b| b.is_ascii_digit()) {
        return Err(ApiError::BadRequest("Invalid VietQR TLV tag."));
    }
    let byte_len = value.len();
    if !(1..=99).contains(&byte_len) {
        return Err(ApiError::BadRequest("Invalid VietQR TLV value length."));
    }
    Ok(format!("{tag}{byte_len:02}{value}"))
}

/// EMVCo Merchant-Presented QR CRC-16/CCITT-FALSE (poly 0x1021, initial 0xFFFF).
pub fn bank_transfer_crc(value: &str) -> String {
    let mut crc: u16 = 0xffff;
    for &byte in value.as_bytes() {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            if (crc & 0x8000) != 0 {
                crc = (crc << 1) ^ 0x1021;
            } else {
                crc <<= 1;
            }
        }
    }
    format!("{crc:04X}")
}

pub fn create_bank_transfer_payload(
    account: &BankTransferAccount,
    amount: i64,
    memo: &str,
) -> ApiResult<String> {
    validate_bank_transfer_account(account)?;
    if amount <= 0 || amount > MAX_BANK_TRANSFER_VND {
        return Err(ApiError::BadRequest(
            "Bank transfer amount must be between 1 and 499,999,999 VND.",
        ));
    }
    if memo.is_empty()
        || memo.len() > 25
        || !memo
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b' ')
    {
        return Err(ApiError::BadRequest("Invalid bank transfer memo format."));
    }

    let beneficiary = format!(
        "{}{}",
        bank_transfer_tlv("00", &account.bank_bin)?,
        bank_transfer_tlv("01", &account.account_number)?,
    );
    let napas = format!(
        "{}{}{}",
        bank_transfer_tlv("00", "A000000727")?,
        bank_transfer_tlv("01", &beneficiary)?,
        bank_transfer_tlv("02", "QRIBFTTA")?,
    );
    let amount_str = amount.to_string();
    let additional = bank_transfer_tlv("08", memo)?;
    let payload = format!(
        "{}{}{}{}{}{}{}{}",
        bank_transfer_tlv("00", "01")?,
        bank_transfer_tlv("01", "12")?,
        bank_transfer_tlv("38", &napas)?,
        bank_transfer_tlv("53", "704")?,
        bank_transfer_tlv("54", &amount_str)?,
        bank_transfer_tlv("58", "VN")?,
        bank_transfer_tlv("62", &additional)?,
        "6304",
    );

    let crc = bank_transfer_crc(&payload);
    Ok(format!("{payload}{crc}"))
}

pub fn build_bank_transfer_memo(organization_id: &str, invoice_id: &str) -> ApiResult<String> {
    let encoded = serde_json::to_string(&[organization_id, invoice_id])
        .map_err(|err| ApiError::from_internal("bank_transfer_memo_serialize", err))?;
    let digest_hex = hex::encode(Sha256::digest(encoded.as_bytes()));
    let prefix: String = digest_hex.chars().take(20).collect();
    Ok(format!("CD {}", prefix.to_ascii_uppercase()))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn vietqr_crc16_ccitt_false_matches_standard_and_node_vectors() {
        assert_eq!(bank_transfer_crc("123456789"), "29B1");

        let account = BankTransferAccount {
            bank_bin: "970436".to_owned(),
            account_number: "0123456789".to_owned(),
            recipient_name: "Nha Khoa NhaVista".to_owned(),
        };
        let payload =
            create_bank_transfer_payload(&account, 1_500_000, "CD 1234567890ABCDEF1234").unwrap();
        assert_eq!(
            payload,
            "00020101021238540010A00000072701240006970436011001234567890208QRIBFTTA5303704540715000005802VN62270823CD 1234567890ABCDEF12346304B97F"
        );
    }
}
