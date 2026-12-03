# workspace-notes Delta

## ADDED Requirements

### Requirement: Orphaned folder-note sidecars support manual relink and confirmed deletion
Users SHALL be able to inspect orphaned folder-note sidecars in `Preferences > Data` and explicitly relink them to an existing directory or confirm deletion, preserving both notes on conflict.

#### Scenario: Manual relink rehomes an orphaned folder note to an existing folder
- **WHEN** the user confirms relinking an orphaned folder note to an existing workspace directory
- **THEN** the folder note is rehomed to that folder's canonical identity under `TargetWriteGuard`
