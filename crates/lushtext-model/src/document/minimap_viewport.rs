// SPDX-License-Identifier: GPL-3.0-or-later

//! Pure whole-pixel policy and formal state machine for the minimap viewport indicator.
//!
//! All coordinates are logical pixels (`i32`) and all durations use [`Micros`].
//! Both floating-point arithmetic and float-converting helper methods are forbidden so
//! fixed-point Q24 easing, sub-line projection, and predictive A106 bottom-margin
//! scaling execute deterministically and verify cleanly under Kani.

#![forbid(clippy::float_arithmetic, clippy::disallowed_methods)]

use crate::values::Micros;

/// Minimum visual height, in whole overlay pixels, for the minimap viewport indicator.
///
/// Kind: out: geometry
pub const MINIMAP_VIEWPORT_MIN_HEIGHT_PX: i32 = 2;

/// Minimum non-zero `GtkSourceMap::bottom_margin` delta (in whole pixels) before
/// re-applying an intermediate zoom/layout write, suppressing 1 px rounding bounce.
///
/// Kind: out: geometry
pub const MINIMAP_BOTTOM_MARGIN_HYSTERESIS_PX: i32 = 1;

/// Duration of one minimap viewport ease-out transition (`1 << 17 = 131_072 µs`).
///
/// Power-of-two microsecond duration allows exact division-free Q8/Q24 bit-shifts
/// during cubic ease-out interpolation (`t_q8 = dt >> 9`).
///
/// Kind: out: time
pub const MINIMAP_VIEWPORT_ANIMATION_US: Micros = Micros::from_us(1 << 17);

/// Coalescing settle delay (in milliseconds) after a zoom burst before running heavy
/// `sync_projection_geometry()` (`force_source_map_top_layout`).
///
/// Kind: out: time
pub const MINIMAP_ZOOM_SETTLE_DEBOUNCE_MS: u64 = 120;

/// Kind: out: factor
const Q8_ONE: i64 = 1 << 8;
/// Kind: out: factor
const Q24_ONE: i64 = 1 << 24;
/// Kind: out: factor
const Q24_HALF: i64 = 1 << 23;
/// Kind: out: factor
const ANIMATION_SHIFT_TO_Q8: u32 = 9;

/// Zoom scale percentage pair (`old_zoom -> new_zoom`) crossing the zoom/minimap seam.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub struct ZoomScaleTransition {
    /// Zoom percentage active before the change (e.g. `100`).
    pub old_zoom: u32,
    /// Zoom percentage active after the change (e.g. `110`).
    pub new_zoom: u32,
}

/// Typed release policy when leaving an overlay hold (`RenderHoldOverlay` / restyle).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub struct ViewportReleasePolicy {
    /// When `true`, ease from the held band to the settled band if animations are enabled;
    /// when `false` (e.g., direct user scroll reveal), snap immediately.
    pub animate_to_settled: bool,
}

/// Whole-pixel vertical band `(top, height)` in `minimap_overlay` coordinates.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub struct ViewportBandPx {
    /// Non-negative top coordinate relative to `minimap_overlay`.
    pub top: i32,
    /// Positive (or zero when empty/uninitialized) vertical height in whole pixels.
    pub height: i32,
}

impl ViewportBandPx {
    /// Construct a `ViewportBandPx` from whole pixels.
    #[must_use]
    pub const fn new(top: i32, height: i32) -> Self {
        Self { top, height }
    }

    /// Inclusive bottom coordinate (`top + height`) in `i32` (saturating).
    #[must_use]
    pub const fn bottom(self) -> i32 {
        self.top.saturating_add(self.height)
    }
}

/// Scalar GTK line/sub-line inputs for whole-pixel viewport band projection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub struct ViewportBandInput {
    /// First buffer line's top in `minimap_overlay` widget coordinates.
    pub content_top_px: i32,
    /// Last buffer line's bottom in `minimap_overlay` widget coordinates.
    pub content_bottom_px: i32,
    /// Allocated height of `minimap_overlay`.
    pub overlay_height_px: i32,
    /// Top y of the editor's first visible buffer line inside `minimap_overlay`.
    pub start_line_y_px: i32,
    /// Rendered height of that first visible line inside `source_map`.
    pub start_line_h_px: i32,
    /// Editor sub-line top offset numerator (`top_y - editor_start_y`).
    pub start_num_px: i32,
    /// Editor sub-line top offset denominator (`editor_start_h`).
    pub start_den_px: i32,
    /// Top y of the editor's last visible buffer line inside `minimap_overlay`.
    pub end_line_y_px: i32,
    /// Rendered height of that last visible line inside `source_map`.
    pub end_line_h_px: i32,
    /// Editor sub-line bottom offset numerator (`bottom_y_exclusive - editor_end_y`).
    pub end_num_px: i32,
    /// Editor sub-line bottom offset denominator (`editor_end_h`).
    pub end_den_px: i32,
    /// Minimum vertical indicator height (`MINIMAP_VIEWPORT_MIN_HEIGHT_PX`).
    pub min_height_px: i32,
}

/// Cause of a viewport indicator state transition.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub enum ViewportTransitionTrigger {
    /// Immediate user/application scroll or minimap drag — snaps 1:1 with zero lag.
    DirectScroll,
    /// Zoom swap, settled zoom geometry sync, or settled reflow reveal — eases cleanly.
    ZoomOrReflow,
    /// Passive GTK layout/adjustment sync (`A101`/`A112`) — eases if armed/animating, else tracks.
    LayoutSync,
}

