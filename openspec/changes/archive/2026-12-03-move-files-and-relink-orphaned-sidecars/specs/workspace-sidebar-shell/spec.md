# workspace-sidebar-shell Delta

## ADDED Requirements

### Requirement: Sidebar rows support moving files and folders across directories
Non-root file and directory rows in the workspace sidebar SHALL expose an accessible `Move to Folder…` context-menu and keyboard action governed by pure `move_target_disposition`, executing via the 2-phase rename ledger, updating open tabs, and re-arming live file monitors.

#### Scenario: Move a file or folder into another directory inside the workspace
- **WHEN** the user selects `Move to Folder…` on a non-root file or folder and confirms a valid destination folder
- **THEN** the item moves on disk without overwriting any existing entry, open tabs update to the new path with file monitors re-armed, and sidecars/history migrate through the 2-phase ledger

#### Scenario: Refuse moving a folder into itself or a descendant
- **WHEN** the user picks the folder itself or any of its descendants as the target of `Move to Folder…`
- **THEN** `move_target_disposition` refuses the move with a clear warning and performs no filesystem mutation

#### Scenario: Refuse same-parent no-op or destination name collision
- **WHEN** the chosen destination already holds an entry with the item's name or equals its current parent
- **THEN** `move_target_disposition` refuses the move without clobbering the existing destination

#### Scenario: Handle cross-device moves safely by target kind
- **WHEN** the destination directory is on another filesystem (`EXDEV`)
- **THEN** a single-file move succeeds via `fs_write::move_durable`, while a cross-device directory move is refused cleanly with a warning instead of non-atomic recursive copy-delete
