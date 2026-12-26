# Codexdentist QA Playbook

P1 core acceptance uses DATABASE_URL on an owned disposable database and the Rust test binary via TEST_RUST_BINARY. Run npm run test:p1-core to verify rescheduling with stale and overlap rejection, clinical notes, all odontogram stages, grouped tooth services, progress, receipt and invoice collection, refund idempotency, and the patient due amount after refund. Set QA_OUTPUT to a private directory for responsive schedule screenshots.

Last updated: 2026-12-17
Status: ACTIVE

Nightly CI keeps the same dependency audit thresholds as release CI. Its audit
reads current advisory data, so a previously green commit can fail after a new
advisory is published. The Effect override addresses GHSA-7589-6fvf-x4pw through
the supported 3.x security patch. `effect-security.test.cjs` checks valid template
decoding and bounded rejection of hostile input in a disposable subprocess.

Scheduling concurrency acceptance runs `NODE_ENV=test npm run test:audit-db`
against an explicit disposable loopback PostgreSQL database. Four uniquely owned
synthetic workspaces execute together. Each holds a real provider advisory lock,
observes an actual waiting database session and proves no appointment commits
before release; after release one booking wins and its cross-clinic competitor
returns a domain conflict. Cover shared provider/chair races, adjacent slots,
tenant denials and notification claims. Await all pending commands before fixture
cleanup, including when the wait assertion fails; never delete another workspace.

This playbook implements the closed-loop quality process defined in `docs/PROJECT_CONTEXT.md`:

```text
baseline -> implement -> audit -> classify -> fix -> re-audit -> repeat -> phase exit
```

A passing build alone is not enough. Every changed high-risk boundary must pass its focused negative/regression tests before a phase can close.

Owned email changes require `npm run test:owned-mail`, `python3
scripts/owned-mail-services.test.py`, `NODE_ENV=test npm run test:owned-mail-db`
and `NODE_ENV=test npm run browser:owned-mail`, with explicit loopback disposable
PostgreSQL. The unit/HTTP gates use actual TLS SMTP with an isolated local
certificate, signed requests and encrypted SQLite, not a cloud inbox. Cover
header injection, foreign receipts, concurrent workers, credential redaction,
lost SMTP acknowledgements without replay, corrupted payloads, expiry and
networkless restoration of the idempotency state. Test-only SMTP must never
pass a production readiness check. Re-run the same tests on the built Node 22
Linux image; the fixture's recipients are restricted to `.test`/`.invalid`.
Full-app acceptance requests a reset, consumes the actual captured one-time
link, signs in again and inspects settings at 1440/390/320. No real user,
patient message or external destination enters this test. DNS and actual MTA
queue/delivery/backup acceptance are separate production gates. Run `sudo -n
python3 scripts/owned-mail-linux.py --image codexdentist:ci --source "$PWD"
--output /tmp/codexdentist-mail-proof` for pinned real Maddy with no external network.
It checks actual DKIM cryptography/tampering, sender restrictions and idempotency,
then cold-snapshots both disposable volumes and restores them without workers.
Verify private modes, every checksum, SQLite integrity and the encryption-key
probe; corrupted archives/keys must fail before recovery. Backup-failure tests
must prove all previously active services get a restart attempt. These private
test outputs contain synthetic keys and must not be uploaded as public artifacts.
They must remain outside the source/build tree (CI uses `RUNNER_TEMP`); the
operator rejects an in-tree destination. Never broaden their private permissions
to let a build tool scan them.
App transport cutovers additionally run `python3 scripts/owned-mail-app-cutover.test.py`:
verify both existing YAML sequence styles, quote-preserving dotenv updates,
complete resolved/runtime deltas, exact-image/private-volume preservation,
read-only public CA forwarding and rollback that refuses concurrent edits. A
successful SMTP submission is insufficient: for a specifically approved external
test compare the actual inbox Message-ID/nonce and SPF/DKIM/DMARC result. Do not
repeat a consumed one-message approval or send real credential/patient mail for
QA. After configuration change, run independent go-live/readiness and compare the
financial baseline; inspect actual owner mail Settings at 1440/390/320 without
submitting another email. Password reset/consume/signin remains covered by the
disposable full-app actual TLS gate, not by changing a real owner's password.

