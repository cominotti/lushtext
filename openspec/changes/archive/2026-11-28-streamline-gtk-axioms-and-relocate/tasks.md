# Tasks: Streamline GTK Axioms & Relocate Out of Family Crates

- **Kani**: none (no proven module touched)
- **Timing**: none (no timed path touched; record `make gtk-axioms` before/after wall-clock time)

## 1. Relocate `gtk-lush-axioms` & `axiom_probes.rs` Outside `crates/gtk-lush/`

- [x] 1.1 Record baseline wall-clock timing for `scripts/heavy.sh -- make gtk-axioms GTK_LUSH_AXIOMS_INCLUDE_SLOW=0`.
- [x] 1.2 Move `crates/gtk-lush/axioms/` to `crates/gtk-axioms/` (`publish = false`, updating root `Cargo.toml` workspace members/deps), move `crates/gtk-lush-adoption-lab/tests/axiom_probes.rs` to `crates/gtk-axioms/tests/axiom_probes.rs` with `gtk-lush-proof-harness` in `[dev-dependencies]`, and remove `gtk-lush-axioms` from `crates/gtk-lush-adoption-lab/Cargo.toml`. Verify `cargo test --no-run -p gtk-lush-axioms --test axiom_probes` and `cargo nextest run -p gtk-lush-adoption-lab` succeed.
- [x] 1.3 Remove `gtk-lush-axioms` from `GTK_LUSH_PACKAGES` / `GTK_LUSH_CRATES` in `Makefile`, `scripts/check-gtk-lush-policy.py` (extending `check_workspace_tools` to cover `crates/gtk-axioms`), `scripts/check-gtk-lush-adoption.py`, and `docs/gtk-lush-adoption/{matrix.toml,api-review.md}`; update hardcoded `crates/gtk-lush/axioms` paths in `scripts/check-threshold-kinds.py:299`, `scripts/lint-advisory-policy.toml:414,462,472-474`, `scripts/check-signal-connections.py:26`, and `.config/nextest.toml:18`. Drop `libadwaita-devel` and `gtksourceview5-devel` from family-only CI steps (`gtk-lush-msrv`, `gtk-lush-api-advisory`) in `.github/workflows/ci.yml`.
- [x] 1.4 Update `scripts/precommit-scope.py` (excluding `gtk-axiom-ledger.md` from `allowlisted()` and emitting dedicated `axioms_changed` covering `crates/gtk-axioms/`, `gtk-axiom-ledger.md`, `scripts/run-gtk-axioms.sh`, `scripts/check-gtk-axioms.py`, `scripts/headless-session`, `crates/gtk-lush/proof-harness/`) and wire `axioms_changed` into `.github/workflows/ci.yml` `scope` + `GTK Axioms` jobs. Verify `scripts/precommit-scope.py --self-test` and `make check-gtk-lush-policy` pass.

## 2. Collapse 115 Examples into Unified `sample` Binary & Fix `check-gtk-axioms.py`

- [x] 2.1 Write failing-first `--self-test` cases in `scripts/check-gtk-axioms.py` covering a 3-digit axiom ID (`A109` / orphaned `a109_ghost`), unified `sample` registration, and `Sample` ledger cells (confirming the old `a\d{2}_` check misses 3-digit drift).
- [x] 2.2 Consolidate the 115 `examples/a*.rs` targets into one `crates/gtk-axioms/examples/sample.rs` binary with modular per-axiom builders under `examples/sample/`, preserving `--axiom <id>`, `--check`, `--help`, custom flags (`A69`, `A70`, `A84`, `A85`), and exit `77` outside private headless sessions. Verify `cargo build -p gtk-lush-axioms --example sample` succeeds.
- [x] 2.3 Update `scripts/check-gtk-axioms.py` (`parse_catalogue`, unified `check_sample_guards`, `Sample`-column parser across all 2-digit and 3-digit IDs), update `Makefile` (`gtk-axiom-sample`), rewrite `scripts/run-gtk-axioms.sh` (`all_examples`, `runtimes --only`, `self_test`, pre-building `axiom_probes --no-run` outside `run_headless`, and running `axiom_probes` + 3 representative `sample` CLI smokes instead of 115 duplicate runs), and add scoped `make gtk-axioms` to `make verify-local`. Verify `make check-gtk-axioms` and `make gtk-axioms` pass with improved wall-clock timing.

## 3. Fix `probe_a111`, Audit Empirical-Cost Thresholds & Update Docs

- [x] 3.1 Write a failing-first probe test confirming `probe_a111` returns `Holds` on non-Cairo renderers, then update `crates/gtk-axioms/src/probes/a111.rs` to return `FixtureInvalid` when `renderer != "GskCairoRenderer"`. Audit tight absolute microsecond thresholds (`a79`, `a100`, etc.) for CI noise risk.
- [x] 3.2 Update the ~115 `Sample` cells in `.agents/skills/gtk4-libadwaita-internals/references/gtk-axiom-ledger.md` (distinguishing structural vs. empirical-cost axioms and referencing `sample --axiom A<id>`), and update `crates/gtk-axioms/{README.md,CHANGELOG.md}`, `crates/gtk-lush/{GOVERNANCE.md,README.md}`, `docs/next/gtk-lush.md`, `AGENTS.md:46`, `README.md:638-645`, `.agents/rules/{build.md,rust.md,widget-wiring.md}`, and `.agents/skills/{gtk4-libadwaita-internals,gtk-testing,gtk-lush-stewardship}/SKILL.md`.

## 4. Review, Archive, Final Verification & Commit

- [x] 4.1 Run 3-lens code review (build/CI/scripts, GTK axioms/runtime, architecture/docs) and fix all findings.
- [ ] 4.2 Archive-Before-Final-Gate: sync delta specs into `openspec/specs/` and archive `streamline-gtk-axioms-and-relocate` on the branch.
- [ ] 4.3 Run `scripts/heavy.sh --envelope 16G -- make verify-local GATE_TREES_CHANGE=streamline-gtk-axioms-and-relocate` and `scripts/heavy.sh -- make gtk-axioms GTK_LUSH_AXIOMS_INCLUDE_SLOW=0`.
- [ ] 4.4 Sign commits with `git commit -S -F <msgfile>`, push, and watch PR CI runs (`timeout 540 gh run watch <id> --exit-status`, since `.github/workflows/ci.yml` changed) before merging.
