# Operations

Last updated: 2026-11-10

## Local PC

```powershell
docker compose up -d
npm run test:seed-users
npm run dev
```

Production-mode local run:

```powershell
npm run build
npm run start
```

Health:

```powershell
Invoke-WebRequest -UseBasicParsing http://127.0.0.1:3000/api/health
```

If port `3000` is busy, stop only this repo's Next process. Do not kill unrelated Node processes blindly.

## Community Self-Host

Windows requirements: Windows 10/11 64-bit, WSL 2, Node.js 22 LTS, Docker Desktop with Compose, 8 GB RAM, and 20 GB free disk. Linux/NAS may start at 4 GB RAM and 10 GB free disk, but 8 GB RAM is recommended.

```powershell
.\install.ps1
npm run codexdentist -- doctor
npm run codexdentist -- backup
npm run codexdentist -- update
```

Linux/NAS uses `./install.sh`. The installer creates `.env.selfhost` with random secrets and starts `compose.selfhost.yml`. First-run configuration is available at `/setup` only while no organization exists.

To install on a non-default port, set `CODEXDENTIST_PORT` before running the installer. The value must be between 1 and 65535.

Self-host storage:

- PostgreSQL: named volume `codexdentist-postgres`.
- Protected patient files: named volume `codexdentist-files`.
- Backups: `backups/codexdentist-<timestamp>/`.
- Copy backups off the server and run a restore drill before storing real patient data.

Hosted private local storage is opt-in: set `PATIENT_FILE_LOCAL_DURABLE=true`,
`PATIENT_FILE_STORAGE_ROOT=/data/patient-files` and, only after acceptance,
`PATIENT_FILE_STORAGE_DRIVER=local`. Mount one named volume with label
`com.codexdentist.storage=patient-files`, owned by UID/GID 1000 and mode 0700,
using Compose long-form `volume: { nocopy: true }`. Docker can otherwise copy
image-directory permissions over an empty volume on its next attachment. The
application rejects root-owned, public, read-only, symlinked, temporary or
unmounted durable roots. Never put the file root in a release or public directory.

Install reviewed copies of `scripts/patient-file-backup.py`,
`scripts/deploy-hostinger.py` and `scripts/production-go-live.py` outside release
checkouts before enabling the flag. The deployer briefly pauses only the clinic
app for its coordinated database/file snapshot and always unpauses it after a
dump/archive failure. Restore verification runs afterward without workers or
network access. The file helper checks volume ownership, private modes, archive
paths and every restored checksum; it removes only its labelled disposable
restore volume. Retain the original release backup and private snapshots. The
independent go-live process uses the exact image, resolved environment and app
UID, mounting only the patient's named file volume for its write probe. Never
use root or an ephemeral image path to make this check pass.

For the reviewed R2 original, run `scripts/migrate-owned-patient-file.mjs` through
the TypeScript alias loader as the app UID, with explicit `--organization <id>`
and `--file <id>`. Without `--apply` it only reports eligibility. The apply path
preserves the R2 source, fsyncs a private `.migrations` journal and checked local
copy, then transactionally changes storage metadata, the single cleanup stage
and the audit record. A failed or uncertain commit retains its candidate for a
reviewed retry; do not delete it or mark it for GC. The current command rejects
unchecksummed files and originals with variants. Preserve historical R2 keys for
mixed reads until all asset classes and rollback are accepted. Rollback must keep
the durable root/volume mounted whenever any record references local bytes;
changing the default write driver back to R2 does not relocate those records.
Use the reviewed deployer's `--backup-only` under the same deployment lock for
nightly snapshots. It backs up the actual running revision even if GitHub is
unavailable or a newer main exists, verifies isolated database and file restores,
and writes `backup-verified.json` only after success. It never changes the release
marker, application configuration or image. Install a dedicated root-owned systemd
timer after a successful manual run; preserve all existing backups and deploy timers.

