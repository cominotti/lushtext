// SPDX-License-Identifier: GPL-3.0-or-later

//! Role: pure policy — `WFR-ZOOM`'s pure integer decisions.
//!
//! Covers the indicator highlight/linger state machine, the Focus Mode zoom
//! pill state machine, action enablement, `Ctrl+Scroll` milli-unit delta
//! accumulation, and two-finger pinch quantization onto the preloaded `10%`
//! CSS grid. Holds zero GTK/GLib/GIO/Adwaita/GtkSourceView imports and zero
//! floating-point arithmetic.

#![forbid(clippy::float_arithmetic, clippy::disallowed_methods)]

pub use crate::ui::font_zoom::policy::{ZOOM_DEFAULT, ZOOM_MAX, ZOOM_MIN, ZOOM_STEP, clamp_zoom};

/// Highlight duration for status-bar zoom changes (~400 ms).
///
/// Kind: out: time; brief visual confirmation on zoom transitions.
pub const ZOOM_HIGHLIGHT_DURATION_MS: u64 = 400;

/// Linger duration at `100%` before collapsing the status-bar indicator (~1000 ms).
///
/// Kind: out: time; confirms return to default zoom before hiding.
pub const ZOOM_LINGER_DURATION_MS: u64 = 1_000;

/// Reveal duration for the ephemeral bottom-right Focus Mode zoom pill (~1200 ms).
///
/// Kind: out: time; long enough to scan without lingering in Focus Mode.
pub const FOCUS_MODE_ZOOM_PILL_DURATION_MS: u64 = 1_200;

/// Conversion factor from GTK float event deltas to integer milli-units.
pub const SCROLL_UNITS_PER_MILLI: i32 = 1_000;

/// Wheel-scroll milli-units required for one `10%` zoom step (`1.0` wheel unit).
pub const WHEEL_SCROLL_STEP_MILLI: i32 = 1_000;

/// Surface (touchpad) scroll milli-pixels required for one `10%` zoom step (`32 px`).
pub const SURFACE_SCROLL_STEP_MILLI: i32 = 32_000;

/// Pinch unit scale (`1.0x`) in milli-scale (`1_000`).
pub const PINCH_SCALE_UNIT_MILLI: u32 = 1_000;

/// Initial pinch deadzone (`±5%` = `50` milli-scale around `1.0x`) before leaving `base_zoom`.
pub const PINCH_DEADZONE_MILLI: u32 = 50;

/// Step hysteresis (`±2%` = `20` milli-scale) around grid midpoints once past deadzone.
pub const PINCH_HYSTERESIS_MILLI: u32 = 20;

const PERCENT_MILLI_UNIT: u32 = 1_000;
const GRID_STEP_MILLI: u32 = ZOOM_STEP * PERCENT_MILLI_UNIT;
const HALF_GRID_MILLI: u32 = GRID_STEP_MILLI / 2;

/// Input device unit reported by `GtkEventControllerScroll`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScrollUnit {
    /// Discrete mouse wheel / notched scroll (`1_000` milli-units per step).
    Wheel,
    /// Touchpad / pixel surface scroll (`32_000` milli-px per step).
    Surface,
}

/// Pure result of accumulating one `Ctrl+Scroll` delta event.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ScrollAccumulation {
    /// Discrete `10%` zoom steps crossed by this event (`> 0` zoom in, `< 0` zoom out).
    pub steps: i32,
    /// Unspent signed remainder in milli-units after emitting `steps`.
    pub next_accumulator_milli: i32,
}

/// Enablement for `(win.zoom-in, win.zoom-out, win.zoom-reset)`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ZoomActionsEnabled {
    /// True while zoom is strictly below `ZOOM_MAX`.
    pub zoom_in: bool,
    /// True while zoom is strictly above `ZOOM_MIN`.
    pub zoom_out: bool,
    /// Reset remains always available so users can force-reapply 100%.
    pub zoom_reset: bool,
}

/// Observable visibility phase of the normal-mode status-bar zoom indicator.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum StatusZoomPhase {
    /// Collapsed and concealed from pointer, keyboard focus, and accessibility tree.
    #[default]
    Hidden,
    /// Persistingly displayed while at least one tab is open and `zoom != 100`.
    Visible {
        /// Clamped active zoom percentage (`50..=400`, never `100`).
        zoom: u32,
        /// Whether the brief local change highlight is active.
        highlighted: bool,
    },
    /// Non-interactive `100%` confirmation lingered briefly before smooth collapse.
    LingeringAtDefault {
        /// Whether the brief local change highlight is still active during linger.
        highlighted: bool,
    },
}

