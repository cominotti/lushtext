# Proposal: Harden Data Safety and Algebraic Bugs

## Why
A full-workspace audit of `main` (`fb2717f0`) uncovered concrete correctness, data-safety, and production-hygiene defects that bypassed existing regex gates: UTF-8 byte truncation in `display_query(max_chars)`, a truncating `usize as u32` cast in `editorconfig.rs`, a re-entrancy callback drop bug in `bookmarks.rs`, un-gated test fault-injection code in `format_upgrade/apply.rs`, panicking/colliding `generate_id()` in `workspace/mod.rs`, up to 16 MiB `serde_json::Value::clone()` in `json_format.rs`, silent fallback decoding in `gtk-lush-proof-harness`, and algebraic gaps across draft recovery, save, session restore, and inline alerts.

## Baseline
Measured on `main` (`fb2717f0` / `85fe2000`) across `crates/lushtext-{model,services,ui}`, `crates/gtk-lush/proof-harness`, and `crates/cargo-gtk-proof` (where `invowk cmd check`, `invowk cmd test unit`, and `invowk cmd test widget` currently pass without catching these defects):
- **UTF-8 unit bug**: `SearchQuerySpec::display_query` (`content_search.rs:324`) and `SearchHistoryEntry::display_query` (`:1049`) pass `max_chars: usize` into `.len()` and `.floor_char_boundary(max_chars)` (UTF-8 bytes; existing test at `:1130` asserts 4 chars for `max_chars = 5` on `"abcdéfg"`).
- **Truncating cast & clock/collision bug**: `editorconfig.rs:79` evaluates `(w as u32).clamp(1, 12)` (`2^32` truncates to `0` and clamps up to `1` instead of `12`); `workspace/mod.rs:431` calls `.expect()` on `UNIX_EPOCH` with no atomic tie-breaker.
- **Re-entrancy & un-gated test code**: `bookmarks.rs:544` takes and re-inserts `Box<dyn Fn()>` across invocation (dropping nested updates); `format_upgrade/apply.rs:99-123` compiles `FormatApplyOptions` / `FormatApplyFailureSeams` and 6 `"test seam"` branches without `#[cfg(test)]`.
- **Data-safety & algebraic gaps**: `ReplaceBackupRecoveryLoad` (`search_backup.rs:230`) exposes `pub backup` beside `pub active: bool`; `RecoveryDiagnostic` (`recovery_metadata.rs:235`) stores denormalized `pub replacement_allowed: bool` (and `copy_into_quarantine()` at `:1111` reuses `CopiedToQuarantine` with `replacement_allowed: false`); `DraftEntry` (`draft.rs:89, 100-104`) encodes 3 states via `UNPROVEN_BACKING_MTIME_SECS = u64::MAX` (`docs/thresholds.md:397`) and `Option<PathBuf>` (consumed by `cleanup_types.rs:16` `DraftEntryFingerprint`); `DraftManifestAuthority` (`draft.rs:38`) exposes two `pub` fields allowing `Partial + Eligible`; `LineEnding::Mixed` (`encoding.rs:145`) leaks into `save_line_ending` and `FormattingOverrides`; `SetAsideDraft` (`draft_service.rs:275`) pairs `original_path: Option<PathBuf>` with `untitled: bool`.
- **UI & proof-tooling gaps**: `SaveWriteOutcome` (`save/execution.rs:127`) flattens `SaveTextDisposition` into 4 correlated fields + `Option<SavePayloadPermit>` (forcing `unwrap_or(DocumentProfile::EMPTY)` at `:490`); `SessionRestoreAdmission` (`session_restore/policy.rs:51`) pairs `Option<Tab>`/`Option<Permit>` enforced by `.expect()` / `debug_assert!` in `session_restore/execution.rs:41,63`; `language_catalog.rs:134` carries `unreachable!()`; `plain_disposal.rs:296-654` carries 10 `.expect()` calls across mutually exclusive fields; `search_panel/retirement.rs:169-171` checks `Arc::strong_count`; `info_bar/imp.rs:23,82-88` hides 4 `Box<dyn Fn()>` slots behind `type Callback`; `gtk-lush/proof-harness/src/session/mod.rs:557-592` silently downgrades malformed `"stage"`, `"system_bus"`, and `"expect_dirty"`/`"export_bin"` fields; `cargo-gtk-proof` (`process.rs:29,53`, `capture.rs:51`) stores correlated `(exit_code, timed_out)` and `logging_finished: bool` (note `Drop` on `LoggedChild`, `MonitorScreenCast`, and `FrameRecording` already landed in PR #148).

## What Changes
- **Fix verified correctness and production-hygiene bugs**:
  - Fix `display_query` to count Unicode scalar characters (`char_indices`) matching its `max_chars` contract.
  - Fix `editorconfig.rs:79` via `u32::try_from(w).unwrap_or(12).clamp(1, 12)` and merge the 7 `resolved_*` flags via a single `inherit_if_none` helper.
  - Switch `bookmarks.rs` `emit_bookmarks_changed` to `Rc<dyn Fn()>` + `.borrow().clone()` and replace `bookmarks[0]` / `.expect("non-empty")` with `.first()?` / `.last()?`.
  - Gate `FormatApplyOptions` and `FormatApplyFailureSeams` behind `#[cfg(test)]` so fault-injection branches never ship in production.
  - Replace `workspace::generate_id()` with a non-panicking monotonic `UNIX_EPOCH.unwrap_or_default()` + `AtomicU64` generator matching `sidecar_identity`.
  - Eliminate `serde_json::Value::clone()` in `json_format.rs:182` via `obj.remove("data")` and preserve `u64` versions in `JsonFormatError`, `RecoveryProblem`, `FormatClassification::FutureVersion` (`diagnostics.rs:263`), `inventory.rs:664`, and `backup.rs:442` (`classification_version`) instead of fabricating `u32::MAX`.
  - Tighten `Plan::decode` in `gtk-lush/proof-harness` to reject unknown `"stage"`, malformed `"system_bus"`, and invalid `"expect_dirty"`/`"export_bin"` values.
- **Close high-risk algebraic & data-safety gaps (preserving disk/wire formats)**:
  - `ReplaceBackupRecoveryLoad`: replace `(backup, active)` with `pub active_backup: Option<ReplaceUndoBackup>`.
  - `RecoveryDiagnostic` & `RecoveryPreservation`: split `CopiedToQuarantine { path }` (replacement allowed) from `CopiedKeepingOriginal { path }` (used by `copy_into_quarantine()`, replacement disallowed), remove denormalized `pub replacement_allowed: bool`, and expose `pub const fn replacement_allowed(&self) -> bool { self.preservation.allows_replacement() }`.
  - `DraftManifestAuthority` & `DraftEntry`: convert `DraftManifestAuthority` to `enum DraftManifestAuthority { Trusted, Untrusted(DraftManifestCompleteness) }` and model `DraftEntry` backing origin/mtime via `DraftOrigin` / `BackingMtime` with backward-compatible `serde`, retiring `UNPROVEN_BACKING_MTIME_SECS` (updating `docs/thresholds.md` accordingly) and updating `DraftEntryFingerprint` (`cleanup_types.rs`).
  - `LineEnding`: split `SaveLineEnding { Lf, Crlf, Cr }` (total `separator()`) from `DetectedLineEnding { Uniform(SaveLineEnding), Mixed }` in `encoding.rs` and `formatting_overrides.rs`.
  - `SetAsideDraft`: replace `(original_path, untitled)` with `origin: SetAsideOrigin { Untitled, File(PathBuf), UnknownFile }`.
  - `SaveWriteOutcome` & `SessionRestoreAdmission`: introduce `SavedBodyDisposition` + by-value `SavePayloadPermit`, `SessionRestoreAdmissionKind`, and `RestoredDocumentOpen`, removing `.expect()` / `debug_assert!` / `unwrap_or(DocumentProfile::EMPTY)`.
  - `language_catalog.rs`, `plain_disposal.rs`, `search_panel/retirement.rs`, `info_bar/imp.rs`: eliminate `unreachable!()` + steady-state boxing in `when_ready`, unify `DisposalBacking`/`DisposalEnvelope` + `DisposalOwned<Option<T>>::transpose`, switch to `Arc::try_unwrap`, and consolidate the 4 `info_bar` callbacks into one `InlineAlertAction` signal/handler.
  - `cargo-gtk-proof`: replace `(exit_code: Option<i32>, timed_out: bool)` with `ProcessExit` and collapse `LoggedChild.logging_finished` + reader handles into `Option<ChildLogReaders>`.

## Non-goals
- Introducing the `syn` AST policy linter crate or promoting new Clippy lints (Change 2: `ast-rust-policy-linter-and-clippy-hardening`).
- Adding new `lushtext_model::values` wrappers (`LineNumber`, `UnixSecs`, `DraftId`, `TabWidth`) or migrating model threshold modules (Change 3: `complete-domain-value-type-boundaries`).
- Refactoring remaining `imp.rs` widget state bags, list-row GObjects, `SingleFlightCoordinator`, or `gtk-lush-{widgets,viewport,tasks}` internals (Change 4: `eliminate-remaining-state-bags-tagged-unions-and-c-isms`).
- Re-adding `Drop` to `LoggedChild`, `MonitorScreenCast`, or `FrameRecording` (already landed on `main` in PR #148).
- Altering on-disk draft manifest JSON schemas or `AutomationSnapshot` D-Bus wire formats.

## User-visible impact
Zero regression compared with `main`, and two immediate user-facing correctness improvements: search query previews truncate accurately by character count on accented/CJK/emoji queries instead of byte length, and bookmark change callbacks no longer drop nested updates. Corrupted `gtk-lush-session` plan fields fail loudly instead of silently switching bus or stage modes.

## Capabilities

### New Capabilities
*(None)*

### Modified Capabilities
- `search-replace-safety`: Require character-accurate `display_query` truncation and disallow exposing inactive undo backups without an explicit presence check.
- `draft-restore-validation`: Represent draft origin, backing-file mtime states, set-aside origin, and manifest authority algebraically while keeping on-disk manifest JSON compatibility.
- `recovery-metadata-integrity`: Distinguish replaceable vs original-preserving quarantine copies in `RecoveryPreservation`, derive `replacement_allowed()` safely, preserve `u64` unsupported versions without `u32::MAX` truncation, and avoid cloning full `serde_json::Value` payloads on decode.
- `format-upgrade-workflow`: Confine test fault-injection seams (`FormatApplyFailureSeams`) strictly to `#[cfg(test)]` builds.
- `encoding-toolkit`: Separate saveable line-ending policies (`Lf`, `Crlf`, `Cr`) from detected `Mixed` line-ending state across encoding and override types.
- `document-save-safety`: Preserve saved-body disposition and payload permits algebraically across `SaveWriteOutcome` and consolidate inline-alert callbacks onto `InlineAlertAction`.
- `gtk-lush-proof-harness`: Reject unknown or malformed `Plan::decode` stage, bus, and boolean fields fail-closed.
- `cargo-gtk-proof`: Model process exit outcomes with `ProcessExit` and group `LoggedChild` reader handles cleanly.

## Impact
- **Code**: `crates/lushtext-model/src/{workspace/content_search.rs, workspace/mod.rs, persistence/draft.rs, document/encoding.rs, document/formatting_overrides.rs}`, `crates/lushtext-services/src/{workspace/editorconfig.rs, search/search_backup.rs, persistence/recovery_metadata.rs, persistence/json_format.rs, persistence/draft_service.rs, persistence/draft_service/journal_core.rs, persistence/draft_service/cleanup_types.rs, persistence/format_upgrade/{apply.rs, diagnostics.rs, inventory.rs, backup.rs}}`, `crates/lushtext-ui/src/ui/{editor_page/bookmarks.rs, editor_page/save/execution.rs, window/session_restore/, window/documents.rs, language_catalog.rs, plain_disposal.rs, search_panel/retirement.rs, info_bar/}`, `crates/gtk-lush/proof-harness/src/session/mod.rs`, `crates/cargo-gtk-proof/src/{process.rs, capture.rs, live.rs}`.
- **Docs**: `docs/thresholds.md` (retiring `UNPROVEN_BACKING_MTIME_SECS`), `docs/next/idiomatic-rust-hexagonal-programme.md`, `docs/workflow-readability-matrix.md` (if `info_bar`/`bookmarks` measured cells move), `AGENTS.md` / `crates/lushtext-ui/src/ui/editor_page/AGENTS.md` if any contract wording is updated, `scripts/kani-shards.py` (`NOT_ORACLE_MODULES` comment for `draft.rs` if needed).
