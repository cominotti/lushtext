// SPDX-License-Identifier: MIT OR Apache-2.0

//! Scroll-adjustment viewport observation helpers for gtk-rs.
//!
//! GTK widgets that install layout managers do not receive a subclass
//! `size_allocate` override. For scrollable content, the public adjustments are
//! a reliable geometry signal instead: their page sizes change as the viewport
//! width or height changes, and their values report user-visible scroll motion.
//!
//! `ViewportObserver` wires those signals with drop-time cleanup. `RestState`
//! stores whether a viewport rested at the lower edge outside caller-declared
//! reflow pauses.
//!
//! # Example
//!
//! ```no_run
//! use gtk4::prelude::*;
//! use gtk_lush_viewport::{ViewportAxis, ViewportObserver};
//!
//! # let view = gtk4::TextView::new();
//! let _observer = ViewportObserver::for_scrollable(
//!     &view,
//!     |change| match change.axis() {
//!         ViewportAxis::Horizontal => println!("width changed"),
//!         ViewportAxis::Vertical => println!("height changed"),
//!     },
//!     |_| {},
//! );
//! ```

#![forbid(unsafe_code)]
#![deny(missing_docs)]

use std::cell::Cell;
use std::rc::Rc;

use glib::{Object, SignalHandlerId, WeakRef};
use gtk4::prelude::*;

// GTK adjustment values are logical pixels and can move by tiny fractional
// amounts during allocation. Treat sub-half-pixel differences as the same edge
// so reflow bookkeeping does not bounce on renderer rounding.
const LOWER_EDGE_EPSILON: f64 = 0.5;

/// Scroll axis represented by a viewport adjustment.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ViewportAxis {
    /// Horizontal viewport width and value.
    Horizontal,
    /// Vertical viewport height and value.
    Vertical,
}

/// A filtered adjustment page-size change.
#[derive(Clone, Debug)]
pub struct ViewportBoundsChange {
    axis: ViewportAxis,
    adjustment: gtk4::Adjustment,
    previous_page_size: f64,
    page_size: f64,
}

impl ViewportBoundsChange {
    /// Build a bounds-change event.
    #[must_use]
    pub fn new(
        axis: ViewportAxis,
        adjustment: &gtk4::Adjustment,
        previous_page_size: f64,
        page_size: f64,
    ) -> Self {
        Self {
            axis,
            adjustment: adjustment.clone(),
            previous_page_size,
            page_size,
        }
    }

    /// Return the axis whose page size changed.
    #[must_use]
    pub const fn axis(&self) -> ViewportAxis {
        self.axis
    }

    /// Return the adjustment that emitted the change.
    #[must_use]
    pub const fn adjustment(&self) -> &gtk4::Adjustment {
        &self.adjustment
    }

    /// Return the last page size observed by this observer.
    #[must_use]
    pub const fn previous_page_size(&self) -> f64 {
        self.previous_page_size
    }

    /// Return the newly observed page size.
    #[must_use]
    pub const fn page_size(&self) -> f64 {
        self.page_size
    }
}

/// An adjustment value change.
#[derive(Clone, Debug)]
pub struct ViewportValueChange {
    axis: ViewportAxis,
    adjustment: gtk4::Adjustment,
    value: f64,
    lower: f64,
}

impl ViewportValueChange {
    /// Build a value-change event.
    #[must_use]
    pub fn new(axis: ViewportAxis, adjustment: &gtk4::Adjustment) -> Self {
        Self {
            axis,
            adjustment: adjustment.clone(),
            value: adjustment.value(),
            lower: adjustment.lower(),
        }
    }

    /// Return the axis whose adjustment value changed.
    #[must_use]
    pub const fn axis(&self) -> ViewportAxis {
        self.axis
    }

    /// Return the adjustment that emitted the value change.
    #[must_use]
    pub const fn adjustment(&self) -> &gtk4::Adjustment {
        &self.adjustment
    }

    /// Return the newly observed adjustment value.
    #[must_use]
    pub const fn value(&self) -> f64 {
        self.value
    }

    /// Return the adjustment lower edge observed with this value.
    #[must_use]
    pub const fn lower(&self) -> f64 {
        self.lower
    }

