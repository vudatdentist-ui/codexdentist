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
pub mod patient_access;
pub mod permissions;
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
            get(routes::jobs_exports::odontogram_asset),
        )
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
            "/actions/schedule/rescheduleAppointmentAction",
            post(routes::schedule_actions::reschedule_appointment),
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
            post(routes::billing_actions::create_invoice).layer(retry()),
        )
        .route(
            "/actions/billing/recordPaymentAction",
            post(routes::billing_actions::record_payment).layer(retry()),
        )
        .route(
            "/actions/billing/recordServiceReceiptAction",
            post(routes::billing_actions::record_service_receipt).layer(retry()),
        )
        .route(
            "/actions/billing/recordServiceReceiptAndInvoiceAction",
            post(routes::billing_actions::record_service_receipt_and_invoice).layer(retry()),
        )
        .route(
            "/actions/billing/recordPatientReceiptAction",
            post(routes::billing_actions::record_patient_receipt).layer(retry()),
        )
        .route(
            "/actions/billing/issueServiceInvoiceAction",
            post(routes::billing_actions::issue_service_invoice).layer(retry()),
        )
        .route(
            "/actions/billing/voidInvoiceAction",
            post(routes::billing_actions::void_invoice).layer(retry()),
        )
        .route(
            "/actions/billing/adjustInvoiceAmountAction",
            post(routes::billing_actions::adjust_invoice_amount).layer(retry()),
        )
        .route(
            "/actions/billing/recordInvoiceRefundAction",
            post(routes::billing_actions::record_invoice_refund).layer(retry()),
        )
        .route(
            "/actions/billing/createPaymentPlanReminderAction",
            post(routes::billing_actions::create_payment_plan_reminder),
        )
        .route(
            "/actions/billing/createPaymentPlanAction",
            post(routes::billing_actions::create_payment_plan).layer(retry()),
        )
        .route(
            "/workspaces/accounting",
            get(routes::accounting_payroll::accounting_workspace),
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
        // Wave D — Kept Services (Bank Transfer VietQR, Lab, Sterilization) & CSV/Binary Exports
        .route(
            "/integrations/bank-transfer/settings",
            get(routes::services_kept::get_bank_transfer_settings)
                .post(routes::services_kept::save_bank_transfer_settings),
        )
        .route(
            "/integrations/bank-transfer/qr",
            post(routes::services_kept::generate_bank_transfer_qr),
        )
        .route(
            "/lab/cases",
            get(routes::services_kept::list_lab_cases).post(routes::services_kept::create_lab_case),
        )
        .route(
            "/lab/cases/{caseId}/status",
            post(routes::services_kept::update_lab_case_status),
        )
        .route(
            "/lab/patients",
            post(routes::services_kept::search_lab_patients),
        )
        .route(
            "/sterilization/cycles",
            get(routes::services_kept::list_sterilization_cycles)
                .post(routes::services_kept::create_sterilization_cycle),
        )
        .route(
            "/sterilization/cycles/{cycleId}/status",
            post(routes::services_kept::update_sterilization_cycle_status),
        )
        .route(
            "/sterilization/instruments",
            get(routes::services_kept::list_sterilization_instruments)
                .post(routes::services_kept::create_sterilization_instrument),
        )
        .route(
            "/reports/export",
            get(routes::jobs_exports::export_reports_csv),
        )
        .route(
            "/settings/source-commission-export",
            get(routes::jobs_exports::export_source_commission_csv),
        )
        .route(
            "/accounting-attachments/{entryId}",
            get(routes::jobs_exports::download_accounting_attachment),
        )
        .route(
            "/learning-assets/{assetId}",
            get(routes::jobs_exports::download_learning_asset),
        )
        .route(
            "/staff-avatars/{userId}",
            get(routes::jobs_exports::download_staff_avatar),
        )
        // Wave E (Part 2) — Learning, Community, Patient Portal, Notifications, Dashboard & Public Auth
        .route(
            "/workspaces/learning",
            get(routes::portal_community_public::learning_workspace),
        )
        .route(
            "/actions/learning/assignLearningContentAction",
            post(routes::portal_community_public::assign_learning_content),
        )
        .route(
            "/actions/learning/updateLearningEnrollmentStatusAction",
            post(routes::portal_community_public::update_learning_enrollment_status),
        )
        .route(
            "/workspaces/community",
            get(routes::portal_community_public::community_workspace),
        )
        .route(
            "/actions/community/createCommunityPostAction",
            post(routes::portal_community_public::create_community_post),
        )
        .route(
            "/actions/community/addCommunityCommentAction",
            post(routes::portal_community_public::add_community_comment),
        )
        .route(
            "/actions/community/deleteCommunityPostAction",
            post(routes::portal_community_public::delete_community_post),
        )
        .route(
            "/workspaces/patient-app",
            get(routes::portal_community_public::patient_portal_workspace),
        )
        .route(
            "/actions/patient-app/confirmPortalAppointmentAction",
            post(routes::portal_community_public::confirm_portal_appointment).layer(retry()),
        )
        .route(
            "/actions/patient-app/payPortalInvoiceAction",
            post(routes::portal_community_public::pay_portal_invoice).layer(retry()),
        )
        .route(
            "/actions/patient-app/acceptPortalTreatmentAction",
            post(routes::portal_community_public::accept_portal_treatment).layer(retry()),
        )
        .route(
            "/actions/patient-app/renewPortalConsentAction",
            post(routes::portal_community_public::renew_portal_consent),
        )
        .route(
            "/actions/notifications/createInAppNotificationAction",
            post(routes::portal_community_public::create_in_app_notification),
        )
        .route(
            "/actions/dashboard/createWorkItemAction",
            post(routes::portal_community_public::create_work_item),
        )
        .route(
            "/actions/dashboard/completeWorkItemAction",
            post(routes::portal_community_public::complete_work_item),
        )
        .route(
            "/actions/dashboard/retryFailedNotificationAction",
            post(routes::portal_community_public::retry_failed_notification),
        )
        .route(
            "/actions/reset-password/resetPasswordAction",
            post(routes::portal_community_public::reset_password_action),
        )
        .route(
            "/actions/signup/createTrialAccountAction",
            post(routes::portal_community_public::signup_trial_action),
        )
        .route(
            "/actions/setup/completeFirstRunSetupAction",
            post(routes::portal_community_public::setup_initial_action),
        )
        .route(
            "/actions/demo/startDemoWorkspaceAction",
            post(routes::portal_community_public::start_demo_action),
        )
        // Wave E (Part 1) — Staff, Employee App, Settings & CRM
        .route(
            "/actions/staff/createPayrollRunFromAccrualsAction",
            post(routes::staff_employee_actions::create_payroll_run_from_accruals),
        )
        .route(
            "/actions/staff/updatePayrollPolicyAction",
            post(routes::staff_employee_actions::update_payroll_policy),
        )
        .route(
            "/actions/staff/importPayrollPoliciesAction",
            post(routes::staff_employee_actions::import_payroll_policies),
        )
        .route(
            "/actions/staff/createStaffShiftAction",
            post(routes::staff_employee_actions::create_staff_shift),
        )
        .route(
            "/actions/staff/clockInStaffAction",
            post(routes::staff_employee_actions::clock_in_staff),
        )
        .route(
            "/actions/staff/clockOutStaffAction",
            post(routes::staff_employee_actions::clock_out_staff),
        )
        .route(
            "/actions/staff/createLeaveRequestAction",
            post(routes::staff_employee_actions::create_leave_request),
        )
        .route(
            "/actions/staff/updateLeaveRequestStatusAction",
            post(routes::staff_employee_actions::update_leave_request_status),
        )
        .route(
            "/actions/staff/adjustAttendanceLogAction",
            post(routes::staff_employee_actions::adjust_attendance_log),
        )
        .route(
            "/actions/staff/approvePayrollRunAction",
            post(routes::staff_employee_actions::approve_payroll_run),
        )
        .route(
            "/actions/staff/markPayrollRunPaidAction",
            post(routes::staff_employee_actions::mark_payroll_run_paid),
        )
        .route(
            "/actions/staff/voidPayrollRunAction",
            post(routes::staff_employee_actions::void_payroll_run),
        )
        .route(
            "/actions/employee-app/clockInCurrentStaffAction",
            post(routes::staff_employee_actions::clock_in_current_staff),
        )
        .route(
            "/actions/employee-app/clockOutCurrentStaffAction",
            post(routes::staff_employee_actions::clock_out_current_staff),
        )
        .route(
            "/actions/employee-app/createCurrentStaffLeaveRequestAction",
            post(routes::staff_employee_actions::create_current_staff_leave_request),
        )
        .route(
            "/workspaces/settings",
            get(routes::settings_crm::settings_workspace),
        )
        .route(
            "/actions/settings/createOrganizationAction",
            post(routes::settings_crm::create_organization),
        )
        .route(
            "/actions/settings/createStaffAction",
            post(routes::settings_crm::create_staff),
        )
        .route(
            "/actions/settings/createStaffPasswordSetupLinkAction",
            post(routes::settings_crm::create_staff_password_setup_link),
        )
        .route(
            "/actions/settings/createClinicAction",
            post(routes::settings_crm::create_clinic),
        )
        .route(
            "/actions/settings/updateClinicAction",
            post(routes::settings_crm::update_clinic),
        )
        .route(
            "/actions/settings/toggleClinicStatusAction",
            post(routes::settings_crm::toggle_clinic_status),
        )
        .route(
            "/actions/settings/createChairAction",
            post(routes::settings_crm::create_chair),
        )
        .route(
            "/actions/settings/updateChairAction",
            post(routes::settings_crm::update_chair),
        )
        .route(
            "/actions/settings/toggleChairStatusAction",
            post(routes::settings_crm::toggle_chair_status),
        )
        .route(
            "/actions/settings/createChainAction",
            post(routes::settings_crm::create_chain),
        )
        .route(
            "/actions/settings/updateChainAction",
            post(routes::settings_crm::update_chain),
        )
        .route(
            "/actions/settings/toggleChainStatusAction",
            post(routes::settings_crm::toggle_chain_status),
        )
        .route(
            "/actions/settings/updateStaffRoleAction",
            post(routes::settings_crm::update_staff_role),
        )
        .route(
            "/actions/settings/toggleStaffStatusAction",
            post(routes::settings_crm::toggle_staff_status),
        )
        .route(
            "/actions/settings/createSourceCommissionPolicyAction",
            post(routes::settings_crm::create_source_commission_policy),
        )
        .route(
            "/actions/settings/toggleSourceCommissionPolicyAction",
            post(routes::settings_crm::toggle_source_commission_policy),
        )
        .route(
            "/actions/settings/generateSourceCommissionAccrualsAction",
            post(routes::settings_crm::generate_source_commission_accruals).layer(retry()),
        )
        .route(
            "/actions/settings/updateSourceCommissionAccrualStatusAction",
            post(routes::settings_crm::update_source_commission_accrual_status),
        )
        .route(
            "/actions/settings/sendNotificationTestAction",
            post(routes::settings_crm::send_notification_test),
        )
        .route("/workspaces/crm", get(routes::settings_crm::crm_workspace))
        .route(
            "/actions/crm/createCrmLeadAction",
            post(routes::settings_crm::create_crm_lead),
        )
        .route(
            "/actions/crm/addCrmActivityAction",
            post(routes::settings_crm::add_crm_activity),
        )
        .route(
            "/actions/crm/updateCrmLeadStatusAction",
            post(routes::settings_crm::update_crm_lead_status),
        )
        .route(
            "/actions/crm/convertCrmLeadToPatientAction",
            post(routes::settings_crm::convert_crm_lead_to_patient),
        )
        .route(
            "/actions/crm/generateCrmRecallTasksAction",
            post(routes::settings_crm::generate_crm_recall_tasks),
        )
        .fallback(api_not_found)
        .layer(DefaultBodyLimit::max(MAX_REQUEST_BODY_BYTES))
        .layer(RequestBodyLimitLayer::new(MAX_REQUEST_BODY_BYTES));

    let api_v1_uploads = Router::new()
        .route(
            "/actions/patient-files/uploadPatientFileAction",
            post(routes::forms_files_actions::upload_patient_file),
        )
        .route(
            "/actions/journey/createJourneyCommentAction",
            post(routes::clinical_actions::create_journey_comment),
        )
        .route(
            "/actions/accounting/createAccountingEntryAction",
            post(routes::accounting_payroll::create_accounting_entry),
        )
        .route(
            "/actions/learning/createLearningContentAction",
            post(routes::portal_community_public::create_learning_content),
        )
        .route(
            "/actions/settings/updateStaffProfileAction",
            post(routes::settings_crm::update_staff_profile),
        )
        .layer(DefaultBodyLimit::max(MAX_UPLOAD_BODY_BYTES))
        .layer(RequestBodyLimitLayer::new(MAX_UPLOAD_BODY_BYTES));

    // Server-to-server scheduled jobs authenticate with constant-time JOB_SECRET
    // and do not carry browser Origin headers.
    let api_v1_jobs = Router::new()
        .route(
            "/jobs/demo-cleanup",
            post(routes::jobs_exports::run_demo_cleanup_job),
        )
        .route(
            "/jobs/notifications",
            post(routes::jobs_exports::run_notifications_job),
        )
        .route(
            "/jobs/patient-file-gc",
            post(routes::jobs_exports::run_patient_file_gc_job),
        )
        .route("/jobs/recalls", post(routes::jobs_exports::run_recalls_job))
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
            get(routes::services_kept::get_bank_transfer_settings)
                .post(routes::services_kept::save_bank_transfer_settings),
        )
        .route(
            "/integrations/bank-transfer/qr",
            post(routes::services_kept::generate_bank_transfer_qr),
        )
        .route(
            "/lab/cases",
            get(routes::services_kept::list_lab_cases).post(routes::services_kept::create_lab_case),
        )
        .route(
            "/lab/cases/{caseId}/status",
            post(routes::services_kept::update_lab_case_status),
        )
        .route(
            "/lab/patients",
            post(routes::services_kept::search_lab_patients),
        )
        .route(
            "/sterilization/cycles",
            get(routes::services_kept::list_sterilization_cycles)
                .post(routes::services_kept::create_sterilization_cycle),
        )
        .route(
            "/sterilization/cycles/{cycleId}/status",
            post(routes::services_kept::update_sterilization_cycle_status),
        )
        .route(
            "/sterilization/instruments",
            get(routes::services_kept::list_sterilization_instruments)
                .post(routes::services_kept::create_sterilization_instrument),
        )
        .route(
            "/odontogram-assets/{fileName}",
            get(routes::jobs_exports::odontogram_asset),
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
            post(routes::jobs_exports::run_demo_cleanup_job),
        )
        .route(
            "/jobs/notifications",
            post(routes::jobs_exports::run_notifications_job),
        )
        .route(
            "/jobs/patient-file-gc",
            post(routes::jobs_exports::run_patient_file_gc_job),
        )
        .route("/jobs/recalls", post(routes::jobs_exports::run_recalls_job))
        .layer(DefaultBodyLimit::max(MAX_REQUEST_BODY_BYTES))
        .layer(RequestBodyLimitLayer::new(MAX_REQUEST_BODY_BYTES));

    let api_root = api_direct_jobs
        .merge(api_direct_browser)
        .nest("/v1", api_v1);

    let root_downloads_and_exports = Router::new()
        .route(
            "/patient-files/{fileId}",
            get(routes::forms_files_actions::download_patient_file),
        )
        .route(
            "/accounting-attachments/{entryId}",
            get(routes::jobs_exports::download_accounting_attachment),
        )
        .route(
            "/learning-assets/{assetId}",
            get(routes::jobs_exports::download_learning_asset),
        )
        .route(
            "/staff-avatars/{userId}",
            get(routes::jobs_exports::download_staff_avatar),
        )
        .route(
            "/billing/export",
            get(routes::billing_ws::export_billing_csv),
        )
        .route(
            "/reports/export",
            get(routes::jobs_exports::export_reports_csv),
        )
        .route(
            "/settings/source-commission-export",
            get(routes::jobs_exports::export_source_commission_csv),
        )
        .route(
            "/staff/payroll-export",
            get(routes::accounting_payroll::export_payroll_csv),
        )
        .route(
            "/staff/payroll-policy-export",
            get(routes::accounting_payroll::export_payroll_policy_csv),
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
