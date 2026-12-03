# Formal Verification — Complementary Verification Lanes (Phase B), Measured

Status: **decision record** of Phase B of the OpenSpec change
`evaluate-complementary-verification-lanes`, written on 2026-12-01. It
measures three complementary verification lanes outside CBMC — **Track B1**
(ESBMC `v8.8` over Kani `0.68.0` GOTO binaries), **Track B2** (`stateright`
driving the real `journal_model.rs` via scratch-worktree patch and modelling
`crates/gtk-lush/tasks/src/lib.rs` under `stateright` + `loom`), and
**Track B3** (ASan/LSan on targeted GTK/GLib C/FFI boundaries) — against the
repository's Kani lane ([`formal-verification.md`](./formal-verification.md)).

The evaluation packages and helper data originally lived in `formal/evaluation/`
(`esbmc/`, `stateright-shared/`, `tasks-concurrency/`, `asan/`). Track B1 and
Track B3 remain **disposable evaluation artifacts, not maintained CI gates**;
Track B2 was subsequently **promoted** by OpenSpec change
`adopt-stateright-and-tasks-concurrency-lanes` (2026-12-02) into the standalone
excluded workspace `formal/models/` (`stateright-journal` and
`tasks-concurrency`), retiring `formal/evaluation/{stateright-shared,tasks-concurrency}`.

**Results in one paragraph.**

- **Track B1 (ESBMC `v8.8` over Kani `0.68.0` GOTO binaries): fail-closed
  calibration aborted; Reject/Defer.** Without `--function <mangled>` ESBMC
  silently checks `__ESBMC_main` with 0 VCCs, and without `--ignore-property-class
  reachability_check --ignore-property-class cover` it falsely fails Kani
  reachability checks. With both flags enabled under a 180 s per-harness cap
  and Bitwuzla `0.9.0`, ESBMC matched 7 of 8 `widgets-geometry` harnesses and
  2 of 3 `core-replace-protocol` harnesses, but **failed calibration** by timing
  out (`183.1 s`) on `slice_covers_the_visible_intersection_on_whole_pixels` and
  `an_apply_run_keeps_every_target_recoverable` (`183.0 s`, `7,176 MiB` — and
  `>30 min` / ~42% RAM unbounded where CBMC passes). On CBMC-ceiling targets,
  `minimap` 3-row and `replace/stream` `the_byte_scan` timed out at `183.1 s`
  and `utf8_seams` hit the `14,336 MiB` memory ceiling (`15,353 MiB` in
  `55.6 s`), while only `settings_write_batch` `--k-induction` proved (`7.0 s`,
  `329 MiB`).
- **Track B2 (`stateright-shared` + `tasks-concurrency`): passed all
  calibrations and checks; Adopt-in-follow-up.** Driving the real
  `journal_core.rs` + `journal_model.rs` inside an ephemeral detached scratch
  worktree eliminates the Phase A hand-copied `env.rs` drift risk: it
  reproduces the L1 `6`-step fail / `7`-step pass (`0.4 s` each vs Kani
  `15.8m` + `13.0m`), K8 `6`/`7`-step violations (`0.1 s`–`0.4 s` vs Kani
  `7.6m`), `TwoWindowScope` at 7 actions (`3.4 s`, `42 MiB`, `3,317,157`
  unique states vs Kani `12.8m`), and `SingleWindowScope` at 8 actions
  (`171.5 s`, `4,620 MiB`, `287,640,515` unique states vs Kani `21.9m`). On
  `crates/gtk-lush/tasks/src/lib.rs`, `stateright` (`0.31.0`) checks the full
  GLib priority scheduler + unwind/slab guards (`546`–`8,943` states in
  `0.1 s`–`0.2 s`, catching both injected mutants), and `loom` (`0.7.3`)
  runs 6 interleaving/calibration tests in `0.2 s` (`29 MiB`) while exposing a
  subtlety where `loom 0.7.3` needs explicit `fence(SeqCst)` to enforce C++20
  cross-atomic `SeqCst` ordering.
- **Track B3 (ASan/LSan on C/FFI boundaries): calibration + 3 targets passed
  cleanly; Adopt-in-follow-up (non-PR).** Under `nightly-2026-08-21`
  `-Z sanitizer=address` and `scripts/heavy.sh --mem 16G` (without
  `RLIMIT_AS`), calibration caught deliberate 1-byte `heap-buffer-overflow` and
  `heap-use-after-free` probes (`0.1 s`). Scoping `LSAN_OPTIONS` solely to the
  test binary inside `headless-session --inherit-runtime-dir` with minimal DSO
  suppressions (`leak:libfontconfig.so`, `leak:libglib-2.0.so`, silencing
  ~165 KiB of stripped Fedora C-library one-time allocations) allowed all three
  targets (`responsiveness_probe::watchdog::tests`,
  `test_surrounding_text_is_a_bounded_window_around_the_cursor`, and
  `gtk-axioms --axiom a37 --check`) to exit 0 within `0.1 s`–`4.3 s` and `13`–`318 MiB` RSS.

