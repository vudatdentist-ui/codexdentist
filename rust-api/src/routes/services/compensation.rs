use super::access::{ServiceMutationResponse, require_service_write};
use crate::AppState;
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, map_unique_violation,
    to_utc_primitive, write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{
    FlexibleNumber, MAX_CODE_LEN, MAX_NAME_LEN, decimal_text, optional_text, required_text, round_2,
};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::json;
use time::OffsetDateTime;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateCompensationPolicyRequest {
    pub code: String,
    pub name: String,
    pub version: Option<String>,
    pub doctor_pool_percent: Option<FlexibleNumber>,
    pub assistant_pool_percent: Option<FlexibleNumber>,
    pub consultant_share_percent: Option<FlexibleNumber>,
    pub operator_share_percent: Option<FlexibleNumber>,
    pub clinical_support_share_percent: Option<FlexibleNumber>,
    pub assistant_primary_share_percent: Option<FlexibleNumber>,
    pub assistant_secondary_share_percent: Option<FlexibleNumber>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteCompensationPolicyRequest {
    pub policy_id: String,
}

pub async fn create_compensation_policy(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateCompensationPolicyRequest>,
) -> ApiResult<(StatusCode, Json<ServiceMutationResponse>)> {
    require_service_write(&auth)?;

    let code =
        required_text(&payload.code, MAX_CODE_LEN, "Policy code is required.")?.to_uppercase();
    let name = required_text(&payload.name, MAX_NAME_LEN, "Policy name is required.")?;
    let version = optional_text(payload.version.as_deref(), 32, "version is too long.")?
        .unwrap_or_else(|| "1".to_owned());

    let percentages = CompensationPercentages {
        doctor_pool: parse_percent(payload.doctor_pool_percent.as_ref())?,
        assistant_pool: parse_percent(payload.assistant_pool_percent.as_ref())?,
        consultant_share: parse_percent(payload.consultant_share_percent.as_ref())?,
        operator_share: parse_percent(payload.operator_share_percent.as_ref())?,
        clinical_support_share: parse_percent(payload.clinical_support_share_percent.as_ref())?,
        assistant_primary_share: parse_percent(payload.assistant_primary_share_percent.as_ref())?,
        assistant_secondary_share: parse_percent(
            payload.assistant_secondary_share_percent.as_ref(),
        )?,
    };

    validate_compensation_shares(&percentages)?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let policy_id = generate_id("cpol_")?;
    tx.execute(
        r#"INSERT INTO "ServiceCompensationRule"
            ("id", "organizationId", "code", "name", "version",
             "active", "effectiveFrom", "createdAt", "updatedAt")
           VALUES ($1, $2, $3, $4, $5, true, $6, $6, $6)"#,
        &[&policy_id, org_id, &code, &name, &version, &now_p],
    )
    .await
    .map_err(|err| {
        map_unique_violation(
            err,
            "A compensation policy with this code and version already exists.",
        )
    })?;

    // DOCTOR pool + 3 shares
    let doctor_pool_id = generate_id("cpool_")?;
    let doctor_pool_str = decimal_text(percentages.doctor_pool);
    tx.execute(
        r#"INSERT INTO "ServiceCompensationPoolRule"
            ("id", "ruleId", "pool", "percentOfService", "createdAt", "updatedAt")
           VALUES ($1, $2, 'DOCTOR'::"ServiceCompensationPool", $3::text::numeric, $4, $4)"#,
        &[&doctor_pool_id, &policy_id, &doctor_pool_str, &now_p],
    )
    .await?;

    let doctor_shares: [(&str, f64, Option<&str>, bool); 3] = [
        ("CONSULTANT", percentages.consultant_share, None, false),
        ("OPERATOR", percentages.operator_share, None, true),
        (
            "CLINICAL_SUPPORT",
            percentages.clinical_support_share,
            Some("OPERATOR"),
            false,
        ),
    ];
    for (role, share_pct, fallback_role, required) in doctor_shares {
        let share_id = generate_id("cshr_")?;
        let share_str = decimal_text(share_pct);
        tx.execute(
            r#"INSERT INTO "ServiceCompensationShare"
                ("id", "poolRuleId", "role", "sharePercent", "fallbackRole", "required", "createdAt", "updatedAt")
               VALUES (
                 $1, $2, $3::text::"ServiceCompensationRole", $4::text::numeric,
                 $5::text::"ServiceCompensationRole", $6, $7, $7
               )"#,
            &[
                &share_id,
                &doctor_pool_id,
                &role,
                &share_str,
                &fallback_role,
                &required,
                &now_p,
            ],
        )
        .await?;
    }

    // ASSISTANT pool + 2 shares
    let assistant_pool_id = generate_id("cpool_")?;
    let assistant_pool_str = decimal_text(percentages.assistant_pool);
    tx.execute(
        r#"INSERT INTO "ServiceCompensationPoolRule"
            ("id", "ruleId", "pool", "percentOfService", "createdAt", "updatedAt")
           VALUES ($1, $2, 'ASSISTANT'::"ServiceCompensationPool", $3::text::numeric, $4, $4)"#,
        &[&assistant_pool_id, &policy_id, &assistant_pool_str, &now_p],
    )
    .await?;

    let assistant_shares: [(&str, f64, Option<&str>, bool); 2] = [
        (
            "ASSISTANT_PRIMARY",
            percentages.assistant_primary_share,
            Some("OPERATOR"),
            false,
        ),
        (
            "ASSISTANT_SECONDARY",
            percentages.assistant_secondary_share,
            Some("ASSISTANT_PRIMARY"),
            false,
        ),
    ];
    for (role, share_pct, fallback_role, required) in assistant_shares {
        let share_id = generate_id("cshr_")?;
        let share_str = decimal_text(share_pct);
        tx.execute(
            r#"INSERT INTO "ServiceCompensationShare"
                ("id", "poolRuleId", "role", "sharePercent", "fallbackRole", "required", "createdAt", "updatedAt")
               VALUES (
                 $1, $2, $3::text::"ServiceCompensationRole", $4::text::numeric,
                 $5::text::"ServiceCompensationRole", $6, $7, $7
               )"#,
            &[
                &share_id,
                &assistant_pool_id,
                &role,
                &share_str,
                &fallback_role,
                &required,
                &now_p,
            ],
        )
        .await?;
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "compensation_policy.created",
            entity_type: "ServiceCompensationRule",
            entity_id: Some(&policy_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "code": code,
                "name": name,
                "version": version,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(ServiceMutationResponse {
            ok: true,
            id: policy_id,
            code: Some(code),
            status: Some("ACTIVE".to_owned()),
            retired: None,
            deleted: None,
        }),
    ))
}

pub async fn delete_compensation_policy(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<DeleteCompensationPolicyRequest>,
) -> ApiResult<Json<ServiceMutationResponse>> {
    require_service_write(&auth)?;

    let policy_id = required_text(&payload.policy_id, 128, "policyId is required.")?;
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("compensation_policy", &policy_id)]).await?;

    let existing = tx
        .query_opt(
            r#"SELECT "id", "code", "name"
               FROM "ServiceCompensationRule"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "serviceId" IS NULL
               FOR UPDATE"#,
            &[&policy_id, org_id],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_id: String = existing.get(0);
    let code: String = existing.get(1);
    let name: String = existing.get(2);

    let has_historical_use: bool = tx
        .query_one(
            r#"SELECT (
                EXISTS(SELECT 1 FROM "CompensationAccrual" WHERE "ruleId" = $1)
                OR EXISTS(SELECT 1 FROM "TreatmentService" WHERE "compensationRuleId" = $1)
            )"#,
            &[&found_id],
        )
        .await?
        .get(0);

    tx.execute(
        r#"UPDATE "ServiceCatalogItem"
           SET "defaultCompensationRuleId" = NULL,
               "updatedAt" = $1
           WHERE "organizationId" = $2
             AND "defaultCompensationRuleId" = $3"#,
        &[&now_p, org_id, &found_id],
    )
    .await?;

    if has_historical_use {
        tx.execute(
            r#"UPDATE "ServiceCompensationRule"
               SET "active" = false,
                   "effectiveTo" = $1,
                   "updatedAt" = $1
               WHERE "id" = $2
                 AND "organizationId" = $3"#,
            &[&now_p, &found_id, org_id],
        )
        .await?;
    } else {
        tx.execute(
            r#"DELETE FROM "ServiceCompensationRule"
               WHERE "id" = $1
                 AND "organizationId" = $2"#,
            &[&found_id, org_id],
        )
        .await?;
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: if has_historical_use {
                "compensation_policy.deactivated"
            } else {
                "compensation_policy.deleted"
            },
            entity_type: "ServiceCompensationRule",
            entity_id: Some(&found_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "code": code,
                "name": name,
                "historicalUse": has_historical_use,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(ServiceMutationResponse {
        ok: true,
        id: found_id,
        code: Some(code),
        status: if has_historical_use {
            Some("INACTIVE".to_owned())
        } else {
            None
        },
        retired: Some(has_historical_use),
        deleted: Some(!has_historical_use),
    }))
}

