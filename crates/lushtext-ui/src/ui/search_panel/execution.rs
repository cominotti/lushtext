// SPDX-License-Identifier: GPL-3.0-or-later

//! Streaming execution of one workspace content search.
//!
//! This is the `execution` role for the **search** stage order only. The Replace
//! All stage order has its own execution module, `replace_execution.rs`, which
//! carries the stage-order qualifier because this unqualified name was taken
//! first; neither serves the other's stages.
//!
//! This module owns the coordination job that runs between "the user asked for
//! results" and "the panel has them": single-flight admission of the latest
//! query, the worker thread that walks the workspace, and the paced GTK turn
//! that translates pure-Rust `SearchEvent` values into list-model rows.
//!
//! Control inversion: [`LushtextSearchPanel::start_search`] returns as soon as
//! the worker thread and the 50 ms poll timer are armed. Work resumes in that
//! timer callback, once per tick, bounded by `MAX_SEARCH_EVENTS_PER_TICK`
//! events and by the shared list budget's time slice
//! (`model::list_budget::turn_continues`). A turn collects its matches and
//! applies them at its end as one splice per touched file's child store plus
//! one root splice (GTK axiom A87: a presented list pays per `items-changed`,
//! not per item), then expands the new tail file rows by position (A89). The terminal tick is where the flight finishes and any retained
//! latest query is admitted, so the workflow can loop back into this module
//! without returning to the facade.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk_lush_settle::Debounce;
use gtk4::prelude::*;
use gtk4::{self, gio, glib};

use lushtext_model::budgets::list_budget::turn_continues;
use lushtext_model::values::{SharedPath, SharedPaths, SharedStr};
use lushtext_model::workspace::content_search::{
    SearchEvent, SearchHistoryEntry, SearchMatch, SearchQuerySpec, SearchRetention,
};
use lushtext_model::workspace::workspace_search::WorkspaceSearchTraversalPlan;
use lushtext_services::filesystem::metadata as fs_metadata;
use lushtext_services::{persistence::json_store, search::content_search, search::search_history};

use super::LushtextSearchPanel;
use super::item::SearchResultItem;
use super::policy::{
    self, WorkspaceSearchRequest, WorkspaceSearchStart, WorkspaceSearchSubmission,
};
use super::results::make_display_path;
use super::{SearchFileGroup, SearchMatchLocation, SearchProgressUpdate};
use crate::ui::accessibility;

/// Phase of one workspace search execution.
#[derive(Default)]
pub enum SearchExecutionPhase {
    #[default]
    Idle,
    Running {
        cancel_token: Arc<AtomicBool>,
        result_capped: bool,
    },
    Completed {
        result_capped: bool,
    },
}

/// Scalar counters and batch metrics tracked during one workspace search.
#[derive(Clone, Copy, Default)]
pub struct SearchRuntimeCounters {
    /// Count of zero-copy accepted-snapshot handoffs into Replace Preview.
    pub shared_snapshot_handoffs: u64,
    /// Regression probe for any compatibility path that deep-clones accepted matches.
    pub whole_result_clones: u64,
    /// Direct active-group count; the single-flight invariant keeps this at zero or one.
    pub active_worker_groups: u8,
    /// High-water active-group count for deterministic concurrency evidence.
    pub active_worker_groups_high_water: u8,
    /// Running total of matches in the current search.
    pub total_matches: u32,
    /// Running total of files that currently have at least one match.
    pub total_files: u32,
    /// Matches found by the current search, retained or not (`BeyondBudget`, `Done`).
    pub matches_found: usize,
    /// Events received by the turn that revealed the current results.
    pub reveal_turn_events: usize,
    /// The last turn that applied matches: (matches, child-store splices, root-store splices).
    pub last_match_batch: (usize, usize, usize),
    /// Last progress count forwarded to the window for approximate completion totals.
    pub last_progress_count: usize,
}

/// GTK list models and result collections owned by one workspace search.
pub struct SearchResultCollections {
    /// Root-level model: contains one file-header row per matching file.
    pub root_store: gio::ListStore,
    /// Per-file child stores keyed by absolute file path.
    pub file_groups: BTreeMap<SharedPath, SearchFileGroup>,
    /// Plain match data in arrival order for non-rendering workflows.
    pub search_matches: Vec<SearchMatch>,
    /// Accepted match snapshot from the latest completed (or test-seeded) search.
    pub accepted_matches: Option<Arc<Vec<SearchMatch>>>,
}

impl Default for SearchResultCollections {
    fn default() -> Self {
        Self {
            root_store: gio::ListStore::new::<SearchResultItem>(),
            file_groups: BTreeMap::new(),
            search_matches: Vec::new(),
            accepted_matches: None,
        }
    }
}

/// Execution phase, single-flight scheduler, and folder scope of workspace search.
#[derive(Default)]
pub struct SearchControlState {
    /// Algebraic search execution phase (idle, running with cancel token, or completed).
    pub phase: SearchExecutionPhase,
    /// Plain-Rust active-plus-latest ownership policy.
    pub flight: policy::WorkspaceSearchFlight<SharedPaths>,
    /// Workspace folders to search. Updated by the window when workspaces change.
    pub workspace_folders: SharedPaths,
}

