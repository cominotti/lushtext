// SPDX-License-Identifier: GPL-3.0-or-later

//! Coordination — **watch**.
//!
//! Maintaining observation of the external sources this workflow reacts to: the
//! buffer's insert/delete/modified/changed signals, the editor and source-map
//! vertical adjustments, and the in-tab search session and its scan.
//!
//! Edits tag the lines they touch with the current modified tag from handlers
//! connected **after** the default one (ledger A98: that leaves the signal's
//! iterators valid for the document-scale watch after it). The map
//! adjustment's `value-changed` redraws the strip (A101: otherwise its
//! markers stay where they were while the map scrolls under them), and the
//! search context's `notify::occurrences-count` redraws the strip when a
//! scan, or an edit's rescan, completes (A100). Everything installed
//! here that can outlive its closure is tracked in `MinimapState::buffer_signals`
//! (a `SignalBag`) so `dispose()` can disconnect it.
//!
//! This module also builds the native `GtkSourceMap` itself, because widget
//! creation and the observation wired onto it are one installation step: reflow
//! recovery rebuilds the same native widget configuration rather than restyling
//! or drawing over the upstream effect.

use glib::subclass::prelude::ObjectSubclassIsExt;
use sourceview5::prelude::*;

use super::LushtextEditorPage;
use super::policy::{
    MINIMAP_MARKER_STRIP_WIDTH, MINIMAP_VIEWPORT_HORIZONTAL_OUTSET, fitting_source_map_page_size,
};
use super::projection_execution::{draw_marker_strip, sync_source_map_geometry};
use crate::ui::editor_page::document_scale::inserted_run_start;
use crate::ui::signal_connect;

