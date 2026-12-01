## 0. Verification scope

- **Kani:** `Kani: none (no proven module touched)`. No `crates/` source, `kani_proofs.rs`, or `scripts/kani-shards.py` entry is modified. (Track B1 invokes `cargo kani --only-codegen` in read-only fashion against `build/formal-evaluation/` to emit GOTO binaries for ESBMC.)
- **Timing:** `Timing: none (no timed path touched)`. Recorded checker/sanitizer durations and RSS figures are resource cost measurements under `scripts/heavy.sh --mem 16G`, never responsiveness timing verdicts.
- **Proof strength:** Not run (no proven module or Kani harness touched).
- **Failing-first calibration checks (per track):**
  - Track B1 (ESBMC): reproduce known `should_panic` / mutant counterexamples on `widgets-geometry` and `core-replace-protocol` GOTO binaries if ESBMC accepts Kani `0.68.0` GOTO, or verify fail-closed abort on incompatible GOTO/intrinsic diagnostics.
  - Track B2 (`stateright-shared`): reproduce known K8 two-process violation (`body without an entry` at 6 actions, S1 loss at 7 actions) on the real `journal_core` / `journal_model` before recording passing S1–S4 / L1 metrics.
  - Track B2 (`tasks-concurrency`): inject a deliberate weak-ordering / lost-wakeup mutant (e.g., `Relaxed` on `WAKE_ARMED` or skipping re-arm in `drain_pending_tasks_source`) and verify `loom` / `stateright` fails on it, plus test `SlotGuard` drop on main thread vs worker thread.
  - Track B3 (ASan/LSan): run a deliberate 1-byte C/FFI heap OOB/UAF evaluation probe and verify ASan fails with `heap-buffer-overflow` / `heap-use-after-free` before measuring clean target runs.

## 1. Gate audit, scaffolding, and script plumbing

- [x] 1.1 Verify pre-implementation gate assumptions (`scripts/check-policy.sh` scan roots including `invowkfile` `shellcheck` vs `agent-helpers` `pgrep -f`/`pkill -f`, `scripts/check-gtk-lush-policy.py`, `scripts/check-terminology.py`, `sonar-project.properties`) and record the exact baseline in the evaluation log.
- [x] 1.2 Add `formal/evaluation/stateright-shared/` and `formal/evaluation/tasks-concurrency/` to root `Cargo.toml` `exclude`, and create `formal/evaluation/asan/lsan.supp` plus READMEs inside each new `formal/evaluation/*` directory marking them as disposable evaluation artifacts outside all gates.
- [x] 1.3 Extend `scripts/formal-evaluation.sh` (invoked via `invowk cmd formal eval`, alongside the `kani formal-eval` alias) with `esbmc-install`, `esbmc-versions`, `esbmc-check`, `b2-shared`, `b2-tasks`, `asan-probe`, and `phase-b-all`:
  - wrap each build/check invocation in its own `scripts/heavy.sh --mem 16G --` call (`FORMAL_EVAL_MEM_MB=14336`);
  - use `verify_sha` for ESBMC binary download verification into `build/formal-evaluation/tools/esbmc`;
  - print clear missing-tool diagnostics;
  - use zero `pgrep -f`/`pkill -f` so `check-agent-helpers` and `check-policy.sh invowkfile` (`shellcheck`) stay green.
- [x] 1.4 Confirm `invowk cmd check`, `invowk cmd check policy`, `cargo deny check`, and `cargo hakari verify` pass unchanged with no Phase B tools installed.

## 2. Track B1 — ESBMC over Kani GOTO binaries (4 h time-box)

- [x] 2.1 Resolve the latest official Linux x86_64 ESBMC release, record its URL and SHA-256 in `scripts/formal-evaluation.sh`, and implement `esbmc-install` and `esbmc-versions`.
- [x] 2.2 Generate Kani `0.68.0` `--only-codegen` GOTO binaries into `build/formal-evaluation/esbmc-goto/` for `widgets-geometry` and `core-replace-protocol`, and run `scripts/formal-evaluation.sh esbmc-check` (`esbmc --binary`).
- [x] 2.3 **Fail-closed calibration / abort gate:** If ESBMC rejects Kani `0.68.0` GOTO binaries or fails calibration without patching ESBMC, stop B1 immediately, capture exact versions, commands, and verbatim diagnostics into `docs/next/formal-verification-complementary-lanes.md`, and record Reject/Defer. Otherwise, run CBMC-ceiling probes (`core-minimap-binning` 4-row probe, `replace/stream`, `--k-induction` on `settings_write_batch`) and record wall time, peak RSS, and verdicts.

## 3. Track B2 — `stateright` over shared `journal_model.rs` & `gtk-lush-tasks` under `stateright` + `loom` (6 h time-box)

