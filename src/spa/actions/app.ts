import { postRustAction } from "../api";
import { navigateTo } from "@/shared/navigation/router";

export async function logoutAction() {
  await postRustAction("/actions/app/logoutAction", {});
  navigateTo("/login", { replace: true, refresh: true });
}
