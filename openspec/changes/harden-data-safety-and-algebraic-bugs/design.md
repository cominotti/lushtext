# Design: Harden Data Safety and Algebraic Bugs

## Context
The audited codebase passes existing Clippy and Python policy checks (`check-idiomatic-state.py`, `check-domain-value-types.py`, `check-error-contracts.py`, `check-arc-safety.py`). Direct inspection on `main` (`fb2717f0`) uncovered localized correctness bugs, un-gated test fault-injection branches, re-entrancy drops, and paired `Option`/`bool` structs where illegal states or wrong units remain representable at compile time. This change resolves those defects first, before introducing the AST policy linter (Change 2) or wider value-type/state-machine waves (Changes 3–4).

## Goals / Non-Goals
**Goals:**
- Fix every confirmed correctness, cast, clock/ID-collision, re-entrancy, and production-test-leak defect found on `fb2717f0`.
- Eliminate correlated `Option`/`bool` and sentinel gaps in `ReplaceBackupRecoveryLoad`, `RecoveryDiagnostic`, `DraftManifestAuthority`, `DraftEntry`, `LineEnding`, `SetAsideDraft`, `SaveWriteOutcome`, `SessionRestoreAdmission`, `DisposalOwned`, `info_bar`, and `cargo-gtk-proof` `ProcessExit`.
- Preserve 100% on-disk JSON compatibility for `DraftEntry` manifests and existing D-Bus automation/proof behavior.

