import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";
import { PrismaPg } from "@prisma/adapter-pg";
import { PrismaClient } from "@prisma/client";
import { act, login, requireDisposableInstallation } from "./api-client.mjs";

requireDisposableInstallation();
const prisma = new PrismaClient({ adapter: new PrismaPg({ connectionString: process.env.DATABASE_URL }) });
const name = `MFORM Clinic ${randomUUID()}`;
const clinic = () => prisma.clinic.findFirst({ where: { name: { startsWith: name } } });

try {
  const cookie = await login("owner@nhavista.vn");
  await act(cookie, "settings/createClinicAction", { name, city: "QA", address: "Disposable form fixture", phone: "0922222222" });
  const created = await clinic();
  assert.equal(created.active, true);

  const clinicId = created.id;
  await act(cookie, "settings/updateClinicAction", { clinicId, name: `${name} updated`, city: "QA2", address: "Updated", phone: "0933333333" });
  assert.equal((await clinic()).city, "QA2");
  for (const active of ["false", "true"]) {
    await act(cookie, "settings/toggleClinicStatusAction", { clinicId, active });
    assert.equal((await clinic()).active, active === "true");
  }
  assert.equal((await clinic()).name, `${name} updated`);
  console.log("ok clinic create, update and status lifecycle");
} finally {
  const created = await clinic();
  if (created) {
    await prisma.auditLog.deleteMany({ where: { entityId: created.id } });
    await prisma.userClinic.deleteMany({ where: { clinicId: created.id } });
    await prisma.clinic.delete({ where: { id: created.id } });
  }
  await prisma.$disconnect();
}