**Recommendations (§7).**

| Track | Recommendation | Summary rationale |
|---|---|---|
| Track B1 — ESBMC over Kani `0.68.0` GOTO | **Reject/Defer** | Fails calibration on passing Kani harnesses (`slice_covers`, `an_apply_run`) and hits 180 s / 14 GiB ceilings on `minimap` / `replace/stream` loop targets. |
| Track B2 — `stateright-shared` + `tasks-concurrency` | **Adopted** (`adopt-stateright-and-tasks-concurrency-lanes`, 2026-12-02) | Eliminates `env.rs` model drift on `journal_model.rs` (via non-shipping `formal-models` feature) and adds `<1 s` concurrent scheduler (`stateright`) + weak-memory (`loom`) coverage for `gtk-lush-tasks` in `formal/models/` (`invowk cmd formal stateright` / `loom`, `.github/workflows/formal-concurrency.yml`); Kani stays primary verifier. |
| Track B3 — ASan/LSan C/FFI probes | **Adopt-in-follow-up** (local / nightly) | Catches real C/FFI heap OOB/UAF in `responsiveness_probe`, `surrounding_text`, and `gtk-axioms` with ~1.0–1.08x wall and ~1.73x peak RSS on `gtk-axioms`; nightly dependency + `RLIMIT_AS` incompatibility + Fedora C-DSO suppressions make it unsuitable as a blocking PR gate. |

---

## 1. Tool versions, checksums, and machine

| Item | Value | Source |
|---|---|---|
| CPU / host | `Intel(R) Core(TM) Ultra 9 285K`, 24 cores (`0-23`), 93 GiB RAM, 127 GiB swap | `lscpu`, `free -h` |
| Workspace toolchain | `rustc 1.98.0 (88d9e12ae 2026-08-18)` | `rustc --version` |
| Pinned nightly toolchain | `rustc 1.100.0-nightly (8925ea358 2026-08-20)` (`nightly-2026-08-21`) | `scripts/tooling-pins.toml` (`[rust].miri_toolchain` / `cranelift_toolchain`) |
| Pinned Kani / CBMC | `Kani Rust Verifier 0.68.0` / `CBMC 6.11.0` | `scripts/tooling-pins.toml`, `cargo kani --version` |
| ESBMC (Track B1) | `ESBMC version 8.8.0 64-bit x86_64 linux` (Bitwuzla `0.9.0`) | `./scripts/formal-evaluation.sh esbmc-versions` |
| ESBMC archive | `https://github.com/esbmc/esbmc/releases/download/v8.8/esbmc-linux.zip`, SHA-256 `6ca6ea531ce680924145fd3058fc3a22a8485153dea0ccd7e4a213cf59da230a` | `scripts/formal-evaluation.sh` `verify_sha` |
| `stateright` (Track B2) | `stateright 0.31.0` | `formal/evaluation/{stateright-shared,tasks-concurrency}/Cargo.lock` |
| `loom` (Track B2) | `loom 0.7.3` | `formal/evaluation/tasks-concurrency/Cargo.lock` |
| GTK / Wayland stack (Track B3) | `gtk 4.24.1`, `adw 1.10.0`, `pango 1.58.2`, `gtksourceview 5.22.0`, `mutter 51.1` | `gtk-lush-axioms` `sample --axiom a37 --check` |

**Shared-machine caveat.** Every build and check ran in its own
`./scripts/heavy.sh --mem 16G --` admission call (`user-lushtext-heavy.slice`,
no swap, `FORMAL_EVAL_MEM_MB=14336` RSS watchdog so memory stops report as
`memory-ceiling`). Concurrent agent traffic meant 1-minute `/proc/loadavg`
ranged between `2.05` and `17.96` across the measured runs (`load at start` /
`load at end` are recorded per run below). Wall-clock numbers are therefore
comparative resource cost measurements under load, never responsiveness timing
verdicts.

---

## 2. Track B1 — ESBMC over Kani `0.68.0` GOTO binaries

### 2.1 Codegen mechanics and required CLI flags

Track B1 attempted to feed existing Kani `0.68.0` CBMC GOTO binaries into an
unmodified official ESBMC binary (`esbmc --binary`):

1. **Codegen invocation:** `scripts/formal-evaluation.sh esbmc-check` ran
   `LUSHTEXT_RUSTC_FRONTEND_THREADS=0 CARGO_BUILD_BUILD_DIR=build/formal-evaluation/esbmc-goto/build cargo kani --only-codegen --keep-temps --target-dir build/formal-evaluation/esbmc-goto`
   for `gtk-lush-widgets`, `lushtext-services`, `lushtext-model`, and
   `lushtext-ui`. Setting `CARGO_BUILD_BUILD_DIR` keeps emitted `.out` binaries
   inside `build/formal-evaluation/esbmc-goto/build`; setting
   `LUSHTEXT_RUSTC_FRONTEND_THREADS=0` avoids a `kani-compiler` ICE triggered
   under multi-threaded frontend codegen.
