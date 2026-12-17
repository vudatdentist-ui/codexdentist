WITH catalog(code,generic,brand,strength,form,sig,dose,route,frequency,warnings,display) AS (VALUES
    ('PARA500', 'Paracetamol', 'Efferalgan', '500mg', 'Viên nén/viên sủi', 'Uống 1 viên mỗi 6 giờ khi đau hoặc sốt.', '1 viên', 'Uống', 'Mỗi 6 giờ khi cần', ARRAY['Không vượt quá tổng liều paracetamol trong ngày','Thận trọng bệnh gan hoặc uống rượu nhiều']::text[], 'Paracetamol 500mg (Efferalgan)'),
    ('IBU400', 'Ibuprofen', 'Brufen', '400mg', 'Viên nén', 'Uống 1 viên sau ăn mỗi 8 giờ khi đau.', '1 viên', 'Uống', 'Mỗi 8 giờ khi cần', ARRAY['Tránh dùng khi loét dạ dày, bệnh thận nặng, dị ứng NSAID','Thận trọng phụ nữ có thai']::text[], 'Ibuprofen 400mg (Brufen)'),
    ('PARA-IBU', 'Paracetamol + Ibuprofen', 'Alaxan', '325mg + 200mg', 'Viên nén', 'Uống 1 viên sau ăn mỗi 8 giờ khi đau.', '1 viên', 'Uống', 'Mỗi 8 giờ khi cần', ARRAY['Không dùng kèm thuốc khác có paracetamol/NSAID nếu chưa kiểm tra','Thận trọng bệnh gan, dạ dày, thận']::text[], 'Alaxan 325mg + 200mg'),
    ('DICLO50', 'Diclofenac kali', 'Cataflam', '50mg', 'Viên nén', 'Uống 1 viên sau ăn mỗi 8-12 giờ khi đau.', '1 viên', 'Uống', 'Mỗi 8-12 giờ khi cần', ARRAY['Tránh dùng khi loét dạ dày, bệnh thận nặng, dị ứng NSAID','Không phối hợp nhiều NSAID cùng lúc']::text[], 'Diclofenac kali 50mg (Cataflam)'),
    ('CELE200', 'Celecoxib', 'Celebrex', '200mg', 'Viên nang', 'Uống 1 viên sau ăn mỗi ngày hoặc theo chỉ định.', '1 viên', 'Uống', 'Mỗi ngày', ARRAY['Thận trọng bệnh tim mạch, thận và dị ứng sulfonamide','Không phối hợp nhiều NSAID cùng lúc']::text[], 'Celecoxib 200mg (Celebrex)'),
    ('AMOX500', 'Amoxicillin', NULL, '500mg', 'Viên nang', 'Uống 1 viên mỗi 8 giờ sau ăn.', '1 viên', 'Uống', 'Mỗi 8 giờ', ARRAY['Kiểm tra dị ứng penicillin/beta-lactam','Chỉ dùng kháng sinh khi có chỉ định']::text[], 'Amoxicillin 500mg'),
    ('AUG625', 'Amoxicillin + Acid clavulanic', 'Augmentin', '625mg', 'Viên nén', 'Uống 1 viên mỗi 8 giờ sau ăn.', '1 viên', 'Uống', 'Mỗi 8 giờ', ARRAY['Kiểm tra dị ứng penicillin/beta-lactam','Chỉ dùng kháng sinh khi có chỉ định']::text[], 'Augmentin 625mg'),
    ('METRO250', 'Metronidazole', NULL, '250mg', 'Viên nén', 'Uống 1 viên mỗi 8 giờ sau ăn.', '1 viên', 'Uống', 'Mỗi 8 giờ', ARRAY['Tránh rượu trong thời gian dùng thuốc','Thận trọng bệnh gan và tương tác thuốc']::text[], 'Metronidazole 250mg'),
    ('CLIN300', 'Clindamycin', NULL, '300mg', 'Viên nang', 'Uống 1 viên mỗi 8 giờ sau ăn.', '1 viên', 'Uống', 'Mỗi 8 giờ', ARRAY['Hỏi tiền sử viêm đại tràng/tiêu chảy do kháng sinh','Chỉ dùng khi có chỉ định phù hợp']::text[], 'Clindamycin 300mg'),
    ('CEPHA500', 'Cephalexin', NULL, '500mg', 'Viên nang', 'Uống 1 viên mỗi 6-8 giờ sau ăn.', '1 viên', 'Uống', 'Mỗi 6-8 giờ', ARRAY['Kiểm tra dị ứng cephalosporin/beta-lactam','Chỉ dùng kháng sinh khi có chỉ định']::text[], 'Cephalexin 500mg'),
    ('AZI500', 'Azithromycin', 'Zithromax', '500mg', 'Viên nén', 'Uống 1 viên mỗi ngày.', '1 viên', 'Uống', 'Mỗi ngày', ARRAY['Thận trọng kéo dài QT, bệnh gan và tương tác thuốc','Chỉ dùng kháng sinh khi có chỉ định']::text[], 'Azithromycin 500mg (Zithromax)'),
    ('RODOGYL', 'Spiramycin + Metronidazole', 'Rodogyl', '750.000IU + 125mg', 'Viên nén', 'Uống theo chỉ định của bác sĩ sau ăn.', 'Theo chỉ định', 'Uống', 'Theo chỉ định', ARRAY['Tránh rượu do có metronidazole','Kiểm tra tương tác thuốc và chống chỉ định']::text[], 'Rodogyl 750.000IU + 125mg'),
    ('CHX012', 'Chlorhexidine', 'Kin Gingival', '0.12%', 'Nước súc miệng', 'Súc miệng 15ml trong 30 giây, ngày 2 lần.', '15ml', 'Súc miệng', 'Ngày 2 lần', ARRAY['Không nuốt','Có thể làm đổi màu răng/lưỡi tạm thời']::text[], 'Chlorhexidine 0.12% (Kin Gingival)'),
    ('POVI10', 'Povidone-iodine', 'Betadine', '1%', 'Dung dịch súc miệng', 'Pha/dùng theo hướng dẫn, súc miệng 2-4 lần/ngày.', 'Theo hướng dẫn', 'Súc miệng', '2-4 lần/ngày', ARRAY['Không nuốt','Thận trọng bệnh tuyến giáp hoặc dị ứng iodine']::text[], 'Povidone-iodine 1% (Betadine)'),
    ('OMEP20', 'Omeprazole', NULL, '20mg', 'Viên nang', 'Uống 1 viên trước ăn sáng.', '1 viên', 'Uống', 'Mỗi ngày', ARRAY['Dùng khi cần bảo vệ dạ dày theo đánh giá của bác sĩ']::text[], 'Omeprazole 20mg'),
    ('TRANEX500', 'Tranexamic acid', 'Transamin', '500mg', 'Viên nén', 'Uống theo chỉ định khi cần kiểm soát chảy máu.', 'Theo chỉ định', 'Uống', 'Theo chỉ định', ARRAY['Thận trọng tiền sử huyết khối','Cần bác sĩ đánh giá nguy cơ chảy máu/huyết khối']::text[], 'Tranexamic acid 500mg (Transamin)'),
    ('PARA-SYR', 'Paracetamol', NULL, '120mg/5ml', 'Siro', 'Uống theo cân nặng mỗi 6 giờ khi đau hoặc sốt.', 'Theo cân nặng', 'Uống', 'Mỗi 6 giờ khi cần', ARRAY['Tính liều theo cân nặng trẻ em','Không dùng kèm thuốc khác có paracetamol']::text[], 'Paracetamol 120mg/5ml'),
    ('AMOX-SUSP', 'Amoxicillin', NULL, '250mg/5ml', 'Bột pha hỗn dịch uống', 'Uống theo cân nặng mỗi 8 giờ sau ăn.', 'Theo cân nặng', 'Uống', 'Mỗi 8 giờ', ARRAY['Tính liều theo cân nặng trẻ em','Kiểm tra dị ứng penicillin/beta-lactam']::text[], 'Amoxicillin 250mg/5ml'),
    ('CEFU500', 'Cefuroxime axetil', 'Zinnat', '500mg', 'Viên nén', 'Uống 1 viên mỗi 12 giờ sau ăn.', '1 viên', 'Uống', 'Mỗi 12 giờ', ARRAY['Kiểm tra dị ứng cephalosporin/beta-lactam','Chỉ dùng kháng sinh khi có chỉ định']::text[], 'Cefuroxime axetil 500mg (Zinnat)'),
    ('MOXI400', 'Moxifloxacin', 'Avelox', '400mg', 'Viên nén', 'Uống 1 viên mỗi ngày theo chỉ định.', '1 viên', 'Uống', 'Mỗi ngày', ARRAY['Thận trọng kéo dài QT và tương tác thuốc','Không dùng thường quy khi còn lựa chọn an toàn hơn']::text[], 'Moxifloxacin 400mg (Avelox)'),
    ('MELO7', 'Meloxicam', 'Mobic', '7.5mg', 'Viên nén', 'Uống 1 viên sau ăn mỗi ngày khi đau.', '1 viên', 'Uống', 'Mỗi ngày', ARRAY['Tránh dùng khi loét dạ dày, bệnh thận nặng, dị ứng NSAID','Không phối hợp nhiều NSAID cùng lúc']::text[], 'Meloxicam 7.5mg (Mobic)'),
    ('ETORI60', 'Etoricoxib', 'Arcoxia', '60mg', 'Viên nén', 'Uống 1 viên sau ăn mỗi ngày khi đau.', '1 viên', 'Uống', 'Mỗi ngày', ARRAY['Thận trọng bệnh tim mạch, tăng huyết áp, bệnh thận','Không phối hợp nhiều NSAID cùng lúc']::text[], 'Etoricoxib 60mg (Arcoxia)'),
    ('PRED5', 'Prednisolone', NULL, '5mg', 'Viên nén', 'Uống theo chỉ định sau ăn.', 'Theo chỉ định', 'Uống', 'Theo chỉ định', ARRAY['Thận trọng đái tháo đường, tăng huyết áp, loét dạ dày, nhiễm trùng','Không dùng kéo dài nếu không theo dõi']::text[], 'Prednisolone 5mg'),
    ('METHYL16', 'Methylprednisolone', 'Medrol', '16mg', 'Viên nén', 'Uống theo chỉ định sau ăn.', 'Theo chỉ định', 'Uống', 'Theo chỉ định', ARRAY['Thận trọng đái tháo đường, tăng huyết áp, loét dạ dày, nhiễm trùng','Không dùng kéo dài nếu không theo dõi']::text[], 'Methylprednisolone 16mg (Medrol)'),
    ('CET10', 'Cetirizine', NULL, '10mg', 'Viên nén', 'Uống 1 viên mỗi ngày khi dị ứng.', '1 viên', 'Uống', 'Mỗi ngày', ARRAY['Có thể gây buồn ngủ','Thận trọng suy thận']::text[], 'Cetirizine 10mg'),
    ('LORA10', 'Loratadine', NULL, '10mg', 'Viên nén', 'Uống 1 viên mỗi ngày khi dị ứng.', '1 viên', 'Uống', 'Mỗi ngày', ARRAY['Thận trọng bệnh gan nặng','Không dùng thay thế xử trí phản vệ']::text[], 'Loratadine 10mg'),
    ('ALPHA', 'Alpha chymotrypsin', NULL, '4.2mg', 'Viên nén', 'Uống/ngậm theo chỉ định.', 'Theo chỉ định', 'Uống/ngậm', 'Theo chỉ định', ARRAY['Thận trọng rối loạn đông máu hoặc đang dùng thuốc chống đông']::text[], 'Alpha chymotrypsin 4.2mg'),
    ('NYSTATIN', 'Nystatin', NULL, '100.000IU/ml', 'Hỗn dịch uống', 'Ngậm trong miệng rồi nuốt theo chỉ định.', 'Theo chỉ định', 'Ngậm/uống', 'Theo chỉ định', ARRAY['Dùng đúng thời gian được kê','Đánh giá lại nếu tổn thương không cải thiện']::text[], 'Nystatin 100.000IU/ml'),
    ('FLUCO150', 'Fluconazole', NULL, '150mg', 'Viên nang', 'Uống theo chỉ định.', 'Theo chỉ định', 'Uống', 'Theo chỉ định', ARRAY['Thận trọng bệnh gan, thai kỳ và tương tác thuốc','Chỉ dùng khi có chỉ định nhiễm nấm phù hợp']::text[], 'Fluconazole 150mg'),
    ('LIDO-GEL', 'Lidocaine', 'Xylocaine', '2%', 'Gel bôi niêm mạc', 'Bôi lượng nhỏ tại vùng đau theo chỉ định.', 'Lượng nhỏ', 'Bôi niêm mạc', 'Theo chỉ định', ARRAY['Không bôi quá liều','Tránh nuốt nhiều, thận trọng trẻ nhỏ']::text[], 'Lidocaine 2% (Xylocaine)'),
    ('BENZY', 'Benzydamine', 'Tantum Verde', '0.15%', 'Dung dịch súc miệng/xịt họng', 'Dùng tại chỗ theo hướng dẫn, không nuốt.', 'Theo hướng dẫn', 'Tại chỗ', '2-3 lần/ngày', ARRAY['Không nuốt','Ngưng dùng nếu kích ứng tăng']::text[], 'Benzydamine 0.15% (Tantum Verde)')
), medications AS (
    INSERT INTO "MedicationCatalogItem"(id,"organizationId",code,"genericName","brandName",strength,form,
        "defaultSig","defaultDose",route,frequency,warnings,"updatedAt")
    SELECT gen_random_uuid()::text,$1,code,generic,brand,strength,form,sig,dose,route,frequency,warnings,now()
    FROM catalog RETURNING id,code
), templates AS (
    INSERT INTO "PrescriptionTemplate"(id,"organizationId","createdById",code,name,diagnosis,instructions,"updatedAt")
    SELECT gen_random_uuid()::text,$1,$2,code,name,diagnosis,instructions,now() FROM (VALUES
    ('DENT-PAIN', 'Đau răng / sau thủ thuật nhẹ', 'Đau răng hoặc đau sau thủ thuật nha khoa', 'Kiểm tra tiền sử dị ứng, bệnh gan, bệnh dạ dày, bệnh thận và thuốc đang dùng trước khi ký đơn.'),
    ('POSTOP', 'Sau nhổ răng / tiểu phẫu thường', 'Chăm sóc sau nhổ răng hoặc tiểu phẫu nha khoa', 'Không dùng kháng sinh thường quy nếu không có chỉ định nhiễm trùng/lan tỏa. Kiểm tra chống chỉ định NSAID.'),
    ('ENDO', 'Nội nha có nhiễm trùng', 'Nhiễm trùng răng / quanh chóp có chỉ định kháng sinh', 'Kháng sinh chỉ dùng khi có chỉ định lâm sàng. Kiểm tra dị ứng penicillin/beta-lactam.'),
    ('ABSCESS', 'Áp xe răng / dẫn lưu', 'Áp xe răng hoặc nhiễm trùng mô mềm vùng miệng', 'Ưu tiên xử trí nguyên nhân và dẫn lưu khi có chỉ định. Kiểm tra dị ứng, mức độ lan tỏa và dấu hiệu toàn thân.'),
    ('IMPLANT-POST', 'Sau cấy implant', 'Chăm sóc sau phẫu thuật implant', 'Mẫu cần bác sĩ phẫu thuật duyệt theo mức độ can thiệp, ghép xương/nâng xoang và nguy cơ bệnh nhân.'),
    ('PERIO', 'Nha chu / viêm nướu', 'Viêm nướu hoặc điều trị nha chu hỗ trợ', 'Mẫu hỗ trợ sau điều trị cơ học; không thay thế lấy cao răng/nạo túi nha chu.'),
    ('PED-PAIN', 'Trẻ em đau răng', 'Đau răng trẻ em', 'Liều trẻ em phải tính theo cân nặng và bác sĩ chịu trách nhiệm chỉnh liều trước khi ký.'),
    ('PED-INFECTION', 'Trẻ em nhiễm trùng răng', 'Nhiễm trùng răng trẻ em có chỉ định kháng sinh', 'Liều trẻ em bắt buộc tính theo cân nặng, tuổi tháng nếu dưới 72 tháng và phải kiểm tra dị ứng.'),
    ('PERICORONITIS', 'Viêm quanh thân răng khôn', 'Viêm quanh thân răng khôn', 'Cần đánh giá chỉ định xử trí tại chỗ, dẫn lưu hoặc nhổ răng; thuốc chỉ là hỗ trợ.'),
    ('ALLERGY', 'Dị ứng nhẹ vùng miệng', 'Phản ứng dị ứng nhẹ vùng miệng', 'Nếu khó thở, phù môi/lưỡi lan nhanh, tụt huyết áp hoặc phản vệ: chuyển cấp cứu ngay, không xử trí bằng mẫu này.'),
    ('ORAL-FUNGAL', 'Nấm miệng', 'Nghi nấm miệng', 'Đánh giá yếu tố nguy cơ, vệ sinh hàm giả/khí cụ và bệnh nền trước khi kê.'),
    ('ORTHO-ULCER', 'Loét/đau niêm mạc do khí cụ', 'Loét hoặc kích ứng niêm mạc do khí cụ chỉnh nha/hàm giả', 'Phải kiểm tra và chỉnh điểm cấn của khí cụ; thuốc chỉ giảm triệu chứng.')
    ) v(code,name,diagnosis,instructions) RETURNING id,code
), lines(template,drug,sig,quantity,refills,days,instructions) AS (VALUES
    ('DENT-PAIN', 'PARA500', 'Uống 1 viên mỗi 6 giờ khi đau hoặc sốt.', '12 viên', 0, 3, 'Không dùng thêm thuốc khác có paracetamol nếu chưa kiểm tra.'),
    ('POSTOP', 'PARA500', 'Uống 1 viên mỗi 6 giờ khi đau.', '12 viên', 0, 3, 'Không vượt quá tổng liều paracetamol trong ngày.'),
    ('POSTOP', 'IBU400', 'Uống 1 viên sau ăn mỗi 8 giờ khi đau.', '9 viên', 0, 3, 'Ngưng và báo bác sĩ nếu đau dạ dày, dị ứng hoặc khó thở.'),
    ('POSTOP', 'CHX012', 'Súc miệng 15ml trong 30 giây, ngày 2 lần.', '1 chai', 0, 7, 'Bắt đầu sau 24 giờ nếu phù hợp với hướng dẫn hậu phẫu.'),
    ('ENDO', 'AUG625', 'Uống 1 viên mỗi 8 giờ sau ăn.', '21 viên', 0, 7, 'Dặn bệnh nhân uống đủ liệu trình nếu đã chỉ định kháng sinh.'),
    ('ENDO', 'IBU400', 'Uống 1 viên sau ăn mỗi 8 giờ khi đau.', '9 viên', 0, 3, 'Tránh nếu có chống chỉ định NSAID.'),
    ('ABSCESS', 'AUG625', 'Uống 1 viên mỗi 8 giờ sau ăn.', '21 viên', 0, 7, 'Chỉ dùng khi có chỉ định nhiễm trùng.'),
    ('ABSCESS', 'METRO250', 'Uống 1 viên mỗi 8 giờ sau ăn.', '21 viên', 0, 7, 'Tránh rượu trong thời gian dùng thuốc.'),
    ('ABSCESS', 'PARA500', 'Uống 1 viên mỗi 6 giờ khi đau hoặc sốt.', '12 viên', 0, 3, 'Không dùng quá tổng liều paracetamol trong ngày.'),
    ('IMPLANT-POST', 'AUG625', 'Uống 1 viên mỗi 8 giờ sau ăn.', '21 viên', 0, 7, 'Kiểm tra dị ứng penicillin/beta-lactam.'),
    ('IMPLANT-POST', 'PARA-IBU', 'Uống 1 viên sau ăn mỗi 8 giờ khi đau.', '9 viên', 0, 3, 'Không dùng kèm thuốc khác có paracetamol/NSAID nếu chưa kiểm tra.'),
    ('IMPLANT-POST', 'CHX012', 'Súc miệng 15ml trong 30 giây, ngày 2 lần.', '1 chai', 0, 10, 'Không súc miệng mạnh trong 24 giờ đầu sau phẫu thuật.'),
    ('PERIO', 'CHX012', 'Súc miệng 15ml trong 30 giây, ngày 2 lần.', '1 chai', 0, 10, 'Dùng sau chải răng, không nuốt.'),
    ('PERIO', 'IBU400', 'Uống 1 viên sau ăn mỗi 8 giờ khi đau.', '6 viên', 0, 2, 'Chỉ dùng nếu đau và không có chống chỉ định NSAID.'),
    ('PED-PAIN', 'PARA500', 'Dùng paracetamol theo cân nặng, mỗi 6 giờ khi đau hoặc sốt.', 'Theo cân nặng', 0, 3, 'Không dùng liều người lớn cho trẻ nếu chưa tính theo cân nặng.'),
    ('PED-INFECTION', 'AMOX-SUSP', 'Uống theo cân nặng mỗi 8 giờ sau ăn.', 'Theo cân nặng', 0, 5, 'Bác sĩ phải ghi rõ ml/lần sau khi tính liều.'),
    ('PED-INFECTION', 'PARA-SYR', 'Uống theo cân nặng mỗi 6 giờ khi đau hoặc sốt.', 'Theo cân nặng', 0, 3, 'Không dùng liều người lớn cho trẻ.'),
    ('PERICORONITIS', 'AUG625', 'Uống 1 viên mỗi 8 giờ sau ăn.', '15 viên', 0, 5, 'Chỉ dùng khi có dấu hiệu nhiễm trùng lan tỏa hoặc chỉ định của bác sĩ.'),
    ('PERICORONITIS', 'METRO250', 'Uống 1 viên mỗi 8 giờ sau ăn.', '15 viên', 0, 5, 'Tránh rượu trong thời gian dùng thuốc.'),
    ('PERICORONITIS', 'CHX012', 'Súc miệng 15ml trong 30 giây, ngày 2 lần.', '1 chai', 0, 7, 'Không nuốt.'),
    ('ALLERGY', 'CET10', 'Uống 1 viên mỗi ngày khi dị ứng.', '3 viên', 0, 3, 'Có thể gây buồn ngủ.'),
    ('ALLERGY', 'PRED5', 'Uống theo chỉ định sau ăn.', 'Theo chỉ định', 0, 3, 'Chỉ dùng khi bác sĩ đánh giá cần corticosteroid.'),
    ('ORAL-FUNGAL', 'NYSTATIN', 'Ngậm trong miệng rồi nuốt theo chỉ định.', '1 chai', 0, 7, 'Dùng đủ liệu trình; tái khám nếu không cải thiện.'),
    ('ORTHO-ULCER', 'BENZY', 'Dùng tại chỗ theo hướng dẫn, không nuốt.', '1 chai', 0, 5, 'Ngưng dùng nếu kích ứng tăng.'),
    ('ORTHO-ULCER', 'LIDO-GEL', 'Bôi lượng nhỏ tại vùng đau theo chỉ định.', '1 tuýp', 0, 3, 'Không bôi quá liều; tránh nuốt nhiều.')
)
INSERT INTO "PrescriptionTemplateItem"(id,"templateId","medicationId","drugName",sig,quantity,refills,"durationDays",instructions)
SELECT gen_random_uuid()::text,t.id,m.id,c.display,l.sig,l.quantity,l.refills,l.days,l.instructions
FROM lines l JOIN templates t ON t.code=l.template JOIN medications m ON m.code=l.drug JOIN catalog c ON c.code=l.drug;
