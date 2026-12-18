import { runFormAction } from "../api";

export async function confirmPortalAppointmentAction(formData: FormData) {
  await runFormAction("/actions/patient-app/confirmPortalAppointmentAction", formData, {
    basePath: "/patient-app",
    successNotice: "portal-appointment-confirmed",
    errorNotice: "portal-database",
  });
}

export async function payPortalInvoiceAction(formData: FormData) {
  await runFormAction("/actions/patient-app/payPortalInvoiceAction", formData, {
    basePath: "/patient-app",
    successNotice: "portal-invoice-paid",
    errorNotice: "portal-database",
  });
}

export async function acceptPortalTreatmentAction(formData: FormData) {
  await runFormAction("/actions/patient-app/acceptPortalTreatmentAction", formData, {
    basePath: "/patient-app",
    successNotice: "portal-treatment-accepted",
    errorNotice: "portal-database",
  });
}

export async function renewPortalConsentAction(formData: FormData) {
  await runFormAction("/actions/patient-app/renewPortalConsentAction", formData, {
    basePath: "/patient-app",
    successNotice: "portal-consent-renewed",
    errorNotice: "portal-database",
  });
}
