// SPDX-License-Identifier: GPL-3.0-or-later

//! Kani harnesses for [`super`] (`document::minimap_viewport`).

use super::{
    MINIMAP_VIEWPORT_ANIMATION_US, Micros, Q24_HALF, Q24_ONE, TickControl, ViewportBandInput,
    ViewportBandPx, ViewportIndicatorPhase, ViewportReleasePolicy, ViewportTransitionTrigger,
    ZoomScaleTransition, advance_viewport_indicator_tick, arm_zoom_transition,
    clamp_viewport_band_to_bounds, ease_out_q24, hold_viewport_indicator,
    interpolate_band_with_factor, predict_scaled_source_map_bottom_margin,
    project_viewport_band_from_lines, release_viewport_indicator, round_half_up_q24,
    scale_subline_half_up, should_apply_bottom_margin_update, transition_viewport_indicator,
};

fn bounded_bounds() -> (i32, i32, i32) {
    let lower: i32 = kani::any();
    let height: i32 = kani::any();
    let min_h: i32 = kani::any();
    kani::assume(lower >= 0 && lower <= 64);
    kani::assume(height >= 1 && height <= 256);
    kani::assume(min_h >= 1 && min_h <= 8);
    (lower, height, min_h)
}

fn compact_bounds() -> (i32, i32, i32) {
    let lower: i32 = kani::any();
    let height: i32 = kani::any();
    let min_h: i32 = kani::any();
    kani::assume(lower >= 0 && lower <= 8);
    kani::assume(height >= 1 && height <= 16);
    kani::assume(min_h >= 1 && min_h <= 4);
    (lower, height, min_h)
}

fn bounded_valid_band(bounds: ViewportBandPx, min_h: i32) -> ViewportBandPx {
    let top: i32 = kani::any();
    let h: i32 = kani::any();
    let eff_min = min_h.min(bounds.height);
    kani::assume(top >= bounds.top && top <= bounds.bottom() - eff_min);
    kani::assume(h >= eff_min && h <= bounds.bottom() - top);
    ViewportBandPx::new(top, h)
}

#[kani::proof]
fn minimap_viewport_predict_bottom_margin_bounds_and_zero() {
    let current_margin: i32 = kani::any();
    let map_top: i32 = kani::any();
    let old_zoom: u32 = kani::any();
    let new_zoom: u32 = kani::any();
    kani::assume(current_margin >= -2 && current_margin <= 256);
    kani::assume(map_top >= -2 && map_top <= 32);
    kani::assume(old_zoom == 0 || (old_zoom >= 50 && old_zoom <= 400));
    kani::assume(new_zoom == 0 || (new_zoom >= 50 && new_zoom <= 400));

    let res = predict_scaled_source_map_bottom_margin(
        current_margin,
        map_top,
        ZoomScaleTransition { old_zoom, new_zoom },
    );

    let invalid = current_margin < 0 || map_top < 0 || old_zoom == 0 || new_zoom == 0;
    kani::cover!(invalid);
    kani::cover!(!invalid && current_margin == 0);
    kani::cover!(!invalid && current_margin > 0 && new_zoom > old_zoom);

    if invalid {
        assert_eq!(res, None);
    } else {
        let out = res.expect("bounded valid zoom rescale fits in i32");
        assert!(out >= 0);
        if current_margin == 0 {
            assert_eq!(out, 0);
        } else if old_zoom == new_zoom {
            assert_eq!(out, current_margin);
        } else if new_zoom > old_zoom {
            assert!(out <= current_margin);
        }
        // Exact half-up tie-break pins `(101 * 100 + 200/2) / 200 - 5 == 46` against `% 2` drift.
        assert_eq!(
            predict_scaled_source_map_bottom_margin(
                96,
                5,
                ZoomScaleTransition {
                    old_zoom: 100,
                    new_zoom: 200,
                },
            ),
            Some(46)
        );
    }
}

