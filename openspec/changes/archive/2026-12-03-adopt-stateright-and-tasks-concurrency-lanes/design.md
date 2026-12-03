# Design

## Context

See `proposal.md` and the empirical Phase B decision record in `docs/next/formal-verification-complementary-lanes.md` (measured 2026-12-01). Track B2 passed all calibration checks and eliminates `env.rs` model drift while testing `gtk-lush-tasks` concurrency under `stateright` + `loom`.

## Goals / Non-Goals

**Goals:**
- Replace the fragile `git worktree` + `journal_model_pub.patch` evaluation script with a clean standalone `formal/models/` workspace importing real `lushtext-services` and `gtk-lush-tasks`.
- Gate `journal_model` exposure behind a non-shipping Cargo feature (`formal-models`), keeping release/Flatpak/Snap binaries unchanged.
- Wire `invowk cmd formal stateright`, `invowk cmd formal loom`, `scripts/heavy.sh --mem 16G` bounds, and `.github/workflows/formal-concurrency.yml`.

**Non-Goals:**
- Promoting ESBMC (Track B1, rejected on timeouts) or ASan/LSan (Track B3, remains optional nightly/local).
- Replacing or relaxing any Kani shard or `proof-strength` gate.

## Decisions

### D1. Standalone `formal/models/` Cargo workspace excluded from root `[workspace]`
- **Choice:** Place `formal/models/Cargo.toml` (`[workspace]` members `stateright-journal` and `tasks-concurrency`) in the root `Cargo.toml` `exclude` list, with path dependencies on `../../crates/lushtext-services` (`features = ["formal-models"]`) and `../../crates/gtk-lush/tasks`.
- **Rationale:** Keeps `stateright 0.31.0`, `loom 0.7.3`, and their transitive crates completely out of the root `Cargo.lock`, `workspace-hack`, `cargo deny` shipping checks, and Flatpak `cargo-sources.json`.
- **Rejected alternatives:**
  - *Adding `stateright`/`loom` as `dev-dependencies` in root workspace:* pollutes `Cargo.lock` and forces Flatpak vendoring (`cargo-sources.json`) updates for verification-only tools.
  - *Keeping `git worktree` + `.patch`:* breaks whenever `draft_service.rs` or `journal_core.rs` lines shift.

### D2. `formal-models` feature gating in `lushtext-services`
- **Choice:** Add `formal-models = []` in `crates/lushtext-services/Cargo.toml` (explicitly asserted absent in shipping builds alongside `test-utils` by `invowk cmd check` / policy lints). Expand `#[cfg(any(kani, test, feature = "test-utils", feature = "formal-models"))]` on `journal_model` and `#[cfg_attr(feature = "formal-models", derive(Hash))]` on `DeletionStep` and `Journal` state types.
- **Rationale:** Zero runtime/binary footprint in production; zero semantic difference when `cfg(kani)` compiles.

### D3. Fast vs Scheduled execution tiers & worker capping
- **Choice:**
  - `invowk cmd formal stateright` (fast default): runs `l1-prefix3` (`6`/`7` steps, `0.4 s`), `K3Scope` K8 (`6`/`7` steps, `0.1–0.4 s`), and `TwoWindowScope` (`7` steps, `3.4 s` / `42 MiB`) with `WORKERS <= 4` under `scripts/heavy.sh --mem 16G`.
  - `invowk cmd formal stateright --full` (scheduled/dispatch): adds `SingleWindowScope` (`8` steps, `~171.5 s` / `4.6 GiB`).
  - `invowk cmd formal loom`: runs `tasks-concurrency` (`stateright` scheduler + `loom` atomics, `<1 s` / `29 MiB`), preserving the explicit `fence(SeqCst)` calibration documented in `formal-verification-complementary-lanes.md`.
- **Budget exceptions:** None (`4.6 GiB` worst-case RSS fits cleanly inside the `16 GiB` `heavy.sh` cap and `12 GiB` CI runner budget).

### D4. Kani, GTK Axioms & Timing
- **Kani:** Adding `#[cfg(any(..., feature = "formal-models"))]` and `#[cfg_attr(feature = "formal-models", derive(Hash))]` touches `draft_service/journal_model.rs` and `journal_core.rs`; run the 5 affected shards (`core-journal-and-write`, `core-multi-window`, `core-journal-liveness`, `core-journal-liveness-bound`, `core-second-writer`) locally under `scripts/heavy.sh --envelope 16G` to confirm zero semantic change.
- **GTK axioms:** None (`gtk-lush-tasks` scheduler and `journal_model` are pure/non-GTK; no toolkit axiom touched).
- **Timing:** `Timing: none (no timed path touched)` — verification-only workspace and `#[cfg_attr(feature = "formal-models", ...)]` metadata.

## Risks / Trade-offs

- **[`formal-models` feature accidentally enabled in `workspace-hack` or shipping build]** -> *Mitigation:* Exclude `formal/models` from root `[workspace]`, assert `formal-models` is excluded from default/release feature checks in `scripts/` / `invowk cmd check`, and verify `cargo hakari verify`.
- **[Upstream `loom` SeqCst subtlety]** `loom 0.7.3` requires explicit `fence(SeqCst)` for cross-atomic `SeqCst` ordering as recorded in Track B2. -> *Mitigation:* Document and keep the calibration test in `tasks-concurrency` so future `loom` bumps re-check it.
