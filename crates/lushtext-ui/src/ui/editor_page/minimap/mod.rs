// SPDX-License-Identifier: GPL-3.0-or-later

//! # The editor minimap workflow
//!
//! The narrow overview map down the right edge of one tab: a native
//! `GtkSourceMap` showing the whole document, a semantic marker strip painted
//! over its edge, and GTK's own viewport-highlight slider tracking where the
//! editor is looking. It appears when the user enables it or presses
//! `Ctrl+Shift+M`, and it reacts to buffer edits, search sessions, bookmarks,
//! scrolling, style changes, and — the hard case — the editor width changing
//! underneath it while the workspace sidebar animates.
//!
//! **This workflow's behavior contract is rendered pixels.** Its acceptance
//! oracle is a screenshot detector across animation frames, not an app-computed
//! rectangle: the June 2026 slider-drift regression was a case where every
//! rectangle this code computed was correct and the pixels were not. Two named
//! visual-geometry invariants, `native-minimap-highlight-anchors` and
//! `native-minimap-animation-highlight-anchors`, are required for any change to
//! this directory, and `crates/cargo-gtk-proof/src/policy.rs` (invoked via
//! `scripts/check-visual-proof-policy.py`) keys that requirement on this
//! directory's path prefix.
//!
//! This directory is a **per-workflow role home**: `ui/editor_page/` hosts eight
//! workflows and the role file names `policy.rs` and `evidence.rs` are fixed at
//! one each per workflow, so this workflow keeps its roles in a subdirectory
//! whose `mod.rs` — this file — is the facade. A prefixed `minimap_policy.rs`
//! was not available: pure policy is reached by the mutation scope through
//! `ui/**/policy.rs`, and a prefixed name would leave that scope, which is what
//! let the pre-convention hand-listed `examine_globs` entry retire.
//!
//! ## Role table
//!
//! | Module | Role | Owns |
//! | --- | --- | --- |
//! | this file | narrative facade | the entry points, this narration, and nothing else |
//! | `admission` | coordination | availability classification, analysis eligibility, generation/lifetime reservation |
//! | `analysis_execution` | coordination | the bounded cursor, the sliced scan, stale-slice rejection |
//! | `projection_execution` | coordination | per-row marker bins, strip drawing, native geometry sync, diagnostics |
//! | `reflow_execution` | coordination | the width-reflow freeze/settle/reveal state machine |
//! | `viewport_execution` | coordination | the overlay viewport indicator, 120 ms zoom settle, and Q24 easing |
//! | `watch` | coordination | buffer, adjustment, and search observation (`minimap-width`/`show-minimap` GSettings live in `editor_page/imp.rs`) |
//! | `retirement` | coordination | cancellation, cursor and cache release, the modified-tag swap and sliced retirement |
//! | `policy` | pure policy | every threshold, clamp, lane, colour, and the GTK-free content accumulator |
//! | `evidence` | evidence | `MinimapEvidence`, the one typed value observers read; `test-utils`-gated, so production reads live state directly |
//! | `test_policy` | — | the one test policy value and the single kept actuation seam, also `test-utils`-gated |
//! | `widgets` | *called presentation surface, not a role* | five read-only widget accessors read by `ui/automation.rs`, the app's D-Bus automation surface, from another workflow |
//!
//! Four `execution` modules are permitted: analysis, projection, reflow, and
//! viewport are four of this workflow's stage orders (with install and retire),
//! and the convention lets a workflow qualify a bounded role name by its stage
//! order.
//!
//! `MinimapState` — this workflow's widgets, markers, generations, timers, and
//! signal bag — deliberately stays in `ui/editor_page/imp.rs` as a **called
//! presentation surface**, not as a role of this workflow. It is GTK subclass
//! state whose teardown order in `dispose()` is interleaved with the editor
//! page's other subsystems, and `minimap_overlay` is a `TemplateChild` bound by
//! the Blueprint template that cannot leave `imp.rs` at all.
//!
//! ## Stages
//!
//! 1. **Install.** [`LushtextEditorPage::install_minimap`] builds the native
//!    `GtkSourceMap`, strip, and render-hold overlay, wiring buffer, scroll,
//!    and search signals so `dispose()` can disconnect every registration.
//!
//! 2. **Decide whether the minimap may run.** `admission` classifies
//!    availability from the user preference, Focus Mode, buffer eviction, and
//!    the size tier, then decides separately whether the expensive content scan
//!    is *required*: wrapped-layout eligibility comes from an O(1) live-buffer
//!    byte estimate against an exact 2 MiB budget, never from a scan. If an
//!    accepted cache already answers the question at the current generation, no
//!    scan starts at all.
//!
//! 3. **Scan the document in bounded slices.** When a scan is required,
//!    `admission` reserves a fresh generation and the current editor lifetime,
//!    and `analysis_execution` walks the live buffer through a `GtkTextMark`
//!    cursor at most `MINIMAP_ANALYSIS_CHARS_PER_SLICE` (32 KiB) characters per
//!    turn. The document is never copied.
//!
//! 4. **Project markers and geometry.** `projection_execution` bins every
//!    marker kind per strip pixel row — bookmarks, search matches (from the
//!    band's own text until the scan completes), the modified tag, long lines,
//!    none capped — through live source-map layout, at a cost that follows the
//!    strip height; projects GTK's native slider; keeps the map's wrap mode and
//!    margins aligned with the editor; and redraws the strip.
//!
//! 5. **Survive the editor changing width.** `reflow_execution` owns the freeze,
//!    the settled repair, and the reveal. See below; this is the stage the
//!    workflow exists to get right.
//!
//! 6. **Give payloads back.** `retirement` cancels a scan and its cursor mark
//!    and source, releases the cache and marker identities, and swaps the
//!    modified tag, retiring the old one in bounded slices.
//!
//! Alongside all of it, stage 4's modified tag is cleared by **other
//! workflows** — load, save, buffer replacement, local-history restore,
//! eviction, draft restore — each of which suspends minimap edit tracking around
//! its own programmatic buffer mutation so a replacement is not an edit.
//!
//! ## Width-reflow and zoom transitions
//!
//! Shell width actions call [`LushtextEditorPage::schedule_minimap_reflow_settle_with_freeze`]
//! *before* `AdwOverlaySplitView` animates so `RenderHoldOverlay` freezes painted
//! pixels while passive observers only call [`LushtextEditorPage::schedule_minimap_reflow_settle`].
//! Zoom transitions call [`LushtextEditorPage::prepare_minimap_for_zoom_change`]
//! synchronously to freeze the viewport indicator, apply predictive `bottom_margin`
//! scaling (`A106`), coalesce the 120 ms layout settle, and ease smoothly via Q24
//! (`viewport_execution`).
//!
//! ## Control-flow inversions
//!
//! Resumption points: `analysis_execution::run_minimap_analysis_slice` (idle slice),
//! `projection_execution::run_minimap_refresh` (80 ms debounce),
//! `reflow_execution::finish_minimap_reflow_settle` (150 ms settle + 800 ms reveal or
//! early scroll reveal via [`LushtextEditorPage::reveal_minimap_reflow_freeze_for_user_scroll`]),
//! `viewport_execution::finish_minimap_zoom_settle` (120 ms zoom settle + tick callback),
//! `watch` search/adjustment notifications, and `retirement` cleanup slices.

