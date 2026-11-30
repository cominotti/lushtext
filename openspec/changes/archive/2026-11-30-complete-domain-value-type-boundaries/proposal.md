# Proposal: Complete Domain Value-Type Boundaries

## Why
Although `lushtext_model::values` already defines `Bytes`, `Sp`, `Micros`, `CharCount`, `LineIndex`, `EditorId`, and `define_generation!`, adoption remains incomplete on `main` (`fb2717f0`, following Waves 1–2): `LineIndex` is used in only 2 production files, dozens of boundary structs mix raw `u64` bytes/chars/microseconds/seconds/millis side by side (e.g., `SaveAdmissionRequest` has 6 raw `u64` fields; `FileLoadAdmissionRequest` has 4), 1-based line numbers (`SearchMatch`, `LineInspector`, `BookmarkEditError`) silently collide with 0-based `LineIndex` lines, `draft_id`/`snapshot_id` stay raw `String`s, and 24 `as_ptr() as usize` expressions duplicate raw pointer keys.

## Baseline
Measured on `main` (`fb2717f0`, with Wave 2 `crates/lushtext-lint` ratchets active):
- **Under-adopted existing `values::*` types**: `LineIndex` appears in only `2` production files (`9` matches); `reanalysis_pacing.rs`, `buffer_replacement.rs`, `paragraph_boundary.rs`, `document_scale.rs`, `file_load.rs`, `plain_disposal.rs`, `highlight_chunking.rs`, `protected_install.rs`, `list_budget.rs`, `construction_spans.rs`, `content_search.rs`, `workspace_search.rs`, `filesystem/{types,read}.rs`, `editor_io/mod.rs`, `bookmark_excerpt.rs`, `save/policy.rs`, and `window/local_history/evidence.rs:58` (`usize` vs `u64` mismatch) still pass raw `u64`/`u32`/`usize`/`i32` at module boundaries.
- **Missing high-leverage value types**: 1-based vs 0-based line mixing across bookmarks, `LineInspector`, `SearchMatch`, and `Replacement`; mixed `UnixSecs` vs `UnixMillis` (`local_history` ms vs `draft`/`recent_documents` s vs `search_backup` ns) plus duplicate `now_*secs()` helpers and duplicate `metadata.modified()` calls in `FileFacts`; raw `draft_id: String` (8 structs, ~20 signatures) and `snapshot_id: String`; `TabWidth` (`u32` vs `u8` in `FormattingOverrides` / `IndentWidthSetting`); `9` external `EditorId::new(editor.as_ptr() as usize)` calls duplicating `LushtextEditorPage::editor_id()` (`editor_page/mod.rs:666`) plus `15` other `as_ptr() as usize` expressions across `8` production files (`tab_strip/`, `search_panel/`, `row_text/`, `all_tabs_*`, `workspace_section/`, `notes/`), including `row_text/imp.rs:381`'s `0usize` font sentinel.
- **Repeated raw `services::filesystem` identifiers**: `search_backup::TargetIdentity` and `DraftOrphanBodyCandidate` duplicate `FileIdentity`, `LeftoverClock` (`leftovers.rs:66`) duplicates `LaunchId` (which `ReplaceJournalManifest` already uses), and `DurableTempName` discards `WriteLabel`.

## What Changes
- **Add 5 high-leverage boundary value-type families (all numeric wrappers `#[repr(transparent)]`, `Copy`, `const fn`, `#[serde(transparent)]`, Kani-compatible, compile-time `size_of` assertions)**:
  1. `LineNumber(NonZeroU64)` (1-based) paired with `LineIndex(u32)` (0-based) via infallible `from_zero_based(LineIndex) -> LineNumber` and narrowing `to_zero_based(self) -> Option<LineIndex>` (plus `to_zero_based_saturating` for UI scrolling).
  2. `UnixSecs(u64)`, `UnixMillis(u64)`, and `MonotonicMicros(i64)` (`checked_elapsed(since) -> Option<Micros>`), plus `FileTimestamp` unifying `FileFacts::{modified_at_secs, modified_at_nanos}` and retiring duplicate `now_*secs()` helpers (`sidecar_identity`, `editor_io`, `recent_documents`, `format_upgrade/backup`).
  3. `DraftId` and `SnapshotId` (`#[serde(transparent)]`, matching `BookmarkId` and `WorkspaceId`, with `DraftId::is_untitled()`), updating Wave 1's `DraftEntry` custom `serde` and `DraftEntryFingerprint` (`cleanup_types.rs`).
  4. `TabWidth(u8)` (validated `1..=12` via `const fn new(u8) -> Option<Self>`), unifying `FormattingOverrides::tab_width` and `IndentWidthSetting::Spaces`.
  5. `StoreKey(usize)` / `WidgetPtrKey(usize)` in `lushtext-model::values::ids` paired with GTK constructor helpers (`store_key(&gio::ListStore)`, `widget_ptr_key(&impl IsA<glib::Object>)`, and `Option<WidgetPtrKey>` in `row_text/imp.rs`) in `lushtext-ui` (keeping `lushtext-model` GTK-free), plus `ScanLifetimeGeneration`, `MinimapLifetimeGeneration`, `SaveRequestId`, `CloseSaveSessionId`, `FileLoadRequestId`, `FileLoadOwnerId`, `LoadSequence`, `PeekGeneration` via `define_id!`/`define_generation!`, and replacing the 9 external `EditorId::new(editor.as_ptr() as usize)` calls with `editor.editor_id()`.
