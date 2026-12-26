use super::invoices::{
    load_scoped_service_snapshot, next_document_no, service_invoice_description,
};
use crate::AppState;
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, to_utc_primitive,
    write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{MAX_ID_LEN, MAX_TEXT_LEN, optional_text, required_text};
use crate::money::{MoneyInput, cents_to_f64, parse_money_cents};
use crate::permissions::{ActionKey, ViewKey};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::{OffsetDateTime, PrimitiveDateTime};
use tokio_postgres::{IsolationLevel, Transaction};

pub(super) const MAX_REF_LEN: usize = 150;

const RECEIPT_METHODS: &[&str] = &["cash", "card", "bank_transfer", "credit_balance"];

const EXTERNAL_PAYMENT_METHODS: &[&str] = &["cash", "card", "bank_transfer"];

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

pub async fn record_payment(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<RecordPaymentRequest>,
) -> ApiResult<Json<RecordPaymentResponse>> {
    auth.require_view(ViewKey::Billing)?;
    auth.require_action(ActionKey::BillingPaymentRecord)?;

    let invoice_no = required_text(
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

    let treatment_service_id = required_text(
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
    let reference = optional_text(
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

pub async fn record_patient_receipt(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<RecordPatientReceiptRequest>,
) -> ApiResult<(StatusCode, Json<RecordPatientReceiptResponse>)> {
    auth.require_view(ViewKey::Billing)?;
    auth.require_action(ActionKey::BillingReceiptRecord)?;

    let patient_id = required_text(&payload.patient_id, MAX_ID_LEN, "Patient ID is required.")?;
    let amount_cents = parse_money_cents(&payload.amount)?;
    if amount_cents <= 0 {
        return Err(ApiError::BadRequest("Receipt amount must be positive."));
    }
    let method = match payload.method.as_deref().map(str::trim) {
        Some("card") => "card",
        Some("bank_transfer") => "bank_transfer",
        _ => "cash",
    };
    let reference = optional_text(
        payload.reference.as_deref(),
        MAX_REF_LEN,
        "Reference is too long.",
    )?;
    let note = optional_text(payload.note.as_deref(), MAX_TEXT_LEN, "Note is too long.")?;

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

pub(super) async fn upsert_credit_balance_increment(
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

pub(super) fn parse_external_payment_method(raw: Option<&str>) -> ApiResult<&'static str> {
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
