## Why

Kani (`0.68.0` / CBMC `6.11.0`) stays LushText's single maintained formal verification tool (`docs/next/formal-verification.md` §2), because it checks shipped Rust code and production-driven pure cores with zero specification drift. However, post-Phase-6 measurements and prior CBMC ceiling retirements show three distinct verification boundaries where complementary tools may offer empirical evidence that Kani does not cover:

1. **CBMC propositional/unrolling ceilings and runner time:**
   - **Post-Phase-6 Kani lane** (`scripts/kani-shards.py list`, `docs/next/formal-verification.md` Phase 6): **36 shards / 486.6 runner-min** total across CI dispatches (`runs 45870574779, 45876967219`), dominated in the journal shards by `core-journal-and-write` (**21.9m** / `4.6 GiB`, 15 harnesses), `core-journal-liveness` (**15.8m** / `7.4 GiB`, 1 harness), `core-journal-liveness-bound` (**13.0m** / `6.8 GiB`, 1 harness), `core-multi-window` (**12.8m** / `3.9 GiB`, 1 harness), and `core-second-writer` (`7.6m` / `4.2 GiB`, 7 harnesses).
   - **Replace All stream engine (`crates/lushtext-services/src/search/content_search/replace/stream.rs`, `stream-replace-all`):** retired from Kani after probes stopped past **8.47 GiB** (`3.4 min` on 2 symbolic bytes while still growing; 4-byte forms exceeded the `12 GiB` margin); only UTF-8 carry seams (`core-replace-stream`, `4.8m` / `3.5 GiB`) and per-file protocol (`core-replace-protocol`, `2.8m` / `1.7 GiB`) stay in Kani.
   - **Minimap binning (`crates/lushtext-ui/src/ui/editor_page/minimap/policy.rs`, `core-minimap-binning`, `12.0m` / `12.0 GiB` derived):** proved for 1–3 rows only; at **4 rows**, the walker and run builder exhausted the **14 GiB** (`>14 GiB`) address-space cap in CBMC's propositional reduction.
   - **Settings write batch (`crates/lushtext-model/src/persistence/settings_write_batch.rs`):** whole-batch forms exhausted CBMC's `12 GiB` cap at 2 keys / 2 steps (driving the workstation to `59.6 GB`), forcing reduction to the per-key machine (`core-second-writer`, `STEPS = 6`).
2. **Unchecked concurrent atomics and weak-memory interleavings:**
   - `crates/gtk-lush/tasks/src/lib.rs` (`ACTIVE_THREADS`, `PENDING_COUNT`, `WAKE_ARMED`, `COMPLETIONS`, `PENDING_TASKS`, `YIELD_SOURCES`, `SlotGuard`, `WorkCleanup`, `CompletionUnwindGuard`) coordinates bounded worker threads and GLib main-loop wakeups using `AcqRel`/`Acquire`/`Relaxed`/`SeqCst` atomic orderings and mutexes. Because Kani runs no real threads and models sequential state only, this concurrency protocol currently has **0 formal, model-checking, or weak-memory checks**.
3. **Unchecked C/FFI `unsafe` GTK/GLib boundary:**
   - `crates/lushtext-ui/src/` contains C/FFI `unsafe` boundaries (`ui/responsiveness_probe.rs` `GSource` `dispatch`/`finalize`/`LatenessWatchdog::attach`, `ui/editor_page/surrounding_text.rs` `block_view_handler` `g_signal_lookup`/`g_signal_handlers_block_matched`, plus `set_data`/`steal_data` hooks in `ui/search_panel/list_factory.rs` and `ui/sidebar/workspace_section/{watch.rs,row_accessibility.rs,reorder_execution.rs}` and `lib.rs` `set_var`). Neither Kani (which skips GTK/C FFI) nor Miri (which cannot execute C FFI) checks these boundaries: they currently have **0 sanitizer (`ASan`/`LSan`) checks**.

Under `openspec/specs/formal-verification-kani/spec.md` ("External modelling tools are adopted only on recorded empirical evidence"), no external checker or sanitizer may be adopted on opinion alone. This change runs three time-boxed, strictly disposable Phase B evaluation tracks to measure ESBMC, `stateright`/`loom`, and ASan/LSan empirically on LushText's own targets before any adoption decision is made.

## What Changes

Add three disposable Phase B evaluation tracks strictly under `formal/evaluation/` and `scripts/formal-evaluation.sh`, keeping zero production dependencies and zero CI gates:

- **Track B1 — ESBMC over Kani GOTO binaries (`scripts/formal-evaluation.sh`):**
  - Add `esbmc-install`, `esbmc-versions`, and `esbmc-check` targets that download an official SHA-256-verified ESBMC Linux release into `build/formal-evaluation/tools/esbmc` (gitignored).
  - Generate GOTO binaries from Kani `0.68.0` via `--only-codegen` and run `esbmc --binary` on calibration targets (`widgets-geometry`, `core-replace-protocol`) and CBMC-ceiling probes (`core-minimap-binning` 4-row probe, `replace/stream`, `--k-induction` on `settings_write_batch`).
  - **Fail-closed abort rule:** if ESBMC does not accept Kani `0.68.0` GOTO binaries out of the box without patching or building ESBMC from source, abort B1 immediately, record exact versions, CLI commands, and verbatim diagnostics, and recommend Reject/Defer.
