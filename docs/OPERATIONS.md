# Operations

Last updated: 2026-12-29

## Local Development

```sh
docker compose up -d                      # PostgreSQL
npm ci
export DATABASE_URL='postgresql://<user>:<password>@127.0.0.1:5432/<database>?schema=public'
export AUTH_SECRET=<32+ characters> JOB_SECRET=<32+ characters>
export DEPLOYMENT_MODE=self-hosted SESSION_COOKIE_SECURE=false TRUSTED_PROXY_PROVIDER=none
export PATIENT_FILE_STORAGE_DIR="$PWD/storage/patient-files" APP_BASE_URL=http://127.0.0.1:5173
cargo run --manifest-path rust-api/Cargo.toml -- --migrate --migrations-dir prisma/migrations
MIGRATIONS_DIR=prisma/migrations STATIC_UI_DIR=dist cargo run --manifest-path rust-api/Cargo.toml   # API on 8080
npm run dev                               # screens on 5173, API calls go to RUST_API_URL (default 8080)
```

`APP_BASE_URL` must be the address in the browser: a save sent from any other
address is refused. To run what production runs, build the screens with
`npm run build:spa`, set `APP_BASE_URL` and `BIND_ADDR` to the same address and open
the Rust service directly. `npm run test:seed-users` adds the smoke accounts to a
disposable database. Health: `/api/v1/readiness`.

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

`compose.selfhost.yml` runs the same image as production. A one-shot `prepare`
service gives the file volume to the app user (1000, mode 0700) and applies the
migrations before the app starts; an installation made with the former Node image
keeps its volumes and its `.env.selfhost`. Other computers on the clinic's network
may save: on a self-hosted server the browser's address must equal the address it
asked for and be a private-network IP or local name. `scripts/self-host-e2e.mjs`
(CI) installs, sets up the first clinic over the network, backs up, loses data,
restores and updates.

Self-host storage:

- PostgreSQL: named volume `codexdentist-postgres`.
- Protected patient files: named volume `codexdentist-files`.
- Backups: `backups/codexdentist-<timestamp>/`.
- Copy backups off the server and run a restore drill before storing real patient data.

Hosted private local storage is opt-in: set `PATIENT_FILE_LOCAL_DURABLE=true`,
`PATIENT_FILE_STORAGE_ROOT=/data/patient-files` (read by the backup operator) and
`PATIENT_FILE_STORAGE_DIR=/data/patient-files` (read by the application). Mount one named volume with label
`com.codexdentist.storage=patient-files`, owned by the app user (10001 in the production image) and mode 0700,
using Compose long-form `volume: { nocopy: true }`. Docker can otherwise copy
image-directory permissions over an empty volume on its next attachment. The
application rejects root-owned, public, read-only, symlinked, temporary or
unmounted durable roots. Never put the file root in a release or public directory.

Install reviewed copies of `scripts/patient-file-backup.py` and
`scripts/deploy-hostinger.py` outside release checkouts before enabling the flag. The deployer briefly pauses only the clinic
app for its coordinated database/file snapshot and always unpauses it after a
dump/archive failure. Restore verification runs afterward without workers or
network access. The file helper checks volume ownership, private modes, archive
paths and every restored checksum; it removes only its labelled disposable
restore volume. Retain the original release backup and private snapshots.

New uploads always go to private local storage. Records that still name the `r2`
provider keep reading from the bucket, so preserve its keys and credentials until
none remain. Rollback must keep the durable volume mounted.
Use the reviewed deployer's `--backup-only` under the same deployment lock for
nightly snapshots. It backs up the actual running revision even if GitHub is
unavailable or a newer main exists, verifies isolated database and file restores,
and writes `backup-verified.json` only after success. It never changes the release
marker, application configuration or image. Install a dedicated root-owned systemd
timer after a successful manual run; preserve all existing backups and deploy timers.

The nightly backup copies are sealed for a recovery certificate whose private key is
kept off the server. Copying them to another place is a step of its own: a server
that is lost must not take its only backups along. Decrypt one copy off-server after
every change to the backup.

## Hosted Deployment

This repository is public. Server names, addresses, folders, unit names, dates of
releases and acceptance records belong to the private runbook that the operator keeps
on the server beside the releases, never to this file. Never put a secret in either.

### Releasing one commit

Production is one container of the image `deploy/Dockerfile.rust-standalone`, behind the
server's proxy, on one named volume for patient files. A job on the server follows `main`
and does the steps below by itself once push CI passes. Commits that change nothing in the
image are skipped, and a failed switch puts the old version back.

