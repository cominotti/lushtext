# Proposal: Harden GTK Lush Widgets & Geometry Verification

## Why

Auditing `crates/gtk-lush/widgets/` (3,722 src LOC, 23 Kani harnesses, 3 primitives), its widget tests, its property tests, and visual proof triggers uncovered concrete correctness, HiDPI, lifecycle, and coverage gaps:

1. **`ViewportSliceBin` (`crates/gtk-lush/widgets/src/viewport_slice_bin/imp.rs` & `kani_proofs.rs`)**:
   - Lines 430–443 clear `self.allocating.set(false)` *before* invoking the second `child.allocate(...)` (needed for `AdwBreakpointBin` snapshot stability). If `GtkListView` settles/adjusts `vadjustment.value()` during that second allocation, `child_adjustment_moved` (`:688-704`) treats it as an external request with `reconfigure_shift = 0.0`, bypassing `classify_child_scroll_in_frame`. Neither the second allocation nor `child_adjustment_moved` is modeled in `kani_proofs.rs`.
   - `unroot()` (`:210-221`) and `set_child()` (`:489-512`) leave `deferred`, `pending_outer`, `awaiting_reslice`, and `page_reslice_scheduled` stale across re-rooting or child replacement; `dispose()` (`:196-201`) unparents without detaching `vadjustment`/`hadjustment` from `GtkScrollable` children; `rebind_outer()` does not watch `outer.connect_vadjustment_notify`; `set_overscan` (`:156-163`) accepts `f64::INFINITY`/`NaN` and emits spurious `notify("overscan")` when clamped to `0.0`; and `outer-scrolled-window` (`:164-172`) lacks an identity short-circuit.
2. **`RenderHoldOverlay` (`crates/gtk-lush/widgets/src/render_hold.rs`)**:
   - Lines 172–188 render `snapshot_child` into logical `(overlay.width(), overlay.height())` without scaling by `scale_factor`, producing blurry 1× covers on 2× HiDPI displays.
   - `Drop::remove_overlay` (`:253`) does not check whether `cover` is still parented on `overlay`, and `capture()` (`:173`) does not validate `live_child.parent() == Some(overlay)` before calling `snapshot_child` (risking `Gtk-CRITICAL`).
3. **`ClipBin` & `single_child.rs` (`clip_bin/imp.rs:75-133`, `single_child.rs:36-44`)**:
   - `ClipBin` omits `WidgetImpl::request_mode()`, defaulting to `ConstantSize` even though `measure()` clamps `for_size >= 0` for height-for-width children.
   - `single_child::replace_child` fails to guard `child.parent().is_none()` before `set_parent()` and updates `slot` *after* `set_parent()` (so `root`/`notify::parent` observers see `child() == None`).
4. **Tests, Property Tests, Mutation & Visual-Proof Blind Spots**:
   - All 6 widget unit tests in `widgets/src/` (`clip_bin/mod.rs`: 2, `render_hold.rs`: 4) are `#[ignore]` and never execute in CI.
   - `ViewportSliceBin` pure property tests live outside the crate at `crates/lushtext-ui/tests/properties/viewport_slice.rs` (missing `#![proptest_config(...)]` on lines 209–269 and lacking `whole_pixel_band`/`band_floor`/`classify_child_scroll_in_frame` coverage).
   - Pure Kani oracle modules `slice_geometry.rs` and `scroll_request.rs` are excluded from `.cargo/mutants.toml`.
   - `crates/gtk-lush/widgets/src/render_hold.rs` and `crates/gtk-lush/widgets/src/clip_bin/` are absent from visual-proof-policy triggers in `crates/cargo-gtk-proof/src/policy.rs:20-88` and `scripts/check-visual-proof-policy.py:22-79`, despite `docs/gtk-lush-adoption/matrix.toml:53` explicitly requiring visual proof for `RenderHoldOverlay`.

## Demand Signal