#[kani::proof]
fn minimap_viewport_scale_subline_half_up_exact() {
    let line_h: i32 = kani::any();
    let num: i32 = kani::any();
    let den: i32 = kani::any();
    kani::assume(line_h >= -4 && line_h <= 256);
    kani::assume(num >= -4 && num <= 512);
    kani::assume(den >= -4 && den <= 512);

    let out = scale_subline_half_up(line_h, num, den);
    kani::cover!(line_h <= 0 || den <= 0 || num <= 0);
    kani::cover!(line_h > 0 && den > 0 && num >= den);
    kani::cover!(line_h > 0 && den > 0 && num > 0 && num < den);

    if line_h <= 0 || den <= 0 || num <= 0 {
        assert_eq!(out, 0);
    } else if num >= den {
        assert_eq!(out, line_h);
    } else {
        let lhs = i64::from(out) * i64::from(den);
        let target = i64::from(line_h) * i64::from(num);
        assert!(out >= 0 && out <= line_h);
        assert!(lhs + i64::from(den) - i64::from(den) / 2 >= target);
        assert!(lhs - i64::from(den) / 2 <= target);
    }
}

#[kani::proof]
fn minimap_viewport_hysteresis_irreflexive_and_symmetric() {
    let a: i32 = kani::any();
    let b: i32 = kani::any();
    kani::assume(a >= 0 && a <= 4096);
    kani::assume(b >= 0 && b <= 4096);

    assert!(!should_apply_bottom_margin_update(a, a));
    assert_eq!(
        should_apply_bottom_margin_update(a, b),
        should_apply_bottom_margin_update(b, a)
    );
    kani::cover!(a == 0 && b == 1 && should_apply_bottom_margin_update(a, b));
    kani::cover!(a > 0 && b > 0 && a != b && !should_apply_bottom_margin_update(a, b));

    if a > 0 && b > 0 && a.abs_diff(b) <= 1 {
        assert!(!should_apply_bottom_margin_update(a, b));
    }
    if a != b && (a == 0 || b == 0 || a.abs_diff(b) > 1) {
        assert!(should_apply_bottom_margin_update(a, b));
    }
}

#[kani::proof]
fn minimap_viewport_ease_q24_bounds_and_monotone() {
    let t1: u64 = kani::any();
    let t2: u64 = kani::any();
    kani::assume(t1 <= t2);
    kani::assume(t2 <= (1 << 18));

    let e1 = ease_out_q24(Micros::from_us(t1));
    let e2 = ease_out_q24(Micros::from_us(t2));
    kani::cover!(e1 == 0 && e2 > 0 && e2 < Q24_ONE);
    kani::cover!(e2 == Q24_ONE);

    assert!(e1 >= 0 && e1 <= Q24_ONE);
    assert!(e2 >= 0 && e2 <= Q24_ONE);
    assert!(e1 <= e2);
    if t1 == 0 {
        assert_eq!(e1, 0);
    }
    if t2 >= MINIMAP_VIEWPORT_ANIMATION_US.as_us() {
        assert_eq!(e2, Q24_ONE);
    }
}

#[kani::proof]
fn minimap_viewport_round_half_up_symmetric() {
    let d: i32 = kani::any();
    let e: i64 = kani::any();
    kani::assume(d >= -2048 && d <= 2048);
    kani::assume(e >= 0 && e <= Q24_ONE);

    let pos = round_half_up_q24(d, e);
    assert_eq!(round_half_up_q24(-d, e), -pos);
    assert_eq!(round_half_up_q24(d, 0), 0);
    assert_eq!(round_half_up_q24(d, -1), 0);
    assert_eq!(round_half_up_q24(d, Q24_ONE), d);
    assert_eq!(round_half_up_q24(d, Q24_ONE + 1), d);
    kani::cover!(d > 0 && e > 0 && e < Q24_ONE && pos > 0 && pos < d);
    kani::cover!(d < 0 && e > 0 && e < Q24_ONE && pos < 0 && pos > d);
}

