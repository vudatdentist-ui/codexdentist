use crate::AppState;
use crate::db::{
    AuditLogEntry, generate_id, lock_resources_ordered, to_utc_primitive, write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::permissions::{ActionKey, ViewKey};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use time::macros::{offset, time};
use time::{Date, Duration, Month, OffsetDateTime, PrimitiveDateTime};
use tokio_postgres::{IsolationLevel, Transaction};

const MAX_ID_LEN: usize = 128;
const MAX_TEXT_LEN: usize = 500;
const MAX_NOTE_LEN: usize = 1000;
const MAX_REF_LEN: usize = 150;
const MAX_MONEY_CENTS: i64 = 999_999_999_999; // DECIMAL(12,2) max: 9,999,999,999.99

const RECEIPT_METHODS: &[&str] = &["cash", "card", "bank_transfer", "credit_balance"];
const EXTERNAL_PAYMENT_METHODS: &[&str] = &["cash", "card", "bank_transfer"];

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum MoneyInput {
    Int(i64),
    Float(f64),
    Text(String),
}

// ============================================================================
// Request & Response DTOs (11 Billing Actions)
// ============================================================================

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateInvoiceRequest {
    pub patient_id: String,
    pub amount: MoneyInput,
    pub due_date: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateInvoiceResponse {
    pub ok: bool,
    pub invoice_id: String,
    pub invoice_no: String,
    pub patient_id: String,
    pub amount: f64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordPaymentRequest {
    pub invoice_no: String,
    pub amount: MoneyInput,
    pub method: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordPaymentResponse {
    pub ok: bool,
    pub receipt_id: String,
    pub receipt_no: String,
    pub patient_id: String,
    pub invoice_no: String,
    pub allocated_amount: f64,
    pub unallocated_amount: f64,
    pub status: &'static str,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordServiceCollectionRequest {
    pub treatment_service_id: String,
    pub amount: Option<MoneyInput>,
    pub method: Option<String>,
    pub reference: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordServiceCollectionResponse {
    pub ok: bool,
    pub receipt_id: String,
    pub receipt_no: String,
    pub patient_id: String,
    pub created_invoice: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invoice_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invoice_no: Option<String>,
    pub allocated_amount: f64,
    pub unallocated_amount: f64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordPatientReceiptRequest {
    pub patient_id: String,
    pub amount: MoneyInput,
    pub method: Option<String>,
    pub reference: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordPatientReceiptResponse {
    pub ok: bool,
    pub receipt_id: String,
    pub receipt_no: String,
    pub patient_id: String,
    pub amount: f64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueServiceInvoiceRequest {
    pub treatment_service_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueServiceInvoiceResponse {
    pub ok: bool,
    pub invoice_id: String,
    pub invoice_no: String,
    pub patient_id: String,
    pub amount: f64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoidInvoiceRequest {
    pub invoice_no: String,
    pub reason: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoidInvoiceResponse {
    pub ok: bool,
    pub invoice_no: String,
    pub patient_id: String,
    pub payment_reversed: f64,
    pub direct_receipt_amount_released: f64,
    pub service_allocations_released: usize,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdjustInvoiceAmountRequest {
    pub invoice_no: String,
    pub amount: MoneyInput,
    pub reason: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdjustInvoiceAmountResponse {
    pub ok: bool,
    pub invoice_no: String,
    pub patient_id: String,
    pub previous_amount: f64,
    pub amount: f64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordInvoiceRefundRequest {
    pub invoice_no: String,
    pub amount: MoneyInput,
    pub method: Option<String>,
    pub reference: Option<String>,
    pub idempotency_key: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordInvoiceRefundResponse {
    pub ok: bool,
    pub invoice_no: String,
    pub patient_id: String,
    pub refund_amount: f64,
    pub idempotent_replay: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatePaymentPlanReminderRequest {
    pub patient_id: String,
    pub amount: MoneyInput,
    pub scheduled_at: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatePaymentPlanReminderResponse {
    pub ok: bool,
    pub notification_id: String,
    pub patient_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatePaymentPlanRequest {
    pub patient_id: String,
    pub amount: MoneyInput,
    pub installment_count: i32,
    pub interval_days: Option<i32>,
    pub first_due_at: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatePaymentPlanResponse {
    pub ok: bool,
    pub payment_plan_id: String,
    pub plan_no: String,
    pub patient_id: String,
    pub installment_count: i32,
    pub total_amount: f64,
}

// ============================================================================
// 1. createInvoiceAction
// ============================================================================

pub async fn create_invoice(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateInvoiceRequest>,
) -> ApiResult<(StatusCode, Json<CreateInvoiceResponse>)> {
    auth.require_view(ViewKey::Billing)?;
    auth.require_action(ActionKey::BillingInvoiceCreate)?;

    let patient_id = require_non_empty(&payload.patient_id, MAX_ID_LEN, "Patient ID is required.")?;
    let amount_cents = parse_money_cents(&payload.amount)?;
    if amount_cents <= 0 {
        return Err(ApiError::BadRequest("Invoice amount must be positive."));
    }

    let now_utc = OffsetDateTime::now_utc();
    let due_date_utc =
        parse_end_of_date_vietnam(payload.due_date.as_deref(), || now_utc + Duration::days(7))?;

    let org_id = &auth.session.organization_id;
    let accessible_clinics = &auth.accessible_clinic_ids;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(now_utc);
    let due_date = to_utc_primitive(due_date_utc);

    let mut db = state.pool.get().await?;
    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::Serializable)
        .start()
        .await?;

    lock_resources_ordered(&tx, &[("patient", patient_id.as_str())]).await?;

    let patient = tx
        .query_opt(
            r#"SELECT "id", "clinicId"
               FROM "Patient"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)
               FOR SHARE"#,
            &[&patient_id, org_id, accessible_clinics],
        )
        .await?
        .ok_or(ApiError::NotFound)?;
    let clinic_id: String = patient.get(1);

    let invoice_no = next_document_no(&tx, org_id, "INV", now).await?;
    let invoice_id = generate_id("inv_")?;
    let item_id = generate_id("invi_")?;

    tx.execute(
        r#"INSERT INTO "Invoice" (
               "id", "organizationId", "clinicId", "patientId", "invoiceNo",
               "status", "amount", "paidAmount", "dueDate", "createdAt", "updatedAt"
           )
           VALUES ($1, $2, $3, $4, $5, 'OPEN'::"InvoiceStatus", $6::bigint / 100.0, 0, $7, $8, $8)"#,
        &[
            &invoice_id,
            org_id,
            &clinic_id,
            &patient_id,
            &invoice_no,
            &amount_cents,
            &due_date,
            &now,
        ],
    )
    .await?;

    tx.execute(
        r#"INSERT INTO "InvoiceItem" (
               "id", "organizationId", "clinicId", "patientId", "invoiceId",
               "treatmentServiceId", "description", "quantity", "unitPrice", "amount",
               "createdAt", "updatedAt"
           )
           VALUES ($1, $2, $3, $4, $5, NULL, 'Manual patient invoice', 1, $6::bigint / 100.0, $6::bigint / 100.0, $7, $7)"#,
        &[
            &item_id,
            org_id,
            &clinic_id,
            &patient_id,
            &invoice_id,
            &amount_cents,
            &now,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: database_actor_id(&auth.session.user_id),
            action: "invoice.created",
            entity_type: "Invoice",
            entity_id: Some(&invoice_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "invoiceNo": invoice_no,
                "patientId": patient_id,
                "amount": cents_to_f64(amount_cents),
                "source": "manual",
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(CreateInvoiceResponse {
            ok: true,
            invoice_id,
            invoice_no,
            patient_id,
            amount: cents_to_f64(amount_cents),
        }),
    ))
}

// ============================================================================
// 2. recordPaymentAction
// ============================================================================

pub async fn record_payment(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<RecordPaymentRequest>,
) -> ApiResult<Json<RecordPaymentResponse>> {
    auth.require_view(ViewKey::Billing)?;
    auth.require_action(ActionKey::BillingPaymentRecord)?;

    let invoice_no = require_non_empty(
        &payload.invoice_no,
        MAX_ID_LEN,
        "Invoice number is required.",
    )?;
    let amount_cents = parse_money_cents(&payload.amount)?;
    if amount_cents <= 0 {
        return Err(ApiError::BadRequest("Payment amount must be positive."));
    }
    let method = parse_external_payment_method(payload.method.as_deref())?;

    let org_id = &auth.session.organization_id;
    let accessible_clinics = &auth.accessible_clinic_ids;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::Serializable)
        .start()
        .await?;

    // Lightweight lookup to discover lock keys, then re-read under deterministic advisory locks.
    let lookup = tx
        .query_opt(
            r#"SELECT i."id", i."patientId"
               FROM "Invoice" i
               JOIN "Patient" p ON p."id" = i."patientId"
               WHERE i."invoiceNo" = $1
                 AND i."organizationId" = $2
                 AND i."clinicId" = ANY($3)
                 AND p."organizationId" = $2"#,
            &[&invoice_no, org_id, accessible_clinics],
        )
        .await?
        .ok_or(ApiError::NotFound)?;
    let invoice_id: String = lookup.get(0);
    let patient_id: String = lookup.get(1);

    lock_resources_ordered(
        &tx,
        &[
            ("patient", patient_id.as_str()),
            ("invoice", invoice_id.as_str()),
        ],
    )
    .await?;

    let inv = tx
        .query_opt(
            r#"SELECT
                i."clinicId",
                round(i."amount" * 100)::bigint,
                round(i."paidAmount" * 100)::bigint,
                i."status"::text
               FROM "Invoice" i
               JOIN "Patient" p ON p."id" = i."patientId"
               WHERE i."id" = $1
                 AND i."organizationId" = $2
                 AND i."clinicId" = ANY($3)
                 AND p."organizationId" = $2
               FOR UPDATE OF i"#,
            &[&invoice_id, org_id, accessible_clinics],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let clinic_id: String = inv.get(0);
    let inv_amount_cents: i64 = inv.get(1);
    let inv_paid_cents: i64 = inv.get(2);
    let inv_status: String = inv.get(3);

    if inv_status == "VOID" {
        return Err(ApiError::NotFound);
    }

    let invoice_balance_cents = (inv_amount_cents - inv_paid_cents).max(0);
    let allocated_cents = amount_cents.min(invoice_balance_cents);
    let unallocated_cents = (amount_cents - allocated_cents).max(0);
    let next_paid_cents = inv_paid_cents
        .checked_add(allocated_cents)
        .ok_or(ApiError::BadRequest("Payment amount overflow."))?
        .min(inv_amount_cents);
    let next_status: &'static str = if next_paid_cents >= inv_amount_cents {
        "PAID"
    } else {
        "PARTIAL"
    };

    let receipt_no = next_document_no(&tx, org_id, "RCT", now).await?;
    let receipt_id = generate_id("rct_")?;

    tx.execute(
        r#"INSERT INTO "Receipt" (
               "id", "organizationId", "clinicId", "patientId", "receiptNo",
               "amount", "allocatedAmount", "unallocatedAmount", "method", "reference", "note",
               "receivedAt", "createdAt", "updatedAt"
           )
           VALUES (
               $1, $2, $3, $4, $5,
               $6::bigint / 100.0, $7::bigint / 100.0, $8::bigint / 100.0, $9, $10, 'Invoice payment',
               $11, $11, $11
           )"#,
        &[
            &receipt_id,
            org_id,
            &clinic_id,
            &patient_id,
            &receipt_no,
            &amount_cents,
            &allocated_cents,
            &unallocated_cents,
            &method,
            &invoice_no,
            &now,
        ],
    )
    .await?;

    if allocated_cents > 0 {
        let payment_id = generate_id("pay_")?;
        tx.execute(
            r#"INSERT INTO "Payment" ("id", "invoiceId", "amount", "method", "reference", "paidAt")
               VALUES ($1, $2, $3::bigint / 100.0, $4, $5, $6)"#,
            &[
                &payment_id,
                &invoice_id,
                &allocated_cents,
                &method,
                &receipt_no,
                &now,
            ],
        )
        .await?;

        let alloc_id = generate_id("ral_")?;
        tx.execute(
            r#"INSERT INTO "ReceiptAllocation" (
                   "id", "organizationId", "clinicId", "patientId", "receiptId",
                   "invoiceId", "amount", "note", "createdAt", "updatedAt"
               )
               VALUES ($1, $2, $3, $4, $5, $6, $7::bigint / 100.0, 'Invoice payment', $8, $8)"#,
            &[
                &alloc_id,
                org_id,
                &clinic_id,
                &patient_id,
                &receipt_id,
                &invoice_id,
                &allocated_cents,
                &now,
            ],
        )
        .await?;
    }

    if unallocated_cents > 0 {
        upsert_credit_balance_increment(
            &tx,
            org_id,
            &clinic_id,
            &patient_id,
            unallocated_cents,
            now,
        )
        .await?;
    }

    tx.execute(
        r#"UPDATE "Invoice"
           SET "paidAmount" = $1::bigint / 100.0,
               "status" = $2::text::"InvoiceStatus",
               "updatedAt" = $3
           WHERE "id" = $4"#,
        &[&next_paid_cents, &next_status, &now, &invoice_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: database_actor_id(&auth.session.user_id),
            action: "invoice.receipt_recorded",
            entity_type: "Receipt",
            entity_id: Some(&receipt_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "invoiceNo": invoice_no,
                "receiptNo": receipt_no,
                "amount": cents_to_f64(amount_cents),
                "allocatedAmount": cents_to_f64(allocated_cents),
                "unallocatedAmount": cents_to_f64(unallocated_cents),
                "method": method,
                "paidAmount": cents_to_f64(next_paid_cents),
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(RecordPaymentResponse {
        ok: true,
        receipt_id,
        receipt_no,
        patient_id,
        invoice_no,
        allocated_amount: cents_to_f64(allocated_cents),
        unallocated_amount: cents_to_f64(unallocated_cents),
        status: next_status,
    }))
}

// ============================================================================
// 3 & 4. recordServiceReceiptAction / recordServiceReceiptAndInvoiceAction
// ============================================================================

pub async fn record_service_receipt(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<RecordServiceCollectionRequest>,
) -> ApiResult<Json<RecordServiceCollectionResponse>> {
    record_service_collection(state, auth, headers, payload, false).await
}

pub async fn record_service_receipt_and_invoice(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<RecordServiceCollectionRequest>,
) -> ApiResult<Json<RecordServiceCollectionResponse>> {
    record_service_collection(state, auth, headers, payload, true).await
}

async fn record_service_collection(
    state: AppState,
    auth: AuthContext,
    headers: HeaderMap,
    payload: RecordServiceCollectionRequest,
    issue_invoice: bool,
) -> ApiResult<Json<RecordServiceCollectionResponse>> {
    auth.require_view(ViewKey::Billing)?;
    if issue_invoice {
        auth.require_action(ActionKey::BillingInvoiceIssue)?;
    } else {
        auth.require_action(ActionKey::BillingBalanceAllocate)?;
    }

    let treatment_service_id = require_non_empty(
        &payload.treatment_service_id,
        MAX_ID_LEN,
        "Treatment service ID is required.",
    )?;
    let method = parse_receipt_method(payload.method.as_deref());
    let is_credit_balance = method == "credit_balance";
    let input_amount_cents = match payload.amount {
        Some(ref money) => Some(parse_money_cents(money)?),
        None => None,
    };
    if !is_credit_balance && input_amount_cents.is_none_or(|cents| cents <= 0) {
        return Err(ApiError::BadRequest("Payment amount must be positive."));
    }
    let reference = normalize_optional(
        payload.reference.as_deref(),
        MAX_REF_LEN,
        "Reference is too long.",
    )?;

    let org_id = &auth.session.organization_id;
    let accessible_clinics = &auth.accessible_clinic_ids;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::Serializable)
        .start()
        .await?;

    let svc_lookup = tx
        .query_opt(
            r#"SELECT "id", "patientId"
               FROM "TreatmentService"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)"#,
            &[&treatment_service_id, org_id, accessible_clinics],
        )
        .await?
        .ok_or(ApiError::NotFound)?;
    let patient_id: String = svc_lookup.get(1);

    lock_resources_ordered(
        &tx,
        &[
            ("patient", patient_id.as_str()),
            ("service", treatment_service_id.as_str()),
        ],
    )
    .await?;

    let snapshot =
        load_scoped_service_snapshot(&tx, org_id, accessible_clinics, &treatment_service_id)
            .await?
            .ok_or(ApiError::NotFound)?;

    let available_credit_cents = if is_credit_balance {
        tx.query_opt(
            r#"SELECT round("amount" * 100)::bigint
               FROM "PatientCreditBalance"
               WHERE "patientId" = $1
                 AND "organizationId" = $2
               FOR UPDATE"#,
            &[&snapshot.patient_id, org_id],
        )
        .await?
        .map_or(0, |row| row.get::<_, i64>(0))
    } else {
        0
    };

    let requested_cents = if is_credit_balance && input_amount_cents.is_none_or(|c| c <= 0) {
        available_credit_cents
    } else {
        input_amount_cents.unwrap_or(0)
    };
    let available_cents = if is_credit_balance {
        available_credit_cents
    } else {
        requested_cents
    };
    let allocation_cents = requested_cents
        .min(available_cents)
        .min(snapshot.remaining_collection_cents)
        .max(0);
    let actual_receipt_cents = if is_credit_balance {
        allocation_cents
    } else {
        requested_cents
    };
    let overflow_cents = if is_credit_balance {
        0
    } else {
        (actual_receipt_cents - allocation_cents).max(0)
    };

    if is_credit_balance && allocation_cents <= 0 {
        return Err(ApiError::BadRequest(
            "No credit balance available to allocate to this service.",
        ));
    }
    if !is_credit_balance && actual_receipt_cents <= 0 {
        return Err(ApiError::BadRequest("Payment amount must be positive."));
    }

    let invoice_cents = if issue_invoice {
        allocation_cents.min(snapshot.remaining_invoice_cents)
    } else {
        0
    };
    if issue_invoice && invoice_cents <= 0 {
        return Err(ApiError::Conflict(
            "No invoiceable amount remaining for this service.",
        ));
    }

    let mut created_invoice_id: Option<String> = None;
    let mut created_invoice_no: Option<String> = None;
    let mut created_invoice_item_id: Option<String> = None;

    if invoice_cents > 0 {
        let inv_no = next_document_no(&tx, org_id, "INV", now).await?;
        let inv_id = generate_id("inv_")?;
        let item_id = generate_id("invi_")?;
        let desc = service_invoice_description(
            &snapshot.service_code,
            &snapshot.service_name,
            snapshot.target_summary.as_deref(),
            &snapshot.teeth,
        );

        tx.execute(
            r#"INSERT INTO "Invoice" (
                   "id", "organizationId", "clinicId", "patientId", "invoiceNo",
                   "status", "amount", "paidAmount", "dueDate", "createdAt", "updatedAt"
               )
               VALUES (
                   $1, $2, $3, $4, $5,
                   'PAID'::"InvoiceStatus", $6::bigint / 100.0, $6::bigint / 100.0, $7, $7, $7
               )"#,
            &[
                &inv_id,
                org_id,
                &snapshot.clinic_id,
                &snapshot.patient_id,
                &inv_no,
                &invoice_cents,
                &now,
            ],
        )
        .await?;

        tx.execute(
            r#"INSERT INTO "InvoiceItem" (
                   "id", "organizationId", "clinicId", "patientId", "invoiceId",
                   "treatmentServiceId", "description", "quantity", "unitPrice", "amount",
                   "createdAt", "updatedAt"
               )
               VALUES (
                   $1, $2, $3, $4, $5,
                   $6, $7, 1, $8::bigint / 100.0, $8::bigint / 100.0, $9, $9
               )"#,
            &[
                &item_id,
                org_id,
                &snapshot.clinic_id,
                &snapshot.patient_id,
                &inv_id,
                &snapshot.id,
                &desc,
                &invoice_cents,
                &now,
            ],
        )
        .await?;

        created_invoice_id = Some(inv_id);
        created_invoice_no = Some(inv_no);
        created_invoice_item_id = Some(item_id);
    }

    let receipt_no = next_document_no(&tx, org_id, "RCT", now).await?;
    let receipt_id = generate_id("rct_")?;
    let receipt_note = if issue_invoice {
        "Service collection with invoice"
    } else {
        "Service collection without invoice"
    };

    tx.execute(
        r#"INSERT INTO "Receipt" (
               "id", "organizationId", "clinicId", "patientId", "receiptNo",
               "amount", "allocatedAmount", "unallocatedAmount", "method", "reference", "note",
               "receivedAt", "createdAt", "updatedAt"
           )
           VALUES (
               $1, $2, $3, $4, $5,
               $6::bigint / 100.0, $7::bigint / 100.0, $8::bigint / 100.0, $9, $10, $11,
               $12, $12, $12
           )"#,
        &[
            &receipt_id,
            org_id,
            &snapshot.clinic_id,
            &snapshot.patient_id,
            &receipt_no,
            &actual_receipt_cents,
            &allocation_cents,
            &overflow_cents,
            &method,
            &reference,
            &receipt_note,
            &now,
        ],
    )
    .await?;

    if allocation_cents > 0 {
        let alloc_id = generate_id("ral_")?;
        let alloc_note = if created_invoice_id.is_some() {
            "Collected and invoiced"
        } else {
            "Collected for service"
        };
        tx.execute(
            r#"INSERT INTO "ReceiptAllocation" (
                   "id", "organizationId", "clinicId", "patientId", "receiptId",
                   "invoiceId", "invoiceItemId", "treatmentServiceId", "amount", "note",
                   "createdAt", "updatedAt"
               )
               VALUES (
                   $1, $2, $3, $4, $5,
                   $6, $7, $8, $9::bigint / 100.0, $10, $11, $11
               )"#,
            &[
                &alloc_id,
                org_id,
                &snapshot.clinic_id,
                &snapshot.patient_id,
                &receipt_id,
                &created_invoice_id,
                &created_invoice_item_id,
                &snapshot.id,
                &allocation_cents,
                &alloc_note,
                &now,
            ],
        )
        .await?;
    }

    if let Some(ref inv_id) = created_invoice_id
        && invoice_cents > 0
    {
        let payment_id = generate_id("pay_")?;
        tx.execute(
            r#"INSERT INTO "Payment" ("id", "invoiceId", "amount", "method", "reference", "paidAt")
               VALUES ($1, $2, $3::bigint / 100.0, $4, $5, $6)"#,
            &[
                &payment_id,
                inv_id,
                &invoice_cents,
                &method,
                &receipt_no,
                &now,
            ],
        )
        .await?;
    }

    if is_credit_balance && allocation_cents > 0 {
        let updated = tx
            .execute(
                r#"UPDATE "PatientCreditBalance"
                   SET "amount" = "amount" - $1::bigint / 100.0,
                       "updatedAt" = $2
                   WHERE "patientId" = $3
                     AND "organizationId" = $4
                     AND round("amount" * 100)::bigint >= $1"#,
                &[&allocation_cents, &now, &snapshot.patient_id, org_id],
            )
            .await?;
        if updated != 1 {
            return Err(ApiError::Conflict(
                "Insufficient patient credit balance for allocation.",
            ));
        }
    }

    if overflow_cents > 0 {
        upsert_credit_balance_increment(
            &tx,
            org_id,
            &snapshot.clinic_id,
            &snapshot.patient_id,
            overflow_cents,
            now,
        )
        .await?;
    }

    let audit_action = if created_invoice_id.is_some() {
        "service.receipt_recorded_and_invoice_issued"
    } else {
        "service.receipt_recorded"
    };
    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: database_actor_id(&auth.session.user_id),
            action: audit_action,
            entity_type: "Receipt",
            entity_id: Some(&receipt_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "receiptNo": receipt_no,
                "invoiceNo": created_invoice_no,
                "treatmentServiceId": snapshot.id,
                "serviceCode": snapshot.service_code,
                "method": method,
                "amount": cents_to_f64(requested_cents),
                "allocatedAmount": cents_to_f64(allocation_cents),
                "unallocatedAmount": cents_to_f64(overflow_cents),
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(RecordServiceCollectionResponse {
        ok: true,
        receipt_id,
        receipt_no,
        patient_id: snapshot.patient_id,
        created_invoice: created_invoice_id.is_some(),
        invoice_id: created_invoice_id,
        invoice_no: created_invoice_no,
        allocated_amount: cents_to_f64(allocation_cents),
        unallocated_amount: cents_to_f64(overflow_cents),
    }))
}

// ============================================================================
// 5. recordPatientReceiptAction
// ============================================================================

pub async fn record_patient_receipt(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<RecordPatientReceiptRequest>,
) -> ApiResult<(StatusCode, Json<RecordPatientReceiptResponse>)> {
    auth.require_view(ViewKey::Billing)?;
    auth.require_action(ActionKey::BillingReceiptRecord)?;

    let patient_id = require_non_empty(&payload.patient_id, MAX_ID_LEN, "Patient ID is required.")?;
    let amount_cents = parse_money_cents(&payload.amount)?;
    if amount_cents <= 0 {
        return Err(ApiError::BadRequest("Receipt amount must be positive."));
    }
    let method = match payload.method.as_deref().map(str::trim) {
        Some("card") => "card",
        Some("bank_transfer") => "bank_transfer",
        _ => "cash",
    };
    let reference = normalize_optional(
        payload.reference.as_deref(),
        MAX_REF_LEN,
        "Reference is too long.",
    )?;
    let note = normalize_optional(payload.note.as_deref(), MAX_TEXT_LEN, "Note is too long.")?;

    let org_id = &auth.session.organization_id;
    let accessible_clinics = &auth.accessible_clinic_ids;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::Serializable)
        .start()
        .await?;

    lock_resources_ordered(&tx, &[("patient", patient_id.as_str())]).await?;

    let patient = tx
        .query_opt(
            r#"SELECT "id", "clinicId"
               FROM "Patient"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)
               FOR SHARE"#,
            &[&patient_id, org_id, accessible_clinics],
        )
        .await?
        .ok_or(ApiError::NotFound)?;
    let clinic_id: String = patient.get(1);

    let receipt_no = next_document_no(&tx, org_id, "RCT", now).await?;
    let receipt_id = generate_id("rct_")?;
    let final_note = note.as_deref().unwrap_or("Patient receipt to balance");

    tx.execute(
        r#"INSERT INTO "Receipt" (
               "id", "organizationId", "clinicId", "patientId", "receiptNo",
               "amount", "allocatedAmount", "unallocatedAmount", "method", "reference", "note",
               "receivedAt", "createdAt", "updatedAt"
           )
           VALUES (
               $1, $2, $3, $4, $5,
               $6::bigint / 100.0, 0, $6::bigint / 100.0, $7, $8, $9,
               $10, $10, $10
           )"#,
        &[
            &receipt_id,
            org_id,
            &clinic_id,
            &patient_id,
            &receipt_no,
            &amount_cents,
            &method,
            &reference,
            &final_note,
            &now,
        ],
    )
    .await?;

    upsert_credit_balance_increment(&tx, org_id, &clinic_id, &patient_id, amount_cents, now)
        .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: database_actor_id(&auth.session.user_id),
            action: "patient.receipt_recorded_to_balance",
            entity_type: "Receipt",
            entity_id: Some(&receipt_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "patientId": patient_id,
                "receiptNo": receipt_no,
                "amount": cents_to_f64(amount_cents),
                "method": method,
                "reference": reference,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(RecordPatientReceiptResponse {
            ok: true,
            receipt_id,
            receipt_no,
            patient_id,
            amount: cents_to_f64(amount_cents),
        }),
    ))
}

// ============================================================================
// 6. issueServiceInvoiceAction
// ============================================================================

pub async fn issue_service_invoice(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<IssueServiceInvoiceRequest>,
) -> ApiResult<(StatusCode, Json<IssueServiceInvoiceResponse>)> {
    auth.require_view(ViewKey::Billing)?;
    auth.require_action(ActionKey::BillingInvoiceIssue)?;

    let treatment_service_id = require_non_empty(
        &payload.treatment_service_id,
        MAX_ID_LEN,
        "Treatment service ID is required.",
    )?;

    let org_id = &auth.session.organization_id;
    let accessible_clinics = &auth.accessible_clinic_ids;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::Serializable)
        .start()
        .await?;

    let svc_lookup = tx
        .query_opt(
            r#"SELECT "id", "patientId"
               FROM "TreatmentService"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)"#,
            &[&treatment_service_id, org_id, accessible_clinics],
        )
        .await?
        .ok_or(ApiError::NotFound)?;
    let patient_id: String = svc_lookup.get(1);

    lock_resources_ordered(
        &tx,
        &[
            ("patient", patient_id.as_str()),
            ("service", treatment_service_id.as_str()),
        ],
    )
    .await?;

    let snapshot =
        load_scoped_service_snapshot(&tx, org_id, accessible_clinics, &treatment_service_id)
            .await?
            .ok_or(ApiError::NotFound)?;

    let invoice_cents = snapshot
        .uninvoiced_allocated_cents
        .min(snapshot.remaining_invoice_cents);
    if invoice_cents <= 0 {
        return Err(ApiError::Conflict(
            "No invoiceable collected amount remaining for this service.",
        ));
    }

    let invoice_no = next_document_no(&tx, org_id, "INV", now).await?;
    let invoice_id = generate_id("inv_")?;
    let item_id = generate_id("invi_")?;
    let payment_id = generate_id("pay_")?;
    let desc = service_invoice_description(
        &snapshot.service_code,
        &snapshot.service_name,
        snapshot.target_summary.as_deref(),
        &snapshot.teeth,
    );

    tx.execute(
        r#"INSERT INTO "Invoice" (
               "id", "organizationId", "clinicId", "patientId", "invoiceNo",
               "status", "amount", "paidAmount", "dueDate", "createdAt", "updatedAt"
           )
           VALUES (
               $1, $2, $3, $4, $5,
               'PAID'::"InvoiceStatus", $6::bigint / 100.0, $6::bigint / 100.0, $7, $7, $7
           )"#,
        &[
            &invoice_id,
            org_id,
            &snapshot.clinic_id,
            &snapshot.patient_id,
            &invoice_no,
            &invoice_cents,
            &now,
        ],
    )
    .await?;

    tx.execute(
        r#"INSERT INTO "InvoiceItem" (
               "id", "organizationId", "clinicId", "patientId", "invoiceId",
               "treatmentServiceId", "description", "quantity", "unitPrice", "amount",
               "createdAt", "updatedAt"
           )
           VALUES (
               $1, $2, $3, $4, $5,
               $6, $7, 1, $8::bigint / 100.0, $8::bigint / 100.0, $9, $9
           )"#,
        &[
            &item_id,
            org_id,
            &snapshot.clinic_id,
            &snapshot.patient_id,
            &invoice_id,
            &snapshot.id,
            &desc,
            &invoice_cents,
            &now,
        ],
    )
    .await?;

    if !snapshot.unlinked_allocation_ids.is_empty() {
        tx.execute(
            r#"UPDATE "ReceiptAllocation"
               SET "invoiceId" = $1,
                   "invoiceItemId" = $2,
                   "updatedAt" = $3
               WHERE "id" = ANY($4)
                 AND "organizationId" = $5
                 AND "invoiceId" IS NULL"#,
            &[
                &invoice_id,
                &item_id,
                &now,
                &snapshot.unlinked_allocation_ids,
                org_id,
            ],
        )
        .await?;
    }

    tx.execute(
        r#"INSERT INTO "Payment" ("id", "invoiceId", "amount", "method", "reference", "paidAt")
           VALUES ($1, $2, $3::bigint / 100.0, 'service_receipt', $4, $5)"#,
        &[
            &payment_id,
            &invoice_id,
            &invoice_cents,
            &snapshot.service_code,
            &now,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: database_actor_id(&auth.session.user_id),
            action: "service.invoice_issued",
            entity_type: "Invoice",
            entity_id: Some(&invoice_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "invoiceNo": invoice_no,
                "treatmentServiceId": snapshot.id,
                "serviceCode": snapshot.service_code,
                "amount": cents_to_f64(invoice_cents),
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(IssueServiceInvoiceResponse {
            ok: true,
            invoice_id,
            invoice_no,
            patient_id: snapshot.patient_id,
            amount: cents_to_f64(invoice_cents),
        }),
    ))
}

// ============================================================================
// 7. voidInvoiceAction
// ============================================================================

pub async fn void_invoice(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<VoidInvoiceRequest>,
) -> ApiResult<Json<VoidInvoiceResponse>> {
    auth.require_view(ViewKey::Billing)?;
    auth.require_action(ActionKey::BillingInvoiceVoid)?;

    let invoice_no = require_non_empty(
        &payload.invoice_no,
        MAX_ID_LEN,
        "Invoice number is required.",
    )?;
    let reason = normalize_optional(
        payload.reason.as_deref(),
        MAX_TEXT_LEN,
        "Reason is too long.",
    )?;

    let org_id = &auth.session.organization_id;
    let accessible_clinics = &auth.accessible_clinic_ids;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::Serializable)
        .start()
        .await?;

    let lookup = tx
        .query_opt(
            r#"SELECT i."id", i."patientId"
               FROM "Invoice" i
               JOIN "Patient" p ON p."id" = i."patientId"
               WHERE i."invoiceNo" = $1
                 AND i."organizationId" = $2
                 AND i."clinicId" = ANY($3)
                 AND p."organizationId" = $2"#,
            &[&invoice_no, org_id, accessible_clinics],
        )
        .await?
        .ok_or(ApiError::NotFound)?;
    let invoice_id: String = lookup.get(0);
    let patient_id: String = lookup.get(1);

    let linked_receipt_rows = tx
        .query(
            r#"SELECT DISTINCT "receiptId"
               FROM "ReceiptAllocation"
               WHERE "invoiceId" = $1
               ORDER BY "receiptId" ASC"#,
            &[&invoice_id],
        )
        .await?;
    let linked_receipt_ids: Vec<String> = linked_receipt_rows.iter().map(|r| r.get(0)).collect();

    let mut lock_keys: Vec<(&str, &str)> = Vec::with_capacity(2 + linked_receipt_ids.len());
    lock_keys.push(("patient", patient_id.as_str()));
    lock_keys.push(("invoice", invoice_id.as_str()));
    for receipt_id in &linked_receipt_ids {
        lock_keys.push(("receipt", receipt_id.as_str()));
    }
    lock_resources_ordered(&tx, &lock_keys).await?;

    let inv_row = tx
        .query_opt(
            r#"SELECT i."clinicId", i."status"::text, round(i."paidAmount" * 100)::bigint
               FROM "Invoice" i
               JOIN "Patient" p ON p."id" = i."patientId"
               WHERE i."id" = $1
                 AND i."organizationId" = $2
                 AND i."clinicId" = ANY($3)
                 AND p."organizationId" = $2
               FOR UPDATE OF i"#,
            &[&invoice_id, org_id, accessible_clinics],
        )
        .await?
        .ok_or(ApiError::NotFound)?;
    let clinic_id: String = inv_row.get(0);
    let inv_status: String = inv_row.get(1);
    let inv_paid_cents: i64 = inv_row.get(2);

    let payment_rows = tx
        .query(
            r#"SELECT round("amount" * 100)::bigint, "method"
               FROM "Payment"
               WHERE "invoiceId" = $1"#,
            &[&invoice_id],
        )
        .await?;
    let mut payment_net_cents: i64 = 0;
    let mut has_refund_payment = false;
    for row in &payment_rows {
        let amt: i64 = row.get(0);
        let method: String = row.get(1);
        payment_net_cents = payment_net_cents
            .checked_add(amt)
            .ok_or(ApiError::Conflict("Invoice payment ledger overflow."))?;
        if method.starts_with("refund:") {
            has_refund_payment = true;
        }
    }

    let alloc_rows = tx
        .query(
            r#"SELECT "id", "receiptId", "treatmentServiceId", round("amount" * 100)::bigint
               FROM "ReceiptAllocation"
               WHERE "invoiceId" = $1
               FOR UPDATE"#,
            &[&invoice_id],
        )
        .await?;

    let mut service_allocation_ids: Vec<String> = Vec::new();
    let mut direct_allocations: Vec<(String, String, i64)> = Vec::new();
    let mut allocations_total_cents: i64 = 0;
    let mut direct_released_cents: i64 = 0;
    let mut direct_by_receipt: BTreeMap<String, i64> = BTreeMap::new();

    for row in &alloc_rows {
        let alloc_id: String = row.get(0);
        let receipt_id: String = row.get(1);
        let service_id: Option<String> = row.get(2);
        let amt_cents: i64 = row.get(3);
        allocations_total_cents = allocations_total_cents
            .checked_add(amt_cents)
            .ok_or(ApiError::Conflict("Invoice allocation ledger overflow."))?;
        if service_id.is_some() {
            service_allocation_ids.push(alloc_id);
        } else {
            direct_released_cents = direct_released_cents
                .checked_add(amt_cents)
                .ok_or(ApiError::Conflict("Direct release ledger overflow."))?;
            let entry = direct_by_receipt.entry(receipt_id.clone()).or_insert(0);
            *entry = entry
                .checked_add(amt_cents)
                .ok_or(ApiError::Conflict("Receipt release ledger overflow."))?;
            direct_allocations.push((alloc_id, receipt_id, amt_cents));
        }
    }

    if inv_status == "VOID" {
        if payment_net_cents != 0 || inv_paid_cents != 0 || !alloc_rows.is_empty() {
            return Err(ApiError::Conflict("Invoice ledger is unreconciled."));
        }
        return Ok(Json(VoidInvoiceResponse {
            ok: true,
            invoice_no,
            patient_id,
            payment_reversed: 0.0,
            direct_receipt_amount_released: 0.0,
            service_allocations_released: 0,
        }));
    }

    if has_refund_payment {
        return Err(ApiError::Conflict(
            "Cannot void an invoice that already has refund entries.",
        ));
    }
    if payment_net_cents != inv_paid_cents || payment_net_cents != allocations_total_cents {
        return Err(ApiError::Conflict("Invoice ledger is unreconciled."));
    }

    let direct_receipt_ids: Vec<String> = direct_by_receipt.keys().cloned().collect();
    let commission_basis_snapshots =
        retain_commission_bases_on_void(&tx, org_id, &direct_receipt_ids).await?;

    let mut void_reversal_payment_id: Option<String> = None;
    if payment_net_cents > 0 {
        let rev_id = generate_id("pay_")?;
        let neg_cents = payment_net_cents
            .checked_neg()
            .ok_or(ApiError::Conflict("Reversal amount overflow."))?;
        tx.execute(
            r#"INSERT INTO "Payment" ("id", "invoiceId", "amount", "method", "reference", "paidAt")
               VALUES ($1, $2, $3::bigint / 100.0, 'void_reversal', $4, $5)"#,
            &[&rev_id, &invoice_id, &neg_cents, &invoice_no, &now],
        )
        .await?;
        void_reversal_payment_id = Some(rev_id);
    }

    tx.execute(
        r#"UPDATE "Invoice"
           SET "status" = 'VOID'::"InvoiceStatus",
               "paidAmount" = 0,
               "updatedAt" = $1
           WHERE "id" = $2"#,
        &[&now, &invoice_id],
    )
    .await?;

    if !service_allocation_ids.is_empty() {
        tx.execute(
            r#"UPDATE "ReceiptAllocation"
               SET "invoiceId" = NULL,
                   "invoiceItemId" = NULL,
                   "updatedAt" = $1
               WHERE "id" = ANY($2)"#,
            &[&now, &service_allocation_ids],
        )
        .await?;
    }

    for (receipt_id, release_cents) in &direct_by_receipt {
        let updated = tx
            .execute(
                r#"UPDATE "Receipt"
                   SET "allocatedAmount" = "allocatedAmount" - $1::bigint / 100.0,
                       "unallocatedAmount" = "unallocatedAmount" + $1::bigint / 100.0,
                       "updatedAt" = $2
                   WHERE "id" = $3
                     AND "organizationId" = $4
                     AND round("allocatedAmount" * 100)::bigint >= $1"#,
                &[release_cents, &now, receipt_id, org_id],
            )
            .await?;
        if updated != 1 {
            return Err(ApiError::Conflict("Receipt ledger is unreconciled."));
        }
    }

    if !direct_allocations.is_empty() {
        let direct_alloc_ids: Vec<String> = direct_allocations
            .iter()
            .map(|(id, _, _)| id.clone())
            .collect();
        tx.execute(
            r#"DELETE FROM "ReceiptAllocation" WHERE "id" = ANY($1)"#,
            &[&direct_alloc_ids],
        )
        .await?;
    }

    if direct_released_cents > 0 {
        upsert_credit_balance_increment(
            &tx,
            org_id,
            &clinic_id,
            &patient_id,
            direct_released_cents,
            now,
        )
        .await?;
    }

    let direct_receipt_releases: Vec<Value> = direct_by_receipt
        .iter()
        .map(|(receipt_id, amt_cents)| {
            json!({
                "receiptId": receipt_id,
                "amount": cents_to_f64(*amt_cents),
            })
        })
        .collect();

    let snapshot_json: Vec<Value> = commission_basis_snapshots
        .iter()
        .map(|snap| {
            json!({
                "accrualId": snap.accrual_id,
                "receiptId": snap.receipt_id,
                "grossBase": cents_to_f64(snap.gross_base_cents),
            })
        })
        .collect();

    let mut metadata = json!({
        "invoiceNo": invoice_no,
        "serviceAllocationsReleased": service_allocation_ids.len(),
        "directReceiptAmountReleased": cents_to_f64(direct_released_cents),
        "paymentReversed": cents_to_f64(payment_net_cents),
        "invoiceVoidLedgerVersion": 1,
        "commissionBasisLedgerVersion": 1,
        "commissionBasisSnapshots": snapshot_json,
        "voidReversalPaymentId": void_reversal_payment_id,
        "directReceiptReleases": direct_receipt_releases,
    });
    if let (Some(r), Some(obj)) = (reason, metadata.as_object_mut()) {
        obj.insert("reason".to_owned(), Value::String(r));
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: database_actor_id(&auth.session.user_id),
            action: "invoice.voided",
            entity_type: "Invoice",
            entity_id: Some(&invoice_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(metadata),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(VoidInvoiceResponse {
        ok: true,
        invoice_no,
        patient_id,
        payment_reversed: cents_to_f64(payment_net_cents),
        direct_receipt_amount_released: cents_to_f64(direct_released_cents),
        service_allocations_released: service_allocation_ids.len(),
    }))
}

// ============================================================================
// 8. adjustInvoiceAmountAction
// ============================================================================

pub async fn adjust_invoice_amount(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<AdjustInvoiceAmountRequest>,
) -> ApiResult<Json<AdjustInvoiceAmountResponse>> {
    auth.require_view(ViewKey::Billing)?;
    auth.require_action(ActionKey::BillingInvoiceVoid)?;

    let invoice_no = require_non_empty(
        &payload.invoice_no,
        MAX_ID_LEN,
        "Invoice number is required.",
    )?;
    let amount_cents = parse_money_cents(&payload.amount)?;
    if amount_cents <= 0 {
        return Err(ApiError::BadRequest("Invoice amount must be positive."));
    }
    let reason = normalize_optional(
        payload.reason.as_deref(),
        MAX_TEXT_LEN,
        "Reason is too long.",
    )?;

    let org_id = &auth.session.organization_id;
    let accessible_clinics = &auth.accessible_clinic_ids;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::Serializable)
        .start()
        .await?;

    let lookup = tx
        .query_opt(
            r#"SELECT i."id", i."patientId"
               FROM "Invoice" i
               JOIN "Patient" p ON p."id" = i."patientId"
               WHERE i."invoiceNo" = $1
                 AND i."organizationId" = $2
                 AND i."clinicId" = ANY($3)
                 AND p."organizationId" = $2"#,
            &[&invoice_no, org_id, accessible_clinics],
        )
        .await?
        .ok_or(ApiError::NotFound)?;
    let invoice_id: String = lookup.get(0);
    let patient_id: String = lookup.get(1);

    lock_resources_ordered(
        &tx,
        &[
            ("patient", patient_id.as_str()),
            ("invoice", invoice_id.as_str()),
        ],
    )
    .await?;

    let inv_row = tx
        .query_opt(
            r#"SELECT
                round(i."amount" * 100)::bigint,
                round(i."paidAmount" * 100)::bigint,
                i."status"::text
               FROM "Invoice" i
               JOIN "Patient" p ON p."id" = i."patientId"
               WHERE i."id" = $1
                 AND i."organizationId" = $2
                 AND i."clinicId" = ANY($3)
                 AND p."organizationId" = $2
               FOR UPDATE OF i"#,
            &[&invoice_id, org_id, accessible_clinics],
        )
        .await?
        .ok_or(ApiError::NotFound)?;
    let previous_amount_cents: i64 = inv_row.get(0);
    let paid_amount_cents: i64 = inv_row.get(1);
    let inv_status: String = inv_row.get(2);

    if inv_status == "VOID" {
        return Err(ApiError::NotFound);
    }

    let items = tx
        .query(
            r#"SELECT "id", round("quantity" * 100)::bigint
               FROM "InvoiceItem"
               WHERE "invoiceId" = $1
               ORDER BY "createdAt" ASC
               FOR UPDATE"#,
            &[&invoice_id],
        )
        .await?;
    let has_payments_or_allocs: bool = tx
        .query_one(
            r#"SELECT
                EXISTS(SELECT 1 FROM "Payment" WHERE "invoiceId" = $1)
                OR EXISTS(SELECT 1 FROM "ReceiptAllocation" WHERE "invoiceId" = $1)"#,
            &[&invoice_id],
        )
        .await?
        .get(0);

    let first_item = items.first();
    let single_unit_item =
        items.len() == 1 && first_item.is_some_and(|row| row.get::<_, i64>(1) == 100);

    if !single_unit_item || paid_amount_cents != 0 || has_payments_or_allocs {
        return Err(ApiError::Conflict(
            "Invoice amount cannot be adjusted after payments or allocations exist.",
        ));
    }

    let Some(item_row) = first_item else {
        return Err(ApiError::Conflict(
            "Invoice amount cannot be adjusted without a single line item.",
        ));
    };
    let item_id: String = item_row.get(0);

    tx.execute(
        r#"UPDATE "Invoice"
           SET "amount" = $1::bigint / 100.0,
               "paidAmount" = 0,
               "status" = 'OPEN'::"InvoiceStatus",
               "updatedAt" = $2
           WHERE "id" = $3"#,
        &[&amount_cents, &now, &invoice_id],
    )
    .await?;

    tx.execute(
        r#"UPDATE "InvoiceItem"
           SET "unitPrice" = $1::bigint / 100.0,
               "amount" = $1::bigint / 100.0,
               "updatedAt" = $2
           WHERE "id" = $3"#,
        &[&amount_cents, &now, &item_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: database_actor_id(&auth.session.user_id),
            action: "invoice.amount_adjusted",
            entity_type: "Invoice",
            entity_id: Some(&invoice_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "invoiceNo": invoice_no,
                "previousAmount": cents_to_f64(previous_amount_cents),
                "amount": cents_to_f64(amount_cents),
                "reason": reason,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(AdjustInvoiceAmountResponse {
        ok: true,
        invoice_no,
        patient_id,
        previous_amount: cents_to_f64(previous_amount_cents),
        amount: cents_to_f64(amount_cents),
    }))
}

// ============================================================================
// 9. recordInvoiceRefundAction (OWNER | AREA_MANAGER | BILLING ONLY)
// ============================================================================

pub async fn record_invoice_refund(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<RecordInvoiceRefundRequest>,
) -> ApiResult<Json<RecordInvoiceRefundResponse>> {
    auth.require_view(ViewKey::Billing)?;
    auth.require_action(ActionKey::BillingPaymentRefund)?;

    let invoice_no = require_non_empty(
        &payload.invoice_no,
        MAX_ID_LEN,
        "Invoice number is required.",
    )?;
    let requested_cents = parse_money_cents(&payload.amount)?;
    if requested_cents <= 0 {
        return Err(ApiError::BadRequest("Refund amount must be positive."));
    }
    let method = parse_external_payment_method(payload.method.as_deref())?;
    let reference = normalize_optional(
        payload.reference.as_deref(),
        MAX_REF_LEN,
        "Reference is too long.",
    )?;
    let idempotency_key = payload
        .idempotency_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let Some(idempotency_key) = idempotency_key else {
        return Err(ApiError::BadRequest("Refund idempotency key is required."));
    };
    if idempotency_key.chars().count() > 128 {
        return Err(ApiError::BadRequest(
            "Refund idempotency key exceeds maximum length.",
        ));
    }

    let org_id = &auth.session.organization_id;
    let accessible_clinics = &auth.accessible_clinic_ids;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::Serializable)
        .start()
        .await?;

    let lookup = tx
        .query_opt(
            r#"SELECT i."id", i."patientId"
               FROM "Invoice" i
               JOIN "Patient" p ON p."id" = i."patientId"
               WHERE i."invoiceNo" = $1
                 AND i."organizationId" = $2
                 AND i."clinicId" = ANY($3)
                 AND p."organizationId" = $2"#,
            &[&invoice_no, org_id, accessible_clinics],
        )
        .await?
        .ok_or(ApiError::NotFound)?;
    let invoice_id: String = lookup.get(0);
    let patient_id: String = lookup.get(1);

    let linked_receipt_rows = tx
        .query(
            r#"SELECT DISTINCT "receiptId"
               FROM "ReceiptAllocation"
               WHERE "invoiceId" = $1
               ORDER BY "receiptId" ASC"#,
            &[&invoice_id],
        )
        .await?;
    let linked_receipt_ids: Vec<String> = linked_receipt_rows.iter().map(|r| r.get(0)).collect();

    let mut lock_keys: Vec<(&str, &str)> = Vec::with_capacity(2 + linked_receipt_ids.len());
    lock_keys.push(("patient", patient_id.as_str()));
    lock_keys.push(("invoice", invoice_id.as_str()));
    for receipt_id in &linked_receipt_ids {
        lock_keys.push(("receipt", receipt_id.as_str()));
    }
    lock_resources_ordered(&tx, &lock_keys).await?;

    let inv_row = tx
        .query_opt(
            r#"SELECT
                i."clinicId",
                round(i."amount" * 100)::bigint,
                round(i."paidAmount" * 100)::bigint,
                i."status"::text
               FROM "Invoice" i
               JOIN "Patient" p ON p."id" = i."patientId"
               WHERE i."id" = $1
                 AND i."organizationId" = $2
                 AND i."clinicId" = ANY($3)
                 AND p."organizationId" = $2
               FOR UPDATE OF i"#,
            &[&invoice_id, org_id, accessible_clinics],
        )
        .await?
        .ok_or(ApiError::NotFound)?;
    let clinic_id: String = inv_row.get(0);
    let inv_amount_cents: i64 = inv_row.get(1);
    let inv_paid_cents: i64 = inv_row.get(2);
    let inv_status: String = inv_row.get(3);

    if inv_status == "VOID" {
        return Err(ApiError::NotFound);
    }

    let payment_net_cents: i64 = tx
        .query_one(
            r#"SELECT COALESCE(round(SUM("amount") * 100), 0)::bigint
               FROM "Payment"
               WHERE "invoiceId" = $1"#,
            &[&invoice_id],
        )
        .await?
        .get(0);
    if payment_net_cents != inv_paid_cents {
        return Err(ApiError::Conflict("Invoice ledger is unreconciled."));
    }

    if let Some(replay_row) = tx
        .query_opt(
            r#"SELECT "metadata"
               FROM "AuditLog"
               WHERE "organizationId" = $1
                 AND "entityType" = 'Invoice'
                 AND "entityId" = $2
                 AND "action" = 'invoice.refund_recorded'
                 AND "metadata"->>'idempotencyKey' = $3
               LIMIT 1"#,
            &[org_id, &invoice_id, &idempotency_key],
        )
        .await?
    {
        let metadata: Option<Value> = replay_row.get(0);
        let obj = metadata
            .as_ref()
            .and_then(Value::as_object)
            .ok_or(ApiError::Conflict("Refund idempotency conflict."))?;
        let prev_method = obj.get("method").and_then(Value::as_str);
        let prev_requested = obj
            .get("requestedAmount")
            .and_then(json_value_to_cents)
            .ok_or(ApiError::Conflict("Refund idempotency conflict."))?;
        if prev_method != Some(method) || prev_requested != requested_cents {
            return Err(ApiError::Conflict(
                "Refund idempotency key was already used with different parameters.",
            ));
        }
        let prev_amount_cents = obj
            .get("amount")
            .and_then(json_value_to_cents)
            .ok_or(ApiError::Conflict("Refund idempotency conflict."))?;
        return Ok(Json(RecordInvoiceRefundResponse {
            ok: true,
            invoice_no,
            patient_id,
            refund_amount: cents_to_f64(prev_amount_cents),
            idempotent_replay: true,
        }));
    }

    let refund_cents = requested_cents.min(inv_paid_cents);
    if refund_cents <= 0 {
        return Err(ApiError::BadRequest(
            "No refundable paid balance remaining on this invoice.",
        ));
    }

    let next_paid_cents = (inv_paid_cents - refund_cents).max(0);
    let next_status: &'static str = if next_paid_cents >= inv_amount_cents {
        "PAID"
    } else if next_paid_cents > 0 {
        "PARTIAL"
    } else {
        "OPEN"
    };

    let attribution = attribute_invoice_refund(
        &tx,
        org_id,
        &clinic_id,
        &patient_id,
        &invoice_id,
        refund_cents,
        inv_paid_cents,
        now,
    )
    .await?;

    let payment_id = generate_id("pay_")?;
    let neg_refund_cents = refund_cents
        .checked_neg()
        .ok_or(ApiError::Conflict("Refund amount overflow."))?;
    let refund_method = format!("refund:{method}");

    tx.execute(
        r#"INSERT INTO "Payment" ("id", "invoiceId", "amount", "method", "reference", "paidAt")
           VALUES ($1, $2, $3::bigint / 100.0, $4, $5, $6)"#,
        &[
            &payment_id,
            &invoice_id,
            &neg_refund_cents,
            &refund_method,
            &reference,
            &now,
        ],
    )
    .await?;

    tx.execute(
        r#"UPDATE "Invoice"
           SET "paidAmount" = $1::bigint / 100.0,
               "status" = $2::text::"InvoiceStatus",
               "updatedAt" = $3
           WHERE "id" = $4"#,
        &[&next_paid_cents, &next_status, &now, &invoice_id],
    )
    .await?;

    let refund_shares_json: Vec<Value> = attribution
        .refund_shares
        .iter()
        .map(|s| {
            json!({
                "receiptId": s.receipt_id,
                "amount": cents_to_f64(s.amount_cents),
            })
        })
        .collect();
    let gross_bases_json: Vec<Value> = attribution
        .receipt_gross_bases
        .iter()
        .map(|b| {
            json!({
                "receiptId": b.receipt_id,
                "amount": cents_to_f64(b.amount_cents),
            })
        })
        .collect();

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: database_actor_id(&auth.session.user_id),
            action: "invoice.refund_recorded",
            entity_type: "Invoice",
            entity_id: Some(&invoice_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "invoiceNo": invoice_no,
                "amount": cents_to_f64(refund_cents),
                "method": method,
                "reference": reference,
                "refundLedgerVersion": 1,
                "paymentId": payment_id,
                "refundShares": refund_shares_json,
                "receiptGrossBases": gross_bases_json,
                "requestedAmount": cents_to_f64(requested_cents),
                "idempotencyKey": idempotency_key,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(RecordInvoiceRefundResponse {
        ok: true,
        invoice_no,
        patient_id,
        refund_amount: cents_to_f64(refund_cents),
        idempotent_replay: false,
    }))
}

// ============================================================================
// 10. createPaymentPlanReminderAction
// ============================================================================

pub async fn create_payment_plan_reminder(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreatePaymentPlanReminderRequest>,
) -> ApiResult<(StatusCode, Json<CreatePaymentPlanReminderResponse>)> {
    auth.require_view(ViewKey::Billing)?;
    auth.require_action(ActionKey::BillingInvoiceCreate)?;

    let patient_id = require_non_empty(&payload.patient_id, MAX_ID_LEN, "Patient ID is required.")?;
    let amount_cents = parse_money_cents(&payload.amount)?;
    if amount_cents <= 0 {
        return Err(ApiError::BadRequest("Reminder amount must be positive."));
    }
    let now_utc = OffsetDateTime::now_utc();
    let scheduled_at_utc = parse_end_of_date_vietnam(payload.scheduled_at.as_deref(), || now_utc)?;
    let note = normalize_optional(payload.note.as_deref(), MAX_NOTE_LEN, "Note is too long.")?;

    let org_id = &auth.session.organization_id;
    let accessible_clinics = &auth.accessible_clinic_ids;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(now_utc);
    let scheduled_at = to_utc_primitive(scheduled_at_utc);

    let mut db = state.pool.get().await?;
    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::ReadCommitted)
        .start()
        .await?;

    lock_resources_ordered(&tx, &[("patient", patient_id.as_str())]).await?;

    let patient = tx
        .query_opt(
            r#"SELECT "clinicId", "fullName", "phone", "email"
               FROM "Patient"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)
               FOR SHARE"#,
            &[&patient_id, org_id, accessible_clinics],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let clinic_id: String = patient.get(0);
    let full_name: String = patient.get(1);
    let phone: Option<String> = patient.get(2);
    let email: Option<String> = patient.get(3);
    let recipient = phone.or(email).unwrap_or_else(|| full_name.clone());

    let subject = "Nhắc thanh toán".to_owned();
    let default_body = format!(
        "Xin chào {}, khoản cần thanh toán {} đến hạn vào {}.",
        full_name,
        format_vnd_notification(amount_cents),
        format_vietnam_short_date(scheduled_at_utc)
    );
    let body = note.clone().unwrap_or(default_body);
    let notification_id = generate_id("ntf_")?;
    let metadata = json!({
        "amount": cents_to_f64(amount_cents),
        "note": note,
    });

    tx.execute(
        r#"INSERT INTO "Notification" (
               "id", "organizationId", "clinicId", "patientId", "channel", "status",
               "templateKey", "recipient", "subject", "body", "scheduledAt", "metadata",
               "createdAt", "updatedAt"
           )
           VALUES (
               $1, $2, $3, $4, 'IN_APP'::"NotificationChannel", 'SCHEDULED'::"NotificationStatus",
               'PAYMENT_REMINDER', $5, $6, $7, $8, $9, $10, $10
           )"#,
        &[
            &notification_id,
            org_id,
            &clinic_id,
            &patient_id,
            &recipient,
            &subject,
            &body,
            &scheduled_at,
            &metadata,
            &now,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: database_actor_id(&auth.session.user_id),
            action: "billing.payment_plan_reminder_created",
            entity_type: "Notification",
            entity_id: Some(&notification_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "patientId": patient_id,
                "amount": cents_to_f64(amount_cents),
                "scheduledAt": format_iso_utc(scheduled_at_utc),
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(CreatePaymentPlanReminderResponse {
            ok: true,
            notification_id,
            patient_id,
        }),
    ))
}

