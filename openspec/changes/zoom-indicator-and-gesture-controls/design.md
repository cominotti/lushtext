# Design

## Context

See [proposal.md](./proposal.md) for motivation and baseline (`main` at `32b5456c`).

Key architectural constraints shaping the design:

- `ui/font_zoom.rs` (`WFR-FONT-ZOOM`, cross-cutting) eliminates `GtkCssProvider` reloads per zoom step (ledger A86) by pre-generating classes `lushtext-font-<g>-zoom-<z>` on the `50..=400` step-10 grid (`ui/font_zoom/policy.rs`) and swapping classes across weakly registered widgets inside `restyle_everywhere`.
- `LushtextStatusBar` (`resources/ui/status-bar.blp`) hosts `sidebar_toggle_button`, `message_area_box` (dedicated to severity-colored notification flashes), and `metadata_box` (`editorconfig_label`, `line_ending_button`, `encoding_button`), which hides when zero tabs are open (`ui/window/documents.rs`).
- `LushtextMarkdownPreview` (`resources/ui/markdown-preview.blp`) renders body prose in a `GtkTextView` (`.tab-content-preview-surface`), headings/alerts/footnotes via relative `TextTag:scale` values (`projection_execution.rs`), tables via anchored `GtkGrid`/`GtkLabel` widgets (`tables.rs`), and code blocks via anchored `GtkSourceView`s registered with `follow_editor_font_monospace` (`code_blocks.rs`).
- `ui/window/zoom.rs` is currently in `## Surfaces With No Coordination Tier` in `docs/workflow-readability-matrix.md`. Introducing timers, gesture accumulators, and observable widget state requires graduating it into a migrated workflow (`WFR-ZOOM`).

## Goals / Non-Goals

**Goals:**

- Deliver persistent non-default status-bar zoom visibility, click-reset with `100%` linger, Focus Mode bottom-right pill feedback, calibrated `Ctrl+Scroll` and two-finger pinch gestures, and proportional Markdown preview scaling without introducing CSS provider reloads or regressions on timed paths.
- Keep all policy decisions integer-only (`#![forbid(clippy::float_arithmetic, clippy::disallowed_methods)]`) and testable without GTK.

**Non-Goals:**

- Design boundaries mirror [proposal.md](./proposal.md) Non-goals: no independent editor vs. preview zoom, no header-bar zoom widget, no image re-decode on zoom, no D-Bus automation schema expansion, and no change to `50..=400` / step-10 bounds.

## Decisions

### D1. Status-bar zoom indicator lifecycle, focus return, action enablement, and narrow budget

Host `zoom_revealer` (`transition-type: slide_left`, `transition-duration: 160 ms`) inside `metadata_box` ahead of `line_ending_button`, containing both `zoom_button` and its trailing `zoom_separator` inside a compact horizontal child box (so collapsing `zoom_revealer` hides both the button and separator cleanly with zero stray divider at `100%`). State transitions run in `ui/window/zoom/policy.rs` driven by `SupersedingTimer`s in `execution.rs`:

```text
  Hidden (100%, or no tabs open)
     |  zoom != 100% (with open tab)
     v
  Visible (!= 100%) <--- zoom changes to != 100% --- [Local highlight pulse ~400 ms]
     |  zoom == 100% (click, Ctrl+0, menu, scroll, pinch)
     v
  LingeringAtDefault (100%, insensitive, non-focusable, ~1000 ms)
     |-- timer expires or last tab closes --> Hidden (reveal-child: false; concealed once collapsed)
     +-- zoom leaves 100% before expiry   --> Visible (!= 100%, timer cancelled in place)
```

