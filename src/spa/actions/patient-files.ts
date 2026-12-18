import { postRustMultipart, runFormAction, withNotice } from "../api";
import { navigateTo } from "../shims/next-navigation";

export async function createPatientFileAction(formData: FormData) {
  const patientId = String(formData.get("patientId") ?? "");
  const file = formData.get("file");
  const hasUploadedFile = file instanceof File && file.size > 0;

  if (hasUploadedFile) {
    const result = await postRustMultipart("/actions/patient-files/uploadPatientFileAction", formData);
    if (result.ok) {
      navigateTo(withNotice("/journey", "files-created", { patientId }), {
        replace: false,
        refresh: true,
      });
      return;
    }
    const notice =
      result.status === 413
        ? "files-too-large"
        : result.status === 415
          ? "files-unsupported"
          : result.status === 403
            ? "files-denied"
            : "files-database";
    navigateTo(withNotice("/journey", notice, { patientId }), { replace: true });
    return;
  }

  await runFormAction("/actions/patient-files/createPatientFileAction", formData, {
    successRedirect: () => withNotice("/journey", "files-created", { patientId }),
    errorRedirect: () => withNotice("/journey", "files-database", { patientId }),
  });
}

export async function updatePatientFileGovernanceAction(formData: FormData) {
  const patientId = String(formData.get("patientId") ?? "");
  await runFormAction("/actions/patient-files/updatePatientFileGovernanceAction", formData, {
    successRedirect: () => withNotice("/journey", "files-governance-updated", { patientId }),
    errorRedirect: () => withNotice("/journey", "files-database", { patientId }),
  });
}

export async function deletePatientFileAction(formData: FormData) {
  const patientId = String(formData.get("patientId") ?? "");
  await runFormAction("/actions/patient-files/deletePatientFileAction", formData, {
    successRedirect: () => withNotice("/journey", "files-deleted", { patientId }),
    errorRedirect: () => withNotice("/journey", "files-database", { patientId }),
  });
}
