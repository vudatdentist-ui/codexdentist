use crate::db::generate_id;
use crate::error::{ApiError, ApiResult};
use crate::input::decimal_text;
use serde::Serialize;
use time::PrimitiveDateTime;
use tokio_postgres::Transaction;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct CompensationRuleInput {
    doctor_pool_percent: f64,
    assistant_pool_percent: f64,
    doctor_shares: DoctorShares,
    assistant_shares: AssistantShares,
    fallback_missing_clinical_support_to_operator: bool,
    fallback_missing_assistant_primary_to_operator: bool,
    fallback_missing_assistant_secondary_to_primary: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DoctorShares {
    consultant_percent: f64,
    operator_percent: f64,
    clinical_support_percent: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct AssistantShares {
    primary_percent: f64,
    secondary_percent: f64,
}

impl Default for CompensationRuleInput {
    fn default() -> Self {
        Self {
            doctor_pool_percent: 10.0,
            assistant_pool_percent: 2.0,
            doctor_shares: DoctorShares {
                consultant_percent: 20.0,
                operator_percent: 50.0,
                clinical_support_percent: 30.0,
            },
            assistant_shares: AssistantShares {
                primary_percent: 70.0,
                secondary_percent: 30.0,
            },
            fallback_missing_clinical_support_to_operator: true,
            fallback_missing_assistant_primary_to_operator: true,
            fallback_missing_assistant_secondary_to_primary: true,
        }
    }
}

pub(super) struct CompensationParticipants<'a> {
    pub(super) consultant_id: Option<&'a str>,
    pub(super) operator_id: &'a str,
    pub(super) clinical_support_id: Option<&'a str>,
    pub(super) assistant_primary_id: Option<&'a str>,
    pub(super) assistant_secondary_id: Option<&'a str>,
}

pub(super) struct CompensationLine {
    pub(super) participant_id: String,
    pub(super) pool: &'static str,
    pub(super) role: &'static str,
    pub(super) share_percent: f64,
    pub(super) amount: f64,
    pub(super) resolved_from_fallback: bool,
    pub(super) source_role: Option<&'static str>,
}

pub(super) struct CompensationResult {
    pub(super) doctor_pool_amount: f64,
    pub(super) assistant_pool_amount: f64,
    pub(super) total_compensation_amount: f64,
    pub(super) lines: Vec<CompensationLine>,
}

pub(super) async fn load_compensation_rule(
    tx: &Transaction<'_>,
    rule_id: Option<&str>,
) -> ApiResult<CompensationRuleInput> {
    let Some(rule_id) = rule_id else {
        return Ok(CompensationRuleInput::default());
    };

    let pool_rows = tx
        .query(
            r#"SELECT "id", "pool"::text, "percentOfService"::double precision
               FROM "ServiceCompensationPoolRule"
               WHERE "ruleId" = $1"#,
            &[&rule_id],
        )
        .await?;

    if pool_rows.is_empty() {
        return Ok(CompensationRuleInput::default());
    }

    let mut doctor_pool_id: Option<String> = None;
    let mut assistant_pool_id: Option<String> = None;
    let mut doctor_pool_percent = 0.0_f64;
    let mut assistant_pool_percent = 0.0_f64;
    let mut pool_ids: Vec<String> = Vec::with_capacity(pool_rows.len());

    for row in pool_rows {
        let id: String = row.get(0);
        let pool: String = row.get(1);
        let pct: f64 = row.get(2);
        pool_ids.push(id.clone());
        match pool.as_str() {
            "DOCTOR" => {
                doctor_pool_id = Some(id);
                doctor_pool_percent = pct;
            }
            "ASSISTANT" => {
                assistant_pool_id = Some(id);
                assistant_pool_percent = pct;
            }
            _ => {}
        }
    }

    let share_rows = tx
        .query(
            r#"SELECT "poolRuleId", "role"::text, "sharePercent"::double precision, "fallbackRole"::text
               FROM "ServiceCompensationShare"
               WHERE "poolRuleId" = ANY($1)"#,
            &[&pool_ids],
        )
        .await?;

    let mut consultant_percent = 0.0_f64;
    let mut operator_percent = 0.0_f64;
    let mut clinical_support_percent = 0.0_f64;
    let mut primary_percent = 0.0_f64;
    let mut secondary_percent = 0.0_f64;
    let mut fallback_cs = false;
    let mut fallback_ap_op = false;
    let mut fallback_as_ap = false;

    for row in share_rows {
        let pool_id: String = row.get(0);
        let role: String = row.get(1);
        let pct: f64 = row.get(2);
        let fallback_role: Option<String> = row.get(3);

        if doctor_pool_id.as_deref() == Some(pool_id.as_str()) {
            match role.as_str() {
                "CONSULTANT" => consultant_percent = pct,
                "OPERATOR" => operator_percent = pct,
                "CLINICAL_SUPPORT" => {
                    clinical_support_percent = pct;
                    fallback_cs = fallback_role.is_some();
                }
                _ => {}
            }
        } else if assistant_pool_id.as_deref() == Some(pool_id.as_str()) {
            match role.as_str() {
                "ASSISTANT_PRIMARY" => {
                    primary_percent = pct;
                    fallback_ap_op = fallback_role.as_deref() == Some("OPERATOR");
                }
                "ASSISTANT_SECONDARY" => {
                    secondary_percent = pct;
                    fallback_as_ap = fallback_role.is_some();
                }
                _ => {}
            }
        }
    }

    Ok(CompensationRuleInput {
        doctor_pool_percent,
        assistant_pool_percent,
        doctor_shares: DoctorShares {
            consultant_percent,
            operator_percent,
            clinical_support_percent,
        },
        assistant_shares: AssistantShares {
            primary_percent,
            secondary_percent,
        },
        fallback_missing_clinical_support_to_operator: fallback_cs,
        fallback_missing_assistant_primary_to_operator: fallback_ap_op,
        fallback_missing_assistant_secondary_to_primary: fallback_as_ap,
    })
}

pub(super) fn calculate_service_progress_compensation(
    service_amount: f64,
    progress_delta_percent: f64,
    participants: CompensationParticipants<'_>,
    rule: &CompensationRuleInput,
) -> CompensationResult {
    let earned_service_amount = (service_amount * (progress_delta_percent / 100.0)).round();
    let doctor_pool_amount = (earned_service_amount * (rule.doctor_pool_percent / 100.0)).round();
    let assistant_pool_amount =
        (earned_service_amount * (rule.assistant_pool_percent / 100.0)).round();
    let mut lines = Vec::new();

    let mut push_line = |participant_id: Option<&str>,
                         pool: &'static str,
                         pool_amount: f64,
                         role: &'static str,
                         share_percent: f64,
                         resolved_from_fallback: bool,
                         source_role: Option<&'static str>| {
        let Some(uid) = participant_id else {
            return;
        };
        let amount = (pool_amount * (share_percent / 100.0)).round();
        lines.push(CompensationLine {
            participant_id: uid.to_owned(),
            pool,
            role,
            share_percent,
            amount,
            resolved_from_fallback,
            source_role,
        });
    };

    push_line(
        participants.consultant_id,
        "DOCTOR",
        doctor_pool_amount,
        "CONSULTANT",
        rule.doctor_shares.consultant_percent,
        false,
        None,
    );
    push_line(
        Some(participants.operator_id),
        "DOCTOR",
        doctor_pool_amount,
        "OPERATOR",
        rule.doctor_shares.operator_percent,
        false,
        None,
    );

    let cs_participant = participants.clinical_support_id.or_else(|| {
        rule.fallback_missing_clinical_support_to_operator
            .then_some(participants.operator_id)
    });
    push_line(
        cs_participant,
        "DOCTOR",
        doctor_pool_amount,
        "CLINICAL_SUPPORT",
        rule.doctor_shares.clinical_support_percent,
        participants.clinical_support_id.is_none(),
        participants
            .clinical_support_id
            .is_none()
            .then_some("OPERATOR"),
    );

    let ap_participant = participants
        .assistant_primary_id
        .or(participants.assistant_secondary_id)
        .or_else(|| {
            rule.fallback_missing_assistant_primary_to_operator
                .then_some(participants.operator_id)
        });
    let ap_source_role = if participants.assistant_primary_id.is_some() {
        None
    } else if participants.assistant_secondary_id.is_some() {
        Some("ASSISTANT_SECONDARY")
    } else if ap_participant.is_some() {
        Some("OPERATOR")
    } else {
        None
    };
    push_line(
        ap_participant,
        "ASSISTANT",
        assistant_pool_amount,
        "ASSISTANT_PRIMARY",
        rule.assistant_shares.primary_percent,
        ap_source_role.is_some(),
        ap_source_role,
    );

    let as_participant = participants.assistant_secondary_id.or_else(|| {
        if rule.fallback_missing_assistant_secondary_to_primary {
            participants.assistant_primary_id.or_else(|| {
                rule.fallback_missing_assistant_primary_to_operator
                    .then_some(participants.operator_id)
            })
        } else {
            None
        }
    });
    let as_source_role = if participants.assistant_secondary_id.is_some() {
        None
    } else if participants.assistant_primary_id.is_some() {
        Some("ASSISTANT_PRIMARY")
    } else if as_participant.is_some() {
        Some("OPERATOR")
    } else {
        None
    };
    push_line(
        as_participant,
        "ASSISTANT",
        assistant_pool_amount,
        "ASSISTANT_SECONDARY",
        rule.assistant_shares.secondary_percent,
        as_source_role.is_some(),
        as_source_role,
    );

    CompensationResult {
        doctor_pool_amount,
        assistant_pool_amount,
        total_compensation_amount: doctor_pool_amount + assistant_pool_amount,
        lines,
    }
}

