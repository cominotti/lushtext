# Design

## Context

See [proposal.md](./proposal.md) for the reproducible baseline and root-cause breakdown.

Architectural constraints shaping the design:

- `WFR-MINIMAP` (`crates/lushtext-ui/src/ui/editor_page/minimap/`) is a per-workflow role home (`mod.rs` facade strictly `<= 370` **physical** lines — currently `370` lines per `scripts/check-workflow-boundaries.py:1358`; `policy.rs` pure whole-pixel module under `#![deny(clippy::float_arithmetic, clippy::disallowed_methods)]` with ceiling `8` and `LEGACY_OVERSIZED_FILES` production ratchet `1480`, currently `1454`; `projection_execution.rs` ratchet `1210`, currently `1194`). Because `ui/**/policy.rs` only leaves `26` lines of headroom while `crates/lushtext-model/src/document/*.rs` is pure GTK-free domain code natively included in `.cargo/mutants.toml`, `Kani`, `proptest!`, and `rust-ast-policy.toml`, new pure viewport arithmetic and state-machine logic live cleanly in `crates/lushtext-model/src/document/minimap_viewport.rs` and are re-exported into `minimap/policy.rs`.
- `minimap_overlay` (`resources/ui/editor-page.blp`) sits inside `ClipBin minimap_width_cap { max-width: 160; }` and hosts `sourceview5::Map` (`child`, `-13px` outset compensated by `MINIMAP_VIEWPORT_HORIZONTAL_OUTSET = 13` widget margins), `RenderHoldOverlay` cover picture (`minimap/watch.rs`), and `marker_strip` (`gtk4::DrawingArea`, `width = 8`, `halign = End`, `margin-end = 13`, `can_target = false`).
- `cargo-gtk-proof` detects rendered minimap viewport pixels via `native-minimap-viewport-top-edge-row` (`is_native_minimap_viewport_edge_pixel` in `crates/cargo-gtk-proof/src/png.rs`: `alpha > 0`, neutral channel spread `high - low <= 16`, RGB channel average in `72..=210`).
- `ui/theme.rs:157-164` connects `ZOOM_LEVEL` before `ui/window/zoom/execution.rs:170`, and `font_zoom::swap()` (`A37`, `A86`) only invalidates `source_view` layout asymmetrically — `GtkTextView` line heights and `vadj` changes land asynchronously on subsequent layout/paint passes (`A112`, `A140`).

## Goals / Non-Goals

**Goals:**

- Eliminate all multi-frame minimap viewport flicker and transient jump artifacts across zoom steps (`Ctrl++`/`Ctrl+-`/`Ctrl+Scroll`/pinch) and width/restyle reflows.
- Keep vertical scroll and minimap pointer scrubbing strictly 1:1 immediate (`0` added lag) while interpolating scale/height changes smoothly (~`131 ms` Q24 cubic ease-out via `add_tick_callback`) when `gtk-enable-animations` is enabled.
- Formulate all transition, projection, bottom-margin scaling, and easing logic in pure integer/fixed-point arithmetic using `lushtext_model::values` wrappers so Kani proves soundness and invariants completely inside the `core-geometry-policies` pull-request shard (`< 15.0 min`).
- Preserve native `GtkSourceMap` text/syntax layout, `-13 px` outset width contract, light/dark visual appearance, pointer click/drag scrubbing (**A141**), and restore `scripts/flatpak-tasks.sh --install-deps-only`.

**Non-Goals:**

- Replacing `GtkSourceMap` or re-implementing text overview rendering or pointer drag handling.
- Animating direct vertical scroll or minimap drag gestures.
- Raising `WHOLE_PIXEL_POLICY_MODULES["ui/editor_page/minimap/policy.rs"]` (ceiling `8`), raising `LEGACY_OVERSIZED_FILES`, or bypassing `check-workflow-boundaries.py`.

## Decisions

### D1. Camada A — Predictive synchronous A106 bottom-margin rescaling & signal-ordered zoom settle