2. **Entry-point selection (`--function`):** Running `esbmc --binary <file.out>`
   without `--function` silently falls back to `__ESBMC_main` and reports
   `VERIFICATION SUCCESSFUL` with 0 VCCs checked. Each harness invocation
   therefore derives its mangled entry symbol `_<harness_suffix>` from the
   emitted `.out` filename and passes `--function "$func"`.
3. **Kani reachability/cover checks:** Kani `0.68.0` GOTO binaries include
   `reachability_check` and `cover` property classes that cause false assertion
   failures in ESBMC `8.8.0` even on passing harnesses unless
   `--ignore-property-class reachability_check --ignore-property-class cover` is
   supplied.
4. **Timeout guard:** After an initial unbounded calibration run on
   `an_apply_run_keeps_every_target_recoverable` ran for more than 30 minutes at
   ~42% host RAM before cancellation, every `esbmc` invocation was bounded by
   `FORMAL_EVAL_ESBMC_TIMEOUT=180` inside `./scripts/heavy.sh --mem 16G`.

### 2.2 Calibration and CBMC-ceiling results

Every check ran via `esbmc --binary --ignore-property-class reachability_check
--ignore-property-class cover --function <mangled_symbol> <goto.out>` (`16 GiB`
cgroup / `14,336 MiB` RSS cap, `180 s` timeout):

| Run | Scope / Shard | Expected | ESBMC 8.8 Outcome | Wall (s) | Peak RSS (MiB) | Load (start -> end) | Notes |
|---|---|---|---|---|---|---|---|
| `b1-widgets-no-input-panics` | `widgets-geometry` | pass | `pass` | 4.1 | 560 | 4.86 -> 4.55 | Calibration pass |
| `b1-widgets-whole-pixel-band` | `widgets-geometry` | pass | `pass` | 1.6 | 261 | 4.55 -> 4.35 | Calibration pass |
| `b1-widgets-resting-bin` | `widgets-geometry` | pass | `pass` | 0.3 | 52 | 4.35 -> 4.35 | Calibration pass |
| `b1-widgets-epsilon` | `widgets-geometry` | pass | `pass` | 0.3 | 52 | 4.35 -> 4.35 | Calibration pass |
| `b1-widgets-slice-lies` | `widgets-geometry` | pass | `pass` | 80.1 | 596 | 4.35 -> 6.78 | 25/25 props (`k=1` forward cond) vs CBMC `<1 s` |
| `b1-widgets-slice-covers` | `widgets-geometry` | pass | **`timeout`** | 183.1 | 621 | 6.78 -> 7.10 | **Calibration failure:** stalls in Bitwuzla `0.9.0` at `k=1` |
| `b1-widgets-slice-f64-fail` | `widgets-geometry` (`should_panic`) | violation | `violation` | 5.5 | 560 | 7.10 -> 9.26 | Reproduces non-finite/huge `f64` counterexample |
| `b1-widgets-request-f64-fail` | `widgets-geometry` (`should_panic`) | violation | `violation` | 0.3 | 52 | 9.26 -> 9.26 | Reproduces `should_panic` violation |
| `b1-replace-shrink` | `core-replace-protocol` | pass | `pass` | 0.3 | 52 | 9.26 -> 9.26 | Calibration pass |
| `b1-replace-undo` | `core-replace-protocol` | pass | `pass` | 1.6 | 127 | 9.26 -> 9.26 | Calibration pass |
| `b1-replace-apply` | `core-replace-protocol` | pass | **`timeout`** | 183.0 | 7,176 | 9.26 -> 7.02 | **Calibration failure:** CBMC passes; unbounded ESBMC >30m / ~42% RAM |
| `b1-minimap-3row-groups` | `core-minimap-binning` | pass | **`timeout`** | 183.1 | 4,842 | 7.02 -> 3.48 | CBMC-ceiling probe timed out |
| `b1-replace-stream-byte-scan` | `core-replace-stream` | pass | **`timeout`** | 183.1 | 5,265 | 3.48 -> 9.46 | CBMC-ceiling probe timed out |
| `b1-replace-stream-utf8-seams` | `core-replace-stream` | pass | **`memory-ceiling`** | 55.6 | 15,353 | 9.46 -> 7.32 | Killed at 14,336 MiB RSS watchdog (`k=2` Bitwuzla) vs CBMC `3.42 GiB` |
| `b1-settings-write-batch` | `core-second-writer` (`--k-induction`) | pass | `pass` | 7.0 | 329 | 7.05 -> 6.73 | Explicit `--k-induction` succeeds |

### 2.3 Verbatim ESBMC diagnostics

On `slice_covers_the_visible_intersection_on_whole_pixels` (`b1-widgets-slice-covers`),
ESBMC disabled its inductive step immediately because of pointer writes in the
lowered GOTO loop and stalled inside Bitwuzla at `k = 1`:

