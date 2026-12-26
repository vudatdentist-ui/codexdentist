import { postRustAction } from "../api";
import { navigateTo } from "@/shared/navigation/router";

export async function startDemoWorkspaceAction() {
  const result = await postRustAction<{ redirectUrl?: string }>(
    "/actions/demo/startDemoWorkspaceAction",
    {},
  );
  if (result.ok) {
    navigateTo(result.data.redirectUrl || "/dashboard", { replace: true, refresh: true });
    return;
  }
  const error = result.status === 429 ? "rate-limited" : "unavailable";
  navigateTo(`/demo?error=${encodeURIComponent(error)}`, { replace: true });
}
