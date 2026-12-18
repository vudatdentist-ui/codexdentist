import type { PatientOdontogramStage } from "@/lib/journey-records-types";
import { postRustAction } from "../api";

export type SavePatientOdontogramResult =
  | {
      ok: true;
      stage: PatientOdontogramStage;
      revision: number;
      updatedAt: string;
      initializedCurrent: boolean;
    }
  | {
      ok: false;
      code: "CONFLICT" | "DENIED" | "INVALID" | "NOT_FOUND" | "UNAVAILABLE";
      message: string;
    };

export type ResetPatientOdontogramStagesResult =
  | {
      ok: true;
      revisions: Record<PatientOdontogramStage, number>;
      updatedAt: string;
    }
  | {
      ok: false;
      code: "CONFLICT" | "DENIED" | "INVALID" | "NOT_FOUND" | "UNAVAILABLE";
      message: string;
    };

function mapErrorCode(
  status: number,
  code: string,
): "CONFLICT" | "DENIED" | "INVALID" | "NOT_FOUND" | "UNAVAILABLE" {
  if (status === 409 || code.toUpperCase() === "CONFLICT") return "CONFLICT";
  if (status === 403 || code.toUpperCase() === "DENIED") return "DENIED";
  if (status === 404 || code.toUpperCase() === "NOT_FOUND") return "NOT_FOUND";
  if (status === 400 || code.toUpperCase() === "INVALID") return "INVALID";
  return "UNAVAILABLE";
}

export async function savePatientOdontogramAction(input: {
  patientId: string;
  stage: PatientOdontogramStage;
  expectedRevision: number | null;
  data: unknown;
}): Promise<SavePatientOdontogramResult> {
  const result = await postRustAction<SavePatientOdontogramResult>(
    "/actions/journey-odontogram/savePatientOdontogramAction",
    input,
  );
  if (result.ok) {
    return result.data;
  }
  return {
    ok: false,
    code: mapErrorCode(result.status, result.code),
    message: result.message || "Chưa lưu được odontogram. Vui lòng thử lại.",
  };
}

export async function resetPatientOdontogramStagesAction(input: {
  patientId: string;
  expectedRevisions: Record<PatientOdontogramStage, number | null>;
}): Promise<ResetPatientOdontogramStagesResult> {
  const result = await postRustAction<ResetPatientOdontogramStagesResult>(
    "/actions/journey-odontogram/resetPatientOdontogramStagesAction",
    input,
  );
  if (result.ok) {
    return result.data;
  }
  return {
    ok: false,
    code: mapErrorCode(result.status, result.code),
    message: result.message || "Chưa reset được odontogram. Vui lòng thử lại.",
  };
}
