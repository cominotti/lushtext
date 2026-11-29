# Proposal: Optimize GTK Lush Gates, CI & Adoption Matrix Integrity

## Why

Auditing `Makefile`, `.github/workflows/ci.yml`, `scripts/check-gtk-lush-*.py`, `scripts/precommit-scope.py`, and `docs/gtk-lush-adoption/matrix.toml` exposed substantial local/CI build waste paired with concrete parity and drift blind spots:

1. **Silent drift in `docs/gtk-lush-adoption/matrix.toml` & unverified policy scripts**:
   - **6 of 7** remaining family `standalone_example` entries in `docs/gtk-lush-adoption/matrix.toml` (after `streamline-gtk-axioms-and-relocate` removes `gtk-lush-axioms`) point to **non-existent files** (`signals.rs`, `settle.rs`, `tasks.rs`, `viewport.rs`, `harness.rs`, `spine.rs` instead of `signals_lifetime.rs`, `settle_timers.rs`, `tasks_dispatch.rs`, `viewport_observer.rs`, `proof_harness_basic.rs`, `fake_provider.rs`). `scripts/check-gtk-lush-adoption.py:118-122` passed in `25.7 ms` with `rc=0` because it only checks `isinstance(value, str) and value.strip()` and never verifies paths on disk.
   - Neither `scripts/check-gtk-lush-policy.py` nor `scripts/check-gtk-lush-adoption.py` has a `--self-test`, `check-gtk-lush-policy.py` does not verify `Makefile`'s `GTK_LUSH_PACKAGES`/`GTK_LUSH_CRATES` against `crates/gtk-lush/*`, and `check-gtk-lush-policy.py` lacks an explicit `FORBIDDEN_INTERNAL_TOOL_DEPS` check banning `workspace-hack` (at repo root, not `crates/workspace-hack`), `cargo-gtk-proof`, and `crates/gtk-axioms`.
2. **CI `Lint` vs. local `make check-policy` parity gaps**:
   - `.github/workflows/ci.yml:113-173` runs `cargo fmt --all -- --check` instead of `make check-fmt` (missing `crates/lushtext/tests/widget/*.rs` formatting checks) and omits `make check-gtk-axioms`, `make check-session-hygiene`, `make check-cargo-public-api-install` (if `API Advisory` leaves PRs), and `make check-visual-proof-policy` on code PRs.
3. **Redundant CI jobs, duplicate `rlib` compilation, and dormant-track drag**:
   - **CI `GTK Lush MSRV` (`ci.yml:228-257`)** compiles the exact same `1.98.0` compiler pinned in `rust-toolchain.toml:2` and already checked by `Lint` and `Non-widget Tests` — spinning up a dedicated Fedora 45 container + cache for zero additional signal while `GTK_LUSH_MSRV == rust-toolchain.toml`.
   - **CI `Non-widget Tests` (`ci.yml:222`)** runs `make gtk-lush-adoption-lab` (`cargo test -p gtk-lush-adoption-lab --bins`) immediately after `cargo nextest run --workspace` (`ci.yml:210`), which already runs those same 7 tests (`.config/nextest.toml:5` excludes only `widget` and `axiom_probes`).
   - **CI `GTK Lush API Advisory` (`ci.yml:259-317`)** spins up a dedicated Fedora 45 container, installs `nightly-2026-06-01`, compiles `cargo-semver-checks` + patches/compiles `cargo-public-api` from source, swallows non-zero `cargo semver-checks` results on unpublished `0.0.0` crates, and only checks `test -s` on un-diffed snapshots — for a publication track explicitly declared dormant (`GOVERNANCE.md:9-18`).
   - **Duplicate dependency builds**: internal `publish = false` tools `cargo-gtk-proof` and `gtk-lush-adoption-lab` omit `workspace-hack` from their `Cargo.toml`, forcing Cargo to compile parallel sets of `glib`/`gio`/`pango`/`serde` `rlib`s without unified feature fingerprints.
   - **`fixtures/gtk-lush-adoption/stock-settle`**: runs as an excluded standalone workspace with no `[profile.dev]` overrides and no `workspace-hack`, recompiling a full separate copy of `gtk4`/`glib` on every `gtk-lush` PR (and leaving `fixtures/gtk-lush-adoption/stock-settle/target/` residue on disk).
   - **Uncovered `TEMP_SCOPE` & pre-commit Cargo overhead**: `Makefile:1142` (`gtk-lush-adoption-lab`) and `Makefile:1190` (`gtk-lush-doctests`) omit `$(TEMP_SCOPE)`, and `Makefile:1108` (`check-visual-proof-policy`) spawns `cargo run -p cargo-gtk-proof` inside `make check-policy` on every `pre-commit` even when neither `policy.rs` nor `check-visual-proof-policy.py` changed.

