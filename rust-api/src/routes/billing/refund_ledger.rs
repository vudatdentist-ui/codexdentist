use crate::error::{ApiError, ApiResult};
use crate::money::json_value_to_cents;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use tokio_postgres::Transaction;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RefundShareCents {
    pub(super) receipt_id: String,
    pub(super) amount_cents: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RefundAttribution {
    pub(super) refund_shares: Vec<RefundShareCents>,
    pub(super) receipt_gross_bases: Vec<RefundShareCents>,
}

#[derive(Debug, Default)]
pub(crate) struct RefundLedger {
    pub(crate) by_invoice: HashMap<String, HashMap<String, i64>>,
    pub(crate) by_receipt: HashMap<String, i64>,
    pub(crate) gross_bases: HashMap<String, i64>,
}

pub(super) async fn load_commission_basis_snapshots(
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

/// What was given back of each receipt. The refunds of the receipts and of the related invoices
/// must add up to the payments, or nothing is answered.
pub(crate) async fn load_receipt_refund_ledger(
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use serde_json::json;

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
