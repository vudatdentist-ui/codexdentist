import { randomUUID } from "node:crypto";
import type { Prisma, PrismaClient } from "@prisma/client";

type SqlExecutor = Pick<
  PrismaClient,
  "$executeRawUnsafe" | "$queryRawUnsafe"
> | Prisma.TransactionClient;

// Prisma reads TIMESTAMP without timezone as UTC. Never use session-local defaults.

export type IntegrationConnectionRecord = {
  id: string;
  organizationId: string;
  clinicId: string | null;
  provider: string;
  status: string;
  capabilities: unknown;
  secretRef: string | null;
  metadata: unknown;
  lastVerifiedAt: Date | null;
  createdAt: Date;
  updatedAt: Date;
};

export async function upsertIntegrationConnection(
  db: SqlExecutor,
  input: {
    organizationId: string;
    clinicId?: string | null;
    provider: string;
    status?: "ACTIVE" | "DISABLED" | "ERROR";
    capabilities?: Record<string, unknown>;
    secretRef?: string | null;
    metadata?: Record<string, unknown>;
    lastVerifiedAt?: Date | null;
  },
) {
  const provider = requiredToken(input.provider, "provider");
  const clinicId = input.clinicId ?? null;
  await assertClinicScope(db, input.organizationId, clinicId);

  const existing = await db.$queryRawUnsafe<IntegrationConnectionRecord[]>(
    `SELECT * FROM "IntegrationConnection"
     WHERE "organizationId" = $1 AND "provider" = $2
       AND "clinicId" IS NOT DISTINCT FROM $3
     LIMIT 1`,
    input.organizationId,
    provider,
    clinicId,
  );

  if (existing[0]) {
    const updated = await db.$queryRawUnsafe<IntegrationConnectionRecord[]>(
      `UPDATE "IntegrationConnection"
       SET "status" = $2,
           "capabilities" = $3::jsonb,
           "secretRef" = $4,
           "metadata" = $5::jsonb,
           "lastVerifiedAt" = $6,
           "updatedAt" = (CURRENT_TIMESTAMP AT TIME ZONE 'UTC')
       WHERE "id" = $1
       RETURNING *`,
      existing[0].id,
      input.status ?? existing[0].status,
      json(input.capabilities ?? asRecord(existing[0].capabilities)),
      input.secretRef === undefined ? existing[0].secretRef : input.secretRef,
      json(input.metadata ?? asRecord(existing[0].metadata)),
      input.lastVerifiedAt === undefined
        ? existing[0].lastVerifiedAt
        : input.lastVerifiedAt,
    );
    return updated[0]!;
  }

  const rows = await db.$queryRawUnsafe<IntegrationConnectionRecord[]>(
    `INSERT INTO "IntegrationConnection"
      ("id", "organizationId", "clinicId", "provider", "status", "capabilities", "secretRef", "metadata", "lastVerifiedAt", "createdAt", "updatedAt")
     VALUES ($1, $2, $3, $4, $5, $6::jsonb, $7, $8::jsonb, $9,
             (CURRENT_TIMESTAMP AT TIME ZONE 'UTC'), (CURRENT_TIMESTAMP AT TIME ZONE 'UTC'))
     RETURNING *`,
    randomUUID(),
    input.organizationId,
    clinicId,
    provider,
    input.status ?? "ACTIVE",
    json(input.capabilities ?? {}),
    input.secretRef ?? null,
    json(input.metadata ?? {}),
    input.lastVerifiedAt ?? null,
  );
  return rows[0]!;
}

export class IntegrationScopeError extends Error {
  constructor(public readonly code: string) {
    super(code);
    this.name = "IntegrationScopeError";
  }
}

async function assertClinicScope(
  db: SqlExecutor,
  organizationId: string,
  clinicId: string | null,
) {
  if (!clinicId) return;
  const rows = await db.$queryRawUnsafe<Array<{ id: string }>>(
    `SELECT "id" FROM "Clinic" WHERE "id" = $1 AND "organizationId" = $2 LIMIT 1`,
    clinicId,
    organizationId,
  );
  if (!rows[0]) throw new IntegrationScopeError("integration-tenant-mismatch");
}

function requiredToken(value: string, label: string) {
  const normalized = value.trim();
  if (!normalized) throw new IntegrationScopeError(`integration-${label}-missing`);
  return normalized;
}

function json(value: unknown) {
  return JSON.stringify(value ?? {});
}

function asRecord(value: unknown): Record<string, unknown> {
  return value && typeof value === "object" && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : {};
}
