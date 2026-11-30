// SPDX-License-Identifier: GPL-3.0-or-later

//! Single-flight execution of the palette's query stage order.
//!
//! Named `query_execution` rather than `execution` because the palette owns two
//! ordered stage orders and both need an `execution` module; the stage-order
//! qualifier keeps each role name accurate without widening the bounded set (see
//! `openspec/specs/gtk-adapter-module-boundaries/spec.md`).
//!
//! This module owns the query flight: it snapshots the query plus its four
//! shared sources into one compact request, submits that request to the
//! one-active/one-latest coordinator, spawns the fuzzy-search worker (the
//! grouped search, or the category search when a category view is shown,
//! `drill-down-palette-categories` D4), and arbitrates the completion: it
//! publishes only when the generation is current **and** the request's
//! category is still the one shown.
//!
//! Control inversion: [`LushtextCommandPalette::start_query_flight`] returns as
//! soon as the worker is spawned. Control resumes in the `spawn_blocking_then`
//! completion closure below, which asks the coordinator whether this generation
//! is still current before publishing anything. A completion that finds a
//! retained latest request starts that request **from inside the completion**
//! rather than returning to the facade, so the chain can run several
//! generations deep without the facade being re-entered.

use std::sync::Arc;

use glib::subclass::prelude::{ObjectSubclassExt, ObjectSubclassIsExt};
use gtk4::glib;
use gtk4::prelude::*;

use crate::ui::plain_disposal::DisposalOwned;
use lushtext_model::values::{FlightGeneration, SharedStr};
use lushtext_model::workspace::palette::{
    PaletteCategory, PaletteFileEntry, PaletteNoteEntry, PaletteSearchRow, SearchMode,
};
use lushtext_services::palette::{
    self, CategoryRanking, CategorySearchInput, FileIndex, GroupedSearchInput,
    PaletteSearchCancellation, PaletteSearchOutcome, category_search, grouped_search,
};

use super::LushtextCommandPalette;
use super::policy;

/// One compact query plus the shared source snapshots retained by the latest slot.
///
/// Every field is shared by reference count (`SharedStr` or `Arc`), so a
/// superseded request keeps sources alive without copying an index, a note
/// body, or a tab list.
pub(super) struct PaletteQueryRequest {
    pub query: SharedStr,
    pub mode: SearchMode,
    pub index: Arc<DisposalOwned<FileIndex>>,
    pub open_tabs: Arc<[PaletteFileEntry]>,
    pub note_entries: Arc<DisposalOwned<Box<[PaletteNoteEntry]>>>,
    pub workspace_group_label: SharedStr,
    /// The category view shown when the request was captured, `None` for the
    /// grouped view.
    pub category: Option<PaletteCategory>,
}

/// What one flight computed: grouped rows, or one category ranked whole.
pub(super) enum PaletteQueryResult {
    Grouped(Vec<PaletteSearchRow>),
    Category(CategoryRanking),
}

/// Run one palette search on the worker thread.
fn search_palette_sources(
    request: &PaletteQueryRequest,
    cancellation: &PaletteSearchCancellation,
) -> PaletteSearchOutcome<PaletteQueryResult> {
    #[cfg(feature = "test-utils")]
    super::test_policy::delay_search_worker();
    if let Some(category) = request.category {
        return category_search(
            CategorySearchInput {
                index: request.index.as_ref(),
                open_tabs: &request.open_tabs,
                note_entries: request.note_entries.as_ref(),
                category,
                query: &request.query,
                row_limit: category_row_limit(),
            },
            cancellation,
        )
        .map(PaletteQueryResult::Category);
    }
    grouped_search(
        GroupedSearchInput {
            index: request.index.as_ref(),
            open_tabs: &request.open_tabs,
            note_entries: request.note_entries.as_ref(),
            workspace_group_label: &request.workspace_group_label,
            query: &request.query,
            mode: request.mode,
            max_per_source: max_results_per_source(),
        },
        cancellation,
    )
    .map(PaletteQueryResult::Grouped)
}