Production acceptance (2026-11-09, `88a6244`, PR #97): the active writer is local,
with `codexdentist-private-patient-files` mounted at `/data/patient-files`.
The existing 41,744-byte original and its cleanup stage moved together; protected
downloads, unchanged clinical metadata and the retained R2 checksum were verified
before and after changing the default writer. Go-live/public HTTP/readiness and
the financial/login-mapping audit passed. Release rollback snapshot:
`/opt/codexdentist-deploy/backups/20261109T141550Z-88a6244b84d8`.
The pre-migration coordinated snapshot is `20261109T141951Z-periodic-88a6244b84d8`;
the complete local-data snapshot is `20261109T142337Z-periodic-88a6244b84d8`.
Both have isolated database/file restore evidence. Keep the durable mount and
flag during rollback whenever current records reference local storage.

`codexdentist-data-backup.timer` runs daily from 19:30 UTC (about 02:30 Bangkok),
with up to five minutes of randomized delay. Its first manual service run passed
before enabling the timer. The reviewed wrapper and public-recipient sealing
helpers live under `/opt/codexdentist-deploy/durable-files-review-20261109`;
`/opt/codexdentist-deploy/last-periodic-sealed-backup.json` identifies the latest
successful archive. They call the canonical `--backup-only`, then create a
streamed CMS AES-256-GCM/RSA-OAEP-SHA256 envelope using only the public recipient
certificate. Logs and source backups stay root-private. The private recipient
key is retained in an ACL-protected directory on the owned Windows PC, outside
Git, and was never uploaded to the VPS. Preserve it separately from the encrypted
archives. Cross-version decryption and a modified-ciphertext rejection were tested.

The complete encrypted snapshot was copied off-server and decrypted only in
memory: the dump header, exact archive hash and every private object's SHA-256,
size, ownership and mode match. The local private backup directory also contains
a non-sensitive `.restore-proof.json`. The timer creates encrypted server copies;
off-server transfer is a separate operator step and is not scheduled on the PC.
Review sessions created for acceptance were revoked individually, and their
temporary cookie exports removed; existing user sessions/passwords were preserved.

## Hosted Deployment

Owned email (production active after accepted cutover): `scripts/owned-mail-services.py`
prepares an explicit exact-release gateway image plus pinned Maddy 0.9.6 under
`/opt/codexdentist-owned-mail`. `prepare --base-image codexdentist:<40-hex-SHA>
--hostname <verified-outbound-hostname>` refuses an existing installation or
volume instead of overwriting state. TLS keys, a separate signing secret and
separate payload-encryption key stay private, outside the app/vault master.
`up` initially starts only isolated internal networks and test-restricted
services, with no published SMTP/IMAP/HTTP port and no outgoing mail route.
`status` verifies image pins, non-root/read-only isolation and network membership.
Run `python3 scripts/owned-mail-backup.py backup` for the SMTP journal/queue and
private keys/configuration. It stops only active mail producers, snapshots both
labelled volumes, and attempts every previous service restart even on failure.
It then verifies checksums/modes in separate networkless volumes and checks the
restored SQLite integrity and encryption-key identity without mail workers.
SQLite WAL recovery may write only the disposable restored volume as UID 1000.
`drill --snapshot <completed-private-directory>` repeats recovery verification;
never start a restored worker to test mail recovery. Keep the entire private
snapshot with its keys, not just PostgreSQL; encrypt it for off-server custody.
These gates must pass before outgoing mail is enabled.

The owned standby installation was accepted on 2026-11-09 using the compatible
`725f1d6` image. It uses public forward-confirmed hostname
`srv1907391.hstgr.cloud`, selector `cdx202611`, private TLS and separate labelled
mail volumes. `standby-acceptance.json` records signed readiness, test-only mode
and rejection of a bad signature; no message was sent. Public-only sender DNS
values are in `/opt/codexdentist-owned-mail/sender-dns-records.json`. Browser
access became available on 2026-11-10: the existing single SPF record and new
DKIM TXT selector were saved through Cloudflare and both exact values verified
against public DNS. Existing inbound MX/mail records were preserved. The later
approved external recipient acceptance and app transport switch are recorded
below; the original standby proof remains historical and must not be replayed.

`codexdentist-mail-backup.timer` is enabled daily at 19:40 UTC with up to five
minutes jitter, after its manual backup/restore/encryption acceptance. Reviewed
operators and source hashes live under `/opt/codexdentist-owned-mail/operators`;
`last-verified-backup.json` points to the last verified private snapshot and CMS
archive. Post-cutover snapshot `20261110T085642Z-2d52bd3f` passed both volume restores and
public-recipient encryption using the existing recovery certificate. Its encrypted
copy is on the owner's PC under the private backup `snapshots/owned-mail`
directory, with an authenticated in-memory decryption/hash proof. No plaintext
keys or queue were written there, and the recipient private key stays off-server.
The timer creates server archives; PC transfer remains a separate operator step.
Neither this standby acceptance nor the timer enables external email delivery.

The app transport requires `NOTIFICATION_DELIVERY_MODE=owned-mail`,
`OWNED_MAIL_BASE_URL=https://codexdentist-mail-gateway:3443`, the exact gateway
signing secret and a plain sender in `OWNED_MAIL_FROM`. Mount only the public
gateway certificate into the core and set `NODE_EXTRA_CA_CERTS` before Node
starts; never disable certificate validation. Preserve Resend and the existing
mail/DNS configuration until sender SPF/DKIM, queue restore, credential recovery
and delivery are accepted. The existing `mail.codexdentist.com`/MX records serve
the older inbound mailbox and must not be overwritten to add outgoing mail.
The VPS's public forward-confirmed PTR hostname can be used for outbound HELO
without replacing inbound DNS. Add the VPS IP to the existing SPF rather than
creating a second SPF record, and add only the new DKIM selector's public key.

Gateway receipts bind organization and notification IDs. The core keeps an
uncertain request PROCESSING; subsequent immediate/batch processing reads its
authenticated status without re-posting content. SENT means the MTA accepted
the message, as with the previous provider's acceptance; external inbox
placement is verified separately. A lost SMTP DATA acknowledgement remains
UNCERTAIN and needs operator evidence. Preserve that journal/lease; do not
delete it or resend manually under a new ID to hide uncertainty. Restores run
without workers/network and must not resume ambiguous jobs automatically.

Use `python3 scripts/owned-mail-activation.py inspect` to compare public SPF,
DKIM and forward-confirmed PTR against the persistent owned key and reviewed
sender records. It uses certificate-verified, bounded
[public DNS-over-HTTPS](https://developers.cloudflare.com/1.1.1.1/encryption/dns-over-https/make-api-requests/dns-json/)
lookups and never writes DNS. `enable-outbound` is a separate initial transition:
it requires that review, takes/restores/encrypts a fresh cold snapshot, stops
both producers and refuses existing journal jobs or SMTP queue files. It adds
an outbound network only to SMTP; the gateway and submission network remain
internal, with no published port. Signed TLS readiness must pass after startup.
Failure restores the exact previous configuration and restarts its private stage;
retained transition evidence blocks blind retries. Existing keys/volumes are
never replaced or queues purged. The transition sends no mail and does not change
core settings. Obtain explicit recipient approval before one external acceptance
message, and verify its arrival separately before the app transport cutover.

The accepted 2026-11-10 external test used exactly one owner-approved plain email
and matched Gmail's Inbox, Message-ID/nonce and SPF/DKIM/DMARC PASS. Its root-private
intent, submission and UI acceptance live under
`/opt/codexdentist-owned-mail/owner-approved-test-20261110`; preserve them and never
replay that exhausted authorization. Production now uses the owned transport;
the original Resend credentials and inbound mail/DNS remain preserved.

`owned-mail-app-cutover.py --sha <exact-deployed-revision>` reviews the one-time
Resend-to-owned transition; `--apply` performs it. It acquires deployment and mail
locks, requires the approved inbox acceptance, rejects in-flight email claims,
backs up/restores current core database/files, then compares the entire resolved
Compose configuration against the exact permitted mail-only delta. The current
Compose 5.4 serialization includes empty `ipam` for an external network and omits
default bind options; other output shapes fail for review rather than bypassing
the full comparison. Both supported YAML sequence indentation styles preserve
all original non-mail text. Only core is recreated, with no image change or job
submission. Failed activation restores the exact old Compose/environment if they
still belong to this operation; unexpected concurrent edits fail closed.
The attention marker and private recovery files remain after failure. Review
actual source/runtime/readiness before archiving only that operation's marker;
do not rerun blindly or delete unrelated deployment evidence.

The public CA mount is exactly
`/opt/codexdentist-owned-mail/core-trust/gateway.cert.pem` →
`/run/codexdentist-mail-ca.pem`, read-only, set through `NODE_EXTRA_CA_CERTS`
before Node starts. Restore that public copy from the mail snapshot's gateway
certificate, preserving its identity; no private TLS/DKIM/encryption key enters
core. Independent verifier projections must use `runtime-public-ca.py` to forward
only this exact read-only public mount. A foreign path, key, writable bind or
volume is rejected. Keep ordinary TLS validation enabled. The independent
root-owned go-live helper has this reviewed extension installed.

### Current Hostinger deployment (Rust, manual)

Verified on the VPS on 2026-12-25. Cloudflare sends `codexdentist.com` to the
Hostinger VPS, where `coolify-proxy` (Traefik) forwards to one standalone Rust
container, `codexdentist-standalone-live`. It is not a Compose service or a
Coolify project. **Merging to `main` does not deploy**: the pull timer described
under the retired deployer is no longer installed. The historical Namecheap workflow
also stays off; leave `ENABLE_NAMECHEAP_DEPLOY` unset.

| Item | Value |
| --- | --- |
| Source checkout | `/opt/codexdentist-deploy/rust-api-dc7b2ad/src` |
| Image | `codexdentist-standalone:<label>-<full SHA>` from `deploy/Dockerfile.rust-standalone` |
| Route | `/data/coolify/proxy/dynamic/codexdentist-rust.yaml`, by container IP on `coolify` |
| Networks | `coolify`, `namecheap-migration_data`, `codexdentist-owned-mail_gateway` |
| Mounts | `codexdentist-private-patient-files` at `/data/patient-files`; the mail gateway public certificate, read-only |

An operator releases one exact commit at a time:

1. Require successful push CI (`CI` and `Rust API CI`) for that SHA on `main`.
2. Compare `prisma/migrations` with the running revision. Starting the container
   never migrates. With new migrations, stop and follow the migration rules below;
   apply them with the image's `--migrate` only after a verified backup.
3. Check out the SHA in a clean tree, build the image and keep the build log.
4. Start `codexdentist-data-backup.service` and require
   `backupRestoreVerified` in a fresh `last-periodic-sealed-backup.json`.
5. Create a candidate with the live container's exact environment, user, restart
   policy, networks and mounts. Copy the environment in memory; never print it.
6. From the proxy network, require a healthy container, `/api/v1/readiness` with
   `runtime=rust` and the expected migration count, and `/login` with HSTS.
   Readiness also refuses a migration history that differs from the image and a
   private file folder that is not a mounted, writable, app-owned (0700) volume.
7. Save the route file, point it at the candidate's IP and verify the public site.
8. Rename the old container to `codexdentist-rollback-<short SHA>` and stop it,
   then rename the candidate to `codexdentist-standalone-live`. The nightly backup
   depends on that name. Verify the public site again.

If step 7 or 8 fails, start the old container if it stopped, point the route at
the IP it has now (a restart can change it, so do not copy the saved file blindly),
restore its live name, verify the public site, and only then investigate. Do not restore an old dump over newer writes. Keep the previous image
and container, and avoid the 19:15-20:20 UTC backup window. Because the route
holds an IP, check it whenever Docker restarts or recreates the live container.

```sh
docker ps --filter name=codexdentist-standalone-live
docker inspect -f '{{.Config.Image}} {{(index .NetworkSettings.Networks "coolify").IPAddress}}' codexdentist-standalone-live
grep url: /data/coolify/proxy/dynamic/codexdentist-rust.yaml
curl -fsS https://codexdentist.com/api/v1/readiness
```

### Retired Compose deployer and migration rules

`scripts/deploy-hostinger.py` and its systemd templates deployed the former Next.js
Compose service from `Dockerfile`. They are not installed on the VPS; do not
install or run them against the Rust service. The backup, restore and migration
rules below still apply to every release. Compose, port 3100 and
`needs-attention.json` details describe only the retired deployer.

Restore readiness must use PostgreSQL TCP on `127.0.0.1`, as must the following
restore and permission probes. The image's temporary initdb server accepts Unix
sockets before shutting down; that socket is not proof that the final server is
ready. The November 2026 deployment audit reproduced this startup race with a
delayed init script and verified restore/migrations only after the main TCP
listener started. A pre-cutover restore failure preserves the running app and
backup; diagnose it before retrying rather than bypassing the restore gate.

Each release builds an image from a clean exact-commit checkout, validates the
entire migration range since the deployed revision, saves the existing Compose,
environment files and a custom-format PostgreSQL dump in a private timestamped
backup directory, then restores that dump into an isolated temporary PostgreSQL
container and applies the candidate migrations there. Unattended migration policy
accepts only new CREATE statements; edited migrations and other SQL require an
operator review even if CI's broader expand/contract checker passes.

The application keeps its existing runtime database identity. DDL uses the
PostgreSQL container's separate bootstrap migration principal, read in memory
from the root-only Docker configuration and verified over TCP before migration.
That identity must match the superuser privilege class used by the isolated
restore. Its URL is forwarded only to the short-lived migration process through
the child environment; never put it in command arguments, Compose, a candidate,
the application or a release marker. Default privileges give the runtime role
CRUD on newly created tables and usage/select on new sequences; they do not give
it core-table REFERENCES, DDL or elevated roles. The restore drill also verifies
a limited NOLOGIN runtime role can access the resulting tables. Run
`test:migration-role-db` on disposable loopback PostgreSQL after changing this
boundary: restoring as superuser alone does not prove runtime migrations work.

For a partially failed migration, keep the attention marker and inspect actual
objects, row counts, ownership, constraints and migration history first. A
reviewed recovery may complete only the missing statements from the exact
canonical SQL, then use `prisma migrate resolve --applied` with the migration
principal. Do not edit historical SQL, reset data or mark incomplete DDL applied.
Retain a fresh backup and restore rehearsal. Archive the resolved marker only
after schema/history, runtime grants and old/candidate health are verified.

For a reviewed additive migration batch, use `--reviewed-migrations <file>` on
the installed deployer. The JSON file must be root-owned, not group/world
writable, and contain `sha`, `previous`, and `migrations` (a map of every new
`prisma/migrations/.../migration.sql` path to its SHA-256). Pin both full revisions
to the candidate and currently deployed image, and hash Git's exact SQL bytes.
Review the complete range and constraints before writing the manifest; historical
migration edits remain forbidden. The normal timer does not receive this override.
Successful exact-main push CI, backup, isolated restore, candidate health and
rollback checks remain mandatory for a manually reviewed release.

Production migration runs with the candidate image and the existing Compose
environment while the previous application remains available. A candidate on a
Docker-allocated loopback port must pass health/schema and public-route checks
before cutover; it must not claim a fixed port used by another VPS application.
Only the `codexdentist` image line is changed in the original Compose file; the
deployer recreates only that service with `--no-deps --pull never`. Verification
checks loopback port 3100, public HTTPS, and the running image's commit label.
Old images and database/configuration backups are retained; patient files remain
in the existing R2 bucket and are neither copied to releases nor overwritten.

After a cutover failure, the previous exact image is restored and checked. The
additive database migration is retained: never restore an old dump automatically
over newer writes. Any failure after production migration begins retains
`/opt/codexdentist-deploy/needs-attention.json`, blocking further deployments.
Inspect the backup, migration state, service logs and health before resolving that
marker. A failed rollback must remain unresolved. Never remove a marker merely
to force a retry.

Run `python3 scripts/deploy-hostinger.test.py` after changing that script. Before storing
real clinic records, copy backups to a separately protected destination and test
R2 object recovery as well as PostgreSQL restoration.

The signup route must render dynamically: availability depends on runtime
`DEPLOYMENT_MODE` / `TRIAL_SIGNUP_ENABLED`. An image built with signup disabled
must not cache a permanent 404 when started in hosted mode. Verify `/signup`
after building with the self-host defaults and starting with signup enabled.
Keep the disabled runtime setting returning 404 as an emergency kill switch.

### Historical Namecheap Deployment (inactive)

The procedures below describe the previous shared-host target. They are not the
current production release path. Leave `ENABLE_NAMECHEAP_DEPLOY` unset; use the
Hostinger procedure above for `codexdentist.com`.

When explicitly enabled for that historical target, `.github/workflows/deploy-namecheap.yml` downloads the successful main run's verified hosted release archive and uploads it over SSH. It stages the archive separately, installs dependencies, generates Prisma, runs backward-compatible migrations while the old application remains live, and prunes development dependencies. It stops only the existing CloudLinux Node.js app for the final file cutover; it does not build Next.js on the hosting server.

The deploy script never replaces the production `.env`, protected patient files, or backups. It copies `.env` into the isolated staging directory for preparation; before Prisma migration it parses and exports only `DATABASE_URL` from that protected file with the pinned Node.js 22 runtime. A missing `DATABASE_URL` aborts before migration or application stop. This explicit load is required because Prisma ORM v7 evaluates `prisma.config.ts` from process environment rather than implicitly loading the project's `.env`. A fresh physical `node_modules` tree is prepared in staging and promoted with the application. PostgreSQL migrations are explicit database changes, not a reset or data replacement.

CI must package and boot the extracted archive on pull requests as well as `main`. It checks `server.cjs` with production-only dependencies, health/database/schema, and login. Only a successful push to `main` uploads the production artifact. From a clean, built CI checkout with synthetic test data:

```sh
node --test scripts/package-release.test.mjs scripts/deploy-namecheap.test.mjs
node scripts/package-release.mjs "$GITHUB_SHA" "$RUNNER_TEMP/codexdentist-artifact/release.tar.gz"
```

The packager uses explicit runtime inputs, excludes environment files, patient storage/backups, QA output and build caches, and verifies SHA/build identity from the archive before publishing. Never package a live application directory: generated pages can contain application data. The deployment regression tests simulate host commands and filesystem failures; they do not replace a real hosting or database restore drill.

If rollback cannot stop the app, restore a file, or restart the restored app, the script retains rollback/staging state and exits unsuccessfully. Any remaining `.codexdentist-rollback-*` directory blocks another deployment, including retries with a different SHA. Do not delete it to bypass the guard. Stop only the affected app, preserve a separate copy of the remaining recovery files and `.promoted-items`, reconcile restored and pending entries, then verify health and routes. Remove the resolved rollback marker only after recovery is verified; otherwise retain it and investigate the filesystem or hosting failure.

Configure these GitHub repository secrets once:

| Secret | Value |
| --- | --- |
| `NAMECHEAP_HOST` | `premium277.web-hosting.com` |
| `NAMECHEAP_PORT` | `21098` |
| `NAMECHEAP_USER` | cPanel account username |
| `NAMECHEAP_APP_ROOT` | `/home/CPANEL_USER/codexdentist-app` |
| `NAMECHEAP_DOMAIN` | `codexdentist.com` |
| `NAMECHEAP_SSH_KEY` | Private Ed25519 key used only by GitHub Actions |
| `NAMECHEAP_KNOWN_HOSTS` | Pinned `ssh-keyscan` output for the host and port |

In cPanel, import the matching public key under **SSH Access → Manage SSH Keys**, authorize it, and confirm that the key can run a non-interactive command. Do not put `.env`, database credentials, R2 credentials, or a cPanel password in GitHub. A failed deploy must not start or mutate any unrelated application.

The deploy workflow performs a public `/api/health` check after restart. The hourly production-health workflow remains separate and continues to monitor the public site and database.

Historical cPanel deployment:

- Domain: `https://codexdentist.com`
- Node.js app root: `/home/CPANEL_USER/codexdentist-app`
- Runtime: Node.js 22, production mode
- Startup file: `server.cjs`
- Database: account-local PostgreSQL; keep credentials only in `.env` and `.env.production`

The previous DNS setup used Cloudflare with `kanye.ns.cloudflare.com` and `tara.ns.cloudflare.com`, proxying root, `www`, and `*` to shared hosting. That origin description is historical; verify current DNS and the Hostinger origin before changing routing. Preserve existing mail records when changing DNS.

Cloudflare SSL mode is `Full (strict)`. cPanel has a Cloudflare Origin CA certificate covering `codexdentist.com` and `*.codexdentist.com`; keep the wildcard certificate installed before changing TLS settings or moving the origin. Cloudflare also has one active rate-limiting rule named `Protect authentication endpoints`: requests from the same IP exceeding 30 `POST` requests in 10 seconds to `/login`, `/reset-password`, or `/demo` are blocked for 10 seconds. Application-level persistent rate limits remain authoritative for credential abuse.

The cache rule `Cache public odontogram shell` applies only to `odontogram.codexdentist.com/` with a one-hour edge TTL and `Browser TTL: Bypass cache`. The app also declares `Cache-Control: no-store, max-age=0, must-revalidate` for that host/root; Cloudflare's browser-TTL override is authoritative because LiteSpeed may replace the origin `max-age`. The resulting public response must remain `no-store` while Cloudflare may retain its forced edge copy. After each shared-host deployment, purge that exact URL in Cloudflare, request it once to warm the new HTML, then verify a non-empty `MISS` followed by non-empty `HIT` responses. Do not broaden this rule to authenticated app routes or patient data.

For an emergency manual rebuild only, Stellar Plus limits memory and process creation during builds. Normal CI-artifact deployment does not run this build sequence. Stop only this Node.js app before installing dependencies, use one Next.js worker, and prune development dependencies before starting it again:

```sh
cloudlinux-selector stop --json --interpreter nodejs --domain codexdentist.com --app-root codexdentist-app
cd /home/CPANEL_USER/codexdentist-app
NODE_BIN=/opt/alt/alt-nodejs22/root/usr/bin
export PATH="$NODE_BIN:$PATH"
"$NODE_BIN/npm" ci --include=dev --ignore-scripts --no-audit --no-fund
"$NODE_BIN/npm" run prisma:generate
CODEXMED_SHARED_HOST_BUILD=true "$NODE_BIN/npm" run build
PUBLIC_ROOT=/home/CPANEL_USER/codexdentist.com
mkdir -p "$PUBLIC_ROOT/odontogram-assets" "$PUBLIC_ROOT/api/odontogram-assets"
cp -a public/odontogram-assets/. "$PUBLIC_ROOT/odontogram-assets"/
cp -a public/odontogram-assets/*.svg "$PUBLIC_ROOT/api/odontogram-assets"/
set -a && source .env && set +a
"$NODE_BIN/npx" prisma migrate deploy
"$NODE_BIN/npm" prune --omit=dev --ignore-scripts --no-audit --no-fund
cloudlinux-selector start --json --interpreter nodejs --domain codexdentist.com --app-root codexdentist-app
```

The current app root uses a physical `node_modules` directory. Do not activate the Node Selector virtual environment before npm commands: its npm wrapper rejects a physical application-level `node_modules`. Recheck `ls -ld node_modules` after any hosting migration before changing this rule.

Shared hosting has an inode quota. After a successful deployment and health check:

- delete the uploaded release archive and its extracted staging directory;
- run `npm cache clean --force`;
- remove only the rebuildable `.next/cache` directory, never `.next/server` or `.next/static`;
- keep database dumps, environment backups, and compressed source bundles, but never back up `node_modules` or a full `.next` directory;
- review `du --inodes -x -d1 /home/CPANEL_USER | sort -nr | head` and keep total inode usage below the hosting warning threshold.

If the CLI start fails, start the app from cPanel `Setup Node.js App`. Then verify `https://codexdentist.com/api/health`. Do not enable notification cron jobs until the delivery provider and recipient data have been verified. Shared hosting remains a pilot/community-test target; monitor cPanel resource usage before placing real clinic workloads on it.

LiteSpeed/Passenger can retain a stale public-file index and old `lsnode` workers after deployment. Generated odontogram variants use the allowlisted `/api/odontogram-assets/[fileName]` route, and the release procedure also copies public SVGs into the domain document root so LiteSpeed can serve either path. Verify one base and one variant URL after each release. If a build stalls at `Collecting page data` with `fork: Resource temporarily unavailable`, close the build terminal to release its process tree before retrying; do not start another concurrent build.

After dependency changes, verify the installed runtime rather than only `package.json`:

```sh
npm ls next sharp --depth=0
npm audit --omit=dev
```

### Shared Hosted Runtime Checks

The standalone Rust service exposes public `/api/v1/readiness` for the database ping and migration status. Never send job secrets to public monitors.

Public host routing:

- All staff accounts use `https://codexdentist.com/login`; set `APP_BASE_URL=https://codexdentist.com` for recovery and invitation links. Organization scope remains server-enforced. The host-only `codexdentist_session` cookie replaces the legacy shared-domain cookie and requires users to sign in again once after deployment.
- root/`www`: product site, hosted trial signup at `/signup`, feature guide at `/features`, and compatibility demo entry at `/demo`;
- `docs`: redirects to `/docs`;
- `odontogram`: rewrites `/` internally to the standalone odontogram entry;
- `app`/`admin`: neutral application entry;
- legacy workspace subdomains and `app`/`www` page links redirect to the root application with the path/query preserved (the subdomain root opens `/login`). API/webhook POST requests retain their scoped routing; dedicated service hosts remain separate.

Production availability is checked hourly by `.github/workflows/production-health.yml`. It verifies the product page, hosted signup page, feature guide, and Rust readiness including database and migration checks. A failed run is an operational alert and must be investigated before release or onboarding.

Public health checks do not replace VPS resource monitoring. Review CPU, memory,
processes, disk, PostgreSQL size, container logs and deployment timer failures
during the public beta.

## Production Environment

Required:

- `DEPLOYMENT_MODE=hosted`: enables the hosted product surface, including public trial signup. Set `TRIAL_SIGNUP_ENABLED=false` only as an explicit emergency kill switch for new registrations.
- `DATABASE_URL`: managed PostgreSQL, not localhost.
- `APP_BASE_URL`: final HTTPS URL.
- `AUTH_SECRET`: unique random value, at least 32 characters.
- `JOB_SECRET`: unique random value, at least 32 characters.
- `TRUSTED_PROXY_PROVIDER`: `cloudflare` only when the origin accepts traffic through Cloudflare; use `reverse-proxy` for a controlled local proxy and `none` for direct access.
- `DEMO_AUTH_ENABLED=false`.
- `PATIENT_FILE_STORAGE_DRIVER=r2`.
- `R2_BUCKET_NAME`, `R2_ACCESS_KEY_ID`, `R2_SECRET_ACCESS_KEY`, plus `R2_ACCOUNT_ID` or `R2_ENDPOINT`.
- Notification provider webhooks and signing secrets before real reminders are enabled.

New staff accounts use one-time setup links from `/settings`; links expire after 24 hours. Shared passwords such as `demo1234` must not be active for real staff.

Self-host HTTP is suitable only on a trusted, isolated LAN. For guest Wi-Fi, shared networks, remote access, or real patient data crossing untrusted devices, terminate TLS at a controlled reverse proxy and set `SESSION_COOKIE_SECURE=true`; do not expose port 3000 directly to the Internet.

## Jobs

Call with `POST` plus `x-job-secret: <JOB_SECRET>` or `Authorization: Bearer <JOB_SECRET>`.

On the Hostinger VPS, the owner decided on 2026-12-25 to leave `notifications` and
`recalls` unscheduled, so appointment and recall reminders are not sent there.
Password emails do not depend on these jobs. Review what would be sent, and to
whom, before scheduling either one. The owned signing service was also retired on
purpose; keep `/opt/codexdentist-owned-signing` and its last verified backup.

Recommended schedules where the jobs are enabled:

- `/api/jobs/notifications`: every 5 minutes.
- `/api/jobs/recalls`: daily before clinic opening.
- `/api/jobs/demo-cleanup`: hourly only where demo workspaces are enabled.
- `/api/jobs/patient-file-gc`: staged/purge cleanup and expired-file retention;
  activate its schedule only after reviewing the configured retention policy.

Application job scheduling is an operator configuration, separate from the
deployment timer. The VPS cron/systemd inventory on 2026-11-05 did not contain
these application jobs. Do not infer scheduling from an installed route. Verify
outbound recipients/provider policy before enabling notification/recall delivery,
and retention/restore policy before activating file deletion.

Failed notification webhooks become `FAILED` rows and should be retried/triaged from Dashboard.

Notification workers atomically claim due rows as `PROCESSING` before delivery.
Apply the additive `20261021160000_notification_delivery_claim` migration before
starting this application version. Both batch and immediate delivery reject rows
already claimed or in a terminal state. The stable `Idempotency-Key` sent to Resend
and webhook receivers is `notification/<id>`; webhook receivers must persistently
deduplicate that key. Resend retains keys for 24 hours. Do not automatically replay
old ambiguous deliveries after that window.

A worker crash can leave a row in `PROCESSING` (use `updatedAt` to identify stale
claims). Do not reset these rows on a timer: first reconcile the notification ID
with the provider, then mark confirmed deliveries `SENT` or schedule a confirmed
undelivered notification for retry through an audited maintenance operation.
Credential notifications (`PASSWORD_RESET` and `STAFF_PASSWORD_SETUP`) contain
redacted bodies at rest and are excluded from the batch worker. Request a fresh
reset/setup link instead of retrying the persisted placeholder body.

The Rust runtime sends those two templates immediately after their transaction
commits; the notification job and the dashboard retry both skip them. A setup
action that reports an undelivered email needs a new link after the mail problem
is fixed. `POST /api/v1/jobs/notifications` first settles uncertain owned-mail
rows from the gateway's `/v1/status` record and never resends them blindly. Rust
reads the gateway certificate from `OWNED_MAIL_CA_FILE`, falling back to
`NODE_EXTRA_CA_CERTS`, and also supports the `webhook` and `resend` modes.

Rust uploads always go to private local storage. Set `R2_ENDPOINT` (or
`R2_ACCOUNT_ID`), `R2_BUCKET_NAME`, `R2_ACCESS_KEY_ID` and `R2_SECRET_ACCESS_KEY`
on the Rust service while any record still has the `r2` provider; without them
those downloads return 503 and their purge rows stay pending.

Emails in `SUPER_ADMIN_EMAILS` are reserved and cannot be registered through public
trial signup. Provision platform operators through a trusted administrative path.
Demo and trial sessions never receive platform access, even for an allowlisted
email. Check identity ownership before converting an existing allowlisted trial
account to a non-trial workspace.

Demo cleanup requires `DEMO_WORKSPACE_ENABLED=true`, a strong `JOB_SECRET`, and a scheduled `POST` request. Send an empty JSON body with `Content-Type: application/json` on Namecheap/LiteSpeed so the request is not rejected before it reaches Next.js. Demo organizations are marked by `Organization.isDemo`; never purge organizations by slug/name pattern.

Hosted trial organizations are normal tenant workspaces with `Organization.trialEndsAt` set 30 days after registration; they are not marked `isDemo` and must never be removed by the demo cleanup job. Authentication rejects an expired trial until an operator or future billing flow converts it by clearing/updating `trialEndsAt`.

## Backup And Restore

Local backup:

```powershell
npm run backup:postgres
```

Restore:

```powershell
powershell -File scripts/pg-restore.ps1 -BackupPath <dump> -ConfirmRestore
```

Pilot policy:

- Daily backups.
- Keep at least 14 daily backups.
- Keep one weekly backup for 8 weeks.
- Copy production backups outside the Namecheap hosting account.
- Run one restore drill before real patient onboarding and after migration batches.

Restore drill:

1. Create a fresh backup first.
2. Restore into a disposable database.
3. Point staging `.env` to the restored database.
4. Run `npm run typecheck`, `npm run test:smoke`, `npm run test:billing`, and `npm run agent:health`.
5. Only restore over active data after the disposable restore is verified.

## Go-Live Gate

For reviewed maintenance commands, use `scripts/run-owned-app-command.py` with
the exact running revision, a root-owned source directory and an explicit command.
It pins the running image/network namespace and forwards the resolved container
environment through a private pipe. Do not pass Compose source dotenv files to
`docker run --env-file`: Docker preserves literal quotes that Compose removes.
This difference can seal new vault credentials under the wrong key while still
passing an isolated provider probe. Never rotate the shared authentication/vault
master to repair such an activation. Verify actual app reads after configuration.

The integrated roadmap release in PR #68 adds six migrations, including composite
tenant/clinic constraints. Review the exact migration range and run a production
backup through isolated restore/migrate before cutover. The unattended Hostinger
CREATE-only policy must continue to reject this constraint batch until reviewed;
do not delete a deployment marker or change migration checksums to force a retry.
For an explicitly reviewed manual batch, pass `--reviewed-migrations <path>` to
the installed deployer. The root-owned, non-writable-to-others JSON records
`sha`, `previous`, and `migrations` (each changed migration path mapped to its
SHA-256). It must match the entire exact release range and SQL bytes; modified
existing migrations remain forbidden. The timer does not pass this option.
All CI eligibility, backup/isolated restore, candidate and rollback checks still
apply. Review and install deployer changes explicitly outside the release checkout.
Production notification readiness accepts the signed live owned-mail gateway,
configured Resend email or validated HTTPS webhook delivery. Current email uses
owned-mail. Unsupported channels must never be reported as sent.

Run before connecting real patient data:

```powershell
npm run encoding:check
npm run typecheck
npm run agent:audit
npm run build
npm run test:smoke
npm run test:roles
npm run test:actions
npm run test:tenant
npm run test:hardening
npm run test:security
npm run test:billing
npm run test:billing-concurrency
npm run test:patient-files
npm run test:data-integrity
npm run browser:qa
npm run go-live:check
```

Go-live is blocked by:

- cross-tenant data access;
- missing action-level permission on mutation;
- failed auth/session/password reset flow;
- billing reconciliation mismatch;
- unauthorized file access;
- demo fallback in production;
- no verified backup/restore drill;
- active users still accepting test/demo passwords.

## Manual Pilot Smoke

- Owner login.
- Clinic manager login.
- Dentist login.
- Front desk login.
- Billing login.
- Patient login where enabled.
- Create patient.
- Book/check in appointment.
- Create/sign clinical note.
- Create Journey treatment service and record progress.
- Record patient payment to balance.
- Allocate balance to service.
- Issue invoice and print/export.
- Open patient file through protected route.
- Verify patient portal sees only own data.

## Mobile/PWA

Current mobile path is PWA first:

- `/patient-app`
- `/employee-app`

Do not package patient data into an offline static app. Native Capacitor wrapper should point to the deployed HTTPS app after PWA flows are stable.

The additive `20261022000000_global_document_sequence` migration creates only the
FRM/RX global counter table. Apply migrations before deploying the application. Existing
printable identifiers and unique indexes remain intact; first allocation starts above
the maximum existing suffix for its type/year. Gaps are allowed after failed writes.
Organization provisioning now rolls back the entire owner/clinic/default setup on failure
(transaction timeout 60 seconds). Workspace reads no longer recreate or refresh defaults.
No operational reseed is required for this release.
Application failures log an incident UUID, area and an allowlisted database code, without
raw messages, stack traces or patient payloads. Use timestamp/area/incident to investigate.
