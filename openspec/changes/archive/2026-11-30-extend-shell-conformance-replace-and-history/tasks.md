**Verification scope:**
- `Kani: core-replace-protocol (env_model extraction, same properties/bounds)`
- `Timing: none (no timed path touched)`

## 0. Baseline

- [x] 0.1 Record in the handoff directory:
  - the baseline from `scripts/kani-shards.py list` for `core-replace-protocol`, including its recorded CI figures (`2.8 min` / `1.7 GiB`, `REPLACE_MEASURED_IN`) and `ORACLES` seconds (`13.1 s`, `0.5 s`, `0.05 s`);
  - the `invowk cmd test prop` wall time through `scripts/heavy.sh --envelope 16G`, with `/proc/loadavg` before and after.

## 1. Share the Replace All environment model (its own commit)

- [x] 1.1 Extract `Target`, `FileDisk`, `Disk`, and the apply/undo/shrink environment transitions and invariant assertions from `crates/lushtext-services/src/search/content_search/replace/protocol/kani_proofs.rs` into `crates/lushtext-services/src/search/content_search/replace/protocol/env_model.rs`, gated `#[cfg(any(kani, test, feature = "test-utils"))]`. Pass every nondeterministic choice (`FileOutcome`, `body_survives_unconfirmed`, `succeeded`, `observed_target`) as a caller argument so Kani harnesses pass `kani::any()` (with the same `kani::assume` outcome-admissibility guard) and conformance passes trace/disk outcomes. Keep all 5 invariants, unwind bounds (`14`, `10`, `4`), and `kani::cover!` points intact.
- [x] 1.2 Declare `#[cfg(any(kani, test, feature = "test-utils"))] pub(crate) mod env_model;` in `crates/lushtext-services/src/search/content_search/replace/protocol.rs` and widen `mod protocol;` in `crates/lushtext-services/src/search/content_search/replace/mod.rs` to `pub(crate) mod protocol;`.
- [x] 1.3 Add `crates/lushtext-services/src/search/content_search/replace/protocol/env_model.rs` to `.cargo/mutants.toml` `exclude_globs` and to `NOT_ORACLE_MODULES` in `scripts/kani-shards.py`. Verify:
  - `invowk cmd check policy` (including `kani-shards`, `workflow-boundaries`, `hexagonal-boundaries`, `filesystem-boundary`);
  - `cargo check -p lushtext --bins --locked` with default features (confirming `env_model.rs` is not compiled into shipping binaries);
  - `invowk cmd mutants list` shows no production file's mutant count changing.
- [x] 1.4 Commit Phase 1 cleanly with `git commit -S`.

## 2. Replace All lockstep conformance (`replace_shell.rs`)

- [x] 2.1 Failing first (calibration skeleton): add a minimal Replace All conformance check skeleton in `crates/lushtext-services/src/instrumentation/conformance/replace_shell.rs` (wired in `conformance/mod.rs`) and verify it fails before the replay/invariant logic is implemented (or against a deliberate scratch shell mutant).
- [x] 2.2 Remove `#[cfg_attr(not(test), expect(dead_code, ...))]` on `ActionAt::Named`, `TapPlan::before_action`, and any other used `backend_tap` API in `crates/lushtext-services/src/filesystem/backend_tap/active.rs` called from `test-utils`-gated `conformance/replace_shell.rs`, and confirm `cargo clippy --all-targets --all-features` passes with 0 `unfulfilled_lint_expectations`.
- [x] 2.3 Implement `crates/lushtext-services/src/instrumentation/conformance/replace_shell.rs` (`#[cfg(any(test, feature = "test-utils"))]`) using `services::filesystem` helpers only (no `std::fs` or `.exists()`, compliant with `check-filesystem-boundary.sh`), supporting:
  - lockstep `apply_replacements_with` (including two-pass `Defer`, `Unchanged`, `Cancelled` + rollback, `BodyUnconfirmed`, `RenamedUnconfirmed`), `undo_replacements` (`Original`, `Replaced`, `Diverged`, cross-launch rearm), `search_backup::shrink_journal_to`, `search_backup::load_recovering`, and `search_backup::delete` under `backend_tap`:
    - accounting for `replace/apply.rs` (`WriteBody`, `WriteTarget`) and `replace/undo.rs` (`WriteRestore`) calling `fs_write::atomic_replace_stream` / `atomic_replace_workspace_file_stream`, which pushes a nested `ProtocolKind::Write` onto `TAP.runs` (`backend_tap/active.rs`): `SyncDir` / `BeforeEffect` / `AfterEffect` faults during those steps address `ScopeWide`, `ProtocolKind::Write`, or `ParentSync`, while `RemoveEntry` / `RemoveBody` still match `ProtocolKind::ReplaceFile` / `ReplaceUndo` / `Shrink`;
  - external target file mutations via `services::filesystem` (`Diverged` before undo, `ChangedDuringReplace` before pass B);
  - simulated crashes between service calls (dropping in-memory `ReplaceUndoBackup` and verifying `load_recovering` + sweepable temp leftovers);
  - `TapTrace` replay filtering `TapTrace.steps` to `ProtocolKind::{ReplaceFile, ReplaceUndo, Shrink}` (skipping nested `ProtocolKind::Write` steps) through `ReplaceFileProtocol`, `ReplaceUndoProtocol`, `shrink_step`, and `replace/protocol/env_model.rs`, asserting invariants 1–5 and disk/entry/body/manifest alignment after every step.
