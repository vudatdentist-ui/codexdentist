"use client";

import { Activity, CheckCircle2, ClipboardList, FileText, Trash2, X } from "lucide-react";
import { createPrescriptionAction } from "@/app/(app)/pharmacy/actions";
import { PatientSearchCombobox } from "@/components/PatientSearchCombobox";
import { displayMedicationName as pharmacyMedicationDisplayName } from "@/lib/medication-presentation";
import { normalizeSearchText } from "@/shared/search";
import { Button, IconButton, OperationalDialog } from "@/shared/ui";
import { createPharmacyPrescriptionRow } from "./pharmacy-shared";
import type { PharmacyModel } from "./pharmacy-model";

type Props = Pick<PharmacyModel, "activeMedicationSearchRowId" | "applyMedicationToPrescriptionRow" | "applyPrescriptionTemplate" | "canMutate" | "canSubmitPrescription" | "medications" | "patients" | "pharmacyModal" | "prescriptionDiagnosis" | "prescriptionNotes" | "prescriptionPatientQuery" | "prescriptionPatientSearchMatches" | "prescriptionRows" | "selectedPrescriptionPatient" | "selectedPrescriptionTemplate" | "selectedPrescriptionTemplateId" | "setActiveMedicationSearchRowId" | "setPharmacyModal" | "setPrescriptionDiagnosis" | "setPrescriptionNotes" | "setPrescriptionPatientQuery" | "setPrescriptionRow" | "setPrescriptionRows" | "setSelectedPrescriptionPatientId" | "setSelectedPrescriptionTemplateId" | "templates" | "text">;

