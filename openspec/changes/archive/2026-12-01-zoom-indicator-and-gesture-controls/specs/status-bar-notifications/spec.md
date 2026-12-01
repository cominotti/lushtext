# Spec Delta

## MODIFIED Requirements

### Requirement: Status-bar notification updates flash the full message area
The system SHALL briefly flash the entire horizontal status-bar message area whenever the visible status-bar notification is newly published or meaningfully updated. The message area is the space reserved for feedback between the workspace-sidebar toggle and the document metadata controls (including any visible zoom indicator); the flash MUST cover empty horizontal space there and MUST NOT cover controls.

#### Scenario: Repeated save flashes the full message area
- **WHEN** the user saves the active document twice quickly
- **AND** each save publishes the same visible `File saved` status-bar notification
- **THEN** the status-bar message area flashes for the second save
- **AND** the flash spans the full available message area between the workspace toggle and document metadata controls
- **AND** the visible text remains `File saved`

#### Scenario: Message-area flash excludes status-bar controls
- **WHEN** a status-bar notification update flashes
- **THEN** the workspace-sidebar toggle is not included in the flash background
- **AND** the document metadata controls are not included in the flash background

#### Scenario: Message-area flash excludes zoom indicator
- **WHEN** a status-bar notification update flashes while the non-default zoom indicator is visible
- **THEN** the zoom indicator remains outside the message-area flash background
- **AND** zoom transitions do not flash the message area

### Requirement: Status bar readability changes preserve layout boundaries
The system SHALL preserve the existing status-bar structure while improving readability. The workspace-sidebar toggle, the non-flashing left gap, the full-width message area, and the compact metadata controls (including the zoom indicator when shown) MUST remain distinct. Message text MUST continue to ellipsize rather than force multiple rows or a horizontal scrollbar.

#### Scenario: Long message remains bounded
- **WHEN** a long status-bar notification is visible
- **THEN** the message text ellipsizes within the message area
- **AND** the status bar remains one row tall
- **AND** no unintended horizontal scrollbar appears
- **AND** the document metadata controls remain reachable

#### Scenario: Notification flash boundaries are unchanged
- **WHEN** a visible status-bar notification flashes after the readability update
- **THEN** the flash remains scoped to the message area
- **AND** the workspace-sidebar toggle, non-flashing left gap, and document metadata controls remain outside the flash background

#### Scenario: Constrained height preserves the status strip contract
- **WHEN** the window is short enough that the central editor/sidebar shell must shrink or clip
- **THEN** the status bar remains visible and readable
- **AND** the status bar's height does not push itself below the visible window
- **AND** the status bar does not consume so much height that the central editing area becomes unusable

#### Scenario: Non-default zoom indicator preserves status-bar boundaries at 640 px
- **WHEN** the window is at the `640 px` minimum width with an active tab, `EditorConfig`, `400%` zoom, `LF`, `UTF-8`, and a long status message
- **THEN** the status bar stays one row tall with the message text ellipsized
- **AND** the zoom indicator, `LF`, and `UTF-8` controls remain visible and non-overlapping
