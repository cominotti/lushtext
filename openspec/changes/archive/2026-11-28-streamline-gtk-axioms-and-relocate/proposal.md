# Proposal: Streamline GTK Axioms & Relocate Out of Family Crates

## Why

Empirical inspection of `crates/gtk-lush/axioms` reveals severe structural mismatch and build/CI redundancy:

1. **Misplaced in `crates/gtk-lush/` (`GOVERNANCE.md:20-43`)**:
   - `crates/gtk-lush/axioms/` contains **41,230 LOC** across **249 `.rs` files** (133 `src/`, 116 `examples/`), accounting for **77.2%** of all LOC and **88.9%** of `.rs` files in `crates/gtk-lush/`, yet it fails the afternoon-adoption test: it is a LushText/workspace toolkit-regression harness referencing LushText budgets and `GTK_LUSH_SESSION_BIN`, not an adoptable leaf library.
   - Its `Cargo.toml:25-30` pulls in `libadwaita`, `pango`, and `sourceview5`, breaking the family's clean GTK4 footprint, forcing `libadwaita-devel` and `gtksourceview5-devel` into `GTK Lush MSRV` and `GTK Lush API Advisory` CI jobs (`.github/workflows/ci.yml:242-246, 275`), causing drift in `GOVERNANCE.md:389-390`, and forcing the probe runner out into `crates/gtk-lush-adoption-lab/tests/axiom_probes.rs`.
2. **115 separate example binaries & 2× probe execution**:
   - `crates/gtk-lush/axioms/examples/` defines **115** separate Cargo example targets (`7,445 LOC`), 111 of which are trivial wrappers around `support::run(AxiomId::new(N), build)` (only `a69`, `a70`, `a84`, `a85` take extra flags). Every `make gtk-lush-examples`, `make gtk-lush-msrv`, `make gtk-axioms`, `make gtk-axioms-runtimes`, and `clippy --all-targets` links/builds 115 binaries.
   - `scripts/run-gtk-axioms.sh:427-447` builds all 115 example binaries, compiles & runs `axiom_probes` **inside** `run_headless` (holding Mutter idle during compilation and scanning compiler stderr with `WARNING_REGEX`), and then executes **all 115 `--check` binaries** again — invoking the exact same `probe()` functions twice on every PR across two required CI jobs (`Fedora 45` and `Fedora 44`) plus nightly `gtk-axioms-slow`.
3. **Gate & probe defects**:
   - `scripts/check-gtk-axioms.py:147` checks `re.fullmatch(r"a\d{2}_[a-z0-9_]+", stem)` (exact 2 digits!), silently skipping **27** three-digit examples (`a100_`–`a135_`), even though `run-gtk-axioms.sh:137-143` previously fixed that same bug.
   - `probes/a111.rs:92-99` returns `Ok(())` (`Verdict::Holds`) on non-Cairo renderers without asserting anything.
   - Both `gtk-lush-axioms/spec.md:80` and `axioms/src/lib.rs:18` forbid duration-based verdicts globally, yet **22** empirical-cost/timing-asserting probes (`a51`, `a74`, `a76`, `a77`, `a79`, `a81`, `a86`–`a93`, `a98`–`a100`, `a102`, `a107`–`a111`) assert microsecond thresholds or ratios inside `recorder.axiom(...)`, creating a rule-vs-reality mismatch and risking CI noise on tight absolute bounds (`a79 < 1 ms`, `a100 < 2 ms`).

## Demand Signal

1. **Build & CI runtime pain**: Eliminating 114 Cargo link targets and 2× probe execution cuts `make gtk-axioms` (and both required CI `GTK Axioms` lanes) nearly in half while isolating `libadwaita`/`pango`/`sourceview5` from the `gtk-lush` family.
2. **Evidence & check drift**: Closes the 3-digit check hole in `check-gtk-axioms.py`, fixes `a111` vacuous pass, moves `axiom_probes.rs` out of `adoption-lab`, and aligns specs/ledger with structural vs. empirical-cost verdicts.

## What Changes

