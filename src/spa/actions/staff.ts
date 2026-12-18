import { runFormAction } from "../api";

export async function createPayrollRunFromAccrualsAction(formData: FormData) {
  await runFormAction("/actions/staff/createPayrollRunFromAccrualsAction", formData, {
    basePath: "/staff",
    successNotice: "staff-payroll-created",
    errorNotice: "staff-database",
  });
}

export async function updatePayrollPolicyAction(formData: FormData) {
  await runFormAction("/actions/staff/updatePayrollPolicyAction", formData, {
    basePath: "/staff",
    successNotice: "staff-policy-updated",
    errorNotice: "staff-database",
  });
}

export async function importPayrollPoliciesAction(formData: FormData) {
  await runFormAction("/actions/staff/importPayrollPoliciesAction", formData, {
    basePath: "/staff",
    successNotice: "staff-policy-imported",
    errorNotice: "staff-database",
  });
}

export async function createStaffShiftAction(formData: FormData) {
  await runFormAction("/actions/staff/createStaffShiftAction", formData, {
    basePath: "/staff",
    successNotice: "staff-shift-created",
    errorNotice: "staff-database",
  });
}

export async function clockInStaffAction(formData: FormData) {
  await runFormAction("/actions/staff/clockInStaffAction", formData, {
    basePath: "/staff",
    successNotice: "staff-clocked-in",
    errorNotice: "staff-database",
  });
}

export async function clockOutStaffAction(formData: FormData) {
  await runFormAction("/actions/staff/clockOutStaffAction", formData, {
    basePath: "/staff",
    successNotice: "staff-clocked-out",
    errorNotice: "staff-database",
  });
}

export async function createLeaveRequestAction(formData: FormData) {
  await runFormAction("/actions/staff/createLeaveRequestAction", formData, {
    basePath: "/staff",
    successNotice: "staff-leave-created",
    errorNotice: "staff-database",
  });
}

export async function updateLeaveRequestStatusAction(formData: FormData) {
  await runFormAction("/actions/staff/updateLeaveRequestStatusAction", formData, {
    basePath: "/staff",
    successNotice: "staff-leave-updated",
    errorNotice: "staff-database",
  });
}

export async function adjustAttendanceLogAction(formData: FormData) {
  await runFormAction("/actions/staff/adjustAttendanceLogAction", formData, {
    basePath: "/staff",
    successNotice: "staff-attendance-adjusted",
    errorNotice: "staff-database",
  });
}

export async function approvePayrollRunAction(formData: FormData) {
  await runFormAction("/actions/staff/approvePayrollRunAction", formData, {
    basePath: "/staff",
    successNotice: "staff-payroll-approved",
    errorNotice: "staff-database",
  });
}

export async function markPayrollRunPaidAction(formData: FormData) {
  await runFormAction("/actions/staff/markPayrollRunPaidAction", formData, {
    basePath: "/staff",
    successNotice: "staff-payroll-paid",
    errorNotice: "staff-database",
  });
}

export async function voidPayrollRunAction(formData: FormData) {
  await runFormAction("/actions/staff/voidPayrollRunAction", formData, {
    basePath: "/staff",
    successNotice: "staff-payroll-voided",
    errorNotice: "staff-database",
  });
}
