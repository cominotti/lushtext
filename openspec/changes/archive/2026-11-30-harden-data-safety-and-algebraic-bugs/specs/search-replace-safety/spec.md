## ADDED Requirements

### Requirement: Search query display truncation bounds Unicode characters accurately
`SearchQuerySpec::display_query` and `SearchHistoryEntry::display_query` SHALL truncate by Unicode scalar count rather than UTF-8 byte length so multi-byte characters are not truncated prematurely.

#### Scenario: Multi-byte query preserves requested character count
- **WHEN** `display_query(5)` formats `"abcdéfg"` (7 chars, 8 UTF-8 bytes)
- **THEN** the returned string retains 5 characters plus ellipsis (`"abcdé…"`) instead of cutting at byte offset 5 (`"abcd…"`)

### Requirement: Replace All recovery load hides inactive undo backups
`ReplaceBackupRecoveryLoad` SHALL expose `active_backup: Option<ReplaceUndoBackup>` rather than pairing a public `backup` field with a separate `active: bool` flag.

#### Scenario: Inactive recovery load yields no usable backup handle
- **WHEN** startup recovery finds only stale or partial Replace All backup state
- **THEN** `active_backup` is `None` and callers cannot access an unvalidated `ReplaceUndoBackup` value without matching the `Option`
