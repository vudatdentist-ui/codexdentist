"use client";

import { FileText, Settings } from "lucide-react";
import { displayMedicationName as pharmacyMedicationDisplayName } from "@/lib/medication-presentation";
import { EmptyState, IconButton, PanelHeader } from "@/shared/ui";
import { pharmacyMedicationDispenseHint, pharmacyMedicationIndication, pharmacyMedicationInteractions, pharmacyMedicationNotes, pharmacyMedicationSideEffects } from "./pharmacy-shared";
import type { PharmacyModel } from "./pharmacy-model";

type Props = Pick<PharmacyModel, "activePharmacySection" | "canMutate" | "language" | "medicationGroups" | "medications" | "setEditingMedicationId" | "text">;

export function MedicationListSection({ activePharmacySection, canMutate, language, medicationGroups, medications, setEditingMedicationId, text }: Props) {
  return (
    <>
      {activePharmacySection === "medications" ? (
        <section className="panel">
          <PanelHeader icon={FileText} title={text.medicationList} action={`${medications.length}`} />
          <div className="pharmacy-group-list">
            {medicationGroups.length > 0 ? (
              medicationGroups.map((group) => (
                <div className="pharmacy-group" key={group.name}>
                  <div className="pharmacy-group-title">
                    <strong>{group.name}</strong>
                    <span>{group.items.length}</span>
                  </div>
                  <div className="pharmacy-medication-card-list">
                    {group.items.map((medication) => {
                      const notes = pharmacyMedicationNotes(medication, language);

                      return (
                        <details className="pharmacy-medication-card" key={medication.id}>
                          <summary className="pharmacy-medication-card-summary">
                            <div>
                              <span>{medication.code}</span>
                              <h3>{pharmacyMedicationDisplayName(medication)}</h3>
                              <p>
                                {[
                                  medication.genericName,
                                  medication.brandName ? `${text.brand}: ${medication.brandName}` : null,
                                ]
                                  .filter(Boolean)
                                  .join(" · ")}
                              </p>
                            </div>
                            <div className="pharmacy-medication-card-form">
                              <small>{text.commonForm}</small>
                              <strong>{medication.form ?? "-"}</strong>
                            </div>
                            <span className="pharmacy-medication-card-toggle">{text.viewDetails}</span>
                          </summary>
                          <IconButton
                            small className="pharmacy-card-edit"
                            disabled={!canMutate}
                            onClick={() => setEditingMedicationId(medication.id)}
                            label={`${text.edit} ${pharmacyMedicationDisplayName(medication)}`}
                          >
                            <Settings size={15} />
                          </IconButton>
                          <div className="pharmacy-medication-card-body">
                            <div className="pharmacy-medication-indication">
                              <span>{text.indications}</span>
                              <strong>{pharmacyMedicationIndication(medication, language)}</strong>
                            </div>
                            <div className="pharmacy-medication-strength">
                              <strong>{medication.strength ?? medication.form ?? "-"}</strong>
                              <span>{text.selectedStrength}</span>
                            </div>
                            <div className="pharmacy-medication-facts">
                              <div>
                                <span>{text.dose}</span>
                                <strong>{medication.defaultDose ?? "-"}</strong>
                              </div>
                              <div>
                                <span>{text.dispense}</span>
                                <strong>{pharmacyMedicationDispenseHint(medication)}</strong>
                              </div>
                              <div>
                                <span>{text.route}</span>
                                <strong>{medication.route ?? "-"}</strong>
                              </div>
                              <div>
                                <span>{text.frequency}</span>
                                <strong>{medication.frequency ?? "-"}</strong>
                              </div>
                            </div>
                            <div className="pharmacy-medication-directions">
                              <strong>{text.sig}</strong>
                              <p>{medication.defaultSig ?? "-"}</p>
                            </div>
                            {medication.warnings.length > 0 ? (
                              <div className="pharmacy-medication-warning">
                                <strong>{text.precautions}</strong>
                                <ul>
                                  {medication.warnings.map((warning) => (
                                    <li key={warning}>{warning}</li>
                                  ))}
                                </ul>
                              </div>
                            ) : null}
                            <div className="pharmacy-medication-notes">
                              <strong>{text.notesHints}</strong>
                              <ul>
                                {notes.map((note) => (
                                  <li key={note}>{note}</li>
                                ))}
                              </ul>
                            </div>
                            <details className="pharmacy-medication-more">
                              <summary>{text.interactions}</summary>
                              <p>{pharmacyMedicationInteractions(medication, language)}</p>
                            </details>
                            <details className="pharmacy-medication-more">
                              <summary>{text.sideEffects}</summary>
                              <p>{pharmacyMedicationSideEffects(medication, language)}</p>
                            </details>
                          </div>
                        </details>
                      );
                    })}
                  </div>
                </div>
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