- **Reuse existing `services::filesystem` and `lushtext_model::values` types across boundaries**:
  - Reuse `FileIdentity`, `LaunchId`, and `WriteLabel` in `search_backup.rs`, `cleanup_types.rs`, `leftovers.rs`, and `temp_name.rs`.
  - Adopt `Bytes`, `CharCount`, `Micros`, `LineIndex`, and `Sp` across remaining model modules (batched in one Kani-verified phase), service boundaries (`filesystem`, `editor_io`, `workspace`, `persistence`, `notes`, `search`, `instrumentation` keeping `ProbeRecord::Im`'s `-1` wire sentinel), and UI workflow seams (`save/policy.rs`, `editor_page`, `window`, `command_palette`, `markdown_preview`, `list_retirement`, `settings_writes`, `font_zoom`), unifying `local_history/evidence.rs` (`Micros`).
- **Close value-type & pointer-key AST ratchets**: Drive `lushtext-lint`'s boundary value-type (Rules 4) and raw `as_ptr() as usize` (Rule 6) ratchets in `scripts/rust-ast-policy.toml` to **strict `0`**.

## Non-goals
- **No newtype soup**: No `Opacity`, `ZoomPercent`, `SettingKey<T>` GSettings rewrite, or single-file micro-newtypes (`SaveDestinationHash`, `SaveQueueSequence`, `RestorePermitId`, `DraftMutationEpoch`); `EditorId` + `Bytes` + `SaveRequestId` + `CloseSaveSessionId` already prevent adjacent-`u64` swaps in `SaveAdmissionRequest`.
- Leaving local loop indices (`usize`), slice indexing, and single-function temporaries as primitives per `rust.md` ("No newtype soup").
- Altering `docs/thresholds.md` policy numbers or changing persisted JSON / JSON-line wire layouts (`#[serde(transparent)]` preserves layouts).
- Refactoring `SearchResultItem`'s `KIND_*` / `0` line sentinel or other `*Runtime` / `imp.rs` / `gtk-lush` state machines and tagged unions (Change 4: `eliminate-remaining-state-bags-tagged-unions-and-c-isms`).

## User-visible impact
Zero user-visible behavioral change compared with `main`. Prevents compile-time-undetectable unit swaps (bytes vs. chars vs. microseconds, seconds vs. milliseconds, 0-based vs. 1-based lines, raw `u64` request/owner/weight swaps) and eliminates duplicate `metadata.modified()` syscalls per file-fact probe.

## Capabilities

### New Capabilities
*(None)*

### Modified Capabilities
- `domain-value-types`: Expand zero-cost boundary value types with `LineNumber`, `UnixSecs`/`UnixMillis`/`MonotonicMicros`, `DraftId`/`SnapshotId`, `TabWidth`, and `StoreKey`/`WidgetPtrKey`, complete `Bytes`/`CharCount`/`Micros`/`LineIndex`/`Sp` boundary adoption, and lower AST value-type and raw pointer-cast ratchets to `0`.

## Impact
- **Code**: `crates/lushtext-model/src/{values/, document/, budgets/, workspace/, persistence/}`, `crates/lushtext-services/src/{filesystem/, editor_io/, workspace/, persistence/, notes/, search/, instrumentation/}`, `crates/lushtext-ui/src/ui/{editor_page/, window/, command_palette/, markdown_preview/, row_text/, tab_strip/, search_panel/, sidebar/, list_retirement.rs, settings_writes.rs, font_zoom.rs}`, `scripts/check-threshold-kinds.py` (if new unit types or `const` constructors need parser support), `scripts/rust-ast-policy.toml` (lowering Rules 4 & 6 ratchets to `0`).
- **Docs**: `AGENTS.md`, `.agents/rules/rust.md`, `docs/thresholds.md` (typed threshold declarations; policy numbers unchanged), `docs/workflow-readability-matrix.md` (re-derived measured cells if workflow files change materially), `docs/next/formal-verification.md` (if any Kani harness edits occur), `docs/next/idiomatic-rust-hexagonal-programme.md`.
