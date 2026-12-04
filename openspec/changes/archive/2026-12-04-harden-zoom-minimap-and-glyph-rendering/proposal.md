# Proposal

## Why

Global zoom in LushText currently breaks both the editor minimap and GPU-rendered editor typography, while leaving chrome labels and right-edge wrapping fragile under zoomed layouts.

Measured reproducible baseline on `main`:

1. **Minimap deformation under any non-`100%` zoom or any custom font:** `crates/lushtext-ui/src/ui/editor_page/minimap/watch.rs` registers `sourceview5::Map` with `font_zoom::follow_editor_font_monospace(&source_map)`. `ui/font_zoom.rs` installs its `GtkCssProvider` at `gtk4::STYLE_PROVIDER_PRIORITY_USER` (`800`), which overrides `.minimap-view { font-size: 1.75pt; line-height: 5px; }` in `resources/style/style.css` (`STYLE_PROVIDER_PRIORITY_APPLICATION` = `600`). Because `ui/font_zoom/policy.rs::monospace_declarations` returns `None` only when `(use-system-font = true, zoom = 100%)`, existing `100%`-zoom tests and visual proofs passed, whereas any zoom step (`50%` -> `5.5pt`, 3.1x larger; `110%` -> `12.1pt`, 6.9x larger) or any custom font at `100%` scales `BuilderBlocks` glyphs up to editor font size and inflates `GtkSourceMap::measure()` width to **646 px** at `110%` zoom (measured in live `2560x1440` capture `lushtext-zoom.png` / compositor PNG crop `x = 1674..2320`, 37% of the editor+minimap region; >1000 px at `200%`), because `minimap_overlay` only binds `minimap-width` (`64..=160 px`) to GTK4's minimum `width-request` with no upper width cap.
2. **GPU glyph atlas top-row clipping under zoom (`GskVulkanRenderer` and `GskGLRenderer` on GTK 4.24.1):** Under GTK's default `GTK_FONT_RENDERING_AUTOMATIC` on 1x displays (`CAIRO_HINT_METRICS_OFF` + `CAIRO_HINT_STYLE_SLIGHT`), `pango_font_get_glyph_extents` returns unhinted `ink_rect` (for `Adwaita Mono` `E` at `12.1pt` = `110%` of `11pt`: `y = -11.858, h = 11.858`, `ceil = 12 px`) while FreeType rasterizes a `13 px` vertically hinted bitmap. `GskGpuGlyphCache` allocates a `12 px` atlas tile and clips row `-13` (`208/255` solid top bar of `R, E, D, T, P, F, N, O, Á, Ã`, leaving only a `49/255` antialias fringe = 81% top-bar ink loss vs `257` on `GskCairoRenderer`). Reproduced via isolated headless Mutter GTK4 C probe (`glyph_probe` on Vulkan and GL) across `Adwaita Mono 11.9–12.2pt` (including `12.0pt`/`16px`), `DejaVu Sans Mono / Noto Sans Mono / JetBrains Mono 11.5pt`, and `Liberation Mono 21.5pt`; `GskCairoRenderer` does not clip, explaining why Xvfb/Cairo `scripts/editor-glyph-live-smoke.py` missed it. Setting `GtkSettings: gtk-font-rendering = GTK_FONT_RENDERING_MANUAL` and `gtk-hint-font-metrics = TRUE` yielded **0 clips** across all 5 tested monospace fonts (`7.0–24.0pt` plus `0.1pt` sweep across `11.5–13.5pt`) on Vulkan and GL (`top=257, mid=261, bot=263`).
3. **Co-occurring zoom-robustness gaps:** (a) sidebar/chrome `.monospace` labels (`search_panel/list_factory.rs` `line_num_label` and `line_content_label`, `peek_execution.rs` `path_label`) scale with document `zoom-level`, overflowing narrow sidebars at `200%–400%`; (b) main editor `formatting.rs` uses `gtk4::WrapMode::Word` instead of `gtk4::WrapMode::WordChar`, allowing unbreakable tokens/URLs to overflow past the right margin under zoom; (c) `font_zoom::swap()` changes `font-size` without queueing `queue_allocate()` on text views (`frame_validation.rs` A37 gap), and `ui/window/zoom/execution.rs` does not resynchronize minimap geometry (A106 scaled bottom margin and marker bins) or overscroll after zoomed CSS paints; (d) `cargo-gtk-proof` and live glyph smoke lack coverage for non-`100%` zoom, custom fonts, and GPU renderers.

