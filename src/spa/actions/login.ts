import { defaultViewForRole, viewRoutes } from "@/lib/permissions";
import type { AppSession } from "@/lib/session";
import { withPasskey } from "./passkeys";
import { formDataToPayload, postRustAction } from "../api";
import { navigateTo } from "@/shared/navigation/router";

function safeNextPath(fallback: string): string {
  if (typeof window === "undefined") return fallback;
  const next = new URLSearchParams(window.location.search).get("next");
  if (next && next.startsWith("/") && !next.startsWith("//") && !next.includes("\\") && !next.startsWith("/login")) {
    return next;
  }
  return fallback;
}

function mapLoginError(status: number, code: string): string {
  if (status === 429 || code.includes("rate")) return "rate-limited";
  if (code.includes("password_change") || code.includes("password-change")) return "password-change-required";
  if (code.includes("tenant")) return "tenant-not-found";
  if (code.includes("trial")) return "trial-expired";
  if (code.includes("expired")) return "expired";
  if (status >= 500 || status === 0) return "database";
  return "invalid";
}

export async function loginAction(formData: FormData) {
  const payload = formDataToPayload(formData);
  const result = await withPasskey<{ session: AppSession }>("/actions/login/loginAction", payload).catch(() => null);
  if (!result) {
    navigateTo("/login?error=passkey", { replace: true });
    return;
  }
  if (result.ok) {
    navigateTo(safeNextPath(viewRoutes[defaultViewForRole(result.data.session)]), { replace: true, refresh: true });
    return;
  }
  navigateTo(`/login?error=${encodeURIComponent(mapLoginError(result.status, result.code))}`, {
    replace: true,
  });
}

export async function forgotPasswordAction(formData: FormData) {
  const payload = formDataToPayload(formData);
  await postRustAction("/actions/login/forgotPasswordAction", payload);
  navigateTo("/login?forgot=sent", { replace: true });
}
