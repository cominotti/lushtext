// SPDX-License-Identifier: GPL-3.0-or-later

//! Coordination — **admission**, for the availability and analysis stage order.
//!
//! The gate that decides whether the minimap may be shown at all and whether
//! the expensive bounded content scan may start. It gathers live GTK and
//! GSettings state, hands it to `policy` as scalars, and — when analysis is
//! genuinely required and no accepted cache already answers the question —
//! reserves the analysis generation and lifetime up front before
//! `analysis_execution` spends a single slice.
//!
//! The budget it protects is the O(1) live-buffer byte estimate: wrapped-layout
//! eligibility is decided from an estimate, never from a scan, so a 2 MiB
//! document costs one comparison rather than a walk.

use std::cell::{Cell, RefCell};

use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk_lush_settle::{Debounce, SettleBurst};
use gtk_lush_signals::SignalBag;
use gtk_lush_widgets::RenderHoldOverlay;
use lushtext_model::values::{AnalysisGeneration, MarkerGeneration, SearchGeneration};
use sourceview5::prelude::*;

use super::LushtextEditorPage;
use super::analysis_execution::{MinimapAnalysisAccumulator, MinimapAnalysisSession};
use super::policy::{
    MinimapAnalysisPolicy, MinimapAnalysisRequest, MinimapAvailability, MinimapAvailabilityPolicy,
    minimap_availability_for_policy, wrapped_layout_analysis_required_for_bytes,
};
use super::{MinimapAnalysisCache, MinimapMarkerBins, MinimapModifiedTracking};
use crate::config::keys;

#[derive(Default)]
pub(super) enum MinimapAnalysisRun {
    #[default]
    Idle,
    Active {
        session: Option<MinimapAnalysisSession>,
        source_id: Option<glib::SourceId>,
    },
}

#[derive(Clone, Copy, Default)]
pub(super) struct MinimapAnalysisMetrics {
    pub(super) generation: AnalysisGeneration,
    pub(super) lifetime: u64,
    #[cfg(feature = "test-utils")]
    pub(super) slices: usize,
    #[cfg(feature = "test-utils")]
    pub(super) chars_per_slice_high_water: usize,
    #[cfg(feature = "test-utils")]
    pub(super) cancellations: usize,
    #[cfg(feature = "test-utils")]
    pub(super) terminals: usize,
}

#[derive(Default)]
pub(super) struct MinimapAnalysis {
    pub(super) metrics: Cell<MinimapAnalysisMetrics>,
    pub(super) run: RefCell<MinimapAnalysisRun>,
    pub(super) cache: RefCell<Option<MinimapAnalysisCache>>,
    #[cfg(feature = "test-utils")]
    pub(super) after_slice_hook: RefCell<Option<Box<dyn FnOnce()>>>,
}

impl MinimapAnalysis {
    pub(super) fn metrics(&self) -> MinimapAnalysisMetrics {
        self.metrics.get()
    }