/// The category view's row limit: the retained-byte budget's, or a test
/// override.
fn category_row_limit() -> usize {
    #[cfg(feature = "test-utils")]
    if let Some(limit) = super::test_policy::category_row_limit_override() {
        return limit;
    }
    policy::category_row_limit()
}

/// The grouped view's per-group cap, or a test override that forces "More"
/// rows on small sources.
fn max_results_per_source() -> usize {
    #[cfg(feature = "test-utils")]
    if let Some(limit) = super::test_policy::results_per_source_override() {
        return limit;
    }
    policy::MAX_RESULTS_PER_SOURCE
}

impl LushtextCommandPalette {
    /// Query stages 1 and 2: capture the query with its sources and admit one flight.
    ///
    /// Advances the search debounce so a pending debounced query from an earlier
    /// keystroke cannot re-fire behind this one. The coordinator either starts
    /// the request or retains it as the single replaceable latest request.
    pub(super) fn start_query_flight(&self, query: String) {
        let imp = self.imp();
        let _ = imp.search_debounce.advance();
        let request = {
            let sources = imp.sources.borrow();
            let category = imp.category_state.borrow().category;
            let mode = imp.search.borrow().mode;
            PaletteQueryRequest {
                query: SharedStr::from(query),
                mode,
                index: Arc::clone(&sources.file_index),
                open_tabs: Arc::clone(&sources.open_tabs),
                note_entries: Arc::clone(&sources.note_entries),
                workspace_group_label: SharedStr::from(sources.workspace_group_label.as_str()),
                category,
            }
        };
        let start = imp.search.borrow_mut().search_flight.submit(request);
        if let Some(start) = start {
            self.dispatch_query_worker(start);
        }
        self.refresh_searching_state();
    }

    /// Query stage 3: hand one admitted request to the worker lane.
    fn dispatch_query_worker(&self, start: palette::PaletteSearchStart<PaletteQueryRequest>) {
        let generation = start.generation;
        let cancellation = start.cancellation;
        let request = start.request;
        gtk_lush_tasks::spawn_blocking_then(
            self.clone(),
            move || {
                let outcome = search_palette_sources(&request, &cancellation);
                (outcome, request)
            },
            move |palette, (outcome, request)| {
                palette.settle_query_flight(generation, outcome, &request);
            },
        );
    }

    /// Query stage 4: arbitrate one worker completion, publish, and chain the latest request.
    ///
    /// This is where control resumes after the worker inversion. The
    /// coordinator's `is_current` is the query seam's freshness check — it owns
    /// the generation, so no separate ticket value exists on this side. The
    /// request's category is checked beside it: a category entered or left
    /// while the worker ran publishes nothing.
    fn settle_query_flight(
        &self,
        generation: FlightGeneration,
        outcome: PaletteSearchOutcome<PaletteQueryResult>,
        request: &PaletteQueryRequest,
    ) {
        let imp = self.imp();
        let (is_current, next) = {
            let mut search = imp.search.borrow_mut();
            let is_current = search.search_flight.is_current(generation);
            let next = search.search_flight.finish(generation);
            (is_current, next)
        };

        let is_current = is_current && request.category == imp.category_state.borrow().category;
        match outcome {
            PaletteSearchOutcome::Complete {
                value: PaletteQueryResult::Grouped(rows),
                ..
            } if is_current => {
                imp.publish_search_rows(rows, &request.query);
            }
            PaletteSearchOutcome::Complete {
                value: PaletteQueryResult::Category(ranking),
                ..
            } if is_current => {
                imp.publish_category_ranking(ranking, request);
            }
            PaletteSearchOutcome::Cancelled { metrics } => {
                #[cfg(feature = "test-utils")]
                {
                    let mut search = imp.search.borrow_mut();
                    search.observed_search_cancellations =
                        search.observed_search_cancellations.saturating_add(1);
                    search.last_cancelled_search_examined = metrics.candidates_examined;
                }
                #[cfg(not(feature = "test-utils"))]
                let _ = metrics;
            }
            // A stale completion publishes nothing.
            PaletteSearchOutcome::Complete { .. } => {}
        }

        if let Some(next) = next {
            self.dispatch_query_worker(next);
        }
        self.refresh_searching_state();
    }

