BEGIN;
SET LOCAL search_path = pg_catalog, public;
SET LOCAL check_function_bodies = false;

CREATE TYPE public."AppointmentStatus" AS ENUM (
    'REQUESTED',
    'CONFIRMED',
    'ARRIVED',
    'IN_CHAIR',
    'COMPLETED',
    'CANCELLED',
    'NO_SHOW'
);

CREATE TYPE public."AssetStatus" AS ENUM (
    'ACTIVE',
    'MAINTENANCE',
    'RETIRED',
    'LOST'
);

CREATE TYPE public."CompensationAccrualStatus" AS ENUM (
    'EARNED',
    'APPROVED',
    'PAID',
    'VOID'
);

CREATE TYPE public."ConsentStatus" AS ENUM (
    'GRANTED',
    'REVOKED',
    'EXPIRED'
);

CREATE TYPE public."CrmActivityType" AS ENUM (
    'CALL',
    'ZALO',
    'SMS',
    'EMAIL',
    'NOTE',
    'TASK',
    'VISIT',
    'FOLLOW_UP'
);

CREATE TYPE public."FormTemplateType" AS ENUM (
    'CONSENT',
    'INTAKE',
    'MEDICAL_HISTORY',
    'POST_OP',
    'FINANCIAL_POLICY',
    'CUSTOM'
);

CREATE TYPE public."InventoryMovementType" AS ENUM (
    'PURCHASE',
    'TRANSFER_IN',
    'TRANSFER_OUT',
    'CONSUMPTION',
    'ADJUSTMENT',
    'WASTE',
    'RETURN'
);

CREATE TYPE public."InvoiceStatus" AS ENUM (
    'DRAFT',
    'OPEN',
    'PARTIAL',
    'PAID',
    'OVERDUE',
    'VOID'
);

CREATE TYPE public."LeadStatus" AS ENUM (
    'NEW',
    'CONTACTED',
    'CONSULT_BOOKED',
    'VISITED',
    'CONVERTED',
    'LOST',
    'RECALL'
);

CREATE TYPE public."LearningContentType" AS ENUM (
    'BOOK',
    'ARTICLE',
    'VIDEO',
    'COURSE',
    'CHECKLIST',
    'POLICY'
);

CREATE TYPE public."LearningEnrollmentStatus" AS ENUM (
    'ASSIGNED',
    'IN_PROGRESS',
    'COMPLETED',
    'EXPIRED'
);

CREATE TYPE public."LeaveStatus" AS ENUM (
    'REQUESTED',
    'APPROVED',
    'REJECTED',
    'CANCELLED'
);

CREATE TYPE public."MobileAppType" AS ENUM (
    'PATIENT',
    'STAFF'
);

CREATE TYPE public."MobilePlatform" AS ENUM (
    'IOS',
    'ANDROID',
    'WEB'
);

CREATE TYPE public."NotificationChannel" AS ENUM (
    'EMAIL',
    'SMS',
    'ZALO',
    'PUSH',
    'IN_APP',
    'PHONE'
);

CREATE TYPE public."NotificationStatus" AS ENUM (
    'DRAFT',
    'SCHEDULED',
    'SENT',
    'FAILED',
    'CANCELLED',
    'PROCESSING'
);

CREATE TYPE public."OdontogramStage" AS ENUM (
    'INITIAL',
    'EXPECTED',
    'CURRENT'
);

CREATE TYPE public."PatientFormStatus" AS ENUM (
    'DRAFT',
    'SENT',
    'COMPLETED',
    'EXPIRED',
    'VOID'
);

CREATE TYPE public."PayrollStatus" AS ENUM (
    'DRAFT',
    'APPROVED',
    'PAID',
    'VOID'
);

CREATE TYPE public."PostType" AS ENUM (
    'ANNOUNCEMENT',
    'CASE_DISCUSSION',
    'SHIFT_HANDOFF',
    'TRAINING',
    'POLICY'
);

CREATE TYPE public."PrescriptionStatus" AS ENUM (
    'DRAFT',
    'SIGNED',
    'DISPENSED',
    'CANCELLED'
);

CREATE TYPE public."ServiceCatalogStatus" AS ENUM (
    'DRAFT',
    'ACTIVE',
    'RETIRED'
);

CREATE TYPE public."ServiceCompensationPool" AS ENUM (
    'DOCTOR',
    'ASSISTANT'
);

CREATE TYPE public."ServiceCompensationRole" AS ENUM (
    'CONSULTANT',
    'OPERATOR',
    'CLINICAL_SUPPORT',
    'ASSISTANT_PRIMARY',
    'ASSISTANT_SECONDARY'
);

CREATE TYPE public."StaffShiftStatus" AS ENUM (
    'SCHEDULED',
    'CONFIRMED',
    'COMPLETED',
    'CANCELLED'
);

CREATE TYPE public."TreatmentServiceStatus" AS ENUM (
    'PLANNED',
    'IN_PROGRESS',
    'COMPLETED',
    'CANCELLED'
);

CREATE TYPE public."TreatmentStatus" AS ENUM (
    'DRAFT',
    'PRESENTED',
    'ACCEPTED',
    'IN_PROGRESS',
    'COMPLETED',
    'DECLINED'
);

CREATE TYPE public."UserRole" AS ENUM (
    'OWNER',
    'AREA_MANAGER',
    'CLINIC_MANAGER',
    'DENTIST',
    'HYGIENIST',
    'FRONT_DESK',
    'BILLING',
    'PATIENT'
);

CREATE FUNCTION public.assert_billing_owner_scope() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
DECLARE
  clinic_organization_id TEXT;
  patient_organization_id TEXT;
  patient_clinic_id TEXT;
BEGIN
  SELECT "organizationId"
  INTO clinic_organization_id
  FROM "Clinic"
  WHERE id = NEW."clinicId";

  SELECT "organizationId", "clinicId"
  INTO patient_organization_id, patient_clinic_id
  FROM "Patient"
  WHERE id = NEW."patientId";

  IF clinic_organization_id IS DISTINCT FROM NEW."organizationId"
    OR patient_organization_id IS DISTINCT FROM NEW."organizationId"
    OR patient_clinic_id IS DISTINCT FROM NEW."clinicId"
  THEN
    RAISE EXCEPTION 'billing record organization, clinic, and patient scope must match'
      USING ERRCODE = '23514';
  END IF;

  RETURN NEW;
END;
$$;

CREATE FUNCTION public.assert_invoice_item_scope() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
DECLARE
  invoice_organization_id TEXT;
  invoice_clinic_id TEXT;
  invoice_patient_id TEXT;
  service_organization_id TEXT;
  service_clinic_id TEXT;
  service_patient_id TEXT;
BEGIN
  SELECT "organizationId", "clinicId", "patientId"
  INTO invoice_organization_id, invoice_clinic_id, invoice_patient_id
  FROM "Invoice"
  WHERE id = NEW."invoiceId";

  IF invoice_organization_id IS DISTINCT FROM NEW."organizationId"
    OR invoice_clinic_id IS DISTINCT FROM NEW."clinicId"
    OR invoice_patient_id IS DISTINCT FROM NEW."patientId"
  THEN
    RAISE EXCEPTION 'invoice item scope must match its invoice'
      USING ERRCODE = '23514';
  END IF;

  IF NEW."treatmentServiceId" IS NOT NULL THEN
    SELECT "organizationId", "clinicId", "patientId"
    INTO service_organization_id, service_clinic_id, service_patient_id
    FROM "TreatmentService"
    WHERE id = NEW."treatmentServiceId";

    IF service_organization_id IS DISTINCT FROM NEW."organizationId"
      OR service_clinic_id IS DISTINCT FROM NEW."clinicId"
      OR service_patient_id IS DISTINCT FROM NEW."patientId"
    THEN
      RAISE EXCEPTION 'invoice item scope must match its treatment service'
        USING ERRCODE = '23514';
    END IF;
  END IF;

  RETURN NEW;
END;
$$;

CREATE FUNCTION public.assert_patient_portal_user_scope() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
DECLARE
  portal_organization_id TEXT;
  portal_role "UserRole";
  has_patient_assignment BOOLEAN;
BEGIN
  IF NEW."portalUserId" IS NULL THEN
    RETURN NEW;
  END IF;

  SELECT "organizationId", role
  INTO portal_organization_id, portal_role
  FROM "User"
  WHERE id = NEW."portalUserId";

  SELECT EXISTS (
    SELECT 1
    FROM "UserRoleAssignment"
    WHERE "userId" = NEW."portalUserId"
      AND role = 'PATIENT'
      AND active = TRUE
  )
  INTO has_patient_assignment;

  IF portal_organization_id IS DISTINCT FROM NEW."organizationId"
    OR (portal_role IS DISTINCT FROM 'PATIENT' AND NOT has_patient_assignment)
  THEN
    RAISE EXCEPTION 'patient portal user must be an active patient identity in the same organization'
      USING ERRCODE = '23514';
  END IF;

  RETURN NEW;
END;
$$;

CREATE FUNCTION public.assert_receipt_allocation_scope() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
DECLARE
  related_organization_id TEXT;
  related_clinic_id TEXT;
  related_patient_id TEXT;
  related_invoice_id TEXT;
BEGIN
  SELECT "organizationId", "clinicId", "patientId"
  INTO related_organization_id, related_clinic_id, related_patient_id
  FROM "Receipt"
  WHERE id = NEW."receiptId";

  IF related_organization_id IS DISTINCT FROM NEW."organizationId"
    OR related_clinic_id IS DISTINCT FROM NEW."clinicId"
    OR related_patient_id IS DISTINCT FROM NEW."patientId"
  THEN
    RAISE EXCEPTION 'receipt allocation scope must match its receipt'
      USING ERRCODE = '23514';
  END IF;

  IF NEW."invoiceId" IS NOT NULL THEN
    SELECT "organizationId", "clinicId", "patientId"
    INTO related_organization_id, related_clinic_id, related_patient_id
    FROM "Invoice"
    WHERE id = NEW."invoiceId";

    IF related_organization_id IS DISTINCT FROM NEW."organizationId"
      OR related_clinic_id IS DISTINCT FROM NEW."clinicId"
      OR related_patient_id IS DISTINCT FROM NEW."patientId"
    THEN
      RAISE EXCEPTION 'receipt allocation scope must match its invoice'
        USING ERRCODE = '23514';
    END IF;
  END IF;

  IF NEW."invoiceItemId" IS NOT NULL THEN
    SELECT "organizationId", "clinicId", "patientId", "invoiceId"
    INTO related_organization_id, related_clinic_id, related_patient_id, related_invoice_id
    FROM "InvoiceItem"
    WHERE id = NEW."invoiceItemId";

    IF related_organization_id IS DISTINCT FROM NEW."organizationId"
      OR related_clinic_id IS DISTINCT FROM NEW."clinicId"
      OR related_patient_id IS DISTINCT FROM NEW."patientId"
      OR (
        NEW."invoiceId" IS NOT NULL
        AND related_invoice_id IS DISTINCT FROM NEW."invoiceId"
      )
    THEN
      RAISE EXCEPTION 'receipt allocation scope must match its invoice item'
        USING ERRCODE = '23514';
    END IF;
  END IF;

  IF NEW."treatmentServiceId" IS NOT NULL THEN
    SELECT "organizationId", "clinicId", "patientId"
    INTO related_organization_id, related_clinic_id, related_patient_id
    FROM "TreatmentService"
    WHERE id = NEW."treatmentServiceId";

    IF related_organization_id IS DISTINCT FROM NEW."organizationId"
      OR related_clinic_id IS DISTINCT FROM NEW."clinicId"
      OR related_patient_id IS DISTINCT FROM NEW."patientId"
    THEN
      RAISE EXCEPTION 'receipt allocation scope must match its treatment service'
        USING ERRCODE = '23514';
    END IF;
  END IF;

  RETURN NEW;
END;
$$;

SET default_tablespace = '';

SET default_table_access_method = heap;

CREATE TABLE public."AccountingBudgetTarget" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text,
    "categoryId" text NOT NULL,
    "periodMonth" text NOT NULL,
    "targetPercent" numeric(5,2) NOT NULL,
    "warningPercent" numeric(5,2),
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."AccountingCategory" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    code text NOT NULL,
    name text NOT NULL,
    "nameEn" text,
    kind text NOT NULL,
    "targetPercent" numeric(5,2),
    "warningPercent" numeric(5,2),
    "sortOrder" integer DEFAULT 0 NOT NULL,
    active boolean DEFAULT true NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."AccountingEntry" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text,
    "categoryId" text NOT NULL,
    kind text NOT NULL,
    amount numeric(12,2) NOT NULL,
    "occurredAt" timestamp(3) without time zone NOT NULL,
    vendor text,
    description text NOT NULL,
    "paymentMethod" text,
    reference text,
    "sourceType" text DEFAULT 'manual'::text NOT NULL,
    "sourceId" text,
    locked boolean DEFAULT false NOT NULL,
    "createdById" text,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL,
    "attachmentFileName" text,
    "attachmentMimeType" text,
    "attachmentSizeBytes" integer,
    "attachmentStorageProvider" text,
    "attachmentStorageKey" text,
    "attachmentThumbnailMimeType" text,
    "attachmentThumbnailStorageKey" text
);

CREATE TABLE public."Appointment" (
    id text NOT NULL,
    "clinicId" text NOT NULL,
    "patientId" text NOT NULL,
    "providerId" text NOT NULL,
    "chairId" text,
    status public."AppointmentStatus" DEFAULT 'REQUESTED'::public."AppointmentStatus" NOT NULL,
    "startsAt" timestamp(3) without time zone NOT NULL,
    "endsAt" timestamp(3) without time zone NOT NULL,
    reason text NOT NULL,
    source text DEFAULT 'staff'::text NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."AttendanceLog" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text NOT NULL,
    "staffProfileId" text NOT NULL,
    "clockInAt" timestamp(3) without time zone NOT NULL,
    "clockOutAt" timestamp(3) without time zone,
    "outStatus" text,
    source public."MobileAppType" DEFAULT 'STAFF'::public."MobileAppType" NOT NULL,
    note text,
    adjusted boolean DEFAULT false NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."AuditLog" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "actorId" text,
    action text NOT NULL,
    "entityType" text NOT NULL,
    "entityId" text,
    "ipAddress" text,
    metadata jsonb,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL
);

CREATE TABLE public."Chain" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    name text NOT NULL,
    "legalName" text,
    "brandName" text,
    "taxCode" text,
    phone text,
    email text,
    website text,
    specialty text DEFAULT 'DENTAL'::text NOT NULL,
    "primaryColor" text,
    "logoUrl" text,
    active boolean DEFAULT true NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL,
    "ownerId" text
);

CREATE TABLE public."Chair" (
    id text NOT NULL,
    "clinicId" text NOT NULL,
    name text NOT NULL,
    specialty text,
    active boolean DEFAULT true NOT NULL,
    "operationalStatus" text DEFAULT 'READY'::text NOT NULL,
    "operationalStatusUpdatedAt" timestamp(3) without time zone
);

CREATE TABLE public."Clinic" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    name text NOT NULL,
    city text NOT NULL,
    address text NOT NULL,
    phone text,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL,
    active boolean DEFAULT true NOT NULL,
    "chainId" text
);

CREATE TABLE public."ClinicalNote" (
    id text NOT NULL,
    "patientId" text NOT NULL,
    "authorId" text NOT NULL,
    subjective text,
    objective text,
    assessment text,
    plan text,
    "lockedAt" timestamp(3) without time zone,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL,
    prognosis text
);

CREATE TABLE public."CommunicationMessage" (
    id text NOT NULL,
    "threadId" text NOT NULL,
    "senderUserId" text,
    direction text NOT NULL,
    channel public."NotificationChannel" NOT NULL,
    body text NOT NULL,
    attachments text[],
    "externalId" text,
    "sentAt" timestamp(3) without time zone,
    "readAt" timestamp(3) without time zone,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL
);

CREATE TABLE public."CommunicationThread" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text,
    "patientId" text,
    "leadId" text,
    channel public."NotificationChannel" NOT NULL,
    subject text,
    status text DEFAULT 'OPEN'::text NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."CommunityPost" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text,
    "authorId" text NOT NULL,
    type public."PostType" NOT NULL,
    title text NOT NULL,
    body text NOT NULL,
    tags text[],
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."CompensationAccrual" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text NOT NULL,
    "treatmentServiceId" text NOT NULL,
    "progressEventId" text NOT NULL,
    "ruleId" text,
    "payrollRunId" text,
    status public."CompensationAccrualStatus" DEFAULT 'EARNED'::public."CompensationAccrualStatus" NOT NULL,
    "serviceAmount" numeric(12,2) NOT NULL,
    "earnedProgressPercent" numeric(5,2) NOT NULL,
    "doctorPoolAmount" numeric(12,2) DEFAULT 0 NOT NULL,
    "assistantPoolAmount" numeric(12,2) DEFAULT 0 NOT NULL,
    "totalAmount" numeric(12,2) DEFAULT 0 NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL,
    "ruleCode" text,
    "ruleName" text,
    "ruleSnapshot" jsonb,
    "ruleVersion" text
);

