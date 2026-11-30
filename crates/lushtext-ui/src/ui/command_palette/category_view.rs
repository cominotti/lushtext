// SPDX-License-Identifier: GPL-3.0-or-later

//! The command palette's category view (`drill-down-palette-categories`):
//! entering it from a "More" row or the automation action, leaving it one
//! level per Escape, Backspace on an empty query, the back button or a mode
//! change, and projecting a category ranking onto the lazy
//! `category_model::PaletteCategoryModel` with its title, notices and
//! announcements.
//!
//! # Role
//!
//! This module carries **no role**. It is a **called presentation surface** of
//! `WFR-COMMAND-PALETTE`: it projects the query flight's category branch onto
//! the palette's widgets, beside `imp`, which it extends. Every decision it
//! renders comes from `policy` (the wording, the notice, the selection on
//! leaving); the flight itself is `query_execution`'s. Named in that
//! workflow's matrix row.

use std::sync::Arc;

use gtk4::prelude::*;

use crate::ui::accessibility::{self, AnnouncementLane};
use lushtext_model::workspace::palette::PaletteCategory;
use lushtext_services::palette::CategoryRanking;

use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk4::glib;

use super::category_model::CategorySources;
use super::imp::LushtextCommandPalette;
use super::policy;
use super::query_execution::PaletteQueryRequest;

/// What one Escape the palette consumed did (`drill-down-palette-categories`
/// D5). The window latches every one, so its own Escape controller does not
/// act on the same key press.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteEscape {
    /// The category view was left; the palette stays open.
    LeftCategory,
    /// The grouped view was shown: the palette asks to be closed.
    CloseRequested,
}

impl super::LushtextCommandPalette {
    /// Register a callback for every Escape the palette consumes: leaving a
    /// category view, or a request to close the palette.
    pub fn connect_escape_consumed<F: Fn(PaletteEscape) + 'static>(&self, f: F) {
        self.imp().search.borrow_mut().escape_callback = Some(std::rc::Rc::new(f));
    }

    /// The category view shown, `None` for the grouped results.
    #[must_use]
    pub fn category(&self) -> Option<PaletteCategory> {
        self.imp().category_state.borrow().category
    }

    /// Open `category`'s view through the same path as its "More" row; a
    /// category the current mode does not show is refused (`false`).
    #[must_use]
    pub fn show_category(&self, category: PaletteCategory) -> bool {
        let imp = self.imp();
        if imp.category_state.borrow().category == Some(category) {
            return true;
        }
        // Refuse before leaving: a refused id changes nothing, also while
        // another category view is shown (review finding R1).
        if !category.belongs_to(imp.search.borrow().mode) {
            return false;
        }
        let _ = imp.leave_category_view();
        imp.category_state.borrow_mut().leaving_category = None;
        let shown = imp.enter_category(category);
        imp.search_entry.grab_focus();
        shown
    }

    /// Return to the grouped results with the query kept (Escape, Backspace
    /// on an empty query, the back button); `false` when none was shown.
    #[must_use]
    pub fn leave_category(&self) -> bool {
        self.imp().leave_category()
    }

    /// Record how the note source's byte ceilings cut it, for the note
    /// category views' notice: rows held, rows found, and whether found is a
    /// floor; `None` when nothing was cut.
    pub(crate) fn set_note_source_cut(&self, cut: Option<(usize, usize, bool)>) {
        self.imp().category_state.borrow_mut().note_source_cut = cut;
    }
}

impl LushtextCommandPalette {
    /// Escape in the query entry (`stop-search`, A97): leave the category
    /// view, else ask the window to close the palette. Either way the window
    /// is told, so it latches this Escape and its own controller does not act
    /// on the same key press (`drill-down-palette-categories` D5).
    pub(super) fn dismiss_one_level(&self) {
        let outcome = if self.leave_category() {
            PaletteEscape::LeftCategory
        } else {
            PaletteEscape::CloseRequested
        };
        let callback = self.search.borrow().escape_callback.clone();
        if let Some(callback) = callback {
            callback(outcome);
        }
    }