#[kani::proof]
fn minimap_viewport_round_half_up_monotone() {
    let d: i32 = kani::any();
    let e1: i64 = kani::any();
    let e2: i64 = kani::any();
    kani::assume(d >= 0 && d <= 256);
    kani::assume(e1 >= 0 && e1 <= Q24_ONE);
    kani::assume(e2 >= e1 && e2 <= Q24_ONE);

    let r1 = round_half_up_q24(d, e1);
    let r2 = round_half_up_q24(d, e2);
    kani::cover!(d > 0 && r1 > 0 && r2 >= r1 && r2 < d);
    assert!(0 <= r1 && r1 <= r2 && r2 <= d);
}

#[kani::proof]
fn minimap_viewport_clamp_preserves_band_order() {
    let (lower, b_h, min_h) = bounded_bounds();
    let bounds = ViewportBandPx::new(lower, b_h);
    let eff_min = min_h.min(bounds.height);
    let top1: i32 = kani::any();
    let bot1: i32 = kani::any();
    let top2: i32 = kani::any();
    let bot2: i32 = kani::any();
    kani::assume(top1 >= bounds.top - 16 && top1 <= bounds.bottom() + 16);
    kani::assume(bot1 >= top1 && bot1 <= bounds.bottom() + 16);
    kani::assume(top2 >= top1 && top2 <= bounds.bottom() + 16);
    kani::assume(bot2 >= bot1.max(top2) && bot2 <= bounds.bottom() + 16);

    let c1 = clamp_viewport_band_to_bounds(
        top1,
        bot1,
        bounds.top,
        bounds.bottom(),
        bounds.bottom(),
        min_h,
    )
    .expect("bounded bounds fit");
    let c2 = clamp_viewport_band_to_bounds(
        top2,
        bot2,
        bounds.top,
        bounds.bottom(),
        bounds.bottom(),
        min_h,
    )
    .expect("bounded bounds fit");
    kani::cover!(top1 < bounds.top);
    kani::cover!(bot2 > bounds.bottom());
    kani::cover!(bot1 - top1 < eff_min && bounds.height > eff_min);
    assert!(c1.top >= bounds.top && c1.bottom() <= bounds.bottom() && c1.height >= eff_min);
    assert!(c2.top >= bounds.top && c2.bottom() <= bounds.bottom() && c2.height >= eff_min);
    assert!(c1.top <= c2.top);
    assert!(c1.bottom() <= c2.bottom());
}

#[kani::proof]
fn minimap_viewport_step_contained_and_height_preserved() {
    let (lower, b_h, min_h) = compact_bounds();
    let bounds = ViewportBandPx::new(lower, b_h);
    let eff_min = min_h.min(bounds.height);
    let start = bounded_valid_band(bounds, min_h);
    let target = bounded_valid_band(bounds, min_h);
    let ease_q24: i64 = kani::any();
    kani::assume(ease_q24 >= 0 && ease_q24 <= Q24_ONE);

    let d0 = interpolate_band_with_factor(start, target, 0, bounds, min_h);
    let d1 = interpolate_band_with_factor(start, target, ease_q24, bounds, min_h);
    let d_end = interpolate_band_with_factor(start, target, Q24_ONE, bounds, min_h);
    kani::cover!(
        ease_q24 > 0 && ease_q24 < Q24_ONE && start.top < target.top && d1 != start && d1 != target
    );
    kani::cover!(
        ease_q24 > 0 && ease_q24 < Q24_ONE && start.top > target.top && d1 != start && d1 != target
    );
    assert_eq!(d0, start);
    assert_eq!(d_end, target);

    assert!(d1.top >= bounds.top);
    assert!(d1.bottom() <= bounds.bottom());
    assert!(d1.height >= eff_min);
    if start.top <= target.top {
        assert!(start.top <= d1.top && d1.top <= target.top);
    } else {
        assert!(start.top >= d1.top && d1.top >= target.top);
    }
    if start.bottom() <= target.bottom() {
        assert!(start.bottom() <= d1.bottom() && d1.bottom() <= target.bottom());
    } else {
        assert!(start.bottom() >= d1.bottom() && d1.bottom() >= target.bottom());
    }
}

