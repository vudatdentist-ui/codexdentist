import { createHash, randomUUID } from "node:crypto";
import { mkdir, unlink, writeFile } from "node:fs/promises";
import path from "node:path";
import { PrismaPg } from "@prisma/adapter-pg";
import { PrismaClient } from "@prisma/client";
import { assertHealthy, baseUrl, login, requireDisposableInstallation } from "./api-client.mjs";

const prisma = new PrismaClient({
  adapter: new PrismaPg({ connectionString: process.env.DATABASE_URL }),
});
// The server under test reads the same private directory.
const storageRoot = process.env.PATIENT_FILE_STORAGE_DIR ?? path.resolve("storage", "patient-files");

async function main() {
  requireDisposableInstallation();
  await assertHealthy();
  const ownerCookie = await login("owner@nhavista.vn");
  const patientCookie = await login("patient@nhavista.vn");
  const frontdeskCookie = await login("frontdesk@nhavista.vn");
  const dentistCookie = await login("dentist@nhavista.vn");
  const fixture = await createFixture();

  try {
    await assertReadable(ownerCookie, fixture.ownerFile, "owner file");
    await assertReadable(patientCookie, fixture.patientFile, "patient own clean file");
    await assertDenied(patientCookie, fixture.sameEmailFile, "same-email patient file");
    await assertDenied(patientCookie, fixture.otherOrganizationFile, "other-organization patient file");
    await assertDenied(frontdeskCookie, fixture.otherClinicFile, "out-of-scope clinic file");
    await assertDenied(patientCookie, fixture.quarantinedFile, "quarantined patient file");
    await assertDenied(patientCookie, fixture.infectedFile, "infected patient file");
    // Whoever may open the record may look at its pictures; other unchecked files wait for a manager.
    for (const [cookie, who] of [[dentistCookie, "dentist"], [frontdeskCookie, "front desk"], [ownerCookie, "owner"]]) {
      await assertReadable(cookie, fixture.uncheckedPicture, `${who} unchecked picture`);
      await assertDenied(cookie, fixture.quarantinedPicture, `${who} quarantined picture`, [423]);
      await assertDenied(cookie, fixture.infectedPicture, `${who} infected picture`, [423]);
    }
    await assertDenied(patientCookie, fixture.uncheckedPicture, "patient unchecked picture", [423]);
    await assertDenied(dentistCookie, fixture.ownerFile, "dentist unchecked document", [423]);
    await assertDenied(dentistCookie, fixture.disguisedFile, "dentist unchecked file named like a picture", [423]);
    await assertDenied(frontdeskCookie, fixture.otherClinicPicture, "out-of-scope clinic picture");
    await assertUnauthenticatedDenied(fixture.ownerFile);
    await assertAuditWritten(fixture.ownerFile);
    console.log("ok patient file protected smoke");
  } finally {
    await cleanupFixture(fixture);
  }
}