1. **Predictive bottom-margin scaling (`crates/lushtext-model/src/document/minimap_viewport.rs`):**
   - Signature: `pub fn predict_scaled_source_map_bottom_margin(current_bottom_margin: i32, source_map_top_margin: i32, transition: ZoomScaleTransition) -> Option<i32>`, where `ZoomScaleTransition { pub old_zoom: u32, pub new_zoom: u32 }`.
   - Reject negative margins (`current_bottom_margin < 0 || source_map_top_margin < 0`) or zero zooms (`old_zoom == 0 || new_zoom == 0`) with `None`.
   - **Zero-clamp guard:** If `current_bottom_margin == 0`, return `Some(0)` directly! Why: `scaled_source_map_bottom_margin` clamps `(scaled - map_top).max(0)`, so when an open document has no EOF overscroll (`editor_bottom` small relative to `map_top`), `true_scaled <= map_top`. Reversing `(0 + map_top) * old_zoom / new_zoom - map_top` would fabricate up to `(0 + 5) * 400 / 50 - 5 = 35 px` of phantom margin on `400% -> 50%`. Returning `Some(0)` is exact for non-overscrolled documents and stays bounded `<= map_top` until `zoom_settle` computes exact heights.
   - **Checked integer arithmetic (no `saturating_mul`, no `i128`):** Compute `total = i64::from(current_bottom_margin).checked_add(i64::from(source_map_top_margin))?`, `num = total.checked_mul(i64::from(old_zoom))?`, `den = i64::from(new_zoom)`, `scaled = num.checked_add(den / 2)? / den`, and `i32::try_from((scaled - i64::from(source_map_top_margin)).max(0)).ok()`.
2. **Hysteresis gate:** `pub fn should_apply_bottom_margin_update(current: i32, next: i32) -> bool`:
   - `current != next && (current == 0 || next == 0 || (next - current).abs() > MINIMAP_BOTTOM_MARGIN_HYSTERESIS_PX)`.
   - Irreflexive (`f(x, x) == false`), symmetric (`f(a, b) == f(b, a)`), exact across `0 <-> 1`, and suppresses `±1 px` bounce when `current, next > 0`.
3. **Signal ordering (`ui/theme.rs` before `ui/window/zoom/execution.rs`) & single predictive dispatch:**
   - Because `theme.rs` triggers `font_zoom::apply()` before `window/zoom/execution.rs::on_zoom_level_changed()` runs, `ZoomState` tracks `minimap_pending_zoom: Option<u32>` (`ZoomScaleTransition` old zoom before swap). When `!font_zoom::swap_pending()`, `on_zoom_level_changed()` triggers `prepare_minimap_for_zoom_change(ZoomScaleTransition { old_zoom, new_zoom })` synchronously once; when `font_zoom::swap_pending()`, `after_swap` triggers it synchronously once upon actual CSS swap completion using the stored `old_zoom -> new_zoom`, preventing double-rescaling!
   - `prepare_minimap_for_zoom_change` calls `arm_zoom_transition()`, applies `predict_scaled_source_map_bottom_margin` once, and arms `zoom_settle: SettleBurst` (`MINIMAP_ZOOM_SETTLE_DEBOUNCE_MS = 120`) without running `force_source_map_top_layout()`.
   - **`sync_projection_geometry()` deferral:** `projection_execution.rs::sync_projection_geometry()` checks `reflow.settle.pending() || zoom_settle_pending()` before calling `sync_source_map_geometry()`. `resync_active_editor_minimap_now()` (`window/zoom/execution.rs`), `run_minimap_refresh()`, and `overscroll.rs` defer heavy geometry sync until `finish_minimap_zoom_settle()`, which runs exact `sync_projection_geometry()`, `schedule_dynamic_overscroll_update()`, and `arm_minimap_refresh()` once.
   - Detached/unmapped background tabs (`!editor.is_mapped() || !editor.view_shows_document()`) skip predictive resync and settle timers cleanly (`A81–A83`).

- *Rationale:* Eliminates frame-1 margin lag, stops double-scaling when `swap_pending()` is deferred, and prevents `overscroll.rs` / `run_minimap_refresh()` from re-running `force_source_map_top_layout()` mid-burst.
- *Alternative rejected:* Running predictive rescale blindly in both `on_zoom_level_changed` and `after_swap` (double-scales `margin * old / new`), or coalescing without predictive scaling (leaves frame 1 misaligned at EOF).

