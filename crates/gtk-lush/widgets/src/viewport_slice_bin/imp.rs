// SPDX-License-Identifier: MIT OR Apache-2.0

//! Private GObject implementation for [`super::ViewportSliceBin`].
//!
//! The public wrapper in `mod.rs` gives Rust callers a normal GTK widget type.
//! This implementation owns the GTK lifecycle details: one optional child,
//! the bin-owned adjustments handed to a `GtkScrollable` child, discovery of
//! the outer `GtkScrolledWindow`, full-height measurement, sliced allocation,
//! and the two-way adjustment synchronization with its re-entrancy guard.

use std::cell::{Cell, RefCell};
use std::sync::LazyLock;

use gtk4::prelude::*;
use gtk4::subclass::prelude::*;
use gtk4::{glib, graphene, gsk};

use crate::scroll_request::{
    ADJUSTMENT_EPSILON, ChildAnchorFacts, ChildScrollDecision, classify_child_scroll_in_frame,
    outer_scroll_request,
};
use crate::single_child::replace_child;
use crate::slice_geometry::{band_floor, viewport_slice, whole_pixel_band};

/// Active or explicit outer `GtkScrolledWindow` links for [`ViewportSliceBin`].
#[derive(Default)]
struct OuterLinks {
    /// Outer scroller set explicitly through the property, if any.
    explicit: Option<glib::WeakRef<gtk4::ScrolledWindow>>,
    /// Outer scroller currently in use (explicit or discovered).
    active: Option<glib::WeakRef<gtk4::ScrolledWindow>>,
    /// Signal handlers connected to the outer scroller and its vertical adjustment.
    binding: Option<OuterBinding>,
}

/// Phase of a child-originated scroll request traveling to the outer scroller.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum OuterForwardPhase {
    /// No child scroll request is waiting on the outer scroller.
    #[default]
    Idle,
    /// Requests summed into a batch awaiting the forwarding idle.
    Queued(PendingOuterMove),
    /// The forwarding idle moved the outer scroller; waiting for the next
    /// `size_allocate` to re-slice from that new value.
    AwaitingReslice,
}

/// Synchronous allocation/scroll-sync state and layout diagnostics for
/// [`ViewportSliceBin`].
#[derive(Clone, Copy, Default)]
struct SliceSyncState {
    /// True while this bin writes its own adjustment during allocation.
    allocating: bool,
    /// Monotonic epoch incremented on `unroot()`, child replacement, outer
    /// rebinding, and `dispose()` so stale idle callbacks exit without acting.
    sync_epoch: u64,
    /// The adjustment value this bin last wrote for the child. Anything else
    /// the adjustment holds is a request the child made, and only that is
    /// forwarded to the outer scroller.
    published_offset: f64,
    /// Unclamped top of the outer viewport relative to this bin's content at
    /// the last allocation; negative when the bin starts below the viewport.
    viewport_top: f64,
    /// The outer scroller's value `viewport_top` was measured against.
    measured_outer_value: f64,
    /// Outer scroll-forwarding lifecycle (idle batch or awaiting re-slice).
    outer_forward: OuterForwardPhase,
    /// True while an idle re-slice is scheduled (for an outer page change or a
    /// follow-up allocation queued from inside `size_allocate`), so several
    /// requests in one frame schedule one re-slice outside layout.
    idle_reslice_scheduled: bool,
    /// A divergence the last allocation could not classify, as the offset the
    /// bin had published then and the value the child chose. The next
    /// allocation hands the child its own value back instead of the offset,
    /// so a request is not erased before it can be told from a settle.
    deferred: Option<DeferredDivergence>,
    /// Vertical CSS inset (padding plus border) of the child's content box,
    /// learned from the first non-zero page size the child reports; `None`
    /// until a real page reveals it.
    content_inset: Option<f64>,
    /// True while the child's scroll anchor was last set by a value this bin
    /// wrote (a publish that changed the value, or a write-back) rather than
    /// by a request the child made. Such an anchor may lie far from the view
    /// (ledger A7), so a page change the bin makes can move the child's value
    /// arbitrarily; see `classify_child_scroll_in_frame`.
    child_anchor_published: bool,
    /// Allocations this bin has run with a child. A count that grows while
    /// nothing moves is a layout loop.
    allocation_count: u64,
    /// Times this bin has written its published offset back over a value the
    /// child settled on. A count that grows at rest means the child still
    /// disagrees with the geometry it is handed.
    correction_count: u64,
}

/// Private widget state for `GtkLushViewportSliceBin`.
pub struct ViewportSliceBin {
    /// The single child parented by this bin.
    pub child: RefCell<Option<gtk4::Widget>>,
    /// Vertical adjustment installed on a `GtkScrollable` child.
    vadjustment: gtk4::Adjustment,
    /// Horizontal adjustment installed on a `GtkScrollable` child; never scrolls.
    hadjustment: gtk4::Adjustment,
    /// Explicit and discovered outer scroller links plus signal registrations.
    outer_links: RefCell<OuterLinks>,
    /// Extra content allocated above and below the viewport.
    pub overscan: Cell<f64>,
    /// Allocation, outer-forwarding, inset, and diagnostic state.
    sync: Cell<SliceSyncState>,
}

