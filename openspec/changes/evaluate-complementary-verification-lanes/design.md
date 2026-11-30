## Context

`docs/next/formal-verification.md` §2 establishes Kani (`0.68.0` / CBMC `6.11.0`) as LushText's single maintained formal verification tool. Prior evaluations in `formal/evaluation/` (`evaluate-quint-and-tlaplus-empirically`, `evaluate-verus-for-unbounded-proofs`) followed `openspec/specs/formal-verification-kani/spec.md` ("External modelling tools are adopted only on recorded empirical evidence"): disposable artifacts stayed isolated under `formal/evaluation/` and `scripts/formal-evaluation.sh`, tools installed into gitignored `build/formal-evaluation/`, and no CI gate or production dependency changed.

### Measured baseline (post-Phase-6, `scripts/kani-shards.py` & `docs/next/formal-verification.md`)

- **Whole Kani lane:** **36 shards / 486.6 runner-min** total (`scripts/kani-shards.py list`, CI dispatches `45870574779`, `45876967219` and prior shard records).
- **Journal shards:** `core-journal-and-write` (`21.9m` / `4.6 GiB`, 15 harnesses), `core-journal-liveness` (`15.8m` / `7.4 GiB`, 1 harness), `core-journal-liveness-bound` (`13.0m` / `6.8 GiB`, 1 harness), `core-multi-window` (`12.8m` / `3.9 GiB`, 1 harness), `core-second-writer` (`7.6m` / `4.2 GiB`, 7 harnesses).
- **CBMC ceilings and retirements:**
  - `crates/lushtext-services/src/search/content_search/replace/stream.rs` (`stream-replace-all`): whole-engine line logic retired from Kani after probes stopped past **8.47 GiB** (`3.4 min` on 2 symbolic bytes while still growing; 4-byte forms exceeded the `12 GiB` margin).
  - `crates/lushtext-ui/src/ui/editor_page/minimap/policy.rs` (`core-minimap-binning`, `12.0m` / `12.0 GiB` derived): proved for 1–3 rows only; at **4 rows**, the walker and run builder exhausted the **14 GiB** (`>14 GiB`) address-space cap in CBMC's propositional reduction.
  - `crates/lushtext-model/src/persistence/settings_write_batch.rs`: whole-batch forms exhausted CBMC's `12 GiB` cap at 2 keys / 2 steps (`59.6 GB` workstation peak), leaving the per-key state machine (`STEPS = 6`) in `core-second-writer`.
- **Unchecked concurrent and C/FFI targets:**
  - `crates/gtk-lush/tasks/src/lib.rs` (`ACTIVE_THREADS`, `NEXT_TASK_ID`, `PENDING_COUNT`, `WAKE_ARMED`, `COMPLETIONS`, `PENDING_TASKS`, `YIELD_SOURCES`, `SlotGuard`, `WorkCleanup`, `CompletionUnwindGuard`): **0 formal/model-checking/`loom` checks** (Kani is single-threaded and checks no C11 weak-memory orderings).
  - `crates/lushtext-ui/src/` C/FFI `unsafe` sites (`ui/responsiveness_probe.rs` `GSource` `dispatch`/`finalize`/`LatenessWatchdog::attach`, `ui/editor_page/surrounding_text.rs` `block_view_handler` `g_signal_lookup`/`g_signal_handlers_block_matched`, widget `set_data`/`steal_data` hooks in `ui/search_panel/list_factory.rs` and `ui/sidebar/workspace_section/{watch.rs,row_accessibility.rs,reorder_execution.rs}`, and `lib.rs` `set_var`): **0 `ASan`/`LSan` checks**.

**Timing:** `Timing: none (no timed path touched)`. All wall times measured by `scripts/formal-evaluation.sh measure` (with `/proc/loadavg` at start and end) are tool cost figures under `scripts/heavy.sh --mem 16G`, never responsiveness timing verdicts (`verification-runs.md`).

## Goals / Non-Goals

