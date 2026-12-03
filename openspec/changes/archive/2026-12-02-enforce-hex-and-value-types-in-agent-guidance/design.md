# Design

## Context

`AGENTS.md` and `.agents/rules/` already specify LushText's hexagonal layering (`crates/lushtext-ui/src/ui -> crates/lushtext-services/src -> crates/lushtext-model/src`), `services::filesystem`, `lushtext_model::values`, algebraic state enums, Two-Zone Rust, `docs/thresholds.md`, and `scripts/rust-ast-policy.toml`. However, inspecting the loading, planning, and automated review pipeline revealed four cracks that allow architectural defects to slip into OpenSpec plans and in-place Rust edits:

1. `.agents/rules/rust.md` (`paths: ["**/*.rs"]`) and `.agents/rules/workflow-convention.md` do not match `openspec/changes/**/*.md` or `openspec/specs/**/*.md`.
2. `openspec/config.yaml` points at `.agents/rules/rust.md` and `.agents/rules/workflow-convention.md` but omits `.agents/skills/rust-hex-arch/SKILL.md` and `scripts/rust-ast-policy.toml`, and states no design/task checklist items for architecture, value types, algebraic boundaries, CQS, filesystem/threshold boundaries, or `invowk cmd check policy`.
3. `.agents/skills/rust-hex-arch/SKILL.md` predates Wave 3/4 contracts (`lushtext_model::values`, `scripts/rust-ast-policy.toml`, Two-Zone `SharedPath`/`DisposalOwned`/Arc-free Kani cores, `docs/thresholds.md`), and `skill-policy.toml` + `rust-hex-arch/agents/openai.yaml` leave `rust-hex-arch` outside `[implicit_invocation]`.
4. `scripts/agent-topology.py` (`review-lenses`) and `.claude/workflows/programme-change.js` only run `rust-hex-arch` when `modules_moved && (data || performance)`, leaving in-place modifications to existing `crates/lushtext-{model,services,ui}/src/**/*.rs` and `crates/lushtext/src/**/*.rs` files unreviewed by the hexagonal lens, and `.agents/skills/change-delivery/SKILL.md` Phase 3 does not bind `rust-hex-arch` by name.

## Goals / Non-Goals

**Goals:**
- Ensure OpenSpec authoring loads `.agents/rules/rust.md` and `.agents/rules/workflow-convention.md` automatically and sees explicit design/task expectations in `openspec/config.yaml` without duplicating rule text.
- Bring `.agents/skills/rust-hex-arch/SKILL.md` up to date with Wave 3/4 value-type, algebraic-boundary, Two-Zone, threshold, and AST policy contracts and enable implicit invocation.
- Trigger `rust-hex-arch` automatically in both `/programme-change` (`architecture` lens flag in `review-lenses`) and manual `change-delivery` Phase 3 whenever LushText application Rust code is touched or moved, without adding extra review turns or disturbing `crates/gtk-lush/*` perf-only routing.

**Non-Goals:**
- Creating new redundant rule files under `.agents/rules/` or paraphrasing invariants in `openspec/config.yaml`.
- Changing shipped Rust application code, `crates/gtk-lush/*` stewardship rules, or `scripts/rust-ast-policy.toml` limits.
- Using the fast lane (ineligible by path scope).

## Decisions

### D1. Path-scoped loading of `rust.md` and `workflow-convention.md` on OpenSpec artifacts
- **Choice:** Add `"openspec/changes/**/*.md"` and `"openspec/specs/**/*.md"` to the YAML `paths:` list in both `.agents/rules/rust.md` and `.agents/rules/workflow-convention.md`. Keep `AGENTS.md` Rules Index unchanged (exact same rule filenames).
- **Rationale:** Every tracked file under `openspec/changes/archive/**/*.md` and `openspec/specs/**/*.md` permanently satisfies the dead-glob audit in `scripts/validate-agent-skills.py:782-791`, even when zero active changes are checked in. Agents writing `proposal.md`, `specs/`, `design.md`, and `tasks.md` receive the normative Wave 3/4 Rust and workflow contracts directly at zero maintenance cost.
- **Rejected alternatives:**
  - *Removing `paths:` to make both rules global:* bloats unrelated packaging, translation, Meson, and CI prompts.
  - *Creating `.agents/rules/openspec-arch.md`:* introduces a second copy of existing rules and creates sync drift.

