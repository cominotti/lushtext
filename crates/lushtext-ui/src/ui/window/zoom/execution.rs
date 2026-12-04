// SPDX-License-Identifier: GPL-3.0-or-later

//! Role: coordination (`execution`) of `WFR-ZOOM`.
//!
//! Owns `ZoomState`, action enablement sync, `SupersedingTimer`s for highlight,
//! `100%` linger collapse, and the Focus Mode overlay pill, throttled screen
//! reader announcements, `Ctrl+Scroll` / `GtkGestureZoom` installation on
//! document surfaces, and Focus Mode / preview layout refresh triggers.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk_lush_settle::SupersedingTimer;
use gtk_lush_signals::SignalSlot;
use gtk4::prelude::*;
use gtk4::{gdk, gio, glib};

use super::super::LushtextWindow;
use super::controls::{
    ZoomMenuControls, build_and_mount_controls, project_focus_mode_pill, project_status_indicator,
};
use super::policy::{
    FOCUS_MODE_ZOOM_PILL_DURATION_MS, FocusModePillState, FocusModePresence,
    PINCH_SCALE_UNIT_MILLI, SCROLL_UNITS_PER_MILLI, ScrollUnit, StatusZoomPhase, TabPresence,
    TimerDirective, ZOOM_DEFAULT, ZOOM_HIGHLIGHT_DURATION_MS, ZOOM_LINGER_DURATION_MS,
    accumulate_scroll_delta, clamp_zoom, quantize_pinch_zoom, step_zoom_by,
    transition_on_focus_mode_changed, transition_on_highlight_elapsed,
    transition_on_linger_elapsed, transition_on_tab_presence, transition_on_zoom_changed,
    zoom_actions_enabled,
};
#[cfg(feature = "test-utils")]
use super::test_policy::{ZoomScrollInputOverride, scroll_input_override};
use crate::config::keys;
use crate::ui::accessibility::AnnouncementLane;
use crate::ui::editor_page::LushtextEditorPage;
use crate::ui::settings_writes;

/// Scalar zoom presentation state grouped for `Cell` updates without creating a state bag.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct ZoomRuntime {
    pub(super) current_zoom: u32,
    pub(super) has_open_tabs: bool,
    pub(super) status: StatusZoomPhase,
    pub(super) pill: FocusModePillState,
    pub(super) announcements: u32,
}

impl Default for ZoomRuntime {
    fn default() -> Self {
        Self {
            current_zoom: ZOOM_DEFAULT,
            has_open_tabs: false,
            status: StatusZoomPhase::Hidden,
            pill: FocusModePillState::default(),
            announcements: 0,
        }
    }
}

/// Superseding timers owned by `WFR-ZOOM` on one window.
#[derive(Default)]
pub(super) struct ZoomTimers {
    pub(super) highlight: SupersedingTimer,
    pub(super) linger: SupersedingTimer,
    pub(super) focus_pill: SupersedingTimer,
}

impl ZoomTimers {
    fn invalidate_all(&self) {
        let _ = self.highlight.invalidate();
        let _ = self.linger.invalidate();
        let _ = self.focus_pill.invalidate();
    }
}

/// Per-window zoom workflow state held on `LushtextWindow`.
#[derive(Default)]
pub struct ZoomState {
    pub(super) runtime: Cell<ZoomRuntime>,
    pub(super) timers: ZoomTimers,
    pub(super) menu: RefCell<Option<ZoomMenuControls>>,
    pub(super) last_announcement: RefCell<Option<String>>,
    pub(super) focus_column_after_paint: SignalSlot,
    pub(super) minimap_resync_after_paint: SignalSlot,
    pub(super) after_swap_listener: Cell<Option<crate::ui::font_zoom::AfterSwapListenerHandle>>,
}

