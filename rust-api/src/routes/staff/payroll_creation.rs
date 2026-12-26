use super::payroll_inputs::{
    MAX_WORKDAYS, normalize_scope_clinic_id, parse_optional_money, parse_optional_percentage,
    parse_optional_positive_i32,
};
use super::payroll_policies::{
    BasePayrollPolicy, EffectivePayrollPolicy, PayrollPolicyRow,
    effective_payroll_policy_for_profile, find_payroll_policy, require_payroll_scope,
};
use super::profiles::ensure_staff_profiles;
use super::responses::StaffActionResponse;
use crate::AppState;
use crate::dates::{end_of_day, iso_utc, parse_date, start_of_day, vietnam_date_key};
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, to_utc_primitive,
    write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{FlexibleBool, FlexibleNumber, decimal_text, is_ticked, round_2};
use crate::money::cents_to_f64;
use crate::permissions::{ActionKey, ViewKey};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use time::{OffsetDateTime, PrimitiveDateTime};
use tokio_postgres::{Row, Transaction};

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

pub async fn create_payroll_run_from_accruals(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreatePayrollRunFromAccrualsRequest>,
) -> ApiResult<(StatusCode, Json<StaffActionResponse>)> {
    auth.require_view(ViewKey::Staff)?;
    auth.require_action(ActionKey::PayrollManage)?;

    let now = OffsetDateTime::now_utc();
    let period_start = parse_date(&payload.period_start)
        .map(start_of_day)
        .ok_or(ApiError::BadRequest("Invalid periodStart date."))?;
    let period_end = match payload.period_end.as_deref().map(str::trim) {
        Some(raw) if !raw.is_empty() => parse_date(raw)
            .map(end_of_day)
            .ok_or(ApiError::BadRequest("Invalid periodEnd date."))?,
        _ => now,
    };
    if period_start > period_end {
        return Err(ApiError::BadRequest(
            "periodStart must be on or before periodEnd.",
        ));
    }

    let scoped_clinic_id = normalize_scope_clinic_id(payload.clinic_id.as_deref())?;
    require_payroll_scope(&auth, scoped_clinic_id.as_deref())?;

    let include_base_salary = is_ticked(payload.include_base_salary.as_ref());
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
    let or_policy = |submitted: Option<f64>, of_policy: fn(&PayrollPolicyRow) -> f64| {
        submitted
            .or_else(|| policy.as_ref().map(of_policy))
            .unwrap_or(0.0)
    };
    let base_policy = BasePayrollPolicy {
        standard_workdays: submitted_workdays
            .or_else(|| policy.as_ref().map(|p| p.standard_workdays))
            .unwrap_or(26)
            .clamp(1, MAX_WORKDAYS),
        tax_percent: or_policy(submitted_tax, |p| p.tax_percent),
        insurance_percent: or_policy(submitted_insurance, |p| p.insurance_percent),
        other_deduction_amount: or_policy(submitted_other, |p| p.other_deduction_amount).max(0.0),
    };

    let scope = PayrollScope {
        organization_id: org_id,
        clinic_id: scoped_clinic_id.as_deref(),
        clinic_ids: match scoped_clinic_id {
            Some(ref id) => vec![id.clone()],
            None => auth.accessible_clinic_ids.clone(),
        },
        start: period_start_p,
        end: period_end_p,
    };
    let accrual_ids = lock_earned_accruals(&tx, &scope).await?;
    let commissions = load_commissions(&tx, &scope, &accrual_ids).await?;
    let salaried = if include_base_salary {
        load_salaried_staff(&tx, &scope).await?
    } else {
        Vec::new()
    };
    if commissions.is_empty() && salaried.is_empty() {
        return Err(ApiError::BadRequest(
            "No earned compensation accruals or eligible staff found for the payroll period.",
        ));
    }
    let workdays = if include_base_salary {
        load_workdays(&tx, &scope).await?
    } else {
        HashMap::new()
    };
    let with_commission: Vec<&str> = commissions.keys().map(String::as_str).collect();
    let mut staff: BTreeMap<String, PayrollStaff> = load_staff(&tx, &scope, &with_commission)
        .await?
        .into_iter()
        .chain(salaried)
        .map(|person| (person.user_id.clone(), person))
        .collect();

    let payroll_run_id = insert_draft_run(&tx, &scope, now_p).await?;
    let mut gross_total = 0.0_f64;
    let mut deduction_total = 0.0_f64;
    let mut net_total = 0.0_f64;
    let no_commission = Commission::default();
    while let Some((user_id, person)) = staff.pop_first() {
        let commission = commissions.get(&user_id).unwrap_or(&no_commission);
        let effective = effective_payroll_policy_for_profile(
            policy.as_ref(),
            &person.id,
            &person.employee_code,
            &person.role,
            base_policy,
        );
        let worked_days = workdays.get(&person.id).map_or(0, HashSet::len);
        let worked_days = i32::try_from(worked_days).unwrap_or(0);
        let salary = include_base_salary.then_some(person.base_salary);
        let amounts = PayrollAmounts::new(salary, worked_days, commission.amount, &effective);

        gross_total = round_2(gross_total + amounts.gross);
        deduction_total = round_2(deduction_total + amounts.deduction);
        net_total = round_2(net_total + amounts.net);

        let metrics = json!({
            "compensationLineCount": commission.line_ids.len(),
            "standardWorkdays": effective.standard_workdays,
            "workedDays": worked_days,
            "monthlyBaseSalary": person.base_salary,
            "taxPercent": effective.tax_percent,
            "taxAmount": amounts.tax,
            "insurancePercent": effective.insurance_percent,
            "insuranceAmount": amounts.insurance,
            "otherDeductionAmount": effective.other_deduction_amount,
            "overrideSource": effective.source,
        });
        let line_id =
            insert_payroll_line(&tx, &payroll_run_id, &person, &amounts, &metrics, now_p).await?;
        if !commission.line_ids.is_empty() {
            tx.execute(
                r#"UPDATE "CompensationAccrualLine"
                   SET "payrollLineId" = $1, "updatedAt" = $2
                   WHERE "id" = ANY($3)
                     AND "organizationId" = $4"#,
                &[&line_id, &now_p, &commission.line_ids, org_id],
            )
            .await?;
        }
    }

    if include_base_salary {
        refuse_salary_paid_twice(&tx, &scope, &payroll_run_id).await?;
    }

    tx.execute(
        r#"UPDATE "PayrollRun"
           SET "grossAmount" = $1::text::numeric,
               "deductionAmount" = $2::text::numeric,
               "netAmount" = $3::text::numeric,
               "updatedAt" = $4
           WHERE "id" = $5"#,
        &[
            &decimal_text(gross_total),
            &decimal_text(deduction_total),
            &decimal_text(net_total),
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
            actor_id,
            action: "payroll.run_created_from_accruals",
            entity_type: "PayrollRun",
            entity_id: Some(&payroll_run_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "periodStart": iso_utc(period_start),
                "periodEnd": iso_utc(period_end),
                "clinicId": scoped_clinic_id,
                "accrualCount": accrual_ids.len(),
                "includeBaseSalary": include_base_salary,
                "standardWorkdays": base_policy.standard_workdays,
                "taxPercent": base_policy.tax_percent,
                "insurancePercent": base_policy.insurance_percent,
                "otherDeductionAmount": base_policy.other_deduction_amount,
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

/// Whose work in which days a payroll run pays for.
struct PayrollScope<'a> {
    organization_id: &'a str,
    /// The one clinic the run is for; without it the run covers the whole organization.
    clinic_id: Option<&'a str>,
    clinic_ids: Vec<String>,
    start: PrimitiveDateTime,
    end: PrimitiveDateTime,
}

struct PayrollStaff {
    id: String,
    user_id: String,
    employee_code: String,
    role: String,
    base_salary: f64,
}

#[derive(Default)]
struct Commission {
    line_ids: Vec<String>,
    amount: f64,
}

/// One person's pay for the period.
#[derive(Debug, PartialEq)]
struct PayrollAmounts {
    base: f64,
    commission: f64,
    gross: f64,
    tax: f64,
    insurance: f64,
    deduction: f64,
    net: f64,
}

impl PayrollAmounts {
    /// The monthly salary counts by the days worked. Tax and insurance are taken from everything
    /// earned, in whole đồng, and deductions never exceed it.
    fn new(
        monthly_salary: Option<f64>,
        worked_days: i32,
        commission: f64,
        policy: &EffectivePayrollPolicy,
    ) -> Self {
        let base = monthly_salary.map_or(0.0, |salary| {
            prorated_base_salary(salary, worked_days, policy.standard_workdays)
        });
        let commission = round_2(commission);
        let gross = round_2(base + commission);
        let tax = ((gross * policy.tax_percent) / 100.0).round();
        let insurance = ((gross * policy.insurance_percent) / 100.0).round();
        let deduction = round_2((tax + insurance + policy.other_deduction_amount).min(gross));
        Self {
            base,
            commission,
            gross,
            tax,
            insurance,
            deduction,
            net: round_2((gross - deduction).max(0.0)),
        }
    }
}

async fn lock_earned_accruals(
    tx: &Transaction<'_>,
    scope: &PayrollScope<'_>,
) -> ApiResult<Vec<String>> {
    let rows = tx
        .query(
            r#"SELECT "id"
               FROM "CompensationAccrual"
               WHERE "organizationId" = $1
                 AND "clinicId" = ANY($2)
                 AND "status" = 'EARNED'::"CompensationAccrualStatus"
                 AND "createdAt" >= $3
                 AND "createdAt" <= $4
               FOR UPDATE"#,
            &[
                &scope.organization_id,
                &scope.clinic_ids,
                &scope.start,
                &scope.end,
            ],
        )
        .await?;
    Ok(rows.iter().map(|row| row.get(0)).collect())
}

/// What each person earned on the given accruals, by user.
async fn load_commissions(
    tx: &Transaction<'_>,
    scope: &PayrollScope<'_>,
    accrual_ids: &[String],
) -> ApiResult<HashMap<String, Commission>> {
    let rows = tx
        .query(
            r#"SELECT "id", "userId", round("amount" * 100)::bigint
               FROM "CompensationAccrualLine"
               WHERE "accrualId" = ANY($1)
                 AND "organizationId" = $2"#,
            &[&accrual_ids, &scope.organization_id],
        )
        .await?;
    let mut by_user: HashMap<String, Commission> = HashMap::new();
    for row in &rows {
        let commission = by_user.entry(row.get(1)).or_default();
        commission.line_ids.push(row.get(0));
        commission.amount += cents_to_f64(row.get(2));
    }
    Ok(by_user)
}

/// Active staff of the clinic, or everybody the run can see when it is for the organization.
async fn load_salaried_staff(
    tx: &Transaction<'_>,
    scope: &PayrollScope<'_>,
) -> ApiResult<Vec<PayrollStaff>> {
    let rows = tx
        .query(
            r#"SELECT sp."id", sp."userId", sp."employeeCode", u."role"::text,
                      COALESCE(round(sp."baseSalary" * 100)::bigint, 0)
               FROM "StaffProfile" sp
               JOIN "User" u ON u."id" = sp."userId"
               WHERE sp."organizationId" = $1
                 AND sp."active" = true
                 AND u."active" = true
                 AND (sp."clinicId" = ANY($2) OR (sp."clinicId" IS NULL AND $3))"#,
            &[
                &scope.organization_id,
                &scope.clinic_ids,
                &scope.clinic_id.is_none(),
            ],
        )
        .await?;
    Ok(rows.iter().map(payroll_staff).collect())
}

async fn load_staff(
    tx: &Transaction<'_>,
    scope: &PayrollScope<'_>,
    user_ids: &[&str],
) -> ApiResult<Vec<PayrollStaff>> {
    let rows = tx
        .query(
            r#"SELECT sp."id", sp."userId", sp."employeeCode", u."role"::text,
                      COALESCE(round(sp."baseSalary" * 100)::bigint, 0)
               FROM "StaffProfile" sp
               JOIN "User" u ON u."id" = sp."userId"
               WHERE sp."organizationId" = $1
                 AND sp."userId" = ANY($2)"#,
            &[&scope.organization_id, &user_ids],
        )
        .await?;
    Ok(rows.iter().map(payroll_staff).collect())
}

fn payroll_staff(row: &Row) -> PayrollStaff {
    PayrollStaff {
        id: row.get(0),
        user_id: row.get(1),
        employee_code: row.get(2),
        role: row.get(3),
        base_salary: cents_to_f64(row.get(4)),
    }
}

/// The days each person clocked in, by staff profile. Two shifts on one day are one day.
async fn load_workdays(
    tx: &Transaction<'_>,
    scope: &PayrollScope<'_>,
) -> ApiResult<HashMap<String, HashSet<String>>> {
    let rows = tx
        .query(
            r#"SELECT "staffProfileId", "clockInAt"
               FROM "AttendanceLog"
               WHERE "organizationId" = $1
                 AND "clinicId" = ANY($2)
                 AND "clockInAt" >= $3
                 AND "clockInAt" <= $4"#,
            &[
                &scope.organization_id,
                &scope.clinic_ids,
                &scope.start,
                &scope.end,
            ],
        )
        .await?;
    let mut by_profile: HashMap<String, HashSet<String>> = HashMap::new();
    for row in &rows {
        let clock_in = row.get::<_, PrimitiveDateTime>(1).assume_utc();
        by_profile
            .entry(row.get(0))
            .or_default()
            .insert(vietnam_date_key(clock_in));
    }
    Ok(by_profile)
}

async fn insert_draft_run(
    tx: &Transaction<'_>,
    scope: &PayrollScope<'_>,
    now: PrimitiveDateTime,
) -> ApiResult<String> {
    let id = generate_id("pr_")?;
    tx.execute(
        r#"INSERT INTO "PayrollRun"
            ("id", "organizationId", "clinicId", "status", "periodStart", "periodEnd",
             "grossAmount", "deductionAmount", "netAmount", "generatedAt", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, 'DRAFT'::"PayrollStatus", $4, $5,
             0, 0, 0, $6, $6, $6
           )"#,
        &[
            &id,
            &scope.organization_id,
            &scope.clinic_id,
            &scope.start,
            &scope.end,
            &now,
        ],
    )
    .await?;
    Ok(id)
}

async fn insert_payroll_line(
    tx: &Transaction<'_>,
    payroll_run_id: &str,
    person: &PayrollStaff,
    amounts: &PayrollAmounts,
    metrics: &Value,
    now: PrimitiveDateTime,
) -> ApiResult<String> {
    let id = generate_id("prl_")?;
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
            &id,
            &payroll_run_id,
            &person.id,
            &person.employee_code,
            &decimal_text(amounts.base),
            &decimal_text(amounts.commission),
            &decimal_text(amounts.deduction),
            &decimal_text(amounts.net),
            &metrics,
            &now,
        ],
    )
    .await?;
    Ok(id)
}

/// Accruals are consumed once, but base salary is recomputed for every run. Two clinics may each
/// pay their own worked days; one scope may not pay the same person twice for overlapping dates.
async fn refuse_salary_paid_twice(
    tx: &Transaction<'_>,
    scope: &PayrollScope<'_>,
    payroll_run_id: &str,
) -> ApiResult<()> {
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
                &scope.organization_id,
                &scope.start,
                &scope.end,
                &scope.clinic_id,
            ],
        )
        .await?;
    if duplicate.is_some() {
        return Err(ApiError::Conflict(
            "Base salary for this period is already in another payroll run. Void that run or create this one without base salary.",
        ));
    }
    Ok(())
}

