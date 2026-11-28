# Design: Harden GTK Lush Widgets & Geometry Verification

## Context

`gtk-lush-widgets` (`ClipBin`, `ViewportSliceBin`, `RenderHoldOverlay`) owns core geometry and minimap capture invariants across LushText's window shell, workspace sidebar, and native minimap. Source inspection and Kani/policy comparison revealed lifecycle leaks in `ViewportSliceBin`, an unmodeled second `child.allocate` path (`imp.rs:430-443`), 1× HiDPI blur and unguarded GTK preconditions in `RenderHoldOverlay`, missing `request_mode` and unsafe parenting in `ClipBin`/`single_child`, 6 unreachable `#[ignore]` widget tests, misplaced property tests, and a visual-proof trigger gap on `render_hold.rs` and `clip_bin/`.

## Decisions

### 1. `ViewportSliceBin` lifecycle hardening & second-allocation Kani audit
- **Decision**:
  1. Clear `deferred`, `pending_outer`, `awaiting_reslice`, `page_reslice_scheduled`, `child_anchor_published`, `published_offset`, `viewport_top`, and `measured_outer_value` in `unroot()` and `set_child()`.
  2. Detach `vadjustment`/`hadjustment` from `GtkScrollable` child in `dispose()`.
  3. Watch `outer.connect_vadjustment_notify` in `rebind_outer()` and store/disconnect that handler in `disconnect_outer()`.
  4. Validate `overscan`: ignore/reject non-finite (`!overscan.is_finite()`) and clamp `< 0.0` before comparing against `self.overscan` so no spurious `notify("overscan")` fires; short-circuit identical `outer-scrolled-window` in `set_property`.
  5. Audit the second `child.allocate` (`imp.rs:430-443`) + `child_adjustment_moved` (`imp.rs:688-704`) interaction in `kani_proofs.rs`: model both allocations in `slice_loop::Bin` (so Kani decides whether a settle during the second pass can trigger an unwanted outer scroll with `reconfigure_shift = 0.0`, fixing if a counterexample arises while keeping the `AdwBreakpointBin` snapshot fix).
- **Rationale**: Prevents cross-lifecycle state bleed and closes the gap between the shadow Kani model and `imp.rs`.
- **Rejected alternatives**:
  - *Gating A20 re-announcement on GTK < 4.24*: **rejected** because `gtk-lush-viewport-slice/spec.md:232-234` mandates re-announcement and `kani_proofs.rs:256-265` shows it is idempotent on GTK 4.24; gating creates Fedora 44/45 divergence.
  - *Switching `visible_band()` from `outer.height()` to `outer.vadjustment().page_size()`*: **rejected** because `compute_point(&outer, ...)` operates in `outer`'s box frame and `page_size()` can be `0.0` pre-allocation.

### 2. `RenderHoldOverlay` HiDPI capture & precondition guards
- **Decision**: Scale the `Snapshot` CTM up by `scale_factor().max(1)` (`snapshot.scale(scale_f32, scale_f32)`) before `self.overlay.snapshot_child(...)` and render `render_texture` at physical pixels `(overlay.width() * scale, overlay.height() * scale)` while keeping `GtkPicture` `ContentFit::Fill` at logical widget size. Validate `live_child.parent() == Some(overlay)` inside `capture()` (returning a new `RenderHoldNotReady::NotDirectChild` variant rather than emitting `Gtk-CRITICAL`) and guard `cover.parent() == Some(&self.overlay)` in `Drop::remove_overlay`.
- **Rationale**: Because `snapshot_child` draws logical widget coordinates `[0..w, 0..h]`, scaling up by `scale_f32` captures crisp 2× physical pixels (whereas `1.0 / scale` would shrink to 0.5×) while remaining byte-identical at 1× scale and preserving resize-hold behavior.
- **Rejected alternatives**:
  - *Auto-clearing `RenderHoldOverlay` on resize*: **rejected** because holding pixels across sidebar resize animations is the entire purpose of `RenderHoldOverlay`.