/// Runtime state for one in-flight search and its grouped GTK result models.
#[derive(Default)]
pub struct SearchRuntimeState {
    pub results: RefCell<SearchResultCollections>,
    pub control: RefCell<SearchControlState>,
    pub counters: Cell<SearchRuntimeCounters>,
    /// Debounce for search-entry input.
    pub search_debounce: Debounce,
    /// Debounce for glob-entry input, separate from the main query.
    pub glob_debounce: Debounce,
    /// Every receive turn that dispatched an event: (events, wall time in µs).
    #[cfg(feature = "test-utils")]
    pub event_turn_observations: RefCell<Vec<(usize, i64)>>,
}

impl SearchRuntimeState {
    #[must_use]
    pub fn counters(&self) -> SearchRuntimeCounters {
        self.counters.get()
    }

    pub fn update_counters<R>(&self, f: impl FnOnce(&mut SearchRuntimeCounters) -> R) -> R {
        let mut counters = self.counters.get();
        let out = f(&mut counters);
        self.counters.set(counters);
        out
    }

    #[must_use]
    pub fn root_store(&self) -> gio::ListStore {
        self.results.borrow().root_store.clone()
    }

    /// Whether a search worker thread + poll timer is currently active.
    #[must_use]
    pub fn is_searching(&self) -> bool {
        matches!(
            self.control.borrow().phase,
            SearchExecutionPhase::Running { .. }
        )
    }

    /// Whether the retained-byte budget cut the current search's results.
    #[must_use]
    pub fn is_result_capped(&self) -> bool {
        match self.control.borrow().phase {
            SearchExecutionPhase::Idle => false,
            SearchExecutionPhase::Running { result_capped, .. }
            | SearchExecutionPhase::Completed { result_capped } => result_capped,
        }
    }

    /// Snapshot of accepted matches from the latest completed search, if any.
    #[must_use]
    pub fn accepted_matches_snapshot(&self) -> Option<Arc<Vec<SearchMatch>>> {
        self.results
            .borrow()
            .accepted_matches
            .as_ref()
            .map(Arc::clone)
    }

    /// Detach any completed accepted-match snapshot and clear result-capped
    /// state while leaving any active running worker's cancel token intact.
    pub(super) fn take_accepted_matches(&self) -> Option<Arc<Vec<SearchMatch>>> {
        {
            let mut control = self.control.borrow_mut();
            match std::mem::take(&mut control.phase) {
                SearchExecutionPhase::Idle | SearchExecutionPhase::Completed { .. } => {}
                SearchExecutionPhase::Running { cancel_token, .. } => {
                    control.phase = SearchExecutionPhase::Running {
                        cancel_token,
                        result_capped: false,
                    };
                }
            }
        }
        self.results.borrow_mut().accepted_matches.take()
    }

    fn set_result_capped_active(&self) {
        let mut control = self.control.borrow_mut();
        match &mut control.phase {
            SearchExecutionPhase::Running { result_capped, .. }
            | SearchExecutionPhase::Completed { result_capped } => *result_capped = true,
            SearchExecutionPhase::Idle => {}
        }
    }

    /// Mark the current search as running or idle (used by widget tests).
    #[cfg(feature = "test-utils")]
    pub fn set_searching(&self, searching: bool) {
        if searching {
            if !self.is_searching() {
                let capped = self.is_result_capped();
                self.control.borrow_mut().phase = SearchExecutionPhase::Running {
                    cancel_token: Arc::new(AtomicBool::new(false)),
                    result_capped: capped,
                };
            }
        } else {
            self.control.borrow_mut().phase = SearchExecutionPhase::Idle;
        }
    }

    /// Install a specific cancel token for the active search (used by widget tests).
    #[cfg(feature = "test-utils")]
    pub fn set_running_cancel_token(&self, cancel_token: Arc<AtomicBool>) {
        let capped = self.is_result_capped();
        self.control.borrow_mut().phase = SearchExecutionPhase::Running {
            cancel_token,
            result_capped: capped,
        };
    }

    /// Mark the current search as result-capped (used by widget tests).
    #[cfg(feature = "test-utils")]
    pub fn set_result_capped(&self, capped: bool) {
        let mut control = self.control.borrow_mut();
        match &mut control.phase {
            SearchExecutionPhase::Running { result_capped, .. }
            | SearchExecutionPhase::Completed { result_capped } => *result_capped = capped,
            SearchExecutionPhase::Idle => {
                if capped {
                    control.phase = SearchExecutionPhase::Completed {
                        result_capped: true,
                    };
                }
            }
        }
    }

    /// Whether a running cancel token is currently active (used by widget tests).
    #[cfg(feature = "test-utils")]
    #[must_use]
    pub fn has_cancel_token(&self) -> bool {
        matches!(
            self.control.borrow().phase,
            SearchExecutionPhase::Running { .. }
        )
    }
}

