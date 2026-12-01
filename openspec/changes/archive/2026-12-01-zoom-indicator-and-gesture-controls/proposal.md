# Proposal

## Why

LushText already supports a global `zoom-level` (`50%`–`400%` in `10%` steps, defaulting to `100%`) through `[−] [100%] [+]` controls inside the primary hamburger menu (`ui/window/zoom.rs`), keyboard shortcuts (`Ctrl++`, `Ctrl+-`, `Ctrl+0`), and the command palette, while keeping zero `GtkCssProvider` reloads per zoom step (`ui/font_zoom.rs`, ledger A86). However, there is no `Ctrl + Scroll` or two-finger touchpad pinch gesture on editor or Markdown preview surfaces, no persistent non-default zoom indicator outside the hamburger menu, no transient zoom feedback when Focus Mode hides persistent chrome, and Markdown preview prose does not scale with `zoom-level` (only embedded `.monospace` code blocks and image fallbacks do).

Reproducible baseline (`main` at `32b5456c`): running `invowk cmd run` (or widget tests `crates/lushtext/tests/widget/window.rs` and `crates/lushtext/tests/widget/font_zoom.rs`), opening a Markdown document, and pressing `Ctrl++` scales the source editor (`110%`) and embedded `.monospace` preview code blocks, while leaving `resources/ui/status-bar.blp`'s `metadata_box` showing only `LF | UTF-8` (and `EditorConfig` if active) with no zoom state visible, leaving Markdown preview prose at `100%`, leaving Focus Mode silent on zoom changes, and letting `Ctrl` + scroll wheel / touchpad pinch scroll the text or do nothing.

## What Changes

- **Keep hamburger menu controls synchronized:** Keep `[−] [100%] [+]` in `primary_menu` (`resources/ui/window.blp`) as the mouse-discoverable control, always synchronized with `zoom-level` across windows, and keep `win.zoom-in`/`win.zoom-out` action enablement synchronized with `ZOOM_MIN`/`ZOOM_MAX` (matching `action_catalog`).
- **Persistent non-default zoom indicator in the status bar:** Add a compact zoom indicator (`zoom_revealer`, `zoom_separator`, `zoom_button`) inside `LushtextStatusBar`'s `metadata_box` (`resources/ui/status-bar.blp`) that stays visible whenever at least one tab is open and `zoom-level != 100%`. Clicking the indicator resets zoom to `100%` (`win.zoom-reset`) and returns keyboard focus to the active document surface (source editor or preview-only Markdown view).
- **Ephemeral transition & linger on the status-bar indicator:** When zoom changes while the indicator is shown, briefly highlight the indicator (~400 ms) before settling back to subdued `dim-label` styling (never flashing `message_area_box`). When returning to `100%` (via click, `Ctrl+0`, menu, `Ctrl+Scroll`, or pinch), keep `100%` visible in a non-interactive linger state for ~1000 ms before collapsing smoothly; leaving `100%` again during the linger window cancels the collapse and updates in place without layout flicker.
- **Ephemeral Focus Mode zoom pill:** While Focus Mode is active (status bar and header bar suppressed), any zoom change reveals a compact, non-interactive read-only `<zoom>%` pill in the bottom-right corner of `window_overlay` (`resources/ui/window.blp`) for ~1200 ms (resetting on consecutive zoom steps, hiding on Focus Mode exit), without colliding with the top-center `Focus Mode | Leave` affordance.
- **`Ctrl + Scroll Up/Down` on editors and Markdown preview:** Install `Capture`-phase `EventControllerScroll` (omitting `KINETIC`) on `LushtextEditorPage` and `LushtextMarkdownPreview` (covering main-window editors, side-by-side/preview-only Markdown, and Notes dialog previews) so `Ctrl + Scroll` adjusts global zoom in `10%` steps without scrolling the document or nested code blocks, using a calibrated integer milli-unit accumulator for notched mice, hi-res wheels, and smooth two-finger touchpad scrolling.
- **Two-finger touchpad pinch-to-zoom (`GtkGestureZoom`):** Install `GtkGestureZoom` on `LushtextEditorPage` and `LushtextMarkdownPreview` surfaces to map pinch scale changes with deadzone and hysteresis onto the existing `10%` zoom grid (`50%`–`400%`), preserving zero CSS provider reloads.
- **Markdown preview proportional typography zoom & Focus Mode column refresh:** Extend `ui/font_zoom.rs` (`follow_preview_zoom` and `ui/font_zoom/policy.rs`) using a child-combinator rule so `.tab-content-preview-surface` scales proportional preview prose, relative `Pango` heading/alert/footnote tags, and anchored tables with `zoom-level`, without double-scaling `.monospace` code blocks or re-decoding local images, and refreshing Focus Mode readable-column margins (for both active source editors and preview-only Markdown) plus code-block widths on zoom.
- **Graduate `WFR-ZOOM` from `Surfaces With No Coordination Tier`:** Structure `crates/lushtext-ui/src/ui/window/zoom/` under the workflow readability convention (`mod.rs`, `policy.rs`, `execution.rs`, `evidence.rs`, `test_policy.rs`, `controls.rs`).