```text
Kani goto-binary: verifying by k-induction
Target: 64-bit little-endian x86_64-unknown-linux with esbmclibc
CBMC goto-binary detected: linking ESBMC additions automatically
...
Kani goto-binary: assuming malloc and realloc do not fail
GOTO program creation time: 1.252s
WARNING: k-induction cannot havoc what a loop writes through a pointer. Disabling inductive step
GOTO program processing time: 2.501s
Checking base case, k = 1
Starting Bounded Model Checking
Symex completed in: 0.020s (1416 assignments)
Slicing time: 0.001s (removed 991 assignments)
Generated 33 VCC(s), 12 remaining after simplification (425 assignments)
No solver specified; defaulting to bitwuzla
Encoding remaining VCC(s) using bit-vector/floating-point arithmetic
Encoding to solver time: 0.004s
Solving with solver Bitwuzla 0.9.0
```

On `an_apply_run_keeps_every_target_recoverable` (`b1-replace-apply`), ESBMC's
incremental `k`-induction base/forward/inductive loop grew past `7,176 MiB` and
exceeded the `180 s` cap without proving the bounded 4-step harness (and
exceeded `30 min` / ~42% host RAM when un-timed). On
`utf8_seams_do_not_depend_on_the_chunk_size` (`b1-replace-stream-utf8-seams`),
ESBMC generated `1,093 VCC(s)` (`580` remaining after simplification) at `k = 2`
and exhausted the `14,336 MiB` RSS ceiling (`15,353 MiB` peak) in `55.6 s`. On
failing calibration `slice_containment_fails_for_general_f64`
(`b1-widgets-slice-f64-fail`), Bitwuzla reproduced a concrete floating-point
counterexample (`top = 3.359349e+267`, `height = 1.145556e+252`) in `5.5 s`.

**Track B1 conclusion:** **Reject/Defer.** Even with `--function` and property
class ignores, ESBMC `8.8.0` cannot match CBMC `6.11.0` on Kani `0.68.0` GOTO
binaries without failing calibration (`slice_covers`, `an_apply_run`) or
blowing past 180 s / 14 GiB on loop-heavy harnesses.

---

## 3. Track B2 — `stateright` over shared `journal_model.rs` and `gtk-lush-tasks`

### 3.1 `formal/evaluation/stateright-shared` (no `env.rs` drift)

In Phase A (`formal/evaluation/stateright/`), `stateright` checked a hand-ported
copy of `journal_model.rs` (`env.rs`), creating maintenance drift risk whenever
the Kani model changed. In Phase B, `formal/evaluation/stateright-shared/` runs
against the **real** `crates/lushtext-services/src/persistence/draft_service/{draft_service.rs,journal_core.rs,journal_model.rs}`
by creating an ephemeral detached worktree (`build/formal-evaluation/scratch/b2-shared`)
at `HEAD`, applying `formal/evaluation/stateright-shared/journal_model_pub.patch`
exclusively inside that scratch worktree (cleaned via `trap ... EXIT INT TERM`),
and leaving `crates/` in the working checkout completely untouched.

What `journal_model_pub.patch` adds inside the scratch worktree:

1. `pub` visibility under `#[cfg(any(kani, test, feature = "test-utils"))]` on
   `journal_model` (`draft_service.rs`) and its state/actor structs (`Journal`,
   `Process`, `Window`, `Editor`, `DiskEntry`, `LaneUse`, `LaneHolder`,
   `Action`, `Fault`, `Choices`, `Scope`, `SingleWindowScope`,
   `previous_session`, `step`, `exec_cleanup_one`, `fault_admitted`).
2. `Hash` on `DeletionStep` (`journal_core.rs`) and `Clone`, `Debug`, `Hash`,
   `PartialEq`, `Eq` on `Journal` and nested model types.
3. Local definitions in `formal/evaluation/stateright-shared/src/lib.rs` of
   `K3Scope` and `TwoWindowScope` (which reside inside `kani_proofs.rs`, not
   `journal_model.rs`), plus `catch_unwind(AssertUnwindSafe(...))` with a
   scoped panic hook capturing S2's intentional `assert!` inside
   `exec_cleanup_one` (`!self.entry[id].present && self.body[id] == Some(inspected)`)
   and `WriteBody`'s `assert!` (`a body was written without an entry`) as
   clean `Property::always` violations rather than worker-thread aborts.

**Empirical results (`./scripts/formal-evaluation.sh b2-shared`):**

