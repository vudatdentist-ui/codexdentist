# Runbook Cutover Production trên VPS (G6)

Tài liệu này hướng dẫn chuyển production từ Node.js/Prisma sang **Backend Rust (`codexdentist-api`)** với giao diện giữ nguyên, có **Node.js dự phòng nóng (warm standby)** và **rollback dưới 10 giây**.

## 1. Yêu cầu trước khi cutover
- Chọn khung giờ thấp điểm (cuối ngày sau khi chốt thu ngân) và thông báo trước cho phòng khám.
- Đảm bảo VPS đã cài sẵn binary release `/opt/codexdentist/bin/codexdentist-api` và 2 file systemd:
  - `deploy/vps/codexdentist-api.service` → `/etc/systemd/system/codexdentist-api.service`
  - `deploy/vps/codexdentist-web.service` → `/etc/systemd/system/codexdentist-web.service`
- Cấu hình `/etc/codexdentist/api.env` (quyền `0600`):
  - `NODE_ENV=production`, `BIND_ADDR=127.0.0.1:8080`, `DATABASE_URL=...`, `AUTH_SECRET` (giống hệt `web.env`, ≥ 32 ký tự), `APP_BASE_URL=https://<domain>`, `SESSION_COOKIE_SECURE=true`, `PATIENT_FILE_STORAGE_DIR=/var/lib/codexdentist/files` (quyền `0700`).
- Cập nhật reverse proxy theo mẫu `deploy/vps/Caddyfile` (ép `X-Forwarded-Proto: https`, chuyển `/api/v1/*` về `127.0.0.1:8080`).

## 2. Quy trình Cutover
Chạy lệnh sau trên VPS:
```bash
sudo bash /opt/codexdentist/deploy/vps/cutover.sh
```
Script tự động thực hiện 6 bước tuần tự (dừng ngay nếu bất kỳ bước nào lỗi):
1. Kiểm tra binary, biến môi trường và độ dài `AUTH_SECRET`.
2. Backup đầy đủ PostgreSQL (`pg_dump -Fc`) vào `/var/backups/codexdentist/pre-cutover-<timestamp>.dump` kèm file `.sha256` và xác thực checksum.
3. Chạy `npx prisma migrate deploy` (áp dụng migration dọn 5 bảng cũ nếu nâng cấp từ bản cũ).
4. Khởi động `codexdentist-api.service` và chờ `/api/v1/readiness` trả `ok`.
5. Bật `CODEX_RUST_API_URL=http://127.0.0.1:8080` và `CODEX_RUST_API_MODULES=all` trên `codexdentist-web.service` (giữ nguyên giao diện React & app Android).
6. Chạy `node scripts/g6-reconcile-check.mjs` kiểm tra toàn vẹn sổ cái/công nợ/tồn kho.

## 3. Giám sát 48 giờ đầu & Điều kiện kích hoạt Rollback
Chạy định kỳ cuối mỗi ngày (hoặc cron mỗi giờ trong 48 giờ đầu):
```bash
cd /opt/codexdentist/web && RUST_API_URL=http://127.0.0.1:8080 node scripts/g6-reconcile-check.mjs
```

**Kích hoạt rollback ngay lập tức nếu xảy ra bất kỳ dấu hiệu nào sau đây:**
- Sai lệch công nợ / hoàn tiền / số dư tín dụng âm (`g6-reconcile-check.mjs` báo lỗi).
- Bất kỳ lỗi phân quyền / lộ dữ liệu chéo chi nhánh hoặc thương hiệu nào.
- Tỷ lệ lỗi HTTP `5xx` > 0.5% trong 5 phút liên tiếp hoặc p95 > 1000 ms.

## 4. Quy trình Rollback tức thì (< 10 giây)
```bash
sudo bash /opt/codexdentist/deploy/vps/rollback.sh
```
Thao tác này đặt `CODEX_RUST_API_MODULES=` trên `codexdentist-web.service`, khởi động lại web ở chế độ Node/Prisma thuần, dừng `codexdentist-api.service` và kiểm tra `/api/readiness` mà **không mất bất kỳ dữ liệu nào** (do dùng chung PostgreSQL và cùng schema).