/// Lifecycle state of the minimap viewport indicator.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub enum ViewportIndicatorPhase {
    /// Initial state before the first valid projection or after unmap/retire.
    #[default]
    Uninitialized,
    /// Steady state following the target band 1:1 with zero active tick callback.
    Tracking,
    /// Synchronously armed on a zoom change before `GtkTextView` finishes layout validation.
    ZoomTransitionArmed {
        /// Band currently painted while waiting for the first post-zoom layout update.
        frozen: ViewportBandPx,
    },
    /// Actively interpolating via Q24 cubic ease-out (`MINIMAP_VIEWPORT_ANIMATION_US`).
    Interpolating {
        /// Whole-pixel starting band.
        start: ViewportBandPx,
        /// Whole-pixel target band.
        target: ViewportBandPx,
        /// Elapsed transition duration.
        elapsed: Micros,
    },
    /// Pinned across a sidebar `RenderHoldOverlay` freeze or dense paced restyle.
    Held {
        /// Whole-pixel band kept displayed over the held map surface.
        frozen: ViewportBandPx,
        /// Latest target computed while held, if any.
        pending_target: Option<ViewportBandPx>,
        /// How to transition when the hold releases.
        release: ViewportReleasePolicy,
    },
}

/// Whether the frame-clock tick callback should continue or stop.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub enum TickControl {
    /// Keep advancing the transition on subsequent display frames.
    Continue,
    /// Transition settled or cancelled; unregister the frame tick callback.
    Stop,
}

/// Output of one pure state-machine transition or tick step.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ViewportStepOutcome {
    /// Whole-pixel band to display on this frame.
    pub displayed: ViewportBandPx,
    /// Next state-machine phase.
    pub phase: ViewportIndicatorPhase,
    /// Tick callback directive.
    pub tick: TickControl,
}

/// Non-panicking whole-integer `i64` clamp (avoids `Ord::clamp::do_panic` branches).
#[inline]
#[must_use]
const fn clamp_i64_nonpanicking(value: i64, lo: i64, hi: i64) -> i64 {
    if value < lo {
        lo
    } else if value > hi {
        hi
    } else {
        value
    }
}

/// Predict `GtkSourceMap::bottom_margin` synchronously across a zoom percentage transition.
///
/// Mirrors `scaled_source_map_bottom_margin`'s `(map_doc / editor_doc)` scaling across a
/// zoom step where `editor_doc` scales linearly with `new_zoom / old_zoom` while `map_doc`
/// stays fixed at `2.33px`. Rejects negative margins and zero zoom factors (`None`), returns
/// `Some(0)` directly whenever `current_bottom_margin == 0` so documents without EOF
/// overscroll never gain phantom margin during zoom-out, and uses checked `i64` arithmetic.
///
/// Kani-proved bounded domain (`minimap_viewport_predict_bottom_margin_bounds_and_zero`):
/// `current_bottom_margin in 0..=256`, `source_map_top_margin in 0..=32`, and
/// `old_zoom`, `new_zoom` in `50..=400` (with arbitrary invalid `< 0` / `0` inputs proved
/// to return `None`).
#[must_use]
pub fn predict_scaled_source_map_bottom_margin(
    current_bottom_margin: i32,
    source_map_top_margin: i32,
    transition: ZoomScaleTransition,
) -> Option<i32> {
    if current_bottom_margin < 0
        || source_map_top_margin < 0
        || transition.old_zoom == 0
        || transition.new_zoom == 0
    {
        return None;
    }
    if current_bottom_margin == 0 {
        return Some(0);
    }
    let top_margin = i64::from(source_map_top_margin);
    let total = i64::from(current_bottom_margin).checked_add(top_margin)?;
    let num = total.checked_mul(i64::from(transition.old_zoom))?;
    let den = i64::from(transition.new_zoom);
    let rounded = num.checked_add(den / 2)?;
    let scaled = rounded / den;
    i32::try_from((scaled - top_margin).max(0)).ok()
}

/// Return whether a `bottom_margin` change should actually be written to `GtkSourceMap`.
///
/// Enforces irreflexivity, symmetry, exact `0 <-> 1` crossing, and suppresses `±1 px`
/// rounding jitter when both margins are strictly positive.
#[must_use]
pub const fn should_apply_bottom_margin_update(current: i32, next: i32) -> bool {
    current != next
        && (current == 0
            || next == 0
            || current.abs_diff(next) > MINIMAP_BOTTOM_MARGIN_HYSTERESIS_PX.unsigned_abs())
}

/// Scale a positive integer sub-line offset `num / den` against `line_height_px`,
/// clamped to `[0, line_height_px]`, using overflow-free checked half-up `i64` math.
#[must_use]
pub fn scale_subline_half_up(line_height_px: i32, num_px: i32, den_px: i32) -> i32 {
    if line_height_px <= 0 || den_px <= 0 || num_px <= 0 {
        return 0;
    }
    if num_px >= den_px {
        return line_height_px;
    }
    let scaled =
        (i64::from(line_height_px) * i64::from(num_px) + i64::from(den_px) / 2) / i64::from(den_px);
    i32::try_from(scaled).unwrap_or(line_height_px)
}