#[derive(Debug, Clone, Copy)]
pub struct CompensationPercentages {
    pub doctor_pool: f64,
    pub assistant_pool: f64,
    pub consultant_share: f64,
    pub operator_share: f64,
    pub clinical_support_share: f64,
    pub assistant_primary_share: f64,
    pub assistant_secondary_share: f64,
}

pub fn validate_compensation_shares(p: &CompensationPercentages) -> ApiResult<()> {
    let all = [
        p.doctor_pool,
        p.assistant_pool,
        p.consultant_share,
        p.operator_share,
        p.clinical_support_share,
        p.assistant_primary_share,
        p.assistant_secondary_share,
    ];
    if all
        .iter()
        .any(|&v| !v.is_finite() || !(0.0..=100.0).contains(&v))
    {
        return Err(ApiError::BadRequest(
            "Compensation percentages must be between 0 and 100.",
        ));
    }

    let doctor_share_total =
        round_2(p.consultant_share + p.operator_share + p.clinical_support_share);
    let assistant_share_total = round_2(p.assistant_primary_share + p.assistant_secondary_share);

    if doctor_share_total > 100.0 || assistant_share_total > 100.0 {
        return Err(ApiError::BadRequest(
            "Role share percentages within each compensation pool cannot exceed 100%.",
        ));
    }

    Ok(())
}