// ============================================================================
// 11. createPaymentPlanAction
// ============================================================================

pub async fn create_payment_plan(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreatePaymentPlanRequest>,
) -> ApiResult<(StatusCode, Json<CreatePaymentPlanResponse>)> {
    auth.require_view(ViewKey::Billing)?;
    auth.require_action(ActionKey::BillingInvoiceCreate)?;

    let patient_id = require_non_empty(&payload.patient_id, MAX_ID_LEN, "Patient ID is required.")?;
    let total_amount_cents = parse_money_cents(&payload.amount)?;
    if total_amount_cents <= 0 {
        return Err(ApiError::BadRequest(
            "Payment plan total amount must be positive.",
        ));
    }
    if !(1..=24).contains(&payload.installment_count) {
        return Err(ApiError::BadRequest(
            "Installment count must be between 1 and 24.",
        ));
    }
    let interval_days = payload.interval_days.unwrap_or(30);
    if !(1..=3650).contains(&interval_days) {
        return Err(ApiError::BadRequest(
            "Interval days must be between 1 and 3650.",
        ));
    }
    let now_utc = OffsetDateTime::now_utc();
    let first_due_utc = parse_end_of_date_vietnam(payload.first_due_at.as_deref(), || now_utc)?;
    let note = normalize_optional(payload.note.as_deref(), MAX_NOTE_LEN, "Note is too long.")?;

    let org_id = &auth.session.organization_id;
    let accessible_clinics = &auth.accessible_clinic_ids;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(now_utc);

    let mut db = state.pool.get().await?;
    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::Serializable)
        .start()
        .await?;

    lock_resources_ordered(&tx, &[("patient", patient_id.as_str())]).await?;

    let patient = tx
        .query_opt(
            r#"SELECT "clinicId", "fullName", "phone", "email"
               FROM "Patient"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)
               FOR SHARE"#,
            &[&patient_id, org_id, accessible_clinics],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let clinic_id: String = patient.get(0);
    let full_name: String = patient.get(1);
    let phone: Option<String> = patient.get(2);
    let email: Option<String> = patient.get(3);
    let recipient = phone.or(email).unwrap_or_else(|| full_name.clone());

    let plan_no = next_document_no(&tx, org_id, "PP", now).await?;
    let plan_id = generate_id("pp_")?;
    let actor_id = database_actor_id(&auth.session.user_id);

    tx.execute(
        r#"INSERT INTO "PaymentPlan" (
               "id", "organizationId", "clinicId", "patientId", "createdById",
               "planNo", "status", "totalAmount", "note", "createdAt", "updatedAt"
           )
           VALUES (
               $1, $2, $3, $4, $5,
               $6, 'ACTIVE', $7::bigint / 100.0, $8, $9, $9
           )"#,
        &[
            &plan_id,
            org_id,
            &clinic_id,
            &patient_id,
            &actor_id,
            &plan_no,
            &total_amount_cents,
            &note,
            &now,
        ],
    )
    .await?;

    let installments_cents =
        split_installments_cents(total_amount_cents, payload.installment_count);
    for (idx, inst_cents) in installments_cents.iter().enumerate() {
        let sequence = i32::try_from(idx + 1)
            .map_err(|err| ApiError::from_internal("installment_seq", err))?;
        let offset_days = i64::from(sequence - 1) * i64::from(interval_days);
        let due_utc = first_due_utc + Duration::days(offset_days);
        let due_primitive = to_utc_primitive(due_utc);

        let subject = format!("Nhắc thanh toán {sequence}/{}", payload.installment_count);
        let default_body = format!(
            "Xin chào {}, khoản cần thanh toán {} đến hạn vào {}.",
            full_name,
            format_vnd_notification(*inst_cents),
            format_vietnam_short_date(due_utc)
        );
        let body = note.clone().unwrap_or(default_body);
        let notification_id = generate_id("ntf_")?;
        let inst_id = generate_id("ppi_")?;
        let notif_meta = json!({
            "amount": cents_to_f64(*inst_cents),
            "planNo": plan_no,
            "sequence": sequence,
        });

        tx.execute(
            r#"INSERT INTO "Notification" (
                   "id", "organizationId", "clinicId", "patientId", "channel", "status",
                   "templateKey", "recipient", "subject", "body", "scheduledAt", "metadata",
                   "createdAt", "updatedAt"
               )
               VALUES (
                   $1, $2, $3, $4, 'IN_APP'::"NotificationChannel", 'SCHEDULED'::"NotificationStatus",
                   'PAYMENT_REMINDER', $5, $6, $7, $8, $9, $10, $10
               )"#,
            &[
                &notification_id,
                org_id,
                &clinic_id,
                &patient_id,
                &recipient,
                &subject,
                &body,
                &due_primitive,
                &notif_meta,
                &now,
            ],
        )
        .await?;

        tx.execute(
            r#"INSERT INTO "PaymentPlanInstallment" (
                   "id", "paymentPlanId", "sequence", "amount", "dueAt",
                   "status", "notificationId", "createdAt", "updatedAt"
               )
               VALUES (
                   $1, $2, $3, $4::bigint / 100.0, $5,
                   'SCHEDULED', $6, $7, $7
               )"#,
            &[
                &inst_id,
                &plan_id,
                &sequence,
                inst_cents,
                &due_primitive,
                &notification_id,
                &now,
            ],
        )
        .await?;
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "billing.payment_plan_created",
            entity_type: "PaymentPlan",
            entity_id: Some(&plan_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "patientId": patient_id,
                "planNo": plan_no,
                "totalAmount": cents_to_f64(total_amount_cents),
                "installmentCount": payload.installment_count,
                "intervalDays": interval_days,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(CreatePaymentPlanResponse {
            ok: true,
            payment_plan_id: plan_id,
            plan_no,
            patient_id,
            installment_count: payload.installment_count,
            total_amount: cents_to_f64(total_amount_cents),
        }),
    ))
}

