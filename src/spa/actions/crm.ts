import { runFormAction } from "../api";

export async function createCrmLeadAction(formData: FormData) {
  await runFormAction("/actions/crm/createCrmLeadAction", formData, {
    basePath: "/crm",
    successNotice: "crm-lead-created",
    errorNotice: "crm-database",
  });
}

export async function addCrmActivityAction(formData: FormData) {
  await runFormAction("/actions/crm/addCrmActivityAction", formData, {
    basePath: "/crm",
    successNotice: "crm-activity-created",
    errorNotice: "crm-database",
  });
}

export async function updateCrmLeadStatusAction(formData: FormData) {
  await runFormAction("/actions/crm/updateCrmLeadStatusAction", formData, {
    basePath: "/crm",
    successNotice: "crm-lead-updated",
    errorNotice: "crm-database",
  });
}

export async function convertCrmLeadToPatientAction(formData: FormData) {
  await runFormAction("/actions/crm/convertCrmLeadToPatientAction", formData, {
    basePath: "/crm",
    successNotice: "crm-lead-converted",
    errorNotice: "crm-database",
  });
}

export async function generateCrmRecallTasksAction() {
  await runFormAction("/actions/crm/generateCrmRecallTasksAction", undefined, {
    basePath: "/crm",
    successNotice: "crm-recalls-generated",
    errorNotice: "crm-database",
  });
}
