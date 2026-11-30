// SPDX-License-Identifier: GPL-3.0-or-later

//! Bounded retirement of detached workspace-search result generations.
//!
//! Clearing, replacing, or closing results detaches a whole generation of GTK
//! rows, navigation caches, and streamed match data. Releasing that in one turn
//! would stall the main loop, so this module hands each detached generation to a
//! bounded idle disposer that releases at most
//! `SEARCH_RETIREMENT_ROWS_PER_SLICE` references per turn under the pure
//! [`SearchRetirementSliceBudget`] policy.
//!
//! Control inversion: [`LushtextSearchPanel::retire_detached_results`] returns
//! immediately after arming one `glib::idle_add_local` callback. Work resumes in
//! that callback, once per GTK turn, until the queue drains. The final turn is
//! also where latest-query backpressure is released: a query deferred because
//! two generations were still retiring restarts from there.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk4::prelude::*;
use gtk4::{self, glib};
use lushtext_model::values::{RetirementGeneration, SharedPath};
use lushtext_model::workspace::content_search::SearchQuerySpec;

use super::LushtextSearchPanel;
use super::item::SearchResultItem;
use super::policy::SearchRetirementSliceBudget;
use super::{SearchFileGroup, SearchMatchLocation};

/// Maximum GTK objects/cached rows released by one idle retirement turn.
///
/// Kind: cap; 250 rounded to the power of two 256 (`power-of-two-thresholds`
/// D8): a full retirement turn of 256 rows stays within `B_SETTLE_US`.
const SEARCH_RETIREMENT_ROWS_PER_SLICE: usize = 256;
/// Maximum detached generations retained before latest-query backpressure applies.
///
/// Kind: cap; a power of two, rounded down.
pub(super) const MAX_SEARCH_RETIREMENT_GENERATIONS: usize = 2;

/// Actual detached ownership held before or after one bounded retirement turn.
#[cfg(feature = "test-utils")]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SearchRetirementOwnership {
    pub root_rows: usize,
    pub file_groups: usize,
    pub child_rows: usize,
    pub cached_match_rows: usize,
    pub cached_file_rows: usize,
    pub accepted_snapshot_refs: usize,
    pub streamed_matches: usize,
    pub accepted_matches: usize,
    pub positions: usize,
}

#[cfg(feature = "test-utils")]
impl SearchRetirementOwnership {
    #[must_use]
    pub fn total(self) -> usize {
        self.root_rows
            .saturating_add(self.file_groups)
            .saturating_add(self.child_rows)
            .saturating_add(self.cached_match_rows)
            .saturating_add(self.cached_file_rows)
            .saturating_add(self.accepted_snapshot_refs)
            .saturating_add(self.streamed_matches)
            .saturating_add(self.accepted_matches)
            .saturating_add(self.positions)
    }

    fn released_to(self, after: Self) -> Self {
        Self {
            root_rows: self.root_rows.saturating_sub(after.root_rows),
            file_groups: self.file_groups.saturating_sub(after.file_groups),
            child_rows: self.child_rows.saturating_sub(after.child_rows),
            cached_match_rows: self
                .cached_match_rows
                .saturating_sub(after.cached_match_rows),
            cached_file_rows: self.cached_file_rows.saturating_sub(after.cached_file_rows),
            accepted_snapshot_refs: self
                .accepted_snapshot_refs
                .saturating_sub(after.accepted_snapshot_refs),
            streamed_matches: self.streamed_matches.saturating_sub(after.streamed_matches),
            accepted_matches: self.accepted_matches.saturating_sub(after.accepted_matches),
            positions: self.positions.saturating_sub(after.positions),
        }
    }
}

/// Compact evidence from one actual GTK retirement turn.
#[cfg(feature = "test-utils")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SearchRetirementSliceObservation {
    pub generation: RetirementGeneration,
    pub before: SearchRetirementOwnership,
    pub after: SearchRetirementOwnership,
    pub released: SearchRetirementOwnership,
    pub charged: usize,
    pub pending: bool,
    pub terminal_drain: bool,
    /// Wall time of the slice's release, in µs (`power-of-two-thresholds`
    /// task 5.4 times `SEARCH_RETIREMENT_ROWS_PER_SLICE` with it).
    pub duration_us: i64,
}

