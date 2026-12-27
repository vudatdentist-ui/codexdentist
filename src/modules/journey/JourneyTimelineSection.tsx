import { useState } from "react";
import { CalendarDays, CheckCircle2, FilePlus2 } from "lucide-react";
import type { Language } from "@/components/AppLanguage";
import { lockClinicalNoteAction } from "@/spa/actions/clinical";
import { updatePatientFileGovernanceAction } from "@/spa/actions/patient-files";
import { Button, EmptyState, PanelHeader } from "@/shared/ui";
import { formatJourneyTimelineDateTime, formatJourneyTimelineTime, journeyTimelineDayKey, journeyTimelineTimestamp } from "@/lib/journey-timeline";
import { displayStatus, groupJourneyTimelineEvents, isShownAsPicture, statusClass, StatusPill, journeyTimelineFilters, type JourneyTimelineEvent } from "./journey-shared";
import { clinicalNoteDetail, clinicalNoteTitle } from "./journey-timeline";
import { TimelineCommentForm } from "./TimelineCommentForm";
import type { PatientJourneyPanelModel } from "./journey-model";

const pageSize = 40;
const scanStatuses = ["NOT_SCANNED", "PENDING", "CLEAN", "QUARANTINED", "INFECTED", "EXTERNAL_URL"];

function FileControls({ governance, jt, language, patientId }: {
    governance: NonNullable<JourneyTimelineEvent["patientFileGovernance"]>;
    jt: PatientJourneyPanelModel["jt"];
    language: Language;
    patientId: string;
}) {
    return (<form action={updatePatientFileGovernanceAction} className="patient-file-governance-form">
        <input name="fileId" type="hidden" value={governance.fileId}/>
        <input name="patientId" type="hidden" value={patientId}/>
        <label>
          {jt.timeline.scanStatus}
          <select name="virusScanStatus" defaultValue={governance.virusScanStatus}>
            {scanStatuses.map((status) => (<option value={status} key={status}>{displayStatus(status, language)}</option>))}
          </select>
        </label>
        <label>
          {jt.timeline.retentionUntil}
          <input name="retentionUntil" type="date" defaultValue={governance.retentionUntilIso ?? ""}/>
        </label>
        <Button type="submit">{jt.timeline.saveGovernance}</Button>
      </form>);
}