impl ZoomState {
    /// Cancel all pending zoom timers and release hamburger menu widget handles.
    pub(crate) fn dispose(&self) {
        self.timers.invalidate_all();
        self.focus_column_after_paint.clear();
        self.minimap_resync_after_paint.clear();
        if let Some(handle) = self.after_swap_listener.take() {
            crate::ui::font_zoom::unregister_after_swap_listener(handle);
        }
        self.menu.borrow_mut().take();
        let mut runtime = self.runtime.get();
        runtime.status = StatusZoomPhase::Hidden;
        runtime.pill.revealed = false;
        self.runtime.set(runtime);
    }
}

pub(super) fn current_zoom(settings: &gio::Settings) -> u32 {
    clamp_zoom(settings.uint(keys::ZOOM_LEVEL))
}

pub(super) fn step_zoom_from_settings(settings: &gio::Settings, delta_steps: i32) {
    let current = current_zoom(settings);
    let next = step_zoom_by(current, delta_steps);
    if next != current {
        settings_writes::set_uint(keys::ZOOM_LEVEL, next);
    }
}

pub(super) fn reset_zoom_setting() {
    settings_writes::set_uint(keys::ZOOM_LEVEL, ZOOM_DEFAULT);
}

/// Register `zoom-in`, `zoom-out`, and `zoom-reset` window actions and keep their
/// `enabled` state synchronized with `zoom-level`.
pub(super) fn setup_zoom_actions(window: &LushtextWindow) {
    let settings = &window.imp().settings;
    let initial = current_zoom(settings);

    let zoom_in = gio::SimpleAction::new("zoom-in", None);
    {
        let s = settings.clone();
        zoom_in.connect_activate(move |_, _| {
            step_zoom_from_settings(&s, 1);
        });
    }

    let zoom_out = gio::SimpleAction::new("zoom-out", None);
    {
        let s = settings.clone();
        zoom_out.connect_activate(move |_, _| {
            step_zoom_from_settings(&s, -1);
        });
    }

    let zoom_reset = gio::SimpleAction::new("zoom-reset", None);
    zoom_reset.connect_activate(|_, _| {
        reset_zoom_setting();
    });

    let enablement = zoom_actions_enabled(initial);
    zoom_in.set_enabled(enablement.zoom_in);
    zoom_out.set_enabled(enablement.zoom_out);
    zoom_reset.set_enabled(enablement.zoom_reset);

    window.add_action(&zoom_in);
    window.add_action(&zoom_out);
    window.add_action(&zoom_reset);

    window.imp().zoom.runtime.set(ZoomRuntime {
        current_zoom: initial,
        ..ZoomRuntime::default()
    });
}

/// Build menu/status/pill projections and subscribe to shared `zoom-level` changes.
pub(super) fn setup_zoom_controls(window: &LushtextWindow) {
    let menu_controls = build_and_mount_controls(window);
    window.imp().zoom.menu.replace(Some(menu_controls));

    settings_writes::connect_changed_for(window, keys::ZOOM_LEVEL, |window, s| {
        on_zoom_level_changed(window, clamp_zoom(s.uint(keys::ZOOM_LEVEL)));
    });
    let weak = window.downgrade();
    let handle = crate::ui::font_zoom::register_after_swap_listener(Box::new(move || {
        let Some(window) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        if window.imp().shell_flags().is_disposing() {
            return glib::ControlFlow::Break;
        }
        schedule_active_editor_geometry_resync_after_zoom(&window);
        glib::ControlFlow::Continue
    }));
    window.imp().zoom.after_swap_listener.set(Some(handle));
}