| Run | Scope / Strategy | Expected | Outcome | Wall (s) | Peak RSS (MiB) | Unique states | Load (start -> end) | Reference Kani cost |
|---|---|---|---|---|---|---|---|---|
| `b2-shared-l1-6` | `l1-prefix3`, 6 pass steps | violation | `violation` | 0.4 | 5 | — (`113,670` prefix states; `56,189` dirty; `13,720` viol.) | 6.83 -> 6.83 | Kani `core-journal-liveness` `k=6`: ~`13.0m` |
| `b2-shared-l1-7` | `l1-prefix3`, 7 pass steps | pass | `pass` | 0.4 | 4 | — (`113,670` prefix states; `56,189` dirty; `0` viol.) | 6.83 -> 6.83 | Kani `core-journal-liveness` `k=7`: `15.8m` |
| `b2-shared-k3-k8-6-dfs` | `K3Scope`, max 6 steps, 8T DFS | violation | `violation` | 0.1 | 4 | `185,542` (`1,160,723` visited) | 6.83 -> 6.83 | Kani K8 `6`-step: `7.6m` |
| `b2-shared-k3-k8-7-dfs` | `K3Scope`, max 7 steps, 8T DFS | violation | `violation` | 0.4 | 4 | `623,453` | 6.83 -> 6.83 | — |
| `b2-shared-single-window-8` | `SingleWindowScope`, 3 ids, 1 win, 1 proc, 8 steps, 8T DFS | pass | `pass` | 171.5 | 4,620 | `287,640,515` (`2,612,756,773` visited) | 6.83 -> 17.96 | Kani `core-journal-and-write`: `21.9m` |
| `b2-shared-two-window-7` | `TwoWindowScope`, 2 ids, 2 win, 1 proc, 7 steps, 8T DFS | pass | `pass` | 3.4 | 42 | `3,317,157` (`25,356,031` visited) | 17.96 -> 17.96 | Kani `core-multi-window`: `12.8m` |

Calibration excerpt from `b2-shared-k3-k8-6-dfs/output.txt` (reproducing K8
loss in `0.094 s`):

```text
harness=k3-k8 (K3Scope, 3 ids, 1 window, 2 processes) max_steps=6 threads=8 strategy=dfs depth_bound=false finish_when_k8=true
unique_states=185542
states_visited=1160723
S1: VIOLATED; counterexample:
  step 0: p=1 w=0 Inspect id=0 fault=None flag_bits=0b0
  step 1: p=1 w=0 Edit id=0 fault=None flag_bits=0b0
  step 2: p=1 w=0 Crash id=0 fault=None flag_bits=0b0
  step 3: p=0 w=0 Inspect id=2 fault=None flag_bits=0b0
  step 4: p=0 w=0 ExecCleanup id=2 fault=None flag_bits=0b0
  step 5: p=0 w=0 Edit id=0 fault=None flag_bits=0b0
...
NoBodyWithoutEntry: VIOLATED; counterexample:
  step 0: p=1 w=0 Discard id=1 fault=None flag_bits=0b0
  step 1: p=1 w=0 DeletionStep id=1 fault=None flag_bits=0b0
  step 2: p=1 w=0 DeletionStep id=1 fault=None flag_bits=0b0
  step 3: p=0 w=0 Edit id=1 fault=None flag_bits=0b0
  step 4: p=0 w=0 Register id=1 fault=None flag_bits=0b0
  step 5: p=0 w=0 WriteBody id=1 fault=None flag_bits=0b0
wall_seconds=0.094
verdict=VIOLATED
```

Note on DFS vs BFS: BFS explores far fewer unique states before hitting a
minimal-depth violation, whereas 8-thread DFS stops immediately on the first
counterexample path (`185,542` unique states in `0.094 s` vs `36,410,215`
observed in full BFS exploration). For exhaustive `pass` scopes
(`single-window-8`, `two-window-7`), DFS explores the entire reachable bounded
graph (`287.6M` and `3.32M` unique states) while keeping peak RSS bounded to
`4,620 MiB` (`42 MiB` for `two-window-7`).

### 3.2 `formal/evaluation/tasks-concurrency` (`stateright` + `loom`)

`formal/evaluation/tasks-concurrency/` models the bounded worker pool,
completion delivery lane, GLib main-loop priorities, and drop/unwind guards in
`crates/gtk-lush/tasks/src/lib.rs`:

- **Stateright model (`src/lib.rs`):** Models `ACTIVE_THREADS`, `PENDING_COUNT`,
  `WAKE_ARMED`, `PENDING_TASKS`, `COMPLETIONS` (bounded run budget
  `COMPLETIONS_BEFORE_YIELD`), `YIELD_SOURCES`, main-loop priorities (`124`
  completion delivery vs `125` line validation vs `DEFAULT_IDLE` lower-priority
  work), `WorkCleanup`, `CompletionUnwindGuard`, and `SlotGuard`. Checks seven
  properties (`SlotBound`, `SlotAccountingExact`, `MainThreadSlabOnly`,
  `NoLostWakeup`, `NoStrandedCompletions`, `EventuallyAllComplete` under
  weak fairness, and `LowerPriorityRuns`).
- **Loom weak-memory model (`tests/loom_protocol.rs`):** Exercises C11
  acquire/release/`SeqCst` atomic interleavings between worker
  `release_slot_and_wake_queue` and main-thread `drain_pending_tasks_source`,
  plus `SlotGuard` main-vs-worker drop and `CompletionUnwindGuard` re-arming.

**Empirical results (`./scripts/formal-evaluation.sh b2-tasks`):**

