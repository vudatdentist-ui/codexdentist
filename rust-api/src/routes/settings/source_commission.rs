use super::responses::ActionMutationResponse;
use crate::AppState;
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, to_utc_primitive,
    write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{
    FlexibleBool, MAX_ID_LEN, MAX_NAME_LEN, MAX_NOTE_LEN, decimal_text, optional_text,
    required_text,
};
use crate::money::{FlexibleDecimal, cents_to_f64, parse_optional_decimal};
use crate::permissions::{ActionKey, ViewKey};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use time::{OffsetDateTime, PrimitiveDateTime};
use tokio_postgres::{IsolationLevel, Transaction};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateSourceCommissionPolicyRequest {
    pub source: String,
    pub name: String,
    pub owner_label: Option<String>,
    pub rate_percent: Option<FlexibleDecimal>,
    pub fixed_amount: Option<FlexibleDecimal>,
    pub monthly_budget: Option<FlexibleDecimal>,
    pub notes: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToggleSourceCommissionPolicyRequest {
    pub policy_id: String,
    pub active: FlexibleBool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSourceCommissionAccrualStatusRequest {
    pub accrual_id: String,
    pub status: String,
}

pub async fn create_source_commission_policy(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateSourceCommissionPolicyRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    auth.require_view(ViewKey::Settings)?;
    auth.require_action(ActionKey::SettingsManage)?;

    let source = required_text(&payload.source, 64, "source is required.")?.to_uppercase();
    let name = required_text(&payload.name, MAX_NAME_LEN, "name is required.")?;
    let owner_label = optional_text(
        payload.owner_label.as_deref(),
        MAX_NAME_LEN,
        "ownerLabel is too long.",
    )?;
    let rate_percent =
        parse_optional_decimal(payload.rate_percent.as_ref())?.unwrap_or_else(|| "0".to_owned());
    let fixed_amount =
        parse_optional_decimal(payload.fixed_amount.as_ref())?.unwrap_or_else(|| "0".to_owned());
    let monthly_budget = parse_optional_decimal(payload.monthly_budget.as_ref())?;
    let notes = optional_text(payload.notes.as_deref(), MAX_NOTE_LEN, "notes is too long.")?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let new_id = generate_id("scp_")?;
    let row = tx
        .query_one(
            r#"INSERT INTO "SourceCommissionPolicy"
                ("id", "organizationId", "source", "name", "ownerLabel",
                 "ratePercent", "fixedAmount", "monthlyBudget", "trigger",
                 "active", "notes", "createdAt", "updatedAt")
               VALUES (
                 $1, $2, $3, $4, $5,
                 $6::text::numeric, $7::text::numeric, $8::text::numeric, 'COLLECTION_RECEIVED',
                 true, $9, $10, $10
               )
               ON CONFLICT ("organizationId", "source")
               DO UPDATE SET
                 "name" = EXCLUDED."name",
                 "ownerLabel" = EXCLUDED."ownerLabel",
                 "ratePercent" = EXCLUDED."ratePercent",
                 "fixedAmount" = EXCLUDED."fixedAmount",
                 "monthlyBudget" = EXCLUDED."monthlyBudget",
                 "notes" = EXCLUDED."notes",
                 "active" = true,
                 "updatedAt" = EXCLUDED."updatedAt"
               RETURNING "id""#,
            &[
                &new_id,
                org_id,
                &source,
                &name,
                &owner_label,
                &rate_percent,
                &fixed_amount,
                &monthly_budget,
                &notes,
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
            action: "source_commission_policy.upserted",
            entity_type: "SourceCommissionPolicy",
            entity_id: Some(&policy_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "source": source,
                "ratePercent": rate_percent,
                "fixedAmount": fixed_amount,
                "monthlyBudget": monthly_budget,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse::id_only(policy_id)),
    ))
}

pub async fn toggle_source_commission_policy(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<ToggleSourceCommissionPolicyRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    auth.require_view(ViewKey::Settings)?;
    auth.require_action(ActionKey::SettingsManage)?;

    let policy_id = required_text(&payload.policy_id, MAX_ID_LEN, "policyId is required.")?;
    let active = payload.active.as_bool();
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let updated = tx
        .query_opt(
            r#"UPDATE "SourceCommissionPolicy"
               SET "active" = $1, "updatedAt" = $2
               WHERE "id" = $3 AND "organizationId" = $4
               RETURNING "id""#,
            &[&active, &now_p, &policy_id, org_id],
        )
        .await?;
    if updated.is_none() {
        return Err(ApiError::NotFound);
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: if active {
                "source_commission_policy.activated"
            } else {
                "source_commission_policy.deactivated"
            },
            entity_type: "SourceCommissionPolicy",
            entity_id: Some(&policy_id),
            ip_address: client_ip.as_deref(),
            metadata: None,
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse {
            ok: true,
            id: policy_id,
            status: None,
            active: Some(active),
            domain: None,
            setup_email: None,
            patient_id: None,
            created_count: None,
        }),
    ))
}

