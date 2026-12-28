use crate::AppState;
use crate::access::find_accessible_patient;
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
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::OffsetDateTime;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateTreatmentServicesRequest {
    pub patient_id: String,
    pub service_catalog_item_id: String,
    pub treatment_plan_id: Option<String>,
    pub diagnosis: Option<String>,
    #[serde(default)]
    pub targets: Vec<String>,
    pub targets_text: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateTreatmentServicesResponse {
    pub ok: bool,
    pub patient_id: String,
    pub service_ids: Vec<String>,
    pub service_codes: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateTreatmentServiceDiscountRequest {
    pub treatment_service_id: String,
    pub discount: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateTreatmentServiceDiscountResponse {
    pub ok: bool,
    pub treatment_service_id: String,
    pub patient_id: String,
    pub list_price: f64,
    pub discount: f64,
    pub final_price: f64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteTreatmentServiceRequest {
    pub treatment_service_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteTreatmentServiceResponse {
    pub ok: bool,
    pub treatment_service_id: String,
    pub patient_id: String,
}

/// POST /api/v1/journey/treatment-services
pub async fn create_journey_treatment_services(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateTreatmentServicesRequest>,
) -> ApiResult<(StatusCode, Json<CreateTreatmentServicesResponse>)> {
    auth.require_view(ViewKey::Journey)?;
    auth.require_action(ActionKey::TreatmentPlanCreate)?;

    if auth.session.user_id.starts_with("demo-") {
        return Err(ApiError::Forbidden);
    }

    let patient_id = payload.patient_id.trim().to_owned();
    let catalog_item_id = payload.service_catalog_item_id.trim().to_owned();
    let diagnosis = payload
        .diagnosis
        .as_deref()
        .map(str::trim)
        .unwrap_or_default()
        .to_owned();

    let mut targets: Vec<String> = payload
        .targets
        .into_iter()
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty())
        .collect();
    if targets.is_empty()
        && let Some(ref raw) = payload.targets_text
    {
        targets = raw
            .lines()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
            .collect();
    }

    if patient_id.is_empty() || catalog_item_id.is_empty() || targets.is_empty() {
        return Err(ApiError::BadRequest(
            "Patient ID, service catalog item ID, and at least one target are required.",
        ));
    }

    let treatment_plan_id = non_empty(payload.treatment_plan_id.as_deref()).map(str::to_owned);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let actor_id = database_actor_id(&auth.session.user_id);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let patient = find_accessible_patient(&tx, &auth, &patient_id)
        .await?
        .ok_or(ApiError::NotFound)?;

    let catalog_row = tx
        .query_opt(
            r#"SELECT
                s."id",
                s."code",
                s."name",
                s."defaultPrice"::double precision,
                s."defaultCompensationRuleId",
                r."code",
                r."name",
                r."version"
               FROM "ServiceCatalogItem" s
               LEFT JOIN "ServiceCompensationRule" r ON r."id" = s."defaultCompensationRuleId"
               WHERE s."id" = $1
                 AND s."organizationId" = $2
                 AND s."status" = 'ACTIVE'::"ServiceCatalogStatus""#,
            &[&catalog_item_id, &auth.session.organization_id],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    if let Some(ref plan_id) = treatment_plan_id {
        let plan_ok = tx
            .query_opt(
                r#"SELECT 1 FROM "TreatmentPlan" WHERE "id" = $1 AND "patientId" = $2"#,
                &[plan_id, &patient.id],
            )
            .await?;
        if plan_ok.is_none() {
            return Err(ApiError::NotFound);
        }
    }

    let catalog_id: String = catalog_row.get(0);
    let catalog_code: String = catalog_row.get(1);
    let catalog_name: String = catalog_row.get(2);
    let default_price: f64 = catalog_row.get(3);
    let comp_rule_id: Option<String> = catalog_row.get(4);
    let comp_rule_code: Option<String> = catalog_row.get(5);
    let comp_rule_name: Option<String> = catalog_row.get(6);
    let comp_rule_version: Option<String> = catalog_row.get(7);

    lock_resources_ordered(&tx, &[("patient_treatment_services", &patient.id)]).await?;

    let existing_count: i64 = tx
        .query_one(
            r#"SELECT COUNT(*)::bigint
               FROM "TreatmentService"
               WHERE "patientId" = $1
                 AND "serviceCatalogItemId" = $2"#,
            &[&patient.id, &catalog_id],
        )
        .await?
        .get(0);

    let now_p = to_utc_primitive(OffsetDateTime::now_utc());
    let patient_code = patient_code_from_id(&patient.id);
    let price_str = decimal_text(default_price);
    let mut service_ids = Vec::with_capacity(targets.len());
    let mut service_codes = Vec::with_capacity(targets.len());

    for (index, target) in targets.iter().enumerate() {
        let sequence = existing_count + i64::try_from(index).unwrap_or(0) + 1;
        let service_code = format!("{patient_code}-{catalog_code}{sequence:02}");
        let service_id = generate_id("tsvc_")?;
        let teeth = target_to_teeth(target);

        tx.execute(
            r#"INSERT INTO "TreatmentService"
                ("id", "organizationId", "clinicId", "patientId", "treatmentPlanId",
                 "serviceCatalogItemId", "compensationRuleId", "compensationRuleCode",
                 "compensationRuleName", "compensationRuleVersion", "createdById",
                 "serviceCode", "serviceName", "targetSummary", "teeth", "status",
                 "finalPrice", "currentProgressPercent", "createdAt", "updatedAt")
               VALUES (
                 $1, $2, $3, $4, $5,
                 $6, $7, $8,
                 $9, $10, $11,
                 $12, $13, $14, $15, 'PLANNED'::"TreatmentServiceStatus",
                 $16::text::numeric, 0, $17, $17
               )"#,
            &[
                &service_id,
                &auth.session.organization_id,
                &patient.clinic_id,
                &patient.id,
                &treatment_plan_id,
                &catalog_id,
                &comp_rule_id,
                &comp_rule_code,
                &comp_rule_name,
                &comp_rule_version,
                &auth.session.user_id,
                &service_code,
                &catalog_name,
                &diagnosis,
                &teeth,
                &price_str,
                &now_p,
            ],
        )
        .await?;

        service_ids.push(service_id);
        service_codes.push(service_code);
    }

    let empty_teeth: Vec<String> = Vec::new();
    let empty_selected = json!({ "selectedTargets": [] });
    tx.execute(
        r#"UPDATE "PatientJourneyState"
           SET "odontogramTeeth" = $1,
               "odontogramSnapshot" = $2,
               "updatedById" = $3,
               "updatedAt" = $4
           WHERE "patientId" = $5
             AND "organizationId" = $6"#,
        &[
            &empty_teeth,
            &empty_selected,
            &actor_id,
            &now_p,
            &patient.id,
            &auth.session.organization_id,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: "journey.treatment_services_created",
            entity_type: "TreatmentService",
            entity_id: Some(&patient.id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "serviceCatalogItemId": catalog_id,
                "targets": targets,
                "diagnosis": diagnosis,
                "serviceIds": service_ids,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(CreateTreatmentServicesResponse {
            ok: true,
            patient_id: patient.id,
            service_ids,
            service_codes,
        }),
    ))
}

/// POST /api/v1/journey/treatment-services/discount
pub async fn update_journey_treatment_service_discount(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateTreatmentServiceDiscountRequest>,
) -> ApiResult<Json<UpdateTreatmentServiceDiscountResponse>> {
    auth.require_view(ViewKey::Journey)?;
    auth.require_action(ActionKey::TreatmentPlanCreate)?;

    let service_id = payload.treatment_service_id.trim().to_owned();
    if service_id.is_empty() || !payload.discount.is_finite() || payload.discount < 0.0 {
        return Err(ApiError::BadRequest(
            "Valid treatmentServiceId and non-negative discount are required.",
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
                ts."id",
                ts."patientId",
                ts."finalPrice"::double precision,
                sc."defaultPrice"::double precision
               FROM "TreatmentService" ts
               LEFT JOIN "ServiceCatalogItem" sc ON sc."id" = ts."serviceCatalogItemId"
               WHERE ts."id" = $1
                 AND ts."organizationId" = $2
                 AND ts."clinicId" = ANY($3)
               FOR UPDATE OF ts"#,
            &[
                &service_id,
                &auth.session.organization_id,
                &auth.accessible_clinic_ids,
            ],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_service_id: String = service_row.get(0);
    let patient_id: String = service_row.get(1);
    let current_final_price: f64 = service_row.get(2);
    let catalog_default_price: Option<f64> = service_row.get(3);

    let active_invoice_total: f64 = tx
        .query_one(
            r#"SELECT COALESCE(SUM(ii."amount"), 0)::double precision
               FROM "InvoiceItem" ii
               JOIN "Invoice" inv ON inv."id" = ii."invoiceId"
               WHERE ii."treatmentServiceId" = $1
                 AND inv."status" <> 'VOID'::"InvoiceStatus""#,
            &[&found_service_id],
        )
        .await?
        .get(0);

    let receipt_alloc_count: i64 = tx
        .query_one(
            r#"SELECT COUNT(*)::bigint
               FROM "ReceiptAllocation"
               WHERE "treatmentServiceId" = $1"#,
            &[&found_service_id],
        )
        .await?
        .get(0);

    if active_invoice_total > 0.0 || receipt_alloc_count > 0 {
        return Err(ApiError::Conflict(
            "Treatment service price is locked by existing invoices or receipts.",
        ));
    }

    let list_price = catalog_default_price.unwrap_or(current_final_price);
    let applied_discount = payload.discount.min(list_price).max(0.0);
    let final_price = (list_price - applied_discount).max(0.0);
    let final_price_str = decimal_text(final_price);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    tx.execute(
        r#"UPDATE "TreatmentService"
           SET "finalPrice" = $1::text::numeric, "updatedAt" = $2
           WHERE "id" = $3 AND "organizationId" = $4"#,
        &[
            &final_price_str,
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
            action: "journey.treatment_service_discount_updated",
            entity_type: "TreatmentService",
            entity_id: Some(&found_service_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "patientId": patient_id,
                "listPrice": list_price,
                "discount": applied_discount,
                "finalPrice": final_price,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(UpdateTreatmentServiceDiscountResponse {
        ok: true,
        treatment_service_id: found_service_id,
        patient_id,
        list_price,
        discount: applied_discount,
        final_price,
    }))
}

/// POST /api/v1/journey/treatment-services/delete
///
/// Enforces `ActionKey::TreatmentServiceDelete` (OWNER only) and blocks deletion
/// whenever any clinical or financial history exists on the service.
pub async fn delete_journey_treatment_service(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<DeleteTreatmentServiceRequest>,
) -> ApiResult<Json<DeleteTreatmentServiceResponse>> {
    auth.require_view(ViewKey::Journey)?;
    auth.require_action(ActionKey::TreatmentServiceDelete)?;

    let service_id = payload.treatment_service_id.trim().to_owned();
    if service_id.is_empty() {
        return Err(ApiError::BadRequest("treatmentServiceId is required."));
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
                "patientId",
                "serviceCode",
                "serviceName",
                "status"::text,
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
    let patient_id: String = service_row.get(1);
    let service_code: String = service_row.get(2);
    let service_name: String = service_row.get(3);
    let status: String = service_row.get(4);
    let progress_pct: f64 = service_row.get(5);

    let history_row = tx
        .query_one(
            r#"SELECT
                EXISTS(SELECT 1 FROM "InvoiceItem" WHERE "treatmentServiceId" = $1),
                EXISTS(SELECT 1 FROM "ReceiptAllocation" WHERE "treatmentServiceId" = $1),
                EXISTS(SELECT 1 FROM "TreatmentServiceProgressEvent" WHERE "treatmentServiceId" = $1),
                EXISTS(SELECT 1 FROM "CompensationAccrual" WHERE "treatmentServiceId" = $1)"#,
            &[&found_service_id],
        )
        .await?;

    let has_invoice_items: bool = history_row.get(0);
    let has_receipt_allocs: bool = history_row.get(1);
    let has_progress_events: bool = history_row.get(2);
    let has_accruals: bool = history_row.get(3);

    let has_history = status != "PLANNED"
        || progress_pct > 0.0
        || has_invoice_items
        || has_receipt_allocs
        || has_progress_events
        || has_accruals;

    if has_history {
        return Err(ApiError::Conflict(
            "Treatment service cannot be deleted because it has clinical or financial history.",
        ));
    }

    tx.execute(
        r#"DELETE FROM "TreatmentService"
           WHERE "id" = $1 AND "organizationId" = $2"#,
        &[&found_service_id, &auth.session.organization_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: &auth.session.organization_id,
            actor_id,
            action: "journey.treatment_service_deleted",
            entity_type: "TreatmentService",
            entity_id: Some(&found_service_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "patientId": patient_id,
                "serviceCode": service_code,
                "serviceName": service_name,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(DeleteTreatmentServiceResponse {
        ok: true,
        treatment_service_id: found_service_id,
        patient_id,
    }))
}

fn target_to_teeth(target: &str) -> Vec<String> {
    let bytes = target.as_bytes();
    let mut matches: Vec<String> = Vec::new();
    let mut i = 0;
    while i + 2 < bytes.len() {
        if bytes[i] == b'R' && bytes[i + 1].is_ascii_digit() && bytes[i + 2].is_ascii_digit() {
            if let Ok(token) = std::str::from_utf8(&bytes[i..i + 3]) {
                matches.push(token.to_owned());
            }
            i += 3;
        } else {
            i += 1;
        }
    }
    if matches.is_empty() {
        vec![target.to_owned()]
    } else {
        matches
    }
}

pub(crate) fn patient_code_from_id(patient_id: &str) -> String {
    let digits: String = patient_id
        .chars()
        .filter(|ch| ch.is_ascii_digit())
        .collect();
    let seq: u64 = if !digits.is_empty() {
        let start = digits.len().saturating_sub(6);
        digits[start..].parse::<u64>().unwrap_or(0)
    } else {
        stable_number_from_text(patient_id, 999_999)
    };
    format!("PT{seq:06}")
}

fn stable_number_from_text(value: &str, max: u64) -> u64 {
    let mut hash: u64 = 0;
    for unit in value.encode_utf16() {
        hash = (hash * 31 + u64::from(unit)) % max;
    }
    hash + 1
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn target_to_teeth_and_patient_code_match_ts() {
        assert_eq!(target_to_teeth("R16 R17 sâu mặt nhai"), vec!["R16", "R17"]);
        assert_eq!(target_to_teeth("Toàn hàm"), vec!["Toàn hàm"]);
        assert_eq!(patient_code_from_id("patient-42"), "PT000042");
    }
}
