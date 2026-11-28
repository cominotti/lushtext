# Design: Streamline GTK Axioms & Relocate Out of Family Crates

## Context

`gtk-lush-axioms` (41,230 LOC across 249 `.rs` files) currently lives inside `crates/gtk-lush/axioms/`, accounts for 77.2% of `crates/gtk-lush/` LOC, forces `libadwaita`/`pango`/`sourceview5` dependencies onto family CI lanes, exiles `axiom_probes.rs` into `gtk-lush-adoption-lab`, compiles 115 separate example binaries, and executes every probe twice in `make gtk-axioms`. Meanwhile `scripts/check-gtk-axioms.py:147` misses 27 three-digit examples (`a100_`–`a135_`), and `probe_a111` returns `Verdict::Holds` vacuously on non-Cairo renderers.

## Decisions

### 1. Relocate directory to `crates/gtk-axioms/` while preserving crate name `gtk-lush-axioms`
- **Decision**: Move `crates/gtk-lush/axioms/` to `crates/gtk-axioms/` (mirroring `crates/cargo-gtk-proof/`, with `publish = false`) and move `crates/gtk-lush-adoption-lab/tests/axiom_probes.rs` to `crates/gtk-axioms/tests/axiom_probes.rs` using `gtk-lush-proof-harness` in `[dev-dependencies]`. Keep package name `gtk-lush-axioms` (library `gtk_lush_axioms`), remove it from `GTK_LUSH_PACKAGES` / `crates/gtk-lush/` policy / `matrix.toml`, register `crates/gtk-axioms` in `check_workspace_tools` (`scripts/check-gtk-lush-policy.py`), and update all hardcoded path references (`scripts/check-threshold-kinds.py:299`, `scripts/lint-advisory-policy.toml`, `scripts/check-signal-connections.py:26`, `.config/nextest.toml:18`, docs/skills). Keep `axioms/src/session.rs` self-contained rather than adding `proof-harness` as a runtime dependency.
- **Rationale**: Immediately removes `libadwaita-devel` and `gtksourceview5-devel` from family-only CI jobs (`GTK Lush MSRV`, `GTK Lush API Advisory`), frees `adoption-lab` from hosting `axiom_probes`, and satisfies `GOVERNANCE.md` cleanly without renaming `gtk_lush_axioms::probe_aNN` across 115 ledger rows.
- **Rejected alternatives**:
  - *Renaming `gtk-lush-axioms` to `gtk-axioms` everywhere*: **rejected** as unnecessary churn across 115 ledger rows and archived references.
  - *Leaving `axioms/` inside `crates/gtk-lush/`*: **rejected** because it keeps breaking the family's GTK4-only footprint and leaf-crate rule.

### 2. Collapse 115 example binaries into one multi-axiom CLI binary (`examples/sample.rs`)
- **Decision**: Replace 115 individual `examples/aNN_*.rs` Cargo targets with one `examples/sample.rs` binary delegating to modular per-axiom builders under `examples/sample/` (submodules, avoiding a monolith), supporting `--axiom <id>`, `--check`, `--help`, custom flags (`A69`, `A70`, `A84`, `A85`), and live-desktop exit `77`.
- **Rationale**: Eliminates 114 Cargo link targets from `clippy --all-targets`, `make gtk-axioms`, `make gtk-axioms-runtimes`, and `make check`, while keeping interactive per-axiom inspection and per-axiom process isolation intact.
- **Rejected alternatives**:
  - *Keeping 115 separate example binaries*: **rejected** because 111 are pure boilerplate around `support::run(AxiomId::new(N), build)`.

### 3. Pre-build `axiom_probes --no-run` and eliminate 2× probe execution
- **Decision**: In `scripts/run-gtk-axioms.sh`, compile `cargo test -p gtk-lush-axioms --test axiom_probes --no-run` *before* `run_headless`, then run `axiom_probes` (every probe in its own child process) followed by 3 representative CLI smoke runs of the unified `sample` binary (plain `--check`, custom-flag `--check` for `A69`, `--help` + live-desktop exit `77`). Update `scripts/check-gtk-axioms.py` to validate the unified sample registry across ALL IDs (fixing `:147` 2-digit regex `a\d{2}_`) and add `make gtk-axioms` to `make verify-local` only when `crates/gtk-axioms/`, `gtk-axiom-ledger.md`, or `scripts/run-gtk-axioms.sh` changed.
- **Rationale**: Stops holding Mutter idle and scanning rustc stderr during `axiom_probes` compilation, cuts CI `GTK Axioms` runtime nearly in half across both Fedora 44/45 jobs, and prevents 3-digit example drift.

