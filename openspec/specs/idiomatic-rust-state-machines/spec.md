# idiomatic-rust-state-machines Specification

## Purpose

Replace flat parallel bool/Option workflow state bags, oversized GObject imp.rs containers, multi-slot callback farms, and C/C++-style patterns with algebraic Rust phase enums, thin widget adapters, and ratcheted policy gates.

## Requirements

### Requirement: Workflow lifecycle states use algebraic phase enums rather than flat flag bags
Workflow runtime state (`*State`, `*Session`, `*Progress`) SHALL model mutually exclusive lifecycle phases as sum-type enum variants rather than parallel `Cell<bool>` and `RefCell<Option<_>>` fields, transitioning via full-value replacement (`mem::take` / `RefCell::replace`) outside active borrows.

#### Scenario: Impossible partial state becomes unrepresentable
- **WHEN** a workflow such as `LoadState`, `TabOverflowState`, `SearchPreviewState`, `DraftState`, or `BufferReplacementSession` moves between phases
- **THEN** phase-specific fields live inside that phase's enum variant rather than as independent nullable/boolean fields
- **AND** manual field-by-field `reset_*_state` functions are replaced by resetting the whole enum to `Idle`

#### Scenario: Evidence surfaces remain side-effect-free and borrow-safe
- **WHEN** an `evidence.rs` accessor reads a consolidated phase enum
- **THEN** it copies scalars before releasing the borrow and continues to pass its side-effect-freedom and disposal-honesty proofs

### Requirement: C/C++-style sentinels, index loops, and unchecked casts are avoided
Workspace Clippy SHALL deny `struct_excessive_bools` (`max-struct-bools = 3`, reasoned `#[expect]` allowed only on `*Evidence`/`*Snapshot` DTOs, domain fact/feature masks, and Kani harnesses) and `cast_possible_wrap`. GTK `-1` sentinels SHALL convert to `Option` at adapter edges, and non-SIMD/non-cursor loops SHALL prefer iterators over `while idx < len`.

#### Scenario: GTK -1 sentinel converts to Option at the adapter boundary
- **WHEN** GtkSourceView or GTK returns `-1` for an indeterminate count or unset dimension
- **THEN** the adapter wrapper converts it to `Option` immediately so pure `policy.rs` modules never branch on `-1`

#### Scenario: Excessive boolean structs fail Clippy outside allowlisted categories
- **WHEN** a runtime state struct carries four or more raw `bool` fields without an evidence DTO, domain mask/facts, or Kani harness reason
- **THEN** `make check` fails on `clippy::struct_excessive_bools`

### Requirement: Idiomatic state and C-ism ceilings are gated with self-tests
`scripts/check-idiomatic-state.py` (with `--self-test`, run in `make check-policy`) SHALL enforce ratchets on parallel `Cell<bool>`/`RefCell<Option<_>>` state bags, `imp.rs` line counts (`<= 500` lines target), `Box<dyn Fn...>` slots per `imp.rs` (`<= 2` target), manual `reset_*_state` functions, and `-1` sentinels outside FFI wrappers.

#### Scenario: Gate self-test proves detection of every C-ism regression
- **WHEN** `python3 scripts/check-idiomatic-state.py --self-test` runs
- **THEN** it proves failure on an oversized `imp.rs` (`> 500` lines), a multi-callback `imp.rs` farm, a `>= 4` flag+option `*State` bag, a `reset_*_state` function, and a non-FFI `-1` sentinel

### Requirement: Mutable state and tagged-union checks cover all mutable structs and GTK Lush crates
Idiomatic-state checks SHALL inspect all mutable structs regardless of suffix (excluding `*Evidence`/`*Snapshot`/`*Facts` DTOs and Kani models), resolve local `type` callback aliases in `imp.rs`, detect `KIND_*` tagged-union discriminants, cover `crates/gtk-lush/`, and ratchet non-DTO/non-ARIA `pub`/`pub(crate)` `Option<bool>` and `Result<bool, _>` boundaries.

#### Scenario: Non-State mutable bag and GTK Lush state pair are detected while D-Bus DTOs stay exempt
- **WHEN** a `*Runtime` struct holds four correlated `bool`/`Option` fields or a `crates/gtk-lush/` widget tracks state via correlated `Cell<bool>` flags, while `automation/mod.rs` keeps serialized `Option<bool>` wire fields
- **THEN** the AST policy linter ratchets the runtime and `gtk-lush` findings without flagging serialized automation DTOs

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
