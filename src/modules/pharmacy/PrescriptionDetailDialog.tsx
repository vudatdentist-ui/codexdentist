import { Printer, X } from "lucide-react";
import Link from "@/shared/navigation/Link";
import { Button, IconButton, OperationalDialog } from "@/shared/ui";
import type { PharmacyModel } from "./pharmacy-model";

type Props = Pick<PharmacyModel, "setViewingPrescriptionId" | "text" | "viewingPrescription">;

export function PrescriptionDetailDialog({ setViewingPrescriptionId, text, viewingPrescription }: Props) {
  return (
    <>
      {viewingPrescription && (
        <OperationalDialog label={viewingPrescription.prescriptionNo} onClose={() => setViewingPrescriptionId("")}>
          <div className="progress-modal pharmacy-modal" onClick={(event) => event.stopPropagation()}>
            <div className="progress-modal-header">
              <div>
                <span>{viewingPrescription.prescriptionNo}</span>
                <h3>{viewingPrescription.patientName}</h3>
              </div>
              <IconButton small onClick={() => setViewingPrescriptionId("")} label={text.close}>
                <X size={16} />
              </IconButton>
            </div>
            <div className="pharmacy-detail-grid">
              <div>
                <span>{text.createdAt}</span>
                <strong>{viewingPrescription.createdAt}</strong>
              </div>
              <div>
                <span>{text.prescriber}</span>
                <strong>{viewingPrescription.prescriberName}</strong>
              </div>
              <div>
                <span>{text.signature}</span>
                <strong>{viewingPrescription.signedAt ?? "-"}</strong>
              </div>
              <div>
                <span>{text.print}</span>
                <strong>{viewingPrescription.printedAt ?? "-"}</strong>
              </div>
            </div>
            <div className="pharmacy-detail-note">
              <strong>{text.diagnosis}</strong>
              <p>{viewingPrescription.diagnosis ?? "-"}</p>
              {viewingPrescription.notes ? <p>{viewingPrescription.notes}</p> : null}
            </div>
            <div className="pharmacy-detail-items">
              {viewingPrescription.items.map((item, index) => (
                <article className="pharmacy-template-item" key={item.id}>
                  <div className="pharmacy-template-item-head">
                    <span>{index + 1}</span>
                    <strong>{item.drugName}</strong>
                    <small>{item.quantity ?? "-"}</small>
                    <small>{item.durationDays ? `${item.durationDays} ${text.days}` : "-"}</small>
                    <small>{item.strength ?? ""}</small>
                  </div>
                  <p>{item.sig}</p>
                  {item.instructions ? <small>{item.instructions}</small> : null}
                </article>
              ))}
            </div>
            <div className="progress-modal-actions">
              <Button onClick={() => setViewingPrescriptionId("")}>
                {text.close}
              </Button>
              {viewingPrescription.status === "SIGNED" ? (
                <Link className="primary-button" href={`/pharmacy/print/${encodeURIComponent(viewingPrescription.prescriptionNo)}`}>
                  <Printer size={16} />
                  {text.print}
                </Link>
              ) : null}
            </div>
          </div>
        </OperationalDialog>
      )}
    </>
  );
}