#[glib::object_subclass]
impl ObjectSubclass for ViewportSliceBin {
    const NAME: &str = "GtkLushViewportSliceBin";
    type Type = super::ViewportSliceBin;
    type ParentType = gtk4::Widget;

    fn new() -> Self {
        Self {
            child: RefCell::new(None),
            vadjustment: gtk4::Adjustment::new(0.0, 0.0, 0.0, 1.0, 1.0, 0.0),
            hadjustment: gtk4::Adjustment::new(0.0, 0.0, 0.0, 0.0, 0.0, 0.0),
            outer_links: RefCell::new(OuterLinks::default()),
            overscan: Cell::new(0.0),
            sync: Cell::new(SliceSyncState::default()),
        }
    }

    fn class_init(klass: &mut Self::Class) {
        klass.set_css_name("lush-viewport-slice");
    }
}

impl ObjectImpl for ViewportSliceBin {
    fn properties() -> &'static [glib::ParamSpec] {
        static PROPERTIES: LazyLock<Vec<glib::ParamSpec>> = LazyLock::new(|| {
            vec![
                glib::ParamSpecObject::builder::<gtk4::Widget>("child")
                    .explicit_notify()
                    .build(),
                glib::ParamSpecDouble::builder("overscan")
                    .minimum(0.0)
                    .default_value(0.0)
                    .explicit_notify()
                    .build(),
                glib::ParamSpecObject::builder::<gtk4::ScrolledWindow>("outer-scrolled-window")
                    .explicit_notify()
                    .build(),
            ]
        });
        PROPERTIES.as_ref()
    }

    fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
        match pspec.name() {
            "child" => {
                let child = value
                    .get::<Option<gtk4::Widget>>()
                    .expect("child property must be a GtkWidget");
                self.set_child(child.as_ref());
            }
            "overscan" => {
                let overscan = value.get::<f64>().expect("overscan must be a double");
                if !overscan.is_finite() {
                    return;
                }
                let clamped = overscan.max(0.0);
                if (self.overscan.get() - clamped).abs() > f64::EPSILON {
                    self.overscan.set(clamped);
                    self.queue_reslice(None);
                    self.obj().notify("overscan");
                }
            }
            "outer-scrolled-window" => {
                let scroller = value
                    .get::<Option<gtk4::ScrolledWindow>>()
                    .expect("outer-scrolled-window must be a GtkScrolledWindow");
                let unchanged = {
                    let links = self.outer_links.borrow();
                    let current = links.explicit.as_ref().and_then(glib::WeakRef::upgrade);
                    match (&current, &scroller) {
                        (Some(cur), Some(next)) => cur == next,
                        (None, None) => links.explicit.is_none(),
                        _ => false,
                    }
                };
                if unchanged {
                    return;
                }
                self.outer_links.borrow_mut().explicit =
                    scroller.as_ref().map(ObjectExt::downgrade);
                self.rebind_outer();
                self.obj().notify("outer-scrolled-window");
            }
            name => panic!("unknown property {name}"),
        }
    }

    fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
        match pspec.name() {
            "child" => self.child.borrow().to_value(),
            "overscan" => self.overscan.get().to_value(),
            "outer-scrolled-window" => self.outer_scrolled_window().to_value(),
            name => panic!("unknown property {name}"),
        }
    }

    fn constructed(&self) {
        self.parent_constructed();
        let bin = self.obj().downgrade();
        self.vadjustment.connect_value_changed(move |adjustment| {
            if let Some(bin) = bin.upgrade() {
                bin.imp().child_adjustment_moved(adjustment.value());
            }
        });
    }

    fn dispose(&self) {
        self.discard_pending_sync();
        self.disconnect_outer();
        if let Some(child) = self.child.borrow_mut().take() {
            detach_scrollable_adjustments(&child);
            child.unparent();
        }
    }
}

impl WidgetImpl for ViewportSliceBin {
    fn root(&self) {
        self.parent_root();
        self.rebind_outer();
    }

    fn unroot(&self) {
        // Off the root nothing will re-slice this bin; stale pending moves,
        // deferred divergences, and cached anchor/offset geometry must not
        // survive into a later re-rooting.
        self.discard_pending_sync();
        self.disconnect_outer();
        self.outer_links.borrow_mut().active = None;
        // The theme may differ under the next root; relearn the inset there.
        self.update_sync(|sync| sync.content_inset = None);
        self.obj().queue_resize();
        self.parent_unroot();
    }

    fn request_mode(&self) -> gtk4::SizeRequestMode {
        self.child
            .borrow()
            .as_ref()
            .map_or(gtk4::SizeRequestMode::ConstantSize, WidgetExt::request_mode)
    }