    /// Return whether the value is effectively resting at the lower edge.
    #[must_use]
    pub fn rests_at_lower(&self) -> bool {
        rests_at_lower(self.value, self.lower)
    }
}

/// Drop-owned adjustment signal observer.
///
/// Keep this value alive for as long as callbacks should run. Dropping it
/// disconnects all adjustment handlers.
#[derive(Debug)]
pub struct ViewportObserver {
    registrations: Vec<SignalRegistration>,
}

impl ViewportObserver {
    /// Observe page-size and value changes on explicit horizontal and vertical adjustments.
    #[must_use]
    pub fn new<B, V>(
        hadjustment: &gtk4::Adjustment,
        vadjustment: &gtk4::Adjustment,
        on_bounds_changed: B,
        on_value_changed: V,
    ) -> Self
    where
        B: Fn(ViewportBoundsChange) + 'static,
        V: Fn(ViewportValueChange) + 'static,
    {
        let on_bounds_changed = Rc::new(on_bounds_changed);
        let on_value_changed = Rc::new(on_value_changed);
        // Each axis owns two adjustment signal registrations. Keeping the IDs
        // in one observer lets callers drop the observer to disconnect all
        // viewport callbacks at once.
        let mut registrations = Vec::with_capacity(4);

        for (adjustment, axis) in [
            (hadjustment.clone(), ViewportAxis::Horizontal),
            (vadjustment.clone(), ViewportAxis::Vertical),
        ] {
            let last_page_size = Cell::new(initial_observed_page_size(adjustment.page_size()));
            let callback = Rc::clone(&on_bounds_changed);
            let handler_id = adjustment.connect_changed(move |adjustment| {
                let page_size = adjustment.page_size();
                if let Some(previous_page_size) =
                    accept_page_size_change(&last_page_size, page_size)
                {
                    callback(ViewportBoundsChange::new(
                        axis,
                        adjustment,
                        previous_page_size,
                        page_size,
                    ));
                }
            });
            registrations.push(SignalRegistration::new(&adjustment, handler_id));

            let callback = Rc::clone(&on_value_changed);
            let handler_id = adjustment.connect_value_changed(move |adjustment| {
                callback(ViewportValueChange::new(axis, adjustment));
            });
            registrations.push(SignalRegistration::new(&adjustment, handler_id));
        }

        Self { registrations }
    }

    /// Observe the adjustments exposed by a GTK scrollable.
    ///
    /// **Precondition:** call this after `scrollable` is attached to its
    /// `GtkScrolledWindow` (or after its adjustments are installed).
    /// `GtkScrolledWindow` replaces the scrollable's horizontal and vertical
    /// adjustments when parenting it, so an observer attached earlier would
    /// watch discarded adjustments.
    #[must_use]
    pub fn for_scrollable<S, B, V>(
        scrollable: &S,
        on_bounds_changed: B,
        on_value_changed: V,
    ) -> Option<Self>
    where
        S: IsA<gtk4::Scrollable>,
        B: Fn(ViewportBoundsChange) + 'static,
        V: Fn(ViewportValueChange) + 'static,
    {
        let hadjustment = scrollable.hadjustment()?;
        let vadjustment = scrollable.vadjustment()?;
        Some(Self::new(
            &hadjustment,
            &vadjustment,
            on_bounds_changed,
            on_value_changed,
        ))
    }

    /// Return the number of signal registrations owned by the observer (always 4:
    /// two per axis).
    #[must_use]
    pub fn len(&self) -> usize {
        self.registrations.len()
    }

    /// Return whether this observer owns no signal registrations.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.registrations.is_empty()
    }
}

impl Drop for ViewportObserver {
    fn drop(&mut self) {
        for registration in self.registrations.drain(..) {
            registration.disconnect();
        }
    }
}

#[derive(Debug)]
struct SignalRegistration {
    source: WeakRef<Object>,
    handler_id: SignalHandlerId,
}

