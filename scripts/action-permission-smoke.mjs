import assert from "node:assert/strict";
import { action, assertHealthy, baseUrl, call, login, mountedActions } from "./api-client.mjs";

// Who may run each action, checked by calling it. Owners and area managers may run all of
// them except where a group says otherwise; every role not named must get 403, whatever it
// sends. An action mounted on the server but missing here fails the test.
const PROBES = ["manager", "dentist", "hygienist", "frontdesk", "billing", "patient"];
const clinical = ["manager", "dentist", "hygienist"];
const care = [...clinical, "frontdesk"];
const team = [...care, "billing"];
const groups = [
  { roles: ["manager", "frontdesk"], actions: ["patients/createPatientAction", ...many("inventory", "createInventorySupplier createInventoryItemGroup createInventoryTag deactivateInventoryItemGroup deactivateInventoryTag deactivateInventorySupplier createInventoryItem updateInventoryItem updateEquipmentAsset recordInventoryMovement createPurchaseOrder receivePurchaseOrder")] },
  { roles: ["manager"], actions: ["patients/updatePatientLeadSourceAction", ...many("patient-files", "updatePatientFileGovernance deletePatientFile"), ...many("accounting", "createAccountingEntry voidAccountingEntry updateAccountingBudgetTarget"), ...many("learning", "createLearningContent assignLearningContent"), "notifications/createInAppNotificationAction", ...many("dashboard", "createWorkItem completeWorkItem retryFailedNotification"), ...many("staff", "createPayrollRunFromAccruals updatePayrollPolicy importPayrollPolicies createStaffShift clockInStaff clockOutStaff createLeaveRequest updateLeaveRequestStatus adjustAttendanceLog approvePayrollRun markPayrollRunPaid voidPayrollRun"), ...many("settings", "createStaff createStaffPasswordSetupLink updateStaffRole updateStaffProfile toggleStaffStatus createSourceCommissionPolicy toggleSourceCommissionPolicy generateSourceCommissionAccruals updateSourceCommissionAccrualStatus sendNotificationTest")] },
  { roles: care, actions: [...many("patients", "updatePatient updatePatientConsent"), ...many("schedule", "createAppointment updateAppointmentStatus rescheduleAppointment cancelAppointment updateChairOperationalStatus updateProviderOperationalStatus"), "journey/createJourneyCommentAction", ...many("forms", "createFormTemplate assignPatientForm completePatientForm voidPatientForm"), "patient-files/createPatientFileAction", ...many("crm", "createCrmLead addCrmActivity updateCrmLeadStatus convertCrmLeadToPatient generateCrmRecallTasks")] },
  { roles: clinical, actions: [...many("clinical", "createClinicalNote lockClinicalNote"), ...many("journey-odontogram", "savePatientOdontogram resetPatientOdontogramStages"), "journey-treatment/recordJourneyServiceProgressAction", "journey/recordJourneyServiceProgressAction", ...many("pharmacy", "createMedication createPrescriptionTemplate createPrescription signPrescription markPrescriptionPrinted dispensePrescription cancelPrescription")] },
  { roles: ["manager", "dentist"], actions: ["clinical/amendClinicalNoteAction", "journey/updateJourneyStateAction", ...many("journey-treatment", "createTreatmentPlan createJourneyTreatmentServices updateJourneyTreatmentServiceDiscount"), ...many("journey", "createJourneyTreatmentServices updateJourneyTreatmentServiceDiscount")] },
  { roles: ["manager", "frontdesk", "patient"], actions: ["journey-treatment/acceptTreatmentPlanAction", ...many("patient-app", "confirmPortalAppointment acceptPortalTreatment")] },
  { roles: ["manager", "frontdesk", "patient"], actions: ["patient-app/renewPortalConsentAction"] },
  // The portal never settles an invoice, whoever asks: staff record the money in Billing.
  { roles: [], alsoDenied: ["area", "owner"], actions: ["patient-app/payPortalInvoiceAction"] },
  { roles: ["manager", "billing"], actions: [...many("billing", "createInvoice recordServiceReceiptAndInvoice issueServiceInvoice voidInvoice adjustInvoiceAmount createPaymentPlanReminder createPaymentPlan"), ...many("services", "createServiceCatalogItem updateServiceCatalogItem addServiceStep updateServiceStep addServiceMaterial createCompensationPolicy deleteCompensationPolicy")] },
  { roles: ["manager", "frontdesk", "billing"], actions: many("billing", "recordPayment recordServiceReceipt recordPatientReceipt") },
  { roles: ["billing"], actions: ["billing/recordInvoiceRefundAction"] },
  { roles: team, actions: ["learning/updateLearningEnrollmentStatusAction", ...many("community", "createCommunityPost addCommunityComment deleteCommunityPost"), ...many("employee-app", "clockInCurrentStaff clockOutCurrentStaff createCurrentStaffLeaveRequest")] },
  { roles: [], actions: [...many("settings", "createOrganization createClinic updateClinic toggleClinicStatus createChair updateChair toggleChairStatus createChain updateChain toggleChainStatus")] },
  { roles: [], alsoDenied: ["area"], actions: ["journey/deleteJourneyTreatmentServiceAction", "journey-treatment/deleteJourneyTreatmentServiceAction", "services/deleteServiceCatalogItemAction"] },
];
// Signing in, signing out and starting an account are open by design; uploads take a file.
const outside = /^(app|login|demo|reset-password|setup|signup)\/|^patient-files\/uploadPatientFileAction$/;

