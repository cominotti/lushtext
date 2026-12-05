# Changelog

## Unreleased

- A141 probe and sample (`smooth-minimap-viewport-zoom`):
  - A141 (`TransparentSliderOverlayFixture`, `REMOTE_INPUT_AXIOMS`): styling `.minimap-view slider` (including `:hover` and `.dragging:hover`) with `background-color: transparent; border: 1px solid transparent;` and `-13px` outsets keeps `GtkSourceMapSlider` allocated (0 A103 warnings) while a `can-target=false`, `set_measure_overlay(false)` `DrawingArea` sibling preserves `GtkOverlay` width (`124 == 124`) and forwards `RemoteInput` click-drag scrubbing (`0 → 4231 px`).
- A138, A139, and A140 probes and samples (`harden-zoom-minimap-and-glyph-rendering`):
  - A138 (`GlyphMetricsFixture`): `FontRendering::Automatic` on 1x displays reports unhinted fractional Pango `ink_rect` (`12143` units at `Adwaita Mono 12.1pt`, clipping top rows on Vulkan/GL), whereas `FontRendering::Manual` + `gtk-hint-font-metrics = true` aligns Pango ink bounds to integer pixels (`13312` units, `255` GPU top-row ink) across GNOME 50 (`4.22.2`), GNOME 51 (`4.24.1`), and `master` (`4.25.2`).
  - A139 (`MinimapCssFixture`): `PRIORITY_USER` `.monospace` zoom rules override `GtkSourceMap`'s priority-`599` `BuilderBlocks` sizing (`98 -> 884 px`) and expand `GtkSourceMap` past `width-request`, whereas styling `.minimap-view, .minimap-view text` in `px` outside `font_zoom` stays compact and invariant across `1.5x` `gtk-xft-dpi`.
  - A140 (`MapFixture` zoom resync): zooming `GtkSourceView` (`10pt -> 20pt`) halves `scaled_bottom_margin` (A106) and requires `view.queue_allocate()` (A37) plus post-layout margin resync to keep the native slider within `3 px`.
- A136 and A137 probes and samples (`zoom-indicator-and-gesture-controls`):
  - A136 (`PreviewZoomFixture`): `textview.preview.<class>, textview.preview.<class> > text { font-size: <N>%; }` scales `GtkTextView` body text, relative `TextTag:scale`, and anchored `GtkLabel` children proportionally while an anchored child `GtkTextView` carrying `.monospace.<class> { font-size: <pt>; }` keeps its explicit `pt` size across GNOME 50 (`4.22.2`), GNOME 51 (`4.24.1`), and `master` (`4.25.2`).
  - A137 (`NestedScrollCaptureFixture`, `REMOTE_INPUT_AXIOMS` + `RemoteInput::scroll_vertical_discrete`): a `PropagationPhase::Capture` `EventControllerScroll` (`BOTH_AXES`) on an outer `GtkScrolledWindow` intercepts `CONTROL_MASK` scrolls over a nested `GtkScrolledWindow` (`Propagation::Stop`) leaving both adjustments unchanged, while passing non-`Ctrl` scrolls through (`Propagation::Proceed`).
- Relocated from `crates/gtk-lush/axioms/` to `crates/gtk-axioms/`
  (`publish = false`) as a workspace verification crate outside the GTK Lush
  family, bringing its probe runner (`tests/axiom_probes.rs`,
  `harness = false`) home with `gtk-lush-proof-harness` in `[dev-dependencies]`.
- Unified the 115 per-axiom `examples/aNN_<slug>.rs` binaries into a single
  `examples/sample.rs` binary (`--axiom A<id>`) backed by modular builders under
  `examples/sample/`.
- Updated `probe_a111` to return `Verdict::FixtureInvalid` naming the active
  renderer when `renderer != "GskCairoRenderer"` instead of vacuous `Holds`,
  and distinguished structural axioms from designated empirical-cost axioms.
- A118 probe and sample (`perf/sidebar-expansion-cap-kept-refill-and-a118`):
  on a mapped `GtkListView` over a `GtkTreeListModel`, removing bound rows
  destroys their row widgets inside `items-changed` and creates fresh ones
  for rows entering the band without reusing a removed list item, while
  removing unbound rows after or before the band destroys and creates none
  and leaves the band bound to the same items. Fixture `fixtures::a118`
  (`tree_fixture`, `TreeFixture`, `SMALL_CHILDREN`, `LARGE_CHILDREN`,
  `AFTER_ROWS`, `HEAD_REMOVALS`).
