// SPDX-License-Identifier: GPL-3.0-or-later

//! `stateright` protocol & GLib main-loop priority model of
//! `crates/gtk-lush/tasks/src/lib.rs`.

use std::collections::VecDeque;

use stateright::{Model, Property};

/// Failing-first mutant selectors for calibration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mutant {
    /// Faithful model of `crates/gtk-lush/tasks/src/lib.rs`.
    None,
    /// Omit the post-drain re-arm check in `drain_pending_tasks_source`.
    SkipPostDrainRearm,
    /// Omit `CompletionUnwindGuard` re-arming when a completion's `then` panics.
    SkipCompletionUnwindGuard,
    /// Bypass `WorkCleanup` and access `COMPLETION_SLAB` directly on the worker thread.
    WorkerTouchesSlab,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WorkerPhase {
    Running,
    Panicking,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WorkerState {
    pub id: u8,
    pub phase: WorkerPhase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CompletedTask {
    pub id: u8,
    pub panicked: bool,
    pub holds_slot_guard: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TasksState {
    pub next_id: u8,
    pub spawned: u8,
    pub completed: u8,
    pub active_threads: usize,
    pub pending_count: usize,
    pub wake_armed: bool,
    pub wake_source_attached: bool,
    pub pending_queue: VecDeque<u8>,
    pub completions_queue: VecDeque<CompletedTask>,
    pub completions_armed: bool,
    pub delivery_source_attached: bool,
    pub yield_hop_attached: bool,
    pub yield_deadline_attached: bool,
    pub active_run_delivered: usize,
    pub active_run_budget_elapsed: bool,
    pub slab_ids: Vec<u8>,
    pub workers: Vec<WorkerState>,
    pub lower_priority_pending: bool,
    pub lower_priority_runs: usize,
    pub validation_backlog: bool,
    pub slab_main_thread_violation: bool,
    pub slot_count_violation: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TasksAction {
    /// Main thread calls `spawn_blocking_then` (from outside completion).
    SpawnTask,
    /// Running worker completes `work()` normally and calls `deliver()`.
    WorkerFinishOk(u8),
    /// Running worker's `work()` panics; `WorkCleanup` calls `deliver()`.
    WorkerPanic(u8),
    /// Main loop dispatches `deliver_one_completion` (normal `then`).
    DispatchCompletion {
        budget_elapsed: bool,
        then_panics: bool,
        then_spawns: bool,
    },
    /// Main loop dispatches `drain_pending_tasks_source`.
    DispatchDrainPending,
    /// Main loop dispatches `YieldHop` at `G_PRIORITY_DEFAULT_IDLE`.
    DispatchYieldHop,
    /// Main loop dispatches `YieldDeadline` at `completion_priority`.
    DispatchYieldDeadline,
    /// Main loop dispatches a `validation_backlog` idle between `completion_priority` and `DEFAULT_IDLE`.
    DispatchValidationIdle,
    /// Main loop reaches `G_PRIORITY_DEFAULT_IDLE` lower-priority work.
    DispatchLowerPriorityIdle,
}

#[derive(Clone, Debug)]
pub struct TasksModel {
    pub max_concurrent_spawns: usize,
    pub max_initial_spawns: u8,
    pub max_total_spawns: u8,
    pub completions_before_yield: usize,
    pub allow_panics: bool,
    pub allow_chained_spawn: bool,
    pub with_validation_backlog: bool,
    pub mutant: Mutant,
}

impl TasksModel {
    #[must_use]
    pub fn default_clean() -> Self {
        Self {
            max_concurrent_spawns: 2,
            max_initial_spawns: 3,
            max_total_spawns: 3,
            completions_before_yield: 2,
            allow_panics: true,
            allow_chained_spawn: false,
            with_validation_backlog: true,
            mutant: Mutant::None,
        }
    }

    fn release_slot_and_wake_queue(state: &mut TasksState) {
        if state.active_threads == 0 {
            state.slot_count_violation = true;
        } else {
            state.active_threads -= 1;
        }
        if state.pending_count > 0 && !state.wake_armed {
            state.wake_armed = true;
            state.wake_source_attached = true;
        }
    }

    fn start_worker(state: &mut TasksState, id: u8) {
        state.workers.push(WorkerState {
            id,
            phase: WorkerPhase::Running,
        });
    }

    fn deliver(state: &mut TasksState, completed: CompletedTask) {
        state.completions_queue.push_back(completed);
        let was_armed = state.completions_armed;
        state.completions_armed = true;
        if !was_armed {
            state.delivery_source_attached = true;
        }
    }

    fn yield_to_lower_priorities(state: &mut TasksState) {
        state.yield_hop_attached = true;
        state.yield_deadline_attached = true;
    }

    fn resume_after_yield(state: &mut TasksState, from_hop: bool) {
        if !state.yield_hop_attached && !state.yield_deadline_attached {
            return;
        }
        if from_hop {
            state.yield_deadline_attached = false;
            state.yield_hop_attached = false;
        } else {
            state.yield_hop_attached = false;
            state.yield_deadline_attached = false;
        }
        state.delivery_source_attached = true;
    }

    fn any_completion_priority_ready(state: &TasksState) -> bool {
        state.delivery_source_attached
            || state.wake_source_attached
            || state.yield_deadline_attached
    }

    fn spawn_one(state: &mut TasksState, max_concurrent: usize) {
        let id = state.next_id;
        state.next_id += 1;
        state.spawned += 1;
        state.slab_ids.push(id);
        if state.active_threads < max_concurrent {
            state.active_threads += 1;
            Self::start_worker(state, id);
        } else {
            state.pending_queue.push_back(id);
            state.pending_count += 1;
            if state.active_threads < max_concurrent && !state.wake_armed {
                state.wake_armed = true;
                state.wake_source_attached = true;
            }
        }
    }
}

impl Model for TasksModel {
    type State = TasksState;
    type Action = TasksAction;

    fn init_states(&self) -> Vec<Self::State> {
        vec![TasksState {
            next_id: 1,
            spawned: 0,
            completed: 0,
            active_threads: 0,
            pending_count: 0,
            wake_armed: false,
            wake_source_attached: false,
            pending_queue: VecDeque::new(),
            completions_queue: VecDeque::new(),
            completions_armed: false,
            delivery_source_attached: false,
            yield_hop_attached: false,
            yield_deadline_attached: false,
            active_run_delivered: 0,
            active_run_budget_elapsed: false,
            slab_ids: Vec::new(),
            workers: Vec::new(),
            lower_priority_pending: true,
            lower_priority_runs: 0,
            validation_backlog: self.with_validation_backlog,
            slab_main_thread_violation: false,
            slot_count_violation: false,
        }]
    }

    fn actions(&self, state: &Self::State, actions: &mut Vec<Self::Action>) {
        if state.spawned < self.max_initial_spawns {
            actions.push(TasksAction::SpawnTask);
        }
        for w in &state.workers {
            actions.push(TasksAction::WorkerFinishOk(w.id));
            if self.allow_panics {
                actions.push(TasksAction::WorkerPanic(w.id));
            }
        }
        if state.delivery_source_attached {
            actions.push(TasksAction::DispatchCompletion {
                budget_elapsed: false,
                then_panics: false,
                then_spawns: false,
            });
            if state.active_run_delivered > 0 {
                actions.push(TasksAction::DispatchCompletion {
                    budget_elapsed: true,
                    then_panics: false,
                    then_spawns: false,
                });
            }
            if self.allow_panics {
                actions.push(TasksAction::DispatchCompletion {
                    budget_elapsed: false,
                    then_panics: true,
                    then_spawns: false,
                });
            }
            if self.allow_chained_spawn && state.spawned < self.max_total_spawns {
                actions.push(TasksAction::DispatchCompletion {
                    budget_elapsed: false,
                    then_panics: false,
                    then_spawns: true,
                });
            }
        }
        if state.wake_source_attached {
            actions.push(TasksAction::DispatchDrainPending);
        }
        if state.yield_deadline_attached {
            actions.push(TasksAction::DispatchYieldDeadline);
        }
        // GLib priority order: lower-priority sources run ONLY when no top-priority
        // (`completion_priority`) source is attached.
        if !Self::any_completion_priority_ready(state) {
            if state.validation_backlog {
                actions.push(TasksAction::DispatchValidationIdle);
            } else {
                if state.yield_hop_attached {
                    actions.push(TasksAction::DispatchYieldHop);
                }
                if state.lower_priority_pending {
                    actions.push(TasksAction::DispatchLowerPriorityIdle);
                }
            }
        }
    }

    fn next_state(&self, last: &Self::State, action: Self::Action) -> Option<Self::State> {
        let mut next = last.clone();
        match action {
            TasksAction::SpawnTask => {
                Self::spawn_one(&mut next, self.max_concurrent_spawns);
            }
            TasksAction::WorkerFinishOk(id) => {
                let idx = next.workers.iter().position(|w| w.id == id)?;
                next.workers.remove(idx);
                if self.mutant == Mutant::WorkerTouchesSlab {
                    next.slab_main_thread_violation = true;
                }
                Self::deliver(
                    &mut next,
                    CompletedTask {
                        id,
                        panicked: false,
                        holds_slot_guard: true,
                    },
                );
            }
            TasksAction::WorkerPanic(id) => {
                let idx = next.workers.iter().position(|w| w.id == id)?;
                next.workers.remove(idx);
                if self.mutant == Mutant::WorkerTouchesSlab {
                    next.slab_main_thread_violation = true;
                    // Bypass WorkCleanup: drop SlotGuard directly on worker.
                    Self::release_slot_and_wake_queue(&mut next);
                } else {
                    Self::deliver(
                        &mut next,
                        CompletedTask {
                            id,
                            panicked: true,
                            holds_slot_guard: true,
                        },
                    );
                }
            }
            TasksAction::DispatchCompletion {
                budget_elapsed,
                then_panics,
                then_spawns,
            } => {
                if !next.delivery_source_attached {
                    return None;
                }
                if budget_elapsed {
                    next.active_run_budget_elapsed = true;
                }
                if next.completions_queue.is_empty() {
                    next.completions_armed = false;
                    next.delivery_source_attached = false;
                    return Some(next);
                }
                if next.active_run_delivered >= self.completions_before_yield
                    || next.active_run_budget_elapsed
                {
                    next.active_run_delivered = 0;
                    next.active_run_budget_elapsed = false;
                    next.delivery_source_attached = false;
                    Self::yield_to_lower_priorities(&mut next);
                    return Some(next);
                }
                let completed = next.completions_queue.pop_front()?;
                if completed.holds_slot_guard {
                    Self::release_slot_and_wake_queue(&mut next);
                }
                if let Some(pos) = next.slab_ids.iter().position(|x| *x == completed.id) {
                    next.slab_ids.remove(pos);
                } else {
                    next.slab_main_thread_violation = true;
                }
                next.completed += 1;

                if then_panics {
                    // CompletionUnwindGuard::drop
                    if self.mutant != Mutant::SkipCompletionUnwindGuard {
                        if next.completions_queue.is_empty() {
                            next.completions_armed = false;
                            next.delivery_source_attached = false;
                        } else {
                            next.completions_armed = true;
                            next.delivery_source_attached = true;
                        }
                    } else {
                        // Mutant leaves delivery_source_attached = false even if queue non-empty!
                        next.delivery_source_attached = false;
                    }
                    return Some(next);
                }

                if then_spawns && next.spawned < self.max_total_spawns {
                    Self::spawn_one(&mut next, self.max_concurrent_spawns);
                }

                next.active_run_delivered += 1;
                if next.completions_queue.is_empty() {
                    next.completions_armed = false;
                    next.delivery_source_attached = false;
                } else if next.active_run_delivered >= self.completions_before_yield {
                    next.active_run_delivered = 0;
                    next.active_run_budget_elapsed = false;
                    next.delivery_source_attached = false;
                    Self::yield_to_lower_priorities(&mut next);
                } else {
                    // ControlFlow::Continue keeps delivery_source_attached = true.
                    next.delivery_source_attached = true;
                }
            }
            TasksAction::DispatchDrainPending => {
                if !next.wake_source_attached {
                    return None;
                }
                next.wake_source_attached = false;
                next.wake_armed = false;
                while let Some(id) = next.pending_queue.pop_front() {
                    next.pending_count -= 1;
                    if next.active_threads < self.max_concurrent_spawns {
                        next.active_threads += 1;
                        Self::start_worker(&mut next, id);
                    } else {
                        next.pending_queue.push_front(id);
                        next.pending_count += 1;
                        break;
                    }
                }
                if self.mutant != Mutant::SkipPostDrainRearm
                    && next.pending_count > 0
                    && next.active_threads < self.max_concurrent_spawns
                    && !next.wake_armed
                {
                    next.wake_armed = true;
                    next.wake_source_attached = true;
                }
            }
            TasksAction::DispatchYieldHop => {
                next.active_run_delivered = 0;
                next.active_run_budget_elapsed = false;
                Self::resume_after_yield(&mut next, true);
            }
            TasksAction::DispatchYieldDeadline => {
                next.active_run_delivered = 0;
                next.active_run_budget_elapsed = false;
                Self::resume_after_yield(&mut next, false);
            }
            TasksAction::DispatchValidationIdle => {
                // One step of validation backlog; once it finishes, DEFAULT_IDLE becomes reachable.
                next.validation_backlog = false;
            }
            TasksAction::DispatchLowerPriorityIdle => {
                next.lower_priority_runs += 1;
                next.lower_priority_pending = false;
            }
        }
        Some(next)
    }

    fn properties(&self) -> Vec<Property<Self>> {
        vec![
            Property::always("SlotBound", |model: &Self, s: &Self::State| {
                !s.slot_count_violation && s.active_threads <= model.max_concurrent_spawns
            }),
            Property::always("SlotAccountingExact", |_, s: &Self::State| {
                let queued_guards = s
                    .completions_queue
                    .iter()
                    .filter(|c| c.holds_slot_guard)
                    .count();
                s.active_threads == s.workers.len() + queued_guards
            }),
            Property::always("MainThreadSlabOnly", |_, s: &Self::State| {
                !s.slab_main_thread_violation
            }),
            Property::always("NoLostWakeup", |model: &Self, s: &Self::State| {
                !(s.pending_count > 0
                    && s.active_threads < model.max_concurrent_spawns
                    && !s.wake_source_attached)
            }),
            Property::always("NoStrandedCompletions", |_, s: &Self::State| {
                s.completions_queue.is_empty()
                    || s.delivery_source_attached
                    || s.yield_hop_attached
                    || s.yield_deadline_attached
            }),
            Property::eventually("EventuallyAllComplete", |model: &Self, s: &Self::State| {
                s.spawned >= model.max_initial_spawns
                    && s.completed == s.spawned
                    && s.active_threads == 0
                    && s.pending_count == 0
                    && s.completions_queue.is_empty()
                    && s.slab_ids.is_empty()
            }),
            Property::eventually("LowerPriorityRuns", |_, s: &Self::State| {
                s.lower_priority_runs > 0
            }),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use stateright::Checker;

    #[test]
    fn gtk_lush_tasks_constants_match_modeled_protocol() {
        assert_eq!(gtk_lush_tasks::DEFAULT_MAX_CONCURRENT_SPAWNS, 8);
        assert_eq!(
            gtk_lush_tasks::completion_priority(),
            glib::Priority::from(124),
        );
        // `COMPLETION_PRIORITY_VALUE = 124`, one step above `GTK_TEXT_VIEW_PRIORITY_VALIDATE` (125).
        assert!(
            gtk_lush_tasks::completion_priority() < glib::Priority::from(125),
            "completion_priority must outrank GtkTextView incremental validation (125)"
        );
        assert!(
            gtk_lush_tasks::completion_priority() > glib::Priority::HIGH_IDLE,
            "completion_priority must sit below G_PRIORITY_HIGH_IDLE"
        );
    }

    #[test]
    fn stateright_clean_and_mutants_match_expectations() {
        let clean = TasksModel::default_clean()
            .checker()
            .threads(2)
            .spawn_bfs()
            .join();
        for prop in TasksModel::default_clean().properties() {
            assert!(
                clean.discovery(prop.name).is_none(),
                "clean model violated {}",
                prop.name
            );
        }

        let mut skip_unwind = TasksModel::default_clean();
        skip_unwind.mutant = Mutant::SkipCompletionUnwindGuard;
        let unwind_chk = skip_unwind.checker().threads(2).spawn_bfs().join();
        assert!(unwind_chk.discovery("NoStrandedCompletions").is_some());

        let mut worker_slab = TasksModel::default_clean();
        worker_slab.mutant = Mutant::WorkerTouchesSlab;
        let slab_chk = worker_slab.checker().threads(2).spawn_bfs().join();
        assert!(slab_chk.discovery("MainThreadSlabOnly").is_some());
    }
}