/// Clamp a raw `[raw_top, raw_bottom]` band into `[content_top_px.max(0), content_bottom_px.min(overlay_height_px)]`
/// while preserving `min_height_px.min(upper - lower)`.
///
/// Returns `None` when `overlay_height_px <= 0`, `min_height_px <= 0`, or the visible content
/// span `upper - lower <= 0`.
#[must_use]
pub fn clamp_viewport_band_to_bounds(
    raw_top: i32,
    raw_bottom: i32,
    content_top_px: i32,
    content_bottom_px: i32,
    overlay_height_px: i32,
    min_height_px: i32,
) -> Option<ViewportBandPx> {
    if overlay_height_px <= 0 || min_height_px <= 0 {
        return None;
    }
    let lower = i64::from(content_top_px.max(0));
    let upper = i64::from(content_bottom_px.min(overlay_height_px));
    if upper <= lower {
        return None;
    }
    let span = upper - lower;
    let eff_min = i64::from(min_height_px).min(span);

    let norm_top = i64::from(raw_top);
    let norm_bottom = i64::from(raw_bottom).max(norm_top);
    let mut top = clamp_i64_nonpanicking(norm_top, lower, upper);
    let mut bottom = clamp_i64_nonpanicking(norm_bottom, top, upper);

    if bottom - top < eff_min {
        if top + eff_min <= upper {
            bottom = top + eff_min;
        } else {
            bottom = upper;
            top = upper - eff_min;
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "lower >= 0, upper <= i32::MAX, and upper > lower guarantee top fits in i32"
    )]
    let final_top = top as i32;
    #[expect(
        clippy::cast_possible_truncation,
        reason = "upper > lower >= 0 guarantees bottom - top fits in positive i32"
    )]
    let final_height = (bottom - top) as i32;
    Some(ViewportBandPx::new(final_top, final_height))
}

/// Clamp to an already normalized `(lower, upper)` bounds `ViewportBandPx`.
fn clamp_band_to_norm_bounds(
    band: ViewportBandPx,
    bounds: ViewportBandPx,
    min_height_px: i32,
) -> ViewportBandPx {
    clamp_viewport_band_to_bounds(
        band.top,
        band.bottom(),
        bounds.top,
        bounds.bottom(),
        bounds.bottom(),
        min_height_px,
    )
    .unwrap_or(bounds)
}

/// Project visible editor lines and integer sub-line fractions onto whole overlay pixels.
#[must_use]
pub fn project_viewport_band_from_lines(input: ViewportBandInput) -> Option<ViewportBandPx> {
    let start_offset = scale_subline_half_up(
        input.start_line_h_px,
        input.start_num_px,
        input.start_den_px,
    );
    let end_offset = scale_subline_half_up(input.end_line_h_px, input.end_num_px, input.end_den_px);
    let raw_top = input.start_line_y_px.saturating_add(start_offset);
    let raw_bottom = input.end_line_y_px.saturating_add(end_offset);
    clamp_viewport_band_to_bounds(
        raw_top,
        raw_bottom,
        input.content_top_px,
        input.content_bottom_px,
        input.overlay_height_px,
        input.min_height_px,
    )
}

/// Compute division-free Q24 cubic ease-out factor `1 - (1 - t)^3` in `[0, 1 << 24]`.
///
/// Monotonically non-decreasing in `elapsed` across all values (`512 µs` Q8 buckets over
/// `MINIMAP_VIEWPORT_ANIMATION_US`), strictly reaching `1 << 24` when `elapsed >= MINIMAP_VIEWPORT_ANIMATION_US`.
#[must_use]
pub fn ease_out_q24(elapsed: Micros) -> i64 {
    let total = MINIMAP_VIEWPORT_ANIMATION_US.as_us();
    let clamped = elapsed.as_us().min(total);
    if clamped >= total {
        return Q24_ONE;
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "clamped < 1 << 17 so shifted Q8 bucket is in 0..=255"
    )]
    let t_q8 = (clamped >> ANIMATION_SHIFT_TO_Q8) as u32;
    #[expect(
        clippy::cast_possible_truncation,
        reason = "Q8_ONE is constant 256 which fits in u32"
    )]
    let u = (Q8_ONE as u32) - t_q8;
    Q24_ONE - i64::from(u * u * u)
}

/// Sign-magnitude symmetric half-up rounding of `delta * ease_q24 / (1 << 24)`.
///
/// Eliminates the `-1 px` jump/overshoot floor bias of two's-complement negative right shifts.
#[must_use]
pub const fn round_half_up_q24(delta: i32, ease_q24: i64) -> i32 {
    if ease_q24 <= 0 {
        return 0;
    }
    if ease_q24 >= Q24_ONE {
        return delta;
    }
    let e = ease_q24.cast_unsigned();
    let mag = delta.unsigned_abs() as u64;
    // `mag <= 2^31` and `e < 2^24`, so `mag * e + 2^23 < 2^56 << u64::MAX` (zero overflow)
    // and `rounded <= mag`.
    let rounded = (mag * e + Q24_HALF.cast_unsigned()) >> 24;
    #[expect(
        clippy::cast_possible_truncation,
        reason = "rounded <= delta.unsigned_abs() <= 2^31; sign matches delta so result fits in i32"
    )]
    if delta >= 0 {
        rounded as i32
    } else {
        (-(rounded.cast_signed())) as i32
    }
}

