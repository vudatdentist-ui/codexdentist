import { postRustAction } from "../api";
import { navigateTo } from "../shims/next-navigation";

export async function logoutAction() {
  await postRustAction("/actions/app/logoutAction", {});
  navigateTo("/login", { replace: true, refresh: true });
}
