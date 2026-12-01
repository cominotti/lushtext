// SPDX-License-Identifier: GPL-3.0-or-later

//! `stateright` model driving the real `lushtext_services::persistence::draft_service::journal_model`
//! directly (Track B2 of `evaluate-complementary-verification-lanes`).

use std::cell::RefCell;
use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use lushtext_services::persistence::draft_service::journal_core::RestoreEnding;
use lushtext_services::persistence::draft_service::journal_model::{
    Action, Choices, Fault, Journal, LaneUse, Scope, SingleWindowScope, fault_admitted,
};
use stateright::{Model, Property};

/// Local copy of `K3Scope` (which lives in `kani_proofs.rs`, not `journal_model.rs`).
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub struct K3Scope;

impl Scope for K3Scope {
    const EXTENDED: bool = false;
    const UNTITLED: Option<usize> = None;
    const PROCESS_JOURNAL: bool = true;
    const ALLOW_UNCONFIRMED_SET_ASIDE_COPY: bool = false;
}

/// Local copy of `TwoWindowScope` (which lives in `kani_proofs.rs`, not `journal_model.rs`).
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub struct TwoWindowScope;

impl Scope for TwoWindowScope {
    const EXTENDED: bool = true;
    const UNTITLED: Option<usize> = Some(1);
    const PROCESS_JOURNAL: bool = true;
    const ALLOW_UNCONFIRMED_SET_ASIDE_COPY: bool = false;
}

/// All `RestoreEnding` variants admitted inside `RestoreApply` (`Stale` and `MissingBody`
/// are handled directly by `restore_apply` before calling `Choices::restore_ending`).
const ADMITTED_ENDINGS: [RestoreEnding; 6] = [
    RestoreEnding::Applied,
    RestoreEnding::Oversized,
    RestoreEnding::ReadFailed,
    RestoreEnding::EditedOver,
    RestoreEnding::InstallCancelled,
    RestoreEnding::Unavailable,
];

thread_local! {
    static SUPPRESS_EXPECTED_MODEL_PANIC: RefCell<bool> = const { RefCell::new(false) };
}

/// Install a panic hook that stays silent for the two intentional `journal_model`
/// `assert!` failures (`WriteBody` and S2 in `exec_cleanup_one`) when caught inside
/// `step_panic_safe`.
pub fn install_quiet_model_panic_hook() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let default_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let suppress = SUPPRESS_EXPECTED_MODEL_PANIC.with(|flag| *flag.borrow());
            if suppress {
                let msg = info
                    .payload()
                    .downcast_ref::<&str>()
                    .copied()
                    .or_else(|| info.payload().downcast_ref::<String>().map(String::as_str))
                    .unwrap_or("");
                if msg.contains("a body was written without an entry")
                    || msg.contains("!self.entry[id].present && self.body[id] == Some(inspected)")
                {
                    return;
                }
            }
            default_hook(info);
        }));
    });
}

#[derive(Debug)]
enum ModelAssertionFailure {
    BodyWithoutEntry,
    CleanupUnsafe,
}

struct TreeChoices {
    bits: u16,
    fixed_len: u8,
    pos: u8,
    new_branches: Vec<(u16, u8)>,
    ending: Option<RestoreEnding>,
    asked_ending: bool,
}

impl TreeChoices {
    fn new_tree(bits: u16, fixed_len: u8) -> Self {
        Self {
            bits,
            fixed_len,
            pos: 0,
            new_branches: Vec::new(),
            ending: None,
            asked_ending: false,
        }
    }

    fn new_fixed(bits: u16, ending: Option<RestoreEnding>) -> Self {
        Self {
            bits,
            fixed_len: 16,
            pos: 0,
            new_branches: Vec::new(),
            ending,
            asked_ending: false,
        }
    }
}

impl Choices for TreeChoices {
    fn flag(&mut self) -> bool {
        let i = self.pos;
        assert!(i < 16, "step consumed more than 16 choice bits");
        self.pos += 1;
        if i < self.fixed_len {
            (self.bits >> i) & 1 != 0
        } else {
            self.new_branches.push((self.bits | (1u16 << i), i + 1));
            false
        }
    }

    fn restore_ending(&mut self, admits: impl Fn(RestoreEnding) -> bool) -> RestoreEnding {
        self.asked_ending = true;
        let chosen = self.ending.unwrap_or(RestoreEnding::Applied);
        assert!(admits(chosen), "chosen RestoreEnding not admitted");
        chosen
    }
}