#[kani::proof]
fn minimap_viewport_interpolation_monotone_two_times() {
    let (lower, b_h, min_h) = compact_bounds();
    let bounds = ViewportBandPx::new(lower, b_h);
    let eff_min = min_h.min(bounds.height);
    let start = bounded_valid_band(bounds, min_h);
    let target = bounded_valid_band(bounds, min_h);
    let e1: i64 = kani::any();
    let e2: i64 = kani::any();
    kani::assume(e1 >= 0 && e1 <= e2 && e2 <= Q24_ONE);

    let d1 = interpolate_band_with_factor(start, target, e1, bounds, min_h);
    let d2 = interpolate_band_with_factor(start, target, e2, bounds, min_h);
    kani::cover!(
        d1 != start
            && d1 != d2
            && d2 != target
            && start.top < target.top
            && start.bottom() > target.bottom()
    );
    assert!(d1.height >= eff_min && d2.height >= eff_min);
    assert!(d1.top >= bounds.top && d1.bottom() <= bounds.bottom());
    assert!(d2.top >= bounds.top && d2.bottom() <= bounds.bottom());
    if start.top <= target.top {
        assert!(start.top <= d1.top && d1.top <= d2.top && d2.top <= target.top);
    } else {
        assert!(start.top >= d1.top && d1.top >= d2.top && d2.top >= target.top);
    }
    if start.bottom() <= target.bottom() {
        assert!(
            start.bottom() <= d1.bottom()
                && d1.bottom() <= d2.bottom()
                && d2.bottom() <= target.bottom()
        );
    } else {
        assert!(
            start.bottom() >= d1.bottom()
                && d1.bottom() >= d2.bottom()
                && d2.bottom() >= target.bottom()
        );
    }
}

#[kani::proof]
fn minimap_viewport_tick_lifecycle_paths() {
    let lower: i32 = kani::any();
    let b_h: i32 = kani::any();
    let min_h: i32 = kani::any();
    kani::assume(lower >= 0 && lower <= 16);
    kani::assume(b_h >= 1 && b_h <= 32);
    kani::assume(min_h >= 1 && min_h <= 4);
    let bounds = ViewportBandPx::new(lower, b_h);
    let eff_min = min_h.min(bounds.height);
    let start = bounded_valid_band(bounds, min_h);
    let target = bounded_valid_band(bounds, min_h);
    let anim: bool = kani::any();
    let elapsed_us: u64 = kani::any();
    let dt_us: u64 = kani::any();
    kani::assume(elapsed_us <= MINIMAP_VIEWPORT_ANIMATION_US.as_us());
    kani::assume(dt_us <= MINIMAP_VIEWPORT_ANIMATION_US.as_us());
    let phase = ViewportIndicatorPhase::Interpolating {
        start,
        target,
        elapsed: Micros::from_us(elapsed_us),
    };
    let out =
        advance_viewport_indicator_tick(phase, start, Micros::from_us(dt_us), bounds, min_h, anim);
    let next_elapsed = elapsed_us.saturating_add(dt_us);
    kani::cover!(start != target && anim && next_elapsed < MINIMAP_VIEWPORT_ANIMATION_US.as_us());
    kani::cover!(start != target && anim && next_elapsed >= MINIMAP_VIEWPORT_ANIMATION_US.as_us());
    kani::cover!(start != target && !anim);
    assert!(out.displayed.top >= bounds.top);
    assert!(out.displayed.bottom() <= bounds.bottom());
    assert!(out.displayed.height >= eff_min);
    if !anim || next_elapsed >= MINIMAP_VIEWPORT_ANIMATION_US.as_us() {
        assert_eq!(out.displayed, target);
        assert_eq!(out.phase, ViewportIndicatorPhase::Tracking);
        assert_eq!(out.tick, TickControl::Stop);
    } else {
        assert_eq!(
            out.phase,
            ViewportIndicatorPhase::Interpolating {
                start,
                target,
                elapsed: Micros::from_us(next_elapsed),
            }
        );
        assert_eq!(out.tick, TickControl::Continue);
        if start.top <= target.top {
            assert!(start.top <= out.displayed.top && out.displayed.top <= target.top);
        } else {
            assert!(start.top >= out.displayed.top && out.displayed.top >= target.top);
        }
        if start.bottom() <= target.bottom() {
            assert!(
                start.bottom() <= out.displayed.bottom()
                    && out.displayed.bottom() <= target.bottom()
            );
        } else {
            assert!(
                start.bottom() >= out.displayed.bottom()
                    && out.displayed.bottom() >= target.bottom()
            );
        }
    }

    let idle_phase = match kani::any::<u8>() % 4 {
        0 => ViewportIndicatorPhase::Uninitialized,
        1 => ViewportIndicatorPhase::Tracking,
        2 => ViewportIndicatorPhase::ZoomTransitionArmed { frozen: start },
        _ => ViewportIndicatorPhase::Held {
            frozen: start,
            pending_target: Some(target),
            release: ViewportReleasePolicy {
                animate_to_settled: anim,
            },
        },
    };
    let idle_out = advance_viewport_indicator_tick(
        idle_phase,
        start,
        Micros::from_us(dt_us),
        bounds,
        min_h,
        anim,
    );
    assert_eq!(idle_out.displayed, start);
    assert_eq!(idle_out.phase, idle_phase);
    assert_eq!(idle_out.tick, TickControl::Stop);
}