pub async fn generate_source_commission_accruals(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    auth.require_view(ViewKey::Settings)?;
    auth.require_action(ActionKey::SettingsManage)?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db
        .build_transaction()
        .isolation_level(IsolationLevel::Serializable)
        .start()
        .await?;

    lock_resources_ordered(&tx, &[("source_commission", org_id)]).await?;

    let policy_rows = tx
        .query(
            r#"SELECT "id", "source",
                      round("ratePercent" * 100)::bigint,
                      round("fixedAmount" * 100)::bigint
               FROM "SourceCommissionPolicy"
               WHERE "organizationId" = $1
                 AND "active" = true"#,
            &[org_id],
        )
        .await?;

    if policy_rows.is_empty() {
        tx.commit().await?;
        return Ok((
            StatusCode::OK,
            Json(ActionMutationResponse {
                ok: true,
                id: "batch".to_owned(),
                status: None,
                active: None,
                domain: None,
                setup_email: None,
                patient_id: None,
                created_count: Some(0),
            }),
        ));
    }

    struct PolicyEntry {
        id: String,
        rate_percent: f64,
        fixed_amount: f64,
    }
    let mut policy_by_source: HashMap<String, PolicyEntry> = HashMap::new();
    let mut active_sources: Vec<String> = Vec::new();
    for r in policy_rows {
        let src: String = r.get(1);
        active_sources.push(src.clone());
        policy_by_source.insert(
            src,
            PolicyEntry {
                id: r.get(0),
                rate_percent: cents_to_f64(r.get::<_, i64>(2)),
                fixed_amount: cents_to_f64(r.get::<_, i64>(3)),
            },
        );
    }

    let receipt_rows = tx
        .query(
            r#"SELECT r."id", r."clinicId", r."patientId", r."receivedAt",
                      round(r."allocatedAmount" * 100)::bigint, p."leadSource"
               FROM "Receipt" r
               JOIN "Patient" p ON p."id" = r."patientId"
               JOIN "SourceCommissionPolicy" scp
                 ON scp."organizationId" = r."organizationId"
                AND scp."source" = p."leadSource"
                AND scp."active" = true
               WHERE r."organizationId" = $1
                 AND r."clinicId" = ANY($2)
                 AND p."leadSource" = ANY($3)
                 AND NOT EXISTS (
                   SELECT 1 FROM "SourceCommissionAccrual" sca
                   WHERE sca."receiptId" = r."id" AND sca."policyId" = scp."id"
                 )
               ORDER BY r."receivedAt" ASC, r."id" ASC
               LIMIT 1000"#,
            &[org_id, &auth.accessible_clinic_ids, &active_sources],
        )
        .await?;

    let receipt_ids: Vec<String> = receipt_rows.iter().map(|r| r.get(0)).collect();
    let (refunded_by_receipt, gross_bases) =
        load_receipt_refund_ledger(&tx, org_id, &receipt_ids).await?;

    let mut created = 0usize;
    for r in receipt_rows {
        let receipt_id: String = r.get(0);
        let clinic_id: String = r.get(1);
        let patient_id: String = r.get(2);
        let received_at: PrimitiveDateTime = r.get(3);
        let allocated_cents: i64 = r.get(4);
        let source: String = r.get(5);

        let Some(policy) = policy_by_source.get(&source) else {
            continue;
        };

        let gross_cents = gross_bases
            .get(&receipt_id)
            .copied()
            .unwrap_or(allocated_cents);
        let refunded_cents = refunded_by_receipt.get(&receipt_id).copied().unwrap_or(0);
        let base_amount = cents_to_f64((gross_cents - refunded_cents).max(0));
        let commission_amount =
            receipt_commission(base_amount, policy.rate_percent, policy.fixed_amount);
        if commission_amount <= 0.0 {
            continue;
        }

        let new_id = generate_id("sca_")?;
        let base_str = decimal_text(base_amount);
        let rate_str = decimal_text(policy.rate_percent);
        let fixed_str = decimal_text(policy.fixed_amount);
        let comm_str = decimal_text(commission_amount);

        let accrual_row = tx
            .query_one(
                r#"INSERT INTO "SourceCommissionAccrual"
                    ("id", "organizationId", "clinicId", "patientId", "receiptId",
                     "policyId", "source", "baseAmount", "ratePercent", "fixedAmount",
                     "commissionAmount", "status", "earnedAt", "createdAt", "updatedAt")
                   VALUES (
                     $1, $2, $3, $4, $5,
                     $6, $7, $8::text::numeric, $9::text::numeric, $10::text::numeric,
                     $11::text::numeric, 'EARNED', $12, $13, $13
                   )
                   ON CONFLICT ("receiptId", "policyId")
                   DO UPDATE SET "updatedAt" = EXCLUDED."updatedAt"
                   RETURNING "id""#,
                &[
                    &new_id,
                    org_id,
                    &clinic_id,
                    &patient_id,
                    &receipt_id,
                    &policy.id,
                    &source,
                    &base_str,
                    &rate_str,
                    &fixed_str,
                    &comm_str,
                    &received_at,
                    &now_p,
                ],
            )
            .await?;
        let accrual_id: String = accrual_row.get(0);

        write_audit_log(
            &tx,
            AuditLogEntry {
                organization_id: org_id,
                actor_id,
                action: "source_commission.accrued",
                entity_type: "SourceCommissionAccrual",
                entity_id: Some(&accrual_id),
                ip_address: client_ip.as_deref(),
                metadata: Some(json!({
                    "commissionBasisLedgerVersion": 1,
                    "commissionBasisSnapshots": [{
                        "accrualId": accrual_id,
                        "receiptId": receipt_id,
                        "grossBase": cents_to_f64(gross_cents),
                    }],
                })),
            },
        )
        .await?;

        created += 1;
        if created >= 1000 {
            break;
        }
    }

    if created > 0 {
        write_audit_log(
            &tx,
            AuditLogEntry {
                organization_id: org_id,
                actor_id,
                action: "source_commission.generated",
                entity_type: "SourceCommissionAccrual",
                entity_id: Some("batch"),
                ip_address: client_ip.as_deref(),
                metadata: Some(json!({ "created": created })),
            },
        )
        .await?;
    }

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse {
            ok: true,
            id: "batch".to_owned(),
            status: None,
            active: None,
            domain: None,
            setup_email: None,
            patient_id: None,
            created_count: Some(created),
        }),
    ))
}

