# Tasks

**Kani:** `Kani: none (no proven module touched)`
**Timing:** `Timing: none (no timed path touched)` — agent guidance, OpenSpec config, and review-lens tooling only.

## 1. Phase 1 — Failing-first tooling & workflow harness tests

- [x] 1.1 Add failing-first tests in `scripts/test-validate-agent-skills.py` (`[architecture]` policy schema, `rust-hex-arch` `implicit_invocation` lockstep with `openai.yaml`, and OpenSpec `paths:` globs passing dead-glob validation), `scripts/test-agent-topology.py` (`architecture: true` when modifying existing files under `crates/lushtext-{model,services,ui}/src/` or `crates/lushtext/src/` with `modules_moved: false`, `architecture: false` for `crates/gtk-lush/settle/src/` and docs, and bidirectional `[architecture]` trigger-drift checks), and `.claude/workflows/programme-change.test.mjs` (`FLAG_KEYS` requiring `architecture`, `selectLenses` running `rust-hex-arch` on `architecture: true`, and keeping GTK-Lush perf-only changes free of `rust-hex-arch`); verify tests fail before implementation.

## 2. Phase 2 — Guidance, OpenSpec config, and skill policy updates

- [x] 2.1 Update frontmatter `paths:` in `.agents/rules/rust.md` and `.agents/rules/workflow-convention.md` to include `"openspec/changes/**/*.md"` and `"openspec/specs/**/*.md"`, keeping `AGENTS.md` Rules Index unchanged.
- [x] 2.2 Update `openspec/config.yaml` `context:` with `.agents/skills/rust-hex-arch/SKILL.md` and `scripts/rust-ast-policy.toml` pointers, and extend `rules.design` and `rules.tasks` with architecture/value-types/algebraic-boundaries/CQS/filesystem/thresholds and `invowk cmd check policy` + `rust-hex-arch` obligations without paraphrasing invariants.
- [x] 2.3 Upgrade `.agents/skills/rust-hex-arch/SKILL.md` with Wave 3/4 contracts (`lushtext_model::values`, algebraic boundaries, `scripts/rust-ast-policy.toml`, Two-Zone Rust, `services::filesystem`, `docs/thresholds.md`, and description naming `lushtext-model/`, `lushtext-services/`, `lushtext-ui/`, `lushtext/` within 1024 chars without angle brackets), add `rust-hex-arch = true` and `[architecture]` to `.agents/skills/skill-policy.toml`, and set `allow_implicit_invocation: true` in `.agents/skills/rust-hex-arch/agents/openai.yaml`.
- [x] 2.4 Update `.agents/skills/change-delivery/SKILL.md` (explicitly bind `rust-hex-arch` in Phase 3) and `.agents/rules/parallel-agent-work.md` ("Stages after implementation" documenting the `architecture` flag, keeping the quality floor).

## 3. Phase 3 — Selector & workflow script wiring, verification, and signed commits

- [x] 3.1 Implement `[architecture]` schema/trigger checks in `scripts/validate-agent-skills.py` and `scripts/agent-topology.py` (`lens_trigger_errors`, `review_lenses`, `flags_line`), and update `.claude/workflows/programme-change.js` (`FLAG_KEYS`, `selectLenses`, `LENS_CASES`, `spec-review`, and broadened `domainPrompt('rust-hex-arch')` under the 12-word rule-copy guard).
- [x] 3.2 Run all agent-guidance, topology, workflow-script, and policy checks (`python3 -B scripts/test-validate-agent-skills.py`, `python3 -B scripts/test-agent-topology.py`, `node --test .claude/workflows/programme-change.test.mjs`, `./scripts/check-agent-docs.sh`, `./scripts/check-workflow-scripts.sh --self-test`, `./scripts/check-workflow-scripts.sh`, `invowk cmd check agent-skills`, and `invowk cmd check policy`); complete independent spec/architecture review (including `rust-hex-arch` and `parallel-agent-work.md` quality-floor audit) and verify `documentation.md` (`AGENTS.md` Rules Index synced).
- [x] 3.3 Run local verification (`invowk cmd verify pre-commit-tooling` / `invowk cmd check agent-skills`, `invowk cmd check workflow-scripts`, and `invowk cmd check policy`), sync specs, archive change, and create local signed commit (`git commit -S`, no push/PR per user request).
