use crate::AppState;
use crate::db::{
    AuditLogEntry, generate_id, lock_resources_ordered, to_utc_primitive, write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::permissions::{
    ActionKey, AppRole, RoleContext, can_perform_action, can_use_all_clinics,
};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD as BASE64_STANDARD, URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use subtle::ConstantTimeEq;
use time::format_description::well_known::Rfc3339;
use time::macros::{offset, time};
use time::{Date, Month, OffsetDateTime, PrimitiveDateTime, UtcOffset};
use tokio_postgres::Transaction;
use tokio_postgres::error::SqlState;
use zeroize::Zeroizing;

pub const MAX_BANK_TRANSFER_VND: i64 = 499_999_999;

const BANK_TRANSFER_PROVIDER: &str = "bank-transfer";
const VAULT_NAMESPACE: &str = "codexdentist/integration-credentials/v1";
const VAULT_HKDF_INFO: &str = "credential-vault/aes-256-gcm";
const VAULT_SECRET_REF: &str = "vault:v1";
const VAULT_MAX_PLAINTEXT_BYTES: usize = 32_768;
const VAULT_MAX_ENVELOPE_BYTES: usize = 45_000;

pub const LAB_STATUSES: &[&str] = &[
    "DRAFT",
    "SENT",
    "IN_PROGRESS",
    "READY",
    "DELIVERED",
    "CANCELLED",
];

pub const STERILIZATION_STATUSES: &[&str] =
    &["PREPARING", "RUNNING", "PASSED", "FAILED", "RELEASED"];

type HmacSha256 = Hmac<Sha256>;

// ============================================================================
// Request & Response Types — Bank Transfer (VietQR)
// ============================================================================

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

// ============================================================================
// Request & Response Types — Lab Operations
// ============================================================================

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListLabCasesQuery {
    pub patient_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateLabCaseRequest {
    pub patient_id: String,
    pub treatment_service_id: Option<String>,
    pub title: String,
    pub work_type: String,
    pub laboratory_name: Option<String>,
    pub due_at: Option<String>,
    pub notes: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatusRequest {
    pub status: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchLabPatientsRequest {
    pub purpose: String,
    pub query: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LabCasePatientRef {
    pub full_name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LabCaseClinicRef {
    pub name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LabCaseRecord {
    pub id: String,
    pub clinic_id: String,
    pub patient_id: String,
    pub treatment_service_id: Option<String>,
    pub case_no: String,
    pub title: String,
    pub laboratory_name: Option<String>,
    pub work_type: String,
    pub status: String,
    pub due_at: Option<String>,
    pub sent_at: Option<String>,
    pub received_at: Option<String>,
    pub notes: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub patient: LabCasePatientRef,
    pub clinic: LabCaseClinicRef,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListLabCasesResponse {
    pub cases: Vec<LabCaseRecord>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LabCaseEnvelope {
    #[serde(rename = "case")]
    pub lab_case: LabCaseRecord,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LabPatientSearchItem {
    pub id: String,
    pub full_name: String,
    pub phone: String,
    pub clinic: LabCaseClinicRef,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchLabPatientsResponse {
    pub patients: Vec<LabPatientSearchItem>,
}

// ============================================================================
// Request & Response Types — Sterilization Operations
// ============================================================================

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateSterilizationInstrumentRequest {
    pub clinic_id: Option<String>,
    pub code: String,
    pub name: String,
    pub category: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateSterilizationCycleRequest {
    pub clinic_id: Option<String>,
    #[serde(default)]
    pub instrument_ids: Vec<String>,
    pub method: String,
    pub machine_name: Option<String>,
    pub notes: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SterilizationInstrumentRecord {
    pub id: String,
    pub clinic_id: String,
    pub code: String,
    pub name: String,
    pub category: String,
    pub status: String,
    pub created_at: String,
    pub updated_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub busy: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SterilizationCycleInstrumentInfo {
    pub code: String,
    pub name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SterilizationCycleInstrumentLink {
    pub instrument_id: String,
    pub instrument: SterilizationCycleInstrumentInfo,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SterilizationCycleRecord {
    pub id: String,
    pub clinic_id: String,
    pub cycle_no: String,
    pub status: String,
    pub method: String,
    pub machine_name: Option<String>,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
    pub released_at: Option<String>,
    pub notes: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub instruments: Vec<SterilizationCycleInstrumentLink>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListSterilizationCyclesResponse {
    pub cycles: Vec<SterilizationCycleRecord>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SterilizationCycleEnvelope {
    pub cycle: SterilizationCycleRecord,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListSterilizationInstrumentsResponse {
    pub instruments: Vec<SterilizationInstrumentRecord>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SterilizationInstrumentEnvelope {
    pub instrument: SterilizationInstrumentRecord,
}

// ============================================================================
// Bank Transfer (VietQR) Handlers
// ============================================================================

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

    let generated_at = format_iso_utc(OffsetDateTime::now_utc())?;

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
            updated_at: format_iso_utc(updated_at.assume_utc())?,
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

// ============================================================================
// Lab Operations Handlers
// ============================================================================

/// GET /api/v1/lab/cases
pub async fn list_lab_cases(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<ListLabCasesQuery>,
) -> ApiResult<Json<ListLabCasesResponse>> {
    auth.require_action(ActionKey::LabCaseView)?;

    let patient_filter = normalize_optional_str(query.patient_id.as_deref());
    let db = state.pool.get().await?;

    if let Some(ref pid) = patient_filter {
        let exists = db
            .query_opt(
                r#"SELECT "id"
                   FROM "Patient"
                   WHERE "id" = $1
                     AND "organizationId" = $2
                     AND "clinicId" = ANY($3)
                   LIMIT 1"#,
                &[
                    pid,
                    &auth.session.organization_id,
                    &auth.accessible_clinic_ids,
                ],
            )
            .await?;
        if exists.is_none() {
            return Err(ApiError::NotFound);
        }
    }

    let rows = db
        .query(
            r#"SELECT
                 lc."id",
                 lc."clinicId",
                 lc."patientId",
                 lc."treatmentServiceId",
                 lc."caseNo",
                 lc."title",
                 lc."laboratoryName",
                 lc."workType",
                 lc."status",
                 lc."dueAt",
                 lc."sentAt",
                 lc."receivedAt",
                 lc."notes",
                 lc."createdAt",
                 lc."updatedAt",
                 p."fullName",
                 c."name"
               FROM "LabCase" lc
               JOIN "Patient" p ON p."id" = lc."patientId"
               JOIN "Clinic" c ON c."id" = lc."clinicId"
               WHERE lc."organizationId" = $1
                 AND lc."clinicId" = ANY($2)
                 AND ($3::text IS NULL OR lc."patientId" = $3)
               ORDER BY lc."dueAt" ASC NULLS LAST, lc."createdAt" DESC
               LIMIT 200"#,
            &[
                &auth.session.organization_id,
                &auth.accessible_clinic_ids,
                &patient_filter,
            ],
        )
        .await?;

    let mut cases = Vec::with_capacity(rows.len());
    for row in rows {
        cases.push(map_lab_case_row(&row)?);
    }

    Ok(Json(ListLabCasesResponse { cases }))
}

/// POST /api/v1/lab/cases
pub async fn create_lab_case(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateLabCaseRequest>,
) -> ApiResult<(StatusCode, Json<LabCaseEnvelope>)> {
    auth.require_action(ActionKey::LabCaseCreate)?;

    let patient_id = payload.patient_id.trim().to_owned();
    let title = normalize_required_text(&payload.title, 200)
        .ok_or(ApiError::BadRequest("Lab case title is required."))?;
    let work_type = normalize_required_text(&payload.work_type, 200)
        .ok_or(ApiError::BadRequest("Lab case workType is required."))?;
    if patient_id.is_empty() {
        return Err(ApiError::BadRequest("patientId is required."));
    }

    let treatment_service_id = normalize_optional_str(payload.treatment_service_id.as_deref());
    let laboratory_name = normalize_optional_bounded(payload.laboratory_name.as_deref(), 160);
    let notes = normalize_optional_bounded(payload.notes.as_deref(), 4000);
    let due_at = match normalize_optional_str(payload.due_at.as_deref()) {
        None => None,
        Some(raw) => Some(
            parse_optional_timestamp_vietnam(&raw)
                .ok_or(ApiError::BadRequest("Invalid dueAt date format."))?,
        ),
    };

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let now = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now);
    let due_at_p = due_at.map(to_utc_primitive);
    let case_id = generate_id("lab_")?;
    let case_no = generate_dated_code("LAB", now)?;

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let patient_row = tx
        .query_opt(
            r#"SELECT "id", "clinicId"
               FROM "Patient"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)
               LIMIT 1"#,
            &[
                &patient_id,
                &auth.session.organization_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_patient_id: String = patient_row.get(0);
    let patient_clinic_id: String = patient_row.get(1);

    if let Some(ref ts_id) = treatment_service_id {
        let valid_service = tx
            .query_opt(
                r#"SELECT "id"
                   FROM "TreatmentService"
                   WHERE "id" = $1
                     AND "organizationId" = $2
                     AND "clinicId" = $3
                     AND "patientId" = $4
                   LIMIT 1"#,
                &[
                    ts_id,
                    &auth.session.organization_id,
                    &patient_clinic_id,
                    &found_patient_id,
                ],
            )
            .await?;
        if valid_service.is_none() {
            return Err(ApiError::NotFound);
        }
    }

    tx.execute(
        r#"INSERT INTO "LabCase"
            ("id", "organizationId", "clinicId", "patientId", "treatmentServiceId",
             "caseNo", "title", "laboratoryName", "workType", "status",
             "dueAt", "notes", "createdById", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5,
             $6, $7, $8, $9, 'DRAFT',
             $10, $11, $12, $13, $13
           )"#,
        &[
            &case_id,
            &auth.session.organization_id,
            &patient_clinic_id,
            &found_patient_id,
            &treatment_service_id,
            &case_no,
            &title,
            &laboratory_name,
            &work_type,
            &due_at_p,
            &notes,
            &actor_id,
            &now_p,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: "lab.case_created",
            entity_type: "LabCase",
            entity_id: Some(&case_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "caseNo": case_no,
                "patientId": found_patient_id,
                "clinicId": patient_clinic_id,
            })),
        },
    )
    .await?;

    let created_row = fetch_lab_case_by_id(&tx, &case_id, &auth.session.organization_id).await?;
    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(LabCaseEnvelope {
            lab_case: created_row,
        }),
    ))
}

/// POST /api/v1/lab/cases/{caseId}/status
pub async fn update_lab_case_status(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(case_id): Path<String>,
    headers: HeaderMap,
    Json(payload): Json<UpdateStatusRequest>,
) -> ApiResult<Json<LabCaseEnvelope>> {
    auth.require_action(ActionKey::LabCaseUpdate)?;

    let trimmed_id = case_id.trim().to_owned();
    let next_status = payload.status.trim().to_owned();
    if trimmed_id.is_empty() {
        return Err(ApiError::NotFound);
    }

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("lab_case", &trimmed_id)]).await?;

    let current_row = tx
        .query_opt(
            r#"SELECT "id", "status", "caseNo", "patientId", "clinicId"
               FROM "LabCase"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)
               FOR UPDATE"#,
            &[
                &trimmed_id,
                &auth.session.organization_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_id: String = current_row.get(0);
    let current_status: String = current_row.get(1);
    let case_no: String = current_row.get(2);
    let patient_id: String = current_row.get(3);
    let clinic_id: String = current_row.get(4);

    validate_lab_transition(&current_status, &next_status)?;

    if next_status == current_status {
        let unchanged = fetch_lab_case_by_id(&tx, &found_id, &auth.session.organization_id).await?;
        tx.commit().await?;
        return Ok(Json(LabCaseEnvelope {
            lab_case: unchanged,
        }));
    }

    let now_p = to_utc_primitive(OffsetDateTime::now_utc());
    let set_sent = next_status == "SENT";
    let set_received = next_status == "READY";

    let affected = tx
        .execute(
            r#"UPDATE "LabCase"
               SET "status" = $1,
                   "sentAt" = CASE WHEN $2 THEN $3 ELSE "sentAt" END,
                   "receivedAt" = CASE WHEN $4 THEN $3 ELSE "receivedAt" END,
                   "updatedAt" = $3
               WHERE "id" = $5
                 AND "organizationId" = $6
                 AND "clinicId" = $7
                 AND "status" = $8"#,
            &[
                &next_status,
                &set_sent,
                &now_p,
                &set_received,
                &found_id,
                &auth.session.organization_id,
                &clinic_id,
                &current_status,
            ],
        )
        .await?;

    if affected != 1 {
        return Err(ApiError::Conflict(
            "Lab case status changed concurrently. Please retry.",
        ));
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: "lab.case_status_changed",
            entity_type: "LabCase",
            entity_id: Some(&found_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "caseNo": case_no,
                "patientId": patient_id,
                "clinicId": clinic_id,
                "from": current_status,
                "to": next_status,
            })),
        },
    )
    .await?;

    let updated = fetch_lab_case_by_id(&tx, &found_id, &auth.session.organization_id).await?;
    tx.commit().await?;

    Ok(Json(LabCaseEnvelope { lab_case: updated }))
}

/// POST /api/v1/lab/patients
pub async fn search_lab_patients(
    State(state): State<AppState>,
    auth: AuthContext,
    Json(payload): Json<SearchLabPatientsRequest>,
) -> ApiResult<Json<SearchLabPatientsResponse>> {
    auth.require_action(ActionKey::LabCaseCreate)?;

    if payload.purpose != "lab" {
        return Err(ApiError::BadRequest("Invalid patient lookup purpose."));
    }

    let trimmed: String = payload.query.trim().chars().take(120).collect();
    let pattern = if trimmed.is_empty() {
        None
    } else {
        Some(format!("%{}%", escape_like_pattern(&trimmed)))
    };

    let db = state.pool.get().await?;
    let rows = db
        .query(
            r#"SELECT p."id", p."fullName", p."phone", c."name"
               FROM "Patient" p
               JOIN "Clinic" c ON c."id" = p."clinicId"
               WHERE p."organizationId" = $1
                 AND p."clinicId" = ANY($2)
                 AND (
                   $3::text IS NULL
                   OR p."fullName" ILIKE $3 ESCAPE '\'
                   OR p."phone" LIKE $3 ESCAPE '\'
                 )
               ORDER BY p."fullName" ASC, p."id" ASC
               LIMIT 50"#,
            &[
                &auth.session.organization_id,
                &auth.accessible_clinic_ids,
                &pattern,
            ],
        )
        .await?;

    let patients = rows
        .into_iter()
        .map(|row| LabPatientSearchItem {
            id: row.get(0),
            full_name: row.get(1),
            phone: row.get(2),
            clinic: LabCaseClinicRef { name: row.get(3) },
        })
        .collect();

    Ok(Json(SearchLabPatientsResponse { patients }))
}

async fn fetch_lab_case_by_id(
    tx: &Transaction<'_>,
    case_id: &str,
    organization_id: &str,
) -> ApiResult<LabCaseRecord> {
    let row = tx
        .query_opt(
            r#"SELECT
                 lc."id",
                 lc."clinicId",
                 lc."patientId",
                 lc."treatmentServiceId",
                 lc."caseNo",
                 lc."title",
                 lc."laboratoryName",
                 lc."workType",
                 lc."status",
                 lc."dueAt",
                 lc."sentAt",
                 lc."receivedAt",
                 lc."notes",
                 lc."createdAt",
                 lc."updatedAt",
                 p."fullName",
                 c."name"
               FROM "LabCase" lc
               JOIN "Patient" p ON p."id" = lc."patientId"
               JOIN "Clinic" c ON c."id" = lc."clinicId"
               WHERE lc."id" = $1
                 AND lc."organizationId" = $2
               LIMIT 1"#,
            &[&case_id, &organization_id],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    map_lab_case_row(&row)
}

fn map_lab_case_row(row: &tokio_postgres::Row) -> ApiResult<LabCaseRecord> {
    let due_at = row
        .get::<_, Option<PrimitiveDateTime>>(9)
        .map(|dt| format_iso_utc(dt.assume_utc()))
        .transpose()?;
    let sent_at = row
        .get::<_, Option<PrimitiveDateTime>>(10)
        .map(|dt| format_iso_utc(dt.assume_utc()))
        .transpose()?;
    let received_at = row
        .get::<_, Option<PrimitiveDateTime>>(11)
        .map(|dt| format_iso_utc(dt.assume_utc()))
        .transpose()?;
    let created_at = format_iso_utc(row.get::<_, PrimitiveDateTime>(13).assume_utc())?;
    let updated_at = format_iso_utc(row.get::<_, PrimitiveDateTime>(14).assume_utc())?;

    Ok(LabCaseRecord {
        id: row.get(0),
        clinic_id: row.get(1),
        patient_id: row.get(2),
        treatment_service_id: row.get(3),
        case_no: row.get(4),
        title: row.get(5),
        laboratory_name: row.get(6),
        work_type: row.get(7),
        status: row.get(8),
        due_at,
        sent_at,
        received_at,
        notes: row.get(12),
        created_at,
        updated_at,
        patient: LabCasePatientRef {
            full_name: row.get(15),
        },
        clinic: LabCaseClinicRef { name: row.get(16) },
    })
}

// ============================================================================
// Sterilization Operations Handlers
// ============================================================================

/// GET /api/v1/sterilization/cycles
pub async fn list_sterilization_cycles(
    State(state): State<AppState>,
    auth: AuthContext,
) -> ApiResult<Json<ListSterilizationCyclesResponse>> {
    auth.require_action(ActionKey::SterilizationView)?;

    let db = state.pool.get().await?;
    let cycle_rows = db
        .query(
            r#"SELECT
                 "id", "clinicId", "cycleNo", "status", "method", "machineName",
                 "startedAt", "completedAt", "releasedAt", "notes", "createdAt", "updatedAt"
               FROM "SterilizationCycle"
               WHERE "organizationId" = $1
                 AND "clinicId" = ANY($2)
               ORDER BY "createdAt" DESC
               LIMIT 200"#,
            &[&auth.session.organization_id, &auth.accessible_clinic_ids],
        )
        .await?;

    let cycle_ids: Vec<String> = cycle_rows.iter().map(|r| r.get(0)).collect();
    let mut links_by_cycle: HashMap<String, Vec<SterilizationCycleInstrumentLink>> = HashMap::new();

    if !cycle_ids.is_empty() {
        let link_rows = db
            .query(
                r#"SELECT sci."cycleId", sci."instrumentId", si."code", si."name"
                   FROM "SterilizationCycleInstrument" sci
                   JOIN "SterilizationInstrument" si
                     ON si."id" = sci."instrumentId"
                    AND si."organizationId" = sci."organizationId"
                    AND si."clinicId" = sci."clinicId"
                   WHERE sci."organizationId" = $1
                     AND sci."cycleId" = ANY($2)
                   ORDER BY si."code" ASC, si."id" ASC"#,
                &[&auth.session.organization_id, &cycle_ids],
            )
            .await?;

        for row in link_rows {
            let cycle_id: String = row.get(0);
            links_by_cycle
                .entry(cycle_id)
                .or_default()
                .push(SterilizationCycleInstrumentLink {
                    instrument_id: row.get(1),
                    instrument: SterilizationCycleInstrumentInfo {
                        code: row.get(2),
                        name: row.get(3),
                    },
                });
        }
    }

    let mut cycles = Vec::with_capacity(cycle_rows.len());
    for row in cycle_rows {
        let id: String = row.get(0);
        let instruments = links_by_cycle.remove(&id).unwrap_or_default();
        cycles.push(map_sterilization_cycle_row(&row, instruments)?);
    }

    Ok(Json(ListSterilizationCyclesResponse { cycles }))
}

/// POST /api/v1/sterilization/cycles
pub async fn create_sterilization_cycle(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateSterilizationCycleRequest>,
) -> ApiResult<(StatusCode, Json<SterilizationCycleEnvelope>)> {
    auth.require_action(ActionKey::SterilizationCreate)?;

    let clinic_id = resolve_sterilization_clinic(&auth, payload.clinic_id.as_deref())?;
    if payload.instrument_ids.len() > 100 {
        return Err(ApiError::BadRequest(
            "At most 100 instruments may be included in a sterilization cycle.",
        ));
    }

    let mut seen = HashSet::new();
    let mut instrument_ids = Vec::new();
    for raw_id in payload.instrument_ids {
        let trimmed = raw_id.trim().to_owned();
        if !trimmed.is_empty() && seen.insert(trimmed.clone()) {
            instrument_ids.push(trimmed);
        }
    }
    if instrument_ids.is_empty() {
        return Err(ApiError::BadRequest(
            "At least one instrument is required to start a sterilization cycle.",
        ));
    }

    let method = normalize_required_text(&payload.method, 200)
        .ok_or(ApiError::BadRequest("Sterilization method is required."))?;
    let machine_name = normalize_optional_bounded(payload.machine_name.as_deref(), 160);
    let notes = normalize_optional_bounded(payload.notes.as_deref(), 4000);

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let now = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now);
    let cycle_id = generate_id("stzc_")?;
    let cycle_no = generate_dated_code("STZ", now)?;

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let lock_keys: Vec<String> = instrument_ids
        .iter()
        .map(|inst_id| format!("{}:{clinic_id}:{inst_id}", auth.session.organization_id))
        .collect();
    let lock_refs: Vec<(&str, &str)> = lock_keys
        .iter()
        .map(|k| ("sterilization_instrument", k.as_str()))
        .collect();
    lock_resources_ordered(&tx, &lock_refs).await?;

    let found_instruments = tx
        .query(
            r#"SELECT "id"
               FROM "SterilizationInstrument"
               WHERE "id" = ANY($1)
                 AND "organizationId" = $2
                 AND "clinicId" = $3
                 AND "status" = 'ACTIVE'"#,
            &[&instrument_ids, &auth.session.organization_id, &clinic_id],
        )
        .await?;

    if found_instruments.len() != instrument_ids.len() {
        return Err(ApiError::BadRequest(
            "One or more instruments are invalid or outside the selected clinic.",
        ));
    }

    let busy_row = tx
        .query_opt(
            r#"SELECT sci."instrumentId"
               FROM "SterilizationCycleInstrument" sci
               JOIN "SterilizationCycle" sc
                 ON sc."id" = sci."cycleId"
                AND sc."organizationId" = sci."organizationId"
                AND sc."clinicId" = sci."clinicId"
               WHERE sci."organizationId" = $1
                 AND sci."clinicId" = $2
                 AND sci."instrumentId" = ANY($3)
                 AND sc."status" IN ('PREPARING', 'RUNNING', 'PASSED')
               LIMIT 1"#,
            &[&auth.session.organization_id, &clinic_id, &instrument_ids],
        )
        .await?;

    if busy_row.is_some() {
        return Err(ApiError::Conflict(
            "One or more instruments are already assigned to an active sterilization cycle.",
        ));
    }

    tx.execute(
        r#"INSERT INTO "SterilizationCycle"
            ("id", "organizationId", "clinicId", "cycleNo", "status",
             "method", "machineName", "notes", "createdById", "createdAt", "updatedAt")
           VALUES ($1, $2, $3, $4, 'PREPARING', $5, $6, $7, $8, $9, $9)"#,
        &[
            &cycle_id,
            &auth.session.organization_id,
            &clinic_id,
            &cycle_no,
            &method,
            &machine_name,
            &notes,
            &actor_id,
            &now_p,
        ],
    )
    .await?;

    for inst_row in &found_instruments {
        let inst_id: String = inst_row.get(0);
        tx.execute(
            r#"INSERT INTO "SterilizationCycleInstrument"
                ("cycleId", "instrumentId", "organizationId", "clinicId", "includedAt")
               VALUES ($1, $2, $3, $4, $5)"#,
            &[
                &cycle_id,
                &inst_id,
                &auth.session.organization_id,
                &clinic_id,
                &now_p,
            ],
        )
        .await?;
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: "sterilization.cycle_created",
            entity_type: "SterilizationCycle",
            entity_id: Some(&cycle_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "cycleNo": cycle_no,
                "clinicId": clinic_id,
                "instrumentCount": found_instruments.len(),
            })),
        },
    )
    .await?;

    let created = fetch_sterilization_cycle_by_id(&tx, &cycle_id, &auth.session.organization_id)
        .await?;
    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(SterilizationCycleEnvelope { cycle: created }),
    ))
}

/// POST /api/v1/sterilization/cycles/{cycleId}/status
pub async fn update_sterilization_cycle_status(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(cycle_id): Path<String>,
    headers: HeaderMap,
    Json(payload): Json<UpdateStatusRequest>,
) -> ApiResult<Json<SterilizationCycleEnvelope>> {
    auth.require_action(ActionKey::SterilizationUpdate)?;

    let trimmed_id = cycle_id.trim().to_owned();
    let next_status = payload.status.trim().to_owned();
    if trimmed_id.is_empty() {
        return Err(ApiError::NotFound);
    }

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("sterilization_cycle", &trimmed_id)]).await?;

    let current_row = tx
        .query_opt(
            r#"SELECT "id", "clinicId", "cycleNo", "status"
               FROM "SterilizationCycle"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)
               FOR UPDATE"#,
            &[
                &trimmed_id,
                &auth.session.organization_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_id: String = current_row.get(0);
    let clinic_id: String = current_row.get(1);
    let cycle_no: String = current_row.get(2);
    let current_status: String = current_row.get(3);

    validate_sterilization_transition(&current_status, &next_status)?;

    if next_status == current_status {
        let unchanged =
            fetch_sterilization_cycle_by_id(&tx, &found_id, &auth.session.organization_id).await?;
        tx.commit().await?;
        return Ok(Json(SterilizationCycleEnvelope { cycle: unchanged }));
    }

    if next_status == "RUNNING" {
        let count_row = tx
            .query_one(
                r#"SELECT COUNT(*)::bigint
                   FROM "SterilizationCycleInstrument"
                   WHERE "cycleId" = $1
                     AND "organizationId" = $2
                     AND "clinicId" = $3"#,
                &[&found_id, &auth.session.organization_id, &clinic_id],
            )
            .await?;
        let count: i64 = count_row.get(0);
        if count <= 0 {
            return Err(ApiError::BadRequest(
                "At least one instrument is required before running a sterilization cycle.",
            ));
        }
    }

    let now_p = to_utc_primitive(OffsetDateTime::now_utc());
    let set_started = next_status == "RUNNING";
    let set_completed = matches!(next_status.as_str(), "PASSED" | "FAILED");
    let set_released = next_status == "RELEASED";

    let affected = tx
        .execute(
            r#"UPDATE "SterilizationCycle"
               SET "status" = $1,
                   "startedAt" = CASE WHEN $2 THEN $3 ELSE "startedAt" END,
                   "completedAt" = CASE WHEN $4 THEN $3 ELSE "completedAt" END,
                   "releasedAt" = CASE WHEN $5 THEN $3 ELSE "releasedAt" END,
                   "updatedAt" = $3
               WHERE "id" = $6
                 AND "organizationId" = $7
                 AND "clinicId" = $8
                 AND "status" = $9"#,
            &[
                &next_status,
                &set_started,
                &now_p,
                &set_completed,
                &set_released,
                &found_id,
                &auth.session.organization_id,
                &clinic_id,
                &current_status,
            ],
        )
        .await?;

    if affected != 1 {
        return Err(ApiError::Conflict(
            "Sterilization cycle status changed concurrently. Please retry.",
        ));
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: "sterilization.cycle_status_changed",
            entity_type: "SterilizationCycle",
            entity_id: Some(&found_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "cycleNo": cycle_no,
                "clinicId": clinic_id,
                "from": current_status,
                "to": next_status,
            })),
        },
    )
    .await?;

    let updated =
        fetch_sterilization_cycle_by_id(&tx, &found_id, &auth.session.organization_id).await?;
    tx.commit().await?;

    Ok(Json(SterilizationCycleEnvelope { cycle: updated }))
}

/// GET /api/v1/sterilization/instruments
pub async fn list_sterilization_instruments(
    State(state): State<AppState>,
    auth: AuthContext,
) -> ApiResult<Json<ListSterilizationInstrumentsResponse>> {
    auth.require_action(ActionKey::SterilizationView)?;

    let db = state.pool.get().await?;
    let rows = db
        .query(
            r#"SELECT
                 si."id",
                 si."clinicId",
                 si."code",
                 si."name",
                 si."category",
                 si."status",
                 si."createdAt",
                 si."updatedAt",
                 EXISTS (
                   SELECT 1
                   FROM "SterilizationCycleInstrument" sci
                   JOIN "SterilizationCycle" sc
                     ON sc."id" = sci."cycleId"
                    AND sc."organizationId" = sci."organizationId"
                    AND sc."clinicId" = sci."clinicId"
                   WHERE sci."instrumentId" = si."id"
                     AND sci."organizationId" = si."organizationId"
                     AND sci."clinicId" = si."clinicId"
                     AND sc."status" IN ('PREPARING', 'RUNNING', 'PASSED')
                 ) AS "busy"
               FROM "SterilizationInstrument" si
               WHERE si."organizationId" = $1
                 AND si."clinicId" = ANY($2)
                 AND si."status" = 'ACTIVE'
               ORDER BY si."code" ASC, si."id" ASC"#,
            &[&auth.session.organization_id, &auth.accessible_clinic_ids],
        )
        .await?;

    let mut instruments = Vec::with_capacity(rows.len());
    for row in rows {
        let created_at = format_iso_utc(row.get::<_, PrimitiveDateTime>(6).assume_utc())?;
        let updated_at = format_iso_utc(row.get::<_, PrimitiveDateTime>(7).assume_utc())?;
        let busy: bool = row.get(8);
        instruments.push(SterilizationInstrumentRecord {
            id: row.get(0),
            clinic_id: row.get(1),
            code: row.get(2),
            name: row.get(3),
            category: row.get(4),
            status: row.get(5),
            created_at,
            updated_at,
            busy: Some(busy),
        });
    }

    Ok(Json(ListSterilizationInstrumentsResponse { instruments }))
}

/// POST /api/v1/sterilization/instruments
pub async fn create_sterilization_instrument(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateSterilizationInstrumentRequest>,
) -> ApiResult<(StatusCode, Json<SterilizationInstrumentEnvelope>)> {
    auth.require_action(ActionKey::SterilizationCreate)?;

    let code = normalize_required_text(&payload.code, 200)
        .ok_or(ApiError::BadRequest("Instrument code is required."))?;
    let name = normalize_required_text(&payload.name, 200)
        .ok_or(ApiError::BadRequest("Instrument name is required."))?;
    let category = normalize_required_text(&payload.category, 200)
        .ok_or(ApiError::BadRequest("Instrument category is required."))?;
    let clinic_id = resolve_sterilization_clinic(&auth, payload.clinic_id.as_deref())?;

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let now = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now);
    let instrument_id = generate_id("stzi_")?;

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let insert_res = tx
        .execute(
            r#"INSERT INTO "SterilizationInstrument"
                ("id", "organizationId", "clinicId", "code", "name",
                 "category", "status", "createdAt", "updatedAt")
               VALUES ($1, $2, $3, $4, $5, $6, 'ACTIVE', $7, $7)"#,
            &[
                &instrument_id,
                &auth.session.organization_id,
                &clinic_id,
                &code,
                &name,
                &category,
                &now_p,
            ],
        )
        .await;

    if let Err(err) = insert_res {
        if err.code() == Some(&SqlState::UNIQUE_VIOLATION) {
            return Err(ApiError::Conflict(
                "An instrument with this code already exists in this clinic.",
            ));
        }
        return Err(ApiError::from(err));
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: "sterilization.instrument_created",
            entity_type: "SterilizationInstrument",
            entity_id: Some(&instrument_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "code": code,
                "clinicId": clinic_id,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    let timestamp = format_iso_utc(now)?;
    Ok((
        StatusCode::CREATED,
        Json(SterilizationInstrumentEnvelope {
            instrument: SterilizationInstrumentRecord {
                id: instrument_id,
                clinic_id,
                code,
                name,
                category,
                status: "ACTIVE".to_owned(),
                created_at: timestamp.clone(),
                updated_at: timestamp,
                busy: None,
            },
        }),
    ))
}

async fn fetch_sterilization_cycle_by_id(
    tx: &Transaction<'_>,
    cycle_id: &str,
    organization_id: &str,
) -> ApiResult<SterilizationCycleRecord> {
    let row = tx
        .query_opt(
            r#"SELECT
                 "id", "clinicId", "cycleNo", "status", "method", "machineName",
                 "startedAt", "completedAt", "releasedAt", "notes", "createdAt", "updatedAt"
               FROM "SterilizationCycle"
               WHERE "id" = $1
                 AND "organizationId" = $2
               LIMIT 1"#,
            &[&cycle_id, &organization_id],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let link_rows = tx
        .query(
            r#"SELECT sci."instrumentId", si."code", si."name"
               FROM "SterilizationCycleInstrument" sci
               JOIN "SterilizationInstrument" si
                 ON si."id" = sci."instrumentId"
                AND si."organizationId" = sci."organizationId"
                AND si."clinicId" = sci."clinicId"
               WHERE sci."cycleId" = $1
                 AND sci."organizationId" = $2
               ORDER BY si."code" ASC, si."id" ASC"#,
            &[&cycle_id, &organization_id],
        )
        .await?;

    let instruments = link_rows
        .into_iter()
        .map(|link| SterilizationCycleInstrumentLink {
            instrument_id: link.get(0),
            instrument: SterilizationCycleInstrumentInfo {
                code: link.get(1),
                name: link.get(2),
            },
        })
        .collect();

    map_sterilization_cycle_row(&row, instruments)
}

fn map_sterilization_cycle_row(
    row: &tokio_postgres::Row,
    instruments: Vec<SterilizationCycleInstrumentLink>,
) -> ApiResult<SterilizationCycleRecord> {
    let started_at = row
        .get::<_, Option<PrimitiveDateTime>>(6)
        .map(|dt| format_iso_utc(dt.assume_utc()))
        .transpose()?;
    let completed_at = row
        .get::<_, Option<PrimitiveDateTime>>(7)
        .map(|dt| format_iso_utc(dt.assume_utc()))
        .transpose()?;
    let released_at = row
        .get::<_, Option<PrimitiveDateTime>>(8)
        .map(|dt| format_iso_utc(dt.assume_utc()))
        .transpose()?;
    let created_at = format_iso_utc(row.get::<_, PrimitiveDateTime>(10).assume_utc())?;
    let updated_at = format_iso_utc(row.get::<_, PrimitiveDateTime>(11).assume_utc())?;

    Ok(SterilizationCycleRecord {
        id: row.get(0),
        clinic_id: row.get(1),
        cycle_no: row.get(2),
        status: row.get(3),
        method: row.get(4),
        machine_name: row.get(5),
        started_at,
        completed_at,
        released_at,
        notes: row.get(9),
        created_at,
        updated_at,
        instruments,
    })
}

fn resolve_sterilization_clinic(
    auth: &AuthContext,
    requested_clinic_id: Option<&str>,
) -> ApiResult<String> {
    let requested = normalize_optional_str(requested_clinic_id);
    let candidate = requested
        .or_else(|| auth.session.active_clinic_id.clone())
        .or_else(|| {
            if auth.accessible_clinic_ids.len() == 1 {
                auth.accessible_clinic_ids.first().cloned()
            } else {
                None
            }
        })
        .ok_or(ApiError::BadRequest(
            "A clinic must be selected for sterilization operations.",
        ))?;

    if !auth
        .accessible_clinic_ids
        .iter()
        .any(|allowed| allowed == &candidate)
    {
        return Err(ApiError::Forbidden);
    }

    Ok(candidate)
}

// ============================================================================
// Pure Domain Logic — VietQR EMVCo & Status State Machines
// ============================================================================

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

pub fn validate_lab_transition(from: &str, to: &str) -> ApiResult<()> {
    if !LAB_STATUSES.contains(&from) || !LAB_STATUSES.contains(&to) {
        return Err(ApiError::BadRequest("Invalid lab case status."));
    }
    if from == to {
        return Ok(());
    }
    let allowed = matches!(
        (from, to),
        ("DRAFT", "SENT" | "CANCELLED")
            | ("SENT", "IN_PROGRESS" | "CANCELLED")
            | ("IN_PROGRESS", "READY" | "CANCELLED")
            | ("READY", "DELIVERED" | "CANCELLED")
    );
    if !allowed {
        return Err(ApiError::BadRequest("Invalid lab case status transition."));
    }
    Ok(())
}

pub fn validate_sterilization_transition(from: &str, to: &str) -> ApiResult<()> {
    if !STERILIZATION_STATUSES.contains(&from) || !STERILIZATION_STATUSES.contains(&to) {
        return Err(ApiError::BadRequest("Invalid sterilization cycle status."));
    }
    if from == to {
        return Ok(());
    }
    let allowed = matches!(
        (from, to),
        ("PREPARING", "RUNNING")
            | ("RUNNING", "PASSED" | "FAILED")
            | ("PASSED", "RELEASED")
    );
    if !allowed {
        return Err(ApiError::BadRequest(
            "Invalid sterilization cycle status transition.",
        ));
    }
    Ok(())
}

// ============================================================================
// Node-Compatible Integration Credential Vault (HKDF-SHA256 + AES-256-GCM)
// ============================================================================

#[derive(Debug, Clone, Copy)]
pub struct VaultScope<'a> {
    pub organization_id: &'a str,
    pub connection_id: &'a str,
    pub provider: &'a str,
}

fn derive_vault_key(auth_secret: &str) -> ApiResult<Zeroizing<[u8; 32]>> {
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

    let plaintext = aes256_gcm_decrypt(key, &nonce, &aad, &ct_vec, &tag)
        .ok_or(ApiError::ServiceUnavailable)?;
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

// ============================================================================
// Pure Safe Rust AES-256-GCM (FIPS 197 + NIST SP 800-38D, 96-bit Nonce)
// ============================================================================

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

// ============================================================================
// Shared DB & Formatting Helpers
// ============================================================================

struct ScopedPatient {
    id: String,
    clinic_id: String,
}

async fn find_accessible_patient_in_clinics(
    tx: &Transaction<'_>,
    auth: &AuthContext,
    patient_id: &str,
) -> ApiResult<Option<ScopedPatient>> {
    let org_id = &auth.session.organization_id;
    let user_id = &auth.session.user_id;

    let row = if auth.session.role == AppRole::Patient {
        tx.query_opt(
            r#"SELECT "id", "clinicId"
               FROM "Patient"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)
                 AND "portalUserId" = $4"#,
            &[&patient_id, org_id, &auth.accessible_clinic_ids, user_id],
        )
        .await?
    } else {
        tx.query_opt(
            r#"SELECT "id", "clinicId"
               FROM "Patient"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)"#,
            &[&patient_id, org_id, &auth.accessible_clinic_ids],
        )
        .await?
    };

    Ok(row.map(|r| ScopedPatient {
        id: r.get(0),
        clinic_id: r.get(1),
    }))
}

fn generate_dated_code(prefix: &str, now: OffsetDateTime) -> ApiResult<String> {
    let mut bytes = [0u8; 4];
    getrandom::fill(&mut bytes).map_err(|err| ApiError::from_internal("dated_code_random", err))?;
    let suffix = hex::encode_upper(bytes);
    let date = now.date();
    let month: u8 = date.month().into();
    Ok(format!(
        "{prefix}-{:04}{month:02}{:02}-{suffix}",
        date.year(),
        date.day()
    ))
}

fn normalize_optional_str(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn normalize_optional_bounded(value: Option<&str>, max_chars: usize) -> Option<String> {
    let trimmed = value?.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.chars().take(max_chars).collect())
}

fn normalize_required_text(value: &str, max_chars: usize) -> Option<String> {
    let normalized: String = value.trim().chars().take(max_chars).collect();
    if normalized.is_empty() {
        None
    } else {
        Some(normalized)
    }
}

fn escape_like_pattern(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' | '%' | '_' => {
                out.push('\\');
                out.push(ch);
            }
            other => out.push(other),
        }
    }
    out
}