/// Maximum channel events received and dispatched by one scheduled GTK turn.
///
/// Kind: cap; 250 rounded to the power of two 256 (`power-of-two-thresholds`
/// D8): a full turn of 256 `Match` events stays within `B_SETTLE_US`.
const MAX_SEARCH_EVENTS_PER_TICK: usize = 256;

enum SearchEventPoll {
    Event(SearchEvent),
    Empty,
    Disconnected,
    BudgetExhausted,
}

fn receive_search_event(
    receiver: &crossbeam_channel::Receiver<SearchEvent>,
    received: &mut usize,
    event_cap: usize,
) -> SearchEventPoll {
    if *received >= event_cap {
        return SearchEventPoll::BudgetExhausted;
    }
    match receiver.try_recv() {
        Ok(event) => {
            *received = (*received).saturating_add(1);
            SearchEventPoll::Event(event)
        }
        Err(crossbeam_channel::TryRecvError::Empty) => SearchEventPoll::Empty,
        Err(crossbeam_channel::TryRecvError::Disconnected) => SearchEventPoll::Disconnected,
    }
}

/// The retained-byte budget and charge the worker applies: the policy's,
/// unless a widget test or a smoke binary overrides the budget.
fn search_retention() -> SearchRetention {
    let mut budget_bytes = policy::SEARCH_RESULTS_RETAINED_BYTES;
    if let Some(bytes) =
        lushtext_services::instrumentation::smoke_list_budgets::search_retained_bytes()
    {
        budget_bytes = bytes;
    }
    #[cfg(feature = "test-utils")]
    if let Some(bytes) = super::test_policy::search_retained_bytes_override() {
        budget_bytes = bytes;
    }
    SearchRetention {
        budget_bytes: lushtext_model::values::Bytes::from_bytes(budget_bytes),
        match_fixed_charge: policy::SEARCH_MATCH_FIXED_CHARGE,
    }
}

/// Microseconds since `started_us` (a `glib::monotonic_time` reading).
fn elapsed_since(started_us: i64) -> lushtext_model::values::Micros {
    lushtext_model::values::Micros::from_us(
        u64::try_from(glib::monotonic_time().saturating_sub(started_us)).unwrap_or(0),
    )
}

/// Which result chrome remainders stay visible while clearing search state.
#[derive(Clone, Copy)]
pub(super) struct ClearResultsPersistence {
    pub(super) preserve_feedback: bool,
    pub(super) preserve_results_body: bool,
}

impl ClearResultsPersistence {
    pub(super) const RESET: Self = Self {
        preserve_feedback: false,
        preserve_results_body: false,
    };
}

impl LushtextSearchPanel {
    /// Seed the per-search hidden-files override from the global preference.
    ///
    /// Runs when the panel maps and when the global key changes while the panel
    /// is idle, so the panel owns its own sync with the mode. The restore guard
    /// keeps the seed from starting a search on its own.
    pub fn seed_hidden_toggle(&self) {
        let imp = self.imp();
        let show_hidden = imp
            .settings
            .boolean(crate::config::keys::WORKSPACE_SHOW_HIDDEN_FILES);
        if imp.hidden_toggle.is_active() == show_hidden {
            return;
        }
        let was_restoring = imp.history.restoring_history.replace(true);
        imp.hidden_toggle.set_active(show_hidden);
        imp.history.restoring_history.set(was_restoring);
    }

    /// Start a new search from one immutable query snapshot, cancelling any
    /// active worker and retaining only the latest compact superseding request.
    pub fn start_search(&self, spec: &SearchQuerySpec) {
        let imp = self.imp();

        if !spec.query.is_empty() && self.result_retirement_saturated() {
            self.defer_search_during_retirement(spec.clone());
            imp.runtime.control.borrow_mut().flight.clear_pending();
            self.cancel_active_token();
            return;
        }

        let persistence = ClearResultsPersistence {
            preserve_feedback: !spec.query.is_empty()
                && imp.results_feedback_revealer.reveals_child(),
            preserve_results_body: !spec.query.is_empty()
                && imp.results_body_revealer.reveals_child(),
        };
        self.clear_results(persistence);

        if spec.query.is_empty() {
            self.cancel_active_search();
            imp.count_label.set_text("");
            self.refresh_accessibility_state();
            return;
        }

        let folders = imp.runtime.control.borrow().workspace_folders.clone();
        if folders.is_empty() {
            self.cancel_active_search();
            imp.count_label.set_text("No workspace folders");
            self.reveal_results_feedback();
            self.refresh_accessibility_state();
            return;
        }

        let request = WorkspaceSearchRequest {
            spec: spec.clone(),
            folders,
        };
        let submission = imp.runtime.control.borrow_mut().flight.submit(request);
        match submission {
            WorkspaceSearchSubmission::Start(start) => self.spawn_search_request(start),
            WorkspaceSearchSubmission::Supersede { .. } => self.cancel_active_token(),
        }
    }

