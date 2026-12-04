# editor-minimap Specification

## Purpose
Provide a toggleable editor minimap that mirrors document state, shows semantic navigation markers, and supports viewport-aware navigation without changing the surrounding window layout.

## Requirements

### Requirement: Users can toggle the editor minimap
The system SHALL provide a persistent minimap preference and window action that show or hide a minimap on eligible editor pages. When enabled, the minimap SHALL appear on the right edge of supported editor pages without changing the outer workspace or properties sidebar visibility model.

#### Scenario: Enable the minimap for a supported document
- **WHEN** the user enables the minimap while the active editor page supports it
- **THEN** the active editor page shows a minimap on its right edge
- **AND** later editor pages in the same enabled state also show the minimap when they support it

#### Scenario: Minimap preference persists across sessions
- **WHEN** the user closes LushText with the minimap enabled and later reopens the app
- **THEN** supported editor pages restore with the minimap visible
- **AND** unsupported pages keep the preference enabled without forcing the minimap to appear

### Requirement: Minimap preferences stay grouped on the Editor page
The system SHALL expose minimap-specific preferences in a dedicated `Minimap` group on the existing `Editor` preferences page. The system MUST NOT add a top-level `Minimap` preferences page while the minimap preference surface contains only the minimap visibility control and the long-line marker visibility control.

#### Scenario: Editor page shows minimap controls together
- **WHEN** the user opens Preferences and views the `Editor` page
- **THEN** the page contains a `Minimap` group
- **AND** that group contains the `Show Minimap` control
- **AND** that group contains the `Show Long-Line Markers` control

#### Scenario: Long-line marker preference defaults off
- **WHEN** LushText starts with default settings
- **THEN** the `Show Long-Line Markers` preference is disabled
- **AND** enabling the minimap does not automatically enable long-line markers

### Requirement: The minimap stays synchronized with the active document
The system SHALL render the minimap from the same active editor buffer and SHALL keep its viewport indication synchronized with document scrolling and editing. The minimap MUST remain read-only and MUST NOT become a second editable text surface.

#### Scenario: Scrolling the editor updates the minimap viewport
- **WHEN** the user scrolls the active editor page
- **THEN** the minimap updates its viewport indicator to the corresponding document region
- **AND** the minimap continues to represent the same document content as the editor

#### Scenario: Editing the document refreshes the minimap
- **WHEN** the user changes the active document text
- **THEN** the minimap refreshes to reflect the updated document shape
- **AND** the user cannot place a text cursor or type into the minimap itself

### Requirement: The minimap shows a clear viewport overlay
The system SHALL render the native `GtkSourceMap` rectangular semi-transparent viewport highlight inside the minimap so users can see which portion of the document is currently visible in the main editor. The highlight SHALL preserve the existing neutral editor-chrome fill, border, sizing, and interaction behavior. LushText MUST NOT replace the visible native highlight with an app-owned duplicate or restyled substitute for this behavior. The highlight SHALL remain visible whenever the minimap itself is visible, MUST NOT use system accent color styling, and MUST remain visually subordinate to semantic markers such as bookmarks, search matches, modified lines, and long-line warnings.

#### Scenario: Viewport overlay tracks the visible region during scrolling
- **WHEN** the user scrolls the active editor page while the minimap is visible
- **THEN** the minimap updates the native viewport highlight position to the corresponding document region
- **AND** the highlight remains visually distinct from semantic markers behind it
- **AND** the highlight does not use system accent color styling

#### Scenario: Viewport overlay fills the minimap when the full document is visible
- **WHEN** the active document fits entirely within the editor viewport and the minimap is enabled
- **THEN** the minimap remains visible
- **AND** the native viewport highlight expands to indicate that the full document is currently visible
- **AND** the expanded highlight remains neutral and visually calm rather than appearing as an accent-colored block

#### Scenario: Native viewport effect is not replaced
- **WHEN** the minimap is visible for a supported document
- **THEN** users see the existing native `GtkSourceMap` viewport highlight effect
- **AND** no second visible viewport overlay duplicates or hides that native effect
- **AND** minimap click and drag navigation continue to use the normal source-map interaction path

### Requirement: Users can navigate from the minimap
The system SHALL let users navigate the active document from the minimap by clicking or dragging inside it. Minimap navigation SHALL move the main editor viewport to the corresponding document position and SHALL keep editor focus behavior consistent with normal document interaction.

#### Scenario: Clicking the minimap jumps to a document region
- **WHEN** the user clicks a position in the minimap
- **THEN** the active editor scrolls to the corresponding document region
- **AND** the editor remains the primary editing surface after the jump

#### Scenario: Dragging inside the minimap scrolls continuously
- **WHEN** the user drags through the minimap
- **THEN** the active editor viewport follows that drag through the document
- **AND** the minimap viewport indicator updates continuously during the drag

### Requirement: The minimap shows semantic navigation markers
The system SHALL render visually distinguishable semantic markers in the minimap for editor-local navigation signals. The default supported marker set SHALL include bookmarks, active in-tab search matches, and modified-since-save line regions. Lines above the minimap warning threshold SHALL be represented by long-line warning markers only when the user enables the long-line marker preference. Semantic marker positions SHALL be projected from the same rendered `GtkSourceMap` geometry used by the minimap content, including top margin, dynamic EOF overscroll, and allocation changes. Semantic markers MUST NOT be spread across blank EOF overscroll tail space when their corresponding document lines render above that tail. No marker kind SHALL have a count cap: every bookmark, search match, modified-since-save line and enabled long line on a line the minimap currently shows SHALL be represented in the strip, at any marker count.

#### Scenario: Bookmarks appear in the minimap
- **WHEN** the active editor page contains bookmarks
- **THEN** the minimap shows bookmark markers at the corresponding document regions
- **AND** removing a bookmark removes its minimap marker

#### Scenario: Active search matches appear in the minimap
- **WHEN** the user has an active in-tab search with one or more matches in the editor
- **THEN** the minimap shows search-match markers at the corresponding regions
- **AND** clearing or closing the in-tab search removes those search markers

