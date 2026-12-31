import type { Appointment, Clinic } from "@/lib/data";

export type SchedulePatientOption = {
  id: string;
  patientCode: string | null;
  name: string;
  clinicId: string;
  phone: string;
};

export type ScheduleProviderOption = {
  id: string;
  name: string;
  role: string;
  clinicIds: string[];
  operationalStatus?: "READY" | "BUSY";
};

export type ScheduleChairOption = {
  id: string;
  name: string;
  clinicId: string;
  operationalStatus?: "READY" | "BUSY";
};

/** What to know about a patient before they sit down. */
export type PatientCaution = { age: number | null; alerts: string[] };

export type ScheduleWorkspace = {
  source: "database" | "demo";
  canMutate: boolean;
  message: string | null;
  clinics: Clinic[];
  patients: SchedulePatientOption[];
  providers: ScheduleProviderOption[];
  chairs: ScheduleChairOption[];
  appointments: Appointment[];
  /** What today's patients still owe; absent for people who may not see money. */
  amountDueByPatient?: Record<string, number>;
  /** Age and medical alerts of today's patients; absent for people who may not open records. */
  cautionsByPatient?: Record<string, PatientCaution>;
};