export function PrescriptionDialog({ activeMedicationSearchRowId, applyMedicationToPrescriptionRow, applyPrescriptionTemplate, canMutate, canSubmitPrescription, medications, patients, pharmacyModal, prescriptionDiagnosis, prescriptionNotes, prescriptionPatientQuery, prescriptionPatientSearchMatches, prescriptionRows, selectedPrescriptionPatient, selectedPrescriptionTemplate, selectedPrescriptionTemplateId, setActiveMedicationSearchRowId, setPharmacyModal, setPrescriptionDiagnosis, setPrescriptionNotes, setPrescriptionPatientQuery, setPrescriptionRow, setPrescriptionRows, setSelectedPrescriptionPatientId, setSelectedPrescriptionTemplateId, templates, text }: Props) {
  return (
    <>
      {pharmacyModal === "prescription" && (
        <OperationalDialog label={text.prescription} onClose={() => setPharmacyModal(null)}>
          <form
            action={createPrescriptionAction}
            className="progress-modal pharmacy-modal pharmacy-prescription-modal"
            onClick={(event) => event.stopPropagation()}
            onSubmit={(event) => {
              const submitter = (event.nativeEvent as SubmitEvent).submitter as HTMLButtonElement | null;

              if (!canSubmitPrescription) {
                event.preventDefault();
                return;
              }

              if (submitter?.value === "sign" && !window.confirm(text.signNowConfirm)) {
                event.preventDefault();
                return;
              }

              setPharmacyModal(null);
            }}
          >
            <div className="progress-modal-header">
              <div>
                <span>{text.rxShort}</span>
                <h3>{text.prescription}</h3>
              </div>
              <IconButton small onClick={() => setPharmacyModal(null)} label={text.close}>
                <X size={16} />
              </IconButton>
            </div>
            <input name="patientId" type="hidden" value={selectedPrescriptionPatient?.id ?? ""} />
            <input name="templateId" type="hidden" value={selectedPrescriptionTemplateId} />
            <div className="pharmacy-prescription-builder">
              <section className="pharmacy-prescription-step">
                <div className="pharmacy-prescription-step-header">
                  <span>1</span>
                  <strong>{text.patient}</strong>
                </div>
                <PatientSearchCombobox
                  disabled={!canMutate || patients.length === 0}
                  hideIcon
                  matches={prescriptionPatientSearchMatches}
                  noResultsLabel={text.noPatientResults}
                  onQueryChange={(value) => {
                    setPrescriptionPatientQuery(value);
                    setSelectedPrescriptionPatientId("");
                  }}
                  onSelect={(patient) => {
                    setSelectedPrescriptionPatientId(patient.id);
                    setPrescriptionPatientQuery("");
                  }}
                  placeholder={text.patientSearchPlaceholder}
                  query={prescriptionPatientQuery}
                  selectedPatient={
                    selectedPrescriptionPatient
                      ? {
                          id: selectedPrescriptionPatient.id,
                          name: selectedPrescriptionPatient.name,
                          phone: selectedPrescriptionPatient.phone ?? "-",
                        }
                      : null
                  }
                  selectLabel={text.patient}
                />
                {!selectedPrescriptionPatient ? (
                  <small className="field-helper warning">{text.selectPatientFirst}</small>
                ) : null}
                {selectedPrescriptionPatient?.medicalAlerts.length ? (
                  <div className="schedule-alert">
                    <strong>{text.medicalAlerts}:</strong>{" "}
                    {selectedPrescriptionPatient.medicalAlerts.join(", ")}
                  </div>
                ) : null}
              </section>

              <section className="pharmacy-prescription-step">
                <div className="pharmacy-prescription-step-header">
                  <span>2</span>
                  <strong>{text.templatePreview}</strong>
                </div>
                <div className="pharmacy-template-apply-row">
                  <label>
                    {text.templateShort}
                    <select
                      disabled={!canMutate || templates.length === 0}
                      onChange={(event) => {
                        const templateId = event.target.value;
                        const nextTemplate =
                          templates.find((template) => template.id === templateId) ?? null;

                        setSelectedPrescriptionTemplateId(templateId);

                        if (nextTemplate) {
                          applyPrescriptionTemplate(nextTemplate);
                        }
                      }}
                      value={selectedPrescriptionTemplateId}
                    >
                      <option value="">{text.manualTemplate}</option>
                      {templates.map((template) => (
                        <option value={template.id} key={template.id}>
                          {template.code} - {template.name}
                        </option>
                      ))}
                    </select>
                  </label>
                  <Button
                    disabled={!canMutate || !selectedPrescriptionTemplate}
                    onClick={() => applyPrescriptionTemplate()}
                  >
                    <ClipboardList size={16} />
                    {text.applyTemplate}
                  </Button>
                </div>
                {selectedPrescriptionTemplate ? (
                  <div className="pharmacy-template-preview">
                    <strong>{selectedPrescriptionTemplate.name}</strong>
                    <small>{selectedPrescriptionTemplate.diagnosis ?? "-"}</small>
                    <div>
                      {selectedPrescriptionTemplate.items.map((item) => (
                        <span key={item.id}>
                          {item.drugName}
                          {item.quantity ? ` · ${item.quantity}` : ""}
                        </span>
                      ))}
                    </div>
                  </div>
                ) : null}
              </section>

              <section className="pharmacy-prescription-step">
                <div className="pharmacy-prescription-step-header">
                  <span>3</span>
                  <strong>{text.diagnosis}</strong>
                </div>
                <div className="staff-form modal-form-grid">
                  <label>
                    {text.diagnosis}
                    <input
                      name="diagnosis"
                      disabled={!canMutate}
                      onChange={(event) => setPrescriptionDiagnosis(event.target.value)}
                      value={prescriptionDiagnosis}
                    />
                  </label>
                  <label>
                    {text.notes}
                    <input
                      name="notes"
                      disabled={!canMutate}
                      onChange={(event) => setPrescriptionNotes(event.target.value)}
                      value={prescriptionNotes}
                    />
                  </label>
                </div>
              </section>

              <section className="pharmacy-prescription-step">
                <div className="pharmacy-prescription-step-header">
                  <span>4</span>
                  <strong>{text.medicationRows}</strong>
                </div>
                <div className="pharmacy-rx-row-list">
                  {prescriptionRows.map((row, index) => {
                    const medicationQuery = normalizeSearchText(row.medicationQuery);
                    const medicationMatches = medicationQuery
                      ? medications
                          .filter((medication) =>
                            normalizeSearchText(
                              `${medication.code} ${pharmacyMedicationDisplayName(medication)} ${medication.form ?? ""}`,
                            ).includes(medicationQuery),
                          )
                          .slice(0, 6)
                      : [];

                    return (
                      <article className="pharmacy-rx-row" key={row.id}>
                        <div className="pharmacy-rx-row-head">
                          <span>{index + 1}</span>
                          <label>
                            <input
                              disabled={!canMutate}
                              onBlur={() => setActiveMedicationSearchRowId(null)}
                              onChange={(event) => {
                                setPrescriptionRow(row.id, {
                                  medicationId: "",
                                  medicationQuery: event.target.value,
                                  drugName: event.target.value,
                                });
                                setActiveMedicationSearchRowId(row.id);
                              }}
                              onFocus={() => setActiveMedicationSearchRowId(row.id)}
                              placeholder={text.customDrug}
                              value={row.medicationQuery || row.drugName}
                            />
                            <input name="medicationId" type="hidden" value={row.medicationId} />
                            <input name="drugName" type="hidden" value={row.drugName} />
                            {activeMedicationSearchRowId === row.id && medicationQuery ? (
                              <div className="pharmacy-medication-results">
                                {medicationMatches.length > 0 ? (
                                  medicationMatches.map((medication) => (
                                    <button
                                      key={medication.id}
                                      type="button"
                                      onMouseDown={(event) => event.preventDefault()}
                                      onClick={() => applyMedicationToPrescriptionRow(row.id, medication)}
                                    >
                                      <strong>{medication.code}</strong>
                                      <span>{pharmacyMedicationDisplayName(medication)}</span>
                                    </button>
                                  ))
                                ) : (
                                  <div>{text.empty}</div>
                                )}
                              </div>
                            ) : null}
                          </label>
                          <input
                            aria-label={text.quantity}
                            className="pharmacy-rx-quantity-input"
                            name="quantity"
                            placeholder={text.quantity}
                            value={row.quantity}
                            disabled={!canMutate}
                            onChange={(event) =>
                              setPrescriptionRow(row.id, { quantity: event.target.value })
                            }
                          />
                          <IconButton
                            small
                            disabled={!canMutate || prescriptionRows.length === 1}
                            onClick={() =>
                              setPrescriptionRows((rows) => rows.filter((item) => item.id !== row.id))
                            }
                            label={text.removeRow}
                          >
                            <Trash2 size={15} />
                          </IconButton>
                        </div>
                        <div className="pharmacy-rx-row-grid">
                          <label className="clinical-wide">
                            {text.sig}
                            <textarea name="sig" value={row.sig} disabled={!canMutate} onChange={(event) => setPrescriptionRow(row.id, { sig: event.target.value })} />
                          </label>
                        </div>
                      </article>
                    );
                  })}
                </div>
                <Button
                  disabled={!canMutate}
                  onClick={() => setPrescriptionRows((rows) => [...rows, createPharmacyPrescriptionRow()])}
                >
                  <Activity size={16} />
                  {text.addRow}
                </Button>
              </section>
            </div>
            <div className="progress-modal-actions">
              <Button onClick={() => setPharmacyModal(null)}>
                {text.cancel}
              </Button>
              <Button type="submit" name="intent" value="draft" disabled={!canSubmitPrescription}>
                <FileText size={16} />
                {text.saveDraft}
              </Button>
              <Button variant="primary" type="submit" name="intent" value="sign" disabled={!canSubmitPrescription}>
                <CheckCircle2 size={16} />
                {text.signNow}
              </Button>
            </div>
          </form>
        </OperationalDialog>
      )}
    </>
  );
}
