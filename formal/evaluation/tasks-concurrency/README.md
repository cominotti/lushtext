# gtk-lush-tasks concurrency evaluation (Track B2)

**Status: disposable evaluation model, not a maintained property.** It exists
only as evidence for `evaluate-complementary-verification-lanes` (Track B2),
whose report is
[`docs/next/formal-verification-complementary-lanes.md`](../../../docs/next/formal-verification-complementary-lanes.md).
Kani remains LushText's single maintained formal tool
(`openspec/specs/formal-verification-kani/spec.md`). No build, test, lint,
policy, audit, or CI gate reads this directory, and no production crate depends
on it.

## What it models

Faithful model of `crates/gtk-lush/tasks/src/lib.rs` (`ACTIVE_THREADS`,
`PENDING_COUNT`, `WAKE_ARMED`, `COMPLETIONS`, `PENDING_TASKS`, `YIELD_SOURCES`,
`COMPLETIONS_BEFORE_YIELD`, `SlotGuard`, `WorkCleanup`, `CompletionUnwindGuard`,
`deliver`, `deliver_one_completion`, `yield_to_lower_priorities`,
`resume_after_yield`, `enqueue_pending_task`, `drain_pending_tasks_source`,
`try_acquire_slot_with`, `release_slot_count`, `arm_pending_wake`) under:

1. **`stateright` (`src/bin` / `src/stateright_model.rs`)**: GLib main-loop
   priority scheduler (`completion_priority` = 124, `validation` = 125,
   `DEFAULT_IDLE` = 200), `YIELD_DEADLINE` fallback, `CompletionUnwindGuard`,
   and safety + liveness under weak fairness (plus failing-first mutants).
2. **`loom` (`tests/loom_protocol.rs`)**: C11 weak-memory interleavings of
   `AcqRel`/`Acquire`/`Relaxed`/`SeqCst` atomics and mutexes, plus `SlotGuard`
   drop on main thread vs worker thread and failing-first weak-ordering /
   lost-wakeup mutants.