impl StatusZoomPhase {
    /// Whether the status-bar button is interactive and focusable (`Visible` only).
    #[cfg(test)]
    #[must_use]
    pub const fn is_interactive(self) -> bool {
        matches!(self, Self::Visible { .. })
    }

    /// Whether the local change highlight CSS class should be active.
    #[must_use]
    pub const fn is_highlighted(self) -> bool {
        match self {
            Self::Hidden => false,
            Self::Visible { highlighted, .. } | Self::LingeringAtDefault { highlighted } => {
                highlighted
            }
        }
    }
}

/// Scheduling directive for one zoom presentation timer.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TimerDirective {
    /// Leave the timer untouched.
    #[default]
    Keep,
    /// Arm or refresh the timer with its configured duration.
    Arm,
    /// Cancel any pending timer invocation.
    Cancel,
}

/// Whether the shell currently hosts at least one open tab.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TabPresence {
    /// Zero tabs open; status-bar zoom indicator remains hidden.
    Empty,
    /// One or more tabs open.
    Open,
}

impl TabPresence {
    /// Convert a raw `has_open_tabs` flag into `TabPresence`.
    #[must_use]
    pub const fn from_open_tabs(has_open_tabs: bool) -> Self {
        if has_open_tabs {
            Self::Open
        } else {
            Self::Empty
        }
    }
}

/// Whether Focus Mode is currently active on the shell.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FocusModePresence {
    /// Normal workspace chrome.
    Normal,
    /// Focus Mode active; chrome hidden, ephemeral overlay pill active.
    Active,
}

impl FocusModePresence {
    /// Convert a raw `focus_mode_active` flag into `FocusModePresence`.
    #[must_use]
    pub const fn from_active(active: bool) -> Self {
        if active { Self::Active } else { Self::Normal }
    }
}

/// Observable state of the bottom-right Focus Mode ephemeral zoom pill.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FocusModePillState {
    /// Whether the pill revealer should reveal the pill.
    pub revealed: bool,
    /// Zoom percentage currently shown when `revealed`.
    pub zoom: u32,
}

/// Pure effects returned by zoom presentation transitions.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ZoomTransitionPlan {
    /// Next status-bar phase.
    pub status: StatusZoomPhase,
    /// Next Focus Mode pill phase.
    pub pill: FocusModePillState,
    /// Directive for the ~400 ms highlight cleanup timer.
    pub highlight_timer: TimerDirective,
    /// Directive for the ~1000 ms linger collapse timer.
    pub linger_timer: TimerDirective,
    /// Directive for the ~1200 ms Focus Mode pill hide timer.
    pub pill_timer: TimerDirective,
}

/// Return enablement flags for the three zoom window actions at `zoom`.
#[must_use]
pub const fn zoom_actions_enabled(zoom: u32) -> ZoomActionsEnabled {
    let zoom = clamp_zoom(zoom);
    ZoomActionsEnabled {
        zoom_in: zoom < ZOOM_MAX,
        zoom_out: zoom > ZOOM_MIN,
        zoom_reset: true,
    }
}

/// Step `zoom` by `delta_steps * ZOOM_STEP`, clamping cleanly to `ZOOM_MIN..=ZOOM_MAX`.
#[must_use]
pub fn step_zoom_by(zoom: u32, delta_steps: i32) -> u32 {
    let base = i32::try_from(clamp_zoom(zoom)).unwrap_or(100);
    let step = i32::try_from(ZOOM_STEP).unwrap_or(10);
    let min_i32 = i32::try_from(ZOOM_MIN).unwrap_or(50);
    let max_i32 = i32::try_from(ZOOM_MAX).unwrap_or(400);
    let delta = delta_steps.saturating_mul(step);
    let next = base.saturating_add(delta).clamp(min_i32, max_i32);
    u32::try_from(next).unwrap_or(ZOOM_DEFAULT)
}

/// Return the scroll accumulator threshold in milli-units for `unit`.
#[must_use]
pub const fn scroll_threshold_milli(unit: ScrollUnit) -> i32 {
    match unit {
        ScrollUnit::Wheel => WHEEL_SCROLL_STEP_MILLI,
        ScrollUnit::Surface => SURFACE_SCROLL_STEP_MILLI,
    }
}

