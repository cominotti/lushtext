# Spec Delta: editor-minimap

## ADDED Requirements

### Requirement: Minimap typography and width stay invariant across zoom, custom fonts, and text scale
The minimap `GtkSourceMap` SHALL keep its own `BuilderBlocks` typography in CSS pixel units outside `ui/font_zoom.rs`, and its shell container SHALL enforce `minimap-width` as both a minimum floor and a hard maximum width ceiling while keeping the native viewport slider outset visible.

#### Scenario: Minimap width and font stay fixed on zoom-in and zoom-out
- **WHEN** the user zooms the editor to `50%`, `80%`, `110%`, `150%`, or `400%`
- **THEN** `GtkSourceMap` is never registered in `font_zoom` and carries zero `lushtext-font-*` or `lushtext-chrome-font-*` classes (with `.minimap-view` overriding `libgtksourceview-5`'s native font sizing in `px`)
- **AND** the minimap shell allocated width remains invariant relative to `100%` baseline and at most `160 px` without expanding into the editor viewport

#### Scenario: Custom editor font does not inflate the minimap at 100%
- **WHEN** `use-system-font` is disabled and a custom editor font is selected at `100%` zoom
- **THEN** `GtkSourceMap` retains its `BuilderBlocks` font family and pixel-sized layout
- **AND** the minimap width and native viewport slider remain unchanged

#### Scenario: Desktop text-scaling factor leaves minimap geometry intact
- **WHEN** the desktop `text-scaling-factor` increases to `1.5`
- **THEN** `.minimap-view` pixel font sizing keeps the minimap glyphs and container width invariant
- **AND** the native viewport slider's `13 px` horizontal outset remains unclipped inside `minimap_overlay`

### Requirement: Minimap geometry resynchronizes after editor zoom changes
When `zoom-level` changes, LushText SHALL resynchronize minimap geometry, A106 scaled bottom margins, and marker bins for visible mapped editors once the zoomed CSS frame paints, without materializing detached background tabs.

#### Scenario: Scaled bottom margin and markers stay aligned after zoom
- **WHEN** an active mapped document with EOF overscroll is zoomed from `100%` to `150%` or `80%`
- **THEN** after the zoomed frame paints, `sync_minimap_view_geometry` updates the A106 scaled `bottom-margin` and refreshes marker bins
- **AND** the native viewport slider and semantic markers remain aligned with the visible editor lines

#### Scenario: Detached background tabs stay deferred on zoom
- **WHEN** background tabs hold detached placeholder buffers and global zoom changes
- **THEN** zooming does not reattach or lay out detached background tabs
- **AND** each background tab synchronizes its minimap when first mapped
