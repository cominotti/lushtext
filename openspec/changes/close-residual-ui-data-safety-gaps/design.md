# Design

## Context

See `proposal.md` for `S5B-4` (`ui/sidebar/membership_execution.rs` + `ui/sidebar/policy.rs`) and `M-11` (`ui/window/notes/editor_execution.rs`). Closing both leaves zero open data-safety findings in `docs/next/persistent-format-hardening.md`.

## Goals / Non-Goals

**Goals:**
- Prevent window close from dropping an in-flight off-GTK `Add Folder` membership mutation (`S5B-4`).
- Prevent accidental loss of unsaved prose on `Escape` / Cancel in document-note and folder-note editors (`M-11`).
- Verify `ui/sidebar/policy.rs::close_decision` and `NoteEditorPresentation` dirty-dismissal predicates with Kani and failing-first widget tests.

**Non-Goals:**
- Changing workspace folder persistence format or note sidecar schema.

## Decisions

### D1. Drop-safe RAII `MembershipOpGuard`, evidence surface & `WorkspacePersistencePolicy` (`S5B-4`)
- **Choice:** Add `in_flight_membership_ops: usize` (managed exclusively via a move-only drop-safe RAII `MembershipOpGuard` bound into `membership_execution::handle_add_folder_to_workspace` so early returns, duplicate refusals, or worker cancellation always decrement cleanly and wake close flush) to `WorkspacePersistenceState` / `Arc`-free `ui/sidebar/policy.rs`. Update `close_decision()` so `in_flight_membership_ops > 0` returns `WorkspacePersistenceCloseDecision::WaitForInflight` alongside `save_in_flight`; when `MembershipOpGuard` drops (or finishes via `apply_add_folder_to_workspace`) while close awaits flush, it immediately triggers `flush_for_window_close`. Project `in_flight_membership_ops` directly on `WorkspaceTreeEvidence` (`ui/sidebar/evidence.rs`, adding zero `*_for_test` getters) and add the three workflow-driven evidence proofs (`workflow-convention.md`).
- **Rationale:** Closing the window before `apply_add_folder_to_workspace` runs on GTK (or hitting an early worker error path) is what currently drops/hangs close; an RAII `MembershipOpGuard` paired with policy/evidence tracking makes both leaked waits and premature closes unrepresentable.
- **Rejected alternatives:**
  - *Manual decrement at the end of `apply_*`:* risks a wedged window close if an early return skips decrementing.
  - *Marking `dirty_generation` optimistically before the worker runs:* fails if the folder turns out to be a duplicate or inaccessible, leaving a bogus dirty save, and still wouldn't wait for `apply_add_folder_to_workspace` to actually insert the folder before flushing!

### D2. Dirty-prose guard in `NoteEditorPresentation` + `AdwAlertDialog` (`M-11`)
- **Choice:** Add pure `NoteEditorPresentation::discard_decision(&self, current_text: &str) -> NoteDiscardDecision` (`PromptConfirm` / `CloseCleanly`) in `Arc`-free `lushtext-model/src/persistence/note.rs` (true `PromptConfirm` iff normalized `current_text` differs from `loaded_text`, including clearing/editing a non-empty note down to whitespace vs new typed prose). In `ui/window/notes/editor_execution.rs`, when `RESPONSE_CANCEL` (Cancel button or `Escape`) fires while `discard_decision` is `PromptConfirm`, present a compact Libadwaita confirmation alert (`Discard` / `Keep Editing`) with the typed prose preserved; choosing `Keep Editing` re-opens the note editor pre-filled in Edit mode with the exact typed prose, and choosing `Discard` closes cleanly.
- **Rationale:** Reuses the exact `recovered_text` re-open mechanism that failed-save recovery already uses in `editor_execution.rs:61-70` (because `AdwAlertDialog::choose` closes the dialog on `Escape`), while returning an algebraic domain decision instead of a bare boolean.
- **Rejected alternatives:**
  - *Swallowing `Escape` silently when dirty:* breaks standard GNOME dialog accessibility expectations (`Escape` must always respond).

### D3. Formal Verification, Policy Gates, GTK Axioms & Timing
- **Kani:** New shard `core-sidebar-close-policy` covering `Arc`-free harnesses in `ui/sidebar/policy/kani_proofs.rs` (proving `in_flight_membership_ops > 0 || dirty_generation > persisted_generation || save_in_flight => !AllowImmediateClose`) and `lushtext-model/src/persistence/note.rs` (proving `discard_decision` is `CloseCleanly` iff normalized text equals `loaded_text`).
- **Hexagonal & workflow policy gates:** Zero `*_for_test` getters (`evidence.rs` driven proofs only), `Arc`-free Kani policy modules (`Two-Zone Rust Rule`), and zero violations under `invowk cmd check policy` (`check-workflow-boundaries.py`, `check-hexagonal-boundaries.py`, `rust-ast-policy`).
- **Budget exceptions:** None.
- **GTK axioms:** Relies on `AdwAlertDialog::choose` closing the alert before callback dispatch (already documented in `editor_execution.rs:12-20`) and GTK window `close-request` deferral contracts.
- **Timing:** `Timing: none (no timed path touched)` — user-paced Add Folder / close-request and modal note dialog paths.

## Risks / Trade-offs

- **[Close-time wait on slow network mount in Add Folder]** If the user triggers `Add Folder` on a slow GVFS/network directory and immediately closes the window, close waits until identity resolution completes or times out cleanly. -> *Mitigation:* `Add Folder` resolves only a single chosen path (bounded one-shot `canonical_path` stat); reuse existing close-time failure recovery if persistence fails.
