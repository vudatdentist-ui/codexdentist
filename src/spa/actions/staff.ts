import { runFormAction } from "../api";

/** What the person is told when an action is refused rather than broken. */
const refused = {
  403: "staff-denied",
};

export async function createPayrollRunFromAccrualsAction(formData: FormData) {
  await runFormAction("/actions/staff/createPayrollRunFromAccrualsAction", formData, {
    basePath: "/staff",
    successNotice: "staff-payroll-created",
    errorNotice: "staff-database",
    statusNotices: { 400: "staff-payroll-empty", 403: "staff-denied", 409: "staff-payroll-overlap" },
  });
}

export async function updatePayrollPolicyAction(formData: FormData) {
  await runFormAction("/actions/staff/updatePayrollPolicyAction", formData, {
    basePath: "/staff",
    successNotice: "staff-payroll-policy-saved",
    errorNotice: "staff-database",
    statusNotices: refused,
  });
}

export async function importPayrollPoliciesAction(formData: FormData) {
  await runFormAction("/actions/staff/importPayrollPoliciesAction", formData, {
    basePath: "/staff",
    successNotice: "staff-payroll-policy-imported",
    errorNotice: "staff-database",
    statusNotices: { ...refused, 400: "staff-payroll-policy-import-failed" },
  });
}

export async function createStaffShiftAction(formData: FormData) {
  await runFormAction("/actions/staff/createStaffShiftAction", formData, {
    basePath: "/staff",
    successNotice: "staff-shift-created",
    errorNotice: "staff-database",
    statusNotices: { ...refused, 400: "staff-shift-missing", 404: "staff-profile-missing" },
  });
}

export async function clockInStaffAction(formData: FormData) {
  await runFormAction("/actions/staff/clockInStaffAction", formData, {
    basePath: "/staff",
    successNotice: "staff-clocked-in",
    errorNotice: "staff-database",
    statusNotices: { ...refused, 404: "staff-profile-missing", 409: "staff-attendance-open" },
  });
}

export async function clockOutStaffAction(formData: FormData) {
  await runFormAction("/actions/staff/clockOutStaffAction", formData, {
    basePath: "/staff",
    successNotice: "staff-clocked-out",
    errorNotice: "staff-database",
    statusNotices: { ...refused, 404: "staff-attendance-missing" },
  });
}

export async function createLeaveRequestAction(formData: FormData) {
  await runFormAction("/actions/staff/createLeaveRequestAction", formData, {
    basePath: "/staff",
    successNotice: "staff-leave-created",
    errorNotice: "staff-database",
    statusNotices: { ...refused, 400: "staff-leave-missing", 404: "staff-profile-missing" },
  });
}

export async function updateLeaveRequestStatusAction(formData: FormData) {
  await runFormAction("/actions/staff/updateLeaveRequestStatusAction", formData, {
    basePath: "/staff",
    successNotice: (_data, formData) =>
      formData.get("status") === "APPROVED" ? "staff-leave-approved" : "staff-leave-rejected",
    errorNotice: "staff-database",
    statusNotices: refused,
  });
}

export async function adjustAttendanceLogAction(formData: FormData) {
  await runFormAction("/actions/staff/adjustAttendanceLogAction", formData, {
    basePath: "/staff",
    successNotice: "staff-attendance-adjusted",
    errorNotice: "staff-database",
    statusNotices: refused,
  });
}

export async function approvePayrollRunAction(formData: FormData) {
  await runFormAction("/actions/staff/approvePayrollRunAction", formData, {
    basePath: "/staff",
    successNotice: "staff-payroll-approved",
    errorNotice: "staff-database",
    statusNotices: { 403: "staff-payroll-self", 404: "staff-payroll-run-missing", 409: "staff-payroll-run-missing" },
  });
}

export async function markPayrollRunPaidAction(formData: FormData) {
  await runFormAction("/actions/staff/markPayrollRunPaidAction", formData, {
    basePath: "/staff",
    successNotice: "staff-payroll-paid",
    errorNotice: "staff-database",
    statusNotices: { 403: "staff-payroll-self", 404: "staff-payroll-run-missing", 409: "staff-payroll-run-missing" },
  });
}

export async function voidPayrollRunAction(formData: FormData) {
  await runFormAction("/actions/staff/voidPayrollRunAction", formData, {
    basePath: "/staff",
    successNotice: "staff-payroll-voided",
    errorNotice: "staff-database",
    statusNotices: { 403: "staff-denied", 404: "staff-payroll-run-missing", 409: "staff-payroll-run-missing" },
  });
}