    /// Cancel all pending intent and let the active worker disconnect precisely.
    pub(super) fn cancel_active_search(&self) {
        let imp = self.imp();
        self.clear_deferred_search();
        imp.runtime.control.borrow_mut().flight.clear_pending();
        self.cancel_active_token();
    }

    /// Signal the one active worker without changing compact pending ownership.
    fn cancel_active_token(&self) {
        let imp = self.imp();
        let cancel_token = match &imp.runtime.control.borrow().phase {
            SearchExecutionPhase::Running { cancel_token, .. } => Some(Arc::clone(cancel_token)),
            _ => None,
        };
        if let Some(cancel) = cancel_token
            && !cancel.swap(true, Ordering::AcqRel)
        {
            let files_searched = imp.runtime.counters().last_progress_count;
            self.emit_progress(SearchProgressUpdate::Cancelled { files_searched });
        }
        {
            let mut control = imp.runtime.control.borrow_mut();
            if control.flight.snapshot().active == 0 {
                if matches!(control.phase, SearchExecutionPhase::Running { .. }) {
                    control.phase = SearchExecutionPhase::Idle;
                }
                imp.runtime.update_counters(|c| c.active_worker_groups = 0);
            }
        }
        self.refresh_accessibility_state();
    }

    /// Launch one request only after the previous controller/walker disconnected.
    fn spawn_search_request(&self, start: WorkspaceSearchStart<SharedPaths>) {
        let imp = self.imp();
        debug_assert!(!imp.runtime.is_searching());
        let WorkspaceSearchStart {
            generation,
            request,
        } = start;
        imp.runtime.update_counters(|c| {
            c.active_worker_groups = 1;
            c.active_worker_groups_high_water = c.active_worker_groups_high_water.max(1);
            c.matches_found = 0;
        });
        let WorkspaceSearchRequest { spec, folders } = request;

        // A bounded channel gives the worker backpressure when GTK is busy
        // rendering results, instead of letting a huge search allocate
        // unbounded match rows before the main loop can catch up.
        let (tx, rx) = crossbeam_channel::bounded(1024);
        let (plan_tx, plan_rx) = crossbeam_channel::bounded(1);
        let cancel = Arc::new(AtomicBool::new(false));
        let progress_counter = Arc::new(AtomicUsize::new(0));
        imp.runtime.control.borrow_mut().phase = SearchExecutionPhase::Running {
            cancel_token: cancel.clone(),
            result_capped: false,
        };
        self.refresh_accessibility_state();
        self.emit_progress(SearchProgressUpdate::Started);

        let timer_cancel = cancel.clone();
        imp.error_label.set_visible(false);

        let history_spec = spec.clone();
        let worker_spec = spec;
        let worker_folders = folders.clone();
        let worker_visibility = self.imp().current_entry_visibility();
        let worker_progress_counter = Arc::clone(&progress_counter);
        let worker_finished_for_search = Arc::new(AtomicBool::new(false));
        let retention = search_retention();
        std::thread::spawn(move || {
            #[cfg(feature = "test-utils")]
            super::test_policy::delay_search_worker();
            let plan = Arc::new(WorkspaceSearchTraversalPlan::build(
                worker_folders.iter().cloned(),
                fs_metadata::canonical_path,
            ));
            let _ = plan_tx.send(Arc::clone(&plan));
            content_search::search_with_plan(
                content_search::ContentSearchRequest {
                    query: &worker_spec.query,
                    plan: &plan,
                    options: &worker_spec.options,
                    visibility: &worker_visibility,
                    retention,
                },
                tx,
                cancel,
                Some(worker_progress_counter),
                Some(worker_finished_for_search),
            );
        });

        let panel_weak = self.downgrade();
        let mut completion_notified = false;
        let mut traversal_plan: Option<Arc<WorkspaceSearchTraversalPlan>> = None;
        let mut search_incomplete = false;
        // Poll at UI cadence instead of waking GTK for every worker event; the
        // per-tick cap below keeps input and redraws responsive on noisy searches.
        glib::timeout_add_local(Duration::from_millis(50), move || {
            let Some(panel) = panel_weak.upgrade() else {
                return glib::ControlFlow::Break;
            };

            let imp = panel.imp();
            if imp
                .runtime
                .control
                .borrow()
                .flight
                .snapshot()
                .active_generation
                != Some(generation)
            {
                return glib::ControlFlow::Break;
            }
            let cancelled = timer_cancel.load(Ordering::Acquire);
            if traversal_plan.is_none()
                && let Ok(plan) = plan_rx.try_recv()
            {
                traversal_plan = Some(plan);
            }
            let mut done = false;
            let mut items_this_tick = 0;
            let turn_started_us = glib::monotonic_time();
            // The turn that reveals the first results, and those after it until
            // the list holds one full turn, carry small batches; later turns
            // fill (bound-lists-by-budget-not-count D4 b).
            let total_before = imp.runtime.counters().total_matches;
            let reveal_turn = total_before == 0;
            let warming_up = (total_before as usize) < MAX_SEARCH_EVENTS_PER_TICK;
            let event_cap = if warming_up {
                policy::REVEAL_TURN_MAX_EVENTS
            } else {
                MAX_SEARCH_EVENTS_PER_TICK
            };
            let mut turn_matches: Vec<SearchMatch> = Vec::new();
            let mut budget_reached = None;
            // Keep each GTK tick bounded by an event count and by the shared
            // list budget's time slice, so a large streaming search cannot
            // monopolize the main loop while thousands of matches arrive.
            while turn_continues(elapsed_since(turn_started_us), items_this_tick) {
                match receive_search_event(&rx, &mut items_this_tick, event_cap) {
                    SearchEventPoll::Event(SearchEvent::Match(search_match)) => {
                        if !cancelled {
                            turn_matches.push(search_match);
                        }
                    }
                    SearchEventPoll::Event(SearchEvent::Done { matches_found }) => {
                        if !cancelled {
                            note_matches_found(imp, matches_found);
                        }
                        done = true;
                        break;
                    }
                    SearchEventPoll::Disconnected => {
                        done = true;
                        break;
                    }
                    SearchEventPoll::Event(SearchEvent::BudgetReached { retained }) => {
                        if !cancelled {
                            budget_reached = Some(retained);
                        }
                    }
                    SearchEventPoll::Event(SearchEvent::BeyondBudget(found)) => {
                        if !cancelled {
                            note_matches_found(imp, found);
                        }
                    }
                    SearchEventPoll::Event(
                        SearchEvent::Progress(_) | SearchEvent::TraversalMetrics(_),
                    ) => {}
                    SearchEventPoll::Event(SearchEvent::Error(msg)) => {
                        if !cancelled {
                            imp.error_label.set_text(&msg);
                            imp.error_label.add_css_class("error");
                            imp.error_label.set_visible(true);
                            panel.refresh_accessibility_state();
                        }
                    }
                    SearchEventPoll::Event(SearchEvent::Incomplete(_reason)) => {
                        if !cancelled {
                            search_incomplete = true;
                            imp.count_label.set_text(
                                "Search incomplete — overlapping workspace paths reached the identity safety limit",
                            );
                            imp.count_label.add_css_class("warning");
                            panel.reveal_results_feedback();
                            panel.refresh_accessibility_state();
                        }
                    }
                    SearchEventPoll::Empty | SearchEventPoll::BudgetExhausted => break,
                }
            }
            if !cancelled && !turn_matches.is_empty() {
                if reveal_turn {
                    imp.runtime
                        .update_counters(|c| c.reveal_turn_events = items_this_tick);
                }
                apply_match_batch(&panel, turn_matches, traversal_plan.as_deref(), &folders);
            }
            if let Some(retained) = budget_reached
                && !imp.runtime.is_result_capped()
            {
                imp.runtime.set_result_capped_active();
                imp.count_label.add_css_class("warning");
                accessibility::announce_with_lane(
                    &*imp.count_label,
                    &policy::budget_reached_announcement(retained),
                    accessibility::AnnouncementLane::ProgressMilestone,
                );
            }
            #[cfg(feature = "test-utils")]
            if items_this_tick > 0 {
                imp.runtime
                    .event_turn_observations
                    .borrow_mut()
                    .push((items_this_tick, glib::monotonic_time() - turn_started_us));
            }

            let files_visited = progress_counter.load(Ordering::Relaxed);
            if !completion_notified && files_visited > imp.runtime.counters().last_progress_count {
                imp.runtime
                    .update_counters(|c| c.last_progress_count = files_visited);
                panel.emit_progress(SearchProgressUpdate::Progress {
                    files_searched: files_visited,
                });
            }

            let counters = imp.runtime.counters();
            let total = counters.total_matches;
            let files = counters.total_files;
            let result_capped = imp.runtime.is_result_capped();
            if !cancelled && total > 0 && !search_incomplete {
                let label = if result_capped {
                    policy::limited_count_label(
                        total as usize,
                        files as usize,
                        counters.matches_found,
                    )
                } else {
                    policy::count_label(total as usize, files as usize)
                };
                if imp.count_label.text() != label {
                    imp.count_label.set_text(&label);
                    panel.refresh_accessibility_state();
                }
            } else if !cancelled && !completion_notified && imp.runtime.is_searching() && total == 0
            {
                imp.count_label.set_text("Searching\u{2026}");
                panel.refresh_accessibility_state();
            }

            if done {
                if !cancelled && !completion_notified {
                    completion_notified = true;
                    {
                        let mut results = imp.runtime.results.borrow_mut();
                        let accepted = std::mem::take(&mut results.search_matches);
                        results.accepted_matches = Some(Arc::new(accepted));
                    }
                    imp.runtime.control.borrow_mut().phase =
                        SearchExecutionPhase::Completed { result_capped };
                    panel.refresh_accessibility_state();
                    let files_visited = progress_counter.load(Ordering::Relaxed);
                    let reported = imp.runtime.update_counters(|c| {
                        if files_visited > c.last_progress_count {
                            c.last_progress_count = files_visited;
                        }
                        c.last_progress_count
                    });
                    panel.emit_progress(SearchProgressUpdate::Done {
                        files_searched: reported,
                    });
                }
                if !cancelled && total == 0 && !search_incomplete {
                    imp.count_label.set_text("No results found");
                    panel.reveal_results_feedback();
                    panel.refresh_accessibility_state();
                }
                if !cancelled {
                    panel.update_replace_button_sensitivity();
                }

                if !cancelled && total > 0 && !panel.is_preview_mode() {
                    imp.save_button.set_visible(true);
                }

                // A limited search is not saved, as a capped one never was.
                if !cancelled && total > 0 && !result_capped {
                    persist_search_history(&panel, &history_spec);
                }

                if cancelled {
                    imp.runtime.control.borrow_mut().phase = SearchExecutionPhase::Idle;
                }
                imp.runtime.update_counters(|c| c.active_worker_groups = 0);
                let next = imp.runtime.control.borrow_mut().flight.finish(generation);
                if let Some(next) = next {
                    let same_folders =
                        imp.runtime.control.borrow().workspace_folders == next.request.folders;
                    if panel.current_query_spec() == next.request.spec && same_folders {
                        panel.spawn_search_request(next);
                    } else {
                        {
                            let mut control = imp.runtime.control.borrow_mut();
                            control.flight.finish(next.generation);
                            if matches!(control.phase, SearchExecutionPhase::Running { .. }) {
                                control.phase = SearchExecutionPhase::Idle;
                            }
                        }
                        panel.refresh_accessibility_state();
                    }
                } else {
                    {
                        let mut control = imp.runtime.control.borrow_mut();
                        if matches!(control.phase, SearchExecutionPhase::Running { .. }) {
                            control.phase = SearchExecutionPhase::Idle;
                        }
                    }
                    panel.refresh_accessibility_state();
                }

                return glib::ControlFlow::Break;
            }

            glib::ControlFlow::Continue
        });
    }

