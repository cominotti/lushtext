# Changelog

## Unreleased

- **Added:** Optional `max-width` GObject property (`i32`, default
  `UNBOUNDED_MAX_WIDTH = -1` uncapped) and `clip_geometry` pure integer helpers
  (`normalize_max_width`, `raw_max_width`, `cap_horizontal_natural`,
  `child_vertical_for_size`, `child_allocation_width`, `clip_snapshot_width`)
  on `ClipBin`, capping horizontal natural size and snapshot bounds without
  GTK under-allocation warnings when `child_min_w > max_width`, backed by
  unit/property tests, Kani proofs (`widgets-geometry`), and widget adoption
  coverage.
- **Changed:** Consolidated `RenderHoldOverlay`'s cover/warmed/opacity
  sentinels into `HoldPhase` and `ViewportSliceBin`'s sync/outer-link sentinels
  into `OuterLinks`, `OuterForwardPhase`, and `SliceSyncState`.
- **Changed:** `RenderHoldOverlay::capture()` now scales the snapshot CTM and
  render viewport by `scale_factor().max(1)` for crisp HiDPI covers, validates
  that the live child is still a direct child of the overlay (returning
  `RenderHoldNotReady::NotDirectChild` rather than emitting `Gtk-CRITICAL`),
  and `Drop` checks `cover.parent()` before calling `remove_overlay`.
- **Changed:** `ViewportSliceBin` now clears all stale synchronization state
  (`deferred`, `pending_outer`, `awaiting_reslice`, `page_reslice_scheduled`,
  `child_anchor_published`, `published_offset`, `viewport_top`,
  `measured_outer_value`) across `unroot()`, `set_child()`, `rebind_outer()`,
  and `dispose()`, detaches `GtkScrollable` adjustments in `dispose()`, watches
  `outer.connect_vadjustment_notify`, clamps/rejects non-finite and negative
  `overscan` without spurious `notify`, short-circuits identical
  `outer-scrolled-window` assignments, and keeps `allocating` guarded across
  the post-publish/write-back second `child.allocate` pass so child
  reconfiguration settles inside it go through `classify_child_scroll_in_frame`.
- **Changed:** `ClipBin` now delegates `WidgetImpl::request_mode()` to its
  child, and `single_child::replace_child` guards `child.parent().is_none()`
  before unparenting the old child and updates `slot` before `set_parent`.
- **Changed:** Migrated the 6 `#[ignore]` widget tests into headless
  `gtk_lush_adoption`, relocated `viewport_slice` property tests into
  `gtk-lush-widgets` (`tests/properties.rs` and `--lib --features
  property-tests`), added `slice_geometry.rs` and `scroll_request.rs` to
  `.cargo/mutants.toml`, and added `render_hold.rs` and `clip_bin/` /
  `single_child.rs` triggers to visual proof policy.

- **Changed:** `ViewportSliceBin::outer_request_pending()` stays true after the
  forwarding idle has moved the outer scroller, until the bin's next allocation
  has re-sliced from that value. It used to turn false as the idle ran, a frame
  before the band and the rows followed the outer, so a caller settling on it
  could read stale geometry (LushText's workspace path reveal saw its header
  at y 150 and then at −14,435 with the same outer value). A clamped no-op
  move leaves nothing pending. Reproduced first by a failing adoption-lab test.
- **Changed:** `RenderHoldOverlay` refers to its live child **weakly**, and
  `live_child()` returns `Option<gtk4::Widget>` (`None` once the owner dropped
  the child). A hold used to keep its child alive after the caller retired it:
  LushText's retired minimap (a `GtkSourceMap`) survived that way, bound to the
  document buffer, and re-laid out every edited paragraph (7.5 ms per keystroke
  in a 50,000-character paragraph; GTK axiom A52). A capture of a dropped child
  reports `NotReady(NotMapped)`; warming and clearing skip it.
- Added `ViewportSliceBin::outer_request_pending()`, a read-only evidence
  accessor beside `allocation_count()` and `correction_count()`: true while a
  child-originated request waits for the idle that moves the outer scroller (or
  while a divergence is held back for classification on the next allocation),
  false at rest. Callers that wait for a `scroll_to` to land, such as
  LushText's sidebar path reveal, settle on it instead of counting frames.
- Fixed two `ViewportSliceBin`s in one outer scroller landing the outer at the
  sum of their deltas when both forwarded a request in the same frame, where
  neither request was honoured. The forwarding idle now moves the outer to the
  outer value the batch was measured against plus its accumulated delta, so the
  last applied request wins; a single bin's accumulated requests are unchanged.
  A user scroll made between a request and its idle (under one frame) is now
  overridden rather than added to. Found by a Kani harness, reproduced by a
  failing adoption-lab test first.
- Fixed a window resize (or maximize) scrolling the outer scroller after any
  outer scroll: the child's re-derived value was forwarded as a request (a
  4664 px jump on maximize in the adoption lab, 9 px in the LushText sidebar).
  The bin now re-announces the value after the child's allocation whenever it
  moved it, so the child's anchor lands inside its view, and writes back a
  divergence that cannot be a request (after an emitting publish, or after a
  page or content-height change it made under an anchor it set). A `scroll_to`
  applied in the very frame of such a resize is erased (recorded residual).