CREATE TABLE public."CompensationAccrualLine" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text NOT NULL,
    "accrualId" text NOT NULL,
    "userId" text NOT NULL,
    "payrollLineId" text,
    pool public."ServiceCompensationPool" NOT NULL,
    role public."ServiceCompensationRole" NOT NULL,
    "sharePercent" numeric(5,2) NOT NULL,
    amount numeric(12,2) NOT NULL,
    "resolvedFromFallback" boolean DEFAULT false NOT NULL,
    "sourceRole" public."ServiceCompensationRole",
    note text,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."CrmActivity" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text,
    "patientId" text,
    "leadId" text,
    "campaignId" text,
    "actorId" text,
    type public."CrmActivityType" NOT NULL,
    channel public."NotificationChannel",
    subject text NOT NULL,
    body text,
    "dueAt" timestamp(3) without time zone,
    "completedAt" timestamp(3) without time zone,
    metadata jsonb,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."CrmCampaign" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text,
    code text NOT NULL,
    name text NOT NULL,
    channel public."NotificationChannel" NOT NULL,
    audience text NOT NULL,
    status text DEFAULT 'DRAFT'::text NOT NULL,
    "scheduledAt" timestamp(3) without time zone,
    "startedAt" timestamp(3) without time zone,
    "endedAt" timestamp(3) without time zone,
    "budgetAmount" numeric(12,2),
    metrics jsonb,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."CrmLead" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text,
    "patientId" text,
    "ownerId" text,
    status public."LeadStatus" DEFAULT 'NEW'::public."LeadStatus" NOT NULL,
    source text,
    name text NOT NULL,
    phone text,
    email text,
    "campaignName" text,
    "nextFollowUpAt" timestamp(3) without time zone,
    "convertedAt" timestamp(3) without time zone,
    "lostReason" text,
    note text,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."DocumentSequence" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text,
    "scopeKey" text DEFAULT 'organization'::text NOT NULL,
    type text NOT NULL,
    year integer NOT NULL,
    "currentValue" integer DEFAULT 0 NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."EquipmentAsset" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text,
    code text NOT NULL,
    name text NOT NULL,
    category text NOT NULL,
    "serialNo" text,
    "purchasedAt" timestamp(3) without time zone,
    cost numeric(12,2),
    "warrantyEndsAt" timestamp(3) without time zone,
    status public."AssetStatus" DEFAULT 'ACTIVE'::public."AssetStatus" NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."FormTemplate" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text,
    "createdById" text,
    type public."FormTemplateType" NOT NULL,
    code text NOT NULL,
    name text NOT NULL,
    version text NOT NULL,
    schema jsonb NOT NULL,
    body text,
    "requiresSignature" boolean DEFAULT false NOT NULL,
    active boolean DEFAULT true NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."GlobalDocumentSequence" (
    type text NOT NULL,
    year integer NOT NULL,
    "currentValue" integer NOT NULL
);

CREATE TABLE public."IntegrationConnection" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text,
    provider text NOT NULL,
    status text DEFAULT 'ACTIVE'::text NOT NULL,
    capabilities jsonb DEFAULT '{}'::jsonb NOT NULL,
    "secretRef" text,
    metadata jsonb DEFAULT '{}'::jsonb NOT NULL,
    "lastVerifiedAt" timestamp(3) without time zone,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT "IntegrationConnection_status_check" CHECK ((status = ANY (ARRAY['ACTIVE'::text, 'DISABLED'::text, 'ERROR'::text])))
);

CREATE TABLE public."IntegrationCredential" (
    "connectionId" text NOT NULL,
    "organizationId" text NOT NULL,
    ciphertext text NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT (CURRENT_TIMESTAMP AT TIME ZONE 'UTC'::text) NOT NULL,
    "updatedAt" timestamp(3) without time zone DEFAULT (CURRENT_TIMESTAMP AT TIME ZONE 'UTC'::text) NOT NULL,
    CONSTRAINT "IntegrationCredential_ciphertext_size_check" CHECK (((octet_length(ciphertext) >= 1) AND (octet_length(ciphertext) <= 45000)))
);

CREATE TABLE public."InventoryItem" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text,
    "supplierId" text,
    code text NOT NULL,
    sku text,
    name text NOT NULL,
    category text NOT NULL,
    unit text NOT NULL,
    "minimumStock" numeric(12,2) DEFAULT 0 NOT NULL,
    "onHandQuantity" numeric(12,2) DEFAULT 0 NOT NULL,
    "averageUnitCost" numeric(12,2),
    "lotTracked" boolean DEFAULT false NOT NULL,
    active boolean DEFAULT true NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL,
    "groupId" text
);

CREATE TABLE public."InventoryItemGroup" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    code text NOT NULL,
    name text NOT NULL,
    "sortOrder" integer DEFAULT 0 NOT NULL,
    active boolean DEFAULT true NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."InventoryItemTag" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "itemId" text NOT NULL,
    "tagId" text NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL
);

CREATE TABLE public."InventoryLot" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text,
    "itemId" text NOT NULL,
    "lotNo" text NOT NULL,
    "expiresAt" timestamp(3) without time zone,
    "receivedAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "quantityOnHand" numeric(12,2) DEFAULT 0 NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."InventoryMovement" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text,
    "itemId" text NOT NULL,
    "lotId" text,
    "performedById" text,
    type public."InventoryMovementType" NOT NULL,
    quantity numeric(12,2) NOT NULL,
    "unitCost" numeric(12,2),
    "referenceType" text,
    "referenceId" text,
    note text,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL
);

CREATE TABLE public."InventorySupplier" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    code text NOT NULL,
    name text NOT NULL,
    "taxCode" text,
    phone text,
    email text,
    address text,
    active boolean DEFAULT true NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."InventoryTag" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    code text NOT NULL,
    name text NOT NULL,
    color text,
    "sortOrder" integer DEFAULT 0 NOT NULL,
    active boolean DEFAULT true NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."Invoice" (
    id text NOT NULL,
    "clinicId" text NOT NULL,
    "patientId" text NOT NULL,
    "invoiceNo" text NOT NULL,
    status public."InvoiceStatus" DEFAULT 'OPEN'::public."InvoiceStatus" NOT NULL,
    amount numeric(12,2) NOT NULL,
    "paidAmount" numeric(12,2) NOT NULL,
    "dueDate" timestamp(3) without time zone NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL,
    "organizationId" text NOT NULL,
    CONSTRAINT "Invoice_amount_nonnegative_check" CHECK ((amount >= (0)::numeric)),
    CONSTRAINT "Invoice_paidAmount_range_check" CHECK ((("paidAmount" >= (0)::numeric) AND ("paidAmount" <= amount)))
);

CREATE TABLE public."InvoiceItem" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text NOT NULL,
    "patientId" text NOT NULL,
    "invoiceId" text NOT NULL,
    "treatmentServiceId" text,
    description text NOT NULL,
    quantity numeric(8,2) DEFAULT 1 NOT NULL,
    "unitPrice" numeric(12,2) NOT NULL,
    amount numeric(12,2) NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL,
    CONSTRAINT "InvoiceItem_money_check" CHECK (((quantity > (0)::numeric) AND ("unitPrice" >= (0)::numeric) AND (amount >= (0)::numeric)))
);

CREATE TABLE public."JourneyComment" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text NOT NULL,
    "patientId" text NOT NULL,
    "authorId" text,
    body text NOT NULL,
    "attachmentUrl" text,
    "attachmentName" text,
    "attachmentMime" text,
    "patientFileId" text,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."JourneyCommentAttachment" (
    id text NOT NULL,
    "commentId" text NOT NULL,
    "patientFileId" text,
    url text NOT NULL,
    name text,
    "mimeType" text,
    "sortOrder" integer DEFAULT 0 NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "fileKind" text,
    "sizeBytes" integer,
    "previewUrl" text,
    "thumbnailUrl" text
);

CREATE TABLE public."LabCase" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text NOT NULL,
    "patientId" text NOT NULL,
    "treatmentServiceId" text,
    "caseNo" text NOT NULL,
    title text NOT NULL,
    "laboratoryName" text,
    "workType" text NOT NULL,
    status text DEFAULT 'DRAFT'::text NOT NULL,
    "dueAt" timestamp(3) without time zone,
    "sentAt" timestamp(3) without time zone,
    "receivedAt" timestamp(3) without time zone,
    notes text,
    "createdById" text,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL
);

CREATE TABLE public."LearningAsset" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text,
    "contentId" text NOT NULL,
    "uploadedById" text,
    kind text NOT NULL,
    title text NOT NULL,
    "fileName" text,
    "mimeType" text,
    url text NOT NULL,
    "sizeBytes" integer,
    "storageProvider" text,
    "storageBucket" text,
    "storageKey" text,
    "checksumSha256" text,
    "previewUrl" text,
    "previewMimeType" text,
    "previewSizeBytes" integer,
    "previewStorageKey" text,
    "thumbnailUrl" text,
    "thumbnailMimeType" text,
    "thumbnailSizeBytes" integer,
    "thumbnailStorageKey" text,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."LearningContent" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text,
    "authorId" text,
    code text NOT NULL,
    type public."LearningContentType" NOT NULL,
    title text NOT NULL,
    summary text,
    body text,
    "mediaUrl" text,
    "durationMinutes" integer,
    "publishedAt" timestamp(3) without time zone,
    active boolean DEFAULT true NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."LearningEnrollment" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text,
    "contentId" text NOT NULL,
    "userId" text NOT NULL,
    "assignedById" text,
    status public."LearningEnrollmentStatus" DEFAULT 'ASSIGNED'::public."LearningEnrollmentStatus" NOT NULL,
    "assignedAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "startedAt" timestamp(3) without time zone,
    "completedAt" timestamp(3) without time zone,
    score numeric(5,2)
);

CREATE TABLE public."LeaveRequest" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text,
    "staffProfileId" text NOT NULL,
    "leaveType" text NOT NULL,
    status public."LeaveStatus" DEFAULT 'REQUESTED'::public."LeaveStatus" NOT NULL,
    "startsAt" timestamp(3) without time zone NOT NULL,
    "endsAt" timestamp(3) without time zone NOT NULL,
    hours numeric(8,2),
    reason text,
    "decisionNote" text,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."MaintenanceTask" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text,
    "assetId" text NOT NULL,
    title text NOT NULL,
    "dueAt" timestamp(3) without time zone NOT NULL,
    "completedAt" timestamp(3) without time zone,
    cost numeric(12,2),
    notes text,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."MedicationCatalogItem" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    code text NOT NULL,
    "genericName" text NOT NULL,
    "brandName" text,
    strength text,
    form text,
    "defaultSig" text,
    "defaultDose" text,
    route text,
    frequency text,
    warnings text[],
    active boolean DEFAULT true NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."MobileDevice" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "userId" text,
    "patientId" text,
    "appType" public."MobileAppType" NOT NULL,
    platform public."MobilePlatform" NOT NULL,
    "deviceId" text NOT NULL,
    "pushToken" text,
    enabled boolean DEFAULT true NOT NULL,
    "lastSeenAt" timestamp(3) without time zone,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."Notification" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text,
    "patientId" text,
    "userId" text,
    "campaignId" text,
    channel public."NotificationChannel" NOT NULL,
    status public."NotificationStatus" DEFAULT 'DRAFT'::public."NotificationStatus" NOT NULL,
    "templateKey" text,
    recipient text NOT NULL,
    subject text,
    body text NOT NULL,
    "scheduledAt" timestamp(3) without time zone,
    "sentAt" timestamp(3) without time zone,
    "failedReason" text,
    metadata jsonb,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."Organization" (
    id text NOT NULL,
    name text NOT NULL,
    "legalName" text,
    "taxCode" text,
    locale text DEFAULT 'vi-VN'::text NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL,
    slug text,
    "primaryDomain" text,
    "isDemo" boolean DEFAULT false NOT NULL,
    "demoExpiresAt" timestamp(3) without time zone,
    "trialEndsAt" timestamp(3) without time zone
);

CREATE TABLE public."PasswordResetToken" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "userId" text NOT NULL,
    "createdById" text,
    "tokenHash" text NOT NULL,
    purpose text DEFAULT 'PASSWORD_RESET'::text NOT NULL,
    "expiresAt" timestamp(3) without time zone NOT NULL,
    "usedAt" timestamp(3) without time zone,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL
);

CREATE TABLE public."Patient" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text NOT NULL,
    "fullName" text NOT NULL,
    "dateOfBirth" timestamp(3) without time zone,
    phone text NOT NULL,
    email text,
    "nationalId" text,
    address text,
    "guardianName" text,
    "medicalAlerts" text[],
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL,
    gender text,
    "visitReason" text,
    "leadSource" text DEFAULT 'WALK_IN'::text NOT NULL,
    "portalUserId" text
);

CREATE TABLE public."PatientConsent" (
    id text NOT NULL,
    "patientId" text NOT NULL,
    status public."ConsentStatus" NOT NULL,
    purpose text NOT NULL,
    channel text NOT NULL,
    "signedAt" timestamp(3) without time zone,
    "expiresAt" timestamp(3) without time zone,
    version text NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL
);

CREATE TABLE public."PatientCreditBalance" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text NOT NULL,
    "patientId" text NOT NULL,
    amount numeric(12,2) DEFAULT 0 NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL,
    CONSTRAINT "PatientCreditBalance_amount_nonnegative_check" CHECK ((amount >= (0)::numeric))
);

CREATE TABLE public."PatientFile" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text NOT NULL,
    "patientId" text NOT NULL,
    "uploadedById" text,
    category text DEFAULT 'CLINICAL_IMAGE'::text NOT NULL,
    title text NOT NULL,
    "fileName" text,
    "mimeType" text,
    url text NOT NULL,
    "sizeBytes" integer,
    "sourceType" text,
    "sourceId" text,
    notes text,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL,
    "checksumSha256" text,
    "storageBucket" text,
    "storageKey" text,
    "storageProvider" text,
    "virusScanStatus" text DEFAULT 'NOT_SCANNED'::text NOT NULL,
    "previewUrl" text,
    "previewMimeType" text,
    "previewSizeBytes" integer,
    "previewStorageKey" text,
    "thumbnailUrl" text,
    "thumbnailMimeType" text,
    "thumbnailSizeBytes" integer,
    "thumbnailStorageKey" text,
    "retentionUntil" timestamp(3) without time zone
);

CREATE TABLE public."PatientFileObjectStage" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text NOT NULL,
    "patientId" text NOT NULL,
    "uploadedById" text,
    "targetPatientFileId" text NOT NULL,
    "committedPatientFileId" text,
    "fileName" text NOT NULL,
    "mimeType" text NOT NULL,
    "sizeBytes" integer NOT NULL,
    "storageProvider" text NOT NULL,
    "storageKey" text NOT NULL,
    "previewStorageKey" text,
    "thumbnailStorageKey" text,
    "checksumSha256" text,
    state text DEFAULT 'STAGED'::text NOT NULL,
    "storedAt" timestamp(3) without time zone,
    "committedAt" timestamp(3) without time zone,
    "gcAfter" timestamp(3) without time zone DEFAULT (CURRENT_TIMESTAMP + '24:00:00'::interval) NOT NULL,
    "lastErrorCode" text,
    "deletedAt" timestamp(3) without time zone,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT "PatientFileObjectStage_sizeBytes_check" CHECK (("sizeBytes" >= 0)),
    CONSTRAINT "PatientFileObjectStage_state_check" CHECK ((state = ANY (ARRAY['STAGED'::text, 'COMMITTED'::text, 'GC_PENDING'::text, 'DELETED'::text])))
);

CREATE TABLE public."PatientFilePurgeManifest" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "storageProvider" text NOT NULL,
    "storageKey" text NOT NULL,
    "previewStorageKey" text,
    "thumbnailStorageKey" text,
    state text DEFAULT 'PENDING'::text NOT NULL,
    "availableAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "lastErrorCode" text,
    "deletedAt" timestamp(3) without time zone,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT "PatientFilePurgeManifest_provider_check" CHECK (("storageProvider" = ANY (ARRAY['local'::text, 'r2'::text]))),
    CONSTRAINT "PatientFilePurgeManifest_state_check" CHECK ((state = ANY (ARRAY['PENDING'::text, 'PROCESSING'::text, 'DELETED'::text])))
);

