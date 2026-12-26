use super::response::build_csv_response;
use crate::AppState;
use crate::csv::{csv_number, csv_row};
use crate::error::ApiError;
use crate::permissions::ViewKey;
use crate::routes::reports::workspace::{ReportsQuery, reports_workspace};
use crate::session::AuthContext;
use axum::Json;
use axum::extract::{Query, State};
use axum::response::Response;
use time::OffsetDateTime;
use time::macros::offset;

/// GET /api/v1/reports/export
pub async fn export_reports_csv(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<ReportsQuery>,
) -> Result<Response, ApiError> {
    auth.require_view(ViewKey::Reports)?;

    let Json(workspace) = reports_workspace(State(state), auth, Query(query)).await?;

    let vn_now = OffsetDateTime::now_utc().to_offset(offset!(+07:00));
    let vn_date = vn_now.date();
    let vn_month: u8 = vn_date.month().into();
    let generated_at = format!("{:04}-{vn_month:02}-{:02}", vn_date.year(), vn_date.day());

    let mut rows: Vec<Vec<String>> = Vec::new();
    rows.push(vec![
        "section".to_owned(),
        "clinic_or_group".to_owned(),
        "metric".to_owned(),
        "value".to_owned(),
        "amount_vnd".to_owned(),
        "source".to_owned(),
        "period".to_owned(),
        "exported_at".to_owned(),
    ]);

    for clinic in &workspace.clinic_reports {
        rows.push(vec![
            "clinic".to_owned(),
            clinic.name.clone(),
            "production".to_owned(),
            clinic.today_visits.to_string(),
            csv_number(clinic.production),
            workspace.source.to_owned(),
            workspace.period_label.clone(),
            generated_at.clone(),
        ]);
        rows.push(vec![
            "clinic".to_owned(),
            clinic.name.clone(),
            "collection".to_owned(),
            clinic.collection_ratio.to_string(),
            csv_number(clinic.collection),
            workspace.source.to_owned(),
            workspace.period_label.clone(),
            generated_at.clone(),
        ]);
        rows.push(vec![
            "clinic".to_owned(),
            clinic.name.clone(),
            "open_balance".to_owned(),
            clinic.overdue_invoices.to_string(),
            csv_number(clinic.open_balance),
            workspace.source.to_owned(),
            workspace.period_label.clone(),
            generated_at.clone(),
        ]);
    }

    for item in &workspace.service_mix {
        rows.push(vec![
            "service_mix".to_owned(),
            item.label.clone(),
            item.service_code.clone().unwrap_or_default(),
            csv_number(item.quantity),
            csv_number(item.production),
            workspace.source.to_owned(),
            workspace.period_label.clone(),
            generated_at.clone(),
        ]);
    }

    for item in &workspace.patient_source_mix {
        let roi_label = match item.roi_percent {
            Some(pct) => format!("roi_{pct}"),
            None => "roi_na".to_owned(),
        };
        rows.push(vec![
            "patient_source".to_owned(),
            item.source.clone(),
            roi_label,
            item.new_patient_count.to_string(),
            csv_number(item.collection),
            workspace.source.to_owned(),
            workspace.period_label.clone(),
            generated_at.clone(),
        ]);
    }

    for bucket in &workspace.aging {
        rows.push(vec![
            "aging".to_owned(),
            bucket.label.to_owned(),
            "open_balance".to_owned(),
            bucket.count.to_string(),
            csv_number(bucket.amount),
            workspace.source.to_owned(),
            workspace.period_label.clone(),
            generated_at.clone(),
        ]);
    }

    let body = format!(
        "\u{FEFF}{}",
        rows.iter()
            .map(|r| csv_row(r))
            .collect::<Vec<_>>()
            .join("\r\n")
    );
    let disposition = format!("attachment; filename=\"codexmed-reports-{generated_at}.csv\"");

    build_csv_response(body, &disposition)
}
