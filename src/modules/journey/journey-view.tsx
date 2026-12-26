"use client";
import { PatientOverviewSection } from "./PatientOverviewSection";
import { OdontogramSection } from "./OdontogramSection";
import { TreatmentServicesSection } from "./TreatmentServicesSection";
import { JourneyTimelineSection } from "./JourneyTimelineSection";
import { TreatmentProgressDialog } from "./TreatmentProgressDialog";
import { useRef } from "react";
import { EmptyState, IconButton } from "@/shared/ui";
import { PatientRecordHeader } from "@/workspaces/patients/PatientRecordHeader";
import { useChartTab } from "@/workspaces/patients/use-chart-tab";
import type { PatientJourneyPanelModel } from "./journey-model";
export function PatientJourneyPanelView({ permittedViews, ...model }: PatientJourneyPanelModel & { permittedViews: ReadonlySet<string> }) {
    const { jt, notice, selectedPatient, openTimelineImage, setOpenTimelineImage, pendingProgressUpdate, messages, searchSummary, language, clinicName, totalDue, treatmentServices, } = model;
    const [tab, selectTab] = useChartTab();
    const unsavedNote = useRef(false);
    const confirmLeave = () => !unsavedNote.current || window.confirm(language === "vi"
        ? "Phần khám có nội dung chưa lưu. Rời trang này sẽ mất nội dung đó. Bạn vẫn muốn rời đi?"
        : "The exam has unsaved content that will be lost if you leave this page. Leave anyway?");
    return (<section className="view-stack patient-chart">
      <div className="chart-search-meta patient-chart-search-meta">
        <span>{searchSummary}</span>
      </div>

      {(notice || messages.length > 0) && (<div className={notice ? "schedule-alert action" : "schedule-alert"}>
          {notice ?? messages[0]}
        </div>)}

      {selectedPatient ? (<section className="patient-chart-flow" data-tab={tab} onInput={(event) => {
            if ((event.target as HTMLElement).closest("#chart-note")) unsavedNote.current = true;
        }} onSubmit={(event) => {
            if ((event.target as HTMLElement).closest("#chart-note")) unsavedNote.current = false;
        }}>
          <PatientRecordHeader active={tab} amountDue={totalDue} clinicName={clinicName} counts={{ treatment: treatmentServices.length }} onLeave={confirmLeave} onSelect={selectTab} patient={selectedPatient} permittedViews={permittedViews}/>
          <PatientOverviewSection {...model}/>

          <OdontogramSection {...model}/>

          <TreatmentServicesSection {...model}/>

          <JourneyTimelineSection {...model}/>
        </section>) : (<EmptyState label={jt.chart.noPatient}/>)}

      {pendingProgressUpdate && selectedPatient && (<TreatmentProgressDialog {...model}/>)}

      {openTimelineImage && (<div className="image-lightbox" role="dialog" aria-modal="true" aria-label={openTimelineImage.alt} onClick={() => setOpenTimelineImage(null)}>
          <div className="image-lightbox-panel" onClick={(event) => event.stopPropagation()}>
            <IconButton className="image-lightbox-close" onClick={() => setOpenTimelineImage(null)} label={jt.timeline.closeImage}>
              ×
            </IconButton>
            <img src={openTimelineImage.src} alt={openTimelineImage.alt}/>
            <span>{openTimelineImage.alt}</span>
          </div>
        </div>)}
    </section>);
}
