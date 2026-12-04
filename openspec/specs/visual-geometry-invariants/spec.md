# visual-geometry-invariants Specification

## Purpose
Define LushText's same-session visual geometry invariant system so agents and maintainers can prove protected UI regions remain stable while allowed regions change intentionally.

## Requirements

### Requirement: Visual invariant manifests define protected and allowed regions
The project SHALL define visual geometry invariants through reviewable manifests that name the scenario, fixture state, capture steps, readiness gates, protected regions, allowed-changing regions, and evidence artifacts. Protected regions MUST identify whether exact pixel equality, bounded movement, positive allocation, clipping absence, or coarse nonblank detail is the required proof.

#### Scenario: Manifest declares protected chrome
- **WHEN** a visual invariant scenario compares a sidebar-on capture with a sidebar-off capture
- **THEN** the scenario manifest identifies persistent chrome regions such as header controls and status bar controls that are not expected to repaint or move
- **AND** those protected regions require exact zero pixel differences after coordinate normalization

#### Scenario: Manifest declares allowed movement
- **WHEN** a visual invariant scenario changes workspace sidebar visibility
- **THEN** the scenario manifest identifies editor and minimap regions whose position or width may intentionally change
- **AND** the manifest records the expected direction, anchor, or geometry relationship instead of treating all image differences as failures

#### Scenario: Missing manifest blocks comparison
- **WHEN** a visual scenario captures multiple screenshots but no invariant manifest defines protected and allowed regions
- **THEN** the comparison tooling fails that scenario as incomplete
- **AND** it preserves the screenshots and state artifacts for manual diagnosis without claiming invariant coverage passed

### Requirement: Unaffected regions remain pixel-identical within one visual session
The visual invariant system SHALL compare protected regions from captures produced in the same process, compositor session, theme, scale factor, renderer, fixture, and font environment. For regions marked as unaffected, the system MUST require exact pixel equality after applying declared masks and coordinate transforms.

#### Scenario: Protected header has no variance
- **WHEN** a sidebar visibility scenario toggles the workspace sidebar while the header bar is not expected to change
- **THEN** the protected header crop from the before and after captures matches exactly
- **AND** any nonzero pixel difference fails the scenario with a crop report and diff artifact

#### Scenario: Dynamic regions are masked before comparison
- **WHEN** a protected crop includes caret blink, cursor hover, transient notification pulse, scrollbar animation, or timestamp-like dynamic content
- **THEN** the invariant manifest excludes that subregion from exact comparison
- **AND** the unmasked portion still requires exact pixel equality

#### Scenario: Cross-session captures do not claim exact equality
- **WHEN** captures come from different application launches or different compositor sessions
- **THEN** the tooling does not use those captures for exact protected-region equality
- **AND** it may only apply coarse nonblank, bounds, allocation, and warning checks unless the manifest explicitly declares cross-session tolerance rules

### Requirement: Visual invariant scenarios cover state extremes
Visual invariant coverage SHALL include state extremes for each surface it claims to protect: no required context, representative populated data, many or awkward data, and constrained geometry. Scenarios MUST prove commands remain reachable, empty states remain readable, dense item regions scroll internally, persistent chrome remains visible, and unintended scrollbars or fake rows do not appear.

#### Scenario: No-context surface remains readable
- **WHEN** a visual invariant scenario covers a no-document, no-workspace, no-notes, empty-search, or missing-context state
- **THEN** the captured surface has readable empty-state text and reachable persistent commands
- **AND** no unrelated fake row or unrelated context is introduced only to satisfy the screenshot

#### Scenario: Dense surface scrolls in the item region
- **WHEN** a visual invariant scenario covers many workspace rows, many notes/bookmarks, many command results, or long search results
- **THEN** the item region owns scrolling
- **AND** headers, close buttons, search controls, primary actions, and persistent chrome remain visible

#### Scenario: Constrained geometry preserves promised chrome
- **WHEN** a visual invariant scenario captures a narrow, compact, short, or maximized-like edge geometry
- **THEN** the scenario asserts which chrome is promised visible in that mode
- **AND** the capture fails if that chrome is clipped, overlapped, or pushed outside the window allocation

### Requirement: Visual evidence artifacts are complete and bounded
Every visual invariant run SHALL preserve enough bounded artifacts to diagnose failures without exposing user document contents. Artifacts MUST include screenshots, geometry state, masks or crop definitions, comparison reports, runtime warning scans, environment details, and skip or failure reasons.

#### Scenario: Failed comparison points to evidence
- **WHEN** a protected crop comparison fails
- **THEN** the scenario writes the before crop, after crop, mask or crop coordinates, pixel-difference summary, and scenario manifest
- **AND** the failure output points to those artifacts without embedding unbounded image data in terminal output

