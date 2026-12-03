# workspace-state-persistence Delta

## MODIFIED Requirements

### Requirement: Workspace persistence failures remain pending, visible, and close-safe
Workspace persistence SHALL keep unsaved mutations pending and close-safe across retries, debounces, and off-GTK folder membership resolutions (`pending_membership_ops > 0`), never allowing window destruction until membership resolutions apply and the newest generation persists durably.

#### Scenario: Background workspace write fails without a newer mutation
- **WHEN** a debounced workspace write fails while no newer workspace mutation has occurred
- **THEN** the workspace stays dirty and retries or awaits close-time persistence with user feedback

#### Scenario: Newer mutation arrives during an older write
- **WHEN** a user edits workspaces while an older save is in flight
- **THEN** completing the older write schedules persistence for the newer generation instead of marking state clean

#### Scenario: Failure is followed by recovery
- **WHEN** a later save succeeds after an earlier workspace persistence failure
- **THEN** pending error state clears and the newer workspace snapshot is durably persisted

#### Scenario: Window closes before debounce fires
- **WHEN** the window closes while a workspace debounce timer is pending
- **THEN** close safety flushes the newest workspace state before destroying the window

#### Scenario: Window closes while workspace write is in flight
- **WHEN** the window closes during an active workspace save worker
- **THEN** close safety waits for completion and persists any newer generation before destroying the window

#### Scenario: Close-time workspace save fails
- **WHEN** flushing workspace state during window close fails
- **THEN** close is cancelled, the window stays open, and workspace persistence remains retryable

#### Scenario: Window closes while off-GTK folder membership add is in flight
- **WHEN** the user activates `Add Folder` and closes the window before the identity-resolution worker applies the folder
- **THEN** close safety defers close until the membership worker applies and the resulting `workspaces.json` write succeeds or cancels close on failure
