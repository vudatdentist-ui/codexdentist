import { formDataToPayload, postRustAction } from "../api";
import { navigateTo } from "@/shared/navigation/router";

export async function createTrialAccountAction(formData: FormData) {
  const payload = formDataToPayload(formData);
  const result = await postRustAction("/actions/signup/createTrialAccountAction", payload);
  if (result.ok) {
    navigateTo("/dashboard", { replace: true, refresh: true });
    return;
  }
  const error =
    result.status === 429
      ? "rate-limited"
      : result.status === 409 || result.code.includes("exists")
        ? "account-exists"
        : result.code.includes("confirmation")
          ? "password-confirmation"
          : result.code.includes("password")
            ? "password"
            : result.status === 400
              ? "invalid"
              : "failed";
  navigateTo(`/signup?error=${encodeURIComponent(error)}`, { replace: true });
}