/// Evaluate one interpolated band between already-clamped `start` and `target`
/// for a fixed-point Q24 easing factor in `0..=Q24_ONE`.
#[must_use]
pub fn interpolate_band_with_factor(
    start: ViewportBandPx,
    target: ViewportBandPx,
    ease_q24: i64,
    bounds: ViewportBandPx,
    min_height_px: i32,
) -> ViewportBandPx {
    let clamped_ease = clamp_i64_nonpanicking(ease_q24, 0, Q24_ONE);
    if clamped_ease == 0 {
        return clamp_band_to_norm_bounds(start, bounds, min_height_px);
    }
    if clamped_ease == Q24_ONE {
        return clamp_band_to_norm_bounds(target, bounds, min_height_px);
    }
    let d_top = target.top.saturating_sub(start.top);
    let d_bottom = target.bottom().saturating_sub(start.bottom());
    let top = start
        .top
        .saturating_add(round_half_up_q24(d_top, clamped_ease));
    let bottom = start
        .bottom()
        .saturating_add(round_half_up_q24(d_bottom, clamped_ease));
    clamp_viewport_band_to_bounds(
        top,
        bottom,
        bounds.top,
        bounds.bottom(),
        bounds.bottom(),
        min_height_px,
    )
    .unwrap_or(target)
}

/// Evaluate one interpolated band between already-clamped `start` and `target` at `elapsed`.
#[must_use]
fn interpolate_clamped_bands(
    start: ViewportBandPx,
    target: ViewportBandPx,
    elapsed: Micros,
    bounds: ViewportBandPx,
    min_height_px: i32,
) -> ViewportBandPx {
    interpolate_band_with_factor(start, target, ease_out_q24(elapsed), bounds, min_height_px)
}

/// Arm zoom transition synchronously before GTK revalidates `source_view` line heights.
#[must_use]
pub fn arm_zoom_transition(
    phase: ViewportIndicatorPhase,
    current_displayed: ViewportBandPx,
) -> ViewportIndicatorPhase {
    match phase {
        ViewportIndicatorPhase::Uninitialized => ViewportIndicatorPhase::Uninitialized,
        ViewportIndicatorPhase::Tracking => ViewportIndicatorPhase::ZoomTransitionArmed {
            frozen: current_displayed,
        },
        ViewportIndicatorPhase::ZoomTransitionArmed { .. }
        | ViewportIndicatorPhase::Interpolating { .. } => phase,
        ViewportIndicatorPhase::Held {
            frozen,
            pending_target,
            ..
        } => ViewportIndicatorPhase::Held {
            frozen,
            pending_target,
            release: ViewportReleasePolicy {
                animate_to_settled: true,
            },
        },
    }
}

/// Hold the currently displayed viewport band across `RenderHoldOverlay` or dense restyle.
#[must_use]
pub fn hold_viewport_indicator(
    phase: ViewportIndicatorPhase,
    current_displayed: ViewportBandPx,
    release: ViewportReleasePolicy,
) -> ViewportIndicatorPhase {
    match phase {
        ViewportIndicatorPhase::Uninitialized => ViewportIndicatorPhase::Uninitialized,
        ViewportIndicatorPhase::Interpolating { target, .. } => ViewportIndicatorPhase::Held {
            frozen: current_displayed,
            pending_target: Some(target),
            release,
        },
        ViewportIndicatorPhase::Held {
            frozen,
            pending_target,
            release: existing,
        } => ViewportIndicatorPhase::Held {
            frozen,
            pending_target,
            release: ViewportReleasePolicy {
                animate_to_settled: existing.animate_to_settled || release.animate_to_settled,
            },
        },
        ViewportIndicatorPhase::Tracking | ViewportIndicatorPhase::ZoomTransitionArmed { .. } => {
            ViewportIndicatorPhase::Held {
                frozen: current_displayed,
                pending_target: Some(current_displayed),
                release,
            }
        }
    }
}

/// Release an active hold, easing to `settled_target` (or the latest pending target) when policy + settings permit.
#[must_use]
pub fn release_viewport_indicator(
    phase: ViewportIndicatorPhase,
    current_displayed: ViewportBandPx,
    bounds: ViewportBandPx,
    min_height_px: i32,
    animations_enabled: bool,
    override_release: Option<ViewportReleasePolicy>,
    settled_target: Option<ViewportBandPx>,
) -> ViewportStepOutcome {
    match phase {
        ViewportIndicatorPhase::Held {
            frozen,
            pending_target,
            release,
        } => {
            let start = clamp_band_to_norm_bounds(frozen, bounds, min_height_px);
            let target = clamp_band_to_norm_bounds(
                settled_target.or(pending_target).unwrap_or(frozen),
                bounds,
                min_height_px,
            );
            let policy = override_release.unwrap_or(release);
            if !policy.animate_to_settled || !animations_enabled || start == target {
                return ViewportStepOutcome {
                    displayed: target,
                    phase: ViewportIndicatorPhase::Tracking,
                    tick: TickControl::Stop,
                };
            }
            ViewportStepOutcome {
                displayed: start,
                phase: ViewportIndicatorPhase::Interpolating {
                    start,
                    target,
                    elapsed: Micros::ZERO,
                },
                tick: TickControl::Continue,
            }
        }
        ViewportIndicatorPhase::Uninitialized => ViewportStepOutcome {
            displayed: current_displayed,
            phase: ViewportIndicatorPhase::Uninitialized,
            tick: TickControl::Stop,
        },
        ViewportIndicatorPhase::Interpolating { target, .. } => {
            if animations_enabled && current_displayed != target {
                ViewportStepOutcome {
                    displayed: current_displayed,
                    phase,
                    tick: TickControl::Continue,
                }
            } else {
                ViewportStepOutcome {
                    displayed: target,
                    phase: ViewportIndicatorPhase::Tracking,
                    tick: TickControl::Stop,
                }
            }
        }
        ViewportIndicatorPhase::Tracking | ViewportIndicatorPhase::ZoomTransitionArmed { .. } => {
            ViewportStepOutcome {
                displayed: current_displayed,
                phase,
                tick: TickControl::Stop,
            }
        }
    }
}

