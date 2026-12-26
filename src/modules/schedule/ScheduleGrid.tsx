"use client";

import { Plus } from "lucide-react";
import type { CSSProperties } from "react";
import type { Language } from "@/components/AppLanguage";
import type { Appointment, Clinic } from "@/lib/data";
import type { ScheduleWorkspace } from "@/lib/schedule-types";
import { EmptyState } from "@/shared/ui";
import { dateInputRange, vietnamTimeInputFromIso } from "./schedule-dates";
import { appointmentDate, appointmentStart, gridHours, gridResources, layoutLanes, openSlots, resourceIdOf, slotMinutes, timeLabel, unassignedChairId, type GridResource, type GridSlot, type GridView } from "./schedule-grid-model";
import { displayStatus, statusClass } from "./schedule-text";

type ScheduleGridProps = {
  appointments: Appointment[];
  canBook: boolean;
  chairs: ScheduleWorkspace["chairs"];
  clinics: Clinic[];
  endDate: string;
  labels: Record<string, string>;
  language: Language;
  onBook: (slot: GridSlot) => void;
  onOpen: (appointmentId: string) => void;
  providers: ScheduleWorkspace["providers"];
  startDate: string;
  today: string;
  view: GridView;
};

export function ScheduleGrid(props: ScheduleGridProps) {
  const { appointments, chairs, clinics, endDate, labels, providers, startDate, view } = props;
  const severalClinics = clinics.length > 1;
  const resources = gridResources({ appointments, chairs, onlyInUse: severalClinics, providers, unassignedLabel: labels.noChair, view });
  return (
    <div className="schedule-grid-view">
      {severalClinics ? <p className="schedule-grid-hint">{labels.gridClinicHint}</p> : null}
      {resources.length === 0 ? <EmptyState label={labels.gridEmpty} />
        : startDate === endDate ? <DayGrid {...props} resources={resources} />
          : <WeekGrid {...props} resources={resources} />}
    </div>
  );
}

type GridProps = ScheduleGridProps & { resources: GridResource[] };

function DayGrid({ appointments, canBook, clinics, labels, language, onBook, onOpen, resources, startDate, today, view }: GridProps) {
  const hours = gridHours(appointments);
  const earliest = startDate > today ? hours.start : startDate < today ? hours.end : minutesNow();
  const hourMarks = Array.from({ length: (hours.end - hours.start) / 60 }, (_, index) => hours.start + index * 60);
  const place = (start: number, duration: number): CSSProperties => ({
    top: `calc(var(--grid-hour) * ${(start - hours.start) / 60})`,
    height: `calc(var(--grid-hour) * ${duration / 60})`,
  });
  return (
    <div className="schedule-day-grid" role="group" aria-label={labels.dayGrid} tabIndex={0} style={{ "--grid-columns": resources.length, "--grid-hours": hourMarks.length } as CSSProperties}>
      <div className="schedule-day-corner" />
      {resources.map((resource) => (
        <header className="schedule-day-head" key={resource.id}>
          <ResourceName clinics={clinics} resource={resource} />
          {canBook && earliest < hours.end ? (
            <button aria-label={`${labels.bookFor} ${resource.name}`} type="button" onClick={() => onBook(slotFor(resource, view, startDate, timeLabel(Math.max(earliest, hours.start))))}>
              <Plus size={16} aria-hidden="true" />
            </button>
          ) : null}
        </header>
      ))}
      <div className="schedule-day-hours" aria-hidden="true">
        {hourMarks.map((mark) => <span key={mark}>{timeLabel(mark)}</span>)}
      </div>
      {resources.map((resource) => {
        const booked = appointments.filter((appointment) => resourceIdOf(appointment, view) === resource.id);
        return (
          <div className="schedule-day-column" key={resource.id}>
            {/* Mouse shortcut only: the button in the column header does the same for keyboards. */}
            {canBook ? openSlots(booked, hours, earliest).map((slot) => (
              <button aria-hidden="true" className="schedule-open-slot" key={slot} style={place(slot, slotMinutes)} tabIndex={-1} title={`${labels.bookAt} ${timeLabel(slot)}`} type="button"
                onClick={() => onBook(slotFor(resource, view, startDate, timeLabel(slot)))}>
                {timeLabel(slot)}
              </button>
            )) : null}
            {layoutLanes(booked).map(({ appointment, lane, lanes }) => (
              <button
                className={`schedule-block ${statusClass(appointment.status)}`}
                key={appointment.id}
                onClick={() => onOpen(appointment.id)}
                style={{ ...place(appointmentStart(appointment), appointment.duration), left: `${(lane / lanes) * 100}%`, width: `${100 / lanes}%` }}
                type="button"
              >
                <span>{appointment.time} · {displayStatus(appointment.status, language)}</span>
                <strong>{appointment.patient}</strong>
                <span>{appointment.procedure} · {view === "chair" ? appointment.provider : appointment.room}</span>
              </button>
            ))}
          </div>
        );
      })}
    </div>
  );
}

