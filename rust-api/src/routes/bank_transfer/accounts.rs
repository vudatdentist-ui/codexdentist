//! The receiving accounts of one scope, sealed together in the credential vault.
use super::vault::{VAULT_SECRET_REF, VaultScope, open_integration_secrets};
use crate::error::{ApiError, ApiResult};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub(super) const BANK_TRANSFER_PROVIDER: &str = "bank-transfer";

pub(super) const MAX_ACCOUNTS: usize = 20;

/// Banks that take NAPAS 247 transfers by QR, with their codes from the public `VietQR` directory.
const BANKS: &[(&str, &str)] = &[
    ("970436", "Vietcombank"),
    ("970415", "VietinBank"),
    ("970418", "BIDV"),
    ("970405", "Agribank"),
    ("970422", "MB Bank"),
    ("970407", "Techcombank"),
    ("970416", "ACB"),
    ("970432", "VPBank"),
    ("970423", "TPBank"),
    ("970403", "Sacombank"),
    ("970425", "ABBANK"),
    ("970409", "Bac A Bank"),
    ("970438", "BAOVIET Bank"),
    ("970454", "BVBank"),
    ("546034", "Cake by VPBank"),
    ("422589", "CIMB"),
    ("970446", "Co-opBank"),
    ("970431", "Eximbank"),
    ("970437", "HDBank"),
    ("970434", "Indovina Bank"),
    ("668888", "KBank"),
    ("970452", "KienlongBank"),
    ("970449", "LPBank"),
    ("970414", "MBV"),
    ("970426", "MSB"),
    ("970428", "Nam A Bank"),
    ("970419", "NCB"),
    ("970448", "OCB"),
    ("970430", "PGBank"),
    ("970412", "PVcomBank"),
    ("970400", "Saigonbank"),
    ("970429", "SCB"),
    ("970440", "SeABank"),
    ("970443", "SHB"),
    ("970424", "Shinhan Bank"),
    ("963388", "Timo"),
    ("546035", "Ubank"),
    ("970444", "VCBNeo"),
    ("970441", "VIB"),
    ("970427", "VietABank"),
    ("970433", "VietBank"),
    ("970457", "Woori Bank"),
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BankTransferAccount {
    pub bank_bin: String,
    pub account_number: String,
    pub recipient_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SavedAccount {
    pub id: String,
    #[serde(flatten)]
    pub account: BankTransferAccount,
}

/// Enough to tell accounts apart without showing the number.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankAccountLabel {
    pub id: String,
    pub bank_name: String,
    pub last_digits: String,
}

impl SavedAccount {
    pub(super) fn label(&self) -> BankAccountLabel {
        let number = &self.account.account_number;
        BankAccountLabel {
            id: self.id.clone(),
            bank_name: bank_name(&self.account.bank_bin),
            // Account numbers are ASCII, so bytes are characters.
            last_digits: number[number.len().saturating_sub(4)..].to_owned(),
        }
    }
}

pub(super) fn bank_names() -> Vec<&'static str> {
    BANKS.iter().map(|(_, name)| *name).collect()
}

pub(super) fn bank_bin(name: &str) -> Option<String> {
    BANKS
        .iter()
        .find(|(_, listed)| *listed == name)
        .map(|(bin, _)| (*bin).to_owned())
}

pub(super) fn bank_name(bank_bin: &str) -> String {
    BANKS
        .iter()
        .find(|(bin, _)| *bin == bank_bin)
        .map_or_else(|| format!("BIN {bank_bin}"), |(_, name)| (*name).to_owned())
}

pub fn validate_bank_transfer_account(account: &BankTransferAccount) -> ApiResult<()> {
    let bin_ok =
        account.bank_bin.len() == 6 && account.bank_bin.bytes().all(|b| b.is_ascii_digit());
    // Banks also issue numbers with letters, such as virtual accounts.
    let acct_ok = (1..=19).contains(&account.account_number.len())
        && account
            .account_number
            .bytes()
            .all(|b| b.is_ascii_alphanumeric());
    let name_ok = !account.recipient_name.is_empty()
        && account.recipient_name.trim() == account.recipient_name
        && account.recipient_name.len() <= 200
        && !account.recipient_name.chars().any(char::is_control);

    if !(bin_ok && acct_ok && name_ok) {
        return Err(ApiError::BadRequest(
            "Valid 6-digit bank BIN, account number, and recipient name are required.",
        ));
    }
    Ok(())
}

