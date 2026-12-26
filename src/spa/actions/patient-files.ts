import { runFormAction, withNotice } from "../api";

export async function updatePatientFileGovernanceAction(formData: FormData) {
  const patientId = String(formData.get("patientId") ?? "");
  await runFormAction("/actions/patient-files/updatePatientFileGovernanceAction", formData, {
    successRedirect: () => withNotice("/journey", "files-governance-updated", { patientId }),
    errorRedirect: () => withNotice("/journey", "files-database", { patientId }),
  });
}
