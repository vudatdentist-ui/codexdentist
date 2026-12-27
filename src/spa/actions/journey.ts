import { runFormAction, withNotice } from "../api";

type Refusal = { status: number; message?: string };

/** Says why a change was refused when the server gave a reason the clinic can act on. */
const refusal = (reasons: ReadonlyArray<readonly [RegExp, string]> = []) => ({ status, message = "" }: Refusal) =>
  status === 403 ? "journey-denied" : reasons.find(([pattern]) => pattern.test(message))?.[1] ?? "journey-database";
const serviceRefused = refusal([[/at least one target/, "journey-service-missing"]]);
const discountRefused = refusal([[/price is locked/, "journey-service-price-locked"]]);
const deleteRefused = refusal([[/cannot be deleted/, "journey-service-delete-locked"]]);
const progressRefused = refusal([[/cannot regress/, "journey-progress-regression"], [/performedById are required|participants are invalid/, "journey-progress-missing"]]);
const commentRefused: Partial<Record<number, string>> = {
  400: "journey-comment-missing",
  403: "journey-denied",
  413: "files-too-large",
  415: "files-unsupported",
};

export async function createJourneyCommentAction(formData: FormData) {
  const patientId = String(formData.get("patientId") ?? "");
  return runFormAction("/actions/journey/createJourneyCommentAction", formData, {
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
    errorRedirect: (error) => withNotice("/journey", serviceRefused(error), { patientId }),
  });
}

export async function updateJourneyTreatmentServiceDiscountAction(formData: FormData) {
  const patientId = String(formData.get("patientId") ?? "");
  await runFormAction("/actions/journey/updateJourneyTreatmentServiceDiscountAction", formData, {
    numberFields: ["discount"],
    successRedirect: () => withNotice("/journey", "journey-discount-updated", { patientId }),
    errorRedirect: (error) => withNotice("/journey", discountRefused(error), { patientId }),
  });
}

export async function deleteJourneyTreatmentServiceAction(formData: FormData) {
  const patientId = String(formData.get("patientId") ?? "");
  await runFormAction("/actions/journey/deleteJourneyTreatmentServiceAction", formData, {
    successRedirect: () => withNotice("/journey", "journey-service-deleted", { patientId }),
    errorRedirect: (error) => withNotice("/journey", deleteRefused(error), { patientId }),
  });
}

export async function recordJourneyServiceProgressAction(formData: FormData) {
  const patientId = String(formData.get("patientId") ?? "");
  return runFormAction("/actions/journey/recordJourneyServiceProgressAction", formData, {
    numberFields: ["toProgressPercent"],
    successRedirect: () => withNotice("/journey", "journey-progress-recorded", { patientId }),
    errorRedirect: (error) => withNotice("/journey", progressRefused(error), { patientId }),
  });
}
