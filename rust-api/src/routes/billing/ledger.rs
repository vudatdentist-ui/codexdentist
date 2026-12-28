//! The invoice, receipt and payment rows that every money operation reads and writes.

use super::invoices::next_document_no;
use crate::db::{generate_id, lock_resources_ordered};
use crate::error::{ApiError, ApiResult};
use crate::session::AuthContext;
use time::PrimitiveDateTime;
use tokio_postgres::Transaction;

pub(super) struct InvoiceRef {
    pub(super) id: String,
    pub(super) patient_id: String,
}

pub(super) struct LockedInvoice {
    pub(super) clinic_id: String,
    pub(super) amount_cents: i64,
    pub(super) paid_cents: i64,
    pub(super) status: String,
}

/// Whose money it is and in which clinic.
#[derive(Clone, Copy)]
pub(super) struct Account<'a> {
    pub(super) organization_id: &'a str,
    pub(super) clinic_id: &'a str,
    pub(super) patient_id: &'a str,
}

pub(super) struct NewInvoice<'a> {
    pub(super) status: &'a str,
    pub(super) amount_cents: i64,
    pub(super) paid_cents: i64,
    pub(super) due_date: PrimitiveDateTime,
    pub(super) treatment_service_id: Option<&'a str>,
    pub(super) description: &'a str,
}

pub(super) struct CreatedInvoice {
    pub(super) id: String,
    pub(super) no: String,
    pub(super) item_id: String,
}

pub(super) struct NewReceipt<'a> {
    pub(super) amount_cents: i64,
    pub(super) allocated_cents: i64,
    pub(super) unallocated_cents: i64,
    pub(super) method: &'a str,
    pub(super) reference: Option<&'a str>,
    pub(super) note: &'a str,
    /// Names one press of the button; see [`find_repeated_receipt`].
    pub(super) request_key: Option<&'a str>,
}

/// A receipt that was already recorded for this request.
pub(super) struct RepeatedReceipt {
    pub(super) id: String,
    pub(super) no: String,
    pub(super) allocated_cents: i64,
    pub(super) unallocated_cents: i64,
}

/// Finds the receipt of a request that is sent again because its answer got lost. A key that
/// belongs to other money is refused.
pub(super) async fn find_repeated_receipt(
    tx: &Transaction<'_>,
    org_id: &str,
    patient_id: &str,
    request_key: Option<&str>,
    amount_cents: Option<i64>,
) -> ApiResult<Option<RepeatedReceipt>> {
    let Some(request_key) = request_key else {
        return Ok(None);
    };
    let Some(row) = tx
        .query_opt(
            r#"SELECT "id", "receiptNo", round("allocatedAmount" * 100)::bigint,
                      round("unallocatedAmount" * 100)::bigint, "patientId",
                      round("amount" * 100)::bigint, "method"
               FROM "Receipt"
               WHERE "organizationId" = $1 AND "requestKey" = $2"#,
            &[&org_id, &request_key],
        )
        .await?
    else {
        return Ok(None);
    };
    // Credit takes only what the treatment needs, so its receipt can be smaller than asked.
    let same_amount = row.get::<_, String>(6) == "credit_balance"
        || amount_cents.is_none_or(|cents| cents == row.get::<_, i64>(5));
    if row.get::<_, String>(4) != patient_id || !same_amount {
        return Err(ApiError::Conflict(
            "This request was already used for another receipt.",
        ));
    }
    Ok(Some(RepeatedReceipt {
        id: row.get(0),
        no: row.get(1),
        allocated_cents: row.get(2),
        unallocated_cents: row.get(3),
    }))
}

pub(super) struct CreatedReceipt {
    pub(super) id: String,
    pub(super) no: String,
}

pub(super) struct NewAllocation<'a> {
    pub(super) receipt_id: &'a str,
    pub(super) invoice_id: Option<&'a str>,
    pub(super) invoice_item_id: Option<&'a str>,
    pub(super) treatment_service_id: Option<&'a str>,
    pub(super) amount_cents: i64,
    pub(super) note: &'a str,
}

