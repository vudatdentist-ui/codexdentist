import assert from "node:assert/strict";
import { Buffer } from "node:buffer";
import { createHash, randomBytes } from "node:crypto";
import { PrismaPg } from "@prisma/adapter-pg";
import { PrismaClient } from "@prisma/client";
import {
  act,
  action,
  assertHealthy,
  call,
  login,
  mountedActions,
  requireDisposableInstallation,
  smokePassword,
  succeeded,
  tryLogin,
  workspace,
} from "./api-client.mjs";
import { runOperations } from "./integration-operations.mjs";

requireDisposableInstallation();
const prisma = new PrismaClient({
  adapter: new PrismaPg({ connectionString: process.env.DATABASE_URL }),
});
const suffix = `${Date.now().toString(36)}${Math.random().toString(36).slice(2, 7)}`;
const organizationId = "org_nhavista";
const clinicId = "hcm-q1";
const tinyPng = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAFgwJ/l2nn1QAAAABJRU5ErkJggg==",
  "base64",
);
const jobSecret = process.env.JOB_SECRET ?? "";

async function main() {
  await assertHealthy();
  const [owner, patientUser] = await Promise.all([login("owner@nhavista.vn"), login("patient@nhavista.vn")]);
  const portalPatient = await prisma.patient.findFirstOrThrow({
    where: { portalUser: { email: "patient@nhavista.vn" } },
    select: { id: true, clinicId: true },
  });

  const phone = `09${String(Date.now()).slice(-8)}`;
  await act(owner, "patients/createPatientAction", {
    clinicId,
    fullName: `Integration Patient ${suffix}`,
    phone,
    email: `integration-${suffix}@example.test`,
    dateOfBirth: "1990-01-15",
    leadSource: "WALK_IN",
  });
  const { id: patientId } = await prisma.patient.findFirstOrThrow({ where: { email: `integration-${suffix}@example.test` } });
  await assertAudit("patient.created", "Patient", patientId);
  console.log("ok patient created");

  await assertMalformedInputRejected(owner, patientId);
  const appointmentId = await scheduleFlow(owner, patientId);
  console.log("ok appointment created once");
  await clinicalFlow(owner, patientId);
  await journeyFileFlow(owner, patientId);
  await dashboardTaskFlow(owner, patientId);
  await inventoryFlow(owner, patientId);
  await pharmacyFlow(owner, patientId);
  await formsFlow(owner, patientId);
  await billingFlow(owner, patientId);
  await paymentPlanFlow(owner, patientId);
  await communityFlow(owner);
  await staffFlow(owner);
  // A recall is for a patient with nothing booked.
  await act(owner, "schedule/cancelAppointmentAction", { appointmentId, reason: "Integration" });
  assert.equal((await prisma.appointment.findUniqueOrThrow({ where: { id: appointmentId } })).status, "CANCELLED");
  await jobFlow(patientId);
  await patientPortalFlow(patientUser, portalPatient.id, portalPatient.clinicId);

  for (const view of ["journey", "clinical", "treatment", "billing", "pharmacy", "forms", "patient-files"]) {
    const result = await workspace(owner, `${view}?patientId=${patientId}`);
    assert.equal(result.status, 200, `${view} reads the finished record`);
  }
  await runOperations({ prisma, cookie: owner, patientId, suffix, organizationId, clinicId });

  // A statement that the database refuses only shows when it runs, so every action must have run.
  const elsewhere = new Set([
    "patient-app/payPortalInvoiceAction", // always refused: staff record money in Billing
    "demo/startDemoWorkspaceAction", // public demo, off outside demo installations
    "setup/completeFirstRunSetupAction", // only on an empty installation: g7 standalone test
  ]);
  assert.deepEqual(mountedActions().filter((name) => !succeeded.has(name) && !elsewhere.has(name)), [], "every action has succeeded once");
  console.log(`ok all ${succeeded.size} actions ran, records ${suffix}`);
}