    /// Open `category`'s view: every result it matches, ranked as the grouped
    /// view ranks them. Refused (`false`) for a category the mode does not
    /// show.
    pub(super) fn enter_category(&self, category: PaletteCategory) -> bool {
        let mode = self.search.borrow().mode;
        if !category.belongs_to(mode) {
            return false;
        }
        let label = self.category_label(category);
        let entry_empty = self.search_entry.text().is_empty();
        // A retirement still running keeps its rows: this view's first
        // publish retargets them in place, which is cheaper than tearing
        // them down (`lighten-notes-browser-rows` D4). They belong to the
        // category last shown, so the list stays hidden until that publish.
        self.cancel_category_clear();
        {
            let mut state = self.category_state.borrow_mut();
            state.category = Some(category);
            state.leaving_category = None;
            state.published_query = None;
            state.matching = 0;
            state.limited = false;
            state.announced_notice = None;
            state.backspace.reset(entry_empty);
        }

        self.results_scroll.set_visible(false);
        self.no_results_label.set_visible(false);
        self.category_bar.set_visible(true);
        self.category_scroll
            .set_visible(self.category_model.is_empty());
        self.category_title_label.set_label(&label);
        self.category_notice_label.set_visible(false);
        accessibility::set_labelled_description(
            &*self.category_view,
            &policy::category_list_label(&label),
            "Every matching result in this category",
        );
        accessibility::announce_with_lane(
            &*self.category_view,
            &policy::category_entry_announcement(&label),
            AnnouncementLane::StatusUpdate,
        );
        {
            let mut state = self.category_state.borrow_mut();
            state.entry_announcements = state.entry_announcements.saturating_add(1);
        }
        self.restart_query();
        true
    }

    /// Return to the grouped view with the query kept, and start a grouped
    /// flight; the selection returns to the category's "More" row when the
    /// rows arrive. `false` when no category view is shown.
    pub(super) fn leave_category(&self) -> bool {
        if !self.leave_category_view() {
            return false;
        }
        self.restart_query();
        true
    }

    /// The widget half of leaving: no flight (a mode change restarts its own).
    pub(super) fn leave_category_view(&self) -> bool {
        {
            let mut state = self.category_state.borrow_mut();
            let Some(category) = state.category.take() else {
                return false;
            };
            state.leaving_category = Some(category);
            state.matching = 0;
            state.limited = false;
            state.announced_notice = None;
        }
        self.category_bar.set_visible(false);
        self.category_scroll.set_visible(false);
        self.results_scroll.set_visible(true);
        self.schedule_category_clear();
        self.refresh_accessibility_state();
        true
    }

    /// Retire the hidden category model's rows in slices, releasing its
    /// source snapshots when the list is empty
    /// (`lighten-notes-browser-rows` D4): removing the rows at once unbinds
    /// the about 205 the list realized (A1), which measured 4.7–11.2 ms inside
    /// the Escape dispatch (`drill-down-palette-categories` M6) and 8–12 ms in
    /// the one low-priority idle that replaced it. The list is hidden first,
    /// so it is unmapped and nothing it still holds is shown.
    fn schedule_category_clear(&self) {
        self.cancel_category_clear();
        let growth = self.category_state.borrow_mut().growth.take();
        drop(growth);
        let retirement = crate::ui::list_retirement::RowRetirement::start(
            Box::new(self.category_model.clone()),
            &self.category_view,
            Box::new(()),
            Box::new(|| {}),
        );
        self.category_state.borrow_mut().retirement = Some(retirement);
    }

    /// Stop a running retirement, keeping the rows it had not removed
    /// (entering again, disposal).
    pub(super) fn cancel_category_clear(&self) {
        let retirement = self.category_state.borrow_mut().retirement.take();
        drop(retirement);
    }

    /// Follow a publish: grow a staged first publish one step per frame, or
    /// stop a growth a later publish ended.
    fn track_category_growth(&self) {
        // A list with no frame clock (the palette not in a window) has no
        // frame to spare: list it all.
        if !self.category_view.is_realized() {
            self.category_model.finish_growth();
        }
        let growth = (self.category_model.growing_rows() > 0).then(|| {
            crate::ui::list_growth::RowGrowth::start(
                Box::new(self.category_model.clone()),
                &self.category_view,
            )
        });
        let previous = std::mem::replace(&mut self.category_state.borrow_mut().growth, growth);
        drop(previous);
    }

    /// List every ranked row a staged first publish has not listed yet.
    pub(super) fn finish_category_growth(&self) {
        if self.category_model.growing_rows() == 0 {
            return;
        }
        let growth = self.category_state.borrow_mut().growth.take();
        drop(growth);
        self.category_model.finish_growth();
    }

    /// The longest turn of the last category-row retirement, microseconds.
    pub(super) fn category_retirement_longest_turn_us(&self) -> u64 {
        self.category_state
            .borrow()
            .retirement
            .as_ref()
            .map_or(0, |retirement| retirement.evidence().longest_turn_us)
    }

