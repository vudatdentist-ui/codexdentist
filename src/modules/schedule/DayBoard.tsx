import { Plus, TriangleAlert } from "lucide-react";
import { useLayoutEffect, useRef, type CSSProperties, type MouseEvent } from "react";
import type { Language } from "@/components/AppLanguage";
import type { Appointment } from "@/lib/data";
import type { PatientCaution, ScheduleChairOption, ScheduleProviderOption } from "@/lib/schedule-types";
import { boardSpan, boardVisits, clockLabel, freeUntil, minutesLate, minutesOver, pressedTime, type BoardVisit } from "./day-board-model";
import { resourceIdOf, unassignedChairId, type GridResource, type GridSlot, type GridView } from "./schedule-grid-model";
import { useNow } from "./use-now";

const words = {
  vi: {
    title: "Lịch trong ngày", free: "trống", until: (time: string) => `trống đến ${time}`, busy: "không dùng", left: (n: number) => `còn ${n} phút`, over: (n: number) => `quá ${n} phút`,
    waits: (n: number) => `chờ ${n} phút`, here: "đã đến", late: (n: number) => `trễ ${n} phút`, unconfirmed: "chưa xác nhận", done: "xong", book: "Đặt lịch cho", owes: "còn phải thu",
  },
  en: {
    title: "The day", free: "free", until: (time: string) => `free until ${time}`, busy: "not in use", left: (n: number) => `${n} min left`, over: (n: number) => `${n} min over`,
    waits: (n: number) => `waiting ${n} min`, here: "arrived", late: (n: number) => `${n} min late`, unconfirmed: "not confirmed", done: "done", book: "Book", owes: "still to pay",
  },
};
/** The least an hour takes on the board, in pixels; the style sheet draws by the same number. */
const hourHeight = 80;
const kinds: Partial<Record<Appointment["status"], string>> = { "In chair": "is-seated", Arrived: "is-waiting", Completed: "is-done", Requested: "is-asked", Cancelled: "is-gone", "No-show": "is-gone" };

/** The part of a Vietnamese name people are called by. */
const called = (name: string) => name.trim().split(/\s+/).slice(-2).join(" ");

/** How many lines a visit is tall enough for, the name included; a press shows the rest. */
const linesFor = (minutes: number) => Math.max(1, Math.floor((minutes * hourHeight / 60 - 3) / 17));
/** Below this many minutes the lines fill the whole visit. */
const shortVisit = 40;

