import { runFormAction } from "../api";

export async function clockInCurrentStaffAction(formData: FormData) {
  await runFormAction("/actions/employee-app/clockInCurrentStaffAction", formData, {
    basePath: "/employee-app",
    successNotice: "employee-clocked-in",
    errorNotice: "employee-database",
  });
}

export async function clockOutCurrentStaffAction(formData: FormData) {
  await runFormAction("/actions/employee-app/clockOutCurrentStaffAction", formData, {
    basePath: "/employee-app",
    successNotice: "employee-clocked-out",
    errorNotice: "employee-database",
  });
}

export async function createCurrentStaffLeaveRequestAction(formData: FormData) {
  await runFormAction("/actions/employee-app/createCurrentStaffLeaveRequestAction", formData, {
    basePath: "/employee-app",
    successNotice: "employee-leave-created",
    errorNotice: "employee-database",
  });
}