fn step_panic_safe<S: Scope, const IDS: usize, const W: usize, const P: usize>(
    journal: &mut Journal<S, IDS, W, P>,
    choices: &mut TreeChoices,
    p: usize,
    w: usize,
    action: Action,
    id: usize,
    fault: Fault,
) -> Result<(), ModelAssertionFailure> {
    SUPPRESS_EXPECTED_MODEL_PANIC.with(|flag| *flag.borrow_mut() = true);
    let res = catch_unwind(AssertUnwindSafe(|| {
        journal.step(choices, p, w, action, id, fault);
    }));
    SUPPRESS_EXPECTED_MODEL_PANIC.with(|flag| *flag.borrow_mut() = false);
    match res {
        Ok(()) => Ok(()),
        Err(payload) => {
            let msg = payload
                .downcast_ref::<&str>()
                .copied()
                .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
                .unwrap_or("");
            if msg.contains("a body was written without an entry") {
                Err(ModelAssertionFailure::BodyWithoutEntry)
            } else if msg.contains("!self.entry[id].present && self.body[id] == Some(inspected)") {
                Err(ModelAssertionFailure::CleanupUnsafe)
            } else {
                resume_unwind(payload);
            }
        }
    }
}

/// Enumerate every distinct `TreeChoices` bitmask (`flag()` tree) for `Journal::previous_session`.
fn all_previous_sessions<S: Scope, const IDS: usize, const W: usize, const P: usize>()
-> Vec<Journal<S, IDS, W, P>> {
    let mut stack = vec![(0u16, 0u8)];
    let mut out = Vec::new();
    while let Some((bits, fixed_len)) = stack.pop() {
        let mut choices = TreeChoices::new_tree(bits, fixed_len);
        let j = Journal::<S, IDS, W, P>::previous_session(&mut choices);
        out.push(j);
        stack.extend(choices.new_branches);
    }
    out
}

fn action_can_query_choices(action: Action, fault: Fault) -> bool {
    match action {
        Action::Crash | Action::RestoreApply => true,
        Action::Startup
        | Action::Register
        | Action::Commit
        | Action::DeletionStep
        | Action::OpenWindow => fault == Fault::BeforeEffect,
        _ => false,
    }
}

fn collect_step_actions<S: Scope + Clone, const IDS: usize, const W: usize, const P: usize>(
    journal: &Journal<S, IDS, W, P>,
    p: usize,
    w: usize,
    action: Action,
    id: usize,
    fault: Fault,
    out: &mut Vec<Step>,
) {
    if !action_can_query_choices(action, fault) {
        out.push(Step {
            p,
            w,
            action,
            id,
            fault,
            flag_bits: 0,
            ending: None,
        });
        return;
    }
    if action == Action::RestoreApply {
        let mut probe_j = journal.clone();
        let mut probe_c = TreeChoices::new_fixed(0, Some(RestoreEnding::Applied));
        let _ = step_panic_safe(&mut probe_j, &mut probe_c, p, w, action, id, fault);
        if probe_c.asked_ending {
            for ending in ADMITTED_ENDINGS {
                out.push(Step {
                    p,
                    w,
                    action,
                    id,
                    fault,
                    flag_bits: 0,
                    ending: Some(ending),
                });
            }
        } else {
            out.push(Step {
                p,
                w,
                action,
                id,
                fault,
                flag_bits: 0,
                ending: None,
            });
        }
        return;
    }
    let mut stack = vec![(0u16, 0u8)];
    while let Some((bits, fixed_len)) = stack.pop() {
        let mut probe_j = journal.clone();
        let mut probe_c = TreeChoices::new_tree(bits, fixed_len);
        let _ = step_panic_safe(&mut probe_j, &mut probe_c, p, w, action, id, fault);
        out.push(Step {
            p,
            w,
            action,
            id,
            fault,
            flag_bits: bits,
            ending: None,
        });
        stack.extend(probe_c.new_branches);
    }
}

#[derive(Clone, Debug)]
pub struct State<S: Scope + Clone, const IDS: usize, const W: usize, const P: usize> {
    pub journal: Journal<S, IDS, W, P>,
    pub body_without_entry: bool,
    pub cleanup_unsafe: bool,
    pub n: usize,
    pub n_in_identity: bool,
}