/// Accumulate a `Ctrl+Scroll` delta event in integer milli-units.
///
/// Resets the accumulator when `ctrl_held` is false or scroll direction reverses.
/// Consumes horizontal leak by picking the dominant axis when scrolling diagonally.
#[must_use]
pub fn accumulate_scroll_delta(
    ctrl_held: bool,
    unit: ScrollUnit,
    dx_milli: i32,
    dy_milli: i32,
    accumulator_milli: i32,
) -> ScrollAccumulation {
    if !ctrl_held {
        return ScrollAccumulation::default();
    }
    let abs_dy = dy_milli.saturating_abs();
    let abs_dx = dx_milli.saturating_abs();
    let primary = if abs_dy >= abs_dx { dy_milli } else { dx_milli };
    // Negative GTK scroll delta (scroll up) increases zoom.
    let signed = primary.saturating_neg();
    if signed == 0 {
        return ScrollAccumulation {
            steps: 0,
            next_accumulator_milli: accumulator_milli,
        };
    }
    let reversed = (accumulator_milli > 0 && signed < 0) || (accumulator_milli < 0 && signed > 0);
    let effective_acc = if reversed { 0 } else { accumulator_milli };
    let total = effective_acc.saturating_add(signed);
    let threshold = scroll_threshold_milli(unit);
    ScrollAccumulation {
        steps: total / threshold,
        next_accumulator_milli: total % threshold,
    }
}

/// Quantize a two-finger pinch gesture scale (in milli-scale, `1_000 = 1.0x`)
/// onto the preloaded `10%` zoom grid (`50..=400`) with `±5%` deadzone around
/// `base_zoom` and `±2%` step hysteresis around grid midpoints.
#[must_use]
pub fn quantize_pinch_zoom(base_zoom: u32, current_zoom: u32, scale_milli: u32) -> u32 {
    let base = clamp_zoom(base_zoom);
    let current = clamp_zoom(current_zoom);
    if scale_milli == 0 {
        return current;
    }

    if current == base && scale_milli.abs_diff(PINCH_SCALE_UNIT_MILLI) <= PINCH_DEADZONE_MILLI {
        return base;
    }

    let target_milli = base.saturating_mul(scale_milli);
    let candidate = clamp_zoom(
        target_milli
            .saturating_add(HALF_GRID_MILLI)
            .checked_div(GRID_STEP_MILLI)
            .unwrap_or(0)
            .saturating_mul(ZOOM_STEP),
    );

    if current == base {
        return candidate;
    }

    let hyst_milli = base.saturating_mul(PINCH_HYSTERESIS_MILLI);
    if candidate > current {
        let adjusted = target_milli.saturating_sub(hyst_milli);
        let stepped = adjusted
            .saturating_add(HALF_GRID_MILLI)
            .checked_div(GRID_STEP_MILLI)
            .unwrap_or(0)
            .saturating_mul(ZOOM_STEP);
        clamp_zoom(stepped).max(current)
    } else if candidate < current {
        let adjusted = target_milli.saturating_add(hyst_milli);
        let stepped = adjusted
            .saturating_add(HALF_GRID_MILLI.saturating_sub(1))
            .checked_div(GRID_STEP_MILLI)
            .unwrap_or(0)
            .saturating_mul(ZOOM_STEP);
        clamp_zoom(stepped).min(current)
    } else {
        current
    }
}

