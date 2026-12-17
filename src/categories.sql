INSERT INTO "AccountingCategory"(id,"organizationId",code,name,"nameEn",kind,"targetPercent","warningPercent","sortOrder","updatedAt")
SELECT gen_random_uuid()::text,$1,code,name,en,kind,target,warning,ordering,now()
FROM (VALUES
    ('COLLECTIONS', 'Tiền thu bệnh nhân', 'Patient collections', 'INCOME', null, null, 10),
    ('MANUAL_INCOME', 'Thu khác', 'Other income', 'INCOME', null, null, 20),
    ('INTERNAL_TRANSFER', 'Chuyển khoản nội bộ', 'Internal transfer', 'TRANSFER', null, null, 30),
    ('CLINICAL_PAYROLL', 'Lương chuyên môn', 'Clinical payroll', 'EXPENSE', 22, 28, 110),
    ('OPS_PAYROLL', 'Lương vận hành', 'Operations payroll', 'EXPENSE', 18, 23, 120),
    ('BENEFITS_TAX', 'BHXH, phúc lợi, thuế nhân sự', 'Benefits and payroll tax', 'EXPENSE', 4, 6, 130),
    ('SUPPLIES', 'Vật tư tiêu hao', 'Dental supplies', 'EXPENSE', 7, 9, 210),
    ('LAB', 'Lab / labo', 'Lab fees', 'EXPENSE', 8, 12, 220),
    ('MARKETING', 'Marketing / nguồn khách', 'Marketing and acquisition', 'EXPENSE', 6, 10, 310),
    ('FACILITY', 'Mặt bằng, điện nước', 'Facility and utilities', 'EXPENSE', 9, 13, 410),
    ('EQUIPMENT', 'Thiết bị, bảo trì, khấu hao', 'Equipment and maintenance', 'EXPENSE', 7, 10, 420),
    ('SOFTWARE_ADMIN', 'Phần mềm, kế toán, pháp lý', 'Software, admin, legal', 'EXPENSE', 5, 7, 510),
    ('TRAINING_QA', 'Đào tạo, kiểm soát chất lượng', 'Training and quality', 'EXPENSE', 2, 3, 610),
    ('RESERVE', 'Dự phòng hoàn tiền, bảo hành', 'Refund and warranty reserve', 'EXPENSE', 2, 4, 710),
    ('OTHER_EXPENSE', 'Chi phí khác', 'Other expense', 'EXPENSE', 2, 5, 900)
) AS categories(code,name,en,kind,target,warning,ordering)
ON CONFLICT ("organizationId",code) DO NOTHING
