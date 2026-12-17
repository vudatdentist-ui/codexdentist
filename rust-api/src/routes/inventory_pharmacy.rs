use crate::AppState;
use crate::db::{
    AuditLogEntry, generate_id, lock_resources_ordered, to_utc_primitive, write_audit_log,
};
use crate::error::{ApiError, ApiResult};
use crate::permissions::{AppRole, ViewKey, can_use_all_clinics, has_any_role};
use crate::security::extract_client_ip;
use crate::session::AuthContext;
use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use time::macros::{offset, time};
use time::{Date, Month, OffsetDateTime, PrimitiveDateTime, UtcOffset};
use tokio_postgres::Transaction;
use tokio_postgres::error::SqlState;

const MUTABLE_INVENTORY_ROLES: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::FrontDesk,
];

const MUTABLE_PHARMACY_ROLES: &[AppRole] = &[
    AppRole::Owner,
    AppRole::AreaManager,
    AppRole::ClinicManager,
    AppRole::Dentist,
    AppRole::Hygienist,
];

const PHARMACY_WORKSPACE_VIEWS: &[ViewKey] = &[
    ViewKey::Pharmacy,
    ViewKey::Journey,
    ViewKey::Clinical,
    ViewKey::Treatment,
];

const APPOINTMENT_ACCESS_ROLES: &[AppRole] = &[AppRole::Dentist, AppRole::Hygienist];

const MOVEMENT_TYPES: &[&str] = &[
    "PURCHASE",
    "TRANSFER_IN",
    "TRANSFER_OUT",
    "CONSUMPTION",
    "ADJUSTMENT",
    "WASTE",
    "RETURN",
];

const ASSET_STATUSES: &[&str] = &["ACTIVE", "MAINTENANCE", "RETIRED", "LOST"];

const MAX_CODE_LEN: usize = 64;
const MAX_NAME_LEN: usize = 200;
const MAX_TEXT_LEN: usize = 1000;
const MAX_NOTE_LEN: usize = 2000;
const MAX_DECIMAL_VALUE: f64 = 9_999_999_999.99;

