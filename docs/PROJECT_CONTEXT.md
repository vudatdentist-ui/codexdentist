# Codexdentist Canonical Product Context

Last updated: 2026-12-29
Status: ACTIVE / CANONICAL

> This file replaces every previous product direction, refactor queue, migration-route plan, and architecture context. Git history is an archive, not an active instruction source. Do not revive an older plan merely because it appears in a previous commit, chat, issue, or deleted document.

## 1. Source Of Truth

When instructions disagree, use this order:

1. Current repository code and database constraints for implemented behavior.
2. This file for product direction, architecture, invariants, and phase sequencing.
3. `docs/QA_PLAYBOOK.md` for verification gates.
4. `docs/OPERATIONS.md` for deploy, backup, restore, hosting, and runtime operations.
5. Git history only to understand why something exists; history must not override the active context.

The current baseline is the code on `main`. Earlier frontend and server migration plans are finished or cancelled; do not reintroduce them unless this file does.

## 2. Product Definition

Codexdentist is an open-source, all-in-one dental clinic operating system designed first for Viet Nam and for small/medium clinics that need practical self-hosting.

Primary product goals:

- One coherent dental operating system rather than a collection of loosely connected modules.
- Safe multi-clinic and multi-tenant operation.
- Strong clinical Journey/odontogram workflow.
- Correct billing and financial reconciliation.
- Protected patient files and auditable sensitive actions.
- Simple self-host deployment for a clinic while allowing optional external services when they add clear value.
- Vietnamese-first operational UX; architecture and infrastructure details must not leak into normal staff workflow copy.

Workspace titles use direct Vietnamese/English screen names. Page and section
headings omit slogans, repeated purpose subtitles and decorative chapter numbers.
Retain scope labels, error/recovery states, operational values and signup terms
where they affect a user's interpretation or action. Dashboard appointment and
clinic-detail totals follow the selected chain; task, risk and staff-load panels
explicitly identify their full accessible-clinic scope. Dashboard chain choices
come from its authorized clinic summaries when other workspaces are unloaded.

PostgreSQL remains the canonical transactional store for Codexdentist core business state.

## 3. Non-Negotiable Invariants

These rules survive every refactor and integration.

### Tenant and authorization

- Hosted staff sign in at `https://codexdentist.com/login` and remain on that host. Organization and clinic scope comes from the authenticated account and stored session; subdomains are not required for workspaces.
- Signup, password recovery and staff setup use the shared application origin. Legacy workspace page links redirect to the shared host with their path/query preserved; dedicated docs/odontogram/platform hosts retain their routing.
- Sessions use a host-only `codexdentist_session` cookie. Legacy shared-domain sessions require a fresh login after this rollout.
- `Organization` is the canonical tenant boundary.
- Business data is scoped by `organizationId` server-side.
- Clinic-owned data must additionally respect the actor's accessible clinic IDs.
- Mutation authorization is enforced on the server. UI visibility is never authorization.
- Patient portal identity is based on the explicit patient-to-user relation, never matching by email.
- Refactors must preserve negative cross-tenant tests.

### Clinical and Journey

- Journey remains the patient-centered longitudinal clinical workspace and timeline.
- Odontogram uses standard FDI codes and versioned snapshots with independent clinical stages.
- Applying the active condition to the same tooth surface again clears it, with
  the same undo history as explicit clearing. A different condition replaces it.
- Temporary treatment selection must remain separate from persisted clinical chart state.
- Clinical write permissions, revision conflict handling, immutable history, and tenant/clinic isolation must not weaken.
- Refactoring presentation code must not opportunistically redesign clinical semantics.

### Billing

- Receipt collection, allocation, invoice issuance, refund/void, credit/unallocated balance, and service progress semantics remain separate concepts.
- Ledger mutations that depend on current balances remain transactionally safe; existing Serializable/concurrency guarantees and database constraints are preserved.
- Appointment creation, moving and reviving a cancelled visit acquire transaction-scoped
  PostgreSQL advisory locks for the organization's patient, provider and optional chair in
  a fixed order, then read
  overlaps with a fresh ReadCommitted snapshot. This serializes competing resource
  reservations across clinics and preserves one winner plus a domain conflict.
  Broad Serializable predicate locks previously exhausted retries under unrelated
  concurrent workspace writes and leaked `P2034`; native four-workspace acceptance
  reproduces that failure and verifies resource waiting, conflict and adjacency.
