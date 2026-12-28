// Rules that hold across the whole platform: reserved operator addresses, sign-up that
// is all or nothing, private sessions, reads that never write, and exact numbers.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { act, action, call, login, tryLogin, workspace } from "./api-client.mjs";
import { createTestClinic, openTestDatabase } from "./test-clinic.mjs";

const prisma = await openTestDatabase();
const operator = (process.env.SUPER_ADMIN_EMAILS ?? "").split(",")[0].trim();
assert.ok(operator, "SUPER_ADMIN_EMAILS must name the operator address the server uses.");
const views = [...readFileSync(new URL("../rust-api/src/lib.rs", import.meta.url), "utf8").matchAll(/"\/workspaces\/([\w-]+)"/g)].map((match) => match[1]);

try {
  const operators = () => prisma.user.count({ where: { email: { equals: operator, mode: "insensitive" } } });
  assert.equal(await operators(), 0, "Run this suite before one that signs the operator in.");
  const { organizationId, clinicId, owner, addUser, addPatient, suffix } = await createTestClinic(prisma, "platform");
  const signUp = (clinicName, ownerEmail) => {
    const password = "Reserved-Address-2026!";
    return call("/api/v1/actions/signup/createTrialAccountAction", { method: "POST", body: { clinicName, city: "QA", ownerFullName: "QA", ownerEmail, password, passwordConfirmation: password } });
  };
  for (const [name, email] of [["reserved", ` ${operator.toUpperCase()} `], ["taken", owner.email]]) {
    const refused = await signUp(`${suffix} ${name}`, email);
    assert.ok(refused.status >= 400 && refused.status < 500, `${name} address: HTTP ${refused.status}`);
    assert.equal(await prisma.organization.count({ where: { name: `${suffix} ${name}` } }), 0, "a refused sign-up leaves no organization");
  }
  assert.equal(await operators(), 0);
  console.log("ok reserved and taken addresses");

  // The operator's address gives platform rights to an Owner of a lasting workspace only.
  const manager = await addUser("CLINIC_MANAGER");
  const rights = async (user, trialEndsAt) => {
    await prisma.organization.update({ where: { id: organizationId }, data: { trialEndsAt } });
    await prisma.user.update({ where: { id: user.id }, data: { email: operator } });
    try {
      const session = await login(operator, user.password);
      const settings = await workspace(session, "settings");
      const name = `${suffix} ${user.id}`;
      const created = await action(session, "settings/createOrganizationAction", { name, slug: `new-${user.id.toLowerCase()}`, ownerFullName: "QA", ownerEmail: `new-${user.id}@example.test` });
      return [settings.json?.canManageSystems, created.status < 300, await prisma.organization.count({ where: { name } })];
    } finally {
      await prisma.user.update({ where: { id: user.id }, data: { email: user.email } });
      await prisma.organization.update({ where: { id: organizationId }, data: { trialEndsAt: null } });
    }
  };
  assert.deepEqual(await rights(owner, new Date(Date.now() + 86_400_000)), [false, false, 0], "a trial owner is not a platform operator");
  assert.deepEqual(await rights(manager, null), [false, false, 0], "an employee is not a platform operator");
  assert.deepEqual(await rights(owner, null), [true, true, 1]);
  const added = await prisma.organization.findFirstOrThrow({ where: { name: `${suffix} ${owner.id}` } });
  assert.equal(await prisma.serviceCategory.count({ where: { organizationId: added.id, active: true } }), 12, "a new clinic can add services at once");
  const { setCookie } = await tryLogin("owner@nhavista.vn");
  assert.match(setCookie, /HttpOnly/);
  assert.match(setCookie, /SameSite=Lax/);
  assert.doesNotMatch(setCookie, /Domain=/i, "a session belongs to one host");
  console.log("ok operator rights and sessions");

  // Opening screens never creates or changes a clinic's data, and never shows secrets.
  await addPatient();
  const tables = await prisma.$queryRaw`SELECT table_name AS name FROM information_schema.columns WHERE table_schema = 'public' AND column_name = 'organizationId' AND table_name NOT IN ('AuditLog', 'StaffProfile')`;
  const contents = async () => Object.fromEntries(await Promise.all(tables.map(async ({ name }) =>
    [name, (await prisma.$queryRawUnsafe(`SELECT md5(coalesce(string_agg(t::text, '' ORDER BY t::text), '')) AS sum FROM "${name}" t WHERE "organizationId" = $1`, organizationId))[0].sum])));
  const hash = (await prisma.user.findUniqueOrThrow({ where: { id: owner.id } })).passwordHash;
  const before = await contents();
  for (const view of views) {
    const { status, text } = await workspace(owner.cookie, view);
    assert.ok([200, 400, 403].includes(status), `${view}: HTTP ${status}`);
    assert.ok(!text.includes(hash) && !/passwordHash|tokenHash|storageKey/.test(text), `${view} shows a secret`);
  }
  assert.deepEqual(await contents(), before, "reading a screen changes nothing");
  console.log(`ok ${views.length} screens only read`);

  // Money and dates are taken exactly or refused, never guessed.
  const patient = await addPatient();
  const receipts = () => prisma.receipt.findMany({ where: { patientId: patient.id } });
  for (const amount of ["12.5.3", "1e5", "-5", "abc", "10,00", "", "0", "99999999999999999999"]) {
    const { status } = await action(owner.cookie, "billing/recordPatientReceiptAction", { patientId: patient.id, amount, method: "cash" });
    assert.ok(status >= 400 && status < 500, `amount "${amount}" was answered with HTTP ${status}`);
  }
  assert.equal((await receipts()).length, 0);
  await act(owner.cookie, "billing/recordPatientReceiptAction", { patientId: patient.id, amount: "1.000.000", method: "cash" });
  assert.deepEqual((await receipts()).map((receipt) => Number(receipt.amount)), [1000000]);
  for (const dateOfBirth of ["2026-02-30", "1990-13-01", "tomorrow"]) {
    const fullName = `${suffix} ${dateOfBirth}`;
    const { status } = await action(owner.cookie, "patients/createPatientAction", { fullName, phone: `09${Math.random().toString().slice(2, 10)}`, clinicId, dateOfBirth });
    assert.ok(status >= 400 && status < 500, `birth date "${dateOfBirth}" was answered with HTTP ${status}`);
    assert.equal(await prisma.patient.count({ where: { fullName } }), 0);
  }
  console.log("ok exact money and dates");

  // Numbers printed before the counter existed are never handed out again.
  const year = new Date(Date.now() + 7 * 3_600_000).getUTCFullYear();
  const dentist = await addUser("DENTIST");
  const [{ highest }] = await prisma.$queryRaw`SELECT coalesce(max(substring("prescriptionNo" FROM '\\d+$')::int), 0) AS highest FROM "Prescription" WHERE "prescriptionNo" ~ ${`^RX-${year}-\\d+$`}`;
  const printed = `RX-${year}-${String(highest + 40).padStart(6, "0")}`;
  await prisma.prescription.create({ data: { organizationId, clinicId, patientId: patient.id, prescriberId: dentist.id, prescriptionNo: printed } });
  await prisma.$executeRaw`DELETE FROM "GlobalDocumentSequence" WHERE "type" = 'RX' AND "year" = ${year}`;
  const items = [{ drugName: "QA", sig: "QA", quantity: "1" }];
  await Promise.all([1, 2, 3].map(() => act(dentist.cookie, "pharmacy/createPrescriptionAction", { patientId: patient.id, clinicId, items })));
  const numbers = (await prisma.prescription.findMany({ where: { patientId: patient.id }, orderBy: { prescriptionNo: "asc" } })).map((row) => Number(row.prescriptionNo.split("-").at(-1)) - highest);
  assert.deepEqual(numbers, [40, 41, 42, 43]);
  console.log("ok printed numbers");
  console.log("ok platform rules");
} finally {
  await prisma.$disconnect();
}