/// Finds what has to be locked. Amounts are read afterwards, with [`lock_invoice`].
pub(super) async fn find_invoice(
    tx: &Transaction<'_>,
    auth: &AuthContext,
    invoice_no: &str,
) -> ApiResult<InvoiceRef> {
    let row = tx
        .query_opt(
            r#"SELECT i."id", i."patientId"
               FROM "Invoice" i
               JOIN "Patient" p ON p."id" = i."patientId"
               WHERE i."invoiceNo" = $1
                 AND i."organizationId" = $2
                 AND i."clinicId" = ANY($3)
                 AND p."organizationId" = $2"#,
            &[
                &invoice_no,
                &auth.session.organization_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?
        .ok_or(ApiError::NotFound)?;
    Ok(InvoiceRef {
        id: row.get(0),
        patient_id: row.get(1),
    })
}

/// Reads an invoice and keeps it from changing until the transaction ends.
pub(super) async fn lock_invoice(
    tx: &Transaction<'_>,
    auth: &AuthContext,
    invoice_id: &str,
) -> ApiResult<LockedInvoice> {
    let row = tx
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
            &[
                &invoice_id,
                &auth.session.organization_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?
        .ok_or(ApiError::NotFound)?;
    Ok(LockedInvoice {
        clinic_id: row.get(0),
        amount_cents: row.get(1),
        paid_cents: row.get(2),
        status: row.get(3),
    })
}

/// Locks the patient, the invoice and the receipts it was paid from.
pub(super) async fn lock_invoice_and_receipts(
    tx: &Transaction<'_>,
    invoice: &InvoiceRef,
) -> ApiResult<()> {
    let receipt_ids: Vec<String> = tx
        .query(
            r#"SELECT DISTINCT "receiptId"
               FROM "ReceiptAllocation"
               WHERE "invoiceId" = $1
               ORDER BY "receiptId" ASC"#,
            &[&invoice.id],
        )
        .await?
        .iter()
        .map(|row| row.get(0))
        .collect();

    let mut keys: Vec<(&str, &str)> = vec![
        ("patient", invoice.patient_id.as_str()),
        ("invoice", invoice.id.as_str()),
    ];
    keys.extend(receipt_ids.iter().map(|id| ("receipt", id.as_str())));
    lock_resources_ordered(tx, &keys).await?;
    Ok(())
}

/// The only line of an invoice and the treatment it charges for. Money paid on the invoice is
/// money collected for that treatment.
pub(super) async fn sole_line(
    tx: &Transaction<'_>,
    invoice_id: &str,
) -> ApiResult<Option<(String, String)>> {
    let rows = tx
        .query(
            r#"SELECT "id", "treatmentServiceId" FROM "InvoiceItem" WHERE "invoiceId" = $1 LIMIT 2"#,
            &[&invoice_id],
        )
        .await?;
    Ok(match rows.as_slice() {
        [only] => only.get::<_, Option<String>>(1).map(|id| (only.get(0), id)),
        _ => None,
    })
}

/// An invoice of a treatment that money was given back on.
pub(super) struct ReopenedInvoice {
    pub(super) id: String,
    pub(super) no: String,
    pub(super) item_id: String,
    pub(super) amount_cents: i64,
    pub(super) paid_cents: i64,
}

/// The treatment's invoices that are not fully paid, oldest first.
pub(super) async fn lock_unpaid_service_invoices(
    tx: &Transaction<'_>,
    org_id: &str,
    service_id: &str,
) -> ApiResult<Vec<ReopenedInvoice>> {
    let rows = tx
        .query(
            r#"SELECT i."id", i."invoiceNo", ii."id",
                      round(i."amount" * 100)::bigint, round(i."paidAmount" * 100)::bigint
               FROM "Invoice" i
               JOIN "InvoiceItem" ii ON ii."invoiceId" = i."id" AND ii."treatmentServiceId" = $1
               WHERE i."organizationId" = $2
                 AND i."status" <> 'VOID'::"InvoiceStatus"
                 AND i."paidAmount" < i."amount"
                 AND NOT EXISTS (
                     SELECT 1 FROM "InvoiceItem" other
                     WHERE other."invoiceId" = i."id" AND other."id" <> ii."id"
                 )
               ORDER BY i."createdAt", i."id"
               FOR UPDATE OF i"#,
            &[&service_id, &org_id],
        )
        .await?;
    Ok(rows
        .iter()
        .map(|row| ReopenedInvoice {
            id: row.get(0),
            no: row.get(1),
            item_id: row.get(2),
            amount_cents: row.get(3),
            paid_cents: row.get(4),
        })
        .collect())
}

/// Creates an invoice with its single line.
pub(super) async fn insert_invoice(
    tx: &Transaction<'_>,
    account: Account<'_>,
    invoice: NewInvoice<'_>,
    now: PrimitiveDateTime,
) -> ApiResult<CreatedInvoice> {
    let no = next_document_no(tx, account.organization_id, "INV", now).await?;
    let id = generate_id("inv_")?;
    let item_id = generate_id("invi_")?;

    tx.execute(
        r#"INSERT INTO "Invoice" (
               "id", "organizationId", "clinicId", "patientId", "invoiceNo",
               "status", "amount", "paidAmount", "dueDate", "createdAt", "updatedAt"
           )
           VALUES (
               $1, $2, $3, $4, $5,
               $6::text::"InvoiceStatus", $7::bigint / 100.0, $8::bigint / 100.0, $9, $10, $10
           )"#,
        &[
            &id,
            &account.organization_id,
            &account.clinic_id,
            &account.patient_id,
            &no,
            &invoice.status,
            &invoice.amount_cents,
            &invoice.paid_cents,
            &invoice.due_date,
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
            &account.organization_id,
            &account.clinic_id,
            &account.patient_id,
            &id,
            &invoice.treatment_service_id,
            &invoice.description,
            &invoice.amount_cents,
            &now,
        ],
    )
    .await?;

    Ok(CreatedInvoice { id, no, item_id })
}

pub(super) async fn insert_receipt(
    tx: &Transaction<'_>,
    account: Account<'_>,
    receipt: NewReceipt<'_>,
    now: PrimitiveDateTime,
) -> ApiResult<CreatedReceipt> {
    let no = next_document_no(tx, account.organization_id, "RCT", now).await?;
    let id = generate_id("rct_")?;
    tx.execute(
        r#"INSERT INTO "Receipt" (
               "id", "organizationId", "clinicId", "patientId", "receiptNo",
               "amount", "allocatedAmount", "unallocatedAmount", "method", "reference", "note",
               "receivedAt", "createdAt", "updatedAt", "requestKey"
           )
           VALUES (
               $1, $2, $3, $4, $5,
               $6::bigint / 100.0, $7::bigint / 100.0, $8::bigint / 100.0, $9, $10, $11,
               $12, $12, $12, $13
           )"#,
        &[
            &id,
            &account.organization_id,
            &account.clinic_id,
            &account.patient_id,
            &no,
            &receipt.amount_cents,
            &receipt.allocated_cents,
            &receipt.unallocated_cents,
            &receipt.method,
            &receipt.reference,
            &receipt.note,
            &now,
            &receipt.request_key,
        ],
    )
    .await?;
    Ok(CreatedReceipt { id, no })
}

pub(super) async fn insert_allocation(
    tx: &Transaction<'_>,
    account: Account<'_>,
    allocation: NewAllocation<'_>,
    now: PrimitiveDateTime,
) -> ApiResult<()> {
    let id = generate_id("ral_")?;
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
            &id,
            &account.organization_id,
            &account.clinic_id,
            &account.patient_id,
            &allocation.receipt_id,
            &allocation.invoice_id,
            &allocation.invoice_item_id,
            &allocation.treatment_service_id,
            &allocation.amount_cents,
            &allocation.note,
            &now,
        ],
    )
    .await?;
    Ok(())
}