- Partial invoices are not merged after issuance.
- External payment providers may request or report a payment, but they never write Codexdentist billing tables directly.

Dashboard "Doanh thu từ đầu tháng" / "Production (month to date)" shares Reports'
UTC+7 period and gross invoice calculation: sum `Invoice.amount` by creation date
from the month's first day through today, excluding only `VOID` (including
`DRAFT`). Inclusive day endpoints cover `23:59:59.999` and exclude next-day
midnight. Custom report dates must be real UTC+7 calendar dates; invalid inputs
retain their independent default fallback before range normalization.
Refunds change Payments/paid balances, not this production value.
Receivables retain full invoice history. What was collected is money kept, the same
in Dashboard, Reports and Accounting: Receipts by `receivedAt` without `credit_balance`
applications, less the cash refunds of the days they were paid out (`CASH_REFUNDS` in
`billing/due.rs`). A refund is negative income of its own day, never a change to the day
of the receipt. Financial totals follow the authorized
clinics and selected chain, even when other clinic workspaces are unloaded.

Financial adjustment decision (2026-11-05): receipt amounts and allocations remain
gross historical collections; cash refunds are negative Payments with versioned
receipt shares and original commission bases in the same transaction's immutable
`invoice.refund_recorded` audit metadata. Retain that metadata with its Payments;
it is financial evidence, not disposable diagnostic logging. Legacy refunds with
missing attribution fail closed. Commission generation and adjustment use the
retained net basis, preserving other invoices on a shared receipt and fixed-fee
policy snapshots. Paid commission payouts require separate reconciliation.
Voiding a non-refunded invoice reverses its payment application, sets paid to zero
and releases direct allocations to credit exactly once; service collections stay
with their service. Internal `void_reversal` entries are not cash movements on the
patient statement. The current schema has no refunded-receipt bucket: void after
refund is explicitly unsupported and is rejected before mutation rather than
creating spendable refunded money. Service-linked cash refunds are supported:
the service allocation stays as the gross historical collection and the refund is
the signed Payment, so the treatment keeps its attribution without new credit. Refunded
money is owed again: new money for the treatment settles its reopened invoice first, and
money paid on the invoice of one treatment counts as collected for that treatment.
A receipt carries the `requestKey` of its save, so a save sent again records it once.
An unknown payment method is refused, never read as cash. Amount adjustment is limited to an unsettled, unallocated
single-line invoice of quantity one. The refund form sends an intent tied to the
invoice payment-ledger version; replay cannot create another negative Payment.
Retained commission basis uses an immutable snapshot committed with generation,
or a validated legacy basis captured before a receipt-specific void release
linked to its reversal Payment. Transaction start timestamps do not establish
commit order; no timestamp alone excuses a ledger mismatch. Keep that evidence with
the financial ledger; commission validation covers all accruals rather than a
1,000-record preview.

### Stock

- Treatment takes materials from its own clinic, the lot that expires first and never an expired one; stock does not go below zero, and treatment is never refused for it.
- An item's quantity and the quantities of its lots change together (`inventory/stock.rs`). The unit cost is the weighted average of what is on hand.

### Patients

- `patientCode` is given by the database, unique in the organization, and never worked out from the record's id.
- An edit names the version it was made from; a form opened before someone else's change is refused.
- A medicine that shares a name or class with a medical alert (`contracts/drug-classes.json`) needs a written reason.

### Patient files and PHI

- Patient files are protected records, never public assets.
- A file that no scanner has cleared opens for managers; staff who may read the chart may open it when it is a picture, a PDF or a video. Patients wait until it is cleared, and a quarantined or infected file opens for nobody.
- Every read is authorized by session, tenant, clinic, and linked patient rules as applicable.
- Upload validation remains content-aware and rejects unsafe active payloads.
- New file workflows must use a recoverable lifecycle so an object-store write cannot silently create unmanaged PHI when a database transaction fails.
- Logs, outbox payloads, integration metadata, and audit records must minimize PHI/PII.

### Data preservation

- No reset, reseed, truncate, destructive migration, or bulk deletion of real operational data without explicit user approval and a verified backup/restore path.
- A refactor is not permission to change business records.

