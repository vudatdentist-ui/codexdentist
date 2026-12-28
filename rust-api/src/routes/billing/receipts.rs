use super::invoices::{load_scoped_service_snapshot, service_invoice_description};
use super::ledger::{
    Account, NewAllocation, NewInvoice, NewReceipt, find_invoice, find_repeated_receipt,
    insert_allocation, insert_invoice, insert_payment, insert_receipt, invoice_status,
    lock_invoice, lock_unpaid_service_invoices, set_invoice_paid, sole_line,
};
use crate::AppState;
use crate::db::{
    AuditLogEntry, begin_serializable, database_actor_id, generate_id, lock_resources_ordered,
    to_utc_primitive, write_audit_log,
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
use tokio_postgres::Transaction;

pub(super) const MAX_REF_LEN: usize = 150;

const RECEIPT_METHODS: &[&str] = &["cash", "card", "bank_transfer", "credit_balance"];

const EXTERNAL_PAYMENT_METHODS: &[&str] = &["cash", "card", "bank_transfer"];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordPaymentRequest {
    pub invoice_no: String,
    pub amount: MoneyInput,
    pub method: Option<String>,
    pub request_key: Option<String>,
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
    pub request_key: Option<String>,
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
    pub request_key: Option<String>,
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
    let request_key = parse_request_key(payload.request_key.as_deref())?;

    let org_id = &auth.session.organization_id;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = begin_serializable(&mut db).await?;

    let invoice = find_invoice(&tx, &auth, &invoice_no).await?;

    lock_resources_ordered(
        &tx,
        &[
            ("patient", invoice.patient_id.as_str()),
            ("invoice", invoice.id.as_str()),
        ],
    )
    .await?;

    let current = lock_invoice(&tx, &auth, &invoice.id).await?;
    if current.status == "VOID" {
        return Err(ApiError::NotFound);
    }

    if let Some(done) = find_repeated_receipt(
        &tx,
        org_id,
        &invoice.patient_id,
        request_key.as_deref(),
        Some(amount_cents),
    )
    .await?
    {
        return Ok(Json(RecordPaymentResponse {
            ok: true,
            receipt_id: done.id,
            receipt_no: done.no,
            patient_id: invoice.patient_id,
            invoice_no,
            allocated_amount: cents_to_f64(done.allocated_cents),
            unallocated_amount: cents_to_f64(done.unallocated_cents),
            status: invoice_status(current.paid_cents, current.amount_cents),
        }));
    }

    let balance_cents = (current.amount_cents - current.paid_cents).max(0);
    let allocated_cents = amount_cents.min(balance_cents);
    let unallocated_cents = (amount_cents - allocated_cents).max(0);
    let next_paid_cents = current
        .paid_cents
        .checked_add(allocated_cents)
        .ok_or(ApiError::BadRequest("Payment amount overflow."))?
        .min(current.amount_cents);
    let next_status = invoice_status(next_paid_cents, current.amount_cents);

    let account = Account {
        organization_id: org_id,
        clinic_id: &current.clinic_id,
        patient_id: &invoice.patient_id,
    };
    let receipt = insert_receipt(
        &tx,
        account,
        NewReceipt {
            amount_cents,
            allocated_cents,
            unallocated_cents,
            method,
            reference: Some(&invoice_no),
            note: "Invoice payment",
            request_key: request_key.as_deref(),
        },
        now,
    )
    .await?;

    if allocated_cents > 0 {
        insert_payment(
            &tx,
            &invoice.id,
            allocated_cents,
            method,
            Some(&receipt.no),
            now,
        )
        .await?;
        let line = sole_line(&tx, &invoice.id).await?;
        insert_allocation(
            &tx,
            account,
            NewAllocation {
                receipt_id: &receipt.id,
                invoice_id: Some(&invoice.id),
                invoice_item_id: line.as_ref().map(|(item, _)| item.as_str()),
                treatment_service_id: line.as_ref().map(|(_, service)| service.as_str()),
                amount_cents: allocated_cents,
                note: "Invoice payment",
            },
            now,
        )
        .await?;
    }
    if unallocated_cents > 0 {
        add_patient_credit(&tx, account, unallocated_cents, now).await?;
    }
    set_invoice_paid(&tx, &invoice.id, next_paid_cents, next_status, now).await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: database_actor_id(&auth.session.user_id),
            action: "invoice.receipt_recorded",
            entity_type: "Receipt",
            entity_id: Some(&receipt.id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "invoiceNo": invoice_no,
                "receiptNo": receipt.no,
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
        receipt_id: receipt.id,
        receipt_no: receipt.no,
        patient_id: invoice.patient_id,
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
    let method = parse_receipt_method(payload.method.as_deref())?;
    let request_key = parse_request_key(payload.request_key.as_deref())?;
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
    let tx = begin_serializable(&mut db).await?;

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

    if let Some(done) = find_repeated_receipt(
        &tx,
        org_id,
        &patient_id,
        request_key.as_deref(),
        input_amount_cents,
    )
    .await?
    {
        let invoice = tx
            .query_opt(
                r#"SELECT i."id", i."invoiceNo"
                   FROM "ReceiptAllocation" ra
                   JOIN "Invoice" i ON i."id" = ra."invoiceId"
                   WHERE ra."receiptId" = $1
                   ORDER BY i."createdAt" DESC
                   LIMIT 1"#,
                &[&done.id],
            )
            .await?;
        return Ok(Json(RecordServiceCollectionResponse {
            ok: true,
            receipt_id: done.id,
            receipt_no: done.no,
            patient_id,
            created_invoice: issue_invoice && invoice.is_some(),
            invoice_id: invoice.as_ref().map(|row| row.get(0)),
            invoice_no: invoice.as_ref().map(|row| row.get(1)),
            allocated_amount: cents_to_f64(done.allocated_cents),
            unallocated_amount: cents_to_f64(done.unallocated_cents),
        }));
    }

    let snapshot =
        load_scoped_service_snapshot(&tx, org_id, accessible_clinics, &treatment_service_id)
            .await?
            .ok_or(ApiError::NotFound)?;

    let account = Account {
        organization_id: org_id,
        clinic_id: &snapshot.clinic_id,
        patient_id: &snapshot.patient_id,
    };
    let available_credit_cents = if is_credit_balance {
        Some(lock_patient_credit(&tx, account).await?)
    } else {
        None
    };
    let amounts = ServiceCollection::plan(
        input_amount_cents,
        available_credit_cents,
        snapshot.remaining_collection_cents,
    )?;
    // A refund leaves the invoice partly unpaid. New money for the treatment settles it first.
    let mut settled = Vec::new();
    let mut left_cents = amounts.allocated;
    for reopened in lock_unpaid_service_invoices(&tx, org_id, &snapshot.id).await? {
        let share = left_cents.min(reopened.amount_cents - reopened.paid_cents);
        if share <= 0 {
            break;
        }
        left_cents -= share;
        settled.push((reopened, share));
    }
    let invoice_cents = if issue_invoice {
        left_cents.min(snapshot.remaining_invoice_cents)
    } else {
        0
    };
    if issue_invoice && invoice_cents <= 0 && settled.is_empty() {
        return Err(ApiError::Conflict(
            "No invoiceable amount remaining for this service.",
        ));
    }

    let invoice = if invoice_cents > 0 {
        let description = service_invoice_description(
            &snapshot.service_code,
            &snapshot.service_name,
            snapshot.target_summary.as_deref(),
            &snapshot.teeth,
        );
        let new_invoice = NewInvoice {
            status: "PAID",
            amount_cents: invoice_cents,
            paid_cents: invoice_cents,
            due_date: now,
            treatment_service_id: Some(&snapshot.id),
            description: &description,
        };
        Some(insert_invoice(&tx, account, new_invoice, now).await?)
    } else {
        None
    };

    let receipt = insert_receipt(
        &tx,
        account,
        NewReceipt {
            amount_cents: amounts.received,
            allocated_cents: amounts.allocated,
            unallocated_cents: amounts.overflow,
            method,
            reference: reference.as_deref(),
            note: if issue_invoice {
                "Service collection with invoice"
            } else {
                "Service collection without invoice"
            },
            request_key: request_key.as_deref(),
        },
        now,
    )
    .await?;

    for (reopened, share) in &settled {
        let paid_cents = reopened.paid_cents + share;
        let allocation = NewAllocation {
            receipt_id: &receipt.id,
            invoice_id: Some(&reopened.id),
            invoice_item_id: Some(&reopened.item_id),
            treatment_service_id: Some(&snapshot.id),
            amount_cents: *share,
            note: "Collected for service",
        };
        insert_allocation(&tx, account, allocation, now).await?;
        insert_payment(&tx, &reopened.id, *share, method, Some(&receipt.no), now).await?;
        let status = invoice_status(paid_cents, reopened.amount_cents);
        set_invoice_paid(&tx, &reopened.id, paid_cents, status, now).await?;
    }
    if let Some(created) = &invoice {
        let allocation = NewAllocation {
            receipt_id: &receipt.id,
            invoice_id: Some(&created.id),
            invoice_item_id: Some(&created.item_id),
            treatment_service_id: Some(&snapshot.id),
            amount_cents: invoice_cents,
            note: "Collected and invoiced",
        };
        insert_allocation(&tx, account, allocation, now).await?;
        insert_payment(
            &tx,
            &created.id,
            invoice_cents,
            method,
            Some(&receipt.no),
            now,
        )
        .await?;
    }
    if left_cents > invoice_cents {
        let allocation = NewAllocation {
            receipt_id: &receipt.id,
            invoice_id: None,
            invoice_item_id: None,
            treatment_service_id: Some(&snapshot.id),
            amount_cents: left_cents - invoice_cents,
            note: "Collected for service",
        };
        insert_allocation(&tx, account, allocation, now).await?;
    }
    if is_credit_balance {
        take_patient_credit(&tx, account, amounts.allocated, now).await?;
    }
    if amounts.overflow > 0 {
        add_patient_credit(&tx, account, amounts.overflow, now).await?;
    }

    let audit_action = if invoice.is_some() {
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
            entity_id: Some(&receipt.id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "receiptNo": receipt.no,
                "invoiceNo": invoice.as_ref().map(|created| &created.no),
                "settledInvoiceNos": settled.iter().map(|(reopened, _)| &reopened.no).collect::<Vec<_>>(),
                "treatmentServiceId": snapshot.id,
                "serviceCode": snapshot.service_code,
                "method": method,
                "amount": cents_to_f64(amounts.requested),
                "allocatedAmount": cents_to_f64(amounts.allocated),
                "unallocatedAmount": cents_to_f64(amounts.overflow),
            })),
        },
    )
    .await?;

    tx.commit().await?;

    let created_invoice = invoice.is_some();
    let (invoice_id, invoice_no) = invoice
        .map(|created| (created.id, created.no))
        .or_else(|| {
            let (reopened, _) = settled.pop()?;
            Some((reopened.id, reopened.no))
        })
        .unzip();
    Ok(Json(RecordServiceCollectionResponse {
        ok: true,
        receipt_id: receipt.id,
        receipt_no: receipt.no,
        patient_id: snapshot.patient_id,
        created_invoice,
        invoice_id,
        invoice_no,
        allocated_amount: cents_to_f64(amounts.allocated),
        unallocated_amount: cents_to_f64(amounts.overflow),
    }))
}

