"use client";

import { Activity, ClipboardList, FileText } from "lucide-react";
import { displayMedicationName as pharmacyMedicationDisplayName } from "@/lib/medication-presentation";
import { Button, MetricCard, WorkspaceTabs } from "@/shared/ui";
import { PrescriptionDialog } from "./PrescriptionDialog";
import { TemplatePrintDialog } from "./TemplatePrintDialog";
import { PrescriptionListSection } from "./PrescriptionListSection";
import { MedicationListSection } from "./MedicationListSection";
import { TemplateListSection } from "./TemplateListSection";
import { PrescriptionDetailDialog } from "./PrescriptionDetailDialog";
import { PharmacyCreateDialogs } from "./PharmacyCreateDialogs";
import { PharmacyEditDialogs } from "./PharmacyEditDialogs";
import { workspaceMessageText } from "./pharmacy-shared";
import { usePharmacyModel } from "./pharmacy-model";

export function PharmacyPanel(props: Parameters<typeof usePharmacyModel>[0]) {
  const model = usePharmacyModel(props);
  const { activePharmacySection, canMutate, language, medications, notice, patients, pharmacyWorkspace, prescriptions, recordPatientId, resetPrescriptionForm, setActivePharmacySection, setPharmacyModal, templates, text } = model;

  return (
    <section className="view-stack">
      <datalist id="pharmacy-medication-library-options">
        {medications.map((medication) => (
          <option
            key={medication.id}
            value={pharmacyMedicationDisplayName(medication)}
          >
            {medication.code}
          </option>
        ))}
      </datalist>
      {(pharmacyWorkspace?.message || notice) && (
        <div className={notice ? "schedule-alert action" : "schedule-alert"}>
          {notice ?? workspaceMessageText(pharmacyWorkspace?.message, language)}
        </div>
      )}
      {recordPatientId ? null : <><div className="metric-grid">
        <MetricCard label={text.medicationList} value={String(medications.length)} tone="blue" />
        <MetricCard label={text.metricTemplates} value={String(templates.length)} tone="teal" />
        <MetricCard label={text.prescriptionList} value={String(prescriptions.length)} tone="green" />
        <MetricCard
          label={text.metricSigned}
          value={String(prescriptions.filter((item) => item.status === "SIGNED").length)}
          tone="violet"
        />
      </div>
      <WorkspaceTabs className="segmented pharmacy-section-tabs" role="tablist" aria-label={text.heading}>
        {[
          { key: "prescriptions", label: text.tabPrescriptions },
          { key: "medications", label: text.tabMedications },
          { key: "templates", label: text.tabTemplates },
        ].map((section) => (
          <button
            aria-selected={activePharmacySection === section.key}
            className={activePharmacySection === section.key ? "active" : ""}
            key={section.key}
            onClick={() =>
              setActivePharmacySection(
                section.key as "prescriptions" | "medications" | "templates",
              )
            }
            role="tab"
            type="button"
          >
            {section.label}
          </button>
        ))}
      </WorkspaceTabs></>}
      <div className="service-action-row">
        {activePharmacySection === "prescriptions" ? (
          <Button
            variant="primary"
            disabled={!canMutate || patients.length === 0}
            onClick={() => {
              resetPrescriptionForm();
              setPharmacyModal("prescription");
            }}
          >
            <FileText size={16} />
            {text.prescription}
          </Button>
        ) : null}
        {activePharmacySection === "templates" ? (
          <Button
            variant="primary"
            disabled={!canMutate}
            onClick={() => setPharmacyModal("template")}
          >
            <ClipboardList size={16} />
            {text.template}
          </Button>
        ) : null}
        {activePharmacySection === "medications" ? (
          <Button
            variant="primary"
            disabled={!canMutate}
            onClick={() => setPharmacyModal("medication")}
          >
            <Activity size={16} />
            {text.medication}
          </Button>
        ) : null}
      </div>
      <PrescriptionDialog {...model} />
      <PharmacyCreateDialogs {...model} />
      <PharmacyEditDialogs {...model} />
      <TemplatePrintDialog {...model} />
      <PrescriptionListSection {...model} />
      <MedicationListSection {...model} />
      <TemplateListSection {...model} />
      <PrescriptionDetailDialog {...model} />
    </section>
  );
}