- **Relocate `crates/gtk-lush/axioms/` → `crates/gtk-axioms/`** (keeping package name `gtk-lush-axioms` so `gtk_lush_axioms::probe_aNN` references in `gtk-axiom-ledger.md` require zero rename churn, while placing it outside `crates/gtk-lush/` as a workspace verification crate like `cargo-gtk-proof`, with `publish = false`).
- **Move `crates/gtk-lush-adoption-lab/tests/axiom_probes.rs` → `crates/gtk-axioms/tests/axiom_probes.rs`**: add `gtk-lush-proof-harness` to `crates/gtk-axioms/Cargo.toml` `[dev-dependencies]` (cleanly allowed outside `crates/gtk-lush/`), and remove `gtk-lush-axioms` from `crates/gtk-lush-adoption-lab/Cargo.toml`.
- **Remove `gtk-lush-axioms` from `GTK_LUSH_PACKAGES` / family policy / adoption matrix** and update all path-hardcoded tools/docs:
  - Update `Makefile`, `scripts/check-gtk-lush-policy.py` (removing `axioms` from `EXPECTED_MEMBERS` and registering `crates/gtk-axioms` in `check_workspace_tools`), `scripts/check-gtk-lush-adoption.py`, `docs/gtk-lush-adoption/{matrix.toml,api-review.md}`, `scripts/check-threshold-kinds.py:299`, `scripts/lint-advisory-policy.toml:414,462,472-474`, `scripts/check-signal-connections.py:26`, `.config/nextest.toml:18`, `crates/gtk-lush/{GOVERNANCE.md,README.md}`, `docs/next/gtk-lush.md`, `AGENTS.md:46`, `README.md:638-645`, `.agents/rules/{build.md,rust.md,widget-wiring.md}`, and `.agents/skills/{gtk4-libadwaita-internals,gtk-testing,gtk-lush-stewardship}/SKILL.md`.
  - Drop `libadwaita-devel` and `gtksourceview5-devel` from family-only CI steps (`gtk-lush-msrv`, `gtk-lush-api-advisory`) while keeping them in `GTK Axioms` jobs.
  - Exclude `.agents/skills/gtk4-libadwaita-internals/references/gtk-axiom-ledger.md` from `allowlisted()` (`docs-only`) in `scripts/precommit-scope.py` and emit a dedicated `axioms_changed` scope output (covering `crates/gtk-axioms/`, `gtk-axiom-ledger.md`, `scripts/run-gtk-axioms.sh`, `scripts/check-gtk-axioms.py`, `scripts/headless-session`, `crates/gtk-lush/proof-harness/`) so `GTK Axioms` triggers on ledger/axiom diffs without wasting family-only CI jobs.
- **Collapse 115 separate example binaries into 1 multi-axiom CLI binary** (`crates/gtk-axioms/examples/sample.rs` dispatching to modular per-axiom builders under `crates/gtk-axioms/examples/sample/`): supports `--axiom <id>`, `--check`, `--help`, custom measurement flags (`A69`, `A70`, `A84`, `A85`), and exit `77` outside a private headless session; update the `Sample` column across `gtk-axiom-ledger.md` to reference `sample --axiom A<id>`.
- **Streamline `scripts/run-gtk-axioms.sh` & `make verify-local`**:
  - Pre-build `cargo test -p gtk-lush-axioms --test axiom_probes --no-run` **outside** `run_headless`.
  - Eliminate 2× probe execution: run `axiom_probes` (all probes in isolated child processes) plus 3 representative CLI smoke checks on the unified `sample` binary (plain `--check`, custom-flag `--check`, `--help` + live-desktop exit `77`), updating `make gtk-axiom-sample`, `scripts/run-gtk-axioms.sh` `runtimes --only` / `self_test`, and `verify-local` (running `make gtk-axioms GTK_LUSH_AXIOMS_INCLUDE_SLOW=0` scoped strictly to `crates/gtk-axioms/`, `gtk-axiom-ledger.md`, or `scripts/run-gtk-axioms.sh`).