async function assertMalformedInputRejected(cookie, patientId) {
  const [appointments, invoices] = await Promise.all([
    prisma.appointment.count({ where: { patientId } }),
    prisma.invoice.count({ where: { patientId } }),
  ]);
  for (const [name, body] of [
    ["schedule/createAppointmentAction", { clinicId, patientId, providerId: "user-dentist", chairId: "hcm-q1-chair-8", date: "2031-02-28", startTime: "17:45", duration: 5, reason: "Too short" }],
    ["schedule/createAppointmentAction", { clinicId, patientId, providerId: "user-dentist", chairId: "hcm-q1-chair-8", date: "2031-02-30", startTime: "17:45", duration: 30, reason: "No such day" }],
    ["billing/createInvoiceAction", { patientId, amount: "not-money", dueDate: "2032-03-20" }],
    ["billing/createInvoiceAction", { patientId, amount: "-1", dueDate: "2032-03-20" }],
    ["billing/createInvoiceAction", { patientId, amount: "10,0012", dueDate: "2032-03-20" }],
  ]) {
    const { status } = await action(cookie, name, body);
    assert.ok(status === 400 || status === 422, `${name} ${JSON.stringify(body)} returned HTTP ${status}`);
  }
  assert.equal(await prisma.appointment.count({ where: { patientId } }), appointments);
  assert.equal(await prisma.invoice.count({ where: { patientId } }), invoices);

  const { phone } = await prisma.patient.findUniqueOrThrow({ where: { id: patientId } });
  const duplicate = await action(cookie, "patients/createPatientAction", { clinicId, fullName: "Duplicate", phone, dateOfBirth: "1990-01-15", leadSource: "WALK_IN" });
  assert.equal(duplicate.status, 409, "a phone number belongs to one patient");
  assert.equal(await prisma.patient.count({ where: { organizationId, phone } }), 1);
  console.log("ok malformed and duplicate input is refused");
}

async function scheduleFlow(cookie, patientId) {
  const slot = await nextOpenScheduleSlot();
  const booking = { clinicId, patientId, providerId: "user-dentist", chairId: "hcm-q1-chair-8", ...slot, duration: 15, reason: `Integration booking ${suffix}` };
  await act(cookie, "schedule/createAppointmentAction", booking);
  const appointment = await prisma.appointment.findFirstOrThrow({ where: { patientId, reason: booking.reason } });
  await assertAudit("appointment.created", "Appointment", appointment.id);
  assert.equal((await action(cookie, "schedule/createAppointmentAction", booking)).status, 409, "a taken chair cannot be booked again");
  assert.equal(await prisma.appointment.count({ where: { patientId } }), 1);
  return appointment.id;
}

async function clinicalFlow(cookie, patientId) {
  const goal = `Integration treatment goal ${suffix}`;
  await act(cookie, "clinical/createClinicalNoteAction", { patientId, subjective: `Integration subjective ${suffix}`, objective: "Objective", assessment: "Assessment", plan: "Plan" });
  const note = await prisma.clinicalNote.findFirstOrThrow({ where: { patientId, subjective: `Integration subjective ${suffix}` } });
  await assertAudit("clinical_note.created", "ClinicalNote", note.id);

  await act(cookie, "journey/updateJourneyStateAction", { patientId, treatmentGoal: goal, treatmentPlan: "Plan", odontogramTeeth: ["R41", "R42"] });
  const state = await prisma.patientJourneyState.findUniqueOrThrow({ where: { patientId } });
  assert.equal(state.treatmentGoal, goal);
  assert.deepEqual(state.odontogramTeeth, ["R41", "R42"]);
  assert.deepEqual(state.odontogramSnapshot?.selectedTargets, ["R41", "R42"]);
  await assertAudit("journey.state_updated", "PatientJourneyState", state.id);

  const title = `Integration treatment ${suffix}`;
  await act(cookie, "journey-treatment/createTreatmentPlanAction", { patientId, title, totalAmount: 1234000, patientDue: 1234000, phases: [{ name: "Phase", sequence: 1, procedures: ["Review chart"], estimatedAmount: 1234000 }] });
  const plan = await prisma.treatmentPlan.findFirstOrThrow({ where: { patientId, title } });
  await assertAudit("treatment_plan.created", "TreatmentPlan", plan.id);
  console.log("ok clinical note, journey state and treatment plan");
}

