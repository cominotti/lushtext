# external-file-monitor-coverage Specification

## Purpose
Define LushText's external file-monitor coverage so disk changes, reload flows,
and self-save suppression stay covered through user-visible behavior.

## Requirements

### Requirement: External file modifications are covered end to end
The test suite SHALL cover the editor's live file monitor path from an actual
on-disk external modification through the user-visible inline alert.

#### Scenario: External modification shows the changed-on-disk warning
- **WHEN** a file-backed document is open in LushText
- **AND** another process modifies the backing file on disk
- **THEN** the editor shows the external-change warning for that document
- **AND** the current buffer content is not silently replaced

#### Scenario: External modification preserves local unsaved edits
- **WHEN** the editor has unsaved local edits
- **AND** another process modifies the backing file on disk
- **THEN** the warning is shown
- **AND** the unsaved local buffer content remains visible until the user chooses
  an explicit action

#### Scenario: External monitor test waits on behavior, not sleeps
- **WHEN** the monitor coverage waits for the changed-on-disk warning
- **THEN** it waits for an observable predicate with a timeout
- **AND** it does not pass by calling the notification reducer directly without
  exercising the file monitor path

### Requirement: Reload and discard actions are covered
The test suite SHALL cover the actions a user can take after an external file
change warning is displayed.

#### Scenario: Discard and reload restores disk bytes
- **WHEN** an external-change warning is visible
- **AND** the user chooses the discard-and-reload action
- **THEN** the editor reloads the current bytes from disk
- **AND** the warning is cleared for the newly loaded content

#### Scenario: Dismissing the warning does not reload
- **WHEN** an external-change warning is visible
- **AND** the user dismisses the warning without reloading
- **THEN** the editor keeps the current buffer content
- **AND** the document remains in the correct modified or unmodified state

### Requirement: LushText's own saves do not create false external-change alerts
The test suite SHALL prove that successful LushText saves update monitor state
so the app does not warn about its own durable writes.

#### Scenario: Own save suppresses stale warning
- **WHEN** LushText saves a modified file-backed document successfully
- **THEN** the editor updates its known backing-file state
- **AND** the file monitor does not show a changed-on-disk warning caused by that
  same save

#### Scenario: Failed save keeps unsaved-work signal
- **WHEN** LushText attempts to save and the write fails
- **THEN** the document remains modified
- **AND** the absence of an external-change warning does not hide the save
  failure feedback

### Requirement: External file modifications are covered in preview-only mode
The test suite SHALL cover the live file-monitor path while Markdown preview-only mode is active, from an on-disk external modification through the preview-surface alert and the reload action.

#### Scenario: External modification shows the warning on the preview surface
- **WHEN** a Markdown document is open and selected in preview-only mode
- **AND** another process modifies the backing file on disk
- **THEN** the test waits on an observable predicate with a timeout until the preview surface shows "File Has Changed on Disk"
- **AND** the test does not call the notification reducer directly

#### Scenario: Reload from the preview surface refreshes the rendered preview
- **WHEN** the preview surface shows the external-change warning
- **AND** the test activates "Discard Changes and Reload" on the preview surface
- **THEN** the editor buffer equals the new disk bytes
- **AND** the rendered Markdown preview text contains the new content
- **AND** the warning is cleared on both surfaces

### Requirement: External reload of a protected document re-folds at insertion
When an external change is reloaded into a protected document, the reload SHALL re-profile the new content. It SHALL install the new content with the fold applied at insertion, SHALL release the stale immutable source through plain disposal, and SHALL retain the newly installed body as the source. The document's Protected View decision SHALL be taken from the new profile. Reload of an unmodified protected document SHALL NOT require a discard decision, because it has no unsaved work.

#### Scenario: External growth of a giant line
- **WHEN** another program appends 500,000 characters to the giant paragraph of an open protected document and the user reloads
- **THEN** the reloaded buffer is folded at every turn boundary and the snapshot's hidden-character count reflects the new length

### Requirement: Republishing document identity re-arms the live file monitor on the new path
When an editor's backing identity changes via in-app sidebar rename or Save As (`republish_document_identity`), the editor SHALL stop any monitor watching the old path and re-arm `start_file_monitor()` on the new path while suppressing false own-save alerts.

#### Scenario: External edit after sidebar rename triggers changed-on-disk warning
- **WHEN** an open saved file is renamed in the sidebar and another process later modifies the renamed path
- **THEN** the editor detects the external modification on the new path and shows the changed-on-disk alert before `Ctrl+S` can overwrite it

#### Scenario: External edit after Save As triggers changed-on-disk warning without self-save alert
- **WHEN** a tab completes Save As to a new path
- **THEN** its own Save As write produces no false alert, and a subsequent external edit to the new path triggers the changed-on-disk alert