fn parse_optional_timestamp_vietnam(raw: &str) -> Option<OffsetDateTime> {
    if let Ok(dt) = OffsetDateTime::parse(raw, &Rfc3339) {
        return Some(dt);
    }
    let parts: Vec<&str> = raw.split('-').collect();
    if parts.len() != 3 {
        return None;
    }
    let year: i32 = parts[0].parse().ok()?;
    let month_u8: u8 = parts[1].parse().ok()?;
    let day: u8 = parts[2].parse().ok()?;
    let month = Month::try_from(month_u8).ok()?;
    let date = Date::from_calendar_date(year, month, day).ok()?;
    Some(
        date.with_time(time!(00:00:00))
            .assume_offset(offset!(+07:00)),
    )
}

fn database_actor_id(user_id: &str) -> Option<&str> {
    let trimmed = user_id.trim();
    if trimmed.is_empty() || trimmed.starts_with("demo-") {
        None
    } else {
        Some(trimmed)
    }
}

fn format_iso_utc(dt: OffsetDateTime) -> ApiResult<String> {
    dt.to_offset(UtcOffset::UTC)
        .format(&Rfc3339)
        .map_err(|err| ApiError::from_internal("iso_utc_format", err))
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

    #[test]
    fn lab_status_transitions_enforce_state_machine() {
        assert!(validate_lab_transition("DRAFT", "SENT").is_ok());
        assert!(validate_lab_transition("DRAFT", "DRAFT").is_ok());
        assert!(validate_lab_transition("SENT", "IN_PROGRESS").is_ok());
        assert!(validate_lab_transition("IN_PROGRESS", "READY").is_ok());
        assert!(validate_lab_transition("READY", "DELIVERED").is_ok());
        assert!(validate_lab_transition("READY", "CANCELLED").is_ok());

        assert!(validate_lab_transition("DRAFT", "DELIVERED").is_err());
        assert!(validate_lab_transition("DELIVERED", "CANCELLED").is_err());
        assert!(validate_lab_transition("CANCELLED", "SENT").is_err());
        assert!(validate_lab_transition("DRAFT", "UNKNOWN").is_err());
    }

    #[test]
    fn sterilization_status_transitions_enforce_state_machine() {
        assert!(validate_sterilization_transition("PREPARING", "RUNNING").is_ok());
        assert!(validate_sterilization_transition("RUNNING", "PASSED").is_ok());
        assert!(validate_sterilization_transition("RUNNING", "FAILED").is_ok());
        assert!(validate_sterilization_transition("PASSED", "RELEASED").is_ok());
        assert!(validate_sterilization_transition("PASSED", "PASSED").is_ok());

        assert!(validate_sterilization_transition("PREPARING", "PASSED").is_err());
        assert!(validate_sterilization_transition("FAILED", "RUNNING").is_err());
        assert!(validate_sterilization_transition("RELEASED", "FAILED").is_err());
        assert!(validate_sterilization_transition("RUNNING", "BOGUS").is_err());
    }
}