impl SignalRegistration {
    fn new(source: &gtk4::Adjustment, handler_id: SignalHandlerId) -> Self {
        // The observer owns the handler, not the adjustment. Holding a weak
        // source lets drop-time cleanup disconnect when the adjustment is still
        // alive while staying harmless if GTK destroyed it first.
        Self {
            source: source.upcast_ref::<Object>().downgrade(),
            handler_id,
        }
    }

    fn disconnect(self) {
        if let Some(source) = self.source.upgrade() {
            source.disconnect(self.handler_id);
        }
    }
}

/// Shared lower-edge rest state for horizontal and vertical viewport axes.
#[derive(Clone, Debug, Default)]
pub struct RestState {
    inner: Rc<RestStateInner>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum RestEdgeState {
    #[default]
    Neither,
    Horizontal,
    Vertical,
    Both,
}

impl RestEdgeState {
    const fn has(self, axis: ViewportAxis) -> bool {
        match axis {
            ViewportAxis::Horizontal => matches!(self, Self::Horizontal | Self::Both),
            ViewportAxis::Vertical => matches!(self, Self::Vertical | Self::Both),
        }
    }

    const fn with(self, axis: ViewportAxis, at_lower: bool) -> Self {
        let horizontal = match axis {
            ViewportAxis::Horizontal => at_lower,
            ViewportAxis::Vertical => self.has(ViewportAxis::Horizontal),
        };
        let vertical = match axis {
            ViewportAxis::Vertical => at_lower,
            ViewportAxis::Horizontal => self.has(ViewportAxis::Vertical),
        };
        match (horizontal, vertical) {
            (false, false) => Self::Neither,
            (true, false) => Self::Horizontal,
            (false, true) => Self::Vertical,
            (true, true) => Self::Both,
        }
    }
}

#[derive(Debug, Default)]
struct RestStateInner {
    edges: Cell<RestEdgeState>,
    pause_depth: Cell<u32>,
}

impl RestState {
    /// Create a rest-state tracker with both axes initialized to `false`.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Record the current value of an adjustment unless the state is paused.
    ///
    /// Returns `true` when the rest state was updated.
    #[must_use]
    pub fn record_adjustment(&self, axis: ViewportAxis, adjustment: &gtk4::Adjustment) -> bool {
        self.record_value(axis, adjustment.value(), adjustment.lower())
    }

    /// Record an adjustment value/lower-edge pair unless the state is paused.
    ///
    /// This pure form is useful for tests and for callers that already unpacked
    /// the adjustment event.
    #[must_use]
    pub fn record_value(&self, axis: ViewportAxis, value: f64, lower: f64) -> bool {
        if self.is_paused() {
            return false;
        }
        self.set_at_lower(axis, rests_at_lower(value, lower));
        true
    }

    /// Set whether an axis currently rests at its lower edge.
    pub fn set_at_lower(&self, axis: ViewportAxis, at_lower: bool) {
        self.inner
            .edges
            .set(self.inner.edges.get().with(axis, at_lower));
    }

    /// Return whether an axis currently rests at its lower edge.
    #[must_use]
    pub fn at_lower(&self, axis: ViewportAxis) -> bool {
        self.inner.edges.get().has(axis)
    }

    /// Begin a reflow pause that excludes transient adjustment values.
    #[must_use]
    pub fn pause(&self) -> RestPause {
        self.inner
            .pause_depth
            .set(self.inner.pause_depth.get().saturating_add(1));
        RestPause {
            inner: Rc::clone(&self.inner),
        }
    }

