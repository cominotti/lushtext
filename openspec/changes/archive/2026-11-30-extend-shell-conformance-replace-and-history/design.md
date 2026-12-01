## Context

Phase 6 (`verify-shell-conformance-against-proven-cores`) established two conformance drivers under `crates/lushtext-services/src/instrumentation/conformance/` (`write_shell.rs` and `draft_service.rs`) backed by the thread-local `backend_tap` seam (`filesystem/backend_tap.rs`) and shared environment models (`filesystem/write_protocol/disk_model.rs` and `persistence/draft_service/journal_model.rs`). Two service workflows were left without lockstep/state-machine conformance coverage:

1. **Replace All shells (`search/content_search/replace/{apply.rs, undo.rs}`, `search/search_backup.rs`)** driven by the Kani-proved `replace/protocol.rs` (`ReplaceFileProtocol`, `ReplaceUndoProtocol`, `shrink_step`), whose environment model (`Target`, `FileDisk`, `Disk`) still lives inline inside `replace/protocol/kani_proofs.rs`.
2. **Local history (`persistence/local_history_service.rs`)**, which has no Kani core but performs multi-step durable persistence, per-document/global retention pruning, cross-device lineage migration (`move_path_tree`), bounded reconciliation, and corrupt-index repair/preservation.

All new conformance code and environment models live exclusively inside `crates/lushtext-services/` behind `cfg(any(kani, test, feature = "test-utils"))` or in `crates/lushtext-services/tests/properties/`.

## Goals / Non-Goals

- **Goals:**
  - Extract a single shared Replace All environment model (`replace/protocol/env_model.rs`) executed by both `core-replace-protocol` Kani harnesses and `conformance/replace_shell.rs`, keeping Kani properties, bounds, and `kani::cover!` unchanged.
  - Verify Replace All apply (two-pass defer, unchanged, cancellation/rollback, `BodyUnconfirmed`, `RenamedUnconfirmed`), undo (`Original`, `Replaced`, `Diverged`, cross-launch rearm), and `shrink_journal_to` in lockstep with `replace/protocol.rs` + `env_model.rs` under `backend_tap` faults and simulated crashes.
  - Verify `local_history_service` capture, deduplication, CRLF/CR normalization, per-document and global retention pruning, `move_path_tree` (including `CrossDevice` copy fallback and retryable cleanup failures), `reconcile_lineages_with_budget`, and corrupt/missing `index.json` repair vs preservation under `backend_tap` faults against an abstract reference state machine.
  - Integrate both property drivers + reach-floor tests into `invowk cmd test prop` within the `< 10 s` per-property timeout (`support::property_config()`).
- **Non-Goals:**
  - Moving GTK UI coordination (`ui/window/replace*`, `ui/search_panel/`, `ui/window/local_history/`) into `lushtext-services`.
  - Changing on-disk Replace All or local-history JSON schemas (`v1`).
  - Creating a new Kani shard or new Kani harnesses for `local_history_service`.

## Decisions

### D1. Shared Replace All environment model (`replace/protocol/env_model.rs`)

- **Placement & gating:** Extract `Target`, `FileDisk`, `Disk`, and the step/invariant functions from `crates/lushtext-services/src/search/content_search/replace/protocol/kani_proofs.rs` into `crates/lushtext-services/src/search/content_search/replace/protocol/env_model.rs`. Declare `#[cfg(any(kani, test, feature = "test-utils"))] pub(crate) mod env_model;` in `replace/protocol.rs`, and widen `mod protocol;` in `replace/mod.rs` to `pub(crate) mod protocol;` (or `#[cfg_attr(any(kani, test, feature = "test-utils"), visibility)]` — making `mod protocol;` `pub(crate)` inside `replace/mod.rs` is clean since `replace` is already crate-internal).
- **Caller-supplied choices:** Just like `write_protocol/disk_model.rs`, `env_model.rs` holds no `kani::any()` or `kani::assume()` calls directly:
  - `apply_outcome_admitted(action, outcome) -> bool` encodes the shell outcome admissibility rules for `ReplaceFileProtocol`.
  - `execute_apply(disk, index, action, outcome, body_survives_unconfirmed)` updates `disk` and checks pre/post assertions (`!disk.previous_journal` before `WriteBody`, `file.body` before `WriteEntry`, `!file.entry` before `RemoveBody`, `disk.assert_invariants()`). Under Kani, `kani_proofs.rs` supplies `kani::any()` + `kani::assume(apply_outcome_admitted(..))` and `kani::any()` for `body_survives_unconfirmed`; under conformance, `replace_shell.rs` supplies the fed `FileOutcome` from `TapTrace` and whether the real `.body` file exists on disk.
  - `execute_undo(file, action, observed_target, succeeded)` and `execute_shrink(entry, body, action, succeeded)` mirror the exact state transitions and assertions of `undo_writes_only_to_a_file_holding_the_replaced_bytes` and `shrink_removes_the_entry_before_the_body`.
  - `Disk<const FILES: usize>` keeps Kani at `FILES = 2` (`MAX_FILE_STEPS = 12`, `unwind(14)`/`(10)`/`(4)`) with zero solver blow-up while letting conformance use `FILES = 2` or `3`.
