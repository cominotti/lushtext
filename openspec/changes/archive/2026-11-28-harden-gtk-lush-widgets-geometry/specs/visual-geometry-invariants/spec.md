# Delta Specification: visual-geometry-invariants

## MODIFIED Requirements

### Requirement: Visual proof policy rejects incomplete animation evidence
The visual proof policy SHALL require animation-frame evidence for changes touching native minimap rendering, source-map geometry, editor width reflow, workspace-sidebar animation coordination, `RenderHoldOverlay` (`crates/gtk-lush/widgets/src/render_hold.rs`), animation capture tooling, or proof policy itself, rejecting missing stream mode, intermediate frames, anchors, skew metadata, or failure artifacts.

#### Scenario: Sensitive diff requires animation proof
- **WHEN** a change modifies minimap rendering, source-map geometry, editor-page width reflow, workspace-sidebar animation coordination, `crates/gtk-lush/widgets/src/render_hold.rs`, animation capture tooling, or visual proof policy
- **THEN** proof policy requires a passing native-minimap animation-frame artifact for the relevant scenario
- **AND** a final-settle artifact alone does not satisfy the requirement

#### Scenario: Negative self-tests cover escaped failure classes
- **WHEN** visual proof policy self-tests run
- **THEN** they include negative cases for final-settle-only evidence, screenshot sampling without stream mode, no mapped intermediate PNG, stale frame/sample pairing, missing required anchors, and rendered pixel drift hidden by acceptable app geometry
- **AND** each negative case fails with a stable status and bounded diagnostic detail

#### Scenario: Unsupported host does not count as verified
- **WHEN** the host cannot provide compositor, screenshot, stream capture, image decoding, or Automation1 timing support required for animation proof
- **THEN** the scenario reports a distinct unsupported status with the missing capability
- **AND** skipped animation coverage is not counted as verified for sensitive visual changes

### Requirement: Staged window composition causes no visible layout jump
The visual-geometry lane SHALL capture first-frame vs. composed window chrome (`first-frame-shell-chrome`: header, tab bar, status bar, rail right edge, properties pane left edge) across wide, medium, and compact windows, paired with a deterministic `after-paint` bounds trace. Changes to composition stages, defaults, `ClipBin` (`clip_bin/`), or `single_child.rs` SHALL require this invariant and be flagged visual-sensitive.

#### Scenario: Chrome is identical before and after composition
- **WHEN** the scenario captures the first frame and the composed window's settled frame
- **THEN** every protected chrome region is pixel-identical, and the allowed regions keep their recorded bounds

#### Scenario: Compact restore stays stable
- **WHEN** the scenario runs at a width where the workspace sidebar is collapsed
- **THEN** no rail edge appears in either capture, and the protected chrome regions are pixel-identical

#### Scenario: No intermediate frame moves the chrome
- **WHEN** the per-frame trace runs over an unheld composition at a width where the Open-button breakpoint applies
- **THEN** every recorded chrome bound and the Open button's form are the same at every painted frame

#### Scenario: ClipBin and single_child edits trigger shell chrome proof
- **WHEN** a change modifies `crates/gtk-lush/widgets/src/clip_bin/` or `crates/gtk-lush/widgets/src/single_child.rs`
- **THEN** `is_visual_sensitive()` returns `true` and visual proof policy requires `first-frame-shell-chrome`