// ============================================================================
// Refund Ledger, Commission Basis Retention & Treatment Service Snapshots
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq)]
struct RefundShareCents {
    receipt_id: String,
    amount_cents: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RefundAttribution {
    refund_shares: Vec<RefundShareCents>,
    receipt_gross_bases: Vec<RefundShareCents>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CommissionBasisSnapshot {
    accrual_id: String,
    receipt_id: String,
    gross_base_cents: i64,
}

#[derive(Debug, Default)]
struct RefundLedger {
    by_invoice: HashMap<String, HashMap<String, i64>>,
    by_receipt: HashMap<String, i64>,
    gross_bases: HashMap<String, i64>,
}

struct ScopedServiceSnapshot {
    id: String,
    clinic_id: String,
    patient_id: String,
    service_code: String,
    service_name: String,
    target_summary: Option<String>,
    teeth: Vec<String>,
    remaining_collection_cents: i64,
    remaining_invoice_cents: i64,
    uninvoiced_allocated_cents: i64,
    unlinked_allocation_ids: Vec<String>,
}

async fn load_scoped_service_snapshot(
    tx: &Transaction<'_>,
    org_id: &str,
    accessible_clinics: &[String],
    service_id: &str,
) -> ApiResult<Option<ScopedServiceSnapshot>> {
    let Some(row) = tx
        .query_opt(
            r#"SELECT
                "id", "clinicId", "patientId", "serviceCode", "serviceName",
                "targetSummary", COALESCE("teeth", ARRAY[]::text[]), round("finalPrice" * 100)::bigint
               FROM "TreatmentService"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)
               FOR UPDATE"#,
            &[&service_id, &org_id, &accessible_clinics],
        )
        .await?
    else {
        return Ok(None);
    };

    let final_price_cents: i64 = row.get(7);

    let alloc_rows = tx
        .query(
            r#"SELECT "id", round("amount" * 100)::bigint, "invoiceId"
               FROM "ReceiptAllocation"
               WHERE "treatmentServiceId" = $1
                 AND "organizationId" = $2"#,
            &[&service_id, &org_id],
        )
        .await?;

    let mut collected_cents: i64 = 0;
    let mut uninvoiced_allocated_cents: i64 = 0;
    let mut unlinked_allocation_ids: Vec<String> = Vec::new();
    for alloc in alloc_rows {
        let alloc_id: String = alloc.get(0);
        let amt: i64 = alloc.get(1);
        let inv_id: Option<String> = alloc.get(2);
        collected_cents = collected_cents.saturating_add(amt);
        if inv_id.is_none() {
            uninvoiced_allocated_cents = uninvoiced_allocated_cents.saturating_add(amt);
            unlinked_allocation_ids.push(alloc_id);
        }
    }

    let invoiced_cents: i64 = tx
        .query_one(
            r#"SELECT COALESCE(round(SUM(ii."amount") * 100), 0)::bigint
               FROM "InvoiceItem" ii
               JOIN "Invoice" i ON i."id" = ii."invoiceId"
               WHERE ii."treatmentServiceId" = $1
                 AND ii."organizationId" = $2
                 AND i."status" <> 'VOID'::"InvoiceStatus""#,
            &[&service_id, &org_id],
        )
        .await?
        .get(0);

    Ok(Some(ScopedServiceSnapshot {
        id: row.get(0),
        clinic_id: row.get(1),
        patient_id: row.get(2),
        service_code: row.get(3),
        service_name: row.get(4),
        target_summary: row.get(5),
        teeth: row.get(6),
        remaining_collection_cents: (final_price_cents - collected_cents).max(0),
        remaining_invoice_cents: (final_price_cents - invoiced_cents).max(0),
        uninvoiced_allocated_cents,
        unlinked_allocation_ids,
    }))
}

#[allow(clippy::too_many_arguments)]
async fn attribute_invoice_refund(
    tx: &Transaction<'_>,
    org_id: &str,
    clinic_id: &str,
    patient_id: &str,
    invoice_id: &str,
    refund_cents: i64,
    paid_amount_cents: i64,
    now: PrimitiveDateTime,
) -> ApiResult<RefundAttribution> {
    let alloc_rows = tx
        .query(
            r#"SELECT "receiptId", round("amount" * 100)::bigint, "treatmentServiceId"
               FROM "ReceiptAllocation"
               WHERE "invoiceId" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = $3
                 AND "patientId" = $4"#,
            &[&invoice_id, &org_id, &clinic_id, &patient_id],
        )
        .await?;

    let mut receipt_ids_set: HashSet<String> = HashSet::new();
    let mut capacities: BTreeMap<String, i64> = BTreeMap::new();
    for row in &alloc_rows {
        let receipt_id: String = row.get(0);
        let amt_cents: i64 = row.get(1);
        // Service-linked allocations remain in the same signed refund ledger.
        // Their treatment-service attribution is retained in the allocation
        // row and the existing receipt/commission snapshot logic below.
        receipt_ids_set.insert(receipt_id.clone());
        let entry = capacities.entry(receipt_id).or_insert(0);
        *entry = entry
            .checked_add(amt_cents)
            .ok_or(ApiError::Conflict("Refund ledger overflow."))?;
    }

    let mut receipt_ids: Vec<String> = receipt_ids_set.into_iter().collect();
    receipt_ids.sort();
    if receipt_ids.is_empty() {
        return Err(ApiError::Conflict("Refund ledger is unreconciled."));
    }

    // Touch receipt bookkeeping timestamps under lock to serialize commission snapshots.
    for receipt_id in &receipt_ids {
        let touched = tx
            .execute(
                r#"UPDATE "Receipt"
                   SET "updatedAt" = $1
                   WHERE "id" = $2
                     AND "organizationId" = $3
                     AND "clinicId" = $4
                     AND "patientId" = $5"#,
                &[&now, receipt_id, &org_id, &clinic_id, &patient_id],
            )
            .await?;
        if touched != 1 {
            return Err(ApiError::Conflict("Refund ledger is unreconciled."));
        }
    }

    let related_rows = tx
        .query(
            r#"SELECT DISTINCT "invoiceId"
               FROM "ReceiptAllocation"
               WHERE "receiptId" = ANY($1)
                 AND "organizationId" = $2
                 AND "invoiceId" IS NOT NULL"#,
            &[&receipt_ids, &org_id],
        )
        .await?;
    let related_invoice_ids: Vec<String> = related_rows.iter().map(|r| r.get(0)).collect();
    let prior = load_receipt_refund_ledger(tx, org_id, &receipt_ids, &related_invoice_ids).await?;

    if let Some(prior_inv) = prior.by_invoice.get(invoice_id) {
        for (receipt_id, refunded_cents) in prior_inv {
            let current = capacities.get(receipt_id).copied().unwrap_or(0);
            let remaining = current - *refunded_cents;
            if remaining < 0 {
                return Err(ApiError::Conflict("Refund history is unreconciled."));
            }
            capacities.insert(receipt_id.clone(), remaining);
        }
    }

    let total_capacity: i64 = capacities
        .values()
        .try_fold(0_i64, |acc, &val| acc.checked_add(val))
        .ok_or(ApiError::Conflict("Refund ledger overflow."))?;
    if total_capacity != paid_amount_cents {
        return Err(ApiError::Conflict("Refund ledger is unreconciled."));
    }

    let shares = plan_refund_shares_cents(refund_cents, &capacities)?;
    let share_receipt_ids: Vec<String> = shares.iter().map(|s| s.receipt_id.clone()).collect();

    let accrual_rows = tx
        .query(
            r#"SELECT
                "id",
                "receiptId",
                round("baseAmount" * 100)::bigint,
                round("ratePercent" * 100)::bigint,
                round("fixedAmount" * 100)::bigint,
                round("commissionAmount" * 100)::bigint,
                "status"
               FROM "SourceCommissionAccrual"
               WHERE "organizationId" = $1
                 AND "receiptId" = ANY($2)
               ORDER BY "id" ASC
               FOR UPDATE"#,
            &[&org_id, &share_receipt_ids],
        )
        .await?;

    let receipt_alloc_rows = tx
        .query(
            r#"SELECT "id", round("allocatedAmount" * 100)::bigint
               FROM "Receipt"
               WHERE "id" = ANY($1)
                 AND "organizationId" = $2"#,
            &[&receipt_ids, &org_id],
        )
        .await?;
    let mut receipt_allocated_map: HashMap<String, i64> = HashMap::new();
    for r in receipt_alloc_rows {
        receipt_allocated_map.insert(r.get(0), r.get(1));
    }

    let mut accrual_by_receipt: HashMap<String, i64> = HashMap::new();
    for row in &accrual_rows {
        let r_id: String = row.get(1);
        let base_cents: i64 = row.get(2);
        accrual_by_receipt.entry(r_id).or_insert(base_cents);
    }

    let mut receipt_gross_bases = Vec::with_capacity(shares.len());
    for share in &shares {
        let prior_refunded = prior
            .by_receipt
            .get(&share.receipt_id)
            .copied()
            .unwrap_or(0);
        let gross = if let Some(&prev_gross) = prior.gross_bases.get(&share.receipt_id) {
            prev_gross
        } else if let Some(&accrued_base) = accrual_by_receipt.get(&share.receipt_id) {
            accrued_base
                .checked_add(prior_refunded)
                .ok_or(ApiError::Conflict("Commission refund ledger overflow."))?
        } else {
            receipt_allocated_map
                .get(&share.receipt_id)
                .copied()
                .ok_or(ApiError::Conflict("Refund ledger is unreconciled."))?
        };

        let after_refund = prior_refunded
            .checked_add(share.amount_cents)
            .ok_or(ApiError::Conflict("Refund ledger overflow."))?;
        if gross < after_refund {
            return Err(ApiError::Conflict(
                "Commission basis is unreconciled with refund.",
            ));
        }

        receipt_gross_bases.push(RefundShareCents {
            receipt_id: share.receipt_id.clone(),
            amount_cents: gross,
        });
    }

    let share_map: HashMap<&str, i64> = shares
        .iter()
        .map(|s| (s.receipt_id.as_str(), s.amount_cents))
        .collect();

    for row in &accrual_rows {
        let accrual_id: String = row.get(0);
        let receipt_id: String = row.get(1);
        let base_cents: i64 = row.get(2);
        let rate_bp: i64 = row.get(3);
        let fixed_cents: i64 = row.get(4);
        let commission_cents: i64 = row.get(5);
        let status: String = row.get(6);

        if status == "PAID" {
            return Err(ApiError::Conflict(
                "Cannot refund an invoice linked to a paid source commission.",
            ));
        }

        let refunded_cents = share_map
            .get(receipt_id.as_str())
            .copied()
            .ok_or(ApiError::Conflict("Refund share missing for commission."))?;
        let next_base_cents = base_cents - refunded_cents;
        let expected_existing_comm = receipt_commission_cents(base_cents, rate_bp, fixed_cents);
        if next_base_cents < 0 || commission_cents != expected_existing_comm {
            return Err(ApiError::Conflict(
                "Commission accrual is unreconciled with refund.",
            ));
        }
        let next_commission_cents = receipt_commission_cents(next_base_cents, rate_bp, fixed_cents);

        tx.execute(
            r#"UPDATE "SourceCommissionAccrual"
               SET "baseAmount" = $1::bigint / 100.0,
                   "commissionAmount" = $2::bigint / 100.0,
                   "updatedAt" = $3
               WHERE "id" = $4"#,
            &[&next_base_cents, &next_commission_cents, &now, &accrual_id],
        )
        .await?;
    }

    Ok(RefundAttribution {
        refund_shares: shares,
        receipt_gross_bases,
    })
}

async fn retain_commission_bases_on_void(
    tx: &Transaction<'_>,
    org_id: &str,
    receipt_ids: &[String],
) -> ApiResult<Vec<CommissionBasisSnapshot>> {
    if receipt_ids.is_empty() {
        return Ok(Vec::new());
    }

    let accrual_rows = tx
        .query(
            r#"SELECT "id", "receiptId", round("baseAmount" * 100)::bigint
               FROM "SourceCommissionAccrual"
               WHERE "organizationId" = $1
                 AND "receiptId" = ANY($2)
               ORDER BY "id" ASC
               FOR UPDATE"#,
            &[&org_id, &receipt_ids],
        )
        .await?;
    if accrual_rows.is_empty() {
        return Ok(Vec::new());
    }

    let receipt_rows = tx
        .query(
            r#"SELECT "id", round("amount" * 100)::bigint, round("allocatedAmount" * 100)::bigint
               FROM "Receipt"
               WHERE "organizationId" = $1
                 AND "id" = ANY($2)"#,
            &[&org_id, &receipt_ids],
        )
        .await?;
    let mut receipt_map: HashMap<String, (i64, i64)> = HashMap::new();
    for r in receipt_rows {
        receipt_map.insert(r.get(0), (r.get(1), r.get(2)));
    }

    let alloc_rows = tx
        .query(
            r#"SELECT DISTINCT "invoiceId"
               FROM "ReceiptAllocation"
               WHERE "organizationId" = $1
                 AND "receiptId" = ANY($2)
                 AND "invoiceId" IS NOT NULL"#,
            &[&org_id, &receipt_ids],
        )
        .await?;
    let related_invoice_ids: Vec<String> = alloc_rows.iter().map(|r| r.get(0)).collect();
    let refunds = load_receipt_refund_ledger(tx, org_id, receipt_ids, &related_invoice_ids).await?;

    let accrual_ids: Vec<String> = accrual_rows.iter().map(|r| r.get(0)).collect();
    let prior_snapshots = load_commission_basis_snapshots(tx, org_id, &accrual_ids).await?;

    let mut result = Vec::with_capacity(accrual_rows.len());
    for row in accrual_rows {
        let accrual_id: String = row.get(0);
        let receipt_id: String = row.get(1);
        let base_cents: i64 = row.get(2);

        let Some(&(receipt_amount_cents, receipt_allocated_cents)) = receipt_map.get(&receipt_id)
        else {
            return Err(ApiError::Conflict(
                "Commission basis receipt missing during void.",
            ));
        };
        let prior_snap = prior_snapshots.get(&accrual_id);
        if let Some((snap_receipt_id, _)) = prior_snap
            && snap_receipt_id != &receipt_id
        {
            return Err(ApiError::Conflict(
                "Commission basis snapshot mismatch during void.",
            ));
        }
        let gross_base_cents = prior_snap
            .map(|(_, gross)| *gross)
            .or_else(|| refunds.gross_bases.get(&receipt_id).copied())
            .unwrap_or(receipt_allocated_cents);
        let refunded_cents = refunds.by_receipt.get(&receipt_id).copied().unwrap_or(0);
        if gross_base_cents > receipt_amount_cents
            || base_cents != gross_base_cents - refunded_cents
        {
            return Err(ApiError::Conflict(
                "Commission basis is unreconciled during void.",
            ));
        }

        result.push(CommissionBasisSnapshot {
            accrual_id,
            receipt_id,
            gross_base_cents,
        });
    }

    Ok(result)
}

async fn load_commission_basis_snapshots(
    tx: &Transaction<'_>,
    org_id: &str,
    accrual_ids: &[String],
) -> ApiResult<HashMap<String, (String, i64)>> {
    let mut result: HashMap<String, (String, i64)> = HashMap::new();
    if accrual_ids.is_empty() {
        return Ok(result);
    }

    let rows = tx
        .query(
            r#"SELECT "action", "entityType", "entityId", "metadata"
               FROM "AuditLog"
               WHERE "organizationId" = $1
                 AND "action" IN ('source_commission.accrued', 'invoice.voided')
                 AND EXISTS (
                     SELECT 1
                     FROM unnest($2::text[]) AS target(accrual_id)
                     WHERE "metadata"->'commissionBasisSnapshots' @> jsonb_build_array(
                         jsonb_build_object('accrualId', target.accrual_id)
                     )
                 )"#,
            &[&org_id, &accrual_ids],
        )
        .await?;

    for row in rows {
        let action: String = row.get(0);
        let entity_type: String = row.get(1);
        let entity_id: Option<String> = row.get(2);
        let metadata: Option<Value> = row.get(3);

        let obj = metadata
            .as_ref()
            .and_then(Value::as_object)
            .ok_or(ApiError::Conflict("Commission basis snapshot is invalid."))?;
        let version_ok = obj
            .get("commissionBasisLedgerVersion")
            .and_then(Value::as_i64)
            == Some(1);
        let Some(snapshots) = obj
            .get("commissionBasisSnapshots")
            .and_then(Value::as_array)
        else {
            return Err(ApiError::Conflict("Commission basis snapshot is invalid."));
        };
        if !version_ok {
            return Err(ApiError::Conflict("Commission basis snapshot is invalid."));
        }

        for item in snapshots {
            let Some(item_obj) = item.as_object() else {
                return Err(ApiError::Conflict("Commission basis snapshot is invalid."));
            };
            let Some(accrual_id) = item_obj.get("accrualId").and_then(Value::as_str) else {
                return Err(ApiError::Conflict("Commission basis snapshot is invalid."));
            };
            let Some(receipt_id) = item_obj.get("receiptId").and_then(Value::as_str) else {
                return Err(ApiError::Conflict("Commission basis snapshot is invalid."));
            };
            let Some(gross_cents) = item_obj.get("grossBase").and_then(json_value_to_cents) else {
                return Err(ApiError::Conflict("Commission basis snapshot is invalid."));
            };
            if gross_cents < 0 {
                return Err(ApiError::Conflict("Commission basis snapshot is invalid."));
            }
            if action == "source_commission.accrued"
                && (entity_type != "SourceCommissionAccrual"
                    || entity_id.as_deref() != Some(accrual_id))
            {
                return Err(ApiError::Conflict("Commission basis snapshot is invalid."));
            }
            if let Some((prev_receipt, prev_gross)) = result.get(accrual_id)
                && (prev_receipt != receipt_id || *prev_gross != gross_cents)
            {
                return Err(ApiError::Conflict("Commission basis snapshot conflict."));
            }
            result.insert(accrual_id.to_owned(), (receipt_id.to_owned(), gross_cents));
        }
    }

    Ok(result)
}

async fn load_receipt_refund_ledger(
    tx: &Transaction<'_>,
    org_id: &str,
    receipt_ids: &[String],
    related_invoice_ids: &[String],
) -> ApiResult<RefundLedger> {
    let mut invoice_id_set: HashSet<String> = related_invoice_ids.iter().cloned().collect();

    if !receipt_ids.is_empty() {
        let seed_rows = tx
            .query(
                r#"SELECT DISTINCT "entityId"
                   FROM "AuditLog"
                   WHERE "organizationId" = $1
                     AND "action" = 'invoice.refund_recorded'
                     AND "entityType" = 'Invoice'
                     AND "entityId" IS NOT NULL
                     AND EXISTS (
                         SELECT 1
                         FROM unnest($2::text[]) AS target(receipt_id)
                         WHERE "metadata"->'refundShares' @> jsonb_build_array(
                             jsonb_build_object('receiptId', target.receipt_id)
                         )
                     )"#,
                &[&org_id, &receipt_ids],
            )
            .await?;
        for row in seed_rows {
            if let Some(inv_id) = row.get::<_, Option<String>>(0) {
                invoice_id_set.insert(inv_id);
            }
        }
    }

    if invoice_id_set.is_empty() {
        return Ok(RefundLedger::default());
    }

    let invoice_ids: Vec<String> = invoice_id_set.into_iter().collect();

    let payment_rows = tx
        .query(
            r#"SELECT p."id", p."invoiceId", round(p."amount" * 100)::bigint
               FROM "Payment" p
               JOIN "Invoice" i ON i."id" = p."invoiceId"
               WHERE p."invoiceId" = ANY($1)
                 AND i."organizationId" = $2
                 AND p."amount" < 0
                 AND p."method" LIKE 'refund:%'"#,
            &[&invoice_ids, &org_id],
        )
        .await?;

    let audit_rows = tx
        .query(
            r#"SELECT "entityId", "metadata"
               FROM "AuditLog"
               WHERE "organizationId" = $1
                 AND "action" = 'invoice.refund_recorded'
                 AND "entityType" = 'Invoice'
                 AND "entityId" = ANY($2)"#,
            &[&org_id, &invoice_ids],
        )
        .await?;

    let payments: Vec<(String, String, i64)> = payment_rows
        .into_iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect();
    let audits: Vec<(Option<String>, Option<Value>)> = audit_rows
        .into_iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();

    read_refund_ledger(&payments, &audits)
}

fn read_refund_ledger(
    payments: &[(String, String, i64)],
    audits: &[(Option<String>, Option<Value>)],
) -> ApiResult<RefundLedger> {
    let mut ledger = RefundLedger::default();
    let mut seen_payment_ids: HashSet<&str> = HashSet::new();

    for (payment_id, invoice_id, amount_cents) in payments {
        if !seen_payment_ids.insert(payment_id.as_str()) {
            return Err(ApiError::Conflict("Refund history is unreconciled."));
        }

        let matches: Vec<&serde_json::Map<String, Value>> = audits
            .iter()
            .filter_map(|(entity_id, metadata)| {
                if entity_id.as_deref() != Some(invoice_id.as_str()) {
                    return None;
                }
                let obj = metadata.as_ref()?.as_object()?;
                if obj.get("paymentId").and_then(Value::as_str) == Some(payment_id.as_str()) {
                    Some(obj)
                } else {
                    None
                }
            })
            .collect();

        if matches.len() != 1 {
            return Err(ApiError::Conflict("Refund history is unreconciled."));
        }
        let Some(&meta) = matches.first() else {
            return Err(ApiError::Conflict("Refund history is unreconciled."));
        };

        let version_ok = meta.get("refundLedgerVersion").and_then(Value::as_i64) == Some(1);
        let Some(shares) = meta.get("refundShares").and_then(Value::as_array) else {
            return Err(ApiError::Conflict("Refund history is unreconciled."));
        };
        let Some(gross_bases) = meta.get("receiptGrossBases").and_then(Value::as_array) else {
            return Err(ApiError::Conflict("Refund history is unreconciled."));
        };
        if !version_ok {
            return Err(ApiError::Conflict("Refund history is unreconciled."));
        }

        let mut share_total_cents: i64 = 0;
        let mut seen_receipts: HashSet<&str> = HashSet::new();
        for share_val in shares {
            let Some(share_obj) = share_val.as_object() else {
                return Err(ApiError::Conflict("Refund history is unreconciled."));
            };
            let Some(receipt_id) = share_obj.get("receiptId").and_then(Value::as_str) else {
                return Err(ApiError::Conflict("Refund history is unreconciled."));
            };
            let Some(cents) = share_obj.get("amount").and_then(json_value_to_cents) else {
                return Err(ApiError::Conflict("Refund history is unreconciled."));
            };
            if receipt_id.is_empty() || cents <= 0 || !seen_receipts.insert(receipt_id) {
                return Err(ApiError::Conflict("Refund history is unreconciled."));
            }

            let matching_bases: Vec<i64> = gross_bases
                .iter()
                .filter_map(|base_val| {
                    let obj = base_val.as_object()?;
                    if obj.get("receiptId").and_then(Value::as_str) == Some(receipt_id) {
                        obj.get("amount").and_then(json_value_to_cents)
                    } else {
                        None
                    }
                })
                .collect();
            if matching_bases.len() != 1 {
                return Err(ApiError::Conflict("Refund history is unreconciled."));
            }
            let Some(&base_cents) = matching_bases.first() else {
                return Err(ApiError::Conflict("Refund history is unreconciled."));
            };
            if base_cents < cents {
                return Err(ApiError::Conflict("Refund history is unreconciled."));
            }
            if let Some(&prev_gross) = ledger.gross_bases.get(receipt_id)
                && prev_gross != base_cents
            {
                return Err(ApiError::Conflict("Refund history is unreconciled."));
            }
            ledger.gross_bases.insert(receipt_id.to_owned(), base_cents);

            share_total_cents = share_total_cents
                .checked_add(cents)
                .ok_or(ApiError::Conflict("Refund history overflow."))?;

            let inv_map = ledger.by_invoice.entry(invoice_id.clone()).or_default();
            let inv_entry = inv_map.entry(receipt_id.to_owned()).or_insert(0);
            *inv_entry = inv_entry
                .checked_add(cents)
                .ok_or(ApiError::Conflict("Refund history overflow."))?;

            let rct_entry = ledger.by_receipt.entry(receipt_id.to_owned()).or_insert(0);
            *rct_entry = rct_entry
                .checked_add(cents)
                .ok_or(ApiError::Conflict("Refund history overflow."))?;
        }

        let expected_cents = amount_cents
            .checked_neg()
            .ok_or(ApiError::Conflict("Refund history overflow."))?;
        if share_total_cents != expected_cents {
            return Err(ApiError::Conflict("Refund history is unreconciled."));
        }
    }

    for (receipt_id, &refunded_cents) in &ledger.by_receipt {
        let Some(&gross_cents) = ledger.gross_bases.get(receipt_id) else {
            return Err(ApiError::Conflict("Refund history is unreconciled."));
        };
        if refunded_cents > gross_cents {
            return Err(ApiError::Conflict("Refund history is unreconciled."));
        }
    }

    Ok(ledger)
}

/// Largest-remainder refund allocation in integer cents (exact conservation of every cent).
fn plan_refund_shares_cents(
    requested_cents: i64,
    capacities: &BTreeMap<String, i64>,
) -> ApiResult<Vec<RefundShareCents>> {
    let available: Vec<(&String, i64)> = capacities
        .iter()
        .filter(|(_, cap)| **cap > 0)
        .map(|(id, cap)| (id, *cap))
        .collect();
    let total: i64 = available
        .iter()
        .try_fold(0_i64, |acc, (_, cap)| acc.checked_add(*cap))
        .ok_or(ApiError::Conflict("Refund ledger overflow."))?;

    if requested_cents <= 0 || requested_cents > total {
        return Err(ApiError::Conflict("Refund ledger is unreconciled."));
    }

    let total_i128 = i128::from(total);
    let requested_i128 = i128::from(requested_cents);

    struct Row<'a> {
        receipt_id: &'a str,
        cents: i64,
        remainder: i128,
    }