CREATE TABLE public."PatientForm" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text,
    "patientId" text NOT NULL,
    "templateId" text NOT NULL,
    "requestedById" text,
    "formNo" text NOT NULL,
    status public."PatientFormStatus" DEFAULT 'DRAFT'::public."PatientFormStatus" NOT NULL,
    responses jsonb,
    "signatureUrl" text,
    attachments text[],
    "sentAt" timestamp(3) without time zone,
    "completedAt" timestamp(3) without time zone,
    "expiresAt" timestamp(3) without time zone,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."PatientJourneyState" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text NOT NULL,
    "patientId" text NOT NULL,
    "treatmentGoal" text,
    "treatmentPlan" text,
    "odontogramTeeth" text[],
    "odontogramSnapshot" jsonb,
    "updatedById" text,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."PatientOdontogram" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text NOT NULL,
    "patientId" text NOT NULL,
    "currentSnapshot" jsonb NOT NULL,
    "currentRevision" integer DEFAULT 1 NOT NULL,
    "updatedById" text,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL,
    "initialSnapshot" jsonb NOT NULL,
    "expectedSnapshot" jsonb,
    "initialRevision" integer DEFAULT 1 NOT NULL,
    "expectedRevision" integer DEFAULT 0 NOT NULL,
    "initialUpdatedAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "expectedUpdatedAt" timestamp(3) without time zone,
    "currentUpdatedAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT "PatientOdontogram_revision_ranges_check" CHECK ((("initialRevision" >= 1) AND ("expectedRevision" >= 0) AND ("currentRevision" >= 1) AND ((("expectedSnapshot" IS NULL) AND ("expectedRevision" = 0)) OR (("expectedSnapshot" IS NOT NULL) AND ("expectedRevision" >= 1)))))
);

CREATE TABLE public."PatientOdontogramRevision" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text NOT NULL,
    "patientId" text NOT NULL,
    "odontogramId" text NOT NULL,
    revision integer NOT NULL,
    snapshot jsonb NOT NULL,
    "createdById" text,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    stage public."OdontogramStage" DEFAULT 'CURRENT'::public."OdontogramStage" NOT NULL
);

CREATE TABLE public."Payment" (
    id text NOT NULL,
    "invoiceId" text NOT NULL,
    amount numeric(12,2) NOT NULL,
    method text NOT NULL,
    reference text,
    "paidAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    CONSTRAINT "Payment_amount_nonzero_check" CHECK ((amount <> (0)::numeric))
);

CREATE TABLE public."PaymentPlan" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text NOT NULL,
    "patientId" text NOT NULL,
    "createdById" text,
    "planNo" text NOT NULL,
    status text DEFAULT 'ACTIVE'::text NOT NULL,
    "totalAmount" numeric(12,2) NOT NULL,
    note text,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."PaymentPlanInstallment" (
    id text NOT NULL,
    "paymentPlanId" text NOT NULL,
    sequence integer NOT NULL,
    amount numeric(12,2) NOT NULL,
    "dueAt" timestamp(3) without time zone NOT NULL,
    status text DEFAULT 'SCHEDULED'::text NOT NULL,
    "paidAt" timestamp(3) without time zone,
    "notificationId" text,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."PayrollLine" (
    id text NOT NULL,
    "payrollRunId" text NOT NULL,
    "staffProfileId" text NOT NULL,
    "employeeCode" text NOT NULL,
    "baseAmount" numeric(12,2) DEFAULT 0 NOT NULL,
    "commissionAmount" numeric(12,2) DEFAULT 0 NOT NULL,
    "bonusAmount" numeric(12,2) DEFAULT 0 NOT NULL,
    "deductionAmount" numeric(12,2) DEFAULT 0 NOT NULL,
    "netAmount" numeric(12,2) DEFAULT 0 NOT NULL,
    metrics jsonb,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."PayrollPolicy" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text,
    "scopeKey" text NOT NULL,
    name text NOT NULL,
    "includeBaseSalary" boolean DEFAULT true NOT NULL,
    "standardWorkdays" integer DEFAULT 26 NOT NULL,
    "taxPercent" numeric(5,2) DEFAULT 0 NOT NULL,
    "insurancePercent" numeric(5,2) DEFAULT 0 NOT NULL,
    "otherDeductionAmount" numeric(12,2) DEFAULT 0 NOT NULL,
    active boolean DEFAULT true NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL,
    "roleOverrides" jsonb,
    "staffOverrides" jsonb
);

CREATE TABLE public."PayrollRun" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text,
    status public."PayrollStatus" DEFAULT 'DRAFT'::public."PayrollStatus" NOT NULL,
    "periodStart" timestamp(3) without time zone NOT NULL,
    "periodEnd" timestamp(3) without time zone NOT NULL,
    "grossAmount" numeric(12,2) DEFAULT 0 NOT NULL,
    "deductionAmount" numeric(12,2) DEFAULT 0 NOT NULL,
    "netAmount" numeric(12,2) DEFAULT 0 NOT NULL,
    "generatedAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "approvedAt" timestamp(3) without time zone,
    "paidAt" timestamp(3) without time zone,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."PostComment" (
    id text NOT NULL,
    "postId" text NOT NULL,
    "authorId" text NOT NULL,
    body text NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL
);

CREATE TABLE public."Prescription" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text NOT NULL,
    "patientId" text NOT NULL,
    "prescriberId" text NOT NULL,
    "prescriptionNo" text NOT NULL,
    status public."PrescriptionStatus" DEFAULT 'DRAFT'::public."PrescriptionStatus" NOT NULL,
    diagnosis text,
    notes text,
    "signedAt" timestamp(3) without time zone,
    "printedAt" timestamp(3) without time zone,
    "cancelledAt" timestamp(3) without time zone,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."PrescriptionItem" (
    id text NOT NULL,
    "prescriptionId" text NOT NULL,
    "medicationId" text,
    "drugName" text NOT NULL,
    strength text,
    sig text NOT NULL,
    quantity text,
    refills integer DEFAULT 0 NOT NULL,
    "durationDays" integer,
    instructions text
);

CREATE TABLE public."PrescriptionTemplate" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text,
    "createdById" text,
    code text NOT NULL,
    name text NOT NULL,
    diagnosis text,
    instructions text,
    active boolean DEFAULT true NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."PrescriptionTemplateItem" (
    id text NOT NULL,
    "templateId" text NOT NULL,
    "medicationId" text,
    "drugName" text NOT NULL,
    sig text NOT NULL,
    quantity text,
    refills integer DEFAULT 0 NOT NULL,
    "durationDays" integer,
    instructions text
);

CREATE TABLE public."PurchaseOrder" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text,
    "supplierId" text NOT NULL,
    "poNo" text NOT NULL,
    status text DEFAULT 'DRAFT'::text NOT NULL,
    "orderedAt" timestamp(3) without time zone,
    "expectedAt" timestamp(3) without time zone,
    "receivedAt" timestamp(3) without time zone,
    "totalAmount" numeric(12,2) DEFAULT 0 NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."PurchaseOrderLine" (
    id text NOT NULL,
    "purchaseOrderId" text NOT NULL,
    "itemId" text NOT NULL,
    quantity numeric(12,2) NOT NULL,
    "unitCost" numeric(12,2) NOT NULL,
    "receivedQuantity" numeric(12,2) DEFAULT 0 NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."Receipt" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text NOT NULL,
    "patientId" text NOT NULL,
    "receiptNo" text NOT NULL,
    amount numeric(12,2) NOT NULL,
    "allocatedAmount" numeric(12,2) DEFAULT 0 NOT NULL,
    "unallocatedAmount" numeric(12,2) DEFAULT 0 NOT NULL,
    method text NOT NULL,
    reference text,
    note text,
    "receivedAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL,
    CONSTRAINT "Receipt_amounts_check" CHECK (((amount > (0)::numeric) AND ("allocatedAmount" >= (0)::numeric) AND ("unallocatedAmount" >= (0)::numeric) AND (("allocatedAmount" + "unallocatedAmount") = amount)))
);

CREATE TABLE public."ReceiptAllocation" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text NOT NULL,
    "patientId" text NOT NULL,
    "receiptId" text NOT NULL,
    "invoiceId" text,
    "invoiceItemId" text,
    "treatmentServiceId" text,
    amount numeric(12,2) NOT NULL,
    note text,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL,
    CONSTRAINT "ReceiptAllocation_amount_positive_check" CHECK ((amount > (0)::numeric))
);

CREATE TABLE public."SecurityRateLimitBucket" (
    "keyHash" text NOT NULL,
    count integer NOT NULL,
    "resetAt" timestamp(3) without time zone NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."ServiceCatalogItem" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "categoryId" text,
    code text NOT NULL,
    name text NOT NULL,
    "nameEn" text,
    description text,
    status public."ServiceCatalogStatus" DEFAULT 'ACTIVE'::public."ServiceCatalogStatus" NOT NULL,
    "defaultPrice" numeric(12,2) DEFAULT 0 NOT NULL,
    "defaultDurationMinutes" integer,
    "targetMode" text DEFAULT 'TOOTH'::text NOT NULL,
    billable boolean DEFAULT true NOT NULL,
    taxable boolean DEFAULT false NOT NULL,
    "consentRequired" boolean DEFAULT false NOT NULL,
    "clinicalTemplate" text,
    version text DEFAULT '1'::text NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL,
    "defaultCompensationRuleId" text
);

CREATE TABLE public."ServiceCategory" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    code text NOT NULL,
    name text NOT NULL,
    "nameEn" text,
    description text,
    "sortOrder" integer DEFAULT 0 NOT NULL,
    active boolean DEFAULT true NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."ServiceCompensationPoolRule" (
    id text NOT NULL,
    "ruleId" text NOT NULL,
    pool public."ServiceCompensationPool" NOT NULL,
    "percentOfService" numeric(5,2) DEFAULT 0 NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."ServiceCompensationRule" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "serviceId" text,
    code text NOT NULL,
    name text NOT NULL,
    version text DEFAULT '1'::text NOT NULL,
    active boolean DEFAULT true NOT NULL,
    "effectiveFrom" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "effectiveTo" timestamp(3) without time zone,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL,
    description text
);

CREATE TABLE public."ServiceCompensationShare" (
    id text NOT NULL,
    "poolRuleId" text NOT NULL,
    role public."ServiceCompensationRole" NOT NULL,
    "sharePercent" numeric(5,2) DEFAULT 0 NOT NULL,
    "fallbackRole" public."ServiceCompensationRole",
    required boolean DEFAULT false NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."ServiceMaterial" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "serviceId" text NOT NULL,
    "inventoryItemId" text,
    "itemCode" text,
    name text NOT NULL,
    quantity numeric(12,2),
    unit text,
    required boolean DEFAULT false NOT NULL,
    note text,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."ServiceMedication" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "serviceId" text NOT NULL,
    "medicationId" text,
    "drugName" text NOT NULL,
    timing text,
    instructions text,
    required boolean DEFAULT false NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."ServicePrice" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text,
    "serviceId" text NOT NULL,
    price numeric(12,2) NOT NULL,
    currency text DEFAULT 'VND'::text NOT NULL,
    version text DEFAULT '1'::text NOT NULL,
    "effectiveFrom" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "effectiveTo" timestamp(3) without time zone,
    active boolean DEFAULT true NOT NULL,
    note text,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."ServiceStep" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "serviceId" text NOT NULL,
    sequence integer NOT NULL,
    name text NOT NULL,
    description text,
    "expectedMinutes" integer,
    "defaultProgress" integer,
    "roleHint" text,
    required boolean DEFAULT true NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."Session" (
    id text NOT NULL,
    "userId" text NOT NULL,
    "tokenHash" text NOT NULL,
    "activeClinicId" text,
    "expiresAt" timestamp(3) without time zone NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "lastSeenAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL
);

CREATE TABLE public."SourceCommissionAccrual" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text NOT NULL,
    "patientId" text NOT NULL,
    "receiptId" text NOT NULL,
    "policyId" text NOT NULL,
    source text NOT NULL,
    "baseAmount" numeric(12,2) NOT NULL,
    "ratePercent" numeric(5,2) NOT NULL,
    "fixedAmount" numeric(12,2) DEFAULT 0 NOT NULL,
    "commissionAmount" numeric(12,2) NOT NULL,
    status text DEFAULT 'EARNED'::text NOT NULL,
    "earnedAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "paidAt" timestamp(3) without time zone,
    notes text,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."SourceCommissionPolicy" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    source text NOT NULL,
    name text NOT NULL,
    "ownerLabel" text,
    "ratePercent" numeric(5,2) DEFAULT 0 NOT NULL,
    "fixedAmount" numeric(12,2) DEFAULT 0 NOT NULL,
    "monthlyBudget" numeric(12,2),
    trigger text DEFAULT 'COLLECTION_RECEIVED'::text NOT NULL,
    active boolean DEFAULT true NOT NULL,
    notes text,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."StaffProfile" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "userId" text NOT NULL,
    "clinicId" text,
    "employeeCode" text NOT NULL,
    title text,
    department text,
    "contractType" text DEFAULT 'FULL_TIME'::text NOT NULL,
    "baseSalary" numeric(12,2),
    "hireDate" timestamp(3) without time zone,
    active boolean DEFAULT true NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL,
    "dateOfBirth" timestamp(3) without time zone,
    gender text,
    "avatarFileName" text,
    "avatarMimeType" text,
    "avatarSizeBytes" integer,
    "avatarStorageProvider" text,
    "avatarStorageKey" text,
    "avatarThumbnailMimeType" text,
    "avatarThumbnailStorageKey" text
);

CREATE TABLE public."StaffShift" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text NOT NULL,
    "staffProfileId" text NOT NULL,
    status public."StaffShiftStatus" DEFAULT 'SCHEDULED'::public."StaffShiftStatus" NOT NULL,
    "roleOnShift" text,
    "startsAt" timestamp(3) without time zone NOT NULL,
    "endsAt" timestamp(3) without time zone NOT NULL,
    notes text,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."SterilizationCycle" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text NOT NULL,
    "cycleNo" text NOT NULL,
    status text DEFAULT 'PREPARING'::text NOT NULL,
    method text NOT NULL,
    "machineName" text,
    "startedAt" timestamp(3) without time zone,
    "completedAt" timestamp(3) without time zone,
    "releasedAt" timestamp(3) without time zone,
    notes text,
    "createdById" text,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL
);

CREATE TABLE public."SterilizationCycleInstrument" (
    "cycleId" text NOT NULL,
    "instrumentId" text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text NOT NULL,
    "includedAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL
);

CREATE TABLE public."SterilizationInstrument" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text NOT NULL,
    code text NOT NULL,
    name text NOT NULL,
    category text NOT NULL,
    status text DEFAULT 'ACTIVE'::text NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL
);

CREATE TABLE public."TreatmentPhase" (
    id text NOT NULL,
    "treatmentPlanId" text NOT NULL,
    name text NOT NULL,
    sequence integer NOT NULL,
    procedures text[],
    "estimatedAmount" numeric(12,2) NOT NULL,
    "completedAt" timestamp(3) without time zone
);

CREATE TABLE public."TreatmentPlan" (
    id text NOT NULL,
    "patientId" text NOT NULL,
    title text NOT NULL,
    status public."TreatmentStatus" DEFAULT 'DRAFT'::public."TreatmentStatus" NOT NULL,
    "totalAmount" numeric(12,2) NOT NULL,
    "patientDue" numeric(12,2) NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

CREATE TABLE public."TreatmentService" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text NOT NULL,
    "patientId" text NOT NULL,
    "treatmentPlanId" text,
    "serviceCatalogItemId" text,
    "createdById" text NOT NULL,
    "serviceCode" text NOT NULL,
    "serviceName" text NOT NULL,
    "targetSummary" text,
    teeth text[],
    status public."TreatmentServiceStatus" DEFAULT 'PLANNED'::public."TreatmentServiceStatus" NOT NULL,
    "finalPrice" numeric(12,2) NOT NULL,
    "currentProgressPercent" numeric(5,2) DEFAULT 0 NOT NULL,
    "currentStepSequence" integer,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL,
    "compensationRuleCode" text,
    "compensationRuleId" text,
    "compensationRuleName" text,
    "compensationRuleVersion" text
);

CREATE TABLE public."TreatmentServiceProgressEvent" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text NOT NULL,
    "treatmentServiceId" text NOT NULL,
    "performedById" text NOT NULL,
    "clinicalSupportId" text,
    "assistantPrimaryId" text,
    "assistantSecondaryId" text,
    "fromProgressPercent" numeric(5,2) NOT NULL,
    "toProgressPercent" numeric(5,2) NOT NULL,
    "progressDeltaPercent" numeric(5,2) NOT NULL,
    "fromStepSequence" integer,
    "toStepSequence" integer,
    note text,
    "occurredAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL,
    "consultantId" text
);