/// How one collection for a treatment is divided.
#[derive(Debug, PartialEq, Eq)]
struct ServiceCollection {
    /// What was asked for.
    requested: i64,
    /// What goes on the receipt.
    received: i64,
    /// What pays for the treatment.
    allocated: i64,
    /// What is left over and becomes the patient's credit.
    overflow: i64,
}

impl ServiceCollection {
    /// `available_credit` is set when the patient's credit pays: then nothing is received beyond
    /// what the treatment takes, and leaving the amount out uses all of the credit.
    fn plan(
        input: Option<i64>,
        available_credit: Option<i64>,
        remaining_for_service: i64,
    ) -> ApiResult<Self> {
        let input = input.filter(|cents| *cents > 0);
        let Some(credit) = available_credit else {
            let requested =
                input.ok_or(ApiError::BadRequest("Payment amount must be positive."))?;
            let allocated = requested.min(remaining_for_service).max(0);
            return Ok(Self {
                requested,
                received: requested,
                allocated,
                overflow: requested - allocated,
            });
        };

        let requested = input.unwrap_or(credit);
        let allocated = requested.min(credit).min(remaining_for_service);
        if allocated <= 0 {
            return Err(ApiError::BadRequest(
                "No credit balance available to allocate to this service.",
            ));
        }
        Ok(Self {
            requested,
            received: allocated,
            allocated,
            overflow: 0,
        })
    }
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
    let method = parse_external_payment_method(payload.method.as_deref())?;
    let request_key = parse_request_key(payload.request_key.as_deref())?;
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
    let tx = begin_serializable(&mut db).await?;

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

