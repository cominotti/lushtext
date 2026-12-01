# zoom-indicator-and-gestures Specification

## Purpose

Show non-default global zoom state persistently with one-click reset and support calibrated Ctrl+Scroll and two-finger pinch zoom across source editors and Markdown previews.

## Requirements

### Requirement: Persistent non-default status-bar zoom indicator
The system SHALL display the active global zoom percentage inside the status-bar metadata cluster whenever at least one tab is open and zoom differs from 100%, keeping primary menu controls and zoom action enablement synchronized across windows.

#### Scenario: Indicator appears persistently when zoom leaves 100%
- **WHEN** at least one document tab is open and zoom is adjusted from 100% to 120%
- **THEN** the status bar displays `120%` beside the document metadata controls
- **AND** the indicator remains visible as long as zoom stays at 120% and a tab is open

#### Scenario: Indicator stays hidden at default 100% zoom
- **WHEN** a tab is open and global zoom is at the initial 100% default
- **THEN** the status-bar zoom indicator is not visible
- **AND** the primary menu still displays `[−] [100%] [+]`

#### Scenario: Empty window hides the zoom indicator
- **WHEN** global zoom is 120% and the user closes the last open tab so the empty-state page is shown
- **THEN** the status-bar zoom indicator hides with the document metadata cluster
- **AND** opening or creating a tab again reveals the `120%` indicator immediately

#### Scenario: Multi-window zoom and action enablement stay synchronized
- **WHEN** two LushText windows are open and zoom reaches `400%` or `50%`
- **THEN** both windows synchronize their status-bar zoom indicator and primary menu controls
- **AND** `win.zoom-in` disables at `400%`, `win.zoom-out` disables at `50%`, and `win.zoom-reset` remains enabled

### Requirement: Status-bar zoom indicator resets on click and lingers at 100%
Clicking the status-bar zoom indicator SHALL reset zoom to 100% and return focus to the active document surface. Returning to 100% SHALL keep `100%` visible briefly before collapsing smoothly; leaving 100% before collapse completes SHALL cancel collapse.

#### Scenario: Clicking indicator resets zoom and returns focus
- **WHEN** global zoom is 130% in normal mode and the user clicks the `130%` status-bar indicator
- **THEN** global zoom resets to `100%`
- **AND** keyboard focus returns to the active editor or preview-only Markdown surface

#### Scenario: Linger shows 100% briefly before collapsing
- **WHEN** global zoom returns from 120% to 100% via indicator click, `Ctrl+0`, primary menu, `Ctrl+Scroll`, or pinch
- **THEN** the indicator remains visible displaying `100%` in a non-interactive linger state for the linger interval
- **AND** after the linger interval elapses without another zoom change, the indicator collapses smoothly

#### Scenario: Leaving 100% during linger cancels collapse
- **WHEN** zoom steps from 110% to 100% and then to 90% before the linger interval expires
- **THEN** the collapse timer is cancelled
- **AND** the indicator updates immediately to `90%` without collapsing and re-expanding

#### Scenario: Switching open tabs preserves linger while closing last tab hides immediately
- **WHEN** the indicator is lingering at `100%` and the user switches to another open tab
- **THEN** the `100%` linger state continues until the interval expires
- **AND** when the user instead closes the last open tab during linger, the indicator hides immediately and cancels any pending collapse

### Requirement: Status-bar zoom indicator pulses without layout jitter
The status-bar zoom indicator SHALL pulse a brief, local visual highlight on zoom changes while keeping tabular numerals and bounded width so adjacent status-bar controls do not shift horizontally, and SHALL NOT flash the status-bar message area.

#### Scenario: Zoom change highlights only the zoom indicator
- **WHEN** zoom changes from 110% to 120% while an active status message is absent or visible
- **THEN** the zoom indicator briefly displays its local change highlight before returning to subdued metadata styling
- **AND** the status-bar notification message area does not flash and existing status messages remain intact

#### Scenario: Numerals across 50% to 400% avoid horizontal jitter
- **WHEN** zoom steps between `90%` and `100%` or `400%`
- **THEN** the zoom indicator renders tabular numerals within a stable bounded width
- **AND** adjacent line-ending and encoding controls remain readable without unexpected horizontal hopping

### Requirement: Ctrl+Scroll adjusts global zoom on editors and Markdown preview
Holding `Ctrl` and scrolling over an editor or Markdown preview SHALL adjust global zoom in 10% steps without scrolling document content or nested code blocks, accumulating vertical deltas per device unit while discarding horizontal leak and kinetic coasting.

#### Scenario: Discrete mouse wheel with Ctrl zooms without scrolling
- **WHEN** the pointer is over the source editor or Markdown preview and the user performs `Ctrl + Scroll Up` by one wheel step
- **THEN** global zoom increases by `10%` (clamped to `400%`)
- **AND** `Ctrl + Scroll Down` decreases zoom by `10%` (clamped to `50%`)
- **AND** the document scroll offset does not change on either axis