// Compositional monotonicity proved across:
// 1. `minimap_viewport_ease_q24_bounds_and_monotone` (t1 <= t2 => ease(t1) <= ease(t2))
// 2. `minimap_viewport_round_half_up_symmetric` + `minimap_viewport_round_half_up_monotone`
// 3. `minimap_viewport_clamp_preserves_band_order` (clamping preserves band ordering)
// 4. `minimap_viewport_step_contained_and_height_preserved` (every intermediate band stays in bounds with height >= eff_min)

#[kani::proof]
fn minimap_viewport_direct_scroll_and_reduced_motion_snap() {
    let (lower, b_h, min_h) = bounded_bounds();
    let bounds = ViewportBandPx::new(lower, b_h);
    let cur = bounded_valid_band(bounds, min_h);
    let target = bounded_valid_band(bounds, min_h);
    let start = bounded_valid_band(bounds, min_h);
    let dt: u64 = kani::any();
    kani::assume(dt <= MINIMAP_VIEWPORT_ANIMATION_US.as_us());
    let trigger: ViewportTransitionTrigger = kani::any();
    let anim: bool = kani::any();

    let phase = match kani::any::<u8>() % 3 {
        0 => ViewportIndicatorPhase::Tracking,
        1 => ViewportIndicatorPhase::ZoomTransitionArmed { frozen: start },
        _ => ViewportIndicatorPhase::Interpolating {
            start,
            target: start,
            elapsed: Micros::from_us(dt),
        },
    };

    if trigger == ViewportTransitionTrigger::DirectScroll || !anim {
        let out = transition_viewport_indicator(phase, cur, target, bounds, min_h, trigger, anim);
        assert_eq!(out.displayed, target);
        assert_eq!(out.phase, ViewportIndicatorPhase::Tracking);
        assert_eq!(out.tick, TickControl::Stop);
        kani::cover!(trigger == ViewportTransitionTrigger::DirectScroll && anim);
        kani::cover!(!anim);
    }
}