## What Changes

- **Isolate minimap typography and bound minimap width:** Remove `follow_editor_font_monospace` from `sourceview5::Map` (`ui/editor_page/minimap/watch.rs`), forbid registering `sourceview5::Map` in `ui/font_zoom.rs`, `scripts/check-font-zoom-registration.py`, and `crates/lushtext/tests/widget/common.rs`, size `.minimap-view` in `px` in `resources/style/style.css` (immune to `text-scaling-factor`), extend `gtk-lush-widgets::ClipBin` with an optional `max-width` upper bound (`-1` uncapped default), and wrap `minimap_overlay` in a `ClipBin` bound to `minimap-width` (`64..=160 px`) while preserving the native slider's 13 px outset inside `minimap_overlay`.
- **Decouple sidebar/chrome monospace labels from document zoom:** Add an explicit unzoomed monospace registration helper in `ui/font_zoom.rs` (`apply_unzoomed_monospace`) for sidebar search-result labels and file-peek path labels so they follow custom font family/size when configured without scaling with document `zoom-level`, keeping all document surfaces zoom-following.
- **Eliminate GPU glyph atlas top-row clipping:** Configure `GtkSettings: gtk-font-rendering = Manual` and `gtk-hint-font-metrics = true` in `ui/theme.rs::load_css()`, pinned by a new GTK axiom (**A138**), and audit/update all visual-geometry anchors and HiDPI scaling behavior.
- **Prevent right-margin overflow and post-zoom layout desync:** Migrate main editor word wrap in `ui/editor_page/formatting.rs` from `WrapMode::Word` to `WrapMode::WordChar`, call `queue_allocate()` (A37) on swapped `TextView`s in `ui/font_zoom.rs::swap()`, and trigger post-paint minimap geometry/marker resync (A106) and overscroll updates in `ui/window/zoom/execution.rs` (without materializing detached background tabs).
- **Add new GTK axioms and extend visual/GPU proof gates:** Pin **A138** (GPU glyph atlas clipping under `AUTOMATIC` vs `MANUAL + gtk-hint-font-metrics=true`), **A139** (`GtkSourceMap` CSS priority/measure inflation vs px isolation + `ClipBin` `max-width`), and **A140** (post-zoom `queue_allocate` + A106 bottom-margin resync) in `crates/gtk-axioms`; extend `cargo-gtk-proof` for `zoom_levels` / custom-font visual scenarios (`minimap-zoom-invariants.json` -> `zoom-minimap-and-editor-geometry`, enforced by `crates/cargo-gtk-proof/src/policy.rs`); and add GPU-renderer multi-zoom glyph verification.

## Non-goals

- Patching GTK4 upstream inside this repository (an upstream GTK issue report for `GskGpuGlyphCache` may be drafted separately via `/upstream-reports`).
- Replacing native `GtkSourceMap` or its native viewport slider with app-drawn widgets.
- Changing zoom bounds (`50%`–`400%`), the `10%` step grid, or GSettings key names/types (`zoom-level`, `minimap-width`, `word-wrap`).
- Publishing, bumping to `0.1.0`, or graduating `gtk-lush-widgets` out of the in-tree `0.0.0` workspace posture.

## User-visible impact

- The minimap stays compact (`64–160 px`), crisp, and synchronized across all zoom levels (`50%`–`400%`), custom fonts, and desktop text-scaling factors.
- Uppercase letters, brackets, and accented glyphs no longer lose their top stroke at `110%` (`12.1pt`) or other sizes under Vulkan/GL renderers.
- Long unbreakable words and URLs wrap within the editor viewport at high zoom instead of clipping at the right edge; search results and file-peek paths stay legible inside narrow sidebars at `200%–400%`.
- **Difference/trade-off compared with `main`:** Configuring `GtkSettings: gtk-font-rendering = Manual` and `gtk-hint-font-metrics = true` switches display-wide font metrics from GTK4's `AUTOMATIC` unhinted metrics to integer-hinted metrics (matching GTK `4.0–4.14` and desktop hinting settings), and `WrapMode::WordChar` breaks long unbreakable tokens mid-word at the viewport edge instead of letting them overflow horizontally when word wrap is enabled.

