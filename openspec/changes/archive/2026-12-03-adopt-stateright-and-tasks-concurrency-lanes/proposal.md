# Proposal

## Why

Phase B Track B2 (`evaluate-complementary-verification-lanes`, 2026-12-01, `docs/next/formal-verification-complementary-lanes.md`) empirically validated two high-signal verification capabilities that Kani/CBMC alone either runs slowly or cannot model:
1. **`stateright` over real `journal_model.rs`:** Reproduces draft-journal liveness L1 (`6`-step fail / `7`-step pass in `0.4 s` vs Kani `15.8m` + `13.0m`), K8 (`0.1 s` vs `7.6m`), and `TwoWindowScope` (`3.4 s` / `42 MiB` / `3,317,157` states vs Kani `12.8m`), plus `SingleWindowScope` (`171.5 s` / `4.6 GiB` / `287.6M` states vs Kani `21.9m`) — yet today it relies on a disposable scratch worktree + `journal_model_pub.patch` in `formal/evaluation/stateright-shared/`.
2. **`stateright` + `loom` over `crates/gtk-lush/tasks/src/lib.rs`:** Exhaustively checks GLib priority scheduling, slab/unwind guards (`546`–`8,943` states in `0.1 s`–`0.2 s`), and weak-memory atomics (`0.2 s` / `29 MiB`) that Kani does not exercise — yet today lives only in `formal/evaluation/tasks-concurrency/`.

Promoting Track B2 into an isolated, maintained lane gives fast (`<5 s`) PR feedback on draft-journal and task-scheduler edits without adding `stateright`/`loom` to the shipping `Cargo.lock` or Flatpak `cargo-sources.json`.

## What Changes

- **Amend the Kani-only rule narrowly:** Keep Kani as the primary maintained formal tool for `crates/**` and promote Track B2 (`stateright 0.31.0` and `loom 0.7.3`) as maintained complementary model-checking and concurrency lanes based on the recorded 2026-12-01 empirical evidence (`docs/next/formal-verification-complementary-lanes.md`).
- **Standalone `formal/models/` workspace:** Create a dedicated workspace under `formal/models/` (excluded from the root workspace so root `Cargo.lock`, `workspace-hack`, and Flatpak `cargo-sources.json` remain untouched), containing `stateright-journal` and `tasks-concurrency`.
- **Zero-patch `formal-models` feature seam:** Expose `journal_model` read-only types in `lushtext-services` under `#[cfg(any(kani, test, feature = "test-utils", feature = "formal-models"))]` (with `#[cfg_attr(feature = "formal-models", derive(Hash))]` where needed, gated off shipping builds by `invowk cmd check`), retiring the fragile `git worktree` + `.patch` workaround and removing `formal/evaluation/{stateright-shared,tasks-concurrency}`.
- **Task commands & CI:** Add `invowk cmd formal stateright` and `invowk cmd formal loom` under `scripts/heavy.sh --mem 16G` (bounded workers `1..4`) plus `.github/workflows/formal-concurrency.yml` (fast PR tier ~5 s when `draft_service` or `gtk-lush-tasks` changes; full `SingleWindowScope` 8-step scheduled/dispatch tier).

## Capabilities

### New Capabilities
- `formal-verification-complementary-lanes`: Maintain standalone `stateright` state-space model checking for `journal_model` and `stateright`/`loom` concurrency checking for `gtk-lush-tasks` as isolated verification lanes alongside Kani.

### Modified Capabilities
- `formal-verification-kani`: Narrowly amend the Kani-only maintenance policy to adopt Track B2 (`stateright` and `loom`) under `formal/models/` based on the 2026-12-01 empirical decision record while keeping Kani as primary gate.

## Non-goals

- Adopting Track B1 (ESBMC — rejected on timeouts) or promoting Track B3 (ASan/LSan nightly C/FFI probes) in this change.
- Weakening or removing any existing Kani shard, PR gate, or `proof-strength` mutation oracle.
- Adding `stateright` or `loom` as dependencies of any crate in the root Cargo workspace or Flatpak manifest.

## User-Visible Impact

- No runtime UI or app-data change; contributors and CI gain sub-5-second model checking on multi-window draft journal invariants and `gtk-lush-tasks` concurrency without inflating Flatpak builds.

## Impact

- Crates & build files: root `Cargo.toml` (`exclude`), `crates/lushtext-services/{Cargo.toml,src/persistence/draft_service.rs,journal_core.rs}`, `crates/gtk-lush/tasks/src/lib.rs` (if any `formal-models` loom/cfg hook is needed), new `formal/models/{Cargo.toml,Cargo.lock,stateright-journal/,tasks-concurrency/}`, retire `formal/evaluation/{stateright-shared,tasks-concurrency}`.
- Tooling & CI: `invowkfile.cue`, `scripts/formal-models.sh` (or `scripts/formal-evaluation.sh` update), `.github/workflows/formal-concurrency.yml`.
- Documentation: `AGENTS.md`, `README.md`, `docs/next/formal-verification.md`, `docs/next/formal-verification-complementary-lanes.md`, `docs/next/formal-verification-next.md`, `.agents/rules/{build.md,verification-runs.md}`.
