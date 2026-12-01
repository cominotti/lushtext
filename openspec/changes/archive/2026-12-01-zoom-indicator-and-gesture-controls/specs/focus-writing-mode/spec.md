# Spec Delta

## ADDED Requirements

### Requirement: Focus Mode shows an ephemeral zoom pill on zoom changes
While Focus Mode suppresses persistent chrome, changing zoom SHALL reveal a compact, non-interactive `<zoom>%` pill in the bottom-right corner of the window overlay for a brief timeout without obstructing the top-center Leave affordance, and SHALL hide it immediately when Focus Mode exits.

#### Scenario: Zoom change in Focus Mode reveals bottom-right pill
- **WHEN** Focus Mode is active and the user changes zoom via `Ctrl+Scroll`, pinch, `Ctrl++`, `Ctrl+-`, or `Ctrl+0`
- **THEN** a non-interactive pill displaying `<zoom>%` appears in the bottom-right overlay corner
- **AND** repeated zoom changes refresh the pill text and restart its hide timer

#### Scenario: Entering Focus Mode without zooming keeps the pill hidden
- **WHEN** global zoom is `120%` and the user enters Focus Mode without changing zoom
- **THEN** the ephemeral Focus Mode zoom pill stays hidden and marked `accessible-hidden`

#### Scenario: Pill expires automatically without stealing focus or pointer input
- **WHEN** the Focus Mode zoom pill has been revealed and the reveal interval elapses without another zoom change
- **THEN** the pill hides automatically and is marked `accessible-hidden`
- **AND** keyboard focus remains on the active document and pointer clicks near the corner are not captured

#### Scenario: Exiting Focus Mode hands off cleanly to the status bar
- **WHEN** the Focus Mode zoom pill is visible at `130%` and the user exits Focus Mode
- **THEN** the Focus Mode zoom pill hides immediately and cancels its timer
- **AND** the status bar displays `130%` persistently

## MODIFIED Requirements

### Requirement: Focus Mode centers source editing in a readable column
The system SHALL center source editor content in a readable column while Focus Mode is active. The target column width MUST be preference-backed, default to 80 columns, use the active editor font metrics, recalculate on zoom changes, and restore normal editor margins when Focus Mode exits.

#### Scenario: Editor column centers on a wide window
- **WHEN** Focus Mode is active on a wide window
- **THEN** the source editor text is centered in a readable column near the configured target width
- **AND** the text does not stretch across the full window width

#### Scenario: Narrow windows remain usable
- **WHEN** Focus Mode is active on a narrow window
- **THEN** the source editor keeps usable left and right margins
- **AND** the configured column width does not force horizontal clipping beyond the editor's normal wrapping behavior

#### Scenario: Normal margins restore after exit
- **WHEN** Focus Mode has changed the source editor margins
- **AND** the user exits Focus Mode
- **THEN** the source editor margins return to their normal-mode values

#### Scenario: Zoom changes recalculate the Focus Mode source column
- **WHEN** Focus Mode is active in source editing view and zoom changes from `100%` to `140%`
- **THEN** the active editor recalculates its readable-column margins and updates its text-origin guide for the zoomed font metrics

### Requirement: Focus Mode centers rendered Markdown in a readable column
The system SHALL apply a matching readable-column policy to rendered Markdown preview while Focus Mode preview-only mode is active. The rendered Markdown column MUST remain readable on wide windows, recalculate on zoom changes, and keep normal preview margins outside Focus Mode.

#### Scenario: Rendered Markdown stays readable while focused
- **WHEN** Focus Mode is active on a Markdown document
- **AND** the user enters Markdown preview-only mode
- **THEN** the rendered Markdown content is centered in a readable column
- **AND** the preview does not stretch prose across the full window width

#### Scenario: Preview margins restore outside Focus Mode
- **WHEN** rendered Markdown has used Focus Mode column margins
- **AND** the user exits Focus Mode or leaves preview-only mode
- **THEN** the Markdown preview returns to its normal preview margins

#### Scenario: Zoom changes recalculate the Focus Mode Markdown column
- **WHEN** Focus Mode is active in Markdown preview-only mode and zoom changes from `100%` to `140%`
- **THEN** the preview recalculates its readable-column margins for the zoomed character metrics
- **AND** embedded code-block widths refresh to match the updated column
