# Design: Complete Domain Value-Type Boundaries

## Context
Change 2 (`ast-rust-policy-linter-and-clippy-hardening`) installed `crates/lushtext-lint` with ratchets in `scripts/rust-ast-policy.toml` for raw boundary units, raw `draft_id`/`snapshot_id` strings, `Arc<AtomicU64>` / `*_lifetime` generations, and un-wrapped `as_ptr() as usize` pointer keys. Meanwhile, `lushtext_model::values` already proves zero-cost `#[repr(transparent)]` layouts (`Bytes`, `Sp`, `Micros`, `CharCount`, `LineIndex`, `EditorId`, `define_generation!`, `define_id!`), and `services/filesystem` already defines `FileIdentity`, `LaunchId`, and `WriteLabel`. Completing boundary adoption eliminates whole classes of unit, epoch, and 0-vs-1-based line bugs without touching hot-loop ergonomics.

## Goals / Non-Goals
**Goals:**
- Introduce only the 5 high-leverage missing boundary value-type families (`LineNumber`, `UnixSecs`/`UnixMillis`/`MonotonicMicros` + `FileTimestamp`, `DraftId`/`SnapshotId`, `TabWidth`, `StoreKey`/`WidgetPtrKey`).
- Adopt `Bytes`, `CharCount`, `Micros`, `LineIndex`, `Sp`, `FileIdentity`, `LaunchId`, `WriteLabel`, and `LushtextEditorPage::editor_id()` consistently at model, service, and UI workflow seams.
- Batch all Kani-proven `lushtext-model` and `policy.rs` value-type edits together so Kani verification runs once per affected shard.
- Lower `lushtext-lint`'s Rule 4 and Rule 6 ratchets to strict `0`.