    /// Clear all results and reset state.
    pub(super) fn clear_results(&self, persistence: ClearResultsPersistence) {
        let imp = self.imp();
        if persistence.preserve_feedback {
            imp.results_feedback_revealer.set_reveal_child(true);
            imp.results_body_revealer
                .set_reveal_child(persistence.preserve_results_body);
        } else {
            self.hide_results_feedback();
        }
        let preview_release = self.take_active_preview_for_release();
        self.detach_visible_results();
        if let Some((outcome, checked_match_ids)) = preview_release {
            self.release_superseded_preview(Some(outcome), checked_match_ids);
        }
        imp.runtime.update_counters(|c| {
            c.total_matches = 0;
            c.total_files = 0;
            c.matches_found = 0;
            c.reveal_turn_events = 0;
            c.last_progress_count = 0;
        });
        imp.navigation.current_match_index.set(None);
        imp.count_label.set_text("");
        imp.count_label.remove_css_class("warning");
        imp.save_button.set_visible(false);
        imp.error_label.set_visible(false);
        imp.error_label.set_text("");
        imp.error_label.remove_css_class("error");
        self.invalidate_active_preview();
        self.reset_preview_to_idle();
        self.reset_replace_button_label_unless_running();
        self.update_replace_button_sensitivity();
        self.refresh_accessibility_state();
    }
}

