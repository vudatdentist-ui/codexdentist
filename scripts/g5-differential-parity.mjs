import { getAccountingWorkspace } from "@/lib/accounting";
import { getBillingWorkspace } from "@/lib/billing";
import { getClinicalWorkspace } from "@/lib/clinical";
import { getCommunityWorkspace } from "@/lib/community";
import { getCrmWorkspace } from "@/lib/crm";
import { getDashboardWorkspace } from "@/lib/dashboard";
import { getFormsWorkspace } from "@/lib/forms";
import { getInventoryWorkspace } from "@/lib/inventory";
import { getJourneyRecordsWorkspace } from "@/lib/journey-records";
import { getLearningWorkspace } from "@/lib/learning";
import { getPatientFilesWorkspace } from "@/lib/patient-files";
import { getPatientPortalWorkspace } from "@/lib/patient-portal";
import { getPatientWorkspace } from "@/lib/patients";
import { getStaffPayrollWorkspace } from "@/lib/payroll";
import { getPharmacyWorkspace } from "@/lib/pharmacy";
import { getReportsWorkspace } from "@/lib/reports";
import { getScheduleWorkspace } from "@/lib/schedule";
import { getServicesWorkspace } from "@/lib/services";
import { getSettingsWorkspace } from "@/lib/settings";
import { getStaffDirectory } from "@/lib/staff-directory";
import { getTaskInboxWorkspace } from "@/lib/task-inbox";
import { getTreatmentWorkspace } from "@/lib/treatments";

const RUST_API_URL = (process.env.RUST_API_URL || "http://127.0.0.1:8080").replace(/\/$/, "");
const ORIGIN = process.env.APP_BASE_URL || "http://127.0.0.1:3000";

const VOLATILE_KEYS = new Set(["generatedAt", "syncedAt", "timestamp"]);
const UNORDERED_ID_ARRAYS = new Set(["clinicIds"]);

async function rustLogin(email, password) {
  const res = await fetch(`${RUST_API_URL}/api/v1/auth/login`, {
    method: "POST",
    headers: {
      "content-type": "application/json",
      origin: ORIGIN,
    },
    body: JSON.stringify({ email, password }),
  });
  if (!res.ok) {
    throw new Error(`Rust login failed for ${email}: HTTP ${res.status} ${await res.text()}`);
  }
  const setCookie = res.headers.get("set-cookie");
  if (!setCookie) throw new Error(`Missing Set-Cookie on Rust login for ${email}`);
  const cookiePair = setCookie.split(";", 1)[0];
  const body = await res.json();
  return { cookie: cookiePair, session: body.session };
}

async function rustLogout(cookie) {
  await fetch(`${RUST_API_URL}/api/v1/auth/logout`, {
    method: "POST",
    headers: { cookie, origin: ORIGIN },
  });
}

async function rustGet(path, cookie) {
  const res = await fetch(`${RUST_API_URL}/api/v1${path}`, {
    headers: { cookie },
  });
  const text = await res.text();
  if (!res.ok) {
    throw new Error(`Rust GET ${path} failed: HTTP ${res.status} ${text.slice(0, 300)}`);
  }
  return JSON.parse(text);
}

function normalize(val) {
  return JSON.parse(JSON.stringify(val));
}

function diffValues(expected, actual, path = "$", diffs = [], maxDiffs = 25) {
  if (diffs.length >= maxDiffs) return diffs;

  if (expected === actual) return diffs;
  if (expected === null || actual === null || typeof expected !== typeof actual) {
    diffs.push(`${path}: expected=${JSON.stringify(expected)} actual=${JSON.stringify(actual)}`);
    return diffs;
  }

  if (typeof expected === "number") {
    if (Math.abs(expected - actual) > 0.01) {
      diffs.push(`${path}: expected=${expected} actual=${actual}`);
    }
    return diffs;
  }

  if (Array.isArray(expected)) {
    if (!Array.isArray(actual)) {
      diffs.push(`${path}: expected Array(${expected.length}) got ${typeof actual}`);
      return diffs;
    }
    if (expected.length !== actual.length) {
      diffs.push(`${path}.length: expected=${expected.length} actual=${actual.length}`);
    }
    const len = Math.min(expected.length, actual.length);
    for (let i = 0; i < len; i++) {
      diffValues(expected[i], actual[i], `${path}[${i}]`, diffs, maxDiffs);
      if (diffs.length >= maxDiffs) break;
    }
    return diffs;
  }

  if (typeof expected === "object") {
    const expKeys = Object.keys(expected).filter((k) => expected[k] !== undefined);
    const actKeys = Object.keys(actual).filter((k) => actual[k] !== undefined);
    const allKeys = new Set([...expKeys, ...actKeys]);
    for (const key of allKeys) {
      if (VOLATILE_KEYS.has(key)) continue;
      if (!(key in actual)) {
        diffs.push(`${path}.${key}: MISSING in Rust (Next=${JSON.stringify(expected[key])?.slice(0, 100)})`);
      } else if (!(key in expected)) {
        diffs.push(`${path}.${key}: EXTRA in Rust (Rust=${JSON.stringify(actual[key])?.slice(0, 100)})`);
      } else if (UNORDERED_ID_ARRAYS.has(key) && Array.isArray(expected[key]) && Array.isArray(actual[key])) {
        diffValues([...expected[key]].sort(), [...actual[key]].sort(), `${path}.${key}`, diffs, maxDiffs);
      } else {
        diffValues(expected[key], actual[key], `${path}.${key}`, diffs, maxDiffs);
      }
      if (diffs.length >= maxDiffs) break;
    }
    return diffs;
  }

  if (expected !== actual) {
    diffs.push(`${path}: expected=${JSON.stringify(expected)} actual=${JSON.stringify(actual)}`);
  }
  return diffs;
}