async function createFixture() {
  const suffix = randomUUID();
  const owner = await prisma.user.findUniqueOrThrow({
    where: {
      email: "owner@nhavista.vn",
    },
    select: {
      id: true,
      organizationId: true,
    },
  });
  const portalUser = await prisma.user.findUniqueOrThrow({
    where: {
      email: "patient@nhavista.vn",
    },
    select: {
      id: true,
      email: true,
    },
  });
  const patient = await prisma.patient.findUniqueOrThrow({
    where: {
      portalUserId: portalUser.id,
    },
    select: {
      id: true,
      clinicId: true,
      organizationId: true,
    },
  });
  const sameEmailPatient = await prisma.patient.create({
    data: {
      organizationId: patient.organizationId,
      clinicId: patient.clinicId,
      fullName: "QA Same Email Patient",
      phone: `same-email-${suffix}`,
      email: portalUser.email,
    },
  });
  const otherClinic = await prisma.clinic.create({
    data: {
      organizationId: owner.organizationId,
      name: `QA Isolated Clinic ${suffix}`,
      city: "QA",
      address: "QA only",
    },
  });
  const otherClinicPatient = await prisma.patient.create({
    data: {
      organizationId: owner.organizationId,
      clinicId: otherClinic.id,
      fullName: "QA Other Clinic Patient",
      phone: `other-clinic-${suffix}`,
    },
  });
  const otherOrganization = await prisma.organization.create({
    data: {
      name: `QA File Tenant ${suffix}`,
    },
  });
  const otherOrganizationClinic = await prisma.clinic.create({
    data: {
      organizationId: otherOrganization.id,
      name: "QA File Clinic",
      city: "QA",
      address: "QA only",
    },
  });
  const otherOrganizationUser = await prisma.user.create({
    data: {
      organizationId: otherOrganization.id,
      email: `qa-file-${suffix}@example.test`,
      fullName: "QA File Owner",
      passwordHash: "not-used",
      role: "OWNER",
    },
  });
  const otherOrganizationPatient = await prisma.patient.create({
    data: {
      organizationId: otherOrganization.id,
      clinicId: otherOrganizationClinic.id,
      fullName: "QA Other Organization Patient",
      phone: `other-org-${suffix}`,
    },
  });

  const files = [];
  files.push(await createStoredFile(owner, patient, "NOT_SCANNED", "owner"));
  files.push(await createStoredFile(owner, patient, "CLEAN", "patient-clean"));
  files.push(await createStoredFile(owner, sameEmailPatient, "CLEAN", "same-email"));
  files.push(
    await createStoredFile(
      otherOrganizationUser,
      otherOrganizationPatient,
      "CLEAN",
      "other-organization",
    ),
  );
  files.push(await createStoredFile(owner, otherClinicPatient, "CLEAN", "other-clinic"));
  files.push(await createStoredFile(owner, patient, "QUARANTINED", "quarantined"));
  files.push(await createStoredFile(owner, patient, "INFECTED", "infected"));

  const picture = { extension: "png", mimeType: "image/png" };
  files.push(await createStoredFile(owner, patient, "NOT_SCANNED", "unchecked-picture", picture));
  files.push(await createStoredFile(owner, patient, "QUARANTINED", "quarantined-picture", picture));
  files.push(await createStoredFile(owner, patient, "INFECTED", "infected-picture", picture));
  files.push(await createStoredFile(owner, otherClinicPatient, "NOT_SCANNED", "other-clinic-picture", picture));
  files.push(await createStoredFile(owner, patient, "NOT_SCANNED", "disguised", { extension: "png", mimeType: "text/html" }));

  return {
    uncheckedPicture: files[7],
    quarantinedPicture: files[8],
    infectedPicture: files[9],
    otherClinicPicture: files[10],
    disguisedFile: files[11],
    ownerFile: files[0],
    patientFile: files[1],
    sameEmailFile: files[2],
    otherOrganizationFile: files[3],
    otherClinicFile: files[4],
    quarantinedFile: files[5],
    infectedFile: files[6],
    files,
    patientIds: [
      sameEmailPatient.id,
      otherClinicPatient.id,
      otherOrganizationPatient.id,
    ],
    otherClinicId: otherClinic.id,
    otherOrganizationClinicId: otherOrganizationClinic.id,
    otherOrganizationId: otherOrganization.id,
    otherOrganizationUserId: otherOrganizationUser.id,
  };
}

