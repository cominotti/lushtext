// SPDX-License-Identifier: GPL-3.0-or-later

//! Dynamic end-of-document overscroll for one editor tab.
//!
//! This workflow stays in the editor-page adapter layer because it reacts to
//! GTK allocation and updates the live `GtkSourceView` margin that
//! `GtkSourceMap` mirrors. Keeping it separate from `imp.rs` makes the "extra
//! tail room near EOF" behavior easier to reason about without mixing it into
//! template wiring or minimap marker logic.

use std::cell::{Cell, RefCell};

use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk_lush_signals::SignalBag;
use gtk_lush_viewport::{RestPause, RestState, ViewportAxis, ViewportObserver};
use gtk4::prelude::*;
use lushtext_model::values::OverscrollGeneration;

use super::LushtextEditorPage;

/// Scalar tracking state for dynamic EOF overscroll and reflow scroll detection.
#[derive(Clone, Copy, Default)]
pub struct OverscrollTracking {
    pub update_generation: OverscrollGeneration,
    pub vertical_value_at_bounds_change: f64,
    pub vertical_bounds_changed_value: Option<f64>,
    pub vertical_direct_value_set: Option<f64>,
    pub vertical_last_value_changed: Option<f64>,
    pub reflow_scrolled: bool,
}

/// Coalesced end-of-document overscroll updates for one editor tab.
#[derive(Default)]
pub struct OverscrollState {
    pub tracking: Cell<OverscrollTracking>,
    pub observer: RefCell<Option<ViewportObserver>>,
    pub rest_state: RestState,
    pub reflow_pause: RefCell<Option<RestPause>>,
    pub scroll_source_signals: SignalBag,
}

impl OverscrollState {
    pub fn update_tracking(&self, f: impl FnOnce(&mut OverscrollTracking)) {
        let mut tracking = self.tracking.get();
        f(&mut tracking);
        self.tracking.set(tracking);
    }
}

/// Smallest bottom margin kept even before the view has a useful visible rect.
///
/// The UI template starts with 6px of breathing room, so overscroll updates
/// should never collapse below that baseline while the page is being realized.
const MIN_EDITOR_BOTTOM_MARGIN: i32 = 6;
/// Fraction of the visible editor height reserved as EOF overscroll tail room.
///
/// GNOME Text Editor uses 75% of the current visible rect, which leaves enough
/// blank space for the last lines and minimap slider to keep traveling near EOF
/// without making the document feel detached from the viewport.
const EOF_OVERSCROLL_FACTOR: f64 = 0.75;

fn overscroll_margin_from_visible_height(visible_height: i32) -> i32 {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "GTK visible rect heights are non-negative i32 values, and the 75% overscroll target intentionally rounds back into the same pixel domain"
    )]
    let overscroll = (f64::from(visible_height) * EOF_OVERSCROLL_FACTOR).round() as i32;
    overscroll.max(MIN_EDITOR_BOTTOM_MARGIN)
}

/// The bottom margin a viewport change leaves on the view.
///
/// `bottom-margin` is a default-style property, so every change makes
/// GtkTextView lay out the whole document again (A37). On a dense document
/// that is a train of validation dispatches of about 18 ms each, for every
/// inline alert, search bar or bottom sheet that shortens the view for a
/// moment (measured after an 11 MiB local-history restore, whose "Restored"
/// alert did exactly that). So a dense document keeps its larger margin while
/// the view is shorter, as long as the margin still fits in the view: the
/// tail room is then a little more than 75% of the view, and the view
/// regaining its height finds the margin already right. It still shrinks when
/// the view becomes shorter than the margin, and grows like any document's.
fn bottom_margin_after_viewport_change(
    current: i32,
    desired: i32,
    visible_height: i32,
    dense: bool,
) -> i32 {
    if dense && desired < current && current <= visible_height {
        current
    } else {
        desired
    }
}

