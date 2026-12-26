use super::ledger::{
    Account, find_invoice, insert_payment, lock_invoice, lock_invoice_and_receipts,
    set_invoice_paid,
};
use super::receipts::add_patient_credit;
use super::refund_ledger::{load_commission_basis_snapshots, load_receipt_refund_ledger};
use crate::AppState;
use crate::db::{
    AuditLogEntry, begin_serializable, database_actor_id, to_utc_primitive, write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{MAX_ID_LEN, MAX_TEXT_LEN, optional_text, required_text};
use crate::money::cents_to_f64;
use crate::permissions::{ActionKey, ViewKey};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use time::{OffsetDateTime, PrimitiveDateTime};
use tokio_postgres::Transaction;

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

pub async fn void_invoice(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<VoidInvoiceRequest>,
) -> ApiResult<Json<VoidInvoiceResponse>> {
    auth.require_view(ViewKey::Billing)?;
    auth.require_action(ActionKey::BillingInvoiceVoid)?;

    let invoice_no = required_text(
        &payload.invoice_no,
        MAX_ID_LEN,
        "Invoice number is required.",
    )?;
    let reason = optional_text(
        payload.reason.as_deref(),
        MAX_TEXT_LEN,
        "Reason is too long.",
    )?;

    let org_id = &auth.session.organization_id;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = begin_serializable(&mut db).await?;

    let invoice = find_invoice(&tx, &auth, &invoice_no).await?;
    lock_invoice_and_receipts(&tx, &invoice).await?;
    let current = lock_invoice(&tx, &auth, &invoice.id).await?;
    let payments = load_payment_totals(&tx, &invoice.id).await?;
    let allocations = load_invoice_allocations(&tx, &invoice.id).await?;

    if current.status == "VOID" {
        if payments.net_cents != 0 || current.paid_cents != 0 || !allocations.is_empty() {
            return Err(ApiError::Conflict("Invoice ledger is unreconciled."));
        }
        return Ok(Json(VoidInvoiceResponse {
            ok: true,
            invoice_no,
            patient_id: invoice.patient_id,
            payment_reversed: 0.0,
            direct_receipt_amount_released: 0.0,
            service_allocations_released: 0,
        }));
    }

    if payments.has_refund {
        return Err(ApiError::Conflict(
            "Cannot void an invoice that already has refund entries.",
        ));
    }
    if payments.net_cents != current.paid_cents || payments.net_cents != allocations.total_cents {
        return Err(ApiError::Conflict("Invoice ledger is unreconciled."));
    }

    let direct_receipt_ids: Vec<String> = allocations.direct_by_receipt.keys().cloned().collect();
    let commission_basis_snapshots =
        retain_commission_bases_on_void(&tx, org_id, &direct_receipt_ids).await?;

    let void_reversal_payment_id = if payments.net_cents > 0 {
        let reversal_cents = payments
            .net_cents
            .checked_neg()
            .ok_or(ApiError::Conflict("Reversal amount overflow."))?;
        let reference = Some(invoice_no.as_str());
        let method = "void_reversal";
        Some(insert_payment(&tx, &invoice.id, reversal_cents, method, reference, now).await?)
    } else {
        None
    };
    set_invoice_paid(&tx, &invoice.id, 0, "VOID", now).await?;

    release_allocations(&tx, org_id, &allocations, now).await?;
    if allocations.direct_cents > 0 {
        let account = Account {
            organization_id: org_id,
            clinic_id: &current.clinic_id,
            patient_id: &invoice.patient_id,
        };
        add_patient_credit(&tx, account, allocations.direct_cents, now).await?;
    }

    let direct_receipt_releases: Vec<Value> = allocations
        .direct_by_receipt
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
        "serviceAllocationsReleased": allocations.service_ids.len(),
        "directReceiptAmountReleased": cents_to_f64(allocations.direct_cents),
        "paymentReversed": cents_to_f64(payments.net_cents),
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
            entity_id: Some(&invoice.id),
            ip_address: client_ip.as_deref(),
            metadata: Some(metadata),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(VoidInvoiceResponse {
        ok: true,
        invoice_no,
        patient_id: invoice.patient_id,
        payment_reversed: cents_to_f64(payments.net_cents),
        direct_receipt_amount_released: cents_to_f64(allocations.direct_cents),
        service_allocations_released: allocations.service_ids.len(),
    }))
}