| Run | Tool / Variant | Expected | Outcome | Wall (s) | Peak RSS (MiB) | States / Tests | Load (start -> end) |
|---|---|---|---|---|---|---|---|
| `b2-tasks-loom` | `loom 0.7.3` (3 calibrations + 3 clean checks) | pass | `pass` | 0.2 | 29 | 6 tests (`0.13 s` cargo test) | 16.84 -> 16.84 |
| `b2-tasks-stateright-clean-3` | `stateright`, `limit=2 spawns=3 before_yield=2` | pass | `pass` | 0.1 | 0 | `546` unique | 16.84 -> 16.84 |
| `b2-tasks-stateright-clean-5` | `stateright`, `limit=2 spawns=5 before_yield=2` | pass | `pass` | 0.1 | 0 | `8,943` unique (`30,082` visited, depth `19`) | 16.84 -> 16.84 |
| `b2-tasks-stateright-chained` | `stateright`, `--chained` (completion spawns task) | pass | `pass` | 0.1 | 0 | `546` unique | 16.84 -> 16.84 |
| `b2-tasks-stateright-skip-unwind` | `stateright`, `--mutant skip-unwind-guard` | violation | `violation` | 0.2 | 0 | `696` unique (13-step trace) | 16.84 -> 16.84 |
| `b2-tasks-stateright-worker-slab` | `stateright`, `--mutant worker-slab` | violation | `violation` | 0.1 | 0 | `522` unique (12-step trace) | 16.84 -> 16.84 |

**Failing-first calibrations and empirical `loom` finding:**

1. `b2-tasks-loom` reproduced all three calibrations:
   - `calibration_relaxed_wake_mutant_loses_wakeup` (`should_panic`): panicked as
     expected (`lost wakeup caught under Relaxed ordering`);
   - `calibration_skip_rearm_mutant_loses_wakeup` (`should_panic`): panicked as
     expected (`pending task stranded with no armed wakeup`, `left: 1, right: 0`);
   - `calibration_slot_guard_main_vs_worker_drop`: verified that bypassing
     `WorkCleanup` / `COMPLETIONS` to drop `SlotGuard` directly on a worker
     thread hits `slab_off_main == true`, whereas the real protocol delivers
     `SlotGuard` to the main thread (`slab_off_main == false`).
2. **`loom 0.7.3` `SeqCst` finding (`tests/loom_protocol.rs` lines 102–107):**
   `loom 0.7.3` models `Ordering::SeqCst` atomic RMW/loads as `AcqRel` for
   cross-variable Dekker store-buffering rather than enforcing full C++20 `SeqCst`
   total ordering across distinct atomics. Without an explicit
   `loom::sync::atomic::fence(Ordering::SeqCst)` between the release store and
   drain check, `loom` explores an execution where `release` reads
   `pending_count == 0` and `drain` reads `active_threads == 1` simultaneously;
   adding `fence(SeqCst)` restores faithful C++20 `SeqCst` modeling in `loom`,
   matching `crates/gtk-lush/tasks/src/lib.rs`.
3. `stateright` mutants caught exact counterexample traces in `0.001 s`–`0.006 s`:
   `SkipCompletionUnwindGuard` broke `NoStrandedCompletions` and
   `EventuallyAllComplete` at 13 steps (`WorkerPanic(1)` + `DispatchCompletion {
   then_panics: true }` followed by idle starvation), and `WorkerTouchesSlab`
   broke `MainThreadSlabOnly` and `EventuallyAllComplete` at 11–12 steps.

**Track B2 conclusion:** **Adopt-in-follow-up** (as a scheduled/local
complementary check alongside Kani). `stateright-shared` eliminates the Phase A
`env.rs` model drift while remaining orders of magnitude faster than Kani on L1,
K8, and `TwoWindowScope` (`0.1 s`–`3.4 s` vs `7.6m`–`15.8m`), and
`tasks-concurrency` verifies the `gtk-lush-tasks` wakeup/slab/priority protocol
in `<1 s`.

---

## 4. Track B3 — ASan/LSan on the C/FFI GTK boundary

### 4.1 Guardrails and isolation design

Track B3 instruments the Rust + C/GTK FFI boundary using `nightly-2026-08-21`
(`scripts/tooling-pins.toml`) and `RUSTFLAGS="-Z sanitizer=address"`:

1. **No `RLIMIT_AS` (`--address-space`):** AddressSanitizer maps ~20 TiB of
   virtual shadow memory on x86_64. Passing `--address-space` or wrapping via
   `scripts/test-address-space-runner.sh` triggers immediate `reserve` failure;
   every B3 build and probe runs strictly inside `./scripts/heavy.sh --mem 16G`
   cgroup physical RSS limits (`FORMAL_EVAL_MEM_MB=14336`) without `RLIMIT_AS`.
2. **Unsanitized compositor & session helper:** `gtk-lush-session` (`headless-session
   run --profile widget --inherit-runtime-dir`), `mutter`, and `dbus-daemon`
   are built unsanitized and never inherit `LSAN_OPTIONS`; `env
   "LSAN_OPTIONS=suppressions=formal/evaluation/asan/lsan.supp"` wraps only the
   sanitized Rust test or example binary.
3. **Minimal `formal/evaluation/asan/lsan.supp`:** Fedora's GTK/Fontconfig/GLib
   shared objects ship without full DWARF symbol tables for LeakSanitizer's fast
   unwinder, so LSan records shared-object filenames rather than C symbol names.
   Exactly two DSO-level lines silence one-time Fontconfig cache and GLib
   type/quark allocations while leaving every Rust crate frame unsuppressed:

