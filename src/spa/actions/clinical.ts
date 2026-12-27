import { runFormAction, withNotice } from "../api";

const refused = ({ status }: { status: number }) => status === 403 ? "journey-denied" : "journey-database";

export async function createClinicalNoteAction(formData: FormData) {
  const patientId = String(formData.get("patientId") ?? "");
  formData.set("updateTreatmentPlan", String(formData.has("treatmentGoal") || formData.has("treatmentPlan")));
  await runFormAction("/actions/clinical/createClinicalNoteAction", formData, {
    splitFields: ["odontogramTeeth"],
    booleanFields: ["updateTreatmentPlan", "finalize"],
    successRedirect: () => withNotice("/journey", "clinical-created", { patientId }),
    errorRedirect: (error) => withNotice("/journey", error.status === 400 ? "clinical-empty" : refused(error), { patientId }),
  });
}

export async function lockClinicalNoteAction(formData: FormData) {
  const patientId = String(formData.get("patientId") ?? "");
  await runFormAction("/actions/clinical/lockClinicalNoteAction", formData, {
    successRedirect: () => withNotice("/journey", "clinical-locked", { patientId }),
    errorRedirect: (error) => withNotice("/journey", refused(error), { patientId }),
  });
}

/** Adds to a finished exam note; the note itself is never changed. */
export async function amendClinicalNoteAction(formData: FormData) {
  const patientId = String(formData.get("patientId") ?? "");
  return runFormAction("/actions/clinical/amendClinicalNoteAction", formData, {
    successRedirect: () => withNotice("/journey", "clinical-note-amended", { patientId }),
    errorRedirect: (error) => withNotice("/journey", refused(error), { patientId }),
  });
}
