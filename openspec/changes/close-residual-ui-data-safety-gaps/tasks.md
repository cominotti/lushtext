# Tasks

**Kani:** New shard `core-sidebar-close-policy` (`ui/sidebar/policy.rs::close_decision`, `lushtext-model/src/persistence/note.rs::NoteEditorPresentation::discard_decision`). Run `invowk cmd kani proof-strength` (`PROOF_STRENGTH_TIER=ci`) on added/changed harnesses and dispatch two `kani.yml` runs for the new shard budget.
**Timing:** `Timing: none (no timed path touched)` — user-paced `Add Folder`, window close-request, and modal note dialogs.

## 1. Phase 1 — Failing-first model/widget tests & pure policy proofs (`S5B-4`, `M-11`)

- [ ] 1.1 Add failing-first unit & widget tests: (a) closing a window while `Add Folder`'s off-GTK identity-resolution worker is in flight must keep the window open until the folder applies and `workspaces.json` persists durably (fails in `ui/sidebar/policy.rs:728` and `membership_execution.rs:41`); (b) pressing `Escape` or Cancel on a dirty document-note or folder-note dialog must prompt before discarding while clean `Escape` closes immediately (fails in `ui/window/notes/editor_execution.rs:86`).
- [ ] 1.2 Add algebraic `NoteEditorPresentation::discard_decision -> NoteDiscardDecision` + `Arc`-free Kani proof in `crates/lushtext-model/src/persistence/note.rs` and `in_flight_membership_ops` tracking + `close_decision` `Arc`-free Kani proofs in `crates/lushtext-ui/src/ui/sidebar/policy.rs` (`core-sidebar-close-policy`); verify `cargo test -p lushtext-model note`.

## 2. Phase 2 — UI wiring, RAII & evidence proofs, Review-Before-Smoke, and Kani

- [ ] 2.1 Implement drop-safe RAII `MembershipOpGuard` with close-time flush wakeup across `ui/sidebar/{imp.rs,membership_execution.rs,persist_execution.rs}`, project `in_flight_membership_ops` on `WorkspaceTreeEvidence` in `ui/sidebar/evidence.rs` (zero new `*_for_test` getters) + update the 3 workflow-driven evidence proofs (`S5B-4`), and wire the dirty-note discard confirmation alert with `recovered_text` Keep-Editing resumption in `ui/window/notes/editor_execution.rs` (`M-11`); verify widget tests pass under `invowk cmd test widget`.
- [ ] 2.2 Update `docs/next/persistent-format-hardening.md` (close `S5B-4` and `M-11`), `docs/workflow-readability-matrix.md` (`WFR-WORKSPACE-TREE`, `WFR-NOTES-BOOKMARKS` if sizes/evidence changed), `docs/accessibility-matrix.md` (if the note-discard confirmation alert adds an accessibility state), `docs/next/formal-verification.md`, and `scripts/kani-shards.py` (`core-sidebar-close-policy`).
- [ ] 2.3 Run `invowk cmd check policy` (`check-workflow-boundaries.py`, `check-hexagonal-boundaries.py`, `rust-ast-policy`), `scripts/heavy.sh --envelope 16G -- invowk cmd kani --shard core-sidebar-close-policy`, and `PROOF_STRENGTH_TIER=ci invowk cmd kani proof-strength`; complete code review (including `rust-hex-arch` lens) and fixes before `invowk cmd smoke ui`, run `invowk cmd check` + `invowk cmd test` inside `scripts/heavy.sh`, dispatch twin `kani.yml` runs, create signed commits (`git commit -S`), and push after `pre-push` passes.
