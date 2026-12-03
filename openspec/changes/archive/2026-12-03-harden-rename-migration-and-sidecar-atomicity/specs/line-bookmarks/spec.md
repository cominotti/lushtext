# line-bookmarks Delta

## MODIFIED Requirements

### Requirement: Bookmark migrations are retryable after in-app renames
Bookmark migrations SHALL run inside the unified single-worker 2-phase rename ledger, hold `TargetWriteGuard` across target read-merge-write cycles (`S5B-3`), and surface an explicit user-actionable `Exhausted` state after `MAX_MIGRATION_ATTEMPTS` instead of abandoning entries in logs (`M-9`).

#### Scenario: Pending bookmark migration survives restart
- **WHEN** an in-app rename commits on disk and the app restarts before bookmark migration completes
- **THEN** startup recovery retries and completes the pending bookmark migration using the persisted ledger generation

#### Scenario: Completed bookmark migration clears pending state
- **WHEN** bookmark migration finishes for a renamed path or subtree
- **THEN** the completed kind is recorded and cleared from pending retry state

#### Scenario: Repeated migration failure is bounded
- **WHEN** bookmark migration fails `MAX_MIGRATION_ATTEMPTS` times
- **THEN** automatic startup retries stop and transition the entry to an explicit `Exhausted` state offering Retry and Dismiss

#### Scenario: Target write guard protects bookmark sidecar merges
- **WHEN** bookmark migration merges a source sidecar into an existing target sidecar
- **THEN** `TargetWriteGuard` covers the entire read, merge, and durable write sequence