- **Tab switching vs. closing last tab:** Switching open tabs preserves `LingeringAtDefault`; closing the last tab hides `metadata_box` (`set_metadata_visible(false)`) and cancels any pending linger timer immediately.
- **Smooth collapse vs. concealment:** Entering `LingeringAtDefault` sets `zoom_button.set_sensitive(false)`, `set_can_focus(false)`, and `accessibility::set_hidden(..., true)` immediately (so screen readers and Tab traversal ignore the lingering `100%` chip). When collapse starts (`set_reveal_child(false)`), `visible` stays `true` until `!reveals_child() && !is_child_revealed()` (matching `conceal_revealed_child_while_hidden` in `ui/window/composition/execution.rs`) so the smooth transition actually animates before setting `visible: false`.
- **Action enablement & focus restoration:** Sync `SimpleAction::set_enabled` on `win.zoom-in` (`zoom < ZOOM_MAX`) and `win.zoom-out` (`zoom > ZOOM_MIN`) alongside button sensitivity (`win.zoom-reset` stays enabled, matching `action_catalog`). Clicking `zoom_button` activates `win.zoom-reset` and calls a unified `editor_focus::focus_active_document_after_action` helper that focuses `markdown_preview.text_view()` in preview-only mode or `editor.source_view()` otherwise (keeping `Ctrl+0` free not to steal focus when invoked from transient bars).
- **Narrow `640 px` + `large-text` budget:** `.status-zoom-control` uses `font-variant-numeric: tabular-nums`, compact `0 4px` padding, and `min-width: 44px` (~4–5 chars at caption scale), leaving `>= 260 px` for `message_area_box` (ellipsized) alongside `sidebar_toggle_button`, `EditorConfig`, `LF`, and `UTF-8` even at `640 px` and `400%`.

- *Rationale:* Hosting inside `metadata_box` hides empty-window chrome automatically, keeps feedback at the pointer site, avoids flashing `message_area_box`, and avoids jittering `LF | UTF-8`.
- *Alternatives rejected:*
  1. *Always visible `100%` button:* steals horizontal space at `640 px` and adds visual clutter during default editing.
  2. *Publishing `"Zoom 100%"` into `message_area_box`:* triggers the full-width blue notification flash (`status-bar-notifications`), overwrites active file/save status messages, and separates cause from feedback.
  3. *Header-bar widget:* competes with header controls at `640 px`.

### D2. Focus Mode ephemeral zoom pill in bottom-right `window_overlay`

Add `focus_mode_zoom_revealer` (`halign: end`, `valign: end`, `can-focus: false`, `can-target: false`) containing `focus_mode_zoom_label` inside `window_overlay` (`resources/ui/window.blp`), registered with `conceal_revealed_child_while_hidden` (`ui/window/composition/execution.rs`) per `.agents/rules/ui.md`. Any `zoom-level` change while Focus Mode is active reveals `<zoom>%` and arms a `SupersedingTimer` (`1200 ms`, configurable in `test_policy.rs`). Entering Focus Mode without zooming leaves it hidden (`accessible-hidden: true`); exiting Focus Mode invalidates the timer and collapses/conceals the pill immediately, handing visibility back to the status-bar indicator. In multi-window sessions, each Focus Mode window mirrors `zoom-level` changes through GSettings deterministically (even in headless tests without compositor focus).

- *Rationale:* Bottom-right placement avoids colliding with top-center `focus_mode_affordance` (`Focus Mode | Leave`), mirrors the normal-mode bottom-right status-bar home, and respects `ui.md` overlay concealment rules.
- *Alternatives rejected:*
  1. *Top-center pill inside or beside `focus_mode_affordance`:* overlaps or widens the Leave affordance.
  2. *No Focus Mode zoom feedback:* leaves users blind to the exact percentage during `Ctrl+Scroll` or pinch while chrome is hidden.

### D3. `Ctrl + Scroll Up/Down` via `Capture`-phase `EventControllerScroll` and integer milli-unit accumulator

Install `gtk4::EventControllerScroll` on `LushtextEditorPage`'s `scrolled_window` and `LushtextMarkdownPreview`'s `scrolled_window` (shared helper `zoom::controls::install_surface_zoom_gestures` called from `constructed()`, covering main-window editors, side-by-side/preview-only Markdown, and Notes dialog `LushtextMarkdownPreview` instances) with `PropagationPhase::Capture` and `EventControllerScrollFlags::BOTH_AXES` (**omitting `KINETIC`**). When `current_event_state().contains(gdk::ModifierType::CONTROL_MASK)`, the handler reads `unit()` (`Wheel` vs `Surface`) and converts finite `dy` once at the GTK boundary to `i32` milli-units (`1_000 = 1.0`, clamping non-finite to `0`) for `zoom::policy::accumulate_scroll_delta`:

