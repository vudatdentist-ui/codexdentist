use crate::AppState;
use crate::db::{
    AuditLogEntry, generate_id, lock_resources_ordered, to_utc_primitive, write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::permissions::{ActionKey, AppRole, ViewKey, can_use_all_clinics, has_any_role};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use time::format_description::well_known::Rfc3339;
use time::macros::{offset, time};
use time::{Date, Month, OffsetDateTime, PrimitiveDateTime, Time, UtcOffset};
use tokio_postgres::Transaction;

const MAX_ID_LEN: usize = 128;
const MAX_TEXT_LEN: usize = 500;
const MAX_NOTE_LEN: usize = 2000;
const MAX_CSV_LEN: usize = 1_000_000;
const MAX_MONEY_VALUE: f64 = 9_999_999_999.99;
const MAX_WORKDAYS: i32 = 31;

const SELF_LEAVE_TYPES: &[&str] = &["ANNUAL", "SICK", "UNPAID", "TRAINING"];
const SELF_OUT_STATUSES: &[&str] = &["NORMAL", "EARLY", "OVERTIME", "EMERGENCY"];
const PAYROLL_USER_ROLES: &[&str] = &[
    "OWNER",
    "AREA_MANAGER",
    "CLINIC_MANAGER",
    "DENTIST",
    "HYGIENIST",
    "FRONT_DESK",
    "BILLING",
];

// ============================================================================
// Flexible Input Deserializers
// ============================================================================

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum FlexibleNumber {
    Int(i64),
    Float(f64),
    String(String),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum FlexibleBool {
    Bool(bool),
    String(String),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum FlexibleJsonInput {
    Text(String),
    Json(Value),
}

// ============================================================================
// Request & Response Types (1:1 parity with staff/actions.ts & employee-app/actions.ts)
// ============================================================================

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatePayrollRunFromAccrualsRequest {
    pub period_start: String,
    pub period_end: Option<String>,
    pub clinic_id: Option<String>,
    pub include_base_salary: Option<FlexibleBool>,
    pub standard_workdays: Option<FlexibleNumber>,
    pub tax_percent: Option<FlexibleNumber>,
    pub insurance_percent: Option<FlexibleNumber>,
    pub other_deduction_amount: Option<FlexibleNumber>,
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

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateStaffShiftRequest {
    pub staff_profile_id: String,
    pub clinic_id: String,
    pub date: String,
    pub start_time: String,
    pub end_time: String,
    pub role_on_shift: Option<String>,
    pub notes: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClockInStaffRequest {
    pub staff_profile_id: String,
    pub clinic_id: String,
    pub note: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClockOutStaffRequest {
    pub attendance_log_id: String,
    pub out_status: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateLeaveRequestRequest {
    pub staff_profile_id: String,
    pub starts_at: String,
    pub ends_at: Option<String>,
    pub leave_type: Option<String>,
    pub hours: Option<FlexibleNumber>,
    pub reason: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateLeaveRequestStatusRequest {
    pub leave_request_id: String,
    pub status: String,
    pub decision_note: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdjustAttendanceLogRequest {
    pub attendance_log_id: String,
    pub clock_in_date: String,
    pub clock_in_time: String,
    pub clock_out_date: Option<String>,
    pub clock_out_time: Option<String>,
    pub out_status: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PayrollRunActionRequest {
    pub payroll_run_id: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClockInCurrentStaffRequest {
    pub note: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClockOutCurrentStaffRequest {
    pub out_status: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateCurrentStaffLeaveRequest {
    pub starts_at: String,
    pub ends_at: Option<String>,
    pub leave_type: String,
    pub hours: Option<FlexibleNumber>,
    pub reason: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StaffActionResponse {
    pub ok: bool,
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub imported_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub released_line_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gross_amount: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deduction_amount: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub net_amount: Option<f64>,
}

impl StaffActionResponse {
    fn simple(id: String, status: Option<String>) -> Self {
        Self {
            ok: true,
            id,
            status,
            imported_count: None,
            released_line_count: None,
            gross_amount: None,
            deduction_amount: None,
            net_amount: None,
        }
    }
}

// ============================================================================
// Internal Models
// ============================================================================

struct ScopedStaffProfile {
    id: String,
    clinic_id: Option<String>,
}

struct PayrollPolicyRow {
    standard_workdays: i32,
    tax_percent: f64,
    insurance_percent: f64,
    other_deduction_amount: f64,
    role_overrides: Option<Value>,
    staff_overrides: Option<Value>,
}

#[derive(Clone, Copy)]
struct BasePayrollPolicy {
    standard_workdays: i32,
    tax_percent: f64,
    insurance_percent: f64,
    other_deduction_amount: f64,
}

struct EffectivePayrollPolicy {
    standard_workdays: i32,
    tax_percent: f64,
    insurance_percent: f64,
    other_deduction_amount: f64,
    source: &'static str,
}

struct PayrollStaffCandidate {
    id: String,
    user_id: String,
    employee_code: String,
    role: String,
    base_salary: f64,
}

struct AccrualLineRow {
    id: String,
    user_id: String,
    amount: f64,
}

/// Organization-wide payroll (no clinic) covers every clinic's staff, so only
/// roles that manage all clinics may create, change or read it.
fn require_payroll_scope(auth: &AuthContext, clinic_id: Option<&str>) -> ApiResult<()> {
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

/// Only an Owner may approve or pay a run that contains their own salary.
async fn require_payroll_separation(
    tx: &Transaction<'_>,
    auth: &AuthContext,
    payroll_run_id: &str,
) -> ApiResult<()> {
    if has_any_role(auth.session.role_context(), &[AppRole::Owner]) {
        return Ok(());
    }
    let own_line = tx
        .query_opt(
            r#"SELECT 1
               FROM "PayrollLine" pl
               JOIN "StaffProfile" sp ON sp."id" = pl."staffProfileId"
               WHERE pl."payrollRunId" = $1
                 AND sp."userId" = $2
               LIMIT 1"#,
            &[&payroll_run_id, &auth.session.user_id],
        )
        .await?;
    if own_line.is_some() {
        return Err(ApiError::Forbidden);
    }
    Ok(())
}

// ============================================================================
// 1. `createPayrollRunFromAccrualsAction`
// ============================================================================

pub async fn create_payroll_run_from_accruals(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreatePayrollRunFromAccrualsRequest>,
) -> ApiResult<(StatusCode, Json<StaffActionResponse>)> {
    auth.require_view(ViewKey::Staff)?;
    auth.require_action(ActionKey::PayrollManage)?;

    let now = OffsetDateTime::now_utc();
    let period_start = parse_vietnam_date_start(&payload.period_start)
        .ok_or(ApiError::BadRequest("Invalid periodStart date."))?;
    let period_end = match payload.period_end.as_deref().map(str::trim) {
        Some(raw) if !raw.is_empty() => {
            parse_vietnam_date_end(raw).ok_or(ApiError::BadRequest("Invalid periodEnd date."))?
        }
        _ => now,
    };
    if period_start > period_end {
        return Err(ApiError::BadRequest(
            "periodStart must be on or before periodEnd.",
        ));
    }

    let scoped_clinic_id = normalize_scope_clinic_id(payload.clinic_id.as_deref())?;
    require_payroll_scope(&auth, scoped_clinic_id.as_deref())?;

    let include_base_salary = parse_flexible_bool(payload.include_base_salary.as_ref(), false);
    let submitted_workdays = parse_optional_positive_i32(payload.standard_workdays.as_ref());
    let submitted_tax = parse_optional_percentage(payload.tax_percent.as_ref());
    let submitted_insurance = parse_optional_percentage(payload.insurance_percent.as_ref());
    let submitted_other = parse_optional_money(payload.other_deduction_amount.as_ref())?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let period_start_p = to_utc_primitive(period_start);
    let period_end_p = to_utc_primitive(period_end);
    let now_p = to_utc_primitive(now);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let mut lock_keys: Vec<(&str, &str)> = vec![("payroll_org", org_id.as_str())];
    if let Some(ref cid) = scoped_clinic_id {
        lock_keys.push(("payroll_clinic", cid.as_str()));
    }
    lock_resources_ordered(&tx, &lock_keys).await?;

    ensure_staff_profiles(&tx, &auth, false).await?;

    let policy = find_payroll_policy(&tx, org_id, scoped_clinic_id.as_deref()).await?;
    let standard_workdays = submitted_workdays
        .or_else(|| policy.as_ref().map(|p| p.standard_workdays))
        .unwrap_or(26)
        .clamp(1, MAX_WORKDAYS);
    let tax_percent = submitted_tax
        .or_else(|| policy.as_ref().map(|p| p.tax_percent))
        .unwrap_or(0.0);
    let insurance_percent = submitted_insurance
        .or_else(|| policy.as_ref().map(|p| p.insurance_percent))
        .unwrap_or(0.0);
    let other_deduction_amount = submitted_other
        .or_else(|| policy.as_ref().map(|p| p.other_deduction_amount))
        .unwrap_or(0.0)
        .max(0.0);

    let clinic_filter: Vec<String> = match scoped_clinic_id {
        Some(ref cid) => vec![cid.clone()],
        None => auth.accessible_clinic_ids.clone(),
    };

    let accrual_rows = tx
        .query(
            r#"SELECT "id"
               FROM "CompensationAccrual"
               WHERE "organizationId" = $1
                 AND "clinicId" = ANY($2)
                 AND "status" = 'EARNED'::"CompensationAccrualStatus"
                 AND "createdAt" >= $3
                 AND "createdAt" <= $4
               FOR UPDATE"#,
            &[org_id, &clinic_filter, &period_start_p, &period_end_p],
        )
        .await?;

    let accrual_ids: Vec<String> = accrual_rows.into_iter().map(|r| r.get(0)).collect();

    let accrual_lines: Vec<AccrualLineRow> = if accrual_ids.is_empty() {
        Vec::new()
    } else {
        tx.query(
            r#"SELECT "id", "userId", round("amount" * 100)::bigint
               FROM "CompensationAccrualLine"
               WHERE "accrualId" = ANY($1)
                 AND "organizationId" = $2"#,
            &[&accrual_ids, org_id],
        )
        .await?
        .into_iter()
        .map(|row| AccrualLineRow {
            id: row.get(0),
            user_id: row.get(1),
            amount: cents_to_f64(row.get::<_, i64>(2)),
        })
        .collect()
    };

    let salary_profiles: Vec<PayrollStaffCandidate> = if include_base_salary {
        let rows = if let Some(ref cid) = scoped_clinic_id {
            tx.query(
                r#"SELECT sp."id", sp."userId", sp."employeeCode", u."role"::text,
                          COALESCE(round(sp."baseSalary" * 100)::bigint, 0)
                   FROM "StaffProfile" sp
                   JOIN "User" u ON u."id" = sp."userId"
                   WHERE sp."organizationId" = $1
                     AND sp."active" = true
                     AND u."active" = true
                     AND sp."clinicId" = $2"#,
                &[org_id, cid],
            )
            .await?
        } else {
            tx.query(
                r#"SELECT sp."id", sp."userId", sp."employeeCode", u."role"::text,
                          COALESCE(round(sp."baseSalary" * 100)::bigint, 0)
                   FROM "StaffProfile" sp
                   JOIN "User" u ON u."id" = sp."userId"
                   WHERE sp."organizationId" = $1
                     AND sp."active" = true
                     AND u."active" = true
                     AND (sp."clinicId" IS NULL OR sp."clinicId" = ANY($2))"#,
                &[org_id, &clinic_filter],
            )
            .await?
        };
        rows.into_iter()
            .map(|r| PayrollStaffCandidate {
                id: r.get(0),
                user_id: r.get(1),
                employee_code: r.get(2),
                role: r.get(3),
                base_salary: cents_to_f64(r.get::<_, i64>(4)),
            })
            .collect()
    } else {
        Vec::new()
    };

    if accrual_lines.is_empty() && salary_profiles.is_empty() {
        return Err(ApiError::BadRequest(
            "No earned compensation accruals or eligible staff found for the payroll period.",
        ));
    }

    let workdays_by_profile: HashMap<String, HashSet<String>> = if include_base_salary {
        let log_rows = tx
            .query(
                r#"SELECT "staffProfileId", "clockInAt"
                   FROM "AttendanceLog"
                   WHERE "organizationId" = $1
                     AND "clinicId" = ANY($2)
                     AND "clockInAt" >= $3
                     AND "clockInAt" <= $4"#,
                &[org_id, &clinic_filter, &period_start_p, &period_end_p],
            )
            .await?;
        let mut by_profile: HashMap<String, HashSet<String>> = HashMap::new();
        for row in log_rows {
            let profile_id: String = row.get(0);
            let clock_in = row.get::<_, PrimitiveDateTime>(1).assume_utc();
            by_profile
                .entry(profile_id)
                .or_default()
                .insert(vietnam_date_key(clock_in));
        }
        by_profile
    } else {
        HashMap::new()
    };

    let mut accrual_user_ids: Vec<String> = accrual_lines
        .iter()
        .map(|line| line.user_id.clone())
        .collect();
    accrual_user_ids.sort();
    accrual_user_ids.dedup();

    let mut profile_by_user: HashMap<String, PayrollStaffCandidate> = HashMap::new();
    if !accrual_user_ids.is_empty() {
        let rows = tx
            .query(
                r#"SELECT sp."id", sp."userId", sp."employeeCode", u."role"::text,
                          COALESCE(round(sp."baseSalary" * 100)::bigint, 0)
                   FROM "StaffProfile" sp
                   JOIN "User" u ON u."id" = sp."userId"
                   WHERE sp."organizationId" = $1
                     AND sp."userId" = ANY($2)"#,
                &[org_id, &accrual_user_ids],
            )
            .await?;
        for row in rows {
            let user_id: String = row.get(1);
            profile_by_user.insert(
                user_id.clone(),
                PayrollStaffCandidate {
                    id: row.get(0),
                    user_id,
                    employee_code: row.get(2),
                    role: row.get(3),
                    base_salary: cents_to_f64(row.get::<_, i64>(4)),
                },
            );
        }
    }

    for profile in salary_profiles {
        profile_by_user.insert(profile.user_id.clone(), profile);
    }

    let mut line_ids_by_user: HashMap<String, Vec<String>> = HashMap::new();
    let mut commission_by_user: HashMap<String, f64> = HashMap::new();
    for line in &accrual_lines {
        line_ids_by_user
            .entry(line.user_id.clone())
            .or_default()
            .push(line.id.clone());
        *commission_by_user
            .entry(line.user_id.clone())
            .or_insert(0.0) += line.amount;
    }
    for user_id in profile_by_user.keys() {
        line_ids_by_user.entry(user_id.clone()).or_default();
    }

    let payroll_run_id = generate_id("pr_")?;
    tx.execute(
        r#"INSERT INTO "PayrollRun"
            ("id", "organizationId", "clinicId", "status", "periodStart", "periodEnd",
             "grossAmount", "deductionAmount", "netAmount", "generatedAt", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, 'DRAFT'::"PayrollStatus", $4, $5,
             0, 0, 0, $6, $6, $6
           )"#,
        &[
            &payroll_run_id,
            org_id,
            &scoped_clinic_id,
            &period_start_p,
            &period_end_p,
            &now_p,
        ],
    )
    .await?;

    let base_policy = BasePayrollPolicy {
        standard_workdays,
        tax_percent,
        insurance_percent,
        other_deduction_amount,
    };

    let mut sorted_users: Vec<String> = line_ids_by_user.keys().cloned().collect();
    sorted_users.sort();

    let mut gross_total = 0.0_f64;
    let mut deduction_total = 0.0_f64;
    let mut net_total = 0.0_f64;

    for user_id in sorted_users {
        let Some(profile) = profile_by_user.get(&user_id) else {
            continue;
        };
        let line_ids = line_ids_by_user.get(&user_id).cloned().unwrap_or_default();
        let commission_amount = round_2(commission_by_user.get(&user_id).copied().unwrap_or(0.0));
        let worked_days =
            i32::try_from(workdays_by_profile.get(&profile.id).map_or(0, HashSet::len))
                .unwrap_or(0);
        let effective = effective_payroll_policy_for_profile(
            policy.as_ref(),
            &profile.id,
            &profile.employee_code,
            &profile.role,
            base_policy,
        );
        let base_amount = if include_base_salary {
            prorated_base_salary(
                profile.base_salary,
                worked_days,
                effective.standard_workdays,
            )
        } else {
            0.0
        };
        let gross_line = round_2(base_amount + commission_amount);
        let tax_amount = ((gross_line * effective.tax_percent) / 100.0).round();
        let insurance_amount = ((gross_line * effective.insurance_percent) / 100.0).round();
        let line_deduction = round_2(
            (tax_amount + insurance_amount + effective.other_deduction_amount).min(gross_line),
        );
        let line_net = round_2((gross_line - line_deduction).max(0.0));

        let payroll_line_id = generate_id("prl_")?;
        let base_str = format_decimal_2(base_amount);
        let comm_str = format_decimal_2(commission_amount);
        let ded_str = format_decimal_2(line_deduction);
        let net_str = format_decimal_2(line_net);
        let metrics = json!({
            "compensationLineCount": line_ids.len(),
            "standardWorkdays": effective.standard_workdays,
            "workedDays": worked_days,
            "monthlyBaseSalary": profile.base_salary,
            "taxPercent": effective.tax_percent,
            "taxAmount": tax_amount,
            "insurancePercent": effective.insurance_percent,
            "insuranceAmount": insurance_amount,
            "otherDeductionAmount": effective.other_deduction_amount,
            "overrideSource": effective.source,
        });

        tx.execute(
            r#"INSERT INTO "PayrollLine"
                ("id", "payrollRunId", "staffProfileId", "employeeCode",
                 "baseAmount", "commissionAmount", "bonusAmount", "deductionAmount", "netAmount",
                 "metrics", "createdAt", "updatedAt")
               VALUES (
                 $1, $2, $3, $4,
                 $5::text::numeric, $6::text::numeric, 0, $7::text::numeric, $8::text::numeric,
                 $9, $10, $10
               )"#,
            &[
                &payroll_line_id,
                &payroll_run_id,
                &profile.id,
                &profile.employee_code,
                &base_str,
                &comm_str,
                &ded_str,
                &net_str,
                &metrics,
                &now_p,
            ],
        )
        .await?;

        gross_total = round_2(gross_total + gross_line);
        deduction_total = round_2(deduction_total + line_deduction);
        net_total = round_2(net_total + line_net);

        if !line_ids.is_empty() {
            tx.execute(
                r#"UPDATE "CompensationAccrualLine"
                   SET "payrollLineId" = $1, "updatedAt" = $2
                   WHERE "id" = ANY($3)
                     AND "organizationId" = $4"#,
                &[&payroll_line_id, &now_p, &line_ids, org_id],
            )
            .await?;
        }
    }

    if include_base_salary {
        // Accruals are consumed once, but base salary is recomputed for every
        // run. Two clinics may each pay their own worked days; one scope may not
        // pay the same person twice for overlapping dates.
        let duplicate = tx
            .query_opt(
                r#"SELECT 1
                   FROM "PayrollLine" mine
                   JOIN "PayrollLine" other
                     ON other."staffProfileId" = mine."staffProfileId"
                    AND other."payrollRunId" <> mine."payrollRunId"
                    AND other."baseAmount" > 0
                   JOIN "PayrollRun" run ON run."id" = other."payrollRunId"
                   WHERE mine."payrollRunId" = $1
                     AND mine."baseAmount" > 0
                     AND run."organizationId" = $2
                     AND run."status" <> 'VOID'::"PayrollStatus"
                     AND run."periodStart" <= $4
                     AND run."periodEnd" >= $3
                     AND ($5::text IS NULL OR run."clinicId" IS NULL OR run."clinicId" = $5)
                   LIMIT 1"#,
                &[
                    &payroll_run_id,
                    org_id,
                    &period_start_p,
                    &period_end_p,
                    &scoped_clinic_id,
                ],
            )
            .await?;
        if duplicate.is_some() {
            return Err(ApiError::Conflict(
                "Base salary for this period is already in another payroll run. Void that run or create this one without base salary.",
            ));
        }
    }

    let gross_total_str = format_decimal_2(gross_total);
    let ded_total_str = format_decimal_2(deduction_total);
    let net_total_str = format_decimal_2(net_total);

    tx.execute(
        r#"UPDATE "PayrollRun"
           SET "grossAmount" = $1::text::numeric,
               "deductionAmount" = $2::text::numeric,
               "netAmount" = $3::text::numeric,
               "updatedAt" = $4
           WHERE "id" = $5"#,
        &[
            &gross_total_str,
            &ded_total_str,
            &net_total_str,
            &now_p,
            &payroll_run_id,
        ],
    )
    .await?;

    if !accrual_ids.is_empty() {
        tx.execute(
            r#"UPDATE "CompensationAccrual"
               SET "payrollRunId" = $1,
                   "status" = 'APPROVED'::"CompensationAccrualStatus",
                   "updatedAt" = $2
               WHERE "id" = ANY($3)
                 AND "organizationId" = $4"#,
            &[&payroll_run_id, &now_p, &accrual_ids, org_id],
        )
        .await?;
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: actor_id.as_deref(),
            action: "payroll.run_created_from_accruals",
            entity_type: "PayrollRun",
            entity_id: Some(&payroll_run_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "periodStart": format_iso_utc(period_start),
                "periodEnd": format_iso_utc(period_end),
                "clinicId": scoped_clinic_id,
                "accrualCount": accrual_ids.len(),
                "includeBaseSalary": include_base_salary,
                "standardWorkdays": standard_workdays,
                "taxPercent": tax_percent,
                "insurancePercent": insurance_percent,
                "otherDeductionAmount": other_deduction_amount,
                "grossAmount": gross_total,
                "deductionAmount": deduction_total,
                "netAmount": net_total,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(StaffActionResponse {
            ok: true,
            id: payroll_run_id,
            status: Some("DRAFT".to_owned()),
            imported_count: None,
            released_line_count: None,
            gross_amount: Some(gross_total),
            deduction_amount: Some(deduction_total),
            net_amount: Some(net_total),
        }),
    ))
}

// ============================================================================
// 2. `updatePayrollPolicyAction`
// ============================================================================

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

    let include_base_salary = parse_flexible_bool(payload.include_base_salary.as_ref(), false);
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
    let tax_str = format_decimal_2(tax_percent);
    let ins_str = format_decimal_2(insurance_percent);
    let other_str = format_decimal_2(other_deduction_amount);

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
            actor_id: actor_id.as_deref(),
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

// ============================================================================
// 3. `importPayrollPoliciesAction`
// ============================================================================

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
        let other_deduction = row
            .get("other_deduction_vnd")
            .and_then(|v| parse_money_str(v).ok().flatten())
            .unwrap_or(0.0)
            .max(0.0);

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
        let tax_str = format_decimal_2(tax_percent);
        let ins_str = format_decimal_2(insurance_percent);
        let other_str = format_decimal_2(other_deduction);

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
                actor_id: actor_id.as_deref(),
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

// ============================================================================
// 4. `createStaffShiftAction`
// ============================================================================

pub async fn create_staff_shift(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateStaffShiftRequest>,
) -> ApiResult<(StatusCode, Json<StaffActionResponse>)> {
    auth.require_view(ViewKey::Staff)?;
    auth.require_action(ActionKey::StaffManage)?;

    let staff_profile_id = require_trimmed(
        &payload.staff_profile_id,
        MAX_ID_LEN,
        "staffProfileId is required.",
    )?;
    let clinic_id = require_trimmed(&payload.clinic_id, MAX_ID_LEN, "clinicId is required.")?;
    let starts_at = parse_vietnam_date_time(&payload.date, &payload.start_time)
        .ok_or(ApiError::BadRequest("Invalid shift start date or time."))?;
    let ends_at = parse_vietnam_date_time(&payload.date, &payload.end_time)
        .ok_or(ApiError::BadRequest("Invalid shift end date or time."))?;
    if starts_at >= ends_at {
        return Err(ApiError::BadRequest(
            "Shift start must be before shift end.",
        ));
    }
    if !auth.accessible_clinic_ids.contains(&clinic_id) {
        return Err(ApiError::Forbidden);
    }

    let role_on_shift = normalize_optional_str(
        payload.role_on_shift.as_deref(),
        MAX_TEXT_LEN,
        "roleOnShift is too long.",
    )?;
    let notes =
        normalize_optional_str(payload.notes.as_deref(), MAX_NOTE_LEN, "notes is too long.")?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let starts_at_p = to_utc_primitive(starts_at);
    let ends_at_p = to_utc_primitive(ends_at);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let profile = find_scoped_staff_profile(&tx, &auth, &staff_profile_id)
        .await?
        .ok_or(ApiError::NotFound)?;

    let shift_id = generate_id("shift_")?;
    tx.execute(
        r#"INSERT INTO "StaffShift"
            ("id", "organizationId", "clinicId", "staffProfileId", "status",
             "roleOnShift", "startsAt", "endsAt", "notes", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, 'SCHEDULED'::"StaffShiftStatus",
             $5, $6, $7, $8, $9, $9
           )"#,
        &[
            &shift_id,
            org_id,
            &clinic_id,
            &profile.id,
            &role_on_shift,
            &starts_at_p,
            &ends_at_p,
            &notes,
            &now_p,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: actor_id.as_deref(),
            action: "staff_shift.created",
            entity_type: "StaffShift",
            entity_id: Some(&shift_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "staffProfileId": profile.id,
                "clinicId": clinic_id,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(StaffActionResponse::simple(
            shift_id,
            Some("SCHEDULED".to_owned()),
        )),
    ))
}

// ============================================================================
// 5. `clockInStaffAction`
// ============================================================================

pub async fn clock_in_staff(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<ClockInStaffRequest>,
) -> ApiResult<(StatusCode, Json<StaffActionResponse>)> {
    auth.require_view(ViewKey::Staff)?;
    auth.require_action(ActionKey::StaffManage)?;

    let staff_profile_id = require_trimmed(
        &payload.staff_profile_id,
        MAX_ID_LEN,
        "staffProfileId is required.",
    )?;
    let clinic_id = require_trimmed(&payload.clinic_id, MAX_ID_LEN, "clinicId is required.")?;
    if !auth.accessible_clinic_ids.contains(&clinic_id) {
        return Err(ApiError::Forbidden);
    }
    let note = normalize_optional_str(payload.note.as_deref(), MAX_NOTE_LEN, "note is too long.")?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let profile = find_scoped_staff_profile(&tx, &auth, &staff_profile_id)
        .await?
        .ok_or(ApiError::NotFound)?;

    lock_resources_ordered(&tx, &[("staff_attendance", &profile.id)]).await?;

    let has_open = tx
        .query_opt(
            r#"SELECT "id"
               FROM "AttendanceLog"
               WHERE "staffProfileId" = $1
                 AND "organizationId" = $2
                 AND "clockOutAt" IS NULL
               LIMIT 1"#,
            &[&profile.id, org_id],
        )
        .await?
        .is_some();
    if has_open {
        return Err(ApiError::Conflict(
            "Staff member already has an open attendance session.",
        ));
    }

    let log_id = generate_id("att_")?;
    tx.execute(
        r#"INSERT INTO "AttendanceLog"
            ("id", "organizationId", "clinicId", "staffProfileId", "clockInAt",
             "source", "note", "adjusted", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5,
             'STAFF'::"MobileAppType", $6, false, $5, $5
           )"#,
        &[&log_id, org_id, &clinic_id, &profile.id, &now_p, &note],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: actor_id.as_deref(),
            action: "attendance.clock_in",
            entity_type: "AttendanceLog",
            entity_id: Some(&log_id),
            ip_address: client_ip.as_deref(),
            metadata: None,
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(StaffActionResponse::simple(log_id, None)),
    ))
}

// ============================================================================
// 6. `clockOutStaffAction`
// ============================================================================

pub async fn clock_out_staff(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<ClockOutStaffRequest>,
) -> ApiResult<(StatusCode, Json<StaffActionResponse>)> {
    auth.require_view(ViewKey::Staff)?;
    auth.require_action(ActionKey::StaffManage)?;

    let attendance_log_id = require_trimmed(
        &payload.attendance_log_id,
        MAX_ID_LEN,
        "attendanceLogId is required.",
    )?;
    let out_status =
        normalize_optional_str(payload.out_status.as_deref(), 64, "outStatus is too long.")?
            .unwrap_or_else(|| "NORMAL".to_owned());

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    lock_resources_ordered(&tx, &[("attendance_log", &attendance_log_id)]).await?;

    let updated = tx
        .query_opt(
            r#"UPDATE "AttendanceLog"
               SET "clockOutAt" = $1,
                   "outStatus" = $2,
                   "updatedAt" = $1
               WHERE "id" = $3
                 AND "organizationId" = $4
                 AND "clinicId" = ANY($5)
                 AND "clockOutAt" IS NULL
               RETURNING "id""#,
            &[
                &now_p,
                &out_status,
                &attendance_log_id,
                org_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?;

    if updated.is_none() {
        return Err(ApiError::NotFound);
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: actor_id.as_deref(),
            action: "attendance.clock_out",
            entity_type: "AttendanceLog",
            entity_id: Some(&attendance_log_id),
            ip_address: client_ip.as_deref(),
            metadata: None,
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(StaffActionResponse::simple(
            attendance_log_id,
            Some(out_status),
        )),
    ))
}

// ============================================================================
// 7. `createLeaveRequestAction`
// ============================================================================

pub async fn create_leave_request(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateLeaveRequestRequest>,
) -> ApiResult<(StatusCode, Json<StaffActionResponse>)> {
    auth.require_view(ViewKey::Staff)?;
    auth.require_action(ActionKey::StaffManage)?;

    let staff_profile_id = require_trimmed(
        &payload.staff_profile_id,
        MAX_ID_LEN,
        "staffProfileId is required.",
    )?;
    let now = OffsetDateTime::now_utc();
    let starts_at = parse_vietnam_date_start(&payload.starts_at)
        .ok_or(ApiError::BadRequest("Invalid startsAt date."))?;
    let ends_at = match payload.ends_at.as_deref().map(str::trim) {
        Some(raw) if !raw.is_empty() => {
            parse_vietnam_date_end(raw).ok_or(ApiError::BadRequest("Invalid endsAt date."))?
        }
        _ => now,
    };
    if starts_at > ends_at {
        return Err(ApiError::BadRequest(
            "startsAt must be on or before endsAt.",
        ));
    }

    let leave_type =
        normalize_optional_str(payload.leave_type.as_deref(), 64, "leaveType is too long.")?
            .unwrap_or_else(|| "ANNUAL".to_owned());
    let hours = parse_optional_money(payload.hours.as_ref())?;
    if let Some(h) = hours
        && h <= 0.0
    {
        return Err(ApiError::BadRequest("hours must be greater than zero."));
    }
    let reason = normalize_optional_str(
        payload.reason.as_deref(),
        MAX_NOTE_LEN,
        "reason is too long.",
    )?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let starts_at_p = to_utc_primitive(starts_at);
    let ends_at_p = to_utc_primitive(ends_at);
    let now_p = to_utc_primitive(now);

    let should_approve_immediately = starts_at <= vietnam_start_of_today(now);
    let status = if should_approve_immediately {
        "APPROVED"
    } else {
        "REQUESTED"
    };
    let decision_note: Option<&str> = if should_approve_immediately {
        Some(concat!(
            "Quản lý tạo nghỉ khẩn cấp trong ngày ",
            "nên hệ thống ghi nhận đã duyệt.",
        ))
    } else {
        None
    };

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let profile = find_scoped_staff_profile(&tx, &auth, &staff_profile_id)
        .await?
        .ok_or(ApiError::NotFound)?;

    let leave_id = generate_id("leave_")?;
    let hours_str = hours.map(format_decimal_2);

    tx.execute(
        r#"INSERT INTO "LeaveRequest"
            ("id", "organizationId", "clinicId", "staffProfileId", "leaveType",
             "status", "startsAt", "endsAt", "hours", "reason", "decisionNote",
             "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5,
             $6::text::"LeaveStatus", $7, $8, $9::text::numeric, $10, $11,
             $12, $12
           )"#,
        &[
            &leave_id,
            org_id,
            &profile.clinic_id,
            &profile.id,
            &leave_type,
            &status,
            &starts_at_p,
            &ends_at_p,
            &hours_str,
            &reason,
            &decision_note,
            &now_p,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: actor_id.as_deref(),
            action: if should_approve_immediately {
                "leave_request.created_approved_same_day"
            } else {
                "leave_request.created"
            },
            entity_type: "LeaveRequest",
            entity_id: Some(&leave_id),
            ip_address: client_ip.as_deref(),
            metadata: None,
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(StaffActionResponse::simple(
            leave_id,
            Some(status.to_owned()),
        )),
    ))
}

// ============================================================================
// 8. `updateLeaveRequestStatusAction`
// ============================================================================

pub async fn update_leave_request_status(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateLeaveRequestStatusRequest>,
) -> ApiResult<(StatusCode, Json<StaffActionResponse>)> {
    auth.require_view(ViewKey::Staff)?;
    auth.require_action(ActionKey::StaffManage)?;

    let leave_request_id = require_trimmed(
        &payload.leave_request_id,
        MAX_ID_LEN,
        "leaveRequestId is required.",
    )?;
    let next_status = match payload.status.trim() {
        "APPROVED" => "APPROVED",
        "REJECTED" => "REJECTED",
        _ => {
            return Err(ApiError::BadRequest("status must be APPROVED or REJECTED."));
        }
    };
    let decision_note = normalize_optional_str(
        payload.decision_note.as_deref(),
        MAX_NOTE_LEN,
        "decisionNote is too long.",
    )?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    lock_resources_ordered(&tx, &[("leave_request", &leave_request_id)]).await?;

    let updated = tx
        .query_opt(
            r#"UPDATE "LeaveRequest"
               SET "status" = $1::text::"LeaveStatus",
                   "decisionNote" = $2,
                   "updatedAt" = $3
               WHERE "id" = $4
                 AND "organizationId" = $5
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($6))
               RETURNING "id""#,
            &[
                &next_status,
                &decision_note,
                &now_p,
                &leave_request_id,
                org_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?;

    if updated.is_none() {
        return Err(ApiError::NotFound);
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: actor_id.as_deref(),
            action: if next_status == "APPROVED" {
                "leave_request.approved"
            } else {
                "leave_request.rejected"
            },
            entity_type: "LeaveRequest",
            entity_id: Some(&leave_request_id),
            ip_address: client_ip.as_deref(),
            metadata: None,
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(StaffActionResponse::simple(
            leave_request_id,
            Some(next_status.to_owned()),
        )),
    ))
}

// ============================================================================
// 9. `adjustAttendanceLogAction`
// ============================================================================

pub async fn adjust_attendance_log(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<AdjustAttendanceLogRequest>,
) -> ApiResult<(StatusCode, Json<StaffActionResponse>)> {
    auth.require_view(ViewKey::Staff)?;
    auth.require_action(ActionKey::StaffManage)?;

    let attendance_log_id = require_trimmed(
        &payload.attendance_log_id,
        MAX_ID_LEN,
        "attendanceLogId is required.",
    )?;
    let clock_in_at = parse_vietnam_date_time(&payload.clock_in_date, &payload.clock_in_time)
        .ok_or(ApiError::BadRequest("Invalid clockIn date or time."))?;

    let out_date = payload
        .clock_out_date
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty());
    let out_time = payload
        .clock_out_time
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty());

    let clock_out_at = match (out_date, out_time) {
        (Some(d), Some(t)) => {
            let parsed = parse_vietnam_date_time(d, t)
                .ok_or(ApiError::BadRequest("Invalid clockOut date or time."))?;
            if clock_in_at >= parsed {
                return Err(ApiError::BadRequest(
                    "clockInAt must be earlier than clockOutAt.",
                ));
            }
            Some(parsed)
        }
        (None, None) => None,
        _ => {
            return Err(ApiError::BadRequest(
                "Both clockOutDate and clockOutTime are required when setting clock out.",
            ));
        }
    };

    let out_status =
        normalize_optional_str(payload.out_status.as_deref(), 64, "outStatus is too long.")?
            .unwrap_or_else(|| "ADJUSTED".to_owned());
    let note = normalize_optional_str(payload.note.as_deref(), MAX_NOTE_LEN, "note is too long.")?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let clock_in_p = to_utc_primitive(clock_in_at);
    let clock_out_p = clock_out_at.map(to_utc_primitive);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    lock_resources_ordered(&tx, &[("attendance_log", &attendance_log_id)]).await?;

    let updated = tx
        .query_opt(
            r#"UPDATE "AttendanceLog"
               SET "clockInAt" = $1,
                   "clockOutAt" = $2,
                   "outStatus" = $3,
                   "note" = $4,
                   "adjusted" = true,
                   "updatedAt" = $5
               WHERE "id" = $6
                 AND "organizationId" = $7
                 AND "clinicId" = ANY($8)
               RETURNING "id""#,
            &[
                &clock_in_p,
                &clock_out_p,
                &out_status,
                &note,
                &now_p,
                &attendance_log_id,
                org_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?;

    if updated.is_none() {
        return Err(ApiError::NotFound);
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: actor_id.as_deref(),
            action: "attendance.adjusted",
            entity_type: "AttendanceLog",
            entity_id: Some(&attendance_log_id),
            ip_address: client_ip.as_deref(),
            metadata: None,
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(StaffActionResponse::simple(
            attendance_log_id,
            Some(out_status),
        )),
    ))
}

// ============================================================================
// 10. `approvePayrollRunAction`
// ============================================================================

pub async fn approve_payroll_run(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<PayrollRunActionRequest>,
) -> ApiResult<(StatusCode, Json<StaffActionResponse>)> {
    auth.require_view(ViewKey::Staff)?;
    auth.require_action(ActionKey::PayrollManage)?;

    let payroll_run_id = require_trimmed(
        &payload.payroll_run_id,
        MAX_ID_LEN,
        "payrollRunId is required.",
    )?;
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    lock_resources_ordered(&tx, &[("payroll_run", &payroll_run_id)]).await?;

    let row = tx
        .query_opt(
            r#"SELECT "id", "status"::text, round("netAmount" * 100)::bigint
               FROM "PayrollRun"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND (("clinicId" IS NULL AND $4) OR "clinicId" = ANY($3))
               FOR UPDATE"#,
            &[
                &payroll_run_id,
                org_id,
                &auth.accessible_clinic_ids,
                &can_use_all_clinics(auth.session.role_context()),
            ],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let status: String = row.get(1);
    if status != "DRAFT" {
        return Err(ApiError::Conflict(
            "Only DRAFT payroll runs can be approved.",
        ));
    }
    require_payroll_separation(&tx, &auth, &payroll_run_id).await?;
    let net_amount = cents_to_f64(row.get::<_, i64>(2));

    tx.execute(
        r#"UPDATE "PayrollRun"
           SET "status" = 'APPROVED'::"PayrollStatus",
               "approvedAt" = $1,
               "updatedAt" = $1
           WHERE "id" = $2"#,
        &[&now_p, &payroll_run_id],
    )
    .await?;

    tx.execute(
        r#"UPDATE "CompensationAccrual"
           SET "status" = 'APPROVED'::"CompensationAccrualStatus",
               "updatedAt" = $1
           WHERE "payrollRunId" = $2
             AND "organizationId" = $3"#,
        &[&now_p, &payroll_run_id, org_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: actor_id.as_deref(),
            action: "payroll.run_approved",
            entity_type: "PayrollRun",
            entity_id: Some(&payroll_run_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "netAmount": net_amount })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(StaffActionResponse::simple(
            payroll_run_id,
            Some("APPROVED".to_owned()),
        )),
    ))
}

// ============================================================================
// 11. `markPayrollRunPaidAction`
// ============================================================================

pub async fn mark_payroll_run_paid(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<PayrollRunActionRequest>,
) -> ApiResult<(StatusCode, Json<StaffActionResponse>)> {
    auth.require_view(ViewKey::Staff)?;
    auth.require_action(ActionKey::PayrollManage)?;

    let payroll_run_id = require_trimmed(
        &payload.payroll_run_id,
        MAX_ID_LEN,
        "payrollRunId is required.",
    )?;
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    lock_resources_ordered(&tx, &[("payroll_run", &payroll_run_id)]).await?;

    let row = tx
        .query_opt(
            r#"SELECT "id", "status"::text, round("netAmount" * 100)::bigint
               FROM "PayrollRun"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND (("clinicId" IS NULL AND $4) OR "clinicId" = ANY($3))
               FOR UPDATE"#,
            &[
                &payroll_run_id,
                org_id,
                &auth.accessible_clinic_ids,
                &can_use_all_clinics(auth.session.role_context()),
            ],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let status: String = row.get(1);
    if status != "APPROVED" {
        return Err(ApiError::Conflict(
            "Only APPROVED payroll runs can be marked paid.",
        ));
    }
    require_payroll_separation(&tx, &auth, &payroll_run_id).await?;
    let net_amount = cents_to_f64(row.get::<_, i64>(2));

    tx.execute(
        r#"UPDATE "PayrollRun"
           SET "status" = 'PAID'::"PayrollStatus",
               "paidAt" = $1,
               "updatedAt" = $1
           WHERE "id" = $2"#,
        &[&now_p, &payroll_run_id],
    )
    .await?;

    tx.execute(
        r#"UPDATE "CompensationAccrual"
           SET "status" = 'PAID'::"CompensationAccrualStatus",
               "updatedAt" = $1
           WHERE "payrollRunId" = $2
             AND "organizationId" = $3"#,
        &[&now_p, &payroll_run_id, org_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: actor_id.as_deref(),
            action: "payroll.run_paid",
            entity_type: "PayrollRun",
            entity_id: Some(&payroll_run_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "netAmount": net_amount })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(StaffActionResponse::simple(
            payroll_run_id,
            Some("PAID".to_owned()),
        )),
    ))
}

// ============================================================================
// 12. `voidPayrollRunAction`
// ============================================================================

pub async fn void_payroll_run(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<PayrollRunActionRequest>,
) -> ApiResult<(StatusCode, Json<StaffActionResponse>)> {
    auth.require_view(ViewKey::Staff)?;
    auth.require_action(ActionKey::PayrollManage)?;

    let payroll_run_id = require_trimmed(
        &payload.payroll_run_id,
        MAX_ID_LEN,
        "payrollRunId is required.",
    )?;
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    lock_resources_ordered(&tx, &[("payroll_run", &payroll_run_id)]).await?;

    let row = tx
        .query_opt(
            r#"SELECT "id", "status"::text
               FROM "PayrollRun"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND (("clinicId" IS NULL AND $4) OR "clinicId" = ANY($3))
               FOR UPDATE"#,
            &[
                &payroll_run_id,
                org_id,
                &auth.accessible_clinic_ids,
                &can_use_all_clinics(auth.session.role_context()),
            ],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let status: String = row.get(1);
    if status == "PAID" || status == "VOID" {
        return Err(ApiError::Conflict(
            "Paid or already voided payroll runs cannot be voided.",
        ));
    }

    let line_rows = tx
        .query(
            r#"SELECT "id"
               FROM "PayrollLine"
               WHERE "payrollRunId" = $1"#,
            &[&payroll_run_id],
        )
        .await?;
    let line_ids: Vec<String> = line_rows.into_iter().map(|r| r.get(0)).collect();
    let released_line_count = line_ids.len();

    if !line_ids.is_empty() {
        tx.execute(
            r#"UPDATE "CompensationAccrualLine"
               SET "payrollLineId" = NULL,
                   "updatedAt" = $1
               WHERE "payrollLineId" = ANY($2)
                 AND "organizationId" = $3"#,
            &[&now_p, &line_ids, org_id],
        )
        .await?;
    }

    tx.execute(
        r#"DELETE FROM "PayrollLine"
           WHERE "payrollRunId" = $1"#,
        &[&payroll_run_id],
    )
    .await?;

    tx.execute(
        r#"UPDATE "CompensationAccrual"
           SET "payrollRunId" = NULL,
               "status" = 'EARNED'::"CompensationAccrualStatus",
               "updatedAt" = $1
           WHERE "payrollRunId" = $2
             AND "organizationId" = $3"#,
        &[&now_p, &payroll_run_id, org_id],
    )
    .await?;

    tx.execute(
        r#"UPDATE "PayrollRun"
           SET "status" = 'VOID'::"PayrollStatus",
               "updatedAt" = $1
           WHERE "id" = $2"#,
        &[&now_p, &payroll_run_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: actor_id.as_deref(),
            action: "payroll.run_voided",
            entity_type: "PayrollRun",
            entity_id: Some(&payroll_run_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "releasedLineCount": released_line_count })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(StaffActionResponse {
            ok: true,
            id: payroll_run_id,
            status: Some("VOID".to_owned()),
            imported_count: None,
            released_line_count: Some(released_line_count),
            gross_amount: None,
            deduction_amount: None,
            net_amount: None,
        }),
    ))
}

// ============================================================================
// 13. `clockInCurrentStaffAction` (Employee App — strictly self-bound)
// ============================================================================

pub async fn clock_in_current_staff(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<ClockInCurrentStaffRequest>,
) -> ApiResult<(StatusCode, Json<StaffActionResponse>)> {
    auth.require_view(ViewKey::EmployeeApp)?;

    let note = normalize_optional_str(payload.note.as_deref(), MAX_NOTE_LEN, "note is too long.")?;
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let profile = find_current_staff_profile(&tx, &auth)
        .await?
        .ok_or(ApiError::NotFound)?;

    let clinic_id = preferred_clinic_id(&auth, profile.clinic_id.as_deref()).ok_or(
        ApiError::BadRequest("No active clinic assigned to staff profile."),
    )?;

    lock_resources_ordered(&tx, &[("staff_attendance", &profile.id)]).await?;

    let has_open = tx
        .query_opt(
            r#"SELECT "id"
               FROM "AttendanceLog"
               WHERE "staffProfileId" = $1
                 AND "organizationId" = $2
                 AND "clockOutAt" IS NULL
               LIMIT 1"#,
            &[&profile.id, org_id],
        )
        .await?
        .is_some();
    if has_open {
        return Err(ApiError::Conflict(
            "You already have an open attendance session.",
        ));
    }

    let log_id = generate_id("att_")?;
    tx.execute(
        r#"INSERT INTO "AttendanceLog"
            ("id", "organizationId", "clinicId", "staffProfileId", "clockInAt",
             "source", "note", "adjusted", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5,
             'STAFF'::"MobileAppType", $6, false, $5, $5
           )"#,
        &[&log_id, org_id, &clinic_id, &profile.id, &now_p, &note],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: actor_id.as_deref(),
            action: "employee_app.clock_in",
            entity_type: "AttendanceLog",
            entity_id: Some(&log_id),
            ip_address: client_ip.as_deref(),
            metadata: None,
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(StaffActionResponse::simple(log_id, None)),
    ))
}

// ============================================================================
// 14. `clockOutCurrentStaffAction` (Employee App — strictly self-bound)
// ============================================================================

pub async fn clock_out_current_staff(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<ClockOutCurrentStaffRequest>,
) -> ApiResult<(StatusCode, Json<StaffActionResponse>)> {
    auth.require_view(ViewKey::EmployeeApp)?;

    let out_status = normalize_self_out_status(payload.out_status.as_deref());
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let profile = find_current_staff_profile(&tx, &auth)
        .await?
        .ok_or(ApiError::NotFound)?;

    lock_resources_ordered(&tx, &[("staff_attendance", &profile.id)]).await?;

    let open_row = tx
        .query_opt(
            r#"SELECT "id"
               FROM "AttendanceLog"
               WHERE "organizationId" = $1
                 AND "staffProfileId" = $2
                 AND "clinicId" = ANY($3)
                 AND "clockOutAt" IS NULL
               ORDER BY "clockInAt" DESC
               LIMIT 1
               FOR UPDATE"#,
            &[org_id, &profile.id, &auth.accessible_clinic_ids],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let log_id: String = open_row.get(0);
    tx.execute(
        r#"UPDATE "AttendanceLog"
           SET "clockOutAt" = $1,
               "outStatus" = $2,
               "updatedAt" = $1
           WHERE "id" = $3
             AND "staffProfileId" = $4
             AND "organizationId" = $5"#,
        &[&now_p, &out_status, &log_id, &profile.id, org_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: actor_id.as_deref(),
            action: "employee_app.clock_out",
            entity_type: "AttendanceLog",
            entity_id: Some(&log_id),
            ip_address: client_ip.as_deref(),
            metadata: None,
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(StaffActionResponse::simple(
            log_id,
            Some(out_status.to_owned()),
        )),
    ))
}

// ============================================================================
// 15. `createCurrentStaffLeaveRequestAction` (Employee App — strictly self-bound)
// ============================================================================

pub async fn create_current_staff_leave_request(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateCurrentStaffLeaveRequest>,
) -> ApiResult<(StatusCode, Json<StaffActionResponse>)> {
    auth.require_view(ViewKey::EmployeeApp)?;

    let leave_type = normalize_self_leave_type(&payload.leave_type)
        .ok_or(ApiError::BadRequest("Invalid leaveType."))?;
    let now = OffsetDateTime::now_utc();
    let starts_at = parse_vietnam_date_start(&payload.starts_at)
        .ok_or(ApiError::BadRequest("Invalid startsAt date."))?;
    let ends_at = match payload.ends_at.as_deref().map(str::trim) {
        Some(raw) if !raw.is_empty() => {
            parse_vietnam_date_end(raw).ok_or(ApiError::BadRequest("Invalid endsAt date."))?
        }
        _ => now,
    };
    if starts_at > ends_at {
        return Err(ApiError::BadRequest(
            "startsAt must be on or before endsAt.",
        ));
    }

    let hours = parse_optional_money(payload.hours.as_ref())?;
    if let Some(h) = hours
        && h <= 0.0
    {
        return Err(ApiError::BadRequest("hours must be greater than zero."));
    }
    let reason = normalize_optional_str(
        payload.reason.as_deref(),
        MAX_NOTE_LEN,
        "reason is too long.",
    )?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let starts_at_p = to_utc_primitive(starts_at);
    let ends_at_p = to_utc_primitive(ends_at);
    let now_p = to_utc_primitive(now);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let profile = find_current_staff_profile(&tx, &auth)
        .await?
        .ok_or(ApiError::NotFound)?;

    let leave_id = generate_id("leave_")?;
    let hours_str = hours.map(format_decimal_2);

    tx.execute(
        r#"INSERT INTO "LeaveRequest"
            ("id", "organizationId", "clinicId", "staffProfileId", "leaveType",
             "status", "startsAt", "endsAt", "hours", "reason", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5,
             'REQUESTED'::"LeaveStatus", $6, $7, $8::text::numeric, $9, $10, $10
           )"#,
        &[
            &leave_id,
            org_id,
            &profile.clinic_id,
            &profile.id,
            &leave_type,
            &starts_at_p,
            &ends_at_p,
            &hours_str,
            &reason,
            &now_p,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: actor_id.as_deref(),
            action: "employee_app.leave_requested",
            entity_type: "LeaveRequest",
            entity_id: Some(&leave_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "leaveType": leave_type })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(StaffActionResponse::simple(
            leave_id,
            Some("REQUESTED".to_owned()),
        )),
    ))
}

// ============================================================================
// Scoped DB Helpers
// ============================================================================

async fn find_scoped_staff_profile(
    tx: &Transaction<'_>,
    auth: &AuthContext,
    staff_profile_id: &str,
) -> ApiResult<Option<ScopedStaffProfile>> {
    let row = tx
        .query_opt(
            r#"SELECT "id", "clinicId"
               FROM "StaffProfile"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($3))"#,
            &[
                &staff_profile_id,
                &auth.session.organization_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?;

    Ok(row.map(|r| ScopedStaffProfile {
        id: r.get(0),
        clinic_id: r.get(1),
    }))
}

async fn find_current_staff_profile(
    tx: &Transaction<'_>,
    auth: &AuthContext,
) -> ApiResult<Option<ScopedStaffProfile>> {
    ensure_staff_profiles(tx, auth, true).await?;

    let row = tx
        .query_opt(
            r#"SELECT sp."id", sp."clinicId"
               FROM "StaffProfile" sp
               JOIN "User" u ON u."id" = sp."userId"
               WHERE sp."organizationId" = $1
                 AND sp."userId" = $2
                 AND sp."active" = true
                 AND u."active" = true
                 AND (sp."clinicId" IS NULL OR sp."clinicId" = ANY($3))
               LIMIT 1"#,
            &[
                &auth.session.organization_id,
                &auth.session.user_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?;

    Ok(row.map(|r| ScopedStaffProfile {
        id: r.get(0),
        clinic_id: r.get(1),
    }))
}

pub(crate) async fn ensure_staff_profiles(
    tx: &Transaction<'_>,
    auth: &AuthContext,
    self_only: bool,
) -> ApiResult<()> {
    let org_id = &auth.session.organization_id;
    let user_id = &auth.session.user_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let payroll_roles: Vec<String> = PAYROLL_USER_ROLES.iter().map(|r| (*r).to_owned()).collect();

    let missing_rows = tx
        .query(
            r#"SELECT u."id", u."role"::text, u."active",
                      (SELECT uc."clinicId"
                       FROM "UserClinic" uc
                       WHERE uc."userId" = u."id"
                         AND uc."clinicId" = ANY($4)
                       LIMIT 1)
               FROM "User" u
               LEFT JOIN "StaffProfile" sp ON sp."userId" = u."id"
               WHERE u."organizationId" = $1
                 AND sp."id" IS NULL
                 AND u."role"::text = ANY($2)
                 AND ($3::boolean = false OR u."id" = $5)
                 AND EXISTS (
                   SELECT 1
                   FROM "UserClinic" uc2
                   WHERE uc2."userId" = u."id"
                     AND uc2."clinicId" = ANY($4)
                 )
               ORDER BY u."fullName" ASC"#,
            &[org_id, &payroll_roles, &self_only, clinic_ids, user_id],
        )
        .await?;

    if missing_rows.is_empty() {
        return Ok(());
    }

    let count_row = tx
        .query_one(
            r#"SELECT COUNT(*)
               FROM "StaffProfile"
               WHERE "organizationId" = $1"#,
            &[org_id],
        )
        .await?;
    let mut count: i64 = count_row.get(0);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    for row in missing_rows {
        let uid: String = row.get(0);
        let role_str: String = row.get(1);
        let active: bool = row.get(2);
        let first_clinic_id: Option<String> = row.get(3);
        let clinic_id = first_clinic_id.or_else(|| auth.session.active_clinic_id.clone());

        let profile_id = generate_id("sp_")?;
        let title = role_title(&role_str);

        // Another request may create the same profile, or the next employee code
        // may already be taken; only the second case needs another number.
        loop {
            count += 1;
            let employee_code = format!("NV{count:06}");
            let created = tx
                .execute(
                    r#"INSERT INTO "StaffProfile"
                ("id", "organizationId", "userId", "clinicId", "employeeCode",
                 "title", "department", "contractType", "active", "createdAt", "updatedAt")
               VALUES ($1, $2, $3, $4, $5, $6, 'Clinic operations', 'FULL_TIME', $7, $8, $8)
               ON CONFLICT DO NOTHING"#,
                    &[
                        &profile_id,
                        org_id,
                        &uid,
                        &clinic_id,
                        &employee_code,
                        &title,
                        &active,
                        &now_p,
                    ],
                )
                .await?;
            if created > 0
                || tx
                    .query_opt(
                        r#"SELECT 1 FROM "StaffProfile" WHERE "userId" = $1"#,
                        &[&uid],
                    )
                    .await?
                    .is_some()
            {
                break;
            }
        }
    }

    Ok(())
}

async fn find_payroll_policy(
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

fn preferred_clinic_id(auth: &AuthContext, profile_clinic_id: Option<&str>) -> Option<String> {
    if let Some(cid) = profile_clinic_id
        && auth
            .accessible_clinic_ids
            .iter()
            .any(|allowed| allowed == cid)
    {
        return Some(cid.to_owned());
    }

    auth.session
        .active_clinic_id
        .clone()
        .filter(|cid| auth.accessible_clinic_ids.contains(cid))
        .or_else(|| auth.accessible_clinic_ids.first().cloned())
}

// ============================================================================
// Payroll Calculation & CSV Helpers
// ============================================================================

fn effective_payroll_policy_for_profile(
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
        Some(v) if v.is_finite() && v >= 0.0 => v.min(MAX_MONEY_VALUE),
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

fn prorated_base_salary(monthly_base_salary: f64, worked_days: i32, standard_workdays: i32) -> f64 {
    if monthly_base_salary <= 0.0 || standard_workdays <= 0 {
        return 0.0;
    }
    let effective_days = worked_days.clamp(0, standard_workdays);
    ((monthly_base_salary / f64::from(standard_workdays)) * f64::from(effective_days)).round()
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

// ============================================================================
// Validation & Parsing Helpers
// ============================================================================

fn database_actor_id(user_id: &str) -> Option<String> {
    if user_id.starts_with("demo-") {
        None
    } else {
        Some(user_id.to_owned())
    }
}

fn role_title(role: &str) -> &'static str {
    match AppRole::from_db_str(role) {
        Some(AppRole::Owner) => "Owner",
        Some(AppRole::AreaManager) => "Area manager",
        Some(AppRole::ClinicManager) => "Clinic manager",
        Some(AppRole::Dentist) => "Dentist",
        Some(AppRole::Hygienist) => "Hygienist",
        Some(AppRole::FrontDesk) => "Front desk",
        Some(AppRole::Billing) => "Billing",
        Some(AppRole::Patient) => "Patient",
        None => "Staff",
    }
}

fn normalize_self_leave_type(value: &str) -> Option<&'static str> {
    let normalized = value.trim().to_uppercase();
    SELF_LEAVE_TYPES
        .iter()
        .copied()
        .find(|candidate| *candidate == normalized)
}

fn normalize_self_out_status(value: Option<&str>) -> &'static str {
    let Some(raw) = value else {
        return "NORMAL";
    };
    let normalized = raw.trim().to_uppercase();
    SELF_OUT_STATUSES
        .iter()
        .copied()
        .find(|candidate| *candidate == normalized)
        .unwrap_or("NORMAL")
}

fn normalize_scope_clinic_id(value: Option<&str>) -> ApiResult<Option<String>> {
    let Some(raw) = value else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("all") {
        return Ok(None);
    }
    if trimmed.len() > MAX_ID_LEN {
        return Err(ApiError::BadRequest("clinicId is too long."));
    }
    Ok(Some(trimmed.to_owned()))
}

fn require_trimmed(value: &str, max_len: usize, missing_msg: &'static str) -> ApiResult<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(ApiError::BadRequest(missing_msg));
    }
    if trimmed.len() > max_len {
        return Err(ApiError::BadRequest("Input exceeds maximum length."));
    }
    Ok(trimmed.to_owned())
}

fn normalize_optional_str(
    value: Option<&str>,
    max_len: usize,
    too_long_msg: &'static str,
) -> ApiResult<Option<String>> {
    let Some(raw) = value else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.len() > max_len {
        return Err(ApiError::BadRequest(too_long_msg));
    }
    Ok(Some(trimmed.to_owned()))
}

fn parse_flexible_bool(value: Option<&FlexibleBool>, default: bool) -> bool {
    match value {
        Some(FlexibleBool::Bool(b)) => *b,
        Some(FlexibleBool::String(s)) => parse_bool_str(Some(s.as_str()), default),
        None => default,
    }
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

fn parse_optional_positive_i32(value: Option<&FlexibleNumber>) -> Option<i32> {
    match value? {
        FlexibleNumber::Int(n) if *n > 0 => i32::try_from(*n).ok(),
        FlexibleNumber::Float(n) if n.is_finite() && *n > 0.0 => {
            let floored = n.floor().min(f64::from(i32::MAX));
            #[allow(clippy::cast_possible_truncation)]
            Some((floored as i32).max(1))
        }
        FlexibleNumber::String(s) => parse_positive_i32_str(s),
        _ => None,
    }
}

fn parse_positive_i32_str(raw: &str) -> Option<i32> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed = trimmed.parse::<f64>().ok()?;
    if !parsed.is_finite() || parsed <= 0.0 {
        return None;
    }
    let floored = parsed.floor().min(f64::from(i32::MAX));
    #[allow(clippy::cast_possible_truncation)]
    Some((floored as i32).max(1))
}

fn parse_optional_percentage(value: Option<&FlexibleNumber>) -> Option<f64> {
    match value? {
        FlexibleNumber::Int(n) => {
            if *n < 0 {
                Some(0.0)
            } else {
                Some((*n as f64).min(100.0))
            }
        }
        FlexibleNumber::Float(n) => {
            if !n.is_finite() || *n < 0.0 {
                Some(0.0)
            } else {
                Some(round_2(n.min(100.0)))
            }
        }
        FlexibleNumber::String(s) => parse_percentage_str(s),
    }
}

fn parse_percentage_str(raw: &str) -> Option<f64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed = trimmed.replace(',', ".").parse::<f64>().ok()?;
    if !parsed.is_finite() || parsed < 0.0 {
        return Some(0.0);
    }
    Some(round_2(parsed.min(100.0)))
}

fn parse_optional_money(value: Option<&FlexibleNumber>) -> ApiResult<Option<f64>> {
    match value {
        None => Ok(None),
        Some(FlexibleNumber::Int(n)) => {
            let f = *n as f64;
            if f > MAX_MONEY_VALUE {
                return Err(ApiError::BadRequest(
                    "Amount exceeds maximum allowed value.",
                ));
            }
            Ok(Some(f))
        }
        Some(FlexibleNumber::Float(n)) => {
            if !n.is_finite() || *n > MAX_MONEY_VALUE {
                return Err(ApiError::BadRequest("Invalid monetary amount."));
            }
            Ok(Some(round_2(*n)))
        }
        Some(FlexibleNumber::String(s)) => parse_money_str(s),
    }
}

fn parse_money_str(raw: &str) -> ApiResult<Option<f64>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let compact: String = trimmed
        .chars()
        .filter(|ch| !ch.is_whitespace() && *ch != '₫')
        .collect();
    let normalized = if compact.contains('.') && compact.contains(',') {
        compact.replace(',', "")
    } else if compact.contains(',') && !compact.contains('.') {
        let parts: Vec<&str> = compact.split(',').collect();
        if parts.len() == 2 && parts[1].len() <= 2 {
            compact.replace(',', ".")
        } else {
            compact.replace(',', "")
        }
    } else if compact.matches('.').count() > 1 {
        compact.replace('.', "")
    } else {
        compact
    };

    let parsed = normalized
        .parse::<f64>()
        .map_err(|_| ApiError::BadRequest("Invalid numeric value."))?;
    if !parsed.is_finite() || parsed > MAX_MONEY_VALUE {
        return Err(ApiError::BadRequest("Numeric value out of range."));
    }
    Ok(Some(round_2(parsed)))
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

fn vietnam_offset() -> UtcOffset {
    offset!(+07:00)
}

fn parse_ymd(raw: &str) -> Option<Date> {
    let mut parts = raw.trim().split('-');
    let year: i32 = parts.next()?.parse().ok()?;
    let month_num: u8 = parts.next()?.parse().ok()?;
    let day: u8 = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    let month = Month::try_from(month_num).ok()?;
    Date::from_calendar_date(year, month, day).ok()
}

fn parse_hm(raw: &str) -> Option<Time> {
    let trimmed = raw.trim();
    let (h_str, m_str) = trimmed.split_once(':')?;
    if h_str.len() != 2 || m_str.len() != 2 {
        return None;
    }
    let hour: u8 = h_str.parse().ok()?;
    let minute: u8 = m_str.parse().ok()?;
    Time::from_hms(hour, minute, 0).ok()
}

fn parse_vietnam_date_start(raw: &str) -> Option<OffsetDateTime> {
    let date = parse_ymd(raw)?;
    Some(PrimitiveDateTime::new(date, time!(00:00:00)).assume_offset(vietnam_offset()))
}

fn parse_vietnam_date_end(raw: &str) -> Option<OffsetDateTime> {
    let date = parse_ymd(raw)?;
    Some(PrimitiveDateTime::new(date, time!(23:59:00)).assume_offset(vietnam_offset()))
}

fn parse_vietnam_date_time(date_raw: &str, time_raw: &str) -> Option<OffsetDateTime> {
    let date = parse_ymd(date_raw)?;
    let time = parse_hm(time_raw)?;
    Some(PrimitiveDateTime::new(date, time).assume_offset(vietnam_offset()))
}

fn vietnam_date_key(dt: OffsetDateTime) -> String {
    let vn = dt.to_offset(vietnam_offset());
    format!("{:04}-{:02}-{:02}", vn.year(), vn.month() as u8, vn.day())
}

fn vietnam_start_of_today(now: OffsetDateTime) -> OffsetDateTime {
    let vn = now.to_offset(vietnam_offset());
    PrimitiveDateTime::new(vn.date(), time!(00:00:00)).assume_offset(vietnam_offset())
}

fn format_iso_utc(dt: OffsetDateTime) -> String {
    dt.to_offset(UtcOffset::UTC)
        .format(&Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".to_owned())
}

fn cents_to_f64(cents: i64) -> f64 {
    (cents as f64) / 100.0
}

fn round_2(val: f64) -> f64 {
    (val * 100.0).round() / 100.0
}

fn format_decimal_2(val: f64) -> String {
    format!("{:.2}", round_2(val))
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::permissions::RoleAssignment;
    use crate::session::{AppSession, AppSessionClinic};

    fn make_auth(role: AppRole, user_id: &str, clinics: &[&str]) -> AuthContext {
        let session = AppSession {
            session_id: "sess_1".to_owned(),
            user_id: user_id.to_owned(),
            email: format!("{user_id}@clinic.vn"),
            full_name: "Test Staff".to_owned(),
            role,
            roles: vec![role],
            role_assignments: vec![RoleAssignment {
                role,
                organization_id: "org_1".to_owned(),
                clinic_id: if matches!(role, AppRole::Owner | AppRole::AreaManager) {
                    None
                } else {
                    clinics.first().map(|s| (*s).to_owned())
                },
            }],
            organization_id: "org_1".to_owned(),
            organization_name: "Test Dental".to_owned(),
            organization_slug: Some("testdental".to_owned()),
            organization_domain: Some("testdental.codexdentist.com".to_owned()),
            is_demo: false,
            workspace_expires_at: None,
            clinic_ids: clinics.iter().map(|s| (*s).to_owned()).collect(),
            clinics: clinics
                .iter()
                .map(|id| AppSessionClinic {
                    id: (*id).to_owned(),
                    name: (*id).to_owned(),
                    city: "HCMC".to_owned(),
                })
                .collect(),
            active_clinic_id: clinics.first().map(|s| (*s).to_owned()),
            expires_at: 2_000_000_000_000,
        };
        AuthContext {
            effective_roles: vec![role],
            accessible_clinic_ids: clinics.iter().map(|s| (*s).to_owned()).collect(),
            session,
        }
    }

    #[test]
    fn rbac_enforces_staff_payroll_and_employee_app_boundaries() {
        let owner = make_auth(AppRole::Owner, "u_owner", &["c1", "c2"]);
        let manager = make_auth(AppRole::ClinicManager, "u_mgr", &["c1"]);
        let dentist = make_auth(AppRole::Dentist, "u_doc", &["c1"]);
        let patient = make_auth(AppRole::Patient, "u_pat", &["c1"]);

        assert!(owner.require_view(ViewKey::Staff).is_ok());
        assert!(owner.require_action(ActionKey::StaffManage).is_ok());
        assert!(owner.require_action(ActionKey::PayrollManage).is_ok());

        assert!(manager.require_view(ViewKey::Staff).is_ok());
        assert!(manager.require_action(ActionKey::StaffManage).is_ok());
        assert!(manager.require_action(ActionKey::PayrollManage).is_ok());

        // Clinical staff cannot manage staff/payroll, but CAN use EmployeeApp
        assert_eq!(
            dentist.require_view(ViewKey::Staff),
            Err(ApiError::Forbidden)
        );
        assert_eq!(
            dentist.require_action(ActionKey::StaffManage),
            Err(ApiError::Forbidden)
        );
        assert_eq!(
            dentist.require_action(ActionKey::PayrollManage),
            Err(ApiError::Forbidden)
        );
        assert!(dentist.require_view(ViewKey::EmployeeApp).is_ok());

        // Patients cannot access EmployeeApp or Staff
        assert_eq!(
            patient.require_view(ViewKey::EmployeeApp),
            Err(ApiError::Forbidden)
        );
    }

    #[test]
    fn self_service_request_dtos_cannot_target_other_users() {
        // Extra userId / staffProfileId fields from untrusted clients are ignored.
        let clock_in: ClockInCurrentStaffRequest =
            serde_json::from_str(r#"{"staffProfileId":"sp_victim","note":"Morning shift"}"#)
                .unwrap();
        assert_eq!(clock_in.note.as_deref(), Some("Morning shift"));

        let leave_json = concat!(
            r#"{"staffProfileId":"sp_victim","startsAt":"2026-05-10","#,
            r#""endsAt":"2026-05-11","leaveType":"annual","hours":8}"#,
        );
        let leave: CreateCurrentStaffLeaveRequest = serde_json::from_str(leave_json).unwrap();
        assert_eq!(normalize_self_leave_type(&leave.leave_type), Some("ANNUAL"));
        assert_eq!(normalize_self_leave_type("INVALID"), None);
        assert_eq!(normalize_self_out_status(Some("overtime")), "OVERTIME");
        assert_eq!(normalize_self_out_status(Some("HACKED")), "NORMAL");
    }

    #[test]
    fn preferred_clinic_id_enforces_accessible_scope() {
        let auth = make_auth(AppRole::Dentist, "u_doc", &["c1"]);
        // Profile clinic outside accessible scope falls back to active clinic
        assert_eq!(
            preferred_clinic_id(&auth, Some("c_other")),
            Some("c1".to_owned())
        );
        assert_eq!(
            preferred_clinic_id(&auth, Some("c1")),
            Some("c1".to_owned())
        );
    }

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

    #[test]
    fn response_serializes_camel_case() {
        let resp = StaffActionResponse {
            ok: true,
            id: "pr_1".to_owned(),
            status: Some("DRAFT".to_owned()),
            imported_count: None,
            released_line_count: Some(3),
            gross_amount: Some(15_000_000.0),
            deduction_amount: Some(1_500_000.0),
            net_amount: Some(13_500_000.0),
        };
        let val = serde_json::to_value(&resp).unwrap();
        assert_eq!(val["ok"], true);
        assert_eq!(val["id"], "pr_1");
        assert_eq!(val["status"], "DRAFT");
        assert_eq!(val["releasedLineCount"], 3);
        assert_eq!(val["grossAmount"], 15_000_000.0);
        assert_eq!(val["deductionAmount"], 1_500_000.0);
        assert_eq!(val["netAmount"], 13_500_000.0);
        assert!(val.get("importedCount").is_none());
    }
}
