## ADDED Requirements

### Requirement: 1-based LineNumber and epoch/monotonic time wrappers prevent unit and offset mixups
`lushtext-model::values` SHALL provide `#[repr(transparent)]`, `Copy`, `const fn`, `#[serde(transparent)]`, Kani-compatible `LineNumber(NonZeroU64)` (1-based counterpart to `LineIndex`), `UnixSecs(u64)`, `UnixMillis(u64)`, `MonotonicMicros(i64)` (returning `Option<Micros>` elapsed), and `TabWidth(u8)` (`1..=12`), plus `DraftId` and `SnapshotId` persistence identifiers.

#### Scenario: Passing 0-based LineIndex to a 1-based LineNumber boundary fails to compile
- **WHEN** a caller passes a 0-based `BookmarkRecord.line` (`LineIndex`) into a 1-based `SearchMatch` or `LineInspector` boundary expecting `LineNumber` without calling `LineNumber::from_zero_based`
- **THEN** compilation fails with a type mismatch rather than causing an off-by-one jump

#### Scenario: Mixing epoch seconds and epoch milliseconds fails to compile
- **WHEN** a caller compares or passes a `local_history` `UnixMillis` timestamp where `draft` or `recent_documents` expects `UnixSecs`
- **THEN** compilation fails with a type mismatch

### Requirement: Existing domain and filesystem value types are enforced across boundaries
Production boundaries in `lushtext-model`, `lushtext-services`, and `lushtext-ui` SHALL use `Bytes`, `CharCount`, `Micros`, `LineIndex`, `Sp`, `EditorId`, `FileIdentity`, `LaunchId`, `WriteLabel`, and `FileTimestamp` (replacing `FileFacts`'s paired seconds/nanos options and `SliceBudget`'s `u64::MAX` sentinel), driving `lushtext-lint` value-type and raw `as_ptr() as usize` ratchets to strict `0`.

#### Scenario: Value-type and pointer-key AST ratchets reach zero
- **WHEN** `invowk cmd check policy` runs after boundary migration
- **THEN** `lushtext-lint` reports `0` violations for boundary `*_bytes`/`*_chars`/`*_us`/`*_secs`/`*_ms`/`*_lifetime` fields, `Arc<AtomicU64>` generations, raw `draft_id`/`snapshot_id: String`, and un-wrapped `as_ptr() as usize` casts