async function journeyFileFlow(cookie, patientId) {
  const upload = new FormData();
  upload.set("patientId", patientId);
  upload.set("title", "Journey photo");
  upload.set("category", "TIMELINE_COMMENT");
  upload.set("file", new Blob([tinyPng], { type: "image/png" }), `journey-${suffix}.png`);
  await act(cookie, "patient-files/uploadPatientFileAction", upload);
  const file = await prisma.patientFile.findFirstOrThrow({ where: { patientId, title: "Journey photo" } });
  assert.equal(file.category, "TIMELINE_COMMENT");
  assert.equal(file.mimeType, "image/png");
  assert.equal(file.sourceType, "LOCAL_UPLOAD");
  assert.equal(file.storageProvider, "local");
  assert.equal(file.storageKey, file.sourceId);
  assert.equal(Number(file.sizeBytes), tinyPng.byteLength);
  assert.match(file.checksumSha256 ?? "", /^[a-f0-9]{64}$/);
  assert.equal(file.virusScanStatus, "NOT_SCANNED");

  const body = `Integration journey comment ${suffix}`;
  await act(cookie, "journey/createJourneyCommentAction", { patientId, body, patientFileIds: [file.id] });
  const comment = await prisma.journeyComment.findFirstOrThrow({ where: { patientId, body } });
  assert.equal(comment.patientFileId, file.id);
  await assertAudit("journey.comment_created", "JourneyComment", comment.id);

  const opened = await fetch(new URL(`/patient-files/${file.id}`, process.env.TEST_BASE_URL ?? "http://127.0.0.1:3000"), { headers: { cookie } });
  assert.equal(opened.status, 200);
  assert.match(opened.headers.get("content-type") ?? "", /^image\/png/);
  assert.deepEqual(Buffer.from(await opened.arrayBuffer()), tinyPng);
  await assertAudit("patient_file.viewed", "PatientFile", file.id);
  console.log("ok journey comment with a private file");
}

async function dashboardTaskFlow(cookie, patientId) {
  const title = `Integration dashboard task ${suffix}`;
  await act(cookie, "dashboard/createWorkItemAction", { title, patientId, assignedToId: "user-dentist", priority: "high", dueAt: "2032-05-01", detail: "Detail" });
  const task = await prisma.workItem.findFirstOrThrow({ where: { patientId, title } });
  assert.deepEqual([task.status, task.priority, task.sourceKind, task.assignedToId, task.createdById], ["OPEN", "high", "manual", "user-dentist", "user-owner"]);
  await assertAudit("work_item.created", "WorkItem", task.id);
  await act(cookie, "dashboard/completeWorkItemAction", { workItemId: task.id });
  const done = await prisma.workItem.findUniqueOrThrow({ where: { id: task.id } });
  assert.deepEqual([done.status, done.completedById, Boolean(done.completedAt)], ["DONE", "user-owner", true]);
  await assertAudit("work_item.completed", "WorkItem", task.id);
  console.log("ok task created and completed");
}

