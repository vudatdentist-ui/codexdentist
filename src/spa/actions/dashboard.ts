import { runFormAction } from "../api";

export async function createWorkItemAction(formData: FormData) {
  await runFormAction("/actions/dashboard/createWorkItemAction", formData, {
    basePath: "/dashboard",
    successNotice: "dashboard-work-item-created",
    errorNotice: "dashboard-database",
  });
}

export async function completeWorkItemAction(formData: FormData) {
  await runFormAction("/actions/dashboard/completeWorkItemAction", formData, {
    basePath: "/dashboard",
    successNotice: "dashboard-work-item-completed",
    errorNotice: "dashboard-database",
  });
}

export async function retryFailedNotificationAction(formData: FormData) {
  await runFormAction("/actions/dashboard/retryFailedNotificationAction", formData, {
    basePath: "/dashboard",
    successNotice: "dashboard-notification-retried",
    errorNotice: "dashboard-database",
  });
}