impl LushtextEditorPage {
    /// Observe the editor viewport through its scroll adjustments.
    ///
    /// `LushtextEditorPage` is a `GtkBox` subclass, and GTK4 never calls the
    /// `size_allocate` vfunc on widgets whose class installs a layout manager,
    /// so an allocation override on the page is silently dead code. The text
    /// view's adjustments are the reliable public signal: GtkTextView updates
    /// their page size on every allocation, including each frame of the
    /// sidebar show/hide animation, so width and height reflow can be detected
    /// without touching private GTK layout machinery.
    pub(crate) fn setup_allocation_reflow_observers(&self) {
        let source_view = self.source_view();
        let Some(hadjustment) = source_view.hadjustment() else {
            return;
        };
        let Some(vadjustment) = source_view.vadjustment() else {
            return;
        };

        let overscroll = &self.imp().overscroll;
        let _ = overscroll
            .rest_state
            .record_adjustment(ViewportAxis::Horizontal, &hadjustment);
        let _ = overscroll
            .rest_state
            .record_adjustment(ViewportAxis::Vertical, &vadjustment);

        // Adjustment signals are GObject observer callbacks; weak refs keep
        // them from retaining an editor after its tab has been closed.
        let editor_weak = self.downgrade();
        let bounds_editor_weak = editor_weak.clone();
        let observer = ViewportObserver::new(
            &hadjustment,
            &vadjustment,
            move |change| {
                if let Some(editor) = bounds_editor_weak.upgrade() {
                    editor.on_viewport_bounds_changed(change.axis());
                }
            },
            move |change| {
                if let Some(editor) = editor_weak.upgrade() {
                    // During settle this is a no-op; during reveal warmup it
                    // drops the cover before recording the new rest state.
                    editor.reveal_minimap_reflow_freeze_for_user_scroll();
                    if change.axis() == ViewportAxis::Vertical {
                        let current_value = change.adjustment().value();
                        let mut bounds_driven = false;
                        editor.imp().overscroll.update_tracking(|t| {
                            t.vertical_direct_value_set = None;
                            t.vertical_last_value_changed = Some(current_value);
                            bounds_driven = t
                                .vertical_bounds_changed_value
                                .take()
                                .is_some_and(|recorded| (current_value - recorded).abs() <= 1e-6);
                        });
                        editor.snap_minimap_viewport_indicator_for_scroll(bounds_driven);
                    }
                    editor.note_scroll_during_reflow(change.axis(), change.adjustment());
                    editor.record_viewport_rest_state(change.axis(), change.adjustment());
                }
            },
        );
        *overscroll.observer.borrow_mut() = Some(observer);

        // Every vertical bounds change, not only page-size ones: the value it
        // carries is the one a reallocation set (ledger A112).
        overscroll.update_tracking(|t| t.vertical_value_at_bounds_change = vadjustment.value());
        let editor_weak = self.downgrade();
        let handler_id = vadjustment.connect_changed(move |adjustment| {
            if let Some(editor) = editor_weak.upgrade() {
                let value = adjustment.value();
                editor.imp().overscroll.update_tracking(|t| {
                    t.vertical_value_at_bounds_change = value;
                    if t.vertical_direct_value_set
                        .is_none_or(|direct| (value - direct).abs() > 1e-6)
                    {
                        t.vertical_bounds_changed_value = Some(value);
                    }
                });
            }
        });
        overscroll
            .scroll_source_signals
            .track(&vadjustment, handler_id);

        let notify_weak = self.downgrade();
        let notify_id = vadjustment.connect_value_notify(move |adjustment| {
            if let Some(editor) = notify_weak.upgrade() {
                let value = adjustment.value();
                editor.imp().overscroll.update_tracking(|t| {
                    if t.vertical_last_value_changed
                        .is_none_or(|prev| (value - prev).abs() > 1e-6)
                    {
                        t.vertical_direct_value_set = Some(value);
                        t.vertical_bounds_changed_value = None;
                    }
                });
            }
        });
        overscroll
            .scroll_source_signals
            .track(&vadjustment, notify_id);
    }

    /// Track whether the user-visible scroll position rests at the start edge.
    ///
    /// Reflow bursts are excluded because GTK can transiently preserve or
    /// clamp adjustment values while reallocating; only changes outside a
    /// burst represent intentional scrolling. The rest state is what the
    /// settle repair consults to decide whether edge anchors may be restored.
    fn record_viewport_rest_state(&self, axis: ViewportAxis, adjustment: &gtk4::Adjustment) {
        let _ = self
            .imp()
            .overscroll
            .rest_state
            .record_adjustment(axis, adjustment);
    }