## 4. Architecture Target

Codexdentist stays a modular monolith for its canonical dental core. Do not split Patient, Journey, Billing, Scheduling, or core Operations into network microservices merely to achieve modularity.

### Runtime

Production is one Rust binary (`rust-api`, Axum) that owns every business rule, permission check and
database write, runs the SQL migrations and serves the React SPA built from `src/spa` into `dist/`.
A business rule lives in Rust; TypeScript may only format, validate input early and present it.
`contracts/` describes the HTTP surface between the two. The former Next.js server is gone; Git history
keeps it. Node.js builds the screens and runs the tests, and serves only the opt-in mail gateway
(`scripts/owned-mail`).

Source layers of the screens (`npm run lint` enforces them):

```text
src/
├── spa/              # app layer: routing, page composition, HTTP client
│   └── actions/      # the only way any other layer reaches the server
├── shared/           # business-agnostic UI/types/utilities
├── domains/          # presentation rules and types of one business area
├── workspaces/       # staff/patient UI composition
├── components/       # migration territory
├── modules/          # migration territory
└── lib/              # general formatting and view models; migrate deliberately
```

In Rust, `rust-api/src/routes` has one folder per business area and one file per subject in it
(`billing/refunds.rs`, `staff/payroll_runs.rs`): the HTTP handlers with their commands and queries.
`workspace.rs` in a folder answers the area's screen. The modules beside `routes` hold what the areas
share (permissions, access, sessions, storage, mail, purge, money, dates, form input).

### Dependency direction

- `shared` is business-agnostic and cannot depend on higher business/UI layers.
- `domains` cannot depend on screens, the HTTP client or a server library.
- `workspaces`, `modules` and `components` compose UI. They call the server only through `src/spa/actions`.
- `spa` is transport/composition: it loads a workspace, passes it to the screen and maps answers to notices.
- No browser code imports a database, storage, mail or other server-only package.
- In Rust, a handler authenticates, checks the permission and scope, then runs one command. Provider
  adapters (mail, object storage, bank QR) never write canonical clinical or money records themselves.

`src/shared/ui` is the only component set. Screens import buttons, fields, filter bars,
tables, empty states, tabs and dialogs from its entry point, and their look lives in
`src/styles/components.css`; add a missing component there instead of styling a new one
inside a screen.

A screen is a workplace, not a page of sections. The home screen and the schedule are one `Desk`
(`src/modules/schedule/Desk.tsx`): the day by chair fills the window, and a pane beside it lists whom to deal with next until a
visit is opened, then shows that visit with its next step and the way into the record. A patient's record keeps the same pane
(`PatientRecordHeader`): who it is, alerts, what is owed and the sections of the file stay put while the work on the right
changes. The desk itself never scrolls, only its two parts do, so nothing jumps when a tablet's browser folds its bars. From
1101 px the places to go stand in a rail on the left, because height is what a tablet and a laptop lack; on a phone what the
pane shows opens over the board. Before adding a section to a screen, ask whether it belongs in the pane, in the record, or
nowhere. A dialog is for creating something, never for looking at it.

The look, chosen by the owner from three directions, is flat and calm with one large size: a white page for the work and a
tinted side (`--side`) for where to go and whom it is about, one typeface (Manrope) whose title is 32 px at weight 800, no
frames. What can be pressed or filled in is a soft patch (`--fill`), and what is chosen sits on a patch: tinted on the white
page, white on the tinted side. Rows are parted by a hair line; only what floats over the work (a dialog, a menu, a notice)
casts a shadow. Sentence case, no illustration standing in for information, no row of large figures that leads to no decision,
no card around a thing that is already a row. Colours are named in `legacy/01-foundation-shell.css`. On the board a visit has
the colour of its dentist, stronger once the patient is in the chair; its state is said in words, and yellow means waiting; red
is an allergy, a visit over its time or money owed. `DayBoard.tsx` and
`DayQueue.tsx` also draw the public front page. They only read appointments and send the same actions as the list;
`day-board-model.ts` decides the hours, the places and whom to ask in next. The tooth chart is our own library
(`vudatdentist-ui/Odontogram`), packed in `vendor/`: it draws every tooth and symbol as SVG, so there are no pictures
to serve, and takes its colours from `--odontogram-*` in `care-record.css`. Its catalogue of findings, their choices
and what contradicts what live in the library; Rust checks shape and size, not vocabulary, so a new symbol needs no
migration. Opening a chart must never save it. To change the chart, change the library, bump its version, replace the
file in `vendor/` and run `npm install`.