#### Scenario: Geometry state stays private
- **WHEN** a visual invariant artifact includes automation geometry state
- **THEN** it records bounded surface names, rectangles, allocation sizes, scroll positions, visibility, and scale factor
- **AND** it does not include document text, note bodies, draft bodies, local-history contents, complete search result text, or private persistence identifiers

#### Scenario: Unsupported host skips explicitly
- **WHEN** the host lacks required compositor, screenshot, D-Bus, PipeWire, AT-SPI, or image-decoding support
- **THEN** the visual invariant lane reports a clear skip reason
- **AND** skipped invariant coverage is not counted as verified

### Requirement: Animation-frame rendered-effect invariants use timestamp-correlated stream proof
Visual geometry animation-frame rendered-effect scenarios SHALL support timestamp-correlated stream proof. Stream capture MUST record screenshot frames, action trigger
timing, Automation1 geometry sample timing, phase labels, and detector results.
For native or toolkit-owned rendered effects, screenshot-derived pixel anchors
MUST be the pass/fail oracle. App-owned geometry MAY bound crops and explain
failures, but it MUST NOT satisfy the invariant when rendered pixels drift.

#### Scenario: Stream capture proves intermediate animation frames
- **WHEN** a visual geometry scenario declares an animation-frame rendered-effect invariant
- **THEN** the runner captures a bounded stream of PNG frames during the action
- **AND** it records timestamped Automation1 geometry samples for the same time window
- **AND** at least one evaluated PNG frame maps to an intermediate transition phase within the declared skew bound
- **AND** the summary reports first frame time, last frame time, sample count, intermediate sample count, mapped intermediate frame count, and maximum sample skew

#### Scenario: Per-frame pixel anchors gate the invariant
- **WHEN** an animation-frame scenario declares required pixel anchors such as the native minimap viewport top edge
- **THEN** every evaluated frame that maps to a protected phase runs those detectors
- **AND** native minimap/sidebar animation frames record detected native viewport top-edge and first-content-row pixel anchors when visible
- **AND** any required anchor missing or drifting outside the declared tolerance fails the scenario
- **AND** the failure records the frame index, timestamp, mapped sample timestamp, anchor rows, row deltas, crop paths, and failure reason

#### Scenario: Stale frame-to-geometry pairing fails
- **WHEN** a captured frame cannot be matched to a geometry sample inside the declared skew bound
- **THEN** that frame cannot be used as passing animation proof
- **AND** the scenario fails if the remaining evaluated frames do not prove the required intermediate phase

#### Scenario: Final-settle-only proof is insufficient for animation invariants
- **WHEN** a scenario protects a rendered effect during animation
- **AND** the artifacts include only before and after captures after final geometry settles
- **THEN** the visual geometry invariant is incomplete
- **AND** proof policy does not count the scenario as verified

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

### Requirement: Workspace sidebar animation proof includes intermediate frames
The visual invariant system SHALL include workspace-sidebar animation-frame scenarios that prove the sidebar moves through observable intermediate states during show and hide transitions. Final-settle screenshots alone MUST NOT satisfy workspace-sidebar animation coverage. The scenarios MUST cover collapsed overlay, reproduced intermediate, and wide desktop width classes, and MUST preserve bounded artifacts for both passing and failing animation evidence.

#### Scenario: Intermediate frame is required for sidebar show
- **WHEN** a visual geometry scenario verifies showing the workspace sidebar
- **THEN** the runner captures a bounded stream of frames during the toggle action
- **AND** at least one evaluated frame maps to an intermediate sidebar transition phase before final visible geometry
- **AND** the summary reports intermediate frame count, geometry sample timing, maximum frame/sample skew, final settle status, and the invariant id verified by the run

#### Scenario: Intermediate frame is required for sidebar hide
- **WHEN** a visual geometry scenario verifies hiding the workspace sidebar
- **THEN** the runner captures a bounded stream of frames during the toggle action
- **AND** at least one evaluated frame maps to an intermediate sidebar transition phase before final hidden geometry
- **AND** the summary reports intermediate frame count, geometry sample timing, maximum frame/sample skew, final settle status, and the invariant id verified by the run

#### Scenario: Reproduced width class is covered
- **WHEN** the workspace-sidebar animation scenario matrix runs
- **THEN** it includes an intermediate desktop case around `1100sp` with the `Comfy` workspace sidebar preset
- **AND** the case exercises a toggle where adaptive secondary-surface coordination can change the document-properties presentation or breakpoint guard
- **AND** passing narrower or wider cases alone does not mark the `1100sp` class as verified

#### Scenario: Final-settle-only evidence is rejected
- **WHEN** proof policy evaluates workspace-sidebar animation evidence
- **AND** the artifacts include only before and after captures taken after final visual geometry settles
- **THEN** the animation invariant is incomplete
- **AND** the proof result names missing intermediate-frame evidence rather than marking sidebar animation as verified