// ============================================================================
// Flexible Input Deserializers
// ============================================================================

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum FlexibleNumber {
    Number(f64),
    String(String),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum FlexibleBool {
    Bool(bool),
    String(String),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum FlexibleStringList {
    List(Vec<String>),
    Text(String),
}

// ============================================================================
// Inventory Workspace Response Types (1:1 parity with src/lib/inventory-types.ts)
// ============================================================================

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryClinicOption {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InventorySupplierSummary {
    pub id: String,
    pub organization_id: String,
    pub code: String,
    pub name: String,
    pub tax_code: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub address: Option<String>,
    pub active: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryItemGroupSummary {
    pub id: String,
    pub code: String,
    pub name: String,
    pub sort_order: i32,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryTagSummary {
    pub id: String,
    pub code: String,
    pub name: String,
    pub color: Option<String>,
    pub sort_order: i32,
    pub active: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryItemSummary {
    pub id: String,
    pub clinic_id: Option<String>,
    pub supplier_id: Option<String>,
    pub group_id: Option<String>,
    pub group_name: Option<String>,
    pub code: String,
    pub sku: Option<String>,
    pub name: String,
    pub category: String,
    pub unit: String,
    pub minimum_stock: f64,
    pub on_hand_quantity: f64,
    pub average_unit_cost: Option<f64>,
    pub lot_tracked: bool,
    pub active: bool,
    pub tags: Vec<InventoryTagSummary>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryMovementSummary {
    pub id: String,
    pub clinic_id: Option<String>,
    pub item_id: String,
    pub item_name: String,
    pub performed_by_name: Option<String>,
    #[serde(rename = "type")]
    pub movement_type: String,
    pub quantity: f64,
    pub unit_cost: Option<f64>,
    pub reference_type: Option<String>,
    pub reference_id: Option<String>,
    pub note: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryLotSummary {
    pub id: String,
    pub clinic_id: Option<String>,
    pub item_id: String,
    pub item_code: String,
    pub item_name: String,
    pub item_unit: String,
    pub lot_no: String,
    pub expires_at: Option<String>,
    pub received_at: String,
    pub quantity_on_hand: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PurchaseOrderLineSummary {
    pub id: String,
    pub item_id: String,
    pub item_code: String,
    pub item_name: String,
    pub quantity: f64,
    pub unit_cost: f64,
    pub received_quantity: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PurchaseOrderSummary {
    pub id: String,
    pub clinic_id: Option<String>,
    pub clinic_name: Option<String>,
    pub supplier_id: String,
    pub supplier_name: String,
    pub po_no: String,
    pub status: String,
    pub ordered_at: Option<String>,
    pub expected_at: Option<String>,
    pub received_at: Option<String>,
    pub total_amount: f64,
    pub lines: Vec<PurchaseOrderLineSummary>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EquipmentAssetSummary {
    pub id: String,
    pub clinic_id: Option<String>,
    pub code: String,
    pub name: String,
    pub category: String,
    pub serial_no: Option<String>,
    pub purchased_at: Option<String>,
    pub purchased_at_iso: Option<String>,
    pub cost: Option<f64>,
    pub warranty_ends_at: Option<String>,
    pub warranty_ends_at_iso: Option<String>,
    pub status: String,
    pub next_maintenance_at: Option<String>,
    pub open_maintenance_count: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaintenanceTaskSummary {
    pub id: String,
    pub clinic_id: Option<String>,
    pub asset_id: String,
    pub asset_name: String,
    pub title: String,
    pub due_at: String,
    pub completed_at: Option<String>,
    pub cost: Option<f64>,
    pub notes: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryWorkspace {
    pub source: &'static str,
    pub can_mutate: bool,
    pub message: Option<String>,
    pub clinics: Vec<InventoryClinicOption>,
    pub suppliers: Vec<InventorySupplierSummary>,
    pub item_groups: Vec<InventoryItemGroupSummary>,
    pub tags: Vec<InventoryTagSummary>,
    pub items: Vec<InventoryItemSummary>,
    pub movements: Vec<InventoryMovementSummary>,
    pub lots: Vec<InventoryLotSummary>,
    pub purchase_orders: Vec<PurchaseOrderSummary>,
    pub equipment_assets: Vec<EquipmentAssetSummary>,
    pub maintenance_tasks: Vec<MaintenanceTaskSummary>,
}

// ============================================================================
// Inventory Action Request & Response Types
// ============================================================================

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateInventorySupplierRequest {
    pub name: String,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub address: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateInventoryItemGroupRequest {
    pub name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateInventoryTagRequest {
    pub name: String,
    pub color: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeactivateInventoryItemGroupRequest {
    pub group_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeactivateInventoryTagRequest {
    pub tag_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeactivateInventorySupplierRequest {
    pub supplier_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateInventoryItemRequest {
    pub name: String,
    pub category: Option<String>,
    pub unit: Option<String>,
    pub minimum_stock: Option<FlexibleNumber>,
    pub on_hand_quantity: Option<FlexibleNumber>,
    pub average_unit_cost: Option<FlexibleNumber>,
    pub clinic_id: Option<String>,
    pub supplier_id: Option<String>,
    pub supplier_name: Option<String>,
    pub group_id: Option<String>,
    #[serde(default)]
    pub tag_ids: Vec<String>,
    pub sku: Option<String>,
    pub lot_tracked: Option<FlexibleBool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInventoryItemRequest {
    pub item_id: String,
    pub name: String,
    pub category: Option<String>,
    pub unit: Option<String>,
    pub minimum_stock: Option<FlexibleNumber>,
    pub average_unit_cost: Option<FlexibleNumber>,
    pub clinic_id: Option<String>,
    pub supplier_id: Option<String>,
    pub supplier_name: Option<String>,
    pub group_id: Option<String>,
    #[serde(default)]
    pub tag_ids: Vec<String>,
    pub lot_tracked: Option<FlexibleBool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateEquipmentAssetRequest {
    pub asset_id: String,
    pub name: String,
    pub category: Option<String>,
    pub status: String,
    pub clinic_id: Option<String>,
    pub purchased_at: Option<String>,
    pub warranty_ends_at: Option<String>,
    pub serial_no: Option<String>,
    pub cost: Option<FlexibleNumber>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordInventoryMovementRequest {
    pub item_id: String,
    #[serde(rename = "type")]
    pub movement_type: String,
    pub quantity: FlexibleNumber,
    pub unit_cost: Option<FlexibleNumber>,
    pub reference_type: Option<String>,
    pub reference_id: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatePurchaseOrderRequest {
    pub supplier_id: String,
    pub item_id: String,
    pub quantity: FlexibleNumber,
    pub unit_cost: FlexibleNumber,
    pub clinic_id: Option<String>,
    pub expected_at: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReceivePurchaseOrderRequest {
    pub purchase_order_id: String,
    pub receive_quantity: Option<FlexibleNumber>,
    pub lot_no: Option<String>,
    pub expires_at: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InventoryMutationResponse {
    pub ok: bool,
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_hand_quantity: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub po_no: Option<String>,
}

// ============================================================================
// Pharmacy Workspace & Print Response Types (1:1 parity with src/lib/pharmacy-types.ts)
// ============================================================================

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PharmacyScopeQuery {
    pub patient_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PharmacyPatientOption {
    pub id: String,
    pub name: String,
    pub phone: Option<String>,
    pub clinic_id: String,
    pub medical_alerts: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MedicationCatalogSummary {
    pub id: String,
    pub code: String,
    pub generic_name: String,
    pub brand_name: Option<String>,
    pub strength: Option<String>,
    pub form: Option<String>,
    pub default_sig: Option<String>,
    pub default_dose: Option<String>,
    pub route: Option<String>,
    pub frequency: Option<String>,
    pub warnings: Vec<String>,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrescriptionTemplateItemSummary {
    pub id: String,
    pub medication_id: Option<String>,
    pub drug_name: String,
    pub sig: String,
    pub quantity: Option<String>,
    pub refills: i32,
    pub duration_days: Option<i32>,
    pub instructions: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrescriptionTemplateSummary {
    pub id: String,
    pub code: String,
    pub name: String,
    pub diagnosis: Option<String>,
    pub instructions: Option<String>,
    pub active: bool,
    pub items: Vec<PrescriptionTemplateItemSummary>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrescriptionItemSummary {
    pub id: String,
    pub medication_id: Option<String>,
    pub drug_name: String,
    pub strength: Option<String>,
    pub sig: String,
    pub quantity: Option<String>,
    pub refills: i32,
    pub duration_days: Option<i32>,
    pub instructions: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrescriptionSummary {
    pub id: String,
    pub prescription_no: String,
    pub patient_id: String,
    pub patient_name: String,
    pub clinic_id: String,
    pub prescriber_name: String,
    pub status: String,
    pub diagnosis: Option<String>,
    pub notes: Option<String>,
    pub signed_at: Option<String>,
    pub signed_at_iso: Option<String>,
    pub printed_at: Option<String>,
    pub printed_at_iso: Option<String>,
    pub created_at: String,
    pub created_at_iso: String,
    pub items: Vec<PrescriptionItemSummary>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PharmacyWorkspace {
    pub source: &'static str,
    pub can_mutate: bool,
    pub message: Option<String>,
    pub patients: Vec<PharmacyPatientOption>,
    pub medications: Vec<MedicationCatalogSummary>,
    pub templates: Vec<PrescriptionTemplateSummary>,
    pub prescriptions: Vec<PrescriptionSummary>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrintablePrescription {
    #[serde(flatten)]
    pub summary: PrescriptionSummary,
    pub organization_name: String,
    pub clinic_name: String,
    pub clinic_city: String,
    pub clinic_address: Option<String>,
    pub clinic_phone: Option<String>,
    pub patient_date_of_birth: Option<String>,
    pub patient_age: Option<String>,
    pub patient_gender: Option<String>,
    pub patient_national_id: Option<String>,
    pub patient_guardian_name: Option<String>,
    pub patient_phone: Option<String>,
    pub patient_email: Option<String>,
    pub patient_address: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrintablePrescriptionTemplateItem {
    pub id: String,
    pub drug_name: String,
    pub sig: String,
    pub quantity: Option<String>,
    pub duration_days: Option<i32>,
    pub instructions: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrintablePrescriptionTemplate {
    pub template_code: String,
    pub template_name: String,
    pub organization_name: String,
    pub clinic_name: String,
    pub clinic_city: String,
    pub clinic_address: String,
    pub clinic_phone: String,
    pub patient_name: String,
    pub patient_date_of_birth: String,
    pub patient_age: String,
    pub patient_gender: String,
    pub patient_national_id: String,
    pub patient_guardian_name: String,
    pub patient_phone: String,
    pub patient_address: String,
    pub diagnosis: String,
    pub notes: Option<String>,
    pub prescriber_name: String,
    pub created_at: String,
    pub items: Vec<PrintablePrescriptionTemplateItem>,
}

// ============================================================================
// Pharmacy Action Request & Response Types
// ============================================================================

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateMedicationRequest {
    pub code: String,
    pub generic_name: String,
    pub brand_name: Option<String>,
    pub strength: Option<String>,
    pub form: Option<String>,
    pub default_sig: Option<String>,
    pub default_dose: Option<String>,
    pub route: Option<String>,
    pub frequency: Option<String>,
    #[serde(default)]
    pub warnings: Option<FlexibleStringList>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrescriptionTemplateItemInput {
    pub medication_id: Option<String>,
    pub drug_name: Option<String>,
    pub sig: Option<String>,
    pub quantity: Option<String>,
    pub refills: Option<FlexibleNumber>,
    pub duration_days: Option<FlexibleNumber>,
    pub instructions: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatePrescriptionTemplateRequest {
    pub code: String,
    pub name: String,
    pub diagnosis: Option<String>,
    pub instructions: Option<String>,
    #[serde(default)]
    pub items: Vec<PrescriptionTemplateItemInput>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrescriptionItemInput {
    pub medication_id: Option<String>,
    pub drug_name: Option<String>,
    pub strength: Option<String>,
    pub sig: Option<String>,
    pub dose: Option<String>,
    pub route: Option<String>,
    pub frequency: Option<String>,
    pub quantity: Option<String>,
    pub refills: Option<FlexibleNumber>,
    pub duration_days: Option<FlexibleNumber>,
    #[serde(alias = "itemInstructions")]
    pub instructions: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatePrescriptionRequest {
    pub patient_id: String,
    pub template_id: Option<String>,
    pub intent: Option<String>,
    pub diagnosis: Option<String>,
    pub notes: Option<String>,
    #[serde(default)]
    pub items: Vec<PrescriptionItemInput>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrescriptionIdRequest {
    pub prescription_id: String,
    pub reason: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PharmacyMutationResponse {
    pub ok: bool,
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prescription_no: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
}

// ============================================================================
// Inventory Workspace Handler (GET /api/v1/workspaces/inventory)
// ============================================================================

pub async fn inventory_workspace(
    State(state): State<AppState>,
    auth: AuthContext,
) -> ApiResult<Json<InventoryWorkspace>> {
    auth.require_view(ViewKey::Inventory)?;

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let db = state.pool.get().await?;

    let clinic_rows = db
        .query(
            r#"SELECT "id", "name"
               FROM "Clinic"
               WHERE "organizationId" = $1
                 AND "id" = ANY($2)
               ORDER BY "name" ASC"#,
            &[org_id, clinic_ids],
        )
        .await?;
    let clinics: Vec<InventoryClinicOption> = clinic_rows
        .into_iter()
        .map(|row| InventoryClinicOption {
            id: row.get(0),
            name: row.get(1),
        })
        .collect();

    let supplier_rows = db
        .query(
            r#"SELECT "id", "organizationId", "code", "name", "taxCode",
                      "phone", "email", "address", "active", "createdAt", "updatedAt"
               FROM "InventorySupplier"
               WHERE "organizationId" = $1
               ORDER BY "name" ASC"#,
            &[org_id],
        )
        .await?;
    let suppliers: Vec<InventorySupplierSummary> = supplier_rows
        .into_iter()
        .map(|row| {
            let created_at = row.get::<_, PrimitiveDateTime>(9).assume_utc();
            let updated_at = row.get::<_, PrimitiveDateTime>(10).assume_utc();
            InventorySupplierSummary {
                id: row.get(0),
                organization_id: row.get(1),
                code: row.get(2),
                name: row.get(3),
                tax_code: row.get(4),
                phone: row.get(5),
                email: row.get(6),
                address: row.get(7),
                active: row.get(8),
                created_at: format_iso_utc(created_at),
                updated_at: format_iso_utc(updated_at),
            }
        })
        .collect();

    let group_rows = db
        .query(
            r#"SELECT "id", "code", "name", "sortOrder", "active"
               FROM "InventoryItemGroup"
               WHERE "organizationId" = $1
               ORDER BY "sortOrder" ASC, "name" ASC"#,
            &[org_id],
        )
        .await?;
    let item_groups: Vec<InventoryItemGroupSummary> = group_rows
        .into_iter()
        .map(|row| InventoryItemGroupSummary {
            id: row.get(0),
            code: row.get(1),
            name: row.get(2),
            sort_order: row.get(3),
            active: row.get(4),
        })
        .collect();

    let tag_rows = db
        .query(
            r#"SELECT "id", "code", "name", "color", "sortOrder", "active"
               FROM "InventoryTag"
               WHERE "organizationId" = $1
               ORDER BY "sortOrder" ASC, "name" ASC"#,
            &[org_id],
        )
        .await?;
    let tags: Vec<InventoryTagSummary> = tag_rows
        .into_iter()
        .map(|row| InventoryTagSummary {
            id: row.get(0),
            code: row.get(1),
            name: row.get(2),
            color: row.get(3),
            sort_order: row.get(4),
            active: row.get(5),
        })
        .collect();

    let item_rows = db
        .query(
            r#"SELECT
                i."id",
                i."clinicId",
                i."supplierId",
                i."groupId",
                g."name",
                i."code",
                i."sku",
                i."name",
                i."category",
                i."unit",
                i."minimumStock"::double precision,
                i."onHandQuantity"::double precision,
                i."averageUnitCost"::double precision,
                i."lotTracked",
                i."active"
               FROM "InventoryItem" i
               LEFT JOIN "InventoryItemGroup" g ON g."id" = i."groupId"
               WHERE i."organizationId" = $1
                 AND (i."clinicId" IS NULL OR i."clinicId" = ANY($2))
               ORDER BY i."code" ASC"#,
            &[org_id, clinic_ids],
        )
        .await?;

    let item_ids: Vec<String> = item_rows.iter().map(|r| r.get(0)).collect();
    let mut tags_by_item: HashMap<String, Vec<InventoryTagSummary>> = HashMap::new();
    if !item_ids.is_empty() {
        let link_rows = db
            .query(
                r#"SELECT
                    l."itemId",
                    t."id",
                    t."code",
                    t."name",
                    t."color",
                    t."sortOrder",
                    t."active"
                   FROM "InventoryItemTag" l
                   JOIN "InventoryTag" t ON t."id" = l."tagId"
                   WHERE l."itemId" = ANY($1)
                     AND l."organizationId" = $2
                   ORDER BY t."sortOrder" ASC, t."name" ASC"#,
                &[&item_ids, org_id],
            )
            .await?;

        for row in link_rows {
            let item_id: String = row.get(0);
            tags_by_item
                .entry(item_id)
                .or_default()
                .push(InventoryTagSummary {
                    id: row.get(1),
                    code: row.get(2),
                    name: row.get(3),
                    color: row.get(4),
                    sort_order: row.get(5),
                    active: row.get(6),
                });
        }
    }

    let items: Vec<InventoryItemSummary> = item_rows
        .into_iter()
        .map(|row| {
            let id: String = row.get(0);
            let item_tags = tags_by_item.remove(&id).unwrap_or_default();
            InventoryItemSummary {
                id,
                clinic_id: row.get(1),
                supplier_id: row.get(2),
                group_id: row.get(3),
                group_name: row.get(4),
                code: row.get(5),
                sku: row.get(6),
                name: row.get(7),
                category: row.get(8),
                unit: row.get(9),
                minimum_stock: row.get(10),
                on_hand_quantity: row.get(11),
                average_unit_cost: row.get(12),
                lot_tracked: row.get(13),
                active: row.get(14),
                tags: item_tags,
            }
        })
        .collect();

    let movement_rows = db
        .query(
            r#"SELECT
                m."id",
                m."clinicId",
                m."itemId",
                i."name",
                u."fullName",
                m."type"::text,
                m."quantity"::double precision,
                m."unitCost"::double precision,
                m."referenceType",
                m."referenceId",
                m."note",
                m."createdAt"
               FROM "InventoryMovement" m
               JOIN "InventoryItem" i ON i."id" = m."itemId"
               LEFT JOIN "User" u ON u."id" = m."performedById"
               WHERE m."organizationId" = $1
                 AND (m."clinicId" IS NULL OR m."clinicId" = ANY($2))
               ORDER BY m."createdAt" DESC
               LIMIT 100"#,
            &[org_id, clinic_ids],
        )
        .await?;
    let movements: Vec<InventoryMovementSummary> = movement_rows
        .into_iter()
        .map(|row| {
            let created_at = row.get::<_, PrimitiveDateTime>(11).assume_utc();
            InventoryMovementSummary {
                id: row.get(0),
                clinic_id: row.get(1),
                item_id: row.get(2),
                item_name: row.get(3),
                performed_by_name: row.get(4),
                movement_type: row.get(5),
                quantity: row.get(6),
                unit_cost: row.get(7),
                reference_type: row.get(8),
                reference_id: row.get(9),
                note: row.get(10),
                created_at: format_vietnam_datetime_short(created_at),
            }
        })
        .collect();

    let lot_rows = db
        .query(
            r#"SELECT
                l."id",
                l."clinicId",
                l."itemId",
                i."code",
                i."name",
                i."unit",
                l."lotNo",
                l."expiresAt",
                l."receivedAt",
                l."quantityOnHand"::double precision
               FROM "InventoryLot" l
               JOIN "InventoryItem" i ON i."id" = l."itemId"
               WHERE l."organizationId" = $1
                 AND (l."clinicId" IS NULL OR l."clinicId" = ANY($2))
               ORDER BY l."expiresAt" ASC NULLS LAST, l."receivedAt" DESC
               LIMIT 100"#,
            &[org_id, clinic_ids],
        )
        .await?;
    let lots: Vec<InventoryLotSummary> = lot_rows
        .into_iter()
        .map(|row| {
            let expires_at = row
                .get::<_, Option<PrimitiveDateTime>>(7)
                .map(PrimitiveDateTime::assume_utc);
            let received_at = row.get::<_, PrimitiveDateTime>(8).assume_utc();
            InventoryLotSummary {
                id: row.get(0),
                clinic_id: row.get(1),
                item_id: row.get(2),
                item_code: row.get(3),
                item_name: row.get(4),
                item_unit: row.get(5),
                lot_no: row.get(6),
                expires_at: expires_at.map(format_vietnam_date_short),
                received_at: format_vietnam_date_short(received_at),
                quantity_on_hand: row.get(9),
            }
        })
        .collect();

    let po_rows = db
        .query(
            r#"SELECT
                po."id",
                po."clinicId",
                c."name",
                po."supplierId",
                s."name",
                po."poNo",
                po."status",
                po."orderedAt",
                po."expectedAt",
                po."receivedAt",
                po."totalAmount"::double precision
               FROM "PurchaseOrder" po
               JOIN "InventorySupplier" s ON s."id" = po."supplierId"
               LEFT JOIN "Clinic" c ON c."id" = po."clinicId"
               WHERE po."organizationId" = $1
                 AND (po."clinicId" IS NULL OR po."clinicId" = ANY($2))
               ORDER BY po."createdAt" DESC
               LIMIT 80"#,
            &[org_id, clinic_ids],
        )
        .await?;

    let po_ids: Vec<String> = po_rows.iter().map(|r| r.get(0)).collect();
    let mut lines_by_po: HashMap<String, Vec<PurchaseOrderLineSummary>> = HashMap::new();
    if !po_ids.is_empty() {
        let line_rows = db
            .query(
                r#"SELECT
                    l."purchaseOrderId",
                    l."id",
                    l."itemId",
                    i."code",
                    i."name",
                    l."quantity"::double precision,
                    l."unitCost"::double precision,
                    l."receivedQuantity"::double precision
                   FROM "PurchaseOrderLine" l
                   JOIN "InventoryItem" i ON i."id" = l."itemId"
                   WHERE l."purchaseOrderId" = ANY($1)
                   ORDER BY l."createdAt" ASC"#,
                &[&po_ids],
            )
            .await?;

        for row in line_rows {
            let po_id: String = row.get(0);
            lines_by_po
                .entry(po_id)
                .or_default()
                .push(PurchaseOrderLineSummary {
                    id: row.get(1),
                    item_id: row.get(2),
                    item_code: row.get(3),
                    item_name: row.get(4),
                    quantity: row.get(5),
                    unit_cost: row.get(6),
                    received_quantity: row.get(7),
                });
        }
    }

    let purchase_orders: Vec<PurchaseOrderSummary> = po_rows
        .into_iter()
        .map(|row| {
            let id: String = row.get(0);
            let ordered_at = row
                .get::<_, Option<PrimitiveDateTime>>(7)
                .map(PrimitiveDateTime::assume_utc);
            let expected_at = row
                .get::<_, Option<PrimitiveDateTime>>(8)
                .map(PrimitiveDateTime::assume_utc);
            let received_at = row
                .get::<_, Option<PrimitiveDateTime>>(9)
                .map(PrimitiveDateTime::assume_utc);
            let lines = lines_by_po.remove(&id).unwrap_or_default();
            PurchaseOrderSummary {
                id,
                clinic_id: row.get(1),
                clinic_name: row.get(2),
                supplier_id: row.get(3),
                supplier_name: row.get(4),
                po_no: row.get(5),
                status: row.get(6),
                ordered_at: ordered_at.map(format_vietnam_date_short),
                expected_at: expected_at.map(format_vietnam_date_short),
                received_at: received_at.map(format_vietnam_date_short),
                total_amount: row.get(10),
                lines,
            }
        })
        .collect();

    let asset_rows = db
        .query(
            r#"SELECT
                a."id",
                a."clinicId",
                a."code",
                a."name",
                a."category",
                a."serialNo",
                a."purchasedAt",
                a."cost"::double precision,
                a."warrantyEndsAt",
                a."status"::text
               FROM "EquipmentAsset" a
               WHERE a."organizationId" = $1
                 AND (a."clinicId" IS NULL OR a."clinicId" = ANY($2))
               ORDER BY a."status" ASC, a."code" ASC
               LIMIT 80"#,
            &[org_id, clinic_ids],
        )
        .await?;

    let asset_ids: Vec<String> = asset_rows.iter().map(|r| r.get(0)).collect();
    let mut open_tasks_by_asset: HashMap<String, Vec<OffsetDateTime>> = HashMap::new();
    if !asset_ids.is_empty() {
        let open_rows = db
            .query(
                r#"SELECT "assetId", "dueAt"
                   FROM (
                       SELECT
                           "assetId",
                           "dueAt",
                           ROW_NUMBER() OVER (PARTITION BY "assetId" ORDER BY "dueAt" ASC) AS rn
                       FROM "MaintenanceTask"
                       WHERE "assetId" = ANY($1)
                         AND "organizationId" = $2
                         AND "completedAt" IS NULL
                   ) ranked
                   WHERE rn <= 3
                   ORDER BY "assetId", rn ASC"#,
                &[&asset_ids, org_id],
            )
            .await?;

        for row in open_rows {
            let asset_id: String = row.get(0);
            let due_at = row.get::<_, PrimitiveDateTime>(1).assume_utc();
            open_tasks_by_asset
                .entry(asset_id)
                .or_default()
                .push(due_at);
        }
    }

    let equipment_assets: Vec<EquipmentAssetSummary> = asset_rows
        .into_iter()
        .map(|row| {
            let id: String = row.get(0);
            let purchased_at = row
                .get::<_, Option<PrimitiveDateTime>>(6)
                .map(PrimitiveDateTime::assume_utc);
            let warranty_ends_at = row
                .get::<_, Option<PrimitiveDateTime>>(8)
                .map(PrimitiveDateTime::assume_utc);
            let raw_status: String = row.get(9);
            let open_tasks = open_tasks_by_asset.remove(&id).unwrap_or_default();
            let next_maintenance_at = open_tasks.first().copied().map(format_vietnam_date_short);
            let open_maintenance_count = open_tasks.len();

            EquipmentAssetSummary {
                id,
                clinic_id: row.get(1),
                code: row.get(2),
                name: row.get(3),
                category: row.get(4),
                serial_no: row.get(5),
                purchased_at: purchased_at.map(format_vietnam_date_short),
                purchased_at_iso: purchased_at.map(format_utc_date_iso),
                cost: row.get(7),
                warranty_ends_at: warranty_ends_at.map(format_vietnam_date_short),
                warranty_ends_at_iso: warranty_ends_at.map(format_utc_date_iso),
                status: normalize_asset_status_or_active(&raw_status).to_owned(),
                next_maintenance_at,
                open_maintenance_count,
            }
        })
        .collect();

    let task_rows = db
        .query(
            r#"SELECT
                t."id",
                t."clinicId",
                t."assetId",
                a."name",
                t."title",
                t."dueAt",
                t."completedAt",
                t."cost"::double precision,
                t."notes"
               FROM "MaintenanceTask" t
               JOIN "EquipmentAsset" a ON a."id" = t."assetId"
               WHERE t."organizationId" = $1
                 AND t."completedAt" IS NULL
                 AND (t."clinicId" IS NULL OR t."clinicId" = ANY($2))
               ORDER BY t."dueAt" ASC
               LIMIT 80"#,
            &[org_id, clinic_ids],
        )
        .await?;
    let maintenance_tasks: Vec<MaintenanceTaskSummary> = task_rows
        .into_iter()
        .map(|row| {
            let due_at = row.get::<_, PrimitiveDateTime>(5).assume_utc();
            let completed_at = row
                .get::<_, Option<PrimitiveDateTime>>(6)
                .map(PrimitiveDateTime::assume_utc);
            MaintenanceTaskSummary {
                id: row.get(0),
                clinic_id: row.get(1),
                asset_id: row.get(2),
                asset_name: row.get(3),
                title: row.get(4),
                due_at: format_vietnam_date_short(due_at),
                completed_at: completed_at.map(format_vietnam_date_short),
                cost: row.get(7),
                notes: row.get(8),
            }
        })
        .collect();

    let can_mutate = can_mutate_inventory(&auth);

    Ok(Json(InventoryWorkspace {
        source: "database",
        can_mutate,
        message: None,
        clinics,
        suppliers,
        item_groups,
        tags,
        items,
        movements,
        lots,
        purchase_orders,
        equipment_assets,
        maintenance_tasks,
    }))
}

// ============================================================================
// Inventory Actions (All 12 exported actions in src/app/(app)/inventory/actions.ts)
// ============================================================================

/// 1. `createInventorySupplierAction`
pub async fn create_inventory_supplier(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateInventorySupplierRequest>,
) -> ApiResult<(StatusCode, Json<InventoryMutationResponse>)> {
    require_inventory_mutation(&auth)?;

    let name = require_trimmed(&payload.name, MAX_NAME_LEN, "Supplier name is required.")?;
    let phone = normalize_optional_str(payload.phone.as_deref(), 64, "Phone is too long.")?;
    let email = normalize_optional_str(payload.email.as_deref(), 254, "Email is too long.")?;
    let address = normalize_optional_str(
        payload.address.as_deref(),
        MAX_TEXT_LEN,
        "Address is too long.",
    )?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("inventory_supplier_org", org_id)]).await?;

    let existing = tx
        .query_opt(
            r#"SELECT "id", "code"
               FROM "InventorySupplier"
               WHERE "organizationId" = $1
                 AND "name" = $2"#,
            &[org_id, &name],
        )
        .await?;

    let (supplier_id, supplier_code) = if let Some(row) = existing {
        let id: String = row.get(0);
        let code: String = row.get(1);
        tx.execute(
            r#"UPDATE "InventorySupplier"
               SET "phone" = $1,
                   "email" = $2,
                   "address" = $3,
                   "active" = true,
                   "updatedAt" = $4
               WHERE "id" = $5
                 AND "organizationId" = $6"#,
            &[&phone, &email, &address, &now_p, &id, org_id],
        )
        .await?;
        (id, code)
    } else {
        let base = supplier_code_base(&name);
        let code = unique_supplier_code(&tx, org_id, &base).await?;
        let new_id = generate_id("sup_")?;
        let row = tx
            .query_one(
                r#"INSERT INTO "InventorySupplier"
                    ("id", "organizationId", "code", "name", "phone", "email", "address", "active", "createdAt", "updatedAt")
                   VALUES ($1, $2, $3, $4, $5, $6, $7, true, $8, $8)
                   ON CONFLICT ("organizationId", "code") DO UPDATE
                     SET "name" = EXCLUDED."name",
                         "phone" = EXCLUDED."phone",
                         "email" = EXCLUDED."email",
                         "address" = EXCLUDED."address",
                         "active" = true,
                         "updatedAt" = EXCLUDED."updatedAt"
                   RETURNING "id", "code""#,
                &[&new_id, org_id, &code, &name, &phone, &email, &address, &now_p],
            )
            .await?;
        (row.get(0), row.get(1))
    };

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "inventory.supplier_saved",
            entity_type: "InventorySupplier",
            entity_id: Some(&supplier_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "code": supplier_code, "name": name })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(InventoryMutationResponse {
            ok: true,
            id: supplier_id,
            code: Some(supplier_code),
            status: None,
            on_hand_quantity: None,
            po_no: None,
        }),
    ))
}

/// 2. `createInventoryItemGroupAction`
pub async fn create_inventory_item_group(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateInventoryItemGroupRequest>,
) -> ApiResult<(StatusCode, Json<InventoryMutationResponse>)> {
    require_inventory_mutation(&auth)?;

    let name = require_trimmed(&payload.name, MAX_NAME_LEN, "Item group name is required.")?;
    let code = normalized_code(&name, 32);
    if code.is_empty() {
        return Err(ApiError::BadRequest(
            "Item group name must contain alphanumeric characters.",
        ));
    }

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("inventory_group_org", org_id)]).await?;

    let max_sort: Option<i32> = tx
        .query_one(
            r#"SELECT MAX("sortOrder")
               FROM "InventoryItemGroup"
               WHERE "organizationId" = $1"#,
            &[org_id],
        )
        .await?
        .get(0);
    let next_sort_order = max_sort.unwrap_or(0).saturating_add(10);

    let new_id = generate_id("igrp_")?;
    let row = tx
        .query_one(
            r#"INSERT INTO "InventoryItemGroup"
                ("id", "organizationId", "code", "name", "sortOrder", "active", "createdAt", "updatedAt")
               VALUES ($1, $2, $3, $4, $5, true, $6, $6)
               ON CONFLICT ("organizationId", "code") DO UPDATE
                 SET "name" = EXCLUDED."name",
                     "active" = true,
                     "updatedAt" = EXCLUDED."updatedAt"
               RETURNING "id", "code""#,
            &[&new_id, org_id, &code, &name, &next_sort_order, &now_p],
        )
        .await?;
    let group_id: String = row.get(0);
    let group_code: String = row.get(1);

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "inventory.group_saved",
            entity_type: "InventoryItemGroup",
            entity_id: Some(&group_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "code": group_code, "name": name })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(InventoryMutationResponse {
            ok: true,
            id: group_id,
            code: Some(group_code),
            status: None,
            on_hand_quantity: None,
            po_no: None,
        }),
    ))
}

/// 3. `createInventoryTagAction`
pub async fn create_inventory_tag(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateInventoryTagRequest>,
) -> ApiResult<(StatusCode, Json<InventoryMutationResponse>)> {
    require_inventory_mutation(&auth)?;

    let name = require_trimmed(&payload.name, MAX_NAME_LEN, "Tag name is required.")?;
    let code = normalized_code(&name, 32);
    if code.is_empty() {
        return Err(ApiError::BadRequest(
            "Tag name must contain alphanumeric characters.",
        ));
    }
    let color = normalize_optional_str(payload.color.as_deref(), 32, "Tag color is too long.")?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("inventory_tag_org", org_id)]).await?;

    let new_id = generate_id("itag_")?;
    let row = tx
        .query_one(
            r#"INSERT INTO "InventoryTag"
                ("id", "organizationId", "code", "name", "color", "sortOrder", "active", "createdAt", "updatedAt")
               VALUES ($1, $2, $3, $4, $5, 0, true, $6, $6)
               ON CONFLICT ("organizationId", "code") DO UPDATE
                 SET "name" = EXCLUDED."name",
                     "color" = EXCLUDED."color",
                     "active" = true,
                     "updatedAt" = EXCLUDED."updatedAt"
               RETURNING "id", "code""#,
            &[&new_id, org_id, &code, &name, &color, &now_p],
        )
        .await
        .map_err(|err| {
            map_unique_violation(err, "An inventory tag with this name already exists.")
        })?;
    let tag_id: String = row.get(0);
    let tag_code: String = row.get(1);

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "inventory.tag_saved",
            entity_type: "InventoryTag",
            entity_id: Some(&tag_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "code": tag_code, "name": name })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(InventoryMutationResponse {
            ok: true,
            id: tag_id,
            code: Some(tag_code),
            status: None,
            on_hand_quantity: None,
            po_no: None,
        }),
    ))
}

/// 4. `deactivateInventoryItemGroupAction`
pub async fn deactivate_inventory_item_group(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<DeactivateInventoryItemGroupRequest>,
) -> ApiResult<Json<InventoryMutationResponse>> {
    require_inventory_mutation(&auth)?;

    let group_id = require_trimmed(&payload.group_id, 128, "groupId is required.")?;
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    tx.execute(
        r#"UPDATE "InventoryItemGroup"
           SET "active" = false, "updatedAt" = $1
           WHERE "id" = $2
             AND "organizationId" = $3"#,
        &[&now_p, &group_id, org_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "inventory.group_deactivated",
            entity_type: "InventoryItemGroup",
            entity_id: Some(&group_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "groupId": group_id })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(InventoryMutationResponse {
        ok: true,
        id: group_id,
        code: None,
        status: Some("INACTIVE".to_owned()),
        on_hand_quantity: None,
        po_no: None,
    }))
}

/// 5. `deactivateInventoryTagAction`
pub async fn deactivate_inventory_tag(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<DeactivateInventoryTagRequest>,
) -> ApiResult<Json<InventoryMutationResponse>> {
    require_inventory_mutation(&auth)?;

    let tag_id = require_trimmed(&payload.tag_id, 128, "tagId is required.")?;
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    tx.execute(
        r#"UPDATE "InventoryTag"
           SET "active" = false, "updatedAt" = $1
           WHERE "id" = $2
             AND "organizationId" = $3"#,
        &[&now_p, &tag_id, org_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "inventory.tag_deactivated",
            entity_type: "InventoryTag",
            entity_id: Some(&tag_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "tagId": tag_id })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(InventoryMutationResponse {
        ok: true,
        id: tag_id,
        code: None,
        status: Some("INACTIVE".to_owned()),
        on_hand_quantity: None,
        po_no: None,
    }))
}

/// 6. `deactivateInventorySupplierAction`
pub async fn deactivate_inventory_supplier(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<DeactivateInventorySupplierRequest>,
) -> ApiResult<Json<InventoryMutationResponse>> {
    require_inventory_mutation(&auth)?;

    let supplier_id = require_trimmed(&payload.supplier_id, 128, "supplierId is required.")?;
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    tx.execute(
        r#"UPDATE "InventorySupplier"
           SET "active" = false, "updatedAt" = $1
           WHERE "id" = $2
             AND "organizationId" = $3"#,
        &[&now_p, &supplier_id, org_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "inventory.supplier_deactivated",
            entity_type: "InventorySupplier",
            entity_id: Some(&supplier_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "supplierId": supplier_id })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(InventoryMutationResponse {
        ok: true,
        id: supplier_id,
        code: None,
        status: Some("INACTIVE".to_owned()),
        on_hand_quantity: None,
        po_no: None,
    }))
}

/// 7. `createInventoryItemAction`
pub async fn create_inventory_item(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateInventoryItemRequest>,
) -> ApiResult<(StatusCode, Json<InventoryMutationResponse>)> {
    require_inventory_mutation(&auth)?;

    let name = require_trimmed(&payload.name, MAX_NAME_LEN, "Item name is required.")?;
    let category_input =
        normalize_optional_str(payload.category.as_deref(), 120, "Category is too long.")?
            .unwrap_or_else(|| "Consumable".to_owned());
    let unit = normalize_optional_str(payload.unit.as_deref(), 64, "Unit is too long.")?
        .unwrap_or_else(|| "unit".to_owned());
    let minimum_stock = parse_optional_non_negative_decimal(
        payload.minimum_stock.as_ref(),
        "minimumStock must be a non-negative number.",
    )?
    .unwrap_or(0.0);
    let on_hand_quantity = parse_optional_non_negative_decimal(
        payload.on_hand_quantity.as_ref(),
        "onHandQuantity must be a non-negative number.",
    )?
    .unwrap_or(0.0);
    let average_unit_cost = parse_optional_non_negative_decimal(
        payload.average_unit_cost.as_ref(),
        "averageUnitCost must be a non-negative number.",
    )?;
    let clinic_scope = normalize_clinic_id(payload.clinic_id.as_deref(), &auth)?;
    let supplier_id = normalize_optional_str(
        payload.supplier_id.as_deref(),
        128,
        "supplierId is too long.",
    )?;
    let supplier_name = normalize_optional_str(
        payload.supplier_name.as_deref(),
        MAX_NAME_LEN,
        "supplierName is too long.",
    )?;
    let group_id =
        normalize_optional_str(payload.group_id.as_deref(), 128, "groupId is too long.")?;
    let tag_ids = dedupe_non_empty_ids(payload.tag_ids);
    let sku = normalize_optional_str(payload.sku.as_deref(), 128, "SKU is too long.")?;
    let lot_tracked = parse_flexible_bool(payload.lot_tracked.as_ref());

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("inventory_item_org", org_id)]).await?;

    let resolved_supplier_id = resolve_scoped_supplier(
        &tx,
        org_id,
        supplier_id.as_deref(),
        supplier_name.as_deref(),
        now_p,
    )
    .await?;
    if supplier_id.is_some() && resolved_supplier_id.is_none() {
        return Err(ApiError::NotFound);
    }

    let resolved_group = resolve_scoped_item_group(&tx, org_id, group_id.as_deref()).await?;
    if group_id.is_some() && resolved_group.is_none() {
        return Err(ApiError::NotFound);
    }

    let resolved_tags = resolve_scoped_tags(&tx, org_id, &tag_ids).await?;
    if resolved_tags.len() != tag_ids.len() {
        return Err(ApiError::NotFound);
    }

    let final_category = resolved_group
        .as_ref()
        .map_or(category_input, |(_, group_name)| group_name.clone());
    let group_id_final = resolved_group.as_ref().map(|(id, _)| id.as_str());
    let base_raw = format!("{final_category}-{name}");
    let code_base = normalized_code(&base_raw, 32);
    let code_base = if code_base.is_empty() {
        "ITEM".to_owned()
    } else {
        code_base
    };
    let code = unique_inventory_item_code(&tx, org_id, &code_base).await?;

    let item_id = generate_id("item_")?;
    let min_str = format_decimal_2(minimum_stock);
    let on_hand_str = format_decimal_2(on_hand_quantity);
    let avg_cost_str = average_unit_cost.map(format_decimal_2);

    tx.execute(
        r#"INSERT INTO "InventoryItem"
            ("id", "organizationId", "clinicId", "supplierId", "groupId",
             "code", "sku", "name", "category", "unit",
             "minimumStock", "onHandQuantity", "averageUnitCost",
             "lotTracked", "active", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5,
             $6, $7, $8, $9, $10,
             $11::text::numeric, $12::text::numeric, $13::text::numeric,
             $14, true, $15, $15
           )"#,
        &[
            &item_id,
            org_id,
            &clinic_scope,
            &resolved_supplier_id,
            &group_id_final,
            &code,
            &sku,
            &name,
            &final_category,
            &unit,
            &min_str,
            &on_hand_str,
            &avg_cost_str,
            &lot_tracked,
            &now_p,
        ],
    )
    .await?;

    sync_inventory_item_tags(&tx, org_id, &item_id, &resolved_tags, now_p).await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "inventory.item_created",
            entity_type: "InventoryItem",
            entity_id: Some(&item_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "code": code, "name": name })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(InventoryMutationResponse {
            ok: true,
            id: item_id,
            code: Some(code),
            status: None,
            on_hand_quantity: Some(on_hand_quantity),
            po_no: None,
        }),
    ))
}

/// 8. `updateInventoryItemAction`
pub async fn update_inventory_item(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateInventoryItemRequest>,
) -> ApiResult<Json<InventoryMutationResponse>> {
    require_inventory_mutation(&auth)?;

    let item_id = require_trimmed(&payload.item_id, 128, "itemId is required.")?;
    let name = require_trimmed(&payload.name, MAX_NAME_LEN, "Item name is required.")?;
    let category_input =
        normalize_optional_str(payload.category.as_deref(), 120, "Category is too long.")?
            .unwrap_or_else(|| "Consumable".to_owned());
    let unit = normalize_optional_str(payload.unit.as_deref(), 64, "Unit is too long.")?
        .unwrap_or_else(|| "unit".to_owned());
    let minimum_stock = parse_optional_non_negative_decimal(
        payload.minimum_stock.as_ref(),
        "minimumStock must be a non-negative number.",
    )?
    .unwrap_or(0.0);
    let average_unit_cost = parse_optional_non_negative_decimal(
        payload.average_unit_cost.as_ref(),
        "averageUnitCost must be a non-negative number.",
    )?;
    let clinic_scope = normalize_clinic_id(payload.clinic_id.as_deref(), &auth)?;
    let supplier_id = normalize_optional_str(
        payload.supplier_id.as_deref(),
        128,
        "supplierId is too long.",
    )?;
    let supplier_name = normalize_optional_str(
        payload.supplier_name.as_deref(),
        MAX_NAME_LEN,
        "supplierName is too long.",
    )?;
    let group_id =
        normalize_optional_str(payload.group_id.as_deref(), 128, "groupId is too long.")?;
    let tag_ids = dedupe_non_empty_ids(payload.tag_ids);
    let lot_tracked = parse_flexible_bool(payload.lot_tracked.as_ref());

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("inventory_item", &item_id)]).await?;

    let existing = tx
        .query_opt(
            r#"SELECT "id", "code", "onHandQuantity"::double precision
               FROM "InventoryItem"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($3))
               FOR UPDATE"#,
            &[&item_id, org_id, &auth.accessible_clinic_ids],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_id: String = existing.get(0);
    let item_code: String = existing.get(1);
    let on_hand: f64 = existing.get(2);

    let resolved_supplier_id = resolve_scoped_supplier(
        &tx,
        org_id,
        supplier_id.as_deref(),
        supplier_name.as_deref(),
        now_p,
    )
    .await?;
    if supplier_id.is_some() && resolved_supplier_id.is_none() {
        return Err(ApiError::NotFound);
    }

    let resolved_group = resolve_scoped_item_group(&tx, org_id, group_id.as_deref()).await?;
    if group_id.is_some() && resolved_group.is_none() {
        return Err(ApiError::NotFound);
    }

    let resolved_tags = resolve_scoped_tags(&tx, org_id, &tag_ids).await?;
    if resolved_tags.len() != tag_ids.len() {
        return Err(ApiError::NotFound);
    }

    let final_category = resolved_group
        .as_ref()
        .map_or(category_input, |(_, group_name)| group_name.clone());
    let group_id_final = resolved_group.as_ref().map(|(id, _)| id.as_str());
    let min_str = format_decimal_2(minimum_stock);
    let avg_cost_str = average_unit_cost.map(format_decimal_2);

    tx.execute(
        r#"UPDATE "InventoryItem"
           SET "clinicId" = $1,
               "supplierId" = $2,
               "groupId" = $3,
               "name" = $4,
               "category" = $5,
               "unit" = $6,
               "minimumStock" = $7::text::numeric,
               "averageUnitCost" = $8::text::numeric,
               "lotTracked" = $9,
               "active" = true,
               "updatedAt" = $10
           WHERE "id" = $11
             AND "organizationId" = $12"#,
        &[
            &clinic_scope,
            &resolved_supplier_id,
            &group_id_final,
            &name,
            &final_category,
            &unit,
            &min_str,
            &avg_cost_str,
            &lot_tracked,
            &now_p,
            &found_id,
            org_id,
        ],
    )
    .await?;

    sync_inventory_item_tags(&tx, org_id, &found_id, &resolved_tags, now_p).await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "inventory.item_updated",
            entity_type: "InventoryItem",
            entity_id: Some(&found_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "code": item_code })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(InventoryMutationResponse {
        ok: true,
        id: found_id,
        code: Some(item_code),
        status: None,
        on_hand_quantity: Some(on_hand),
        po_no: None,
    }))
}

/// 9. `updateEquipmentAssetAction`
pub async fn update_equipment_asset(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<UpdateEquipmentAssetRequest>,
) -> ApiResult<Json<InventoryMutationResponse>> {
    require_inventory_mutation(&auth)?;

    let asset_id = require_trimmed(&payload.asset_id, 128, "assetId is required.")?;
    let name = require_trimmed(&payload.name, MAX_NAME_LEN, "Equipment name is required.")?;
    let category =
        normalize_optional_str(payload.category.as_deref(), 120, "Category is too long.")?
            .unwrap_or_else(|| "Thiết bị".to_owned());
    let status = parse_asset_status(&payload.status)?;
    let clinic_scope = normalize_clinic_id(payload.clinic_id.as_deref(), &auth)?;
    let purchased_at = parse_optional_date_vietnam(payload.purchased_at.as_deref())?;
    let warranty_ends_at = parse_optional_date_vietnam(payload.warranty_ends_at.as_deref())?;
    let serial_no = normalize_optional_str(
        payload.serial_no.as_deref(),
        128,
        "Serial number is too long.",
    )?;
    let cost = parse_optional_non_negative_decimal(
        payload.cost.as_ref(),
        "Equipment cost must be a non-negative number.",
    )?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("equipment_asset", &asset_id)]).await?;

    let existing = tx
        .query_opt(
            r#"SELECT "id", "code", "purchasedAt", "warrantyEndsAt"
               FROM "EquipmentAsset"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($3))
               FOR UPDATE"#,
            &[&asset_id, org_id, &auth.accessible_clinic_ids],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_id: String = existing.get(0);
    let code: String = existing.get(1);
    let existing_purchased: Option<PrimitiveDateTime> = existing.get(2);
    let existing_warranty: Option<PrimitiveDateTime> = existing.get(3);

    let next_purchased = purchased_at.map(to_utc_primitive).or(existing_purchased);
    let next_warranty = warranty_ends_at.map(to_utc_primitive).or(existing_warranty);
    let cost_str = cost.map(format_decimal_2);

    tx.execute(
        r#"UPDATE "EquipmentAsset"
           SET "clinicId" = $1,
               "name" = $2,
               "category" = $3,
               "serialNo" = $4,
               "purchasedAt" = $5,
               "cost" = $6::text::numeric,
               "warrantyEndsAt" = $7,
               "status" = $8::text::"AssetStatus",
               "updatedAt" = $9
           WHERE "id" = $10
             AND "organizationId" = $11"#,
        &[
            &clinic_scope,
            &name,
            &category,
            &serial_no,
            &next_purchased,
            &cost_str,
            &next_warranty,
            &status,
            &now_p,
            &found_id,
            org_id,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "inventory.equipment_updated",
            entity_type: "EquipmentAsset",
            entity_id: Some(&found_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "code": code, "status": status })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(InventoryMutationResponse {
        ok: true,
        id: found_id,
        code: Some(code),
        status: Some(status.to_owned()),
        on_hand_quantity: None,
        po_no: None,
    }))
}

/// 10. `recordInventoryMovementAction`
///
/// Concurrency invariant: acquires PostgreSQL transaction-scoped advisory lock on
/// `inventory_item:<item_id>` AND row-level `SELECT ... FOR UPDATE` before computing
/// the stock delta and updating `onHandQuantity`, preventing negative stock under
/// concurrent stock-out requests.
pub async fn record_inventory_movement(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<RecordInventoryMovementRequest>,
) -> ApiResult<(StatusCode, Json<InventoryMutationResponse>)> {
    require_inventory_mutation(&auth)?;

    let item_id = require_trimmed(&payload.item_id, 128, "itemId is required.")?;
    let movement_type = parse_movement_type(&payload.movement_type)?;
    let quantity = parse_positive_decimal(
        &payload.quantity,
        "Movement quantity must be a positive number.",
    )?;
    let unit_cost = parse_optional_non_negative_decimal(
        payload.unit_cost.as_ref(),
        "unitCost must be a non-negative number.",
    )?;
    let reference_type = normalize_optional_str(
        payload.reference_type.as_deref(),
        128,
        "referenceType is too long.",
    )?;
    let reference_id = normalize_optional_str(
        payload.reference_id.as_deref(),
        128,
        "referenceId is too long.",
    )?;
    let note = normalize_optional_str(payload.note.as_deref(), MAX_TEXT_LEN, "Note is too long.")?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    // Strict concurrency control: advisory lock + FOR UPDATE on the inventory item.
    lock_resources_ordered(&tx, &[("inventory_item", &item_id)]).await?;

    let item_row = tx
        .query_opt(
            r#"SELECT "id", "clinicId", "onHandQuantity"::double precision
               FROM "InventoryItem"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($3))
               FOR UPDATE"#,
            &[&item_id, org_id, &auth.accessible_clinic_ids],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_item_id: String = item_row.get(0);
    let item_clinic_id: Option<String> = item_row.get(1);
    let current_on_hand: f64 = item_row.get(2);

    let (signed_delta, next_on_hand) =
        compute_next_stock_quantity(current_on_hand, movement_type, quantity)?;

    let movement_clinic_id = resolve_inventory_clinic_id(&auth, item_clinic_id.as_deref(), None)
        .ok_or(ApiError::BadRequest(
            "Unable to resolve clinic for inventory movement.",
        ))?;

    let movement_id = generate_id("imv_")?;
    let qty_str = format_decimal_2(quantity);
    let delta_str = format_decimal_2(signed_delta);
    let unit_cost_str = unit_cost.map(format_decimal_2);

    // Defense-in-depth SQL non-negative stock guard in addition to advisory + row lock.
    let updated = tx
        .execute(
            r#"UPDATE "InventoryItem"
               SET "onHandQuantity" = "onHandQuantity" + $1::text::numeric,
                   "averageUnitCost" = COALESCE($2::text::numeric, "averageUnitCost"),
                   "updatedAt" = $3
               WHERE "id" = $4
                 AND "organizationId" = $5
                 AND "onHandQuantity" + $1::text::numeric >= 0"#,
            &[&delta_str, &unit_cost_str, &now_p, &found_item_id, org_id],
        )
        .await?;

    if updated != 1 {
        return Err(ApiError::Conflict(
            "Insufficient stock: movement would result in negative inventory.",
        ));
    }

    tx.execute(
        r#"INSERT INTO "InventoryMovement"
            ("id", "organizationId", "clinicId", "itemId", "performedById",
             "type", "quantity", "unitCost", "referenceType", "referenceId", "note", "createdAt")
           VALUES (
             $1, $2, $3, $4, $5,
             $6::text::"InventoryMovementType", $7::text::numeric, $8::text::numeric,
             $9, $10, $11, $12
           )"#,
        &[
            &movement_id,
            org_id,
            &movement_clinic_id,
            &found_item_id,
            &actor_id,
            &movement_type,
            &qty_str,
            &unit_cost_str,
            &reference_type,
            &reference_id,
            &note,
            &now_p,
        ],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "inventory.movement_recorded",
            entity_type: "InventoryItem",
            entity_id: Some(&found_item_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "movementId": movement_id,
                "type": movement_type,
                "quantity": quantity,
                "nextOnHandQuantity": next_on_hand,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(InventoryMutationResponse {
            ok: true,
            id: movement_id,
            code: None,
            status: Some(movement_type.to_owned()),
            on_hand_quantity: Some(next_on_hand),
            po_no: None,
        }),
    ))
}

/// 11. `createPurchaseOrderAction`
pub async fn create_purchase_order(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreatePurchaseOrderRequest>,
) -> ApiResult<(StatusCode, Json<InventoryMutationResponse>)> {
    require_inventory_mutation(&auth)?;

    let supplier_id = require_trimmed(&payload.supplier_id, 128, "supplierId is required.")?;
    let item_id = require_trimmed(&payload.item_id, 128, "itemId is required.")?;
    let quantity = parse_positive_decimal(
        &payload.quantity,
        "Purchase order quantity must be positive.",
    )?;
    let unit_cost = parse_non_negative_decimal(
        &payload.unit_cost,
        "Purchase order unitCost must be non-negative.",
    )?;
    let clinic_scope = normalize_clinic_id(payload.clinic_id.as_deref(), &auth)?;
    let expected_at = parse_optional_date_vietnam(payload.expected_at.as_deref())?;

    let total_amount = round_2(quantity * unit_cost);
    if !total_amount.is_finite() || total_amount > MAX_DECIMAL_VALUE {
        return Err(ApiError::BadRequest(
            "Purchase order total exceeds maximum limit.",
        ));
    }

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now);
    let expected_at_p = expected_at.map(to_utc_primitive);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("purchase_order_seq", org_id)]).await?;

    let supplier_exists = tx
        .query_opt(
            r#"SELECT "id"
               FROM "InventorySupplier"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "active" = true"#,
            &[&supplier_id, org_id],
        )
        .await?
        .is_some();
    if !supplier_exists {
        return Err(ApiError::NotFound);
    }

    let item_row = tx
        .query_opt(
            r#"SELECT "id", "clinicId"
               FROM "InventoryItem"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($3))"#,
            &[&item_id, org_id, &auth.accessible_clinic_ids],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_item_id: String = item_row.get(0);
    let item_clinic_id: Option<String> = item_row.get(1);

    let scoped_clinic_id = clinic_scope
        .or(item_clinic_id)
        .or_else(|| auth.session.active_clinic_id.clone());

    let po_no = next_purchase_order_no(&tx, org_id, now.year()).await?;
    let po_id = generate_id("po_")?;
    let line_id = generate_id("pol_")?;
    let qty_str = format_decimal_2(quantity);
    let cost_str = format_decimal_2(unit_cost);
    let total_str = format_decimal_2(total_amount);

    tx.execute(
        r#"INSERT INTO "PurchaseOrder"
            ("id", "organizationId", "clinicId", "supplierId", "poNo",
             "status", "orderedAt", "expectedAt", "totalAmount", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5,
             'ORDERED', $6, $7, $8::text::numeric, $6, $6
           )"#,
        &[
            &po_id,
            org_id,
            &scoped_clinic_id,
            &supplier_id,
            &po_no,
            &now_p,
            &expected_at_p,
            &total_str,
        ],
    )
    .await?;

    tx.execute(
        r#"INSERT INTO "PurchaseOrderLine"
            ("id", "purchaseOrderId", "itemId", "quantity", "unitCost", "receivedQuantity", "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4::text::numeric, $5::text::numeric, 0, $6, $6
           )"#,
        &[&line_id, &po_id, &found_item_id, &qty_str, &cost_str, &now_p],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "inventory.purchase_order_created",
            entity_type: "PurchaseOrder",
            entity_id: Some(&po_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "poNo": po_no,
                "itemId": found_item_id,
                "quantity": quantity,
                "totalAmount": total_amount,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(InventoryMutationResponse {
            ok: true,
            id: po_id,
            code: None,
            status: Some("ORDERED".to_owned()),
            on_hand_quantity: None,
            po_no: Some(po_no),
        }),
    ))
}

/// 12. `receivePurchaseOrderAction`
pub async fn receive_purchase_order(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<ReceivePurchaseOrderRequest>,
) -> ApiResult<Json<InventoryMutationResponse>> {
    require_inventory_mutation(&auth)?;

    let purchase_order_id = require_trimmed(
        &payload.purchase_order_id,
        128,
        "purchaseOrderId is required.",
    )?;
    let requested_qty = match payload.receive_quantity.as_ref() {
        None => None,
        Some(raw) => Some(parse_positive_decimal(
            raw,
            "receiveQuantity must be a positive number.",
        )?),
    };
    let lot_no = normalize_optional_str(payload.lot_no.as_deref(), 80, "lotNo is too long.")?;
    let expires_at = parse_optional_date_vietnam(payload.expires_at.as_deref())?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());
    let expires_at_p = expires_at.map(to_utc_primitive);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("purchase_order", &purchase_order_id)]).await?;

    let order_row = tx
        .query_opt(
            r#"SELECT "id", "clinicId", "poNo", "status"
               FROM "PurchaseOrder"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($3))
               FOR UPDATE"#,
            &[&purchase_order_id, org_id, &auth.accessible_clinic_ids],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let order_id: String = order_row.get(0);
    let order_clinic_id: Option<String> = order_row.get(1);
    let po_no: String = order_row.get(2);
    let order_status: String = order_row.get(3);

    if order_status == "RECEIVED" {
        return Err(ApiError::Conflict(
            "Purchase order has already been received.",
        ));
    }

    let line_rows = tx
        .query(
            r#"SELECT
                l."id",
                l."itemId",
                l."quantity"::double precision,
                l."unitCost"::double precision,
                l."receivedQuantity"::double precision,
                i."clinicId",
                i."lotTracked"
               FROM "PurchaseOrderLine" l
               JOIN "InventoryItem" i ON i."id" = l."itemId"
               WHERE l."purchaseOrderId" = $1
               ORDER BY l."createdAt" ASC
               FOR UPDATE OF l"#,
            &[&order_id],
        )
        .await?;

    if line_rows.is_empty() {
        return Err(ApiError::BadRequest(
            "Purchase order has no lines to receive.",
        ));
    }

    struct PoLineRow {
        id: String,
        item_id: String,
        quantity: f64,
        unit_cost: f64,
        received_quantity: f64,
        item_clinic_id: Option<String>,
        item_lot_tracked: bool,
    }

    let lines: Vec<PoLineRow> = line_rows
        .into_iter()
        .map(|row| PoLineRow {
            id: row.get(0),
            item_id: row.get(1),
            quantity: row.get(2),
            unit_cost: row.get(3),
            received_quantity: row.get(4),
            item_clinic_id: row.get(5),
            item_lot_tracked: row.get(6),
        })
        .collect();

    // Acquire ordered advisory locks for all referenced inventory items to avoid deadlocks.
    let item_lock_refs: Vec<(&str, &str)> = lines
        .iter()
        .map(|line| ("inventory_item", line.item_id.as_str()))
        .collect();
    lock_resources_ordered(&tx, &item_lock_refs).await?;

    let mut remaining_after_receive = 0.0_f64;

    for line in &lines {
        let remaining_line_qty = round_2(line.quantity - line.received_quantity);
        let qty_to_receive = match requested_qty {
            None => remaining_line_qty,
            Some(req) => req.min(remaining_line_qty),
        };

        if qty_to_receive <= 0.0 {
            remaining_after_receive += remaining_line_qty.max(0.0);
            continue;
        }

        let receiving_clinic_id = resolve_inventory_clinic_id(
            &auth,
            order_clinic_id.as_deref(),
            line.item_clinic_id.as_deref(),
        )
        .ok_or(ApiError::BadRequest(
            "Unable to resolve clinic for receiving purchase order.",
        ))?;

        // Lock the inventory item row FOR UPDATE.
        let item_locked = tx
            .query_opt(
                r#"SELECT "id"
                   FROM "InventoryItem"
                   WHERE "id" = $1
                     AND "organizationId" = $2
                   FOR UPDATE"#,
                &[&line.item_id, org_id],
            )
            .await?;
        if item_locked.is_none() {
            return Err(ApiError::NotFound);
        }

        let qty_str = format_decimal_2(qty_to_receive);
        let cost_str = format_decimal_2(line.unit_cost);

        let lot_id = if lot_no.is_some() || line.item_lot_tracked {
            let resolved_lot_no = lot_no.clone().unwrap_or_else(|| {
                let tail: String = line
                    .item_id
                    .chars()
                    .rev()
                    .take(4)
                    .collect::<String>()
                    .chars()
                    .rev()
                    .collect();
                format!("{po_no}-{tail}")
            });
            let new_lot_id = generate_id("lot_")?;
            let lot_row = tx
                .query_one(
                    r#"INSERT INTO "InventoryLot"
                        ("id", "organizationId", "clinicId", "itemId", "lotNo",
                         "expiresAt", "receivedAt", "quantityOnHand", "createdAt", "updatedAt")
                       VALUES (
                         $1, $2, $3, $4, $5,
                         $6, $7, $8::text::numeric, $7, $7
                       )
                       ON CONFLICT ("itemId", "lotNo") DO UPDATE
                         SET "quantityOnHand" = "InventoryLot"."quantityOnHand" + EXCLUDED."quantityOnHand",
                             "expiresAt" = COALESCE(EXCLUDED."expiresAt", "InventoryLot"."expiresAt"),
                             "updatedAt" = EXCLUDED."updatedAt"
                       RETURNING "id""#,
                    &[
                        &new_lot_id,
                        org_id,
                        &receiving_clinic_id,
                        &line.item_id,
                        &resolved_lot_no,
                        &expires_at_p,
                        &now_p,
                        &qty_str,
                    ],
                )
                .await?;
            Some(lot_row.get::<_, String>(0))
        } else {
            None
        };

        let movement_id = generate_id("imv_")?;
        tx.execute(
            r#"INSERT INTO "InventoryMovement"
                ("id", "organizationId", "clinicId", "itemId", "lotId", "performedById",
                 "type", "quantity", "unitCost", "referenceType", "referenceId", "note", "createdAt")
               VALUES (
                 $1, $2, $3, $4, $5, $6,
                 'PURCHASE'::"InventoryMovementType", $7::text::numeric, $8::text::numeric,
                 'PurchaseOrder', $9, $10, $11
               )"#,
            &[
                &movement_id,
                org_id,
                &receiving_clinic_id,
                &line.item_id,
                &lot_id,
                &actor_id,
                &qty_str,
                &cost_str,
                &order_id,
                &po_no,
                &now_p,
            ],
        )
        .await?;

        tx.execute(
            r#"UPDATE "InventoryItem"
               SET "onHandQuantity" = "onHandQuantity" + $1::text::numeric,
                   "averageUnitCost" = $2::text::numeric,
                   "updatedAt" = $3
               WHERE "id" = $4
                 AND "organizationId" = $5"#,
            &[&qty_str, &cost_str, &now_p, &line.item_id, org_id],
        )
        .await?;

        tx.execute(
            r#"UPDATE "PurchaseOrderLine"
               SET "receivedQuantity" = "receivedQuantity" + $1::text::numeric,
                   "updatedAt" = $2
               WHERE "id" = $3"#,
            &[&qty_str, &now_p, &line.id],
        )
        .await?;

        remaining_after_receive += (remaining_line_qty - qty_to_receive).max(0.0);
    }

    let next_status = if remaining_after_receive > 0.0001 {
        "PARTIAL"
    } else {
        "RECEIVED"
    };
    let received_at_p = if next_status == "RECEIVED" {
        Some(now_p)
    } else {
        None
    };

    tx.execute(
        r#"UPDATE "PurchaseOrder"
           SET "status" = $1,
               "receivedAt" = $2,
               "updatedAt" = $3
           WHERE "id" = $4
             AND "organizationId" = $5"#,
        &[&next_status, &received_at_p, &now_p, &order_id, org_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "inventory.purchase_order_received",
            entity_type: "PurchaseOrder",
            entity_id: Some(&order_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "poNo": po_no,
                "lotNo": lot_no,
                "status": next_status,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(InventoryMutationResponse {
        ok: true,
        id: order_id,
        code: None,
        status: Some(next_status.to_owned()),
        on_hand_quantity: None,
        po_no: Some(po_no),
    }))
}

// ============================================================================
// Pharmacy Workspace & Print Handlers
// ============================================================================

/// GET /api/v1/workspaces/pharmacy
pub async fn pharmacy_workspace(
    State(state): State<AppState>,
    auth: AuthContext,
    Query(query): Query<PharmacyScopeQuery>,
) -> ApiResult<Json<PharmacyWorkspace>> {
    if !PHARMACY_WORKSPACE_VIEWS
        .iter()
        .any(|&view| auth.can_access_view(view))
    {
        return Err(ApiError::Forbidden);
    }

    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let patient_id = query
        .patient_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let db = state.pool.get().await?;

    let patient_rows = db
        .query(
            r#"SELECT "id", "fullName", "phone", "clinicId", "medicalAlerts"
               FROM "Patient"
               WHERE "organizationId" = $1
                 AND "clinicId" = ANY($2)
                 AND ($3::text IS NULL OR "id" = $3)
               ORDER BY "fullName" ASC"#,
            &[org_id, clinic_ids, &patient_id],
        )
        .await?;
    let patients: Vec<PharmacyPatientOption> = patient_rows
        .into_iter()
        .map(|row| PharmacyPatientOption {
            id: row.get(0),
            name: row.get(1),
            phone: row.get(2),
            clinic_id: row.get(3),
            medical_alerts: row.get(4),
        })
        .collect();

    let medication_rows = db
        .query(
            r#"SELECT
                "id", "code", "genericName", "brandName", "strength", "form",
                "defaultSig", "defaultDose", "route", "frequency", "warnings", "active"
               FROM "MedicationCatalogItem"
               WHERE "organizationId" = $1
               ORDER BY "code" ASC"#,
            &[org_id],
        )
        .await?;
    let medications: Vec<MedicationCatalogSummary> = medication_rows
        .into_iter()
        .map(|row| MedicationCatalogSummary {
            id: row.get(0),
            code: row.get(1),
            generic_name: row.get(2),
            brand_name: row.get(3),
            strength: row.get(4),
            form: row.get(5),
            default_sig: row.get(6),
            default_dose: row.get(7),
            route: row.get(8),
            frequency: row.get(9),
            warnings: row.get(10),
            active: row.get(11),
        })
        .collect();

    let template_rows = db
        .query(
            r#"SELECT "id", "code", "name", "diagnosis", "instructions", "active"
               FROM "PrescriptionTemplate"
               WHERE "organizationId" = $1
                 AND ("clinicId" IS NULL OR "clinicId" = ANY($2))
               ORDER BY "code" ASC"#,
            &[org_id, clinic_ids],
        )
        .await?;

    let template_ids: Vec<String> = template_rows.iter().map(|r| r.get(0)).collect();
    let mut items_by_template: HashMap<String, Vec<PrescriptionTemplateItemSummary>> =
        HashMap::new();
    if !template_ids.is_empty() {
        let item_rows = db
            .query(
                r#"SELECT
                    "templateId", "id", "medicationId", "drugName", "sig",
                    "quantity", "refills", "durationDays", "instructions"
                   FROM "PrescriptionTemplateItem"
                   WHERE "templateId" = ANY($1)
                   ORDER BY "drugName" ASC"#,
                &[&template_ids],
            )
            .await?;

        for row in item_rows {
            let tpl_id: String = row.get(0);
            items_by_template
                .entry(tpl_id)
                .or_default()
                .push(PrescriptionTemplateItemSummary {
                    id: row.get(1),
                    medication_id: row.get(2),
                    drug_name: row.get(3),
                    sig: row.get(4),
                    quantity: row.get(5),
                    refills: row.get(6),
                    duration_days: row.get(7),
                    instructions: row.get(8),
                });
        }
    }

    let templates: Vec<PrescriptionTemplateSummary> = template_rows
        .into_iter()
        .map(|row| {
            let id: String = row.get(0);
            let raw_items = items_by_template.remove(&id).unwrap_or_default();
            PrescriptionTemplateSummary {
                id,
                code: row.get(1),
                name: row.get(2),
                diagnosis: row.get(3),
                instructions: row.get(4),
                active: row.get(5),
                items: dedupe_template_items(raw_items),
            }
        })
        .collect();

    let rx_rows = db
        .query(
            r#"SELECT
                r."id",
                r."prescriptionNo",
                r."patientId",
                p."fullName",
                r."clinicId",
                u."fullName",
                r."status"::text,
                r."diagnosis",
                r."notes",
                r."signedAt",
                r."printedAt",
                r."createdAt"
               FROM "Prescription" r
               JOIN "Patient" p ON p."id" = r."patientId"
               JOIN "User" u ON u."id" = r."prescriberId"
               WHERE r."organizationId" = $1
                 AND r."clinicId" = ANY($2)
                 AND ($3::text IS NULL OR r."patientId" = $3)
               ORDER BY r."createdAt" DESC
               LIMIT 100"#,
            &[org_id, clinic_ids, &patient_id],
        )
        .await?;

    let rx_ids: Vec<String> = rx_rows.iter().map(|r| r.get(0)).collect();
    let mut items_by_rx: HashMap<String, Vec<PrescriptionItemSummary>> = HashMap::new();
    if !rx_ids.is_empty() {
        let rx_item_rows = db
            .query(
                r#"SELECT
                    "prescriptionId", "id", "medicationId", "drugName", "strength",
                    "sig", "quantity", "refills", "durationDays", "instructions"
                   FROM "PrescriptionItem"
                   WHERE "prescriptionId" = ANY($1)
                   ORDER BY "drugName" ASC"#,
                &[&rx_ids],
            )
            .await?;

        for row in rx_item_rows {
            let rx_id: String = row.get(0);
            items_by_rx
                .entry(rx_id)
                .or_default()
                .push(PrescriptionItemSummary {
                    id: row.get(1),
                    medication_id: row.get(2),
                    drug_name: row.get(3),
                    strength: row.get(4),
                    sig: row.get(5),
                    quantity: row.get(6),
                    refills: row.get(7),
                    duration_days: row.get(8),
                    instructions: row.get(9),
                });
        }
    }

    let prescriptions: Vec<PrescriptionSummary> = rx_rows
        .into_iter()
        .map(|row| {
            let id: String = row.get(0);
            let signed_at = row
                .get::<_, Option<PrimitiveDateTime>>(9)
                .map(PrimitiveDateTime::assume_utc);
            let printed_at = row
                .get::<_, Option<PrimitiveDateTime>>(10)
                .map(PrimitiveDateTime::assume_utc);
            let created_at = row.get::<_, PrimitiveDateTime>(11).assume_utc();
            let items = items_by_rx.remove(&id).unwrap_or_default();

            PrescriptionSummary {
                id,
                prescription_no: row.get(1),
                patient_id: row.get(2),
                patient_name: row.get(3),
                clinic_id: row.get(4),
                prescriber_name: row.get(5),
                status: row.get(6),
                diagnosis: row.get(7),
                notes: row.get(8),
                signed_at: signed_at.map(format_vietnam_datetime_short),
                signed_at_iso: signed_at.map(format_iso_utc),
                printed_at: printed_at.map(format_vietnam_datetime_short),
                printed_at_iso: printed_at.map(format_iso_utc),
                created_at: format_vietnam_datetime_short(created_at),
                created_at_iso: format_iso_utc(created_at),
                items,
            }
        })
        .collect();

    let can_mutate = can_mutate_pharmacy(&auth);

    Ok(Json(PharmacyWorkspace {
        source: "database",
        can_mutate,
        message: None,
        patients,
        medications,
        templates,
        prescriptions,
    }))
}

/// GET /api/v1/pharmacy/prescriptions/{prescriptionNo}/printable
pub async fn printable_prescription(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(prescription_no): Path<String>,
) -> ApiResult<Json<PrintablePrescription>> {
    auth.require_view(ViewKey::Pharmacy)?;

    let prescription_no = require_trimmed(&prescription_no, 128, "prescriptionNo is required.")?;
    let org_id = &auth.session.organization_id;
    let user_id = &auth.session.user_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let now = OffsetDateTime::now_utc();
    let db = state.pool.get().await?;

    let row = if has_any_role(auth.session.role_context(), APPOINTMENT_ACCESS_ROLES) {
        let window_from = to_utc_primitive(now - time::Duration::days(30));
        let window_to = to_utc_primitive(now + time::Duration::days(7));
        db.query_opt(
            r#"SELECT
                r."id", r."prescriptionNo", r."patientId", p."fullName", r."clinicId",
                u."fullName", r."status"::text, r."diagnosis", r."notes",
                r."signedAt", r."printedAt", r."createdAt",
                o."name", c."name", c."city", c."address", c."phone",
                p."dateOfBirth", p."gender", p."nationalId", p."guardianName",
                p."phone", p."email", p."address"
               FROM "Prescription" r
               JOIN "Organization" o ON o."id" = r."organizationId"
               JOIN "Clinic" c ON c."id" = r."clinicId"
               JOIN "Patient" p ON p."id" = r."patientId"
               JOIN "User" u ON u."id" = r."prescriberId"
               WHERE r."prescriptionNo" = $1
                 AND r."organizationId" = $2
                 AND p."organizationId" = $2
                 AND (
                     p."clinicId" = ANY($3)
                     OR EXISTS (
                         SELECT 1 FROM "Appointment" a
                         WHERE a."patientId" = p."id"
                           AND a."providerId" = $4
                           AND a."startsAt" >= $5
                           AND a."startsAt" <= $6
                           AND a."status" NOT IN ('CANCELLED'::"AppointmentStatus", 'NO_SHOW'::"AppointmentStatus")
                     )
                     OR EXISTS (
                         SELECT 1 FROM "TreatmentService" ts
                         WHERE ts."patientId" = p."id" AND ts."createdById" = $4
                     )
                 )"#,
            &[
                &prescription_no,
                org_id,
                clinic_ids,
                user_id,
                &window_from,
                &window_to,
            ],
        )
        .await?
    } else {
        db.query_opt(
            r#"SELECT
                r."id", r."prescriptionNo", r."patientId", p."fullName", r."clinicId",
                u."fullName", r."status"::text, r."diagnosis", r."notes",
                r."signedAt", r."printedAt", r."createdAt",
                o."name", c."name", c."city", c."address", c."phone",
                p."dateOfBirth", p."gender", p."nationalId", p."guardianName",
                p."phone", p."email", p."address"
               FROM "Prescription" r
               JOIN "Organization" o ON o."id" = r."organizationId"
               JOIN "Clinic" c ON c."id" = r."clinicId"
               JOIN "Patient" p ON p."id" = r."patientId"
               JOIN "User" u ON u."id" = r."prescriberId"
               WHERE r."prescriptionNo" = $1
                 AND r."organizationId" = $2
                 AND p."organizationId" = $2
                 AND p."clinicId" = ANY($3)"#,
            &[&prescription_no, org_id, clinic_ids],
        )
        .await?
    }
    .ok_or(ApiError::NotFound)?;

    let rx_id: String = row.get(0);
    let item_rows = db
        .query(
            r#"SELECT
                "id", "medicationId", "drugName", "strength", "sig",
                "quantity", "refills", "durationDays", "instructions"
               FROM "PrescriptionItem"
               WHERE "prescriptionId" = $1
               ORDER BY "drugName" ASC"#,
            &[&rx_id],
        )
        .await?;
    let items: Vec<PrescriptionItemSummary> = item_rows
        .into_iter()
        .map(|ir| PrescriptionItemSummary {
            id: ir.get(0),
            medication_id: ir.get(1),
            drug_name: ir.get(2),
            strength: ir.get(3),
            sig: ir.get(4),
            quantity: ir.get(5),
            refills: ir.get(6),
            duration_days: ir.get(7),
            instructions: ir.get(8),
        })
        .collect();

    let signed_at = row
        .get::<_, Option<PrimitiveDateTime>>(9)
        .map(PrimitiveDateTime::assume_utc);
    let printed_at = row
        .get::<_, Option<PrimitiveDateTime>>(10)
        .map(PrimitiveDateTime::assume_utc);
    let created_at = row.get::<_, PrimitiveDateTime>(11).assume_utc();
    let dob = row
        .get::<_, Option<PrimitiveDateTime>>(17)
        .map(PrimitiveDateTime::assume_utc);

    Ok(Json(PrintablePrescription {
        summary: PrescriptionSummary {
            id: rx_id,
            prescription_no: row.get(1),
            patient_id: row.get(2),
            patient_name: row.get(3),
            clinic_id: row.get(4),
            prescriber_name: row.get(5),
            status: row.get(6),
            diagnosis: row.get(7),
            notes: row.get(8),
            signed_at: signed_at.map(format_vietnam_datetime_short),
            signed_at_iso: signed_at.map(format_iso_utc),
            printed_at: printed_at.map(format_vietnam_datetime_short),
            printed_at_iso: printed_at.map(format_iso_utc),
            created_at: format_vietnam_datetime_short(created_at),
            created_at_iso: format_iso_utc(created_at),
            items,
        },
        organization_name: row.get(12),
        clinic_name: row.get(13),
        clinic_city: row.get(14),
        clinic_address: row.get(15),
        clinic_phone: row.get(16),
        patient_date_of_birth: dob.map(format_vietnam_date_ddmmyyyy),
        patient_age: dob.map(|d| age_from_date(d, now).to_string()),
        patient_gender: row.get(18),
        patient_national_id: row.get(19),
        patient_guardian_name: row.get(20),
        patient_phone: row.get(21),
        patient_email: row.get(22),
        patient_address: row.get(23),
    }))
}

/// GET /api/v1/pharmacy/templates/{templateId}/printable
pub async fn printable_prescription_template(
    State(state): State<AppState>,
    auth: AuthContext,
    Path(template_id): Path<String>,
    Query(query): Query<PharmacyScopeQuery>,
) -> ApiResult<Json<PrintablePrescriptionTemplate>> {
    auth.require_view(ViewKey::Pharmacy)?;

    let template_id = require_trimmed(&template_id, 128, "templateId is required.")?;
    let org_id = &auth.session.organization_id;
    let clinic_ids = &auth.accessible_clinic_ids;
    let now = OffsetDateTime::now_utc();
    let db = state.pool.get().await?;

    let tpl_row = db
        .query_opt(
            r#"SELECT
                t."id", t."code", t."name", t."diagnosis", t."instructions",
                o."name", c."name", c."city", c."address", c."phone"
               FROM "PrescriptionTemplate" t
               JOIN "Organization" o ON o."id" = t."organizationId"
               LEFT JOIN "Clinic" c ON c."id" = t."clinicId"
               WHERE t."id" = $1
                 AND t."organizationId" = $2
                 AND t."active" = true
                 AND (t."clinicId" IS NULL OR t."clinicId" = ANY($3))"#,
            &[&template_id, org_id, clinic_ids],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_tpl_id: String = tpl_row.get(0);
    let tpl_code: String = tpl_row.get(1);
    let tpl_name: String = tpl_row.get(2);
    let tpl_diagnosis: Option<String> = tpl_row.get(3);
    let tpl_instructions: Option<String> = tpl_row.get(4);
    let org_name: String = tpl_row.get(5);
    let tpl_clinic_name: Option<String> = tpl_row.get(6);
    let tpl_clinic_city: Option<String> = tpl_row.get(7);
    let tpl_clinic_address: Option<String> = tpl_row.get(8);
    let tpl_clinic_phone: Option<String> = tpl_row.get(9);

    let item_rows = db
        .query(
            r#"SELECT "id", "medicationId", "drugName", "sig", "quantity", "refills", "durationDays", "instructions"
               FROM "PrescriptionTemplateItem"
               WHERE "templateId" = $1
               ORDER BY "drugName" ASC"#,
            &[&found_tpl_id],
        )
        .await?;
    let raw_items: Vec<PrescriptionTemplateItemSummary> = item_rows
        .into_iter()
        .map(|row| PrescriptionTemplateItemSummary {
            id: row.get(0),
            medication_id: row.get(1),
            drug_name: row.get(2),
            sig: row.get(3),
            quantity: row.get(4),
            refills: row.get(5),
            duration_days: row.get(6),
            instructions: row.get(7),
        })
        .collect();

    let patient_id = query
        .patient_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let patient_row = if let Some(pid) = patient_id {
        db.query_opt(
            r#"SELECT
                p."fullName", p."dateOfBirth", p."gender", p."nationalId",
                p."guardianName", p."phone", p."address",
                c."name", c."city", c."address", c."phone"
               FROM "Patient" p
               JOIN "Clinic" c ON c."id" = p."clinicId"
               WHERE p."id" = $1
                 AND p."organizationId" = $2
                 AND p."clinicId" = ANY($3)"#,
            &[&pid, org_id, clinic_ids],
        )
        .await?
    } else {
        None
    };

    let (
        patient_name,
        patient_dob,
        patient_age,
        patient_gender,
        patient_national_id,
        patient_guardian,
        patient_phone,
        patient_address,
        patient_clinic,
    ) = if let Some(ref prow) = patient_row {
        let dob = prow
            .get::<_, Option<PrimitiveDateTime>>(1)
            .map(PrimitiveDateTime::assume_utc);
        (
            prow.get::<_, String>(0),
            dob.map(format_vietnam_date_ddmmyyyy).unwrap_or_default(),
            dob.map(|d| age_from_date(d, now).to_string())
                .unwrap_or_default(),
            prow.get::<_, Option<String>>(2).unwrap_or_default(),
            prow.get::<_, Option<String>>(3).unwrap_or_default(),
            prow.get::<_, Option<String>>(4).unwrap_or_default(),
            prow.get::<_, Option<String>>(5).unwrap_or_default(),
            prow.get::<_, Option<String>>(6).unwrap_or_default(),
            Some((
                prow.get::<_, String>(7),
                prow.get::<_, String>(8),
                prow.get::<_, String>(9),
                prow.get::<_, Option<String>>(10).unwrap_or_default(),
            )),
        )
    } else {
        (
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            None,
        )
    };

    let (clinic_name, clinic_city, clinic_address, clinic_phone) = if let Some(c) = patient_clinic {
        c
    } else if let Some(name) = tpl_clinic_name {
        (
            name,
            tpl_clinic_city.unwrap_or_default(),
            tpl_clinic_address.unwrap_or_default(),
            tpl_clinic_phone.unwrap_or_default(),
        )
    } else if let Some(fallback_id) = auth
        .session
        .active_clinic_id
        .as_deref()
        .or_else(|| auth.session.clinic_ids.first().map(String::as_str))
    {
        if let Some(crow) = db
            .query_opt(
                r#"SELECT "name", "city", "address", "phone"
                       FROM "Clinic"
                       WHERE "id" = $1 AND "organizationId" = $2"#,
                &[&fallback_id, org_id],
            )
            .await?
        {
            (
                crow.get::<_, String>(0),
                crow.get::<_, String>(1),
                crow.get::<_, String>(2),
                crow.get::<_, Option<String>>(3).unwrap_or_default(),
            )
        } else {
            (String::new(), String::new(), String::new(), String::new())
        }
    } else {
        (String::new(), String::new(), String::new(), String::new())
    };

    let items = dedupe_template_items(raw_items)
        .into_iter()
        .map(|item| PrintablePrescriptionTemplateItem {
            id: item.id,
            drug_name: item.drug_name,
            sig: merge_prescription_directions(&item.sig, item.instructions.as_deref()),
            quantity: item.quantity,
            duration_days: item.duration_days,
            instructions: None,
        })
        .collect();

    Ok(Json(PrintablePrescriptionTemplate {
        template_code: tpl_code,
        template_name: tpl_name,
        organization_name: org_name,
        clinic_name,
        clinic_city,
        clinic_address,
        clinic_phone,
        patient_name,
        patient_date_of_birth: patient_dob,
        patient_age,
        patient_gender,
        patient_national_id,
        patient_guardian_name: patient_guardian,
        patient_phone,
        patient_address,
        diagnosis: if patient_row.is_some() {
            tpl_diagnosis.unwrap_or_default()
        } else {
            String::new()
        },
        notes: tpl_instructions,
        prescriber_name: auth.session.full_name,
        created_at: format_vietnam_datetime_short(now),
        items,
    }))
}

// ============================================================================
// Pharmacy Actions (All 5 exported actions in src/app/(app)/pharmacy/actions.ts
// + dispense & cancel status transitions)
// ============================================================================

/// 1. `createMedicationAction`
pub async fn create_medication(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreateMedicationRequest>,
) -> ApiResult<(StatusCode, Json<PharmacyMutationResponse>)> {
    require_pharmacy_mutation(&auth)?;

    let code = require_trimmed(&payload.code, MAX_CODE_LEN, "Medication code is required.")?
        .to_uppercase();
    let generic_name = require_trimmed(
        &payload.generic_name,
        MAX_NAME_LEN,
        "Medication genericName is required.",
    )?;
    let brand_name = normalize_optional_str(
        payload.brand_name.as_deref(),
        MAX_NAME_LEN,
        "brandName is too long.",
    )?;
    let strength =
        normalize_optional_str(payload.strength.as_deref(), 120, "strength is too long.")?;
    let form = normalize_optional_str(payload.form.as_deref(), 120, "form is too long.")?;
    let default_sig = normalize_optional_str(
        payload.default_sig.as_deref(),
        MAX_TEXT_LEN,
        "defaultSig is too long.",
    )?;
    let default_dose = normalize_optional_str(
        payload.default_dose.as_deref(),
        120,
        "defaultDose is too long.",
    )?;
    let route = normalize_optional_str(payload.route.as_deref(), 120, "route is too long.")?;
    let frequency =
        normalize_optional_str(payload.frequency.as_deref(), 120, "frequency is too long.")?;
    let warnings = normalize_string_list(payload.warnings);

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    let new_id = generate_id("med_")?;

    let row = tx
        .query_one(
            r#"INSERT INTO "MedicationCatalogItem"
                ("id", "organizationId", "code", "genericName", "brandName",
                 "strength", "form", "defaultSig", "defaultDose", "route",
                 "frequency", "warnings", "active", "createdAt", "updatedAt")
               VALUES (
                 $1, $2, $3, $4, $5,
                 $6, $7, $8, $9, $10,
                 $11, $12, true, $13, $13
               )
               ON CONFLICT ("organizationId", "code") DO UPDATE
                 SET "genericName" = EXCLUDED."genericName",
                     "brandName" = EXCLUDED."brandName",
                     "strength" = EXCLUDED."strength",
                     "form" = EXCLUDED."form",
                     "defaultSig" = EXCLUDED."defaultSig",
                     "defaultDose" = EXCLUDED."defaultDose",
                     "route" = EXCLUDED."route",
                     "frequency" = EXCLUDED."frequency",
                     "warnings" = EXCLUDED."warnings",
                     "active" = true,
                     "updatedAt" = EXCLUDED."updatedAt"
               RETURNING "id""#,
            &[
                &new_id,
                org_id,
                &code,
                &generic_name,
                &brand_name,
                &strength,
                &form,
                &default_sig,
                &default_dose,
                &route,
                &frequency,
                &warnings,
                &now_p,
            ],
        )
        .await?;
    let med_id: String = row.get(0);

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "medication.upserted",
            entity_type: "MedicationCatalogItem",
            entity_id: Some(&code),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "id": med_id, "code": code })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(PharmacyMutationResponse {
            ok: true,
            id: med_id,
            code: Some(code),
            prescription_no: None,
            status: None,
        }),
    ))
}

/// 2. `createPrescriptionTemplateAction`
pub async fn create_prescription_template(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreatePrescriptionTemplateRequest>,
) -> ApiResult<(StatusCode, Json<PharmacyMutationResponse>)> {
    require_pharmacy_mutation(&auth)?;

    let code =
        require_trimmed(&payload.code, MAX_CODE_LEN, "Template code is required.")?.to_uppercase();
    let name = require_trimmed(&payload.name, MAX_NAME_LEN, "Template name is required.")?;
    let diagnosis = normalize_optional_str(
        payload.diagnosis.as_deref(),
        MAX_TEXT_LEN,
        "diagnosis is too long.",
    )?;
    let instructions = normalize_optional_str(
        payload.instructions.as_deref(),
        MAX_NOTE_LEN,
        "instructions is too long.",
    )?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    let resolved_items = resolve_template_items(&tx, org_id, payload.items).await?;
    if resolved_items.is_empty() {
        return Err(ApiError::BadRequest(
            "Prescription template requires at least one valid medication item.",
        ));
    }

    let new_tpl_id = generate_id("rxtpl_")?;
    let tpl_row = tx
        .query_one(
            r#"INSERT INTO "PrescriptionTemplate"
                ("id", "organizationId", "createdById", "code", "name",
                 "diagnosis", "instructions", "active", "createdAt", "updatedAt")
               VALUES ($1, $2, $3, $4, $5, $6, $7, true, $8, $8)
               ON CONFLICT ("organizationId", "code") DO UPDATE
                 SET "name" = EXCLUDED."name",
                     "diagnosis" = EXCLUDED."diagnosis",
                     "instructions" = EXCLUDED."instructions",
                     "active" = true,
                     "updatedAt" = EXCLUDED."updatedAt"
               RETURNING "id""#,
            &[
                &new_tpl_id,
                org_id,
                &actor_id,
                &code,
                &name,
                &diagnosis,
                &instructions,
                &now_p,
            ],
        )
        .await?;
    let template_id: String = tpl_row.get(0);

    tx.execute(
        r#"DELETE FROM "PrescriptionTemplateItem" WHERE "templateId" = $1"#,
        &[&template_id],
    )
    .await?;

    for item in resolved_items {
        let item_id = generate_id("rxtpli_")?;
        tx.execute(
            r#"INSERT INTO "PrescriptionTemplateItem"
                ("id", "templateId", "medicationId", "drugName", "sig",
                 "quantity", "refills", "durationDays", "instructions")
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)"#,
            &[
                &item_id,
                &template_id,
                &item.medication_id,
                &item.drug_name,
                &item.sig,
                &item.quantity,
                &item.refills,
                &item.duration_days,
                &item.instructions,
            ],
        )
        .await?;
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "prescription_template.upserted",
            entity_type: "PrescriptionTemplate",
            entity_id: Some(&template_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "code": code })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(PharmacyMutationResponse {
            ok: true,
            id: template_id,
            code: Some(code),
            prescription_no: None,
            status: None,
        }),
    ))
}

/// 3. `createPrescriptionAction`
pub async fn create_prescription(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<CreatePrescriptionRequest>,
) -> ApiResult<(StatusCode, Json<PharmacyMutationResponse>)> {
    require_pharmacy_mutation(&auth)?;

    let patient_id = require_trimmed(&payload.patient_id, 128, "patientId is required.")?;
    let template_id = normalize_optional_str(
        payload.template_id.as_deref(),
        128,
        "templateId is too long.",
    )?;
    let intent = normalize_optional_str(payload.intent.as_deref(), 32, "intent is too long.")?;
    let diagnosis_input = normalize_optional_str(
        payload.diagnosis.as_deref(),
        MAX_TEXT_LEN,
        "diagnosis is too long.",
    )?;
    let notes_input =
        normalize_optional_str(payload.notes.as_deref(), MAX_NOTE_LEN, "notes is too long.")?;

    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now = OffsetDateTime::now_utc();
    let now_p = to_utc_primitive(now);

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;

    // Strict patient/clinic IDOR check.
    let patient_row = tx
        .query_opt(
            r#"SELECT "id", "clinicId"
               FROM "Patient"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)"#,
            &[&patient_id, org_id, &auth.accessible_clinic_ids],
        )
        .await?
        .ok_or(ApiError::NotFound)?;
    let found_patient_id: String = patient_row.get(0);
    let patient_clinic_id: String = patient_row.get(1);

    let (tpl_diagnosis, tpl_instructions) = if let Some(ref tid) = template_id {
        if let Some(trow) = tx
            .query_opt(
                r#"SELECT "diagnosis", "instructions"
                   FROM "PrescriptionTemplate"
                   WHERE "id" = $1
                     AND "organizationId" = $2
                     AND "active" = true
                     AND ("clinicId" IS NULL OR "clinicId" = ANY($3))"#,
                &[tid, org_id, &auth.accessible_clinic_ids],
            )
            .await?
        {
            (
                trow.get::<_, Option<String>>(0),
                trow.get::<_, Option<String>>(1),
            )
        } else {
            (None, None)
        }
    } else {
        (None, None)
    };

    let resolved_items = resolve_prescription_items(&tx, org_id, payload.items).await?;
    validate_prescription_items(&resolved_items)?;

    let prescription_no = next_global_prescription_no(&tx, now.year()).await?;
    let should_sign_now = intent.as_deref() == Some("sign");
    let status = if should_sign_now { "SIGNED" } else { "DRAFT" };
    let signed_at_p = if should_sign_now { Some(now_p) } else { None };
    let diagnosis = diagnosis_input.or(tpl_diagnosis);
    let notes = notes_input.or(tpl_instructions);
    let prescription_id = generate_id("rx_")?;

    tx.execute(
        r#"INSERT INTO "Prescription"
            ("id", "organizationId", "clinicId", "patientId", "prescriberId",
             "prescriptionNo", "status", "diagnosis", "notes", "signedAt",
             "createdAt", "updatedAt")
           VALUES (
             $1, $2, $3, $4, $5,
             $6, $7::text::"PrescriptionStatus", $8, $9, $10,
             $11, $11
           )"#,
        &[
            &prescription_id,
            org_id,
            &patient_clinic_id,
            &found_patient_id,
            &auth.session.user_id,
            &prescription_no,
            &status,
            &diagnosis,
            &notes,
            &signed_at_p,
            &now_p,
        ],
    )
    .await?;

    for item in resolved_items {
        let item_id = generate_id("rxi_")?;
        tx.execute(
            r#"INSERT INTO "PrescriptionItem"
                ("id", "prescriptionId", "medicationId", "drugName", "strength",
                 "sig", "quantity", "refills", "durationDays", "instructions")
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)"#,
            &[
                &item_id,
                &prescription_id,
                &item.medication_id,
                &item.drug_name,
                &item.strength,
                &item.sig,
                &item.quantity,
                &item.refills,
                &item.duration_days,
                &item.instructions,
            ],
        )
        .await?;
    }

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "prescription.created",
            entity_type: "Prescription",
            entity_id: Some(&prescription_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "prescriptionNo": prescription_no,
                "patientId": found_patient_id,
            })),
        },
    )
    .await?;

    if should_sign_now {
        write_audit_log(
            &tx,
            AuditLogEntry {
                organization_id: org_id,
                actor_id,
                action: "prescription.signed",
                entity_type: "Prescription",
                entity_id: Some(&prescription_id),
                ip_address: client_ip.as_deref(),
                metadata: Some(json!({
                    "prescriptionNo": prescription_no,
                })),
            },
        )
        .await?;
    }

    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(PharmacyMutationResponse {
            ok: true,
            id: prescription_id,
            code: None,
            prescription_no: Some(prescription_no),
            status: Some(status.to_owned()),
        }),
    ))
}