CREATE TABLE public."User" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    email text NOT NULL,
    "fullName" text NOT NULL,
    "passwordHash" text NOT NULL,
    role public."UserRole" NOT NULL,
    phone text,
    active boolean DEFAULT true NOT NULL,
    "lastLoginAt" timestamp(3) without time zone,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL,
    "mustChangePassword" boolean DEFAULT false NOT NULL,
    "passwordChangedAt" timestamp(3) without time zone,
    "operationalStatus" text DEFAULT 'READY'::text NOT NULL,
    "operationalStatusUpdatedAt" timestamp(3) without time zone
);

CREATE TABLE public."UserClinic" (
    "userId" text NOT NULL,
    "clinicId" text NOT NULL
);

CREATE TABLE public."UserRoleAssignment" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "userId" text NOT NULL,
    "clinicId" text,
    "scopeKey" text DEFAULT 'GLOBAL'::text NOT NULL,
    role public."UserRole" NOT NULL,
    active boolean DEFAULT true NOT NULL,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL
);

CREATE TABLE public."WorkItem" (
    id text NOT NULL,
    "organizationId" text NOT NULL,
    "clinicId" text,
    "patientId" text,
    "assignedToId" text,
    "createdById" text,
    "completedById" text,
    "sourceKind" text NOT NULL,
    "sourceId" text,
    priority text DEFAULT 'medium'::text NOT NULL,
    status text DEFAULT 'OPEN'::text NOT NULL,
    title text NOT NULL,
    detail text,
    "dueAt" timestamp(3) without time zone,
    "completedAt" timestamp(3) without time zone,
    "createdAt" timestamp(3) without time zone DEFAULT CURRENT_TIMESTAMP NOT NULL,
    "updatedAt" timestamp(3) without time zone NOT NULL
);

ALTER TABLE ONLY public."AccountingBudgetTarget"
    ADD CONSTRAINT "AccountingBudgetTarget_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."AccountingCategory"
    ADD CONSTRAINT "AccountingCategory_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."AccountingEntry"
    ADD CONSTRAINT "AccountingEntry_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."Appointment"
    ADD CONSTRAINT "Appointment_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."AttendanceLog"
    ADD CONSTRAINT "AttendanceLog_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."AuditLog"
    ADD CONSTRAINT "AuditLog_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."Chain"
    ADD CONSTRAINT "Chain_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."Chair"
    ADD CONSTRAINT "Chair_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."Clinic"
    ADD CONSTRAINT "Clinic_id_organizationId_key" UNIQUE (id, "organizationId");

ALTER TABLE ONLY public."Clinic"
    ADD CONSTRAINT "Clinic_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."ClinicalNote"
    ADD CONSTRAINT "ClinicalNote_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."CommunicationMessage"
    ADD CONSTRAINT "CommunicationMessage_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."CommunicationThread"
    ADD CONSTRAINT "CommunicationThread_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."CommunityPost"
    ADD CONSTRAINT "CommunityPost_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."CompensationAccrualLine"
    ADD CONSTRAINT "CompensationAccrualLine_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."CompensationAccrual"
    ADD CONSTRAINT "CompensationAccrual_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."CrmActivity"
    ADD CONSTRAINT "CrmActivity_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."CrmCampaign"
    ADD CONSTRAINT "CrmCampaign_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."CrmLead"
    ADD CONSTRAINT "CrmLead_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."DocumentSequence"
    ADD CONSTRAINT "DocumentSequence_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."EquipmentAsset"
    ADD CONSTRAINT "EquipmentAsset_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."FormTemplate"
    ADD CONSTRAINT "FormTemplate_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."GlobalDocumentSequence"
    ADD CONSTRAINT "GlobalDocumentSequence_pkey" PRIMARY KEY (type, year);

ALTER TABLE ONLY public."IntegrationConnection"
    ADD CONSTRAINT "IntegrationConnection_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."IntegrationCredential"
    ADD CONSTRAINT "IntegrationCredential_connectionId_organizationId_key" UNIQUE ("connectionId", "organizationId");

ALTER TABLE ONLY public."IntegrationCredential"
    ADD CONSTRAINT "IntegrationCredential_pkey" PRIMARY KEY ("connectionId");

ALTER TABLE ONLY public."InventoryItemGroup"
    ADD CONSTRAINT "InventoryItemGroup_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."InventoryItemTag"
    ADD CONSTRAINT "InventoryItemTag_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."InventoryItem"
    ADD CONSTRAINT "InventoryItem_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."InventoryLot"
    ADD CONSTRAINT "InventoryLot_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."InventoryMovement"
    ADD CONSTRAINT "InventoryMovement_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."InventorySupplier"
    ADD CONSTRAINT "InventorySupplier_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."InventoryTag"
    ADD CONSTRAINT "InventoryTag_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."InvoiceItem"
    ADD CONSTRAINT "InvoiceItem_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."Invoice"
    ADD CONSTRAINT "Invoice_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."JourneyCommentAttachment"
    ADD CONSTRAINT "JourneyCommentAttachment_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."JourneyComment"
    ADD CONSTRAINT "JourneyComment_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."LabCase"
    ADD CONSTRAINT "LabCase_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."LearningAsset"
    ADD CONSTRAINT "LearningAsset_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."LearningContent"
    ADD CONSTRAINT "LearningContent_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."LearningEnrollment"
    ADD CONSTRAINT "LearningEnrollment_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."LeaveRequest"
    ADD CONSTRAINT "LeaveRequest_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."MaintenanceTask"
    ADD CONSTRAINT "MaintenanceTask_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."MedicationCatalogItem"
    ADD CONSTRAINT "MedicationCatalogItem_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."MobileDevice"
    ADD CONSTRAINT "MobileDevice_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."Notification"
    ADD CONSTRAINT "Notification_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."Organization"
    ADD CONSTRAINT "Organization_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."PasswordResetToken"
    ADD CONSTRAINT "PasswordResetToken_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."PatientConsent"
    ADD CONSTRAINT "PatientConsent_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."PatientCreditBalance"
    ADD CONSTRAINT "PatientCreditBalance_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."PatientFileObjectStage"
    ADD CONSTRAINT "PatientFileObjectStage_committedPatientFileId_key" UNIQUE ("committedPatientFileId");

ALTER TABLE ONLY public."PatientFileObjectStage"
    ADD CONSTRAINT "PatientFileObjectStage_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."PatientFileObjectStage"
    ADD CONSTRAINT "PatientFileObjectStage_targetPatientFileId_key" UNIQUE ("targetPatientFileId");

ALTER TABLE ONLY public."PatientFilePurgeManifest"
    ADD CONSTRAINT "PatientFilePurgeManifest_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."PatientFile"
    ADD CONSTRAINT "PatientFile_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."PatientForm"
    ADD CONSTRAINT "PatientForm_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."PatientJourneyState"
    ADD CONSTRAINT "PatientJourneyState_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."PatientOdontogramRevision"
    ADD CONSTRAINT "PatientOdontogramRevision_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."PatientOdontogram"
    ADD CONSTRAINT "PatientOdontogram_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."Patient"
    ADD CONSTRAINT "Patient_id_clinicId_organizationId_key" UNIQUE (id, "clinicId", "organizationId");

ALTER TABLE ONLY public."Patient"
    ADD CONSTRAINT "Patient_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."PaymentPlanInstallment"
    ADD CONSTRAINT "PaymentPlanInstallment_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."PaymentPlan"
    ADD CONSTRAINT "PaymentPlan_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."Payment"
    ADD CONSTRAINT "Payment_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."PayrollLine"
    ADD CONSTRAINT "PayrollLine_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."PayrollPolicy"
    ADD CONSTRAINT "PayrollPolicy_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."PayrollRun"
    ADD CONSTRAINT "PayrollRun_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."PostComment"
    ADD CONSTRAINT "PostComment_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."PrescriptionItem"
    ADD CONSTRAINT "PrescriptionItem_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."PrescriptionTemplateItem"
    ADD CONSTRAINT "PrescriptionTemplateItem_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."PrescriptionTemplate"
    ADD CONSTRAINT "PrescriptionTemplate_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."Prescription"
    ADD CONSTRAINT "Prescription_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."PurchaseOrderLine"
    ADD CONSTRAINT "PurchaseOrderLine_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."PurchaseOrder"
    ADD CONSTRAINT "PurchaseOrder_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."ReceiptAllocation"
    ADD CONSTRAINT "ReceiptAllocation_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."Receipt"
    ADD CONSTRAINT "Receipt_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."SecurityRateLimitBucket"
    ADD CONSTRAINT "SecurityRateLimitBucket_pkey" PRIMARY KEY ("keyHash");

ALTER TABLE ONLY public."ServiceCatalogItem"
    ADD CONSTRAINT "ServiceCatalogItem_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."ServiceCategory"
    ADD CONSTRAINT "ServiceCategory_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."ServiceCompensationPoolRule"
    ADD CONSTRAINT "ServiceCompensationPoolRule_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."ServiceCompensationRule"
    ADD CONSTRAINT "ServiceCompensationRule_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."ServiceCompensationShare"
    ADD CONSTRAINT "ServiceCompensationShare_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."ServiceMaterial"
    ADD CONSTRAINT "ServiceMaterial_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."ServiceMedication"
    ADD CONSTRAINT "ServiceMedication_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."ServicePrice"
    ADD CONSTRAINT "ServicePrice_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."ServiceStep"
    ADD CONSTRAINT "ServiceStep_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."Session"
    ADD CONSTRAINT "Session_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."SourceCommissionAccrual"
    ADD CONSTRAINT "SourceCommissionAccrual_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."SourceCommissionPolicy"
    ADD CONSTRAINT "SourceCommissionPolicy_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."StaffProfile"
    ADD CONSTRAINT "StaffProfile_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."StaffShift"
    ADD CONSTRAINT "StaffShift_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."SterilizationCycleInstrument"
    ADD CONSTRAINT "SterilizationCycleInstrument_pkey" PRIMARY KEY ("cycleId", "instrumentId");

ALTER TABLE ONLY public."SterilizationCycle"
    ADD CONSTRAINT "SterilizationCycle_id_organizationId_clinicId_key" UNIQUE (id, "organizationId", "clinicId");

ALTER TABLE ONLY public."SterilizationCycle"
    ADD CONSTRAINT "SterilizationCycle_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."SterilizationInstrument"
    ADD CONSTRAINT "SterilizationInstrument_id_organizationId_clinicId_key" UNIQUE (id, "organizationId", "clinicId");

ALTER TABLE ONLY public."SterilizationInstrument"
    ADD CONSTRAINT "SterilizationInstrument_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."TreatmentPhase"
    ADD CONSTRAINT "TreatmentPhase_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."TreatmentPlan"
    ADD CONSTRAINT "TreatmentPlan_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."TreatmentServiceProgressEvent"
    ADD CONSTRAINT "TreatmentServiceProgressEvent_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."TreatmentService"
    ADD CONSTRAINT "TreatmentService_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."UserClinic"
    ADD CONSTRAINT "UserClinic_pkey" PRIMARY KEY ("userId", "clinicId");

ALTER TABLE ONLY public."UserRoleAssignment"
    ADD CONSTRAINT "UserRoleAssignment_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."User"
    ADD CONSTRAINT "User_pkey" PRIMARY KEY (id);

ALTER TABLE ONLY public."WorkItem"
    ADD CONSTRAINT "WorkItem_pkey" PRIMARY KEY (id);

CREATE UNIQUE INDEX "AccountingBudgetTarget_organizationId_clinicId_categoryId_p_key" ON public."AccountingBudgetTarget" USING btree ("organizationId", "clinicId", "categoryId", "periodMonth");

CREATE INDEX "AccountingBudgetTarget_organizationId_periodMonth_idx" ON public."AccountingBudgetTarget" USING btree ("organizationId", "periodMonth");

CREATE UNIQUE INDEX "AccountingCategory_organizationId_code_key" ON public."AccountingCategory" USING btree ("organizationId", code);

CREATE INDEX "AccountingCategory_organizationId_kind_active_idx" ON public."AccountingCategory" USING btree ("organizationId", kind, active);

CREATE INDEX "AccountingEntry_categoryId_occurredAt_idx" ON public."AccountingEntry" USING btree ("categoryId", "occurredAt");

CREATE INDEX "AccountingEntry_clinicId_occurredAt_idx" ON public."AccountingEntry" USING btree ("clinicId", "occurredAt");

CREATE INDEX "AccountingEntry_organizationId_occurredAt_idx" ON public."AccountingEntry" USING btree ("organizationId", "occurredAt");

CREATE INDEX "AccountingEntry_sourceType_sourceId_idx" ON public."AccountingEntry" USING btree ("sourceType", "sourceId");

CREATE INDEX "Appointment_clinicId_startsAt_idx" ON public."Appointment" USING btree ("clinicId", "startsAt");

CREATE INDEX "AttendanceLog_clinicId_clockInAt_idx" ON public."AttendanceLog" USING btree ("clinicId", "clockInAt");

CREATE INDEX "AttendanceLog_staffProfileId_clockInAt_idx" ON public."AttendanceLog" USING btree ("staffProfileId", "clockInAt");

CREATE INDEX "AuditLog_organizationId_createdAt_idx" ON public."AuditLog" USING btree ("organizationId", "createdAt");

CREATE INDEX "Chain_organizationId_active_idx" ON public."Chain" USING btree ("organizationId", active);

CREATE UNIQUE INDEX "Chain_organizationId_name_key" ON public."Chain" USING btree ("organizationId", name);

CREATE INDEX "Chain_ownerId_idx" ON public."Chain" USING btree ("ownerId");

CREATE UNIQUE INDEX "Chair_clinicId_name_key" ON public."Chair" USING btree ("clinicId", name);

CREATE INDEX "Clinic_chainId_idx" ON public."Clinic" USING btree ("chainId");

CREATE UNIQUE INDEX "Clinic_organizationId_name_key" ON public."Clinic" USING btree ("organizationId", name);

CREATE INDEX "CommunicationMessage_threadId_createdAt_idx" ON public."CommunicationMessage" USING btree ("threadId", "createdAt");

CREATE INDEX "CommunicationThread_leadId_idx" ON public."CommunicationThread" USING btree ("leadId");

CREATE INDEX "CommunicationThread_organizationId_updatedAt_idx" ON public."CommunicationThread" USING btree ("organizationId", "updatedAt");

CREATE INDEX "CommunicationThread_patientId_idx" ON public."CommunicationThread" USING btree ("patientId");

CREATE INDEX "CompensationAccrualLine_clinicId_createdAt_idx" ON public."CompensationAccrualLine" USING btree ("clinicId", "createdAt");

CREATE INDEX "CompensationAccrualLine_payrollLineId_idx" ON public."CompensationAccrualLine" USING btree ("payrollLineId");

CREATE INDEX "CompensationAccrualLine_userId_createdAt_idx" ON public."CompensationAccrualLine" USING btree ("userId", "createdAt");

CREATE INDEX "CompensationAccrual_clinicId_status_idx" ON public."CompensationAccrual" USING btree ("clinicId", status);

CREATE INDEX "CompensationAccrual_payrollRunId_idx" ON public."CompensationAccrual" USING btree ("payrollRunId");

CREATE UNIQUE INDEX "CompensationAccrual_progressEventId_key" ON public."CompensationAccrual" USING btree ("progressEventId");

CREATE INDEX "CompensationAccrual_treatmentServiceId_idx" ON public."CompensationAccrual" USING btree ("treatmentServiceId");

CREATE INDEX "CrmActivity_leadId_idx" ON public."CrmActivity" USING btree ("leadId");

CREATE INDEX "CrmActivity_organizationId_dueAt_idx" ON public."CrmActivity" USING btree ("organizationId", "dueAt");

CREATE INDEX "CrmActivity_patientId_idx" ON public."CrmActivity" USING btree ("patientId");

CREATE UNIQUE INDEX "CrmCampaign_organizationId_code_key" ON public."CrmCampaign" USING btree ("organizationId", code);

CREATE INDEX "CrmCampaign_organizationId_status_idx" ON public."CrmCampaign" USING btree ("organizationId", status);

CREATE INDEX "CrmLead_clinicId_nextFollowUpAt_idx" ON public."CrmLead" USING btree ("clinicId", "nextFollowUpAt");

CREATE INDEX "CrmLead_organizationId_status_idx" ON public."CrmLead" USING btree ("organizationId", status);

CREATE INDEX "CrmLead_patientId_idx" ON public."CrmLead" USING btree ("patientId");

CREATE INDEX "DocumentSequence_clinicId_type_year_idx" ON public."DocumentSequence" USING btree ("clinicId", type, year);

CREATE UNIQUE INDEX "DocumentSequence_organizationId_scopeKey_type_year_key" ON public."DocumentSequence" USING btree ("organizationId", "scopeKey", type, year);

CREATE INDEX "EquipmentAsset_clinicId_status_idx" ON public."EquipmentAsset" USING btree ("clinicId", status);

