BEGIN;
SET LOCAL TIME ZONE 'UTC';
DO $$ BEGIN
 IF current_database() <> 'app_copy' OR EXISTS(SELECT FROM "Organization") THEN
   RAISE EXCEPTION 'Requires an empty, disposable app_copy';
 END IF;
END $$;
CREATE ROLE cd_trial LOGIN PASSWORD :'trial_password';
\ir ../trial.sql
CREATE ROLE cd_test LOGIN PASSWORD :'runtime_password';
\set runtime_role cd_test
\ir ../runtime.sql

INSERT INTO "Organization"(id,name,"updatedAt") VALUES ('o','Test A',now()),('other','Test B',now());
INSERT INTO "Clinic"(id,name,"organizationId",city,address,"updatedAt") VALUES
 ('a','Hà Nội','o','Hà Nội','A',now()),('b','Huế','o','Huế','B',now()),('c','Đà Nẵng','other','Đà Nẵng','C',now());
INSERT INTO "User"(id,"organizationId",email,"fullName",role,"passwordHash","updatedAt")
 SELECT id,'o',id||'@example.invalid',label,role::"UserRole",
 'pbkdf2_sha256$310000$test_only$341e351fce9d355066a419c214a08e366b4950ce0c44e3bdd2af59e29c35a2ae',now()
 FROM (VALUES ('owner','Quản lý','OWNER'),('staff','Bác sĩ An','OWNER'),('doc','Bác sĩ Minh','DENTIST'),('desk','Lễ tân','FRONT_DESK')) v(id,label,role);
INSERT INTO "UserClinic"("userId","clinicId") VALUES('owner','a'),('staff','a'),('doc','a'),('desk','a');
INSERT INTO "UserRoleAssignment"(id,"organizationId","userId","clinicId",role,"scopeKey","updatedAt")
 VALUES('scope','o','staff','a','DENTIST','a',now()),('second','o','staff','b','OWNER','b',now());
INSERT INTO "User"(id,"organizationId",email,"fullName",role,"passwordHash","updatedAt")
 SELECT v.id,'other',v.id||'@example.invalid',v.id,'OWNER',"passwordHash",now()
 FROM "User" CROSS JOIN (VALUES ('globalowner'),('revokedowner')) v(id) WHERE "User".id='owner';
INSERT INTO "UserRoleAssignment"(id,"organizationId","userId",role,active)
 VALUES('globalowner','other','globalowner','OWNER',true),('revokedowner','other','revokedowner','OWNER',false);
INSERT INTO "User"(id,"organizationId",email,"fullName",role,"passwordHash","updatedAt")
 SELECT 'reserved','other','reserved@example.invalid','Platform','OWNER',"passwordHash",now() FROM "User" WHERE id='owner';
INSERT INTO "UserRoleAssignment"(id,"organizationId","userId",role)
 VALUES('reserved','other','reserved','OWNER');
INSERT INTO "Chair"(id,name,"clinicId") VALUES ('one','Ghế 1','a'),('two','Ghế 2','b');
INSERT INTO "Patient"(id,"fullName",phone,"organizationId","clinicId","updatedAt") VALUES
 ('p001','An Bình','0900000000','o','a',now()),('p002','Bảo Minh','0900000001','o','a',now()),
 ('p003','Chi nhánh khác','0900000002','o','b',now()),('p004','Tổ chức khác','0900000003','other','c',now());
INSERT INTO "TreatmentService"(id,"organizationId","clinicId","patientId","createdById","serviceName","serviceCode","finalPrice","currentProgressPercent",status,"updatedAt")
 SELECT id,'o','a','p001','doc','Dịch vụ '||id,id,price,progress,status::"TreatmentServiceStatus",now()
 FROM (VALUES('s1',3000000,30,'IN_PROGRESS'),('s2',3000000,0,'PLANNED'),('s3',5000000,40,'CANCELLED')) v(id,price,progress,status);
INSERT INTO "Receipt"(id,"organizationId","clinicId","patientId","receiptNo",method,amount,"allocatedAmount","unallocatedAmount","updatedAt")
 VALUES('r1','o','a','p001','R1','cash',750000,750000,0,now()),('r2','o','a','p001','R2','credit_balance',250000,250000,0,now());
INSERT INTO "ReceiptAllocation"(id,"organizationId","clinicId","patientId","receiptId","treatmentServiceId",amount,"updatedAt")
 VALUES('a1','o','a','p001','r1','s1',750000,now()),('a2','o','a','p001','r2','s2',250000,now());
INSERT INTO "InventorySupplier"(id,"organizationId",code,name,"updatedAt")
 VALUES ('supply','o','NCC01','Thiết bị Hà Nội',now());
INSERT INTO "InventoryItem"(id,"organizationId","clinicId","supplierId",code,name,category,unit,"minimumStock","onHandQuantity","updatedAt")
 VALUES ('item','o','a','supply','VT01','Găng tay','Vật tư','hộp',10,4,now()),
        ('hidden','o','b',NULL,'VT02','Vật tư Huế','Vật tư','hộp',10,1,now());
INSERT INTO "InventoryLot"(id,"organizationId","clinicId","itemId","lotNo","expiresAt","quantityOnHand","updatedAt")
 VALUES ('lot','o','a','item','LOT01',now()+interval '20 days',4,now());
INSERT INTO "InventoryMovement"(id,"organizationId","clinicId","itemId","lotId",type,quantity)
 VALUES ('move','o','a','item','lot','PURCHASE',4);