/// 4. `signPrescriptionAction`
pub async fn sign_prescription(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<PrescriptionIdRequest>,
) -> ApiResult<Json<PharmacyMutationResponse>> {
    require_pharmacy_mutation(&auth)?;

    let prescription_id =
        require_trimmed(&payload.prescription_id, 128, "prescriptionId is required.")?;
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("prescription", &prescription_id)]).await?;

    let row = tx
        .query_opt(
            r#"SELECT "id", "prescriptionNo", "status"::text
               FROM "Prescription"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)
               FOR UPDATE"#,
            &[&prescription_id, org_id, &auth.accessible_clinic_ids],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_id: String = row.get(0);
    let prescription_no: String = row.get(1);
    let status: String = row.get(2);

    if status != "DRAFT" {
        return Err(ApiError::Conflict(
            "Only draft prescriptions can be signed.",
        ));
    }

    tx.execute(
        r#"UPDATE "Prescription"
           SET "status" = 'SIGNED'::"PrescriptionStatus",
               "signedAt" = $1,
               "updatedAt" = $1
           WHERE "id" = $2
             AND "organizationId" = $3"#,
        &[&now_p, &found_id, org_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "prescription.signed",
            entity_type: "Prescription",
            entity_id: Some(&found_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "prescriptionNo": prescription_no })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(PharmacyMutationResponse {
        ok: true,
        id: found_id,
        code: None,
        prescription_no: Some(prescription_no),
        status: Some("SIGNED".to_owned()),
    }))
}