    fn measure(&self, orientation: gtk4::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
        // Hold the borrow rather than cloning: measure runs several times per
        // layout pass and nothing below can re-enter `set_child`.
        let child = self.child.borrow();
        let Some(child) = child.as_ref().filter(|child| child.should_layout()) else {
            return (0, 0, -1, -1);
        };
        // The child is never allocated the bin's height, only the visible
        // band, so its width is measured for no height. Forwarding the bin's
        // height measured a height-for-width `GtkListView` (GTK >= 4.24, ledger
        // A104) for a height below its minimum, the unscrolled content (A2),
        // which GTK reports as `Trying to measure GtkListView … for height of
        // 0, but it needs at least N`.
        let child_for_size = match orientation {
            gtk4::Orientation::Horizontal => -1,
            _ => for_size,
        };
        let (minimum, natural, _, _) = child.measure(orientation, child_for_size);
        match orientation {
            // The full content height is what the outer scroller must see so
            // its range stays exact. `GtkViewport` allocates a non-scrollable
            // child its *minimum* in the scroll direction, so inside an outer
            // scroller the bin asks for the full content as minimum too (the
            // child itself still receives only the slice). Standalone, the
            // minimum is zero so a bare host window is not forced to the
            // content height; the child then gets whatever the host allots.
            gtk4::Orientation::Vertical => {
                let content = natural.max(minimum);
                let minimum = if self.outer_links.borrow().active.is_some() {
                    content
                } else {
                    0
                };
                (minimum, content, -1, -1)
            }
            // Width follows the host, never the widest row, mirroring the
            // `propagate-natural-width = false` contract this bin replaces.
            _ => (minimum, minimum, -1, -1),
        }
    }

    fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
        // This allocation re-derives the band from the outer scroller's
        // current value, which consumes a move the forwarding idle made. Even
        // a later move by someone else is consumed here: the band is derived
        // from whatever the outer holds now, and that move re-queued this
        // allocation itself. Cleared before the early returns, so a bin whose
        // child cannot be laid out does not report a request forever.
        self.update_sync(|sync| {
            if matches!(sync.outer_forward, OuterForwardPhase::AwaitingReslice) {
                sync.outer_forward = OuterForwardPhase::Idle;
            }
        });
        let Some(child) = self.child.borrow().as_ref().cloned() else {
            return;
        };
        if !child.should_layout() {
            return;
        }

        let content_height = f64::from(height.max(0));
        let (viewport_top, viewport_height) = self.visible_band().unwrap_or((0.0, content_height));
        let measured_outer = self
            .outer_scrolled_window()
            .map(|o| o.vadjustment().value());
        let (learned_inset, deferred) = self.update_sync(|sync| {
            sync.viewport_top = viewport_top;
            if let Some(outer_value) = measured_outer {
                sync.measured_outer_value = outer_value;
            }
            sync.allocation_count += 1;
            sync.allocating = true;
            (
                sync.content_inset.map(whole_pixels_up),
                sync.deferred.take(),
            )
        });
        let slice = viewport_slice(
            viewport_top,
            viewport_height,
            content_height,
            self.overscan.get(),
        );
        // Never hand the child a zero page (ledger A5): once the inset is
        // known the band is at least that inset plus one pixel tall. Until a
        // page has revealed it, a full viewport's band keeps the page real, so
        // the inset is learned exactly in one allocation.
        let min_band = band_floor(learned_inset, whole_pixels_up(viewport_height));
        let (slice_top, slice_height) = whole_pixel_band(slice, height, min_band);

        // A deferred divergence survives only while the bin publishes the same
        // offset it was measured against; once the outer scroller has moved,
        // the band re-derives from it like any other scroll.
        let held_value = deferred
            .filter(|held| (held.published - f64::from(slice_top)).abs() < ADJUSTMENT_EPSILON)
            .map(|held| held.child_value);
        let value_before = self.vadjustment.value();
        let page_before = self.vadjustment.page_size();
        let upper_before = self.vadjustment.upper();
        self.publish_slice_offset(
            f64::from(slice_top),
            content_height,
            f64::from(slice_height),
            held_value,
        );
        // What this publish did to the child: a changed value emitted
        // `value-changed`, which re-anchors the child on the value the bin
        // wrote (and drops any pending request, ledger A9); a changed page or
        // upper makes the child re-derive its value from that anchor (A7).
        // A `GtkScrollable` child may rewrite the geometry this bin just
        // configured -- a `GtkListView` substitutes its own content-box numbers
        // -- so the published page and upper are also the baseline for how far
        // the child's allocation moves them, which bounds how far the value may
        // have settled as a consequence (see `scroll_request`).
        let page_published = self.vadjustment.page_size();
        let upper_published = self.vadjustment.upper();
        let moved = |before: f64, after: f64| (after - before).abs() >= ADJUSTMENT_EPSILON;
        let emitted = moved(value_before, self.vadjustment.value());
        let bin_reconfigured =
            moved(page_before, page_published) || moved(upper_before, upper_published);
        if emitted {
            self.update_sync(|sync| sync.child_anchor_published = true);
        }
        let transform = gsk::Transform::new()
            .translate(&graphene::Point::new(0.0, pixel_coordinate(slice_top)));
        child.allocate(width, slice_height, -1, Some(transform.clone()));
        if emitted {
            // The publish's `value-changed` reached the child before it was
            // allocated at the new value, which leaves its anchor far from the
            // view (ledger A20). Now that it is allocated there, announce the
            // value once more so it re-anchors on the row at the view's edge;
            // otherwise a later page change moves the value by the offset's
            // share of the change, and a `scroll_to` of a row taller than a
            // small band keeps that stray alignment. `allocating` still holds,
            // so this bin's own handler ignores the emission.
            self.vadjustment.emit_by_name::<()>("value-changed", &[]);
        }
        let page_shift = (self.vadjustment.page_size() - page_published).abs();
        let reconfigure_shift = (self.vadjustment.upper() - upper_published)
            .abs()
            .max(page_shift);