#### Scenario: Warning scan remains part of animation proof
- **WHEN** a workspace-sidebar animation visual scenario runs
- **THEN** unexpected GTK, Libadwaita, renderer, application, automation, or capture warnings fail the affected case
- **AND** failure artifacts include bounded log excerpts, frame paths, geometry samples, and the scenario identity

### Requirement: Rendered effects use screenshot-derived anchors as the oracle
The visual invariant system SHALL use screenshot-derived pixel anchors as the pass/fail oracle for native toolkit-rendered, CSS-rendered, or compositor-rendered visual effects. App-owned geometry MAY define safe bounded crops, readiness metadata, and diagnostics, but it MUST NOT by itself satisfy an invariant for a visible rendered effect.

#### Scenario: Geometry-stable rendered drift fails
- **WHEN** app-owned geometry reports a stable anchor before and after a visual change
- **AND** screenshot-derived pixels for the protected rendered effect move outside the manifest tolerance
- **THEN** the visual comparison fails
- **AND** the report identifies the app-vs-rendered disagreement with both app-owned anchor rows and screenshot-derived rows

#### Scenario: Pixel and app geometry agreement is visible
- **WHEN** app-owned geometry anchors and screenshot-derived pixel anchors both remain within the manifest threshold
- **THEN** the comparison report records the matching row positions and marks the rendered invariant as verified
- **AND** the root summary includes the invariant id in `pixel_verified_invariant_ids`

#### Scenario: Missing pixel anchor fails rendered-effect coverage
- **WHEN** a manifest declares coverage for a rendered visual effect such as the native minimap viewport highlight
- **AND** the runner cannot detect the required screenshot-derived anchor in before or after captures
- **THEN** the scenario fails or skips with an explicit unsupported reason
- **AND** skipped coverage is not counted as verified

#### Scenario: Crop geometry cannot replace pixel proof
- **WHEN** Automation1 exposes a bounded crop for a native rendered effect
- **THEN** the runner uses that crop only to limit screenshot inspection
- **AND** it still evaluates the declared pixel detector and row relationship before marking the invariant passed

#### Scenario: Native minimap detector rejects the reported bad state
- **WHEN** the visual PNG detector is run against the reported good minimap screenshot and the reported bad minimap screenshot
- **THEN** the good screenshot passes the native viewport highlight/content-row anchor relationship check
- **AND** the bad screenshot fails because the native viewport top edge is missing or shifted relative to the first minimap content row

#### Scenario: Live visual scenario compares screenshot-derived anchors
- **WHEN** a same-session visual scenario captures the minimap with the workspace sidebar shown and hidden
- **THEN** the scenario detects the first minimap content row from screenshot pixels
- **AND** it detects the native viewport highlight top edge from screenshot pixels
- **AND** it compares the vertical delta between those anchors across captures instead of accepting app-computed viewport geometry as proof

#### Scenario: Geometry-only evidence cannot satisfy rendered-effect coverage
- **WHEN** a visual-sensitive change touches minimap viewport rendering, minimap CSS, visual-geometry detector logic, or native-highlight scenario manifests
- **THEN** proof policy requires a root visual-geometry summary that lists the native minimap highlight invariant as verified by pixel-anchor assertions
- **AND** a run that reports only bounded rectangles, allocation relationships, or nonblank crops fails the proof-policy check for that invariant

### Requirement: Native minimap threshold coverage is mandatory for visual-sensitive minimap work
The visual invariant system SHALL include targeted native-minimap rendered-highlight scenarios for the reproduced intermediate-size threshold and SHALL require those scenarios for visual-sensitive changes that can affect minimap rendering, source-map geometry, sidebar allocation, editor width reflow, or visual proof tooling.

#### Scenario: Reproduced intermediate case is verified
- **WHEN** the visual geometry smoke lane runs native minimap highlight coverage
- **THEN** it includes the reproduced intermediate-size case around `1822x1272`
- **AND** it verifies sidebar hide and sidebar show directions with screenshot-derived native-highlight anchors

#### Scenario: Passing other sizes does not verify the threshold
- **WHEN** conventional size cases pass
- **AND** the reproduced intermediate-size case is missing, skipped, or filtered out
- **THEN** the native minimap highlight invariant is not counted as verified
- **AND** proof-policy checks fail for changes that require that invariant

#### Scenario: Final rendered frames are stable before comparison
- **WHEN** a sidebar/minimap visual scenario captures before or after screenshots
- **THEN** workflow readiness, final allocation geometry, and native rendered-effect anchor rows have remained stable across the required final samples
- **AND** a mid-animation or stale-frame capture fails with preserved geometry samples and crop artifacts

### Requirement: Visual reports expose rendered-anchor evidence
Visual geometry artifact summaries SHALL expose bounded rendered-anchor evidence for native rendered effects. Reports MUST include scenario id, final geometry, detected anchor rows, row deltas, relationship deltas, app-vs-rendered diagnostics, crop paths, verified invariant ids, and skip or failure reasons.

