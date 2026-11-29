# Proposal: Retire Legacy Python Visual Oracle & Consolidate Policy Shim

## Why

After `cargo-gtk-proof` reached live visual parity in Phase 4, the repository retained **4,990 LOC** of Python visual-geometry code alongside the authoritative 16,549-LOC Rust crate:

1. **Rotting Python runner & PNG engine (3,722 LOC)**:
   - `scripts/visual-geometry-smoke.py` (2,534 LOC) and `scripts/visual_geometry_png.py` (528 LOC) have already fallen behind the Rust runner: they have **zero support** for the four newer scenario types (`workspace-tree-reveal`, `first-frame-shell`, `tab-strip-overflow`, `all-tabs-popover`).
   - `scripts/test-visual-geometry.py` (660 LOC) is **never executed** by any Makefile target, git hook, or CI workflow.
   - `crates/cargo-gtk-proof` still carries `--oracle python` (`runner.rs:90, 2203-2300`), Python probing (`host.rs`), `"rust-staged-runner"` live usage (`artifacts.rs:108-115, 251`), deleted-script path triggers (`policy.rs:36-38, 921-923, 978-980, 1003-1004`), and `make visual-geometry-oracle-smoke` (`Makefile:796`), while `scripts/check-end-user-smoke-workflow.py:21-25,138-153`, `scripts/check-automation-docs.py:31,815`, `docs/automation-reference.md:22,252`, and `automation-client-tools/spec.md:358` still mandate those legacy Python targets/flags.
   - Meanwhile `scripts/run-visual-smoke.sh:1030-1039` imports `read_png` directly from `scripts/visual_geometry_png.py`.
2. **Duplicated policy engine (1,268 LOC)**:
   - `scripts/check-visual-proof-policy.py` (1,268 LOC) duplicates `crates/cargo-gtk-proof/src/policy.rs` (1,496 LOC) for path-keyed triggers (`VISUAL_SENSITIVE_*`, `NATIVE_MINIMAP_*`, `SHELL_GEOMETRY_*`, `WORKSPACE_TREE_ROW_ANCHOR_*`, `FIRST_FRAME_SHELL_*`) and git diff/fingerprint checks, with *"nothing links the two"* (`policy.rs:1383`), while `scripts/test-git-hooks.sh:158` (`mod.run_self_tests()`) and `.claude/workflows/programme-change.js:192,843` (`v.is_visual_sensitive(p)`) import Python callables directly from `check-visual-proof-policy.py`.
3. **Unchecked published JSON schemas**:
   - All 12 schema descriptors in `crates/cargo-gtk-proof/schemas/*.schema.json` (corresponding 1-to-1 with `DocumentKind` variants in `model.rs:31-45`, excluding `GenericVersioned`) have zero automated sync tests verifying them against `model.rs`.

## Demand Signal

1. **Maintenance & drift elimination**: Retires 3,722 LOC of stale, unmaintained Python visual runner/PNG/test code and collapses 1,268 LOC of duplicated Python policy logic into a thin shim delegating to `cargo-gtk-proof` (`policy.rs` becomes the single source of truth).
2. **Proof-tooling confidence**: Wires automated sync tests between `crates/cargo-gtk-proof/schemas/*.schema.json` and `model.rs`, and updates stale `automation-client-tools` references from `visual-geometry-smoke.py` to `cargo gtk-proof`.

## What Changes

- **Retire legacy Python visual runner, PNG library, and dead test suite**:
  - Migrate `read_png` in `scripts/run-visual-smoke.sh:1030-1039` (inlining a minimal PNG reader or delegating via `cargo-gtk-proof`) so `make visual-smoke` / `make smoke-ui` do not break, then delete `scripts/visual-geometry-smoke.py` (2,534 LOC), `scripts/visual_geometry_png.py` (528 LOC), and orphaned `scripts/test-visual-geometry.py` (660 LOC).
  - Remove `--oracle python` and live Python subprocess execution (`runner.rs:90, 123-130, 421-430, 2203-2300`), Python oracle probing (`host.rs`), `rust_staged()` live usage (`artifacts.rs:108-115, 251`), deleted-script constants/tests (`policy.rs:36-38, 332-339, 921-923, 978-980, 1003-1004, 1075-1093`), and `visual-geometry-oracle-smoke` from `Makefile:794-796`. **Keep** frozen compatibility corpus replay (`lib.rs:317-338, 450-508`, `DocumentKind::ParityReport`, `parity-report.schema.json`, `fixtures/proof-corpus/`) intact as deterministic Rust regression tests without executing Python.
  - Update `scripts/check-end-user-smoke-workflow.py:21-25,138-153`, `scripts/check-automation-docs.py:31,815`, `docs/automation-reference.md:22,252`, and `scripts/lushtext-automation.py` (emitting `cargo gtk-proof run --scenario-dir ...` and removing live Python-oracle expectations from `automation-client-self-test`).