INSERT INTO "TreatmentService"(id,"organizationId","clinicId","patientId","createdById","serviceName","serviceCode","finalPrice","currentProgressPercent",status,"updatedAt")
 VALUES ('consult','o','a','p002','doc','Khám tổng quát','KT',900000,25,'IN_PROGRESS',now());
INSERT INTO "ServiceCategory"(id,"organizationId",code,name,"updatedAt") VALUES ('basic','o','BASIC','Tổng quát',now()),('outside','other','OTHER','Khác',now());
INSERT INTO "ServiceCatalogItem"(id,"organizationId","categoryId",code,name,"defaultPrice","updatedAt")
 VALUES ('used','o','basic','USE','Dịch vụ dùng vật tư',100000,now()),('short','o','basic','SHORT','Dịch vụ thiếu vật tư',100000,now());
INSERT INTO "ServiceMaterial"(id,"organizationId","serviceId","inventoryItemId",name,quantity,"updatedAt")
 VALUES ('m3','o','used','hidden','Vật tư Huế',10000,now()),('m1','o','used','item','Găng tay',0.05,now()),('m2','o','short','item','Găng tay',10000,now());
INSERT INTO "User"(id,"organizationId",email,"fullName",role,"passwordHash","updatedAt")
 SELECT 'portal','o','portal@example.invalid','Portal','PATIENT',"passwordHash",now() FROM "User" WHERE id='owner';
INSERT INTO "UserClinic"("userId","clinicId") VALUES('portal','a');
UPDATE "Patient" SET "portalUserId"='portal' WHERE id='p002';
INSERT INTO "TreatmentPlan"(id,"patientId",title,status,"totalAmount","patientDue","updatedAt")
 VALUES ('mine','p002','Portal Plan','PRESENTED',800000,700000,now()),('theirs','p001','Private Plan','PRESENTED',600000,500000,now());
INSERT INTO "Appointment"(id,"clinicId","patientId","providerId","startsAt","endsAt",reason,status,"updatedAt")
 VALUES('request','a','p002','doc','2089-12-10 08:00','2089-12-10 08:30','Portal visit','REQUESTED',now());
INSERT INTO "StaffProfile"(id,"organizationId","clinicId","userId","employeeCode","updatedAt")
 VALUES ('emp1','o','a','owner','NV01',now()),('emp2','o','a','staff','NV02',now()),('emp3','o','a','doc','NV03',now());
INSERT INTO "User"(id,"organizationId",email,"fullName",role,"passwordHash","updatedAt")
 SELECT 'regional','o','regional@example.invalid','Test regional','AREA_MANAGER',"passwordHash",now() FROM "User" WHERE id='owner';
INSERT INTO "UserClinic"("userId","clinicId") VALUES('regional','a'),('regional','b');
INSERT INTO "PatientFile"(id,"organizationId","clinicId","patientId",title,url,"sizeBytes","storageProvider","storageKey","checksumSha256","virusScanStatus","updatedAt")
 VALUES('local-test','o','a','p001','Synthetic','/patient-files/local-test',9,'local','patient-files/o/p001/local-test-original.bin',encode(sha256(convert_to('synthetic','UTF8')),'hex'),'CLEAN',now());
INSERT INTO "PayrollRun"(id,"organizationId","clinicId",status,"periodStart","periodEnd","netAmount","paidAt","updatedAt")
 VALUES('paid-test','o','a','PAID','2001-01-01','2001-01-31',17000,'2001-01-31 17:00',now());
INSERT INTO "PurchaseOrder"(id,"organizationId","clinicId","supplierId","poNo",status,"updatedAt")
 VALUES('order-test','o','a','supply','PARTIAL-TEST','PARTIAL','2001-02-10');
INSERT INTO "PurchaseOrderLine"(id,"purchaseOrderId","itemId",quantity,"unitCost","receivedQuantity","updatedAt")
 VALUES('line-test','order-test','item',5,10000,1.5,now());
INSERT INTO "SourceCommissionPolicy"(id,"organizationId",source,name,"ratePercent","fixedAmount","updatedAt")
 VALUES('policy-test','o','example','Synthetic',10,100,now());
DO $$ BEGIN
 FOR n IN 1..2 LOOP
 INSERT INTO "Invoice"(id,"organizationId","clinicId","patientId","invoiceNo",status,amount,"paidAmount","dueDate","createdAt","updatedAt")
 VALUES('inv-ref-'||n,'o','a','p002','INV-REF-'||n,'PAID',10000,10000,'2000-01-01','2000-01-01',now());
 INSERT INTO "Payment"(id,"invoiceId",amount,method,"paidAt") VALUES('pay-ref-'||n,'inv-ref-'||n,10000,'cash','2000-01-01');
 INSERT INTO "Receipt"(id,"organizationId","clinicId","patientId","receiptNo",method,amount,"allocatedAmount","receivedAt","updatedAt")
 VALUES('r-ref-'||n,'o','a','p002','R-REF-'||n,'cash',10000,10000,'2000-01-01',now());
 INSERT INTO "ReceiptAllocation"(id,"organizationId","clinicId","patientId","receiptId","invoiceId",amount,"updatedAt")
 VALUES('alloc-ref-'||n,'o','a','p002','r-ref-'||n,'inv-ref-'||n,10000,now());
 INSERT INTO "SourceCommissionAccrual"(id,"organizationId","clinicId","patientId","receiptId","policyId",source,"baseAmount","ratePercent","fixedAmount","commissionAmount",status,"updatedAt")
 VALUES('commission-'||n,'o','a','p002','r-ref-'||n,'policy-test','example',10000,10,100,1100,CASE WHEN n=1 THEN 'EARNED' ELSE 'PAID' END,now());
 END LOOP;
END $$;
COMMIT;
