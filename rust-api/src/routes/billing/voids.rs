use super::receipts::upsert_credit_balance_increment;
use super::refund_ledger::{load_commission_basis_snapshots, load_receipt_refund_ledger};
use crate::AppState;
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, to_utc_primitive,
    write_audit_log,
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
use time::OffsetDateTime;
use tokio_postgres::{IsolationLevel, Transaction};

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