async function inventoryFlow(cookie, patientId) {
  const fixtures = await createInventoryConsumptionFixtures(patientId);
  const order = () => prisma.purchaseOrder.findUniqueOrThrow({ where: { id: fixtures.purchaseOrderId }, include: { lines: true } });
  const receive = (receiveQuantity) => act(cookie, "inventory/receivePurchaseOrderAction", { purchaseOrderId: fixtures.purchaseOrderId, receiveQuantity, lotNo: fixtures.lotNoA, expiresAt: "2032-01-15" });
  await receive("4");
  let current = await order();
  assert.deepEqual([current.status, Number(current.lines[0].receivedQuantity)], ["PARTIAL", 4]);
  await receive("6");
  current = await order();
  assert.deepEqual([current.status, Number(current.lines[0].receivedQuantity), Boolean(current.receivedAt)], ["RECEIVED", 10, true]);

  const lot = (lotNo) => prisma.inventoryLot.findUniqueOrThrow({ where: { itemId_lotNo: { itemId: fixtures.itemId, lotNo } } });
  const item = () => prisma.inventoryItem.findUniqueOrThrow({ where: { id: fixtures.itemId } });
  const lotA = await lot(fixtures.lotNoA);
  assert.equal(Number(lotA.quantityOnHand), 10);
  assert.equal(Number((await item()).onHandQuantity), 10);
  const bought = await prisma.inventoryMovement.aggregate({ where: { itemId: fixtures.itemId, type: "PURCHASE", referenceId: fixtures.purchaseOrderId, lotId: lotA.id }, _sum: { quantity: true } });
  assert.equal(Number(bought._sum.quantity), 10);
  await assertAudit("inventory.purchase_order_received", "PurchaseOrder", fixtures.purchaseOrderId);

  const lotB = await prisma.inventoryLot.create({ data: { organizationId, clinicId, itemId: fixtures.itemId, lotNo: fixtures.lotNoB, expiresAt: new Date("2033-01-15T00:00:00+07:00"), quantityOnHand: 6 } });
  await prisma.inventoryItem.update({ where: { id: fixtures.itemId }, data: { onHandQuantity: { increment: 6 } } });
  await act(cookie, "journey/recordJourneyServiceProgressAction", { treatmentServiceId: fixtures.treatmentServiceId, toProgressPercent: 50, note: `Integration lot consumption ${suffix}` });

  const service = await prisma.treatmentService.findUniqueOrThrow({ where: { id: fixtures.treatmentServiceId } });
  assert.deepEqual([Number(service.currentProgressPercent), service.status], [50, "IN_PROGRESS"]);
  const event = await prisma.treatmentServiceProgressEvent.findFirstOrThrow({ where: { treatmentServiceId: service.id }, orderBy: { createdAt: "desc" } });
  assert.deepEqual([Number(event.progressDeltaPercent), event.performedById], [50, "user-owner"]);
  const used = await prisma.inventoryMovement.findMany({ where: { itemId: fixtures.itemId, type: "CONSUMPTION", referenceId: event.id } });
  const from = (lotId) => Number(used.find((movement) => movement.lotId === lotId)?.quantity ?? 0);
  assert.deepEqual([from(lotA.id), from(lotB.id)], [10, 2], "the lot that expires first is used first");
  assert.deepEqual([Number((await lot(fixtures.lotNoA)).quantityOnHand), Number((await lot(fixtures.lotNoB)).quantityOnHand), Number((await item()).onHandQuantity)], [0, 4, 4]);
  const warning = await prisma.workItem.findFirst({ where: { sourceKind: "inventory", sourceId: fixtures.itemId, status: "OPEN" } });
  assert.equal(warning?.priority, "medium", "low stock opens a task");
  console.log("ok stock received in parts and used by expiry");
}

