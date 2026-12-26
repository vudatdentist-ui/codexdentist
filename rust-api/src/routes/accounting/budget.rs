use super::categories::ensure_accounting_categories;
use super::entries::MUTABLE_ACCOUNTING_ROLES;
use super::periods::is_valid_period_month;
use crate::AppState;
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, to_utc_primitive,
    write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{MAX_ID_LEN, optional_text, required_text};
use crate::money::{MoneyInput, cents_to_f64};
use crate::permissions::{ViewKey, has_any_role};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::OffsetDateTime;
use tokio_postgres::IsolationLevel;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateAccountingBudgetTargetRequest {
    pub clinic_id: Option<String>,
    pub category_id: String,
    pub period_month: String,
    pub target_percent: MoneyInput,
    pub warning_percent: Option<MoneyInput>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateAccountingBudgetTargetResponse {
    pub ok: bool,
    pub id: String,
    pub category_id: String,
    pub period_month: String,
    pub target_percent: f64,
    pub warning_percent: Option<f64>,
}

pub async fn update_accounting_budget_target(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateAccountingBudgetTargetRequest>,
) -> ApiResult<Json<UpdateAccountingBudgetTargetResponse>> {
    auth.require_view(ViewKey::Accounting)?;
    if !has_any_role(auth.session.role_context(), MUTABLE_ACCOUNTING_ROLES) {
        return Err(ApiError::Forbidden);
    }

    let clinic_id = optional_text(
        payload.clinic_id.as_deref(),
        MAX_ID_LEN,
        "Clinic ID is too long.",
    )?;
    if let Some(ref cid) = clinic_id
        && !auth.accessible_clinic_ids.iter().any(|id| id == cid)
    {
        return Err(ApiError::Forbidden);
    }

    let category_id = required_text(&payload.category_id, MAX_ID_LEN, "Category ID is required.")?;
    let period_month = payload.period_month.trim().to_owned();
    if !is_valid_period_month(&period_month) {
        return Err(ApiError::BadRequest(
            "Period month must be in YYYY-MM format.",
        ));
    }
    let target_bp = parse_percent_bp(&payload.target_percent)?;
    let warning_bp = match payload.warning_percent {
        Some(ref value) => parse_optional_percent_bp(value)?,
        None => None,
    };

    let org_id = &auth.session.organization_id;
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::ReadCommitted)
        .start()
        .await?;

    let lock_key = format!("{org_id}:{category_id}:{period_month}");
    lock_resources_ordered(&tx, &[("accounting_budget", lock_key.as_str())]).await?;

    ensure_accounting_categories(&tx, org_id, now).await?;

    let category_exists = tx
        .query_opt(
            r#"SELECT 1
               FROM "AccountingCategory"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "active" = true"#,
            &[&category_id, org_id],
        )
        .await?;
    if category_exists.is_none() {
        return Err(ApiError::BadRequest(
            "Selected accounting category was not found.",
        ));
    }

    let existing = tx
        .query_opt(
            r#"SELECT "id"
               FROM "AccountingBudgetTarget"
               WHERE "organizationId" = $1
                 AND "clinicId" IS NOT DISTINCT FROM $2
                 AND "categoryId" = $3
                 AND "periodMonth" = $4
               FOR UPDATE"#,
            &[org_id, &clinic_id, &category_id, &period_month],
        )
        .await?;

    let target_id = if let Some(row) = existing {
        let id: String = row.get(0);
        tx.execute(
            r#"UPDATE "AccountingBudgetTarget"
               SET "targetPercent" = $1::bigint / 100.0,
                   "warningPercent" = $2::bigint / 100.0,
                   "updatedAt" = $3
               WHERE "id" = $4"#,
            &[&target_bp, &warning_bp, &now, &id],
        )
        .await?;
        id
    } else {
        let id = generate_id("abt_")?;
        tx.execute(
            r#"INSERT INTO "AccountingBudgetTarget" (
                   "id", "organizationId", "clinicId", "categoryId", "periodMonth",
                   "targetPercent", "warningPercent", "createdAt", "updatedAt"
               )
               VALUES (
                   $1, $2, $3, $4, $5,
                   $6::bigint / 100.0, $7::bigint / 100.0, $8, $8
               )"#,
            &[
                &id,
                org_id,
                &clinic_id,
                &category_id,
                &period_month,
                &target_bp,
                &warning_bp,
                &now,
            ],
        )
        .await?;
        id
    };

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id: database_actor_id(&auth.session.user_id),
            action: "accounting.budget_target_updated",
            entity_type: "AccountingBudgetTarget",
            entity_id: Some(&target_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "clinicId": clinic_id,
                "categoryId": category_id,
                "periodMonth": period_month,
                "targetPercent": cents_to_f64(target_bp),
                "warningPercent": warning_bp.map(cents_to_f64),
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(UpdateAccountingBudgetTargetResponse {
        ok: true,
        id: target_id,
        category_id,
        period_month,
        target_percent: cents_to_f64(target_bp),
        warning_percent: warning_bp.map(cents_to_f64),
    }))
}

fn parse_percent_bp(input: &MoneyInput) -> ApiResult<i64> {
    let val: f64 = match input {
        MoneyInput::Int(v) => *v as f64,
        MoneyInput::Float(v) => *v,
        MoneyInput::Text(s) => s
            .trim()
            .replace(',', ".")
            .parse::<f64>()
            .map_err(|_| ApiError::BadRequest("Percent value is invalid."))?,
    };
    if !val.is_finite() || !(0.0..=100.0).contains(&val) {
        return Err(ApiError::BadRequest("Percent must be between 0 and 100."));
    }
    Ok((val * 100.0).round() as i64)
}

fn parse_optional_percent_bp(input: &MoneyInput) -> ApiResult<Option<i64>> {
    if let MoneyInput::Text(ref s) = *input
        && s.trim().is_empty()
    {
        return Ok(None);
    }
    parse_percent_bp(input).map(Some)
}
