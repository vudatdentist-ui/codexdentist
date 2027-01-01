//! Parts of "what the patient still owes" that every screen must count the same way.
use std::collections::HashMap;

use crate::error::ApiResult;
use crate::money::cents_to_f64;

/// Money handed back to patients, by the day it was handed back. Takes the organization, the
/// clinics and the first and last moment; gives the clinic, the amount, the time, the patient,
/// the invoice number, the method and the payment id.
pub const CASH_REFUNDS: &str = r#"SELECT i."clinicId", (-pay."amount")::double precision,
       pay."paidAt", i."patientId", i."invoiceNo", replace(pay."method", 'refund:', '') AS method, pay."id"
FROM "Payment" pay
JOIN "Invoice" i ON i."id" = pay."invoiceId"
WHERE i."organizationId" = $1
  AND i."clinicId" = ANY($2)
  AND pay."amount" < 0
  AND pay."method" <> 'void_reversal'
  AND pay."paidAt" >= $3
  AND pay."paidAt" <= $4"#;

const SERVICE_REFUNDS: &str = r#"SELECT ii."treatmentServiceId",
                  round(SUM((-p."amount") * ii."amount" / NULLIF(i."amount", 0)) * 100)::bigint
           FROM "InvoiceItem" ii
           JOIN "Invoice" i ON i."id" = ii."invoiceId"
           JOIN "Payment" p ON p."invoiceId" = i."id"
            AND p."amount" < 0 AND p."method" <> 'void_reversal'
           WHERE ii."treatmentServiceId" = ANY($1)
           GROUP BY ii."treatmentServiceId""#;

/// Money given back for each treatment, in cents. A voided invoice is not a refund: what was
/// collected stays with the treatment.
pub async fn load_service_refunds(
    db: &deadpool_postgres::Client,
    service_ids: &[String],
) -> ApiResult<HashMap<String, i64>> {
    let rows = db.query(SERVICE_REFUNDS, &[&service_ids]).await?;
    Ok(rows
        .into_iter()
        .filter_map(|row| Some((row.get(0), row.get::<_, Option<i64>>(1)?)))
        .collect())
}

/// The same figure for one treatment, inside the transaction that records money for it.
pub(super) async fn service_refund_cents(
    tx: &tokio_postgres::Transaction<'_>,
    service_id: &str,
) -> ApiResult<i64> {
    let row = tx.query_opt(SERVICE_REFUNDS, &[&vec![service_id]]).await?;
    Ok(row
        .and_then(|row| row.get::<_, Option<i64>>(1))
        .unwrap_or(0))
}

/// Unpaid part of the invoices that belong to no treatment, in cents, by patient. The other
/// invoices are already counted through their treatment.
pub async fn load_standalone_invoice_due(
    db: &deadpool_postgres::Client,
    org_id: &str,
    clinic_ids: &[String],
    patient_ids: &[String],
) -> ApiResult<HashMap<String, i64>> {
    let rows = db
        .query(
            r#"SELECT i."patientId",
                  round(SUM(GREATEST(i."amount" - GREATEST(i."paidAmount", 0), 0)) * 100)::bigint
           FROM "Invoice" i
           WHERE i."organizationId" = $1
             AND i."clinicId" = ANY($2)
             AND i."patientId" = ANY($3)
             AND i."status" NOT IN ('PAID', 'VOID')
             AND NOT EXISTS (
                 SELECT 1 FROM "InvoiceItem" ii
                 WHERE ii."invoiceId" = i."id" AND ii."treatmentServiceId" IS NOT NULL
             )
           GROUP BY i."patientId""#,
            &[&org_id, &clinic_ids, &patient_ids],
        )
        .await?;
    Ok(rows
        .into_iter()
        .map(|row| (row.get(0), row.get(1)))
        .collect())
}

struct ServiceBillingRow {
    final_price: f64,
    status: String,
    current_progress_percent: f64,
    collected_amount: f64,
    credit_allocated_amount: f64,
}