    /// Actuation seam: restart the query flight with an explicit query text.
    ///
    /// Widget tests need to drive query stage 1 with a query that is *not* the
    /// search entry's text, which no production entry point does — the public
    /// `set_query` writes the entry, and writing it makes `GtkSearchEntry` run
    /// its own `search-changed` timer and start a second flight. This is
    /// therefore an actuation seam in the programme's retained/deferred
    /// category, not an inspection accessor: see
    /// `docs/next/workflow-readability.md`, "Actuation test seams".
    #[cfg(feature = "test-utils")]
    pub fn restart_query_for_test(&self, query: &str) {
        self.start_query_flight(query.to_string());
    }

    /// Discard visible query intent and cancel the active generation.
    pub(super) fn abandon_query_flight(&self) {
        let imp = self.imp();
        let _ = imp.search_debounce.advance();
        let mut search = imp.search.borrow_mut();
        search.search_flight.invalidate();
        search.searching = false;
    }

    /// Recompute whether the visible palette still owns query work.
    pub(super) fn refresh_searching_state(&self) {
        let imp = self.imp();
        {
            let mut search = imp.search.borrow_mut();
            search.searching = search.palette_open && search.search_flight.has_work();
        }
        imp.refresh_accessibility_state();
    }
}

impl super::imp::LushtextCommandPalette {
    /// Restart the query flight from the currently visible entry text.
    ///
    /// Query stage 1 for every adapter-owned entry point: the mode dropdown,
    /// Tab and Shift+Tab cycling, and source installation.
    pub(super) fn restart_query(&self) {
        self.obj()
            .start_query_flight(self.search_entry.text().to_string());
    }

    /// Replace the open file-backed tab source and repaint if the palette is open.
    pub(super) fn install_open_tabs(&self, open_tabs: Vec<PaletteFileEntry>) {
        self.sources.borrow_mut().open_tabs = Arc::from(open_tabs);
        self.restart_query_if_open();
    }

    /// Replace the cached note rows and repaint if a note-showing mode is active.
    pub(super) fn install_note_entries(
        &self,
        note_entries: DisposalOwned<Box<[PaletteNoteEntry]>>,
    ) {
        let note_entries = note_entries.into_retained_current();
        let previous = std::mem::replace(
            &mut self.sources.borrow_mut().note_entries,
            Arc::new(note_entries),
        );
        drop(previous);
        let (palette_open, mode) = {
            let search = self.search.borrow();
            (search.palette_open, search.mode)
        };
        if palette_open && matches!(mode, SearchMode::All | SearchMode::Notes) {
            self.restart_query();
        }
    }

    /// Replace the workspace group label and repaint if it actually changed.
    pub(super) fn install_workspace_group_label(&self, label: String) {
        {
            let mut sources = self.sources.borrow_mut();
            if sources.workspace_group_label == label {
                return;
            }
            sources.workspace_group_label = label;
        }
        self.restart_query_if_open();
    }

    /// Replace every window-owned source in one turn.
    pub(super) fn install_sources(
        &self,
        open_tabs: Vec<PaletteFileEntry>,
        workspace_group_label: &str,
    ) {
        {
            let mut sources = self.sources.borrow_mut();
            sources.open_tabs = Arc::from(open_tabs);
            sources.workspace_group_label = workspace_group_label.to_string();
        }
        self.restart_query_if_open();
    }

    /// Restart the query only while the palette is showing results.
    pub(super) fn restart_query_if_open(&self) {
        if self.search.borrow().palette_open {
            self.restart_query();
        }
    }
}
