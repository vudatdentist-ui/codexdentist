import { formDataToPayload, postRustAction } from "../api";
import { navigateTo } from "@/shared/navigation/router";

export async function resetPasswordAction(formData: FormData) {
  const payload = formDataToPayload(formData);
  const token = String(formData.get("token") ?? "");
  const result = await postRustAction("/actions/reset-password/resetPasswordAction", payload);
  if (result.ok) {
    navigateTo("/login?reset=success", { replace: true, refresh: true });
    return;
  }
  const error =
    result.status === 429
      ? "rate-limited"
      : result.code.includes("expired") || result.status === 410
        ? "expired"
        : "invalid";
  const params = new URLSearchParams({ error });
  if (token) params.set("token", token);
  navigateTo(`/reset-password?${params.toString()}`, { replace: true });
}
