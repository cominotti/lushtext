// SPDX-License-Identifier: GPL-3.0-or-later

//! Coordination — **execution**, for the minimap viewport-indicator stage order.
//!
//! Draws a crisp, non-targetable `GtkDrawingArea` viewport indicator directly
//! above the width-reflow `RenderHoldOverlay` and below the semantic marker
//! strip, while CSS keeps `GtkSourceMap`'s native slider hit target transparent
//! (`ledger A141`). Direct scrolling snaps 1:1 with zero frame lag; zoom
//! transitions freeze synchronously, apply predictive `bottom_margin` scaling
//! (`A106`), coalesce layout revalidation for `MINIMAP_ZOOM_SETTLE_DEBOUNCE_MS`,
//! and interpolate via fixed-point Q24 cubic ease-out (`minimap_viewport`).
//!
//! **Inversions.** Two, both owned here: `ViewportIndicatorRuntime::zoom_settle`
//! (`SettleBurst`, 120 ms) resuming in `finish_minimap_zoom_settle`, and the
//! active `tick_id` frame-clock callback advancing
//! `advance_viewport_indicator_tick`.

use std::cell::{Cell, RefCell};
use std::time::Duration;

use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk_lush_settle::{SettleBurst, SettleHandle};
use gtk_lush_signals::SignalSlot;
use gtk4::{self, cairo};
use sourceview5::prelude::*;

use super::LushtextEditorPage;
use super::policy::{
    MINIMAP_VIEWPORT_MIN_HEIGHT_PX, MINIMAP_ZOOM_SETTLE_DEBOUNCE_MS, MinimapProjectedBounds,
    TickControl, ViewportBandInput, ViewportBandPx, ViewportIndicatorPhase, ViewportReleasePolicy,
    ViewportStepOutcome, ViewportTransitionTrigger, ZoomScaleTransition,
    advance_viewport_indicator_tick, arm_zoom_transition, hold_viewport_indicator,
    predict_scaled_source_map_bottom_margin, project_viewport_band_from_lines,
    release_viewport_indicator, should_apply_bottom_margin_update, transition_viewport_indicator,
};
use super::projection_execution::{
    force_source_map_top_layout, source_map_widget_y, sync_source_map_geometry,
    text_iter_at_line_or_last, whole_pixel,
};
use lushtext_model::values::Micros;

const VIEWPORT_FILL_ALPHA_FACTOR: f64 = 0.14;
const VIEWPORT_BORDER_ALPHA_FACTOR: f64 = 0.46;

#[derive(Clone, Copy, Default)]
pub(super) struct ViewportIndicatorMetrics {
    pub(super) phase: ViewportIndicatorPhase,
    pub(super) displayed: Option<ViewportBandPx>,
    pub(super) last_target: Option<ViewportBandPx>,
    last_frame_time_us: Option<i64>,
    #[cfg(feature = "test-utils")]
    pub(super) tick_frames: u64,
}

/// Runtime state for the overlay minimap viewport indicator (`MinimapState::viewport`).
#[derive(Default)]
pub(crate) struct ViewportIndicatorRuntime {
    pub(super) area: RefCell<Option<gtk4::DrawingArea>>,
    metrics: Cell<ViewportIndicatorMetrics>,
    tick_id: RefCell<Option<gtk4::TickCallbackId>>,
    pub(super) zoom_settle: SettleBurst,
    unmap_handler: SignalSlot,
}

impl ViewportIndicatorRuntime {
    pub(super) fn metrics(&self) -> ViewportIndicatorMetrics {
        self.metrics.get()
    }

    pub(super) fn update_metrics<R>(
        &self,
        f: impl FnOnce(&mut ViewportIndicatorMetrics) -> R,
    ) -> R {
        let mut metrics = self.metrics.get();
        let out = f(&mut metrics);
        self.metrics.set(metrics);
        out
    }

    pub(super) fn tick_active(&self) -> bool {
        self.tick_id.borrow().is_some()
    }

    pub(super) fn work_pending(&self) -> bool {
        self.zoom_settle.pending()
            || self.tick_active()
            || matches!(
                self.metrics().phase,
                ViewportIndicatorPhase::ZoomTransitionArmed { .. }
                    | ViewportIndicatorPhase::Interpolating { .. }
            )
    }