- **Track B2 — `stateright` over shared `journal_model.rs` + `gtk-lush-tasks` concurrency under `stateright` and `loom`:**
  - `formal/evaluation/stateright-shared/` (standalone Cargo package with an empty `[workspace]` table and listed in root `Cargo.toml` `exclude`): drives the real `lushtext-services` `journal_core` and `journal_model` (`Choices` trait) directly rather than maintaining a 752-line `env.rs` port, reproducing single-window S1–S4, K8 two-process violation, two-window `TwoWindowScope` invariants, and bounded L1, and measuring wall time, peak RSS, and distinct states against post-Phase-6 Kani (`core-journal-and-write` `21.9m`, `core-journal-liveness` `15.8m`, `core-multi-window` `12.8m`).
  - `formal/evaluation/tasks-concurrency/` (standalone Cargo package with an empty `[workspace]` table and listed in root `Cargo.toml` `exclude`): faithfully models `crates/gtk-lush/tasks/src/lib.rs`'s `ACTIVE_THREADS`, `PENDING_COUNT`, `WAKE_ARMED`, `COMPLETIONS`, `PENDING_TASKS`, `YIELD_SOURCES`, `CompletionUnwindGuard`, and `SlotGuard` protocol under `stateright` (safety + liveness under fairness) and `loom` (C11 weak-memory interleavings of `AcqRel`/`Acquire`/`Relaxed`/`SeqCst` plus `SlotGuard` drop on main thread vs worker thread).
- **Track B3 — ASan/LSan on the C/FFI GTK boundary (`scripts/formal-evaluation.sh` + `formal/evaluation/asan/lsan.supp`):**
  - Add `asan-probe` resolving the pinned nightly toolchain from `scripts/tooling-pins.toml` (`[rust].miri_toolchain` / `cranelift_toolchain`, currently `nightly-2026-08-21`) with `-Z sanitizer=address` and `formal/evaluation/asan/lsan.supp`, running under `scripts/heavy.sh --mem 16G` (never `--address-space` / `RLIMIT_AS`).
  - Verify failing-first calibration: confirm ASan catches a deliberate 1-byte C/FFI heap out-of-bounds/use-after-free in an isolated evaluation probe.
  - Run targeted C/FFI boundary tests (`responsiveness_probe` watchdog, `surrounding_text` widget test, `gtk-axioms` sample probe) and measure runtime/RSS overhead and GLib/GTK LSan noise.
- **Decision record and programme updates:**
  - Record all calibration checks, failing-first checks, measured metrics, abort diagnostics, gate audit, and per-track recommendations in `docs/next/formal-verification-complementary-lanes.md`, and link the results in `docs/next/formal-verification.md` and `docs/next/formal-verification-next.md`.

## Non-goals

- Adopting ESBMC, `stateright`, `loom`, or ASan/LSan into CI workflows, production crates, `Cargo.lock`, `deny.toml`, `workspace-hack` (hakari), or `invowk cmd check` / `invowk cmd test` / `invowk cmd kani`. Any adoption requires a separate follow-up OpenSpec change.
- Replacing Kani: Kani remains the project's single maintained formal verification tool.
- Patching ESBMC or compiling ESBMC from source if its official binary does not accept Kani `0.68.0` GOTO binaries.
- Modifying production runtime behaviour, Kani harnesses, Kani shard budgets, or GTK axioms.

## User-visible impact

None. All new code and configuration live strictly under `formal/evaluation/`, `scripts/formal-evaluation.sh`, root `Cargo.toml` `exclude`, and `docs/next/`. Shipping binaries, Flatpak/Snap builds, and CI gates are unchanged.

## Capabilities

### New Capabilities
<!-- none: an evaluation, not a maintained capability -->

### Modified Capabilities
- `formal-verification-kani`: Record that Phase B disposable evaluation tracks (ESBMC, `stateright` over shared `journal_model`, `stateright`/`loom` over `gtk-lush-tasks`, and ASan/LSan C/FFI probes) live under `formal/evaluation/` and `scripts/formal-evaluation.sh` outside every gate, record calibration/failing-first checks and empirical cost figures, and adopt nothing without a separate follow-up change.

## Impact

- **Disposable artifacts:** `formal/evaluation/stateright-shared/`, `formal/evaluation/tasks-concurrency/`, `formal/evaluation/asan/lsan.supp`, root `Cargo.toml` `exclude` entries, and new targets (`esbmc-install`, `esbmc-versions`, `esbmc-check`, `b2-*`, `asan-probe`) in `scripts/formal-evaluation.sh` (invoked via `invowk cmd formal eval`, alongside the `kani formal-eval` alias). Tool downloads and build artifacts live under gitignored `build/formal-evaluation/`.
- **Docs:** `docs/next/formal-verification-complementary-lanes.md` (new decision record), `docs/next/formal-verification.md`, `docs/next/formal-verification-next.md`, and `.agents/rules/build.md` (`invowk cmd formal eval` alongside the `kani formal-eval` alias target list if updated).
- **Unchanged:** All production crates (`crates/lushtext-model`, `crates/lushtext-services`, `crates/lushtext-ui`, `crates/lushtext`, `crates/gtk-lush/*`, `crates/gtk-axioms`), `Cargo.lock`, `workspace-hack`, Kani harnesses, CI workflows, and `invowk cmd check` / `invowk cmd test` / `invowk cmd kani`.
