use super::responses::StaffActionResponse;
use crate::AppState;
use crate::db::{
    AuditLogEntry, database_actor_id, lock_resources_ordered, to_utc_primitive, write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{MAX_ID_LEN, required_text};
use crate::money::cents_to_f64;
use crate::permissions::{ActionKey, AppRole, ViewKey, can_use_all_clinics, has_any_role};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::json;
use time::OffsetDateTime;
use tokio_postgres::Transaction;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PayrollRunActionRequest {
    pub payroll_run_id: String,
}

/// One move of a payroll run to its next state, with everything that follows from it.
struct PayrollStep {
    from: &'static str,
    to: &'static str,
    refusal: &'static str,
    update_run: &'static str,
    audit_action: &'static str,
}

const APPROVE: PayrollStep = PayrollStep {
    from: "DRAFT",
    to: "APPROVED",
    refusal: "Only DRAFT payroll runs can be approved.",
    update_run: r#"UPDATE "PayrollRun"
           SET "status" = 'APPROVED'::"PayrollStatus",
               "approvedAt" = $1,
               "updatedAt" = $1
           WHERE "id" = $2"#,
    audit_action: "payroll.run_approved",
};

const MARK_PAID: PayrollStep = PayrollStep {
    from: "APPROVED",
    to: "PAID",
    refusal: "Only APPROVED payroll runs can be marked paid.",
    update_run: r#"UPDATE "PayrollRun"
           SET "status" = 'PAID'::"PayrollStatus",
               "paidAt" = $1,
               "updatedAt" = $1
           WHERE "id" = $2"#,
    audit_action: "payroll.run_paid",
};

pub async fn approve_payroll_run(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<PayrollRunActionRequest>,
) -> ApiResult<(StatusCode, Json<StaffActionResponse>)> {
    advance_payroll_run(&state, &auth, &headers, &payload, APPROVE).await
}

pub async fn mark_payroll_run_paid(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<PayrollRunActionRequest>,
) -> ApiResult<(StatusCode, Json<StaffActionResponse>)> {
    advance_payroll_run(&state, &auth, &headers, &payload, MARK_PAID).await
}

async fn advance_payroll_run(
    state: &AppState,
    auth: &AuthContext,
    headers: &HeaderMap,
    payload: &PayrollRunActionRequest,
    step: PayrollStep,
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
    let client_ip = extract_client_ip(headers, state.config.trusted_proxy);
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
    if status != step.from {
        return Err(ApiError::Conflict(step.refusal));
    }
    require_payroll_separation(&tx, auth, &payroll_run_id).await?;
    let net_amount = cents_to_f64(row.get::<_, i64>(2));

    tx.execute(step.update_run, &[&now_p, &payroll_run_id])
        .await?;

    tx.execute(
        r#"UPDATE "CompensationAccrual"
           SET "status" = $4::text::"CompensationAccrualStatus",
               "updatedAt" = $1
           WHERE "payrollRunId" = $2
             AND "organizationId" = $3"#,
        &[&now_p, &payroll_run_id, org_id, &step.to],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: step.audit_action,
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
            Some(step.to.to_owned()),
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
