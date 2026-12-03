# Proposal

## Why

Four confirmed data-safety gaps remain open around file/folder renames, sidecar locking, and post-rename file monitoring (`docs/next/persistent-format-hardening.md:179-185, 245-275`):
1. **S5B-1 (`ui/sidebar/workspace_section/file_execution.rs:361` vs `ui/window/documents.rs:149-152`):** The filesystem rename executes *before* `migration-ledger.json` records pending work, and `handle_sidebar_file_renamed` spawns two separate background workers (`migrate_note_sidecars_after_rename` and `migrate_local_history_after_rename`) without covering closed file-backed drafts or `recent-documents.json`. A crash between `fs::rename` and the ledger write strands sidecars permanently; sequential renames `A -> B -> C` across split workers can also observe half-migrated state.
2. **M-9 (`migration_ledger.rs:74, 339`):** If `record_pending` fails, the rename still runs unrecorded; after `MAX_MIGRATION_ATTEMPTS = 4`, failed kinds are skipped forever with only a `tracing::warn!` and no user-actionable Retry/Dismiss control.
3. **S5B-3 (`bookmark_service.rs:326, 445`):** `save_for_path` holds `TargetWriteGuard`, but `merge_bookmark_target` (and equivalent note merges) reads, merges, and writes without holding `TargetWriteGuard` across the whole cycle.
4. **S5B-2 (`ui/editor_page/document_identity.rs:418`):** `republish_document_identity()` after sidebar rename or Save As never stops the stale monitor or calls `start_file_monitor()` on the new path, so external edits to the new path go undetected and the next `Ctrl+S` silently overwrites them.

## What Changes

- **Close S5B-1 (2-phase write-ahead rename ledger + unified worker):** Record a `PreRename { expected_identity: FileIdentity }` entry in `migration-ledger.json` *before* executing `rename_target_guarded`, abort/clean it if `rename_target_guarded` fails or refuses, promote it to `Committed` immediately after the disk rename succeeds, and execute all migration kinds (`Bookmarks`, `DocumentNotes`, `FolderNotes`, `LocalHistory`, closed `Drafts`, and `RecentDocuments`) sequentially inside **one** worker under `migration_operation_lock`. On startup crash recovery, `PreRename` uses `lstat` (`link_inode`) to safely abort unstarted renames, promote completed renames, or mark ambiguous disk states as `NeedsAttention` (never blindly moving sidecars).
- **Close M-9 (actionable `Exhausted` / `NeedsAttention` recovery):** Replace silent warning-only abandonment after `MAX_MIGRATION_ATTEMPTS` (4) with explicit `Exhausted` / `NeedsAttention` status surfaced in `Preferences > Data` and a status-bar notice offering **Retry** and **Dismiss**.
- **Close S5B-3 (guarded sidecar read-merge-write):** Hold `TargetWriteGuard` across the entire read-merge-write cycle in `bookmark_service::merge_bookmark_target`, `document_note_service::merge_document_note_target`, and `folder_note_service::merge_folder_note_target`.
- **Close S5B-2 (re-arm external file monitor):** Update `LushtextEditorPage::republish_document_identity()` to stop any stale monitor and call `start_file_monitor()` on the updated path while preserving own-save suppression.
- **Formal & conformance coverage:** Add Kani shard `core-migration-protocol` proving the pure 2-phase `migration_ledger::protocol` across `A -> B -> C` renames and crash points, plus `conformance/migration_ledger` driving the real shell under `backend_tap`.

## Capabilities

### New Capabilities
- *(none)*

### Modified Capabilities
- `recovery-metadata-integrity`: Define the 2-phase write-ahead `migration-ledger` protocol (`PreRename` -> `Committed` -> `Exhausted`/`NeedsAttention`), Kani formal verification, and `backend_tap` crash conformance (`S5B-1`, `M-9`).
- `line-bookmarks`: Require `TargetWriteGuard` around bookmark sidecar read-merge-write merges (`S5B-3`) and surface `Exhausted` migration recovery controls (`M-9`).
- `document-notes`: Require 2-phase pre-rename ledger durability, guarded target merges (`S5B-3`), and unified single-worker migration ordering (`S5B-1`).
- `local-history`: Require unified single-worker lineage migration alongside note/draft/recent kinds under one `migration_operation_lock` critical section (`S5B-1`).
- `external-file-monitor-coverage`: Require `republish_document_identity()` to re-arm the live file monitor on the new path after sidebar rename and Save As without false own-save alerts (`S5B-2`).

## Non-goals

- Adding a new "Move to Folder…" sidebar menu item or orphan-relink UI (covered in Change 5, which reuses this 2-phase protocol).
- Tracking external moves made outside LushText (`mv`, `git mv`) automatically by inode.

## User-Visible Impact

- Crashes before, during, or immediately after an in-app rename never silently abandon bookmarks, notes, local history, or closed-tab drafts.
- Interrupted or exhausted migrations present clear Retry / Dismiss controls in `Preferences > Data` instead of disappearing into logs.
- Editing a file externally after renaming it in the sidebar or using Save As reliably triggers the external-change warning before `Ctrl+S` can overwrite external edits.

## Impact

- Crates: `lushtext-model` (`persistence/migration_ledger.rs`), `lushtext-services` (`persistence/migration_ledger.rs`, `persistence/draft_service.rs`, `persistence/recent_documents.rs`, `notes/{bookmark_service,document_note_service,folder_note_service}.rs`, `instrumentation/conformance/migration_ledger.rs`), `lushtext-ui` (`ui/sidebar/workspace_section/file_execution.rs`, `ui/window/{documents.rs,notes/journal.rs,local_history/journal.rs}`, `ui/editor_page/document_identity.rs`, `ui/preferences/data_page.rs`).
- Verification: `scripts/kani-shards.py` (`core-migration-protocol`), `crates/lushtext-services/tests/properties/`, `crates/lushtext/tests/integration/`, `crates/lushtext/tests/widget/`.
- Documentation: `AGENTS.md`, `docs/workflow-readability-matrix.md`, `docs/next/persistent-format-hardening.md` (close `S5B-1`, `S5B-2`, `S5B-3`, `M-9`), `docs/next/formal-verification.md`.