mod admission;
mod analysis_execution;
#[cfg(feature = "test-utils")]
mod evidence;
mod policy;
mod projection_execution;
mod reflow_execution;
mod retirement;
#[cfg(feature = "test-utils")]
mod test_policy;
mod viewport_execution;
mod watch;
mod widgets;

use super::LushtextEditorPage;

pub(crate) use admission::MinimapState;
pub(crate) use analysis_execution::MinimapAnalysisCache;
#[cfg(feature = "test-utils")]
pub use evidence::MinimapEvidence;
pub(crate) use lushtext_model::document::minimap_viewport::ZoomScaleTransition;
pub(crate) use policy::{
    MinimapAdjustmentDiagnostics, MinimapNativeSliderDiagnostics, MinimapTextViewRect,
};
pub use policy::{
    MinimapAnalysisAccumulator, MinimapAnalysisPolicy, MinimapAnalysisResult, MinimapAvailability,
    MinimapMarkerBounds, MinimapMarkerKind, MinimapProjectedBounds,
};
pub(crate) use projection_execution::MinimapMarkerBins;
pub(crate) use retirement::MinimapModifiedTracking;
impl LushtextEditorPage {
    /// Stage 1 — install the minimap widgets and observation for this tab.
    pub(crate) fn setup_minimap(&self) {
        self.install_minimap();
    }

