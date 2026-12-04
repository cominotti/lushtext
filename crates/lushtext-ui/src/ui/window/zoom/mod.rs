// SPDX-License-Identifier: GPL-3.0-or-later

//! Global zoom workflow (`WFR-ZOOM`) — narrative facade.
//!
//! Coordinates the primary menu zoom row, the persistent non-default status-bar
//! zoom indicator, the ephemeral Focus Mode zoom pill, `Ctrl+Scroll` and
//! two-finger touchpad pinch gestures on editor and Markdown preview surfaces,
//! and action enablement across windows.
//!
//! ## Stages
//!
//! 1. **Action & control setup** (`execution::setup_zoom_actions`,
//!    `execution::setup_zoom_controls`): register `win.zoom-in`, `win.zoom-out`,
//!    and `win.zoom-reset`, seed enablement from `policy::zoom_actions_enabled`,
//!    build the hamburger row and status-bar click handler (`controls.rs`), and
//!    subscribe weakly to `keys::ZOOM_LEVEL` via `settings_writes`.
//! 2. **Gesture capture** (`execution::install_surface_zoom_gestures`): attached
//!    once per `LushtextEditorPage` and `LushtextMarkdownPreview` scroller.
//!    `PropagationPhase::Capture` `EventControllerScroll` (`BOTH_AXES`, non-kinetic)
//!    passes non-`Ctrl` events through untouched and accumulates `Ctrl+Scroll`
//!    deltas in integer milli-units (`policy::accumulate_scroll_delta`).
//!    `GtkGestureZoom` quantizes touchpad pinch scales onto the preloaded `10%`
//!    CSS grid with deadzone and hysteresis (`policy::quantize_pinch_zoom`).
//! 3. **Projection & layout refresh** (`execution::on_zoom_level_changed`):
//!    transitions status-bar and Focus Mode pill phases (`policy::transition_on_zoom_changed`),
//!    updates widgets (`controls.rs`), recalculates active Focus Mode readable
//!    columns and preview code-block widths, schedules post-paint active-tab
//!    minimap and overscroll geometry resynchronization, and emits throttled speech updates.
//!    **Inversions:**
//!    - the ~400 ms indicator highlight clears in `ZoomTimers::highlight`;
//!    - the ~1000 ms non-interactive `100%` linger collapses in `ZoomTimers::linger`;
//!    - the ~1200 ms Focus Mode bottom-right pill hides in `ZoomTimers::focus_pill`.
//! 4. **Shell handoffs** (`sync_zoom_status_for_tabs`, `handle_focus_mode_zoom_transition`,
//!    `reset_from_indicator`): preserve linger across tab switches, cancel linger and
//!    hide immediately when zero tabs remain, hand off cleanly on Focus Mode exit,
//!    and return keyboard focus to the active editor or preview-only document on
//!    indicator click.
//!
//! ## Role home
//!
//! **Per-workflow subdirectory** `crates/lushtext-ui/src/ui/window/zoom/`:
//!
//! | Module | Role |
//! | --- | --- |
//! | `mod.rs` (this file) | narrative facade |
//! | `policy.rs` | pure integer policy (`#![forbid(clippy::float_arithmetic, clippy::disallowed_methods)]`) |
//! | `execution.rs` | coordination (`execution`): state, timers, GSettings sync, gesture capture, announcements |
//! | `evidence.rs` | evidence surface (`test-utils`) |
//! | `test_policy.rs` | test-only timing and synthetic scroll overrides (`test-utils`) |
//! | `controls.rs` | **called presentation surface, not a role**: menu `[−] [100%] [+]`, status indicator, Focus Mode pill |

pub mod policy;

mod controls;
mod execution;

#[cfg(feature = "test-utils")]
pub mod evidence;
#[cfg(feature = "test-utils")]
pub mod test_policy;

pub(crate) use execution::{ZoomState, install_surface_zoom_gestures};

use glib::subclass::prelude::ObjectSubclassIsExt;

use super::LushtextWindow;

impl LushtextWindow {
    /// Register `zoom-in`, `zoom-out`, and `zoom-reset` actions and initial enablement.
    pub(super) fn setup_zoom_actions(&self) {
        execution::setup_zoom_actions(self);
    }

    /// Build zoom presentation controls and subscribe to global `zoom-level` updates.
    pub(super) fn setup_zoom_controls(&self) {
        execution::setup_zoom_controls(self);
    }

    /// Synchronize status-bar zoom indicator visibility when active tab presence changes.
    pub(super) fn sync_zoom_status_for_tabs(&self, has_open_tabs: bool) {
        execution::sync_for_tabs(self, has_open_tabs);
    }

    /// Synchronize zoom indicators on Focus Mode entry or exit.
    pub(in crate::ui::window) fn handle_focus_mode_zoom_transition(&self, active: bool) {
        execution::on_focus_mode_changed(self, active);
    }

    /// Reset zoom to `100%` and return keyboard focus to the active document surface.
    pub(super) fn reset_zoom_from_indicator(&self) {
        execution::reset_from_indicator(self);
    }

    /// Current clamped zoom percentage (`WFR-ZOOM` production accessor).
    pub(crate) fn current_zoom_level(&self) -> u32 {
        self.imp().zoom.runtime.get().current_zoom
    }
}
