# Proposal

## Why

After fixing minimap font isolation and zoom typography in `harden-zoom-minimap-and-glyph-rendering`, zooming an open document (`Ctrl++`, `Ctrl+-`, `Ctrl+Scroll`, or pinch) still causes visible **flicker and abrupt multi-step resizing** in the minimap viewport box ("caixa/efeito que mostra qual seção do arquivo está sendo exibida no editor").

Measured and code-verified baseline on `main` (`8dc1f69d`, reproduced on installed `dev.cominotti.lushtext`):

1. **Out-of-phase A106 bottom-margin resync across frames:** On a zoom step, `ui/font_zoom.rs::swap()` switches `source_view`'s CSS class synchronously on frame 1 while `source_map.bottom_margin` still holds the *previous* zoom level's scaled margin. `ui/window/zoom/execution.rs::schedule_active_editor_geometry_resync_after_zoom()` waits for `clock.connect_after_paint` -> `idle_add_local_once` -> `sync_minimap_view_geometry()`, applying the new `bottom-margin` + `source_map.queue_allocate()` one or two frames later so frame 1 paints at the old scale and frame 2 jumps.
2. **Asynchronous `GtkTextView` height revalidation jitter:** `source_view.queue_allocate()` invalidates wrapped line heights in `GtkTextBTree` and revalidates asynchronously over 1–3 frames, oscillating `vadj.upper` and `source_view.iter_location(&end_iter)`. `GtkSourceMap`'s ratio-based native slider (`top = editor_visible_y / editor_doc_height * map_doc_height`) repaints immediately from those transient heights, and then jumps a third time ~80 ms later when `vadj.connect_changed` -> `arm_minimap_refresh()` re-runs `sync_projection_geometry()`.
3. **Dense-document paced restyle collapse:** On dense documents (`restyle.rs::prepare_paced_restyle`), hiding paragraphs outside `V_SLICE` temporarily collapses `GtkSourceMap`'s shared buffer layout until `finish_restyle_geometry_resync()` completes across `G_PRIORITY_LOW` slices.
4. **Abrupt step-grid native slider transitions:** Upstream `GtkSourceMapSlider` snaps in whole integer pixels without interpolation across zoom steps (`10%` grid).

Separately, as a pre-existing blocker discovered during local reinstall verification (`.agents/rules/preexisting-blockers.md`), `scripts/flatpak-tasks.sh::run_flatpak_deps()` dropped `--install-deps-only` in commit `962772e0`, causing `invowk cmd flatpak deps` and `invowk cmd flatpak install` to invoke a full `flatpak-builder` app build over unrelated workspace trees instead of installing SDK runtime dependencies only.

## What Changes

- **Camada A — Synchronous predictive A106 rescaling and zoom settle coalescing:**
  - Predictively rescale non-zero `source_map.bottom_margin` synchronously upon zoom swap (`predict_scaled_source_map_bottom_margin` from `(old_zoom, new_zoom)` using checked whole-pixel integer arithmetic, preserving `0 -> 0` and skipping `±1 px` churn via `should_apply_bottom_margin_update`) so `GtkSourceMap` scroll bounds never lag behind by one frame.
  - Coalesce heavy post-zoom `sync_projection_geometry()` (`force_source_map_top_layout` + exact `iter_location` A106 sync) behind a short `SettleBurst` (`MINIMAP_ZOOM_SETTLE_DEBOUNCE_MS = 120`), deferring mid-burst `overscroll.rs` / `run_minimap_refresh()` syncs cleanly while never touching background tabs.
