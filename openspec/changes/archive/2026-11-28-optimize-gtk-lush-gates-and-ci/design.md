# Design: Optimize GTK Lush Gates, CI & Adoption Matrix Integrity

## Context

Direct inspection and timing of the GTK Lush verification gates found: (a) 6 broken `standalone_example` paths in `docs/gtk-lush-adoption/matrix.toml` unchecked by `scripts/check-gtk-lush-adoption.py`; (b) CI `Lint` parity holes (`cargo fmt --all` missing widget tests, missing `check-gtk-axioms` and `check-session-hygiene`, and missing `check-cargo-public-api-install` if `API Advisory` moves off PRs); and (c) redundant container jobs and parallel `rlib` builds (`GTK Lush MSRV` on identical `1.98.0`, duplicate `gtk-lush-adoption-lab` CI step, un-scoped `stock-settle` GTK4 rebuilds, dormant PR `API Advisory`, and missing `workspace-hack` on internal tools).

## Decisions

### 1. Repair `matrix.toml` and harden `check-gtk-lush-adoption.py` + `check-gtk-lush-policy.py` with self-tests
- **Decision**: Fix all 6 broken `standalone_example` paths in `docs/gtk-lush-adoption/matrix.toml` (`signals_lifetime.rs`, `settle_timers.rs`, `tasks_dispatch.rs`, `viewport_observer.rs`, `proof_harness_basic.rs`, `fake_provider.rs`) and align `gtk-lush-proof-harness` row details (`session/`, `scratch.rs`, `gtk-lush-session`). Upgrade `scripts/check-gtk-lush-adoption.py` to parse and check existence of all file/directory paths in `standalone_example` and `stock_fixtures`, check `rust-version.workspace`/`lints.workspace` on `gtk-lush-adoption-lab`, and add `--self-test`. Upgrade `scripts/check-gtk-lush-policy.py` to cross-check `Makefile`'s `GTK_LUSH_PACKAGES`/`GTK_LUSH_CRATES` against `crates/gtk-lush/*`, enforce `FORBIDDEN_INTERNAL_TOOL_DEPS` (`workspace-hack` checked at repo root, `cargo-gtk-proof`, `crates/gtk-axioms`) against family crates, keep family `version == "0.0.0"` reservation posture without forcing `publish = false` on family crates while enforcing `publish = false` + workspace metadata on internal tools (`cargo-gtk-proof`, `gtk-lush-adoption-lab`, `crates/gtk-axioms`), scan `tests/`/`benches/` defensively for SPDX headers, and add `--self-test`.
- **Rationale**: Prevents path drift in `matrix.toml` or Makefile package lists while remaining pure Python (`< 50 ms`) and preserving `gtk-lush-workspace/spec.md` `Name reservation` (`0.0.0`).
- **Rejected alternatives**:
  - *Enforcing `publish = false` on family crates under `crates/gtk-lush/`*: **rejected** because `gtk-lush-workspace/spec.md:64-85` reserves `0.0.0` placeholder posture and none of the family manifests set `publish = false`.
  - *Adding `workspace-hack` to `LUSHTEXT_CRATES` path join (`crates/workspace-hack`)*: **rejected** because `workspace-hack/` lives at the repository root.

### 2. Close CI `Lint` parity and pre-commit Cargo overhead cleanly
- **Decision**: Update `.github/workflows/ci.yml` `Lint` to run `make check-fmt`, `make check-gtk-axioms`, `make check-session-hygiene`, and `make check-cargo-public-api-install`; run `make check-visual-proof-policy` in `Non-widget Tests` (where `cargo-gtk-proof` is already compiled). Pass `LUSHTEXT_PRECOMMIT=1` strictly from `.githooks/pre-commit` (never from `make check` or `make verify-local`) so `check-visual-proof-policy.py --self-test` skips invoking `cargo run -p cargo-gtk-proof` only during `pre-commit` when neither `policy.rs` nor `check-visual-proof-policy.py` changed in `origin/main...HEAD` or the working tree; standalone `make check`, `make verify-local`, and `make check-visual-proof-policy` always run both halves unconditionally.
- **Rationale**: Closes CI `Lint` parity holes and cuts redundant Cargo invocation in `pre-commit` without weakening `make check` or `make verify-local`.
- **Rejected alternatives**:
  - *Adding `crates/cargo-gtk-proof/` to `GTK_LUSH_PREFIXES`*: **rejected** because `cargo-gtk-proof` is not in `GTK_LUSH_PACKAGES` and would trigger `GTK Axioms`, `MSRV`, and `API Advisory` wastefully.

