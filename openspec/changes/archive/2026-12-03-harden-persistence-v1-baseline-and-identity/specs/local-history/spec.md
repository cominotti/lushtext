# local-history Delta

## MODIFIED Requirements

### Requirement: Local history is stored as app-data lineages keyed by saved-document identity
The system SHALL store each document's local-history lineage under app data keyed by its canonical saved-document SHA-256 identity and MAY persist optional advisory `last_file_identity` (`FileIdentity`) metadata without ever auto-migrating lineages by inode alone.

#### Scenario: First snapshot creates an app-data lineage for the document
- **WHEN** the first local-history snapshot is recorded for a saved file
- **THEN** the system stores the snapshot body and lineage index inside that document's app-data lineage directory rather than in the user's project directory

#### Scenario: Identity records advisory file identity without auto-migrating
- **WHEN** a local-history lineage index is written for a saved file whose platform identity is available
- **THEN** the index records `last_file_identity` purely as advisory metadata
- **AND** opening a different path that happens to reuse that inode never auto-migrates or attaches the old lineage

### Requirement: Local-history retention stays bounded across documents
The system SHALL enforce per-document and global snapshot caps through a pure retention policy verified with Kani so indexes are persisted before pruned files are removed, neither cap is exceeded, and snapshot-ID collisions on merge never drop surviving bodies.

#### Scenario: One document lineage trims its oldest snapshots after the per-document cap
- **WHEN** a single saved document accumulates more than the per-document snapshot cap
- **THEN** the oldest snapshots for that document are pruned while the newest snapshots up to the cap remain intact

#### Scenario: Global retention trims the oldest snapshots across all lineages
- **WHEN** total retained local-history snapshots across all documents exceed the global retention cap
- **THEN** the oldest snapshots across all lineages are pruned until total stored snapshots stay within the global cap

## ADDED Requirements

### Requirement: Local-history snapshots deduplicate by byte length and SHA-256 digest
`LocalHistorySnapshotMeta` SHALL persist a validated 64-hex `ContentSha256` digest of normalized snapshot bytes, and `DeduplicateLatest` SHALL skip capture only when both `byte_len` (`Bytes`) and `content_sha256` match the newest stored snapshot.

#### Scenario: Deduplication checks both byte length and SHA-256 digest
- **WHEN** a capture boundary runs with `DeduplicateLatest`
- **THEN** the snapshot is skipped only if both `byte_len` and `content_sha256` equal the latest snapshot's metadata