    let mut rows: Vec<Row<'_>> = available
        .iter()
        .map(|(receipt_id, cap)| {
            let weighted = requested_i128 * i128::from(*cap);
            let floor = i64::try_from(weighted / total_i128).unwrap_or(0);
            Row {
                receipt_id: receipt_id.as_str(),
                cents: floor,
                remainder: weighted % total_i128,
            }
        })
        .collect();

    let allocated: i64 = rows.iter().map(|r| r.cents).sum();
    let mut remaining = requested_cents - allocated;

    let mut order: Vec<usize> = (0..rows.len()).collect();
    order.sort_by(|&a, &b| {
        rows[b]
            .remainder
            .cmp(&rows[a].remainder)
            .then_with(|| rows[a].receipt_id.cmp(rows[b].receipt_id))
    });

    for idx in order {
        if remaining <= 0 {
            break;
        }
        rows[idx].cents += 1;
        remaining -= 1;
    }

    Ok(rows
        .into_iter()
        .filter(|r| r.cents > 0)
        .map(|r| RefundShareCents {
            receipt_id: r.receipt_id.to_owned(),
            amount_cents: r.cents,
        })
        .collect())
}

/// Exact integer-cent parity with TS `receiptCommission(base, ratePercent, fixedAmount)`.
/// Rounds to nearest whole VND (multiples of 100 cents), returning 0 when `base_cents <= 0`.
pub fn receipt_commission_cents(base_cents: i64, rate_bp: i64, fixed_cents: i64) -> i64 {
    if base_cents <= 0 {
        return 0;
    }
    let scaled = i128::from(base_cents) * i128::from(rate_bp) + i128::from(fixed_cents) * 10_000;
    if scaled <= 0 {
        return 0;
    }
    let rounded_vnd = (scaled + 500_000) / 1_000_000;
    i64::try_from(rounded_vnd * 100).unwrap_or(MAX_MONEY_CENTS)
}

