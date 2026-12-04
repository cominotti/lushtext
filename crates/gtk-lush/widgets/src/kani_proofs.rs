// SPDX-License-Identifier: MIT OR Apache-2.0

//! Kani proof harnesses over the crate's two pure `ViewportSliceBin`
//! decisions, [`viewport_slice`] and [`classify_child_scroll`].
//!
//! Compiled only under `cfg(kani)` (`invowk cmd kani`); ordinary builds, tests, and
//! the stable-toolchain gates never see this module. The harnesses check the
//! functions that ship, not a copy of them.
//!
//! The geometric guarantees hold on the **whole-pixel domain** GTK actually
//! produces: integer values in the `i32` range, overscan in `0..=4096`, and a
//! reconfiguration shift that fits a `u16`. That domain is stated in the
//! rustdoc of each function and in the `gtk-lush-viewport-slice` spec. Two
//! `should_panic` harnesses keep the general-`f64` counterexamples that
//! motivated the restriction, so a future claim of a broader domain has to
//! confront them.

use crate::clip_geometry::{
    UNBOUNDED_MAX_WIDTH, cap_horizontal_natural, child_allocation_width, child_vertical_for_size,
    clip_snapshot_width, normalize_max_width, raw_max_width,
};
use crate::scroll_request::{
    ADJUSTMENT_EPSILON, ChildAnchorFacts, ChildScrollDecision, classify_child_scroll,
    classify_child_scroll_in_frame, outer_scroll_request,
};
use crate::slice_geometry::{ViewportSlice, band_floor, viewport_slice, whole_pixel_band};

/// The largest overscan the whole-pixel domain admits.
const MAX_OVERSCAN: i32 = 4096;

/// An arbitrary whole-pixel `i32` value, as an `f64`.
fn any_pixel() -> f64 {
    f64::from(kani::any::<i32>())
}

/// An arbitrary whole-pixel overscan in `0..=MAX_OVERSCAN`.
fn any_overscan() -> f64 {
    let overscan: i32 = kani::any();
    kani::assume((0..=MAX_OVERSCAN).contains(&overscan));
    f64::from(overscan)
}

/// No `f64` input — NaN, infinities, negatives, subnormals — makes either
/// decision panic. This is the only property claimed for arbitrary `f64`.
#[kani::proof]
fn no_input_panics() {
    let _ = viewport_slice(kani::any(), kani::any(), kani::any(), kani::any());
    let _ = classify_child_scroll(kani::any(), kani::any(), kani::any(), kani::any());
    let _ = outer_scroll_request(kani::any(), kani::any(), kani::any(), kani::any());
}

/// Rounding any slice to the allocated whole-pixel band never panics (the
/// `i32::clamp` in the bin's allocation) and keeps the band inside the widget.
#[kani::proof]
fn whole_pixel_band_stays_inside_the_widget() {
    let slice = ViewportSlice {
        top: kani::any(),
        height: kani::any(),
    };
    let height: i32 = kani::any();
    let min_band: i32 = kani::any();
    let (top, band) = whole_pixel_band(slice, height, min_band);
    assert!(top >= 0 && band >= 0);
    assert!(i64::from(top) + i64::from(band) <= i64::from(height.max(0)));
}

/// A whole-pixel slice that already fits the widget and is at least the
/// floor tall is allocated as it is, and the floor the bin passes is the
/// learned inset plus one, or a whole viewport before any inset is known.
/// Added by `measure-proof-strength-with-mutation`: containment alone held for
/// a band of `(0, 0)` and for any rounding of the slice, so those mutants of
/// `whole_pixel_band`, `whole_pixels`, and `band_floor` survived the geometry
/// tier.
#[kani::proof]
fn whole_pixel_band_keeps_a_whole_pixel_slice() {
    let (top, band, height, min_band): (i32, i32, i32, i32) =
        (kani::any(), kani::any(), kani::any(), kani::any());
    kani::assume(top >= 0 && band >= 0 && min_band >= 0 && min_band <= band);
    kani::assume(i64::from(top) + i64::from(band) <= i64::from(height));
    let slice = ViewportSlice {
        top: f64::from(top),
        height: f64::from(band),
    };
    assert_eq!(whole_pixel_band(slice, height, min_band), (top, band));
    let (viewport, inset): (i32, i32) = (kani::any(), kani::any());
    assert_eq!(band_floor(None, viewport), viewport);
    assert_eq!(band_floor(Some(inset), viewport), inset.saturating_add(1));
}

/// On whole pixels the slice lies inside the content.
#[kani::proof]
fn slice_lies_inside_content_on_whole_pixels() {
    let (top, height, content) = (any_pixel(), any_pixel(), any_pixel());
    let slice = viewport_slice(top, height, content, any_overscan());
    assert!(slice.top >= 0.0 && slice.height >= 0.0);
    assert!(slice.top + slice.height <= content.max(0.0));
}

/// On whole pixels the slice contains the visible intersection of the viewport
/// with the content.
#[kani::proof]
fn slice_covers_the_visible_intersection_on_whole_pixels() {
    let (top, height, content) = (any_pixel(), any_pixel(), any_pixel());
    let slice = viewport_slice(top, height, content, any_overscan());
    let visible_start = top.max(0.0);
    let visible_end = (top + height.max(0.0)).min(content.max(0.0));
    if visible_start < visible_end {
        assert!(slice.top <= visible_start);
        assert!(slice.top + slice.height >= visible_end);
    }
}

/// Counterexample kept on purpose: for general finite `f64` the containment
/// promise fails, because near `1e260` `top + height` rounds past the content.
/// This is why the rustdoc states the whole-pixel domain.
#[kani::proof]
#[kani::should_panic]
fn slice_containment_fails_for_general_f64() {
    let (top, height, content, overscan): (f64, f64, f64, f64) =
        (kani::any(), kani::any(), kani::any(), kani::any());
    kani::assume(top.is_finite() && height.is_finite());
    kani::assume(content.is_finite() && overscan.is_finite());
    let slice = viewport_slice(top, height, content, overscan);
    assert!(slice.top >= 0.0 && slice.height >= 0.0);
    assert!(slice.top + slice.height <= content.max(0.0));
}

/// A bin whose child still holds the published offset never asks to scroll,
/// for any `f64`: the v0.7.0 resting-comparison regression, as a theorem.
#[kani::proof]
fn resting_bin_never_requests() {
    let (published, viewport_top, shift): (f64, f64, f64) = (kani::any(), kani::any(), kani::any());
    assert!(outer_scroll_request(published, published, viewport_top, shift).is_none());
    assert!(matches!(
        classify_child_scroll(published, published, viewport_top, shift),
        ChildScrollDecision::Rest
    ));
}

/// Every forwarded request travels at least [`ADJUSTMENT_EPSILON`], for any
/// `f64`.
#[kani::proof]
fn requests_are_at_least_epsilon() {
    let (published, child, viewport_top, shift): (f64, f64, f64, f64) =
        (kani::any(), kani::any(), kani::any(), kani::any());
    if let Some(delta) = outer_scroll_request(published, child, viewport_top, shift) {
        assert!(delta.abs() >= ADJUSTMENT_EPSILON);
    }
}

/// The documented rules of the resting classification, on whole pixels with a
/// `u16` reconfiguration shift: non-finite inputs rest; no divergence from the
/// published offset rests; a divergence within a positive shift is deferred;
/// any other divergence requests the distance from the viewport top, or
/// settles when that distance is zero. The in-frame refinement turns a request
/// or a deferral into a settle exactly when the anchor facts say it cannot be
/// a request, and changes nothing else. Added by
/// `measure-proof-strength-with-mutation`: the geometry tier only bounded
/// requests, so the defer and settle arms and every in-frame mutant survived
/// it.
#[kani::proof]
fn requests_are_classified_by_the_documented_rules() {
    let (published, child, viewport_top) = (any_pixel(), any_pixel(), any_pixel());
    let shift = f64::from(kani::any::<u16>());
    let divergence = child - published;
    let decision = classify_child_scroll(published, child, viewport_top, shift);
    if divergence == 0.0 {
        assert!(matches!(decision, ChildScrollDecision::Rest));
    } else if shift > 0.0 && divergence.abs() <= shift {
        assert!(matches!(decision, ChildScrollDecision::Defer));
    } else if child == viewport_top {
        assert!(matches!(decision, ChildScrollDecision::Settle));
    } else {
        assert_eq!(decision, ChildScrollDecision::Request(child - viewport_top));
    }
    let not_finite = if kani::any() { f64::NAN } else { f64::INFINITY };
    let which: u8 = kani::any();
    let (p, c, v) = match which % 3 {
        0 => (not_finite, child, viewport_top),
        1 => (published, not_finite, viewport_top),
        _ => (published, child, not_finite),
    };
    assert!(matches!(
        classify_child_scroll(p, c, v, shift),
        ChildScrollDecision::Rest
    ));

    let facts = ChildAnchorFacts {
        emitted: kani::any(),
        anchor_published: kani::any(),
        bin_reconfigured: kani::any(),
    };
    let cannot_be_a_request = facts.emitted || (facts.anchor_published && facts.bin_reconfigured);
    let in_frame = classify_child_scroll_in_frame(published, child, viewport_top, shift, facts);
    match decision {
        ChildScrollDecision::Request(_) | ChildScrollDecision::Defer if cannot_be_a_request => {
            assert!(matches!(in_frame, ChildScrollDecision::Settle));
        }
        _ => assert_eq!(in_frame, decision),
    }
    kani::cover!(
        matches!(decision, ChildScrollDecision::Defer),
        "a divergence within the shift is deferred"
    );
    kani::cover!(
        matches!(decision, ChildScrollDecision::Settle),
        "a divergence onto the viewport top settles"
    );
}