CREATE UNIQUE INDEX "EquipmentAsset_organizationId_code_key" ON public."EquipmentAsset" USING btree ("organizationId", code);

CREATE INDEX "FormTemplate_clinicId_type_idx" ON public."FormTemplate" USING btree ("clinicId", type);

CREATE UNIQUE INDEX "FormTemplate_organizationId_code_version_key" ON public."FormTemplate" USING btree ("organizationId", code, version);

CREATE UNIQUE INDEX "IntegrationConnection_id_organizationId_key" ON public."IntegrationConnection" USING btree (id, "organizationId");

CREATE UNIQUE INDEX "IntegrationConnection_org_provider_scope_key" ON public."IntegrationConnection" USING btree ("organizationId", provider, COALESCE("clinicId", ''::text));

CREATE INDEX "IntegrationConnection_org_status_idx" ON public."IntegrationConnection" USING btree ("organizationId", status);

CREATE INDEX "InventoryItemGroup_organizationId_active_sortOrder_idx" ON public."InventoryItemGroup" USING btree ("organizationId", active, "sortOrder");

CREATE UNIQUE INDEX "InventoryItemGroup_organizationId_code_key" ON public."InventoryItemGroup" USING btree ("organizationId", code);

CREATE UNIQUE INDEX "InventoryItemTag_itemId_tagId_key" ON public."InventoryItemTag" USING btree ("itemId", "tagId");

CREATE INDEX "InventoryItemTag_organizationId_itemId_idx" ON public."InventoryItemTag" USING btree ("organizationId", "itemId");

CREATE INDEX "InventoryItemTag_organizationId_tagId_idx" ON public."InventoryItemTag" USING btree ("organizationId", "tagId");

CREATE INDEX "InventoryItem_clinicId_category_idx" ON public."InventoryItem" USING btree ("clinicId", category);

CREATE INDEX "InventoryItem_groupId_idx" ON public."InventoryItem" USING btree ("groupId");

CREATE UNIQUE INDEX "InventoryItem_organizationId_code_key" ON public."InventoryItem" USING btree ("organizationId", code);

CREATE INDEX "InventoryItem_supplierId_idx" ON public."InventoryItem" USING btree ("supplierId");

CREATE INDEX "InventoryLot_clinicId_expiresAt_idx" ON public."InventoryLot" USING btree ("clinicId", "expiresAt");

CREATE UNIQUE INDEX "InventoryLot_itemId_lotNo_key" ON public."InventoryLot" USING btree ("itemId", "lotNo");

CREATE INDEX "InventoryMovement_clinicId_createdAt_idx" ON public."InventoryMovement" USING btree ("clinicId", "createdAt");

CREATE INDEX "InventoryMovement_itemId_createdAt_idx" ON public."InventoryMovement" USING btree ("itemId", "createdAt");

CREATE UNIQUE INDEX "InventorySupplier_organizationId_code_key" ON public."InventorySupplier" USING btree ("organizationId", code);

CREATE INDEX "InventoryTag_organizationId_active_sortOrder_idx" ON public."InventoryTag" USING btree ("organizationId", active, "sortOrder");

CREATE UNIQUE INDEX "InventoryTag_organizationId_code_key" ON public."InventoryTag" USING btree ("organizationId", code);

CREATE UNIQUE INDEX "InventoryTag_organizationId_name_key" ON public."InventoryTag" USING btree ("organizationId", name);

CREATE INDEX "InvoiceItem_clinicId_createdAt_idx" ON public."InvoiceItem" USING btree ("clinicId", "createdAt");

CREATE INDEX "InvoiceItem_invoiceId_idx" ON public."InvoiceItem" USING btree ("invoiceId");

CREATE INDEX "InvoiceItem_patientId_createdAt_idx" ON public."InvoiceItem" USING btree ("patientId", "createdAt");

CREATE INDEX "InvoiceItem_treatmentServiceId_idx" ON public."InvoiceItem" USING btree ("treatmentServiceId");

CREATE INDEX "Invoice_organizationId_clinicId_idx" ON public."Invoice" USING btree ("organizationId", "clinicId");

CREATE UNIQUE INDEX "Invoice_organizationId_invoiceNo_key" ON public."Invoice" USING btree ("organizationId", "invoiceNo");

CREATE INDEX "JourneyCommentAttachment_commentId_sortOrder_idx" ON public."JourneyCommentAttachment" USING btree ("commentId", "sortOrder");

CREATE INDEX "JourneyCommentAttachment_patientFileId_idx" ON public."JourneyCommentAttachment" USING btree ("patientFileId");

CREATE INDEX "JourneyComment_clinicId_createdAt_idx" ON public."JourneyComment" USING btree ("clinicId", "createdAt");

CREATE INDEX "JourneyComment_organizationId_createdAt_idx" ON public."JourneyComment" USING btree ("organizationId", "createdAt");

CREATE INDEX "JourneyComment_patientId_createdAt_idx" ON public."JourneyComment" USING btree ("patientId", "createdAt");

CREATE UNIQUE INDEX "LabCase_org_case_no_key" ON public."LabCase" USING btree ("organizationId", "caseNo");

CREATE INDEX "LabCase_org_clinic_status_due_idx" ON public."LabCase" USING btree ("organizationId", "clinicId", status, "dueAt");

CREATE INDEX "LabCase_patient_created_idx" ON public."LabCase" USING btree ("patientId", "createdAt");

CREATE INDEX "LabCase_treatment_service_idx" ON public."LabCase" USING btree ("treatmentServiceId");

CREATE INDEX "LearningAsset_clinicId_createdAt_idx" ON public."LearningAsset" USING btree ("clinicId", "createdAt");

CREATE INDEX "LearningAsset_contentId_createdAt_idx" ON public."LearningAsset" USING btree ("contentId", "createdAt");

CREATE INDEX "LearningAsset_organizationId_kind_idx" ON public."LearningAsset" USING btree ("organizationId", kind);

CREATE INDEX "LearningContent_clinicId_type_idx" ON public."LearningContent" USING btree ("clinicId", type);

CREATE UNIQUE INDEX "LearningContent_organizationId_code_key" ON public."LearningContent" USING btree ("organizationId", code);

CREATE INDEX "LearningEnrollment_clinicId_status_idx" ON public."LearningEnrollment" USING btree ("clinicId", status);

CREATE UNIQUE INDEX "LearningEnrollment_contentId_userId_key" ON public."LearningEnrollment" USING btree ("contentId", "userId");

CREATE INDEX "LearningEnrollment_userId_status_idx" ON public."LearningEnrollment" USING btree ("userId", status);

CREATE INDEX "LeaveRequest_organizationId_status_idx" ON public."LeaveRequest" USING btree ("organizationId", status);

CREATE INDEX "LeaveRequest_staffProfileId_startsAt_idx" ON public."LeaveRequest" USING btree ("staffProfileId", "startsAt");

CREATE INDEX "MaintenanceTask_assetId_dueAt_idx" ON public."MaintenanceTask" USING btree ("assetId", "dueAt");

CREATE INDEX "MaintenanceTask_clinicId_dueAt_idx" ON public."MaintenanceTask" USING btree ("clinicId", "dueAt");

CREATE UNIQUE INDEX "MedicationCatalogItem_organizationId_code_key" ON public."MedicationCatalogItem" USING btree ("organizationId", code);

CREATE INDEX "MedicationCatalogItem_organizationId_genericName_idx" ON public."MedicationCatalogItem" USING btree ("organizationId", "genericName");

CREATE UNIQUE INDEX "MobileDevice_organizationId_deviceId_key" ON public."MobileDevice" USING btree ("organizationId", "deviceId");

CREATE INDEX "MobileDevice_patientId_appType_idx" ON public."MobileDevice" USING btree ("patientId", "appType");

CREATE INDEX "MobileDevice_userId_appType_idx" ON public."MobileDevice" USING btree ("userId", "appType");

CREATE INDEX "Notification_organizationId_status_idx" ON public."Notification" USING btree ("organizationId", status);

CREATE INDEX "Notification_patientId_createdAt_idx" ON public."Notification" USING btree ("patientId", "createdAt");

CREATE INDEX "Notification_userId_createdAt_idx" ON public."Notification" USING btree ("userId", "createdAt");

CREATE INDEX "Organization_isDemo_demoExpiresAt_idx" ON public."Organization" USING btree ("isDemo", "demoExpiresAt");

CREATE UNIQUE INDEX "Organization_primaryDomain_key" ON public."Organization" USING btree ("primaryDomain");

CREATE UNIQUE INDEX "Organization_slug_key" ON public."Organization" USING btree (slug);

CREATE INDEX "Organization_trialEndsAt_idx" ON public."Organization" USING btree ("trialEndsAt");

CREATE INDEX "PasswordResetToken_organizationId_createdAt_idx" ON public."PasswordResetToken" USING btree ("organizationId", "createdAt");

CREATE UNIQUE INDEX "PasswordResetToken_tokenHash_key" ON public."PasswordResetToken" USING btree ("tokenHash");

CREATE INDEX "PasswordResetToken_userId_expiresAt_idx" ON public."PasswordResetToken" USING btree ("userId", "expiresAt");

CREATE INDEX "PatientCreditBalance_clinicId_idx" ON public."PatientCreditBalance" USING btree ("clinicId");

CREATE UNIQUE INDEX "PatientCreditBalance_patientId_key" ON public."PatientCreditBalance" USING btree ("patientId");

CREATE INDEX "PatientFileObjectStage_patient_idx" ON public."PatientFileObjectStage" USING btree ("organizationId", "patientId", "createdAt");

CREATE INDEX "PatientFileObjectStage_reconcile_idx" ON public."PatientFileObjectStage" USING btree (state, "gcAfter", "createdAt");

CREATE INDEX "PatientFilePurgeManifest_organizationId_idx" ON public."PatientFilePurgeManifest" USING btree ("organizationId");

CREATE INDEX "PatientFilePurgeManifest_state_availableAt_idx" ON public."PatientFilePurgeManifest" USING btree (state, "availableAt");

CREATE INDEX "PatientFile_clinicId_createdAt_idx" ON public."PatientFile" USING btree ("clinicId", "createdAt");

CREATE INDEX "PatientFile_organizationId_category_idx" ON public."PatientFile" USING btree ("organizationId", category);

CREATE INDEX "PatientFile_organizationId_retentionUntil_idx" ON public."PatientFile" USING btree ("organizationId", "retentionUntil");

CREATE INDEX "PatientFile_patientId_createdAt_idx" ON public."PatientFile" USING btree ("patientId", "createdAt");

CREATE INDEX "PatientForm_clinicId_status_idx" ON public."PatientForm" USING btree ("clinicId", status);

CREATE UNIQUE INDEX "PatientForm_formNo_key" ON public."PatientForm" USING btree ("formNo");

CREATE INDEX "PatientForm_patientId_status_idx" ON public."PatientForm" USING btree ("patientId", status);

CREATE INDEX "PatientJourneyState_clinicId_updatedAt_idx" ON public."PatientJourneyState" USING btree ("clinicId", "updatedAt");

CREATE INDEX "PatientJourneyState_organizationId_updatedAt_idx" ON public."PatientJourneyState" USING btree ("organizationId", "updatedAt");

CREATE UNIQUE INDEX "PatientJourneyState_patientId_key" ON public."PatientJourneyState" USING btree ("patientId");

CREATE INDEX "PatientOdontogramRevision_clinicId_createdAt_idx" ON public."PatientOdontogramRevision" USING btree ("clinicId", "createdAt");

CREATE UNIQUE INDEX "PatientOdontogramRevision_odontogramId_stage_revision_key" ON public."PatientOdontogramRevision" USING btree ("odontogramId", stage, revision);

CREATE INDEX "PatientOdontogramRevision_organizationId_createdAt_idx" ON public."PatientOdontogramRevision" USING btree ("organizationId", "createdAt");

CREATE INDEX "PatientOdontogramRevision_patientId_createdAt_idx" ON public."PatientOdontogramRevision" USING btree ("patientId", "createdAt");

CREATE INDEX "PatientOdontogram_clinicId_updatedAt_idx" ON public."PatientOdontogram" USING btree ("clinicId", "updatedAt");

CREATE INDEX "PatientOdontogram_organizationId_updatedAt_idx" ON public."PatientOdontogram" USING btree ("organizationId", "updatedAt");

CREATE UNIQUE INDEX "PatientOdontogram_patientId_key" ON public."PatientOdontogram" USING btree ("patientId");

CREATE UNIQUE INDEX "Patient_organizationId_phone_key" ON public."Patient" USING btree ("organizationId", phone);

CREATE UNIQUE INDEX "Patient_portalUserId_key" ON public."Patient" USING btree ("portalUserId");

CREATE INDEX "PaymentPlanInstallment_dueAt_status_idx" ON public."PaymentPlanInstallment" USING btree ("dueAt", status);

CREATE UNIQUE INDEX "PaymentPlanInstallment_paymentPlanId_sequence_key" ON public."PaymentPlanInstallment" USING btree ("paymentPlanId", sequence);

CREATE INDEX "PaymentPlan_clinicId_status_idx" ON public."PaymentPlan" USING btree ("clinicId", status);

CREATE UNIQUE INDEX "PaymentPlan_organizationId_planNo_key" ON public."PaymentPlan" USING btree ("organizationId", "planNo");

CREATE INDEX "PaymentPlan_patientId_status_idx" ON public."PaymentPlan" USING btree ("patientId", status);

CREATE UNIQUE INDEX "PayrollLine_payrollRunId_staffProfileId_key" ON public."PayrollLine" USING btree ("payrollRunId", "staffProfileId");

CREATE INDEX "PayrollPolicy_clinicId_idx" ON public."PayrollPolicy" USING btree ("clinicId");

CREATE INDEX "PayrollPolicy_organizationId_active_idx" ON public."PayrollPolicy" USING btree ("organizationId", active);

CREATE UNIQUE INDEX "PayrollPolicy_organizationId_scopeKey_key" ON public."PayrollPolicy" USING btree ("organizationId", "scopeKey");

CREATE INDEX "PayrollRun_clinicId_periodStart_idx" ON public."PayrollRun" USING btree ("clinicId", "periodStart");

CREATE INDEX "PayrollRun_organizationId_periodStart_periodEnd_idx" ON public."PayrollRun" USING btree ("organizationId", "periodStart", "periodEnd");

CREATE INDEX "PrescriptionItem_prescriptionId_idx" ON public."PrescriptionItem" USING btree ("prescriptionId");

CREATE INDEX "PrescriptionTemplateItem_templateId_idx" ON public."PrescriptionTemplateItem" USING btree ("templateId");

CREATE INDEX "PrescriptionTemplate_clinicId_idx" ON public."PrescriptionTemplate" USING btree ("clinicId");

CREATE UNIQUE INDEX "PrescriptionTemplate_organizationId_code_key" ON public."PrescriptionTemplate" USING btree ("organizationId", code);

CREATE INDEX "Prescription_clinicId_createdAt_idx" ON public."Prescription" USING btree ("clinicId", "createdAt");

CREATE INDEX "Prescription_patientId_createdAt_idx" ON public."Prescription" USING btree ("patientId", "createdAt");

CREATE UNIQUE INDEX "Prescription_prescriptionNo_key" ON public."Prescription" USING btree ("prescriptionNo");

CREATE UNIQUE INDEX "PurchaseOrderLine_purchaseOrderId_itemId_key" ON public."PurchaseOrderLine" USING btree ("purchaseOrderId", "itemId");

CREATE INDEX "PurchaseOrder_clinicId_status_idx" ON public."PurchaseOrder" USING btree ("clinicId", status);

CREATE UNIQUE INDEX "PurchaseOrder_organizationId_poNo_key" ON public."PurchaseOrder" USING btree ("organizationId", "poNo");

CREATE INDEX "ReceiptAllocation_invoiceId_idx" ON public."ReceiptAllocation" USING btree ("invoiceId");

CREATE INDEX "ReceiptAllocation_invoiceItemId_idx" ON public."ReceiptAllocation" USING btree ("invoiceItemId");

CREATE INDEX "ReceiptAllocation_patientId_createdAt_idx" ON public."ReceiptAllocation" USING btree ("patientId", "createdAt");

CREATE INDEX "ReceiptAllocation_receiptId_idx" ON public."ReceiptAllocation" USING btree ("receiptId");

CREATE INDEX "ReceiptAllocation_treatmentServiceId_idx" ON public."ReceiptAllocation" USING btree ("treatmentServiceId");

CREATE INDEX "Receipt_clinicId_receivedAt_idx" ON public."Receipt" USING btree ("clinicId", "receivedAt");

CREATE UNIQUE INDEX "Receipt_organizationId_receiptNo_key" ON public."Receipt" USING btree ("organizationId", "receiptNo");

