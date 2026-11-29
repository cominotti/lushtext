## ADDED Requirements

### Requirement: Draft entry and authority model valid states algebraically
`DraftManifestAuthority` SHALL be an enum distinguishing `Trusted` from `Untrusted(DraftManifestCompleteness)`, and `DraftEntry` SHALL represent untitled versus file-backed backing-mtime states (`Known`, `UnknownAtSave`, `UnprovenLeftover`) without exposing a magic `u64::MAX` sentinel in memory while keeping on-disk JSON compatibility.

#### Scenario: Unproven crash leftover cannot be misread as a real timestamp
- **WHEN** an in-memory `DraftEntry` represents an unregistered crash-leftover body
- **THEN** its backing-mtime variant is `UnprovenLeftover` rather than `Some(u64::MAX)`
- **AND** serializing and deserializing existing manifest JSON files preserves the exact legacy on-disk fields

#### Scenario: Untrusted manifest cannot carry replacement eligibility
- **WHEN** draft reconciliation reports `Partial` or `Failed` completeness
- **THEN** `DraftManifestAuthority::Untrusted` makes orphan-cleanup eligibility unrepresentable at compile time

### Requirement: Set-aside draft origin separates untitled from file-backed entries
`SetAsideDraft` SHALL represent its source with a single `SetAsideOrigin` enum (`Untitled`, `File(PathBuf)`, `UnknownFile`) instead of separate `original_path: Option<PathBuf>` and `untitled: bool` fields.

#### Scenario: Untitled set-aside entry cannot carry a backing path
- **WHEN** an untitled draft is set aside
- **THEN** `SetAsideOrigin::Untitled` holds no path field