- **Camada B1 — Overlay-painted smooth viewport indicator over transparent native slider:**
  - Keep `GtkSourceMap` text/syntax rendering, marker strip binning, and pointer click/drag scrubbing intact, while styling `.minimap-view slider` ink transparent (`background-color: transparent; border: 1px solid transparent; box-shadow: none;` preserving slider allocation geometry, `-13px` outset, and hover/drag hit-testing — pinned as GTK axiom **A141**).
  - Paint the viewport highlight rectangle (`1 px` disjoint neutral border bars + translucent interior fill matching `native-minimap-viewport-top-edge-row` in light and dark themes) in a dedicated non-targetable (`can-target = false`, `measure-overlay = false`) overlay `DrawingArea` (`viewport_indicator`) stacked inside `minimap_overlay` **above `RenderHoldOverlay` and below `marker_strip`**.
  - Project the target indicator band directly from visible editor lines onto `GtkSourceMap`'s fixed `2.33px/5px` layout with exact integer sub-line offset/fraction arithmetic (immune to `GtkTextBTree` `end_iter` height oscillations).
  - Track **1:1 immediately** during direct vertical scroll or minimap drag (zero scroll lag), distinguish layout-induced adjustment signals from user scroll (`A112`), **interpolate smoothly** across zoom/reflow scale changes using a division-free Q24 fixed-point cubic ease-out (`MINIMAP_VIEWPORT_ANIMATION_US = 1 << 17`, `add_tick_callback`), snap immediately when `gtk-enable-animations` is `false` or when unmapped/hidden, and hold cleanly across sidebar `RenderHoldOverlay` freezes (`reflow_execution.rs`) and dense-document `restyle_everywhere` reveals (`restyle.rs`).
- **Optimized Kani formal model & visual continuity proof:**
  - Isolate the pure integer/fixed-point viewport state machine, Q24 ease-out interpolator, sub-line projection, and predictive margin arithmetic in `crates/lushtext-model/src/document/minimap_viewport.rs` (keeping `minimap/policy.rs` within its `LEGACY_OVERSIZED_FILES` ratchet and `float_arithmetic` ceiling) with bounded-bitwidth Kani harnesses (`core-geometry-policies` PR shard + `scripts/kani-shards.py` `ORACLES` registration), `proptest!`, and mutation coverage.
  - Generalize `crates/cargo-gtk-proof/` (`model.rs`, `runner.rs`, `live.rs`, `png.rs`, `policy.rs`) + `minimap-zoom-invariants.json` so `minimap-zoom` supports animation stream capture (`viewport_position: "mid"` + bottom-edge detection) verifying monotonic zoom transitions without mid-zoom flicker/drops in light and dark themes.
- **Bundle pre-existing Flatpak `deps` fix:**
  - Retain `--install-deps-only` in `scripts/flatpak-tasks.sh::run_flatpak_deps()` with a `repo`-suite static policy guard in `scripts/check-policy.sh`.

## Non-goals

- Replacing `GtkSourceMap` text/syntax rendering or reimplementing minimap pointer-drag event handling outside `GtkSourceMap`.
- Animating or smoothing normal vertical editor scrolling or minimap pointer dragging (scroll tracking MUST remain strictly 1:1 immediate).
- Adding floating-point arithmetic to pure minimap policy/model modules or relaxing `#![deny(clippy::float_arithmetic, clippy::disallowed_methods)]` / `LEGACY_OVERSIZED_FILES` ceilings.
- Changing `minimap-width`, `ClipBin max-width` (`160 px`), `BuilderBlocks` CSS pixel typography, or zoom step grids (`50%–400%`, `10%` steps).

## User-visible impact

- Zooming in or out (`Ctrl++`, `Ctrl+-`, `Ctrl+Scroll`, pinch, menu controls) transitions the minimap viewport highlight seamlessly in one smooth ease-out curve (~131 ms) with zero multi-frame flicker, zero abrupt resize jumps, and no collapse during dense-document paced restyles.
- Scrolling or dragging in the minimap tracks immediately at 1:1 frame responsiveness with zero added latency; reduced-motion settings (`gtk-enable-animations = false`) snap cleanly without animating.
- Clicking or dragging anywhere on the minimap continues to scrub the editor through native `GtkSourceMap` without visual/pointer regressions.
- **Difference/trade-off compared with `main`:** Instead of upstream `GtkSourceMapSlider` snapping directly between discrete zoom sizes over asynchronous `GtkTextView` layout passes, LushText paints the viewport box in a non-targetable overlay layer synced to visible editor lines while hiding only the native slider's ink (`transparent` border/fill). Under `gtk-enable-animations = false` (or reduced motion), transitions remain instant without intermediate interpolation frames.

