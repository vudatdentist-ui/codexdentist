import { runFormAction, withNotice } from "../api";

export async function updateJourneyStateAction(formData: FormData) {
  const patientId = String(formData.get("patientId") ?? "");
  await runFormAction("/actions/journey/updateJourneyStateAction", formData, {
    splitFields: ["odontogramTeeth"],
    successRedirect: () => withNotice("/journey", "journey-state-saved", { patientId }),
    errorRedirect: () => withNotice("/journey", "journey-database", { patientId }),
  });
}

const commentRefused: Partial<Record<number, string>> = {
  403: "journey-denied",
  413: "files-too-large",
  415: "files-unsupported",
};

export async function createJourneyCommentAction(formData: FormData) {
  const patientId = String(formData.get("patientId") ?? "");
  await runFormAction("/actions/journey/createJourneyCommentAction", formData, {
    arrayFields: ["patientFileIds"],
    successRedirect: () => withNotice("/journey", "journey-comment-created", { patientId }),
    errorRedirect: ({ status }) => withNotice("/journey", commentRefused[status] ?? "journey-database", { patientId }),
  });
}

export async function createJourneyTreatmentServicesAction(formData: FormData) {
  const patientId = String(formData.get("patientId") ?? "");
  await runFormAction("/actions/journey/createJourneyTreatmentServicesAction", formData, {
    buildPayload: (form) => ({
      ...Object.fromEntries(form),
      targets: form.getAll("targets").flatMap(value => String(value).split(/\r?\n/)).map(t => t.trim()).filter(Boolean),
    }),
    successRedirect: () => withNotice("/journey", "journey-service-created", { patientId }),
    errorRedirect: () => withNotice("/journey", "journey-database", { patientId }),
  });
}

export async function updateJourneyTreatmentServiceDiscountAction(formData: FormData) {
  const patientId = String(formData.get("patientId") ?? "");
  await runFormAction("/actions/journey/updateJourneyTreatmentServiceDiscountAction", formData, {
    numberFields: ["discount"],
    successRedirect: () => withNotice("/journey", "journey-discount-updated", { patientId }),
    errorRedirect: () => withNotice("/journey", "journey-database", { patientId }),
  });
}

export async function deleteJourneyTreatmentServiceAction(formData: FormData) {
  const patientId = String(formData.get("patientId") ?? "");
  await runFormAction("/actions/journey/deleteJourneyTreatmentServiceAction", formData, {
    successRedirect: () => withNotice("/journey", "journey-service-deleted", { patientId }),
    errorRedirect: () => withNotice("/journey", "journey-database", { patientId }),
  });
}

export async function recordJourneyServiceProgressAction(formData: FormData) {
  const patientId = String(formData.get("patientId") ?? "");
  await runFormAction("/actions/journey/recordJourneyServiceProgressAction", formData, {
    numberFields: ["toProgressPercent"],
    successRedirect: () => withNotice("/journey", "journey-progress-recorded", { patientId }),
    errorRedirect: () => withNotice("/journey", "journey-database", { patientId }),
  });
}