### D2. Pointer-only obligations in `openspec/config.yaml`
- **Choice:** Keep `openspec/config.yaml`'s existing contract ("point at normative files, restate no invariant", enforced by `scripts/check-agent-docs.sh:73-85`):
  - In `context:`, add `.agents/skills/rust-hex-arch/SKILL.md` and `scripts/rust-ast-policy.toml`.
  - In `rules.design:`, add an obligation that non-trivial code changes declare dependency direction (`ui -> services -> model`), domain value types (`lushtext_model::values`), algebraic boundary types (avoiding raw `bool`/`Option<bool>`/sentinels), CQS, Two-Zone constraints (Arc-free Kani cores, `SharedPath`/`SharedStr`), and `services::filesystem` / `docs/thresholds.md` impact per the referenced files.
  - In `rules.tasks:`, add an obligation to include `invowk cmd check policy` and `rust-hex-arch` review before UI smoke.
- **Rejected alternatives:**
  - *Copying threshold tables or AST rule definitions into `openspec/config.yaml`:* violates `config.yaml`'s no-paraphrase invariant and is unchecked on drift.

### D3. Wave 3/4 upgrade of `rust-hex-arch` + implicit invocation lockstep
- **Choice:**
  - Update `.agents/skills/rust-hex-arch/SKILL.md` to cover `lushtext_model::values`, algebraic enums replacing sentinel/boolean parameters, the 8 strict-0 rules in `scripts/rust-ast-policy.toml`, Two-Zone Rust (`SharedPath`/`DisposalOwned`/Arc-free Kani cores), `services::filesystem` (preserving the literal `services::filesystem` contract checked by `scripts/check-agent-docs.sh`), and `docs/thresholds.md`.
  - Ensure `SKILL.md`'s frontmatter `description` stays `<= 1024` characters without `<` or `>`, and explicitly names `lushtext-model/`, `lushtext-services/`, `lushtext-ui/`, and `lushtext/` (alongside `crates/lushtext` / `ui, services, model` framing) so bidirectional `[architecture]` trigger validation stays exact.
  - Enable `rust-hex-arch = true` under `[implicit_invocation]` in `.agents/skills/skill-policy.toml` and add `policy:\n  allow_implicit_invocation: true` to `.agents/skills/rust-hex-arch/agents/openai.yaml` (enforced by `scripts/validate-agent-skills.py:518-523`).
- **Rejected alternatives:**
  - *Leaving `allow_implicit_invocation` omitted in `openai.yaml`:* fails `invowk cmd check agent-skills` whenever `[implicit_invocation]` lists `rust-hex-arch = true`.

