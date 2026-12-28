pub mod access;
pub mod config;
pub mod csv;
pub mod dates;
pub mod db;
pub mod demo_clinics;
pub mod durable_storage;
pub mod error;
pub mod input;
pub mod labels;
pub mod migrate;
pub mod money;
pub mod notification_delivery;
pub mod object_storage;
pub mod odontogram;
pub mod permissions;
pub mod phone;
pub mod private_tls;
pub mod retry;
pub mod routes;
pub mod security;
pub mod session;
pub mod static_ui;
pub mod tenant_slug;
pub mod uploads;

use crate::config::AppConfig;
use crate::error::ApiError;
use crate::security::{
    LoginRateLimiter, is_mutating_method, security_headers_middleware,
    shared_host_redirect_middleware, verify_request_origin,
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
    pub login_ip_limiter: LoginRateLimiter,
    pub retry_gate: Arc<tokio::sync::Mutex<()>>,
}

impl AppState {
    pub fn new(config: AppConfig, pool: Pool) -> Self {
        Self {
            config: Arc::new(config),
            pool,
            rate_limiter: LoginRateLimiter::default_limiter(),
            login_ip_limiter: LoginRateLimiter::per_ip_limiter(),
            retry_gate: Arc::default(),
        }
    }
}

pub fn build_router(state: AppState) -> Router {
    let retry =
        || middleware::from_fn_with_state(state.clone(), retry::retry_serialization_conflicts);
    let api_v1 = Router::new()
        .route("/health", get(routes::health::health))
        .route("/readiness", get(routes::health::readiness))
        .route("/auth/login", post(routes::auth::login))
        .route("/auth/logout", post(routes::auth::logout))
        .route("/auth/me", get(routes::auth::me))
        .route(
            "/auth/passkeys/register/start",
            post(routes::passkeys::register_start),
        )
        .route(
            "/auth/passkeys/register/finish",
            post(routes::passkeys::register_finish),
        )
        .route("/auth/passkeys", get(routes::passkeys::list))
        .route("/auth/passkeys/remove", post(routes::passkeys::remove))
        .route("/auth/switch-clinic", post(routes::auth::switch_clinic))
        .route("/actions/login/loginAction", post(routes::auth::login))
        .route(
            "/actions/login/forgotPasswordAction",
            post(routes::auth::forgot_password),
        )
        .route("/actions/app/logoutAction", post(routes::auth::logout))
        .route(
            "/odontogram-assets/{fileName}",
            get(routes::media::odontogram::odontogram_asset),
        )
        .route(
            "/workspaces/dashboard",
            get(routes::dashboard::workspace::dashboard),
        )
        .route(
            "/workspaces/task-inbox",
            get(routes::tasks::workspace::task_inbox),
        )
        .route(
            "/workspaces/patients",
            get(routes::patients::workspace::patients_workspace),
        )
        .route(
            "/workspaces/staff-directory",
            get(routes::patients::staff_directory::staff_directory),
        )
        .route(
            "/workspaces/schedule",
            get(routes::schedule::workspace::schedule_workspace),
        )
        .route(
            "/workspaces/services",
            get(routes::services::workspace::services_workspace),
        )
        .route(
            "/workspaces/reports",
            get(routes::reports::workspace::reports_workspace),
        )
        // Wave B — Clinical, Treatment, Journey, Forms & Patient Files (Read)
        .route(
            "/workspaces/clinical",
            get(routes::clinical::workspace::clinical_workspace),
        )
        .route(
            "/workspaces/treatment",
            get(routes::treatment::workspace::treatment_workspace),
        )
        .route(
            "/workspaces/journey",
            get(routes::journey::workspace::journey_records_workspace),
        )
        .route(
            "/workspaces/forms",
            get(routes::forms::workspace::forms_workspace),
        )
        .route(
            "/workspaces/patient-files",
            get(routes::files::workspace::patient_files_workspace),
        )
        // Wave B — Patients & Schedule Actions
        .route(
            "/actions/patients/createPatientAction",
            post(routes::patients::records::create_patient),
        )
        .route(
            "/actions/patients/updatePatientAction",
            post(routes::patients::records::update_patient),
        )
        .route(
            "/actions/patients/updatePatientConsentAction",
            post(routes::patients::consent::update_patient_consent),
        )
        .route(
            "/actions/patients/updatePatientLeadSourceAction",
            post(routes::patients::lead_source::update_patient_lead_source),
        )
        .route(
            "/actions/schedule/createAppointmentAction",
            post(routes::schedule::booking::create_appointment),
        )
        .route(
            "/actions/schedule/updateAppointmentStatusAction",
            post(routes::schedule::status::update_appointment_status),
        )
        .route(
            "/actions/schedule/rescheduleAppointmentAction",
            post(routes::schedule::booking::reschedule_appointment),
        )
        .route(
            "/actions/schedule/cancelAppointmentAction",
            post(routes::schedule::status::cancel_appointment),
        )
        .route(
            "/actions/schedule/updateChairOperationalStatusAction",
            post(routes::schedule::availability::update_chair_operational_status),
        )
        .route(
            "/actions/schedule/updateProviderOperationalStatusAction",
            post(routes::schedule::availability::update_provider_operational_status),
        )
        // Wave B — Clinical, Odontogram, Treatment & Journey Actions
        .route(
            "/actions/clinical/createClinicalNoteAction",
            post(routes::clinical::notes::create_clinical_note),
        )
        .route(
            "/actions/clinical/lockClinicalNoteAction",
            post(routes::clinical::notes::lock_clinical_note),
        )
        .route(
            "/actions/clinical/amendClinicalNoteAction",
            post(routes::clinical::notes::amend_clinical_note),
        )
        .route(
            "/actions/journey-odontogram/savePatientOdontogramAction",
            post(routes::journey::odontogram::save_patient_odontogram),
        )
        .route(
            "/actions/journey-odontogram/resetPatientOdontogramStagesAction",
            post(routes::journey::odontogram::reset_patient_odontogram_stages),
        )
        .route(
            "/actions/journey-treatment/createTreatmentPlanAction",
            post(routes::treatment::plans::create_treatment_plan),
        )
        .route(
            "/actions/journey-treatment/acceptTreatmentPlanAction",
            post(routes::treatment::plans::accept_treatment_plan),
        )
        .route(
            "/actions/journey-treatment/createJourneyTreatmentServicesAction",
            post(routes::treatment::services::create_journey_treatment_services),
        )
        .route(
            "/actions/journey-treatment/updateJourneyTreatmentServiceDiscountAction",
            post(routes::treatment::services::update_journey_treatment_service_discount),
        )
        .route(
            "/actions/journey-treatment/deleteJourneyTreatmentServiceAction",
            post(routes::treatment::services::delete_journey_treatment_service),
        )
        .route(
            "/actions/journey-treatment/recordJourneyServiceProgressAction",
            post(routes::treatment::progress::record_journey_service_progress),
        )
        .route(
            "/actions/journey/createJourneyTreatmentServicesAction",
            post(routes::treatment::services::create_journey_treatment_services),
        )
        .route(
            "/actions/journey/updateJourneyTreatmentServiceDiscountAction",
            post(routes::treatment::services::update_journey_treatment_service_discount),
        )
        .route(
            "/actions/journey/deleteJourneyTreatmentServiceAction",
            post(routes::treatment::services::delete_journey_treatment_service),
        )
        .route(
            "/actions/journey/recordJourneyServiceProgressAction",
            post(routes::treatment::progress::record_journey_service_progress),
        )
        .route(
            "/actions/journey/updateJourneyStateAction",
            post(routes::journey::state::update_journey_state),
        )
        // Wave B — Forms & Patient Files Actions + Binary Download
        .route(
            "/actions/forms/createFormTemplateAction",
            post(routes::forms::templates::create_form_template),
        )
        .route(
            "/actions/forms/assignPatientFormAction",
            post(routes::forms::patient_forms::assign_patient_form),
        )
        .route(
            "/actions/forms/completePatientFormAction",
            post(routes::forms::patient_forms::complete_patient_form),
        )
        .route(
            "/actions/forms/voidPatientFormAction",
            post(routes::forms::patient_forms::void_patient_form),
        )
        .route(
            "/actions/patient-files/createPatientFileAction",
            post(routes::files::uploads::create_patient_file),
        )
        .route(
            "/actions/patient-files/updatePatientFileGovernanceAction",
            post(routes::files::governance::update_patient_file_governance),
        )
        .route(
            "/actions/patient-files/deletePatientFileAction",
            post(routes::files::governance::delete_patient_file),
        )
        .route(
            "/patient-files/{fileId}",
            get(routes::files::download::download_patient_file),
        )
        // Wave C — Finance, Billing, Accounting, Payroll, Inventory, Pharmacy & Services
        .route(
            "/workspaces/billing",
            get(routes::billing::workspace::billing_workspace),
        )
        .route(
            "/billing/print/{invoiceNo}",
            get(routes::billing::documents::printable_invoice),
        )
        .route(
            "/billing/export",
            get(routes::billing::documents::export_billing_csv),
        )
        .route(
            "/actions/billing/createInvoiceAction",
            post(routes::billing::invoices::create_invoice).layer(retry()),
        )
        .route(
            "/actions/billing/recordPaymentAction",
            post(routes::billing::receipts::record_payment).layer(retry()),
        )
        .route(
            "/actions/billing/recordServiceReceiptAction",
            post(routes::billing::receipts::record_service_receipt).layer(retry()),
        )
        .route(
            "/actions/billing/recordServiceReceiptAndInvoiceAction",
            post(routes::billing::receipts::record_service_receipt_and_invoice).layer(retry()),
        )
        .route(
            "/actions/billing/recordPatientReceiptAction",
            post(routes::billing::receipts::record_patient_receipt).layer(retry()),
        )
        .route(
            "/actions/billing/issueServiceInvoiceAction",
            post(routes::billing::invoices::issue_service_invoice).layer(retry()),
        )
        .route(
            "/actions/billing/voidInvoiceAction",
            post(routes::billing::voids::void_invoice).layer(retry()),
        )
        .route(
            "/actions/billing/adjustInvoiceAmountAction",
            post(routes::billing::invoices::adjust_invoice_amount).layer(retry()),
        )
        .route(
            "/actions/billing/recordInvoiceRefundAction",
            post(routes::billing::refunds::record_invoice_refund).layer(retry()),
        )
        .route(
            "/actions/billing/createPaymentPlanReminderAction",
            post(routes::billing::payment_plans::create_payment_plan_reminder),
        )
        .route(
            "/actions/billing/createPaymentPlanAction",
            post(routes::billing::payment_plans::create_payment_plan).layer(retry()),
        )
        .route(
            "/workspaces/accounting",
            get(routes::accounting::workspace::accounting_workspace),
        )
        .route(
            "/actions/accounting/voidAccountingEntryAction",
            post(routes::accounting::entries::void_accounting_entry),
        )
        .route(
            "/actions/accounting/updateAccountingBudgetTargetAction",
            post(routes::accounting::budget::update_accounting_budget_target),
        )
        .route(
            "/workspaces/staff",
            get(routes::staff::workspace::payroll_workspace),
        )
        .route(
            "/workspaces/payroll",
            get(routes::staff::workspace::payroll_workspace),
        )
        .route(
            "/staff/payroll-export",
            get(routes::staff::payroll_exports::export_payroll_csv),
        )
        .route(
            "/staff/payroll-policy-export",
            get(routes::staff::payroll_exports::export_payroll_policy_csv),
        )
        .route(
            "/workspaces/inventory",
            get(routes::inventory::workspace::inventory_workspace),
        )
        .route(
            "/actions/inventory/createInventorySupplierAction",
            post(routes::inventory::suppliers::create_inventory_supplier),
        )
        .route(
            "/actions/inventory/createInventoryItemGroupAction",
            post(routes::inventory::labels::create_inventory_item_group),
        )
        .route(
            "/actions/inventory/createInventoryTagAction",
            post(routes::inventory::labels::create_inventory_tag),
        )
        .route(
            "/actions/inventory/deactivateInventoryItemGroupAction",
            post(routes::inventory::labels::deactivate_inventory_item_group),
        )
        .route(
            "/actions/inventory/deactivateInventoryTagAction",
            post(routes::inventory::labels::deactivate_inventory_tag),
        )
        .route(
            "/actions/inventory/deactivateInventorySupplierAction",
            post(routes::inventory::suppliers::deactivate_inventory_supplier),
        )
        .route(
            "/actions/inventory/createInventoryItemAction",
            post(routes::inventory::items::create_inventory_item),
        )
        .route(
            "/actions/inventory/updateInventoryItemAction",
            post(routes::inventory::items::update_inventory_item),
        )
        .route(
            "/actions/inventory/updateEquipmentAssetAction",
            post(routes::inventory::equipment::update_equipment_asset),
        )
        .route(
            "/actions/inventory/recordInventoryMovementAction",
            post(routes::inventory::movements::record_inventory_movement),
        )
        .route(
            "/actions/inventory/createPurchaseOrderAction",
            post(routes::inventory::purchase_orders::create_purchase_order),
        )
        .route(
            "/actions/inventory/receivePurchaseOrderAction",
            post(routes::inventory::purchase_orders::receive_purchase_order),
        )
        .route(
            "/workspaces/pharmacy",
            get(routes::pharmacy::workspace::pharmacy_workspace),
        )
        .route(
            "/pharmacy/print/{prescriptionNo}",
            get(routes::pharmacy::documents::printable_prescription),
        )
        .route(
            "/pharmacy/template-print/{templateId}",
            get(routes::pharmacy::documents::printable_prescription_template),
        )
        .route(
            "/actions/pharmacy/createMedicationAction",
            post(routes::pharmacy::medications::create_medication),
        )
        .route(
            "/actions/pharmacy/createPrescriptionTemplateAction",
            post(routes::pharmacy::templates::create_prescription_template),
        )
        .route(
            "/actions/pharmacy/createPrescriptionAction",
            post(routes::pharmacy::prescriptions::create_prescription),
        )
        .route(
            "/actions/pharmacy/signPrescriptionAction",
            post(routes::pharmacy::prescriptions::sign_prescription),
        )
        .route(
            "/actions/pharmacy/markPrescriptionPrintedAction",
            post(routes::pharmacy::prescriptions::mark_prescription_printed),
        )
        .route(
            "/actions/pharmacy/dispensePrescriptionAction",
            post(routes::pharmacy::prescriptions::dispense_prescription),
        )
        .route(
            "/actions/pharmacy/cancelPrescriptionAction",
            post(routes::pharmacy::prescriptions::cancel_prescription),
        )
        .route(
            "/actions/services/createServiceCatalogItemAction",
            post(routes::services::catalog::create_service_catalog_item),
        )
        .route(
            "/actions/services/updateServiceCatalogItemAction",
            post(routes::services::catalog::update_service_catalog_item),
        )
        .route(
            "/actions/services/deleteServiceCatalogItemAction",
            post(routes::services::catalog::delete_service_catalog_item),
        )
        .route(
            "/actions/services/addServiceStepAction",
            post(routes::services::steps::add_service_step),
        )
        .route(
            "/actions/services/updateServiceStepAction",
            post(routes::services::steps::update_service_step),
        )
        .route(
            "/actions/services/addServiceMaterialAction",
            post(routes::services::materials::add_service_material),
        )
        .route(
            "/actions/services/createCompensationPolicyAction",
            post(routes::services::compensation::create_compensation_policy),
        )
        .route(
            "/actions/services/deleteCompensationPolicyAction",
            post(routes::services::compensation::delete_compensation_policy),
        )
        // Wave D — Kept Services (Bank Transfer VietQR, Lab, Sterilization) & CSV/Binary Exports
        .route(
            "/integrations/bank-transfer/settings",
            get(routes::bank_transfer::settings::get_bank_transfer_settings)
                .post(routes::bank_transfer::settings::save_bank_transfer_settings),
        )
        .route(
            "/integrations/bank-transfer/qr",
            post(routes::bank_transfer::qr::generate_bank_transfer_qr),
        )
        .route(
            "/lab/cases",
            get(routes::lab::cases::list_lab_cases).post(routes::lab::cases::create_lab_case),
        )
        .route(
            "/lab/cases/{caseId}/status",
            post(routes::lab::cases::update_lab_case_status),
        )
        .route(
            "/lab/patients",
            post(routes::lab::cases::search_lab_patients),
        )
        .route(
            "/sterilization/cycles",
            get(routes::sterilization::cycles::list_sterilization_cycles)
                .post(routes::sterilization::cycles::create_sterilization_cycle),
        )
        .route(
            "/sterilization/cycles/{cycleId}/status",
            post(routes::sterilization::cycles::update_sterilization_cycle_status),
        )
        .route(
            "/sterilization/instruments",
            get(routes::sterilization::instruments::list_sterilization_instruments)
                .post(routes::sterilization::instruments::create_sterilization_instrument),
        )
        .route(
            "/reports/export",
            get(routes::exports::reports::export_reports_csv),
        )
        .route(
            "/settings/source-commission-export",
            get(routes::exports::source_commission::export_source_commission_csv),
        )
        .route(
            "/accounting-attachments/{entryId}",
            get(routes::media::attachments::download_accounting_attachment),
        )
        .route(
            "/learning-assets/{assetId}",
            get(routes::media::attachments::download_learning_asset),
        )
        .route(
            "/staff-avatars/{userId}",
            get(routes::media::avatars::download_staff_avatar),
        )
        // Wave E (Part 2) — Learning, Community, Patient Portal, Notifications, Dashboard & Public Auth
        .route(
            "/workspaces/learning",
            get(routes::learning::workspace::learning_workspace),
        )
        .route(
            "/actions/learning/assignLearningContentAction",
            post(routes::learning::enrollments::assign_learning_content),
        )
        .route(
            "/actions/learning/updateLearningEnrollmentStatusAction",
            post(routes::learning::enrollments::update_learning_enrollment_status),
        )
        .route(
            "/workspaces/community",
            get(routes::community::workspace::community_workspace),
        )
        .route(
            "/actions/community/createCommunityPostAction",
            post(routes::community::posts::create_community_post),
        )
        .route(
            "/actions/community/addCommunityCommentAction",
            post(routes::community::posts::add_community_comment),
        )
        .route(
            "/actions/community/deleteCommunityPostAction",
            post(routes::community::posts::delete_community_post),
        )
        .route(
            "/workspaces/patient-app",
            get(routes::portal::workspace::patient_portal_workspace),
        )
        .route(
            "/actions/patient-app/confirmPortalAppointmentAction",
            post(routes::portal::requests::confirm_portal_appointment).layer(retry()),
        )
        .route(
            "/actions/patient-app/payPortalInvoiceAction",
            post(routes::portal::requests::pay_portal_invoice).layer(retry()),
        )
        .route(
            "/actions/patient-app/acceptPortalTreatmentAction",
            post(routes::portal::requests::accept_portal_treatment).layer(retry()),
        )
        .route(
            "/actions/patient-app/renewPortalConsentAction",
            post(routes::portal::requests::renew_portal_consent),
        )
        .route(
            "/actions/notifications/createInAppNotificationAction",
            post(routes::tasks::notifications::create_in_app_notification),
        )
        .route(
            "/actions/dashboard/createWorkItemAction",
            post(routes::tasks::work_items::create_work_item),
        )
        .route(
            "/actions/dashboard/completeWorkItemAction",
            post(routes::tasks::work_items::complete_work_item),
        )
        .route(
            "/actions/dashboard/retryFailedNotificationAction",
            post(routes::tasks::notifications::retry_failed_notification),
        )
        .route(
            "/actions/reset-password/resetPasswordAction",
            post(routes::onboarding::password_reset::reset_password_action),
        )
        .route(
            "/actions/signup/createTrialAccountAction",
            post(routes::onboarding::trial::signup_trial_action),
        )
        .route(
            "/actions/setup/completeFirstRunSetupAction",
            post(routes::onboarding::first_run::setup_initial_action),
        )
        .route(
            "/actions/demo/startDemoWorkspaceAction",
            post(routes::onboarding::demo::start_demo_action),
        )
        // Wave E (Part 1) — Staff, Employee App, Settings & CRM
        .route(
            "/actions/staff/createPayrollRunFromAccrualsAction",
            post(routes::staff::payroll_creation::create_payroll_run_from_accruals),
        )
        .route(
            "/actions/staff/updatePayrollPolicyAction",
            post(routes::staff::payroll_policies::update_payroll_policy),
        )
        .route(
            "/actions/staff/importPayrollPoliciesAction",
            post(routes::staff::payroll_policies::import_payroll_policies),
        )
        .route(
            "/actions/staff/createStaffShiftAction",
            post(routes::staff::attendance::create_staff_shift),
        )
        .route(
            "/actions/staff/clockInStaffAction",
            post(routes::staff::attendance::clock_in_staff),
        )
        .route(
            "/actions/staff/clockOutStaffAction",
            post(routes::staff::attendance::clock_out_staff),
        )
        .route(
            "/actions/staff/createLeaveRequestAction",
            post(routes::staff::leave::create_leave_request),
        )
        .route(
            "/actions/staff/updateLeaveRequestStatusAction",
            post(routes::staff::leave::update_leave_request_status),
        )
        .route(
            "/actions/staff/adjustAttendanceLogAction",
            post(routes::staff::attendance::adjust_attendance_log),
        )
        .route(
            "/actions/staff/approvePayrollRunAction",
            post(routes::staff::payroll_runs::approve_payroll_run),
        )
        .route(
            "/actions/staff/markPayrollRunPaidAction",
            post(routes::staff::payroll_runs::mark_payroll_run_paid),
        )
        .route(
            "/actions/staff/voidPayrollRunAction",
            post(routes::staff::payroll_runs::void_payroll_run),
        )
        .route(
            "/actions/employee-app/clockInCurrentStaffAction",
            post(routes::staff::self_service::clock_in_current_staff),
        )
        .route(
            "/actions/employee-app/clockOutCurrentStaffAction",
            post(routes::staff::self_service::clock_out_current_staff),
        )
        .route(
            "/actions/employee-app/createCurrentStaffLeaveRequestAction",
            post(routes::staff::self_service::create_current_staff_leave_request),
        )
        .route(
            "/workspaces/settings",
            get(routes::settings::workspace::settings_workspace),
        )
        .route(
            "/actions/settings/createOrganizationAction",
            post(routes::settings::organizations::create_organization),
        )
        .route(
            "/actions/settings/createStaffAction",
            post(routes::settings::staff_accounts::create_staff),
        )
        .route(
            "/actions/settings/createStaffPasswordSetupLinkAction",
            post(routes::settings::staff_accounts::create_staff_password_setup_link),
        )
        .route(
            "/actions/settings/createClinicAction",
            post(routes::settings::clinics::create_clinic),
        )
        .route(
            "/actions/settings/updateClinicAction",
            post(routes::settings::clinics::update_clinic),
        )
        .route(
            "/actions/settings/toggleClinicStatusAction",
            post(routes::settings::clinics::toggle_clinic_status),
        )
        .route(
            "/actions/settings/createChairAction",
            post(routes::settings::chairs::create_chair),
        )
        .route(
            "/actions/settings/updateChairAction",
            post(routes::settings::chairs::update_chair),
        )
        .route(
            "/actions/settings/toggleChairStatusAction",
            post(routes::settings::chairs::toggle_chair_status),
        )
        .route(
            "/actions/settings/createChainAction",
            post(routes::settings::chains::create_chain),
        )
        .route(
            "/actions/settings/updateChainAction",
            post(routes::settings::chains::update_chain),
        )
        .route(
            "/actions/settings/toggleChainStatusAction",
            post(routes::settings::chains::toggle_chain_status),
        )
        .route(
            "/actions/settings/updateStaffRoleAction",
            post(routes::settings::staff_accounts::update_staff_role),
        )
        .route(
            "/actions/settings/toggleStaffStatusAction",
            post(routes::settings::staff_accounts::toggle_staff_status),
        )
        .route(
            "/actions/settings/createSourceCommissionPolicyAction",
            post(routes::settings::source_commission::create_source_commission_policy),
        )
        .route(
            "/actions/settings/toggleSourceCommissionPolicyAction",
            post(routes::settings::source_commission::toggle_source_commission_policy),
        )
        .route(
            "/actions/settings/generateSourceCommissionAccrualsAction",
            post(routes::settings::source_commission::generate_source_commission_accruals)
                .layer(retry()),
        )
        .route(
            "/actions/settings/updateSourceCommissionAccrualStatusAction",
            post(routes::settings::source_commission::update_source_commission_accrual_status),
        )
        .route(
            "/actions/settings/sendNotificationTestAction",
            post(routes::settings::notification_test::send_notification_test),
        )
        .route(
            "/workspaces/crm",
            get(routes::crm::workspace::crm_workspace),
        )
        .route(
            "/actions/crm/createCrmLeadAction",
            post(routes::crm::leads::create_crm_lead),
        )
        .route(
            "/actions/crm/addCrmActivityAction",
            post(routes::crm::activities::add_crm_activity),
        )
        .route(
            "/actions/crm/updateCrmLeadStatusAction",
            post(routes::crm::leads::update_crm_lead_status),
        )
        .route(
            "/actions/crm/convertCrmLeadToPatientAction",
            post(routes::crm::leads::convert_crm_lead_to_patient),
        )
        .route(
            "/actions/crm/generateCrmRecallTasksAction",
            post(routes::crm::recalls::generate_crm_recall_tasks),
        )
        .fallback(api_not_found)
        .layer(DefaultBodyLimit::max(MAX_REQUEST_BODY_BYTES))
        .layer(RequestBodyLimitLayer::new(MAX_REQUEST_BODY_BYTES));

    let api_v1_uploads = Router::new()
        .route(
            "/actions/patient-files/uploadPatientFileAction",
            post(routes::files::uploads::upload_patient_file),
        )
        .route(
            "/actions/journey/createJourneyCommentAction",
            post(routes::journey::comments::create_journey_comment),
        )
        .route(
            "/actions/accounting/createAccountingEntryAction",
            post(routes::accounting::entries::create_accounting_entry),
        )
        .route(
            "/actions/learning/createLearningContentAction",
            post(routes::learning::content::create_learning_content),
        )
        .route(
            "/actions/settings/updateStaffProfileAction",
            post(routes::settings::staff_profiles::update_staff_profile),
        )
        .layer(DefaultBodyLimit::max(MAX_UPLOAD_BODY_BYTES))
        .layer(RequestBodyLimitLayer::new(MAX_UPLOAD_BODY_BYTES));

    // Server-to-server scheduled jobs authenticate with constant-time JOB_SECRET
    // and do not carry browser Origin headers.
    let api_v1_jobs = Router::new()
        .route(
            "/jobs/demo-cleanup",
            post(routes::jobs::demo_cleanup::run_demo_cleanup_job),
        )
        .route(
            "/jobs/notifications",
            post(routes::jobs::notifications::run_notifications_job),
        )
        .route(
            "/jobs/patient-file-gc",
            post(routes::jobs::file_cleanup::run_patient_file_gc_job),
        )
        .route(
            "/jobs/recalls",
            post(routes::jobs::recalls::run_recalls_job),
        )
        .layer(DefaultBodyLimit::max(MAX_REQUEST_BODY_BYTES))
        .layer(RequestBodyLimitLayer::new(MAX_REQUEST_BODY_BYTES));

    let api_v1_browser = api_v1_uploads
        .merge(api_v1)
        .layer(middleware::from_fn_with_state(
            state.clone(),
            csrf_origin_middleware,
        ));

    let api_v1 = api_v1_jobs.merge(api_v1_browser);

    // Direct /api/* aliases so the Rust binary can serve the static SPA directly
    // without proxy path rewrites while keeping /api/v1/* intact.
    let api_direct_browser = Router::new()
        .route("/health", get(routes::health::health))
        .route("/readiness", get(routes::health::readiness))
        .route(
            "/integrations/bank-transfer/settings",
            get(routes::bank_transfer::settings::get_bank_transfer_settings)
                .post(routes::bank_transfer::settings::save_bank_transfer_settings),
        )
        .route(
            "/integrations/bank-transfer/qr",
            post(routes::bank_transfer::qr::generate_bank_transfer_qr),
        )
        .route(
            "/lab/cases",
            get(routes::lab::cases::list_lab_cases).post(routes::lab::cases::create_lab_case),
        )
        .route(
            "/lab/cases/{caseId}/status",
            post(routes::lab::cases::update_lab_case_status),
        )
        .route(
            "/lab/patients",
            post(routes::lab::cases::search_lab_patients),
        )
        .route(
            "/sterilization/cycles",
            get(routes::sterilization::cycles::list_sterilization_cycles)
                .post(routes::sterilization::cycles::create_sterilization_cycle),
        )
        .route(
            "/sterilization/cycles/{cycleId}/status",
            post(routes::sterilization::cycles::update_sterilization_cycle_status),
        )
        .route(
            "/sterilization/instruments",
            get(routes::sterilization::instruments::list_sterilization_instruments)
                .post(routes::sterilization::instruments::create_sterilization_instrument),
        )
        .route(
            "/odontogram-assets/{fileName}",
            get(routes::media::odontogram::odontogram_asset),
        )
        .fallback(api_not_found)
        .layer(DefaultBodyLimit::max(MAX_REQUEST_BODY_BYTES))
        .layer(RequestBodyLimitLayer::new(MAX_REQUEST_BODY_BYTES))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            csrf_origin_middleware,
        ));

    let api_direct_jobs = Router::new()
        .route(
            "/jobs/demo-cleanup",
            post(routes::jobs::demo_cleanup::run_demo_cleanup_job),
        )
        .route(
            "/jobs/notifications",
            post(routes::jobs::notifications::run_notifications_job),
        )
        .route(
            "/jobs/patient-file-gc",
            post(routes::jobs::file_cleanup::run_patient_file_gc_job),
        )
        .route(
            "/jobs/recalls",
            post(routes::jobs::recalls::run_recalls_job),
        )
        .layer(DefaultBodyLimit::max(MAX_REQUEST_BODY_BYTES))
        .layer(RequestBodyLimitLayer::new(MAX_REQUEST_BODY_BYTES));

    let api_root = api_direct_jobs
        .merge(api_direct_browser)
        .nest("/v1", api_v1);

    let root_downloads_and_exports = Router::new()
        .route(
            "/patient-files/{fileId}",
            get(routes::files::download::download_patient_file),
        )
        .route(
            "/accounting-attachments/{entryId}",
            get(routes::media::attachments::download_accounting_attachment),
        )
        .route(
            "/learning-assets/{assetId}",
            get(routes::media::attachments::download_learning_asset),
        )
        .route(
            "/staff-avatars/{userId}",
            get(routes::media::avatars::download_staff_avatar),
        )
        .route(
            "/billing/export",
            get(routes::billing::documents::export_billing_csv),
        )
        .route(
            "/reports/export",
            get(routes::exports::reports::export_reports_csv),
        )
        .route(
            "/settings/source-commission-export",
            get(routes::exports::source_commission::export_source_commission_csv),
        )
        .route(
            "/staff/payroll-export",
            get(routes::staff::payroll_exports::export_payroll_csv),
        )
        .route(
            "/staff/payroll-policy-export",
            get(routes::staff::payroll_exports::export_payroll_policy_csv),
        );

    let mut router = Router::new()
        .nest("/api", api_root)
        .merge(root_downloads_and_exports);

    if let Some(ref static_dir) = state.config.static_ui_dir {
        router = static_ui::attach_static_ui(router, static_dir);
    }

    router
        .layer(middleware::from_fn_with_state(
            state.clone(),
            shared_host_redirect_middleware,
        ))
        .layer(middleware::from_fn(security_headers_middleware))
        .with_state(state)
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
        && let Err(err) = verify_request_origin(req.headers(), &state.config)
    {
        return err.into_response();
    }
    next.run(req).await
}
