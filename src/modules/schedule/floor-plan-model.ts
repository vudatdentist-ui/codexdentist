import type { Appointment } from "@/lib/data";
import type { ScheduleChairOption } from "@/lib/schedule-types";

/** Where everybody is right now, and where the walls of the drawing stand. */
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

export type Spot = { x: number; y: number };
export type FloorLayout = ReturnType<typeof layOut>;

/** One building, laid out for the width it is given: a row of treatment rooms, the waiting hall, the desk and the street. */
export function layOut(width: number, chairs: number, waiting: number, paying: number, coming: number) {
  const phone = width < 600, tablet = !phone && width < 980;
  const cells = chairs + 1; // the last room holds the doors to the rest of the clinic
  const most = phone ? 2 : tablet ? 3 : 7;
  const rows = Math.max(1, Math.ceil(cells / most));
  const columns = phone ? 2 : tablet ? 3 : Math.max(1, Math.ceil(cells / rows));
  const pad = phone ? 10 : 24, scale = phone ? 0.88 : 1;
  const W = phone ? 416 : tablet ? 744 : Math.max(1440, columns * 214 + pad * 2);
  const cell = (W - pad * 2) / columns, roomHeight = 432 * scale, top = 8;
  const room = (index: number) => {
    const row = Math.floor(index / columns), column = index % columns;
    // The last row stretches its rooms so that the outer wall stays straight.
    return { x: pad + (column + 0.5) * cell, y: top + row * roomHeight, row, column };
  };
  const hall = top + rows * roomHeight;
  const deskWidth = phone || tablet ? W - pad * 2 : 344;
  const perRow = phone ? 2 : tablet ? 4 : Math.max(4, Math.floor((W - pad * 2 - 402) / 168));
  const seatWidth = (W - pad * 2 - (phone || tablet ? 16 : deskWidth + 28)) / perRow;
  const seatRows = Math.max(1, Math.ceil(waiting / perRow)), seatTop = hall + (phone ? 112 : 70);
  const seat = (index: number) => ({ x: pad + (phone ? 14 : 30) + (index % perRow) * seatWidth, y: seatTop + Math.floor(index / perRow) * 152 });
  const payRow = tablet ? 4 : 2, payStep = tablet ? 172 : 164;
  const payRows = Math.max(1, Math.ceil(paying / payRow));
  const wide = !phone && !tablet;
  const desk = wide ? { x: W - pad - deskWidth, y: hall + 116, w: deskWidth } : { x: pad, y: seatTop + seatRows * 152 + 66, w: deskWidth };
  const wall = wide
    ? hall + Math.max(290 + (payRows - 1) * 90, 70 + seatRows * 152 + 68)
    : desk.y + 210 + (payRows - 1) * 94;
  const queue = (index: number) => ({ x: desk.x + 18 + (index % payRow) * payStep, y: desk.y + 74 + Math.floor(index / payRow) * 94 });
  const shown = Math.min(coming, wide ? 5 : 6), streetColumns = wide ? 5 : tablet ? 3 : 1;
  const street = (index: number) => wide
    ? { x: 190 + index * ((W - 190) / 5), y: wall + 40 }
    : { x: pad + (index % streetColumns) * 236, y: wall + 88 + Math.floor(index / streetColumns) * (phone ? 56 : 84) };
  const H = wide ? wall + 96 : street(Math.max(shown, 1) - 1).y + 62;
  return { W, H, phone, wide, pad, scale, cell, columns, rows, roomHeight, top, room, hall, seat, seatRows, perRow, seatWidth, desk, queue, wall, door: { x: pad + 88, y: wall }, street, shown };
}
