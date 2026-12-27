import { FileText } from "lucide-react";
import { amendClinicalNoteAction } from "@/spa/actions/clinical";
import { Button, OperationalDialog } from "@/shared/ui";
import type { PatientJourneyPanelModel } from "./journey-model";

export function NoteAmendmentDialog({ jt, language, selectedPatient, amendingNote, setAmendingNote }: Pick<PatientJourneyPanelModel, "jt" | "language" | "selectedPatient" | "amendingNote" | "setAmendingNote">) {
    if (!amendingNote || !selectedPatient)
        return null;
    return (<OperationalDialog label={jt.timeline.amend} onClose={() => setAmendingNote(null)}>
          <form action={async (formData) => {
            if (await amendClinicalNoteAction(formData)) setAmendingNote(null);
        }} className="progress-modal journey-progress-modal note-amendment-form">
            <input name="noteId" type="hidden" value={amendingNote.id}/>
            <input name="patientId" type="hidden" value={selectedPatient.id}/>
            <div className="progress-modal-header">
              <div>
                <span>{jt.timeline.amend}</span>
                <h3>{amendingNote.title}</h3>
              </div>
            </div>
            <p>{jt.timeline.amendHint}</p>
            <div className="progress-modal-grid modal-form-grid">
              <label className="progress-modal-note">
                {jt.timeline.amendReason}
                <input name="reason" maxLength={300} placeholder={jt.timeline.amendReasonPlaceholder} required/>
              </label>
              <label className="progress-modal-note">
                {jt.timeline.amendText}
                <textarea name="assessment" required rows={5}/>
              </label>
            </div>
            <div className="progress-modal-actions">
              <Button onClick={() => setAmendingNote(null)}>
                {language === "vi" ? "Hủy" : "Cancel"}
              </Button>
              <Button variant="primary" type="submit">
                <FileText size={16}/>
                {jt.timeline.amend}
              </Button>
            </div>
          </form>
        </OperationalDialog>);
}