**Goals:**
- Measure ESBMC (`--binary` over Kani `0.68.0` GOTO binaries), `stateright` (directly over `journal_model.rs` and `gtk-lush-tasks`), `loom` (over `gtk-lush-tasks` C11 atomics), and ASan/LSan (over `lushtext-ui` C/FFI boundaries) on real LushText targets.
- Enforce explicit time-boxes, calibration/failing-first checks, and fail-closed abort rules so unviable tools stop cleanly with exact diagnostics instead of scope creep.
- Produce a decision record (`docs/next/formal-verification-complementary-lanes.md`) meeting `openspec/specs/formal-verification-kani/spec.md`.

**Non-Goals:**
- Adopting any evaluated tool into CI, `Cargo.lock` of maintained crates, `invowk cmd check`, `invowk cmd test`, or `invowk cmd kani`.
- Patching ESBMC or maintaining a custom ESBMC fork.
- Changing production code, Kani harnesses, or GTK axioms.

## Decisions

### D1. Disposable package layout, script integration, and gate isolation

All Phase B artifacts sit outside the Cargo workspace and CI gates:
- `formal/evaluation/stateright-shared/` and `formal/evaluation/tasks-concurrency/`: each is a standalone Cargo package with an empty `[workspace]` table, `publish = false`, its own `Cargo.lock`, and `.cargo/config.toml` setting `target-dir` under `build/formal-evaluation/`. Both paths are added to the root `Cargo.toml` `exclude` array (`check-gtk-lush-policy.py` reads the root `Cargo.toml` and permits `exclude` entries for non-family packages).
- `formal/evaluation/asan/lsan.supp`: GLib/GTK leak suppression file for Track B3.
- `scripts/formal-evaluation.sh`: adds `esbmc-install`, `esbmc-versions`, `esbmc-check`, `b2-shared`, `b2-tasks`, `asan-probe`, and `b2-all` / `phase-b-all` helpers (invoked via `invowk cmd formal eval`, alongside the `kani formal-eval` alias), reusing `fetch`, `verify_sha`, `measure`, and `scripts/heavy.sh --mem 16G --` per check (never wrapping a multi-check target in a single `heavy.sh` lock, and using no `pgrep -f`/`pkill -f` so `check-agent-helpers` passes).

**Alternative rejected:** Adding `loom` or `stateright` as `dev-dependencies` in `crates/gtk-lush/tasks/Cargo.toml` or `crates/lushtext-services/Cargo.toml`. Rejected because that pollutes `Cargo.lock`, `workspace-hack` (hakari), `cargo deny`, Flatpak `cargo-sources.json`, and `crates/gtk-lush/GOVERNANCE.md` rails before empirical evidence justifies adoption.

### D2. Track B1 (ESBMC over Kani GOTO binaries) — time-box and fail-closed abort rule

- **Time-box:** 4 hours (install + GOTO compatibility check + probes).
- **Installation:** `esbmc-install` fetches an official Linux x86_64 ESBMC release tarball/zip into `build/formal-evaluation/tools/esbmc` and verifies its SHA-256 checksum fail-closed via `verify_sha`. `esbmc-versions` prints ESBMC version, Kani version (`0.68.0`), and CBMC version (`6.11.0`).
- **Targets:**
  1. Calibration: Kani `--only-codegen` GOTO binaries from `widgets-geometry` (`gtk-lush-widgets`) and `core-replace-protocol` (`lushtext-services`) to verify ESBMC reproduces known pass and `should_panic`/mutant verdicts.
  2. CBMC-ceiling probes: `core-minimap-binning` 4-row probe, `replace/stream`, and `--k-induction` on `settings_write_batch` (`KeyWriteState` / batch).
- **Fail-closed abort rule:** Kani `0.68.0` emits CBMC `6.11.0` GOTO binaries with Kani-specific intrinsic symbols (`__kani_*`, CProver memory-model primitives). If ESBMC rejects Kani `0.68.0` GOTO binaries out of the box (version/symbol-table mismatch, unsupported Kani intrinsics, or unmodelled Rust stdlib calls) or cannot verify the calibration targets without patching ESBMC or building ESBMC from source, **abort B1 immediately**, record exact tool versions, commands, and verbatim error diagnostics in `docs/next/formal-verification-complementary-lanes.md`, and recommend **Reject/Defer**.