/// On whole pixels a honoured request lands exactly: after the outer scroller
/// travels `delta`, the viewport top equals the child's value bit for bit, so
/// the re-slice republishes the value the child already holds and emits
/// nothing (ledger axiom A9).
#[kani::proof]
fn request_lands_exactly_on_whole_pixels() {
    let (published, child, viewport_top) = (any_pixel(), any_pixel(), any_pixel());
    let shift = f64::from(kani::any::<u16>());
    if let Some(delta) = outer_scroll_request(published, child, viewport_top, shift) {
        assert!(viewport_top + delta == child);
    }
}

/// Counterexample kept on purpose: for general `f64`, `viewport_top + delta`
/// can round away from the child's value, which is why exact landing is
/// stated on whole pixels only.
#[kani::proof]
#[kani::should_panic]
fn request_landing_fails_for_general_f64() {
    let (published, child, viewport_top, shift): (f64, f64, f64, f64) =
        (kani::any(), kani::any(), kani::any(), kani::any());
    if let Some(delta) = outer_scroll_request(published, child, viewport_top, shift) {
        assert!(viewport_top + delta == child);
    }
}

/// The `ViewportSliceBin` feedback loop as a Kani step model (K4).
///
/// Each allocation calls the real [`viewport_slice`], `whole_pixel_band`, and
/// [`classify_child_scroll`], exactly as `ViewportSliceBin::size_allocate`
/// does, and applies the bin's own bookkeeping (publish, learn the inset,
/// write back, defer, request) in the same order. The child is **not** a model
/// of `GtkListView`: it is `kani::any()` restricted only by `kani::assume`
/// clauses that cite the GTK axiom ledger
/// (`.agents/skills/gtk4-libadwaita-internals/references/gtk-axiom-ledger.md`).
///
/// Integer abstraction: every length is a whole pixel. That is sound because
/// GTK allocations are integers, `f64` add/sub is exact on them, and the
/// landing lemma is proved above on whole pixels
/// (`request_lands_exactly_on_whole_pixels`).
///
/// The child's value follows its scroll anchor (ledger A7), the row edge it
/// keeps at a fixed fraction of its page. A `value-changed` the child sees
/// before it is allocated at the new value (the bin's publish) leaves that
/// anchor stray, at any row of the content (A20), and a re-derivation against
/// another page then lands anywhere; one it sees after (the bin's
/// re-announcement, a write-back) or a request (A4) anchors it on a row edge
/// inside its view. An emitting publish drops any pending request (A9).
///
/// A7 and A20 are version-qualified (`adopt-gnome-51` D4): the stray anchor
/// is GTK < 4.24's behaviour (the GNOME 50 floor). On GTK >= 4.24 a host
/// `set_value` anchors the child at the published value with alignment 0, so a
/// page change keeps the value. That reaction is inside the modelled ones: the
/// anchor is a row of the content (`stray_anchor` in `[0, content]`) and the
/// re-derived value may stay where it is (`stray_value` ranges over
/// `[-MAX_CONTENT, 2·MAX_CONTENT]`). The `scroll_to` half (an anchor inside
/// the view, alignment 0 for a request moving the view up) measured the same on
/// both toolkits, so no assumption was widened and every property proved here
/// holds on both.
///
/// Envelope assumptions narrower than the ledger's statements, recorded as the
/// ledger requires:
///
/// - the child's content height is independent of the outer position and of
///   which rows are realized (A12 is only approximately true; a drifting
///   estimate is modelled separately as a reconfiguring child, whose own
///   settle stays within its correction, A8);
/// - a held (deferred) settle handed back with nothing moving re-anchors on the
///   published offset (A8's second half, modelled literally);
/// - an anchor inside the view (after a request or a post-allocation
///   announcement) keeps the child's value on a page change. GTK moves it by
///   up to the page change times an alignment in [0, 1] (A7; the padded
///   clipped-row widget test forwards −7 px of it after a reveal near the
///   header), so claims about the frames after such a page change are the
///   model's, not GTK's; only a stray anchor's unbounded re-derivation is
///   modelled.
mod slice_loop {
    use crate::scroll_request::{
        ChildAnchorFacts, ChildScrollDecision, classify_child_scroll,
        classify_child_scroll_in_frame,
    };
    use crate::slice_geometry::{band_floor, viewport_slice, whole_pixel_band};

    /// Height of the chrome (a section header) above every bin.
    pub const HEADER: i32 = 20;
    /// Largest content height a bin's child reports.
    const MAX_CONTENT: i32 = 400;
    /// Largest CSS inset a child's content box may have (A6).
    const MAX_INSET: i32 = 10;
    /// Largest geometry correction a reconfiguring child makes (A7).
    pub const MAX_CORRECTION: i32 = 10;

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub struct Bin {
        pub content: i32,
        /// The child's real content-box inset (A6); the bin must learn it.
        pub true_inset: i32,
        pub inset: i32,
        /// A non-zero page has shown the inset (`content_inset_known`).
        pub inset_known: bool,
        pub published: i32,
        /// The value the child holds in the bin-owned adjustment.
        pub child: i32,
        pub deferred: Option<(i32, i32)>,
        /// Ghost: the deferred divergence was a settle, not a request.
        pub deferred_settle: bool,
        pub pending: i32,
        /// The outer value the pending batch's first delta was measured
        /// against (design D2): the idle sets `request_anchor + pending`, so
        /// requests from several bins measured against one outer value do not
        /// add up.
        pub request_anchor: i32,
        pub idle_scheduled: bool,
        /// The forwarding idle moved the outer scroller and this bin has not
        /// re-sliced from the new value yet
        /// (`ViewportSliceBin::awaiting_reslice`).
        pub awaiting_reslice: bool,
        pub needs_allocation: bool,
        /// Page and upper the adjustment holds after the child's allocation.
        pub page: i32,
        pub upper: i32,
        /// Ghost of the child's scroll anchor (A7): the row edge it keeps at a
        /// fixed fraction of its page, the value it held when anchored, and
        /// the page it was anchored at; a stray anchor re-derives the value
        /// anywhere on another page, any other keeps it (see the module
        /// documentation for that narrowing).
        pub anchor_pos: i32,
        pub anchor_value: i32,
        pub anchor_page: i32,
        /// Ghost: the anchor's alignment is unconfined (A20: set by a
        /// `value-changed` the child saw before it was allocated at that
        /// value), so re-deriving it against another page may land anywhere.
        pub anchor_stray: bool,
        /// The bin's own record that the anchor was last set by a value it
        /// wrote (`ViewportSliceBin::child_anchor_published`).
        pub anchor_published: bool,
    }

    /// How the child reacts to one allocation, chosen by Kani. Every
    /// nondeterministic choice the child makes in an allocation is a field,
    /// so an allocation is a function of the model and its reaction (which
    /// the bin-independence harness L3 relies on).
    #[derive(Clone, Copy)]
    pub struct Reaction {
        /// A `scroll_to` / focus request the child applies inside this very
        /// allocation (A4), as the value it moves to. `None` at rest.
        pub request: Option<i32>,
        /// How far the child moves its reported content height in this
        /// allocation (A12: a list re-estimating unrealized rows).
        pub upper_correction: i32,
        /// How far the child's value settles as a consequence of its own
        /// geometry correction (bounded by A8).
        pub settle: i32,
        /// The row a publish's `value-changed` anchors the child on (A20:
        /// anywhere in the content).
        pub stray_anchor: i32,
        /// Where a stray anchor re-derives the value on a page change (A7:
        /// alignment unconfined).
        pub stray_value: i32,
        /// The row edge, inside the view, that a request or a post-allocation
        /// `value-changed` anchors the child on (A7, A20), as an offset from
        /// the view's top; two, for the two announcements an allocation can
        /// make (the re-announcement after an emitting publish, then a
        /// write-back).
        pub view_anchors: [i32; 2],
        /// Reaction of the child to the post-publish/post-write-back second
        /// `child.allocate` (`imp.rs:441-443`) when `emitted || wrote_back`:
        /// `(request, upper_correction, settle)`.
        pub second_request: Option<i32>,
        pub second_upper_correction: i32,
        pub second_settle: i32,
        pub second_view_anchor: i32,
    }