/// Raise the running found count (never lower it: `BeyondBudget` is
/// best-effort and `Done` is final).
fn note_matches_found(imp: &super::imp::LushtextSearchPanel, found: usize) {
    imp.runtime.update_counters(|c| {
        if found > c.matches_found {
            c.matches_found = found;
        }
    });
}

/// The display text of a match line: at most 500 bytes, cut on a character
/// boundary with an ellipsis, and the match range clamped to it.
fn display_line(search_match: &SearchMatch) -> (String, u32, u32) {
    let truncated_len = (search_match.line_content.len() > 500)
        .then(|| search_match.line_content.floor_char_boundary(500));
    let content = truncated_len.map_or_else(
        || search_match.line_content.to_string(),
        |end| format!("{}…", &search_match.line_content[..end]),
    );
    let clamp_len = truncated_len.unwrap_or(content.len());
    let start = u32::try_from(search_match.match_range.start.min(clamp_len)).unwrap_or(u32::MAX);
    let end = u32::try_from(search_match.match_range.end.min(clamp_len)).unwrap_or(u32::MAX);
    (content, start, end)
}

/// One touched file's matches within a turn.
struct FileBatch {
    child_store: gtk4::gio::ListStore,
    header_item: SearchResultItem,
    items: Vec<SearchResultItem>,
}

