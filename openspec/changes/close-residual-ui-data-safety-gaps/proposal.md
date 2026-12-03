# Proposal

## Why

Two user-facing data-safety findings in `docs/next/persistent-format-hardening.md:193-199, 276-289` remain open in the UI layer:
1. **S5B-4 (HIGH — `ui/sidebar/membership_execution.rs:41` + `ui/sidebar/policy.rs:728`):** `handle_add_folder_to_workspace` resolves folder identity off the GTK thread before mutating `workspaces_file` and queuing persistence, while `close_decision` inspects only `persist_execution` dirty/saving generations. Closing the window while the off-GTK membership worker or post-apply persistence is pending lets the window close without persisting the newly added folder, silently losing the workspace mutation.
2. **M-11 (LOW — `ui/window/notes/editor_execution.rs:86`):** Pressing `Escape` or dismissing the document-note / folder-note dialog routes directly to `RESPONSE_CANCEL` without checking whether the user typed unsaved prose (`NoteEditorPresentation::save_enabled_for`), discarding typed notes immediately.

## What Changes

- **Close S5B-4 (HIGH):** Track in-flight off-GTK workspace membership mutations (`pending_membership_ops`) in `LushtextSidebar` (`ui/sidebar/policy.rs` + `membership_execution.rs` + `persist_execution.rs`) so `close_decision()` never permits immediate close while `pending_membership_ops > 0`, `dirty_generation > persisted_generation`, or a save is in flight, and waits for both membership completion and durable `workspaces.json` flush before destroying the window.
- **Close M-11 (LOW):** Add a discard confirmation guard when dismissing or pressing `Escape` in the document-note / folder-note editor while `NoteEditorPresentation` reports dirty unsaved changes (`Discard` closes, `Keep Editing` returns to the note with typed prose preserved), while keeping `Escape` instantaneous when clean.
- **Formal & widget coverage:** Add Kani harnesses for `ui/sidebar/policy.rs::close_decision` (`core-sidebar-close-policy` or `core-persistence-policies`) and `model/persistence/note.rs::NoteEditorPresentation` dirty-close predicate, plus failing-first widget tests for both gaps.

## Capabilities

### New Capabilities
- *(none)*

### Modified Capabilities
- `workspace-state-persistence`: Block window close across in-flight off-GTK workspace membership resolutions as well as pending debounced/in-flight workspace persistence (`S5B-4`).
- `unsaved-close-safety-coverage`: Cover window close during an in-flight off-GTK `Add Folder` worker and pending workspace flush (`S5B-4`).
- `document-notes`: Prompt before discarding unsaved prose on `Escape` or dialog close in the document-note editor (`M-11`).
- `workspace-notes`: Prompt before discarding unsaved prose on `Escape` or dialog close in the folder-note editor (`M-11`).

## Non-goals

- Adding multi-window workspace conflict resolution (workspaces are persisted globally per user session).
- Changing `NoteEditorPresentation` Edit/Render switching rules or markdown preview rendering.

## User-Visible Impact

- Adding a folder to a workspace and immediately closing the window (`Ctrl+W` / `Alt+F4`) guarantees the folder is either persisted durably or surfaces a failure before closing — never silently dropped.
- Accidentally pressing `Escape` after typing prose into a document or folder note asks before discarding, while pressing `Escape` on an unmodified note stays instant.

## Impact

- Crates: `lushtext-model` (`persistence/note.rs`), `lushtext-ui` (`ui/sidebar/{policy.rs,imp.rs,membership_execution.rs,persist_execution.rs,evidence.rs}`, `ui/window/notes/editor_execution.rs`), `crates/lushtext/tests/widget/`.
- Verification: `scripts/kani-shards.py`, `invowk cmd test widget`.
- Documentation: `docs/next/persistent-format-hardening.md` (close `S5B-4` and `M-11`), `docs/workflow-readability-matrix.md` (`WFR-WORKSPACE-TREE`, `WFR-NOTES-BOOKMARKS`), `docs/next/formal-verification.md`, `docs/accessibility-matrix.md` (if note-discard alert adds an accessible dialog state).