    impl Reaction {
        /// A reaction with the given request and estimate correction, every
        /// other choice left to Kani.
        pub fn with(request: Option<i32>, upper_correction: i32, settle: i32) -> Self {
            Self {
                request,
                upper_correction,
                settle,
                stray_anchor: kani::any(),
                stray_value: kani::any(),
                view_anchors: [kani::any(), kani::any()],
                second_request: None,
                second_upper_correction: 0,
                second_settle: 0,
                second_view_anchor: kani::any(),
            }
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub struct Loop<const N: usize> {
        pub outer: i32,
        pub viewport: i32,
        pub bins: [Bin; N],
        /// Run the bin as it ships (it re-announces a value it moved after the
        /// child's allocation and classifies with
        /// `classify_child_scroll_in_frame`) or as it was before
        /// `extend-closed-loop-geometry-verification` (neither), for the
        /// pinned counterexample.
        pub anchor_facts: bool,
        /// Run the bin as it ships (an outer move its idle made stays pending
        /// until the bin's next allocation re-slices) or as it was before
        /// `spawn-completion-priority`'s review fix (pending ended with the
        /// idle), for the pinned counterexample.
        pub reslice_ack: bool,
        /// Whether the post-publish/post-write-back second `child.allocate`
        /// runs inside `allocating == true` with `classify_child_scroll_in_frame`
        /// (true) or releases `allocating == false` beforehand and routes
        /// adjustments through `child_adjustment_moved` with
        /// `reconfigure_shift = 0.0` (false, pre-fix `imp.rs:430-443`).
        pub second_alloc_guarded: bool,
        /// Content above the first bin's header and below the last bin (the
        /// bin-independence harnesses place one bin at any origin in any
        /// outer range; zero everywhere else).
        pub above: i32,
        pub below: i32,
        /// Ghost: how many times the outer value was written (L2).
        pub outer_writes: u32,
    }

    fn clamp(value: i32, low: i32, high: i32) -> i32 {
        value.max(low).min(high.max(low))
    }

    /// A20: a `value-changed` the child sees once it is allocated at `value`
    /// anchors it on the row edge inside its view, alignment within [0, 1].
    fn reanchor_in_view(bin: &mut Bin, value: i32, page: i32, offset: i32) {
        kani::assume((0..=page).contains(&offset));
        let row = value + offset;
        bin.anchor_pos = row;
        bin.anchor_value = value;
        bin.anchor_page = page;
        bin.anchor_stray = false;
    }

    impl Bin {
        /// A fresh bin with any content and true inset the model admits.
        pub fn any() -> Self {
            let content: i32 = kani::any();
            let true_inset: i32 = kani::any();
            kani::assume((0..=MAX_CONTENT).contains(&content));
            kani::assume((0..=MAX_INSET).contains(&true_inset));
            // A6: the child's content box lies inside what it measures, so
            // its reported height is at least its inset.
            kani::assume(content >= true_inset);
            Bin {
                content,
                true_inset,
                inset: 0,
                inset_known: false,
                published: 0,
                child: 0,
                deferred: None,
                deferred_settle: false,
                pending: 0,
                request_anchor: 0,
                idle_scheduled: false,
                awaiting_reslice: false,
                needs_allocation: true,
                page: 0,
                upper: 0,
                // A fresh list is anchored on its first row at alignment 0.
                anchor_pos: 0,
                anchor_value: 0,
                anchor_page: 0,
                anchor_stray: false,
                anchor_published: false,
            }
        }
    }

    impl<const N: usize> Loop<N> {
        pub fn any() -> Self {
            let viewport: i32 = kani::any();
            kani::assume((40..=200).contains(&viewport));
            let bins = [(); N].map(|()| Bin::any());
            let mut model = Self {
                outer: 0,
                viewport,
                bins,
                anchor_facts: true,
                reslice_ack: true,
                second_alloc_guarded: true,
                above: 0,
                below: 0,
                outer_writes: 0,
            };
            let outer: i32 = kani::any();
            kani::assume((0..=model.outer_max()).contains(&outer));
            model.outer = outer;
            model
        }

        pub fn origin(&self, index: usize) -> i32 {
            let mut origin = self.above + HEADER;
            for bin in &self.bins[..index] {
                origin += bin.content + HEADER;
            }
            origin
        }

        pub fn outer_max(&self) -> i32 {
            let mut upper = self.above + self.below;
            for bin in &self.bins {
                upper += HEADER + bin.content;
            }
            (upper - self.viewport).max(0)
        }

        /// The band `(top, height)` bin `index` is allocated at the current
        /// outer value, as the widget computes it.
        pub fn band(&self, index: usize) -> (i32, i32) {
            let bin = &self.bins[index];
            let slice = viewport_slice(
                f64::from(self.outer - self.origin(index)),
                f64::from(self.viewport),
                f64::from(bin.content),
                0.0,
            );
            let min_band = band_floor(bin.inset_known.then_some(bin.inset), self.viewport);
            whole_pixel_band(slice, bin.content, min_band)
        }

        /// One `size_allocate` of bin `index`, mirroring the widget.
        pub fn allocate(&mut self, index: usize, reaction: Reaction) -> ChildScrollDecision {
            let outer = self.outer;
            let anchor_facts = self.anchor_facts;
            let viewport_top = outer - self.origin(index);
            let (top, height) = self.band(index);
            let bin = &mut self.bins[index];
            bin.needs_allocation = false;
            // This allocation re-slices from the current outer value.
            bin.awaiting_reslice = false;
            let held = bin
                .deferred
                .take()
                .filter(|(published, _)| *published == top)
                .map(|(_, value)| value);
            let held_settle = held.is_some() && bin.deferred_settle;
            bin.deferred_settle = false;
            // publish_slice_offset: content-box page/upper, clamped (A11).
            let page = (height - bin.inset).max(0);
            let upper = (bin.content - bin.inset).max(page);
            let configured = clamp(held.unwrap_or(top), 0, upper - page);
            bin.published = if held.is_some() {
                clamp(top, 0, upper - page)
            } else {
                configured
            };
            // What the publish did to the child. A changed value emits
            // `value-changed`: the child re-anchors on the value the bin wrote,
            // at a row anywhere in its content (A7: after a host moves the
            // value the anchor's alignment is not confined to [0, 1]), and any
            // pending `scroll_to` is dropped (A9), so no request follows in
            // this allocation. A changed page or upper makes the child
            // re-derive its value from that anchor (A7).
            let emitted = configured != bin.child;
            let bin_reconfigured = page != bin.page || upper != bin.upper;
            if emitted {
                // A20 (GTK < 4.24): announced before the child is allocated at
                // the new value, the anchor is stray. On GTK >= 4.24 it is the
                // published value itself, one of the anchors assumed here.
                let anchor = reaction.stray_anchor;
                kani::assume((0..=bin.content).contains(&anchor));
                bin.anchor_pos = anchor;
                bin.anchor_value = configured;
                bin.anchor_page = page;
                bin.anchor_stray = true;
                bin.anchor_published = true;
                kani::assume(reaction.request.is_none());
            }
            // The child's allocation: it works in its content box (A6) and
            // rewrites page and upper there, may correct its content estimate
            // (A12), re-derives its value from its anchor against the corrected
            // geometry (A7), and applies any pending request inside this
            // allocation (A4).
            let child_page = (height - bin.true_inset).max(0);
            let child_upper =
                (bin.content - bin.true_inset + reaction.upper_correction).max(child_page);
            let page_shift = (child_page - page).abs();
            let reconfigure_shift = (child_upper - upper).abs().max(page_shift);
            // A8, for the child's own estimate correction only: moving its
            // rows moves its value by no more than the correction.
            kani::assume(reaction.settle.abs() <= reconfigure_shift);
            // A7: a stray anchor (A20) re-derives the value anywhere once the
            // page differs from the one it was set at. An anchor the child set
            // itself, or one set after its allocation, keeps its alignment in
            // [0, 1], so a page change moves the value by at most that change;
            // the model narrows that to no move at all (recorded in the module
            // documentation and the programme record).
            let derived = if bin.anchor_stray && child_page != bin.anchor_page {
                let anywhere = reaction.stray_value;
                kani::assume((-MAX_CONTENT..=2 * MAX_CONTENT).contains(&anywhere));
                anywhere
            } else {
                bin.anchor_value
            };
            let child_value = match reaction.request {
                Some(target) => {
                    // A4: applied inside this allocation; A7 (after
                    // `scroll_to` the anchor is the target row's edge inside
                    // the view, alignment within [0, 1]).
                    let target = clamp(target, 0, child_upper - child_page);
                    kani::assume((0..=child_page).contains(&reaction.view_anchors[0]));
                    // A7: a row above the view is anchored by its top edge at
                    // the view's top (alignment 0, `gtk_list_base_compute_scroll_align`),
                    // so only a request moving the view down can leave a
                    // fractional alignment.
                    if target < bin.child {
                        kani::assume(reaction.view_anchors[0] == 0);
                    }
                    let row = target + reaction.view_anchors[0];
                    bin.anchor_pos = row;
                    bin.anchor_value = target;
                    bin.anchor_page = child_page;
                    bin.anchor_stray = false;
                    target
                }
                // A8: a settle does not survive into a stable-geometry frame —
                // handed its settled value back with nothing moving, the child
                // re-anchors on the offset its rows are drawn at.
                None if held_settle && reconfigure_shift == 0 => {
                    let value = clamp(bin.published, 0, child_upper - child_page);
                    bin.anchor_value = value;
                    bin.anchor_page = child_page;
                    value
                }
                None => {
                    // The anchor's line now passes through the value just
                    // derived at this page, so an allocation at the same page
                    // derives it again (GTK re-derives deterministically). An
                    // estimate correction (A8) moves the content under the
                    // anchor; the model keeps the anchor at the value the child
                    // ends on, at the same offset from it, rather than carrying
                    // an out-of-range settle into later frames.
                    let value = clamp(derived + reaction.settle, 0, child_upper - child_page);
                    let offset = bin.anchor_pos - bin.anchor_value;
                    bin.anchor_value = value;
                    bin.anchor_pos = value + offset;
                    bin.anchor_page = child_page;
                    value
                }
            };
            bin.page = child_page;
            bin.upper = child_upper;
            if emitted && anchor_facts {
                // The bin announces the value again now that the child is
                // allocated at it (`ViewportSliceBin::size_allocate`): A20
                // re-anchors on the row at the view's edge, alignment within
                // [0, 1]. The pre-fix bin did not.
                reanchor_in_view(bin, child_value, child_page, reaction.view_anchors[0]);
            }
            let learned = (height - child_page).max(0);
            let inset_changed = page_shift >= 1 && learned != bin.inset;
            if inset_changed {
                bin.inset = learned;
                bin.needs_allocation = true;
            }
            if child_page >= 1 && !bin.inset_known {
                bin.inset_known = true;
                bin.needs_allocation = true;
            }
            let facts = ChildAnchorFacts {
                emitted,
                anchor_published: bin.anchor_published,
                bin_reconfigured,
            };
            let decision = if anchor_facts {
                classify_child_scroll_in_frame(
                    f64::from(bin.published),
                    f64::from(child_value),
                    f64::from(viewport_top),
                    f64::from(reconfigure_shift),
                    facts,
                )
            } else {
                classify_child_scroll(
                    f64::from(bin.published),
                    f64::from(child_value),
                    f64::from(viewport_top),
                    f64::from(reconfigure_shift),
                )
            };
            bin.child = child_value;
            let mut wrote_back = false;
            match decision {
                ChildScrollDecision::Request(delta) => {
                    // The child moved itself: its anchor is its own.
                    bin.anchor_published = false;
                    // Exact on whole pixels (the landing lemma).
                    #[expect(
                        clippy::cast_possible_truncation,
                        reason = "a whole-pixel difference of i32 values"
                    )]
                    let delta = delta as i32;
                    // A new batch records the outer value this delta was
                    // measured against; a batch already pending keeps its
                    // anchor and accumulates (within-bin semantics unchanged).
                    if !bin.idle_scheduled {
                        bin.request_anchor = outer;
                    }
                    bin.pending += delta;
                    bin.idle_scheduled = true;
                }
                ChildScrollDecision::Settle if !inset_changed => {
                    // The write-back emits `value-changed` after the child's
                    // allocation (`GtkAdjustment::set_value` clamps to
                    // `[0, upper - page]`): it re-anchors on the written
                    // value, at the row at the view's edge (A20), and the bin
                    // records a published anchor.
                    let written = clamp(bin.published, 0, child_upper - child_page);
                    bin.child = written;
                    reanchor_in_view(bin, written, child_page, reaction.view_anchors[1]);
                    bin.anchor_published = true;
                    wrote_back = true;
                }
                ChildScrollDecision::Defer if !inset_changed => {
                    bin.deferred = Some((bin.published, child_value));
                    // A re-deferred value keeps what it was when first held.
                    bin.deferred_settle = if held.is_some() {
                        held_settle
                    } else {
                        reaction.request.is_none()
                    };
                    if held.is_none() {
                        bin.needs_allocation = true;
                    }
                }
                ChildScrollDecision::Rest
                | ChildScrollDecision::Settle
                | ChildScrollDecision::Defer => {}
            }
            if emitted || wrote_back {
                // Second `child.allocate` (`imp.rs:441-443`): child runs again
                // with `child_page` and may reconfigure `upper` (A12) and
                // settle (A8) or issue a `scroll_to` (A4).
                let upper_before_2 = bin.upper;
                let value_before_2 = bin.child;
                let child_upper_2 =
                    (upper_before_2 + reaction.second_upper_correction).max(child_page);
                let reconfigure_shift_2 = (child_upper_2 - upper_before_2).abs();
                kani::assume(reaction.second_settle.abs() <= reconfigure_shift_2);
                let child_value_2 = match reaction.second_request {
                    Some(target) => {
                        let target = clamp(target, 0, child_upper_2 - child_page);
                        reanchor_in_view(bin, target, child_page, reaction.second_view_anchor);
                        target
                    }
                    None => {
                        let value = clamp(
                            bin.anchor_value + reaction.second_settle,
                            0,
                            child_upper_2 - child_page,
                        );
                        let offset = bin.anchor_pos - bin.anchor_value;
                        bin.anchor_value = value;
                        bin.anchor_pos = value + offset;
                        bin.anchor_page = child_page;
                        value
                    }
                };
                bin.upper = child_upper_2;
                let value_changed_2 = child_value_2 != value_before_2;
                bin.child = child_value_2;
                if value_changed_2 {
                    if self.second_alloc_guarded {
                        let facts_2 = ChildAnchorFacts {
                            emitted: false,
                            anchor_published: bin.anchor_published,
                            bin_reconfigured: false,
                        };
                        match classify_child_scroll_in_frame(
                            f64::from(bin.published),
                            f64::from(child_value_2),
                            f64::from(viewport_top),
                            f64::from(reconfigure_shift + reconfigure_shift_2),
                            facts_2,
                        ) {
                            ChildScrollDecision::Request(delta) if !inset_changed => {
                                bin.anchor_published = false;
                                #[expect(
                                    clippy::cast_possible_truncation,
                                    reason = "a whole-pixel difference of i32 values"
                                )]
                                let delta = delta as i32;
                                if !bin.idle_scheduled {
                                    bin.request_anchor = outer;
                                }
                                bin.pending += delta;
                                bin.idle_scheduled = true;
                            }
                            ChildScrollDecision::Settle if !inset_changed => {
                                let written = clamp(bin.published, 0, child_upper_2 - child_page);
                                bin.child = written;
                                reanchor_in_view(
                                    bin,
                                    written,
                                    child_page,
                                    reaction.second_view_anchor,
                                );
                                bin.anchor_published = true;
                            }
                            ChildScrollDecision::Defer if !inset_changed => {
                                bin.deferred = Some((bin.published, child_value_2));
                                bin.deferred_settle = reaction.second_request.is_none();
                                bin.needs_allocation = true;
                            }
                            _ => {}
                        }
                    } else {
                        // Pre-fix `imp.rs:430-443`: `allocating` is already
                        // false, so `value-changed` runs `child_adjustment_moved`
                        // with `reconfigure_shift = 0.0`.
                        bin.deferred = None;
                        if let Some(delta) = crate::scroll_request::outer_scroll_request(
                            f64::from(bin.published),
                            f64::from(child_value_2),
                            f64::from(viewport_top),
                            0.0,
                        ) {
                            bin.anchor_published = false;
                            #[expect(
                                clippy::cast_possible_truncation,
                                reason = "a whole-pixel difference of i32 values"
                            )]
                            let delta = delta as i32;
                            if !bin.idle_scheduled {
                                bin.request_anchor = outer;
                            }
                            bin.pending += delta;
                            bin.idle_scheduled = true;
                        }
                    }
                }
            }
            decision
        }

        /// The idle that applies accumulated requests to the outer scroller
        /// (A13: never from inside layout), as an absolute move to the batch's
        /// anchor plus its accumulated delta. `set_value` clamps and emits only
        /// on a change (A11); a change re-allocates every bin.
        pub fn run_idles(&mut self) {
            for index in 0..N {
                if !self.bins[index].idle_scheduled {
                    continue;
                }
                self.bins[index].idle_scheduled = false;
                let delta = core::mem::take(&mut self.bins[index].pending);
                let target = self.bins[index].request_anchor + delta;
                let moved = clamp(target, 0, self.outer_max());
                if moved != self.outer {
                    self.outer = moved;
                    self.outer_writes += 1;
                    self.bins[index].awaiting_reslice = self.reslice_ack;
                    for bin in &mut self.bins {
                        bin.needs_allocation = true;
                    }
                }
            }
        }

        /// One frame: allocate every bin that queued an allocation, then idle.
        pub fn frame(&mut self, mut reaction: impl FnMut(usize) -> Reaction) {
            for index in 0..N {
                if self.bins[index].needs_allocation {
                    let reaction = reaction(index);
                    self.allocate(index, reaction);
                }
            }
            self.run_idles();
        }

        pub fn at_rest(&self) -> bool {
            self.bins.iter().all(|bin| {
                !bin.needs_allocation
                    && !bin.idle_scheduled
                    && !bin.awaiting_reslice
                    && bin.deferred.is_none()
            })
        }

        /// `ViewportSliceBin::outer_request_pending` of bin `index`.
        pub fn outer_request_pending(&self, index: usize) -> bool {
            let bin = &self.bins[index];
            bin.idle_scheduled || bin.awaiting_reslice || bin.deferred.is_some()
        }
    }

    /// A child with no input and stable geometry: it only rewrites page and
    /// upper in its content box (A6), never settles (A8: no settle in a
    /// stable-geometry frame), and requests nothing (A4).
    pub fn resting_child(_: usize) -> Reaction {
        Reaction::with(None, 0, 0)
    }

    /// A child with no input whose geometry may be corrected in any
    /// allocation (A7, A12), settling within that correction (A8), including
    /// in the second `child.allocate` pass (`imp.rs:441-443`).
    pub fn reconfiguring_child(_: usize) -> Reaction {
        let upper_correction: i32 = kani::any();
        let settle: i32 = kani::any();
        kani::assume((-MAX_CORRECTION..=MAX_CORRECTION).contains(&upper_correction));
        kani::assume((-MAX_CORRECTION..=MAX_CORRECTION).contains(&settle));
        let second_upper_correction: i32 = kani::any();
        let second_settle: i32 = kani::any();
        kani::assume((-MAX_CORRECTION..=MAX_CORRECTION).contains(&second_upper_correction));
        kani::assume((-MAX_CORRECTION..=MAX_CORRECTION).contains(&second_settle));
        Reaction {
            second_upper_correction,
            second_settle,
            ..Reaction::with(None, upper_correction, settle)
        }
    }
}

