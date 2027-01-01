import Link from "@/shared/navigation/Link";
import type { ReactNode } from "react";
import { updateAppointmentStatusAction } from "@/spa/actions/schedule";
import type { Language } from "@/components/AppLanguage";
import { Initials } from "@/components/Initials";
import { formatVnd, type Appointment } from "@/lib/data";
import type { ScheduleChairOption } from "@/lib/schedule-types";
import { Button } from "@/shared/ui";
import { minutesLate, nextInvitation, placePeople } from "./day-board-model";
import { useNow } from "./use-now";

const words = {
  vi: { waiting: "Đang chờ", nobody: "Chưa có ai chờ.", booked: (time: string) => `hẹn ${time}`, waits: (n: number) => `chờ ${n} phút`, seat: (chair: string) => `Mời vào ${chair}`,
    late: "Trễ hẹn", lateBy: (n: number) => `trễ ${n} phút`, paying: "Chưa thanh toán", calls: "Chưa xác nhận", settled: "Mọi lịch hẹn trong khoảng này đã được xác nhận." },
  en: { waiting: "Waiting", nobody: "Nobody is waiting.", booked: (time: string) => `booked ${time}`, waits: (n: number) => `waiting ${n} min`, seat: (chair: string) => `Seat in ${chair}`,
    late: "Late", lateBy: (n: number) => `${n} min late`, paying: "Still to pay", calls: "Not confirmed yet", settled: "Every visit in this range is confirmed." },
};
const dayOf = (item: Appointment) => item.startsAt ? new Date(Date.parse(item.startsAt) + 7 * 3_600_000).toISOString().slice(5, 10).split("-").reverse().join("/") : "";

/** Whom the front desk deals with next: who waits, who is late, who still pays, who has not confirmed. */
export function DayQueue({ amountDue, appointments, canMutate, chairs, isToday, language, now: fixedNow, onOpen, picture = false }: {
  amountDue?: Record<string, number>; appointments: Appointment[]; canMutate: boolean; chairs: ScheduleChairOption[]; isToday: boolean; language: Language; now?: number;
  onOpen: (appointmentId: string) => void; picture?: boolean;
}) {
  const text = words[language], now = useNow(fixedNow);
  const people = placePeople(appointments, chairs, amountDue), invitation = canMutate || picture ? nextInvitation(people) : null;
  const late = people.coming.filter(item => minutesLate(item, now) > 5);
  const calls = appointments.filter(item => item.status === "Requested" && !late.includes(item));
  const person = (item: Appointment, note: string, urgent = false) => {
    const content = <><Initials name={item.patient} /><strong>{item.patient}</strong><span className={urgent ? "is-urgent" : undefined}>{note}</span><small>{item.procedure}</small></>;
    return picture ? <div className="day-person">{content}</div> : <button className="day-person" type="button" onClick={() => onOpen(item.id)}>{content}</button>;
  };
  const group = (title: string, items: Appointment[], row: (item: Appointment) => ReactNode, empty?: string) => (items.length > 0 || empty) && <section>
    <h2>{title}{items.length > 0 && <b>{items.length}</b>}</h2>
    {items.length > 0 ? <ul>{items.map(item => <li key={item.id}>{row(item)}</li>)}</ul> : <p>{empty}</p>}
  </section>;
  function seat(appointment: Appointment, chairId: string) {
    const form = new FormData();
    form.set("appointmentId", appointment.id); form.set("patientId", appointment.patientId); form.set("status", "IN_CHAIR"); form.set("chairId", chairId);
    void updateAppointmentStatusAction(form);
  }

  return <div className="day-queue">
    {isToday && group(text.waiting, people.waiting, item => {
      const waited = minutesLate(item, now), here = invitation?.appointment.id === item.id ? chairs.find(chair => chair.id === invitation.chairId) : undefined;
      return <>{person(item, waited > 0 ? text.waits(waited) : text.booked(item.time), waited > 15)}
        {here && (picture ? <span className="primary-button">{text.seat(here.name)}</span> : <Button variant="primary" onClick={() => seat(item, here.id)}>{text.seat(here.name)}</Button>)}</>;
    }, text.nobody)}
    {isToday && group(text.late, late, item => person(item, text.lateBy(minutesLate(item, now)), true))}
    {isToday && amountDue && group(text.paying, people.paying, item => {
      const content = <><Initials name={item.patient} /><strong>{item.patient}</strong><span>{formatVnd(amountDue[item.patientId] ?? 0)}</span><small>{item.procedure}</small></>;
      return picture ? <div className="day-person">{content}</div> : <Link className="day-person" href={`/billing?patientId=${encodeURIComponent(item.patientId)}`}>{content}</Link>;
    })}
    {group(text.calls, calls, item => person(item, isToday ? item.time : `${item.time} ${dayOf(item)}`), isToday ? undefined : text.settled)}
  </div>;
}