fn split_installments_cents(total_cents: i64, count: i32) -> Vec<i64> {
    let count_i64 = i64::from(count.max(1));
    let base_cents = if total_cents >= count_i64 * 100 {
        (total_cents / 100 / count_i64) * 100
    } else {
        total_cents / count_i64
    };
    let remainder = total_cents - base_cents * count_i64;
    let count_usize = usize::try_from(count.max(1)).unwrap_or(1);
    let mut out = vec![base_cents; count_usize];
    if let Some(last) = out.last_mut() {
        *last += remainder;
    }
    out
}

async fn next_document_no(
    tx: &Transaction<'_>,
    org_id: &str,
    doc_type: &str,
    now: PrimitiveDateTime,
) -> ApiResult<String> {
    let seq_id = generate_id("seq_")?;
    let row = tx
        .query_one(
            r#"INSERT INTO "DocumentSequence" (
                   "id", "organizationId", "clinicId", "scopeKey", "type", "year",
                   "currentValue", "createdAt", "updatedAt"
               )
               VALUES (
                   $1,
                   $2,
                   NULL,
                   'organization',
                   $3,
                   EXTRACT(YEAR FROM ($4::timestamp AT TIME ZONE 'UTC') AT TIME ZONE 'Asia/Ho_Chi_Minh')::int,
                   CASE
                       WHEN $3 = 'INV' THEN 2401 + (SELECT COUNT(*)::int FROM "Invoice" WHERE "organizationId" = $2)
                       WHEN $3 = 'PP' THEN 2601 + (SELECT COUNT(*)::int FROM "PaymentPlan" WHERE "organizationId" = $2)
                       ELSE 1001 + (SELECT COUNT(*)::int FROM "Receipt" WHERE "organizationId" = $2)
                   END,
                   $4,
                   $4
               )
               ON CONFLICT ("organizationId", "scopeKey", "type", "year") DO UPDATE
               SET "currentValue" = GREATEST("DocumentSequence"."currentValue" + 1, EXCLUDED."currentValue"),
                   "updatedAt" = $4
               RETURNING "year", "currentValue""#,
            &[&seq_id, &org_id, &doc_type, &now],
        )
        .await?;

    let year: i32 = row.get(0);
    let current_value: i32 = row.get(1);
    Ok(format!("{doc_type}-{year}-{current_value:06}"))
}