#### Scenario: Search markers respect EOF overscroll geometry
- **WHEN** the active editor page has dynamic EOF overscroll
- **AND** an active in-tab search produces markers for document lines above the final rendered content line
- **THEN** search-match markers align with the corresponding rendered minimap content regions
- **AND** search-match markers do not extend into the blank EOF overscroll tail below the rendered document content

#### Scenario: All semantic marker categories share source-map projection
- **WHEN** the active editor page shows bookmark, search-match, modified-since-save, and enabled long-line warning markers
- **THEN** each marker category is positioned using the same source-map layout geometry
- **AND** resizing or reallocation refreshes marker positions without changing which semantic lines are marked

#### Scenario: Modified-since-save markers clear after save
- **WHEN** the user edits a document and then saves it successfully
- **THEN** the minimap removes modified-since-save markers for those saved changes
- **AND** later unsaved edits create new modified markers again

#### Scenario: Long-line markers stay hidden by default
- **WHEN** the active document contains lines longer than the minimap warning threshold
- **AND** the minimap is enabled
- **AND** the long-line marker preference is disabled
- **THEN** the minimap does not show long-line warning markers for those regions

#### Scenario: Enabled long-line markers flag long lines
- **WHEN** the active document contains lines longer than the minimap warning threshold
- **AND** the minimap is enabled
- **AND** the long-line marker preference is enabled
- **THEN** the minimap shows long-line warning markers for those regions
- **AND** shortening those lines removes the corresponding warnings

#### Scenario: Disabling long-line markers removes existing warnings
- **WHEN** long-line warning markers are visible in the minimap
- **AND** the user disables the long-line marker preference
- **THEN** the minimap removes long-line warning markers
- **AND** bookmark, search-match, and modified-since-save markers remain governed by their existing behavior

#### Scenario: Matches past the former cap are drawn
- **WHEN** a document has 131,072 search matches on alternating lines and the map is scrolled to its last lines
- **THEN** the strip draws search markers on the rows that show those lines, as it does at the top of the document

#### Scenario: Markers follow the map when it scrolls
- **WHEN** the editor scrolls a document taller than the map, so the map scrolls too
- **THEN** the strip's rendered marker pixels move with the map content in the same frame and match a fresh projection of the visible lines

### Requirement: Minimap availability adapts to high-cost documents without hiding enabled supported tabs
The system SHALL keep the minimap visible on supported editor pages whenever the user's minimap preference is enabled, including when the full document already fits inside the editor viewport. The system SHALL suppress the per-tab minimap instance only in two cases:
- the document scale policy disables the minimap for the active document, because of total size, paragraph length or batch density;
- another unsupported editor state prevents a safe minimap presentation.

Availability MUST be decided from the document's paragraph profile before any `GtkSourceMap` is attached to the document's view. It MUST NOT wait for a post-attach layout analysis. Suppressing the minimap for one document MUST NOT silently disable the user's saved minimap preference for other eligible documents.

#### Scenario: Fully visible document still keeps the minimap visible
- **WHEN** the active document fits entirely inside the current editor viewport and the minimap preference is enabled
- **THEN** the editor page still renders the minimap for that document view
- **AND** the saved minimap preference remains enabled for other supported documents

#### Scenario: Large document keeps the preference but disables the minimap
- **WHEN** the user opens or focuses a document whose scale policy disables the minimap
- **THEN** the editor page does not render the minimap for that document
- **AND** the user receives feedback that the minimap is unavailable for the current document, naming size or line length as the reason

#### Scenario: Giant paragraph never reaches a map
- **WHEN** a small document whose longest paragraph exceeds the minimap paragraph threshold is opened with the minimap preference enabled
- **THEN** no `GtkSourceMap` is attached to its view at any point during load or publication, on the chunked installation path and on the direct path below the synchronous installation threshold alike

#### Scenario: Edit makes the minimap unavailable
- **WHEN** an edit creates a paragraph longer than the minimap paragraph threshold in a document whose minimap is visible
- **THEN** the map instance is retired before the edit's signal emission returns, so it never lays out the new paragraph
- **AND** it is not re-attached for the rest of the document session

### Requirement: Large minimap analysis yields and rejects stale generations
For documents within the existing minimap-supported tier, wrapped-layout and long-line analysis SHALL use cached evidence or bounded GTK snapshot or iterator slices. No scheduled turn may inspect more than the configured character or item budget, and every analysis session MUST carry editor lifetime and minimap-analysis generation. Buffer edits, wrap changes, marker preferences, file replacement, or page teardown MUST invalidate stale analysis before another slice or projection is accepted.

#### Scenario: Wrapped many-short-line document exceeds one slice
- **WHEN** the minimap is enabled with wrapping for a supported multi-megabyte document containing many short lines
- **THEN** layout analysis runs over bounded GTK turns rather than scanning the complete buffer in one callback
- **AND** the minimap remains visible while supported analysis reaches its current terminal state

#### Scenario: Edit supersedes active analysis
- **WHEN** the document changes after one or more analysis slices but before terminal publication
- **THEN** the stale generation stops before applying layout or marker results
- **AND** only the latest generation may update minimap availability, cache, or warnings

#### Scenario: Long-line markers reuse bounded current evidence
- **WHEN** optional long-line warnings and wrapped-layout availability require overlapping document analysis
- **THEN** they reuse current cached or sliced evidence instead of performing separate full-buffer scans or copies
- **AND** disabling markers releases marker-only state without invalidating unrelated minimap features

#### Scenario: Unsupported size tier remains explicit
- **WHEN** a document exceeds the existing minimap-supported file-size tier
- **THEN** the editor keeps the saved minimap preference and shows the existing unavailable feedback
- **AND** the bounded-analysis workflow does not introduce a new lower byte-only hide threshold

### Requirement: Focus Mode temporarily hides the minimap
The system SHALL suppress editor minimap rendering while Focus Mode is active, regardless of the user's saved minimap preference. Focus Mode MUST NOT change the saved minimap preference, and normal minimap availability MUST resume when Focus Mode exits.