```text
leak:libfontconfig.so
leak:libglib-2.0.so
```

### 4.2 Calibration and empirical C/FFI probe results

| Run | Target / Kind | Expected | Outcome | Wall (s) | Peak RSS (MiB) | Overhead vs baseline | Load (start -> end) |
|---|---|---|---|---|---|---|---|
| `b3-asan-calibration-oob` | Standalone `probe.rs` (`oob`, 1-byte past 8-byte `alloc`) | violation | `violation` | 0.1 | 0 | — | 2.45 -> 2.45 |
| `b3-asan-calibration-uaf` | Standalone `probe.rs` (`uaf`, 1-byte write after `dealloc`) | violation | `violation` | 0.1 | 0 | — | 2.45 -> 2.45 |
| `b3-baseline-responsiveness-probe` | `lushtext-ui` `ui::responsiveness_probe::watchdog::tests` (2 tests, unsanitized) | pass | `pass` | 0.1 | 13 | 1.0x / 1.0x | 2.33 -> 2.33 |
| `b3-asan-responsiveness-probe` | Same (`watchdog::tests`, ASan + LSan) | pass | `pass` | 0.1 | 13 | `1.0x` wall / `1.0x` RSS | 2.33 -> 2.33 |
| `b3-baseline-surrounding-text` | `lushtext --test widget` `test_surrounding_text_is_a_bounded_window_around_the_cursor` (headless Mutter) | pass | `pass` | 1.2 | 4 | 1.0x / 1.0x | 2.33 -> 2.33 |
| `b3-asan-surrounding-text` | Same (`surrounding_text`, headless Mutter, ASan + LSan) | pass | `pass` | 1.3 | 24 | `+0.1 s` (`1.08x`) / `24 MiB` | 2.33 -> 2.33 |
| `b3-baseline-gtk-axioms-a37` | `gtk-lush-axioms` `sample --axiom a37 --check` (headless Mutter) | pass | `pass` | 4.0 | 184 | 1.0x / 1.0x | 2.33 -> 2.22 |
| `b3-asan-gtk-axioms-a37` | Same (`--axiom a37 --check`, ASan + LSan) | pass | `pass` | 4.3 | 318 | `+0.3 s` (`1.08x`) / `1.73x` RSS | 2.22 -> 2.05 |

**Verbatim calibration excerpt (`b3-asan-calibration-oob` & `uaf`):**

```text
==3436278==ERROR: AddressSanitizer: heap-buffer-overflow on address 0x7b2b75de0038 at pc ...
WRITE of size 1 at 0x7b2b75de0038 thread T0
...
0x7b2b75de0038 is located 0 bytes after 8-byte region [0x7b2b75de0030,0x7b2b75de0038)
```

```text
==3436421==ERROR: AddressSanitizer: heap-use-after-free on address 0x7ba0207e0030 at pc ...
WRITE of size 1 at 0x7ba0207e0030 thread T0
...
0x7ba0207e0030 is located 0 bytes inside of 8-byte region [0x7ba0207e0030,0x7ba0207e0038)
```

**Observed GLib/Fontconfig LSan noise (suppressed by `lsan.supp`):**

- `b3-asan-surrounding-text` (`4,616` suppressed allocations, `165,722` bytes):
  `4,588` / `164,259 B` in `libfontconfig.so`, `28` / `1,463 B` in
  `libglib-2.0.so`, `0` leaked Rust allocations.
- `b3-asan-gtk-axioms-a37` (`2,738` suppressed allocations, `110,585` bytes):
  `2,733` / `110,423 B` in `libfontconfig.so`, `5` / `162 B` in
  `libglib-2.0.so`, `0` leaked Rust allocations (`{"axiom":"A37","verdict":"holds",...}`).

**Track B3 conclusion:** **Adopt-in-follow-up (local / nightly).** ASan + LSan
runs cleanly on real Wayland/GTK4/GtkSourceView widget and axiom probes at
modest runtime overhead (`~1.0x–1.08x` wall, `~1.73x` RSS on `gtk-axioms`),
closing an unsafe/C-FFI gap that Kani and Miri cannot execute. Because it depends
on a nightly compiler (`-Z sanitizer=address`), is incompatible with `RLIMIT_AS`,
and needs minimal DSO suppressions for stripped system libraries, it belongs in
an optional/nightly diagnostic lane rather than blocking PRs.

---

## 5. Gate audit (non-interference check)

