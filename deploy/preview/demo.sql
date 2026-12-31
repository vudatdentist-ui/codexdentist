SET session_replication_role = replica;
SET statement_timeout = 0;
SET lock_timeout = 0;
SET idle_in_transaction_session_timeout = 0;
SET client_encoding = 'UTF8';
SET standard_conforming_strings = on;
SELECT pg_catalog.set_config('search_path', '', false);
SET check_function_bodies = false;
SET xmloption = content;
SET client_min_messages = warning;
SET row_security = off;
COPY public."Organization" (id, name, "legalName", "taxCode", locale, "createdAt", "updatedAt", slug, "primaryDomain", "isDemo", "demoExpiresAt", "trialEndsAt", "lastPatientNumber") FROM stdin;
org_nhavista	Nha khoa Ánh Dương	CodexMed OS JSC	0312345678	vi-VN	2026-12-25 20:10:28.442	2026-12-31 03:56:54.781	\N	\N	f	\N	\N	19
\.
COPY public."AccountingCategory" (id, "organizationId", code, name, "nameEn", kind, "targetPercent", "warningPercent", "sortOrder", active, "createdAt", "updatedAt") FROM stdin;
\.
COPY public."User" (id, "organizationId", email, "fullName", "passwordHash", role, phone, active, "lastLoginAt", "createdAt", "updatedAt", "mustChangePassword", "passwordChangedAt", "operationalStatus", "operationalStatusUpdatedAt") FROM stdin;
user-area	org_nhavista	area@nhavista.vn	Trần Quốc Huy	!	AREA_MANAGER	\N	t	\N	2026-12-25 20:10:28.632	2026-12-31 03:56:54.83	f	\N	READY	\N
user-owner	org_nhavista	owner@nhavista.vn	Phan Minh Tâm	!	OWNER	\N	t	2026-12-31 04:15:40.483	2026-12-25 20:10:28.537	2026-12-31 04:15:40.483	f	\N	READY	\N
user-dentist-vu-tien-dat	org_nhavista	dat.vu@nhavista.vn	Vũ Tiến Đạt	!	DENTIST	\N	t	\N	2026-12-25 20:10:28.584	2026-12-31 03:56:54.818	f	\N	READY	\N
user-dentist-nguyen-minh-khoa	org_nhavista	khoa.nguyen@nhavista.vn	Nguyễn Minh Khoa	!	DENTIST	\N	t	\N	2026-12-25 20:10:28.589	2026-12-31 03:56:54.82	f	\N	READY	\N
user-dentist-tran-thao-linh	org_nhavista	linh.tran@nhavista.vn	Trần Thảo Linh	!	DENTIST	\N	t	\N	2026-12-25 20:10:28.595	2026-12-31 03:56:54.822	f	\N	READY	\N
user-dentist-le-hoang-nam	org_nhavista	nam.le@nhavista.vn	Lê Hoàng Nam	!	DENTIST	\N	t	\N	2026-12-25 20:10:28.6	2026-12-31 03:56:54.823	f	\N	READY	\N
user-dentist-pham-anh-thu	org_nhavista	thu.pham@nhavista.vn	Phạm Anh Thư	!	DENTIST	\N	t	\N	2026-12-25 20:10:28.605	2026-12-31 03:56:54.825	f	\N	READY	\N
user-hygienist-do-ha-my	org_nhavista	my.do@nhavista.vn	Đỗ Hà My	!	HYGIENIST	\N	t	\N	2026-12-25 20:10:28.61	2026-12-31 03:56:54.826	f	\N	READY	\N
user-manager	org_nhavista	manager@nhavista.vn	Lê Thu Trang	!	CLINIC_MANAGER	\N	t	\N	2026-12-25 20:10:28.571	2026-12-31 03:56:54.832	f	\N	READY	\N
user-frontdesk	org_nhavista	frontdesk@nhavista.vn	Nguyễn Ngọc Lan	!	FRONT_DESK	\N	t	\N	2026-12-25 20:10:28.616	2026-12-31 03:56:54.834	f	\N	READY	\N
user-dentist	org_nhavista	dentist@nhavista.vn	Hoàng Gia Bảo	!	DENTIST	\N	t	\N	2026-12-25 20:10:28.581	2026-12-31 03:56:54.835	f	\N	READY	\N
user-hygienist	org_nhavista	hygienist@nhavista.vn	Phan Thị Hoa	!	HYGIENIST	\N	t	\N	2026-12-25 20:10:28.645	2026-12-31 03:56:54.837	f	\N	READY	\N
user-billing	org_nhavista	billing@nhavista.vn	Bùi Kim Oanh	!	BILLING	\N	t	\N	2026-12-25 20:10:28.62	2026-12-31 03:56:54.838	f	\N	READY	\N
user-patient-minh-anh	org_nhavista	patient@nhavista.vn	Nguyễn Minh Anh	!	PATIENT	\N	t	\N	2026-12-25 20:10:28.65	2026-12-31 03:56:54.84	f	\N	READY	\N
\.
COPY public."Chain" (id, "organizationId", name, "legalName", "brandName", "taxCode", phone, email, website, specialty, "primaryColor", "logoUrl", active, "createdAt", "updatedAt", "ownerId") FROM stdin;
\.
COPY public."Clinic" (id, "organizationId", name, city, address, phone, "createdAt", "updatedAt", active, "chainId") FROM stdin;
hn-tayho	org_nhavista	Ha Noi Tay Ho	Ha Noi	22 Xuan Dieu, Tay Ho, Ha Noi	+84 24 2000 2000	2026-12-25 20:10:28.503	2026-12-31 03:56:54.793	f	\N
dn-haichau	org_nhavista	Da Nang Hai Chau	Da Nang	8 Bach Dang, Hai Chau, Da Nang	+84 236 3000 3000	2026-12-25 20:10:28.514	2026-12-31 03:56:54.793	f	\N
ct-ninhkieu	org_nhavista	Can Tho Ninh Kieu	Can Tho	18 Hoa Binh, Ninh Kieu, Can Tho	+84 292 4000 4000	2026-12-25 20:10:28.524	2026-12-31 03:56:54.793	f	\N
hcm-q1	org_nhavista	Ánh Dương Quận 1	TP. Hồ Chí Minh	12 Nguyễn Trãi, Quận 1	+84 28 1000 1000	2026-12-25 20:10:28.475	2026-12-31 03:56:54.798	t	\N
\.
COPY public."AccountingBudgetTarget" (id, "organizationId", "clinicId", "categoryId", "periodMonth", "targetPercent", "warningPercent", "createdAt", "updatedAt") FROM stdin;
\.
COPY public."AccountingEntry" (id, "organizationId", "clinicId", "categoryId", kind, amount, "occurredAt", vendor, description, "paymentMethod", reference, "sourceType", "sourceId", locked, "createdById", "createdAt", "updatedAt", "attachmentFileName", "attachmentMimeType", "attachmentSizeBytes", "attachmentStorageProvider", "attachmentStorageKey", "attachmentThumbnailMimeType", "attachmentThumbnailStorageKey", "voidedAt", "voidedById", "voidReason") FROM stdin;
\.
COPY public."Chair" (id, "clinicId", name, specialty, active, "operationalStatus", "operationalStatusUpdatedAt") FROM stdin;
hn-tayho-chair-1	hn-tayho	Chair 1	\N	t	READY	\N
hn-tayho-chair-2	hn-tayho	Chair 2	\N	t	READY	\N
hn-tayho-chair-3	hn-tayho	Chair 3	\N	t	READY	\N
hn-tayho-chair-4	hn-tayho	Chair 4	\N	t	READY	\N
hn-tayho-chair-5	hn-tayho	Chair 5	\N	t	READY	\N
hn-tayho-chair-6	hn-tayho	Chair 6	\N	t	READY	\N
dn-haichau-chair-1	dn-haichau	Chair 1	\N	t	READY	\N
dn-haichau-chair-2	dn-haichau	Chair 2	\N	t	READY	\N
dn-haichau-chair-3	dn-haichau	Chair 3	\N	t	READY	\N
dn-haichau-chair-4	dn-haichau	Chair 4	\N	t	READY	\N
dn-haichau-chair-5	dn-haichau	Chair 5	\N	t	READY	\N
ct-ninhkieu-chair-1	ct-ninhkieu	Chair 1	\N	t	READY	\N
ct-ninhkieu-chair-2	ct-ninhkieu	Chair 2	\N	t	READY	\N
ct-ninhkieu-chair-3	ct-ninhkieu	Chair 3	\N	t	READY	\N
ct-ninhkieu-chair-4	ct-ninhkieu	Chair 4	\N	t	READY	\N
hcm-q1-chair-1	hcm-q1	Ghế 1	Tổng quát	t	READY	\N
hcm-q1-chair-2	hcm-q1	Ghế 2	Nội nha	t	READY	\N
hcm-q1-chair-3	hcm-q1	Ghế 3	Phẫu thuật	t	READY	\N
hcm-q1-chair-4	hcm-q1	Ghế 4	Chỉnh nha	t	READY	\N
hcm-q1-chair-5	hcm-q1	Ghế 5	Khám	t	READY	\N
hcm-q1-chair-6	hcm-q1	Ghế 6	\N	f	READY	\N
hcm-q1-chair-7	hcm-q1	Ghế 7	\N	f	READY	\N
hcm-q1-chair-8	hcm-q1	Ghế 8	\N	f	READY	\N
\.
COPY public."Patient" (id, "organizationId", "clinicId", "fullName", "dateOfBirth", phone, email, "nationalId", address, "guardianName", "medicalAlerts", "createdAt", "updatedAt", gender, "visitReason", "leadSource", "portalUserId", "reminderEmail", "patientCode") FROM stdin;
patient-minh-anh	org_nhavista	hcm-q1	Nguyễn Minh Anh	1985-06-14 00:00:00	0900000001	patient@nhavista.vn	\N	Quận 1, TP. Hồ Chí Minh	\N	{}	2026-12-25 20:10:28.655	2026-12-31 03:56:54.908	FEMALE	\N	WALK_IN	user-patient-minh-anh	\N	PT000001
patient-quoc-bao	org_nhavista	hcm-q1	Phạm Quốc Bảo	1971-01-23 00:00:00	0900000002	quocbao@example.vn	\N	Quận 1, TP. Hồ Chí Minh	\N	{Lidocain,"Tăng huyết áp"}	2026-12-25 20:10:28.665	2026-12-31 03:56:54.893	MALE	\N	WALK_IN	\N	\N	PT000002
patient-hoang-vy	org_nhavista	hcm-q1	Lê Hoàng Vy	1994-12-19 00:00:00	0900000003	\N	\N	Quận 1, TP. Hồ Chí Minh	Le Thi Thu	{}	2026-12-25 20:10:28.673	2026-12-31 03:56:54.906	FEMALE	\N	WALK_IN	\N	\N	PT000003
patient-gia-han	org_nhavista	hcm-q1	Đỗ Gia Hân	2017-05-30 00:00:00	0900000004	\N	\N	Quận 1, TP. Hồ Chí Minh	Do Minh Khang	{}	2026-12-25 20:10:28.676	2026-12-31 03:56:54.901	FEMALE	\N	WALK_IN	\N	\N	PT000004
patient-bao-chau	org_nhavista	hcm-q1	Trần Bảo Châu	1997-03-12 00:00:00	0900000005	baochau@example.vn	\N	Quận 1, TP. Hồ Chí Minh	\N	{Penicillin}	2026-12-25 20:10:28.682	2026-12-31 03:56:54.88	FEMALE	\N	WALK_IN	\N	\N	PT000005
demo-mai	org_nhavista	hcm-q1	Ngô Thị Mai	1988-07-02 00:00:00	0900000006	\N	\N	Quận 1, TP. Hồ Chí Minh	\N	{}	2026-12-31 03:56:54.888	2026-12-31 03:56:54.888	FEMALE	\N	WALK_IN	\N	\N	PT000006
demo-vinh	org_nhavista	hcm-q1	Đinh Thế Vinh	1963-11-05 00:00:00	0900000007	\N	\N	Quận 1, TP. Hồ Chí Minh	\N	{"Đái tháo đường"}	2026-12-31 03:56:54.896	2026-12-31 03:56:54.896	MALE	\N	WALK_IN	\N	\N	PT000007
demo-duyen	org_nhavista	hcm-q1	Đào Mỹ Duyên	2001-09-17 00:00:00	0900000008	\N	\N	Quận 1, TP. Hồ Chí Minh	\N	{}	2026-12-31 03:56:54.898	2026-12-31 03:56:54.898	FEMALE	\N	WALK_IN	\N	\N	PT000008
demo-khanh	org_nhavista	hcm-q1	Vũ Quốc Khánh	1999-04-08 00:00:00	0900000009	\N	\N	Quận 1, TP. Hồ Chí Minh	\N	{}	2026-12-31 03:56:54.903	2026-12-31 03:56:54.903	MALE	\N	WALK_IN	\N	\N	PT000009
demo-nhat	org_nhavista	hcm-q1	Võ Minh Nhật	2008-02-20 00:00:00	0900000010	\N	\N	Quận 1, TP. Hồ Chí Minh	\N	{}	2026-12-31 03:56:54.911	2026-12-31 03:56:54.911	MALE	\N	WALK_IN	\N	\N	PT000010
demo-ha	org_nhavista	hcm-q1	Bạch Thu Hà	1990-10-10 00:00:00	0900000011	\N	\N	Quận 1, TP. Hồ Chí Minh	\N	{}	2026-12-31 03:56:54.913	2026-12-31 03:56:54.913	FEMALE	\N	WALK_IN	\N	\N	PT000011
demo-ngan	org_nhavista	hcm-q1	Lý Kim Ngân	1979-08-28 00:00:00	0900000012	\N	\N	Quận 1, TP. Hồ Chí Minh	\N	{}	2026-12-31 03:56:54.915	2026-12-31 03:56:54.915	FEMALE	\N	WALK_IN	\N	\N	PT000012
demo-long	org_nhavista	hcm-q1	Cao Đức Long	1996-05-11 00:00:00	0900000013	\N	\N	Quận 1, TP. Hồ Chí Minh	\N	{}	2026-12-31 03:56:54.917	2026-12-31 03:56:54.917	MALE	\N	WALK_IN	\N	\N	PT000013
demo-ngoc	org_nhavista	hcm-q1	Lưu Bích Ngọc	1968-03-03 00:00:00	0900000014	\N	\N	Quận 1, TP. Hồ Chí Minh	\N	{Aspirin}	2026-12-31 03:56:54.921	2026-12-31 03:56:54.921	FEMALE	\N	WALK_IN	\N	\N	PT000014
demo-hai	org_nhavista	hcm-q1	Trịnh Văn Hải	1982-12-01 00:00:00	0900000015	\N	\N	Quận 1, TP. Hồ Chí Minh	\N	{}	2026-12-31 03:56:54.926	2026-12-31 03:56:54.926	MALE	\N	WALK_IN	\N	\N	PT000015
demo-le	org_nhavista	hcm-q1	Trương Mỹ Lệ	1974-04-16 00:00:00	0900000016	\N	\N	Quận 1, TP. Hồ Chí Minh	\N	{}	2026-12-31 03:56:54.928	2026-12-31 03:56:54.928	FEMALE	\N	WALK_IN	\N	\N	PT000016
demo-huy	org_nhavista	hcm-q1	Tạ Quang Huy	1958-09-09 00:00:00	0900000017	\N	\N	Quận 1, TP. Hồ Chí Minh	\N	{"Tim mạch"}	2026-12-31 03:56:54.932	2026-12-31 03:56:54.932	MALE	\N	WALK_IN	\N	\N	PT000017
demo-phuong	org_nhavista	hcm-q1	Nguyễn Hà Phương	1993-07-25 00:00:00	0900000018	\N	\N	Quận 1, TP. Hồ Chí Minh	\N	{}	2026-12-31 03:56:54.934	2026-12-31 03:56:54.934	FEMALE	\N	WALK_IN	\N	\N	PT000018
demo-thu	org_nhavista	hcm-q1	Mai Anh Thư	1998-11-13 00:00:00	0900000019	\N	\N	Quận 1, TP. Hồ Chí Minh	\N	{}	2026-12-31 03:56:54.936	2026-12-31 03:56:54.936	FEMALE	\N	WALK_IN	\N	\N	PT000019
\.
COPY public."Appointment" (id, "clinicId", "patientId", "providerId", "chairId", status, "startsAt", "endsAt", reason, source, "createdAt", "updatedAt") FROM stdin;
cmyb18izf0005ra7dgcjhma3d	hcm-q1	demo-mai	user-hygienist-do-ha-my	hcm-q1-chair-1	IN_CHAIR	2026-12-31 02:45:00	2026-12-31 03:45:00	Trám 14, 15	staff	2026-12-31 03:56:54.939	2026-12-31 03:56:54.937
cmyb18izh0006ra7dvpxu33a2	hcm-q1	patient-quoc-bao	user-dentist-vu-tien-dat	hcm-q1-chair-2	IN_CHAIR	2026-12-31 02:00:00	2026-12-31 03:25:00	Nội nha 36, lần 2	staff	2026-12-31 03:56:54.941	2026-12-31 03:56:54.941
cmyb18izj0007ra7daoieamf3	hcm-q1	demo-vinh	user-dentist-le-hoang-nam	hcm-q1-chair-3	IN_CHAIR	2026-12-31 03:00:00	2026-12-31 05:00:00	Đặt implant 46	staff	2026-12-31 03:56:54.943	2026-12-31 03:56:54.943
cmyb18izl0008ra7d2tdxoijg	hcm-q1	demo-duyen	user-dentist-tran-thao-linh	hcm-q1-chair-4	IN_CHAIR	2026-12-31 03:30:00	2026-12-31 04:00:00	Khay số 12	staff	2026-12-31 03:56:54.945	2026-12-31 03:56:54.944
cmyb18izn0009ra7dx4i8pdvu	hcm-q1	patient-bao-chau	user-dentist-vu-tien-dat	hcm-q1-chair-2	ARRIVED	2026-12-31 03:30:00	2026-12-31 04:45:00	Lấy dấu mão 46	staff	2026-12-31 03:56:54.947	2026-12-31 03:56:54.946
cmyb18izp000ara7diziquxn3	hcm-q1	patient-gia-han	user-hygienist-do-ha-my	hcm-q1-chair-1	ARRIVED	2026-12-31 03:45:00	2026-12-31 04:30:00	Trám 26	staff	2026-12-31 03:56:54.949	2026-12-31 03:56:54.948
cmyb18izq000bra7d1uwkkxwt	hcm-q1	demo-khanh	user-dentist-tran-thao-linh	hcm-q1-chair-5	ARRIVED	2026-12-31 03:45:00	2026-12-31 04:30:00	Khám, hỏi niềng răng	staff	2026-12-31 03:56:54.95	2026-12-31 03:56:54.95
cmyb18izs000cra7dzfmsdxh0	hcm-q1	patient-hoang-vy	user-hygienist-do-ha-my	hcm-q1-chair-1	COMPLETED	2026-12-31 01:45:00	2026-12-31 02:30:00	Cạo vôi, thổi cát	staff	2026-12-31 03:56:54.952	2026-12-31 03:56:54.951
cmyb18izt000dra7dfsl4z6bl	hcm-q1	patient-minh-anh	user-dentist-le-hoang-nam	hcm-q1-chair-3	COMPLETED	2026-12-31 01:45:00	2026-12-31 02:45:00	Thử sườn mão 26	staff	2026-12-31 03:56:54.953	2026-12-31 03:56:54.953
cmyb18izv000era7d9tak34y3	hcm-q1	demo-nhat	user-dentist-tran-thao-linh	hcm-q1-chair-4	CONFIRMED	2026-12-31 04:15:00	2026-12-31 05:15:00	Gắn mắc cài hàm dưới	staff	2026-12-31 03:56:54.955	2026-12-31 03:56:54.954
cmyb18izy000fra7dj7mmiqam	hcm-q1	demo-ha	user-hygienist-do-ha-my	hcm-q1-chair-5	REQUESTED	2026-12-31 04:45:00	2026-12-31 05:15:00	Khám lần đầu	staff	2026-12-31 03:56:54.958	2026-12-31 03:56:54.956
cmyb18izz000gra7d1and9uim	hcm-q1	demo-ngan	user-hygienist-do-ha-my	hcm-q1-chair-1	CONFIRMED	2026-12-31 05:00:00	2026-12-31 05:30:00	Tái khám sau nhổ	staff	2026-12-31 03:56:54.959	2026-12-31 03:56:54.959
cmyb18j01000hra7dqt2aqioa	hcm-q1	demo-long	user-dentist-vu-tien-dat	hcm-q1-chair-2	CONFIRMED	2026-12-31 07:15:00	2026-12-31 08:45:00	Nhổ răng khôn 38	staff	2026-12-31 03:56:54.961	2026-12-31 03:56:54.961
cmyb18j03000ira7dlilb0mnw	hcm-q1	demo-ngoc	user-dentist-le-hoang-nam	hcm-q1-chair-3	CONFIRMED	2026-12-31 07:15:00	2026-12-31 08:15:00	Cắt chỉ implant 36	staff	2026-12-31 03:56:54.963	2026-12-31 03:56:54.963
cmyb18j05000jra7deuvs3mi9	hcm-q1	demo-hai	user-hygienist-do-ha-my	hcm-q1-chair-1	CONFIRMED	2026-12-31 07:45:00	2026-12-31 08:45:00	Trám 34, 35	staff	2026-12-31 03:56:54.965	2026-12-31 03:56:54.964
cmyb18j06000kra7dhav7x2c4	hcm-q1	demo-le	user-dentist-vu-tien-dat	hcm-q1-chair-5	CONFIRMED	2026-12-31 08:00:00	2026-12-31 08:45:00	Đau răng 27, khám gấp	staff	2026-12-31 03:56:54.966	2026-12-31 03:56:54.966
cmyb18j07000lra7dxpmbahx0	hcm-q1	demo-huy	user-dentist-le-hoang-nam	hcm-q1-chair-3	REQUESTED	2026-12-31 08:30:00	2026-12-31 09:30:00	Tư vấn implant toàn hàm	staff	2026-12-31 03:56:54.967	2026-12-31 03:56:54.967
cmyb18j09000mra7d0teh6ldc	hcm-q1	demo-phuong	user-dentist-vu-tien-dat	hcm-q1-chair-2	CONFIRMED	2026-12-31 09:00:00	2026-12-31 10:00:00	Gắn mão 11, 21	staff	2026-12-31 03:56:54.969	2026-12-31 03:56:54.968
cmyb18j0a000nra7d879jbo1c	hcm-q1	demo-thu	user-hygienist-do-ha-my	hcm-q1-chair-1	CANCELLED	2026-12-31 09:15:00	2026-12-31 10:00:00	Tẩy trắng	staff	2026-12-31 03:56:54.97	2026-12-31 03:56:54.97
cmyb18j0b000ora7d9rzti4uv	hcm-q1	patient-quoc-bao	user-dentist-vu-tien-dat	hcm-q1-chair-2	CONFIRMED	2027-01-01 01:30:00	2027-01-01 02:30:00	Nội nha 36, lần 3	staff	2026-12-31 03:56:54.971	2026-12-31 03:56:54.971
cmyb18j0c000pra7dz05kdv9n	hcm-q1	patient-hoang-vy	user-hygienist-do-ha-my	hcm-q1-chair-1	CONFIRMED	2027-01-01 02:00:00	2027-01-01 02:45:00	Trám 36	staff	2026-12-31 03:56:54.972	2026-12-31 03:56:54.972
cmyb18j0e000qra7d4rvdvh8f	hcm-q1	demo-duyen	user-dentist-tran-thao-linh	hcm-q1-chair-4	REQUESTED	2027-01-01 03:00:00	2027-01-01 03:30:00	Khay số 13	staff	2026-12-31 03:56:54.974	2026-12-31 03:56:54.973
cmyb18j0e000rra7da31wzs93	hcm-q1	demo-vinh	user-dentist-le-hoang-nam	hcm-q1-chair-3	CONFIRMED	2027-01-01 07:00:00	2027-01-01 08:00:00	Tái khám implant	staff	2026-12-31 03:56:54.974	2026-12-31 03:56:54.974
cmyb18j0f000sra7d0gul834v	hcm-q1	demo-thu	user-hygienist-do-ha-my	hcm-q1-chair-1	CONFIRMED	2027-01-02 01:00:00	2027-01-02 01:45:00	Tẩy trắng lần 2	staff	2026-12-31 03:56:54.975	2026-12-31 03:56:54.975
cmyb18j0g000tra7d30t5i5v8	hcm-q1	demo-le	user-dentist-vu-tien-dat	hcm-q1-chair-2	CONFIRMED	2027-01-02 02:30:00	2027-01-02 04:00:00	Nội nha 27	staff	2026-12-31 03:56:54.976	2026-12-31 03:56:54.976
cmyb18j0h000ura7d50f8mp94	hcm-q1	patient-bao-chau	user-dentist-vu-tien-dat	hcm-q1-chair-2	CONFIRMED	2027-01-05 02:00:00	2027-01-05 03:00:00	Gắn mão 46	staff	2026-12-31 03:56:54.977	2026-12-31 03:56:54.977
cmyb18j0i000vra7d04trs6tv	hcm-q1	demo-mai	user-hygienist-do-ha-my	hcm-q1-chair-1	CONFIRMED	2027-01-05 03:00:00	2027-01-05 03:45:00	Tái khám miếng trám	staff	2026-12-31 03:56:54.978	2026-12-31 03:56:54.978
cmyb18j0j000wra7dzmk8dkfn	hcm-q1	patient-quoc-bao	user-dentist-vu-tien-dat	hcm-q1-chair-2	COMPLETED	2026-12-24 02:00:00	2026-12-24 03:00:00	Nội nha 36, lần 1	staff	2026-12-31 03:56:54.979	2026-12-31 03:56:54.979
cmyb18j0k000xra7d1dapyrw0	hcm-q1	demo-ngan	user-dentist-vu-tien-dat	hcm-q1-chair-1	COMPLETED	2026-12-24 03:00:00	2026-12-24 03:45:00	Nhổ răng 38	staff	2026-12-31 03:56:54.98	2026-12-31 03:56:54.98
cmyb18j0l000yra7d2fknkau6	hcm-q1	patient-bao-chau	user-dentist-vu-tien-dat	hcm-q1-chair-2	COMPLETED	2026-12-18 02:00:00	2026-12-18 03:00:00	Nội nha 46	staff	2026-12-31 03:56:54.981	2026-12-31 03:56:54.981
cmyb18j0o000zra7dyhfm9jzo	hcm-q1	demo-huy	user-dentist-le-hoang-nam	hcm-q1-chair-3	NO_SHOW	2026-12-29 03:00:00	2026-12-29 04:00:00	Khám	staff	2026-12-31 03:56:54.984	2026-12-31 03:56:54.982
\.
COPY public."StaffProfile" (id, "organizationId", "userId", "clinicId", "employeeCode", title, department, "contractType", "baseSalary", "hireDate", active, "createdAt", "updatedAt", "dateOfBirth", gender, "avatarFileName", "avatarMimeType", "avatarSizeBytes", "avatarStorageProvider", "avatarStorageKey", "avatarThumbnailMimeType", "avatarThumbnailStorageKey") FROM stdin;
\.
COPY public."AttendanceLog" (id, "organizationId", "clinicId", "staffProfileId", "clockInAt", "clockOutAt", "outStatus", source, note, adjusted, "createdAt", "updatedAt") FROM stdin;
\.
COPY public."ClinicalNote" (id, "patientId", "authorId", subjective, objective, assessment, plan, "lockedAt", "createdAt", "updatedAt", prognosis) FROM stdin;
note-minh-anh-implant	patient-minh-anh	user-dentist	Patient reports mild soreness after previous consult.	Soft tissue response normal. CBCT review pending.	Implant candidate remains suitable.	Confirm consent, finalize surgical guide, collect deposit.	\N	2026-12-25 20:10:28.804	2026-12-25 20:10:28.804	\N
note-hoang-vy-ortho	patient-hoang-vy	user-hygienist	Guardian reports patient is comfortable with aligner wear.	Minor crowding remains on lower anterior segment.	Refinement phase appropriate.	Proceed with retention scan and guardian approval.	2026-04-24 09:00:00	2026-12-25 20:10:28.809	2026-12-25 20:10:28.809	\N
\.
COPY public."CrmLead" (id, "organizationId", "clinicId", "patientId", "ownerId", status, source, name, phone, email, "campaignName", "nextFollowUpAt", "convertedAt", "lostReason", note, "createdAt", "updatedAt") FROM stdin;
\.
COPY public."CommunicationThread" (id, "organizationId", "clinicId", "patientId", "leadId", channel, subject, status, "createdAt", "updatedAt") FROM stdin;
\.
COPY public."CommunicationMessage" (id, "threadId", "senderUserId", direction, channel, body, attachments, "externalId", "sentAt", "readAt", "createdAt") FROM stdin;
\.
COPY public."CommunityPost" (id, "organizationId", "clinicId", "authorId", type, title, body, tags, "createdAt", "updatedAt") FROM stdin;
post-implant-handoff	org_nhavista	hcm-q1	user-dentist	SHIFT_HANDOFF	Implant consult queue needs CBCT review	Three implant consults are waiting for CBCT sign-off before treatment plan approval.	{implant,handoff}	2026-12-25 20:10:28.815	2026-12-25 20:10:28.815
post-consent-rollout	org_nhavista	\N	user-area	POLICY	Updated patient consent script	Front desk should use the simple Vietnamese consent script for every new patient profile.	{consent,front-desk}	2026-12-25 20:10:28.822	2026-12-25 20:10:28.822
post-pediatric-recall	org_nhavista	dn-haichau	user-manager	TRAINING	Pediatric recall checklist	Da Nang team reduced missed recalls by calling guardians two days before the visit.	{training,recall}	2026-12-25 20:10:28.824	2026-12-25 20:10:28.824
\.
COPY public."PayrollRun" (id, "organizationId", "clinicId", status, "periodStart", "periodEnd", "grossAmount", "deductionAmount", "netAmount", "generatedAt", "approvedAt", "paidAt", "createdAt", "updatedAt") FROM stdin;
\.
COPY public."ServiceCategory" (id, "organizationId", code, name, "nameEn", description, "sortOrder", active, "createdAt", "updatedAt") FROM stdin;
cmy3fdg2j0000ls7dv8b6whkn	org_nhavista	diagnostics	Khám và chẩn đoán	Diagnostics	\N	10	t	2026-12-25 20:10:29.659	2026-12-25 20:10:29.659
cmy3fdg2r0001ls7dyk2d1moe	org_nhavista	preventive	Dự phòng	Preventive	\N	20	t	2026-12-25 20:10:29.667	2026-12-25 20:10:29.667
cmy3fdg2s0002ls7dmtuqdal8	org_nhavista	restorative	Phục hồi	Restorative	\N	30	t	2026-12-25 20:10:29.668	2026-12-25 20:10:29.668
cmy3fdg2w0003ls7d8mwl1trz	org_nhavista	endodontics	Nội nha	Endodontics	\N	40	t	2026-12-25 20:10:29.672	2026-12-25 20:10:29.672
cmy3fdg2x0004ls7d7ff8gbfn	org_nhavista	periodontics	Nha chu	Periodontics	\N	50	t	2026-12-25 20:10:29.673	2026-12-25 20:10:29.673
cmy3fdg2y0005ls7d4z7b0yg4	org_nhavista	surgery	Phẫu thuật	Oral surgery	\N	60	t	2026-12-25 20:10:29.674	2026-12-25 20:10:29.674
cmy3fdg340006ls7dyjuz1vj4	org_nhavista	prosthodontics	Phục hình	Prosthodontics	\N	70	t	2026-12-25 20:10:29.68	2026-12-25 20:10:29.68
cmy3fdg360007ls7d4cjclljg	org_nhavista	implant	Implant	Implant	\N	80	t	2026-12-25 20:10:29.682	2026-12-25 20:10:29.682
cmy3fdg380008ls7d694po6hf	org_nhavista	orthodontics	Chỉnh nha	Orthodontics	\N	90	t	2026-12-25 20:10:29.684	2026-12-25 20:10:29.684
cmy3fdg3c0009ls7dlzwqz8nn	org_nhavista	pediatric	Nha trẻ em	Pediatric dentistry	\N	100	t	2026-12-25 20:10:29.688	2026-12-25 20:10:29.688
cmy3fdg3d000als7dne8tvs9h	org_nhavista	emergency	Cấp cứu	Emergency	\N	110	t	2026-12-25 20:10:29.689	2026-12-25 20:10:29.689
cmy3fdg3g000bls7dbvd0mdti	org_nhavista	lab-digital	Labo và kỹ thuật số	Lab and digital	\N	120	t	2026-12-25 20:10:29.692	2026-12-25 20:10:29.692
\.
COPY public."ServiceCatalogItem" (id, "organizationId", "categoryId", code, name, "nameEn", description, status, "defaultPrice", "defaultDurationMinutes", "targetMode", billable, taxable, "consentRequired", "clinicalTemplate", version, "createdAt", "updatedAt", "defaultCompensationRuleId") FROM stdin;
cmy3fdgio0045ls7dgj10huon	org_nhavista	cmy3fdg2j0000ls7dv8b6whkn	TMJ	Khám khớp thái dương hàm	TMJ/TMD assessment	\N	ACTIVE	600000.00	60	MOUTH	t	f	t	\N	pilot-ops-2026-05	2026-12-25 20:10:30.24	2026-12-25 20:10:30.24	\N
cmy3fdgj2004bls7dg71bynoa	org_nhavista	cmy3fdg2j0000ls7dv8b6whkn	PHOT	Bộ ảnh trong miệng chuẩn hóa	Clinical photo series	\N	ACTIVE	250000.00	30	MOUTH	t	f	f	\N	pilot-ops-2026-05	2026-12-25 20:10:30.254	2026-12-25 20:10:30.254	\N
cmy3fdgjk004hls7d4aoqx8g9	org_nhavista	cmy3fdg3g000bls7dbvd0mdti	SCAN	Scan trong miệng	Intraoral scan	\N	ACTIVE	600000.00	40	MOUTH	t	f	f	\N	pilot-ops-2026-05	2026-12-25 20:10:30.272	2026-12-25 20:10:30.272	\N
cmy3fdgk4004tls7dmiv27mf8	org_nhavista	cmy3fdg3g000bls7dbvd0mdti	WAXUP	Wax-up / mock-up thẩm mỹ	Diagnostic wax-up / mock-up	\N	ACTIVE	2500000.00	90	TOOTH_OR_GROUP	t	f	f	\N	pilot-ops-2026-05	2026-12-25 20:10:30.292	2026-12-25 20:10:30.292	\N
cmy3fdgkd004zls7dcmctg8kb	org_nhavista	cmy3fdg3g000bls7dbvd0mdti	DSD	Thiết kế nụ cười kỹ thuật số	Digital smile design	\N	ACTIVE	3000000.00	120	MOUTH	t	f	f	\N	pilot-ops-2026-05	2026-12-25 20:10:30.301	2026-12-25 20:10:30.301	\N
cmy3fdgki0055ls7dk5j37cgz	org_nhavista	cmy3fdg2r0001ls7dyk2d1moe	AIRFLOW	Làm sạch Biofilm Airflow	Airflow biofilm cleaning	\N	ACTIVE	850000.00	60	MOUTH	t	f	f	\N	pilot-ops-2026-05	2026-12-25 20:10:30.306	2026-12-25 20:10:30.306	\N
cmy3fdgko005bls7dfaujszv4	org_nhavista	cmy3fdg340006ls7dyjuz1vj4	MOUTHGUARD	Máng bảo vệ thể thao	Sports mouthguard	\N	ACTIVE	1800000.00	60	ARCH	t	f	f	\N	pilot-ops-2026-05	2026-12-25 20:10:30.312	2026-12-25 20:10:30.312	\N
cmy3fdgkw005hls7dbdzki515	org_nhavista	cmy3fdg340006ls7dyjuz1vj4	OCC-GUARD	Máng chống nghiến nâng cao	Occlusal splint	\N	ACTIVE	2800000.00	80	ARCH	t	f	f	\N	pilot-ops-2026-05	2026-12-25 20:10:30.32	2026-12-25 20:10:30.32	\N
cmy3fdgl5005nls7d222fj4te	org_nhavista	cmy3fdg340006ls7dyjuz1vj4	CROWN-TEMP	Mão tạm	Temporary crown	\N	ACTIVE	900000.00	60	TOOTH	t	f	f	\N	pilot-ops-2026-05	2026-12-25 20:10:30.329	2026-12-25 20:10:30.329	\N
cmy3fdgm50065ls7d1qcszjrh	org_nhavista	cmy3fdg340006ls7dyjuz1vj4	DENTURE-FLEX	Hàm tháo lắp nhựa dẻo	Flexible removable denture	\N	ACTIVE	6500000.00	140	TOOTH_OR_GROUP	t	f	f	\N	pilot-ops-2026-05	2026-12-25 20:10:30.365	2026-12-25 20:10:30.365	\N
cmy3fdgmh006bls7dk549dqzb	org_nhavista	cmy3fdg340006ls7dyjuz1vj4	DENTURE-FRAME	Hàm khung kim loại	Cast partial denture	\N	ACTIVE	8500000.00	150	TOOTH_OR_GROUP	t	f	f	\N	pilot-ops-2026-05	2026-12-25 20:10:30.377	2026-12-25 20:10:30.377	\N
cmy3fdgn6006nls7d5wdz5b2r	org_nhavista	cmy3fdg360007ls7d4cjclljg	IMPL-ALLON4	Phục hình toàn hàm trên implant	Full-arch implant restoration	\N	ACTIVE	180000000.00	360	ARCH	t	f	t	\N	pilot-ops-2026-05	2026-12-25 20:10:30.402	2026-12-25 20:10:30.402	\N
cmy3fdgnm006zls7d0uqqnar9	org_nhavista	cmy3fdg2y0005ls7d4z7b0yg4	FRENECT	Cắt thắng môi/lưỡi	Frenectomy	\N	ACTIVE	1800000.00	60	TOOTH_OR_GROUP	t	f	t	\N	pilot-ops-2026-05	2026-12-25 20:10:30.418	2026-12-25 20:10:30.418	\N
cmy3fdgnv0075ls7dsycfreig	org_nhavista	cmy3fdg380008ls7d694po6hf	MINISCREW	Mini vít chỉnh nha	Orthodontic mini-screw	\N	ACTIVE	2500000.00	45	TOOTH_OR_GROUP	t	f	t	\N	pilot-ops-2026-05	2026-12-25 20:10:30.427	2026-12-25 20:10:30.427	\N
cmy3fdgo5007bls7dqsjmzl06	org_nhavista	cmy3fdg380008ls7d694po6hf	ORTHO-ACT	Tái khám chỉnh nha định kỳ	Orthodontic activation visit	\N	ACTIVE	500000.00	35	MOUTH	t	f	f	\N	pilot-ops-2026-05	2026-12-25 20:10:30.437	2026-12-25 20:10:30.437	\N
cmy3fdgog007hls7d3zdodc87	org_nhavista	cmy3fdg380008ls7d694po6hf	CLEAR-RETAINER	Hàm duy trì trong suốt	Clear retainer	\N	ACTIVE	1800000.00	45	ARCH	t	f	f	\N	pilot-ops-2026-05	2026-12-25 20:10:30.448	2026-12-25 20:10:30.448	\N
cmy3fdgop007nls7dozw4x463	org_nhavista	cmy3fdg3c0009ls7dlzwqz8nn	SPACE-REG	Tái khám dự phòng trẻ em	Pediatric preventive recall	\N	ACTIVE	200000.00	30	MOUTH	t	f	f	\N	pilot-ops-2026-05	2026-12-25 20:10:30.457	2026-12-25 20:10:30.457	\N
cmy3fdgle005tls7dsz0vjd2p	org_nhavista	cmy3fdg340006ls7dyjuz1vj4	CROWN-PFM	Mão sứ kim loại	PFM crown	\N	ACTIVE	2800000.00	120	TOOTH	t	f	f	\N	pilot-ops-2026-05	2026-12-25 20:10:30.338	2026-12-31 03:56:55.079	\N
cmy3fdgnh006tls7dzx07hwwm	org_nhavista	cmy3fdg2y0005ls7d4z7b0yg4	ALVEO	Nhổ răng khôn	Alveoloplasty / socket debridement	\N	ACTIVE	2500000.00	90	TOOTH_OR_GROUP	t	f	t	\N	pilot-ops-2026-05	2026-12-25 20:10:30.413	2026-12-31 03:56:55.08	\N
cmy3fdgoz007tls7da35l0arw	org_nhavista	cmy3fdg3c0009ls7dlzwqz8nn	SDF	Trám composite	SDF caries arrest	\N	ACTIVE	350000.00	30	TOOTH_OR_GROUP	t	f	f	\N	pilot-ops-2026-05	2026-12-25 20:10:30.467	2026-12-31 03:56:55.084	\N
cmy3fdgpa007zls7du3wbhe8c	org_nhavista	cmy3fdg3d000als7dne8tvs9h	TRAUMA-SPLINT	Nội nha răng hàm	Dental trauma splint	\N	ACTIVE	2200000.00	70	TOOTH_OR_GROUP	t	f	t	\N	pilot-ops-2026-05	2026-12-25 20:10:30.478	2026-12-31 03:56:55.086	\N
cmy3fdgmx006hls7dvlhrrki2	org_nhavista	cmy3fdg360007ls7d4cjclljg	IMPL-GUIDE	Implant Hàn Quốc	Implant surgical guide	\N	ACTIVE	3500000.00	90	TOOTH_OR_GROUP	t	f	t	\N	pilot-ops-2026-05	2026-12-25 20:10:30.393	2026-12-31 03:56:55.089	\N
cmy3fdgjx004nls7d876l6wzz	org_nhavista	cmy3fdg3g000bls7dbvd0mdti	MODEL3D	Khay trong suốt	3D printed model	\N	ACTIVE	450000.00	45	ARCH	t	f	f	\N	pilot-ops-2026-05	2026-12-25 20:10:30.285	2026-12-31 03:56:55.091	\N
cmy3fdglj005zls7do6rld5s3	org_nhavista	cmy3fdg340006ls7dyjuz1vj4	CROWN-EMAX	Mặt dán sứ E.max	E.max ceramic restoration	\N	ACTIVE	8000000.00	150	TOOTH	t	f	f	\N	pilot-ops-2026-05	2026-12-25 20:10:30.343	2026-12-31 03:56:55.093	\N
\.
COPY public."ServiceCompensationRule" (id, "organizationId", "serviceId", code, name, version, active, "effectiveFrom", "effectiveTo", "createdAt", "updatedAt", description) FROM stdin;
\.
COPY public."TreatmentPlan" (id, "patientId", title, status, "totalAmount", "patientDue", "createdAt", "updatedAt") FROM stdin;
plan-implant-minh-anh	patient-minh-anh	Implant restoration, lower molar	PRESENTED	39000000.00	39000000.00	2026-12-25 20:10:28.705	2026-12-25 20:10:28.705
plan-ortho-hoang-vy	patient-hoang-vy	Ortho refinement and retention	ACCEPTED	18000000.00	12000000.00	2026-12-25 20:10:28.708	2026-12-25 20:10:28.708
plan-endo-bao-chau	patient-bao-chau	Endodontic retreatment	IN_PROGRESS	9500000.00	5000000.00	2026-12-25 20:10:28.714	2026-12-25 20:10:28.714
\.
COPY public."TreatmentService" (id, "organizationId", "clinicId", "patientId", "treatmentPlanId", "serviceCatalogItemId", "createdById", "serviceCode", "serviceName", "targetSummary", teeth, status, "finalPrice", "currentProgressPercent", "currentStepSequence", "createdAt", "updatedAt", "compensationRuleCode", "compensationRuleId", "compensationRuleName", "compensationRuleVersion") FROM stdin;
tsvc_e7ed814ee09bf77858ceae0185112bce	org_nhavista	hcm-q1	patient-bao-chau	\N	cmy3fdgpa007zls7du3wbhe8c	user-owner	PT000005-TRAUMA-SPLINT01	Nội nha răng hàm	Đau tự phát về đêm 3 ngày. Trám đủ chiều dài ba ống.	{R46}	COMPLETED	2200000.00	100.00	4	2026-12-18 03:00:00	2026-12-31 03:56:55.142	\N	\N	\N	\N
tsvc_dc3c7074f9f02bda75d5bcea4cd931fa	org_nhavista	hcm-q1	patient-bao-chau	\N	cmy3fdgle005tls7dsz0vjd2p	user-owner	PT000005-CROWN-PFM01	Mão sứ kim loại	Chọn zirconia, hẹn lấy dấu hôm nay.	{R46}	IN_PROGRESS	2800000.00	30.00	\N	2026-12-18 03:00:00	2026-12-31 03:56:55.18	\N	\N	\N	\N
tsvc_724cd924aec3a74201fb7d5b20e23aa9	org_nhavista	hcm-q1	patient-bao-chau	\N	cmy3fdglj005zls7do6rld5s3	user-owner	PT000005-CROWN-EMAX01	Mặt dán sứ E.max	Màu BL3. Bệnh nhân hài lòng.	{R11}	COMPLETED	8000000.00	100.00	4	2026-09-02 03:00:00	2026-12-31 03:56:55.214	\N	\N	\N	\N
tsvc_ed1dfa13a0f66bb836e276f777dc4ddc	org_nhavista	hcm-q1	patient-bao-chau	\N	cmy3fdglj005zls7do6rld5s3	user-owner	PT000005-CROWN-EMAX02	Mặt dán sứ E.max	Màu BL3. Bệnh nhân hài lòng.	{R21}	COMPLETED	8000000.00	100.00	4	2026-09-02 03:00:00	2026-12-31 03:56:55.239	\N	\N	\N	\N
tsvc_b4c5c045e2813c4a9ce408d9a63831f5	org_nhavista	hcm-q1	patient-bao-chau	\N	cmy3fdgoz007tls7da35l0arw	user-owner	PT000005-SDF01	Trám composite	Sâu mặt nhai, mặt xa, chưa đau.	{R36}	PLANNED	350000.00	0.00	\N	2026-11-03 03:00:00	2026-12-31 03:56:55.25	\N	\N	\N	\N
tsvc_5047a01e2e0b64ca82a6adfc3395c6c8	org_nhavista	hcm-q1	patient-quoc-bao	\N	cmy3fdgpa007zls7du3wbhe8c	user-owner	PT000002-TRAUMA-SPLINT01	Nội nha răng hàm	Viêm tủy không hồi phục. Mở tủy, lấy tủy, băng thuốc.	{R36}	IN_PROGRESS	2200000.00	50.00	\N	2026-12-24 03:00:00	2026-12-31 03:56:55.279	\N	\N	\N	\N
tsvc_24f090aa5ff473c9a6344a105a51315d	org_nhavista	hcm-q1	patient-quoc-bao	\N	cmy3fdgmx006hls7dvlhrrki2	user-owner	PT000002-IMPL-GUIDE01	Implant Hàn Quốc	Trụ 4.0 x 10, vững tốt.	{R46}	COMPLETED	3500000.00	100.00	4	2026-03-06 03:00:00	2026-12-31 03:56:55.315	\N	\N	\N	\N
tsvc_84d61441630d2a11ef3ec8ce54609b65	org_nhavista	hcm-q1	demo-vinh	\N	cmy3fdgmx006hls7dvlhrrki2	user-owner	PT000007-IMPL-GUIDE01	Implant Hàn Quốc	Xương rộng 8 mm. Đã đặt cọc một nửa.	{R46}	IN_PROGRESS	3500000.00	20.00	1	2026-12-01 03:00:00	2026-12-31 03:56:55.349	\N	\N	\N	\N
tsvc_08880e56867f3fadb782d84d3409745d	org_nhavista	hcm-q1	demo-mai	\N	cmy3fdgoz007tls7da35l0arw	user-owner	PT000006-SDF01	Trám composite	Sâu mặt nhai, ê khi uống lạnh.	{R14}	PLANNED	350000.00	0.00	\N	2026-12-20 03:00:00	2026-12-31 03:56:55.36	\N	\N	\N	\N
tsvc_101a7b8ec35d73de1b636e3b5ac09627	org_nhavista	hcm-q1	demo-mai	\N	cmy3fdgoz007tls7da35l0arw	user-owner	PT000006-SDF02	Trám composite	Sâu mặt nhai, ê khi uống lạnh.	{R15}	PLANNED	350000.00	0.00	\N	2026-12-20 03:00:00	2026-12-31 03:56:55.362	\N	\N	\N	\N
tsvc_2439ef602cbeb54d7e9d935afa4c35ef	org_nhavista	hcm-q1	patient-hoang-vy	\N	cmy3fdgki0055ls7dk5j37cgz	user-owner	PT000003-AIRFLOW01	Làm sạch Biofilm Airflow	Vôi nhiều mặt trong răng cửa dưới.	{R11}	COMPLETED	850000.00	100.00	4	2026-12-31 03:56:55.368	2026-12-31 03:56:55.375	\N	\N	\N	\N
tsvc_9bbb89bb44319291efd1d5d5a01c3df0	org_nhavista	hcm-q1	patient-minh-anh	\N	cmy3fdgle005tls7dsz0vjd2p	user-owner	PT000001-CROWN-PFM01	Mão sứ kim loại	Thử sườn khít sát.	{R26}	IN_PROGRESS	2800000.00	60.00	\N	2026-12-12 03:00:00	2026-12-31 03:56:55.419	\N	\N	\N	\N
tsvc_c69427e0384ba81d1d8b6336f71a367e	org_nhavista	hcm-q1	demo-duyen	\N	cmy3fdgjx004nls7d876l6wzz	user-owner	PT000008-MODEL3D01	Khay trong suốt	Khay 12 trên 30.	{R11}	IN_PROGRESS	450000.00	40.00	\N	2026-07-04 03:00:00	2026-12-31 03:56:55.446	\N	\N	\N	\N
tsvc_5ef5e214074141a12bdb008ed44d4fae	org_nhavista	hcm-q1	demo-long	\N	cmy3fdgnh006tls7dzx07hwwm	user-owner	PT000013-ALVEO01	Nhổ răng khôn	Mọc nghiêng, viêm quanh thân răng 2 lần.	{R38}	PLANNED	2500000.00	0.00	\N	2026-12-22 03:00:00	2026-12-31 03:56:55.455	\N	\N	\N	\N
tsvc_285f5212ea77c9a94455de689286c295	org_nhavista	hcm-q1	demo-phuong	\N	cmy3fdgle005tls7dsz0vjd2p	user-owner	PT000018-CROWN-PFM01	Mão sứ kim loại	Gãy hai răng cửa do ngã xe.	{R11}	IN_PROGRESS	2800000.00	70.00	\N	2026-12-10 03:00:00	2026-12-31 03:56:55.486	\N	\N	\N	\N
tsvc_d5c89d364e66e47849c6f60ed37c8b4f	org_nhavista	hcm-q1	demo-phuong	\N	cmy3fdgle005tls7dsz0vjd2p	user-owner	PT000018-CROWN-PFM02	Mão sứ kim loại	Gãy hai răng cửa do ngã xe.	{R21}	IN_PROGRESS	2800000.00	70.00	\N	2026-12-10 03:00:00	2026-12-31 03:56:55.512	\N	\N	\N	\N
tsvc_ef83b3e1365cf03a50cfd3a66ef2eea1	org_nhavista	hcm-q1	patient-gia-han	\N	cmy3fdgoz007tls7da35l0arw	user-owner	PT000004-SDF01	Trám composite	Sâu hố rãnh mặt nhai.	{R65}	PLANNED	350000.00	0.00	\N	2026-12-15 03:00:00	2026-12-31 03:56:55.522	\N	\N	\N	\N
\.
COPY public."TreatmentServiceProgressEvent" (id, "organizationId", "clinicId", "treatmentServiceId", "performedById", "clinicalSupportId", "assistantPrimaryId", "assistantSecondaryId", "fromProgressPercent", "toProgressPercent", "progressDeltaPercent", "fromStepSequence", "toStepSequence", note, "occurredAt", "createdAt", "updatedAt", "consultantId") FROM stdin;
pevt_382b50bce459b07e1544e55b830587b2	org_nhavista	hcm-q1	tsvc_e7ed814ee09bf77858ceae0185112bce	user-dentist-vu-tien-dat	\N	\N	\N	0.00	100.00	100.00	\N	\N	Đau tự phát về đêm 3 ngày. Trám đủ chiều dài ba ống.	2026-12-18 03:00:00	2026-12-31 03:56:55.115	2026-12-31 03:56:55.144	user-dentist-vu-tien-dat
pevt_13d48544a753c5b4ad3fd28c5ced080f	org_nhavista	hcm-q1	tsvc_dc3c7074f9f02bda75d5bcea4cd931fa	user-dentist-vu-tien-dat	\N	\N	\N	0.00	30.00	30.00	\N	\N	Chọn zirconia, hẹn lấy dấu hôm nay.	2026-12-18 03:00:00	2026-12-31 03:56:55.161	2026-12-31 03:56:55.182	user-dentist-vu-tien-dat
pevt_859cdcc04cb046fa2ecf334d2bca2712	org_nhavista	hcm-q1	tsvc_724cd924aec3a74201fb7d5b20e23aa9	user-dentist-le-hoang-nam	\N	\N	\N	0.00	100.00	100.00	\N	\N	Màu BL3. Bệnh nhân hài lòng.	2026-09-02 03:00:00	2026-12-31 03:56:55.197	2026-12-31 03:56:55.216	user-dentist-le-hoang-nam
pevt_b7fa329fa4d44b87349995c248464f77	org_nhavista	hcm-q1	tsvc_ed1dfa13a0f66bb836e276f777dc4ddc	user-dentist-le-hoang-nam	\N	\N	\N	0.00	100.00	100.00	\N	\N	Màu BL3. Bệnh nhân hài lòng.	2026-09-02 03:00:00	2026-12-31 03:56:55.222	2026-12-31 03:56:55.24	user-dentist-le-hoang-nam
pevt_52d667992e0ed18737bd2ccfe0456aa9	org_nhavista	hcm-q1	tsvc_5047a01e2e0b64ca82a6adfc3395c6c8	user-dentist-vu-tien-dat	\N	\N	\N	0.00	50.00	50.00	\N	\N	Viêm tủy không hồi phục. Mở tủy, lấy tủy, băng thuốc.	2026-12-24 03:00:00	2026-12-31 03:56:55.262	2026-12-31 03:56:55.281	user-dentist-vu-tien-dat
pevt_eb1b511b8aeff2ff96ad3cbf1a466c14	org_nhavista	hcm-q1	tsvc_24f090aa5ff473c9a6344a105a51315d	user-dentist-le-hoang-nam	\N	\N	\N	0.00	100.00	100.00	\N	\N	Trụ 4.0 x 10, vững tốt.	2026-03-06 03:00:00	2026-12-31 03:56:55.293	2026-12-31 03:56:55.316	user-dentist-le-hoang-nam
pevt_2ccb2eaa9d3a909f88a9775aa50ca2ff	org_nhavista	hcm-q1	tsvc_84d61441630d2a11ef3ec8ce54609b65	user-dentist-le-hoang-nam	\N	\N	\N	0.00	20.00	20.00	\N	\N	Xương rộng 8 mm. Đã đặt cọc một nửa.	2026-12-01 03:00:00	2026-12-31 03:56:55.327	2026-12-31 03:56:55.351	user-dentist-le-hoang-nam
pevt_6f7d9df256db9090e76c67b72a02cf59	org_nhavista	hcm-q1	tsvc_2439ef602cbeb54d7e9d935afa4c35ef	user-hygienist-do-ha-my	\N	\N	\N	0.00	100.00	100.00	\N	\N	Vôi nhiều mặt trong răng cửa dưới.	2026-12-31 03:56:55.375	2026-12-31 03:56:55.375	2026-12-31 03:56:55.375	user-hygienist-do-ha-my
pevt_01acd77a6dd2ab71a8c8923f63cdbb0c	org_nhavista	hcm-q1	tsvc_9bbb89bb44319291efd1d5d5a01c3df0	user-dentist-le-hoang-nam	\N	\N	\N	0.00	60.00	60.00	\N	\N	Thử sườn khít sát.	2026-12-12 03:00:00	2026-12-31 03:56:55.4	2026-12-31 03:56:55.42	user-dentist-le-hoang-nam
pevt_c9939109f8158af1d3ea2e557c1e19c3	org_nhavista	hcm-q1	tsvc_c69427e0384ba81d1d8b6336f71a367e	user-dentist-tran-thao-linh	\N	\N	\N	0.00	40.00	40.00	\N	\N	Khay 12 trên 30.	2026-07-04 03:00:00	2026-12-31 03:56:55.431	2026-12-31 03:56:55.447	user-dentist-tran-thao-linh
pevt_527e464166eec979dd67a390c8b17ec1	org_nhavista	hcm-q1	tsvc_285f5212ea77c9a94455de689286c295	user-dentist-vu-tien-dat	\N	\N	\N	0.00	70.00	70.00	\N	\N	Gãy hai răng cửa do ngã xe.	2026-12-10 03:00:00	2026-12-31 03:56:55.468	2026-12-31 03:56:55.487	user-dentist-vu-tien-dat
pevt_5d11a1b0d7cb2545c6766d7565bb0253	org_nhavista	hcm-q1	tsvc_d5c89d364e66e47849c6f60ed37c8b4f	user-dentist-vu-tien-dat	\N	\N	\N	0.00	70.00	70.00	\N	\N	Gãy hai răng cửa do ngã xe.	2026-12-10 03:00:00	2026-12-31 03:56:55.495	2026-12-31 03:56:55.514	user-dentist-vu-tien-dat
\.
COPY public."CompensationAccrual" (id, "organizationId", "clinicId", "treatmentServiceId", "progressEventId", "ruleId", "payrollRunId", status, "serviceAmount", "earnedProgressPercent", "doctorPoolAmount", "assistantPoolAmount", "totalAmount", "createdAt", "updatedAt", "ruleCode", "ruleName", "ruleSnapshot", "ruleVersion") FROM stdin;
cacc_17d546e03711ce21439461ad866e2c4d	org_nhavista	hcm-q1	tsvc_e7ed814ee09bf77858ceae0185112bce	pevt_382b50bce459b07e1544e55b830587b2	\N	\N	EARNED	2200000.00	100.00	220000.00	44000.00	264000.00	2026-12-31 03:56:55.115	2026-12-31 03:56:55.115	\N	\N	{"doctorShares": {"operatorPercent": 50.0, "consultantPercent": 20.0, "clinicalSupportPercent": 30.0}, "assistantShares": {"primaryPercent": 70.0, "secondaryPercent": 30.0}, "doctorPoolPercent": 10.0, "assistantPoolPercent": 2.0, "fallbackMissingClinicalSupportToOperator": true, "fallbackMissingAssistantPrimaryToOperator": true, "fallbackMissingAssistantSecondaryToPrimary": true}	\N
cacc_db8590ca3625a90f1adaedc90ff8ea31	org_nhavista	hcm-q1	tsvc_dc3c7074f9f02bda75d5bcea4cd931fa	pevt_13d48544a753c5b4ad3fd28c5ced080f	\N	\N	EARNED	2800000.00	30.00	84000.00	16800.00	100800.00	2026-12-31 03:56:55.161	2026-12-31 03:56:55.161	\N	\N	{"doctorShares": {"operatorPercent": 50.0, "consultantPercent": 20.0, "clinicalSupportPercent": 30.0}, "assistantShares": {"primaryPercent": 70.0, "secondaryPercent": 30.0}, "doctorPoolPercent": 10.0, "assistantPoolPercent": 2.0, "fallbackMissingClinicalSupportToOperator": true, "fallbackMissingAssistantPrimaryToOperator": true, "fallbackMissingAssistantSecondaryToPrimary": true}	\N
cacc_294892bb9ed2f13e8f8941a6287727e7	org_nhavista	hcm-q1	tsvc_724cd924aec3a74201fb7d5b20e23aa9	pevt_859cdcc04cb046fa2ecf334d2bca2712	\N	\N	EARNED	8000000.00	100.00	800000.00	160000.00	960000.00	2026-12-31 03:56:55.197	2026-12-31 03:56:55.197	\N	\N	{"doctorShares": {"operatorPercent": 50.0, "consultantPercent": 20.0, "clinicalSupportPercent": 30.0}, "assistantShares": {"primaryPercent": 70.0, "secondaryPercent": 30.0}, "doctorPoolPercent": 10.0, "assistantPoolPercent": 2.0, "fallbackMissingClinicalSupportToOperator": true, "fallbackMissingAssistantPrimaryToOperator": true, "fallbackMissingAssistantSecondaryToPrimary": true}	\N
cacc_f6134bd0f634997aaadc6ca943be22e6	org_nhavista	hcm-q1	tsvc_ed1dfa13a0f66bb836e276f777dc4ddc	pevt_b7fa329fa4d44b87349995c248464f77	\N	\N	EARNED	8000000.00	100.00	800000.00	160000.00	960000.00	2026-12-31 03:56:55.222	2026-12-31 03:56:55.222	\N	\N	{"doctorShares": {"operatorPercent": 50.0, "consultantPercent": 20.0, "clinicalSupportPercent": 30.0}, "assistantShares": {"primaryPercent": 70.0, "secondaryPercent": 30.0}, "doctorPoolPercent": 10.0, "assistantPoolPercent": 2.0, "fallbackMissingClinicalSupportToOperator": true, "fallbackMissingAssistantPrimaryToOperator": true, "fallbackMissingAssistantSecondaryToPrimary": true}	\N
cacc_2b84d6861199c04320480d7c69889aad	org_nhavista	hcm-q1	tsvc_5047a01e2e0b64ca82a6adfc3395c6c8	pevt_52d667992e0ed18737bd2ccfe0456aa9	\N	\N	EARNED	2200000.00	50.00	110000.00	22000.00	132000.00	2026-12-31 03:56:55.262	2026-12-31 03:56:55.262	\N	\N	{"doctorShares": {"operatorPercent": 50.0, "consultantPercent": 20.0, "clinicalSupportPercent": 30.0}, "assistantShares": {"primaryPercent": 70.0, "secondaryPercent": 30.0}, "doctorPoolPercent": 10.0, "assistantPoolPercent": 2.0, "fallbackMissingClinicalSupportToOperator": true, "fallbackMissingAssistantPrimaryToOperator": true, "fallbackMissingAssistantSecondaryToPrimary": true}	\N
cacc_fc2a392f4b43ec635e37992bc9a0c912	org_nhavista	hcm-q1	tsvc_24f090aa5ff473c9a6344a105a51315d	pevt_eb1b511b8aeff2ff96ad3cbf1a466c14	\N	\N	EARNED	3500000.00	100.00	350000.00	70000.00	420000.00	2026-12-31 03:56:55.293	2026-12-31 03:56:55.293	\N	\N	{"doctorShares": {"operatorPercent": 50.0, "consultantPercent": 20.0, "clinicalSupportPercent": 30.0}, "assistantShares": {"primaryPercent": 70.0, "secondaryPercent": 30.0}, "doctorPoolPercent": 10.0, "assistantPoolPercent": 2.0, "fallbackMissingClinicalSupportToOperator": true, "fallbackMissingAssistantPrimaryToOperator": true, "fallbackMissingAssistantSecondaryToPrimary": true}	\N
cacc_b3a5a2d36221eb74c296a3f6fa8c6f0f	org_nhavista	hcm-q1	tsvc_84d61441630d2a11ef3ec8ce54609b65	pevt_2ccb2eaa9d3a909f88a9775aa50ca2ff	\N	\N	EARNED	3500000.00	20.00	70000.00	14000.00	84000.00	2026-12-31 03:56:55.327	2026-12-31 03:56:55.327	\N	\N	{"doctorShares": {"operatorPercent": 50.0, "consultantPercent": 20.0, "clinicalSupportPercent": 30.0}, "assistantShares": {"primaryPercent": 70.0, "secondaryPercent": 30.0}, "doctorPoolPercent": 10.0, "assistantPoolPercent": 2.0, "fallbackMissingClinicalSupportToOperator": true, "fallbackMissingAssistantPrimaryToOperator": true, "fallbackMissingAssistantSecondaryToPrimary": true}	\N
cacc_c07b32f20ce949c82dbbe76e6adfa6d1	org_nhavista	hcm-q1	tsvc_2439ef602cbeb54d7e9d935afa4c35ef	pevt_6f7d9df256db9090e76c67b72a02cf59	\N	\N	EARNED	850000.00	100.00	85000.00	17000.00	102000.00	2026-12-31 03:56:55.375	2026-12-31 03:56:55.375	\N	\N	{"doctorShares": {"operatorPercent": 50.0, "consultantPercent": 20.0, "clinicalSupportPercent": 30.0}, "assistantShares": {"primaryPercent": 70.0, "secondaryPercent": 30.0}, "doctorPoolPercent": 10.0, "assistantPoolPercent": 2.0, "fallbackMissingClinicalSupportToOperator": true, "fallbackMissingAssistantPrimaryToOperator": true, "fallbackMissingAssistantSecondaryToPrimary": true}	\N
cacc_d721baf30607c21765f4509d0b741ff8	org_nhavista	hcm-q1	tsvc_9bbb89bb44319291efd1d5d5a01c3df0	pevt_01acd77a6dd2ab71a8c8923f63cdbb0c	\N	\N	EARNED	2800000.00	60.00	168000.00	33600.00	201600.00	2026-12-31 03:56:55.4	2026-12-31 03:56:55.4	\N	\N	{"doctorShares": {"operatorPercent": 50.0, "consultantPercent": 20.0, "clinicalSupportPercent": 30.0}, "assistantShares": {"primaryPercent": 70.0, "secondaryPercent": 30.0}, "doctorPoolPercent": 10.0, "assistantPoolPercent": 2.0, "fallbackMissingClinicalSupportToOperator": true, "fallbackMissingAssistantPrimaryToOperator": true, "fallbackMissingAssistantSecondaryToPrimary": true}	\N
cacc_1b12d5cbad990cb9d99c68f8ade3895e	org_nhavista	hcm-q1	tsvc_c69427e0384ba81d1d8b6336f71a367e	pevt_c9939109f8158af1d3ea2e557c1e19c3	\N	\N	EARNED	450000.00	40.00	18000.00	3600.00	21600.00	2026-12-31 03:56:55.431	2026-12-31 03:56:55.431	\N	\N	{"doctorShares": {"operatorPercent": 50.0, "consultantPercent": 20.0, "clinicalSupportPercent": 30.0}, "assistantShares": {"primaryPercent": 70.0, "secondaryPercent": 30.0}, "doctorPoolPercent": 10.0, "assistantPoolPercent": 2.0, "fallbackMissingClinicalSupportToOperator": true, "fallbackMissingAssistantPrimaryToOperator": true, "fallbackMissingAssistantSecondaryToPrimary": true}	\N
cacc_88390782622fa7aa5c34523ac95166c2	org_nhavista	hcm-q1	tsvc_285f5212ea77c9a94455de689286c295	pevt_527e464166eec979dd67a390c8b17ec1	\N	\N	EARNED	2800000.00	70.00	196000.00	39200.00	235200.00	2026-12-31 03:56:55.468	2026-12-31 03:56:55.468	\N	\N	{"doctorShares": {"operatorPercent": 50.0, "consultantPercent": 20.0, "clinicalSupportPercent": 30.0}, "assistantShares": {"primaryPercent": 70.0, "secondaryPercent": 30.0}, "doctorPoolPercent": 10.0, "assistantPoolPercent": 2.0, "fallbackMissingClinicalSupportToOperator": true, "fallbackMissingAssistantPrimaryToOperator": true, "fallbackMissingAssistantSecondaryToPrimary": true}	\N
cacc_c79b46d2385d932798fec6df653d32be	org_nhavista	hcm-q1	tsvc_d5c89d364e66e47849c6f60ed37c8b4f	pevt_5d11a1b0d7cb2545c6766d7565bb0253	\N	\N	EARNED	2800000.00	70.00	196000.00	39200.00	235200.00	2026-12-31 03:56:55.495	2026-12-31 03:56:55.495	\N	\N	{"doctorShares": {"operatorPercent": 50.0, "consultantPercent": 20.0, "clinicalSupportPercent": 30.0}, "assistantShares": {"primaryPercent": 70.0, "secondaryPercent": 30.0}, "doctorPoolPercent": 10.0, "assistantPoolPercent": 2.0, "fallbackMissingClinicalSupportToOperator": true, "fallbackMissingAssistantPrimaryToOperator": true, "fallbackMissingAssistantSecondaryToPrimary": true}	\N
\.
COPY public."PayrollLine" (id, "payrollRunId", "staffProfileId", "employeeCode", "baseAmount", "commissionAmount", "bonusAmount", "deductionAmount", "netAmount", metrics, "createdAt", "updatedAt") FROM stdin;
\.
COPY public."CompensationAccrualLine" (id, "organizationId", "clinicId", "accrualId", "userId", "payrollLineId", pool, role, "sharePercent", amount, "resolvedFromFallback", "sourceRole", note, "createdAt", "updatedAt") FROM stdin;
caccl_fcd13370f4f87b43412dbabedf647863	org_nhavista	hcm-q1	cacc_17d546e03711ce21439461ad866e2c4d	user-dentist-vu-tien-dat	\N	DOCTOR	CONSULTANT	20.00	44000.00	f	\N	\N	2026-12-31 03:56:55.115	2026-12-31 03:56:55.115
caccl_9cb9371fcd3bdb7165dbe48aab187a9a	org_nhavista	hcm-q1	cacc_17d546e03711ce21439461ad866e2c4d	user-dentist-vu-tien-dat	\N	DOCTOR	OPERATOR	50.00	110000.00	f	\N	\N	2026-12-31 03:56:55.115	2026-12-31 03:56:55.115
caccl_735030eac030c100e0829db156eea8d8	org_nhavista	hcm-q1	cacc_17d546e03711ce21439461ad866e2c4d	user-dentist-vu-tien-dat	\N	DOCTOR	CLINICAL_SUPPORT	30.00	66000.00	t	OPERATOR	\N	2026-12-31 03:56:55.115	2026-12-31 03:56:55.115
caccl_f8ac4831358393185f03ffae6da38a42	org_nhavista	hcm-q1	cacc_17d546e03711ce21439461ad866e2c4d	user-dentist-vu-tien-dat	\N	ASSISTANT	ASSISTANT_PRIMARY	70.00	30800.00	t	OPERATOR	\N	2026-12-31 03:56:55.115	2026-12-31 03:56:55.115
caccl_7b0e3efbc48d09003edfae1665c37d69	org_nhavista	hcm-q1	cacc_17d546e03711ce21439461ad866e2c4d	user-dentist-vu-tien-dat	\N	ASSISTANT	ASSISTANT_SECONDARY	30.00	13200.00	t	OPERATOR	\N	2026-12-31 03:56:55.115	2026-12-31 03:56:55.115
caccl_3c5868e1632f89f42fb665c0c2908180	org_nhavista	hcm-q1	cacc_db8590ca3625a90f1adaedc90ff8ea31	user-dentist-vu-tien-dat	\N	DOCTOR	CONSULTANT	20.00	16800.00	f	\N	\N	2026-12-31 03:56:55.161	2026-12-31 03:56:55.161
caccl_321622f51e4b765912a5dbc05df32c14	org_nhavista	hcm-q1	cacc_db8590ca3625a90f1adaedc90ff8ea31	user-dentist-vu-tien-dat	\N	DOCTOR	OPERATOR	50.00	42000.00	f	\N	\N	2026-12-31 03:56:55.161	2026-12-31 03:56:55.161
caccl_62150c2e1fcbb2914b97d47cbbf8b88c	org_nhavista	hcm-q1	cacc_db8590ca3625a90f1adaedc90ff8ea31	user-dentist-vu-tien-dat	\N	DOCTOR	CLINICAL_SUPPORT	30.00	25200.00	t	OPERATOR	\N	2026-12-31 03:56:55.161	2026-12-31 03:56:55.161
caccl_8d9f48553bb300cbfd9d9839b34e499e	org_nhavista	hcm-q1	cacc_db8590ca3625a90f1adaedc90ff8ea31	user-dentist-vu-tien-dat	\N	ASSISTANT	ASSISTANT_PRIMARY	70.00	11760.00	t	OPERATOR	\N	2026-12-31 03:56:55.161	2026-12-31 03:56:55.161
caccl_493d5d03f0f553cf4d6555dbf87f8baa	org_nhavista	hcm-q1	cacc_db8590ca3625a90f1adaedc90ff8ea31	user-dentist-vu-tien-dat	\N	ASSISTANT	ASSISTANT_SECONDARY	30.00	5040.00	t	OPERATOR	\N	2026-12-31 03:56:55.161	2026-12-31 03:56:55.161
caccl_454418b8b393252fe28155c2b40b5e79	org_nhavista	hcm-q1	cacc_294892bb9ed2f13e8f8941a6287727e7	user-dentist-le-hoang-nam	\N	DOCTOR	CONSULTANT	20.00	160000.00	f	\N	\N	2026-12-31 03:56:55.197	2026-12-31 03:56:55.197
caccl_fdaa9d121a59f33eaeda53356a24206f	org_nhavista	hcm-q1	cacc_294892bb9ed2f13e8f8941a6287727e7	user-dentist-le-hoang-nam	\N	DOCTOR	OPERATOR	50.00	400000.00	f	\N	\N	2026-12-31 03:56:55.197	2026-12-31 03:56:55.197
caccl_0595e2b35ffc81434a2f18febaa3e886	org_nhavista	hcm-q1	cacc_294892bb9ed2f13e8f8941a6287727e7	user-dentist-le-hoang-nam	\N	DOCTOR	CLINICAL_SUPPORT	30.00	240000.00	t	OPERATOR	\N	2026-12-31 03:56:55.197	2026-12-31 03:56:55.197
caccl_1e9d72f9872af7091bccf224a1fbe639	org_nhavista	hcm-q1	cacc_294892bb9ed2f13e8f8941a6287727e7	user-dentist-le-hoang-nam	\N	ASSISTANT	ASSISTANT_PRIMARY	70.00	112000.00	t	OPERATOR	\N	2026-12-31 03:56:55.197	2026-12-31 03:56:55.197
caccl_c3c0c284a12858b5f3f5eb36e35ade78	org_nhavista	hcm-q1	cacc_294892bb9ed2f13e8f8941a6287727e7	user-dentist-le-hoang-nam	\N	ASSISTANT	ASSISTANT_SECONDARY	30.00	48000.00	t	OPERATOR	\N	2026-12-31 03:56:55.197	2026-12-31 03:56:55.197
caccl_d386b7f6075cac05064f0b970a4cf5cd	org_nhavista	hcm-q1	cacc_f6134bd0f634997aaadc6ca943be22e6	user-dentist-le-hoang-nam	\N	DOCTOR	CONSULTANT	20.00	160000.00	f	\N	\N	2026-12-31 03:56:55.222	2026-12-31 03:56:55.222
caccl_51d9253b43c877119710cbd8c5b7fb60	org_nhavista	hcm-q1	cacc_f6134bd0f634997aaadc6ca943be22e6	user-dentist-le-hoang-nam	\N	DOCTOR	OPERATOR	50.00	400000.00	f	\N	\N	2026-12-31 03:56:55.222	2026-12-31 03:56:55.222
caccl_850bcea320fd63d58df708fb1084d155	org_nhavista	hcm-q1	cacc_f6134bd0f634997aaadc6ca943be22e6	user-dentist-le-hoang-nam	\N	DOCTOR	CLINICAL_SUPPORT	30.00	240000.00	t	OPERATOR	\N	2026-12-31 03:56:55.222	2026-12-31 03:56:55.222
caccl_8735a4b6f8e7a1e85f960400959312bf	org_nhavista	hcm-q1	cacc_f6134bd0f634997aaadc6ca943be22e6	user-dentist-le-hoang-nam	\N	ASSISTANT	ASSISTANT_PRIMARY	70.00	112000.00	t	OPERATOR	\N	2026-12-31 03:56:55.222	2026-12-31 03:56:55.222
caccl_15f266bc477b4df9f647c18c2d013d26	org_nhavista	hcm-q1	cacc_f6134bd0f634997aaadc6ca943be22e6	user-dentist-le-hoang-nam	\N	ASSISTANT	ASSISTANT_SECONDARY	30.00	48000.00	t	OPERATOR	\N	2026-12-31 03:56:55.222	2026-12-31 03:56:55.222
caccl_54df7c98d3b998351d6afae886e65a58	org_nhavista	hcm-q1	cacc_2b84d6861199c04320480d7c69889aad	user-dentist-vu-tien-dat	\N	DOCTOR	CONSULTANT	20.00	22000.00	f	\N	\N	2026-12-31 03:56:55.262	2026-12-31 03:56:55.262
caccl_6ea96500318b9556440c5c96833c8acd	org_nhavista	hcm-q1	cacc_2b84d6861199c04320480d7c69889aad	user-dentist-vu-tien-dat	\N	DOCTOR	OPERATOR	50.00	55000.00	f	\N	\N	2026-12-31 03:56:55.262	2026-12-31 03:56:55.262
caccl_9da317e64f4618936dc76fcfa4e3e0d0	org_nhavista	hcm-q1	cacc_2b84d6861199c04320480d7c69889aad	user-dentist-vu-tien-dat	\N	DOCTOR	CLINICAL_SUPPORT	30.00	33000.00	t	OPERATOR	\N	2026-12-31 03:56:55.262	2026-12-31 03:56:55.262
caccl_13bfa5d2d634ad1174211528017850ac	org_nhavista	hcm-q1	cacc_2b84d6861199c04320480d7c69889aad	user-dentist-vu-tien-dat	\N	ASSISTANT	ASSISTANT_PRIMARY	70.00	15400.00	t	OPERATOR	\N	2026-12-31 03:56:55.262	2026-12-31 03:56:55.262
caccl_5830afa69415dc7b8c8b896b7558c361	org_nhavista	hcm-q1	cacc_2b84d6861199c04320480d7c69889aad	user-dentist-vu-tien-dat	\N	ASSISTANT	ASSISTANT_SECONDARY	30.00	6600.00	t	OPERATOR	\N	2026-12-31 03:56:55.262	2026-12-31 03:56:55.262
caccl_d601567b1bbf23b99e8417181f13528c	org_nhavista	hcm-q1	cacc_fc2a392f4b43ec635e37992bc9a0c912	user-dentist-le-hoang-nam	\N	DOCTOR	CONSULTANT	20.00	70000.00	f	\N	\N	2026-12-31 03:56:55.293	2026-12-31 03:56:55.293
caccl_ce8bef73f417699ef4ae3bdaf347b14a	org_nhavista	hcm-q1	cacc_fc2a392f4b43ec635e37992bc9a0c912	user-dentist-le-hoang-nam	\N	DOCTOR	OPERATOR	50.00	175000.00	f	\N	\N	2026-12-31 03:56:55.293	2026-12-31 03:56:55.293
caccl_f92e79bd6982f504459c44aece2ce234	org_nhavista	hcm-q1	cacc_fc2a392f4b43ec635e37992bc9a0c912	user-dentist-le-hoang-nam	\N	DOCTOR	CLINICAL_SUPPORT	30.00	105000.00	t	OPERATOR	\N	2026-12-31 03:56:55.293	2026-12-31 03:56:55.293
caccl_e664612c622278206c39d75d9f208972	org_nhavista	hcm-q1	cacc_fc2a392f4b43ec635e37992bc9a0c912	user-dentist-le-hoang-nam	\N	ASSISTANT	ASSISTANT_PRIMARY	70.00	49000.00	t	OPERATOR	\N	2026-12-31 03:56:55.293	2026-12-31 03:56:55.293
caccl_f89d8adc0274a00eb6ba5ea6f6bb9bca	org_nhavista	hcm-q1	cacc_fc2a392f4b43ec635e37992bc9a0c912	user-dentist-le-hoang-nam	\N	ASSISTANT	ASSISTANT_SECONDARY	30.00	21000.00	t	OPERATOR	\N	2026-12-31 03:56:55.293	2026-12-31 03:56:55.293
caccl_68c11154c06a9c2dc2e136fe5accd471	org_nhavista	hcm-q1	cacc_b3a5a2d36221eb74c296a3f6fa8c6f0f	user-dentist-le-hoang-nam	\N	DOCTOR	CONSULTANT	20.00	14000.00	f	\N	\N	2026-12-31 03:56:55.327	2026-12-31 03:56:55.327
caccl_13175f1b2226d39bf8ef733ea0201ccd	org_nhavista	hcm-q1	cacc_b3a5a2d36221eb74c296a3f6fa8c6f0f	user-dentist-le-hoang-nam	\N	DOCTOR	OPERATOR	50.00	35000.00	f	\N	\N	2026-12-31 03:56:55.327	2026-12-31 03:56:55.327
caccl_5b2bc407baf611c20afc34fcca19cc66	org_nhavista	hcm-q1	cacc_b3a5a2d36221eb74c296a3f6fa8c6f0f	user-dentist-le-hoang-nam	\N	DOCTOR	CLINICAL_SUPPORT	30.00	21000.00	t	OPERATOR	\N	2026-12-31 03:56:55.327	2026-12-31 03:56:55.327
caccl_c19f9af99360f50ae5b3abfba17b516e	org_nhavista	hcm-q1	cacc_b3a5a2d36221eb74c296a3f6fa8c6f0f	user-dentist-le-hoang-nam	\N	ASSISTANT	ASSISTANT_PRIMARY	70.00	9800.00	t	OPERATOR	\N	2026-12-31 03:56:55.327	2026-12-31 03:56:55.327
caccl_224bb3f7b4100420bc0fe9c55893c408	org_nhavista	hcm-q1	cacc_b3a5a2d36221eb74c296a3f6fa8c6f0f	user-dentist-le-hoang-nam	\N	ASSISTANT	ASSISTANT_SECONDARY	30.00	4200.00	t	OPERATOR	\N	2026-12-31 03:56:55.327	2026-12-31 03:56:55.327
caccl_98aa8c0c5405ff56e3b87df3a19d145d	org_nhavista	hcm-q1	cacc_c07b32f20ce949c82dbbe76e6adfa6d1	user-hygienist-do-ha-my	\N	DOCTOR	CONSULTANT	20.00	17000.00	f	\N	\N	2026-12-31 03:56:55.375	2026-12-31 03:56:55.375
caccl_d6c92ddfccb040e9d48f9b45d6d3c3f5	org_nhavista	hcm-q1	cacc_c07b32f20ce949c82dbbe76e6adfa6d1	user-hygienist-do-ha-my	\N	DOCTOR	OPERATOR	50.00	42500.00	f	\N	\N	2026-12-31 03:56:55.375	2026-12-31 03:56:55.375
caccl_623c03788d19550de6476a73e963da8a	org_nhavista	hcm-q1	cacc_c07b32f20ce949c82dbbe76e6adfa6d1	user-hygienist-do-ha-my	\N	DOCTOR	CLINICAL_SUPPORT	30.00	25500.00	t	OPERATOR	\N	2026-12-31 03:56:55.375	2026-12-31 03:56:55.375
caccl_163b19333b9984f7d9b33b19436fcbc6	org_nhavista	hcm-q1	cacc_c07b32f20ce949c82dbbe76e6adfa6d1	user-hygienist-do-ha-my	\N	ASSISTANT	ASSISTANT_PRIMARY	70.00	11900.00	t	OPERATOR	\N	2026-12-31 03:56:55.375	2026-12-31 03:56:55.375
caccl_5e7b29b344363abd1d856c795f2ca978	org_nhavista	hcm-q1	cacc_c07b32f20ce949c82dbbe76e6adfa6d1	user-hygienist-do-ha-my	\N	ASSISTANT	ASSISTANT_SECONDARY	30.00	5100.00	t	OPERATOR	\N	2026-12-31 03:56:55.375	2026-12-31 03:56:55.375
caccl_08303e0c887e360633216c7fe051034d	org_nhavista	hcm-q1	cacc_d721baf30607c21765f4509d0b741ff8	user-dentist-le-hoang-nam	\N	DOCTOR	CONSULTANT	20.00	33600.00	f	\N	\N	2026-12-31 03:56:55.4	2026-12-31 03:56:55.4
caccl_3936c67cf96a22db7f3406583072d29d	org_nhavista	hcm-q1	cacc_d721baf30607c21765f4509d0b741ff8	user-dentist-le-hoang-nam	\N	DOCTOR	OPERATOR	50.00	84000.00	f	\N	\N	2026-12-31 03:56:55.4	2026-12-31 03:56:55.4
caccl_7f687bb91236e0fec83f3c2addca4ab3	org_nhavista	hcm-q1	cacc_d721baf30607c21765f4509d0b741ff8	user-dentist-le-hoang-nam	\N	DOCTOR	CLINICAL_SUPPORT	30.00	50400.00	t	OPERATOR	\N	2026-12-31 03:56:55.4	2026-12-31 03:56:55.4
caccl_4e87f81c4635fab4f278ea71c70ce83e	org_nhavista	hcm-q1	cacc_d721baf30607c21765f4509d0b741ff8	user-dentist-le-hoang-nam	\N	ASSISTANT	ASSISTANT_PRIMARY	70.00	23520.00	t	OPERATOR	\N	2026-12-31 03:56:55.4	2026-12-31 03:56:55.4
caccl_32e749fabf519e2784e34e7d4f74f2ad	org_nhavista	hcm-q1	cacc_d721baf30607c21765f4509d0b741ff8	user-dentist-le-hoang-nam	\N	ASSISTANT	ASSISTANT_SECONDARY	30.00	10080.00	t	OPERATOR	\N	2026-12-31 03:56:55.4	2026-12-31 03:56:55.4
caccl_dce33004cd3e5c462adf13b5a1f1ffc7	org_nhavista	hcm-q1	cacc_1b12d5cbad990cb9d99c68f8ade3895e	user-dentist-tran-thao-linh	\N	DOCTOR	CONSULTANT	20.00	3600.00	f	\N	\N	2026-12-31 03:56:55.431	2026-12-31 03:56:55.431
caccl_ae6e777d10ead243f9fe342e732ccae4	org_nhavista	hcm-q1	cacc_1b12d5cbad990cb9d99c68f8ade3895e	user-dentist-tran-thao-linh	\N	DOCTOR	OPERATOR	50.00	9000.00	f	\N	\N	2026-12-31 03:56:55.431	2026-12-31 03:56:55.431
caccl_e088a04dd57ac4ca4655f488b3bdd2a7	org_nhavista	hcm-q1	cacc_1b12d5cbad990cb9d99c68f8ade3895e	user-dentist-tran-thao-linh	\N	DOCTOR	CLINICAL_SUPPORT	30.00	5400.00	t	OPERATOR	\N	2026-12-31 03:56:55.431	2026-12-31 03:56:55.431
caccl_dc66b94acf7b7e6079723c29c63c9275	org_nhavista	hcm-q1	cacc_1b12d5cbad990cb9d99c68f8ade3895e	user-dentist-tran-thao-linh	\N	ASSISTANT	ASSISTANT_PRIMARY	70.00	2520.00	t	OPERATOR	\N	2026-12-31 03:56:55.431	2026-12-31 03:56:55.431
caccl_4f38b7eac036017009fb6bb4adafaf73	org_nhavista	hcm-q1	cacc_1b12d5cbad990cb9d99c68f8ade3895e	user-dentist-tran-thao-linh	\N	ASSISTANT	ASSISTANT_SECONDARY	30.00	1080.00	t	OPERATOR	\N	2026-12-31 03:56:55.431	2026-12-31 03:56:55.431
caccl_dc0e0bbe1cad2d2795f1557bad7953bc	org_nhavista	hcm-q1	cacc_88390782622fa7aa5c34523ac95166c2	user-dentist-vu-tien-dat	\N	DOCTOR	CONSULTANT	20.00	39200.00	f	\N	\N	2026-12-31 03:56:55.468	2026-12-31 03:56:55.468
caccl_5cb8b1bb5eed700803d9cd22ec0ecb7f	org_nhavista	hcm-q1	cacc_88390782622fa7aa5c34523ac95166c2	user-dentist-vu-tien-dat	\N	DOCTOR	OPERATOR	50.00	98000.00	f	\N	\N	2026-12-31 03:56:55.468	2026-12-31 03:56:55.468
caccl_00b9c31f264aca3d027bab98c487ab20	org_nhavista	hcm-q1	cacc_88390782622fa7aa5c34523ac95166c2	user-dentist-vu-tien-dat	\N	DOCTOR	CLINICAL_SUPPORT	30.00	58800.00	t	OPERATOR	\N	2026-12-31 03:56:55.468	2026-12-31 03:56:55.468
caccl_a06863a5cfe3398c20d7f4ba81c8106d	org_nhavista	hcm-q1	cacc_88390782622fa7aa5c34523ac95166c2	user-dentist-vu-tien-dat	\N	ASSISTANT	ASSISTANT_PRIMARY	70.00	27440.00	t	OPERATOR	\N	2026-12-31 03:56:55.468	2026-12-31 03:56:55.468
caccl_9d952675b5aab00cec23f33d7dfd3985	org_nhavista	hcm-q1	cacc_88390782622fa7aa5c34523ac95166c2	user-dentist-vu-tien-dat	\N	ASSISTANT	ASSISTANT_SECONDARY	30.00	11760.00	t	OPERATOR	\N	2026-12-31 03:56:55.468	2026-12-31 03:56:55.468
caccl_9fbd73018629d050b5f1a725cb4d256c	org_nhavista	hcm-q1	cacc_c79b46d2385d932798fec6df653d32be	user-dentist-vu-tien-dat	\N	DOCTOR	CONSULTANT	20.00	39200.00	f	\N	\N	2026-12-31 03:56:55.495	2026-12-31 03:56:55.495
caccl_6e10940f16987239194a1157ae8a7a5a	org_nhavista	hcm-q1	cacc_c79b46d2385d932798fec6df653d32be	user-dentist-vu-tien-dat	\N	DOCTOR	OPERATOR	50.00	98000.00	f	\N	\N	2026-12-31 03:56:55.495	2026-12-31 03:56:55.495
caccl_5725541000bf4437f8db312104afef7f	org_nhavista	hcm-q1	cacc_c79b46d2385d932798fec6df653d32be	user-dentist-vu-tien-dat	\N	DOCTOR	CLINICAL_SUPPORT	30.00	58800.00	t	OPERATOR	\N	2026-12-31 03:56:55.495	2026-12-31 03:56:55.495
caccl_745220ab0819c889a8774bba3c653176	org_nhavista	hcm-q1	cacc_c79b46d2385d932798fec6df653d32be	user-dentist-vu-tien-dat	\N	ASSISTANT	ASSISTANT_PRIMARY	70.00	27440.00	t	OPERATOR	\N	2026-12-31 03:56:55.495	2026-12-31 03:56:55.495
caccl_9334135f137da06bfec3f295c0555646	org_nhavista	hcm-q1	cacc_c79b46d2385d932798fec6df653d32be	user-dentist-vu-tien-dat	\N	ASSISTANT	ASSISTANT_SECONDARY	30.00	11760.00	t	OPERATOR	\N	2026-12-31 03:56:55.495	2026-12-31 03:56:55.495
\.
COPY public."CrmCampaign" (id, "organizationId", "clinicId", code, name, channel, audience, status, "scheduledAt", "startedAt", "endedAt", "budgetAmount", metrics, "createdAt", "updatedAt") FROM stdin;
\.
COPY public."CrmActivity" (id, "organizationId", "clinicId", "patientId", "leadId", "campaignId", "actorId", type, channel, subject, body, "dueAt", "completedAt", metadata, "createdAt", "updatedAt") FROM stdin;
\.
COPY public."DocumentSequence" (id, "organizationId", "clinicId", "scopeKey", type, year, "currentValue", "createdAt", "updatedAt") FROM stdin;
seq_74026abfa44c94481d634bf3715025ff	org_nhavista	\N	organization	RCT	2026	1013	2026-12-31 03:56:55.128	2026-12-31 03:56:55.504
\.
COPY public."EquipmentAsset" (id, "organizationId", "clinicId", code, name, category, "serialNo", "purchasedAt", cost, "warrantyEndsAt", status, "createdAt", "updatedAt") FROM stdin;
cmy3fdgqo008qls7deevr8jn1	org_nhavista	hcm-q1	EQ-CHAIR-01	Ghế nha khoa 1	Ghế điều trị	CHAIR-2024-001	2025-10-31 20:10:30.527	180000000.00	2028-05-28 20:10:30.527	ACTIVE	2026-12-25 20:10:30.528	2026-12-25 20:10:30.528
cmy3fdgqt008rls7da56divxe	org_nhavista	hcm-q1	EQ-CHAIR-02	Ghế nha khoa 2	Ghế điều trị	CHAIR-2024-002	2025-10-31 20:10:30.532	180000000.00	2028-05-28 20:10:30.532	ACTIVE	2026-12-25 20:10:30.533	2026-12-25 20:10:30.533
cmy3fdgqv008sls7dsozgxydl	org_nhavista	hcm-q1	EQ-AUTOCLAVE	Nồi hấp tiệt trùng 23L	Vô trùng	AUTO-23L-045	2025-10-31 20:10:30.534	125000000.00	2028-05-28 20:10:30.534	ACTIVE	2026-12-25 20:10:30.535	2026-12-25 20:10:30.535
cmy3fdgqx008tls7dntsxm6i5	org_nhavista	hcm-q1	EQ-COMPRESSOR	Máy nén khí không dầu	Hạ tầng khí	CMP-2023-018	2025-10-31 20:10:30.537	85000000.00	2028-05-28 20:10:30.537	ACTIVE	2026-12-25 20:10:30.537	2026-12-25 20:10:30.537
cmy3fdgr0008uls7d6z78lpwo	org_nhavista	hcm-q1	EQ-SUCTION	Máy hút trung tâm	Hạ tầng hút	SUC-2023-011	2025-10-31 20:10:30.539	92000000.00	2028-05-28 20:10:30.539	ACTIVE	2026-12-25 20:10:30.54	2026-12-25 20:10:30.54
cmy3fdgr2008vls7d2cut854z	org_nhavista	hcm-q1	EQ-XRAY	Máy X-quang quanh chóp	Chẩn đoán hình ảnh	XR-PA-009	2025-10-31 20:10:30.541	98000000.00	2028-05-28 20:10:30.541	ACTIVE	2026-12-25 20:10:30.542	2026-12-25 20:10:30.542
cmy3fdgr5008wls7d2xykyvng	org_nhavista	hcm-q1	EQ-CBCT	Máy CBCT	Chẩn đoán hình ảnh	CBCT-2024-002	2025-10-31 20:10:30.543	1450000000.00	2028-05-28 20:10:30.543	ACTIVE	2026-12-25 20:10:30.545	2026-12-25 20:10:30.545
cmy3fdgr7008xls7dutlgr9es	org_nhavista	hcm-q1	EQ-SCANNER	Máy scan trong miệng	Kỹ thuật số	IOS-2024-015	2025-10-31 20:10:30.546	520000000.00	2028-05-28 20:10:30.546	ACTIVE	2026-12-25 20:10:30.547	2026-12-25 20:10:30.547
cmy3fdgrk008yls7dnk5krstp	org_nhavista	hcm-q1	EQ-ENDO-MOTOR	Máy motor nội nha	Nội nha	ENDO-2024-006	2025-10-31 20:10:30.553	32000000.00	2028-05-28 20:10:30.553	ACTIVE	2026-12-25 20:10:30.56	2026-12-25 20:10:30.56
cmy3fdgrm008zls7djb6qdcex	org_nhavista	hcm-q1	EQ-APEX	Máy định vị chóp	Nội nha	APEX-2024-004	2025-10-31 20:10:30.561	24000000.00	2028-05-28 20:10:30.561	ACTIVE	2026-12-25 20:10:30.562	2026-12-25 20:10:30.562
\.
COPY public."FormTemplate" (id, "organizationId", "clinicId", "createdById", type, code, name, version, schema, body, "requiresSignature", active, "createdAt", "updatedAt") FROM stdin;
cmy3fdgq4008cls7d8e71psqd	org_nhavista	\N	user-owner	CONSENT	CONSENT-TX	Đồng ý điều trị tổng quát	1.0	{"fields": [{"id": "patientNote", "type": "textarea", "label": "Ghi chú của bệnh nhân", "required": false}, {"id": "staffReview", "type": "checkbox", "label": "Nhân sự đã kiểm tra", "required": false}]}	1. Tôi xác nhận đã được giải thích về tình trạng răng miệng, chẩn đoán, mục tiêu điều trị, phương án thay thế, lợi ích, rủi ro có thể gặp, chi phí dự kiến và lịch tái khám.\n\n2. Tôi hiểu kết quả điều trị phụ thuộc tình trạng mô/răng/xương, tuân thủ chăm sóc tại nhà và việc tái khám đúng hẹn.\n\n3. Tôi đồng ý cho phòng khám thực hiện các bước điều trị đã được thống nhất trong kế hoạch.	t	t	2026-12-25 20:10:30.508	2026-12-25 20:10:30.508
cmy3fdgq6008dls7ddserz67b	org_nhavista	\N	user-owner	MEDICAL_HISTORY	MED-HX	Khai báo tiền sử y khoa	1.0	{"fields": [{"id": "allergies", "type": "textarea", "label": "Dị ứng", "required": false}, {"id": "medications", "type": "textarea", "label": "Thuốc đang dùng", "required": false}, {"id": "conditions", "type": "textarea", "label": "Bệnh toàn thân", "required": false}, {"id": "patientNote", "type": "textarea", "label": "Ghi chú của bệnh nhân", "required": false}, {"id": "staffReview", "type": "checkbox", "label": "Nhân sự đã kiểm tra", "required": false}]}	1. Bệnh nhân khai báo dị ứng thuốc/thức ăn/vật liệu nha khoa, bệnh toàn thân, thuốc đang dùng, tiền sử phẫu thuật, tình trạng thai kỳ và các yếu tố nguy cơ liên quan điều trị nha khoa.\n\n2. Bệnh nhân cam kết cập nhật ngay nếu có thay đổi về sức khỏe hoặc thuốc đang sử dụng.	t	t	2026-12-25 20:10:30.51	2026-12-25 20:10:30.51
cmy3fdgq7008els7daery6c2o	org_nhavista	\N	user-owner	FINANCIAL_POLICY	FIN-POL	Xác nhận chính sách tài chính	1.0	{"fields": [{"id": "patientNote", "type": "textarea", "label": "Ghi chú của bệnh nhân", "required": false}, {"id": "staffReview", "type": "checkbox", "label": "Nhân sự đã kiểm tra", "required": false}]}	1. Bệnh nhân xác nhận đã hiểu báo giá, khoản cọc, lịch thanh toán, phần đã thu, phần còn lại, chính sách hoàn/hủy và quy định xuất hóa đơn.\n\n2. Các phát sinh ngoài kế hoạch ban đầu cần được xác nhận trước khi thực hiện.	t	t	2026-12-25 20:10:30.511	2026-12-25 20:10:30.511
cmy3fdgq8008fls7dcj7ronhd	org_nhavista	\N	user-owner	CONSENT	CONSENT-SURGERY	Đồng ý phẫu thuật nha khoa	1.0	{"fields": [{"id": "patientNote", "type": "textarea", "label": "Ghi chú của bệnh nhân", "required": false}, {"id": "staffReview", "type": "checkbox", "label": "Nhân sự đã kiểm tra", "required": false}]}	1. Tôi đã được giải thích về chỉ định phẫu thuật, gây tê, chảy máu, sưng đau, nhiễm trùng, khô ổ răng, tê bì, tổn thương mô lân cận và các biến chứng hiếm gặp.\n\n2. Tôi đồng ý tuân thủ hướng dẫn dùng thuốc, chườm lạnh, ăn uống, vệ sinh và tái khám sau phẫu thuật.	t	t	2026-12-25 20:10:30.512	2026-12-25 20:10:30.512
cmy3fdgq9008gls7dc4e3mbuv	org_nhavista	\N	user-owner	CONSENT	CONSENT-IMPLANT	Đồng ý cấy ghép implant	1.0	{"fields": [{"id": "patientNote", "type": "textarea", "label": "Ghi chú của bệnh nhân", "required": false}, {"id": "staffReview", "type": "checkbox", "label": "Nhân sự đã kiểm tra", "required": false}]}	1. Tôi đã được giải thích về kế hoạch implant, phim/chẩn đoán hình ảnh, ghép xương/nâng xoang nếu cần, thời gian tích hợp xương, phục hình sau implant và khả năng thất bại implant.\n\n2. Tôi hiểu hút thuốc, bệnh toàn thân, vệ sinh răng miệng và tái khám ảnh hưởng trực tiếp đến tiên lượng implant.	t	t	2026-12-25 20:10:30.513	2026-12-25 20:10:30.513
cmy3fdgqa008hls7defl9acd9	org_nhavista	\N	user-owner	CONSENT	CONSENT-ENDO	Đồng ý điều trị tủy	1.0	{"fields": [{"id": "patientNote", "type": "textarea", "label": "Ghi chú của bệnh nhân", "required": false}, {"id": "staffReview", "type": "checkbox", "label": "Nhân sự đã kiểm tra", "required": false}]}	1. Tôi đã được giải thích về mục tiêu bảo tồn răng, số lần hẹn, nguy cơ đau sau điều trị, gãy dụng cụ, thủng chân răng, tái nhiễm và nhu cầu phục hồi thân răng sau điều trị tủy.	t	t	2026-12-25 20:10:30.514	2026-12-25 20:10:30.514
cmy3fdgqc008ils7dqdr0k53m	org_nhavista	\N	user-owner	CONSENT	CONSENT-ORTHO	Đồng ý chỉnh nha	1.0	{"fields": [{"id": "patientNote", "type": "textarea", "label": "Ghi chú của bệnh nhân", "required": false}, {"id": "staffReview", "type": "checkbox", "label": "Nhân sự đã kiểm tra", "required": false}]}	1. Tôi đã được giải thích về mục tiêu chỉnh nha, thời gian dự kiến, nhổ răng/mini vít nếu cần, nguy cơ tiêu chân răng, sâu răng, viêm nướu, tái phát và yêu cầu đeo hàm duy trì.	t	t	2026-12-25 20:10:30.516	2026-12-25 20:10:30.516
cmy3fdgqd008jls7dgh3dmw03	org_nhavista	\N	user-owner	CONSENT	CONSENT-WHITEN	Đồng ý tẩy trắng răng	1.0	{"fields": [{"id": "patientNote", "type": "textarea", "label": "Ghi chú của bệnh nhân", "required": false}, {"id": "staffReview", "type": "checkbox", "label": "Nhân sự đã kiểm tra", "required": false}]}	1. Tôi đã được giải thích về ê buốt, kích ứng nướu, giới hạn màu răng có thể đạt được và việc miếng trám/mão/veneer không đổi màu theo răng thật.	t	t	2026-12-25 20:10:30.517	2026-12-25 20:10:30.517
cmy3fdgqe008kls7dn3b1pk36	org_nhavista	\N	user-owner	POST_OP	POST-EXTRACTION	Dặn dò sau nhổ răng/phẫu thuật	1.0	{"fields": [{"id": "patientNote", "type": "textarea", "label": "Ghi chú của bệnh nhân", "required": false}, {"id": "staffReview", "type": "checkbox", "label": "Nhân sự đã kiểm tra", "required": false}]}	1. Cắn gạc 30-45 phút. Không súc miệng mạnh, không khạc nhổ, không dùng ống hút trong 24 giờ đầu.\n\n2. Ăn mềm, tránh đồ nóng/cay/rượu bia. Uống thuốc đúng toa. Liên hệ phòng khám nếu chảy máu kéo dài, sốt, đau tăng hoặc sưng bất thường.	f	t	2026-12-25 20:10:30.518	2026-12-25 20:10:30.518
cmy3fdgqf008lls7d7qy1mrq3	org_nhavista	\N	user-owner	POST_OP	POST-ENDO	Dặn dò sau điều trị tủy	1.0	{"fields": [{"id": "patientNote", "type": "textarea", "label": "Ghi chú của bệnh nhân", "required": false}, {"id": "staffReview", "type": "checkbox", "label": "Nhân sự đã kiểm tra", "required": false}]}	1. Có thể ê khi nhai trong vài ngày đầu. Tránh nhai mạnh bên răng đang điều trị cho đến khi phục hồi thân răng hoàn chỉnh.\n\n2. Tái khám đúng hẹn để hoàn tất trám bít/phục hồi và kiểm tra phim.	f	t	2026-12-25 20:10:30.519	2026-12-25 20:10:30.519
cmy3fdgqg008mls7dfq1g1xvy	org_nhavista	\N	user-owner	POST_OP	POST-IMPLANT	Dặn dò sau cấy implant	1.0	{"fields": [{"id": "patientNote", "type": "textarea", "label": "Ghi chú của bệnh nhân", "required": false}, {"id": "staffReview", "type": "checkbox", "label": "Nhân sự đã kiểm tra", "required": false}]}	1. Chườm lạnh trong 24 giờ đầu, uống thuốc đúng toa, giữ vùng phẫu thuật sạch, không hút thuốc, không vận động mạnh.\n\n2. Không tự ý chạm vào vùng implant. Tái khám theo lịch để cắt chỉ và kiểm tra lành thương.	f	t	2026-12-25 20:10:30.52	2026-12-25 20:10:30.52
cmy3fdgqi008nls7diywwmrse	org_nhavista	\N	user-owner	INTAKE	INTAKE-NEW	Phiếu tiếp nhận bệnh nhân mới	1.0	{"fields": [{"id": "chiefComplaint", "type": "textarea", "label": "Lý do đến khám", "required": true}, {"id": "leadSource", "type": "text", "label": "Nguồn khách", "required": true}, {"id": "expectation", "type": "textarea", "label": "Mong muốn điều trị", "required": false}, {"id": "patientNote", "type": "textarea", "label": "Ghi chú của bệnh nhân", "required": false}, {"id": "staffReview", "type": "checkbox", "label": "Nhân sự đã kiểm tra", "required": false}]}	1. Ghi nhận thông tin hành chính, lý do đến khám, nguồn khách, mong muốn điều trị, tiền sử nha khoa và kênh liên hệ ưu tiên.	f	t	2026-12-25 20:10:30.522	2026-12-25 20:10:30.522
cmy3fdgqk008ols7dm1sxjp5v	org_nhavista	\N	user-owner	CUSTOM	PRIVACY-DATA	Đồng ý xử lý dữ liệu và hình ảnh	1.0	{"fields": [{"id": "patientNote", "type": "textarea", "label": "Ghi chú của bệnh nhân", "required": false}, {"id": "staffReview", "type": "checkbox", "label": "Nhân sự đã kiểm tra", "required": false}]}	1. Bệnh nhân đồng ý để phòng khám lưu trữ hồ sơ điều trị, hình ảnh lâm sàng, phim chụp và tài liệu liên quan phục vụ điều trị, chăm sóc sau điều trị và nghĩa vụ lưu trữ hồ sơ.	t	t	2026-12-25 20:10:30.524	2026-12-25 20:10:30.524
cmy3fdgqm008pls7dt00xej8t	org_nhavista	\N	user-owner	CUSTOM	LAB-RX	Phiếu gửi labo	1.0	{"fields": [{"id": "patientNote", "type": "textarea", "label": "Ghi chú của bệnh nhân", "required": false}, {"id": "staffReview", "type": "checkbox", "label": "Nhân sự đã kiểm tra", "required": false}]}	1. Thông tin phục hình: răng/vùng, loại vật liệu, màu răng, hình dạng, khớp cắn, ngày hẹn thử, ngày giao, ghi chú labo và người phụ trách.	f	t	2026-12-25 20:10:30.526	2026-12-25 20:10:30.526
\.
COPY public."GlobalDocumentSequence" (type, year, "currentValue") FROM stdin;
\.
COPY public."IntegrationConnection" (id, "organizationId", "clinicId", provider, status, capabilities, "secretRef", metadata, "lastVerifiedAt", "createdAt", "updatedAt") FROM stdin;
\.
COPY public."IntegrationCredential" ("connectionId", "organizationId", ciphertext, "createdAt", "updatedAt") FROM stdin;
\.
COPY public."InventoryItemGroup" (id, "organizationId", code, name, "sortOrder", active, "createdAt", "updatedAt") FROM stdin;
\.
COPY public."InventorySupplier" (id, "organizationId", code, name, "taxCode", phone, email, address, active, "createdAt", "updatedAt") FROM stdin;
cmy3fdg3i000cls7d4pji3ewj	org_nhavista	NCC-HUFRIEDY	Hu-Friedy / Crosstex	\N	028 7300 1001	orders@hufriedy.example	Dụng cụ phẫu thuật, vô trùng, kiểm soát nhiễm khuẩn	t	2026-12-25 20:10:29.694	2026-12-25 20:10:29.694
cmy3fdg3o000dls7d3jw6ma4f	org_nhavista	NCC-3M	3M Oral Care	\N	028 3824 5252	oralcare@3m.example	Vật liệu phục hồi, lấy dấu, cement	t	2026-12-25 20:10:29.7	2026-12-25 20:10:29.7
cmy3fdg3p000els7d7kr65n1q	org_nhavista	NCC-DENTSPLY	Dentsply Sirona	\N	028 7100 1122	sales@dentsply.example	Nội nha, phục hình, thiết bị	t	2026-12-25 20:10:29.701	2026-12-25 20:10:29.701
cmy3fdg3q000fls7d8qn11ko0	org_nhavista	NCC-GC	GC Asia Dental	\N	028 7100 2200	orders@gc.example	GIC, composite, vật liệu dự phòng	t	2026-12-25 20:10:29.702	2026-12-25 20:10:29.702
cmy3fdg3q000gls7db8b3fisd	org_nhavista	NCC-STRAUMANN	Straumann Group	\N	028 7300 8899	implant@straumann.example	Implant và phục hình implant	t	2026-12-25 20:10:29.702	2026-12-25 20:10:29.702
cmy3fdg3r000hls7du6tgg2ui	org_nhavista	NCC-ORTHO	Ortho Supply Vietnam	\N	024 7300 6688	orders@ortho-supply.example	Vật tư chỉnh nha	t	2026-12-25 20:10:29.703	2026-12-25 20:10:29.703
cmy3fdg3w000ils7dk2axsdet	org_nhavista	NCC-EQUIP	Thiết bị Nha Khoa Á Châu	\N	028 7109 8899	service@achau-dental.example	Thiết bị, bảo trì, phụ tùng	t	2026-12-25 20:10:29.708	2026-12-25 20:10:29.708
cmy3fdg3x000jls7d5wwoec6l	org_nhavista	NCC-GENERAL	Dental Supply Việt Nam	\N	024 7300 6688	orders@dental-supply.example	Vật tư tiêu hao tổng hợp	t	2026-12-25 20:10:29.709	2026-12-25 20:10:29.709
\.
COPY public."InventoryItem" (id, "organizationId", "clinicId", "supplierId", code, sku, name, category, unit, "minimumStock", "onHandQuantity", "averageUnitCost", "lotTracked", active, "createdAt", "updatedAt", "groupId") FROM stdin;
cmy3fdg4c000lls7d1fppi28c	org_nhavista	\N	cmy3fdg3x000jls7d5wwoec6l	GANG-NITRILE-M	GANG-NITRILE-M	Găng tay nitrile size M	Kiểm soát nhiễm khuẩn	hộp	12.00	60.00	95000.00	f	t	2026-12-25 20:10:29.724	2026-12-25 20:10:29.724	\N
cmy3fdg4e000mls7dh6bmhvvn	org_nhavista	\N	cmy3fdg3x000jls7d5wwoec6l	GANG-NITRILE-L	GANG-NITRILE-L	Găng tay nitrile size L	Kiểm soát nhiễm khuẩn	hộp	6.00	24.00	98000.00	f	t	2026-12-25 20:10:29.726	2026-12-25 20:10:29.726	\N
cmy3fdg4w000nls7dvutkkjkw	org_nhavista	\N	cmy3fdg3x000jls7d5wwoec6l	MASK-3L	MASK-3L	Khẩu trang y tế 3 lớp	Kiểm soát nhiễm khuẩn	hộp	15.00	60.00	42000.00	f	t	2026-12-25 20:10:29.744	2026-12-25 20:10:29.744	\N
cmy3fdg4y000ols7dr9v6wzs1	org_nhavista	\N	cmy3fdg3x000jls7d5wwoec6l	FACE-SHIELD	FACE-SHIELD	Kính/face shield bảo hộ	Kiểm soát nhiễm khuẩn	cái	8.00	20.00	45000.00	f	t	2026-12-25 20:10:29.746	2026-12-25 20:10:29.746	\N
cmy3fdg5h000qls7doludf683	org_nhavista	\N	cmy3fdg3i000cls7d4pji3ewj	SUCTION-TIP	SUCTION-TIP	Đầu hút phẫu thuật vô trùng	Vật tư tiêu hao ghế	túi	8.00	20.00	145000.00	f	t	2026-12-25 20:10:29.765	2026-12-25 20:10:29.765	\N
cmy3fdg5t000rls7dv6jqudhy	org_nhavista	\N	cmy3fdg3x000jls7d5wwoec6l	SALIVA-EJECTOR	SALIVA-EJECTOR	Ống hút nước bọt	Vật tư tiêu hao ghế	túi	15.00	45.00	38000.00	f	t	2026-12-25 20:10:29.777	2026-12-25 20:10:29.777	\N
cmy3fdg61000sls7d1h73795i	org_nhavista	\N	cmy3fdg3x000jls7d5wwoec6l	COTTON-ROLL	COTTON-ROLL	Bông cuộn nha khoa	Vật tư tiêu hao ghế	gói	12.00	35.00	52000.00	f	t	2026-12-25 20:10:29.785	2026-12-25 20:10:29.785	\N
cmy3fdg63000tls7dvsxymiuu	org_nhavista	\N	cmy3fdg3i000cls7d4pji3ewj	GAUZE-STERILE	GAUZE-STERILE	Gạc vô trùng 5x5	Vật tư vô trùng	hộp	12.00	28.00	62000.00	t	t	2026-12-25 20:10:29.787	2026-12-25 20:10:29.787	\N
cmy3fdg6x000xls7d99igjuag	org_nhavista	\N	cmy3fdg3i000cls7d4pji3ewj	POUCH-STERILE-M	POUCH-STERILE-M	Túi ép vô trùng size M	Vô trùng dụng cụ	cuộn	4.00	10.00	185000.00	f	t	2026-12-25 20:10:29.817	2026-12-25 20:10:29.817	\N
cmy3fdg75000yls7d2f5ddf0d	org_nhavista	\N	cmy3fdg3i000cls7d4pji3ewj	POUCH-STERILE-L	POUCH-STERILE-L	Túi ép vô trùng size L	Vô trùng dụng cụ	cuộn	3.00	7.00	240000.00	f	t	2026-12-25 20:10:29.825	2026-12-25 20:10:29.825	\N
cmy3fdg7h000zls7dhcbfowd7	org_nhavista	\N	cmy3fdg3i000cls7d4pji3ewj	AUTOCLAVE-IND	AUTOCLAVE-IND	Chỉ thị hấp tiệt trùng	Vô trùng dụng cụ	hộp	4.00	10.00	280000.00	t	t	2026-12-25 20:10:29.837	2026-12-25 20:10:29.837	\N
cmy3fdg890012ls7dmolp4w7y	org_nhavista	\N	cmy3fdg3i000cls7d4pji3ewj	DISINF-SURFACE	DISINF-SURFACE	Dung dịch khử khuẩn bề mặt	Vô trùng dụng cụ	chai	10.00	24.00	120000.00	t	t	2026-12-25 20:10:29.865	2026-12-25 20:10:29.865	\N
cmy3fdg980015ls7dui7vzdky	org_nhavista	\N	cmy3fdg3w000ils7dk2axsdet	HANDPIECE-OIL	HANDPIECE-OIL	Dầu tra tay khoan	Bảo trì thiết bị	chai	3.00	8.00	260000.00	f	t	2026-12-25 20:10:29.9	2026-12-25 20:10:29.9	\N
cmy3fdg9x0019ls7d81dfm4lo	org_nhavista	\N	cmy3fdg3x000jls7d5wwoec6l	ANES-MEPI	ANES-MEPI	Mepivacaine 3%	Thuốc và vật tư gây tê	ống	30.00	80.00	12000.00	t	t	2026-12-25 20:10:29.925	2026-12-25 20:10:29.925	\N
cmy3fdgah001cls7d1qbbbdfd	org_nhavista	\N	cmy3fdg3x000jls7d5wwoec6l	NEEDLE-27G	NEEDLE-27G	Kim gây tê nha khoa 27G	Thuốc và vật tư gây tê	hộp	5.00	14.00	155000.00	t	t	2026-12-25 20:10:29.945	2026-12-25 20:10:29.945	\N
cmy3fdgav001fls7dyfqjz8tj	org_nhavista	\N	cmy3fdg3x000jls7d5wwoec6l	NEEDLE-30G	NEEDLE-30G	Kim gây tê nha khoa 30G	Thuốc và vật tư gây tê	hộp	5.00	12.00	158000.00	t	t	2026-12-25 20:10:29.959	2026-12-25 20:10:29.959	\N
cmy3fdgb4001ils7dy7g7kysv	org_nhavista	\N	cmy3fdg3o000dls7d3jw6ma4f	COMPOSITE-A1	COMPOSITE-A1	Composite trám răng A1	Vật liệu phục hồi	tuýp	4.00	9.00	420000.00	t	t	2026-12-25 20:10:29.968	2026-12-25 20:10:29.968	\N
cmy3fdgb8001lls7d4e437g09	org_nhavista	\N	cmy3fdg3o000dls7d3jw6ma4f	COMPOSITE-A2	COMPOSITE-A2	Composite trám răng A2	Vật liệu phục hồi	tuýp	6.00	16.00	420000.00	t	t	2026-12-25 20:10:29.972	2026-12-25 20:10:29.972	\N
cmy3fdgbh001ols7dqn1j0sc5	org_nhavista	\N	cmy3fdg3o000dls7d3jw6ma4f	COMPOSITE-A3	COMPOSITE-A3	Composite trám răng A3	Vật liệu phục hồi	tuýp	6.00	14.00	420000.00	t	t	2026-12-25 20:10:29.981	2026-12-25 20:10:29.981	\N
cmy3fdgbq001rls7dhvcii2o1	org_nhavista	\N	cmy3fdg3o000dls7d3jw6ma4f	BOND-UNIV	BOND-UNIV	Bonding universal	Vật liệu phục hồi	chai	4.00	9.00	760000.00	t	t	2026-12-25 20:10:29.99	2026-12-25 20:10:29.99	\N
cmy3fdgby001uls7dkcjo8uq1	org_nhavista	\N	cmy3fdg3o000dls7d3jw6ma4f	ETCH-37	ETCH-37	Acid etch 37%	Vật liệu phục hồi	ống	10.00	25.00	65000.00	t	t	2026-12-25 20:10:29.998	2026-12-25 20:10:29.998	\N
cmy3fdgch001xls7dtueb6fjp	org_nhavista	\N	cmy3fdg3o000dls7d3jw6ma4f	MATRIX-SECTIONAL	MATRIX-SECTIONAL	Khuôn trám sectional matrix	Vật liệu phục hồi	hộp	3.00	8.00	480000.00	f	t	2026-12-25 20:10:30.017	2026-12-25 20:10:30.017	\N
cmy3fdgcl001yls7d68s6rgxq	org_nhavista	\N	cmy3fdg3q000fls7d8qn11ko0	GIC-RESTORE	GIC-RESTORE	Glass ionomer phục hồi	Vật liệu phục hồi	bộ	3.00	8.00	620000.00	t	t	2026-12-25 20:10:30.021	2026-12-25 20:10:30.021	\N
cmy3fdgcv0021ls7dj64mh97y	org_nhavista	\N	cmy3fdg3p000els7d7kr65n1q	RUBBER-DAM	RUBBER-DAM	Rubber dam	Nội nha	hộp	3.00	8.00	320000.00	f	t	2026-12-25 20:10:30.031	2026-12-25 20:10:30.031	\N
cmy3fdgd00022ls7d53l8dq4b	org_nhavista	\N	cmy3fdg3p000els7d7kr65n1q	ENDO-FILE-20	ENDO-FILE-20	Trâm nội nha rotary size 20	Nội nha	vỉ	5.00	12.00	185000.00	t	t	2026-12-25 20:10:30.036	2026-12-25 20:10:30.036	\N
cmy3fdgd90025ls7duiy9rlnj	org_nhavista	\N	cmy3fdg3p000els7d7kr65n1q	ENDO-FILE-25	ENDO-FILE-25	Trâm nội nha rotary size 25	Nội nha	vỉ	5.00	16.00	185000.00	t	t	2026-12-25 20:10:30.045	2026-12-25 20:10:30.045	\N
cmy3fdgdh0028ls7dteajbskq	org_nhavista	\N	cmy3fdg3p000els7d7kr65n1q	ENDO-FILE-30	ENDO-FILE-30	Trâm nội nha rotary size 30	Nội nha	vỉ	5.00	14.00	185000.00	t	t	2026-12-25 20:10:30.053	2026-12-25 20:10:30.053	\N
cmy3fdgdp002bls7dlb7kk6hp	org_nhavista	\N	cmy3fdg3p000els7d7kr65n1q	GUTTA-F2	GUTTA-F2	Gutta percha F2	Nội nha	hộp	3.00	9.00	210000.00	t	t	2026-12-25 20:10:30.061	2026-12-25 20:10:30.061	\N
cmy3fdge0002els7ddt6wcpit	org_nhavista	\N	cmy3fdg3p000els7d7kr65n1q	SEALER-ENDO	SEALER-ENDO	Sealer hàn ống tủy	Nội nha	bộ	2.00	6.00	820000.00	t	t	2026-12-25 20:10:30.072	2026-12-25 20:10:30.072	\N
cmy3fdged002hls7dlnphnlos	org_nhavista	\N	cmy3fdg3p000els7d7kr65n1q	NAOCL-3	NAOCL-3	NaOCl 3%	Nội nha	chai	6.00	18.00	75000.00	t	t	2026-12-25 20:10:30.085	2026-12-25 20:10:30.085	\N
cmy3fdgek002kls7dacff4r8b	org_nhavista	\N	cmy3fdg3p000els7d7kr65n1q	CHX-2	CHX-2	Chlorhexidine 2%	Nội nha	chai	4.00	12.00	125000.00	t	t	2026-12-25 20:10:30.093	2026-12-25 20:10:30.093	\N
cmy3fdger002nls7dcy0jrrxv	org_nhavista	\N	cmy3fdg3q000fls7d8qn11ko0	ALGINATE	ALGINATE	Bột lấy dấu Alginate	Lấy dấu và phục hình	túi	6.00	20.00	145000.00	t	t	2026-12-25 20:10:30.099	2026-12-25 20:10:30.099	\N
cmy3fdgey002qls7dzxlq47xr	org_nhavista	\N	cmy3fdg3o000dls7d3jw6ma4f	IMPRESSION-PVS	IMPRESSION-PVS	Silicone lấy dấu PVS	Lấy dấu và phục hình	bộ	4.00	10.00	980000.00	t	t	2026-12-25 20:10:30.106	2026-12-25 20:10:30.106	\N
cmy3fdg44000kls7d59mm25p0	org_nhavista	\N	cmy3fdg3x000jls7d5wwoec6l	GANG-NITRILE-S	GANG-NITRILE-S	Găng tay nitrile size S	Kiểm soát nhiễm khuẩn	hộp	10.00	2.00	95000.00	f	t	2026-12-25 20:10:29.716	2026-12-31 03:56:55.557	\N
cmy3fdg6p000wls7d7zwif30y	org_nhavista	\N	cmy3fdg3i000cls7d4pji3ewj	POUCH-STERILE-S	POUCH-STERILE-S	Túi ép vô trùng size S	Vô trùng dụng cụ	cuộn	4.00	2.00	165000.00	f	t	2026-12-25 20:10:29.809	2026-12-31 03:56:55.562	\N
cmy3fdg9h0016ls7dh9snfzyi	org_nhavista	\N	cmy3fdg3x000jls7d5wwoec6l	ANES-LIDO-EPI	ANES-LIDO-EPI	Lidocaine 2% có Epinephrine	Thuốc và vật tư gây tê	ống	80.00	2.00	8500.00	t	t	2026-12-25 20:10:29.909	2026-12-31 03:56:55.565	\N
cmy3fdgf9002tls7dq8iy696e	org_nhavista	\N	cmy3fdg3o000dls7d3jw6ma4f	TEMP-CROWN	TEMP-CROWN	Vật liệu làm răng tạm	Lấy dấu và phục hình	bộ	3.00	7.00	620000.00	t	t	2026-12-25 20:10:30.117	2026-12-25 20:10:30.117	\N
cmy3fdgfi002wls7d1v24fpwz	org_nhavista	\N	cmy3fdg3o000dls7d3jw6ma4f	CEMENT-RESIN	CEMENT-RESIN	Cement resin gắn phục hình	Lấy dấu và phục hình	bộ	3.00	8.00	1250000.00	t	t	2026-12-25 20:10:30.126	2026-12-25 20:10:30.126	\N
cmy3fdgfr002zls7d4bk9kdod	org_nhavista	\N	cmy3fdg3q000fls7d8qn11ko0	RETRACTION-CORD	RETRACTION-CORD	Chỉ co nướu	Lấy dấu và phục hình	hộp	2.00	6.00	520000.00	t	t	2026-12-25 20:10:30.135	2026-12-25 20:10:30.135	\N
cmy3fdggd0032ls7djc9vwd98	org_nhavista	\N	cmy3fdg3q000fls7d8qn11ko0	PROPHY-PASTE	PROPHY-PASTE	Paste đánh bóng	Dự phòng và nha chu	hộp	4.00	14.00	210000.00	t	t	2026-12-25 20:10:30.157	2026-12-25 20:10:30.157	\N
cmy3fdggq0039ls7dly5zl633	org_nhavista	\N	cmy3fdg3q000fls7d8qn11ko0	FLUORIDE-VARNISH	FLUORIDE-VARNISH	Fluoride varnish	Dự phòng và nha chu	hộp	2.00	8.00	720000.00	t	t	2026-12-25 20:10:30.17	2026-12-25 20:10:30.17	\N
cmy3fdggu003cls7dkljvfols	org_nhavista	\N	cmy3fdg3q000fls7d8qn11ko0	SDF-38	SDF-38	Silver diamine fluoride 38%	Nha trẻ em	chai	1.00	4.00	950000.00	t	t	2026-12-25 20:10:30.174	2026-12-25 20:10:30.174	\N
cmy3fdgh1003fls7d6cqmp1ko	org_nhavista	\N	cmy3fdg3i000cls7d4pji3ewj	SUTURE-4-0	SUTURE-4-0	Chỉ khâu phẫu thuật 4-0	Phẫu thuật	hộp	4.00	10.00	520000.00	t	t	2026-12-25 20:10:30.181	2026-12-25 20:10:30.181	\N
cmy3fdgh4003ils7dx5seaqrt	org_nhavista	\N	cmy3fdg3i000cls7d4pji3ewj	SUTURE-5-0	SUTURE-5-0	Chỉ khâu phẫu thuật 5-0	Phẫu thuật	hộp	2.00	6.00	580000.00	t	t	2026-12-25 20:10:30.184	2026-12-25 20:10:30.184	\N
cmy3fdghd003lls7d1icz6qxs	org_nhavista	\N	cmy3fdg3i000cls7d4pji3ewj	SURG-BLADE-15C	SURG-BLADE-15C	Lưỡi dao phẫu thuật 15C	Phẫu thuật	hộp	3.00	12.00	180000.00	f	t	2026-12-25 20:10:30.193	2026-12-25 20:10:30.193	\N
cmy3fdghh003pls7dpp761jzs	org_nhavista	\N	cmy3fdg3q000gls7db8b3fisd	BONE-GRAFT-05	BONE-GRAFT-05	Xương ghép 0.5g	Implant	lọ	2.00	8.00	1850000.00	t	t	2026-12-25 20:10:30.197	2026-12-25 20:10:30.197	\N
cmy3fdghk003sls7d7p42dwdr	org_nhavista	\N	cmy3fdg3q000gls7db8b3fisd	MEMBRANE-COLLAGEN	MEMBRANE-COLLAGEN	Màng collagen	Implant	miếng	2.00	8.00	2100000.00	t	t	2026-12-25 20:10:30.2	2026-12-25 20:10:30.2	\N
cmy3fdghy003yls7dal0y09te	org_nhavista	\N	cmy3fdg3r000hls7du6tgg2ui	ORTHO-BRACKET	ORTHO-BRACKET	Bộ mắc cài kim loại	Chỉnh nha	bộ	3.00	10.00	1850000.00	f	t	2026-12-25 20:10:30.214	2026-12-25 20:10:30.214	\N
cmy3fdgi4003zls7dj6oln3ro	org_nhavista	\N	cmy3fdg3r000hls7du6tgg2ui	ORTHO-WIRE	ORTHO-WIRE	Dây cung chỉnh nha	Chỉnh nha	bộ	6.00	20.00	320000.00	f	t	2026-12-25 20:10:30.22	2026-12-25 20:10:30.22	\N
cmy3fdgi50040ls7dowvazsv2	org_nhavista	\N	cmy3fdg3r000hls7du6tgg2ui	ORTHO-ELASTIC	ORTHO-ELASTIC	Thun chỉnh nha	Chỉnh nha	gói	8.00	30.00	65000.00	f	t	2026-12-25 20:10:30.221	2026-12-25 20:10:30.221	\N
cmy3fdgi80041ls7dlvez73d4	org_nhavista	\N	cmy3fdg3r000hls7du6tgg2ui	ALIGNER-ATTACH	ALIGNER-ATTACH	Composite attachment khay trong	Chỉnh nha	bộ	3.00	10.00	450000.00	t	t	2026-12-25 20:10:30.224	2026-12-25 20:10:30.224	\N
cmy3fdgij0044ls7d9yy9espf	org_nhavista	\N	cmy3fdg3w000ils7dk2axsdet	SCAN	SCAN	Lượt scan trong miệng	Kỹ thuật số	lần	0.00	0.00	0.00	f	t	2026-12-25 20:10:30.235	2026-12-25 20:10:30.235	\N
cmy3fdghe003mls7d6ralci4w	org_nhavista	\N	cmy3fdg3i000cls7d4pji3ewj	IMPLANT-DRAPE	IMPLANT-DRAPE	Bộ phủ phẫu thuật implant	Phẫu thuật	bộ	4.00	6.80	380000.00	t	t	2026-12-25 20:10:30.194	2026-12-31 03:56:55.327	\N
cmy3fdghn003vls7d0bvr9h6o	org_nhavista	\N	cmy3fdg3q000gls7db8b3fisd	SURG-GUIDE-SLEEVE	SURG-GUIDE-SLEEVE	Sleeve máng hướng dẫn implant	Implant	bộ	2.00	4.80	650000.00	t	t	2026-12-25 20:10:30.203	2026-12-31 03:56:55.327	\N
cmy3fdg5c000pls7dzr8jry3p	org_nhavista	\N	cmy3fdg3x000jls7d5wwoec6l	BIB-PATIENT	BIB-PATIENT	Yếm nha khoa chống thấm	Vật tư tiêu hao ghế	túi	12.00	41.00	68000.00	f	t	2026-12-25 20:10:29.76	2026-12-31 03:56:55.375	\N
cmy3fdggg0035ls7dzlxff9kq	org_nhavista	\N	cmy3fdg3q000fls7d8qn11ko0	PROPHY-CUP	PROPHY-CUP	Chổi/cup đánh bóng	Dự phòng và nha chu	hộp	4.00	15.95	135000.00	f	t	2026-12-25 20:10:30.16	2026-12-31 03:56:55.375	\N
cmy3fdggi0036ls7dprexmh13	org_nhavista	\N	cmy3fdg3q000fls7d8qn11ko0	AIRFLOW-POWDER	AIRFLOW-POWDER	Bột Airflow prophylaxis	Dự phòng và nha chu	gói	8.00	23.00	85000.00	t	t	2026-12-25 20:10:30.162	2026-12-31 03:56:55.375	\N
\.
COPY public."InventoryTag" (id, "organizationId", code, name, color, "sortOrder", active, "createdAt", "updatedAt") FROM stdin;
\.
COPY public."InventoryItemTag" (id, "organizationId", "itemId", "tagId", "createdAt") FROM stdin;
\.
COPY public."InventoryLot" (id, "organizationId", "clinicId", "itemId", "lotNo", "expiresAt", "receivedAt", "quantityOnHand", "createdAt", "updatedAt") FROM stdin;
cmy3fdg6d000uls7dun5t7nf6	org_nhavista	\N	cmy3fdg63000tls7dvsxymiuu	GAUZE-STERILE-PILOT-01	2027-12-25 20:10:29.796	2026-11-25 20:10:29.796	16.00	2026-12-25 20:10:29.797	2026-12-25 20:10:29.797
cmy3fdg6k000vls7dsf6x7rat	org_nhavista	\N	cmy3fdg63000tls7dvsxymiuu	GAUZE-STERILE-PILOT-02	2028-06-17 20:10:29.804	2026-12-15 20:10:29.804	12.00	2026-12-25 20:10:29.804	2026-12-25 20:10:29.804
cmy3fdg7r0010ls7d8i53ebj4	org_nhavista	\N	cmy3fdg7h000zls7dhcbfowd7	AUTOCLAVE-IND-PILOT-01	2027-12-25 20:10:29.846	2026-11-25 20:10:29.846	6.00	2026-12-25 20:10:29.847	2026-12-25 20:10:29.847
cmy3fdg800011ls7dx881b7a4	org_nhavista	\N	cmy3fdg7h000zls7dhcbfowd7	AUTOCLAVE-IND-PILOT-02	2028-06-17 20:10:29.856	2026-12-15 20:10:29.856	4.00	2026-12-25 20:10:29.856	2026-12-25 20:10:29.856
cmy3fdg8k0013ls7d5xes86xk	org_nhavista	\N	cmy3fdg890012ls7dmolp4w7y	DISINF-SURFACE-PILOT-01	2027-12-25 20:10:29.876	2026-11-25 20:10:29.876	14.00	2026-12-25 20:10:29.876	2026-12-25 20:10:29.876
cmy3fdg8s0014ls7dkrlsmz8b	org_nhavista	\N	cmy3fdg890012ls7dmolp4w7y	DISINF-SURFACE-PILOT-02	2028-06-17 20:10:29.884	2026-12-15 20:10:29.884	10.00	2026-12-25 20:10:29.884	2026-12-25 20:10:29.884
cmy3fdga4001als7df8wetezt	org_nhavista	\N	cmy3fdg9x0019ls7d81dfm4lo	ANES-MEPI-PILOT-01	2027-12-25 20:10:29.932	2026-11-25 20:10:29.932	44.00	2026-12-25 20:10:29.932	2026-12-25 20:10:29.932
cmy3fdga7001bls7dae0gbhj2	org_nhavista	\N	cmy3fdg9x0019ls7d81dfm4lo	ANES-MEPI-PILOT-02	2028-06-17 20:10:29.934	2026-12-15 20:10:29.934	36.00	2026-12-25 20:10:29.935	2026-12-25 20:10:29.935
cmy3fdgao001dls7d3azqota7	org_nhavista	\N	cmy3fdgah001cls7d1qbbbdfd	NEEDLE-27G-PILOT-01	2027-12-25 20:10:29.952	2026-11-25 20:10:29.952	8.00	2026-12-25 20:10:29.952	2026-12-25 20:10:29.952
cmy3fdgas001els7dz8axeepf	org_nhavista	\N	cmy3fdgah001cls7d1qbbbdfd	NEEDLE-27G-PILOT-02	2028-06-17 20:10:29.956	2026-12-15 20:10:29.956	6.00	2026-12-25 20:10:29.956	2026-12-25 20:10:29.956
cmy3fdgb0001gls7d3nivpydz	org_nhavista	\N	cmy3fdgav001fls7dyfqjz8tj	NEEDLE-30G-PILOT-01	2027-12-25 20:10:29.964	2026-11-25 20:10:29.964	7.00	2026-12-25 20:10:29.964	2026-12-25 20:10:29.964
cmy3fdgb2001hls7dbilk9lji	org_nhavista	\N	cmy3fdgav001fls7dyfqjz8tj	NEEDLE-30G-PILOT-02	2028-06-17 20:10:29.966	2026-12-15 20:10:29.966	5.00	2026-12-25 20:10:29.966	2026-12-25 20:10:29.966
cmy3fdgb5001jls7dnyucxb2c	org_nhavista	\N	cmy3fdgb4001ils7dy7g7kysv	COMPOSITE-A1-PILOT-01	2027-12-25 20:10:29.969	2026-11-25 20:10:29.969	5.00	2026-12-25 20:10:29.969	2026-12-25 20:10:29.969
cmy3fdgb6001kls7dwt1fcbb2	org_nhavista	\N	cmy3fdgb4001ils7dy7g7kysv	COMPOSITE-A1-PILOT-02	2028-06-17 20:10:29.97	2026-12-15 20:10:29.97	4.00	2026-12-25 20:10:29.97	2026-12-25 20:10:29.97
cmy3fdgbc001mls7d45n7tdyj	org_nhavista	\N	cmy3fdgb8001lls7d4e437g09	COMPOSITE-A2-PILOT-01	2027-12-25 20:10:29.976	2026-11-25 20:10:29.976	9.00	2026-12-25 20:10:29.976	2026-12-25 20:10:29.976
cmy3fdgbg001nls7dw6cp1wnd	org_nhavista	\N	cmy3fdgb8001lls7d4e437g09	COMPOSITE-A2-PILOT-02	2028-06-17 20:10:29.98	2026-12-15 20:10:29.98	7.00	2026-12-25 20:10:29.98	2026-12-25 20:10:29.98
cmy3fdgbo001pls7dxonsjdql	org_nhavista	\N	cmy3fdgbh001ols7dqn1j0sc5	COMPOSITE-A3-PILOT-01	2027-12-25 20:10:29.988	2026-11-25 20:10:29.988	8.00	2026-12-25 20:10:29.988	2026-12-25 20:10:29.988
cmy3fdgbp001qls7di0t3r4il	org_nhavista	\N	cmy3fdgbh001ols7dqn1j0sc5	COMPOSITE-A3-PILOT-02	2028-06-17 20:10:29.988	2026-12-15 20:10:29.988	6.00	2026-12-25 20:10:29.989	2026-12-25 20:10:29.989
cmy3fdgbw001sls7dmq0ivshl	org_nhavista	\N	cmy3fdgbq001rls7dhvcii2o1	BOND-UNIV-PILOT-01	2027-12-25 20:10:29.996	2026-11-25 20:10:29.996	5.00	2026-12-25 20:10:29.996	2026-12-25 20:10:29.996
cmy3fdgbx001tls7ditgdgiiv	org_nhavista	\N	cmy3fdgbq001rls7dhvcii2o1	BOND-UNIV-PILOT-02	2028-06-17 20:10:29.996	2026-12-15 20:10:29.996	4.00	2026-12-25 20:10:29.997	2026-12-25 20:10:29.997
cmy3fdgc6001vls7dd467d6r5	org_nhavista	\N	cmy3fdgby001uls7dkcjo8uq1	ETCH-37-PILOT-01	2027-12-25 20:10:30.006	2026-11-25 20:10:30.006	14.00	2026-12-25 20:10:30.006	2026-12-25 20:10:30.006
cmy3fdgcc001wls7d9nmhncer	org_nhavista	\N	cmy3fdgby001uls7dkcjo8uq1	ETCH-37-PILOT-02	2028-06-17 20:10:30.012	2026-12-15 20:10:30.012	11.00	2026-12-25 20:10:30.012	2026-12-25 20:10:30.012
cmy3fdgcs001zls7dcqzanpvo	org_nhavista	\N	cmy3fdgcl001yls7d68s6rgxq	GIC-RESTORE-PILOT-01	2027-12-25 20:10:30.028	2026-11-25 20:10:30.028	5.00	2026-12-25 20:10:30.028	2026-12-25 20:10:30.028
cmy3fdgct0020ls7d0li1ryqk	org_nhavista	\N	cmy3fdgcl001yls7d68s6rgxq	GIC-RESTORE-PILOT-02	2028-06-17 20:10:30.028	2026-12-15 20:10:30.028	3.00	2026-12-25 20:10:30.029	2026-12-25 20:10:30.029
cmy3fdgd10023ls7drcpp8yqx	org_nhavista	\N	cmy3fdgd00022ls7d53l8dq4b	ENDO-FILE-20-PILOT-01	2027-12-25 20:10:30.037	2026-11-25 20:10:30.037	7.00	2026-12-25 20:10:30.037	2026-12-25 20:10:30.037
cmy3fdgd80024ls7d6wc96l52	org_nhavista	\N	cmy3fdgd00022ls7d53l8dq4b	ENDO-FILE-20-PILOT-02	2028-06-17 20:10:30.043	2026-12-15 20:10:30.043	5.00	2026-12-25 20:10:30.044	2026-12-25 20:10:30.044
cmy3fdgda0026ls7dhqh0b6ej	org_nhavista	\N	cmy3fdgd90025ls7duiy9rlnj	ENDO-FILE-25-PILOT-01	2027-12-25 20:10:30.046	2026-11-25 20:10:30.046	9.00	2026-12-25 20:10:30.046	2026-12-25 20:10:30.046
cmy3fdgdg0027ls7d0yo4ig9u	org_nhavista	\N	cmy3fdgd90025ls7duiy9rlnj	ENDO-FILE-25-PILOT-02	2028-06-17 20:10:30.052	2026-12-15 20:10:30.052	7.00	2026-12-25 20:10:30.052	2026-12-25 20:10:30.052
cmy3fdgdi0029ls7dvgyxzizp	org_nhavista	\N	cmy3fdgdh0028ls7dteajbskq	ENDO-FILE-30-PILOT-01	2027-12-25 20:10:30.054	2026-11-25 20:10:30.054	8.00	2026-12-25 20:10:30.054	2026-12-25 20:10:30.054
cmy3fdgdo002als7dfjv0d2qk	org_nhavista	\N	cmy3fdgdh0028ls7dteajbskq	ENDO-FILE-30-PILOT-02	2028-06-17 20:10:30.059	2026-12-15 20:10:30.059	6.00	2026-12-25 20:10:30.06	2026-12-25 20:10:30.06
cmy3fdgdw002cls7dm43kfzuh	org_nhavista	\N	cmy3fdgdp002bls7dlb7kk6hp	GUTTA-F2-PILOT-01	2027-12-25 20:10:30.068	2026-11-25 20:10:30.068	5.00	2026-12-25 20:10:30.068	2026-12-25 20:10:30.068
cmy3fdgdx002dls7dmr1klymf	org_nhavista	\N	cmy3fdgdp002bls7dlb7kk6hp	GUTTA-F2-PILOT-02	2028-06-17 20:10:30.068	2026-12-15 20:10:30.068	4.00	2026-12-25 20:10:30.069	2026-12-25 20:10:30.069
cmy3fdge4002fls7dujcyqjqe	org_nhavista	\N	cmy3fdge0002els7ddt6wcpit	SEALER-ENDO-PILOT-01	2027-12-25 20:10:30.076	2026-11-25 20:10:30.076	4.00	2026-12-25 20:10:30.076	2026-12-25 20:10:30.076
cmy3fdge5002gls7d1q2p2ufw	org_nhavista	\N	cmy3fdge0002els7ddt6wcpit	SEALER-ENDO-PILOT-02	2028-06-17 20:10:30.077	2026-12-15 20:10:30.077	2.00	2026-12-25 20:10:30.077	2026-12-25 20:10:30.077
cmy3fdged002ils7d0m7aoaxg	org_nhavista	\N	cmy3fdged002hls7dlnphnlos	NAOCL-3-PILOT-01	2027-12-25 20:10:30.085	2026-11-25 20:10:30.085	10.00	2026-12-25 20:10:30.085	2026-12-25 20:10:30.085
cmy3fdgee002jls7dxl3f2sfa	org_nhavista	\N	cmy3fdged002hls7dlnphnlos	NAOCL-3-PILOT-02	2028-06-17 20:10:30.086	2026-12-15 20:10:30.086	8.00	2026-12-25 20:10:30.086	2026-12-25 20:10:30.086
cmy3fdgel002lls7dgeu1vl9h	org_nhavista	\N	cmy3fdgek002kls7dacff4r8b	CHX-2-PILOT-01	2027-12-25 20:10:30.093	2026-11-25 20:10:30.093	7.00	2026-12-25 20:10:30.093	2026-12-25 20:10:30.093
cmy3fdgem002mls7dq1o61y6r	org_nhavista	\N	cmy3fdgek002kls7dacff4r8b	CHX-2-PILOT-02	2028-06-17 20:10:30.094	2026-12-15 20:10:30.094	5.00	2026-12-25 20:10:30.094	2026-12-25 20:10:30.094
cmy3fdgew002ols7d3o402lzp	org_nhavista	\N	cmy3fdger002nls7dcy0jrrxv	ALGINATE-PILOT-01	2027-12-25 20:10:30.104	2026-11-25 20:10:30.104	11.00	2026-12-25 20:10:30.104	2026-12-25 20:10:30.104
cmy3fdgew002pls7dptmvf5my	org_nhavista	\N	cmy3fdger002nls7dcy0jrrxv	ALGINATE-PILOT-02	2028-06-17 20:10:30.104	2026-12-15 20:10:30.104	9.00	2026-12-25 20:10:30.104	2026-12-25 20:10:30.104
cmy3fdgf4002rls7d7kfucncj	org_nhavista	\N	cmy3fdgey002qls7dzxlq47xr	IMPRESSION-PVS-PILOT-01	2027-12-25 20:10:30.112	2026-11-25 20:10:30.112	6.00	2026-12-25 20:10:30.112	2026-12-25 20:10:30.112
cmy3fdgf4002sls7d8ivshhn0	org_nhavista	\N	cmy3fdgey002qls7dzxlq47xr	IMPRESSION-PVS-PILOT-02	2028-06-17 20:10:30.112	2026-12-15 20:10:30.112	4.00	2026-12-25 20:10:30.113	2026-12-25 20:10:30.113
cmy3fdgfb002uls7dd03liak2	org_nhavista	\N	cmy3fdgf9002tls7dq8iy696e	TEMP-CROWN-PILOT-01	2027-12-25 20:10:30.119	2026-11-25 20:10:30.119	4.00	2026-12-25 20:10:30.119	2026-12-25 20:10:30.119
cmy3fdgfg002vls7d5nem7lxj	org_nhavista	\N	cmy3fdgf9002tls7dq8iy696e	TEMP-CROWN-PILOT-02	2028-06-17 20:10:30.124	2026-12-15 20:10:30.124	3.00	2026-12-25 20:10:30.124	2026-12-25 20:10:30.124
cmy3fdgfo002xls7dq3zpbc30	org_nhavista	\N	cmy3fdgfi002wls7d1v24fpwz	CEMENT-RESIN-PILOT-01	2027-12-25 20:10:30.132	2026-11-25 20:10:30.132	5.00	2026-12-25 20:10:30.132	2026-12-25 20:10:30.132
cmy3fdgfo002yls7dskdgvi0b	org_nhavista	\N	cmy3fdgfi002wls7d1v24fpwz	CEMENT-RESIN-PILOT-02	2028-06-17 20:10:30.132	2026-12-15 20:10:30.132	3.00	2026-12-25 20:10:30.132	2026-12-25 20:10:30.132
cmy3fdgg40030ls7d30lw7lsi	org_nhavista	\N	cmy3fdgfr002zls7d4bk9kdod	RETRACTION-CORD-PILOT-01	2027-12-25 20:10:30.148	2026-11-25 20:10:30.148	4.00	2026-12-25 20:10:30.148	2026-12-25 20:10:30.148
cmy3fdgg50031ls7do8u1ei9m	org_nhavista	\N	cmy3fdgfr002zls7d4bk9kdod	RETRACTION-CORD-PILOT-02	2028-06-17 20:10:30.149	2026-12-15 20:10:30.149	2.00	2026-12-25 20:10:30.149	2026-12-25 20:10:30.149
cmy3fdggd0033ls7do27pi5qc	org_nhavista	\N	cmy3fdggd0032ls7djc9vwd98	PROPHY-PASTE-PILOT-01	2027-12-25 20:10:30.157	2026-11-25 20:10:30.157	8.00	2026-12-25 20:10:30.158	2026-12-25 20:10:30.158
cmy3fdgge0034ls7dkr4schnp	org_nhavista	\N	cmy3fdggd0032ls7djc9vwd98	PROPHY-PASTE-PILOT-02	2028-06-17 20:10:30.158	2026-12-15 20:10:30.158	6.00	2026-12-25 20:10:30.158	2026-12-25 20:10:30.158
cmy3fdggp0038ls7do5qh4hgz	org_nhavista	\N	cmy3fdggi0036ls7dprexmh13	AIRFLOW-POWDER-PILOT-02	2028-06-17 20:10:30.168	2026-12-15 20:10:30.168	10.00	2026-12-25 20:10:30.169	2026-12-25 20:10:30.169
cmy3fdggr003als7dfbmu7fa1	org_nhavista	\N	cmy3fdggq0039ls7dly5zl633	FLUORIDE-VARNISH-PILOT-01	2027-12-25 20:10:30.171	2026-11-25 20:10:30.171	5.00	2026-12-25 20:10:30.171	2026-12-25 20:10:30.171
cmy3fdggs003bls7duirc44k0	org_nhavista	\N	cmy3fdggq0039ls7dly5zl633	FLUORIDE-VARNISH-PILOT-02	2028-06-17 20:10:30.171	2026-12-15 20:10:30.171	3.00	2026-12-25 20:10:30.172	2026-12-25 20:10:30.172
cmy3fdggv003dls7dttm4ndsw	org_nhavista	\N	cmy3fdggu003cls7dkljvfols	SDF-38-PILOT-01	2027-12-25 20:10:30.175	2026-11-25 20:10:30.175	3.00	2026-12-25 20:10:30.175	2026-12-25 20:10:30.175
cmy3fdggw003els7dq37q69zi	org_nhavista	\N	cmy3fdggu003cls7dkljvfols	SDF-38-PILOT-02	2028-06-17 20:10:30.176	2026-12-15 20:10:30.176	1.00	2026-12-25 20:10:30.176	2026-12-25 20:10:30.176
cmy3fdgh1003gls7dd3tkqa21	org_nhavista	\N	cmy3fdgh1003fls7d6cqmp1ko	SUTURE-4-0-PILOT-01	2027-12-25 20:10:30.181	2026-11-25 20:10:30.181	6.00	2026-12-25 20:10:30.181	2026-12-25 20:10:30.181
cmy3fdgh2003hls7dqh1vhrx6	org_nhavista	\N	cmy3fdgh1003fls7d6cqmp1ko	SUTURE-4-0-PILOT-02	2028-06-17 20:10:30.182	2026-12-15 20:10:30.182	4.00	2026-12-25 20:10:30.182	2026-12-25 20:10:30.182
cmy3fdgh5003jls7dmpegz9ms	org_nhavista	\N	cmy3fdgh4003ils7dx5seaqrt	SUTURE-5-0-PILOT-01	2027-12-25 20:10:30.184	2026-11-25 20:10:30.184	4.00	2026-12-25 20:10:30.185	2026-12-25 20:10:30.185
cmy3fdgh5003kls7d7vj7yswc	org_nhavista	\N	cmy3fdgh4003ils7dx5seaqrt	SUTURE-5-0-PILOT-02	2028-06-17 20:10:30.185	2026-12-15 20:10:30.185	2.00	2026-12-25 20:10:30.185	2026-12-25 20:10:30.185
cmy3fdghg003ols7df02gwmq9	org_nhavista	\N	cmy3fdghe003mls7d6ralci4w	IMPLANT-DRAPE-PILOT-02	2028-06-17 20:10:30.196	2026-12-15 20:10:30.196	3.00	2026-12-25 20:10:30.196	2026-12-25 20:10:30.196
cmy3fdghi003qls7d6iwyi64d	org_nhavista	\N	cmy3fdghh003pls7dpp761jzs	BONE-GRAFT-05-PILOT-01	2027-12-25 20:10:30.198	2026-11-25 20:10:30.198	5.00	2026-12-25 20:10:30.198	2026-12-25 20:10:30.198
cmy3fdghj003rls7d6impqg9f	org_nhavista	\N	cmy3fdghh003pls7dpp761jzs	BONE-GRAFT-05-PILOT-02	2028-06-17 20:10:30.199	2026-12-15 20:10:30.199	3.00	2026-12-25 20:10:30.199	2026-12-25 20:10:30.199
cmy3fdghl003tls7dvn7wqq5r	org_nhavista	\N	cmy3fdghk003sls7d7p42dwdr	MEMBRANE-COLLAGEN-PILOT-01	2027-12-25 20:10:30.201	2026-11-25 20:10:30.201	5.00	2026-12-25 20:10:30.201	2026-12-25 20:10:30.201
cmy3fdghm003uls7drl3svhx0	org_nhavista	\N	cmy3fdghk003sls7d7p42dwdr	MEMBRANE-COLLAGEN-PILOT-02	2028-06-17 20:10:30.202	2026-12-15 20:10:30.202	3.00	2026-12-25 20:10:30.202	2026-12-25 20:10:30.202
cmy3fdghx003xls7d7zxuw7hp	org_nhavista	\N	cmy3fdghn003vls7d0bvr9h6o	SURG-GUIDE-SLEEVE-PILOT-02	2028-06-17 20:10:30.213	2026-12-15 20:10:30.213	2.00	2026-12-25 20:10:30.213	2026-12-25 20:10:30.213
cmy3fdgi80042ls7dzo2niblo	org_nhavista	\N	cmy3fdgi80041ls7dlvez73d4	ALIGNER-ATTACH-PILOT-01	2027-12-25 20:10:30.224	2026-11-25 20:10:30.224	6.00	2026-12-25 20:10:30.224	2026-12-25 20:10:30.224
cmy3fdgig0043ls7d1llfmjef	org_nhavista	\N	cmy3fdgi80041ls7dlvez73d4	ALIGNER-ATTACH-PILOT-02	2028-06-17 20:10:30.23	2026-12-15 20:10:30.23	4.00	2026-12-25 20:10:30.232	2026-12-25 20:10:30.232
cmy3fdghf003nls7dtwa5jf0h	org_nhavista	\N	cmy3fdghe003mls7d6ralci4w	IMPLANT-DRAPE-PILOT-01	2027-12-25 20:10:30.195	2026-11-25 20:10:30.195	3.80	2026-12-25 20:10:30.195	2026-12-31 03:56:55.327
cmy3fdghw003wls7dn36jcgo9	org_nhavista	\N	cmy3fdghn003vls7d0bvr9h6o	SURG-GUIDE-SLEEVE-PILOT-01	2027-12-25 20:10:30.212	2026-11-25 20:10:30.212	2.80	2026-12-25 20:10:30.212	2026-12-31 03:56:55.327
cmy3fdggo0037ls7dhuw7ok06	org_nhavista	\N	cmy3fdggi0036ls7dprexmh13	AIRFLOW-POWDER-PILOT-01	2027-12-25 20:10:30.168	2026-11-25 20:10:30.168	13.00	2026-12-25 20:10:30.168	2026-12-31 03:56:55.375
cmy3fdg9q0018ls7dktxmn2hz	org_nhavista	\N	cmy3fdg9h0016ls7dh9snfzyi	ANES-LIDO-EPI-PILOT-02	2028-06-17 20:10:29.917	2026-12-15 20:10:29.917	0.00	2026-12-25 20:10:29.918	2026-12-31 03:56:55.566
cmy3fdg9o0017ls7d5xrqpqhz	org_nhavista	\N	cmy3fdg9h0016ls7dh9snfzyi	ANES-LIDO-EPI-PILOT-01	2027-12-25 20:10:29.916	2026-11-25 20:10:29.916	2.00	2026-12-25 20:10:29.916	2026-12-31 03:56:55.569
\.
COPY public."InventoryMovement" (id, "organizationId", "clinicId", "itemId", "lotId", "performedById", type, quantity, "unitCost", "referenceType", "referenceId", note, "createdAt") FROM stdin;
imov_5ad05159c276836e59a19a5db3900f40	org_nhavista	hcm-q1	cmy3fdghe003mls7d6ralci4w	cmy3fdghf003nls7dtwa5jf0h	user-dentist-le-hoang-nam	CONSUMPTION	1.00	\N	TreatmentServiceProgressEvent	pevt_eb1b511b8aeff2ff96ad3cbf1a466c14	PT000002-IMPL-GUIDE01 · Implant Hàn Quốc	2026-12-31 03:56:55.293
imov_37f88231dac3a5f0c22a63389cf2d604	org_nhavista	hcm-q1	cmy3fdghn003vls7d0bvr9h6o	cmy3fdghw003wls7dn36jcgo9	user-dentist-le-hoang-nam	CONSUMPTION	1.00	\N	TreatmentServiceProgressEvent	pevt_eb1b511b8aeff2ff96ad3cbf1a466c14	PT000002-IMPL-GUIDE01 · Implant Hàn Quốc	2026-12-31 03:56:55.293
imov_9d6deb0746b5c3dd67143f64e7239d36	org_nhavista	hcm-q1	cmy3fdghe003mls7d6ralci4w	cmy3fdghf003nls7dtwa5jf0h	user-dentist-le-hoang-nam	CONSUMPTION	0.20	\N	TreatmentServiceProgressEvent	pevt_2ccb2eaa9d3a909f88a9775aa50ca2ff	PT000007-IMPL-GUIDE01 · Implant Hàn Quốc	2026-12-31 03:56:55.327
imov_53f2286d0527d0caedc08e0652bd64db	org_nhavista	hcm-q1	cmy3fdghn003vls7d0bvr9h6o	cmy3fdghw003wls7dn36jcgo9	user-dentist-le-hoang-nam	CONSUMPTION	0.20	\N	TreatmentServiceProgressEvent	pevt_2ccb2eaa9d3a909f88a9775aa50ca2ff	PT000007-IMPL-GUIDE01 · Implant Hàn Quốc	2026-12-31 03:56:55.327
imov_f42ce5fd7b0a8d5303d3952614672967	org_nhavista	hcm-q1	cmy3fdg5c000pls7dzr8jry3p	\N	user-hygienist-do-ha-my	CONSUMPTION	1.00	\N	TreatmentServiceProgressEvent	pevt_6f7d9df256db9090e76c67b72a02cf59	PT000003-AIRFLOW01 · Làm sạch Biofilm Airflow	2026-12-31 03:56:55.375
imov_a13c955bd1d97aeb56484f5552655224	org_nhavista	hcm-q1	cmy3fdggg0035ls7dzlxff9kq	\N	user-hygienist-do-ha-my	CONSUMPTION	0.05	\N	TreatmentServiceProgressEvent	pevt_6f7d9df256db9090e76c67b72a02cf59	PT000003-AIRFLOW01 · Làm sạch Biofilm Airflow	2026-12-31 03:56:55.375
imov_10105253f471dc8fed147c22c1ebc255	org_nhavista	hcm-q1	cmy3fdggi0036ls7dprexmh13	cmy3fdggo0037ls7dhuw7ok06	user-hygienist-do-ha-my	CONSUMPTION	1.00	\N	TreatmentServiceProgressEvent	pevt_6f7d9df256db9090e76c67b72a02cf59	PT000003-AIRFLOW01 · Làm sạch Biofilm Airflow	2026-12-31 03:56:55.375
\.
COPY public."Invoice" (id, "clinicId", "patientId", "invoiceNo", status, amount, "paidAmount", "dueDate", "createdAt", "updatedAt", "organizationId") FROM stdin;
invoice-2304	hcm-q1	patient-quoc-bao	INV-2304	OPEN	9800000.00	0.00	2026-04-30 16:59:00	2026-12-25 20:10:28.722	2026-12-25 20:10:28.722	org_nhavista
invoice-2297	hcm-q1	patient-minh-anh	INV-2297	PARTIAL	4200000.00	1500000.00	2026-05-02 16:59:00	2026-12-25 20:10:28.724	2026-12-25 20:10:28.724	org_nhavista
invoice-2288	ct-ninhkieu	patient-bao-chau	INV-2288	OPEN	2500000.00	0.00	2026-04-18 16:59:00	2026-12-25 20:10:28.726	2026-12-25 20:10:28.726	org_nhavista
invoice-2275	dn-haichau	patient-gia-han	INV-2275	PAID	850000.00	850000.00	2026-04-22 16:59:00	2026-12-25 20:10:28.732	2026-12-25 20:10:28.732	org_nhavista
\.
COPY public."InvoiceItem" (id, "organizationId", "clinicId", "patientId", "invoiceId", "treatmentServiceId", description, quantity, "unitPrice", amount, "createdAt", "updatedAt") FROM stdin;
cmy3fdfdo0000ka7dgyraxkpx	org_nhavista	hcm-q1	patient-quoc-bao	invoice-2304	\N	Manual patient invoice	1.00	9800000.00	9800000.00	2026-12-25 20:10:28.764	2026-12-25 20:10:28.764
cmy3fdfec0001ka7d72x6b4zx	org_nhavista	hcm-q1	patient-minh-anh	invoice-2297	\N	Manual patient invoice	1.00	4200000.00	4200000.00	2026-12-25 20:10:28.788	2026-12-25 20:10:28.788
cmy3fdfed0002ka7dqqbwdqsm	org_nhavista	ct-ninhkieu	patient-bao-chau	invoice-2288	\N	Manual patient invoice	1.00	2500000.00	2500000.00	2026-12-25 20:10:28.789	2026-12-25 20:10:28.789
cmy3fdfeq0003ka7d6ok8ttrn	org_nhavista	dn-haichau	patient-gia-han	invoice-2275	\N	Manual patient invoice	1.00	850000.00	850000.00	2026-12-25 20:10:28.802	2026-12-25 20:10:28.802
\.
COPY public."JourneyComment" (id, "organizationId", "clinicId", "patientId", "authorId", body, "attachmentUrl", "attachmentName", "attachmentMime", "patientFileId", "createdAt", "updatedAt") FROM stdin;
jcmt_fce982f49bad6e8fd02498cd5992b15a	org_nhavista	hcm-q1	patient-bao-chau	user-owner	Đã hỏi lại dị ứng Penicillin, dùng Clindamycin nếu cần.	\N	\N	\N	\N	2026-12-31 03:56:55.549	2026-12-31 03:56:55.549
\.
COPY public."JourneyCommentAttachment" (id, "commentId", "patientFileId", url, name, "mimeType", "sortOrder", "createdAt", "fileKind", "sizeBytes", "previewUrl", "thumbnailUrl") FROM stdin;
\.
COPY public."LabCase" (id, "organizationId", "clinicId", "patientId", "treatmentServiceId", "caseNo", title, "laboratoryName", "workType", status, "dueAt", "sentAt", "receivedAt", notes, "createdById", "createdAt", "updatedAt") FROM stdin;
\.
COPY public."LearningContent" (id, "organizationId", "clinicId", "authorId", code, type, title, summary, body, "mediaUrl", "durationMinutes", "publishedAt", active, "createdAt", "updatedAt") FROM stdin;
\.
COPY public."LearningAsset" (id, "organizationId", "clinicId", "contentId", "uploadedById", kind, title, "fileName", "mimeType", url, "sizeBytes", "storageProvider", "storageBucket", "storageKey", "checksumSha256", "previewUrl", "previewMimeType", "previewSizeBytes", "previewStorageKey", "thumbnailUrl", "thumbnailMimeType", "thumbnailSizeBytes", "thumbnailStorageKey", "createdAt", "updatedAt") FROM stdin;
\.
COPY public."LearningEnrollment" (id, "organizationId", "clinicId", "contentId", "userId", "assignedById", status, "assignedAt", "startedAt", "completedAt", score) FROM stdin;
\.
COPY public."LeaveRequest" (id, "organizationId", "clinicId", "staffProfileId", "leaveType", status, "startsAt", "endsAt", hours, reason, "decisionNote", "createdAt", "updatedAt") FROM stdin;
\.
COPY public."MaintenanceTask" (id, "organizationId", "clinicId", "assetId", title, "dueAt", "completedAt", cost, notes, "createdAt", "updatedAt") FROM stdin;
ops-maint-org_nhavista-EQ-CHAIR-01	org_nhavista	hcm-q1	cmy3fdgqo008qls7deevr8jn1	Bảo trì định kỳ Ghế nha khoa 1	2027-01-24 20:10:30.529	\N	\N	Kiểm tra vận hành, vệ sinh, thay vật tư hao mòn và ghi nhận biên bản.	2026-12-25 20:10:30.53	2026-12-25 20:10:30.53
ops-maint-org_nhavista-EQ-CHAIR-02	org_nhavista	hcm-q1	cmy3fdgqt008rls7da56divxe	Bảo trì định kỳ Ghế nha khoa 2	2027-01-24 20:10:30.533	\N	\N	Kiểm tra vận hành, vệ sinh, thay vật tư hao mòn và ghi nhận biên bản.	2026-12-25 20:10:30.533	2026-12-25 20:10:30.533
ops-maint-org_nhavista-EQ-AUTOCLAVE	org_nhavista	hcm-q1	cmy3fdgqv008sls7dsozgxydl	Bảo trì định kỳ Nồi hấp tiệt trùng 23L	2027-01-01 20:10:30.536	\N	\N	Kiểm tra vận hành, vệ sinh, thay vật tư hao mòn và ghi nhận biên bản.	2026-12-25 20:10:30.536	2026-12-25 20:10:30.536
ops-maint-org_nhavista-EQ-COMPRESSOR	org_nhavista	hcm-q1	cmy3fdgqx008tls7dntsxm6i5	Bảo trì định kỳ Máy nén khí không dầu	2027-01-24 20:10:30.538	\N	\N	Kiểm tra vận hành, vệ sinh, thay vật tư hao mòn và ghi nhận biên bản.	2026-12-25 20:10:30.538	2026-12-25 20:10:30.538
ops-maint-org_nhavista-EQ-SUCTION	org_nhavista	hcm-q1	cmy3fdgr0008uls7d6z78lpwo	Bảo trì định kỳ Máy hút trung tâm	2027-01-24 20:10:30.54	\N	\N	Kiểm tra vận hành, vệ sinh, thay vật tư hao mòn và ghi nhận biên bản.	2026-12-25 20:10:30.54	2026-12-25 20:10:30.54
ops-maint-org_nhavista-EQ-XRAY	org_nhavista	hcm-q1	cmy3fdgr2008vls7d2cut854z	Bảo trì định kỳ Máy X-quang quanh chóp	2027-01-24 20:10:30.542	\N	\N	Kiểm tra vận hành, vệ sinh, thay vật tư hao mòn và ghi nhận biên bản.	2026-12-25 20:10:30.543	2026-12-25 20:10:30.543
ops-maint-org_nhavista-EQ-CBCT	org_nhavista	hcm-q1	cmy3fdgr5008wls7d2xykyvng	Bảo trì định kỳ Máy CBCT	2027-01-24 20:10:30.545	\N	\N	Kiểm tra vận hành, vệ sinh, thay vật tư hao mòn và ghi nhận biên bản.	2026-12-25 20:10:30.546	2026-12-25 20:10:30.546
ops-maint-org_nhavista-EQ-SCANNER	org_nhavista	hcm-q1	cmy3fdgr7008xls7dutlgr9es	Bảo trì định kỳ Máy scan trong miệng	2027-01-24 20:10:30.548	\N	\N	Kiểm tra vận hành, vệ sinh, thay vật tư hao mòn và ghi nhận biên bản.	2026-12-25 20:10:30.552	2026-12-25 20:10:30.552
ops-maint-org_nhavista-EQ-ENDO-MOTOR	org_nhavista	hcm-q1	cmy3fdgrk008yls7dnk5krstp	Bảo trì định kỳ Máy motor nội nha	2027-01-24 20:10:30.56	\N	\N	Kiểm tra vận hành, vệ sinh, thay vật tư hao mòn và ghi nhận biên bản.	2026-12-25 20:10:30.56	2026-12-25 20:10:30.56
ops-maint-org_nhavista-EQ-APEX	org_nhavista	hcm-q1	cmy3fdgrm008zls7djb6qdcex	Bảo trì định kỳ Máy định vị chóp	2027-01-24 20:10:30.562	\N	\N	Kiểm tra vận hành, vệ sinh, thay vật tư hao mòn và ghi nhận biên bản.	2026-12-25 20:10:30.563	2026-12-25 20:10:30.563
\.
COPY public."MedicationCatalogItem" (id, "organizationId", code, "genericName", "brandName", strength, form, "defaultSig", "defaultDose", route, frequency, warnings, active, "createdAt", "updatedAt") FROM stdin;
\.
COPY public."MobileDevice" (id, "organizationId", "userId", "patientId", "appType", platform, "deviceId", "pushToken", enabled, "lastSeenAt", "createdAt", "updatedAt") FROM stdin;
\.
COPY public."Notification" (id, "organizationId", "clinicId", "patientId", "userId", "campaignId", channel, status, "templateKey", recipient, subject, body, "scheduledAt", "sentAt", "failedReason", metadata, "createdAt", "updatedAt") FROM stdin;
\.
COPY public."PasskeyChallenge" (id, "organizationId", "userId", kind, state, "expiresAt", "createdAt") FROM stdin;
\.
COPY public."PasskeyCredential" (id, "organizationId", "userId", credential, counter, "createdAt", "lastUsedAt") FROM stdin;
\.
COPY public."PasswordResetToken" (id, "organizationId", "userId", "createdById", "tokenHash", purpose, "expiresAt", "usedAt", "createdAt") FROM stdin;
\.
COPY public."PatientConsent" (id, "patientId", status, purpose, channel, "signedAt", "expiresAt", version, "createdAt") FROM stdin;
patient-minh-anh-consent-health-data	patient-minh-anh	GRANTED	Health data processing for dental care	front_desk	2026-04-20 02:00:00	\N	vn-simple-v1	2026-12-25 20:10:28.661
patient-quoc-bao-consent-health-data	patient-quoc-bao	GRANTED	Health data processing for dental care	front_desk	2026-04-20 02:00:00	\N	vn-simple-v1	2026-12-25 20:10:28.668
patient-hoang-vy-consent-health-data	patient-hoang-vy	GRANTED	Health data processing for dental care	front_desk	2026-04-20 02:00:00	\N	vn-simple-v1	2026-12-25 20:10:28.674
patient-gia-han-consent-health-data	patient-gia-han	GRANTED	Health data processing for dental care	front_desk	2026-04-20 02:00:00	\N	vn-simple-v1	2026-12-25 20:10:28.68
patient-bao-chau-consent-health-data	patient-bao-chau	GRANTED	Health data processing for dental care	front_desk	2026-04-20 02:00:00	\N	vn-simple-v1	2026-12-25 20:10:28.69
\.
COPY public."PatientCreditBalance" (id, "organizationId", "clinicId", "patientId", amount, "createdAt", "updatedAt") FROM stdin;
pcb_37cb8489c54f877e5924f870b1b6c783	org_nhavista	hcm-q1	patient-quoc-bao	14500000.00	2026-12-31 03:56:55.306	2026-12-31 03:56:55.306
pcb_fc9826e1d3451f41c6549f2afec7d05a	org_nhavista	hcm-q1	demo-vinh	5500000.00	2026-12-31 03:56:55.341	2026-12-31 03:56:55.341
pcb_9d0ba4388860ed114ece3aef2df7146e	org_nhavista	hcm-q1	demo-duyen	14550000.00	2026-12-31 03:56:55.438	2026-12-31 03:56:55.438
\.
COPY public."PatientFile" (id, "organizationId", "clinicId", "patientId", "uploadedById", category, title, "fileName", "mimeType", url, "sizeBytes", "sourceType", "sourceId", notes, "createdAt", "updatedAt", "checksumSha256", "storageBucket", "storageKey", "storageProvider", "virusScanStatus", "previewUrl", "previewMimeType", "previewSizeBytes", "previewStorageKey", "thumbnailUrl", "thumbnailMimeType", "thumbnailSizeBytes", "thumbnailStorageKey", "retentionUntil") FROM stdin;
\.
COPY public."PatientFileObjectStage" (id, "organizationId", "clinicId", "patientId", "uploadedById", "targetPatientFileId", "committedPatientFileId", "fileName", "mimeType", "sizeBytes", "storageProvider", "storageKey", "previewStorageKey", "thumbnailStorageKey", "checksumSha256", state, "storedAt", "committedAt", "gcAfter", "lastErrorCode", "deletedAt", "createdAt", "updatedAt") FROM stdin;
\.
COPY public."PatientFilePurgeManifest" (id, "organizationId", "storageProvider", "storageKey", "previewStorageKey", "thumbnailStorageKey", state, "availableAt", "lastErrorCode", "deletedAt", "createdAt", "updatedAt") FROM stdin;
\.
COPY public."PatientForm" (id, "organizationId", "clinicId", "patientId", "templateId", "requestedById", "formNo", status, responses, "signatureUrl", attachments, "sentAt", "completedAt", "expiresAt", "createdAt", "updatedAt") FROM stdin;
\.
COPY public."PatientJourneyState" (id, "organizationId", "clinicId", "patientId", "treatmentGoal", "treatmentPlan", "odontogramTeeth", "odontogramSnapshot", "updatedById", "createdAt", "updatedAt") FROM stdin;
\.
COPY public."PatientOdontogram" (id, "organizationId", "clinicId", "patientId", "currentSnapshot", "currentRevision", "updatedById", "createdAt", "updatedAt", "initialSnapshot", "expectedSnapshot", "initialRevision", "expectedRevision", "initialUpdatedAt", "expectedUpdatedAt", "currentUpdatedAt") FROM stdin;
odo_78f1b2ad8f69ba13d9488c1942a72add	org_nhavista	hcm-q1	patient-quoc-bao	{"entries": [{"id": "marker:36:pulpitis", "kind": "condition", "status": "observed", "target": {"scope": "region", "teeth": ["36"], "region": "root", "dentition": "adult"}, "conceptId": "marker.pulpitis", "attributes": {"markerId": "pulpitis"}}, {"id": "marker:46:implant", "kind": "prosthesis", "status": "existing", "target": {"scope": "region", "teeth": ["46"], "region": "root", "dentition": "adult"}, "conceptId": "marker.implant", "attributes": {"markerId": "implant"}}, {"id": "marker:47:missing", "kind": "condition", "status": "observed", "target": {"scope": "tooth", "teeth": ["47"], "dentition": "adult"}, "conceptId": "marker.missing", "attributes": {"markerId": "missing"}}], "version": 2, "generalAssessment": {"both": {"gingiva": "localized", "calculus": "light"}, "lower": {"crowding": "mild"}, "notes": {"both": "", "lower": "", "upper": ""}, "upper": {}}}	1	user-owner	2026-12-31 03:56:55.537	2026-12-31 03:56:55.537	{"entries": [{"id": "marker:36:pulpitis", "kind": "condition", "status": "observed", "target": {"scope": "region", "teeth": ["36"], "region": "root", "dentition": "adult"}, "conceptId": "marker.pulpitis", "attributes": {"markerId": "pulpitis"}}, {"id": "marker:46:implant", "kind": "prosthesis", "status": "existing", "target": {"scope": "region", "teeth": ["46"], "region": "root", "dentition": "adult"}, "conceptId": "marker.implant", "attributes": {"markerId": "implant"}}, {"id": "marker:47:missing", "kind": "condition", "status": "observed", "target": {"scope": "tooth", "teeth": ["47"], "dentition": "adult"}, "conceptId": "marker.missing", "attributes": {"markerId": "missing"}}], "version": 2, "generalAssessment": {"both": {"gingiva": "localized", "calculus": "light"}, "lower": {"crowding": "mild"}, "notes": {"both": "", "lower": "", "upper": ""}, "upper": {}}}	\N	1	0	2026-12-31 03:56:55.537	\N	2026-12-31 03:56:55.537
odo_26ac034a40b79e195f0dc9ebdbcef001	org_nhavista	hcm-q1	demo-mai	{"entries": [{"id": "surface:14:O", "kind": "condition", "status": "observed", "target": {"scope": "surface", "teeth": ["14"], "surface": "O", "dentition": "adult"}, "conceptId": "caries", "attributes": {"conditionId": "caries"}}, {"id": "surface:15:O", "kind": "condition", "status": "observed", "target": {"scope": "surface", "teeth": ["15"], "surface": "O", "dentition": "adult"}, "conceptId": "caries", "attributes": {"conditionId": "caries"}}, {"id": "surface:15:D", "kind": "condition", "status": "observed", "target": {"scope": "surface", "teeth": ["15"], "surface": "D", "dentition": "adult"}, "conceptId": "caries", "attributes": {"conditionId": "caries"}}], "version": 2, "generalAssessment": {"both": {"gingiva": "localized", "calculus": "light"}, "lower": {"crowding": "mild"}, "notes": {"both": "", "lower": "", "upper": ""}, "upper": {}}}	1	user-owner	2026-12-31 03:56:55.543	2026-12-31 03:56:55.543	{"entries": [{"id": "surface:14:O", "kind": "condition", "status": "observed", "target": {"scope": "surface", "teeth": ["14"], "surface": "O", "dentition": "adult"}, "conceptId": "caries", "attributes": {"conditionId": "caries"}}, {"id": "surface:15:O", "kind": "condition", "status": "observed", "target": {"scope": "surface", "teeth": ["15"], "surface": "O", "dentition": "adult"}, "conceptId": "caries", "attributes": {"conditionId": "caries"}}, {"id": "surface:15:D", "kind": "condition", "status": "observed", "target": {"scope": "surface", "teeth": ["15"], "surface": "D", "dentition": "adult"}, "conceptId": "caries", "attributes": {"conditionId": "caries"}}], "version": 2, "generalAssessment": {"both": {"gingiva": "localized", "calculus": "light"}, "lower": {"crowding": "mild"}, "notes": {"both": "", "lower": "", "upper": ""}, "upper": {}}}	\N	1	0	2026-12-31 03:56:55.543	\N	2026-12-31 03:56:55.543
odo_b03ccbecc692fa1a342e487d5727dba6	org_nhavista	hcm-q1	patient-bao-chau	{"entries": [{"id": "surface:36:O", "kind": "condition", "status": "observed", "target": {"scope": "surface", "teeth": ["36"], "surface": "O", "dentition": "adult"}, "conceptId": "caries", "attributes": {"conditionId": "caries"}}, {"id": "surface:36:D", "kind": "condition", "status": "observed", "target": {"scope": "surface", "teeth": ["36"], "surface": "D", "dentition": "adult"}, "conceptId": "caries", "attributes": {"conditionId": "caries"}}, {"id": "surface:16:O", "kind": "restoration", "status": "existing", "target": {"scope": "surface", "teeth": ["16"], "surface": "O", "dentition": "adult"}, "conceptId": "restoration.filling", "attributes": {"conditionId": "existing"}}, {"id": "marker:46:rootCanal", "kind": "restoration", "status": "existing", "target": {"scope": "region", "teeth": ["46"], "region": "root", "dentition": "adult"}, "conceptId": "marker.rootCanal", "attributes": {"markerId": "rootCanal"}}, {"id": "marker:28:missing", "kind": "condition", "status": "observed", "target": {"scope": "tooth", "teeth": ["28"], "dentition": "adult"}, "conceptId": "marker.missing", "attributes": {"markerId": "missing"}}, {"id": "marker:38:missing", "kind": "condition", "status": "observed", "target": {"scope": "tooth", "teeth": ["38"], "dentition": "adult"}, "conceptId": "marker.missing", "attributes": {"markerId": "missing"}}, {"id": "marker:48:missing", "kind": "condition", "status": "observed", "target": {"scope": "tooth", "teeth": ["48"], "dentition": "adult"}, "conceptId": "marker.missing", "attributes": {"markerId": "missing"}}, {"id": "marker:18:extraction", "kind": "procedure", "status": "planned", "target": {"scope": "tooth", "teeth": ["18"], "dentition": "adult"}, "conceptId": "marker.extraction", "attributes": {"markerId": "extraction"}}, {"id": "marker:11:crown", "kind": "prosthesis", "status": "existing", "target": {"scope": "region", "teeth": ["11"], "region": "crown", "dentition": "adult"}, "conceptId": "marker.crown", "attributes": {"markerId": "crown"}}, {"id": "marker:21:crown", "kind": "prosthesis", "status": "existing", "target": {"scope": "region", "teeth": ["21"], "region": "crown", "dentition": "adult"}, "conceptId": "marker.crown", "attributes": {"markerId": "crown"}}], "version": 2, "generalAssessment": {"both": {"gingiva": "localized", "calculus": "light"}, "lower": {"crowding": "mild"}, "notes": {"both": "", "lower": "", "upper": ""}, "upper": {}}}	1	user-owner	2026-12-31 03:56:55.528	2026-12-31 04:04:33.465	{"entries": [{"id": "surface:36:O", "kind": "condition", "status": "observed", "target": {"scope": "surface", "teeth": ["36"], "surface": "O", "dentition": "adult"}, "conceptId": "caries", "attributes": {"conditionId": "caries"}}, {"id": "surface:36:D", "kind": "condition", "status": "observed", "target": {"scope": "surface", "teeth": ["36"], "surface": "D", "dentition": "adult"}, "conceptId": "caries", "attributes": {"conditionId": "caries"}}, {"id": "surface:16:O", "kind": "restoration", "status": "existing", "target": {"scope": "surface", "teeth": ["16"], "surface": "O", "dentition": "adult"}, "conceptId": "restoration", "attributes": {"conditionId": "existing"}}, {"id": "marker:46:rootCanal", "kind": "procedure", "status": "existing", "target": {"scope": "region", "teeth": ["46"], "region": "root", "dentition": "adult"}, "conceptId": "marker.rootCanal", "attributes": {"markerId": "rootCanal"}}, {"id": "marker:28:missing", "kind": "condition", "status": "observed", "target": {"scope": "tooth", "teeth": ["28"], "dentition": "adult"}, "conceptId": "marker.missing", "attributes": {"markerId": "missing"}}, {"id": "marker:38:missing", "kind": "condition", "status": "observed", "target": {"scope": "tooth", "teeth": ["38"], "dentition": "adult"}, "conceptId": "marker.missing", "attributes": {"markerId": "missing"}}, {"id": "marker:48:missing", "kind": "condition", "status": "observed", "target": {"scope": "tooth", "teeth": ["48"], "dentition": "adult"}, "conceptId": "marker.missing", "attributes": {"markerId": "missing"}}, {"id": "marker:18:extraction", "kind": "procedure", "status": "planned", "target": {"scope": "tooth", "teeth": ["18"], "dentition": "adult"}, "conceptId": "marker.extraction", "attributes": {"markerId": "extraction"}}, {"id": "marker:11:crown", "kind": "prosthesis", "status": "existing", "target": {"scope": "region", "teeth": ["11"], "region": "crown", "dentition": "adult"}, "conceptId": "marker.crown", "attributes": {"markerId": "crown"}}, {"id": "marker:21:crown", "kind": "prosthesis", "status": "existing", "target": {"scope": "region", "teeth": ["21"], "region": "crown", "dentition": "adult"}, "conceptId": "marker.crown", "attributes": {"markerId": "crown"}}], "version": 2, "generalAssessment": {"both": {"gingiva": "localized", "calculus": "light"}, "lower": {"crowding": "mild"}, "notes": {"both": "", "lower": "", "upper": ""}, "upper": {}}}	\N	11	0	2026-12-31 04:04:33.465	\N	2026-12-31 03:56:55.528
\.
COPY public."Payment" (id, "invoiceId", amount, method, reference, "paidAt") FROM stdin;
seed-payment-invoice-2297	invoice-2297	1500000.00	seed:opening_balance	SEED-INV-2297	2026-12-25 20:10:28.782
seed-payment-invoice-2275	invoice-2275	850000.00	seed:opening_balance	SEED-INV-2275	2026-12-25 20:10:28.801
\.
COPY public."PaymentPlan" (id, "organizationId", "clinicId", "patientId", "createdById", "planNo", status, "totalAmount", note, "createdAt", "updatedAt") FROM stdin;
\.
COPY public."PaymentPlanInstallment" (id, "paymentPlanId", sequence, amount, "dueAt", status, "paidAt", "notificationId", "createdAt", "updatedAt") FROM stdin;
\.
COPY public."PayrollPolicy" (id, "organizationId", "clinicId", "scopeKey", name, "includeBaseSalary", "standardWorkdays", "taxPercent", "insurancePercent", "otherDeductionAmount", active, "createdAt", "updatedAt", "roleOverrides", "staffOverrides") FROM stdin;
\.
COPY public."PostComment" (id, "postId", "authorId", body, "createdAt") FROM stdin;
comment-implant-review	post-implant-handoff	user-hygienist	I can review the CBCT queue before lunch and mark the urgent cases.	2026-12-25 20:10:28.829
comment-consent-rollout	post-consent-rollout	user-owner	Please pin this for the first week and check audit logs daily.	2026-12-25 20:10:28.831
\.
COPY public."Prescription" (id, "organizationId", "clinicId", "patientId", "prescriberId", "prescriptionNo", status, diagnosis, notes, "signedAt", "printedAt", "cancelledAt", "createdAt", "updatedAt") FROM stdin;
\.
COPY public."PrescriptionItem" (id, "prescriptionId", "medicationId", "drugName", strength, sig, quantity, refills, "durationDays", instructions) FROM stdin;
\.
COPY public."PrescriptionTemplate" (id, "organizationId", "clinicId", "createdById", code, name, diagnosis, instructions, active, "createdAt", "updatedAt") FROM stdin;
\.
COPY public."PrescriptionTemplateItem" (id, "templateId", "medicationId", "drugName", sig, quantity, refills, "durationDays", instructions) FROM stdin;
\.
COPY public."PurchaseOrder" (id, "organizationId", "clinicId", "supplierId", "poNo", status, "orderedAt", "expectedAt", "receivedAt", "totalAmount", "createdAt", "updatedAt") FROM stdin;
cmy3fdgro0090ls7d62sh3w94	org_nhavista	hcm-q1	cmy3fdg3x000jls7d5wwoec6l	PO-pilot-ops-2026-05	PARTIAL	2026-12-20 20:10:30.563	2026-12-28 20:10:30.563	\N	5250000.00	2026-12-25 20:10:30.564	2026-12-25 20:10:30.583
\.
COPY public."PurchaseOrderLine" (id, "purchaseOrderId", "itemId", quantity, "unitCost", "receivedQuantity", "createdAt", "updatedAt") FROM stdin;
cmy3fdgrq0091ls7d4xq3nxsz	cmy3fdgro0090ls7d62sh3w94	cmy3fdg4c000lls7d1fppi28c	20.00	95000.00	8.00	2026-12-25 20:10:30.566	2026-12-25 20:10:30.566
cmy3fdgru0092ls7dz7ty8nlb	cmy3fdgro0090ls7d62sh3w94	cmy3fdg4w000nls7dvutkkjkw	30.00	42000.00	10.00	2026-12-25 20:10:30.57	2026-12-25 20:10:30.57
cmy3fdgrw0093ls7dd9k06638	cmy3fdgro0090ls7d62sh3w94	cmy3fdg9h0016ls7dh9snfzyi	100.00	8500.00	40.00	2026-12-25 20:10:30.572	2026-12-25 20:10:30.572
cmy3fdgs50094ls7dikujeats	cmy3fdgro0090ls7d62sh3w94	cmy3fdg63000tls7dvsxymiuu	20.00	62000.00	6.00	2026-12-25 20:10:30.581	2026-12-25 20:10:30.581
\.
COPY public."Receipt" (id, "organizationId", "clinicId", "patientId", "receiptNo", amount, "allocatedAmount", "unallocatedAmount", method, reference, note, "receivedAt", "createdAt", "updatedAt", "requestKey") FROM stdin;
seed-receipt-invoice-2297	org_nhavista	hcm-q1	patient-minh-anh	SEED-INV-2297	1500000.00	1500000.00	0.00	seed:opening_balance	\N	Synthetic fixture collection; not evidence of an external cash transfer.	2026-12-25 20:10:28.775	2026-12-25 20:10:28.775	2026-12-25 20:10:28.775	\N
seed-receipt-invoice-2275	org_nhavista	dn-haichau	patient-gia-han	SEED-INV-2275	850000.00	850000.00	0.00	seed:opening_balance	\N	Synthetic fixture collection; not evidence of an external cash transfer.	2026-12-25 20:10:28.794	2026-12-25 20:10:28.794	2026-12-25 20:10:28.794	\N
rct_a882a17bffc47cb28a0cb54aaea00532	org_nhavista	hcm-q1	patient-bao-chau	RCT-2026-001003	2200000.00	2200000.00	0.00	card	\N	Service collection without invoice	2026-12-31 03:56:55.128	2026-12-31 03:56:55.128	2026-12-31 03:56:55.128	\N
rct_20d8125b199b9ae471157d631ff4f29c	org_nhavista	hcm-q1	patient-bao-chau	RCT-2026-001004	1000000.00	1000000.00	0.00	bank_transfer	\N	Service collection without invoice	2026-12-31 03:56:55.171	2026-12-31 03:56:55.171	2026-12-31 03:56:55.171	\N
rct_c7139e32ef58013a621f8bcecf66ca8b	org_nhavista	hcm-q1	patient-bao-chau	RCT-2026-001005	8000000.00	8000000.00	0.00	bank_transfer	\N	Service collection without invoice	2026-12-31 03:56:55.206	2026-12-31 03:56:55.206	2026-12-31 03:56:55.206	\N
rct_ef0ece1ea09dfa8c5d1de369546b441b	org_nhavista	hcm-q1	patient-bao-chau	RCT-2026-001006	8000000.00	8000000.00	0.00	cash	\N	Service collection without invoice	2026-12-31 03:56:55.231	2026-12-31 03:56:55.231	2026-12-31 03:56:55.231	\N
rct_03e814fc0bfd4d7b5504f162cf1ddb6d	org_nhavista	hcm-q1	patient-quoc-bao	RCT-2026-001007	1000000.00	1000000.00	0.00	bank_transfer	\N	Service collection without invoice	2026-12-31 03:56:55.271	2026-12-31 03:56:55.271	2026-12-31 03:56:55.271	\N
rct_60c7c6718ab257f4817774c9deb88c40	org_nhavista	hcm-q1	patient-quoc-bao	RCT-2026-001008	18000000.00	3500000.00	14500000.00	cash	\N	Service collection without invoice	2026-12-31 03:56:55.306	2026-12-31 03:56:55.306	2026-12-31 03:56:55.306	\N
rct_1b79b15e8c8ec3beb71c3c953bc8ca20	org_nhavista	hcm-q1	demo-vinh	RCT-2026-001009	9000000.00	3500000.00	5500000.00	bank_transfer	\N	Service collection without invoice	2026-12-31 03:56:55.341	2026-12-31 03:56:55.341	2026-12-31 03:56:55.341	\N
rct_8cdcc215ef40c1809f38326859de6faa	org_nhavista	hcm-q1	patient-minh-anh	RCT-2026-001010	1000000.00	1000000.00	0.00	card	\N	Service collection without invoice	2026-12-31 03:56:55.412	2026-12-31 03:56:55.412	2026-12-31 03:56:55.412	\N
rct_c08c0d79995678bed8e9cd533eed7a20	org_nhavista	hcm-q1	demo-duyen	RCT-2026-001011	15000000.00	450000.00	14550000.00	card	\N	Service collection without invoice	2026-12-31 03:56:55.438	2026-12-31 03:56:55.438	2026-12-31 03:56:55.438	\N
rct_bd0d65d1ba9ada32e530a0a31855b028	org_nhavista	hcm-q1	demo-phuong	RCT-2026-001012	1400000.00	1400000.00	0.00	card	\N	Service collection without invoice	2026-12-31 03:56:55.477	2026-12-31 03:56:55.477	2026-12-31 03:56:55.477	\N
rct_1f80072b476f8294e3c5c69d7da4a138	org_nhavista	hcm-q1	demo-phuong	RCT-2026-001013	1400000.00	1400000.00	0.00	cash	\N	Service collection without invoice	2026-12-31 03:56:55.504	2026-12-31 03:56:55.504	2026-12-31 03:56:55.504	\N
\.
COPY public."ReceiptAllocation" (id, "organizationId", "clinicId", "patientId", "receiptId", "invoiceId", "invoiceItemId", "treatmentServiceId", amount, note, "createdAt", "updatedAt") FROM stdin;
seed-allocation-invoice-2297	org_nhavista	hcm-q1	patient-minh-anh	seed-receipt-invoice-2297	invoice-2297	\N	\N	1500000.00	\N	2026-12-25 20:10:28.78	2026-12-25 20:10:28.78
seed-allocation-invoice-2275	org_nhavista	dn-haichau	patient-gia-han	seed-receipt-invoice-2275	invoice-2275	\N	\N	850000.00	\N	2026-12-25 20:10:28.795	2026-12-25 20:10:28.795
ral_717efcfa486abf6c665f58970aa66401	org_nhavista	hcm-q1	patient-bao-chau	rct_a882a17bffc47cb28a0cb54aaea00532	\N	\N	tsvc_e7ed814ee09bf77858ceae0185112bce	2200000.00	Collected for service	2026-12-31 03:56:55.128	2026-12-31 03:56:55.128
ral_90d7e49015d3d1aeeeacfab49bfe4a39	org_nhavista	hcm-q1	patient-bao-chau	rct_20d8125b199b9ae471157d631ff4f29c	\N	\N	tsvc_dc3c7074f9f02bda75d5bcea4cd931fa	1000000.00	Collected for service	2026-12-31 03:56:55.171	2026-12-31 03:56:55.171
ral_bfbd2bc71f9ad43745178d91c5763e16	org_nhavista	hcm-q1	patient-bao-chau	rct_c7139e32ef58013a621f8bcecf66ca8b	\N	\N	tsvc_724cd924aec3a74201fb7d5b20e23aa9	8000000.00	Collected for service	2026-12-31 03:56:55.206	2026-12-31 03:56:55.206
ral_e5d8c71c529e42b28c01e579869dd284	org_nhavista	hcm-q1	patient-bao-chau	rct_ef0ece1ea09dfa8c5d1de369546b441b	\N	\N	tsvc_ed1dfa13a0f66bb836e276f777dc4ddc	8000000.00	Collected for service	2026-12-31 03:56:55.231	2026-12-31 03:56:55.231
ral_f30d2cde6cd61fed567aea4384186a80	org_nhavista	hcm-q1	patient-quoc-bao	rct_03e814fc0bfd4d7b5504f162cf1ddb6d	\N	\N	tsvc_5047a01e2e0b64ca82a6adfc3395c6c8	1000000.00	Collected for service	2026-12-31 03:56:55.271	2026-12-31 03:56:55.271
ral_fa10d8958f0cc154aff1af9fe88a4fab	org_nhavista	hcm-q1	patient-quoc-bao	rct_60c7c6718ab257f4817774c9deb88c40	\N	\N	tsvc_24f090aa5ff473c9a6344a105a51315d	3500000.00	Collected for service	2026-12-31 03:56:55.306	2026-12-31 03:56:55.306
ral_e1108273e3d5365e5f3f0d06b1821b16	org_nhavista	hcm-q1	demo-vinh	rct_1b79b15e8c8ec3beb71c3c953bc8ca20	\N	\N	tsvc_84d61441630d2a11ef3ec8ce54609b65	3500000.00	Collected for service	2026-12-31 03:56:55.341	2026-12-31 03:56:55.341
ral_f084ecdfcf496c8b63af9c5952400be4	org_nhavista	hcm-q1	patient-minh-anh	rct_8cdcc215ef40c1809f38326859de6faa	\N	\N	tsvc_9bbb89bb44319291efd1d5d5a01c3df0	1000000.00	Collected for service	2026-12-31 03:56:55.412	2026-12-31 03:56:55.412
ral_df310872976425474c633359b9013302	org_nhavista	hcm-q1	demo-duyen	rct_c08c0d79995678bed8e9cd533eed7a20	\N	\N	tsvc_c69427e0384ba81d1d8b6336f71a367e	450000.00	Collected for service	2026-12-31 03:56:55.438	2026-12-31 03:56:55.438
ral_048b3834c1505db9e6efe06d44009597	org_nhavista	hcm-q1	demo-phuong	rct_bd0d65d1ba9ada32e530a0a31855b028	\N	\N	tsvc_285f5212ea77c9a94455de689286c295	1400000.00	Collected for service	2026-12-31 03:56:55.477	2026-12-31 03:56:55.477
ral_8d431f05620d47f6964cc918fad14407	org_nhavista	hcm-q1	demo-phuong	rct_1f80072b476f8294e3c5c69d7da4a138	\N	\N	tsvc_d5c89d364e66e47849c6f60ed37c8b4f	1400000.00	Collected for service	2026-12-31 03:56:55.504	2026-12-31 03:56:55.504
\.
COPY public."SecurityRateLimitBucket" ("keyHash", count, "resetAt", "createdAt", "updatedAt") FROM stdin;
\.
COPY public."ServiceCompensationPoolRule" (id, "ruleId", pool, "percentOfService", "createdAt", "updatedAt") FROM stdin;
\.
COPY public."ServiceCompensationShare" (id, "poolRuleId", role, "sharePercent", "fallbackRole", required, "createdAt", "updatedAt") FROM stdin;
\.
COPY public."ServiceMaterial" (id, "organizationId", "serviceId", "inventoryItemId", "itemCode", name, quantity, unit, required, note, "createdAt", "updatedAt") FROM stdin;
cmy3fdgpm0085ls7dwkodu8x0	org_nhavista	cmy3fdgki0055ls7dk5j37cgz	cmy3fdggi0036ls7dprexmh13	AIRFLOW-POWDER	Bột Airflow prophylaxis	1.00	gói	t	Định mức vật tư mẫu	2026-12-25 20:10:30.49	2026-12-25 20:10:30.49
cmy3fdgpp0086ls7dsszw4dq4	org_nhavista	cmy3fdgki0055ls7dk5j37cgz	cmy3fdggg0035ls7dzlxff9kq	PROPHY-CUP	Chổi/cup đánh bóng	0.05	hộp	t	Định mức vật tư mẫu	2026-12-25 20:10:30.493	2026-12-25 20:10:30.493
cmy3fdgpq0087ls7dvslme5zi	org_nhavista	cmy3fdgki0055ls7dk5j37cgz	cmy3fdg5c000pls7dzr8jry3p	BIB-PATIENT	Yếm nha khoa chống thấm	1.00	cái	t	Định mức vật tư mẫu	2026-12-25 20:10:30.494	2026-12-25 20:10:30.494
cmy3fdgpv0088ls7d0p4dy7fw	org_nhavista	cmy3fdgmx006hls7dvlhrrki2	cmy3fdghn003vls7d0bvr9h6o	SURG-GUIDE-SLEEVE	Sleeve máng hướng dẫn implant	1.00	bộ	t	Định mức vật tư mẫu	2026-12-25 20:10:30.499	2026-12-25 20:10:30.499
cmy3fdgpw0089ls7dsadb0jr2	org_nhavista	cmy3fdgmx006hls7dvlhrrki2	cmy3fdghe003mls7d6ralci4w	IMPLANT-DRAPE	Bộ phủ phẫu thuật implant	1.00	bộ	t	Định mức vật tư mẫu	2026-12-25 20:10:30.5	2026-12-25 20:10:30.5
cmy3fdgpz008als7dfle73c0n	org_nhavista	cmy3fdgo5007bls7dqsjmzl06	cmy3fdgi4003zls7dj6oln3ro	ORTHO-WIRE	Dây cung chỉnh nha	0.15	bộ	t	Định mức vật tư mẫu	2026-12-25 20:10:30.503	2026-12-25 20:10:30.503
cmy3fdgq0008bls7d9me3n982	org_nhavista	cmy3fdgo5007bls7dqsjmzl06	cmy3fdgi50040ls7dowvazsv2	ORTHO-ELASTIC	Thun chỉnh nha	0.20	gói	t	Định mức vật tư mẫu	2026-12-25 20:10:30.504	2026-12-25 20:10:30.504
\.
COPY public."ServiceMedication" (id, "organizationId", "serviceId", "medicationId", "drugName", timing, instructions, required, "createdAt", "updatedAt") FROM stdin;
\.
COPY public."ServicePrice" (id, "organizationId", "clinicId", "serviceId", price, currency, version, "effectiveFrom", "effectiveTo", active, note, "createdAt", "updatedAt") FROM stdin;
cmy3fdgir0046ls7djun4m2ic	org_nhavista	\N	cmy3fdgio0045ls7dgj10huon	600000.00	VND	pilot-ops-2026-05	2026-12-25 20:10:30.243	\N	t	Giá mẫu phục vụ pilot	2026-12-25 20:10:30.243	2026-12-25 20:10:30.243
cmy3fdgj6004cls7dx8cbcoho	org_nhavista	\N	cmy3fdgj2004bls7dg71bynoa	250000.00	VND	pilot-ops-2026-05	2026-12-25 20:10:30.258	\N	t	Giá mẫu phục vụ pilot	2026-12-25 20:10:30.258	2026-12-25 20:10:30.258
cmy3fdgjp004ils7ds2ajoxxf	org_nhavista	\N	cmy3fdgjk004hls7d4aoqx8g9	600000.00	VND	pilot-ops-2026-05	2026-12-25 20:10:30.277	\N	t	Giá mẫu phục vụ pilot	2026-12-25 20:10:30.277	2026-12-25 20:10:30.277
cmy3fdgk6004uls7dufgiyghq	org_nhavista	\N	cmy3fdgk4004tls7dmiv27mf8	2500000.00	VND	pilot-ops-2026-05	2026-12-25 20:10:30.294	\N	t	Giá mẫu phục vụ pilot	2026-12-25 20:10:30.294	2026-12-25 20:10:30.294
cmy3fdgke0050ls7d2o19jcev	org_nhavista	\N	cmy3fdgkd004zls7dcmctg8kb	3000000.00	VND	pilot-ops-2026-05	2026-12-25 20:10:30.302	\N	t	Giá mẫu phục vụ pilot	2026-12-25 20:10:30.302	2026-12-25 20:10:30.302
cmy3fdgkk0056ls7dq7t4hhvy	org_nhavista	\N	cmy3fdgki0055ls7dk5j37cgz	850000.00	VND	pilot-ops-2026-05	2026-12-25 20:10:30.308	\N	t	Giá mẫu phục vụ pilot	2026-12-25 20:10:30.308	2026-12-25 20:10:30.308
cmy3fdgkp005cls7dk7373y11	org_nhavista	\N	cmy3fdgko005bls7dfaujszv4	1800000.00	VND	pilot-ops-2026-05	2026-12-25 20:10:30.313	\N	t	Giá mẫu phục vụ pilot	2026-12-25 20:10:30.313	2026-12-25 20:10:30.313
cmy3fdgkx005ils7d1unrg5g1	org_nhavista	\N	cmy3fdgkw005hls7dbdzki515	2800000.00	VND	pilot-ops-2026-05	2026-12-25 20:10:30.321	\N	t	Giá mẫu phục vụ pilot	2026-12-25 20:10:30.321	2026-12-25 20:10:30.321
cmy3fdgl6005ols7d6d0q3bjr	org_nhavista	\N	cmy3fdgl5005nls7d222fj4te	900000.00	VND	pilot-ops-2026-05	2026-12-25 20:10:30.33	\N	t	Giá mẫu phục vụ pilot	2026-12-25 20:10:30.33	2026-12-25 20:10:30.33
cmy3fdglf005uls7dxcpz4om9	org_nhavista	\N	cmy3fdgle005tls7dsz0vjd2p	2800000.00	VND	pilot-ops-2026-05	2026-12-25 20:10:30.339	\N	t	Giá mẫu phục vụ pilot	2026-12-25 20:10:30.339	2026-12-25 20:10:30.339
cmy3fdgm80066ls7dkctfjywx	org_nhavista	\N	cmy3fdgm50065ls7d1qcszjrh	6500000.00	VND	pilot-ops-2026-05	2026-12-25 20:10:30.368	\N	t	Giá mẫu phục vụ pilot	2026-12-25 20:10:30.368	2026-12-25 20:10:30.368
cmy3fdgmj006cls7d8eq9h9zs	org_nhavista	\N	cmy3fdgmh006bls7dk549dqzb	8500000.00	VND	pilot-ops-2026-05	2026-12-25 20:10:30.379	\N	t	Giá mẫu phục vụ pilot	2026-12-25 20:10:30.379	2026-12-25 20:10:30.379
cmy3fdgn7006ols7d1bnekgj2	org_nhavista	\N	cmy3fdgn6006nls7d5wdz5b2r	180000000.00	VND	pilot-ops-2026-05	2026-12-25 20:10:30.403	\N	t	Giá mẫu phục vụ pilot	2026-12-25 20:10:30.403	2026-12-25 20:10:30.403
cmy3fdgns0070ls7ded5ibisv	org_nhavista	\N	cmy3fdgnm006zls7d0uqqnar9	1800000.00	VND	pilot-ops-2026-05	2026-12-25 20:10:30.424	\N	t	Giá mẫu phục vụ pilot	2026-12-25 20:10:30.424	2026-12-25 20:10:30.424
cmy3fdgnw0076ls7dowib2ek6	org_nhavista	\N	cmy3fdgnv0075ls7dsycfreig	2500000.00	VND	pilot-ops-2026-05	2026-12-25 20:10:30.428	\N	t	Giá mẫu phục vụ pilot	2026-12-25 20:10:30.428	2026-12-25 20:10:30.428
cmy3fdgo6007cls7dungn9oxi	org_nhavista	\N	cmy3fdgo5007bls7dqsjmzl06	500000.00	VND	pilot-ops-2026-05	2026-12-25 20:10:30.438	\N	t	Giá mẫu phục vụ pilot	2026-12-25 20:10:30.438	2026-12-25 20:10:30.438
cmy3fdgoi007ils7digwbt65g	org_nhavista	\N	cmy3fdgog007hls7d3zdodc87	1800000.00	VND	pilot-ops-2026-05	2026-12-25 20:10:30.45	\N	t	Giá mẫu phục vụ pilot	2026-12-25 20:10:30.45	2026-12-25 20:10:30.45
cmy3fdgor007ols7d05jaeskx	org_nhavista	\N	cmy3fdgop007nls7dozw4x463	200000.00	VND	pilot-ops-2026-05	2026-12-25 20:10:30.459	\N	t	Giá mẫu phục vụ pilot	2026-12-25 20:10:30.459	2026-12-25 20:10:30.459
cmy3fdgni006uls7dhd9fpgyi	org_nhavista	\N	cmy3fdgnh006tls7dzx07hwwm	1500000.00	VND	pilot-ops-2026-05	2026-12-25 20:10:30.414	\N	t	Giá mẫu phục vụ pilot	2026-12-25 20:10:30.414	2026-12-31 03:56:55.082
cmy3fdgp0007uls7d9ifybxnx	org_nhavista	\N	cmy3fdgoz007tls7da35l0arw	450000.00	VND	pilot-ops-2026-05	2026-12-25 20:10:30.468	\N	t	Giá mẫu phục vụ pilot	2026-12-25 20:10:30.468	2026-12-31 03:56:55.085
cmy3fdgpb0080ls7dlwgkdu05	org_nhavista	\N	cmy3fdgpa007zls7du3wbhe8c	2200000.00	VND	pilot-ops-2026-05	2026-12-25 20:10:30.479	\N	t	Giá mẫu phục vụ pilot	2026-12-25 20:10:30.479	2026-12-31 03:56:55.088
cmy3fdgmy006ils7dh2l2t1a5	org_nhavista	\N	cmy3fdgmx006hls7dvlhrrki2	18000000.00	VND	pilot-ops-2026-05	2026-12-25 20:10:30.394	\N	t	Giá mẫu phục vụ pilot	2026-12-25 20:10:30.394	2026-12-31 03:56:55.09
cmy3fdgjz004ols7dxrl123zw	org_nhavista	\N	cmy3fdgjx004nls7d876l6wzz	25000000.00	VND	pilot-ops-2026-05	2026-12-25 20:10:30.287	\N	t	Giá mẫu phục vụ pilot	2026-12-25 20:10:30.287	2026-12-31 03:56:55.093
cmy3fdgls0060ls7dkwoj6q2y	org_nhavista	\N	cmy3fdglj005zls7do6rld5s3	8000000.00	VND	pilot-ops-2026-05	2026-12-25 20:10:30.352	\N	t	Giá mẫu phục vụ pilot	2026-12-25 20:10:30.352	2026-12-31 03:56:55.095
\.
COPY public."ServiceStep" (id, "organizationId", "serviceId", sequence, name, description, "expectedMinutes", "defaultProgress", "roleHint", required, "createdAt", "updatedAt") FROM stdin;
cmy3fdgiv0047ls7dhwfow7kd	org_nhavista	cmy3fdgio0045ls7dgj10huon	1	Tư vấn và xác nhận chỉ định	\N	15	20	\N	t	2026-12-25 20:10:30.247	2026-12-25 20:10:30.247
cmy3fdgiw0048ls7d25i405kt	org_nhavista	cmy3fdgio0045ls7dgj10huon	2	Chuẩn bị hồ sơ, vật tư và khu vực điều trị	\N	10	35	\N	t	2026-12-25 20:10:30.248	2026-12-25 20:10:30.248
cmy3fdgiz0049ls7dk1hdjuni	org_nhavista	cmy3fdgio0045ls7dgj10huon	3	Thực hiện điều trị	\N	45	75	\N	t	2026-12-25 20:10:30.251	2026-12-25 20:10:30.251
cmy3fdgj0004als7djb2srsyy	org_nhavista	cmy3fdgio0045ls7dgj10huon	4	Kiểm tra, dặn dò và đặt lịch tái khám	\N	15	100	\N	t	2026-12-25 20:10:30.252	2026-12-25 20:10:30.252
cmy3fdgj7004dls7d24zn4pmz	org_nhavista	cmy3fdgj2004bls7dg71bynoa	1	Tư vấn và xác nhận chỉ định	\N	15	20	\N	t	2026-12-25 20:10:30.259	2026-12-25 20:10:30.259
cmy3fdgj8004els7drl4lu8f1	org_nhavista	cmy3fdgj2004bls7dg71bynoa	2	Chuẩn bị hồ sơ, vật tư và khu vực điều trị	\N	10	35	\N	t	2026-12-25 20:10:30.26	2026-12-25 20:10:30.26
cmy3fdgjc004fls7d8hkmx4le	org_nhavista	cmy3fdgj2004bls7dg71bynoa	3	Thực hiện điều trị	\N	45	75	\N	t	2026-12-25 20:10:30.264	2026-12-25 20:10:30.264
cmy3fdgjc004gls7d8acky2tu	org_nhavista	cmy3fdgj2004bls7dg71bynoa	4	Kiểm tra, dặn dò và đặt lịch tái khám	\N	15	100	\N	t	2026-12-25 20:10:30.264	2026-12-25 20:10:30.264
cmy3fdgjp004jls7d42gdfkx3	org_nhavista	cmy3fdgjk004hls7d4aoqx8g9	1	Tư vấn và xác nhận chỉ định	\N	15	20	\N	t	2026-12-25 20:10:30.277	2026-12-25 20:10:30.277
cmy3fdgju004kls7d20volave	org_nhavista	cmy3fdgjk004hls7d4aoqx8g9	2	Chuẩn bị hồ sơ, vật tư và khu vực điều trị	\N	10	35	\N	t	2026-12-25 20:10:30.282	2026-12-25 20:10:30.282
cmy3fdgjv004lls7dybepwfez	org_nhavista	cmy3fdgjk004hls7d4aoqx8g9	3	Thực hiện điều trị	\N	45	75	\N	t	2026-12-25 20:10:30.283	2026-12-25 20:10:30.283
cmy3fdgjv004mls7danlcdk6a	org_nhavista	cmy3fdgjk004hls7d4aoqx8g9	4	Kiểm tra, dặn dò và đặt lịch tái khám	\N	15	100	\N	t	2026-12-25 20:10:30.283	2026-12-25 20:10:30.283
cmy3fdgjz004pls7didvlyh1v	org_nhavista	cmy3fdgjx004nls7d876l6wzz	1	Tư vấn và xác nhận chỉ định	\N	15	20	\N	t	2026-12-25 20:10:30.287	2026-12-25 20:10:30.287
cmy3fdgk0004qls7dkhtf7rtf	org_nhavista	cmy3fdgjx004nls7d876l6wzz	2	Chuẩn bị hồ sơ, vật tư và khu vực điều trị	\N	10	35	\N	t	2026-12-25 20:10:30.288	2026-12-25 20:10:30.288
cmy3fdgk2004rls7d9j3cscf7	org_nhavista	cmy3fdgjx004nls7d876l6wzz	3	Thực hiện điều trị	\N	45	75	\N	t	2026-12-25 20:10:30.29	2026-12-25 20:10:30.29
cmy3fdgk3004sls7d8y5rw665	org_nhavista	cmy3fdgjx004nls7d876l6wzz	4	Kiểm tra, dặn dò và đặt lịch tái khám	\N	15	100	\N	t	2026-12-25 20:10:30.291	2026-12-25 20:10:30.291
cmy3fdgk6004vls7dxspcv571	org_nhavista	cmy3fdgk4004tls7dmiv27mf8	1	Tư vấn và xác nhận chỉ định	\N	15	20	\N	t	2026-12-25 20:10:30.294	2026-12-25 20:10:30.294
cmy3fdgk7004wls7dm8m94vpk	org_nhavista	cmy3fdgk4004tls7dmiv27mf8	2	Chuẩn bị hồ sơ, vật tư và khu vực điều trị	\N	10	35	\N	t	2026-12-25 20:10:30.295	2026-12-25 20:10:30.295
cmy3fdgk8004xls7d276j8ih0	org_nhavista	cmy3fdgk4004tls7dmiv27mf8	3	Thực hiện điều trị	\N	45	75	\N	t	2026-12-25 20:10:30.296	2026-12-25 20:10:30.296
cmy3fdgk8004yls7dssyhcbsl	org_nhavista	cmy3fdgk4004tls7dmiv27mf8	4	Kiểm tra, dặn dò và đặt lịch tái khám	\N	15	100	\N	t	2026-12-25 20:10:30.296	2026-12-25 20:10:30.296
cmy3fdgkf0051ls7d6qg8s5x4	org_nhavista	cmy3fdgkd004zls7dcmctg8kb	1	Tư vấn và xác nhận chỉ định	\N	15	20	\N	t	2026-12-25 20:10:30.303	2026-12-25 20:10:30.303
cmy3fdgkg0052ls7dtejbgeoo	org_nhavista	cmy3fdgkd004zls7dcmctg8kb	2	Chuẩn bị hồ sơ, vật tư và khu vực điều trị	\N	10	35	\N	t	2026-12-25 20:10:30.304	2026-12-25 20:10:30.304
cmy3fdgkg0053ls7dvzn8buz5	org_nhavista	cmy3fdgkd004zls7dcmctg8kb	3	Thực hiện điều trị	\N	45	75	\N	t	2026-12-25 20:10:30.304	2026-12-25 20:10:30.304
cmy3fdgkh0054ls7d2aujwtfs	org_nhavista	cmy3fdgkd004zls7dcmctg8kb	4	Kiểm tra, dặn dò và đặt lịch tái khám	\N	15	100	\N	t	2026-12-25 20:10:30.305	2026-12-25 20:10:30.305
cmy3fdgkk0057ls7dy87365zz	org_nhavista	cmy3fdgki0055ls7dk5j37cgz	1	Tư vấn và xác nhận chỉ định	\N	15	20	\N	t	2026-12-25 20:10:30.308	2026-12-25 20:10:30.308
cmy3fdgkl0058ls7dt0a4pry8	org_nhavista	cmy3fdgki0055ls7dk5j37cgz	2	Chuẩn bị hồ sơ, vật tư và khu vực điều trị	\N	10	35	\N	t	2026-12-25 20:10:30.309	2026-12-25 20:10:30.309
cmy3fdgkl0059ls7dlph23ew3	org_nhavista	cmy3fdgki0055ls7dk5j37cgz	3	Thực hiện điều trị	\N	45	75	\N	t	2026-12-25 20:10:30.31	2026-12-25 20:10:30.31
cmy3fdgkm005als7dx98ef2fx	org_nhavista	cmy3fdgki0055ls7dk5j37cgz	4	Kiểm tra, dặn dò và đặt lịch tái khám	\N	15	100	\N	t	2026-12-25 20:10:30.31	2026-12-25 20:10:30.31
cmy3fdgkp005dls7drp46kbtt	org_nhavista	cmy3fdgko005bls7dfaujszv4	1	Tư vấn và xác nhận chỉ định	\N	15	20	\N	t	2026-12-25 20:10:30.313	2026-12-25 20:10:30.313
cmy3fdgkq005els7d884bzcbo	org_nhavista	cmy3fdgko005bls7dfaujszv4	2	Chuẩn bị hồ sơ, vật tư và khu vực điều trị	\N	10	35	\N	t	2026-12-25 20:10:30.314	2026-12-25 20:10:30.314
cmy3fdgkr005fls7dnwxqai5n	org_nhavista	cmy3fdgko005bls7dfaujszv4	3	Thực hiện điều trị	\N	45	75	\N	t	2026-12-25 20:10:30.315	2026-12-25 20:10:30.315
cmy3fdgkr005gls7dvsnzer7q	org_nhavista	cmy3fdgko005bls7dfaujszv4	4	Kiểm tra, dặn dò và đặt lịch tái khám	\N	15	100	\N	t	2026-12-25 20:10:30.315	2026-12-25 20:10:30.315
cmy3fdgky005jls7delouq7jf	org_nhavista	cmy3fdgkw005hls7dbdzki515	1	Tư vấn và xác nhận chỉ định	\N	15	20	\N	t	2026-12-25 20:10:30.322	2026-12-25 20:10:30.322
cmy3fdgkz005kls7dbcqb48af	org_nhavista	cmy3fdgkw005hls7dbdzki515	2	Chuẩn bị hồ sơ, vật tư và khu vực điều trị	\N	10	35	\N	t	2026-12-25 20:10:30.323	2026-12-25 20:10:30.323
cmy3fdgl0005lls7df8zeaaug	org_nhavista	cmy3fdgkw005hls7dbdzki515	3	Thực hiện điều trị	\N	45	75	\N	t	2026-12-25 20:10:30.324	2026-12-25 20:10:30.324
cmy3fdgl1005mls7dmmnrtlmy	org_nhavista	cmy3fdgkw005hls7dbdzki515	4	Kiểm tra, dặn dò và đặt lịch tái khám	\N	15	100	\N	t	2026-12-25 20:10:30.325	2026-12-25 20:10:30.325
cmy3fdglc005pls7d2tafxw0x	org_nhavista	cmy3fdgl5005nls7d222fj4te	1	Tư vấn và xác nhận chỉ định	\N	15	20	\N	t	2026-12-25 20:10:30.336	2026-12-25 20:10:30.336
cmy3fdglc005qls7d9ftjf9ip	org_nhavista	cmy3fdgl5005nls7d222fj4te	2	Chuẩn bị hồ sơ, vật tư và khu vực điều trị	\N	10	35	\N	t	2026-12-25 20:10:30.336	2026-12-25 20:10:30.336
cmy3fdgld005rls7drh693pco	org_nhavista	cmy3fdgl5005nls7d222fj4te	3	Thực hiện điều trị	\N	45	75	\N	t	2026-12-25 20:10:30.337	2026-12-25 20:10:30.337
cmy3fdgle005sls7d7bc0g68y	org_nhavista	cmy3fdgl5005nls7d222fj4te	4	Kiểm tra, dặn dò và đặt lịch tái khám	\N	15	100	\N	t	2026-12-25 20:10:30.338	2026-12-25 20:10:30.338
cmy3fdglg005vls7dgpdy35u1	org_nhavista	cmy3fdgle005tls7dsz0vjd2p	1	Tư vấn và xác nhận chỉ định	\N	15	20	\N	t	2026-12-25 20:10:30.34	2026-12-25 20:10:30.34
cmy3fdglh005wls7dala9a4sc	org_nhavista	cmy3fdgle005tls7dsz0vjd2p	2	Chuẩn bị hồ sơ, vật tư và khu vực điều trị	\N	10	35	\N	t	2026-12-25 20:10:30.341	2026-12-25 20:10:30.341
cmy3fdglh005xls7dymiojndf	org_nhavista	cmy3fdgle005tls7dsz0vjd2p	3	Thực hiện điều trị	\N	45	75	\N	t	2026-12-25 20:10:30.341	2026-12-25 20:10:30.341
cmy3fdgli005yls7drx2y2s57	org_nhavista	cmy3fdgle005tls7dsz0vjd2p	4	Kiểm tra, dặn dò và đặt lịch tái khám	\N	15	100	\N	t	2026-12-25 20:10:30.342	2026-12-25 20:10:30.342
cmy3fdglt0061ls7dhn6j3qll	org_nhavista	cmy3fdglj005zls7do6rld5s3	1	Tư vấn và xác nhận chỉ định	\N	15	20	\N	t	2026-12-25 20:10:30.353	2026-12-25 20:10:30.353
cmy3fdglt0062ls7dwtgryfi3	org_nhavista	cmy3fdglj005zls7do6rld5s3	2	Chuẩn bị hồ sơ, vật tư và khu vực điều trị	\N	10	35	\N	t	2026-12-25 20:10:30.353	2026-12-25 20:10:30.353
cmy3fdglu0063ls7ddiiayj0g	org_nhavista	cmy3fdglj005zls7do6rld5s3	3	Thực hiện điều trị	\N	45	75	\N	t	2026-12-25 20:10:30.354	2026-12-25 20:10:30.354
cmy3fdglv0064ls7dhggy9rxq	org_nhavista	cmy3fdglj005zls7do6rld5s3	4	Kiểm tra, dặn dò và đặt lịch tái khám	\N	15	100	\N	t	2026-12-25 20:10:30.355	2026-12-25 20:10:30.355
cmy3fdgm80067ls7dtx4fp7nl	org_nhavista	cmy3fdgm50065ls7d1qcszjrh	1	Tư vấn và xác nhận chỉ định	\N	15	20	\N	t	2026-12-25 20:10:30.368	2026-12-25 20:10:30.368
cmy3fdgm90068ls7dcwovsezl	org_nhavista	cmy3fdgm50065ls7d1qcszjrh	2	Chuẩn bị hồ sơ, vật tư và khu vực điều trị	\N	10	35	\N	t	2026-12-25 20:10:30.369	2026-12-25 20:10:30.369
cmy3fdgmc0069ls7d3581s9i2	org_nhavista	cmy3fdgm50065ls7d1qcszjrh	3	Thực hiện điều trị	\N	45	75	\N	t	2026-12-25 20:10:30.372	2026-12-25 20:10:30.372
cmy3fdgmg006als7d8q0cgexu	org_nhavista	cmy3fdgm50065ls7d1qcszjrh	4	Kiểm tra, dặn dò và đặt lịch tái khám	\N	15	100	\N	t	2026-12-25 20:10:30.376	2026-12-25 20:10:30.376
cmy3fdgmj006dls7djpctk1rb	org_nhavista	cmy3fdgmh006bls7dk549dqzb	1	Tư vấn và xác nhận chỉ định	\N	15	20	\N	t	2026-12-25 20:10:30.379	2026-12-25 20:10:30.379
cmy3fdgmk006els7dz4yyxwku	org_nhavista	cmy3fdgmh006bls7dk549dqzb	2	Chuẩn bị hồ sơ, vật tư và khu vực điều trị	\N	10	35	\N	t	2026-12-25 20:10:30.38	2026-12-25 20:10:30.38
cmy3fdgmo006fls7d817mgj8o	org_nhavista	cmy3fdgmh006bls7dk549dqzb	3	Thực hiện điều trị	\N	45	75	\N	t	2026-12-25 20:10:30.384	2026-12-25 20:10:30.384
cmy3fdgmv006gls7d56017lhu	org_nhavista	cmy3fdgmh006bls7dk549dqzb	4	Kiểm tra, dặn dò và đặt lịch tái khám	\N	15	100	\N	t	2026-12-25 20:10:30.391	2026-12-25 20:10:30.391
cmy3fdgmz006jls7d6y6xg66i	org_nhavista	cmy3fdgmx006hls7dvlhrrki2	1	Tư vấn và xác nhận chỉ định	\N	15	20	\N	t	2026-12-25 20:10:30.395	2026-12-25 20:10:30.395
cmy3fdgmz006kls7do910oar9	org_nhavista	cmy3fdgmx006hls7dvlhrrki2	2	Chuẩn bị hồ sơ, vật tư và khu vực điều trị	\N	10	35	\N	t	2026-12-25 20:10:30.395	2026-12-25 20:10:30.395
cmy3fdgn4006lls7d37e21qit	org_nhavista	cmy3fdgmx006hls7dvlhrrki2	3	Thực hiện điều trị	\N	45	75	\N	t	2026-12-25 20:10:30.4	2026-12-25 20:10:30.4
cmy3fdgn4006mls7dsmewzryf	org_nhavista	cmy3fdgmx006hls7dvlhrrki2	4	Kiểm tra, dặn dò và đặt lịch tái khám	\N	15	100	\N	t	2026-12-25 20:10:30.4	2026-12-25 20:10:30.4
cmy3fdgn7006pls7dqixm8o4a	org_nhavista	cmy3fdgn6006nls7d5wdz5b2r	1	Tư vấn và xác nhận chỉ định	\N	15	20	\N	t	2026-12-25 20:10:30.403	2026-12-25 20:10:30.403
cmy3fdgn8006qls7djgyq89yr	org_nhavista	cmy3fdgn6006nls7d5wdz5b2r	2	Chuẩn bị hồ sơ, vật tư và khu vực điều trị	\N	10	35	\N	t	2026-12-25 20:10:30.404	2026-12-25 20:10:30.404
cmy3fdgna006rls7ddar751e7	org_nhavista	cmy3fdgn6006nls7d5wdz5b2r	3	Thực hiện điều trị	\N	45	75	\N	t	2026-12-25 20:10:30.406	2026-12-25 20:10:30.406
cmy3fdgng006sls7d7cfpucve	org_nhavista	cmy3fdgn6006nls7d5wdz5b2r	4	Kiểm tra, dặn dò và đặt lịch tái khám	\N	15	100	\N	t	2026-12-25 20:10:30.412	2026-12-25 20:10:30.412
cmy3fdgnk006vls7dfl96fvc8	org_nhavista	cmy3fdgnh006tls7dzx07hwwm	1	Tư vấn và xác nhận chỉ định	\N	15	20	\N	t	2026-12-25 20:10:30.416	2026-12-25 20:10:30.416
cmy3fdgnk006wls7dvzkc4vzf	org_nhavista	cmy3fdgnh006tls7dzx07hwwm	2	Chuẩn bị hồ sơ, vật tư và khu vực điều trị	\N	10	35	\N	t	2026-12-25 20:10:30.416	2026-12-25 20:10:30.416
cmy3fdgnl006xls7dhnbq284o	org_nhavista	cmy3fdgnh006tls7dzx07hwwm	3	Thực hiện điều trị	\N	45	75	\N	t	2026-12-25 20:10:30.417	2026-12-25 20:10:30.417
cmy3fdgnl006yls7dvfb6bonh	org_nhavista	cmy3fdgnh006tls7dzx07hwwm	4	Kiểm tra, dặn dò và đặt lịch tái khám	\N	15	100	\N	t	2026-12-25 20:10:30.417	2026-12-25 20:10:30.417
cmy3fdgnt0071ls7dq2rnrl2v	org_nhavista	cmy3fdgnm006zls7d0uqqnar9	1	Tư vấn và xác nhận chỉ định	\N	15	20	\N	t	2026-12-25 20:10:30.425	2026-12-25 20:10:30.425
cmy3fdgnt0072ls7d2oz2gi0b	org_nhavista	cmy3fdgnm006zls7d0uqqnar9	2	Chuẩn bị hồ sơ, vật tư và khu vực điều trị	\N	10	35	\N	t	2026-12-25 20:10:30.425	2026-12-25 20:10:30.425
cmy3fdgnu0073ls7d6ofg9i8z	org_nhavista	cmy3fdgnm006zls7d0uqqnar9	3	Thực hiện điều trị	\N	45	75	\N	t	2026-12-25 20:10:30.426	2026-12-25 20:10:30.426
cmy3fdgnu0074ls7d2hgbcglm	org_nhavista	cmy3fdgnm006zls7d0uqqnar9	4	Kiểm tra, dặn dò và đặt lịch tái khám	\N	15	100	\N	t	2026-12-25 20:10:30.426	2026-12-25 20:10:30.426
cmy3fdgnw0077ls7dsu879kh0	org_nhavista	cmy3fdgnv0075ls7dsycfreig	1	Tư vấn và xác nhận chỉ định	\N	15	20	\N	t	2026-12-25 20:10:30.428	2026-12-25 20:10:30.428
cmy3fdgnx0078ls7dlopksg1b	org_nhavista	cmy3fdgnv0075ls7dsycfreig	2	Chuẩn bị hồ sơ, vật tư và khu vực điều trị	\N	10	35	\N	t	2026-12-25 20:10:30.429	2026-12-25 20:10:30.429
cmy3fdgny0079ls7d0rl27up9	org_nhavista	cmy3fdgnv0075ls7dsycfreig	3	Thực hiện điều trị	\N	45	75	\N	t	2026-12-25 20:10:30.43	2026-12-25 20:10:30.43
cmy3fdgny007als7dhmh2uby2	org_nhavista	cmy3fdgnv0075ls7dsycfreig	4	Kiểm tra, dặn dò và đặt lịch tái khám	\N	15	100	\N	t	2026-12-25 20:10:30.43	2026-12-25 20:10:30.43
cmy3fdgo7007dls7d10ptfmv4	org_nhavista	cmy3fdgo5007bls7dqsjmzl06	1	Tư vấn và xác nhận chỉ định	\N	15	20	\N	t	2026-12-25 20:10:30.439	2026-12-25 20:10:30.439
cmy3fdgo8007els7dl94eszsf	org_nhavista	cmy3fdgo5007bls7dqsjmzl06	2	Chuẩn bị hồ sơ, vật tư và khu vực điều trị	\N	10	35	\N	t	2026-12-25 20:10:30.44	2026-12-25 20:10:30.44
cmy3fdgo9007fls7dmpxgxzli	org_nhavista	cmy3fdgo5007bls7dqsjmzl06	3	Thực hiện điều trị	\N	45	75	\N	t	2026-12-25 20:10:30.441	2026-12-25 20:10:30.441
cmy3fdgog007gls7dlx4rhq4u	org_nhavista	cmy3fdgo5007bls7dqsjmzl06	4	Kiểm tra, dặn dò và đặt lịch tái khám	\N	15	100	\N	t	2026-12-25 20:10:30.448	2026-12-25 20:10:30.448
cmy3fdgoi007jls7dyjt65why	org_nhavista	cmy3fdgog007hls7d3zdodc87	1	Tư vấn và xác nhận chỉ định	\N	15	20	\N	t	2026-12-25 20:10:30.45	2026-12-25 20:10:30.45
cmy3fdgoj007kls7dh2bvkz9w	org_nhavista	cmy3fdgog007hls7d3zdodc87	2	Chuẩn bị hồ sơ, vật tư và khu vực điều trị	\N	10	35	\N	t	2026-12-25 20:10:30.451	2026-12-25 20:10:30.451
cmy3fdgok007lls7d9crf68pc	org_nhavista	cmy3fdgog007hls7d3zdodc87	3	Thực hiện điều trị	\N	45	75	\N	t	2026-12-25 20:10:30.452	2026-12-25 20:10:30.452
cmy3fdgoo007mls7dhle7df48	org_nhavista	cmy3fdgog007hls7d3zdodc87	4	Kiểm tra, dặn dò và đặt lịch tái khám	\N	15	100	\N	t	2026-12-25 20:10:30.456	2026-12-25 20:10:30.456
cmy3fdgow007pls7d6djneofd	org_nhavista	cmy3fdgop007nls7dozw4x463	1	Tư vấn và xác nhận chỉ định	\N	15	20	\N	t	2026-12-25 20:10:30.464	2026-12-25 20:10:30.464
cmy3fdgow007qls7d398totq3	org_nhavista	cmy3fdgop007nls7dozw4x463	2	Chuẩn bị hồ sơ, vật tư và khu vực điều trị	\N	10	35	\N	t	2026-12-25 20:10:30.464	2026-12-25 20:10:30.464
cmy3fdgox007rls7dvj5m63fp	org_nhavista	cmy3fdgop007nls7dozw4x463	3	Thực hiện điều trị	\N	45	75	\N	t	2026-12-25 20:10:30.465	2026-12-25 20:10:30.465
cmy3fdgox007sls7ddx7opc20	org_nhavista	cmy3fdgop007nls7dozw4x463	4	Kiểm tra, dặn dò và đặt lịch tái khám	\N	15	100	\N	t	2026-12-25 20:10:30.465	2026-12-25 20:10:30.465
cmy3fdgp0007vls7d8s7fbr5e	org_nhavista	cmy3fdgoz007tls7da35l0arw	1	Tư vấn và xác nhận chỉ định	\N	15	20	\N	t	2026-12-25 20:10:30.468	2026-12-25 20:10:30.468
cmy3fdgp1007wls7d8xcaqft7	org_nhavista	cmy3fdgoz007tls7da35l0arw	2	Chuẩn bị hồ sơ, vật tư và khu vực điều trị	\N	10	35	\N	t	2026-12-25 20:10:30.469	2026-12-25 20:10:30.469
cmy3fdgp8007xls7d313j7pzj	org_nhavista	cmy3fdgoz007tls7da35l0arw	3	Thực hiện điều trị	\N	45	75	\N	t	2026-12-25 20:10:30.476	2026-12-25 20:10:30.476
cmy3fdgp8007yls7djtr8pn3n	org_nhavista	cmy3fdgoz007tls7da35l0arw	4	Kiểm tra, dặn dò và đặt lịch tái khám	\N	15	100	\N	t	2026-12-25 20:10:30.476	2026-12-25 20:10:30.476
cmy3fdgpb0081ls7dk7fyxncy	org_nhavista	cmy3fdgpa007zls7du3wbhe8c	1	Tư vấn và xác nhận chỉ định	\N	15	20	\N	t	2026-12-25 20:10:30.479	2026-12-25 20:10:30.479
cmy3fdgpc0082ls7die6rot08	org_nhavista	cmy3fdgpa007zls7du3wbhe8c	2	Chuẩn bị hồ sơ, vật tư và khu vực điều trị	\N	10	35	\N	t	2026-12-25 20:10:30.48	2026-12-25 20:10:30.48
cmy3fdgpd0083ls7dit2xyxoh	org_nhavista	cmy3fdgpa007zls7du3wbhe8c	3	Thực hiện điều trị	\N	45	75	\N	t	2026-12-25 20:10:30.481	2026-12-25 20:10:30.481
cmy3fdgpe0084ls7d4ssdedom	org_nhavista	cmy3fdgpa007zls7du3wbhe8c	4	Kiểm tra, dặn dò và đặt lịch tái khám	\N	15	100	\N	t	2026-12-25 20:10:30.482	2026-12-25 20:10:30.482
\.
COPY public."SourceCommissionPolicy" (id, "organizationId", source, name, "ownerLabel", "ratePercent", "fixedAmount", "monthlyBudget", trigger, active, notes, "createdAt", "updatedAt") FROM stdin;
\.
COPY public."SourceCommissionAccrual" (id, "organizationId", "clinicId", "patientId", "receiptId", "policyId", source, "baseAmount", "ratePercent", "fixedAmount", "commissionAmount", status, "earnedAt", "paidAt", notes, "createdAt", "updatedAt") FROM stdin;
\.
COPY public."StaffShift" (id, "organizationId", "clinicId", "staffProfileId", status, "roleOnShift", "startsAt", "endsAt", notes, "createdAt", "updatedAt") FROM stdin;
\.
COPY public."SterilizationCycle" (id, "organizationId", "clinicId", "cycleNo", status, method, "machineName", "startedAt", "completedAt", "releasedAt", notes, "createdById", "createdAt", "updatedAt") FROM stdin;
\.
COPY public."SterilizationInstrument" (id, "organizationId", "clinicId", code, name, category, status, "createdAt", "updatedAt") FROM stdin;
\.
COPY public."SterilizationCycleInstrument" ("cycleId", "instrumentId", "organizationId", "clinicId", "includedAt") FROM stdin;
\.
COPY public."TreatmentPhase" (id, "treatmentPlanId", name, sequence, procedures, "estimatedAmount", "completedAt") FROM stdin;
phase-implant-planning	plan-implant-minh-anh	Surgical planning	1	{"CBCT review","Consent packet","Deposit invoice"}	39000000.00	\N
phase-ortho-refinement	plan-ortho-hoang-vy	Refinement	1	{"Bracket check","Retention scan","Guardian approval"}	12000000.00	\N
phase-endo-cleaning	plan-endo-bao-chau	Retreatment	1	{"Canal cleaning","Temporary restoration","Follow-up imaging"}	9500000.00	\N
\.
COPY public."UserClinic" ("userId", "clinicId") FROM stdin;
user-owner	hcm-q1
user-owner	hn-tayho
user-owner	dn-haichau
user-owner	ct-ninhkieu
user-manager	hcm-q1
user-manager	hn-tayho
user-dentist	hcm-q1
user-dentist-vu-tien-dat	hcm-q1
user-dentist-vu-tien-dat	hn-tayho
user-dentist-nguyen-minh-khoa	hcm-q1
user-dentist-tran-thao-linh	hn-tayho
user-dentist-le-hoang-nam	dn-haichau
user-dentist-pham-anh-thu	ct-ninhkieu
user-hygienist-do-ha-my	dn-haichau
user-hygienist-do-ha-my	ct-ninhkieu
user-frontdesk	hcm-q1
user-billing	hcm-q1
user-billing	hn-tayho
user-billing	dn-haichau
user-billing	ct-ninhkieu
user-area	hcm-q1
user-area	hn-tayho
user-area	dn-haichau
user-area	ct-ninhkieu
user-hygienist	hcm-q1
user-hygienist	hn-tayho
user-patient-minh-anh	hcm-q1
user-dentist-tran-thao-linh	hcm-q1
user-dentist-le-hoang-nam	hcm-q1
user-hygienist-do-ha-my	hcm-q1
\.
COPY public."UserRoleAssignment" (id, "organizationId", "userId", "clinicId", "scopeKey", role, active, "createdAt", "updatedAt") FROM stdin;
cmy3fdhah0001pv7dlytmtptm	org_nhavista	user-owner	\N	GLOBAL	OWNER	t	2026-12-25 20:10:31.241	2026-12-25 20:10:31.241
cmy3fdhb20003pv7d0gvfdcmz	org_nhavista	user-area	\N	GLOBAL	AREA_MANAGER	t	2026-12-25 20:10:31.262	2026-12-25 20:10:31.262
cmy3fdhbd0005pv7d1gizoq5g	org_nhavista	user-manager	hcm-q1	hcm-q1	CLINIC_MANAGER	t	2026-12-25 20:10:31.273	2026-12-25 20:10:31.273
cmy3fdhbp0007pv7dd8bqtg61	org_nhavista	user-frontdesk	hcm-q1	hcm-q1	FRONT_DESK	t	2026-12-25 20:10:31.285	2026-12-25 20:10:31.285
cmy3fdhc20009pv7dlx16dmdx	org_nhavista	user-dentist	hcm-q1	hcm-q1	DENTIST	t	2026-12-25 20:10:31.298	2026-12-25 20:10:31.298
cmy3fdhce000bpv7d019sazrd	org_nhavista	user-hygienist	hcm-q1	hcm-q1	HYGIENIST	t	2026-12-25 20:10:31.31	2026-12-25 20:10:31.31
cmy3fdhct000dpv7d89jjyf0v	org_nhavista	user-billing	hcm-q1	hcm-q1	BILLING	t	2026-12-25 20:10:31.325	2026-12-25 20:10:31.325
cmy3fdhd8000fpv7dsk5plzkz	org_nhavista	user-patient-minh-anh	hcm-q1	hcm-q1	PATIENT	t	2026-12-25 20:10:31.34	2026-12-25 20:10:31.34
cmyb18ixe0000ra7dqg81e5y3	org_nhavista	user-dentist-vu-tien-dat	hcm-q1	GLOBAL	DENTIST	t	2026-12-31 03:56:54.866	2026-12-31 03:56:54.866
cmyb18ixh0001ra7dioh0jvmi	org_nhavista	user-dentist-le-hoang-nam	hcm-q1	GLOBAL	DENTIST	t	2026-12-31 03:56:54.869	2026-12-31 03:56:54.869
cmyb18ixj0002ra7dkjz7753h	org_nhavista	user-dentist-tran-thao-linh	hcm-q1	GLOBAL	DENTIST	t	2026-12-31 03:56:54.871	2026-12-31 03:56:54.871
cmyb18ixl0003ra7dao2j2oeh	org_nhavista	user-dentist-nguyen-minh-khoa	hcm-q1	GLOBAL	DENTIST	t	2026-12-31 03:56:54.873	2026-12-31 03:56:54.873
cmyb18ixn0004ra7dwgau5aww	org_nhavista	user-hygienist-do-ha-my	hcm-q1	GLOBAL	HYGIENIST	t	2026-12-31 03:56:54.875	2026-12-31 03:56:54.875
\.
COPY public."WorkItem" (id, "organizationId", "clinicId", "patientId", "assignedToId", "createdById", "completedById", "sourceKind", "sourceId", priority, status, title, detail, "dueAt", "completedAt", "createdAt", "updatedAt") FROM stdin;
\.
SET session_replication_role = origin;