## Capabilities

### New Capabilities

(None — all modified behaviors extend existing project capabilities.)

### Modified Capabilities

- `editor-minimap`: Reconcile app-owned overlay viewport indicator ownership with native `GtkSourceMap` text/allocation/pointer preservation, add synchronous predictive zoom bottom-margin rescaling and coalesced zoom settle, and specify 1:1 scroll tracking, smooth zoom interpolation (respecting `gtk-enable-animations`), reflow/restyle holds, and unmap cleanup.
- `visual-geometry-invariants`: Extend `zoom-minimap-and-editor-geometry` proof coverage to verify zoom-transition visual continuity (`mid` viewport / bottom-edge anchors without flicker or mid-zoom regressions) alongside settled `native-minimap-viewport-top-edge-row` anchors in light and dark themes.
- `gtk-axiom-ledger`: Pin GTK axiom **A141** proving that transparent `.minimap-view slider` styling preserves native `GtkSourceMapSlider` allocation and pointer scrubbing while a non-targetable `GtkOverlay` sibling (`set_measure_overlay(false)`) draws without inflating `GtkOverlay` width or triggering allocation/snapshot warnings.
- `invowk-task-runner`: Require `scripts/flatpak-tasks.sh` (`invowk cmd flatpak deps`) to pass `--install-deps-only` when preparing Flatpak runtime dependencies so unrelated workspace files are not built during `deps`.

## Impact

- **Code:** `crates/gtk-axioms/` (`A141` probe + catalogue + sample), `crates/lushtext-model/src/document/{mod.rs,minimap_viewport.rs}`, `crates/lushtext-ui/src/ui/editor_page/minimap/` (`policy.rs`, `policy/kani_proofs.rs`, `mod.rs`, `admission.rs`, `projection_execution.rs`, `reflow_execution.rs`, new `viewport_execution.rs`, `watch.rs`, `retirement.rs`, `evidence.rs`), `crates/lushtext-ui/src/ui/editor_page/{imp,restyle}.rs`, `crates/lushtext-ui/src/ui/window/zoom/execution.rs`, `crates/lushtext-ui/src/ui/automation.rs`, `resources/style/style.css`, `crates/cargo-gtk-proof/` (`model.rs`, `runner.rs`, `live.rs`, `png.rs`, `policy.rs`), `scripts/visual-geometry-scenarios/minimap-zoom-invariants.json`, `scripts/kani-shards.py`, `scripts/flatpak-tasks.sh`, `scripts/check-policy.sh`, and tests (`crates/lushtext/tests/widget/{minimap_markers,zoom}.rs`).
- **Toolkit axioms:** Relies on existing **A37**, **A72**, **A81–A83**, **A86**, **A101**, **A103**, **A106**, **A112**, **A138**, **A139**, **A140**; adds **A141** verified on host, `org.gnome.Sdk//50`, `org.gnome.Sdk//51`, and `org.gnome.Sdk//master`.
- **Documentation:** `.agents/skills/gtk4-libadwaita-internals/references/gtk-axiom-ledger.md`, `crates/gtk-axioms/CHANGELOG.md`, `docs/thresholds.md`, `docs/workflow-readability-matrix.md`, `docs/next/{formal-verification,long-line-documents}.md`, `AGENTS.md`, `crates/lushtext-ui/src/ui/{editor_page,window}/AGENTS.md`.
- **Verification & Timing:** Kani (`core-geometry-policies`), unit/proptest/widget tests, `invowk cmd check gtk-axioms`, `invowk cmd check policy`, `invowk cmd kani proof-strength`, `invowk cmd smoke visual-geometry`, pre-registered `non-inferiority` timing verdict (`zoom-step`, `font-change`, `wrap-toggle`), and final `invowk cmd verify local`.