| Surface / Gate | Behaviour with Phase B changes | Verified evidence |
|---|---|---|
| Root `Cargo.toml` (`[workspace].exclude`) | Excludes `formal/evaluation/stateright-shared` and `formal/evaluation/tasks-concurrency`; neither `formal/evaluation/esbmc/` nor `formal/evaluation/asan/` defines a Cargo package | `cargo hakari verify`, `cargo deny check` |
| Production `crates/` & CI `.github/` | Untouched (`git diff -- crates/ .github/` empty) | `git diff -- crates/ .github/` |
| `scripts/check-policy.sh` (`invowkfile`, `agent-helpers`, `gtk-lush-policy`, `terminology`, `agent-docs`) | `scripts/formal-evaluation.sh` passes `shellcheck -x`, contains zero `pgrep -f`/`pkill -f`, is excluded from `check-gtk-lush-policy.py` non-maintained checks; docs pass `check-terminology.py` | `./scripts/check-policy.sh`, `invowk cmd check` |
| `sonar-project.properties` | `sonar.sources` lists `crates,fuzz,scripts,.github,build-aux,data,resources,po,snap,...`; `formal/` and `docs/` are outside `sonar.sources` (and `build/` artifacts are gitignored) | `sonar-project.properties` L14–33 |
| Default developer / PR gates (`invowk cmd check`, `cargo deny check`, `cargo hakari verify`) | Succeed without requiring ESBMC or Phase B tools to be installed | Final gate run (§7) |

---

## 6. Reproduction commands

Run inside the repository or worktree directly (**never** wrap
`scripts/formal-evaluation.sh` inside another `scripts/heavy.sh` call — each
build and check invokes `./scripts/heavy.sh --mem 16G --` internally, `measure`
fails closed if `LUSHTEXT_MEMORY_CAP_KIB` is unset locally, `FORMAL_EVAL_WORKERS`
is bounded to `1..4`, Java/TLC/Apalache enforce `-Xmx <= 3/4 * MEM_MB`, and
`esbmc` passes `--memlimit "${ESBMC_MEMLIMIT}" --timeout "${ESBMC_TIMEOUT}s"`):

```bash
# Track B1 — ESBMC install & bounded GOTO probe (abort/fail-closed evidence)
./scripts/formal-evaluation.sh esbmc-install
./scripts/formal-evaluation.sh esbmc-versions
FORMAL_EVAL_ESBMC_TIMEOUT=180 ./scripts/formal-evaluation.sh esbmc-check

# Track B2 (promoted to formal/models/ on 2026-12-02; legacy targets delegate here)
invowk cmd formal stateright         # fast tier (L1 6/7, K3Scope K8, TwoWindowScope)
invowk cmd formal stateright --full  # adds exhaustive 8-step SingleWindowScope
invowk cmd formal loom               # gtk-lush-tasks stateright + loom checks
./scripts/formal-evaluation.sh b2-shared
./scripts/formal-evaluation.sh b2-tasks
./scripts/formal-evaluation.sh b2-all

# Track B3 — ASan/LSan C/FFI boundary probes (uses nightly pin from tooling-pins.toml)
./scripts/formal-evaluation.sh asan-probe

# Full Phase B sequence & TSV table dump
./scripts/formal-evaluation.sh phase-b-all
./scripts/formal-evaluation.sh report-data

# Equivalent invowk entrypoint (after Phase A/B):
invowk cmd formal eval --target b2-all
invowk cmd formal eval --target asan-probe
```

---

## 7. Next-step decisions recorded by this evaluation

1. **ESBMC (`esbmc --binary` over Kani `0.68.0` GOTO):** **Reject/Defer.** Do not
   integrate ESBMC into CI or local Kani replacement flows while calibration
   harnesses (`slice_covers`, `an_apply_run`) time out under ESBMC `8.8.0`.
2. **`stateright-shared` + `tasks-concurrency`:** **Adopted (2026-12-02)** by
   OpenSpec change `adopt-stateright-and-tasks-concurrency-lanes`:
   `formal/models/stateright-journal` consumes live `journal_model.rs` via the
   non-shipping `lushtext-services` feature `formal-models` (retiring the
   scratch-worktree patch and `formal/evaluation/stateright-shared`),
   `formal/models/tasks-concurrency` verifies `gtk-lush-tasks` under `stateright 0.31.0`
   + `loom 0.7.3` (retiring `formal/evaluation/tasks-concurrency`), and
   `invowk cmd formal stateright` (`--full`) / `invowk cmd formal loom` +
   `.github/workflows/formal-concurrency.yml` maintain both lanes under `16G`
   memory caps and `1..=4` workers (measured locally under `heavy.sh --envelope 16G`
   on 2026-12-02: `loom` `0.14 s`, `tasks-concurrency` stateright `0.001 s`–`0.008 s` /
   `621 MiB` peak; `stateright --full` L1 `0.319 s`/`0.334 s`, K8 `0.596 s`,
   `TwoWindowScope` `2.685 s`, `SingleWindowScope` `230.772 s` / `287,640,515`
   unique states / `4,822 MiB` peak).
3. **ASan/LSan C/FFI probes:** **Adopt-in-follow-up** as an optional /
   scheduled nightly check (`-Z sanitizer=address`, RSS-capped without
   `RLIMIT_AS`, scoped `LSAN_OPTIONS` + minimal `lsan.supp`) targeting
   `responsiveness_probe`, headless widget FFI tests (`surrounding_text`), and
   `gtk-lush-axioms`.