### D2. Camada B1 — Non-targetable overlay viewport indicator + transparent native slider (**A141**)

1. **CSS transparency for native slider (`resources/style/style.css`):**
   - Style `.minimap-shell textview.GtkSourceMap slider` and `.minimap-view slider` (including `:hover` / `.dragging:hover` over `libgtksourceview-5` priority-`599` rules) with `background-color: transparent; border: 1px solid transparent; border-radius: 0; box-shadow: none; margin-left: -13px; margin-right: -13px; padding-left: 13px; padding-right: 13px;`. Keep `.minimap-wide-editor-slider-offset` intact (on `< 5.22`, shifting only the invisible native slider stays A103-safe while `viewport_indicator` uses direct line projection).
   - **Axiom A141 contract:** Preserving non-zero `border: 1px` and `-13px` outset keeps `GtkSourceMapSlider` allocated (`A103`), suppresses hover/drag ink ghosting, and preserves pointer click/drag scrubbing through a `can-target = false` `DrawingArea` sibling with `set_measure_overlay(..., false)`.
2. **Widget z-order inside `minimap_overlay` (`minimap/watch.rs`, `viewport_execution.rs`):**
   - `0` (child): `source_map: sourceview5::Map` (text/syntax + click/drag input).
   - `1` (overlay): `RenderHoldOverlay::cover` (`GtkPicture`, `can-target = false`, captures `source_map` with zero slider ink).
   - `2` (overlay): `viewport_indicator: gtk4::DrawingArea` (`can-target = false`, `hexpand = true`, `vexpand = true`, `halign = Fill`, `valign = Fill`, `set_measure_overlay(&viewport_indicator, false)`).
   - `3` (overlay): `marker_strip: gtk4::DrawingArea` (`width = 8`, `halign = End`, `margin-end = 13`, `can-target = false`).

- *Alternatives rejected:* Subclassing `GtkSourceMap` in C; drawing inside `8 px` `marker_strip`; capturing the composite `minimap_overlay` in `RenderHoldOverlay`.

### D3. Whole-pixel pure model (`lushtext-model`) & Cairo disjoint rendering (`viewport_execution.rs`)

Because `crates/lushtext-model/src/document/` allows zero GTK imports and zero float arithmetic (`#![forbid(clippy::float_arithmetic, clippy::disallowed_methods)]`), the pure model lives in `crates/lushtext-model/src/document/minimap_viewport.rs` (registered as `forbid | 0` in `WHOLE_PIXEL_POLICY_MODULES`) and is re-exported by `ui/editor_page/minimap/policy.rs`:

1. **Seam value types & algebraic state (`crates/lushtext-model/src/document/minimap_viewport.rs`):**
   - `ZoomScaleTransition { pub old_zoom: u32, pub new_zoom: u32 }`
   - `ViewportReleasePolicy { pub animate_to_settled: bool }` (replaces raw `bool` seam parameters)
   - `ViewportBandPx { pub top: i32, pub height: i32 }` (`pub const fn bottom(self) -> i32`)
   - `ViewportBandInput { pub content_top_px: i32, pub content_bottom_px: i32, pub overlay_height_px: i32, pub start_line_y_px: i32, pub start_line_h_px: i32, pub start_num_px: i32, pub start_den_px: i32, pub end_line_y_px: i32, pub end_line_h_px: i32, pub end_num_px: i32, pub end_den_px: i32, pub min_height_px: i32 }`
   - `ViewportTransitionTrigger` (`DirectScroll`, `ZoomOrReflow`, `LayoutSync`)
   - `ViewportIndicatorPhase`:
     - `Uninitialized` (first layout or after retire/attach/unmap — snaps directly into `Tracking` without ever easing from `y = 0`),
     - `Tracking`,
     - `ZoomTransitionArmed { frozen: ViewportBandPx }` (armed synchronously by `prepare_minimap_for_zoom_change` *before* GTK revalidates `source_view` lines — solves the `Tracking -> Snap` race! Transitions to `Interpolating` on the first post-layout `LayoutSync` or `ZoomOrReflow` whose target differs from `frozen`),
     - `Interpolating { start: ViewportBandPx, target: ViewportBandPx, elapsed: Micros }` (uses `lushtext_model::values::Micros`, honoring `boundary_primitive_units`),
     - `Held { frozen: ViewportBandPx, pending_target: Option<ViewportBandPx>, release: ViewportReleasePolicy }` (from `RenderHoldOverlay` or dense `restyle_everywhere`; `hold()` when `Uninitialized` stays `Uninitialized`; `hold()` when `Interpolating` freezes current displayed band and preserves `pending_target`; `DirectScroll` while `Held` updates `pending_target` without mutating `frozen`, allowing explicit `DirectScroll` on early-reveal).
   - `TickControl` (`Continue`, `Stop`), `ViewportStepOutcome { pub displayed: ViewportBandPx, pub phase: ViewportIndicatorPhase, pub tick: TickControl }`.
   - `ui` runtime wrapper holds an algebraic `ViewportIndicatorRuntime` struct (no flat bool/cell bag on `MinimapState`, obeying `flat_state_bag`).