function WeekGrid({ appointments, canBook, clinics, endDate, labels, language, onBook, onOpen, resources, startDate, today, view }: GridProps) {
  const dates = dateInputRange(startDate, endDate);
  const weekday = new Intl.DateTimeFormat(language === "vi" ? "vi-VN" : "en-GB", { day: "2-digit", month: "2-digit", timeZone: "UTC", weekday: "short" });
  return (
    <div className="schedule-week-scroll" role="group" aria-label={labels.weekGrid} tabIndex={0}>
      <table className="schedule-week">
        <thead>
          <tr>
            <th scope="col">{view === "chair" ? labels.chairColumn : labels.providerColumn}</th>
            {dates.map((date) => <th aria-current={date === today ? "date" : undefined} key={date} scope="col">{weekday.format(new Date(`${date}T00:00:00Z`))}</th>)}
          </tr>
        </thead>
        <tbody>
          {resources.map((resource) => (
            <tr key={resource.id}>
              <th scope="row"><ResourceName clinics={clinics} resource={resource} /></th>
              {dates.map((date) => (
                <td key={date}>
                  {appointments.filter((appointment) => resourceIdOf(appointment, view) === resource.id && appointmentDate(appointment, today) === date).map((appointment) => (
                    <button className={`schedule-chip ${statusClass(appointment.status)}`} key={appointment.id} type="button" onClick={() => onOpen(appointment.id)}>
                      <span>{appointment.time}</span> <strong>{appointment.patient}</strong>
                      <span className="visually-hidden">{displayStatus(appointment.status, language)}</span>
                    </button>
                  ))}
                  {canBook && date >= today ? (
                    <button aria-label={`${labels.bookFor} ${resource.name}, ${weekday.format(new Date(`${date}T00:00:00Z`))}`} className="schedule-week-add" type="button" onClick={() => onBook(slotFor(resource, view, date, "09:00"))}>
                      <Plus size={14} aria-hidden="true" />
                    </button>
                  ) : null}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function ResourceName({ clinics, resource }: { clinics: Clinic[]; resource: GridResource }) {
  const clinic = clinics.length > 1 ? clinics.find((item) => item.id === resource.clinicId) : null;
  return <div><strong>{resource.name}</strong>{clinic ? <small>{clinic.name}</small> : null}</div>;
}

function slotFor(resource: GridResource, view: GridView, date: string, time: string): GridSlot {
  return {
    clinicId: resource.clinicId,
    date,
    time,
    ...(view === "provider" ? { providerId: resource.id } : resource.id === unassignedChairId ? {} : { chairId: resource.id }),
  };
}

/** The next half hour that has not started yet. */
function minutesNow() {
  const [hour, minute] = vietnamTimeInputFromIso(new Date().toISOString()).split(":").map(Number);
  return Math.ceil((hour * 60 + minute) / slotMinutes) * slotMinutes;
}