/// Adds to the invoice's payment history; refunds and reversals are negative.
pub(super) async fn insert_payment(
    tx: &Transaction<'_>,
    invoice_id: &str,
    amount_cents: i64,
    method: &str,
    reference: Option<&str>,
    now: PrimitiveDateTime,
) -> ApiResult<String> {
    let id = generate_id("pay_")?;
    tx.execute(
        r#"INSERT INTO "Payment" ("id", "invoiceId", "amount", "method", "reference", "paidAt")
           VALUES ($1, $2, $3::bigint / 100.0, $4, $5, $6)"#,
        &[&id, &invoice_id, &amount_cents, &method, &reference, &now],
    )
    .await?;
    Ok(id)
}

pub(super) async fn set_invoice_paid(
    tx: &Transaction<'_>,
    invoice_id: &str,
    paid_cents: i64,
    status: &str,
    now: PrimitiveDateTime,
) -> ApiResult<()> {
    tx.execute(
        r#"UPDATE "Invoice"
           SET "paidAmount" = $1::bigint / 100.0,
               "status" = $2::text::"InvoiceStatus",
               "updatedAt" = $3
           WHERE "id" = $4"#,
        &[&paid_cents, &status, &now, &invoice_id],
    )
    .await?;
    Ok(())
}

pub(super) fn invoice_status(paid_cents: i64, amount_cents: i64) -> &'static str {
    if paid_cents >= amount_cents {
        "PAID"
    } else if paid_cents > 0 {
        "PARTIAL"
    } else {
        "OPEN"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_invoice_is_paid_once_nothing_is_left() {
        assert_eq!(invoice_status(0, 100), "OPEN");
        assert_eq!(invoice_status(1, 100), "PARTIAL");
        assert_eq!(invoice_status(100, 100), "PAID");
        assert_eq!(invoice_status(0, 0), "PAID");
    }
}