#### Scenario: Enabled minimap hides while focused
- **WHEN** the user's minimap preference is enabled and a supported editor page shows the minimap
- **AND** the user enters Focus Mode
- **THEN** the minimap is hidden
- **AND** the saved minimap preference remains enabled

#### Scenario: Minimap restores after focus
- **WHEN** Focus Mode is active after hiding an enabled minimap
- **AND** the user exits Focus Mode
- **THEN** the minimap renders again for supported editor pages
- **AND** unsupported editor pages continue to follow normal minimap availability rules

#### Scenario: Disabled minimap remains disabled after focus
- **WHEN** the user's minimap preference is disabled
- **AND** the user enters and exits Focus Mode
- **THEN** the minimap remains disabled

### Requirement: Minimap viewport follows settled editor geometry after width changes
The system SHALL keep the minimap viewport overlay synchronized with the active editor's settled visible buffer range after layout-driven width changes. Sidebar show/hide, compact surface arbitration, editor width-only allocation changes, word-wrap reflow, and end-of-file overscroll recalculation MUST NOT leave the minimap viewport overlay using stale pre-transition geometry. The minimap's wrapping and viewport projection policy MUST be explicit enough that the overlay corresponds to the main editor viewport even when the minimap content uses a different wrap mode from the editor view.

#### Scenario: Sidebar toggle preserves viewport correspondence
- **WHEN** the minimap is enabled for the active document
- **AND** word wrap is enabled
- **AND** the workspace sidebar is shown or hidden at a width where it changes the editor allocation
- **THEN** after layout settles, the minimap viewport overlay corresponds to the active editor's visible buffer range
- **AND** the overlay is not positioned from stale pre-toggle adjustment geometry

#### Scenario: Width-only allocation refreshes the minimap viewport
- **WHEN** the active editor's width changes without a corresponding editor height change
- **AND** that width change can alter wrapping, visible-line geometry, or scroll adjustment ranges
- **THEN** the minimap viewport overlay is refreshed after the new editor and source-map allocations settle
- **AND** semantic minimap markers continue to use the refreshed source-map geometry

#### Scenario: Wrapping policy does not create viewport drift
- **WHEN** the main editor and minimap use different wrap modes
- **AND** the window width changes enough to reflow wrapped editor lines
- **THEN** the minimap viewport overlay still represents the main editor's settled visible buffer range under the chosen projection policy
- **AND** the user does not see the viewport indicator jump solely because the minimap retained a stale logical-to-visual mapping

#### Scenario: Word-wrap-disabled control remains stable
- **WHEN** word wrap is disabled for the active editor
- **AND** the workspace sidebar is shown or hidden while the minimap is visible
- **THEN** the minimap viewport overlay remains aligned with the active editor's visible buffer range after layout settles
- **AND** any residual viewport drift is not hidden by word-wrap-specific assumptions

### Requirement: Minimap top content remains visible after shell reflow
The minimap SHALL keep the first rendered minimap content visible and unclipped when the active editor is at the top of the document. Width-only shell reflow, workspace sidebar show/hide, document-properties presentation changes, word-wrap changes, style changes, and dynamic overscroll refreshes MUST NOT leave the minimap's top content hidden under its border or clipped by stale source-map geometry.

#### Scenario: Sidebar hide keeps minimap top line visible
- **WHEN** the minimap is enabled for a supported document
- **AND** the active editor is scrolled to the top of the document
- **AND** the workspace sidebar is hidden at a width where the editor allocation changes
- **THEN** the minimap's first rendered content line remains visible below the minimap's top edge
- **AND** the main editor's first visible line remains line one

#### Scenario: Sidebar show keeps minimap top line visible
- **WHEN** the minimap is enabled for a supported document
- **AND** the active editor is scrolled to the top of the document
- **AND** the workspace sidebar is shown at a width where the editor allocation changes
- **THEN** the minimap's first rendered content line remains visible below the minimap's top edge
- **AND** the minimap viewport overlay corresponds to the main editor's top visible range after layout settles

#### Scenario: Width-only reflow refreshes top anchoring
- **WHEN** the active editor's width changes without a corresponding height change
- **AND** the editor was already vertically anchored at the top
- **THEN** the editor and minimap refresh top anchoring after the new allocation settles
- **AND** no stale vertical adjustment or source-map projection clips the minimap's top content

#### Scenario: Theme and wrap controls do not hide top content
- **WHEN** the minimap is visible at the top of the document
- **AND** the user switches between light and dark style preference or enables/disables word wrap
- **THEN** the minimap top content remains visible and unclipped after the style and layout settle
- **AND** semantic markers continue to project from the refreshed source-map geometry

### Requirement: Minimap geometry exposes bounded visual anchors
The minimap SHALL provide bounded geometry anchors for automation and visual smoke without exposing document contents. Anchors MUST include enough information to prove minimap shell bounds, source-map bounds, top content inset, viewport overlay bounds, marker-strip bounds, and scroll/top state.

#### Scenario: Automation can identify minimap bounds
- **WHEN** Automation1 visual geometry state is requested while the minimap is visible
- **THEN** it reports bounded minimap shell, source-map, viewport-overlay, and marker-strip rectangles in the documented coordinate space
- **AND** it does not expose minimap-rendered text or document body content

#### Scenario: Hidden minimap reports absence explicitly
- **WHEN** Automation1 visual geometry state is requested while the minimap is disabled, too large, evicted, or focus-suppressed
- **THEN** the minimap geometry entry records the unavailable state
- **AND** visual smoke can distinguish intentional absence from missing geometry data

### Requirement: Minimap widget tests cover logical top-edge invariants
The project SHALL provide widget-level regression coverage for minimap top anchoring and width reflow. These tests SHALL assert logical geometry, allocation, scroll adjustment, and marker projection state without depending on compositor pixels.

#### Scenario: Top scroll stays anchored across sidebar toggle
- **WHEN** a widget test creates a real window with minimap enabled and the active editor at the top of a long document
- **AND** it toggles workspace sidebar visibility
- **THEN** the source view vertical adjustment remains at its lower bound after layout settles
- **AND** the minimap source-map allocation remains positive and refreshed