- [x] 3.1 Create `formal/evaluation/stateright-shared/` (`[workspace]` empty, `.cargo/config.toml` -> `build/formal-evaluation/target-stateright-shared`, `Cargo.lock`) running inside the detached scratch worktree (`build/formal-evaluation/scratch/b2-shared`, rebased after Change 1 has unified `journal_core` claim/cleanup-ownership calls in `journal_model.rs`), with `journal_model_pub.patch` providing: (a) `pub` visibility under `#[cfg(feature = "test-utils")]` for `journal_model` (`draft_service.rs`) and all nested structs/enums/fields (`Process`, `Window`, `Editor`, `DiskEntry`, `LaneUse`, `LaneHolder`, `Journal`, plus driver items `Choices`, `Scope`, `Action`, `Fault`, `SingleWindowScope`, `previous_session`, `step`, `exec_cleanup_one`), (b) `#[derive(Clone, Debug, Hash, PartialEq, Eq)]` on `Journal` and nested types (plus `Hash` on `Fault`, `Action`, and `DeletionStep` in `journal_core.rs` or a newtype wrapper hash), (c) wrapping `journal.step(...)` in `std::panic::catch_unwind(std::panic::AssertUnwindSafe(...))` (or capturing S2's `assert!` in `exec_cleanup_one` cleanly as a `Property::always` violation instead of crashing a worker thread), and (d) local definitions of `K3Scope` and `TwoWindowScope` inside `stateright-shared` (since they live in `kani_proofs.rs`, not `journal_model.rs`).
- [x] 3.2 Run failing-first calibration (`K3Scope` K8 violation at 6 and 7 actions) and then full explorations (`SingleWindowScope`, `TwoWindowScope`, bounded L1) via `scripts/formal-evaluation.sh b2-shared`; record wall time, peak RSS, and distinct states against post-Phase-6 Kani (`core-journal-and-write` `21.9m`, `core-journal-liveness` `15.8m`, `core-multi-window` `12.8m`). Clean up the detached scratch worktree afterward.
- [x] 3.3 Create `formal/evaluation/tasks-concurrency/` (`[workspace]` empty, `.cargo/config.toml` -> `build/formal-evaluation/target-tasks-concurrency`, `Cargo.lock`) modelling `crates/gtk-lush/tasks/src/lib.rs` (`ACTIVE_THREADS`, `PENDING_COUNT`, `WAKE_ARMED`, `COMPLETIONS`, `PENDING_TASKS`, `YIELD_SOURCES`, `CompletionUnwindGuard`, `SlotGuard`) under `stateright` and `loom`.
- [x] 3.4 Run failing-first calibration (deliberate weak-ordering / lost-wakeup mutant + `SlotGuard` main-vs-worker drop test), then run `stateright` safety/liveness checks and `loom` C11 weak-memory interleaving checks via `scripts/formal-evaluation.sh b2-tasks`, recording wall time, peak RSS, states/interleavings, and bound ceilings.

## 4. Track B3 — ASan/LSan on the C/FFI GTK boundary (3 h time-box)

- [x] 4.1 Implement `asan-probe` in `scripts/formal-evaluation.sh` resolving the nightly toolchain from `scripts/tooling-pins.toml` (`[rust].miri_toolchain` / `cranelift_toolchain`) rather than hardcoding `"nightly-2026-08-21"`, passing `RUSTFLAGS="-Z sanitizer=address"` with dedicated `build/formal-evaluation/target-asan`, explicitly forbidding `--address-space` / `scripts/test-address-space-runner.sh` (using `scripts/heavy.sh --mem 16G` cgroup cap only because ASan reserves ~20 TiB virtual shadow memory), and scoping `ASAN_OPTIONS` / `LSAN_OPTIONS=suppressions=formal/evaluation/asan/lsan.supp` cleanly across GTK/Mutter subprocesses.
- [x] 4.2 Run failing-first calibration: verify ASan catches a deliberate 1-byte C/FFI heap OOB/UAF in an isolated evaluation probe (`heap-buffer-overflow` / `heap-use-after-free`).
- [x] 4.3 Run targeted C/FFI boundary tests (`responsiveness_probe` watchdog, `surrounding_text` widget test under headless session, `gtk-axioms` sample probe), measure wall-time/RSS overhead vs unsanitized runs, and document GLib/GTK LSan noise and minimal `lsan.supp` entries.

## 5. Decision record, documentation updates, and verification

- [x] 5.1 Author `docs/next/formal-verification-complementary-lanes.md` (matching the structure of `docs/next/formal-verification-quint-vs-tlaplus.md` and `docs/next/formal-verification-verus.md`): tool versions/checksums/machine, per-track empirical tables, failing-first/calibration logs, ESBMC abort diagnostics (if triggered), gate audit table, reproduction commands, and explicit recommendation per track (Adopt-in-follow-up vs Reject/Defer).
- [x] 5.2 Update `docs/next/formal-verification.md` (§2 tool facts & Phase B summary/links), `docs/next/formal-verification-next.md` (tool criteria & evaluation table), and `.agents/rules/build.md` (`invowk cmd formal eval` alongside the `kani formal-eval` alias target summary if needed), checking all `documentation.md` triggers and `scripts/check-terminology.py` rules.
- [x] 5.3 Verify `git diff` touches zero production behaviour, zero Kani harnesses, and zero CI workflows; confirm `invowk cmd check`, `invowk cmd check policy`, `invowk cmd test`, `cargo deny check`, and `cargo hakari verify` pass; run `openspec validate evaluate-complementary-verification-lanes --strict`.
- [x] 5.4 Commit in logical signed units (`git commit -S`) and verify clean git status and pre-push checks before completing.
