# Tasks: Optimize GTK Lush Gates, CI & Adoption Matrix Integrity

- **Tests**: none (no behaviour change in editor runtime); failing-first script self-tests required for policy/adoption/scope drift checks
- **Kani**: none (no proven module touched)
- **Timing**: none (no timed path touched)

## 1. Harden Policy & Adoption Validation Scripts + Repair `matrix.toml`

- [x] 1.1 Write failing-first `--self-test` cases in `scripts/check-gtk-lush-adoption.py` (rejecting nonexistent `standalone_example` path and missing `adoption-lab` workspace fields) and `scripts/check-gtk-lush-policy.py` (rejecting `Makefile` `GTK_LUSH_PACKAGES` drift, `FORBIDDEN_INTERNAL_TOOL_DEPS` including root `workspace-hack`/`cargo-gtk-proof`/`crates/gtk-axioms` in family crates, missing internal-tool `publish = false`, and missing SPDX in `tests/`), verifying tests fail on `main`.
- [x] 1.2 Fix all 6 broken `standalone_example` paths (`signals_lifetime.rs`, `settle_timers.rs`, `tasks_dispatch.rs`, `viewport_observer.rs`, `proof_harness_basic.rs`, `fake_provider.rs`) and align `gtk-lush-proof-harness` row details (`session/`, `scratch.rs`, `gtk-lush-session`) in `docs/gtk-lush-adoption/matrix.toml`; implement path-existence and workspace-inheritance checks + `--self-test` in `scripts/check-gtk-lush-adoption.py`; implement `Makefile` parity / `FORBIDDEN_INTERNAL_TOOL_DEPS` / internal-tool `publish = false` / `tests/` SPDX checks + `--self-test` in `scripts/check-gtk-lush-policy.py`; wire both `--self-test` calls into `Makefile`. Verify `make check-gtk-lush-policy` and `make check-gtk-lush-adoption` pass.

## 2. Close CI `Lint` Parity & Pre-Commit Fast-Path

- [x] 2.1 Update `.github/workflows/ci.yml` `Lint` to run `make check-fmt`, `make check-gtk-axioms`, `make check-session-hygiene`, and `make check-cargo-public-api-install`, and wire `make check-visual-proof-policy` into CI `Non-widget Tests`. Verify `make check-policy` passes.
- [x] 2.2 Pass `LUSHTEXT_PRECOMMIT=1` strictly from `.githooks/pre-commit` (never from `make check` or `make verify-local`) so `scripts/check-visual-proof-policy.py --self-test` skips `cargo run -p cargo-gtk-proof` only during `pre-commit` when neither `policy.rs` nor `check-visual-proof-policy.py` changed in `origin/main...HEAD` or the working tree. Verify `make pre-commit` and unconditional `make check-visual-proof-policy` pass.

## 3. Eliminate Redundant CI Runs, Duplicate `rlib` Builds & Broad `stock-settle` Rebuilds

- [x] 3.1 Add `workspace-hack` dependency to `crates/cargo-gtk-proof/Cargo.toml` and `crates/gtk-lush-adoption-lab/Cargo.toml`, run `cargo hakari generate` (checking `build-aux/cargo-sources.json` via `make cargo-sources` if `Cargo.lock` changes), add a `command -v cargo-hakari` guarded `cargo hakari verify` check to `make check-policy`, and verify `cargo check --workspace --all-targets` and `make check-gtk-lush-policy` pass.
- [x] 3.2 Add `stock_fixtures_changed` to `scripts/precommit-scope.py` (with `--self-test`) and `.github/workflows/ci.yml` `scope`; update `.github/workflows/ci.yml` to skip `GTK Lush MSRV` automatically when `GTK_LUSH_MSRV == rust-toolchain.toml`, move `GTK Lush API Advisory` to scheduled/manual triggers, remove duplicate `make gtk-lush-adoption-lab` from `Non-widget Tests`, and scope `make gtk-lush-stock-fixtures` in CI and `Makefile` (`verify-local`, preserving `VERIFY_ALL_GTK_LUSH=1`) to `settle`/`stock-settle` diffs.
- [x] 3.3 Wrap `gtk-lush-doctests` and `gtk-lush-adoption-lab` in `$(TEMP_SCOPE)` in `Makefile`, delete leftover `fixtures/gtk-lush-adoption/stock-settle/target/`, and update `.agents/rules/{build.md,testing.md}` and `docs/next/gtk-lush.md`.

## 4. Review, Archive, Final Verification & Commit

- [x] 4.1 Run 3-lens review (CI/Makefile/workflow parity, policy script coverage, documentation/governance alignment) and fix any findings.
- [ ] 4.2 Archive-Before-Final-Gate: sync delta specs into `openspec/specs/` and archive `optimize-gtk-lush-gates-and-ci` on the branch.
- [ ] 4.3 Run `scripts/heavy.sh --envelope 16G -- make verify-local GATE_TREES_CHANGE=optimize-gtk-lush-gates-and-ci`.
- [ ] 4.4 Sign commits with `git commit -S -F <msgfile>`, push, and watch PR CI runs (`timeout 540 gh run watch <id> --exit-status`, since `.github/workflows/ci.yml` changed) before merging.
