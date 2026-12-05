# Spec Delta: visual-geometry-invariants

## MODIFIED Requirements

### Requirement: Zoomed minimap and editor geometry are proved by screenshot anchors
The visual invariant `zoom-minimap-and-editor-geometry` SHALL be defined by `scripts/visual-geometry-scenarios/minimap-zoom-invariants.json` covering `50%`, `110%`, and `200%` zoom plus custom-font and light/dark modes, proving minimap width invariance (`<= 160 px`), crisp viewport-highlight pixel alignment, zero horizontal editor overflow, and smooth monotonic zoom transitions across visible edge anchors.

#### Scenario: Non-default zoom and custom font keep minimap width and native slider aligned
- **WHEN** `minimap-zoom-invariants.json` runs across `50%`, `110%`, and `200%` zoom and custom-font cases
- **THEN** `minimap-shell` width stays invariant (`== before.width` and `<= 160 px`)
- **AND** screenshot-derived `native-minimap-viewport-top-edge-row` anchors match within manifest tolerance without horizontal editor overflow or unexpected GTK/renderer warnings

#### Scenario: Zoom animation stream proves monotonic transition without flicker
- **WHEN** the zoom animation stream scenario captures timestamped frames during a zoom step at scrolled or top viewport positions in light and dark schemes
- **THEN** the moving viewport highlight edge anchor (`native-minimap-viewport-top-edge-row` and `native-minimap-viewport-bottom-edge-row`) remains present on every evaluated frame without blank-frame drop, direction reversal, or overshoot past settled geometry

## ADDED Requirements

### Requirement: Smooth viewport indicator preserves sidebar and animation visual invariants
Changes to overlay viewport rendering SHALL continue satisfying `native-minimap-highlight-anchors` and `native-minimap-animation-highlight-anchors` across all five existing sidebar scenarios in both forced light and dark themes.

#### Scenario: Overlay viewport indicator satisfies sidebar highlight anchors
- **WHEN** all existing `minimap-sidebar-*` visual-geometry scenarios run with the transparent native slider and overlay viewport indicator
- **THEN** `native-minimap-viewport-top-edge-row` and `minimap-search-marker-row` pass across light and dark themes and `workspace-sidebar` animation frames without false chrome detection or warning regressions