function many(area, names) { return names.split(" ").map((name) => `${area}/${name}Action`); }

const sample = { clinicId: "hcm-q1", stage: "INITIAL", expectedRevisions: { INITIAL: 0, CURRENT: 0, EXPECTED: 0 } };

/** Send whatever the action asks for, so that the answer is about permission and not about the shape. */
async function probe(cookie, name, body = {}) {
  for (let attempt = 0; attempt < 40; attempt += 1) {
    const result = await action(cookie, name, body);
    if (result.status !== 422) return { status: result.status, body };
    const missing = result.text.match(/missing field `(\w+)`/)?.[1];
    const wrong = result.text.match(/target type: (\w+)[^:]*: invalid type: .*?expected (.*?) at line/);
    if (missing) body[missing] = sample[missing] ?? "probe";
    else if (wrong) body[wrong[1]] = /sequence/.test(wrong[2]) ? [] : /bool/.test(wrong[2]) ? true : /map|struct/.test(wrong[2]) ? {} : 1;
    else throw new Error(`${name} rejected the probe: ${result.text}`);
  }
  throw new Error(`${name} kept asking for more fields.`);
}

await assertHealthy();
const listed = groups.flatMap((group) => group.actions);
const mounted = new Set(mountedActions().filter((name) => !outside.test(name)));
assert.equal(new Set(listed).size, listed.length, "each action is listed once");
assert.deepEqual(listed.filter((name) => !mounted.has(name)), [], "every listed action is mounted");
assert.deepEqual([...mounted].filter((name) => !listed.includes(name)), [], "every mounted action has a permission row");

const roles = [...PROBES, "area", "owner"];
const cookies = Object.fromEntries(await Promise.all(roles.map(async (role) => [role, await login(`${role}@nhavista.vn`)])));
let denied = 0;
for (const { roles: allowed, alsoDenied = [], actions } of groups) {
  const refused = [...PROBES.filter((role) => !allowed.includes(role)), ...alsoDenied];
  for (const name of actions) {
    let body;
    for (const role of refused) {
      const result = await probe(cookies[role], name, body);
      body = result.body;
      assert.equal(result.status, 403, `${role} may not run ${name}`);
      denied += 1;
    }
    const anonymous = await action("", name, body);
    assert.equal(anonymous.status, 401, `${name} needs a session`);
  }
}
console.log(`ok ${listed.length} actions refuse ${denied} role calls and every anonymous call`);

const upload = new FormData();
upload.set("patientId", "probe");
upload.set("file", new Blob(["probe"], { type: "text/plain" }), "probe.txt");
for (const role of ["patient", "billing"]) {
  const result = await action(cookies[role], "patient-files/uploadPatientFileAction", upload);
  assert.equal(result.status, 403, `${role} may not upload patient files`);
}
console.log("ok patient file upload");

const csv = await call("/staff/payroll-policy-export", { cookie: cookies.manager });
assert.equal(csv.status, 200);
assert.match(csv.text, /scope_key/);
const readers = {
  "/billing/export": ["manager", "frontdesk", "billing"],
  "/reports/export": ["manager"],
  "/settings/source-commission-export": ["manager"],
  "/staff/payroll-export": ["manager"],
  "/staff/payroll-policy-export": ["manager"],
  "/api/v1/billing/print/unknown": ["manager", "frontdesk", "billing"],
  "/api/v1/pharmacy/print/unknown": clinical,
  "/api/v1/pharmacy/template-print/unknown": clinical,
};
for (const [path, allowed] of Object.entries(readers)) {
  assert.equal((await call(path)).status, 401, `${path} needs a session`);
  for (const role of PROBES) {
    const { status } = await call(path, { cookie: cookies[role] });
    if (allowed.includes(role)) assert.notEqual(status, 403, `${role} may open ${path}`);
    else assert.equal(status, 403, `${role} may not open ${path}`);
  }
}
console.log("ok exports and prints");
console.log(`ok action permission smoke ${baseUrl}`);
