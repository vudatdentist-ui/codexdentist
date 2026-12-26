use super::payroll_inputs::{
    MAX_WORKDAYS, normalize_scope_clinic_id, parse_optional_money, parse_optional_percentage,
    parse_optional_positive_i32,
};
use super::payroll_policies::{
    BasePayrollPolicy, effective_payroll_policy_for_profile, find_payroll_policy,
    require_payroll_scope,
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
use crate::input::{
    FlexibleBool, FlexibleNumber, MAX_ID_LEN, decimal_text, is_ticked, required_text, round_2,
};
use crate::money::cents_to_f64;
use crate::permissions::{ActionKey, AppRole, ViewKey, can_use_all_clinics, has_any_role};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use time::{OffsetDateTime, PrimitiveDateTime};
use tokio_postgres::Transaction;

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
pub struct PayrollRunActionRequest {
    pub payroll_run_id: String,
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
        let base_str = decimal_text(base_amount);
        let comm_str = decimal_text(commission_amount);
        let ded_str = decimal_text(line_deduction);
        let net_str = decimal_text(line_net);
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

    let gross_total_str = decimal_text(gross_total);
    let ded_total_str = decimal_text(deduction_total);
    let net_total_str = decimal_text(net_total);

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

pub async fn approve_payroll_run(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<PayrollRunActionRequest>,
) -> ApiResult<(StatusCode, Json<StaffActionResponse>)> {
    auth.require_view(ViewKey::Staff)?;
    auth.require_action(ActionKey::PayrollManage)?;

    let payroll_run_id = required_text(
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
            actor_id,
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

pub async fn mark_payroll_run_paid(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<PayrollRunActionRequest>,
) -> ApiResult<(StatusCode, Json<StaffActionResponse>)> {
    auth.require_view(ViewKey::Staff)?;
    auth.require_action(ActionKey::PayrollManage)?;

    let payroll_run_id = required_text(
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
            actor_id,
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

pub async fn void_payroll_run(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<PayrollRunActionRequest>,
) -> ApiResult<(StatusCode, Json<StaffActionResponse>)> {
    auth.require_view(ViewKey::Staff)?;
    auth.require_action(ActionKey::PayrollManage)?;

    let payroll_run_id = required_text(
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
            actor_id,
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
