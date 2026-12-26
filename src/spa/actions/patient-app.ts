import { runFormAction } from "../api";

export async function confirmPortalAppointmentAction(formData: FormData) {
  await runFormAction("/actions/patient-app/confirmPortalAppointmentAction", formData, {
    basePath: "/patient-app",
    successNotice: "portal-appointment-confirmed",
    errorNotice: "portal-database",
    statusNotices: { 404: "portal-appointment-not-found" },
  });
}

export async function acceptPortalTreatmentAction(formData: FormData) {
  await runFormAction("/actions/patient-app/acceptPortalTreatmentAction", formData, {
    basePath: "/patient-app",
    successNotice: "portal-plan-accepted",
    errorNotice: "portal-database",
    statusNotices: { 404: "portal-plan-not-found" },
  });
}

export async function renewPortalConsentAction(formData: FormData) {
  await runFormAction("/actions/patient-app/renewPortalConsentAction", formData, {
    basePath: "/patient-app",
    successNotice: "portal-consent-renewed",
    errorNotice: "portal-database",
    statusNotices: { 404: "portal-patient-not-found" },
  });
}
