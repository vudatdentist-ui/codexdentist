import { runFormAction, withNotice } from "../api";

/** The account change is saved even when the setup email could not be sent. */
function setupNotice(success: string) {
  return (data: { status?: string }) =>
    withNotice(
      "/settings",
      data.status === "failed" || data.status === "disabled" ? "settings-password-link-undelivered" : success,
    );
}

export async function createOrganizationAction(formData: FormData) {
  await runFormAction("/actions/settings/createOrganizationAction", formData, {
    basePath: "/settings",
    successRedirect: setupNotice("settings-organization-created"),
    errorNotice: "settings-database",
  });
}

export async function createStaffAction(formData: FormData) {
  await runFormAction("/actions/settings/createStaffAction", formData, {
    arrayFields: ["assignmentRoles"],
    basePath: "/settings",
    successRedirect: setupNotice("settings-staff-created"),
    errorNotice: "settings-database",
  });
}

export async function createStaffPasswordSetupLinkAction(formData: FormData) {
  await runFormAction("/actions/settings/createStaffPasswordSetupLinkAction", formData, {
    basePath: "/settings",
    successRedirect: setupNotice("settings-password-link-created"),
    errorNotice: "settings-database",
  });
}

export async function createClinicAction(formData: FormData) {
  await runFormAction("/actions/settings/createClinicAction", formData, {
    basePath: "/settings",
    successNotice: "settings-clinic-created",
    errorNotice: "settings-database",
  });
}

export async function updateClinicAction(formData: FormData) {
  await runFormAction("/actions/settings/updateClinicAction", formData, {
    basePath: "/settings",
    successNotice: "settings-clinic-updated",
    errorNotice: "settings-database",
  });
}

export async function toggleClinicStatusAction(formData: FormData) {
  await runFormAction("/actions/settings/toggleClinicStatusAction", formData, {
    basePath: "/settings",
    successNotice: "settings-clinic-status-updated",
    errorNotice: "settings-database",
  });
}

export async function createChairAction(formData: FormData) {
  await runFormAction("/actions/settings/createChairAction", formData, {
    basePath: "/settings",
    successNotice: "settings-chair-created",
    errorNotice: "settings-database",
  });
}

export async function updateChairAction(formData: FormData) {
  await runFormAction("/actions/settings/updateChairAction", formData, {
    basePath: "/settings",
    successNotice: "settings-chair-updated",
    errorNotice: "settings-database",
  });
}

export async function toggleChairStatusAction(formData: FormData) {
  await runFormAction("/actions/settings/toggleChairStatusAction", formData, {
    basePath: "/settings",
    successNotice: "settings-chair-status-updated",
    errorNotice: "settings-database",
  });
}

export async function createChainAction(formData: FormData) {
  await runFormAction("/actions/settings/createChainAction", formData, {
    basePath: "/settings",
    successRedirect: setupNotice("settings-chain-created"),
    errorNotice: "settings-database",
  });
}

export async function updateChainAction(formData: FormData) {
  await runFormAction("/actions/settings/updateChainAction", formData, {
    basePath: "/settings",
    successNotice: "settings-chain-updated",
    errorNotice: "settings-database",
  });
}

export async function toggleChainStatusAction(formData: FormData) {
  await runFormAction("/actions/settings/toggleChainStatusAction", formData, {
    basePath: "/settings",
    successNotice: "settings-chain-status-updated",
    errorNotice: "settings-database",
  });
}

export async function updateStaffRoleAction(formData: FormData) {
  await runFormAction("/actions/settings/updateStaffRoleAction", formData, {
    arrayFields: ["assignmentRoles"],
    basePath: "/settings",
    successNotice: "settings-staff-role-updated",
    errorNotice: "settings-database",
  });
}

export async function updateStaffProfileAction(formData: FormData) {
  await runFormAction("/actions/settings/updateStaffProfileAction", formData, {
    basePath: "/settings",
    successNotice: "settings-staff-profile-updated",
    errorNotice: "settings-database",
    statusNotices: { 403: "settings-profile-salary-denied" },
  });
}

export async function toggleStaffStatusAction(formData: FormData) {
  await runFormAction("/actions/settings/toggleStaffStatusAction", formData, {
    basePath: "/settings",
    successNotice: "settings-staff-status-updated",
    errorNotice: "settings-database",
  });
}

export async function createSourceCommissionPolicyAction(formData: FormData) {
  await runFormAction("/actions/settings/createSourceCommissionPolicyAction", formData, {
    basePath: "/settings",
    successNotice: "settings-commission-policy-created",
    errorNotice: "settings-database",
  });
}

export async function toggleSourceCommissionPolicyAction(formData: FormData) {
  await runFormAction("/actions/settings/toggleSourceCommissionPolicyAction", formData, {
    basePath: "/settings",
    successNotice: "settings-commission-policy-updated",
    errorNotice: "settings-database",
  });
}

export async function generateSourceCommissionAccrualsAction() {
  await runFormAction("/actions/settings/generateSourceCommissionAccrualsAction", undefined, {
    basePath: "/settings",
    successNotice: "settings-commission-accruals-generated",
    errorNotice: "settings-database",
  });
}

export async function updateSourceCommissionAccrualStatusAction(formData: FormData) {
  await runFormAction("/actions/settings/updateSourceCommissionAccrualStatusAction", formData, {
    basePath: "/settings",
    successNotice: "settings-commission-accrual-updated",
    errorNotice: "settings-database",
  });
}

export async function sendNotificationTestAction(formData: FormData) {
  await runFormAction("/actions/settings/sendNotificationTestAction", formData, {
    basePath: "/settings",
    successNotice: "settings-notification-test-sent",
    errorNotice: "settings-database",
  });
}
