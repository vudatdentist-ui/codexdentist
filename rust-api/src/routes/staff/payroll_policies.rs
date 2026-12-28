use super::payroll_inputs::{
    MAX_WORKDAYS, normalize_scope_clinic_id, parse_money_str, parse_optional_money,
    parse_optional_percentage, parse_optional_positive_i32, parse_percentage_str,
    parse_positive_i32_str,
};
use super::responses::StaffActionResponse;
use crate::AppState;
use crate::db::{AuditLogEntry, database_actor_id, generate_id, to_utc_primitive, write_audit_log};
use crate::error::{ApiError, ApiResult};
use crate::input::{FlexibleBool, FlexibleNumber, MAX_DECIMAL, decimal_text, is_ticked};
use crate::money::cents_to_f64;
use crate::permissions::{ActionKey, ViewKey, can_use_all_clinics};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use time::OffsetDateTime;
use tokio_postgres::Transaction;

const MAX_CSV_LEN: usize = 1_000_000;

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum FlexibleJsonInput {
    Text(String),
    Json(Value),
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePayrollPolicyRequest {
    pub clinic_id: Option<String>,
    pub include_base_salary: Option<FlexibleBool>,
    pub standard_workdays: Option<FlexibleNumber>,
    pub tax_percent: Option<FlexibleNumber>,
    pub insurance_percent: Option<FlexibleNumber>,
    pub other_deduction_amount: Option<FlexibleNumber>,
    pub role_overrides_json: Option<FlexibleJsonInput>,
    pub staff_overrides_json: Option<FlexibleJsonInput>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPayrollPoliciesRequest {
    pub csv_text: String,
}

pub(super) struct PayrollPolicyRow {
    pub(super) standard_workdays: i32,
    pub(super) tax_percent: f64,
    pub(super) insurance_percent: f64,
    pub(super) other_deduction_amount: f64,
    pub(super) role_overrides: Option<Value>,
    pub(super) staff_overrides: Option<Value>,
}

#[derive(Clone, Copy)]
pub(super) struct BasePayrollPolicy {
    pub(super) standard_workdays: i32,
    pub(super) tax_percent: f64,
    pub(super) insurance_percent: f64,
    pub(super) other_deduction_amount: f64,
}

pub(super) struct EffectivePayrollPolicy {
    pub(super) standard_workdays: i32,
    pub(super) tax_percent: f64,
    pub(super) insurance_percent: f64,
    pub(super) other_deduction_amount: f64,
    pub(super) source: &'static str,
}

/// Organization-wide payroll (no clinic) covers every clinic's staff, so only
/// roles that manage all clinics may create, change or read it.
pub(super) fn require_payroll_scope(auth: &AuthContext, clinic_id: Option<&str>) -> ApiResult<()> {
    let allowed = match clinic_id {
        Some(id) => auth.accessible_clinic_ids.iter().any(|own| own == id),
        None => can_use_all_clinics(auth.session.role_context()),
    };
    if allowed {
        Ok(())
    } else {
        Err(ApiError::Forbidden)
    }
}

pub async fn update_payroll_policy(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdatePayrollPolicyRequest>,
) -> ApiResult<(StatusCode, Json<StaffActionResponse>)> {
    auth.require_view(ViewKey::Staff)?;
    auth.require_action(ActionKey::PayrollManage)?;

    let scoped_clinic_id = normalize_scope_clinic_id(payload.clinic_id.as_deref())?;
    require_payroll_scope(&auth, scoped_clinic_id.as_deref())?;

    let include_base_salary = is_ticked(payload.include_base_salary.as_ref());
    let standard_workdays = parse_optional_positive_i32(payload.standard_workdays.as_ref())
        .unwrap_or(26)
        .clamp(1, MAX_WORKDAYS);
    let tax_percent = parse_optional_percentage(payload.tax_percent.as_ref()).unwrap_or(0.0);
    let insurance_percent =
        parse_optional_percentage(payload.insurance_percent.as_ref()).unwrap_or(0.0);
    let other_deduction_amount = parse_optional_money(payload.other_deduction_amount.as_ref())?
        .unwrap_or(0.0)
        .max(0.0);
    let role_overrides = parse_overrides_json_input(payload.role_overrides_json.as_ref())?;
    let staff_overrides = parse_overrides_json_input(payload.staff_overrides_json.as_ref())?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let policy_name = if let Some(ref cid) = scoped_clinic_id {
        let clinic_row = tx
            .query_opt(
                r#"SELECT "name"
                   FROM "Clinic"
                   WHERE "id" = $1
                     AND "organizationId" = $2"#,
                &[cid, org_id],
            )
            .await?
            .ok_or(ApiError::Forbidden)?;
        let cname: String = clinic_row.get(0);
        format!("{cname} payroll policy")
    } else {
        "Organization payroll policy".to_owned()
    };

    let scope_key = scoped_clinic_id.as_deref().unwrap_or("all");
    let new_id = generate_id("ppol_")?;
    let tax_str = decimal_text(tax_percent);
    let ins_str = decimal_text(insurance_percent);
    let other_str = decimal_text(other_deduction_amount);

    let row = tx
        .query_one(
            r#"INSERT INTO "PayrollPolicy"
                ("id", "organizationId", "clinicId", "scopeKey", "name",
                 "includeBaseSalary", "standardWorkdays", "taxPercent",
                 "insurancePercent", "otherDeductionAmount",
                 "roleOverrides", "staffOverrides", "active", "createdAt", "updatedAt")
               VALUES (
                 $1, $2, $3, $4, $5,
                 $6, $7, $8::text::numeric,
                 $9::text::numeric, $10::text::numeric,
                 $11, $12, true, $13, $13
               )
               ON CONFLICT ("organizationId", "scopeKey")
               DO UPDATE SET
                 "clinicId" = EXCLUDED."clinicId",
                 "name" = EXCLUDED."name",
                 "includeBaseSalary" = EXCLUDED."includeBaseSalary",
                 "standardWorkdays" = EXCLUDED."standardWorkdays",
                 "taxPercent" = EXCLUDED."taxPercent",
                 "insurancePercent" = EXCLUDED."insurancePercent",
                 "otherDeductionAmount" = EXCLUDED."otherDeductionAmount",
                 "roleOverrides" = EXCLUDED."roleOverrides",
                 "staffOverrides" = EXCLUDED."staffOverrides",
                 "active" = true,
                 "updatedAt" = EXCLUDED."updatedAt"
               RETURNING "id""#,
            &[
                &new_id,
                org_id,
                &scoped_clinic_id,
                &scope_key,
                &policy_name,
                &include_base_salary,
                &standard_workdays,
                &tax_str,
                &ins_str,
                &other_str,
                &role_overrides,
                &staff_overrides,
                &now_p,
            ],
        )
        .await?;
    let policy_id: String = row.get(0);

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "payroll.policy_upserted",
            entity_type: "PayrollPolicy",
            entity_id: Some(&policy_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "clinicId": scoped_clinic_id,
                "includeBaseSalary": include_base_salary,
                "standardWorkdays": standard_workdays,
                "taxPercent": tax_percent,
                "insurancePercent": insurance_percent,
                "otherDeductionAmount": other_deduction_amount,
                "roleOverrides": role_overrides,
                "staffOverrides": staff_overrides,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(StaffActionResponse::simple(policy_id, None)),
    ))
}

pub async fn import_payroll_policies(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<ImportPayrollPoliciesRequest>,
) -> ApiResult<(StatusCode, Json<StaffActionResponse>)> {
    auth.require_view(ViewKey::Staff)?;
    auth.require_action(ActionKey::PayrollManage)?;

    let csv_text = payload.csv_text.trim();
    if csv_text.is_empty() || csv_text.len() > MAX_CSV_LEN {
        return Err(ApiError::BadRequest(
            "CSV text is required and must be within size limits.",
        ));
    }

    let rows = parse_payroll_policy_csv(csv_text);
    if rows.is_empty() {
        return Err(ApiError::BadRequest("No policy rows found in CSV."));
    }

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let clinic_rows = tx
        .query(
            r#"SELECT "id", "name"
               FROM "Clinic"
               WHERE "organizationId" = $1
                 AND "id" = ANY($2)"#,
            &[org_id, &auth.accessible_clinic_ids],
        )
        .await?;

    let mut clinic_by_id: HashMap<String, (String, String)> = HashMap::new();
    let mut clinic_by_name: HashMap<String, (String, String)> = HashMap::new();
    for c_row in clinic_rows {
        let id: String = c_row.get(0);
        let name: String = c_row.get(1);
        clinic_by_id.insert(id.clone(), (id.clone(), name.clone()));
        clinic_by_name.insert(name.trim().to_lowercase(), (id, name));
    }

    let can_manage_all = can_use_all_clinics(auth.session.role_context());
    let mut imported_count = 0usize;
    let mut last_policy_id = String::new();

    for row in rows {
        let scope_key = row
            .get("scope_key")
            .filter(|v| !v.trim().is_empty())
            .or_else(|| row.get("scope").filter(|v| !v.trim().is_empty()))
            .map_or("all", |v| v.trim());
        let clinic_name = row
            .get("clinic_name")
            .filter(|v| !v.trim().is_empty())
            .or_else(|| row.get("clinic").filter(|v| !v.trim().is_empty()))
            .map_or("", |v| v.trim());

        let matched_clinic = if !scope_key.is_empty() && scope_key != "all" {
            clinic_by_id.get(scope_key)
        } else if !clinic_name.is_empty() && !clinic_name.eq_ignore_ascii_case("all clinics") {
            clinic_by_name.get(&clinic_name.to_lowercase())
        } else {
            None
        };

        if matched_clinic.is_none() && (scope_key != "all" || !can_manage_all) {
            continue;
        }

        let resolved_scope_key = matched_clinic.map_or("all", |(id, _)| id.as_str());
        let resolved_clinic_id: Option<&str> = matched_clinic.map(|(id, _)| id.as_str());
        let policy_name = row
            .get("policy_name")
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| match matched_clinic {
                Some((_, cname)) => format!("{cname} payroll policy"),
                None => "Organization payroll policy".to_owned(),
            });

        let standard_workdays = row
            .get("standard_workdays")
            .and_then(|v| parse_positive_i32_str(v))
            .unwrap_or(26)
            .clamp(1, MAX_WORKDAYS);
        let tax_percent = row
            .get("tax_percent")
            .and_then(|v| parse_percentage_str(v))
            .unwrap_or(0.0);
        let insurance_percent = row
            .get("insurance_percent")
            .and_then(|v| parse_percentage_str(v))
            .unwrap_or(0.0);
        let Ok(other_deduction) =
            parse_money_str(row.get("other_deduction_vnd").map_or("", String::as_str))
        else {
            continue;
        };
        let other_deduction = other_deduction.unwrap_or(0.0).max(0.0);

        let Ok(role_overrides) =
            parse_overrides_json_str(row.get("role_overrides_json").map(String::as_str))
        else {
            continue;
        };
        let Ok(staff_overrides) =
            parse_overrides_json_str(row.get("staff_overrides_json").map(String::as_str))
        else {
            continue;
        };
        let include_base_salary =
            parse_bool_str(row.get("include_base_salary").map(String::as_str), true);
        let active = parse_bool_str(row.get("active").map(String::as_str), true);

        let new_id = generate_id("ppol_")?;
        let tax_str = decimal_text(tax_percent);
        let ins_str = decimal_text(insurance_percent);
        let other_str = decimal_text(other_deduction);

        let upsert_row = tx
            .query_one(
                r#"INSERT INTO "PayrollPolicy"
                    ("id", "organizationId", "clinicId", "scopeKey", "name",
                     "includeBaseSalary", "standardWorkdays", "taxPercent",
                     "insurancePercent", "otherDeductionAmount",
                     "roleOverrides", "staffOverrides", "active", "createdAt", "updatedAt")
                   VALUES (
                     $1, $2, $3, $4, $5,
                     $6, $7, $8::text::numeric,
                     $9::text::numeric, $10::text::numeric,
                     $11, $12, $13, $14, $14
                   )
                   ON CONFLICT ("organizationId", "scopeKey")
                   DO UPDATE SET
                     "clinicId" = EXCLUDED."clinicId",
                     "name" = EXCLUDED."name",
                     "includeBaseSalary" = EXCLUDED."includeBaseSalary",
                     "standardWorkdays" = EXCLUDED."standardWorkdays",
                     "taxPercent" = EXCLUDED."taxPercent",
                     "insurancePercent" = EXCLUDED."insurancePercent",
                     "otherDeductionAmount" = EXCLUDED."otherDeductionAmount",
                     "roleOverrides" = EXCLUDED."roleOverrides",
                     "staffOverrides" = EXCLUDED."staffOverrides",
                     "active" = EXCLUDED."active",
                     "updatedAt" = EXCLUDED."updatedAt"
                   RETURNING "id""#,
                &[
                    &new_id,
                    org_id,
                    &resolved_clinic_id,
                    &resolved_scope_key,
                    &policy_name,
                    &include_base_salary,
                    &standard_workdays,
                    &tax_str,
                    &ins_str,
                    &other_str,
                    &role_overrides,
                    &staff_overrides,
                    &active,
                    &now_p,
                ],
            )
            .await?;
        let policy_id: String = upsert_row.get(0);

        write_audit_log(
            &tx,
            AuditLogEntry {
                organization_id: org_id,
                actor_id,
                action: "payroll.policy_imported",
                entity_type: "PayrollPolicy",
                entity_id: Some(&policy_id),
                ip_address: client_ip.as_deref(),
                metadata: Some(json!({
                    "scopeKey": resolved_scope_key,
                    "clinicId": resolved_clinic_id,
                })),
            },
        )
        .await?;

        last_policy_id = policy_id;
        imported_count += 1;
    }

    if imported_count == 0 {
        return Err(ApiError::BadRequest(
            "No valid payroll policy rows could be imported.",
        ));
    }

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(StaffActionResponse {
            ok: true,
            id: last_policy_id,
            status: None,
            imported_count: Some(imported_count),
            released_line_count: None,
            gross_amount: None,
            deduction_amount: None,
            net_amount: None,
        }),
    ))
}