pub async fn update_source_commission_accrual_status(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateSourceCommissionAccrualStatusRequest>,
) -> ApiResult<(StatusCode, Json<ActionMutationResponse>)> {
    auth.require_view(ViewKey::Settings)?;
    auth.require_action(ActionKey::SettingsManage)?;

    let accrual_id = required_text(&payload.accrual_id, MAX_ID_LEN, "accrualId is required.")?;
    let next_status = match payload.status.trim() {
        "APPROVED" => "APPROVED",
        "PAID" => "PAID",
        "VOID" => "VOID",
        _ => {
            return Err(ApiError::BadRequest(
                "status must be APPROVED, PAID, or VOID.",
            ));
        }
    };

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());
    let paid_at: Option<PrimitiveDateTime> = if next_status == "PAID" {
        Some(now_p)
    } else {
        None
    };

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let required_prior: Option<&str> = match next_status {
        "APPROVED" => Some("EARNED"),
        "PAID" => Some("APPROVED"),
        _ => None,
    };

    let updated = if let Some(prior) = required_prior {
        tx.query_opt(
            r#"UPDATE "SourceCommissionAccrual"
               SET "status" = $1, "paidAt" = $2, "updatedAt" = $3
               WHERE "id" = $4
                 AND "organizationId" = $5
                 AND "clinicId" = ANY($6)
                 AND "status" = $7
               RETURNING "id""#,
            &[
                &next_status,
                &paid_at,
                &now_p,
                &accrual_id,
                org_id,
                &auth.accessible_clinic_ids,
                &prior,
            ],
        )
        .await?
    } else {
        tx.query_opt(
            r#"UPDATE "SourceCommissionAccrual"
               SET "status" = $1, "paidAt" = $2, "updatedAt" = $3
               WHERE "id" = $4
                 AND "organizationId" = $5
                 AND "clinicId" = ANY($6)
               RETURNING "id""#,
            &[
                &next_status,
                &paid_at,
                &now_p,
                &accrual_id,
                org_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?
    };

    if updated.is_none() {
        return Err(ApiError::Conflict(
            "Commission accrual not found or transition is not allowed.",
        ));
    }

    let action = match next_status {
        "PAID" => "source_commission_accrual.paid",
        "VOID" => "source_commission_accrual.voided",
        _ => "source_commission_accrual.approved",
    };

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action,
            entity_type: "SourceCommissionAccrual",
            entity_id: Some(&accrual_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "status": next_status })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::OK,
        Json(ActionMutationResponse {
            ok: true,
            id: accrual_id,
            status: Some(next_status.to_owned()),
            active: None,
            domain: None,
            setup_email: None,
            patient_id: None,
            created_count: None,
        }),
    ))
}