Production tenant activation must stage both encrypted bindings disabled, inspect
the two provider hooks, then enable them through the normal scoped settings API.
Check both owner scopes, both API credentials, actual provider-to-core strict TLS,
and denial of the other tenant's callback secret. An eventless callback may prove
authentication rejection/acceptance, but cannot prove consent reconciliation or
advance the valid-notification timestamp. Use the separately accepted synthetic
full-app ceremony for signed-PDF/import/replay evidence. Inspect both production
Settings panels at 1440/390/320 with blank secret fields and persistent enabled
state after reload. Revoke only generated short-lived review sessions.

Diagnostic output must omit command arguments and environment values. If a
credential appears in technical output, replace that exact credential and its
consumers, verify rejection of the prior value, and take a fresh restored,
encrypted recovery copy. Preserve affected images, volume identities, network/
port boundaries and unrelated credentials. Authenticated consumer health must
pass after the change; a running container alone is insufficient.

`python3 scripts/owned-mail-attachments.test.py` checks the exact MIME size and
buffering delta and denies changes to sender, TLS, keys, mounts, images, ports
and networks. The existing real-Maddy Linux gate additionally delivers a 1MB
synthetic PDF, compares its complete bytes and rejects declared SMTP
oversize without allocating a large body; its outbound sink stays networkless.
Run `sudo -n python3 scripts/owned-mail-runtime-linux.py --image codexdentist:ci
--output "$RUNNER_TEMP/codexdentist-mail-runtime"` for actual Compose recreation.
Trace labels are diagnostic metadata, not sole ownership proof; exact project,
service, instance, name, image, configuration and networks must still match.
Mail recovery tests require active attachment acknowledgement/originals in the
snapshot and reject partial or rolled-back transitions before stopping workers.

Mail activation regressions must deny duplicate SPF, a foreign persistent DKIM
key, wrong forward/reverse identity, edited configuration, failed backup and
nonempty initial queues. Startup/readiness failure must restore both original
files and restart the original stage. Assert that only SMTP gains egress and
that this transition neither sends mail nor changes core transport settings.

Durable storage changes require `test:durable-files`, `python3
scripts/durable-files-ops.test.py`, `NODE_ENV=test npm run test:durable-files-db`
and `NODE_ENV=test npm run browser:durable-files` with explicit disposable
loopback PostgreSQL. After building the Linux image, run `python3
scripts/durable-files-linux.py --image codexdentist:ci --source "$PWD" --output
output/durable-linux`. It creates only uniquely labelled, network-isolated test
containers/volumes, exercises actual non-root mounted reads, stream cancellation,
root/read-only/unmounted denials, S3-to-local CLI retries and checksum failures,
then restores the snapshot into another networkless volume. The database gate
checks one concurrent winner, stale/foreign rejection, unchanged clinical metadata
and retention targeting the relocated stage. Inspect synthetic upload evidence
at 1440/390/320px. An unauthenticated file request must answer 401 without
returning bytes; foreign-tenant requests remain 404. Production acceptance must
verify the existing file's checksum through its protected route and prove a fresh
database-plus-file restore, not only a successful empty-volume probe.

`browser:durable-files`, `browser:owned-mail`, `browser:bank-transfer` and
`browser:landing` drive the real server and the built `dist`; the first two start
their own copy (`API_BINARY` names the binary), the others use the running one.
`npm run test:money-rules` and `npm run test:clinic-rules` check the rules through
the same server, each on tenants it creates: voids, refunds, corrections,
commission races and dashboard/report agreement; then booking, stock, lab,
sterilization, bank codes, attached files, retention and notification claims.
`npm run test:platform-rules` checks what holds everywhere: operator addresses,
all-or-nothing sign-up, screens that only read, exact money and dates, and printed
numbers. `test:billing` and `test:data-integrity` then inspect what the suites left.
Every form with a file field must store the file with its record or refuse both.
A mail server that presents any certificate but the configured one must be refused.