1. **Current LushText & GTK Lush correctness risk**: HiDPI blur on minimap hold, cross-lifecycle stale state on `ViewportSliceBin`, unmodeled second-allocate behavior in Kani, and unguarded `Gtk-CRITICAL` preconditions in `RenderHoldOverlay` / `single_child`.
2. **Proof & policy blind spots**: `render_hold.rs` and `clip_bin/` edits currently bypass visual proof checks, 6 widget unit tests never run, and pure Kani oracle modules have no mutation tracking.

## What Changes

- **`ViewportSliceBin`**:
  - Clear stale `deferred`, `pending_outer`, `awaiting_reslice`, `page_reslice_scheduled`, `child_anchor_published`, `published_offset`, `viewport_top`, and `measured_outer_value` in `unroot()` and `set_child()`.
  - Detach `vadjustment`/`hadjustment` from `GtkScrollable` children in `dispose()`.
  - Watch `outer.connect_vadjustment_notify` in `rebind_outer()` and disconnect in `disconnect_outer()`.
  - Validate `overscan` (reject/clamp `NaN`, `INFINITY`, negative values without spurious `notify`) and short-circuit identical `outer-scrolled-window` assignments.
  - Audit the second `child.allocate` (`imp.rs:430-443`) + `child_adjustment_moved` interaction and extend `crates/gtk-lush/widgets/src/kani_proofs.rs` to model it while keeping both the `AdwBreakpointBin` snapshot fix and A20 post-allocation re-announcement (`gtk-lush-viewport-slice/spec.md:232-234`).
- **`RenderHoldOverlay`**:
  - Scale `snapshot` and `render_texture` viewport up by `scale_factor().max(1)` (`snapshot.scale(scale, scale)` with `ContentFit::Fill`) for crisp HiDPI capture, verified by `make visual-geometry-smoke`.
  - Validate `live_child.parent() == Some(overlay)` in `capture()` (returning a new `RenderHoldNotReady::NotDirectChild` variant rather than emitting `Gtk-CRITICAL`) and guard `cover.parent() == Some(overlay)` in `Drop`.
- **`ClipBin` & `single_child.rs`**:
  - Implement `WidgetImpl::request_mode()` delegating to child.
  - Guard `child.parent().is_none()` **before** unparenting `old_child` (early no-op if already parented) and keep `slot` state consistent across `set_parent` in `single_child::replace_child`.
- **Tests, Property Tests, Mutation & Visual Proof Policy**:
  - Migrate the 6 `#[ignore]` unit tests (`clip_bin/mod.rs`, `render_hold.rs`) into `crates/lushtext/tests/widget/gtk_lush_adoption.rs`, delete the dead `#[ignore]` stubs from `src/`, and add headless tests for `ViewportSliceBin` (`unroot`/re-root, mid-frame `set_child`, `outer.set_vadjustment`, `overscan > 0`), `RenderHoldOverlay` (HiDPI scale, invalid parent `NotDirectChild`, pre-removed cover on `Drop`), and `ClipBin` (`request_mode`, already-parented child rejection).
  - Move `crates/lushtext-ui/tests/properties/viewport_slice.rs` (`pub` geometry functions) to `crates/gtk-lush/widgets/tests/properties.rs` (removing `mod viewport_slice;` from `crates/lushtext-ui/tests/properties.rs`), place property tests for `pub(crate)` functions (`whole_pixel_band`, `band_floor`, `classify_child_scroll_in_frame`) in `src/` behind `#[cfg(all(test, feature = "property-tests"))]`, wire `gtk-lush-widgets` (`tests/properties` and `--lib`) into `Makefile` `test-prop`, and update `scripts/proof-strength.py:94, 839-846, 1254` so `make proof-strength` keeps property coverage on `slice_geometry.rs` and `scroll_request.rs`.
  - Add `crates/gtk-lush/widgets/src/slice_geometry.rs` and `crates/gtk-lush/widgets/src/scroll_request.rs` to `.cargo/mutants.toml` (keeping `kani_proofs.rs` excluded) and verify 0 surviving mutants.
  - Add `crates/gtk-lush/widgets/src/render_hold.rs` (minimap highlight + animation + `is_visual_sensitive()`) and `crates/gtk-lush/widgets/src/{clip_bin/,single_child.rs}` (`FIRST_FRAME_SHELL_INVARIANT` + `is_visual_sensitive()`) to visual-proof-policy triggers in `crates/cargo-gtk-proof/src/policy.rs` and `scripts/check-visual-proof-policy.py`.

