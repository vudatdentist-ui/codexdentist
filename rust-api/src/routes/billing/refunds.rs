use super::receipts::{MAX_REF_LEN, parse_external_payment_method};
use super::refund_ledger::{RefundAttribution, RefundShareCents, load_receipt_refund_ledger};
use crate::AppState;
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, to_utc_primitive,
    write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{MAX_ID_LEN, optional_text, required_text};
use crate::money::{
    MoneyInput, cents_to_f64, json_value_to_cents, parse_money_cents, receipt_commission_cents,
};
use crate::permissions::{ActionKey, ViewKey};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use time::{OffsetDateTime, PrimitiveDateTime};
use tokio_postgres::{IsolationLevel, Transaction};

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

pub async fn record_invoice_refund(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<RecordInvoiceRefundRequest>,
) -> ApiResult<Json<RecordInvoiceRefundResponse>> {
    auth.require_view(ViewKey::Billing)?;
    auth.require_action(ActionKey::BillingPaymentRefund)?;

    let invoice_no = required_text(
        &payload.invoice_no,
        MAX_ID_LEN,
        "Invoice number is required.",
    )?;
    let requested_cents = parse_money_cents(&payload.amount)?;
    if requested_cents <= 0 {
        return Err(ApiError::BadRequest("Refund amount must be positive."));
    }
    let method = parse_external_payment_method(payload.method.as_deref())?;
    let reference = optional_text(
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
        // Older commissions were rounded in floating point, which can be one đồng off.
        let agrees = matches!((commission_cents - expected_existing_comm).abs(), 0 | 100);
        if next_base_cents < 0 || !agrees {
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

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
}
