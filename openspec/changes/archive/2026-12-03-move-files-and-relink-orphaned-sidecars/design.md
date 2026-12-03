# Design

## Context

See `proposal.md` for why in-app cross-folder moves and manual orphan relinking belong together. This change builds directly on Change 1 (`last_file_identity` + `content_sha256`), Change 2 (`recovery_metadata` preservation), and Change 3's Kani-proved 2-phase write-ahead `migration-ledger` + `republish_document_identity()`.

## Goals / Non-Goals

**Goals:**
- Provide `Move to Folder…` on non-root sidebar file and directory rows, reusing the 2-phase `migration-ledger` pipeline without duplicating rename/migration state machines.
- Provide bounded, strictly non-destructive orphan inspection and explicit user-driven **Relink…** / **Delete…** in `Preferences > Data`.
- Verify `move_target_disposition` and `orphan_relink::policy` with Kani (`core-move-and-relink`).

**Non-Goals:**
- Drag-and-drop reparenting inside the virtualized `GtkTreeListModel` sidebar.
- Automatic silent re-linking by inode or content hash.
- Non-atomic recursive cross-device directory copy+delete (`EXDEV` directories refuse cleanly).

## Decisions

### D1. Seam value object `MoveTargetFacts` & service-orchestrated 2-phase move
- **Choice:** Replace multi-boolean flags with a seam value object `MoveTargetFacts` (`entry_kind: MoveEntryKind`, `source_scope: MoveSourceScope`, `destination: DestinationRelation`, `occupancy: DestinationOccupancy`, `filesystem: FilesystemRelation`) and add `move_target_disposition(facts: &MoveTargetFacts) -> MoveTargetVerdict` to `Arc`-free `ui/sidebar/policy.rs`:
  - `MoveSourceScope::WorkspaceRoot` -> refuse (must use Remove Folder / workspace operations).
  - `DestinationRelation::SameParent` -> refuse (no-op).
  - `MoveEntryKind::Directory` with `DestinationRelation::SelfOrDescendant` -> refuse (cycle).
  - `DestinationOccupancy::Occupied` -> refuse (no-clobber; matches `RenameRefusal`).
  - `MoveEntryKind::Directory` with `FilesystemRelation::CrossDevice` -> refuse cleanly (`MoveTargetVerdict::Refuse(MoveRefusal::CrossDeviceDirectory)`).
  - Route execution through GTK-free application service `lushtext_services::persistence::migration_ledger::execute_tracked_move(request: TrackedMoveRequest) -> Result<TrackedRenameOutcome, TrackedRenameError>`, which runs Change 3's single-worker 2-phase `PreRename` -> disk move (or `fs_write::move_durable(old, new, WriteLabel::SIDEBAR_MOVE)` on single-file `EXDEV`) -> `Committed` -> sequential migration (`Bookmarks`, `DocumentNotes`, `FolderNotes`, `LocalHistory`, `ClosedDrafts`, `RecentDocuments`). Thin UI adapters (`file_execution.rs`, `window/documents.rs`) project the outcome onto open tabs (`update_tab_path` + `republish_document_identity`) and workspace tree stores for source and destination parents.
- **Rejected alternatives:**
  - *Passing loose `(bool, bool, bool)` flags or orchestrating ledger writes from `file_execution.rs`:* violates `boundary_option_result_bool`, `rust-hex-arch` cross-context service orchestration, and workflow boundary rules.
  - *Recursive cross-device directory copy + `remove_dir_all`:* creates non-atomic half-moved user trees on crash or permission errors.