        // A shortened page is the child's content box: learn the inset and lay
        // out again at once so geometry the child does not correct lands this
        // frame. The `page_shift` guard keeps a zero-height slice, where the
        // page collapses for a different reason, from unlearning it.
        let learned = (f64::from(slice_height) - self.vadjustment.page_size()).max(0.0);
        let current_inset = self.sync.get().content_inset.unwrap_or(0.0);
        let inset_changed = page_shift >= ADJUSTMENT_EPSILON
            && (learned - current_inset).abs() >= ADJUSTMENT_EPSILON;
        if inset_changed {
            self.update_sync(|sync| sync.content_inset = Some(learned));
            self.schedule_idle_reslice();
        }
        // The first non-zero page reveals the inset; the band floor now
        // follows it, so lay out once more, as for a learned inset.
        if self.vadjustment.page_size() >= ADJUSTMENT_EPSILON
            && self.sync.get().content_inset.is_none()
        {
            self.update_sync(|sync| sync.content_inset = Some(0.0));
            self.schedule_idle_reslice();
        }

        // Only a value that differs from the one just published is a request
        // to show a different band. A value that is neither is a settle: the
        // child renders against it while this bin placed it at the published
        // offset, so it is written back here, while `allocating` still holds
        // and the bin's own handler ignores the emission. A divergence within
        // the correction the child just made could be either, so it is left
        // in place and classified by one more allocation (see
        // `scroll_request`). The learning frame skips both: its requeued pass
        // republishes anyway.
        let settled = self.vadjustment.value();
        let sync_snapshot = self.sync.get();
        let published = sync_snapshot.published_offset;
        let facts = ChildAnchorFacts {
            emitted,
            anchor_published: sync_snapshot.child_anchor_published,
            bin_reconfigured,
        };
        let wrote_back = self.apply_child_scroll_decision(
            published,
            settled,
            viewport_top,
            reconfigure_shift,
            facts,
            ScrollDecisionHandling {
                allow_settle_or_defer: !inset_changed,
                queue_on_defer: held_value.is_none(),
            },
        );
        // The re-announcement and the write-back reach the child after its
        // allocation, and a `GtkListView` realizes and rebinds rows for the
        // anchor they set, which leaves it (and every ancestor GTK only walked
        // through) marked for allocation until the frame clock's next layout
        // pass. A snapshot taken before that pass -- `AdwBreakpointBin` takes
        // one inside its own allocation -- then draws the list without a
        // current allocation. Allocate it again here, so this bin returns with
        // its child allocated. Keep `allocating` true across this second pass
        // so any adjustment change it causes goes through
        // `classify_child_scroll_in_frame` with its measured `reconfigure_shift`
        // rather than bypassing deferral via `child_adjustment_moved`.
        if emitted || wrote_back {
            let value_before_2 = self.vadjustment.value();
            let page_before_2 = self.vadjustment.page_size();
            let upper_before_2 = self.vadjustment.upper();
            child.allocate(width, slice_height, -1, Some(transform));
            let settled_2 = self.vadjustment.value();
            let page_shift_2 = (self.vadjustment.page_size() - page_before_2).abs();
            let reconfigure_shift_2 = (self.vadjustment.upper() - upper_before_2)
                .abs()
                .max(page_shift_2);
            let learned_2 = (f64::from(slice_height) - self.vadjustment.page_size()).max(0.0);
            let current_inset_2 = self.sync.get().content_inset.unwrap_or(0.0);
            let inset_changed_2 = page_shift_2 >= ADJUSTMENT_EPSILON
                && (learned_2 - current_inset_2).abs() >= ADJUSTMENT_EPSILON;
            if inset_changed_2 {
                self.update_sync(|sync| sync.content_inset = Some(learned_2));
                self.schedule_idle_reslice();
            }
            if !inset_changed && !inset_changed_2 && moved(value_before_2, settled_2) {
                let facts_2 = ChildAnchorFacts {
                    emitted: false,
                    anchor_published: self.sync.get().child_anchor_published,
                    bin_reconfigured: false,
                };
                // `published` was chosen before Pass 1; `settled_2` reflects
                // corrections made across both Pass 1 and Pass 2 inside this
                // single `size_allocate` frame, so bound deferral by their sum.
                self.apply_child_scroll_decision(
                    published,
                    settled_2,
                    viewport_top,
                    reconfigure_shift + reconfigure_shift_2,
                    facts_2,
                    ScrollDecisionHandling {
                        allow_settle_or_defer: true,
                        queue_on_defer: true,
                    },
                );
            }
        }
        self.update_sync(|sync| sync.allocating = false);
    }
}