2. **Sub-line line-iter projection (`project_viewport_band_from_lines`):**
   - Clamps container bounds to `lower = content_top_px.max(0)`, `upper = content_bottom_px.min(overlay_height_px)`; rejects `overlay_height_px <= 0 || upper <= lower || min_height_px <= 0` with `None` (handles scrolled long files where `content_top_px < 0`!).
   - Adapter (`projection_execution.rs` / `viewport_execution.rs`) computes editor span consistently: `top_y = visible_rect.y()`, `bottom_y = top_y.saturating_add(visible_rect.height().max(1)).saturating_sub(1)`, passing `start_num = top_y - editor_start_y`, `start_den = editor_start_h`, `end_num = top_y.saturating_add(visible_rect.height().max(1)) - editor_end_y`, `end_den = editor_end_h`.
   - `project_viewport_band_from_lines` clamps `num` into `0..=den` when `den > 0` (else `0`) so `-top_margin` (`vadj = 0`) and EOF overscroll (`top_y > last_line_bottom`) never overshoot document edges; computes `raw_top = start_line_y_px + scale_subline_half_up(start_line_h_px, start_num_px, start_den_px)` and `raw_bottom = end_line_y_px + scale_subline_half_up(end_line_h_px, end_num_px, end_den_px)` cleanly via extracted `scale_subline_half_up` in `i64` (even when `start_iter == end_iter` inside a single wrapped line at `400%` zoom, `MINIMAP_VIEWPORT_MIN_HEIGHT_PX = 2` is enforced); clamps into `[lower, upper]` via `clamp_viewport_band_to_bounds`, returning `None` if resulting `height <= 0`.

