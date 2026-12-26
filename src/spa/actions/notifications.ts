import { runFormAction } from "../api";

export async function createInAppNotificationAction(formData: FormData) {
  await runFormAction("/actions/notifications/createInAppNotificationAction", formData, {
    arrayFields: ["targetUserIds", "targetRoles", "targetClinicIds", "targetChainIds"],
    booleanFields: ["targetSystem"],
    successNotice: "notification-sent",
    errorNotice: "notification-database",
  });
}