/// Where bin `index` of `model` is allocated its band, as the widget computes it.
fn band_top<const N: usize>(model: &slice_loop::Loop<N>, index: usize) -> i32 {
    model.band(index).0
}

/// Fixed point at rest, no oscillation, and render fidelity for `N` bins: with
/// no input and a stable child, the loop reaches rest within two frames, the
/// outer scroller never moves, a further re-allocation changes nothing, and
/// every child holds exactly its band's offset, so a row at content `y` is
/// drawn at `y` in the bin's frame.
fn assert_loop_rests<const N: usize>() {
    let mut model = slice_loop::Loop::<N>::any();
    let outer = model.outer;
    model.frame(slice_loop::resting_child);
    model.frame(slice_loop::resting_child);
    assert!(model.at_rest(), "the loop must rest within two frames");
    assert!(
        model.outer == outer,
        "a resting loop must not move the outer scroller"
    );
    for index in 0..N {
        assert!(
            model.bins[index].child == band_top(&model, index),
            "render fidelity: the child must hold its band offset at rest"
        );
    }
    // A fixed point: re-allocating everything again changes nothing.
    let rested = model;
    for bin in &mut model.bins {
        bin.needs_allocation = true;
    }
    model.frame(slice_loop::resting_child);
    assert!(model == rested, "a rested loop must be a fixed point");
}

