---
description: Documentation maintenance rules
---
<!-- global rule: loaded for every request -->

# Documentation Maintenance

## Mandatory Updates on Code Changes

Whenever code changes are made, evaluate whether the following files need updates:

1. **`README.md`** — features list, build instructions, EditorConfig docs, architecture overview, test count
2. **`AGENTS.md`** — module layout, key design decisions, architecture overview
3. **`.agents/rules/*.md`** — coding conventions, widget wiring patterns, UI rules, build rules
4. **`docs/accessibility.md`** — keyboard paths, screen-reader expectations, visual accessibility behavior, smoke coverage, release reference checks, and platform caveats when UI accessibility behavior changes
5. **`docs/accessibility-matrix.md`** — accessibility surface/state row ids, smoke/visual/manual proof mapping, stable anchors, and uncovered row status when UI accessibility behavior changes
6. **`docs/accessibility-orca-checklist.md`** — manual Orca validation fields, workflow matrix rows, privacy boundaries, and sample bounded release artifact when manual screen-reader expectations change
7. **`docs/workflow-readability-matrix.md`** — workflow `WFR-*` row ids, file sets, owned pure policy, test-seam counts, seam value objects, evidence surfaces, risk tiers, and migration status when workflow structure changes
8. **`docs/next/*.md`** — the repository's planned-work records. When a change advances, rescopes, defers, or completes a phase of a multi-change programme documented there (for example `docs/next/gtk-lush.md`, or `docs/next/formal-verification.md` for the formal-verification programme and its axiom ledger), update that record's posture, baseline, remaining scope, and deferrals in the same change instead of leaving it describing a superseded plan (a closed programme's record, such as `docs/next/workflow-readability.md`, only takes appended deferral entries)
9. **`.agents/skills/*/references/*.md`** — testing patterns, async patterns, architecture references
10. **`docs/runbooks/*.md`** — ordered procedures a rule points to; update a runbook in the same change as the procedure it describes
11. **`docs/memorials/*.md`** — append-only dated history that explains a rule. Normative text (a rule, invariant, limit or required gate) never lives only in a memorial or a runbook: it stays in `AGENTS.md` or `.agents/rules/`, which link to the memorial for the reason. Move incidents, measurements and retired approaches out of guidance into a memorial, or into the `docs/next/` record or crate `CHANGELOG.md` that already holds that history

**CRITICAL: `README.md` must always be kept in sync with the code.** It is the project's public-facing documentation and the first thing contributors and users see. When any of the following change, the README must be updated in the same commit or PR:
- Features added, removed, or significantly changed
- Build instructions or dependencies changed
- EditorConfig supported properties changed
- Architecture (crate structure, module layout) changed
- Test infrastructure or test commands changed
- Tech stack versions bumped (Rust MSRV, GTK, Libadwaita, etc.)

**Trigger conditions** (any of these means you must check):
- New widget or module added → update module layout in AGENTS.md and README.md, widget hierarchy in ui.md
- New user-visible feature → update Features section in README.md
- New exported action, action parameter/state, D-Bus automation method/property, snapshot field, workflow event field, readiness predicate/blocker, automation-client command/status/exit/result field, scenario-helper flag, scenario manifest field, or scenario artifact meaning → update `docs/automation.md`, `docs/automation-reference.md`, and run `invowk cmd check automation-docs` plus `invowk cmd check automation-client` when the client changed
- New or changed accessible name, role, description, state, relation, announcement, keyboard path, stable AT-SPI anchor, accessibility smoke scenario, visual accessibility caveat, or manual screen-reader expectation → update `docs/accessibility.md` and the relevant rows in `docs/accessibility-matrix.md`; update `docs/end-user-coverage.md` when release or smoke-lane expectations change; update `docs/automation.md` and `docs/automation-reference.md` when stable anchors, helper flags, snapshot fields, readiness predicates, or artifact fields change
- Automation, portal/sandbox, or Flatpak permission posture changes → update
  the user/developer automation docs and run `invowk cmd check flatpak-permissions`
- Workflow structure changed (module role added or renamed, pure policy relocated, seam value object introduced, evidence surface added or extended, test seam retired, or a workflow migrated to the readability convention) → update the workflow's row in `docs/workflow-readability-matrix.md` and run `invowk cmd check workflow-boundaries`. The migration programme is closed, so the programme record `docs/next/workflow-readability.md` is frozen except its deferral inventory, which may be appended; do not rewrite its baselines, slot ledger, or history
- A workflow **migrated or materially restructured** under the readability convention additionally **re-derives** its row's measured cells — current size, per-kind seam counts, pure-policy consumer count — row-scoped and excluding `#[cfg(test)]` modules, and names any shared population the old cell had pooled together with the rows that share it. Inheriting the census figure, or reporting the migration against it, is the drift this obligation exists to prevent; see the "Re-deriving a row's measured cells" section of `.agents/rules/workflow-convention.md`
- A phase of a `docs/next/` planned-work programme advanced, was rescoped, or was deferred → update that record in the same change; a stale planned-work record is how a future session concludes finished work is still pending, or that outstanding work is done
- New pattern introduced (timer, signal, async) → document in the appropriate rules file
- New convention discovered or existing one refined → update rust.md or widget-wiring.md
- Testing pitfall encountered → add to gtk-testing skill references
- Build or dependency change → update build.md and README.md

Do not skip this step. Stale documentation causes repeated mistakes in future sessions.