    pub(super) fn stop_tick(&self) {
        if let Some(id) = self.tick_id.borrow_mut().take() {
            id.remove();
        }
        self.update_metrics(|m| m.last_frame_time_us = None);
    }

    pub(crate) fn dispose(&self) {
        let _ = self.zoom_settle.clear();
        self.stop_tick();
        self.unmap_handler.clear();
        self.area.take();
        self.metrics.set(ViewportIndicatorMetrics::default());
    }
}

/// Draw `displayed` as a translucent fill with four disjoint 1 px perimeter edges.
fn draw_viewport_indicator(
    editor: &LushtextEditorPage,
    area: &gtk4::DrawingArea,
    cr: &cairo::Context,
    width: i32,
    height: i32,
) {
    if width <= 0 || height <= 0 {
        return;
    }

    let runtime = &editor.imp().minimap.viewport;
    let m = runtime.metrics();
    let band = match m.displayed {
        Some(band) => band,
        None if m.phase == ViewportIndicatorPhase::Uninitialized => {
            let Some(initial) = editor.compute_viewport_band_target(height) else {
                return;
            };
            runtime.update_metrics(|m| {
                m.last_target = Some(initial);
                m.displayed = Some(initial);
                m.phase = ViewportIndicatorPhase::Tracking;
            });
            initial
        }
        None => return,
    };

    let top = band.top.clamp(0, height.saturating_sub(1));
    let band_height = band.height.clamp(1, height.saturating_sub(top));
    let color = area.color();
    let r = f64::from(color.red());
    let g = f64::from(color.green());
    let b = f64::from(color.blue());
    let base_alpha = f64::from(color.alpha());

    cr.set_source_rgba(r, g, b, base_alpha * VIEWPORT_FILL_ALPHA_FACTOR);
    cr.rectangle(
        0.0,
        f64::from(top),
        f64::from(width),
        f64::from(band_height),
    );
    let _ = cr.fill();

    // Disjoint 1 px border strips guarantee corners are never double-blended.
    cr.set_source_rgba(r, g, b, base_alpha * VIEWPORT_BORDER_ALPHA_FACTOR);
    cr.rectangle(0.0, f64::from(top), f64::from(width), 1.0);
    if band_height >= 2 {
        cr.rectangle(
            0.0,
            f64::from(top.saturating_add(band_height).saturating_sub(1)),
            f64::from(width),
            1.0,
        );
    }
    if band_height >= 3 {
        let interior_h = f64::from(band_height.saturating_sub(2));
        cr.rectangle(0.0, f64::from(top.saturating_add(1)), 1.0, interior_h);
        if width >= 2 {
            cr.rectangle(
                f64::from(width.saturating_sub(1)),
                f64::from(top.saturating_add(1)),
                1.0,
                interior_h,
            );
        }
    }
    let _ = cr.fill();
}

impl LushtextEditorPage {
    /// Build and mount the viewport indicator `DrawingArea` inside `minimap_overlay`.
    ///
    /// Must be added after `RenderHoldOverlay::new` (so it paints above frozen
    /// reflow pixels) and before `marker_strip` (so semantic markers paint on top).
    pub(super) fn install_viewport_indicator(&self) -> gtk4::DrawingArea {
        let imp = self.imp();
        let area = gtk4::DrawingArea::new();
        area.set_hexpand(true);
        area.set_vexpand(true);
        area.set_halign(gtk4::Align::Fill);
        area.set_valign(gtk4::Align::Fill);
        area.set_can_target(false);
        area.set_can_focus(false);
        area.add_css_class("minimap-viewport-indicator");

        {
            let editor_weak = self.downgrade();
            area.set_draw_func(move |area, cr, width, height| {
                if let Some(editor) = editor_weak.upgrade() {
                    draw_viewport_indicator(&editor, area, cr, width, height);
                }
            });
        }

        let editor_weak = self.downgrade();
        let unmap_id = area.connect_unmap(move |_| {
            if let Some(editor) = editor_weak.upgrade() {
                editor.pause_viewport_indicator_on_unmap();
            }
        });
        imp.minimap.viewport.unmap_handler.replace(&area, unmap_id);

        imp.minimap_overlay.add_overlay(&area);
        imp.minimap_overlay.set_measure_overlay(&area, false);
        imp.minimap_overlay.set_clip_overlay(&area, false);
        *imp.minimap.viewport.area.borrow_mut() = Some(area.clone());
        area
    }

