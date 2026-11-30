// SPDX-License-Identifier: MIT OR Apache-2.0

//! Kani harnesses over the pure viewport rest-state and epsilon primitives
//! (`crates/gtk-lush/viewport/src/lib.rs`).
//!
//! Domain:
//! - [`RestEdgeState`]: exhaustive over all 4 edge combinations, both
//!   [`ViewportAxis`] values, and `bool`.
//! - [`RestState`] / [`RestPause`]: bounded 2-level nested pauses plus
//!   `record_value`, `set_at_lower`, `at_lower`, `is_paused`, `finish`, and
//!   `Drop`.
//! - [`rests_at_lower`], [`initial_observed_page_size`],
//!   [`accept_page_size_change`]: arbitrary `f64` inputs (`NaN`, `±inf`,
//!   subnormals, finite floats).
//!
//! Compiled only under `cfg(kani)` (`invowk cmd kani`).

use std::cell::Cell;

use super::{
    LOWER_EDGE_EPSILON, RestEdgeState, RestState, ViewportAxis, accept_page_size_change,
    initial_observed_page_size, rests_at_lower,
};

fn any_edge_state() -> RestEdgeState {
    match kani::any::<u8>() % 4 {
        0 => RestEdgeState::Neither,
        1 => RestEdgeState::Horizontal,
        2 => RestEdgeState::Vertical,
        _ => RestEdgeState::Both,
    }
}

fn any_axis() -> ViewportAxis {
    if kani::any() {
        ViewportAxis::Horizontal
    } else {
        ViewportAxis::Vertical
    }
}

fn other_axis(axis: ViewportAxis) -> ViewportAxis {
    match axis {
        ViewportAxis::Horizontal => ViewportAxis::Vertical,
        ViewportAxis::Vertical => ViewportAxis::Horizontal,
    }
}

/// [`RestEdgeState::with`] updates only the named axis and preserves the
/// orthogonal axis bit across all 16 `(state, axis, at_lower)` inputs.
#[kani::proof]
fn rest_edge_state_axes_are_independent() {
    let state = any_edge_state();
    let axis = any_axis();
    let at_lower: bool = kani::any();

    let next = state.with(axis, at_lower);
    assert_eq!(next.has(axis), at_lower);
    let sibling = other_axis(axis);
    assert_eq!(next.has(sibling), state.has(sibling));

    kani::cover!(state == RestEdgeState::Neither);
    kani::cover!(state == RestEdgeState::Horizontal);
    kani::cover!(state == RestEdgeState::Vertical);
    kani::cover!(state == RestEdgeState::Both);
}

/// Nested [`RestPause`] handles keep [`RestState::is_paused`] true and
/// [`RestState::record_value`] returning `false` without mutating edge state
/// until the last handle finishes or drops without underflow.
#[kani::proof]
fn rest_state_nested_pauses_and_value_recording() {
    let state = RestState::new();
    assert!(!state.is_paused());
    assert!(!state.at_lower(ViewportAxis::Horizontal));
    assert!(!state.at_lower(ViewportAxis::Vertical));

    let axis = any_axis();
    let sibling = other_axis(axis);
    let initial_sibling: bool = kani::any();
    state.set_at_lower(sibling, initial_sibling);

    let v1: f64 = kani::any();
    let l1: f64 = kani::any();
    assert!(state.record_value(axis, v1, l1));
    assert_eq!(state.at_lower(axis), rests_at_lower(v1, l1));
    assert_eq!(state.at_lower(sibling), initial_sibling);

    let expected_axis = state.at_lower(axis);
    let outer = state.pause();
    assert!(state.is_paused());
    let inner = state.pause();
    assert!(state.is_paused());

    let v2: f64 = kani::any();
    let l2: f64 = kani::any();
    assert!(!state.record_value(axis, v2, l2));
    assert_eq!(state.at_lower(axis), expected_axis);
    assert_eq!(state.at_lower(sibling), initial_sibling);

    outer.finish();
    assert!(state.is_paused());
    assert!(!state.record_value(sibling, v2, l2));
    assert_eq!(state.at_lower(sibling), initial_sibling);

    drop(inner);
    assert!(!state.is_paused());
    assert!(state.record_value(axis, v2, l2));
    assert_eq!(state.at_lower(axis), rests_at_lower(v2, l2));

    // Saturating decrement guard: dropping a pause handle at depth 0 cannot underflow.
    let extra = state.pause();
    state.inner.pause_depth.set(0);
    drop(extra);
    assert!(!state.is_paused());
}

/// [`rests_at_lower`] is panic-free on arbitrary `f64` inputs, returns `false`
/// for `NaN` and infinities, and matches `(value - lower).abs() <= 0.5` on
/// finite inputs.
#[kani::proof]
fn rests_at_lower_handles_arbitrary_and_finite_f64() {
    let value: f64 = kani::any();
    let lower: f64 = kani::any();
    let result = rests_at_lower(value, lower);

    if !value.is_finite() || !lower.is_finite() {
        assert!(!result);
    } else {
        assert_eq!(result, (value - lower).abs() <= LOWER_EDGE_EPSILON);
    }

    assert!(rests_at_lower(0.49, 0.0));
    assert!(!rests_at_lower(0.51, 0.0));
    assert!(!rests_at_lower(f64::NAN, 0.0));
    assert!(!rests_at_lower(f64::INFINITY, 0.0));
    assert!(!rests_at_lower(f64::NEG_INFINITY, 0.0));
    assert!(!rests_at_lower(f64::INFINITY, f64::INFINITY));

    kani::cover!(result);
    kani::cover!(!result && value.is_finite() && lower.is_finite());
    kani::cover!(value.is_nan());
    kani::cover!(value.is_infinite());
}

/// [`initial_observed_page_size`] and [`accept_page_size_change`] ignore
/// non-finite (`NaN`, `±inf`) inputs without poisoning the stored finite state.
#[kani::proof]
fn page_size_filter_ignores_non_finite_without_poisoning() {
    let init: f64 = kani::any();
    let next: f64 = kani::any();

    let initial = initial_observed_page_size(init);
    assert!(initial.is_finite());
    if init.is_finite() {
        assert_eq!(initial, init);
    } else {
        assert_eq!(initial, 0.0);
    }

    let observed = Cell::new(initial);
    let change = accept_page_size_change(&observed, next);
    assert!(observed.get().is_finite());

    if !next.is_finite() {
        assert_eq!(change, None);
        assert_eq!(observed.get(), initial);
    } else if (initial - next).abs() <= LOWER_EDGE_EPSILON {
        assert_eq!(change, None);
        assert_eq!(observed.get(), initial);
    } else {
        assert_eq!(change, Some(initial));
        assert_eq!(observed.get(), next);
    }

    kani::cover!(!init.is_finite());
    kani::cover!(!next.is_finite());
    kani::cover!(change.is_some());
    kani::cover!(next.is_finite() && change.is_none());
}