- **Policy exclusions:** Add `crates/lushtext-services/src/search/content_search/replace/protocol/env_model.rs` to `.cargo/mutants.toml` `exclude_globs` and `NOT_ORACLE_MODULES` in `scripts/kani-shards.py` (with verification-code rationale, matching `disk_model.rs` and `journal_model.rs`). Keep `env_model.rs` well under 1,000 production lines (`check-hexagonal-boundaries.py`).
- **Alternative rejected:** Re-implementing `Target`/`FileDisk`/`Disk` inside `conformance/replace_shell.rs`. Rejected because a hand-written shadow copy violates the single-oracle rule and can drift from `core-replace-protocol`.

### D2. Replace All lockstep conformance (`conformance/replace_shell.rs` + `shell_conformance_replace.rs`)

- **Driver structure (`crates/lushtext-services/src/instrumentation/conformance/replace_shell.rs`):**
  - Owns a caller-provided `root` directory (`targets/` + `journal_data_dir/`) with `2` or `3` bounded text files (including multi-line and size-deferrable targets when exercising two-pass `ReplacePass::First`/`Second` via `set_max_replace_file_bytes_for_test` or `MAIN_REPLACE_FILE_BYTES` awareness), using `services::filesystem` (`fixture`, `fs_read`, `fs_meta`, `fs_mutate`, `fs_write`) so `check-filesystem-boundary.sh` passes (no `std::fs` or `.exists()` in `conformance/` or `tests/properties/`).
  - Supports enabled-indexed script ops (`ReplaceOp`):
    1. `Apply { file_mask, defer_file, cancel_after_calls, fault }`: runs `apply_replacements_with` under `TapPlan::record()`. Because `replace/apply.rs` (`WriteBody`, `WriteTarget`) and `replace/undo.rs` (`WriteRestore`) call `fs_write::atomic_replace_stream` / `atomic_replace_workspace_file_stream`, each such action pushes a nested `ProtocolKind::Write` run onto `TAP.runs` (`backend_tap/active.rs`). Therefore, `SyncDir` / `BeforeEffect` / `AfterEffect` faults during those steps address `ScopeWide`, `ProtocolKind::Write`, or `ParentSync` (while `RemoveEntry` / `RemoveBody` still match `ProtocolKind::ReplaceFile` / `ReplaceUndo` / `Shrink`), and pre-pass-B external modification uses `ActionAt::Named { kind: ProtocolKind::ReplaceFile, name: "WriteTarget", nth: 0 }` with `TapPlan::before_action` (or `register_after_pass_a_hook_for_test`, which is already `#[cfg(any(test, feature = "test-utils"))]`).
    2. `ExternalEdit { file_idx, new_bytes }`: mutates a target file externally between steps via `services::filesystem` so the file enters `Target::Diverged`.
    3. `Undo { fault }`: runs `undo_replacements` over the current `ReplaceUndoBackup` under `TapPlan::record()`.
    4. `Shrink { keep_mask, fault }`: runs `search_backup::shrink_journal_to` (re-exported `#[cfg(any(test, feature = "test-utils"))]` or via `search_backup` crate-internal call) against a subset of active entries.
    5. `ReloadJournal` / `DeleteJournal`: runs `search_backup::load_recovering` and `search_backup::delete` to verify active vs inactive journal state and crash-recovery semantics.
    6. `SimulateCrash`: clears in-memory `ReplaceUndoBackup` (simulating process restart without poisoning `search_backup::journal_lock()`) and reloads via `search_backup::load_recovering`, verifying journal continuity/recoverability and sweepability of any durable-write temp leftovers (`parse_durable_temp_name`).
  - **`backend_tap/active.rs` clippy expectation cleanup:** `crates/lushtext-services/src/filesystem/backend_tap/active.rs` currently gates `ActionAt::Named` and `TapPlan::before_action` with `#[cfg_attr(not(test), expect(dead_code, ...))]`. Remove those `#[cfg_attr(not(test), expect(dead_code, ...))]` attributes on `ActionAt::Named`, `TapPlan::before_action`, and any other `backend_tap` API called from `test-utils`-gated `conformance/replace_shell.rs`, so `cargo clippy --all-targets --all-features` passes with 0 `unfulfilled_lint_expectations`.
  - **Lockstep replay & abstraction:** After every `Apply`, `Undo`, and `Shrink` call, `replace_shell.rs` filters `TapTrace.steps` to `ProtocolKind::{ReplaceFile, ReplaceUndo, Shrink}` (skipping nested `ProtocolKind::Write` steps) and replays them through `ReplaceFileProtocol`, `ReplaceUndoProtocol`, `shrink_step`, and `env_model`:
    - Verifies every fed outcome matches the recorded backend `Call` results.
    - Verifies disk snapshot of every target (`Original`, `Replaced`, `Diverged`), `.json` entry presence, `.body` presence, `manifest.json` `armed` / `incremental` state, and invariants 1–5 (`Replaced => armed && entry && body`, `entry => body`, `Undo` writes only when `Target::Replaced`, `shrink` deletes entry before body and keeps body when entry deletion fails).
    - Note on `fail_next_cleanup_removal_for_test`: `replace/mod.rs` currently gates `fail_next_cleanup_removal_for_test` behind `#[cfg(test)]`; in `replace_shell.rs`, entry/body removal faults during `RemoveEntry` / `RemoveBody` and `Shrink` are injected cleanly via `backend_tap` (`Address::Protocol` / `Address::NextInAction { action: "RemoveEntry" | "RemoveBody", call: Call::RemoveFile }`), avoiding extra test statics or `*_for_test` declarations.
