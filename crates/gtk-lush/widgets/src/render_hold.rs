// SPDX-License-Identifier: MIT OR Apache-2.0

//! Rendered-pixel hold overlay for caller-owned reflow workflows.

use std::cell::Cell;

use gtk4::glib;
use gtk4::prelude::*;

/// Result of attempting to capture a render hold.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RenderHoldCapture {
    /// A new texture was captured and the live child was hidden.
    Captured,
    /// A previous hold is still hiding the live child, so it was preserved.
    AlreadyHolding,
    /// Capture was skipped because GTK did not have usable rendered geometry.
    NotReady(RenderHoldNotReady),
}

/// Reason a render-hold capture could not run.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RenderHoldNotReady {
    /// Either the overlay or child was not mapped or drawable.
    NotMapped,
    /// The child or overlay had no usable allocation.
    EmptyAllocation,
    /// The child had no renderer available through its native.
    MissingRenderer,
    /// The snapshot produced no render node.
    EmptySnapshot,
    /// The live child is not a direct child of the overlay.
    NotDirectChild,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum HoldPhase {
    #[default]
    Idle,
    Covered {
        original_opacity: f64,
    },
    Warmed {
        original_opacity: f64,
    },
}

/// Holds rendered child pixels in a non-interactive overlay picture.
///
/// `RenderHoldOverlay` owns the GTK mechanics for an intentional temporary
/// cover: capture child pixels, show them in a `GtkPicture`, hide the live
/// child, warm the live child under the cover, and clear the cover while
/// restoring opacity. Callers own when those phases happen.
///
/// The hold refers to its live child **weakly**: it never keeps a child alive
/// after its owner dropped it. A caller that retires a child (unparents and
/// drops it) gets it finalized; a child pinned by its hold kept running, for
/// example a retired `GtkSourceMap` that went on laying out the document.
pub struct RenderHoldOverlay {
    overlay: gtk4::Overlay,
    live_child: glib::WeakRef<gtk4::Widget>,
    cover: gtk4::Picture,
    phase: Cell<HoldPhase>,
}

impl RenderHoldOverlay {
    /// Create a render-hold owner and install its cover picture on `overlay`.
    #[must_use]
    pub fn new<W>(overlay: &gtk4::Overlay, live_child: &W) -> Self
    where
        W: IsA<gtk4::Widget>,
    {
        let cover = gtk4::Picture::new();
        cover.set_visible(false);
        cover.set_can_target(false);
        cover.set_content_fit(gtk4::ContentFit::Fill);
        cover.set_halign(gtk4::Align::Fill);
        cover.set_valign(gtk4::Align::Fill);
        cover.add_css_class("gtk-lush-render-hold-cover");
        overlay.add_overlay(&cover);
        overlay.set_measure_overlay(&cover, false);

        Self {
            overlay: overlay.clone(),
            live_child: live_child.upcast_ref::<gtk4::Widget>().downgrade(),
            cover,
            phase: Cell::new(HoldPhase::Idle),
        }
    }

    /// Return the overlay that owns the cover picture.
    #[must_use]
    pub const fn overlay(&self) -> &gtk4::Overlay {
        &self.overlay
    }

    /// Return the live child being covered, or `None` once its owner dropped it.
    #[must_use]
    pub fn live_child(&self) -> Option<gtk4::Widget> {
        self.live_child.upgrade()
    }

    /// Return the non-targetable cover picture for diagnostics.
    ///
    /// Application code should prefer narrow methods such as
    /// [`add_cover_css_class`](Self::add_cover_css_class) and
    /// [`cover_is_visible`](Self::cover_is_visible). The picture is exposed so
    /// test and automation harnesses can inspect geometry for the actual
    /// surface GTK will snapshot.
    #[must_use]
    pub const fn cover(&self) -> &gtk4::Picture {
        &self.cover
    }