Offline bank transfer QR and credential vault changes require `npm run test:bank-transfer`,
`NODE_ENV=test npm run test:integration-vault-db` with explicit loopback `DATABASE_URL`,
and `NODE_ENV=test npm run browser:bank-transfer`.

Shared sign-in changes require `test:audit`, `test:tenant` and `browser:trial-signup`: verify root-host login/session, patient isolation between two organizations on the same host, ignored client-supplied organization scope, host-only cookies, shared recovery/setup links, legacy deep-link redirects, signup, re-login and expired-trial rejection. The trial browser maps the shared hostname to disposable loopback and captures desktop/mobile login and dashboard evidence under `output/workspace-qa/shared-login`.

For clinic permissions, signup/recovery, scheduling, notification delivery, or mobile
dependency changes, run `npm run test:audit` and `npm audit --audit-level=high`.
Run `NODE_ENV=test npm run test:audit-db` against a disposable PostgreSQL database on
loopback after applying migrations. This invokes the actual scheduling and delivery
functions, races provider/chair bookings and batch/immediate notification workers,
and verifies credential emails cannot be sent from redacted persisted bodies.
The database tests create and clean up only their own randomly identified workspace.
CI runs both suites; a mock-only race test is insufficient for these database boundaries.

Run `NODE_ENV=test npm run test:seed-ledger-db` on disposable loopback PostgreSQL
after seed changes. Synthetic paid invoices must have matching payments, receipt
totals and allocations; repeat seed bookkeeping must be idempotent and refuse
non-fixture payment history. `prisma/seed.js` refuses production, missing explicit
database configuration and remote database hosts. Never run it to repair live
opening balances: historical fixtures require a separate provenance review.

Revenue changes also run `test:financial-ledger-db`. The runner creates a uniquely
named loopback database, applies the full migration history, exercises actual
Revenue commands and removes only that generated database. Cover paid void/replay,
two intentional partial refunds, same-intent and shared-receipt races, commission
generation racing refund, first generation after a refund, fixed fees, unsafe
adjustment denials and tenant/clinic permissions. `test:billing` also reconciles
invoice paid amounts to signed payment totals. `browser:qa` includes the refund
form, exact Server Action replay, a new intentional refund after refresh, and the
visible refunded-void denial at 1440/390/320px. No provider or real money is used.
`rust-api/tests/audit_regressions.rs` runs the real Rust binary against a disposable
seeded database and a local mail/object stub. Keep it green for changes to password
email, payroll scope, salary authority, uploads, R2 reads or serializable handlers.
The financial database runner also holds each transaction before its first read
to prove both void/generation commit orders. Commission basis snapshots are
atomic evidence; transaction start or receipt-update times are not substitutes.

Deployment principal changes require `python3 scripts/deploy-hostinger.test.py`
and `NODE_ENV=test npm run test:migration-role-db`. The PostgreSQL regression
reproduces REFERENCES denial under a limited runtime role, checks the empty
partial artifact, completes the exact canonical FK suffix as migration admin,
and proves new owner-created tables keep runtime CRUD without granting core
REFERENCES or elevated roles. The restore drill must verify both migrated schema
and limited runtime access; data restored with `--no-owner --no-acl` alone cannot
verify production permission parity.

After demo lifecycle or organization-purge changes, run `NODE_ENV=test npm run
test:demo-cleanup-db` against disposable loopback PostgreSQL. It creates an expired
demo with an invoice, invoice item, receipt and linked allocation, exercises the
real purge SQL under billing constraints, and proves an unrelated tenant survives.

## 1. Universal Baseline Gate

Run before and after every non-trivial phase/change:

```bash
npm run encoding:check
npm run typecheck
npm run lint
npm run agent:audit
npm run test:security
npm run test:tenant
```

For changes that can affect bundling, routes, server/client boundaries, runtime imports, or public artifacts, also run:

```bash
npm run build:spa
npm run test:smoke
```

`test:smoke`, `test:roles`, `test:actions`, `test:tenant`, `test:security-runtime`,
`test:integration`, `test:settings-forms`, `test:patient-files`, `test:api-contract`
and `browser:qa` run against the production server: the release `codexdentist-api`
binary serving `dist/` (CI job `g7-standalone-e2e`). Point `TEST_BASE_URL` and
`BROWSER_QA_BASE_URL` at it. `test:actions` fails when a mounted action has no row in
its role table, and `test:integration` fails when a mounted action has not succeeded
once, because a statement the database refuses only shows when it runs. A new action
needs both.