/// Signal registrations binding this bin to its active outer scroller.
struct OuterBinding {
    scroller: glib::WeakRef<gtk4::ScrolledWindow>,
    vadjustment_notify: glib::SignalHandlerId,
    adjustment: gtk4::Adjustment,
    adjustment_handlers: Vec<glib::SignalHandlerId>,
}

fn detach_scrollable_adjustments(child: &gtk4::Widget) {
    if let Some(scrollable) = child.dynamic_cast_ref::<gtk4::Scrollable>() {
        scrollable.set_vadjustment(None::<&gtk4::Adjustment>);
        scrollable.set_hadjustment(None::<&gtk4::Adjustment>);
    }
}

/// Outer scroll requests one bin accumulated before its idle applies them.
#[derive(Clone, Copy, Debug, PartialEq)]
struct PendingOuterMove {
    /// The outer value the batch's first request was measured against. The
    /// idle moves the outer to this anchor plus `delta`, so two bins that
    /// measured their requests against the same outer value do not add them
    /// up: the later idle's absolute move wins.
    anchor: f64,
    /// The requests' summed delta.
    delta: f64,
}

/// A child value the bin left in place because the allocation that produced
/// it also moved the child's geometry; see `ViewportSliceBin::deferred`.
#[derive(Clone, Copy)]
struct DeferredDivergence {
    /// The offset the bin had published in that allocation.
    published: f64,
    /// The value the child chose in it.
    child_value: f64,
}

/// The smallest whole number of pixels covering a non-negative `length` (a
/// learned CSS inset or the viewport height); negative lengths give zero.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a CSS inset or viewport height fits an i32; the saturating cast is the intent"
)]
fn whole_pixels_up(length: f64) -> i32 {
    length.ceil().max(0.0) as i32
}

/// Convert a whole-pixel offset to the `f32` graphene coordinate space.
#[expect(
    clippy::cast_precision_loss,
    reason = "widget offsets stay far below f32's exact-integer range"
)]
fn pixel_coordinate(value: i32) -> f32 {
    value as f32
}

/// Per-pass options controlling how [`ViewportSliceBin`] applies a
/// classified child scroll divergence.
#[derive(Clone, Copy)]
struct ScrollDecisionHandling {
    allow_settle_or_defer: bool,
    queue_on_defer: bool,
}

impl ViewportSliceBin {
    fn update_sync<R>(&self, f: impl FnOnce(&mut SliceSyncState) -> R) -> R {
        let mut state = self.sync.get();
        let result = f(&mut state);
        self.sync.set(state);
        result
    }

    pub(super) fn allocation_count(&self) -> u64 {
        self.sync.get().allocation_count
    }

    pub(super) fn correction_count(&self) -> u64 {
        self.sync.get().correction_count
    }

    fn apply_child_scroll_decision(
        &self,
        published: f64,
        settled: f64,
        viewport_top: f64,
        reconfigure_shift: f64,
        facts: ChildAnchorFacts,
        handling: ScrollDecisionHandling,
    ) -> bool {
        match classify_child_scroll_in_frame(
            published,
            settled,
            viewport_top,
            reconfigure_shift,
            facts,
        ) {
            ChildScrollDecision::Request(delta) => {
                self.follow_child_request(delta);
                false
            }
            ChildScrollDecision::Settle if handling.allow_settle_or_defer => {
                self.update_sync(|sync| {
                    sync.correction_count += 1;
                    sync.child_anchor_published = true;
                });
                self.vadjustment.set_value(published);
                true
            }
            ChildScrollDecision::Defer if handling.allow_settle_or_defer => {
                self.update_sync(|sync| {
                    sync.deferred = Some(DeferredDivergence {
                        published,
                        child_value: settled,
                    });
                });
                if handling.queue_on_defer {
                    self.schedule_idle_reslice();
                }
                false
            }
            ChildScrollDecision::Rest
            | ChildScrollDecision::Settle
            | ChildScrollDecision::Defer => false,
        }
    }

    fn discard_pending_sync(&self) {
        self.update_sync(|sync| {
            sync.sync_epoch = sync.sync_epoch.wrapping_add(1);
            sync.deferred = None;
            sync.outer_forward = OuterForwardPhase::Idle;
            sync.idle_reslice_scheduled = false;
            sync.child_anchor_published = false;
            sync.published_offset = 0.0;
            sync.viewport_top = 0.0;
            sync.measured_outer_value = 0.0;
        });
    }