CREATE INDEX "Receipt_patientId_receivedAt_idx" ON public."Receipt" USING btree ("patientId", "receivedAt");

CREATE INDEX "SecurityRateLimitBucket_resetAt_idx" ON public."SecurityRateLimitBucket" USING btree ("resetAt");

CREATE INDEX "ServiceCatalogItem_categoryId_idx" ON public."ServiceCatalogItem" USING btree ("categoryId");

CREATE INDEX "ServiceCatalogItem_defaultCompensationRuleId_idx" ON public."ServiceCatalogItem" USING btree ("defaultCompensationRuleId");

CREATE UNIQUE INDEX "ServiceCatalogItem_organizationId_code_key" ON public."ServiceCatalogItem" USING btree ("organizationId", code);

CREATE INDEX "ServiceCatalogItem_organizationId_status_idx" ON public."ServiceCatalogItem" USING btree ("organizationId", status);

CREATE INDEX "ServiceCategory_organizationId_active_idx" ON public."ServiceCategory" USING btree ("organizationId", active);

CREATE UNIQUE INDEX "ServiceCategory_organizationId_code_key" ON public."ServiceCategory" USING btree ("organizationId", code);

CREATE UNIQUE INDEX "ServiceCompensationPoolRule_ruleId_pool_key" ON public."ServiceCompensationPoolRule" USING btree ("ruleId", pool);

CREATE INDEX "ServiceCompensationRule_organizationId_active_idx" ON public."ServiceCompensationRule" USING btree ("organizationId", active);

CREATE UNIQUE INDEX "ServiceCompensationRule_organizationId_code_version_key" ON public."ServiceCompensationRule" USING btree ("organizationId", code, version);

CREATE INDEX "ServiceCompensationRule_serviceId_active_idx" ON public."ServiceCompensationRule" USING btree ("serviceId", active);

CREATE UNIQUE INDEX "ServiceCompensationShare_poolRuleId_role_key" ON public."ServiceCompensationShare" USING btree ("poolRuleId", role);

CREATE INDEX "ServiceMaterial_inventoryItemId_idx" ON public."ServiceMaterial" USING btree ("inventoryItemId");

CREATE INDEX "ServiceMaterial_serviceId_idx" ON public."ServiceMaterial" USING btree ("serviceId");

CREATE INDEX "ServiceMedication_medicationId_idx" ON public."ServiceMedication" USING btree ("medicationId");

CREATE INDEX "ServiceMedication_serviceId_idx" ON public."ServiceMedication" USING btree ("serviceId");

CREATE INDEX "ServicePrice_clinicId_active_idx" ON public."ServicePrice" USING btree ("clinicId", active);

CREATE INDEX "ServicePrice_organizationId_effectiveFrom_idx" ON public."ServicePrice" USING btree ("organizationId", "effectiveFrom");

CREATE INDEX "ServicePrice_serviceId_active_idx" ON public."ServicePrice" USING btree ("serviceId", active);

CREATE INDEX "ServiceStep_organizationId_idx" ON public."ServiceStep" USING btree ("organizationId");

CREATE UNIQUE INDEX "ServiceStep_serviceId_sequence_key" ON public."ServiceStep" USING btree ("serviceId", sequence);

CREATE UNIQUE INDEX "Session_tokenHash_key" ON public."Session" USING btree ("tokenHash");

CREATE INDEX "Session_userId_expiresAt_idx" ON public."Session" USING btree ("userId", "expiresAt");

CREATE INDEX "SourceCommissionAccrual_clinicId_earnedAt_idx" ON public."SourceCommissionAccrual" USING btree ("clinicId", "earnedAt");

CREATE INDEX "SourceCommissionAccrual_organizationId_source_status_idx" ON public."SourceCommissionAccrual" USING btree ("organizationId", source, status);

CREATE INDEX "SourceCommissionAccrual_patientId_idx" ON public."SourceCommissionAccrual" USING btree ("patientId");

CREATE UNIQUE INDEX "SourceCommissionAccrual_receiptId_policyId_key" ON public."SourceCommissionAccrual" USING btree ("receiptId", "policyId");

CREATE INDEX "SourceCommissionPolicy_organizationId_active_idx" ON public."SourceCommissionPolicy" USING btree ("organizationId", active);

CREATE UNIQUE INDEX "SourceCommissionPolicy_organizationId_source_key" ON public."SourceCommissionPolicy" USING btree ("organizationId", source);

CREATE INDEX "StaffProfile_clinicId_idx" ON public."StaffProfile" USING btree ("clinicId");

CREATE UNIQUE INDEX "StaffProfile_organizationId_employeeCode_key" ON public."StaffProfile" USING btree ("organizationId", "employeeCode");

CREATE UNIQUE INDEX "StaffProfile_userId_key" ON public."StaffProfile" USING btree ("userId");

CREATE INDEX "StaffShift_clinicId_startsAt_idx" ON public."StaffShift" USING btree ("clinicId", "startsAt");

CREATE INDEX "StaffShift_staffProfileId_startsAt_idx" ON public."StaffShift" USING btree ("staffProfileId", "startsAt");

CREATE INDEX "SterilizationCycleInstrument_scope_instrument_idx" ON public."SterilizationCycleInstrument" USING btree ("organizationId", "clinicId", "instrumentId");

CREATE UNIQUE INDEX "SterilizationCycle_org_cycle_no_key" ON public."SterilizationCycle" USING btree ("organizationId", "cycleNo");

CREATE INDEX "SterilizationCycle_scope_status_created_idx" ON public."SterilizationCycle" USING btree ("organizationId", "clinicId", status, "createdAt");

CREATE UNIQUE INDEX "SterilizationInstrument_org_clinic_code_key" ON public."SterilizationInstrument" USING btree ("organizationId", "clinicId", code);

CREATE INDEX "SterilizationInstrument_scope_status_idx" ON public."SterilizationInstrument" USING btree ("organizationId", "clinicId", status);

CREATE INDEX "TreatmentServiceProgressEvent_clinicId_occurredAt_idx" ON public."TreatmentServiceProgressEvent" USING btree ("clinicId", "occurredAt");

CREATE INDEX "TreatmentServiceProgressEvent_consultantId_occurredAt_idx" ON public."TreatmentServiceProgressEvent" USING btree ("consultantId", "occurredAt");

CREATE INDEX "TreatmentServiceProgressEvent_performedById_occurredAt_idx" ON public."TreatmentServiceProgressEvent" USING btree ("performedById", "occurredAt");

CREATE INDEX "TreatmentServiceProgressEvent_treatmentServiceId_occurredAt_idx" ON public."TreatmentServiceProgressEvent" USING btree ("treatmentServiceId", "occurredAt");

CREATE INDEX "TreatmentService_clinicId_status_idx" ON public."TreatmentService" USING btree ("clinicId", status);

CREATE INDEX "TreatmentService_compensationRuleId_idx" ON public."TreatmentService" USING btree ("compensationRuleId");

CREATE INDEX "TreatmentService_createdById_idx" ON public."TreatmentService" USING btree ("createdById");

CREATE INDEX "TreatmentService_patientId_createdAt_idx" ON public."TreatmentService" USING btree ("patientId", "createdAt");

CREATE INDEX "TreatmentService_serviceCatalogItemId_idx" ON public."TreatmentService" USING btree ("serviceCatalogItemId");

CREATE INDEX "UserRoleAssignment_clinicId_role_active_idx" ON public."UserRoleAssignment" USING btree ("clinicId", role, active);

CREATE INDEX "UserRoleAssignment_organizationId_role_active_idx" ON public."UserRoleAssignment" USING btree ("organizationId", role, active);

CREATE UNIQUE INDEX "UserRoleAssignment_userId_role_scopeKey_key" ON public."UserRoleAssignment" USING btree ("userId", role, "scopeKey");

CREATE UNIQUE INDEX "User_email_key" ON public."User" USING btree (email);

CREATE INDEX "WorkItem_assignedToId_status_dueAt_idx" ON public."WorkItem" USING btree ("assignedToId", status, "dueAt");

CREATE INDEX "WorkItem_clinicId_status_dueAt_idx" ON public."WorkItem" USING btree ("clinicId", status, "dueAt");

CREATE INDEX "WorkItem_organizationId_status_dueAt_idx" ON public."WorkItem" USING btree ("organizationId", status, "dueAt");

CREATE INDEX "WorkItem_patientId_createdAt_idx" ON public."WorkItem" USING btree ("patientId", "createdAt");

CREATE INDEX "WorkItem_sourceKind_sourceId_idx" ON public."WorkItem" USING btree ("sourceKind", "sourceId");

CREATE TRIGGER "InvoiceItem_owner_scope_check" BEFORE INSERT OR UPDATE OF "organizationId", "clinicId", "patientId" ON public."InvoiceItem" FOR EACH ROW EXECUTE FUNCTION public.assert_billing_owner_scope();

CREATE TRIGGER "InvoiceItem_relation_scope_check" BEFORE INSERT OR UPDATE OF "organizationId", "clinicId", "patientId", "invoiceId", "treatmentServiceId" ON public."InvoiceItem" FOR EACH ROW EXECUTE FUNCTION public.assert_invoice_item_scope();

CREATE TRIGGER "Invoice_owner_scope_check" BEFORE INSERT OR UPDATE OF "organizationId", "clinicId", "patientId" ON public."Invoice" FOR EACH ROW EXECUTE FUNCTION public.assert_billing_owner_scope();

CREATE TRIGGER "PatientCreditBalance_owner_scope_check" BEFORE INSERT OR UPDATE OF "organizationId", "clinicId", "patientId" ON public."PatientCreditBalance" FOR EACH ROW EXECUTE FUNCTION public.assert_billing_owner_scope();

CREATE TRIGGER "Patient_portal_user_scope_check" BEFORE INSERT OR UPDATE OF "organizationId", "portalUserId" ON public."Patient" FOR EACH ROW EXECUTE FUNCTION public.assert_patient_portal_user_scope();

CREATE TRIGGER "ReceiptAllocation_relation_scope_check" BEFORE INSERT OR UPDATE OF "organizationId", "clinicId", "patientId", "receiptId", "invoiceId", "invoiceItemId", "treatmentServiceId" ON public."ReceiptAllocation" FOR EACH ROW EXECUTE FUNCTION public.assert_receipt_allocation_scope();

CREATE TRIGGER "Receipt_owner_scope_check" BEFORE INSERT OR UPDATE OF "organizationId", "clinicId", "patientId" ON public."Receipt" FOR EACH ROW EXECUTE FUNCTION public.assert_billing_owner_scope();

ALTER TABLE ONLY public."AccountingBudgetTarget"
    ADD CONSTRAINT "AccountingBudgetTarget_categoryId_fkey" FOREIGN KEY ("categoryId") REFERENCES public."AccountingCategory"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."AccountingBudgetTarget"
    ADD CONSTRAINT "AccountingBudgetTarget_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."AccountingBudgetTarget"
    ADD CONSTRAINT "AccountingBudgetTarget_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."AccountingCategory"
    ADD CONSTRAINT "AccountingCategory_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."AccountingEntry"
    ADD CONSTRAINT "AccountingEntry_categoryId_fkey" FOREIGN KEY ("categoryId") REFERENCES public."AccountingCategory"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."AccountingEntry"
    ADD CONSTRAINT "AccountingEntry_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."AccountingEntry"
    ADD CONSTRAINT "AccountingEntry_createdById_fkey" FOREIGN KEY ("createdById") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."AccountingEntry"
    ADD CONSTRAINT "AccountingEntry_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."Appointment"
    ADD CONSTRAINT "Appointment_chairId_fkey" FOREIGN KEY ("chairId") REFERENCES public."Chair"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."Appointment"
    ADD CONSTRAINT "Appointment_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."Appointment"
    ADD CONSTRAINT "Appointment_patientId_fkey" FOREIGN KEY ("patientId") REFERENCES public."Patient"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."Appointment"
    ADD CONSTRAINT "Appointment_providerId_fkey" FOREIGN KEY ("providerId") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."AttendanceLog"
    ADD CONSTRAINT "AttendanceLog_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."AttendanceLog"
    ADD CONSTRAINT "AttendanceLog_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."AttendanceLog"
    ADD CONSTRAINT "AttendanceLog_staffProfileId_fkey" FOREIGN KEY ("staffProfileId") REFERENCES public."StaffProfile"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."AuditLog"
    ADD CONSTRAINT "AuditLog_actorId_fkey" FOREIGN KEY ("actorId") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."AuditLog"
    ADD CONSTRAINT "AuditLog_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."Chain"
    ADD CONSTRAINT "Chain_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."Chain"
    ADD CONSTRAINT "Chain_ownerId_fkey" FOREIGN KEY ("ownerId") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."Chair"
    ADD CONSTRAINT "Chair_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."Clinic"
    ADD CONSTRAINT "Clinic_chainId_fkey" FOREIGN KEY ("chainId") REFERENCES public."Chain"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."Clinic"
    ADD CONSTRAINT "Clinic_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."ClinicalNote"
    ADD CONSTRAINT "ClinicalNote_authorId_fkey" FOREIGN KEY ("authorId") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."ClinicalNote"
    ADD CONSTRAINT "ClinicalNote_patientId_fkey" FOREIGN KEY ("patientId") REFERENCES public."Patient"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."CommunicationMessage"
    ADD CONSTRAINT "CommunicationMessage_senderUserId_fkey" FOREIGN KEY ("senderUserId") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."CommunicationMessage"
    ADD CONSTRAINT "CommunicationMessage_threadId_fkey" FOREIGN KEY ("threadId") REFERENCES public."CommunicationThread"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."CommunicationThread"
    ADD CONSTRAINT "CommunicationThread_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."CommunicationThread"
    ADD CONSTRAINT "CommunicationThread_leadId_fkey" FOREIGN KEY ("leadId") REFERENCES public."CrmLead"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."CommunicationThread"
    ADD CONSTRAINT "CommunicationThread_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."CommunicationThread"
    ADD CONSTRAINT "CommunicationThread_patientId_fkey" FOREIGN KEY ("patientId") REFERENCES public."Patient"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."CommunityPost"
    ADD CONSTRAINT "CommunityPost_authorId_fkey" FOREIGN KEY ("authorId") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."CommunityPost"
    ADD CONSTRAINT "CommunityPost_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."CommunityPost"
    ADD CONSTRAINT "CommunityPost_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."CompensationAccrualLine"
    ADD CONSTRAINT "CompensationAccrualLine_accrualId_fkey" FOREIGN KEY ("accrualId") REFERENCES public."CompensationAccrual"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."CompensationAccrualLine"
    ADD CONSTRAINT "CompensationAccrualLine_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."CompensationAccrualLine"
    ADD CONSTRAINT "CompensationAccrualLine_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."CompensationAccrualLine"
    ADD CONSTRAINT "CompensationAccrualLine_payrollLineId_fkey" FOREIGN KEY ("payrollLineId") REFERENCES public."PayrollLine"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."CompensationAccrualLine"
    ADD CONSTRAINT "CompensationAccrualLine_userId_fkey" FOREIGN KEY ("userId") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."CompensationAccrual"
    ADD CONSTRAINT "CompensationAccrual_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."CompensationAccrual"
    ADD CONSTRAINT "CompensationAccrual_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."CompensationAccrual"
    ADD CONSTRAINT "CompensationAccrual_payrollRunId_fkey" FOREIGN KEY ("payrollRunId") REFERENCES public."PayrollRun"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."CompensationAccrual"
    ADD CONSTRAINT "CompensationAccrual_progressEventId_fkey" FOREIGN KEY ("progressEventId") REFERENCES public."TreatmentServiceProgressEvent"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."CompensationAccrual"
    ADD CONSTRAINT "CompensationAccrual_ruleId_fkey" FOREIGN KEY ("ruleId") REFERENCES public."ServiceCompensationRule"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."CompensationAccrual"
    ADD CONSTRAINT "CompensationAccrual_treatmentServiceId_fkey" FOREIGN KEY ("treatmentServiceId") REFERENCES public."TreatmentService"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."CrmActivity"
    ADD CONSTRAINT "CrmActivity_actorId_fkey" FOREIGN KEY ("actorId") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."CrmActivity"
    ADD CONSTRAINT "CrmActivity_campaignId_fkey" FOREIGN KEY ("campaignId") REFERENCES public."CrmCampaign"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."CrmActivity"
    ADD CONSTRAINT "CrmActivity_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."CrmActivity"
    ADD CONSTRAINT "CrmActivity_leadId_fkey" FOREIGN KEY ("leadId") REFERENCES public."CrmLead"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."CrmActivity"
    ADD CONSTRAINT "CrmActivity_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."CrmActivity"
    ADD CONSTRAINT "CrmActivity_patientId_fkey" FOREIGN KEY ("patientId") REFERENCES public."Patient"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."CrmCampaign"
    ADD CONSTRAINT "CrmCampaign_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."CrmCampaign"
    ADD CONSTRAINT "CrmCampaign_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."CrmLead"
    ADD CONSTRAINT "CrmLead_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."CrmLead"
    ADD CONSTRAINT "CrmLead_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."CrmLead"
    ADD CONSTRAINT "CrmLead_ownerId_fkey" FOREIGN KEY ("ownerId") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."CrmLead"
    ADD CONSTRAINT "CrmLead_patientId_fkey" FOREIGN KEY ("patientId") REFERENCES public."Patient"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."DocumentSequence"
    ADD CONSTRAINT "DocumentSequence_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."DocumentSequence"
    ADD CONSTRAINT "DocumentSequence_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."EquipmentAsset"
    ADD CONSTRAINT "EquipmentAsset_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."EquipmentAsset"
    ADD CONSTRAINT "EquipmentAsset_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."FormTemplate"
    ADD CONSTRAINT "FormTemplate_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."FormTemplate"
    ADD CONSTRAINT "FormTemplate_createdById_fkey" FOREIGN KEY ("createdById") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."FormTemplate"
    ADD CONSTRAINT "FormTemplate_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."IntegrationConnection"
    ADD CONSTRAINT "IntegrationConnection_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."IntegrationConnection"
    ADD CONSTRAINT "IntegrationConnection_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."IntegrationCredential"
    ADD CONSTRAINT "IntegrationCredential_connection_scope_fkey" FOREIGN KEY ("connectionId", "organizationId") REFERENCES public."IntegrationConnection"(id, "organizationId") ON UPDATE RESTRICT ON DELETE CASCADE;