`src/workspaces/patients/PatientRecordHeader.tsx` is the one header for a patient's record on `/patients`, `/journey`,
`/billing`, and on `/pharmacy` and `/forms` when opened with a `patientId`: name, medical alerts and amount due stay
in view beside the open section. The menu therefore has one patient entry (`menuViewFor` in `workspace-story.ts`);
the cashier's worklist is the second tab of the patient list. Tabs follow the permitted views, chart anchors stay stable for saved links, and chart sections stay mounted so drafts survive.
"Amount due" is one figure everywhere: treatments under way less what was kept for them (a refund is owed again, a void
returns nothing), plus open invoices that belong to no treatment. Rust owns its parts in `routes/billing/due.rs`.
A total never comes from a capped list, and one patient's ledger is always read in full.

Legacy `src/components`, `src/modules`, and broad `src/lib` code are migration territory. Do not perform a rewrite solely to make paths look clean. Move code when a bounded use-case is being changed and can be verified behind the gates below.

## 5. Canonical Bounded Contexts

Use a small number of meaningful contexts rather than one module per screen:

- **Identity**: Organization, Clinic, User, role assignments, authorization policy.
- **Patient**: patient identity/profile, portal association and patient-scoped metadata.
- **Scheduling**: appointments, resources, calendar workflow.
- **Clinical**: Journey, odontogram, exams, plans, treatment services and clinical progression.
- **Revenue**: receipts, allocations, invoices, refunds, balances and accounting projections.
- **Operations**: service catalog, inventory, pharmacy, assets, lab and sterilization capabilities.
- **Workforce**: staff profile, compensation, payroll.
- **Engagement**: CRM, consent, communication and notification orchestration.

Journey may present events from multiple contexts but does not need to own every underlying table.

## 6. Application Boundary

Business mutations are reusable application commands/use-cases, not code that lives only inside one HTTP handler.

Target flow:

```text
HTTP handler ─┐
REST/API      ├──> Application Command ──> Domain/Policy ──> Repository Port
Webhook       │
Job/CLI ──────┘
```

Examples of commands that should have one canonical implementation:

- record receipt
- allocate receipt
- issue invoice
- refund/void receipt
- save/finalize clinical state
- attach/commit patient file
- schedule/reschedule/cancel appointment

Transport code may call a command; it must not maintain a second copy of the business rules.

## 7. Integration Architecture

External services are replaceable adapters or sidecars. They do not become the Codexdentist canonical database.

Core integration primitives:

- `IntegrationConnection`: tenant/clinic provider configuration and capabilities (currently used by offline bank-transfer QR).
- `IntegrationCredential`: tenant-bound AES-256-GCM encrypted credential envelopes.

Rules:

- Provider failure must not roll back a successfully committed unrelated core transaction.
- Provider adapters invoke application commands; they do not write core domain records.

### Active integrations

- **Offline bank transfer (VietQR)**: each scope (clinic or whole organization) keeps up to 20 receiving accounts sealed in one credential envelope; answers to Settings show only bank name and last four characters. Billing sends an amount and a chosen account and gets a NAPAS VietQR code whose message names the invoice, or the patient code for an advance, never the patient. A clinic that turned transfers off does not fall back to the shared accounts. A code never proves payment and relies on manual Revenue reconciliation.
- **Owned mail**: opt-in self-hosted TLS SMTP transport (`scripts/owned-mail`) behind the notification delivery abstraction, alongside Resend and webhook delivery.
- **Patient file storage**: durable private filesystem storage, plus reads of older records in S3-compatible R2 storage, with `PatientFileObjectStage` and `PatientFilePurgeManifest`.

## 8. Patient File Lifecycle Target

New/changed patient-file workflows should converge on a recoverable lifecycle:

```text
STAGED -> COMMITTED
   |          |
   +------> GC_PENDING -> deleted
```