/// Apply a newly computed `target` band under `trigger`.
#[must_use]
pub fn transition_viewport_indicator(
    phase: ViewportIndicatorPhase,
    current_displayed: ViewportBandPx,
    target: ViewportBandPx,
    bounds: ViewportBandPx,
    min_height_px: i32,
    trigger: ViewportTransitionTrigger,
    animations_enabled: bool,
) -> ViewportStepOutcome {
    let clamped_target = clamp_band_to_norm_bounds(target, bounds, min_height_px);

    if let ViewportIndicatorPhase::Held {
        frozen, release, ..
    } = phase
    {
        let next_release = match trigger {
            ViewportTransitionTrigger::DirectScroll => ViewportReleasePolicy {
                animate_to_settled: false,
            },
            ViewportTransitionTrigger::ZoomOrReflow | ViewportTransitionTrigger::LayoutSync => {
                release
            }
        };
        return ViewportStepOutcome {
            displayed: frozen,
            phase: ViewportIndicatorPhase::Held {
                frozen,
                pending_target: Some(clamped_target),
                release: next_release,
            },
            tick: TickControl::Stop,
        };
    }

    if phase == ViewportIndicatorPhase::Uninitialized {
        return ViewportStepOutcome {
            displayed: clamped_target,
            phase: ViewportIndicatorPhase::Tracking,
            tick: TickControl::Stop,
        };
    }

    if trigger == ViewportTransitionTrigger::DirectScroll || !animations_enabled {
        return ViewportStepOutcome {
            displayed: clamped_target,
            phase: ViewportIndicatorPhase::Tracking,
            tick: TickControl::Stop,
        };
    }

    let clamped_current = clamp_band_to_norm_bounds(current_displayed, bounds, min_height_px);

    match phase {
        ViewportIndicatorPhase::Tracking => {
            if trigger == ViewportTransitionTrigger::LayoutSync || clamped_current == clamped_target
            {
                ViewportStepOutcome {
                    displayed: clamped_target,
                    phase: ViewportIndicatorPhase::Tracking,
                    tick: TickControl::Stop,
                }
            } else {
                ViewportStepOutcome {
                    displayed: clamped_current,
                    phase: ViewportIndicatorPhase::Interpolating {
                        start: clamped_current,
                        target: clamped_target,
                        elapsed: Micros::ZERO,
                    },
                    tick: TickControl::Continue,
                }
            }
        }
        ViewportIndicatorPhase::ZoomTransitionArmed { frozen } => {
            let clamped_frozen = clamp_band_to_norm_bounds(frozen, bounds, min_height_px);
            if clamped_frozen == clamped_target {
                let next_phase = if trigger == ViewportTransitionTrigger::ZoomOrReflow {
                    ViewportIndicatorPhase::Tracking
                } else {
                    ViewportIndicatorPhase::ZoomTransitionArmed {
                        frozen: clamped_frozen,
                    }
                };
                ViewportStepOutcome {
                    displayed: clamped_frozen,
                    phase: next_phase,
                    tick: TickControl::Stop,
                }
            } else {
                ViewportStepOutcome {
                    displayed: clamped_frozen,
                    phase: ViewportIndicatorPhase::Interpolating {
                        start: clamped_frozen,
                        target: clamped_target,
                        elapsed: Micros::ZERO,
                    },
                    tick: TickControl::Continue,
                }
            }
        }
        ViewportIndicatorPhase::Interpolating {
            start,
            target: active_target,
            elapsed,
        } => {
            if clamped_target == clamped_current {
                ViewportStepOutcome {
                    displayed: clamped_target,
                    phase: ViewportIndicatorPhase::Tracking,
                    tick: TickControl::Stop,
                }
            } else if clamped_target == active_target {
                // Keep ongoing interpolation clock intact so repeated layout signals cannot starve convergence.
                ViewportStepOutcome {
                    displayed: clamped_current,
                    phase: ViewportIndicatorPhase::Interpolating {
                        start,
                        target: active_target,
                        elapsed,
                    },
                    tick: TickControl::Continue,
                }
            } else {
                ViewportStepOutcome {
                    displayed: clamped_current,
                    phase: ViewportIndicatorPhase::Interpolating {
                        start: clamped_current,
                        target: clamped_target,
                        elapsed: Micros::ZERO,
                    },
                    tick: TickControl::Continue,
                }
            }
        }
        ViewportIndicatorPhase::Uninitialized | ViewportIndicatorPhase::Held { .. } => {
            ViewportStepOutcome {
                displayed: clamped_target,
                phase: ViewportIndicatorPhase::Tracking,
                tick: TickControl::Stop,
            }
        }
    }
}