    pub(super) fn set_child(&self, child: Option<&gtk4::Widget>) {
        replace_child(
            &self.child,
            self.obj().upcast_ref(),
            child,
            |old_child| {
                // Clear pending sync before unparenting or notifying `child` so
                // `notify::child` observers never read stale `outer_request_pending()`.
                self.discard_pending_sync();
                detach_scrollable_adjustments(old_child);
                // A new child has its own inset; relearn from its first page.
                self.update_sync(|sync| sync.content_inset = None);
            },
            |new_child| {
                // Also clear when attaching from an empty slot (no `on_detach`).
                self.discard_pending_sync();
                if let Some(scrollable) = new_child.dynamic_cast_ref::<gtk4::Scrollable>() {
                    scrollable.set_vadjustment(Some(&self.vadjustment));
                    scrollable.set_hadjustment(Some(&self.hadjustment));
                }
            },
        );
    }

    pub(super) fn outer_scrolled_window(&self) -> Option<gtk4::ScrolledWindow> {
        self.outer_links
            .borrow()
            .active
            .as_ref()
            .and_then(glib::WeakRef::upgrade)
    }

    /// Resolve the outer scroller (explicit first, then nearest ancestor) and
    /// follow its vertical adjustment.
    fn rebind_outer(&self) {
        self.disconnect_outer();
        self.discard_pending_sync();
        let explicit = self
            .outer_links
            .borrow()
            .explicit
            .as_ref()
            .and_then(glib::WeakRef::upgrade);
        let outer = explicit.or_else(|| {
            self.obj()
                .ancestor(gtk4::ScrolledWindow::static_type())
                .and_downcast::<gtk4::ScrolledWindow>()
        });
        self.outer_links.borrow_mut().active = outer.as_ref().map(ObjectExt::downgrade);
        let Some(outer) = outer else {
            return;
        };

        let adjustment = outer.vadjustment();
        let bin = self.obj().downgrade();
        let scroller = outer.downgrade();
        let on_vadjustment = outer.connect_vadjustment_notify({
            let bin = bin.clone();
            move |_| {
                if let Some(bin) = bin.upgrade() {
                    bin.imp().rebind_outer();
                }
            }
        });
        let on_value = adjustment.connect_value_changed({
            let bin = bin.clone();
            move |_| {
                // This can run inside layout (`GtkViewport` clamps its value
                // while it allocates), where only widgets below the viewport's
                // running allocation may be marked, so the chain stops at the
                // outer scroller. Outside layout the viewport queues its own
                // allocation, which puts it on the full path above the chain.
                if let Some(bin) = bin.upgrade() {
                    let scroller = scroller.upgrade();
                    bin.imp()
                        .queue_reslice(scroller.as_ref().map(Cast::upcast_ref));
                }
            }
        });
        let on_page = adjustment.connect_page_size_notify(move |_| {
            // `GtkViewport` thaws its adjustments' notifications only after it
            // has allocated its child, so this runs inside layout, after this
            // bin's allocation for the frame (ledger A19). Queued here, the
            // allocation would be pending while the frame is drawn, which GTK
            // reports as a snapshot without a current allocation; re-slice
            // from an idle instead, after the frame. The idle runs outside
            // layout, so the whole ancestor chain may be marked.
            if let Some(strong) = bin.upgrade() {
                strong.imp().schedule_idle_reslice();
            }
        });
        self.outer_links.borrow_mut().binding = Some(OuterBinding {
            scroller: outer.downgrade(),
            vadjustment_notify: on_vadjustment,
            adjustment,
            adjustment_handlers: vec![on_value, on_page],
        });
        self.obj().queue_resize();
    }

    /// Schedule one re-slice on an idle outside layout (`sync_epoch`-guarded).
    /// Calling `queue_allocate()` directly inside `size_allocate` is lost when
    /// GTK clears `alloc_needed` on return (ledger A13).
    fn schedule_idle_reslice(&self) {
        let maybe_epoch = self.update_sync(|sync| {
            if sync.idle_reslice_scheduled {
                None
            } else {
                sync.idle_reslice_scheduled = true;
                Some(sync.sync_epoch)
            }
        });
        let Some(epoch) = maybe_epoch else {
            return;
        };
        let bin = self.obj().downgrade();
        glib::idle_add_local_once(move || {
            if let Some(bin) = bin.upgrade()
                && bin.imp().sync.get().sync_epoch == epoch
            {
                bin.imp()
                    .update_sync(|sync| sync.idle_reslice_scheduled = false);
                bin.imp().queue_reslice(None);
            }
        });
    }