**A new migration always waits for an operator**, who reads and rehearses it first. So does
a commit that failed three times, a running version that is not in the history of `main`,
and a switch that was interrupted. When the Dockerfile copies a new path, add that path to
the list the job watches, or changes to it are skipped. Either way, one exact commit is
released at a time:

1. Require successful push CI (`CI` and `Rust API CI`) for that SHA on `main`.
2. Compare `prisma/migrations` with the running revision. Starting the container never
   migrates. Read every new migration before using it on real data.
3. Check out the SHA in a clean tree, build the image, label it with the full SHA and
   keep the build log.
4. Run the data backup and require its report that the restore was verified.
5. With new migrations, restore that backup into a disposable database, apply them there
   with the new image's `--migrate`, and only then apply them to production. They use the
   database's own administrator, read in memory; the application keeps its runtime role.
6. Create a candidate with the live container's exact environment, user, restart policy,
   networks and mounts. Copy the environment in memory; never print it.
7. From the proxy network, require a healthy container, `/api/v1/readiness` with
   `runtime=rust` and the expected migration count, and `/login` with HSTS. Readiness also
   refuses a migration history that differs from the image and a private file folder that
   is not a mounted, writable, app-owned (0700) volume.
8. Save the route, point it at the candidate and verify the public site.
9. Give the old container a rollback name and stop it, then give the candidate the live
   name, which the nightly backup looks for. Verify the public site again.

If step 8 or 9 fails, start the old container, point the route at the address it has now,
restore its live name, verify the public site and only then investigate. Do not restore
an old dump over newer writes. Keep the previous image and container, and stay clear of
the nightly backup. A route that holds a container address must be checked whenever
Docker restarts.

### Migrations

CI accepts additive migrations only: the running release must keep working on the new
schema, because rolling back never undoes a migration. Do not edit an applied migration.

After a migration that failed halfway, inspect the actual objects, row counts, ownership,
constraints and history first. Complete only the missing statements, from the exact SQL of
this repository, and record the migration as applied with the same database administrator.
Take a fresh backup and rehearse the restore before and after.

Restore readiness must use PostgreSQL TCP on `127.0.0.1`. The image's temporary first
server accepts Unix sockets before it shuts down again, so that socket does not prove the
database is ready. Restoring as a superuser alone does not prove that migrations work for
the runtime role: run `test:migration-role-db` after changing that boundary.

`scripts/deploy-hostinger.py` with `--backup-only` is what the nightly backup runs. The
rest of that script released the former Compose service; do not use it to deploy. Run
`python3 scripts/deploy-hostinger.test.py` after changing it.

### Owned email

The mail gateway is the one Node service. Its image is built on `codexdentist:<full SHA>`:

```sh
docker build --label org.opencontainers.image.revision="$SHA" \
  -f scripts/owned-mail/Dockerfile.base -t "codexdentist:$SHA" .
```

- `scripts/owned-mail-services.py` prepares and starts the gateway and its mail server. It
  refuses an existing installation instead of overwriting it, and starts without an
  outgoing route or a published port. `status` verifies images, isolation and networks.
- `scripts/owned-mail-backup.py backup` snapshots the queue, journal and keys and verifies
  a restore; `drill --snapshot <folder>` repeats that. Never start a restored worker to
  test it. The snapshot needs its keys, so keep the whole private folder.
- `scripts/owned-mail-activation.py inspect` compares SPF, DKIM and the reverse name with
  the persistent key and never writes DNS. `enable-outbound` is a separate transition.
- `scripts/owned-mail-app-cutover.py --sha <revision>` reviews the switch of the
  application; `--apply` performs it.

The application needs `NOTIFICATION_DELIVERY_MODE=owned-mail`, `OWNED_MAIL_BASE_URL`, the
gateway's signing secret, a plain sender in `OWNED_MAIL_FROM` and the gateway's public
certificate, read-only, named in `OWNED_MAIL_CA_FILE` (the former `NODE_EXTRA_CA_CERTS` is
still read). Never disable certificate validation, and keep every private key out of the
application's container. Before connecting outgoing mail to a domain, keep its existing
inbound records and its single SPF record.

SENT means the mail server accepted the message, not that it reached an inbox. A lost
acknowledgement stays UNCERTAIN: keep the journal, compare it with the provider's record
and never resend it under a new ID to hide the uncertainty.

### Hosted runtime checks

- `/api/v1/readiness` is public and reports the database and the migrations. Never send job
  secrets to public monitors.