/// Apply one turn's streamed matches to the grouped file model and the flat
/// navigation index: one splice per touched child store, one splice of new
/// file rows on the root store, then the new tail file rows expanded by
/// position (`bound-lists-by-budget-not-count` D4).
fn apply_match_batch(
    panel: &LushtextSearchPanel,
    matches: Vec<SearchMatch>,
    traversal_plan: Option<&WorkspaceSearchTraversalPlan>,
    workspace_folders: &[SharedPath],
) {
    let imp = panel.imp();
    let was_empty = imp.runtime.counters().total_matches == 0;
    let match_count = matches.len();
    let mut order: Vec<SharedPath> = Vec::new();
    let mut batches: HashMap<SharedPath, FileBatch> = HashMap::new();
    let mut new_files: Vec<(SharedPath, SearchResultItem)> = Vec::new();
    // (file, position in its child store) per match, for the match rows.
    let mut placements: Vec<(SharedPath, u32)> = Vec::with_capacity(match_count);
    {
        let mut results = imp.runtime.results.borrow_mut();
        let mut nav_maps = imp.navigation.maps.borrow_mut();
        let SearchResultCollections {
            file_groups: groups,
            search_matches: plain,
            ..
        } = &mut *results;
        let positions = &mut nav_maps.match_positions;
        for search_match in matches {
            let match_id =
                lushtext_model::workspace::content_search::SearchMatchId::from_index(plain.len());
            let search_match = search_match.with_id(match_id);
            let path = search_match.path.clone();
            let group = groups.entry(path.clone()).or_insert_with(|| {
                let display = traversal_plan
                    .and_then(|plan| {
                        plan.display_relative_path(search_match.traversal_root_index, &path)
                    })
                    .map_or_else(
                        || make_display_path(&path, workspace_folders),
                        |relative| relative.display().to_string(),
                    );
                let path_text = SharedStr::from(path.display().to_string());
                let header = SearchResultItem::new_file_shared(path_text, &display, 0);
                new_files.push((path.clone(), header.clone()));
                SearchFileGroup::new(header, gtk4::gio::ListStore::new::<SearchResultItem>())
            });
            let batch = batches.entry(path.clone()).or_insert_with(|| {
                order.push(path.clone());
                FileBatch {
                    child_store: group.child_store.clone(),
                    header_item: group.header_item.clone(),
                    items: Vec::new(),
                }
            });
            let (content, start, end) = display_line(&search_match);
            let line_number = search_match.line_number;
            let child_position = batch
                .child_store
                .n_items()
                .saturating_add(u32::try_from(batch.items.len()).unwrap_or(u32::MAX));
            batch.items.push(SearchResultItem::new_match_shared(
                batch.header_item.shared_file_path(),
                line_number,
                &content,
                start,
                end,
                match_id,
            ));
            positions.push(SearchMatchLocation::new(path.clone(), line_number));
            placements.push((path, child_position));
            plain.push(search_match);
        }
    }

    // GLib signals below can re-enter the panel, so no runtime borrow is held.
    let mut child_splices = 0;
    for path in &order {
        let Some(batch) = batches.remove(path) else {
            continue;
        };
        let start = batch.child_store.n_items();
        batch.child_store.splice(start, 0, &batch.items);
        child_splices += 1;
        let added = u32::try_from(batch.items.len()).unwrap_or(u32::MAX);
        batch
            .header_item
            .set_match_count(batch.header_item.match_count().saturating_add(added));
    }
    let mut root_splices = 0;
    let mut added_files = 0u32;
    if !new_files.is_empty() {
        let headers: Vec<SearchResultItem> =
            new_files.iter().map(|(_, header)| header.clone()).collect();
        let root = imp.runtime.root_store();
        root.splice(root.n_items(), 0, &headers);
        root_splices = 1;
        added_files = u32::try_from(headers.len()).unwrap_or(u32::MAX);
        // The new file rows are the collapsed tail of the flattened model:
        // expand them by position, without walking the model (A89).
        if let Some(model) = imp.results_list.model() {
            let new_rows = u32::try_from(new_files.len()).unwrap_or(u32::MAX);
            let mut position = model.n_items().saturating_sub(new_rows);
            let mut nav_maps = imp.navigation.maps.borrow_mut();
            for (path, _) in &new_files {
                let Some(row) = model.item(position).and_downcast::<gtk4::TreeListRow>() else {
                    break;
                };
                row.set_expanded(true);
                let children = row.children().map_or(0, |children| children.n_items());
                position = position.saturating_add(1).saturating_add(children);
                nav_maps.file_rows.insert(path.clone(), row);
            }
        }
    }
    if was_empty {
        panel.reveal_results_body();
    }
    {
        let mut nav_maps = imp.navigation.maps.borrow_mut();
        let mut resolved = Vec::with_capacity(placements.len());
        for (path, child_position) in placements {
            let match_row = nav_maps.file_rows.get(&path).and_then(|row| {
                if !row.is_expanded() {
                    row.set_expanded(true);
                }
                row.child_row(child_position)
            });
            resolved.push(match_row);
        }
        nav_maps.match_rows.extend(resolved);
    }
    imp.runtime.update_counters(|c| {
        c.total_files = c.total_files.saturating_add(added_files);
        c.total_matches = c
            .total_matches
            .saturating_add(u32::try_from(match_count).unwrap_or(u32::MAX));
        c.last_match_batch = (match_count, child_splices, root_splices);
    });
}

