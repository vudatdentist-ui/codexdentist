use crate::AppState;
use crate::dates::{iso_utc, vietnam_date_key, vietnam_datetime_english};
use crate::error::{ApiError, ApiResult};
use crate::permissions::{AppRole, MUTABLE_SERVICE_ROLES, ViewKey, has_any_role};
use crate::session::AuthContext;
use axum::Json;
use axum::extract::{Query, State};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use time::{OffsetDateTime, PrimitiveDateTime};

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServicesQuery {
    pub patient_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceCategorySummary {
    pub id: String,
    pub code: String,
    pub name: String,
    pub name_en: Option<String>,
    pub active: bool,
    pub sort_order: i32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceStepSummary {
    pub id: String,
    pub sequence: i32,
    pub name: String,
    pub description: Option<String>,
    pub default_progress: Option<i32>,
    pub expected_minutes: Option<i32>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServicePriceSummary {
    pub id: String,
    pub price: f64,
    pub currency: String,
    pub active: bool,
    pub effective_from: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceMaterialSummary {
    pub id: String,
    pub inventory_item_id: Option<String>,
    pub item_code: Option<String>,
    pub name: String,
    pub quantity: Option<f64>,
    pub unit: Option<String>,
    pub required: bool,
    pub note: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceInventoryItemOption {
    pub id: String,
    pub code: String,
    pub name: String,
    pub unit: String,
    pub on_hand_quantity: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceCompensationPolicySummary {
    pub id: String,
    pub code: String,
    pub name: String,
    pub version: String,
    pub active: bool,
    pub doctor_pool_percent: f64,
    pub assistant_pool_percent: f64,
    pub consultant_share_percent: f64,
    pub operator_share_percent: f64,
    pub clinical_support_share_percent: f64,
    pub assistant_primary_share_percent: f64,
    pub assistant_secondary_share_percent: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceCatalogSummary {
    pub id: String,
    pub code: String,
    pub category_code: String,
    pub category_name: String,
    pub name: String,
    pub name_en: Option<String>,
    pub status: String,
    pub default_price: f64,
    pub default_duration_minutes: Option<i32>,
    pub target_mode: String,
    pub default_compensation_rule_id: Option<String>,
    pub default_compensation_rule_name: Option<String>,
    pub steps: Vec<ServiceStepSummary>,
    pub prices: Vec<ServicePriceSummary>,
    pub materials: Vec<ServiceMaterialSummary>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TreatmentServiceProgressEventSummary {
    pub id: String,
    pub from_progress_percent: f64,
    pub to_progress_percent: f64,
    pub progress_delta_percent: f64,
    pub consultant_name: Option<String>,
    pub performed_by_name: String,
    pub clinical_support_name: Option<String>,
    pub assistant_primary_name: Option<String>,
    pub assistant_secondary_name: Option<String>,
    pub note: Option<String>,
    pub occurred_at: String,
    pub occurred_at_iso: String,
    pub total_compensation_amount: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TreatmentServiceSummary {
    pub id: String,
    pub clinic_id: String,
    pub patient_id: String,
    pub service_catalog_item_id: Option<String>,
    pub service_code: String,
    pub catalog_code: String,
    pub service_name: String,
    pub target_summary: Option<String>,
    pub teeth: Vec<String>,
    pub status: String,
    pub list_price: f64,
    pub final_price: f64,
    pub current_progress_percent: f64,
    pub current_step_sequence: Option<i32>,
    pub collected_amount: f64,
    pub credit_allocated_amount: f64,
    pub invoiced_amount: f64,
    pub invoice_nos: Vec<String>,
    pub compensation_rule_id: Option<String>,
    pub compensation_rule_code: Option<String>,
    pub compensation_rule_name: Option<String>,
    pub compensation_rule_version: Option<String>,
    pub created_by_id: String,
    pub created_by_name: String,
    pub created_at: String,
    pub steps: Vec<ServiceStepSummary>,
    pub progress_events: Vec<TreatmentServiceProgressEventSummary>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServicesWorkspace {
    pub source: &'static str,
    pub can_mutate: bool,
    pub can_delete: bool,
    pub message: Option<String>,
    pub categories: Vec<ServiceCategorySummary>,
    pub policies: Vec<ServiceCompensationPolicySummary>,
    pub inventory_items: Vec<ServiceInventoryItemOption>,
    pub services: Vec<ServiceCatalogSummary>,
    pub treatment_services: Vec<TreatmentServiceSummary>,
}

#[derive(Clone)]
struct RawServiceStep {
    id: String,
    sequence: i32,
    name: String,
    description: Option<String>,
    default_progress: Option<i32>,
    expected_minutes: Option<i32>,
}

struct PoolRow {
    id: String,
    pool: String,
    percent_of_service: f64,
}

struct RawCatalogRow {
    id: String,
    code: String,
    category_code: Option<String>,
    category_name: Option<String>,
    name: String,
    name_en: Option<String>,
    status: String,
    default_price: f64,
    default_duration_minutes: Option<i32>,
    target_mode: String,
    default_compensation_rule_id: Option<String>,
    default_compensation_rule_name: Option<String>,
}

struct RawTreatmentServiceRow {
    id: String,
    clinic_id: String,
    patient_id: String,
    service_catalog_item_id: Option<String>,
    service_code: String,
    catalog_code: Option<String>,
    service_name: String,
    target_summary: Option<String>,
    teeth: Vec<String>,
    status: String,
    catalog_default_price: Option<f64>,
    final_price: f64,
    current_progress_percent: f64,
    current_step_sequence: Option<i32>,
    compensation_rule_id: Option<String>,
    compensation_rule_code: Option<String>,
    compensation_rule_name: Option<String>,
    compensation_rule_version: Option<String>,
    created_by_id: String,
    created_by_name: String,
    created_at: OffsetDateTime,
}

#[derive(Default)]
struct ReceiptAllocationTotals {
    collected_amount: f64,
    credit_allocated_amount: f64,
}

#[derive(Default)]
struct InvoiceItemTotals {
    invoiced_amount: f64,
    invoice_nos: Vec<String>,
}

pub async fn services_workspace(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<ServicesQuery>,
) -> Result<Json<ServicesWorkspace>, ApiError> {
    let has_access = auth.can_access_view(ViewKey::Services)
        || auth.can_access_view(ViewKey::Journey)
        || auth.can_access_view(ViewKey::Clinical)
        || auth.can_access_view(ViewKey::Treatment)
        || auth.can_access_view(ViewKey::Billing);
    if !has_access {
        return Err(ApiError::Forbidden);
    }

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let patient_id = query.patient_id.filter(|value| !value.is_empty());

    let db = state.pool.get().await?;
    let scope = Scope {
        db: &db,
        org_id,
        clinic_ids,
        patient_id: patient_id.as_deref(),
    };
    let categories = load_categories(&scope).await?;
    let policies = load_policies(&scope).await?;
    let inventory_items = load_inventory_items(&scope).await?;
    let raw_catalog_items = load_catalog(&scope).await?;
    let raw_treatment_services = load_treatment_services(&scope).await?;

    let catalog_ids: Vec<String> = raw_catalog_items
        .iter()
        .map(|item| item.id.clone())
        .collect();
    let mut step_service_id_set: HashSet<String> = catalog_ids.iter().cloned().collect();
    for ts in &raw_treatment_services {
        if let Some(ref sci_id) = ts.service_catalog_item_id {
            step_service_id_set.insert(sci_id.clone());
        }
    }
    let step_service_ids: Vec<String> = step_service_id_set.into_iter().collect();
    let steps_by_service = load_steps(&scope, &step_service_ids).await?;
    let mut prices_by_service = load_prices(&scope, &catalog_ids).await?;
    let mut materials_by_service = load_materials(&scope, &catalog_ids).await?;

    let ts_ids: Vec<String> = raw_treatment_services
        .iter()
        .map(|ts| ts.id.clone())
        .collect();
    let mut events_by_ts = load_progress_events(&scope, &ts_ids).await?;
    let mut receipts_by_ts = load_collected(&scope, &ts_ids).await?;
    let mut invoices_by_ts = load_invoiced(&scope, &ts_ids).await?;

    let services: Vec<ServiceCatalogSummary> = raw_catalog_items
        .into_iter()
        .map(|item| {
            let steps = steps_by_service
                .get(&item.id)
                .map_or_else(Vec::new, |raw| sort_service_steps(raw.as_slice()));
            let prices = prices_by_service.remove(&item.id).unwrap_or_default();
            let materials = materials_by_service.remove(&item.id).unwrap_or_default();

            ServiceCatalogSummary {
                id: item.id,
                code: item.code,
                category_code: item
                    .category_code
                    .unwrap_or_else(|| "diagnostics".to_owned()),
                category_name: item
                    .category_name
                    .unwrap_or_else(|| "Chưa phân nhóm".to_owned()),
                name: item.name,
                name_en: item.name_en,
                status: item.status,
                default_price: item.default_price,
                default_duration_minutes: item.default_duration_minutes,
                target_mode: item.target_mode,
                default_compensation_rule_id: item.default_compensation_rule_id,
                default_compensation_rule_name: item.default_compensation_rule_name,
                steps,
                prices,
                materials,
            }
        })
        .collect();

    let treatment_services: Vec<TreatmentServiceSummary> = raw_treatment_services
        .into_iter()
        .map(|ts| {
            let steps = ts
                .service_catalog_item_id
                .as_ref()
                .and_then(|sci_id| steps_by_service.get(sci_id))
                .map_or_else(Vec::new, |raw| sort_service_steps(raw.as_slice()));
            let progress_events = events_by_ts.remove(&ts.id).unwrap_or_default();
            let receipt_totals = receipts_by_ts.remove(&ts.id).unwrap_or_default();
            let invoice_totals = invoices_by_ts.remove(&ts.id).unwrap_or_default();
            let catalog_code = ts.catalog_code.unwrap_or_else(|| ts.service_code.clone());
            let list_price = ts.catalog_default_price.unwrap_or(ts.final_price);

            TreatmentServiceSummary {
                id: ts.id,
                clinic_id: ts.clinic_id,
                patient_id: ts.patient_id,
                service_catalog_item_id: ts.service_catalog_item_id,
                service_code: ts.service_code,
                catalog_code,
                service_name: ts.service_name,
                target_summary: ts.target_summary,
                teeth: ts.teeth,
                status: ts.status,
                list_price,
                final_price: ts.final_price,
                current_progress_percent: ts.current_progress_percent,
                current_step_sequence: ts.current_step_sequence,
                collected_amount: receipt_totals.collected_amount,
                credit_allocated_amount: receipt_totals.credit_allocated_amount,
                invoiced_amount: invoice_totals.invoiced_amount,
                invoice_nos: invoice_totals.invoice_nos,
                compensation_rule_id: ts.compensation_rule_id,
                compensation_rule_code: ts.compensation_rule_code,
                compensation_rule_name: ts.compensation_rule_name,
                compensation_rule_version: ts.compensation_rule_version,
                created_by_id: ts.created_by_id,
                created_by_name: ts.created_by_name,
                created_at: vietnam_date_key(ts.created_at),
                steps,
                progress_events,
            }
        })
        .collect();

    let role_ctx = auth.session.role_context();
    let can_mutate = has_any_role(role_ctx, MUTABLE_SERVICE_ROLES);
    let can_delete = has_any_role(role_ctx, &[AppRole::Owner]);
    let message = if services.is_empty() {
        Some("Chưa có dữ liệu trong phạm vi hiện tại.".to_owned())
    } else {
        None
    };

    Ok(Json(ServicesWorkspace {
        source: "database",
        can_mutate,
        can_delete,
        message,
        categories,
        policies,
        inventory_items,
        services,
        treatment_services,
    }))
}

/// Which records the screen shows.
struct Scope<'a> {
    db: &'a deadpool_postgres::Client,
    org_id: &'a String,
    clinic_ids: &'a Vec<String>,
    patient_id: Option<&'a str>,
}

async fn load_categories(scope: &Scope<'_>) -> ApiResult<Vec<ServiceCategorySummary>> {
    let Scope { db, org_id, .. } = *scope;
    let category_rows = db
        .query(
            r#"SELECT "id", "code", "name", "nameEn", "active", "sortOrder"
               FROM "ServiceCategory"
               WHERE "organizationId" = $1
               ORDER BY "sortOrder" ASC, "name" ASC"#,
            &[org_id],
        )
        .await?;

    Ok(category_rows
        .into_iter()
        .map(|row| ServiceCategorySummary {
            id: row.get(0),
            code: row.get(1),
            name: row.get(2),
            name_en: row.get(3),
            active: row.get(4),
            sort_order: row.get(5),
        })
        .collect())
}

async fn load_policies(scope: &Scope<'_>) -> ApiResult<Vec<ServiceCompensationPolicySummary>> {
    let Scope { db, org_id, .. } = *scope;
    let rule_rows = db
        .query(
            r#"SELECT "id", "code", "name", "version", "active"
               FROM "ServiceCompensationRule"
               WHERE "organizationId" = $1
                 AND "serviceId" IS NULL
                 AND "active" = true
               ORDER BY "code" ASC"#,
            &[org_id],
        )
        .await?;

    let rule_ids: Vec<String> = rule_rows.iter().map(|row| row.get(0)).collect();
    let mut pools_by_rule: HashMap<String, Vec<PoolRow>> = HashMap::new();
    let mut shares_by_pool: HashMap<String, HashMap<String, f64>> = HashMap::new();

    if !rule_ids.is_empty() {
        let pool_rows = db
            .query(
                r#"SELECT "id", "ruleId", "pool"::text, "percentOfService"::double precision
                   FROM "ServiceCompensationPoolRule"
                   WHERE "ruleId" = ANY($1)"#,
                &[&rule_ids],
            )
            .await?;

        let mut pool_ids: Vec<String> = Vec::with_capacity(pool_rows.len());
        for row in pool_rows {
            let pool_id: String = row.get(0);
            let rule_id: String = row.get(1);
            pool_ids.push(pool_id.clone());
            let pools = pools_by_rule.entry(rule_id).or_default();
            pools.push(PoolRow {
                id: pool_id,
                pool: row.get(2),
                percent_of_service: row.get(3),
            });
        }

        if !pool_ids.is_empty() {
            let share_rows = db
                .query(
                    r#"SELECT "poolRuleId", "role"::text, "sharePercent"::double precision
                       FROM "ServiceCompensationShare"
                       WHERE "poolRuleId" = ANY($1)"#,
                    &[&pool_ids],
                )
                .await?;

            for row in share_rows {
                let pool_rule_id: String = row.get(0);
                let role: String = row.get(1);
                let share_percent: f64 = row.get(2);
                shares_by_pool
                    .entry(pool_rule_id)
                    .or_default()
                    .insert(role, share_percent);
            }
        }
    }

    Ok(rule_rows
        .into_iter()
        .map(|row| {
            let id: String = row.get(0);
            let pools = pools_by_rule.get(&id);
            let doctor_pool = pools.and_then(|list| list.iter().find(|p| p.pool == "DOCTOR"));
            let assistant_pool = pools.and_then(|list| list.iter().find(|p| p.pool == "ASSISTANT"));

            ServiceCompensationPolicySummary {
                id,
                code: row.get(1),
                name: row.get(2),
                version: row.get(3),
                active: row.get(4),
                doctor_pool_percent: doctor_pool.map_or(0.0, |p| p.percent_of_service),
                assistant_pool_percent: assistant_pool.map_or(0.0, |p| p.percent_of_service),
                consultant_share_percent: lookup_share_percent(
                    doctor_pool,
                    &shares_by_pool,
                    "CONSULTANT",
                ),
                operator_share_percent: lookup_share_percent(
                    doctor_pool,
                    &shares_by_pool,
                    "OPERATOR",
                ),
                clinical_support_share_percent: lookup_share_percent(
                    doctor_pool,
                    &shares_by_pool,
                    "CLINICAL_SUPPORT",
                ),
                assistant_primary_share_percent: lookup_share_percent(
                    assistant_pool,
                    &shares_by_pool,
                    "ASSISTANT_PRIMARY",
                ),
                assistant_secondary_share_percent: lookup_share_percent(
                    assistant_pool,
                    &shares_by_pool,
                    "ASSISTANT_SECONDARY",
                ),
            }
        })
        .collect())
}

async fn load_inventory_items(scope: &Scope<'_>) -> ApiResult<Vec<ServiceInventoryItemOption>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        ..
    } = *scope;
    let inventory_rows = db
        .query(
            r#"SELECT "id", "code", "name", "unit", "onHandQuantity"::double precision
               FROM "InventoryItem"
               WHERE "organizationId" = $1
                 AND "active" = true
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($2))
               ORDER BY "code" ASC
               LIMIT 200"#,
            &[org_id, clinic_ids],
        )
        .await?;

    Ok(inventory_rows
        .into_iter()
        .map(|row| ServiceInventoryItemOption {
            id: row.get(0),
            code: row.get(1),
            name: row.get(2),
            unit: row.get(3),
            on_hand_quantity: row.get(4),
        })
        .collect())
}

async fn load_catalog(scope: &Scope<'_>) -> ApiResult<Vec<RawCatalogRow>> {
    let Scope { db, org_id, .. } = *scope;
    let catalog_rows = db
        .query(
            r#"SELECT
                s."id",
                s."code",
                sc."code",
                sc."name",
                s."name",
                s."nameEn",
                s."status"::text,
                s."defaultPrice"::double precision,
                s."defaultDurationMinutes",
                s."targetMode",
                s."defaultCompensationRuleId",
                cr."name"
               FROM "ServiceCatalogItem" s
               LEFT JOIN "ServiceCategory" sc ON sc."id" = s."categoryId"
               LEFT JOIN "ServiceCompensationRule" cr ON cr."id" = s."defaultCompensationRuleId"
               WHERE s."organizationId" = $1
               ORDER BY sc."sortOrder" ASC NULLS LAST, s."code" ASC"#,
            &[org_id],
        )
        .await?;

    Ok(catalog_rows
        .into_iter()
        .map(|row| RawCatalogRow {
            id: row.get(0),
            code: row.get(1),
            category_code: row.get(2),
            category_name: row.get(3),
            name: row.get(4),
            name_en: row.get(5),
            status: row.get(6),
            default_price: row.get(7),
            default_duration_minutes: row.get(8),
            target_mode: row.get(9),
            default_compensation_rule_id: row.get(10),
            default_compensation_rule_name: row.get(11),
        })
        .collect())
}

async fn load_treatment_services(scope: &Scope<'_>) -> ApiResult<Vec<RawTreatmentServiceRow>> {
    let Scope {
        db,
        org_id,
        clinic_ids,
        patient_id,
    } = *scope;
    let ts_rows = db
        .query(
            r#"SELECT
                ts."id",
                ts."clinicId",
                ts."patientId",
                ts."serviceCatalogItemId",
                ts."serviceCode",
                sci."code",
                ts."serviceName",
                ts."targetSummary",
                COALESCE(ts."teeth", ARRAY[]::text[]),
                ts."status"::text,
                sci."defaultPrice"::double precision,
                ts."finalPrice"::double precision,
                ts."currentProgressPercent"::double precision,
                ts."currentStepSequence",
                ts."compensationRuleId",
                ts."compensationRuleCode",
                ts."compensationRuleName",
                ts."compensationRuleVersion",
                ts."createdById",
                u."fullName",
                ts."createdAt"
               FROM "TreatmentService" ts
               JOIN "User" u ON u."id" = ts."createdById"
               LEFT JOIN "ServiceCatalogItem" sci ON sci."id" = ts."serviceCatalogItemId"
               WHERE ts."organizationId" = $1
                 AND ts."clinicId" = ANY($2)
                 AND ($3::text IS NULL OR ts."patientId" = $3)
               ORDER BY ts."createdAt" ASC, ts."id" ASC
               LIMIT 300"#,
            &[org_id, clinic_ids, &patient_id],
        )
        .await?;

    Ok(ts_rows
        .into_iter()
        .map(|row| RawTreatmentServiceRow {
            id: row.get(0),
            clinic_id: row.get(1),
            patient_id: row.get(2),
            service_catalog_item_id: row.get(3),
            service_code: row.get(4),
            catalog_code: row.get(5),
            service_name: row.get(6),
            target_summary: row.get(7),
            teeth: row.get(8),
            status: row.get(9),
            catalog_default_price: row.get(10),
            final_price: row.get(11),
            current_progress_percent: row.get(12),
            current_step_sequence: row.get(13),
            compensation_rule_id: row.get(14),
            compensation_rule_code: row.get(15),
            compensation_rule_name: row.get(16),
            compensation_rule_version: row.get(17),
            created_by_id: row.get(18),
            created_by_name: row.get(19),
            created_at: row.get::<_, PrimitiveDateTime>(20).assume_utc(),
        })
        .collect())
}

async fn load_steps(
    scope: &Scope<'_>,
    step_service_ids: &[String],
) -> ApiResult<HashMap<String, Vec<RawServiceStep>>> {
    let db = scope.db;
    let mut steps_by_service: HashMap<String, Vec<RawServiceStep>> = HashMap::new();
    if step_service_ids.is_empty() {
        return Ok(steps_by_service);
    }
    let step_rows = db
        .query(
            r#"SELECT
                "id",
                "serviceId",
                "sequence",
                "name",
                "description",
                "defaultProgress",
                "expectedMinutes"
               FROM "ServiceStep"
               WHERE "serviceId" = ANY($1)
               ORDER BY "sequence" ASC"#,
            &[&step_service_ids],
        )
        .await?;

    for row in step_rows {
        let service_id: String = row.get(1);
        let steps = steps_by_service.entry(service_id).or_default();
        steps.push(RawServiceStep {
            id: row.get(0),
            sequence: row.get(2),
            name: row.get(3),
            description: row.get(4),
            default_progress: row.get(5),
            expected_minutes: row.get(6),
        });
    }

    Ok(steps_by_service)
}

async fn load_prices(
    scope: &Scope<'_>,
    catalog_ids: &[String],
) -> ApiResult<HashMap<String, Vec<ServicePriceSummary>>> {
    let db = scope.db;
    let mut prices_by_service: HashMap<String, Vec<ServicePriceSummary>> = HashMap::new();
    if catalog_ids.is_empty() {
        return Ok(prices_by_service);
    }
    let price_rows = db
        .query(
            r#"SELECT
                "id",
                "serviceId",
                "price"::double precision,
                "currency",
                "active",
                "effectiveFrom"
               FROM (
                   SELECT
                       "id",
                       "serviceId",
                       "price",
                       "currency",
                       "active",
                       "effectiveFrom",
                       ROW_NUMBER() OVER (
                           PARTITION BY "serviceId"
                           ORDER BY "effectiveFrom" DESC
                       ) AS rn
                   FROM "ServicePrice"
                   WHERE "serviceId" = ANY($1)
                     AND "active" = true
               ) ranked
               WHERE rn <= 3
               ORDER BY "serviceId", rn ASC"#,
            &[&catalog_ids],
        )
        .await?;

    for row in price_rows {
        let service_id: String = row.get(1);
        let effective_from = row.get::<_, PrimitiveDateTime>(5).assume_utc();
        let prices = prices_by_service.entry(service_id).or_default();
        prices.push(ServicePriceSummary {
            id: row.get(0),
            price: row.get(2),
            currency: row.get(3),
            active: row.get(4),
            effective_from: vietnam_date_key(effective_from),
        });
    }

    Ok(prices_by_service)
}

async fn load_materials(
    scope: &Scope<'_>,
    catalog_ids: &[String],
) -> ApiResult<HashMap<String, Vec<ServiceMaterialSummary>>> {
    let db = scope.db;
    let mut materials_by_service: HashMap<String, Vec<ServiceMaterialSummary>> = HashMap::new();
    if catalog_ids.is_empty() {
        return Ok(materials_by_service);
    }

    let material_rows = db
        .query(
            r#"SELECT
                m."id",
                m."serviceId",
                m."inventoryItemId",
                m."itemCode",
                m."name",
                m."quantity"::double precision,
                m."unit",
                m."required",
                m."note",
                inv."code",
                inv."name",
                inv."unit"
               FROM "ServiceMaterial" m
               LEFT JOIN "InventoryItem" inv ON inv."id" = m."inventoryItemId"
               WHERE m."serviceId" = ANY($1)
               ORDER BY m."createdAt" ASC"#,
            &[&catalog_ids],
        )
        .await?;

    for row in material_rows {
        let service_id: String = row.get(1);
        let mat_item_code: Option<String> = row.get(3);
        let mat_name: String = row.get(4);
        let mat_unit: Option<String> = row.get(6);
        let inv_code: Option<String> = row.get(9);
        let inv_name: Option<String> = row.get(10);
        let inv_unit: Option<String> = row.get(11);

        let resolved_name = if !mat_name.is_empty() {
            mat_name
        } else if let Some(inv_n) = inv_name.filter(|s| !s.is_empty()) {
            inv_n
        } else {
            "Material".to_owned()
        };

        let materials = materials_by_service.entry(service_id).or_default();
        materials.push(ServiceMaterialSummary {
            id: row.get(0),
            inventory_item_id: row.get(2),
            item_code: mat_item_code.or(inv_code),
            name: resolved_name,
            quantity: row.get(5),
            unit: mat_unit.or(inv_unit),
            required: row.get(7),
            note: row.get(8),
        });
    }

    Ok(materials_by_service)
}

async fn load_progress_events(
    scope: &Scope<'_>,
    ts_ids: &[String],
) -> ApiResult<HashMap<String, Vec<TreatmentServiceProgressEventSummary>>> {
    let db = scope.db;
    let mut events_by_ts: HashMap<String, Vec<TreatmentServiceProgressEventSummary>> =
        HashMap::new();
    if ts_ids.is_empty() {
        return Ok(events_by_ts);
    }
    let event_rows = db
        .query(
            r#"SELECT
                pe."id",
                pe."treatmentServiceId",
                pe."fromProgressPercent"::double precision,
                pe."toProgressPercent"::double precision,
                pe."progressDeltaPercent"::double precision,
                uc."fullName",
                up."fullName",
                ucs."fullName",
                uap."fullName",
                uas."fullName",
                pe."note",
                pe."occurredAt",
                ca."totalAmount"::double precision
               FROM (
                   SELECT
                       "id",
                       "treatmentServiceId",
                       "fromProgressPercent",
                       "toProgressPercent",
                       "progressDeltaPercent",
                       "consultantId",
                       "performedById",
                       "clinicalSupportId",
                       "assistantPrimaryId",
                       "assistantSecondaryId",
                       "note",
                       "occurredAt",
                       ROW_NUMBER() OVER (
                           PARTITION BY "treatmentServiceId"
                           ORDER BY "occurredAt" DESC
                       ) AS rn
                   FROM "TreatmentServiceProgressEvent"
                   WHERE "treatmentServiceId" = ANY($1)
               ) pe
               JOIN "User" up ON up."id" = pe."performedById"
               LEFT JOIN "User" uc ON uc."id" = pe."consultantId"
               LEFT JOIN "User" ucs ON ucs."id" = pe."clinicalSupportId"
               LEFT JOIN "User" uap ON uap."id" = pe."assistantPrimaryId"
               LEFT JOIN "User" uas ON uas."id" = pe."assistantSecondaryId"
               LEFT JOIN "CompensationAccrual" ca ON ca."progressEventId" = pe."id"
               WHERE pe.rn <= 6
               ORDER BY pe."treatmentServiceId", pe.rn ASC"#,
            &[&ts_ids],
        )
        .await?;

    for row in event_rows {
        let ts_id: String = row.get(1);
        let occurred_at = row.get::<_, PrimitiveDateTime>(11).assume_utc();
        let total_comp: Option<f64> = row.get(12);
        let events = events_by_ts.entry(ts_id).or_default();
        events.push(TreatmentServiceProgressEventSummary {
            id: row.get(0),
            from_progress_percent: row.get(2),
            to_progress_percent: row.get(3),
            progress_delta_percent: row.get(4),
            consultant_name: row.get(5),
            performed_by_name: row.get(6),
            clinical_support_name: row.get(7),
            assistant_primary_name: row.get(8),
            assistant_secondary_name: row.get(9),
            note: row.get(10),
            occurred_at: vietnam_datetime_english(occurred_at),
            occurred_at_iso: iso_utc(occurred_at),
            total_compensation_amount: total_comp.unwrap_or(0.0),
        });
    }

    Ok(events_by_ts)
}

async fn load_collected(
    scope: &Scope<'_>,
    ts_ids: &[String],
) -> ApiResult<HashMap<String, ReceiptAllocationTotals>> {
    let db = scope.db;
    let mut receipts_by_ts: HashMap<String, ReceiptAllocationTotals> = HashMap::new();
    if ts_ids.is_empty() {
        return Ok(receipts_by_ts);
    }

    let alloc_rows = db
        .query(
            r#"SELECT
                ra."treatmentServiceId",
                ra."amount"::double precision,
                r."method"
               FROM "ReceiptAllocation" ra
               JOIN "Receipt" r ON r."id" = ra."receiptId"
               WHERE ra."treatmentServiceId" = ANY($1)"#,
            &[&ts_ids],
        )
        .await?;

    for row in alloc_rows {
        if let Some(ts_id) = row.get::<_, Option<String>>(0) {
            let amount: f64 = row.get(1);
            let method: String = row.get(2);
            let entry = receipts_by_ts.entry(ts_id).or_default();
            if method == "credit_balance" {
                entry.credit_allocated_amount += amount;
            } else {
                entry.collected_amount += amount;
            }
        }
    }

    // Refunds are negative payment ledger rows. Apply their proportional
    // service share so the journey and patient due totals match Billing.
    let refund_rows = db
        .query(
            r#"SELECT ii."treatmentServiceId",
                  SUM((-p."amount") * ii."amount" / NULLIF(i."amount", 0))::double precision
           FROM "InvoiceItem" ii
           JOIN "Invoice" i ON i."id" = ii."invoiceId"
           JOIN "Payment" p ON p."invoiceId" = i."id" AND p."amount" < 0
           WHERE ii."treatmentServiceId" = ANY($1)
           GROUP BY ii."treatmentServiceId""#,
            &[&ts_ids],
        )
        .await?;
    for row in refund_rows {
        let ts_id: String = row.get(0);
        let refund: f64 = row.get(1);
        if let Some(entry) = receipts_by_ts.get_mut(&ts_id) {
            entry.collected_amount = (entry.collected_amount - refund).max(0.0);
        }
    }

    Ok(receipts_by_ts)
}

async fn load_invoiced(
    scope: &Scope<'_>,
    ts_ids: &[String],
) -> ApiResult<HashMap<String, InvoiceItemTotals>> {
    let db = scope.db;
    let mut invoices_by_ts: HashMap<String, InvoiceItemTotals> = HashMap::new();
    if ts_ids.is_empty() {
        return Ok(invoices_by_ts);
    }

    let invoice_item_rows = db
        .query(
            r#"SELECT
                ii."treatmentServiceId",
                ii."amount"::double precision,
                i."invoiceNo",
                i."status"::text
               FROM "InvoiceItem" ii
               JOIN "Invoice" i ON i."id" = ii."invoiceId"
               WHERE ii."treatmentServiceId" = ANY($1)"#,
            &[&ts_ids],
        )
        .await?;

    for row in invoice_item_rows {
        if let Some(ts_id) = row.get::<_, Option<String>>(0) {
            let status: String = row.get(3);
            if status == "VOID" {
                continue;
            }
            let amount: f64 = row.get(1);
            let invoice_no: String = row.get(2);
            let entry = invoices_by_ts.entry(ts_id).or_default();
            entry.invoiced_amount += amount;
            if !entry.invoice_nos.contains(&invoice_no) {
                entry.invoice_nos.push(invoice_no);
            }
        }
    }

    Ok(invoices_by_ts)
}

fn lookup_share_percent(
    pool: Option<&PoolRow>,
    shares_by_pool: &HashMap<String, HashMap<String, f64>>,
    role: &str,
) -> f64 {
    pool.and_then(|p| shares_by_pool.get(&p.id))
        .and_then(|shares| shares.get(role))
        .copied()
        .unwrap_or(0.0)
}

fn sort_service_steps(steps: &[RawServiceStep]) -> Vec<ServiceStepSummary> {
    let mut sorted = steps.to_vec();
    sorted.sort_by_key(|step| (step.default_progress.unwrap_or(i32::MAX), step.sequence));
    sorted
        .into_iter()
        .enumerate()
        .map(|(index, step)| ServiceStepSummary {
            id: step.id,
            sequence: i32::try_from(index + 1).unwrap_or(i32::MAX),
            name: step.name,
            description: step.description,
            default_progress: step.default_progress,
            expected_minutes: step.expected_minutes,
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn sorts_service_steps_by_default_progress_then_sequence_and_reindexes() {
        let raw = vec![
            RawServiceStep {
                id: "s3".to_owned(),
                sequence: 1,
                name: "Unranked".to_owned(),
                description: None,
                default_progress: None,
                expected_minutes: Some(10),
            },
            RawServiceStep {
                id: "s2".to_owned(),
                sequence: 3,
                name: "Second".to_owned(),
                description: None,
                default_progress: Some(50),
                expected_minutes: Some(20),
            },
            RawServiceStep {
                id: "s1".to_owned(),
                sequence: 2,
                name: "First".to_owned(),
                description: None,
                default_progress: Some(20),
                expected_minutes: Some(15),
            },
        ];

        let sorted = sort_service_steps(&raw);
        assert_eq!(sorted.len(), 3);
        assert_eq!(sorted[0].id, "s1");
        assert_eq!(sorted[0].sequence, 1);
        assert_eq!(sorted[1].id, "s2");
        assert_eq!(sorted[1].sequence, 2);
        assert_eq!(sorted[2].id, "s3");
        assert_eq!(sorted[2].sequence, 3);
    }
}