/// The first account is also kept under the names used before several were possible,
/// so that the previous release can still read what this one saves.
pub(super) fn to_secrets(accounts: &[SavedAccount]) -> ApiResult<BTreeMap<String, String>> {
    let mut secrets = BTreeMap::new();
    if let Some(SavedAccount { account, .. }) = accounts.first() {
        secrets.insert("accountNumber".to_owned(), account.account_number.clone());
        secrets.insert("bankBin".to_owned(), account.bank_bin.clone());
        secrets.insert("recipientName".to_owned(), account.recipient_name.clone());
    }
    let list = serde_json::to_string(accounts)
        .map_err(|err| ApiError::from_internal("bank_transfer_accounts_serialize", err))?;
    secrets.insert("accounts".to_owned(), list);
    Ok(secrets)
}

pub(super) fn from_secrets(
    connection_id: &str,
    secrets: &BTreeMap<String, String>,
) -> ApiResult<Vec<SavedAccount>> {
    let first = BankTransferAccount {
        bank_bin: secrets.get("bankBin").cloned().unwrap_or_default(),
        account_number: secrets.get("accountNumber").cloned().unwrap_or_default(),
        recipient_name: secrets.get("recipientName").cloned().unwrap_or_default(),
    };
    let accounts = match secrets.get("accounts") {
        Some(list) => serde_json::from_str::<Vec<SavedAccount>>(list)
            .map_err(|err| ApiError::from_internal("bank_transfer_accounts_parse", err))?,
        None => vec![SavedAccount {
            id: connection_id.to_owned(),
            account: first,
        }],
    };
    for saved in &accounts {
        validate_bank_transfer_account(&saved.account)?;
    }
    Ok(accounts)
}

/// Reads the accounts of a connection that belongs to the organization.
pub(super) async fn load_accounts(
    db: &impl deadpool_postgres::GenericClient,
    vault_key: &[u8; 32],
    organization_id: &str,
    connection_id: &str,
) -> ApiResult<Vec<SavedAccount>> {
    let row = db
        .query_opt(
            r#"SELECT s."ciphertext"
               FROM "IntegrationConnection" c
               JOIN "IntegrationCredential" s
                 ON s."connectionId" = c."id"
                AND s."organizationId" = c."organizationId"
               WHERE c."id" = $1
                 AND c."organizationId" = $2
                 AND c."provider" = $3
                 AND c."secretRef" = $4
               LIMIT 1"#,
            &[
                &connection_id,
                &organization_id,
                &BANK_TRANSFER_PROVIDER,
                &VAULT_SECRET_REF,
            ],
        )
        .await?;
    let Some(row) = row else {
        return Ok(Vec::new());
    };
    let scope = VaultScope {
        organization_id,
        connection_id,
        provider: BANK_TRANSFER_PROVIDER,
    };
    let secrets = open_integration_secrets(vault_key, scope, row.get(0))?;
    from_secrets(connection_id, &secrets)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn saved(id: &str, number: &str) -> SavedAccount {
        SavedAccount {
            id: id.to_owned(),
            account: BankTransferAccount {
                bank_bin: "970436".to_owned(),
                account_number: number.to_owned(),
                recipient_name: "Nha Khoa NhaVista".to_owned(),
            },
        }
    }

    #[test]
    fn several_accounts_survive_the_vault_and_the_previous_release_reads_the_first() {
        let accounts = vec![saved("a", "0123456789"), saved("b", "VQR12345")];
        let secrets = to_secrets(&accounts).unwrap();
        assert_eq!(from_secrets("conn", &secrets).unwrap(), accounts);
        assert_eq!(secrets["accountNumber"], "0123456789");
        assert_eq!(accounts[1].label().last_digits, "2345");
        assert_eq!(accounts[0].label().bank_name, "Vietcombank");
        assert_eq!(saved("c", "12").label().last_digits, "12");
        assert_eq!(bank_name("999999"), "BIN 999999");
        assert_eq!(bank_bin("KienlongBank").as_deref(), Some("970452"));
        assert_eq!(bank_bin("Elsewhere"), None);
    }

    #[test]
    fn an_account_saved_before_several_were_possible_is_still_there() {
        let mut secrets = to_secrets(&[saved("a", "0123456789")]).unwrap();
        secrets.remove("accounts");
        assert_eq!(
            from_secrets("conn", &secrets).unwrap(),
            vec![saved("conn", "0123456789")]
        );
        secrets.insert("bankBin".to_owned(), "97043".to_owned());
        assert!(from_secrets("conn", &secrets).is_err());
    }

    #[test]
    fn bank_codes_are_six_digits_and_listed_once() {
        let mut bins: Vec<_> = BANKS.iter().map(|(bin, _)| *bin).collect();
        assert!(
            bins.iter()
                .all(|b| b.len() == 6 && b.bytes().all(|c| c.is_ascii_digit()))
        );
        bins.sort_unstable();
        bins.dedup();
        assert_eq!(bins.len(), BANKS.len());
    }
}
