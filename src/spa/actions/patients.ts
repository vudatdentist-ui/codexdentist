import { runFormAction, withNotice } from "../api";

/** Why a record was not saved, when there is something the person can do about it. */
function refusal(message: string | undefined) {
  if (/phone number already exists/.test(message ?? "")) return "patient-phone-exists";
  if (/national ID already exists/.test(message ?? "")) return "patient-national-id-exists";
  if (/changed by someone else/.test(message ?? "")) return "patient-changed-conflict";
  return "patient-database";
}

export async function createPatientAction(formData: FormData) {
  await runFormAction<{ id?: string }>("/actions/patients/createPatientAction", formData, {
    successRedirect: (data) => withNotice("/patients", "patient-created", { patientId: data.id }),
    errorRedirect: ({ message }) => withNotice("/patients", refusal(message)),
  });
}

export async function updatePatientAction(formData: FormData) {
  const patientId = String(formData.get("patientId") ?? "");
  await runFormAction("/actions/patients/updatePatientAction", formData, {
    successRedirect: () => withNotice("/patients", "patient-updated", { patientId }),
    errorRedirect: ({ message }) => withNotice("/patients", refusal(message), { patientId }),
  });
}

export async function updatePatientConsentAction(formData: FormData) {
  const patientId = String(formData.get("patientId") ?? "");
  await runFormAction("/actions/patients/updatePatientConsentAction", formData, {
    successRedirect: () => withNotice("/patients", "patient-consent-updated", { patientId }),
    errorRedirect: () => withNotice("/patients", "patient-database", { patientId }),
  });
}

export async function updatePatientLeadSourceAction(formData: FormData) {
  const patientId = String(formData.get("patientId") ?? "");
  await runFormAction("/actions/patients/updatePatientLeadSourceAction", formData, {
    successRedirect: () => withNotice("/patients", "patient-source-updated", { patientId }),
    errorRedirect: () => withNotice("/patients", "patient-database", { patientId }),
  });
}
