import { runFormAction, withNotice, currentPathWithNotice } from "../api";

export async function createAppointmentAction(formData: FormData) {
  await runFormAction("/actions/schedule/createAppointmentAction", formData, {
    numberFields: ["duration"],
    successRedirect: (data) => withNotice("/schedule", "appointment-created", {
      date: String(formData.get("date")), clinicId: String(data.clinicId), patientId: String(data.patientId),
    }),
    errorRedirect: ({ status }) => currentPathWithNotice(status === 409 ? "conflict" : "database-unavailable"),
  });
}

export async function updateAppointmentStatusAction(formData: FormData) {
  await runFormAction("/actions/schedule/updateAppointmentStatusAction", formData, {
    booleanFields: ["releaseChair"],
    basePath: "/schedule",
    successNotice: "updated",
    errorNotice: "database-unavailable",
    statusNotices: { 409: "conflict" },
  });
}

export async function rescheduleAppointmentAction(formData: FormData) {
  await runFormAction("/actions/schedule/rescheduleAppointmentAction", formData, {
    numberFields: ["duration"],
    successRedirect: (data) => withNotice("/schedule", "appointment-rescheduled", {
      date: String(formData.get("date")),
      clinicId: String(data.clinicId),
      patientId: String(data.patientId),
      providerId: String(formData.get("providerFilter") || "all"),
    }),
    errorRedirect: ({ status }) => currentPathWithNotice(
      status === 409 ? "reschedule-conflict" : status === 400 ? "bad-time" : "database-unavailable",
    ),
  });
}

export async function cancelAppointmentAction(formData: FormData) {
  await runFormAction("/actions/schedule/cancelAppointmentAction", formData, {
    basePath: "/schedule",
    successNotice: "cancelled",
    errorNotice: "database-unavailable",
    statusNotices: { 409: "reschedule-conflict" },
  });
}

export async function updateChairOperationalStatusAction(formData: FormData) {
  await runFormAction("/actions/schedule/updateChairOperationalStatusAction", formData, {
    basePath: "/schedule",
    successNotice: "chair-status-updated",
    errorNotice: "database-unavailable",
  });
}

export async function updateProviderOperationalStatusAction(formData: FormData) {
  await runFormAction("/actions/schedule/updateProviderOperationalStatusAction", formData, {
    basePath: "/schedule",
    successNotice: "provider-status-updated",
    errorNotice: "database-unavailable",
  });
}
