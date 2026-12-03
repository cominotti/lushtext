# Design

## Context

See `proposal.md` for verified code locations (`S5B-1`, `S5B-2`, `S5B-3`, `M-9`). Change 1 already supplies SHA-256 identity and `FileIdentity`, and Change 2 already guarantees `recovery_metadata` preserves live files on transient `Unreadable` errors.

## Goals / Non-Goals

**Goals:**
- Make in-app renames crash-consistent across the disk rename and every app-owned dependent (`Bookmarks`, `DocumentNotes`, `FolderNotes`, `LocalHistory`, closed file-backed `Drafts`, `RecentDocuments`).
- Serialize all migration kinds for a rename in one worker under `migration_operation_lock`.
- Surface `Exhausted` / `NeedsAttention` migration entries in UI (`M-9`).
- Guard all note/bookmark target merges with `TargetWriteGuard` (`S5B-3`).
- Re-arm `start_file_monitor()` in `republish_document_identity()` (`S5B-2`).

**Non-Goals:**
- Detecting external `mv` / `git mv` renames automatically via inodes (covered as manual relink in Change 5).
- Adding "Move to Folder…" UI (Change 5).

## Decisions

### D1. Two-phase write-ahead `migration-ledger` protocol orchestrated in application services (`S5B-1`, `M-9`)
- **Choice:** Extend `MigrationEntry` in `lushtext-model/src/persistence/migration_ledger.rs` with `SharedPath`/`SharedStr` boundary types and `stage: MigrationStage`:
  - `PreRename { expected_identity: Option<FileIdentity> }` (reusing `lushtext_model::values::FileIdentity`, captured via `lstat` / `link_identity` through `services::filesystem` before `fs::rename`, so symlinks and dangling links are identified cleanly without following)
  - `Committed`
  - `NeedsAttention { reason: SharedStr }`
  And extend `MigrationKindOutcome` with `Exhausted { attempts: u32, last_attempt_secs: Option<UnixSecs>, last_error: Option<SharedStr> }` when `attempts >= MAX_MIGRATION_ATTEMPTS`.
- **Service-layer orchestration (`lushtext_services::persistence::migration_ledger::execute_tracked_rename`):** Keep cross-aggregate coordination out of GTK UI modules (`rust-hex-arch`): move the entire 2-phase rename+migration workflow into `execute_tracked_rename(request: TrackedRenameRequest) -> Result<TrackedRenameOutcome, TrackedRenameError>` on one background worker:
  1. Capture `expected_identity = lstat(old_path)` and call `begin_pre_rename(data_dir, old_path, new_path, expected_identity, ALL_KINDS)`. If recording fails, return `Err(TrackedRenameError::JournalUnavailable)` before touching user files (never silently run an unrecorded rename).
  2. Acquire `migration_operation_lock` and execute `rename_target_guarded(old_path, new_path)`.
     - If refused or failed before rename: call `abort_pre_rename(data_dir, generation)` and return `Err(TrackedRenameError::...)`.
  3. Promote the ledger entry to `Committed` (`commit_rename(data_dir, generation)`).
  4. Immediately in the same service call, execute all 6 kinds sequentially (`Bookmarks`, `DocumentNotes`, `FolderNotes`, `LocalHistory`, `ClosedDrafts`, `RecentDocuments`), persisting each kind's completion and returning `TrackedRenameOutcome` (carrying any partial per-kind warnings).
