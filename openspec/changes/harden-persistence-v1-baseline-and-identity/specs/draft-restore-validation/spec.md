# draft-restore-validation Delta

## MODIFIED Requirements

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
