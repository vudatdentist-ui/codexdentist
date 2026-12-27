//! Parts of "what the patient still owes" that every screen must count the same way.
use std::collections::HashMap;

use crate::error::ApiResult;

/// Money given back for each treatment, in cents. A voided invoice is not a refund: what was
/// collected stays with the treatment.
pub async fn load_service_refunds(
    db: &deadpool_postgres::Client,
    service_ids: &[String],
) -> ApiResult<HashMap<String, i64>> {
    let rows = db
        .query(
            r#"SELECT ii."treatmentServiceId",
                  round(SUM((-p."amount") * ii."amount" / NULLIF(i."amount", 0)) * 100)::bigint
           FROM "InvoiceItem" ii
           JOIN "Invoice" i ON i."id" = ii."invoiceId"
           JOIN "Payment" p ON p."invoiceId" = i."id"
            AND p."amount" < 0 AND p."method" <> 'void_reversal'
           WHERE ii."treatmentServiceId" = ANY($1)
           GROUP BY ii."treatmentServiceId""#,
            &[&service_ids],
        )
        .await?;
    Ok(rows
        .into_iter()
        .filter_map(|row| Some((row.get(0), row.get::<_, Option<i64>>(1)?)))
        .collect())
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