pub(super) async fn find_payroll_policy(
    tx: &Transaction<'_>,
    org_id: &str,
    clinic_id: Option<&str>,
) -> ApiResult<Option<PayrollPolicyRow>> {
    let scope_keys: Vec<String> = match clinic_id {
        Some(cid) => vec![cid.to_owned(), "all".to_owned()],
        None => vec!["all".to_owned()],
    };

    let row = tx
        .query_opt(
            r#"SELECT "standardWorkdays",
                      round("taxPercent" * 100)::bigint,
                      round("insurancePercent" * 100)::bigint,
                      round("otherDeductionAmount" * 100)::bigint,
                      "roleOverrides",
                      "staffOverrides"
               FROM "PayrollPolicy"
               WHERE "organizationId" = $1
                 AND "scopeKey" = ANY($2)
                 AND "active" = true
               ORDER BY "clinicId" DESC NULLS LAST
               LIMIT 1"#,
            &[&org_id, &scope_keys],
        )
        .await?;

    Ok(row.map(|r| PayrollPolicyRow {
        standard_workdays: r.get(0),
        tax_percent: cents_to_f64(r.get::<_, i64>(1)),
        insurance_percent: cents_to_f64(r.get::<_, i64>(2)),
        other_deduction_amount: cents_to_f64(r.get::<_, i64>(3)),
        role_overrides: r.get(4),
        staff_overrides: r.get(5),
    }))
}

