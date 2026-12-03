# recent-open-popover Delta

## ADDED Requirements

### Requirement: Recent document persistence uses a v1 envelope and guards concurrent loads
`recent-documents.json` SHALL persist under the `dev.cominotti.lushtext.recent-documents` v1 envelope while remaining non-blocking on recovery defaults, and `load_recent_documents_async` SHALL reject concurrent overlapping startup loads so in-flight removals are never discarded.

#### Scenario: Concurrent recent-document load call does not clear in-flight removals
- **WHEN** a user removes a recent entry while a startup `load_recent_documents_async` is in flight and another load call occurs
- **THEN** the re-entrancy guard ignores the duplicate call without clearing `removed_while_loading`
- **AND** the removed entry does not reappear once the startup load merges
