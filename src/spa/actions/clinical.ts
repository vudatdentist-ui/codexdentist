import { runFormAction, withNotice } from "../api";

export async function createClinicalNoteAction(formData: FormData) {
  const patientId = String(formData.get("patientId") ?? "");
  await runFormAction("/actions/clinical/createClinicalNoteAction", formData, {
    splitFields: ["odontogramTeeth"],
    booleanFields: ["updateTreatmentPlan", "finalize"],
    successRedirect: () => withNotice("/journey", "clinical-note-created", { patientId }),
    errorRedirect: () => withNotice("/journey", "clinical-database", { patientId }),
  });
}

export async function lockClinicalNoteAction(formData: FormData) {
  const patientId = String(formData.get("patientId") ?? "");
  await runFormAction("/actions/clinical/lockClinicalNoteAction", formData, {
    successRedirect: () => withNotice("/journey", "clinical-note-locked", { patientId }),
    errorRedirect: () => withNotice("/journey", "clinical-database", { patientId }),
  });
}

export async function amendClinicalNoteAction(formData: FormData) {
  const patientId = String(formData.get("patientId") ?? "");
  await runFormAction("/actions/clinical/amendClinicalNoteAction", formData, {
    successRedirect: () => withNotice("/journey", "clinical-note-amended", { patientId }),
    errorRedirect: () => withNotice("/journey", "clinical-database", { patientId }),
  });
}
