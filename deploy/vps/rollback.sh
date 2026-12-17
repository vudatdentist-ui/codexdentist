#!/usr/bin/env bash
set -euo pipefail

# Codexdentist G6 Instant Rollback Script (<10s back to pure Node.js/Prisma)
WEB_ENV="/etc/codexdentist/web.env"

echo "=== [1/3] Disable Rust API routing in $WEB_ENV ==="
grep -v '^CODEX_RUST_API_MODULES=' "$WEB_ENV" > "${WEB_ENV}.tmp" || true
{
  cat "${WEB_ENV}.tmp"
  echo "CODEX_RUST_API_MODULES="
} > "$WEB_ENV"
rm -f "${WEB_ENV}.tmp"
chmod 0600 "$WEB_ENV"

echo "=== [2/3] Restart Next.js web service in pure Node mode & stop Rust API ==="
systemctl restart codexdentist-web.service
systemctl stop codexdentist-api.service || true

echo "=== [3/3] Verify rollback health & readiness ==="
for i in $(seq 1 30); do
  if curl --fail --silent http://127.0.0.1:3000/api/health > /dev/null; then
    break
  fi
  sleep 1
done
curl --fail --silent http://127.0.0.1:3000/api/readiness
echo ""
echo "ROLLBACK COMPLETE: Codexdentist is serving 100% from Node.js/Prisma."
