# Delta Specification: gtk-lush-widgets

## MODIFIED Requirements

### Requirement: ClipBin yields minimum size and clips its child
`ClipBin` SHALL be a single-child GTK widget reporting zero minimum size, delegating `request_mode`, natural size, and natural baseline to its child, allocating within available bounds, and clipping child snapshots. `single_child` replacement MUST verify the child is unparented before parenting and update internal state consistently before parent callbacks observe it.

#### Scenario: Empty ClipBin measures empty
- **WHEN** a `ClipBin` has no child or a child that should not layout
- **THEN** it reports zero minimum and zero natural contribution where GTK expects an empty widget
- **AND** snapshot and allocation are no-ops without warnings

#### Scenario: Flexible content yields before chrome
- **WHEN** a child has a large minimum or natural height inside a constrained window
- **THEN** `ClipBin` reports zero minimum for the bin itself
- **AND** persistent chrome outside the flexible content can remain allocated according to the surrounding layout

#### Scenario: Snapshot is clipped
- **WHEN** the child paints outside the `ClipBin` allocation
- **THEN** the rendered output is clipped to the bin bounds
- **AND** no child pixels are allowed to cover adjacent fixed chrome

#### Scenario: Builder child replacement is safe
- **WHEN** the `child` property is set, replaced, cleared, or set to the same widget again
- **THEN** old children are unparented exactly once
- **AND** duplicate replacements do not trigger unnecessary reparenting, resize loops, or GTK warnings

#### Scenario: Already-parented child and request mode are handled cleanly
- **WHEN** `ClipBin` delegates `request_mode` to a height-for-width child or rejects/guards a child that already has a parent
- **THEN** `request_mode` matches the child's mode and no corrupted `slot` state or unparented-on-dispose warning occurs

### Requirement: RenderHoldOverlay captures and restores live widget pixels
`RenderHoldOverlay` SHALL capture mapped drawable child pixels scaled by `scale_factor`, display them via a non-interactive cover, hide the live child via paired opacity, and restore it on every clear, reveal, dispose, or failed capture. It MUST check direct-child and cover-parent preconditions before `snapshot_child` or `remove_overlay`.

#### Scenario: Successful hold shows captured native pixels
- **WHEN** the live child is mapped, drawable, has positive bounds, and a renderer can produce a texture from `snapshot_child`
- **THEN** the overlay displays a non-interactive cover containing the captured child pixels scaled cleanly for the surface `scale_factor`
- **AND** the live child is hidden only while the cover is visible

#### Scenario: Failed capture leaves child visible
- **WHEN** the live child is unmapped, undrawable, empty, missing a renderer, not a direct child of the overlay, or otherwise cannot be captured
- **THEN** the hold request fails without showing a stale cover or emitting `Gtk-CRITICAL`
- **AND** the live child remains fully visible and interactive according to its original state

#### Scenario: Cleanup restores opacity on every exit
- **WHEN** the hold is cleared, the owner is dropped (even if the cover was already removed), the child changes, reveal completes, or a later hold supersedes the current one
- **THEN** the live child opacity or equivalent visibility state is restored exactly once without GTK warnings
- **AND** the cover texture is hidden or cleared so stale pixels cannot remain visible

#### Scenario: Cover cannot steal input
- **WHEN** the cover is visible during a hold
- **THEN** pointer, keyboard, focus, and accessibility behavior continue to belong to the underlying live widget or surrounding app as before
- **AND** the cover is not targetable as an independent control

### Requirement: Public documentation and tests prove widget behavior
Every public item in `gtk-lush-widgets` SHALL keep `#![forbid(unsafe_code)]`, `#![deny(missing_docs)]`, and unit/property/widget tests appropriate to its surface. Widget-backed tests for `ClipBin` and `RenderHoldOverlay` MUST execute in the headless widget harness rather than sitting unexecuted behind `#[ignore]` stubs in `src/`.

#### Scenario: Missing public docs fail the crate
- **WHEN** a public widget, property, method, state, or error type is added without documentation
- **THEN** the crate fails to build under its lint configuration

#### Scenario: ClipBin widget tests cover geometry
- **WHEN** the headless `gtk_lush_adoption` widget lane runs
- **THEN** tests cover `ClipBin` empty, populated, constrained, `request_mode`, child replacement, and clip behavior without `#[ignore]` stubs

#### Scenario: RenderHoldOverlay widget tests cover lifecycle
- **WHEN** the headless `gtk_lush_adoption` widget lane runs
- **THEN** tests cover `RenderHoldOverlay` capture, HiDPI scale, failed capture, invalid parent, warm-under-cover, early reveal, drop cleanup with/without cover, opacity restoration, and non-targetable cover behavior without `#[ignore]` stubs

#### Scenario: README teaches visual proof limits
- **WHEN** the README is rendered
- **THEN** it explains that render-hold preserves already-rendered native pixels temporarily
- **AND** it warns that screenshot/pixel proof is still required for toolkit-rendered effects