#### Scenario: Mid-file reflow does not jump document range
- **WHEN** a widget test scrolls a minimap-enabled editor to a representative middle line
- **AND** shell reflow changes the editor width
- **THEN** the visible start line remains within the existing accepted tolerance
- **AND** minimap marker bounds remain projectable through the source-map geometry

### Requirement: Native minimap highlight remains stable during sidebar animation frames
The native minimap viewport highlight SHALL remain rendered-pixel stable while
workspace-sidebar show and hide animations are in progress. The implementation
MUST preserve the existing native `GtkSourceMap` highlight effect, styling,
interaction behavior, marker layering, and final settled geometry. The
implementation MUST NOT replace the highlight with an app-owned drawing, restyle
or recolor the highlight, or treat final settled correctness as sufficient when
sampled animation frames show drift. During a detected width-reflow burst,
LushText MAY use `gtk-lush-widgets::RenderHoldOverlay` or a documented
compatibility adapter to show a snapshot of the last already rendered native map
pixels, provided the hold is removed after the settle repair or early user
reveal, restores the live source map on every exit path, and never introduces a
new highlight appearance.

#### Scenario: Sidebar show preserves native highlight rows during animation
- **WHEN** the minimap is enabled for a supported document
- **AND** the active editor is scrolled to the top of the document
- **AND** word wrap and the current window width make the workspace-sidebar show animation change editor width
- **THEN** every sampled animation frame keeps the native minimap viewport top edge within the declared row tolerance
- **AND** sampled frames keep the first rendered minimap content row within the declared tolerance
- **AND** the final settled frame still satisfies the existing minimap top-content and viewport-overlay requirements

#### Scenario: Sidebar hide preserves native highlight rows during animation
- **WHEN** the minimap is enabled for a supported document
- **AND** the active editor is scrolled to the top of the document
- **AND** word wrap and the current window width make the workspace-sidebar hide animation change editor width
- **THEN** every sampled animation frame keeps the native minimap viewport top edge within the declared row tolerance
- **AND** sampled frames keep the first rendered minimap content row within the declared tolerance
- **AND** the final settled frame still satisfies the existing minimap top-content and viewport-overlay requirements

#### Scenario: App geometry cannot excuse rendered native drift
- **WHEN** Automation1 reports stable or expected minimap geometry during a sidebar animation
- **AND** screenshot-derived pixel anchors show the native minimap highlight or another scenario-declared anchor drifting outside tolerance
- **THEN** the minimap animation invariant fails
- **AND** the failure preserves bounded app-vs-rendered diagnostics for review

#### Scenario: Native effect remains unchanged
- **WHEN** the animation-frame minimap fix is active
- **THEN** the minimap continues to use the native `GtkSourceMap` viewport highlight for visible presentation
- **AND** any temporary freeze during width reflow is a copy of the native rendered map pixels rather than a replacement drawing
- **AND** minimap navigation, read-only behavior, marker layering, focus behavior, and final settled appearance remain unchanged from the existing native effect

#### Scenario: Animation stability does not depend on marker recomputation
- **WHEN** semantic minimap markers are present while the workspace sidebar animates
- **THEN** lightweight native source-map geometry stays synchronized for the rendered viewport highlight during sampled frames
- **AND** expensive semantic marker recomputation MAY remain debounced if markers settle correctly and do not obscure or contradict the native highlight contract

#### Scenario: Render hold restores the live source map
- **WHEN** a native minimap render hold is captured, warmed, revealed,
  superseded, cancelled, or dropped because the editor tab closes
- **THEN** the live source map opacity and visibility are restored
- **AND** no stale captured cover remains visible over the minimap
- **AND** automation-visible minimap state can distinguish an intentional
  in-progress hold from a stuck invisible source map

#### Scenario: User scroll reveals held minimap promptly
- **WHEN** the user scrolls, drags, or clicks the minimap or editor while a
  render hold is waiting for the post-settle reveal
- **THEN** the hold is revealed or cleared promptly
- **AND** the live `GtkSourceMap` handles navigation and viewport updates
  through its normal path

### Requirement: Native minimap highlight remains rendered-pixel stable after width reflow
The minimap SHALL preserve the existing native `GtkSourceMap` viewport highlight effect after sidebar visibility changes, width-only editor reallocations, word-wrap reflow, dynamic overscroll refreshes, and top-of-document anchoring. The system MUST keep the native highlight's rendered top edge, fill, border, neutral styling, interaction behavior, and marker layering; it MUST NOT satisfy this requirement by replacing the native highlight with an app-owned visible overlay. After layout and native source-map frame work settle, screenshot-derived native-highlight anchors SHALL remain stable according to the visual invariant manifest.

#### Scenario: Sidebar hide preserves rendered top anchors at reproduced size
- **WHEN** the minimap is enabled for a supported document at the top of the file
- **AND** word wrap is enabled
- **AND** the window uses the reproduced intermediate geometry around `1822x1272`
- **AND** the workspace sidebar is hidden from its fully shown state
- **THEN** after final sidebar, editor, and minimap allocation settles, the screenshot-derived native viewport top edge remains at the same window-relative y position
- **AND** the screenshot-derived first rendered minimap content row remains at the same window-relative y position
- **AND** app-computed minimap geometry alone cannot satisfy the scenario if the rendered pixels drift

#### Scenario: Sidebar show preserves rendered top anchors at reproduced size
- **WHEN** the minimap is enabled for a supported document at the top of the file
- **AND** word wrap is enabled
- **AND** the window uses the reproduced intermediate geometry around `1822x1272`
- **AND** the workspace sidebar is shown from its fully hidden state
- **THEN** after final sidebar, editor, and minimap allocation settles, the screenshot-derived native viewport top edge remains at the same window-relative y position
- **AND** the screenshot-derived first rendered minimap content row remains at the same window-relative y position
- **AND** the native highlight remains the same neutral `GtkSourceMap` effect rather than a replacement overlay

#### Scenario: Conventional sizes remain controls, not substitutes
- **WHEN** the minimap/sidebar visual matrix runs at conventional sizes such as 720p, 1080p, 1440p, or `1600x1000`
- **THEN** those cases verify the same native rendered-highlight behavior for their geometry
- **AND** passing those sizes does not remove the requirement to run the reproduced intermediate-size case

