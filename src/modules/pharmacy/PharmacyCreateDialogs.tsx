"use client";

import { Activity, ClipboardList, X } from "lucide-react";
import { createMedicationAction, createPrescriptionTemplateAction } from "@/app/(app)/pharmacy/actions";
import { Button, IconButton, OperationalDialog } from "@/shared/ui";
import type { PharmacyModel } from "./pharmacy-model";

type Props = Pick<PharmacyModel, "canMutate" | "language" | "pharmacyModal" | "setPharmacyModal" | "text">;

export function PharmacyCreateDialogs({ canMutate, language, pharmacyModal, setPharmacyModal, text }: Props) {
  return (
    <>
      {pharmacyModal === "template" && (
        <OperationalDialog label={text.template} onClose={() => setPharmacyModal(null)}>
          <form action={createPrescriptionTemplateAction} className="progress-modal pharmacy-modal" onClick={(event) => event.stopPropagation()} onSubmit={() => setPharmacyModal(null)}>
            <div className="progress-modal-header">
              <div>
                <span>{text.templateShort}</span>
                <h3>{text.template}</h3>
              </div>
              <IconButton small onClick={() => setPharmacyModal(null)} label={text.close}>
                <X size={16} />
              </IconButton>
            </div>
            <div className="staff-form modal-form-grid">
              <label>
                {text.code}
                <input name="code" placeholder="ENDO" disabled={!canMutate} required />
              </label>
              <label>
                {text.name}
                <input name="name" disabled={!canMutate} required />
              </label>
              <label>
                {text.diagnosis}
                <input name="diagnosis" disabled={!canMutate} />
              </label>
              <label>
                {text.drug}
                <input
                  name="drugName"
                  list="pharmacy-medication-library-options"
                  placeholder={text.customDrug}
                  disabled={!canMutate}
                  required
                />
              </label>
              <label>
                {text.sig}
                <input name="sig" disabled={!canMutate} required />
              </label>
              <label>
                {text.quantity}
                <input name="quantity" disabled={!canMutate} />
              </label>
            </div>
            <div className="progress-modal-actions">
              <Button onClick={() => setPharmacyModal(null)}>
                {text.cancel}
              </Button>
              <Button variant="primary" type="submit" disabled={!canMutate}>
                <ClipboardList size={16} />
                {text.save}
              </Button>
            </div>
          </form>
        </OperationalDialog>
      )}

      {pharmacyModal === "medication" && (
        <OperationalDialog label={text.medication} onClose={() => setPharmacyModal(null)}>
          <form action={createMedicationAction} className="progress-modal pharmacy-modal" onClick={(event) => event.stopPropagation()} onSubmit={() => setPharmacyModal(null)}>
            <div className="progress-modal-header">
              <div>
                <span>{text.medicationList}</span>
                <h3>{text.medication}</h3>
              </div>
              <IconButton small onClick={() => setPharmacyModal(null)} label={text.close}>
                <X size={16} />
              </IconButton>
            </div>
            <div className="staff-form modal-form-grid">
              <label>
                {text.code}
                <input name="code" placeholder="AMOX500" disabled={!canMutate} required />
              </label>
              <label>
                {text.generic}
                <input name="genericName" placeholder="Paracetamol" disabled={!canMutate} required />
              </label>
              <label>
                {text.brand}
                <input name="brandName" placeholder="Efferalgan" disabled={!canMutate} />
              </label>
              <label>
                {text.strength}
                <input name="strength" placeholder="500mg" disabled={!canMutate} />
              </label>
              <label>
                {text.form}
                <input name="form" placeholder="Viên nén" disabled={!canMutate} />
              </label>
              <label>
                {text.route}
                <input name="route" placeholder={language === "vi" ? "Uống" : "Oral"} disabled={!canMutate} />
              </label>
              <label>
                {text.frequency}
                <input name="frequency" placeholder={language === "vi" ? "Mỗi 8 giờ" : "Every 8 hours"} disabled={!canMutate} />
              </label>
              <label className="clinical-wide">
                {text.sig}
                <textarea name="defaultSig" disabled={!canMutate} />
              </label>
              <label className="clinical-wide">
                {text.warnings}
                <textarea name="warnings" disabled={!canMutate} />
              </label>
            </div>
            <div className="progress-modal-actions">
              <Button onClick={() => setPharmacyModal(null)}>
                {text.cancel}
              </Button>
              <Button variant="primary" type="submit" disabled={!canMutate}>
                <Activity size={16} />
                {text.save}
              </Button>
            </div>
          </form>
        </OperationalDialog>
      )}
    </>
  );
}