/// One detached result generation whose GTK-owned references are no longer visible.
struct RetiredSearchGtkState {
    generation: RetirementGeneration,
    root_store: gtk4::gio::ListStore,
    file_groups: BTreeMap<SharedPath, SearchFileGroup>,
    match_rows: Vec<Option<gtk4::TreeListRow>>,
    file_rows: BTreeMap<SharedPath, gtk4::TreeListRow>,
    search_matches: Vec<lushtext_model::workspace::content_search::SearchMatch>,
    accepted_matches: Option<Arc<Vec<lushtext_model::workspace::content_search::SearchMatch>>>,
    accepted_match_rows: Vec<lushtext_model::workspace::content_search::SearchMatch>,
    match_positions: Vec<SearchMatchLocation>,
}

impl RetiredSearchGtkState {
    fn retire_slice(&mut self, limit: usize) -> usize {
        let mut budget = SearchRetirementSliceBudget::new(limit);
        while !budget.exhausted() && self.root_store.n_items() > 0 {
            let count = u32::try_from(
                budget.take(usize::try_from(self.root_store.n_items()).unwrap_or(usize::MAX)),
            )
            .unwrap_or(u32::MAX);
            let start = self.root_store.n_items().saturating_sub(count);
            self.root_store
                .splice(start, count, &[] as &[SearchResultItem]);
        }
        while !budget.exhausted() {
            let Some((path, group)) = self.file_groups.pop_first() else {
                break;
            };
            let count = u32::try_from(
                budget.take(usize::try_from(group.child_store.n_items()).unwrap_or(usize::MAX)),
            )
            .unwrap_or(u32::MAX);
            if count > 0 {
                let start = group.child_store.n_items().saturating_sub(count);
                group
                    .child_store
                    .splice(start, count, &[] as &[SearchResultItem]);
            }
            if group.child_store.n_items() > 0 || budget.exhausted() {
                self.file_groups.insert(path, group);
                break;
            }
            let group_charged = budget.take_one();
            debug_assert!(group_charged);
        }
        let match_row_count = budget.take(self.match_rows.len());
        self.match_rows
            .truncate(self.match_rows.len().saturating_sub(match_row_count));
        while !budget.exhausted() && !self.file_rows.is_empty() {
            let row_charged = budget.take_one();
            debug_assert!(row_charged);
            let removed = self.file_rows.pop_first();
            debug_assert!(removed.is_some());
        }
        if !budget.exhausted()
            && self.accepted_matches.is_some()
            && budget.take_one()
            && let Some(accepted) = self.accepted_matches.take()
            && let Ok(rows) = Arc::try_unwrap(accepted)
        {
            self.accepted_match_rows = rows;
        }
        retire_vec_tail(&mut self.search_matches, &mut budget);
        retire_vec_tail(&mut self.accepted_match_rows, &mut budget);
        retire_vec_tail(&mut self.match_positions, &mut budget);
        budget.retired()
    }

    fn is_empty(&self) -> bool {
        self.root_store.n_items() == 0
            && self.file_groups.is_empty()
            && self.match_rows.is_empty()
            && self.file_rows.is_empty()
            && self.search_matches.is_empty()
            && self.accepted_matches.is_none()
            && self.accepted_match_rows.is_empty()
            && self.match_positions.is_empty()
    }

    #[cfg(feature = "test-utils")]
    fn ownership(&self) -> SearchRetirementOwnership {
        let accepted_snapshot_refs = usize::from(self.accepted_matches.is_some());
        let uniquely_owned_accepted = self.accepted_matches.as_ref().map_or(0, |accepted| {
            if Arc::strong_count(accepted) == 1 {
                accepted.len()
            } else {
                0
            }
        });
        SearchRetirementOwnership {
            root_rows: usize::try_from(self.root_store.n_items()).unwrap_or(usize::MAX),
            file_groups: self.file_groups.len(),
            child_rows: self.file_groups.values().fold(0usize, |total, group| {
                total.saturating_add(
                    usize::try_from(group.child_store.n_items()).unwrap_or(usize::MAX),
                )
            }),
            cached_match_rows: self.match_rows.len(),
            cached_file_rows: self.file_rows.len(),
            accepted_snapshot_refs,
            streamed_matches: self.search_matches.len(),
            accepted_matches: self
                .accepted_match_rows
                .len()
                .saturating_add(uniquely_owned_accepted),
            positions: self.match_positions.len(),
        }
    }
}

fn retire_vec_tail<T>(items: &mut Vec<T>, budget: &mut SearchRetirementSliceBudget) {
    let count = budget.take(items.len());
    items.truncate(items.len().saturating_sub(count));
}