    /// Compute the rendered content bounds `(content_top, content_bottom)` in overlay pixels.
    fn viewport_content_bounds(&self, overlay_height_px: i32) -> Option<ViewportBandPx> {
        let imp = self.imp();
        let area = imp.minimap.viewport.area.borrow().as_ref().cloned()?;
        let source_map = imp.minimap.source_map.borrow().as_ref().cloned()?;
        if overlay_height_px <= 0 || !area.is_mapped() || !source_map.is_mapped() {
            return None;
        }
        let (_, content_top, content_bottom) = source_map_content_span(&area, &source_map)?;
        let top = content_top.clamp(0, overlay_height_px);
        let bottom = content_bottom.clamp(top, overlay_height_px);
        (bottom > top).then_some(ViewportBandPx::new(top, bottom.saturating_sub(top)))
    }

    /// Project the editor viewport's sub-line range through `GtkSourceMap` into overlay pixels.
    pub(super) fn compute_viewport_band_target(
        &self,
        overlay_height_hint: i32,
    ) -> Option<ViewportBandPx> {
        let imp = self.imp();
        let area = imp.minimap.viewport.area.borrow().as_ref().cloned()?;
        let source_map = imp.minimap.source_map.borrow().as_ref().cloned()?;
        let source_view = self.source_view();
        if !area.is_mapped() || !source_map.is_mapped() || !source_view.is_mapped() {
            return None;
        }
        let overlay_height_px = overlay_height_hint.max(area.height());
        if overlay_height_px <= 0 || area.width() <= 0 {
            return None;
        }
        let (map_y_px, content_top_px, content_bottom_px) =
            source_map_content_span(&area, &source_map)?;

        let visible_rect = source_view.visible_rect();
        if visible_rect.height() <= 0 {
            return None;
        }
        let top_y = visible_rect.y().max(0);
        let bottom_y_exclusive = top_y.saturating_add(visible_rect.height().max(1));
        let bottom_y_inclusive = bottom_y_exclusive.saturating_sub(1);
        let (vis_start_iter, _) = source_view.line_at_y(top_y);
        let (vis_end_iter, _) = source_view.line_at_y(bottom_y_inclusive);

        let (sv_start_y, sv_start_h) = source_view.line_yrange(&vis_start_iter);
        let (sv_end_y, sv_end_h) = source_view.line_yrange(&vis_end_iter);
        let (sm_start_y, sm_start_h) = source_map.line_yrange(&vis_start_iter);
        let (sm_end_y, sm_end_h) = source_map.line_yrange(&vis_end_iter);

        project_viewport_band_from_lines(ViewportBandInput {
            content_top_px,
            content_bottom_px,
            overlay_height_px,
            start_line_y_px: map_y_px.saturating_add(source_map_widget_y(&source_map, sm_start_y)),
            start_line_h_px: sm_start_h,
            start_num_px: top_y.saturating_sub(sv_start_y),
            start_den_px: sv_start_h,
            end_line_y_px: map_y_px.saturating_add(source_map_widget_y(&source_map, sm_end_y)),
            end_line_h_px: sm_end_h,
            end_num_px: bottom_y_exclusive.saturating_sub(sv_end_y),
            end_den_px: sv_end_h,
            min_height_px: MINIMAP_VIEWPORT_MIN_HEIGHT_PX,
        })
    }

    fn animations_enabled(&self) -> bool {
        gtk4::Settings::for_display(&self.display()).is_gtk_enable_animations()
    }

    fn apply_viewport_step_outcome(&self, outcome: ViewportStepOutcome) {
        let runtime = &self.imp().minimap.viewport;
        runtime.update_metrics(|m| {
            m.displayed = Some(outcome.displayed);
            m.phase = outcome.phase;
        });
        match outcome.tick {
            TickControl::Continue => self.ensure_viewport_tick_running(),
            TickControl::Stop => runtime.stop_tick(),
        }
        if let Some(area) = runtime.area.borrow().as_ref() {
            area.queue_draw();
        }
    }

