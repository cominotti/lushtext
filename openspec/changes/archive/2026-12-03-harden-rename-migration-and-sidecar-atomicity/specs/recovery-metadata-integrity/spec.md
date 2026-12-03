# recovery-metadata-integrity Delta

## ADDED Requirements

### Requirement: Two-phase rename migration ledger prevents crash orphans and silent abandonment
`migration-ledger.json` SHALL record a `PreRename` entry carrying `expected_identity` before renaming user files, promote it to `Committed` on rename success, resolve interrupted `PreRename` entries conservatively via `lstat`, and transition exhausted entries to an explicit `Exhausted` / `NeedsAttention` UI-actionable state.

#### Scenario: Crash before filesystem rename aborts PreRename safely
- **WHEN** LushText crashes after recording `PreRename` and before renaming the file on disk
- **THEN** startup recovery sees `old_path` matching `expected_identity` and clears the `PreRename` entry without moving sidecars

#### Scenario: Crash after filesystem rename promotes PreRename and migrates sidecars
- **WHEN** LushText crashes after the disk rename succeeded and before `Committed` was written
- **THEN** startup recovery sees `new_path` matching `expected_identity` with `old_path` gone, promotes the entry to `Committed`, and migrates sidecars

#### Scenario: Ambiguous disk state marks NeedsAttention without moving sidecars
- **WHEN** startup recovery finds both or neither path matching `expected_identity` for a `PreRename` entry
- **THEN** it transitions the entry to `NeedsAttention` instead of moving sidecars blindly

#### Scenario: Exhausted migration entries remain actionable in Preferences Data
- **WHEN** a migration kind exceeds `MAX_MIGRATION_ATTEMPTS`
- **THEN** the ledger marks it `Exhausted` and `Preferences > Data` surfaces Retry and Dismiss actions
