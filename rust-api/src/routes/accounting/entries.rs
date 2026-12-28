use super::categories::ensure_accounting_categories;
use crate::AppState;
use crate::dates::optional_day;
use crate::db::{AuditLogEntry, database_actor_id, generate_id, to_utc_primitive, write_audit_log};
use crate::error::{ApiError, ApiResult};
use crate::input::{MAX_ID_LEN, MAX_TEXT_LEN, optional_text, required_text};
use crate::money::{MoneyInput, cents_to_f64, parse_money_cents};
use crate::permissions::{AppRole, ViewKey, has_any_role};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use crate::uploads::{StoredFile, Submission, ensure_uploads_allowed, storage_root};
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::OffsetDateTime;
use tokio_postgres::IsolationLevel;

const MAX_ATTACHMENT_BYTES: usize = 15 * 1024 * 1024;

pub(super) const MUTABLE_ACCOUNTING_ROLES: &[AppRole] =
    &[AppRole::Owner, AppRole::AreaManager, AppRole::ClinicManager];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateAccountingEntryRequest {
    pub clinic_id: Option<String>,
    pub category_id: String,
    pub kind: String,
    pub amount: MoneyInput,
    pub occurred_at: String,
    pub vendor: Option<String>,
    pub description: String,
    pub payment_method: Option<String>,
    pub reference: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateAccountingEntryResponse {
    pub ok: bool,
    pub id: String,
    pub category_id: String,
    pub kind: &'static str,
    pub amount: f64,
}

pub async fn create_accounting_entry(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    submission: Submission<CreateAccountingEntryRequest>,
) -> ApiResult<(StatusCode, Json<CreateAccountingEntryResponse>)> {
    auth.require_view(ViewKey::Accounting)?;
    if !has_any_role(auth.session.role_context(), MUTABLE_ACCOUNTING_ROLES) {
        return Err(ApiError::Forbidden);
    }
    let Submission {
        data: payload,
        mut files,
    } = submission;
    if files.len() > 1 {
        return Err(ApiError::BadRequest("Attach one picture to an entry."));
    }
    let attachment = files.pop();
    if let Some(ref file) = attachment {
        file.require_image(MAX_ATTACHMENT_BYTES)?;
    }

    let clinic_id = optional_text(
        payload.clinic_id.as_deref(),
        MAX_ID_LEN,
        "Clinic ID is too long.",
    )?;
    if let Some(ref cid) = clinic_id
        && !auth.accessible_clinic_ids.iter().any(|id| id == cid)
    {
        return Err(ApiError::Forbidden);
    }

    let category_id = required_text(&payload.category_id, MAX_ID_LEN, "Category ID is required.")?;
    let kind = parse_accounting_kind(&payload.kind)?;
    let amount_cents = parse_money_cents(&payload.amount)?;
    if amount_cents <= 0 {
        return Err(ApiError::BadRequest(
            "Accounting entry amount must be positive.",
        ));
    }
    let occurred_at_utc = optional_day(Some(&payload.occurred_at), "Invalid occurred date.")?
        .ok_or(ApiError::BadRequest("Invalid occurred date."))?;
    let description = required_text(
        &payload.description,
        MAX_TEXT_LEN,
        "Description is required.",
    )?;
    let vendor = optional_text(
        payload.vendor.as_deref(),
        MAX_TEXT_LEN,
        "Vendor is too long.",
    )?;
    let payment_method = optional_text(
        payload.payment_method.as_deref(),
        MAX_ID_LEN,
        "Payment method is too long.",
    )?;
    let reference = optional_text(
        payload.reference.as_deref(),
        MAX_TEXT_LEN,
        "Reference is too long.",
    )?;

    let org_id = &auth.session.organization_id;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());
    let occurred_at = to_utc_primitive(occurred_at_utc);

    let mut db = state.pool.get().await?;
    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::ReadCommitted)
        .start()
        .await?;

    ensure_accounting_categories(&tx, org_id, now).await?;

    let category = tx
        .query_opt(
            r#"SELECT "id", "kind"
               FROM "AccountingCategory"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "active" = true"#,
            &[&category_id, org_id],
        )
        .await?
        .ok_or(ApiError::BadRequest(
            "Selected accounting category was not found.",
        ))?;

    let category_kind: String = category.get(1);
    if category_kind != kind {
        return Err(ApiError::BadRequest(
            "Entry kind does not match the selected accounting category.",
        ));
    }

    let entry_id = generate_id("acc_")?;
    let actor_id = database_actor_id(&auth.session.user_id);
    let mut stored = match attachment {
        Some(file) => {
            ensure_uploads_allowed(&tx, &auth).await?;
            let root = storage_root(&state)?;
            Some(StoredFile::write(&root, "accounting-attachments", org_id, &entry_id, file).await?)
        }
        None => None,
    };
    let attachment_size = stored.as_ref().map(|file| file.size_bytes);

    tx.execute(
        r#"INSERT INTO "AccountingEntry" (
               "id", "organizationId", "clinicId", "categoryId", "kind", "amount",
               "occurredAt", "vendor", "description", "paymentMethod", "reference",
               "sourceType", "locked", "createdById", "createdAt", "updatedAt",
               "attachmentFileName", "attachmentMimeType", "attachmentSizeBytes",
               "attachmentStorageProvider", "attachmentStorageKey"
           )
           VALUES (
               $1, $2, $3, $4, $5, $6::bigint / 100.0,
               $7, $8, $9, $10, $11,
               'manual', false, $12, $13, $13,
               $14, $15, $16, $17, $18
           )"#,
        &[
            &entry_id,
            org_id,
            &clinic_id,
            &category_id,
            &kind,
            &amount_cents,
            &occurred_at,
            &vendor,
            &description,
            &payment_method,
            &reference,
            &actor_id,
            &now,
            &stored.as_ref().map(|file| &file.file_name),
            &stored.as_ref().map(|file| &file.mime_type),
            &attachment_size,
            &stored.as_ref().map(|_| "local"),
            &stored.as_ref().map(|file| &file.storage_key),
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "accounting.entry_created",
            entity_type: "AccountingEntry",
            entity_id: Some(&entry_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "clinicId": clinic_id,
                "categoryId": category_id,
                "kind": kind,
                "amount": cents_to_f64(amount_cents),
                "attachmentSizeBytes": attachment_size,
                "hasAttachment": attachment_size.is_some(),
            })),
        },
    )
    .await?;

    if let Some(ref mut file) = stored {
        file.keep();
    }
    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(CreateAccountingEntryResponse {
            ok: true,
            id: entry_id,
            category_id,
            kind,
            amount: cents_to_f64(amount_cents),
        }),
    ))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoidAccountingEntryRequest {
    pub entry_id: String,
    pub reason: String,
}