- [x] 2.4 Add deterministic unit tests in `replace_shell.rs` (including single-fault/rollback/shrink/diverged-undo edge cases) running in `invowk cmd test`.
- [x] 2.5 Add `crates/lushtext-services/tests/properties/shell_conformance_replace.rs` (using `services::filesystem` only, no `std::fs` or `.exists()`) and register it in `crates/lushtext-services/tests/properties.rs`:
  - enabled-indexed script generator with `support::property_config()`;
  - `replace_conformance_strategy_reaches_every_protocol_stage` with deterministic fixed-seed reach floors (`Apply`, `Undo`, `Shrink`, `Diverged`, `Crash`, fault injections).
- [x] 2.6 Mutant calibration (never committed): verify on scratch shell mutants (e.g., skipping `WriteBody` before `WriteTarget`, or deleting body before entry in `shrink`) that `shell_conformance_replace` catches each mutant with a minimal shrunk failure, then revert the scratch mutant. Triage any real divergence failing-first per `Conformance divergences are classified and recorded`.
- [x] 2.7 Commit Phase 2 cleanly with `git commit -S`.

## 3. Local-history state-machine conformance (`local_history.rs`)

- [x] 3.1 Failing first: add a minimal local-history conformance check skeleton in `crates/lushtext-services/src/instrumentation/conformance/local_history.rs` (wired in `conformance/mod.rs`) and confirm it catches a deliberate scratch mutant or fails before the driver logic is wired.
- [x] 3.2 Expose `#[cfg(any(test, feature = "test-utils"))]` `LocalHistoryRetentionCaps { pub per_document: usize, pub global: usize }` + `capture_snapshot_for_path_with_caps(...)` (and `move_path_tree_with_caps(...)` if needed for rename merge-trimming) in `crates/lushtext-services/src/persistence/local_history_service.rs`, wrapping the existing `capture_snapshot_for_path_with_retention(..., RetentionPolicy)` split. Keep zero global mutable state, zero `*_for_test` declarations (preserving the `183/183` ratchet in `docs/workflow-readability-matrix.md` and `scripts/check-workflow-boundaries.py`), zero overhead in `capture_snapshot_for_path` or benchmarks, and stay within `LEGACY_OVERSIZED_FILES` in `scripts/check-hexagonal-boundaries.py`.
- [x] 3.3 Implement `crates/lushtext-services/src/instrumentation/conformance/local_history.rs` (`#[cfg(any(test, feature = "test-utils"))]`) using `services::filesystem` helpers only (no `std::fs` or `.exists()`, compliant with `check-filesystem-boundary.sh`), with an abstract `HistoryModel` driving:
  - `capture_snapshot_for_path_with_caps` (`DeduplicateLatest` and `PreserveDuplicate`, CR/CRLF normalization) and `preserve_snapshot_for_path`;
  - per-document and global retention pruning (`3` / `5` caps);
  - `list_snapshots_for_path_recovering` and `load_snapshot_for_path`;
  - `move_path_tree` (or `move_path_tree_with_caps`) for file and directory renames, merging into an existing target lineage, `Injected::CrossDevice` copy fallback on `Call::Rename`, and `fail_next_obsolete_lineage_cleanup_for_path_for_test`;
  - `reconcile_lineages_with_budget` (mismatched lineages, empty vs non-empty orphaned directories, bounded `max_lineages`);
  - corrupt/missing `index.json` and extra non-`.txt`/missing-body injections under `backend_tap` (`BeforeEffect`, `AfterEffect`, `At(k)`) and simulated crashes between calls;
  - post-step invariants: normalized UTF-8 body integrity, `content_hash` match, newest-first order, retention cap bounds, conservative body preservation on unrepairable corruption, and sweepable temp leftovers only.
- [x] 3.4 Add deterministic unit tests in `local_history.rs` covering cross-device fallback, cleanup-retry, and corrupt-index repair vs preservation, running in `invowk cmd test`.
- [x] 3.5 Add `crates/lushtext-services/tests/properties/shell_conformance_local_history.rs` (using `services::filesystem` only, no `std::fs` or `.exists()`) and register it in `crates/lushtext-services/tests/properties.rs`:
  - enabled-indexed script generator with `support::property_config()`;
  - `local_history_conformance_strategy_reaches_every_stage` with deterministic fixed-seed reach floors (capture, dedup, prune, `move_path_tree`, `CrossDevice`, corrupt repair, reconcile).
