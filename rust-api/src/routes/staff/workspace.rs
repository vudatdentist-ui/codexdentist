use super::profiles::ensure_staff_profiles;
use crate::AppState;
use crate::dates::{iso_utc, start_of_today, vietnam_date_key, vietnam_datetime_english};
use crate::db::{AuditLogEntry, database_actor_id, to_utc_primitive, write_audit_log};
use crate::error::{ApiError, ApiResult};
use crate::money::cents_to_f64;
use crate::permissions::{AppRole, ViewKey, can_use_all_clinics, has_any_role};
use crate::session::AuthContext;
use axum::Json;
use axum::extract::{Query, State};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use time::{OffsetDateTime, PrimitiveDateTime};
use tokio_postgres::IsolationLevel;

const MUTABLE_STAFF_ROLES: &[AppRole] =
    &[AppRole::Owner, AppRole::AreaManager, AppRole::ClinicManager];

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PayrollQuery {
    pub scope: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PayrollStaffSummary {
    pub id: String,
    pub user_id: String,
    pub employee_code: String,
    pub full_name: String,
    pub role: String,
    pub clinic_id: Option<String>,
    pub clinic_name: Option<String>,
    pub base_salary: Option<f64>,
    pub active: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompensationAccrualLineSummary {
    pub id: String,
    pub user_id: String,
    pub user_name: String,
    pub pool: String,
    pub role: String,
    pub amount: f64,
    pub payroll_line_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompensationAccrualSummary {
    pub id: String,
    pub clinic_id: String,
    pub status: String,
    pub patient_name: String,
    pub service_code: String,
    pub service_name: String,
    pub service_amount: f64,
    pub earned_progress_percent: f64,
    pub doctor_pool_amount: f64,
    pub assistant_pool_amount: f64,
    pub total_amount: f64,
    pub rule_name: Option<String>,
    pub created_at: String,
    pub created_at_iso: String,
    pub lines: Vec<CompensationAccrualLineSummary>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PayrollRunSummary {
    pub id: String,
    pub clinic_id: Option<String>,
    pub status: String,
    pub clinic_name: Option<String>,
    pub period_start: String,
    pub period_end: String,
    pub gross_amount: f64,
    pub deduction_amount: f64,
    pub net_amount: f64,
    pub line_count: i64,
    pub generated_at: String,
    pub approved_at: Option<String>,
    pub paid_at: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PayrollPolicySummary {
    pub id: String,
    pub clinic_id: Option<String>,
    pub clinic_name: Option<String>,
    pub scope_key: String,
    pub name: String,
    pub include_base_salary: bool,
    pub standard_workdays: i32,
    pub tax_percent: f64,
    pub insurance_percent: f64,
    pub other_deduction_amount: f64,
    pub role_overrides_json: Option<String>,
    pub staff_overrides_json: Option<String>,
    pub active: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StaffShiftSummary {
    pub id: String,
    pub staff_profile_id: String,
    pub staff_name: String,
    pub clinic_id: String,
    pub clinic_name: String,
    pub status: String,
    pub role_on_shift: Option<String>,
    pub starts_at: String,
    pub starts_at_iso: String,
    pub ends_at: String,
    pub ends_at_iso: String,
    pub notes: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttendanceLogSummary {
    pub id: String,
    pub staff_profile_id: String,
    pub staff_name: String,
    pub clinic_id: String,
    pub clinic_name: String,
    pub clock_in_at: String,
    pub clock_in_at_iso: String,
    pub clock_out_at: Option<String>,
    pub clock_out_at_iso: Option<String>,
    pub out_status: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LeaveRequestSummary {
    pub id: String,
    pub staff_profile_id: String,
    pub staff_name: String,
    pub clinic_id: Option<String>,
    pub clinic_name: Option<String>,
    pub leave_type: String,
    pub status: String,
    pub starts_at: String,
    pub starts_at_iso: String,
    pub ends_at: String,
    pub ends_at_iso: String,
    pub hours: Option<f64>,
    pub reason: Option<String>,
    pub decision_note: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StaffPayrollWorkspace {
    pub source: &'static str,
    pub can_mutate: bool,
    pub can_manage_all_clinics: bool,
    pub message: Option<String>,
    pub staff: Vec<PayrollStaffSummary>,
    pub accruals: Vec<CompensationAccrualSummary>,
    pub payroll_runs: Vec<PayrollRunSummary>,
    pub payroll_policies: Vec<PayrollPolicySummary>,
    pub shifts: Vec<StaffShiftSummary>,
    pub attendance_logs: Vec<AttendanceLogSummary>,
    pub leave_requests: Vec<LeaveRequestSummary>,
}

pub async fn payroll_workspace(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<PayrollQuery>,
) -> Result<Json<StaffPayrollWorkspace>, ApiError> {
    let self_scope = query
        .scope
        .as_deref()
        .is_some_and(|s| s.trim().eq_ignore_ascii_case("self"));

    if self_scope {
        auth.require_view(ViewKey::EmployeeApp)?;
    } else {
        auth.require_view(ViewKey::Staff)?;
    }

    let org_id = &auth.session.organization_id;
    let user_id = &auth.session.user_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let now = OffsetDateTime::now_utc();

    let mut db = state.pool.get().await?;
    {
        let tx = db.transaction().await?;
        ensure_staff_profiles(&tx, &auth, self_scope).await?;
        tx.commit().await?;
    }
    reject_stale_leave_requests(&mut db, &auth, self_scope, now).await?;
    let scope = Scope {
        db: &db,
        org_id,
        clinic_ids,
        user_id,
        self_scope,
    };
    let staff = load_staff(&scope).await?;
    let accruals = load_accruals(&scope).await?;

    // Organization-wide runs list every clinic's pay.
    let can_manage_all = can_use_all_clinics(auth.session.role_context());
    let payroll_runs = load_payroll_runs(&scope, can_manage_all).await?;
    let payroll_policies = load_payroll_policies(&scope).await?;
    let shifts = load_shifts(&scope).await?;
    let attendance_logs = load_attendance_logs(&scope).await?;
    let leave_requests = load_leave_requests(&scope).await?;

    let can_mutate = if self_scope {
        auth.session.role != AppRole::Patient
    } else {
        has_any_role(auth.session.role_context(), MUTABLE_STAFF_ROLES)
    };
    let message = if staff.is_empty() {
        Some("Chưa có dữ liệu trong phạm vi hiện tại.".to_owned())
    } else {
        None
    };

    Ok(Json(StaffPayrollWorkspace {
        source: "database",
        can_mutate,
        can_manage_all_clinics: can_manage_all,
        message,
        staff,
        accruals,
        payroll_runs,
        payroll_policies,
        shifts,
        attendance_logs,
        leave_requests,
    }))
}

/// Whose records the screen shows: everybody the reader manages, or only their own.
struct Scope<'a> {
    db: &'a deadpool_postgres::Client,
    org_id: &'a String,
    clinic_ids: &'a Vec<String>,
    user_id: &'a String,
    self_scope: bool,
}

async fn load_staff(scope: &Scope<'_>) -> ApiResult<Vec<PayrollStaffSummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        user_id,
        self_scope,
    } = *scope;
    let staff_rows = db
        .query(
            r#"SELECT
                sp."id",
                sp."userId",
                sp."employeeCode",
                u."fullName",
                u."role"::text,
                u."active",
                c."id",
                c."name",
                round(sp."baseSalary" * 100)::bigint,
                sp."active"
               FROM "StaffProfile" sp
               JOIN "User" u ON u."id" = sp."userId"
               LEFT JOIN "Clinic" c ON c."id" = sp."clinicId"
               WHERE sp."organizationId" = $1
                 AND ($2::boolean = false OR sp."userId" = $3)
                 AND (sp."clinicId" IS NULL OR sp."clinicId" = ANY($4))
               ORDER BY sp."employeeCode" ASC"#,
            &[org_id, &self_scope, user_id, clinic_ids],
        )
        .await?;

    Ok(staff_rows
        .into_iter()
        .map(|row| {
            let user_active: bool = row.get(5);
            let profile_active: bool = row.get(9);
            let base_salary_cents: Option<i64> = row.get(8);
            PayrollStaffSummary {
                id: row.get(0),
                user_id: row.get(1),
                employee_code: row.get(2),
                full_name: row.get(3),
                role: row.get(4),
                clinic_id: row.get(6),
                clinic_name: row.get(7),
                base_salary: base_salary_cents.map(cents_to_f64),
                active: profile_active && user_active,
            }
        })
        .collect())
}

async fn load_accruals(scope: &Scope<'_>) -> ApiResult<Vec<CompensationAccrualSummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        user_id,
        self_scope,
    } = *scope;
    let accrual_limit: i64 = if self_scope { 500 } else { 100 };
    let accrual_rows = db
        .query(
            r#"SELECT
                ca."id",
                ca."clinicId",
                ca."status"::text,
                p."fullName",
                ts."serviceCode",
                ts."serviceName",
                round(ca."serviceAmount" * 100)::bigint,
                round(ca."earnedProgressPercent" * 100)::bigint,
                round(ca."doctorPoolAmount" * 100)::bigint,
                round(ca."assistantPoolAmount" * 100)::bigint,
                round(ca."totalAmount" * 100)::bigint,
                ca."ruleName",
                ca."createdAt"
               FROM "CompensationAccrual" ca
               JOIN "TreatmentService" ts ON ts."id" = ca."treatmentServiceId"
               JOIN "Patient" p ON p."id" = ts."patientId"
               WHERE ca."organizationId" = $1
                 AND ca."clinicId" = ANY($2)
                 AND (
                     $3::boolean = false
                     OR EXISTS (
                         SELECT 1
                         FROM "CompensationAccrualLine" cal
                         WHERE cal."accrualId" = ca."id"
                           AND cal."userId" = $4
                     )
                 )
               ORDER BY ca."createdAt" DESC
               LIMIT $5"#,
            &[org_id, clinic_ids, &self_scope, user_id, &accrual_limit],
        )
        .await?;

    let mut lines_by_accrual: HashMap<String, Vec<CompensationAccrualLineSummary>> = HashMap::new();
    if !accrual_rows.is_empty() {
        let accrual_ids: Vec<String> = accrual_rows.iter().map(|r| r.get(0)).collect();
        let line_rows = db
            .query(
                r#"SELECT
                    cal."id",
                    cal."accrualId",
                    cal."userId",
                    u."fullName",
                    cal."pool"::text,
                    cal."role"::text,
                    round(cal."amount" * 100)::bigint,
                    cal."payrollLineId"
                   FROM "CompensationAccrualLine" cal
                   JOIN "User" u ON u."id" = cal."userId"
                   WHERE cal."accrualId" = ANY($1)
                     AND ($2::boolean = false OR cal."userId" = $3)
                   ORDER BY cal."amount" DESC"#,
                &[&accrual_ids, &self_scope, user_id],
            )
            .await?;

        for row in line_rows {
            let accrual_id: String = row.get(1);
            lines_by_accrual
                .entry(accrual_id)
                .or_default()
                .push(CompensationAccrualLineSummary {
                    id: row.get(0),
                    user_id: row.get(2),
                    user_name: row.get(3),
                    pool: row.get(4),
                    role: row.get(5),
                    amount: cents_to_f64(row.get(6)),
                    payroll_line_id: row.get(7),
                });
        }
    }

    Ok(accrual_rows
        .into_iter()
        .map(|row| {
            let id: String = row.get(0);
            let created_at = row.get::<_, PrimitiveDateTime>(12).assume_utc();
            let lines = lines_by_accrual.remove(&id).unwrap_or_default();
            CompensationAccrualSummary {
                id,
                clinic_id: row.get(1),
                status: row.get(2),
                patient_name: row.get(3),
                service_code: row.get(4),
                service_name: row.get(5),
                service_amount: cents_to_f64(row.get(6)),
                earned_progress_percent: cents_to_f64(row.get(7)),
                doctor_pool_amount: cents_to_f64(row.get(8)),
                assistant_pool_amount: cents_to_f64(row.get(9)),
                total_amount: cents_to_f64(row.get(10)),
                rule_name: row.get(11),
                created_at: vietnam_datetime_english(created_at),
                created_at_iso: iso_utc(created_at),
                lines,
            }
        })
        .collect())
}

async fn load_payroll_runs(
    scope: &Scope<'_>,
    can_manage_all: bool,
) -> ApiResult<Vec<PayrollRunSummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        user_id,
        self_scope,
    } = *scope;
    let run_rows = db
        .query(
            r#"SELECT
                pr."id",
                pr."clinicId",
                pr."status"::text,
                c."name",
                pr."periodStart",
                pr."periodEnd",
                round(pr."grossAmount" * 100)::bigint,
                round(pr."deductionAmount" * 100)::bigint,
                round(pr."netAmount" * 100)::bigint,
                (SELECT COUNT(*)::bigint FROM "PayrollLine" pl WHERE pl."payrollRunId" = pr."id"),
                pr."generatedAt",
                pr."approvedAt",
                pr."paidAt"
               FROM "PayrollRun" pr
               LEFT JOIN "Clinic" c ON c."id" = pr."clinicId"
               WHERE pr."organizationId" = $1
                 AND (
                     (pr."clinicId" IS NULL AND ($3::boolean OR $5::boolean))
                     OR pr."clinicId" = ANY($2)
                 )
                 AND (
                     $3::boolean = false
                     OR EXISTS (
                         SELECT 1
                         FROM "PayrollLine" pl
                         JOIN "StaffProfile" sp ON sp."id" = pl."staffProfileId"
                         WHERE pl."payrollRunId" = pr."id"
                           AND sp."userId" = $4
                     )
                 )
               ORDER BY pr."generatedAt" DESC
               LIMIT 12"#,
            &[org_id, clinic_ids, &self_scope, user_id, &can_manage_all],
        )
        .await?;

    Ok(run_rows
        .into_iter()
        .map(|row| {
            let period_start = row.get::<_, PrimitiveDateTime>(4).assume_utc();
            let period_end = row.get::<_, PrimitiveDateTime>(5).assume_utc();
            let generated_at = row.get::<_, PrimitiveDateTime>(10).assume_utc();
            let approved_at = row
                .get::<_, Option<PrimitiveDateTime>>(11)
                .map(PrimitiveDateTime::assume_utc);
            let paid_at = row
                .get::<_, Option<PrimitiveDateTime>>(12)
                .map(PrimitiveDateTime::assume_utc);
            PayrollRunSummary {
                id: row.get(0),
                clinic_id: row.get(1),
                status: row.get(2),
                clinic_name: row.get(3),
                period_start: vietnam_date_key(period_start),
                period_end: vietnam_date_key(period_end),
                gross_amount: cents_to_f64(row.get(6)),
                deduction_amount: cents_to_f64(row.get(7)),
                net_amount: cents_to_f64(row.get(8)),
                line_count: row.get(9),
                generated_at: vietnam_datetime_english(generated_at),
                approved_at: approved_at.map(vietnam_datetime_english),
                paid_at: paid_at.map(vietnam_datetime_english),
            }
        })
        .collect())
}

async fn load_payroll_policies(scope: &Scope<'_>) -> ApiResult<Vec<PayrollPolicySummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        ..
    } = *scope;
    let policy_rows = db
        .query(
            r#"SELECT
                pp."id",
                pp."clinicId",
                c."name",
                pp."scopeKey",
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

    Ok(policy_rows
        .into_iter()
        .map(|row| {
            let role_overrides: Option<Value> = row.get(10);
            let staff_overrides: Option<Value> = row.get(11);
            PayrollPolicySummary {
                id: row.get(0),
                clinic_id: row.get(1),
                clinic_name: row.get(2),
                scope_key: row.get(3),
                name: row.get(4),
                include_base_salary: row.get(5),
                standard_workdays: row.get(6),
                tax_percent: cents_to_f64(row.get(7)),
                insurance_percent: cents_to_f64(row.get(8)),
                other_deduction_amount: cents_to_f64(row.get(9)),
                role_overrides_json: role_overrides
                    .as_ref()
                    .and_then(|v| serde_json::to_string_pretty(v).ok()),
                staff_overrides_json: staff_overrides
                    .as_ref()
                    .and_then(|v| serde_json::to_string_pretty(v).ok()),
                active: row.get(12),
            }
        })
        .collect())
}

async fn load_shifts(scope: &Scope<'_>) -> ApiResult<Vec<StaffShiftSummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        user_id,
        self_scope,
    } = *scope;
    let shift_limit: i64 = if self_scope { 120 } else { 40 };
    let shift_rows = db
        .query(
            r#"SELECT
                sh."id",
                sh."staffProfileId",
                u."fullName",
                c."id",
                c."name",
                sh."status"::text,
                sh."roleOnShift",
                sh."startsAt",
                sh."endsAt",
                sh."notes"
               FROM "StaffShift" sh
               JOIN "StaffProfile" sp ON sp."id" = sh."staffProfileId"
               JOIN "User" u ON u."id" = sp."userId"
               JOIN "Clinic" c ON c."id" = sh."clinicId"
               WHERE sh."organizationId" = $1
                 AND sh."clinicId" = ANY($2)
                 AND ($3::boolean = false OR sp."userId" = $4)
               ORDER BY sh."startsAt" DESC
               LIMIT $5"#,
            &[org_id, clinic_ids, &self_scope, user_id, &shift_limit],
        )
        .await?;

    Ok(shift_rows
        .into_iter()
        .map(|row| {
            let starts_at = row.get::<_, PrimitiveDateTime>(7).assume_utc();
            let ends_at = row.get::<_, PrimitiveDateTime>(8).assume_utc();
            StaffShiftSummary {
                id: row.get(0),
                staff_profile_id: row.get(1),
                staff_name: row.get(2),
                clinic_id: row.get(3),
                clinic_name: row.get(4),
                status: row.get(5),
                role_on_shift: row.get(6),
                starts_at: vietnam_datetime_english(starts_at),
                starts_at_iso: iso_utc(starts_at),
                ends_at: vietnam_datetime_english(ends_at),
                ends_at_iso: iso_utc(ends_at),
                notes: row.get(9),
            }
        })
        .collect())
}

async fn load_attendance_logs(scope: &Scope<'_>) -> ApiResult<Vec<AttendanceLogSummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        user_id,
        self_scope,
    } = *scope;
    let attendance_limit: i64 = if self_scope { 120 } else { 40 };
    let attendance_rows = db
        .query(
            r#"SELECT
                al."id",
                al."staffProfileId",
                u."fullName",
                c."id",
                c."name",
                al."clockInAt",
                al."clockOutAt",
                al."outStatus",
                al."note"
               FROM "AttendanceLog" al
               JOIN "StaffProfile" sp ON sp."id" = al."staffProfileId"
               JOIN "User" u ON u."id" = sp."userId"
               JOIN "Clinic" c ON c."id" = al."clinicId"
               WHERE al."organizationId" = $1
                 AND al."clinicId" = ANY($2)
                 AND ($3::boolean = false OR sp."userId" = $4)
               ORDER BY al."clockInAt" DESC
               LIMIT $5"#,
            &[org_id, clinic_ids, &self_scope, user_id, &attendance_limit],
        )
        .await?;

    Ok(attendance_rows
        .into_iter()
        .map(|row| {
            let clock_in = row.get::<_, PrimitiveDateTime>(5).assume_utc();
            let clock_out = row
                .get::<_, Option<PrimitiveDateTime>>(6)
                .map(PrimitiveDateTime::assume_utc);
            AttendanceLogSummary {
                id: row.get(0),
                staff_profile_id: row.get(1),
                staff_name: row.get(2),
                clinic_id: row.get(3),
                clinic_name: row.get(4),
                clock_in_at: vietnam_datetime_english(clock_in),
                clock_in_at_iso: iso_utc(clock_in),
                clock_out_at: clock_out.map(vietnam_datetime_english),
                clock_out_at_iso: clock_out.map(iso_utc),
                out_status: row.get(7),
                note: row.get(8),
            }
        })
        .collect())
}

async fn load_leave_requests(scope: &Scope<'_>) -> ApiResult<Vec<LeaveRequestSummary>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        user_id,
        self_scope,
    } = *scope;
    let leave_rows = db
        .query(
            r#"SELECT
                lr."id",
                lr."staffProfileId",
                u."fullName",
                c."id",
                c."name",
                lr."leaveType",
                lr."status"::text,
                lr."startsAt",
                lr."endsAt",
                round(lr."hours" * 100)::bigint,
                lr."reason",
                lr."decisionNote"
               FROM "LeaveRequest" lr
               JOIN "StaffProfile" sp ON sp."id" = lr."staffProfileId"
               JOIN "User" u ON u."id" = sp."userId"
               LEFT JOIN "Clinic" c ON c."id" = lr."clinicId"
               WHERE lr."organizationId" = $1
                 AND (lr."clinicId" IS NULL OR lr."clinicId" = ANY($2))
                 AND ($3::boolean = false OR sp."userId" = $4)
               ORDER BY lr."createdAt" DESC
               LIMIT 40"#,
            &[org_id, clinic_ids, &self_scope, user_id],
        )
        .await?;

    Ok(leave_rows
        .into_iter()
        .map(|row| {
            let starts_at = row.get::<_, PrimitiveDateTime>(7).assume_utc();
            let ends_at = row.get::<_, PrimitiveDateTime>(8).assume_utc();
            let hours_bp: Option<i64> = row.get(9);
            LeaveRequestSummary {
                id: row.get(0),
                staff_profile_id: row.get(1),
                staff_name: row.get(2),
                clinic_id: row.get(3),
                clinic_name: row.get(4),
                leave_type: row.get(5),
                status: row.get(6),
                starts_at: vietnam_date_key(starts_at),
                starts_at_iso: iso_utc(starts_at),
                ends_at: vietnam_date_key(ends_at),
                ends_at_iso: iso_utc(ends_at),
                hours: hours_bp.map(cents_to_f64),
                reason: row.get(10),
                decision_note: row.get(11),
            }
        })
        .collect())
}

async fn reject_stale_leave_requests(
    db: &mut deadpool_postgres::Object,
    auth: &AuthContext,
    self_scope: bool,
    now: OffsetDateTime,
) -> ApiResult<()> {
    let today_start = to_utc_primitive(start_of_today(now));
    let org_id = &auth.session.organization_id;
    let user_id = &auth.session.user_id;
    let clinic_ids = &auth.accessible_clinic_ids;

    let stale_rows = db
        .query(
            r#"SELECT lr."id"
               FROM "LeaveRequest" lr
               JOIN "StaffProfile" sp ON sp."id" = lr."staffProfileId"
               WHERE lr."organizationId" = $1
                 AND lr."status" = 'REQUESTED'::"LeaveStatus"
                 AND lr."startsAt" <= $2
                 AND (lr."clinicId" IS NULL OR lr."clinicId" = ANY($3))
                 AND ($4::boolean = false OR sp."userId" = $5)"#,
            &[org_id, &today_start, clinic_ids, &self_scope, user_id],
        )
        .await?;

    if stale_rows.is_empty() {
        return Ok(());
    }

    let stale_ids: Vec<String> = stale_rows.into_iter().map(|r| r.get(0)).collect();
    let now_prim = to_utc_primitive(now);
    let decision_note = concat!(
        "Tự động từ chối vì đơn chưa được duyệt trước ngày bắt đầu. ",
        "Nghỉ khẩn cấp trong ngày cần quản lý tạo/duyệt trực tiếp."
    );

    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::ReadCommitted)
        .start()
        .await?;

    let updated_rows = tx
        .query(
            r#"UPDATE "LeaveRequest"
               SET "status" = 'REJECTED'::"LeaveStatus",
                   "decisionNote" = $1,
                   "updatedAt" = $2
               WHERE "id" = ANY($3)
                 AND "organizationId" = $4
                 AND "status" = 'REQUESTED'::"LeaveStatus"
               RETURNING "id""#,
            &[&decision_note, &now_prim, &stale_ids, org_id],
        )
        .await?;

    let actor_id = database_actor_id(&auth.session.user_id);
    for row in updated_rows {
        let req_id: String = row.get(0);
        write_audit_log(
            &tx,
            AuditLogEntry {
                organization_id: org_id,
                actor_id,
                action: "leave_request.auto_rejected_stale",
                entity_type: "LeaveRequest",
                entity_id: Some(&req_id),
                ip_address: None,
                metadata: None,
            },
        )
        .await?;
    }

    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::csv::csv_cell;

    #[test]
    fn payroll_csv_sanitizes_formula_injection_and_serializes_camel_case() {
        assert_eq!(
            csv_cell("=HYPERLINK(\"http://evil\")"),
            "\"'=HYPERLINK(\"\"http://evil\"\")\""
        );
        assert_eq!(csv_cell("+84901234567"), "'+84901234567");
        assert_eq!(csv_cell("@admin"), "'@admin");
        assert_eq!(csv_cell("NV000001"), "NV000001");

        let ws = StaffPayrollWorkspace {
            source: "database",
            can_mutate: false,
            can_manage_all_clinics: false,
            message: None,
            staff: Vec::new(),
            accruals: Vec::new(),
            payroll_runs: Vec::new(),
            payroll_policies: Vec::new(),
            shifts: Vec::new(),
            attendance_logs: Vec::new(),
            leave_requests: Vec::new(),
        };
        let value = serde_json::to_value(&ws).unwrap();
        assert!(value.get("payrollRuns").is_some());
        assert!(value.get("payrollPolicies").is_some());
        assert!(value.get("attendanceLogs").is_some());
        assert!(value.get("leaveRequests").is_some());
    }
}