/// 5. `markPrescriptionPrintedAction`
pub async fn mark_prescription_printed(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<PrescriptionIdRequest>,
) -> ApiResult<Json<PharmacyMutationResponse>> {
    require_pharmacy_mutation(&auth)?;

    let prescription_id =
        require_trimmed(&payload.prescription_id, 128, "prescriptionId is required.")?;
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("prescription", &prescription_id)]).await?;

    let row = tx
        .query_opt(
            r#"SELECT "id", "prescriptionNo", "status"::text
               FROM "Prescription"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)
               FOR UPDATE"#,
            &[&prescription_id, org_id, &auth.accessible_clinic_ids],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_id: String = row.get(0);
    let prescription_no: String = row.get(1);
    let status: String = row.get(2);

    if status != "SIGNED" {
        return Err(ApiError::Conflict(
            "Prescription must be signed before marking printed.",
        ));
    }

    tx.execute(
        r#"UPDATE "Prescription"
           SET "printedAt" = $1,
               "updatedAt" = $1
           WHERE "id" = $2
             AND "organizationId" = $3"#,
        &[&now_p, &found_id, org_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "prescription.printed",
            entity_type: "Prescription",
            entity_id: Some(&found_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "prescriptionNo": prescription_no })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(PharmacyMutationResponse {
        ok: true,
        id: found_id,
        code: None,
        prescription_no: Some(prescription_no),
        status: Some(status),
    }))
}

