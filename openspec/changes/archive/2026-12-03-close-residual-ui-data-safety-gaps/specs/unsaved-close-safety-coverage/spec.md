# unsaved-close-safety-coverage Delta

## ADDED Requirements

### Requirement: In-flight workspace membership operations block close completion
The widget test suite SHALL verify that closing a window while an off-GTK `Add Folder` membership worker is in flight defers window destruction until the folder applies and `workspaces.json` is durably persisted.

#### Scenario: Closing window during Add Folder worker persists the new folder
- **WHEN** a widget test delays the `Add Folder` identity-resolution worker and requests window close before completion
- **THEN** the window stays open until the worker finishes and the durable `workspaces.json` write lands on disk