**Alternatives rejected:**
- Patching ESBMC or maintaining a source-built ESBMC fork to translate Kani intrinsics. Rejected because maintaining a custom verifier violates the disposable, zero-fork evaluation boundary.
- Manually translating LushText modules into standalone ESBMC Rust/C harnesses without GOTO binaries. Rejected because hand-translated harnesses reintroduce specification drift and lose Kani's shipped-code parity.

### D3. Track B2 (`stateright` over shared `journal_model.rs` + `gtk-lush-tasks` under `stateright` & `loom`)

- **Time-box:** 6 hours (3 h for `stateright-shared`, 3 h for `tasks-concurrency`).
- **`stateright-shared` visibility bridge (`journal_model.rs`):**
  In `crates/lushtext-services/src/persistence/draft_service.rs`, `journal_model` is currently declared `#[cfg(any(kani, test, feature = "test-utils"))] pub(crate) mod journal_model;` with `pub(crate)` driver/state items (`Choices`, `Scope`, `Fault`, `Action`, `DiskEntry`, `Editor`, `LaneUse`, `LaneHolder`, `Window`, `Process`, `Journal`, `SingleWindowScope`, `previous_session`, `step`, `exec_cleanup_one`, etc.). Because `journal_model.rs` uses `super::journal_core::*`, `stateright-shared` cannot include it via `#[path = ...]` alone.
  - **Chosen mechanism (zero `crates/` diff on branch):** Keep a disposable patch `formal/evaluation/stateright-shared/journal_model_pub.patch` (analogous to `formal/evaluation/verus/in-place-probe.patch`) and run `stateright-shared` strictly inside a detached scratch worktree (`build/formal-evaluation/scratch/b2-shared`, rebased after Change 1 `expand-kani-coverage-and-multi-window-admission` has unified `journal_core` claim/cleanup-ownership calls in `journal_model.rs`) during `scripts/formal-evaluation.sh b2-shared`, removing the scratch worktree cleanly afterward. So `stateright::Model` compiles and explores cleanly with zero edits to `crates/`, `journal_model_pub.patch` MUST provide all four pieces:
    1. **Public visibility (`#[cfg(feature = "test-utils")]`):** Promote `journal_model` (`draft_service.rs`) and all nested structs, enums, fields, and driver items (`Process`, `Window`, `Editor`, `DiskEntry`, `LaneUse`, `LaneHolder`, `Journal`, plus `Choices`, `Scope`, `Action`, `Fault`, `SingleWindowScope`, `previous_session`, `step`, `exec_cleanup_one`, and constants/types they expose) to `pub`.
    2. **Trait derives for state hashing/equality:** Derive `#[derive(Clone, Debug, Hash, PartialEq, Eq)]` on `Journal` and all nested state types (`Process`, `Window`, `Editor`, `DiskEntry`, `LaneUse`, `LaneHolder`, plus `Hash` on `Fault`, `Action`, and `DeletionStep` in `journal_core.rs` — or wrap `DeletionStep` in a newtype wrapper implementing `Hash` inside `stateright-shared`).
    3. **Panic-safe step execution (S2 capture):** Wrap `journal.step(...)` in `std::panic::catch_unwind(std::panic::AssertUnwindSafe(...))` (or capture S2's `assert!` in `exec_cleanup_one` cleanly into a ghost flag checked by `Property::always`) so a violated assertion is reported as a `stateright` property counterexample instead of crashing a worker thread.
    4. **Local scopes in `stateright-shared`:** Define `K3Scope` and `TwoWindowScope` locally inside `stateright-shared` (implementing `journal_model::Scope`), since in production those scopes live in `crates/lushtext-services/src/persistence/draft_service/kani_proofs.rs`, not in `journal_model.rs`.
  - **Alternative rejected:** Copying `journal_model.rs` into `formal/evaluation/stateright-shared/`, which recreates the 752-line `env.rs` drift gap that Phase 6 eliminated. (If a future follow-up change adopts `stateright`, that change will make `journal_model` and its state types `pub` under `#[cfg(feature = "test-utils")]` directly in `draft_service.rs` / `journal_model.rs`.)
  - **Calibration & metrics:** Reproduce single-window S1–S4 (`SingleWindowScope`), K8 two-process violation (`K3Scope`), two-window `TwoWindowScope` invariants, and bounded L1, recording wall time, peak RSS, and distinct states against post-Phase-6 Kani (`core-journal-and-write` `21.9m`, `core-journal-liveness` `15.8m`, `core-multi-window` `12.8m`). Cap runs at 30 minutes / `FORMAL_EVAL_MEM_MB=14336`.
- **`tasks-concurrency` (`gtk-lush-tasks` under `stateright` and `loom`):**
  - Faithfully models `crates/gtk-lush/tasks/src/lib.rs` (`ACTIVE_THREADS`, `PENDING_COUNT`, `WAKE_ARMED`, `COMPLETIONS`, `PENDING_TASKS`, `YIELD_SOURCES`, `COMPLETIONS_BEFORE_YIELD`, `SlotGuard`, `WorkCleanup`, `CompletionUnwindGuard`, `deliver`, `deliver_one_completion`, `yield_to_lower_priorities`, `resume_after_yield`, `enqueue_pending_task`, `drain_pending_tasks_source`, `try_acquire_slot_with`, `release_slot_count`, `arm_pending_wake`) without `glib` runtime dependencies (modelling the GLib main-loop priority scheduler and idle/timeout dispatch explicitly).
  - **Failing-first calibration:** Inject (1) a deliberate weak-ordering / lost-wakeup mutant (e.g. `Ordering::Relaxed` on `WAKE_ARMED` or dropping the re-arm check in `drain_pending_tasks_source`), and (2) a `SlotGuard` cross-thread drop check confirming that dropping `SlotGuard` on a worker thread (if `WorkCleanup` were bypassed or spawn failed) vs returning it via `CompletedTask` to the main thread preserves slot accounting while isolating non-`Send` slab entries to the main thread (`COMPLETION_SLAB`).
  - **Abort/bound rule:** Bound `loom` concurrency to `limit = 2`, 2–3 spawned tasks across 2 threads if exhaustive C11 state explosion exceeds 5 minutes or `16 GiB`, recording the exact bound where `loom` remains tractable.

### D4. Track B3 (ASan/LSan on C/FFI GTK boundary)

- **Time-box:** 3 hours.
- **Toolchain & memory cap:** Resolve the nightly toolchain dynamically from `scripts/tooling-pins.toml` (`[rust].miri_toolchain` / `[rust].cranelift_toolchain`) rather than hardcoding `"nightly-2026-08-21"`, passing `RUSTFLAGS="-Z sanitizer=address"` into a dedicated `CARGO_TARGET_DIR="build/formal-evaluation/target-asan"`. **Explicitly forbid `--address-space` / `scripts/test-address-space-runner.sh` (`RLIMIT_AS`) during `asan-probe`:** ASan reserves ~20 TiB of virtual shadow memory on Linux x86_64 and aborts immediately under `RLIMIT_AS`; run solely under `scripts/heavy.sh --mem 16G` (cgroup `MemoryMax` on resident RSS).
- **Subprocess `ASAN_OPTIONS` / `LSAN_OPTIONS` handling:** Scope `LSAN_OPTIONS="suppressions=<repo>/formal/evaluation/asan/lsan.supp"` and `ASAN_OPTIONS` to the sanitized test driver rather than exporting strict leak/abort flags globally across GTK/Mutter compositor or D-Bus/portal helper subprocesses, and record if `ASAN_OPTIONS=detect_leaks=0` is required when external GTK/Mutter/Mesa subprocesses fail under inherited LSan options.
- **Targets:**
  1. `crates/lushtext-ui` `responsiveness_probe` watchdog unit tests (`LatenessWatchdog` raw `GSource` `dispatch`/`finalize` FFI).
  2. `crates/lushtext` widget test `test_surrounding_text_is_a_bounded_window_around_the_cursor` (`ui/editor_page/surrounding_text.rs` `g_signal_lookup` / `g_signal_handlers_block_matched` FFI) under the headless session helper.
  3. `crates/gtk-axioms` sample probe (`gtk-lush-axioms` example `--axiom a37 --check`).
- **Failing-first calibration:** Run a small isolated evaluation probe (or scratch test) with a deliberate 1-byte C/FFI heap out-of-bounds write or use-after-free and verify ASan fails with `heap-buffer-overflow` / `heap-use-after-free` before counting clean runs.
- **Metrics & noise measurement:** Compare wall time and peak RSS against unsanitized baseline runs, and record GLib/GTK/Mesa leak-sanitizer noise and the minimal `formal/evaluation/asan/lsan.supp` suppression list needed (or `detect_leaks=0` fallback if GTK/Mesa C libraries emit un-suppressible driver leaks, recorded honestly).
- **Abort rule:** If the pinned nightly toolchain lacks the ASan runtime component for this host or GTK/driver internals crash inside ASan before reaching the target tests, record exact diagnostics and recommend Reject/Defer.

**Alternatives rejected:**
- Running Valgrind Memcheck on GTK tests instead of compiler ASan/LSan. Rejected because Valgrind slows headless GTK/GLib startup substantially and emits extensive un-suppressed Mesa/fontconfig/GObject noise without Rust/C ABI instrumentation.
- Wrapping `asan-probe` in `--address-space` / `scripts/test-address-space-runner.sh` or adding a CI ASan gate immediately. Rejected because `RLIMIT_AS` kills ASan's ~20 TiB shadow-memory reservation before `main()`, and CI adoption is deferred until overhead and LSan noise are measured.

### D5. Gate Audit (pre-implementation design check)

| Gate | Sees `formal/evaluation/{stateright-shared,tasks-concurrency,asan}/`? | Sees `docs/next/formal-verification-complementary-lanes.md`? | Sees `scripts/formal-evaluation.sh`? |
|---|---|---|---|
| `invowk cmd check` (`fmt`, `clippy`, `cargo deny`, `cargo hakari`) | No: standalone packages with `[workspace]` in root `Cargo.toml` `exclude`; `formal/evaluation/asan/` is non-Rust | No | No |
| `scripts/check-filesystem-boundary.sh` | No (`crates/` roots only) | No | No |
| `check-hexagonal-boundaries`, `check-domain-value-types`, `check-error-contracts`, `check-idiomatic-state`, `check-arc-safety`, `check-threshold-kinds`, `check-explicit-simd`, `check-workflow-boundaries` | No (`crates/**/src` only) | No | No |
| `check-kani-shards`, `check-widget-shards`, `check-gtk-axioms`, `check-visual-proof-policy`, `check-accessibility-policy` | No (`crates/**` / `ui/` only) | No | No |
| `check-gtk-lush-policy` | Reads root `Cargo.toml`; accepts new `exclude` entries outside `crates/gtk-lush/` | No | No |
| `check-policy.sh invowkfile` (`invowk cmd check invowkfile`) | No | No | **Yes** (driver `shellcheck` gate): runs `shellcheck` on listed driver scripts including `scripts/formal-evaluation.sh` (not `check-agent-helpers`) |
| `check-agent-helpers` | No | No | **Yes**: scans `scripts/` for `pgrep -f`/`pkill -f` via `wait-for.sh --self-test` (neither used) |
| `check-terminology` | No | **Yes** (`docs` is scanned; follow folder-set terminology) | No |
| `check-agent-docs` | No | No | No |
| `sonar-project.properties` | No (`formal` is outside `sonar.sources`) | No | **Yes** (`scripts` is in `sonar.sources`, covered by existing `scripts/**` exclusions) |
| `invowk cmd mutants` (`.cargo/mutants.toml`) | No (`crates/` globs only) | No | No |

### D6. Budget exceptions & GTK axioms

- **Budget exceptions:** None. Every evaluation target runs locally under `scripts/heavy.sh --mem 16G` (`FORMAL_EVAL_MEM_MB=14336`).
- **GTK axioms:** None added or modified. Track B3 exercises existing `gtk-axioms` sample binaries only as ASan/LSan test drivers.