#[kani::proof]
fn minimap_viewport_uninitialized_and_zoom_arm_transitions() {
    let (lower, b_h, min_h) = bounded_bounds();
    let bounds = ViewportBandPx::new(lower, b_h);
    let first = bounded_valid_band(bounds, min_h);
    let next = bounded_valid_band(bounds, min_h);
    let trigger: ViewportTransitionTrigger = kani::any();
    let anim: bool = kani::any();

    let out_init = transition_viewport_indicator(
        ViewportIndicatorPhase::Uninitialized,
        ViewportBandPx::default(),
        first,
        bounds,
        min_h,
        trigger,
        anim,
    );
    assert_eq!(out_init.displayed, first);
    assert_eq!(out_init.phase, ViewportIndicatorPhase::Tracking);
    assert_eq!(out_init.tick, TickControl::Stop);

    let armed = arm_zoom_transition(out_init.phase, out_init.displayed);
    let arm_trigger = if kani::any() {
        ViewportTransitionTrigger::LayoutSync
    } else {
        ViewportTransitionTrigger::ZoomOrReflow
    };
    let out_arm =
        transition_viewport_indicator(armed, first, next, bounds, min_h, arm_trigger, true);
    kani::cover!(first == next && arm_trigger == ViewportTransitionTrigger::LayoutSync);
    kani::cover!(first == next && arm_trigger == ViewportTransitionTrigger::ZoomOrReflow);
    kani::cover!(first != next);
    if first == next {
        let expected_phase = if arm_trigger == ViewportTransitionTrigger::ZoomOrReflow {
            ViewportIndicatorPhase::Tracking
        } else {
            ViewportIndicatorPhase::ZoomTransitionArmed { frozen: first }
        };
        assert_eq!(out_arm.phase, expected_phase);
        assert_eq!(out_arm.tick, TickControl::Stop);
    } else {
        assert_eq!(
            out_arm.phase,
            ViewportIndicatorPhase::Interpolating {
                start: first,
                target: next,
                elapsed: Micros::ZERO,
            }
        );
        assert_eq!(out_arm.tick, TickControl::Continue);
    }
}

