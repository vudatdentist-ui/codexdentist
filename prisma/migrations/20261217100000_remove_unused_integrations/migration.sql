-- Remove unused third-party integration tables (ImagingStudy, ExternalReference,
-- IntegrationInbox, IntegrationOutbox, AiRun) and non-bank-transfer integration
-- connection/credential rows in explicit dependency order.

-- 1. Drop ImagingStudy constraints, indexes, and table (must precede deleting IntegrationConnection rows).
ALTER TABLE "ImagingStudy"
  DROP CONSTRAINT IF EXISTS "ImagingStudy_patientId_clinicId_organizationId_fkey",
  DROP CONSTRAINT IF EXISTS "ImagingStudy_clinicId_organizationId_fkey",
  DROP CONSTRAINT IF EXISTS "ImagingStudy_connectionId_restrict_fkey",
  DROP CONSTRAINT IF EXISTS "ImagingStudy_connectionId_fkey",
  DROP CONSTRAINT IF EXISTS "ImagingStudy_patientId_restrict_fkey",
  DROP CONSTRAINT IF EXISTS "ImagingStudy_clinicId_restrict_fkey",
  DROP CONSTRAINT IF EXISTS "ImagingStudy_organizationId_restrict_fkey",
  DROP CONSTRAINT IF EXISTS "ImagingStudy_createdById_fkey",
  DROP CONSTRAINT IF EXISTS "ImagingStudy_patientId_fkey",
  DROP CONSTRAINT IF EXISTS "ImagingStudy_clinicId_fkey",
  DROP CONSTRAINT IF EXISTS "ImagingStudy_organizationId_fkey";

DROP INDEX IF EXISTS "ImagingStudy_org_connection_external_key";
DROP INDEX IF EXISTS "ImagingStudy_org_clinic_patient_date_idx";
DROP INDEX IF EXISTS "ImagingStudy_patient_created_idx";
DROP INDEX IF EXISTS "ImagingStudy_connection_external_patient_idx";

DROP TABLE IF EXISTS "ImagingStudy";

-- 2. Drop ExternalReference constraints, indexes, and table.
ALTER TABLE "ExternalReference"
  DROP CONSTRAINT IF EXISTS "ExternalReference_connectionId_fkey",
  DROP CONSTRAINT IF EXISTS "ExternalReference_clinicId_fkey",
  DROP CONSTRAINT IF EXISTS "ExternalReference_organizationId_fkey";

DROP INDEX IF EXISTS "ExternalReference_external_key";
DROP INDEX IF EXISTS "ExternalReference_internal_key";
DROP INDEX IF EXISTS "ExternalReference_internal_lookup_idx";

DROP TABLE IF EXISTS "ExternalReference";

-- 3. Drop IntegrationInbox constraints, indexes, and table.
ALTER TABLE "IntegrationInbox"
  DROP CONSTRAINT IF EXISTS "IntegrationInbox_connectionId_fkey",
  DROP CONSTRAINT IF EXISTS "IntegrationInbox_clinicId_fkey",
  DROP CONSTRAINT IF EXISTS "IntegrationInbox_organizationId_fkey",
  DROP CONSTRAINT IF EXISTS "IntegrationInbox_status_check",
  DROP CONSTRAINT IF EXISTS "IntegrationInbox_attempts_check";

DROP INDEX IF EXISTS "IntegrationInbox_event_key";
DROP INDEX IF EXISTS "IntegrationInbox_dispatch_idx";
DROP INDEX IF EXISTS "IntegrationInbox_org_created_idx";

DROP TABLE IF EXISTS "IntegrationInbox";

-- 4. Drop IntegrationOutbox constraints, indexes, and table.
ALTER TABLE "IntegrationOutbox"
  DROP CONSTRAINT IF EXISTS "IntegrationOutbox_clinicId_fkey",
  DROP CONSTRAINT IF EXISTS "IntegrationOutbox_organizationId_fkey",
  DROP CONSTRAINT IF EXISTS "IntegrationOutbox_status_check",
  DROP CONSTRAINT IF EXISTS "IntegrationOutbox_attempts_check";

DROP INDEX IF EXISTS "IntegrationOutbox_dedupe_key";
DROP INDEX IF EXISTS "IntegrationOutbox_dispatch_idx";
DROP INDEX IF EXISTS "IntegrationOutbox_org_created_idx";

DROP TABLE IF EXISTS "IntegrationOutbox";

-- 5. Drop AiRun constraints, indexes, and table.
ALTER TABLE "AiRun"
  DROP CONSTRAINT IF EXISTS "AiRun_actorId_fkey",
  DROP CONSTRAINT IF EXISTS "AiRun_clinicId_fkey",
  DROP CONSTRAINT IF EXISTS "AiRun_organizationId_fkey";

DROP INDEX IF EXISTS "AiRun_organizationId_module_createdAt_idx";
DROP INDEX IF EXISTS "AiRun_clinicId_createdAt_idx";
DROP INDEX IF EXISTS "AiRun_actorId_createdAt_idx";
DROP INDEX IF EXISTS "AiRun_status_createdAt_idx";

DROP TABLE IF EXISTS "AiRun";

-- 6. Remove credentials and connections for all removed providers, keeping only 'bank-transfer'.
DELETE FROM "IntegrationCredential"
WHERE "connectionId" IN (
  SELECT "id"
  FROM "IntegrationConnection"
  WHERE "provider" <> 'bank-transfer'
);

DELETE FROM "IntegrationConnection"
WHERE "provider" <> 'bank-transfer';