/// What each patient owes today, by patient: treatments under way less what was kept for them, plus
/// open invoices that belong to no treatment. The one figure behind every "amount due".
pub async fn load_amounts_due(
    db: &deadpool_postgres::Client,
    org_id: &str,
    clinic_ids: &[String],
    patient_ids: &[String],
) -> ApiResult<HashMap<String, f64>> {
    if patient_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let service_rows = db
        .query(
            r#"SELECT
                ts."patientId",
                ts."finalPrice"::double precision,
                ts."status"::text,
                ts."currentProgressPercent"::double precision,
                GREATEST(
                    COALESCE(SUM(CASE WHEN r."method" <> 'credit_balance' THEN ra."amount" ELSE 0 END), 0)
                    - COALESCE((
                        SELECT SUM((-p."amount") * ii."amount" / NULLIF(i."amount", 0))
                        FROM "InvoiceItem" ii
                        JOIN "Invoice" i ON i."id" = ii."invoiceId"
                        JOIN "Payment" p ON p."invoiceId" = i."id" AND p."amount" < 0
                         AND p."method" <> 'void_reversal'
                        WHERE ii."treatmentServiceId" = ts."id"
                    ), 0),
                    0
                )::double precision,
                COALESCE(
                    SUM(
                        CASE
                            WHEN r."method" = 'credit_balance' THEN ra."amount"
                            ELSE 0
                        END
                    ),
                    0
                )::double precision
               FROM "TreatmentService" ts
               LEFT JOIN "ReceiptAllocation" ra
                 ON ra."treatmentServiceId" = ts."id"
                AND ra."organizationId" = $1
                AND ra."clinicId" = ANY($2)
               LEFT JOIN "Receipt" r ON r."id" = ra."receiptId"
               WHERE ts."organizationId" = $1
                 AND ts."clinicId" = ANY($2)
                 AND ts."patientId" = ANY($3)
               GROUP BY
                 ts."id",
                 ts."patientId",
                 ts."finalPrice",
                 ts."status",
                 ts."currentProgressPercent""#,
            &[&org_id, &clinic_ids, &patient_ids],
        )
        .await?;

    let mut services_by_patient: HashMap<String, Vec<ServiceBillingRow>> = HashMap::new();
    for row in service_rows {
        let pid: String = row.get(0);
        let item = ServiceBillingRow {
            final_price: row.get(1),
            status: row.get(2),
            current_progress_percent: row.get(3),
            collected_amount: row.get(4),
            credit_allocated_amount: row.get(5),
        };
        services_by_patient.entry(pid).or_default().push(item);
    }

    let mut computed = HashMap::with_capacity(services_by_patient.len());
    for (pid, rows) in services_by_patient {
        computed.insert(pid, compute_patient_due_amount(&rows));
    }
    let standalone = load_standalone_invoice_due(db, org_id, clinic_ids, patient_ids).await?;
    for (pid, due_cents) in standalone {
        *computed.entry(pid).or_insert(0.0) += cents_to_f64(due_cents);
    }
    Ok(computed)
}

fn compute_patient_due_amount(services: &[ServiceBillingRow]) -> f64 {
    let mut minimum_due_amount = 0.0;
    let mut paid_amount = 0.0;

    for service in services {
        if service.status != "CANCELLED" && service.current_progress_percent > 0.0 {
            minimum_due_amount += service.final_price;
        }
        let collected = service.collected_amount.max(0.0);
        let credit = service.credit_allocated_amount.max(0.0);
        let applied = collected + credit;
        paid_amount += applied.min(service.final_price);
    }

    (minimum_due_amount - paid_amount).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_patient_due_amount_matches_billing_calculations() {
        let rows = vec![
            ServiceBillingRow {
                final_price: 1_000_000.0,
                status: "IN_PROGRESS".to_owned(),
                current_progress_percent: 50.0,
                collected_amount: 300_000.0,
                credit_allocated_amount: 100_000.0,
            },
            ServiceBillingRow {
                final_price: 500_000.0,
                status: "PLANNED".to_owned(),
                current_progress_percent: 0.0,
                collected_amount: 200_000.0,
                credit_allocated_amount: 0.0,
            },
            ServiceBillingRow {
                final_price: 800_000.0,
                status: "CANCELLED".to_owned(),
                current_progress_percent: 50.0,
                collected_amount: 0.0,
                credit_allocated_amount: 0.0,
            },
        ];
        assert!((compute_patient_due_amount(&rows) - 400_000.0).abs() < 0.001);
    }
}