- A114 probe and sample (`slice-large-directory-collapse` R4, D20): a
  `GtkTreeListModel` keeps no row object for a node nothing references; the
  next `get_item` hands out a new object without the dead one's handlers,
  while the node keeps its expansion. Fixture `fixtures::a114`
  (`row_object_fixture`, `RowObjectFixture`, `FIRST_CHILDREN`,
  `SECOND_CHILDREN`).
- A135 probe and sample (`stop-expander-bind-time-child-scans`): `GtkTreeExpander`
  queries `GtkTreeListRow::is_expandable()` synchronously on `set_list_row`,
  rebinds, `hide-expander` changes, and row notifies other than `expanded` and
  `item` (including `notify::children` on collapse); positive answers are never
  cached, probe models are finalized before return, `set_expanded(true)` keeps
  the installed model alive as `children()`, collapse finalizes it and causes
  one fresh probe, and `None` answers are cached permanently (`node->empty`).
  Fixture `fixtures::a135` (`ExpanderTree`, `ROOT_ITEMS`, `EXPANDABLE`,
  `CHILDLESS`, `CHILD_ITEM`).
- A134 probe and sample (`tab-strip-overflow-navigation`, the widget
  runner's classification of one GTK 4.24 warning): a popover repositioned
  in the frame clock's `after-paint` of the frame that drew its first buffer,
  for 60 cycles, in a child process (`GTK_LUSH_AXIOMS_CONTROL=A134`,
  `WAYLAND_DEBUG=client`, the first probe that reads a protocol trace). The
  control is the ordered pair in the child's trace: in one paint the
  popover's feedback `discarded`, then the toplevel's feedback `presented`
  (`parse_trace`, `TraceCounts`). Version-qualified at GTK 4.24.0: at or
  above it the child prints `gdk_frame_timings_presented() called on
  discarded frame.` once (and the pair is a control); below it, nothing (the
  pair is recorded only). Holds on the host (GTK 4.24.1 / Adw 1.10.0) and
  inside `org.gnome.Sdk//51` and `//50` (4.22.2 / 1.9.0) in 52 rounds each,
  32 of them under 12 busy-loop CPU hogs; `//master` (4.25.1, with GTK
  d2595c6b) violates it, as the fix should. `PopoverFramesFixture`,
  `popover_frames_in_child`, `PopoverFramesOutcome`, `DISCARDED_FRAME_WARNING`.
- **Fix:** the A115 and A116 probes' nested control run retries its spawn
  of `GTK_LUSH_SESSION_BIN` (10 x 0.1 s) while the path is missing or busy,
  because a `cargo build` in the same checkout removes, then relinks, the
  session helper it names (`fix-headless-session-media-wait`, design D9). Any
  other spawn error is reported at once, as before.
- A132 and A133 probes and samples (`tab-strip-overflow-navigation`), over
  one shared fixture, `probes::tab_strip` (`TabStripFixture`, the
  `TabStripHost` that allocates an `AdwTabBar` a chosen width and its
  natural height, `find_tab_scroller`, `tab_widgets`, `run_for`,
  `wait_frames`). A132: the unpinned tab scroller is the template's first
  `GtkScrolledWindow` without CSS class `pinned`; an outside write of its
  hadjustment moves the tabs by the delta and holds while the tab box is
  idle, a write during the box's animation pauses it, `page-increment` is
  0.9 × `page-size`, and the right-to-left lower end shows the last tab; a
  write in the frame the box's animation finishes is recorded as
  `race_outcome` (`held` or `reverted`; it reverted on 4.22.2 and
  4.24.1). A133: `is-overflowing` notifies both ways, inside allocation; the
  unpinned tabs keep overflowing with a three-button end widget; the bar's
  height is unchanged with and without it; selecting an out-of-view page
  scrolls its tab into the page, and so does re-announcing the unchanged
  `selected-page` after the strip scrolled away from it (added in the
  review round; holds on 4.22.2 / 1.9.0 and 4.24.1 / 1.10.0). Fixtures `fixtures::a132` (`TABS`,
  `fixture`, `write_scroll_value`, `describe_adjustment`,
  `find_tab_scroller`, `overflows`) and `fixtures::a133` (`OverflowNotify`,
  `end_group`, `fixture`, `record_notifies`). Checked on the host (GTK
  4.24.1 / Adw 1.10.0) and inside `org.gnome.Sdk//50` (4.22.2 / 1.9.0) and
  `//51`.
- A127, A128 and A129 probes and samples (`stream-replace-all`): a regex
  `GtkSourceSearchContext::replace_all` expands GRegex references (`\N`,
  `\g<N>`, `\g<name>`, `\g<1>0` as group 1 then `0`) and leaves `$1`
  literal; `at-word-boundaries` finds the ASCII whole-word occurrences
  workspace search finds; GRegex compiles the passed-through Rust-`regex`
  constructs. Fixtures `fixtures::a127` (`regex_search`, `replace_all_with`,
  `DOCUMENT`, `PATTERN`, `EXPANSIONS`), `fixtures::a128`
  (`word_boundary_offsets`, `ascii_whole_word_offsets`,
  `unicode_whole_word_offsets` and the fixture texts) and `fixtures::a129`
  (`first_match`, `CONSTRUCTS`, `DOCUMENT`).
- A122 probe and sample (`fix-extend-selection-abort`): `GtkTextView`'s
  `extend-selection` returns `gboolean`, runs its class handler last and
  stops at the first TRUE, so a handler answering FALSE lets later handlers
  and GtkTextView's own run, and one answering TRUE claims the emission.
  Fixture `fixtures::a122` (`document_view`, `connect_answer`,
  `emit_word_extension`, `DOCUMENT`, `LOCATION_OFFSET`).
- A117 probe and sample (`quiet-headless-session-services`): with
  `GTK_A11Y=test`, `gtk_accessible_announce` kills the process by SIGSEGV
  (`GtkTestATContext` has no `announce` vfunc); with `GTK_A11Y=none` it
  returns. The crashing call runs in a child of the probe (the same
  executable with `GTK_LUSH_AXIOMS_CONTROL=A117`, core dumps off), exported
  as `announce_in_child` and `AnnounceOutcome` for the sample. It needs no
  session bus.
- A115 and A116 probes and samples (`quiet-headless-session-services`):
  `GTK_A11Y=test` keeps a `GtkTestATContext` with queryable accessible
  properties and activates no `org.a11y.Bus`; `ADW_DISABLE_PORTAL=1` stops
  Libadwaita activating `org.freedesktop.portal.Desktop`, which
  `GDK_DEBUG=no-portals` alone does not. Each control runs in a nested
  private session through the helper binary named by `SESSION_BIN_ENV`
  (`GTK_LUSH_SESSION_BIN`), re-running the same executable as a control
  child (`CONTROL_ENV`, `run_control_child_if_requested`, which samples and
  the probe runner call first). New `SESSION_BUS_AXIOMS`,
  `session_bus_skip_line` (`skipped (needs a session bus): <id>` in an SDK
  sandbox), `session_bus_has_name`, `A11Y_BUS_NAME` and
  `PORTAL_DESKTOP_NAME`.
- A95 (`scale-file-index`): `SLOW_SIZES` (262,144 and 1,048,576 rows) are
  measured as well when slow probes are included
  (`fixtures::a95::SLOW_SIZES`), each held to the same `get_item` ceiling;
  the pull-request lane keeps the fast 16,384 / 131,072 pair.
- A113 probe and sample (`diagnose-ci-only-reflow-guard-failure`): a
  `GtkTextView`'s aligned scroll to its first line (`scroll_to_iter` or
  `scroll_to_mark`, aligned at 0) rests the vertical value at the top margin
  plus the first character's location, never at `lower`. Fixture
  `fixtures::a113` (`document_view`, `scroll_to_first_line`, `DOCUMENT_LINES`,
  `TOP_MARGIN`).