#[kani::proof]
#[kani::unwind(4)]
fn slice_loop_rests_with_one_bin() {
    assert_loop_rests::<1>();
}

#[kani::proof]
#[kani::unwind(4)]
fn slice_loop_rests_with_two_bins() {
    assert_loop_rests::<2>();
}

#[kani::proof]
#[kani::unwind(4)]
fn slice_loop_rests_with_three_bins() {
    assert_loop_rests::<3>();
}

/// Whether bin `index`'s band landed on `target`, or stopped at the end
/// of the bin's content (A11 on the child's own range: the rows asked for are
/// then all on screen), or the outer scroller is clamped at an end (A11) — and
/// the child holds that band offset, so no `value-changed` erases it (A9).
fn request_is_honoured<const N: usize>(
    model: &slice_loop::Loop<N>,
    index: usize,
    target: i32,
) -> bool {
    let bin = model.bins[index];
    let top = band_top(model, index);
    let clamped = model.outer == 0 || model.outer == model.outer_max();
    let at_content_end = top == bin.upper - bin.page;
    (top == target || at_content_end || clamped) && bin.child == top
}

/// Request fidelity and bounded liveness: after rest, a child request beyond
/// epsilon is honoured — its bin's band lands exactly on the requested value
/// and the child keeps it, so no `value-changed` erases it (A9) — or the outer
/// scroller is clamped at an end (A11), within two further frames.
fn assert_request_is_honoured<const N: usize>() {
    let mut model = slice_loop::Loop::<N>::any();
    model.frame(slice_loop::resting_child);
    model.frame(slice_loop::resting_child);
    let index: usize = kani::any();
    kani::assume(index < N);
    let target: i32 = kani::any();
    let bin = model.bins[index];
    // A5: a list allocated a zero-height band rewrites its adjustment rather
    // than requesting anything; only a list that shows rows can request.
    kani::assume(bin.page > 0);
    kani::assume((0..=bin.upper - bin.page).contains(&target));
    kani::assume((target - bin.child).abs() >= 1);
    // The child applies the request inside an allocation (A4).
    model.bins[index].needs_allocation = true;
    model.frame(|allocated| {
        slice_loop::Reaction::with((allocated == index).then_some(target), 0, 0)
    });
    model.frame(slice_loop::resting_child);
    model.frame(slice_loop::resting_child);
    assert!(
        request_is_honoured(&model, index, target),
        "a request must land exactly, or be clamped at the content end or an end of the \
         outer range, and the child must then hold the band offset"
    );
    assert!(model.at_rest(), "an honoured request must come to rest");
}

#[kani::proof]
#[kani::unwind(4)]
fn slice_loop_honours_a_request_with_one_bin() {
    assert_request_is_honoured::<1>();
}

#[kani::proof]
#[kani::unwind(4)]
fn slice_loop_honours_a_request_with_two_bins() {
    assert_request_is_honoured::<2>();
}

/// Settle evidence after a request (`ViewportSliceBin::outer_request_pending`),
/// polled where a caller polls it: after each frame's idles, before the next
/// frame's layout. Whenever bin 0 reports nothing pending, its child holds the
/// band the current outer value gives it, so geometry read then is current.
/// Returns whether that held in each of the three frames after the request.
fn settle_evidence_is_current(reslice_ack: bool) -> bool {
    let mut model = slice_loop::Loop::<1>::any();
    model.reslice_ack = reslice_ack;
    model.frame(slice_loop::resting_child);
    model.frame(slice_loop::resting_child);
    let target: i32 = kani::any();
    let bin = model.bins[0];
    // A5: only a list that shows rows can request.
    kani::assume(bin.page > 0);
    kani::assume((0..=bin.upper - bin.page).contains(&target));
    kani::assume((target - bin.child).abs() >= 1);
    model.bins[0].needs_allocation = true;
    let current = |model: &slice_loop::Loop<1>| {
        model.outer_request_pending(0) || model.bins[0].child == band_top(model, 0)
    };
    model.frame(|_| slice_loop::Reaction::with(Some(target), 0, 0));
    let mut held = current(&model);
    kani::cover!(
        model.outer_writes > 0,
        "the request moved the outer scroller"
    );
    model.frame(slice_loop::resting_child);
    held &= current(&model);
    model.frame(slice_loop::resting_child);
    held &= current(&model);
    held
}

