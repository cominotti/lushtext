# Tasks: Retire Legacy Python Visual Oracle & Consolidate Policy Shim

- **Tests**: failing-first tests for `schemas/*.schema.json` sync in `model.rs`, `handle_policy --query-required`/`--check-paths`, and `run-visual-smoke.sh` PNG reading without `visual_geometry_png.py`
- **Kani**: none (no proven module touched)
- **Timing**: none (no timed path touched)

## 1. Retire Legacy Python Visual Runner, PNG Engine & Gate References

- [x] 1.1 Migrate `read_png` in `scripts/run-visual-smoke.sh:1030-1039` away from `scripts/visual_geometry_png.py` (inlining minimal PNG parsing), and add failing-first tests for `handle_policy --query-required` / `--check-paths` in `crates/cargo-gtk-proof/src/`.
- [x] 1.2 Update `crates/cargo-gtk-proof/src/lib.rs` (removing `--parity` live subcommand behavior while keeping `corpus --parity` on frozen `fixtures/proof-corpus/` regression replay intact), `runner.rs` (removing `--oracle python`), `host.rs` (removing Python oracle capability probe), `artifacts.rs:251` (updating `rust_staged()` live usage to `rust_live_non_proof()`), `policy.rs` (removing deleted Python script paths from `VISUAL_SENSITIVE_EXACT` and updating tests), and `Makefile` (removing `visual-geometry-oracle-smoke`). Verify `cargo test -p cargo-gtk-proof` passes.
- [x] 1.3 Update `scripts/lushtext-automation.py` replay command generation (`cargo run -q -p cargo-gtk-proof -- run --scenario-dir ...` and removing live Python-oracle expectations from `self-test`), update `scripts/check-end-user-smoke-workflow.py`, `scripts/check-automation-docs.py`, and `docs/automation-reference.md`, and delete `scripts/{visual-geometry-smoke.py,visual_geometry_png.py,test-visual-geometry.py}`. Verify `make automation-client-self-test`, `make check-automation-docs`, and `make check-end-user-smoke-workflow` pass.

## 2. Consolidate `check-visual-proof-policy.py` & Verify Schema Descriptors

- [x] 2.1 Write a failing-first unit test in `crates/cargo-gtk-proof/src/model.rs` verifying 1-to-1 sync between the 12 `crates/cargo-gtk-proof/schemas/*.schema.json` descriptors and `DocumentKind` (excluding `GenericVersioned`).
- [x] 2.2 Implement `--query-required` and `--check-paths` in `crates/cargo-gtk-proof/src/{lib.rs,policy.rs}` (`handle_policy`), replace the duplicated 1,268-LOC predicate engine in `scripts/check-visual-proof-policy.py` with a fail-closed shim delegating CLI calls plus `run_self_tests()` / `is_visual_sensitive()` to `cargo-gtk-proof policy` (preserving `LUSHTEXT_PRECOMMIT=1`), and verify `scripts/test-git-hooks.sh` (`make check-precommit-scope`) and `.claude/workflows/programme-change.test.mjs` (`make check-workflow-scripts`) pass.

## 3. Update Docs, Review-Before-Smoke, Archive & Final Verification

- [x] 3.1 Update `docs/{next/gtk-lush.md,gtk-proof-schemas.md,automation.md,automation-reference.md,end-user-coverage.md,workflow-readability-matrix.md}`, `crates/gtk-lush/GOVERNANCE.md`, `crates/cargo-gtk-proof/README.md`, `.agents/rules/{build.md,testing.md}`, `.agents/skills/gtk-agentic-debugging/references/helper-scripts.md`, and `.agents/skills/gtk-testing/{SKILL.md,references/widget-testing.md}` (plus inline `policy.rs`/UI visual-proof comments).
- [x] 3.2 Run 3-lens code review (visual proof/automation, build/CI/scripts, docs/specs) and fix any findings before running live smokes.
- [ ] 3.3 Archive-Before-Final-Gate: sync delta specs into `openspec/specs/` and archive `retire-legacy-python-visual-oracle` on the branch.
- [ ] 3.4 Run `scripts/heavy.sh --envelope 16G -- make verify-local GATE_TREES_CHANGE=retire-legacy-python-visual-oracle` (including `make visual-smoke` and `make visual-geometry-smoke`).
- [ ] 3.5 Sign commits with `git commit -S -F <msgfile>` and push once `.githooks/pre-push` passes.