    /// Queue a re-slice: an allocation of this bin that its own size did not
    /// ask for, so GTK reaches it through `gtk_widget_ensure_allocate` from
    /// ancestors whose allocation is unchanged too.
    ///
    /// Such an allocation publishes a new band, which moves the child's scroll
    /// anchor, and a `GtkListView` realizes and rebinds rows for the new anchor
    /// right there. Those rows queue a resize that climbs every ancestor. An
    /// ancestor whose `size_allocate` is running clears it on return, but one
    /// GTK only walked through (`ensure_allocate`) keeps it until the frame
    /// clock's next layout pass. Anything that snapshots its subtree before that
    /// pass then finds an ancestor without a current allocation, and GTK warns
    /// "Trying to snapshot ... without a current allocation": `AdwBreakpointBin`
    /// snapshots its child inside its own allocation when its breakpoint
    /// changes, and a window resize can land that in the frame of a re-slice.
    ///
    /// Marking the ancestors for allocation as well puts each of them on the
    /// full path, so the resize the rows queue lands only on widgets that are
    /// being allocated. The chain is marked up to `stop` (exclusive), or to the
    /// root when `stop` is `None`, which is safe only outside layout: during
    /// layout an ancestor GTK has already walked past would itself be left
    /// marked. A `stop` that is not an ancestor marks this bin alone.
    fn queue_reslice(&self, stop: Option<&gtk4::Widget>) {
        let bin: gtk4::Widget = self.obj().clone().upcast();
        if stop.is_some_and(|stop| !bin.is_ancestor(stop)) {
            bin.queue_allocate();
            return;
        }
        let mut current = Some(bin);
        while let Some(widget) = current {
            if stop == Some(&widget) {
                break;
            }
            widget.queue_allocate();
            current = widget.parent();
        }
    }

    fn disconnect_outer(&self) {
        let binding = self.outer_links.borrow_mut().binding.take();
        if let Some(binding) = binding {
            if let Some(scroller) = binding.scroller.upgrade() {
                scroller.disconnect(binding.vadjustment_notify);
            }
            for handler in binding.adjustment_handlers {
                binding.adjustment.disconnect(handler);
            }
        }
    }

    /// The outer viewport band relative to this bin's content, when an outer
    /// scroller is mapped and the bin's position inside it can be computed.
    fn visible_band(&self) -> Option<(f64, f64)> {
        let outer = self.outer_scrolled_window()?;
        if !outer.is_mapped() {
            return None;
        }
        let origin = self.obj().compute_point(&outer, &graphene::Point::zero())?;
        let viewport_height = f64::from(outer.height().max(0));
        if viewport_height <= 0.0 {
            return None;
        }
        let viewport_top = -f64::from(origin.y());
        Some((viewport_top, viewport_height))
    }

    /// Write the slice offset the child should rest at and remember it as the
    /// baseline that tells this bin's own writes apart from the child's.
    ///
    /// With `held_value`, the adjustment keeps that value instead: a deferred
    /// divergence the child must still hold when it is allocated again, since
    /// a `GtkListBase` re-anchors on any value it is handed and would drop the
    /// request being deferred. The baseline is the offset all the same.
    fn publish_slice_offset(
        &self,
        offset: f64,
        content_height: f64,
        slice_height: f64,
        held_value: Option<f64>,
    ) {
        // Upper and page are expressed in the child's content box; the value
        // is not offset, because a row at child content `y` is drawn at
        // `offset + inset_top + (y - value)` and this bin's own frame (its
        // measured natural height) already contains the inset.
        let inset = self.sync.get().content_inset.unwrap_or(0.0);
        let page = (slice_height - inset).max(0.0);
        let upper = (content_height - inset).max(page);
        self.vadjustment.configure(
            held_value.unwrap_or(offset),
            0.0,
            upper,
            self.vadjustment.step_increment(),
            page,
            page,
        );
        // Read back rather than storing `offset`: `configure` clamps to
        // `[lower, upper - page_size]`, and a baseline that disagrees with the
        // adjustment by even a pixel is read as a child request forever after.
        // A held value is not the baseline, so clamp the offset the same way.
        let published = match held_value {
            Some(_) => offset.clamp(0.0, upper - page),
            None => self.vadjustment.value(),
        };
        self.update_sync(|sync| sync.published_offset = published);
    }

    /// The child moved its own adjustment outside an allocation (for example a
    /// deferred `scroll_to`): treat it like an in-allocation request.
    fn child_adjustment_moved(&self, value: f64) {
        let sync = self.sync.get();
        if sync.allocating {
            return;
        }
        // Outside an allocation there is no reconfigure in flight: the child
        // moved the value on its own, which is the deferred `scroll_to` case.
        // Its newer value supersedes any divergence still held for it.
        self.update_sync(|sync| sync.deferred = None);
        if let Some(delta) =
            outer_scroll_request(sync.published_offset, value, sync.viewport_top, 0.0)
        {
            self.follow_child_request(delta);
        }
    }

    /// Backs `ViewportSliceBin::outer_request_pending`: a batch awaiting its
    /// idle, an outer move awaiting this bin's re-slice, or a divergence
    /// deferred to the next allocation.
    pub(super) fn outer_request_pending(&self) -> bool {
        let sync = self.sync.get();
        !matches!(sync.outer_forward, OuterForwardPhase::Idle) || sync.deferred.is_some()
    }