/// Coalesced queue drained by one bounded idle callback.
pub(super) struct SearchRetirementSession {
    states: VecDeque<RetiredSearchGtkState>,
}

/// Phase of bounded detached-result disposal.
#[derive(Default)]
pub(super) enum SearchRetirementPhase {
    #[default]
    Idle,
    Retiring {
        session: SearchRetirementSession,
        idle_armed: bool,
        deferred_search: Option<SearchQuerySpec>,
    },
}

/// Scalar retirement high-water metrics and active generation.
#[derive(Clone, Copy, Default)]
pub(super) struct SearchRetirementMetrics {
    pub(super) generation: RetirementGeneration,
    pub(super) rows_per_slice_high_water: usize,
    pub(super) generations_high_water: usize,
}

/// State owned by `retirement` for bounded result-generation disposal.
#[derive(Default)]
pub(super) struct SearchRetirementState {
    pub(super) phase: RefCell<SearchRetirementPhase>,
    pub(super) metrics: Cell<SearchRetirementMetrics>,
    #[cfg(feature = "test-utils")]
    pub(super) observations: RefCell<Vec<SearchRetirementSliceObservation>>,
}

impl SearchRetirementState {
    pub(super) fn metrics(&self) -> SearchRetirementMetrics {
        self.metrics.get()
    }

    pub(super) fn update_metrics<R>(&self, f: impl FnOnce(&mut SearchRetirementMetrics) -> R) -> R {
        let mut metrics = self.metrics.get();
        let out = f(&mut metrics);
        self.metrics.set(metrics);
        out
    }
}

impl LushtextSearchPanel {
    /// Whether latest-query backpressure applies because detached generations
    /// are still being released.
    ///
    /// The third queue slot is reserved for the immediate close/clear escape
    /// path, so a new non-empty query defers at the second detached generation.
    pub(super) fn result_retirement_saturated(&self) -> bool {
        match &*self.imp().retirement.phase.borrow() {
            SearchRetirementPhase::Idle => false,
            SearchRetirementPhase::Retiring { session, .. } => {
                session.states.len() >= MAX_SEARCH_RETIREMENT_GENERATIONS
            }
        }
    }

    /// Retain the latest non-empty query while result retirement is saturated.
    pub(super) fn defer_search_during_retirement(&self, spec: SearchQuerySpec) {
        let mut phase = self.imp().retirement.phase.borrow_mut();
        if let SearchRetirementPhase::Retiring {
            deferred_search, ..
        } = &mut *phase
        {
            *deferred_search = Some(spec);
        }
    }

    /// Drop any deferred query kept behind retirement backpressure.
    pub(super) fn clear_deferred_search(&self) {
        let mut phase = self.imp().retirement.phase.borrow_mut();
        if let SearchRetirementPhase::Retiring {
            deferred_search, ..
        } = &mut *phase
        {
            *deferred_search = None;
        }
    }

    /// Whether a latest query is deferred by retirement backpressure.
    pub(super) fn deferred_search_pending(&self) -> bool {
        matches!(
            &*self.imp().retirement.phase.borrow(),
            SearchRetirementPhase::Retiring {
                deferred_search: Some(_),
                ..
            }
        )
    }

    /// Detach the visible result generation and hand it to the bounded disposer.
    ///
    /// Every reference the panel is about to stop showing — root rows, per-file
    /// child stores, navigation row caches, streamed matches, and the accepted
    /// snapshot — moves out of live state here, and a fresh empty model is
    /// installed before this returns, so the visible panel never observes a
    /// partially retired generation.
    pub(super) fn detach_visible_results(&self) {
        let imp = self.imp();
        let retirement_generation = imp.retirement.update_metrics(|metrics| {
            metrics.generation = metrics.generation.next();
            metrics.generation
        });
        let retired = {
            let mut results = imp.runtime.results.borrow_mut();
            let mut nav_maps = imp.navigation.maps.borrow_mut();
            let old_root = std::mem::replace(
                &mut results.root_store,
                gtk4::gio::ListStore::new::<SearchResultItem>(),
            );
            RetiredSearchGtkState {
                generation: retirement_generation,
                root_store: old_root,
                file_groups: std::mem::take(&mut results.file_groups),
                match_rows: std::mem::take(&mut nav_maps.match_rows),
                file_rows: std::mem::take(&mut nav_maps.file_rows),
                search_matches: std::mem::take(&mut results.search_matches),
                accepted_matches: results.accepted_matches.take(),
                accepted_match_rows: Vec::new(),
                match_positions: std::mem::take(&mut nav_maps.match_positions),
            }
        };
        let _ = imp.runtime.take_accepted_matches();
        imp.install_results_model();
        self.retire_detached_results(retired);
    }

