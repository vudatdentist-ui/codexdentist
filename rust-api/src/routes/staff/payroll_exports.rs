use crate::AppState;
use crate::csv::{csv_cell, filename_part};
use crate::dates::vietnam_date_key;
use crate::error::ApiError;
use crate::money::cents_text;
use crate::permissions::{ViewKey, can_use_all_clinics};
use crate::session::AuthContext;
use axum::extract::{Query, State};
use axum::http::header::{
    CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE, HeaderValue, X_CONTENT_TYPE_OPTIONS,
};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::Value;
use time::PrimitiveDateTime;

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PayrollExportQuery {
    pub run_id: Option<String>,
}

pub async fn export_payroll_csv(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<PayrollExportQuery>,
) -> Result<Response, ApiError> {
    auth.require_view(ViewKey::Staff)?;

    let run_id = query
        .run_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or(ApiError::NotFound)?;

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let db = state.pool.get().await?;

    let run_row = db
        .query_opt(
            r#"SELECT
                pr."id",
                pr."status"::text,
                c."name",
                pr."periodStart",
                pr."periodEnd"
               FROM "PayrollRun" pr
               LEFT JOIN "Clinic" c ON c."id" = pr."clinicId"
               WHERE pr."id" = $1
                 AND pr."organizationId" = $2
                 AND ((pr."clinicId" IS NULL AND $4) OR pr."clinicId" = ANY($3))
               LIMIT 1"#,
            &[
                &run_id,
                org_id,
                clinic_ids,
                &can_use_all_clinics(auth.session.role_context()),
            ],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let payroll_run_id: String = run_row.get(0);
    let run_status: String = run_row.get(1);
    let clinic_name: String = run_row
        .get::<_, Option<String>>(2)
        .unwrap_or_else(|| "All clinics".to_owned());
    let period_start = vietnam_date_key(run_row.get::<_, PrimitiveDateTime>(3).assume_utc());
    let period_end = vietnam_date_key(run_row.get::<_, PrimitiveDateTime>(4).assume_utc());

    let line_rows = db
        .query(
            r#"SELECT
                pl."employeeCode",
                u."fullName",
                u."email",
                round(pl."baseAmount" * 100)::bigint,
                round(pl."commissionAmount" * 100)::bigint,
                round(pl."bonusAmount" * 100)::bigint,
                round(pl."deductionAmount" * 100)::bigint,
                round(pl."netAmount" * 100)::bigint,
                pl."metrics"
               FROM "PayrollLine" pl
               JOIN "StaffProfile" sp ON sp."id" = pl."staffProfileId"
               JOIN "User" u ON u."id" = sp."userId"
               WHERE pl."payrollRunId" = $1
               ORDER BY pl."employeeCode" ASC"#,
            &[&payroll_run_id],
        )
        .await?;

    let mut csv_lines: Vec<String> = Vec::with_capacity(line_rows.len() + 1);
    csv_lines.push(
        [
            "payroll_run_id",
            "status",
            "clinic",
            "period_start",
            "period_end",
            "employee_code",
            "employee_name",
            "email",
            "base_vnd",
            "commission_vnd",
            "bonus_vnd",
            "deduction_vnd",
            "net_vnd",
            "worked_days",
            "standard_workdays",
            "monthly_base_salary_vnd",
            "tax_vnd",
            "insurance_vnd",
            "other_deduction_vnd",
        ]
        .into_iter()
        .map(csv_cell)
        .collect::<Vec<_>>()
        .join(","),
    );

    for row in line_rows {
        let employee_code: String = row.get(0);
        let full_name: String = row.get(1);
        let email: String = row.get(2);
        let base_str = cents_text(row.get(3));
        let commission_str = cents_text(row.get(4));
        let bonus_str = cents_text(row.get(5));
        let deduction_str = cents_text(row.get(6));
        let net_str = cents_text(row.get(7));
        let metrics: Option<Value> = row.get(8);

        let worked_days = payroll_metric(metrics.as_ref(), "workedDays");
        let standard_workdays = payroll_metric(metrics.as_ref(), "standardWorkdays");
        let monthly_base = payroll_metric(metrics.as_ref(), "monthlyBaseSalary");
        let tax_amount = payroll_metric(metrics.as_ref(), "taxAmount");
        let insurance_amount = payroll_metric(metrics.as_ref(), "insuranceAmount");
        let other_deduction = payroll_metric(metrics.as_ref(), "otherDeductionAmount");

        let line = [
            payroll_run_id.as_str(),
            run_status.as_str(),
            clinic_name.as_str(),
            period_start.as_str(),
            period_end.as_str(),
            employee_code.as_str(),
            full_name.as_str(),
            email.as_str(),
            base_str.as_str(),
            commission_str.as_str(),
            bonus_str.as_str(),
            deduction_str.as_str(),
            net_str.as_str(),
            worked_days.as_str(),
            standard_workdays.as_str(),
            monthly_base.as_str(),
            tax_amount.as_str(),
            insurance_amount.as_str(),
            other_deduction.as_str(),
        ]
        .into_iter()
        .map(csv_cell)
        .collect::<Vec<_>>()
        .join(",");
        csv_lines.push(line);
    }

    let body = format!("\u{FEFF}{}", csv_lines.join("\r\n"));
    let safe_id = filename_part(&payroll_run_id);
    let disposition = format!("attachment; filename=\"codexmed-payroll-{safe_id}.csv\"");
    let disposition_header = HeaderValue::from_str(&disposition)
        .map_err(|err| ApiError::from_internal("payroll_csv_disposition", err))?;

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

pub async fn export_payroll_policy_csv(
    State(state): State<AppState>,
    auth: AuthContext,
) -> Result<Response, ApiError> {
    auth.require_view(ViewKey::Staff)?;

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let db = state.pool.get().await?;

    let policy_rows = db
        .query(
            r#"SELECT
                pp."scopeKey",
                c."name",
                pp."name",
                pp."includeBaseSalary",
                pp."standardWorkdays",
                round(pp."taxPercent" * 100)::bigint,
                round(pp."insurancePercent" * 100)::bigint,
                round(pp."otherDeductionAmount" * 100)::bigint,
                pp."roleOverrides",
                pp."staffOverrides",
                pp."active"
               FROM "PayrollPolicy" pp
               LEFT JOIN "Clinic" c ON c."id" = pp."clinicId"
               WHERE pp."organizationId" = $1
                 AND (pp."scopeKey" = 'all' OR pp."clinicId" = ANY($2))
               ORDER BY pp."clinicId" ASC, pp."updatedAt" DESC"#,
            &[org_id, clinic_ids],
        )
        .await?;

    let mut csv_lines: Vec<String> = Vec::with_capacity(policy_rows.len() + 1);
    csv_lines.push(
        [
            "scope_key",
            "clinic_name",
            "policy_name",
            "include_base_salary",
            "standard_workdays",
            "tax_percent",
            "insurance_percent",
            "other_deduction_vnd",
            "role_overrides_json",
            "staff_overrides_json",
            "active",
        ]
        .into_iter()
        .map(csv_cell)
        .collect::<Vec<_>>()
        .join(","),
    );

    for row in policy_rows {
        let scope_key: String = row.get(0);
        let clinic_name = row
            .get::<_, Option<String>>(1)
            .unwrap_or_else(|| "All clinics".to_owned());
        let policy_name: String = row.get(2);
        let include_base: bool = row.get(3);
        let standard_workdays: i32 = row.get(4);
        let tax_str = cents_text(row.get(5));
        let insurance_str = cents_text(row.get(6));
        let other_deduction_str = cents_text(row.get(7));
        let role_overrides: Option<Value> = row.get(8);
        let staff_overrides: Option<Value> = row.get(9);
        let active: bool = row.get(10);

        let workdays_str = standard_workdays.to_string();
        let role_json = role_overrides
            .as_ref()
            .and_then(|v| serde_json::to_string(v).ok())
            .unwrap_or_default();
        let staff_json = staff_overrides
            .as_ref()
            .and_then(|v| serde_json::to_string(v).ok())
            .unwrap_or_default();

        let line = [
            scope_key.as_str(),
            clinic_name.as_str(),
            policy_name.as_str(),
            if include_base { "true" } else { "false" },
            workdays_str.as_str(),
            tax_str.as_str(),
            insurance_str.as_str(),
            other_deduction_str.as_str(),
            role_json.as_str(),
            staff_json.as_str(),
            if active { "true" } else { "false" },
        ]
        .into_iter()
        .map(csv_cell)
        .collect::<Vec<_>>()
        .join(",");
        csv_lines.push(line);
    }

    let body = format!("\u{FEFF}{}", csv_lines.join("\r\n"));

    Ok((
        [
            (
                CONTENT_TYPE,
                HeaderValue::from_static("text/csv; charset=utf-8"),
            ),
            (
                CONTENT_DISPOSITION,
                HeaderValue::from_static("attachment; filename=\"codexmed-payroll-policies.csv\""),
            ),
            (CACHE_CONTROL, HeaderValue::from_static("no-store")),
            (X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
        ],
        body,
    )
        .into_response())
}

fn payroll_metric(metrics: Option<&Value>, key: &str) -> String {
    let Some(obj) = metrics.and_then(Value::as_object) else {
        return String::new();
    };
    match obj.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}