async function createInventoryConsumptionFixtures(patientId) {
  const supplier = await prisma.inventorySupplier.upsert({
    where: {
      organizationId_code: {
        organizationId: "org_nhavista",
        code: `ITSUP-${suffix.toUpperCase()}`,
      },
    },
    update: {
      name: `Integration Supplier ${suffix}`,
      active: true,
    },
    create: {
      organizationId: "org_nhavista",
      code: `ITSUP-${suffix.toUpperCase()}`,
      name: `Integration Supplier ${suffix}`,
      active: true,
    },
    select: { id: true },
  });
  const item = await prisma.inventoryItem.create({
    data: {
      organizationId: "org_nhavista",
      clinicId: "hcm-q1",
      supplierId: supplier.id,
      code: `ITMAT-${suffix.toUpperCase()}`,
      name: `Integration material ${suffix}`,
      category: "Integration",
      unit: "unit",
      minimumStock: 5,
      onHandQuantity: 0,
      averageUnitCost: 1000,
      lotTracked: true,
      active: true,
    },
    select: { id: true, code: true, name: true, unit: true },
  });
  const poNo = `IT-PO-${suffix.toUpperCase()}`;
  const purchaseOrder = await prisma.purchaseOrder.create({
    data: {
      organizationId: "org_nhavista",
      clinicId: "hcm-q1",
      supplierId: supplier.id,
      poNo,
      status: "ORDERED",
      orderedAt: new Date(),
      expectedAt: new Date("2032-01-10T00:00:00+07:00"),
      totalAmount: 10000,
      lines: {
        create: {
          itemId: item.id,
          quantity: 10,
          unitCost: 1000,
          receivedQuantity: 0,
        },
      },
    },
    select: { id: true },
  });
  const category = await prisma.serviceCategory.upsert({
    where: {
      organizationId_code: {
        organizationId: "org_nhavista",
        code: "integration",
      },
    },
    update: {
      name: "Integration",
      nameEn: "Integration",
      active: true,
    },
    create: {
      organizationId: "org_nhavista",
      code: "integration",
      name: "Integration",
      nameEn: "Integration",
      sortOrder: 999,
      active: true,
    },
    select: { id: true },
  });
  const catalogItem = await prisma.serviceCatalogItem.create({
    data: {
      organizationId: "org_nhavista",
      categoryId: category.id,
      code: `ITC${suffix.slice(-8).toUpperCase()}`,
      name: `Integration material service ${suffix}`,
      nameEn: `Integration material service ${suffix}`,
      status: "ACTIVE",
      defaultPrice: 2400000,
      defaultDurationMinutes: 45,
      targetMode: "TOOTH",
      materials: {
        create: {
          organizationId: "org_nhavista",
          inventoryItemId: item.id,
          itemCode: item.code,
          name: item.name,
          quantity: 24,
          unit: item.unit,
          required: true,
        },
      },
    },
    select: { id: true, code: true, name: true },
  });
  const treatmentService = await prisma.treatmentService.create({
    data: {
      organizationId: "org_nhavista",
      clinicId: "hcm-q1",
      patientId,
      serviceCatalogItemId: catalogItem.id,
      createdById: "user-owner",
      serviceCode: `PTINT-${suffix.toUpperCase()}`,
      serviceName: catalogItem.name,
      targetSummary: "Integration material consumption",
      teeth: ["R31"],
      status: "PLANNED",
      finalPrice: 2400000,
      currentProgressPercent: 0,
    },
    select: { id: true },
  });

  return {
    itemId: item.id,
    lotNoA: `IT-LOT-A-${suffix.toUpperCase()}`,
    lotNoB: `IT-LOT-B-${suffix.toUpperCase()}`,
    poNo,
    purchaseOrderId: purchaseOrder.id,
    treatmentServiceId: treatmentService.id,
  };
}

async function pharmacyFlow(cookie, patientId) {
  const diagnosis = `Integration Rx ${suffix}`;
  await act(cookie, "pharmacy/createPrescriptionAction", { patientId, diagnosis, items: [{ drugName: "Integration test medicine", sig: "Use as directed", quantity: "1 pack" }] });
  const read = () => prisma.prescription.findFirstOrThrow({ where: { patientId, diagnosis } });
  const draft = await read();
  assert.equal(draft.status, "DRAFT");
  await assertAudit("prescription.created", "Prescription", draft.id);
  await act(cookie, "pharmacy/signPrescriptionAction", { prescriptionId: draft.id });
  const signed = await read();
  assert.deepEqual([signed.status, Boolean(signed.signedAt)], ["SIGNED", true]);
  await assertAudit("prescription.signed", "Prescription", draft.id);
  console.log("ok prescription created and signed");
}

async function formsFlow(cookie, patientId) {
  const template = await prisma.formTemplate.create({ data: { organizationId, type: "INTAKE", code: `IT-${suffix}`, name: "Integration form", version: "1", body: "Body", schema: {} } });
  await act(cookie, "forms/assignPatientFormAction", { patientId, templateId: template.id, expiresAt: "2032-03-20" });
  const read = () => prisma.patientForm.findFirstOrThrow({ where: { patientId, templateId: template.id } });
  const sent = await read();
  assert.equal(sent.status, "SENT");
  await assertAudit("patient_form.sent", "PatientForm", sent.id);
  await act(cookie, "forms/completePatientFormAction", { patientFormId: sent.id, responses: { notes: `Response ${suffix}` } });
  const completed = await read();
  assert.deepEqual([completed.status, Boolean(completed.completedAt)], ["COMPLETED", true]);
  await assertAudit("patient_form.completed", "PatientForm", sent.id);
  console.log("ok form sent and completed");
}