#### Scenario: Agent can see why native minimap failed
- **WHEN** a native minimap highlight comparison fails
- **THEN** the summary includes before and after screenshot row detections for the native viewport top edge and first minimap content row
- **AND** it includes final sidebar/editor/minimap geometry and app-vs-rendered disagreement details when available

#### Scenario: Passing report proves pixel verification
- **WHEN** a native minimap highlight comparison passes
- **THEN** the summary lists the native minimap invariant id as pixel-verified
- **AND** it records the crop artifacts and detected row relationship used for the pass

#### Scenario: Anchor failures preserve bounded evidence
- **WHEN** a rendered-effect pixel anchor is missing, shifted beyond tolerance, or confused with fill/background pixels
- **THEN** the visual-geometry runner writes bounded before/after crops, detector reports, anchor coordinates, relative-delta results, and failure reasons
- **AND** the artifacts do not expose document text, note bodies, draft bodies, local-history contents, or private persistence identifiers

### Requirement: Animation-frame reports expose bounded evidence
Animation-frame visual reports SHALL expose bounded evidence that explains
rendered minimap movement without embedding unbounded screenshots or document
content. Reports MUST include scenario id, sampled frame count, elapsed frame
times, sidebar/editor/minimap geometry, native minimap diagnostics, detected row
positions, row deltas, crop paths or frame paths, status, and skip/failure
reason when applicable.

#### Scenario: Passing animation report shows stable rows
- **WHEN** a native minimap animation scenario passes
- **THEN** its summary includes the sampled frame count and maximum rendered row drift for each declared anchor
- **AND** it lists the native minimap animation invariant as pixel-verified for animation coverage

#### Scenario: Failing animation report points to the drifting frame
- **WHEN** a sampled animation frame shows native minimap anchor drift outside tolerance
- **THEN** the report identifies the failing frame index, elapsed time, detected row positions, app geometry, and crop or frame artifact
- **AND** it distinguishes app-vs-rendered disagreement from app geometry that moved with the rendered pixels

#### Scenario: Unsupported animation capture skips explicitly
- **WHEN** the host cannot capture animation frames with the required compositor, screenshot, D-Bus, PipeWire, or image tooling
- **THEN** the animation scenario reports a stable unsupported-host reason
- **AND** skipped animation coverage is not counted as verified

### Requirement: Live visual geometry state can be captured as a reproducible scenario
The visual invariant system SHALL provide an agent-facing workflow that records the current live LushText visual-geometry state and emits a runnable visual-geometry scenario plus bounded evidence artifacts. The captured scenario MUST include enough state to reproduce the visible geometry class in headless Mutter without relying on portal screenshots as the proof source.

#### Scenario: Live minimap state emits a runnable scenario
- **WHEN** LushText is running with the minimap visible and the workspace sidebar in a live user-reproduced state
- **THEN** the capture workflow writes a scenario manifest that records the live window size, scale factor, sidebar requested and visible state, minimap requested state, color-scheme mode when known, word-wrap mode when known, active fixture identity when safely available, and intended sidebar action direction
- **AND** the generated scenario can be passed to the visual-geometry smoke runner with `--scenario-dir`

#### Scenario: Ambiguous live state is explicit
- **WHEN** the capture workflow cannot infer a required scenario field such as theme, fixture kind, word-wrap mode, or intended action direction
- **THEN** it records that field as unknown or requires an explicit caller override
- **AND** it does not claim a faithful reproduction scenario was generated from guessed state

#### Scenario: Portal screenshot is not required for proof
- **WHEN** a live capture is performed on a user's desktop session
- **THEN** the required proof artifacts come from Automation1 snapshots and the generated headless visual-geometry scenario
- **AND** any portal screenshot captured for context is marked optional and is not counted as invariant proof

### Requirement: Sidebar visual captures wait for final animated allocations
The visual invariant system SHALL wait for final sidebar and editor allocations before capturing before/after screenshots for workspace-sidebar visibility scenarios. The runner MUST require final geometry to remain stable across multiple samples before comparing rendered pixels.

#### Scenario: Hide waits for fully hidden sidebar
- **WHEN** a minimap/sidebar scenario hides the workspace sidebar
- **THEN** the after capture is not taken until the workspace sidebar allocation has `x == -width`, the editor viewport has `x == 0`, and the relevant editor and minimap rectangles remain stable across multiple visual-geometry snapshots
- **AND** timing out before that state fails the case with bounded sampled geometry evidence

#### Scenario: Show waits for fully visible sidebar
- **WHEN** a minimap/sidebar scenario shows the workspace sidebar
- **THEN** the after capture is not taken until the workspace sidebar allocation has `x == 0`, the editor viewport starts at the sidebar width, and the relevant editor and minimap rectangles remain stable across multiple visual-geometry snapshots
- **AND** timing out before that state fails the case with bounded sampled geometry evidence