- **Thin UI driving adapters (`ui/sidebar/workspace_section/file_execution.rs`, `ui/window/documents.rs`):** Construct the `TrackedRenameRequest` value object, dispatch `execute_tracked_rename` on one worker, and project `TrackedRenameOutcome` / `TrackedRenameError` onto open tabs, file monitors, and workspace tree stores (never sequencing ledger/sidecar writes from `ui/`).
- **Startup recovery (`reconcile_pending`):**
  - `PreRename`: inspect `lstat(old_path)` and `lstat(new_path)`:
    - `old` matches `expected_identity` and `new` missing -> rename never ran -> abort/remove entry.
    - `new` matches `expected_identity` and `old` missing -> rename completed -> promote to `Committed` and execute pending kinds.
    - Anything else (both exist, neither matches, symlink ambiguity) -> mark `NeedsAttention` (never guess!).
  - `Committed`: retry incomplete kinds while `attempts < MAX_MIGRATION_ATTEMPTS`; on hitting the limit, transition to `Exhausted`.
  - **UI surfacing (`M-9`):** Expose `Exhausted` / `NeedsAttention` entries in `Preferences > Data` (and a concise grouped status-bar warning) with explicit **Retry** (resets attempt counter / re-evaluates) and **Dismiss** (clears user-acknowledged entry).
- **Rejected alternatives:**
  - *Writing `Committed` before `fs::rename`:* crashes before `fs::rename` would migrate sidecars to a nonexistent `new_path`.
  - *Keeping separate `notes` and `local_history` workers:* lets `B -> C` interleave between `notes` and `local_history` of `A -> B`.

### D2. `TargetWriteGuard` around note/bookmark merges (`S5B-3`)
- **Choice:** Wrap the read -> merge -> durable-write sequence in `bookmark_service::merge_bookmark_target`, `document_note_service::merge_document_note_target`, and `folder_note_service::merge_folder_note_target` with `TargetWriteGuard::acquire(target_sidecar_path)` (creating the parent dir durably first so the target guard directory exists, matching `save_for_path`).

### D3. Re-arming the file monitor on identity change (`S5B-2`)
- **Choice:** In `ui/editor_page/document_identity.rs::republish_document_identity()`, stop the active monitor first (`stop_file_monitor()`), ensure `update_saved_file_facts` / `self_save` baseline matches the new path (so Save As does not treat its own write as external), and call `self.start_file_monitor()` when the backing path is `FileBacked`.

### D4. Formal Verification, Policy Gates & Timing
- **Kani:** New shard `core-migration-protocol` over `Arc`-free `migration_ledger::protocol` (`PreRename` -> `Committed` -> `NeedsAttention` / `Exhausted` + sequential `A -> B -> C` under `Crash` and `Fault`): proves crash-before-rename leaves sidecars at `old`, crash-after-rename finishes at `new`, ambiguity reaches `NeedsAttention` without moving, `A -> B -> C` never strands at `B`, and exhaustion reaches `Exhausted`.
- **Hexagonal & AST policy gates:** Verified by `invowk cmd check policy` (`check-hexagonal-boundaries.py`, `check-workflow-boundaries.py`, `check-error-contracts.py`, `check-filesystem-boundary.sh`, `rust-ast-policy`). Typed `thiserror::Error` (`TrackedRenameError`) and `SharedPath`/`SharedStr` cross service/UI boundaries.
- **Conformance:** `conformance/migration_ledger.rs` driving the real `execute_tracked_rename` + `reconcile_pending` application service against tempdir + `backend_tap` crash/fault injections.
- **GTK axioms:** Relies on existing `Gio::FileMonitor` behavior in `ui/editor_page/monitor.rs`; no new layout/toolkit axiom added.
- **Budget exceptions:** None.
- **Timing:** `Timing: none (no timed path touched)` — user-paced file rename, Save As, and background startup reconciliation.

## Risks / Trade-offs

- **[Rename fails if `migration-ledger.json` is unwritable]** Refusing an in-app rename when the pre-rename ledger write fails protects against silent data separation. -> *Mitigation:* Surface a clear error dialog/toast ("Could not record rename safety journal") and leave the file untouched on disk.
- **[Closed file-backed drafts in `PreRename`]** Re-keying a closed file-backed draft updates its `draft_id` (`stable_path_hash(new_path)`), `.draft` filename, and `original_path` under `draft_service::drafts_lock()`. -> *Mitigation:* Run closed-draft migration inside the same `migration_operation_lock` step using `draft_service::move_path_tree` before releasing the lock.