    /// Remember that the view scrolled vertically during a pending reflow
    /// burst.
    ///
    /// The burst pauses the rest state, so the settle cannot learn about the
    /// scroll from it. The test is decided at the adjustment, so it covers
    /// every scroll source alike (the user, the application, GTK's own
    /// `scroll_to_mark` and keyboard navigation): a reallocation moves the
    /// value only together with a bounds change, whose `changed` emission
    /// already carries the new value (ledger A112); a value that differs from
    /// it moved on its own.
    fn note_scroll_during_reflow(&self, axis: ViewportAxis, adjustment: &gtk4::Adjustment) {
        let overscroll = &self.imp().overscroll;
        if axis == ViewportAxis::Vertical
            && overscroll.rest_state.is_paused()
            && (adjustment.value() - overscroll.tracking.get().vertical_value_at_bounds_change)
                .abs()
                > 0.5
        {
            overscroll.update_tracking(|t| t.reflow_scrolled = true);
        }
    }

    /// React to a viewport size change reported by a scroll adjustment.
    ///
    /// This is the working replacement for the page-level allocation hook:
    /// width changes open or extend a minimap reflow burst and re-anchor the
    /// left edge, height changes re-anchor the top edge, and either kind
    /// refreshes the EOF overscroll and Focus Mode width-derived chrome.
    fn on_viewport_bounds_changed(&self, axis: ViewportAxis) {
        let overscroll = &self.imp().overscroll;

        self.schedule_dynamic_overscroll_update();
        match axis {
            ViewportAxis::Horizontal => {
                self.schedule_minimap_reflow_settle();
                if overscroll.rest_state.at_lower(ViewportAxis::Horizontal) {
                    self.schedule_left_edge_horizontal_scroll_clamp();
                }
            }
            ViewportAxis::Vertical => {
                self.note_minimap_height_reflow();
                if overscroll.rest_state.at_lower(ViewportAxis::Vertical) {
                    self.schedule_top_edge_vertical_scroll_clamp();
                }
            }
        }
        self.refresh_focus_mode_readable_column();
        self.queue_focus_mode_text_origin_guide_draw();
    }

    /// Restore the left text edge after passive width-only layout changes.
    ///
    /// GTK may preserve the previous horizontal adjustment while the editor is
    /// being narrowed. When the user was already at the left edge, that
    /// preservation turns into a stale right-biased viewport, so clamp after the
    /// new allocation settles.
    ///
    /// As for the vertical clamp, a value that moved between the resize and
    /// the idle is the user's (or a scroll the app made) and is kept.
    pub(crate) fn schedule_left_edge_horizontal_scroll_clamp(&self) {
        let Some(scheduled_value) = self.source_view().hadjustment().map(|adj| adj.value()) else {
            return;
        };
        let editor_weak = self.downgrade();
        glib::idle_add_local_once(move || {
            let Some(editor) = editor_weak.upgrade() else {
                return;
            };
            let Some(adjustment) = editor.source_view().hadjustment() else {
                return;
            };
            if (adjustment.value() - scheduled_value).abs() > 0.5 {
                return;
            }
            let lower = adjustment.lower();
            if (adjustment.value() - lower).abs() > 0.5 {
                adjustment.set_value(lower);
                editor.schedule_minimap_refresh();
            }
        });
    }

    /// Restore the top text edge after passive height-only layout changes.
    ///
    /// `AdwBottomSheet` overlays can shorten the visible editor without changing
    /// the document. When the user was already at the first line, GTK's preserved
    /// vertical adjustment should not leave line one clipped under the chrome.
    ///
    /// The clamp only undoes the value GTK preserved at the resize: if the
    /// value moved between the resize and the idle (a scroll, or a reattached
    /// view scrolling itself to its kept line, which also holds that line
    /// while it lays out), the user is no longer at the top and the clamp
    /// stands down. Clamping regardless sent a reattached tab back to line 0
    /// when the reattach's first, tiny allocation was read as "at the top"
    /// (`bound-notes-browser-by-budget`, found as a flaky widget test).
    pub(crate) fn schedule_top_edge_vertical_scroll_clamp(&self) {
        let Some(scheduled_value) = self.source_view().vadjustment().map(|adj| adj.value()) else {
            return;
        };
        let editor_weak = self.downgrade();
        glib::idle_add_local_once(move || {
            let Some(editor) = editor_weak.upgrade() else {
                return;
            };
            let Some(adjustment) = editor.source_view().vadjustment() else {
                return;
            };
            if editor.holds_top_line() || (adjustment.value() - scheduled_value).abs() > 0.5 {
                return;
            }
            let lower = adjustment.lower();
            if (adjustment.value() - lower).abs() > 0.5 {
                adjustment.set_value(lower);
                editor.schedule_minimap_refresh();
            }
        });
    }