/** One day, a column per chair or per dentist. Everything about a visit that decides the next step is written on it. */
export function DayBoard({ appointments, cautions, chairs, clinicNames, columns, date, isToday, language, now: fixedNow, onBook, onOpen, openId, picture = false, providers, view }: {
  appointments: Appointment[]; cautions?: Record<string, PatientCaution>; chairs: ScheduleChairOption[];
  /** Named under a column only while several clinics share the board. */
  clinicNames?: Record<string, string>;
  columns: GridResource[]; date: string; isToday: boolean; language: Language; now?: number;
  onBook?: (slot: GridSlot) => void; onOpen: (appointmentId: string) => void; openId?: string | null;
  /** Shows a fixed moment as an illustration: nothing in it can be pressed. */
  picture?: boolean; providers: ScheduleProviderOption[]; view: GridView;
}) {
  const text = words[language];
  const clock = useNow(fixedNow), now = isToday ? clock : null;
  const scroller = useRef<HTMLDivElement>(null);
  const span = boardSpan(appointments, date, now), length = span.to - span.from;
  const at = (time: number) => `${(time - span.from) / length * 100}%`;
  // Each dentist keeps one colour for the day, in the order of the team list.
  const working = providers.filter(provider => appointments.some(item => item.providerId === provider.id));
  const tone = (providerId?: string) => (working.findIndex(provider => provider.id === providerId) + 8) % 8;

  // The board opens an hour before now, or at the first visit of another day; afterwards it stays where the person left it.
  const placed = useRef("");
  const first = Math.min(...appointments.map(item => item.startsAt ? Date.parse(item.startsAt) : span.to), span.to);
  useLayoutEffect(() => {
    const node = scroller.current, key = `${date}:${span.from}:${columns[0]?.id}`;
    if (!node || placed.current === key) return;
    placed.current = key;
    const track = node.querySelector<HTMLElement>(".day-column");
    if (track) node.scrollTop = track.clientHeight * (Math.max(span.from, now === null ? first : now - 3_600_000) - span.from) / length;
  });

  const slot = (column: GridResource, time: number): GridSlot => ({ date, time: clockLabel(time), clinicId: column.clinicId,
    ...(view === "chair" ? { chairId: column.id === unassignedChairId ? undefined : column.id } : { providerId: column.id }) });
  const pressed = (event: MouseEvent<HTMLButtonElement>, column: GridResource) => {
    const box = event.currentTarget.getBoundingClientRect();
    onBook?.(slot(column, pressedTime(span, (event.clientY - box.top) / box.height, now)));
  };
  const state = (column: GridResource, visits: BoardVisit[]) => {
    if (now === null) return clinicNames?.[column.clinicId ?? ""] ?? null;
    const seated = visits.find(item => item.appointment.status === "In chair");
    if (seated) { const over = minutesOver(seated.appointment, now); return over > 0 ? <em>{text.over(over)}</em> : text.left(-over); }
    if (view === "chair" && chairs.find(chair => chair.id === column.id)?.operationalStatus === "BUSY") return text.busy;
    const until = freeUntil(visits, now);
    return until ? text.until(clockLabel(until)) : text.free;
  };
  const note = (item: Appointment): [string, boolean] | null => {
    if (item.status === "Completed") return [text.done, false];
    if (now === null) return item.status === "Requested" ? [text.unconfirmed, false] : null;
    const late = minutesLate(item, now);
    if (item.status === "In chair") { const over = minutesOver(item, now); return [over > 0 ? text.over(over) : text.left(-over), over > 0]; }
    if (item.status === "Arrived") return [late > 0 ? text.waits(late) : text.here, late > 15];
    if (late > 5 && (item.status === "Confirmed" || item.status === "Requested")) return [text.late(late), true];
    return item.status === "Requested" ? [text.unconfirmed, false] : null;
  };

  return <div className="day-board" role={picture ? "img" : "group"} aria-label={text.title} ref={scroller} tabIndex={picture ? undefined : 0}
    style={{ "--day-columns": columns.length, "--day-hours": span.hours.length, "--day-hour": `${hourHeight}px` } as CSSProperties}>
    <i className="day-corner" />
    {columns.map(column => <div className="day-head" key={column.id}>
      <div><strong>{column.name}</strong><small>{state(column, visitsOf(column))}</small></div>
      {onBook && <button type="button" aria-label={`${text.book} ${column.name}`} onClick={() => onBook(slot(column, pressedTime(span, 0, now ?? span.from + 3_600_000)))}><Plus size={16} aria-hidden="true" /></button>}
    </div>)}
    <div className="day-scale" aria-hidden="true">{span.hours.filter(time => now === null || Math.abs(time - now) > 13 * 60_000).map(time => <time key={time} style={{ top: at(time) }}>{clockLabel(time)}</time>)}{now !== null && <b style={{ top: at(now) }}>{clockLabel(now)}</b>}</div>
    {columns.map(column => <section className="day-column" key={column.id} data-chair={view === "chair" ? column.id : undefined} aria-label={column.name}>
      {/* A shortcut for the hand: the button in the head of the column does the same from the keyboard. */}
      {onBook && <button className="day-open" type="button" aria-hidden="true" tabIndex={-1} onClick={event => pressed(event, column)} />}
      {visitsOf(column).map(({ appointment: item, from, to, booked, lane, lanes }) => {
        const said = note(item), caution = cautions?.[item.patientId]?.alerts.join(", ");
        const time = `${clockLabel(from)}–${clockLabel(booked)}`, other = view === "chair" ? item.provider : item.room;
        const content = <>
          {to > booked && <i className="day-over" style={{ top: `${(booked - from) / (to - from) * 100}%` }} aria-hidden="true" />}
          <strong><span>{item.patient}</span><span aria-hidden="true">{called(item.patient)}</span>{caution && <TriangleAlert size={14} aria-label={caution} />}</strong>
          {[said && <b className={said[1] ? "is-urgent" : undefined} key="state">{said[0]}</b>, <span key="procedure">{item.procedure}</span>, <small key="time">{time}, {other}</small>].filter(Boolean).slice(0, linesFor((to - from) / 60_000) - 1)}
        </>;
        const shared = { className: `day-visit ${kinds[item.status] ?? ""}${to - from < shortVisit * 60_000 ? " is-short" : ""}${openId === item.id ? " is-open" : ""}`, "data-person": item.id, "data-tone": tone(item.providerId),
          style: { top: at(from), height: `calc(${(to - from) / length * 100}% - 2px)`, left: `calc(${lane / lanes * 100}% + 1px)`, width: `calc(${100 / lanes}% - 6px)` } as CSSProperties };
        return picture ? <div key={item.id} {...shared}>{content}</div>
          : <button key={item.id} {...shared} type="button" aria-pressed={openId === item.id} aria-label={[time, item.patient, item.procedure, other, said?.[0], caution].filter(Boolean).join(", ")} title={`${time} ${item.patient}, ${item.procedure}, ${other}`} onClick={() => onOpen(item.id)}>{content}</button>;
      })}
      {now !== null && <i className="day-now" style={{ top: at(now) }} aria-hidden="true" />}
    </section>)}
  </div>;

  function visitsOf(column: GridResource) {
    return boardVisits(appointments.filter(item => resourceIdOf(item, view) === column.id), now);
  }
}
