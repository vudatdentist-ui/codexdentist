import { PatientOverviewSection } from "./PatientOverviewSection";
import { OdontogramSection } from "./OdontogramSection";
import { TreatmentServicesSection } from "./TreatmentServicesSection";
import { JourneyTimelineSection } from "./JourneyTimelineSection";
import { TreatmentProgressDialog } from "./TreatmentProgressDialog";
import { NoteAmendmentDialog } from "./NoteAmendmentDialog";
import { useEffect, useRef } from "react";
import { EmptyState, IconButton, WorkspaceDialog, WorkspaceNotice } from "@/shared/ui";
import { PatientRecordHeader } from "@/workspaces/patients/PatientRecordHeader";
import { useChartTab } from "@/workspaces/patients/use-chart-tab";
import type { PatientJourneyPanelModel } from "./journey-model";
export function PatientJourneyPanelView({ permittedViews, ...model }: PatientJourneyPanelModel & { permittedViews: ReadonlySet<string> }) {
    const { jt, notice, selectedPatient, openTimelineImage, setOpenTimelineImage, pendingProgressUpdate, amendingNote, messages, searchSummary, language, clinicName, totalDue, treatmentServices, } = model;
    const [tab, selectTab] = useChartTab();
    const unsavedNote = useRef(false);
    // Only a new exam in the record means the typed one was saved; a refused save is still unsaved.
    const latestNoteId = model.latestNote?.id;
    useEffect(() => {
        unsavedNote.current = false;
    }, [latestNoteId]);
    const confirmLeave = () => !unsavedNote.current || window.confirm(language === "vi"
        ? "Phần khám có nội dung chưa lưu. Rời trang này sẽ mất nội dung đó. Bạn vẫn muốn rời đi?"
        : "The exam has unsaved content that will be lost if you leave this page. Leave anyway?");
    return (<section className="view-stack patient-chart">
      {selectedPatient ? null : <div className="chart-search-meta patient-chart-search-meta">
        <span>{searchSummary}</span>
      </div>}

      <WorkspaceNotice message={messages[0]} notice={notice}/>

      {selectedPatient ? (<section className="patient-chart-flow" data-tab={tab} onInput={(event) => {
            if ((event.target as HTMLElement).closest("#chart-note")) unsavedNote.current = true;
        }}>
          <PatientRecordHeader active={tab} amountDue={totalDue} clinicName={clinicName} counts={{ treatment: treatmentServices.length }} onLeave={confirmLeave} onSelect={selectTab} patient={selectedPatient} permittedViews={permittedViews}/>
          <PatientOverviewSection {...model}/>

          <OdontogramSection {...model}/>

          <TreatmentServicesSection {...model}/>

          <JourneyTimelineSection {...model}/>
        </section>) : (<EmptyState label={jt.chart.noPatient}/>)}

      {pendingProgressUpdate && selectedPatient && (<TreatmentProgressDialog {...model}/>)}

      {amendingNote && selectedPatient && (<NoteAmendmentDialog {...model}/>)}

      {openTimelineImage && (<WorkspaceDialog open hideHeader className="picture-dialog" title={openTimelineImage.alt} closeLabel={jt.timeline.closeImage} onClose={() => setOpenTimelineImage(null)}>
          <div className="image-lightbox-panel">
            <IconButton className="image-lightbox-close" onClick={() => setOpenTimelineImage(null)} label={jt.timeline.closeImage}>
              ×
            </IconButton>
            <img src={openTimelineImage.src} alt={openTimelineImage.alt}/>
            <span>{openTimelineImage.alt}</span>
          </div>
        </WorkspaceDialog>)}
    </section>);
}