    pub(super) fn update_metrics<R>(&self, f: impl FnOnce(&mut MinimapAnalysisMetrics) -> R) -> R {
        let mut metrics = self.metrics.get();
        let out = f(&mut metrics);
        self.metrics.set(metrics);
        out
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct MinimapProjectionMeta {
    pub(super) maps_built: u64,
    pub(super) marker_generation: MarkerGeneration,
    pub(super) search_generation: SearchGeneration,
    pub(super) availability: MinimapAvailability,
}

#[derive(Default)]
pub(super) struct MinimapMarkerSurface {
    pub(super) strip: Option<gtk4::DrawingArea>,
    pub(super) bins: Option<MinimapMarkerBins>,
}

#[derive(Default)]
pub(super) struct MinimapProjection {
    pub(super) map_signals: SignalBag,
    pub(super) meta: Cell<MinimapProjectionMeta>,
    pub(super) retired_maps: RefCell<Vec<glib::WeakRef<sourceview5::Map>>>,
    pub(super) markers: RefCell<MinimapMarkerSurface>,
    pub(super) watched_search_context: RefCell<Option<glib::WeakRef<sourceview5::SearchContext>>>,
    pub(super) search_signals: SignalBag,
}

impl MinimapProjection {
    pub(super) fn meta(&self) -> MinimapProjectionMeta {
        self.meta.get()
    }

    pub(super) fn update_meta<R>(&self, f: impl FnOnce(&mut MinimapProjectionMeta) -> R) -> R {
        let mut meta = self.meta.get();
        let out = f(&mut meta);
        self.meta.set(meta);
        out
    }
}

#[derive(Default)]
pub(super) struct MinimapRefresh {
    pub(super) debounce: Debounce,
    pub(super) pending: Cell<bool>,
    pub(super) reduced_feedback_shown: Cell<bool>,
}

#[derive(Default)]
pub(super) struct MinimapReflow {
    pub(super) settle: SettleBurst,
    pub(super) reveal_pending: Cell<bool>,
}

/// Minimap widgets, marker state, and signal lifetimes for one editor tab.
#[derive(Default)]
pub struct MinimapState {
    pub source_map: RefCell<Option<sourceview5::Map>>,
    pub(super) projection: MinimapProjection,
    pub(super) modified: MinimapModifiedTracking,
    pub(super) analysis: MinimapAnalysis,
    pub(super) refresh: MinimapRefresh,
    /// Reusable render-hold owner for frozen minimap pixels during width reflow.
    pub render_hold: RefCell<Option<RenderHoldOverlay>>,
    pub(super) viewport: super::viewport_execution::ViewportIndicatorRuntime,
    pub(super) reflow: MinimapReflow,
    /// Prevents programmatic loads and evictions from being recorded as user edits.
    pub tracking_suspended: Cell<bool>,
    pub(super) buffer_signals: SignalBag,
}

impl MinimapState {
    pub(crate) fn dispose(&self) {
        let _ = self.refresh.debounce.invalidate();
        let _ = self.reflow.settle.clear();
        self.refresh.pending.set(false);
        self.reflow.reveal_pending.set(false);
        self.buffer_signals.clear();
        self.projection.map_signals.clear();
        self.source_map.take();
        *self.projection.markers.borrow_mut() = MinimapMarkerSurface::default();
        self.render_hold.take();
        self.viewport.dispose();
        self.projection.search_signals.clear();
    }
}

impl LushtextEditorPage {
    /// Report the current minimap availability for this editor page.
    #[must_use]
    pub(super) fn minimap_availability_state(&self) -> MinimapAvailability {
        self.imp().minimap.projection.meta().availability
    }

    /// Whether the minimap is currently visible for this editor page.
    #[must_use]
    pub fn is_minimap_visible(&self) -> bool {
        self.minimap_availability_state() == MinimapAvailability::Visible
    }

    /// Main-thread readiness query for queued minimap work.
    ///
    /// This reads GTK/GSettings state only; it returns false for hidden or
    /// unavailable minimap refreshes so invisible source-map work does not block
    /// Automation1 idle or visual-geometry waits.
    pub(super) fn minimap_refresh_readiness_block(&self) -> bool {
        let imp = self.imp();
        if !self.minimap_work_pending() {
            return false;
        }

        self.is_minimap_visible()
            || (imp.settings.boolean(keys::SHOW_MINIMAP)
                && !self.focus_mode_suppresses_minimap()
                && !self.is_evicted()
                && self.document_scale().minimap_allowed)
    }

    /// Report whether queued minimap work is still pending.
    ///
    /// This covers the debounced marker refresh, a pending width-reflow
    /// settle/reveal repair, search bins waiting for a scan to complete, and a
    /// swapped-out modified tag still retiring, so visual proof captures and
    /// idle waits cannot race a frozen or not-yet-repaired native slider or
    /// markers that are not settled yet.
    pub(super) fn minimap_work_outstanding(&self) -> bool {
        let minimap = &self.imp().minimap;
        let analysis_active = matches!(
            *minimap.analysis.run.borrow(),
            MinimapAnalysisRun::Active {
                session: Some(_),
                ..
            }
        );
        minimap.refresh.pending.get()
            || analysis_active
            || minimap.reflow.settle.pending()
            || minimap.reflow.reveal_pending.get()
            || minimap.viewport.work_pending()
            || self.modified_tag_retirement_pending()
            || (minimap.source_map.borrow().is_some() && self.search_scan_pending())
    }

    pub(super) fn ensure_minimap_analysis(&self, request: MinimapAnalysisRequest) {
        if !request.required() {
            self.cancel_minimap_analysis(
                super::retirement::MinimapCacheDisposition::Retain,
                super::retirement::MinimapMarkersDisposition::Keep,
            );
            return;
        }

        let imp = self.imp();
        let analysis = &imp.minimap.analysis;
        let current_generation = analysis.metrics().generation;
        let cache_satisfies = analysis.cache.borrow().as_ref().is_some_and(|cache| {
            cache.generation == current_generation
                && (!request.long_line_markers || cache.markers_collected)
        });
        if cache_satisfies {
            self.cancel_minimap_analysis(
                super::retirement::MinimapCacheDisposition::Retain,
                super::retirement::MinimapMarkersDisposition::Keep,
            );
            return;
        }

        let active_matches = matches!(
            &*analysis.run.borrow(),
            MinimapAnalysisRun::Active {
                session: Some(session),
                ..
            } if session.request == request
        );
        if active_matches {
            return;
        }
        self.cancel_minimap_analysis(
            super::retirement::MinimapCacheDisposition::Retain,
            super::retirement::MinimapMarkersDisposition::Keep,
        );

        // Reserve a fresh generation: cancellation above already advanced it, so
        // read it again rather than incrementing the stale value read on entry.
        let (generation, lifetime) = analysis.update_metrics(|metrics| {
            let generation = metrics.generation.next();
            metrics.generation = generation;
            (generation, metrics.lifetime)
        });
        let buffer = self.buffer();
        let cursor_mark = buffer.create_mark(None, &buffer.start_iter(), true);
        let policy = MinimapAnalysisPolicy::PRODUCTION;
        let session = MinimapAnalysisSession {
            generation,
            lifetime,
            request,
            buffer,
            cursor_mark,
            accumulator: MinimapAnalysisAccumulator::new(policy, request.long_line_markers),
        };
        let editor_weak = self.downgrade();
        let source_id = glib::idle_add_local(move || {
            let Some(editor) = editor_weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            editor.run_minimap_analysis_slice(generation, lifetime)
        });
        *analysis.run.borrow_mut() = MinimapAnalysisRun::Active {
            session: Some(session),
            source_id: Some(source_id),
        };
    }
}

/// Availability comes from the document scale alone, known from the worker
/// profile before any map is attached; the wrapped-layout analysis feeds
/// markers only.
pub(super) fn current_availability(editor: &LushtextEditorPage) -> MinimapAvailability {
    cheap_minimap_availability(editor)
}

pub(super) fn cheap_minimap_availability(editor: &LushtextEditorPage) -> MinimapAvailability {
    let focus_suppressed = editor.focus_mode_suppresses_minimap();
    let preference_enabled = editor.imp().settings.boolean(keys::SHOW_MINIMAP);
    let evicted = editor.is_evicted();
    let scale_allows_minimap = editor.document_scale().minimap_allowed;
    minimap_availability_for_policy(MinimapAvailabilityPolicy {
        focus_suppressed,
        preference_enabled,
        evicted,
        scale_allows_minimap,
    })
}

pub(super) fn minimap_analysis_request(editor: &LushtextEditorPage) -> MinimapAnalysisRequest {
    MinimapAnalysisRequest {
        wrapped_layout: wrapped_layout_analysis_required(editor),
        long_line_markers: editor
            .imp()
            .settings
            .boolean(keys::MINIMAP_LONG_LINE_MARKERS_VISIBLE),
    }
}

pub(super) fn wrapped_layout_analysis_required(editor: &LushtextEditorPage) -> bool {
    wrapped_layout_analysis_required_for_bytes(
        editor.source_view().wrap_mode() != gtk4::WrapMode::None,
        lushtext_model::values::Bytes::from_bytes(editor.estimated_live_buffer_bytes()),
    )
}
