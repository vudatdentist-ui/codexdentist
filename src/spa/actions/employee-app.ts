import { runFormAction } from "../api";

export async function clockInCurrentStaffAction(formData: FormData) {
  await runFormAction("/actions/employee-app/clockInCurrentStaffAction", formData, {
    basePath: "/employee-app",
    successNotice: "staff-clocked-in",
    errorNotice: "staff-database",
    statusNotices: { 404: "staff-profile-missing", 409: "staff-attendance-open" },
  });
}

export async function clockOutCurrentStaffAction(formData: FormData) {
  await runFormAction("/actions/employee-app/clockOutCurrentStaffAction", formData, {
    basePath: "/employee-app",
    successNotice: "staff-clocked-out",
    errorNotice: "staff-database",
    statusNotices: { 404: "staff-attendance-missing" },
  });
}

export async function createCurrentStaffLeaveRequestAction(formData: FormData) {
  await runFormAction("/actions/employee-app/createCurrentStaffLeaveRequestAction", formData, {
    basePath: "/employee-app",
    successNotice: "staff-leave-created",
    errorNotice: "staff-database",
    statusNotices: { 400: "staff-leave-missing", 404: "staff-profile-missing" },
  });
}
