import { runFormAction } from "../api";

/** What the person is told when an action is refused rather than broken. */
const refused = {
  400: "services-missing",
  403: "services-denied",
  404: "services-not-found",
};

export async function createServiceCatalogItemAction(formData: FormData) {
  await runFormAction("/actions/services/createServiceCatalogItemAction", formData, {
    basePath: "/services",
    successNotice: "services-service-saved",
    errorNotice: "services-database",
    statusNotices: refused,
  });
}

export async function updateServiceCatalogItemAction(formData: FormData) {
  await runFormAction("/actions/services/updateServiceCatalogItemAction", formData, {
    basePath: "/services",
    successNotice: "services-service-saved",
    errorNotice: "services-database",
    statusNotices: refused,
  });
}

export async function deleteServiceCatalogItemAction(formData: FormData) {
  await runFormAction("/actions/services/deleteServiceCatalogItemAction", formData, {
    basePath: "/services",
    successNotice: "services-deleted",
    errorNotice: "services-database",
    statusNotices: refused,
  });
}

export async function addServiceStepAction(formData: FormData) {
  await runFormAction("/actions/services/addServiceStepAction", formData, {
    basePath: "/services",
    successNotice: "services-step-saved",
    errorNotice: "services-database",
    statusNotices: refused,
  });
}

export async function updateServiceStepAction(formData: FormData) {
  await runFormAction("/actions/services/updateServiceStepAction", formData, {
    basePath: "/services",
    successNotice: "services-step-saved",
    errorNotice: "services-database",
    statusNotices: refused,
  });
}

export async function addServiceMaterialAction(formData: FormData) {
  await runFormAction("/actions/services/addServiceMaterialAction", formData, {
    basePath: "/services",
    successNotice: "services-material-saved",
    errorNotice: "services-database",
    statusNotices: refused,
  });
}

export async function createCompensationPolicyAction(formData: FormData) {
  await runFormAction("/actions/services/createCompensationPolicyAction", formData, {
    basePath: "/services",
    successNotice: "services-policy-saved",
    errorNotice: "services-database",
    statusNotices: refused,
  });
}

export async function deleteCompensationPolicyAction(formData: FormData) {
  await runFormAction("/actions/services/deleteCompensationPolicyAction", formData, {
    basePath: "/services",
    successNotice: "services-policy-deleted",
    errorNotice: "services-database",
    statusNotices: refused,
  });
}