- **Consolidate `scripts/check-visual-proof-policy.py` into a thin Rust-delegating shim**:
  - Add `--query-required` and `--check-paths` sub-options to `crates/cargo-gtk-proof/src/lib.rs:545-648` (`handle_policy`) + `policy.rs`, with fail-closed exit translation in the shim (`Makefile:1374`) so missing/error states never return silent false.
  - Strip the duplicated Python predicate/fingerprint engine out of `scripts/check-visual-proof-policy.py` while keeping thin Python wrapper functions `run_self_tests()` and `is_visual_sensitive(path)` delegating to `cargo-gtk-proof policy` (preserving `scripts/test-git-hooks.sh:158` and `.claude/workflows/programme-change.js:192,843` + `LUSHTEXT_PRECOMMIT=1` from `#5`).
- **Verify `crates/cargo-gtk-proof/schemas/*.schema.json` against `model.rs`**:
  - Add a failing-first unit test in `crates/cargo-gtk-proof/src/model.rs` verifying 1-to-1 sync across all 12 `schemas/*.schema.json` descriptors and `DocumentKind` variants (excluding `GenericVersioned`).
- **Update documentation & skills**: update `docs/next/gtk-lush.md`, `crates/gtk-lush/GOVERNANCE.md`, `crates/cargo-gtk-proof/README.md`, `docs/gtk-proof-schemas.md`, `docs/automation.md`, `docs/automation-reference.md`, `docs/end-user-coverage.md`, `docs/workflow-readability-matrix.md`, `.agents/rules/build.md`, `.agents/skills/gtk-agentic-debugging/references/helper-scripts.md`, `.agents/skills/gtk-testing/SKILL.md`, and `.agents/skills/gtk-testing/references/widget-testing.md`.

## Capabilities

### New Capabilities

### Modified Capabilities
- `cargo-gtk-proof`: Remove `--oracle python` live execution and duplicated Python policy engine; keep frozen corpus fixtures as Rust-only regression tests; make `policy.rs` the single source of truth; remove `Rust live runner preserves explicit Python oracle parity`.
- `automation-client-tools`: Update live-repro replay references from `scripts/visual-geometry-smoke.py` to `cargo gtk-proof run` and remove live Python-oracle expectations from client self-tests/docs.
- `visual-geometry-invariants`: Retire duplicated Python predicate copy in favor of `cargo-gtk-proof` delegation and verify `schemas/*.schema.json` descriptors against `model.rs`.

## Impact

- **Code**: Delete `scripts/{visual-geometry-smoke.py,visual_geometry_png.py,test-visual-geometry.py}`; update `scripts/{run-visual-smoke.sh,check-visual-proof-policy.py,check-end-user-smoke-workflow.py,check-automation-docs.py,lushtext-automation.py,test-git-hooks.sh}`, `.claude/workflows/programme-change.js` (if needed), `crates/cargo-gtk-proof/src/{lib.rs,runner.rs,host.rs,artifacts.rs,policy.rs,model.rs}`, and `Makefile`.
- **Docs & Evidence**: `docs/{next/gtk-lush.md,gtk-proof-schemas.md,automation.md,automation-reference.md,end-user-coverage.md,workflow-readability-matrix.md}`, `crates/gtk-lush/GOVERNANCE.md`, `crates/cargo-gtk-proof/README.md`, `.agents/rules/build.md`, `.agents/skills/gtk-agentic-debugging/references/helper-scripts.md`, `.agents/skills/gtk-testing/{SKILL.md,references/widget-testing.md}`.

## User-Visible Impact

Removes `make visual-geometry-oracle-smoke` and `cargo gtk-proof run --oracle python`, which had already fallen behind 4 newer visual-geometry scenario types. `make visual-geometry-smoke`, `make smoke-ui`, `make check-smoke-proof`, and `scripts/lushtext-automation.py` remain unchanged and supported.

## Non-goals

- Retiring `scripts/lushtext-automation.py` (the supported D-Bus Automation1 client CLI).
- Weakening any visual-geometry invariant, stream animation rule, or warning scan.
- Modifying `crates/gtk-lush/proof-spine` (handled separately in `retire-gtk-lush-proof-spine`).

## Coordination & Ordering

- **Wave 3**: Lands **after** `harden-gtk-lush-widgets-geometry` (`#2`, which adds `render_hold.rs`, `clip_bin/`, and `single_child.rs` triggers to `policy.rs`), `harden-gtk-lush-proof-toolchain` (`#3`, which drops `/usr/bin/python3` as `required: true`), and `optimize-gtk-lush-gates-and-ci` (`#5`, preserving its `LUSHTEXT_PRECOMMIT=1` fast-path on `check-visual-proof-policy.py`). Independent of `retire-gtk-lush-proof-spine` (`#7`), though `#6` and `#7` share `crates/cargo-gtk-proof/src/{lib.rs,runner.rs,model.rs}` cleanly across sequential Wave 3 merges.
