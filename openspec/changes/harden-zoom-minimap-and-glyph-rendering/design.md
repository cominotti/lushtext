# Design

## Context

See [proposal.md](./proposal.md) for the measured baseline and motivation.

Architectural constraints shaping the design:

- `crates/lushtext-ui/src/ui/font_zoom.rs` (`WFR-FONT-ZOOM`, cross-cutting) installs two display-wide `GtkCssProvider`s at `gtk4::STYLE_PROVIDER_PRIORITY_USER` (`800`), preloads `lushtext-font-<g>-zoom-<z>` rules per base font and mod-10 lattice (`crates/lushtext-ui/src/ui/font_zoom/policy.rs`), and swaps CSS classes on registered widgets inside `restyle_everywhere` with zero provider reloads per zoom step (ledger A86).
- `crates/lushtext-ui/src/ui/editor_page/minimap/` (`WFR-MINIMAP`) mounts a native `sourceview5::Map` and `marker_strip` inside `minimap_overlay` (`resources/ui/editor-page.blp`), protected during width reflow by `gtk_lush_widgets::RenderHoldOverlay` (`minimap/watch.rs`, `minimap/reflow_execution.rs`). `resources/style/style.css` (`STYLE_PROVIDER_PRIORITY_APPLICATION` = `600`) styles `.minimap-view` at `1.75pt` / `line-height: 5px`, and `.minimap-view slider` uses `-13px` horizontal margins compensated by `13px` widget margins on `source_map` (`MINIMAP_VIEWPORT_HORIZONTAL_OUTSET`) so the slider outset stays inside `minimap_overlay`.
- `crates/lushtext-ui/src/ui/window/zoom/` (`WFR-ZOOM`) owns zoom actions, controls, indicators, and `Ctrl+Scroll`/`GestureZoom` handlers.
- `crates/gtk-lush/widgets/` is an in-tree `0.0.0` leaf crate governed by `crates/gtk-lush/GOVERNANCE.md` (`#![forbid(unsafe_code)]`, `#![deny(missing_docs)]`, no runtime dependencies on sibling `gtk-lush-*` or LushText crates, Kani harnesses in `kani_proofs.rs`).
- `crates/gtk-axioms/` pins toolkit behavior in isolated probes (`tests/axiom_probes.rs`, `examples/sample.rs`) synchronized with `.agents/skills/gtk4-libadwaita-internals/references/gtk-axiom-ledger.md` via `invowk cmd check gtk-axioms`.
- `crates/cargo-gtk-proof/` owns the authoritative live visual-geometry runner, JSON schemas, and path-keyed proof policy (`crates/cargo-gtk-proof/src/policy.rs`).

## Goals / Non-Goals

**Goals:**

- Keep the minimap font size, `BuilderBlocks` line geometry, and allocated container width invariant across all zoom levels (`50%–400%`), custom fonts, and desktop `text-scaling-factor` changes, while preserving the native slider's 13 px horizontal outset and A106 scaled bottom-margin alignment.
- Enforce an explicit three-way classification between zoom-following document surfaces, unzoomed chrome `.monospace` surfaces, and fixed-scale surfaces (`GtkSourceMap`) across runtime code, static policy lints (`scripts/check-font-zoom-registration.py`), and widget tests.
- Eliminate GPU glyph atlas top-row clipping under Vulkan/GL across all tested monospace fonts and zoom sizes while keeping `WrapMode::WordChar` safe against right-edge overflow and closing the post-zoom A37/A106 synchronization gaps.
- Pin every new toolkit assumption in `crates/gtk-axioms/` (**A138**, **A139**, **A140**) and enforce pixel/GPU regression coverage in `cargo-gtk-proof` and live glyph smoke.

**Non-Goals:**

- Replacing native `GtkSourceMap`, re-implementing its slider, or modifying GTK4/GtkSourceView upstream sources in this workspace.
- Changing `50%–400%` zoom bounds, step-10 grid, or GSettings keys (`zoom-level`, `minimap-width`, `word-wrap`).
- Publishing or graduating `gtk-lush-widgets`.

## Decisions