    fn ensure_viewport_tick_running(&self) {
        let runtime = &self.imp().minimap.viewport;
        if runtime.tick_active() {
            return;
        }
        let Some(area) = runtime.area.borrow().as_ref().cloned() else {
            self.pause_viewport_indicator_on_unmap();
            return;
        };
        if !area.is_mapped() {
            self.pause_viewport_indicator_on_unmap();
            return;
        }
        let frame_time = area.frame_clock().map(|clock| clock.frame_time());
        runtime.update_metrics(|m| m.last_frame_time_us = frame_time);
        let editor_weak = self.downgrade();
        let id = area.add_tick_callback(move |area, clock| {
            let Some(editor) = editor_weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            editor.step_viewport_indicator_tick(area, clock)
        });
        *runtime.tick_id.borrow_mut() = Some(id);
    }

    fn step_viewport_indicator_tick(
        &self,
        area: &gtk4::DrawingArea,
        clock: &gtk4::gdk::FrameClock,
    ) -> glib::ControlFlow {
        let runtime = &self.imp().minimap.viewport;
        let now_us = clock.frame_time();
        let prev_us = runtime.update_metrics(|m| m.last_frame_time_us.replace(now_us));
        let delta_us = u64::try_from(prev_us.map_or(0, |prev| now_us.saturating_sub(prev).max(0)))
            .unwrap_or(u64::MAX);
        let dt = Micros::from_us(delta_us);

        let height = area.height();
        let Some(bounds) = self.viewport_content_bounds(height) else {
            *runtime.tick_id.borrow_mut() = None;
            runtime.update_metrics(|m| {
                m.last_frame_time_us = None;
                m.phase = ViewportIndicatorPhase::Tracking;
            });
            return glib::ControlFlow::Break;
        };
        let m = runtime.metrics();
        let current = m.displayed.unwrap_or(bounds);
        let outcome = advance_viewport_indicator_tick(
            m.phase,
            current,
            dt,
            bounds,
            MINIMAP_VIEWPORT_MIN_HEIGHT_PX,
            self.animations_enabled(),
        );
        runtime.update_metrics(|m| {
            #[cfg(feature = "test-utils")]
            {
                m.tick_frames = m.tick_frames.saturating_add(1);
            }
            m.displayed = Some(outcome.displayed);
            m.phase = outcome.phase;
        });
        area.queue_draw();

        match outcome.tick {
            TickControl::Continue => glib::ControlFlow::Continue,
            TickControl::Stop => {
                *runtime.tick_id.borrow_mut() = None;
                runtime.update_metrics(|m| m.last_frame_time_us = None);
                glib::ControlFlow::Break
            }
        }
    }

    fn pause_viewport_indicator_on_unmap(&self) {
        let runtime = &self.imp().minimap.viewport;
        runtime.stop_tick();
        if let ViewportIndicatorPhase::Interpolating { target, .. } = runtime.metrics().phase {
            runtime.update_metrics(|m| {
                m.displayed = Some(target);
                m.phase = ViewportIndicatorPhase::Tracking;
            });
        }
    }

    /// Snap 1:1 on user scroll unless zoom settle, reflow settle, or restyle owns layout.
    pub(super) fn snap_viewport_indicator_for_scroll(&self) {
        let trigger = if self.zoom_settle_is_pending()
            || self.imp().minimap.reflow.settle.pending()
            || self.restyle_pending()
        {
            ViewportTransitionTrigger::LayoutSync
        } else {
            ViewportTransitionTrigger::DirectScroll
        };
        self.sync_viewport_indicator(trigger);
    }