## Non-goals

- Independent per-tab or separate editor vs. Markdown preview zoom levels (`zoom-level` remains a single global GSettings key).
- Displaying a zoom indicator in `Adw.HeaderBar` or in the empty-window state when no tabs are open.
- Replacing or removing the `[−] [100%] [+]` row in `primary_menu`.
- Re-decoding or re-scaling local Markdown preview images on zoom steps (images keep their `72..=640 px` bounded decode policy).
- Extending `Ctrl + Scroll` or pinch gestures to chrome surfaces outside document content (file-tree sidebar, search panel, tab strip, open popover) or raw bookmark excerpts in the Notes browser.
- Expanding the public D-Bus automation schema or adding new exported D-Bus window actions (`win.zoom-in`, `win.zoom-out`, and `win.zoom-reset` remain the public action surface; `ZoomEvidence` stays `test-utils`-gated).
- Changing the zoom bounds (`50%`–`400%`), `10%` step grid, or GSettings key name/type.

## User-visible impact

- Users retain every existing zoom path (`primary_menu` `[−] [100%] [+]`, `Ctrl++`, `Ctrl+-`, `Ctrl+0`, command palette) with zero loss compared with `main`.
- Users gain immediate awareness of non-default zoom in the bottom status bar, one-click reset to `100%` with reassuring linger confirmation, non-intrusive bottom-right overlay zoom feedback in Focus Mode, `Ctrl + Scroll Up/Down` and two-finger pinch gestures that work uniformly across source editors and Markdown previews (including side-by-side and notes previews), and proportional scaling of rendered Markdown alongside source text.

## Capabilities

### New Capabilities

- `zoom-indicator-and-gestures`: Persistent non-default status-bar zoom indicator with click-reset and `100%` linger transition, `Ctrl + Scroll` and two-finger pinch zoom gestures across editors and Markdown previews, and proportional Markdown preview typography scaling. Purpose: *"Show non-default global zoom state persistently with one-click reset and support calibrated Ctrl+Scroll and two-finger pinch zoom across source editors and Markdown previews."*

### Modified Capabilities

- `status-bar-notifications`: Clarify that the persistent zoom indicator lives in the compact metadata cluster outside `message_area_box` notification flashes and preserves the single-row status-bar layout and ellipsized message lane at narrow widths (`640 px`).
- `focus-writing-mode`: Add the ephemeral bottom-right zoom pill shown on zoom changes while Focus Mode suppresses persistent chrome, and clarify that zoom changes recalculate readable-column margins for both Focus Mode source editors and preview-only Markdown.

## Impact

