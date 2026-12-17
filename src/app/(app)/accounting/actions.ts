"use server";
import { accessibleClinicIds as allowedClinicIds } from "@/lib/tenant-scope";

import { reportApplicationError } from "@/lib/error-reporting";

import type { Prisma } from "@prisma/client";
import { randomUUID } from "node:crypto";
import { revalidatePath } from "next/cache";
import { redirect } from "next/navigation";
import { requireViewSession } from "@/lib/auth";
import { hasAnyRole } from "@/lib/permissions";
import {
  databaseActorId,
  optionalString,
  parseDateInVietnam,
  parseMoney,
  requiredString,
} from "@/lib/form-validation";
import { ensureAccountingCategories } from "@/lib/accounting";
import {
  isUploadedPatientFile,
  storeAccountingUpload,
} from "@/lib/patient-file-storage";
import type { AppRole } from "@/lib/permissions";
import { prisma } from "@/lib/prisma";
import type { AppSession } from "@/lib/session";

const mutableAccountingRoles: AppRole[] = ["OWNER", "AREA_MANAGER", "CLINIC_MANAGER"];
const accountingKinds = ["INCOME", "EXPENSE", "TRANSFER"] as const;
const maxAccountingAttachmentBytes = 15 * 1024 * 1024;

export async function createAccountingEntryAction(formData: FormData) {
  const session = await requireViewSession("accounting");

  if (!canWriteAccounting(session)) {
    redirect("/accounting?notice=accounting-denied");
  }

  await ensureAccountingCategories(session.organizationId);

  const clinicId = optionalString(formData.get("clinicId"));
  const categoryId = requiredString(formData.get("categoryId"));
  const kind = normalizeKind(formData.get("kind"));
  const amount = parseMoney(formData.get("amount"));
  const occurredAt = parseDateInVietnam(formData.get("occurredAt"));
  const vendor = optionalString(formData.get("vendor"));
  const description = requiredString(formData.get("description"));
  const paymentMethod = optionalString(formData.get("paymentMethod"));
  const reference = optionalString(formData.get("reference"));
  const attachment = formData.get("attachment");
  const hasAttachment = isUploadedPatientFile(attachment);

  if (!categoryId || !kind || amount === null || !description || occurredAt === "invalid" || !occurredAt) {
    redirect("/accounting?notice=accounting-missing");
  }

  if (hasAttachment && (!attachment.type.startsWith("image/") || attachment.type === "image/svg+xml")) {
    redirect("/accounting?notice=accounting-attachment-type");
  }

  if (hasAttachment && attachment.size > maxAccountingAttachmentBytes) {
    redirect("/accounting?notice=accounting-attachment-large");
  }

  if (clinicId && !allowedClinicIds(session).includes(clinicId)) {
    redirect("/accounting?notice=accounting-denied");
  }

  try {
    const category = await prisma.accountingCategory.findFirst({
      where: {
        id: categoryId,
        organizationId: session.organizationId,
        active: true,
      },
      select: {
        id: true,
        kind: true,
      },
    });

    if (!category) {
      redirect("/accounting?notice=accounting-missing");
    }

    if (category.kind !== kind) {
      redirect("/accounting?notice=accounting-kind-mismatch");
    }

    const entryId = randomUUID();
    const storedAttachment = hasAttachment
      ? await storeAccountingUpload({
          file: attachment,
          organizationId: session.organizationId,
          entryId,
        })
      : null;

    const entry = await prisma.accountingEntry.create({
      data: {
        id: entryId,
        organizationId: session.organizationId,
        clinicId,
        categoryId: category.id,
        kind,
        amount,
        occurredAt,
        vendor,
        description,
        paymentMethod,
        reference,
        attachmentFileName: storedAttachment?.fileName ?? null,
        attachmentMimeType: storedAttachment?.mimeType ?? null,
        attachmentSizeBytes: storedAttachment?.sizeBytes ?? null,
        attachmentStorageProvider: storedAttachment?.storageProvider ?? null,
        attachmentStorageKey: storedAttachment?.storageKey ?? null,
        attachmentThumbnailMimeType: storedAttachment?.thumbnail?.mimeType ?? null,
        attachmentThumbnailStorageKey: storedAttachment?.thumbnail?.storageKey ?? null,
        sourceType: "manual",
        createdById: session.userId,
      },
      select: {
        id: true,
      },
    });

    await prisma.auditLog.create({
      data: {
        organizationId: session.organizationId,
        actorId: databaseActorId(session.userId),
        action: "accounting.entry_created",
        entityType: "AccountingEntry",
        entityId: entry.id,
        metadata: {
          clinicId,
          categoryId,
          kind,
          amount,
          attachmentSizeBytes: storedAttachment?.sizeBytes ?? null,
          hasAttachment: Boolean(storedAttachment),
        } as Prisma.InputJsonValue,
      },
    });
  } catch (error) {
    reportApplicationError("app/(app)/accounting/actions", error);
    if (isNextRedirect(error)) {
      throw error;
    }

    redirect("/accounting?notice=accounting-database");
  }

  revalidatePath("/accounting");
  redirect("/accounting?notice=accounting-entry-created");
}

