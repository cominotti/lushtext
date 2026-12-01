// SPDX-License-Identifier: GPL-3.0-or-later

//! Role: evidence surface — `WFR-ZOOM`'s single observable state, `test-utils`-gated.
//!
//! * **Side-effect free.** Reading [`zoom_evidence`] reads plain `Cell`s, weak
//!   menu handles, action `enabled` states, and `try_get()` template children; it
//!   arms no timers and mutates no GSettings or widgets.
//! * **Disposal honest.** Template children (`status_bar`, `focus_mode_zoom_revealer`,
//!   `focus_mode_zoom_label`) and cleared menu handles are read via `try_get()`,
//!   returning `false`/empty values after `dispose()` rather than panicking.
//! * **No borrow-time re-entrancy.** Every `Ref` (`menu`, `last_announcement`) is
//!   dropped before assembling `ZoomEvidence`.
//! * **No materialization.** Inspects existing template children only.

use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk4::gio;
use gtk4::prelude::*;

use super::super::LushtextWindow;
use super::policy::{FocusModePillState, StatusZoomPhase};
use crate::ui::status_bar::ZoomIndicatorSnapshot;

/// Typed observable snapshot of `WFR-ZOOM` on one `LushtextWindow`.
#[derive(Clone, Debug, Eq, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "read-only workflow evidence DTO"
)]
pub struct ZoomEvidence {
    /// Active clamped zoom percentage recorded by the workflow.
    pub zoom_level: u32,
    /// Primary menu button label (empty once disposed).
    pub menu_label: String,
    /// Primary menu `+` button sensitivity.
    pub menu_zoom_in_sensitive: bool,
    /// Primary menu `−` button sensitivity.
    pub menu_zoom_out_sensitive: bool,
    /// Enablement of `win.zoom-in`.
    pub zoom_in_action_enabled: bool,
    /// Enablement of `win.zoom-out`.
    pub zoom_out_action_enabled: bool,
    /// Enablement of `win.zoom-reset`.
    pub zoom_reset_action_enabled: bool,
    /// Workflow phase of the status-bar indicator.
    pub status_phase: StatusZoomPhase,
    /// Live `reveals-child` property on `status_bar.zoom_revealer`.
    pub status_revealer_revealed: bool,
    /// Live `visible` property on `status_bar.zoom_container`.
    pub status_container_visible: bool,
    /// Live `sensitive` property on `status_bar.zoom_button`.
    pub status_button_sensitive: bool,
    /// Live `can-focus` property on `status_bar.zoom_button`.
    pub status_button_can_focus: bool,
    /// Live `accessible-hidden` state on `status_bar.zoom_button`.
    pub status_button_accessible_hidden: bool,
    /// Live `.zoom-highlight` CSS class on `status_bar.zoom_button`.
    pub status_button_highlighted: bool,
    /// Live label on `status_bar.zoom_button`.
    pub status_button_label: String,
    /// Whether the status-bar highlight cleanup timer is currently armed.
    pub status_highlight_timer_armed: bool,
    /// Whether the `100%` linger collapse timer is currently armed.
    pub status_linger_timer_armed: bool,
    /// Workflow phase of the Focus Mode overlay pill.
    pub focus_pill: FocusModePillState,
    /// Live `reveals-child` property on `focus_mode_zoom_revealer`.
    pub focus_pill_revealed: bool,
    /// Live label on `focus_mode_zoom_label`.
    pub focus_pill_label: String,
    /// Live `accessible-hidden` state on `focus_mode_zoom_label`.
    pub focus_pill_accessible_hidden: bool,
    /// Live `can-target` property on `focus_mode_zoom_revealer`.
    pub focus_pill_can_target: bool,
    /// Whether the Focus Mode pill auto-hide timer is currently armed.
    pub focus_pill_timer_armed: bool,
    /// Number of throttled screen-reader zoom announcements accepted.
    pub announcements: u32,
    /// Latest accepted zoom announcement text, if any.
    pub last_announcement: Option<String>,
}

/// Inspect `WFR-ZOOM` state on `window` without side effects or panics after dispose.
#[must_use]
pub fn zoom_evidence(window: &LushtextWindow) -> ZoomEvidence {
    let imp = window.imp();
    let runtime = imp.zoom.runtime.get();
    let (menu_label, menu_zoom_in_sensitive, menu_zoom_out_sensitive) =
        imp.zoom.menu.borrow().as_ref().map_or_else(
            || (String::new(), false, false),
            super::controls::ZoomMenuControls::snapshot,
        );
    let last_announcement = imp.zoom.last_announcement.borrow().clone();

    let action_enabled = |name: &str| {
        window
            .lookup_action(name)
            .and_then(|action| action.downcast::<gio::SimpleAction>().ok())
            .is_some_and(|action| action.is_enabled())
    };

    let disposing = imp.shell_flags().is_disposing();
    let status_snap = if disposing {
        ZoomIndicatorSnapshot::default()
    } else {
        imp.status_bar
            .try_get()
            .map_or_else(ZoomIndicatorSnapshot::default, |bar| {
                bar.zoom_indicator_snapshot()
            })
    };

    let focus_pill_revealed = !disposing
        && imp
            .focus_mode_zoom_revealer
            .try_get()
            .is_some_and(|revealer| revealer.reveals_child());
    let focus_pill_can_target = !disposing
        && imp
            .focus_mode_zoom_revealer
            .try_get()
            .is_some_and(|revealer| revealer.can_target());
    let (focus_pill_label, focus_pill_accessible_hidden) = if disposing {
        (String::new(), true)
    } else {
        imp.focus_mode_zoom_label
            .try_get()
            .map_or((String::new(), true), |label| {
                (
                    label.label().to_string(),
                    gtk4::test_accessible_has_state(&label, gtk4::AccessibleState::Hidden),
                )
            })
    };

    ZoomEvidence {
        zoom_level: runtime.current_zoom,
        menu_label,
        menu_zoom_in_sensitive,
        menu_zoom_out_sensitive,
        zoom_in_action_enabled: action_enabled("zoom-in"),
        zoom_out_action_enabled: action_enabled("zoom-out"),
        zoom_reset_action_enabled: action_enabled("zoom-reset"),
        status_phase: runtime.status,
        status_revealer_revealed: status_snap.revealer_revealed,
        status_container_visible: status_snap.container_visible,
        status_button_sensitive: status_snap.button_sensitive,
        status_button_can_focus: status_snap.button_can_focus,
        status_button_accessible_hidden: status_snap.button_accessible_hidden,
        status_button_highlighted: status_snap.button_highlighted,
        status_button_label: status_snap.button_label,
        status_highlight_timer_armed: imp.zoom.timers.highlight.is_armed(),
        status_linger_timer_armed: imp.zoom.timers.linger.is_armed(),
        focus_pill: runtime.pill,
        focus_pill_revealed,
        focus_pill_label,
        focus_pill_accessible_hidden,
        focus_pill_can_target,
        focus_pill_timer_armed: imp.zoom.timers.focus_pill.is_armed(),
        announcements: runtime.announcements,
        last_announcement,
    }
}
