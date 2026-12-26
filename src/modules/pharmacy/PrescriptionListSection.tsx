"use client";

import { FileText, Printer } from "lucide-react";
import Link from "next/link";
import { markPrescriptionPrintedAction, signPrescriptionAction } from "@/app/(app)/pharmacy/actions";
import { EmptyState, PanelHeader } from "@/shared/ui";
import { StatusPill } from "./pharmacy-shared";
import type { PharmacyModel } from "./pharmacy-model";

type Props = Pick<PharmacyModel, "activePharmacySection" | "canMutate" | "prescriptions" | "setViewingPrescriptionId" | "text">;

export function PrescriptionListSection({ activePharmacySection, canMutate, prescriptions, setViewingPrescriptionId, text }: Props) {
  return (
    <>
      {activePharmacySection === "prescriptions" ? (
        <section className="panel">
          <PanelHeader icon={FileText} title={text.prescriptionList} action={`${prescriptions.length}`} />
          <div className="invoice-list">
            {prescriptions.length > 0 ? (
              prescriptions.map((prescription) => (
                <details className="pharmacy-prescription-card" key={prescription.id}>
                  <summary className="pharmacy-prescription-summary">
                    <div>
                      <strong>{prescription.prescriptionNo}</strong>
                      <span>
                        {prescription.patientName} · {prescription.items.length} {text.drug}
                      </span>
                      <small>
                        {text.createdAt}: {prescription.createdAt} · {text.prescriber}:{" "}
                        {prescription.prescriberName}
                      </small>
                    </div>
                    <StatusPill status={prescription.status} />
                    <span className="pharmacy-medication-card-toggle">{text.viewDetails}</span>
                  </summary>
                  <div className="pharmacy-prescription-card-body">
                    <div className="pharmacy-prescription-items">
                      {prescription.items.map((item) => (
                        <span className="pharmacy-prescription-item" key={item.id}>
                          <strong>{item.drugName}</strong>
                          {item.quantity ? ` · ${item.quantity}` : ""} · {item.sig}
                        </span>
                      ))}
                    </div>
                    <div className="invoice-actions pharmacy-prescription-actions">
                      <button type="button" onClick={() => setViewingPrescriptionId(prescription.id)}>
                        {text.view}
                      </button>
                      {prescription.status === "DRAFT" && (
                        <form
                          action={signPrescriptionAction}
                          onSubmit={(event) => {
                            if (!window.confirm(text.signConfirm)) {
                              event.preventDefault();
                            }
                          }}
                        >
                          <input name="prescriptionId" type="hidden" value={prescription.id} />
                          <button type="submit" disabled={!canMutate}>
                            {text.sign}
                          </button>
                        </form>
                      )}
                      {prescription.status === "SIGNED" ? (
                        <>
                          <form
                            action={markPrescriptionPrintedAction}
                            onSubmit={(event) => {
                              if (!window.confirm(text.printConfirm)) {
                                event.preventDefault();
                              }
                            }}
                          >
                            <input name="prescriptionId" type="hidden" value={prescription.id} />
                            <button type="submit" disabled={!canMutate}>
                              <Printer size={13} aria-hidden="true" />
                              {text.markPrinted}
                            </button>
                          </form>
                          <Link href={`/pharmacy/print/${encodeURIComponent(prescription.prescriptionNo)}`}>
                            <Printer size={13} aria-hidden="true" />
                            {text.print}
                          </Link>
                        </>
                      ) : (
                        <span className="pharmacy-action-note">{text.draftPrintLocked}</span>
                      )}
                    </div>
                  </div>
                </details>
              ))
            ) : (
              <EmptyState label={text.empty} />
            )}
          </div>
        </section>
      ) : null}
    </>
  );
}