3. **Division-free Q24 cubic ease-out (`step_viewport_indicator`) & retarget non-starvation:**
   - Constant `MINIMAP_VIEWPORT_ANIMATION_US: Micros = Micros::from_us(1 << 17)` (`131_072 µs`, power of two).
   - Pure `i64` arithmetic (zero runtime division, zero `u64 as i64` `cast_possible_wrap`):
     - For clamped `dt = elapsed.as_us().min(MINIMAP_VIEWPORT_ANIMATION_US.as_us())`:
       `t_q8 = i64::from(dt >> 9)` (`0..=256`), `u = 256 - t_q8` (`0..=256`), `ease_q24 = (1 << 24) - u * u * u` (`0..=(1 << 24)`, monotonically **non-decreasing** in `elapsed`, strictly increasing across the `256` `512 µs` Q8 buckets — ~`32` steps per `16.6 ms` frame!).
   - **Sign-magnitude symmetric half-up rounding (`round_half_up_q24`):**
     ```rust
     fn round_half_up_q24(delta: i64, ease_q24: i64) -> i64 {
         if delta >= 0 {
             (delta * ease_q24 + (1 << 23)) >> 24
         } else {
             -(((-delta) * ease_q24 + (1 << 23)) >> 24)
         }
     }
     ```
     Avoids two's-complement negative right-shift floor bias (`-1 px` jump at `t = 0` and `-1 px` overshoot at `t = 1`).
   - **Containment & height preservation proof:** Clamp both `start` and `target` to `[lower, upper]` (with `height >= eff_min = min_height.min(upper - lower)`) upon entering `Interpolating` or retargeting. Because `|r(a * e) - r(b * e)|` satisfies `bottom_e - top_e >= min(start.height, target.height) >= eff_min` identically at every $e \in [0, 1]$, `clamp_viewport_band_to_bounds` is an exact identity on every interpolated frame — no min-height expansion jump or edge reversal can occur!
   - **Non-starving retarget rule:** When `Interpolating { start, target: active, elapsed }` receives `ZoomOrReflow` / `LayoutSync` with `new_target`:
     - If `new_target == current_displayed`: snap immediately to `Tracking` (`TickControl::Stop`).
     - If `new_target == active`: keep `{ start, target: active, elapsed }` untouched so `elapsed` never resets back to `0` on repeated layout notifications!
     - Only when `new_target != active`: retarget to `Interpolating { start: clamped(current_displayed), target: clamped(new_target), elapsed: Micros::ZERO }`.
   - **Scroll vs Zoom discrimination (`watch.rs`):** Connect `source_view.vadjustment` (`value-changed`) AND `source_map.vadjustment` (`value-changed`, A101) to `viewport_execution.rs`. Emit `LayoutSync` (preserving active zoom arm/interpolation) whenever `zoom_settle_pending() || reflow.settle.pending() || restyle_pending()` or an `A112`-matched bounds adjustment is driving `value-changed`; user scroll controllers, `GtkSourceMap` drag gestures, scrollbar drags, and navigation/cursor actions trigger `DirectScroll` (which immediately snaps to `target` with zero lag and stops animation).