### 4. Fix `probe_a111` vacuous pass and distinguish structural vs. empirical-cost verdicts
- **Decision**: Make `probes/a111.rs` return `FixtureInvalid` on non-Cairo renderers rather than `Verdict::Holds`. Amend `gtk-lush-axioms` and `gtk-axiom-ledger` specs to distinguish structural axioms (zero duration assertions) from explicitly designated empirical-cost axioms (`A51`, `A74`, `A76`, `A77`, `A79`, `A81`, `A86`–`A93`, `A96`, `A98`–`A100`, `A102`, `A107`–`A111`).
- **Empirical-cost threshold audit**:
  - `a100`: replaced single-shot `forward_from_start_us` with `min` over `SCANNED_ROUNDS = 5` calls (recording `scanned_rounds_us`) before checking `scanned_us < 2_000 && unscanned_us > scanned_us * 10` (observed ~`2 µs` vs ~`70 ms`), eliminating single-shot main-thread preemption noise.
  - `a85`: widened `LARGE_BYTES` from `512 KiB` to `1 MiB` (`1024 * 1024`) after observing 512 KiB finish inside GtkSourceView's ~13 ms first-update slice (`0` worker emissions, spurious `FixtureInvalid`) on quiet CPUs.
  - `a86`: widened `UNRELATED_ROWS` from `1_500` to `2_500` after observing `text_0` jitter compress `text_1500 / text_0` to `1.79×`–`1.88×` vs the `2×` ratio threshold (`2_500` rows restores a >`3.5×`–`4.4×` margin).
  - Kept unchanged with documented headroom: `a79` (`delimited < 1_000 µs` across 3 sizes already takes `min` of 3 rounds; observed `1–6 µs` vs `35–140 ms`, >160× headroom), `a98` (`plain_busy < 8_000 µs` paired with `4×` ratio), `a102` (`worst_dispatch_us < 8_000 µs`, intentional `B_INTERACT_US` axiom), and `a76`/`a99`/`a108`/`a110` (already floor/slack-guarded).
- **Rationale**: Honest specifications that match the 22 real empirical-cost probes while eliminating silent false positives and CPU-jitter flakiness.
- **Rejected alternatives**:
  - *Rewriting all 22 empirical-cost probes into artificial non-timing checks*: **rejected** because A86–A93, A96, A98–A100, A102, and A107–A111 are inherently cost/scaling facts.

## Budget Exceptions & Ledger Axioms

- **Budget exceptions**: none.
- **Ledger axioms**: touches the `gtk-lush-axioms` harness and `A111` non-Cairo verdict rule; all existing pinned axioms (A1–A135) keep their statements and probes.

## Timing

Timing: none (no timed path touched); before/after `scripts/heavy.sh --envelope 16G -- make gtk-axioms GTK_LUSH_AXIOMS_INCLUDE_SLOW=0` wall-clock time:
- Baseline (`task-40`): `600.81 s` (`exit=0`)
- After (`task-544`): `288.87 s` (`exit=0`, `-311.94 s` / `-51.9%`, `2.08×` faster; 114 probes + unified `sample` CLI smoke checks, 1 slow `A92` skipped)

## Governance & Constitution Checklist

- Strengthens `crates/gtk-lush/` constitution compliance by removing the sole non-library verification crate (77.2% of `crates/gtk-lush/` LOC and its `libadwaita`/`pango`/`sourceview5` dependencies) out of the family into `crates/gtk-axioms/`.

## Risks / Trade-offs

- **Risk**: `scripts/precommit-scope.py` treats `.agents/` as `allowlisted()` (`docs-only`), which would cause a ledger-only edit (`gtk-axiom-ledger.md`) to set `docs_only=true` and skip `GTK Axioms` CI and `verify-local`; meanwhile adding `crates/gtk-axioms/` to `GTK_LUSH_PREFIXES` would needlessly trigger `GTK Lush MSRV` and `API Advisory`. **Mitigation**: Explicitly exclude `gtk-axiom-ledger.md` from `allowlisted()` in `scripts/precommit-scope.py` AND emit a dedicated `axioms_changed` output in `precommit-scope.py` / `.github/workflows/ci.yml` `scope` driving `GTK Axioms` and `GTK Axioms (GNOME 50 floor)`.
- **Risk**: Collapsing 115 binaries requires updating `make gtk-axiom-sample`, `make gtk-axioms-runtimes`, and `check-gtk-axioms.py`. **Mitigation**: Keep `make gtk-axiom-sample AXIOM=<id>` CLI syntax identical for developers and verify both `--self-test` and `make gtk-axioms` locally.
