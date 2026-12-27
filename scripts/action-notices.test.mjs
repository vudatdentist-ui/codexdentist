import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import test from "node:test";

const { load } = createRequire(import.meta.url)("./source-loader.cjs");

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
const outside = new Set(["app", "demo", "login", "passkeys", "reset-password", "setup", "signup"]);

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

test("a finished action clears itself and a refusal stays until it is read", () => {
  const { shouldKeepActionNotice } = load("src/lib/action-notices.ts");
  const wrong = [];
  let checked = 0;
  for (const file of readdirSync("src/spa/actions")) {
    const group = file.replace(/\.ts$/, "");
    if (outside.has(group)) continue;
    const source = readFileSync(`src/spa/actions/${file}`, "utf8");
    // Up to the next option of the same call.
    for (const [, side, codes] of source.matchAll(/(successRedirect|errorRedirect|errorNotice|statusNotices)\s*:([\s\S]*?)(?=\n\s*\w+:|\n\s*\}\))/g)) {
      for (const [, code] of codes.matchAll(/"([a-z]+(?:-[a-z0-9]+)+)"/g)) {
        checked += 1;
        if (shouldKeepActionNotice(code) !== (side !== "successRedirect")) wrong.push(`${group}: ${code}`);
      }
    }
  }
  assert.deepEqual(wrong, []);
  assert.ok(checked > 100, `only ${checked} results were read`);
  for (const code of ["files-too-large", "files-unsupported", "password-change", "rate-limited"]) assert.equal(shouldKeepActionNotice(code), true, code);
  for (const code of ["staff-clocked-in", "clinical-locked", "clinical-amended", "settings-chair-deactivated"]) assert.equal(shouldKeepActionNotice(code), false, code);
});

test('all financial safety denials have actionable Vietnamese and English notices', () => {
  const { shouldKeepActionNotice } = load('src/lib/action-notices.ts');
  assert.equal(shouldKeepActionNotice('billing-refund-recorded'), false);
  let shown;
  const screen = load('src/modules/billing/billing-shared.tsx', {
    'react/jsx-runtime': {}, '@/components/AppLanguage': { useAppLanguage: () => ({ language: shown }) }, '@/shared/ui': {},
    '@/lib/data': {}, '@/lib/billing-presentation': {}, '@/lib/patient-presentation': {},
  });
  for (const code of ['billing-money-invalid', 'billing-invoice-adjustment-locked',
    'billing-invoice-refund-void-unsupported', 'billing-invoice-ledger-unreconciled',
    'billing-refund-ledger-unreconciled', 'billing-refund-history-unreconciled',
    'billing-refund-commission-unreconciled', 'billing-refund-paid-commission-unsupported',
    'billing-refund-service-linked-unsupported', 'billing-refund-method-unsupported',
    'billing-refund-reference-conflict', 'billing-refund-intent-missing']) {
    assert.equal(shouldKeepActionNotice(code), true);
    for (const language of ['vi', 'en']) {
      shown = language;
      const notice = screen.useNoticeText(code);
      assert.ok(typeof notice === 'string' && notice.length > 20, `${code}/${language}`);
      assert.doesNotMatch(notice, /PostgreSQL|database|billing-/i);
    }
  }
});