/// Optional status transition: dispense a signed prescription (`SIGNED` -> `DISPENSED`).
pub async fn dispense_prescription(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<PrescriptionIdRequest>,
) -> ApiResult<Json<PharmacyMutationResponse>> {
    require_pharmacy_mutation(&auth)?;

    let prescription_id =
        require_trimmed(&payload.prescription_id, 128, "prescriptionId is required.")?;
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("prescription", &prescription_id)]).await?;

    let row = tx
        .query_opt(
            r#"SELECT "id", "prescriptionNo", "status"::text
               FROM "Prescription"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)
               FOR UPDATE"#,
            &[&prescription_id, org_id, &auth.accessible_clinic_ids],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_id: String = row.get(0);
    let prescription_no: String = row.get(1);
    let status: String = row.get(2);

    if status != "SIGNED" {
        return Err(ApiError::Conflict(
            "Only signed prescriptions can be dispensed.",
        ));
    }

    tx.execute(
        r#"UPDATE "Prescription"
           SET "status" = 'DISPENSED'::"PrescriptionStatus",
               "updatedAt" = $1
           WHERE "id" = $2
             AND "organizationId" = $3"#,
        &[&now_p, &found_id, org_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "prescription.dispensed",
            entity_type: "Prescription",
            entity_id: Some(&found_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({ "prescriptionNo": prescription_no })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(PharmacyMutationResponse {
        ok: true,
        id: found_id,
        code: None,
        prescription_no: Some(prescription_no),
        status: Some("DISPENSED".to_owned()),
    }))
}

/// Optional status transition: void/cancel a prescription (`DRAFT` | `SIGNED` -> `CANCELLED`).
pub async fn cancel_prescription(
    State(state): State<AppState>,
    auth: AuthContext,
    headers: HeaderMap,
    Json(payload): Json<PrescriptionIdRequest>,
) -> ApiResult<Json<PharmacyMutationResponse>> {
    require_pharmacy_mutation(&auth)?;

    let prescription_id =
        require_trimmed(&payload.prescription_id, 128, "prescriptionId is required.")?;
    let reason = normalize_optional_str(
        payload.reason.as_deref(),
        MAX_TEXT_LEN,
        "reason is too long.",
    )?;
    let org_id = &auth.session.organization_id;
    let actor_id = database_actor_id(&auth.session.user_id);
    let client_ip = extract_client_ip(&headers, state.config.trusted_proxy);
    let now_p = to_utc_primitive(OffsetDateTime::now_utc());

    let mut db = state.pool.get().await?;
    let tx = db.transaction().await?;
    lock_resources_ordered(&tx, &[("prescription", &prescription_id)]).await?;

    let row = tx
        .query_opt(
            r#"SELECT "id", "prescriptionNo", "status"::text
               FROM "Prescription"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "clinicId" = ANY($3)
               FOR UPDATE"#,
            &[&prescription_id, org_id, &auth.accessible_clinic_ids],
        )
        .await?
        .ok_or(ApiError::NotFound)?;

    let found_id: String = row.get(0);
    let prescription_no: String = row.get(1);
    let status: String = row.get(2);

    if matches!(status.as_str(), "DISPENSED" | "CANCELLED") {
        return Err(ApiError::Conflict(
            "Dispensed or already cancelled prescriptions cannot be voided.",
        ));
    }

    tx.execute(
        r#"UPDATE "Prescription"
           SET "status" = 'CANCELLED'::"PrescriptionStatus",
               "cancelledAt" = $1,
               "updatedAt" = $1
           WHERE "id" = $2
             AND "organizationId" = $3"#,
        &[&now_p, &found_id, org_id],
    )
    .await?;

    write_audit_log(
        &tx,
        AuditLogEntry {
            organization_id: org_id,
            actor_id,
            action: "prescription.cancelled",
            entity_type: "Prescription",
            entity_id: Some(&found_id),
            ip_address: client_ip.as_deref(),
            metadata: Some(json!({
                "prescriptionNo": prescription_no,
                "previousStatus": status,
                "reason": reason,
            })),
        },
    )
    .await?;

    tx.commit().await?;

    Ok(Json(PharmacyMutationResponse {
        ok: true,
        id: found_id,
        code: None,
        prescription_no: Some(prescription_no),
        status: Some("CANCELLED".to_owned()),
    }))
}

// ============================================================================
// Internal Helpers: RBAC, Scoping, Sequences, Validation & Formatting
// ============================================================================

fn can_mutate_inventory(auth: &AuthContext) -> bool {
    has_any_role(auth.session.role_context(), MUTABLE_INVENTORY_ROLES)
}

fn require_inventory_mutation(auth: &AuthContext) -> ApiResult<()> {
    auth.require_view(ViewKey::Inventory)?;
    if !can_mutate_inventory(auth) {
        return Err(ApiError::Forbidden);
    }
    Ok(())
}

fn can_mutate_pharmacy(auth: &AuthContext) -> bool {
    has_any_role(auth.session.role_context(), MUTABLE_PHARMACY_ROLES)
}

fn require_pharmacy_mutation(auth: &AuthContext) -> ApiResult<()> {
    auth.require_view(ViewKey::Pharmacy)?;
    if !can_mutate_pharmacy(auth) {
        return Err(ApiError::Forbidden);
    }
    Ok(())
}

fn database_actor_id(user_id: &str) -> Option<&str> {
    if user_id.starts_with("demo-") {
        None
    } else {
        Some(user_id)
    }
}

fn normalize_clinic_id(raw: Option<&str>, auth: &AuthContext) -> ApiResult<Option<String>> {
    let parsed = raw.map(str::trim).unwrap_or("");
    if parsed.is_empty() || parsed == "all" {
        if can_use_all_clinics(auth.session.role_context()) {
            return Ok(None);
        }
        return auth
            .session
            .active_clinic_id
            .clone()
            .map(Some)
            .ok_or(ApiError::Forbidden);
    }

    if auth.accessible_clinic_ids.iter().any(|id| id == parsed) {
        Ok(Some(parsed.to_owned()))
    } else {
        Err(ApiError::Forbidden)
    }
}

fn resolve_inventory_clinic_id(
    auth: &AuthContext,
    primary: Option<&str>,
    secondary: Option<&str>,
) -> Option<String> {
    for candidate in [
        primary,
        secondary,
        auth.session.active_clinic_id.as_deref(),
        auth.accessible_clinic_ids.first().map(String::as_str),
    ] {
        if let Some(id) = candidate.map(str::trim).filter(|s| !s.is_empty()) {
            return Some(id.to_owned());
        }
    }
    None
}

async fn unique_supplier_code(
    tx: &Transaction<'_>,
    org_id: &str,
    code_base: &str,
) -> ApiResult<String> {
    for index in 0..100usize {
        let suffix = if index == 0 {
            String::new()
        } else {
            format!("-{}", index + 1)
        };
        let prefix_max = 18usize.saturating_sub(suffix.len());
        let prefix: String = code_base.chars().take(prefix_max).collect();
        let candidate = format!("{prefix}{suffix}");
        let exists = tx
            .query_opt(
                r#"SELECT "id"
                   FROM "InventorySupplier"
                   WHERE "organizationId" = $1 AND "code" = $2"#,
                &[&org_id, &candidate],
            )
            .await?
            .is_some();
        if !exists {
            return Ok(candidate);
        }
    }
    let tail = generate_id("")?;
    let short_tail: String = tail.chars().take(6).collect();
    let prefix: String = code_base.chars().take(10).collect();
    Ok(format!("{prefix}-{short_tail}"))
}

async fn unique_inventory_item_code(
    tx: &Transaction<'_>,
    org_id: &str,
    code_base: &str,
) -> ApiResult<String> {
    for index in 0..100usize {
        let suffix = if index == 0 {
            String::new()
        } else {
            format!("-{}", index + 1)
        };
        let prefix_max = 32usize.saturating_sub(suffix.len());
        let prefix: String = code_base.chars().take(prefix_max).collect();
        let candidate = format!("{prefix}{suffix}");
        let exists = tx
            .query_opt(
                r#"SELECT "id"
                   FROM "InventoryItem"
                   WHERE "organizationId" = $1 AND "code" = $2"#,
                &[&org_id, &candidate],
            )
            .await?
            .is_some();
        if !exists {
            return Ok(candidate);
        }
    }
    let tail = generate_id("")?;
    let short_tail: String = tail.chars().take(6).collect();
    let prefix: String = code_base.chars().take(24).collect();
    Ok(format!("{prefix}-{short_tail}"))
}

async fn resolve_scoped_supplier(
    tx: &Transaction<'_>,
    org_id: &str,
    supplier_id: Option<&str>,
    supplier_name: Option<&str>,
    now_p: PrimitiveDateTime,
) -> ApiResult<Option<String>> {
    if let Some(sid) = supplier_id {
        let row = tx
            .query_opt(
                r#"SELECT "id"
                   FROM "InventorySupplier"
                   WHERE "id" = $1
                     AND "organizationId" = $2
                     AND "active" = true"#,
                &[&sid, &org_id],
            )
            .await?;
        return Ok(row.map(|r| r.get(0)));
    }

    let Some(name) = supplier_name.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let code_base = supplier_code_base(name);
    let existing = tx
        .query_opt(
            r#"SELECT "id"
               FROM "InventorySupplier"
               WHERE "organizationId" = $1
                 AND "active" = true
                 AND ("code" = $2 OR "name" = $3)
               LIMIT 1"#,
            &[&org_id, &code_base, &name],
        )
        .await?;
    if let Some(row) = existing {
        return Ok(Some(row.get(0)));
    }

    let code = unique_supplier_code(tx, org_id, &code_base).await?;
    let new_id = generate_id("sup_")?;
    tx.execute(
        r#"INSERT INTO "InventorySupplier"
            ("id", "organizationId", "code", "name", "active", "createdAt", "updatedAt")
           VALUES ($1, $2, $3, $4, true, $5, $5)"#,
        &[&new_id, &org_id, &code, &name, &now_p],
    )
    .await?;
    Ok(Some(new_id))
}

async fn resolve_scoped_item_group(
    tx: &Transaction<'_>,
    org_id: &str,
    group_id: Option<&str>,
) -> ApiResult<Option<(String, String)>> {
    let Some(gid) = group_id else {
        return Ok(None);
    };
    let row = tx
        .query_opt(
            r#"SELECT "id", "name"
               FROM "InventoryItemGroup"
               WHERE "id" = $1
                 AND "organizationId" = $2
                 AND "active" = true"#,
            &[&gid, &org_id],
        )
        .await?;
    Ok(row.map(|r| (r.get(0), r.get(1))))
}

async fn resolve_scoped_tags(
    tx: &Transaction<'_>,
    org_id: &str,
    tag_ids: &[String],
) -> ApiResult<Vec<String>> {
    if tag_ids.is_empty() {
        return Ok(Vec::new());
    }
    let rows = tx
        .query(
            r#"SELECT "id"
               FROM "InventoryTag"
               WHERE "id" = ANY($1)
                 AND "organizationId" = $2
                 AND "active" = true"#,
            &[&tag_ids, &org_id],
        )
        .await?;
    Ok(rows.into_iter().map(|r| r.get(0)).collect())
}

async fn sync_inventory_item_tags(
    tx: &Transaction<'_>,
    org_id: &str,
    item_id: &str,
    tag_ids: &[String],
    now_p: PrimitiveDateTime,
) -> ApiResult<()> {
    if tag_ids.is_empty() {
        tx.execute(
            r#"DELETE FROM "InventoryItemTag"
               WHERE "organizationId" = $1
                 AND "itemId" = $2"#,
            &[&org_id, &item_id],
        )
        .await?;
        return Ok(());
    }

    tx.execute(
        r#"DELETE FROM "InventoryItemTag"
           WHERE "organizationId" = $1
             AND "itemId" = $2
             AND NOT ("tagId" = ANY($3))"#,
        &[&org_id, &item_id, &tag_ids],
    )
    .await?;

    for tag_id in tag_ids {
        let link_id = generate_id("iit_")?;
        tx.execute(
            r#"INSERT INTO "InventoryItemTag"
                ("id", "organizationId", "itemId", "tagId", "createdAt")
               VALUES ($1, $2, $3, $4, $5)
               ON CONFLICT ("itemId", "tagId") DO NOTHING"#,
            &[&link_id, &org_id, &item_id, tag_id, &now_p],
        )
        .await?;
    }
    Ok(())
}

async fn next_purchase_order_no(
    tx: &Transaction<'_>,
    org_id: &str,
    year: i32,
) -> ApiResult<String> {
    let prefix = format!("PO-{year}-");
    let count: i64 = tx
        .query_one(
            r#"SELECT COUNT(*) FROM "PurchaseOrder" WHERE "organizationId" = $1"#,
            &[&org_id],
        )
        .await?
        .get(0);

    let mut next_seq = count.saturating_add(1);
    loop {
        let candidate = format!("{prefix}{next_seq:05}");
        let exists = tx
            .query_opt(
                r#"SELECT "id"
                   FROM "PurchaseOrder"
                   WHERE "organizationId" = $1 AND "poNo" = $2"#,
                &[&org_id, &candidate],
            )
            .await?
            .is_some();
        if !exists {
            return Ok(candidate);
        }
        next_seq = next_seq.saturating_add(1);
    }
}

async fn next_global_prescription_no(tx: &Transaction<'_>, year: i32) -> ApiResult<String> {
    let lock_key = format!("RX:{year}");
    lock_resources_ordered(tx, &[("global_document_sequence", &lock_key)]).await?;

    let prefix = format!("RX-{year}-");
    let existing = tx
        .query_opt(
            r#"SELECT "currentValue"
               FROM "GlobalDocumentSequence"
               WHERE "type" = 'RX' AND "year" = $1"#,
            &[&year],
        )
        .await?;

    let mut seed: i32 = 0;
    if existing.is_none() {
        let like_pattern = format!("{prefix}%");
        let existing_rows = tx
            .query(
                r#"SELECT "prescriptionNo"
                   FROM "Prescription"
                   WHERE "prescriptionNo" LIKE $1"#,
                &[&like_pattern],
            )
            .await?;
        for row in existing_rows {
            let num: String = row.get(0);
            if let Some(suffix) = num.strip_prefix(&prefix)
                && !suffix.is_empty()
                && suffix.bytes().all(|b| b.is_ascii_digit())
                && let Ok(parsed) = suffix.parse::<i32>()
            {
                seed = seed.max(parsed);
            }
        }
    }

    let initial_next = seed.saturating_add(1);
    let row = tx
        .query_one(
            r#"INSERT INTO "GlobalDocumentSequence" ("type", "year", "currentValue")
               VALUES ('RX', $1, $2)
               ON CONFLICT ("type", "year") DO UPDATE
                 SET "currentValue" = "GlobalDocumentSequence"."currentValue" + 1
               RETURNING "currentValue""#,
            &[&year, &initial_next],
        )
        .await?;
    let current_value: i32 = row.get(0);
    Ok(format!("{prefix}{current_value:06}"))
}

struct ResolvedTemplateItem {
    medication_id: Option<String>,
    drug_name: String,
    sig: String,
    quantity: Option<String>,
    refills: i32,
    duration_days: Option<i32>,
    instructions: Option<String>,
}

struct MedCatalogRef {
    id: String,
    generic_name: String,
    brand_name: Option<String>,
    strength: Option<String>,
}

async fn resolve_template_items(
    tx: &Transaction<'_>,
    org_id: &str,
    raw_items: Vec<PrescriptionTemplateItemInput>,
) -> ApiResult<Vec<ResolvedTemplateItem>> {
    let mut resolved = Vec::new();
    let mut cached_meds: Option<Vec<MedCatalogRef>> = None;

    for raw in raw_items {
        let sig = raw.sig.as_deref().map(str::trim).unwrap_or("");
        if sig.is_empty() {
            continue;
        }
        if sig.chars().count() > MAX_TEXT_LEN {
            return Err(ApiError::BadRequest("Medication sig is too long."));
        }

        let mut med_id = normalize_optional_str(
            raw.medication_id.as_deref(),
            128,
            "medicationId is too long.",
        )?;
        let manual_drug_name = normalize_optional_str(
            raw.drug_name.as_deref(),
            MAX_NAME_LEN,
            "drugName is too long.",
        )?;

        let mut matched_med: Option<MedCatalogRef> = None;
        if let Some(ref mid) = med_id
            && let Some(mrow) = tx
                .query_opt(
                    r#"SELECT "id", "genericName", "brandName", "strength"
                       FROM "MedicationCatalogItem"
                       WHERE "id" = $1
                         AND "organizationId" = $2
                         AND "active" = true"#,
                    &[mid, &org_id],
                )
                .await?
        {
            matched_med = Some(MedCatalogRef {
                id: mrow.get(0),
                generic_name: mrow.get(1),
                brand_name: mrow.get(2),
                strength: mrow.get(3),
            });
        }

        if matched_med.is_none()
            && let Some(ref manual_name) = manual_drug_name
        {
            if cached_meds.is_none() {
                let rows = tx
                    .query(
                        r#"SELECT "id", "genericName", "brandName", "strength"
                           FROM "MedicationCatalogItem"
                           WHERE "organizationId" = $1
                             AND "active" = true"#,
                        &[&org_id],
                    )
                    .await?;
                let list: Vec<MedCatalogRef> = rows
                    .into_iter()
                    .map(|r| MedCatalogRef {
                        id: r.get(0),
                        generic_name: r.get(1),
                        brand_name: r.get(2),
                        strength: r.get(3),
                    })
                    .collect();
                cached_meds = Some(list);
            }

            if let Some(found) = cached_meds.as_deref().and_then(|candidates| {
                candidates.iter().find(|c| {
                    display_medication_name(
                        &c.generic_name,
                        c.brand_name.as_deref(),
                        c.strength.as_deref(),
                    ) == *manual_name
                })
            }) {
                med_id = Some(found.id.clone());
                matched_med = Some(MedCatalogRef {
                    id: found.id.clone(),
                    generic_name: found.generic_name.clone(),
                    brand_name: found.brand_name.clone(),
                    strength: found.strength.clone(),
                });
            } else {
                med_id = None;
            }
        }

        let drug_name = manual_drug_name.or_else(|| {
            matched_med.as_ref().map(|m| {
                display_medication_name(
                    &m.generic_name,
                    m.brand_name.as_deref(),
                    m.strength.as_deref(),
                )
            })
        });
        let Some(drug_name) = drug_name.filter(|s| !s.is_empty()) else {
            continue;
        };

        let quantity =
            normalize_optional_str(raw.quantity.as_deref(), 120, "quantity is too long.")?;
        let refills = parse_optional_non_negative_int(raw.refills.as_ref()).unwrap_or(0);
        let duration_days = parse_optional_non_negative_int(raw.duration_days.as_ref());
        let instructions = normalize_optional_str(
            raw.instructions.as_deref(),
            MAX_TEXT_LEN,
            "instructions is too long.",
        )?;

        resolved.push(ResolvedTemplateItem {
            medication_id: med_id,
            drug_name,
            sig: sig.to_owned(),
            quantity,
            refills,
            duration_days,
            instructions,
        });
    }

    Ok(resolved)
}

#[derive(Debug, Clone)]
pub(crate) struct ResolvedPrescriptionItem {
    pub medication_id: Option<String>,
    pub drug_name: String,
    pub strength: Option<String>,
    pub sig: String,
    pub quantity: Option<String>,
    pub refills: i32,
    pub duration_days: Option<i32>,
    pub instructions: Option<String>,
}

async fn resolve_prescription_items(
    tx: &Transaction<'_>,
    org_id: &str,
    raw_items: Vec<PrescriptionItemInput>,
) -> ApiResult<Vec<ResolvedPrescriptionItem>> {
    let mut items = Vec::new();

    for raw in raw_items {
        let medication_id = normalize_optional_str(
            raw.medication_id.as_deref(),
            128,
            "medicationId is too long.",
        )?;
        let manual_drug_name = normalize_optional_str(
            raw.drug_name.as_deref(),
            MAX_NAME_LEN,
            "drugName is too long.",
        )?;
        let manual_sig =
            normalize_optional_str(raw.sig.as_deref(), MAX_TEXT_LEN, "sig is too long.")?;
        let dose = normalize_optional_str(raw.dose.as_deref(), 120, "dose is too long.")?;
        let route = normalize_optional_str(raw.route.as_deref(), 120, "route is too long.")?;
        let frequency =
            normalize_optional_str(raw.frequency.as_deref(), 120, "frequency is too long.")?;
        let quantity =
            normalize_optional_str(raw.quantity.as_deref(), 120, "quantity is too long.")?;
        let instructions = normalize_optional_str(
            raw.instructions.as_deref(),
            MAX_TEXT_LEN,
            "instructions is too long.",
        )?;
        let duration_days = parse_optional_non_negative_int(raw.duration_days.as_ref());
        let refills = parse_optional_non_negative_int(raw.refills.as_ref()).unwrap_or(0);

        let has_any_input = medication_id.is_some()
            || manual_drug_name.is_some()
            || manual_sig.is_some()
            || dose.is_some()
            || route.is_some()
            || frequency.is_some()
            || quantity.is_some()
            || instructions.is_some();

        if !has_any_input {
            continue;
        }

        let medication = if let Some(ref mid) = medication_id {
            tx.query_opt(
                r#"SELECT "id", "genericName", "brandName", "strength", "defaultSig"
                   FROM "MedicationCatalogItem"
                   WHERE "id" = $1
                     AND "organizationId" = $2
                     AND "active" = true"#,
                &[mid, &org_id],
            )
            .await?
        } else {
            None
        };

        // Reject cross-org or nonexistent medicationId when explicitly provided.
        if medication_id.is_some() && medication.is_none() {
            return Err(ApiError::NotFound);
        }

        let med_strength = medication
            .as_ref()
            .and_then(|r| r.get::<_, Option<String>>(3));
        let med_default_sig = medication
            .as_ref()
            .and_then(|r| r.get::<_, Option<String>>(4));

        let drug_name = manual_drug_name.or_else(|| {
            medication.as_ref().map(|r| {
                let g: String = r.get(1);
                let b: Option<String> = r.get(2);
                let s: Option<String> = r.get(3);
                display_medication_name(&g, b.as_deref(), s.as_deref())
            })
        });

        let sig = manual_sig
            .or_else(|| {
                compose_prescription_sig(
                    dose.as_deref(),
                    route.as_deref(),
                    frequency.as_deref(),
                    duration_days,
                )
            })
            .or(med_default_sig);

        let Some(drug_name) = drug_name.filter(|s| !s.is_empty()) else {
            return Err(ApiError::BadRequest(
                "Each prescription item must have a valid drugName.",
            ));
        };
        let Some(sig) = sig.filter(|s| !s.is_empty()) else {
            return Err(ApiError::BadRequest(
                "Each prescription item must have valid directions (sig).",
            ));
        };

        let strength = med_strength.or(normalize_optional_str(
            raw.strength.as_deref(),
            120,
            "strength is too long.",
        )?);

        items.push(ResolvedPrescriptionItem {
            medication_id,
            drug_name,
            strength,
            sig,
            quantity,
            refills,
            duration_days,
            instructions,
        });
    }

    Ok(items)
}

pub(crate) fn validate_prescription_items(items: &[ResolvedPrescriptionItem]) -> ApiResult<()> {
    if items.is_empty() {
        return Err(ApiError::BadRequest(
            "Prescription must include at least one medication item.",
        ));
    }

    let mut seen: HashSet<String> = HashSet::new();
    for item in items {
        if item.drug_name.trim().is_empty() || item.sig.trim().is_empty() {
            return Err(ApiError::BadRequest(
                "Each prescription item requires both drugName and sig.",
            ));
        }
        let key = item
            .medication_id
            .as_deref()
            .unwrap_or(&item.drug_name)
            .trim()
            .to_lowercase();
        if !key.is_empty() && !seen.insert(key) {
            return Err(ApiError::Conflict(
                "Duplicate medication items are not allowed in the same prescription.",
            ));
        }
    }

    Ok(())
}

// ============================================================================
// Pure Domain Helpers (Stock Invariants, Parsing, Diacritics, Formatting)
// ============================================================================

pub fn parse_movement_type(raw: &str) -> ApiResult<&'static str> {
    let trimmed = raw.trim();
    MOVEMENT_TYPES
        .iter()
        .copied()
        .find(|&allowed| allowed == trimmed)
        .ok_or(ApiError::BadRequest("Invalid inventory movement type."))
}

