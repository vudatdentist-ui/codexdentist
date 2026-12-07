# Project harness — Codexdentist

Harness v1 | Baseline inspected 2026-12-07 | Default branch main
Baseline commit: `94a2e2b4bec66c0e5d8260e1d4f992d8c1745d17` (2026-12-04, dependency updates and purge CI stabilization). This records repository state, not a live deployment attestation.

## Goal and expected outcome
A coherent Vietnamese-first dental clinic OS for small/medium clinics, with secure multi-tenant/multi-clinic operations, clinical Journey/odontogram, correct billing, protected patient files, practical self-hosting and optional integrations. Success is safe real workflows and recoverability, not number of modules or completed tasks.

## Authoritative sources
- Product, architecture, invariants, active phase plan and state: [docs/PROJECT_CONTEXT.md](../../docs/PROJECT_CONTEXT.md), especially sections 9–12 and Current delivery plan. This remains the only product context.
- Required acceptance/evidence: [QA_PLAYBOOK](../../docs/QA_PLAYBOOK.md).
- Release/recovery/runtime: [OPERATIONS](../../docs/OPERATIONS.md), current issues/PRs, exact-main CI and running release evidence.
- Entry point: [AGENTS](../../AGENTS.md). Do not revive cancelled migration queues.

## Current progress and plan
The canonical context dated 2026-11-12 reports phases 0–6 met exit criteria, phase 7 accepted at 3925f43, and #117/PR #119 as the final product-defect follow-up. Main has since advanced through #129; do not assume production is at HEAD.
| Work | Recorded state | Expected result |
| --- | --- | --- |
| Phases 0–6, phase 7 baseline | Historical accepted per canonical context | Preserve all tenant, clinical, billing, file and provider contracts. |
| #117 / #119 and later changes | Reconcile current issue, exact-main CI and deployed SHA | Confirm terminal release/recovery evidence; do not reopen accepted work or claim completion from merge alone. |
| Ordinary maintenance / new owner scope | Conditional on current state | Select highest-risk verified gap or approved request; narrow change, regression and release acceptance per canonical plan. |
| Optional merchant activation, outbound patient jobs, retention deletion | Operator decisions, not automatic backlog | Only with explicit applicable authorization. |

Do not create another phased plan. New Rust, modularization or PQC work is proposed only until accepted into the canonical context; preserve its existing dependency direction and migration rules.

## Current handoff
- Active task: no new product task selected by this harness update.
- Next action: read canonical current delivery plan; reconcile #117/#119 and later exact-main CI/production evidence before selecting ordinary maintenance or a new owner request.
- Unknowns: live image label, current.json, runtime checks and restore evidence not verified in this docs update.
- Checks: use AGENTS commands and focused QA matrix, including encoding/typecheck, architecture audit, tenant/security, focused regression, real browser and build as applicable. Production/recovery gates apply to material releases. Never use real patient data in tests.

## Maintain this handoff
Update the existing canonical product/QA/operations documents when their truth changes; keep this index short. Record selected task, goal, status, scope, expected outcome, acceptance, command/result/SHA/evidence, blocker and next action, or link their current canonical location. No duplicate product plan or session log.

## Executable harness v2–v5

Read [OPERATING.md](OPERATING.md), [project configuration](../../.harness/project.json) and [current machine-readable state](../../.harness/state.json). Run `python .harness/harness.py plan` and `validate` at the start of work. Keep state and canonical evidence current. Passing harness CI is not production authorization.