### D4. Machine-checked `[architecture]` review lens (`skill-policy.toml`, `agent-topology.py`, `programme-change.js`, `change-delivery`, `parallel-agent-work.md`)
- **Choice:**
  - Add an `[architecture]` table in `.agents/skills/skill-policy.toml` with `skill = "rust-hex-arch"` and `path_suffixes = ["lushtext-model/src", "lushtext-services/src", "lushtext-ui/src", "lushtext/src"]` (excluding `crates/gtk-lush/*` so GTK-Lush-only changes preserve existing performance-only lens selection).
  - Extend `scripts/validate-agent-skills.py::load_policy_registry` to allow and schema-check `"architecture"`, and extend `scripts/agent-topology.py::lens_trigger_errors` + `validate-agent-skills.py` to bidirectionally match `[architecture].path_suffixes` short names against `rust-hex-arch/SKILL.md`'s description.
  - Extend `scripts/agent-topology.py::review_lenses` and `flags_line` to emit `"architecture": bool(architecture_paths)` alongside `data`, `modules_moved`, and `performance`.
  - In `.claude/workflows/programme-change.js`:
    - Update `FLAG_KEYS` to `['architecture', 'data', 'performance', 'modules_moved']`.
    - Update `selectLenses(flags)` to `if (flags.architecture || flags.modules_moved) lenses.push('rust-hex-arch')` and exhaustively test combinations in `LENS_CASES` (explicitly preserving `performance: true, architecture: false, data: false, modules_moved: false -> ['code-review', ...PERF_LEAVES]`).
    - Update `spec-review` and `domainPrompt('rust-hex-arch')` prompts to check layering, `lushtext_model::values`, algebraic states, CQS, Two-Zone, and module splits while keeping rule text outside `.claude/workflows/` (citing sections only, obeying `scripts/check-workflow-scripts.sh`'s <12-word rule-copy check).
    - Update `.claude/workflows/programme-change.test.mjs` in lockstep.
  - Update `.agents/skills/change-delivery/SKILL.md` Phase 3 to bind `rust-hex-arch` explicitly alongside `data-safety` and `gtk-perf-review`, and document `architecture` in `.agents/rules/parallel-agent-work.md` ("Stages after implementation").
- **Rejected alternatives:**
  - *Keeping `if (flags.modules_moved && (flags.data || flags.performance))`:* blind to in-place edits of existing application modules, which is the most common vector for boundary erosion, primitive units, and CQS regressions.

### D5. Quality floor table (`.agents/rules/parallel-agent-work.md`, "Running a change")
- Editing `.agents/rules/parallel-agent-work.md` requires proving the delivery quality floor is intact:

| Rule file edited | Section touched | Change summary | Why the quality floor holds |
| --- | --- | --- | --- |
| `.agents/rules/parallel-agent-work.md` | `Stages after implementation` -> item 2 (`Review lenses`), sub-bullet 5 (`Domain lenses`); item 4 (`The final review...`) | Add `architecture` (`[architecture]` in `skill-policy.toml`) and trigger `rust-hex-arch` when `flags.architecture \|\| flags.modules_moved` (replacing the narrower `modules_moved && (data \|\| performance)` gate); include `rust-hex-arch` in Stage 4's audit check. | Strictly additive coverage: retains `data-safety`, `code-review`, all 3 `gtk-perf-review` leaves, `gate-trees.sh` gates, timing verdicts (`measure.sh`, `B_INTERACT_US`, `B_SETTLE_US`), `flakes as blockers`, Kani shards, and non-zero/fail-closed selector checks; removes zero lenses, scenarios, or assertions. |

### D6. Formal Verification, GTK Axioms, Fast-Lane & Timing
- **Kani:** `Kani: none (no proven module touched)` — zero edits to Rust crates or Kani harnesses.
- **GTK axioms:** `GTK axioms: none (no GTK code or toolkit behaviour touched)` — zero UI or GTK code edits.
- **Budget exceptions:** None.
- **Fast lane:** Not eligible (edits `.agents/skills/skill-policy.toml`, `scripts/agent-topology.py`, `scripts/validate-agent-skills.py`, `.claude/workflows/programme-change.js`, `.claude/workflows/programme-change.test.mjs`, and `.agents/rules/parallel-agent-work.md`). Full independent spec review applies.
- **Timing:** `Timing: none (no timed path touched)` — agent guidance, OpenSpec config, and verification scripts only.

## Risks / Trade-offs

- **[Older branches running against updated `programme-change.js`]** Branches whose `scripts/agent-topology.py` omits `architecture` from `review-lenses --flags-only` would fail `FLAG_KEYS` validation. -> *Mitigation:* Matches existing fail-closed behavior in `programme-change.js:549-555`, instructing the run to merge `origin/main` first rather than silently dropping domain lenses.
- **[Added subagent cost on Rust changes]** Running `rust-hex-arch` whenever `lushtext-{model,services,ui,}/src` changes adds one lens subagent on those PRs. -> *Mitigation:* Executes in parallel inside the single `parallel(...)` review-lenses pass (no extra serial stage, no extra smoke cycle) and does not run on docs-only, tooling-only, or `crates/gtk-lush/*`-only changes.
- **[`scripts/check-workflow-scripts.sh` 12-word rule-copy guard]** Adding long explanations in `.claude/workflows/programme-change.js` prompts could trigger the rule-copy lint. -> *Mitigation:* Prompts cite rule sections and checklist names concisely (<12 overlapping consecutive words) and pass `./scripts/check-workflow-scripts.sh --self-test` + `./scripts/check-workflow-scripts.sh`.
