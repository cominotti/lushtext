// SPDX-License-Identifier: MIT OR Apache-2.0

//! Pure integer horizontal capping and allocation geometry for [`crate::ClipBin`].
//!
//! `ClipBin` defaults to `UNBOUNDED_MAX_WIDTH` (`-1` at the GObject property
//! seam, normalized to `None` here), delegating natural size and child
//! allocation width unchanged. When configured with a non-negative pixel cap
//! (`Some(cap)`), these functions bound horizontal natural size, vertical
//! `for_size` queries, and snapshot clipping while ensuring the child's
//! allocation width never drops below `child_horizontal_minimum` so GTK4 emits no
//! `Allocation width too small` warnings.

/// Sentinel `max-width` GObject property value disabling the width ceiling.
pub const UNBOUNDED_MAX_WIDTH: i32 = -1;

/// Normalize a GObject `max-width` integer into an explicit cap (`None` for any
/// negative value such as [`UNBOUNDED_MAX_WIDTH`], `Some(cap)` for `cap >= 0`).
#[must_use]
pub const fn normalize_max_width(raw: i32) -> Option<i32> {
    if raw < 0 { None } else { Some(raw) }
}

/// Convert an optional width cap back to its GObject `i32` property form.
#[must_use]
pub const fn raw_max_width(max_width: Option<i32>) -> i32 {
    match max_width {
        Some(cap) if cap >= 0 => cap,
        _ => UNBOUNDED_MAX_WIDTH,
    }
}

/// Compute `ClipBin`'s reported horizontal natural width from its child's
/// natural width and optional `max_width` ceiling.
#[must_use]
pub const fn cap_horizontal_natural(child_natural: i32, max_width: Option<i32>) -> i32 {
    let natural = if child_natural < 0 { 0 } else { child_natural };
    match max_width {
        None => natural,
        Some(cap) => {
            let cap = if cap < 0 { 0 } else { cap };
            if natural < cap { natural } else { cap }
        }
    }
}

/// Compute the horizontal `for_size` passed to a `ClipBin` child when GTK
/// queries `measure(Vertical, for_size)`.
///
/// Negative `for_size` queries (`-1`, unconstrained) pass through unchanged.
/// Non-negative queries are capped at `max_width` (when set) and then raised to
/// at least `child_horizontal_minimum.max(0)` so GTK's `for_size >= child_min`
/// invariant holds even if `max_width < child_horizontal_minimum`.
#[must_use]
pub const fn child_vertical_for_size(
    for_size: i32,
    child_horizontal_minimum: i32,
    max_width: Option<i32>,
) -> i32 {
    if for_size < 0 {
        return for_size;
    }
    let min_w = if child_horizontal_minimum < 0 {
        0
    } else {
        child_horizontal_minimum
    };
    let capped = match max_width {
        None => for_size,
        Some(cap) => {
            let cap = if cap < 0 { 0 } else { cap };
            if for_size < cap { for_size } else { cap }
        }
    };
    if capped < min_w { min_w } else { capped }
}

/// Compute the width allocated to `ClipBin`'s child during `size_allocate`.
///
/// When `max_width` is `None`, delegates `allocated_width.max(0)` unchanged.
/// When `max_width` is `Some(cap)`, caps at `cap.max(0)` while flooring at
/// `child_horizontal_minimum.max(0)` so GTK4 never emits `Allocation width too
/// small` warnings; `clip_snapshot_width` crops visual overflow to the cap.
#[must_use]
pub const fn child_allocation_width(
    allocated_width: i32,
    child_horizontal_minimum: i32,
    max_width: Option<i32>,
) -> i32 {
    let width = if allocated_width < 0 {
        0
    } else {
        allocated_width
    };
    let min_w = if child_horizontal_minimum < 0 {
        0
    } else {
        child_horizontal_minimum
    };
    match max_width {
        None => width,
        Some(cap) => {
            let cap = if cap < 0 { 0 } else { cap };
            let target = if width < cap { width } else { cap };
            if target < min_w { min_w } else { target }
        }
    }
}

/// Compute the horizontal clip width used in `ClipBin::snapshot`.
#[must_use]
pub const fn clip_snapshot_width(allocated_width: i32, max_width: Option<i32>) -> i32 {
    let width = if allocated_width < 0 {
        0
    } else {
        allocated_width
    };
    match max_width {
        None => width,
        Some(cap) => {
            let cap = if cap < 0 { 0 } else { cap };
            if width < cap { width } else { cap }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentinel_normalization_distinguishes_negative_from_zero() {
        assert_eq!(normalize_max_width(UNBOUNDED_MAX_WIDTH), None);
        assert_eq!(normalize_max_width(-42), None);
        assert_eq!(normalize_max_width(i32::MIN), None);
        assert_eq!(normalize_max_width(0), Some(0));
        assert_eq!(normalize_max_width(160), Some(160));
        assert_eq!(raw_max_width(None), UNBOUNDED_MAX_WIDTH);
        assert_eq!(raw_max_width(Some(-5)), UNBOUNDED_MAX_WIDTH);
        assert_eq!(raw_max_width(Some(0)), 0);
        assert_eq!(raw_max_width(Some(160)), 160);
    }

    #[test]
    fn horizontal_natural_caps_only_above_non_negative_bound() {
        assert_eq!(cap_horizontal_natural(-10, None), 0);
        assert_eq!(cap_horizontal_natural(646, None), 646);
        assert_eq!(cap_horizontal_natural(646, Some(160)), 160);
        assert_eq!(cap_horizontal_natural(110, Some(160)), 110);
        assert_eq!(cap_horizontal_natural(160, Some(160)), 160);
        assert_eq!(cap_horizontal_natural(50, Some(-1)), 0);
        assert_eq!(cap_horizontal_natural(50, Some(0)), 0);
    }

    #[test]
    fn vertical_for_size_preserves_unconstrained_and_floors_at_child_min() {
        assert_eq!(child_vertical_for_size(-1, 110, Some(90)), -1);
        assert_eq!(child_vertical_for_size(-5, 110, None), -5);
        assert_eq!(child_vertical_for_size(240, 80, None), 240);
        assert_eq!(child_vertical_for_size(240, -10, None), 240);
        assert_eq!(child_vertical_for_size(240, 80, Some(160)), 160);
        assert_eq!(child_vertical_for_size(240, 120, Some(90)), 120);
        assert_eq!(child_vertical_for_size(240, 10, Some(-5)), 10);
        assert_eq!(child_vertical_for_size(120, 80, Some(160)), 120);
    }

    #[test]
    fn allocation_honours_child_minimum_while_snapshot_enforces_cap() {
        assert_eq!(child_allocation_width(-4, 50, None), 0);
        assert_eq!(child_allocation_width(200, 120, None), 200);
        assert_eq!(child_allocation_width(200, -10, Some(160)), 160);
        assert_eq!(child_allocation_width(200, 120, Some(90)), 120);
        assert_eq!(child_allocation_width(200, 80, Some(-3)), 80);
        assert_eq!(child_allocation_width(100, 80, Some(160)), 100);

        assert_eq!(clip_snapshot_width(-4, Some(160)), 0);
        assert_eq!(clip_snapshot_width(200, None), 200);
        assert_eq!(clip_snapshot_width(200, Some(160)), 160);
        assert_eq!(clip_snapshot_width(120, Some(160)), 120);
        assert_eq!(clip_snapshot_width(120, Some(-3)), 0);
    }
}
