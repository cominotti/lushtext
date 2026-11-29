# Delta Specification: change-delivery-flow

## MODIFIED Requirements

### Requirement: CI workflows short-circuit docs-only pull requests without dropping required checks
Pull-request CI workflows SHALL classify `base...head` via `scripts/precommit-scope.py docs-only-range`, `gtk-lush-changed-range`, `axioms-changed-range`, and `stock-fixtures-changed-range`, skipping heavy build/test jobs on docs-only diffs, skipping GTK Lush CI checks when no GTK Lush build input changed, scoping `make gtk-lush-stock-fixtures` to `stock_fixtures_changed`, skipping `GTK Lush MSRV` when `GTK_LUSH_MSRV` equals `rust-toolchain.toml`, and running dormant `GTK Lush API Advisory` on scheduled/manual triggers while keeping every ruleset-required check job (`GTK Axioms`, `GTK Axioms (GNOME 50 floor)`, and PR `Kani Proof Harnesses`) reporting `Success`.

#### Scenario: Docs-only PR keeps required ruleset checks green
- **WHEN** a pull request touches only `docs/`, `openspec/`, `.claude/`, `.agents/`, or root `*.md`
- **THEN** `GTK Axioms`, `GTK Axioms (GNOME 50 floor)`, and the PR `Kani Proof Harnesses` jobs skip heavy containers via step conditions and exit 0, while non-required heavy jobs skip

#### Scenario: Non-gtk-lush PR skips GTK Lush checks cleanly
- **WHEN** a pull request modifies application or tooling files outside `crates/gtk-lush/`, `crates/gtk-lush-adoption-lab/`, `fixtures/gtk-lush-adoption/`, `.cargo/`, `workspace-hack/`, manifests, `Makefile`, `ci.yml`, and GTK axiom scripts
- **THEN** `GTK Lush MSRV` (also skipped whenever `GTK_LUSH_MSRV == rust-toolchain.toml`) and the `gtk-lush-*` steps (`gtk-lush-doctests`, `gtk-lush-examples`, and `gtk-lush-stock-fixtures` via `stock_fixtures_changed`) in `Non-widget Tests` skip, `GTK Lush API Advisory` runs on `schedule`/`workflow_dispatch` rather than PRs, and `GTK Axioms` / `GTK Axioms (GNOME 50 floor)` run their skip-stub step and report `Success`
