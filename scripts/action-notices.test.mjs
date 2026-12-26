import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import test from "node:test";

// Which screen shows the result of each group of actions.
const screens = {
  "accounting": "src/modules/accounting/AccountingPanel.tsx",
  "billing": "src/modules/billing/billing-shared.tsx",
  "clinical": "src/modules/journey/journey-shared.tsx",
  "community": "src/modules/community/CommunityPanel.tsx",
  "crm": "src/modules/crm/CrmPanel.tsx",
  "dashboard": "src/modules/dashboard/Dashboard.tsx",
  "employee-app": "src/modules/employee-app/EmployeeAppPanel.tsx",
  "forms": "src/modules/forms/FormsPanel.tsx",
  "inventory": "src/modules/inventory/inventory-shared.tsx",
  "journey": "src/modules/journey/journey-shared.tsx",
  "journey-odontogram": "src/modules/journey/journey-shared.tsx",
  "journey-treatment": "src/modules/journey/journey-shared.tsx",
  "learning": "src/modules/learning/LearningPanel.tsx",
  "notifications": "src/modules/dashboard/Dashboard.tsx",
  "patient-app": "src/modules/patient-app/PatientAppPanel.tsx",
  "patient-files": "src/modules/journey/journey-shared.tsx",
  "patients": "src/modules/patients/PatientsPanel.tsx",
  "pharmacy": "src/modules/pharmacy/pharmacy-shared.tsx",
  "schedule": "src/modules/schedule/schedule-text.ts",
  "services": "src/modules/services/services-shared.tsx",
  "settings": "src/modules/settings/settings-shared.tsx",
  "staff": "src/modules/staff/staff-payroll-shared.tsx",
};
// Sign-in, sign-up, setup and demo pages show their own messages.
const outside = new Set(["app", "demo", "login", "reset-password", "setup", "signup"]);

test("every result an action reports has words on the screen that shows it", () => {
  const silent = [];
  for (const file of readdirSync("src/spa/actions")) {
    const group = file.replace(/\.ts$/, "");
    if (outside.has(group)) continue;
    assert.ok(screens[group], `${file} needs a screen in this test`);
    const screen = readFileSync(screens[group], "utf8");
    const source = readFileSync(`src/spa/actions/${file}`, "utf8")
      .replace(/^import .*$/gm, "").replace(/"\/[^"]*"/g, "");
    for (const [, code] of source.matchAll(/"([a-z]+(?:-[a-z0-9]+)+|updated|cancelled|conflict)"/g)) {
      if (!new RegExp(`(?:"${code}"|\\b${code}):`).test(screen)) silent.push(`${group}: ${code}`);
    }
  }
  assert.deepEqual([...new Set(silent)], []);
});
