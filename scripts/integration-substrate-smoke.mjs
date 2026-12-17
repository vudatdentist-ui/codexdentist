import { randomUUID } from "node:crypto";
import { PrismaPg } from "@prisma/adapter-pg";
import { PrismaClient } from "@prisma/client";

const {
  IntegrationScopeError,
  upsertIntegrationConnection,
} = await import("../src/infrastructure/integrations/substrate.ts");

const connectionString =
  process.env.DATABASE_URL ??
  "postgresql://postgres:postgres@localhost:5432/vietnam_dental_suite?schema=public";
const prisma = new PrismaClient({ adapter: new PrismaPg({ connectionString }) });
const suffix = randomUUID();
const provider = `qa-phase2-${suffix}`;
let secondOrganizationId = null;

try {
  const owner = await prisma.user.findUniqueOrThrow({
    where: { email: process.env.INTEGRATION_SMOKE_OWNER_EMAIL ?? "owner@nhavista.vn" },
    select: { id: true, organizationId: true },
  });
  const clinic = await prisma.clinic.findFirstOrThrow({
    where: { organizationId: owner.organizationId },
    select: { id: true },
  });

  const connection = await upsertIntegrationConnection(prisma, {
    organizationId: owner.organizationId,
    clinicId: clinic.id,
    provider,
    capabilities: { offlineInstructions: true },
    secretRef: "vault:v1",
    metadata: { mode: "qa" },
  });
  assert(connection.organizationId === owner.organizationId, "connection tenant scope");

  const updated = await upsertIntegrationConnection(prisma, {
    organizationId: owner.organizationId,
    clinicId: clinic.id,
    provider,
    status: "DISABLED",
  });
  assert(updated.id === connection.id && updated.status === "DISABLED", "connection upsert updates in place");

  const otherOrganization = await prisma.organization.create({
    data: { name: `QA Phase2 Tenant ${suffix}` },
    select: { id: true },
  });
  secondOrganizationId = otherOrganization.id;
  const otherClinic = await prisma.clinic.create({
    data: {
      organizationId: otherOrganization.id,
      name: `QA Phase2 Clinic ${suffix}`,
      city: "QA",
      address: "QA only",
    },
    select: { id: true },
  });

  let tenantMismatchDenied = false;
  try {
    await upsertIntegrationConnection(prisma, {
      organizationId: owner.organizationId,
      clinicId: otherClinic.id,
      provider,
    });
  } catch (error) {
    tenantMismatchDenied =
      error instanceof IntegrationScopeError &&
      error.code === "integration-tenant-mismatch";
  }
  assert(tenantMismatchDenied, "cross-tenant clinic connection denied");

  console.log("ok phase2 integration substrate smoke");
} finally {
  await prisma.$executeRawUnsafe(`DELETE FROM "IntegrationConnection" WHERE "provider" = $1`, provider).catch(() => {});
  if (secondOrganizationId) {
    await prisma.clinic.deleteMany({ where: { organizationId: secondOrganizationId } }).catch(() => {});
    await prisma.organization.delete({ where: { id: secondOrganizationId } }).catch(() => {});
  }
  await prisma.$disconnect();
}

function assert(condition, label) {
  if (!condition) throw new Error(`Phase2 integration smoke failed: ${label}`);
  console.log(`ok ${label}`);
}
