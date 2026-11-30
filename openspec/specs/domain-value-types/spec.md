# domain-value-types Specification

## Purpose

Replace ambiguous primitive integers and multi-boolean parameter lists at LushText domain, service, and workflow boundaries with zero-cost, layout-verified Rust value types, typed generations, domain IDs, and enums.

## Requirements

### Requirement: Typed generations and domain IDs share zero-cost representation
`lushtext-model::values` SHALL provide `#[repr(transparent)]`, `Copy`, `const fn`, Kani-compatible (`#[cfg_attr(kani, derive(kani::Arbitrary))]`) typed generation and ID wrappers via `define_generation!` and `define_id!`, verified by compile-time `size_of` assertions and used for workflow generations and `EditorId`.

#### Scenario: Swapping distinct generations fails at compile time
- **WHEN** a caller passes `PolicyGeneration` where `AccessGeneration` is expected (such as in `EditorResidency`)
- **THEN** compilation fails with a type mismatch rather than accepting an implicit `u64` swap

#### Scenario: Raw generation and editor_id fields are ratcheted at boundaries
- **WHEN** a new raw `u64`/`u32`/`usize` field named `*generation*` or `editor_id` is added to `seams.rs`, `policy.rs`, or a `*State`/`*Session` struct
- **THEN** `scripts/check-domain-value-types.py` (in `make check-policy`) fails naming the file and field

### Requirement: Domain units use distinct zero-cost value types across boundaries
`lushtext-model::values` SHALL define `Bytes(u64)`, `Sp(i32)`, `Micros(u64)`, `CharCount(u64)`, and `LineIndex(u32)` as `#[repr(transparent)]`, `Copy`, `const fn` types with saturating arithmetic and `const assert!(size_of::<T>() == size_of::<Inner>())`. Pure geometry and memory policies SHALL use `Sp` and `Bytes`/`CharCount` across module boundaries, leaving local loop indices as primitives.

#### Scenario: Whole-pixel geometry policies prevent unit confusion
- **WHEN** `ui/window/geometry/policy.rs`, `ui/window/focus_mode/policy.rs`, `ui/sidebar/width_preset.rs`, or `ui/window/tab_overflow/policy.rs` computes pixel widths or margins
- **THEN** widths and margins carry `Sp` rather than bare `i32`, preventing accidental mixing with raw divisors or Pango units

#### Scenario: Local loop indices stay ergonomic primitives
- **WHEN** a function iterates over a slice or buffer with a local loop index or temporary count
- **THEN** it uses `usize` without introducing newtype boilerplate

### Requirement: Multi-boolean parameter lists are replaced by typed enums or fact structs
Production functions SHALL NOT accept two or more positional `bool` parameters (`clippy::fn_params_excessive_bools = "deny"` with `max-fn-params-bools = 1` in `clippy.toml`). Multi-flag boundaries SHALL take 1-byte `Copy` two-variant enums or named `Copy` fact structs.

#### Scenario: Positional boolean transposition becomes unrepresentable
- **WHEN** a multi-flag policy function such as `draft_candidate_is_eligible` is called
- **THEN** each flag is a distinct `Copy` enum or named field in a fact struct so swapping two flags fails to compile

#### Scenario: New multi-bool production signature fails Clippy
- **WHEN** a production function is written with `>= 2` positional `bool` parameters
- **THEN** `make check` fails on `clippy::fn_params_excessive_bools`

### Requirement: Value-type gate self-test proves layout and field checks
`scripts/check-domain-value-types.py --self-test` SHALL prove failure on a raw `*generation*` field in a boundary file, a missing `size_of` assertion on a unit wrapper in `lushtext-model/src/values/`, and passing behavior on conforming wrappers.

#### Scenario: Missing layout assertion fails policy self-test
- **WHEN** a unit wrapper in `lushtext-model/src/values/` omits its `const _: () = assert!(size_of::<...>() == ...)` check
- **THEN** `scripts/check-domain-value-types.py` fails naming the type

### Requirement: Boundary value-type enforcement covers unit suffixes, atomic generations, and pointer keys
Policy checks SHALL detect untyped `*_lifetime` or `Arc<AtomicU64>` generations, raw `*_bytes`/`*_chars`/`*_us`/`*_secs`/`*_ms` boundary fields, raw `draft_id`/`snapshot_id: String` fields, and un-wrapped `as_ptr() as usize` casts outside approved identity wrappers and UI constructor helpers (`editor_id`, `store_key`, `widget_ptr_key`), subject to an explicit hot-loop/FFI/Kani allowlist.

#### Scenario: Unwrapped boundary byte field or raw pointer cast fails AST audit
- **WHEN** a workflow boundary struct outside the allowlist declares a raw `*_bytes: u64` field or casts `as_ptr() as usize` outside an approved constructor
- **THEN** the AST policy audit reports the violation against its active ratchet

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
