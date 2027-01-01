//! Parts of "what the patient still owes" that every screen must count the same way.
use std::collections::HashMap;

use crate::error::ApiResult;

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
