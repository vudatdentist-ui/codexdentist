// Scheduling, stock, lab, sterilization, bank transfer and file-retention rules, exercised
// through the production server. JOB_SECRET and PATIENT_FILE_STORAGE_DIR are the server's.
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { access } from "node:fs/promises";
import path from "node:path";
import { act, action, call, workspace } from "./api-client.mjs";
import { createTestClinic, openTestDatabase } from "./test-clinic.mjs";

const prisma = await openTestDatabase();
const together = (count, run) => Promise.all(Array.from({ length: count }, (_, index) => run(index)));
const accepted = (results) => results.filter((result) => result.status < 300).length;
const send = (cookie, path, body, headers) => call(path, { method: "POST", cookie, body, headers });
const expectStatus = (result, status, why) => assert.equal(result.status, status, `${why}: ${result.text.slice(0, 200)}`);
const job = async (name, body) => {
  const result = await call(`/api/v1/jobs/${name}`, { method: "POST", body, headers: { authorization: `Bearer ${process.env.JOB_SECRET}` } });
  expectStatus(result, 200, name);
  return result.json;
};

try {
  const clinic = await createTestClinic(prisma, "rules");
  const { suffix, organizationId, clinicId, owner, addPatient } = clinic;
  const otherClinicId = await clinic.addClinic(`${suffix} second`);
  const [stranger, dentist, billing, hygienist, manager, patientUser] = await Promise.all([
    createTestClinic(prisma, "stranger"),
    ...["DENTIST", "BILLING", "HYGIENIST", "CLINIC_MANAGER", "PATIENT"].map((role) => clinic.addUser(role)),
  ]);
  const patient = await addPatient();
  const otherPatient = await addPatient({ clinicId: otherClinicId });
  const strangerPatient = await stranger.addPatient();

  // What to watch for before a patient sits down: today's patients only, and only for whoever may open their records.
  {
    const now = new Date(), later = new Date(now.getTime() + 30 * 60_000);
    const [allergic, elsewhere] = [await addPatient({ medicalAlerts: ["Penicillin"], dateOfBirth: new Date("1990-01-02T00:00:00Z") }), await addPatient({ clinicId: otherClinicId, medicalAlerts: ["Latex"] })];
    for (const [who, where] of [[allergic, clinicId], [elsewhere, otherClinicId]])
      await prisma.appointment.create({ data: { clinicId: where, patientId: who.id, providerId: dentist.id, startsAt: now, endsAt: later, status: "CONFIRMED", reason: "Synthetic" } });
    const cautions = async (cookie, query = "") => (await workspace(cookie, `schedule${query}`)).json.cautionsByPatient;
    const seen = await cautions(dentist.cookie);
    assert.deepEqual(seen[allergic.id].alerts, ["Penicillin"]);
    assert.ok(seen[allergic.id].age >= 36);
    assert.equal(seen[elsewhere.id], undefined, "a clinic this person may not enter");
    assert.equal(seen[patient.id], undefined, "a patient who does not come today");
    assert.deepEqual((await cautions(owner.cookie))[elsewhere.id].alerts, ["Latex"]);
    assert.equal(await cautions(owner.cookie, `?patientId=${allergic.id}`), undefined, "one patient's schedule carries nobody's cautions");
    const mayOpenRecords = (await call("/api/v1/workspaces/patients", { cookie: billing.cookie })).status < 300;
    assert.equal((await cautions(billing.cookie)) !== undefined, mayOpenRecords, "cautions follow the right to open records");
    await prisma.appointment.deleteMany({ where: { patientId: { in: [allergic.id, elsewhere.id] } } });
    console.log("ok cautions stay with the people who may read them");
  }

  // Scheduling: one person, one chair, one moment.
  {
    const chairs = await together(4, (index) => prisma.chair.create({ data: { clinicId, name: `Chair ${index}` } }));
    const patients = await together(4, () => addPatient());
    const book = (index, over = {}) => action(owner.cookie, "schedule/createAppointmentAction", { clinicId, patientId: patients[index].id, providerId: dentist.id, chairId: chairs[index].id, date: "2034-05-10", startTime: "09:00", duration: 30, reason: "Rules", ...over });
    assert.equal(accepted(await together(4, (index) => book(index))), 1, "one dentist sees one patient at a time");
    assert.equal(accepted(await together(4, (index) => book(index, { providerId: owner.id, chairId: chairs[0].id, startTime: "11:00" }))) <= 1, true, "one chair holds one patient at a time");
    expectStatus(await book(0, { startTime: "09:30" }), 201, "the next slot is free");
    expectStatus(await book(1, { startTime: "09:45" }), 409, "a partial overlap is a conflict");
    assert.equal(await prisma.appointment.count({ where: { providerId: dentist.id } }), 2);
    assert.ok((await book(0, { patientId: strangerPatient.id, startTime: "15:00" })).status >= 400, "another clinic's patient cannot be booked");
    const twice = { patientId: patients[2].id, date: "2034-05-11" };
    expectStatus(await book(2, twice), 201, "a visit");
    expectStatus(await book(3, { ...twice, providerId: (await clinic.addUser("DENTIST")).id }), 409, "one person cannot be in two chairs");
    console.log("ok simultaneous bookings never overlap");

    // A cancelled visit gave its time away; it comes back only while that time is still free.
    const slot = { date: "2034-05-12" };
    const first = (await book(0, slot)).json.id;
    await act(owner.cookie, "schedule/cancelAppointmentAction", { appointmentId: first });
    const second = (await book(1, slot)).json.id;
    const revive = () => action(owner.cookie, "schedule/updateAppointmentStatusAction", { appointmentId: first, status: "CONFIRMED" });
    expectStatus(await revive(), 409, "the time was given to someone else");
    await act(owner.cookie, "schedule/cancelAppointmentAction", { appointmentId: second });
    expectStatus(await revive(), 200, "the time is free again");

    const ready = async () => [(await prisma.chair.findUniqueOrThrow({ where: { id: chairs[0].id } })).operationalStatus, (await prisma.user.findUniqueOrThrow({ where: { id: dentist.id } })).operationalStatus];
    await act(owner.cookie, "schedule/updateAppointmentStatusAction", { appointmentId: first, status: "IN_CHAIR", chairId: chairs[0].id });
    assert.deepEqual(await ready(), ["BUSY", "BUSY"]);
    await act(owner.cookie, "schedule/updateAppointmentStatusAction", { appointmentId: first, status: "COMPLETED" });
    assert.deepEqual(await ready(), ["READY", "READY"], "chair and dentist are free after the visit");
    console.log("ok a cancelled visit cannot push in and a finished one frees the chair");
  }

  // One number is written one way, codes are never shared, and nobody's change is undone unseen.
  {
    const phone = `09${String(Date.now()).slice(-8)}`;
    const add = (fullName, typed) => action(owner.cookie, "patients/createPatientAction", { clinicId, fullName, phone: typed });
    const mother = (await add("Mẹ", phone)).json.id;
    expectStatus(await add("Mẹ", `+84 ${phone.slice(1, 4)} ${phone.slice(4)}`), 409, "the same number typed another way");
    const child = (await add("Con", `${phone} con Nam`)).json.id;
    assert.equal((await prisma.patient.findUniqueOrThrow({ where: { id: child } })).phone, `${phone} (con Nam)`, "family members share a number");
    const { updatedAt } = await prisma.patient.findUniqueOrThrow({ where: { id: mother } });
    const edit = (over) => action(owner.cookie, "patients/updatePatientAction", { patientId: mother, clinicId, fullName: "Mẹ", phone, expectedUpdatedAt: updatedAt.toISOString(), ...over });
    expectStatus(await edit({ medicalAlerts: "Dị ứng penicillin" }), 200, "a new allergy");
    expectStatus(await edit({ address: "Hà Nội" }), 409, "a form opened before that");
    assert.deepEqual((await prisma.patient.findUniqueOrThrow({ where: { id: mother } })).medicalAlerts, ["Dị ứng penicillin"]);
    await together(5, (index) => add(`Người ${index}`, `${phone} ${"abcde"[index]}`));
    const people = await prisma.patient.findMany({ where: { organizationId }, select: { patientCode: true } });
    assert.ok(people.every((person) => /^PT\d{6}$/.test(person.patientCode)) && new Set(people.map((person) => person.patientCode)).size === people.length, "each patient has a code of their own");

    const prescribe = (over) => action(dentist.cookie, "pharmacy/createPrescriptionAction", { patientId: mother, intent: "sign", items: [{ drugName: "Amoxicillin 500mg", sig: "Ngày 2 lần" }], ...over });
    expectStatus(await prescribe({}), 409, "a medicine of the class the patient reacts to");
    expectStatus(await prescribe({ allergyOverrideReason: "Đã thử phản ứng" }), 201, "with a reason");
    expectStatus(await prescribe({ items: [{ drugName: "Paracetamol 500mg", sig: "Khi đau" }] }), 201, "another medicine");
    console.log("ok patient records keep their code, their allergies and their owner");
  }

  // A recall is a call to one's own patient, once, while nothing is booked.
  {
    const [waiting, moved] = [await addPatient(), await addPatient({ clinicId: otherClinicId })];
    for (const { id: patientId } of [waiting, waiting, moved]) await prisma.treatmentService.create({ data: { organizationId, clinicId, patientId, createdById: owner.id, serviceCode: `RC-${randomUUID()}`, serviceName: "Recall", targetSummary: "R11", teeth: ["R11"], finalPrice: 1000, currentProgressPercent: 33.5, status: "IN_PROGRESS" } });
    const recalls = async () => (await prisma.crmActivity.findMany({ where: { organizationId, subject: { startsWith: "Recall:" } } })).map((row) => [row.patientId, row.clinicId, row.body.endsWith("- 33.5%")]);
    await act(manager.cookie, "crm/generateCrmRecallTasksAction", {});
    assert.deepEqual(await recalls(), [[waiting.id, clinicId, true]], "a manager's recalls stay in the manager's clinics");
    await act(owner.cookie, "crm/generateCrmRecallTasksAction", {});
    await job("recalls", { organizationId });
    assert.deepEqual((await recalls()).map(([id]) => id).sort(), [waiting.id, moved.id].sort(), "nobody is called twice, whoever asks");
    console.log("ok recalls reach each patient once, from their own clinic");
  }

  // A record keeps every exam in sight, and a finished exam is corrected beside it, never over it.
  {
    const { id: patientId } = await addPatient();
    await prisma.clinicalNote.createMany({ data: Array.from({ length: 30 }, (_, index) => ({ patientId, authorId: dentist.id, assessment: `Exam ${index}`, lockedAt: new Date(Date.UTC(2030, 0, index + 1)), createdAt: new Date(Date.UTC(2030, 0, index + 1)) })) });
    const notes = async () => (await workspace(dentist.cookie, `clinical?patientId=${patientId}`)).json.notes;
    const [latest] = await notes();
    assert.equal((await notes()).length, 30, "the oldest exam is still there");
    await act(dentist.cookie, "clinical/amendClinicalNoteAction", { noteId: latest.id, reason: "Tooth", assessment: "R37" });
    const after = await notes();
    assert.equal(after.length, 31);
    assert.equal(after.find((note) => note.id === latest.id).assessment, latest.assessment, "the finished exam is unchanged");
    assert.ok(after.some((note) => note.assessment.startsWith(`[Amendment to ${latest.id}] Reason: Tooth`)));
    assert.equal((await action(hygienist.cookie, "clinical/amendClinicalNoteAction", { noteId: latest.id, reason: "Tooth", assessment: "R38" })).status, 403);
    console.log("ok every exam stays readable and corrections stand beside it");
  }

  // Stock never goes below zero and codes stay unique, also when many people press at once.
  {
    await act(owner.cookie, "inventory/createInventoryItemAction", { name: `Item ${suffix}`, unit: "unit", clinicId, onHandQuantity: 5, averageUnitCost: 1000 });
    const item = await prisma.inventoryItem.findFirstOrThrow({ where: { organizationId } });
    const results = await together(6, () => action(owner.cookie, "inventory/recordInventoryMovementAction", { itemId: item.id, type: "CONSUMPTION", quantity: 2, note: "Rules" }));
    const left = Number((await prisma.inventoryItem.findUniqueOrThrow({ where: { id: item.id } })).onHandQuantity);
    assert.ok(left >= 0 && left === 5 - 2 * accepted(results), `stock is ${left} after ${accepted(results)} issues`);
    await together(5, (index) => act(owner.cookie, "inventory/createInventoryItemAction", { name: `Item ${suffix} ${index}`, unit: "unit", clinicId }));
    const codes = (await prisma.inventoryItem.findMany({ where: { organizationId } })).map((row) => row.code);
    assert.equal(new Set(codes).size, 6);
    console.log("ok stock is never issued twice");

    // Lots, treatment and the value of what is left.
    const make = async (name, over = {}) => prisma.inventoryItem.create({ data: { organizationId, clinicId, code: `${name}-${suffix}`, name, category: "QA", unit: "unit", onHandQuantity: 10, minimumStock: 20, averageUnitCost: 1000, ...over } });
    const composite = await make("Composite", { lotTracked: true });
    const lot = (lotNo, expiresAt) => prisma.inventoryLot.create({ data: { organizationId, clinicId, itemId: composite.id, lotNo, expiresAt: new Date(expiresAt), quantityOnHand: 5 } });
    await lot("EXPIRED", "2020-01-01");
    await lot("GOOD", "2035-01-01");
    const away = await make("Bond", { code: `away-${suffix}`, clinicId: otherClinicId, onHandQuantity: 1 });
    const here = await make("Bond");
    const only = await make("Rare", { clinicId: otherClinicId, onHandQuantity: 1 });
    const filling = await prisma.serviceCatalogItem.create({ data: { organizationId, code: `F${suffix}`, name: "Filling", defaultPrice: 1000, status: "ACTIVE" } });
    await prisma.serviceMaterial.createMany({ data: [composite, away, only].map((used) => ({ organizationId, serviceId: filling.id, inventoryItemId: used.id, name: used.name, quantity: 4 })) });
    const [serviceId, again] = (await act(owner.cookie, "journey/createJourneyTreatmentServicesAction", { patientId: patient.id, serviceCatalogItemId: filling.id, targets: ["R11", "R12"], diagnosis: "QA" })).serviceIds;
    await prisma.userRoleAssignment.create({ data: { organizationId, userId: dentist.id, clinicId, scopeKey: clinicId, role: "DENTIST" } });
    const progress = (treatmentServiceId, toProgressPercent) => act(owner.cookie, "journey/recordJourneyServiceProgressAction", { treatmentServiceId, consultantId: dentist.id, performedById: dentist.id, toProgressPercent });
    for (const percent of [33, 66, 100]) await progress(serviceId, percent);
    await progress(again, 100);
    const lots = async () => Object.fromEntries((await prisma.inventoryLot.findMany({ where: { itemId: composite.id } })).map((row) => [row.lotNo, Number(row.quantityOnHand)]));
    const onHand = async (row) => Number((await prisma.inventoryItem.findUniqueOrThrow({ where: { id: row.id } })).onHandQuantity);
    assert.deepEqual(await lots(), { EXPIRED: 5, GOOD: 0 }, "an expired lot never goes into a patient");
    assert.deepEqual(await Promise.all([composite, here, away, only].map(onHand)), [5, 2, 1, 1], "each clinic uses its own stock, never below zero");
    assert.equal(await prisma.workItem.count({ where: { sourceKind: "inventory", sourceId: composite.id } }), 1, "one task asks for more");
    await act(owner.cookie, "inventory/recordInventoryMovementAction", { itemId: composite.id, type: "WASTE", quantity: 5, note: "Expired" });
    assert.deepEqual([await lots(), await onHand(composite)], [{ EXPIRED: 0, GOOD: 0 }, 0], "what is thrown away leaves its lot");
    await act(owner.cookie, "inventory/recordInventoryMovementAction", { itemId: here.id, type: "PURCHASE", quantity: 2, unitCost: 3000 });
    assert.equal(Number((await prisma.inventoryItem.findUniqueOrThrow({ where: { id: here.id } })).averageUnitCost), 2000, "the cost is the average of what is on the shelf");

    // The first service of a clinic needs nothing but a group. platform-rules covers the groups a new clinic
    // gets; this one was written straight to the database.
    await prisma.serviceCategory.create({ data: { organizationId, code: "GENERAL", name: "Khám, tư vấn" } });
    const { categories } = (await workspace(owner.cookie, "services")).json;
    assert.equal(categories.length, 1);
    await act(owner.cookie, "services/createServiceCatalogItemAction", { code: `N${suffix}`, name: "First service", categoryId: categories[0].id, defaultPrice: 1000 });

    await act(owner.cookie, "journey/deleteJourneyTreatmentServiceAction", { treatmentServiceId: again }).catch(() => undefined);
    await act(owner.cookie, "journey/createJourneyTreatmentServicesAction", { patientId: patient.id, serviceCatalogItemId: filling.id, targets: ["R13", "R14"], diagnosis: "QA" });
    const serviceCodes = (await prisma.treatmentService.findMany({ where: { patientId: patient.id } })).map((row) => row.serviceCode);
    assert.equal(new Set(serviceCodes).size, serviceCodes.length, "service codes are never given twice");
    console.log("ok treatment and waste take the right lots of the right clinic");
  }

  // Someone who works in two clinics keeps both when the roles of one are changed.
  {
    const shared = await clinic.addUser("DENTIST", [clinicId, otherClinicId]);
    await prisma.userRoleAssignment.createMany({ data: [clinicId, otherClinicId].map((id) => ({ organizationId, userId: shared.id, clinicId: id, scopeKey: id, role: "DENTIST" })) });
    const roles = async () => (await prisma.userRoleAssignment.findMany({ where: { userId: shared.id } })).map((row) => `${row.clinicId === clinicId ? "here" : "there"}:${row.role}`).sort();
    const change = (over) => act(owner.cookie, "settings/updateStaffRoleAction", { userId: shared.id, assignmentClinicId: clinicId, assignmentRoles: ["CLINIC_MANAGER"], ...over });
    await change({});
    assert.deepEqual(await roles(), ["here:CLINIC_MANAGER", "there:DENTIST"]);
    assert.equal(await prisma.userClinic.count({ where: { userId: shared.id } }), 2);
    await change({ removeOtherClinics: "true" });
    assert.deepEqual(await roles(), ["here:CLINIC_MANAGER"]);
    assert.equal(await prisma.userClinic.count({ where: { userId: shared.id } }), 1);
    console.log("ok changing roles in one clinic leaves the others alone");
  }

  // Lab work moves forward one step at a time, inside its own clinic.
  {
    const create = (user, body) => send(user.cookie, "/api/v1/lab/cases", { title: "Crown", workType: "Crown", ...body });
    expectStatus(await create(owner, { patientId: patient.id, dueAt: "2026-02-30" }), 400, "no such day");
    expectStatus(await create(owner, { patientId: strangerPatient.id }), 404, "another tenant's patient");
    expectStatus(await create(patientUser, { patientId: patient.id }), 403, "patients do not order lab work");
    expectStatus(await create(owner, { patientId: patient.id, dueAt: "2034-02-28" }), 201, "a lab case");
    const { id } = await prisma.labCase.findFirstOrThrow({ where: { organizationId } });
    const move = (user, status) => send(user.cookie, `/api/v1/lab/cases/${id}/status`, { status });
    const read = () => prisma.labCase.findUniqueOrThrow({ where: { id } });
    assert.equal((await read()).status, "DRAFT");
    expectStatus(await move(owner, "READY"), 400, "steps cannot be skipped");
    expectStatus(await move(stranger.owner, "SENT"), 404, "another tenant's case");
    expectStatus(await move(owner, "SENT"), 200, "sent");
    const sent = JSON.stringify(await read());
    expectStatus(await move(owner, "SENT"), 200, "sent again");
    assert.equal(JSON.stringify(await read()), sent, "repeating a step keeps its first time");
    for (const status of ["IN_PROGRESS", "READY", "DELIVERED"]) expectStatus(await move(owner, status), 200, status);
    expectStatus(await move(owner, "SENT"), 400, "a delivered case stays closed");
    assert.ok((await call("/api/v1/lab/cases", { cookie: owner.cookie })).text.includes(id));
    assert.ok(!(await call("/api/v1/lab/cases", { cookie: stranger.owner.cookie })).text.includes(id));
    const found = await send(manager.cookie, "/api/v1/lab/patients", { purpose: "lab", query: "Patient" });
    expectStatus(found, 200, "lab patient search");
    assert.ok(found.text.includes(patient.id) && !found.text.includes(otherPatient.id) && !found.text.includes(strangerPatient.id), "search stays in the person's clinics");
    console.log("ok lab workflow and scope");
  }

  // Sterilization: an instrument is in one cycle until that cycle is released.
  {
    const addInstrument = (user, body) => send(user.cookie, "/api/v1/sterilization/instruments", { code: `I-${suffix}`, name: "Forceps", category: "QA", ...body });
    const addCycle = (user, body) => send(user.cookie, "/api/v1/sterilization/cycles", { method: "Steam", ...body });
    const instruments = [];
    for (const [index, clinic] of [clinicId, clinicId, otherClinicId].entries()) {
      const code = `I-${suffix}-${index}`;
      expectStatus(await addInstrument(owner, { code, clinicId: clinic }), 201, "an instrument");
      instruments.push((await prisma.sterilizationInstrument.findFirstOrThrow({ where: { organizationId, code } })).id);
    }
    expectStatus(await addInstrument(owner, { code: `I-${suffix}-0`, clinicId }), 409, "codes are unique");
    expectStatus(await addInstrument(owner, {}), 400, "several clinics: one must be chosen");
    expectStatus(await addInstrument(owner, { clinicId: stranger.clinicId }), 403, "another tenant's clinic");
    expectStatus(await addInstrument(hygienist, { clinicId: otherClinicId }), 403, "a clinic the person does not work in");
    expectStatus(await addInstrument(hygienist, { code: `I-${suffix}-own` }), 201, "one clinic needs no choice");
    expectStatus(await addInstrument(billing, { clinicId }), 403, "billing staff do not sterilize");
    const mixed = await addCycle(owner, { clinicId, instrumentIds: [instruments[0], instruments[2]] });
    assert.ok(mixed.status === 400 || mixed.status === 409, "a cycle holds one clinic's instruments");
    const load = { clinicId, instrumentIds: [instruments[0]] };
    assert.equal(accepted(await together(3, () => addCycle(owner, load))), 1, "an instrument enters one cycle at a time");
    const { id } = await prisma.sterilizationCycle.findFirstOrThrow({ where: { organizationId } });
    const move = (user, status) => send(user.cookie, `/api/v1/sterilization/cycles/${id}/status`, { status });
    const readCycle = async () => JSON.stringify(await prisma.sterilizationCycle.findUniqueOrThrow({ where: { id } }));
    expectStatus(await move(owner, "RELEASED"), 400, "no release before a pass");
    if ((await prisma.sterilizationCycle.findUniqueOrThrow({ where: { id } })).status === "PREPARING") expectStatus(await move(owner, "RUNNING"), 200, "running");
    const running = await readCycle();
    expectStatus(await move(owner, "RUNNING"), 200, "running again");
    assert.equal(await readCycle(), running);
    expectStatus(await move(stranger.owner, "PASSED"), 404, "another tenant's cycle");
    expectStatus(await move(owner, "PASSED"), 200, "passed");
    expectStatus(await addCycle(owner, load), 409, "busy until released");
    expectStatus(await move(owner, "RELEASED"), 200, "released");
    expectStatus(await move(owner, "RUNNING"), 400, "a released cycle stays closed");
    expectStatus(await addCycle(owner, load), 201, "free again");
    assert.ok(!(await call("/api/v1/sterilization/cycles", { cookie: stranger.owner.cookie })).text.includes(id));
    console.log("ok sterilization workflow and scope");
  }

  // Bank transfer: account details stay sealed and the code only asks for what is owed.
  {
    const url = "/api/v1/integrations/bank-transfer";
    const account = { bankBin: "970436", accountNumber: "0011223344556", recipientName: "QA CLINIC" };
    const save = (user, body) => send(user.cookie, `${url}/settings`, { action: "save", clinicId, ...account, accountConfirmed: true, ...body });
    await act(owner.cookie, "billing/createInvoiceAction", { patientId: patient.id, amount: 200000, dueDate: "2033-01-01" });
    const invoice = await prisma.invoice.findFirstOrThrow({ where: { patientId: patient.id } });
    const qr = (user, body, headers) => send(user?.cookie, `${url}/qr`, { patientId: patient.id, invoiceNo: invoice.invoiceNo, amount: 150000, ...body }, headers);
    expectStatus(await qr(billing), 409, "not configured yet");
    expectStatus(await save(owner, { accountConfirmed: false }), 400, "the account must be confirmed");
    expectStatus(await save(manager, { clinicId: null }), 403, "a clinic manager does not set the whole organization");
    expectStatus(await save(manager, { clinicId: otherClinicId }), 403, "nor another clinic");
    expectStatus(await save(billing), 403, "billing staff do not change the account");
    const saved = await save(manager);
    expectStatus(saved, 200, "configured");
    const stored = JSON.stringify([
      saved.json,
      await prisma.$queryRaw`SELECT to_jsonb(c) AS connection, to_jsonb(v) AS vault FROM "IntegrationConnection" c JOIN "IntegrationCredential" v ON v."connectionId" = c.id WHERE c."organizationId" = ${organizationId}`,
      await prisma.auditLog.findMany({ where: { organizationId } }),
    ]);
    assert.ok(stored.includes("v1."), "the account is sealed");
    for (const value of Object.values(account)) assert.ok(!stored.includes(value), "account details are never stored or answered in clear");
    const before = JSON.stringify(await prisma.invoice.findUniqueOrThrow({ where: { id: invoice.id }, include: { payments: true } }));
    const code = await qr(billing);
    expectStatus(code, 200, "a payment code");
    assert.equal(code.headers.get("cache-control"), "no-store");
    assert.ok(code.json.payload.includes("5406150000") && code.json.payload.includes(account.accountNumber) && code.json.bankAccountVerified === false);
    assert.equal(code.json.memo, `TT ${invoice.invoiceNo.replace(/[^A-Z0-9]/g, "")}`, "the message names the invoice, not the patient");
    assert.ok(code.json.payload.includes(code.json.memo));
    assert.equal(JSON.stringify(await prisma.invoice.findUniqueOrThrow({ where: { id: invoice.id }, include: { payments: true } })), before, "a code is not a payment");
    // Several accounts: the clinic's own first, then the shared one; staff choose, and nothing else is ever answered.
    expectStatus(await save(manager), 200, "the same account again");
    expectStatus(await save(manager, { bankBin: "970452", accountNumber: "VQR0099887" }), 200, "a second account");
    expectStatus(await save(owner, { clinicId: null, bankBin: "970416", accountNumber: "5566778899" }), 200, "a shared account");
    const listed = (await call(`${url}/settings`, { cookie: manager.cookie })).json.connections;
    assert.deepEqual(listed.map((c) => [c.clinicId, c.accounts.map((a) => [a.bankName, a.lastDigits])]),
      [[clinicId, [["Vietcombank", "4556"], ["KienlongBank", "9887"]]]], "a clinic manager sees the clinic's accounts");
    const all = (await qr(billing)).json;
    assert.deepEqual(all.accounts.map((a) => a.lastDigits), ["4556", "9887", "8899"]);
    assert.equal(all.accountId, all.accounts[0].id);
    const second = (await qr(billing, { accountId: all.accounts[1].id })).json;
    assert.ok(second.payload.includes("VQR0099887") && second.bankName === "KienlongBank" && !second.payload.includes(account.accountNumber));
    expectStatus(await qr(billing, { accountId: "bacc_unknown" }), 409, "an account that is not there");
    expectStatus(await save(billing, { action: "remove", accountId: all.accounts[1].id }), 403, "billing staff remove no account");
    expectStatus(await save(manager, { action: "remove", accountId: all.accounts[2].id }), 404, "a shared account is not the clinic's to remove");
    expectStatus(await save(manager, { action: "remove", accountId: all.accounts[1].id }), 200, "removed");
    expectStatus(await qr(billing, { accountId: all.accounts[1].id }), 409, "a removed account is not used");
    // Money without an invoice is an advance: any amount, named by the patient code.
    const advance = await qr(billing, { invoiceNo: undefined, amount: 5000000 });
    expectStatus(advance, 200, "an advance");
    assert.match(advance.json.memo, /^TT PT\d{6}$/);
    assert.equal(advance.json.balance, null);
    expectStatus(await qr(stranger.owner, { invoiceNo: undefined }), 404, "another tenant's patient");
    expectStatus(await qr(null), 401, "signed out");
    for (const user of [dentist, patientUser]) expectStatus(await qr(user), 403, "no billing role");
    for (const user of [stranger.owner]) expectStatus(await qr(user), 404, "another tenant");
    expectStatus(await qr(billing, { patientId: otherPatient.id }), 404, "another patient's invoice");
    expectStatus(await qr(billing, {}, { origin: "https://evil.test" }), 403, "another site");
    for (const amount of [0, -1, 0.1, "100", 200001, 500000000]) assert.ok((await qr(billing, { amount })).status >= 400, `amount ${amount}`);
    expectStatus(await save(manager, { action: "disable" }), 200, "disabled");
    expectStatus(await qr(billing), 409, "disabled, and the shared account does not step in");
    expectStatus(await save(manager, { action: "enable" }), 200, "enabled");
    expectStatus(await qr(billing), 200, "enabled again");
    expectStatus(await save(manager, { action: "remove", accountId: all.accounts[0].id }), 200, "the last account of the clinic");
    assert.deepEqual((await qr(billing)).json.accounts.map((a) => a.lastDigits), ["8899"], "a clinic without accounts uses the shared one");
    const [left] = await prisma.$queryRaw`SELECT count(*)::int AS count FROM "IntegrationCredential" WHERE "organizationId" = ${organizationId}`;
    assert.equal(left.count, 1, "nothing of a removed account is kept");
    await act(owner.cookie, "billing/voidInvoiceAction", { invoiceNo: invoice.invoiceNo, reason: "Rules" });
    assert.ok((await qr(billing)).status >= 400, "a void invoice asks for nothing");
    console.log("ok bank transfer codes");
  }

  // Files: retention removes exactly the files that are due, and a removed tenant leaves none.
  {
    const root = process.env.PATIENT_FILE_STORAGE_DIR;
    const exists = (key) => access(path.join(root, key.replace(/^patient-files\//, ""))).then(() => true, () => false);
    const png = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==", "base64");
    const upload = async (tenant, patientId, title) => {
      const form = new FormData();
      for (const [name, value] of Object.entries({ patientId, title, category: "CLINICAL_IMAGE" })) form.set(name, value);
      form.set("file", new Blob([png], { type: "image/png" }), "photo.png");
      await act(tenant.owner.cookie, "patient-files/uploadPatientFileAction", form);
      const file = await prisma.patientFile.findFirstOrThrow({ where: { patientId, title } });
      const [stage] = await prisma.$queryRaw`SELECT * FROM "PatientFileObjectStage" WHERE "targetPatientFileId" = ${file.id}`;
      assert.deepEqual([stage.state, stage.organizationId, stage.patientId, stage.storageKey], ["COMMITTED", tenant.organizationId, patientId, file.storageKey]);
      assert.ok(await exists(file.storageKey), "the file is on disk");
      return file;
    };
    const due = await upload(clinic, patient.id, "due");
    const kept = await upload(clinic, patient.id, "kept");
    const later = await upload(clinic, patient.id, "later");
    const minutes = (count) => new Date(Date.now() + count * 60_000);
    await prisma.patientFile.update({ where: { id: due.id }, data: { retentionUntil: minutes(-1) } });
    await prisma.patientFile.update({ where: { id: later.id }, data: { retentionUntil: minutes(60) } });
    assert.ok((await call(`/patient-files/${due.id}`, { cookie: owner.cookie })).status >= 400, "an expired file no longer opens");
    expectStatus(await call("/api/v1/jobs/patient-file-gc", { method: "POST", body: { organizationId } }), 401, "the job needs its key");
    const swept = await job("patient-file-gc", { organizationId });
    assert.deepEqual([swept.expired, swept.failed], [1, 0]);
    assert.equal(await exists(due.storageKey), false, "its object is gone");
    assert.deepEqual((await prisma.patientFile.findMany({ where: { patientId: patient.id }, orderBy: { title: "asc" } })).map((file) => file.title), ["kept", "later"]);
    assert.ok(await exists(kept.storageKey) && await exists(later.storageKey), "files that are not due stay");
    assert.equal(await prisma.auditLog.count({ where: { organizationId, action: "patient_file.expired_deleted", entityId: due.id } }), 1);

    // Every form that takes a file stores it with its record, or refuses the whole form.
    const submit = (name, fields, files) => {
      const form = new FormData();
      form.set("payload", JSON.stringify(fields));
      for (const [bytes, type, fileName] of files) form.append("file", new Blob([bytes], { type }), fileName);
      return action(owner.cookie, name, form);
    };
    const photo = [png, "image/png", "photo.png"];
    const pdf = [Buffer.from("%PDF-1.7\nrules\n%%EOF\n"), "application/pdf", "note.pdf"];
    const opens = async (url, [bytes]) => {
      const opened = await fetch(new URL(url, process.env.TEST_BASE_URL ?? "http://127.0.0.1:3000"), { headers: { cookie: owner.cookie } });
      assert.equal(opened.status, 200, url);
      assert.deepEqual(Buffer.from(await opened.arrayBuffer()), bytes, url);
      assert.ok((await call(url, { cookie: stranger.owner.cookie })).status >= 400, `${url} stays inside the clinic`);
    };
    const comment = { patientId: patient.id, body: "Two files" };
    expectStatus(await submit("journey/createJourneyCommentAction", comment, [photo, pdf]), 201, "a comment with two files");
    const saved = await prisma.journeyComment.findFirstOrThrow({ where: { patientId: patient.id }, include: { attachments: { orderBy: { sortOrder: "asc" } } } });
    assert.deepEqual(saved.attachments.map((file) => file.mimeType), ["image/png", "application/pdf"]);
    await opens(saved.attachments[0].url, photo);
    await opens(saved.attachments[1].url, pdf);
    const filesBefore = await prisma.patientFile.count({ where: { patientId: patient.id } });
    for (const bad of [[Buffer.from("<html>"), "image/png", "fake.png"], [Buffer.from("x"), "text/plain", "x.txt"]]) {
      expectStatus(await submit("journey/createJourneyCommentAction", comment, [photo, bad]), 415, "an unsupported file");
    }
    expectStatus(await submit("journey/createJourneyCommentAction", { ...comment, patientId: strangerPatient.id }, [photo]), 404, "another tenant's patient");
    assert.deepEqual([await prisma.journeyComment.count({ where: { patientId: patient.id } }), await prisma.patientFile.count({ where: { patientId: patient.id } })], [1, filesBefore], "a refused form saves nothing");

    await act(owner.cookie, "accounting/updateAccountingBudgetTargetAction", {}).catch(() => null); // creates the default categories
    const category = await prisma.accountingCategory.findFirst({ where: { organizationId, kind: "EXPENSE" } })
      ?? await prisma.accountingCategory.create({ data: { organizationId, name: "Rules", code: "RULES", kind: "EXPENSE" } });
    const expense = { clinicId, categoryId: category.id, kind: "EXPENSE", amount: "120000", occurredAt: "2026-05-10", description: "Rules" };
    expectStatus(await submit("accounting/createAccountingEntryAction", expense, [pdf]), 415, "a receipt is a picture");
    assert.equal(await prisma.accountingEntry.count({ where: { organizationId, description: "Rules" } }), 0);
    expectStatus(await submit("accounting/createAccountingEntryAction", expense, [photo]), 201, "an expense with its receipt");
    const entry = await prisma.accountingEntry.findFirstOrThrow({ where: { organizationId, description: "Rules" } });
    await opens(`/accounting-attachments/${entry.id}`, photo);

    expectStatus(await submit("learning/createLearningContentAction", { type: "COURSE", title: "Rules", clinicId }, [photo, pdf]), 201, "learning material");
    const assets = await prisma.learningAsset.findMany({ where: { organizationId }, orderBy: { kind: "asc" } });
    assert.deepEqual(assets.map((asset) => asset.kind), ["image", "pdf"]);
    await opens(assets[1].url, pdf);

    const person = { userId: dentist.id, fullName: "Dentist photo" };
    expectStatus(await submit("settings/updateStaffProfileAction", person, [pdf]), 415, "a photo is a picture");
    expectStatus(await submit("settings/updateStaffProfileAction", person, [[Buffer.concat([png, Buffer.alloc(5 * 1024 * 1024)]), "image/png", "big.png"]]), 413, "a photo of at most 5 MB");
    expectStatus(await submit("settings/updateStaffProfileAction", person, [photo]), 200, "a profile photo");
    await opens(`/staff-avatars/${dentist.id}`, photo);
    await act(owner.cookie, "settings/updateStaffProfileAction", person);
    await opens(`/staff-avatars/${dentist.id}`, photo);

    // What a form shows and sends back unchanged must stay unchanged.
    const equipment = await prisma.equipmentAsset.create({ data: { organizationId, clinicId, code: `EQ-${suffix}`, name: "Chair", category: "Rules" } });
    let days = { dateOfBirth: "1990-05-10", hireDate: "2024-01-01", purchasedAt: "2025-03-01", warrantyEndsAt: "2027-12-31", retentionUntil: "2040-01-01" };
    const department = "Phòng điều trị tổng quát và phẫu thuật ".repeat(5).trim(); // more bytes than the limit, fewer characters
    const chosen = days;
    for (let save = 0; save < 2; save += 1) {
      const { dateOfBirth, hireDate, purchasedAt, warrantyEndsAt, retentionUntil } = days;
      await act(owner.cookie, "settings/updateStaffProfileAction", { ...person, department, dateOfBirth, hireDate });
      await act(owner.cookie, "inventory/updateEquipmentAssetAction", { assetId: equipment.id, name: "Chair", status: "ACTIVE", clinicId, purchasedAt, warrantyEndsAt });
      await act(owner.cookie, "patient-files/updatePatientFileGovernanceAction", { fileId: kept.id, virusScanStatus: "CLEAN", retentionUntil });
      const [settings, inventory, files] = await Promise.all(["settings", "inventory", `patient-files?patientId=${patient.id}`].map(async (name) => (await workspace(owner.cookie, name)).json));
      const staff = settings.staff.find((row) => row.id === dentist.id);
      const asset = inventory.equipmentAssets.find((row) => row.id === equipment.id);
      const file = files.files.find((row) => row.id === kept.id);
      assert.equal(staff.department, department);
      days = { dateOfBirth: staff.dateOfBirthIso, hireDate: staff.hireDateIso, purchasedAt: asset.purchasedAtIso, warrantyEndsAt: asset.warrantyEndsAtIso, retentionUntil: file.retentionUntilIso };
      assert.deepEqual(days, chosen, `dates after save ${save + 1}`);
    }
    console.log("ok saving a form again keeps its dates");

    const ignored = await submit("billing/createInvoiceAction", { patientId: patient.id, amount: 1000, dueDate: "2033-01-01" }, [photo]);
    expectStatus(ignored, 415, "a form that takes no files refuses them");
    console.log("ok attached files are saved with their record");

    const demo = await createTestClinic(prisma, "demo");
    const demoPatient = await demo.addPatient();
    const demoFile = await upload(demo, demoPatient.id, "demo");
    await act(demo.owner.cookie, "billing/createInvoiceAction", { patientId: demoPatient.id, amount: 100000, dueDate: "2033-01-01" });
    await act(demo.owner.cookie, "billing/recordPatientReceiptAction", { patientId: demoPatient.id, amount: 150000, method: "cash" });
    await prisma.organization.update({ where: { id: demo.organizationId }, data: { isDemo: true, demoExpiresAt: minutes(-1) } });
    assert.ok((await job("demo-cleanup", { limit: 100 })).deletedOrganizationIds.includes(demo.organizationId));
    assert.equal(await prisma.organization.count({ where: { id: demo.organizationId } }), 0);
    assert.equal(await exists(demoFile.storageKey), false, "an expired demo leaves no files behind");
    assert.equal(await prisma.patient.count({ where: { organizationId } }) > 0, true, "other clinics are untouched");
    assert.ok(await exists(kept.storageKey));
    console.log("ok file retention and expired demos");
  }

  // One notification is sent once, whoever runs the job.
  {
    const minutesAgo = new Date(Date.now() - 60_000);
    const notification = await prisma.notification.create({ data: { organizationId, clinicId, channel: "IN_APP", recipient: owner.email, subject: "Rules", body: "Rules", status: "SCHEDULED", scheduledAt: minutesAgo } });
    await together(4, () => job("notifications", {}));
    const after = await prisma.notification.findUniqueOrThrow({ where: { id: notification.id } });
    assert.equal(after.status, "SENT");
    assert.equal(await prisma.auditLog.count({ where: { organizationId, entityId: notification.id, action: { contains: "sent" } } }) <= 1, true);
    console.log("ok notifications are claimed once");
  }

  console.log("ok clinic rules");
} finally {
  await prisma.$disconnect();
}