/// Strikes out an entry that was typed wrong. The row stays, with who did it and why.
pub async fn void_accounting_entry(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<VoidAccountingEntryRequest>,
) -> ApiResult<Json<VoidAccountingEntryResponse>> {
    auth.require_view(ViewKey::Accounting)?;
    if !has_any_role(auth.session.role_context(), MUTABLE_ACCOUNTING_ROLES) {
        return Err(ApiError::Forbidden);
    }
    let entry_id = required_text(&payload.entry_id, MAX_ID_LEN, "Entry ID is required.")?;
    let reason = required_text(&payload.reason, MAX_TEXT_LEN, "A reason is required.")?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());
    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    let row = tx
        .query_opt(
            r#"UPDATE "AccountingEntry"
               SET "voidedAt" = $1, "voidedById" = $2, "voidReason" = $3, "updatedAt" = $1
               WHERE "id" = $4
                 AND "organizationId" = $5
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($6))
                 AND "sourceType" = 'manual'
                 AND "voidedAt" IS NULL
               RETURNING "kind", round("amount" * 100)::bigint"#,
            &[
                &now,
                &actor_id,
                &reason,
                &entry_id,
                org_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?
        .ok_or(ApiError::NotFound)?;
    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "accounting.entry_voided",
            entity_type: "AccountingEntry",
            entity_id: Some(&entry_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "kind": row.get::<_, String>(0),
                "amount": cents_to_f64(row.get(1)),
                "reason": reason,
            })),
        },
    )
    .await?;
    tx.commit().await?;
    Ok(Json(VoidAccountingEntryResponse {
        ok: true,
        id: entry_id,
    }))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoidAccountingEntryResponse {
    pub ok: bool,
    pub id: String,
}

fn parse_accounting_kind(raw: &str) -> ApiResult<&'static str> {
    match raw.trim().to_ascii_uppercase().as_str() {
        "INCOME" => Ok("INCOME"),
        "EXPENSE" => Ok("EXPENSE"),
        "TRANSFER" => Ok("TRANSFER"),
        _ => Err(ApiError::BadRequest("Invalid accounting kind.")),
    }
}