/// Install `Ctrl+Scroll` (`PropagationPhase::Capture`, `BOTH_AXES`, non-kinetic)
/// and two-finger pinch (`GtkGestureZoom`) onto a scrollable document surface
/// (`LushtextEditorPage` or `LushtextMarkdownPreview`).
pub(crate) fn install_surface_zoom_gestures(scroller: &gtk4::ScrolledWindow) {
    let scroll_ctrl = gtk4::EventControllerScroll::new(gtk4::EventControllerScrollFlags::BOTH_AXES);
    scroll_ctrl.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let scroll_accumulator = Rc::new(Cell::new((0i32, None::<ScrollUnit>)));

    scroll_ctrl.connect_scroll({
        let acc = Rc::clone(&scroll_accumulator);
        move |ctrl, dx, dy| {
            let (ctrl_held, unit) = read_scroll_event(ctrl);
            if !ctrl_held {
                acc.set((0, None));
                return glib::Propagation::Proceed;
            }
            let (prev_acc, prev_unit) = acc.get();
            let effective_acc = if prev_unit == Some(unit) { prev_acc } else { 0 };
            let dx_milli = f64_to_milli_i32(dx);
            let dy_milli = f64_to_milli_i32(dy);
            let out = accumulate_scroll_delta(true, unit, dx_milli, dy_milli, effective_acc);
            acc.set((out.next_accumulator_milli, Some(unit)));
            if out.steps != 0 {
                step_zoom_from_settings(&settings_writes::shared(), out.steps);
            }
            glib::Propagation::Stop
        }
    });

    scroll_ctrl.connect_scroll_end({
        let acc = Rc::clone(&scroll_accumulator);
        move |_| {
            acc.set((0, None));
        }
    });
    scroller.add_controller(scroll_ctrl);

    let zoom_gesture = gtk4::GestureZoom::new();
    let pinch_state = Rc::new(Cell::new((ZOOM_DEFAULT, false)));
    zoom_gesture.connect_begin({
        let pinch = Rc::clone(&pinch_state);
        move |_, _| {
            let base = clamp_zoom(settings_writes::shared().uint(keys::ZOOM_LEVEL));
            pinch.set((base, true));
        }
    });
    zoom_gesture.connect_scale_changed({
        let pinch = Rc::clone(&pinch_state);
        move |_, scale| {
            let (base, active) = pinch.get();
            if !active {
                return;
            }
            let Some(scale_milli) = scale_to_milli(scale) else {
                return;
            };
            let current = clamp_zoom(settings_writes::shared().uint(keys::ZOOM_LEVEL));
            let next = quantize_pinch_zoom(base, current, scale_milli);
            if next != current {
                settings_writes::set_uint(keys::ZOOM_LEVEL, next);
            }
        }
    });
    zoom_gesture.connect_end({
        let pinch = Rc::clone(&pinch_state);
        move |_, _| {
            pinch.set((ZOOM_DEFAULT, false));
        }
    });
    zoom_gesture.connect_cancel({
        let pinch = Rc::clone(&pinch_state);
        move |_, _| {
            pinch.set((ZOOM_DEFAULT, false));
        }
    });
    scroller.add_controller(zoom_gesture);
}

pub(super) fn on_zoom_level_changed(window: &LushtextWindow, new_zoom: u32) {
    let imp = window.imp();
    if imp.shell_flags().is_disposing() {
        return;
    }

    sync_action_enablement(window, new_zoom);
    if let Some(menu) = imp.zoom.menu.borrow().as_ref() {
        menu.sync(new_zoom);
    }

    let prev = imp.zoom.runtime.get();
    let has_open_tabs = window.active_editor().is_some();
    let focus_active = window.is_focus_mode_active();
    let plan = transition_on_zoom_changed(
        prev.status,
        prev.current_zoom,
        new_zoom,
        TabPresence::from_open_tabs(has_open_tabs),
        FocusModePresence::from_active(focus_active),
    );

    let mut next = prev;
    next.current_zoom = new_zoom;
    next.has_open_tabs = has_open_tabs;
    next.status = plan.status;
    next.pill = plan.pill;
    imp.zoom.runtime.set(next);

    project_status_indicator(window, plan.status);
    project_focus_mode_pill(window, plan.pill);
    apply_zoom_timers(window, &plan);

    if focus_active {
        refresh_focus_mode_columns_after_zoom(window);
    }
    if crate::ui::font_zoom::swap_pending() {
        schedule_active_editor_geometry_resync_after_zoom(window);
    }
    if window.imp().preview().is_active() {
        window
            .imp()
            .markdown_preview
            .queue_code_block_width_refresh();
    }
    if new_zoom != prev.current_zoom {
        announce_zoom_change(window, new_zoom);
    }
}