    /// Report the current minimap availability for this editor page.
    #[must_use]
    pub fn minimap_availability(&self) -> MinimapAvailability {
        self.minimap_availability_state()
    }

    /// Main-thread readiness query: false for hidden or unavailable refreshes,
    /// so invisible source-map work never blocks idle or visual-geometry waits.
    pub(crate) fn minimap_refresh_blocks_readiness(&self) -> bool {
        self.minimap_refresh_readiness_block()
    }

    /// Report whether queued minimap work — refresh, analysis, or reflow — is pending.
    pub(crate) fn minimap_work_pending(&self) -> bool {
        self.minimap_work_outstanding()
    }

    /// Count the currently rendered markers for one semantic category.
    #[must_use]
    pub fn minimap_marker_count(&self, kind: MinimapMarkerKind) -> usize {
        self.projected_marker_count(kind)
    }

    /// Drawable marker bounds for one category, projected through real
    /// `GtkSourceMap` layout rather than a line-count ratio.
    #[must_use]
    pub fn minimap_marker_bounds(&self, kind: MinimapMarkerKind) -> Vec<MinimapMarkerBounds> {
        self.projected_marker_bounds_for_kind(kind)
    }

    /// Return the native source-map viewport-highlight bounds relative to `target`.
    ///
    /// Main-thread only, and diagnostic: screenshot pixels remain the oracle for
    /// the rendered effect. `None` until the map is mapped with usable geometry.
    #[cfg(feature = "test-utils")]
    pub(crate) fn minimap_viewport_bounds_relative_to(
        &self,
        target: &gtk4::Widget,
    ) -> Option<MinimapProjectedBounds> {
        self.project_viewport_bounds(target)
    }

    /// Return the first rendered map content row relative to `target`.
    pub(crate) fn minimap_first_content_row_relative_to(
        &self,
        target: &gtk4::Widget,
    ) -> Option<MinimapProjectedBounds> {
        self.project_first_content_row(target)
    }

    /// Return native `GtkSourceMap` slider diagnostics relative to `target`.
    pub(crate) fn minimap_native_slider_diagnostics_relative_to(
        &self,
        target: &gtk4::Widget,
    ) -> Option<MinimapNativeSliderDiagnostics> {
        self.project_native_slider_diagnostics(target)
    }

    /// Return the overlay viewport indicator bounds relative to `target`.
    pub(crate) fn minimap_viewport_overlay_bounds_relative_to(
        &self,
        target: &gtk4::Widget,
    ) -> Option<MinimapProjectedBounds> {
        self.project_viewport_indicator_overlay_bounds(target)
    }

    /// Snap the viewport indicator 1:1 on direct vertical scroll, or sync gently on A112 bounds updates.
    pub(crate) fn snap_minimap_viewport_indicator_for_scroll(&self, bounds_driven: bool) {
        self.snap_viewport_indicator_for_scroll(bounds_driven);
    }

    /// Synchronously prepare the minimap indicator and `bottom_margin` for a zoom change.
    pub(crate) fn prepare_minimap_for_zoom_change(&self, transition: ZoomScaleTransition) {
        self.prepare_viewport_for_zoom_change(transition);
    }

    /// Re-arm the coalesced 120 ms zoom settle after an async CSS swap completes.
    pub(crate) fn rearm_minimap_zoom_settle(&self) {
        self.arm_viewport_zoom_settle();
    }

    /// Hold the viewport indicator across reflow freezes or dense restyles.
    pub(crate) fn hold_minimap_viewport_indicator(&self, animate_to_settled: bool) {
        self.hold_viewport_indicator_band(animate_to_settled);
    }

    /// Release a held viewport indicator toward settled geometry.
    pub(crate) fn release_minimap_viewport_indicator(&self) {
        self.release_viewport_indicator_band();
    }

    /// Whether the coalesced minimap zoom-settle timer is currently pending.
    pub(crate) fn minimap_zoom_settle_pending(&self) -> bool {
        self.zoom_settle_is_pending()
    }

    /// Stage 4 — recompute availability, markers, geometry, and visibility.
    pub(crate) fn refresh_minimap(&self) {
        self.run_minimap_refresh();
    }