- `ScrollUnit::Wheel`: threshold `1_000` milli-units (`1.0` step) -> `±10%` (covers notched wheels `±1.0` and hi-res wheels `±0.25`).
- `ScrollUnit::Surface` (two-finger touchpad scroll + `Ctrl`): threshold `32_000` milli-px (`32 px`, power-of-two threshold recorded in `docs/thresholds.md`) -> `±10%`.
- `dy < 0` steps `+10%`, `dy > 0` steps `-10%`, clamped to `50..=400`. Direction reversal, `scroll-end`, or non-`Ctrl` events reset any unspent remainder.
- Returning `glib::Propagation::Stop` on `BOTH_AXES` when `Ctrl` is held prevents both vertical scrolling and accidental horizontal panning on diagonal touchpad `Ctrl+Scroll`, and intercepts before nested `GtkScrolledWindow`s inside Markdown code blocks. Without `Ctrl`, the handler resets the accumulator and returns `Proceed`.

- *Rationale:* `Capture` phase on the surface scrollers makes `Ctrl+Scroll` uniform over nested code blocks while ignoring unrelated chrome (sidebar, search panel, tab strip). `BOTH_AXES` without `KINETIC` eliminates diagonal horizontal drift and post-fling accidental zoom. Integer milli-units keep `policy.rs` float-free.
- *Alternatives rejected:*
  1. *Fixed step per `scroll` signal:* causes touchpad smooth scroll (`Surface`) to jump directly from `100%` to `400%` in one swipe.
  2. *`VERTICAL` + `DISCRETE` only:* leaks horizontal pan on diagonal touchpad gestures and varies across libinput/Mutter device discrete synthesis.
  3. *Window-level `Capture` controller:* would hijack `Ctrl+Scroll` over unrelated sidebar/search/tab chrome.

### D4. Two-finger touchpad pinch (`GtkGestureZoom`) quantized onto the `10%` grid