    /// Return whether transient reflow values are currently excluded.
    #[must_use]
    pub fn is_paused(&self) -> bool {
        self.inner.pause_depth.get() > 0
    }
}

/// RAII pause handle for `RestState`.
#[derive(Debug)]
pub struct RestPause {
    inner: Rc<RestStateInner>,
}

impl RestPause {
    /// End the pause immediately instead of waiting for drop.
    pub fn finish(self) {
        drop(self);
    }
}

impl Drop for RestPause {
    fn drop(&mut self) {
        let depth = self.inner.pause_depth.get();
        self.inner.pause_depth.set(depth.saturating_sub(1));
    }
}

/// Return whether an adjustment value is effectively at its lower edge.
///
/// Kani proves (`kani_proofs::rests_at_lower_handles_arbitrary_and_finite_f64`)
/// that this function never panics for arbitrary `f64` inputs, returns `false`
/// whenever either `value` or `lower` is `NaN` or non-finite, and returns
/// `(value - lower).abs() <= LOWER_EDGE_EPSILON` (`0.5`) on finite inputs.
#[must_use]
pub fn rests_at_lower(value: f64, lower: f64) -> bool {
    if !value.is_finite() || !lower.is_finite() {
        return false;
    }
    (value - lower).abs() <= LOWER_EDGE_EPSILON
}

fn initial_observed_page_size(page_size: f64) -> f64 {
    if page_size.is_finite() {
        page_size
    } else {
        0.0
    }
}

fn accept_page_size_change(observed_size: &Cell<f64>, page_size: f64) -> Option<f64> {
    if !page_size.is_finite() {
        return None;
    }
    let previous_page_size = observed_size.get();
    if (previous_page_size - page_size).abs() <= LOWER_EDGE_EPSILON {
        return None;
    }
    observed_size.set(page_size);
    Some(previous_page_size)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn rest_state_records_lower_edge_and_respects_pause() {
        let state = RestState::new();

        assert!(state.record_value(ViewportAxis::Vertical, 0.0, 0.0));
        assert!(state.at_lower(ViewportAxis::Vertical));

        let pause = state.pause();
        assert!(!state.record_value(ViewportAxis::Vertical, 25.0, 0.0));
        assert!(state.at_lower(ViewportAxis::Vertical));

        pause.finish();
        assert!(state.record_value(ViewportAxis::Vertical, 25.0, 0.0));
        assert!(!state.at_lower(ViewportAxis::Vertical));
    }

    #[test]
    fn rest_edge_and_nested_pauses_compose_independently() {
        let state = RestState::new();
        assert!(state.record_value(ViewportAxis::Horizontal, 0.1, 0.0));
        assert!(state.at_lower(ViewportAxis::Horizontal));
        assert!(!state.at_lower(ViewportAxis::Vertical));

        assert!(state.record_value(ViewportAxis::Vertical, 0.2, 0.0));
        assert!(state.at_lower(ViewportAxis::Horizontal));
        assert!(state.at_lower(ViewportAxis::Vertical));

        let outer = state.pause();
        let inner = state.pause();
        assert!(state.is_paused());
        outer.finish();
        assert!(state.is_paused());
        drop(inner);
        assert!(!state.is_paused());
    }

    #[test]
    fn lower_edge_epsilon_matches_adjustment_policy() {
        assert!(super::rests_at_lower(0.49, 0.0));
        assert!(!super::rests_at_lower(0.51, 0.0));
        assert!(super::rests_at_lower(10.0, 10.0));
        assert!(!super::rests_at_lower(f64::NAN, 0.0));
        assert!(!super::rests_at_lower(f64::INFINITY, 0.0));
    }

    #[test]
    fn epsilon_filter_ignores_non_finite_page_size_without_poisoning() {
        assert_eq!(initial_observed_page_size(f64::NAN), 0.0);
        assert_eq!(initial_observed_page_size(f64::INFINITY), 0.0);
        assert_eq!(initial_observed_page_size(f64::NEG_INFINITY), 0.0);
        assert_eq!(initial_observed_page_size(-0.0), 0.0);
        assert_eq!(initial_observed_page_size(100.0), 100.0);

        let observed = Cell::new(initial_observed_page_size(100.0));
        assert_eq!(accept_page_size_change(&observed, f64::NAN), None);
        assert_eq!(accept_page_size_change(&observed, f64::INFINITY), None);
        assert_eq!(accept_page_size_change(&observed, f64::NEG_INFINITY), None);
        assert_eq!(observed.get(), 100.0);
        assert_eq!(accept_page_size_change(&observed, 100.25), None);
        assert_eq!(accept_page_size_change(&observed, -0.0), Some(100.0));
        assert_eq!(accept_page_size_change(&observed, 0.25), None);
        assert_eq!(accept_page_size_change(&observed, 140.0), Some(-0.0));
        assert_eq!(observed.get(), 140.0);
    }
}

#[cfg(kani)]
mod kani_proofs;
