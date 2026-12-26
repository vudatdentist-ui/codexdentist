use super::compensation::{
    CompensationParticipants, calculate_service_progress_compensation, load_compensation_rule,
};
use super::materials::consume_service_materials;
use crate::AppState;
use crate::db::{
    AuditLogEntry, database_actor_id, generate_id, lock_resources_ordered, to_utc_primitive,
    write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::input::{decimal_text, non_empty};
use crate::permissions::{ActionKey, ViewKey};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::json;
use time::OffsetDateTime;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordServiceProgressRequest {
    pub treatment_service_id: String,
    #[serde(default, deserialize_with = "deserialize_optional_nullable_string")]
    pub consultant_id: Option<Option<String>>,
    pub performed_by_id: Option<String>,
    pub clinical_support_id: Option<String>,
    pub assistant_primary_id: Option<String>,
    pub assistant_secondary_id: Option<String>,
    pub note: Option<String>,
    pub to_progress_percent: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordServiceProgressResponse {
    pub ok: bool,
    pub progress_event_id: String,
    pub treatment_service_id: String,
    pub patient_id: String,
    pub from_progress_percent: f64,
    pub to_progress_percent: f64,
    pub status: String,
}

/// POST /api/v1/journey/treatment-services/progress
pub async fn record_journey_service_progress(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<RecordServiceProgressRequest>,
) -> ApiResult<Json<RecordServiceProgressResponse>> {
    auth.require_view(ViewKey::Journey)?;
    auth.require_action(ActionKey::TreatmentServiceProgress)?;

    let service_id = payload.treatment_service_id.trim().to_owned();
    let performed_by_id = non_empty(payload.performed_by_id.as_deref())
        .map(str::to_owned)
        .unwrap_or_else(|| auth.session.user_id.clone());
    let clinical_support_id = non_empty(payload.clinical_support_id.as_deref()).map(str::to_owned);
    let assistant_primary_id =
        non_empty(payload.assistant_primary_id.as_deref()).map(str::to_owned);
    let assistant_secondary_id =
        non_empty(payload.assistant_secondary_id.as_deref()).map(str::to_owned);
    let note = non_empty(payload.note.as_deref()).map(str::to_owned);

    let to_progress_percent = parse_progress(payload.to_progress_percent).ok_or(
        ApiError::BadRequest("Progress percent must be between 0 and 100."),
    )?;

    if service_id.is_empty() || performed_by_id.is_empty() {
        return Err(ApiError::BadRequest(
            "treatmentServiceId and performedById are required.",
        ));
    }

    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("treatment_service", &service_id)]).await?;

    let service_row = tx
        .query_opt(
            r#"SELECT
                "id",
                "clinicId",
                "patientId",
                "serviceCatalogItemId",
                "compensationRuleId",
                "compensationRuleCode",
                "compensationRuleName",
                "compensationRuleVersion",
                "createdById",
                "serviceCode",
                "serviceName",
                "finalPrice"::double precision,
                "currentProgressPercent"::double precision
               FROM "TreatmentService"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)
               FOR UPDATE"#,
            &[
                &service_id,
                &auth.session.organization_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_service_id: String = service_row.get(0);
    let service_clinic_id: String = service_row.get(1);
    let patient_id: String = service_row.get(2);
    let catalog_item_id: Option<String> = service_row.get(3);
    let comp_rule_id: Option<String> = service_row.get(4);
    let comp_rule_code: Option<String> = service_row.get(5);
    let comp_rule_name: Option<String> = service_row.get(6);
    let comp_rule_version: Option<String> = service_row.get(7);
    let created_by_id: String = service_row.get(8);
    let service_code: String = service_row.get(9);
    let service_name: String = service_row.get(10);
    let final_price: f64 = service_row.get(11);
    let from_progress_percent: f64 = service_row.get(12);

    let consultant_id = match payload.consultant_id {
        Some(explicit) => explicit,
        None => Some(created_by_id),
    };

    let mut unique_participants: Vec<String> = Vec::new();
    for candidate in [
        consultant_id.as_deref(),
        Some(performed_by_id.as_str()),
        clinical_support_id.as_deref(),
        assistant_primary_id.as_deref(),
        assistant_secondary_id.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        if !unique_participants.iter().any(|p| p == candidate) {
            unique_participants.push(candidate.to_owned());
        }
    }

    let valid_participant_count: i64 = tx
        .query_one(
            r#"SELECT COUNT(DISTINCT u."id")::bigint
               FROM "User" u
               JOIN "UserRoleAssignment" ura ON ura."userId" = u."id"
               WHERE u."id" = ANY($1)
                 AND u."organizationId" = $2
                 AND u."active" = true
                 AND ura."active" = true
                 AND ura."role" <> 'PATIENT'::"UserRole"
                 AND (ura."clinicId" IS NULL OR ura."clinicId" = $3)"#,
            &[
                &unique_participants,
                &auth.session.organization_id,
                &service_clinic_id,
            ],
        )
        .await?
        .get(0);

    if usize::try_from(valid_participant_count).unwrap_or(0) != unique_participants.len() {
        return Err(ApiError::BadRequest(
            "One or more treatment progress participants are invalid or outside clinic scope.",
        ));
    }

    if to_progress_percent < from_progress_percent {
        return Err(ApiError::Conflict(
            "Treatment progress percentage cannot regress.",
        ));
    }

    let progress_delta_percent = (to_progress_percent - from_progress_percent).max(0.0);
    let next_status = if to_progress_percent >= 100.0 {
        "COMPLETED"
    } else if to_progress_percent > 0.0 {
        "IN_PROGRESS"
    } else {
        "PLANNED"
    };

    let next_step_sequence: Option<i32> = if let Some(ref cat_id) = catalog_item_id {
        let target_pct = to_progress_percent.round() as i32;
        tx.query_opt(
            r#"SELECT "sequence"
               FROM "ServiceStep"
               WHERE "serviceId" = $1
                 AND "defaultProgress" = $2
               ORDER BY "sequence" ASC
               LIMIT 1"#,
            &[cat_id, &target_pct],
        )
        .await?
        .map(|r| r.get(0))
    } else {
        None
    };

    let now_p = to_utc_primitive(OffsetDateTime::now_utc());
    let progress_event_id = generate_id("pevt_")?;
    let from_str = decimal_text(from_progress_percent);
    let to_str = decimal_text(to_progress_percent);
    let delta_str = decimal_text(progress_delta_percent);

    tx.execute(
        r#"INSERT INTO "TreatmentServiceProgressEvent"
            ("id", "organizationId", "clinicId", "treatmentServiceId",
             "consultantId", "performedById", "clinicalSupportId",
             "assistantPrimaryId", "assistantSecondaryId",
             "fromProgressPercent", "toProgressPercent", "progressDeltaPercent",
             "note", "occurredAt", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4,
             $5, $6, $7,
             $8, $9,
             $10::text::numeric, $11::text::numeric, $12::text::numeric,
             $13, $14, $14, $14
           )"#,
        &[
            &progress_event_id,
            &auth.session.organization_id,
            &service_clinic_id,
            &found_service_id,
            &consultant_id,
            &performed_by_id,
            &clinical_support_id,
            &assistant_primary_id,
            &assistant_secondary_id,
            &from_str,
            &to_str,
            &delta_str,
            &note,
            &now_p,
        ],
    )
    .await?;

    if progress_delta_percent > 0.0 {
        let rule = load_compensation_rule(&tx, comp_rule_id.as_deref()).await?;
        let compensation = calculate_service_progress_compensation(
            final_price,
            progress_delta_percent,
            CompensationParticipants {
                consultant_id: consultant_id.as_deref(),
                operator_id: &performed_by_id,
                clinical_support_id: clinical_support_id.as_deref(),
                assistant_primary_id: assistant_primary_id.as_deref(),
                assistant_secondary_id: assistant_secondary_id.as_deref(),
            },
            &rule,
        );

        if compensation.total_compensation_amount > 0.0 {
            let accrual_id = generate_id("cacc_")?;
            let rule_snapshot = serde_json::to_value(&rule)
                .map_err(|err| ApiError::from_internal("comp_rule_snapshot", err))?;
            let svc_amt_str = decimal_text(final_price);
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
                    &auth.session.organization_id,
                    &service_clinic_id,
                    &found_service_id,
                    &progress_event_id,
                    &comp_rule_id,
                    &comp_rule_code,
                    &comp_rule_name,
                    &comp_rule_version,
                    &rule_snapshot,
                    &svc_amt_str,
                    &delta_str,
                    &doc_pool_str,
                    &asst_pool_str,
                    &total_comp_str,
                    &now_p,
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
                        &auth.session.organization_id,
                        &service_clinic_id,
                        &accrual_id,
                        &line.participant_id,
                        &line.pool,
                        &line.role,
                        &share_str,
                        &amt_str,
                        &line.resolved_from_fallback,
                        &line.source_role,
                        &now_p,
                    ],
                )
                .await?;
            }
        }

        if let Some(ref cat_id) = catalog_item_id {
            consume_service_materials(
                &tx,
                &auth.session.organization_id,
                &service_clinic_id,
                cat_id,
                &service_code,
                &service_name,
                &progress_event_id,
                progress_delta_percent,
                &performed_by_id,
                now_p,
            )
            .await?;
        }
    }

    tx.execute(
        r#"UPDATE "TreatmentService"
           SET "currentProgressPercent" = $1::text::numeric,
               "currentStepSequence" = $2,
               "status" = $3::text::"TreatmentServiceStatus",
               "updatedAt" = $4
           WHERE "id" = $5 AND "organizationId" = $6"#,
        &[
            &to_str,
            &next_step_sequence,
            &next_status,
            &now_p,
            &found_service_id,
            &auth.session.organization_id,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: "journey.treatment_service_progress_recorded",
            entity_type: "TreatmentServiceProgressEvent",
            entity_id: Some(&progress_event_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "patientId": patient_id,
                "treatmentServiceId": found_service_id,
                "fromProgressPercent": from_progress_percent,
                "toProgressPercent": to_progress_percent,
                "progressDeltaPercent": progress_delta_percent,
                "status": next_status,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(RecordServiceProgressResponse {
        ok: true,
        progress_event_id,
        treatment_service_id: found_service_id,
        patient_id,
        from_progress_percent,
        to_progress_percent,
        status: next_status.to_owned(),
    }))
}

fn parse_progress(value: f64) -> Option<f64> {
    if !value.is_finite() || !(0.0..=100.0).contains(&value) {
        return None;
    }
    Some(value.round())
}

fn deserialize_optional_nullable_string<'de, D>(
    deserializer: D,
) -> Result<Option<Option<String>>, D::Error>
where
    D: Deserializer<'de>,
{
    let opt = Option::<String>::deserialize(deserializer)?;
    let normalized = opt.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
    Ok(Some(normalized))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn optional_nullable_consultant_deserialization_distinguishes_omitted_and_null() {
        let omitted: RecordServiceProgressRequest =
            serde_json::from_str(r#"{"treatmentServiceId":"ts1","toProgressPercent":50}"#).unwrap();
        assert!(omitted.consultant_id.is_none());

        let explicit_null: RecordServiceProgressRequest = serde_json::from_str(
            r#"{"treatmentServiceId":"ts1","consultantId":null,"toProgressPercent":50}"#,
        )
        .unwrap();
        assert_eq!(explicit_null.consultant_id, Some(None));

        let explicit_val: RecordServiceProgressRequest = serde_json::from_str(
            r#"{"treatmentServiceId":"ts1","consultantId":"u_1","toProgressPercent":50}"#,
        )
        .unwrap();
        assert_eq!(explicit_val.consultant_id, Some(Some("u_1".to_owned())));
    }
}