## Capabilities

### New Capabilities

(None — all behaviors belong to existing capabilities.)

### Modified Capabilities

- `editor-minimap`: Require minimap typography and allocated width to stay invariant across zoom levels, custom fonts, and text-scaling factors via a hard container width cap, and resynchronize A106 geometry and markers after zoom changes.
- `editor-glyph-rendering`: Require `WrapMode::WordChar` for wrapped editor lines, exclude `GtkSourceMap` from `font_zoom` classes, separate unzoomed chrome monospace from document zoom, and eliminate GPU glyph atlas top-stroke clipping across zoom levels and fonts.
- `gtk-lush-widgets`: Extend `ClipBin` with an optional `max-width` property (`-1` uncapped default) capping reported horizontal minimum and natural sizes while preserving clipped snapshots and zero-minimum behavior.
- `visual-geometry-invariants`: Add the `zoom-minimap-and-editor-geometry` screenshot-anchor invariant covering non-`100%` zoom and custom fonts, and require it in `cargo-gtk-proof` policy for `font_zoom`, `window/zoom`, `minimap`, `theme.rs`, and `style.css` changes.

## Impact

- **Code:** `crates/gtk-axioms/` (A138, A139, A140 probes and samples), `crates/gtk-lush/widgets/` (`ClipBin::max-width`, `clip_geometry.rs`, Kani harnesses, unit/property/widget tests, example, README/CHANGELOG, `GOVERNANCE.md`), `crates/lushtext-ui/src/ui/` (`font_zoom.rs`, `font_zoom/policy.rs`, `font_zoom/policy/kani_proofs.rs`, `theme.rs`, `editor_page/{imp,formatting}.rs`, `editor_page/minimap/{mod,watch}.rs`, `window/zoom/execution.rs`, `search_panel/list_factory.rs`, `sidebar/workspace_section/peek_execution.rs`), `resources/ui/editor-page.blp` + `.ui` + `template-contract.json`, `resources/style/style.css`, `crates/cargo-gtk-proof/`, `scripts/check-font-zoom-registration.py`, `scripts/visual-geometry-scenarios/`, `scripts/editor-glyph-live-smoke.py`, `scripts/kani-shards.py`, `.cargo/mutants.toml`, and `crates/lushtext/tests/widget/`.
- **Toolkit axioms:** Relies on existing **A37**, **A81–A83**, **A86**, **A106**, **A136**; adds **A138**, **A139**, and **A140** verified across host, `org.gnome.Sdk//50`, `org.gnome.Sdk//51`, and `org.gnome.Sdk//master`.
- **Documentation & Governance:** `.agents/skills/gtk4-libadwaita-internals/references/gtk-axiom-ledger.md`, `crates/gtk-axioms/CHANGELOG.md`, `crates/gtk-lush/GOVERNANCE.md`, `docs/gtk-lush-adoption/{matrix.toml,api-review.md}`, `docs/thresholds.md`, `docs/workflow-readability-matrix.md`, `AGENTS.md`, nested `AGENTS.md` files, `.agents/rules/`, `docs/next/long-line-documents.md` (`NEW CHANGE PROPOSED: harden-zoom-minimap-and-glyph-rendering-improvement-verdict`).
- **Verification & Timing:** Kani (`widgets-geometry`, `core-geometry-policies`, `core-minimap-fit`, `core-minimap-binning`), unit/property/widget tests, `invowk cmd check gtk-lush-*`, `invowk cmd check gtk-axioms`, `invowk cmd check policy`, GPU glyph smoke across zoom levels, `invowk cmd smoke visual-geometry`, pre-registered `non-inferiority` timing verdict via `scripts/measure.sh -- scripts/quiet-gate.py`, and single final `invowk cmd verify local`.
