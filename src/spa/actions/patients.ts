import { runFormAction, withNotice } from "../api";

export async function createPatientAction(formData: FormData) {
  await runFormAction<{ id?: string }>("/actions/patients/createPatientAction", formData, {
    successRedirect: (data) => withNotice("/patients", "patient-created", { patientId: data.id }),
    errorRedirect: () => withNotice("/patients", "patient-database"),
  });
}

export async function updatePatientAction(formData: FormData) {
  const patientId = String(formData.get("patientId") ?? "");
  await runFormAction("/actions/patients/updatePatientAction", formData, {
    successRedirect: () => withNotice("/patients", "patient-updated", { patientId }),
    errorRedirect: () => withNotice("/patients", "patient-database", { patientId }),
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