async function billingFlow(cookie, patientId) {
  await act(cookie, "billing/createInvoiceAction", { patientId, amount: "2345000", dueDate: "2032-03-15" });
  const read = () => prisma.invoice.findFirstOrThrow({ where: { patientId, amount: 2345000 } });
  const invoice = await read();
  await assertAudit("invoice.created", "Invoice", invoice.id);
  await act(cookie, "billing/recordPaymentAction", { invoiceNo: invoice.invoiceNo, amount: "500000", method: "cash" });
  const paid = await read();
  assert.deepEqual([Number(paid.paidAmount), paid.status], [500000, "PARTIAL"]);
  const receipt = await prisma.receipt.findFirstOrThrow({ where: { patientId }, include: { allocations: true } });
  await assertAudit("invoice.receipt_recorded", "Receipt", receipt.id);
  assert.deepEqual([Number(receipt.amount), Number(receipt.allocatedAmount), receipt.allocations.length], [500000, 500000, 1]);
  console.log("ok invoice and payment");
}

async function paymentPlanFlow(cookie, patientId) {
  const note = `Integration payment plan ${suffix}`;
  await act(cookie, "billing/createPaymentPlanAction", { patientId, amount: "1200001", firstDueAt: "2032-06-01", installmentCount: 3, intervalDays: 15, note });
  const plan = await prisma.paymentPlan.findFirstOrThrow({ where: { patientId, note }, include: { installments: { orderBy: { sequence: "asc" } } } });
  assert.deepEqual([plan.status, Number(plan.totalAmount)], ["ACTIVE", 1200001]);
  assert.deepEqual(plan.installments.map((row) => [row.sequence, Number(row.amount), row.dueAt.toISOString().slice(0, 10)]), [
    [1, 400000, "2032-06-01"],
    [2, 400000, "2032-06-16"],
    [3, 400001, "2032-07-01"],
  ]);
  const reminders = await prisma.notification.count({ where: { organizationId, patientId, templateKey: "PAYMENT_REMINDER", id: { in: plan.installments.map((row) => row.notificationId ?? "") } } });
  assert.equal(reminders, 3, "each installment has its reminder");
  await assertAudit("billing.payment_plan_created", "PaymentPlan", plan.id);
  console.log("ok payment plan");
}

async function communityFlow(cookie) {
  const title = `Integration post ${suffix}`;
  await act(cookie, "community/createCommunityPostAction", { type: "SHIFT_HANDOFF", clinicId, title, body: "Body", tags: "integration, handoff" });
  const post = await prisma.communityPost.findFirstOrThrow({ where: { title } });
  await assertAudit("community_post.created", "CommunityPost", post.id);
  await act(cookie, "community/addCommunityCommentAction", { postId: post.id, body: `Integration reply ${suffix}` });
  const comment = await prisma.postComment.findFirstOrThrow({ where: { postId: post.id } });
  await assertAudit("community_comment.created", "PostComment", comment.id);
  console.log("ok community post and reply");
}