### 3. `ClipBin` `request_mode` and `single_child` parenting guard
- **Decision**: Override `WidgetImpl::request_mode()` on `ClipBin` delegating to the child. In `single_child::replace_child`, check `new_child.parent().is_none()` **before** unparenting `old_child` (early no-op if already parented) and update `slot` consistently around `set_parent` so `root()`/`notify::parent` observers see valid state.
- **Rationale**: Prevents GTK size-request mode mismatch on height-for-width children, protects `old_child` from being detached when an already-parented `new_child` is rejected, and avoids `Gtk-CRITICAL`.
- **Rejected alternatives**:
  - *Setting `Overflow::Hidden` or clamping `size_allocate` to child minimum*: **rejected** because `ClipBin::snapshot` already calls `push_clip`, extra `child.measure` calls in `size_allocate` add cost to LushText's root content wrapper (`AdwOverlaySplitView`), and no failing GTK warning repro exists.

### 4. Relocate widget tests & property tests, add mutation scope and visual triggers
- **Decision**: Migrate the 6 `#[ignore]` widget tests (`clip_bin/mod.rs`, `render_hold.rs`) to `crates/lushtext/tests/widget/gtk_lush_adoption.rs` and delete the `#[ignore]` stubs from `src/`. Move `crates/lushtext-ui/tests/properties/viewport_slice.rs` (`pub` geometry helpers) to `crates/gtk-lush/widgets/tests/properties.rs` (removing `mod viewport_slice;` from `crates/lushtext-ui/tests/properties.rs`), place `pub(crate)` property tests (`whole_pixel_band`, `band_floor`, `classify_child_scroll_in_frame`) in `src/` behind `#[cfg(all(test, feature = "property-tests"))]` (`Cargo.toml` `[features] property-tests = []` + `[dev-dependencies] proptest`), wire both `--test properties` and `--lib --features property-tests` into `Makefile` `test-prop`, and update `scripts/proof-strength.py:94, 839-846, 1254` to run `gtk-lush-widgets/property-tests`. Add `slice_geometry.rs` and `scroll_request.rs` to `.cargo/mutants.toml` (keeping `kani_proofs.rs` excluded), route `render_hold.rs` to native minimap + `is_visual_sensitive()`, and route `clip_bin/` + `single_child.rs` to `FIRST_FRAME_SHELL_INVARIANT` + `is_visual_sensitive()` in both `policy.rs` and `scripts/check-visual-proof-policy.py`.
- **Rationale**: Every `#[ignore]` test executes in CI, property tests live with the crate they test, Kani-proved geometry stays mutation-tracked, and `RenderHoldOverlay`/`ClipBin` changes can no longer bypass visual proof.

## Budget Exceptions & Ledger Axioms

- **Budget exceptions**: none.
- **Ledger axioms**: relies on **A5** (offscreen band >= 1 px + inset), **A7** (page/content height change under anchor), **A8** (settle does not survive stable-geometry frame), **A9** (no request after `value-changed` publish), **A19** (`GtkViewport` `notify::page-size` idle reslice), and **A20** (post-allocation re-announcement for child anchoring). No new toolkit axiom is added.

## Timing

Timing: none (no timed path touched); rendered geometry correctness is enforced by `make visual-geometry-smoke` and `make smoke-ui`.

## Governance & Constitution Checklist

- **No ownership of GTK control flow**: All containers remain ordinary GTK widgets reacting to layout and adjustment signals.
- **No view DSL / no state or message system**: Zero macros, DSL, or message loops.
- **Leaf crates only**: `gtk-lush-widgets` depends solely on `gtk4` at runtime (`proptest` optional under `dev-dependencies` / `property-tests`).
- **Adwaita authoritative**: `ClipBin` and `ViewportSliceBin` never reimplement Adwaita adaptive containers or animations.
- **Proofs**: Headless widget tests, Kani proofs (`widgets-geometry`, `widgets-slice-loop-*`, `make proof-strength`), property tests, mutation checks, and visual-geometry smoke.

## Risks / Trade-offs

- **Risk**: Updating `kani_proofs.rs` to model the second `child.allocate` may uncover a previously unseen counterexample or increase solver time on `widgets-slice-loop-*`. **Mitigation**: Run `make kani` across both `widgets-geometry` and `widgets-slice-loop-*` shards and `make proof-strength`; if a real counterexample is reachable in GTK, write a failing widget test first per `gtk-lush-viewport-slice/spec.md:145-147`.
- **Risk**: `scale_factor` change in `RenderHoldOverlay` affects pixel output on >1× displays. **Mitigation**: Verify byte-identical 1× behavior in `make visual-geometry-smoke` and add a dedicated `scale_factor` test in `gtk_lush_adoption.rs`.
