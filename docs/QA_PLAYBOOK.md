# Codexdentist QA Playbook

Last updated: 2026-12-26
Status: ACTIVE

This playbook implements the closed-loop quality process defined in `docs/PROJECT_CONTEXT.md`:

```text
baseline -> implement -> audit -> classify -> fix -> re-audit -> repeat -> phase exit
```

A passing build alone is not enough. Every changed high-risk boundary must pass its focused negative/regression tests before a phase can close.

## 0. Where Each Suite Runs

Every suite below runs in CI on every pull request; none may be skipped to get green.
They write synthetic records, so they accept only a loopback server and an explicit
disposable loopback database with `NODE_ENV=test`.

| Job | What it proves |
| --- | --- |
| `verify` (`ci.yml`) | encoding, types, lint, screens, layer rules, dependency audits, migration safety and grants, seed ledger, disposable restore, mail gateway on its real image, self-host install to restore |
| `rust-api` | format, clippy, unit tests, `tests/*.rs` against the real binary and PostgreSQL, published contracts |
| `g7-standalone-e2e` | every server and browser suite against the release binary serving `dist/`, then the production image itself |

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
A suite that signs up a clinic sends its own `x-forwarded-for`, because sign-ups are
limited per address.

Rules these suites must keep proving:

- **Races**: two bookings for one provider or chair, two refunds or voids, a refund
  against commission generation, and two notification workers each have one winner. Await
  both writers before cleaning a fixture, and delete only your own tenant.
- **Notifications**: a credential email is never sent from its redacted stored body; an
  uncertain delivery is settled from the gateway's record and never sent again blindly.
- **Files**: a rejected or failed save leaves no file; retention never removes what a
  record still names. Without a sign-in a file answers 401, another organization's 404.
- **Sign-in**: host-only cookie, organization scope from the session only, legacy deep
  links redirect, an expired trial is refused, recovery and setup links work once.
- **Forms with a file**: the file is stored with its record or both are refused.
- **Mail server**: any certificate but the configured one is refused.

**Owned mail** (`scripts/owned-mail`): `test:owned-mail`, the three
`scripts/owned-mail-*.test.py` files, then on the built image `owned-mail-linux.py`
(real Maddy, DKIM, cold snapshot and restore without a network) and
`owned-mail-runtime-linux.py` (Compose recreation). Private outputs hold synthetic keys:
keep them outside the source tree and never upload them. Production activation is a
separate, reviewed step: `scripts/owned-mail-activation.py inspect` first, one approved
external message at most, and its arrival compared by Message-ID and SPF/DKIM/DMARC.

**Backups and storage**: `python3 scripts/durable-files-ops.test.py` and
`python3 scripts/deploy-hostinger.test.py`. Production acceptance needs a fresh
database-plus-file restore, not an empty-volume probe.

**Seed data**: `npm run test:seed-ledger-db`. `prisma/seed.js` refuses production, a
missing database setting and a remote host. Never run it to repair live balances.

**Deployment principal**: `npm run test:migration-role-db` reproduces the limited runtime
role; a restore as superuser alone does not prove production grants.

Diagnostic output must omit command arguments and environment values. If a credential
appears in output, replace it and everything that uses it, and verify the old one fails.

`rust-api/tests/audit_regressions.rs` runs the real Rust binary against a disposable
seeded database and a local mail/object stub. Keep it green for changes to password
email, payroll scope, salary authority, uploads, R2 reads or serializable handlers.

## 1. Universal Baseline Gate

Run before and after every non-trivial phase/change:

```bash
npm run encoding:check
npm run typecheck
npm run lint
npm run test:workspace
npm run test:maintainability
npm run contracts:verify
cargo clippy --manifest-path rust-api/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path rust-api/Cargo.toml --lib
```

For changes that can affect bundling, routes, permissions or public artifacts, also run:

```bash
npm run build:spa
npm run test:smoke
npm run test:tenant
npm run test:security-runtime
```

`test:smoke`, `test:roles`, `test:actions`, `test:tenant`, `test:security-runtime`,
`test:integration`, `test:settings-forms`, `test:patient-files`, `test:api-contract`,
the rule suites above and `browser:qa` run against the production server: the release `codexdentist-api`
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
| Documentation / tooling only | `encoding:check`, `typecheck`, `lint`. |
| Shared UI / CSS / shell | universal gate + `build:spa`; add `browser:qa` for responsive/layout/interaction changes. |
| HTTP route or handler | universal gate + `test:smoke`, `test:api-contract`, `test:actions`; add affected domain and browser gates. |
| Permission / auth / tenant scope | `test:roles`, `test:actions`, `test:tenant`, `test:security-runtime`, `test:platform-rules`, plus affected suites. |
| Revenue / billing | `test:money-rules`, `test:billing`, `test:data-integrity`, `test:tenant`. |
| Journey / clinical | `test:integration`, `test:clinic-rules`, `test:tenant`, `test:data-integrity`, `test:p1-core`; `browser:qa` when UI changes. |
| Patient files / storage | `test:patient-files`, `test:clinic-rules`, `test:tenant`, `browser:durable-files`, `durable-files-ops.test.py`. |
| Compensation / payroll | `test:money-rules`, `rust-api/tests/audit_regressions.rs`, `test:data-integrity`, `test:tenant`. |
| Prisma schema / migrations | universal gate + affected suites + `check-migration-safety.mjs` + backup/restore consideration; never use reset to make a migration pass. |
| Integration provider | universal gate + `browser:bank-transfer` or the owned-mail gates + `test:data-integrity`. |
| Deployment / self-host | `scripts/self-host-e2e.mjs` on a machine without an installation, `readiness:check`, and the relevant checks from `OPERATIONS.md`. |

## 4. Architecture Audit Contract

`npm run lint` enforces the source layers of `docs/PROJECT_CONTEXT.md`, and
`test:maintainability` proves that it does by linting forbidden imports. Rules become
stricter as code moves; do not add an exception for one screen. A handler that mixes
several commands, or a file that grows past what one area needs, is a finding even when
its behavior is right.

## 5. Money, Access And History Gate

For every changed command verify that the rule lives in one place in Rust, that no other
route can skip its permission or scope check, and that a job could run it without a
screen. Then run the row of the matrix above.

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

Before real patient data or a production release after migration batches: green `CI` and
`Rust API CI` for the exact commit, then `npm run go-live:check` with the production settings
and the restore drill in `docs/OPERATIONS.md` when migrations, storage or deployment changed.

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

The font gate uses Chromium's actual glyph-to-font report for composed and decomposed Vietnamese accents; a CSS family name alone is not proof. Body text uses self-hosted Be Vietnam Pro and editorial headings use self-hosted Noto Serif, both preloaded from `index.html`. Do not restore machine-dependent font loading or browser font-CDN requests. Review fresh desktop/mobile captures after typography or responsive changes.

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

Dashboard and Reports must agree: `test:money-rules` checks UTC+7 month boundaries, invoice
and receipt inclusion to the last millisecond, invalid and reversed date ranges, receivables,
refunds and credit applications, and clinic, tenant and chain scope on the running server.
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

`npm run test:maintainability` enforces bounded composers and models, canonical shared
helpers, the layer rules and unused-code compiler gates. Ordered legacy CSS imports keep their cascade (hash regression). Retiring a rule updates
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