4. **Cairo disjoint `1 px` border drawing (`viewport_execution.rs::draw_viewport_indicator`):**
   - Read resolved foreground color `let fg = area.color();` and scale `fg.alpha()` by `0.46` (borders) and `0.14` (fill) to match CSS `alpha(@view_fg_color, ...)`.
   - Draw **four non-overlapping `1 px` edge bars** + interior fill on whole integers (`w = width.max(1)`, `(y, h) = (band.top, band.height)` for `h >= 2`):
     - Top bar: `(0, y, w, 1)`
     - Bottom bar: `(0, y + h - 1, w, 1)`
     - Left bar: `(0, y + 1, 1, h - 2)`
     - Right bar: `(w - 1, y + 1, 1, h - 2)`
     - Fill (when `w > 2 && h > 2`): `(1, y + 1, w - 2, h - 2)`
   - Zero overlapping corner pixels (`alpha` never double-blends corners down to `~74` near the detector's `72` threshold floor), guaranteeing all `13 px` gutter columns stay cleanly inside `72..=210` in both light (`~161`) and dark (`~133`) modes!

### D4. Lifecycle, `restyle.rs`, `RenderHoldOverlay`, Readiness, `evidence.rs`, and `automation.rs`

1. **`restyle.rs` integration:** `prepare_paced_restyle_around()` calls `self.hold_minimap_viewport_indicator()` (no-op if unmapped or `Uninitialized`); `finish_restyle_geometry_resync()` (`restyle.rs:308`, called from `reveal_one_range()` and `reveal_everything_now()`) calls `self.release_minimap_viewport_indicator(ViewportReleasePolicy { animate_to_settled: true })`.
2. **`reflow_execution.rs` integration:** `freeze_native_minimap_for_reflow()` holds `viewport_indicator` on `Captured | AlreadyHolding`; `drop_minimap_reflow_freeze()` / `reveal_repaired_minimap_early()` releases it cleanly.
3. **Unmap / Retire / Dispose cancellation (zero readiness hang):** Whenever `viewport_indicator` emits `unmap`, `retire_native_source_map()`, or `dispose()` runs, `.take()` and `remove()` any `TickCallbackId`, clear `zoom_settle`, set `phase = Uninitialized`, and ensure `viewport_indicator_animating == false`. Thus `minimap_work_outstanding()` (`admission.rs`) can **never** block `automation.rs:895` (`minimap_refresh_blocks_readiness()`) on hidden, unmapped, or background tabs!
4. **`minimap/evidence.rs` & `automation.rs`:**
   - Extend `MinimapEvidence` (`test-utils`) with typed scalar/Copy fields: `viewport_indicator_animating: bool`, `viewport_indicator_held: bool`, `viewport_indicator_band_px: Option<ViewportBandPx>`, `viewport_indicator_target_px: Option<ViewportBandPx>`, `viewport_indicator_ticks: u64`, `zoom_settle_pending: bool`. Compute before constructing struct literal with zero layout queries and `try_get()` safety on `dispose()`.
   - In `automation.rs` (`LEGACY_OVERSIZED_FILES` headroom `13` lines — keep call-site diff minimal by delegating rect conversion to `minimap/projection_execution.rs` or `minimap/widgets.rs`), populate reported viewport overlay bounds from the active `viewport_indicator` band when initialized so `cargo-gtk-proof` crop hints match actual rendered pixels.
   - Compact historical doc prose in `crates/lushtext-ui/src/ui/editor_page/minimap/mod.rs` so `minimap/mod.rs` stays strictly `<= 370` **physical** lines (`check-workflow-boundaries.py`) after adding `mod viewport_execution;` and facade delegates. Keep `projection_execution.rs` within `1210` production lines by putting new GTK draw/tick/sync logic in `viewport_execution.rs`.

### D5. Optimized Kani Formal Model (`core-geometry-policies`, `P1`–`P10`)

Place the `#[cfg(kani)] mod kani_proofs` inside `crates/lushtext-model/src/document/minimap_viewport.rs` and register `"lushtext-model"` `("document::minimap_viewport::kani_proofs::",)` inside `SHARDS["core-geometry-policies"].extra_packages` in `scripts/kani-shards.py`, plus register every new function and harness (`tier="ci"`) in `ORACLES["crates/lushtext-model/src/document/minimap_viewport.rs"]` (and re-export inside `minimap/policy.rs`):

- **Harnesses & `kani::cover!` non-vacuity checks (CBMC bitwidths tightly bounded cleanly inside `i64` for fast seconds-level SAT solving — zero `i128` dividers; 14 positive harnesses in `ORACLES` plus 1 `#[kani::should_panic]` negative oracle in `NOT_ORACLE_HARNESSES`):**
  1. `minimap_viewport_predict_bottom_margin_bounds_and_zero`: bounded `current_margin, map_top in 0..=4096`, `zoom in 50..=400`, plus full-`i32`/`u32` reject/overflow harness -> proves `< 0`/`0` returns `None`, `current_margin == 0 => Some(0)`, `old_zoom == new_zoom => current_margin`, anti-monotonicity (`new_zoom > old_zoom => next <= current_margin`), zero `i32` overflow/panic.
  2. `minimap_viewport_hysteresis_irreflexive_and_symmetric`: proves `f(x, x) == false`, `f(a, b) == f(b, a)`, `0 <-> 1 == true`, `|a - b| <= 1 && a > 0 && b > 0 => false`, `|a - b| > 1 => true`.
  3. `minimap_viewport_ease_q24_bounds_and_monotone`: for any `t1 <= t2`, proves `0 <= ease_q24(t1) <= ease_q24(t2) <= (1 << 24)` and `t >= (1 << 17) => ease_q24 == (1 << 24)`.
  4. `minimap_viewport_step_contained_and_height_preserved`: for valid clamped `(start, target)` in `[-2048, 2048]` within `[lower, upper]`, proves every frame stays strictly within `[lower, upper]` and keeps `height >= min_height.min(upper - lower)` with zero panic/overflow.
  5. `minimap_viewport_interpolation_monotone_two_times`: quantifies two timestamps `elapsed_1 <= elapsed_2` on the same transition -> proves `displayed(elapsed_1)` lies monotonically between `start` and `displayed(elapsed_2)`, and `displayed(elapsed_2)` between `displayed(elapsed_1)` and `target` (both `top` and `bottom`, covering positive, negative, and shrinking/growing deltas!), converging exactly at `elapsed == 1 << 17`.
  6. `minimap_viewport_direct_scroll_and_reduced_motion_snap`: proves `DirectScroll` (when not `Held`) and `!animations_enabled` (when not `Held`) always yield `displayed == target`, `Tracking`, `TickControl::Stop`.
  7. `minimap_viewport_uninitialized_and_zoom_arm_transitions`: proves `Uninitialized` enters `Tracking` directly (`never animates from y = 0`), and `ZoomTransitionArmed { frozen }` stays `ZoomTransitionArmed` on same-band `LayoutSync` and transitions to `Interpolating` when target changes.
  8. `minimap_viewport_retarget_and_hold_invariants`: proves `LayoutSync` with `new_target == active_target` does *not* reset `elapsed` (anti-starvation), `hold()` from `Interpolating` freezes `current_displayed` while retaining `pending_target`, `hold()` from `Uninitialized` stays `Uninitialized`, and `DirectScroll` while `Held` updates `pending_target` cleanly.
  9. `minimap_viewport_subline_projection_valid_and_clamped`: bounded `|coord| <= 2048`, `line_h <= 256`, `den <= 512` (fast 12-bit divider in CBMC) + full-`i32` test on `scale_subline_half_up` -> handles `den <= 0`, clamped `[0, den]`, `end < start`, zero `upper <= lower`, and exact containment inside `[content_top.max(0), content_bottom.min(overlay_height)]`.
  10. `#[kani::should_panic]` negative oracle (`broken_negative_shift_rounding_overshoots`): pins why naïve `(delta * ease_q24 - (1 << 23)) >> 24` fails at `t = 0` (`delta = -1`), proving `round_half_up_q24` cannot silently regress to broken two's-complement shift.
- **Complementary proof layers:** Add 4,000-case `proptest!` sequences in `crates/lushtext-model` `#[cfg(test)]` + exhaustive `0..=(1 << 17)` sweep unit test + 20,000-case `#[cfg(all(test, feature = "property-tests"))]` sequences; run `scripts/heavy.sh --envelope 16G -- invowk cmd kani proof-strength` and `core-geometry-policies`. Split into a dedicated PR shard only if CI runtime approaches `12.0 min`.

### D6. Thresholds, Workflow Readability & `cargo-gtk-proof` Generalization

1. **Threshold inventory (`docs/thresholds.md` + `scripts/check-threshold-kinds.py`):**
   Use valid `Kind: out: geometry` / `Kind: out: time` tags and inventoried integer/`Micros` types only:
   - `MINIMAP_VIEWPORT_MIN_HEIGHT_PX: i32 = 2` (`Kind: out: geometry`)
   - `MINIMAP_BOTTOM_MARGIN_HYSTERESIS_PX: i32 = 1` (`Kind: out: geometry`)
   - `MINIMAP_VIEWPORT_ANIMATION_US: Micros = Micros::from_us(1 << 17)` (`Kind: out: time`)
   - `MINIMAP_ZOOM_SETTLE_DEBOUNCE_MS: u64 = 120` (`Kind: out: time`, converted via `Duration::from_millis(...)` at GTK site)
2. **`cargo-gtk-proof` zoom stream proof (`model.rs`, `runner.rs`, `live.rs`, `png.rs`, `policy.rs`, `minimap-zoom-invariants.json`):**
   - Extend `live.rs` (`animation_geometry_sample` / `build_animation_report` / `evaluate_animation_frame`): add `scenario_type == "minimap-zoom"` branch classifying `transition_phase` from `zoom_settle_pending`, `viewport_indicator_animating`, or `zoom_level` step progress instead of sidebar X coordinates!
   - Enable `viewport_positions` (`"mid"`) on `minimap-zoom` in `model.rs` / `live.rs::prepare_case_before_primary_action`, AND add `native-minimap-viewport-bottom-edge-row` detector in `png.rs` so both `top` (where height changes) and `mid` (where both edges move) validate every intermediate frame monotonically against settled `before` and `after` bounds (`min(before_row, after_row) - tol <= frame_row <= max(before_row, after_row) + tol` + monotonic sequence check + zero dropped frames).
   - Register zoom animation verification under `zoom-minimap-and-editor-geometry` / `policy.rs`.
3. **Flatpak `deps` repo check (`scripts/check-policy.sh`):**
   - Place the static guard checking `flatpak-tasks.sh::run_flatpak_deps()` includes `--install-deps-only` inside the **`repo`** suite in `scripts/check-policy.sh` (so `invowk cmd check policy` runs it unconditionally even when `scripts/` is clean), with matching self-test coverage.

### D7. Responsiveness Budgets & Pre-Registered Timing Verdict Protocol

- **Timed paths touched:** `zoom-step` (CSS swap + predictive bottom margin + arming `ZoomTransitionArmed` / `zoom_settle`), active-tab `add_tick_callback` draw (~5 µs/frame *only* during active ~131 ms zoom interpolation; **0** ticks/sec when idle or tracking scroll), and coalesced `finish_minimap_zoom_settle`.
- **Pre-registered protocol (`.agents/rules/verification-runs.md`):**
  - **Verdict class:** `Verdict class: non-inferiority`.
  - **Cases measured:** `dense/2000/wrap-on`, `restyle-populated/sidebar-300`, `restyle-populated/sidebar-empty` across `zoom-step`, `font-change`, and `wrap-toggle`.
  - **Protocol:** Build via `scripts/heavy.sh -- invowk cmd smoke responsiveness-build`; run `scripts/measure.sh -- scripts/quiet-gate.py run ...` over **4 interleaved rounds** (`main -> branch -> main -> branch`) on CPUs `8–23` (`plain`), noise band `1,000 µs`.
  - **Pass bar:** Branch median `<= main + 1,000 µs` on every measured case, zero new `B_INTERACT_US` (`8_000 µs`) / `B_SETTLE_US` (`16_000 µs`) regressions, and `0` tick wakeups at rest (`viewport_indicator_ticks` delta `== 0`). Record `NEW CHANGE PROPOSED: smooth-minimap-viewport-zoom-improvement-verdict` in `docs/next/long-line-documents.md`. Zero new budget exceptions expected.

### Axiom Dependencies

- **Existing ledger axioms relied on:** **A37**, **A72**, **A81–A83**, **A86**, **A101**, **A103**, **A106**, **A112**, **A138**, **A139**, **A140**.
- **New axiom pinned:** **A141** (transparent `.minimap-view slider` with `1 px` border + `-13px` outset preserves `GtkSourceMapSlider` allocation and click/drag scrubbing, including `:hover`/`.dragging:hover`, while `can-target = false` `DrawingArea` sibling with `set_measure_overlay(false)` renders cleanly over it without changing `GtkOverlay` width across host, `org.gnome.Sdk//50`, `org.gnome.Sdk//51`, and `org.gnome.Sdk//master`).

## Risks / Trade-offs

- **Misclassifying zoom-triggered `vadjustment` signals as `DirectScroll`:** -> Mitigate using A112 (`vadj.changed` + `zoom_settle_pending()` / `restyle_pending()` / `reflow.settle.pending()` filtering in `watch.rs`) and `ZoomTransitionArmed` pre-arming, verified by widget tests interleaving scroll and zoom steps.
- **Predicting non-zero margin synchronously touching `GtkSourceMap` on `zoom-step`:** -> Mitigate via `current_bottom_margin == 0 => Some(0)`, `±1 px` hysteresis, and measuring `zoom-step` timing directly under the pre-registered `non-inferiority` gate.
- **`minimap/mod.rs` physical line budget (`370`) and `LEGACY_OVERSIZED_FILES` ratchets:** -> Mitigate by putting pure viewport logic in `crates/lushtext-model/src/document/minimap_viewport.rs`, GTK adapter logic in `minimap/viewport_execution.rs`, keeping `automation.rs` edits `< 10` lines via helper extraction, and trimming verbose doc lines in `minimap/mod.rs`.

## Migration Plan

No persisted GSettings or user data format changes (`zoom-level`, `minimap-width`, `minimap-long-line-markers-visible` unchanged). Rollback is a clean revert of the change.