async function staffFlow(cookie) {
  const email = `staff-${suffix}@example.test`;
  const created = await act(cookie, "settings/createStaffAction", { fullName: `Integration Staff ${suffix}`, email, clinicId, assignmentRoles: ["FRONT_DESK"] });
  assert.doesNotMatch(JSON.stringify(created), /token/i, "the setup token never reaches the screen");
  const read = () => prisma.user.findUniqueOrThrow({ where: { email } });
  const staff = await read();
  assert.deepEqual([staff.role, staff.active, staff.mustChangePassword], ["FRONT_DESK", true, true]);
  await assertAudit("staff.created", "User", staff.id);
  assert.ok(await prisma.passwordResetToken.findFirst({ where: { userId: staff.id, usedAt: null, expiresAt: { gt: new Date() } } }));
  const setup = await prisma.notification.findFirst({ where: { userId: staff.id, templateKey: "STAFF_PASSWORD_SETUP" } });
  assert.doesNotMatch(setup?.body ?? "", /token=/, "the setup token is not stored in the notification");

  const setupToken = randomBytes(32).toString("base64url");
  await prisma.passwordResetToken.create({ data: { organizationId, userId: staff.id, tokenHash: createHash("sha256").update(setupToken).digest("hex"), purpose: "INTEGRATION_TEST", expiresAt: new Date(Date.now() + 3_600_000) } });
  const password = `IntegrationPass-${suffix}`;
  await act("", "reset-password/resetPasswordAction", { token: setupToken, password, confirmPassword: password });
  const activated = await read();
  assert.deepEqual([activated.mustChangePassword, Boolean(activated.passwordChangedAt)], [false, true]);
  await assertAudit("staff.password_set", "User", staff.id);
  const session = await login(email, password);

  await act(cookie, "settings/updateStaffRoleAction", { userId: staff.id, assignmentClinicId: clinicId, assignmentRoles: ["BILLING"] });
  assert.equal((await read()).role, "BILLING");
  await assertAudit("staff.role_updated", "User", staff.id);
  await act(cookie, "settings/toggleStaffStatusAction", { userId: staff.id, active: "false" });
  assert.equal((await read()).active, false);
  await assertAudit("staff.deactivated", "User", staff.id);
  assert.equal((await workspace(session, "patients")).status, 401, "deactivation ends open sessions");
  assert.equal((await tryLogin(email, password)).cookie, "", "a deactivated person cannot sign in");
  assert.ok((await tryLogin("owner@nhavista.vn", smokePassword)).cookie);
  console.log("ok staff setup, role and status");
}

async function jobFlow(patientId) {
  const run = (name, body) => call(`/api/v1/jobs/${name}`, { method: "POST", body, headers: { "x-job-secret": jobSecret } });
  const notification = await prisma.notification.create({ data: { organizationId, clinicId, patientId, channel: "IN_APP", status: "SCHEDULED", templateKey: "INTEGRATION_JOB", recipient: "nobody@example.test", subject: suffix, body: "Body", scheduledAt: new Date(Date.now() - 60_000) } });
  const sent = await run("notifications", { limit: 500 });
  assert.equal(sent.status, 200, sent.text);
  const processed = await prisma.notification.findUniqueOrThrow({ where: { id: notification.id } });
  assert.deepEqual([processed.status, Boolean(processed.sentAt), processed.failedReason], ["SENT", true, null]);
  await assertAudit("notification.batch_processed", "Notification", organizationId);

  await prisma.treatmentService.create({ data: { organizationId, clinicId, patientId, createdById: "user-owner", serviceCode: `ITRECALL-${suffix}`, serviceName: "Recall service", targetSummary: "R11", teeth: ["R11"], status: "PLANNED", finalPrice: 1000000, currentProgressPercent: 0 } });
  const recalls = await run("recalls", { organizationId, clinicIds: [clinicId] });
  assert.equal(recalls.status, 200, recalls.text);
  const activity = await prisma.crmActivity.findFirst({ where: { patientId, type: "FOLLOW_UP", completedAt: null } });
  assert.match(activity?.subject ?? "", /^Recall:/);
  await assertAudit("crm.recall_tasks_generated", "CrmActivity", organizationId);
  console.log("ok notification and recall jobs");
}

async function patientPortalFlow(cookie, patientId, portalClinicId) {
  const fixtures = await createPortalFixtures(patientId, portalClinicId);
  await act(cookie, "patient-app/confirmPortalAppointmentAction", { appointmentId: fixtures.appointmentId });
  assert.equal((await prisma.appointment.findUniqueOrThrow({ where: { id: fixtures.appointmentId } })).status, "CONFIRMED");
  await assertAudit("patient_portal.appointment_confirmed", "Appointment", fixtures.appointmentId);

  assert.equal((await action(cookie, "patient-app/payPortalInvoiceAction", { invoiceNo: fixtures.invoiceNo })).status, 403);
  const invoice = await prisma.invoice.findUniqueOrThrow({ where: { organizationId_invoiceNo: { organizationId, invoiceNo: fixtures.invoiceNo } } });
  assert.deepEqual([invoice.status, Number(invoice.paidAmount)], ["OPEN", 0], "a patient cannot settle an invoice from the portal");

  await act(cookie, "patient-app/acceptPortalTreatmentAction", { planId: fixtures.planId });
  assert.equal((await prisma.treatmentPlan.findUniqueOrThrow({ where: { id: fixtures.planId } })).status, "ACCEPTED");
  await assertAudit("patient_portal.treatment_accepted", "TreatmentPlan", fixtures.planId);

  const before = await prisma.patientConsent.count({ where: { patientId } });
  await act(cookie, "patient-app/renewPortalConsentAction", { patientId });
  assert.equal(await prisma.patientConsent.count({ where: { patientId } }), before + 1);

  // Another person's appointment, plan and consent stay out of reach.
  const stranger = await prisma.appointment.findFirstOrThrow({ where: { patientId: { not: patientId }, clinicId: portalClinicId } });
  assert.ok((await action(cookie, "patient-app/confirmPortalAppointmentAction", { appointmentId: stranger.id })).status >= 403);
  assert.ok((await action(cookie, "patient-app/renewPortalConsentAction", { patientId: stranger.patientId })).status >= 403);
  assert.equal((await prisma.appointment.findUniqueOrThrow({ where: { id: stranger.id } })).updatedAt.getTime(), stranger.updatedAt.getTime());
  console.log("ok patient portal");
}

