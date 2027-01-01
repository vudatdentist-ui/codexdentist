import { Plus } from "lucide-react";
import type { Language } from "@/components/AppLanguage";
import type { Appointment, Clinic } from "@/lib/data";
import type { ScheduleWorkspace } from "@/lib/schedule-types";
import { EmptyState } from "@/shared/ui";
import { dateInputRange } from "./schedule-dates";
import { appointmentDate, gridResources, resourceIdOf, unassignedChairId, type GridResource, type GridSlot, type GridView } from "./schedule-grid-model";
import { displayStatus, statusClass } from "./schedule-text";

/** Several days at once: a row per chair or per dentist, a column per day. */
export function WeekGrid({ appointments, canBook, chairs, clinics, endDate, labels, language, onBook, onOpen, providers, startDate, today, view }: {
  appointments: Appointment[]; canBook: boolean; chairs: ScheduleWorkspace["chairs"]; clinics: Clinic[]; endDate: string; labels: Record<string, string>; language: Language;
  onBook: (slot: GridSlot) => void; onOpen: (appointmentId: string) => void; providers: ScheduleWorkspace["providers"]; startDate: string; today: string; view: GridView;
}) {
  const severalClinics = clinics.length > 1;
  const resources = gridResources({ appointments, chairs, onlyInUse: severalClinics, providers, unassignedLabel: labels.noChair, view });
  const dates = dateInputRange(startDate, endDate);
  const weekday = new Intl.DateTimeFormat(language === "vi" ? "vi-VN" : "en-GB", { day: "2-digit", month: "2-digit", timeZone: "UTC", weekday: "short" });
  if (resources.length === 0) return <EmptyState label={labels.gridEmpty} />;
  return (
    <div className="schedule-week-scroll" role="group" aria-label={labels.weekGrid} tabIndex={0}>
      {severalClinics ? <p className="schedule-grid-hint">{labels.gridClinicHint}</p> : null}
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
                    <button className={`schedule-chip ${statusClass(appointment.status)}`} key={appointment.id} data-person={appointment.id} type="button" onClick={() => onOpen(appointment.id)}>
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