pub fn parse_asset_status(raw: &str) -> ApiResult<&'static str> {
    let trimmed = raw.trim();
    ASSET_STATUSES
        .iter()
        .copied()
        .find(|&allowed| allowed == trimmed)
        .ok_or(ApiError::BadRequest("Invalid equipment asset status."))
}

fn normalize_asset_status_or_active(status: &str) -> &'static str {
    match status {
        "MAINTENANCE" => "MAINTENANCE",
        "RETIRED" => "RETIRED",
        "LOST" => "LOST",
        _ => "ACTIVE",
    }
}

pub fn signed_movement_quantity(movement_type: &str, quantity: f64) -> f64 {
    match movement_type {
        "PURCHASE" | "TRANSFER_IN" | "RETURN" => quantity,
        "ADJUSTMENT" => 0.0,
        _ => -quantity,
    }
}

/// Computes `(signed_delta, next_on_hand)` enforcing the non-negative stock invariant.
pub fn compute_next_stock_quantity(
    current_on_hand: f64,
    movement_type: &str,
    quantity: f64,
) -> ApiResult<(f64, f64)> {
    if !quantity.is_finite() || quantity <= 0.0 || quantity > MAX_DECIMAL_VALUE {
        return Err(ApiError::BadRequest(
            "Movement quantity must be a positive finite number.",
        ));
    }
    let validated_type = parse_movement_type(movement_type)?;
    let qty_rounded = round_2(quantity);
    let delta = signed_movement_quantity(validated_type, qty_rounded);
    let next = round_2(current_on_hand + delta);
    if next < 0.0 {
        return Err(ApiError::Conflict(
            "Insufficient stock: movement would result in negative inventory.",
        ));
    }
    if next > MAX_DECIMAL_VALUE {
        return Err(ApiError::BadRequest(
            "Resulting stock quantity exceeds maximum allowed value.",
        ));
    }
    Ok((delta, next))
}

