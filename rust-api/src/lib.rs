pub mod config;
pub mod db;
pub mod error;
pub mod permissions;
pub mod routes;
pub mod security;
pub mod session;
pub mod static_ui;

use crate::config::AppConfig;
use crate::error::ApiError;
use crate::security::{
    LoginRateLimiter, is_mutating_method, security_headers_middleware, verify_same_origin,
};
use axum::Router;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use deadpool_postgres::Pool;
use std::sync::Arc;
use tower_http::limit::RequestBodyLimitLayer;

const MAX_REQUEST_BODY_BYTES: usize = 2 * 1024 * 1024;
const MAX_UPLOAD_BODY_BYTES: usize = 105 * 1024 * 1024;

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<AppConfig>,
    pub pool: Pool,
    pub rate_limiter: LoginRateLimiter,
}

impl AppState {
    pub fn new(config: AppConfig, pool: Pool) -> Self {
        Self {
            config: Arc::new(config),
            pool,
            rate_limiter: LoginRateLimiter::default_limiter(),
        }
    }
}

pub fn build_router(state: AppState) -> Router {
    let api_v1 = Router::new()
        .route("/health", get(routes::health::health))
        .route("/readiness", get(routes::health::readiness))
        .route("/auth/login", post(routes::auth::login))
        .route("/auth/logout", post(routes::auth::logout))
        .route("/auth/me", get(routes::auth::me))
        .route("/auth/switch-clinic", post(routes::auth::switch_clinic))
        .route("/workspaces/dashboard", get(routes::workspaces::dashboard))
        .route(
            "/workspaces/task-inbox",
            get(routes::workspaces::task_inbox),
        )
        .route(
            "/workspaces/patients",
            get(routes::patients_ws::patients_workspace),
        )
        .route(
            "/workspaces/staff-directory",
            get(routes::patients_ws::staff_directory),
        )
        .route(
            "/workspaces/schedule",
            get(routes::schedule_ws::schedule_workspace),
        )
        .route(
            "/workspaces/services",
            get(routes::services_ws::services_workspace),
        )
        .route(
            "/workspaces/reports",
            get(routes::reports_ws::reports_workspace),
        )
        // Wave B — Clinical, Treatment, Journey, Forms & Patient Files (Read)
        .route(
            "/workspaces/clinical",
            get(routes::clinical_ws::clinical_workspace),
        )
        .route(
            "/workspaces/treatment",
            get(routes::clinical_ws::treatment_workspace),
        )
        .route(
            "/workspaces/journey",
            get(routes::clinical_ws::journey_records_workspace),
        )
        .route(
            "/workspaces/forms",
            get(routes::forms_files_ws::forms_workspace),
        )
        .route(
            "/workspaces/patient-files",
            get(routes::forms_files_ws::patient_files_workspace),
        )
        // Wave B — Patients & Schedule Actions
        .route(
            "/actions/patients/createPatientAction",
            post(routes::patients_actions::create_patient),
        )
        .route(
            "/actions/patients/updatePatientAction",
            post(routes::patients_actions::update_patient),
        )
        .route(
            "/actions/patients/updatePatientConsentAction",
            post(routes::patients_actions::update_patient_consent),
        )
        .route(
            "/actions/patients/updatePatientLeadSourceAction",
            post(routes::patients_actions::update_patient_lead_source),
        )
        .route(
            "/actions/schedule/createAppointmentAction",
            post(routes::schedule_actions::create_appointment),
        )
        .route(
            "/actions/schedule/updateAppointmentStatusAction",
            post(routes::schedule_actions::update_appointment_status),
        )
        .route(
            "/actions/schedule/cancelAppointmentAction",
            post(routes::schedule_actions::cancel_appointment),
        )
        .route(
            "/actions/schedule/updateChairOperationalStatusAction",
            post(routes::schedule_actions::update_chair_operational_status),
        )
        .route(
            "/actions/schedule/updateProviderOperationalStatusAction",
            post(routes::schedule_actions::update_provider_operational_status),
        )
        // Wave B — Clinical, Odontogram, Treatment & Journey Actions
        .route(
            "/actions/clinical/createClinicalNoteAction",
            post(routes::clinical_actions::create_clinical_note),
        )
        .route(
            "/actions/clinical/lockClinicalNoteAction",
            post(routes::clinical_actions::lock_clinical_note),
        )
        .route(
            "/actions/clinical/amendClinicalNoteAction",
            post(routes::clinical_actions::amend_clinical_note),
        )
        .route(
            "/actions/journey-odontogram/savePatientOdontogramAction",
            post(routes::clinical_actions::save_patient_odontogram),
        )
        .route(
            "/actions/journey-odontogram/resetPatientOdontogramStagesAction",
            post(routes::clinical_actions::reset_patient_odontogram_stages),
        )
        .route(
            "/actions/journey-treatment/createTreatmentPlanAction",
            post(routes::clinical_actions::create_treatment_plan),
        )
        .route(
            "/actions/journey-treatment/acceptTreatmentPlanAction",
            post(routes::clinical_actions::accept_treatment_plan),
        )
        .route(
            "/actions/journey-treatment/createJourneyTreatmentServicesAction",
            post(routes::clinical_actions::create_journey_treatment_services),
        )
        .route(
            "/actions/journey-treatment/updateJourneyTreatmentServiceDiscountAction",
            post(routes::clinical_actions::update_journey_treatment_service_discount),
        )
        .route(
            "/actions/journey-treatment/deleteJourneyTreatmentServiceAction",
            post(routes::clinical_actions::delete_journey_treatment_service),
        )
        .route(
            "/actions/journey-treatment/recordJourneyServiceProgressAction",
            post(routes::clinical_actions::record_journey_service_progress),
        )
        .route(
            "/actions/journey/createJourneyTreatmentServicesAction",
            post(routes::clinical_actions::create_journey_treatment_services),
        )
        .route(
            "/actions/journey/updateJourneyTreatmentServiceDiscountAction",
            post(routes::clinical_actions::update_journey_treatment_service_discount),
        )
        .route(
            "/actions/journey/deleteJourneyTreatmentServiceAction",
            post(routes::clinical_actions::delete_journey_treatment_service),
        )
        .route(
            "/actions/journey/recordJourneyServiceProgressAction",
            post(routes::clinical_actions::record_journey_service_progress),
        )
        .route(
            "/actions/journey/updateJourneyStateAction",
            post(routes::clinical_actions::update_journey_state),
        )
        .route(
            "/actions/journey/createJourneyCommentAction",
            post(routes::clinical_actions::create_journey_comment),
        )
        // Wave B — Forms & Patient Files Actions + Binary Download
        .route(
            "/actions/forms/createFormTemplateAction",
            post(routes::forms_files_actions::create_form_template),
        )
        .route(
            "/actions/forms/assignPatientFormAction",
            post(routes::forms_files_actions::assign_patient_form),
        )
        .route(
            "/actions/forms/completePatientFormAction",
            post(routes::forms_files_actions::complete_patient_form),
        )
        .route(
            "/actions/forms/voidPatientFormAction",
            post(routes::forms_files_actions::void_patient_form),
        )
        .route(
            "/actions/patient-files/createPatientFileAction",
            post(routes::forms_files_actions::create_patient_file),
        )
        .route(
            "/actions/patient-files/updatePatientFileGovernanceAction",
            post(routes::forms_files_actions::update_patient_file_governance),
        )
        .route(
            "/actions/patient-files/deletePatientFileAction",
            post(routes::forms_files_actions::delete_patient_file),
        )
        .route(
            "/patient-files/{fileId}",
            get(routes::forms_files_actions::download_patient_file),
        )
        // Wave C — Finance, Billing, Accounting, Payroll, Inventory, Pharmacy & Services
        .route(
            "/workspaces/billing",
            get(routes::billing_ws::billing_workspace),
        )
        .route(
            "/billing/print/{invoiceNo}",
            get(routes::billing_ws::printable_invoice),
        )
        .route(
            "/billing/export",
            get(routes::billing_ws::export_billing_csv),
        )
        .route(
            "/actions/billing/createInvoiceAction",
            post(routes::billing_actions::create_invoice),
        )
        .route(
            "/actions/billing/recordPaymentAction",
            post(routes::billing_actions::record_payment),
        )
        .route(
            "/actions/billing/recordServiceReceiptAction",
            post(routes::billing_actions::record_service_receipt),
        )
        .route(
            "/actions/billing/recordServiceReceiptAndInvoiceAction",
            post(routes::billing_actions::record_service_receipt_and_invoice),
        )
        .route(
            "/actions/billing/recordPatientReceiptAction",
            post(routes::billing_actions::record_patient_receipt),
        )
        .route(
            "/actions/billing/issueServiceInvoiceAction",
            post(routes::billing_actions::issue_service_invoice),
        )
        .route(
            "/actions/billing/voidInvoiceAction",
            post(routes::billing_actions::void_invoice),
        )
        .route(
            "/actions/billing/adjustInvoiceAmountAction",
            post(routes::billing_actions::adjust_invoice_amount),
        )
        .route(
            "/actions/billing/recordInvoiceRefundAction",
            post(routes::billing_actions::record_invoice_refund),
        )
        .route(
            "/actions/billing/createPaymentPlanReminderAction",
            post(routes::billing_actions::create_payment_plan_reminder),
        )
        .route(
            "/actions/billing/createPaymentPlanAction",
            post(routes::billing_actions::create_payment_plan),
        )
        .route(
            "/workspaces/accounting",
            get(routes::accounting_payroll::accounting_workspace),
        )
        .route(
            "/actions/accounting/createAccountingEntryAction",
            post(routes::accounting_payroll::create_accounting_entry),
        )
        .route(
            "/actions/accounting/updateAccountingBudgetTargetAction",
            post(routes::accounting_payroll::update_accounting_budget_target),
        )
        .route(
            "/workspaces/staff",
            get(routes::accounting_payroll::payroll_workspace),
        )
        .route(
            "/workspaces/payroll",
            get(routes::accounting_payroll::payroll_workspace),
        )
        .route(
            "/staff/payroll-export",
            get(routes::accounting_payroll::export_payroll_csv),
        )
        .route(
            "/staff/payroll-policy-export",
            get(routes::accounting_payroll::export_payroll_policy_csv),
        )
        .route(
            "/workspaces/inventory",
            get(routes::inventory_pharmacy::inventory_workspace),
        )
        .route(
            "/actions/inventory/createInventorySupplierAction",
            post(routes::inventory_pharmacy::create_inventory_supplier),
        )
        .route(
            "/actions/inventory/createInventoryItemGroupAction",
            post(routes::inventory_pharmacy::create_inventory_item_group),
        )
        .route(
            "/actions/inventory/createInventoryTagAction",
            post(routes::inventory_pharmacy::create_inventory_tag),
        )
        .route(
            "/actions/inventory/deactivateInventoryItemGroupAction",
            post(routes::inventory_pharmacy::deactivate_inventory_item_group),
        )
        .route(
            "/actions/inventory/deactivateInventoryTagAction",
            post(routes::inventory_pharmacy::deactivate_inventory_tag),
        )
        .route(
            "/actions/inventory/deactivateInventorySupplierAction",
            post(routes::inventory_pharmacy::deactivate_inventory_supplier),
        )
        .route(
            "/actions/inventory/createInventoryItemAction",
            post(routes::inventory_pharmacy::create_inventory_item),
        )
        .route(
            "/actions/inventory/updateInventoryItemAction",
            post(routes::inventory_pharmacy::update_inventory_item),
        )
        .route(
            "/actions/inventory/updateEquipmentAssetAction",
            post(routes::inventory_pharmacy::update_equipment_asset),
        )
        .route(
            "/actions/inventory/recordInventoryMovementAction",
            post(routes::inventory_pharmacy::record_inventory_movement),
        )
        .route(
            "/actions/inventory/createPurchaseOrderAction",
            post(routes::inventory_pharmacy::create_purchase_order),
        )
        .route(
            "/actions/inventory/receivePurchaseOrderAction",
            post(routes::inventory_pharmacy::receive_purchase_order),
        )
        .route(
            "/workspaces/pharmacy",
            get(routes::inventory_pharmacy::pharmacy_workspace),
        )
        .route(
            "/pharmacy/print/{prescriptionNo}",
            get(routes::inventory_pharmacy::printable_prescription),
        )
        .route(
            "/pharmacy/template-print/{templateId}",
            get(routes::inventory_pharmacy::printable_prescription_template),
        )
        .route(
            "/actions/pharmacy/createMedicationAction",
            post(routes::inventory_pharmacy::create_medication),
        )
        .route(
            "/actions/pharmacy/createPrescriptionTemplateAction",
            post(routes::inventory_pharmacy::create_prescription_template),
        )
        .route(
            "/actions/pharmacy/createPrescriptionAction",
            post(routes::inventory_pharmacy::create_prescription),
        )
        .route(
            "/actions/pharmacy/signPrescriptionAction",
            post(routes::inventory_pharmacy::sign_prescription),
        )
        .route(
            "/actions/pharmacy/markPrescriptionPrintedAction",
            post(routes::inventory_pharmacy::mark_prescription_printed),
        )
        .route(
            "/actions/pharmacy/dispensePrescriptionAction",
            post(routes::inventory_pharmacy::dispense_prescription),
        )
        .route(
            "/actions/pharmacy/cancelPrescriptionAction",
            post(routes::inventory_pharmacy::cancel_prescription),
        )
        .route(
            "/actions/services/createServiceCatalogItemAction",
            post(routes::services_actions::create_service_catalog_item),
        )
        .route(
            "/actions/services/updateServiceCatalogItemAction",
            post(routes::services_actions::update_service_catalog_item),
        )
        .route(
            "/actions/services/deleteServiceCatalogItemAction",
            post(routes::services_actions::delete_service_catalog_item),
        )
        .route(
            "/actions/services/addServiceStepAction",
            post(routes::services_actions::add_service_step),
        )
        .route(
            "/actions/services/updateServiceStepAction",
            post(routes::services_actions::update_service_step),
        )
        .route(
            "/actions/services/addServiceMaterialAction",
            post(routes::services_actions::add_service_material),
        )
        .route(
            "/actions/services/createCompensationPolicyAction",
            post(routes::services_actions::create_compensation_policy),
        )
        .route(
            "/actions/services/deleteCompensationPolicyAction",
            post(routes::services_actions::delete_compensation_policy),
        )
        .fallback(api_not_found)
        .layer(DefaultBodyLimit::max(MAX_REQUEST_BODY_BYTES))
        .layer(RequestBodyLimitLayer::new(MAX_REQUEST_BODY_BYTES));

    let api_v1_uploads = Router::new()
        .route(
            "/actions/patient-files/uploadPatientFileAction",
            post(routes::forms_files_actions::upload_patient_file),
        )
        .layer(DefaultBodyLimit::max(MAX_UPLOAD_BODY_BYTES))
        .layer(RequestBodyLimitLayer::new(MAX_UPLOAD_BODY_BYTES));

    let api_v1 = api_v1_uploads
        .merge(api_v1)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            csrf_origin_middleware,
        ));

    let mut router = Router::new()
        .nest("/api/v1", api_v1)
        .layer(middleware::from_fn(security_headers_middleware));

    if let Some(ref static_dir) = state.config.static_ui_dir {
        router = static_ui::attach_static_ui(router, static_dir);
    }

    router.with_state(state)
}

async fn api_not_found() -> ApiError {
    ApiError::NotFound
}

async fn csrf_origin_middleware(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    if is_mutating_method(req.method())
        && let Err(err) = verify_same_origin(
            req.headers(),
            state.config.expected_origin(),
            &state.config.app_root_domain,
        )
    {
        return err.into_response();
    }
    next.run(req).await
}
