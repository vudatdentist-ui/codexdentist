import { updateAppointmentStatusAction } from "@/spa/actions/schedule";
import type { Appointment } from "@/lib/data";
import type { ScheduleChairOption } from "@/lib/schedule-types";
import { Button } from "@/shared/ui";
import { ScheduleFilterHiddenFields, type ScheduleFilterContext } from "./AppointmentControls";
import { vietnamDateInputFromIso } from "./schedule-dates";

/** The one thing that usually happens next to this visit, in one press. Every other change stays in the row below. */
export function VisitActions({ appointment, appointments, canMutate, chairs, labels, scheduleContext, today }: {
  appointment: Appointment; appointments: Appointment[]; canMutate: boolean; chairs: ScheduleChairOption[];
  labels: Record<string, string>; scheduleContext: ScheduleFilterContext; today: string;
}) {
  if (!canMutate || (appointment.startsAt && vietnamDateInputFromIso(appointment.startsAt) < today)) return null;
  const step = (status: string, label: string, primary = true, chairId?: string) => <form key={`${status}${chairId ?? ""}`} action={updateAppointmentStatusAction}>
    <input name="appointmentId" type="hidden" value={appointment.id} />
    <input name="patientId" type="hidden" value={appointment.patientId} />
    <input name="status" type="hidden" value={status} />
    {chairId && <input name="chairId" type="hidden" value={chairId} />}
    <ScheduleFilterHiddenFields context={scheduleContext} />
    <Button variant={primary ? "primary" : "secondary"} type="submit">{label}</Button>
  </form>;
  const taken = new Set(appointments.filter(item => item.status === "In chair").map(item => item.chairId));
  const free = chairs.filter(chair => chair.clinicId === appointment.clinicId && chair.operationalStatus !== "BUSY" && !taken.has(chair.id))
    .sort((a, b) => Number(b.id === appointment.chairId) - Number(a.id === appointment.chairId));
  const steps = appointment.status === "Requested" ? [step("CONFIRMED", labels.confirmCall), step("ARRIVED", labels.arrive, false)]
    : appointment.status === "Confirmed" ? [step("ARRIVED", labels.arrive)]
      : appointment.status === "In chair" ? [step("COMPLETED", labels.finish)]
        : appointment.status === "Arrived" ? free.slice(0, 6).map((chair, index) => step("IN_CHAIR", `${labels.seatIn} ${chair.name}`, index === 0, chair.id)) : [];
  if (!steps.length) return appointment.status === "Arrived" ? <p className="visit-actions-empty">{labels.noFreeChair}</p> : null;
  return <div className="visit-actions">{steps}</div>;
}
