# local-history Delta

## MODIFIED Requirements

### Requirement: Local-history lineage migrations are retryable and merge-safe
Local-history lineage migrations SHALL run inside the same single-worker 2-phase rename ledger critical section as bookmarks, notes, closed drafts, and recents so rapid sequential renames (`A -> B -> C`) never interleave across split workers or strand lineages.

#### Scenario: Pending local-history migration survives restart
- **WHEN** an in-app rename commits on disk before local-history migration completes
- **THEN** startup recovery retries and completes the pending lineage migration

#### Scenario: Target lineage is written before source cleanup
- **WHEN** migrating a lineage directory into an existing target lineage
- **THEN** the merged target index and snapshots are durably persisted before deleting the obsolete source lineage

#### Scenario: Save As never consumes pending rename lineage
- **WHEN** a user performs Save As to a new path
- **THEN** it starts a fresh history lineage without inheriting or consuming unrelated rename-migration entries

#### Scenario: Rapid sequential renames never strand sidecars or history
- **WHEN** a user renames `A -> B` and immediately `B -> C` across the unified migration worker
- **THEN** `migration_operation_lock` serializes the entire `A -> B` and `B -> C` migrations so all sidecars and history arrive at `C`