/// Transition status-bar indicator and Focus Mode pill on a `zoom-level` change.
#[must_use]
pub fn transition_on_zoom_changed(
    prev_status: StatusZoomPhase,
    prev_zoom: u32,
    new_zoom: u32,
    tabs: TabPresence,
    focus_mode: FocusModePresence,
) -> ZoomTransitionPlan {
    let new_zoom = clamp_zoom(new_zoom);
    let prev_zoom = clamp_zoom(prev_zoom);

    let (status, highlight_timer, linger_timer) = if matches!(tabs, TabPresence::Empty) {
        (
            StatusZoomPhase::Hidden,
            TimerDirective::Cancel,
            TimerDirective::Cancel,
        )
    } else if new_zoom != ZOOM_DEFAULT {
        (
            StatusZoomPhase::Visible {
                zoom: new_zoom,
                highlighted: true,
            },
            TimerDirective::Arm,
            TimerDirective::Cancel,
        )
    } else if prev_zoom != ZOOM_DEFAULT
        || matches!(prev_status, StatusZoomPhase::LingeringAtDefault { .. })
    {
        (
            StatusZoomPhase::LingeringAtDefault { highlighted: true },
            TimerDirective::Arm,
            TimerDirective::Arm,
        )
    } else {
        (
            StatusZoomPhase::Hidden,
            TimerDirective::Cancel,
            TimerDirective::Cancel,
        )
    };

    let (pill, pill_timer) =
        if matches!(focus_mode, FocusModePresence::Active) && new_zoom != prev_zoom {
            (
                FocusModePillState {
                    revealed: true,
                    zoom: new_zoom,
                },
                TimerDirective::Arm,
            )
        } else if matches!(focus_mode, FocusModePresence::Normal) {
            (
                FocusModePillState {
                    revealed: false,
                    zoom: new_zoom,
                },
                TimerDirective::Cancel,
            )
        } else {
            (
                FocusModePillState {
                    revealed: false,
                    zoom: new_zoom,
                },
                TimerDirective::Keep,
            )
        };

    ZoomTransitionPlan {
        status,
        pill,
        highlight_timer,
        linger_timer,
        pill_timer,
    }
}

/// Transition status-bar indicator when tab count becomes empty or non-empty.
///
/// Closing the last tab hides the indicator immediately and cancels any linger;
/// switching between open tabs preserves an active `100%` linger.
#[must_use]
pub const fn transition_on_tab_presence(
    prev_status: StatusZoomPhase,
    current_zoom: u32,
    has_open_tabs: bool,
) -> (StatusZoomPhase, bool, bool) {
    let zoom = clamp_zoom(current_zoom);
    if !has_open_tabs {
        return (StatusZoomPhase::Hidden, true, true);
    }
    let next = match prev_status {
        StatusZoomPhase::LingeringAtDefault { highlighted } if zoom == ZOOM_DEFAULT => {
            StatusZoomPhase::LingeringAtDefault { highlighted }
        }
        _ if zoom != ZOOM_DEFAULT => StatusZoomPhase::Visible {
            zoom,
            highlighted: prev_status.is_highlighted(),
        },
        _ => StatusZoomPhase::Hidden,
    };
    (next, false, false)
}

/// Transition indicator and pill when Focus Mode is entered or exited.
///
/// Entering Focus Mode without changing zoom leaves the pill hidden.
/// Exiting Focus Mode hides the pill immediately and hands off non-default zoom
/// persistently to the status bar.
#[must_use]
pub const fn transition_on_focus_mode_changed(
    prev_status: StatusZoomPhase,
    current_zoom: u32,
    tabs: TabPresence,
    focus_mode: FocusModePresence,
) -> (StatusZoomPhase, FocusModePillState, bool) {
    let zoom = clamp_zoom(current_zoom);
    let pill = FocusModePillState {
        revealed: false,
        zoom,
    };
    let cancel_pill_timer = true;
    let status = match (tabs, focus_mode) {
        (TabPresence::Empty, _) => StatusZoomPhase::Hidden,
        (TabPresence::Open, FocusModePresence::Active) => {
            if zoom == ZOOM_DEFAULT {
                prev_status
            } else {
                StatusZoomPhase::Visible {
                    zoom,
                    highlighted: prev_status.is_highlighted(),
                }
            }
        }
        (TabPresence::Open, FocusModePresence::Normal) => {
            if zoom == ZOOM_DEFAULT {
                StatusZoomPhase::Hidden
            } else {
                StatusZoomPhase::Visible {
                    zoom,
                    highlighted: false,
                }
            }
        }
    };
    (status, pill, cancel_pill_timer)
}

/// Return the phase once the highlight timer expires.
#[must_use]
pub const fn transition_on_highlight_elapsed(phase: StatusZoomPhase) -> StatusZoomPhase {
    match phase {
        StatusZoomPhase::Hidden => StatusZoomPhase::Hidden,
        StatusZoomPhase::Visible { zoom, .. } => StatusZoomPhase::Visible {
            zoom,
            highlighted: false,
        },
        StatusZoomPhase::LingeringAtDefault { .. } => {
            StatusZoomPhase::LingeringAtDefault { highlighted: false }
        }
    }
}

