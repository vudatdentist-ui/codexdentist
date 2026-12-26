import { pbkdf2Sync, randomBytes } from "node:crypto";
import { PrismaPg } from "@prisma/adapter-pg";
import { PrismaClient } from "@prisma/client";
import {
  assertHealthy,
  call,
  requireDisposableInstallation,
  smokePassword,
  tryLogin,
  workspace,
} from "./api-client.mjs";

const rootDomain = process.env.APP_ROOT_DOMAIN ?? "codexdentist.com";
const password = smokePassword;
const prisma = new PrismaClient({
  adapter: new PrismaPg({ connectionString: process.env.DATABASE_URL }),
});

const tenants = [
  {
    slug: "tenant-smoke-a",
    name: "Tenant Smoke A",
    email: "tenant-smoke-a@nhavista.vn",
  },
  {
    slug: "tenant-smoke-b",
    name: "Tenant Smoke B",
    email: "tenant-smoke-b@nhavista.vn",
  },
];

async function main() {
  requireDisposableInstallation();
  await assertHealthy();
  await seedTenants();

  const tenantAHost = `${tenants[0].slug}.${rootDomain}`;
  const tenantBHost = `${tenants[1].slug}.${rootDomain}`;

  for (const tenant of tenants) {
    const { cookie, setCookie } = await tryLogin(tenant.email, password, { headers: tenantHeaders(rootDomain) });
    if (!cookie) throw new Error("Shared login must establish a session.");
    if (setCookie.toLowerCase().includes("domain=")) throw new Error("Session must be host-only.");
    const other = tenants.find((candidate) => candidate !== tenant);
    for (const view of ["patients", "patients?organizationId=untrusted", "dashboard", "settings"]) {
      const { status, text } = await workspace(cookie, view);
      if (status !== 200 || text.includes(other.slug) || (view.startsWith("patients") && !text.includes(`${tenant.slug}-patient`))) {
        throw new Error(`${view} must follow the authenticated organization, got HTTP ${status}.`);
      }
    }
    const foreign = await prisma.patient.findFirstOrThrow({ where: { fullName: `${other.slug}-patient` } });
    const before = JSON.stringify(foreign);
    for (const body of [{ patientId: foreign.id, fullName: "stolen", phone: "0911111111" }]) {
      const result = await call("/api/v1/actions/patients/updatePatientAction", { method: "POST", cookie, body });
      if (result.status < 400) throw new Error("A tenant changed another tenant's patient.");
    }
    const record = await workspace(cookie, `billing?patientId=${foreign.id}`);
    if (record.text.includes(`${other.slug}-patient`)) throw new Error("A tenant read another tenant's record by id.");
    if (JSON.stringify(await prisma.patient.findUnique({ where: { id: foreign.id } })) !== before) {
      throw new Error("Another tenant's patient changed.");
    }
    console.log(`ok shared-host login, session and patient isolation ${tenant.slug}`);
  }
  const legacy = await call("/reset-password?token=synthetic", { headers: tenantHeaders(tenantAHost) });
  if (legacy.status !== 307 || legacy.headers.get("location") !== `https://${rootDomain}/reset-password?token=synthetic`) {
    throw new Error("Legacy host must preserve password reset path and token on shared host.");
  }

  await assertLoginAllowed(tenantAHost, tenants[0].email, "tenant A owner on tenant A host");
  await assertLoginAllowed(tenantBHost, tenants[1].email, "tenant B owner on tenant B host");
  await assertLoginDenied(tenantBHost, tenants[0].email, "tenant A owner on tenant B host");
  await assertLoginDenied(`missing-tenant-smoke.${rootDomain}`, tenants[0].email, "known owner on missing tenant host");

  console.log("ok tenant isolation smoke");
}

async function seedTenants() {
  const passwordHash = hashPassword(password);

  for (const tenant of tenants) {
    const organization = await prisma.organization.upsert({
      where: { slug: tenant.slug },
      update: {
        name: tenant.name,
        primaryDomain: `${tenant.slug}.${rootDomain}`,
      },
      create: {
        name: tenant.name,
        slug: tenant.slug,
        primaryDomain: `${tenant.slug}.${rootDomain}`,
        locale: "vi-VN",
      },
      select: { id: true },
    });

    const clinic = await prisma.clinic.upsert({
      where: {
        organizationId_name: {
          organizationId: organization.id,
          name: `${tenant.name} Clinic`,
        },
      },
      update: {
        active: true,
      },
      create: {
        organizationId: organization.id,
        name: `${tenant.name} Clinic`,
        city: "Ho Chi Minh City",
        address: "Tenant smoke address",
        phone: "0900000000",
      },
      select: { id: true },
    });

    const user = await prisma.user.upsert({
      where: { email: tenant.email },
      update: {
        organizationId: organization.id,
        fullName: `${tenant.name} Owner`,
        passwordHash,
        role: "OWNER",
        active: true,
        mustChangePassword: false,
      },
      create: {
        organizationId: organization.id,
        email: tenant.email,
        fullName: `${tenant.name} Owner`,
        passwordHash,
        role: "OWNER",
        active: true,
        mustChangePassword: false,
      },
      select: { id: true },
    });

    await prisma.userClinic.upsert({
      where: {
        userId_clinicId: {
          userId: user.id,
          clinicId: clinic.id,
        },
      },
      update: {},
      create: {
        userId: user.id,
        clinicId: clinic.id,
      },
    });
    await prisma.patient.upsert({
      where: { organizationId_phone: { organizationId: organization.id, phone: "0999888777" } },
      update: { fullName: `${tenant.slug}-patient` },
      create: { organizationId: organization.id, clinicId: clinic.id, phone: "0999888777", fullName: `${tenant.slug}-patient`, dateOfBirth: new Date("1990-01-01") },
    });
  }
}

async function assertLoginAllowed(host, email, label) {
  const result = await tryLogin(email, password, { headers: tenantHeaders(host) });

  if (!result.cookie) {
    throw new Error(`${label} should receive a session cookie; got HTTP ${result.status}.`);
  }

  console.log(`ok allowed ${label}`);
}

async function assertLoginDenied(host, email, label) {
  const result = await tryLogin(email, password, { headers: tenantHeaders(host) });

  if (result.cookie) {
    throw new Error(`${label} unexpectedly received a session cookie.`);
  }

  console.log(`ok denied ${label}`);
}

function tenantHeaders(host) {
  return {
    "x-forwarded-host": host,
  };
}

function hashPassword(value, salt = randomBytes(16).toString("hex")) {
  const hash = pbkdf2Sync(value, salt, 310000, 32, "sha256").toString("hex");

  return `pbkdf2_sha256$310000$${salt}$${hash}`;
}

main()
  .catch((error) => {
    console.error(error);
    process.exitCode = 1;
  })
  .finally(async () => {
    await prisma.$disconnect();
  });
