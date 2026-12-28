use super::accounts::{
    BANK_TRANSFER_PROVIDER, BankAccountLabel, BankTransferAccount, SavedAccount, bank_name,
    load_accounts, validate_bank_transfer_account,
};
use super::vault::derive_vault_key;
use crate::AppState;
use crate::access::find_accessible_patient_in_clinics;
use crate::dates::iso_utc;
use crate::error::{ApiError, ApiResult};
use crate::permissions::{ActionKey, RoleContext, can_perform_action};
use crate::routes::treatment::services::patient_code_from_id;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

pub const MAX_BANK_TRANSFER_VND: i64 = 499_999_999;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenerateBankTransferQrRequest {
    pub patient_id: String,
    /// Without an invoice the money is an advance on the patient's balance.
    pub invoice_no: Option<String>,
    /// Without an account the first one of the clinic is used.
    pub account_id: Option<String>,
    pub amount: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankTransferInstructionsResponse {
    /// Every account that may be chosen for this patient.
    pub accounts: Vec<BankAccountLabel>,
    pub account_id: String,
    pub bank_bin: String,
    pub bank_name: String,
    pub account_number: String,
    pub recipient_name: String,
    pub payload: String,
    pub amount: i64,
    pub balance: Option<f64>,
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
    let invoice_no = payload.invoice_no.as_deref();
    let amount = payload.amount;

    if patient_id.is_empty()
        || patient_id.len() > 128
        || invoice_no.is_some_and(|no| no.is_empty() || no.len() > 128)
        || amount <= 0
        || amount > MAX_BANK_TRANSFER_VND
    {
        return Err(ApiError::BadRequest(
            "Valid patientId and VND amount are required.",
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

    let (reference, balance_cents) = match invoice_no {
        Some(invoice_no) => {
            let invoice = tx
                .query_opt(
                    r#"SELECT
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
            if invoice.get::<_, String>(2) == "VOID" {
                return Err(ApiError::NotFound);
            }
            let balance_cents = invoice
                .get::<_, i64>(0)
                .saturating_sub(invoice.get::<_, i64>(1));
            if balance_cents <= 0 || amount.saturating_mul(100) > balance_cents {
                return Err(ApiError::Conflict(
                    "Invoice balance changed or transfer amount exceeds remaining balance.",
                ));
            }
            (invoice_no.to_owned(), Some(balance_cents))
        }
        None => (patient_code_from_id(&patient.id), None),
    };

    let accounts = clinic_accounts(&tx, &state, &auth, &patient.clinic_id).await?;
    let chosen = match payload.account_id.as_deref() {
        // Never answer with another account than the one on the screen.
        Some(id) => accounts.iter().find(|saved| saved.id == id),
        None => accounts.first(),
    }
    .ok_or(ApiError::Conflict("Bank transfer is not configured."))?;
    let account = chosen.account.clone();

    let memo = build_bank_transfer_memo(&reference);
    let qr_payload = create_bank_transfer_payload(&account, amount, &memo)?;

    tx.commit().await?;

    let generated_at = iso_utc(OffsetDateTime::now_utc());

    Ok(Json(BankTransferInstructionsResponse {
        account_id: chosen.id.clone(),
        accounts: accounts.iter().map(SavedAccount::label).collect(),
        bank_name: bank_name(&account.bank_bin),
        bank_bin: account.bank_bin,
        account_number: account.account_number,
        recipient_name: account.recipient_name,
        payload: qr_payload,
        amount,
        balance: balance_cents.map(|cents| (cents as f64) / 100.0),
        memo,
        generated_at,
        bank_account_verified: false,
    }))
}

/// The accounts of the clinic, then those of the whole organization. A clinic that turned
/// transfers off gets none: it must not silently fall back to the shared accounts.
async fn clinic_accounts(
    tx: &deadpool_postgres::Transaction<'_>,
    state: &AppState,
    auth: &AuthContext,
    clinic_id: &str,
) -> ApiResult<Vec<SavedAccount>> {
    let connections = tx
        .query(
            r#"SELECT "id", "clinicId" IS NOT NULL, "status" = 'ACTIVE'
               FROM "IntegrationConnection"
               WHERE "organizationId" = $1
                 AND "provider" = $2
                 AND ("clinicId" = $3 OR "clinicId" IS NULL)
                 AND "secretRef" IS NOT NULL
               ORDER BY "clinicId" NULLS LAST"#,
            &[
                &auth.session.organization_id,
                &BANK_TRANSFER_PROVIDER,
                &clinic_id,
            ],
        )
        .await?;

    let vault_key = derive_vault_key(state.config.auth_secret.as_str())?;
    let mut accounts: Vec<SavedAccount> = Vec::new();
    for connection in connections {
        let (id, own, active): (String, bool, bool) =
            (connection.get(0), connection.get(1), connection.get(2));
        if !active {
            if own {
                break;
            }
            continue;
        }
        for saved in load_accounts(tx, &vault_key, &auth.session.organization_id, &id).await? {
            if !accounts.iter().any(|kept| {
                kept.account.bank_bin == saved.account.bank_bin
                    && kept.account.account_number == saved.account.account_number
            }) {
                accounts.push(saved);
            }
        }
    }
    Ok(accounts)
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

/// What the patient's bank shows and staff look for on the statement. It names the invoice or
/// the patient code, never the person.
pub fn build_bank_transfer_memo(reference: &str) -> String {
    let code: String = reference
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(22)
        .collect();
    format!("TT {}", code.to_ascii_uppercase())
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