    /// Synchronize the viewport indicator under `trigger`.
    pub(super) fn sync_viewport_indicator(&self, trigger: ViewportTransitionTrigger) {
        let runtime = &self.imp().minimap.viewport;
        let m = runtime.metrics();
        if trigger == ViewportTransitionTrigger::LayoutSync
            && runtime.zoom_settle.pending()
            && matches!(
                m.phase,
                ViewportIndicatorPhase::ZoomTransitionArmed { .. }
                    | ViewportIndicatorPhase::Interpolating { .. }
            )
        {
            return;
        }
        let Some(area) = runtime.area.borrow().as_ref().cloned() else {
            return;
        };
        let height = area.height();
        let Some(target) = self.compute_viewport_band_target(height) else {
            return;
        };
        runtime.update_metrics(|m| m.last_target = Some(target));
        let bounds = self.viewport_content_bounds(height).unwrap_or(target);
        let current = m.displayed.unwrap_or(target);
        let mut outcome = transition_viewport_indicator(
            m.phase,
            current,
            target,
            bounds,
            MINIMAP_VIEWPORT_MIN_HEIGHT_PX,
            trigger,
            self.animations_enabled(),
        );
        if trigger == ViewportTransitionTrigger::ZoomOrReflow
            && matches!(
                outcome.phase,
                ViewportIndicatorPhase::ZoomTransitionArmed { .. }
            )
        {
            // Settled target equals the pre-zoom frozen band: nothing left to animate.
            outcome.phase = ViewportIndicatorPhase::Tracking;
            outcome.tick = TickControl::Stop;
        }
        self.apply_viewport_step_outcome(outcome);
    }

    /// Reset viewport runtime state when the native source map retires.
    pub(super) fn reset_viewport_indicator_for_retire(&self) {
        let runtime = &self.imp().minimap.viewport;
        let _ = runtime.zoom_settle.clear();
        runtime.stop_tick();
        runtime.update_metrics(|m| {
            m.phase = ViewportIndicatorPhase::Uninitialized;
            m.displayed = None;
            m.last_target = None;
        });
        if let Some(area) = runtime.area.borrow().as_ref() {
            area.queue_draw();
        }
    }

    /// Hold the displayed viewport band during a reflow freeze or dense restyle.
    pub(super) fn hold_viewport_indicator_band(&self, animate_to_settled: bool) {
        let runtime = &self.imp().minimap.viewport;
        let m = runtime.metrics();
        let Some(current) = m.displayed else {
            return;
        };
        let next_phase = hold_viewport_indicator(
            m.phase,
            current,
            ViewportReleasePolicy { animate_to_settled },
        );
        runtime.stop_tick();
        runtime.update_metrics(|m| m.phase = next_phase);
    }

    /// Release an active viewport indicator hold once settled geometry is available.
    pub(super) fn release_viewport_indicator_band(&self) {
        let runtime = &self.imp().minimap.viewport;
        let Some(area) = runtime.area.borrow().as_ref().cloned() else {
            return;
        };
        let height = area.height();
        let m = runtime.metrics();
        if let Some(target) = self.compute_viewport_band_target(height) {
            runtime.update_metrics(|m| m.last_target = Some(target));
            let current = m.displayed.unwrap_or(target);
            if let ViewportIndicatorPhase::Held {
                frozen, release, ..
            } = m.phase
            {
                let bounds = self.viewport_content_bounds(height).unwrap_or(target);
                let held_phase = ViewportIndicatorPhase::Held {
                    frozen,
                    pending_target: Some(target),
                    release,
                };
                runtime.update_metrics(|m| m.phase = held_phase);
                let outcome = release_viewport_indicator(
                    held_phase,
                    current,
                    bounds,
                    MINIMAP_VIEWPORT_MIN_HEIGHT_PX,
                    self.animations_enabled(),
                    None,
                );
                self.apply_viewport_step_outcome(outcome);
                return;
            }
            self.sync_viewport_indicator(ViewportTransitionTrigger::ZoomOrReflow);
            return;
        }
        if let Some(current) = m.displayed {
            let outcome = release_viewport_indicator(
                m.phase,
                current,
                current,
                MINIMAP_VIEWPORT_MIN_HEIGHT_PX,
                self.animations_enabled(),
                None,
            );
            self.apply_viewport_step_outcome(outcome);
        }
    }

    /// Camada A: synchronously freeze the indicator, predictively rescale `bottom_margin`,
    /// and schedule the coalesced 120 ms zoom settle.
    pub(super) fn prepare_viewport_for_zoom_change(&self, old_zoom: u32, new_zoom: u32) {
        if !self.is_minimap_visible() || old_zoom == new_zoom {
            return;
        }
        let imp = self.imp();
        let runtime = &imp.minimap.viewport;
        let m = runtime.metrics();
        if let Some(current) = m.displayed {
            let next_phase = arm_zoom_transition(m.phase, current);
            runtime.stop_tick();
            runtime.update_metrics(|m| m.phase = next_phase);
        }
        if let Some(source_map) = imp.minimap.source_map.borrow().as_ref() {
            let transition = ZoomScaleTransition { old_zoom, new_zoom };
            let current_margin = source_map.bottom_margin();
            if let Some(predicted) = predict_scaled_source_map_bottom_margin(
                current_margin,
                source_map.top_margin(),
                transition,
            ) && should_apply_bottom_margin_update(current_margin, predicted)
            {
                source_map.set_bottom_margin(predicted);
                source_map.queue_allocate();
            }
        }
        self.arm_viewport_zoom_settle();
    }

