# line-bookmarks Delta

## ADDED Requirements

### Requirement: Orphaned bookmark sidecars support manual relink and confirmed deletion
Users SHALL be able to inspect orphaned bookmark sidecars in `Preferences > Data` and explicitly relink them to a saved file (merging bookmarks under `TargetWriteGuard`) or delete them after confirmation.

#### Scenario: Manual relink merges orphaned bookmarks into a target file
- **WHEN** the user confirms relinking an orphaned bookmark sidecar to an existing file
- **THEN** its bookmarks merge under `TargetWriteGuard` into the target file's canonical bookmark sidecar