async fn upsert_credit_balance_increment(
    tx: &Transaction<'_>,
    org_id: &str,
    clinic_id: &str,
    patient_id: &str,
    delta_cents: i64,
    now: PrimitiveDateTime,
) -> ApiResult<()> {
    let balance_id = generate_id("pcb_")?;
    tx.execute(
        r#"INSERT INTO "PatientCreditBalance" (
               "id", "organizationId", "clinicId", "patientId", "amount", "createdAt", "updatedAt"
           )
           VALUES ($1, $2, $3, $4, $5::bigint / 100.0, $6, $6)
           ON CONFLICT ("patientId") DO UPDATE
           SET "clinicId" = EXCLUDED."clinicId",
               "amount" = "PatientCreditBalance"."amount" + EXCLUDED."amount",
               "updatedAt" = $6"#,
        &[
            &balance_id,
            &org_id,
            &clinic_id,
            &patient_id,
            &delta_cents,
            &now,
        ],
    )
    .await?;
    Ok(())
}

// ============================================================================
// Validation & Parsing Helpers (Exact Integer Cents)
// ============================================================================

pub fn parse_money_cents(input: &MoneyInput) -> ApiResult<i64> {
    match input {
        MoneyInput::Int(val) => {
            if *val < 0 {
                return Err(ApiError::BadRequest("Amount must not be negative."));
            }
            let cents = val
                .checked_mul(100)
                .ok_or(ApiError::BadRequest("Amount is out of range."))?;
            if cents > MAX_MONEY_CENTS {
                return Err(ApiError::BadRequest("Amount exceeds maximum limit."));
            }
            Ok(cents)
        }
        MoneyInput::Float(val) => {
            if !val.is_finite() || *val < 0.0 {
                return Err(ApiError::BadRequest("Amount is invalid."));
            }
            let scaled = val * 100.0;
            let rounded = scaled.round();
            if (scaled - rounded).abs() > 1e-4 {
                return Err(ApiError::BadRequest(
                    "Amount must have at most two decimal places.",
                ));
            }
            if rounded > MAX_MONEY_CENTS as f64 {
                return Err(ApiError::BadRequest("Amount exceeds maximum limit."));
            }
            Ok(rounded as i64)
        }
        MoneyInput::Text(raw) => parse_money_text_cents(raw),
    }
}