    /// Re-arm the coalesced zoom settle timer once an async font-zoom CSS swap lands.
    pub(super) fn arm_viewport_zoom_settle(&self) {
        if !self.is_minimap_visible() {
            return;
        }
        self.imp().minimap.viewport.zoom_settle.schedule(
            self,
            Duration::from_millis(MINIMAP_ZOOM_SETTLE_DEBOUNCE_MS),
            move |editor, handle| {
                editor.finish_minimap_zoom_settle(&handle);
            },
        );
    }

    fn finish_minimap_zoom_settle(&self, handle: &SettleHandle) {
        handle.finish_if_current();
        if !self.is_minimap_visible() {
            return;
        }
        if self.restyle_pending() {
            self.hold_viewport_indicator_band(true);
            return;
        }
        self.refresh_dynamic_overscroll();
        if let Some(source_map) = self.imp().minimap.source_map.borrow().as_ref().cloned() {
            sync_source_map_geometry(&source_map, self.source_view());
            force_source_map_top_layout(&source_map);
        }
        let _ = self.clamp_native_minimap_to_top_if_editor_at_top();
        self.sync_viewport_indicator(ViewportTransitionTrigger::ZoomOrReflow);
        self.schedule_minimap_refresh();
        self.queue_marker_strip_draw();
    }

    /// Whether the coalesced zoom-settle timer is currently pending.
    pub(super) fn zoom_settle_is_pending(&self) -> bool {
        self.imp().minimap.viewport.zoom_settle.pending()
    }

    /// Return viewport indicator bounds relative to `target` for Automation1/tests.
    pub(super) fn project_viewport_indicator_overlay_bounds(
        &self,
        target: &gtk4::Widget,
    ) -> Option<MinimapProjectedBounds> {
        let runtime = &self.imp().minimap.viewport;
        let area = runtime.area.borrow().as_ref().cloned()?;
        if !area.is_mapped() || !target.is_mapped() {
            return None;
        }
        let area_bounds = area.compute_bounds(target)?;
        let area_height = area.height();
        let band = runtime
            .metrics()
            .displayed
            .or_else(|| self.compute_viewport_band_target(area_height))?;
        let width = f64::from(area_bounds.width());
        let height = f64::from(band.height);
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        Some(MinimapProjectedBounds {
            x: f64::from(area_bounds.x()),
            y: f64::from(area_bounds.y()) + f64::from(band.top),
            width,
            height,
        })
    }
}

/// Return `(map_y_px, content_top_px, content_bottom_px)` in `area` coordinates.
fn source_map_content_span(
    area: &gtk4::DrawingArea,
    source_map: &sourceview5::Map,
) -> Option<(i32, i32, i32)> {
    let map_bounds = source_map.compute_bounds(area.upcast_ref::<gtk4::Widget>())?;
    let map_y_px = whole_pixel(f64::from(map_bounds.y()).round());
    let buffer = source_map.buffer();
    let start_iter = buffer.start_iter();
    let (buf_start_y, _) = source_map.line_yrange(&start_iter);
    let content_top_px = map_y_px.saturating_add(source_map_widget_y(source_map, buf_start_y));
    let end_line = u32::try_from(buffer.end_iter().line()).unwrap_or_default();
    let end_iter = text_iter_at_line_or_last(&buffer, end_line);
    let (buf_end_y, buf_end_h) = source_map.line_yrange(&end_iter);
    let content_bottom_px = map_y_px
        .saturating_add(source_map_widget_y(source_map, buf_end_y))
        .saturating_add(buf_end_h);
    (content_bottom_px > content_top_px).then_some((map_y_px, content_top_px, content_bottom_px))
}