impl<S: Scope + Clone, const IDS: usize, const W: usize, const P: usize> State<S, IDS, W, P>
where
    Journal<S, IDS, W, P>: std::hash::Hash + PartialEq + Eq,
{
    fn identity(&self) -> (&Journal<S, IDS, W, P>, bool, bool, Option<usize>) {
        (
            &self.journal,
            self.body_without_entry,
            self.cleanup_unsafe,
            self.n_in_identity.then_some(self.n),
        )
    }
}

impl<S: Scope + Clone, const IDS: usize, const W: usize, const P: usize> core::hash::Hash
    for State<S, IDS, W, P>
where
    Journal<S, IDS, W, P>: std::hash::Hash + PartialEq + Eq,
{
    fn hash<H: core::hash::Hasher>(&self, state: &mut H) {
        self.identity().hash(state);
    }
}

impl<S: Scope + Clone, const IDS: usize, const W: usize, const P: usize> PartialEq
    for State<S, IDS, W, P>
where
    Journal<S, IDS, W, P>: std::hash::Hash + PartialEq + Eq,
{
    fn eq(&self, other: &Self) -> bool {
        self.identity() == other.identity()
    }
}

impl<S: Scope + Clone, const IDS: usize, const W: usize, const P: usize> Eq for State<S, IDS, W, P> where
    Journal<S, IDS, W, P>: std::hash::Hash + PartialEq + Eq
{
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Step {
    pub p: usize,
    pub w: usize,
    pub action: Action,
    pub id: usize,
    pub fault: Fault,
    pub flag_bits: u16,
    pub ending: Option<RestoreEnding>,
}

#[derive(Clone, Debug)]
pub struct SharedJournalModel<S: Scope, const IDS: usize, const W: usize, const P: usize> {
    pub max_steps: usize,
    pub startup_all_faults: bool,
    pub count_steps: bool,
    pub _scope: std::marker::PhantomData<S>,
}

impl<S: Scope, const IDS: usize, const W: usize, const P: usize> SharedJournalModel<S, IDS, W, P> {
    #[must_use]
    pub fn new(max_steps: usize, startup_all_faults: bool, count_steps: bool) -> Self {
        Self {
            max_steps,
            startup_all_faults,
            count_steps,
            _scope: std::marker::PhantomData,
        }
    }
}

impl<
        S: Scope + Clone + Send + Sync + 'static,
        const IDS: usize,
        const W: usize,
        const P: usize,
    > Model for SharedJournalModel<S, IDS, W, P>
where
    Journal<S, IDS, W, P>: Clone + std::fmt::Debug + std::hash::Hash + Eq + Send + Sync,
{
    type State = State<S, IDS, W, P>;
    type Action = Step;

    fn init_states(&self) -> Vec<Self::State> {
        let startup_faults: &[Fault] = if self.startup_all_faults {
            &[Fault::None, Fault::BeforeEffect, Fault::AfterEffect]
        } else {
            &[Fault::None]
        };
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for base in all_previous_sessions::<S, IDS, W, P>() {
            for &fault in startup_faults {
                let mut stack = vec![(0u16, 0u8)];
                while let Some((bits, fixed_len)) = stack.pop() {
                    let mut j = base.clone();
                    let mut c = TreeChoices::new_tree(bits, fixed_len);
                    let mut body_without_entry = false;
                    let mut cleanup_unsafe = false;
                    for p in 0..P {
                        match step_panic_safe(&mut j, &mut c, p, 0, Action::Startup, 0, fault) {
                            Ok(()) => {}
                            Err(ModelAssertionFailure::BodyWithoutEntry) => {
                                body_without_entry = true;
                            }
                            Err(ModelAssertionFailure::CleanupUnsafe) => cleanup_unsafe = true,
                        }
                    }
                    let s = State {
                        journal: j,
                        body_without_entry,
                        cleanup_unsafe,
                        n: 0,
                        n_in_identity: self.count_steps,
                    };
                    if seen.insert(s.clone()) {
                        out.push(s);
                    }
                    stack.extend(c.new_branches);
                }
            }
        }
        out
    }

    fn actions(&self, state: &Self::State, actions: &mut Vec<Self::Action>) {
        if state.n >= self.max_steps || state.body_without_entry || state.cleanup_unsafe {
            return;
        }
        for p in 0..P {
            for action in Action::ALL {
                let w_bound = if matches!(action, Action::Crash | Action::Startup) {
                    1
                } else {
                    W
                };
                let id_bound = if matches!(
                    action,
                    Action::Crash | Action::Startup | Action::CloseWindow | Action::OpenWindow
                ) {
                    1
                } else {
                    IDS
                };
                for w in 0..w_bound {
                    for id in 0..id_bound {
                        for fault in [Fault::None, Fault::BeforeEffect, Fault::AfterEffect] {
                            if !fault_admitted(action, fault) {
                                continue;
                            }
                            collect_step_actions(&state.journal, p, w, action, id, fault, actions);
                        }
                    }
                }
            }
        }
    }

    fn next_state(&self, last: &Self::State, step: Self::Action) -> Option<Self::State> {
        let mut next = last.clone();
        let mut choices = TreeChoices::new_fixed(step.flag_bits, step.ending);
        match step_panic_safe(
            &mut next.journal,
            &mut choices,
            step.p,
            step.w,
            step.action,
            step.id,
            step.fault,
        ) {
            Ok(()) => {}
            Err(ModelAssertionFailure::BodyWithoutEntry) => next.body_without_entry = true,
            Err(ModelAssertionFailure::CleanupUnsafe) => next.cleanup_unsafe = true,
        }
        if !next.body_without_entry && !next.cleanup_unsafe && next.journal == last.journal {
            return None;
        }
        next.n = last.n + 1;
        Some(next)
    }

    fn properties(&self) -> Vec<Property<Self>> {
        vec![
            Property::always("S1", |_, s: &Self::State| {
                s.journal.acceptance_is_durable()
            }),
            Property::always("S2", |_, s: &Self::State| !s.cleanup_unsafe),
            Property::always("S3", |_, s: &Self::State| {
                s.journal.delete_ordering_holds()
            }),
            Property::always("S4", |_, s: &Self::State| {
                let (reconciled, explained) = s.journal.trust_is_founded();
                reconciled && explained
            }),
            Property::always("SingleOwner", |_, s: &Self::State| {
                s.journal.single_owner_holds()
            }),
            Property::always("NoBodyWithoutEntry", |_, s: &Self::State| {
                !s.body_without_entry
            }),
        ]
    }
}

/// Result of running the L1 check (either 6 or 7 fault-free pass steps after a
/// 3-step fault-admitting prefix and lane drain).
#[derive(Debug)]
pub struct L1Outcome {
    pub unique_prefix_states: usize,
    pub dirty_cases_checked: usize,
    pub violations: usize,
    pub lane_drain_failures: usize,
    pub sample_violation: Option<String>,
}

/// Exhaustively check Kani's L1 property (`a_dirty_editor_becomes_clean_without_faults`
/// and `a_dirty_editor_may_need_seven_steps`) over `SingleWindowScope` (`IDS=3, W=1, P=1`)
/// using `stateright` to enumerate all reachable 3-step prefix states, then draining the lane
/// and stepping `l1_steps` fault-free pass actions.
#[must_use]
pub fn check_l1_prefix3(l1_steps: usize, threads: usize) -> L1Outcome {
    use stateright::Checker;
    let prefix_model = SharedJournalModel::<SingleWindowScope, 3, 1, 1>::new(3, false, false);
    // Use BFS with count_steps=true? No: with prefix length 3, depth-bound=false is slightly larger
    // than prefix-only, wait: Kani's L1 starts with Startup(Fault::None) and takes 3 arbitrary steps.
    // Exploring BFS with count_steps=true collects every reachable state at n <= 3, and we check n == 3
    // (or all n <= 3; since no-ops are pruned in next_state, any prefix of <=3 effective steps is
    // equivalent to 3 steps with no-ops).
    let model = SharedJournalModel::<SingleWindowScope, 3, 1, 1>::new(3, false, true);
    let _ = prefix_model;
    let mut visited = HashSet::new();
    let mut frontier = model.init_states();
    for s in &frontier {
        visited.insert(s.journal.clone());
    }
    let _ = threads;
    for _depth in 0..3 {
        let mut next_frontier = Vec::new();
        for s in frontier {
            let mut actions = Vec::new();
            model.actions(&s, &mut actions);
            for a in actions {
                if let Some(ns) = model.next_state(&s, a) {
                    if visited.insert(ns.journal.clone()) {
                        next_frontier.push(ns);
                    }
                }
            }
        }
        frontier = next_frontier;
    }

    let mut dirty_cases_checked = 0usize;
    let mut violations = 0usize;
    let mut lane_drain_failures = 0usize;
    let mut sample_violation = None;

    for journal in &visited {
        let me = journal.me();
        if !me.running {
            continue;
        }
        for id in 0..3 {
            if !me.editors[id].open || !me.editors[id].dirty {
                continue;
            }
            dirty_cases_checked += 1;
            // Enumerate all `RestoreApply` ending branches during drain + pass.
            let mut active = vec![journal.clone()];
            for _ in 0..3 {
                let mut next_active = Vec::new();
                for j in active {
                    let Some(holder) = j.lane_holder() else {
                        next_active.push(j);
                        continue;
                    };
                    let (action, other) = match holder.lane_use {
                        LaneUse::Pass(o) | LaneUse::Deletion(o) if usize::from(o) == id => {
                            next_active.push(j);
                            continue;
                        }
                        LaneUse::Cleanup => (Action::ExecCleanup, 0),
                        LaneUse::Deletion(o) => (Action::DeletionStep, usize::from(o)),
                        LaneUse::Pass(o) => {
                            let o = usize::from(o);
                            let action = if j.me().editors[o].written.is_some() {
                                Action::Commit
                            } else {
                                Action::WriteBody
                            };
                            (action, o)
                        }
                    };
                    let mut nj = j;
                    let mut c = TreeChoices::new_fixed(0, None);
                    let _ = step_panic_safe(&mut nj, &mut c, 0, 0, action, other, Fault::None);
                    next_active.push(nj);
                }
                active = next_active;
            }
            for j in &active {
                let drained = j.lane_holder().is_none_or(|h| {
                    matches!(h.lane_use, LaneUse::Pass(o) | LaneUse::Deletion(o) if usize::from(o) == id)
                });
                if !drained {
                    lane_drain_failures += 1;
                }
            }

            for _ in 0..l1_steps {
                let mut next_active = Vec::new();
                for j in active {
                    let editor = j.me().editors[id];
                    if !editor.dirty {
                        next_active.push(j);
                        continue;
                    }
                    let action = if editor.restore_pending {
                        Action::RestoreApply
                    } else if editor.deletion.is_some() {
                        Action::DeletionStep
                    } else if editor.written.is_some() {
                        Action::Commit
                    } else if editor.token {
                        Action::WriteBody
                    } else {
                        Action::Register
                    };
                    if action == Action::RestoreApply {
                        let mut probe_j = j.clone();
                        let mut probe_c = TreeChoices::new_fixed(0, Some(RestoreEnding::Applied));
                        let _ = step_panic_safe(
                            &mut probe_j,
                            &mut probe_c,
                            0,
                            0,
                            action,
                            id,
                            Fault::None,
                        );
                        if probe_c.asked_ending {
                            for ending in ADMITTED_ENDINGS {
                                let mut nj = j.clone();
                                let mut c = TreeChoices::new_fixed(0, Some(ending));
                                let _ = step_panic_safe(
                                    &mut nj,
                                    &mut c,
                                    0,
                                    0,
                                    action,
                                    id,
                                    Fault::None,
                                );
                                next_active.push(nj);
                            }
                        } else {
                            next_active.push(probe_j);
                        }
                    } else {
                        let mut nj = j;
                        let mut c = TreeChoices::new_fixed(0, None);
                        let _ = step_panic_safe(&mut nj, &mut c, 0, 0, action, id, Fault::None);
                        next_active.push(nj);
                    }
                }
                active = next_active;
            }

            for j in active {
                if j.me().editors[id].dirty {
                    violations += 1;
                    if sample_violation.is_none() {
                        sample_violation = Some(format!(
                            "id={id} remained dirty after {l1_steps} fault-free pass steps (entry_present={}, body_present={}, editor={:?})",
                            j.entry[id].present,
                            j.body[id].is_some(),
                            j.me().editors[id],
                        ));
                    }
                }
            }
        }
    }

    // Keep unused import check clean when `Checker` is referenced in helper signatures if needed.
    let _ = <SharedJournalModel<SingleWindowScope, 3, 1, 1> as Model>::properties;
    fn _assert_checker<M: Model>(_c: &dyn Checker<M>) {}

    L1Outcome {
        unique_prefix_states: visited.len(),
        dirty_cases_checked,
        violations,
        lane_drain_failures,
        sample_violation,
    }
}