#### Scenario: Wrap and theme controls preserve the native effect
- **WHEN** the minimap is visible and the sidebar is shown or hidden after layout settles
- **AND** the scenario uses dark theme, light theme, word-wrap enabled, or word-wrap disabled controls
- **THEN** the native viewport highlight remains rendered-pixel stable for that state
- **AND** semantic minimap markers remain visible above or beside the native highlight according to their existing layering contract

### Requirement: Native minimap diagnostics explain rendered slider position
The minimap SHALL expose bounded diagnostic geometry that can explain the native `GtkSourceMap` slider position without becoming the pass/fail oracle for rendered pixels. Diagnostics SHALL include an upstream-informed native-slider estimate derived from public text-view geometry, the map's own visible rect or adjustment state, final allocation, and app-vs-rendered comparison results when screenshot anchors are available.

#### Scenario: Diagnostic estimate includes map visible state
- **WHEN** Automation1 visual geometry is requested while the minimap is visible
- **THEN** the minimap diagnostics include bounded source-map allocation, editor visible-rect summary, map visible-rect or adjustment summary, native-slider estimate, and existing line-projection anchors
- **AND** the diagnostics do not expose document text or minimap-rendered text

#### Scenario: Rendered disagreement is diagnostic failure evidence
- **WHEN** app-computed native-slider diagnostics report a stable y position
- **AND** screenshot-derived native-highlight pixels move outside the declared tolerance
- **THEN** the visual artifact records an app-vs-rendered disagreement
- **AND** the product invariant fails until the rendered pixels are stable

### Requirement: Native minimap animation sync stays responsive
The minimap SHALL keep animation-frame source-map synchronization lightweight
enough that sidebar animation and editor interaction remain responsive. Any work
performed on the frame path MUST avoid full document scans, unbounded text
snapshots, synchronous filesystem work, or repeated marker rebuilds.

#### Scenario: Frame-path sync avoids expensive document work
- **WHEN** a sidebar animation produces repeated editor width allocations
- **THEN** the minimap frame path synchronizes only bounded native source-map geometry and adjustment state
- **AND** long-line scans, search marker collection, bookmark marker rebuilds, and modified-line marker rebuilds remain debounced or otherwise bounded

#### Scenario: Rapid sidebar toggles do not accumulate stale frame callbacks
- **WHEN** the user toggles the workspace sidebar repeatedly before a previous animation fully settles
- **THEN** stale minimap animation-frame callbacks are ignored by generation or visibility checks
- **AND** the final native highlight and editor scroll state remain correct

### Requirement: Native minimap viewport edge keeps its rendered content anchor
The minimap SHALL keep the rendered top edge of the native `GtkSourceMap` viewport highlight stable relative to the first rendered minimap content row when the active editor is anchored at the top of the document. Sidebar show/hide, width-only reflow, word-wrap changes, style changes, and dynamic overscroll refreshes MUST NOT remove, clip, or shift that native top-edge treatment by more than the declared pixel tolerance for the current visual scenario.

#### Scenario: Sidebar show preserves native viewport edge
- **WHEN** the minimap is enabled for a supported document
- **AND** the active editor is scrolled to the top of the document
- **AND** the workspace sidebar is shown at a width where the editor allocation changes
- **THEN** the native minimap viewport highlight top edge remains rendered
- **AND** the first minimap content row remains rendered
- **AND** the vertical delta between those rendered screenshot anchors remains within the declared tolerance

#### Scenario: Sidebar hide preserves native viewport edge
- **WHEN** the minimap is enabled for a supported document
- **AND** the active editor is scrolled to the top of the document
- **AND** the workspace sidebar is hidden at a width where the editor allocation changes
- **THEN** the native minimap viewport highlight top edge remains rendered
- **AND** the first minimap content row remains rendered
- **AND** the vertical delta between those rendered screenshot anchors remains within the declared tolerance

#### Scenario: Theme and wrap controls preserve native edge identity
- **WHEN** the minimap is visible at the top of the document
- **AND** the visual scenario runs in light and dark style preferences with word wrap enabled and disabled
- **THEN** each run finds the native viewport top-edge anchor using the style-appropriate screenshot detector
- **AND** no run accepts viewport fill pixels, minimap background pixels, or semantic marker pixels as a replacement for the top-edge anchor

#### Scenario: Mid-file native highlight remains synchronized
- **WHEN** the minimap is visible and the editor is scrolled to a representative middle document range
- **AND** shell reflow changes the editor width
- **THEN** the native viewport highlight remains synchronized with the settled visible editor range
- **AND** the highlight bounds remain projectable through the same source-map geometry as semantic minimap markers

### Requirement: Wrapped-layout admission uses conservative live bytes
Minimap wrapped-layout analysis SHALL use the existing O(1) conservative live-buffer estimate: the greater of known file bytes and character count multiplied by four, with saturating arithmetic. It MUST NOT scan or copy buffer text merely to classify size. The exact 2 MiB budget MUST remain eligible, and an estimate one byte above the budget MUST enter bounded long-line analysis when wrapping is enabled. The analysis result MUST only feed marker collection. Minimap availability MUST come from the document scale policy alone.

#### Scenario: Multibyte or untitled content exceeds the threshold
- **WHEN** a modified or untitled buffer has no sufficiently large file-size floor but its character count multiplied by four exceeds 2 MiB
- **THEN** wrapped-layout admission starts bounded long-line analysis
- **AND** it does not treat Unicode scalar count as byte count

#### Scenario: Known file size is the conservative floor
- **WHEN** known file bytes exceed the character-derived estimate
- **THEN** the known file size controls wrapped-layout admission
- **AND** the calculation remains O(1)

#### Scenario: Estimate is exactly at the threshold
- **WHEN** the conservative estimate equals the 2 MiB budget
- **THEN** the ordinary eligible path remains available
- **AND** only an estimate above the budget triggers the large-buffer analysis policy