async fn load_receipt_refund_ledger(
    tx: &Transaction<'_>,
    organization_id: &str,
    receipt_ids: &[String],
) -> ApiResult<(HashMap<String, i64>, HashMap<String, i64>)> {
    if receipt_ids.is_empty() {
        return Ok((HashMap::new(), HashMap::new()));
    }

    let receipt_set: HashSet<&str> = receipt_ids.iter().map(String::as_str).collect();
    let alloc_rows = tx
        .query(
            r#"SELECT DISTINCT "invoiceId"
               FROM "ReceiptAllocation"
               WHERE "organizationId" = $1
                 AND "receiptId" = ANY($2)
                 AND "invoiceId" IS NOT NULL"#,
            &[&organization_id, &receipt_ids],
        )
        .await?;

    let mut invoice_ids: HashSet<String> = alloc_rows
        .into_iter()
        .filter_map(|r| r.get::<_, Option<String>>(0))
        .collect();

    let audit_seed_rows = tx
        .query(
            r#"SELECT "entityId", "metadata"
               FROM "AuditLog"
               WHERE "organizationId" = $1
                 AND "action" = 'invoice.refund_recorded'
                 AND "entityType" = 'Invoice'"#,
            &[&organization_id],
        )
        .await?;

    let mut audits_by_invoice: HashMap<String, Vec<Value>> = HashMap::new();
    for row in audit_seed_rows {
        let Some(inv_id) = row.get::<_, Option<String>>(0) else {
            continue;
        };
        let Some(meta) = row.get::<_, Option<Value>>(1) else {
            continue;
        };
        let touches_receipt = meta
            .get("refundShares")
            .and_then(Value::as_array)
            .is_some_and(|shares| {
                shares.iter().any(|s| {
                    s.get("receiptId")
                        .and_then(Value::as_str)
                        .is_some_and(|rid| receipt_set.contains(rid))
                })
            });
        if touches_receipt || invoice_ids.contains(&inv_id) {
            invoice_ids.insert(inv_id.clone());
            audits_by_invoice.entry(inv_id).or_default().push(meta);
        }
    }

    if invoice_ids.is_empty() {
        return Ok((HashMap::new(), HashMap::new()));
    }

    let inv_vec: Vec<String> = invoice_ids.into_iter().collect();
    let refund_payments = tx
        .query(
            r#"SELECT p."id", p."invoiceId", round(p."amount" * 100)::bigint
               FROM "Payment" p
               JOIN "Invoice" i ON i."id" = p."invoiceId"
               WHERE i."organizationId" = $1
                 AND p."invoiceId" = ANY($2)
                 AND p."amount" < 0
                 AND p."method" LIKE 'refund:%'"#,
            &[&organization_id, &inv_vec],
        )
        .await?;

    let mut by_receipt: HashMap<String, i64> = HashMap::new();
    let mut gross_bases: HashMap<String, i64> = HashMap::new();

    for prow in refund_payments {
        let payment_id: String = prow.get(0);
        let invoice_id: String = prow.get(1);
        let amount_cents: i64 = prow.get(2);

        let matching: Vec<&Value> = audits_by_invoice
            .get(&invoice_id)
            .into_iter()
            .flatten()
            .filter(|m| m.get("paymentId").and_then(Value::as_str) == Some(payment_id.as_str()))
            .collect();
        if matching.len() != 1 {
            return Err(ApiError::Conflict("Refund ledger history is unreconciled."));
        }
        let meta = matching[0];
        let version_ok = meta.get("refundLedgerVersion").and_then(Value::as_i64) == Some(1);
        let (Some(shares), Some(bases)) = (
            meta.get("refundShares").and_then(Value::as_array),
            meta.get("receiptGrossBases").and_then(Value::as_array),
        ) else {
            return Err(ApiError::Conflict("Refund ledger history is unreconciled."));
        };
        if !version_ok {
            return Err(ApiError::Conflict("Refund ledger history is unreconciled."));
        }

        let mut total_cents = 0i64;
        for share in shares {
            let Some(rid) = share.get("receiptId").and_then(Value::as_str) else {
                return Err(ApiError::Conflict("Refund ledger history is unreconciled."));
            };
            let cents = value_to_cents(share.get("amount"))
                .ok_or(ApiError::Conflict("Refund ledger history is unreconciled."))?;
            if cents <= 0 {
                return Err(ApiError::Conflict("Refund ledger history is unreconciled."));
            }
            let base_cents = bases
                .iter()
                .find(|b| b.get("receiptId").and_then(Value::as_str) == Some(rid))
                .and_then(|b| value_to_cents(b.get("amount")))
                .ok_or(ApiError::Conflict("Refund ledger history is unreconciled."))?;
            gross_bases.insert(rid.to_owned(), base_cents);
            *by_receipt.entry(rid.to_owned()).or_insert(0) += cents;
            total_cents += cents;
        }

        if total_cents != -amount_cents {
            return Err(ApiError::Conflict("Refund ledger history is unreconciled."));
        }
    }

    Ok((by_receipt, gross_bases))
}

pub(crate) fn receipt_commission(base_amount: f64, rate_percent: f64, fixed_amount: f64) -> f64 {
    if base_amount > 0.0 {
        ((base_amount * rate_percent) / 100.0 + fixed_amount)
            .round()
            .max(0.0)
    } else {
        0.0
    }
}

fn value_to_cents(val: Option<&Value>) -> Option<i64> {
    let f = match val? {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => s.trim().parse::<f64>().ok()?,
        _ => return None,
    };
    if !f.is_finite() {
        return None;
    }
    #[allow(clippy::cast_possible_truncation)]
    Some((f * 100.0).round() as i64)
}
