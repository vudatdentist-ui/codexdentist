"use client";

import { Activity, ClipboardList, X } from "lucide-react";
import { createMedicationAction, createPrescriptionTemplateAction } from "@/app/(app)/pharmacy/actions";
import { displayMedicationName as pharmacyMedicationDisplayName } from "@/lib/medication-presentation";
import { Button, IconButton, OperationalDialog } from "@/shared/ui";
import { mergePharmacyDirections } from "./pharmacy-shared";
import type { PharmacyModel } from "./pharmacy-model";

type Props = Pick<PharmacyModel, "canMutate" | "editingMedication" | "editingTemplate" | "language" | "setEditingMedicationId" | "setEditingTemplateId" | "text">;

export function PharmacyEditDialogs({ canMutate, editingMedication, editingTemplate, language, setEditingMedicationId, setEditingTemplateId, text }: Props) {
  return (
    <>
      {editingMedication && (
        <OperationalDialog label={pharmacyMedicationDisplayName(editingMedication)} onClose={() => setEditingMedicationId("")}>
          <form action={createMedicationAction} className="progress-modal pharmacy-modal" onClick={(event) => event.stopPropagation()} onSubmit={() => setEditingMedicationId("")}>
            <div className="progress-modal-header">
              <div>
                <span>{editingMedication.code}</span>
                <h3>{pharmacyMedicationDisplayName(editingMedication)}</h3>
              </div>
              <IconButton small onClick={() => setEditingMedicationId("")} label={text.close}>
                <X size={16} />
              </IconButton>
            </div>
            <div className="staff-form modal-form-grid">
              <label>
                {text.code}
                <input name="code" defaultValue={editingMedication.code} readOnly required />
              </label>
              <label>
                {text.generic}
                <input name="genericName" defaultValue={editingMedication.genericName} disabled={!canMutate} required />
              </label>
              <label>
                {text.brand}
                <input name="brandName" defaultValue={editingMedication.brandName ?? ""} disabled={!canMutate} />
              </label>
              <label>
                {text.strength}
                <input name="strength" defaultValue={editingMedication.strength ?? ""} disabled={!canMutate} />
              </label>
              <label>
                {text.form}
                <input name="form" defaultValue={editingMedication.form ?? ""} disabled={!canMutate} />
              </label>
              <label>
                {text.route}
                <input name="route" defaultValue={editingMedication.route ?? ""} disabled={!canMutate} />
              </label>
              <label>
                {text.frequency}
                <input name="frequency" defaultValue={editingMedication.frequency ?? ""} disabled={!canMutate} />
              </label>
              <label className="clinical-wide">
                {text.sig}
                <textarea name="defaultSig" defaultValue={editingMedication.defaultSig ?? ""} disabled={!canMutate} />
              </label>
              <label className="clinical-wide">
                {text.warnings}
                <textarea name="warnings" defaultValue={editingMedication.warnings.join(", ")} disabled={!canMutate} />
              </label>
            </div>
            <div className="progress-modal-actions">
              <Button onClick={() => setEditingMedicationId("")}>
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

      {editingTemplate && (
        <OperationalDialog label={editingTemplate.name} onClose={() => setEditingTemplateId("")}>
          <form action={createPrescriptionTemplateAction} className="progress-modal pharmacy-modal pharmacy-template-modal" onClick={(event) => event.stopPropagation()} onSubmit={() => setEditingTemplateId("")}>
            <div className="progress-modal-header">
              <div>
                <span>{editingTemplate.code}</span>
                <h3>{editingTemplate.name}</h3>
              </div>
              <IconButton small onClick={() => setEditingTemplateId("")} label={text.close}>
                <X size={16} />
              </IconButton>
            </div>
            <div className="staff-form modal-form-grid">
              <label>
                {text.code}
                <input name="code" defaultValue={editingTemplate.code} readOnly required />
              </label>
              <label>
                {text.name}
                <input name="name" defaultValue={editingTemplate.name} disabled={!canMutate} required />
              </label>
              <label>
                {text.diagnosis}
                <input name="diagnosis" defaultValue={editingTemplate.diagnosis ?? ""} disabled={!canMutate} />
              </label>
              <label className="clinical-wide">
                {text.instructions}
                <textarea name="instructions" defaultValue={editingTemplate.instructions ?? ""} disabled={!canMutate} />
              </label>
            </div>
            <div className="pharmacy-template-items">
              {editingTemplate.items.map((item, index) => (
                <div className="pharmacy-template-item" key={item.id}>
                  <div className="pharmacy-template-item-head">
                    <span>{index + 1}</span>
                    <input
                      name="drugName"
                      defaultValue={item.drugName}
                      list="pharmacy-medication-library-options"
                      placeholder={text.customDrug}
                      disabled={!canMutate}
                    />
                    <input name="quantity" defaultValue={item.quantity ?? ""} placeholder={text.quantity} disabled={!canMutate} />
                  </div>
                  <label>
                    {text.sig}
                    <textarea
                      name="sig"
                      defaultValue={mergePharmacyDirections(item.sig, item.instructions)}
                      placeholder={
                        language === "vi"
                          ? "Mỗi lần uống 1 viên, ngày uống 2 lần vào buổi sáng và buổi tối sau ăn. Uống sau ăn, uống nhiều nước, dùng đủ số ngày được kê..."
                          : "Take 1 tablet each time, twice daily in the morning and evening after meals. Take after food, with water, and complete the prescribed course..."
                      }
                      disabled={!canMutate}
                      required
                    />
                  </label>
                </div>
              ))}
              <div className="pharmacy-template-item">
                <div className="pharmacy-template-item-head">
                  <span>+</span>
                  <input
                    name="drugName"
                    list="pharmacy-medication-library-options"
                    placeholder={text.addItemIfNeeded}
                    disabled={!canMutate}
                  />
                  <input name="quantity" placeholder={text.quantity} disabled={!canMutate} />
                </div>
                <label>
                  {text.sig}
                  <textarea
                    name="sig"
                    placeholder={
                      language === "vi"
                        ? "Mỗi lần uống 1 viên, ngày uống 2 lần vào buổi sáng và buổi tối sau ăn. Uống sau ăn, uống nhiều nước, dùng đủ số ngày được kê..."
                        : "Take 1 tablet each time, twice daily in the morning and evening after meals. Take after food, with water, and complete the prescribed course..."
                    }
                    disabled={!canMutate}
                  />
                </label>
              </div>
            </div>
            <div className="progress-modal-actions">
              <Button onClick={() => setEditingTemplateId("")}>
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
    </>
  );
}
