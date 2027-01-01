import { TriangleAlert, X } from "lucide-react";
import Link from "@/shared/navigation/Link";
import type { Language } from "@/components/AppLanguage";
import { formatVnd, type Appointment } from "@/lib/data";
import type { PatientCaution, ScheduleChairOption, SchedulePatientOption } from "@/lib/schedule-types";
import { IconButton } from "@/shared/ui";
import { patientRecordTabs } from "@/workspaces/patients/patient-record-tabs";
import { AppointmentStatusSelect, RescheduleAppointmentButton, type ScheduleFilterContext } from "./AppointmentControls";
import { currentVietnamDateInput, vietnamDateInputFromIso, vietnamTimeInputFromIso } from "./schedule-dates";
import { displayStatus, scheduleLabels, scheduleText } from "./schedule-text";
import { VisitActions } from "./VisitActions";

const words = {
  vi: { age: "tuổi", minutes: "phút", procedure: "Dịch vụ", due: "Còn phải thu", close: "Đóng", record: "Hồ sơ", past: "Đã qua ngày hẹn, không đổi được nữa." },
  en: { age: "years", minutes: "min", procedure: "Procedure", due: "Amount due", close: "Close", record: "Record", past: "This day has passed; the visit can no longer be changed." },
};

/** The visit in hand, beside the board: who it is, what to watch for, what happens next, and the way into the record. */
export function VisitPanel({ amountDue, appointment, appointments, canMutate, caution, chairs, language, onClose, patient, permittedViews, scheduleContext }: {
  amountDue?: number; appointment: Appointment; appointments: Appointment[]; canMutate: boolean; caution?: PatientCaution; chairs: ScheduleChairOption[]; language: Language;
  onClose: () => void; patient?: SchedulePatientOption; permittedViews: ReadonlySet<string>; scheduleContext: ScheduleFilterContext;
}) {
  const text = words[language], labels = scheduleLabels[language], fields = scheduleText[language], today = currentVietnamDateInput();
  const day = appointment.startsAt ? vietnamDateInputFromIso(appointment.startsAt) : today, passed = day < today, mayChange = canMutate && !passed;
  const until = appointment.endsAt ? `–${vietnamTimeInputFromIso(appointment.endsAt)}` : "";
  return <section className="visit-panel" aria-label={labels.detailTitle}>
    <header>
      <div><h2 tabIndex={-1}>{appointment.patient}</h2>
        <p>{caution?.age != null && <span>{caution.age} {text.age}</span>}{patient?.phone && <a href={`tel:${patient.phone}`}>{patient.phone}</a>}{patient?.patientCode && <span>{patient.patientCode}</span>}</p></div>
      <IconButton small label={text.close} onClick={onClose}><X size={18} /></IconButton>
    </header>
    {caution && caution.alerts.length > 0 && <p className="visit-caution"><TriangleAlert size={16} aria-hidden="true" />{caution.alerts.join(", ")}</p>}
    <VisitActions appointment={appointment} appointments={appointments} canMutate={canMutate} chairs={chairs} labels={labels} scheduleContext={scheduleContext} today={today} />
    <dl>
      <div><dt>{fields.time}</dt><dd>{appointment.time}{until}{day !== today && `, ${day.split("-").reverse().join("/")}`}<small>{appointment.duration} {text.minutes}</small></dd></div>
      <div><dt>{text.procedure}</dt><dd>{appointment.procedure}</dd></div>
      <div><dt>{fields.provider}</dt><dd>{appointment.provider}</dd></div>
      <div><dt>{fields.chair}</dt><dd>{appointment.room || labels.noChair}</dd></div>
      <div><dt>{labels.status}</dt><dd>{mayChange ? <AppointmentStatusSelect appointment={appointment} chairs={chairs} labels={labels} language={language} scheduleContext={scheduleContext} /> : displayStatus(appointment.status, language)}</dd></div>
      {amountDue !== undefined && <div><dt>{text.due}</dt><dd className={amountDue > 0 ? "is-owed" : undefined}>{formatVnd(amountDue)}</dd></div>}
    </dl>
    {mayChange && ["Requested", "Confirmed"].includes(appointment.status) && <RescheduleAppointmentButton appointment={appointment} label={fields.reschedule} title={fields.rescheduleTitle} saveLabel={fields.save} language={language} scheduleContext={scheduleContext} />}
    {canMutate && passed && <p className="visit-note">{text.past}</p>}
    <nav aria-label={text.record}><h3>{text.record}</h3>{patientRecordTabs(appointment.patientId, permittedViews, false).map(tab => <Link key={tab.id} href={tab.href}>{tab.label[language]}</Link>)}</nav>
  </section>;
}
