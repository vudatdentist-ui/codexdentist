import { runFormAction } from "../api";

export async function createServiceCatalogItemAction(formData: FormData) {
  await runFormAction("/actions/services/createServiceCatalogItemAction", formData, {
    basePath: "/services",
    successNotice: "services-item-created",
    errorNotice: "services-database",
  });
}

export async function updateServiceCatalogItemAction(formData: FormData) {
  await runFormAction("/actions/services/updateServiceCatalogItemAction", formData, {
    basePath: "/services",
    successNotice: "services-item-updated",
    errorNotice: "services-database",
  });
}

export async function deleteServiceCatalogItemAction(formData: FormData) {
  await runFormAction("/actions/services/deleteServiceCatalogItemAction", formData, {
    basePath: "/services",
    successNotice: "services-item-deleted",
    errorNotice: "services-database",
  });
}

export async function addServiceStepAction(formData: FormData) {
  await runFormAction("/actions/services/addServiceStepAction", formData, {
    basePath: "/services",
    successNotice: "services-step-added",
    errorNotice: "services-database",
  });
}

export async function updateServiceStepAction(formData: FormData) {
  await runFormAction("/actions/services/updateServiceStepAction", formData, {
    basePath: "/services",
    successNotice: "services-step-updated",
    errorNotice: "services-database",
  });
}

export async function addServiceMaterialAction(formData: FormData) {
  await runFormAction("/actions/services/addServiceMaterialAction", formData, {
    basePath: "/services",
    successNotice: "services-material-added",
    errorNotice: "services-database",
  });
}

export async function createCompensationPolicyAction(formData: FormData) {
  await runFormAction("/actions/services/createCompensationPolicyAction", formData, {
    basePath: "/services",
    successNotice: "services-policy-created",
    errorNotice: "services-database",
  });
}

export async function deleteCompensationPolicyAction(formData: FormData) {
  await runFormAction("/actions/services/deleteCompensationPolicyAction", formData, {
    basePath: "/services",
    successNotice: "services-policy-deleted",
    errorNotice: "services-database",
  });
}