- Fixed a `scroll_to` of a row in a band the viewport has scrolled past being a
  no-op: the band now shrinks at the bottom edge too, to what the viewport
  shows, and keeps one pixel plus the child's inset when nothing shows (a full
  viewport's band until a non-zero page has revealed the inset). The one row
  covering that pixel is a recorded residual.
- Fixed GTK printing `Trying to snapshot GtkBox ... without a current
  allocation` for the bin's ancestors when a window resize landed a re-slice in
  the frame of a breakpoint change: a re-slice now marks the ancestor chain for
  allocation, and the bin allocates its child once more after it re-announces
  or writes back a value, so it returns with its child allocated.
- Fixed the bin re-slicing late, with GTK printing `Trying to snapshot
  GtkLushViewportSliceBin ... without a current allocation`, when the outer
  viewport's height changed: `GtkViewport` delivers `notify::page-size` after it
  has allocated its child, inside layout, so the bin now re-slices from an
  idle.

- `viewport_slice`, `classify_child_scroll`, and `outer_scroll_request` now
  state the input domain of their guarantees. They never panic for any `f64`;
  slice containment, coverage of the visible intersection, and exact request
  landing are guaranteed on the **whole-pixel domain** GTK produces (integer
  values in the `i32` range, overscan up to 4096, a reconfiguration shift that
  fits a `u16`), where Kani proves them. Kani found that containment and exact
  landing both fail for general `f64` (near `1e260`, and at non-integer
  values), so the earlier unqualified rustdoc promise was wider than the truth;
  behaviour is unchanged. The crate carries in-tree `#[cfg(kani)]` proof
  harnesses, run by `make kani`; they add nothing to the public API or to any
  ordinary build. The bin's whole-pixel rounding moved into a private pure
  helper so its `i32::clamp` is proved panic-free too.
- Fixed `ViewportSliceBin` erasing a child `scroll_to` made in the same
  allocation in which the child also moved the adjustment's `upper` or
  `page_size`, when the requested value lay within that correction of the
  published offset: the bin read it as a settle and wrote the published offset
  back, the child re-anchored on it, and the requested row stayed clipped. Such
  a divergence is now deferred -- the bin skips the write-back, hands the
  child's value back on one more allocation, and classifies it there with
  stable geometry, so it is honoured as a request or written back as a settle
  one allocation later. The decision is the new pure, unit- and
  property-tested `classify_child_scroll` / `ChildScrollDecision`;
  `outer_scroll_request` keeps its signature as the request-only projection.
- `ViewportSliceBin` now publishes the child adjustment's `upper` and
  `page_size` in the child's CSS content box, learning the vertical inset from
  the page the child reports after its first allocation. A `GtkListView` works
  in its content box, so a padded list (Libadwaita's `navigation-sidebar` gives
  10px) overwrote the border-box geometry on every allocation and re-derived
  its value from its scroll anchor a few pixels off, and the rows rendered that
  far from where the bin had placed them on every focus change. Any value the
  child still settles on that is neither the published offset nor a request is
  written back to the published offset inside the allocation, and the new
  `allocation_count()` / `correction_count()` layout diagnostics expose both. The v0.8.1 behaviour of adopting the settled value as the new
  baseline is gone: it gave the outer scroller a fixed point and left the
  rendering with none.
- Fixed `ViewportSliceBin` moving the outer scroller while at rest. It compared
  the child's adjustment against the unclamped viewport top rather than against
  the offset it had itself published, so any container placed below other
  content in the same scroller read a standing scroll request: one scrolled that
  content out of view and pinned itself to the top, and two in one scroller
  oscillated against each other and made the end of the content unreachable.
  The decision is now the pure, unit- and property-tested
  `outer_scroll_request`.
- `viewport_slice` now deducts chrome above the content from the band it
  returns, so the child's own `scroll_to` and keyboard-focus visibility
  decisions match what is on screen instead of running past the fold by the
  height of that chrome. The band is never shrunk at the bottom edge: a
  zero-height allocation makes `GtkListView` rewrite the container's adjustment,
  which would read as a scroll request.

## 0.0.0

- Added `ViewportSliceBin`, a single-child container that keeps a
  `GtkScrollable` child (typically `GtkListView`) virtualized inside an outer
  `GtkScrolledWindow`: it advertises the child's full content height to the
  outer scroller but allocates only the visible band, owns the child's
  adjustments, and forwards child `scroll_to`/focus requests to the outer
  scroller. Motivated by `GtkListView`'s `GTK_LIST_VIEW_MAX_LIST_ITEMS` (200)
  realized-widget cap, which left LushText's workspace tree blank after ~205
  rows. The pure slice geometry is exposed as `viewport_slice` /
  `ViewportSlice` for unit and property tests.
- First functional in-tree pre-publication implementation for `ClipBin` and
  `RenderHoldOverlay`.
- Adoption-lab and matrix evidence before functional publication.