pub fn display_medication_name(
    generic_name: &str,
    brand_name: Option<&str>,
    strength: Option<&str>,
) -> String {
    let strength_part = strength
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!(" {s}"))
        .unwrap_or_default();
    let generic = generic_name.trim();
    let brand = brand_name.map(str::trim).filter(|s| !s.is_empty());
    let lower_generic = generic.to_lowercase();
    let is_combination = generic.contains('+')
        || generic.contains('/')
        || lower_generic.contains("clavulanic")
        || lower_generic.contains("clavulanate")
        || lower_generic.contains("phối hợp");

    if let Some(brand) = brand {
        if is_combination {
            return format!("{brand}{strength_part}");
        }
        return format!("{generic}{strength_part} ({brand})");
    }

    format!("{generic}{strength_part}")
}

pub fn compose_prescription_sig(
    dose: Option<&str>,
    route: Option<&str>,
    frequency: Option<&str>,
    duration_days: Option<i32>,
) -> Option<String> {
    let parts: Vec<&str> = [route, dose, frequency]
        .into_iter()
        .flatten()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let joined = parts.join(" - ");
    let valid_days = duration_days.filter(|&d| d > 0);

    match (joined.is_empty(), valid_days) {
        (true, None) => None,
        (false, Some(days)) => Some(format!("{joined}. Dùng trong {days} ngày.")),
        (true, Some(days)) => Some(format!("Dùng trong {days} ngày.")),
        (false, None) => Some(joined),
    }
}

fn merge_prescription_directions(sig: &str, instructions: Option<&str>) -> String {
    let clean_sig = sig.trim();
    let clean_instructions = instructions.map(str::trim).unwrap_or("");
    if clean_instructions.is_empty() || clean_sig == clean_instructions {
        clean_sig.to_owned()
    } else {
        format!("{clean_sig}\n{clean_instructions}")
    }
}

fn dedupe_template_items(
    items: Vec<PrescriptionTemplateItemSummary>,
) -> Vec<PrescriptionTemplateItemSummary> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut result = Vec::with_capacity(items.len());
    for item in items {
        let med_or_drug = item
            .medication_id
            .as_deref()
            .map(str::to_owned)
            .unwrap_or_else(|| item.drug_name.trim().to_lowercase());
        let key = format!(
            "{}|{}|{}|{}",
            med_or_drug,
            item.quantity.as_deref().unwrap_or("").trim().to_lowercase(),
            item.sig.trim().to_lowercase(),
            item.instructions
                .as_deref()
                .unwrap_or("")
                .trim()
                .to_lowercase(),
        );
        if seen.insert(key) {
            result.push(item);
        }
    }
    result
}

pub fn supplier_code_base(value: &str) -> String {
    let code = normalized_code(value, 18);
    if code.is_empty() {
        "NCC".to_owned()
    } else {
        code
    }
}

pub fn normalized_code(value: &str, max_len: usize) -> String {
    let stripped = strip_vietnamese_diacritics(value);
    let mut out = String::new();
    let mut prev_dash = true;

    for ch in stripped.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_uppercase());
            prev_dash = false;
        } else if !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }

    let trimmed = out.trim_matches('-');
    let truncated: String = trimmed.chars().take(max_len).collect();
    truncated.trim_end_matches('-').to_owned()
}