#### Scenario: Mid-animation readiness is rejected
- **WHEN** `visual-geometry-settled` reports ready while the workspace sidebar is still between its final hidden and final visible allocations
- **THEN** the visual-geometry runner continues waiting for the final allocation predicate or fails with a state mismatch
- **AND** it does not capture a passing comparison from the intermediate geometry

### Requirement: Minimap sidebar invariants cover intermediate wrapped long-line geometry
The visual invariant system SHALL include minimap/sidebar scenarios that exercise intermediate desktop-sized windows where wrapped long-line minimap projection can cross rendering thresholds. Coverage MUST include the reproduced light-theme, word-wrap-enabled, long plain-line, top-of-file case around `1822x1272`.

#### Scenario: Live-size wrapped long-line regression is covered
- **WHEN** the visual-geometry smoke lane runs the minimap/sidebar top-of-file scenario matrix
- **THEN** it includes a light-theme, word-wrap-enabled, long plain-line fixture at or around `1822x1272`
- **AND** the scenario verifies the native minimap viewport top edge and first content row through screenshot-derived pixel anchors

#### Scenario: Threshold class does not pass by named resolution coverage alone
- **WHEN** 720p, 1080p, 1440p, or `1600x1000` cases pass
- **THEN** the visual-geometry lane still runs the intermediate wrapped long-line case before claiming the minimap/sidebar top invariant is covered
- **AND** skipped or filtered runs report that this threshold class was not verified

### Requirement: Visual geometry summaries expose actionable per-case evidence
The visual invariant system SHALL make per-case evidence visible in summaries so agents can diagnose failures without manually reconstructing artifact structure. Summaries MUST include invariant ids, pixel verification status, final geometry rows, row deltas, and paths to bounded crop artifacts when available.

#### Scenario: Per-case summary names pixel invariants
- **WHEN** a visual-geometry case verifies screenshot-derived pixel anchors
- **THEN** the case summary records the relevant invariant id in a pixel-verification field
- **AND** the root summary aggregates only invariants that were actually pixel-verified in passing cases

#### Scenario: Failed minimap case points to crops
- **WHEN** a minimap pixel-anchor comparison fails
- **THEN** the failure summary includes before and after row positions, screen Y delta, final sidebar/editor geometry, and relative paths to the minimap top-edge and first-content-row crop artifacts
- **AND** the summary avoids embedding unbounded image or document data

### Requirement: Rust live runner preserves same-session pixel oracle
The visual invariant system SHALL require the Rust live runner to preserve the same-session screenshot-derived pixel oracle before it marks rendered-effect coverage as verified. The runner MUST compare protected regions only across captures from the same process, compositor session, renderer, theme, scale factor, fixture, font configuration, and window size, and it MUST evaluate declared masks and screenshot-derived pixel anchors directly as the sole authoritative pixel oracle.

#### Scenario: Protected regions remain exact
- **WHEN** the Rust runner compares a protected header, status, or chrome crop across paired captures
- **THEN** all unmasked pixels in that protected region match exactly
- **AND** any nonzero difference fails the case with crop, mask, detector, and comparison artifacts

#### Scenario: Rendered anchor drift fails despite stable app geometry
- **WHEN** Automation1 geometry reports a stable rendered-effect crop
- **AND** screenshot-derived anchors for the native, CSS, or compositor-rendered effect drift outside the manifest tolerance
- **THEN** the Rust runner fails the invariant
- **AND** the report records both app-owned geometry and screenshot-derived anchor rows

#### Scenario: Cross-session evidence cannot prove exact equality
- **WHEN** Rust receives screenshots or summaries from different launches or compositor sessions
- **THEN** it refuses to count exact protected-region equality or rendered-anchor proof from those artifacts
- **AND** it may only report bounded diagnostics or unsupported evidence

### Requirement: Rust live runner preserves warning-scan proof semantics
The visual invariant system SHALL require Rust live visual runs to preserve the
warning-scan behavior used by current visual smoke. Unexpected GTK,
Libadwaita, GDK, renderer, accessibility, application, capture, or proof-tool
warnings MUST fail the affected case or run with bounded logs and a stable
warning-scan status.

#### Scenario: Unexpected warning fails proof
- **WHEN** a Rust live visual case emits an unexpected toolkit, renderer,
  accessibility, application, capture, or proof-tool warning
- **THEN** the case reports a warning-scan failure
- **AND** the root summary does not list that case's invariants as verified

#### Scenario: Warning evidence is bounded
- **WHEN** warning scan fails
- **THEN** the artifacts preserve bounded log excerpts, full log paths when
  available, warning classes, and the case identity
- **AND** terminal output does not embed unbounded logs

