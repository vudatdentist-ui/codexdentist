import { useState } from "react";
import { useAppLanguage } from "@/components/AppLanguage";
import type { Clinic } from "@/lib/data";
import type { ViewKey } from "@/lib/permissions";
import type { ScheduleWorkspace } from "@/lib/schedule-types";
import { IconButton, OperationalDialog } from "@/shared/ui";
import { X } from "lucide-react";
import { ScheduleAppointmentRow } from "./AppointmentControls";
import { FloorPlan } from "./FloorPlan";
import { currentVietnamDateInput, vietnamDateInputFromIso } from "./schedule-dates";
import { scheduleLabels, scheduleText } from "./schedule-text";
import { VisitActions } from "./VisitActions";

/** Today's floor plan with the visit dialog, for screens other than the schedule itself. */
export function ClinicFloor({ clinics, permittedViews, scheduleWorkspace }: { clinics: Clinic[]; permittedViews?: ReadonlySet<ViewKey>; scheduleWorkspace: ScheduleWorkspace }) {
  const { language } = useAppLanguage();
  const labels = scheduleLabels[language], text = scheduleText[language], today = currentVietnamDateInput();
  const [clinicId, setClinicId] = useState("");
  const [openId, setOpenId] = useState<string | null>(null);
  const shown = new Set(clinics.map(clinic => clinic.id));
  const open = scheduleWorkspace.clinics.filter(clinic => clinic.active !== false && shown.has(clinic.id) && scheduleWorkspace.chairs.some(chair => chair.clinicId === clinic.id));
  const appointments = scheduleWorkspace.appointments.filter(item => !item.startsAt || vietnamDateInputFromIso(item.startsAt) === today);
  const clinic = open.find(item => item.id === clinicId) ?? open.find(item => appointments.some(visit => visit.clinicId === item.id)) ?? open[0];
  const visit = appointments.find(item => item.id === openId);
  if (!clinic) return null;
  const chairs = scheduleWorkspace.chairs.filter(chair => chair.clinicId === clinic.id);
  const context = { clinicId: clinic.id, date: today, dateTo: today, providerFilter: "all", statusFilter: "all" };
  return <>
    {open.length > 1 && <div className="filter-presets" role="group" aria-label={text.clinic}>{open.map(item => <button key={item.id} type="button" className={item.id === clinic.id ? "active" : ""} aria-pressed={item.id === clinic.id} onClick={() => setClinicId(item.id)}>{item.name}</button>)}</div>}
    <FloorPlan amountDue={scheduleWorkspace.amountDueByPatient} appointments={appointments.filter(item => item.clinicId === clinic.id)} canMutate={scheduleWorkspace.canMutate}
      chairs={chairs} language={language} onOpen={setOpenId} permittedViews={permittedViews} providers={scheduleWorkspace.providers} />
    {visit && <OperationalDialog label={labels.detailTitle} onClose={() => setOpenId(null)}>
      <div className="progress-modal schedule-detail-modal" onSubmit={() => setOpenId(null)}>
        <div className="progress-modal-header"><div><h3>{visit.patient}</h3></div><IconButton small label={language === "vi" ? "Đóng" : "Close"} onClick={() => setOpenId(null)}><X size={16} /></IconButton></div>
        <VisitActions appointment={visit} appointments={appointments} canMutate={scheduleWorkspace.canMutate} chairs={chairs} labels={labels} scheduleContext={context} today={today} />
        <ScheduleAppointmentRow appointment={visit} chairs={chairs} canMutate={scheduleWorkspace.canMutate} labels={labels} language={language} scheduleContext={context} text={text} />
      </div>
    </OperationalDialog>}
  </>;
}