Install `gtk4::GestureZoom` on `LushtextEditorPage`'s `scrolled_window` and `LushtextMarkdownPreview`'s `scrolled_window` via `install_surface_zoom_gestures` (bubble phase alongside scroll, compatible with Protected View's `Capture` `GestureClick`/`GestureDrag` on `source_view` and evicted-tab placeholders because it never blocks single-pointer edits/drags). On `begin`, capture `base_zoom`. On `scale-changed(scale)`, convert finite `scale` once at the boundary to `u32` milli-scale (`1_000 = 1.000x`, ignoring non-finite/non-positive values) and pass `(base_zoom, milli_scale, current_zoom)` to `zoom::policy::quantize_pinch_zoom`:

- Applies an initial deadzone (`±5%` / `±50` milli-scale around `1.000x`) and step hysteresis (`±2%` past adjacent `10%` midpoints) so finger jitter during two-finger scrolling never oscillates between `110%` and `120%`.
- Writes `zoom-level` only when the quantized `10%` target changes. On `end` or `cancel`, clears the active pinch session without rolling back committed steps.

- *Rationale:* Quantizing directly onto the `10%` grid guarantees every pinch step hits preloaded CSS classes in `ui/font_zoom.rs` with zero `GtkCssProvider` reloads (ledger A86).
- *Alternatives rejected:*
  1. *Writing arbitrary `1%` zoom levels (`113%`, `114%`):* every new residue modulo 10 triggers a full-tree CSS provider load under `ui/font_zoom.rs` D1/D4 (ledger A86), stalling frames during a pinch gesture.

### D5. Markdown preview proportional scaling through `ui/font_zoom.rs` & Focus Mode column refresh

Extend `ui/font_zoom.rs` (`follow_preview_zoom`) and `ui/font_zoom/policy.rs::provider_text`:

- Register `LushtextMarkdownPreview::text_view` (`tab-content-preview-surface`) with `follow_preview_zoom` in `markdown_preview/imp.rs` (covers both document preview and Notes dialog previews).
- For every `zoom` in `zoom_set(lattice)` except `zoom == 100`, `provider_text` emits using the **child combinator `>`**:
  `textview.tab-content-preview-surface.<class>, textview.tab-content-preview-surface.<class> > text { font-size: <zoom>%; }`
  Omitted at `100%` so default preview typography matches GTK's default proportional font identically.
- Using `> text` (specificity `(0, 3, 2)` targeting only the preview's direct `text` subnode) prevents the rule from matching the `text` subnode of nested anchored `GtkSourceView` code blocks (`.markdown-code-block-view`), which carry `.monospace.<class>` with an explicit `pt` size and therefore never double-scale. Headings (`H1..H6`), alert titles, footnote refs (relative `TextTag:scale`), and anchored `GtkGrid`/`GtkLabel` tables inherit the zoomed font proportionally once.
- On `zoom-level` change: `LushtextWindow` refreshes `refresh_focus_mode_readable_column()` on every active Focus Mode `LushtextEditorPage` (keeping source-editor margins and text-origin guide synchronized with the zoomed font metrics), `refresh_focus_mode_preview_column()`, and `markdown_preview.queue_code_block_width_refresh()`. Detached background tabs (`ui/editor_page/view_attachment.rs`) hold empty placeholder buffers and defer full-document layout until shown. Local images keep their `72..=640 px` bounds with zero worker re-decodes.

- *Rationale:* Reuses `ui/font_zoom.rs` class swaps (zero provider reloads, ledger A86), preserves proportional vs. monospace separation, avoids compound scaling on nested code-block `GtkSourceView`s, and keeps Focus Mode source and preview columns accurate on zoom.
- *Alternatives rejected:*
  1. *Descendant selector `textview.tab-content-preview-surface.<class> text`:* directly matches nested `GtkSourceView` `text` subnodes at higher specificity `(0,3,2)` than `.monospace.<class>` `(0,2,0)`, overriding explicit `pt` code-block sizing.
  2. *Rebuilding `TextTag` scales and re-rendering Markdown buffers on every zoom step:* triggers chunked re-projection (`WFR-MARKDOWN-PREVIEW`), misses anchored `GtkLabel` tables, and lags during `Ctrl+Scroll`/pinch.

### D6. Graduate `WFR-ZOOM` into a migrated workflow role home

Move `crates/lushtext-ui/src/ui/window/zoom.rs` (currently in `## Surfaces With No Coordination Tier` in `docs/workflow-readability-matrix.md`) to `crates/lushtext-ui/src/ui/window/zoom/`:

- `mod.rs`: narrative facade documenting ordered stages (`setup_zoom_actions`, `setup_zoom_controls`, gesture dispatch, status/Focus Mode projection) and the timer inversions/resumption points (linger collapse, highlight reset, Focus Mode pill hide).
- `policy.rs`: pure GTK-free policy with `#![forbid(clippy::float_arithmetic, clippy::disallowed_methods)]` (indicator visibility/linger state machine, highlight predicate, Focus Mode pill predicate, integer milli-unit scroll accumulator, integer milli-scale pinch quantizer, `ScrollUnit`, `ZoomIndicatorState`). Registered in `.agents/rules/workflow-convention.md` whole-pixel table and `scripts/check-workflow-boundaries.py`.
- `execution.rs`: `ZoomState` coordinator (`SupersedingTimer`s for linger, highlight, Focus Mode pill; pinch/scroll session state; `AnnouncementThrottler`).
- `evidence.rs`: `#[cfg(feature = "test-utils")]` single `ZoomEvidence` surface via `LushtextWindow::zoom_evidence()`, using `try_get()` on all template children and backed by all three driven proofs (side-effect freedom, disposal honesty, non-materialization).
- `test_policy.rs`: `#[cfg(feature = "test-utils")]` timing override (`ZoomTimingPolicy`) for fast deterministic timer-expiry widget tests.
- `controls.rs`: declared **called presentation surface** (not a role), owning hamburger menu widget wiring, `LushtextStatusBar` indicator projection, Focus Mode pill projection, and `install_surface_zoom_gestures` for `LushtextEditorPage` and `LushtextMarkdownPreview`.

- *Rationale:* Separating pure integer policy (`policy.rs`) from GTK timers/gesture runtime (`execution.rs`) and widget binding (`controls.rs`) places every transition under unit/mutation/boundary enforcement (`check workflow-boundaries`) while keeping `mod.rs` concise.
- *Alternatives rejected:*
  1. *Keeping `zoom.rs` flat and unmigrated:* mixes `SupersedingTimer`s, float gesture math, and widget mutation in one file outside `ui/**/policy.rs` mutation coverage and violates `.agents/rules/workflow-convention.md` once timers/state are added.

### D7. Accessibility, shortcuts documentation, and public contract stability

- Status-bar `zoom_button` exposes accessible label `"Zoom level"`, description `"Reset zoom to 100% (Ctrl+0)"`, and `accessible-value-text` `"<zoom>%"`. Collapsed/lingering surfaces carry `accessible-hidden: true`, `can-focus: false`, and non-interactive state; `focus_mode_zoom_label` stays non-focusable (`can-focus: false`, `can-target: false`) and `accessible-hidden: true` when hidden.
- Zoom changes emit bounded updates (e.g. `"Zoom 120%"`) through `AnnouncementThrottler` + `ui::accessibility::announce` (ledger A117), avoiding Orca flooding during continuous scroll/pinch and avoiding `GTK_A11Y=test` SIGSEGV.
- `resources/ui/shortcuts.blp` documents `Ctrl++`, `Ctrl+-`, `Ctrl+0` using `Adw.ShortcutsItem { accelerator: ...; }` under `"General"` (or a `"Zoom"` section), and documents `Ctrl + Scroll` and two-finger pinch using valid Libadwaita `Adw.ShortcutsItem` display properties supported on the GNOME 50 floor (`Adw 1.9`, e.g., descriptive `title`/`subtitle` or `shortcut-label` verified by `invowk cmd blueprint generate` and builder diagnostics rather than passing unparseable gesture strings to `accelerator`).
- Existing `win.zoom-in`, `win.zoom-out`, and `win.zoom-reset` remain the only exported zoom actions; `ZoomEvidence` stays `#[cfg(feature = "test-utils")]` with no D-Bus schema expansion.

- *Rationale:* Preserves screen-reader safety, matches `action_catalog` / `dbus-automation-spine`, and avoids invalid `gtk_accelerator_parse` strings on `Adw.ShortcutsItem`.
- *Alternatives rejected:*
  1. *Adding new D-Bus zoom snapshot fields or `Ctrl+Scroll` string in `accelerator`:* unnecessary D-Bus schema churn and `GtkBuilder` accelerator parse errors on `Adw.ShortcutsDialog`.

### D8. GTK axioms relied on and new axioms A136 & A137

- **A49:** Collapsed `GtkRevealer` keeps its child concealed (`visible: false` once collapsed via `conceal_revealed_child_while_hidden`, `accessible-hidden: true`).
- **A86:** `font_zoom.rs` swaps preloaded classes without `load_from_string` during zoom steps; extending `provider_text` with `.tab-content-preview-surface.<class>` keeps zoom steps reload-free.
- **A117:** Screen-reader announcements route through `ui::accessibility::announce`.
- **New Axiom A136 (`crates/gtk-axioms`, CSS/Pango layout, runs in all SDK runtimes):** Proved on GNOME 50 floor (GTK 4.22.2 / Adw 1.9.0), GNOME 51 shipped (GTK 4.24.1 / Adw 1.10.0), GNOME `master` (GTK 4.25.2 / Adw 1.11.0), and host: `textview.preview.<class>, textview.preview.<class> > text { font-size: 150%; }` scales `GtkTextView` body text, relative `TextTag:scale` (`2.0x`), and anchored `GtkGrid`/`GtkLabel` child widgets proportionally, while an anchored child **`GtkTextView` / `GtkSourceView`** carrying `.monospace.<class> { font-size: 16.5pt; }` computes the control `pt` size on its own `text` subnode without compound `150%` scaling. (GTK 4.22–4.25 also kept the anchored `.monospace` `GtkTextView` unscaled even under descendant `text`, while `> text` is retained defensively.)
- **New Axiom A137 (`crates/gtk-axioms`, `REMOTE_INPUT_AXIOMS` probe via `RemoteInput::scroll_vertical_discrete`, runs on host/CI and skips cleanly in SDK sandboxes):** A `Capture`-phase `EventControllerScroll` (`BOTH_AXES`) on an outer `GtkScrolledWindow` intercepts `CONTROL_MASK` scrolls (`Propagation::Stop`) over a nested child `GtkScrolledWindow` leaving both adjustments unchanged, while returning `Propagation::Proceed` without `Ctrl` scrolls the nested scroller normally.

- *Rationale:* Splitting CSS/Pango inheritance (A136) from `RemoteInput` scroll injection (A137) matches `crates/gtk-axioms`'s `REMOTE_INPUT_AXIOMS` boundary so A136 executes across every sandboxed GNOME SDK runtime while A137 verifies live compositor scroll capture on host/CI.
- *Alternatives rejected:*
  1. *Combining `RemoteInput` scroll injection into A136:* would skip CSS subnode verification inside headless SDK sandboxes that lack `org.freedesktop.portal.RemoteDesktop`.

### D9. Responsiveness budgets and timing verdict protocol

- **Timed paths touched:** Zoom steps trigger `ui/font_zoom.rs::apply` (`restyle_everywhere`), now also swapping classes on registered `.tab-content-preview-surface` widgets (one `GtkTextView` per preview pane) and updating the compact status-bar button or Focus Mode pill.
- **Budget attribution:** Under `crates/lushtext-model/src/budgets/responsiveness_budget.rs`, zoom-step interaction dispatches target `B_INTERACT_US` (`8_000 µs`) and follow-up settle dispatches target `B_SETTLE_US` (`16_000 µs`). Dense-editor text re-layout remains bounded by `scope-font-zoom-restyle` (CF) / C6's recorded `GtkTextView` Pango re-layout floor (paced by `ui/editor_page/restyle.rs`); no new CSS provider reload or Markdown buffer re-render is added.
- **Pre-registered timing protocol (`verification-runs.md`):**
  - **Verdict class:** `Verdict class: non-inferiority`.
  - **Primary metric:** Worst main-loop stall (`µs`) across the zoom-step / restyle responsiveness lane cases, built with `scripts/heavy.sh -- invowk cmd smoke responsiveness-build` and measured via `scripts/measure.sh -- scripts/quiet-gate.py run ...` (4 interleaved rounds `main -> branch -> main -> branch` on the reference CPU set).
  - **Noise band:** `1_000 µs` (matching `scope-font-zoom-restyle` D5's populated restyle parity tolerance).
  - **Pass bar:** Branch median on every touched zoom-step / restyle case is at most `main`'s median + `1_000 µs`, and no case where `main` meets `B_INTERACT_US` or `B_SETTLE_US` crosses over budget on the branch.
  - **Follow-up ledger obligation (`verification-runs.md`):** Record `NEW CHANGE PROPOSED: zoom-indicator-and-gesture-controls-improvement-verdict` in the `docs/next/` ledger for any residual improvement verdict tracking.

- *Rationale:* This change delivers UX indicator and gesture capabilities rather than a performance optimization over `main`'s already-migrated class-swap zoom engine, making `non-inferiority` the exact verdict class under `.agents/rules/verification-runs.md`.
- *Alternatives rejected:*
  1. *`Timing: none` exemption:* invalid because zoom-step restyles touch a timed responsiveness path.
  2. *`improvement-gated`:* inappropriate because adding preview class swaps and status/pill projection is not designed to beat `main`'s zoom speed.

## Risks / Trade-offs

- **Touchpad `Ctrl+Scroll` cadence across devices** -> Mitigate with `ScrollUnit`-specific integer thresholds (`Wheel` `1_000`, `Surface` `32_000`) in `policy.rs`, explicit `scroll-end`/direction-reversal reset, and `docs/thresholds.md` registration.
- **Pinch gesture fighting two-finger scroll on touchpads** -> Mitigate using GTK4's `GtkGestureZoom` recognizer plus a `±5%` deadzone and `±2%` step hysteresis in `quantize_pinch_zoom`.
- **Nested scrollers or CSS specificity leaks in Markdown preview** -> Mitigate with `PropagationPhase::Capture` + `BOTH_AXES`, `> text` child combinator, and axiom probes A136 & A137.
- **Focus stranded when clicking the status-bar indicator** -> Mitigate by explicitly restoring focus to the active editor or preview-only `text_view` on click before collapse.
- **Extra status-bar chip crowding `640 px` narrow windows** -> Mitigate by hiding at `100%`, compact `tabular-nums` sizing, and testing `640 px` + `large-text` + `EditorConfig` + `400%` + `LF` + `UTF-8`.

## Migration Plan

No persisted schema migration required: `zoom-level` remains a `uint` GSettings key (`50..=400`, default `100`). Users upgrading with an existing non-`100` `zoom-level` immediately see the persistent status-bar indicator upon opening a document. Rollback is a clean revert of the change.