### Requirement: Rust proof tool preserves invariant migration gates
The visual geometry invariant system SHALL enforce `cargo-gtk-proof` as the sole authoritative live visual proof engine, retiring the legacy Python visual runner (`scripts/visual-geometry-smoke.py`, `scripts/visual_geometry_png.py`, `--oracle python`) while preserving all existing invariant semantics: same-session capture, protected-region comparison, masks, allowed-changing regions, screenshot-derived rendered anchors, app-vs-rendered diagnostics, final geometry stability waits, warning scans, skip reasons, bounded artifacts, and animation-frame stream proof. Frozen `fixtures/proof-corpus/` cases SHALL remain covered deterministically by `cargo gtk-proof corpus` without invoking Python.

#### Scenario: Rust and Python retirement is corpus-gated
- **WHEN** the frozen compatibility corpus is replayed
- **THEN** `cargo gtk-proof corpus` deterministically verifies all pure PNG/status fixtures and representative live-result fixtures without invoking Python scripts
- **AND** the Rust corpus records compared and failed counts

#### Scenario: Runner migration does not weaken pixel oracle
- **WHEN** a rendered-effect invariant is evaluated by the Rust runner
- **THEN** screenshot-derived pixel anchors remain the pass/fail oracle
- **AND** app-owned geometry is used only to bound crops and explain failures

#### Scenario: Rust engine becomes authoritative after parity
- **WHEN** live visual proof runs via `cargo gtk-proof run`
- **THEN** default visual proof summaries identify the Rust engine as the sole authoritative live engine without `--oracle python`
- **AND** frozen `fixtures/proof-corpus/` compatibility fixtures remain documented solely as deterministic regression test inputs

### Requirement: Visual scenario schema descriptors are versioned and published
Visual geometry scenario manifests and generated artifacts SHALL have versioned schema descriptors published in `crates/cargo-gtk-proof/schemas/*.schema.json` and linked from visual proof documentation. The descriptors MUST cover scenario manifests, expanded cases, summary files, comparison reports, animation reports, proof-policy metadata, parity reports, and result envelopes, with unit tests verifying 1-to-1 sync with `DocumentKind` in `model.rs` (excluding `GenericVersioned`).

#### Scenario: Scenario schema validates current manifests
- **WHEN** schema validation runs over `scripts/visual-geometry-scenarios`
- **THEN** every current manifest validates against the supported schema
- **AND** validation failure names the manifest path, schema version, missing or malformed field, and stable status

#### Scenario: Artifact schema validates generated summaries
- **WHEN** a visual-geometry run completes and `cargo test -p cargo-gtk-proof` runs
- **THEN** root summaries, case summaries, comparison reports, animation reports, and skip summaries validate against their supported schemas
- **AND** unsupported schema versions do not count as verified proof
- **AND** unit tests verify the 12 `schemas/*.schema.json` descriptors match `DocumentKind` in `model.rs`

### Requirement: Animation-frame evidence policy survives migration staging
Animation-frame rendered-effect invariants SHALL retain the current
timestamp-correlated stream proof requirements while Rust becomes the live
runner. The Rust runner and proof-policy implementation MUST reject summaries
missing stream mode, mapped intermediate PNG frames, per-frame anchor
evaluation, skew metadata, final-settle status, or bounded failure artifacts
for animation-sensitive coverage.

#### Scenario: Final-settle-only Rust summary is rejected
- **WHEN** a Rust-generated summary for an animation-sensitive change contains
  only before/after final-settle captures
- **THEN** proof policy rejects the summary for missing animation-frame
  evidence
- **AND** the rejection status matches the documented proof-policy vocabulary

#### Scenario: Stale frame mapping remains a failure
- **WHEN** an animation frame cannot be matched to a geometry sample inside the
  declared skew bound
- **THEN** the Rust runner cannot use that frame as passing proof
- **AND** the report identifies stale pairing with frame/sample timing detail

#### Scenario: Intermediate Rust frames prove animation
- **WHEN** the Rust runner executes a scenario that declares animation-frame
  proof
- **THEN** at least one evaluated PNG frame maps to an intermediate transition
  phase within the declared skew bound
- **AND** each required rendered anchor is evaluated for the mapped frame
- **AND** missing or drifting anchors fail the animation invariant

### Requirement: Visual summaries keep engine and compatibility metadata
Visual geometry summaries SHALL identify the Rust engine that produced them (`cargo-gtk-proof`), the tool version, schema versions, scenario source, artifact root, proof-policy fingerprint when available, compatibility-corpus status, and optional frozen parity metadata in historical `fixtures/proof-corpus/` fixtures. Summaries without required Rust engine and schema metadata MUST NOT satisfy visual proof policy.

#### Scenario: Agent can tell which engine produced proof
- **WHEN** a developer or agent reads a visual root summary
- **THEN** it can identify the authoritative Rust runner metadata (`cargo-gtk-proof`) alongside schema and tool versions used for policy validation
- **AND** frozen `fixtures/proof-corpus/` historical fixtures remain clearly separated from live proof