- **Property suite (`crates/lushtext-services/tests/properties/shell_conformance_replace.rs`):**
  - Uses `support::property_config()` (`64` cases default, `<= 12` ops per script; `PROPTEST_DEEP_CASES=512` scales ops/cases in `prop-deep`), using `services::filesystem` helpers (no `std::fs` or `.exists()`).
  - Includes `replace_conformance_strategy_reaches_every_protocol_stage` with deterministic fixed-seed reach floors (`Apply`, `Undo`, `Shrink`, `ExternalEdit`/`Diverged`, `Reload`/`Crash`, fault injections).
- **Alternative rejected:** Injecting `TapCrash` mid-call inside `apply_replacements_with` or `undo_replacements`. Both acquire `search_backup::acquire_journal_guard()`, a process-wide `Mutex` whose callers return/expect on poison; unwinding inside the lock would poison subsequent tests. Instead, `backend_tap` exercises mid-protocol call faults (`BeforeEffect`, `AfterEffect`, `At(k)`), and `SimulateCrash` resets in-memory state cleanly between guard-held operations (the same unwind-safe boundary used by `conformance/draft_service.rs`).

### D3. Local-history conformance (`conformance/local_history.rs` + `shell_conformance_local_history.rs`)

- **Driver structure (`crates/lushtext-services/src/instrumentation/conformance/local_history.rs`):**
  - Maintains a workspace directory with `N = 3` logical document paths (`a.txt`, `b.txt`, `dir/c.txt`, plus rename destinations) and an app `data_dir` under a caller-owned root, using `services::filesystem` (`fixture`, `fs_read`, `fs_meta`, `fs_mutate`, `fs_write`) so `check-filesystem-boundary.sh` passes (no `std::fs` or `.exists()` in `conformance/` or `tests/properties/`).
  - Holds an explicit abstract `HistoryModel` tracking per-canonical-lineage:
    - ordered snapshots `(SnapshotId, content_hash, normalized_text, captured_at_millis, origin)` (and normalized-content equality for `DeduplicateLatest`);
    - current index health (`Valid`, `CorruptPreserved`, `CorruptRepairable`, `MissingIndexWithBodies`);
    - pending/obsolete lineage cleanup state when `move_path_tree` or `reconcile_lineages_with_budget` leaves an obsolete directory;
    - per-document and global retention bounds.
  - **Retention cap test seam (`LocalHistoryRetentionCaps` + `capture_snapshot_for_path_with_caps`):** Production `DEFAULT_RETENTION_POLICY` uses `per_document_cap = 64` and `global_cap = 256`. Exercising both pruning boundaries in 64 generated 16-op scripts requires small caps (`per_document_cap = 3`, `global_cap = 5`). Note that `local_history_service.rs` ALREADY separates `capture_snapshot_for_path_with_retention(..., RetentionPolicy)` internally! Instead of adding a global mutable `set_retention_policy_for_test` function (which would breach the `183/183` externally reachable `*_for_test` declaration ceiling in `docs/workflow-readability-matrix.md` and `scripts/check-workflow-boundaries.py`), expose a small `#[cfg(any(test, feature = "test-utils"))]` struct and entrypoint:
    - `LocalHistoryRetentionCaps { pub per_document: usize, pub global: usize }`
    - `capture_snapshot_for_path_with_caps(data_dir, path, text, origin, capture_policy, caps)` (and, if rename merge-trimming in `migrate_loaded_document` needs custom per-document caps, a parallel non-`*_for_test` `move_path_tree_with_caps` helper or `per_document` parameter defaulting to `PER_DOCUMENT_SNAPSHOT_CAP` in `move_path_tree`).
    - This yields zero global mutable state, zero `*_for_test` ceiling impact, and zero overhead in `capture_snapshot_for_path` or benchmarks.
  - **Operations (`LocalHistoryOp`):**
    1. `Capture { doc_idx, content_idx, policy, origin, fault }`: calls `capture_snapshot_for_path_with_caps` (including inputs with `\r\n` and `\r` to exercise normalization) under `TapPlan` (`None`, `BeforeEffect`, `AfterEffect` on `SyncDir`, `At(k)`).
    2. `Preserve { doc_idx, content_idx, timestamp_delta, fault }`: calls `preserve_snapshot_for_path` with explicit `UnixMillis`.
    3. `ListAndLoad { doc_idx, snapshot_idx }`: calls `list_snapshots_for_path_recovering` and `load_snapshot_for_path`, verifying newest-first order, metadata (`content_hash`, `byte_len`), and body round-trip.
    4. `MoveTree { from_idx, to_idx, cross_device, fail_cleanup, fault }`: moves the real document file/dir on disk via `services::filesystem` and calls `move_path_tree` (or `move_path_tree_with_caps`), optionally injecting `Injected::CrossDevice` on `Call::Rename` (exercising the `move_durable` copy fallback) or `fail_next_obsolete_lineage_cleanup_for_path_for_test`.
    5. `InjectCorruption { doc_idx, kind }`: writes malformed JSON to `index.json`, removes `index.json` while leaving `.txt` bodies intact, writes a non-`.txt` file into the lineage dir (ambiguous repair), or deletes a snapshot body file, all through `services::filesystem`.
    6. `Reconcile { max_lineages, fail_cleanup, fault }`: calls `reconcile_lineages_with_budget` and checks `LocalHistoryReconcileReport` counts (`scanned_lineages`, `orphaned_lineages`, `mismatched_lineages`, `reconciled_lineages`, `cleanup_failures`, `deferred_lineages`) and surviving `.txt` bodies.
    7. `Crash`: resets transient expectations and verifies every lineage on disk parses or stays conservatively preserved without losing valid snapshots.
  - **Post-step invariants checked:**
    - Every surviving `.txt` body in `local-history/` hashes to its recorded `content_hash` and is valid normalized UTF-8 (no `\r`).
    - Per-document snapshot count `<= per_document_cap` and total snapshots across all valid lineages `<= global_cap` after every fault-free `Capture` or `MoveTree`.
    - On corrupt/unsupported `index.json`, existing `.txt` snapshot bodies are never deleted unless deterministically repaired or explicitly dropped by the test injector; when `replacement_allowed` holds and `.txt` filenames are deterministic `history-*` IDs, `list_snapshots_for_path_recovering` rebuilds `index.json` with `Recovered` origin.
    - Any temp files left by faulted durable writes parse via `temp_name::parse` as sweepable leftovers.