    /// Add a CSS class to the cover picture.
    ///
    /// Prefer this narrow styling hook over mutating the diagnostic cover
    /// widget directly. The cover must stay non-targetable and owned by the
    /// render-hold state machine.
    pub fn add_cover_css_class(&self, css_class: &str) {
        self.cover.add_css_class(css_class);
    }

    /// Return whether the cover picture is currently visible.
    #[must_use]
    pub fn cover_is_visible(&self) -> bool {
        self.cover.is_visible()
    }

    /// Return whether the cover picture can receive input.
    #[must_use]
    pub fn cover_can_target(&self) -> bool {
        self.cover.can_target()
    }

    /// Replace the live child and clear any active hold.
    pub fn set_live_child<W>(&mut self, live_child: &W)
    where
        W: IsA<gtk4::Widget>,
    {
        self.clear();
        self.live_child = live_child.upcast_ref::<gtk4::Widget>().downgrade();
    }

    /// Capture the live child into the cover picture.
    ///
    /// When a hold is already hiding the live child, this returns
    /// `AlreadyHolding` to preserve the original pre-burst pixels.
    #[must_use]
    pub fn capture(&self) -> RenderHoldCapture {
        if self.is_active() {
            return RenderHoldCapture::AlreadyHolding;
        }
        // A dropped live child is not mapped either.
        let Some(live_child) = self.live_child.upgrade() else {
            return RenderHoldCapture::NotReady(RenderHoldNotReady::NotMapped);
        };
        if live_child.parent().as_ref() != Some(self.overlay.upcast_ref::<gtk4::Widget>()) {
            return RenderHoldCapture::NotReady(RenderHoldNotReady::NotDirectChild);
        }
        if !self.overlay.is_mapped()
            || !live_child.is_mapped()
            || !self.overlay.is_drawable()
            || !live_child.is_drawable()
        {
            return RenderHoldCapture::NotReady(RenderHoldNotReady::NotMapped);
        }
        if self.overlay.width() <= 0
            || self.overlay.height() <= 0
            || live_child.width() <= 0
            || live_child.height() <= 0
        {
            return RenderHoldCapture::NotReady(RenderHoldNotReady::EmptyAllocation);
        }
        let Some(child_bounds) = live_child.compute_bounds(&self.overlay) else {
            return RenderHoldCapture::NotReady(RenderHoldNotReady::EmptyAllocation);
        };
        if child_bounds.width() <= 0.0 || child_bounds.height() <= 0.0 {
            return RenderHoldCapture::NotReady(RenderHoldNotReady::EmptyAllocation);
        }
        let Some(renderer) = live_child.native().and_then(|native| native.renderer()) else {
            return RenderHoldCapture::NotReady(RenderHoldNotReady::MissingRenderer);
        };

        let (scale_f32, viewport) = scaled_capture_viewport(
            self.overlay.width(),
            self.overlay.height(),
            self.overlay.scale_factor(),
        );
        let snapshot = gtk4::Snapshot::new();
        snapshot.scale(scale_f32, scale_f32);
        self.overlay.snapshot_child(&live_child, &snapshot);
        let Some(node) = snapshot.to_node() else {
            return RenderHoldCapture::NotReady(RenderHoldNotReady::EmptySnapshot);
        };
        let texture = renderer.render_texture(&node, Some(&viewport));
        self.cover.set_paintable(Some(&texture));
        self.cover.set_visible(true);
        let original_opacity = live_child.opacity();
        live_child.set_opacity(0.0);
        self.phase.set(HoldPhase::Covered { original_opacity });
        RenderHoldCapture::Captured
    }

    /// Restore live-child opacity while keeping the cover visible.
    pub fn warm_live_child(&self) {
        if !self.cover.is_visible() {
            return;
        }
        let original_opacity = match self.phase.get() {
            HoldPhase::Covered { original_opacity } | HoldPhase::Warmed { original_opacity } => {
                original_opacity
            }
            HoldPhase::Idle => return,
        };
        if let Some(live_child) = self.live_child.upgrade() {
            live_child.set_opacity(original_opacity);
            live_child.queue_draw();
        }
        self.phase.set(HoldPhase::Warmed { original_opacity });
    }

