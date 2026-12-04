# Spec Delta: editor-minimap

## MODIFIED Requirements

### Requirement: The minimap shows a clear viewport overlay
The system SHALL display a rectangular semi-transparent viewport highlight inside the minimap preserving the neutral editor-chrome fill, border, sizing, and `GtkSourceMap` click/drag interaction, while styling native `.minimap-view slider` ink transparent so a non-targetable overlay indicator renders smoothly over it without accent color styling and below semantic markers.

#### Scenario: Viewport overlay tracks the visible region during scrolling
- **WHEN** the user scrolls the active editor page while the minimap is visible
- **THEN** the minimap updates the viewport highlight position immediately to the corresponding document region
- **AND** the highlight remains visually distinct from semantic markers behind or above it
- **AND** the highlight does not use system accent color styling

#### Scenario: Viewport overlay fills the minimap when the full document is visible
- **WHEN** the active document fits entirely within the editor viewport and the minimap is enabled
- **THEN** the minimap remains visible
- **AND** the viewport highlight expands to indicate that the full document is currently visible
- **AND** the expanded highlight remains neutral and visually calm rather than appearing as an accent-colored block

#### Scenario: Native viewport effect is not replaced
- **WHEN** the minimap is visible for a supported document
- **THEN** `GtkSourceMap` continues owning document rendering, slider allocation geometry, and click/drag navigation
- **AND** transparent `.minimap-view slider` ink lets the overlay indicator present the exact neutral highlight geometry smoothly without double-compositing two visible boxes
- **AND** minimap click and drag navigation continue to use the normal source-map interaction path

### Requirement: Native minimap highlight remains stable during sidebar animation frames
During workspace-sidebar show/hide animations, LushText SHALL keep the rendered minimap viewport highlight pixel-stable across sampled frames without drift, conserving `GtkSourceMap` styling, marker layering, click/drag interaction, and `RenderHoldOverlay` snapshots of `GtkSourceMap` while holding the overlay indicator until the width reflow settles.

#### Scenario: Sidebar show preserves native highlight rows during animation
- **WHEN** the minimap is enabled for a supported document
- **AND** the active editor is scrolled to the top of the document
- **AND** word wrap and the current window width make the workspace-sidebar show animation change editor width
- **THEN** every sampled animation frame keeps the minimap viewport top edge within the declared row tolerance
- **AND** sampled frames keep the first rendered minimap content row within the declared tolerance
- **AND** the final settled frame still satisfies the existing minimap top-content and viewport-overlay requirements

#### Scenario: Sidebar hide preserves native highlight rows during animation
- **WHEN** the minimap is enabled for a supported document
- **AND** the active editor is scrolled to the top of the document
- **AND** word wrap and the current window width make the workspace-sidebar hide animation change editor width
- **THEN** every sampled animation frame keeps the minimap viewport top edge within the declared row tolerance
- **AND** sampled frames keep the first rendered minimap content row within the declared tolerance
- **AND** the final settled frame still satisfies the existing minimap top-content and viewport-overlay requirements

#### Scenario: App geometry cannot excuse rendered native drift
- **WHEN** Automation1 reports stable or expected minimap geometry during a sidebar animation
- **AND** screenshot-derived pixel anchors show the minimap highlight or another scenario-declared anchor drifting outside tolerance
- **THEN** the minimap animation invariant fails
- **AND** the failure preserves bounded app-vs-rendered diagnostics for review

#### Scenario: Native effect remains unchanged
- **WHEN** the animation-frame minimap fix is active
- **THEN** the minimap preserves neutral chrome styling, `13 px` outset width, marker layering, and native `GtkSourceMap` scrubbing
- **AND** any temporary freeze during width reflow holds the underlying `GtkSourceMap` pixels and overlay indicator band in lockstep until settled
- **AND** minimap navigation, read-only behavior, focus behavior, and settled appearance remain consistent with the native effect

#### Scenario: Animation stability does not depend on marker recomputation
- **WHEN** semantic minimap markers are present while the workspace sidebar animates
- **THEN** lightweight minimap geometry remains synchronized for the rendered viewport highlight during sampled frames
- **AND** expensive semantic marker recomputation MAY remain debounced if markers settle correctly and do not obscure or contradict the highlight contract

#### Scenario: Render hold restores the live source map
- **WHEN** a native minimap render hold is captured, warmed, revealed, superseded, cancelled, or dropped because the editor tab closes
- **THEN** the live source map opacity and visibility are restored and any held viewport indicator releases cleanly
- **AND** no stale captured cover remains visible over the minimap
- **AND** automation-visible minimap state can distinguish an intentional in-progress hold from a stuck invisible source map

#### Scenario: User scroll reveals held minimap promptly
- **WHEN** the user scrolls, drags, or clicks the minimap or editor while a render hold is waiting for the post-settle reveal
- **THEN** the hold is revealed or cleared promptly
- **AND** the live `GtkSourceMap` handles navigation and viewport updates through its normal path

### Requirement: Native minimap highlight remains rendered-pixel stable after width reflow
The minimap SHALL preserve rendered viewport highlight alignment after sidebar visibility changes, width-only editor reallocations, word-wrap reflow, dynamic overscroll refreshes, and top-of-document anchoring, keeping the neutral edge treatment, sizing, interaction behavior, and marker layering verified by screenshot anchors after layout settles.

