import type { Appointment } from "@/lib/data";
import type { ScheduleChairOption } from "@/lib/schedule-types";

/** Where everybody is right now, and where every visit stands on the board of the day. */
export type FloorChair = { chair: ScheduleChairOption; now: Appointment | null; next: Appointment | null };
export type FloorPeople = {
  chairs: FloorChair[]; waiting: Appointment[]; paying: Appointment[]; coming: Appointment[]; unseated: Appointment[];
};

const starts = (item: Appointment) => (item.startsAt ? Date.parse(item.startsAt) : 0);
const ends = (item: Appointment) => (item.endsAt ? Date.parse(item.endsAt) : 0);
const byStart = (a: Appointment, b: Appointment) => starts(a) - starts(b);

/** Minutes past the booked end (positive) or still left (negative). */
export const minutesOver = (item: Appointment, now: number) => Math.round((now - ends(item)) / 60_000);
export const minutesLate = (item: Appointment, now: number) => Math.round((now - starts(item)) / 60_000);

export function placePeople(appointments: Appointment[], chairs: ScheduleChairOption[], due: Record<string, number> = {}): FloorPeople {
  const day = [...appointments].sort(byStart);
  const seated = day.filter(item => item.status === "In chair");
  const coming = day.filter(item => item.status === "Requested" || item.status === "Confirmed");
  const known = new Set(chairs.map(chair => chair.id));
  const paid = new Set<string>();
  return {
    chairs: chairs.map(chair => ({
      chair, now: seated.find(item => item.chairId === chair.id) ?? null,
      next: coming.find(item => item.chairId === chair.id) ?? null,
    })),
    waiting: day.filter(item => item.status === "Arrived"),
    // Done for today and still owing: the front desk stops them on the way out, once per person.
    paying: day.filter(item => item.status === "Completed" && (due[item.patientId] ?? 0) > 0
      && !paid.has(item.patientId) && Boolean(paid.add(item.patientId))),
    coming,
    unseated: seated.filter(item => !item.chairId || !known.has(item.chairId)),
  };
}

export type Invitation = { appointment: Appointment; chairId: string };
/** Whom to ask in next: the longest wait whose own chair is free, else a free chair whose dentist is free. */
export function nextInvitation(people: FloorPeople): Invitation | null {
  const free = people.chairs.filter(item => !item.now && item.chair.operationalStatus !== "BUSY");
  const own = people.waiting.find(item => free.some(place => place.chair.id === item.chairId));
  if (own?.chairId) return { appointment: own, chairId: own.chairId };
  const working = new Set(people.chairs.flatMap(item => item.now?.providerId ?? []));
  const other = people.waiting.find(item => !item.providerId || !working.has(item.providerId));
  // A chair somebody is booked on soon is not free for somebody else.
  const place = other && free.find(item => !item.next || starts(item.next) > starts(other) + other.duration * 60_000);
  return other && place ? { appointment: other, chairId: place.chair.id } : null;
}

const minute = 60_000, hour = 60 * minute, zone = 7 * hour;
export const clockLabel = (time: number) => `${String(new Date(time + zone).getUTCHours()).padStart(2, "0")}:${String(new Date(time + zone).getUTCMinutes()).padStart(2, "0")}`;

export type BoardSpan = { from: number; to: number; hours: number[] };
/** The hours the board shows: a working day from eight to six, widened round every visit and, for today, round now. */
export function boardSpan(appointments: Appointment[], date: string, now: number | null): BoardSpan {
  const midnight = Date.parse(`${date}T00:00:00+07:00`);
  const marks = [midnight + 8 * hour, midnight + 18 * hour, ...(now === null ? [] : [now]), ...appointments.flatMap(item => [starts(item), ends(item)]).filter(Boolean)];
  const from = Math.floor((Math.min(...marks) - midnight) / hour) * hour + midnight, to = Math.ceil((Math.max(...marks) - midnight) / hour) * hour + midnight;
  return { from, to, hours: Array.from({ length: (to - from) / hour }, (_, index) => from + index * hour) };
}

export type BoardVisit = { appointment: Appointment; from: number; to: number; /** Where the booked time ends, for a visit that runs over it. */ booked: number; lane: number; lanes: number };
/** The visits of one column. Those that overlap share its width; one that runs over its time lasts until now. */
export function boardVisits(appointments: Appointment[], now: number | null): BoardVisit[] {
  const placed: BoardVisit[] = [];
  let group: BoardVisit[] = [], free: number[] = [];
  const close = () => { for (const item of group) item.lanes = free.length; group = []; free = []; };
  for (const appointment of appointments.filter(item => item.startsAt).sort(byStart)) {
    const from = starts(appointment), booked = Math.max(ends(appointment), from + 5 * minute);
    const to = now !== null && appointment.status === "In chair" ? Math.max(booked, now) : booked;
    if (free.length && free.every(end => end <= from)) close();
    const open = free.findIndex(end => end <= from), lane = open < 0 ? free.length : open;
    free[lane] = to;
    const item = { appointment, from, to, booked, lane, lanes: 1 };
    group.push(item); placed.push(item);
  }
  close();
  return placed;
}
/** Until when an empty column stays empty; null when nobody else is booked in it. */
export const freeUntil = (visits: BoardVisit[], now: number) => visits.find(item => item.from > now && item.appointment.status !== "Completed")?.from ?? null;
/** The quarter of an hour a press on the column means; one that has passed becomes the next one to come. */
export function pressedTime(span: BoardSpan, share: number, now: number | null) {
  const quarter = 15 * minute, wanted = span.from + Math.floor((span.to - span.from) * share / quarter) * quarter;
  return Math.max(wanted, now === null ? 0 : Math.ceil(now / quarter) * quarter);
}
