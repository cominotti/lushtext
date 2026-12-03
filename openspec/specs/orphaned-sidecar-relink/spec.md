# orphaned-sidecar-relink Specification

## Purpose

Defines conservative scanning, bounded advisory matching, manual confirmation-gated relinking, and confirmed deletion for orphaned local-history, bookmark, document-note, and folder-note sidecars in `Preferences > Data`.

## Requirements

### Requirement: Bounded scanner classifies orphaned records conservatively
The orphan scanner SHALL walk `local-history/`, `bookmarks/`, `document-notes/`, and `folder-notes/` within scan bounds and classify a record as orphaned ONLY when both `canonical_path` and `display_path` resolve to `PathStatus::Missing`, never when `Unreadable` or unmounted.

#### Scenario: Missing file or folder is classified as orphaned
- **WHEN** a sidecar or history index points to paths that both report `PathStatus::Missing`
- **THEN** the scanner includes that record in the orphaned list with its stored display path and metadata summary

#### Scenario: Unreadable or unmounted parent is never classified as orphaned
- **WHEN** inspecting a sidecar's backing path returns `EACCES`, `EIO`, or another unreadable error
- **THEN** the scanner excludes the entry from orphaned candidates and never deletes or offers destructive cleanup

### Requirement: Preferences Data exposes manual Relink and confirmed Delete actions
`Preferences > Data` SHALL present an "Orphaned History & Notes" section (hidden when zero orphans exist) offering explicit **Relink…** via a file/folder chooser and confirmed **Delete…** actions, with optional advisory-only workspace match hints that are NEVER auto-applied.

#### Scenario: Advisory hints never auto-relink without user confirmation
- **WHEN** an orphaned record shares `last_file_identity` or `content_sha256` with an existing workspace file
- **THEN** the UI MAY display that file as a suggestion inside the Relink chooser, but performs zero migration until the user confirms the target

#### Scenario: Confirmed Delete removes only the selected orphaned record
- **WHEN** the user activates Delete on an orphaned record and confirms
- **THEN** only that record's sidecar file or history lineage directory is removed cleanly

### Requirement: Relink executes under lock and preserves conflicting target data
Manual **Relink…** SHALL acquire `migration_operation_lock` and `TargetWriteGuard`, migrate the orphaned record to the confirmed target path using service merge rules, and preserve both sides if an ambiguous note timestamp conflict exists.

#### Scenario: Relink merges safely into existing target history or bookmarks
- **WHEN** a user relinks an orphaned record to a destination file that already has sidecars or history
- **THEN** the service merges non-conflicting entries under `TargetWriteGuard` and retains both sides on ambiguous note conflicts

### Requirement: Orphan classification and relink policy are Kani-verified
Pure `orphan_relink::policy` SHALL be verified with Kani so `Unreadable` paths never classify as orphaned, advisory suggestions never auto-apply, and destination conflicts never discard target data.

#### Scenario: Kani proves non-destructive orphan classification invariants
- **WHEN** `core-move-and-relink` verifies `orphan_relink::policy`
- **THEN** unreadable paths, unconfirmed suggestions, and ambiguous conflicts all preserve existing records
