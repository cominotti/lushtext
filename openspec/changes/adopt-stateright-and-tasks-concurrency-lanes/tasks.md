# Tasks

**Kani:** `core-journal-and-write`, `core-multi-window`, `core-journal-liveness`, `core-journal-liveness-bound`, `core-second-writer` (sanity-checked after adding `#[cfg_attr(feature = "formal-models", derive(Hash))]` / `formal-models` visibility on `journal_model.rs` and `journal_core.rs`; zero semantic change to Kani harnesses).
**Timing:** `Timing: none (no timed path touched)` — standalone verification workspace and non-shipping `formal-models` feature only.

## 1. Phase 1 — Calibration baseline, `formal-models` seam, and standalone `formal/models/` workspace

- [x] 1.1 Verify failing-first / calibration probes in `formal/models/` before declaring green: `l1-prefix3` at 6 steps fails L1 while 7 steps passes, `K3Scope` K8 fails as expected, and deliberate scheduler/unwind/atomic mutants in `tasks-concurrency` fail `stateright` and `loom` (reproducing Track B2 calibration in `docs/next/formal-verification-complementary-lanes.md`).
- [x] 1.2 Add `formal-models` feature to `crates/lushtext-services/Cargo.toml` and `#[cfg(any(kani, test, feature = "test-utils", feature = "formal-models"))]` + `#[cfg_attr(feature = "formal-models", derive(Hash))]` in `draft_service.rs`, `journal_model.rs`, and `journal_core.rs`, ensuring shipping/default/release feature checks exclude `formal-models`.
- [x] 1.3 Create standalone workspace `formal/models/` (`Cargo.toml` with `stateright-journal` and `tasks-concurrency`, excluded from root `Cargo.toml` workspace), migrate Track B2 checks off `git worktree` + `.patch`, and retire `formal/evaluation/{stateright-shared,tasks-concurrency}`; verify `cargo hakari verify` and `invowk cmd check flatpak-cargo-sources` (no `Cargo.lock` / Flatpak churn).

## 2. Phase 2 — Invowk commands, bounded CI workflow, docs, and Review-Before-Smoke

- [x] 2.1 Add `invowk cmd formal stateright` (fast default + `--full` scheduled mode, `WORKERS <= 4`) and `invowk cmd formal loom` under `scripts/heavy.sh --mem 16G` in `invowkfile.cue`, and add `.github/workflows/formal-concurrency.yml` (fast PR tier on `draft_service` / `gtk-lush-tasks` changes; full tier weekly/dispatch); verify both commands pass locally under `scripts/heavy.sh`.
- [x] 2.2 Update `AGENTS.md`, `README.md`, `.agents/rules/{build.md,verification-runs.md}`, `docs/next/formal-verification.md`, `docs/next/formal-verification-complementary-lanes.md`, and `docs/next/formal-verification-next.md`.
- [x] 2.3 Run `invowk cmd check policy` (`check-hexagonal-boundaries.py`, `cargo hakari verify`, and non-shipping `formal-models` exclusion), the 5 affected scheduled Kani shards (`core-journal-and-write`, `core-multi-window`, `core-journal-liveness`, `core-journal-liveness-bound`, `core-second-writer`), and `invowk cmd check` + `invowk cmd test` inside `scripts/heavy.sh`; complete code review (including `rust-hex-arch` lens) and fixes, create signed commits (`git commit -S`), and push after `pre-push` gates pass.