- **Code:**
  - Graduate `ui/window/zoom.rs` (currently listed under `Surfaces With No Coordination Tier` in `docs/workflow-readability-matrix.md`) into `WFR-ZOOM` role home `crates/lushtext-ui/src/ui/window/zoom/` (`mod.rs`, `policy.rs`, `execution.rs`, `evidence.rs`, `test_policy.rs`, `controls.rs`) and `ZoomState` in `ui/window/imp.rs`.
  - Extend `crates/lushtext-ui/src/ui/font_zoom.rs` and `crates/lushtext-ui/src/ui/font_zoom/policy.rs` (`follow_preview_zoom`, `.tab-content-preview-surface` child-combinator rules).
  - Update `crates/lushtext-ui/src/ui/status_bar/` (`mod.rs`, `imp.rs`), `crates/lushtext-ui/src/ui/editor_page/` (`imp.rs`, `focus_mode.rs`), `crates/lushtext-ui/src/ui/markdown_preview/` (`imp.rs`, `widgets.rs`), `crates/lushtext-ui/src/ui/window/` (`mod.rs`, `composition/execution.rs`, `documents.rs`, `editor_focus/mod.rs`, `focus_mode/`), `resources/ui/{status-bar,window,shortcuts}.blp` (plus regenerated `.ui` files via `invowk cmd blueprint generate`), and `resources/style/style.css`.
- **Toolkit reliance:**
  - Existing ledger axioms **A49** (collapsed `GtkRevealer` child visibility/accessibility), **A86** (display-provider class swap without reload), and **A117** (`ui::accessibility::announce`).
  - New axioms **A136** (CSS `> text` child-combinator preview zoom verified on GNOME 50 floor `org.gnome.Sdk//50`, GNOME 51 `org.gnome.Sdk//51`, GNOME `master`, and host: `font-size: <N>%` on `GtkTextView` + `> text` scales proportional text, relative `TextTag:scale`, and anchored `GtkLabel` table cells once without double-scaling an anchored child `GtkTextView` carrying `.monospace.<class>` (`pt`), and even descendant `text` selector leaves anchored child `GtkTextView` unscaled in GTK 4.22–4.25 while keeping `> text` defensively) and **A137** (`Capture`-phase `EventControllerScroll` `BOTH_AXES` intercepting `CONTROL_MASK` scrolls over a nested `GtkScrolledWindow` via `RemoteInput` while passing non-`Ctrl` scrolls through, verified `holds` on host and cleanly skipping in sandboxed SDK runtimes without `RemoteDesktop`).
- **Documentation:** `README.md`, `AGENTS.md`, `crates/lushtext-ui/src/ui/window/AGENTS.md`, `.agents/rules/ui.md`, `.agents/rules/workflow-convention.md` + `scripts/check-workflow-boundaries.py`, `docs/accessibility.md`, `docs/accessibility-matrix.md`, `docs/accessibility-orca-checklist.md`, `docs/workflow-readability-matrix.md` (with re-derived `WFR-ZOOM` row and `Coverage proof` counts), `docs/thresholds.md`, `.agents/skills/gtk4-libadwaita-internals/references/gtk-axiom-ledger.md`, `crates/gtk-axioms/CHANGELOG.md`, and `docs/next/` (`NEW CHANGE PROPOSED: zoom-indicator-and-gesture-controls-improvement-verdict`).
- **Proof lanes:** Unit & property tests, GTK widget & accessibility tests (`invowk cmd test widget`, `scripts/check-accessibility-policy.py --strict-current-tree`), axiom samples **A136** (GNOME 50, GNOME 51, `master`, and host) and **A137** (host `RemoteInput`), non-inferiority `scripts/measure.sh` timing verdict on zoom-step/restyle responsiveness cases, `invowk cmd check policy`, and final post-archive `invowk cmd verify local --change zoom-indicator-and-gesture-controls` (`VERIFY_RUN_SMOKES=auto` runs `smoke ui` and records `gate-trees.sh`). (`Kani: none` — no proven module touched.)
