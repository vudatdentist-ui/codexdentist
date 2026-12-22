import { runFormAction } from "../api";

export async function createAppointmentAction(formData: FormData) {
  await runFormAction("/actions/schedule/createAppointmentAction", formData, {
    numberFields: ["duration"],
    basePath: "/schedule",
    successNotice: "appointment-created",
    errorNotice: "schedule-database",
  });
}

export async function updateAppointmentStatusAction(formData: FormData) {
  await runFormAction("/actions/schedule/updateAppointmentStatusAction", formData, {
    booleanFields: ["releaseChair"],
    basePath: "/schedule",
    successNotice: "appointment-updated",
    errorNotice: "schedule-database",
  });
}

export async function rescheduleAppointmentAction(formData: FormData) {
  await runFormAction("/actions/schedule/rescheduleAppointmentAction", formData, {
    numberFields: ["duration"],
    basePath: "/schedule",
    successNotice: "appointment-rescheduled",
    errorNotice: "schedule-database",
  });
}

export async function cancelAppointmentAction(formData: FormData) {
  await runFormAction("/actions/schedule/cancelAppointmentAction", formData, {
    basePath: "/schedule",
    successNotice: "appointment-cancelled",
    errorNotice: "schedule-database",
  });
}

export async function updateChairOperationalStatusAction(formData: FormData) {
  await runFormAction("/actions/schedule/updateChairOperationalStatusAction", formData, {
    basePath: "/schedule",
    successNotice: "chair-status-updated",
    errorNotice: "schedule-database",
  });
}

export async function updateProviderOperationalStatusAction(formData: FormData) {
  await runFormAction("/actions/schedule/updateProviderOperationalStatusAction", formData, {
    basePath: "/schedule",
    successNotice: "provider-status-updated",
    errorNotice: "schedule-database",
  });
}