/// The shipped bin: nothing is reported settled before the bin has re-sliced.
#[kani::proof]
#[kani::unwind(4)]
fn slice_loop_settle_evidence_waits_for_the_reslice() {
    assert!(settle_evidence_is_current(true));
}

/// The pre-fix bin, which ended the pending state with the idle: a caller
/// polling between the idle and the next layout reads the old band.
#[kani::proof]
#[kani::should_panic]
#[kani::unwind(4)]
fn slice_loop_settle_evidence_without_the_reslice_is_stale() {
    assert!(settle_evidence_is_current(false));
}

/// A request the child applies in the very first allocation, while the bin is
/// still learning its content-box inset (A6), diverging from the published
/// offset by at most the inset (`within_the_inset`) or by more than the inset
/// plus one; returns whether it was honoured ([`request_is_honoured`]).
fn learning_frame_request_is_honoured(within_the_inset: bool) -> bool {
    let mut model = slice_loop::Loop::<1>::any();
    let target: i32 = kani::any();
    kani::assume(model.bins[0].true_inset > 0);
    kani::assume(target >= 0 && target <= model.bins[0].content);
    model.frame(|_| slice_loop::Reaction::with(Some(target), 0, 0));
    let bin = model.bins[0];
    // A5: only a list that shows rows can request.
    kani::assume(bin.page > 0);
    let divergence = (bin.child - bin.published).abs();
    kani::assume(divergence >= 1);
    if within_the_inset {
        kani::assume(divergence <= bin.true_inset);
    } else {
        kani::assume(divergence > bin.true_inset + 1);
    }
    let requested = bin.child;
    model.frame(slice_loop::resting_child);
    model.frame(slice_loop::resting_child);
    request_is_honoured(&model, 0, requested)
}

/// A learning-frame request larger than the inset being learned is honoured.
#[kani::proof]
#[kani::unwind(4)]
fn slice_loop_learning_frame_request_beyond_the_inset_is_honoured() {
    assert!(learning_frame_request_is_honoured(false));
}

/// The **learning-frame residual**, kept on purpose as a counterexample: a
/// request within the inset the bin is learning, made in that very first
/// allocation, is indistinguishable there from the learning-frame settle
/// (ledger A8: measured ~3px on a `navigation-sidebar` list), which the bin must
/// not forward (it would travel `child - viewport_top`, ~58px, and hide the
/// header on first show). The learning frame therefore republishes, and such a
/// request is erased (A9). Recorded in the programme record as an accepted
/// residual; this harness fails the day a change makes it reachable-and-honoured
/// or widens it.
#[kani::proof]
#[kani::should_panic]
#[kani::unwind(4)]
fn slice_loop_learning_frame_request_within_the_inset_is_erased() {
    assert!(learning_frame_request_is_honoured(true));
}

/// Run `reconfiguring` frames in which the child may correct its geometry and
/// settle within the correction (A7, A8), then two stable frames; returns
/// whether the outer scroller stayed where it was and the loop went quiet (no
/// allocation queued, no idle scheduled).
fn reconfiguring_child_leaves_the_outer_alone(reconfiguring: usize) -> bool {
    let mut model = slice_loop::Loop::<1>::any();
    let outer = model.outer;
    for _ in 0..reconfiguring {
        model.frame(slice_loop::reconfiguring_child);
    }
    model.frame(slice_loop::resting_child);
    model.frame(slice_loop::resting_child);
    let quiet = model
        .bins
        .iter()
        .all(|bin| !bin.needs_allocation && !bin.idle_scheduled);
    model.outer == outer && quiet
}

/// One allocation in which the child corrects its geometry and settles within
/// the correction (A7, A8), with no input, never moves the outer scroller, and
/// the loop is quiet two stable frames later.
#[kani::proof]
#[kani::unwind(4)]
fn slice_loop_one_reconfiguring_allocation_leaves_the_outer_alone() {
    assert!(reconfiguring_child_leaves_the_outer_alone(1));
}

/// Pinned counterexample for the pre-fix `imp.rs:430-443` bug: releasing
/// `allocating = false` before the second `child.allocate` routes a settle
/// inside the second pass through `child_adjustment_moved` with
/// `reconfigure_shift = 0.0` and moves the outer scroller in one allocation.
#[kani::proof]
#[kani::should_panic]
#[kani::unwind(4)]
fn slice_loop_one_reconfiguring_second_alloc_unguarded_moves_outer() {
    let mut model = slice_loop::Loop::<1>::any();
    model.second_alloc_guarded = false;
    let outer = model.outer;
    model.frame(slice_loop::reconfiguring_child);
    model.frame(slice_loop::resting_child);
    model.frame(slice_loop::resting_child);
    let quiet = model
        .bins
        .iter()
        .all(|bin| !bin.needs_allocation && !bin.idle_scheduled);
    assert!(model.outer == outer && quiet);
}

/// A genuine `scroll_to` request issued during the second `child.allocate`
/// (with `allocating == true` and `classify_child_scroll_in_frame`) is still
/// honoured once allocations settle.
#[kani::proof]
#[kani::unwind(4)]
fn slice_loop_one_reconfiguring_second_alloc_request_is_honoured() {
    let mut model = slice_loop::Loop::<1>::any();
    model.frame(slice_loop::resting_child);
    model.frame(slice_loop::resting_child);
    // Jump the outer scroller so the next allocation emits `value-changed`
    // (`emitted == true`) and invokes the second `child.allocate`.
    let jumped: i32 = kani::any();
    kani::assume((0..=model.outer_max()).contains(&jumped));
    let next_slice = crate::slice_geometry::viewport_slice(
        f64::from(jumped - model.origin(0)),
        f64::from(model.viewport),
        f64::from(model.bins[0].content),
        0.0,
    );
    let min_band = crate::slice_geometry::band_floor(
        model.bins[0].inset_known.then_some(model.bins[0].inset),
        model.viewport,
    );
    let (next_top, _) =
        crate::slice_geometry::whole_pixel_band(next_slice, model.bins[0].content, min_band);
    kani::assume(next_top != model.bins[0].child);
    model.outer = jumped;
    model.bins[0].needs_allocation = true;

    let bin = model.bins[0];
    kani::assume(bin.page > 0);
    let target: i32 = kani::any();
    kani::assume((0..=bin.upper - bin.page).contains(&target));
    kani::assume((target - next_top).abs() >= 1);
    model.frame(|_| {
        let mut r = slice_loop::Reaction::with(None, 0, 0);
        r.second_request = Some(target);
        r
    });
    model.frame(slice_loop::resting_child);
    model.frame(slice_loop::resting_child);
    assert!(request_is_honoured(&model, 0, target));
    assert!(model.at_rest());
}

/// Counterexample kept on purpose: **two consecutive** reconfiguring
/// allocations, each settling within its own correction (A8), can add up to a
/// divergence larger than the second correction; the bin then reads it as a
/// request and travels `child - viewport_top`, scrolling chrome above the bin
/// away (found by Kani, K4). No real consumer has produced even one settle
/// (A8's phase-0 evidence: 0 settles and no `Defer` across 48 instrumented
/// tests), so this is recorded as an envelope residual in the programme record,
/// with its candidate fix, rather than changed blind.
#[kani::proof]
#[kani::should_panic]
#[kani::unwind(4)]
fn slice_loop_two_reconfiguring_allocations_can_move_the_outer() {
    assert!(reconfiguring_child_leaves_the_outer_alone(2));
}