- [x] 3.6 Mutant calibration (never committed): verify on scratch shell mutants (e.g., deleting snapshot bodies on corrupt `index.json`, or skipping `move_path_tree` lineage migration) that `shell_conformance_local_history` catches each mutant with a minimal shrunk failure, then revert the scratch mutant. Triage any real divergence failing-first per `Conformance divergences are classified and recorded`.
- [x] 3.7 Commit Phase 3 cleanly with `git commit -S`.

## 4. Kani re-verification, proof strength, and pre-review checks

- [x] 4.1 Run `core-replace-protocol` Kani locally on the final code (`scripts/heavy.sh --envelope 16G -- invowk cmd kani KANI_SHARD=core-replace-protocol`). Confirm:
  - all 3 harnesses pass at the exact same bounds (`unwind(14)`, `unwind(10)`, `unwind(4)`);
  - every `kani::cover!` reports `SATISFIED`;
  - whether CI figures in `scripts/kani-shards.py` (`REPLACE_PROTOCOL_CI_MINUTES = 2.8`, `REPLACE_PROTOCOL_CI_PEAK_GIB = 1.7`) remain valid or require `PENDING DISPATCH` / PR CI re-measurement (note `core-replace-protocol` is `gate="pull-request"`, so PR CI re-measures it automatically alongside one dispatch if inputs changed).
- [x] 4.2 Run `PROOF_STRENGTH_MODULE=crates/lushtext-services/src/search/content_search/replace/protocol.rs PROOF_STRENGTH_ARM=tests scripts/heavy.sh --envelope 16G -- invowk cmd kani proof-strength` (and full `proof-strength` if `env_model` extraction warrants verifying Kani kill-count parity) and confirm kill strength is at least the baseline.
- [x] 4.3 Run static and property checks through `scripts/heavy.sh`:
  - `scripts/heavy.sh -- invowk cmd check` (including `cargo clippy --all-targets --all-features` with 0 `unfulfilled_lint_expectations`);
  - `scripts/heavy.sh -- invowk cmd check policy` (including `filesystem-boundary` and `workflow-boundaries` confirming the `183/183` `*_for_test` ceiling is preserved);
  - `scripts/heavy.sh --envelope 16G -- invowk cmd test`;
  - `scripts/heavy.sh -- invowk cmd test prop` — verify each conformance property (`shell_conformance_replace`, `shell_conformance_local_history`, plus existing ones) passes in **`< 10 s`**;
  - `scripts/heavy.sh -- env PROPTEST_DEEP_CASES=512 invowk cmd test prop-deep`;
  - `cargo check -p lushtext --bins --locked` (default features, zero warnings).

## 5. Review-Before-Archive, documentation, archive, final gate, and signed push

- [x] 5.1 **Review-Before-Archive:** Run an independent parallel review (covering `data-safety`, hexagonal/policy/filesystem-boundary rules, and `Timing: none` zero-overhead verification on `local_history_service.rs` and `backend_tap/active.rs`), apply all confirmed fixes, and re-run affected checks.
- [x] 5.2 **Documentation & matrix verification:**
  - Update `docs/next/formal-verification.md` with the Phase 6 extension (shared `replace/protocol/env_model.rs`, Replace All lockstep conformance, local-history state-machine conformance, reach/timing figures, mutant calibrations, any divergences found and their classification) and close the *"Replace All lockstep conformance driver (`replace/protocol.rs`)"* item in §4 Deferral inventory.
  - Update `AGENTS.md` (Shell conformance bullet and Replace All / local-history notes) to name `replace/protocol/env_model.rs`, `conformance/replace_shell.rs`, `conformance/local_history.rs`, and the two new `tests/properties/shell_conformance_*.rs` files.
  - Update `docs/property-testing.md` with the two new conformance properties, their reach tests, and their measured `< 10 s` wall times.
  - Confirm `docs/workflow-readability-matrix.md` remains consistent (the `183` externally reachable `*_for_test` declaration ceiling is preserved with zero new `*_for_test` declarations).
  - Run `openspec validate extend-shell-conformance-replace-and-history --strict` and commit final code/docs with `git commit -S`.
- [x] 5.3 **Sync & Archive-Before-Final-Gate:** Check all implementation/doc boxes above, sync delta specs (`openspec/specs/formal-verification-kani/spec.md`) and archive `extend-shell-conformance-replace-and-history` (`openspec-archive-change`) as a signed docs-only commit (`git commit -S`) on the PR branch before the final gate pass.
- [x] 5.4 **One Final Gate Pass on exact `HEAD^{tree}`:** Run `scripts/heavy.sh --envelope 16G -- invowk cmd verify local --change extend-shell-conformance-replace-and-history` on the clean post-archive tree and verify all required `gate-trees.sh` records pass.
- [x] 5.5 **Signed push:** Verify clean git status and signed commit history, then push explicitly (`git push -u origin <branch>`).
