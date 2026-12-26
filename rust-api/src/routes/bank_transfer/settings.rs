use super::vault::{VAULT_SECRET_REF, VaultScope, derive_vault_key, seal_integration_secrets};
use crate::AppState;
use crate::dates::iso_utc;
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, to_utc_primitive,
    write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::permissions::{ActionKey, RoleContext, can_perform_action, can_use_all_clinics};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use time::{OffsetDateTime, PrimitiveDateTime};

pub(super) const BANK_TRANSFER_PROVIDER: &str = "bank-transfer";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BankTransferAccount {
    pub bank_bin: String,
    pub account_number: String,
    pub recipient_name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankTransferClinicOption {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankTransferConnectionView {
    pub clinic_id: Option<String>,
    pub configured: bool,
    pub enabled: bool,
    pub updated_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BankTransferSettingsResponse {
    pub clinics: Vec<BankTransferClinicOption>,
    pub can_manage_organization: bool,
    pub is_demo: bool,
    pub connections: Vec<BankTransferConnectionView>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveBankTransferSettingsRequest {
    pub clinic_id: Option<String>,
    pub action: String,
    pub bank_bin: Option<String>,
    pub account_number: Option<String>,
    pub recipient_name: Option<String>,
    pub account_confirmed: Option<bool>,
}

/// GET /api/v1/integrations/bank-transfer/settings
pub async fn get_bank_transfer_settings(
    State(state): State<AppState>,
    auth: AuthContext,
) -> ApiResult<Json<BankTransferSettingsResponse>> {
    auth.require_action(ActionKey::SettingsManage)?;
    let db = state.pool.get().await?;
    let settings = load_bank_transfer_settings(&db, &auth).await?;
    Ok(Json(settings))
}

/// POST /api/v1/integrations/bank-transfer/settings
pub async fn save_bank_transfer_settings(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<SaveBankTransferSettingsRequest>,
) -> ApiResult<Json<BankTransferSettingsResponse>> {
    auth.require_action(ActionKey::SettingsManage)?;
    if auth.session.is_demo {
        return Err(ApiError::Forbidden);
    }

    let clinic_id = resolve_bank_transfer_scope(&auth, payload.clinic_id.as_deref())?;
    let action = payload.action.as_str();
    if !matches!(action, "save" | "enable" | "disable") {
        return Err(ApiError::BadRequest("Invalid bank transfer action."));
    }

    let saving = action == "save";
    let account = if saving {
        if payload.account_confirmed != Some(true) {
            return Err(ApiError::BadRequest(
                "Account confirmation is required before saving bank transfer credentials.",
            ));
        }
        let candidate = BankTransferAccount {
            bank_bin: payload.bank_bin.unwrap_or_default(),
            account_number: payload.account_number.unwrap_or_default(),
            recipient_name: payload.recipient_name.unwrap_or_default(),
        };
        validate_bank_transfer_account(&candidate)?;
        Some(candidate)
    } else {
        None
    };

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    tx.execute("SET TRANSACTION ISOLATION LEVEL SERIALIZABLE", &[])
        .await?;

    let scope_lock_key = format!(
        "{}:{}:{}",
        BANK_TRANSFER_PROVIDER,
        auth.session.organization_id,
        clinic_id.as_deref().unwrap_or("")
    );
    lock_resources_ordered(&tx, &[("integration_connection_scope", &scope_lock_key)]).await?;

    if let Some(ref cid) = clinic_id {
        let valid_clinic = tx
            .query_opt(
                r#"SELECT "id"
                   FROM "Clinic"
                   WHERE "id" = $1
                     AND "organizationId" = $2
                   LIMIT 1"#,
                &[cid, &auth.session.organization_id],
            )
            .await?;
        if valid_clinic.is_none() {
            return Err(ApiError::Forbidden);
        }
    }

    let existing = tx
        .query_opt(
            r#"SELECT "id", "status", "secretRef", "metadata"
               FROM "IntegrationConnection"
               WHERE "organizationId" = $1
                 AND "provider" = $2
                 AND "clinicId" IS NOT DISTINCT FROM $3
               LIMIT 1
               FOR UPDATE"#,
            &[
                &auth.session.organization_id,
                &BANK_TRANSFER_PROVIDER,
                &clinic_id,
            ],
        )
        .await?;

    let existing_id: Option<String> = existing.as_ref().map(|r| r.get(0));
    let existing_secret_ref: Option<String> = existing.as_ref().and_then(|r| r.get(2));
    let existing_metadata: Option<Value> = existing.as_ref().map(|r| r.get(3));

    if !saving && existing_secret_ref.as_deref() != Some(VAULT_SECRET_REF) {
        return Err(ApiError::Conflict(
            "Bank transfer is not configured for this scope.",
        ));
    }

    let next_status = if action == "disable" {
        "DISABLED"
    } else {
        "ACTIVE"
    };
    let capabilities = json!({
        "offlineInstructions": true,
        "automaticSettlement": false,
    });
    let metadata = if saving {
        json!({
            "accountAutomaticallyVerified": false,
            "confirmedByUserId": auth.session.user_id,
        })
    } else {
        existing_metadata.unwrap_or_else(|| json!({}))
    };
    let next_secret_ref = if saving {
        Some(VAULT_SECRET_REF.to_owned())
    } else {
        existing_secret_ref
    };
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let connection_id = if let Some(conn_id) = existing_id {
        tx.execute(
            r#"UPDATE "IntegrationConnection"
               SET "status" = $2,
                   "capabilities" = $3,
                   "secretRef" = $4,
                   "metadata" = $5,
                   "lastVerifiedAt" = NULL,
                   "updatedAt" = $6
               WHERE "id" = $1
                 AND "organizationId" = $7"#,
            &[
                &conn_id,
                &next_status,
                &capabilities,
                &next_secret_ref,
                &metadata,
                &now_p,
                &auth.session.organization_id,
            ],
        )
        .await?;
        conn_id
    } else {
        let new_id = generate_id("iconn_")?;
        tx.execute(
            r#"INSERT INTO "IntegrationConnection"
                ("id", "organizationId", "clinicId", "provider", "status",
                 "capabilities", "secretRef", "metadata", "lastVerifiedAt",
                 "createdAt", "updatedAt")
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8, NULL, $9, $9)"#,
            &[
                &new_id,
                &auth.session.organization_id,
                &clinic_id,
                &BANK_TRANSFER_PROVIDER,
                &next_status,
                &capabilities,
                &next_secret_ref,
                &metadata,
                &now_p,
            ],
        )
        .await?;
        new_id
    };

    if let Some(ref acct) = account {
        let mut secrets = BTreeMap::new();
        secrets.insert("accountNumber".to_owned(), acct.account_number.clone());
        secrets.insert("bankBin".to_owned(), acct.bank_bin.clone());
        secrets.insert("recipientName".to_owned(), acct.recipient_name.clone());

        let scope = VaultScope {
            organization_id: &auth.session.organization_id,
            connection_id: &connection_id,
            provider: BANK_TRANSFER_PROVIDER,
        };
        let vault_key = derive_vault_key(state.config.auth_secret.as_str())?;
        let ciphertext = seal_integration_secrets(&vault_key, scope, &secrets)?;

        let saved = tx
            .query_opt(
                r#"WITH scoped AS (
                     SELECT "id", "organizationId"
                     FROM "IntegrationConnection"
                     WHERE "id" = $1
                       AND "organizationId" = $2
                       AND "provider" = $3
                     FOR UPDATE
                   ), saved AS (
                     INSERT INTO "IntegrationCredential"
                       ("connectionId", "organizationId", "ciphertext", "createdAt", "updatedAt")
                     SELECT "id", "organizationId", $4, $5, $5
                     FROM scoped
                     ON CONFLICT ("connectionId") DO UPDATE
                       SET "ciphertext" = EXCLUDED."ciphertext",
                           "updatedAt" = EXCLUDED."updatedAt"
                       WHERE "IntegrationCredential"."organizationId" = EXCLUDED."organizationId"
                     RETURNING "connectionId", "organizationId"
                   )
                   UPDATE "IntegrationConnection" c
                   SET "secretRef" = 'vault:v1',
                       "updatedAt" = $5
                   FROM saved s
                   WHERE c."id" = s."connectionId"
                     AND c."organizationId" = s."organizationId"
                     AND c."provider" = $3
                   RETURNING c."id""#,
                &[
                    &connection_id,
                    &auth.session.organization_id,
                    &BANK_TRANSFER_PROVIDER,
                    &ciphertext,
                    &now_p,
                ],
            )
            .await?;

        if saved.is_none() {
            return Err(ApiError::NotFound);
        }
    }

    let audit_action = match action {
        "save" => "integration.bank_transfer_save",
        "enable" => "integration.bank_transfer_enable",
        _ => "integration.bank_transfer_disable",
    };

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: audit_action,
            entity_type: "IntegrationConnection",
            entity_id: Some(&connection_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "clinicId": clinic_id,
                "accountChanged": saving,
                "accountAutomaticallyVerified": false,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    let settings = load_bank_transfer_settings(&db, &auth).await?;
    Ok(Json(settings))
}

async fn load_bank_transfer_settings(
    db: &tokio_postgres::Client,
    auth: &AuthContext,
) -> ApiResult<BankTransferSettingsResponse> {
    let can_manage_org = can_use_all_clinics(auth.session.role_context());
    let clinics: Vec<BankTransferClinicOption> = auth
        .session
        .clinics
        .iter()
        .filter(|clinic| {
            auth.accessible_clinic_ids
                .iter()
                .any(|allowed| allowed == &clinic.id)
                && can_perform_action(
                    RoleContext {
                        active_clinic_id: Some(&clinic.id),
                        ..auth.session.role_context()
                    },
                    ActionKey::SettingsManage,
                )
        })
        .map(|clinic| BankTransferClinicOption {
            id: clinic.id.clone(),
            name: clinic.name.clone(),
        })
        .collect();

    let managed_clinic_ids: Vec<String> = clinics.iter().map(|c| c.id.clone()).collect();

    let rows = db
        .query(
            r#"SELECT "clinicId", "secretRef", "status", "updatedAt"
               FROM "IntegrationConnection"
               WHERE "organizationId" = $1
                 AND "provider" = $2
                 AND (
                   "clinicId" = ANY($3)
                   OR ($4 = true AND "clinicId" IS NULL)
                 )
               ORDER BY "clinicId" ASC NULLS FIRST"#,
            &[
                &auth.session.organization_id,
                &BANK_TRANSFER_PROVIDER,
                &managed_clinic_ids,
                &can_manage_org,
            ],
        )
        .await?;

    let mut connections = Vec::with_capacity(rows.len());
    for row in rows {
        let clinic_id: Option<String> = row.get(0);
        let secret_ref: Option<String> = row.get(1);
        let status: String = row.get(2);
        let updated_at: PrimitiveDateTime = row.get(3);
        connections.push(BankTransferConnectionView {
            clinic_id,
            configured: secret_ref.as_deref() == Some(VAULT_SECRET_REF),
            enabled: status == "ACTIVE",
            updated_at: iso_utc(updated_at.assume_utc()),
        });
    }

    Ok(BankTransferSettingsResponse {
        clinics,
        can_manage_organization: can_manage_org,
        is_demo: auth.session.is_demo,
        connections,
    })
}

fn resolve_bank_transfer_scope(
    auth: &AuthContext,
    clinic_id: Option<&str>,
) -> ApiResult<Option<String>> {
    match clinic_id {
        None => {
            if can_use_all_clinics(auth.session.role_context()) {
                Ok(None)
            } else {
                Err(ApiError::Forbidden)
            }
        }
        Some(cid) => {
            let trimmed = cid.trim();
            if trimmed.is_empty()
                || !auth
                    .accessible_clinic_ids
                    .iter()
                    .any(|allowed| allowed == trimmed)
                || !can_perform_action(
                    RoleContext {
                        active_clinic_id: Some(trimmed),
                        ..auth.session.role_context()
                    },
                    ActionKey::SettingsManage,
                )
            {
                return Err(ApiError::Forbidden);
            }
            Ok(Some(trimmed.to_owned()))
        }
    }
}

pub fn validate_bank_transfer_account(account: &BankTransferAccount) -> ApiResult<()> {
    let bin_ok =
        account.bank_bin.len() == 6 && account.bank_bin.bytes().all(|b| b.is_ascii_digit());
    let acct_ok = (1..=19).contains(&account.account_number.len())
        && account.account_number.bytes().all(|b| b.is_ascii_digit());
    let name_ok = !account.recipient_name.is_empty()
        && account.recipient_name.trim() == account.recipient_name
        && account.recipient_name.len() <= 200
        && !account.recipient_name.chars().any(char::is_control);

    if !(bin_ok && acct_ok && name_ok) {
        return Err(ApiError::BadRequest(
            "Valid 6-digit bank BIN, numeric account number, and recipient name are required.",
        ));
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::routes::bank_transfer::qr::{
        MAX_BANK_TRANSFER_VND, build_bank_transfer_memo, create_bank_transfer_payload,
    };

    #[test]
    fn vietqr_rejects_invalid_bin_amount_and_memo() {
        let bad_bin = BankTransferAccount {
            bank_bin: "97043".to_owned(),
            account_number: "0123456789".to_owned(),
            recipient_name: "Clinic".to_owned(),
        };
        assert!(validate_bank_transfer_account(&bad_bin).is_err());

        let bad_name = BankTransferAccount {
            bank_bin: "970436".to_owned(),
            account_number: "0123456789".to_owned(),
            recipient_name: " Clinic ".to_owned(),
        };
        assert!(validate_bank_transfer_account(&bad_name).is_err());

        let ok = BankTransferAccount {
            bank_bin: "970436".to_owned(),
            account_number: "0123456789".to_owned(),
            recipient_name: "Nha Khoa NhaVista".to_owned(),
        };
        assert!(create_bank_transfer_payload(&ok, 0, "CD 1234").is_err());
        assert!(create_bank_transfer_payload(&ok, MAX_BANK_TRANSFER_VND + 1, "CD 1234").is_err());
        assert!(create_bank_transfer_payload(&ok, 100_000, "lowercase-not-ok").is_err());
        assert_eq!(
            build_bank_transfer_memo("org_1", "inv_1").unwrap(),
            "CD 58FD4282C14EA6A2C2CC"
        );
    }
}