    /// Whether the category view's rows are still being retired.
    pub(super) fn category_rows_retiring(&self) -> bool {
        self.category_state
            .borrow()
            .retirement
            .as_ref()
            .is_some_and(crate::ui::list_retirement::RowRetirement::is_retiring)
    }

    /// Whether the shown category view lists its own rows: false from
    /// entering it until its first publish, while the rows a cancelled
    /// retirement left (the category shown before) are still listed, hidden
    /// (`lighten-notes-browser-rows` D4). Until then the view has no rows to
    /// select, activate, count or announce.
    pub(super) fn category_rows_current(&self) -> bool {
        self.category_state.borrow().published_query.is_some()
    }

    /// The visible label of `category` in the current mode.
    fn category_label(&self, category: PaletteCategory) -> String {
        let mode = self.search.borrow().mode;
        let label = self.sources.borrow().workspace_group_label.clone();
        category.label(mode, &label).to_string()
    }

    /// Query stage 4's widget mutation for a category view: hand the ranked
    /// ordinals to the lazy model (its cost does not grow with them), set the
    /// title and notice, and select the first row.
    pub(super) fn publish_category_ranking(
        &self,
        ranking: CategoryRanking,
        request: &PaletteQueryRequest,
    ) {
        let Some(category) = self.category_state.borrow().category else {
            return;
        };
        let listed = ranking.ordinals.len();
        {
            let mut state = self.category_state.borrow_mut();
            state.matching = ranking.matching;
            state.limited = ranking.limited;
        }
        // Read the selection before publishing: a shrinking publish removes
        // the selected row and `GtkSingleSelection` forgets it.
        let selected_before = self
            .category_selection()
            .map(|selection| selection.selected())
            .filter(|position| *position != gtk4::INVALID_LIST_POSITION);
        self.category_model.publish(
            ranking.ordinals,
            category,
            CategorySources {
                index: Arc::clone(&request.index),
                open_tabs: Arc::clone(&request.open_tabs),
                note_entries: Arc::clone(&request.note_entries),
            },
        );
        self.category_scroll.set_visible(true);
        self.track_category_growth();
        let label = self.category_label(category);
        self.category_title_label
            .set_label(&policy::category_title(&label, ranking.matching));
        self.refresh_category_notice(category, listed, ranking.matching);
        self.no_results_label
            .set_visible(policy::no_results_visible(
                listed > 0,
                policy::QueryTextState::from_is_empty(request.query.is_empty()),
            ));
        let same_query = {
            let mut state = self.category_state.borrow_mut();
            let same = state.published_query.as_deref() == Some(&*request.query);
            state.published_query = Some(request.query.to_string());
            same
        };
        if let Some(selection) = self.category_selection() {
            let selected = selected_before;
            let length = u32::try_from(listed).unwrap_or(u32::MAX);
            if let Some((position, scroll)) =
                policy::category_publish_selection(same_query, selected, length)
            {
                if position >= self.category_model.len() {
                    self.finish_category_growth();
                }
                selection.set_selected(position);
                if scroll {
                    self.category_view
                        .scroll_to(position, gtk4::ListScrollFlags::NONE, None);
                }
            }
        }
        self.refresh_accessibility_state();
    }

    /// Show the budget notice, else a note category's note-source notice;
    /// announce it once per change.
    fn refresh_category_notice(&self, category: PaletteCategory, listed: usize, matching: usize) {
        let note_source_cut = self.category_state.borrow().note_source_cut;
        let notice = policy::category_budget_notice(listed, matching).or_else(|| {
            matches!(category, PaletteCategory::Note(_))
                .then_some(note_source_cut)
                .flatten()
                .map(|(held, found, lower)| policy::note_source_notice(held, found, lower))
        });
        self.category_notice_label.set_visible(notice.is_some());
        self.category_notice_label
            .set_label(notice.as_deref().unwrap_or_default());
        let should_announce =
            notice.is_some() && self.category_state.borrow().announced_notice != notice;
        if should_announce {
            if let Some(text) = notice.as_deref() {
                accessibility::announce_with_lane(
                    &*self.category_notice_label,
                    text,
                    AnnouncementLane::StatusUpdate,
                );
            }
            let mut state = self.category_state.borrow_mut();
            state.notice_announcements = state.notice_announcements.saturating_add(1);
        }
        self.category_state.borrow_mut().announced_notice = notice;
    }
}