## Demand Signal

1. **Evidence & check drift**: Eliminates silent 6-of-7 broken paths in `matrix.toml`, closes CI `Lint` parity holes (`make check-fmt`, `check-gtk-axioms`, `check-session-hygiene`), and adds `--self-test` + Makefile-list parity checks.
2. **CI & local build efficiency**: Cuts redundant container runs (`GTK Lush MSRV` while equal to pinned toolchain, duplicate `adoption-lab` CI step, un-scoped `stock-settle` GTK4 rebuilds, dormant PR `API Advisory` runs) and unifies `workspace-hack` across internal workspace tools.

## What Changes

- **Close CI `Lint` parity & scope gaps**:
  - Switch `.github/workflows/ci.yml:113` from `cargo fmt --all -- --check` to `make check-fmt`.
  - Add `make check-gtk-axioms`, `make check-session-hygiene`, and `make check-cargo-public-api-install` to CI `Lint`, and run `make check-visual-proof-policy` in CI `Non-widget Tests` (where `cargo-gtk-proof` is already built).
- **Fix `matrix.toml` & strengthen `check-gtk-lush-adoption.py` / `check-gtk-lush-policy.py`**:
  - Repair all 6 broken `standalone_example` paths in `docs/gtk-lush-adoption/matrix.toml` (`signals_lifetime.rs`, `settle_timers.rs`, `tasks_dispatch.rs`, `viewport_observer.rs`, `proof_harness_basic.rs`, `fake_provider.rs`) and align `gtk-lush-proof-harness` row details (`session/`, `scratch.rs`, `gtk-lush-session`).
  - Teach `scripts/check-gtk-lush-adoption.py` to verify file existence for every path referenced in `matrix.toml`, verify `rust-version.workspace` / `lints.workspace` on `gtk-lush-adoption-lab`, and add `--self-test`.
  - Teach `scripts/check-gtk-lush-policy.py` to check `Makefile`'s `GTK_LUSH_PACKAGES` / `GTK_LUSH_CRATES` against `crates/gtk-lush/*`, enforce `FORBIDDEN_INTERNAL_TOOL_DEPS` (`workspace-hack` at repo root, `cargo-gtk-proof`, `crates/gtk-axioms`) against family crates, keep `version == "0.0.0"` reservation posture on family crates while enforcing `publish = false` + workspace metadata on internal tools (`cargo-gtk-proof`, `gtk-lush-adoption-lab`, `crates/gtk-axioms`), scan `tests/`/`benches/` defensively for SPDX headers, and add `--self-test`.
- **Prune redundant / dormant-track overhead**:
  - Add `workspace-hack` to `crates/cargo-gtk-proof/Cargo.toml` and `crates/gtk-lush-adoption-lab/Cargo.toml`, run `cargo hakari generate` (checking `build-aux/cargo-sources.json` via `make cargo-sources` if `Cargo.lock` changes), and add a `command -v cargo-hakari` guarded `cargo hakari verify` / `generate --diff` drift gate in `make check-policy`.
  - Skip CI `GTK Lush MSRV` dynamically when `GTK_LUSH_MSRV == rust-toolchain.toml` (keeping `make gtk-lush-msrv` local and re-enabling automatically when MSRV diverges).
  - Move CI `GTK Lush API Advisory` to scheduled/manual dispatch while publication is dormant (`GOVERNANCE.md`), keeping `make check-cargo-public-api-install` active in both `make check-policy` and CI `Lint`.
  - Remove the redundant `make gtk-lush-adoption-lab` step from CI `Non-widget Tests` (`nextest --workspace` already executes those 7 tests; retain `make gtk-lush-adoption-lab` for local runs), while keeping `make gtk-lush-examples` (default-feature check, fast after `#4`).
  - Add a `stock_fixtures_changed` output to `.github/workflows/ci.yml` `scope` and `scripts/precommit-scope.py` (`--self-test`) so `make gtk-lush-stock-fixtures` runs in CI and `make verify-local` only when `crates/gtk-lush/settle/` or `fixtures/gtk-lush-adoption/stock-settle/` changes (preserving `VERIFY_ALL_GTK_LUSH=1`), and delete leftover `fixtures/gtk-lush-adoption/stock-settle/target/`.
  - Wrap `gtk-lush-doctests` and `gtk-lush-adoption-lab` in `$(TEMP_SCOPE)` (`Makefile:1142, 1190`).
  - Pass `LUSHTEXT_PRECOMMIT=1` from `.githooks/pre-commit` ONLY (not from `make check` or `make verify-local`) so `check-visual-proof-policy.py --self-test` skips `cargo run -p cargo-gtk-proof` only during pre-commit when neither `policy.rs` nor `check-visual-proof-policy.py` changed in `origin/main...HEAD` or the working tree (`make check` and `make verify-local` still run both halves unconditionally).