- A112 probe and sample (`restore-main-ci`): `gtk_adjustment_configure` sets
  the value before `changed`, then emits `value-changed`; `set_value` emits
  `value-changed` alone; a `GtkTextView` scrolling to a mark moves its value
  with no `changed`; a word-wrapped `GtkTextView` whose width changes moves
  its value only through `configure` (the rewrap half, at the top and
  mid-document). Fixture `fixtures::a112` (`EmissionLog`, `Emission`,
  `moved_on_its_own`, `every_move_was_carried`, `document_view`,
  `wrapped_document_view`, `scroll_to_target`, `rewrap`).
- A108, A109, A110 and A111 probes and samples (`lighten-notes-browser-rows`):
  a label list's frame after a retext is mostly layout and grows with the
  realized rows, where a text-independent measure does not; a
  `GtkInscription` costs several labels to construct; on an unmapped list,
  removing the rows GTK never realized tears nothing down and removing
  realized rows from the end costs in proportion to them; under cairo a
  dialog animation frame costs milliseconds of paint whatever its rows (the
  GL half skipped where no GL renderer realizes). New shared fixture
  `probes::row_lists` (`RowList`, `RowText`, `MeasureFreeText`,
  `PhaseRecorder`, `FramePhases`, `median`) and fixtures `fixtures::a108`
  to `fixtures::a111`.