ALTER TABLE ONLY public."InventoryItemGroup"
    ADD CONSTRAINT "InventoryItemGroup_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."InventoryItemTag"
    ADD CONSTRAINT "InventoryItemTag_itemId_fkey" FOREIGN KEY ("itemId") REFERENCES public."InventoryItem"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."InventoryItemTag"
    ADD CONSTRAINT "InventoryItemTag_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."InventoryItemTag"
    ADD CONSTRAINT "InventoryItemTag_tagId_fkey" FOREIGN KEY ("tagId") REFERENCES public."InventoryTag"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."InventoryItem"
    ADD CONSTRAINT "InventoryItem_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."InventoryItem"
    ADD CONSTRAINT "InventoryItem_groupId_fkey" FOREIGN KEY ("groupId") REFERENCES public."InventoryItemGroup"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."InventoryItem"
    ADD CONSTRAINT "InventoryItem_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."InventoryItem"
    ADD CONSTRAINT "InventoryItem_supplierId_fkey" FOREIGN KEY ("supplierId") REFERENCES public."InventorySupplier"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."InventoryLot"
    ADD CONSTRAINT "InventoryLot_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."InventoryLot"
    ADD CONSTRAINT "InventoryLot_itemId_fkey" FOREIGN KEY ("itemId") REFERENCES public."InventoryItem"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."InventoryLot"
    ADD CONSTRAINT "InventoryLot_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."InventoryMovement"
    ADD CONSTRAINT "InventoryMovement_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."InventoryMovement"
    ADD CONSTRAINT "InventoryMovement_itemId_fkey" FOREIGN KEY ("itemId") REFERENCES public."InventoryItem"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."InventoryMovement"
    ADD CONSTRAINT "InventoryMovement_lotId_fkey" FOREIGN KEY ("lotId") REFERENCES public."InventoryLot"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."InventoryMovement"
    ADD CONSTRAINT "InventoryMovement_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."InventoryMovement"
    ADD CONSTRAINT "InventoryMovement_performedById_fkey" FOREIGN KEY ("performedById") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."InventorySupplier"
    ADD CONSTRAINT "InventorySupplier_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."InventoryTag"
    ADD CONSTRAINT "InventoryTag_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."InvoiceItem"
    ADD CONSTRAINT "InvoiceItem_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."InvoiceItem"
    ADD CONSTRAINT "InvoiceItem_invoiceId_fkey" FOREIGN KEY ("invoiceId") REFERENCES public."Invoice"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."InvoiceItem"
    ADD CONSTRAINT "InvoiceItem_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."InvoiceItem"
    ADD CONSTRAINT "InvoiceItem_patientId_fkey" FOREIGN KEY ("patientId") REFERENCES public."Patient"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."InvoiceItem"
    ADD CONSTRAINT "InvoiceItem_treatmentServiceId_fkey" FOREIGN KEY ("treatmentServiceId") REFERENCES public."TreatmentService"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."Invoice"
    ADD CONSTRAINT "Invoice_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."Invoice"
    ADD CONSTRAINT "Invoice_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."Invoice"
    ADD CONSTRAINT "Invoice_patientId_fkey" FOREIGN KEY ("patientId") REFERENCES public."Patient"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."JourneyCommentAttachment"
    ADD CONSTRAINT "JourneyCommentAttachment_commentId_fkey" FOREIGN KEY ("commentId") REFERENCES public."JourneyComment"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."JourneyComment"
    ADD CONSTRAINT "JourneyComment_authorId_fkey" FOREIGN KEY ("authorId") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."JourneyComment"
    ADD CONSTRAINT "JourneyComment_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."JourneyComment"
    ADD CONSTRAINT "JourneyComment_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."JourneyComment"
    ADD CONSTRAINT "JourneyComment_patientId_fkey" FOREIGN KEY ("patientId") REFERENCES public."Patient"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."LabCase"
    ADD CONSTRAINT "LabCase_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."LabCase"
    ADD CONSTRAINT "LabCase_clinicId_organizationId_fkey" FOREIGN KEY ("clinicId", "organizationId") REFERENCES public."Clinic"(id, "organizationId") ON UPDATE CASCADE;

ALTER TABLE ONLY public."LabCase"
    ADD CONSTRAINT "LabCase_clinicId_restrict_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."LabCase"
    ADD CONSTRAINT "LabCase_createdById_fkey" FOREIGN KEY ("createdById") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."LabCase"
    ADD CONSTRAINT "LabCase_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."LabCase"
    ADD CONSTRAINT "LabCase_organizationId_restrict_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."LabCase"
    ADD CONSTRAINT "LabCase_patientId_clinicId_organizationId_fkey" FOREIGN KEY ("patientId", "clinicId", "organizationId") REFERENCES public."Patient"(id, "clinicId", "organizationId") ON UPDATE CASCADE;

ALTER TABLE ONLY public."LabCase"
    ADD CONSTRAINT "LabCase_patientId_fkey" FOREIGN KEY ("patientId") REFERENCES public."Patient"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."LabCase"
    ADD CONSTRAINT "LabCase_patientId_restrict_fkey" FOREIGN KEY ("patientId") REFERENCES public."Patient"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."LabCase"
    ADD CONSTRAINT "LabCase_treatmentServiceId_fkey" FOREIGN KEY ("treatmentServiceId") REFERENCES public."TreatmentService"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."LearningAsset"
    ADD CONSTRAINT "LearningAsset_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."LearningAsset"
    ADD CONSTRAINT "LearningAsset_contentId_fkey" FOREIGN KEY ("contentId") REFERENCES public."LearningContent"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."LearningAsset"
    ADD CONSTRAINT "LearningAsset_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."LearningAsset"
    ADD CONSTRAINT "LearningAsset_uploadedById_fkey" FOREIGN KEY ("uploadedById") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."LearningContent"
    ADD CONSTRAINT "LearningContent_authorId_fkey" FOREIGN KEY ("authorId") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."LearningContent"
    ADD CONSTRAINT "LearningContent_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."LearningContent"
    ADD CONSTRAINT "LearningContent_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."LearningEnrollment"
    ADD CONSTRAINT "LearningEnrollment_assignedById_fkey" FOREIGN KEY ("assignedById") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."LearningEnrollment"
    ADD CONSTRAINT "LearningEnrollment_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."LearningEnrollment"
    ADD CONSTRAINT "LearningEnrollment_contentId_fkey" FOREIGN KEY ("contentId") REFERENCES public."LearningContent"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."LearningEnrollment"
    ADD CONSTRAINT "LearningEnrollment_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."LearningEnrollment"
    ADD CONSTRAINT "LearningEnrollment_userId_fkey" FOREIGN KEY ("userId") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."LeaveRequest"
    ADD CONSTRAINT "LeaveRequest_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."LeaveRequest"
    ADD CONSTRAINT "LeaveRequest_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."LeaveRequest"
    ADD CONSTRAINT "LeaveRequest_staffProfileId_fkey" FOREIGN KEY ("staffProfileId") REFERENCES public."StaffProfile"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."MaintenanceTask"
    ADD CONSTRAINT "MaintenanceTask_assetId_fkey" FOREIGN KEY ("assetId") REFERENCES public."EquipmentAsset"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."MaintenanceTask"
    ADD CONSTRAINT "MaintenanceTask_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."MaintenanceTask"
    ADD CONSTRAINT "MaintenanceTask_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."MedicationCatalogItem"
    ADD CONSTRAINT "MedicationCatalogItem_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."MobileDevice"
    ADD CONSTRAINT "MobileDevice_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."MobileDevice"
    ADD CONSTRAINT "MobileDevice_patientId_fkey" FOREIGN KEY ("patientId") REFERENCES public."Patient"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."MobileDevice"
    ADD CONSTRAINT "MobileDevice_userId_fkey" FOREIGN KEY ("userId") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."Notification"
    ADD CONSTRAINT "Notification_campaignId_fkey" FOREIGN KEY ("campaignId") REFERENCES public."CrmCampaign"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."Notification"
    ADD CONSTRAINT "Notification_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."Notification"
    ADD CONSTRAINT "Notification_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."Notification"
    ADD CONSTRAINT "Notification_patientId_fkey" FOREIGN KEY ("patientId") REFERENCES public."Patient"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."Notification"
    ADD CONSTRAINT "Notification_userId_fkey" FOREIGN KEY ("userId") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."PasswordResetToken"
    ADD CONSTRAINT "PasswordResetToken_createdById_fkey" FOREIGN KEY ("createdById") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."PasswordResetToken"
    ADD CONSTRAINT "PasswordResetToken_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PasswordResetToken"
    ADD CONSTRAINT "PasswordResetToken_userId_fkey" FOREIGN KEY ("userId") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."PatientConsent"
    ADD CONSTRAINT "PatientConsent_patientId_fkey" FOREIGN KEY ("patientId") REFERENCES public."Patient"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PatientCreditBalance"
    ADD CONSTRAINT "PatientCreditBalance_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PatientCreditBalance"
    ADD CONSTRAINT "PatientCreditBalance_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PatientCreditBalance"
    ADD CONSTRAINT "PatientCreditBalance_patientId_fkey" FOREIGN KEY ("patientId") REFERENCES public."Patient"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PatientFileObjectStage"
    ADD CONSTRAINT "PatientFileObjectStage_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PatientFileObjectStage"
    ADD CONSTRAINT "PatientFileObjectStage_clinicId_organizationId_fkey" FOREIGN KEY ("clinicId", "organizationId") REFERENCES public."Clinic"(id, "organizationId") ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PatientFileObjectStage"
    ADD CONSTRAINT "PatientFileObjectStage_committedPatientFileId_fkey" FOREIGN KEY ("committedPatientFileId") REFERENCES public."PatientFile"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."PatientFileObjectStage"
    ADD CONSTRAINT "PatientFileObjectStage_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PatientFileObjectStage"
    ADD CONSTRAINT "PatientFileObjectStage_patientId_clinicId_organizationId_fkey" FOREIGN KEY ("patientId", "clinicId", "organizationId") REFERENCES public."Patient"(id, "clinicId", "organizationId") ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PatientFileObjectStage"
    ADD CONSTRAINT "PatientFileObjectStage_patientId_fkey" FOREIGN KEY ("patientId") REFERENCES public."Patient"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PatientFileObjectStage"
    ADD CONSTRAINT "PatientFileObjectStage_uploadedById_fkey" FOREIGN KEY ("uploadedById") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."PatientFile"
    ADD CONSTRAINT "PatientFile_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PatientFile"
    ADD CONSTRAINT "PatientFile_clinicId_organizationId_fkey" FOREIGN KEY ("clinicId", "organizationId") REFERENCES public."Clinic"(id, "organizationId") ON UPDATE CASCADE;

ALTER TABLE ONLY public."PatientFile"
    ADD CONSTRAINT "PatientFile_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PatientFile"
    ADD CONSTRAINT "PatientFile_patientId_clinicId_organizationId_fkey" FOREIGN KEY ("patientId", "clinicId", "organizationId") REFERENCES public."Patient"(id, "clinicId", "organizationId") ON UPDATE CASCADE;

