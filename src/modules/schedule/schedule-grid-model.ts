import type { Appointment } from "@/lib/data";
import type { ScheduleWorkspace } from "@/lib/schedule-types";
import { vietnamDateInputFromIso } from "./schedule-dates";

export type ScheduleView = "chair" | "provider" | "list";
export type GridView = Exclude<ScheduleView, "list">;
export type GridResource = { id: string; name: string; clinicId?: string };
export type GridSlot = { date: string; time: string; clinicId?: string; chairId?: string; providerId?: string };

/** A week is the widest range that still reads as a grid. */
export const maxGridDays = 7;
export const unassignedChairId = "unassigned";
export function appointmentDate(appointment: Appointment, today: string) {
  return appointment.startsAt ? vietnamDateInputFromIso(appointment.startsAt) : today;
}

export function resourceIdOf(appointment: Appointment, view: GridView) {
  return view === "chair" ? appointment.chairId || unassignedChairId : appointment.providerId || appointment.provider;
}

/**
 * Columns (day) or rows (week) of the grid. With several clinics in scope only
 * resources that are in use are listed; an appointment always has a place even
 * when its chair or provider is missing from the active list.
 */
export function gridResources({ appointments, chairs, onlyInUse, providers, unassignedLabel, view }: {
  appointments: Appointment[];
  chairs: ScheduleWorkspace["chairs"];
  onlyInUse: boolean;
  providers: ScheduleWorkspace["providers"];
  unassignedLabel: string;
  view: GridView;
}): GridResource[] {
  const used = new Set(appointments.map((appointment) => resourceIdOf(appointment, view)));
  const active: GridResource[] = view === "chair"
    ? chairs.map(({ clinicId, id, name }) => ({ clinicId, id, name }))
    : providers.map(({ clinicIds, id, name }) => ({ clinicId: clinicIds.length === 1 ? clinicIds[0] : undefined, id, name }));
  const listed = active.filter((resource) => !onlyInUse || used.has(resource.id));
  const known = new Set(listed.map((resource) => resource.id));
  for (const appointment of appointments) {
    const id = resourceIdOf(appointment, view);
    if (known.has(id)) continue;
    known.add(id);
    listed.push({
      clinicId: id === unassignedChairId ? undefined : appointment.clinicId,
      id,
      name: id === unassignedChairId ? unassignedLabel : view === "chair" ? appointment.room : appointment.provider,
    });
  }
  return listed;
}