struct PaymentTotals {
    net_cents: i64,
    has_refund: bool,
}

async fn load_payment_totals(tx: &Transaction<'_>, invoice_id: &str) -> ApiResult<PaymentTotals> {
    let rows = tx
        .query(
            r#"SELECT round("amount" * 100)::bigint, "method"
               FROM "Payment"
               WHERE "invoiceId" = $1"#,
            &[&invoice_id],
        )
        .await?;
    let mut totals = PaymentTotals {
        net_cents: 0,
        has_refund: false,
    };
    for row in &rows {
        totals.net_cents = totals
            .net_cents
            .checked_add(row.get(0))
            .ok_or(ApiError::Conflict("Invoice payment ledger overflow."))?;
        totals.has_refund |= row.get::<_, String>(1).starts_with("refund:");
    }
    Ok(totals)
}

/// What the invoice took from receipts. Money collected for a treatment stays with the
/// treatment; money paid on the invoice itself ("direct") goes back to the patient's credit.
#[derive(Default)]
struct InvoiceAllocations {
    service_ids: Vec<String>,
    direct_ids: Vec<String>,
    direct_by_receipt: BTreeMap<String, i64>,
    direct_cents: i64,
    total_cents: i64,
}

impl InvoiceAllocations {
    fn is_empty(&self) -> bool {
        self.service_ids.is_empty() && self.direct_ids.is_empty()
    }
}

async fn load_invoice_allocations(
    tx: &Transaction<'_>,
    invoice_id: &str,
) -> ApiResult<InvoiceAllocations> {
    let rows = tx
        .query(
            r#"SELECT "id", "receiptId", "treatmentServiceId", round("amount" * 100)::bigint
               FROM "ReceiptAllocation"
               WHERE "invoiceId" = $1
               FOR UPDATE"#,
            &[&invoice_id],
        )
        .await?;

    let mut found = InvoiceAllocations::default();
    for row in &rows {
        let id: String = row.get(0);
        let service_id: Option<String> = row.get(2);
        let cents: i64 = row.get(3);
        found.total_cents = found
            .total_cents
            .checked_add(cents)
            .ok_or(ApiError::Conflict("Invoice allocation ledger overflow."))?;
        if service_id.is_some() {
            found.service_ids.push(id);
            continue;
        }
        found.direct_ids.push(id);
        found.direct_cents = found
            .direct_cents
            .checked_add(cents)
            .ok_or(ApiError::Conflict("Direct release ledger overflow."))?;
        let of_receipt = found.direct_by_receipt.entry(row.get(1)).or_insert(0);
        *of_receipt = of_receipt
            .checked_add(cents)
            .ok_or(ApiError::Conflict("Receipt release ledger overflow."))?;
    }
    Ok(found)
}

async fn release_allocations(
    tx: &Transaction<'_>,
    org_id: &str,
    allocations: &InvoiceAllocations,
    now: PrimitiveDateTime,
) -> ApiResult<()> {
    if !allocations.service_ids.is_empty() {
        tx.execute(
            r#"UPDATE "ReceiptAllocation"
               SET "invoiceId" = NULL,
                   "invoiceItemId" = NULL,
                   "updatedAt" = $1
               WHERE "id" = ANY($2)"#,
            &[&now, &allocations.service_ids],
        )
        .await?;
    }

    for (receipt_id, release_cents) in &allocations.direct_by_receipt {
        let updated = tx
            .execute(
                r#"UPDATE "Receipt"
                   SET "allocatedAmount" = "allocatedAmount" - $1::bigint / 100.0,
                       "unallocatedAmount" = "unallocatedAmount" + $1::bigint / 100.0,
                       "updatedAt" = $2
                   WHERE "id" = $3
                     AND "organizationId" = $4
                     AND round("allocatedAmount" * 100)::bigint >= $1"#,
                &[release_cents, &now, receipt_id, &org_id],
            )
            .await?;
        if updated != 1 {
            return Err(ApiError::Conflict("Receipt ledger is unreconciled."));
        }
    }

    if !allocations.direct_ids.is_empty() {
        tx.execute(
            r#"DELETE FROM "ReceiptAllocation" WHERE "id" = ANY($1)"#,
            &[&allocations.direct_ids],
        )
        .await?;
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CommissionBasisSnapshot {
    accrual_id: String,
    receipt_id: String,
    gross_base_cents: i64,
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