export async function updateAccountingBudgetTargetAction(formData: FormData) {
  const session = await requireViewSession("accounting");

  if (!canWriteAccounting(session)) {
    redirect("/accounting?notice=accounting-denied");
  }

  await ensureAccountingCategories(session.organizationId);

  const clinicId = optionalString(formData.get("clinicId"));
  const categoryId = requiredString(formData.get("categoryId"));
  const periodMonth = requiredString(formData.get("periodMonth"));
  const targetPercent = parsePercent(formData.get("targetPercent"));
  const warningPercent = parseOptionalPercent(formData.get("warningPercent"));

  if (!categoryId || !/^\d{4}-\d{2}$/.test(periodMonth) || targetPercent === null || warningPercent === false) {
    redirect("/accounting?notice=accounting-missing");
  }

  if (clinicId && !allowedClinicIds(session).includes(clinicId)) {
    redirect("/accounting?notice=accounting-denied");
  }

  try {
    const category = await prisma.accountingCategory.findFirst({
      where: {
        id: categoryId,
        organizationId: session.organizationId,
        active: true,
      },
      select: {
        id: true,
      },
    });

    if (!category) {
      redirect("/accounting?notice=accounting-missing");
    }

    const existing = await prisma.accountingBudgetTarget.findFirst({
      where: {
        organizationId: session.organizationId,
        clinicId,
        categoryId: category.id,
        periodMonth,
      },
      select: {
        id: true,
      },
    });

    const target = existing
      ? await prisma.accountingBudgetTarget.update({
          where: {
            id: existing.id,
          },
          data: {
            targetPercent,
            warningPercent,
          },
          select: {
            id: true,
          },
        })
      : await prisma.accountingBudgetTarget.create({
          data: {
            organizationId: session.organizationId,
            clinicId,
            categoryId: category.id,
            periodMonth,
            targetPercent,
            warningPercent,
          },
          select: {
            id: true,
          },
        });

    await prisma.auditLog.create({
      data: {
        organizationId: session.organizationId,
        actorId: databaseActorId(session.userId),
        action: "accounting.budget_target_updated",
        entityType: "AccountingBudgetTarget",
        entityId: target.id,
        metadata: {
          clinicId,
          categoryId,
          periodMonth,
          targetPercent,
          warningPercent,
        } as Prisma.InputJsonValue,
      },
    });
  } catch (error) {
    reportApplicationError("app/(app)/accounting/actions", error);
    if (isNextRedirect(error)) {
      throw error;
    }

    redirect("/accounting?notice=accounting-database");
  }

  revalidatePath("/accounting");
  redirect("/accounting?notice=accounting-budget-updated");
}

function normalizeKind(value: FormDataEntryValue | null) {
  const kind = String(value ?? "").toUpperCase();

  return accountingKinds.find((candidate) => candidate === kind) ?? null;
}

function parsePercent(value: FormDataEntryValue | null) {
  const parsed = Number(String(value ?? "").replace(",", "."));

  return Number.isFinite(parsed) && parsed >= 0 && parsed <= 100 ? parsed : null;
}

function parseOptionalPercent(value: FormDataEntryValue | null) {
  if (!String(value ?? "").trim()) {
    return null;
  }

  return parsePercent(value) ?? false;
}

function canWriteAccounting(session: AppSession) {
  return hasAnyRole(session, mutableAccountingRoles);
}

function isNextRedirect(error: unknown) {
  return (
    typeof error === "object" &&
    error !== null &&
    "digest" in error &&
    String((error as { digest?: unknown }).digest).startsWith("NEXT_REDIRECT")
  );
}