pub(super) fn effective_payroll_policy_for_profile(
    policy: Option<&PayrollPolicyRow>,
    profile_id: &str,
    employee_code: &str,
    role_key: &str,
    base: BasePayrollPolicy,
) -> EffectivePayrollPolicy {
    let staff_overrides = policy
        .and_then(|p| p.staff_overrides.as_ref())
        .and_then(Value::as_object);
    let role_overrides = policy
        .and_then(|p| p.role_overrides.as_ref())
        .and_then(Value::as_object);

    let staff_entry = staff_overrides
        .and_then(|m| m.get(profile_id).or_else(|| m.get(employee_code)))
        .and_then(Value::as_object);
    let role_entry = role_overrides
        .and_then(|m| m.get(role_key))
        .and_then(Value::as_object);

    let (entry, source) = match (staff_entry, role_entry) {
        (Some(obj), _) => (obj, "staff"),
        (None, Some(obj)) => (obj, "role"),
        (None, None) => {
            return EffectivePayrollPolicy {
                standard_workdays: base.standard_workdays,
                tax_percent: base.tax_percent,
                insurance_percent: base.insurance_percent,
                other_deduction_amount: base.other_deduction_amount,
                source: "base",
            };
        }
    };

    EffectivePayrollPolicy {
        standard_workdays: override_workdays(entry, "standardWorkdays", base.standard_workdays),
        tax_percent: override_percent(entry, "taxPercent", base.tax_percent),
        insurance_percent: override_percent(entry, "insurancePercent", base.insurance_percent),
        other_deduction_amount: override_money(
            entry,
            "otherDeductionAmount",
            base.other_deduction_amount,
        ),
        source,
    }
}