- **Property suite (`crates/lushtext-services/tests/properties/shell_conformance_local_history.rs`):**
  - Uses `support::property_config()`, bounded `<= 16` ops per script (`PROPTEST_DEEP_CASES=512` up to `32` ops), plus `local_history_conformance_strategy_reaches_every_stage` verifying reach floors for capture, deduplication, retention prune, rename migration (`CrossDevice` + normal), corrupt repair, and reconcile.
- **Alternatives rejected:**
  - *Global or thread-local `set_retention_policy_for_test` setter:* Rejected because introducing a `pub` / `pub(crate)` `*_for_test` function would breach the `183/183` externally reachable `*_for_test` declaration ceiling in `docs/workflow-readability-matrix.md` and `scripts/check-workflow-boundaries.py`, and would add global mutable state + thread-local reads on every production `capture_snapshot_for_path` call instead of reusing the existing `capture_snapshot_for_path_with_retention(..., RetentionPolicy)` split.
  - *Adding new Kani harnesses for `local_history_service`:* Rejected because `local_history_service` has no extracted pure core protocol (its invariants span `note_storage` JSON recovery, directory-tree canonicalization, and retention sorting); driving the real service against an explicit `HistoryModel` reference state machine under `backend_tap` delivers stronger end-to-end coverage without adding a heavy Kani shard.