fn strip_vietnamese_diacritics(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        // Skip Unicode combining diacritical marks (NFD form).
        if ('\u{0300}'..='\u{036F}').contains(&ch) {
            continue;
        }
        let mapped = match ch {
            'à' | 'á' | 'ạ' | 'ả' | 'ã' | 'â' | 'ầ' | 'ấ' | 'ậ' | 'ẩ' | 'ẫ' | 'ă' | 'ằ' | 'ắ'
            | 'ặ' | 'ẳ' | 'ẵ' => 'a',
            'À' | 'Á' | 'Ạ' | 'Ả' | 'Ã' | 'Â' | 'Ầ' | 'Ấ' | 'Ậ' | 'Ẩ' | 'Ẫ' | 'Ă' | 'Ằ' | 'Ắ'
            | 'Ặ' | 'Ẳ' | 'Ẵ' => 'A',
            'è' | 'é' | 'ẹ' | 'ẻ' | 'ẽ' | 'ê' | 'ề' | 'ế' | 'ệ' | 'ể' | 'ễ' => {
                'e'
            }
            'È' | 'É' | 'Ẹ' | 'Ẻ' | 'Ẽ' | 'Ê' | 'Ề' | 'Ế' | 'Ệ' | 'Ể' | 'Ễ' => {
                'E'
            }
            'ì' | 'í' | 'ị' | 'ỉ' | 'ĩ' => 'i',
            'Ì' | 'Í' | 'Ị' | 'Ỉ' | 'Ĩ' => 'I',
            'ò' | 'ó' | 'ọ' | 'ỏ' | 'õ' | 'ô' | 'ồ' | 'ố' | 'ộ' | 'ổ' | 'ỗ' | 'ơ' | 'ờ' | 'ớ'
            | 'ợ' | 'ở' | 'ỡ' => 'o',
            'Ò' | 'Ó' | 'Ọ' | 'Ỏ' | 'Õ' | 'Ô' | 'Ồ' | 'Ố' | 'Ộ' | 'Ổ' | 'Ỗ' | 'Ơ' | 'Ờ' | 'Ớ'
            | 'Ợ' | 'Ở' | 'Ỡ' => 'O',
            'ù' | 'ú' | 'ụ' | 'ủ' | 'ũ' | 'ư' | 'ừ' | 'ứ' | 'ự' | 'ử' | 'ữ' => {
                'u'
            }
            'Ù' | 'Ú' | 'Ụ' | 'Ủ' | 'Ũ' | 'Ư' | 'Ừ' | 'Ứ' | 'Ự' | 'Ử' | 'Ữ' => {
                'U'
            }
            'ỳ' | 'ý' | 'ỵ' | 'ỷ' | 'ỹ' => 'y',
            'Ỳ' | 'Ý' | 'Ỵ' | 'Ỷ' | 'Ỹ' => 'Y',
            'đ' => 'd',
            'Đ' => 'D',
            other => other,
        };
        out.push(mapped);
    }
    out
}

fn require_trimmed(value: &str, max_len: usize, empty_msg: &'static str) -> ApiResult<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(ApiError::BadRequest(empty_msg));
    }
    if trimmed.chars().count() > max_len {
        return Err(ApiError::BadRequest("Input field exceeds maximum length."));
    }
    Ok(trimmed.to_owned())
}

fn normalize_optional_str(
    value: Option<&str>,
    max_len: usize,
    too_long_msg: &'static str,
) -> ApiResult<Option<String>> {
    let Some(raw) = value else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > max_len {
        return Err(ApiError::BadRequest(too_long_msg));
    }
    Ok(Some(trimmed.to_owned()))
}

fn dedupe_non_empty_ids(ids: Vec<String>) -> Vec<String> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for id in ids {
        let trimmed = id.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_owned()) {
            out.push(trimmed.to_owned());
        }
    }
    out
}

fn normalize_string_list(input: Option<FlexibleStringList>) -> Vec<String> {
    match input {
        None => Vec::new(),
        Some(FlexibleStringList::List(items)) => items
            .into_iter()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect(),
        Some(FlexibleStringList::Text(text)) => text
            .split(['\n', ','])
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect(),
    }
}

fn parse_flexible_bool(input: Option<&FlexibleBool>) -> bool {
    match input {
        None => false,
        Some(FlexibleBool::Bool(b)) => *b,
        Some(FlexibleBool::String(s)) => {
            matches!(
                s.trim().to_lowercase().as_str(),
                "on" | "true" | "1" | "yes"
            )
        }
    }
}

pub fn parse_flexible_number_value(input: &FlexibleNumber) -> Option<f64> {
    match input {
        FlexibleNumber::Number(n) => {
            if n.is_finite() {
                Some(*n)
            } else {
                None
            }
        }
        FlexibleNumber::String(raw) => parse_money_or_decimal_text(raw),
    }
}

fn parse_money_or_decimal_text(raw: &str) -> Option<f64> {
    let compact: String = raw
        .trim()
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let cleaned = compact
        .strip_suffix("vnd")
        .or_else(|| compact.strip_suffix('₫'))
        .or_else(|| compact.strip_suffix('đ'))
        .unwrap_or(&compact);
    if cleaned.is_empty() {
        return None;
    }

    let suffixes: &[(&str, f64)] = &[
        ("nghin", 1_000.0),
        ("ngan", 1_000.0),
        ("ngàn", 1_000.0),
        ("trieu", 1_000_000.0),
        ("triệu", 1_000_000.0),
        ("tr", 1_000_000.0),
        ("ty", 1_000_000_000.0),
        ("tỷ", 1_000_000_000.0),
        ("k", 1_000.0),
        ("m", 1_000_000.0),
    ];

    for &(suffix, mult) in suffixes {
        if let Some(num_part) = cleaned.strip_suffix(suffix)
            && !num_part.is_empty()
            && let Ok(val) = num_part.replace(',', ".").parse::<f64>()
            && val.is_finite()
        {
            return Some((val * mult).round());
        }
    }

    // Standard decimal or grouped integer (e.g. "1.500.000", "1,500,000", "12.5")
    if is_thousand_grouped(cleaned, '.') || is_thousand_grouped(cleaned, ',') {
        let stripped: String = cleaned.chars().filter(|&c| c != '.' && c != ',').collect();
        return stripped.parse::<f64>().ok().filter(|v| v.is_finite());
    }

    cleaned
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

fn is_thousand_grouped(s: &str, sep: char) -> bool {
    if !s.contains(sep) {
        return false;
    }
    let parts: Vec<&str> = s.split(sep).collect();
    if parts.len() < 2 {
        return false;
    }
    let Some((first, rest)) = parts.split_first() else {
        return false;
    };
    if first.is_empty() || first.len() > 3 || !first.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    rest.iter()
        .all(|p| p.len() == 3 && p.bytes().all(|b| b.is_ascii_digit()))
}

fn parse_positive_decimal(input: &FlexibleNumber, msg: &'static str) -> ApiResult<f64> {
    let val = parse_flexible_number_value(input).ok_or(ApiError::BadRequest(msg))?;
    if !val.is_finite() || val <= 0.0 || val > MAX_DECIMAL_VALUE {
        return Err(ApiError::BadRequest(msg));
    }
    Ok(round_2(val))
}

fn parse_non_negative_decimal(input: &FlexibleNumber, msg: &'static str) -> ApiResult<f64> {
    let val = parse_flexible_number_value(input).ok_or(ApiError::BadRequest(msg))?;
    if !val.is_finite() || val < 0.0 || val > MAX_DECIMAL_VALUE {
        return Err(ApiError::BadRequest(msg));
    }
    Ok(round_2(val))
}

fn parse_optional_non_negative_decimal(
    input: Option<&FlexibleNumber>,
    msg: &'static str,
) -> ApiResult<Option<f64>> {
    match input {
        None => Ok(None),
        Some(FlexibleNumber::String(s)) if s.trim().is_empty() => Ok(None),
        Some(other) => Ok(Some(parse_non_negative_decimal(other, msg)?)),
    }
}

fn parse_optional_non_negative_int(input: Option<&FlexibleNumber>) -> Option<i32> {
    let val = match input? {
        FlexibleNumber::Number(n) if n.is_finite() && *n >= 0.0 => n.trunc(),
        FlexibleNumber::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return None;
            }
            let parsed = trimmed.parse::<i32>().ok()?;
            return (parsed >= 0).then_some(parsed);
        }
        _ => return None,
    };
    if val > f64::from(i32::MAX) {
        return None;
    }
    #[allow(clippy::cast_possible_truncation)]
    Some(val as i32)
}

fn parse_optional_date_vietnam(raw: Option<&str>) -> ApiResult<Option<OffsetDateTime>> {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let date_part = s.get(..10).unwrap_or(s);
    let mut parts = date_part.split('-');
    let (Some(y), Some(m), Some(d), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(ApiError::BadRequest(
            "Invalid date format (expected YYYY-MM-DD).",
        ));
    };
    if y.len() != 4 || m.len() != 2 || d.len() != 2 {
        return Err(ApiError::BadRequest(
            "Invalid date format (expected YYYY-MM-DD).",
        ));
    }
    let year: i32 = y
        .parse()
        .map_err(|_| ApiError::BadRequest("Invalid date year."))?;
    let month_u8: u8 = m
        .parse()
        .map_err(|_| ApiError::BadRequest("Invalid date month."))?;
    let day: u8 = d
        .parse()
        .map_err(|_| ApiError::BadRequest("Invalid date day."))?;
    let month =
        Month::try_from(month_u8).map_err(|_| ApiError::BadRequest("Invalid date month."))?;
    let date = Date::from_calendar_date(year, month, day)
        .map_err(|_| ApiError::BadRequest("Invalid calendar date."))?;
    let vn_dt = PrimitiveDateTime::new(date, time!(00:00:00)).assume_offset(offset!(+7));
    Ok(Some(vn_dt.to_offset(UtcOffset::UTC)))
}

fn round_2(val: f64) -> f64 {
    (val * 100.0).round() / 100.0
}

fn format_decimal_2(val: f64) -> String {
    format!("{:.2}", round_2(val))
}

fn map_unique_violation(err: tokio_postgres::Error, conflict_msg: &'static str) -> ApiError {
    if err.code() == Some(&SqlState::UNIQUE_VIOLATION) {
        ApiError::Conflict(conflict_msg)
    } else {
        ApiError::from(err)
    }
}

fn format_vietnam_date_short(dt: OffsetDateTime) -> String {
    let vn = dt.to_offset(offset!(+7));
    format!(
        "{}/{}/{:02}",
        vn.day(),
        u8::from(vn.month()),
        vn.year().rem_euclid(100)
    )
}

fn format_vietnam_date_ddmmyyyy(dt: OffsetDateTime) -> String {
    let vn = dt.to_offset(offset!(+7));
    format!(
        "{:02}/{:02}/{:04}",
        vn.day(),
        u8::from(vn.month()),
        vn.year()
    )
}

fn format_vietnam_datetime_short(dt: OffsetDateTime) -> String {
    let vn = dt.to_offset(offset!(+7));
    format!(
        "{:02}:{:02} {}/{}/{:02}",
        vn.hour(),
        vn.minute(),
        vn.day(),
        u8::from(vn.month()),
        vn.year().rem_euclid(100)
    )
}

fn format_utc_date_iso(dt: OffsetDateTime) -> String {
    let utc = dt.to_offset(UtcOffset::UTC);
    format!(
        "{:04}-{:02}-{:02}",
        utc.year(),
        u8::from(utc.month()),
        utc.day()
    )
}

fn format_iso_utc(dt: OffsetDateTime) -> String {
    let utc = dt.to_offset(UtcOffset::UTC);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        utc.year(),
        u8::from(utc.month()),
        utc.day(),
        utc.hour(),
        utc.minute(),
        utc.second(),
        utc.millisecond()
    )
}

fn age_from_date(dob: OffsetDateTime, now: OffsetDateTime) -> i32 {
    let dob_vn = dob.to_offset(offset!(+7));
    let now_vn = now.to_offset(offset!(+7));
    let mut age = now_vn.year() - dob_vn.year();
    let m_now = u8::from(now_vn.month());
    let m_dob = u8::from(dob_vn.month());
    if m_now < m_dob || (m_now == m_dob && now_vn.day() < dob_vn.day()) {
        age -= 1;
    }
    age.max(0)
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn stock_movement_validation_and_non_negative_invariant() {
        // Stock-in types increase stock
        let (delta, next) = compute_next_stock_quantity(10.0, "PURCHASE", 5.5).unwrap();
        assert_eq!(delta, 5.5);
        assert_eq!(next, 15.5);

        let (delta_ret, next_ret) = compute_next_stock_quantity(2.0, "RETURN", 3.0).unwrap();
        assert_eq!(delta_ret, 3.0);
        assert_eq!(next_ret, 5.0);

        // ADJUSTMENT records movement with zero delta (exact TS parity)
        let (delta_adj, next_adj) = compute_next_stock_quantity(8.0, "ADJUSTMENT", 4.0).unwrap();
        assert_eq!(delta_adj, 0.0);
        assert_eq!(next_adj, 8.0);

        // Stock-out to exact zero succeeds
        let (delta_out, next_out) = compute_next_stock_quantity(5.0, "CONSUMPTION", 5.0).unwrap();
        assert_eq!(delta_out, -5.0);
        assert_eq!(next_out, 0.0);

        // Stock-out below zero is rejected with Conflict
        let err = compute_next_stock_quantity(5.0, "CONSUMPTION", 5.01).unwrap_err();
        assert!(matches!(err, ApiError::Conflict(_)));

        let waste_err = compute_next_stock_quantity(0.0, "WASTE", 1.0).unwrap_err();
        assert!(matches!(waste_err, ApiError::Conflict(_)));

        // Non-positive or invalid movement type rejected with BadRequest
        assert!(matches!(
            compute_next_stock_quantity(10.0, "PURCHASE", 0.0),
            Err(ApiError::BadRequest(_))
        ));
        assert!(matches!(
            compute_next_stock_quantity(10.0, "PURCHASE", -2.0),
            Err(ApiError::BadRequest(_))
        ));
        assert!(matches!(
            compute_next_stock_quantity(10.0, "UNKNOWN", 1.0),
            Err(ApiError::BadRequest(_))
        ));
    }

    #[test]
    fn prescription_validation_rejects_empty_missing_and_duplicates() {
        assert!(matches!(
            validate_prescription_items(&[]),
            Err(ApiError::BadRequest(_))
        ));

        let item = ResolvedPrescriptionItem {
            medication_id: Some("med_1".to_owned()),
            drug_name: "Paracetamol 500mg".to_owned(),
            strength: Some("500mg".to_owned()),
            sig: "Uống 1 viên mỗi 6 giờ".to_owned(),
            quantity: Some("12 viên".to_owned()),
            refills: 0,
            duration_days: Some(3),
            instructions: None,
        };
        assert!(validate_prescription_items(std::slice::from_ref(&item)).is_ok());

        // Duplicate medicationId rejected with Conflict
        assert!(matches!(
            validate_prescription_items(&[item.clone(), item]),
            Err(ApiError::Conflict(_))
        ));

        // Duplicate manual drugName (case-insensitive) rejected with Conflict
        let manual_a = ResolvedPrescriptionItem {
            medication_id: None,
            drug_name: "Amoxicillin 500mg".to_owned(),
            strength: Some("500mg".to_owned()),
            sig: "Uống 1 viên mỗi 8 giờ".to_owned(),
            quantity: None,
            refills: 0,
            duration_days: None,
            instructions: None,
        };
        let manual_b = ResolvedPrescriptionItem {
            drug_name: "  amoxicillin 500mg  ".to_owned(),
            ..manual_a.clone()
        };
        assert!(matches!(
            validate_prescription_items(&[manual_a, manual_b]),
            Err(ApiError::Conflict(_))
        ));
    }

    #[test]
    fn medication_display_and_sig_composition_match_ts() {
        assert_eq!(
            display_medication_name("Paracetamol", Some("Efferalgan"), Some("500mg")),
            "Paracetamol 500mg (Efferalgan)"
        );
        assert_eq!(
            display_medication_name(
                "Amoxicillin + Acid clavulanic",
                Some("Augmentin"),
                Some("625mg")
            ),
            "Augmentin 625mg"
        );
        assert_eq!(
            display_medication_name("Metronidazole", None, Some("250mg")),
            "Metronidazole 250mg"
        );

        assert_eq!(
            compose_prescription_sig(Some("1 viên"), Some("Uống"), Some("Mỗi 8 giờ"), Some(5)),
            Some("Uống - 1 viên - Mỗi 8 giờ. Dùng trong 5 ngày.".to_owned())
        );
        assert_eq!(
            compose_prescription_sig(None, None, None, Some(3)),
            Some("Dùng trong 3 ngày.".to_owned())
        );
        assert_eq!(compose_prescription_sig(None, None, None, None), None);
    }

    #[test]
    fn vietnamese_code_normalization_and_money_parsing() {
        assert_eq!(normalized_code("Vật tư tiêu hao", 32), "VAT-TU-TIEU-HAO");
        assert_eq!(
            supplier_code_base("Công ty Dược phẩm Sài Gòn"),
            "CONG-TY-DUOC-PHAM"
        );
        assert_eq!(supplier_code_base("   "), "NCC");

        assert_eq!(parse_money_or_decimal_text("500k"), Some(500_000.0));
        assert_eq!(parse_money_or_decimal_text("1.500.000"), Some(1_500_000.0));
        assert_eq!(parse_money_or_decimal_text("12.5"), Some(12.5));
    }

    #[test]
    fn workspaces_serialize_exact_camel_case_fields() {
        let inv = InventoryWorkspace {
            source: "database",
            can_mutate: true,
            message: None,
            clinics: Vec::new(),
            suppliers: Vec::new(),
            item_groups: Vec::new(),
            tags: Vec::new(),
            items: Vec::new(),
            movements: vec![InventoryMovementSummary {
                id: "m1".to_owned(),
                clinic_id: Some("c1".to_owned()),
                item_id: "i1".to_owned(),
                item_name: "Gạc".to_owned(),
                performed_by_name: Some("Admin".to_owned()),
                movement_type: "PURCHASE".to_owned(),
                quantity: 10.0,
                unit_cost: Some(50_000.0),
                reference_type: None,
                reference_id: None,
                note: None,
                created_at: "09:00 1/1/26".to_owned(),
            }],
            lots: Vec::new(),
            purchase_orders: Vec::new(),
            equipment_assets: Vec::new(),
            maintenance_tasks: Vec::new(),
        };
        let iv = serde_json::to_value(&inv).unwrap();
        assert_eq!(iv["canMutate"], true);
        assert!(iv["itemGroups"].is_array());
        assert!(iv["purchaseOrders"].is_array());
        assert!(iv["equipmentAssets"].is_array());
        assert!(iv["maintenanceTasks"].is_array());
        assert_eq!(iv["movements"][0]["type"], "PURCHASE");
        assert!(iv["movements"][0].get("movementType").is_none());

        let pharm = PharmacyWorkspace {
            source: "database",
            can_mutate: false,
            message: None,
            patients: Vec::new(),
            medications: Vec::new(),
            templates: Vec::new(),
            prescriptions: Vec::new(),
        };
        let pv = serde_json::to_value(&pharm).unwrap();
        assert_eq!(pv["source"], "database");
        assert_eq!(pv["canMutate"], false);
        assert!(pv["medications"].is_array());
        assert!(pv["templates"].is_array());
        assert!(pv["prescriptions"].is_array());
    }
}