pub fn parse_money_text_cents(raw: &str) -> ApiResult<i64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ApiError::BadRequest("Amount is required."));
    }
    let compact: String = trimmed
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect::<String>()
        .to_lowercase();
    let stripped = compact
        .strip_suffix("vnd")
        .or_else(|| compact.strip_suffix('₫'))
        .or_else(|| compact.strip_suffix('đ'))
        .unwrap_or(&compact);

    if stripped.is_empty() || stripped.starts_with('-') {
        return Err(ApiError::BadRequest("Amount is invalid."));
    }

    // Check Vietnamese shorthand suffixes (k, nghin, ngan, ngàn, m, tr, trieu, triệu, ty, tỷ)
    let suffixes: &[(&str, i64)] = &[
        ("nghin", 1_000),
        ("ngan", 1_000),
        ("ngàn", 1_000),
        ("trieu", 1_000_000),
        ("triệu", 1_000_000),
        ("tr", 1_000_000),
        ("ty", 1_000_000_000),
        ("tỷ", 1_000_000_000),
        ("k", 1_000),
        ("m", 1_000_000),
    ];
    for &(suffix, multiplier) in suffixes {
        if let Some(prefix) = stripped.strip_suffix(suffix)
            && !prefix.is_empty()
        {
            let normalized = prefix.replace(',', ".");
            let val: f64 = normalized
                .parse()
                .map_err(|_| ApiError::BadRequest("Amount is invalid."))?;
            if !val.is_finite() || val < 0.0 {
                return Err(ApiError::BadRequest("Amount is invalid."));
            }
            let whole_vnd = (val * multiplier as f64).round();
            if whole_vnd > (MAX_MONEY_CENTS / 100) as f64 {
                return Err(ApiError::BadRequest("Amount exceeds maximum limit."));
            }
            return Ok(whole_vnd as i64 * 100);
        }
    }

    // Grouped thousands like "2.000.000" or "2,000,000"
    if is_grouped_thousands(stripped, '.') || is_grouped_thousands(stripped, ',') {
        let digits: String = stripped.chars().filter(|ch| ch.is_ascii_digit()).collect();
        let whole: i64 = digits
            .parse()
            .map_err(|_| ApiError::BadRequest("Amount is out of range."))?;
        let cents = whole
            .checked_mul(100)
            .ok_or(ApiError::BadRequest("Amount is out of range."))?;
        if cents > MAX_MONEY_CENTS {
            return Err(ApiError::BadRequest("Amount exceeds maximum limit."));
        }
        return Ok(cents);
    }

    // Strict decimal string: digits with optional ".dd"
    parse_strict_cents_str(stripped)
        .filter(|c| (0..=MAX_MONEY_CENTS).contains(c))
        .ok_or(ApiError::BadRequest("Amount is invalid."))
}