### D4. Timing, GTK Axioms, and Policy Boundaries

- **Timing:** `Timing: none (no timed path touched)` — all new modules are gated `#[cfg(any(kani, test, feature = "test-utils"))]` or live under `crates/lushtext-services/tests/properties/`. The `#[cfg(any(test, feature = "test-utils"))]` `LocalHistoryRetentionCaps` + `capture_snapshot_for_path_with_caps` seam in `local_history_service.rs` wraps the already-separated `capture_snapshot_for_path_with_retention`, introducing zero global mutable state and zero overhead in `capture_snapshot_for_path`, default/release builds, or benchmarks, and touches no editor/UI timed path.
- **GTK axioms:** None (all work is in GTK-free `lushtext-services`).
- **Hexagonal & policy compliance:**
  - `conformance/replace_shell.rs` and `conformance/local_history.rs` live under `crates/lushtext-services/src/instrumentation/conformance/` (`conformance/**` is already excluded by `.cargo/mutants.toml`, `check-hexagonal-boundaries.py`, `check-arc-safety.py`, and `check-domain-value-types.py`).
  - All file/directory setup, external edits, corruption injections, and disk assertions in `conformance/` and `tests/properties/` go through `services::filesystem` (`fixture`, `fs_read`, `fs_meta`, `fs_mutate`, `fs_write`) with zero `std::fs` or `.exists()` calls (`scripts/check-filesystem-boundary.sh`).
  - `crates/lushtext-services/src/persistence/local_history_service.rs` is already listed in `LEGACY_OVERSIZED_FILES` (1,530 lines); keep `LocalHistoryRetentionCaps` + `capture_snapshot_for_path_with_caps` minimal (~20 lines) and add zero `*_for_test` declarations so the `183` ceiling in `docs/workflow-readability-matrix.md` stays untouched.

## Risks / Trade-offs

- **Local-history reference model fidelity vs `recovery_metadata` quarantine/preservation rules:** `local_history_service` delegates `index.json` persistence to `note_storage::load_json_file_recovering` / `save_json_file_recovering`. Any discrepancy between `HistoryModel` and `recovery_metadata` (e.g., transient `Unreadable` vs `CorruptJson` quarantine) will surface as a conformance divergence; per `Conformance divergences are classified and recorded`, each must be triaged explicitly as `shell` (failing-first regression test + fix) or `environment` (model refinement).
- **Property-lane runtime budget (`< 10 s` per property):** Both property tests perform real tempdir file I/O and `fsync` (via `sys.rs`) per step unless capped. Keeping script length `<= 12–16` ops, tiny payloads (`<= 64` bytes), and small retention caps (`3` / `5`) keeps each 64-case property well under `10 s`. If a property exceeds `10 s` locally, tighten script bounds first rather than raising timeouts.
- **Unwind safety on `search_backup` / `local_history_service` mutexes:** Both services guard operations with process-wide `Mutex`es (`journal_lock()`, `local_history_lock()`). Simulated crashes run strictly between service calls (never unwinding across a held lock), while `backend_tap` exercises mid-call I/O failures without unwinding.

## Migration Plan

1. Extract `replace/protocol/env_model.rs` in its own clean commit, update `.cargo/mutants.toml` and `scripts/kani-shards.py`, and verify `core-replace-protocol` Kani + policy gates.
2. Implement `conformance/replace_shell.rs` + `shell_conformance_replace.rs`, run mutant calibration on deliberate scratch shell mutants, and triage any real findings failing-first.
3. Implement `conformance/local_history.rs` + `shell_conformance_local_history.rs`, run mutant calibration on deliberate scratch shell mutants, and triage any real findings failing-first.
4. Run Kani re-verification + proof-strength, perform independent review-before-archive, update `docs/next/formal-verification.md`, `docs/property-testing.md`, and `AGENTS.md` (and verify the `183` `*_for_test` ceiling in `docs/workflow-readability-matrix.md`), sync & archive the OpenSpec change, run `invowk cmd verify local --change extend-shell-conformance-replace-and-history`, and push signed commits.