**Non-Goals:**
- Introducing single-module micro-newtypes (`Opacity`, `ZoomPercent`, `SaveDestinationHash`, `RestorePermitId`) or rewriting `gio::Settings` around `SettingKey<T>` (cost/churn outweighs real bug prevention per adversarial review).
- Wrapping local `usize` loop counters or hot-loop internal indices (`FileOrdinal(u32)` in `palette/index` stays untouched).
- Refactoring `SearchResultItem`'s `KIND_*` discriminant or `WindowConstructionSpans`'s phase struct (owned by Change 4, which builds on Wave 3's `LineNumber`, `MonotonicMicros`, and `Micros`).

## Decisions

### D1. Five missing value-type families chosen by cross-boundary collision evidence
- **Decision**: Add `LineNumber(NonZeroU64)` (1-based counterpart to `LineIndex(u32)`, with infallible `from_zero_based(LineIndex) -> Self` and narrowing `to_zero_based(self) -> Option<LineIndex>` plus `to_zero_based_saturating(self) -> LineIndex`), `UnixSecs(u64)` / `UnixMillis(u64)` / `MonotonicMicros(i64)` (plus `FileTimestamp` in `services/filesystem`), `DraftId` / `SnapshotId` (`#[serde(transparent)]`), `TabWidth(u8)` (`1..=12` validated), and `StoreKey(usize)` / `WidgetPtrKey(usize)`.
- **Rationale**: Every one of these prevents an observed cross-module mixup (`local_history` ms vs `draft`/`recents` s vs `composition` monotonic `i64`; 0-based `BookmarkRecord` vs 1-based `LineInspector`/`SearchMatch`; `tab_width: u32` vs `u8` in `editorconfig.rs`; raw `draft_id`/`snapshot_id` strings alongside hashes/paths; 24 `as_ptr() as usize` expressions), while preserving `LineIndex(u32)` safety across the `u64 -> u32` narrowing boundary.
- **Alternatives rejected**: Introducing `Opacity`, `ZoomPercent`, `SettingKey<T>`, or per-field `u64` wrappers for `SaveAdmissionRequest::destination_identity`/`sequence` ("newtype soup" rejected by `rust.md`); silently truncating `LineNumber(NonZeroU64)` to `LineIndex(u32)` with `as u32`.

### D2. Single batched Kani wave for `lushtext-model` and `policy.rs`
- **Decision**: Apply all value-type migrations inside Kani-checked modules (`reanalysis_pacing.rs`, `buffer_replacement.rs`, `paragraph_boundary.rs`, `document_scale.rs`, `protected_fold.rs`, `protected_install.rs`, `list_budget.rs`, `ui/window/geometry/policy.rs`, `ui/editor_page/minimap/policy.rs`, `ui/editor_page/protected_view/policy.rs`) in one dedicated deliverable phase, preserving exact `#[repr(transparent)]` layouts, `#[cfg_attr(kani, derive(kani::Arbitrary))]`, and `const _: () = assert!(size_of::<T>() == size_of::<Inner>())` checks, removing `SliceBudget::BYTES_ONLY`'s `u64::MAX` sentinel in favor of `Option<CharCount>`, and updating `scripts/check-threshold-kinds.py` / `docs/thresholds.md` if typed threshold expressions change.
- **Rationale**: Amortizes Kani shard re-verification (including `core-protected-fold*` triggered by `document_scale::L_PROTECT`) across all model/policy edits in a single pass.
- **Alternatives rejected**: Migrating one model file per PR (multiplies Kani runtime); keeping raw `u64` in model modules while wrapping only in UI.

### D3. Backward-compatible serde (`DraftEntry`, `ProbeRecord::Im`) and single-syscall `FileTimestamp`
- **Decision**: Derive `#[serde(transparent)]` on all new numeric/ID wrappers (`UnixSecs`, `UnixMillis`, `MonotonicMicros`, `LineNumber`, `DraftId`, `SnapshotId`, `TabWidth`), migrate Wave 1's `DraftOrigin::FileBacked` + `DraftEntryFingerprint` (`cleanup_types.rs`) to `DraftId` and `UnixSecs` inside Wave 1's custom `serde` implementation, keep `ProbeRecord::Im` (`responsiveness_log.rs`) emitting its `-1` wire sentinel in `write_json_line`, and replace `FileFacts::{modified_at_secs, modified_at_nanos}` with `modified_at: Option<FileTimestamp>` read from one `metadata.modified()` call.
- **Rationale**: Preserves 100% compatibility with persisted JSON files and responsiveness logs while eliminating duplicate `metadata.modified()` syscalls in `filesystem/metadata.rs:130-144`.
- **Alternatives rejected**: Keeping paired `modified_at_secs` + `modified_at_nanos` options or breaking JSON-line wire logs.

### D4. Hexagonal `StoreKey` / `WidgetPtrKey` split (`lushtext-model` vs `lushtext-ui`)
- **Decision**: Keep `StoreKey(usize)` and `WidgetPtrKey(usize)` pure in `lushtext-model::values::ids` (GTK-free), place the GTK constructor helpers (`store_key(&gio::ListStore)`, `widget_ptr_key(&impl IsA<glib::Object>)`, and `Option<WidgetPtrKey>` replacing `row_text/imp.rs:381`'s `0usize` font sentinel) inside `lushtext-ui` (allowlisted in `lushtext-lint` Rule 6), and replace the 9 external `EditorId::new(editor.as_ptr() as usize)` call sites with `editor.editor_id()`.
- **Rationale**: Respects `check-hexagonal-boundaries.py` (`lushtext-model` must never import GTK/GLib/GIO) while eliminating raw `as_ptr() as usize` casts across `ui/`.
- **Alternatives rejected**: Importing `gio`/`glib` in `lushtext-model` (forbidden); using `glib::Object` strong/weak keys in every `HashMap` (higher refcount/clone overhead).

## Budget Exceptions
None. `#[repr(transparent)]` wrappers compile to identical machine representations and `FileTimestamp` removes one duplicate `metadata.modified()` call.

## GTK Axiom Ledger
No new toolkit assumptions introduced. `TabWidth(u8)` (`1..=12`) matches GtkSourceView's documented tab-width bounds.

## Timing
Verdict class: non-inferiority (touches `reanalysis_pacing`, `buffer_replacement`, `paragraph_boundary`, `document_scale`, `protected_fold`, `protected_install`, `list_budget`, `filesystem/read`, `editor_io`, `minimap/policy`, `geometry/policy`, and `save/policy` on timed open/scroll/save paths).
- **Pre-registered protocol** (per `.agents/rules/verification-runs.md`): run `scripts/measure.sh` / `invowk cmd smoke responsiveness` and `cargo bench` comparing `main` vs branch on smoke cases `baseline/small/steady-populated`, `minimap-markers/4096`, `save/during-validation`, `reload/250000`, `replace-all/run-512mib`, and Criterion groups `transient_file_load`, `save_admission_policy`, `tree_population`.
- **Pass bar**: zero regressions over `B_INTERACT_US` / `B_SETTLE_US` where `main` passes; Criterion benchmarks within 3% / 500 µs noise band confirming zero-cost `#[repr(transparent)]` codegen.
