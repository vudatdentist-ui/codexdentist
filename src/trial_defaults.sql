WITH groups AS (
    INSERT INTO "InventoryItemGroup"(id,"organizationId",code,name,"sortOrder","updatedAt")
    SELECT gen_random_uuid()::text,$1,code,name,ord,now() FROM (VALUES
    ('CONSUMABLES', 'Vật tư tiêu hao', 10),
    ('EQUIPMENT', 'Thiết bị', 20),
    ('INSTRUMENTS', 'Dụng cụ', 30),
    ('MEDICATIONS', 'Thuốc tê và thuốc', 40)
    ) v(code,name,ord) RETURNING id,code
), tags AS (
    INSERT INTO "InventoryTag"(id,"organizationId",code,name,color,"sortOrder","updatedAt")
    SELECT gen_random_uuid()::text,$1,code,name,color,ord,now() FROM (VALUES
    ('TONG_QUAT', 'Tổng quát', '#15803d', 10),
    ('NOI_NHA', 'Nội nha', '#b45309', 20),
    ('CHINH_NHA', 'Chỉnh nha', '#4f46e5', 30),
    ('PHAU_THUAT', 'Phẫu thuật', '#be123c', 40),
    ('IMPLANT', 'Implant', '#a16207', 50),
    ('PHUC_HINH', 'Phục hình', '#9333ea', 60),
    ('NHA_CHU', 'Nha chu', '#0f766e', 70),
    ('NHA_TRE_EM', 'Nha trẻ em', '#2563eb', 80)
    ) v(code,name,color,ord) RETURNING id,code
), catalog(code,name,category,unit,minimum,qty,cost,tracked,grp,labels) AS (VALUES
    ('VT-BONG-CUON', 'Bông cuộn nha khoa', 'Vật tư tiêu hao', 'gói', 10, 30, 52000, false, 'CONSUMABLES', ARRAY[]::text[]),
    ('VT-GAC-VT-5X5', 'Gạc vô trùng 5x5', 'Vật tư tiêu hao', 'hộp', 10, 24, 62000, true, 'CONSUMABLES', ARRAY['PHAU_THUAT']::text[]),
    ('VT-COC-GIAY', 'Cốc giấy nha khoa', 'Vật tư tiêu hao', 'cây', 8, 18, 45000, false, 'CONSUMABLES', ARRAY[]::text[]),
    ('VT-ONG-HUT-NB', 'Ống hút nước bọt', 'Vật tư tiêu hao', 'túi', 12, 32, 38000, false, 'CONSUMABLES', ARRAY[]::text[]),
    ('VT-YEM-BENH-NHAN', 'Yếm nha khoa chống thấm', 'Vật tư tiêu hao', 'túi', 10, 28, 68000, false, 'CONSUMABLES', ARRAY[]::text[]),
    ('TB-GHE-NHA-KHOA', 'Ghế nha khoa', 'Thiết bị', 'bộ', 0, 3, 180000000, false, 'EQUIPMENT', ARRAY[]::text[]),
    ('TB-MAY-HUT', 'Máy hút trung tâm', 'Thiết bị', 'máy', 0, 1, 92000000, false, 'EQUIPMENT', ARRAY[]::text[]),
    ('TB-MAY-HAP-23L', 'Nồi hấp tiệt trùng 23L', 'Thiết bị', 'máy', 0, 1, 125000000, false, 'EQUIPMENT', ARRAY[]::text[]),
    ('TB-MOTOR-NOI-NHA', 'Máy motor nội nha', 'Thiết bị', 'máy', 0, 2, 32000000, false, 'EQUIPMENT', ARRAY['NOI_NHA']::text[]),
    ('DC-CAN-DAO', 'Cán dao phẫu thuật', 'Dụng cụ', 'cái', 3, 8, 120000, false, 'INSTRUMENTS', ARRAY['PHAU_THUAT']::text[]),
    ('DC-CAY-BOC-TACH', 'Cây bóc tách', 'Dụng cụ', 'cây', 3, 6, 380000, false, 'INSTRUMENTS', ARRAY['PHAU_THUAT']::text[]),
    ('DC-GUONG-KHAM', 'Gương khám nha khoa', 'Dụng cụ', 'cây', 10, 24, 65000, false, 'INSTRUMENTS', ARRAY['TONG_QUAT']::text[]),
    ('DC-THAM-TRAM', 'Thám trâm nha khoa', 'Dụng cụ', 'cây', 8, 18, 85000, false, 'INSTRUMENTS', ARRAY['TONG_QUAT']::text[]),
    ('TH-LIDO-2-EPI', 'Lidocaine 2% có Epinephrine', 'Thuốc tê và thuốc', 'ống', 50, 150, 8500, true, 'MEDICATIONS', ARRAY[]::text[]),
    ('TH-ARTICAINE', 'Articaine 4% có Epinephrine', 'Thuốc tê và thuốc', 'ống', 30, 90, 14500, true, 'MEDICATIONS', ARRAY[]::text[]),
    ('TH-PARACETAMOL', 'Paracetamol 500mg', 'Thuốc tê và thuốc', 'vỉ', 10, 40, 18000, true, 'MEDICATIONS', ARRAY[]::text[]),
    ('TH-AMOXICILLIN', 'Amoxicillin 500mg', 'Thuốc tê và thuốc', 'vỉ', 10, 25, 42000, true, 'MEDICATIONS', ARRAY[]::text[])
), stock AS (
    INSERT INTO "InventoryItem"(id,"organizationId",code,name,category,unit,"minimumStock",
        "onHandQuantity","averageUnitCost","lotTracked","groupId","updatedAt")
    SELECT gen_random_uuid()::text,$1,c.code,c.name,c.category,c.unit,c.minimum,c.qty,c.cost,c.tracked,g.id,now()
    FROM catalog c JOIN groups g ON g.code=c.grp RETURNING id,code
), labels AS (
    INSERT INTO "InventoryItemTag"(id,"organizationId","itemId","tagId")
    SELECT gen_random_uuid()::text,$1,s.id,t.id FROM stock s JOIN catalog c USING(code)
    JOIN tags t ON t.code=ANY(c.labels)
), lots AS (
    INSERT INTO "InventoryLot"(id,"organizationId","itemId","lotNo","expiresAt","quantityOnHand","updatedAt")
    SELECT gen_random_uuid()::text,$1,s.id,'LOT-'||s.code||'-01',now()+interval '18 months',c.qty,now()
    FROM stock s JOIN catalog c USING(code) WHERE c.tracked
), forms AS (
    INSERT INTO "FormTemplate"(id,"organizationId","createdById",type,code,name,version,body,"requiresSignature",schema,"updatedAt")
    SELECT gen_random_uuid()::text,$1,$2,kind::"FormTemplateType",code,name,version,body,signature,
        '{"fields":[{"id":"notes","label":"Notes / responses","type":"textarea","required":true}]}',now()
    FROM (VALUES
        ('CONSENT', 'CONSENT-TX', 'Đồng ý điều trị', '1.0', 'Bệnh nhân xác nhận đã hiểu chẩn đoán, điều trị đề xuất, lựa chọn thay thế, rủi ro, chi phí và trách nhiệm tái khám/chăm sóc sau điều trị.', true),
        ('MEDICAL_HISTORY', 'MED-HX', 'Cập nhật tiền sử y khoa', '1.0', 'Bệnh nhân cập nhật dị ứng, thuốc đang dùng, bệnh toàn thân, tình trạng thai kỳ và tiền sử nha khoa liên quan.', true),
        ('FINANCIAL_POLICY', 'FIN-POL', 'Xác nhận chính sách tài chính', '1.0', 'Bệnh nhân xác nhận đã hiểu báo giá, tiền cọc, thanh toán từng phần, số dư còn lại, xử lý hoàn tiền và quy định xuất hóa đơn.', true)
    ) v(kind,code,name,version,body,signature)
)
INSERT INTO "LearningContent"(id,"organizationId","authorId",code,type,title,summary,body,"durationMinutes","publishedAt","updatedAt")
SELECT gen_random_uuid()::text,$1,$2,code,kind::"LearningContentType",title,summary,body,minutes,now(),now()
FROM (VALUES
    ('POL-STERILE-01', 'POLICY', 'Quy trình tiệt khuẩn dụng cụ', 'Luồng dụng cụ bẩn-sạch, đóng gói, nhật ký hấp và kiểm tra ghế sau mỗi ca.', 'Dùng checklist này để kiểm tra luồng dụng cụ bẩn-sạch, chu kỳ hấp, túi đóng gói còn nguyên và việc vệ sinh ghế trước bệnh nhân tiếp theo.', 20),
    ('CHK-ENDO-01', 'CHECKLIST', 'Checklist chuẩn bị nội nha', 'Chuẩn bị đê cao su, file, dung dịch bơm rửa, máy định vị chóp và vật liệu tạm.', 'Xác nhận consent, phim X-quang, cô lập, dung dịch bơm rửa, file máy, côn chính, sealer, vật liệu tạm và hướng dẫn sau điều trị.', 15),
    ('COURSE-FRONTDESK-01', 'COURSE', 'Bàn giao thu phí từ Journey', 'Cách đọc dịch vụ Journey, thu cọc và xuất hóa đơn từng phần đúng quy trình.', 'Dùng tiến độ dịch vụ Journey và thẻ dịch vụ trong Billing để tách phiếu thu khỏi hóa đơn. Không xuất hóa đơn cho dịch vụ chỉ mới planned nếu chưa có thu tiền hoặc chính sách chưa yêu cầu.', 30)
) v(code,kind,title,summary,body,minutes);
