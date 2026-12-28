use super::due::service_refund_cents;
use super::ledger::{
    Account, NewInvoice, find_invoice, insert_invoice, insert_payment, lock_invoice,
};
use crate::AppState;
use crate::dates::end_of_day_or;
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
use time::{Duration, OffsetDateTime, PrimitiveDateTime};
use tokio_postgres::Transaction;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateInvoiceRequest {
    pub patient_id: String,
    pub amount: MoneyInput,
    pub due_date: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateInvoiceResponse {
    pub ok: bool,
    pub invoice_id: String,
    pub invoice_no: String,
    pub patient_id: String,
    pub amount: f64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueServiceInvoiceRequest {
    pub treatment_service_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueServiceInvoiceResponse {
    pub ok: bool,
    pub invoice_id: String,
    pub invoice_no: String,
    pub patient_id: String,
    pub amount: f64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdjustInvoiceAmountRequest {
    pub invoice_no: String,
    pub amount: MoneyInput,
    pub reason: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdjustInvoiceAmountResponse {
    pub ok: bool,
    pub invoice_no: String,
    pub patient_id: String,
    pub previous_amount: f64,
    pub amount: f64,
}

pub async fn create_invoice(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateInvoiceRequest>,
) -> ApiResult<(StatusCode, Json<CreateInvoiceResponse>)> {
    auth.require_view(ViewKey::Billing)?;
    auth.require_action(ActionKey::BillingInvoiceCreate)?;

    let patient_id = required_text(&payload.patient_id, MAX_ID_LEN, "Patient ID is required.")?;
    let amount_cents = parse_money_cents(&payload.amount)?;
    if amount_cents <= 0 {
        return Err(ApiError::BadRequest("Invoice amount must be positive."));
    }

    let now_utc = OffsetDateTime::now_utc();
    let due_date_utc = end_of_day_or(
        payload.due_date.as_deref(),
        now_utc + Duration::days(7),
        "Invalid date value.",
    )?;

    let org_id = &auth.session.organization_id;
    let accessible_clinics = &auth.accessible_clinic_ids;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(now_utc);
    let due_date = to_utc_primitive(due_date_utc);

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

    let account = Account {
        organization_id: org_id,
        clinic_id: &clinic_id,
        patient_id: &patient_id,
    };
    let invoice = insert_invoice(
        &tx,
        account,
        NewInvoice {
            status: "OPEN",
            amount_cents,
            paid_cents: 0,
            due_date,
            treatment_service_id: None,
            description: "Manual patient invoice",
        },
        now,
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: database_actor_id(&auth.session.user_id),
            action: "invoice.created",
            entity_type: "Invoice",
            entity_id: Some(&invoice.id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "invoiceNo": invoice.no,
                "patientId": patient_id,
                "amount": cents_to_f64(amount_cents),
                "source": "manual",
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(CreateInvoiceResponse {
            ok: true,
            invoice_id: invoice.id,
            invoice_no: invoice.no,
            patient_id,
            amount: cents_to_f64(amount_cents),
        }),
    ))
}

pub async fn issue_service_invoice(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<IssueServiceInvoiceRequest>,
) -> ApiResult<(StatusCode, Json<IssueServiceInvoiceResponse>)> {
    auth.require_view(ViewKey::Billing)?;
    auth.require_action(ActionKey::BillingInvoiceIssue)?;

    let treatment_service_id = required_text(
        &payload.treatment_service_id,
        MAX_ID_LEN,
        "Treatment service ID is required.",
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

    let snapshot =
        load_scoped_service_snapshot(&tx, org_id, accessible_clinics, &treatment_service_id)
            .await?
            .ok_or(ApiError::NotFound)?;

    let invoice_cents = snapshot
        .uninvoiced_allocated_cents
        .min(snapshot.remaining_invoice_cents);
    if invoice_cents <= 0 {
        return Err(ApiError::Conflict(
            "No invoiceable collected amount remaining for this service.",
        ));
    }

    let account = Account {
        organization_id: org_id,
        clinic_id: &snapshot.clinic_id,
        patient_id: &snapshot.patient_id,
    };
    let description = service_invoice_description(
        &snapshot.service_code,
        &snapshot.service_name,
        snapshot.target_summary.as_deref(),
        &snapshot.teeth,
    );
    let invoice = insert_invoice(
        &tx,
        account,
        NewInvoice {
            status: "PAID",
            amount_cents: invoice_cents,
            paid_cents: invoice_cents,
            due_date: now,
            treatment_service_id: Some(&snapshot.id),
            description: &description,
        },
        now,
    )
    .await?;

    if !snapshot.unlinked_allocation_ids.is_empty() {
        tx.execute(
            r#"UPDATE "ReceiptAllocation"
               SET "invoiceId" = $1,
                   "invoiceItemId" = $2,
                   "updatedAt" = $3
               WHERE "id" = ANY($4)
                 AND "organizationId" = $5
                 AND "invoiceId" IS NULL"#,
            &[
                &invoice.id,
                &invoice.item_id,
                &now,
                &snapshot.unlinked_allocation_ids,
                org_id,
            ],
        )
        .await?;
    }

    insert_payment(
        &tx,
        &invoice.id,
        invoice_cents,
        "service_receipt",
        Some(&snapshot.service_code),
        now,
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: database_actor_id(&auth.session.user_id),
            action: "service.invoice_issued",
            entity_type: "Invoice",
            entity_id: Some(&invoice.id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "invoiceNo": invoice.no,
                "treatmentServiceId": snapshot.id,
                "serviceCode": snapshot.service_code,
                "amount": cents_to_f64(invoice_cents),
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(IssueServiceInvoiceResponse {
            ok: true,
            invoice_id: invoice.id,
            invoice_no: invoice.no,
            patient_id: snapshot.patient_id,
            amount: cents_to_f64(invoice_cents),
        }),
    ))
}

pub async fn adjust_invoice_amount(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<AdjustInvoiceAmountRequest>,
) -> ApiResult<Json<AdjustInvoiceAmountResponse>> {
    auth.require_view(ViewKey::Billing)?;
    auth.require_action(ActionKey::BillingInvoiceVoid)?;

    let invoice_no = required_text(
        &payload.invoice_no,
        MAX_ID_LEN,
        "Invoice number is required.",
    )?;
    let amount_cents = parse_money_cents(&payload.amount)?;
    if amount_cents <= 0 {
        return Err(ApiError::BadRequest("Invoice amount must be positive."));
    }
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

    let items = tx
        .query(
            r#"SELECT "id", round("quantity" * 100)::bigint
               FROM "InvoiceItem"
               WHERE "invoiceId" = $1
               ORDER BY "createdAt" ASC
               FOR UPDATE"#,
            &[&invoice.id],
        )
        .await?;
    let has_payments_or_allocs: bool = tx
        .query_one(
            r#"SELECT
                EXISTS(SELECT 1 FROM "Payment" WHERE "invoiceId" = $1)
                OR EXISTS(SELECT 1 FROM "ReceiptAllocation" WHERE "invoiceId" = $1)"#,
            &[&invoice.id],
        )
        .await?
        .get(0);

    let first_item = items.first();
    let single_unit_item =
        items.len() == 1 && first_item.is_some_and(|row| row.get::<_, i64>(1) == 100);

    if !single_unit_item || current.paid_cents != 0 || has_payments_or_allocs {
        return Err(ApiError::Conflict(
            "Invoice amount cannot be adjusted after payments or allocations exist.",
        ));
    }

    let Some(item_row) = first_item else {
        return Err(ApiError::Conflict(
            "Invoice amount cannot be adjusted without a single line item.",
        ));
    };
    let item_id: String = item_row.get(0);

    tx.execute(
        r#"UPDATE "Invoice"
           SET "amount" = $1::bigint / 100.0,
               "paidAmount" = 0,
               "status" = 'OPEN'::"InvoiceStatus",
               "updatedAt" = $2
           WHERE "id" = $3"#,
        &[&amount_cents, &now, &invoice.id],
    )
    .await?;

    tx.execute(
        r#"UPDATE "InvoiceItem"
           SET "unitPrice" = $1::bigint / 100.0,
               "amount" = $1::bigint / 100.0,
               "updatedAt" = $2
           WHERE "id" = $3"#,
        &[&amount_cents, &now, &item_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: database_actor_id(&auth.session.user_id),
            action: "invoice.amount_adjusted",
            entity_type: "Invoice",
            entity_id: Some(&invoice.id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "invoiceNo": invoice_no,
                "previousAmount": cents_to_f64(current.amount_cents),
                "amount": cents_to_f64(amount_cents),
                "reason": reason,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(AdjustInvoiceAmountResponse {
        ok: true,
        invoice_no,
        patient_id: invoice.patient_id,
        previous_amount: cents_to_f64(current.amount_cents),
        amount: cents_to_f64(amount_cents),
    }))
}

pub(super) struct ScopedServiceSnapshot {
    pub(super) id: String,
    pub(super) clinic_id: String,
    pub(super) patient_id: String,
    pub(super) service_code: String,
    pub(super) service_name: String,
    pub(super) target_summary: Option<String>,
    pub(super) teeth: Vec<String>,
    pub(super) remaining_collection_cents: i64,
    pub(super) remaining_invoice_cents: i64,
    pub(super) uninvoiced_allocated_cents: i64,
    pub(super) unlinked_allocation_ids: Vec<String>,
}

pub(super) async fn load_scoped_service_snapshot(
    tx: &Transaction<'_>,
    org_id: &str,
    accessible_clinics: &[String],
    service_id: &str,
) -> ApiResult<Option<ScopedServiceSnapshot>> {
    let Some(row) = tx
        .query_opt(
            r#"SELECT
                "id", "clinicId", "patientId", "serviceCode", "serviceName",
                "targetSummary", COALESCE("teeth", ARRAY[]::text[]), round("finalPrice" * 100)::bigint
               FROM "TreatmentService"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)
               FOR UPDATE"#,
            &[&service_id, &org_id, &accessible_clinics],
        )
        .await?
    else {
        return Ok(None);
    };

    let final_price_cents: i64 = row.get(7);

    let alloc_rows = tx
        .query(
            r#"SELECT "id", round("amount" * 100)::bigint, "invoiceId"
               FROM "ReceiptAllocation"
               WHERE "treatmentServiceId" = $1
                 AND "organizationId" = $2"#,
            &[&service_id, &org_id],
        )
        .await?;

    let mut collected_cents: i64 = 0;
    let mut uninvoiced_allocated_cents: i64 = 0;
    let mut unlinked_allocation_ids: Vec<String> = Vec::new();
    for alloc in alloc_rows {
        let alloc_id: String = alloc.get(0);
        let amt: i64 = alloc.get(1);
        let inv_id: Option<String> = alloc.get(2);
        collected_cents = collected_cents.saturating_add(amt);
        if inv_id.is_none() {
            uninvoiced_allocated_cents = uninvoiced_allocated_cents.saturating_add(amt);
            unlinked_allocation_ids.push(alloc_id);
        }
    }

    let invoiced_cents: i64 = tx
        .query_one(
            r#"SELECT COALESCE(round(SUM(ii."amount") * 100), 0)::bigint
               FROM "InvoiceItem" ii
               JOIN "Invoice" i ON i."id" = ii."invoiceId"
               WHERE ii."treatmentServiceId" = $1
                 AND ii."organizationId" = $2
                 AND i."status" <> 'VOID'::"InvoiceStatus""#,
            &[&service_id, &org_id],
        )
        .await?
        .get(0);

    // Money given back is owed again.
    let refunded_cents = service_refund_cents(tx, service_id).await?;

    Ok(Some(ScopedServiceSnapshot {
        id: row.get(0),
        clinic_id: row.get(1),
        patient_id: row.get(2),
        service_code: row.get(3),
        service_name: row.get(4),
        target_summary: row.get(5),
        teeth: row.get(6),
        remaining_collection_cents: (final_price_cents - collected_cents + refunded_cents).max(0),
        remaining_invoice_cents: (final_price_cents - invoiced_cents).max(0),
        uninvoiced_allocated_cents,
        unlinked_allocation_ids,
    }))
}

pub(super) async fn next_document_no(
    tx: &Transaction<'_>,
    org_id: &str,
    doc_type: &str,
    now: PrimitiveDateTime,
) -> ApiResult<String> {
    let seq_id = generate_id("seq_")?;
    let row = tx
        .query_one(
            r#"INSERT INTO "DocumentSequence" (
                   "id", "organizationId", "clinicId", "scopeKey", "type", "year",
                   "currentValue", "createdAt", "updatedAt"
               )
               VALUES (
                   $1,
                   $2,
                   NULL,
                   'organization',
                   $3,
                   EXTRACT(YEAR FROM ($4::timestamp AT TIME ZONE 'UTC') AT TIME ZONE 'Asia/Ho_Chi_Minh')::int,
                   CASE
                       WHEN $3 = 'INV' THEN 2401 + (SELECT COUNT(*)::int FROM "Invoice" WHERE "organizationId" = $2)
                       WHEN $3 = 'PP' THEN 2601 + (SELECT COUNT(*)::int FROM "PaymentPlan" WHERE "organizationId" = $2)
                       ELSE 1001 + (SELECT COUNT(*)::int FROM "Receipt" WHERE "organizationId" = $2)
                   END,
                   $4,
                   $4
               )
               ON CONFLICT ("organizationId", "scopeKey", "type", "year") DO UPDATE
               SET "currentValue" = GREATEST("DocumentSequence"."currentValue" + 1, EXCLUDED."currentValue"),
                   "updatedAt" = $4
               RETURNING "year", "currentValue""#,
            &[&seq_id, &org_id, &doc_type, &now],
        )
        .await?;

    let year: i32 = row.get(0);
    let current_value: i32 = row.get(1);
    Ok(format!("{doc_type}-{year}-{current_value:06}"))
}

pub(super) fn service_invoice_description(
    service_code: &str,
    service_name: &str,
    target_summary: Option<&str>,
    teeth: &[String],
) -> String {
    let target = if !teeth.is_empty() {
        Some(teeth.join(", "))
    } else {
        target_summary
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    match target {
        Some(t) => format!("{service_code} - {service_name} - {t}"),
        None => format!("{service_code} - {service_name}"),
    }
}
