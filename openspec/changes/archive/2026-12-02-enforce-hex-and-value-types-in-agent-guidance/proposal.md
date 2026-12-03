# Change Proposal: Enforce Hexagonal Architecture and Value Types in Agent Guidance

## Why

During authoring of six persistence, rename, UI data-safety, and concurrency OpenSpec changes, four concrete structural blind spots allowed planning artifacts to drift away from LushText's architectural, value-type, and AST contracts:

1. **Planning blind spot on rule loading:** `.agents/rules/rust.md` declares `paths: ["**/*.rs"]` and `.agents/rules/workflow-convention.md` lists only Rust/doc/script globs, so neither rule automatically loads when authoring or reviewing `openspec/changes/**/*.md` or `openspec/specs/**/*.md`.
2. **Opaque `openspec/config.yaml` obligations:** `openspec/config.yaml` omits pointers to `.agents/skills/rust-hex-arch/SKILL.md` and `scripts/rust-ast-policy.toml`, and imposes no `design.md` or `tasks.md` obligation to specify crate dependency direction, `lushtext_model::values` types, algebraic enums, CQS, filesystem/threshold boundaries, or `invowk cmd check policy`.
3. **Pre-Wave-3/4 `rust-hex-arch` skill & missing implicit invocation:** `.agents/skills/rust-hex-arch/SKILL.md` does not yet spell out `lushtext_model::values`, `scripts/rust-ast-policy.toml` strict-0 rules (`boundary_primitive_units`, `boundary_option_result_bool`, `kind_tagged_union`, `gtk_lush_state_sentinels`), Two-Zone Rust (`SharedPath`/`DisposalOwned`/Arc-free Kani cores), or `docs/thresholds.md`, and `.agents/skills/skill-policy.toml` + `.agents/skills/rust-hex-arch/agents/openai.yaml` omit `rust-hex-arch` from `[implicit_invocation]`.
4. **Under-triggered architecture review lens:** `.agents/skills/change-delivery/SKILL.md` Phase 3 does not name `rust-hex-arch`, while `scripts/agent-topology.py:537-605` (`review-lenses`) and `.claude/workflows/programme-change.js:135,660` (`selectLenses`, `domainPrompt`) only run `rust-hex-arch` when `modules_moved && (data || performance)` — skipping architecture review on in-place edits to existing `crates/lushtext-{model,services,ui}/src/**/*.rs` files and narrowing the prompt to added/moved/split modules.

## What Changes

- Scope `.agents/rules/rust.md` and `.agents/rules/workflow-convention.md` `paths:` frontmatter to also cover `openspec/changes/**/*.md` and `openspec/specs/**/*.md`.
- Extend `openspec/config.yaml` `context` (pointing at `.agents/skills/rust-hex-arch/SKILL.md` and `scripts/rust-ast-policy.toml` without paraphrasing invariants) plus `rules.design` and `rules.tasks` architecture/value-type/policy-gate requirements.
- Upgrade `.agents/skills/rust-hex-arch/SKILL.md` for Wave 3/4 contracts (retaining `services::filesystem` and naming `lushtext-model/`, `lushtext-services/`, `lushtext-ui/`, `lushtext/`) and enable `rust-hex-arch = true` in `.agents/skills/skill-policy.toml` in lockstep with `.agents/skills/rust-hex-arch/agents/openai.yaml`.
- Add a machine-checked `[architecture]` trigger table to `.agents/skills/skill-policy.toml` (`lushtext-model/src`, `lushtext-services/src`, `lushtext-ui/src`, `lushtext/src`, excluding `crates/gtk-lush/*`), validate it bidirectionally in `scripts/validate-agent-skills.py` and `scripts/agent-topology.py` (`architecture` flag in `review-lenses --flags-only`), and update `.claude/workflows/programme-change.js` (`selectLenses`, `spec-review`, broadened `domainPrompt('rust-hex-arch')`), `.claude/workflows/programme-change.test.mjs`, `.agents/skills/change-delivery/SKILL.md`, and `.agents/rules/parallel-agent-work.md`.

## Capabilities

### Modified Capabilities
- `agent-guidance-loading`: Auto-load Rust and workflow architecture rules on OpenSpec artifacts, validate `openspec/config.yaml` pointers, and align `rust-hex-arch` Wave 3/4 guidance and implicit invocation lockstep.
- `change-delivery-flow`: Trigger `rust-hex-arch` via the machine-checked `architecture` lens on LushText application Rust changes (not only module moves) and bind it explicitly in Phase 3 of `change-delivery`.

*(No brand-new capabilities are introduced; both modified capabilities already own their main specs.)*

## Non-goals

- Creating redundant new rule files under `.agents/rules/` or duplicating normative invariants inside `openspec/config.yaml`.
- Adding new Rust AST lints beyond `scripts/rust-ast-policy.toml` or modifying shipped Rust application code.
- Applying `rust-hex-arch` to `crates/gtk-lush/*` platform leaf crates (which remain governed by `gtk-lush-stewardship` and `gtk-perf-review`).
- Qualifying for the fast lane (explicitly **not** fast-lane eligible because it edits `.agents/skills/skill-policy.toml`, `scripts/agent-topology.py`, `scripts/validate-agent-skills.py`, `.claude/workflows/programme-change.js`, and `.agents/rules/parallel-agent-work.md`).

## User-visible impact

None for LushText end users (zero runtime or binary changes). For contributors and automated workflow runs, OpenSpec planning, interactive reviews, and `/programme-change` pipelines consistently enforce hexagonal layering, `lushtext_model::values`, algebraic boundaries, CQS, Two-Zone Rust, and `invowk cmd check policy`.