#### Scenario: Policy rejects stale engine metadata
- **WHEN** a summary lacks required Rust engine or schema metadata
- **THEN** proof policy rejects it as incomplete
- **AND** the failure points to the summary path and missing metadata class

#### Scenario: Parity metadata explains wrapper migration
- **WHEN** maintainers inspect historical migration records or frozen `fixtures/proof-corpus/` fixtures
- **THEN** `cargo gtk-proof corpus --parity` validates those deterministic compatibility fixtures without maintaining or invoking a live Python runner

### Requirement: Visual geometry SHALL protect accessibility-sensitive regions
Visual geometry invariant scenarios SHALL treat focus indicators, persistent controls, close/back buttons, primary actions, visible labels, and item-region scroll bounds as accessibility-sensitive regions when a scenario claims accessibility visual coverage.

#### Scenario: Focus ring is protected
- **WHEN** a visual geometry scenario compares states after keyboard focus is moved to a named target
- **THEN** the manifest identifies the focused target and the expected visible focus-indicator region
- **AND** missing, clipped, hidden, or displaced focus indication fails the accessibility-sensitive invariant

#### Scenario: Primary actions remain allocated
- **WHEN** a scenario captures constrained geometry for dialogs, bottom sheets, search bars, workspace search, notes, local history, Open popover, command palette, or properties
- **THEN** close, back, save, cancel, destructive, primary, and persistent command regions retain positive visible allocation unless intentionally hidden by the tested mode
- **AND** clipped or overlapped action regions fail the scenario

#### Scenario: Item region owns scrolling
- **WHEN** a scenario captures dense or awkward rows in file tree, search results, command palette, notes/bookmarks, local history, preferences, or Open popover
- **THEN** the manifest identifies the item scrolling region
- **AND** headers, search controls, close/back controls, and primary actions remain outside unintended scrolling or clipping regions

### Requirement: Accessibility visual invariants SHALL cover state extremes
Accessibility-sensitive visual geometry coverage SHALL include no-context, representative populated, dense or awkward, and constrained states for each surface it claims to cover.

#### Scenario: No-context states have readable empty regions
- **WHEN** a visual geometry scenario claims accessibility coverage for a no-document, no-workspace, no-results, no-notes, no-bookmarks, no-history, or missing-context state
- **THEN** the empty-state region has positive visible allocation and readable text bounds
- **AND** persistent actions remain reachable without fake rows

#### Scenario: Representative states prove normal operation
- **WHEN** a visual geometry scenario captures a representative populated state
- **THEN** it proves the normal item label, secondary metadata, action control, focus target, and scroll region geometry
- **AND** the scenario records enough bounded identity to diagnose which item was selected or focused

#### Scenario: Dense and awkward states do not break semantics
- **WHEN** a visual geometry scenario captures many rows, long names, deep indentation, long paths, large result counts, or long translated labels
- **THEN** it verifies that text ellipsizes or wraps according to the surface contract
- **AND** row actions, focus targets, and primary controls remain reachable and non-overlapping

### Requirement: Visual proof policy SHALL require accessibility evidence for accessibility-sensitive UI changes
The visual proof policy SHALL require current accessibility visual evidence when changes modify focus styling, accessible-visible controls, row factories, transient surfaces, visual accessibility smoke tooling, or CSS/geometry that can affect keyboard and low-vision users.

#### Scenario: Accessibility-sensitive diff requires current evidence
- **WHEN** a change modifies UI Rust, Blueprint/UI templates, CSS, visual smoke tooling, AT-SPI capture tooling, or widget rows in a way classified as accessibility-sensitive
- **THEN** proof policy requires a passing, unfiltered visual accessibility or visual geometry summary matching the current worktree fingerprint
- **AND** skipped or stale artifacts do not satisfy the requirement

#### Scenario: Policy explains missing accessibility proof
- **WHEN** proof policy rejects a change for missing accessibility visual evidence
- **THEN** the failure names the required scenario or invariant class
- **AND** it points to the Make target or smoke command that can generate the artifact

#### Scenario: Decorative-only changes can be exempted narrowly
- **WHEN** a UI visual change is intentionally decorative and cannot affect focus, readable text, semantic state, primary controls, or accessible navigation
- **THEN** the exemption is narrow, documented, and reviewed by the policy rule
- **AND** broad UI changes cannot bypass accessibility visual evidence by marking an entire file decorative

### Requirement: Accessibility visual geometry artifacts SHALL stay bounded and private
Accessibility-sensitive geometry artifacts SHALL preserve diagnostic geometry, crop, and environment data without exposing unbounded user document content.