pub(super) fn prorated_base_salary(
    monthly_base_salary: f64,
    worked_days: i32,
    standard_workdays: i32,
) -> f64 {
    if monthly_base_salary <= 0.0 || standard_workdays <= 0 {
        return 0.0;
    }
    let effective_days = worked_days.clamp(0, standard_workdays);
    ((monthly_base_salary / f64::from(standard_workdays)) * f64::from(effective_days)).round()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(tax: f64, insurance: f64, other: f64) -> EffectivePayrollPolicy {
        EffectivePayrollPolicy {
            standard_workdays: 26,
            tax_percent: tax,
            insurance_percent: insurance,
            other_deduction_amount: other,
            source: "base",
        }
    }

    #[test]
    fn pay_is_salary_by_days_worked_plus_commission_less_deductions() {
        let pay = PayrollAmounts::new(
            Some(13_000_000.0),
            13,
            1_234_567.891,
            &policy(10.0, 5.5, 50_000.0),
        );
        assert_eq!(
            pay,
            PayrollAmounts {
                base: 6_500_000.0,
                commission: 1_234_567.89,
                gross: 7_734_567.89,
                tax: 773_457.0,
                insurance: 425_401.0,
                deduction: 1_248_858.0,
                net: 6_485_709.89,
            }
        );
    }

    #[test]
    fn deductions_stop_at_what_was_earned_and_salary_can_be_left_out() {
        let pay = PayrollAmounts::new(None, 20, 30_000.0, &policy(10.0, 0.0, 50_000.0));
        assert_eq!(
            (pay.base, pay.gross, pay.deduction, pay.net),
            (0.0, 30_000.0, 30_000.0, 0.0)
        );
        let extra_days = PayrollAmounts::new(Some(26_000.0), 31, 0.0, &policy(0.0, 0.0, 0.0));
        assert_eq!(extra_days.net, 26_000.0);
    }
}