pub(super) fn sync_for_tabs(window: &LushtextWindow, has_open_tabs: bool) {
    let imp = window.imp();
    if imp.shell_flags().is_disposing() {
        return;
    }
    let current = imp.zoom.runtime.get();
    let (next_status, cancel_hl, cancel_linger) =
        transition_on_tab_presence(current.status, current.current_zoom, has_open_tabs);
    if cancel_hl {
        let _ = imp.zoom.timers.highlight.invalidate();
    }
    if cancel_linger {
        let _ = imp.zoom.timers.linger.invalidate();
    }
    let mut updated = current;
    updated.has_open_tabs = has_open_tabs;
    updated.status = next_status;
    imp.zoom.runtime.set(updated);
    project_status_indicator(window, next_status);
}

pub(super) fn on_focus_mode_changed(window: &LushtextWindow, active: bool) {
    let imp = window.imp();
    if imp.shell_flags().is_disposing() {
        return;
    }
    let current = imp.zoom.runtime.get();
    let (next_status, next_pill, cancel_pill) = transition_on_focus_mode_changed(
        current.status,
        current.current_zoom,
        TabPresence::from_open_tabs(current.has_open_tabs),
        FocusModePresence::from_active(active),
    );
    if cancel_pill {
        let _ = imp.zoom.timers.focus_pill.invalidate();
    }
    if !active {
        imp.zoom.focus_column_after_paint.clear();
    }
    let mut updated = current;
    updated.status = next_status;
    updated.pill = next_pill;
    imp.zoom.runtime.set(updated);
    project_status_indicator(window, next_status);
    project_focus_mode_pill(window, next_pill);
}

pub(super) fn reset_from_indicator(window: &LushtextWindow) {
    settings_writes::set_uint(keys::ZOOM_LEVEL, ZOOM_DEFAULT);
    window.focus_active_document_surface();
}

fn sync_action_enablement(window: &LushtextWindow, zoom: u32) {
    let enablement = zoom_actions_enabled(zoom);
    for (name, enabled) in [
        ("zoom-in", enablement.zoom_in),
        ("zoom-out", enablement.zoom_out),
        ("zoom-reset", enablement.zoom_reset),
    ] {
        if let Some(action) = window
            .lookup_action(name)
            .and_then(|action| action.downcast::<gio::SimpleAction>().ok())
        {
            action.set_enabled(enabled);
        }
    }
}

fn apply_zoom_timers(window: &LushtextWindow, plan: &super::policy::ZoomTransitionPlan) {
    let timers = &window.imp().zoom.timers;
    match plan.highlight_timer {
        TimerDirective::Keep => {}
        TimerDirective::Cancel => {
            let _ = timers.highlight.invalidate();
        }
        TimerDirective::Arm => {
            let duration = Duration::from_millis(highlight_duration_ms());
            timers.highlight.arm(window, duration, |window, _| {
                let mut runtime = window.imp().zoom.runtime.get();
                runtime.status = transition_on_highlight_elapsed(runtime.status);
                window.imp().zoom.runtime.set(runtime);
                project_status_indicator(&window, runtime.status);
            });
        }
    }

    match plan.linger_timer {
        TimerDirective::Keep => {}
        TimerDirective::Cancel => {
            let _ = timers.linger.invalidate();
        }
        TimerDirective::Arm => {
            let duration = Duration::from_millis(linger_duration_ms());
            timers.linger.arm(window, duration, |window, _| {
                let mut runtime = window.imp().zoom.runtime.get();
                runtime.status = transition_on_linger_elapsed(runtime.status, runtime.current_zoom);
                window.imp().zoom.runtime.set(runtime);
                project_status_indicator(&window, runtime.status);
            });
        }
    }

    match plan.pill_timer {
        TimerDirective::Keep => {}
        TimerDirective::Cancel => {
            let _ = timers.focus_pill.invalidate();
        }
        TimerDirective::Arm => {
            let duration = Duration::from_millis(focus_pill_duration_ms());
            timers.focus_pill.arm(window, duration, |window, _| {
                let mut runtime = window.imp().zoom.runtime.get();
                runtime.pill.revealed = false;
                window.imp().zoom.runtime.set(runtime);
                project_focus_mode_pill(&window, runtime.pill);
            });
        }
    }
}

