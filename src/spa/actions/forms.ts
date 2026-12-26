import { formDataToPayload, runFormAction, splitDelimitedList } from "../api";

export async function createFormTemplateAction(formData: FormData) {
  await runFormAction("/actions/forms/createFormTemplateAction", formData, {
    booleanFields: ["requiresSignature"],
    jsonFields: ["schema"],
    successNotice: "forms-template-created",
    errorNotice: "forms-database",
  });
}

export async function assignPatientFormAction(formData: FormData) {
  await runFormAction("/actions/forms/assignPatientFormAction", formData, {
    successNotice: "forms-assigned",
    errorNotice: "forms-database",
  });
}

export async function completePatientFormAction(formData: FormData) {
  await runFormAction("/actions/forms/completePatientFormAction", formData, {
    buildPayload: (fd) => {
      const base = formDataToPayload(fd);
      const rawResponses = String(fd.get("responses") ?? "").trim();
      let responses: unknown = { notes: rawResponses };
      if (rawResponses.startsWith("{") || rawResponses.startsWith("[")) {
        try {
          responses = JSON.parse(rawResponses);
        } catch {
          responses = { notes: rawResponses };
        }
      }
      return {
        ...base,
        responses,
        attachments: splitDelimitedList(fd.get("attachments")),
      };
    },
    successNotice: "forms-completed",
    errorNotice: "forms-database",
  });
}

export async function voidPatientFormAction(formData: FormData) {
  await runFormAction("/actions/forms/voidPatientFormAction", formData, {
    successNotice: "forms-voided",
    errorNotice: "forms-database",
  });
}