- **Fix `scripts/check-gtk-axioms.py`**: redesign `check_sample_guards`, `Sample`-column validation, and `self_test` for the unified sample registry across ALL IDs (`A1`–`A999+`, replacing `a\d{2}_`) with a 3-digit self-test (`A109`).
- **Fix `probe_a111` & duration-verdict rule**: change `probes/a111.rs:92-99` to report `FixtureInvalid` (never `Holds`) on non-Cairo renderers, and amend `gtk-lush-axioms` / `gtk-axiom-ledger` specs to distinguish **structural axioms** (zero duration thresholds) from **empirical-cost axioms** (audited ratios/bounds, reviewing tight absolute bounds like `a79 < 1 ms` and `a100 < 2 ms`).

## Capabilities

### New Capabilities

### Modified Capabilities
- `gtk-lush-axioms`: Relocate to workspace verification crate `crates/gtk-axioms/`, unify 115 examples into one multi-axiom sample binary, eliminate duplicate `--check` execution, fix `a111`, and distinguish structural vs. empirical-cost verdicts.
- `gtk-axiom-ledger`: Align ledger check/probe/sample references with `crates/gtk-axioms/` and unified `sample`, and distinguish structural vs. empirical-cost probe rules.
- `gtk-lush-workspace`: Exclude `gtk-lush-axioms` from `crates/gtk-lush/` family leaf-crate lists and CI `GTK_LUSH_PACKAGES` alongside `cargo-gtk-proof`.
- `gtk-lush-adoption-validation`: Remove `axiom_probes` and `gtk-lush-axioms` from `gtk-lush-adoption-lab` and `matrix.toml` (relocated outside the family).

## Impact

- **Code & Build**: `crates/gtk-lush/axioms/**` → `crates/gtk-axioms/**`, `crates/gtk-lush-adoption-lab/{Cargo.toml,tests/axiom_probes.rs}`, `Cargo.toml`, `Makefile`, `scripts/{run-gtk-axioms.sh,check-gtk-axioms.py,check-gtk-lush-policy.py,check-gtk-lush-adoption.py,check-threshold-kinds.py,lint-advisory-policy.toml,check-signal-connections.py,precommit-scope.py}`, `.config/nextest.toml`, `.github/workflows/ci.yml`.
- **Docs & Evidence**: `crates/gtk-axioms/{README.md,CHANGELOG.md}`, `crates/gtk-lush/{GOVERNANCE.md,README.md}`, `docs/next/gtk-lush.md`, `docs/gtk-lush-adoption/{matrix.toml,api-review.md}`, `AGENTS.md`, `README.md`, `.agents/rules/{build.md,rust.md,widget-wiring.md}`, `.agents/skills/gtk4-libadwaita-internals/references/gtk-axiom-ledger.md`, `.agents/skills/{gtk4-libadwaita-internals,gtk-testing,gtk-lush-stewardship}/SKILL.md`.

## User-Visible Impact

None on shipped LushText; developers running `make gtk-axiom-sample AXIOM=<id>` use the same Make interface (backed by `sample --axiom <id>`). No capabilities on `main` are removed.

## Non-goals

- Rewriting all ~22 empirical-cost/timing-asserting probes (`a108`, `a111`, etc.) into artificial non-timing checks.
- Removing interactive per-axiom sample UIs or removing per-axiom OS process isolation in `axiom_probes`.
- Renaming the Rust crate identifier `gtk_lush_axioms` or changing `AxiomId` numbering across the ledger.
- Deduplicating `crates/gtk-axioms/src/session.rs` onto `gtk-lush-proof-harness` (`proof-harness` stays a `[dev-dependencies]` crate for `tests/axiom_probes.rs` only, keeping library builds minimal).

## Coordination & Ordering

- **Wave 2**: Lands **after** Wave 1 (`#1`–`#3`) and **before** `optimize-gtk-lush-gates-and-ci` (`#5`), so `#5` operates on the cleaned `GTK_LUSH_PACKAGES`, `matrix.toml`, `check-gtk-lush-policy.py`, `precommit-scope.py` (`axioms_changed` vs `gtk_lush_changed`), and `.github/workflows/ci.yml`.
- Shares `openspec/specs/gtk-lush-adoption-validation/spec.md` (`Adoption lab proves every functional GTK Lush crate as a real consumer`) with `retire-gtk-lush-proof-spine` (`#7`), which preserves this change's `axiom_probes` / `gtk-lush-axioms` exclusion.
