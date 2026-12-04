# Spec Delta: gtk-lush-widgets

## MODIFIED Requirements

### Requirement: ClipBin yields minimum size and clips its child
`ClipBin` SHALL be a single-child GTK widget reporting zero minimum size, delegating `request_mode`, natural size capped by optional `max-width` (`-1` uncapped), and natural baseline to its child, allocating within bounds, and clipping child snapshots. `single_child` replacement MUST keep internal state consistent before parent callbacks run.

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

#### Scenario: Optional max-width caps horizontal size without clipping uncapped bins
- **WHEN** `ClipBin:max-width` is set to a non-negative pixel bound `M` while its child measures wider than `M` inside a horizontal `GtkBox`
- **THEN** `ClipBin` reports horizontal minimum `0` and natural size at most `M`, allocates the child at least its horizontal minimum while clipping snapshots to `M`, and preserves `-1` as the uncapped default
- **AND** pure `clip_geometry.rs` bounds are verified by unit/property tests and Kani harnesses