export function JourneyTimelineSection(model: Pick<PatientJourneyPanelModel, "jt" | "filteredSessionEvents" | "sessionEvents" | "timelineFilter" | "setTimelineFilter" | "language" | "unfinishedClinicalNotes" | "canCompleteClinicalNotes" | "canEditTreatmentPlan" | "setAmendingNote" | "upcomingEvents" | "pastEvents" | "patientFilesWorkspace" | "renderTimelineAttachment" | "selectedPatient" | "journeyRecordsReady">) {
    const { jt, filteredSessionEvents, sessionEvents, timelineFilter, setTimelineFilter, language, unfinishedClinicalNotes, canCompleteClinicalNotes, canEditTreatmentPlan, setAmendingNote, upcomingEvents, pastEvents, patientFilesWorkspace, renderTimelineAttachment, selectedPatient, journeyRecordsReady } = model;
    const [shownCount, setShownCount] = useState(pageSize);
    if (!selectedPatient)
        return null;
    const dayGroups = groupJourneyTimelineEvents(pastEvents.slice(0, shownCount), language);
    const renderEvent = (event: JourneyTimelineEvent, time: string) => {
        const pictures = event.attachments?.filter((attachment) => isShownAsPicture(attachment) && attachment.canOpen !== false) ?? [];
        return (<div className="timeline-event" key={event.id}>
            <details className="chart-timeline-event">
              <summary>
                <time>{time}</time>
                <span className={`chart-event-marker ${statusClass(event.group)}`}/>
                <span className="chart-timeline-event-body">
                  <span>{event.kind}</span>
                  <strong>{event.title}</strong>
                </span>
                <StatusPill status={event.status}/>
              </summary>
              <div className="timeline-event-detail">
                {event.detail && <p>{event.detail}</p>}
                {event.note && event.note.amendments.length > 0 && (<div className="timeline-amendments">
                    <strong>{jt.timeline.amendment}</strong>
                    {event.note.amendments.map((text) => <p key={text}>{text}</p>)}
                  </div>)}
                {event.note && canEditTreatmentPlan && (<Button compact className="timeline-amend" onClick={() => setAmendingNote({ id: event.note?.id ?? "", title: event.title })}>
                    <FilePlus2 size={16}/>
                    {jt.timeline.amend}
                  </Button>)}
                {event.attachments && event.attachments.length > 0 && (<div className="timeline-attachment-list">
                    {event.attachments.map((attachment) => renderTimelineAttachment(attachment, "preview"))}
                  </div>)}
                {event.patientFileGovernance && patientFilesWorkspace?.canMutate && (<FileControls governance={event.patientFileGovernance} jt={jt} language={language} patientId={selectedPatient.id}/>)}
              </div>
            </details>
            {pictures.length > 0 && (<div className="timeline-event-pictures">
                {pictures.map((attachment) => renderTimelineAttachment(attachment, "compact"))}
              </div>)}
          </div>);
    };
    return (<section className="panel chart-timeline-panel" id="chart-timeline">
            <PanelHeader icon={CalendarDays} title={jt.timeline.title} action={`${filteredSessionEvents.length}/${sessionEvents.length}`}/>

            <TimelineCommentForm jt={jt} patientId={selectedPatient.id} journeyRecordsReady={journeyRecordsReady} renderTimelineAttachment={renderTimelineAttachment}/>

            <div className="segmented chart-filter-row" role="group" aria-label={jt.timeline.title}>
              {journeyTimelineFilters.map((filter) => (<button className={timelineFilter === filter ? "active" : ""} type="button" key={filter} onClick={() => {
                setTimelineFilter(filter);
                setShownCount(pageSize);
            }}>
                  {displayStatus(filter, language)}
                </button>))}
            </div>

            {unfinishedClinicalNotes.length > 0 &&
            (timelineFilter === "All" || timelineFilter === "Clinical") && (<section className="timeline-unfinished" aria-label={jt.timeline.unfinishedNotes}>
                  <header>
                    <div>
                      <strong>{jt.timeline.unfinishedNotes}</strong>
                      <span>{jt.timeline.unfinishedNotesHint}</span>
                    </div>
                    <span className="timeline-unfinished-count">
                      {unfinishedClinicalNotes.length}
                    </span>
                  </header>
                  <div className="timeline-unfinished-list">
                    {unfinishedClinicalNotes.map((note) => (<article key={note.id}>
                        <div>
                          <time>
                            {formatJourneyTimelineDateTime(journeyTimelineTimestamp(note.createdAtIso ?? note.createdAt), note.createdAt, language)}
                          </time>
                          <strong>
                            {clinicalNoteTitle(note) ?? jt.clinical.soapNote}
                          </strong>
                          <p>{clinicalNoteDetail(note, jt)}</p>
                          <small>{note.author}</small>
                        </div>
                        {canCompleteClinicalNotes && (<form action={lockClinicalNoteAction} onSubmit={(submitEvent) => {
                        if (!window.confirm(jt.timeline.completeNoteConfirm)) {
                            submitEvent.preventDefault();
                        }
                    }}>
                            <input name="noteId" type="hidden" value={note.id}/>
                            <input name="patientId" type="hidden" value={selectedPatient.id}/>
                            <Button type="submit">
                              <CheckCircle2 size={16}/>
                              {jt.timeline.completeNote}
                            </Button>
                          </form>)}
                      </article>))}
                  </div>
                </section>)}

            <div className="journey-timeline chart-timeline">
              {upcomingEvents.length > 0 && (<section className="timeline-day-group timeline-upcoming">
                  <header className="timeline-day-header">
                    <strong>{jt.timeline.upcoming}</strong>
                    <span>{upcomingEvents.length} {jt.timeline.eventCount}</span>
                  </header>
                  <div className="timeline-day-events">
                    {upcomingEvents.map((event) => renderEvent(event, `${journeyTimelineDayKey(event.sortMs).split("-").slice(1).reverse().join("/")} ${formatJourneyTimelineTime(event.sortMs, event.label, language)}`))}
                  </div>
                </section>)}
              {dayGroups.map((dayGroup) => (<section className="timeline-day-group" key={dayGroup.id}>
                    <header className="timeline-day-header">
                      <time>{dayGroup.label}</time>
                      <span>
                        {dayGroup.events.length} {jt.timeline.eventCount}
                      </span>
                    </header>
                    <div className="timeline-day-events">
                      {dayGroup.events.map((event) => renderEvent(event, formatJourneyTimelineTime(event.sortMs, "", language)))}
                    </div>
                  </section>))}
              {filteredSessionEvents.length === 0 && <EmptyState label={jt.empty.noMatchingEvents}/>}
              {pastEvents.length > shownCount && (<Button className="timeline-older" onClick={() => setShownCount(shownCount + pageSize)}>
                  {jt.timeline.olderEvents} ({pastEvents.length - shownCount})
                </Button>)}
            </div>
          </section>);
}
