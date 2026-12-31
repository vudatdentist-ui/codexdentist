import type { Appointment } from "@/lib/data";
import type { ScheduleWorkspace } from "@/lib/schedule-types";
import { vietnamDateInputFromIso, vietnamTimeInputFromIso } from "./schedule-dates";

export type ScheduleView = "room" | "list" | "chair" | "provider";
export type GridView = Exclude<ScheduleView, "list" | "room">;
export type GridResource = { id: string; name: string; clinicId?: string };
export type GridSlot = { date: string; time: string; clinicId?: string; chairId?: string; providerId?: string };

/** A week is the widest range that still reads as a grid. */
export const maxGridDays = 7;
export const slotMinutes = 30;
export const unassignedChairId = "unassigned";
const defaultDay = { start: 8 * 60, end: 18 * 60 };

function minutesOf(time: string) {
  const [hour, minute] = time.split(":").map(Number);
  return hour * 60 + minute;
}

export function timeLabel(minutes: number) {
  return `${String(Math.floor(minutes / 60)).padStart(2, "0")}:${String(minutes % 60).padStart(2, "0")}`;
}

export function appointmentStart(appointment: Appointment) {
  return minutesOf(appointment.startsAt ? vietnamTimeInputFromIso(appointment.startsAt) : appointment.time);
}

export function appointmentDate(appointment: Appointment, today: string) {
  return appointment.startsAt ? vietnamDateInputFromIso(appointment.startsAt) : today;
}

/** Whole working hours, widened so that no appointment falls outside the grid. */
export function gridHours(appointments: Appointment[]) {
  const starts = appointments.map(appointmentStart);
  const ends = appointments.map((appointment) => appointmentStart(appointment) + appointment.duration);
  return {
    start: Math.floor(Math.min(defaultDay.start, ...starts) / 60) * 60,
    end: Math.min(Math.ceil(Math.max(defaultDay.end, ...ends) / 60) * 60, 24 * 60),
  };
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

/** Overlapping appointments share the column side by side instead of covering each other. */
export function layoutLanes(appointments: Appointment[]) {
  const sorted = [...appointments].sort((left, right) => appointmentStart(left) - appointmentStart(right));
  const placed: Array<{ appointment: Appointment; lane: number; lanes: number }> = [];
  let cluster: typeof placed = [];
  let laneEnds: number[] = [];
  const close = () => {
    for (const item of cluster) item.lanes = laneEnds.length;
    cluster = [];
    laneEnds = [];
  };
  for (const appointment of sorted) {
    const start = appointmentStart(appointment);
    if (laneEnds.length && laneEnds.every((end) => end <= start)) close();
    const free = laneEnds.findIndex((end) => end <= start);
    const lane = free === -1 ? laneEnds.length : free;
    laneEnds[lane] = start + appointment.duration;
    const item = { appointment, lane, lanes: 1 };
    cluster.push(item);
    placed.push(item);
  }
  close();
  return placed;
}

/** Half-hour starts that can still be booked in this column. */
export function openSlots(appointments: Appointment[], hours: { start: number; end: number }, earliest: number) {
  const slots: number[] = [];
  for (let slot = hours.start; slot < hours.end; slot += slotMinutes) {
    if (slot < earliest) continue;
    const taken = appointments.some((appointment) => {
      const start = appointmentStart(appointment);
      return start < slot + slotMinutes && start + appointment.duration > slot;
    });
    if (!taken) slots.push(slot);
  }
  return slots;
}