#### Scenario: Arithmetic would overflow
- **WHEN** the character-count estimate cannot be multiplied by four without overflow
- **THEN** saturating arithmetic classifies it conservatively as large
- **AND** no text scan or allocation is introduced

#### Scenario: Wrapping is disabled or generation becomes stale
- **WHEN** wrapping is disabled, the editor is evicted, or the minimap generation changes
- **THEN** existing disabled, eviction, cancellation, and stale-result behavior remains in force
- **AND** no obsolete analysis result changes the minimap

#### Scenario: Analysis does not decide availability
- **WHEN** wrapped-layout analysis is still running or has reported a long wrapped layout
- **THEN** the minimap's visibility is unchanged by that analysis
- **AND** only marker collection uses its result

### Requirement: Minimap fit functions are machine-checked on a stated domain
The project SHALL keep Kani harnesses over the production minimap fit
functions: `fit_native_slider_to_source_map_bounds`, `fit_projected_bounds`,
`expanded_to_min_height`, and `native_slider_estimate_from_inputs`, and over
the integer marker row binning (the row-group walker, the row-run builder and
its whole-pixel minimum-height expansion) that replaced `fit_marker_bounds`.
The harnesses SHALL prove that none of these functions panics for any `f64`
input, including non-finite values, or any `i32` input, and that every
coordinate a function returns is finite. The one exception is the private
`expanded_to_min_height`, whose callers guarantee a finite, non-empty band
that already contains the span: it SHALL be proved on that precondition for
every `f64` minimum height, and a kept `should_panic` harness SHALL show that
it panics on an inverted band.

The fit functions' inputs are GTK widget coordinates and scroll-adjustment
values, which are fractional under scaling and smooth scrolling, so the
functions stay `f64` and their rustdoc states the domain of each property. The
marker row binning takes whole pixels and line numbers only and holds no
floating-point arithmetic. On a whole-pixel domain the harnesses SHALL prove
containment. In that domain every coordinate is an integer with magnitude at
most 2^20, and every minimum height is an integer from 0 to 2^16. They SHALL
prove:

- a returned marker row run or projected rectangle lies inside the
  rendered-content band, `lower <= top < bottom <= upper`, with a positive
  height. Here `lower` is `max(content_top, 0)`, and `upper` is
  `min(content_bottom, h)`, where `h` is the strip height or the target
  height;
- `expanded_to_min_height`, to which the projected fit delegates the minimum
  height, returns a span at least the smaller of the minimum height and the
  band height. This is proved on the smaller whole-pixel domain the solver can
  finish (magnitude at most 2^8, minimum heights from 0 to 2^6), stated in the
  harness and the rustdoc, and a unit test SHALL sample the 2^20 domain; the
  integer row-run expansion SHALL be proved to give the same guarantee on its
  bounded domain;
- `RejectOutside` returns nothing for a span entirely outside the band;
- the fitted native slider keeps its horizontal position and width and lies
  vertically inside the source-map bounds.

When one of these properties fails for general finite `f64` inputs, the
counterexample SHALL be kept as a `should_panic` harness. The function's
rustdoc SHALL then state the whole-pixel domain on which the property is
proved.

#### Scenario: Markers never reach the EOF overscroll tail
- **WHEN** the harness explores every row table, marker-line set and band within its bounded domain
- **THEN** no drawn marker row run's bottom lies below the last rendered content line (`bottom <= min(content_bottom, strip_height)`)

#### Scenario: Non-finite geometry never panics
- **WHEN** any fit function receives NaN or infinite coordinates
- **THEN** it returns without panicking, and it returns no bounds unless every coordinate it returns is finite

### Requirement: Semantic marker lanes sit on whole pixels
The minimap marker strip SHALL draw each semantic marker category in its own
right-anchored lane whose width is a fixed share of the strip width: bookmarks
100%, search matches 82%, modified-since-save regions 64%, and long-line
warnings 46%. Each lane width SHALL be rounded to the nearest whole pixel, with
ties rounded up, and SHALL be at least two pixels. A lane's left edge SHALL be
the strip width minus the lane width. The lane geometry SHALL be computed in
integers in the minimap's pure policy and converted to fractional coordinates
only at the drawing call.

#### Scenario: Lanes on the shipped strip
- **WHEN** the marker strip is 8 px wide
- **THEN** the bookmark, search, modified, and long-line lanes are 8, 7, 5, and 4 px wide
- **AND** their left edges are at 0, 1, 3, and 4 px, so every lane ends at the strip's right edge

#### Scenario: Lanes stay nested inside the strip
- **WHEN** the strip is at least 4 px wide
- **THEN** each lane is within half a pixel of its share, no wider than the strip, and no wider than the lane of the category before it

### Requirement: A live minimap is never detached while its update tick can fire
The system SHALL NOT clear the `view` of a `GtkSourceMap` that may have an update tick armed. This holds on every toolkit, including GtkSourceView 5.22 and later, which no longer logs on such a detach (ledger A32): the retire path stays while any supported runtime predates GtkSourceView 5.22, and because retirement also releases the map. When the minimap must stop projecting a document, the system SHALL retire the map instance: hide its overlay, remove it from the widget tree, and drop it. Removal unrealizes the map and disconnects it from the frame clock, so an armed tick never runs; that toolkit behaviour SHALL be a GTK axiom ledger entry with a probe (A45). A later re-attach SHALL construct a fresh map with its view already set, with LushText's established map configuration, and with the reflow freeze and adjustment guard re-pointed at the new instance. On GtkSourceView earlier than 5.22, a regression test SHALL reproduce the toolkit CRITICAL against the previous detach path before the fix lands. On every toolkit, the regression test SHALL fail on any `Gtk-CRITICAL`, `Gtk-WARNING` or `GLib-GObject-CRITICAL` emitted by the minimap lifecycle.

#### Scenario: Unavailable transition after scrolling emits no CRITICAL
- **WHEN** the user scrolls the editor so that the map arms its update tick, and the minimap becomes unavailable in the same frame
- **THEN** no `Gtk-CRITICAL` or `GLib-GObject-CRITICAL` is emitted during that or any later frame

