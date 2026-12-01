## Why

Phase 6 (`verify-shell-conformance-against-proven-cores`, 2026-11-26) proved the value of driving imperative shells in lockstep against shared reference models under `backend_tap` faults and simulated crashes:

- **Measured baseline:**
  - `conformance::write_shell` covers all 8 durable-write primitives across **322 deterministic cases** (`~0.05 s`) plus **64 generated property cases** in `tests/properties/shell_conformance_write.rs` (`0.06 s` vs `10 s` budget).
  - `conformance::draft_service` covers `draft_service` over `INITIAL_LAYOUT_BITS = 8` layouts under `FaultDomain::Full` (`BeforeEffect`, `AfterEffect`, `At(k)`), running **64 × 16-op** scripts (`0.10 s` vs `30 s` budget) and **512 × 32-op** deep scripts (`7.942 s`), with `draft_conformance_strategy_reaches_every_journal_stage` (`0.00 s` vs `2 s` budget; `total_steps = 676`, `invowk cmd test prop` total `12.686 s`).
  - Phase 6 uncovered **8 real shell/UI/reconciliation defects** and **0 core defects**.
  - `core-replace-protocol` Kani shard verifies `replace/protocol.rs` across 3 harnesses (`an_apply_run_keeps_every_target_recoverable` `13.1 s`, `undo_writes_only_to_a_file_holding_the_replaced_bytes` `0.5 s`, `shrink_removes_the_entry_before_the_body` `0.05 s`; CI `2.8 min` / `1.7 GiB`, gate `pull-request`, `REPLACE_MEASURED_IN`).
- **Remaining conformance gaps:**
  1. **Replace All lockstep conformance was explicitly deferred** in `docs/next/formal-verification.md` §4 (*"Replace All lockstep conformance driver (`replace/protocol.rs`): deferred"*). Currently `replace/protocol/kani_proofs.rs` keeps its abstract `Disk`/`FileDisk` model inline instead of sharing it with `instrumentation::conformance`, and no lockstep driver verifies that `replace/apply.rs`, `replace/undo.rs`, and `search_backup::shrink_journal_to` keep the Kani-proved target/entry/body/manifest invariants under `backend_tap` faults, `BodyUnconfirmed`/`RenamedUnconfirmed`, external target divergence, and crashes.
  2. **`local_history_service` has no fault-injected state-machine conformance driver yet.** `crates/lushtext-services/src/persistence/local_history_service.rs` has deterministic unit tests and integration tests, but no generated/scripted state-machine driver exercising capture (`DeduplicateLatest`/`PreserveDuplicate`), per-document/global retention pruning, `move_path_tree` (including `CrossDevice` copy fallback and cleanup retry), `reconcile_lineages_with_budget`, and corrupt/missing `index.json` repair vs preservation under `backend_tap` faults.

## What Changes

- **Extract shared Replace All environment model (`replace/protocol/env_model.rs`).**
  - Move `Target`, `FileDisk`, `Disk`, and the step/invariant helpers out of `crates/lushtext-services/src/search/content_search/replace/protocol/kani_proofs.rs` into `crates/lushtext-services/src/search/content_search/replace/protocol/env_model.rs`, gated `#[cfg(any(kani, test, feature = "test-utils"))]`.
  - Parameterize caller choices (`outcome`, `body_survives_unconfirmed`, `succeeded`) so Kani passes `kani::any()` and the conformance driver passes `backend_tap` trace outcomes and observed disk state, preserving `core-replace-protocol` invariants 1–5, bounds, and `kani::cover!` points unchanged.
  - Exclude `env_model.rs` from `.cargo/mutants.toml` (`exclude_globs`) and add it to `NOT_ORACLE_MODULES` in `scripts/kani-shards.py`.
- **Add Replace All lockstep conformance (`conformance/replace_shell.rs` + `tests/properties/shell_conformance_replace.rs`).**
  - Drive `apply_replacements_with`, `undo_replacements`, `search_backup::shrink_journal_to`, `search_backup::load_recovering`, and `search_backup::delete` under `backend_tap` faults (`BeforeEffect`, `AfterEffect`, `At(k)`), external file mutations (producing `Diverged` or `ChangedDuringReplace`), and simulated crashes between steps.
  - Replay `TapTrace` (`ProtocolKind::ReplaceFile`, `ReplaceUndo`, `Shrink`) through `ReplaceFileProtocol`, `ReplaceUndoProtocol`, `shrink_step`, and `replace/protocol/env_model.rs`, checking invariants 1–5 and disk/journal/return-state alignment after every step.
  - Add enabled-indexed `proptest` coverage and deterministic reach-floor verification in `crates/lushtext-services/tests/properties/shell_conformance_replace.rs` (`<10 s` budget).
- **Add local-history state-machine conformance (`conformance/local_history.rs` + `tests/properties/shell_conformance_local_history.rs`).**
  - Drive `local_history_service` (`capture_snapshot_for_path`, `preserve_snapshot_for_path`, `list_snapshots_for_path_recovering`, `load_snapshot_for_path`, `move_path_tree`, `reconcile_lineages_with_budget`, plus corrupt/missing `index.json` and extra-file injection) against an abstract history reference state machine under `backend_tap` faults (`BeforeEffect`, `AfterEffect`, `At(k)`, `CrossDevice`) and `fail_next_obsolete_lineage_cleanup_for_path_for_test`.
  - Verify snapshot integrity, CRLF/CR normalization, newest-first order, per-document and global retention bounds, lineage migration/merge safety, conservative body preservation on unrepairable corruption, and absence of non-sweepable stray files after every step.
  - Add enabled-indexed `proptest` coverage and deterministic reach-floor verification in `crates/lushtext-services/tests/properties/shell_conformance_local_history.rs` (`<10 s` budget).
- **Calibrate both drivers against deliberate shell mutants and update docs.**
  - Verify failing-first detection on deliberate scratch shell mutants for both drivers, triage any real shell divergence failing-first per `Conformance divergences are classified and recorded`, and update `docs/next/formal-verification.md` and `AGENTS.md`.

## Non-goals

- Driving GTK UI coordination (`crates/lushtext-ui/src/ui/window/replace*`, `ui/search_panel/`, `ui/window/local_history/`) from `lushtext-services` conformance drivers (remains covered by widget, visual, and accessibility smokes).
- Bumping any manifest or index JSON format (`replace-backup-journal`, `local-history` v1 envelopes remain unchanged).
- Adding new Kani harnesses for `local_history_service` (local-history conformance uses a reference model in `conformance/local_history.rs` rather than adding a new Kani oracle).
- Adding `libFuzzer` corpus replay over the new conformance drivers or out-of-process `SIGKILL` crash testing inside locks (covered by `invowk cmd test prop-deep` and `crash-recovery-smoke`).

## User-Visible Impact

- **None** unless conformance testing uncovers a failing-first shell defect in Replace All or `local_history_service`; any such fix strictly enforces the existing `local-history` and `replace` specifications with no UI, configuration, or data-format changes.

## Capabilities

### Modified Capabilities

- `formal-verification-kani`: Generalizes `Verification environment models are shared between Kani and conformance tests` to cover `replace/protocol/env_model.rs` alongside `disk_model.rs` and `journal_model.rs`, and adds `Replace All and local-history shells are conformance-tested`.