#### Scenario: Geometry artifacts include accessibility context
- **WHEN** an accessibility-sensitive visual geometry scenario completes
- **THEN** artifacts include scenario identity, focused surface, accessible anchor names, bounded rectangles, crop paths, comparison reports, environment metadata, and warning-scan status
- **AND** they avoid unbounded document text, note bodies, complete search results, and private persistence identifiers

#### Scenario: Failure artifacts identify the broken contract
- **WHEN** a focus, clipping, scrolling, overlap, or primary-action invariant fails
- **THEN** the failure report names the broken accessibility contract, affected surface, expected region, observed region, and relevant screenshot/crop paths
- **AND** it does not require maintainers to inspect the entire screenshot manually before seeing the likely cause

### Requirement: Sidebar rendered rows are proved against screenshot anchors

The visual invariant `workspace-tree-rendered-row-anchors` SHALL be defined by two manifests under `scripts/visual-geometry-scenarios/`: `workspace-tree-reveal.json`, covering fixture kinds `beyond-cap`, `nested-beyond-cap`, and `two-workspaces`, and `workspace-tree-reveal-at-rest.json`, covering `already-visible`. Both SHALL run each case in one same-session pair of captures across at least a desktop size, a short-wide size, and both forced color schemes. Both SHALL protect the header bar, the status bar, and the editor viewport with exact equality. The at-rest manifest SHALL additionally protect the revealed section's header with exact equality. Each case SHALL carry a pixel anchor whose detector finds the revealed row's drawn content (its icon and label ink) inside a crop equal to the snapshot's `workspace-revealed-row` rectangle, and the detected screen row (the lowest row of content ink) SHALL equal that rectangle's top edge plus the manifest's fixed `reference_offset_y` with a delta of zero logical pixels. The sidebar deliberately draws no selection fill (`listview.workspace-file-tree row:selected` is transparent), so the row's own content is the pixel feature every row carries; its lowest ink row sits a fixed distance below a whole-pixel row's top edge in both colour schemes. Detector evidence SHALL be recorded in the case's rendered-anchor report.

#### Scenario: The drawn row matches the reported row
- **WHEN** a `beyond-cap` case reveals the last of 400 files
- **THEN** the row content detected in the screenshot ends at the snapshot's revealed-row top edge plus the declared offset, and the case passes

#### Scenario: An offset drawing fails the anchor
- **WHEN** a replayed screenshot draws the revealed row two pixels below its reported rectangle, as the v0.8.1 content-box defect did
- **THEN** the pixel anchor fails with a non-zero screen delta, and the case fails

#### Scenario: Revealing a visible row leaves the header pixel-identical
- **WHEN** an `already-visible` case reveals a row already on screen
- **THEN** the section header crop is pixel-identical before and after, and the outer scroll position is unchanged

### Requirement: Visual proof policy requires sidebar row proof for slice-sensitive changes
The Rust-authoritative visual proof policy (`crates/cargo-gtk-proof/src/policy.rs`) SHALL require a passing `workspace-tree-rendered-row-anchors` proof for changes to `ViewportSliceBin`, `slice_geometry`, `scroll_request`, the workspace section host, reveal coordination, `workspace-section.blp`/`.ui`, and reveal manifests. `scripts/check-visual-proof-policy.py` SHALL delegate to it, with Rust self-tests covering both required and non-required paths.

#### Scenario: A slice-bin change without sidebar proof is rejected
- **WHEN** a local change edits `crates/gtk-lush/widgets/src/scroll_request.rs` and no matching sidebar proof artifact exists
- **THEN** `make check-visual-proof-policy` (or `make check-smoke-proof`) fails and names `workspace-tree-rendered-row-anchors`

#### Scenario: An unrelated change is not burdened
- **WHEN** a local change edits only `crates/lushtext-services/src/` (such as `draft_service`)
- **THEN** the policy does not require the sidebar invariant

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

### Requirement: Visual proof policy excludes widget tests and preserves digests across commits
`crates/cargo-gtk-proof/src/policy.rs` (invoked directly or via the thin `scripts/check-visual-proof-policy.py` shim) SHALL exclude `crates/lushtext/tests/widget/` from visual-sensitive smoke triggers and SHALL compute `changed_files` as the union of `base_ref...HEAD` and working-tree status when a base ref is supplied so digests stay identical across staging and commit.

#### Scenario: Widget test edits do not trigger visual-geometry-smoke
- **WHEN** a change modifies `crates/lushtext/tests/widget/window.rs` alone
- **THEN** `cargo-gtk-proof`'s `is_visual_sensitive` predicate returns false and Rust self-tests assert it without maintaining a duplicate Python predicate copy

#### Scenario: Visual digest survives commit under base-ref
- **WHEN** `visual-geometry-smoke` runs with `--base-ref origin/main` on dirty UI edits and those edits are then committed cleanly
- **THEN** `cargo run -q -p cargo-gtk-proof -- policy --base-ref origin/main` passes against the same summary without re-running Mutter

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
