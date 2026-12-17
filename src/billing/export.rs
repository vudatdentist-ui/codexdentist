use crate::{
    Failure, HeaderMap, IntoResponse, Pool, Response, Result, State, auth, csv_export::cell,
};
use axum::body::Body;
use futures_util::{StreamExt, stream};
use tokio::sync::Semaphore;

static EXPORTS: Semaphore = Semaphore::const_new(2);
const HEADER:&[u8]=b"\xef\xbb\xbfinvoice_no,clinic,city,patient,due_date,status,amount_vnd,paid_vnd,balance_vnd,source,exported_at\r\n";

// A single statement keeps every row on the same snapshot, independent of UI pagination.
const INVOICES: &str = r#"SELECT i."invoiceNo", c.name, c.city, p."fullName",
    to_char(i."dueDate"+interval '7 hours','YYYY-MM-DD'),
    {status},
    trim_scale(i.amount)::text,trim_scale(i."paidAmount")::text,
    trim_scale(i.amount-i."paidAmount")::text,'database'::text,$3::text
    FROM "Invoice" i
    JOIN "Patient" p ON p.id=i."patientId" AND p."organizationId"=$1 AND p."clinicId"=$2
    JOIN "Clinic" c ON c.id=i."clinicId" AND c."organizationId"=$1 AND c.active
    WHERE i."organizationId"=$1 AND i."clinicId"=$2
    ORDER BY i."createdAt" DESC,i.id"#;

pub async fn invoices(State(pool): State<Pool>, headers: HeaderMap) -> Result<Response> {
    let db = pool.get().await?;
    let actor = auth::actor(&db, &headers).await?;
    if !actor.billing() {
        return Err(Failure::Forbidden);
    }
    let permit = EXPORTS.try_acquire().map_err(|_| Failure::Busy)?;
    let date: String = db
        .query_one(
            r#"INSERT INTO "AuditLog"(id,"organizationId","actorId",action,"entityType","entityId")
        VALUES($1,$2,$3,'billing.invoice_export_requested','Clinic',$4)
        RETURNING to_char(now() AT TIME ZONE 'Asia/Ho_Chi_Minh','YYYY-MM-DD')"#,
            &[&auth::id()?, &actor.org, &actor.user, &actor.clinic],
        )
        .await?
        .get(0);
    let rows = db
        .query_raw(
            &INVOICES.replace("{status}", super::INVOICE_STATUS),
            [&actor.org, &actor.clinic, &date],
        )
        .await?;
    let batches = rows
        .ready_chunks(128)
        .map(move |batch| -> std::io::Result<Vec<u8>> {
            // Keep the connection and concurrency permit until the response ends or is dropped.
            let _guards = (&db, &permit);
            let mut csv = csv::WriterBuilder::new()
                .terminator(csv::Terminator::CRLF)
                .from_writer(Vec::new());
            for row in batch {
                let row = row.map_err(|_| std::io::Error::other("Invoice export interrupted"))?;
                csv.write_record((0..row.len()).map(|i| cell(row.get(i))))?;
            }
            csv.into_inner().map_err(|e| e.into_error())
        });
    let body = Body::from_stream(stream::once(async { Ok(HEADER.to_vec()) }).chain(batches));
    Ok((
        [
            ("content-type", "text/csv; charset=utf-8"),
            (
                "content-disposition",
                &format!("attachment; filename=codexdentist-invoices-{date}.csv"),
            ),
        ],
        body,
    )
        .into_response())
}