    if let Some(done) = find_repeated_receipt(
        &tx,
        org_id,
        &patient_id,
        request_key.as_deref(),
        Some(amount_cents),
    )
    .await?
    {
        return Ok((
            StatusCode::CREATED,
            Json(RecordPatientReceiptResponse {
                ok: true,
                receipt_id: done.id,
                receipt_no: done.no,
                patient_id,
                amount: cents_to_f64(amount_cents),
            }),
        ));
    }

    let account = Account {
        organization_id: org_id,
        clinic_id: &clinic_id,
        patient_id: &patient_id,
    };
    let receipt = insert_receipt(
        &tx,
        account,
        NewReceipt {
            amount_cents,
            allocated_cents: 0,
            unallocated_cents: amount_cents,
            method,
            reference: reference.as_deref(),
            note: note.as_deref().unwrap_or("Patient receipt to balance"),
            request_key: request_key.as_deref(),
        },
        now,
    )
    .await?;
    add_patient_credit(&tx, account, amount_cents, now).await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: database_actor_id(&auth.session.user_id),
            action: "patient.receipt_recorded_to_balance",
            entity_type: "Receipt",
            entity_id: Some(&receipt.id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "patientId": patient_id,
                "receiptNo": receipt.no,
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
            receipt_id: receipt.id,
            receipt_no: receipt.no,
            patient_id,
            amount: cents_to_f64(amount_cents),
        }),
    ))
}