ALTER TABLE ONLY public."PatientFile"
    ADD CONSTRAINT "PatientFile_patientId_fkey" FOREIGN KEY ("patientId") REFERENCES public."Patient"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PatientFile"
    ADD CONSTRAINT "PatientFile_uploadedById_fkey" FOREIGN KEY ("uploadedById") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."PatientForm"
    ADD CONSTRAINT "PatientForm_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."PatientForm"
    ADD CONSTRAINT "PatientForm_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PatientForm"
    ADD CONSTRAINT "PatientForm_patientId_fkey" FOREIGN KEY ("patientId") REFERENCES public."Patient"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PatientForm"
    ADD CONSTRAINT "PatientForm_requestedById_fkey" FOREIGN KEY ("requestedById") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."PatientForm"
    ADD CONSTRAINT "PatientForm_templateId_fkey" FOREIGN KEY ("templateId") REFERENCES public."FormTemplate"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PatientJourneyState"
    ADD CONSTRAINT "PatientJourneyState_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PatientJourneyState"
    ADD CONSTRAINT "PatientJourneyState_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PatientJourneyState"
    ADD CONSTRAINT "PatientJourneyState_patientId_fkey" FOREIGN KEY ("patientId") REFERENCES public."Patient"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PatientJourneyState"
    ADD CONSTRAINT "PatientJourneyState_updatedById_fkey" FOREIGN KEY ("updatedById") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."PatientOdontogramRevision"
    ADD CONSTRAINT "PatientOdontogramRevision_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PatientOdontogramRevision"
    ADD CONSTRAINT "PatientOdontogramRevision_createdById_fkey" FOREIGN KEY ("createdById") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."PatientOdontogramRevision"
    ADD CONSTRAINT "PatientOdontogramRevision_odontogramId_fkey" FOREIGN KEY ("odontogramId") REFERENCES public."PatientOdontogram"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."PatientOdontogramRevision"
    ADD CONSTRAINT "PatientOdontogramRevision_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PatientOdontogramRevision"
    ADD CONSTRAINT "PatientOdontogramRevision_patientId_fkey" FOREIGN KEY ("patientId") REFERENCES public."Patient"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."PatientOdontogram"
    ADD CONSTRAINT "PatientOdontogram_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PatientOdontogram"
    ADD CONSTRAINT "PatientOdontogram_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PatientOdontogram"
    ADD CONSTRAINT "PatientOdontogram_patientId_fkey" FOREIGN KEY ("patientId") REFERENCES public."Patient"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."PatientOdontogram"
    ADD CONSTRAINT "PatientOdontogram_updatedById_fkey" FOREIGN KEY ("updatedById") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."Patient"
    ADD CONSTRAINT "Patient_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."Patient"
    ADD CONSTRAINT "Patient_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."Patient"
    ADD CONSTRAINT "Patient_portalUserId_fkey" FOREIGN KEY ("portalUserId") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."PaymentPlanInstallment"
    ADD CONSTRAINT "PaymentPlanInstallment_paymentPlanId_fkey" FOREIGN KEY ("paymentPlanId") REFERENCES public."PaymentPlan"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."PaymentPlan"
    ADD CONSTRAINT "PaymentPlan_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PaymentPlan"
    ADD CONSTRAINT "PaymentPlan_createdById_fkey" FOREIGN KEY ("createdById") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."PaymentPlan"
    ADD CONSTRAINT "PaymentPlan_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PaymentPlan"
    ADD CONSTRAINT "PaymentPlan_patientId_fkey" FOREIGN KEY ("patientId") REFERENCES public."Patient"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."Payment"
    ADD CONSTRAINT "Payment_invoiceId_fkey" FOREIGN KEY ("invoiceId") REFERENCES public."Invoice"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PayrollLine"
    ADD CONSTRAINT "PayrollLine_payrollRunId_fkey" FOREIGN KEY ("payrollRunId") REFERENCES public."PayrollRun"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."PayrollLine"
    ADD CONSTRAINT "PayrollLine_staffProfileId_fkey" FOREIGN KEY ("staffProfileId") REFERENCES public."StaffProfile"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PayrollPolicy"
    ADD CONSTRAINT "PayrollPolicy_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."PayrollPolicy"
    ADD CONSTRAINT "PayrollPolicy_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PayrollRun"
    ADD CONSTRAINT "PayrollRun_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."PayrollRun"
    ADD CONSTRAINT "PayrollRun_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PostComment"
    ADD CONSTRAINT "PostComment_authorId_fkey" FOREIGN KEY ("authorId") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PostComment"
    ADD CONSTRAINT "PostComment_postId_fkey" FOREIGN KEY ("postId") REFERENCES public."CommunityPost"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PrescriptionItem"
    ADD CONSTRAINT "PrescriptionItem_medicationId_fkey" FOREIGN KEY ("medicationId") REFERENCES public."MedicationCatalogItem"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."PrescriptionItem"
    ADD CONSTRAINT "PrescriptionItem_prescriptionId_fkey" FOREIGN KEY ("prescriptionId") REFERENCES public."Prescription"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."PrescriptionTemplateItem"
    ADD CONSTRAINT "PrescriptionTemplateItem_medicationId_fkey" FOREIGN KEY ("medicationId") REFERENCES public."MedicationCatalogItem"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."PrescriptionTemplateItem"
    ADD CONSTRAINT "PrescriptionTemplateItem_templateId_fkey" FOREIGN KEY ("templateId") REFERENCES public."PrescriptionTemplate"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."PrescriptionTemplate"
    ADD CONSTRAINT "PrescriptionTemplate_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."PrescriptionTemplate"
    ADD CONSTRAINT "PrescriptionTemplate_createdById_fkey" FOREIGN KEY ("createdById") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."PrescriptionTemplate"
    ADD CONSTRAINT "PrescriptionTemplate_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."Prescription"
    ADD CONSTRAINT "Prescription_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."Prescription"
    ADD CONSTRAINT "Prescription_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."Prescription"
    ADD CONSTRAINT "Prescription_patientId_fkey" FOREIGN KEY ("patientId") REFERENCES public."Patient"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."Prescription"
    ADD CONSTRAINT "Prescription_prescriberId_fkey" FOREIGN KEY ("prescriberId") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PurchaseOrderLine"
    ADD CONSTRAINT "PurchaseOrderLine_itemId_fkey" FOREIGN KEY ("itemId") REFERENCES public."InventoryItem"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PurchaseOrderLine"
    ADD CONSTRAINT "PurchaseOrderLine_purchaseOrderId_fkey" FOREIGN KEY ("purchaseOrderId") REFERENCES public."PurchaseOrder"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."PurchaseOrder"
    ADD CONSTRAINT "PurchaseOrder_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."PurchaseOrder"
    ADD CONSTRAINT "PurchaseOrder_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."PurchaseOrder"
    ADD CONSTRAINT "PurchaseOrder_supplierId_fkey" FOREIGN KEY ("supplierId") REFERENCES public."InventorySupplier"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."ReceiptAllocation"
    ADD CONSTRAINT "ReceiptAllocation_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."ReceiptAllocation"
    ADD CONSTRAINT "ReceiptAllocation_invoiceId_fkey" FOREIGN KEY ("invoiceId") REFERENCES public."Invoice"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."ReceiptAllocation"
    ADD CONSTRAINT "ReceiptAllocation_invoiceItemId_fkey" FOREIGN KEY ("invoiceItemId") REFERENCES public."InvoiceItem"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."ReceiptAllocation"
    ADD CONSTRAINT "ReceiptAllocation_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."ReceiptAllocation"
    ADD CONSTRAINT "ReceiptAllocation_patientId_fkey" FOREIGN KEY ("patientId") REFERENCES public."Patient"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."ReceiptAllocation"
    ADD CONSTRAINT "ReceiptAllocation_receiptId_fkey" FOREIGN KEY ("receiptId") REFERENCES public."Receipt"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."ReceiptAllocation"
    ADD CONSTRAINT "ReceiptAllocation_treatmentServiceId_fkey" FOREIGN KEY ("treatmentServiceId") REFERENCES public."TreatmentService"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."Receipt"
    ADD CONSTRAINT "Receipt_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."Receipt"
    ADD CONSTRAINT "Receipt_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."Receipt"
    ADD CONSTRAINT "Receipt_patientId_fkey" FOREIGN KEY ("patientId") REFERENCES public."Patient"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."ServiceCatalogItem"
    ADD CONSTRAINT "ServiceCatalogItem_categoryId_fkey" FOREIGN KEY ("categoryId") REFERENCES public."ServiceCategory"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."ServiceCatalogItem"
    ADD CONSTRAINT "ServiceCatalogItem_defaultCompensationRuleId_fkey" FOREIGN KEY ("defaultCompensationRuleId") REFERENCES public."ServiceCompensationRule"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."ServiceCatalogItem"
    ADD CONSTRAINT "ServiceCatalogItem_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."ServiceCategory"
    ADD CONSTRAINT "ServiceCategory_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."ServiceCompensationPoolRule"
    ADD CONSTRAINT "ServiceCompensationPoolRule_ruleId_fkey" FOREIGN KEY ("ruleId") REFERENCES public."ServiceCompensationRule"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."ServiceCompensationRule"
    ADD CONSTRAINT "ServiceCompensationRule_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."ServiceCompensationRule"
    ADD CONSTRAINT "ServiceCompensationRule_serviceId_fkey" FOREIGN KEY ("serviceId") REFERENCES public."ServiceCatalogItem"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."ServiceCompensationShare"
    ADD CONSTRAINT "ServiceCompensationShare_poolRuleId_fkey" FOREIGN KEY ("poolRuleId") REFERENCES public."ServiceCompensationPoolRule"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."ServiceMaterial"
    ADD CONSTRAINT "ServiceMaterial_inventoryItemId_fkey" FOREIGN KEY ("inventoryItemId") REFERENCES public."InventoryItem"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."ServiceMaterial"
    ADD CONSTRAINT "ServiceMaterial_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."ServiceMaterial"
    ADD CONSTRAINT "ServiceMaterial_serviceId_fkey" FOREIGN KEY ("serviceId") REFERENCES public."ServiceCatalogItem"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."ServiceMedication"
    ADD CONSTRAINT "ServiceMedication_medicationId_fkey" FOREIGN KEY ("medicationId") REFERENCES public."MedicationCatalogItem"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."ServiceMedication"
    ADD CONSTRAINT "ServiceMedication_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."ServiceMedication"
    ADD CONSTRAINT "ServiceMedication_serviceId_fkey" FOREIGN KEY ("serviceId") REFERENCES public."ServiceCatalogItem"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."ServicePrice"
    ADD CONSTRAINT "ServicePrice_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."ServicePrice"
    ADD CONSTRAINT "ServicePrice_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."ServicePrice"
    ADD CONSTRAINT "ServicePrice_serviceId_fkey" FOREIGN KEY ("serviceId") REFERENCES public."ServiceCatalogItem"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."ServiceStep"
    ADD CONSTRAINT "ServiceStep_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."ServiceStep"
    ADD CONSTRAINT "ServiceStep_serviceId_fkey" FOREIGN KEY ("serviceId") REFERENCES public."ServiceCatalogItem"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."Session"
    ADD CONSTRAINT "Session_userId_fkey" FOREIGN KEY ("userId") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."SourceCommissionAccrual"
    ADD CONSTRAINT "SourceCommissionAccrual_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."SourceCommissionAccrual"
    ADD CONSTRAINT "SourceCommissionAccrual_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."SourceCommissionAccrual"
    ADD CONSTRAINT "SourceCommissionAccrual_patientId_fkey" FOREIGN KEY ("patientId") REFERENCES public."Patient"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."SourceCommissionAccrual"
    ADD CONSTRAINT "SourceCommissionAccrual_policyId_fkey" FOREIGN KEY ("policyId") REFERENCES public."SourceCommissionPolicy"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."SourceCommissionAccrual"
    ADD CONSTRAINT "SourceCommissionAccrual_receiptId_fkey" FOREIGN KEY ("receiptId") REFERENCES public."Receipt"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."SourceCommissionPolicy"
    ADD CONSTRAINT "SourceCommissionPolicy_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."StaffProfile"
    ADD CONSTRAINT "StaffProfile_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."StaffProfile"
    ADD CONSTRAINT "StaffProfile_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."StaffProfile"
    ADD CONSTRAINT "StaffProfile_userId_fkey" FOREIGN KEY ("userId") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."StaffShift"
    ADD CONSTRAINT "StaffShift_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."StaffShift"
    ADD CONSTRAINT "StaffShift_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."StaffShift"
    ADD CONSTRAINT "StaffShift_staffProfileId_fkey" FOREIGN KEY ("staffProfileId") REFERENCES public."StaffProfile"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."SterilizationCycleInstrument"
    ADD CONSTRAINT "SterilizationCycleInstrument_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."SterilizationCycleInstrument"
    ADD CONSTRAINT "SterilizationCycleInstrument_clinic_organization_fkey" FOREIGN KEY ("clinicId", "organizationId") REFERENCES public."Clinic"(id, "organizationId") ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."SterilizationCycleInstrument"
    ADD CONSTRAINT "SterilizationCycleInstrument_clinic_restrict_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."SterilizationCycleInstrument"
    ADD CONSTRAINT "SterilizationCycleInstrument_cycleId_fkey" FOREIGN KEY ("cycleId") REFERENCES public."SterilizationCycle"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."SterilizationCycleInstrument"
    ADD CONSTRAINT "SterilizationCycleInstrument_cycle_restrict_fkey" FOREIGN KEY ("cycleId") REFERENCES public."SterilizationCycle"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."SterilizationCycleInstrument"
    ADD CONSTRAINT "SterilizationCycleInstrument_cycle_scope_fkey" FOREIGN KEY ("cycleId", "organizationId", "clinicId") REFERENCES public."SterilizationCycle"(id, "organizationId", "clinicId") ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."SterilizationCycleInstrument"
    ADD CONSTRAINT "SterilizationCycleInstrument_instrumentId_fkey" FOREIGN KEY ("instrumentId") REFERENCES public."SterilizationInstrument"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."SterilizationCycleInstrument"
    ADD CONSTRAINT "SterilizationCycleInstrument_instrument_scope_fkey" FOREIGN KEY ("instrumentId", "organizationId", "clinicId") REFERENCES public."SterilizationInstrument"(id, "organizationId", "clinicId") ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."SterilizationCycleInstrument"
    ADD CONSTRAINT "SterilizationCycleInstrument_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."SterilizationCycleInstrument"
    ADD CONSTRAINT "SterilizationCycleInstrument_organization_restrict_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."SterilizationCycle"
    ADD CONSTRAINT "SterilizationCycle_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."SterilizationCycle"
    ADD CONSTRAINT "SterilizationCycle_clinicId_organizationId_fkey" FOREIGN KEY ("clinicId", "organizationId") REFERENCES public."Clinic"(id, "organizationId") ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."SterilizationCycle"
    ADD CONSTRAINT "SterilizationCycle_clinicId_restrict_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."SterilizationCycle"
    ADD CONSTRAINT "SterilizationCycle_createdById_fkey" FOREIGN KEY ("createdById") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."SterilizationCycle"
    ADD CONSTRAINT "SterilizationCycle_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."SterilizationCycle"
    ADD CONSTRAINT "SterilizationCycle_organizationId_restrict_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."SterilizationInstrument"
    ADD CONSTRAINT "SterilizationInstrument_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."SterilizationInstrument"
    ADD CONSTRAINT "SterilizationInstrument_clinicId_organizationId_fkey" FOREIGN KEY ("clinicId", "organizationId") REFERENCES public."Clinic"(id, "organizationId") ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."SterilizationInstrument"
    ADD CONSTRAINT "SterilizationInstrument_clinicId_restrict_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."SterilizationInstrument"
    ADD CONSTRAINT "SterilizationInstrument_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."SterilizationInstrument"
    ADD CONSTRAINT "SterilizationInstrument_organizationId_restrict_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."TreatmentPhase"
    ADD CONSTRAINT "TreatmentPhase_treatmentPlanId_fkey" FOREIGN KEY ("treatmentPlanId") REFERENCES public."TreatmentPlan"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."TreatmentPlan"
    ADD CONSTRAINT "TreatmentPlan_patientId_fkey" FOREIGN KEY ("patientId") REFERENCES public."Patient"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."TreatmentServiceProgressEvent"
    ADD CONSTRAINT "TreatmentServiceProgressEvent_assistantPrimaryId_fkey" FOREIGN KEY ("assistantPrimaryId") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."TreatmentServiceProgressEvent"
    ADD CONSTRAINT "TreatmentServiceProgressEvent_assistantSecondaryId_fkey" FOREIGN KEY ("assistantSecondaryId") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."TreatmentServiceProgressEvent"
    ADD CONSTRAINT "TreatmentServiceProgressEvent_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."TreatmentServiceProgressEvent"
    ADD CONSTRAINT "TreatmentServiceProgressEvent_clinicalSupportId_fkey" FOREIGN KEY ("clinicalSupportId") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."TreatmentServiceProgressEvent"
    ADD CONSTRAINT "TreatmentServiceProgressEvent_consultantId_fkey" FOREIGN KEY ("consultantId") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."TreatmentServiceProgressEvent"
    ADD CONSTRAINT "TreatmentServiceProgressEvent_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."TreatmentServiceProgressEvent"
    ADD CONSTRAINT "TreatmentServiceProgressEvent_performedById_fkey" FOREIGN KEY ("performedById") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."TreatmentServiceProgressEvent"
    ADD CONSTRAINT "TreatmentServiceProgressEvent_treatmentServiceId_fkey" FOREIGN KEY ("treatmentServiceId") REFERENCES public."TreatmentService"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."TreatmentService"
    ADD CONSTRAINT "TreatmentService_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."TreatmentService"
    ADD CONSTRAINT "TreatmentService_compensationRuleId_fkey" FOREIGN KEY ("compensationRuleId") REFERENCES public."ServiceCompensationRule"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."TreatmentService"
    ADD CONSTRAINT "TreatmentService_createdById_fkey" FOREIGN KEY ("createdById") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."TreatmentService"
    ADD CONSTRAINT "TreatmentService_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."TreatmentService"
    ADD CONSTRAINT "TreatmentService_patientId_fkey" FOREIGN KEY ("patientId") REFERENCES public."Patient"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."TreatmentService"
    ADD CONSTRAINT "TreatmentService_serviceCatalogItemId_fkey" FOREIGN KEY ("serviceCatalogItemId") REFERENCES public."ServiceCatalogItem"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."TreatmentService"
    ADD CONSTRAINT "TreatmentService_treatmentPlanId_fkey" FOREIGN KEY ("treatmentPlanId") REFERENCES public."TreatmentPlan"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."UserClinic"
    ADD CONSTRAINT "UserClinic_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."UserClinic"
    ADD CONSTRAINT "UserClinic_userId_fkey" FOREIGN KEY ("userId") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."UserRoleAssignment"
    ADD CONSTRAINT "UserRoleAssignment_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."UserRoleAssignment"
    ADD CONSTRAINT "UserRoleAssignment_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."UserRoleAssignment"
    ADD CONSTRAINT "UserRoleAssignment_userId_fkey" FOREIGN KEY ("userId") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE CASCADE;

ALTER TABLE ONLY public."User"
    ADD CONSTRAINT "User_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."WorkItem"
    ADD CONSTRAINT "WorkItem_assignedToId_fkey" FOREIGN KEY ("assignedToId") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."WorkItem"
    ADD CONSTRAINT "WorkItem_clinicId_fkey" FOREIGN KEY ("clinicId") REFERENCES public."Clinic"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."WorkItem"
    ADD CONSTRAINT "WorkItem_completedById_fkey" FOREIGN KEY ("completedById") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."WorkItem"
    ADD CONSTRAINT "WorkItem_createdById_fkey" FOREIGN KEY ("createdById") REFERENCES public."User"(id) ON UPDATE CASCADE ON DELETE SET NULL;

ALTER TABLE ONLY public."WorkItem"
    ADD CONSTRAINT "WorkItem_organizationId_fkey" FOREIGN KEY ("organizationId") REFERENCES public."Organization"(id) ON UPDATE CASCADE ON DELETE RESTRICT;

ALTER TABLE ONLY public."WorkItem"
    ADD CONSTRAINT "WorkItem_patientId_fkey" FOREIGN KEY ("patientId") REFERENCES public."Patient"(id) ON UPDATE CASCADE ON DELETE SET NULL;
\ir search.sql
\ir search-indexes.sql
CREATE INDEX cd_patient_directory ON public."Patient" ("organizationId","clinicId","fullName",id);
CREATE INDEX cd_patient_visits ON public."Appointment" ("patientId","clinicId","startsAt");
CREATE INDEX cd_open_visits ON public."Appointment" ("clinicId","startsAt") WHERE status IN ('ARRIVED','IN_CHAIR');
COMMIT;