impl LushtextEditorPage {
    /// Install the per-tab minimap widgets and signal glue.
    pub(super) fn install_minimap(&self) {
        let imp = self.imp();

        let source_map = self.create_native_source_map();

        let marker_strip = gtk4::DrawingArea::new();
        marker_strip.set_width_request(MINIMAP_MARKER_STRIP_WIDTH);
        marker_strip.set_halign(gtk4::Align::End);
        marker_strip.set_valign(gtk4::Align::Fill);
        marker_strip.set_vexpand(true);
        marker_strip.set_can_target(false);
        // Keep the strip over the map's right edge now that the shell gutter
        // is a map margin instead of CSS padding on the overlay.
        marker_strip.set_margin_end(MINIMAP_VIEWPORT_HORIZONTAL_OUTSET);
        marker_strip.add_css_class("minimap-marker-strip");

        {
            let editor_weak = self.downgrade();
            marker_strip.set_draw_func(move |area, cr, width, height| {
                if let Some(editor) = editor_weak.upgrade() {
                    draw_marker_strip(&editor, area, cr, width, height);
                }
            });
        }

        imp.minimap_overlay.add_css_class("minimap-shell");
        imp.minimap_overlay.set_child(Some(&source_map));
        // Hidden freeze layer for width-reflow bursts. It sits between the map
        // and the marker strip so frozen pixels replace the native slider while
        // live semantic markers stay on top.
        let render_hold =
            gtk_lush_widgets::RenderHoldOverlay::new(&imp.minimap_overlay, &source_map);
        render_hold.add_cover_css_class("minimap-reflow-freeze");
        let _ = self.install_viewport_indicator();
        imp.minimap_overlay.add_overlay(&marker_strip);

        self.watch_source_map_adjustment(&source_map);
        *imp.minimap.source_map.borrow_mut() = Some(source_map);
        *imp.minimap.render_hold.borrow_mut() = Some(render_hold);
        imp.minimap.projection.markers.borrow_mut().strip = Some(marker_strip);

        let buffer = self.buffer();
        {
            let editor_weak = self.downgrade();
            // An after-handler: the inserted lines exist only once the default
            // handler ran, so marks created before it collapsed onto the
            // insertion line (every multi-line insertion marked one line).
            // GTK's own lines then follow its paragraph delimiters (`\n`,
            // `\r`, `\r\n`, U+2029; ledger A42), CR-only and U+2029 included.
            let handler_id =
                signal_connect::connect_void(&buffer, "insert-text", true, move |values| {
                    let editor = editor_weak.upgrade()?;
                    if editor.imp().minimap.tracking_suspended.get() {
                        return None;
                    }
                    let end = values.get(1)?.get::<gtk4::TextIter>().ok()?;
                    let text = values.get(2)?.get::<&str>().ok()?;
                    let start = inserted_run_start(&editor.buffer(), &end, text);
                    editor.record_modified_line_marks(
                        u32::try_from(start.line()).unwrap_or(0),
                        u32::try_from(end.line()).unwrap_or(0),
                    );
                    editor.arm_minimap_refresh();
                    Some(())
                });
            imp.minimap.buffer_signals.track(&buffer, handler_id);
        }
        {
            let editor_weak = self.downgrade();
            // An after-handler too: the default handler has joined the lines
            // by now, so the line at the deletion point is the joined one.
            let handler_id =
                signal_connect::connect_void(&buffer, "delete-range", true, move |values| {
                    let editor = editor_weak.upgrade()?;
                    if editor.imp().minimap.tracking_suspended.get() {
                        return None;
                    }
                    let start = values.get(1)?.get::<gtk4::TextIter>().ok()?;
                    let line = u32::try_from(start.line()).unwrap_or(0);
                    editor.record_modified_line_marks(line, line);
                    editor.arm_minimap_refresh();
                    Some(())
                });
            imp.minimap.buffer_signals.track(&buffer, handler_id);
        }
        {
            let editor_weak = self.downgrade();
            let handler_id = buffer.connect_modified_changed(move |buffer| {
                let Some(editor) = editor_weak.upgrade() else {
                    return;
                };
                if editor.imp().minimap.tracking_suspended.get() {
                    return;
                }
                if !buffer.is_modified() {
                    editor.swap_modified_tag();
                }
                editor.arm_minimap_refresh();
            });
            imp.minimap.buffer_signals.track(&buffer, handler_id);
        }
        {
            let editor_weak = self.downgrade();
            let handler_id = buffer.connect_changed(move |_| {
                let Some(editor) = editor_weak.upgrade() else {
                    return;
                };
                editor.discard_minimap_analysis_content();
                if editor.imp().minimap.tracking_suspended.get() {
                    return;
                }
                editor.arm_minimap_refresh();
            });
            imp.minimap.buffer_signals.track(&buffer, handler_id);
        }

        {
            let editor_weak = self.downgrade();
            self.search_bar().connect_search_state_changed(move || {
                if let Some(editor) = editor_weak.upgrade() {
                    editor.imp().minimap.projection.update_meta(|meta| {
                        meta.search_generation = meta.search_generation.next();
                    });
                    editor.watch_search_scan();
                    editor.arm_minimap_refresh();
                }
            });
        }

        if let Some(vadj) = self.source_view().vadjustment() {
            let editor_weak = self.downgrade();
            let changed_id = vadj.connect_changed(move |_| {
                if let Some(editor) = editor_weak.upgrade() {
                    editor.guard_fitting_source_map_adjustment();
                    editor.arm_minimap_refresh();
                    editor.sync_viewport_indicator(
                        super::policy::ViewportTransitionTrigger::LayoutSync,
                    );
                }
            });
            imp.minimap.buffer_signals.track(&vadj, changed_id);
            let editor_weak = self.downgrade();
            let value_id = vadj.connect_value_changed(move |_| {
                if let Some(editor) = editor_weak.upgrade() {
                    editor.sync_viewport_indicator(
                        super::policy::ViewportTransitionTrigger::LayoutSync,
                    );
                }
            });
            imp.minimap.buffer_signals.track(&vadj, value_id);
        }

        self.guard_fitting_source_map_adjustment();
        self.arm_minimap_refresh();
    }

    /// Attach a freshly built `GtkSourceMap` after a retirement.
    ///
    /// The map is built with its view already set (`create_native_source_map`,
    /// the same configuration construction uses), becomes the overlay's child,
    /// the reflow freeze is re-pointed at it, and its adjustment guard is
    /// tracked per instance so the retired map's handler went with it. A live
    /// map's view is never cleared: retirement unparents and drops the map
    /// instead (ledger A45; A32 is the defect a cleared view hits).
    pub(super) fn attach_native_source_map(&self) {
        let imp = self.imp();
        if imp.minimap.source_map.borrow().is_some() {
            return;
        }
        let source_map = self.create_native_source_map();
        imp.minimap_overlay.set_child(Some(&source_map));
        if let Some(render_hold) = imp.minimap.render_hold.borrow_mut().as_mut() {
            render_hold.set_live_child(&source_map);
        }
        self.watch_source_map_adjustment(&source_map);
        *imp.minimap.source_map.borrow_mut() = Some(source_map);
        self.guard_fitting_source_map_adjustment();
        // The wide-editor slider correction reads the new map's laid-out
        // document height, which exists only after its first layout; one more
        // debounced refresh re-syncs the geometry once it does, as the
        // constructed map's later refreshes do.
        self.arm_minimap_refresh();
    }

