# Proposal

## Why

Even after Change 3 hardens in-app same-folder renames, LushText still lacks two key user workflows around relocating files and recovering from external moves:
1. `crates/lushtext-ui/src/ui/sidebar/workspace_section/file_execution.rs` only supports inline rename within the same parent directory (`reorder_execution.rs` only reorders top-level workspace folders). Moving a file or folder into another folder requires leaving LushText (`mv` / file manager), which leaves app-owned local history, bookmarks, document notes, and folder notes behind under `stable_path_hash(old_path)`.
2. When an external `mv`, `git mv`, or file-manager move leaves sidecars/history pointing at a missing path, `local-history`, `bookmarks/`, `document-notes/`, and `folder-notes/` offer no safe way to inspect, manually relink, or intentionally delete those orphaned records.

## What Changes

- **In-app "Move to Folder…":** Add a keyboard-accessible and context-menu `Move to Folder…` action for non-root file and directory rows in the workspace sidebar, backed by a pure, Kani-verified `move_target_disposition` policy (refuses same-parent no-ops, directory self/descendant cycles, destination collisions, and cross-device `EXDEV` directory moves; single-file cross-device moves use `fs_write::move_durable`), executing through Change 3's 2-phase `migration-ledger` + unified single-worker migration and `republish_document_identity()` file-monitor re-arming.
- **Orphaned History & Notes relink UI:** Add a bounded, strictly non-destructive scanner (`lushtext_services::persistence::orphan_relink`) over `local-history/`, `bookmarks/`, `document-notes/`, and `folder-notes/` that classifies a record as orphaned **only** when both `canonical_path` and `display_path` return `PathStatus::Missing` (never when `Unreadable` / `EACCES` / unmounted parent). Expose an "Orphaned History & Notes" section in `Preferences > Data` (hidden when empty) offering **Relink…** (with optional *advisory-only* workspace match suggestions using `last_file_identity` or `content_sha256`, never auto-applied!) and confirmed **Delete…**.
- **Formal coverage:** Add Kani shard `core-move-and-relink` proving `ui/sidebar/policy.rs::move_target_disposition` and `orphan_relink::policy` safety invariants.

## Capabilities

### New Capabilities
- `orphaned-sidecar-relink`: Enable bounded discovery and explicit user-confirmed relinking or deletion of orphaned local-history, bookmark, and note records whose backing files or folders were moved or deleted outside LushText.

### Modified Capabilities
- `workspace-sidebar-shell`: Add an accessible `Move to Folder…` context-menu and keyboard action on non-root file and directory rows, enforced by `move_target_disposition` and backed by the 2-phase rename/migration pipeline.
- `local-history`: Support explicit user-triggered relink and confirmed deletion of orphaned history lineages without automatic inode-based reattachment.
- `document-notes`: Support explicit user-triggered relink and confirmed deletion of orphaned document-note sidecars with conflict preservation.
- `line-bookmarks`: Support explicit user-triggered relink and confirmed deletion of orphaned bookmark sidecars with guarded target merging.
- `workspace-notes`: Support explicit user-triggered relink and confirmed deletion of orphaned folder-note sidecars with conflict preservation.

## Non-goals

- Implementing drag-and-drop file/folder reparenting inside the sidebar tree (context-menu + chooser dialog first).
- Automatically re-attaching orphaned records by inode or content hash without explicit user confirmation (forbidden to prevent inode-reuse leakage).
- Adding recursive cross-device `EXDEV` directory copy+delete (single-file cross-device moves are supported via `fs_write::move_durable`; cross-device directory moves fail cleanly).

## User-Visible Impact

- Users can move files and folders across directories directly inside LushText while keeping open tabs, local history, bookmarks, notes, drafts, and file monitors intact.
- Users whose history or notes were stranded by external `mv` / `git mv` can recover or clean them up safely inside `Preferences > Data`, with zero risk of silent loss on temporarily unmounted drives.

## Impact

- Crates: `lushtext-model` (`persistence/orphan_relink.rs` policy types), `lushtext-services` (`persistence/orphan_relink.rs`), `lushtext-ui` (`ui/sidebar/{policy.rs,workspace_section/file_execution.rs,workspace_section/context_menu.rs}`, `ui/preferences/{data_page.rs,orphan_relink.rs}`, `ui/window/documents.rs`).
- Verification: `scripts/kani-shards.py` (`core-move-and-relink`), `crates/lushtext/tests/integration/`, `crates/lushtext/tests/widget/`.
- Documentation: `README.md`, `AGENTS.md`, `docs/accessibility.md`, `docs/accessibility-matrix.md`, `docs/workflow-readability-matrix.md` (`WFR-WORKSPACE-TREE`, `WFR-LOCAL-HISTORY`, `WFR-NOTES-BOOKMARKS`), `docs/next/formal-verification.md`.