    /// Stage 4, deferred — coalesce a refresh burst into one debounced pass.
    pub(crate) fn schedule_minimap_refresh(&self) {
        self.arm_minimap_refresh();
    }

    /// Queue a redraw of the semantic marker strip when it exists.
    pub(crate) fn queue_minimap_draw(&self) {
        self.queue_marker_strip_draw();
    }

    /// Keep the source map's wrapping and text insets aligned with the editor.
    pub(crate) fn sync_minimap_view_geometry(&self) {
        self.sync_projection_geometry();
    }

    /// The same sync, named for callers whose trigger is specifically wrap policy.
    pub(crate) fn sync_minimap_wrap_mode(&self) {
        self.sync_projection_geometry();
    }

    /// Stage 5, passive actor — coalesce a width-reflow burst without freezing.
    ///
    /// Passive allocation- and adjustment-derived observers use this path
    /// deliberately: by the time they fire GTK may already have invalidated or
    /// partially realized the native map, so capturing from here would freeze an
    /// unpainted picture. They only schedule the settled repair.
    pub(crate) fn schedule_minimap_reflow_settle(&self) {
        self.schedule_minimap_reflow_settle_impl(false);
    }

    /// Stage 5, user actor — freeze the rendered map, then coalesce the burst.
    ///
    /// Shell actions call this on the GTK main thread *before* the split-view
    /// transition starts, so the captured cover still contains the exact
    /// previously rendered native minimap pixels. The difference from the
    /// passive path above is a behavior contract, not an optimization.
    pub(crate) fn schedule_minimap_reflow_settle_with_freeze(&self) {
        self.schedule_minimap_reflow_settle_impl(true);
    }

    /// Stage 5, out-of-band — reveal the repaired map early on user scroll.
    ///
    /// Re-enters the freeze machine from a different actor while the quiet-window
    /// follow-up is still armed; the cover is still dropped exactly once.
    pub(crate) fn reveal_minimap_reflow_freeze_for_user_scroll(&self) {
        self.reveal_repaired_minimap_early();
    }

    /// Keep the freeze active when the viewport height changes mid-burst.
    ///
    /// It keeps it by **not** entering the reveal path — only the marker strip
    /// is redrawn. Revealing here would leak exactly the stale private slider
    /// frame the freeze hides, so the settled repair owns the reveal timing.
    pub(crate) fn note_minimap_height_reflow(&self) {
        self.queue_minimap_draw();
    }

    /// Mark every current line as modified-since-save: a fresh tag over the
    /// whole buffer, no count cap.
    pub(crate) fn mark_entire_buffer_modified(&self) {
        self.mark_all_lines_modified();
    }

    /// Stage 6 — clear all modified-since-save markers for this editor in this
    /// dispatch; the old tag retires in bounded slices.
    pub(crate) fn clear_modified_line_marks(&self) {
        self.swap_modified_tag();
    }

    /// Stage 6 — discard accepted content evidence after a buffer edit.
    pub(crate) fn invalidate_minimap_analysis_content(&self) {
        self.discard_minimap_analysis_content();
    }

    /// Stage 6 — discard analysis whose marker preference just changed.
    pub(crate) fn invalidate_minimap_analysis_request(&self, marker_preference_changed: bool) {
        self.discard_minimap_analysis_request(marker_preference_changed);
    }

    /// Stage 6 — retire this editor's analysis for good by advancing its lifetime.
    pub(crate) fn dispose_minimap_analysis(&self) {
        self.retire_minimap_analysis();
    }

    /// Suspend edit tracking while a programmatic buffer mutation runs.
    ///
    /// Suspends and exactly restores `imp().minimap.tracking_suspended`; the
    /// four workflows that replace buffer content depend on that exactness so a
    /// replacement is never recorded as a user edit.
    pub(crate) fn set_minimap_tracking_suspended(&self, suspended: bool) {
        self.apply_minimap_tracking_suspension(suspended);
    }

    /// Retire the native source map while an installation or the scale runs.
    ///
    /// No explicit re-attach: stage 4's refresh builds a fresh map once
    /// availability says the minimap is visible again.
    pub(crate) fn suspend_minimap_projection(&self) {
        self.detach_minimap_projection();
    }
}
