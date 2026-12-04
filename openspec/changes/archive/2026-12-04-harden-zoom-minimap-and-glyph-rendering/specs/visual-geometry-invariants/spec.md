# Spec Delta: visual-geometry-invariants

## ADDED Requirements

### Requirement: Zoomed minimap and editor geometry are proved by screenshot anchors
The visual invariant `zoom-minimap-and-editor-geometry` SHALL be defined by `scripts/visual-geometry-scenarios/minimap-zoom-invariants.json` covering `50%`, `110%`, and `200%` zoom plus custom-font and light/dark modes, proving minimap width invariance (`<= 160 px`), native viewport-highlight pixel alignment, and zero horizontal editor overflow.

#### Scenario: Non-default zoom and custom font keep minimap width and native slider aligned
- **WHEN** `minimap-zoom-invariants.json` runs across `50%`, `110%`, and `200%` zoom and custom-font cases
- **THEN** `minimap-shell` width stays invariant (`== before.width` and `<= 160 px`)
- **AND** screenshot-derived `native-minimap-viewport-top-edge-row` anchors match within manifest tolerance without horizontal editor overflow or unexpected GTK/renderer warnings

### Requirement: Visual proof policy requires zoom geometry proof for font-zoom and minimap changes
The Rust-authoritative visual proof policy (`crates/cargo-gtk-proof/src/policy.rs`) SHALL require a passing `zoom-minimap-and-editor-geometry` proof for changes to `ui/font_zoom*`, `ui/window/zoom/`, `ui/editor_page/minimap/`, `ui/editor_page/formatting.rs`, `ui/theme.rs`, `clip_bin/`, `editor-page.blp`, `style.css`, or `minimap-zoom-invariants.json`.

#### Scenario: Font-zoom or theme change without zoom visual proof is rejected
- **WHEN** a diff modifies `ui/font_zoom.rs`, `ui/font_zoom/policy.rs`, `ui/window/zoom/`, `ui/theme.rs`, or `resources/style/style.css` without a current matching `zoom-minimap-and-editor-geometry` pass
- **THEN** `invowk cmd check visual-proof-policy` fails naming `zoom-minimap-and-editor-geometry`

#### Scenario: Unrelated non-visual changes remain unburdened
- **WHEN** a diff modifies only non-visual backend or documentation files
- **THEN** `zoom-minimap-and-editor-geometry` is not required by `crates/cargo-gtk-proof/src/policy.rs`