- SDK sandbox runs (`retest-upstream-fixes-on-nightly`): `SANDBOX_ENV`
  (`GTK_LUSH_AXIOMS_SANDBOX`), `REMOTE_INPUT_AXIOMS`, `in_sdk_sandbox` and
  `remote_desktop_skip_line`. With the variable set, the A59, A60, A61, A64
  and A97 samples print `skipped (needs RemoteDesktop): <id>` and exit `0`
  before connecting; a unit test keeps the list equal to the probes that
  start a `RemoteInput`.
- A23: the last-character check is structural (crate-private
  `last_char_on_last_display_line`, `separate_rounding_px`,
  `SEPARATE_ROUNDING_PX`): the last display line by index, and a bottom edge
  within the one pixel that rounding the character's top and height
  separately produces, allowed only when the last line's Pango top or height
  is a fractional number of pixels (exact otherwise; recorded as
  `allowed_rounding_px`). `ParagraphGeometry` gains `last_char_y`,
  `last_char_line` and `display_lines`; the probe records the font and the
  Pango-unit line geometry (`pango_*_units`).
- A29: the doubling stops before an attempt its predecessors predict would end
  past a 60 s wall budget (crate-private `next_attempt_fits`, `WALL_BUDGET_US`,
  `MIN_PREDICTED_GROWTH`, `GROWTH_MARGIN`), as `FixtureInvalid`, and records
  `attempts_wall_us`.
- A54: records the median of five `retrieve-surrounding` emissions on a
  50,000-character paragraph, cold, repeated and after a one-character insert
  (`surrounding_costs`, `SurroundingCosts`, `COST_PARAGRAPH_CHARS`); the
  sample's "Time the answer on 50k characters" shows them.

- Version-qualified axioms (`adopt-gnome-51`): new `version` module with
  `VersionBound` (`gtk(..)`, `sourceview(..)`, `reached_by`, `reached`,
  `asserted_branch`) and the catalogue field `Axiom::version_bound`. A probe
  whose verdict differs between the GNOME 50 floor and the shipped GNOME 51
  runtime asserts the branch of the toolkit it runs on and records
  `asserted_branch`. A7 and A20 (GTK 4.24: a host `set_value` anchors at the
  view's top edge with alignment 0) and A32 (GtkSourceView 5.22 fixed the
  detach CRITICAL) are version-qualified.
- A103, A104 and A105 probes and samples: a GtkSourceView 5.22 map leaves its
  resized slider unallocated; a GTK 4.24 `GtkListView` is height-for-width; a
  GTK 4.24 frame time is aligned to the refresh grid. New fixtures
  `fixtures::a103`, `fixtures::a104`, `fixtures::a105`.
- A106 probe and sample: a GtkSourceView 5.22 map places its slider from the
  views' content heights, margins included, so a view bottom margin copied
  unscaled onto the map moves the slider off the visible text. New fixture
  `fixtures::a106`.

- A91 probe and sample (`bound-lists-by-budget-not-count`, stage 4 review):
  collapsing a tree row removes its children in one synchronous call whose
  cost grows with the children. New fixture `fixtures::a91`.
- A87, A88, A89 and A90 probes and samples (`bound-lists-by-budget-not-count`):
  a presented list view pays a fixed cost per `items-changed` (so one splice
  undercuts single appends; an unrealized list does not walk its items), an
  end-of-store batch splice under a tree list grows sub-linearly in the store,
  expanding the last tree row grows sub-linearly in its position, and
  revealing a list costs its realized rows, not its model. New fixtures
  `fixtures::a87`..`fixtures::a90`; `session::Presented::detached`.