const owner = await rustLogin("owner@nhavista.vn", "demo1234");
const dentist = await rustLogin("dentist@nhavista.vn", "demo1234");
const patient = await rustLogin("patient@nhavista.vn", "demo1234");

const checks = [
  ["dashboard (OWNER)", "/workspaces/dashboard", owner, (s) => getDashboardWorkspace(s)],
  ["task-inbox (OWNER)", "/workspaces/task-inbox", owner, (s) => getTaskInboxWorkspace(s)],
  ["patients+due (OWNER)", "/workspaces/patients?includeAmountDue=true", owner, (s) => getPatientWorkspace(s, { includeAmountDue: true })],
  ["patients (DENTIST)", "/workspaces/patients?includeAmountDue=true", dentist, (s) => getPatientWorkspace(s, { includeAmountDue: true })],
  ["staff-directory (OWNER)", "/workspaces/staff-directory", owner, (s) => getStaffDirectory(s)],
  ["schedule today (OWNER)", "/workspaces/schedule?scope=today", owner, (s) => getScheduleWorkspace(s, { scope: "today" })],
  ["schedule all (OWNER)", "/workspaces/schedule?scope=all", owner, (s) => getScheduleWorkspace(s, { scope: "all" })],
  ["services (OWNER)", "/workspaces/services", owner, (s) => getServicesWorkspace(s)],
  ["reports (OWNER)", "/workspaces/reports?from=2026-01-01&to=2026-12-31", owner, (s) => getReportsWorkspace(s, { from: "2026-01-01", to: "2026-12-31" })],
  ["clinical (OWNER)", "/workspaces/clinical", owner, (s) => getClinicalWorkspace(s)],
  ["treatment (OWNER)", "/workspaces/treatment", owner, (s) => getTreatmentWorkspace(s)],
  ["journey (OWNER)", "/workspaces/journey", owner, (s) => getJourneyRecordsWorkspace(s)],
  ["forms (OWNER)", "/workspaces/forms", owner, (s) => getFormsWorkspace(s)],
  ["patient-files (OWNER)", "/workspaces/patient-files", owner, (s) => getPatientFilesWorkspace(s)],
  ["billing (OWNER)", "/workspaces/billing", owner, (s) => getBillingWorkspace(s)],
  ["accounting (OWNER)", "/workspaces/accounting", owner, (s) => getAccountingWorkspace(s)],
  ["staff payroll (OWNER)", "/workspaces/staff", owner, (s) => getStaffPayrollWorkspace(s)],
  ["employee-app self (DENTIST)", "/workspaces/staff?scope=self", dentist, (s) => getStaffPayrollWorkspace(s, { scope: "self" })],
  ["inventory (OWNER)", "/workspaces/inventory", owner, (s) => getInventoryWorkspace(s)],
  ["pharmacy (OWNER)", "/workspaces/pharmacy", owner, (s) => getPharmacyWorkspace(s)],
  ["settings (OWNER)", "/workspaces/settings", owner, (s) => getSettingsWorkspace(s)],
  ["crm (OWNER)", "/workspaces/crm", owner, (s) => getCrmWorkspace(s)],
  ["learning (OWNER)", "/workspaces/learning", owner, (s) => getLearningWorkspace(s)],
  ["community (OWNER)", "/workspaces/community", owner, (s) => getCommunityWorkspace(s)],
  ["patient-app (OWNER)", "/workspaces/patient-app", owner, (s) => getPatientPortalWorkspace(s)],
  ["patient-app (PATIENT)", "/workspaces/patient-app", patient, (s) => getPatientPortalWorkspace(s)],
];

let failed = 0;
for (const [label, path, actor, nodeLoader] of checks) {
  try {
    const [nodeData, rustData] = await Promise.all([
      nodeLoader(actor.session).then(normalize),
      rustGet(path, actor.cookie).then(normalize),
    ]);
    const diffs = diffValues(nodeData, rustData);
    if (diffs.length === 0) {
      console.log(`PASS  ${label}`);
    } else {
      failed++;
      console.error(`DIFF  ${label} (${diffs.length} mismatch(es)):`);
      for (const d of diffs.slice(0, 15)) {
        console.error(`      ${d}`);
      }
    }
  } catch (err) {
    failed++;
    console.error(`FAIL  ${label}: ${err.message}`);
  }
}

await Promise.all([
  rustLogout(owner.cookie),
  rustLogout(dentist.cookie),
  rustLogout(patient.cookie),
]);

console.log(`\nG5 Differential Parity Summary: ${checks.length - failed}/${checks.length} exact matches.`);
if (failed > 0) {
  process.exit(1);
}