- `.github/workflows/production-health.yml` checks the public pages and readiness every
  hour. A failed run must be investigated before a release or onboarding. It does not
  replace watching the server's CPU, memory, disk, database size, logs and backup units.
- All staff sign in at `APP_BASE_URL/login`; recovery and invitation links use the same
  address. The root host serves the product page, `/signup`, `/features` and `/demo`;
  `docs` redirects to `/docs`, `odontogram` serves the standalone chart, and former
  workspace subdomains redirect to the root application.
- With a proxy such as Cloudflare in front, keep TLS strict to the origin, preserve mail
  records when changing DNS, and never cache signed-in routes or patient data.
- Trial sign-up follows the runtime `DEPLOYMENT_MODE` / `TRIAL_SIGNUP_ENABLED`, never the
  build. Setting it off is the emergency switch and refuses new registrations.

## Production Environment

Required:

- `DEPLOYMENT_MODE=hosted`: enables the hosted product surface, including public trial signup. Set `TRIAL_SIGNUP_ENABLED=false` only as an explicit emergency kill switch for new registrations.
- `DATABASE_URL`: managed PostgreSQL, not localhost.
- `APP_BASE_URL`: final HTTPS URL.
- `AUTH_SECRET`: unique random value, at least 32 characters.
- `JOB_SECRET`: unique random value, at least 32 characters.
- `TRUSTED_PROXY_PROVIDER`: `cloudflare` only when the origin accepts traffic through Cloudflare; use `reverse-proxy` for a controlled local proxy and `none` for direct access.
- `DEMO_AUTH_ENABLED=false`.
- `PATIENT_FILE_STORAGE_DIR` on a mounted private volume; readiness refuses anything else.
- All of `R2_BUCKET_NAME`, `R2_ACCESS_KEY_ID`, `R2_SECRET_ACCESS_KEY` and `R2_ACCOUNT_ID` or `R2_ENDPOINT` while records still name the `r2` provider, otherwise none.
- Notification provider webhooks and signing secrets before real reminders are enabled.

New staff accounts use one-time setup links from `/settings`; links expire after 24 hours. Shared passwords such as `demo1234` must not be active for real staff.

Self-host HTTP is suitable only on a trusted, isolated LAN. For guest Wi-Fi, shared networks, remote access, or real patient data crossing untrusted devices, terminate TLS at a controlled reverse proxy and set `SESSION_COOKIE_SECURE=true`; do not expose port 3000 directly to the Internet.

## Jobs

Call with `POST` plus `x-job-secret: <JOB_SECRET>` or `Authorization: Bearer <JOB_SECRET>`.

Jobs run only where an operator schedules them; an installed route does not mean a
schedule. On the hosted server the owner decided to leave `notifications` and `recalls`
unscheduled, so appointment and recall reminders are not sent there. Password emails do not
depend on these jobs. Review what would be sent, and to whom, before scheduling either one.

Recommended schedules where the jobs are enabled:

- `/api/jobs/notifications`: every 5 minutes.
- `/api/jobs/recalls`: daily before clinic opening.
- `/api/jobs/demo-cleanup`: hourly only where demo workspaces are enabled.
- `/api/jobs/patient-file-gc`: staged/purge cleanup and expired-file retention;
  activate its schedule only after reviewing the configured retention policy.

Review the retention and restore policy before activating file deletion.

Failed notification webhooks become `FAILED` rows and should be retried/triaged from Dashboard.

Notification workers atomically claim due rows as `PROCESSING` before delivery.
Both batch and immediate delivery reject rows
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

Demo cleanup requires `DEMO_WORKSPACE_ENABLED=true`, a strong `JOB_SECRET`, and a scheduled `POST` request. Demo organizations are marked by `Organization.isDemo`; never purge organizations by slug/name pattern.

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
- Copy production backups off the VPS.
- Run one restore drill before real patient onboarding and after migration batches.

Restore drill:

1. Create a fresh backup first.
2. Restore into a disposable database.
3. Point staging `.env` to the restored database.
4. Run `npm run test:smoke`, `npm run test:billing`, `npm run test:data-integrity` and `npm run agent:health` against a server on that copy.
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

Production notification readiness accepts the signed live owned-mail gateway, configured
Resend email or validated HTTPS webhook delivery. Unsupported channels must never be
reported as sent.

Before connecting real patient data, the release commit must have green CI (which
runs every suite in `docs/QA_PLAYBOOK.md`), and with the production settings loaded:

```sh
npm run readiness:check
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