#[kani::proof]
fn minimap_viewport_retarget_and_hold_invariants() {
    let (lower, b_h, min_h) = bounded_bounds();
    let bounds = ViewportBandPx::new(lower, b_h);
    let start = bounded_valid_band(bounds, min_h);
    let cur = bounded_valid_band(bounds, min_h);
    let target = bounded_valid_band(bounds, min_h);
    let new_target = bounded_valid_band(bounds, min_h);
    let dt: u64 = kani::any();
    kani::assume(dt >= 1 && dt < MINIMAP_VIEWPORT_ANIMATION_US.as_us());
    kani::assume(cur != target);

    let phase = ViewportIndicatorPhase::Interpolating {
        start,
        target,
        elapsed: Micros::from_us(dt),
    };
    let same_out = transition_viewport_indicator(
        phase,
        cur,
        target,
        bounds,
        min_h,
        ViewportTransitionTrigger::LayoutSync,
        true,
    );
    assert_eq!(same_out.phase, phase);
    assert_eq!(same_out.tick, TickControl::Continue);

    kani::assume(new_target != cur && new_target != target);
    let retarget_out = transition_viewport_indicator(
        phase,
        cur,
        new_target,
        bounds,
        min_h,
        ViewportTransitionTrigger::ZoomOrReflow,
        true,
    );
    assert_eq!(
        retarget_out.phase,
        ViewportIndicatorPhase::Interpolating {
            start: cur,
            target: new_target,
            elapsed: Micros::ZERO,
        }
    );
    assert_eq!(retarget_out.tick, TickControl::Continue);

    let snap_equal = transition_viewport_indicator(
        phase,
        cur,
        cur,
        bounds,
        min_h,
        ViewportTransitionTrigger::LayoutSync,
        true,
    );
    assert_eq!(snap_equal.displayed, cur);
    assert_eq!(snap_equal.phase, ViewportIndicatorPhase::Tracking);
    assert_eq!(snap_equal.tick, TickControl::Stop);

    assert_eq!(
        arm_zoom_transition(ViewportIndicatorPhase::Uninitialized, cur),
        ViewportIndicatorPhase::Uninitialized
    );
    assert_eq!(
        arm_zoom_transition(
            ViewportIndicatorPhase::ZoomTransitionArmed { frozen: cur },
            new_target,
        ),
        ViewportIndicatorPhase::ZoomTransitionArmed { frozen: cur }
    );
    assert_eq!(arm_zoom_transition(phase, cur), phase);
    let held_init = hold_viewport_indicator(
        ViewportIndicatorPhase::Uninitialized,
        cur,
        ViewportReleasePolicy {
            animate_to_settled: true,
        },
    );
    assert_eq!(held_init, ViewportIndicatorPhase::Uninitialized);
    assert_eq!(
        arm_zoom_transition(held_init, cur),
        ViewportIndicatorPhase::Uninitialized
    );

    let held = hold_viewport_indicator(
        phase,
        cur,
        ViewportReleasePolicy {
            animate_to_settled: true,
        },
    );
    assert_eq!(arm_zoom_transition(held, cur), held);

    let held_sync = transition_viewport_indicator(
        held,
        cur,
        new_target,
        bounds,
        min_h,
        ViewportTransitionTrigger::LayoutSync,
        true,
    );
    assert_eq!(held_sync.displayed, cur);
    assert_eq!(held_sync.tick, TickControl::Stop);

    let held_scroll = transition_viewport_indicator(
        held,
        cur,
        new_target,
        bounds,
        min_h,
        ViewportTransitionTrigger::DirectScroll,
        true,
    );
    assert_eq!(held_scroll.displayed, cur);
    assert_eq!(held_scroll.tick, TickControl::Stop);
    let released = release_viewport_indicator(
        held_scroll.phase,
        held_scroll.displayed,
        bounds,
        min_h,
        true,
        None,
        None,
    );
    assert_eq!(released.displayed, new_target);
    assert_eq!(released.phase, ViewportIndicatorPhase::Tracking);
    let released_override = release_viewport_indicator(
        held_scroll.phase,
        held_scroll.displayed,
        bounds,
        min_h,
        true,
        Some(ViewportReleasePolicy {
            animate_to_settled: true,
        }),
        Some(target),
    );
    assert_eq!(released_override.displayed, cur);
    assert_eq!(released_override.tick, TickControl::Continue);
    kani::cover!(cur != new_target && new_target != target);

    // Double hold unions `animate_to_settled`, and release respects `override_release`, `!anim`, `start == target`, and `Interpolating`.
    let hold_false = hold_viewport_indicator(
        ViewportIndicatorPhase::Tracking,
        cur,
        ViewportReleasePolicy {
            animate_to_settled: false,
        },
    );
    let hold_true = hold_viewport_indicator(
        hold_false,
        cur,
        ViewportReleasePolicy {
            animate_to_settled: true,
        },
    );
    assert!(matches!(
        hold_true,
        ViewportIndicatorPhase::Held {
            release: ViewportReleasePolicy {
                animate_to_settled: true
            },
            ..
        }
    ));
    let held_none = ViewportIndicatorPhase::Held {
        frozen: cur,
        pending_target: None,
        release: ViewportReleasePolicy {
            animate_to_settled: true,
        },
    };
    let rel_none = release_viewport_indicator(held_none, cur, bounds, min_h, true, None, None);
    assert_eq!(rel_none.displayed, cur);
    assert_eq!(rel_none.phase, ViewportIndicatorPhase::Tracking);
    assert_eq!(rel_none.tick, TickControl::Stop);

    let held_same = ViewportIndicatorPhase::Held {
        frozen: cur,
        pending_target: Some(cur),
        release: ViewportReleasePolicy {
            animate_to_settled: true,
        },
    };
    let rel_same = release_viewport_indicator(held_same, cur, bounds, min_h, true, None, None);
    assert_eq!(rel_same.phase, ViewportIndicatorPhase::Tracking);
    assert_eq!(rel_same.tick, TickControl::Stop);

    let rel_anim_off = release_viewport_indicator(
        held,
        cur,
        bounds,
        min_h,
        false,
        Some(ViewportReleasePolicy {
            animate_to_settled: true,
        }),
        None,
    );
    assert_eq!(rel_anim_off.phase, ViewportIndicatorPhase::Tracking);

    let rel_interp_on = release_viewport_indicator(phase, cur, bounds, min_h, true, None, None);
    assert_eq!(rel_interp_on.tick, TickControl::Continue);
    let rel_interp_off = release_viewport_indicator(phase, cur, bounds, min_h, false, None, None);
    assert_eq!(rel_interp_off.displayed, target);
    assert_eq!(rel_interp_off.tick, TickControl::Stop);

    // Tracking paths: LayoutSync snaps, ZoomOrReflow eases iff target differs.
    let track_layout = transition_viewport_indicator(
        ViewportIndicatorPhase::Tracking,
        cur,
        target,
        bounds,
        min_h,
        ViewportTransitionTrigger::LayoutSync,
        true,
    );
    assert_eq!(track_layout.displayed, target);
    assert_eq!(track_layout.phase, ViewportIndicatorPhase::Tracking);

    let track_zoom_same = transition_viewport_indicator(
        ViewportIndicatorPhase::Tracking,
        cur,
        cur,
        bounds,
        min_h,
        ViewportTransitionTrigger::ZoomOrReflow,
        true,
    );
    assert_eq!(track_zoom_same.phase, ViewportIndicatorPhase::Tracking);

    let track_zoom_diff = transition_viewport_indicator(
        ViewportIndicatorPhase::Tracking,
        cur,
        target,
        bounds,
        min_h,
        ViewportTransitionTrigger::ZoomOrReflow,
        true,
    );
    assert_eq!(track_zoom_diff.tick, TickControl::Continue);
}

