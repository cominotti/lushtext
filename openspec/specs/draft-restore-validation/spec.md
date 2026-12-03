# draft-restore-validation Specification

## Purpose
Validate a file-backed draft against its backing file's freshness before restoring it, and preserve a stale draft recoverably (set-aside copy plus local history where policy accepts it) instead of destroying it when the file changed externally.

## Requirements

### Requirement: File-backed draft restore validates backing file freshness
The system SHALL persist tagged `backing_freshness` metadata (`verified` with `FileTimestamp`, `Bytes`, optional `FileIdentity`, and bounded `ContentSha256`; `unknown_at_save`; `unproven_leftover` without sentinel integers) and restore only when pure `freshness_policy` proves the backing file unchanged.

#### Scenario: Restore a file-backed draft when the backing file is unchanged
- **WHEN** LushText opens a file-backed tab with a stored draft whose `mtime`, `byte_size`, and optional identity match the backing file on disk
- **THEN** the system restores the draft content into the editor without reading the backing file for hashing
- **AND** the editor shows the normal draft-restored warning for that file

#### Scenario: Skip a file-backed draft when the backing file changed externally
- **WHEN** LushText opens a file-backed tab with a stored draft and `byte_size` changed or `mtime` changed with a differing or absent `backing_sha256`
- **THEN** the system keeps the current on-disk file contents in the editor
- **AND** it does not apply the stored draft content
- **AND** the editor shows a warning that the unsaved edits were kept, because the file changed externally, naming local history when it accepted them and the set-aside location otherwise
- **AND** when the edits went to local history, the warning offers an action that opens the local-history browser for that file

#### Scenario: Detect same-second external edit via subsecond timestamp or content digest
- **WHEN** another process edits a backing file within the same whole second after an autosaved draft
- **THEN** subsecond `mtime_nanos`, `byte_size`, or `backing_sha256` detects the divergence and classifies the draft as stale

#### Scenario: Tolerate metadata-only identity drift when bounded backing digest matches
- **WHEN** a Flatpak document portal remount, FUSE layer, or `touch` changes `(device, inode)` or `mtime` without altering `byte_size` or the bounded `backing_sha256`
- **THEN** `freshness_policy` verifies the matching SHA-256 digest and restores the draft instead of falsely marking it stale

### Requirement: Stale file-backed drafts are discarded after a confirmed mismatch
The system SHALL retire a file-backed draft from the draft journal after skipping its restore because the backing file changed externally, so that the same stale draft is not offered again on later opens. Before retiring it, the system SHALL preserve the stale body recoverably in two layers. First, it SHALL durably copy the body byte-identically into the drafts set-aside location. That location is never pruned, and the body counts as preserved only once this copy is durable. Then, whenever local-history policy accepts the file, the system SHALL also record the body as a local-history snapshot of the backing file, using the existing while-editing snapshot origin and the draft's save time. Local history accepts the file when the file and body are within size policy, snapshot normalization leaves the text byte-identical, and retention keeps the back-dated snapshot. The preserved body MUST outlive the draft journal entry and MUST be reachable through a user-visible recovery surface. Preservation MUST NOT change any persisted local-history format.

#### Scenario: Reopen a file after a stale draft was skipped
- **WHEN** a file-backed draft was previously skipped because the backing file mtime no longer matched
- **THEN** opening that same file again does not restore the stale draft
- **AND** the earlier stale-draft warning does not appear again unless a newer draft was written afterward

#### Scenario: Stale edits are kept in local history
- **WHEN** a stale file-backed draft is skipped for a file within local-history policy
- **THEN** the drafts set-aside location holds a byte-identical copy of the stale draft body
- **AND** the file's local history contains a while-editing snapshot whose content is byte-identical to the stale draft body and whose time is the draft's save time
- **AND** the user can preview and restore it through the local-history browser, reversibly

#### Scenario: Local-history retention cannot lose stale edits
- **WHEN** local-history retention later prunes the back-dated snapshot of a stale draft
- **THEN** the byte-identical copy in the drafts set-aside location remains

#### Scenario: Stale edits for a file outside local-history policy are set aside
- **WHEN** a stale file-backed draft is skipped for a file that local history does not accept
- **THEN** the body is preserved byte-identically in the drafts set-aside location
- **AND** the warning names that location

#### Scenario: Preservation failure keeps the draft
- **WHEN** preserving a stale draft body fails
- **THEN** the draft body and its manifest entry remain in place
- **AND** the draft is not offered for restore over the changed file, and a diagnostic reports the preservation failure

### Requirement: Untitled draft recovery remains unchanged
The system SHALL continue to restore untitled drafts without file-backed freshness validation.

#### Scenario: Restore an untitled draft
- **WHEN** LushText restores an untitled tab that has stored draft content but no backing file path
- **THEN** the system restores that untitled draft content
- **AND** file-backed mtime validation does not block the untitled restore

### Requirement: File-backed draft validation is applied consistently during preload and direct open
The system SHALL use the same file-backed draft restore decision during startup preload and later direct file-open checks. Matching drafts MUST restore, stale drafts MUST warn once and be cleaned up, and unavailable or missing drafts MUST be skipped in both paths without inventing a second restore policy.

#### Scenario: Startup preload uses the same matching-draft validation outcome
- **WHEN** startup preload evaluates a file-backed draft whose recorded mtime still matches the backing file
- **THEN** the draft is treated as safe to restore
- **AND** the later editor restore uses that prevalidated restore outcome

#### Scenario: Direct open uses the same stale-draft validation outcome
- **WHEN** a later file-open check evaluates a file-backed draft whose recorded mtime no longer matches the backing file
- **THEN** the draft is treated as stale
- **AND** the same skip-and-warn behavior used during startup restore applies

### Requirement: Confirmed stale draft cleanup removes both content and manifest state
The system SHALL remove the stale draft's body from the drafts directory and its manifest entry from persisted draft state, once its content has been durably preserved, so that no leftover draft-journal record can be offered again by either restore path.

#### Scenario: Stale draft cleanup removes file and manifest entry after preservation
- **WHEN** a file-backed draft is skipped because its backing file changed externally and its content was durably preserved
- **THEN** the stale draft file is deleted from the drafts directory
- **AND** the corresponding manifest entry is removed from persisted draft state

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
