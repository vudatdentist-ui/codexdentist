import { formDataToPayload, postRustAction } from "../api";
import { navigateTo } from "@/shared/navigation/router";

export async function completeFirstRunSetupAction(formData: FormData) {
  const payload = formDataToPayload(formData);
  const result = await postRustAction("/actions/setup/completeFirstRunSetupAction", payload);
  if (result.ok) {
    navigateTo("/dashboard", { replace: true, refresh: true });
    return;
  }
  const error = result.code.includes("password_confirmation")
    ? "password-confirmation"
    : result.code.includes("password")
      ? "password"
      : result.status === 400
        ? "invalid"
        : "failed";
  navigateTo(`/setup?error=${encodeURIComponent(error)}`, { replace: true });
}