#### Scenario: Load suspension retires and restores the map
- **WHEN** a large load suspends projections and later completes for a document whose policy allows the minimap
- **THEN** the map used during suspension was retired, not detached in place
- **AND** a fresh map with the editor view attached is shown after completion, with the established minimap geometry invariants intact

#### Scenario: Preference toggled rapidly
- **WHEN** the minimap preference is turned off and on repeatedly while the editor scrolls
- **THEN** every transition completes without toolkit warnings, and at most one map instance is attached to the view

#### Scenario: Retirement on GtkSourceView 5.22
- **WHEN** the editor runs on GtkSourceView 5.22 or later and the minimap becomes unavailable after a scroll
- **THEN** the map is still retired, not detached in place
- **AND** no `Gtk-WARNING` about snapshotting the map's slider without an allocation, and no CRITICAL, is emitted during that or any later frame

### Requirement: A retired native map is released
When the editor retires its native `GtkSourceMap` (the minimap is unavailable, hidden, or suspended for loading), nothing LushText owns SHALL keep the retired map alive: once retirement returns and the main loop has run, the map SHALL be finalized and SHALL no longer be attached to the document's buffer. A retired map SHALL NOT validate, lay out or draw document text afterwards. Retirement SHALL NOT clear a live map's `view` (ledger A32); it unparents the map, which unrealizes it (ledger A45), and drops it. Any helper that refers to the map, such as the reflow freeze, SHALL refer to it weakly.

#### Scenario: Default preference
- **WHEN** an editor is constructed with the minimap preference off and the user types in a long paragraph
- **THEN** no retired map is alive
- **AND** no validation idle runs for a map

#### Scenario: Retired after an edit
- **WHEN** the minimap is retired because an edit made a paragraph too long
- **THEN** a weak reference to the retired map is cleared
- **AND** no `Gtk-CRITICAL` or `GLib-GObject-CRITICAL` is logged

### Requirement: Minimap markers are binned per pixel row
The marker strip SHALL decide what to draw per pixel row of the strip,
inside the rendered-content band. For each row it SHALL read which document
lines the map shows there, through the map's own line geometry, and group
rows that show the same lines. Each marker kind SHALL answer "the first
marker line at or after a line" from its own index. A row group that holds
any marker line of a kind SHALL draw that kind's lane on every pixel row of
the group. Adjacent marked rows of a kind SHALL be drawn as one rectangle.
Rectangles shorter than the minimum marker height SHALL grow to it inside the
band, and rectangles of one kind that then overlap or touch SHALL be merged,
so no pixel of a lane is painted twice. The binning SHALL call each kind's probe at most once per row group
plus once, so its cost depends on the strip height and not on the marker
count. Row tables, runs and the minimum height SHALL be whole pixels in the
pure policy, converted to floating point only at the drawing call. The band
SHALL be rounded outward to whole pixels and clamped to the strip. Bins SHALL
be recomputed when the map scrolls, the strip is resized, the band changes,
or a kind's markers change. The strip SHALL stay decorative and SHALL NOT
become a focus or pointer target.

The pure walker SHALL be proved by Kani on a bounded domain:

- the row table is monotone, and every row is in exactly one group;
- the walker marks exactly the groups whose line range contains a marker
  line, and each marker line inside the band lands in exactly one group;
- no row outside the band is marked;
- it calls the probe at most `groups + 1` times;
- the runs it builds are disjoint, in increasing order, inside the band, and
  at least the smaller of the minimum height and the band height.

#### Scenario: Hidden lines are still represented
- **WHEN** a range of folded, zero-height lines that contains a modified line lies between two strip rows
- **THEN** the row group whose line range contains the folded range draws the modified lane

#### Scenario: Drawing cost does not depend on the marker count
- **WHEN** the same strip draws a document with 2,048 and with 131,072 search matches
- **THEN** each kind's probe is called at most once per row group plus once in both cases

#### Scenario: Marker pixels stay on whole pixels
- **WHEN** a one-pixel marker line is drawn at display scale 1
- **THEN** its rectangle is two whole pixels tall, inside the rendered-content band, with no anti-aliased partial row

### Requirement: Modified-since-save lines are tracked without a count
The system SHALL track modified-since-save lines with a buffer-attached
representation that moves with the text and has no count cap: a `GtkTextTag`
without properties, applied over the lines an insertion or deletion touches.
A restored draft SHALL mark every line of the buffer. A transition to the
saved state, and every load, buffer replacement, local-history restore and
memory eviction that clears the markers today, SHALL clear them in the same
dispatch, by swapping in a fresh tag. The old tag's toggles SHALL be removed
in low-priority, generation-guarded slices, each bounded by a count of
toggles and within `B_INTERACT_US`. A tag still retiring when another swap
happens SHALL stay queued until it is retired. Each retired tag SHALL then be
removed from the tag table, and disposing the editor SHALL cancel the
retirement. Tracking SHALL NOT create undo entries, change
layout, or reach saved, draft or local-history text. Programmatic buffer
replacement SHALL keep suspending tracking exactly as before.

#### Scenario: Edits past the former cap are marked
- **WHEN** the user has edited 2,048 separate lines and edits another line further down
- **THEN** the minimap shows a modified marker for the new edit

#### Scenario: A restored draft shows every line modified
- **WHEN** a draft of 131,072 lines is restored into an editor with the minimap visible
- **THEN** every strip row that shows document lines draws the modified lane, with no sampled gaps

#### Scenario: Saving clears markers at once without a long dispatch
- **WHEN** a document with 131,072 separate modified runs is saved
- **THEN** the modified markers disappear in the save's terminal dispatch
- **AND** no dispatch that removes the old tracking exceeds `B_INTERACT_US`

#### Scenario: Tracking leaves no trace in the document
- **WHEN** the user edits, undoes and saves a tracked document
- **THEN** the undo history holds only the text edits, and the saved bytes are exactly the buffer text