    /// Translate a child-originated scroll request into an outer scroll so the
    /// requested band enters the real viewport; the next allocation re-derives
    /// the slice from the outer position.
    ///
    /// `delta` is measured against the unclamped viewport top, not the clamped
    /// slice offset: at the top of the content the slice starts at zero while
    /// the viewport may start above the bin (a section header, say), and that
    /// gap is part of the distance the outer scroller has to travel so that the
    /// re-slice republishes exactly the value the child chose (see
    /// `scroll_request` for why anything less wipes the child's pending
    /// requests).
    ///
    /// The request usually arrives from inside a layout pass (the child applies
    /// `scroll_to` in its own allocation). Moving the outer adjustment there
    /// does not reliably schedule a further layout, so the delta is accumulated
    /// and applied from an idle, where the outer scroller's own `value-changed`
    /// path re-slices this bin like any user scroll. `Adjustment::set_value`
    /// clamps to `[lower, upper - page_size]` and emits nothing for an
    /// unchanged value, so a request the outer scroller cannot honour ends
    /// there instead of re-queuing an allocation.
    ///
    /// The idle's move is **anchored**: the first request of a batch records
    /// the outer value its `viewport_top` was measured against, and the idle
    /// sets `anchor + pending` rather than adding `pending` to whatever the
    /// outer holds by then. Several bins sharing one outer scroller measure
    /// their requests in the same frame against the same outer value; adding
    /// each delta to the value the previous bin's idle already moved would
    /// land the outer at the sum, where no request is honoured. Anchored, the
    /// later idle's absolute move wins, the superseded bin re-slices from the
    /// new value like any scroll, and its dropped `scroll_to` (ledger A9) is
    /// not re-issued. Requests one bin accumulates before its idle runs keep
    /// adding up within the batch: replacing that with the latest request
    /// regressed keyboard traversal. A user scroll made between a request and
    /// its idle (less than one frame) is overridden rather than added to.
    fn follow_child_request(&self, delta: f64) {
        // The child moved itself: its anchor is now its own.
        self.update_sync(|sync| sync.child_anchor_published = false);
        if self.outer_links.borrow().active.is_none() {
            return;
        }
        let queued_epoch = self.update_sync(|sync| match sync.outer_forward {
            OuterForwardPhase::Queued(batch) => {
                sync.outer_forward = OuterForwardPhase::Queued(PendingOuterMove {
                    delta: batch.delta + delta,
                    ..batch
                });
                None
            }
            OuterForwardPhase::Idle | OuterForwardPhase::AwaitingReslice => {
                sync.outer_forward = OuterForwardPhase::Queued(PendingOuterMove {
                    anchor: sync.measured_outer_value,
                    delta,
                });
                Some(sync.sync_epoch)
            }
        });
        let Some(epoch) = queued_epoch else {
            return;
        };
        let bin = self.obj().downgrade();
        glib::idle_add_local_once(move || {
            let Some(bin) = bin.upgrade() else {
                return;
            };
            let imp = bin.imp();
            let batch = imp.update_sync(|sync| {
                if sync.sync_epoch != epoch {
                    return None;
                }
                let OuterForwardPhase::Queued(batch) = sync.outer_forward else {
                    return None;
                };
                sync.outer_forward = OuterForwardPhase::Idle;
                Some(batch)
            });
            let Some(batch) = batch else {
                return;
            };
            let Some(outer) = imp.outer_scrolled_window() else {
                return;
            };
            let adjustment = outer.vadjustment();
            let before = adjustment.value();
            adjustment.set_value(batch.anchor + batch.delta);
            // A move is consumed only by the re-slice it queues (through the
            // outer's `value-changed`); a clamped no-op queues none and leaves
            // nothing to wait for.
            if (adjustment.value() - before).abs() >= ADJUSTMENT_EPSILON {
                imp.update_sync(|sync| {
                    sync.outer_forward = OuterForwardPhase::AwaitingReslice;
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{OuterForwardPhase, PendingOuterMove, SliceSyncState};

    #[test]
    fn outer_forward_phase_and_inset_option_represent_distinct_states() {
        let mut sync = SliceSyncState::default();
        assert_eq!(sync.outer_forward, OuterForwardPhase::Idle);
        assert_eq!(sync.content_inset, None);

        sync.outer_forward = OuterForwardPhase::Queued(PendingOuterMove {
            anchor: 10.0,
            delta: 25.0,
        });
        assert!(matches!(
            sync.outer_forward,
            OuterForwardPhase::Queued(PendingOuterMove {
                anchor,
                delta
            }) if (anchor - 10.0).abs() < f64::EPSILON && (delta - 25.0).abs() < f64::EPSILON
        ));

        sync.outer_forward = OuterForwardPhase::AwaitingReslice;
        assert_eq!(sync.outer_forward, OuterForwardPhase::AwaitingReslice);

        sync.content_inset = Some(0.0);
        assert_eq!(sync.content_inset, Some(0.0));
    }
}
