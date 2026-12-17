#!/usr/bin/env bash
set -euo pipefail

# Codexdentist G6 VPS Cutover Script (Backup + Migrate + Rust API + Strangler Activation)
API_ENV="/etc/codexdentist/api.env"
WEB_ENV="/etc/codexdentist/web.env"
BACKUP_DIR="/var/backups/codexdentist"
RUST_BIN="/opt/codexdentist/bin/codexdentist-api"
WEB_DIR="/opt/codexdentist/web"
STAMP="$(date -u +%Y%m%dT%H%M%SZ)"

echo "=== [1/6] Pre-flight checks ==="
[[ -x "$RUST_BIN" ]] || { echo "Missing executable $RUST_BIN" >&2; exit 1; }
[[ -f "$API_ENV" ]] || { echo "Missing $API_ENV" >&2; exit 1; }
[[ -f "$WEB_ENV" ]] || { echo "Missing $WEB_ENV" >&2; exit 1; }

# Load API env to validate DATABASE_URL and AUTH_SECRET
set -a
source "$API_ENV"
set +a

[[ -n "${DATABASE_URL:-}" ]] || { echo "DATABASE_URL is empty" >&2; exit 1; }
[[ "${#AUTH_SECRET}" -ge 32 ]] || { echo "AUTH_SECRET must be >= 32 characters" >&2; exit 1; }

echo "=== [2/6] Pre-cutover PostgreSQL backup & SHA-256 checksum ==="
mkdir -p "$BACKUP_DIR"
chmod 0700 "$BACKUP_DIR"
DUMP_FILE="$BACKUP_DIR/pre-cutover-${STAMP}.dump"
PG_URI="${DATABASE_URL%%\?*}"
pg_dump --format=custom --no-owner --no-privileges --file="$DUMP_FILE" "$PG_URI"
chmod 0600 "$DUMP_FILE"
sha256sum "$DUMP_FILE" > "${DUMP_FILE}.sha256"
sha256sum -c "${DUMP_FILE}.sha256"

echo "=== [3/6] Apply verified Prisma migrations ==="
(cd "$WEB_DIR" && npx prisma migrate deploy)

echo "=== [4/6] Start Rust API service and wait for readiness ==="
systemctl daemon-reload
systemctl enable --now codexdentist-api.service
for i in $(seq 1 30); do
  if curl --fail --silent http://127.0.0.1:8080/api/v1/readiness > /dev/null; then
    break
  fi
  sleep 1
done
curl --fail --silent http://127.0.0.1:8080/api/v1/readiness
echo ""

echo "=== [5/6] Enable CODEX_RUST_API_MODULES=all on Web UI (keeping Node warm standby) ==="
grep -v '^CODEX_RUST_API_URL=' "$WEB_ENV" | grep -v '^CODEX_RUST_API_MODULES=' > "${WEB_ENV}.tmp" || true
{
  cat "${WEB_ENV}.tmp"
  echo "CODEX_RUST_API_URL=http://127.0.0.1:8080"
  echo "CODEX_RUST_API_MODULES=all"
} > "$WEB_ENV"
rm -f "${WEB_ENV}.tmp"
chmod 0600 "$WEB_ENV"
systemctl restart codexdentist-web.service

for i in $(seq 1 30); do
  if curl --fail --silent http://127.0.0.1:3000/api/health > /dev/null; then
    break
  fi
  sleep 1
done

echo "=== [6/6] Post-cutover ledger & health reconciliation check ==="
(cd "$WEB_DIR" && RUST_API_URL="http://127.0.0.1:8080" node scripts/g6-reconcile-check.mjs)

echo "CUTOVER COMPLETE. Backup saved at: $DUMP_FILE"
echo "To rollback immediately (<10s), run: sudo /opt/codexdentist/deploy/vps/rollback.sh"