- A52 probe and sample (`explore-editing-long-paragraphs`): a `GtkTextView`
  unparented but still alive keeps re-laying out the paragraphs an edit
  invalidates, and dropping its last reference finalizes it silently. New
  fixture `fixtures::a52::SharedBufferViews`.
- A53 probe and sample: a paragraph's wrap mode comes from the tags on its
  first character, and text inserted before that character is untagged. New
  fixture `fixtures::a53::FirstCharacterWrap`.
- A54 probe and sample: a text view answers `retrieve-surrounding` from the
  cursor paragraph's start, and a handler connected after the view's is never
  called. New helpers under `fixtures::a54`.

- A74 probe and sample (`bound-post-open-settle` review): a change of
  `gtk-enable-animations` restyles every widget (checked as a candidate cause
  of the lane's post-open restyle and ruled out). New fixture
  `fixtures::a74`.
- A70 and A72 stop at a fixed-pitch control step (`FIXED_PITCH_CONTROL`)
  when "Monospace" resolves to a proportional face, instead of reporting a
  violated axiom.
- A84 probe and sample (`chunked-highlight-attach`): the largest
  `highlight-updated` end reported since an insert or attach tells how far the
  context engine has analysed (`analysis_end`, `Coverage`). The sample's
  `--chunked-install` mode measures LushText's paced chunked install per
  language, `--typing-limit` and `--flip-limit` the per-key cost of ordinary
  and context-flipping keys with the language attached. New fixtures under
  `fixtures::a84`.
- A85 probe and sample (`bound-context-flip-keystrokes`): after an edit, an
  idle at `G_PRIORITY_HIGH_IDLE` queued before it runs just before the first
  update, one at `G_PRIORITY_LOW - 1` after it and before the worker, and
  `ensure_highlight` on an empty range at a bound, from a
  `G_PRIORITY_HIGH_IDLE - 1` idle, re-analyses the edit in steps whose report
  tells whether the analysis merged, each step making exactly one
  `highlight-updated` and no style-tag change (the context-class tags every
  analysis maintains are not counted; a control shows the counter sees a
  whole-document `ensure_highlight` tag it); removing the language between
  steps removes the pending first update and worker. The sample's `--edit-cost` and
  `--flip-cost` modes measure ordinary and context-flipping keys, `--paced`
  with LushText's pacing. New fixtures under `fixtures::a85`.
- A86 probe and sample (`scope-font-zoom-restyle`): a display provider reload
  revalidates every widget, even with unchanged text, and grows with the
  window's widgets; a load whose rules match no widget changes no font; a
  zoom class swapped on the font-following widgets themselves applies the new
  size and does not grow with unrelated widgets (ancestor and window classes
  as controls). New fixture `fixtures::a86::FontScopeFixture`.
- Every sample prints its usage and exits on `--help`/`-h`, and refuses an
  unknown argument, before GTK starts (`classify_sample_args`,
  `SampleFlags`, `sample_usage`; `support::guard`).

## 0.0.0

- First functional in-tree pre-publication implementation: the axiom
  catalogue (`AxiomId`, `Axiom`, `catalogue()`, `find()`), the `Observation`
  / `Verdict` result with a dependency-free one-line JSON encoder, the shared
  pure-GTK fixtures (`fixtures::FixedHost`, `HostedList`, the per-axiom
  fixtures, and the values each probe drives them with under
  `fixtures::aNN`), and probes for A1, A2, A3, A4, A5, A6, A7, A9, A11, and A13.
- The A5, A9, A11, and A13 probes moved here from LushText's widget-test
  binary with their steps unchanged; their measured values are identical on
  GTK 4.22.5 / Libadwaita 1.9.3. The fixture GType is renamed
  `GtkLushAxiomsFixedHost`, and the probes present in a plain `AdwWindow`
  with no application.
- One sample per probe under `examples/`, interactive by default and a
  headless verdict with `--check` (exit 0 / 1 / 2, and 77 outside a private
  headless session).
- The probe runner is the `axiom_probes` test of `gtk-lush-adoption-lab`, run
  by `make gtk-axioms`, because a family crate may not depend on
  `gtk-lush-proof-harness`.
- Probes and samples for the Adwaita behaviours the adaptive-shell breakpoint
  loop relies on (`extend-closed-loop-geometry-verification`), pure Libadwaita
  fixtures only: A14 (`max-width: N sp` matches `px ≤ N × text scale`,
  inclusive), A15 (`set_condition` applies a frame later, at an allocation it
  schedules itself), A16 (setters change after the bin allocated its child, and
  an unapply restores the value from `add_setter` time), A17
  (`AdwOverlaySplitView` sidebar width is a clamped fraction in sp; toggling it
  never changes the window width), and A18 (a breakpoint makes the window's
  minimum its `width-request`; only the last-added matching breakpoint
  applies). New shared fixtures: `fixtures::BreakpointFixture` (an
  `AdwBreakpointBin` allocated at an exact width), `fixtures::SplitViewFixture`,
  `fixtures::set_text_scale`, and `FixedHost::set_child_width`; the values each
  probe drives them with are under `fixtures::a14` … `fixtures::a18`.
- A10 rewritten from measurement and given a probe and sample: a
  `GtkListView` maps rows wholly outside its own allocation (one past the
  bottom at rest, one past each edge at a row-aligned value, after
  `scroll_to`, and after a focus scroll), so `mapped` does not mean drawn.
  Its catalogue name is now `a10_mapped_rows_are_not_necessarily_on_screen`.
- A19 (`GtkViewport` emits `notify::page-size` / `notify::value` only after
  allocating its child, while a clamp's `value-changed` precedes it, so a
  `queue_allocate` from the notify is not served in that frame) and A20 (a
  host `set_value` leaves the list's scroll anchor outside `[0, 1]`; the
  value re-announced after allocation anchors it at the view's edge), with
  probes and samples. New fixtures: `fixtures::AllocationProbe` and
  `fixtures::ViewportOrder` (with `ViewportEvent`, `QueuedFromNotify`),
  `fixtures::a20::reannounce_value`, and the values under `fixtures::a10`,
  `fixtures::a19`, and `fixtures::a20`.
- `fixtures::RowPlacement` and `fixtures::row_placement` classify a mapped
  row against its list's allocation, shared by the A10 and A20 probes and the
  A10 sample; `APPLIED_LABEL` is one constant re-exported by `fixtures::a14`,
  `a15`, and `a16`.
- A21 (`gtk_window_destroy` on a window of a registered `GtkApplication`
  emits `window-removed` before it returns and drops the window from
  `windows()`, but disposes it only when the last strong reference drops,
  once, just before finalization), with a probe and sample. New fixtures:
  `fixtures::DisposeCountingWindow` and `fixtures::DisposalLog`.
- A22 (`TreeListRow::set_expanded(true)` in a `GtkTreeListModel` with
  `passthrough` and `autoexpand` off runs the create function before it
  returns, so the expanded state, `children()`, and the flattened item count
  are final on return; a `None` leaves the row collapsed and marks it empty;
  later appends to the returned store appear at `parent + 1 + index`; and
  `set_expanded(false)` removes the children synchronously; `is_expandable()`
  on a row not yet probed also runs the create function and discards the
  model), the first tree-model axiom, with a probe that needs no window and a
  sample. New fixture: `fixtures::LazyTree`, with its values under
  `fixtures::a22`.
- The long-line text axioms (`probe-long-line-toolkit-costs`), the first
  text-layout, text-buffer, input-method and GtkSourceView axioms, with probes
  and samples for A23 (a paragraph is one `PangoLayout`, never partly laid
  out), A24 (invisible text is left out of the layout), A25 (insertions at a
  tagged run's start or end are untagged, inside it tagged), A26 (log attrs
  cover the whole paragraph, hidden text included; invalidation recorded as
  cost), A27 (tag changes emit no `changed`, leave `modified` unset, record
  no undo), A28 (Pango's `int32` line-width overflow), A29 (the context
  engine's one-call 2000 ms cut-off disables highlighting; it reads hidden
  text), A30 (an input method's surrounding text is the cursor's whole
  paragraph), A31 (2000 px validation batches), A32 (the `GtkSourceMap`
  detach CRITICAL, a defect axiom), A33 (`GtkSourceSearchContext` skips hidden
  text unless `visible-only` is off, and its regex path always does), and A34
  (`move-cursor` with an invisible cursor only scrolls, unless caret
  browsing). A35 (AT-SPI text over invisible text) and A36 (btree segment
  merge cost) are catalogued without probes; the responsiveness lane records
  them. Verdicts stay structural; every duration is a recorded value.
- A23 compares display-line counts, not pixel heights, against an independent
  Pango layout at the view's wrap width (the text width less GtkTextView's
  one-pixel cursor space). At the full text width the CI container's font
  wrapped one line more in the view than in Pango, and the view's summed
  per-line pixel heights can differ from Pango's once-rounded height by a
  pixel when the lines agree.
- The crate now depends on the toolkit crates `pango` and `sourceview5`. New
  text fixtures: `fixtures::paragraph` with `ParagraphKind` (deterministic
  ASCII, multibyte and minified-markup paragraphs), `TextViewFixture`,
  `SourceViewFixture`, `invisible_tag`, `LogCapture` (keeps warnings and
  criticals while alive, then restores the previous log handling), the probe
  input method `ProbeImContext` registered as `PROBE_IM_ID` by
  `register_probe_im` and read back with `take_im_requests`,
  `text_toolkit_versions` (text probes record the Pango and GtkSourceView
  versions), `time_us` and `offset`; each probe's values and helpers are
  under `fixtures::a23` … `fixtures::a34`.
- Probe and sample for A37 (a line invalidation made inside a frame is
  validated inside `gtk_text_view_paint` unless the view is allocated in that
  frame's layout, so the scroll adjustments change after the scrollbars were
  allocated), with `fixtures::a37::{LongLineView, PaintPhaseChanges,
  FrameChange}`: the paint phase is bracketed by a one-pixel `GtkDrawingArea`
  snapshotted before the view and the frame clock's `after-paint`. Added for
  LushText's fix of the scrollbar `GtkGizmo` snapshot warning.
- A37 also covers default-style properties: `FrameChange::Margin` grows the
  view's left margin per frame (`MARGIN_STEP`) and redraws the view, and
  `LongLineView::queue_allocation_before_paint` queues the allocation on the
  `notify` of every `DEFAULT_STYLE_PROPERTIES` property (their setters
  invalidate every line and queue no resize, allocation or redraw). Added for
  LushText's fix of the warning's residual route (the overscroll bottom
  margin).
- Probes and samples for A38–A41, the first GIO GSettings axioms (a keyfile
  write replaces the file on the calling thread once per `set_*`;
  `delay()`/`apply()` writes many keys once; a second keyfile backend over one
  file stays stale until its monitor reloads; `changed` timing across
  instances). New fixtures: `KeyfileSettingsFixture` (a keyfile backend over a
  private file in the temp directory, removed on drop, on GTK 4's
  `org.gtk.gtk4.Settings.FileChooser` schema), `WriteWatch` (counts renames
  onto the settings file), `write_on_a_worker`, `drain_main_context`.
- A slow-probe marker: `Axiom::slow`, with `INCLUDE_SLOW_ENV`
  (`GTK_LUSH_AXIOMS_INCLUDE_SLOW`), `include_slow_probes` and
  `slow_skip_line`. The probe runner and a sample's `--check` skip a slow
  probe unless the switch is `1`, printing `skipped (slow): <id>`. No probe
  is slow yet.
- Probes and samples for A42 (`GtkTextBuffer` lines end exactly at Pango's
  paragraph delimiters: `\n`, `\r`, `\r\n`, U+2029, never U+2028 or
  U+0085), A44 (a language cleared in an `insert-text` after-handler leaves the
  inserted text untagged) and A45 (a widget unparented with a tick callback
  armed never runs it; unparenting and dropping a `GtkSourceMap` with its
  update tick armed logs no CRITICAL), and a catalogue entry for A43
  (`chars_in_line` walks segments, verified by source, no in-crate probe), for
  `document-scale-policy`. New fixtures under `fixtures::a42`, `fixtures::a44`
  and `fixtures::a45`.
- Probes and samples for A59–A61 and A63–A66 and a catalogue entry for A62
  (`long-line-protected-view`): a capture-phase press claim keeps a text
  view's own gestures from running; a non-editable view gives its input
  method no focus-in and no key filtering; a stopped `move-cursor` holds under
  caret browsing; a text view's drop target, its refusal when non-editable
  and its removal; stopped key-binding signals and a captured Shift+F10 guard
  a non-editable source view while per-instance action enablement does not;
  a tail inserted hidden is never laid out (insert cost per MiB recorded);
  chunk-read cost by iterator positioning (recorded). A59–A61 and A64 drive
  real input through the private compositor's RemoteDesktop interface
  (`probes/remote_input.rs`, fullscreen fixtures). New fixtures under
  `fixtures::a59`–`fixtures::a66`.
- Probe and sample for A51 (`shorten-window-content-fill-in`): realizing a
  toplevel schedules a frame that runs ahead of default-idle sources; on the
  unmapped surface it emits `after-paint`, is never presented, and paces the
  next frame one `FRAME_INTERVAL` (16,667 µs) later; realizing and presenting
  in one dispatch runs no unmapped frame. New fixture: `fixtures::a51`
  (`Composed`, `Order`, `AfterPaint`, `FRAME_INTERVAL_US`,
  `PACED_GAP_FLOOR_US`).
- Probes and samples for A46–A50 (`first-frame-window-shell`): the first
  toplevel realize of a process has a one-time cost a second one does not pay
  (recorded, not judged); neither realize nor present measures, the first
  measure runs in the first frame's layout phase, and an invisible subtree is
  neither measured, allocated nor mapped; a subtree made visible or parented
  in a mapped window is measured in a later frame's layout phase; a concealed
  vertical-slide revealer measures a visible child horizontally at full width
  and an invisible one not at all; `AdwBreakpointBin` applies a breakpoint
  matching on its first allocation after map before allocating the child, and
  swaps a later match through a one-frame snapshot. New fixtures:
  `CountingWidget` (counts measures, allocations and snapshots),
  `PhaseRecorder` and `PhaseStamp` (stamp each frame-clock phase with a
  measure count), `first_phase_measuring`, `fixture_window`, `timed_realize`
  and `concealed_revealer`; their values are under `fixtures::a47`,
  `fixtures::a49` and `fixtures::a50`.
- Probes and samples for A67–A73 (`bound-post-open-settle`): a language's
  definition parse is shared through the language object while a buffer holds
  it and repeated after the last buffer releases it, and cannot leave the GTK
  thread (a buffer built on a worker takes the default style-scheme manager's
  `classic` scheme; an attach adds a source to the default main context),
  while a private language manager works on a worker (A67); turning
  highlighting on refreshes the whole buffer in the call, and inserts into a
  language-attached buffer only invalidate (A68); the context engine analyses
  in a 10 ms `G_PRIORITY_HIGH_IDLE` first update and continuing 30 ms
  `G_PRIORITY_LOW` idle slices, between which a `G_PRIORITY_LOW` idle
  dispatches (A69); validation after an insert lays out only the inserted
  lines, and inserts paced from `after-paint` are validated one per dispatch
  (A70, with `--derive-v-slice`); the first write of a fresh keyfile profile
  adds no monitor `changed` (A71); a tag-carried document style against
  hide-and-reveal (A72); and a `pixels-below-lines` tag cannot carry the
  overscroll, while `bottom-margin` revalidates the document (A73). New
  fixtures under `fixtures::post_open` and `fixtures::a67` … `fixtures::a73`,
  and `KeyfileSettingsFixture::fresh` / `settings_for` / `file_exists`.
- A69's sample gained `--derive-s-bg-highlight`: per language (html,
  markdown, rust, json), the largest synthetic short-line document whose
  highlighting keeps every dispatch after the language attach within
  `B_SETTLE_US` in an editor-like view (all seven repetitions must pass). New
  generators `fixtures::post_open::{short_markdown, short_rust, short_json,
  short_document}` and the `fixtures::a69::HighlightFixture` it measures with.
- A69's sample also gained `--attribute-s-bg-highlight` (what each dispatch
  after an attach, a page down or a keystroke is), `--typing-s-bg-highlight`
  and `--typing-check` (mid-document keystrokes within `B_INTERACT_US`), and
  `--options-s-bg-highlight` (highlighting off then on, no style scheme,
  chunked inserts after an empty-buffer attach, hidden text, a keystroke during
  the attach); generators for c, python3, js, typescript, yaml, xml, css and
  sh. A70's `--derive-v-slice` takes `--editor-like` and `--with-map`, and its
  bisection now requires all seven repetitions to fit.