### Requirement: Search markers never force a synchronous scan
The minimap SHALL read search markers from the in-tab search context's
synchronous probe only after the context reports a completed scan. It SHALL
redraw the strip when the scan completes. No minimap dispatch SHALL call a
probe of the live search context that scans unscanned text synchronously. Time to the first
in-band search marker SHALL be measured against the base revision on an
ordinary, a sparse and a dense document. If it is later by more than one
reference frame on any of them, the minimap SHALL also fill the search bins
of the rows it shows before the scan completes, without blocking a dispatch
past `B_INTERACT_US` and without a request a query change can leave
unanswered: it SHALL search a bounded private copy of the text those rows
show, with the same query and options, and use the scan's results once the
scan completes. Where the base revision is earlier only through a dispatch
over `B_INTERACT_US`, the difference SHALL be recorded as an exception with
both figures.

#### Scenario: Sparse matches in a large document
- **WHEN** the user searches a 262,144-line document whose only match is on its last line
- **THEN** no minimap dispatch exceeds `B_INTERACT_US`
- **AND** the search marker appears once the scan completes and the map shows that line

#### Scenario: Every match is drawn after the scan
- **WHEN** the scan of a query with 131,072 matches completes
- **THEN** every strip row that shows a matching line draws the search lane

### Requirement: Long-line markers keep every long line
The minimap's long-line analysis SHALL retain every line above the warning
threshold that it inspects, with no count cap. The retained list is bounded
by the document, at most one entry per line longer than the threshold, and
analysis runs only while the document scale policy keeps the minimap
available. Marker visibility SHALL keep following the long-line preference.

#### Scenario: Long lines past the former cap are marked
- **WHEN** long-line markers are enabled for a document with 65,536 long lines and the map is scrolled to its end
- **THEN** the strip draws long-line markers on the rows that show those lines

### Requirement: The native minimap draws no unallocated slider
On every supported toolkit, the native `GtkSourceMap` and its slider SHALL be allocated in every frame in which they are snapshotted, while the map is shown, hidden, retired, re-attached, or reflowed. GTK SHALL never log `Trying to snapshot GtkSourceMapSlider … without a current allocation` for a LushText editor. If a toolkit change lets the slider be snapshotted unallocated, the change that adopts that toolkit SHALL isolate the behaviour as a ledger axiom with a probe before fixing LushText at the cause. Warning filters SHALL NOT be widened instead.

#### Scenario: Minimap-on editor tests on GTK 4.24
- **WHEN** the widget suite runs on GTK 4.24 / GtkSourceView 5.22 with the minimap enabled
- **THEN** no `GtkSourceMapSlider` snapshot warning appears in any shard's output

### Requirement: A reflow repair never undoes a scroll made during the burst
The settled repair of a passive width reflow SHALL restore the top edge only when the viewport has not been scrolled since the burst began. A scroll the user, the application or GTK's own navigation makes while the burst is pending (opening at a line, search navigation, a scroll wheel, a direct `GtkTextView` mark scroll) MUST survive the repair, and the editor's rest state MUST then record that it is no longer at the top. A GTK-preserved offset at the top MUST still return to the top.

#### Scenario: Scroll while the minimap appears or hides
- **WHEN** the editor rests at the top of a 2,000-line document
- **AND** a passive width reflow begins (the minimap is hidden or shown)
- **AND** the view is scrolled to line 1,000 before the burst settles
- **THEN** after the settle and a further 600 ms the editor still shows line 1,000

#### Scenario: A kept scroll survives later reflows
- **WHEN** a scroll to line 1,000 made during a passive width burst was kept by the settle
- **AND** a later width reflow and a later height-only change of the editor each settle
- **THEN** the editor still shows line 1,000 after each of them

#### Scenario: A kept scroll survives a minimap refresh while hidden
- **WHEN** the minimap is hidden and a scroll to line 1,000 is made during a passive width burst
- **AND** a minimap refresh runs while that burst is pending, cancelling its settle
- **AND** a later width reflow and a later height-only change of the editor each settle
- **THEN** the editor still shows line 1,000 after each of them

#### Scenario: Scroll on a starved main loop
- **WHEN** the minimap overscroll test runs with its process and two busy loops pinned to one CPU
- **THEN** its "stays scrolled to the middle" precondition holds on 20 consecutive isolated runs

#### Scenario: Top anchor still repaired after reflow
- **WHEN** the editor rests at the top and only a width reflow moves the vertical value
- **THEN** after the settle the editor's first visible line is line one

### Requirement: An editor presented at the top rests exactly at the top
An editor whose document is presented at its first line SHALL rest with its vertical adjustment at `lower` (within the rest state's 0.5 px edge epsilon) once presentation and its passive width bursts have settled, whatever the number of CPUs the process may use. The top-anchor repair MUST therefore be armed for the first reflow after presentation.

#### Scenario: Presented at the top on a four-CPU host
- **WHEN** a 2,000-line document is presented at its first line in the CI image limited to four CPUs
- **AND** presentation and its width bursts have settled
- **THEN** the editor's vertical value equals its `lower` within 0.5 px
- **AND** the first visible line is line one, unclipped

#### Scenario: Presented at the top in a real window
- **WHEN** a 2,000-line file is opened from disk into a `LushtextWindow` the way a user opens it, with word wrap off and the minimap shown, in the CI image limited to four CPUs
- **AND** no test code writes the editor's adjustments
- **THEN** the editor rests at `lower` within 0.5 px after it settles

### Requirement: Top-anchor tests assert the exact rest state
A reflow-repair or top-anchor widget test that relies on the editor resting at the top, or asserts that a repair restored the top, SHALL assert that the vertical value equals `lower` within the rest state's 0.5 px edge epsilon, never a wider pixel tolerance.

#### Scenario: Reflow repair guard starts at rest
- **WHEN** the top-anchor repair guard begins its reflow burst
- **THEN** its precondition has checked that the vertical value equals `lower` within 0.5 px
- **AND** a fixture that leaves the editor off the top fails that precondition, not the repair assertion

#### Scenario: Reflow repair guard ends at rest
- **WHEN** the top-anchor repair guard's settle has run
- **THEN** it asserts that the vertical value equals `lower` within 0.5 px
- **AND** a repair that leaves the view a few pixels below the top fails it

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
