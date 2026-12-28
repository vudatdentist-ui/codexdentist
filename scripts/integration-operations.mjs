import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { act, action, call, login } from "./api-client.mjs";

/** Run every remaining write of the clinic's back office for real, against the records of one test run. */
export async function runOperations({ prisma, cookie, patientId, suffix, organizationId, clinicId }) {
  const tag = suffix.toUpperCase();
  const run = (name, body) => act(cookie, name, body);
  const latest = (model, where = {}) => prisma[model].findFirstOrThrow({ where, orderBy: { createdAt: "desc" } });

  // Patients
  const patient = await prisma.patient.findUniqueOrThrow({ where: { id: patientId } });
  await run("patients/updatePatientAction", { patientId, clinicId, fullName: `${patient.fullName} updated`, phone: patient.phone, dateOfBirth: "1990-01-16" });
  await run("patients/updatePatientConsentAction", { patientId, status: "GRANTED" });
  await run("patients/updatePatientLeadSourceAction", { patientId, leadSource: "OTHER", reason: "Integration" });
  const changed = await prisma.patient.findUniqueOrThrow({ where: { id: patientId } });
  assert.deepEqual([changed.fullName, changed.leadSource], [`${patient.fullName} updated`, "OTHER"]);
  console.log("ok patient changes");

  // Schedule. Each run books a day of its own, so that a second run finds the dentist free.
  const day = (offset) => new Date(Date.UTC(2035, 0, 1 + 2 * (Math.floor(Date.now() / 1000) % 9000) + offset)).toISOString().slice(0, 10);
  const [bookedDay, movedDay] = [day(0), day(1)];
  const chair = await prisma.chair.create({ data: { clinicId, name: `Integration ${suffix}` } });
  await run("schedule/createAppointmentAction", { clinicId, patientId, providerId: "user-dentist", chairId: chair.id, date: bookedDay, startTime: "09:00", duration: 30, reason: `Reschedule ${suffix}` });
  let visit = await latest("appointment", { patientId, reason: `Reschedule ${suffix}` });
  await run("schedule/rescheduleAppointmentAction", { appointmentId: visit.id, expectedStartsAt: visit.startsAt.toISOString(), expectedEndsAt: visit.endsAt.toISOString(), date: movedDay, startTime: "10:00", duration: 45 });
  await run("schedule/updateAppointmentStatusAction", { appointmentId: visit.id, status: "ARRIVED" });
  visit = await prisma.appointment.findUniqueOrThrow({ where: { id: visit.id } });
  assert.deepEqual([visit.startsAt.toISOString(), visit.status], [`${movedDay}T03:00:00.000Z`, "ARRIVED"]);
  await run("schedule/updateChairOperationalStatusAction", { chairId: chair.id, operationalStatus: "BUSY" });
  await run("schedule/updateProviderOperationalStatusAction", { providerId: "user-dentist", operationalStatus: "READY" });
  console.log("ok schedule changes");

  // Clinical record
  await run("clinical/createClinicalNoteAction", { patientId, subjective: `Lock ${suffix}`, assessment: "Assessment", plan: "Plan" });
  const note = await latest("clinicalNote", { patientId, subjective: `Lock ${suffix}` });
  await run("clinical/lockClinicalNoteAction", { noteId: note.id });
  await run("clinical/amendClinicalNoteAction", { noteId: note.id, reason: "Correction", subjective: `Amended ${suffix}` });
  assert.equal((await prisma.clinicalNote.findUniqueOrThrow({ where: { id: note.id } })).subjective, `Lock ${suffix}`, "a locked note is never rewritten");
  await run("journey-odontogram/savePatientOdontogramAction", { patientId, stage: "INITIAL", expectedRevision: 0, data: { version: 2, entries: [], generalAssessment: { both: {}, upper: {}, lower: {}, notes: { both: "", upper: "", lower: "" } } } });
  const chart = await prisma.patientOdontogram.findUniqueOrThrow({ where: { patientId } });
  await run("journey-odontogram/resetPatientOdontogramStagesAction", { patientId, expectedRevisions: { INITIAL: chart.initialRevision, CURRENT: chart.currentRevision, EXPECTED: chart.expectedRevision } });
  assert.ok(await prisma.patientOdontogramRevision.count({ where: { patientId } }) > 0, "chart history is kept");

  await run("journey-treatment/createTreatmentPlanAction", { patientId, title: `Accept ${suffix}`, status: "PRESENTED", totalAmount: 1000, patientDue: 1000, phases: [{ name: "Phase", sequence: 1, procedures: [], estimatedAmount: 1000 }] });
  const plan = await latest("treatmentPlan", { patientId, title: `Accept ${suffix}` });
  await run("journey-treatment/acceptTreatmentPlanAction", { planId: plan.id });
  assert.equal((await prisma.treatmentPlan.findUniqueOrThrow({ where: { id: plan.id } })).status, "ACCEPTED");
  console.log("ok clinical record");

  // Service catalogue
  const category = await prisma.serviceCategory.upsert({ where: { organizationId_code: { organizationId, code: "integration" } }, update: {}, create: { organizationId, code: "integration", name: "Integration" } });
  await run("services/createCompensationPolicyAction", { code: `CP-${tag}`, name: "Policy", doctorPoolPercent: 30, assistantPoolPercent: 5 });
  const policy = await latest("serviceCompensationRule", { organizationId, code: `CP-${tag}` });
  await run("services/createServiceCatalogItemAction", { code: `SV-${tag}`, name: "Service", categoryId: category.id, defaultPrice: 2000000, targetMode: "TOOTH" });
  const service = await latest("serviceCatalogItem", { organizationId, code: `SV-${tag}` });
  await run("services/updateServiceCatalogItemAction", { serviceId: service.id, name: "Service updated", defaultPrice: 2100000, status: "ACTIVE" });
  await run("services/addServiceStepAction", { serviceId: service.id, name: "Step", defaultProgress: 50 });
  const step = await prisma.serviceStep.findFirstOrThrow({ where: { serviceId: service.id } });
  await run("services/updateServiceStepAction", { stepId: step.id, name: "Step updated", defaultProgress: 60 });
  await run("services/addServiceMaterialAction", { serviceId: service.id, name: "Material", quantity: 1, unit: "unit", itemCode: `M-${tag}` });
  await run("services/createServiceCatalogItemAction", { code: `SX-${tag}`, name: "Removed", categoryId: category.id, defaultPrice: 1 });
  await run("services/deleteServiceCatalogItemAction", { serviceId: (await latest("serviceCatalogItem", { organizationId, code: `SX-${tag}` })).id });
  await run("services/deleteCompensationPolicyAction", { policyId: policy.id });
  console.log("ok service catalogue");

  // Treatment services, money in and out
  for (const area of ["journey", "journey-treatment"]) {
    const create = async () => {
      await run(`${area}/createJourneyTreatmentServicesAction`, { patientId, serviceCatalogItemId: service.id, targets: ["R11"] });
      return latest("treatmentService", { patientId, serviceCatalogItemId: service.id });
    };
    const kept = await create();
    await run(`${area}/updateJourneyTreatmentServiceDiscountAction`, { treatmentServiceId: kept.id, discount: 100000 });
    assert.equal(Number((await prisma.treatmentService.findUniqueOrThrow({ where: { id: kept.id } })).finalPrice), 2000000);
    await run(`${area}/recordJourneyServiceProgressAction`, { treatmentServiceId: kept.id, performedById: "user-dentist", toProgressPercent: 50 });
    await run("billing/recordServiceReceiptAction", { treatmentServiceId: kept.id, amount: 400000, method: "cash" });
    await run("billing/issueServiceInvoiceAction", { treatmentServiceId: kept.id });
    await run("billing/recordServiceReceiptAndInvoiceAction", { treatmentServiceId: kept.id, amount: 300000, method: "cash" });
    const paid = await prisma.receiptAllocation.aggregate({ where: { treatmentServiceId: kept.id }, _sum: { amount: true } });
    assert.equal(Number(paid._sum.amount), 700000);
    const removed = await create();
    await run(`${area}/deleteJourneyTreatmentServiceAction`, { treatmentServiceId: removed.id });
  }
  await run("billing/recordPatientReceiptAction", { patientId, amount: 250000, method: "cash" });
  assert.equal(Number((await prisma.patientCreditBalance.findUniqueOrThrow({ where: { patientId } })).amount), 250000);
  const invoice = async (amount) => {
    await run("billing/createInvoiceAction", { patientId, amount, dueDate: "2033-01-01" });
    return latest("invoice", { patientId, amount });
  };
  const adjusted = await invoice(111000);
  await run("billing/adjustInvoiceAmountAction", { invoiceNo: adjusted.invoiceNo, amount: 112000, reason: "Integration" });
  await run("billing/voidInvoiceAction", { invoiceNo: adjusted.invoiceNo, reason: "Integration" });
  const final = await prisma.invoice.findUniqueOrThrow({ where: { id: adjusted.id } });
  assert.deepEqual([Number(final.amount), final.status], [112000, "VOID"]);
  const refunded = await invoice(222000);
  await run("billing/recordPaymentAction", { invoiceNo: refunded.invoiceNo, amount: 222000, method: "cash" });
  await run("billing/recordInvoiceRefundAction", { invoiceNo: refunded.invoiceNo, amount: 22000, method: "cash", idempotencyKey: randomUUID() });
  assert.equal(Number((await prisma.invoice.findUniqueOrThrow({ where: { id: refunded.id } })).paidAmount), 200000);
  await run("billing/createPaymentPlanReminderAction", { patientId, amount: 50000, scheduledAt: "2033-01-01" });
  console.log("ok services, receipts, invoices and refund");

  // Accounting
  const accountCategory = await prisma.accountingCategory.create({ data: { organizationId, code: `AC-${tag}`, name: "Integration", kind: "EXPENSE" } });
  await run("accounting/createAccountingEntryAction", { clinicId, categoryId: accountCategory.id, kind: "EXPENSE", amount: 1000, occurredAt: "2026-01-02", description: `Entry ${suffix}` });
  await run("accounting/voidAccountingEntryAction", { entryId: (await latest("accountingEntry", { organizationId, description: `Entry ${suffix}` })).id, reason: "Integration" });
  await run("accounting/updateAccountingBudgetTargetAction", { categoryId: accountCategory.id, periodMonth: "2026-01", targetPercent: 10, warningPercent: 8 });
  console.log("ok accounting");

  // Stock and pharmacy
  await run("inventory/createInventorySupplierAction", { name: `Supplier ${suffix}` });
  await run("inventory/createInventoryItemGroupAction", { name: `Group ${suffix}` });
  await run("inventory/createInventoryTagAction", { name: `Tag ${suffix}` });
  const supplier = await latest("inventorySupplier", { organizationId, name: `Supplier ${suffix}` });
  const group = await latest("inventoryItemGroup", { organizationId, name: `Group ${suffix}` });
  const label = await latest("inventoryTag", { organizationId, name: `Tag ${suffix}` });
  await run("inventory/createInventoryItemAction", { name: `Item ${suffix}`, unit: "unit", clinicId, supplierId: supplier.id, groupId: group.id, tagIds: [label.id], onHandQuantity: 5, averageUnitCost: 1000 });
  const item = await latest("inventoryItem", { organizationId, name: `Item ${suffix}` });
  await run("inventory/updateInventoryItemAction", { itemId: item.id, name: `Item ${suffix}`, unit: "box", clinicId, supplierId: supplier.id, groupId: group.id, tagIds: [label.id], minimumStock: 2 });
  await run("inventory/recordInventoryMovementAction", { itemId: item.id, type: "ADJUSTMENT", quantity: 3, note: "Integration" });
  assert.equal(await prisma.inventoryMovement.count({ where: { itemId: item.id, type: "ADJUSTMENT" } }), 1);
  await run("inventory/createPurchaseOrderAction", { supplierId: supplier.id, itemId: item.id, quantity: 2, unitCost: 1000, clinicId });
  await run("inventory/deactivateInventoryItemGroupAction", { groupId: group.id });
  await run("inventory/deactivateInventoryTagAction", { tagId: label.id });
  await run("inventory/deactivateInventorySupplierAction", { supplierId: supplier.id });
  const asset = await prisma.equipmentAsset.create({ data: { organizationId, clinicId, code: `EQ-${tag}`, name: "Asset", category: "Integration" } });
  await run("inventory/updateEquipmentAssetAction", { assetId: asset.id, name: "Asset updated", status: "ACTIVE", clinicId });
  await run("pharmacy/createMedicationAction", { code: `MD-${tag}`, genericName: "Medicine" });
  const medication = await latest("medicationCatalogItem", { organizationId, code: `MD-${tag}` });
  const items = [{ medicationId: medication.id, sig: "Use as directed", quantity: "1" }];
  await run("pharmacy/createPrescriptionTemplateAction", { code: `PT-${tag}`, name: "Template", items });
  const prescribe = async (diagnosis) => {
    await run("pharmacy/createPrescriptionAction", { patientId, diagnosis, items });
    return (await latest("prescription", { patientId, diagnosis })).id;
  };
  const dispensed = await prescribe(`Dispense ${suffix}`);
  for (const name of ["signPrescription", "markPrescriptionPrinted", "dispensePrescription"]) await run(`pharmacy/${name}Action`, { prescriptionId: dispensed });
  assert.equal((await prisma.prescription.findUniqueOrThrow({ where: { id: dispensed } })).status, "DISPENSED");
  await run("pharmacy/cancelPrescriptionAction", { prescriptionId: await prescribe(`Cancel ${suffix}`), reason: "Integration" });
  console.log("ok stock and pharmacy");

  // Forms and files
  await run("forms/createFormTemplateAction", { type: "INTAKE", code: `FT-${tag}`, name: "Template", body: "Body" });
  const template = await latest("formTemplate", { organizationId, code: `FT-${tag}` });
  await run("forms/assignPatientFormAction", { patientId, templateId: template.id });
  await run("forms/voidPatientFormAction", { patientFormId: (await latest("patientForm", { patientId, templateId: template.id })).id, voidReason: "Integration" });
  await run("patient-files/createPatientFileAction", { patientId, title: `Link ${suffix}`, url: "https://example.test/file.pdf" });
  const file = await latest("patientFile", { patientId, title: `Link ${suffix}` });
  await run("patient-files/updatePatientFileGovernanceAction", { fileId: file.id, virusScanStatus: "CLEAN" });
  await run("patient-files/deletePatientFileAction", { fileId: file.id, reason: "Integration" });
  console.log("ok forms and files");

  // Learning, community, notifications
  await run("learning/createLearningContentAction", { type: "COURSE", title: `Course ${suffix}`, body: "Body", published: true });
  const content = await latest("learningContent", { organizationId, title: `Course ${suffix}` });
  await run("learning/assignLearningContentAction", { contentId: content.id, userId: "user-dentist" });
  const enrollment = await prisma.learningEnrollment.findFirstOrThrow({ where: { contentId: content.id, userId: "user-dentist" } });
  await run("learning/updateLearningEnrollmentStatusAction", { enrollmentId: enrollment.id, status: "COMPLETED", score: 90 });
  assert.equal((await prisma.learningEnrollment.findUniqueOrThrow({ where: { id: enrollment.id } })).status, "COMPLETED");
  await run("community/deleteCommunityPostAction", { postId: (await latest("communityPost", { organizationId })).id });
  await run("notifications/createInAppNotificationAction", { subject: `Notice ${suffix}`, body: "Body", targetUserIds: ["user-dentist"] });
  const failed = await prisma.notification.create({ data: { organizationId, clinicId, channel: "IN_APP", status: "FAILED", templateKey: "INTEGRATION", recipient: "nobody@example.test", subject: "Retry", body: "Body", failedReason: "Test" } });
  await run("dashboard/retryFailedNotificationAction", { notificationId: failed.id });
  console.log("ok learning, community and notifications");

  // People, time and pay
  const member = await prisma.user.findUniqueOrThrow({ where: { email: `staff-${suffix}@example.test` } });
  await run("settings/toggleStaffStatusAction", { userId: member.id, active: true });
  const profile = await prisma.staffProfile.findUniqueOrThrow({ where: { userId: member.id } });
  await run("staff/createStaffShiftAction", { staffProfileId: profile.id, clinicId, date: bookedDay, startTime: "08:00", endTime: "12:00" });
  await run("staff/clockInStaffAction", { staffProfileId: profile.id, clinicId });
  const attendance = await latest("attendanceLog", { staffProfileId: profile.id });
  await run("staff/clockOutStaffAction", { attendanceLogId: attendance.id });
  await run("staff/adjustAttendanceLogAction", { attendanceLogId: attendance.id, clockInDate: "2026-01-05", clockInTime: "08:00", clockOutDate: "2026-01-05", clockOutTime: "17:00", note: "Integration" });
  await run("staff/createLeaveRequestAction", { staffProfileId: profile.id, startsAt: "2033-02-10", endsAt: "2033-02-11", leaveType: "ANNUAL" });
  await run("staff/updateLeaveRequestStatusAction", { leaveRequestId: (await latest("leaveRequest", { staffProfileId: profile.id })).id, status: "APPROVED" });
  const self = await login(member.email, `IntegrationPass-${suffix}`);
  await act(self, "employee-app/clockInCurrentStaffAction", {});
  await act(self, "employee-app/clockOutCurrentStaffAction", {});
  await act(self, "employee-app/createCurrentStaffLeaveRequestAction", { startsAt: "2033-02-20", endsAt: "2033-02-20", leaveType: "SICK" });
  await run("staff/updatePayrollPolicyAction", { clinicId, standardWorkdays: 26, taxPercent: 0, insurancePercent: 0 });
  const policies = await call("/staff/payroll-policy-export", { cookie });
  await run("staff/importPayrollPoliciesAction", { csvText: policies.text });
  await prisma.staffProfile.update({ where: { id: profile.id }, data: { baseSalary: 10000000 } });
  const payroll = async (periodStart, periodEnd) => {
    await run("staff/createPayrollRunFromAccrualsAction", { periodStart, periodEnd, clinicId, includeBaseSalary: true });
    return latest("payrollRun", { organizationId, clinicId });
  };
  const month = 1 + (Date.now() % 9);
  const year = 2040 + (Math.floor(Date.now() / 10) % 50);
  const paidRun = await payroll(`${year}-0${month}-01`, `${year}-0${month}-28`);
  await run("staff/approvePayrollRunAction", { payrollRunId: paidRun.id });
  await run("staff/markPayrollRunPaidAction", { payrollRunId: paidRun.id });
  assert.equal((await prisma.payrollRun.findUniqueOrThrow({ where: { id: paidRun.id } })).status, "PAID");
  await run("staff/voidPayrollRunAction", { payrollRunId: (await payroll(`${year}-11-01`, `${year}-11-28`)).id });
  console.log("ok people, time and pay");

  // Settings
  const sales = { source: "OTHER", name: `Policy ${suffix}`, ratePercent: 5 };
  await run("settings/createSourceCommissionPolicyAction", sales);
  const rate = await latest("sourceCommissionPolicy", { organizationId, name: sales.name });
  await run("settings/generateSourceCommissionAccrualsAction", {});
  const accrual = await prisma.sourceCommissionAccrual.findFirstOrThrow({ where: { organizationId, patientId } });
  await run("settings/updateSourceCommissionAccrualStatusAction", { accrualId: accrual.id, status: "APPROVED" });
  await run("settings/toggleSourceCommissionPolicyAction", { policyId: rate.id, active: false });
  await run("settings/createClinicAction", { name: `Clinic ${suffix}`, city: "QA", address: "QA", phone: "0922222222" });
  const clinic = await latest("clinic", { organizationId, name: `Clinic ${suffix}` });
  await run("settings/createChairAction", { clinicId: clinic.id, name: "Chair" });
  const newChair = await prisma.chair.findFirstOrThrow({ where: { clinicId: clinic.id, name: "Chair" } });
  await run("settings/updateChairAction", { chairId: newChair.id, clinicId: clinic.id, name: "Chair updated" });
  await run("settings/toggleChairStatusAction", { chairId: newChair.id, clinicId: clinic.id, active: false });
  await run("settings/updateClinicAction", { clinicId: clinic.id, name: `Clinic ${suffix}`, city: "QA2", address: "QA" });
  await run("settings/toggleClinicStatusAction", { clinicId: clinic.id, active: false });
  await run("settings/createChainAction", { name: `Chain ${suffix}`, ownerMode: "existing", ownerUserId: "user-owner" });
  const chain = await latest("chain", { organizationId, name: `Chain ${suffix}` });
  await run("settings/updateChainAction", { chainId: chain.id, name: `Chain ${suffix}`, ownerId: "user-owner" });
  await run("settings/toggleChainStatusAction", { chainId: chain.id, active: false });
  await run("settings/updateStaffProfileAction", { userId: member.id, fullName: "Integration Staff", title: "Staff", clinicId });
  await run("settings/createStaffPasswordSetupLinkAction", { userId: member.id });
  await run("settings/sendNotificationTestAction", { channel: "EMAIL", recipient: "nobody@example.test", subject: "Test", body: "Body" });
  console.log("ok settings");

  // CRM
  await run("crm/createCrmLeadAction", { name: `Lead ${suffix}`, clinicId, source: "FACEBOOK_ADS", phone: `08${String(Date.now()).slice(-8)}` });
  const lead = await latest("crmLead", { organizationId, name: `Lead ${suffix}` });
  await run("crm/addCrmActivityAction", { leadId: lead.id, subject: "Call", type: "CALL" });
  await run("crm/updateCrmLeadStatusAction", { leadId: lead.id, status: "CONTACTED" });
  await run("crm/convertCrmLeadToPatientAction", { leadId: lead.id });
  assert.ok((await prisma.crmLead.findUniqueOrThrow({ where: { id: lead.id } })).patientId);
  await run("crm/generateCrmRecallTasksAction", {});
  console.log("ok customer care");

  // Accounts
  const password = `Integration-${suffix}-2026!`;
  const ownerEmail = `trial-${suffix}@example.test`;
  await act("", "signup/createTrialAccountAction", { clinicName: `Trial ${suffix}`, city: "QA", ownerFullName: "Trial Owner", ownerEmail, password, passwordConfirmation: password });
  const trial = await login(ownerEmail, password);
  assert.equal((await call("/api/v1/workspaces/patients", { cookie: trial })).json?.patients.length, 0, "a new clinic starts empty");
  await act("", "login/forgotPasswordAction", { email: ownerEmail });
  await act("", "login/loginAction", { email: ownerEmail, password });
  const admin = await login(ownerEmail, password);
  await act(admin, "app/logoutAction", {});
  assert.equal((await call("/api/v1/auth/me", { cookie: admin })).status, 401);
  console.log("ok accounts");

  // Only the installation's own administrators, named in SUPER_ADMIN_EMAILS, open a new organization.
  const adminEmail = "platform-admin@example.test";
  const { passwordHash } = await prisma.user.findUniqueOrThrow({ where: { email: ownerEmail } });
  const organization = { name: `Organization ${suffix}`, slug: `org-${suffix}`, ownerFullName: "New Owner", ownerEmail: `org-${suffix}@example.test` };
  assert.equal((await action(cookie, "settings/createOrganizationAction", organization)).status, 403, "an owner may not open another organization");
  await prisma.user.upsert({
    where: { email: adminEmail },
    update: { passwordHash, active: true },
    create: { organizationId, email: adminEmail, fullName: "Platform admin", role: "OWNER", passwordHash, roleAssignments: { create: { organizationId, role: "OWNER" } } },
  });
  try {
    await act(await login(adminEmail, password), "settings/createOrganizationAction", organization);
    assert.equal((await prisma.user.findUniqueOrThrow({ where: { email: organization.ownerEmail } })).mustChangePassword, true);
  } finally {
    await prisma.user.update({ where: { email: adminEmail }, data: { active: false } });
  }
  console.log("ok new organization");
}
