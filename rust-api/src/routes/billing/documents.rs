use crate::AppState;
use crate::csv::{csv_cell, filename_part};
use crate::dates::vietnam_date_key;
use crate::error::ApiError;
use crate::labels::invoice_status_label;
use crate::money::{cents_text, cents_to_f64};
use crate::permissions::{APPOINTMENT_ACCESS_ROLES, AppRole, ViewKey, has_any_role};
use crate::session::AuthContext;
use axum::Json;
use axum::extract::{Path, State};
use axum::http::header::{
    CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE, HeaderValue, X_CONTENT_TYPE_OPTIONS,
};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use std::collections::HashMap;
use time::{OffsetDateTime, PrimitiveDateTime};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrintableInvoiceItem {
    pub description: String,
    pub service_code: Option<String>,
    pub amount: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrintablePayment {
    pub amount: f64,
    pub method: String,
    pub reference: Option<String>,
    pub paid_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrintableInvoice {
    pub source: &'static str,
    pub organization_name: String,
    pub id: String,
    pub patient: String,
    pub patient_id: String,
    pub clinic_id: String,
    pub clinic_name: String,
    pub clinic_city: String,
    pub patient_phone: Option<String>,
    pub patient_email: Option<String>,
    pub amount: f64,
    pub paid_amount: f64,
    pub status: &'static str,
    pub due: String,
    pub issued_at: String,
    pub items: Vec<PrintableInvoiceItem>,
    pub payments: Vec<PrintablePayment>,
}

pub async fn printable_invoice(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(invoice_no): Path<String>,
) -> Result<Json<PrintableInvoice>, ApiError> {
    auth.require_view(ViewKey::Billing)?;

    let invoice_no = invoice_no.trim();
    if invoice_no.is_empty() || invoice_no.len() > 128 {
        return Err(ApiError::NotFound);
    }

    let db = state.pool.get().await?;
    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let now = OffsetDateTime::now_utc();

    let row = if auth.session.role == AppRole::Patient {
        db.query_opt(
            r#"SELECT
                i."id",
                i."invoiceNo",
                i."patientId",
                p."fullName",
                p."phone",
                p."email",
                i."clinicId",
                c."name",
                c."city",
                round(i."amount" * 100)::bigint,
                round(i."paidAmount" * 100)::bigint,
                i."status"::text,
                i."dueDate",
                i."createdAt"
               FROM "Invoice" i
               JOIN "Patient" p ON p."id" = i."patientId"
               JOIN "Clinic" c ON c."id" = i."clinicId"
               WHERE i."invoiceNo" = $1
                 AND i."organizationId" = $2
                 AND p."organizationId" = $2
                 AND p."portalUserId" = $3
               LIMIT 1"#,
            &[&invoice_no, org_id, &auth.session.user_id],
        )
        .await?
    } else if has_any_role(auth.session.role_context(), APPOINTMENT_ACCESS_ROLES) {
        let window_from = crate::db::to_utc_primitive(now - time::Duration::days(30));
        let window_to = crate::db::to_utc_primitive(now + time::Duration::days(7));
        db.query_opt(
            r#"SELECT
                i."id",
                i."invoiceNo",
                i."patientId",
                p."fullName",
                p."phone",
                p."email",
                i."clinicId",
                c."name",
                c."city",
                round(i."amount" * 100)::bigint,
                round(i."paidAmount" * 100)::bigint,
                i."status"::text,
                i."dueDate",
                i."createdAt"
               FROM "Invoice" i
               JOIN "Patient" p ON p."id" = i."patientId"
               JOIN "Clinic" c ON c."id" = i."clinicId"
               WHERE i."invoiceNo" = $1
                 AND i."organizationId" = $2
                 AND p."organizationId" = $2
                 AND (
                     p."clinicId" = ANY($3)
                     OR EXISTS (
                         SELECT 1
                         FROM "Appointment" a
                         WHERE a."patientId" = p."id"
                           AND a."providerId" = $4
                           AND a."startsAt" >= $5
                           AND a."startsAt" <= $6
                           AND a."status" NOT IN (
                               'CANCELLED'::"AppointmentStatus",
                               'NO_SHOW'::"AppointmentStatus"
                           )
                     )
                     OR EXISTS (
                         SELECT 1
                         FROM "TreatmentService" ts
                         WHERE ts."patientId" = p."id"
                           AND ts."createdById" = $4
                     )
                 )
               LIMIT 1"#,
            &[
                &invoice_no,
                org_id,
                clinic_ids,
                &auth.session.user_id,
                &window_from,
                &window_to,
            ],
        )
        .await?
    } else {
        db.query_opt(
            r#"SELECT
                i."id",
                i."invoiceNo",
                i."patientId",
                p."fullName",
                p."phone",
                p."email",
                i."clinicId",
                c."name",
                c."city",
                round(i."amount" * 100)::bigint,
                round(i."paidAmount" * 100)::bigint,
                i."status"::text,
                i."dueDate",
                i."createdAt"
               FROM "Invoice" i
               JOIN "Patient" p ON p."id" = i."patientId"
               JOIN "Clinic" c ON c."id" = i."clinicId"
               WHERE i."invoiceNo" = $1
                 AND i."organizationId" = $2
                 AND p."organizationId" = $2
                 AND p."clinicId" = ANY($3)
               LIMIT 1"#,
            &[&invoice_no, org_id, clinic_ids],
        )
        .await?
    }
    .ok_or(ApiError::NotFound)?;

    let invoice_id: String = row.get(0);
    let item_rows = db
        .query(
            r#"SELECT
                ii."description",
                ts."serviceCode",
                round(ii."amount" * 100)::bigint
               FROM "InvoiceItem" ii
               LEFT JOIN "TreatmentService" ts ON ts."id" = ii."treatmentServiceId"
               WHERE ii."invoiceId" = $1
               ORDER BY ii."createdAt" ASC"#,
            &[&invoice_id],
        )
        .await?;

    let payment_rows = db
        .query(
            r#"SELECT
                round(pay."amount" * 100)::bigint,
                pay."method",
                pay."reference",
                pay."paidAt"
               FROM "Payment" pay
               WHERE pay."invoiceId" = $1
               ORDER BY pay."paidAt" ASC"#,
            &[&invoice_id],
        )
        .await?;

    let amount_cents: i64 = row.get(9);
    let paid_amount_cents: i64 = row.get(10);
    let status_raw: String = row.get(11);
    let due_date = row.get::<_, PrimitiveDateTime>(12).assume_utc();
    let created_at = row.get::<_, PrimitiveDateTime>(13).assume_utc();

    let items = item_rows
        .into_iter()
        .map(|item_row| PrintableInvoiceItem {
            description: item_row.get(0),
            service_code: item_row.get(1),
            amount: cents_to_f64(item_row.get(2)),
        })
        .collect();

    let payments = payment_rows
        .into_iter()
        .map(|pay_row| {
            let method: String = pay_row.get(1);
            let paid_at = pay_row.get::<_, PrimitiveDateTime>(3).assume_utc();
            PrintablePayment {
                amount: cents_to_f64(pay_row.get(0)),
                method: payment_method_label(&method).to_owned(),
                reference: pay_row.get(2),
                paid_at: vietnam_date_key(paid_at),
            }
        })
        .collect();

    Ok(Json(PrintableInvoice {
        source: "database",
        organization_name: auth.session.organization_name.clone(),
        id: row.get(1),
        patient: row.get(3),
        patient_id: row.get(2),
        clinic_id: row.get(6),
        clinic_name: row.get(7),
        clinic_city: row.get(8),
        patient_phone: row.get(4),
        patient_email: row.get(5),
        amount: cents_to_f64(amount_cents),
        paid_amount: cents_to_f64(paid_amount_cents),
        status: invoice_status_label(&status_raw, due_date, now),
        due: vietnam_date_key(due_date),
        issued_at: vietnam_date_key(created_at),
        items,
        payments,
    }))
}

pub async fn export_billing_csv(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Response, ApiError> {
    auth.require_view(ViewKey::Billing)?;

    let now = OffsetDateTime::now_utc();
    let generated_at = vietnam_date_key(now);
    let clinic_ids = &auth.accessible_clinic_ids;
    let org_id = &auth.session.organization_id;

    let mut clinic_map: HashMap<&str, (&str, &str)> =
        HashMap::with_capacity(auth.session.clinics.len());
    for clinic in &auth.session.clinics {
        clinic_map.insert(
            clinic.id.as_str(),
            (clinic.name.as_str(), clinic.city.as_str()),
        );
    }

    let invoice_rows = if clinic_ids.is_empty() {
        Vec::new()
    } else {
        let db = state.pool.get().await?;
        db.query(
            r#"SELECT
                i."invoiceNo",
                i."clinicId",
                p."fullName",
                i."dueDate",
                i."status"::text,
                round(i."amount" * 100)::bigint,
                round(i."paidAmount" * 100)::bigint
               FROM "Invoice" i
               JOIN "Patient" p ON p."id" = i."patientId"
               WHERE i."clinicId" = ANY($1)
                 AND p."organizationId" = $2
               ORDER BY i."dueDate" ASC"#,
            &[clinic_ids, org_id],
        )
        .await?
    };

    let mut csv_lines: Vec<String> = Vec::with_capacity(invoice_rows.len() + 1);
    csv_lines.push(
        [
            "invoice_no",
            "clinic",
            "city",
            "patient",
            "due_date",
            "status",
            "amount_vnd",
            "paid_vnd",
            "balance_vnd",
            "source",
            "exported_at",
        ]
        .into_iter()
        .map(csv_cell)
        .collect::<Vec<_>>()
        .join(","),
    );

    for row in invoice_rows {
        let invoice_no: String = row.get(0);
        let clinic_id: String = row.get(1);
        let patient_name: String = row.get(2);
        let due_date = row.get::<_, PrimitiveDateTime>(3).assume_utc();
        let status_raw: String = row.get(4);
        let amount_cents: i64 = row.get(5);
        let paid_cents: i64 = row.get(6);
        let balance_cents = amount_cents.saturating_sub(paid_cents);

        let (clinic_name, clinic_city) = clinic_map
            .get(clinic_id.as_str())
            .copied()
            .unwrap_or((clinic_id.as_str(), ""));
        let due_str = vietnam_date_key(due_date);
        let status = invoice_status_label(&status_raw, due_date, now);
        let amount_str = cents_text(amount_cents);
        let paid_str = cents_text(paid_cents);
        let balance_str = cents_text(balance_cents);

        let line = [
            invoice_no.as_str(),
            clinic_name,
            clinic_city,
            patient_name.as_str(),
            due_str.as_str(),
            status,
            amount_str.as_str(),
            paid_str.as_str(),
            balance_str.as_str(),
            "database",
            generated_at.as_str(),
        ]
        .into_iter()
        .map(csv_cell)
        .collect::<Vec<_>>()
        .join(",");
        csv_lines.push(line);
    }

    let body = format!("\u{FEFF}{}", csv_lines.join("\r\n"));
    let disposition = format!(
        "attachment; filename=\"codexmed-invoices-{}.csv\"",
        filename_part(&generated_at)
    );
    let disposition_header = HeaderValue::from_str(&disposition)
        .map_err(|err| ApiError::from_internal("billing_csv_disposition", err))?;

    Ok((
        [
            (
                CONTENT_TYPE,
                HeaderValue::from_static("text/csv; charset=utf-8"),
            ),
            (CONTENT_DISPOSITION, disposition_header),
            (CACHE_CONTROL, HeaderValue::from_static("no-store")),
            (X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
        ],
        body,
    )
        .into_response())
}

fn payment_method_label(method: &str) -> &str {
    match method {
        "cash" => "Cash",
        "card" => "Card",
        "bank_transfer" => "Bank transfer",
        "credit_balance" => "Credit balance",
        "service_receipt" => "Previous receipt",
        "portal_demo" => "Portal",
        "void_reversal" => "Invoice application reversed",
        "seed:opening_balance" => "Opening balance (sample)",
        "refund:cash" => "Cash refund",
        "refund:card" => "Card refund",
        "refund:bank_transfer" => "Bank transfer refund",
        other => other,
    }
}