/// Two bins request in the same frame (N4, design D1 of
/// `extend-closed-loop-geometry-verification`): after rest, both children
/// apply a request inside the same frame's allocations (A4), before either
/// forwarding idle has run, so both deltas are measured against the same
/// outer value. GLib runs same-priority idles in FIFO order, so bin 1's idle
/// (scheduled last) applies last; "last applied wins": once allocations stop,
/// bin 1's request is honoured or clamped, the outer is never the sum of both
/// deltas, the loop is at rest, and every child holds its band offset.
fn assert_simultaneous_requests_do_not_add_up() {
    let mut model = slice_loop::Loop::<2>::any();
    model.frame(slice_loop::resting_child);
    model.frame(slice_loop::resting_child);
    let outer_before = model.outer;
    let mut targets = [0; 2];
    for (index, target) in targets.iter_mut().enumerate() {
        let bin = model.bins[index];
        *target = kani::any();
        // A5: only a list that shows rows can request.
        kani::assume(bin.page > 0);
        kani::assume((0..=bin.upper - bin.page).contains(target));
        kani::assume((*target - bin.child).abs() >= 1);
        // The child applies the request inside an allocation (A4).
        model.bins[index].needs_allocation = true;
    }
    let deltas = [0, 1].map(|index| targets[index] - (outer_before - model.origin(index)));
    model.frame(|allocated| slice_loop::Reaction::with(Some(targets[allocated]), 0, 0));
    model.frame(slice_loop::resting_child);
    model.frame(slice_loop::resting_child);
    let summed = outer_before + deltas[0] + deltas[1];
    let clamped = model.outer == 0 || model.outer == model.outer_max();
    assert!(
        clamped || deltas[0] == 0 || model.outer != summed,
        "two requests measured against the same outer value must not add up"
    );
    assert!(
        request_is_honoured(&model, 1, targets[1]),
        "the last-applied request must land exactly, or be clamped, and its child must hold \
         the band offset"
    );
    assert!(model.at_rest(), "simultaneous requests must come to rest");
    for index in 0..2 {
        assert!(
            model.bins[index].child == band_top(&model, index),
            "every child must hold its band offset once the requests rest"
        );
    }
}

/// A counterexample on the pre-fix model (the outer landed at
/// `outer₀ + d_A + d_B`); proved once the idle applies `anchor + pending`.
#[kani::proof]
#[kani::unwind(4)]
fn slice_loop_two_simultaneous_requests_do_not_add_up() {
    assert_simultaneous_requests_do_not_add_up();
}

/// After rest, the outer viewport's height changes (a window resize or
/// maximize, 40..=200 px either way) and every bin re-allocates; returns
/// whether, two frames later, the outer scroller is where it was, the loop is
/// at rest, and every child holds its band offset. With `anchor_facts` the
/// bin runs as it ships (re-announcing a value it moved, and classifying with
/// `classify_child_scroll_in_frame`); without, as it was before (neither).
fn viewport_resize_leaves_the_outer_alone<const N: usize>(anchor_facts: bool) -> bool {
    let mut model = slice_loop::Loop::<N>::any();
    model.anchor_facts = anchor_facts;
    model.frame(slice_loop::resting_child);
    model.frame(slice_loop::resting_child);
    let outer = model.outer;
    let viewport: i32 = kani::any();
    kani::assume((40..=200).contains(&viewport) && viewport != model.viewport);
    model.viewport = viewport;
    // A11: the outer scroller clamps into its new range; that is not the
    // bin's doing, so compare against the clamped value.
    let outer = outer.min(model.outer_max());
    model.outer = outer;
    for bin in &mut model.bins {
        bin.needs_allocation = true;
    }
    model.frame(slice_loop::resting_child);
    model.frame(slice_loop::resting_child);
    let rests = model.outer == outer && model.at_rest();
    rests && (0..N).all(|index| model.bins[index].child == band_top(&model, index))
}

/// A viewport height change after an outer scroll leaves the outer scroller
/// alone (the settle a published anchor makes on a page change, A7, is
/// written back instead of forwarded).
#[kani::proof]
#[kani::unwind(4)]
fn slice_loop_viewport_resize_leaves_the_outer_alone() {
    assert!(viewport_resize_leaves_the_outer_alone::<1>(true));
}

/// Counterexample kept on purpose: without re-announcing and classified by
/// the magnitude rule alone, the settle a stray anchor makes when the viewport height changes is
/// forwarded as a request and the outer scroller jumps. This is the pre-fix
/// bin; real GTK reproduces it (4664 px on maximize in the adoption lab).
#[kani::proof]
#[kani::should_panic]
#[kani::unwind(4)]
fn slice_loop_forwarding_a_published_anchor_settle_moves_the_outer() {
    assert!(viewport_resize_leaves_the_outer_alone::<1>(false));
}

/// The **resize-coincident request residual**, kept on purpose: a child
/// request applied in the same allocation in which the viewport height
/// changes, while the child's anchor is one the bin published, cannot be told
/// from the settle the page change causes, so it is written back and erased
/// (A9). It needs a `scroll_to` in the very frame of a resize after an outer
/// scroll; recorded in the programme record.
#[kani::proof]
#[kani::should_panic]
#[kani::unwind(4)]
fn slice_loop_request_coinciding_with_a_resize_is_erased() {
    let mut model = slice_loop::Loop::<1>::any();
    model.frame(slice_loop::resting_child);
    model.frame(slice_loop::resting_child);
    let viewport: i32 = kani::any();
    kani::assume((40..=200).contains(&viewport) && viewport != model.viewport);
    model.viewport = viewport;
    let clamped_outer = model.outer.min(model.outer_max());
    model.outer = clamped_outer;
    let target: i32 = kani::any();
    let bin = model.bins[0];
    kani::assume(bin.page > 0);
    kani::assume((0..=bin.upper - bin.page).contains(&target));
    kani::assume((target - bin.child).abs() >= 1);
    model.bins[0].needs_allocation = true;
    model.frame(|_| slice_loop::Reaction::with(Some(target), 0, 0));
    model.frame(slice_loop::resting_child);
    model.frame(slice_loop::resting_child);
    assert!(request_is_honoured(&model, 0, target));
}

// --- Bin independence (unbounded attempt 2, design D9) -----------------------
//
// L1 frame locality, L2 single writer, L3 locality of the decision, L4 one bin
// under any origin and any outer jump, and L5 the pairwise simultaneous-request
// harness above. The composition argument is written in the programme record
// (`docs/next/formal-verification.md`, phase 3) and names these harnesses.

/// Largest amount of content placed above the one bin of an L4 harness.
const MAX_ABOVE: i32 = 400;
/// Largest amount of content placed below it.
const MAX_BELOW: i32 = 400;

/// One bin anywhere in an outer range: arbitrary content above and below it
/// (other bins, headers), and an arbitrary resting outer value.
fn one_bin_anywhere() -> slice_loop::Loop<1> {
    let mut model = slice_loop::Loop::<1>::any();
    let (above, below): (i32, i32) = (kani::any(), kani::any());
    kani::assume((0..=MAX_ABOVE).contains(&above) && (0..=MAX_BELOW).contains(&below));
    model.above = above;
    model.below = below;
    let outer: i32 = kani::any();
    kani::assume((0..=model.outer_max()).contains(&outer));
    model.outer = outer;
    model
}

/// L4: one bin at any origin in any outer range rests within two frames,
/// leaves the outer alone, and its child holds its band offset.
#[kani::proof]
#[kani::unwind(4)]
fn slice_bin_rests_from_any_origin() {
    let mut model = one_bin_anywhere();
    let outer = model.outer;
    model.frame(slice_loop::resting_child);
    model.frame(slice_loop::resting_child);
    assert!(model.at_rest() && model.outer == outer);
    assert!(model.bins[0].child == band_top(&model, 0));
}

/// L4: after rest, an arbitrary outer jump (what another bin's request or the
/// user does to it) re-slices the bin, which rests again within two frames at
/// the jumped value with its child on its band offset.
#[kani::proof]
#[kani::unwind(4)]
fn slice_bin_rests_after_any_outer_jump() {
    let mut model = one_bin_anywhere();
    model.frame(slice_loop::resting_child);
    model.frame(slice_loop::resting_child);
    let jumped: i32 = kani::any();
    kani::assume((0..=model.outer_max()).contains(&jumped));
    model.outer = jumped;
    model.bins[0].needs_allocation = true;
    model.frame(slice_loop::resting_child);
    model.frame(slice_loop::resting_child);
    assert!(model.at_rest() && model.outer == jumped);
    assert!(model.bins[0].child == band_top(&model, 0));
}

/// L4: one bin at any origin honours a request (as `assert_request_is_honoured`
/// does for the fixed layouts).
#[kani::proof]
#[kani::unwind(4)]
fn slice_bin_honours_a_request_from_any_origin() {
    let mut model = one_bin_anywhere();
    model.frame(slice_loop::resting_child);
    model.frame(slice_loop::resting_child);
    let target: i32 = kani::any();
    let bin = model.bins[0];
    kani::assume(bin.page > 0);
    kani::assume((0..=bin.upper - bin.page).contains(&target));
    kani::assume((target - bin.child).abs() >= 1);
    model.bins[0].needs_allocation = true;
    model.frame(|_| slice_loop::Reaction::with(Some(target), 0, 0));
    model.frame(slice_loop::resting_child);
    model.frame(slice_loop::resting_child);
    assert!(request_is_honoured(&model, 0, target));
    assert!(model.at_rest());
}

