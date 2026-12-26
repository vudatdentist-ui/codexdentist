"use client";

import type { ReactNode } from "react";
import type { Clinic, Patient } from "@/lib/data";
import { PatientRecordHeader } from "@/workspaces/patients/PatientRecordHeader";
import type { PatientRecordTab } from "@/workspaces/patients/patient-record-tabs";
import { PatientSelectionBoundary } from "@/workspaces/patients/PatientSelectionBoundary";

/** Shows a clinic-wide screen as one section of the open patient's record. */
export function PatientRecordSection({ active, amountDueByPatient, available, children, clinics, patientId, patients, permittedViews }: {
  active: PatientRecordTab;
  amountDueByPatient?: Record<string, number>;
  /** False while the patient list could not be loaded. */
  available: boolean;
  children: ReactNode;
  clinics: Array<Pick<Clinic, "id" | "name">>;
  patientId: string;
  patients: Patient[];
  permittedViews: ReadonlySet<string>;
}) {
  const patient = patients.find((item) => item.id === patientId);
  return (
    <PatientSelectionBoundary available={available} patientIds={patients.map((item) => item.id)} selectedPatientId={patient?.id ?? ""}>
      {patient ? (
        <section className="view-stack">
          <PatientRecordHeader
            active={active}
            amountDue={amountDueByPatient ? amountDueByPatient[patient.id] ?? 0 : undefined}
            clinicName={clinics.find((clinic) => clinic.id === patient.clinicId)?.name}
            patient={patient}
            permittedViews={permittedViews}
          />
          {children}
        </section>
      ) : null}
    </PatientSelectionBoundary>
  );
}