fn override_percent(entry: &Map<String, Value>, key: &str, fallback: f64) -> f64 {
    match entry.get(key).and_then(value_as_f64) {
        Some(v) if v.is_finite() && v >= 0.0 => v.min(100.0),
        _ => fallback,
    }
}

fn override_money(entry: &Map<String, Value>, key: &str, fallback: f64) -> f64 {
    match entry.get(key).and_then(value_as_f64) {
        Some(v) if v.is_finite() && v >= 0.0 => v.min(MAX_DECIMAL),
        _ => fallback,
    }
}

fn override_workdays(entry: &Map<String, Value>, key: &str, fallback: i32) -> i32 {
    match entry.get(key).and_then(value_as_f64) {
        Some(v) if v.is_finite() && v > 0.0 => {
            let floored = v.floor().min(f64::from(MAX_WORKDAYS));
            #[allow(clippy::cast_possible_truncation)]
            let days = floored as i32;
            days.max(1)
        }
        _ => fallback,
    }
}

fn value_as_f64(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn parse_payroll_policy_csv(csv_text: &str) -> Vec<HashMap<String, String>> {
    let cleaned = csv_text.trim_start_matches('\u{FEFF}');
    let mut lines = cleaned
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    let Some(header_line) = lines.next() else {
        return Vec::new();
    };
    let headers: Vec<String> = split_csv_line(header_line)
        .into_iter()
        .map(|h| h.trim().to_lowercase())
        .collect();

    let mut result = Vec::new();
    for line in lines {
        let cells = split_csv_line(line);
        let mut row = HashMap::with_capacity(headers.len());
        for (idx, header) in headers.iter().enumerate() {
            let val = cells.get(idx).cloned().unwrap_or_default();
            row.insert(header.clone(), val);
        }
        result.push(row);
    }
    result
}

fn split_csv_line(line: &str) -> Vec<String> {
    let mut cells = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();

    while let Some(ch) = chars.next() {
        if ch == '"' && quoted && chars.peek() == Some(&'"') {
            current.push('"');
            let _ = chars.next();
            continue;
        }
        if ch == '"' {
            quoted = !quoted;
            continue;
        }
        if ch == ',' && !quoted {
            cells.push(std::mem::take(&mut current));
            continue;
        }
        current.push(ch);
    }
    cells.push(current);
    cells
}

fn parse_bool_str(value: Option<&str>, fallback: bool) -> bool {
    let Some(raw) = value else {
        return fallback;
    };
    let normalized = raw.trim().to_lowercase();
    if normalized.is_empty() {
        return fallback;
    }
    matches!(normalized.as_str(), "true" | "1" | "yes" | "y" | "on")
}

fn parse_overrides_json_input(value: Option<&FlexibleJsonInput>) -> ApiResult<Option<Value>> {
    match value {
        None => Ok(None),
        Some(FlexibleJsonInput::Text(raw)) => parse_overrides_json_str(Some(raw.as_str())),
        Some(FlexibleJsonInput::Json(Value::Null)) => Ok(None),
        Some(FlexibleJsonInput::Json(val @ Value::Object(_))) => Ok(Some(val.clone())),
        Some(FlexibleJsonInput::Json(_)) => Err(ApiError::BadRequest(
            "Overrides JSON must be a JSON object.",
        )),
    }
}

fn parse_overrides_json_str(raw: Option<&str>) -> ApiResult<Option<Value>> {
    let Some(text) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let parsed: Value = serde_json::from_str(text)
        .map_err(|_| ApiError::BadRequest("Invalid overrides JSON format."))?;
    match parsed {
        Value::Object(_) => Ok(Some(parsed)),
        _ => Err(ApiError::BadRequest(
            "Overrides JSON must be a JSON object.",
        )),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::routes::staff::payroll_creation::prorated_base_salary;

    #[test]
    fn payroll_override_precedence_and_proration_match_ts() {
        let policy = PayrollPolicyRow {
            standard_workdays: 26,
            tax_percent: 5.0,
            insurance_percent: 10.5,
            other_deduction_amount: 100_000.0,
            role_overrides: Some(json!({
                "DENTIST": { "taxPercent": 10, "standardWorkdays": 24 }
            })),
            staff_overrides: Some(json!({
                "NV000001": { "taxPercent": 8, "otherDeductionAmount": 250000 }
            })),
        };
        let base = BasePayrollPolicy {
            standard_workdays: 26,
            tax_percent: 5.0,
            insurance_percent: 10.5,
            other_deduction_amount: 100_000.0,
        };

        let staff_eff = effective_payroll_policy_for_profile(
            Some(&policy),
            "sp_1",
            "NV000001",
            "DENTIST",
            base,
        );
        assert_eq!(staff_eff.source, "staff");
        assert_eq!(staff_eff.tax_percent, 8.0);
        assert_eq!(staff_eff.other_deduction_amount, 250_000.0);

        let role_eff = effective_payroll_policy_for_profile(
            Some(&policy),
            "sp_2",
            "NV000002",
            "DENTIST",
            base,
        );
        assert_eq!(role_eff.source, "role");
        assert_eq!(role_eff.tax_percent, 10.0);
        assert_eq!(role_eff.standard_workdays, 24);

        assert_eq!(prorated_base_salary(26_000_000.0, 13, 26), 13_000_000.0);
        assert_eq!(prorated_base_salary(26_000_000.0, 30, 26), 26_000_000.0);
    }

    #[test]
    fn csv_parser_handles_bom_and_quoted_json() {
        let csv = concat!(
            "\u{FEFF}scope_key,policy_name,standard_workdays,role_overrides_json\r\n",
            "all,\"Main, Policy\",24,\"{\"\"DENTIST\"\":{\"\"taxPercent\"\":10}}\"",
        );
        let rows = parse_payroll_policy_csv(csv);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].get("scope_key").map(String::as_str), Some("all"));
        assert_eq!(
            rows[0].get("policy_name").map(String::as_str),
            Some("Main, Policy")
        );
        let overrides =
            parse_overrides_json_str(rows[0].get("role_overrides_json").map(String::as_str))
                .unwrap();
        assert!(overrides.is_some());
    }
}