A staged object has enough metadata/checksum to be reconciled. Only a committed object is treated as a normal patient record. Failed/expired staged objects are discoverable and garbage-collected through an auditable job. Existing protected-file authorization remains mandatory throughout the migration.

## 9. Phase Execution Protocol

Every phase follows the same closed-loop process. A phase is not complete when code is merely written.

1. **Baseline**: record the relevant current behavior and run the phase's pre-change gates.
2. **Implement**: make the smallest coherent change that advances the phase objective.
3. **Static audit**: typecheck, encoding, architecture boundary checks, schema/migration review, and focused source review.
4. **Runtime/domain audit**: run required security, tenant, billing, file, integration, smoke, browser, or data-integrity tests for the touched surface.
5. **Classify findings**: blocker, high, medium, advisory.
6. **Fix**: resolve every blocker/high finding and every medium finding that violates the phase exit criteria.
7. **Re-audit**: repeat the same failing gates and relevant regression suite.
8. **Repeat** steps 5-7 until exit criteria are satisfied with zero unresolved blockers/high findings.
9. **Close phase** only when evidence satisfies all exit criteria. Do not weaken a gate to make a phase pass.

If a test exposes an existing baseline defect unrelated to the change, document it explicitly and either fix it safely in the phase or keep the phase open. Do not silently suppress it.

## 10. Phased Plan And Exit Criteria

### Runtime & storage milestones

Owned email is deployed: `owned-mail` is an opt-in transport,
with private HTTPS/HMAC, a separately encrypted SQLite idempotency journal and
TLS submission to the owned SMTP service. Existing notification records remain
canonical. A lost acknowledgement keeps PROCESSING and only authenticated,
organization-bound receipt reconciliation may finish it; no automatic replay.
Credential bodies remain ephemeral in the core and are removed from the gateway
after terminal acknowledgement/expiry. The SMTP acknowledgement means accepted
by the owned MTA, not proof of placement in an external inbox. Test-only services
cannot satisfy production readiness.

Production uses `NOTIFICATION_DELIVERY_MODE=owned-mail`.

Production writes to `local` on the private named
volume, with S3-compatible reads (`rust-api/src/object_storage.rs`) retained for existing objects.
The implementation uses explicit `PATIENT_FILE_LOCAL_DURABLE=true`, an exact
Linux mount outside the release, app UID ownership and mode 0700. Files are 0600;
path traversal and directory/leaf symlinks fail closed. Existing R2 reads are
independent of the selected write backend.

### Active product capabilities