    /// Reveal the live child by clearing the active cover.
    pub fn reveal(&self) {
        self.clear();
    }

    /// Clear the cover and restore live-child opacity.
    pub fn clear(&self) {
        let original = match self.phase.replace(HoldPhase::Idle) {
            HoldPhase::Covered { original_opacity } | HoldPhase::Warmed { original_opacity } => {
                Some(original_opacity)
            }
            HoldPhase::Idle => self.cover.is_visible().then_some(1.0),
        };
        if let Some(original_opacity) = original
            && let Some(live_child) = self.live_child.upgrade()
        {
            live_child.set_opacity(original_opacity);
        }
        self.cover.set_paintable(None::<&gtk4::gdk::Paintable>);
        self.cover.set_visible(false);
    }

    /// Return whether a hold is currently visible.
    #[must_use]
    pub fn is_active(&self) -> bool {
        !matches!(self.phase.get(), HoldPhase::Idle) && self.cover.is_visible()
    }

    /// Return whether the live child has been warmed under the cover.
    #[must_use]
    pub fn is_warmed(&self) -> bool {
        matches!(self.phase.get(), HoldPhase::Warmed { .. })
    }
}

/// Compute the snapshot scale factor and physical-pixel render viewport for
/// `width` × `height` logical pixels at `scale_factor`.
#[expect(
    clippy::cast_precision_loss,
    reason = "GTK widget allocations and scale factors fit f32 for render viewports"
)]
fn scaled_capture_viewport(
    width: i32,
    height: i32,
    scale_factor: i32,
) -> (f32, gtk4::graphene::Rect) {
    let scale = scale_factor.max(1);
    let viewport = gtk4::graphene::Rect::new(
        0.0,
        0.0,
        (width.max(0).saturating_mul(scale)) as f32,
        (height.max(0).saturating_mul(scale)) as f32,
    );
    (scale as f32, viewport)
}

impl Drop for RenderHoldOverlay {
    fn drop(&mut self) {
        self.clear();
        if self.cover.parent().as_ref() == Some(self.overlay.upcast_ref::<gtk4::Widget>()) {
            self.overlay.remove_overlay(&self.cover);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{HoldPhase, scaled_capture_viewport};

    #[test]
    fn hold_phase_tracks_idle_covered_and_warmed_transitions() {
        let idle = HoldPhase::Idle;
        assert!(matches!(idle, HoldPhase::Idle));

        let covered = HoldPhase::Covered {
            original_opacity: 0.75,
        };
        let HoldPhase::Covered { original_opacity } = covered else {
            panic!("expected Covered phase");
        };
        assert_eq!(original_opacity, 0.75);

        let warmed = HoldPhase::Warmed { original_opacity };
        assert!(matches!(
            warmed,
            HoldPhase::Warmed {
                original_opacity: opacity
            } if (opacity - 0.75).abs() < f64::EPSILON
        ));
    }

    #[test]
    fn scaled_capture_viewport_scales_by_device_scale_factor() {
        let (scale_1x, rect_1x) = scaled_capture_viewport(320, 160, 1);
        assert_eq!(scale_1x, 1.0);
        assert_eq!((rect_1x.width(), rect_1x.height()), (320.0, 160.0));

        let (scale_2x, rect_2x) = scaled_capture_viewport(320, 160, 2);
        assert_eq!(scale_2x, 2.0);
        assert_eq!((rect_2x.width(), rect_2x.height()), (640.0, 320.0));

        let (scale_clamped, rect_clamped) = scaled_capture_viewport(320, 160, 0);
        assert_eq!(scale_clamped, 1.0);
        assert_eq!(
            (rect_clamped.width(), rect_clamped.height()),
            (320.0, 160.0)
        );
    }
}
