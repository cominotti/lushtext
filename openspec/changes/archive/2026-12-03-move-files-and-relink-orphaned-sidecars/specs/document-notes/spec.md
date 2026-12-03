# document-notes Delta

## ADDED Requirements

### Requirement: Orphaned document-note sidecars support manual relink and confirmed deletion
Users SHALL be able to inspect orphaned document-note sidecars in `Preferences > Data` and explicitly relink them to a saved file or confirm deletion, preserving both notes on timestamp conflict.

#### Scenario: Manual relink migrates an orphaned document note cleanly
- **WHEN** the user confirms relinking an orphaned document note to an existing file without a conflicting newer note
- **THEN** the document note is rehomed to that file's canonical sidecar identity under `TargetWriteGuard`