    /// Coalesce repeated size allocations into one idle overscroll refresh.
    ///
    /// `bottom-margin` is a default-style property: changing it invalidates
    /// every line (A37). On a dense document (`batch_exceeds_slice`) that
    /// revalidation can exceed the settle budget, so its resize-driven update
    /// runs at `G_PRIORITY_LOW`, after input and validation; the install
    /// already set the margin before its first slice
    /// ([`Self::set_overscroll_before_install`], `bound-post-open-settle`
    /// D6.2, the S7 fallback, ledger A73). Every other document keeps the
    /// default-priority idle.
    pub(crate) fn schedule_dynamic_overscroll_update(&self) {
        let generation = {
            let mut generation = self.imp().overscroll.tracking.get().update_generation;
            generation = generation.next();
            self.imp()
                .overscroll
                .update_tracking(|t| t.update_generation = generation);
            generation
        };

        let priority = if self.is_dense_document() {
            glib::Priority::LOW
        } else {
            glib::Priority::DEFAULT_IDLE
        };
        let editor_weak = self.downgrade();
        glib::idle_add_local_full(priority, move || {
            if let Some(editor) = editor_weak.upgrade()
                && editor.imp().overscroll.tracking.get().update_generation == generation
            {
                editor.refresh_dynamic_overscroll();
            }
            glib::ControlFlow::Break
        });
    }

    /// Set the end-of-document overscroll before a dense install's first
    /// insert, while the buffer holds no line to invalidate (the S7 fallback:
    /// the margin is fixed at install, ledger A73).
    pub(crate) fn set_overscroll_before_install(&self) {
        self.apply_dynamic_overscroll(false);
    }

    /// Recompute the editor's bottom margin from the current visible rect.
    ///
    /// This mirrors GNOME Text Editor's approach: keep extra blank tail space
    /// after the last line so both the main editor and the bound source map
    /// retain usable travel near EOF.
    pub(crate) fn refresh_dynamic_overscroll(&self) {
        self.apply_dynamic_overscroll(self.is_dense_document());
    }

    /// Set the bottom margin from the visible rect; `retain_larger` keeps a
    /// dense document's larger margin while it still fits the view
    /// ([`bottom_margin_after_viewport_change`]).
    fn apply_dynamic_overscroll(&self, retain_larger: bool) {
        let source_view = self.source_view();
        if !source_view.is_mapped() {
            return;
        }

        let visible_height = source_view.visible_rect().height();
        let desired_margin = bottom_margin_after_viewport_change(
            source_view.bottom_margin(),
            overscroll_margin_from_visible_height(visible_height),
            visible_height,
            retain_larger,
        );

        if source_view.bottom_margin() == desired_margin {
            return;
        }

        source_view.set_bottom_margin(desired_margin);
        self.sync_minimap_view_geometry();
        self.schedule_minimap_refresh();
        self.queue_minimap_draw();
    }
}

#[cfg(test)]
mod tests {
    use super::bottom_margin_after_viewport_change;

    #[test]
    fn a_dense_document_keeps_its_margin_while_the_view_is_briefly_shorter() {
        // An inline alert shortens an 800 px view to 700 px: 600 would be
        // 75% of 800, 525 of 700.
        assert_eq!(
            bottom_margin_after_viewport_change(600, 525, 700, true),
            600
        );
        // The alert goes away: the margin is already right.
        assert_eq!(
            bottom_margin_after_viewport_change(600, 600, 800, true),
            600
        );
    }

    #[test]
    fn a_dense_document_margin_still_shrinks_below_the_view_and_grows() {
        assert_eq!(
            bottom_margin_after_viewport_change(600, 300, 400, true),
            300
        );
        assert_eq!(
            bottom_margin_after_viewport_change(600, 750, 1000, true),
            750
        );
    }

    #[test]
    fn other_documents_follow_the_view() {
        assert_eq!(
            bottom_margin_after_viewport_change(600, 525, 700, false),
            525
        );
        assert_eq!(
            bottom_margin_after_viewport_change(525, 600, 800, false),
            600
        );
    }
}