fn parse_percent(input: Option<&FlexibleNumber>) -> ApiResult<f64> {
    let Some(raw) = input else {
        return Ok(0.0);
    };
    match raw {
        FlexibleNumber::Number(n) => {
            if !n.is_finite() || !(0.0..=100.0).contains(n) {
                return Err(ApiError::BadRequest(
                    "Percentage must be between 0 and 100.",
                ));
            }
            Ok(round_2(*n))
        }
        FlexibleNumber::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return Ok(0.0);
            }
            let cleaned: String = trimmed
                .chars()
                .filter(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            if cleaned.is_empty() {
                return Ok(0.0);
            }
            let val: f64 = cleaned
                .parse()
                .map_err(|_| ApiError::BadRequest("Invalid percentage value."))?;
            if !val.is_finite() || !(0.0..=100.0).contains(&val) {
                return Err(ApiError::BadRequest(
                    "Percentage must be between 0 and 100.",
                ));
            }
            Ok(round_2(val))
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn compensation_share_validation_enforces_100_percent_cap() {
        let valid = CompensationPercentages {
            doctor_pool: 25.0,
            assistant_pool: 10.0,
            consultant_share: 20.0,
            operator_share: 60.0,
            clinical_support_share: 20.0,
            assistant_primary_share: 70.0,
            assistant_secondary_share: 30.0,
        };
        assert!(validate_compensation_shares(&valid).is_ok());

        // Doctor pool shares exceed 100%
        let over_doctor = CompensationPercentages {
            consultant_share: 30.0,
            ..valid
        };
        assert!(matches!(
            validate_compensation_shares(&over_doctor),
            Err(ApiError::BadRequest(_))
        ));

        // Assistant pool shares exceed 100%
        let over_assistant = CompensationPercentages {
            assistant_secondary_share: 35.0,
            ..valid
        };
        assert!(matches!(
            validate_compensation_shares(&over_assistant),
            Err(ApiError::BadRequest(_))
        ));

        // Negative percentage rejected
        let negative = CompensationPercentages {
            doctor_pool: -1.0,
            ..valid
        };
        assert!(matches!(
            validate_compensation_shares(&negative),
            Err(ApiError::BadRequest(_))
        ));
    }
}