async function createStoredFile(uploader, patient, virusScanStatus, label, { extension, mimeType } = { extension: "txt", mimeType: "text/plain" }) {
  const fileId = randomUUID();
  const body = `patient-file protected smoke ${label} ${new Date().toISOString()}\n`;
  const bytes = Buffer.from(body, "utf8");
  const storageKey = `patient-files/${patient.organizationId}/${patient.id}/${fileId}.${extension}`;
  const storageRelativePath = storageKey.replace(/^patient-files\//, "");
  const absolutePath = path.join(storageRoot, storageRelativePath);

  await mkdir(path.dirname(absolutePath), { recursive: true });
  await writeFile(absolutePath, bytes, { flag: "wx" });

  await prisma.patientFile.create({
    data: {
      id: fileId,
      organizationId: patient.organizationId,
      clinicId: patient.clinicId,
      patientId: patient.id,
      uploadedById: uploader.id,
      category: "QA_PROTECTED_ROUTE",
      title: `QA protected patient file ${label}`,
      fileName: `${fileId}.${extension}`,
      mimeType,
      url: `/patient-files/${fileId}`,
      sizeBytes: bytes.byteLength,
      sourceType: "LOCAL_UPLOAD",
      sourceId: storageKey,
      storageProvider: "local",
      storageKey,
      checksumSha256: createHash("sha256").update(bytes).digest("hex"),
      virusScanStatus,
      notes: "Localhost-only protected route smoke fixture.",
    },
  });

  return {
    absolutePath,
    body,
    fileId,
  };
}

async function cleanupFixture(fixture) {
  await prisma.auditLog.deleteMany({
    where: {
      entityType: "PatientFile",
      entityId: {
        in: fixture.files.map((file) => file.fileId),
      },
    },
  });
  await prisma.patientFile.deleteMany({
    where: {
      id: {
        in: fixture.files.map((file) => file.fileId),
      },
    },
  });
  await prisma.patient.deleteMany({
    where: {
      id: {
        in: fixture.patientIds,
      },
    },
  });
  await prisma.clinic.delete({
    where: {
      id: fixture.otherClinicId,
    },
  });
  await prisma.user.delete({
    where: {
      id: fixture.otherOrganizationUserId,
    },
  });
  await prisma.clinic.delete({
    where: {
      id: fixture.otherOrganizationClinicId,
    },
  });
  await prisma.organization.delete({
    where: {
      id: fixture.otherOrganizationId,
    },
  });
  await Promise.all(
    fixture.files.map((file) => unlink(file.absolutePath).catch(() => {})),
  );
}

async function assertReadable(cookie, fixture, label) {
  const response = await fetch(`${baseUrl}/patient-files/${fixture.fileId}`, {
    headers: {
      cookie,
    },
  });
  const text = await response.text();

  if (response.status !== 200 || text !== fixture.body) {
    throw new Error(`${label} fetch failed: HTTP ${response.status}`);
  }

  if (response.headers.get("x-content-type-options") !== "nosniff") {
    throw new Error(`${label} response missing nosniff header`);
  }

  console.log(`ok ${label} fetch`);
}

async function assertDenied(cookie, fixture, label, statuses = [401, 403, 404, 423]) {
  const response = await fetch(`${baseUrl}/patient-files/${fixture.fileId}`, {
    headers: {
      cookie,
    },
    redirect: "manual",
  });

  if (!statuses.includes(response.status)) {
    throw new Error(`${label} returned ${response.status}`);
  }

  console.log(`ok denied ${label} ${response.status}`);
}

async function assertUnauthenticatedDenied(fixture) {
  const response = await fetch(`${baseUrl}/patient-files/${fixture.fileId}`, {
    redirect: "manual",
  });

  if (response.status !== 401) {
    throw new Error(`unauthenticated patient file fetch returned ${response.status}`);
  }

  console.log(`ok unauthenticated patient file denied ${response.status}`);
}

async function assertAuditWritten(fixture) {
  const audit = await prisma.auditLog.findFirst({
    where: {
      entityType: "PatientFile",
      entityId: fixture.fileId,
      action: "patient_file.viewed",
    },
  });

  if (!audit) {
    throw new Error("patient file view audit log was not written");
  }

  console.log("ok patient file view audit");
}

main()
  .catch((error) => {
    console.error(error);
    process.exitCode = 1;
  })
  .finally(async () => {
    await prisma.$disconnect();
  });