/// Return the phase once the `100%` linger timer expires.
#[must_use]
pub const fn transition_on_linger_elapsed(
    phase: StatusZoomPhase,
    current_zoom: u32,
) -> StatusZoomPhase {
    let zoom = clamp_zoom(current_zoom);
    match phase {
        StatusZoomPhase::LingeringAtDefault { .. } if zoom == ZOOM_DEFAULT => {
            StatusZoomPhase::Hidden
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn action_enablement_tracks_bounds() {
        assert_eq!(
            zoom_actions_enabled(ZOOM_MIN),
            ZoomActionsEnabled {
                zoom_in: true,
                zoom_out: false,
                zoom_reset: true,
            }
        );
        assert_eq!(
            zoom_actions_enabled(ZOOM_DEFAULT),
            ZoomActionsEnabled {
                zoom_in: true,
                zoom_out: true,
                zoom_reset: true,
            }
        );
        assert_eq!(
            zoom_actions_enabled(ZOOM_MAX),
            ZoomActionsEnabled {
                zoom_in: false,
                zoom_out: true,
                zoom_reset: true,
            }
        );
    }

    #[test]
    fn wheel_and_surface_scroll_accumulation_and_resets() {
        // Discrete wheel step up (`dy = -1.0 -> -1000 milli`) zooms in once.
        assert_eq!(
            accumulate_scroll_delta(true, ScrollUnit::Wheel, 0, -1_000, 0),
            ScrollAccumulation {
                steps: 1,
                next_accumulator_milli: 0,
            }
        );
        // Non-Ctrl passes through and resets accumulator.
        assert_eq!(
            accumulate_scroll_delta(false, ScrollUnit::Surface, 0, -20_000, 15_000),
            ScrollAccumulation {
                steps: 0,
                next_accumulator_milli: 0,
            }
        );
        // Touchpad surface deltas accumulate across events until 32_000 milli-px.
        let r1 = accumulate_scroll_delta(true, ScrollUnit::Surface, 4_000, -18_000, 0);
        assert_eq!(
            r1,
            ScrollAccumulation {
                steps: 0,
                next_accumulator_milli: 18_000,
            }
        );
        let r2 = accumulate_scroll_delta(
            true,
            ScrollUnit::Surface,
            0,
            -20_000,
            r1.next_accumulator_milli,
        );
        assert_eq!(
            r2,
            ScrollAccumulation {
                steps: 1,
                next_accumulator_milli: 6_000,
            }
        );
        // Direction reversal clears positive remainder before accumulating down.
        let r3 = accumulate_scroll_delta(
            true,
            ScrollUnit::Surface,
            0,
            10_000,
            r2.next_accumulator_milli,
        );
        assert_eq!(
            r3,
            ScrollAccumulation {
                steps: 0,
                next_accumulator_milli: -10_000,
            }
        );
    }

    #[test]
    fn pinch_quantization_respects_deadzone_grid_and_hysteresis() {
        // Within ±5% deadzone at base=100 stays 100.
        assert_eq!(quantize_pinch_zoom(100, 100, 1_045), 100);
        assert_eq!(quantize_pinch_zoom(100, 100, 955), 100);
        // Spec scenario: 1.22x from 100% quantizes to 120%.
        assert_eq!(quantize_pinch_zoom(100, 100, 1_220), 120);
        // Once at 120%, jitter around 114%..115% stays 120% thanks to ±2% hysteresis.
        assert_eq!(quantize_pinch_zoom(100, 120, 1_145), 120);
        // Crossing down below 113% steps to 110%.
        assert_eq!(quantize_pinch_zoom(100, 120, 1_125), 110);
        // Extreme scales clamp onto 50..=400.
        assert_eq!(quantize_pinch_zoom(100, 100, 200), 50);
        assert_eq!(quantize_pinch_zoom(100, 100, 9_000), 400);
    }

    #[test]
    fn status_bar_linger_and_rapid_rezoom_and_empty_tab_close() {
        let p1 = transition_on_zoom_changed(
            StatusZoomPhase::Hidden,
            100,
            110,
            TabPresence::Open,
            FocusModePresence::Normal,
        );
        assert_eq!(
            p1.status,
            StatusZoomPhase::Visible {
                zoom: 110,
                highlighted: true,
            }
        );
        assert!(p1.status.is_interactive());

        // Return to 100% -> enters non-interactive LingeringAtDefault.
        let p2 = transition_on_zoom_changed(
            p1.status,
            110,
            100,
            TabPresence::Open,
            FocusModePresence::Normal,
        );
        assert_eq!(
            p2.status,
            StatusZoomPhase::LingeringAtDefault { highlighted: true }
        );
        assert!(!p2.status.is_interactive());
        assert_eq!(p2.linger_timer, TimerDirective::Arm);

        // Switching tabs preserves linger; closing last tab cancels immediately.
        let (switched, cancel_hl, cancel_l) = transition_on_tab_presence(p2.status, 100, true);
        assert_eq!(switched, p2.status);
        assert!(!cancel_hl && !cancel_l);

        let (empty, cancel_hl, cancel_l) = transition_on_tab_presence(p2.status, 100, false);
        assert_eq!(empty, StatusZoomPhase::Hidden);
        assert!(cancel_hl && cancel_l);

        // Leaving 100% during linger (110 -> 100 -> 90) cancels collapse immediately.
        let p3 = transition_on_zoom_changed(
            p2.status,
            100,
            90,
            TabPresence::Open,
            FocusModePresence::Normal,
        );
        assert_eq!(
            p3.status,
            StatusZoomPhase::Visible {
                zoom: 90,
                highlighted: true,
            }
        );
        assert_eq!(p3.linger_timer, TimerDirective::Cancel);

        // Linger expiry collapses when still at 100%.
        assert_eq!(
            transition_on_linger_elapsed(
                StatusZoomPhase::LingeringAtDefault { highlighted: false },
                100
            ),
            StatusZoomPhase::Hidden
        );
    }

    #[test]
    fn focus_mode_pill_never_reveals_on_entry_and_clears_on_exit() {
        let (status_enter, pill_enter, cancel_pill) = transition_on_focus_mode_changed(
            StatusZoomPhase::Hidden,
            120,
            TabPresence::Open,
            FocusModePresence::Active,
        );
        assert!(cancel_pill);
        assert!(!pill_enter.revealed);
        assert_eq!(
            status_enter,
            StatusZoomPhase::Visible {
                zoom: 120,
                highlighted: false,
            }
        );

        let zoomed = transition_on_zoom_changed(
            status_enter,
            120,
            130,
            TabPresence::Open,
            FocusModePresence::Active,
        );
        assert_eq!(
            zoomed.pill,
            FocusModePillState {
                revealed: true,
                zoom: 130,
            }
        );
        assert_eq!(zoomed.pill_timer, TimerDirective::Arm);

        let (status_exit, pill_exit, cancel_on_exit) = transition_on_focus_mode_changed(
            zoomed.status,
            130,
            TabPresence::Open,
            FocusModePresence::Normal,
        );
        assert!(cancel_on_exit);
        assert!(!pill_exit.revealed);
        assert_eq!(
            status_exit,
            StatusZoomPhase::Visible {
                zoom: 130,
                highlighted: false,
            }
        );
    }

    proptest! {
        #[test]
        fn step_zoom_always_stays_bounded(zoom in any::<u32>(), steps in -20i32..=20) {
            let next = step_zoom_by(zoom, steps);
            prop_assert!((ZOOM_MIN..=ZOOM_MAX).contains(&next));
        }

        #[test]
        fn pinch_zoom_stays_on_grid_and_monotonic(
            base in (ZOOM_MIN..=ZOOM_MAX).prop_filter("grid", |z| z % ZOOM_STEP == 0),
            s1 in 1u32..=5_000,
            delta in 0u32..=2_000,
        ) {
            let s2 = s1.saturating_add(delta);
            let z1 = quantize_pinch_zoom(base, base, s1);
            let z2 = quantize_pinch_zoom(base, base, s2);
            prop_assert!((ZOOM_MIN..=ZOOM_MAX).contains(&z1));
            prop_assert!((ZOOM_MIN..=ZOOM_MAX).contains(&z2));
            prop_assert_eq!(z1 % ZOOM_STEP, 0);
            prop_assert_eq!(z2 % ZOOM_STEP, 0);
            prop_assert!(z1 <= z2);
        }

        #[test]
        fn scroll_accumulator_remainder_strictly_below_threshold(
            dx in -200_000i32..=200_000,
            dy in -200_000i32..=200_000,
            acc in -40_000i32..=40_000,
            wheel in any::<bool>(),
        ) {
            let unit = if wheel { ScrollUnit::Wheel } else { ScrollUnit::Surface };
            let out = accumulate_scroll_delta(true, unit, dx, dy, acc);
            let threshold = scroll_threshold_milli(unit);
            prop_assert!(out.next_accumulator_milli.abs() < threshold);
        }
    }
}
