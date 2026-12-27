import { useEffect, useRef, useState } from "react";
import { useFormStatus } from "react-dom";
import { MessageSquareText } from "lucide-react";
import { createJourneyCommentAction } from "@/spa/actions/journey";
import { Button } from "@/shared/ui";
import { timelineFileKind, type JourneyTimelineAttachment } from "./journey-shared";
import type { PatientJourneyPanelModel } from "./journey-model";

const release = (attachments: JourneyTimelineAttachment[]) => attachments.forEach((attachment) => URL.revokeObjectURL(attachment.url));

/** Large pictures take a while to send, so the button says that it is working. */
function SaveLabel({ idle, saving }: { idle: string; saving: string }) {
    return useFormStatus().pending ? saving : idle;
}

export function TimelineCommentForm({ jt, patientId, journeyRecordsReady, renderTimelineAttachment }: Pick<PatientJourneyPanelModel, "jt" | "journeyRecordsReady" | "renderTimelineAttachment"> & { patientId: string }) {
    const [body, setBody] = useState("");
    const [attachments, setAttachments] = useState<JourneyTimelineAttachment[]>([]);
    const chosen = useRef(attachments);
    chosen.current = attachments;
    useEffect(() => () => release(chosen.current), []);
    const showFiles = (files: File[]) => {
        release(attachments);
        setAttachments(files.map((file, index) => ({
            id: `${file.name}-${file.size}-${index}`,
            name: file.name,
            url: URL.createObjectURL(file),
            mimeType: file.type || null,
            fileKind: timelineFileKind(file.name, file.type),
            sizeBytes: file.size,
        })));
    };
    return (<form action={async (formData) => {
            // Once saved the note is in the timeline below; leaving it here invites saving it twice.
            if (await createJourneyCommentAction(formData)) {
                setBody("");
                showFiles([]);
            }
        }} className="timeline-comment-form" id="chart-comment">
              <input name="patientId" type="hidden" value={patientId}/>
              <label>
                {jt.timeline.comment}
                <textarea name="body" value={body} onChange={(event) => setBody(event.target.value)} placeholder={jt.timeline.commentPlaceholder} disabled={!journeyRecordsReady}/>
              </label>
              <label>
                {jt.timeline.attachment}
                <input name="file" type="file" accept="image/*,video/mp4,video/quicktime,application/pdf,.pdf,.stl,.ply,.obj,.3mf,.glb,.gltf,.zip,.doc,.docx,.xls,.xlsx,.ppt,.pptx" disabled={!journeyRecordsReady} multiple onChange={(event) => showFiles(Array.from(event.currentTarget.files ?? []))}/>
              </label>
              {attachments.length > 0 && (<div className="timeline-attachment-list">
                  {attachments.map((attachment) => renderTimelineAttachment(attachment, "preview"))}
                </div>)}
              <Button variant="primary" type="submit" disabled={!journeyRecordsReady || (!body.trim() && attachments.length === 0)}>
                <MessageSquareText size={16}/>
                <SaveLabel idle={jt.timeline.postComment} saving={jt.timeline.saving}/>
              </Button>
            </form>);
}