    /// Track the per-instance adjustment guard of one map, and redraw the
    /// marker strip when the map scrolls (ledger A101).
    fn watch_source_map_adjustment(&self, source_map: &sourceview5::Map) {
        if let Some(vadj) = source_map.vadjustment() {
            let editor_weak = self.downgrade();
            let handler_id = vadj.connect_changed(move |_| {
                if let Some(editor) = editor_weak.upgrade() {
                    editor.guard_fitting_source_map_adjustment();
                }
            });
            self.imp()
                .minimap
                .projection
                .map_signals
                .track(&vadj, handler_id);
            let editor_weak = self.downgrade();
            let handler_id = vadj.connect_value_changed(move |_| {
                if let Some(editor) = editor_weak.upgrade() {
                    editor.queue_marker_strip_draw();
                    editor.sync_viewport_indicator(
                        super::policy::ViewportTransitionTrigger::LayoutSync,
                    );
                }
            });
            self.imp()
                .minimap
                .projection
                .map_signals
                .track(&vadj, handler_id);
        }
    }

    /// Redraw the strip when the current search context's scan completes.
    ///
    /// The strip's bins read search matches only from a completed scan, so
    /// the scan's end is the earliest moment they can appear; the handler
    /// invalidates the bins and queues the draw directly instead of re-arming
    /// the 80 ms refresh debounce, which would delay them past `main`'s capped
    /// walk on an ordinary document (design D5). The search bar replaces its
    /// context per session, so the handler follows the context it was
    /// connected to and is replaced with it.
    pub(super) fn watch_search_scan(&self) {
        let imp = self.imp();
        let context = self.search_bar().search_context();
        let watched = imp
            .minimap
            .projection
            .watched_search_context
            .borrow()
            .as_ref()
            .and_then(glib::WeakRef::upgrade);
        if watched == context {
            return;
        }
        imp.minimap.projection.search_signals.clear();
        imp.minimap.projection.watched_search_context.replace(None);
        let Some(context) = context else {
            return;
        };
        let editor_weak = self.downgrade();
        let handler_id = context.connect_occurrences_count_notify(move |_| {
            if let Some(editor) = editor_weak.upgrade() {
                editor.note_marker_change();
            }
        });
        imp.minimap
            .projection
            .search_signals
            .track(&context, handler_id);
        imp.minimap
            .projection
            .watched_search_context
            .replace(Some(context.downgrade()));
    }

    /// Keep GtkSourceMap 5.20 out of its zero-range adjustment division.
    ///
    /// Upstream maps the editor value with `value / (upper - page_size)` when
    /// its own child adjustment still looks scrollable. A fitting source view
    /// has a zero denominator, so mirror the semantic no-scroll state onto the
    /// map adjustment before its queued frame callback runs.
    fn guard_fitting_source_map_adjustment(&self) {
        let Some(source_adjustment) = self.source_view().vadjustment() else {
            return;
        };
        let Some(map_adjustment) = self
            .imp()
            .minimap
            .source_map
            .borrow()
            .as_ref()
            .and_then(sourceview5::prelude::ScrollableExt::vadjustment)
        else {
            return;
        };
        let Some(page_size) = fitting_source_map_page_size(
            source_adjustment.upper(),
            source_adjustment.page_size(),
            map_adjustment.upper(),
            map_adjustment.page_size(),
        ) else {
            return;
        };
        map_adjustment.set_page_size(page_size);
    }

    /// Build a native `GtkSourceMap` with LushText's stable minimap presentation.
    ///
    /// The map owns the visible viewport highlight. Keeping creation in one
    /// helper lets reflow recovery rebuild the same native widget configuration
    /// instead of restyling or drawing over the upstream effect.
    fn create_native_source_map(&self) -> sourceview5::Map {
        let source_map = sourceview5::Map::new();
        self.imp().minimap.projection.update_meta(|meta| {
            meta.maps_built = meta.maps_built.saturating_add(1);
        });
        source_map.set_view(self.source_view());
        source_map.set_editable(false);
        source_map.set_cursor_visible(false);
        source_map.set_can_focus(false);
        source_map.set_wrap_mode(gtk4::WrapMode::None);
        source_map.set_show_line_numbers(false);
        source_map.set_show_line_marks(false);
        source_map.set_highlight_current_line(false);
        source_map.set_overflow(gtk4::Overflow::Visible);
        source_map.add_css_class("minimap-view");
        source_map.set_hexpand(true);
        source_map.set_vexpand(true);
        // The shell's side gutters are widget margins rather than CSS padding
        // so the reflow freeze picture can span the full shell content box
        // (map plus the native slider's CSS outset) without negative margins.
        source_map.set_margin_start(MINIMAP_VIEWPORT_HORIZONTAL_OUTSET);
        source_map.set_margin_end(MINIMAP_VIEWPORT_HORIZONTAL_OUTSET);
        sync_source_map_geometry(&source_map, self.source_view());
        source_map
    }
}