#### Scenario: Touchpad two-finger Ctrl+Scroll accumulates calibrated steps
- **WHEN** the user performs smooth touchpad `Ctrl + Scroll` producing fractional surface-unit deltas
- **THEN** vertical deltas accumulate per direction until crossing the calibrated surface threshold before stepping by `10%`
- **AND** diagonal horizontal deltas are consumed without panning, and reversing direction or ending the scroll resets any unspent remainder

#### Scenario: Ctrl+Scroll over nested Markdown code block zooms the window
- **WHEN** the pointer rests inside an embedded scrollable code block in Markdown preview and the user performs `Ctrl + Scroll Up`
- **THEN** global zoom increases by `10%`
- **AND** the nested code block scroller does not scroll

#### Scenario: Ordinary scroll without Ctrl and kinetic coasting are unaffected
- **WHEN** the user scrolls without `Ctrl` or releases a touchpad fling before pressing `Ctrl`
- **THEN** non-`Ctrl` scrolling scrolls the surface normally
- **AND** post-fling kinetic events do not trigger accidental zoom changes

#### Scenario: Chrome outside document surfaces ignores Ctrl+Scroll zoom
- **WHEN** the pointer is over the workspace sidebar, search panel, or tab strip and the user performs `Ctrl + Scroll`
- **THEN** global zoom does not change

### Requirement: Two-finger touchpad pinch adjusts global zoom on editors and preview
A two-finger pinch gesture over an editor or Markdown preview SHALL adjust global zoom on the 10% step grid between 50% and 400%, applying an initial deadzone and step hysteresis to avoid jitter or CSS provider reloads.

#### Scenario: Pinch outward and inward step along the 10% grid
- **WHEN** the user starts a two-finger pinch at `100%` over an editor or Markdown preview and expands past the deadzone to `1.22x`
- **THEN** global zoom updates to `120%` using the preloaded CSS class grid without reloading CSS providers
- **AND** pinching inward steps down toward `50%`

#### Scenario: Small scale jitter and cancelled pinch do not oscillate or corrupt state
- **WHEN** a pinch gesture fluctuates within the deadzone or hysteresis band or is cancelled mid-gesture
- **THEN** zoom does not oscillate between adjacent 10% steps and remains valid within `50%`–`400%`

#### Scenario: Pinch works cleanly in Protected View editors
- **WHEN** a tab is in Protected View and the user performs a two-finger pinch or `Ctrl + Scroll`
- **THEN** global zoom adjusts cleanly without interfering with Protected View click or drag interactions

### Requirement: Markdown preview typography scales proportionally with global zoom
Rendered Markdown previews SHALL scale body prose, headings, alerts, footnotes, and anchored tables proportionally with `zoom-level`, keeping proportional font families and avoiding double-scaling embedded code blocks or re-decoding local images.

#### Scenario: Preview prose, headings, and tables scale together at 150%
- **WHEN** a Markdown document with headings, prose, alerts, footnotes, and a table is previewed and zoom is set to `150%`
- **THEN** preview prose scales to `150%` of the default proportional size
- **AND** headings, alerts, footnotes, and table cells scale proportionally relative to that zoomed size

#### Scenario: Embedded code blocks and local images preserve invariants
- **WHEN** Markdown preview zoom changes from `100%` to `130%`
- **THEN** embedded `.monospace` code blocks render at `130%` once without compound scaling
- **AND** local images keep their bounded `72`–`640 px` display dimensions without triggering image re-decodes
- **AND** code-block widths refresh to match the zoomed layout

#### Scenario: Notes preview follows global zoom proportionally
- **WHEN** the notes preview surface displays rendered Markdown and zoom changes to `120%`
- **THEN** the notes Markdown preview scales proportionally to `120%`
- **AND** `Ctrl + Scroll` or pinch on the notes Markdown preview adjusts global zoom

### Requirement: Zoom controls and feedback preserve accessibility and narrow layout
The status-bar zoom indicator and Focus Mode zoom pill SHALL expose accurate accessible names, states, announcements, and collapsed hidden states, and the Shortcuts dialog SHALL document zoom shortcuts.

#### Scenario: Accessible metadata and announcements stay accurate
- **WHEN** zoom changes to `120%` and later returns to `100%`
- **THEN** the status-bar zoom button exposes a descriptive accessible name, reset instruction, and value text `120%`
- **AND** screen-reader announcements use the throttled announcement lane without crashing under `GTK_A11Y=test` or `none`
- **AND** collapsed or hidden zoom surfaces are marked `accessible-hidden` and non-focusable

#### Scenario: Shortcuts dialog and 640 px narrow window remain valid
- **WHEN** the user opens Keyboard Shortcuts or resizes the window to `640 px` width with `400%` zoom, `EditorConfig`, `LF`, and `UTF-8` active at large text scale
- **THEN** Keyboard Shortcuts documents zoom shortcuts and pointer/touchpad zoom gestures
- **AND** the status bar keeps all metadata controls visible on one row without clipping or pushing the bar off-screen