async fn lock_patient_credit(tx: &Transaction<'_>, account: Account<'_>) -> ApiResult<i64> {
    let row = tx
        .query_opt(
            r#"SELECT round("amount" * 100)::bigint
               FROM "PatientCreditBalance"
               WHERE "patientId" = $1
                 AND "organizationId" = $2
               FOR UPDATE"#,
            &[&account.patient_id, &account.organization_id],
        )
        .await?;
    Ok(row.map_or(0, |row| row.get(0)))
}

async fn take_patient_credit(
    tx: &Transaction<'_>,
    account: Account<'_>,
    cents: i64,
    now: PrimitiveDateTime,
) -> ApiResult<()> {
    let updated = tx
        .execute(
            r#"UPDATE "PatientCreditBalance"
               SET "amount" = "amount" - $1::bigint / 100.0,
                   "updatedAt" = $2
               WHERE "patientId" = $3
                 AND "organizationId" = $4
                 AND round("amount" * 100)::bigint >= $1"#,
            &[&cents, &now, &account.patient_id, &account.organization_id],
        )
        .await?;
    if updated != 1 {
        return Err(ApiError::Conflict(
            "Insufficient patient credit balance for allocation.",
        ));
    }
    Ok(())
}

pub(super) async fn add_patient_credit(
    tx: &Transaction<'_>,
    account: Account<'_>,
    cents: i64,
    now: PrimitiveDateTime,
) -> ApiResult<()> {
    let id = generate_id("pcb_")?;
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
            &id,
            &account.organization_id,
            &account.clinic_id,
            &account.patient_id,
            &cents,
            &now,
        ],
    )
    .await?;
    Ok(())
}

fn parse_request_key(raw: Option<&str>) -> ApiResult<Option<String>> {
    Ok(optional_text(raw, 128, "Request key is too long.")?.filter(|key| !key.is_empty()))
}

/// Leaving the method out means cash. An unknown one is refused, never guessed.
pub(super) fn parse_external_payment_method(raw: Option<&str>) -> ApiResult<&'static str> {
    parse_method(raw, EXTERNAL_PAYMENT_METHODS)
}

fn parse_receipt_method(raw: Option<&str>) -> ApiResult<&'static str> {
    parse_method(raw, RECEIPT_METHODS)
}

fn parse_method(raw: Option<&str>, allowed: &[&'static str]) -> ApiResult<&'static str> {
    let trimmed = raw.map_or("cash", str::trim);
    let candidate = if trimmed.is_empty() { "cash" } else { trimmed };
    allowed
        .iter()
        .copied()
        .find(|method| *method == candidate)
        .ok_or(ApiError::BadRequest("Unsupported payment method."))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn amounts(plan: ServiceCollection) -> [i64; 4] {
        [plan.requested, plan.received, plan.allocated, plan.overflow]
    }

    #[test]
    fn money_beyond_the_treatment_becomes_credit() {
        let plan = |input, left| ServiceCollection::plan(input, None, left).map(amounts);
        assert_eq!(plan(Some(500), 800), Ok([500, 500, 500, 0]));
        assert_eq!(plan(Some(500), 300), Ok([500, 500, 300, 200]));
        assert_eq!(plan(Some(500), 0), Ok([500, 500, 0, 500]));
        assert!(plan(Some(0), 300).is_err() && plan(None, 300).is_err());
    }

    #[test]
    fn credit_pays_no_more_than_there_is_and_no_more_than_is_owed() {
        let plan =
            |input, credit, left| ServiceCollection::plan(input, Some(credit), left).map(amounts);
        assert_eq!(plan(None, 400, 1000), Ok([400, 400, 400, 0]));
        assert_eq!(plan(Some(700), 400, 1000), Ok([700, 400, 400, 0]));
        assert_eq!(plan(Some(700), 900, 100), Ok([700, 100, 100, 0]));
        assert!(plan(None, 0, 1000).is_err() && plan(Some(5), 400, 0).is_err());
    }
}