async function nextOpenScheduleSlot() {
  const seed = Number.parseInt(suffix.slice(0, 6), 36);

  for (let attempt = 0; attempt < 96; attempt += 1) {
    const offset = seed + attempt;
    const day = String(1 + (offset % 27)).padStart(2, "0");
    const hour = 15 + (Math.floor(offset / 27) % 4);
    const minute = ["00", "15", "30", "45"][offset % 4];
    const date = `2032-02-${day}`;
    const startTime = `${String(hour).padStart(2, "0")}:${minute}`;
    const startsAt = new Date(`${date}T${startTime}:00+07:00`);
    const endsAt = new Date(startsAt.getTime() + 15 * 60000);
    const conflict = await prisma.appointment.findFirst({
      where: {
        clinicId: "hcm-q1",
        status: {
          notIn: ["CANCELLED", "NO_SHOW"],
        },
        startsAt: {
          lt: endsAt,
        },
        endsAt: {
          gt: startsAt,
        },
        OR: [
          {
            chairId: "hcm-q1-chair-8",
          },
          {
            providerId: "user-dentist",
          },
        ],
      },
      select: {
        id: true,
      },
    });

    if (!conflict) {
      return { date, startTime };
    }
  }

  throw new Error("No open integration schedule slot found.");
}

async function createPortalFixtures(patientId, clinicId) {
  const appointmentId = `it-portal-appt-${suffix}`;
  const invoiceNo = `ITP-${suffix}`;
  const planId = `it-portal-plan-${suffix}`;
  const startsAt = new Date("2027-04-10T09:00:00+07:00");

  await prisma.appointment.create({
    data: {
      id: appointmentId,
      clinicId,
      patientId,
      providerId: "user-dentist",
      chairId: "hcm-q1-chair-6",
      status: "REQUESTED",
      startsAt,
      endsAt: new Date(startsAt.getTime() + 30 * 60000),
      reason: `Portal confirm ${suffix}`,
      source: "patient_portal",
    },
  });

  await prisma.invoice.create({
    data: {
      organizationId: "org_nhavista",
      clinicId,
      patientId,
      invoiceNo,
      status: "OPEN",
      amount: 321000,
      paidAmount: 0,
      dueDate: new Date("2027-04-20T23:59:00+07:00"),
    },
  });

  await prisma.treatmentPlan.create({
    data: {
      id: planId,
      patientId,
      title: `Portal plan ${suffix}`,
      status: "PRESENTED",
      totalAmount: 654000,
      patientDue: 654000,
      phases: {
        create: {
          id: `it-portal-phase-${suffix}`,
          name: "Portal phase",
          sequence: 1,
          procedures: ["Portal approval"],
          estimatedAmount: 654000,
        },
      },
    },
  });

  return { appointmentId, invoiceNo, planId };
}

async function assertAudit(name, entityType, entityId) {
  const entry = await prisma.auditLog.findFirst({ where: { action: name, entityType, entityId } });
  assert.ok(entry, `Missing audit log ${name} for ${entityType} ${entityId}`);
}

main().finally(() => prisma.$disconnect());