For visible workflow/layout changes, also run:

```bash
npm run browser:qa
```

Journey selection changes require the actual composer regression and real-browser
navigation checks: valid patient -> unknown/out-of-scope/cleared URL hides editable
content immediately, including stale topbar identity; Back restores the
same comments, attachments and temporary treatment targets. A hidden record must
pause native media and leave no open native modal or inert background. Actual
patient lookup navigation, Back/Forward and reload must
open the intended record. A different patient must not inherit a comment, file
selection, treatment draft or pending dialog. Exercise desktop/mobile states and
inspect fresh captures. Native history transitions test the mismatch guard;
positive navigation must also fetch the server-scoped workspace normally.

Do not suppress a failing safety test to complete a phase. Classify the failure, fix it, and repeat the relevant gate.

### Public landing page

Run `npm run browser:landing` against a disposable local production build after landing changes.
The gate captures eight viewport profiles (320-1920px, including landscape), all three
story states, mobile navigation and FAQ states. It checks keyboard navigation,
contrast, overflow, resource errors, links and no-JavaScript progressive enhancement.
Screenshots and a commit-bound report are uploaded by CI as `landing-qa-<sha>`.
Review the actual screenshots before merging; automated checks are not a visual sign-off.
The shared demo/docs/features styling and root hostname routing must stay intact.

## 2. Finding Severity

- **Blocker**: cross-tenant access, authorization bypass, PHI exposure, data loss/corruption, billing reconciliation/concurrency failure, destructive migration without safe restore, provider bypass of canonical application boundary, or broken production boot for the changed path.
- **High**: violated documented domain invariant, missing idempotency on externally retried mutations, protected-file lifecycle failure, incorrect clinical history/revision behavior, or architecture dependency that allows core business rules to be bypassed.
- **Medium**: maintainability/design defect that violates the target architecture or creates likely future duplication but does not currently expose/corrupt data.
- **Advisory**: improvement that does not violate the current phase exit criteria.

Phase exit requires zero unresolved Blocker/High findings and no Medium finding that violates an explicit exit criterion.

## 3. Change-to-Gate Matrix

| Changed surface | Required focused gates |
| --- | --- |
| Documentation / architecture tooling only | `encoding:check`, `typecheck`, `agent:audit`; manually compare docs and checker rules for consistency. |
| Shared UI / CSS / shell | universal gate + `build`; add `browser:qa` for responsive/layout/interaction changes. |
| Route / Server Action / route handler | universal gate + `build` + `test:smoke`; add affected domain and browser gates. |
| Permission / auth / tenant scope | `test:roles`, `test:actions`, `test:tenant`, `test:security`, `test:security-runtime`, plus affected smoke tests. |
| Revenue / billing | `test:billing`, `test:billing-concurrency`, `test:data-integrity`, `test:tenant`, `test:security`. |
| Journey / clinical | `test:integration`, `test:tenant`, `test:security`, `test:data-integrity`, affected odontogram/manual checks, `browser:qa` when UI changes. |
| Patient files / storage | `test:patient-files`, `test:tenant`, `test:security`, `test:data-integrity`; add lifecycle/reconciliation tests for staged-file work. |
| Compensation / payroll | `test:compensation`, `test:source-commission`, `test:data-integrity`, `test:tenant`. |
| Prisma schema / migrations | universal gate + affected domain tests + migration review + backup/restore consideration; never use reset to make a migration pass. |
| Integration inbox/outbox/provider | universal gate + new provider/inbox/outbox idempotency tests + affected domain gates + `test:data-integrity`. |
| Deployment / self-host | `build`, `readiness:check`, self-host compose/build checks, and relevant health/restore checks from `OPERATIONS.md`. |

## 4. Architecture Audit Contract

`npm run agent:audit` must enforce the active target architecture without assuming that legacy code has already been migrated.

New architecture roots:

```text
src/shared
src/domains
src/features
src/infrastructure
src/integrations
src/workspaces
```

Required principles:

- `shared` remains business-agnostic.
- `domains` cannot depend on Next.js, Prisma, provider SDKs, app routes, workspaces, or concrete infrastructure.
- `features` cannot depend on app/workspace UI or concrete provider adapters.
- `infrastructure` does not depend on app/workspace UI and does not own product workflow policy.
- `integrations` cannot depend on app/workspace UI and cannot directly import Prisma/core DB implementations to mutate canonical domain records.
- `workspaces` cannot depend on app routes, Prisma/storage implementations, or concrete provider adapters.
- `app` is the allowed composition/transport layer.
- Existing `src/components`, `src/modules`, and broad `src/lib` remain migration territory. Do not add a route-specific migration exception or a legacy component name as the architecture target.

Architecture checks should become stricter as code is migrated, not by retroactively declaring all baseline legacy code invalid.

## 5. Phase 0 Gate — Context And Enforcement Reset

Required evidence:

- `PROJECT_CONTEXT.md` explicitly supersedes prior product/refactor contexts.
- `AGENTS.md`, this playbook, and the architecture checker agree on the same target layers.
- No active QA instruction requires the retired `/today`, `/work`, `/patients/[patientId]`, `/operations/finance` migration plan.
- Architecture tooling has no active `DentalSuite/AppViewPage` migration rule.
- `infrastructure` and `integrations` are recognized by architecture tooling.
- Obsolete deploy-target wording is removed when it can be mistaken for current direction.

Commands:

```bash
npm run encoding:check
npm run typecheck
npm run lint
npm run agent:audit
```

If one fails, fix and rerun all three before Phase 0 closes.

## 6. Phase 1 Gate — Application Boundary

For each migrated use-case:

1. Verify the Server Action/route handler performs transport concerns only: parse, authenticate, dispatch, map response/revalidate/redirect.
2. Verify business rules live in one application command/use-case.
3. Verify authorization and tenant/clinic scope cannot be skipped by another transport.
4. Verify a job/webhook/API could invoke the same application command without importing UI code.
5. Search for duplicated old mutation logic and remove/delegate it once safe.

Revenue migration must pass:

```bash
npm run test:billing
npm run test:billing-concurrency
npm run test:data-integrity
npm run test:tenant
npm run test:security
```

Journey/file migration must pass:

```bash
npm run test:integration
npm run test:patient-files
npm run test:data-integrity
npm run test:tenant
npm run test:security
```

## 7. Phase 2 Gate — Integration Substrate And File Lifecycle

Add automated tests for at least:

- tenant-scoped `IntegrationConnection` and `IntegrationCredential` vault isolation;
- staged file created but DB commit fails;
- staged object reconciliation/garbage collection;
- committed protected file remains inaccessible across tenant/clinic boundary.

Run affected schema/data integrity and protected-file suites after every fix.

## 8. Native Dental Operations Gate

`operations-workspace-qa.mjs` runs under `browser:qa` on a disposable loopback
app/database. It creates a lab case through delivery, creates an instrument and
cycle through release, checks tenant/clinic membership and audit counts, and
captures 1440/390/320px states. Global operators explicitly choose an authorized
clinic for sterilization; server commands validate that scope independently.
Lifecycle tests also exercise a non-UTC PostgreSQL session: naive timestamps
and leases use UTC expressions without changing historical migration checksums.

For Lab/Sterilization or other native dental capabilities:

- use canonical Organization/Clinic/Patient/Staff references rather than creating parallel identities;
- permissions are server enforced;
- audit trail exists for clinically/operationally significant transitions;
- Journey gets a projection/event only where useful; Journey does not become owner of the entire module;
- inventory/material effects remain transactionally and tenant safe;
- no imported PMS becomes a second source of truth.

Run tenant, action permission, data-integrity, smoke, and browser gates plus feature-specific tests.

## 9. Release Hardening Gate

Before real patient data or a production release after migration batches, run the full relevant regression suite, including at minimum:

```bash
npm run encoding:check
npm run typecheck
npm run lint
npm run agent:audit
npm run build
npm run test:smoke
npm run test:roles
npm run test:actions
npm run test:tenant
npm run test:security
npm run test:security-runtime
npm run test:hardening
npm run test:billing
npm run test:billing-concurrency
npm run test:patient-files
npm run test:data-integrity
npm run test:compensation
npm run test:source-commission
npm run browser:qa
npm run go-live:check
```

Also run the self-host packaging and restore drill in `docs/OPERATIONS.md` when migrations, storage, deployment, or infrastructure changed.

## 13. High-Risk Manual Regression Checks

Automated tests do not replace these targeted observations when the corresponding workflow changes:

- Journey opens the intended patient and preserves chronological clinical history.
- Odontogram FDI mapping, stage independence, revision conflict behavior, multi-selection, and treatment-target separation remain intact.
- `odontogram-surface-toggle-qa.mjs` runs in `browser:qa` against the public chart
  with fresh browser storage. At 1440/390/320px it verifies repeat click/tap and
  Enter/Space clear the active surface condition, neighbouring faces survive,
  chart/inspector state agrees, a different condition replaces the prior one,
  Undo restores a cleared face, and both marking and clearing survive reload.
- Billing receipts, allocations, partial invoices, refunds and unallocated credit reconcile after refresh and concurrent operations.
- Protected patient files cannot be fetched by another organization, inaccessible clinic, or unrelated patient portal account.
- Staff/role administration cannot demote/disable protected equal-or-higher authority incorrectly and preserves at least one active owner.
- Patient portal shows only the linked patient's data and future actionable appointments.
- Vietnamese operational copy renders without mojibake and critical layouts do not horizontally overflow at supported mobile widths.

## 14. Audit Loop Record

Do not create a permanent session log. For each phase/PR, the PR description or commit evidence should state succinctly:

- baseline gates run;
- implementation scope;
- findings discovered;
- fixes applied;
- final gates rerun;
- any advisory explicitly deferred without violating exit criteria.

Git history/PR discussion is the change record. The active docs remain concise sources of current truth.
### Narrative workspace and typography gate

`npm run browser:qa` also exercises the operational journal in Vietnamese at 1440px and 390px, with a 320px record/form check. Keep the record, appointment, receipt, section-navigation, native-dialog and keyboard-tab workflows in `scripts/workspace-redesign-qa.mjs` executable. Screenshots and the report belong to `output/workspace-qa/review` and are CI artifacts, not production data.

The font gate uses Chromium's actual glyph-to-font report for composed and decomposed Vietnamese accents; a CSS family name alone is not proof. Body text uses self-hosted Be Vietnam Pro and editorial headings use self-hosted Noto Serif through `next/font`. Do not restore machine-dependent font loading or browser font-CDN requests. Review fresh desktop/mobile captures after typography or responsive changes.

Operational modal surfaces must use `OperationalDialog`/`WorkspaceDialog`, not a div with `aria-modal`. `WorkspaceTabs` preserves each module's existing selection handlers while supplying roving focus and arrow/Home/End navigation. The associated source guards and keyboard unit checks run with `test:workspace`; real-browser checks remain the interaction evidence. Keep section numbers distinct from clinical stages and preserve the independent odontogram snapshots.

Workspace route smoke covers every key in `workspaceStories`, including
Lab, Sterilization and the Clinical/Treatment Journey aliases. Compare the decoded
visible h1 against its bilingual functional title. Retain route security headers
and authenticated billing/payroll export/print checks.

The Dashboard chain regression in `workspace-narrative-qa.mjs` requires an explicit
loopback PostgreSQL URL and `NODE_ENV=test`. It creates two unique synthetic
chains, temporarily assigns two existing owner-accessible seeded clinics, then
requires the actual selector and checks both selected-chain summaries/details
against the clinic cards. Global task/risk/staff panels retain explicit scope and
unchanged values. Cleanup restores only matching fixture assignments, deletes
only its own chains and disconnects even after failure. An absent selector fails
the test. Keep ordinary native-dialog, patient-selection, storage-denial and
keyboard checks in the existing browser suite.