fn is_grouped_thousands(text: &str, sep: char) -> bool {
    let parts: Vec<&str> = text.split(sep).collect();
    if parts.len() < 2 {
        return false;
    }
    let Some(first) = parts.first() else {
        return false;
    };
    if first.is_empty() || first.len() > 3 || !first.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    parts[1..]
        .iter()
        .all(|p| p.len() == 3 && p.bytes().all(|b| b.is_ascii_digit()))
}

pub fn parse_strict_cents_str(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (negative, rest) = if let Some(r) = trimmed.strip_prefix('-') {
        (true, r)
    } else {
        (false, trimmed)
    };
    let (whole_str, frac_str) = match rest.split_once('.') {
        Some((w, f)) => (w, f),
        None => (rest, ""),
    };
    if whole_str.is_empty()
        || !whole_str.bytes().all(|b| b.is_ascii_digit())
        || !frac_str.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    if frac_str.len() > 2 && frac_str[2..].bytes().any(|b| b != b'0') {
        return None;
    }

    let whole: i128 = whole_str.parse().ok()?;
    let frac_bytes = frac_str.as_bytes();
    let d1 = i128::from(frac_bytes.first().map_or(0, |b| b - b'0'));
    let d2 = i128::from(frac_bytes.get(1).map_or(0, |b| b - b'0'));
    let magnitude = whole.checked_mul(100)?.checked_add(d1 * 10 + d2)?;
    let signed = if negative { -magnitude } else { magnitude };
    i64::try_from(signed).ok()
}

fn json_value_to_cents(value: &Value) -> Option<i64> {
    match value {
        Value::Number(num) => parse_strict_cents_str(&num.to_string()),
        Value::String(text) => parse_strict_cents_str(text),
        _ => None,
    }
}

fn parse_external_payment_method(raw: Option<&str>) -> ApiResult<&'static str> {
    let trimmed = raw.map_or("cash", str::trim);
    let candidate = if trimmed.is_empty() { "cash" } else { trimmed };
    EXTERNAL_PAYMENT_METHODS
        .iter()
        .copied()
        .find(|&m| m == candidate)
        .ok_or(ApiError::BadRequest("Unsupported payment method."))
}

fn parse_receipt_method(raw: Option<&str>) -> &'static str {
    let candidate = raw.map_or("cash", str::trim);
    RECEIPT_METHODS
        .iter()
        .copied()
        .find(|&m| m == candidate)
        .unwrap_or("cash")
}

fn require_non_empty(raw: &str, max_chars: usize, empty_msg: &'static str) -> ApiResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ApiError::BadRequest(empty_msg));
    }
    if trimmed.chars().count() > max_chars {
        return Err(ApiError::BadRequest("Input field exceeds maximum length."));
    }
    Ok(trimmed.to_owned())
}

fn normalize_optional(
    raw: Option<&str>,
    max_chars: usize,
    too_long_msg: &'static str,
) -> ApiResult<Option<String>> {
    let Some(value) = raw else {
        return Ok(None);
    };
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > max_chars {
        return Err(ApiError::BadRequest(too_long_msg));
    }
    Ok(Some(trimmed.to_owned()))
}

fn parse_end_of_date_vietnam<F>(raw: Option<&str>, fallback: F) -> ApiResult<OffsetDateTime>
where
    F: FnOnce() -> OffsetDateTime,
{
    let Some(value) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(fallback());
    };
    let date = parse_calendar_date(value).ok_or(ApiError::BadRequest("Invalid date value."))?;
    let local = date.with_time(time!(23:59:00)).assume_offset(offset!(+7));
    Ok(local.to_offset(time::UtcOffset::UTC))
}

fn parse_calendar_date(value: &str) -> Option<Date> {
    let parts: Vec<&str> = value.split('-').collect();
    if parts.len() != 3 || parts[0].len() != 4 || parts[1].len() != 2 || parts[2].len() != 2 {
        return None;
    }
    let year: i32 = parts[0].parse().ok()?;
    let month_num: u8 = parts[1].parse().ok()?;
    let day: u8 = parts[2].parse().ok()?;
    let month = Month::try_from(month_num).ok()?;
    Date::from_calendar_date(year, month, day).ok()
}

fn service_invoice_description(
    service_code: &str,
    service_name: &str,
    target_summary: Option<&str>,
    teeth: &[String],
) -> String {
    let target = if !teeth.is_empty() {
        Some(teeth.join(", "))
    } else {
        target_summary
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    match target {
        Some(t) => format!("{service_code} - {service_name} - {t}"),
        None => format!("{service_code} - {service_name}"),
    }
}

fn format_vnd_notification(cents: i64) -> String {
    let whole = cents / 100;
    let digits = whole.abs().to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    let len = digits.len();
    for (idx, ch) in digits.chars().enumerate() {
        if idx > 0 && (len - idx).is_multiple_of(3) {
            grouped.push('.');
        }
        grouped.push(ch);
    }
    if cents < 0 {
        format!("-{grouped} ₫")
    } else {
        format!("{grouped} ₫")
    }
}

fn format_vietnam_short_date(dt: OffsetDateTime) -> String {
    let local = dt.to_offset(offset!(+7));
    format!(
        "{}/{}/{}",
        local.day(),
        u8::from(local.month()),
        local.year()
    )
}

fn format_iso_utc(dt: OffsetDateTime) -> String {
    let utc = dt.to_offset(time::UtcOffset::UTC);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        utc.year(),
        u8::from(utc.month()),
        utc.day(),
        utc.hour(),
        utc.minute(),
        utc.second(),
        utc.millisecond()
    )
}

fn cents_to_f64(cents: i64) -> f64 {
    cents as f64 / 100.0
}

fn database_actor_id(user_id: &str) -> Option<&str> {
    if user_id.starts_with("demo-") {
        None
    } else {
        Some(user_id)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::permissions::{AppRole, RoleContext, can_perform_action};

    #[test]
    fn money_cent_parsing_is_exact_and_rejects_sub_cent_or_negative() {
        assert_eq!(
            parse_money_cents(&MoneyInput::Int(1_500_000)).unwrap(),
            150_000_000
        );
        assert_eq!(
            parse_money_cents(&MoneyInput::Float(123.45)).unwrap(),
            12_345
        );
        assert_eq!(
            parse_money_cents(&MoneyInput::Text("2.000.000".to_owned())).unwrap(),
            200_000_000
        );
        assert_eq!(
            parse_money_cents(&MoneyInput::Text("1.5tr".to_owned())).unwrap(),
            150_000_000
        );
        assert_eq!(
            parse_money_cents(&MoneyInput::Text("500k".to_owned())).unwrap(),
            50_000_000
        );
        assert_eq!(
            parse_money_cents(&MoneyInput::Text("99.50".to_owned())).unwrap(),
            9_950
        );

        assert!(parse_money_cents(&MoneyInput::Int(-100)).is_err());
        assert!(parse_money_cents(&MoneyInput::Float(1.005)).is_err());
        assert_eq!(
            parse_money_cents(&MoneyInput::Text("1.005".to_owned())).unwrap(),
            100_500
        );
        assert!(parse_money_cents(&MoneyInput::Text("1.0005".to_owned())).is_err());
        assert!(parse_money_cents(&MoneyInput::Text("-50".to_owned())).is_err());
    }

    #[test]
    fn refund_shares_conserve_every_cent_with_largest_remainder() {
        let mut caps = BTreeMap::new();
        caps.insert("rct_a".to_owned(), 100);
        caps.insert("rct_b".to_owned(), 100);
        caps.insert("rct_c".to_owned(), 100);

        let shares = plan_refund_shares_cents(100, &caps).unwrap();
        let sum: i64 = shares.iter().map(|s| s.amount_cents).sum();
        assert_eq!(sum, 100);
        // Tie-breaker is lexicographical receiptId: rct_a gets the extra cent.
        assert_eq!(shares[0].receipt_id, "rct_a");
        assert_eq!(shares[0].amount_cents, 34);
        assert_eq!(shares[1].amount_cents, 33);
        assert_eq!(shares[2].amount_cents, 33);

        // Over-refund must be rejected.
        assert!(plan_refund_shares_cents(301, &caps).is_err());
        assert!(plan_refund_shares_cents(0, &caps).is_err());
    }

    #[test]
    fn receipt_commission_cents_matches_ts_rounding() {
        assert_eq!(receipt_commission_cents(0, 1000, 5_000_000), 0);
        assert_eq!(
            receipt_commission_cents(100_000_000, 550, 5_000_000),
            10_500_000
        );
        assert_eq!(receipt_commission_cents(33_300, 1000, 0), 3_300);
        assert_eq!(receipt_commission_cents(33_500, 1000, 0), 3_400);
    }

    #[test]
    fn split_installments_always_sums_to_total_cents() {
        let parts = split_installments_cents(100_000_000, 3);
        assert_eq!(parts.len(), 3);
        assert_eq!(parts.iter().sum::<i64>(), 100_000_000);
        assert_eq!(parts, vec![33_333_300, 33_333_300, 33_333_400]);

        let tiny = split_installments_cents(5, 3);
        assert_eq!(tiny.iter().sum::<i64>(), 5);
    }

    #[test]
    fn refund_permission_boundary_blocks_clinic_manager_and_front_desk() {
        let role_ctx = |role: AppRole| RoleContext {
            legacy_role: role,
            roles: &[],
            role_assignments: &[],
            organization_id: "org_1",
            active_clinic_id: Some("clinic_1"),
        };

        assert!(can_perform_action(
            role_ctx(AppRole::Owner),
            ActionKey::BillingPaymentRefund
        ));
        assert!(can_perform_action(
            role_ctx(AppRole::AreaManager),
            ActionKey::BillingPaymentRefund
        ));
        assert!(can_perform_action(
            role_ctx(AppRole::Billing),
            ActionKey::BillingPaymentRefund
        ));
        assert!(!can_perform_action(
            role_ctx(AppRole::ClinicManager),
            ActionKey::BillingPaymentRefund
        ));
        assert!(!can_perform_action(
            role_ctx(AppRole::FrontDesk),
            ActionKey::BillingPaymentRefund
        ));
        assert!(!can_perform_action(
            role_ctx(AppRole::Dentist),
            ActionKey::BillingPaymentRefund
        ));
    }

    #[test]
    fn read_refund_ledger_validates_consistent_history_and_rejects_tampering() {
        let payments = vec![("pay_1".to_owned(), "inv_1".to_owned(), -50_000)];
        let good_audit = vec![(
            Some("inv_1".to_owned()),
            Some(json!({
                "refundLedgerVersion": 1,
                "paymentId": "pay_1",
                "refundShares": [{ "receiptId": "rct_1", "amount": 500 }],
                "receiptGrossBases": [{ "receiptId": "rct_1", "amount": 1000 }]
            })),
        )];
        let ledger = read_refund_ledger(&payments, &good_audit).unwrap();
        assert_eq!(ledger.by_receipt.get("rct_1"), Some(&50_000));
        assert_eq!(ledger.gross_bases.get("rct_1"), Some(&100_000));

        // Mismatched payment total vs shares must fail.
        let bad_audit = vec![(
            Some("inv_1".to_owned()),
            Some(json!({
                "refundLedgerVersion": 1,
                "paymentId": "pay_1",
                "refundShares": [{ "receiptId": "rct_1", "amount": 400 }],
                "receiptGrossBases": [{ "receiptId": "rct_1", "amount": 1000 }]
            })),
        )];
        assert!(read_refund_ledger(&payments, &bad_audit).is_err());
    }
}
