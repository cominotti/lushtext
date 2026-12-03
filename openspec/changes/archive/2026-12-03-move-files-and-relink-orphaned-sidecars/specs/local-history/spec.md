# local-history Delta

## ADDED Requirements

### Requirement: Orphaned local-history lineages support manual relink and confirmed deletion
Users SHALL be able to inspect orphaned local-history lineages in `Preferences > Data` and explicitly relink them to an existing saved file (merging snapshots safely) or delete them after confirmation, without automatic inode-based reattachment.

#### Scenario: Manual relink re-keys and merges an orphaned history lineage
- **WHEN** the user confirms relinking an orphaned history lineage to a target file in `Preferences > Data`
- **THEN** its snapshots migrate under `migration_operation_lock` to the target file's canonical lineage directory and become browsable immediately
