import { runFormAction } from "../api";

export async function createWorkItemAction(formData: FormData) {
  await runFormAction("/actions/dashboard/createWorkItemAction", formData, {
    basePath: "/dashboard",
    successNotice: "task-created",
    errorNotice: "task-database",
  });
}

export async function completeWorkItemAction(formData: FormData) {
  await runFormAction("/actions/dashboard/completeWorkItemAction", formData, {
    basePath: "/dashboard",
    successNotice: "task-completed",
    errorNotice: "task-database",
  });
}

export async function retryFailedNotificationAction(formData: FormData) {
  await runFormAction("/actions/dashboard/retryFailedNotificationAction", formData, {
    basePath: "/dashboard",
    successNotice: "notification-retried",
    errorNotice: "task-database",
  });
}
