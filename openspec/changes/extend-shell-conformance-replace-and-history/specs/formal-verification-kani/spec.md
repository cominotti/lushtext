## MODIFIED Requirements

### Requirement: Verification environment models are shared between Kani and conformance tests
The journal model (`journal_model.rs`), write disk model (`disk_model.rs`), and Replace All model (`replace/protocol/env_model.rs`) SHALL each live in one module compiled only for `kani`, `test`, and `test-utils`, never shipping builds. Each SHALL take choices from its caller (`kani::any()` in Kani; script or trace in conformance), keep every harness's properties and bounds, and be excluded from mutation.

#### Scenario: One model, two drivers
- **WHEN** the Kani lane and the conformance tests run after the move
- **THEN** both execute the same environment-model source, differing only in where its choices come from
- **AND** every journal, write-protocol, and `core-replace-protocol` harness whose property is unchanged reports the same verdict at the same bound as before the move, every `kani::cover!` reports satisfied, and proof strength kills at least the previously recorded number of `write_protocol`, `journal_core`, and `replace/protocol.rs` mutants

#### Scenario: A shipping build compiles no model
- **WHEN** the release binary is built with default features
- **THEN** none of the environment model modules is compiled into it

## ADDED Requirements

### Requirement: Replace All and local-history shells are conformance-tested
The Replace All shells (`apply.rs`, `undo.rs`, `search_backup.rs`) SHALL have a lockstep conformance driver against `replace/protocol.rs` and `replace/protocol/env_model.rs`, and `local_history_service.rs` SHALL have a state-machine conformance driver against an abstract history model. Both SHALL drive scripted and property-generated operations under `backend_tap` faults and crashes, comparing observable state after every step.

#### Scenario: Replace All lockstep conformance under faults and external divergence
- **WHEN** generated or scripted Replace All operations execute `apply_replacements_with`, `undo_replacements`, `shrink_journal_to`, `load_recovering`, and `delete` with `backend_tap` faults (`BeforeEffect`, `AfterEffect`, `At(k)`), external target edits, and simulated crashes
- **THEN** the `TapTrace` replays through `ReplaceFileProtocol`, `ReplaceUndoProtocol`, `shrink_step`, and `replace/protocol/env_model.rs` without violating invariants 1–5
- **AND** target bytes, entry files, body files, manifest armed state, and returned outcomes match the shared model after every step

#### Scenario: Local-history conformance across capture, prune, rename, and corrupt-index repair
- **WHEN** generated or scripted local-history operations execute capture (`DeduplicateLatest` and `PreserveDuplicate`), preservation, retention pruning, `move_path_tree` (including `CrossDevice` fallback), `reconcile_lineages_with_budget`, and corrupt or missing `index.json` recovery under `backend_tap` faults and cleanup failures
- **THEN** real lineage directories, `index.json` metadata, and `.txt` bodies match the abstract history reference model after every step
- **AND** snapshot bodies are preserved conservatively on unrepairable corruption, retention caps are never exceeded, and only sweepable temp leftovers remain on faulted writes

#### Scenario: Conformance drivers calibrate against deliberate shell mutants
- **WHEN** deliberate scratch shell mutants are introduced in Replace All or `local_history_service` (such as skipping body backup, removing a body before its entry on shrink, dropping bodies on corrupt index, or skipping lineage migration)
- **THEN** each conformance driver fails on a minimal shrunk script and passes all reach-floor checks in `invowk cmd test prop` within the 10-second per-property budget
