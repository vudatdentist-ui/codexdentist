-- Every patient gets a code of their own. Until now it was worked out from the record's id, so
-- two patients could show the same one.
ALTER TABLE "Organization" ADD COLUMN "lastPatientNumber" INTEGER;
ALTER TABLE "Patient" ADD COLUMN "patientCode" TEXT;

CREATE FUNCTION "next_patient_code"(organization TEXT) RETURNS TEXT LANGUAGE plpgsql AS $$
DECLARE
  code TEXT;
BEGIN
  LOOP
    UPDATE "Organization" SET "lastPatientNumber" = COALESCE("lastPatientNumber", 0) + 1
    WHERE "id" = organization
    RETURNING 'PT' || lpad("lastPatientNumber"::text, GREATEST(6, length("lastPatientNumber"::text)), '0') INTO code;
    EXIT WHEN code IS NULL
      OR NOT EXISTS (SELECT 1 FROM "Patient" WHERE "organizationId" = organization AND "patientCode" = code);
  END LOOP;
  RETURN code;
END;
$$;

-- In the database, so that no way of adding a patient can leave the code out.
CREATE FUNCTION "assign_patient_code"() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
  IF NEW."patientCode" IS NULL THEN
    NEW."patientCode" := "next_patient_code"(NEW."organizationId");
  END IF;
  RETURN NEW;
END;
$$;

-- The code already printed stays with the oldest record that shows it.
UPDATE "Patient" p SET "patientCode" = shown.code
FROM (
  SELECT "id", 'PT' || lpad(digits, 6, '0') AS code,
         row_number() OVER (PARTITION BY "organizationId", lpad(digits, 6, '0') ORDER BY "createdAt", "id") AS place
  FROM (
    SELECT "id", "organizationId", "createdAt", right(regexp_replace("id", '[^0-9]', '', 'g'), 6) AS digits FROM "Patient"
  ) ids
  WHERE digits <> ''
) shown
WHERE shown."id" = p."id" AND shown.place = 1;

CREATE UNIQUE INDEX "Patient_organizationId_patientCode_key" ON "Patient"("organizationId", "patientCode");

DO $$
DECLARE
  person RECORD;
BEGIN
  FOR person IN SELECT "id", "organizationId" FROM "Patient" WHERE "patientCode" IS NULL ORDER BY "createdAt", "id" LOOP
    UPDATE "Patient" SET "patientCode" = "next_patient_code"(person."organizationId") WHERE "id" = person."id";
  END LOOP;
END;
$$;

CREATE TRIGGER "Patient_assign_code" BEFORE INSERT ON "Patient" FOR EACH ROW EXECUTE FUNCTION "assign_patient_code"();

-- A receipt sent twice is recorded once.
ALTER TABLE "Receipt" ADD COLUMN "requestKey" TEXT;
CREATE UNIQUE INDEX "Receipt_organizationId_requestKey_key" ON "Receipt"("organizationId", "requestKey");

-- A mistaken entry stays in the books, struck out, with its reason.
ALTER TABLE "AccountingEntry" ADD COLUMN "voidedAt" TIMESTAMP(3);
ALTER TABLE "AccountingEntry" ADD COLUMN "voidedById" TEXT;
ALTER TABLE "AccountingEntry" ADD COLUMN "voidReason" TEXT;

-- Money paid on the invoice of one treatment is money collected for that treatment.
UPDATE "ReceiptAllocation" ra SET "treatmentServiceId" = line."treatmentServiceId", "invoiceItemId" = line."id"
FROM "InvoiceItem" line
WHERE ra."invoiceId" = line."invoiceId" AND ra."treatmentServiceId" IS NULL AND line."treatmentServiceId" IS NOT NULL
  AND NOT EXISTS (SELECT 1 FROM "InvoiceItem" other WHERE other."invoiceId" = line."invoiceId" AND other."id" <> line."id");

-- A service belongs to a group and no screen creates groups. New clinics get these when they are created; clinics that
-- have none could not add a service, so they get them here.
INSERT INTO "ServiceCategory" ("id", "organizationId", "code", "name", "nameEn", "sortOrder", "active", "createdAt", "updatedAt")
SELECT 'scat_' || md5(o."id" || '/' || g.code), o."id", g.code, g.name, g.name_en, g.place * 10, true, now(), now()
FROM "Organization" o CROSS JOIN (VALUES
  (1, 'GENERAL', 'Khám, tư vấn', 'Exams and consultation'),
  (2, 'PREVENTIVE', 'Cạo vôi, dự phòng', 'Cleaning and prevention'),
  (3, 'RESTORATIVE', 'Trám, phục hồi', 'Fillings and restoration'),
  (4, 'ENDO', 'Nội nha', 'Endodontics'),
  (5, 'PERIO', 'Nha chu', 'Periodontics'),
  (6, 'SURGERY', 'Nhổ răng, tiểu phẫu', 'Extractions and minor surgery'),
  (7, 'PROSTHO', 'Phục hình, răng sứ', 'Crowns and prosthetics'),
  (8, 'IMPLANT', 'Implant', 'Implants'),
  (9, 'ORTHO', 'Chỉnh nha', 'Orthodontics'),
  (10, 'PEDO', 'Răng trẻ em', 'Children''s dentistry'),
  (11, 'COSMETIC', 'Tẩy trắng, thẩm mỹ', 'Whitening and cosmetic'),
  (12, 'OTHER', 'Khác', 'Other')
) AS g(place, code, name, name_en)
WHERE NOT EXISTS (SELECT 1 FROM "ServiceCategory" c WHERE c."organizationId" = o."id");