fn refresh_focus_mode_columns_after_zoom_now(window: &LushtextWindow) {
    if let Some(tab_view) = window.imp().tab_view.try_get() {
        for index in 0..tab_view.n_pages() {
            if let Ok(editor) = tab_view
                .nth_page(index)
                .child()
                .downcast::<LushtextEditorPage>()
            {
                editor.refresh_focus_mode_readable_column();
            }
        }
    }
    window.refresh_focus_mode_preview_column();
}

fn refresh_focus_mode_columns_after_zoom(window: &LushtextWindow) {
    refresh_focus_mode_columns_after_zoom_now(window);
    let weak = window.downgrade();
    glib::idle_add_local_once(move || {
        let Some(window) = weak.upgrade() else {
            return;
        };
        if !window.imp().shell_flags().is_disposing() && window.is_focus_mode_active() {
            refresh_focus_mode_columns_after_zoom_now(&window);
        }
    });
    if let Some(clock) = window.frame_clock() {
        let weak = window.downgrade();
        let id = clock.connect_after_paint(move |_| {
            let Some(window) = weak.upgrade() else {
                return;
            };
            window.imp().zoom.focus_column_after_paint.clear();
            if window.imp().shell_flags().is_disposing() || !window.is_focus_mode_active() {
                return;
            }
            let weak_idle = window.downgrade();
            glib::idle_add_local_once(move || {
                let Some(window) = weak_idle.upgrade() else {
                    return;
                };
                if !window.imp().shell_flags().is_disposing() && window.is_focus_mode_active() {
                    refresh_focus_mode_columns_after_zoom_now(&window);
                }
            });
        });
        window
            .imp()
            .zoom
            .focus_column_after_paint
            .replace(&clock, id);
    }
}

fn resync_active_editor_minimap_now(window: &LushtextWindow) {
    if window.imp().shell_flags().is_disposing() {
        return;
    }
    if let Some(editor) = window.active_editor()
        && editor.is_mapped()
        && editor.source_view().is_mapped()
        && editor.view_shows_document()
    {
        if !editor.restyle_pending() {
            editor.sync_minimap_view_geometry();
            editor.schedule_dynamic_overscroll_update();
        }
        editor.schedule_minimap_refresh();
    }
}