/// Two bins after any two frames (rest, or on their way to it) and an
/// arbitrary outer value: the states L1–L3 quantify over.
fn two_bins_anywhere() -> slice_loop::Loop<2> {
    let mut model = slice_loop::Loop::<2>::any();
    model.frame(slice_loop::reconfiguring_child);
    let outer: i32 = kani::any();
    kani::assume((0..=model.outer_max()).contains(&outer));
    model.outer = outer;
    model
}

/// L1 and L2: allocating one bin changes neither the other bin nor the outer
/// value (only the idle writes it: L2's ghost counter stays put).
#[kani::proof]
#[kani::unwind(4)]
fn slice_bin_allocation_touches_only_its_own_bin() {
    let mut model = two_bins_anywhere();
    let index: usize = kani::any();
    kani::assume(index < 2);
    let before = model;
    model.allocate(index, slice_loop::reconfiguring_child(index));
    let other = 1 - index;
    assert!(
        model.bins[other] == before.bins[other],
        "L1: another bin changed"
    );
    assert!(
        model.outer == before.outer,
        "L2: an allocation wrote the outer"
    );
    assert!(
        model.outer_writes == before.outer_writes,
        "L2: an allocation wrote the outer"
    );
}

/// L3: bin 1's allocation depends only on its own state, its viewport top
/// (`outer - origin`), and the viewport height: a model whose first bin has
/// different content, and whose outer value differs by the same amount as the
/// origin, gives bin 1 the same state (its request anchor, an absolute outer
/// value, shifts by exactly that amount).
#[kani::proof]
#[kani::unwind(4)]
fn slice_bin_decision_depends_only_on_its_own_inputs() {
    let a = two_bins_anywhere();
    let mut b = a;
    let content: i32 = kani::any();
    kani::assume((0..=a.bins[0].content + MAX_BELOW).contains(&content));
    b.bins[0] = slice_loop::Bin::any();
    b.bins[0].content = content;
    let shift = b.origin(1) - a.origin(1);
    b.outer = a.outer + shift;
    kani::assume((0..=b.outer_max()).contains(&b.outer));
    let reaction = slice_loop::reconfiguring_child(1);
    let (mut a, mut b) = (a, b);
    a.allocate(1, reaction);
    b.allocate(1, reaction);
    let (mut left, mut right) = (a.bins[1], b.bins[1]);
    assert!(right.request_anchor - left.request_anchor == shift || !left.idle_scheduled);
    left.request_anchor = 0;
    right.request_anchor = 0;
    assert!(
        left == right,
        "L3: bin 1 depends on something besides its own inputs"
    );
}

// --- ClipBin horizontal max-width geometry proofs ---

/// None of the pure `ClipBin` capping or allocation helpers panic for any `i32`
/// or `Option<i32>` input.
#[kani::proof]
fn clip_geometry_no_input_panics() {
    let raw: i32 = kani::any();
    let cap: Option<i32> = kani::any();
    let _ = normalize_max_width(raw);
    let _ = raw_max_width(cap);
    let _ = cap_horizontal_natural(kani::any(), cap);
    let _ = child_vertical_for_size(kani::any(), kani::any(), cap);
    let _ = child_allocation_width(kani::any(), kani::any(), cap);
    let _ = clip_snapshot_width(kani::any(), cap);
}

/// Sentinel normalization converts strictly negative ints to `None` (`-1`) and
/// preserves non-negative ints verbatim across `normalize_max_width` / `raw_max_width`.
#[kani::proof]
fn clip_geometry_max_width_sentinel_round_trips() {
    assert_eq!(UNBOUNDED_MAX_WIDTH, -1);
    let raw: i32 = kani::any();
    let norm = normalize_max_width(raw);
    if raw < 0 {
        assert!(norm.is_none());
        assert_eq!(raw_max_width(norm), -1);
    } else {
        assert_eq!(norm, Some(raw));
        assert_eq!(raw_max_width(norm), raw);
    }
    let opt: Option<i32> = kani::any();
    match opt {
        Some(c) if c >= 0 => assert_eq!(raw_max_width(opt), c),
        _ => assert_eq!(raw_max_width(opt), -1),
    }
    kani::cover!(raw < 0, "negative sentinel maps to None");
    kani::cover!(raw == 0, "zero max-width stays Some(0)");
    kani::cover!(raw > 0, "positive max-width stays Some(raw)");
}

/// `cap_horizontal_natural` returns a non-negative width clamped to `cap.max(0)`
/// when bounded, delegates unchanged when unbounded, and is monotone in `nat`.
#[kani::proof]
fn clip_geometry_horizontal_natural_is_bounded_and_monotone() {
    let nat: i32 = kani::any();
    let cap: Option<i32> = kani::any();
    let result = cap_horizontal_natural(nat, cap);
    assert!(result >= 0);
    let eff_nat = nat.max(0);
    match cap {
        None => assert_eq!(result, eff_nat),
        Some(limit) => {
            let eff_cap = limit.max(0);
            assert_eq!(result, eff_nat.min(eff_cap));
            assert!(result <= eff_cap);
        }
    }
    let nat2: i32 = kani::any();
    kani::assume(nat <= nat2);
    assert!(cap_horizontal_natural(nat, cap) <= cap_horizontal_natural(nat2, cap));
    kani::cover!(
        matches!(cap, Some(limit) if limit >= 0 && nat > limit),
        "wide natural width is capped"
    );
}

/// `child_vertical_for_size` preserves negative unconstrained queries, caps
/// non-negative queries at `max_width`, and always stays at or above
/// `child_horizontal_minimum.max(0)` so GTK4 `measure(Vertical)` never warns.
#[kani::proof]
fn clip_geometry_vertical_for_size_never_underflows_child_minimum() {
    let for_size: i32 = kani::any();
    let child_min: i32 = kani::any();
    let cap: Option<i32> = kani::any();
    let queried = child_vertical_for_size(for_size, child_min, cap);
    if for_size < 0 {
        assert_eq!(queried, for_size);
    } else {
        let floor = child_min.max(0);
        let expected_cap = match cap {
            None => for_size,
            Some(limit) => for_size.min(limit.max(0)),
        };
        assert_eq!(queried, expected_cap.max(floor));
        assert!(queried >= floor);
    }
    kani::cover!(
        for_size >= 0 && matches!(cap, Some(limit) if limit >= 0 && child_min > limit),
        "child horizontal minimum wins when larger than max-width"
    );
}

/// `child_allocation_width` preserves legacy behavior when unbounded, always
/// allocates at least `child_horizontal_minimum.max(0)` when bounded (zero GTK
/// warnings), and `clip_snapshot_width` crops visual overflow to the ceiling.
#[kani::proof]
fn clip_geometry_allocation_and_snapshot_preserve_contract() {
    let alloc_w: i32 = kani::any();
    let child_min: i32 = kani::any();
    let cap: Option<i32> = kani::any();
    let child_w = child_allocation_width(alloc_w, child_min, cap);
    let snap_w = clip_snapshot_width(alloc_w, cap);
    let eff_alloc = alloc_w.max(0);
    let floor = child_min.max(0);
    assert!(snap_w >= 0);
    match cap {
        None => {
            assert_eq!(child_w, eff_alloc);
            assert_eq!(snap_w, eff_alloc);
        }
        Some(limit) => {
            let eff_cap = limit.max(0);
            assert_eq!(child_w, eff_alloc.min(eff_cap).max(floor));
            assert_eq!(snap_w, eff_alloc.min(eff_cap));
            assert!(child_w >= floor);
            assert!(snap_w <= eff_cap);
            assert!(snap_w <= child_w);
        }
    }
    kani::cover!(
        matches!(cap, Some(limit) if limit >= 0 && child_min > limit),
        "snapshot crops overflow when child_min exceeds max-width"
    );
}

/// Counterexample kept on purpose: naively allocating a `ClipBin` child at
/// `alloc_w.min(cap)` without flooring at `child_min` violates GTK4's
/// `child_w >= child_min` invariant whenever `child_min > cap`.
#[kani::proof]
#[kani::should_panic]
fn clip_geometry_unguarded_allocation_underflows_child_minimum() {
    let alloc_w: i32 = kani::any();
    let child_min: i32 = kani::any();
    let cap: i32 = kani::any();
    kani::assume(alloc_w >= 0 && child_min > 0 && cap >= 0);
    let naive_child_w = alloc_w.min(cap);
    assert!(naive_child_w >= child_min);
}