/// Advance an active `Interpolating` phase by `dt`.
#[must_use]
pub fn advance_viewport_indicator_tick(
    phase: ViewportIndicatorPhase,
    current_displayed: ViewportBandPx,
    dt: Micros,
    bounds: ViewportBandPx,
    min_height_px: i32,
    animations_enabled: bool,
) -> ViewportStepOutcome {
    match phase {
        ViewportIndicatorPhase::Interpolating {
            start,
            target,
            elapsed,
        } => {
            let clamped_target = clamp_band_to_norm_bounds(target, bounds, min_height_px);
            if !animations_enabled {
                return ViewportStepOutcome {
                    displayed: clamped_target,
                    phase: ViewportIndicatorPhase::Tracking,
                    tick: TickControl::Stop,
                };
            }
            let clamped_start = clamp_band_to_norm_bounds(start, bounds, min_height_px);
            let next_elapsed = elapsed.saturating_add(dt);
            if next_elapsed.as_us() >= MINIMAP_VIEWPORT_ANIMATION_US.as_us() {
                return ViewportStepOutcome {
                    displayed: clamped_target,
                    phase: ViewportIndicatorPhase::Tracking,
                    tick: TickControl::Stop,
                };
            }
            let displayed = interpolate_clamped_bands(
                clamped_start,
                clamped_target,
                next_elapsed,
                bounds,
                min_height_px,
            );
            ViewportStepOutcome {
                displayed,
                phase: ViewportIndicatorPhase::Interpolating {
                    start: clamped_start,
                    target: clamped_target,
                    elapsed: next_elapsed,
                },
                tick: TickControl::Continue,
            }
        }
        other => ViewportStepOutcome {
            displayed: current_displayed,
            phase: other,
            tick: TickControl::Stop,
        },
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn test_bounds() -> ViewportBandPx {
        ViewportBandPx::new(5, 400)
    }

    #[test]
    fn constants_match_documented_policy() {
        assert_eq!(MINIMAP_VIEWPORT_MIN_HEIGHT_PX, 2);
        assert_eq!(MINIMAP_BOTTOM_MARGIN_HYSTERESIS_PX, 1);
        assert_eq!(MINIMAP_VIEWPORT_ANIMATION_US, Micros::from_us(1 << 17));
        assert_eq!(MINIMAP_ZOOM_SETTLE_DEBOUNCE_MS, 120);
    }

    #[test]
    fn predictive_bottom_margin_guards_zero_and_negatives() {
        assert_eq!(
            predict_scaled_source_map_bottom_margin(
                0,
                5,
                ZoomScaleTransition {
                    old_zoom: 400,
                    new_zoom: 50
                }
            ),
            Some(0)
        );
        assert_eq!(
            predict_scaled_source_map_bottom_margin(
                100,
                5,
                ZoomScaleTransition {
                    old_zoom: 100,
                    new_zoom: 200
                }
            ),
            Some(48)
        );
        assert_eq!(
            predict_scaled_source_map_bottom_margin(
                -1,
                5,
                ZoomScaleTransition {
                    old_zoom: 100,
                    new_zoom: 200
                }
            ),
            None
        );
        assert_eq!(
            predict_scaled_source_map_bottom_margin(
                100,
                -1,
                ZoomScaleTransition {
                    old_zoom: 100,
                    new_zoom: 200
                }
            ),
            None
        );
        assert_eq!(
            predict_scaled_source_map_bottom_margin(
                100,
                5,
                ZoomScaleTransition {
                    old_zoom: 0,
                    new_zoom: 200
                }
            ),
            None
        );
        assert_eq!(
            predict_scaled_source_map_bottom_margin(
                100,
                5,
                ZoomScaleTransition {
                    old_zoom: 100,
                    new_zoom: 0
                }
            ),
            None
        );
    }

    #[test]
    fn hysteresis_respects_zero_crossing_and_one_px_suppression() {
        assert!(!should_apply_bottom_margin_update(10, 10));
        assert!(should_apply_bottom_margin_update(0, 1));
        assert!(should_apply_bottom_margin_update(1, 0));
        assert!(!should_apply_bottom_margin_update(10, 11));
        assert!(!should_apply_bottom_margin_update(11, 10));
        assert!(should_apply_bottom_margin_update(10, 12));
    }

    #[test]
    fn ease_out_q24_exhaustive_sweep_is_monotone_and_bounded() {
        let mut prev = 0i64;
        for us in 0..=(MINIMAP_VIEWPORT_ANIMATION_US.as_us() + 16) {
            let cur = ease_out_q24(Micros::from_us(us));
            assert!(cur >= prev, "decreased at {us}: {prev} -> {cur}");
            assert!((0..=Q24_ONE).contains(&cur));
            if us >= MINIMAP_VIEWPORT_ANIMATION_US.as_us() {
                assert_eq!(cur, Q24_ONE);
            }
            prev = cur;
        }
    }

    #[test]
    fn round_half_up_q24_is_sign_magnitude_symmetric() {
        for delta in -256i32..=256 {
            assert_eq!(round_half_up_q24(delta, 0), 0);
            assert_eq!(round_half_up_q24(delta, Q24_ONE), delta);
            for shift in 0..=256u64 {
                let linear_ease = (Q24_ONE * i64::try_from(shift).unwrap_or(0)) >> 8;
                assert_eq!(
                    round_half_up_q24(-delta, linear_ease),
                    -round_half_up_q24(delta, linear_ease)
                );
                let cubic_ease = ease_out_q24(Micros::from_us(shift << ANIMATION_SHIFT_TO_Q8));
                assert_eq!(
                    round_half_up_q24(-delta, cubic_ease),
                    -round_half_up_q24(delta, cubic_ease)
                );
            }
        }
    }

    #[test]
    fn scale_subline_half_up_handles_extremes() {
        assert_eq!(scale_subline_half_up(100, -5, 10), 0);
        assert_eq!(scale_subline_half_up(100, 15, 10), 100);
        assert_eq!(scale_subline_half_up(100, 1, 2), 50);
        assert_eq!(scale_subline_half_up(0, 1, 2), 0);
        assert_eq!(scale_subline_half_up(100, 1, 0), 0);
        assert_eq!(scale_subline_half_up(i32::MAX, 1, 2), i32::MAX / 2 + 1);
    }

    #[test]
    fn zoom_arm_hold_and_retarget_do_not_starve_or_jump() {
        let bounds = test_bounds();
        let start = ViewportBandPx::new(20, 80);
        let target = ViewportBandPx::new(30, 40);

        // First layout from Uninitialized snaps without easing.
        let init = transition_viewport_indicator(
            ViewportIndicatorPhase::Uninitialized,
            ViewportBandPx::default(),
            start,
            bounds,
            MINIMAP_VIEWPORT_MIN_HEIGHT_PX,
            ViewportTransitionTrigger::ZoomOrReflow,
            true,
        );
        assert_eq!(init.displayed, start);
        assert_eq!(init.phase, ViewportIndicatorPhase::Tracking);

        // Arm zoom before GtkTextView validates layout; same target stays armed; new target eases.
        let armed = arm_zoom_transition(init.phase, init.displayed);
        let same = transition_viewport_indicator(
            armed,
            init.displayed,
            start,
            bounds,
            MINIMAP_VIEWPORT_MIN_HEIGHT_PX,
            ViewportTransitionTrigger::LayoutSync,
            true,
        );
        assert!(matches!(
            same.phase,
            ViewportIndicatorPhase::ZoomTransitionArmed { .. }
        ));

        let began = transition_viewport_indicator(
            same.phase,
            same.displayed,
            target,
            bounds,
            MINIMAP_VIEWPORT_MIN_HEIGHT_PX,
            ViewportTransitionTrigger::LayoutSync,
            true,
        );
        assert_eq!(began.tick, TickControl::Continue);

        let mid = advance_viewport_indicator_tick(
            began.phase,
            began.displayed,
            Micros::from_us(0x8000),
            bounds,
            MINIMAP_VIEWPORT_MIN_HEIGHT_PX,
            true,
        );
        assert_eq!(mid.tick, TickControl::Continue);

        // Re-delivering identical target preserves elapsed time instead of restarting curve.
        let kept = transition_viewport_indicator(
            mid.phase,
            mid.displayed,
            target,
            bounds,
            MINIMAP_VIEWPORT_MIN_HEIGHT_PX,
            ViewportTransitionTrigger::LayoutSync,
            true,
        );
        assert_eq!(kept.phase, mid.phase);

        // Holding freezes current displayed band and preserves target.
        let held = hold_viewport_indicator(
            kept.phase,
            kept.displayed,
            ViewportReleasePolicy {
                animate_to_settled: true,
            },
        );
        let released = release_viewport_indicator(
            held,
            kept.displayed,
            bounds,
            MINIMAP_VIEWPORT_MIN_HEIGHT_PX,
            true,
            None,
            None,
        );
        assert_eq!(released.displayed, kept.displayed);
        assert_eq!(released.tick, TickControl::Continue);
    }

    #[derive(Clone, Copy, Debug)]
    enum SeqOp {
        Trigger(ViewportTransitionTrigger, i16, i16),
        Tick(u32),
        Hold(bool),
        Release(Option<bool>, Option<(i16, i16)>),
        ArmZoom,
        ToggleAnim(bool),
    }

    fn seq_op_strategy() -> impl Strategy<Value = SeqOp> {
        prop_oneof![
            (
                prop_oneof![
                    Just(ViewportTransitionTrigger::DirectScroll),
                    Just(ViewportTransitionTrigger::ZoomOrReflow),
                    Just(ViewportTransitionTrigger::LayoutSync),
                ],
                0i16..=600,
                1i16..=300,
            )
                .prop_map(|(tr, top, h)| SeqOp::Trigger(tr, top, h)),
            (1u32..=50_000).prop_map(SeqOp::Tick),
            any::<bool>().prop_map(SeqOp::Hold),
            (
                prop::option::of(any::<bool>()),
                prop::option::of((0i16..=600, 1i16..=300)),
            )
                .prop_map(|(ov, settled)| SeqOp::Release(ov, settled)),
            Just(SeqOp::ArmZoom),
            any::<bool>().prop_map(SeqOp::ToggleAnim),
        ]
    }

    fn assert_expected_tick(phase: ViewportIndicatorPhase, tick: TickControl) {
        let expected = if matches!(phase, ViewportIndicatorPhase::Interpolating { .. }) {
            TickControl::Continue
        } else {
            TickControl::Stop
        };
        assert_eq!(tick, expected);
    }

    fn assert_sequence_invariants(bounds: ViewportBandPx, ops: &[SeqOp]) {
        let mut phase = ViewportIndicatorPhase::Uninitialized;
        let mut displayed = ViewportBandPx::default();
        let mut anim = true;
        for &op in ops {
            match op {
                SeqOp::Trigger(tr, top, h) => {
                    let prev_phase = phase;
                    let prev_displayed = displayed;
                    let target = ViewportBandPx::new(i32::from(top), i32::from(h));
                    let out = transition_viewport_indicator(
                        phase,
                        displayed,
                        target,
                        bounds,
                        MINIMAP_VIEWPORT_MIN_HEIGHT_PX,
                        tr,
                        anim,
                    );
                    assert_expected_tick(out.phase, out.tick);
                    if matches!(prev_phase, ViewportIndicatorPhase::Held { .. }) {
                        assert_eq!(out.displayed, prev_displayed);
                        assert!(matches!(out.phase, ViewportIndicatorPhase::Held { .. }));
                    } else if tr == ViewportTransitionTrigger::DirectScroll || !anim {
                        assert_eq!(out.phase, ViewportIndicatorPhase::Tracking);
                        assert_eq!(out.tick, TickControl::Stop);
                        assert_eq!(
                            out.displayed,
                            clamp_band_to_norm_bounds(
                                target,
                                bounds,
                                MINIMAP_VIEWPORT_MIN_HEIGHT_PX
                            )
                        );
                    }
                    displayed = out.displayed;
                    phase = out.phase;
                }
                SeqOp::Tick(dt) => {
                    let prev_phase = phase;
                    let prev_displayed = displayed;
                    let out = advance_viewport_indicator_tick(
                        phase,
                        displayed,
                        Micros::from_us(u64::from(dt)),
                        bounds,
                        MINIMAP_VIEWPORT_MIN_HEIGHT_PX,
                        anim,
                    );
                    assert_expected_tick(out.phase, out.tick);
                    if matches!(prev_phase, ViewportIndicatorPhase::Held { .. }) {
                        assert_eq!(out.displayed, prev_displayed);
                        assert_eq!(out.phase, prev_phase);
                    }
                    displayed = out.displayed;
                    phase = out.phase;
                }
                SeqOp::Hold(a) => {
                    phase = hold_viewport_indicator(
                        phase,
                        displayed,
                        ViewportReleasePolicy {
                            animate_to_settled: a,
                        },
                    );
                }
                SeqOp::Release(ov, settled) => {
                    let out = release_viewport_indicator(
                        phase,
                        displayed,
                        bounds,
                        MINIMAP_VIEWPORT_MIN_HEIGHT_PX,
                        anim,
                        ov.map(|animate_to_settled| ViewportReleasePolicy { animate_to_settled }),
                        settled.map(|(t, h)| ViewportBandPx::new(i32::from(t), i32::from(h))),
                    );
                    assert_expected_tick(out.phase, out.tick);
                    displayed = out.displayed;
                    phase = out.phase;
                }
                SeqOp::ArmZoom => {
                    phase = arm_zoom_transition(phase, displayed);
                }
                SeqOp::ToggleAnim(next) => {
                    anim = next;
                }
            }
            if phase != ViewportIndicatorPhase::Uninitialized {
                assert!(displayed.top >= bounds.top);
                assert!(displayed.bottom() <= bounds.bottom());
                assert!(displayed.height >= MINIMAP_VIEWPORT_MIN_HEIGHT_PX.min(bounds.height));
            }
        }
        if matches!(phase, ViewportIndicatorPhase::Interpolating { .. }) {
            let final_out = advance_viewport_indicator_tick(
                phase,
                displayed,
                MINIMAP_VIEWPORT_ANIMATION_US,
                bounds,
                MINIMAP_VIEWPORT_MIN_HEIGHT_PX,
                anim,
            );
            assert_eq!(final_out.phase, ViewportIndicatorPhase::Tracking);
            assert_eq!(final_out.tick, TickControl::Stop);
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(4_000))]

        #[test]
        fn sequence_invariants_4k(
            lower in 0i16..=40,
            bounds_h in 12i16..=420,
            ops in prop::collection::vec(seq_op_strategy(), 1..=24),
        ) {
            assert_sequence_invariants(
                ViewportBandPx::new(i32::from(lower), i32::from(bounds_h)),
                &ops,
            );
        }
    }

    #[cfg(feature = "property-tests")]
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(20_000))]

        #[test]
        fn sequence_invariants_deep_20k(
            lower in 0i16..=40,
            bounds_h in 12i16..=420,
            ops in prop::collection::vec(seq_op_strategy(), 1..=36),
        ) {
            assert_sequence_invariants(
                ViewportBandPx::new(i32::from(lower), i32::from(bounds_h)),
                &ops,
            );
        }
    }
}

#[cfg(kani)]
mod kani_proofs;