fn schedule_active_editor_geometry_resync_after_zoom(window: &LushtextWindow) {
    if window.imp().shell_flags().is_disposing() {
        return;
    }
    if let Some(editor) = window.active_editor()
        && editor.is_mapped()
        && editor.source_view().is_mapped()
        && editor.view_shows_document()
    {
        // Hold debounced minimap readiness while layout settles without forcing
        // pre-paint `iter_location` validation before CSS/font swap completes.
        editor.schedule_minimap_refresh();
    }
    let Some(clock) = window.frame_clock() else {
        if !crate::ui::font_zoom::swap_pending() {
            let weak_idle = window.downgrade();
            glib::idle_add_local_once(move || {
                if let Some(window) = weak_idle.upgrade() {
                    resync_active_editor_minimap_now(&window);
                }
            });
        }
        return;
    };
    let weak = window.downgrade();
    let id = clock.connect_after_paint(move |_| {
        let Some(window) = weak.upgrade() else {
            return;
        };
        if window.imp().shell_flags().is_disposing() {
            window.imp().zoom.minimap_resync_after_paint.clear();
            return;
        }
        if crate::ui::font_zoom::swap_pending() {
            return;
        }
        window.imp().zoom.minimap_resync_after_paint.clear();
        let weak_idle = window.downgrade();
        glib::idle_add_local_once(move || {
            if let Some(window) = weak_idle.upgrade() {
                resync_active_editor_minimap_now(&window);
            }
        });
    });
    window
        .imp()
        .zoom
        .minimap_resync_after_paint
        .replace(&clock, id);
}

fn announce_zoom_change(window: &LushtextWindow, zoom: u32) {
    let text = format!("Zoom {zoom}%");
    if let Some(status_bar) = window.imp().status_bar.try_get()
        && status_bar.announce_workflow_update(AnnouncementLane::StatusUpdate, "zoom-level", &text)
    {
        let mut runtime = window.imp().zoom.runtime.get();
        runtime.announcements = runtime.announcements.saturating_add(1);
        window.imp().zoom.runtime.set(runtime);
        window.imp().zoom.last_announcement.replace(Some(text));
    }
}

fn read_scroll_event(ctrl: &gtk4::EventControllerScroll) -> (bool, ScrollUnit) {
    #[cfg(feature = "test-utils")]
    match scroll_input_override() {
        ZoomScrollInputOverride::Live => {}
        ZoomScrollInputOverride::WithCtrl(unit) => return (true, unit),
        ZoomScrollInputOverride::WithoutCtrl(unit) => return (false, unit),
    }

    let ctrl_held = ctrl
        .current_event_state()
        .contains(gdk::ModifierType::CONTROL_MASK);
    let unit = match ctrl.unit() {
        gdk::ScrollUnit::Wheel => ScrollUnit::Wheel,
        _ => ScrollUnit::Surface,
    };
    (ctrl_held, unit)
}

fn f64_to_milli_i32(value: f64) -> i32 {
    if !value.is_finite() {
        return 0;
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "GTK scroll delta scaled into bounded i32 milli-units at adapter boundary"
    )]
    let milli = (value * f64::from(SCROLL_UNITS_PER_MILLI))
        .round()
        .clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
    milli
}

fn scale_to_milli(scale: f64) -> Option<u32> {
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "GTK pinch scale normalized into bounded u32 milli-scale at adapter boundary"
    )]
    let milli = (scale * f64::from(PINCH_SCALE_UNIT_MILLI))
        .round()
        .clamp(1.0, f64::from(u16::MAX)) as u32;
    Some(milli)
}

fn highlight_duration_ms() -> u64 {
    #[cfg(feature = "test-utils")]
    {
        super::test_policy::highlight_duration_ms(ZOOM_HIGHLIGHT_DURATION_MS)
    }
    #[cfg(not(feature = "test-utils"))]
    {
        ZOOM_HIGHLIGHT_DURATION_MS
    }
}

fn linger_duration_ms() -> u64 {
    #[cfg(feature = "test-utils")]
    {
        super::test_policy::linger_duration_ms(ZOOM_LINGER_DURATION_MS)
    }
    #[cfg(not(feature = "test-utils"))]
    {
        ZOOM_LINGER_DURATION_MS
    }
}

fn focus_pill_duration_ms() -> u64 {
    #[cfg(feature = "test-utils")]
    {
        super::test_policy::focus_pill_duration_ms(FOCUS_MODE_ZOOM_PILL_DURATION_MS)
    }
    #[cfg(not(feature = "test-utils"))]
    {
        FOCUS_MODE_ZOOM_PILL_DURATION_MS
    }
}
