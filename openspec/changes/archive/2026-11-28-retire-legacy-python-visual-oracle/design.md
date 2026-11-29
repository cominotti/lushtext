# Design: Retire Legacy Python Visual Oracle & Consolidate Policy Shim

## Context

`scripts/visual-geometry-smoke.py` (2,534 LOC), `scripts/visual_geometry_png.py` (528 LOC), and `scripts/test-visual-geometry.py` (660 LOC) duplicate `cargo-gtk-proof` while lacking the four newest visual scenario types (`workspace-tree-reveal`, `first-frame-shell`, `tab-strip-overflow`, `all-tabs-popover`) and never running `test-visual-geometry.py` in CI or Make. `scripts/run-visual-smoke.sh:1031` still imports `read_png` from `visual_geometry_png.py`. Meanwhile `scripts/check-visual-proof-policy.py` (1,268 LOC) duplicates `crates/cargo-gtk-proof/src/policy.rs` (1,496 LOC) while `scripts/test-git-hooks.sh:158` and `.claude/workflows/programme-change.js:192,843` import `run_self_tests()` and `is_visual_sensitive()` from it. Finally, the 12 published `crates/cargo-gtk-proof/schemas/*.schema.json` descriptors (all 13 `DocumentKind` variants except `GenericVersioned`) have no sync test against `model.rs`.

## Decisions

### 1. Migrate `run-visual-smoke.sh` PNG reader & delete the 3,722-LOC Python runner/PNG/test trio
- **Decision**: Inline a tiny self-contained Python PNG reader (or delegate via `cargo-gtk-proof`) inside `scripts/run-visual-smoke.sh:1030-1039` before deleting `scripts/visual_geometry_png.py`, `scripts/visual-geometry-smoke.py`, and `scripts/test-visual-geometry.py`. Remove `make visual-geometry-oracle-smoke` from `Makefile:794-796`, remove `--oracle python` live execution from `crates/cargo-gtk-proof/src/{lib.rs,runner.rs,host.rs}`, remove `rust_staged()` live usage in `artifacts.rs:251` and deleted-script paths/tests in `policy.rs:36-38, 332-339, 921-923, 978-980, 1003-1004, 1075-1093`, and update `scripts/check-end-user-smoke-workflow.py:21-25,138-153`, `scripts/check-automation-docs.py:31,815`, `docs/automation-reference.md:22,252`, and `scripts/lushtext-automation.py`. Keep frozen corpus replay (`lib.rs:317-338, 450-508`, `DocumentKind::ParityReport`, `parity-report.schema.json`, `fixtures/proof-corpus/`) intact as read-only historical regression data.
- **Rationale**: Eliminates dead/diverged live Python runner code without breaking `make visual-smoke`, `make check-end-user-smoke-workflow`, `make check-automation-docs`, or deterministic corpus regression tests.
- **Rejected alternatives**:
  - *Retiring `scripts/lushtext-automation.py` too*: **rejected** because `lushtext-automation.py` is the actively supported D-Bus Automation1 client CLI (`automation-client-tools`).

### 2. Replace `scripts/check-visual-proof-policy.py`'s duplicate predicate engine with a thin delegating shim
- **Decision**: Add `--query-required` and `--check-paths` support to `crates/cargo-gtk-proof/src/lib.rs:545-648` (`handle_policy`) + `policy.rs`, and strip the duplicated path lists, git-diff logic, and negative test engine out of `scripts/check-visual-proof-policy.py`, delegating CLI invocations (`--self-test`, `--artifact-dir`, `--base-ref`, `--query-required`, `--check-paths`) and thin Python entrypoints `run_self_tests()` / `is_visual_sensitive(path)` directly to `cargo-gtk-proof policy` (preserving `LUSHTEXT_PRECOMMIT=1` from `#5`, translating non-`1` errors fail-closed for `Makefile:1374`, and keeping `scripts/test-git-hooks.sh:158` and `.claude/workflows/programme-change.js:192,843` working cleanly).
- **Rationale**: Establishes `crates/cargo-gtk-proof/src/policy.rs` as the true single source of truth without breaking existing Python/JS callers.

### 3. Add `schemas/*.schema.json` descriptor sync test in `cargo-gtk-proof`
- **Decision**: Retain the 12 `crates/cargo-gtk-proof/schemas/*.schema.json` descriptors required by `visual-geometry-invariants` and `docs/gtk-proof-schemas.md`, and add a failing-first `#[test]` in `crates/cargo-gtk-proof/src/model.rs` validating 1-to-1 sync across all 12 schema descriptors and `DocumentKind` variants (explicitly excluding `GenericVersioned`).
- **Rationale**: Turns passive documentation JSON files into tested descriptors without adding a heavyweight JSON-Schema runtime crate dependency.

## Budget Exceptions & Ledger Axioms

- **Budget exceptions**: none.
- **Ledger axioms**: none.

## Timing

Timing: none (no timed path touched).

## Risks / Trade-offs

- **Risk**: `make check-smoke-proof` and `.claude/workflows/programme-change.js` call `scripts/check-visual-proof-policy.py`. **Mitigation**: Keep the thin shim's CLI and `run_self_tests()` / `is_visual_sensitive()` signatures identical, using a fresh cached `target/debug/cargo-gtk-proof` binary when available (building on demand only if missing/stale) and failing closed on missing-binary/usage errors.
