"use client";

import { useSearchParams } from "next/navigation";
import { useMemo, useState } from "react";
import { useAppLanguage } from "@/components/AppLanguage";
import { visibleActionNoticeParam } from "@/lib/action-notices";
import { displayMedicationName as pharmacyMedicationDisplayName } from "@/lib/medication-presentation";
import { patientCodeFor } from "@/lib/patient-presentation";
import type { PatientWorkspace } from "@/lib/patient-types";
import type { PharmacyWorkspace } from "@/lib/pharmacy-types";
import { normalizeSearchText } from "@/shared/search";
import { type PatientSearchRecord, type PharmacyPrescriptionRow, createPharmacyPrescriptionRow, mergePharmacyDirections, pharmacyMedicationGroupName, useNoticeText } from "./pharmacy-shared";
import { getText } from "./pharmacy-labels";

export function usePharmacyModel({
  patientWorkspace,
  pharmacyWorkspace,
  recordPatientId = "",
  visibleClinicIds,
}: {
  patientWorkspace?: PatientWorkspace | null;
  pharmacyWorkspace?: PharmacyWorkspace | null;
  /** Set when the panel is a section of one patient's record. */
  recordPatientId?: string;
  visibleClinicIds: Set<string>;
}) {
  const { language } = useAppLanguage();
  const [activePharmacySection, setActivePharmacySection] = useState<
    "prescriptions" | "medications" | "templates"
  >("prescriptions");
  const searchParams = useSearchParams();
  const notice = useNoticeText(visibleActionNoticeParam(searchParams.get("notice")));
  const patients = (
    pharmacyWorkspace?.patients ??
    patientWorkspace?.patients.map((patient) => ({
      id: patient.id,
      name: patient.name,
      phone: patient.phone,
      clinicId: patient.clinicId,
      medicalAlerts: patient.flags,
    })) ??
    []
  ).filter((patient) => visibleClinicIds.has(patient.clinicId) && (!recordPatientId || patient.id === recordPatientId));
  const medications = (pharmacyWorkspace?.medications ?? []).filter(
    (medication) => medication.active,
  );
  const templates = (pharmacyWorkspace?.templates ?? []).filter(
    (template) => template.active,
  );
  const prescriptions = (pharmacyWorkspace?.prescriptions ?? []).filter((prescription) =>
    visibleClinicIds.has(prescription.clinicId) && (!recordPatientId || prescription.patientId === recordPatientId),
  );
  const canMutate = pharmacyWorkspace?.canMutate ?? false;
  const [pharmacyModal, setPharmacyModal] = useState<
    "prescription" | "template" | "medication" | null
  >(null);
  const [editingMedicationId, setEditingMedicationId] = useState("");
  const [editingTemplateId, setEditingTemplateId] = useState("");
  const [printingTemplateId, setPrintingTemplateId] = useState("");
  const [printPatientId, setPrintPatientId] = useState("");
  const [viewingPrescriptionId, setViewingPrescriptionId] = useState("");
  const [prescriptionPatientQuery, setPrescriptionPatientQuery] = useState("");
  const [selectedPrescriptionPatientId, setSelectedPrescriptionPatientId] = useState("");
  const [selectedPrescriptionTemplateId, setSelectedPrescriptionTemplateId] = useState("");
  const [prescriptionDiagnosis, setPrescriptionDiagnosis] = useState("");
  const [prescriptionNotes, setPrescriptionNotes] = useState("");
  const [prescriptionRows, setPrescriptionRows] = useState<PharmacyPrescriptionRow[]>([
    createPharmacyPrescriptionRow(),
  ]);
  const [activeMedicationSearchRowId, setActiveMedicationSearchRowId] = useState<string | null>(null);
  const editingMedication =
    medications.find((medication) => medication.id === editingMedicationId) ?? null;
  const editingTemplate =
    templates.find((template) => template.id === editingTemplateId) ?? null;
  const printingTemplate =
    templates.find((template) => template.id === printingTemplateId) ?? null;
  const selectedPrescriptionPatient =
    patients.find((patient) => patient.id === selectedPrescriptionPatientId) ?? null;
  const selectedPrescriptionTemplate =
    templates.find((template) => template.id === selectedPrescriptionTemplateId) ?? null;
  const viewingPrescription =
    prescriptions.find((prescription) => prescription.id === viewingPrescriptionId) ?? null;
  const prescriptionPatientSearchRecords: PatientSearchRecord[] = useMemo(
    () =>
      patients.map((patient) => ({
        id: patient.id,
        name: patient.name,
        phone: patient.phone ?? "-",
      })),
    [patients],
  );
  const prescriptionPatientSearchMatches = useMemo(() => {
    const query = normalizeSearchText(prescriptionPatientQuery);

    if (!query) {
      return [];
    }

    return prescriptionPatientSearchRecords.filter((patient) =>
      normalizeSearchText(
        `${patientCodeFor(patient)} ${patient.name} ${patient.phone ?? ""} ${patient.email ?? ""}`,
      ).includes(query),
    );
  }, [prescriptionPatientQuery, prescriptionPatientSearchRecords]);
  const medicationGroups = useMemo(() => {
    const groups = new Map<string, typeof medications>();

    for (const medication of medications) {
      const groupName = pharmacyMedicationGroupName(medication, language);
      groups.set(groupName, [...(groups.get(groupName) ?? []), medication]);
    }

    return Array.from(groups.entries()).map(([name, items]) => ({
      name,
      items,
    }));
  }, [language, medications]);
  const text = getText(language);
  const setPrescriptionRow = (
    rowId: string,
    patch: Partial<PharmacyPrescriptionRow>,
  ) => {
    setPrescriptionRows((rows) =>
      rows.map((row) => (row.id === rowId ? { ...row, ...patch } : row)),
    );
  };
  const applyMedicationToPrescriptionRow = (
    rowId: string,
    medication: (typeof medications)[number],
  ) => {
    setPrescriptionRow(rowId, {
      medicationId: medication.id,
      medicationQuery: `${medication.code} - ${pharmacyMedicationDisplayName(medication)}`,
      drugName: pharmacyMedicationDisplayName(medication),
      sig: medication.defaultSig ?? "",
    });
    setActiveMedicationSearchRowId(null);
  };
  const applyPrescriptionTemplate = (
    template = selectedPrescriptionTemplate,
  ) => {
    if (!template) {
      return;
    }

    setPrescriptionDiagnosis(template.diagnosis ?? "");
    setPrescriptionNotes(template.instructions ?? "");
    setPrescriptionRows(
      template.items.length > 0
        ? template.items.map((item) => ({
            ...createPharmacyPrescriptionRow(),
            medicationId: item.medicationId ?? "",
            medicationQuery: item.drugName,
            drugName: item.drugName,
            sig: mergePharmacyDirections(item.sig, item.instructions),
            quantity: item.quantity ?? "",
            durationDays: item.durationDays ? String(item.durationDays) : "",
          }))
        : [createPharmacyPrescriptionRow()],
    );
  };
  const resetPrescriptionForm = () => {
    setPrescriptionPatientQuery("");
    setSelectedPrescriptionPatientId(recordPatientId);
    setSelectedPrescriptionTemplateId("");
    setPrescriptionDiagnosis("");
    setPrescriptionNotes("");
    setPrescriptionRows([createPharmacyPrescriptionRow()]);
    setActiveMedicationSearchRowId(null);
  };
  const hasValidPrescriptionRow = prescriptionRows.some((row) => {
    const hasDrug = Boolean(row.medicationId || row.drugName.trim());
    const hasDirections = Boolean(
      row.sig.trim() ||
        row.dose.trim() ||
        row.frequency.trim() ||
        row.route.trim() ||
        row.instructions.trim(),
    );

    return hasDrug && hasDirections;
  });
  const canSubmitPrescription =
    canMutate && Boolean(selectedPrescriptionPatient) && hasValidPrescriptionRow;

  return { activeMedicationSearchRowId, activePharmacySection, applyMedicationToPrescriptionRow, applyPrescriptionTemplate, canMutate, canSubmitPrescription, editingMedication, editingTemplate, language, medicationGroups, medications, notice, patients, pharmacyModal, pharmacyWorkspace, prescriptionDiagnosis, prescriptionNotes, prescriptionPatientQuery, prescriptionPatientSearchMatches, prescriptionRows, prescriptions, printPatientId, recordPatientId, printingTemplate, resetPrescriptionForm, selectedPrescriptionPatient, selectedPrescriptionTemplate, selectedPrescriptionTemplateId, setActiveMedicationSearchRowId, setActivePharmacySection, setEditingMedicationId, setEditingTemplateId, setPharmacyModal, setPrescriptionDiagnosis, setPrescriptionNotes, setPrescriptionPatientQuery, setPrescriptionRow, setPrescriptionRows, setPrintPatientId, setPrintingTemplateId, setSelectedPrescriptionPatientId, setSelectedPrescriptionTemplateId, setViewingPrescriptionId, templates, text, viewingPrescription };
}

export type PharmacyModel = ReturnType<typeof usePharmacyModel>;