## Capabilities

### New Capabilities

### Modified Capabilities
- `gtk-lush-widgets`: Fix HiDPI capture and parent guards on `RenderHoldOverlay`, add `ClipBin::request_mode` and safe child replacement, and move widget tests out of `#[ignore]` stubs.
- `gtk-lush-viewport-slice`: Clean cross-lifecycle state, watch outer `vadjustment` changes, validate `overscan`, and model the second `child.allocate` in Kani.
- `visual-geometry-invariants`: Require visual-proof policy coverage for `render_hold.rs` and `clip_bin/`.
- `property-based-testing`: Host `viewport_slice` property tests inside `gtk-lush-widgets` under the `property-tests` feature (`CARGO_TEST_PROP`).
- `mutation-testing`: Include `slice_geometry.rs` and `scroll_request.rs` in the configured mutation scope while keeping `kani_proofs.rs` excluded.

## Impact

- **Code**: `crates/gtk-lush/widgets/src/{viewport_slice_bin/imp.rs,render_hold.rs,clip_bin/imp.rs,clip_bin/mod.rs,single_child.rs,slice_geometry.rs,scroll_request.rs,kani_proofs.rs}`, `crates/gtk-lush/widgets/Cargo.toml`, `crates/gtk-lush/widgets/tests/properties.rs`, `crates/lushtext-ui/tests/properties.rs` & `properties/viewport_slice.rs`, `crates/lushtext/tests/widget/gtk_lush_adoption.rs`, `.cargo/mutants.toml`, `Makefile`, `scripts/proof-strength.py`, `crates/cargo-gtk-proof/src/policy.rs`, and `scripts/check-visual-proof-policy.py`.
- **Evidence & Docs**: Update `crates/gtk-lush/widgets/{README.md,CHANGELOG.md}`, `docs/gtk-lush-adoption/matrix.toml`, and `docs/next/long-line-documents.md` / formal-verification notes if Kani shard inputs change.

## User-Visible Impact

Eliminates 1× blurry minimap hold frames on 2× HiDPI displays and eliminates cross-lifecycle stale scroll requests or `Gtk-CRITICAL` traps when detaching/replacing widgets. No features or behaviors on `main` are removed.

## Non-goals

- Gating the A20 post-allocation re-announcement on GTK < 4.24 (violates `gtk-lush-viewport-slice/spec.md:232-234` and creates Fedora 44 vs. 45 divergence).
- Changing `visible_band()` from `outer.height()` to `outer.vadjustment().page_size()` (mixes `outer`'s coordinate frame with inner viewport height, which can also be `0.0` before allocation).
- Auto-clearing `RenderHoldOverlay` on resize (destroys minimap sidebar animation coverage and violates `gtk-lush-widgets/spec.md:100-104`).
- Adding `Overflow::Hidden` or clamping `ClipBin::size_allocate` to child minimum without a failing repro (`ClipBin` wraps `AdwOverlaySplitView` window content and already clips in `snapshot()`).
- Extracting `row_text/` or `entry_paste_cap.rs` from `crates/lushtext-ui/src/ui/`.

## Coordination & Ordering

- **Wave 1 (independent)** in the 7-change portfolio; parallelizable with `harden-gtk-lush-runtime-primitives` and `harden-gtk-lush-proof-toolchain`.
- Coordinates on `openspec/specs/property-based-testing/spec.md` with `harden-gtk-lush-runtime-primitives`, and lands **before** `retire-legacy-python-visual-oracle` so `render_hold.rs` and `clip_bin/` triggers exist in `policy.rs` before `check-visual-proof-policy.py` is simplified.
