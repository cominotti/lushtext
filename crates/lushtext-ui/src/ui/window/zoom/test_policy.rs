// SPDX-License-Identifier: GPL-3.0-or-later

//! Role: test policy — `WFR-ZOOM`'s `test-utils` timing and scroll overrides.
//!
//! Widget tests run without a compositor pointing device for synthetic
//! `EventControllerScroll` state, and cannot afford full 1 s wall-clock waits on
//! every linger case without inflating shard runtime. These configuration
//! overrides live behind `#[cfg(feature = "test-utils")]` so production builds
//! carry zero override storage.

use std::cell::Cell;

use super::policy::ScrollUnit;

/// Synthetic modifier + unit override for headless `EventControllerScroll` tests.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ZoomScrollInputOverride {
    /// Use the real `EventControllerScroll::current_event_state()` and `unit()`.
    Live,
    /// Treat scroll emissions as carrying `CONTROL_MASK` with `unit`.
    WithCtrl(ScrollUnit),
    /// Treat scroll emissions as NOT carrying `CONTROL_MASK` with `unit`.
    WithoutCtrl(ScrollUnit),
}

/// Configuration override for `WFR-ZOOM` widget tests.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ZoomTestTiming {
    /// Highlight timeout in ms; `0` uses `ZOOM_HIGHLIGHT_DURATION_MS`.
    pub highlight_ms: u32,
    /// Linger timeout in ms; `0` uses `ZOOM_LINGER_DURATION_MS`.
    pub linger_ms: u32,
    /// Focus Mode pill timeout in ms; `0` uses `FOCUS_MODE_ZOOM_PILL_DURATION_MS`.
    pub focus_pill_ms: u32,
    /// Scroll modifier/unit override for synthetic `EventControllerScroll` emissions.
    pub scroll_input: ZoomScrollInputOverride,
}

impl Default for ZoomTestTiming {
    fn default() -> Self {
        Self {
            highlight_ms: 0,
            linger_ms: 0,
            focus_pill_ms: 0,
            scroll_input: ZoomScrollInputOverride::Live,
        }
    }
}

thread_local! {
    static TEST_TIMING: Cell<ZoomTestTiming> = Cell::new(ZoomTestTiming::default());
}

/// Apply `timing` to later zoom indicator timers and synthetic scroll handlers
/// on the GTK main thread.
pub fn set_zoom_test_timing(timing: ZoomTestTiming) {
    TEST_TIMING.with(|slot| slot.set(timing));
}

pub(super) fn highlight_duration_ms(default_ms: u64) -> u64 {
    let custom = TEST_TIMING.with(|slot| slot.get().highlight_ms);
    if custom > 0 {
        u64::from(custom)
    } else {
        default_ms
    }
}

pub(super) fn linger_duration_ms(default_ms: u64) -> u64 {
    let custom = TEST_TIMING.with(|slot| slot.get().linger_ms);
    if custom > 0 {
        u64::from(custom)
    } else {
        default_ms
    }
}

pub(super) fn focus_pill_duration_ms(default_ms: u64) -> u64 {
    let custom = TEST_TIMING.with(|slot| slot.get().focus_pill_ms);
    if custom > 0 {
        u64::from(custom)
    } else {
        default_ms
    }
}

pub(super) fn scroll_input_override() -> ZoomScrollInputOverride {
    TEST_TIMING.with(|slot| slot.get().scroll_input)
}
