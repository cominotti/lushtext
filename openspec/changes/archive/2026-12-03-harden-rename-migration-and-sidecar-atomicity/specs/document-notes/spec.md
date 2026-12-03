# document-notes Delta

## MODIFIED Requirements

### Requirement: Document-note migrations are retryable after in-app renames
Document-note migrations SHALL participate in the 2-phase write-ahead rename ledger (`PreRename` -> `Committed`), execute in the single unified post-rename critical section, and hold `TargetWriteGuard` across target note read-merge-write cycles.

#### Scenario: Pending document-note migration survives restart
- **WHEN** a rename commits on disk before document-note migration finishes
- **THEN** startup recovery resumes and completes the pending document-note migration

#### Scenario: Completed document-note migration clears pending state
- **WHEN** document-note migration finishes for a renamed file or directory
- **THEN** its kind state is marked completed and retired once all kinds succeed

#### Scenario: Migration failure warns without losing note text
- **WHEN** document-note migration encounters a failure or conflict
- **THEN** the warning surfaces without deleting either source or target note content

#### Scenario: Target write guard protects note sidecar merges
- **WHEN** document-note or folder-note migration merges into an existing target sidecar
- **THEN** `TargetWriteGuard` spans the entire read, merge, and durable write sequence