**Non-Goals:**
- Introducing new `lushtext_model::values` types (`LineNumber`, `UnixSecs`, `DraftId`, `TabWidth`) — deferred to Change 3.
- Adding `Drop` to `LoggedChild`, `MonitorScreenCast`, or `FrameRecording` (already landed in PR #148).
- Modifying `check-idiomatic-state.py` or introducing `crates/lushtext-lint` (Change 2).

## Decisions

### D1. Custom backward-compatible `serde` on `DraftEntry` + `DraftEntryFingerprint` update
- **Decision**: Model `DraftEntry` backing metadata in Rust via `DraftOrigin::Untitled` vs `DraftOrigin::FileBacked { original_path: PathBuf, backing_mtime: BackingMtime }` (`Known(u64)`, `UnknownAtSave`, `UnprovenLeftover`), implementing `Serialize`/`Deserialize` over the exact legacy JSON fields (`draft_id`, `original_path`, `original_mtime_secs`, `saved_at_secs`, mapping `u64::MAX` <-> `UnprovenLeftover`), and update `DraftEntryFingerprint` (`cleanup_types.rs`) to read `DraftOrigin`.
- **Rationale**: Eliminates the public `UNPROVEN_BACKING_MTIME_SECS` magic sentinel and impossible `(original_path: None, original_mtime_secs: Some(_))` state without breaking persisted draft manifests or requiring a `format_upgrade` schema migration. Update `docs/thresholds.md` for the retired constant.
- **Alternatives rejected**: Bumping the draft manifest version and adding a v1->v2 converter (unnecessary user-facing compatibility dialog); leaving `UNPROVEN_BACKING_MTIME_SECS` exposed publicly.

### D2. Split `SaveLineEnding` from `DetectedLineEnding`
- **Decision**: Introduce `SaveLineEnding { Lf, Crlf, Cr }` with a total `pub const fn separator(self) -> &'static str` and `DetectedLineEnding { Uniform(SaveLineEnding), Mixed }`. `DocumentEncodingState::save_line_ending` and `FormattingOverrides::line_ending` hold `SaveLineEnding` / `Option<SaveLineEnding>`, while `detected_line_ending` holds `DetectedLineEnding`.
- **Rationale**: Makes "save with mixed line endings" unrepresentable at compile time and removes `Option<&'static str>` / LF fallback noise on every save path.
- **Alternatives rejected**: Keeping one 4-variant `LineEnding` enum and asserting `!= Mixed` at runtime.

### D3. Split `CopiedKeepingOriginal` from `CopiedToQuarantine` in `RecoveryPreservation`
- **Decision**: Add `RecoveryPreservation::CopiedKeepingOriginal { path: PathBuf }` (with `allows_replacement() == false`, `quarantine_path() == Some(path)`) for `copy_into_quarantine()` (`recovery_metadata.rs:1111`), distinct from `CopiedToQuarantine { path }` (move-fallback where replacement is allowed), and remove `RecoveryDiagnostic.replacement_allowed: bool` in favor of `pub const fn replacement_allowed(&self) -> bool { self.preservation.allows_replacement() }`.
- **Rationale**: Preserves `copy_into_quarantine()`'s critical contract (Replace All cleanup passes must NOT overwrite original entries kept in place) while eliminating the denormalized boolean field.
- **Alternatives rejected**: Blindly delegating `replacement_allowed()` to the existing `CopiedToQuarantine` branch (would allow `copy_into_quarantine()` callers to overwrite originals).

### D4. Consolidate `info_bar` callbacks and eliminate `unreachable!()` / `.expect()` seams
- **Decision**:
  1. Replace the 4 `RefCell<Option<Box<dyn Fn()>>>` slots hidden behind `type Callback` in `info_bar/imp.rs` with one `InlineAlertAction` callback/signal.
  2. Replace `SaveWriteOutcome`'s 4 flattened disposition fields and `Option<SavePayloadPermit>` with `SavedBodyDisposition` + by-value `SavePayloadPermit`.
  3. Split `SessionRestoreAdmission` into `SessionRestoreAdmissionKind::Untitled | FileBacked { path, tab, permit }` and return `RestoredDocumentOpen`, eliminating `.expect()` and `debug_assert!`.
  4. Replace `DisposalOwned`'s mutually exclusive `permit`/`retained_lane` options with `DisposalBacking` + `DisposalOwned<Option<T>>::transpose`, and match `CATALOG` directly in `language_catalog::when_ready`.
- **Rationale**: Removes panicking runtime `.expect()`/`unreachable!()` invariants and re-entrancy hazards (`bookmarks.rs` `Rc<dyn Fn()>`) using standard Rust sum types and ownership.
- **Alternatives rejected**: Retaining runtime `debug_assert!` / `.expect()` invariants across split `Option` fields.

### D5. Non-panicking `generate_id()`, `#[cfg(test)]` test-seam gating, and `json_format` / proof-harness hardening
- **Decision**:
  1. Reuse `sidecar_identity`'s `UNIX_EPOCH.unwrap_or_default()` + `AtomicU64` pattern in `workspace::generate_id()`.
  2. Gate `FormatApplyOptions` / `FormatApplyFailureSeams` and their `"test seam"` branches behind `#[cfg(test)]`.
  3. Extract `"data"` by mutable ownership (`obj.remove("data")`) in `json_format.rs:182` and widen version fields in `JsonFormatError`, `RecoveryProblem`, `FormatClassification::FutureVersion` (`diagnostics.rs`), and `classification_version` (`backup.rs`) to `u64` (preserving persisted `FormatBackupItem` compatibility).
  4. Make `Plan::decode` (`gtk-lush/proof-harness`) fail closed on invalid fields, and replace `(exit_code, timed_out)` + `logging_finished` in `cargo-gtk-proof` with `ProcessExit` and `Option<ChildLogReaders>`.
- **Rationale**: Eliminates clock-skew panics, production fault-injection bloat, 16 MiB AST clones, `u32::MAX` version fabrication, and silent IPC downgrades.
- **Alternatives rejected**: Leaving `Plan::decode` permissive or shipping `FormatApplyFailureSeams` in release binaries.

## Budget Exceptions
None. Every change reduces or preserves allocations (`json_format` removes a deep clone; `language_catalog::when_ready` removes steady-state `Box::new`).

## GTK Axiom Ledger
Relies on existing GTK4/Libadwaita disposal, `SignalBag` disconnection, and `EditLock` invariants. Because `crates/gtk-lush/proof-harness/src/session/mod.rs` is modified, the `gtk-lush-proof-harness` + `gtk-axioms` validation lanes (`invowk cmd gtk-lush doctests`, `invowk cmd gtk-lush examples`, `invowk cmd gtk-lush adoption-lab`, `invowk cmd gtk-lush msrv`, `invowk cmd gtk-axioms --include-slow 0`) run alongside `crates/gtk-lush/GOVERNANCE.md` checks. No new toolkit assumptions are introduced.

## Timing
Verdict class: non-inferiority (touches save completion, session restore, and draft manifest paths on timed workflows).
- **Pre-registered protocol** (per `.agents/rules/verification-runs.md`): run `scripts/measure.sh` comparing `main` vs branch on `save/during-validation`, `session/restore-3`, `replace-all/run-512mib`, and Criterion benchmark `transient_file_load`.
- **Primary metrics**: worst-case and p95 main-loop dispatch µs against `B_INTERACT_US` / `B_SETTLE_US`, plus `transient_file_load` mean throughput.
- **Pass bar**: 0 regressions over `B_INTERACT_US` / `B_SETTLE_US` where `main` passes; Criterion groups within 500 µs / 3% noise band.