#### Scenario: Sidebar hide preserves rendered top anchors at reproduced size
- **WHEN** the minimap is enabled for a supported document at the top of the file
- **AND** word wrap is enabled
- **AND** the window uses the reproduced intermediate geometry around `1822x1272`
- **AND** the workspace sidebar is hidden from its fully shown state
- **THEN** after final sidebar, editor, and minimap allocation settles, the screenshot-derived viewport top edge remains at the same window-relative y position
- **AND** the screenshot-derived first rendered minimap content row remains at the same window-relative y position
- **AND** app-computed minimap geometry alone cannot satisfy the scenario if the rendered pixels drift

#### Scenario: Sidebar show preserves rendered top anchors at reproduced size
- **WHEN** the minimap is enabled for a supported document at the top of the file
- **AND** word wrap is enabled
- **AND** the window uses the reproduced intermediate geometry around `1822x1272`
- **AND** the workspace sidebar is shown from its fully hidden state
- **THEN** after final sidebar, editor, and minimap allocation settles, the screenshot-derived viewport top edge remains at the same window-relative y position
- **AND** the screenshot-derived first rendered minimap content row remains at the same window-relative y position
- **AND** the highlight retains the exact neutral treatment and outset geometry

#### Scenario: Conventional sizes remain controls, not substitutes
- **WHEN** the minimap/sidebar visual matrix runs at conventional sizes such as 720p, 1080p, 1440p, or `1600x1000`
- **THEN** those cases verify the same rendered-highlight behavior for their geometry
- **AND** passing those sizes does not remove the requirement to run the reproduced intermediate-size case

#### Scenario: Wrap and theme controls preserve the native effect
- **WHEN** the minimap is visible and the sidebar is shown or hidden after layout settles
- **AND** the scenario uses dark theme, light theme, word-wrap enabled, or word-wrap disabled controls
- **THEN** the viewport highlight remains rendered-pixel stable for that state
- **AND** semantic minimap markers remain visible above the viewport highlight according to their existing layering contract

### Requirement: Minimap geometry resynchronizes after editor zoom changes
When `zoom-level` changes, LushText SHALL synchronously predict-rescale mapped `GtkSourceMap` bottom margins with `±1 px` hysteresis (`0 -> 0` preserved) and coalesce settled post-layout A106 geometry and marker resynchronization after zoom bursts, without materializing detached background tabs.

#### Scenario: Scaled bottom margin and markers stay aligned after zoom
- **WHEN** an active mapped document with EOF overscroll is zoomed from `100%` to `150%` or `80%`
- **THEN** after the zoomed frame paints, `sync_minimap_view_geometry` updates the A106 scaled `bottom-margin` and refreshes marker bins
- **AND** the minimap viewport indicator and semantic markers remain aligned with the visible editor lines

#### Scenario: Detached background tabs stay deferred on zoom
- **WHEN** background tabs hold detached placeholder buffers and global zoom changes
- **THEN** zooming does not reattach or lay out detached background tabs
- **AND** each background tab synchronizes its minimap when first mapped

#### Scenario: Zoom burst skips transient margin churn and coalesces settle sync
- **WHEN** the user triggers consecutive zoom steps across a `100% -> 150%` scroll or pinch burst on an active mapped tab
- **THEN** each zoom step predictively rescales non-zero `bottom-margin` immediately from the zoom ratio, suppressing no-op margin rewrites within `±1 px` away from zero, and heavy layout sync runs once after the zoom burst settles

## ADDED Requirements

### Requirement: Minimap viewport indicator tracks scroll immediately and transitions smoothly across zoom
While preserving native `GtkSourceMap` click and drag scrubbing, LushText SHALL render the minimap viewport highlight inside a non-targetable overlay layer with crisp whole-pixel edges that tracks scroll and drag 1:1 immediately and eases smoothly across zoom or reflow transitions, respecting `gtk-enable-animations` and snapping cleanly when unmapped.

#### Scenario: Vertical scroll and minimap drag track without animation lag
- **WHEN** the user scrolls the editor viewport or drags anywhere on `GtkSourceMap` while idle
- **THEN** pointer events continue reaching `GtkSourceMap` without interference
- **AND** the viewport indicator snaps immediately on every frame to the visible editor lines with zero interpolation lag

#### Scenario: Zoom transitions animate monotonically without flicker or transient jumps
- **WHEN** the user steps `zoom-level` between `50%`, `100%`, `150%`, and `200%` on a mapped document with animations enabled
- **THEN** native `.minimap-view slider` ink stays transparent while keeping slider allocation and outset intact
- **AND** the overlay viewport indicator interpolates smoothly from its pre-zoom band to its settled band without collapsing, flickering, or reversing direction mid-transition

#### Scenario: Reduced motion disables viewport indicator interpolation
- **WHEN** `gtk-enable-animations` is `false` and `zoom-level` changes
- **THEN** the viewport indicator updates directly to the target visible-line band without queuing tick animation frames

#### Scenario: Sidebar reflow freezes and dense restyles hold indicator continuity
- **WHEN** a sidebar toggle activates `RenderHoldOverlay` or a dense document runs a paced reveal across zoom
- **THEN** the viewport indicator holds cleanly over the frozen/held map state until settled or revealed, and then eases smoothly to the settled target band

#### Scenario: Tab unmap or hide clears active zoom animations immediately
- **WHEN** an active zoom transition is running and the tab becomes unmapped, switches to background, enters Focus Mode, or hides the minimap
- **THEN** pending tick callbacks and settle timers are cleared immediately without stalling workflow readiness
