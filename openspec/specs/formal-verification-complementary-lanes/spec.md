# formal-verification-complementary-lanes Specification

## Purpose

Defines the isolated `formal/models/` workspace (`stateright-journal` and `tasks-concurrency`), gated `formal-models` seam, and bounded Stateright/Loom verification lanes complementary to Kani.

## Requirements

### Requirement: Isolated formal/models workspace stays outside shipping builds and Cargo.lock
The `stateright-journal` and `tasks-concurrency` crates SHALL live in a standalone Cargo workspace under `formal/models/` excluded from the root `[workspace]` so root `Cargo.lock`, `workspace-hack`, and Flatpak `cargo-sources.json` remain unchanged.

#### Scenario: Shipping and policy gates pass without formal/models dependencies
- **WHEN** `invowk cmd check`, `cargo hakari verify`, and Flatpak `cargo-sources` checks run on the root workspace
- **THEN** neither `stateright` nor `loom` appears in root `Cargo.lock` or any shipped binary dependency tree

### Requirement: Stateright journal model drives real production journal_model without patch drift
`stateright-journal` SHALL depend directly on `lushtext-services` with a gated `formal-models` feature exposing `journal_model` read-only types (`#[cfg(any(kani, test, feature = "test-utils", feature = "formal-models"))]`), replacing scratch worktree patches and verifying L1, K8, `TwoWindowScope`, and `SingleWindowScope`.

#### Scenario: Fast and scheduled stateright checks match Kani outcomes without patch drift
- **WHEN** `invowk cmd formal stateright` runs the fast tier (`l1-prefix3` 6/7-step, `K3Scope` K8, `TwoWindowScope` 7-step) or scheduled `SingleWindowScope` 8-step check
- **THEN** it checks the live `journal_core` and `journal_model` code directly and fails on calibration violations (such as L1 at 6 steps or K8 multi-process loss)

### Requirement: Tasks concurrency lane verifies gtk-lush-tasks under stateright and loom
`tasks-concurrency` SHALL model-check `crates/gtk-lush/tasks/src/lib.rs` priority scheduling, slab/unwind guards, and weak-memory atomics under `stateright` and `loom`, including deliberate calibration mutants that must fail.

#### Scenario: Deliberate scheduler or atomic regression fails tasks-concurrency
- **WHEN** a `stateright` scheduler mutant or `loom` weak-memory regression is tested in `invowk cmd formal loom`
- **THEN** the concurrency suite detects the invariant or ordering failure deterministically

### Requirement: Complementary formal commands run bounded under heavy.sh and CI workflows
`invowk cmd formal stateright` and `invowk cmd formal loom` SHALL execute under `scripts/heavy.sh --mem 16G` with bounded worker threads (`1..4`), and `.github/workflows/formal-concurrency.yml` SHALL run the fast tier on relevant PRs and the full tier weekly/by dispatch.

#### Scenario: Bounded CI concurrency workflow completes within job limits
- **WHEN** a PR modifies `draft_service` or `gtk-lush-tasks`
- **THEN** `.github/workflows/formal-concurrency.yml` runs the fast `<10 s` `stateright` and `loom` suite without exhausting runner memory or time
