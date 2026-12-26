// A tenant of its own for one test run, so money and records never mix with the
// sample clinic or with another suite running beside it.
import { pbkdf2Sync, randomBytes, randomUUID } from "node:crypto";
import { PrismaPg } from "@prisma/adapter-pg";
import { PrismaClient } from "@prisma/client";
import { assertHealthy, login, requireDisposableInstallation } from "./api-client.mjs";

export async function openTestDatabase() {
  requireDisposableInstallation();
  await assertHealthy();
  return new PrismaClient({ adapter: new PrismaPg({ connectionString: process.env.DATABASE_URL }) });
}

export async function createTestClinic(prisma, label) {
  const suffix = `${label}-${randomUUID().slice(0, 8)}`;
  const password = `Aa1-${randomBytes(12).toString("hex")}`;
  const salt = randomBytes(16).toString("hex");
  const passwordHash = `pbkdf2_sha256$310000$${salt}$${pbkdf2Sync(password, salt, 310000, 32, "sha256").toString("hex")}`;
  const { id: organizationId } = await prisma.organization.create({ data: { name: suffix, slug: suffix, locale: "vi-VN" } });
  const addClinic = async (name) => (await prisma.clinic.create({ data: { organizationId, name, city: "QA", address: "QA", phone: "0900000000" } })).id;
  const clinicId = await addClinic(`${suffix} clinic`);

  /** A person who can sign in, with one role in the given clinics. */
  const addUser = async (role, clinicIds = [clinicId]) => {
    const email = `${role.toLowerCase()}-${randomUUID().slice(0, 8)}@example.test`;
    const user = await prisma.user.create({ data: { organizationId, email, fullName: `${role} ${suffix}`, passwordHash, role, active: true, mustChangePassword: false } });
    await prisma.userClinic.createMany({ data: clinicIds.map((id) => ({ userId: user.id, clinicId: id })) });
    return { id: user.id, email, password, cookie: await login(email, password) };
  };
  let patients = 0;
  const addPatient = (data = {}) => prisma.patient.create({ data: { organizationId, clinicId, fullName: `Patient ${++patients} ${suffix}`, phone: `${suffix}-${patients}`, medicalAlerts: [], ...data } });
  return { suffix, organizationId, clinicId, addClinic, addUser, addPatient, owner: await addUser("OWNER") };
}