/// Persist the latest successful query into the recent-history file.
fn persist_search_history(panel: &LushtextSearchPanel, query_spec: &SearchQuerySpec) {
    if query_spec.query.is_empty() {
        return;
    }

    let mut entries = panel.imp().history.history_entries.borrow_mut();
    search_history::add_entry(
        &mut entries,
        SearchHistoryEntry::from_spec(query_spec.clone()),
    );
    let entries_clone = entries.clone();
    drop(entries);

    let data_dir = json_store::data_dir();
    gtk_lush_tasks::spawn_blocking_then(
        panel.clone(),
        move || search_history::save(&data_dir, &entries_clone),
        |_panel, result| {
            if let Err(e) = result {
                tracing::error!("Failed to save search history: {e}");
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn receive_one_turn(receiver: &crossbeam_channel::Receiver<SearchEvent>) -> (usize, bool) {
        let mut received = 0;
        let mut terminal = false;
        loop {
            match receive_search_event(receiver, &mut received, MAX_SEARCH_EVENTS_PER_TICK) {
                SearchEventPoll::Event(SearchEvent::Done { .. })
                | SearchEventPoll::Disconnected => {
                    terminal = true;
                    break;
                }
                SearchEventPoll::Event(_) => {}
                SearchEventPoll::Empty | SearchEventPoll::BudgetExhausted => break,
            }
        }
        (received, terminal)
    }

    #[test]
    fn progress_only_burst_stops_at_total_event_budget() {
        let (sender, receiver) = crossbeam_channel::unbounded();
        for index in 0..=MAX_SEARCH_EVENTS_PER_TICK {
            sender
                .send(SearchEvent::Progress(index))
                .expect("progress fixture receiver");
        }

        assert_eq!(
            receive_one_turn(&receiver),
            (MAX_SEARCH_EVENTS_PER_TICK, false)
        );
        assert_eq!(receive_one_turn(&receiver), (1, false));
    }

    #[test]
    fn mixed_non_match_events_share_one_budget() {
        let (sender, receiver) = crossbeam_channel::unbounded();
        let fixture_events = MAX_SEARCH_EVENTS_PER_TICK + 10;
        for index in 0..fixture_events {
            let event = match index % 3 {
                0 => SearchEvent::Progress(index),
                1 => SearchEvent::BudgetReached { retained: index },
                _ => SearchEvent::Error(format!("error-{index}")),
            };
            sender.send(event).expect("mixed fixture receiver");
        }

        assert_eq!(
            receive_one_turn(&receiver),
            (MAX_SEARCH_EVENTS_PER_TICK, false)
        );
        assert_eq!(receive_one_turn(&receiver), (10, false));
        eprintln!(
            "search-event-budget-evidence fixture_events={fixture_events} first_turn_events={MAX_SEARCH_EVENTS_PER_TICK} second_turn_events=10"
        );
    }

    #[test]
    fn done_is_charged_before_terminal_dispatch() {
        let (sender, receiver) = crossbeam_channel::unbounded();
        sender
            .send(SearchEvent::Progress(1))
            .expect("terminal fixture receiver");
        sender
            .send(SearchEvent::BudgetReached { retained: 1 })
            .expect("terminal fixture receiver");
        sender
            .send(SearchEvent::Done { matches_found: 2 })
            .expect("terminal fixture receiver");

        assert_eq!(receive_one_turn(&receiver), (3, true));
    }

    #[test]
    fn active_and_pending_requests_share_immutable_scope_snapshots() {
        use lushtext_model::workspace::content_search::ContentSearchOptions;
        use std::path::PathBuf;

        let shared =
            SharedPaths::from([PathBuf::from("/workspace/a"), PathBuf::from("/workspace/b")]);
        let changed = SharedPaths::from([PathBuf::from("/workspace/changed")]);
        let request = |query: &str, folders: SharedPaths| WorkspaceSearchRequest {
            spec: SearchQuerySpec {
                query: query.to_string(),
                options: ContentSearchOptions::default(),
            },
            folders,
        };

        let mut flight = policy::WorkspaceSearchFlight::default();
        let WorkspaceSearchSubmission::Start(active) =
            flight.submit(request("first", shared.clone()))
        else {
            panic!("first request should start");
        };
        flight.submit(request("latest", shared.clone()));
        let pending = flight
            .finish(active.generation)
            .expect("latest request should start");

        assert!(SharedPaths::ptr_eq(&active.request.folders, &shared));
        assert!(SharedPaths::ptr_eq(&pending.request.folders, &shared));
        assert!(!SharedPaths::ptr_eq(&pending.request.folders, &changed));
        assert_eq!(pending.request.folders.as_ref(), shared.as_ref());
    }
}
