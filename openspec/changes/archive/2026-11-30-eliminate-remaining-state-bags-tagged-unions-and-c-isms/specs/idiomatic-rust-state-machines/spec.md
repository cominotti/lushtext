## ADDED Requirements

### Requirement: GObject row models and runtimes encode exclusive variants algebraically
GObject list-row models (`PaletteItem`, `SearchResultItem`, `FileTreeItem`, `SkippedFileRow`) and remaining workflow runtimes and `imp.rs` state bags SHALL replace `KIND_*` tags, parallel pointer maps, and correlated `Option`/`bool` fields with algebraic phase enums and single slot structs.

#### Scenario: List-row GObject eliminates KIND_* constants and partial variant state
- **WHEN** `PaletteItem` or `SearchResultItem` switches variants or retargets content
- **THEN** variant-specific fields live inside one `RefCell` enum (`PaletteItemContent` / `SearchResultKind`) without `KIND_*` integers or `0` line-number sentinels

### Requirement: Service and model tagged unions enforce mutually exclusive outcomes
Service and model tagged unions (`PeekSnapshot`, `FormatApplyOutcome`, `FormatBackupRecord`, `NotificationEvent`, `DirectoryScan`, `DirectoryPageVisitMetrics`, `RunJournalState`, `ReplaceFileProtocol`, `ChunkFacts`, `HeldEpisode`, `ProtectedAlertFacts`, `ShellReconciliation`, `automation/mod.rs`) SHALL encode mutually exclusive variants as sum types while keeping persisted and D-Bus wire compatibility.

#### Scenario: Directory page traversal cannot report two stop reasons simultaneously
- **WHEN** `DirectoryPageVisitMetrics` records why `visit_directory_pages` ended
- **THEN** `DirectoryPageStopReason` (`ReachedTerminal`, `LimitReached`, `VisitorStopped`) prevents reporting both limit-reached and visitor-stopped together

### Requirement: Remaining C-isms and AST state/tagged-union ratchets reach strict zero
Scoped RAII guards (`FileIndexMutationBatch<'a>`, `ReentrancyGuard`, `TabProjectionBatchGuard`, `ImageAdmissionTicket`, `DropTargetState`) and typed outcomes (`ControlFlow<()>`, `LossyEncodingPolicy`, explicit enums replacing non-exempt `Option<bool>` and `Result<bool, _>`) SHALL replace manual begin/end protocols, `Cell<bool>` latches, bitmasks, and raw `usize::MAX`/`u64::MAX` sentinels, lowering `lushtext-lint` Rules 1, 3, 7, and 8 to strict `0`.

#### Scenario: All remaining lushtext-lint ratchets close at zero
- **WHEN** `invowk cmd check policy` runs after Wave 4 completion
- **THEN** `lushtext-lint` reports `0` violations across mutable state bags, tagged unions, `crates/gtk-lush/`, and non-exempt `Option<bool>`/`Result<bool, _>` boundaries