### D1. Surface classification in `ui/font_zoom.rs` & `ui/font_zoom/policy.rs`, plus px-sized minimap CSS

Separate monospace/text styling into three explicit categories in `ui/font_zoom.rs` and `ui/font_zoom/policy.rs`:

1. **Zoom-following document surfaces** (`follow_editor_font`, `follow_preview_zoom`, `follow_editor_font_monospace`): main editor `source_view`, Markdown preview prose (`> text`, A136), Markdown preview embedded code blocks and image fallbacks, Notes preview, Local History preview, File Peek text body (`text_view`), and Line Inspector. These continue receiving `lushtext-font-<g>-zoom-<z>`.
2. **Unzoomed chrome `.monospace` surfaces** (`apply_unzoomed_monospace`): sidebar search-result `line_num_label` and `line_content_label` (`crates/lushtext-ui/src/ui/search_panel/list_factory.rs`) and file-peek `path_label` (`crates/lushtext-ui/src/ui/sidebar/workspace_section/peek_execution.rs`). Tracked separately in `State::chrome_widgets` (with `FontZoomEvidence::{chrome_live, chrome_swaps}`, `is_unzoomed_chrome_registered`, and `is_monospace_managed = is_registered || is_unzoomed_chrome_registered`), they receive `.monospace` and `lushtext-font-<g>-chrome` (applied immediately when registered after install), whose rule `policy::provider_text` emits ONCE per generation (outside `for zoom in zoom_set(lattice)`) via `unzoomed_chrome_declarations` when `!base.system`. Chrome widgets swap ONLY when `FontZoomGeneration` changes (`use-system-font`/`custom-font`) and remain untouched during pure `zoom-level` steps so `evidence().last_swap_widgets == evidence().live` and sidebar restyles stay zero.
3. **Fixed-scale non-zoom surfaces (`sourceview5::Map`)**: remove `font_zoom::follow_editor_font_monospace(&source_map)` from `crates/lushtext-ui/src/ui/editor_page/minimap/watch.rs` and explicitly forbid `sourceview5::Map` in:
   - `ui/font_zoom.rs` (early no-op refusal in `register_surface` / `follow_*` / `apply_unzoomed_monospace` if `widget.is::<sourceview5::Map>()` via `MonospaceCssDisposition::FixedMiniFont`, keeping debug defense-in-depth tests non-panicking),
   - `scripts/check-font-zoom-registration.py` (accepting `apply_unzoomed_monospace`, forbidding both `follow_*` and `apply_unzoomed_monospace` references inside `ui/editor_page/minimap/` or on any `source_map` identifier),
   - `crates/lushtext/tests/widget/common.rs::assert_monospace_widgets_registered` (asserting `sourceview5::Map` is never `font_zoom`-managed and carries zero `lushtext-font-*` / `lushtext-chrome-font-*` classes while respecting `libgtksourceview-5`'s native `.monospace` on `GtkSourceMap`, and accepting `font_zoom::is_monospace_managed` for `.monospace` widgets), while updating `tests/widget/font_zoom.rs::surfaces()` to separate zoomed surfaces from unzoomed chrome surfaces.

In `resources/style/style.css`, target BOTH `.minimap-shell textview.GtkSourceMap`, `.minimap-shell textview.GtkSourceMap text`, `.minimap-view`, and `.minimap-view text` (because `GtkSourceMap` installs a priority-`599` `textview, textview text { font-family: BuilderBlocks; font-size: 4px; line-height: 8px; }` provider whose child `text` rule would otherwise beat `textview`-only inheritance) with explicit `font-family: "BuilderBlocks"; font-size: 2.33px; line-height: 5px;`. Using `px` instead of `pt` makes the minimap immune to GNOME `text-scaling-factor` (`1.5x` accessibility text scale).

- *Rationale:* Removing `GtkSourceMap` from `font_zoom` restores `GtkSourceMap`'s `BuilderBlocks` font family and `style.css` sizing; `px` units decouple the overview map from `text-scaling-factor`; separating unzoomed chrome monospace stops `200%–400%` zoom from breaking narrow sidebars without violating `check-font-zoom-registration.py`.
- *Alternatives rejected:*
  1. *Adding `!important` or raising `style.css` priority above `PRIORITY_USER`:* GTK4 CSS does not support `!important` on `font-size` reliably over `PRIORITY_USER` without putting app CSS at `PRIORITY_USER`, and leaving `source_map` in `font_zoom` would still apply the editor's `font-family` instead of `BuilderBlocks`, turning minimap glyphs into giant editor letters.
  2. *Keeping search-panel/file-peek labels zoomed:* overflows 300 px sidebars at `200%–400%` zoom.

### D2. Hard horizontal upper bound on `gtk-lush-widgets::ClipBin` (`max-width`)

Extend `gtk-lush-widgets::ClipBin` (`crates/gtk-lush/widgets/src/{clip_geometry.rs, clip_bin/{mod,imp}.rs}`) with an optional `max-width` GObject property (`i32`, range `-1..=i32::MAX`, default `UNBOUNDED_MAX_WIDTH = -1` mapped to `Option<i32>` at the FFI seam):

- Pure integer geometry module `crates/gtk-lush/widgets/src/clip_geometry.rs` (unit tests, property tests, mutation-tested, Kani proofs in `kani_proofs.rs`):
  - `normalize_max_width(raw: i32) -> Option<i32>` (`None` for `< 0`, `Some(raw)` for `>= 0`).
  - `cap_horizontal_natural(natural: i32, max_width: Option<i32>) -> i32`: returns `natural.max(0)` when `None`, else `natural.max(0).min(cap)` (while `ClipBin::measure(Horizontal, ...)` always keeps reported minimum at `0`).
  - `child_vertical_for_size(for_size: i32, opposite_minimum: i32, max_width: Option<i32>) -> i32`: when `for_size >= 0`, computes `capped = match max_width { Some(cap) => for_size.min(cap), None => for_size }` and returns `capped.max(opposite_minimum)` so GTK4's `for_size >= child_min` invariant ALWAYS holds.
  - `child_allocation_width(allocated_width: i32, child_min_w: i32, max_width: Option<i32>) -> i32` and `clip_snapshot_width(allocated_width: i32, max_width: Option<i32>) -> i32`: when `max_width == Some(cap)`, allocates the child at `allocated_width.min(cap).max(child_min_w)` (zero GTK `Allocation width too small` warnings) and clips `snapshot()` to `allocated_width.max(0).min(cap)`; when `max_width == None`, preserves exact legacy behavior (`allocated_width`, clipped to `self.obj().width()`).
- GTK Lush stewardship & constitution compliance (`crates/gtk-lush/GOVERNANCE.md`): `ClipBin` stays a `0.0.0` leaf widget with zero control-flow ownership, zero new dependencies, `#![forbid(unsafe_code)]`, `#![deny(missing_docs)]`, doctest/example (`examples/clip_bin.rs`), `gtk-lush adoption-lab` + `api-advisory`, `docs/gtk-lush-adoption/{matrix.toml,api-review.md}`, widget tests in `crates/lushtext/tests/widget/gtk_lush_adoption.rs`, and Review Log updates.
- In `resources/ui/editor-page.blp` (plus regenerated `resources/ui/editor-page.ui` and `template-contract.json`): wrap `Overlay minimap_overlay` inside `$GtkLushClipBin minimap_width_cap { hexpand: false; vexpand: true; max-width: 160; }` and register `ClipBin::ensure_type()` + `sourceview5::Map::ensure_type()` inside `LushtextEditorPage::class_init` before `bind_template()`, while `ui/editor_page/formatting.rs` binds `keys::MINIMAP_WIDTH` (`64..=160 px`) to `minimap_overlay.width-request`.
  - *Empirically verified sizing contract (`minimap_measure_probe`):* Under `Manual + gtk-hint-font-metrics = true`, 80 `BuilderBlocks` `'X'` chars at `2.33px` measure `84 px` + `26 px` slider outset margins = `110 px` (`+ 1 px` border = `111 px`). Setting `minimap_width_cap.max-width = 160` (`MINIMAP_MAX_WIDTH`, always `>= 110 px` and `>= minimap-width`) gives a hard physical ceiling against zoom/theme inflation while never clipping `marker_strip` (`halign: End, margin_end: 13`) or the `13 px` horizontal slider outsets and avoiding dual-binding resize glitches. `minimap_overlay` keeps `visible: false` / `set_visible(projection_visible)` so when hidden `ClipBin::measure` sees `!child.should_layout()` and returns `(0, 0, -1, -1)`.

- *Rationale:* In GTK4, `width-request` is strictly a minimum floor, never a maximum ceiling; inside a horizontal `GtkBox`, a child with `hexpand: false` still expands to its `natural` width if `GtkSourceMap` ever measures wider (upstream change, theme rule, or scale bug). Wrapping `minimap_overlay` in `ClipBin` with `max-width` gives a structurally guaranteed physical ceiling while keeping `minimap_overlay` and `RenderHoldOverlay` wiring intact (`minimap/widgets.rs` and `minimap/evidence.rs` continue reading `minimap_overlay`).
- *Alternatives rejected:*
  1. *Setting `minimap_overlay.set_size_request(w, -1)` alone:* does not cap `natural` width in GTK4 (`GtkBox` still expands to `GtkSourceMap`'s natural width).
  2. *Putting `max-width` directly on `source_map` instead of `minimap_overlay`:* would clip the native slider's `-13px` CSS outset or decouple `RenderHoldOverlay` dimensions from the overlay box.
  3. *Creating a brand-new widget crate or widget type:* violates `gtk-lush-stewardship` ("Use Existing Primitives First" — `ClipBin` already owns zero-minimum clipping and can enforce `max-width` cleanly with backwards-compatible `-1` default).

### D3. Eliminate GPU glyph atlas top-row clipping via `GtkSettings` (`MANUAL` + `gtk-hint-font-metrics`)

In `crates/lushtext-ui/src/ui/theme.rs::load_css()` (inside `if first_install`, BEFORE `font_zoom::install(&display); apply_font(&settings);`):

- Set `gtk-font-rendering` to `gtk4::FontRendering::Manual` and `gtk-hint-font-metrics` to `true` (guarded via `find_property` so older/headless edge cases never fail).
- **Why this works (proved empirically in GTK 4.24.1 on Vulkan, GL, and Cairo):** Under `GTK_FONT_RENDERING_AUTOMATIC` (`GTK 4.16+`) at 1x scale, GTK sets `CAIRO_HINT_METRICS_OFF` while keeping `CAIRO_HINT_STYLE_SLIGHT`. Pango reports unhinted `ink_rect` (e.g., `11.858 px` -> `12 px` atlas tile), while FreeType renders a `13 px` vertically hinted bitmap, causing `GskGpuGlyphCache` (Vulkan & GL) to clip row `-13` (`81%` top-bar ink loss at `Adwaita Mono 11.9–12.2pt`, `DejaVu Sans Mono / Noto Sans Mono / JetBrains Mono 11.5pt`, `Liberation Mono 21.5pt`). With `Manual` + `gtk-hint-font-metrics = true`, Pango/Cairo report hinted metrics matching the rasterized bitmap (`13.000 px`), yielding **0 clipped glyphs** across all 5 fonts and all tested sizes (`7.0–24.0pt` + `11.5–13.5pt` at `0.1pt`) on both Vulkan and GL while preserving crisp `slight` hinting.
- **HiDPI / fractional scale & visual-anchor audit:** During implementation, verify `A138` and live rendering at `1x`, `2x`, and fractional scaling (`1.25x` / `1.5x` text scale), and run `invowk cmd smoke visual-geometry` early to check whether integer-hinted metrics shift `workspace-tree-rendered-row-anchors`'s `reference_offset_y` (`scripts/visual-geometry-scenarios/workspace-tree-reveal*.json`) or `first-frame-shell-chrome`, updating calibrated `reference_offset_y` constants in the same change if needed and documenting why. Also check `editor_glyph_live_smoke` thresholds if hinted metrics shift pixel counts cleanly.

- *Rationale:* Only display-wide `GtkSettings` controls the `PangoCairoFont` options `GskGpuGlyphCache` uses in `GTK 4.24.1`; per-widget `gtk_widget_set_font_options` and `pango_cairo_context_set_font_options` were empirically tested and proven ignored under `GTK_FONT_RENDERING_AUTOMATIC`.
- *Alternatives rejected:*
  1. *Per-widget `widget.set_font_options` / `pango_context.set_font_options`:* tested directly in C against GTK 4.24.1 Vulkan — still produced `top=49, bot=263` (`CLIP!`).
  2. *Perturbing CSS `pt` sizes to avoid `12.1pt`:* fails because `12.0pt` (`100%` of a common base font!), `11.5pt` (`DejaVu`/`Noto`/`JetBrains Mono`), and `21.5pt` (`Liberation Mono`) also clip.
  3. *Forcing `GSK_RENDERER=cairo`:* sacrifices GPU rendering performance across the whole application.

### D4. Migrate main editor word wrap to `gtk4::WrapMode::WordChar`

In `crates/lushtext-ui/src/ui/editor_page/formatting.rs::word_wrap_mode`, return `gtk4::WrapMode::WordChar` when `word-wrap` is enabled (matching Notes editor, File Peek, InfoBar, and `gtk-axioms` probes; `gtk4::WrapMode::None` when disabled, and `paragraph_wrap.rs` long-paragraph override unchanged). Update any existing unit/widget test assertions that specifically expected `WrapMode::Word` on the editor page.

- *Rationale:* Prevents long unbreakable identifiers, file paths, or URLs from overflowing past the right margin and clipping horizontally when zoom increases or the viewport narrows.
- *Alternatives rejected:*
  1. *Keeping `WrapMode::Word`:* leaves long unbreakable tokens clipping past the right edge of the editor at high zoom.

### D5. Close post-zoom A37 (`queue_allocate`) and A106 (minimap & overscroll resync) gaps

1. **A37 in `ui/font_zoom.rs::swap()`:** `frame_validation.rs` relies on `queue_allocate()` whenever line layouts invalidate so `gtk_text_view_paint` does not flush line validation inside snapshot. When `font_zoom::swap()` swaps a `lushtext-font-*` class on a `gtk4::TextView` that is **currently mapped** (`view.is::<gtk4::TextView>() && view.is_mapped()` — strictly gating on `is_mapped()`, never realized-but-unmapped/detached background views), call `view.queue_allocate()`. Also notify registered after-swap listeners when `swap()` actually completes.
2. **Post-swap / post-zoom minimap & overscroll resync in `ui/window/zoom/execution.rs`:** Trigger a coalesced resync from BOTH `on_zoom_level_changed()` (note: `theme.rs` connects `ZOOM_LEVEL` before `zoom/execution.rs`, AND off-grid/base-font swaps go through `SwapPhase::WaitingForFrame`) AND `font_zoom::register_after_swap_listener(...)` (covering `use-system-font`, `custom-font`, and desktop monospace changes too):
   - Arm `arm_minimap_refresh()` immediately so `visual-geometry-settled` stays blocked until post-swap resync completes.
   - Wait for `after-paint`, re-arming if `font_zoom::swap_pending()` is still true, then call `sync_minimap_view_geometry()` and `schedule_dynamic_overscroll_update()` ONLY on tabs where `editor.is_mapped() && editor.source_view().is_mapped() && editor.view_shows_document()`, clearing the `SignalSlot` cleanly in `ZoomState::dispose()`.
   - **Background/detached tabs (A81–A83):** Never materialize detached placeholder buffers (`view_attachment.rs`); unmapped tabs already sync when mapped (`map()` / `attach_view()`).

- *Rationale:* Zoom changes `editor_document_height` (`source_view`) while `source_map_document_height` stays constant; under GtkSourceView >= 5.22 (A106), `scaled_source_map_bottom_margin` depends on the `(editor_document_height, source_map_document_height)` ratio, so resynchronizing after the zoomed frame paints keeps the native slider and marker bins exact at EOF and mid-document.
- *Alternatives rejected:*
  1. *Syncing synchronously inside `on_zoom_level_changed` only:* `source_view.iter_location(&end_iter)` still reads pre-zoom or unvalidated line heights before the zoomed CSS frame allocates/paints.
  2. *Attaching/re-laying-out hidden tabs on zoom:* violates `defer-background-tab-layout` (A81–A83) and `B_INTERACT_US`/`B_SETTLE_US`.

### D6. New GTK Axioms A138, A139, and A140

Add three isolated probes + `sample --axiom` registrations in `crates/gtk-axioms/` and document them in `.agents/skills/gtk4-libadwaita-internals/references/gtk-axiom-ledger.md` and `crates/gtk-axioms/CHANGELOG.md`:

- **A138 (`probe_a138`, GPU glyph atlas clipping):** Presents a `GtkTextView`/`GtkLabel` rendering `"E"` in `Adwaita Mono 12.1pt` (with `GskVulkanRenderer` / `GskGLRenderer` when available, falling back/recording renderer name cleanly in headless environments, and Cairo as non-clipping control). Measures top-bar ink ratio under `FontRendering::Automatic` vs `FontRendering::Manual` + `gtk-hint-font-metrics = true`, asserting zero clipping under `Manual` + `gtk-hint-font-metrics = true` (version-qualified if a future GTK version fixes `Automatic`).
- **A139 (`probe_a139`, `GtkSourceMap` CSS priority & `ClipBin` `max-width`):** Demonstrates that `.monospace` at `STYLE_PROVIDER_PRIORITY_USER` overrides `GtkSourceMap` `STYLE_PROVIDER_PRIORITY_APPLICATION` `font-size` and inflates `measure(Horizontal)` proportionally to zoom `pt`, whereas isolating `GtkSourceMap` from `.monospace` + `px` font-size + wrapping in a `max-width`-capped container keeps measured/allocated width bounded and invariant across zoom and `text-scaling-factor`.
- **A140 (`probe_a140`, post-zoom `TextView` `queue_allocate` & A106 resync):** Verifies on a presented `GtkSourceView` + `GtkSourceMap` pair with EOF `bottom-margin` that swapping a CSS zoom class on `GtkSourceView` changes `(view_doc / map_doc)` and requires post-layout resync of `GtkSourceMap`'s scaled `bottom-margin` (A106) and `queue_allocate` (A37) for clean zero-warning frames and aligned slider bounds.

Run `A138`, `A139`, `A140` across host, `org.gnome.Sdk//50`, `org.gnome.Sdk//51`, and `org.gnome.Sdk//master`, and run `invowk cmd check gtk-axioms`.

### D7. `cargo-gtk-proof` zoom invariants and GPU glyph integrity verification

- Extend `crates/cargo-gtk-proof` (`model.rs`, `runner.rs`, `live.rs`, and all three schemas: `schemas/{visual-scenario,expanded-case,case-manifest}.schema.json`):
  - Add dedicated `scenario_type: "minimap-zoom"` (routing fixture setup to `minimap_fixture_text(case)` plus a 180-char unbreakable markdown link line for live `WordChar` wrap checking) alongside optional `zoom_levels` (default `[100]`), `target_zoom_level`, `use_system_font`, `custom_font`, and `minimap_width` fields written via `gsettings_plan` / `final_geometry`.
  - In `live.rs`, `before` captures at `100%`, primary case action steps in-session `win.zoom-in` / `win.zoom-out` to `target_zoom_level`, waits for `visual-geometry-settled` (`!font_zoom::swap_pending()` & `!minimap_refresh_blocks_readiness()`), captures `after` with required `pixel_anchor_evidence` + `final_geometry`, and verifies `after.minimap_shell.width == before.minimap_shell.width` (`0 px` zoom inflation, `<= 160 px`), `editor.width > 0`, and zero horizontal scrollbar overflow under `word-wrap = true`.
- Add `scripts/visual-geometry-scenarios/minimap-zoom-invariants.json` declaring invariant `zoom-minimap-and-editor-geometry` (covering `50%`, `110%`, `200%` system font and `110%` custom font `Adwaita Mono 13`, light/dark modes).
- Update `crates/cargo-gtk-proof/src/policy.rs`: require `zoom-minimap-and-editor-geometry` whenever changes touch `crates/lushtext-ui/src/ui/font_zoom`, `crates/lushtext-ui/src/ui/window/zoom/`, `crates/lushtext-ui/src/ui/editor_page/minimap/`, `crates/lushtext-ui/src/ui/editor_page/formatting.rs`, `crates/lushtext-ui/src/ui/theme.rs`, `crates/gtk-lush/widgets/src/clip_bin/`, `resources/ui/editor-page.{blp,ui}`, `resources/style/style.css`, or `scripts/visual-geometry-scenarios/minimap-zoom-invariants.json`. Update exact equality self-tests in `policy.rs` (`run_self_tests()` and `minimap_role_home_still_requires_both_native_minimap_invariants`) to expect the combined invariant set while keeping `first-frame-shell-chrome` and `native-minimap-animation-highlight-anchors` co-required and verified.
- Extend `scripts/editor-glyph-live-smoke.py` in-place (preserving exact CLI invocations checked by `scripts/check-end-user-smoke-workflow.py`): retain Cairo `100%` bracket check and add a GPU-renderer check (`vulkan`/`gl`) that inspects the actual runtime `GskRenderer` class name so a silent Cairo fallback records `unsupported-host` honestly instead of claiming GPU coverage.

### D8. Crate layering, value types, CQS, Two-Zone Rust, thresholds, Kani, and matrix impact

- **Crate layering & hexagonal boundaries (`rust-hex-arch`):**
  - `crates/gtk-lush/widgets`: leaf widget (`ClipBin` + `cap_horizontal_measure` pure helper + Kani harness), no runtime dependency on LushText or other `gtk-lush-*` crates.
  - `crates/lushtext-ui`: `ui/font_zoom/policy.rs` remains GTK-free; `ui/font_zoom.rs` stays cross-cutting coordination (`WFR-FONT-ZOOM`); `ui/window/zoom/` keeps `WFR-ZOOM` separation (`policy.rs` pure integer, `execution.rs` timers/resync, `controls.rs` called presentation surface).
  - No `crates/lushtext-model/` or `crates/lushtext-services/` (`services::filesystem`) changes are required; existing `FontZoomGeneration` and `Sp` value types in `lushtext_model::values` remain unchanged.
  - **Two-Zone Rust & CQS:** pure classification/CSS-generation helpers in `ui/font_zoom/policy.rs` and `cap_horizontal_measure` in `clip_bin` take scalars/slices and return values with no widget side effects; `font_zoom::evidence()` remains pure read-only query.
- **Threshold inventory (`docs/thresholds.md`):** Document `UNBOUNDED_MAX_WIDTH: i32 = -1` (`Kind: out: identifier`) and `MINIMAP_MAX_WIDTH` (`160`) with `Kind:` rustdoc lines and update `docs/thresholds.md` via `scripts/check-threshold-kinds.py`.
- **Kani scope:**
  - `widgets-geometry` shard (`crates/gtk-lush/widgets/src/clip_geometry.rs` oracle + `kani_proofs.rs`): bounds, monotonicity, `for_size >= child_min`, allocation vs snapshot cap, and `should_panic` negative oracle.
  - `core-geometry-policies` shard (`crates/lushtext-ui/src/ui/font_zoom/policy.rs` oracle + `policy/kani_proofs.rs`): pure discrete lattice/zoom-range and `monospace_surface_disposition` proofs (`ExcludedMinimap => None`, `UnzoomedChrome` zoom invariance).
  - Run `core-minimap-fit` / `core-minimap-binning` if `minimap/policy.rs` is touched, and prove proof strength (`invowk cmd kani proof-strength`) on `clip_geometry.rs` and `ui/font_zoom/policy.rs`.
- **Matrix & Governance:** Update `docs/workflow-readability-matrix.md` (`WFR-FONT-ZOOM`, `WFR-ZOOM`, `WFR-MINIMAP` production line counts and checks), `crates/gtk-lush/GOVERNANCE.md` Review Log, `docs/gtk-lush-adoption/{matrix.toml,api-review.md}`, `docs/thresholds.md`, and `AGENTS.md` / nested `AGENTS.md` / `.agents/rules/`.

### D9. Responsiveness budgets and timing verdict protocol

- **Timed paths touched:** Zoom-step interaction and settle dispatches (`ui/font_zoom.rs::apply` inside `restyle_everywhere`, `ui/window/zoom/execution.rs::on_zoom_level_changed`, and post-paint active-tab minimap/overscroll resync). Under `crates/lushtext-model/src/budgets/responsiveness_budget.rs`, interaction dispatches target `B_INTERACT_US` (`8_000 µs`) and follow-up settle dispatches target `B_SETTLE_US` (`16_000 µs`). Removing `GtkSourceMap` from `font_zoom` actually reduces work per zoom step (`source_map` no longer re-lays out `BuilderBlocks` at editor font size), while adding `queue_allocate()` on visible `TextView`s and post-paint resync on the active tab keeps work inside settle frames without materializing background tabs.
- **Pre-registered timing protocol (`.agents/rules/verification-runs.md`):**
  - **Verdict class:** `Verdict class: non-inferiority`.
  - **Primary metric:** Worst main-loop stall (`µs`) across the zoom-step and restyle responsiveness lane cases, built with `scripts/heavy.sh -- invowk cmd smoke responsiveness-build` and measured with `scripts/measure.sh -- scripts/quiet-gate.py run ...` (4 interleaved rounds `main -> branch -> main -> branch` on the reference CPU set).
  - **Noise band:** `1,000 µs` (matching `scope-font-zoom-restyle` and `zoom-indicator-and-gestures` D9).
  - **Pass bar:** Branch median on every touched zoom-step and restyle case is at most `main`'s median + `1,000 µs`, and no case where `main` meets `B_INTERACT_US` or `B_SETTLE_US` crosses over budget on the branch.
  - **Follow-up ledger obligation:** Record `NEW CHANGE PROPOSED: harden-zoom-minimap-and-glyph-rendering-improvement-verdict` in `docs/next/long-line-documents.md`.

## Risks / Trade-offs

- **Display-wide `gtk-hint-font-metrics = true` shifting sidebar row pixel offsets:** -> Mitigate by running `invowk cmd smoke visual-geometry` (including `workspace-tree-rendered-row-anchors` and `first-frame-shell-chrome`) immediately after applying `GtkSettings` in `theme.rs`, recalibrating `reference_offset_y` if hinted row height changes cleanly by 1 px, and testing at `1x`, `2x`, and `1.5x` text scale.
- **GTK4 upstream fixing `GskGpuGlyphCache` in a later minor release:** -> Mitigate by keeping **A138** version-qualified/observational in `gtk-axioms` so any future change in `GTK_FONT_RENDERING_AUTOMATIC` behavior is immediately surfaced and re-evaluated rather than silently masking regressions.
- **`ClipBin::max-width` interaction with `RenderHoldOverlay` & `minimap_overlay` margins:** -> Mitigate by capping `minimap_width_cap` (outer wrapper around `minimap_overlay`) to `minimap-width`, keeping `MINIMAP_VIEWPORT_HORIZONTAL_OUTSET = 13` margins on `source_map` inside `minimap_overlay`, and testing `RenderHoldOverlay` capture + native slider anchor alignment at `80%`, `100%`, `110%`, and `150%`.
- **Existing tests expecting `WrapMode::Word` or minimap zoom classes:** -> Mitigate by explicitly updating `crates/lushtext/tests/widget/font_zoom.rs` (turning the broken legacy-equivalence check for `minimap-view` into an explicit non-zoom invariant check) and any `WrapMode::Word` editor tests as part of the failing-first test phase.

## Migration Plan

No persisted user settings or app-data migration is required (`zoom-level`, `minimap-width`, and `word-wrap` schemas stay unchanged). Users with existing `zoom-level != 100` or custom fonts immediately see a properly sized minimap, intact GPU glyphs, and `WordChar` wrapping on launch. Rollback is a clean revert of the change.