## Capabilities

### New Capabilities

### Modified Capabilities
- `gtk-lush-workspace`: Enforce `Makefile` package-list parity, `FORBIDDEN_INTERNAL_TOOL_DEPS`, internal-tool `publish = false`, `workspace-hack` unification, CI `Lint` parity, automatic MSRV-equal skip, and scheduled dormant API advisory.
- `gtk-lush-internal-platform`: Scope `stock-settle` execution to settle diffs and demote dormant PR API advisory while keeping `check-cargo-public-api-install` in `check-policy` and CI `Lint`.
- `gtk-lush-adoption-validation`: Validate real file existence for every path in `matrix.toml` with self-tests and repair the 6 broken example paths.

## Impact

- **Code & Build**: `.github/workflows/ci.yml`, `.githooks/pre-commit`, `Makefile`, `scripts/{check-gtk-lush-adoption.py,check-gtk-lush-policy.py,check-visual-proof-policy.py,precommit-scope.py}`, `crates/{cargo-gtk-proof,gtk-lush-adoption-lab}/Cargo.toml`, `workspace-hack/Cargo.toml`, `Cargo.lock` / `build-aux/cargo-sources.json` (if updated by hakari).
- **Docs & Evidence**: `docs/gtk-lush-adoption/matrix.toml`, `docs/next/gtk-lush.md`, `.agents/rules/build.md`, `.agents/rules/testing.md`.

## User-Visible Impact

None for end users; faster local `pre-commit` / `verify-local` and shorter PR CI wait times while catching real policy/format/ledger drift earlier. No capabilities on `main` are removed.

## Non-goals

- Enforcing `publish = false` on family crates under `crates/gtk-lush/` (preserves `gtk-lush-workspace/spec.md` `Name reservation` `0.0.0` posture).
- Archiving or deleting `gtk-lush-adoption-lab` GUI or `fixtures/gtk-lush-adoption/stock-settle` (explicitly retained baseline evidence in `gtk-lush-internal-platform/spec.md:53-65`).
- Removing `make check-cargo-public-api-install` from `make check-policy`.
- Adding `crates/cargo-gtk-proof/` to `GTK_LUSH_PREFIXES` in `scripts/precommit-scope.py` (would needlessly trigger `GTK Axioms`, `MSRV`, and `API Advisory` on `cargo-gtk-proof` edits).
- Removing `make gtk-lush-examples` (tests default features in contrast to `clippy --all-features`).
- Touching `gtk-axiom-ledger.md` in `precommit-scope.py` (already owned by Wave 2 predecessor `streamline-gtk-axioms-and-relocate`).

## Coordination & Ordering

- **Wave 2**: Lands **after** `streamline-gtk-axioms-and-relocate` (`#4`, which removes `gtk-lush-axioms` from `GTK_LUSH_PACKAGES` / `matrix.toml` and wires `axioms_changed` / `gtk-axiom-ledger.md`) and **before** Wave 3 (`#6`, `#7`).
- Preserves `#4`'s `axioms_changed` and stripped `dnf` lists in `.github/workflows/ci.yml`, and coordinates on `check-visual-proof-policy.py` with `retire-legacy-python-visual-oracle` (`#6`).
