import { runFormAction, withNotice } from "../api";

export async function createClinicalNoteAction(formData: FormData) {
  const patientId = String(formData.get("patientId") ?? "");
  formData.set("updateTreatmentPlan", String(formData.has("treatmentGoal") || formData.has("treatmentPlan")));
  await runFormAction("/actions/clinical/createClinicalNoteAction", formData, {
    splitFields: ["odontogramTeeth"],
    booleanFields: ["updateTreatmentPlan", "finalize"],
    successRedirect: () => withNotice("/journey", "clinical-created", { patientId }),
    errorRedirect: () => withNotice("/journey", "journey-database", { patientId }),
  });
}

export async function lockClinicalNoteAction(formData: FormData) {
  const patientId = String(formData.get("patientId") ?? "");
  await runFormAction("/actions/clinical/lockClinicalNoteAction", formData, {
    successRedirect: () => withNotice("/journey", "clinical-locked", { patientId }),
    errorRedirect: () => withNotice("/journey", "journey-database", { patientId }),
  });
}

export async function amendClinicalNoteAction(formData: FormData) {
  const patientId = String(formData.get("patientId") ?? "");
  await runFormAction("/actions/clinical/amendClinicalNoteAction", formData, {
    successRedirect: () => withNotice("/journey", "clinical-note-amended", { patientId }),
    errorRedirect: () => withNotice("/journey", "journey-database", { patientId }),
  });
}