### D2. Bounded, CQS-separated `orphan_relink` scanner (`lushtext_services::persistence::orphan_relink`)
- **Choice:** Place **shared domain value objects** (`OrphanCandidateRecord`, `OrphanClass`, `OrphanMatchSuggestion`, `OrphanScanBudget` using `SharedPath`/`SharedStr`/`SidecarId`/`Bytes`/`FileIdentity`) and pure `Arc`-free `classify_orphan` / `suggestion_decision` policy in `lushtext-model/src/persistence/orphan_relink.rs` (`rust-hex-arch`: domain types shared by model, services, and UI). Enforce strict **CQS** in `lushtext_services::persistence::orphan_relink`:
  - **Queries (zero disk mutation):** `scan_orphaned_sidecars(&AppDataLayout, budget)` scans `LocalHistoryDir`, `Bookmarks`, `DocumentNotes`, and `FolderNotes` capped by `SIDECAR_SCAN_MAX_ENTRIES` / `LOCAL_HISTORY_SCAN_MAX_LINEAGES` inside a background worker and probes `fs_metadata::path_status`:
    - `OrphanClass::Orphaned` iff BOTH `display_path` and `canonical_path` return `Ok(PathStatus::Missing)`.
    - Any `Err(_)` (`EACCES`, `EIO`, `ENOTDIR`, unmounted drive) or `Ok(PathStatus::File | Directory)` yields `OrphanClass::HealthyOrInaccessible` (never surfaced for deletion, never treated as orphaned).
    - `find_advisory_suggestions(...)` runs an optional read-only search over active workspace folders / open tabs capped by `ORPHAN_SUGGESTION_MAX_CANDIDATES = 512` (power of two `2^9`) and `ORPHAN_SUGGESTION_MAX_MILLIS = 50` (latency cap), comparing `last_file_identity` (`FileIdentity` from Change 1) or latest snapshot `ContentSha256` against the target file's digest (`<= MAX_AUTOMATIC_DRAFT_BYTES`), returning `Vec<OrphanMatchSuggestion>` as helper shortcuts only (**never auto-applied**).
  - **Commands (`Result<_, OrphanRelinkError>` with `thiserror::Error`):** `relink_orphaned_sidecar(request)` acquires `migration_operation_lock` and `TargetWriteGuard`, reuses `local_history_service::move_path_tree`, `bookmark_service::move_path_tree`, `document_note_service::move_path_tree`, and `folder_note_service::move_folder_tree` (exact single-item relink by `SidecarId` / `SharedPath -> SharedPath`), preserving both records on note timestamp conflicts; `delete_orphaned_sidecar(target)` deletes only after explicit confirmation.

### D3. `Preferences > Data` UI, Presentation Surface & Accessibility
- **Choice:** Add an "Orphaned History & Notes" `AdwPreferencesGroup` inside `ui/preferences/data_page.rs`, with helper module `ui/preferences/orphan_relink.rs` explicitly declared as a **called presentation surface** under the owning workflow matrix row (`workflow-convention.md`), visible only when `orphan_count > 0` or scan diagnostics exist. Each row shows kind, `SharedStr` old display path, age/snapshot count, **Relink…** (`gtk4::FileDialog`), and **Delete…** (Libadwaita destructive confirmation dialog). Register stable accessible names, descriptions, and shortcuts on the sidebar context-menu item and Preferences rows in `docs/accessibility.md` and `docs/accessibility-matrix.md`.

### D4. Formal Verification, Policy Gates, GTK Axioms & Timing
- **Kani:** New shard `core-move-and-relink` proving `Arc`-free pure cores:
  - `ui/sidebar/policy.rs::move_target_disposition`: `SelfOrDescendant` directory cycle always refused, `SameParent` no-op always refused, `Occupied` target always refused, `CrossDevice` dir always refused, `WorkspaceRoot` always refused.
  - `orphan_relink::policy`: `Unreadable` / `Present` never classifies as orphaned; advisory matches never auto-apply; conflict outcomes never drop target data.
- **Hexagonal, threshold & AST policy gates:** Register `ORPHAN_SUGGESTION_MAX_CANDIDATES` (`512`) and `ORPHAN_SUGGESTION_MAX_MILLIS` (`50`) with `Kind:` classifications in `docs/thresholds.md`, and verify zero violations under `invowk cmd check policy` (`check-hexagonal-boundaries.py`, `check-workflow-boundaries.py`, `check-error-contracts.py`, `check-thresholds`, `rust-ast-policy`).
- **GTK axioms:** Relies on `gtk4::FileDialog` async selection, `AdwPreferencesGroup` visibility without empty placeholder clutter, and sidebar `GtkTreeListModel` row refresh contracts (A114/A118/A135 already pinned).
- **Budget exceptions:** None.
- **Timing:** `Timing: none (no timed path touched)` — user-triggered context menu, `FileDialog`, and Preferences Data background scan.

## Risks / Trade-offs

- **[Inode-reuse false suggestion]** OS inode reuse could cause an advisory suggestion to point at an unrelated new file if `content_sha256` is unavailable. -> *Mitigation:* Suggestions are advisory labels only, clearly marked as suggestions, and require explicit user confirmation; history/note relink merges non-destructively.
- **[Large unindexed workspaces for suggestions]** Computing advisory hints across thousands of workspace files could take time. -> *Mitigation:* Bound suggestion candidate checks to already-indexed command-palette files and stop after a strict `50 ms` / `512`-candidate budget, showing the standard `FileDialog` immediately regardless.