Dashboard financial reads (#117) run `node --test scripts/dashboard-production.test.cjs`
(also included in `test:audit`). The source-loader tests replace only I/O and
exercise the real Dashboard/Reports loaders, suite mapping and bilingual metric
markup: nonzero prior-day UTC+7 MTD production, DRAFT/non-VOID invoices, inclusive
final-millisecond invoices/receipts and next-day-midnight exclusion, calendar
round-trip validation (invalid/valid leap days), valid custom/reversed ranges and
independent invalid-input fallbacks, full-history receivables, gross receipts versus refunds/deposits/credit
applications, clinic/tenant/empty scope and chain selection without other loaded
workspaces. Preserve assignment-aware Dashboard role access. Before release,
independently verify these reads against disposable PostgreSQL and exercise both
chain totals plus the explicit MTD label at 1440/390/320px in the running app.
Source/markup checks do not replace database or rendered-browser evidence.
The P3 executive reporting gate also checks actual operating profit against
disposable receipts, organization and clinic-scoped expense entries, paid
payroll, and received purchase-order lines. Verify the overall margin and each
chain rollup use the same UTC+7 period and that organization-level costs remain
visible in the total without being assigned to a chain.
P4 requires `npm run test:ai-native`, workspace QA and `node scripts/p4-assistant-e2e.mjs`
after building the SPA and Rust binary. Use NODE_ENV=test and a migrated,
disposable loopback PostgreSQL database named p4_test. The test creates a
synthetic organization per role. Check dentist landing, forbidden assignment,
lab and sterilization context. Verify bilingual intents, unknown queries, scoped
links, dashboard versus inbox counts, mobile layout, no external request,
no write on discard and one authorized task after confirmation.
The legacy billing concurrency smoke uses the app's bounded serializable retry
helper, including backoff and structured adapter conflicts. Await both writers
before fixture cleanup, including failures; a separate immediate retry loop can
exhaust before the other transaction commits and obscure the financial assertions.

`test:workspace` also covers patient matching, composition/modifier keyboard handling,
and denied/quota-limited browser storage. `browser:qa` runs
`scripts/workspace-interaction-qa.mjs` only against a disposable loopback test app:
verify Arrow/Enter/Escape lookup behavior, persistent patient-directory selection
through reload/Back/Forward and clearing selection before reload,
native patient-menu modality/focus return, mobile empty-directory scrolling at
320/390/820px, and usable workspace/forms when storage property access throws.
The form-storage check never submits patient data. Reports and fresh screenshots
are under `output/workspace-qa/interaction-audit` in the browser CI artifact.
For client-side navigation, await the intended URL and visible destination before
asserting state; `networkidle` alone can describe the previous route.

Run `npm run test:maintainability` after query, parser, provisioning, command or UI
composition changes. This covers private staff DTOs, read-only getters, bootstrap
rollback, money/calendar validation, scope memoization, negative architecture fixtures,
all 44 command permission denials and sanitized diagnostics. It also enforces bounded
composers/models/commands and canonical shared helpers. TypeScript rejects unused locals
and parameters. Positive source guards follow actual composition imports; negative
transport guards inspect transport files alone.
Run `NODE_ENV=test npm run test:maintainability-db` against migrated disposable
PostgreSQL on loopback. It races native global sequence initialization, verifies private
profile fields stay out of clinical payloads, proves bootstrap rollback, and checks
repeat provisioning preserves customized inactive forms. CI also runs full runtime and
browser suites. Ordered legacy CSS imports keep their cascade (hash regression). Retiring a rule updates
that hash and needs a before/after comparison of computed styles across every screen; a second test rejects
classes the application no longer produces;
new styles belong in the owning workspace stylesheet. `test:workspace` also rejects a second
component set and hand-written primary, secondary, danger or icon buttons outside `src/shared/ui`.

`browser:qa` also runs `scripts/money-input-browser-smoke.mjs` on a disposable
loopback app/database. It types amounts one key at a time in uncontrolled receipt
and controlled allocation inputs, checks grouping on blur, caret edits, decimal
suffixes and native rejection of invalid text, then reconciles two actual receipts
and two separate invoices against PostgreSQL. Keep this keyboard coverage:
`fill()` and direct Server Action tests do not reproduce caret/formatting defects.