    /// Coalesce detached generations behind one bounded GTK idle disposer.
    fn retire_detached_results(&self, state: RetiredSearchGtkState) {
        let imp = self.imp();
        let mut phase = imp.retirement.phase.borrow_mut();
        if !state.is_empty() {
            match &mut *phase {
                SearchRetirementPhase::Idle => {
                    let mut states = VecDeque::new();
                    states.push_back(state);
                    *phase = SearchRetirementPhase::Retiring {
                        session: SearchRetirementSession { states },
                        idle_armed: false,
                        deferred_search: None,
                    };
                }
                SearchRetirementPhase::Retiring { session, .. } => {
                    session.states.push_back(state);
                }
            }
            if let SearchRetirementPhase::Retiring { session, .. } = &*phase {
                let retained = session.states.len();
                debug_assert!(retained <= MAX_SEARCH_RETIREMENT_GENERATIONS + 1);
                imp.retirement.update_metrics(|metrics| {
                    metrics.generations_high_water = metrics.generations_high_water.max(retained);
                });
            }
        }
        let should_arm = match &mut *phase {
            SearchRetirementPhase::Idle => false,
            SearchRetirementPhase::Retiring { idle_armed, .. } => {
                !std::mem::replace(idle_armed, true)
            }
        };
        drop(phase);
        if !should_arm {
            return;
        }

        let panel_weak = self.downgrade();
        glib::idle_add_local(move || {
            let Some(panel) = panel_weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let imp = panel.imp();
            let mut phase = imp.retirement.phase.borrow_mut();
            let SearchRetirementPhase::Retiring {
                session,
                deferred_search,
                ..
            } = &mut *phase
            else {
                return glib::ControlFlow::Break;
            };
            let Some(state) = session.states.front_mut() else {
                *phase = SearchRetirementPhase::Idle;
                drop(phase);
                panel.refresh_accessibility_state();
                return glib::ControlFlow::Break;
            };
            debug_assert!(state.generation <= imp.retirement.metrics().generation);
            #[cfg(feature = "test-utils")]
            let before = state.ownership();
            #[cfg(feature = "test-utils")]
            let slice_started_us = glib::monotonic_time();
            let retired_rows = state.retire_slice(SEARCH_RETIREMENT_ROWS_PER_SLICE);
            #[cfg(feature = "test-utils")]
            let duration_us = glib::monotonic_time() - slice_started_us;
            #[cfg(feature = "test-utils")]
            {
                let after = state.ownership();
                let released = before.released_to(after);
                debug_assert_eq!(released.total(), retired_rows);
                imp.retirement
                    .observations
                    .borrow_mut()
                    .push(SearchRetirementSliceObservation {
                        generation: state.generation,
                        before,
                        after,
                        released,
                        charged: retired_rows,
                        pending: !state.is_empty(),
                        terminal_drain: state.is_empty(),
                        duration_us,
                    });
            }
            imp.retirement.update_metrics(|metrics| {
                metrics.rows_per_slice_high_water =
                    metrics.rows_per_slice_high_water.max(retired_rows);
            });
            if state.is_empty() {
                session.states.pop_front();
            }
            let resume_spec = if session.states.len() < MAX_SEARCH_RETIREMENT_GENERATIONS {
                deferred_search.take()
            } else {
                None
            };
            let control = if session.states.is_empty() {
                *phase = SearchRetirementPhase::Idle;
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            };
            drop(phase);
            if control == glib::ControlFlow::Break {
                panel.refresh_accessibility_state();
            }
            if let Some(spec) = resume_spec {
                panel.start_search(&spec);
            }
            control
        });
    }

    /// Whether detached-generation GTK references still await bounded disposal.
    pub(super) fn result_retirement_pending(&self) -> bool {
        matches!(
            &*self.imp().retirement.phase.borrow(),
            SearchRetirementPhase::Retiring { .. }
        )
    }

    /// Detached generations still queued behind the bounded disposer.
    pub(super) fn result_retirement_backlog(&self) -> usize {
        match &*self.imp().retirement.phase.borrow() {
            SearchRetirementPhase::Idle => 0,
            SearchRetirementPhase::Retiring { session, .. } => session.states.len(),
        }
    }
}
