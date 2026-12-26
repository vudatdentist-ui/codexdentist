import assert from "node:assert/strict";
import { assertHealthy, login, workspace } from "./api-client.mjs";

// Which role may read which workspace, checked on the server: the screen a person
// sees is never the authorization.
const everything = ["dashboard", "reports", "accounting", "schedule", "patients", "journey", "billing", "staff", "settings"];
const roles = {
  owner: { allow: everything, deny: [] },
  area: { allow: everything, deny: [] },
  manager: { allow: everything, deny: [] },
  frontdesk: { allow: ["schedule", "patients", "journey", "billing", "crm"], deny: ["settings", "staff", "accounting", "reports"] },
  dentist: { allow: ["schedule", "journey", "clinical", "pharmacy"], deny: ["billing", "settings", "reports", "accounting"] },
  hygienist: { allow: ["schedule", "patients", "journey", "clinical", "pharmacy", "staff?scope=self"], deny: ["billing", "settings", "reports", "staff"] },
  billing: { allow: ["patients", "journey", "billing", "services", "staff?scope=self"], deny: ["settings", "staff", "accounting", "reports"] },
  patient: { allow: ["patient-app"], deny: [...everything, "clinical", "pharmacy", "forms", "inventory", "crm", "services", "staff-directory", "patient-files"] },
};

await assertHealthy();
await Promise.all(Object.entries(roles).map(async ([role, { allow, deny }]) => {
  const cookie = await login(`${role}@nhavista.vn`);
  for (const view of allow) {
    const { status, text } = await workspace(cookie, view);
    assert.equal(status, 200, `${role} may read ${view}, got ${status} ${text.slice(0, 120)}`);
  }
  for (const view of deny) assert.equal((await workspace(cookie, view)).status, 403, `${role} may not read ${view}`);
  console.log(`ok role ${role}`);
}));
for (const view of everything) assert.equal((await workspace("", view)).status, 401, `${view} needs a session`);
console.log("ok role smoke");