#[kani::proof]
fn minimap_viewport_subline_projection_valid_and_clamped() {
    let content_top_px: i32 = kani::any();
    let content_bottom_px: i32 = kani::any();
    let overlay_height_px: i32 = kani::any();
    let start_line_y_px: i32 = kani::any();
    let start_line_h_px: i32 = kani::any();
    let start_num_px: i32 = kani::any();
    let start_den_px: i32 = kani::any();
    let end_line_y_px: i32 = kani::any();
    let end_line_h_px: i32 = kani::any();
    let end_num_px: i32 = kani::any();
    let end_den_px: i32 = kani::any();
    let min_height_px: i32 = kani::any();

    kani::assume(content_top_px >= -2048 && content_top_px <= 2048);
    kani::assume(content_bottom_px >= -2048 && content_bottom_px <= 2048);
    kani::assume(overlay_height_px >= -32 && overlay_height_px <= 2048);
    kani::assume(start_line_y_px >= -2048 && start_line_y_px <= 2048);
    kani::assume(start_line_h_px >= -8 && start_line_h_px <= 256);
    kani::assume(start_num_px >= -256 && start_num_px <= 512);
    kani::assume(start_den_px >= -8 && start_den_px <= 512);
    kani::assume(end_line_y_px >= -2048 && end_line_y_px <= 2048);
    kani::assume(end_line_h_px >= -8 && end_line_h_px <= 256);
    kani::assume(end_num_px >= -256 && end_num_px <= 512);
    kani::assume(end_den_px >= -8 && end_den_px <= 512);
    kani::assume(min_height_px >= 0 && min_height_px <= 8);

    let out = project_viewport_band_from_lines(ViewportBandInput {
        content_top_px,
        content_bottom_px,
        overlay_height_px,
        start_line_y_px,
        start_line_h_px,
        start_num_px,
        start_den_px,
        end_line_y_px,
        end_line_h_px,
        end_num_px,
        end_den_px,
        min_height_px,
    });

    let lower = content_top_px.max(0);
    let upper = content_bottom_px.min(overlay_height_px);
    kani::cover!(out.is_none());
    kani::cover!(out.is_some() && content_top_px < 0);

    if let Some(band) = out {
        assert!(overlay_height_px > 0 && upper > lower && min_height_px > 0);
        assert!(band.top >= lower);
        assert!(band.bottom() <= upper);
        assert!(band.height >= min_height_px.min(upper - lower));
    } else {
        assert!(overlay_height_px <= 0 || upper <= lower || min_height_px <= 0);
    }
}

#[kani::proof]
#[kani::should_panic]
fn minimap_viewport_broken_negative_shift_rounding_overshoots() {
    let delta: i64 = kani::any();
    let ease: i64 = kani::any();
    kani::assume(delta >= -16 && delta <= -1);
    kani::assume(ease >= 0 && ease <= Q24_ONE);
    let broken = (delta * ease - Q24_HALF) >> 24;
    assert!(broken >= delta && broken <= 0);
}
