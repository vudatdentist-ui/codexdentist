use super::response::build_csv_response;
use crate::AppState;
use crate::csv::{csv_number, csv_row};
use crate::dates::iso_utc;
use crate::error::ApiError;
use crate::permissions::ViewKey;
use crate::session::AuthContext;
use axum::extract::State;
use axum::response::Response;
use time::PrimitiveDateTime;

/// GET /api/v1/settings/source-commission-export
pub async fn export_source_commission_csv(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Response, ApiError> {
    auth.require_view(ViewKey::Settings)?;

    let db = state.pool.get().await?;
    let accrual_rows = db
        .query(
            r#"SELECT
                 a."source",
                 pol."name",
                 pol."ownerLabel",
                 c."name",
                 p."fullName",
                 p."phone",
                 r."receiptNo",
                 a."baseAmount"::float8,
                 a."ratePercent"::float8,
                 a."fixedAmount"::float8,
                 a."commissionAmount"::float8,
                 a."status",
                 a."earnedAt",
                 a."paidAt"
               FROM "SourceCommissionAccrual" a
               JOIN "Clinic" c ON c."id" = a."clinicId"
               JOIN "Patient" p ON p."id" = a."patientId"
               JOIN "Receipt" r ON r."id" = a."receiptId"
               JOIN "SourceCommissionPolicy" pol ON pol."id" = a."policyId"
               WHERE a."organizationId" = $1
                 AND a."clinicId" = ANY($2)
               ORDER BY a."earnedAt" DESC"#,
            &[&auth.session.organization_id, &auth.accessible_clinic_ids],
        )
        .await?;

    let mut rows: Vec<Vec<String>> = Vec::with_capacity(accrual_rows.len() + 1);
    rows.push(vec![
        "source".to_owned(),
        "policy".to_owned(),
        "owner".to_owned(),
        "clinic".to_owned(),
        "patient".to_owned(),
        "phone".to_owned(),
        "receipt_no".to_owned(),
        "base_amount".to_owned(),
        "rate_percent".to_owned(),
        "fixed_amount".to_owned(),
        "commission_amount".to_owned(),
        "status".to_owned(),
        "earned_at".to_owned(),
        "paid_at".to_owned(),
    ]);

    for row in accrual_rows {
        let earned_iso = iso_utc(row.get::<_, PrimitiveDateTime>(12).assume_utc());
        let paid_iso = row
            .get::<_, Option<PrimitiveDateTime>>(13)
            .map(|dt| iso_utc(dt.assume_utc()))
            .unwrap_or_default();

        rows.push(vec![
            row.get(0),
            row.get(1),
            row.get::<_, Option<String>>(2).unwrap_or_default(),
            row.get(3),
            row.get(4),
            row.get::<_, Option<String>>(5).unwrap_or_default(),
            row.get(6),
            csv_number(row.get(7)),
            csv_number(row.get(8)),
            csv_number(row.get(9)),
            csv_number(row.get(10)),
            row.get(11),
            earned_iso,
            paid_iso,
        ]);
    }

    let body = rows
        .iter()
        .map(|r| csv_row(r))
        .collect::<Vec<_>>()
        .join("\r\n");

    build_csv_response(body, "attachment; filename=\"source-commission.csv\"")
}