/// The rule as the treatment refers to it; it stays on the accrual if the rule changes later.
pub(super) struct CompensationRuleReference {
    pub(super) id: Option<String>,
    pub(super) code: Option<String>,
    pub(super) name: Option<String>,
    pub(super) version: Option<String>,
}

/// The piece of work that is being paid for.
pub(super) struct ProgressForPay<'a> {
    pub(super) organization_id: &'a str,
    pub(super) clinic_id: &'a str,
    pub(super) treatment_service_id: &'a str,
    pub(super) progress_event_id: &'a str,
    pub(super) service_amount: f64,
    pub(super) progress_delta_percent: f64,
}

/// Writes down what the staff earned with this progress, for the next payroll run.
pub(super) async fn record_compensation_accrual(
    tx: &Transaction<'_>,
    progress: ProgressForPay<'_>,
    rule: &CompensationRuleInput,
    rule_reference: &CompensationRuleReference,
    compensation: &CompensationResult,
    now: PrimitiveDateTime,
) -> ApiResult<()> {
    if compensation.total_compensation_amount <= 0.0 {
        return Ok(());
    }
    let accrual_id = generate_id("cacc_")?;
    let rule_snapshot = serde_json::to_value(rule)
        .map_err(|err| ApiError::from_internal("comp_rule_snapshot", err))?;
    let svc_amt_str = decimal_text(progress.service_amount);
    let doc_pool_str = decimal_text(compensation.doctor_pool_amount);
    let asst_pool_str = decimal_text(compensation.assistant_pool_amount);
    let total_comp_str = decimal_text(compensation.total_compensation_amount);

    tx.execute(
        r#"INSERT INTO "CompensationAccrual"
            ("id", "organizationId", "clinicId", "treatmentServiceId", "progressEventId",
             "ruleId", "ruleCode", "ruleName", "ruleVersion", "ruleSnapshot",
             "status", "serviceAmount", "earnedProgressPercent",
             "doctorPoolAmount", "assistantPoolAmount", "totalAmount",
             "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5,
             $6, $7, $8, $9, $10,
             'EARNED'::"CompensationAccrualStatus", $11::text::numeric, $12::text::numeric,
             $13::text::numeric, $14::text::numeric, $15::text::numeric,
             $16, $16
           )"#,
        &[
            &accrual_id,
            &progress.organization_id,
            &progress.clinic_id,
            &progress.treatment_service_id,
            &progress.progress_event_id,
            &rule_reference.id,
            &rule_reference.code,
            &rule_reference.name,
            &rule_reference.version,
            &rule_snapshot,
            &svc_amt_str,
            &decimal_text(progress.progress_delta_percent),
            &doc_pool_str,
            &asst_pool_str,
            &total_comp_str,
            &now,
        ],
    )
    .await?;

    for line in &compensation.lines {
        let line_id = generate_id("caccl_")?;
        let share_str = decimal_text(line.share_percent);
        let amt_str = decimal_text(line.amount);
        tx.execute(
            r#"INSERT INTO "CompensationAccrualLine"
                ("id", "organizationId", "clinicId", "accrualId", "userId",
                 "pool", "role", "sharePercent", "amount",
                 "resolvedFromFallback", "sourceRole", "createdAt", "updatedAt")
               VALUES (
                 $1, $2, $3, $4, $5,
                 $6::text::"ServiceCompensationPool", $7::text::"ServiceCompensationRole",
                 $8::text::numeric, $9::text::numeric,
                 $10, $11::text::"ServiceCompensationRole", $12, $12
               )"#,
            &[
                &line_id,
                &progress.organization_id,
                &progress.clinic_id,
                &accrual_id,
                &line.participant_id,
                &line.pool,
                &line.role,
                &share_str,
                &amt_str,
                &line.resolved_from_fallback,
                &line.source_role,
                &now,
            ],
        )
        .await?;
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn compensation_calculation_matches_default_rule_and_fallbacks() {
        let rule = CompensationRuleInput::default();
        let result = calculate_service_progress_compensation(
            10_000_000.0,
            50.0,
            CompensationParticipants {
                consultant_id: Some("doc_c"),
                operator_id: "doc_o",
                clinical_support_id: None,
                assistant_primary_id: None,
                assistant_secondary_id: None,
            },
            &rule,
        );
        // Earned = 5,000,000 -> doctorPool = 500,000 (10%), assistantPool = 100,000 (2%)
        assert_eq!(result.doctor_pool_amount, 500_000.0);
        assert_eq!(result.assistant_pool_amount, 100_000.0);
        assert_eq!(result.total_compensation_amount, 600_000.0);
        assert_eq!(result.lines.len(), 5);
        // Clinical support falls back to operator
        let cs = result
            .lines
            .iter()
            .find(|l| l.role == "CLINICAL_SUPPORT")
            .unwrap();
        assert_eq!(cs.participant_id, "doc_o");
        assert!(cs.resolved_from_fallback);
        assert_eq!(cs.source_role, Some("OPERATOR"));
        assert_eq!(cs.amount, 150_000.0);
    }
}