| Workstream | Current state | Operational contract |
| --- | --- | --- |
| Offline bank transfer | Free NAPAS QR and manual Revenue reconciliation are deployed. The owner supplies the real receiving account in Settings. | A QR alone never proves payment. Manual receipts retain ordinary permissions, ledger invariants and scope. |
| Native operations | Native lab cases and sterilization traceability are deployed. | Preserve tenant/clinic denials, transition invariants and audit logs. |
| Owned mail | Opt-in self-hosted TLS SMTP transport (`owned-mail`), alongside Resend and webhook modes. | Preserve atomic `PROCESSING` claims, credential redaction and authenticated reconciliation. |
| Durable patient files | Staged/committed/GC lifecycle on durable private local mount or S3/R2. | Preserve protected downloads, tenant/clinic scope and purge manifests. |
| Dashboard financial follow-up (#117 / PR #119) | Dashboard and Reports share UTC+7 MTD invoice production; Dashboard cash totals exclude internal credit applications. | Preserve patient-selection, chain, financial and authentication regression coverage. |
| Executive operations (P3) | Reports expose cash-based operating profit, actual expenses and margin by clinic and chain. Expenses include posted expense entries, paid payroll and received purchase-order lines within the selected period. | Preserve organization and clinic scope. Organization-level costs remain in the total and are not silently allocated to a chain. |
| Operations assistant (P4) | Staff can ask about twelve operational topics in Vietnamese or English. A local TF-IDF nearest-neighbour classifier selects authorized summaries from the loaded inbox, Dashboard and current lab or sterilization page. | No remote model or patient text in suggestions. Inbox counts are previews. Drafts require Dashboard access, task permissions, clinic, assignee, due date and confirmation through the existing task action. |

Credential decision: a dedicated `IntegrationCredential` stores authenticated
encryption envelopes, never raw keys in connection metadata, audit or client
DTOs. AES-256-GCM binds organization, connection and provider in associated data;
HKDF separates its key from authentication. `INTEGRATION_SECRET_KEY` may provide a
dedicated 32-byte base64 master; otherwise the existing `AUTH_SECRET` is the master.
Back up and retain the selected master before rotation or restoration.

Recovered migration history: `20260516090000_source_commission` has
ledger checksum `578975509b6eede77797d42ece4d3f93ee5635c8b218abb4894b7191537efae7`
but release SQL checksum `d31229374b52e7a29228b90fe34afbb9d664a9acdee31c530a3a3288f068ba9b`.
The original local checkout has the exact applied bytes: 51 LF lines and one CRLF
line. Normalizing line endings makes it byte-equivalent to Git's SQL. Readiness
and go-live use the archived original bytes to verify this one historical variant;
any SQL edit, unrelated name or unknown checksum still fails. The production ledger
and historical migration files remain unchanged. See issue #69.

Earlier phases (application boundary, integration storage, file consistency, native lab and
sterilization, release hardening) are finished; their rules live in the sections above.

## 11. Architecture Guardrails

These are review-blocking rules:

- No external provider directly mutates canonical Patient, Journey, Billing, Scheduling, or protected-file business state.
- No other dental PMS is merged wholesale into Codexdentist core.
- No external provider becomes source of truth for Patient, Journey, Billing, or core authorization.
- No mandatory deployment bundle of every optional platform/sidecar.
- No PHI-heavy outbox/log payload when a stable internal ID is enough.
- No UI-only authorization.
- Payroll without a clinic covers the whole organization: only roles that manage every clinic may create, read, export, approve, pay or void it, or change its policy. Base salary may appear only once per person, scope and date in non-void runs. Only an Owner may approve or pay a run containing their own pay. Nobody below Owner may change their own salary or edit a profile at or above their own level.
- One-time password links exist only in memory and in the outgoing email. Issuing one never disables a working password.
- No route/UI refactor is allowed to weaken tenant, billing, Journey, protected-file, payroll/compensation, or audit invariants.
- No broad rewrite when a strangler migration can preserve production behavior and test coverage.
- Do not add a new architecture concept without adding or updating an enforceable audit/test for it when practical.

## 12. Definition Of Done For Any Phase

A phase is complete only when all of the following are true:

- Its objective is demonstrably implemented, not merely documented.
- Every exit criterion has objective evidence.
- Required tests pass without disabling safeguards.
- Static architecture audit reports no blocker/high violation in new architecture code.
- Relevant negative tenant/security tests remain green.
- Data migrations are reversible or have a verified restore path.
- Operational docs are updated when deployment/storage/jobs change.
- Re-audit after fixes is green.

Until then, the phase remains open.
Maintainability boundaries: clinical participant selectors use the scoped staff directory DTO,
which excludes profiles, salary and contract data. Settings reads require settings roles.
Workspace queries never provision catalogs. Defaults are created during organization
bootstrap in the same transaction as the owner/clinic; repeat provisioning preserves
customized entries. FRM/RX printable numbers use one atomic global counter per type/year
to match their existing global unique indexes, initialized above existing document numbers.
Settings, workforce and inventory mutations use typed application commands with their
own permission/scope validation; screens parse forms and map notices only.
Large UI composers delegate to model, view, named sections and pure projections.
Patient lookup components and pure matching live in `src/workspaces/patients`;
legacy composition imports forward to that owner. Keep canonical patient-code and
search-normalization helpers shared. Lookup selection in the patient directory
opens a persistent patient URL; Back/Forward and clearing selection keep the
topbar and dossier aligned with that URL. Journey lookup keeps keyboard focus in its
combobox and the patient menu uses the shared native modal. Browser preferences
and action-scroll storage are optional: denied storage access must not prevent
opening a workspace or editing a form.
Journey distinguishes unavailable patient data, an empty scope, no selection,
an invalid link and a pending patient switch. A mismatched URL hides editable
record content and clears patient context in the topbar. Temporary invalid
navigation preserves hidden comments, attachments and treatment targets for Back;
a different valid patient gets
a new owner for draft fields, attachments and pending dialogs. Server-side
tenant/clinic/action authorization remains mandatory regardless of UI state.