### 3. Eliminate duplicate CI jobs, `workspace-hack` split, and broad `stock-settle` rebuilds
- **Decision**:
  1. Add `workspace-hack` to `crates/cargo-gtk-proof/Cargo.toml` and `crates/gtk-lush-adoption-lab/Cargo.toml`, run `cargo hakari generate` (checking `build-aux/cargo-sources.json` via `make cargo-sources` if `Cargo.lock` changes), and add a `command -v cargo-hakari` guarded `cargo hakari verify` check to `make check-policy`.
  2. In `.github/workflows/ci.yml`, skip `GTK Lush MSRV` dynamically when `GTK_LUSH_MSRV == rust-toolchain.toml` (preserving `#4`'s stripped `dnf` lists), move `GTK Lush API Advisory` to scheduled/manual dispatch, and remove the duplicate `make gtk-lush-adoption-lab` step from `Non-widget Tests`.
  3. Add a `stock_fixtures_changed` output to `.github/workflows/ci.yml` `scope` and `scripts/precommit-scope.py` (`--self-test`) so `make gtk-lush-stock-fixtures` runs in CI and `make verify-local` only when `crates/gtk-lush/settle/` or `fixtures/gtk-lush-adoption/stock-settle/` changes (preserving `VERIFY_ALL_GTK_LUSH=1`). Wrap `gtk-lush-doctests` and `gtk-lush-adoption-lab` in `$(TEMP_SCOPE)` and delete leftover `fixtures/gtk-lush-adoption/stock-settle/target/`.
- **Rationale**: Preserves 100% of verification signal while eliminating duplicate container runs, duplicate `rlib` builds, and whole-GTK4 recompilations on unrelated edits.
- **Rejected alternatives**:
  - *Archiving `gtk-lush-adoption-lab` GUI or `stock-settle`*: **rejected** as explicitly required baseline evidence in `gtk-lush-internal-platform/spec.md:53-65`.
  - *Removing `check-cargo-public-api-install` from `make check-policy`*: **rejected** because it runs offline in `< 0.5 s` and prevents bitrot of the OpenSSL-4 advisory install script.
  - *Removing `make gtk-lush-examples`*: **rejected** because `Lint` uses `--all-features`, whereas `gtk-lush-examples` tests default features (and becomes fast after `#4`).

## Budget Exceptions & Ledger Axioms

- **Budget exceptions**: none.
- **Ledger axioms**: none.

## Timing

Timing: none (no timed path touched).

## Governance & Constitution Checklist

- Family leaf crates (`crates/gtk-lush/*`) stay completely free of `workspace-hack` and GPL dependencies; only `publish = false` internal tools (`cargo-gtk-proof`, `gtk-lush-adoption-lab`) share `workspace-hack`.

## Risks / Trade-offs

- **Risk**: `LUSHTEXT_PRECOMMIT=1` skipping Cargo inside `pre-commit` when `policy.rs` and `check-visual-proof-policy.py` are unchanged assumes `cargo-gtk-proof` unit tests in `nextest` / `verify-local` catch any indirect regression. **Mitigation**: Only `pre-commit` sets `LUSHTEXT_PRECOMMIT=1` and checks both `origin/main...HEAD` and working tree; `make check` and `make verify-local` always run both halves.
- **Risk**: Demoting `GTK Lush API Advisory` from PRs means a nightly rustdoc-JSON bump is noticed on scheduled runs rather than every PR. **Mitigation**: Keep `make gtk-lush-api-advisory` locally and `make check-cargo-public-api-install` in both `check-policy` and CI `Lint`.
