# Workflow Readability Matrix

This matrix is the completion source of truth for deciding whether a LushText
workflow follows the workflow readability convention. The normative contract
lives in five capability specs, and a migration must read every one that touches
its scope: `openspec/specs/workflow-readability-boundaries/spec.md` (module
shape, facade contract and budget rule, seam value objects, naming, risk tiers,
retroactive amendment), `openspec/specs/workflow-evidence-surfaces/spec.md`
(evidence surfaces, their single visibility rule, the seam taxonomy, the
evidence-to-automation projection),
`openspec/specs/gtk-adapter-module-boundaries/spec.md` (the decomposition
contract and the **bounded set of coordination role names** — adding a role name
amends that spec), `openspec/specs/mutation-testing/spec.md` (the
`ui/**/policy.rs` scope convention and relocation parity), and
`openspec/specs/dbus-automation-spine/spec.md` (snapshots projecting from
evidence). This file maps that contract to concrete workflows, file sets, policy
ownership, test seams, seam value objects, risk tiers, and migration status.

`docs/next/workflow-readability.md` is the programme record beside this matrix:
it holds why the programme exists with its measured baseline, how much is
actually migrated, the remaining per-change scope with its machine-readable slot
ledger, the sequencing rationale, the rejected alternatives, and the deferred
work. Read it first if you are starting cold; read this matrix when you need a
specific workflow's status or obligations. `invowk cmd check workflow-boundaries`
compares the two, so they cannot drift.

A workflow is a user-initiated operation with ordered stages that crosses the
adapter boundary into coordination and pure policy. Rows are one per workflow,
not one per widget. Surfaces with no coordination tier are listed in
[Surfaces With No Coordination Tier](#surfaces-with-no-coordination-tier) so
census completeness is provable without inflating the row count.

All counts in this document were measured against the tree at the time of the
census (change `normalize-workflow-readability-boundaries`, section 1). The
measurement definitions are stated in
[Measurement Definitions](#measurement-definitions) because several of them have
more than one defensible denominator.

## Status Labels

- `pending`: the workflow has not been migrated; its target shape is recorded
  here and its migration slot is assigned.
- `migrated`: the workflow follows the convention and its row names the
  evidence.
- `partially-conforming`: some required roles already exist in the tree from
  earlier work; the row names which roles remain.
- `exempt`: the workflow or module must not be forced into the convention. The
  row states why, and a later migration change MUST NOT override it.
- `deferred`: the workflow will be migrated, but deliberately later than its
  risk tier alone would suggest. The row states the reason.
- `cross-cutting`: the module is shared coordination or shared policy and stays
  in a shared location rather than moving beside one workflow.
- `superseded`: the row was **replaced** by other rows rather than migrated,
  exempted, or shared. It is terminal, and its cell names every replacement row
  so the history stays reachable. Added in slot 7b for `WFR-SHELL-LAYOUT`, which
  slot 7a resolved was never one workflow: none of the five labels above
  describes a replaced row, because `exempt` and `cross-cutting` both claim the
  code is deliberately unmigrated and `deferred` is transitional. A superseded
  row is **retained, never deleted** — deleting it would leave the programme
  record's ledger naming a row the matrix no longer has.

`pending`, `deferred`, and `partially-conforming` are **transitional**: no row
may hold one at programme close. They remain in `KNOWN_STATUS_LABELS` rather
than being removed, because the gate must keep failing *informatively* on them
(and on an unknown label) instead of silently exempting the row — removing a
label makes it unrecognized, which is a finding, but a less legible one than
"this transitional status is not terminal".

## Risk Tiers

- `tier-1`: no user-data persistence, no async completion seam, no
  pixel-verified geometry invariant. Failure is visible and local.
- `tier-2`: async worker with a freshness seam, or a read-only projection of
  user data. Failure can silently show stale state.
- `tier-3`: persists or mutates user documents, drafts, sessions, sidecars, or
  local history. Failure can lose user data.

Per the convention, a `tier-3` workflow MUST NOT be migrated before the
convention has been proven on at least two completed lower-risk migrations.

## Reading The Matrix

| Column | Meaning |
| --- | --- |
| Row id | Stable id used by docs, the policy check, and later migration changes. |
| Workflow | Product-facing workflow name. |
| Current size | Files and lines across `ui/`, `model/`, and `services/` for this workflow. |
| Entry points | Actions, accelerators, or callbacks that start the workflow. |
| Owned pure policy | Pure policy modules this workflow owns, with consumer classification. |
| Seams (i/c/a/p) | `*_for_test` functions by kind: inspection / configuration / actuation / probe-reset. `sites` is the `#[cfg(feature = "test-utils")]` attribute count. |
| Seam value object | The identity/freshness value object at the workflow's seam. `exists:` already reified; `required:` must be introduced by the migration. |
| Evidence surface | Current typed observation state for this workflow. |
| Risk | Risk tier. |
| Slot | Planned migration change. |
| Status | Status label. |

## Product Matrix

| Row id | Workflow | Current size | Entry points | Owned pure policy | Seams (i/c/a/p) | Seam value object | Evidence surface | Risk | Slot | Status |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| WFR-SEARCH-REPLACE | Workspace search and Replace All | **14 files, 5,606 production lines** in `ui/search_panel/**`, counting non-`#[cfg(test)]` lines only (5,527 before the hidden-files change added the per-search `Hidden files` toggle, +79 measured as a same-method delta against the prior commit). The workflow additionally **calls** `services/search/content_search/**` (1,978 production lines, shared with `WFR-EDITOR-FIND` and the fault-injection lane), `services/search/search_backup.rs` (1,073, which slot 2b decided stays in services), and `services/search/saved_searches.rs` (68, shared with the palette's saved-search source), none of which it owns. The pre-migration cell read `19 files, 13,686 lines (ui 5,422 / model 2,369 / services 5,895); exemplar scope 4,762` and pooled all three of those service populations, counting whole files including their co-located tests; slot 4's amendment re-check corrected it. **Slot 7b correction (its task 0.5b):** this cell said the row's files were "all under `ui/search_panel/**`", which was **false by 928 production lines**. `crates/lushtext-ui/src/ui/window/search.rs` (now **829** after the extraction below) is this row's window side and is classified in its own module doc as a **called presentation surface**: panel wiring, selection pre-fill, result activation and F4 navigation, workspace-folder forwarding, focus save/restore, and the window-side entry points into the panel's own coordination roles. The **one coordination job it held** is this row's third ordered stage sequence — search progress: arm a delayed visibility, publish bounded progress, heartbeat the notification alive, retire it at the terminal — and it is now `crates/lushtext-ui/src/ui/window/search_progress_execution.rs` (`execution`, stage-order-qualified beside the existing `execution.rs` and `replace_execution.rs`). It lives in `ui/window/` because what it coordinates is the **status lane**, which the window owns and the panel does not **`bound-window-construction-dispatch` (2026-10-15):** `ui/search_panel/imp.rs` ±0 and `ui/window/search.rs` ±0 production lines (the shared settings instance, and `search-panel-visible` written through the settings writer). **Re-derived by `bound-lists-by-budget-not-count` (2026-11-06), same method on both sides (`#[cfg(test)]` modules and `kani_proofs.rs` excluded), over `ui/search_panel/*.rs` plus `services/search/content_search/search.rs`: 15 files, 7,751 physical / 6,181 production on `origin/main` 469e3f84 → 8,299 / 6,622 (+441 production)**: the turn batch apply and reveal-turn cap (`execution.rs`), the bound-row registry and `rebind_bound_result_rows` (`list_factory.rs`), the budget and wording policy (`policy.rs`), the budget evidence fields (`evidence.rs`), the shared-path item constructors (`item.rs`), the per-search admission (`search.rs`). `mod.rs` stays at 370, the facade budget. The workflow now also consumes the cross-cutting `model/budgets/list_budget.rs` (136 production lines), shared with `WFR-WORKSPACE-TREE`. **`stream-replace-all` re-derivation (same method, this script's count of non-`#[cfg(test)]` lines):** `ui/search_panel/**` is **15 files, 6,740 production lines**, up from 14 files and 6,077 at the commit before the change (the same method on that tree). The new file is `crates/lushtext-ui/src/ui/search_panel/skipped_files.rs` (378), the Skipped Files dialog: a **called presentation surface** (no role; it owns no `policy.rs` and no `evidence.rs`) holding the dialog, its lazy `GListModel` + `GtkSectionModel` (`SkippedFilesModel`, which counts the rows GTK asks for and stages its first publish through the cross-cutting `crates/lushtext-ui/src/ui/list_growth.rs`, making this row that module's third consumer beside `WFR-NOTES-BOOKMARKS` and `WFR-COMMAND-PALETTE`; `stream-replace-all` stage-3 round C3) and the row and header factories; its pure decisions (reason headings, row subtitles, whether a row opens its file, the completion clause and the summary) are in `policy.rs`, and its observable state (whether it is offered, the model's item requests) is in `evidence.rs`. The window side grew with the run's progress poll and cancellation: `ui/window/search.rs` 813 → 868 and `ui/window/search_progress_execution.rs` 162 → 231 (the Replace All progress stage: start, poll, announce once, resolve). The facade `mod.rs` stays at 370 of 370. **G5 (Open and Replace in Editor, the application-wide journal; non-`#[cfg(test)]` lines by a brace-matching count, before and after on the same method):** `ui/search_panel/**` 15 files, 6,902 → 7,093 (`journal.rs` +81 for the application registry, refusal and supersession; `replace_execution.rs` +43 for the run's request; `policy.rs` +44 for `ReplaceRunIntent`, `editor_replace_prefill` and the template translator; `skipped_files.rs` +13, which now also holds `connect_replace_in_editor`, so the facade stays within its budget). The window side gains `crates/lushtext-ui/src/ui/window/replace_in_editor.rs` (142), a **called presentation surface** (no role, no ordered stage): it resolves a Skipped Files row's file and the run's request through the panel, opens the file at its first skipped line and prefills the in-tab bar, holding the prefill in the window's one `pending_editor_replace` slot while the tab loads; `ui/window/search.rs` is 882 by the same count (870 before G5). **Re-derived by `replace-all-confirm-disposal-lane` (2026-11-19), one brace-matching counter of non-`#[cfg(test)]` lines on both sides (`origin/main` 5b9abbb6 → the change's tree):** `ui/search_panel/*.rs` **15 files, 7,290 → 16 files, 7,672 (+382)**. The new file is `crates/lushtext-ui/src/ui/search_panel/replace_admission.rs` (203), the `admission` coordination role for the Replace All stage order, stage-order-qualified because `execution.rs` and `replace_execution.rs` already name the other two: a confirmed run whose undo reservation the disposal lane refuses is parked there (`ParkedReplaceRun`, a seam value object of the selection and its `ReplaceJournalFreshness`) with one `DisposalCapacityWakeup`, and resumes or ends through the window's `replace_run_resumed` callback. The rest: `policy.rs` +59 (`replace_admission_resume` and its facts), `replace_execution.rs` +58 (`replace_run_control`, `clear_previous_skip_report`, the deferred branch of Cancel, the selection's retirement, and the harness's raw-vector callback moved out of the facade), `journal.rs` +17 (`release_replace_transaction_on_dispose`), `accessibility.rs` +24 (the wait's description and tooltip), `imp.rs` +17, `evidence.rs` +6, `execution.rs` +4; the facade `mod.rs` 370 → 364 physical lines, within its budget after moving two registration functions to the modules they serve. The window side: `ui/window/search.rs` 892 → 995 (the guarded callback split into claim, admit-or-wait and start) and `ui/window/search_progress_execution.rs` 355 → 436 (the replace-wait stage order: announce once, a 1 s keepalive of the waiting text, retire it; and the close-during-run choice acted on once its dialog has closed). **Apply-stage review (2026-11-22), the same non-`#[cfg(test)]` counter on both sides of the apply commit (it reads 7,276 → 7,657 for the change's own delta above, +381):** `ui/search_panel/*.rs` 7,657 → 7,825 (+168): `replace_admission.rs` 202 → 265 (the admission attempt `try_admit_replace_run` moved in from the window, with `RefusedReplaceRun`, a seam value object that carries the run and the epoch read before its refused attempt and is the only way to park a run, and the explicit `AdmissionAttempt`), `journal.rs` 789 → 855 (the reservation credits every window's installed journal; the startup load stands down while the panel's transaction is claimed; admission retires every panel's pending or in-flight load), `policy.rs` +17 (`combined_undo_weight`), `replace_execution.rs` +11, `evidence.rs` +10 (`search_worker_running`), `imp.rs` +3, `test_policy.rs` +2, `execution.rs` −4; the facade `mod.rs` unchanged. The window side: `ui/window/search.rs` 994 → 1,018, whose module doc now names its stage-4 block (claim, admit or wait, start) as the one exception to its presentation-surface classification, and `ui/window/search_progress_execution.rs` 439 → 468 (the close question's waiting text). | `win.begin-search`, `Ctrl+Shift+F`, search entry changed, Replace All button, Undo button | `replace-all-confirm-disposal-lane` adds `replace_admission_resume` (`ReplaceAdmissionFacts` → `ReplaceAdmissionDecision`: resume, or abandon as `Cancelled` or `Superseded`), consumed by `replace_admission.rs`, so the pure-policy consumer count rises by one module inside the row. relocated to `crates/lushtext-ui/src/ui/search_panel/policy.rs`: slot 1 moved the two `model/` search policy modules named in the [Policy Module Census](#policy-module-census); slot 2b added the Replace All durable half's decisions (preview reservation and shrink-to weights, the saturating retained-byte cast, the undo-capacity admission plan, the journal generation predicate, `ReplaceApplyCounts`). Mutation parity proved for both, and slot 2b's move was out-of-scope-to-in-scope, so it *gained* 11 mutants with zero survivors. Domain `model/workspace/workspace_search.rs` stays | both halves migrated: slot 1 retired 8 inspection fns into `evidence.rs` and collapsed 5 configuration setters plus 6 override statics into `SearchPanelTestPolicy`; slot 2b added 10 evidence fields and needed no new inspection fn, no new override, and no new actuation seam. 5 actuation seams remain on the replace/undo transaction (`clear_undo_backup_for_test`, `reserve_undo_backup_generation_for_test`, `set_persisted_undo_backup_for_generation_for_test`, `begin_replace_transaction_for_test`, `finish_replace_transaction_for_test`) plus 2 accessibility probes, all deferred at programme level. Write-side seams in `services/search/content_search/replace/mod.rs` (split from `replace.rs` by `stream-replace-all` task 2.1) are classified under [Migrated Workflow Roles](#wfr-search-replace) | **3 seams reified** (the programme's primary unit; long signatures shortened remains 0 for this row, and no function in it has 6 or more non-receiver parameters, so neither the receiver-counted 88 nor the strict 43 signature figure applies here). exists: `WorkspaceSearchRequest` + `WorkspaceSearchStart` (search side), `ReplacePreviewTicket` + `ReplacePreviewFacts` (preview-freshness side). new: `UndoRestoreClaim` (the window's undo-restore claim seam, naming the transaction-busy and capacity-deferred refusals the panel must restore the affordance for) | exists: `SearchPanelEvidence` via `evidence()` (`replace-all-confirm-disposal-lane` adds `replace_admission_deferred`, projected as `content_search.replace_admission_deferred`, and extends the side-effect-freedom proof across defer, resume and cancel), extended by slot 2b with the apply transaction's own pending flag, all three generations, the preview capacity-retry state, the installed journal's entry count and retained weight, in-flight and cumulative journal disk-job counters, and the last apply's counts; automation `window.content_search` projects from it and slot 2b widened nothing | tier-2 (search/preview half), tier-3 (Replace All write half) — **both now covered** | 1 (search/preview half) + 2b (replace/undo half) | migrated |
| WFR-COMMAND-PALETTE | Command palette, file index, notes browse modes | **13 files, 4,016 production lines** in `ui/command_palette/**`, counting non-`#[cfg(test)]` lines only, re-derived by `drill-down-palette-categories` (2,568 at its base by the same method, so +1,448; the earlier 2,534 was the slot-2a count). That change added three **called presentation surfaces** (no role): `crates/lushtext-ui/src/ui/command_palette/category_model.rs` (the lazy `PaletteCategoryModel` of one ranked category, with the notes browser's retarget cache), `crates/lushtext-ui/src/ui/command_palette/category_view.rs` (entering and leaving the category view, its publish, title, notices and announcements, and the `PaletteEscape` entry points) and `crates/lushtext-ui/src/ui/command_palette/row_factory.rs` (the row factory both lists share), extracted so `imp.rs` stays near 900 lines; the category view is a **branch of the query stage order**, not a new one, and adds no coordination module: `query_execution` carries the category in the request and in the publish arbitration. Its pure decisions (the "More" wording, `category_row_limit` over the 8 MiB `PALETTE_CATEGORY_RETAINED_BYTES`, `next_category_row`, `page_activatable`, `leave_selection`, `backspace_leaves_category`) are in `policy.rs`, which now also **calls** the cross-cutting `crates/lushtext-model/src/budgets/list_budget.rs` (`rows_within`, `grouped_thousands`), making this row its **fourth** owning workflow beside `WFR-SEARCH-REPLACE`, `WFR-WORKSPACE-TREE` and `WFR-NOTES-BOOKMARKS`. The palette's note refresh now drives `WFR-NOTES-BOOKMARKS`'s sliced open-editor capture (`ui/window/notes/source_execution.rs`, `OpenEditorCaptureOwner`) as its second consumer. No `*_for_test` seam was added (the evidence surface gained the category fields). The workflow additionally **calls** `services/palette/**` (4,829 production lines once the `#[cfg(test)] mod tests;` file `services/palette/tests.rs` (1,223) is excluded), of which `notes.rs` (2,163) is shared with `WFR-NOTES-BOOKMARKS` (slot 5). **`scale-file-index` re-derivation (2026-11-15),** row-scoped, `#[cfg(test)]` modules and test-only files excluded, by one counter run on the base (`main` `72c039ef`) and on the branch: `ui/command_palette/**` 13 files, 4,372 → 4,401 production lines (+29: `MAX_CATEGORY_VIEW_ROWS`, `LARGE_INDEX_RETIREMENT_FILES` and the row cap in `category_row_limit`, all in `policy.rs`; `index_execution.rs` closes each batch with `finish_mutation_batch`); the called `services/palette/**` 5,415 → 7,794 production lines, the file index split from one `index.rs` (1,642 raw) into the role-free service modules `index/{mod,arena,paths,traversal,mutation,mutation/rename,mutation/storage}.rs` (3,758). The `test-utils`-only `index/reference.rs` (1,210, the per-file oracle), `index/owned.rs` (136) and `workspace_index_fixture.rs` (283) are excluded as test support, like `filesystem/fixture.rs`; `index/tests.rs` and `index_scale_tests.rs` are `#[cfg(test)]` files. Seam counts unchanged: no `*_for_test` was added (the parity constructor `FileIndex::rebuild_cancellable_with_limits` is a `test-utils` fixture constructor mirroring the oracle's), and the pure-policy consumer count is unchanged. The pre-migration cell read `16 files, 11,179 lines (ui 2,528 / model 754 / services 7,897)`; its `ui` subtotal pooled the retired ui/window/focus_indexing.rs (856), which the census attributed to this row but which stays window code, and its `services` subtotal pooled the whole palette service half with the notes row's share. Slot 4's amendment re-check completed the correction. **Slot 7b reassignment (its task 0.5c):** the cell previously said the window-side palette code *"stays window code"*, which was the half-truth that let it go unattributed. Two of this row's ordered stage orders — palette overlay control (**108** production lines) and the palette file-index build (**145**) — live in `crates/lushtext-ui/src/ui/window/palette_shell.rs`, renamed from the retired ui/window/focus_indexing.rs. It is a **called presentation surface** of this row, not a coordination role: the `admission`, `execution`, `retirement` roles for the index already exist at this row's canonical home, and this module is window-side target resolution they are reached from. Its `restore_saved_focus` is the read half of `saved_focus`, whose write half is `toggle_command_palette` in the same file, which is why it lives with the overlay rather than with the focus block it was extracted from `lighten-notes-browser-rows` (2026-11-12) adds no module to this row's role home: its rows' name and subtitle are the cross-cutting called presentation surface `crates/lushtext-ui/src/ui/row_text/mod.rs` (`LushtextRowText`, with `crates/lushtext-ui/src/ui/row_text/imp.rs`; no role, shared with `WFR-NOTES-BOOKMARKS`), and the category view's model gained a staged first publish (`crates/lushtext-ui/src/ui/list_growth.rs`, cross-cutting coordination, no role) and a sliced retirement of its rows after a leave (`crates/lushtext-ui/src/ui/list_retirement.rs`, cross-cutting coordination, no role), both shared with `WFR-NOTES-BOOKMARKS`; their pure halves (`staged_first_rows`, `next_growth`, `unheld_ranges`, `retirement_unit_cut`) are in the cross-cutting `crates/lushtext-model/src/budgets/list_budget.rs`. The evidence surface gained `category_rows_retiring`, `category_retirement_longest_turn_us` and `category_growing_rows`; `category_rows` now reports the ranking's full length during a growth. No `*_for_test` seam was added. | `win.toggle-command-palette` (`Ctrl+Shift+P`), palette mode dropdown and Tab cycling, sidebar file create/delete/rename and watcher reconciliation, `win.notes-show-notes` (the census cell said `Ctrl+P` / `Ctrl+K`; the real palette accelerator is `Ctrl+Shift+P` and `Ctrl+K` belongs to the recent-Open popover) | relocated to `crates/lushtext-ui/src/ui/command_palette/policy.rs` (queue admission byte/cap math, batch-kind selection and flush guard, mutation-generation arbitration and replay, retirement-cap classification, header-skipping navigation, presentation decisions); mutation coverage gained, not relocated — see [Migrated Workflow Roles](#wfr-command-palette). Domain `model/workspace/palette.rs` (17 consumers) stays Additionally **calls** the cross-cutting attention-refresh throttle `crates/lushtext-model/src/budgets/attention_refresh.rs`, whose other owning workflow is `WFR-WORKSPACE-TREE`; it is shared rather than relocated here because the rule counts owning workflows, and a forked copy of the interval could drift while both halves still read as correct. Its GTK half `crates/lushtext-ui/src/ui/window/attention_refresh.rs` is cross-cutting coordination carrying no role, in the shape `ui/window/editor_focus/` already uses, and sits outside every role home. | palette half migrated: 5 inspection fns retired into `evidence.rs`, 2 configuration setters plus 2 override statics collapsed into `CommandPaletteTestPolicy`; 3 process-global retirement counters retained as lifecycle probes (per-widget folding would change their meaning from "this process observed a last-owned at-cap retirement" to a count no test asks for); 3 actuation seams deferred. The pre-migration cell read `15/10/2/0 = 27 fns, 40 sites, 4 override statics`, which was row-scoped: `ui/command_palette/**` held 12 of those functions and 22 of the gate-attribute sites, and the other 15 live in `services/palette/**` and `ui/window/notes/**` shared with `WFR-NOTES-BOOKMARKS` (slot 5) | exists: `PaletteSearchCoordinator` generation identity + `is_current` (query seam; the convention accepts a coordinator that owns the generation as the seam value object). new: `FileIndexMutationTicket` + `FileIndexMutationFacts` + `arbitrate` (file-index mutation seam) | exists: `CommandPaletteEvidence` via `evidence()`; automation `window.command_palette` and both palette readiness blockers project from it | tier-2 | 2a | migrated |
| WFR-DOCUMENT-SAVE | Save, Save As, save formatting, durability | **5 files, 1,855 production lines** in `ui/editor_page/save/**`, counting non-`#[cfg(test)]` lines only: facade 223, admission 459, execution 555, policy 444 (915 total, of which 471 are the module's co-located unit tests), evidence 174. The workflow additionally **calls** the window-side invocations in `ui/window/dialogs.rs` and `ui/window/documents.rs` and the shared `services/editor_io/mod.rs` and `services/persistence/durable_write.rs` durable-write path, which it does not own; counting those three neighbours as files is how the pre-migration cell reached its total. That cell read `7 files, 6,672 lines (ui 2,132 / model 991 / services 3,549)` and was wrong in both directions: it counted the whole of `editor_io.rs` (3,035) and `durable_write.rs` (1,228), both shared with `WFR-DOCUMENT-LOAD` and every other write path, and it counted `load_save.rs` (1,795) whole although the save half was roughly a third of it. **Slot 7b (its task 0.5a)** classified `ui/window/dialogs.rs` rather than leaving it unattributed: it holds **five** ordered stage orders across **three** workflows, so it takes no single role name. Two are this row's — the Save As chooser plus `complete_save_as` (called presentation surface) and the save-changes/`save_editors_for_close` pipeline guarded by the close-save session identity (**coordination**). Its three previously unrecorded freshness/identity values are named in the module doc; two are already in sanctioned shapes (`CloseSafetyEditorFingerprint` + `close_discard_fingerprints_are_current` is Ticket + Facts + predicate; the close-save session identity is a coordinator generation identity, which the rule says *is* the seam value object) and are recorded rather than re-reified **C2 (`long-line-protected-view`, 2026-10-31) re-measured the files it touched**, lines before the `#[cfg(test)]` module: `ui/editor_page/save/execution.rs` 581 → 672 (+91: a protected source is written verbatim through `write_protected_source_async`, sharing `finish_accepted_save`), `services/editor_io/mod.rs` 1,641 → 1,669 (+28: `write_document_verbatim_to_path`), `ui/window/documents.rs` +5 (an unmodified protected document's Save is a no-op); no role moved. | `win.save`, `win.save-as`, `Ctrl+S`, close-with-changes dialog, autosave-on-close | relocated to `crates/lushtext-ui/src/ui/editor_page/save/policy.rs`: the former model/save_admission.rs (405 lines) moved with mutation parity proved, and the save half's remaining pure decisions were extracted from the GTK adapter into the same module — the queued-save staleness predicate and its `QueuedSaveTicket`/`QueuedSaveFacts` seam, the pending-load pre-emption derivation, the saved-text disposition (formatting acceptance plus the buffer mirror-back), the capture-mode naming, and the durable write classification. Those extractions are a coverage **gain from zero**, reported separately from the relocation's parity numbers. The chunked-capture *threshold* is **not** owned here: it belongs to cross-cutting `ui/buffer_snapshot.rs` (`WFR-BUFFER-SNAPSHOT`, slot 7) and duplicating it would fork a shared limit | migrated: 3 inspection fns retired into `evidence.rs` (`save_runtime::snapshot_for_test`, `transient_save_admission_snapshot_for_test`, `save_uses_chunked_snapshot_for_test`, `save_snapshot_inflight_for_test` — four call surfaces over three mechanisms), and **no** `*_for_test` inspection function remains on the save path. 3 actuation seams preserved on the editor side (`reset_transient_save_admission_for_test`, `pause_next_save_snapshot_for_test`, `resume_save_snapshot_for_test`) plus the 3 chooser-bound Save As seams in `ui/window/dialogs.rs`, all deferred at programme level. **1 new actuation seam, counted and justified**: `expire_close_save_session_for_test`, replacing an ungated `session.active_close_save_identity` write. 4 of the 5 ungated `imp()` write sites became real drives of the workflow. The pre-migration cell read `10/11/9/4 = 34 fns, 44 sites, 5 override statics`, which was **not** row-scoped: it pooled `services/editor_io/mod.rs` (6 load-side, 3 save-side, 1 shared), `services/persistence/durable_write.rs`, and `services/filesystem/write.rs` seams shared with `WFR-DOCUMENT-LOAD` (3b) and the fault-injection lane. Row-scoped, `load_save.rs` held 18 `*_for_test` functions of which 6 were save-side, and the retired save_runtime.rs held 2. The 5 save/load `test-utils` override statics live in `services/editor_io/mod.rs` and stay there, because the service owns the behavior they override | **done**: `QueuedSaveTicket` + `QueuedSaveFacts` + `queued_save_is_current`, constructed once at the workflow entry point and validated as a unit. exists: `SaveCompletionTicket` (completion seam), unchanged and distinct | exists: `SaveEvidence` via `save_evidence()`; the exported snapshot field `tabs[].saving` projects from it and is covered by the Evidence Projection Map drift gate. The `save` readiness blocker and the readiness aggregate read the same workflow-owned state through the facade's cheap `is_saving()` accessor rather than building a whole surface per editor per poll — identical by construction, since both read the one `save.inflight` cell. The exported D-Bus contract is unchanged | tier-3 — **now covered**. The durable write path, its `BeforeRename`/`AfterRename` classification, and the buffer-versus-disk agreement before the tab goes clean are all narrated by the facade and asserted from evidence | 3a | migrated |
| WFR-DOCUMENT-LOAD | Open document, reopen with encoding, recent documents | **Re-derived by `bound-post-open-settle` (C6, 2026-10-31): 8 files, 3,095 production lines** (non-`#[cfg(test)]` lines; `policy/kani_proofs.rs` excluded): facade 318, admission 700 (the planning join: the language glob guess and EditorConfig resolution run in the planning worker), execution 881 (formatting applied before the first insert, the overscroll set before a dense install, `V_SLICE`-paced slices from an idle below GtkTextView's validation idle, the deferred-attach request), retirement 217, policy 583 (settle stage, deferred-attach admission, the restyle range step, the highlight attach plan), evidence 244, test policy 65, and the new coordination `watch.rs` 87 (the settle watch: highlight and `upper` marks, the `G_PRIORITY_LOW` sentinel). The workflow also calls three new cross-cutting groups it does not own: `ui/editor_page/language_attach.rs` 368 and `ui/editor_page/restyle.rs` 298 (both shared with `WFR-BUFFER-REPLACEMENT` and the settings-driven restyles), `ui/language_catalog.rs` 143, plus `model/document/language_guess.rs` 118; `document_identity.rs` is 109. Seams unchanged (0 inspection, 7 actuation). Earlier figure follows. **Re-derived by `document-scale-policy`: 7 files, 2,510 production lines** (execution 771, was 757: the publish stage starts the document-scale session from the worker profile instead of writing `size_check`, and both install paths call `prepare_for_incoming_profile` before the first byte enters the buffer; the other six files are unchanged). Seams unchanged (`apply_loaded_content_for_test` now profiles its synthetic body instead of classifying a byte size; no declaration added). `LoadMetadata` carries the paragraph `profile` accumulated inside the existing decode-analysis pass (`services/editor_io/mod.rs`, called, not owned), and `FileLoadPlan` the byte-tier `DocumentScale`. The shared `ui/editor_page/document_identity.rs` is 103 production lines (was 111): `size_check()` retired, and identity republication reads `document_scale().syntax_enabled`. Earlier figure follows. **7 files, 2,496 production lines** in `ui/editor_page/load/**`, counting non-`#[cfg(test)]` lines only: facade 317, admission 660, execution 757, retirement 213, policy 278 (474 total, of which 196 are the module's co-located unit tests), evidence 206, test policy 65. **Re-derived by `fix-markdown-preview-stale-after-load`**: the previous cell read 2,375 with facade 253, admission 634, execution 720, and retirement 219, and was stale **before** that change, which measured the unchanged tree at 2,444 (facade 277, execution 745; admission and retirement had drifted to 660 and 213 without this row being touched). That change's own delta is +52: facade +40 (the content-republished fan-out, the `content_is_installing` predicate, and one narration line) and execution +12 (the two firing sites and the re-entrant callback helper both listener lists share). The workflow additionally **calls** the window-side invocations in `ui/window/documents.rs`, `ui/window/encoding/**`, `ui/window/recent_open.rs`, `ui/window/session_restore/`, and `ui/window/search.rs`, the shared `services/editor_io/mod.rs` read/decode path, and the two cross-cutting editor-page groups it left behind (`ui/editor_page/document_identity.rs` 111, of which 102 before `fix-markdown-preview-stale-after-load` made the identity hub fire the content republish and clear a language the new path no longer has; `ui/editor_page/restore_position.rs` 93), none of which it owns. The pre-migration cell read `10 files, 5,301 lines (ui 3,265 / model 661 / services 1,375)` and was wrong in both directions: the `ui` subtotal pooled window files this row only calls, and the `services` subtotal counted the whole of `editor_io.rs`, shared with `WFR-DOCUMENT-SAVE` and every other read/write path. Row-scoped, the workflow's own pre-migration `ui` code was the retired load_save.rs residual (1,212) plus the retired load_runtime.rs (423) = 1,635 **C2 (`long-line-protected-view`, 2026-10-31) re-measured the files it touched**, lines before the `#[cfg(test)]` module: `ui/editor_page/load/execution.rs` 774 → 826 (+52: the protected install entry before the first byte, the folded direct and chunked inserts, the source handed to Protected View at the terminal); no role moved, the facade is unchanged. Both changes merged on 2026-11-01; the C6 figures above were taken before the merge. **`sliced-protected-install` (C3, 2026-11-02) re-measured the files it touched**, non-`#[cfg(test)]` lines: `execution.rs` 1,029 → 1,060 (the install turn steps `ui::protected_fold::FoldedInstall` for a protected body; `delete_buffer_slice` consumes the editor's `BoundaryLedger` first), `policy.rs` 592 → 622 (`protected_install_is_sliced`, `install_slices_are_paced`, the hidden-tail exception in the paragraph-boundary contract), `evidence.rs` 244 → 271 (`LoadEvidence::protected`), `retirement.rs` 219 → 219 (one call site); 8 files, 3,183 production lines with the C6 cell's other files unchanged. The planner it calls is the GTK-free `model/document/protected_install.rs`, shared with `WFR-BUFFER-REPLACEMENT` and `WFR-LOCAL-HISTORY`, not counted here. **`chunked-highlight-attach` (C6b, 2026-11-04) re-measured the files it touched**, non-`#[cfg(test)]` lines: `execution.rs` 1,154 → 1,268 after the review round (the chunked highlighted install: the plan from `model::highlight_chunking::highlight_install_order`, the highlight cut, the chunk gate before each chunk with parking on the attach stage and one `G_PRIORITY_LOW + 1` wait), `policy.rs` 651 → 667 (`HighlightAttachPlan::AttachAfterFirstChunk`), `evidence.rs` 271 → 282 (`installation_highlight_chunked`), `retirement.rs` 224 → 229 (the language comes off before a cancelled clear), facade 335 → 346; no role moved, seams unchanged. It calls the GTK-free `model/document/highlight_chunking.rs` (189, shared with `WFR-BUFFER-REPLACEMENT`) and the cross-cutting `ui/editor_page/language_attach.rs` (368 → 629: the install's attach request derived from buffer ownership, waiters, the A84 coverage watch, the coverage/wait evidence and `decide_highlight_chunk`), neither owned here. | `win.open-file`, `win.open-recent`, `Ctrl+O`, `Ctrl+K`, sidebar row activation, session restore, reopen-with-encoding | **`bound-post-open-settle` added** `settle_stage` over `SettleFacts`, `deferred_attach_may_run`, the allocation-free `next_restyle_range` step over `ParagraphSpan`/`RestyleCursor`, `highlight_attach_plan` and `requires_chunked_install(bytes, chars, dense)`, Kani-proved in shard `core-post-open-settle` (`load/policy/kani_proofs.rs`) together with the slice-end decision in `model/document/buffer_replacement/kani_proofs.rs`. extracted into `crates/lushtext-ui/src/ui/editor_page/load/policy.rs`: the chunked-versus-direct install threshold, the clear-slice budget and the **paragraph-boundary** rule that keeps bounded installation linear, the install-phase and abort-disposition classification, the two freshness predicates and the `LoadRequestTicket` seam, the failure-state rule, and the user-cancellation publication rule. That is a coverage **gain from zero** (44 generated, 41 killed, 3 unviable, 0 missed), reported without any relocation parity because **`model/document/file_load.rs` stays in `model/`** — `services/editor_io/mod.rs` depends on it, so moving it under `ui/` would invert dependency direction. The install *boundary* arithmetic (`next_install_boundary`) is **not** owned here either: it is shared with `model/document/buffer_replacement.rs` (`WFR-BUFFER-REPLACEMENT`, slot 4) and duplicating it would fork a shared limit | migrated: **10 inspection surfaces retired** into `evidence.rs` (`load_runtime::snapshot_for_test`, `load_runtime::disposal_wakeup_armed_for_test`, `load_projection_suspended_for_test`, `transient_load_admission_snapshot_for_test`, `transient_load_disposal_wakeup_armed_for_test`, `load_installation_slice_count_for_test`, `load_installation_active_for_test`, `load_installation_weight_for_test`, `load_generation_for_test`, `load_cancel_token_for_test`), and **no** `*_for_test` inspection function remains on the load path. **2 configuration seams collapsed into 1** test-policy value in `load/test_policy.rs`, entirely behind `#[cfg(feature = "test-utils")]`, keeping both public setter names. **7 actuation seams preserved and 0 added**: `apply_load_result_for_test`, `apply_reload_error_for_test`, `apply_loaded_content_for_test`, `reset_transient_load_admission_for_test`, and the 3 chooser-bound seams in `ui/window/dialogs.rs`; the retired `load_runtime::reset_for_test` was folded into the editor-page seam rather than kept as a second surface, so the count fell from 8 to 7. The 6 load-side `test-utils` overrides in `services/editor_io/mod.rs` stay there, because the service owns the behavior they change. The pre-migration cell read `23/7/3/1 = 34 fns, 55 sites, 3 override statics`, which was **not** row-scoped: it pooled service seams shared with `WFR-DOCUMENT-SAVE` (3a) and `WFR-DRAFT-RECOVERY` (slot 4) | **done**: `LoadRequestTicket` + `load_request_is_current`, constructed once at the workflow entry point and validated as a unit. The deliberately weaker `installation_is_current` stays separate, because an installation must re-read the live token rather than assert its dispatch-time identity | **`bound-post-open-settle` extended `LoadEvidence`** with `settle_stage`, `language_attach`, `formatting_applied_before_insert` and `restyle`; `tabs[].settle_stage` and `tabs[].settled` project from it (Evidence Projection Map row), and the `document-settled` readiness predicate and `document-settle` blocker read the same stage. **`LoadEvidence` via `load_evidence()`**, folding in the pre-convention typed `FileLoadAdmissionSnapshot` rather than leaving a second path. The exported snapshot field `tabs[].load_state` projects from it and is covered by the Evidence Projection Map drift gate; the `file-load` readiness blocker and its six predicates read the same `load_state` cell through the cheap lifecycle accessor rather than building a whole surface per tab per poll — identical by construction. Every other field is internal. `OpenPopoverRowLayoutSnapshot` is **removed from this cell**: it describes recent-document popover row layout, not load state, and its hosting files were an outright census gap — see [The recent-documents surface census gap](#the-recent-documents-surface-census-gap) | tier-3 — **now covered**. The bounded install state machine, its paragraph-boundary contract, the publish-refused-as-stale verdict, and the cancelled-clear path are all narrated by the facade and asserted from evidence | 3b | migrated |
| WFR-DRAFT-RECOVERY | Draft autosave, crash recovery, orphan cleanup | **`apply-verification-altitude-redesigns` (G3, 2026-11-18): +92 production lines on top of G5, same counter**: `policy` 412 → 437 (`unrestored_copy_retry_delay_ticks` and `UNRESTORED_COPY_MAX_RETRY_TICKS`), `journal` 871 → 893 (`retry_unrestored_copies` attempts only the due entries; a failed attempt records its due tick), `evidence` 217 → 243 (three fields, every `Ref` dropped before the literal), `autosave_execution` 988 → 1001 (`periodic_autosave_tick`, the only caller of the retry; the timer and `autosave_tick_for_test` drive it), facade 340 → 346 (the A1/A2 resumption points). The drafts state in `ui/window/imp.rs` gains `autosave_timer_ticks` and a due tick per retry entry (+7). No operation moved. **`apply-verification-altitude-redesigns` (G5, 2026-11-18): +137 production lines, same-method delta (non-`#[cfg(test)]` lines of each file before and after)**: `autosave_execution` 939 → 988 (the registration step stages each candidate as writable or needing registration, in collection order, and `finish_registration` partitions them through `journal_core::may_write_after_registration`; both pipelines take `WritableDraftCandidate` and split it once, so the two "not registered" branches are gone), `seams` 234 → 297 (`WritableDraftCandidate`, `DirtyDraftCandidate::into_writable` and its generic check `claim_token`), `test_policy` 181 → 198 and the facade 332 → 340 (a fourth fault, a registration commit that fails). No operation moved. Earlier figure follows. **`restore-main-ci` (2026-11-14): +28 production lines, same-method delta (`git diff --numstat`, no `#[cfg(test)]` line changed)**: `autosave_execution` +23 (the one draft-owed operation `note_draft_owed`: mark draft-dirty, which advances the dirty generation, then the first-dirty schedule or mark a running pass pending; called by the buffer `changed` and `modified-changed` handlers in `ui/window/documents.rs`, the local-history Restore and Undo Restore terminals, and the set-aside open), `restore_execution` +5 net (the set-aside open routes through it and through `reproject_modified_indicator`; startup `finish_applied_draft` gets the bullet only, its draft already holds the body). No operation moved, no seam added (`*_for_test` count unchanged). Earlier figure follows. **Re-derived by `verify-multi-window-draft-journal` (2026-09-25): 11 files, 4,453 production lines** in `ui/window/drafts/**`, counting non-`#[cfg(test)]` lines only: autosave_execution 916, journal 855, admission 597, restore_execution 438, policy 400, facade 330, cleanup_journal 239, seams 224, evidence 217, test_policy 181, retirement 56. The previous figures (3,941, reproduced exactly at `HEAD` by the same counter) read admission 211, autosave_execution 893, journal 790, restore_execution 431, cleanup_journal 221, facade 317. That change's delta is +512, after its simplification pass (which folded the commit's tombstone filter into the one `adopt_draft_manifest` the mirror uses, gathered the three peer loops behind one `journal_peers`, and replaced the per-site lane pre-checks with one `journal_mutation_busy` predicate): admission +386 (the application-wide `ProcessDraftJournal` coordinator — the one journal lane every window's registration, body-write pass, deletion, and cleanup pass takes, draft-id claims, once-per-application startup restore and cleanup ownership, manifest mirroring into every window, and session-save ordering — which extends the existing `admission` coordination module rather than adding a sibling, because admitting a window to the journal lane *is* admission), journal +65 (`adopt_draft_manifest`, shared by the window's own commit and every mirrored one, `adopt_peer_draft_records`, `report_draft_claim_hold`, the mirrored commit/authority/additive-registration paths, and the lane in `drive_pending_draft_mutations` and the synchronous close flush), autosave_execution +23 (the lane in the tick, the first-dirty admission, and the close flush; the claim backstop in candidate collection), cleanup_journal +18 (the lane, cleanup ownership, inspection against the persisted manifest, mirrored removals), facade +13 (the coordinator role-table entry, the cross-window wakeup resumption point, and two shared-state rows), and restore_execution +7 (the claim backstop on open). No module added, moved, or re-roled; the evidence surface is unchanged, and the per-window `mutation_inflight` / `orphan_cleanup_inflight` flags stay as projections of the lane. The service side gained `draft_service::inspect_orphan_cleanup_against_persisted` and four pure decisions in `services/persistence/draft_service/journal_core.rs` (`journal_lane_admission`, `draft_open_decision`, `window_may_journal_draft`, `startup_restore`), outside this row's role home. **Earlier: 11 files, 3,940 production lines** in `ui/window/drafts/**`, counting non-`#[cfg(test)]` lines only: autosave_execution 892, journal 790, restore_execution 431, policy 400 (of 829; 429 are the module's co-located unit tests), facade 317, seams 224, cleanup_journal 221, evidence 217, admission 211, test_policy 181, retirement 56. **`bound-draft-set-aside-retention` (2026-09-24)** adds one production line to autosave_execution (the tick calls `evaluate_preserved_drafts_if_placed`, so autosave_execution reads 893 and the row 3,941; no module added, moved, or re-roled, so no re-derivation) and makes the workflow additionally **call** the cross-cutting, role-less `crates/lushtext-ui/src/ui/window/set_aside_review.rs` (the soft-bound review notice, also reached from `WFR-SESSION-RESTORE`'s terminal) and, through the set-aside owner, the new GTK-free, Kani-checked `services/persistence/draft_service/set_aside_retention.rs` (bound, notice, and bulk-deletion plan); `journal_core.rs` gained `set_aside_name_step` (only a byte-identical copy counts as kept, the E1 fix). None of them lives in this row's role home. **Re-derived again by the same change's simplification pass**, which brought `journal.rs` back under the roughly-1,000-line target by moving stage order C (orphan cleanup: `schedule_orphan_cleanup`, `run_orphan_cleanup_pass`, `finish_orphan_cleanup_pass`, `arm_orphan_cleanup_follow_up`, and its two actuation seams) whole into the stage-order-qualified `cleanup_journal.rs` — still `journal` coordination, because cleanup maintains this record under its lock and authority — and routed both deletion loops through `journal_core::run_deletion` and both window ownership views through `BodyFacts::from_window_view`; the facade gained its role-table line and `mod` declaration (+2). The figures below, from before that pass, read journal 1,020 and facade 315 over 10 files and 3,947 lines. **Re-derived by `consolidate-formal-verification-on-kani`** from the tree (the same counter reproduces the previous cell exactly at `HEAD`): the previous cell read 3,739 (journal 876, autosave_execution 861, policy 421, restore_execution 387, facade 313, seams 221, evidence 212). That change's delta is +208: journal +144 (`draft_body_write_decision`, `dispose_unapplied_restore`, the single manifest command that now also runs the insert-only commit under one lock hold, and the unrestored-copy retry that keeps the restore hold while a set-aside copy fails), autosave_execution +31 (threading the `RegisteredDraft` token from registration to the body write, and the tick's copy retry), restore_execution +44 (the six unapplied-restore sites routed through one disposition, plus `open_set_aside_draft` for the Data page), evidence +5 (`unrestored_copy_retries`), seams +3 (`DirtyDraftCandidate.registered`), facade +2, and policy −21 (the two write-ahead registration predicates **moved** to the service-level journal core, no copy kept; the failed-copy status text added). `journal.rs` then sat just over the roughly-1,000-line production target; the simplification pass above resolved that. The workflow now also **calls** the GTK-free journal decision core `services/persistence/draft_service/journal_core.rs` (490 production lines, including `run_deletion` and `BodyFacts::from_window_view`) and the set-aside owner `services/persistence/draft_service/set_aside.rs` (277, its bounded read now shared with `read_draft_path_bounded`), which `draft_service` drives too and which therefore live under `services/`, not in this row's role home; they are not counted above. **Earlier re-derived by `formal-verification-phase-0`**, after its simplification pass moved the registration-outcome handling, the restore-hold counter, and the manifest-entry lookups into named journal operations (`apply_draft_registration`, `hold_draft_restore` / `release_draft_restore` / `draft_restore_is_pending`, `draft_manifest_entry` / `draft_manifest_entry_is_current`) instead of repeating them in autosave_execution, admission, and restore_execution: the previous cell read 3,153 (autosave_execution 738, journal 588, policy 341, restore_execution 341, facade 289, seams 208, evidence 201, admission 210); the +586 is that change's write-ahead registration stage (`register_new_draft_ids_then` in autosave_execution, plus the synchronous close-flush registration in journal), the preserve-then-retire stale command and the `PendingPreservation` seam, the pending-restore autosave hold (`restore_pending_ids`) and `preserve_unrestored_draft` for recovery bodies that were never applied (edited before restore, oversized, unreadable, or a cancelled install) found by that change's data-safety audit, two registration predicates plus the stale-draft alert and status wording in policy, the destination-aware stale alert in restore_execution, one new stage and two new resumption points in the facade, and two evidence fields (`stale_preservations_pending`, `restore_held_draft_ids`). The workflow additionally **calls** `services/persistence/draft_service.rs` and its `draft_service/` submodule, `services/persistence/recovery_metadata/`, and `WFR-SESSION-RESTORE`'s `collect_session`, none of which it owns. The pre-migration cell read `6 files, 8,930 lines (ui 2,578 / model 442 / services 5,910)` and was wrong by a wide margin in one direction: its `services` subtotal was almost entirely `services/persistence/draft_service.rs`, most of which is co-located tests, and it counted `model/persistence/draft.rs` whole. **Slot 7b (its task 0.5a)**: two of `ui/window/dialogs.rs`'s five stage orders are this row's — the discard-changes dialog with `clear_close_discard_drafts` (called presentation surface) and **async close safety** (coordination), which fingerprints discarded editor identity, content generation, modified state, and path at confirmation and rechecks freshness before anything is destroyed **`bound-window-construction-dispatch` (2026-10-15):** `ui/window/dialogs.rs` +8 production lines (the last window's confirmed close flushes the settings writer synchronously before `destroy()`; a non-last window's close does not). **C2 (`long-line-protected-view`, 2026-10-31) re-measured the files it touched**, lines before the `#[cfg(test)]` module: `ui/window/drafts/seams.rs` 230 → 234 (+4: `GuardedDraftRestoreResolution::Restore` and `GuardedPreloadedDraftRestore::Content` box the body's `DocumentProfile`); `admission.rs` and `restore_execution.rs` changed only call sites (net 0). | first-dirty autosave timer, the always-running 5 s tick, startup recovery scan, restored-draft inline alert with `Discard...` / `Save...`, the stale-draft inline alert naming where the edits were kept and offering `Show in Local History`, close-time flush (sync and async), draft delete, and deferred orphan cleanup | **G3 (2026-11-18): +1 pure policy**, `unrestored_copy_retry_delay_ticks` (doubling from one periodic tick, capped by `UNRESTORED_COPY_MAX_RETRY_TICKS` = 12, one minute; the exponent guard of `orphan_cleanup_follow_up`), consumed once, by the failed-copy completion in `journal.rs`; unit tests pin the doubling, the cap, saturation at `u32::MAX` and the 1, 3, 7, 15, 27, 39 schedule. **extracted into `crates/lushtext-ui/src/ui/window/drafts/policy.rs`**: candidate eligibility including the `installation_incomplete` **data-safety guard**, autosave admission (mark-pending rather than queue), the post-snapshot freshness predicate, pipeline failure accounting and its user-facing message, orphan-cleanup continuation with its exponential backoff and cap, the grouped cleanup failure message, the stale-draft alert wording (`stale_draft_alert_body`) added by `formal-verification-phase-0` as a gain from zero (its two write-ahead registration predicates, `draft_requires_registration` and `candidate_may_write_after_registration`, **moved** in `consolidate-formal-verification-on-kani` to the Kani-checked service-level journal core `services/persistence/draft_service/journal_core.rs` as `registration_required` and `may_write_after_registration`, alongside body ownership, the body-write decision, deletion order, startup stale retirement, the unapplied-restore disposition, orphan-cleanup eligibility, and commit authority — a relocation out of this row, because `draft_service` must drive the same decisions and a service cannot depend on `ui/`), and the `DraftMutationOrder` epoch allocator relocated whole from the retired draft-ordering module with its co-located tests. That is a **gain from zero** for the extracted decisions plus a **relocation** for the ordering allocator, reported separately. `model/persistence/draft.rs` **stays in `model/`** as domain: re-derived as owning workflows its consumer count is **2** (`WFR-DRAFT-RECOVERY`, `WFR-SESSION-RESTORE`), and `services/persistence/draft_service.rs` depends on it | **G5 (2026-11-18):** the one test-policy value gains a fourth fault, a registration commit that fails (`fail_next_draft_mutations_for_test`'s `registration` argument), so the count stays 1 and no `*_for_test` declaration is added. migrated: **7 inspection fns retired** into `evidence.rs` (`draft_autosave_inflight_for_test`, `draft_pipeline_max_retained_bodies_for_test`, `orphan_cleanup_runtime_snapshot_for_test`, `lazy_draft_restore_inflight_for_test`, `draft_restore_inflight_for_test`, `draft_mutation_inflight_for_test`, `draft_delete_tombstoned_for_test`), and no `*_for_test` inspection function remains. The keyed tombstone question became `draft_delete_is_tombstoned(&str)`, a named workflow question rather than a per-field getter, because a field cannot take an argument. **10 configuration seams plus 9 delay/fail hooks collapsed into 1** test-policy value in `drafts/test_policy.rs`, entirely behind `#[cfg(feature = "test-utils")]`, keeping every public setter name — the slot's largest configuration population. **4 actuation seams preserved and 0 added** (`autosave_tick_for_test`, `schedule_orphan_cleanup_for_test`, `dispose_orphan_cleanup_for_test`, plus `set_next_draft_body_disposal_probe_for_test` as a probe). The 6 load-side `test-utils` overrides in `services/editor_io/mod.rs` are **shared** with save and load and stay in the service. The pre-migration cell read `7/18/3/0 = 28 fns, 53 sites, 14 override statics`, which counted 10 always-compiled private worker helpers as caller-visible seams; row-scoped and caller-visible it was 18 | **Re-derived by `apply-verification-altitude-redesigns` (G5, 2026-11-18): the candidate seam is now a typestate pair.** `DirtyDraftCandidate` carries no token; `WritableDraftCandidate` holds the candidate and its `RegisteredDraft`, has private fields, and exists only through `DirtyDraftCandidate::into_writable`, which refuses a token for another id and hands both values back. The autosave and asynchronous close pipelines take only `WritableDraftCandidate`, so an unregistered candidate cannot reach a body write by type rather than by a run-time branch. The pair still crosses the same boundaries (collection, registration, snapshot, worker write) and still feeds `DirtyDraftCompletion` / `AcceptedDraft`; the synchronous close flush in `journal.rs` keeps its local `Option<RegisteredDraft>` (no stage boundary there). Earlier audit follows. **re-audited**: `DraftRestoreTicket` + `DraftRestoreFacts` + `draft_restore_is_current` (the Ticket/Facts/predicate shape, validated when the worker returns **and again** inside the replacement terminal), `DraftMutationIntent` (main-thread intent assigned before any document-sized work, with **epoch equality** rather than ordering so wraparound stays correct), and the pipeline's `DirtyDraftCandidate` / `DirtyDraftCompletion` / `AcceptedDraft` triple, gathered in `drafts/seams.rs`. `DraftCleanupContinuation` is **reclassified**: it is the journal's manifest offset, not a separate seam value object. No `#[expect(clippy::too_many_arguments)]` introduced; the workspace count holds at 1 | **G3 (2026-11-18):** `DraftEvidence` gains `unrestored_copy_failures` and `unrestored_copy_next_due_ticks` (each sorted by draft id; an attempt in flight is not listed) and `autosave_timer_ticks`, read with the retry map's `Ref` dropped before the struct literal; it is no longer `Copy`. The two driven proofs (`test_draft_evidence_reads_stay_side_effect_free_across_draft_mutation`, `test_draft_evidence_reads_survive_widget_disposal`) stay green, and the backoff cadence, the non-timer passes and the release after a backed-off success are asserted from these fields. **`DraftEvidence` via `draft_evidence()`**, folding in `OrphanCleanupRuntimeSnapshot` so no second typed path remains. It makes the durable path observable: manifest entry count and authority, the mutation lane's ownership, tombstone and pending-delete counts, autosave in-flight and pending state, stale drafts awaiting preserve-then-retire (`stale_preservations_pending`), draft ids autosave holds off while their restore is pending (`restore_held_draft_ids`), unrestored bodies whose set-aside copy failed and is retried each tick (`unrestored_copy_retries`, added by `consolidate-formal-verification-on-kani`), retained body weight **and its high-water mark**, cleanup worker counts and continuation offset, and the readiness verdict. The manifest is read as a **count, never cloned**. The `draft-autosave` readiness blocker reads the same six cells through the facade's cheap accessor, identical by construction because both call `policy::draft_workflow_blocks_readiness`. `tabs[].draft_present` is **not** re-sourced: it is a per-tab document-identity fact read through the editor page's existing `draft_id()` operation, while this surface is window-level — recorded rather than fabricated as a projection, which is why the drift gate did **not** need a third `tabs` surface | tier-3 — **now covered**. The autosave admission guard that protects a good draft from a partially installed buffer, the one-body-at-a-time pipeline, the delete ordering that keeps the manifest a durable retry marker until the body is gone, and the orphan-cleanup inode/guard/recheck contract are all narrated by the facade and asserted from evidence | 4 | migrated |
| WFR-SESSION-RESTORE | Session persistence and bounded restore | **`verify-multi-window-draft-journal` (2026-09-25)** adds 40 production lines to journal (430 → 470; the row reads 1,800): every session save and every draft reconciliation collect **every window's** tabs in creation order (`process_session`), the "descriptors pending" merge guard asks every window, and `save_ordered` receives an application-wide generation from the draft journal coordinator instead of each window's unrelated debounce counter; the startup read now runs in only the first window of the application to reach its startup data flow. No module added, moved, or re-roled. **Earlier: 6 files, 1,758 production lines** in `ui/window/session_restore/**`, counting non-`#[cfg(test)]` lines only: policy 553 (of 1,172; 619 are the module's co-located unit tests), journal 406, admission 279, evidence 200, facade 165, execution 155. **`bound-draft-set-aside-retention` (2026-09-24)** adds two production lines to admission (both terminals, the empty-session one and `finish_session_restore`, call `evaluate_preserved_drafts_after_startup`, so admission reads 281 and the row 1,760; no module added, moved, or re-roled) and makes the workflow **call** the cross-cutting, role-less `crates/lushtext-ui/src/ui/window/set_aside_review.rs`, shared with `WFR-DRAFT-RECOVERY`. The workflow additionally **calls** `services/persistence/session_service.rs`, `services/persistence/draft_service.rs`, and `services/persistence/recovery_metadata/`, and reads `ui/window/startup_data.rs`'s completion flag, none of which it owns. The pre-migration cell read `5 files, 2,599 lines (ui 1,962 / model 300 / services 337)` and pooled `model/persistence/session.rs` plus a partial services subtotal **`first-frame-window-shell` (C4b, 2026-10-28), re-derived with the same tool:** journal 470 → 482 (+12): the startup read's completion defers the restore through the window-composition workflow's `after_activation_opens` while CLI opens are queued, and drops it if a newer startup read replaced it; the facade narrates it as an eighth inversion (165 → 171). admission 281 → 287 (+6): a restore of an empty session saves the tabs a CLI open added while the startup read suppressed session saves (found by the crash-recovery smoke). Every other module unchanged (evidence 200, execution 155, policy 1,172 / 553). **C2 (`long-line-protected-view`, 2026-10-31): unchanged** — no file of this row changed; a restored tab reaches Protected View through `WFR-DOCUMENT-LOAD` and `WFR-DRAFT-RECOVERY`. **`investigate-first-keys-without-frames` (2026-11-02):** admission 287 → 294 (+7): the restore's terminal hands the selected document the keyboard when the restore created a page in this window, through the cross-cutting, role-less `crates/lushtext-ui/src/ui/window/editor_focus/mod.rs` and its pure half `crates/lushtext-ui/src/ui/window/editor_focus/policy.rs`, shared with `WFR-WINDOW-COMPOSITION`; no module added, moved, or re-roled. **Re-derived by `sliced-protected-install` (C3, 2026-11-02) after merging `main` cdfff201, lines before each file's `#[cfg(test)]` module: 6 files, 1,855 production lines**, unchanged by C3 (admission 294, journal 482, policy 553 of 1,172, evidence 200, facade 171, execution 155); the row's last total, 1,800, predates C4b's and this change's additions, which the per-file figures above already carried. | app startup (through `ui/window/startup_data.rs`'s gate, which this row does **not** own), window close, tab mutation persistence | **extracted into `crates/lushtext-ui/src/ui/window/session_restore/policy.rs`**, in two parts reported separately. **Relocated**: the bounded-turn admission policy (`SessionRestorePolicy`, its permits, its turn planner, its terminal accounting), which was already explicit policy and merely mislocated in a GTK adapter file. **Gained from zero**: the journal's pure half, previously inline in the adapter — session-tab identity, the close-time merge that preserves not-yet-admitted descriptors, the startup preload-graph fit to its disposal reservation, and the recovery-diagnostic summary. `model/persistence/session.rs` **stays in `model/`**: its census cell said 8 consumers, but re-derived as owning workflows it is **1**, and `services/persistence/session_service.rs` depends on it, so relocating under `ui/` would invert dependency direction — the 3b `model/document/file_load.rs` precedent | migrated: **2 inspection fns retired** into `evidence.rs` (`session_restore_runtime_snapshot_for_test`, `startup_session_descriptors_pending_for_test`), and no `*_for_test` inspection function remains. **0 configuration seams** — this workflow has none. **2 actuation seams preserved and 0 added** (`restore_session_for_test`, `cancel_session_restore_for_test`), both driving startup and cancellation paths no headless test can otherwise reach. The pre-migration cell read `2/0/2/0 = 4 fns, 5 sites`, which was **correct and row-scoped** | **re-audited**: `SessionRestorePlanPermit` (generation-bound planning ownership, crossing plan -> mount -> load terminal -> release) and `SessionRestoreAdmission` (one admitted descriptor with its permit, built by the planner and consumed by the mounter). Both qualify; neither is renamed across a seam | **`SessionRestoreEvidence` via `session_restore_evidence()`** — a **new window-level surface**. The pre-migration type of the same name was the *policy's internal counters*, not a workflow surface; it is renamed `SessionRestoreTurnMetrics` and the new surface projects it, folding in `SessionRestoreRuntimeSnapshot` so no second typed path remains. `session.save_failed` and the shared `close_safety_*` flags are now surface fields, so the widget tests' 15 `imp().session` reads are gone. The `session-restore` readiness blocker reads the same `restoring` cell through the facade's cheap `session_restore_in_progress()` accessor — identical by construction. The exported D-Bus contract is unchanged | tier-3 — **now covered**. The bounded-turn admission, the exactly-once planning-terminal accounting, the close-time merge that protects unreached descriptors, and the user-first selection settle are all narrated by the facade and asserted from evidence | 4 | migrated |
| WFR-LOCAL-HISTORY | Local history capture, preview, restore | **`restore-main-ci` (2026-11-14): `restore_execution` +9 production lines** (same-method delta): the Restore and Undo Restore `Complete` arms call `reproject_modified_indicator` and the draft workflow's `note_draft_owed`, because the bounded replacement suspended the handlers that project both. No operation moved, no seam added. Earlier figure follows. **Re-derived by `document-scale-policy`: 8 files, 3,072 production lines**: 2,341 in `ui/window/local_history/**` (preview_execution 968, restore_execution 349, policy 339 of 740, journal 239, facade 215, evidence 171, test_policy 60) plus **731** in the called capture surface `ui/editor_page/local_history.rs`. The preview worker profiles each loaded snapshot (`GuardedLocalHistoryPreviewLoadOutcome::Loaded` carries a `DocumentProfile`, kept as `loaded_profile`), and a restore hands it to the bounded replacement; the undo body needs none, because it was this session's own buffer content and the session floor already covers it. Availability is `local_history_service::availability_for_scale` over `DocumentScale` byte tiers (unchanged 10/50 MB values). Seams unchanged. Earlier figure follows. **8 files, 3,009 production lines**: 2,302 in the canonical role home `ui/window/local_history/**` (preview_execution 959, restore_execution 340, policy 319 of 650 with 331 co-located unit tests — re-measured by `extend-kani-to-pure-policies` design D10, lines before the `#[cfg(test)]` module: 327 of 657 before, 339 of 732 after, `format_bytes` now integer tenths and the module forbids the whole-pixel lint pair — journal 238, facade 215, evidence 171, test_policy 60) plus **707** in the called capture surface `ui/editor_page/local_history.rs`. The workflow additionally **calls** `services/persistence/local_history_service.rs` (shared with migrated `WFR-DOCUMENT-SAVE`) and `services/persistence/recovery_metadata/`, neither of which it owns; counting the first whole is how the pre-migration cell reached `4 files, 5,536 lines (ui 2,586 / model 173 / services 2,777)` **C2 (`long-line-protected-view`, 2026-10-31) re-measured the files it touched**, lines before the `#[cfg(test)]` module: `ui/editor_page/local_history.rs` 731 → 748 (+17: the loaded-content seed takes an `Option`, a protected restored draft is kept as the source, the undo body carries its profile), `ui/window/local_history/restore_execution.rs` 351 → 357 (+6: the safety worker profiles the undo body); no role moved. **`sliced-protected-install` (C3, 2026-11-02), re-derived after merging `main` cdfff201 and the PR #77 review fixes**, lines before each file's `#[cfg(test)]` module, against `main`: **8 files, 3,400 production lines** (was 3,252 on `main`): 2,589 in `ui/window/local_history/**` (preview_execution 1,072 → 1,198: the preview installs a protected snapshot through `FoldedInstall` via `folded_text::install_slice`, empties a large preview buffer in bounded turns that follow the boundary ledger (`clear_preview_buffer`, `clear_preview_turn`, one idle at a time, an install waiting for it), and fails closed on `InstallSlice::Broken`; evidence 171 → 187: `LocalHistoryPreviewInstallEvidence` gains `clear_turns`, `largest_clear_turn`, `longest_clear_turn_us`, `broken_installs`; journal 241, facade 215, policy 335 of 735, restore_execution 353, test_policy 60, unchanged) plus **811** (was 805) in the called capture surface `ui/editor_page/local_history.rs` (periodic capture waits while `draft_capture_blocked()`: a replacement or installation owns the buffer; availability counts `document_char_count`, which excludes the stand-in terminator). No role moved; seams unchanged. **Persistence hardening (Waves 1–3)**: `services/persistence/local_history_service/` splits `relink.rs` (`local_history_lock` guarded) and pairs with the shared called presentation surface `ui/preferences/orphan_relink.rs` for `Orphaned History & Notes` relink/deletion; snapshots deduplicate by `(Bytes, ContentSha256)` and SHA-256 `SidecarId` lineages (`model/persistence/local_history.rs`, shard `core-persistence-policies`). | `win.show-local-history`, the editor context menu, **the sidebar context menu** (an entry point the census cell omitted entirely), the command palette, baseline capture on first edit, the periodic capture timer, the restore and undo-restore actions, post-rename and `Move to Folder…` lineage migration, `Preferences > Data > Orphaned History & Notes` relink/deletion, and **a Save-origin capture driven by migrated `WFR-DOCUMENT-SAVE`** | **extracted into `crates/lushtext-ui/src/ui/window/local_history/policy.rs`** — the workflow's one policy module, even though its capture half lives in another directory. Viewer geometry and its clamps, which snapshots the user is shown (the legacy-empty-baseline rule and its deliberately conservative two-and-two threshold), the preview install plan and its completion predicate, both capture freshness tickets with their predicates, the periodic reschedule rule, and row presentation. That is a coverage **gain from zero**. `model/persistence/local_history.rs` **stays in `model/`** as domain: re-derived as owning workflows its consumer count is **2** (`WFR-LOCAL-HISTORY`, `WFR-DOCUMENT-SAVE`), and `services/persistence/local_history_service.rs` depends on it | migrated: **8 inspection fns retired** into `evidence.rs` across **both** directories (`local_history_preview_install_snapshot_for_test`, `local_history_baseline_candidate_present_for_test`, `local_history_baseline_retry_pending_for_test`, `local_history_automatic_capture_inflight_for_test`, `local_history_periodic_snapshot_inflight_for_test`, `local_history_periodic_timer_pending_for_test`, `has_local_history_restore_undo_for_test`, and the `local_history_preview_install_delay_for_test` reader), and no `*_for_test` inspection function remains. **4 configuration seams collapsed into 1** test-policy value in `local_history/test_policy.rs`, entirely behind `#[cfg(feature = "test-utils")]`, keeping every public setter name; the re-exported `set_local_history_preview_read_delay_for_test` **stays in `services/persistence/local_history_service.rs`**, which owns the behavior it changes — the `editor_io` precedent. **4 actuation seams preserved and 0 added**. The pre-migration cell read `9/11/4/0 = 24 fns, 33 sites, 4 override statics`, which pooled the service's own seams | **re-audited**: `BaselineCaptureTicket` + `BaselineCaptureFacts` and `PeriodicCaptureTicket` + `PeriodicCaptureFacts` (both Ticket/Facts/predicate, now in the canonical `policy.rs` so the capture surface **calls** them rather than defining its own), and `LocalHistoryReplacementTicket` (the `is_current(&editor)` variant, whose handoff to `BufferReplacementTicket` is a named operation on the migrated replacement facade, not a reach into its state) | **`LocalHistoryEvidence` via `local_history_evidence()`**, folding in **both** pre-convention typed observations (`LocalHistoryPreviewCoordinatorSnapshot`, `LocalHistoryPreviewInstallSnapshot`) so no second typed path remains. **One surface for a workflow spanning two directories.** The exported `local_history` snapshot object projects from it and is covered by the Evidence Projection Map drift gate, which slot 4 extended to register this third projecting surface and then **proved rejects a real rename**. The exported D-Bus contract is unchanged | tier-3 — **now covered**. The safety-snapshot ordering that makes a restore non-destructive, the bounded preview install, and both capture freshness contracts are narrated by the facade and asserted from evidence | 4 | migrated |
| WFR-BUFFER-REPLACEMENT | Bounded buffer install and clear slices | **Re-derived by `idiomatic-rust-state-machines-and-c-ism-removal`: 5 files, 2,385 production lines** in `ui/editor_page/buffer_replacement/**` (non-`#[cfg(test)]` lines before trailing test modules): facade 198, admission 389 (of 440; Change 4 Batch A split `BufferReplacementState`, `ReplacementSlot`, callbacks, and entry/disposal admission guards out of `execution`), execution 1,300, policy 303 (of 433), evidence 195; `BufferReplacementOutcome` moved to `policy.rs`. **Re-derived by `document-scale-policy`: 4 files, 1,522 production lines** (execution 970 of 1,021, was 929 of 980: the request carries an optional worker-computed `DocumentProfile` (`with_profile`), `begin` gates what an incoming body may not meet before mutating, a `Complete` terminal joins the profile into the document scale before the guard restores highlighting, and `restore_guard` never switches gated syntax back on). Seams unchanged. The cross-cutting `model/document/buffer_replacement.rs` it calls is now **85 production of 243**: `next_replacement_boundary` delegates to `slice_end_after_paragraph` in `model/document/paragraph_boundary.rs`, so slices end after every GTK paragraph delimiter (`\n`, `\r`, `\r\n` kept whole, U+2029), fixing the one-turn install of CR-only and U+2029 documents. Earlier figure follows. **4 files, 1,481 production lines** in `ui/editor_page/buffer_replacement/**`, counting non-`#[cfg(test)]` lines only: facade 169, execution 929 (of 980; 51 are the carried-over `pairing_tests`), policy 212 (of 339; 127 are the module's co-located unit tests), evidence 171. The workflow additionally **calls** cross-cutting `model/document/buffer_replacement.rs` (93 production of 186), which it does not own. The pre-migration cell read `2 files, 1,215 lines (ui 1,029 / model 186)` and counted whole files including tests plus the cross-cutting module it calls **C2 (`long-line-protected-view`, 2026-10-31) re-measured the files it touched**, lines before the `#[cfg(test)]` module: `ui/editor_page/buffer_replacement/execution.rs` 970 → 1,068 (+98: the session carries the fold plan and next paragraph, both turns fold, the protected install kind per workflow, a guarded body retained as the source); no role moved. **`sliced-protected-install` (C3, 2026-11-02), re-derived after merging `main` cdfff201 and the PR #77 review fixes**, lines before each file's `#[cfg(test)]` module: **4 files, 1,779 production lines** in `ui/editor_page/buffer_replacement/**` (was 1,682 on `main`): `execution.rs` 1,130 → 1,205 (install turns step `FoldedInstall`, clear turns consume the `BoundaryLedger`, a direct replacement forgets it after `set_text`; an install turn whose editor is gone while a fold plan is set cancels as `Disposed` instead of inserting unfolded slices, and a `FoldedInstallBroken` step cancels the session, clearing the partial buffer and handing the body back), `policy.rs` 212 → 224 of 351 (`protected_install_is_sliced`), `evidence.rs` 171 → 181 (`BufferReplacementEvidence::protected`), facade 169 unchanged. The cross-cutting `model/document/buffer_replacement.rs` it calls: 307 production of 602, unchanged. No role moved; seams unchanged. **`chunked-highlight-attach` (C6b, 2026-11-04) re-measured the files it touched**, non-`#[cfg(test)]` lines: `execution.rs` 1,251 → 1,412 after the review round (a body above its language's attach-after-install threshold goes in chunk by chunk with its language attached after the first chunk, through the load's shared `LushtextEditorPage::decide_highlight_chunk`; a sliced clear-only replacement and a cancelled chunked one remove the language before clearing, at the first clear turn rather than at `begin`), facade 190 → 199; no role moved, seams unchanged. | **five call sites across four owning workflows**, from `BufferReplacementWorkflow`'s own variants: draft restore install (`ui/window/drafts/restore_execution.rs`), local-history restore **and** local-history restore undo (`ui/window/local_history/restore_execution.rs`, twice), memory eviction (`ui/editor_page/mod.rs`), and save formatting mirror-back (`ui/editor_page/save/execution.rs`). The pre-migration cell said "Replace All undo", which is **not** a caller — `LocalHistoryUndo` is local history's own undo — and omitted memory eviction and save formatting entirely | **extracted into `crates/lushtext-ui/src/ui/editor_page/buffer_replacement/policy.rs`**: the seam value types, the start disposition, the cancellation disposition (whether a partially mutated buffer owes the user a bounded clear pass), the clear-turn progress and insertion-completion rules, the turn-admission rule that lets a cancelled clear run even after the caller goes stale, terminal classification, guard-restoration on disposal, and the bounded-turn metrics accounting. That is a coverage **gain from zero**; see [Migrated Workflow Roles](#wfr-buffer-replacement). `model/document/buffer_replacement.rs` stays as cross-cutting: it owns the direct/sliced threshold, the clear slice budget, and the **paragraph-boundary** `next_replacement_boundary`, called by three owning workflows and duplicated by none | migrated: **4 inspection fns retired** into `evidence.rs` (`buffer_replacement_in_progress_for_test`, `buffer_replacement_projection_suspended_for_test`, `buffer_replacement_slice_count_for_test`, `buffer_replacement_terminal_diagnostic_for_test`), and no `*_for_test` inspection function remains on this path. **0 configuration seams** — this workflow has none. **4 actuation seams preserved and 0 added** (`replace_buffer_for_test`, `replace_buffer_returning_cancelled_body_for_test`, `dispose_buffer_replacement_for_test`, `make_buffer_replacement_stale_after_slices_for_test`), each driving a step reachable only through a caller workflow or a resumed slice turn, which is the programme-level deferred category. The pre-migration cell read `4/0/4/0 = 8 fns, 26 sites`, which was **correct and row-scoped** — the only one of slot 4's four seam cells that needed no correction | **re-audited**: `BufferReplacementTicket` (caller-owned freshness identity, crossing entry -> park -> session -> every turn -> terminal -> caller callback, reconstructed at 5 call sites) and `BufferReplacementRequest` (the intent bundle: ticket + body + freshness check + terminal callback, built once at the entry point and validated as a unit by its four kind-paired constructors). `BufferReplacementSession` is **reclassified**: it is coordination-owned GTK runtime, not a seam value object, and the pre-migration cell naming it as one was wrong | **`BufferReplacementEvidence` via `buffer_replacement_evidence()`**, a new surface. No exported D-Bus field projects from it; every field is internal | tier-3 — **now covered**. The cancellation contract that a half-installed document is never left visible, the paragraph-boundary call, and the exactly-once terminal are all narrated by the facade and asserted from evidence | 4 | migrated |
| WFR-WORKSPACE-TREE | Workspace folders, file tree, watch, reconcile | **MIGRATED by slot 5b. Current size: 27 files, 13,647 production lines** (non-`#[cfg(test)]` only; 13,600 before the hidden-files change, +47 measured as a same-method delta for the visibility value carried through scan and folder-probe requests, the sidebar-level settings subscription, and the destroyed-row guard in the expansion recorder), all under `ui/sidebar/**`. **Re-measured during slot 5b's own fix cycle; the cell had read 12,958, which was low by 641** — the figure had been taken before the role modules finished gaining their doc narration. `ui/sidebar/file_tree_item.rs` (150) is excluded per [Surfaces With No Coordination Tier](#surfaces-with-no-coordination-tier), and the new `ui/sidebar/width_preset.rs` (125) is excluded because it is **cross-cutting, `WFR-SHELL-LAYOUT`'s**. Before slot 5b the row was 23 files / 11,741 production; **+1,858 across +4 files**, of which **+380 production is the two `model/` relocations moving in** (`workspace_persistence.rs` 219, `workspace_scan.rs` 161) and the rest is role modules gaining doc narration plus `evidence.rs` (544). Slot 5a's pre-migration cell (20 files / 11,214) was **re-derived and found CORRECT**, reproducing all 20 per-file figures exactly; four of its files had zero production growth and grew only inside `#[cfg(test)]`. The legacy census figure `28 files, 16,947 lines (ui 11,682 / model 1,368 / services 3,897)` is superseded: its `services` subtotal pooled `services/workspace/file_tree.rs`, `workspace_manager.rs`, `workspace_watch.rs`, and `file_peek.rs` **whole**, all shared and none owned; a later row re-deriving any of those four must count them as its own, not read them from here. **One file is over the size target and it is recorded as accepted debt rather than hidden**: `workspace_section/scan_execution.rs` at **1,982 production**, because dissolving `tree_index.rs` into it was the recorded destination and the alternative was inventing a role name for a pre-convention topic, which this change's own amendment forbids. Reducing it is named follow-up work. **2026-09-14 (fix-sidebar-large-directory-rendering):** the section template's list host changed from a `GtkScrolledWindow` (`inner_scrolled_window`) to `gtk_lush_widgets::ViewportSliceBin` (`file_tree_slice`), so the tree stays virtualized past `GtkListView`'s 200-widget realized cap; `workspace_section/imp.rs` (+2) and `folder_execution.rs` (−1) are the only production edits, both in called presentation surfaces, **13,599 → 13,600 production lines, still 27 files**. The bin itself and its pure `viewport_slice` geometry live in `crates/gtk-lush/widgets/` (outside this row) with property coverage in `lushtext-ui/tests/properties/viewport_slice.rs` and rendered-row widget coverage in `crates/lushtext/tests/widget/workspace_tree_virtualization.rs`. **2026-10-11 (add-sidebar-visual-proof-scenario, after its simplify pass): 28 files, 14,636 production lines**, re-derived with one counter at both ends (non-`#[cfg(test)]` lines, the same two exclusions, `kani_proofs.rs` excluded): that counter reads **13,714** on `main` before the change, not the 13,647 above, so the 67-line difference is counter drift rather than code and the change's own delta is **+922 across +1 file** (+905 as first landed; the simplify pass added 17: one terminal for every reveal path, the shared flattened-row lookup and position-select split out of `select_and_scroll_to`, and the realized-row path read shared with the section's one realized-row walk). The new file is `crates/lushtext-ui/src/ui/sidebar/reveal_execution.rs` (491 production), a coordination `execution` module for the thirteenth stage order, the workspace path reveal; the rest is `policy.rs` (+241, the reveal resolution and miss classification), `evidence.rs` (+27, five reveal fields), `workspace_section/folder_execution.rs` (+129, the section-side row lookup, listing tail, and neighbour helpers the reveal calls), `workspace_section/mod.rs` (+9, the shared realized-row path read), `imp.rs` (+12, the reveal state and the `unroot` terminal), and the facade (+13) **`bound-window-construction-dispatch` (2026-10-15):** `ui/sidebar/workspace_section/scan_execution.rs` and `folder_execution.rs` ±0 production lines (the visibility rule reads the settings writer's shared instance instead of a new `gio::Settings`); `ui/sidebar/imp.rs` ±0. **Re-derived by `bound-lists-by-budget-not-count` (2026-11-06), same method on both sides, over `ui/sidebar/*.rs`, `ui/sidebar/workspace_section/*.rs` and `services/workspace/file_tree.rs`: 31 files, 17,723 physical / 15,640 production on `origin/main` 469e3f84 → 18,791 / 16,541 (+901 production) at the implementation commit, and 18,961 / 16,711 (+1,071) after the stage-4 review added collapsed-listing retirement (`retained_child_stores`, `RetiringListing` and its low-priority sliced drain in `scan_execution.rs`, +153; three `imp.rs` fields and the dispose release, +17)**: the budgeted single-pass scan (`scan_sidebar_directory` in `services/workspace/file_tree.rs`), the time-sliced batch loop, loading and budget rows and per-batch `splice_child_cache` (`scan_execution.rs`), the directory budget and row wording (`policy.rs`), `DirectoryListingEvidence` and the snapshot tail counts (`evidence.rs`), the placeholder re-projection (`row_accessibility.rs`), and one more limit override in `test_policy.rs` (the `*_for_test` ceiling rose 170 → 171). The workflow now also consumes the cross-cutting `model/budgets/list_budget.rs`, shared with `WFR-SEARCH-REPLACE`: **pure-policy consumers +1 shared module, 2 owning workflows**. **Re-derived by `rust-1-100-adoption` (2026-11-14), same scope and one counter on both sides (non-`#[cfg(test)]` lines of `ui/sidebar/*.rs`, `ui/sidebar/workspace_section/*.rs` and `services/workspace/file_tree.rs`): 31 files, 19,278 physical / 17,020 production on `origin/main` 72c039ef → 19,408 / 17,090 (+70 production)**: `policy.rs` +34 (`RenameDurability`, `rename_durability_warning` and its severity) and `workspace_section/file_execution.rs` +36 (the inline rename's single `Ok(durability)` arm now projects a rename whose directory sync failed exactly like a confirmed one and then warns; `rename_target_guarded` maps the classified `DurableWriteError` so only a before-rename `AlreadyExists` is a collision). The counter reads 17,020 where `bound-lists-by-budget-not-count` recorded 16,711, from changes landed in between; the delta is this change's. No file, role or stage order was added. **Re-derived by `perf/sidebar-on-demand-row-decorations` (2026-11-26, D17), same scope and one counter on both sides (non-`#[cfg(test)]` lines of `ui/sidebar/*.rs`, `ui/sidebar/workspace_section/*.rs` and `crates/lushtext-services/src/workspace/file_tree.rs`): 32 files, 20,098 physical / 17,561 production on `origin/main` ca927377 → 20,211 / 17,674 (+113 production)**: `workspace_section/reorder_execution.rs` 804 → 939 (+135 for on-demand drag handles, shields and insertion-line surfaces), `workspace_section/row_accessibility.rs` 258 → 260 (+2 for optional decoration targets and type-based lookup) and `workspace_section/row_factory.rs` 477 → 453 (−24 after moving reorder/focus decorations from `setup` to on-demand `bind`). No file, role or stage order was added. | `win.reveal-workspace-path` (automation, `diagnostic-only`); New Workspace; **Add Folder** and remove/reorder folder (`dialogs.rs`, `membership_execution.rs`, and the section-side row request); workspace rename and unlist; refresh button; row activation (double-click, which must open a file while a directory expands); context menus, including the routes into local history and notes; `Space` peek; inline rename, create, and delete; folder-reorder DnD drop; entering and leaving focused-folder mode; the workspace scope filter change (dropdown **and** window-driven); watcher events; the cross-cutting startup gate's `load_workspaces()`; the window's scope-consumer refresh (`ui/window/workspace_scope.rs:35`/`:40`); and the close-time persistence flush (`ui/window/dialogs.rs:715`) | `crates/lushtext-ui/src/ui/sidebar/policy.rs` — **695 production / 1,322 raw** (re-measured 2026-09-15 with the same-method counter used for the hidden-files change; the cell had read 690 / 1,318 from slot 5b's fix cycle and 612 / 1,110 before that; the file itself did not change in the hidden-files change) (the raw figure exceeds the ~1000 target; production is the metric, and roughly half the file is co-located tests). Owns the inline-rename intent, the destination-collision refusal and its message, the unique-name candidate sequence and its ceiling, the prefix-matching rule for directory operations against open tabs, the **confirmed-delete identity verdict** (extracted by slot 5b as the fix for a HIGH data-safety defect, and later given a third `ReconcileAlreadyGone` outcome so an already-vanished target reconciles its row instead of reporting a refusal), the **superseded-load action** and its merge (M-4), the **scope-kind name** (extracted so the evidence surface and the exported `scope_kind` cannot drift), and the **persist debounce** literal, and since add-sidebar-visual-proof-scenario the **workspace path reveal's** pure half: `resolve_workspace_reveal` (target → workspace, folder, and ancestor chain, or the `not-in-workspace` / `outside-scope` / `hidden-by-visibility` refusal), `classify_missing_reveal_component` (`not-found` versus `beyond-entry-cap`, comparing in the bounded scan's own `compare_directory_entries` order, now public in `services/workspace/file_tree.rs`), the `WorkspaceRevealStatus` vocabulary, and the 60-frame settle budget — **935 production** after it (694 before by the same counter), every new mutant a gain from zero. **Both relocations are DONE with exact mutant-by-mutant parity**: the former model/workspace\_scan.rs (16 mutants) and model/workspace\_persistence.rs (34 mutants) moved here — the only destination that keeps them inside the `ui/**/policy.rs` mutation scope. 50 generated / 35 caught / 8 unviable / 7 missed before, identical after, every survivor matched at a constant **+198** line offset; the old locations are empty. The 7 inherited survivors were then **triaged to 0**. Slot 5b also reports **gain from zero** separately. `model/workspace/mod.rs` is confirmed **domain and staying**, and the reason is concrete: it has **four GTK-free `services/` consumers**, so a `services -> ui` inversion is forbidden Additionally **calls** the cross-cutting attention-refresh throttle `crates/lushtext-model/src/budgets/attention_refresh.rs`, whose other owning workflow is `WFR-COMMAND-PALETTE`; shared for the same reason recorded on that row. Its GTK half `crates/lushtext-ui/src/ui/window/attention_refresh.rs` carries no role and sits outside this row's role home; the section-side entry point it calls is `refresh_folder_trees_silently` in the existing `refresh_execution` coordination module — the renamed `refresh_for_visibility_change`, now shared by the visibility subscription and the attention path instead of copied, so no new file is added. **`rust-1-100-adoption` (2026-11-14):** `policy.rs` also owns the **rename-durability warning** — `RenameDurability` (`Confirmed`, `Unconfirmed(io::Error)`) and `rename_durability_warning`, which returns the warning a completed rename owes (none when confirmed; "Renamed to '…', but the change is not yet confirmed on disk" at `RENAME_DURABILITY_WARNING_SEVERITY` = Warning when a directory sync after it failed). **1,068 production / 2,025 raw** (1,034 / 1,969 before by the same counter; the 935 above was a different counter). One new consumer inside the row (`workspace_section/file_execution.rs`, already a consumer), so the pure-policy consumer count is unchanged. Mutation scope: **3 new mutants, a gain from zero** (`invowk cmd mutants list`: `rename_durability_warning` → `None`, `Some(String::new())`, `Some("xyzzy".into())`); each fails one of the two new unit tests by construction (`None` the unconfirmed case, either `Some` the confirmed one); the mutation run itself was not executed. | **RETIRED by slot 5b: 60 fns / 111 gate sites → 41 / 93.** Nineteen inspection seams retired into `ui/sidebar/evidence.rs` with ~114 widget-test call sites rewritten, five tuple-returning seams replaced by named fields, and the destructive "take touched rows" seam split into a non-destructive field plus a separate reset **drive**. **Exactly one** new seam was added and justified individually — the load-worker delay M-4's two driven race tests needed, the third counted seam in `test_policy.rs`. What remains is deliberate: actuation seams (dialog bypasses, watcher and refresh drives, DnD hover simulations) recorded as programme-level deferrals, the derived-expansion **oracle** and indicator predicates preserved with their reason, and three configuration seams. Retirement was possible only because the evidence module carries **two granularities** — `WorkspaceTreeEvidence` and `WorkspaceSectionEvidence` — since most of this row's observable state is per-section and many tests hold only a section. Pre-slot-5b figures below. Historical: **60 fns / 111 gate sites**, re-derived row-scoped by slot 5a. The census cell read `24/7/29/5 = 65 fns, 116 sites`, which was **not** row-scoped: it pooled the service-side seams in `services/workspace/workspace_manager.rs` (3/9) and `services/watch/workspace_watch.rs` (4/4). Row-scoped before slot 5a it was **58 fns / 106 sites** across 10 files — the largest seam population in the programme. Slot 5a added **2**, both counted and justified individually in `ui/sidebar/test_policy.rs` (`set_workspace_rename_worker_delay_for_test`, `set_workspace_placeholder_cleanup_delay_for_test`): without them two regression tests for confirmed data-destruction defects passed against the broken code as well as the fixed code. **None retired yet** — retirement is slot 5b's. This row also still has **no module statics**: its configuration overrides are test-only *fields on production state structs* (`RefreshRuntimeState`, `WatchRuntimeState`), which no `static` grep finds. **`rust-1-100-adoption` (2026-11-14):** no seam added or retired in this row; the A8 regression test of `rename_target_guarded` is a `#[cfg(test)]` unit test that drives the existing `services` parent-sync injection (which now takes an `io::ErrorKind`), so the `*_for_test` ceiling stays 171 | **done: `WorkspaceWatchTicket` + `WorkspaceWatchFacts` + `WorkspaceWatchDisposition`** in `ui/sidebar/seams.rs`. Its predicate returns a **three-way disposition**, not a bool, because a stale lifetime must *retire* while a stale target generation must *restart* — both halves are `u64`-backed counters, so nothing but argument order had distinguished them. The two watch generation newtypes moved in with it, closing an encapsulation gap (the mirror had been advancing a generation by writing its tuple field). **done, unplanned: `FileOperationTicket` + `FileOperationFacts` + `row_is_current`** (landed with 5a). **done: `SidebarFileRowStateSnapshot`** relocated here from the facade as the window→sidebar intent bundle. `WorkspaceScanTicket` **audited, no change needed** | **done: `ui/sidebar/evidence.rs`** — 544 production (re-measured in slot 5b's fix cycle; the cell had read 269), one `WorkspaceTreeEvidence` value of **26** fields built from **one** derivation. That derivation, `workspace_snapshot_evidence`, is the ten scalars the exported snapshot serializes; the full surface calls it and moves the result into its own struct, so the polled snapshot never allocates the per-section collections and the two values cannot drift. An earlier revision hand-copied the body into both accessors — the scattered-getter regression the evidence rules forbid — and that duplication was removed. **This row is why the no-materialization statement exists, and it discharges it with a driven proof rather than an assertion**: reads are taken with rows collapsed **and** expanded, and the expansion-capture counters, process-global scan-admission counters, per-section scan pressure, and watch target generations are asserted **identical before and after** five consecutive reads. All six hazards are avoided by deriving from `expanded_paths`, the authoritative live set: `build_children_model` (the create function), `find_store_for_dir` (materializes **and** caches), `find_dir_row` (evicts), `visible_child_stores` (no `is_expanded()` filter), `derive_expanded_paths_from_model` (advances the counters the surface reports), and `set_expanded(true)` (materializes **and** queues a watcher restart). **A correction slot 5b made to its own design**: an earlier draft carried a `disposed_sections_skipped` field fed by a `header_box.try_get()` guard; reading the section's `dispose()` showed it never calls `dispose_template()`, so the guard could never fire. Both were removed — the surface is disposal-safe for a **stronger** reason, that it reads **no** `TemplateChild` at all. Zero-workspace honesty, teardown honesty, and the reentrancy proof (read after each mutating operation, never during) are each driven, and the inertness proof captures the `dir_stores` and `dir_rows` registries themselves before and after each read, not only the counters. The pre-convention typed observations remain where their own roles need them (`WorkspaceScanPressureEvidence`, `WorkspaceWatchMailboxSnapshot`, `WatchTargetSnapshot`) | tier-3 | 5b | **migrated** — slot 5b (`migrate-workspace-tree-workflow-readability`). Facade **321 of 370** (re-measured 2026-10-10 after add-sidebar-visual-proof-scenario added the reveal's row to the stage-order table, its role-table line, and the one-line `reveal_workspace_path` delegation; it read **293** after slot 5b's fix cycle and 308 before this change), reached by delegate-harder alone: no escalation, no census-row split. The projection had said ≈349–360; moving four value types out and delegating the four repeated focus walks beat it. **Stage trace re-derived from the code: 12 stage orders, 28 deferral primitives, 16 non-primitive callback resumptions = 44 resumption points** (add-sidebar-visual-proof-scenario adds a **thirteenth** stage order, the workspace path reveal — resolve → expand an ancestor ⇢ await its admitted scan → repeat → select and `scroll_to` ⇢ await the slice bin's settle → terminal — with **two** resumption points, both in one 16 ms poll source owned by `reveal_execution.rs`: the scan wait and the bin settle on `ViewportSliceBin::outer_request_pending()`; a newer reveal, sidebar `unroot`, and disposal end it `superseded`, so the total is 13 stage orders and 46 resumption points) against the [Workflow Stage Traces](#wfr-workspace-tree) entry's recorded **five inversions** — a floor off by **8.8x**, the widest correction in the programme. The twelfth stage order is **workspace folder add/remove**, which the inherited trace omitted; it earned its own `membership_execution.rs` rather than living in `list_execution.rs`. **Three dissolutions**, each part given a destination: `tree_loading.rs` (1,269) → `scan_admission.rs` + `scan_execution.rs` + the DnD shield into `reorder_execution.rs`; `tree_index.rs` (969) → `scan_execution.rs` **entirely**, because re-reading it found **no pure arithmetic left** (the splice planning and prefix logic already live in `services::file_tree`), which corrects the recorded "→ `policy.rs` + `scan_execution.rs`" destination; `watch_targets.rs` → generations into `seams.rs`, keeping its mirror arithmetic and snapshot, so it is **partially** dissolved and recorded as such. `workspaces.rs` (864) also dissolved entirely into four `execution` roles. **`watch.rs` keeps its name** — already a correct bounded role name, and this change's own amendment forbids renaming a stable correct module for symmetry. **Nine called presentation surfaces**, each classified in its own module doc: `callbacks.rs`, `dialogs.rs`, `imp.rs`, and `workspace_section/{mod,imp,row_factory,context_menus,row_accessibility,icon_presentation}.rs`. `row_factory.rs` is classified this way **precisely so** no role move touches the `GtkTreeExpander` internal-gesture disable; verified afterwards that its only diff is module-path renames. Two `ui/automation.rs` `.imp()` reach-throughs **retired**; `window.workspace` now projects all ten fields from the evidence surface. **Seam retirement is complete** (60/111 → 41/93) and the budgeted seam is spent on M-4's **two** driven race tests: the windowed half, and the pre-first-load half that proved the guard's bit was being set by every rebuild rather than by a load adoption. **Two modules are classified as neither a role nor a presentation surface**, in their own docs and here: `workspace_section/watch_targets.rs` (a plain data structure owned by the `watch` role) and `ui/sidebar/test_policy.rs` (the workflow's one test-policy value). The row's remaining follow-up is `scan_execution.rs`'s ~2,000 production lines, five handed-on non-tree data-safety findings, task 7.6's two-tree capture (recorded `[~]`, not run), the live `invowk cmd run` walkthrough (awaiting user availability), and the two ungated `_for_benchmark` seams |
| WFR-NOTES-BOOKMARKS | Notes, bookmarks, and the rename-driven sidecar migration | **4 files, 4,365 production lines** in `ui/window/notes/**` before migration, counting non-`#[cfg(test)]` lines only (`browser.rs` 1,749, `editors.rs` 929, `mod.rs` 892, `bookmarks.rs` 795; none carried a `#[cfg(test)]` module). The pre-migration cell read `22 files, 12,521 lines (ui 4,977 / model 770 / services 6,774)`. Its `services` subtotal pooled `services/palette/notes.rs` — **2,163 production lines of a 3,428-line file, shared with migrated `WFR-COMMAND-PALETTE`** (split re-derived by item span: ~180 browser-only, ~140 palette-only, ~1,840 genuinely shared) — plus `note_storage.rs` (337), `bookmark_service.rs` (694), `bookmark_excerpt.rs` (888), `folder_note_service.rs` (948), `document_note_service.rs` (676), `services/persistence/format_upgrade/**` (3,013), and cross-cutting `migration_ledger.rs` (476), none of which this row owns; `services/palette/tests.rs` (1,223) is a separate-file `#[cfg(test)] mod tests;` a naive per-file scan counts as production. Its `ui` subtotal additionally pooled `ui/window/startup_data.rs` (435), which slot 5 decided is **cross-cutting, owned by neither row** — an ownership correction, not a count correction **`drill-down-palette-categories`:** the open-editor bookmark capture moved from `NotesBrowserState` into `OpenEditorCaptureOwner` (still in `crates/lushtext-ui/src/ui/window/notes/source_execution.rs`, no role moved), which both consumers hold: the browser's state and, beside `command_palette_note_refreshes`, the window for `WFR-COMMAND-PALETTE`'s note refresh, which therefore captures in sliced turns under the same 4 MiB budget with no count instead of the synchronous, count-bounded `open_editor_note_snapshots_bounded` (retired with its two count-capacity helpers in `policy.rs`); the palette's note source now skips and counts a byte refusal (`ByteRefusal::SkipAndCount`) like the browser's. `lighten-notes-browser-rows` (2026-11-12): the browser's rows and section headers draw their text with the cross-cutting called presentation surface `crates/lushtext-ui/src/ui/row_text/mod.rs` (`LushtextRowText`, no role, shared with `WFR-COMMAND-PALETTE`); the row model (`crates/lushtext-ui/src/ui/window/notes/row_model.rs`) gained a staged first publish driven by `crates/lushtext-ui/src/ui/list_growth.rs` and a sliced retirement after the dialog closes driven by `crates/lushtext-ui/src/ui/list_retirement.rs` (both cross-cutting coordination, no role, shared with `WFR-COMMAND-PALETTE`; pure halves in `crates/lushtext-model/src/budgets/list_budget.rs`), and `policy.rs` gained `NoteSectionBounds::without_range`. `dispose_runtime` no longer empties the model inside the close input (it releases the source once the retirement completes). The evidence surface gained `retiring_rows` and `longest_row_retirement_turn_us` (window level) and `growing_rows` (browser); `listed_rows` reports the final length during a growth. No `*_for_test` seam was added. | `win.notes-show-notes`, `win.notes-toggle-bookmark`, `win.notes-open-document-note`, `win.notes-open-folder-note`, `win.toggle-bookmark`, `win.edit-bookmark-label`, activating a source mark, editor `file_loaded`, Save As, the sidebar context menu's document-note route, the workspace header's folder-note route, the command palette's note source, and the **rename-driven sidecar migration** reached from `ui/window/documents.rs` | **extracted into `crates/lushtext-ui/src/ui/window/notes/policy.rs`** — a coverage **gain from zero**, because all five notes domain modules stay in `model/`. It owns the folder-note zero/one/many target decision and its action availability, the bookmark menu label, the live-editor snapshot capacity and byte arithmetic, all nineteen inventory-mode strings (fourteen relocated plus five that were **duplicated inline at eight call sites**), the browser truncation-notice composition, the bookmark target-line parse, the bookmark edit-error and preview-unavailable messages, the raw-excerpt formatter with its target offsets, this workflow's eleven budgets, and the new rename-collision refusal. `model/persistence/note.rs`, `model/persistence/bookmark.rs`, `model/persistence/sidecar_identity.rs`, `model/persistence/folder_note.rs`, and `model/persistence/document_note.rs` **stay**: each is consumed by at least one GTK-free service, so relocating any of them would invert dependency direction, and `sidecar_identity.rs` is a **cross-workflow kernel** with seven consuming workflows | migrated: **4 inspection surfaces retired** into `evidence.rs` (`notes_browser_runtime_snapshot_for_test`, `note_save_snapshot_count_for_test` — whose read **pruned as a side effect**, `open_editor_note_snapshot_counts_for_test`, `open_editor_note_snapshot_retained_evidence_for_test`), and **no `*_for_test` inspection function remains on this row**. The two parameterized tuple-returning seams became **one named workflow operation** returning a named value (`capture_open_editor_note_evidence`), on slot 4's `draft_delete_is_tombstoned(&str)` precedent. **2 configuration seams collapsed into 1** test-policy value in `notes/test_policy.rs`, entirely behind `#[cfg(feature = "test-utils")]`, keeping both public setter names; the note-source and browser-query delays **stay in `services/palette/notes.rs`**, which owns the behavior they change and **shares it with the migrated palette row** — the `editor_io.rs` precedent. **0 actuation seams and 0 added.** The pre-migration cell read `2/4/4/0 = 10 fns, 16 sites, 2 override statics`, which was **not** row-scoped: row-scoped it was **7 fns across 15 gate sites**, and the rest live in `services/palette/notes.rs` (4/6) and `services/persistence/format_upgrade/**`, shared with the palette row | **done: `NotesBrowserTicket` + `NotesBrowserFacts` + one predicate**, in `notes/seams.rs`. Reified beyond the census cell: the ticket is **phantom-typed by flight** (`SourceFlight`, `QueryFlight`, `PreviewFlight`) because the three stages own **three different generation counters**, so validating a query generation against source facts is now a compile error rather than a silent stale publish. Mode gating is declared per flight, which preserves the preview path's documented weaker predicate exactly. **`NoteSourceRefreshCoordinator` is retired** into `services::single_flight::SingleFlightCoordinator` as three type aliases, closing the slot-2a deferral: ~100 duplicated lines removed, the palette's instance substituted at type level only with its readiness blocker and exported snapshot fields unchanged | **`NotesEvidence` via `notes_evidence()`**, folding in `NotesBrowserRuntimeSnapshot` and its three nested coordinator snapshots so no second typed path remains. The retired note-save count **pruned as a side effect of being read**; the surface counts without pruning. Every `TemplateChild` read goes through `try_get()` — the disposal proof caught a **real panic** on `tab_view` before this shipped. Automation `window.notes` projects five of its six fields from it (nine of ten since `bound-notes-browser-by-budget` added `browser_open`, `browser_row_count`, `browser_rows_found` and `browser_limited`, and its called presentation surface `crates/lushtext-ui/src/ui/window/notes/row_model.rs`); `active_document_file_backed` deliberately does **not** project, because it is the active document's identity rather than notes-workflow state and the `local_history` object reports the same fact, so both now derive it through one shared helper | tier-3 | 5 | migrated |
| WFR-MARKDOWN-PREVIEW | Markdown preview render, images, footnotes, tables | 11 files, 11,274 lines (ui 8,334 / services 2,940); re-measured after `continue-markdown-preview-past-oversized-blocks` added `ui/markdown_preview/continuation.rs` (1,170) and `text_flow.rs` (265) while `mod.rs` fell 2,541 → 1,985, and grew `services/notes/markdown_render/mod.rs` 556 → 2,940, of which ~1,700 are co-located `#[cfg(test)]` planner tests. The `ui` subtotal spans `ui/markdown_preview/**` (7,762) plus `ui/window/preview.rs` (572). **Re-derived in slot 7: the `ui` subtotal is 8,345 physical / 7,056 production** (`ui/markdown_preview/**` 7,773 / 6,500 plus `ui/window/preview.rs` 572 / 556) — the cell is low by 11 physical, `continuation.rs` measures 1,181 rather than 1,170, and the figure is **raw**, so it overstates the reader's burden by 1,289 lines (18%). **Re-derived by `fix-markdown-preview-stale-after-load`, which was owed regardless of its own edit because the slot-7 figure was already stale: 19 files, 12,132 physical / 8,872 production** — `ui/markdown_preview/**` **17 files, 8,279 / 6,984** (the slot-7 figure predates slot 7a's role files), `ui/window/preview.rs` **673 / 657** (the recorded 572 / 556 had drifted to 586 / 570 before this change; the change added the content-republished preparing placeholder, gated on the editor page's `content_is_installing`, and the frame-capped deferred `show-sidebar` that avoids Libadwaita's `0 / 0` spring velocity), and `services/notes/markdown_render/mod.rs` **3,180 / 1,231**. The `ui` subtotal is **8,952 / 7,641**. `ui/window/preview.rs` stays a called presentation surface: the installing predicate lives on the editor page, which owns the state it reads, and the change added no `*_for_test` seam. **Re-derived by `extend-kani-to-pure-policies`, which moved the side-by-side preview-width clamp (`clamped_preview_width`, `preferred_preview_width`, `PREVIEW_MIN_WIDTH_SP`, `PREVIEW_DEFAULT_WIDTH_SP`, and `PREVIEW_MAX_WIDTH_FRACTION`, which became the integer `PREVIEW_MAX_WIDTH_DIVISOR`) out of `ui/window/preview.rs` into `ui/markdown_preview/policy.rs`.** Counted on both sides with one tool that excludes `#[cfg(test)]` and `#[cfg(kani)]` items (it reads the pre-change tree as **8,952 / 7,584**, so its production figure is 57 below the 7,641 above, a method difference rather than drift): the `ui` subtotal is **9,002 physical / 7,622 production** across the same 18 files, `ui/markdown_preview/policy.rs` **1,188 / 691 → 1,253 / 744**, `ui/window/preview.rs` **673 / 657 → 655 / 639**, and `mod.rs` **244 → 247** (one re-export, inside the 370 facade budget). The new `policy/kani_proofs.rs` (84 lines) is verification code under `cfg(kani)` and is counted in neither figure **`bound-window-construction-dispatch` (2026-10-15):** `ui/window/preview.rs` −5 production lines (the construction-time `preview-pane-visible` reset and the toggle write go through the settings writer, change-only, so a steady-state construction no longer writes) and `ui/markdown_preview/**` −1 (its three `gio::Settings::new` reads use the shared instance). | `Alt+P`, `win.toggle-preview-mode`, side-by-side action, buffer changed | none in `model/`. `ui/markdown_preview/policy.rs` now also owns the preview-width clamp, integer-only since the move (whole pixels in and out; `ui/window/preview.rs` converts to `f64` once at the split view), proved by Kani (`policy/kani_proofs.rs`): at least the 1 sp floor, at most one third of the available width from 3 sp up, the floor below 3 sp (a stated exception kept as the `should_panic` harness `preview_width_is_not_always_a_third`), an in-band preference kept exactly, and monotone in the preference. **Pure-policy consumers, re-derived: 2 owning workflows** — this row (`ui/window/preview.rs`, a called presentation surface, and `ui/window/imp.rs`'s initial preferred width) and `WFR-SHELL-GEOMETRY` (`ui/window/geometry/execution.rs` seeds the split view's bounds with `PREVIEW_MIN_WIDTH_SP` before the first width sync); before the move the clamp sat in a GTK module and had **0** mutants in scope, so the mutation count of `policy.rs` rising from 177 is a **gain from zero**, not parity | **13/3/3/2** = 21 gated declarations, 56 gate sites. Total and sites are **exact**; the **kind split is wrong** and was re-derived in slot 7 from the pre-slot-7 `12/4/3/2` — inspection low by one, configuration high by one, because the census missed **both** seams in `ui/window/preview.rs` (`preview_transition_pending_for_test`, inspection; `set_preview_transition_pending_for_test`, actuation). Also **10 test-only statics, not 3**: three timing overrides plus seven observation counters, all at `mod.rs:211`–`:229`, and all seven are equally in scope for the row's single test policy value | exists: `MarkdownRenderSession::is_current(generation)`; plus the planner/projector batch seam `MarkdownCarrySignature` + `MarkdownOpenContainer` (expected/open containers per batch, chained across turns), `MarkdownBlockOmission` (omission reason, scope, and unretained charge crossing the same seam), and the projector-side `MarkdownProjectionContinuation` + `ContinuationBreach` that holds and validates it | **none in this row's adapter.** `MarkdownImageAdmissionSnapshot` is **not declared in `ui/markdown_preview/**`** — it is `services/notes/markdown_render/mod.rs:158`, a services-owned type — so the pre-slot-7 `partial:` claim named a module this row does not own. All 13 inspection seams return bare tuples, so the consolidation obligation is **larger** than the cell implied, not smaller. Note also that **four of the six seam value objects live in `services/notes/markdown_render/mod.rs`**; only `MarkdownProjectionContinuation`/`ContinuationBreach` are adapter-side | tier-2 | 7a | migrated |
| WFR-MINIMAP | Minimap strip, markers, viewport indicator, native source map geometry | **Re-derived by `smooth-minimap-viewport-zoom`: 12 files, 4,921 production lines / 7,672 raw** (excluding `policy/kani_proofs.rs`): `policy.rs` 682 production / 3,359 raw (re-exports Kani-proved `lushtext_model::document::minimap_viewport`, 790 production / 1,207 raw), `projection_execution.rs` 1,200 / 1,274, `viewport_execution.rs` 683 (overlay viewport indicator above `RenderHoldOverlay::cover` and below `marker_strip`, A141 transparent native slider hit-target, synchronous `A106` predictive `bottom_margin` rescaling, 120 ms `zoom_settle`, fixed-point Q24 tick animation, hold/release across reflow and dense restyle), `retirement.rs` 383, `mod.rs` 356, `watch.rs` 348, `evidence.rs` 343 (`viewport_indicator_*` & `zoom_settle_pending` fields), `admission.rs` 325, `reflow_execution.rs` 307, `analysis_execution.rs` 147, `widgets.rs` 91, `test_policy.rs` 56. Earlier delta follows. **`restore-main-ci` (2026-11-14): +36 production lines, same-method delta (`git diff --numstat`, no `#[cfg(test)]` line changed)**: `reflow_execution.rs` +34 net (the settle keeps a scroll made during the burst and re-records the rest state, D2; `record_scroll_from_cancelled_reflow`, the same record when a hidden minimap's refresh cancels the settle, design R8), `projection_execution.rs` +2 (the cancel site calls it). Files unchanged at 11, no seam added. Earlier figure follows. **Re-derived by `bin-minimap-markers-per-row`: 11 files, 4,409 production lines** (non-`#[cfg(test)]`, counting every line outside `#[cfg(test)]` modules; the same count gives `main` 3,848, so +561): `projection_execution.rs` 873 → 1,054 (per-row binning, the bin cache, the tag probes), `retirement.rs` 143 → 312 (the modified-tag swap and its sliced FIFO retirement), `policy.rs` 1,260 → 1,365 (the integer row-group walker and run builder replace `fit_marker_bounds`, `MarkerProjectionSpace`, the three caps and the sampling helpers), `watch.rs` 265 → 318 (delete after-handler, map `value-changed`, the scan-completion watch), `evidence.rs` 232 → 277 (binned rows, row groups, per-kind index queries, scan wait, retiring tags and slices), `mod.rs` 366 → 370 (three new resumption points), `admission.rs` 168 → 172 (readiness covers a scan wait and a retiring tag). Seams: `MarkerProjectionSpace` retired with `fit_marker_bounds`; `MarkerRowBand` crosses one boundary (adapter to policy), so it is a policy value, not a seam. Pure-policy consumers unchanged (one: this row). Earlier figure follows. **`explore-editing-long-paragraphs` (C5): +26 production lines** (`evidence.rs` 223 → 232, `retirement.rs` 134 → 143, `reflow_execution.rs` +8; files unchanged at 11). A retired map is now **finalized**: the reflow freeze (`gtk_lush_widgets::RenderHoldOverlay`) refers to its live child weakly, so it can no longer keep a retired `GtkSourceMap` alive and bound to the buffer, where it re-laid out every edited paragraph (ledger A52); retirement records a weak reference to each retired map, and `MinimapEvidence` gained `retired_maps_alive` (expected 0). Seams unchanged. Earlier figure follows. **Re-derived by `document-scale-policy`: 11 files, 3,530 production lines** (`policy.rs` 959 of 2,694, `projection_execution.rs` 873, `watch.rs` 268, `evidence.rs` 223, `admission.rs` 174, `retirement.rs` 134; the other five unchanged). What changed: availability comes from `DocumentScale::minimap_allowed` alone, decided from the paragraph profile before any map is attached (`MinimapAvailabilityPolicy::scale_allows_minimap`; `current_availability` no longer waits for the wrapped-layout analysis, which now feeds markers only); the `TooLarge` variant is renamed `Reduced` (the automation absence reason keeps its `minimap-too-large` string); a live map's `view` is never cleared — the map is **retired** (`retire_native_source_map`: overlay hidden, unparented, dropped, its per-instance adjustment guard released) and **rebuilt** (`attach_native_source_map`, factored out of `install_minimap`, with the reflow freeze re-pointed through `RenderHoldOverlay::set_live_child`), ledger A32/A45; the modified-line marks moved to an `insert-text` after-handler so multi-line insertions mark every inserted line; the analysis accumulator counts GTK paragraph delimiters. `MinimapEvidence` gained `map_present` and `maps_built`. Seams unchanged. Earlier figure follows. **MIGRATED by slot 6. Current size: 11 files, 3,414 production lines** (non-`#[cfg(test)]` only), all under `ui/editor_page/minimap/`. **Both census figures were raw, not production, and the size cell was wrong by 34%**: it read `2 files, 3,965 lines (ui 3,779 / model 186)`, which is `wc -l`. Re-derived before the move with the unit named: the pre-move `minimap.rs` **2,509 production / 3,779 raw**, the pre-move `minimap_analysis.rs` **120 production / 186 raw**, row **2,629 production across 2 files**. The post-migration **+785 production** is role narration, the facade, `evidence.rs` (216), and `widgets.rs` (59); no behavior moved. Per-file: `policy.rs` 944 production / 2,454 raw (the raw figure exceeds the ~1000 target because 1,510 lines are co-located pure tests), `projection_execution.rs` 847, `mod.rs` 366, `reflow_execution.rs` 252, `watch.rs` 228, `evidence.rs` 216, `admission.rs` 193, `analysis_execution.rs` 142, `retirement.rs` 116, `widgets.rs` 59, `test_policy.rs` 55. **Four of those figures were re-derived after the post-review simplification pass** and are net +15 against the first derivation (`projection_execution.rs` 832 → 847, `analysis_execution.rs` 135 → 142, `watch.rs` 233 → 228, `retirement.rs` 118 → 116): eight verbatim coordinate-conversion closures collapsed into one named `source_map_widget_y`, the thrice-spelled slice freshness guard became one named `minimap_analysis_is_current` predicate, and the lines those removed were spent on doc comments for two look-alike iter helpers and a no-op clamp. `mod.rs` is unchanged at **366**, inside the 370 facade budget. `ui/editor_page/imp.rs` is **not** counted here: `MinimapState` is a called presentation surface shared with the editor page, and pooling it would double-count what `WFR-DOCUMENT-SAVE` and `WFR-DOCUMENT-LOAD` already record as the page's own state **`bound-window-construction-dispatch` (2026-10-15):** `ui/editor_page/imp.rs` ±0 production lines (the page's settings are the writer's shared instance, so a written value reaches every page at once). | `win.toggle-minimap`, `Ctrl+Shift+M`, buffer edits, search sessions, bookmarks, scroll adjustments, style changes, and sidebar/properties width reflow; plus modified-line marks driven by four other workflows (load, save, local-history restore, draft restore) | `crates/lushtext-ui/src/ui/editor_page/minimap/policy.rs` — **944 production / 2,454 raw**. Owns every threshold and clamp (the 8px marker strip, the 13px native-slider CSS outset, the 0.20 wide-editor ratio, the exact 2 MiB wrapped-layout budget, the three marker caps, the three `Duration`s), the marker-bounds and projected-bounds fitting, the native-slider estimate, the availability priority order, the lane widths/positions and the light/dark palette, the modified-line sampling, and the **relocated** GTK-free content accumulator. **The relocation is DONE with exact mutant-by-mutant parity**: the pre-move `minimap_analysis.rs` moved here as the row's single owning workflow — the only destination that keeps it inside the `ui/**/policy.rs` mutation scope — at **21 generated / 19 caught / 2 missed / 0 unviable before, identical after**, the same two survivors on the same function, not one generated mutant changed. Those two inherited survivors were then **triaged to 0**. **Extraction gain is reported separately** because it has no before-count and cannot fail: **404 mutants of newly-extracted pure policy that were not in the deterministic lane before, 394 caught on the first run**. **Survivor triage went to step 3 of the documented order rather than stopping at step 4**: the four `fit_projected_bounds` mutants the stale `line:column` anchors had been written for were confirmed still generated and still unprotected, and three of them are genuinely equivalent — but symbol-scoping them would have swallowed three mutants the run had **caught**, in that function's unrelated guards, which is a weakening the amendment forbids. So the min-height expansion block that was **duplicated verbatim** between `fit_marker_bounds` and `fit_projected_bounds` was extracted into one `expanded_to_min_height` helper, which made the equivalence claim expressible narrowly (one mutant per entry) and then exposed `.min(upper - lower)` as dead code — deleting a fourth survivor instead of excluding it. **Final confirming run: 412 generated / 406 caught / 0 missed / 6 unviable — survivors triaged to zero.** **Kani (`extend-kani-to-pure-policies`)**: (design D10 later made the wide-editor ratio an exact integer comparison, `map * 5 > editor`, and moved `MinimapMarkerBounds::height`'s subtraction into its one cairo caller in `projection_execution.rs`, leaving 10 functions admitted by a function-level `expect` under the recorded ceiling of the convention's whole-pixel table; `policy.rs` is 562 lines before its first `#[cfg(test)]` item, from 566) the fit functions are proved in the harness module `policy/kani_proofs.rs` (verification code under `cfg(kani)`, outside the mutation scope and the size cell) never to panic or return a non-finite coordinate for any `f64`, and to stay inside the rendered-content band on whole pixels. The no-panic harness found that `fit_native_slider_to_source_map_bounds` returned an infinite height for a source map near `f64::MAX` tall; fixed failing-first with two guards in `policy.rs` (its production figure rises accordingly, and the new mutants are reported by that change) **The census cell read `1 consumer` and was low by one**: the module has **two** consumers — the in-crate adapter and the external `crates/lushtext-ui/benches/benchmarks.rs` target — but **one owning workflow**, and eligibility is counted in owning workflows, so the conclusion stands. The bench keeps reach through a precisely scoped `pub use` in `editor_page/mod.rs`; `mod minimap;` stays private, matching `load/`, `save/`, and `buffer_replacement/` | **RETIRED by slot 6: 11 fns / 21 gate sites → 2 fns / 15 gate sites.** Seven inspection seams plus the eleven-field `MinimapAnalysisSnapshot` consolidated into `MinimapEvidence`, with 37 widget-test call sites rewritten. **The census cell read `9/1/1/0 = 11 fns, 16 sites` and under-counted the sites by 5**: sixteen `#[cfg(feature = "test-utils")]` gate sites were in the pre-move `minimap.rs` and the census stopped at the filename, but **five more are `MinimapState` fields in `ui/editor_page/imp.rs`** (`analysis_slices`, `analysis_chars_per_slice_high_water`, `analysis_cancellations`, `analysis_terminals`, `analysis_after_slice_hook`), every one of them read by the retired snapshot accessor. A row's seam census follows the row's state, not the row's filename. **Zero new actuation seams**, and the row's two existing ones are dispositioned rather than carried: `mark_minimap_refresh_pending_for_test` **retired** (its three readiness call sites now drive a real buffer edit through the production `insert-text` path), and `set_after_minimap_analysis_slice_hook_for_test` **kept and justified at its definition** in `test_policy.rs`, because the window it injects into is between two slices of one `idle_add_local` turn and no production drive can enter it. `_for_benchmark` seams: **0**, confirmed | exists: `MinimapAnalysisSession` (`{generation, lifetime}`), audited and unchanged. **done: `MinimapProjectionSpace` and `MarkerProjectionSpace`** promoted from private structs in the adapter to reified pure seams in `policy.rs`, each crossing three or more function boundaries; they are what let the fitting arithmetic take no GTK type and make passing a marker-strip coordinate where a target coordinate is expected a type error. `Dropped: the adjustment-facts candidate.` Implementation could not qualify it — `fitting_source_map_page_size` takes two pairs from **two different** adjustments and `finite_adjustment_distance_from_lower` takes a pair, so it crosses neither limb of the seam rule — and `MinimapAdjustmentDiagnostics` already reifies the same five facts, so a second type would have been a parallel shape rather than a seam. **`smooth-minimap-viewport-zoom` adds 3 seam value objects:** `ZoomScaleTransition` (`WFR-ZOOM` -> `WFR-MINIMAP`), `ViewportReleasePolicy`, and `ViewportBandPx` | **done: `crates/lushtext-ui/src/ui/editor_page/minimap/evidence.rs`** — 343 production, one `MinimapEvidence` value of **42** fields read by one accessor (`smooth-minimap-viewport-zoom` extended the surface with `viewport_indicator_armed`, `viewport_indicator_animating`, `viewport_indicator_held`, `viewport_indicator_band_px`, `viewport_indicator_target_px`, `viewport_indicator_bounds`, `viewport_indicator_ticks`, and `zoom_settle_pending`). All three mandated proofs are **driven, not asserted**, and the disposal proof **found a real defect in the surface it was written for**: `wrapped_layout_analysis_required` reached `source_view()`, a panicking `TemplateChild` accessor, so a teardown read crashed instead of answering; the field now probes with `try_get()` first. The reentrancy proof reads after each mutating operation, never during. The inertness proof compares all four analysis metrics, both generations, and both pending flags across five repeated reads at two stages | tier-2 logic, pixel-verified proof | 6 | **migrated** — slot 6 (`migrate-minimap-workflow-readability`) |
| WFR-BUFFER-SNAPSHOT | Bounded GTK buffer text capture | 1 file, 1,149 lines (ui) | called by save, draft autosave, encoding analysis, preview, local history | `model/document/plain_disposal.rs` is consumed through `plain-disposal`, not owned here | 9 gated declarations / 40 `test-utils` gate sites — the densest gate-to-line ratio in `ui/`. Size re-derived as **1,149 physical / 1,084 production**; the cell stated only physical | exists: `BufferSnapshotHandle` + `BufferSnapshotPayload` | **`BufferSnapshotEvidence`** — **consolidated in slot 7a** from the three parallel typed observation types the cell recorded as `partial`. They became named *components* (`BufferSnapshotSessionEvidence`, `BufferSnapshotCaptureMetrics`, `BufferSnapshotHandoffCounters`), and the five capture-metric fields that had been declared in **two** of them are now declared once. All three surface proofs discharged, the disposal one against a real released session. `BufferSnapshotTestMutation` is classified as a **mutation injector** — a configuration/actuation seam, not a fourth observation path — and `char_count_requires_chunked_snapshot` stays a shared limit, unmoved and unforked | tier-2 | 7a | cross-cutting — surface obligations **discharged** |
| WFR-PLAIN-DISPOSAL | Off-GTK retirement of large owned payloads | **2 files, 2,332 physical / 1,905 production**: `ui/plain_disposal.rs` 1,621 / 1,422 and `model/document/plain_disposal.rs` 711 / 483. Re-derived in slot 7b under a stated predicate — physical lines minus each file's trailing `#[cfg(test)] mod tests` block, counted from the `#[cfg(test)]` attribute line to EOF. Both baseline corrections were **downward** by one (`1,344 -> 1,343` and `~465 -> 464`), giving a baseline of 1,343 + 464 = **1,807**; production then **grew by 98** in this change, which is the expected direction for a consolidation that adds one typed surface while removing four accessor bodies. The figures were re-derived once more after the review pass, and both halves had moved: the `ui` half by +7 and the `model` half — recorded as *unchanged* before the review — by **+19**, because `is_quiesced()`'s definition moved into the domain `PlainDisposalSnapshot`. A size cell measured before the last edit is a stale cell, which is the lesson this change records for its facades as well | called by 21 files across 10 workflows | `model/document/plain_disposal.rs` (1 consumer file, but its consumer is this module's own adapter → cross-cutting, stays) | **8 gated declarations before, partitioning as 4 observation + 4 actuation** — not the 5 + 3 the design assumed. `aggregate_pressure_evidence_for_test` is **not** an observation accessor: it is a 185-line fixture driver that spawns worker threads, blocks on a `Condvar`, saturates the lane, and contains ten assertions. Folding it in would have made *reading* the surface spawn threads and mutate every counter the surface reports, breaking both the non-materialization and reentrancy proofs; the exclusion is stated in the surface's own module doc. The four observation accessors are retired into one surface, leaving **4** `*_for_test` declarations, all actuation. Gate sites: `ui/plain_disposal.rs` now carries **27** `cfg(feature = "test-utils")` and **4** `cfg(any(test, feature = "test-utils"))` (two more were stacked *dead* beneath a narrower `test-utils` attribute and are collapsed); `model/document/plain_disposal.rs` still carries **0** of either | exists: `DisposalOwned<T>` + `DisposalPermit` | **`PlainDisposalEvidence` via `plain_disposal_evidence()`**, one accessor with the ordinary and progress lanes as **named components** rather than two top-level accessors. It also names `is_quiesced()` once, a predicate that previously existed only as an open-coded `running_jobs == 0 && queued_jobs == 0` re-derived at every call site, so every proof carried its own definition of "quiet". **Visibility: already narrowest**, recorded with its measurement — the reader set is 35 call sites across 5 files, every one in the `lushtext` crate, so `pub` under a `test-utils` gate is the narrowest visibility that compiles. Slot 7a's instruction to narrow `DisposalPressureEvidence` *from* `pub` is **unexecutable as written**; executing it would break the widget lane and call it a narrowing | tier-3 | 7b | cross-cutting — **surface obligations discharged** in slot 7b, matching `WFR-BUFFER-SNAPSHOT`'s resolved form. No facade, no coordination role names, no `policy.rs`: the row is one admission mechanism, not a workflow. All three surface proofs are discharged and driven, sharing one `quiesce_lanes(budget)` helper that drains to a terminal and confirms zero running and zero queued **through the surface itself** — necessary because the lane's counters are process-wide atomics advanced by worker threads, so read-to-read identity is not a property of the reader's control flow. Under an outstanding hold the assertion is **monotonicity**, not equality. No shared limit moved or forked, and confirming that surfaced a real defect fixed in-stream: `ui/window/session_restore/journal.rs` aliased `PROGRESS_DISPOSAL_RETAINED_BYTE_CAPACITY` as `STARTUP_PRELOAD_RESERVATION_BYTES` with **no doc comment** — a value renamed while crossing a seam — which now carries the owner and contract the rule requires. `ui/plain_disposal.rs`'s 1,422 production lines are recorded as **accepted refactor debt** in the closeout inventory rather than split blind |
| WFR-EDITOR-FIND | In-tab find and replace | **Re-derived by `document-scale-policy`: 5 files, 1,190 physical / 1,089 production** (`ui/search_bar/**` 1,078 physical / 977 production plus `ui/editor_page/search.rs` 112): the bar gained `set_highlight_allowed`, and `begin_session` creates its search context with highlighting off when the document scale gates automatic search highlighting (navigation and counts unchanged). Seams unchanged. Earlier figure follows. **4 files, 1,043 physical / 967 production** in `ui/search_bar/**` plus `ui/editor_page/search.rs` (112); the pre-migration cell read `3 files, 824 lines (ui)`, which measured exactly **C2 (`long-line-protected-view`, 2026-10-31) re-measured the files it touched**, lines before the `#[cfg(test)]` module: `ui/search_bar/mod.rs` (the facade) 242 → 292, `ui/search_bar/imp.rs` 321 → 329, `ui/editor_page/search.rs` 112 → 127 (+73 in all: the external-find routing `ExternalFindRequest`/`set_external_find` a protected document uses instead of a `GtkSourceSearchContext`, and replace mode suppressed); the facade stays within 370. | `Ctrl+F`, `Ctrl+H`, `Ctrl+G`, `Ctrl+Shift+G`, `Escape` | **relocated to `ui/search_bar/policy.rs`**: counter text, announcement wording, the invalid-query predicate, the occurrence-position floor, and the search-option vocabulary. The census said `none`; probing found five decisions, all user-visible. Gain from zero: **36 mutants** | **0 gated declarations, 0 gate sites** — re-derived and **exact** | none required — no bundle crosses two boundaries | **none, and that is the recorded conclusion**: with zero seams there is nothing to consolidate, and the row's observable state is already production API (`search_context`, `has_navigated`, `is_replace_revealed`). Adding a surface would widen the API for no reader | tier-1 | 7a | migrated |
| WFR-ENCODING | Encoding and line-ending controls | **2 files, 952 physical / 952 production lines** (ui). Re-derived in slot 7; the pre-slot-7 cell read `1 file, 907 lines (ui)` and **omitted `ui/editor_page/invisibles.rs` (45)** entirely — a missing file, not just a low number | `win.show-encoding-controls`, `win.show-line-ending-controls`, `win.show-file-health` | `model/document/encoding.rs` (15 consumers → domain, stays) **plus a relocated `ui/window/encoding/policy.rs`**: every word shown to the user and every selected/activatable decision, including the mixed-line-ending exception that keeps the current style activatable. The domain module was **not** forked. Gain from zero: **32 mutants** | 2 gated declarations / 4 gate sites, re-derived as exact; both are halves of **one** timing override, now the row's single `test_policy.rs` | none required — no bundle crosses two boundaries; the freshness triple is rechecked through one shared predicate | **none, and that is the recorded conclusion**: the two gated declarations were a configuration override rather than inspections of live state, and every stage's result is read through the editor's own production accessors. The write crosses into `WFR-DOCUMENT-SAVE`, which owns that seam | tier-1 | 7a | migrated |
| WFR-PRINT | Print document | **5 files, 372 physical / 300 production** in `ui/window/print/**` after migration; the pre-migration cell read `1 file, 172 lines (ui)`, which measured exactly **Re-derived by C2 (`long-line-protected-view`, 2026-10-31): 5 files, 426 physical / 393 production** (facade 112, policy 55, execution 64, evidence 120, test_policy 42), counted as the other rows are. C2 added 16 (`PrintOutcome::RefusedProtectedView` and its message, 9; the refusal in the facade, 7); the remaining 77 over the 300 above is drift since slot 7a that no later change re-derived. | `win.print` | **relocated to `ui/window/print/policy.rs`**: the outcome vocabulary and the report decision. The census said `none`; probing found both, and neither had mutation coverage. Gain from zero: **3 mutants** | 1 gated declaration / 8 gate sites — a **lifecycle probe**, retained per the probe rule, and re-pointed at the row's evidence surface | none required — one synchronous request, no inversion, no generation counter | **`PrintEvidence`**, which **folded in** the former standalone `PrintDocumentSnapshot` as its `document` component rather than leaving a second typed observation path | tier-1 | 7a | migrated |
| WFR-SHELL-LAYOUT | Window shell, tabs, split views, focus mode, zoom | **18 files, 9,737 physical / 9,522 production lines** (ui), re-derived in slot 7. The pre-slot-7 cell read `19 files, 8,449 lines (ui)` with the unit unstated; 8,449 matches **no** sub-partition of the file set, so it predated substantial growth. The file count moves twice and in opposite directions: `ui/sidebar/width_preset.rs` (125) joins, per slot 5b; and **`ui/properties_panel/**` (333) leaves**, because slot 7 resolved its double attribution in favour of the [no-coordination-tier list](#surfaces-with-no-coordination-tier) — it declares 2 `pub fn`s, 0 test seams, and has exactly one production caller (`documents.rs`, inside `refresh_status_bar`), and no shell stage order calls it | `win.toggle-sidebar`, `win.toggle-properties`, `F9`, `win.toggle-focus-mode`, `win.new-tab`, tab actions, breakpoints, resize | **relocated, and the row no longer owns it.** the former ui/window/policy.rs moved to `crates/lushtext-ui/src/ui/window/geometry/policy.rs` when `WFR-SHELL-GEOMETRY` took its role home in slot 7b. **Relocation parity measured from the tool on both sides: 81 mutants before, 81 after** — read at the old path from a clean worktree at `69f78b09` and at the new path in this tree, with the file byte-identical apart from visibility keywords. The cell's earlier figure of **80** was stale by one and is corrected here; slot 7a's gain-from-zero claim (0 -> 80 when `adaptive_shell.rs` was renamed into the convention) stands as its own separate figure and is not restated as parity | **48 gated declarations and 82 `test-utils` gate sites**, re-derived in slot 7 against the pre-slot-7 cell's `11 fns, 47 sites` — **low by 37 declarations, a 4.4x understatement** — plus 1 override static. **Cause, which matters more than the number:** slot 3b assigned `ui/open_popover/**` and `ui/window/recent_open.rs` to this row when it found they appeared in no row's file set, and **the seam cell was never re-derived after the assignment**. The recent-documents surface alone carries 26 declarations and 37 sites, more than every other surface in the row combined. Note also that `ui/window/mod.rs` has 11 gate sites and **0** declarations because it gates *re-exports*, so a merged "sites" metric double-counts them | **the `none` claim is contradicted by slot 7's trace**: the row's files already hold at least four unnamed freshness/identity values (`CloseSafetyEditorFingerprint` with its `close_discard_fingerprints_are_current` predicate, `CloseSavePipeline`, `GuardedFileIndexBuildOutcome`, `GuardedReplaceApplyResult`/`GuardedUndoResult`) and at least six worker completion seams | none needed | **tier-3**, re-derived in slot 7a against the pre-slot-7 cell's `tier-1`: the row's files own tab close and delete-driven close (where slot 7's confirmed data-safety defect lived), `dialogs.rs` owns the confirmed-close coordination contract, and `startup_data.rs` gates the format-upgrade preflight. A row that owns tab close is not tier-1 | 7b | superseded — **by the seven rows below**, in slot 7b. The label is new: slot 7a resolved this was never one workflow, and none of `pending`, `migrated`, `exempt`, `deferred`, `cross-cutting`, or `partially-conforming` describes a row that was **replaced** — `exempt` and `cross-cutting` both claim the code is deliberately unmigrated, and `deferred` is transitional. `superseded` was added to `KNOWN_STATUS_LABELS`, `SETTLED_STATUSES`, and `TERMINAL_NON_MIGRATING_STATUSES` in `scripts/check-workflow-boundaries.py`, with its own self-test arm proved by deliberate red. **Superseded by:** `WFR-TRANSIENT-DISMISSAL`, `WFR-FOCUS-MODE`, `WFR-EDITOR-MEMORY-EVICTION`, `WFR-RECENT-DOCUMENTS`, `WFR-SHELL-GEOMETRY`, `WFR-TAB-STRIP`, `WFR-STARTUP-PREFLIGHT`. The row is retained rather than deleted so its history stays readable: its evidence and the four contested-file verdicts are in `openspec/changes/archive/2026-08-28-complete-residual-workflow-readability/tasks.md` Appendix A.4 |
| WFR-TRANSIENT-DISMISSAL | Escape and click-away dismissal of shell-owned transient surfaces | **4 files, 691 physical / 566 production** in `ui/window/transient_dismissal/**` (facade 199, policy 265 raw of which 125 are co-located tests, evidence 70, surfaces 157). Replaces the 202-line retired ui/window/transient_surfaces.rs. The row **grew**, which the thin-row test asks about and which is justified in slot 7b's appendix A.2: the ladder's order was previously expressible only by reading five interleaved `if` blocks and carried **zero** mutation coverage **`drill-down-palette-categories`:** the ladder gained one input, `TransientSurfaceState::command_palette_category_shown`, and one outcome, `TransientDismissal::CommandPaletteCategory`, so the palette gives up one level per Escape (its category view before itself); the palette reports every Escape it consumes in its entry through `connect_escape_consumed`, which latches the child-handled flag for a leave as for a close. | `Escape` anywhere in the shell; a primary pointer press outside the command palette | `crates/lushtext-ui/src/ui/window/transient_dismissal/policy.rs` | 0 inspection declarations before; 2 pre-existing actuation seams preserved, 0 added | **done**: `TransientSurfaceState` — five same-typed booleans, the archetype case for a value renamed while crossing a seam; a swapped `primary_menu_active`/`notes_menu_active` pair was invisible to every existing test | `TransientDismissalEvidence` via `transient_dismissal_evidence()`; `test-utils`-gated, no automation projection | tier-2 | 7b | migrated |
| WFR-FOCUS-MODE | Focus Mode chrome suppression and readable-column margins | **4 files, 870 physical / 754 production** in `ui/window/focus_mode/**` (facade 338, policy 223 raw of which 116 are co-located tests, evidence 98, chrome 211). **Policy re-measured by `extend-kani-to-pure-policies` (design D10), same method (lines before the `#[cfg(test)]` module): 225 raw / 109 production before, 303 raw / 156 production after (+47, the relocated `readable_column_margin` and its two constants), 147 test lines**; still 4 files | `win.toggle-focus-mode`, `win.set-focus-mode`, the affordance, `Escape` after transient dismissal | `crates/lushtext-ui/src/ui/window/focus_mode/policy.rs`. **Gained `readable_column_margin`** (design D10 of `extend-kani-to-pure-policies`): the readable-column margin was an unlisted whole-pixel decision in the called presentation surface `ui/editor_page/focus_mode.rs`, shared with the Markdown preview's `widgets.rs`; it now takes Pango units and is integer (`div_euclid` in `i64`), bit-exact with the `f64` form it replaced, whose reference stays in that surface's tests. The module forbids `clippy::float_arithmetic` and `clippy::disallowed_methods` | 0 inspection declarations remain; 0 actuation seams added | **done**: `FocusModeEntry` + `FocusModeRestore` — what the mode borrowed on entry and must give back on exit, which is what makes "restores only what it borrowed" assertable | `FocusModeEvidence` via `focus_mode_evidence()`; `test-utils`-gated, no automation projection | tier-2 | 7b | migrated |
| WFR-EDITOR-MEMORY-EVICTION | Bounded editor-memory eviction and its continuation | **4 files, 953 physical / 801 production** in `ui/window/editor_memory_eviction/**` (facade 333, policy 295 raw of which 152 are co-located tests leaving 143 production, evidence 161, execution 164), extracted from two discontiguous ranges of the 856-line retired ui/window/focus_indexing.rs (**407** production lines, re-derived; the inherited ~590 had absorbed the focus-restoration block between the two ranges) | tab selection, editor load and save completion, memory-policy change, the bounded idle continuation | `crates/lushtext-ui/src/ui/window/editor_memory_eviction/policy.rs` | **8 before -> 2 after**, re-derived from the tree rather than carried: the retired ui/window/focus_indexing.rs declared 8 `*_for_test` functions for this story, and **6 of them were observation accessors** (`editor_memory_evaluation_count`, `_full_scan_count`, `_incremental_total`, `_reconciles`, `_outcome`, `_eviction_dispatch_count`) now retired into `EditorMemoryEvictionEvidence`. The **2 race-injector actuation hooks** (`set_before_editor_memory_eviction_hook_for_test`, `set_after_...`) are what actually crossed the move unchanged; **0 actuation seams added**. An earlier revision of this cell read *"8 test seams carried across the move unchanged"*, which was the pre-migration count restated as a post-migration one — the seam cell contradicted this row's own evidence surface, whose module doc says it replaced six single-counter accessors | **done**: the eviction generation identity, carried across the move without changing timing | `EditorMemoryEvictionEvidence` via `editor_memory_eviction_evidence()`; `test-utils`-gated | tier-3 | 7b | migrated |
| WFR-RECENT-DOCUMENTS | Reopen or forget a recently opened document | **7 files, 2,140 physical / 2,069 production**: canonical role home `ui/open_popover/**` (1,780 physical / **1,709** production across 5 files — facade 252, policy 153 raw of which 71 are co-located tests leaving 82 production, evidence 397, imp 892, item 86) plus the nested window half `ui/window/recent_documents_journal.rs` (215) and `ui/window/recent_open.rs` (145), neither of which carries a co-located test module. Components sum exactly: 252 + 82 + 397 + 892 + 86 + 215 + 145 = 2,069. Re-derived after the review pass under the same predicate the disposal row states; the earlier cell recorded `policy.rs` at 183 raw / 96 production, which no revision of the file has ever measured. The pre-7b attribution put all of this under `WFR-SHELL-LAYOUT`, which slot 3b assigned without re-deriving the row's cells | the header Open menu button, `win.open-recent`, `Ctrl+K`, `win.set-open-popover-query`, a recent row's activation or remove button, the chooser button | `crates/lushtext-ui/src/ui/open_popover/policy.rs` — the two empty-state copies (an empty history and an over-filtered list look alike on screen and say different things), the announced list value text, and the skip-while-invisible rebuild rule | **26 gated declarations across 37 sites retired to 11 — and the 11 is the honest number, not a smaller one.** (This counts gated declarations at **any** visibility; the programme record's `*_for_test` ratchet counts `pub`/`pub(crate)` only and reads this row as 23 -> 11. Two predicates, two numbers, neither merged into the other.) 14 observation accessors folded into the evidence surface, the row's **ungated** `window.imp().recent_documents.loading` read in the widget test closed, and 2 imp-level inspection helpers removed. What remains is **11 test entry points, every one actuation or a widget handle, none an observation getter**: 2 setters (`set_search_text_for_test`, `set_list_scroll_value_for_test`), 5 widget handles for AT-SPI audits and event emission, `row_layout_snapshot_for_test` (a **class constant**, an associated function taking no instance — moved off the evidence surface because building it constructed eight GTK widgets per read), and 3 journal drives (`set_recent_documents_for_test` plus `remove_recent_document_for_test` and `merge_loaded_recent_documents_for_test`, the last two added so the reentrancy proof could drive **every** mutable-borrow path including the startup-merge branch a stale generation guards). **2 actuation seams added, counted and justified individually** rather than absorbed into a smaller headline | none required — the workflow's cross-boundary values are a `Vec<RecentDocumentRow>` one way and a `PathBuf` the other; neither is a bundle, and reifying either would invent a parallel shape | `OpenPopoverEvidence` via `open_popover_evidence()` and `RecentDocumentsJournalEvidence` via `recent_documents_journal_evidence()` — **two accessors because the workflow spans two GObjects** and a bare popover exists in tests with no window, the shape `WFR-WORKSPACE-TREE` established for a nested role home. `test-utils`-gated, no automation projection | tier-3 | 7b | migrated |
| WFR-SHELL-GEOMETRY | Adaptive shell geometry: the workspace and properties surfaces | **4 files, 1,703 physical / 1,176 production** in `ui/window/geometry/**` (facade 240, policy 828 raw of which 527 are co-located tests leaving 301 production, execution 490, evidence 145). Components sum exactly: 240 + 301 + 490 + 145 = 1,176. **Re-derived by `extend-kani-to-pure-policies`, which restructured the policy to whole pixels** (one tool, excluding `#[cfg(test)]` and `#[cfg(kani)]` items, reproducing 1,176 on the pre-change tree): **4 files, 1,789 physical / 1,236 production** — policy 840 / 347 (the `PaneShare` type and its constructors), execution 564 / 504 (`split_fraction`, the one fraction division, and its unit test), facade 240 and evidence 145 unchanged. The new `policy/kani_proofs.rs` is verification code and counted in neither figure. **Re-derived by `extend-closed-loop-geometry-verification`, which moved the allocation-time reconciliation decision into the policy** (same tool, excluding `#[cfg(test)]`, `#[cfg(any(test, kani))]`, and `#[cfg(kani)]` items, which reproduces 240 / 347 / 504 on the pre-change files): **4 files, 2,256 physical / 1,408 production** — policy 1,253 / 467 (`RenderedShellState`, `ShellWrite`, `ShellReconciliation`, `plan_shell_reconciliation`; the growth in physical lines is mostly the characterization tests and the exhaustive plan-versus-reference check), execution 614 / 554 (the plan's reader and applier, and the properties breakpoint's `apply`/`unapply` handlers that replaced its `layout-name` setter), facade 244 / 242 (the `kani_proofs` declaration and its table row), evidence 145 unchanged. The new `crates/lushtext-ui/src/ui/window/geometry/kani_proofs.rs` (817 lines) is the breakpoint-loop model, verification code under `cfg(kani)`, counted in neither figure. **Re-derived by `bound-window-construction-dispatch`** (same tool, reproducing 2,256 / 1,408 on the pre-change files): **4 files, 2,664 physical / 1,621 production** — policy 1,601 / 620 (`SplitViewRestoreFacts`, `SplitViewPersistIntent` (dropped by the simplify pass), `SplitViewRestorePlan`, `plan_split_view_restore`; the pre-plan transcription `legacy_split_view_restore` is `cfg(any(test, kani))` and counted in neither figure), execution 657 / 597 (`split_view_restore_facts` reduces the two stored-fraction comparisons to booleans, `plan_split_view_restore` hands the persist set to the settings writer, and both restores apply the plan; `migrate_split_view_settings` is gone), evidence 162 / 162 (the `window_construction` field), facade 244 / 242 unchanged. **Re-derived again by the change's simplify pass**, which dropped the plan's persist set (the settings writer's change-only filter already decides what reaches the backend) and the unused restored-width fact (same tool, reproducing 1,601 / 620 and 657 / 597 on the pre-pass files): **4 files, 2,480 physical / 1,545 production** — policy 1,438 / 565, execution 636 / 576 (`split_view_restore_facts` snaps the stored workspace fraction; `plan_split_view_restore` hands the values the pre-plan code wrote to the writer), evidence 162 / 162 and facade 244 / 242 unchanged. The window-construction recorder `crates/lushtext-ui/src/ui/window/construction.rs` (202 / 202) is cross-cutting coordination with no role, outside this row's file set; the evidence surface projects it. Plus the two GTK adapter halves that stay behind by necessity: `ui/window/imp.rs`'s `size_allocate` vfunc and `constructed()` wiring, and `ui/window/actions.rs`'s two toggle action bodies **`first-frame-window-shell` (C4b, 2026-10-28), re-derived with the same tool:** facade 244 → 247 physical / production (+3: two editor-focus restorations reveal the staged content first, `ensure_composed`); policy 1,438 / 603, execution 636 / 576 and evidence 162 / 162 unchanged. The breakpoints are still installed before map (now in composition stage C), so the breakpoint-loop Kani model is unchanged. | `win.toggle-sidebar`, `win.set-sidebar-visible`, `win.toggle-properties`, `win.set-properties-visible`, `F9`, window resize, breakpoint transitions, restore at construction | `crates/lushtext-ui/src/ui/window/geometry/policy.rs` — relocated from the former ui/window/policy.rs with **81 -> 81 mutation parity measured from the tool on both sides**. Kani-proved by `extend-kani-to-pure-policies` in the harness module `policy/kani_proofs.rs` (verification code under `cfg(kani)`, outside the mutation scope and every size figure): layout exclusivity and requested-only rendering, the sheet/breakpoint agreement, breakpoint monotonicity, and positive pane shares, for every `i32` width, preset, and intent. **`extend-closed-loop-geometry-verification` added `plan_shell_reconciliation`** (with `RenderedShellState`, `ShellWrite`, `ShellReconciliation`): the writes `execution::sync_secondary_surfaces` and `sync_properties_breakpoint` used to decide inline — layout name, compact slot, both `show-sidebar` values, sheet `open`, threshold reinstall — as `Option` writes in the adapter's order, applied by execution, focus restoration staying there. Pure-policy consumers of the plan: **1 owning workflow** (this row: execution's two call sites) plus the breakpoint-loop model `crates/lushtext-ui/src/ui/window/geometry/kani_proofs.rs`, which drives the real `derive_adaptive_shell_layout` and plan under a ledger-cited (A14–A18) Adwaita envelope and found two defects, both fixed failing-first: the properties breakpoint's `layout-name` setter flapped the layout inside one allocation under text scaling (the breakpoint now only triggers the reconciliation), and the Open-button breakpoint uncollapsed the workspace at text scales of 1.6 and up (it now sets `collapsed = true` too). Mutation, scoped to `policy.rs`: **80 mutants (66 before the plan, 14 in it), 69 caught, 11 unviable, 0 missed**. **The policy became whole-pixel in the same change** (maintainer decision): it returns whole-sp widths and `PaneShare { width_sp, of_sp }` values instead of `f64` fractions, the breakpoint is the exact integer ceiling, a rebased-properties floor that could never bind was dropped, and the one division into a split-view fraction moved into `execution.rs` as `split_fraction` (a coordination-side boundary conversion, unit-tested finite and in (0, 1]); `policy.rs` denies `clippy::float_arithmetic`. The row's cross-cutting `ui/sidebar/width_preset.rs` gained `width_preset/kani_proofs.rs`, one decision fix (a non-finite stored fraction resolves to `Comfy`, not `Large`, failing-first), and the same whole-pixel rewrite (`from_fraction` by comparison against the 0.25 and 0.35 midpoints, whole-sp `clamped_width_sp`, `effective_fraction` removed); the width-preset module stays outside this row's file set (it is a cross-cutting value), so the re-derivation in the size cell covers `ui/window/geometry/**` only. **`bound-window-construction-dispatch` added `plan_split_view_restore`**, which replaced `migrate_split_view_settings` and the two restores' unconditional writes: a pure, whole-pixel plan from float-free stored facts (the stored workspace fraction is snapped to its preset in `execution.rs`), returning the intents, the preset, and both `PaneShare`s; the adapter hands the values the pre-plan code wrote to the settings writer, whose change-only filter drops those the store holds. Kani (`policy/kani_proofs.rs`, `split_view_restore_plan_matches_the_pre_plan_restore`) proves it equal to the pre-plan transcription for every `i32` width and fact combination, the default preset on a fresh profile, and properties hidden after migration | 1 inspection declaration retired (`workspace_sidebar_transition_pending_for_test`) into the evidence surface; 0 actuation seams added | **done**: `AdaptiveShellInputs` — constructed once per reconciliation and validated as a unit by the policy module | `ShellGeometryEvidence` via `shell_geometry_evidence()`. Its `persisted_workspace_fraction` / `persisted_properties_fraction` fields are the point: they make the allocation-path persistence rule **assertable** for the first time, where it was previously checkable only by reading the code or watching an animation stutter in the installed Flatpak. `bound-window-construction-dispatch` added `window_construction` (`WindowConstructionEvidence`: startup, construction and first-frame spans, the largest dispatch before the first frame, stage counts, the settings writer's counters; integers only, projected into the automation snapshot). Since the settings writer, the two persisted fractions read the writer's shared delayed instance, so they report the value LushText persists (flushed after the first frame), and their meaning for consumers is unchanged: an allocation tick never moves them | tier-3 — visual-sensitive, two named pixel invariants and the workspace-sidebar animation matrix | 7b | migrated |
| WFR-WINDOW-COMPOSITION | Staged window composition: `open`/`activate` to a composed window in bounded dispatches (`first-frame-window-shell`, C4b; `shorten-window-content-fill-in`, C4c) | **6 files, 1,901 physical / 1,635 production** in `ui/window/composition/**` (facade 114, policy 656 raw of which 266 are co-located tests leaving 390 production, execution 854, evidence 119, seams 56, test_policy 102; components sum exactly: 114 + 390 + 854 + 119 + 56 + 102 = 1,635), **re-derived for C4c** after its review and simplify passes (C4b's cell: 1,732 / 1,509); counted as the other rows are, lines before the `#[cfg(test)]` module. **`investigate-first-keys-without-frames` (2026-11-02), re-derived with the same counting: 6 files, 1,952 physical / 1,680 production** — facade 114 → 125 (narrates the activation's keyboard handoff and the new `after_content` resumption point), execution 854 → 894 (`after_content_revealed` and its queue, run in stage B1's reveal and dropped at teardown; the batch's `activation_opened_here`, so only a batch that added or selected a page in this window hands off); every other module unchanged. The workflow additionally **calls** the cross-cutting, role-less `crates/lushtext-ui/src/ui/window/editor_focus/mod.rs` and its pure half `crates/lushtext-ui/src/ui/window/editor_focus/policy.rs` (`opened_document_takes_focus`), shared with `WFR-SESSION-RESTORE` and therefore outside this row's role home | `app.rs` `open` and `activate` (`request_window`), `LushtextWindow::new` (stage C), every forced reveal (`ensure_composed`: the sidebar and properties toggle setters, editor-focus paths, editor search and preview actions), the startup gate's held activation opens | `crates/lushtext-ui/src/ui/window/composition/policy.rs`: the stage order, which stages a window schedules, forced chains, the painted-frame decision and the reveals one dispatch runs (`scheduled_reveals_now`, C4c), the activation turn size (the session restore's `SESSION_RESTORE_PAGES_PER_TURN`, read, not copied) | 0 inspection getters; 3 test-only seams in `test_policy.rs` (`set_composition_collapsed_for_test`, `set_composition_hold_before_for_test`) and the actuation `release_composition_hold_for_test` | **done**: `PendingWindowRequest` (files, the application hold, the request time) crosses the handler, W, C and B1; `CompositionPlan` + `FramePaintedFacts` → `frame_painted_decision` is the Ticket + Facts + predicate shape | `CompositionEvidence` via `LushtextWindow::composition_evidence()`, always compiled (C4c added `activation_shown_us`; its three driven proofs re-run over it): projected into `WindowConstructionEvidence` (the snapshot's `window_construction`) and, through the cheap accessor `composition_blocks_readiness`, into the `window-composition` readiness blocker | tier-2 | none | migrated |
| WFR-SETTINGS-WRITES | Coalescing GSettings writer: every LushText settings read, binding, subscription and write | **2 files, 606 production lines**: `crates/lushtext-ui/src/ui/settings_writes.rs` 306 / 306 and `crates/lushtext-model/src/persistence/settings_write_batch.rs` 400 / 300 (counted with the same tool as `WFR-SHELL-GEOMETRY`) **`first-frame-window-shell` (C4b, 2026-10-28), re-derived with the same tool:** no line changed (`settings_writes.rs` 327 / 327, `settings_write_batch.rs` 403 / 302); the meaning of "the first presented frame" the writer waits for is now the window's first composition frame (F1), which comes earlier than before. **`shorten-window-content-fill-in` (C4c, 2026-10-29), re-derived:** `settings_writes.rs` 331 / 331 (+4: the `flushing_allowed` evidence field), `settings_write_batch.rs` unchanged (403 / 302). The first-frame gate now opens on the first frame painted while the window is **mapped** (the construction watcher skips the unseen frame a realize alone runs, ledger A51); before C4c it opened on that unseen frame. The first flush is still a persistence window and a `LOW` idle after it. | every `settings_writes::set_*` / `reset` call (window size and maximized notify handlers, sidebar, properties, preview and search-panel toggles, colour scheme, zoom, invisible characters, the boolean setting-toggle actions, excluded names, Preferences), the split-view restore plan, the first presented frame, the last window's confirmed close, application shutdown | `crates/lushtext-model/src/persistence/settings_write_batch.rs` (the per-key pending/in-flight/persisted machine, Kani `settings_write_batch/kani_proofs.rs`), consumed only by the writer | 0 | none needed: the shared delayed `gio::Settings` instance is the overlay every reader shares (ledger A39, A41) | its counters are projected through `ShellGeometryEvidence::window_construction` and the automation snapshot's `window_construction`; no surface of its own | tier-2 | none | cross-cutting — coordination with no role (`bound-window-construction-dispatch`); `invowk cmd check settings-writes` keeps every write and every application settings instance inside it |
| WFR-FONT-ZOOM | Editor font and zoom as CSS classes on the font-following widgets | **2 production files + 1 `kani_proofs.rs`, 1,131 production lines**: `ui/font_zoom.rs` (875), `ui/font_zoom/policy.rs` (256 of 448 non-`#[cfg(test)]`), and `ui/font_zoom/policy/kani_proofs.rs` (119 `#[cfg(kani)]`) (`scope-font-zoom-restyle`, updated in `zoom-indicator-and-gesture-controls` and `harden-zoom-minimap-and-glyph-rendering`) | the `zoom-level`, `use-system-font`, `custom-font` and desktop `monospace-font-name` change handlers in `ui/theme.rs` (`Manual + gtk-hint-font-metrics` A138), and every registration: the editor surface (`ui/editor_page/imp.rs`), the Markdown preview surface (`ui/markdown_preview/imp.rs`), zoomable `.monospace` views (`follow_editor_font_monospace`), and unzoomed chrome labels (`apply_unzoomed_monospace` for search results and file peek headers); `sourceview5::Map` keeps fixed `BuilderBlocks` CSS (`ledger A139`) | `crates/lushtext-ui/src/ui/font_zoom/policy.rs` + `kani_proofs.rs` (zoom set/lattice, surface role disposition, emission predicates, chrome rules; Kani-proved in `core-geometry-policies`), consumed by `ui/font_zoom.rs` | 0 | none needed: the generation and the zoom class are the identity a swap checks, owned by the registry | `font_zoom::evidence()` (`FontZoomEvidence`: registrations, live, chrome_live, swaps, chrome_swaps, last swap widgets and µs, provider loads, current/chrome/pending classes), read by `tests/widget/font_zoom.rs` | tier-2 | none | cross-cutting — coordination with no role; `invowk cmd check font-zoom-registration` enforces helper use and minimap exclusion |
| WFR-TAB-STRIP | Tab pin, reorder, and bulk close | **5 files, 1,046 physical / 958 production** in `ui/window/tab_strip/**` (facade 217, policy 223 raw of which 88 are co-located tests leaving 135 production, close\_execution 241, evidence 140, surfaces 225). Components sum exactly: 217 + 135 + 241 + 140 + 225 = 958, taking the whole of the retired ui/window/tabs.rs (634) plus the close/delete half of `ui/window/documents.rs` (`close_tab_for_path`). **The remainder of `documents.rs` is not this row's**: it is *called* by `WFR-DOCUMENT-SAVE` and `WFR-DOCUMENT-LOAD`, which both already record it as a neighbour they call and do not own | the tab context menu's five actions, `AdwTabView`'s close request and detach, sidebar delete and directory removal | `crates/lushtext-ui/src/ui/window/tab_strip/policy.rs` — the pinned-segment invariant and every rule that follows from it | 0 inspection declarations before **and** after; the evidence surface is a **gain from zero**. 0 actuation seams added, so slot 5b's budgeted seam stays unspent | **done**: `TabLayoutEntry` — the value the GTK adapter and the pure policy both name, so every eligibility and move bound is decided over a `[TabLayoutEntry]` rather than over live pages | `TabStripEvidence` via `tab_strip_evidence()`; `test-utils`-gated, no automation projection | tier-3 | 7b | migrated |
| WFR-TAB-OVERFLOW-NAVIGATION | Tab-strip overflow: scroll buttons, the post-restore selection reveal and the All Tabs list | **11 files, 3,440 production lines** in `ui/window/tab_overflow/**`, re-derived from the code by `tab-strip-overflow-navigation` group 3 (non-`#[cfg(test)]` lines): facade 168, policy 418 (731 with its co-located tests), watch 455, scroll execution 471, controls 214, evidence 184, test policy 52, `all_tabs.rs` 316, `all_tabs_popover/mod.rs` 138, `all_tabs_popover/imp.rs` 593, `all_tabs_popover/item.rs` 431. **Re-derived again on 2026-11-19 with the same rule (each file's lines before its `#[cfg(test)] mod`, which reproduces 3,440 at `aeac1a3c`): 11 files, 3,627 production lines** — facade 174, policy 454 (807 with its tests), watch 479, scroll execution 561, controls 220, evidence 186, test policy 52, `all_tabs.rs` 309, `all_tabs_popover/mod.rs` 138, `all_tabs_popover/imp.rs` 615, `all_tabs_popover/item.rs` 439. Of the 187-line growth, 107 came with the simplify and review commits (3,547 at `ebf932ae`) and 80 with the selected tab's in-view reading (`tab_in_view`, the tab lookup and `selected_tab_in_view`, its evidence field and module docs). **Re-derived after the programme template's `/simplify` stage (same rule): 11 files, 3,630 production lines** — facade 173, watch 473, scroll execution 566, evidence 187, `all_tabs_popover/imp.rs` 624, `all_tabs_popover/item.rs` 434, the other five unchanged; the +3 is the net of facade −1, watch −6, scroll execution +5, evidence +1, `all_tabs_popover/imp.rs` +9 and `all_tabs_popover/item.rs` −5: the shared `stop_tab_scroll` and `truncate_rows`, the popover's two pending reads, module-doc reflows and an import, net of the code they replaced. **Re-derived after the template's apply stage (same rule, working tree of the apply commit): 11 files, 3,906 production lines** — facade 178, policy 648 (1,218 with its tests), watch 538, scroll execution 534, controls 223, evidence 187, test policy 52, `all_tabs.rs` 333, `all_tabs_popover/mod.rs` 139, `all_tabs_popover/imp.rs` 637, `all_tabs_popover/item.rs` 437. Of the +276: policy +194 (the controls' plan `plan_overflow_controls` with its inputs and plan values, the selection reveal's per-frame step `reveal_frame` and its two constants moved out of scroll execution, the reveal's readiness bound, the folder label, the popover's copy), scroll execution −32 (the reveal's state machine left for policy; the pinned scroller's overflow read stays), watch +65 (the pointer-over-group tracking for the wheel observer, `pause_step`, the actions' sync after registration, the plan's use, the focus-restore generation), `all_tabs.rs` +24 (the focus restore's cancellation and generation, the absolute folder for the filter), and +25 across the facade's action-constant re-exports, `controls.rs`, the popover (its `test-utils`-gated facts) and its row. **Re-derived after the template's second `/simplify` stage (same rule, working tree): 11 files, 3,909 production lines** — watch 547, scroll execution 528, the other nine unchanged; the +3 is the net of watch +9 (the state's `controls` and `pinned_overflows` reads and the strip-input yield, each with its doc comment, net of the copies they replaced) and scroll execution −6 (its copy of the pinned scroller's overflow read). **Re-derived after the template's second apply stage (same rule, working tree of the apply commit): 11 files, 3,947 production lines** — facade 181, policy 651 (1,221 with its tests), watch 540, scroll execution 540, `all_tabs_execution.rs` 349, `all_tabs_popover/imp.rs` 648, the other five unchanged. `all_tabs_execution.rs` is `all_tabs.rs` renamed and reclassified: the row had declared it a called presentation surface although it owns stage 6's re-snapshot `Debounce`, the generation-guarded focus restore and the per-page handlers, which are coordination. The +38 is facade +3 (stage 6's Escape latch, the `test-utils`-gated lookup re-export), policy +3 (the scroller-neutral `strip_overflows`, formerly `unpinned_overflows`, and the `StripScrollExtent` docs), watch −7 (the pinned scroller's overflow read left for scroll execution, net of the yield's fuller doc), scroll execution +12 (that read, beside `current_extent`), `all_tabs_execution.rs` +16 (its coordination module doc and the search entry's Escape latch) and `all_tabs_popover/imp.rs` +11 (the close's release of a pending announcement and of the snapshot). The row also touches, without owning: `ui/window/actions.rs` (five action entries, one accelerator), `ui/window/documents.rs` (the reconcile request at the projection terminal and its resume after an unpublished batch), `ui/window/imp.rs` (the state field, install, dispose, and the selected-page handler's early return for the reveal), `ui/window/session_restore/admission.rs` (the reveal request at the restore terminal), `ui/automation.rs` (blocker, workflow event, `window.tab_strip` with `selected_tab_in_view`, `surfaces.all_tabs_popover_visible`, the active transient surface, visual surfaces); the shared `ui/list_growth.rs`, `ui/list_retirement.rs` and `ui/row_text/` are cross-cutting and stay with their owning rows | `win.scroll-tabs-back`, `win.scroll-tabs-forward`, a press and hold on either scroll button, `win.toggle-all-tabs` (`Ctrl+Shift+O`), `win.set-all-tabs-visible`, `win.set-all-tabs-query`, the All Tabs button | `crates/lushtext-ui/src/ui/window/tab_overflow/policy.rs` — whole pixels (`forbid`, ceiling 0): overflow, the controls' hysteresis and frozen hold, reading-order enablement, the step target, group attachment, the controls' plan (`plan_overflow_controls`: the fail-closed availability and no scroll action enabled while its button is hidden), the selection reveal's per-frame step and readiness bound (`reveal_frame`, `reveal_holds_readiness`), the focus hand-off, the All Tabs visibility, whether the selected tab is in view (`tab_in_view`), ranking (`rank_all_tabs`) and highlight, the folder label (`all_tabs_folder_label`), its copy and bounded row names; consumers: `watch.rs`, `scroll_execution.rs`, `controls.rs`, `all_tabs_execution.rs`, `all_tabs_popover/imp.rs` and the `all_tabs_filter_1024` bench | 0 inspection declarations; 1 configuration seam, `set_tab_overflow_test_timing` in `crates/lushtext-ui/src/ui/window/tab_overflow/test_policy.rs` (`test-utils`); 0 actuation seams | `StripScrollExtent` (the adjustment rounded once into whole pixels), `OverflowFacts` (what the reconcile reads from the bar), `OverflowControlsInputs` / `OverflowControlsPlan` (what the reconcile plans from and publishes), `RevealProgress` (where the reveal stands between frames) and `AllTabsCandidate` (what the filter reads of one tab), in `policy.rs` | `TabOverflowEvidence` via `tab_overflow_evidence()`; `test-utils`-gated, a view of the production `TabOverflowState` (and the popover's `AllTabsPopoverFacts`) that the `tab-overflow` readiness blocker and `window.tab_strip` read too, so no `EVIDENCE_PROJECTIONS` entry | tier-1 | `tab-strip-overflow-navigation` | migrated |
| WFR-ZOOM | Global zoom controls, status-bar indicator & linger, Focus Mode zoom pill, `Ctrl+Scroll` & two-finger pinch, proportional Markdown preview scaling | **Re-derived by `smooth-minimap-viewport-zoom`: 6 files, 1,600 production lines** in `ui/window/zoom/**` (non-`#[cfg(test)]` lines; graduated from the retired ui/window/zoom.rs, 165 lines): facade `mod.rs` 98, `policy.rs` 487 (756 with `#[cfg(test)] fn is_interactive` and co-located unit + proptest tests), `execution.rs` 607 (signal-order deduplication via `ZoomRuntime::minimap_sync_zoom` handing off zoom transitions to `WFR-MINIMAP`'s coalesced `zoom_settle`), `evidence.rs` 162, `test_policy.rs` 89, and **called presentation surface** `crates/lushtext-ui/src/ui/window/zoom/controls.rs` 157. Also touches without owning: `ui/font_zoom/policy.rs` and `ui/font_zoom.rs` (cross-cutting `WFR-FONT-ZOOM`: `.tab-content-preview-surface` `> text` percentage rules and `follow_preview_zoom`), `ui/editor_page/minimap/` & `ui/editor_page/overscroll.rs` (active-tab resync after zoom paint), `ui/automation.rs` (`surfaces.zoom_level`), `ui/status_bar/` (`zoom_revealer`/`zoom_button`/`zoom_separator`), `ui/markdown_preview/imp.rs` (`follow_preview_zoom`, surface gestures, `queue_code_block_width_refresh`), `ui/editor_page/imp.rs` (surface gestures), `ui/window/imp.rs`, `ui/window/documents.rs`, `ui/window/editor_focus/mod.rs`, `ui/window/focus_mode/mod.rs`, `ui/window/composition/execution.rs`, and Blueprint templates `resources/ui/status-bar.blp`, `resources/ui/window.blp`, and `resources/ui/shortcuts.blp` | `win.zoom-in` (`Ctrl++`), `win.zoom-out` (`Ctrl+-`), `win.zoom-reset` (`Ctrl+0`), primary menu `[−] [100%] [+]` controls, status-bar zoom indicator click, `Ctrl+Scroll`, two-finger pinch (`GtkGestureZoom`) on `LushtextEditorPage` and `LushtextMarkdownPreview` | `crates/lushtext-ui/src/ui/window/zoom/policy.rs` — whole-pixel / integer milli-unit (`forbid`, ceiling 0): indicator highlight & `100%` linger phases (`StatusZoomPhase`, `transition_on_zoom_changed`, `transition_on_tab_presence`), Focus Mode pill phase (`FocusModePillState`, `transition_on_focus_mode_changed`), `zoom_actions_enabled`, `step_zoom_by`, `accumulate_scroll_delta` (`ScrollUnit::Wheel` / `Surface`, direction reversal & horizontal leak consumption), and `quantize_pinch_zoom` (`±5%` deadzone, `±2%` hysteresis); consumers: `execution.rs`, `controls.rs`, `evidence.rs`, `test_policy.rs`, `ui/status_bar/mod.rs` | 0 inspection declarations; 1 configuration seam `set_zoom_test_timing` in `crates/lushtext-ui/src/ui/window/zoom/test_policy.rs` (`test-utils`); 0 actuation seams | `ZoomTransitionPlan`, `ScrollAccumulation`, `ZoomActionsEnabled`, `StatusZoomPhase`, `FocusModePillState`, `TimerDirective`, `TabPresence`, `FocusModePresence` in `policy.rs` | `ZoomEvidence` via `zoom_evidence(&LushtextWindow)` (`test-utils`-gated; side-effect-free, `try_get()` disposal-honest, non-materializing) | tier-1 | `zoom-indicator-and-gesture-controls` | migrated |
| WFR-STARTUP-PREFLIGHT | App-data format preflight gating startup metadata consumers | **1 file, 624 physical lines**: `ui/window/startup_data.rs`, up from **555 / 526** (`first-frame-window-shell`) and **435 / 435** at `69f78b09` after C2 (`harden-recovery-and-format-upgrade-safety`) surfaced `FormatPlan` scan diagnostics (`"Scan Warning: …"`, `M-5`) and partial-Convert `"Backup Manifest"` rows (`M-6`). Earlier note: `ui/window/startup_data.rs` holds a bounded activation queue whose held opens join `admit_activation_files`. | app launch; a desktop or command-line activation arriving while the gate is closed | **none, and that is the conclusion rather than an omission.** The module was probed and **does** hold separable pure decisions — `startup_dialog_text`, `affected_data_summary`, `start_fresh_summary`, `metadata_title`, `format_item_count` — but their sole consumer is this gate, and the gate serves **five** other workflows, which is verbatim the cross-cutting criterion in `.agents/rules/workflow-convention.md`. They stay, and the probe's finding is recorded rather than a local `policy.rs` being manufactured | 0 gated declarations, 0 gate sites | none required — the gate's only crossing value is a `FormatPlan`, already a domain type | none required — a cross-cutting gate owes no surface; its observable state is the five workflows' own | tier-3 | 7b | cross-cutting — see [Cross-Cutting Coordination](#cross-cutting-coordination) |
| WFR-STATUS-NOTIFICATIONS | Status lane, inline alerts, notification lifecycle | **2,966 physical / 2,031 production** (ui 1,580 / services 451), re-derived by `show-document-alerts-in-preview-mode` across `ui/window/notifications/**` (now four files: facade 236, policy 227 production of 461, execution 323, evidence 81), `ui/status_bar/**`, `ui/info_bar/**`, and the shared `services/coordination/notifications.rs`, excluding each `#[cfg(test)]` module. The previous cell (2,019 / 1,288, ui 857 / services 431) predates the preview-only document alert, the announcement ledger, and the evidence surface. **Re-derived after the change's review and simplify passes** (same tool, reproducing 2,966 / 2,031 on the pre-pass tree): **3,015 physical / 2,080 production** (ui 1,629 / services 451) — facade 247, execution 347, policy 227 of 461 and evidence 81 unchanged; the rest is `ui/info_bar/**` (the render cache) and `ui/status_bar/**` unchanged | any workflow result, progress heartbeat, inline alert actions on the editor's bar or the window-hosted preview copy, a selected-tab or preview-mode change | **relocated to `ui/window/notifications/policy.rs`**: the pulse-visibility predicate, the sweep interval, and the inline-alert announcement key, text, and lane (moved out of the info-bar presentation surface, which should not decide what a screen reader hears). Gain from zero: **11 mutants**, then **29** after `show-document-alerts-in-preview-mode` added perceivability, the announce-once rule, the preview-copy plan, and the ticket predicate | **1 gated declaration / 1 gate site, re-derived as exact** — the census cell was right. **Retired to zero**: it was a test-only wrapper around a *pure* function, so its disposition was retirement onto production pure policy, not consolidation into a surface over nothing The preview-only surface added none: tests read `NotificationEvidence` and the bus views, so the count stays **zero** | **`EditorNotificationTarget`** — the census said `none`; the owner/surface pair was in fact reconstructed at four call sites from one editor owner id, which is the shape where an owner can be passed to a surface parameter unnoticed; and **`DocumentAlertProjectionTicket` + `DocumentAlertFacts` + `document_alert_projection_is_current`** (`show-document-alerts-in-preview-mode`), what the preview copy was projected for, crossing into the window's state and then into the copy's click closures | **`crates/lushtext-ui/src/ui/window/notifications/evidence.rs`** (`NotificationEvidence`): the preview copy's rendered visibility and projection ticket, the announcement ledger, and the per-surface announcement counts; `surfaces.preview_document_alert_visible` projects from it. The earlier conclusion (none needed, because the bus's production views answered everything) was retired by `show-document-alerts-in-preview-mode` | tier-1 | 7a | migrated |
| WFR-AUTOMATION-SPINE | Read-only D-Bus automation and action catalog | 5 files, 6,897 lines (ui 2,146 / model 2,195 / services 2,556) **`bound-window-construction-dispatch` (2026-10-15):** `model/automation/mod.rs` +31 and `ui/automation.rs` +22 production lines (the bounded `window_construction` snapshot object and its projection). **`first-frame-window-shell` (C4b, 2026-10-28), re-derived with the same tool:** `model/automation/mod.rs` 1,979 / 1,223 → 2,032 / 1,241 (+18 production, +53 physical with its tests) and `ui/automation.rs` 2,367 / 2,236 → 2,406 / 2,275 (+39): the composition fields of the `window_construction` snapshot object, the `window-composition` readiness blocker and the `workspace-rail` / `content-area` visual surfaces. | D-Bus method calls, `scripts/lushtext-automation.py` | **none, and that is the conclusion rather than an omission** — re-derived in slot 7b by probing `ui/automation.rs` (2,214 physical / ~2,084 production) rather than by restating the cell. The probe **did** find separable pure decisions: the bounded-snapshot privacy boundary (`bounded_snapshot_text`, `bounded_len`, and their two constants), the exported contract vocabulary (`load_state_name`, `search_mode_name`, `local_history_availability_name`, `notification_severity_name`, `active_transient_surface_name`), the readiness helpers (`included_blocker`, `readiness_result`), and the GTK-coordinate conversions. They are **cross-cutting by the criterion in `.agents/rules/workflow-convention.md`**: their sole consumer is this module, and this module serves every workflow, so the rule's 'pure policy whose only consumer is its own coordination adapter is cross-cutting when that adapter serves several workflows' applies verbatim and they stay. `model/automation/action_catalog.rs` remains domain with 3 consumers. **A finding recorded alongside:** `crates/lushtext-ui/src/ui/automation.rs` is a literal path key in the native-minimap highlight and animation predicates in both visual-proof implementations, so turning it into a directory would disarm two named pixel invariants. That is a fact about the gate, not the reason for the verdict — the verdict is the rule's own criterion — but it is recorded so a later slot reaching for the extraction knows the re-key is part of the cost | **0 gated declarations, 2 `test-utils` gate sites**, re-derived in slot 7. The pre-slot-7 cell read `2 fns, 2 sites`: there are 2 gate sites in `ui/automation.rs`, but **neither gates a `fn *_for_test` declaration**, so the cell restated the gate-site count as a declaration count — the exact merge the unit discipline forbids, in the row whose subject is projection fidelity | none required — the exported contract is the value object | **7 projections registered** in `check-automation-docs.py`'s `EVIDENCE_PROJECTIONS`, re-derived from the tuple in slot 7b rather than inherited: `window.content_search`, `window.command_palette`, `window.tabs` from `SaveEvidence` **and** from `LoadEvidence`, `window.local_history`, `window.notes`, `window.workspace`. Slot 7a's correction to 7 is **confirmed**. Slot 7b registered **none**: all six of its new surfaces are `test-utils`-gated, so production cannot read them and there is nothing to project *from*. **But the Completion Rule still bit**, and the finding is recorded rather than waved: `window.surface`'s `workspace_sidebar_visible`, `workspace_sidebar_requested`, `document_properties_visible`, and `document_properties_requested` are `WFR-SHELL-GEOMETRY`'s facts, and `surface_snapshot` was **re-deriving** them — including re-implementing the sheet-versus-pane test by comparing `properties_layout_view.layout_name()` against the literal `"sheet"`. All four now read the workflow's own production accessors, which the evidence surface also derives from, so the exported contract and the surface share **one** derivation and are identical by construction. `MinimapEvidence`'s non-registration is **re-verified, not inherited**: the ≥18 `visual_geometry.native_minimap` fields derive from live widget geometry and adjustment state, not from workflow state, so there is nothing for a workflow surface to project — a result rather than an omission, now confirmed by a second slot | tier-1 | 2a onward, incrementally per migrated workflow; terminal status decided in 7b | cross-cutting — **terminal, decided in slot 7b**. The row is not `migrated` because it has no facade, no role home, and no ordered stage sequence of its own: it is a read-only projection that every workflow feeds, advanced incrementally by **eight** slots (2a, 2b, 3a, 3b, 4, 5a, 5b, 6) before slot 7b gave it its terminal status, so **nine** slots name it in the ledger. `exempt` was rejected in advance by the design, and rightly — a row eight slots kept advancing is not what `exempt` means. (An earlier revision of this cell said "nine" and "seven" in adjacent sentences; both are replaced by the ledger count.) The **ratchet row stays open and must not be struck retired**: the recorded occurrence at `ui/automation.rs:517`/`:518` is gone (`current_readiness_failure` now iterates `window.open_editors()`), but the *reading expression* persists at **8 sites** — `:585`, `:586`, `:776`, `:777`, `:836`, `:837`, `:843`, and the chained `.imp()` read at `:2004`, which a single-line grep misses. Three measurements, kept separate: the recorded occurrence (**retired**), the reading expression (**8 sites**), and the file's total `.imp()` reads (**15**). The eight sites read the tab collection, so their owning row is now [`WFR-TAB-STRIP`](#wfr-tab-strip) |
| WFR-EDITOR-MEMORY | Editor residency and memory policy | 1 file, 469 lines (model) | consumed by editor page load/save and window focus indexing | `model/document/editor_memory.rs` (7 consumer files across 5 modules and 3 workflows → cross-cutting). Kani-proved by `extend-kani-to-pure-policies` in `model/document/editor_memory/kani_proofs.rs`; to make it checkable the selection loop now takes the least-recently-used remaining page per step instead of sorting (same prefix, pinned by a reference unit test), and the ledger's exact accounting moved into a private `ResidencyTotals` value the ledger drives | n/a | exists: `EditorResidencyLedger` | none | tier-2 | none | exempt — see [Outlier Resolutions](#outlier-resolutions) — **probe evidence recorded in slot 7b (delta 1(b)'s retroactive re-check, task 1.4).** This row predates the probe rule and had none. Probed: `model/document/editor_memory.rs` is **entirely** pure decision logic already, so there is nothing to separate out; it has **7 consumer files across 5 workflows**, so relocating it beside any one of them would leave the other four reaching across a role home; and it is in the mutation scope through `model/**` already, so the convention would add no coverage. The `exempt` resolution is confirmed on that measurement rather than inherited. Note the row's **entry-point cell is now stale in its wording**: the retired ui/window/focus_indexing.rs is now `ui/window/palette_shell.rs`, and the editor-memory half of it is `WFR-EDITOR-MEMORY-EVICTION`'s role home |
| WFR-DOCUMENT-SCALE | Document scale policy: paragraph profile, GTK-matching paragraph boundaries, edit-time paragraph watch, scale-gated presentation features, reduced-features notice, the per-paragraph wrap gate and bounded input-method surrounding text | **Re-derived by `bound-context-flip-keystrokes` (C6c, 2026-11-04): 10 files, 3,885 production lines** (physical lines before each file's `#[cfg(test)] mod tests`, `kani_proofs.rs` excluded): `model/document/document_scale.rs` 1,051 (grown since C5 by C6's per-language gates and C6b's chunked-cap variants, which the C5 figure below predates, plus C6c's `ReductionReason::EditReanalysis`), `model/document/paragraph_boundary.rs` 804, `model/document/paragraph_profile_watch.rs` 393, `ui/editor_page/document_scale.rs` 638, `model/document/paragraph_wrap.rs` 87, `model/document/surrounding_text.rs` 96, `ui/editor_page/paragraph_wrap.rs` 161, `ui/editor_page/surrounding_text.rs` 204, and two new modules: `model/document/reanalysis_pacing.rs` 200 (the pure rule of the paced re-analysis of an edit: step sizing, the allowance, Kani-proved in `core-document-scale`) and `ui/editor_page/reanalysis_pacing.rs` 251 (cross-cutting coordination with no role: the step idle at `G_PRIORITY_HIGH_IDLE - 1`, `ensure_highlight` on an empty range, the downgrade before any worker slice, ledger A85; it owns no decision). Earlier figure: **8 files, 2,779 production lines** after `explore-editing-long-paragraphs` (C5), same count: `model/document/document_scale.rs` 639 → 662 (`wrap_allowed`, `L_WRAP_EDIT`, `ScaleFeature::WordWrap`), `ui/editor_page/document_scale.rs` 524 → 546, and four new modules — `model/document/paragraph_wrap.rs` 85 (the per-paragraph wrap decision with `REWRAP_MARGIN` hysteresis), `model/document/surrounding_text.rs` 72 (the bounded surrounding-text window), `ui/editor_page/paragraph_wrap.rs` 135 (tags a long paragraph's first character from the edit after-handlers, ledger A53) and `ui/editor_page/surrounding_text.rs` 129 (blocks the text view's `retrieve-surrounding` handler and answers with the window, ledger A54); the two `ui/` modules are cross-cutting with no role and own no decision. Earlier figure: **4 files, 2,313 production lines** (re-derived 2026-10-30 as physical lines outside `#[cfg(test)]` modules, `kani_proofs.rs` excluded; the earlier 2,078 used another count): `model/document/document_scale.rs` 639 (of which the `cfg(any(test, kani))` frozen `retired_byte_tiers` reference is ~70), `model/document/paragraph_boundary.rs` 758 (the SIMD break search, backward slice end and paragraph-granular profile, each with its `cfg(kani)` reference form), `model/document/paragraph_profile_watch.rs` 392, `ui/editor_page/document_scale.rs` 524. Added by `document-scale-policy` (C1), which retired the byte-only `FileSizeCheck` module (services/file_limits.rs) | load publish (`begin_document_scale_session`), save accept (`join_saved_document_scale`), buffer-replacement terminals (`join_installed_profile`), the buffer's `insert-text` and `delete-range` signals (after-handlers in `ui/editor_page/document_scale.rs`), and byte-only callers (`DocumentScale::for_total_bytes`: file peek, bookmark excerpts, draft availability, the local-history journal) | **none owned, and that is the conclusion rather than an omission.** The three pure modules sit in `model/` (mutation scope through `model/**`) because they are domain vocabulary consumed across **six** workflows — `WFR-DOCUMENT-LOAD`, `WFR-DOCUMENT-SAVE`, `WFR-BUFFER-REPLACEMENT`, `WFR-MINIMAP`, `WFR-EDITOR-FIND`, `WFR-LOCAL-HISTORY` — plus `services/editor_io/mod.rs`, `services/workspace/file_peek.rs`, `services/notes/bookmark_excerpt.rs`, `services/persistence/draft_service.rs` and `services/persistence/local_history_service.rs`, which is the cross-cutting criterion. Each carries `#![forbid(clippy::float_arithmetic, clippy::disallowed_methods)]` but is a character/byte budget policy, not a geometry policy, so it is not in the whole-pixel table. Kani-proved: `core-document-scale` (scale over every `u64`, boundary over valid UTF-8 of ≤ 8 bytes) and `core-paragraph-profile` (profile slice independence, the watch against a model of the buffer's history-dependent lines, ledger A42) | 0 gated declarations, 0 gate sites — tests read `document_scale_evidence()` | none required — the profile (`DocumentProfile` / `ProfileSummary`) and the watch's `InsertFacts` / `DeleteFacts` are domain values constructed once per edit and consumed by one pure step; no workflow freshness crosses a seam | `DocumentScaleEvidence` (`LushtextEditorPage::document_scale_evidence`): the effective scale, the watched longest paragraph and worst window, watch line reads and fast/window step counts, and the notice's pending state and announced reductions; and `ReanalysisPacingEvidence` (`LushtextEditorPage::reanalysis_pacing_evidence`, C6c): sessions, steps, the longest step, merged sessions, downgrades and whether a session is active (a second accessor because the pacing state is a separate editor field, read whole) | tier-2 | none | cross-cutting — see [Cross-Cutting Coordination](#cross-cutting-coordination) |
| WFR-PROTECTED-VIEW | Protected View: a document whose longest paragraph exceeds `L_PROTECT_EDIT` (50,000) shown view-only, caret-free and folded, read through an immutable text source, left by a reload from disk or the one entry undo (`long-line-protected-view`, C2) | **13 files, 5,647 physical / 4,422 production** in `ui/editor_page/protected_view/**` (re-derived by `protected-view-inspector-and-surfaces`, production = lines outside `#[cfg(test)] mod` blocks: facade 89, policy 2,354 raw / 1,261, seams 531 / 399, execution 441, capture_execution 262, find_execution 349, interaction_execution 416, inspector_execution 487, notice_execution 140, evidence 92, and the called presentation surfaces inspector 257, menu 108, fold_gutter 121; components sum exactly to 4,422), `policy/kani_proofs.rs` excluded; plus the cross-cutting fold pair `model/document/protected_fold.rs` and `ui/protected_fold.rs`, which three install workflows, the local-history preview and the note editors call | whole-content install entries (`begin_protected_install` from `WFR-DOCUMENT-LOAD` and `WFR-BUFFER-REPLACEMENT`; terminals hand the body over through `retain_protected_source`), C1's edit watch (`enter_protected_view_from_edit`, inside the `insert-text` emission), the view's key-binding signals, `move-cursor`, capture controllers and `realize`/`unrealize`, the search bar's routed find, `copy-clipboard`, Save (`WFR-DOCUMENT-SAVE`), print refusal (`WFR-PRINT`), the entry undo (Ctrl+Z, the alert's Undo Edit, `undo_protected_entry`), `win.inspect-line` / `win.copy-whole-line` and the Protected View menu, fold-gutter presses, navigation from bookmarks, workspace search, local history and session restore (`navigate_protected_line`, `apply_restore_position`), and the refusals of bookmark toggles, line endings, invisibles and an inexact Save As | `crates/lushtext-ui/src/ui/editor_page/protected_view/policy.rs`: viewport steps, press and action dispositions, the session transition (`ProtectedSession::on_event`), navigation targets, inspector windows, find batches, notice text and its rate limit (`notice_due`), the alert copy (`protected_alert`); Kani shards `core-protected-view` and `core-protected-view-navigation`. The fold geometry is `model/document/protected_fold.rs` (cross-cutting, shards `core-protected-fold`, `-shape`, `-mapping`) | 0 / 0 gate sites — tests read `protected_view_evidence()` | **done**: `ProtectedViewTicket` + `ProtectedViewFacts` → `protected_view_is_current`, and `ProtectedTextSource`, in `seams.rs` | `ProtectedViewEvidence` (`LushtextEditorPage::protected_view_evidence`), always compiled: projected into the automation snapshot's tab fields, `surfaces.line_inspector_visible`, the `editor-search` readiness blocker (`find_pending`) and the `line-inspector` blocker (`inspector_read_pending`) | tier-2 | none | migrated |
| WFR-MIGRATION-LEDGER | Sidecar migration ledger | 4 modules across `model/persistence/migration_ledger/{mod.rs, protocol.rs}` and `services/persistence/migration_ledger/{mod.rs, tracked_rename.rs, tracked_move.rs}` (+ UI diagnostics in `ui/preferences/migration_diagnostics.rs`) | note/bookmark/local-history sidecar rename and `Move to Folder…` migration, startup reconcile, Preferences Retry/Dismiss | `model/persistence/migration_ledger/protocol.rs` (2-phase `PreRename` -> `Committed` protocol, Kani-proved in `core-migration-protocol`; 5+ consumer files across notes, local history, sidebar move execution, and `services/` -> cross-cutting) | n/a | exists: `MigrationLedgerEntry::matches_paths` | none | tier-3 | none | cross-cutting — **probe evidence recorded in slot 7b (task 1.4).** Probed: `model/persistence/migration_ledger.rs` is pure and `services/persistence/migration_ledger.rs` is its durable half; the pair has **5 consumer files across notes, format upgrade, and startup**, which is the cross-cutting criterion met on the measurement. No separable decision belongs to one workflow. Confirmed rather than inherited |

## Workflow Stage Traces

These are the ordered stages a reader must follow today to trace each workflow,
with every control-flow inversion marked. An inversion is a point where the
workflow stops being a call chain and resumes from a timer, idle callback,
worker completion, or bounded per-turn continuation. The convention requires a
migrated workflow's facade to narrate these stages and name each resumption
point, so these traces are the input to each facade.

Notation: `→` is a direct call, `⇢` is an inversion with the resumption point
named after it.

### WFR-SEARCH-REPLACE

Search: `Ctrl+Shift+F` → `start_search(spec)` → retirement backpressure gate
(defers when generations are saturated) → `clear_results` → workspace-folder
guard → `WorkspaceSearchFlight::submit` → `spawn_search_request` ⇢ content-search
walker threads, resuming in progress and result callbacks per generation →
`refresh_results_display` ⇢ `SearchRetirementSession`, resuming on later GTK
turns under `SearchRetirementSliceBudget` until rows are released.

Replace: preview button → `enter_preview_mode` → `current_query_spec()` +
`advance_preview_generation()` → `ReplacePreviewRequest` → `spawn_preview_request`
⇢ worker builds rows under `ReplacePreviewBudget`, resuming in a completion
closure that revalidates generation, pending flag, and query spec → Replace All
→ `activate_confirm_replacements` → `spawn_preview_selection` ⇢ worker selects
checked replacements, resuming in a second completion closure → replace callback
into the content-search write path with its undo journal → Undo →
`BufferReplacementTicket` install ⇢ bounded slices across turns.

Six inversions. The two preview completions were the unreified seam.

**Post-migration note.** This trace is the census snapshot, kept as the record of
what the exemplar started from. The migration renamed several of these steps for
intent and split the coordination modules: `clear_results` now delegates to
`detach_visible_results`, `enqueue_search_retirement` became
`retire_detached_results`, `advance_preview_generation` split into
`invalidate_active_preview` plus `issue_preview_ticket`, `retire_preview_state`
became `release_superseded_preview`, and `spawn_preview_selection` became
`apply_checked_replacements` taking one `ReplacePreviewTicket`, and the undo
hand-back became `hand_back_undo_backup` so replace stage 4 is delegated like
the other stages instead of being inlined in the facade. The current
stage order and every resumption point are narrated in the facade,
`crates/lushtext-ui/src/ui/search_panel/mod.rs`.

**Post-migration note, slot 2b (replace/undo half).** The Replace All trace now
reads: preview button -> `activate_replace_preview` -> `enter_preview_mode`
(`replace_execution`) -> `issue_preview_ticket` -> `spawn_preview_request` (whose
capacity refusal parks the request on `preview_capacity_wakeup`) -> worker builds
rows under `ReplacePreviewBudget`, resuming in a completion closure that
revalidates the ticket -> `activate_confirm_replacements` ->
`begin_confirmed_replacement`, which claims `journal::begin_replace_transaction`
-> `apply_checked_replacements` -> worker partitions the checked rows, resuming
in a second completion closure -> the window's Replace All callback takes
`journal::take_replace_transaction`, reserves capacity through
`journal::try_reserve_undo_replacement`, calls
`journal::supersede_prior_undo_for_replace`, performs the durable write in
`services/search/content_search`, then returns through
`journal::record_replace_apply_counts` and either
`journal::publish_undo_journal_for_generation` or
`journal::clear_undo_backup_for_generation`, always ending in
`journal::finish_replace_transaction` -> Undo -> `activate_undo_replacements` ->
`journal::hand_back_undo_backup` -> the window claims the panel with
`journal::begin_undo_restore` (returning `UndoRestoreClaim`) and reports with
`journal::finish_undo_restore`, which reinstalls a remaining journal or clears it
and releases the transaction. Startup recovery is a fifth entry point:
`journal::load_persisted_undo_backup`, which re-enters itself from
`undo_capacity_wakeup` when disposal admission defers it.

Post-split owner of each shared field, because the two Replace All modules are
not state-disjoint: `journal.rs` owns `replace_transaction_pending`,
`replace_transaction_generation`, and `undo_backup_generation`, and
`replace_execution` reads the first two only through
`replace_transaction_claimed` and `replace_transaction_generation_reserved`.

**Thirteen** inversions across both stage orders since
`replace-all-confirm-disposal-lane`, which added stage 4's parked wait for
disposal capacity (it resumes in `replace_admission`'s wakeup and hands the
window a resumption) — 2 in the search stage order and 11 in Replace All; before
it, **twelve**, 2 and 10, counting one per point where control leaves the workflow and
later resumes at a named place. The census recorded six, and the facade narrated
four of the Replace All ten until slot 2b's review caught the gap: the trace's
counts were floors, as slot 2a also found. The facade, `replace_execution.rs`, and
`journal.rs` agreed on twelve; with `replace-all-confirm-disposal-lane` the facade
and `replace_admission.rs` narrate the thirteenth.

**Stop semantics at the content-search boundary.** The walker's stop reasons are
now distinguished by owner (`WalkStop` in
`crates/lushtext-services/src/search/content_search/search.rs`). The caller's
`cancel` flag means "discard this flight" and is written only by the panel's
supersede/close path; a result-cap or identity-limit stop ends production
without touching it, so the streaming tick still drains the buffered matches,
the terminating event, and `Done`. Before this separation the cap wrote the
caller's flag, and the panel's `if !cancelled` tick arms silently discarded the
`ResultCap` notice plus every match still in the bounded channel.

### WFR-DOCUMENT-SAVE

**Migrated by slot 3a.** The trace below names the current operations and
modules; the facade at `ui/editor_page/save/mod.rs` narrates the same order in
prose, and this entry is the index into it.

`win.save` / `win.save-as` / close-with-changes →
`save_file_async` | `save_file_async_to_path` | `save_file_async_for_close`
(facade) → `admission::queue_save_request` → refusal gates, save generation
advanced and ownership published → one `QueuedSaveTicket` built →
`admission::submit` → `SaveAdmissionPolicy::queue` → `schedule_drain()`
⇢ **(1) `glib::idle_add_local_once`, resuming in `admission::drain`** →
`policy::queued_save_is_current(&ticket, &facts)` retirement pass →
`SaveAdmissionPolicy::admit_next` → `execution::begin_admitted_save` →
ticket revalidated → `SaveViewInteractivity::suspend` →
`SaveCompletionTicket::capture` → buffer capture, either
`snapshot_buffer_text_direct` or ⇢ **(2) chunked async capture, resuming in the
snapshot callback** → `execution::write_snapshot_async` →
`spawn_blocking_then` ⇢ **(3) worker write through `editor_io` and
`filesystem::write::atomic_replace`, resuming in the completion closure** →
`SaveCompletionTicket::is_current(editor)` →
`policy::classify_saved_text` → when formatting rewrote the text, ⇢ **(4) bounded
buffer replacement, resuming in its terminal callback** (the only place the tab
is marked clean on that path) → `finish_accepted_save` →
`SavePayloadPermit` drop ⇢ **(5) `idle_add_once`, resuming in
`admission::release_on_main`** → window-side notifications, draft cleanup,
`adopt_saved_destination` for Save As, accessibility refresh.

**Five inversions, not four.** The census recorded four; slot 2a's finding that
census inversion counts are floors holds again here. The fifth is the mirror-back
inversion through the bounded buffer-replacement workflow, which the pre-migration
trace folded into "save-formatting acceptance and buffer mirror-back" as if it
were a straight-line step. It is the inversion that most needed naming: it is
where a clean tab and the bytes on disk are reconciled, and skipping it would
show a clean tab whose visible text differs from the file.

**Shared-field owners a reader needs at this seam** (full table in the facade's
module doc): `cancel_load` and all `imp().load*` state belong to
`WFR-DOCUMENT-LOAD` (slot 3b); the restore-position group is cross-cutting with
five owning workflows and save never touches it; `size_check`, `file_path`, and
`canonical_file_path` are shared editor-page document identity; the chunked
threshold belongs to `WFR-BUFFER-SNAPSHOT` (slot 7); local history and drafts
belong to slot 4.

### WFR-DOCUMENT-LOAD

**Current, after slot 3b.** `win.open-file`, `win.open-recent`, `Ctrl+O`,
`Ctrl+K`, sidebar activation, or session restore → `open_document(path)` →
`document_identity::set_file_path_for_pending_load` → tab creation →
`connect_load_completed_once` / `connect_load_failed_once` →
`load_file_async(path)` → `admission::begin_load_request` → park, or rotate
identity into one `LoadRequestTicket` → `spawn_blocking_then` ⇢ **planning
worker**, resuming in the planning completion closure → `admission::submit` ⇢
**idle drain**, resuming in `admission::drain` (⇢ **disposal-capacity wakeup**
when the disposal lane has no room, resuming in `admission::schedule_drain`) →
`admission::dispatch` → `spawn_blocking_then` ⇢ **read/decode worker**, resuming
in `execution::accept_admitted_load_outcome`, where a stale load is refused →
`policy::requires_chunked_install` → `execution::install_loaded_direct`, or
`execution::start_chunked_install` ⇢ **bounded install slices** ending on
paragraph boundaries, resuming per slice in `execution::run_install_slice` →
`execution::complete_loaded_installation` → `execution::finish_load_finalization`
⇢ **charge release**, resuming in `admission::release_on_main`.

When the workflow is asked to stop: `retirement::cancel_load` or
`retirement::dispose_load_resources` → `retirement::abort_installation` ⇢
**cancelled-clear slices**, resuming per slice in
`retirement::run_cancelled_clear_slice`, which is where a cancelled load's
partial content is cleared and where a parked request restarts.

**Seven inversions, not the four the census recorded** — the planning worker, the
idle drain, the disposal-capacity wakeup, the read/decode worker, the per-slice
install resumption, the cancelled-clear resumption, and the charge release. The
census counted the read worker, the drain, the install slices, and finalization.
That is the fourth confirmation that **census inversion counts are floors, not
totals**.

Shared-field owners are recorded in the facade's "State this workflow shares
with others" table: the restore-position group lives in
`ui/editor_page/restore_position.rs` (five owning workflows) and document
identity and metadata in `ui/editor_page/document_identity.rs`; load calls both
and owns neither.

### WFR-DRAFT-RECOVERY

**Current, after slot 4.** Three stage orders over one durable record.

**One journal per application (`verify-multi-window-draft-journal`).** The lane
below is the application's, not the window's: `admission`'s `ProcessDraftJournal`
admits one registration, body-write pass, deletion, or orphan-cleanup pass at a
time across **every** window, and a window finding another window's work in it
marks itself pending. Its release resumes the waiting windows from **(11) one
cross-window idle wakeup** that calls each window's `drive_pending_draft_mutations`
while the lane stays free; a waiting cleanup resumes from its own follow-up timer.
The same coordinator claims each draft id for one window, lets only the first
window restore the session and schedule cleanup, and mirrors every commit into
every window's manifest copy.

**Autosave.** First dirty edit ⇢ **(1) 750 ms `SupersedingTimer`**, or ⇢ **(2) the
5 s repeating tick**, both resuming in `autosave_execution::autosave_tick` →
`policy::autosave_admission` marks pending rather than queueing when the lane is
owned → `collect_dirty_draft_candidates` with
`policy::draft_candidate_is_eligible` (whose `installation_incomplete` term is
slot 4's confirmed data-safety fix) → one `DraftMutationIntent` per candidate,
assigned **before** any document-sized work → `drive_dirty_draft_pipeline` ⇢
**(3) chunked snapshot**, resuming in `finish_snapshot` which re-validates with
`policy::captured_snapshot_is_current` ⇢ **(4) body worker**, resuming in a
completion that admits the **next** candidate → `commit_dirty_draft_pipeline` ⇢
**(5) manifest worker** → accept per completion under matching generation and
`DraftMutationOrder::is_current`.

**Close flush.** `flush_dirty_drafts_async` ⇢ **(6) lane-drain poll** ⇢ **(7)
chunked snapshot** ⇢ **(8) body worker** ⇢ **(9) manifest worker** ⇢ **(10)
`wait_for_draft_mutations_then` poll**, then the caller's `on_done`. The
synchronous `flush_dirty_drafts` remains as the deliberate blocking variant for
process exit, but **no production path reaches it**: `ui/window/dialogs.rs` closes
through `flush_dirty_drafts_async`, and the synchronous entry point is currently
exercised only by widget tests. Whether to retire it or give it a caller is an
open question this row records rather than answers.

**Restore.** Startup hands over the records through
`adopt_startup_draft_records` → `take_preloaded_draft` moves one eager body under
a **replacement** reservation, or demotes every eager body to a compact marker →
`queue_lazy_draft_restore` → `drive_lazy_draft_restore_queue` ⇢ **(11) capacity
wakeup** ⇢ **(12) body-resolve worker**, resuming in `finish_draft_restore` →
`draft_restore_is_current(ticket, facts)` → `apply_draft` ⇢ **(13) bounded
buffer-replacement terminal**, resuming in the closure that calls
`finish_applied_draft`.

**Deletes and cleanup.** `delete_draft_by_id` → intent, tombstone, queue →
`drive_pending_draft_mutations` ⇢ **(14) delete worker**, body first and manifest
only if that succeeded. `schedule_orphan_cleanup` ⇢ **(15) start timer** →
`run_orphan_cleanup_pass` ⇢ **(17) cleanup worker** (manifest lock → trusted
reload → target guard → **inode recheck** → delete) → `finish_orphan_cleanup_pass`
→ `policy::orphan_cleanup_follow_up` ⇢ **(16) backoff timer**.

**Added by `formal-verification-phase-0`.** Between candidate collection and the
first snapshot, both the autosave and close pipelines run
`register_new_draft_ids_then` ⇢ **(18) registration worker**: one batched
`update_manifest` registers every candidate id the persisted manifest lacks,
resuming in a completion that admits only candidates whose registration
committed (`journal_core::may_write_after_registration`, formerly
`policy::candidate_may_write_after_registration`). A stale draft
resolved by the lazy path goes through `retire_stale_draft` → the ordinary
delete queue, whose worker ⇢ **(19)** preserves the body first
(`draft_service::preserve_stale_draft_body`: local history, else
`drafts/set-aside/`) and deletes nothing when that fails, resuming in a
completion that publishes the destination-aware alert. The same change's
data-safety audit added the pending-restore autosave hold and
`preserve_unrestored_draft` ⇢ **(20) preservation worker**, resuming in a
completion that releases the hold. That makes **twenty** inversions.

**Changed by `consolidate-formal-verification-on-kani`.** No inversion was added
or removed; every decision the stages above take about a body — write, hold,
preserve, retire, delete, trust — now comes from the GTK-free journal core
`services/persistence/draft_service/journal_core.rs`, which a Kani harness checks for S1–S4
under crashes and restarts (`services/persistence/draft_service/kani_proofs.rs`). Every
unapplied-restore ending reaches `dispose_unapplied_restore`, which asks
`journal_core::unapplied_restore_disposition` whether to keep a copy; an
`Unavailable` restore now keeps one too (the harness's S1 counterexample). A body
write takes the `RegisteredDraft` token that only registration mints, and the
insert-only fallback commit runs through the one manifest command. Preserved
bodies have one owner, `services/persistence/draft_service/set_aside.rs`, which the
`Preferences > Data` page lists.

**Seventeen deferred inversions (before phase 0), where the census recorded seven worker
handoffs.** The ten it missed are two autosave timers, three main-loop polls, one
capacity wakeup, two chunked snapshots, the replacement terminal, and one of the
two cleanup timers — the census counted only `spawn_blocking_then` sites. **A slot
that counts only worker handoffs will undercount by roughly two thirds.** Two
ownership hand-outs: `flush_dirty_drafts_async`'s `on_done` and the guarded
body's `on_complete`.

**Roles.** Facade `mod.rs`; coordination `journal`, `admission`,
`autosave_execution`, `restore_execution`, **`retirement`**; seam value objects
`seams.rs`; pure policy `policy.rs`; evidence `evidence.rs`; test-only
`test_policy.rs`. Two notes for later slots:

- **`retirement` is the fifth coordination module and was added by review.** The
  facade originally held `release_eager_preloads` and `detach_eager_preload_bodies`
  inline. That is deferred off-GTK destruction of a document-sized payload through
  the disposal lane, which is exactly the `retirement` bounded role name, so
  keeping it in the facade made the facade own mechanism. Moving it out took the
  facade from 310 to **279** lines. If a facade is holding something that a
  bounded role name already describes, that is the signal.
- **`seams.rs` is the programme's first dedicated seam value-object module**, and
  the name is now precedent. Earlier migrated rows kept their seam values beside
  the coordination module that constructed them; this workflow has enough of them
  (a Ticket/Facts pair with its predicate, a main-thread intent, a
  candidate/completion/accepted triple, and two worker-boundary payloads) that a
  single home reads better. Use `seams.rs`, not a new invented filename.

### WFR-SESSION-RESTORE

**Current, after slot 4.** Two stage orders over one durable record.

**Persist.** `collect_session` ⇢ **(1) 500 ms debounce**, resuming in a closure
that re-checks both restore state and descriptor readiness ⇢ **(2) worker write**,
resuming in a completion that records or clears failure against the debounce
generation. `save_session_for_close_async` inverts the same way ⇢ **(3)**, and
switches to `collect_session_for_close`, which layers not-yet-admitted descriptors
over the mounted pages — unless startup descriptors are still pending, in which
case the persisted file is loaded and **merged** rather than overwritten, and the
close is *refused* if recovery evidence cannot be preserved.

**Restore.** `load_session_and_drafts` → publish a cancel token → reserve
progress-disposal capacity for the preload graph, or ⇢ **(4) capacity wakeup**,
resuming in `journal::start_startup_journal_read` against the same token ⇢ **(5)
worker read** (`load_restore_state_cancellable` +
`policy::fit_startup_preloads_to_reservation`), resuming in the completion that
hands the draft records to `WFR-DRAFT-RECOVERY` and calls `begin_session_restore`
→ `SessionRestorePolicy::new` ⇢ **(6) per-turn `idle_add_local_once`**, resuming
in `admission::run_scheduled_session_restore_turn` → `plan_turn` bounded at 4
pages and 2 planning permits → `execution::mount_restored_page` per admission →
`load_file_async_with_planning_terminal` ⇢ **(7) the load workflow's planning
terminal**, resuming in `release_session_restore_plan_permit` → re-arm while
`needs_next_turn()`, else `finish_session_restore` →
`execution::settle_restore_selection` (user-first) → one terminal projection
publication → `evidence::record_restore_outcome`.

**Seven deferred inversions, where the census recorded one.** Inversion 7 is the
one the whole sequencer is built around: `release_permit` counts exactly those
releases, so every load terminal must either carry a parked request's planning
owner into a restart or release it — the contract slot 3b fixed and handed here.
One ownership hand-out: `save_session_for_close_async`'s `on_done`.

### WFR-LOCAL-HISTORY

**Current, after slot 4.** Two stage orders in two directories, over one sidecar
record.

**Capture** (`ui/editor_page/local_history.rs`, the called surface). A clean
document becomes modified → availability, path, and suppression checks →
`capture_local_history_baseline` acquires the process-wide permit or enqueues a
**weak** waiter → `BaselineCaptureTicket` ⇢ **(1) worker capture**, resuming in a
**failure-only** completion validated by `policy::baseline_capture_is_current`.
Permit `Drop` ⇢ **(2) `MainContext::invoke`**, resuming in the waiter drain.
`schedule_local_history_periodic_capture` ⇢ **(3) `SupersedingTimer`** →
`run_local_history_periodic_capture` ⇢ **(4) chunked snapshot** →
`persist_periodic_snapshot_if_current` (`policy::periodic_capture_is_current`) ⇢
**(5) worker capture**, resuming in a reschedule governed by
`policy::should_reschedule_periodic_capture`.

**Browse and restore** (`ui/window/local_history/`, the canonical home).
`show_local_history_dialog` or `show_local_history_for_path` ⇢ **(6)/(7) listing
workers** → `policy::filter_visible_snapshots` →
`preview_execution::present_local_history_browser`. Selection →
`LocalHistoryPreviewCoordinator::submit` → `start_preview_load` ⇢ **(8) capacity
wakeup** ⇢ **(9) body-read worker**, resuming in `finish_preview_load` which
accepts only the current generation and starts any queued latest →
`policy::preview_install_plan` ⇢ **(10) install slice**, resuming in
`run_preview_install_slice` against the cross-cutting paragraph boundary.
Restore ⇢ **(11) restore capacity wakeup** ⇢ **(12) chunked undo capture** ⇢
**(13) restore-safety worker** — the **current** buffer is persisted as a
`RestoreSafety` snapshot *before* the replacement starts — → `replace_buffer_bounded`
⇢ **(14) replacement terminal**. Undo ⇢ **(15) its own replacement terminal**.
Rename ⇢ **(16) lineage migration worker**.

**Sixteen deferred inversions, where the census recorded six.** Its `Entry
points` cell also omitted the **sidebar context-menu path** and the
**Save-origin capture driven by migrated `WFR-DOCUMENT-SAVE`**; both are corrected
in the row.

### WFR-BUFFER-REPLACEMENT

**Current, after slot 4.** Caller builds one `BufferReplacementRequest` →
`replace_buffer_bounded` (facade) → `execution::accept_request` → any live
session is cancelled as `Superseded`, then `policy::start_disposition` decides
begin-now versus park-as-pending (and a displaced pending request's terminal
fires immediately) → `execution::begin` → `BufferReplacementPlan::for_sizes`
(cross-cutting) → the projection/editability guard → `begin_irreversible_action`
→ either `run_direct` in one turn, or ⇢ **(1) `glib::timeout_add_local_once(1ms)`,
resuming in `run_turn`, which dispatches by phase** → clear turns using
`next_clear_char_count` and a line-start-extended deletion, then
`policy::after_clear_slice` → install turns using the cross-cutting
**paragraph-boundary** `next_replacement_boundary`, then
`policy::insertion_is_complete` → on cancellation, `policy::cancel_disposition`
decides finish-now versus a bounded cancelled-clear pass, which
`policy::turn_may_run` deliberately allows to run even after the caller's own
freshness check goes stale → `finish_session` →
`policy::terminal_is_complete`, `policy::guard_restores_on_terminal`,
`evidence::record_terminal` → the caller's terminal callback →
`release_owner_and_start_pending`.

**One deferred inversion, three phase resume points, and four ownership
hand-outs.** The census said "one inversion, already reified" and slot 4 confirms
it — **the only one of slot 4's four rows whose census inversion count needed no
correction.** What the census understated is the resume points (`run_clear_turn`,
`run_install_turn`, `run_cancelled_clear_turn`, all reached through `run_turn`)
and the ownership hand-outs: the caller's terminal callback, the guarded body's
cancel return, the guarded body's completion return, and the synchronous eviction
of a displaced pending request.

**Its caller set was wrong in the census, and the correction matters**: "Replace
All undo" is **not** a caller. `BufferReplacementWorkflow::LocalHistoryUndo` is
local history's own undo affordance. See the row's `Entry points` cell for the
verified five call sites across four owning workflows.

### WFR-WORKSPACE-TREE

Folder add, row expand, or refresh → `WorkspaceScanTicket` plus lifetime
generation → `spawn_blocking_then(scan_directory)` ⇢ worker scan, resuming
against `WorkspaceScanTicket::is_current(ticket, lifetime)` →
`apply_scanned_children` → expansion-state restore ⇢
`schedule_child_state_restore` deferred callbacks that must read the live
expansion set at apply time rather than a snapshot taken at schedule time.

Watch: target computation → install worker ⇢ resuming against a loose
`(generation, lifetime)` comparison → mailbox reconcile ⇢ targeted in-place
refresh.

Five inversions. The watch-install resumption is the unreified seam. The
deferred-restore inversion is the one most easily read wrong, because a stale
snapshot there resurrects a user's collapse.

Path reveal (add-sidebar-visual-proof-scenario): `win.reveal-workspace-path` →
`resolve_workspace_reveal` → `TreeListRow::set_expanded(true)` per ancestor ⇢
the section's admitted child scan, resuming in `reveal_execution`'s poll source
once no scan, admission retry, or batched reconcile is pending → select and
`GtkListView::scroll_to` ⇢ the slice bin's forwarded request, resuming on the
first frame the row is drawn inside the outer viewport with
`outer_request_pending()` false. The outer scroller is moved only by the bin.

Move to Folder… (`move-files-and-relink-orphaned-sidecars`): context menu /
shortcut → folder chooser (`move_execution.rs`) ⇢ response → pre-flight &
worker validation (`policy::move_target_disposition`, `classify_destination_relation`) →
atomic same-device move or durable cross-device file move (`move_durable`,
refusing cross-device directories) → tracked 2-phase sidecar migration →
project onto workspace tree and open tabs.

### WFR-NOTES-BOOKMARKS

`win.notes-show-notes` → browser dialog → mode selection → sliced open-editor
capture ⇢ one idle turn at a time (`bound-notes-browser-by-budget`), resuming in
`run_open_editor_capture_turn` until every editor is captured →
`NoteSourceRefreshCoordinator` bounded source build under `NoteSourceAdmission`
(that coordinator is now a type alias over the shared `SingleFlightCoordinator`;
see the seam entry below)
⇢ worker build, resuming against the generation-plus-mode-plus-disposed triple →
query change → `PaletteSearchCoordinator` ⇢ worker query, resuming against the
same triple → row publish → closed-file bookmark excerpts ⇢ worker preview.

Rename: `migrate_note_sidecars_after_rename` (via `ui/window/notes/journal.rs` and
2-phase `PreRename` -> `Committed` `migration_ledger::tracked_rename` /
`tracked_move`) → durable ledger entry ⇢ `reconcile_pending_migrations_on_startup`,
resuming on a later app launch (or user Retry/Dismiss in `Preferences > Data >
Pending Rename Migrations`, `ui/preferences/migration_diagnostics.rs`). This is
the longest-lived inversion in the codebase: control resumes in a different
process run. Dirty note editor Escape/close checks `NoteDiscardDecision` in
`ui/window/notes/editor_execution/discard.rs` before discarding prose.

**Re-derived by slot 5a from the code: five stage orders and 28 resumption
points — 21 deferral primitives plus 7 non-primitive callback resumptions.** The
census cell recorded **four inversions**, so the floor was off by **7x**. The
five stage orders are editor note resolution (2 primitives), the bookmark
lifecycle (4), the note editors (9), the notes browser's source build plus query
(4 + the search debounce), and sidecar migration (2). Counted separately: 4
folder-chooser and dialog-response resumptions, 2 `connect_closed` teardowns, and
**the process boundary itself**.

The reconciled trace is in
`openspec/changes/archive/2026-08-27-migrate-workspace-tree-and-notes-workflow-readability/evidence/stage-traces.md`,
which attributes every primitive to exactly one stage order so the subtotals sum.

**The startup format-upgrade gate is no longer counted here.** Authoring's read
attributed "the startup format gate 4 plus a user-driven retry loop" to this row;
slot 5a decided `ui/window/startup_data.rs` is **cross-cutting, owned by neither
row** (it orders five workflows), so those resumption points are an ownership
correction removed from this trace rather than a count corrected within it.

The generation-plus-mode triple is reified: `NotesBrowserTicket` +
`NotesBrowserFacts` + one predicate, phantom-typed by flight because the three
stages own three different generation counters.

### WFR-COMMAND-PALETTE

Query: `Ctrl+Shift+P` → `open()` → mode selection → query changed → `Debounce` ⇢
debounce fires → `PaletteSearchCoordinator::submit` → `PaletteSearchStart` →
`query_execution::dispatch_query_worker` ⇢ worker search over `FileIndex`,
resuming against `is_current(generation)` → row publish, and a retained latest
request starts from inside that completion.

Index: build request → `FileIndexBuildCoordinator` with `FileIndexBuildLedger`
⇢ worker build → full replacement. Separately, incremental mutation: bounded
queue admission → 75 ms flush debounce ⇢ flush → disposal-capacity reservation,
which on refusal arms the capacity wakeup ⇢ retry → batch dispatch under
`FileIndexMutationTicket` ⇢ worker mutation through `FileIndexMutationLedger` →
arbitration, which on loss re-arms the flush debounce ⇢ replay through a
rebuild, then a tail flush when the queue refilled ⇢ retirement of the released
index.

**Eight inversions across the two stage orders**, three of them (the two
debounces and the disposal-capacity wakeup) timer- or wakeup-driven rather than
coordinator-guarded. The pre-migration trace recorded "five inversions, all
coordinator-guarded", which under-counted; slot 2a corrected it from the code.

### WFR-MARKDOWN-PREVIEW

> **Slot 7 re-derived this row's inversion count and it is low by ~3.2x.** The
> recorded floor is **5**; counted by **actor**, the row owns **7 ordered stage
> orders and 16 resumption points** (14 excluding two passive signal re-entries).
> This is the sixth consecutive slot to find its inversion count low. The
> uncounted ones are: the settle→idle→50 ms-timeout code-block repair chain; two
> **passive re-entries by a different actor** (`notify::width` /
> `notify::left-margin` / `notify::right-margin`, and `connect_map`, both of which
> re-enter the repair machine with **no settle armed**); the 300 ms render
> debounce; the chunked source-capture completion; the superseding-plan
> re-dispatch inside its own completion closure; the serial image-queue drain
> re-entry; and — most significantly — **the retirement drain resuming a parked
> render or projection** (`mod.rs:1747`), a cross-actor backpressure inversion in
> which the *retirement* lane restarts *production* work, because
> `render_markdown_with_context` and `start_render_plan` both park on
> `markdown_retirement_at_capacity()` and only the drain un-parks them. A facade
> for this row must name that one explicitly.

`Alt+P` or buffer change → `render_markdown` → buffer snapshot →
`render_markdown_generation` → plan under `MarkdownPlanLimit` ⇢ worker
preprocess, resuming against `MarkdownRenderSession::is_current(generation)` →
`render_event_batch` ⇢ bounded install batches across turns → image decode under
`MarkdownImageAdmission` ⇢ decode worker → anchored block width repair ⇢ idle
plus layout-settle after the shell transition completes.

Five inversions. Seam already reified; facade and evidence surface missing.

### WFR-MINIMAP

`win.toggle-minimap` or buffer/viewport change → availability classification
from the O(1) live-buffer byte estimate → `MinimapAnalysisSession` carrying
generation and lifetime ⇢ sliced cancellable GTK iterator resuming per turn →
marker collection → `queue_minimap_draw` → native geometry sync ⇢ `SettleBurst`
reflow settle after a shell transition, optionally holding already-rendered
native pixels under `RenderHoldOverlay` until the settled repair and a quiet
repaint window complete.

**Re-derived from the code by slot 6: five stage orders and six resumption
points**, against the three inversions recorded here — a floor off by 2x, the
fifth consecutive slot to find its inversion count low.

| # | Stage order | Deferral primitive | Control resumes in |
| --- | --- | --- | --- |
| 1 | availability classification and analysis eligibility | none — synchronous | n/a |
| 2 | sliced content analysis | `glib::idle_add_local` | `analysis_execution::run_minimap_analysis_slice`, which re-checks generation **and** lifetime on entry, again after the slice, and once more before publishing |
| 3 | marker refresh | `MinimapState::refresh_debounce` (`Debounce`, `MINIMAP_REFRESH_DEBOUNCE` 80ms) | `projection_execution::refresh_minimap` |
| 4 | width-reflow freeze/settle/reveal | `MinimapState::reflow_settle` (`SettleBurst`, 150ms) | `reflow_execution::finish_minimap_reflow_settle` |
| 4 | " | that handle's `schedule_follow_up(MINIMAP_REFLOW_REVEAL_DELAY, ..)` (800ms) | the same module's quiet-window reveal |
| 4 | " | **out-of-band, different actor**: user scroll | `reveal_minimap_reflow_freeze_for_user_scroll`, which re-enters the live machine while the follow-up is still armed. `reflow_reveal_pending` exists precisely because the reveal and the burst are separately live |
| 4 | " | **passive re-entry**: `ViewportObserver` from `ui/editor_page/overscroll.rs` | `schedule_minimap_reflow_settle` — the same machine, entered **without** a freeze, which is the behavior contract `.agents/rules/ui.md` states |
| 4 | viewport indicator overlay & zoom settle | `ViewportIndicatorRuntime::zoom_settle` (`SettleBurst`, 120 ms) + `DrawingArea` frame tick (`tick_id`) | `viewport_execution::finish_minimap_zoom_settle` and `step_viewport_indicator_tick` (Q24 ease-out `131,072 µs`, 1:1 `DirectScroll` snap outside active bursts) |
| 5 | modified-line mark maintenance | none of its own; driven by four external workflows | load, save, local-history restore, and draft restore, each suspending edit tracking around its own buffer mutation |

The frame-timing-sensitive, pixel-verified inversion is stage 4's, and it is why
this row was deferred to slot 6 — for proof cost, not fit. **Resolved by slot 6.**

### WFR-BUFFER-SNAPSHOT

Caller requests capture → `BufferSnapshotAdmission` reserve → direct capture for
admitted small buffers, or `ChunkedSnapshotSession` ⇢ chunk capture resuming per
turn, with coalescing and final destruction performed on a worker under the same
permit → `BufferSnapshotPayload` handed to the caller's guarded workflow.

One inversion. Consumed by save, draft autosave, encoding analysis, preview, and
local history, which is why it is cross-cutting.

### WFR-PLAIN-DISPOSAL

Workflow wraps a payload in `DisposalOwned<T>` → `PlainDisposalAdmission`
reserve → disposal terminal registered ⇢ payload destruction on a worker lane,
resuming through `idle_add_once` wakeup → `DisposalPressureEvidence` updated.

One inversion, serving 10 workflows.

### WFR-PROTECTED-VIEW

Install whose body profile protects → `begin_protected_install` before the first
byte → the install's own turns fold each paragraph as they insert it ⇢ install
terminal → `retain_protected_source`. Or: an edit grows a paragraph past
`L_PROTECT_EDIT` → C1's watch, inside the `insert-text` emission →
`enter_protected_view_from_edit` (length and density folds, caret-free) ⇢ an idle
starts the capture ⇢ one persistent iterator copies one chunk per dispatch (A66) ⇢
a worker joins the chunks ⇢ the completion keeps them as the source while the
session generation holds.

| # | Stage order | Deferral primitive | Control resumes in |
| --- | --- | --- | --- |
| 1 | install entry and folded insertion | the install workflow's own turns | `load/execution.rs` and `buffer_replacement/execution.rs` (their inversions, not this row's) |
| 2 | edit entry and source capture | `glib::idle_add_local_once`, then one `glib::idle_add_local` source per chunk, a `DisposalCapacityWakeup` when the disposal reservation must wait, then `spawn_blocking_then` | `capture_execution::capture_one_chunk` (re-checks the session generation every chunk and re-positions by line and byte index after a mark or tag change), then `execution::accept_captured_source`; every resumption checks the entry's `ProtectedViewTicket` |
| 3 | worker find | `spawn_blocking_then` | `find_execution::start_protected_find`'s completion, which checks the find generation and the `ProtectedViewTicket` taken at dispatch (`protected_view_is_current` over `protected_view_facts()`), so a reload that stays protected discards the old source's results; every install terminal that retains a source, and stage 2's completion, restarts the bar's query |
| 4 | copy | `spawn_blocking_then` | `interaction_execution::copy_protected_selection`'s completion, which sets the clipboard to the bytes selected at the request and so needs no freshness check |
| 5 | PRIMARY balance | `realize` / `unrealize` | `interaction_execution::setup_protected_view_interaction`'s handlers |
| 6 | Line Inspector window read | `spawn_blocking_then` | `inspector_execution::read_inspector_window`'s completion, which publishes only for the latest window generation and the `ProtectedViewTicket` taken at dispatch; the first read's completion re-charges the live-editor estimate for the source's paragraph index |
| 7 | Copy Whole Line | `spawn_blocking_then`, then the clipboard reader's `write_mime_type_async` | `inspector_execution::copy_protected_whole_line`'s completion (ticket-checked), then `WholeLineProvider::write_mime_type_future`, which resumes once per awaited `COPY_CHUNK_BYTES` chunk |
| 8 | the alert | `glib::idle_add_local_once` | `notice_execution::request_protected_alert`'s idle, after the install terminal settled its own alerts or the edit-entry emission returned |

### Workflows with no inversion

`WFR-EDITOR-FIND`: `Ctrl+F` → reveal bar → entry changed → synchronous
`GtkSourceSearchContext` scan → count label → navigate.

`WFR-ENCODING`: action → grouped dialog rows → user choice → hand-off to
`WFR-DOCUMENT-SAVE` or `WFR-DOCUMENT-LOAD`, which own the seam.

`WFR-PRINT`: `win.print` → read `PrintEvidence` → run (native operation or probe) → `policy` decides whether the outcome owes the user a message. No inversion: `PrintOperation::run` blocks on the native dialog and returns to the same call.

`WFR-STATUS-NOTIFICATIONS`: workflow result → owner-and-surface identity in
`services/coordination/notifications.rs` → status lane, inline alert, or (preview-only) the
window-hosted copy → one announcement where the alert is perceivable →
`SupersedingTimer` pulse. A click on the copy resumes in
`execution::forward_preview_document_alert`, guarded by the projection ticket. The timer re-arms a visual effect rather than resuming a workflow, so it
is not an inversion in the sense used here.

`WFR-AUTOMATION-SPINE`: D-Bus call → snapshot gather → typed reply.

`WFR-SHELL-LAYOUT`: action or breakpoint → property set → `size_allocate` clamp
→ `SettleBurst`-gated notify handlers → persistence only on explicit intent or
settled animation. This row **was** a residual grouping of 19 shell surfaces that
share the window adapter and have no coordination seam. Slot 7a established it
was never one workflow and slot 7b **superseded** it with seven rows, so this
entry is kept as the grouping's history rather than as a live claim: the sequence
above is `WFR-SHELL-GEOMETRY`'s, and that row's facade records **two**
inversions, so none of the seven successor rows belongs on this list.

## Measurement Definitions

Several baseline numbers in this programme have more than one defensible
denominator. The census fixes the definitions so later changes can show
progress against a stable number.

| Quantity | Definition used here | Value |
| --- | --- | --- |
| Test seam attribute sites | `#[cfg(feature = "test-utils")]` attribute occurrences in `crates/lushtext-ui/src` | 639 |
| Test seam functions | `fn *_for_test` definitions in `crates/lushtext-ui/src` | 351 |
| Externally reachable seam functions | `pub fn` + `pub(crate) fn` + `pub(super) fn` `*_for_test` | 300 (277 + 23) |
| Configuration override statics | test-gated `static` whose name carries a delay, limit, max, slice, override, or injected-failure role | 45 |
| Long signatures, strict | production `fn` with 6 or more non-receiver parameters, `crates/lushtext-ui/src` | 43 |
| Long signatures, receiver-counted | production `fn` with 6 or more parameters counting `&self`, i.e. 5 or more non-receiver | 88 |
| Argument-count suppressions | `#[expect(clippy::too_many_arguments)]` in the workspace | 1 (was 2; slot 3a removed the workflow-code one) |
| `exclude_re` entries | entries in `.cargo/mutants.toml` | **62** (50 services-scoped, 11 ui-scoped, 1 unscoped). Was 72 before slot 6, which retired **ten** minimap entries and re-keyed the four survivors |
| Minimap mutation exclusions | ui-scoped `exclude_re` entries naming minimap methods | **RETIRED by slot 6: 14 entries / 66 method names / 17 physical TOML lines → 4 entries / 0 method names / 4 physical lines.** Four adapter and GTK-wrapper entries retired because the adapter is out of scope for not being a policy module; four `line:column`-anchored entries **deleted for matching no generated mutant at all**; and of the 66 named methods, **seven had zero definitions anywhere in the tree**. The four survivors are all symbol-scoped equivalence claims re-verified against real mutants, and two of them only became narrow enough to state after the duplicated min-height expansion was extracted into one shared helper |
| Internal snapshot types | `pub struct *Snapshot` excluding `Automation*Snapshot` | 33 |
| Automation snapshot types | `pub struct Automation*Snapshot` | 18 |
| Existing evidence types | `struct *Evidence` | 4 |

The programme baseline of "90 production functions take six or more
parameters" corresponds to the **receiver-counted** definition (88 measured).
The strict non-receiver definition yields 43. Later changes MUST state which
definition they are reporting against.

### Externally reachable test-seam ceiling

The programme's headline ratchet, now mechanical. `invowk cmd check workflow-boundaries`
recomputes the count and **fails when it exceeds** the figure below. A count
*below* the ceiling passes without a finding and does not have to be written down:
forcing the figure down on every cleanup would train a reader to treat it as a
number to adjust rather than a ceiling to stay under.

Declared as:

```
- externally reachable `\*_for_test` declaration ceiling: <integer>
```

- externally reachable `\*_for_test` declaration ceiling: 183

Predicate, identical to the one
[`docs/next/workflow-readability.md`](next/workflow-readability.md) records this
figure against: `pub fn` and `pub(crate) fn` whose name ends `_for_test`, under
`crates/lushtext-ui/src`, `crates/lushtext-model/src`, and
`crates/lushtext-services/src`, counted over comment- and string-stripped code so
a doc comment naming a retired getter cannot inflate it. A further 20 declarations
are `pub(super)` and are outside the predicate by design. Against the census's
**300**, and **188** at `69f78b09`.

Raising the ceiling is permitted and is a **reviewed decision**: do it in the same
change, with a stated reason, after establishing that the fact the test needs
genuinely cannot go on the owning workflow's evidence surface.

**Raised 179 → 183 by `eliminate-remaining-state-bags-tagged-unions-and-c-isms` (2026-11-29).** Zero inspection getters were added; every observation remains on the owning workflow's evidence surface. Encapsulating `DocumentBacking`, `PaletteQueryLifecycle`, and `DraftAdmissionCoordinator` state machines required four `#[cfg(feature = "test-utils")]` actuation setters so widget tests inject synthetic preconditions without accessing raw `imp()` fields directly: `ui::command_palette::LushtextCommandPalette::set_searching_for_test`, `ui::editor_page::LushtextEditorPage::{set_file_path_for_test, set_file_size_for_test}`, and `ui::window::drafts::DraftCoordinator::insert_close_discard_id_for_test`.

**Raised 174 → 179 by `extract-lushtext-services` (2026-11-26).** Zero new test
seams were added. Extracting `services/` into its own crate required rewriting
`pub(in crate::services)` on five existing fault-injection helpers inside
`crates/lushtext-services/src/` (`durable_write::{next_no_replace_unsupported_for_test, fail_next_rename_cross_device_for_test}`,
`filesystem::sys::cross_device_error_for_test` for both `#[cfg(unix)]` and
`#[cfg(not(unix))]`, and `filesystem::write::fail_next_rename_cross_device_for_test`)
to `pub(crate)`, keeping identical crate-internal visibility while matching
`FOR_TEST_DECLARATION_RE`.

**Raised 171 → 174 by `stream-replace-all` (2026-11-15).** The three are
service-level test seams of the streaming Replace All, none an inspection
getter, each named by that change's tasks: `services::content_search::set_max_replace_file_bytes_for_test`
(task 2.1a: a per-file limit override, so no test allocates or writes a
512 MiB file), `services::content_search::register_after_pass_a_hook_for_test`
(a fault seam keyed by the target path, run once after pass A wrote the undo
body: another writer during the run, and the widget Cancel test's hold), and
`services::filesystem::metadata::fake_free_space_for_test` (task 4.1: the
test-only free-space probe behind the disk admission, an RAII guard). All
three compile only under `cfg(test)` or `test-utils`; every fact the widget
tests read is on `SearchPanelEvidence`, and each seam must act inside the
worker, where no evidence field reaches.

**Raised 165 → 168 by `first-frame-window-shell` (2026-10-20).** The three are
`WFR-WINDOW-COMPOSITION`'s test-only overrides, not inspection getters: two
setters in its one `test_policy.rs` (`set_composition_collapsed_for_test`,
`set_composition_hold_before_for_test`), read once per window as it begins
composing, and the actuation `release_composition_hold_for_test`. None reads a
fact; every fact the tests read is on `CompositionEvidence`. A hold must be set
before the window exists, which no evidence field can do.

**Raised 170 → 171 by `bound-lists-by-budget-not-count` (2026-11-06).** The one
is `ui::sidebar::set_sidebar_directory_retained_bytes_for_test`, a `test-utils`
limit override in the workspace tree workflow's one `test_policy.rs`, not an
inspection getter: it lowers a directory's retained-byte budget (512 MiB in
production, which no widget fixture should reach) so the budget-row tests can
cut a listing. It reads no fact (the tests read `DirectoryListingEvidence` on
`WorkspaceSectionEvidence`), and it must be set before the scan, which no
evidence field can do.

**Raised 169 → 170 by `bound-context-flip-keystrokes` (2026-11-04).** The one
is `model::reanalysis_pacing::override_reanalysis_allowance_for_test`, a
`test-utils` configuration override, not an inspection getter: it returns an
RAII guard that lowers the paced re-analysis allowance so the downgrade's
widget tests do not depend on how fast the machine analyses a document. It
reads no fact (the tests read `ReanalysisPacingEvidence` and the document
scale), and it must be set before the edit, which no evidence field can do.

**Raised 168 → 169 by `chunked-highlight-attach` (2026-11-04).** The one is
`model::document_scale::override_markdown_chunked_cap_for_test`, a
`test-utils` configuration override, not an inspection getter: it returns an
RAII guard that gives Markdown the model's chunked cap so the chunked widget
tests can drive an install no shipped language takes. It reads no fact (the
tests read the load and language-attach evidence), and it must change the
scale policy's input before a document opens, which no evidence field can do.

`cfg(feature = "test-utils")` attribute sites (**530**) are deliberately **not**
ratcheted. That population rises as workflows gain gated evidence surfaces, so
ratcheting it would penalise the convention being followed; it is a different
measurement of a different set and must not be merged with the declaration count.

## Policy Module Census

Every module in `crates/lushtext-model/src/` was checked, not only the
eight known mechanism modules. Consumer counts are files that reference the
module, excluding the module itself.

### Mechanism-named modules confirmed by the census

| Module | Lines | Consumer files | Owning workflows | Classification |
| --- | --- | --- | --- | --- |
| `save_admission.rs` | 405 | the retired ui/editor_page/save_runtime.rs, the retired ui/editor_page/load_save.rs | 1 (`WFR-DOCUMENT-SAVE`) | **relocated by slot 3a** to `ui/editor_page/save/policy.rs`. The census target read ui/editor_page/policy.rs, which could not be right — that is one file for the eight workflows the directory hosts — so slot 3a corrected it to the per-workflow subdirectory. The consumer list was also short: `crates/lushtext-model/src/lib.rs`, `crates/lushtext-ui/benches/benchmarks.rs`, and the widget tests referenced it too, and both external consumers are why a precisely scoped `pub` subset survives the move |
| `search_flight.rs` | 191 | `ui/search_panel/imp.rs`, `runtime.rs` (both in `ui/search_panel/`) | 1 (`WFR-SEARCH-REPLACE`) | single-consumer → relocates to `ui/search_panel/policy.rs` |
| `search_retirement.rs` | 80 | `runtime.rs` (in `ui/search_panel/`) | 1 (`WFR-SEARCH-REPLACE`) | single-consumer → relocates to `ui/search_panel/policy.rs` |
| ~~`minimap_analysis.rs`~~ | 186 raw / **120 production** | the pre-move `minimap.rs` **plus** `crates/lushtext-ui/benches/benchmarks.rs` | **2 consumers, 1 owning workflow** (`WFR-MINIMAP`) | **DONE by slot 6** — relocated to `ui/editor_page/minimap/policy.rs` with mutant-by-mutant parity. The cell read `1 consumer`; the second is an external bench target, which is a consumer but not an owning workflow, and only the latter decides eligibility |
| `plain_disposal.rs` | 692 | `ui/plain_disposal.rs` | its own adapter, serving 10 workflows | cross-cutting → stays |
| `buffer_replacement.rs` | 186 total, **93 production** | `ui/editor_page/buffer_replacement/execution.rs`, `ui/editor_page/load/policy.rs`, `ui/window/local_history/policy.rs` and `ui/window/local_history/preview_execution.rs`, and `model/document/file_load.rs` (a one-line delegating synonym `next_install_boundary`, which `ui/editor_page/load/execution.rs`, `benches/benchmarks.rs`, and `tests/properties/file_load.rs` call) | **3** owning workflows consume the pure module (`WFR-BUFFER-REPLACEMENT`, `WFR-DOCUMENT-LOAD`, `WFR-LOCAL-HISTORY`), and **4** own the five `replace_buffer_bounded` call sites: `WFR-DRAFT-RECOVERY`, `WFR-LOCAL-HISTORY` (restore and undo), `WFR-EDITOR-MEMORY` (exempt, no slot), `WFR-DOCUMENT-SAVE` (migrated) | cross-cutting → stays. **Slot 4 corrected this row, which read `2 (WFR-LOCAL-HISTORY, Replace All undo)` and was wrong in both halves: the count was a consuming-file count rather than an owning-workflow count, and **Replace All undo is not a consumer at all** — `BufferReplacementWorkflow::LocalHistoryUndo` is local history's own undo affordance, not the search/replace journal's.** The paragraph-boundary arithmetic has exactly one implementation and must not be duplicated; see task 2.1's alias decision |
| `workspace_visibility.rs` (model) | 199 production | `services/filesystem/tree.rs`, `services/workspace/file_tree.rs`, `services/palette/index/traversal.rs`, `services/search/content_search/search.rs`, `ui/workspace_visibility.rs`, `ui/sidebar/workspace_section/scan_execution.rs`, `ui/sidebar/workspace_section/folder_execution.rs`, `ui/window/palette_shell.rs`, `ui/search_panel/imp.rs`, `ui/preferences/excluded_names.rs`, `ui/automation.rs` | 3 (`WFR-WORKSPACE-TREE`, `WFR-COMMAND-PALETTE`, `WFR-SEARCH-REPLACE`) | cross-cutting → stays in `model/`; mutation coverage is a **gain from zero** (new module) |
| `editor_memory.rs` | 469 | the retired ui/window/focus_indexing.rs (now `ui/window/palette_shell.rs`), `ui/window/imp.rs`, `ui/editor_page/mod.rs`, `ui/editor_page/save/admission.rs`, the retired ui/editor_page/load_runtime.rs | 3 | cross-cutting → stays, exempt |
| `migration_ledger.rs` | 225 | `ui/window/notes/journal.rs` (was `notes/mod.rs` before slot 5a), `ui/window/local_history/journal.rs`, `services/persistence/migration_ledger.rs` | 2 plus a service | cross-cutting → stays |

**Post-migration note.** This table is the census snapshot, kept as the record
of what each classification was decided from; its line counts and consumer
names are as-censused and are deliberately not rewritten. Two rows have since
been acted on. `search_flight.rs` and `search_retirement.rs` are gone from
`model/`: both relocated into `ui/search_panel/policy.rs`, with mutation-coverage
parity recorded in
`openspec/changes/archive/2026-08-25-normalize-workflow-readability-boundaries/evidence/mutation-parity-search-policy.md`.
Their consuming `runtime.rs` is also gone, split by the same migration into
`ui/search_panel/execution.rs` (streaming search) and
`ui/search_panel/retirement.rs` (bounded disposal). See
[Migrated Workflow Roles](#migrated-workflow-roles) for the current shape.

### Additional single-workflow modules the census found

These were not in the known set of eight and must be considered by their
workflow's migration change.

| Module | Lines | Consumer files | Classification |
| --- | --- | --- | --- |
| ~~`workspace_scan.rs`~~ | 231 raw | the census cell said "3, all in `ui/sidebar/workspace_section/`" and **omitted the bench**: re-derived by import as 3 `ui/sidebar` importers **plus two references to the public `model::workspace_scan` path in `crates/lushtext-ui/benches/benchmarks.rs`** (`:57` a `use`, `:3198` a fully-qualified return type). One owning workflow | **RELOCATED by slot 5b** into `crates/lushtext-ui/src/ui/sidebar/policy.rs`. **Mutation parity proved: 16 generated before, 16 generated after, old location empty.** The bench was a real public-path break and was re-pointed to `lushtext_ui::ui::sidebar::policy::{WorkspaceScanFlight, WorkspaceScanFlightMetrics}` rather than preserved behind a compatibility alias. Evidence: [`mutation-workspace-tree-policy.md`](../openspec/changes/archive/2026-08-28-migrate-workspace-tree-workflow-readability/evidence/mutation-workspace-tree-policy.md) |
| ~~`workspace_persistence.rs`~~ | 338 raw | 2, both workspace sidebar — confirmed exactly `ui/sidebar/imp.rs` and the former ui/sidebar/workspaces.rs by import (that file has since dissolved into four `execution` roles), with **no** `services`, `model`, or bench consumer. One owning workflow | **RELOCATED by slot 5b** into `crates/lushtext-ui/src/ui/sidebar/policy.rs`. **Mutation parity proved: 34 generated before, 34 generated after, old location empty.** The programme's cleanest relocation. Same evidence file |
| ~~`workspace_search.rs`~~ | 503 | the census cell said "2, both search" and undercounted | **resolved by slot 2b: it is domain and stays in `model/`.** See [Modules confirmed as domain and staying in `model/`](#modules-confirmed-as-domain-and-staying-in-model) |

~~`model/document/file_load.rs` (4 consumers) is domain-shaped but sits close to the
boundary; `WFR-DOCUMENT-LOAD`'s migration in slot 3 must decide it explicitly
rather than inheriting this row.~~ **Decided by slot 3b: it stays in `model/`.**
See [Modules confirmed as domain and staying in `model/`](#modules-confirmed-as-domain-and-staying-in-model).
**This decision is closed; a later slot must not re-open it.**

### The recent-documents surface census gap

**`ui/open_popover/**` and `ui/window/recent_open.rs` appear in no row's file
set at all** — not this row's, not `WFR-SHELL-LAYOUT`'s, not any other's. Slot 3b
found this while deciding `OpenPopoverRowLayoutSnapshot`, which the census had
listed in `WFR-DOCUMENT-LOAD`'s `Evidence surface` cell.

The resolution splits along the coordination/presentation line the convention
already uses elsewhere:

| Concern | Owner |
| --- | --- |
| Opening a recent document (`win.open-recent`, `Ctrl+K`) as a **load entry point** | `WFR-DOCUMENT-LOAD`, migrated by slot 3b. The entry point is `load_file_async`, reached through `open_document` |
| The recent-documents **list surface**: popover row layout, row geometry, the list's own loading state (`recent_documents.loading`), and `OpenPopoverRowLayoutSnapshot` | **`WFR-RECENT-DOCUMENTS` (slot 7b)** — assigned to `WFR-SHELL-LAYOUT` by slot 7, and carried to that row's replacement when it was superseded. It is window-shell presentation, not load state: a row-layout snapshot answers "how is this row laid out", which no load stage asks |

`OpenPopoverRowLayoutSnapshot` therefore **stays in `ui/open_popover/mod.rs`**
and is **not** folded into `LoadEvidence`. Folding it in would have put popover
geometry inside a workflow surface whose contract is the load lifecycle, and
would have made `WFR-DOCUMENT-LOAD`'s migration a false claim about files it does
not own.

This is recorded the way slot 2a recorded that the retired ui/window/focus_indexing.rs had
been attributed to the palette row while remaining window code: **the attribution
was wrong, the files are now assigned, and slot 7 inherits them rather than
rediscovering the gap.** Slot 7 also inherits the one ungated test read this left
in place, `window.imp().recent_documents.loading` in
`crates/lushtext/tests/widget/open_popover.rs`.

### Modules confirmed as domain and staying in `model/`

`automation.rs`, `content_search.rs`, `workspace.rs`, `palette.rs`,
`encoding.rs`, `draft.rs`, `action_catalog.rs`, `session.rs`, `note.rs`,
`recent_document.rs`, `bookmark.rs`, `local_history.rs`, `sidecar_identity.rs`,
`formatting_overrides.rs`, `folder_note.rs`, `document_note.rs`. Each names a
domain concept and has three or more consumers, or is a domain type with a
single natural owner.

**The five notes domain modules are confirmed staying — decided by slot 5a**, and
the confirmation is by import rather than by substring. Each is consumed by at
least one **GTK-free service**, so relocating any of them under `ui/` would invert
dependency direction, which the convention forbids outright — the same ground on
which 2b settled `workspace_search.rs` and 3b settled `model/document/file_load.rs`:

| Module | GTK-free service consumer that forbids the move |
| --- | --- |
| `model/persistence/note.rs` | `services/notes/note_storage.rs`, `services/palette/notes.rs` |
| `model/persistence/bookmark.rs` | `services/notes/bookmark_service.rs`, `services/notes/bookmark_excerpt.rs`, `services/palette/notes.rs` |
| `model/persistence/folder_note.rs` | `services/notes/folder_note_service.rs` |
| `model/persistence/document_note.rs` | `services/notes/document_note_service.rs`, `services/palette/notes.rs` |
| `model/persistence/sidecar_identity.rs` | **cross-workflow kernel** — consumed by note, bookmark, document-note, draft, local-history, search-backup, and format-upgrade code: **seven consuming workflows**, so it is not any one row's policy |

`WFR-NOTES-BOOKMARKS` therefore owns **no relocated policy at all**; its
`policy.rs` is a **gain from zero** extracted out of the GTK adapter. Substring
false positives named and excluded while deriving these sets: `note` matches
`connect_notify_local`, `notes_menu_button`, and `noted`; `bookmark` matches the
editor page's `connect_bookmarks_changed` and `bookmark_change_generation`. The
sets above were taken from `use` statements and `crate::model::` paths.

**`model/workspace/mod.rs` is likewise confirmed staying** — it is consumed by the
workspace tree, notes, the palette, shell layout, search scope, and automation, so
it is domain with many owning workflows, not single-workflow policy.

**`workspace_search.rs` (503 lines) joins this list — decided by slot 2b.** The
census listed it above as a single-workflow module awaiting a relocation
decision on the strength of "2 consumers, both search". Slot 2b re-derived the
reference set and it is larger, and it forbids the move:

| Consumer | What it uses |
| --- | --- |
| `services/search/content_search/search.rs` | imports `WorkspaceSearchFallbackClaim`, `WorkspaceSearchFallbackLedger`, `WorkspaceSearchFallbackLimits`, `WorkspaceSearchFallbackMetrics`, `WorkspaceSearchTraversalPlan`, and names `WorkspaceSearchIncompleteReason` |
| `model/workspace/content_search.rs` | embeds `WorkspaceSearchFallbackMetrics` and `WorkspaceSearchIncompleteReason` in public enum variants |
| `ui/search_panel/execution.rs` | imports `WorkspaceSearchTraversalPlan` |
| `crates/lushtext-ui/benches/benchmarks.rs` | addresses `WorkspaceSearchFallbackMetrics` and `WorkspaceSearchTraversalPlan` directly |
| `scripts/check-terminology.py` | names the file path literally |

A service and a `model/` sibling both depend on it, so relocating it under
`ui/search_panel/` would invert dependency direction (`services -> ui`), which
the convention forbids outright. It is already pure (no GTK-family import),
already mutation-scoped through `model/**`, and already carries co-located unit
tests, so the relocation would trade a dependency-direction violation for
nothing. **This decision is closed; a later slot must not re-open it.**

**`model/document/file_load.rs` (462 lines: 279 production, 183 co-located tests) joins
this list — decided by slot 3b.** The census recorded it as "4 consumers,
domain-shaped but sits close to the boundary" and deferred the decision to this
slot. The re-derived reference set is **6 production files**, and it forbids the
move outright:

| Consumer | Layer | What it uses |
| --- | --- | --- |
| `crates/lushtext-model/src/lib.rs` | model | the module declaration |
| **`services/editor_io/mod.rs`** | **services** | `transient_load_weight`, `FileLoadFacts`, `FileLoadPlan` — a **service depending on it**, so relocating under `ui/` would invert dependency direction (`services -> ui`), which the convention forbids outright |
| `ui/plain_disposal.rs` | ui | `decoded_body_reservation_weight` and the shared transient budget — `WFR-PLAIN-DISPOSAL` (cross-cutting, slot 7) |
| `ui/editor_page/load/admission.rs` | ui | the admission policy, request, snapshot, priority, and reservation weight — `WFR-DOCUMENT-LOAD` |
| `ui/editor_page/load/policy.rs` | ui | `SYNCHRONOUS_INSTALL_THRESHOLD_BYTES` — `WFR-DOCUMENT-LOAD` |
| `ui/editor_page/save/policy.rs` | ui | the shared transient budget constant — `WFR-DOCUMENT-SAVE` |

Plus 3 test/bench files. **The consumer count was low and the layer spread was
the point**: its `ui/` consumers span **three** owning workflows
(`WFR-PLAIN-DISPOSAL`, `WFR-DOCUMENT-LOAD`, `WFR-DOCUMENT-SAVE`) — one more than
authoring expected, because slot 3a's relocation of `save_admission.rs` into
`ui/editor_page/save/policy.rs` added a `ui/` consumer. Cross-cutting eligibility
counts **owning workflows**, so three owners clears the bar without the service
argument even being needed.

It is already pure, already mutation-scoped through `model/**`, and already
carries co-located unit tests, so the move would trade a dependency-direction
violation for nothing. **This decision is closed; a later slot must not re-open
it.**

**Six grep false-positive families, recorded so the overcount is not
re-derived.** An earlier authoring pass reported nine `ui/` consumers; six were
name collisions with unrelated symbols rather than references to this module:
`file_load_active` in `ui/automation.rs`; `connect_file_loaded` in
`ui/window/notes/bookmark_execution.rs` (was `notes/mod.rs` before slot 5a) and
the retired ui/window/focus_indexing.rs;
`file_loaded_callbacks` in `ui/editor_page/imp.rs` and `ui/editor_page/mod.rs`;
and a test function name in `ui/window/drafts/`. Match on the import or path,
never on the substring `file_load`.

After the relocations above, `model/` retains 22 of its current 29 files. The
first two have happened: `model/` now holds 27 files, and the two search policy
modules live in `ui/search_panel/policy.rs`.

## Test Seam Census

The four seam kinds and their dispositions come from
`openspec/specs/workflow-evidence-surfaces/spec.md`. The classification below
partitions the **351 `fn *_for_test` definitions**, which is the population that
consolidation acts on. The 639 attribute sites are a different denominator: one
gated `impl` or `mod` block can cover many functions, and many sites gate
struct fields, imports, or in-body hook calls rather than seams.

| Kind | Functions | Disposition |
| --- | --- | --- |
| Inspection | 139 | Consolidate into the workflow's evidence surface |
| Configuration | 96 functions plus 45 override statics | Collapse into one per-workflow test policy value |
| Actuation | 98 | Deferred; each is a missing workflow/presentation boundary |
| Probe / reset | 18 | Retain; no non-test equivalent exists |

The programme's original table recorded inspection as 351 with 300 public. That
351 is the **whole** `_for_test` population, and its 45-configuration and
~150-actuation rows are subsets of the same population rather than disjoint
additions. The partition above supersedes it. Per-workflow counts are in the
[Product Matrix](#product-matrix).

## Seam Value Objects

The repository already contains the target idiom in two shapes, so the
convention is being named and completed rather than invented.

**Ticket plus Facts plus predicate.** A `*Ticket` captures the expectation at
dispatch, a `*Facts` captures observed live state at completion, and a
`*_is_current(ticket, facts)` predicate validates them as a unit. Existing
instances: `BaselineCaptureTicket` + `BaselineCaptureFacts`,
`PeriodicCaptureTicket` + `PeriodicCaptureFacts`, `DraftRestoreTicket` +
`DraftRestoreFacts`. The variant `Ticket::is_current(&editor)` reads live state
directly: `SaveCompletionTicket`, `LocalHistoryReplacementTicket`.

**Coordinator generation identity.** A coordinator owns the generation and
exposes `is_current(generation)`: `SingleFlightCoordinator`,
`MarkdownRenderSession`, `LocalHistoryPreviewCoordinator`,
`FileIndexBuildCoordinator`, `NoteSourceRefreshCoordinator`,
`WorkspaceScanTicket::is_current`.

Three seams remain unreified. Each is named here so its migration change does
not have to rediscover it.

### done: `SessionRestorePlanPermit` + `SessionRestoreAdmission` (`WFR-SESSION-RESTORE`)

**Re-audited, not newly reified.** Both existed and both pass the two-boundary
rule. They live in `ui/window/session_restore/policy.rs`, so the identity types
are GTK-free.

`SessionRestorePlanPermit` carries `{generation, id}` and is the sequencer's whole
basis: it is reserved by `plan_turn`, travels through page mounting into the load
workflow's planning terminal, and comes back to `release_permit` — three module
boundaries. Its `generation()` accessor is what makes a **stale** generation's
terminal un-countable rather than merely late, and slot 4 added the test that
pins it: every prior assertion compared a permit's generation against the
policy's, so both could have reported the same wrong value.

`SessionRestoreAdmission` bundles `{ordinal, tab, permit}` — one descriptor
admitted for this turn together with the permit it reserved. It is constructed
once by the planner and consumed once by the mounter, and keeping the permit
*inside* it is what makes a file-backed admission without a permit
unconstructible.

No value is renamed while crossing these seams.

### done: `BaselineCaptureTicket` / `PeriodicCaptureTicket` + Facts, and `LocalHistoryReplacementTicket` (`WFR-LOCAL-HISTORY`)

**Re-audited, and relocated to the workflow's one `policy.rs`.** All three
existed; what slot 4 changed is *where they live*. The two capture Ticket/Facts
pairs were defined in `ui/editor_page/local_history.rs`, the called surface, and
now live in the canonical `ui/window/local_history/policy.rs` — so the capture
surface **calls** its own workflow's policy rather than defining a private copy.
That is what makes the one-`policy.rs`-per-workflow rule honest for a
two-directory row rather than nominal.

`BaselineCaptureTicket` + `BaselineCaptureFacts` +
`baseline_capture_is_current`: the subtle field is `baseline_slot_empty`. A newer
clean baseline may already have filled the slot, and returning the failed older
text would hand a later capture the wrong "last clean" content.

`PeriodicCaptureTicket` + `PeriodicCaptureFacts` + `periodic_capture_is_current`:
four generations plus path, modified, and live availability. `edit_generation` is
the one that makes a snapshot captured across an edit refuse itself.

`LocalHistoryReplacementTicket` uses the `is_current(&editor)` variant rather than
a separate `Facts`, because its three generations are read from live state at
validation time and there is nothing to capture separately. Its handoff to
`BufferReplacementTicket` is a **named operation** on the migrated replacement
facade, not a reach into its state.

### done: `DraftRestoreTicket` + `DraftRestoreFacts`, `DraftMutationIntent`, and the pipeline triple (`WFR-DRAFT-RECOVERY`)

**Re-audited, with one reclassification.** All gathered in
`ui/window/drafts/seams.rs`.

`DraftRestoreTicket` + `DraftRestoreFacts` + `draft_restore_is_current` is the
reference Ticket/Facts/predicate shape on the highest-consequence path in the
tree, and it is validated **twice**: when the worker returns, and again inside the
bounded replacement's terminal, because the install spans main-loop turns and a
tab reopened, renamed, or edited in between must not receive a stale recovery
body.

`DraftMutationIntent` carries `{draft_id, sequence, epoch}` and is assigned
**synchronously on GTK before any document-sized or filesystem work**, which is
the only reason a later delete can invalidate an older autosave. Freshness uses
**epoch equality, not numeric ordering**, so wraparound stays correct — a test
pins that at `u64::MAX`.

The pipeline's `DirtyDraftCandidate` / `DirtyDraftCompletion` / `AcceptedDraft`
triple qualifies too: each crosses the snapshot, worker, and commit boundaries,
and splitting them is what keeps a *completion* from carrying the buffer handle a
*candidate* needs.

**`DraftCleanupContinuation` is reclassified.** The census named it a seam value
object; it is the journal's **manifest offset**, a `usize` cursor into the record
the journal owns. Recorded here so a later slot does not look for a seam that was
never one.

Task 6.5 asked for particular attention to the archetype defect on the cleanup
path — a value meaning "the inode recorded at inspection" received by a parameter
naming it something else, which would authorize deleting the wrong body. That
value is `DraftOrphanCleanupCandidate::inode` in `services/persistence/draft_service.rs`,
travels as a named struct field from inspection to execution, and is compared
against a freshly-read `fs_metadata::inode` under the same `TargetWriteGuard`
atomic replacement uses. It is never passed positionally, so the defect is
unrepresentable there. Unchanged by this migration.

### done: `BufferReplacementTicket` + `BufferReplacementRequest` (`WFR-BUFFER-REPLACEMENT`)

**Re-audited, not newly reified, and one census claim corrected.** Slot 4 audited
the row's existing values against the two-boundary rule rather than inventing a
parallel shape.

`BufferReplacementTicket` carries `{workflow, generation}` and is the **caller-owned
freshness identity**: it crosses request construction → the parked pending slot →
the session → every scheduled turn → the terminal outcome → the caller's terminal
callback, and it is reconstructed at **five** call sites across four owning
workflows. It qualifies on both halves of the rule. It lives in
`ui/editor_page/buffer_replacement/policy.rs`, so the identity type is GTK-free.

`BufferReplacementRequest` is the workflow's **intent bundle**: ticket + body +
freshness check + terminal callback, constructed **once** at the entry point and
validated as a unit. Its four kind-paired constructors are what make the
archetype defect unrepresentable here — every constructor accepting a guarded
callback also demands a guarded body, so a guarded callback cannot reach a plain
body or the reverse, and terminal teardown matches every legal pairing
exhaustively with no runtime panic arm.

**`BufferReplacementSession` is reclassified.** The pre-migration cell named it a
seam value object; it is not. It holds a `glib::WeakRef`, a `sourceview5::Buffer`,
a `glib::SourceId`, and the boxed callbacks — coordination-owned GTK runtime that
never crosses a workflow boundary. Recorded here so a later slot does not look for
a seam that was never one.

No value is renamed while crossing a seam on this path, and the migration
introduced no `#[expect(clippy::too_many_arguments)]`; the workspace count holds
at 1, the exempt domain catalog constructor.

### done: `LoadRequestTicket` (`WFR-DOCUMENT-LOAD`)

Reified by slot 3b in `ui/editor_page/load/policy.rs`, carrying
`{load_generation, cancel_token}` with the pure predicate
`load_request_is_current` and an `is_current(&editor)` inherent method in
`ui/editor_page/load/admission.rs`. Constructed **once** at the workflow entry
point and validated as a unit at the planning completion, at every admission
drain, and at the worker read completion.

**No `*Facts` companion, and the reason is from the code rather than the
prescription.** Every clause the completion compared — load generation,
cancellation-token identity, and the token's own flag — is *live editor state*
read at validation time, so the `is_current(&editor)` variant the matrix
prescribed is the right shape; a `Facts` value would only have re-wrapped the
editor. This is the same shape as `SaveCompletionTicket`, and deliberately not
the Ticket + Facts shape of `QueuedSaveTicket`, whose predicate compares
dispatch-time expectation against separately-captured observations.

**What it removed.** The pair was grouped inside the retired
`load_runtime`'s request type, then exploded back into loose `generation` and
`cancel` parameters at both dispatch sites and compared clause by clause at the
completion — three places where a value could arrive in a parameter naming it
something else. It is now one value, and a mismatched call is a type error.

**A second, deliberately weaker predicate stayed separate.**
`installation_is_current` guards each bounded install slice and compares only the
generation and the editor's *current* token, without token identity. Merging it
into the ticket's predicate would have changed behavior: an installation is
already the newest request's own work, so it must re-read the live token rather
than assert it is still the one it was dispatched with. The two predicates are
distinct because the windows they guard are distinct.

### done: `QueuedSaveTicket` + `QueuedSaveFacts` (`WFR-DOCUMENT-SAVE`)

Reified by slot 3a in `ui/editor_page/save/policy.rs`, carrying
`{save_generation, path, explicit_destination, required_modified,
close_session_identity}` and validated by one
`queued_save_is_current(&ticket, &facts)` predicate. The ticket is built once, in
the queue stage, and carried through the drain and admission unchanged.

What it removed: five loose parameters threaded through the retired
`SaveSubmission` → `QueuedSave` → `begin_admitted_save` →
`queued_save_is_current` chain; the clause-by-clause freshness comparison
rebuilt at each call site; and the programme's only non-catalog
`#[expect(clippy::too_many_arguments)]`.

**The `explicit_destination` versus `cancel_pending_load` resolution.** This is
the seam that held the archetype defect: one boolean stored as
`cancel_pending_load` and handed positionally into a parameter named
`explicit_destination`, across three forwarding hops of which two crossed the
rename. Slot 3a decided **from the code** that one value can honestly carry both
meanings — all three callers (plain save, Save As, close-with-changes save) want
them together — so there is **one** field, named for the user's intent, and the
cancellation consequence is derived through the named pure predicate
`save_may_preempt_pending_load`.

Two distinct mechanisms keep the defect from returning, and conflating them
overstates what the derivation does. **`QueuedSaveTicket` supplies the type
safety**: the freshness predicate takes the ticket and `QueuedSaveFacts` instead
of five positional scalars, so a value can no longer land in a parameter that
names it something else — the miswired call is a type error. **The derivation
supplies the readability**: `save_may_preempt_pending_load` is `bool -> bool` and
proves nothing to the compiler, but it puts the inference in the code under a
name rather than leaving one boolean silently serving two meanings.

Since `keep-keystrokes-during-install` (design D12) the derivation no longer
lets a Save As pre-empt a load in flight: every save is refused while one is,
because a Save As that cancelled the load wrote the still-empty buffer and
truncated the file it named. It now only decides whether a save withdraws a
reload queued during final projection. The admission stage gained one helper,
`whole_document_refusal`, checked at the queue and again after `cancel_load`;
no role, seam or evidence field changed.

Both failure modes are pinned by a pure test rather than left to review: a plain
save that wrongly claimed an explicit destination would skip the path comparison
protecting it from writing a stale target, and a Save As that stopped pre-empting
the pending load would race a load into a just-saved buffer.

### done: `ReplacePreviewTicket` + `ReplacePreviewFacts` (`WFR-SEARCH-REPLACE`)

Reified by slot 1 in `ui/search_panel/policy.rs`. The ticket carries
`{generation, query_spec}` and is validated as one unit against live
`ReplacePreviewFacts {generation, pending, query_spec}` by
`ReplacePreviewTicket::is_current`. It is constructed at exactly one place,
`issue_preview_ticket`, which both preview entry points (preview generation and
checked apply) call, so generation and query spec can no longer drift apart.

What it removed: the loose
`spawn_preview_selection(generation, expected_query_spec, ...)` boundary is now
`apply_checked_replacements(ticket, ...)`; the duplicated three-clause freshness
comparison at the two worker completions is one `is_current` call; and the two
generation-only re-dispatch variants are one documented `may_dispatch`
predicate, which deliberately omits the query clause because a retained request
has not produced a result yet. `ReplacePreviewRequest` now holds the ticket
instead of separate generation and query-spec fields.

### done: `NotesBrowserTicket` + `NotesBrowserFacts` (`WFR-NOTES-BOOKMARKS`)

Reified by slot 5a in `ui/window/notes/seams.rs`, closing the row's `required`
entry. The census cell described the bundle as `{generation, mode}` with the
`is_current(generation) && mode == mode && !disposed` triple duplicated at **two**
sites; the code has **three** completion sites, the third being the closed-file
bookmark-excerpt preview with a documented two-clause variant.

**The reification goes further than the cell asked, and the reason is the defect
class the seam rule exists for.** The three stages own **three different
generation counters** — the source refresh coordinator, the browser query
coordinator, and the excerpt preview coordinator. A plain `{generation, mode}`
struct would let a query generation be validated against source facts: both are
`u64`, both are called `generation`, and the mistake is invisible to review and to
tests because either value reads correctly on its own. The ticket is therefore
**phantom-typed by flight** (`SourceFlight`, `QueryFlight`, `PreviewFlight`), so a
cross-coordinator comparison is a **compile error** rather than a stale publish.

Mode gating is declared per flight through one associated constant.
`PreviewFlight` declares it `false`, which preserves the preview path's existing
weaker predicate **exactly**: a closed-file excerpt belongs to a selected *row*,
and its publication path revalidates that row's path and line through
`selected_bookmark_matches`, which is strictly stronger than a mode comparison.
Gating it on mode as well would have been a behavior change, so the weaker
predicate is declared rather than applied by accident — the shape slot 3b used for
`installation_is_current`.

Also closed here: **`NoteSourceRefreshCoordinator` is retired** into
`services::single_flight::SingleFlightCoordinator` as three type aliases, ending
the deferral slot 2a opened and slot 4 restated. The stated blocker — that
deduping the type changes `NotesBrowserRuntimeSnapshot`'s shape — dissolved
because slot 5a folds that snapshot into the row's evidence surface anyway. One
authoring claim was **stronger** than stated: the cancellation type did not merely
differ by name, because `NoteSourceRefreshStart` already carried
`PaletteSearchCancellation`, which `services/palette/runtime.rs:14` already
aliases to `single_flight::FlightCancellation`. ~100 duplicated lines of
submit/finish/supersede logic are gone, and the palette's instance changed at
**type level only**, with its `command-palette-index` readiness blocker still
calling `has_work()` and no palette snapshot field changing shape.

### done: `WorkspaceWatchTicket` (`WFR-WORKSPACE-TREE`) — landed by slot 5b

`WorkspaceWatchTicket` + `WorkspaceWatchFacts` + `WorkspaceWatchDisposition` in
`crates/lushtext-ui/src/ui/sidebar/seams.rs`, carrying
`{targets_generation, lifetime_generation}`. The pair previously travelled as a
loose `(section_weak, generation, lifetime)` tuple into the watch-install worker
and was compared clause-by-clause in the completion closure. Both halves are
`u64`-backed monotonic counters, so **nothing but argument order distinguished
them** — while the two mismatches mean opposite things: a stale *lifetime* retires
the worker's watcher, a stale *targets* generation **re-enters** the install.

The predicate is therefore **not** an `is_current` bool. It returns a named
three-way `WorkspaceWatchDisposition` (`Install` / `Retire` / `Restart`), because a
single bool collapsing "this section is gone" into "this generation is stale" would
silently pick one of the two behaviours for both cases. Lifetime is checked first,
preserving the original clause order exactly, and that ordering has its own test.
Named for the decision rather than the question, per the naming lesson
`WFR-NOTES-BOOKMARKS` recorded.

The two generation newtypes moved here from
`workspace_section/watch_targets.rs` as part of that module's dissolution — they
are seam values, existing to be captured at dispatch and compared at completion.
The move also **closed an encapsulation gap**: the mirror bookkeeping used to
advance the target generation by writing its tuple field directly, which became a
privacy error and is now a `next()` method, so nothing outside the seam module can
set a generation to an arbitrary value.

Distinct from `WorkspaceScanTicket`, which already reifies the scan side of the
same workflow and which slot 5b audited as needing no change.

### Rows that correctly require no value object

`WFR-EDITOR-FIND`, `WFR-ENCODING`, `WFR-PRINT`, `WFR-SHELL-LAYOUT`, and
`WFR-AUTOMATION-SPINE` have no field bundle
crossing two or more boundaries. Each row states the evidence. These are
complete rows, not unresolved ones: the convention explicitly does not force
reification of every long signature.

## Evidence Surface Baseline

The tree already contains 4 `*Evidence` types and 33 internal `*Snapshot`
types alongside the 18 `Automation*Snapshot` types. Only one workflow
(`WFR-SESSION-RESTORE`) exposes a canonical `evidence()` accessor. The
consolidation work is therefore mostly canonicalizing and completing existing
typed observation, not replacing untyped getters wholesale.

Existing `*Evidence` types: `SessionRestoreEvidence` (`pub(super)`),
`DisposalPressureEvidence` (`pub`), `WorkspaceScanPressureEvidence` (`pub`),
`NoteScoringEquivalenceEvidence` (`pub`). Their inconsistent visibility was
itself a census finding, and it is settled: the one rule is the narrowest
visibility an evidence surface's readers require, with a pre-existing wider type
narrowed to it, so the surface stays an internal type of the owning crate. See
[Settled Conventions](#settled-conventions) and
`openspec/specs/workflow-evidence-surfaces/spec.md`.

## Outlier Resolutions

The three known outliers are resolved here, before the convention becomes
normative.

### `minimap.rs` — RESOLVED by slot 6

**Migrated. This entry is kept as the record of a deferral that was honoured
rather than shortcut**; the row's current state is in
[Migrated Workflow Roles](#wfr-minimap-1).

The deferral was correct on its own terms and each of its three reasons was paid
rather than waived: the stream-frame visual geometry lane ran as a primary
acceptance gate, the 14 `exclude_re` entries retired only *after* the pure
projection math reached a `policy.rs` the mutation scope names by convention, and
the decomposition benefited from five settled facade shapes. Two of the three
premises were also found **wrong in the row's favour** when re-derived: the file
is 3,779 **raw** but 2,509 **production**, and the four `fit_projected_bounds`
exclusions among the fourteen had already stopped matching any generated mutant.

The original text follows.

3,779 lines, the largest single file in `ui/`. Owns `MinimapAnalysisSession`
(already a reified `{generation, lifetime}` seam) and the single consumer of
`minimap_analysis.rs`, so it *conforms in principle*: single-consumer
policy relocates cleanly and the seam is already a value object.

Deferred to migration slot 6 for three reasons that are about proof cost, not
about fit:

1. Its rendered output carries pixel-verified visual geometry invariants with
   named `pixel_anchors` and animation-frame stability requirements. Any change
   that can reflow the editor while the minimap is visible needs same-session
   visual geometry proof with stream-frame capture, which is the most expensive
   acceptance gate in the repo.
2. Retiring its 14 `exclude_re` entries and 66 enumerated method names is only
   safe once pure projection math sits in a `policy.rs` that the mutation scope
   reaches by convention. Doing that before the convention has two proofs risks
   dropping mutation coverage silently.
3. At 3,779 lines the facade extraction is the largest decomposition in the
   programme, so it benefits most from a settled facade shape.

A later change MUST NOT promote it earlier to "get the big win first". Slot 6
did not: it was the slot the census assigned.

### `model/document/editor_memory.rs` — exempt

469 lines, referenced from 7 files across 5 modules and 3 distinct workflows
(`WFR-DOCUMENT-SAVE`, `WFR-DOCUMENT-LOAD`, `WFR-COMMAND-PALETTE` focus
indexing, plus the shell's editor page lifecycle). `EditorResidencyLedger` is
residency policy shared by every workflow that can retain or release an editor.

It stays in `model/` and is recorded as cross-cutting. A later migration change
MUST NOT force it into one workflow's `policy.rs`; doing so would make two
unrelated workflows import a third workflow's private policy module.

### `ui/markdown_preview/**` — deferred

Decomposed by an earlier change into 2,541 lines plus four modules, then
further split by `continue-markdown-preview-past-oversized-blocks` into
`continuation.rs` (generation-owned cross-turn projection state) and
`text_flow.rs` (stateless text-flow primitives), leaving `mod.rs` at 1,985 lines
(11,274 lines across 11 files including `ui/window/preview.rs` and
`services/notes/markdown_render/mod.rs`). That
decomposition already satisfies the module-boundary half of the convention:
responsibilities are split, and `MarkdownRenderSession::is_current(generation)`,
`MarkdownCarrySignature`/`MarkdownOpenContainer`, and `MarkdownBlockOmission`
already reify the workflow's seams.

What it lacks is the narrative facade and a single evidence surface; the
continuation split was forced by the file-size rule and deliberately declared no
coordination roles, so the row stays `deferred` rather than advancing. Because the
expensive half is done and must not be redone, it does not justify its own
migration change; it is deferred to the residual sweep (slot 7), which adds the
facade and evidence surface only.

This row is `deferred` rather than `conforming` deliberately: `conforming` would
imply no remaining work and let the sweep skip it.

## Cross-Cutting Coordination

### `plain_disposal` placement — resolved: cross-cutting, stays

`model/document/plain_disposal.rs` has exactly one consumer file, which made it look
like a co-location candidate. The census resolves this against relocation:

- Its single consumer is `ui/plain_disposal.rs`, the module's **own adapter**.
  The pair is one cross-cutting coordination module already correctly split
  across the purity boundary, not a workflow's private policy.
- That adapter is consumed by **21 files across 10 workflows**, and
  `DisposalOwned<T>` appears in the signatures of search/replace, drafts, load,
  local history, buffer replacement, markdown preview, command palette, notes,
  session persistence, and buffer snapshot. Co-locating it under any one
  workflow would make the other nine import a peer workflow's internals.

It also stays out of GTK Lush scope. It encodes LushText's payload admission
budget and retirement policy rather than generic toolkit machinery, which fails
the family's leaf-crate test and is excluded by this programme's non-goals.
Renaming is not required: `plain_disposal` already names the domain concept
(retiring plain, non-GTK payloads off the main thread) rather than a mechanism.

`WFR-BUFFER-SNAPSHOT` and `WFR-BUFFER-REPLACEMENT` are cross-cutting on the
same grounds and are recorded as such.

### `WFR-DOCUMENT-SCALE` — cross-cutting, added by `document-scale-policy`

The document scale policy is not a workflow with its own stage order: the load
publish stage, the save accept terminal and the buffer-replacement terminals
call it, and the buffer's own signals drive its edit-time watch. Its pure half
is three `model/` modules — `document_scale.rs` (the monotone policy that
replaced the byte-only `FileSizeCheck`), `paragraph_boundary.rs` (the one
GTK-matching paragraph-boundary function, the profile accumulator and fold), and
`paragraph_profile_watch.rs` (the edit-time watch core) — and its GTK half is
`ui/editor_page/document_scale.rs`, cross-cutting coordination with no role.
Co-locating either half beside one workflow would make five others reach into a
peer's role home. Every load, save, minimap, find and local-history consumer
reads `LushtextEditorPage::document_scale()` or the byte-only
`DocumentScale::for_total_bytes`, never a forked threshold.

`explore-editing-long-paragraphs` (C5) added two more pure modules and their
GTK halves under the same classification: `model/document/paragraph_wrap.rs` with
`ui/editor_page/paragraph_wrap.rs` (paragraphs longer than `L_WRAP_EDIT` are
shown unwrapped by a no-wrap tag, whose first character decides (A53); `DocumentScale::wrap_allowed`
reports it), and `model/document/surrounding_text.rs` with
`ui/editor_page/surrounding_text.rs` (the input method's surrounding text is a
bounded window around the cursor). Both GTK halves own no decision and carry no
role.

## Migration Order And Risk Tiers

Order is by increasing risk, and every `tier-3` slot follows at least two
completed lower-risk migrations.

**Slot 2 was the one place where that rule needed an explicit decision, and the
decision was to split it into 2a and 2b.** Slot 2 carried a tier-3 half (the
Replace All write path and its undo journal) while only one completed lower-risk
migration preceded it, slot 1's tier-2 exemplar. The alternative was to sequence
the tier-2 `WFR-COMMAND-PALETTE` migration first inside one change. The split was
taken because the two-proof rule wants a *completed* migration and completion is
observable only at the change boundary: sequenced inside one change the gate is a
promise in a task list, whereas as two changes `invowk cmd check workflow-boundaries`
enforces it — 2b cannot pass until this matrix marks `WFR-COMMAND-PALETTE`
migrated and the programme record's ledger marks slot 2a complete. Slots 3
through 7 keep their numbers.

| Slot | Change scope | Workflows | Highest tier |
| --- | --- | --- | --- |
| 1 | Census, convention, enablers, exemplar (`normalize-workflow-readability-boundaries`, complete) | `WFR-SEARCH-REPLACE` search and preview half only | tier-2 |
| 2a | Palette migration, facade budget, first automation projections beyond search (`migrate-command-palette-workflow-readability`) | `WFR-COMMAND-PALETTE`, first `WFR-AUTOMATION-SPINE` projections beyond the search fields | tier-2 |
| 2b | Search/replace completion (`complete-search-replace-workflow-readability`) | `WFR-SEARCH-REPLACE` replace and undo half, continuing `WFR-AUTOMATION-SPINE` projections | tier-3 |
| 3a | Save (`migrate-document-save-workflow-readability`) | `WFR-DOCUMENT-SAVE` | tier-3 |
| 3b | Load (`migrate-document-load-workflow-readability`) | `WFR-DOCUMENT-LOAD` | tier-3 |
| 4 | User-content restore family | `WFR-DRAFT-RECOVERY`, `WFR-SESSION-RESTORE`, `WFR-LOCAL-HISTORY`, `WFR-BUFFER-REPLACEMENT` | tier-3 |
| 5 | Workspace tree and notes | `WFR-WORKSPACE-TREE`, `WFR-NOTES-BOOKMARKS` | tier-3 |
| 6 | Minimap | `WFR-MINIMAP` | tier-2 logic, highest proof cost |
| 7a | Residual row sweep, **complete** | `WFR-PRINT`, `WFR-EDITOR-FIND`, `WFR-STATUS-NOTIFICATIONS`, `WFR-ENCODING`, `WFR-MARKDOWN-PREVIEW` migrated; `WFR-BUFFER-SNAPSHOT` surface obligations discharged; the last hand-listed `examine_globs` entry retired | tier-2 (preview) |
| 7b | Programme close (**complete**) | `WFR-SHELL-LAYOUT` superseded by seven rows, `WFR-PLAIN-DISPOSAL`'s lane surface, `WFR-AUTOMATION-SPINE`'s terminal status, capability deltas 1 and 2, the §E3 visual-proof re-key, the re-derived coverage proof, and the programme closeout. **The "remaining argument suppressions" item is discharged by recording rather than by removal**: exactly **one** `#[expect(clippy::too_many_arguments)]` exists, at `model/automation/action_catalog.rs:178` — the exempt domain catalog constructor whose parameters each name a documented external contract field, which `.agents/rules/workflow-convention.md` places **outside** the seam rule — and **zero** `#[allow]` of that lint exist anywhere. Both counts re-derived in this change. The item is removed from this row rather than left to read as unfinished work | tier-3 (disposal) |

Slot 1 is the only slot whose workflow is not migrated end to end, by design:
the exemplar deliberately scopes to the non-writing half so the pattern is
proven before any user-data path is touched.

**Artifacts each slot is expected to need.** Slot 1 carried proposal, design,
tasks, and two new capability specs. Slots 2a through 5 and 7 are expected to
need a **proposal and tasks, plus the minimum spec delta strict validation
requires**, because this matrix and the capability specs already hold the
contract: a migration consumes the convention and checks off rows. The earlier
wording said "only a proposal and tasks", which `openspec validate --strict`
cannot satisfy — it fails any change with no `specs/` delta ("Change must have at
least one delta"), so every slot carries one. What still signals an incomplete
phase-0 contract is a delta that *adds obligations or capabilities*, not a delta
that restates a fulfilled future-tense requirement or closes an adjacency the
convention already sanctions. Slot 6 (minimap) is the expected exception for a
**design** document, for its pixel-verified geometry under animation frames. When
a migration does need a new obligation or capability, the retroactive-amendment
rule in [Completion Rule](#completion-rule) applies to the fix.

**Slot 1 residue: all six obligations are discharged.** `WFR-SEARCH-REPLACE` is
now `migrated` end to end. Two obligations were paid by slot 2a — the normative
facade line budget number (declared at 370, see
[Facade size budget](#facade-size-budget)) and the first
`WFR-AUTOMATION-SPINE` projections beyond the search fields
(`window.command_palette` and both palette readiness blockers). The remaining
four were paid by slot 2b:

| Obligation | Outcome |
| --- | --- |
| the Replace All write path and its undo journal | migrated; `journal.rs` owns it, and the write-side seams are classified under [WFR-SEARCH-REPLACE](#wfr-search-replace) |
| `replace.rs`'s final coordination role name or names | `replace_execution.rs` plus `journal.rs`; `journal` was added to the bounded set |
| making `activate_undo_replacements` a delegation | **already done by slot 1's result-cap fix.** The residue text was stale: the facade holds a one-line call to `journal::hand_back_undo_backup` that reads no transaction state and mutates no widget. The residual asymmetry was one layer out, in `ui/window/search.rs`'s undo path, which claimed the transaction, re-showed the undo button on two early returns, reserved capacity, and installed the remainder backup inline. Slot 2b fixed **that**, through `journal::begin_undo_restore` (returning `UndoRestoreClaim`) and `journal::finish_undo_restore`. A future session must not re-open the facade item, nor conclude the window-side work was skipped |
| `model/workspace/workspace_search.rs`'s relocation decision | **it stays in `model/`**; see [Modules confirmed as domain and staying in `model/`](#modules-confirmed-as-domain-and-staying-in-model) |

Slot 2b did **not** re-plan the capped-result delivery fix or the `WalkStop`
stop-semantics split — both landed in slot 1 and are recorded under
[WFR-SEARCH-REPLACE](#wfr-search-replace).

The change-level view of these slots, with the same list in a machine-readable
slot ledger that `invowk cmd check workflow-boundaries` compares against this matrix,
lives in `docs/next/workflow-readability.md`. Advancing a slot means updating
both files in the same change.

`WFR-EDITOR-MEMORY` and `WFR-MIGRATION-LEDGER` have no slot. They are
cross-cutting policy that stays where it is; their rows exist so a later change
cannot silently relocate them.

## Census Findings For Convention Settling

These findings were the inputs to slot 1's convention section. They are
recorded here because they change what the convention must say, and a later
session must not have to rediscover them.

**Disposition after section 2.** Findings 1, 2, 3, and 4 produced spec amendments:
the established seam shape must be reused rather than paralleled, evidence surfaces
share one visibility rule and fold in pre-existing typed observation, a workflow
with no qualifying bundle counts as a complete row, and workflow code asserts zero
argument-count suppressions. Findings 5 and 8 are definitional and live in
[Measurement Definitions](#measurement-definitions) and the
[Policy Module Census](#policy-module-census). Findings 6 and 7 are absorbed into
this matrix's risk tiers and migration slots; the programme record written in
section 7 must carry them forward rather than restating the superseded figures.

1. **The `Ticket` + `Facts` + `*_is_current` idiom already exists** in three
   workflows. The convention should name and require this existing idiom rather
   than introduce a differently shaped value object.
2. **Evidence surfaces already exist in four places** with inconsistent
   visibility (`pub` versus `pub(super)`), and 33 internal `*Snapshot` types
   already carry typed observation. The convention must fix one visibility rule
   and say how existing snapshot types fold into a workflow's single surface.
3. **The seam value object rule and the long-signature metric do not agree.**
   `WFR-SEARCH-REPLACE` contains exactly one function with 6 or more
   non-receiver parameters, and it is `SearchResultItem::new_match`, a row-item
   constructor the convention explicitly exempts. The exemplar's real seam work
   is a two-field bundle that the long-signature metric cannot see. The
   programme's "reifies 2 of 90 long signatures" figure should be restated in
   terms of seams reified, not signatures shortened.
4. **`#[expect(clippy::too_many_arguments)]` has only two occurrences**, and one
   is `model/automation/action_catalog.rs:178`, a catalog row builder rather than a
   workflow seam. A hard zero is reachable for workflow code; the catalog
   builder needs an explicit decision.
5. **The `exclude_re` figure needs restating.** There are 71 entries: 50
   services-scoped, 20 ui-scoped, 1 unscoped. The minimap block is 14 entries
   enumerating 66 method names over 17 physical lines, not roughly 40 entries.
6. **The exemplar's risk description needs qualification.** `WFR-SEARCH-REPLACE`
   as a whole reaches tier-3, because Replace All mutates user files and owns an
   undo journal (`services/search/search_backup.rs`, 1,334 lines). The exemplar's
   scope excludes that write path, so slot 1 stays tier-2, but the row must not
   be described as a workflow that touches no user data.
7. **The remaining-scope table omits two workflows.** `WFR-LOCAL-HISTORY` and
   `WFR-BUFFER-REPLACEMENT` persist and install user content but appear in no
   named migration change. This matrix assigns them to slot 4 alongside the
   draft and session restore family, because `buffer_replacement` is the shared
   installation mechanism for local-history restore and Replace All undo.
8. **The census found three previously unlisted single-workflow policy
   modules** (`workspace_scan.rs`, `workspace_persistence.rs`,
   `workspace_search.rs`), so the relocation count is larger than the known
   eight mechanism modules implied.

## Surfaces With No Coordination Tier

These are enumerated so census completeness is provable. None is a workflow:
each is a widget, helper, or infrastructure module with no ordered stages and no
coordination role, and none carries a seam value object obligation.

`ui/preferences/**`, `ui/properties_panel/**`,
`ui/theme.rs`, `ui/accessibility.rs`, `ui/workspace_visibility.rs`, `ui/editor_page/accessibility.rs`,
`ui/sidebar/file_tree_item.rs`, `services/filesystem/**`,
`services/persistence/durable_write.rs`, `services/persistence/json_store.rs`,
`services/persistence/json_format.rs`, `services/coordination/single_flight.rs`, `services/coordination/sync.rs`.

`services/coordination/single_flight.rs` and `services/coordination/sync.rs` are shared coordination
primitives consumed through the workflows that own their generations; they are
covered by `WFR-*` rows rather than owning one.

**Populated in slot 7b (its task 5.5), per surface, with evidence for all three
properties the preamble claims.** The list's preamble asserts *no ordered
stages*, *no coordination role*, and *no seam value-object obligation*; before
this slot it asserted them for a bare name list, which is a claim without a
measurement.

| Surface | No ordered stages | No coordination role | No seam obligation |
| --- | --- | --- | --- |
| `ui/window/workspace_scope.rs` (48 lines) | four accessors that read and write one scalar and push it to its consumers synchronously | same | one `WorkspaceScope` enum, already a domain value |
| `ui/properties_panel/**` (333 lines) | declares 2 `pub fn`s, has exactly one production caller (`documents.rs`, inside `refresh_status_bar`), and no shell stage order calls it | same | projection only |
| `ui/window/mod.rs`'s `setup_theme_selector` (~100 lines) | **slot 7b's task 0.5d decision.** A `gio::Settings` -> `libadwaita::StyleManager` projection installed once, plus a dark-notify handler. It is **not** a stage of the geometry sequence, and the check is concrete: it reads no paned position, no allocation, no breakpoint condition, and no width key, and nothing in the geometry sequence calls it | same | one `ColorScheme` value |

**Two entries the expectation named and that do NOT belong here**, recorded so
the correction is visible rather than read as an omission:

- `ui/open_popover/item.rs` — it is the row model object
  `WFR-RECENT-DOCUMENTS`'s factory binds, so it is that row's **called
  presentation surface**, not a surface outside the census. A migrated row's
  presentation surface is attributed *by the row*.
- the retired ui/window/transient_surfaces.rs — **must not be re-added**, and cannot be:
  it is retired. §D1 rejected it as a tier-list entry on the code, because it
  held a strictly ordered five-surface ladder plus a one-tick idle latch, which
  makes the "no ordered stages" claim false for it. It is now
  `WFR-TRANSIENT-DISMISSAL`.

**`ui/window/actions.rs` is not demoted here either.** It retains protected
geometry code — the two toggle action bodies that persist user intent — and is a
literal key in three visual-proof predicates. Demoting it would be a scope change
argued on a rename rather than on behaviour.

The census originally also listed a shrinkable-bin module under `ui/` here. That
widget had already graduated into the GTK Lush family as
`crates/gtk-lush/widgets/src/clip_bin/`, so the entry named a path that no
longer exists; it is dropped rather than repointed, because GTK Lush crates are
governed by `crates/gtk-lush/GOVERNANCE.md` and are outside this convention's
scope.

Crate infrastructure outside the census: `lib.rs`, `main.rs`, `app.rs`,
`config.rs`, `fuzzing.rs`.

**Coverage proof — re-derived in slot 7b under a stated predicate.**

**Three figures were in circulation for one denominator** — this proof read
**198**, slot 7a recorded **266**, and a count taken while authoring slot 7b gave
**286** — and *that disagreement was itself the finding*. Its cause is now
stated, because a denominator without a predicate is not a measurement:

- the file count **grows with every migration**, because the convention replaces
  one large module with a facade plus several small role files. 198 -> 266 -> 286
  -> 306 is mostly the convention working, not drift;
- the three figures used **different predicates**. Whether separate-file
  `#[cfg(test)] mod tests;` modules count as production, and whether the crate's
  root-level infrastructure files are inside the denominator, each move the
  number by a handful. None of the three said which it used.

**The predicate, stated.** Every `*.rs` file under
`crates/lushtext-ui/src`, minus files a sibling declares as
`#[cfg(test)] mod <name>;` (which a naive per-file scan counts as production),
minus the crate's root-level infrastructure files.

| Quantity | Count |
| --- | --- |
| `*.rs` files under `crates/lushtext-ui/src` | **323** |
| separate-file `#[cfg(test)]` modules (the service test files now live in `crates/lushtext-services/src`) | 0 |
| production + gated Kani proof files (`314` non-Kani + `9` `kani_proofs.rs`) in `crates/lushtext-ui/src` | **323** |
| crate infrastructure at the crate root (`lib.rs`, `app.rs`, `config.rs`, `fuzzing.rs`) | 4 |
| **UI modules attributable to a matrix row or cross-cutting list** | **319** |

Pure domain types and application/service modules live in `crates/lushtext-model/src` and `crates/lushtext-services/src` after the workspace crate split; the 319 `ui/**` files in `crates/lushtext-ui/src` are accounted for below.

**Attribution, by directory.** Every one of the 319 `ui/**` files is reached:

| Files | Directory | Attributed to |
| --- | --- | --- |
| 20 | `ui/*.rs` | `mod.rs` plus the cross-cutting/automation/projection modules (`accessibility.rs`, `automation.rs`, `buffer_snapshot.rs`, `font_zoom.rs`, `plain_disposal.rs`, `theme.rs`, `workspace_visibility.rs`, etc.) listed above |
| 13 | `ui/command_palette/**` | `WFR-COMMAND-PALETTE` |
| 26 | `ui/editor_page/*.rs` | `WFR-DOCUMENT-LOAD` and `WFR-DOCUMENT-SAVE` share the page; `accessibility.rs` is in the list above |
| 5 / 9 / 12 / 14 / 5 | the five `ui/editor_page/` role homes: `buffer_replacement`, `load`, `minimap`, `protected_view`, `save` | `WFR-BUFFER-REPLACEMENT`, `WFR-DOCUMENT-LOAD`, `WFR-MINIMAP`, `WFR-PROTECTED-VIEW`, `WFR-DOCUMENT-SAVE` |
| 2 | `ui/font_zoom/**` | `WFR-FONT-ZOOM` (`policy.rs`, `policy/kani_proofs.rs`) |
| 2 | `ui/info_bar/**` | `WFR-STATUS-NOTIFICATIONS` |
| 18 | `ui/markdown_preview/**` | `WFR-MARKDOWN-PREVIEW` |
| 5 | `ui/open_popover/**` | `WFR-RECENT-DOCUMENTS` |
| 8 / 2 / 2 | `ui/preferences/**`, `ui/properties_panel/**`, `ui/row_text/**` | the cross-cutting / preferences (including `migration_diagnostics.rs` and `orphan_relink.rs`) / shared row-text list above |
| 4 / 16 | `ui/search_bar/**`, `ui/search_panel/**` | `WFR-EDITOR-FIND`, `WFR-SEARCH-REPLACE` |
| 34 | `ui/sidebar/**` | `WFR-WORKSPACE-TREE` (including `workspace_section/move_execution.rs` and `policy/kani_proofs.rs`), except `file_tree_item.rs` (list above) and `width_preset.rs` (`WFR-SHELL-GEOMETRY`) |
| 2 | `ui/status_bar/**` | `WFR-STATUS-NOTIFICATIONS` |
| 17 | `ui/window/*.rs` | the shell rows (graduated the single-file zoom facade into `ui/window/zoom/`) |
| 6 / 11 / 2 / 4 / 5 / 4 / 6 / 7 / 17 / 4 / 5 / 6 / 11 / 5 / 4 / 6 | the sixteen `ui/window/` workflow role homes: `composition`, `drafts`, `editor_focus`, `editor_memory_eviction`, `encoding`, `focus_mode`, `geometry`, `local_history`, `notes`, `notifications`, `print`, `session_restore`, `tab_overflow`, `tab_strip`, `transient_dismissal`, `zoom` | the row of the same name (`notes` grew `16 -> 17` with `editor_execution/discard.rs`) |

**The split changed the attribution table**, which is why re-deriving it was
required work rather than a confirmation: six new role-home directories appear in
it that did not exist when the previous proof was written, and one directory
(`ui/window/`) lost three files to them while gaining two shared modules.

## Settled Conventions

These four conventions were settled from the census evidence above and are recorded
normatively in the capability specs. A later change that wants to revisit one must
amend the spec and re-migrate every already-migrated row in the same change.

### Role file names

| Role | File name | Notes |
| --- | --- | --- |
| Facade | the workflow's public module surface | narrates stages, delegates everything |
| Pure policy | `policy.rs` | one per workflow; no GTK-family imports |
| Evidence | `evidence.rs` | one per workflow; one visibility rule — the narrowest visibility its readers require, and a pre-existing wider evidence type is narrowed to it rather than left wide |
| Coordination | bounded set of job names: `admission`, `execution`, `retirement`, `watch`, `journal`, optionally prefixed with the stage order served (`index_execution`, `replace_execution`) | a workflow may own more than one |

The convention deliberately does **not** fix a single coordination file name. The
census found `runtime` already naming three different jobs across four files, and
`ui/editor_page/` and `ui/window/` host 8 and 12 workflows respectively, so one fixed
name would force a subdirectory-per-workflow restructuring of roughly 20 workflows.
Role names are scoped within a shared directory instead. A coordination job that no
listed role name describes requires a spec amendment to add the name.

**Two permitted role homes, chosen per workflow.** The `policy.rs` and
`evidence.rs` names above are fixed at one each per workflow, so two workflows in
one directory cannot both use them, and a workflow-prefixed `save_policy.rs` is
not an available substitute: the default mutation scope reaches pure policy
through the literal `crates/lushtext-ui/src/ui/**/policy.rs` glob, so a
prefixed file leaves the scope, which
[`mutation-testing`](../openspec/specs/mutation-testing/spec.md) classifies as a
blocking coverage regression. Slot 3a closed that adjacency: where a directory
hosts more than one workflow, a migrated workflow's roles MAY live in a
**per-workflow subdirectory** of it whose `mod.rs` is the facade and whose role
files keep the unqualified names `policy.rs`, `evidence.rs`, and the unqualified
bounded coordination names. The subdirectory is named for the workflow in its own
domain vocabulary (`ui/editor_page/save/`). This is a permitted home, not a
required one — a workflow whose role file names do not collide with a sibling's
keeps flat, workflow-scoped names in the shared directory, and migration still
never requires restructuring a whole directory into one subdirectory per
workflow. Each migrated row records which home it chose under
[Migrated Workflow Roles](#migrated-workflow-roles).

**Stage-order qualification.** Where **one** workflow owns more than one ordered
stage order in a single directory and more than one of those stage orders needs a
coordination module of the same shape, the module name MAY qualify a bounded role
name with the stage order it serves. The qualifier uses the workflow's own domain
vocabulary and the suffix stays a bounded role name, so the bounded set is not
widened. A workflow must not take an ill-fitting bounded name merely because the
fitting one is already spent on a different stage order of the same workflow.
Slot 2a hit this first: the palette owns a query search and an incremental
file-index mutation, and both need an `execution` module, so they are
`query_execution.rs` and `index_execution.rs` while `retirement.rs` stays
unqualified because only one stage order retires anything.

**The bounded set is reviewed, not gated.** `invowk cmd check workflow-boundaries`
validates that a migrated row's declared role paths *exist*; it does not verify
that a coordination module's name is drawn from the set. No migration may rely on
a gate to reject an off-set name.

### Facade size budget

**Declared and active.** The number was derived from the exemplar's facade
(`crates/lushtext-ui/src/ui/search_panel/mod.rs`) as it measured **at slot 1**:
**350 physical lines**, of which 75 were the module-doc stage narration and 166
were non-comment, non-blank lines, narrating 6 of its inversions across two stage
orders. It measured 357 lines when the migration landed and 350 after the
result-cap fix delegated the undo hand-back out of the facade. **That 350 is
history, not the current size**: slot 2b migrated the row's Replace All half, and
the facade now measures **369 physical lines** narrating **all twelve** of the
workflow's inversions (2 in the search stage order, 10 in Replace All);
`replace-all-confirm-disposal-lane` added a thirteenth and measured it at **364**.
It replaced a 578-line
`mod.rs` that also held the accessibility projection and 23 observation getters;
those moved to `accessibility.rs` and `evidence.rs` respectively. Physical lines
are the metric the mechanical check uses, so that is the number a budget should
be compared against.

Per `openspec/specs/workflow-readability-boundaries/spec.md`, the **first
migration change after this exemplar** set the normative number from the
exemplar's measured facade. Slot 1 was the exemplar, not that migration, so it
recorded the measurement and left the number unset. **Slot 2a
(`migrate-command-palette-workflow-readability`) set it at 370**, and under the
retroactive-amendment rule that was also the cheapest moment, because exactly one
other workflow was migrated. The derivation: 350 measured, plus modest headroom,
bounded below by this section's own finding that a budget under roughly 370 lines
would force the exemplar facade's narration to be split, which defeats the
facade. Slot 2a re-measured the exemplar at 350 before declaring the number and
verified that facade against it (see [Retroactive amendment](#retroactive-amendment)).

**The headroom is now 1 line, and that is this section's own "real evidence"
trigger firing.** The risk this paragraph described was taken deliberately and has
now materialized. Slot 2a declared 370 against a 350-line facade — 20 lines of
headroom. Slot 2b finished that same workflow and the facade reached **369**,
leaving **one line**. Getting there was not free: the first honest narration of
the completed Replace All stage order landed at 379, and it was brought back under
budget only by folding module-ownership detail into the role table, compressing
every inversion bullet, and delegating the options-row reveal out of the facade
entirely. The budget was never edited, which is the rule working — but a facade
one line from its ceiling is not a margin, and **every later slot must plan against 1 line,
not 20.**

The paragraph below still states the correct response, and it still applies. What
has changed is the honest reading of its last sentence: this section says that if
an honest role split cannot fit 370, that is "real evidence the number is wrong,
and it must be corrected while as few workflows as possible are migrated." Slot 2b
*did* fit, so the number is not yet proven wrong — but the next workflow to narrate
two stage orders will decide it. (That sentence was written when two workflows were migrated; twenty-two are now, and the observation held.) A
slot-3 facade that cannot fit after honest delegation should raise the number
through the spec rather than mangle its narration, and should do it then rather
than later, because the re-migration cost grows with every migrated row.

A loose
budget enforces nothing, so the number is tight; the consequence is that a facade
narrating two stage orders may not fit on the first attempt. The response is
always to delegate more work into the coordination modules, never to raise the
number, because raising it is a convention amendment that requires re-migrating
every migrated row in the same change. If an honest role split still cannot fit
370, that is real evidence the number is wrong, and it must be corrected while as
few workflows as possible are migrated. Slot 2a's own palette facade fit within
the budget, which is the number's first independent test.

**How to declare it.** The budget lives in this section as one
machine-readable line, exactly:

```
- normative facade line budget: <integer>
```

`invowk cmd check workflow-boundaries` reads that line. While it is absent the facade
size check is inert. Once present, the check counts the physical lines of every
`migrated` row's declared `facade` path and fails when one exceeds the budget,
naming the row, the facade path, its measured size, and the budget. Only the
first such line in this section is read, so the budget cannot be declared twice.
Changing the number is a convention amendment: it must go through the spec and
re-check every already-migrated row in the same change. A later migration MUST
NOT re-derive the number as if it were still unset.

- normative facade line budget: 370

**Measured facades — all twenty-two, re-measured in slot 7b.** The number has
never been edited and no escalation past step one has been needed. Physical
lines. The verb is **re-measure**, not confirm: the previous table listed
**eleven** where **sixteen** rows were then `migrated`, omitting all five of slot
7a's, and two of the figures it did list were stale.

| Facade | Measured | Margin |
| --- | --- | --- |
| `ui/search_panel/mod.rs` (exemplar, two stage orders, thirteen inversions; re-measured by `replace-all-confirm-disposal-lane`, which moved two registration functions out to make room for the thirteenth) | 364 | **6** |
| `ui/editor_page/minimap/mod.rs` | 366 | **4** |
| `ui/window/focus_mode/mod.rs` | 338 | 32 |
| `ui/command_palette/mod.rs` (two stage orders, eight inversions) | 335 | 35 |
| `ui/window/editor_memory_eviction/mod.rs` | 333 | 37 |
| `ui/editor_page/load/mod.rs` (one stage order, **seven** inversions, seven entry points) | 317 | 53 |
| `ui/sidebar/mod.rs` | 293 | 77 |
| `ui/window/drafts/mod.rs` | 349 | 21 |
| `ui/open_popover/mod.rs` | 252 | 118 |
| `ui/markdown_preview/mod.rs` | 244 | 126 |
| `ui/window/geometry/mod.rs` | 240 | 130 |
| `ui/search_bar/mod.rs` | 229 | 141 |
| `ui/editor_page/save/mod.rs` (one stage order, five inversions) | 223 | 147 |
| `ui/window/tab_strip/mod.rs` | 217 | 153 |
| `ui/window/local_history/mod.rs` | 223 | 147 |
| `ui/window/transient_dismissal/mod.rs` | 199 | 171 |
| `ui/window/notes/mod.rs` | 178 | 192 |
| `ui/editor_page/buffer_replacement/mod.rs` | 198 | 172 |
| `ui/window/session_restore/mod.rs` | 174 | 196 |
| `ui/window/encoding/mod.rs` | 155 | 215 |
| `ui/window/notifications/mod.rs` | 153 | 217 |
| `ui/window/print/mod.rs` | 105 | 265 |

**Seven figures moved in slot 7b's re-measurement — four inherited and three of
this change's own.** The four inherited, each in a direction worth naming:
`ui/editor_page/load/mod.rs` **271 -> 277** (the table had it low by six),
`ui/search_bar/mod.rs` **238 -> 229**, `ui/markdown_preview/mod.rs`
**270 -> 244**, and `ui/sidebar/mod.rs` **292 -> 293**. The last two of those were
found while fixing a fail-open that had made the facade-budget rule silently
inert for three of sixteen migrated rows — which is what an unchecked rule
permits, and why a stale figure is the expected finding rather than a surprise.
**This change's own three were also stale by the end of the change**, and that is
the sharper lesson: they were measured before their module docs were finished,
which is the slot-5b failure mode repeating — geometry **164 -> 240**, tab strip
**223 -> 217**, recent documents **239 -> 252**. A facade figure taken mid-change
is a figure with a shelf life, and the table above is re-derived **after every
edit**, including the review fixes and the review's own follow-up pass.
`AGENTS.md`'s two module-layout figures for markdown preview and the search bar
were corrected to match in the same pass; a re-measurement that lands in one
document and not the other has simply moved the drift.

**`fix-markdown-preview-stale-after-load` moved two of these figures**:
`ui/editor_page/load/mod.rs` **277 -> 317**, because the content-republished
fan-out (`connect_content_republished` and its one-line firing wrapper) was
registered beside `connect_file_loaded` in the facade, the preview's
`content_is_installing` predicate joined `load_projection_suspended`, plus one
narration line in stage 7; and `ui/editor_page/buffer_replacement/mod.rs`
**168 -> 169**, one narration line in stage 7 naming the republish. Both were
re-measured after the last edit.

**Six facades were added by slot 7b** — the six replacement rows that carry one —
and every one landed under budget without escalation. The two tightest margins in
the repository are unchanged and both predate this change: the exemplar at **1**
and the minimap at **4**. Plan against 1.

**The previous version of this table was stale in both directions, which is why
task 9.3's verb is *re-measure* rather than *confirm*.** It was headed "after slot
3b", listed only four of the then-migrated facades, and recorded the load facade
at **253** where it now measures **271**. A budget claim checked against a stale
number is not a check.

Slot 3a's data point is confirmed and sharpened: **what stresses the budget is
the number of stage orders, not the inversion count, the entry-point count, or
the risk tier.** The load facade narrates two more inversions and four more entry
points than the save facade and still fits with 99 lines to spare, while the
exemplar's two stage orders sit 1 line under. Slot 6 (minimap) was expected to
prove the number wrong and did not: it landed at **366** after the programme's
first escalation step, a margin of **4**. Do not read 4 as headroom — the
repo-tightest margin is still **1**, and slot 2b's instruction to plan against 1
line stands unchanged.

### Argument-count suppressions

The residual sweep asserts **zero** `#[expect(clippy::too_many_arguments)]` in
workflow adapter and coordination code, with no allowlist. **That assertion is
already true: slot 3a removed the only workflow-code suppression**, on
`begin_admitted_save`, by reifying its parameter list as `QueuedSaveTicket`. The
workspace count is now **1**, and the survivor is the domain catalog constructor
in `model/automation/action_catalog.rs`, which the workflow-seam rule exempts because each
of its parameters names a documented external contract field. The residual sweep
inherits a discharged obligation here rather than a pending one.

Treat any new suppression on a cross-module workflow boundary as an unreified
seam, not an accepted exception.

### Evidence-surface reentrancy

**Settled by slot 3b**, which promoted it from a per-workflow module note on the
exemplar's `evidence.rs` into stated convention in
`openspec/specs/workflow-evidence-surfaces/spec.md`.

Because one accessor reads the whole surface, and because a GTK workflow's state
lives behind interior mutability, reading the surface takes shared borrows. It
follows that **no evidence field may be read from inside a mutable borrow of the
same state**: doing so panics at runtime rather than failing to compile. The
constraint is a property of the convention, not of any one workflow, so it is
recorded once.

Every migrating workflow MUST:

- record the constraint where its surface is defined;
- compute derived scalars and drop each borrow before building the surface's
  struct literal, so no borrow outlives the value it produced;
- **never** add a second, narrower accessor to make a nested read possible; and
- prove it with a test that **drives the workflow through each operation taking a
  mutable borrow of the state the accessor reads, reads the surface *after* each
  one, and asserts that repeated reads of unchanged state are identical.**

The proof's shape is easy to state backwards, and stating it backwards mandates
the exact panicking read the constraint forbids. A test that reads the surface
*while* a borrow is held is not a proof of the constraint; it is the failure.

### Cross-cutting eligibility

Relocation eligibility is decided by the number of **owning workflows**, not
consuming files. Pure policy whose only consumer is its own coordination adapter is
cross-cutting when that adapter serves several workflows. This is what keeps
`plain_disposal`, `buffer_snapshot`, `buffer_replacement`, `editor_memory`, and
`migration_ledger` in shared locations.

## Migrated Workflow Roles

Every row whose status is `migrated` MUST have a subsection here naming the
roles it gained. `invowk cmd check workflow-boundaries` reads this section: it fails
when a `migrated` row has no subsection, when a required role is unnamed, and
when a named path does not exist. It also fails when this section declares roles
for a row that is not marked `migrated`, so the two halves cannot drift.

Format, one subsection per migrated row id:

```
### WFR-EXAMPLE

- facade: `ui/example/mod.rs`
- coordination: `ui/example/execution.rs`, `ui/example/retirement.rs`
- policy: `ui/example/policy.rs`
- evidence: `ui/example/evidence.rs`
- mutation parity: `openspec/changes/<change>/evidence/<file>.md`
```

`facade` and `evidence` MUST name real paths. `coordination`, `policy`, and
`mutation parity` MAY be the literal `none` when the workflow owns no
coordination module, owns no pure policy, or relocated no policy module.

### WFR-SEARCH-REPLACE

- facade: `ui/search_panel/mod.rs`
- coordination: `ui/search_panel/execution.rs`, `ui/search_panel/retirement.rs`, `ui/search_panel/replace_execution.rs`, `ui/search_panel/replace_admission.rs`, `ui/search_panel/journal.rs`
- policy: `ui/search_panel/policy.rs`
- evidence: `ui/search_panel/evidence.rs`
- called presentation surfaces: `ui/search_panel/imp.rs` (subclass state and template children), `ui/search_panel/list_factory.rs` (result-row projection), `ui/search_panel/item.rs` (the row model object the factory binds), `ui/search_panel/results.rs` (result-tree and revealer projection), `ui/search_panel/history.rs` (history and saved-search dropdown projection), `ui/search_panel/accessibility.rs` (accessible-state projection). Each is classified the same way in its own module doc. Named here as resolvable paths because the declaration is machine-checked; the bare-stem list under [Slot 5a amendment re-check](#slot-5a-amendment-re-check) stays as prose.
- mutation parity: `openspec/changes/archive/2026-08-25-normalize-workflow-readability-boundaries/evidence/mutation-parity-search-policy.md` (slot 1), `openspec/changes/archive/2026-08-25-complete-search-replace-workflow-readability/evidence/mutation-parity-replace-policy.md` (slot 2b)
- slot 2b's other evidence, all under `openspec/changes/archive/2026-08-25-complete-search-replace-workflow-readability/evidence/`: `test-counts.md` (before/after counts and their counting method), `widget-test-search-backup-site-migration.md` (the per-site categorization of the 35 around-the-widget service reaches), `live-run.md` plus `live-run-stderr.log` (the live-session Replace All and undo, including why `invowk cmd run` itself was unsafe here)

Notes on this row, which is the exemplar and therefore the reference for the
migrations that follow. Slot 1 migrated its search and preview half; slot 2b
migrated the Replace All write path and its undo journal, so the row is now
migrated end to end.

- `runtime.rs` is gone. Its streaming-search half became `execution.rs` and its
  bounded-disposal half became `retirement.rs`, which is what the two-role split
  the census predicted looks like in practice.
- **`replace.rs` is gone, and its role name is decided.** Slot 1 left it with a
  workflow-descriptive name because it owned both the Replace All preview *and*
  the durable undo journal. Reading it for slot 2b confirmed those are two
  cohesive coordination jobs, so it split along that seam:
  - `replace_execution.rs` — the preview attempt and the checked apply: ticket
    issue, generation open, capacity reservation and its retry parking,
    single-flight coalescing, worker dispatch, publish-or-retire, the queued
    drain, preview mode enter/exit, search-state invalidation, the
    checked-selection claim and apply, and the three preview widget-mutation
    helpers. It has the same submit/dispatch/arbitrate shape as `execution`, and
    `execution.rs` in this directory is already the *search* stage order's
    execution module, so it takes the **stage-order qualifier**.
  - `journal.rs` — the durable undo journal: the transaction gate, the
    generation reservation, the generation-guarded install and clear, the
    worker-side disk save and delete, startup recovery with stale cleanup and
    diagnostics, the disposal-capacity retry, the undo affordance, and the
    hand-back. **No pre-existing bounded role name described this job**, and
    `retirement` means its opposite, so slot 2b amended
    `gtk-adapter-module-boundaries` to add `journal`. It is unqualified because
    nothing else in the directory claims that role.

  `execution.rs` was deliberately **not** renamed to `search_execution.rs`. The
  spec's qualification rule puts the qualifier on the module whose fitting name is
  already spent, and renaming a stable already-migrated coordination module —
  plus, for symmetry, `retirement.rs` — would add churn to a tier-3 change that
  rewrites the user's files. Slot 2a qualified both palette execution modules
  because it created both in one change; here only one is new.
- **The two Replace All modules are not state-disjoint, and the split names the
  handoff.** Three fields on `imp::SearchPreviewState` are touched by both
  halves; `journal.rs` owns all three, and `replace_execution` reaches them only
  through named crossing predicates:

  | Shared field | Owner | Crossing operation |
  | --- | --- | --- |
  | `replace_transaction_pending` | `journal.rs` | `replace_transaction_claimed` |
  | `replace_transaction_generation` | `journal.rs` | `replace_transaction_generation_reserved` |
  | `undo_backup_generation` | `journal.rs` | none in-panel; crosses to the window inside `ReplaceJournalFreshness` |
- `retire_undo_backup_off_main` became `release_superseded_undo_journal`. Slot 1's
  residue text claimed the old name promised off-main retirement that the body did
  not deliver; **that premise was wrong** and is recorded here so it is not
  re-litigated. Releasing the last `Arc` runs `DisposalOwned`'s drop, which submits
  the payload to the disposal lane, so destruction *is* off-main. The rename fixes
  two different problems: `retire_` collided with the `retirement` role name, and
  `_off_main` attributed to this function a guarantee that belongs to the guarded
  owner it releases.
- `accessibility.rs` holds the accessible-state projection that used to sit in
  `mod.rs`. It is a called presentation surface, not a coordination role: the facade may not own
  widget mutation.
- `test_policy.rs` holds `SearchPanelTestPolicy`, the workflow's single
  test-only timing/limit value. The whole module is behind
  `#[cfg(feature = "test-utils")]`, so a production build compiles no override
  storage at all. Slot 2b added no new override.
- `policy.rs` is `pub` because the GTK-free policy benchmarks in
  `crates/lushtext-ui/benches/benchmarks.rs` address `WorkspaceSearchFlight`
  and `SearchRetirementSliceBudget` directly. Nothing else outside the workflow
  uses it. Slot 2b added the Replace All weights, the undo-reservation plan, the
  journal generation predicate, and `ReplaceApplyCounts` to it.
- **Write-side seam classification** (`services/search/content_search/replace/mod.rs`):
  configuration — the undo-byte-cap thread-local plus its setter; probe — the
  active-journal assertion before each write; actuation — the before-rename
  fault-injection guard and the after-metadata hook registry; inspection — three
  functions over those fault-injection registries. The actuation seams stay: they
  are the fault-injection mechanism this row's failure-path verification depends
  on.
- **`model/workspace/workspace_search.rs` stays in `model/`.** Slot 2b re-derived its
  reference set, found it larger than the census cell recorded, and closed the
  decision; see
  [Modules confirmed as domain and staying in `model/`](#modules-confirmed-as-domain-and-staying-in-model).

### WFR-DOCUMENT-SAVE

- facade: `crates/lushtext-ui/src/ui/editor_page/save/mod.rs`
- coordination: `crates/lushtext-ui/src/ui/editor_page/save/admission.rs`, `crates/lushtext-ui/src/ui/editor_page/save/execution.rs`
- policy: `crates/lushtext-ui/src/ui/editor_page/save/policy.rs`
- evidence: `crates/lushtext-ui/src/ui/editor_page/save/evidence.rs`
- mutation parity: `openspec/changes/archive/2026-08-26-migrate-document-save-workflow-readability/evidence/mutation-parity-save-policy.md`

Notes on this row, which is the third migration, the first tier-3 workflow to be
migrated on its own, and the first to use a per-workflow subdirectory role home:

- **This row's role home is a per-workflow subdirectory, and that is why the
  convention now permits one.** `ui/editor_page/` hosts eight workflows, and the
  role file names `policy.rs` and `evidence.rs` are fixed at one each per
  workflow. A workflow-prefixed `save_policy.rs` was mechanically unavailable,
  not merely unattractive: the default mutation scope reaches pure policy through
  the literal `crates/lushtext-ui/src/ui/**/policy.rs` glob, so a prefixed file
  leaves the scope, which `mutation-testing` classifies as a blocking coverage
  regression. The next `ui/editor_page/` workflow to migrate should copy this
  boundary rather than re-derive it: subdirectory named for the workflow in its
  own domain vocabulary, `mod.rs` as the facade, role files unqualified inside.
- `save_runtime.rs` is gone. `runtime` is the name the convention rejects, and
  the census found it naming three different jobs across four files. Its
  process-wide coordinator, queue, drain, and exactly-once charge release are the
  workflow's **admission** job and now say so.
- **The workflow owns one stage order, so neither coordination name needs a
  stage-order qualifier.** `admission.rs` is everything before document text is
  copied; `execution.rs` is everything after. `journal` was checked and rejected
  — see the note below.
- **`journal` does not fit, and the reason generalizes.** The programme record
  predicted `journal` would look applicable in slot 3, and it does at first
  glance: a save writes durably. But `journal` names a durable,
  generation-guarded record that *a later stage of the same workflow reads back*,
  with startup recovery. A save replaces the user's file bytes and no later stage
  of the save workflow reads them back; the record that protects an unsaved
  buffer is the draft, which belongs to `WFR-DRAFT-RECOVERY` (slot 4). Pulling
  draft persistence in to justify the name would have been the overload the
  bounded set exists to prevent. **The test is "does a later stage of *this*
  workflow restore from it", not "does it touch the disk durably".**
- **The archetype defect is closed by construction.** One boolean was stored as
  `cancel_pending_load` and handed positionally into a parameter named
  `explicit_destination`, across three forwarding hops of which two crossed the
  rename. It is now one ticket field named for the user's intent
  (`explicit_destination`), and the cancellation consequence is derived through
  the named pure predicate `save_may_preempt_pending_load`. All three callers
  wanted both meanings, so one field is honest. **`QueuedSaveTicket` is what makes
  the mismatch a type error** — the predicate takes the ticket rather than five
  positional scalars — while the `bool -> bool` derivation is what makes the
  inference readable rather than implied. Both failure modes are pinned by a pure test:
  a plain save that wrongly claims an explicit destination would skip the
  stale-target path comparison, and a Save As that stopped pre-empting the
  pending load would race a load into a just-saved buffer.
- **`begin_admitted_save`'s `#[expect(clippy::too_many_arguments)]` is gone**,
  because the ticket replaced the parameter list. See
  [Argument-count suppressions](#argument-count-suppressions).
- **Two freshness seams, deliberately kept distinct.** `QueuedSaveTicket` +
  `QueuedSaveFacts` + `queued_save_is_current` guard *admission*;
  `SaveCompletionTicket::is_current` guards *completion*. One behavioral detail
  is disclosed rather than hidden: `QueuedSaveFacts` is captured as a unit, so
  when a ticket names a close session the window lookup now also runs on paths
  where an earlier clause has already failed. It is a pure scalar read on a path
  that is about to cancel the request anyway, and validating the seam as a unit
  is what the convention requires.
- **The chunked-capture threshold was deliberately *not* extracted here.** Task
  planning expected it to become save policy, but the pure comparison already
  exists as `char_count_requires_chunked_snapshot` in cross-cutting
  `ui/buffer_snapshot.rs` (`WFR-BUFFER-SNAPSHOT`, slot 7). Duplicating it would
  fork a shared limit. What this row owns is naming the two modes
  (`SaveCaptureMode`) so the choice is observable, and the evidence field is a
  live classification of the current buffer — which is what the retired
  `save_uses_chunked_snapshot_for_test` seam meant.
- **`services/editor_io/mod.rs` and `services/persistence/durable_write.rs` keep their pure
  rules as private functions with direct unit tests; no `services/*/policy.rs`
  was created.** They are already inside the mutation scope through
  `services/**`, so a policy module would buy no coverage, and they cannot move
  under `ui/` without inverting dependency direction. `editor_io.rs` is shared
  with the load workflow, so **slot 3b must follow this decision rather than
  re-litigate it**; if 3b finds the load side genuinely changes the answer, that
  is a new decision to state, not a correction of this one.
- **The five `test-utils` override statics stay in `services/editor_io/mod.rs`**, so
  this workflow has no `test_policy.rs`. The service owns the behavior being
  overridden — write delay, path-scoped save failure injection, transient weight
  — and a second policy value in `ui/` would shadow it. The fault-injection
  seams are the mechanism this change's failure-path verification depends on and
  are classified, not retired.
- Mutation coverage has two separate claims that must not be mixed: the
  relocation of the admission policy is a **parity** claim, and the newly
  extracted decisions are a **gain from zero**. The evidence file reports them
  separately.

### WFR-DOCUMENT-LOAD

- facade: `crates/lushtext-ui/src/ui/editor_page/load/mod.rs`
- coordination: `crates/lushtext-ui/src/ui/editor_page/load/admission.rs`, `crates/lushtext-ui/src/ui/editor_page/load/execution.rs`, `crates/lushtext-ui/src/ui/editor_page/load/retirement.rs`
- policy: `crates/lushtext-ui/src/ui/editor_page/load/policy.rs`
- evidence: `crates/lushtext-ui/src/ui/editor_page/load/evidence.rs`
- mutation parity: `openspec/changes/archive/2026-08-26-migrate-document-load-workflow-readability/evidence/mutation-gain-load-policy.md` — **records a gain from zero, not a relocation parity**, because `model/document/file_load.rs` stays in `model/`

Notes on this row, the fourth migration, the second tier-3 workflow, and the
**second adopter of the per-workflow subdirectory role home**:

- **`ui/editor_page/load/` copies slot 3a's boundary rather than re-deriving it.**
  Subdirectory named for the workflow in its own domain vocabulary, `mod.rs` as
  the facade, role files unqualified inside. The nested `ui/**/policy.rs` glob was
  re-verified reachable after the move (44 mutants generated), which is what the
  convention needed before a third `ui/editor_page/` workflow adopts the shape:
  one adopter proves the glob resolves, two prove it is not a special case.
- **`load_save.rs` no longer exists, and neither does `load_runtime.rs`.** Slot 3a
  lifted the save half out; this change dissolved the rest. The file the programme
  cites as its third measured symptom — "1,795 lines holding two workflows" — is
  gone, and `runtime` is again the name the convention rejects: `load_runtime.rs`
  held the coordinator, the queue, the drain, the worker dispatch, and the charge
  release, which are now `admission.rs`.
- **Three coordination modules, not two, and the third is the tier-3 half.** The
  bounded set's `retirement` genuinely fits: `retirement.rs` gives back the
  decoded `DisposalOwned<String>` payload off-GTK, the admission charge, the
  partially installed buffer, and the load identity. Making it its own module is
  what makes the data-safety-critical path legible — cancellation empties the
  buffer on purpose, so `installation_incomplete` must stay set until a retry
  installs one exact payload, or a save would write a truncated file over the
  user's document. It calls into `execution` for the shared install state machine
  and `execution` dispatches its `ClearingCancelled` phase back; the mutual
  reference is named in the facade rather than hidden.
- **`journal` was checked first and rejected, on slot 3a's reusable test.** The
  test is "does a later stage of *this* workflow restore from it", not "does it
  touch the disk". Load keeps no durable record at all: it reads one, installs it,
  and forgets it. Slot 4 is still where `journal` fits.
- **The workflow owns one stage order, so no coordination name needs a
  stage-order qualifier.** Slot 2a's qualification rule and slot 2b's narrow
  reading of it both leave these three names unqualified.
- **The seam was reified and a second, weaker predicate was deliberately kept
  separate.** See [done: `LoadRequestTicket`](#done-loadrequestticket-wfr-document-load).
  No `#[expect(clippy::too_many_arguments)]` was introduced anywhere in this
  workflow, and the workspace count stays at 1 (the domain catalog constructor).
- **The paragraph-boundary contract moved as a whole and is measured, not
  asserted.** The clear-slice half is `policy::clear_slice_char_count` plus
  `policy::clear_slice_extends_to_paragraph_end`; the install half stays
  `next_install_boundary` in `model/document/file_load.rs`, shared with
  `WFR-BUFFER-REPLACEMENT`. A widget test loads a single paragraph over the slice
  budget and asserts it installs in **exactly one** slice, and loads a
  same-sized paragraph-rich document and asserts it slices, with both elapsed
  times recorded. See
  `openspec/changes/archive/2026-08-26-migrate-document-load-workflow-readability/evidence/install-slicing-linearity.md`.
- **`services/editor_io/mod.rs` keeps its pure rules as private functions with direct
  unit tests, following slot 3a rather than re-litigating it.** The load side does
  not change that answer: `services/**` is already inside the mutation scope, so a
  services/editor_io/policy.rs module would buy no coverage, and moving encoding
  detection, decode-failure classification, or transient-weight arithmetic under
  `ui/` would invert dependency direction. The 6 load-side `test-utils` overrides
  stay there too, because the service owns the behavior they change; a second
  policy value in `ui/` would shadow them.
- **One test-policy value, and it holds only what `ui/` owns.**
  `load/test_policy.rs` is entirely behind `#[cfg(feature = "test-utils")]`, so a
  production build compiles no override storage. It collapsed the two module-level
  probe statics the retired `load_runtime.rs` carried while keeping both public
  setter names.
- **The evidence surface gained a verdict the workflow used to throw away.**
  `LoadOutcome::RefusedAsStale` is distinct from `Failed` and from `Cancelled`: a
  completion the workflow declines to publish is neither a user-visible failure
  nor a user cancellation, and conflating them would hide the freshness seam. It
  is recorded at the two publish-refusal sites rather than inferred by a test.
- **A data-safety fix landed with the migration, not after it.** Every terminal
  now either carries a parked request's background planning owner into the restart
  or releases it; the pre-migration finalization path dropped it, which would
  strand whoever was waiting on the terminal — the session-restore sequencer
  counts exactly those releases to decide when to open the next document. See
  the appendix's data-safety record.
- **The recent-documents surface was an outright census gap**, now assigned. See
  [The recent-documents surface census gap](#the-recent-documents-surface-census-gap).

### WFR-SESSION-RESTORE

**Migrated by slot 4, second of the slot's four rows** — the row the matrix called
"the closest workflow in the tree to the target shape", which proved half right:
its bounded-turn policy really was already policy and merely mislocated, but its
journal half was entirely inline in the GTK adapter.

- facade: `crates/lushtext-ui/src/ui/window/session_restore/mod.rs` — **165** physical lines of the 370 budget
- coordination: `crates/lushtext-ui/src/ui/window/session_restore/journal.rs`, `crates/lushtext-ui/src/ui/window/session_restore/admission.rs`, `crates/lushtext-ui/src/ui/window/session_restore/execution.rs`
- policy: `crates/lushtext-ui/src/ui/window/session_restore/policy.rs`
- evidence: `crates/lushtext-ui/src/ui/window/session_restore/evidence.rs`
- mutation parity: `openspec/changes/archive/2026-08-27-migrate-user-content-restore-workflow-readability/evidence/mutation-session-restore-policy.md` — **reports a relocation and a gain from zero separately**, because the admission half moved and the journal half did not exist as policy

**Three coordination modules, and `journal` is the one that needed justifying.**
The session file passes slot 3a's test twice over: the next launch reads it back,
**and within one run a close reads it back** so a restore that never finished
cannot delete the descriptors it had not reached. Per slot 2b's definition the
record's mutual-exclusion gate lives inside the journal — here that gate is the
`save_debounce` generation, which decides both which write wins and whether a
late success may clear a newer failure.

**The stored-evidence oddity, resolved.** `ui/window/imp.rs` held
`Cell<Option<SessionRestoreEvidence>>`. The verdict is that it is a **last-restore
outcome record**, not a cached surface: the runtime owning those counters is
*taken* at the terminal, so without retaining them an observer could never learn
how the restore that just finished behaved. It is renamed
`last_restore_outcome: Cell<Option<SessionRestoreTurnMetrics>>` so it cannot read
as a cache of the surface, and the surface **projects** it.

**`session.save_failed` ownership, carried forward from slot 3a verbatim because
it is the reusable lesson:** a field whose name contains "save" is not thereby
save-workflow state. It is session-*file* save failure, written and cleared only
by this workflow's journal, and its three widget-test read sites are now evidence
reads.

**Shared-field owners a reader needs at this seam** (full table in the facade's
module doc): `close_safety_inflight` and `close_safety_bypass` are **genuinely
shared** with `WFR-DRAFT-RECOVERY` — one close-safety pass runs both halves and
the bypass releases the final close only after both — so both workflows project
them and neither owns them; the close-save identity pair belongs to migrated
`WFR-DOCUMENT-SAVE`; `tab_projection_publications` and the projection batch belong
to the tab workflow; the draft records are handed to `WFR-DRAFT-RECOVERY` through
its own `adopt_startup_draft_records`; and `ui/window/startup_data.rs` is owned by
**neither** this row nor drafts.

### WFR-LOCAL-HISTORY

**Migrated by slot 4, third of the slot's four rows** — the two-directory row, and
the one the slot existed to force a decision about.

- facade: `crates/lushtext-ui/src/ui/window/local_history/mod.rs` — **215** physical lines of the 370 budget (re-measured by slot 5a; the slot-4 figure was stale by one line)
- coordination: `crates/lushtext-ui/src/ui/window/local_history/journal.rs`, `crates/lushtext-ui/src/ui/window/local_history/preview_execution.rs`, `crates/lushtext-ui/src/ui/window/local_history/restore_execution.rs`
- policy: `crates/lushtext-ui/src/ui/window/local_history/policy.rs`
- evidence: `crates/lushtext-ui/src/ui/window/local_history/evidence.rs`
- mutation parity: `openspec/changes/archive/2026-08-27-migrate-user-content-restore-workflow-readability/evidence/mutation-local-history-policy.md` — **records a gain from zero**, because `model/persistence/local_history.rs` stays in `model/` and was not edited

**The two-directory decision, resolved on the coordination/presentation line** —
the split slot 3b used for the recent-documents surface.
`ui/window/local_history/` is the **canonical role home** and holds the facade,
all coordination, the single `policy.rs`, and the single `evidence.rs`.
`ui/editor_page/local_history.rs` and `ui/preferences/orphan_relink.rs` are
**called surfaces** (not roles, owning no policy or evidence). `ui/editor_page/local_history.rs`'s ownership is
recorded in its own module doc: it is per-tab presentation-adjacent capture,
watching one buffer's clean/modified transitions. It owns no policy and no
evidence — it **calls** the canonical `policy.rs` for both its freshness tickets,
which is what makes the one-policy-per-workflow rule honest here rather than
nominal. Two `policy.rs` files for one row was the alternative, and it is exactly
what the convention forbids.

**Its consumer surface was wider than the row recorded, and two corrections
matter.** The `Entry points` cell omitted the **sidebar context-menu path**
entirely, and it omitted that **migrated `WFR-DOCUMENT-SAVE` drives a capture on
every successful save**. An entry point missing from a census is how slot 3b
discovered an outright census gap; this is the second instance.

**One surface for a workflow spanning two directories.** `LocalHistoryEvidence`
lives in the canonical home and reads the editor page's capture state, folding in
**both** pre-convention typed observations. The disposed-widget rule was a **live
hazard here, not a formality**: the first cut of the surface called
`live_local_history_availability()`, which derefs the source-view template child,
and the required disposal proof test caught the panic. The fix split out
`live_local_history_availability_for_chars`, so an observer that already read the
buffer through `try_get()` does not read it again through the panicking accessor.

### WFR-DRAFT-RECOVERY

**Migrated by slot 4, last of the slot's four rows** — deliberately last: the
largest, the most inversions in the programme, and the only workflow whose cleanup
path deletes user content by design.

- facade: `crates/lushtext-ui/src/ui/window/drafts/mod.rs` — **317** physical lines of the 370 budget (re-measured by `consolidate-formal-verification-on-kani`, which added the `cleanup_journal` role-table line and declaration; `formal-verification-phase-0` had measured 312 after it added the write-ahead registration stage, the pending-restore hold, and three resumption points; slot 5a had measured 289, and the slot-4 figure of 310 was stale by twenty-one lines). It remains the programme's largest facade after the exemplar and the palette, but the exemplar's 369 is still the closest approach to the ceiling
- coordination: `crates/lushtext-ui/src/ui/window/drafts/journal.rs`, `crates/lushtext-ui/src/ui/window/drafts/cleanup_journal.rs`, `crates/lushtext-ui/src/ui/window/drafts/admission.rs`, `crates/lushtext-ui/src/ui/window/drafts/autosave_execution.rs`, `crates/lushtext-ui/src/ui/window/drafts/restore_execution.rs`, `crates/lushtext-ui/src/ui/window/drafts/retirement.rs`
- policy: `crates/lushtext-ui/src/ui/window/drafts/policy.rs`
- evidence: `crates/lushtext-ui/src/ui/window/drafts/evidence.rs`
- mutation parity: `openspec/changes/archive/2026-08-27-migrate-user-content-restore-workflow-readability/evidence/mutation-draft-recovery-policy.md` — **reports a gain from zero and one relocation separately**: the extracted decisions gained coverage, and the `DraftMutationOrder` epoch allocator relocated whole from the retired draft-ordering module. **Slot 5b's amendment re-check (G7) corrects this cell**: it claimed "parity proved", but the cited evidence states the opposite — *"the old location was outside the mutation scope ... the move is a coverage gain rather than a parity case"* — so that relocation is a **gain from zero, not a parity case**. This is precisely the conflation slot 5b's parity-versus-gain amendment exists to prevent, found in the live matrix while the amendment was being written. The archived evidence file is history and is not rewritten

**Five coordination modules** — corrected by slot 5b's amendment re-check (G1),
which found `drafts/retirement.rs` present on disk, declaring itself *"the
`retirement` coordination job for `WFR-DRAFT-RECOVERY`"*, and doing the disposal
lane's off-GTK destruction of preloaded draft recovery bodies, while this cell
declared only four. No gate catches an **undeclared** role module: the workflow
boundary check validates that declared paths exist, not that existing role modules
are declared. The omission is a declaration gap, **not** a misclassification — the
reasoning below is sound and remains, but it is about **orphan cleanup**
specifically and must not be read as a denial that this row owns a `retirement`
module at all.

**`journal` absorbed the module the task list expected to be `retirement`.** Orphan
cleanup destroys payloads the workflow is finished with, so `retirement` was checked
against *that* job and **rejected**:
`retirement` in this codebase means the disposal lane's off-GTK destruction of an
*in-memory* payload, while orphan cleanup reloads *this* manifest under *this*
record's write lock, is gated by *this* record's authority, and merges back into
*this* record. Applying the cohesion test — would a reader look for it under its
own name — the answer is that "what keeps the manifest consistent with the bodies
on disk" is a journal question. `DraftCleanupContinuation`'s manifest offset
therefore lives with the journal it protects, and is **reclassified** from a seam
value object to exactly that: an offset into the record.

**Two execution stage orders, both stage-order-qualified.** `autosave_execution`
and `restore_execution` are both new, so neither is a stable sibling renamed for
symmetry. The autosave and close-flush pipelines share one module because they
share their shape exactly and differ only in admission rule and terminal.

**This row also carries the slot's confirmed data-safety fix.** The autosave lane
never consulted `installation_incomplete`, so a cancelled load installation — which
empties the buffer and clears `modified` without clearing `draft_dirty` — let one
keystroke make a near-empty buffer look like an ordinary dirty candidate, and the
next pass wrote it over a draft holding real unsaved work. The guard is now
`policy::draft_candidate_is_eligible`'s own term, mutation-tested, and the
regression test is proven to fail without it.

**Shared-field owners a reader needs at this seam** (full table in the facade's
module doc): `close_safety_*` shared with `WFR-SESSION-RESTORE`;
`imp().load.installation_incomplete` read through migrated
`WFR-DOCUMENT-LOAD`'s `has_incomplete_load_installation()`; `collect_session`
called from `WFR-SESSION-RESTORE`; the local-history baseline seeded through
`WFR-LOCAL-HISTORY`'s named operation; and `ui/window/startup_data.rs`, which
calls `start_autosave_timer` and is owned by neither restore row.

### WFR-BUFFER-REPLACEMENT

**Migrated by slot 4, first of the slot's four rows** — deliberately first,
because the other two in-slot restore paths and two out-of-slot workflows all
drive their bytes through it, so its boundary had to be settled before anything
was built on it.

- facade: `crates/lushtext-ui/src/ui/editor_page/buffer_replacement/mod.rs` — **198** physical lines of the 370 budget (originally 168 in slot 4, 169 after `fix-markdown-preview-stale-after-load`, 198 after `chunked-highlight-attach` and Change 4 Batch A)
- coordination: `crates/lushtext-ui/src/ui/editor_page/buffer_replacement/admission.rs` — extracted in Change 4 Batch A to hold `BufferReplacementState` (active/parked `ReplacementSlot`, callbacks, and admission/disposal entry points) alongside `execution.rs`
- coordination: `crates/lushtext-ui/src/ui/editor_page/buffer_replacement/execution.rs`
- policy: `crates/lushtext-ui/src/ui/editor_page/buffer_replacement/policy.rs`
- evidence: `crates/lushtext-ui/src/ui/editor_page/buffer_replacement/evidence.rs`
- mutation parity: `openspec/changes/archive/2026-08-27-migrate-user-content-restore-workflow-readability/evidence/mutation-buffer-replacement.md` — **records a gain from zero, not a relocation parity**, because `model/document/buffer_replacement.rs` stays cross-cutting and was not edited

**Two coordination modules (`admission` and `execution`), separated in Change 4 Batch A.** `admission.rs` owns `BufferReplacementState`, active/parked `ReplacementSlot` ownership, completion/settled callbacks, and the entry/disposal admission guards, while `execution.rs` owns the projection guard, body ownership, scheduled clear/install turns, and actuation seams. `journal` does not apply — nothing durable is written.

**The `policy: none` probe found policy, so this row declares one.** The proposal
expected this to be the programme's first `policy: none` row; the probe required
by the spec delta found five separable pure decisions in the GTK adapter, four of
them determining whether a partially mutated buffer can be seen or whether a
caller learns the truth about its terminal. Gain from zero: **19 mutants
generated, 15 killed, 0 missed, 4 unviable** (the four are
`-> Enum with Default::default()` on return types that deliberately implement no
`Default`). Amendment (a) therefore ships **stated but not exercised**; see the
slot-4 friction section.

**The cross-cutting module stays and is called, never copied.**
`model/document/buffer_replacement.rs` owns the direct/sliced threshold, the clear slice
budget, and `next_replacement_boundary` — the **paragraph-boundary contract** that
keeps recovering a 33 MB single-line draft linear instead of quadratic. Three
owning workflows consume it directly (`WFR-BUFFER-REPLACEMENT`,
`WFR-DOCUMENT-LOAD` via `load/policy.rs` and the `next_install_boundary` synonym,
and `WFR-LOCAL-HISTORY`'s preview installer), and none duplicates it. Slot 4 kept
the one-line `model::file_load::next_install_boundary` synonym and strengthened
its doc comment to name the owner and the contract; see the change's task 2.1.

**Evidence surface, with all three obligations discharged.**
`BufferReplacementEvidence` via `buffer_replacement_evidence()` folds in all four
retired inspection seams. Tight-borrow: every derived scalar is computed and every
`Ref` dropped before the struct literal. **Disposed-widget: this workflow's whole
subject is the source view's buffer**, so `buffer_char_count` reads through
`TemplateChild::try_get()` and answers `None` — not zero — for a disposed page,
proved by `editor_page::test_buffer_replacement_evidence_reads_survive_widget_disposal`.
Reentrancy: `editor_page::test_buffer_replacement_evidence_reads_stay_side_effect_free_across_replacement_mutation`
drives the workflow through session install, per-turn mutation, pending-request
parking, the terminal, and disposal, reading **after** each and asserting repeated
reads of unchanged state are identical.

**One deliberate production change, called out because it is not purely
structural.** `BufferReplacementTerminalDiagnostic` and the editor's
`last_terminal` slot were `#[cfg(feature = "test-utils")]` and are now always
compiled, because an evidence surface must be readable in a production build. The
cost is one `Copy` struct of scalars per editor page — ticket, optional cancel
reason, four metrics, two release flags — and it carries **no document content**,
which the row's redaction contract requires. Nothing else about the workflow's
behavior changed; two behavior-preservation slips made during the migration were
caught and are recorded in the mutation evidence.

**Shared-field owners a reader needs at this seam** (full table in the facade's
module doc): the guard suspends and exactly restores `imp().minimap.tracking_suspended`,
`imp().local_history.automatic_capture_suppressed`, `imp().monitor.file_monitor`,
and the search bar's context, all owned elsewhere; `imp().load.projection_suspended`
is never written here, and `load_projection_suspended` reads both flags because a
projection must stand down for either workflow's suspension.


### WFR-NOTES-BOOKMARKS

- facade: `ui/window/notes/mod.rs` (**185** physical lines of the 370 budget, re-derived by `bound-notes-browser-by-budget`, which named the sliced open-editor capture as a resumption point)
- seam value objects: `ui/window/notes/seams.rs`
- coordination: `ui/window/notes/journal.rs` (the migration ledger), `ui/window/notes/source_execution.rs` (bounded note-source construction for both the browser and the command palette), `ui/window/notes/query_execution.rs` (the browser query), `ui/window/notes/bookmark_execution.rs` (bookmark lifecycle and editor note resolution), `ui/window/notes/editor_execution.rs` (+ `editor_execution/discard.rs` dirty-note discard confirmation using `NoteDiscardDecision`), `ui/window/notes/install_execution.rs` (`execution`, stage-order-qualified: the note body's worker profile and sliced, folded install, and where its text is read; `protected-view-inspector-and-surfaces` review M3)
- policy: `ui/window/notes/policy.rs`
- evidence: `ui/window/notes/evidence.rs`
- test policy: `ui/window/notes/test_policy.rs`
- called presentation surfaces, carrying **no** role and owning no policy or evidence: `ui/window/notes/browser.rs` (dialog shell, session state, the virtualized list's row and header factories, preview projection), `ui/window/notes/row_model.rs` (the lazy `GListModel` + `GtkSectionModel` the list reads and its row object, `bound-notes-browser-by-budget` D2; it owns no source reference and takes its grouping and section bounds from `policy.rs`), `ui/window/notes/menu.rs` (the header Notes menu), `ui/window/notes/chrome.rs` (dialog close/Escape/focus/empty-state helpers shared by three dialogs), `ui/window/notes/targets.rs` (window-side target resolution), `ui/preferences/orphan_relink.rs` (Preferences > Data orphaned sidecar relink/delete surface, shared with `WFR-LOCAL-HISTORY`)
- role home: **flat**, in `ui/window/notes/`. `ui/window/` hosts several workflows, but the migrated siblings all took per-workflow subdirectories, so the unqualified `policy.rs` and `evidence.rs` names were free here
- mutation parity: `openspec/changes/archive/2026-08-27-migrate-workspace-tree-and-notes-workflow-readability/evidence/mutation-notes-policy.md`
- re-derived by `bound-notes-browser-by-budget` (2026-11-07): **16 files, 7,087 production lines** after stage-4 review (`policy.rs` 710, `row_model.rs` 255); later **`close-residual-ui-data-safety-gaps`** added **`editor_execution/discard.rs`** (dirty-note discard confirmation using `NoteDiscardDecision`), bringing `ui/window/notes/**` to **17 files**. The workflow consumes the cross-cutting `model/budgets/list_budget.rs` (`RetainedBudget`, `turn_continues`, `grouped_thousands`), shared with `WFR-SEARCH-REPLACE` and `WFR-WORKSPACE-TREE`: **pure-policy consumers +1 shared module, now 3 owning workflows**.
- data-safety fixes landed with this migration: `openspec/changes/archive/2026-08-27-migrate-workspace-tree-and-notes-workflow-readability/evidence/data-safety.md`
### WFR-WORKSPACE-TREE

**Role home: nested — the first adopter.** The canonical role home is
`crates/lushtext-ui/src/ui/sidebar/`, holding the facade, the single `policy.rs`,
the single `evidence.rs`, and `seams.rs`. The per-section coordination roles are
**nested** in `crates/lushtext-ui/src/ui/sidebar/workspace_section/`.

- facade: `crates/lushtext-ui/src/ui/sidebar/mod.rs` — **321 physical lines of 370**
- policy: `crates/lushtext-ui/src/ui/sidebar/policy.rs`
- evidence: `crates/lushtext-ui/src/ui/sidebar/evidence.rs`
- seam value objects: `crates/lushtext-ui/src/ui/sidebar/seams.rs`
- coordination: at the canonical home — `crates/lushtext-ui/src/ui/sidebar/list_execution.rs` (workspace-list load and add/rename/unlist), `crates/lushtext-ui/src/ui/sidebar/membership_execution.rs` (a workspace's folder add/remove/reorder — the twelfth stage order), `crates/lushtext-ui/src/ui/sidebar/filter_execution.rs` (the scope filter and its fade), `crates/lushtext-ui/src/ui/sidebar/persist_execution.rs` (the `workspaces.json` pipeline); nested in `workspace_section/` — `crates/lushtext-ui/src/ui/sidebar/workspace_section/scan_admission.rs` (`admission`), `crates/lushtext-ui/src/ui/sidebar/workspace_section/scan_execution.rs`, `crates/lushtext-ui/src/ui/sidebar/workspace_section/materialization_execution.rs`, `crates/lushtext-ui/src/ui/sidebar/workspace_section/refresh_execution.rs`, `crates/lushtext-ui/src/ui/sidebar/workspace_section/folder_execution.rs`, `crates/lushtext-ui/src/ui/sidebar/workspace_section/file_execution.rs`, `crates/lushtext-ui/src/ui/sidebar/workspace_section/move_execution.rs`, `crates/lushtext-ui/src/ui/sidebar/workspace_section/peek_execution.rs`, `crates/lushtext-ui/src/ui/sidebar/workspace_section/reorder_execution.rs`, `crates/lushtext-ui/src/ui/sidebar/workspace_section/watch.rs` (`watch`)
- test policy: `crates/lushtext-ui/src/ui/sidebar/test_policy.rs`
- called presentation surfaces: `crates/lushtext-ui/src/ui/sidebar/callbacks.rs`, `crates/lushtext-ui/src/ui/sidebar/dialogs.rs`, `crates/lushtext-ui/src/ui/sidebar/imp.rs`, `crates/lushtext-ui/src/ui/sidebar/workspace_section/mod.rs`, `crates/lushtext-ui/src/ui/sidebar/workspace_section/imp.rs`, `crates/lushtext-ui/src/ui/sidebar/workspace_section/row_factory.rs`, `crates/lushtext-ui/src/ui/sidebar/workspace_section/context_menus.rs`, `crates/lushtext-ui/src/ui/sidebar/workspace_section/row_accessibility.rs`, `crates/lushtext-ui/src/ui/sidebar/workspace_section/icon_presentation.rs` — the same nine the prose below names, restated here as resolvable paths because the brace-expanded form is not machine-readable
- modules that are neither a role nor a called presentation surface: `crates/lushtext-ui/src/ui/sidebar/workspace_section/watch_targets.rs` (a plain incremental data structure owned by the `watch` role) and `crates/lushtext-ui/src/ui/sidebar/test_policy.rs` (the workflow's one test policy value), both explained in the prose below
- mutation parity: [`mutation-workspace-tree-policy.md`](../openspec/changes/archive/2026-08-28-migrate-workspace-tree-workflow-readability/evidence/mutation-workspace-tree-policy.md)
  — relocation parity and extraction gain reported **separately**, each naming its
  invocation and file-level anchors, with the unfilterable 34-mutant floor stated

**`watch.rs` keeps its name.** It already carried a correct bounded role name, and this
slot's own amendment forbids renaming a stable correct module for symmetry with newly
named siblings. Read the asymmetry as deliberate.

**Two modules are neither a role nor a called presentation surface**, classified here and
in their own module docs so the absence is not read as an oversight:

- `workspace_section/watch_targets.rs` — a plain incremental data structure **owned by
  the `watch` role**: no GTK import, no widget, no stage of its own. Naming it a
  coordination role would give `watch` two role modules for one job; calling it a
  presentation surface would be false, because it projects nothing onto widgets. It is
  not `policy.rs` either, being stateful bookkeeping rather than a pure decision.
- `ui/sidebar/test_policy.rs` — the workflow's **one test policy value**, the
  `test-utils`-gated override store `.agents/rules/workflow-convention.md` requires a
  migrated workflow to own: "test-only timing and limit overrides live in the workflow's
  one `test_policy.rs`, and no override storage may compile without the test feature".
  It compiles to nothing without the feature and is not a second `policy.rs` (also holds `membership_worker_delay_ms`, driving `Add Folder` worker close-race coverage without adding any `*_for_test` declaration; `WorkspaceTreeEvidence` carries `in_flight_membership_ops`, and `ui/sidebar/policy/kani_proofs.rs` proves both `close_decision` in shard `core-sidebar-close-policy` and `move_target_disposition` in shard `core-move-and-relink`; `32 -> 34` files under `ui/sidebar/**` after adding `workspace_section/move_execution.rs` and `policy/kani_proofs.rs`).

**Nine called presentation surfaces, which are not roles**, each classified in its own
module doc: `ui/sidebar/callbacks.rs`, `ui/sidebar/dialogs.rs`, `ui/sidebar/imp.rs`, and
`workspace_section/{mod,imp,row_factory,context_menus,row_accessibility,icon_presentation}.rs`.
`row_factory.rs` is classified this way **precisely so** no role move touches the
`GtkTreeExpander` internal-gesture disable; its only diff in this change is module-path
renames.

**Three dissolutions, each part with a destination:**

| Dissolved | Parts and destinations |
| --- | --- |
| `tree_loading.rs` (1,269 raw — the row's largest file, which the inherited map never classified) | process-global scan permit/limit/high-water and the admission retry → `scan_admission.rs`; the child scan worker, child-store identity/mirror/splice, batched reconciliation, directory-state clearing, and the deferred expansion restore → `scan_execution.rs`; deferred child-store materialization (`stop-expander-bind-time-child-scans`) → `materialization_execution.rs` (`build_children_model` only creates and enqueues an empty `gio::ListStore`, resuming in the `Priority::HIGH` drain at `populate_child_store`, and the evidence surface reaches neither); the drag-hover empty child model and its two seams → `reorder_execution.rs` |
| `tree_index.rs` (969 raw) | **entirely → `scan_execution.rs`**, which **corrects** the recorded "pure index arithmetic → `policy.rs`" half: re-reading the file found no pure arithmetic left in it, because the splice planning and common prefix/suffix logic already live in `services::file_tree` |
| `watch_targets.rs` (337 raw) | the two generation newtypes → `seams.rs`, closing an encapsulation gap (the mirror had been advancing a generation by writing its tuple field, which the move made a privacy error). It **keeps** its mirror arithmetic and snapshot, so it is **partially** dissolved and is recorded as such rather than as done |

The pre-convention ui/sidebar/workspaces.rs (864) also dissolved **entirely**, into the four
canonical-home `execution` roles above.

**Cross-cutting, deliberately not this row's:** `ui/sidebar/width_preset.rs` holds
`WorkspaceSidebarWidthPreset`, the `workspace-sidebar-width-policy` capability's value,
owned by `WFR-SHELL-GEOMETRY` (it was `WFR-SHELL-LAYOUT`'s until that row was superseded) and consumed by Preferences and the window shell. It moved
out of the facade in this slot; its three consumers were re-pointed by a path edit
proved by compilation.

**Remaining follow-up, recorded rather than hidden.** The row is `migrated` because every
Completion Rule element exists. An earlier revision of this list said the seam population
was **not** retired and the budgeted seam **unspent**; both statements were written
against a narrower boundary the change then exceeded, and are retracted here rather than
left standing. What is genuinely outstanding:

1. `workspace_section/scan_execution.rs` is **1,982 production lines**, twice the target,
   because absorbing `tree_index.rs` was the recorded destination and the alternative was
   inventing a role name for a pre-convention topic;
2. five confirmed non-tree data-safety findings are handed on with owning rows, in
   [`data-safety.md`](../openspec/changes/archive/2026-08-28-migrate-workspace-tree-workflow-readability/evidence/data-safety.md) (`S5B-1` through `S5B-4` are now **CLOSED** across `harden-rename-migration-and-sidecar-atomicity` and `close-residual-ui-data-safety-gaps`);
3. task 7.6's **two-tree** automation capture-and-diff was not run; the single-tree live
   capture plus the schema, docs-gate, and drift-gate evidence stand in its place, and the
   task is recorded `[~]` rather than complete;
4. the live `invowk cmd run` walkthrough is deferred for user availability, per
   [`live-run.md`](../openspec/changes/archive/2026-08-28-migrate-workspace-tree-workflow-readability/evidence/live-run.md).

For the record, the retired items: the seam population went **60 functions / 111 gate
sites → 41 / 93**, and the budgeted seam is spent on M-4's two driven race tests.

Re-derived by `stop-expander-bind-time-child-scans` (2026-11-26, same non-`#[cfg(test)]` line counter at `0aadb77e` and post-fix, excluding cross-cutting `width_preset.rs` + `width_preset/kani_proofs.rs` at 264 lines in both): **16,047 → 16,452 production lines** across `crates/lushtext-ui/src/ui/sidebar/**` (+405 net: new `workspace_section/materialization_execution.rs` 236 lines; `policy.rs` **1,066 → 1,143** lines adding `MATERIALIZATION_DRAIN_BATCH`, `MaterializationFacts`, `MaterializationDisposition`, `materialization_disposition`, `MaterializationDrainStep`, and `materialization_drain_step`; `evidence.rs` 704 → 730 lines adding `WorkspaceScanPressureEvidence::{child_model_creations, child_model_probes_discarded, child_materializations, pending_materializations, scan_submissions, registered_child_stores}` and `WorkspaceSectionEvidence::{dir_store_liveness, registered_child_store_paths, scan_submissions_by_path}`, with **0** `*_for_test` getters added; `workspace_section/imp.rs` 713 → 734, `mod.rs` 810 → 824, `refresh_execution.rs` 643 → 649, `scan_execution.rs` 2,818 → 2,843). Stage-order inversion: `scan_execution::build_children_model` creates an empty `gio::ListStore` and enqueues a weak handle without registering it or starting I/O, resuming at `workspace_section/materialization_execution.rs::drain_pending_materializations` (`glib::Priority::HIGH`), which discards dead probes (A135) and enters `populate_child_store` only for surviving stores.

Re-derived by `fix/sidebar-header-collapse-watch-and-a114` (2026-11-26, same non-`#[cfg(test)]` line counter at `origin/main` `3c442112` and post-fix, excluding cross-cutting `width_preset.rs` + `width_preset/kani_proofs.rs`): **16,637 → 16,659 production lines** across `crates/lushtext-ui/src/ui/sidebar/**` (+22 net: `workspace_section/folder_execution.rs` 1,071 → 1,088 for `set_row_expanded_and_record`, `workspace_section/watch.rs` 550 → 554 for `pub(super) install_expanded_watch_hook` + doc, `workspace_section/row_factory.rs` 453 → 454 to install the watch hook at bind, `reveal_execution.rs` 538 ± 0, `workspace_section/reorder_execution.rs` 939 ± 0; **0** `*_for_test` getters added).

Re-derived by `perf/sidebar-expansion-cap-kept-refill-and-a118` (2026-11-26, same non-`#[cfg(test)]` line counter at `origin/main` `af3b0f21` and post-fix, excluding cross-cutting `width_preset.rs` + `width_preset/kani_proofs.rs`): **16,658 → 16,725 production lines** across `crates/lushtext-ui/src/ui/sidebar/**` (+67 net, all in `workspace_section/scan_execution.rs` 2,845 → 2,912 for the D10 `warming_up` per-batch frame break and P2 `ChildReconcileProgress::kept` refill reconciliation; **0** `*_for_test` getters added). The workflow's service planner `crates/lushtext-services/src/workspace/file_tree.rs` (owned by `lushtext-services`, outside `ui/sidebar/**`) grew **873 → 899** production lines (+26 for `DirectoryReconciliationPlan::Splice::kept_at` and `kept_run_offset`).


### WFR-COMMAND-PALETTE

- facade: `ui/command_palette/mod.rs`
- coordination: `ui/command_palette/query_execution.rs`, `ui/command_palette/index_admission.rs`, `ui/command_palette/index_execution.rs`, `ui/command_palette/retirement.rs`
- policy: `ui/command_palette/policy.rs`
- evidence: `ui/command_palette/evidence.rs`
- called presentation surfaces: `ui/command_palette/imp.rs` (subclass state and template children), `ui/command_palette/item.rs` (the row model object the factory binds). Both carry the same classification in their module docs.
- mutation parity: `openspec/changes/archive/2026-08-25-migrate-command-palette-workflow-readability/evidence/mutation-parity-palette-policy.md`

Notes on this row, which is the second migration and the first to exercise the
stage-order qualification rule:

- `runtime.rs` is gone. It was the census's clearest example of the name the
  convention rejects: 59 lines holding a seam value object, a worker entry
  point, and a test-only delay static. The value object and the worker entry
  moved to `query_execution.rs`; the static moved to `test_policy.rs`.
- **The palette owns two `execution` modules, qualified by stage order.** The
  query flight and the incremental file-index mutation are separate ordered stage
  orders and each has a submit/dispatch/arbitrate shape, so they are
  `query_execution.rs` and `index_execution.rs`. `index_admission.rs` is the
  mutation queue's bounded retention, its 75 ms debounce, its disposal-capacity
  retry, and its flush gate; `retirement.rs` needs no qualifier because only one
  stage order retires anything. The recommended pre-implementation mapping put
  the mutation worker inside `admission.rs`; that was rejected because it would
  overload a bounded role name to avoid the collision, which is exactly what the
  qualification rule exists to prevent.
- `imp.rs` keeps the template children, the list factory, the accessible-state
  projection, and the source-installation helpers. It is a called presentation surface, not a
  coordination role.
- `test_policy.rs` holds `CommandPaletteTestPolicy`, the workflow's single
  test-only timing value, behind `#[cfg(feature = "test-utils")]`. It replaced
  two independent statics with two public setters that sat ahead of the
  workflow's logic in `mod.rs` and `runtime.rs`.
- `policy.rs` is `pub` for the same reason the exemplar's is: GTK-free pure types
  addressed directly from outside the workflow's private module tree. Nothing
  outside the workflow mutates through it.
- Two test-serving `Cell` fields (`observed_search_cancellations`,
  `last_cancelled_search_examined`) were unconditional production fields before
  this change. They are now behind the workflow's test feature, so a
  default-feature build compiles no storage for them.
- The three process-global retirement counters stay lifecycle probes rather than
  evidence fields. They are monotonic process accumulators answering "did this
  process ever observe a last-owned at-cap retirement", which a per-widget
  evidence field cannot express; folding them in would silently change their
  meaning. They moved into `retirement.rs` beside the classification policy they
  instrument.
- `FileIndexBuildCoordinator` in `services/palette/index/mod.rs` (split from one file by `scale-file-index`) is now a
  palette-named alias over the shared `SingleFlightCoordinator`, the way
  `services/palette/runtime.rs` already aliases `PaletteSearchCoordinator`. Its
  snapshot gains the shared type's two high-water fields; the only readers were
  `services/palette/tests.rs` and `benches/benchmarks.rs`, and both read only
  `active`, `pending`, and `started`.
- Mutation coverage is a **gain, not a relocation**: `ui/command_palette/**` was
  outside `examine_globs` before this change, so the pre-move baseline is zero by
  construction. The evidence file states that asymmetry rather than claiming
  "0 → 0, parity holds".

### WFR-MINIMAP

**Role home: per-workflow subdirectory**, `crates/lushtext-ui/src/ui/editor_page/minimap/`,
the fourth adopter in this directory after `save/`, `load/`, and
`buffer_replacement/`. Flat role names were mechanically unavailable:
`ui/editor_page/` hosts eight workflows and the fixed `policy.rs` / `evidence.rs`
names are already spent. A prefixed `minimap_policy.rs` was not a substitute — it
leaves the `ui/**/policy.rs` mutation scope, which the mutation-testing capability
classifies as a coverage regression that blocks the relocation.

- facade: `crates/lushtext-ui/src/ui/editor_page/minimap/mod.rs` — **356 physical lines of 370** (`smooth-minimap-viewport-zoom` condensed historical comments to accommodate `viewport_execution` entry points while staying under the 370-line ratchet)
- policy: `crates/lushtext-ui/src/ui/editor_page/minimap/policy.rs` (re-exporting Kani-proved `lushtext_model::document::minimap_viewport`)
- evidence: `crates/lushtext-ui/src/ui/editor_page/minimap/evidence.rs`
- coordination: `admission.rs` (availability classification, the O(1) wrapped-layout
  eligibility rule, generation/lifetime reservation), `analysis_execution.rs`
  (the bounded cursor and the sliced scan), `projection_execution.rs` (marker
  binning per strip pixel row with its draw-input cache, strip drawing, native
  geometry sync, diagnostics),
  `reflow_execution.rs` (the freeze/settle/reveal state machine),
  `viewport_execution.rs` (the non-targetable `DrawingArea` viewport indicator,
  120 ms zoom settle, synchronous `A106` predictive margin scaling, Q24 frame
  easing, and reflow/restyle hold-release), `watch.rs`
  (buffer, adjustment, search, scan-completion, and settings observation; the
  map adjustment's `value-changed` redraws the strip and syncs indicator layout),
  `retirement.rs`
  (cancellation, cursor and cache release, viewport reset on map retirement, the modified-tag swap and its sliced
  FIFO retirement — a new coordination step added by `bin-minimap-markers-per-row`)
- test policy: `crates/lushtext-ui/src/ui/editor_page/minimap/test_policy.rs`
- seam value objects: `MinimapProjectionSpace`, in
  `policy.rs` alongside the arithmetic that consumes it (`MarkerProjectionSpace`
  was retired with `fit_marker_bounds` by `bin-minimap-markers-per-row`) — the same placement
  `save/policy.rs` uses for `QueuedSaveTicket`. This row adds no `seams.rs`
- mutation parity: [`mutation-minimap-policy.md`](../openspec/changes/archive/2026-08-28-migrate-minimap-workflow-readability/evidence/mutation-minimap-policy.md)
  — relocation parity and extraction gain reported **separately**, each naming its
  invocation and file-level anchors, with the unfilterable 34-mutant floor stated
- data-safety fixes landed with this migration: [`data-safety.md`](../openspec/changes/archive/2026-08-28-migrate-minimap-workflow-readability/evidence/data-safety.md)

**Three stage-order-qualified `execution` modules, which is permitted rather than
a workaround.** Analysis, projection, and reflow are three distinct **ordered
stage orders** of one workflow, and the convention lets a workflow that owns
several qualify the bounded role name with the stage order it serves. The
alternative the convention explicitly forbids — taking an ill-fitting bounded
name for two of them — was the only other option, since `journal` does not apply
(the row keeps no durable record and reads nothing back at startup) and
`retirement` was already spent on the payloads that really are finished with.

**The freeze/settle/reveal machine is one module, deliberately.** It was tempting
to give the cover's removal to `retirement`, because it releases something. That
is rejected: the freeze, the settled repair, the quiet-window reveal, and the
early reveal on user scroll are **one state machine with a shared invariant** —
frozen pixels are revealed exactly once, after repair, and never while the burst
is pending. Splitting it would put
`reveal_minimap_reflow_freeze_for_user_scroll`'s
`reflow_settle.pending() || !reflow_reveal_pending.get()` guard on one side of a
role boundary and its setter on the other, which is the class of defect the seam
rules exist to make unrepresentable. `retirement` gets analysis payloads; it does
not get a live overlay.

**Two called presentation surfaces, which are not roles**, classified here and in
their own module docs:

- `crates/lushtext-ui/src/ui/editor_page/minimap/widgets.rs` — the four
  read-only widget accessors `ui/automation.rs` reads from another workflow. It
  exists so those four reads are named operations rather than the `.imp()`
  reach-throughs they were.
- `crates/lushtext-ui/src/ui/editor_page/imp.rs`'s **`MinimapState`**, which
  **stays where it is**. The taxonomy names exactly this shape — GTK subclass
  state and template children — and the classification has three supports:
  `dispose()` tears the row's state down in a documented order interleaved with
  the page's other subsystems, so moving the struct without moving `dispose()`
  would split a lifecycle; `minimap_overlay` is a `TemplateChild` bound by the
  Blueprint template and cannot leave `imp.rs` at all; and the migrated
  `WFR-DOCUMENT-SAVE` and `WFR-DOCUMENT-LOAD` rows already record
  `ui/editor_page/imp.rs` as the editor page's own shared state rather than
  theirs, so reversing that here would contradict two settled rows.

  The classification is recorded in **both** places the convention requires: the
  matrix row above, and `MinimapState`'s own doc comment in
  `ui/editor_page/imp.rs`, which names it a called presentation surface, states
  the three reasons it stays, and says it owns no `policy.rs` and no
  `evidence.rs`. Slot 5a's re-check found three of eight rows meeting only half
  of that requirement, and the first revision of *this* row met only half too —
  matrix plus facade, with nothing in the module's own doc.

**The facade budget held on its sixth test, at 366 of 370 with 4 lines of
margin — but only after one escalation step.** The projection was ≈300 with a
worst case near 340; the first honest facade measured **389**, over budget. The
declared escalation path's first response, *delegate harder*, was applied and
sufficed: the four widget accessors moved to `widgets.rs` as a called
presentation surface, which is where the taxonomy already said they belonged,
landing at 355. The cold read's seven fixes then took it to 362. The budget
number was **not** edited and the census row was **not** split. What
stressed the number here was neither stage orders (five) nor inversions (six) but
the **external entry surface**: 24 `pub`/`pub(crate)` operations called from 16
files outside the row, against load's seven — the programme's first data point
where entry-point count, not stage-order count, was the binding constraint.

**Two path-keyed gates were re-keyed by this migration, and the disarm was
observed before it was fixed.** Renaming the pre-move `minimap.rs` to
`ui/editor_page/minimap/` silently disarms both, greenly:

| Gate | Outcome | Evidence |
| --- | --- | --- |
| `.cargo/mutants.toml` `examine_globs` entry | **RETIRED**, not re-pointed. The whole purpose of extracting `policy.rs` is that the convention reaches the pure logic by name and the adapter is legitimately out of scope | Observed: after the move and before the config edit, `invowk cmd mutants list` generated **0** mutants for the old entry while still exiting 0, and 444 for `minimap/policy.rs` through `ui/**/policy.rs` |
| `native-minimap-highlight-anchors` / `native-minimap-animation-highlight-anchors` required-invariant predicate, implemented **twice** | **RE-KEYED** in both implementations, from `==` on one literal path to a prefix match on `crates/lushtext-ui/src/ui/editor_page/minimap/`, so a later split inside the directory cannot disarm them again | Observed: the pre-fix predicate reported the new paths as still *visual-sensitive* but required **neither** invariant. Each implementation now carries its own parity assertion, and each was proved by a **deliberate red** — reverting the prefix to the old literal path fails `scripts/check-visual-proof-policy.py --self-test` and `cargo test -p cargo-gtk-proof minimap_role_home` respectively |

The Python half's self-tests were **unreachable** before this change: the module's
first `if __name__ == "__main__"` block delegated unconditionally to the Rust tool
and `sys.exit()`ed, so the `main()` and `run_self_tests()` below it never ran,
while the now-retired Python visual runner imported the same
module's predicates to compute the recorded fingerprint. A parity assertion
added there would have asserted nothing. The CLI entry point was fixed to run
the Python self-tests before delegating, and `retire-legacy-python-visual-oracle`
later retired the duplicate Python predicate copy altogether so
`scripts/check-visual-proof-policy.py` is a thin shim over `cargo-gtk-proof`.

### WFR-PRINT

**Role home: per-workflow subdirectory** `crates/lushtext-ui/src/ui/window/print/`.
`ui/window/` hosts many workflows, so the fixed `policy.rs` / `evidence.rs` names
cannot be shared at that directory's top level. (Until slot 7b the flat
ui/window/policy.rs name was taken by the adaptive shell geometry workflow;
that workflow took its own subdirectory in 7b, so the flat name is now free —
but every `ui/window/` workflow keeps a subdirectory, which is what makes the
choice legible rather than first-come.)

- facade: `crates/lushtext-ui/src/ui/window/print/mod.rs` — **105 physical lines of 370**
- policy: `crates/lushtext-ui/src/ui/window/print/policy.rs`
- coordination: `crates/lushtext-ui/src/ui/window/print/execution.rs` (`execution`) — owns the `PrintCompositor` and the `gtk4::PrintOperation` lifecycle, and is the one place GTK's result vocabulary becomes the workflow's
- evidence: `crates/lushtext-ui/src/ui/window/print/evidence.rs` — `test-utils`-gated, so production never reads it
- test policy: `crates/lushtext-ui/src/ui/window/print/test_policy.rs`
- seam value objects: none required — one synchronous request with no inversion, so there is no dispatch-time expectation to validate against a later completion
- mutation parity: **gain from zero**, `./scripts/run-mutants.sh list`, anchor `crates/lushtext-ui/src/ui/window/print/policy.rs` — **0 mutants before, 3 after**. Not a parity claim: the module did not exist and its decisions were inline in the GTK adapter

**No inversion, stated because the absence is the interesting fact.**
`gtk4::PrintOperation::run` blocks on the native dialog and returns to the same
call, so the whole workflow completes inside the `win.print` activation. Nothing
resumes elsewhere and nothing needs a generation counter — the only request that
can be in flight is this one.

**`PrintDocumentSnapshot` folded in rather than kept.** It was a second typed
observation path over the same state. It is now `PrintEvidence`'s `document`
component, and the test probe receives the surface itself, so there is exactly one
observation path.

**The probe is retained, not retired.** `with_print_runner_for_test` is a
lifecycle probe: printing has no production stand-in, so there is nothing to
retire it onto. It is scoped to one call, so no override leaks between tests.

**Called presentation surface:** the status lane, reached through
`publish_status_message`. This workflow owns no widget.

### WFR-EDITOR-FIND

**Role home: flat** `crates/lushtext-ui/src/ui/search_bar/`.

- facade: `crates/lushtext-ui/src/ui/search_bar/mod.rs` — **229 physical lines of 370**, down from a 395-line pre-convention `mod.rs` (re-measured in slot 7b: the slot-6 figure of 238 was stale by nine lines, and the facade-budget rule had been silently inert for this row because the annotation's second backticked token defeated the claim parser)
- policy: `crates/lushtext-ui/src/ui/search_bar/policy.rs`
- coordination: `crates/lushtext-ui/src/ui/search_bar/execution.rs` (`execution`) — owns one search session: the `SearchContext` lifetime, navigation, replacement, and the scan projection
- evidence: **none, and that is the conclusion rather than an omission.** The row has **0** gated declarations and **0** gate sites, so there is nothing to consolidate; its observable state is already production API (`search_context`, `has_navigated`, `is_replace_revealed`, and the presentation surface's template children). Adding a surface would widen the API for no reader, which is the manufacture-a-role move the convention exists to stop
- seam value objects: none required — no identity or freshness bundle crosses two boundaries
- mutation parity: **gain from zero**, `./scripts/run-mutants.sh list`, anchor `crates/lushtext-ui/src/ui/search_bar/policy.rs` — **0 mutants before, 36 after**

**The census's "fully synchronous ... no worker completion seam" is wrong.** The
row has exactly **one** inversion: `connect_occurrences_count_notify`.
GtkSourceView scans asynchronously, so the match total arrives from the scanner
rather than from the keystroke that caused it, and control resumes in
`execution::report_match_state`. The counter, the invalid-query styling, and the
throttled announcement are all projected there.

**Two called presentation surfaces, not roles:**
`crates/lushtext-ui/src/ui/search_bar/imp.rs` (template children, button and key
wiring, revealer state, accessible labels) and
`cratesti/lushtext-ui/src/ui/editor_page/search.rs` (the editor-side reveal,
focus, and cursor-restore choreography, which calls `attach` / `detach`). The
second lives in the editor page's widget tree rather than this directory, which is
why it is recorded here rather than named as a role.

**Entry Width Symmetry preserved verbatim.** The toggle-visible replace cells stay
wrapped in `GtkRevealer` with `row-spacing=0` and `margin-top` on revealed
children; nothing in this migration touched the grid, the revealers, or their
`slide-down`/150 ms transition.

### WFR-STATUS-NOTIFICATIONS

**Role home: per-workflow subdirectory** `crates/lushtext-ui/src/ui/window/notifications/`,
resolved after §D1 because a flat ui/window/policy.rs was then claimed by the adaptive
shell geometry workflow. The window side is the canonical home because it is the
only layer that can see both surfaces at once.

- facade: `crates/lushtext-ui/src/ui/window/notifications/mod.rs` — **236 physical lines of 370** (153 before `show-document-alerts-in-preview-mode`)
- policy: `crates/lushtext-ui/src/ui/window/notifications/policy.rs`
- coordination: `crates/lushtext-ui/src/ui/window/notifications/execution.rs` (`execution`) — the bounded projection pass over the open tabs (silent renders, then one announcement on the one surface where an alert is perceivable, reconciled against the announcement ledger), the preview-only copy's projection and ticket, the forward of its clicks to the selected editor's bar, the focus handoff when a focused bar hides, the status announcement at acknowledgement, and the recurring expiry sweep source
- evidence: `crates/lushtext-ui/src/ui/window/notifications/evidence.rs` — `NotificationEvidence`, read through one accessor, `notification_evidence`: the announcement ledger's size and the per-surface announcement counts, the facts the bus's own production views (`status_bar_view`, `editor_info_bar_view`) cannot answer. Its three driven proofs are `window::test_notification_evidence_reads_stay_side_effect_free_across_mutation` (publish, an inline alert, a selection change, a mode change, a dismissal), `window::test_notification_evidence_survives_window_disposal`, and materialization neutrality, vacuous because the workflow owns no lazy GTK collection. The row's earlier conclusion that it needed no surface held until the announcement decision moved out of the widgets' render into the projection pass
- seam value objects: `EditorNotificationTarget` in `policy.rs` — the bus owner and surface for one editor, derived once from its owner id instead of being rebuilt at four call sites; `DocumentAlertProjectionTicket` + `DocumentAlertFacts`, validated as a unit by `document_alert_projection_is_current`, so a click on the preview copy acts only on the alert it showed
- mutation parity: **gain from zero**, `./scripts/run-mutants.sh list`, anchor `crates/lushtext-ui/src/ui/window/notifications/policy.rs` — **0 mutants before, 11 after**; **29** after `show-document-alerts-in-preview-mode`

**The one seam retired rather than being consolidated.**
`inline_alert_announcement_key_for_test` was a `test-utils` wrapper around a
**pure function**, not an inspection of live state. Consolidating it into an
evidence surface would have built a surface over nothing; instead the function
moved into `policy.rs` as production API and the wrapper was deleted. The widget
test now reads the same function production reads. Seam count **1 → 0**.

**Two called presentation surfaces, not roles:** `ui/status_bar/**` projects one
status message onto the lane and owns the pulse animation; `ui/info_bar/**`
projects one notification onto an inline alert row — each editor page's own, and
the window-hosted instance `preview_document_alert` in `resources/ui/window.blp`,
shown above the preview only in preview-only mode. Both render silently and
expose `announce_alert` / `activate` for the workflow to call. Slot 4's honesty test
holds: **both import their view types from `services/coordination/notifications.rs` and define
no private copies**, and the info bar now imports its announcement decisions from
the canonical role home rather than deciding them itself.

**`services/coordination/notifications.rs` is shared, not this row's.** It is the GTK-free
reducer that decides which notification wins a surface, consumed by every workflow
that reports. It is named here with the rows that share it rather than pooled into
this row's size cell.

**The sweep is a heartbeat, not a settle timer.** The clock is a different actor,
so it is a real resumption point, but there is no newest request to supersede — it
must keep firing while notifications exist — so it stays an explicit
`timeout_add_local` per the settle-helper boundary in `.agents/rules/rust.md`.

### WFR-ENCODING

**Role home: per-workflow subdirectory** `crates/lushtext-ui/src/ui/window/encoding/`,
for the same reason as the two rows above.

- facade: `crates/lushtext-ui/src/ui/window/encoding/mod.rs` — **155 physical lines of 370**, down from a 907-line pre-convention `encoding.rs`
- policy: `crates/lushtext-ui/src/ui/window/encoding/policy.rs`
- coordination: `crates/lushtext-ui/src/ui/window/encoding/execution.rs` (`execution`) — the reopen hand-off, the lossy-encoding analysis and its confirmation, and the save-encoding, line-ending, and invisible-character writes
- evidence: **none, and that is the conclusion.** Both gated declarations are halves of **one timing override**, not inspections of live state, and every stage's result is read through the editor's own production accessors (`save_encoding`, `opened_encoding`, `save_line_ending`, `detected_line_ending`, `invisible_characters_mode`, `file_health`) plus the status lane
- test policy: `crates/lushtext-ui/src/ui/window/encoding/test_policy.rs` — one `test-utils` configuration override, compiling to nothing without the feature
- seam value objects: none required. The freshness triple (analysis generation, content generation, still-active-tab) is validated by **one shared predicate**, `execution::analysis_is_current`, which both resumption points call — so the coordinator-generation form of the seam rule is satisfied without a new type
- mutation parity: **gain from zero**, `./scripts/run-mutants.sh list`, anchor `crates/lushtext-ui/src/ui/window/encoding/policy.rs` — **0 mutants before, 32 after**

**Three stage orders, and the middle one has three resumption points.** Change save
encoding captures the buffer (chunked when large) → resumes in the capture
completion → analyses on a worker → resumes in the worker completion → presents a
lossy confirmation → resumes in its response handler. All three resumptions
recheck the same triple, **including inside the dialog handler**, because the user
can keep typing while it is open. Large-file mode skips the analysis and defers the
check to the save path rather than scanning the whole buffer on the GTK thread.

**One called presentation surface inside the role home:**
`crates/lushtext-ui/src/ui/window/encoding/dialogs.rs` — the six grouped-row
dialogs and the shared row chrome. It is deliberately dumb about meaning: every
subtitle, description, and selected/activatable decision comes from `policy`, so
the Decision And Detail Dialogs wording contract is testable without constructing a
widget. **`ui/editor_page/invisibles.rs`** is the row's other called presentation
surface, applying a mode to one editor's `GtkSourceView` drawing flags; it lives in
the editor page's widget tree. It is the file the pre-migration size cell **omitted
entirely**.

**Dialog contracts preserved verbatim:** the grouped `AdwPreferencesGroup` sections
with one group per conceptual set, `title_lines(0)` / `subtitle_lines(0)` so long
copy wraps rather than truncating, activatable rows for choices and
non-activatable rows for facts, and the explicit inner content padding the Dialog
Text Surface Padding rule requires.

**`services/editor_io/mod.rs` and `model/document/encoding.rs` are shared, not this row's.**
The first owns byte policy and is shared with the save and load rows; the second is
the domain vocabulary with 15 consumers and stays in `model/`. Neither was forked
to manufacture a local policy module.

### WFR-MARKDOWN-PREVIEW

**Role home: flat** `crates/lushtext-ui/src/ui/markdown_preview/`.

- facade: `crates/lushtext-ui/src/ui/markdown_preview/mod.rs` — **244 physical lines of 370**, down from a 1,983-line pre-convention `mod.rs` (re-measured in slot 7b: the recorded 270 was stale by twenty-six lines, and this row's facade-budget rule had been silently inert for the same parser reason)
- policy: `crates/lushtext-ui/src/ui/markdown_preview/policy.rs` — inline-footnote lowering, the limited-plan shapes, and the fuzz/property entry points. Named `inline_footnotes.rs` until it took the role, which **retired the last hand-listed `examine_globs` entry** in the mutation configuration
- coordination: `admission.rs` (`admission` — ownership ceilings and the render session generation), `planning_execution.rs` and `projection_execution.rs` (**two `execution` stage orders, both stage-order-qualified** because one workflow owns two orders needing the same-shaped role), `retirement.rs` (`retirement` — bounded destruction and the backpressure inversion)
- evidence: `crates/lushtext-ui/src/ui/markdown_preview/evidence.rs` — `test-utils`-gated, so production never reads it
- seam value objects: `crates/lushtext-ui/src/ui/markdown_preview/seams.rs` — two families: the freshness/ownership seams (`PendingMarkdownRender`, `PendingMarkdownWork`, `GuardedMarkdownProjection`, `SnapshotMarkdownPlanOutcome`, `PlainRetirementTerminal`, `RetiredMarkdownRender`) and the render-time projection values that cross into the topical renderers and survive across turns (`EmbeddedBlockLayout`, `RenderedEmbed`, `ListFrame`, `ListMarker`, and the three render-state values)
- test policy: `crates/lushtext-ui/src/ui/markdown_preview/test_policy.rs`
- called presentation surfaces: `crates/lushtext-ui/src/ui/markdown_preview/imp.rs`, `crates/lushtext-ui/src/ui/markdown_preview/widgets.rs`, `crates/lushtext-ui/src/ui/markdown_preview/continuation.rs`, `crates/lushtext-ui/src/ui/markdown_preview/text_flow.rs`, and the topical renderers `crates/lushtext-ui/src/ui/markdown_preview/images.rs`, `crates/lushtext-ui/src/ui/markdown_preview/tables.rs`, `crates/lushtext-ui/src/ui/markdown_preview/code_blocks.rs`, `crates/lushtext-ui/src/ui/markdown_preview/links.rs` — the topical decomposition two earlier changes paid for, deliberately not re-decomposed and carrying no role
- mutation parity: **relocation parity**, `./scripts/run-mutants.sh list`, anchor `crates/lushtext-ui/src/ui/markdown_preview/policy.rs` — **175 mutants before the rename, 175 after**, configured total unchanged. A real parity claim rather than a gain from zero, because the hand-listed entry *did* select the file. All six of that file's path-prefixed `exclude_re` entries were re-keyed, and the unchanged count is what proves it: a broken exclude *raises* the count

**The recorded inversion count was low by ~3.2x.** The census recorded **5**;
this migration derived **7 ordered stage orders and 16 resumption points**,
counted by actor. The sixth consecutive slot to find its count low. Three of the
uncounted ones are why it matters:

- **the backpressure inversion**: when retirement is at capacity, the render and
  projection stages **park**, and only the retirement drain un-parks them. The
  *retirement* lane restarts *production* work — the reverse of the usual
  direction, and absent from every prior trace of this row;
- **two passive re-entries by a different actor with no settle armed** —
  `notify::width` / `notify::left-margin` / `notify::right-margin`, and
  `connect_map` — both re-entering the code-block width repair machine;
- **a second resumption inside one completion closure**, where a queued
  superseding plan is re-dispatched rather than starting a second worker.

**The row declared no evidence type of its own.** The pre-migration cell recorded
`partial: MarkdownImageAdmissionSnapshot`, but that type is
`services/notes/markdown_render/mod.rs:158` — services-owned. All **13** inspection seams
returned **bare tuples**, one of them a seven-element tuple whose reader had to
know that position 3 was a configured ceiling and position 4 a disposal job
count. Positional tuples are the specific defect the surface removes: a test
asserting `counters.3 == 2` reads as correct whichever field position 3 holds.
**Eleven of the thirteen retired** into `MarkdownPreviewEvidence` with five named
components; the two kept are actuators (`reset_image_work_observations_for_test`,
`reset_code_block_width_traversal_count_for_test`), which reset rather than
observe. **Test-only statics were 10, not the recorded 3**: three timing
overrides plus seven observation counters, and the seven counters became evidence
fields while the three overrides stayed test policy.

**Seven called presentation surfaces, which are not roles**, each recorded in its
own module doc: `widgets.rs` (the text view, scroller geometry, readable-column
margins, placeholder and failure states, embedded-widget insertion — following
the minimap's `widgets.rs` precedent), `imp.rs`, and the topical renderers
`code_blocks.rs`, `images.rs`, `links.rs`, `tables.rs`, `text_flow.rs`, and
`continuation.rs`.

**The preview non-goal was honoured: those topical modules were not
re-decomposed.** They carry the split two earlier changes paid for, and this
migration assigned roles to code that had **none** — the 1,983-line `mod.rs` —
while moving no responsibility between existing modules. The only edits the
topical modules received were **import paths**, because the seam values they
consume now live in `seams.rs`. One of those import rewrites orphaned a
`#[cfg(feature = "test-utils")]` gate in `images.rs`, which `--all-features`
could not see and the **default-feature rustdoc build caught** — recorded because
it is the same "a bulk substring rewrite is not a rename" hazard this slot hit
twice.

**`ui/window/preview.rs` is the window-side called presentation surface**, owning
the Alt+P shell workflow and the layout-settle path. It is **not** the only
external consumer: the note browser, bookmark, and editor surfaces are a
**second independent consumer** of the same widget, belonging to the migrated
`WFR-NOTES-BOOKMARKS` row. Measured entry surface: **48 externally-callable
operations, every one with a real caller**, across **11 external files**, while
all 63 `pub(super)` functions have **zero** external references — so the module
was already sealed and the facade needed no visibility widening.


### WFR-TRANSIENT-DISMISSAL

**Role home: per-workflow subdirectory** `crates/lushtext-ui/src/ui/window/transient_dismissal/`.

- facade: `crates/lushtext-ui/src/ui/window/transient_dismissal/mod.rs` — **199 physical lines of 370**
- policy: `crates/lushtext-ui/src/ui/window/transient_dismissal/policy.rs`
- coordination: none, and that is the conclusion rather than an omission. None of the five bounded role names describes a two-line idle latch, and manufacturing one to fill the slot is the move the convention exists to stop
- evidence: `crates/lushtext-ui/src/ui/window/transient_dismissal/evidence.rs` — `test-utils`-gated, so production never reads it
- seam value objects: `TransientSurfaceState`, in `policy.rs`
- called presentation surfaces: `crates/lushtext-ui/src/ui/window/transient_dismissal/surfaces.rs` — the workflow's only contact with widgets: live surface visibility, the palette hit test, and one `match` applying a dismissal verdict
- mutation parity: **gain from zero**, `MUTANTS_RE='transient_dismissal' ./scripts/run-mutants.sh full`, anchor `crates/lushtext-ui/src/ui/window/transient_dismissal/policy.rs` — **0 mutants before, 10 after: 8 caught, 2 unviable, 0 survivors**. Not a parity claim: the retired ui/window/transient_surfaces.rs was not a `policy.rs` and no scope entry reached it

**Called presentation surface, carrying no role:** `surfaces.rs` — the surface
observation, the palette containment probe, and applying one dismissal verdict.
Each touches widgets and none owns an ordered stage.

**The one inversion** is a one-tick idle latch, named in the facade with its
mechanism, its resumption point, and the concrete bug it exists to prevent.

### WFR-FOCUS-MODE

**Role home: per-workflow subdirectory** `crates/lushtext-ui/src/ui/window/focus_mode/`.

- facade: `crates/lushtext-ui/src/ui/window/focus_mode/mod.rs` — **338 physical lines of 370**
- policy: `crates/lushtext-ui/src/ui/window/focus_mode/policy.rs`
- coordination: none — the mode's only deferred step is the affordance-hide `SupersedingTimer`, which is a settle helper the facade arms rather than a coordination job
- evidence: `crates/lushtext-ui/src/ui/window/focus_mode/evidence.rs` — `test-utils`-gated
- seam value objects: `FocusModeEntry` + `FocusModeRestore`, in `policy.rs`
- called presentation surfaces: `crates/lushtext-ui/src/ui/window/focus_mode/chrome.rs` — chrome hide/restore, the overlaid affordance and its accessibility state, and the per-editor presentation push; every decision it applies comes from `policy`
- mutation parity: **gain from zero**, anchor `crates/lushtext-ui/src/ui/window/focus_mode/policy.rs` — **0 mutants before, 17 after: 16 caught, 1 unviable, 0 survivors**

**Called presentation surface, carrying no role:** `chrome.rs` — header-bar,
status-bar, and affordance visibility projection plus the per-editor readable
column application.

### WFR-EDITOR-MEMORY-EVICTION

**Role home: per-workflow subdirectory** `crates/lushtext-ui/src/ui/window/editor_memory_eviction/`.

- facade: `crates/lushtext-ui/src/ui/window/editor_memory_eviction/mod.rs` — **333 physical lines of 370**
- policy: `crates/lushtext-ui/src/ui/window/editor_memory_eviction/policy.rs`
- coordination: `crates/lushtext-ui/src/ui/window/editor_memory_eviction/execution.rs` (`execution`) — the generation-guarded bounded idle continuation
- evidence: `crates/lushtext-ui/src/ui/window/editor_memory_eviction/evidence.rs` — `test-utils`-gated
- seam value objects: the eviction generation identity, owned by the coordinator, which `.agents/rules/workflow-convention.md` names as itself the seam value object
- mutation parity: **gain from zero**, anchor `crates/lushtext-ui/src/ui/window/editor_memory_eviction/policy.rs` — **0 mutants before, 22 after**

**`WFR-EDITOR-MEMORY` keeps its `exempt` resolution.** `model/document/editor_memory.rs`
is unchanged and stays in `model/`; this row owns the *window-side* eviction
orchestration only, and the design non-goal forbids widening the model row's
resolution to cover it.

### WFR-RECENT-DOCUMENTS

**Role home: nested.** The canonical role home is
`crates/lushtext-ui/src/ui/open_popover/`, holding the facade, the single
`policy.rs`, and the single `evidence.rs`. The window half is nested in
`crates/lushtext-ui/src/ui/window/`.

- facade: `crates/lushtext-ui/src/ui/open_popover/mod.rs` — **252 physical lines of 370**
- policy: `crates/lushtext-ui/src/ui/open_popover/policy.rs`
- coordination: `crates/lushtext-ui/src/ui/window/recent_documents_journal.rs` (`journal`) — startup recovery with pruning, the generation-guarded merge, and the debounced worker write. It is `journal` rather than `execution` because its whole contract is the record's lifecycle across process restarts
- evidence: `crates/lushtext-ui/src/ui/open_popover/evidence.rs` — `test-utils`-gated
- seam value objects: none required, and that is the conclusion rather than an omission — the workflow's cross-boundary values are a `Vec<RecentDocumentRow>` one way and a `PathBuf` the other
- test policy: none required — the workflow has no test-only timing or limit override
- mutation parity: **gain from zero**, anchor `crates/lushtext-ui/src/ui/open_popover/policy.rs` — **0 mutants before, 6 after: 5 caught, 1 unviable, 0 survivors**. Invocation `MUTANTS_RE='open_popover' MUTANTS_JOBS=1 MUTANTS_TEST_THREADS=4 ./scripts/run-mutants.sh full`, outcomes read from `mutants.out/outcomes.json` **filtered by file path** rather than from the run's headline counts, because `MUTANTS_RE` does not filter `delete field` mutants

**Called presentation surfaces, carrying no role and owning no policy or
evidence:** `ui/open_popover/imp.rs` (template binding, the row factory,
filtering, keynav), `ui/open_popover/item.rs` (the row model object the factory
binds), and `ui/window/recent_open.rs` (window-side wiring, action enablement,
and the row projection).

**Two accessors, deliberately.** The workflow spans two GObjects that are
separately observable — a bare `LushtextOpenPopover` exists in widget tests with
no window at all — so the surface exposes one accessor per owning object rather
than one that could only be called from half of them. This is the shape
`WFR-WORKSPACE-TREE` established for a nested role home, and each accessor still
reads its object's whole surface.

### WFR-SHELL-GEOMETRY

**Role home: per-workflow subdirectory** `crates/lushtext-ui/src/ui/window/geometry/`.

- facade: `crates/lushtext-ui/src/ui/window/geometry/mod.rs` — **244 physical lines of 370**
- policy: `crates/lushtext-ui/src/ui/window/geometry/policy.rs`
- coordination: `crates/lushtext-ui/src/ui/window/geometry/execution.rs` (`execution`) — restore under a pre-clamp, breakpoint installation and re-tuning, and allocation-time reconciliation
- evidence: `crates/lushtext-ui/src/ui/window/geometry/evidence.rs` — `test-utils`-gated
- seam value objects: `AdaptiveShellInputs`, in `policy.rs`; `RenderedShellState` and `ShellReconciliation` are the reconciliation plan's input and output, a seam only inside this row (policy to execution, and the Kani model)
- verification: `crates/lushtext-ui/src/ui/window/geometry/kani_proofs.rs` — the breakpoint-loop model (`cfg(kani)`), declared in the facade; the policy's own harnesses stay in `crates/lushtext-ui/src/ui/window/geometry/policy/kani_proofs.rs`
- mutation after `extend-closed-loop-geometry-verification`: **80 mutants, 69 caught, 11 unviable, 0 missed** (`cargo mutants --no-config -p lushtext-ui -f crates/lushtext-ui/src/ui/window/geometry/policy.rs`); 66 of them predate the plan (the whole-pixel rewrite had moved the file off the 81 below), 14 are the plan's
- mutation parity: **relocation parity, 81 mutants before and 81 after**, measured from the tool on both sides — `invowk cmd mutants list` at the old path from a clean worktree at `69f78b09`, and at `crates/lushtext-ui/src/ui/window/geometry/policy.rs` in this tree. **Executed after the move: 77 caught, 4 unviable, 0 survivors**, path-filtered from `outcomes.json`. The file is byte-identical apart from visibility keywords, which cargo-mutants does not mutate. Slot 7a's separate **gain from zero (0 -> 80)** for the `adaptive_shell.rs` rename stands on its own; the 80 was stale by one and the tool now reports 81 at both paths

**The GTK adapter halves that stay behind are deliberate, not residue.**
`ui/window/imp.rs` keeps the `size_allocate` vfunc — a subclass override GTK
calls, which cannot move — and its `constructed()` wiring, delegating into
`execution.rs`; `ui/window/actions.rs` keeps the two toggle action bodies, which
persist user intent and announce it before handing the presentation decision to
the facade. Both files remain literal keys in the native-minimap highlight,
native-minimap animation, and workspace-sidebar animation-matrix visual-proof
predicates, and the role home was **added** to all three as a narrow prefix
rather than replacing them.

### WFR-WINDOW-COMPOSITION

**Role home: per-workflow subdirectory** `crates/lushtext-ui/src/ui/window/composition/`, because `ui/window/` hosts many rows and `policy.rs`/`evidence.rs` are one per workflow.

- facade: `crates/lushtext-ui/src/ui/window/composition/mod.rs` — **114 physical lines of 370**, narrating W → C → R+P (one dispatch) → F1 → B1+B2+B3 (one dispatch) → complete, the activation's shown frame, and their idle and frame resumption points
- policy: `crates/lushtext-ui/src/ui/window/composition/policy.rs`
- coordination: `crates/lushtext-ui/src/ui/window/composition/execution.rs` — the pending request, the idle dispatches (R and P in one), the reveal dispatch after the first frame, reveals and forced reveals, bounded activation turns and their shown frame, revealer concealment, teardown on `window-removed`
- evidence: `crates/lushtext-ui/src/ui/window/composition/evidence.rs` — always compiled; three driven proofs in `crates/lushtext/tests/widget/window_composition.rs`
- seam value objects: `PendingWindowRequest`, in `crates/lushtext-ui/src/ui/window/composition/seams.rs`
- test-only overrides: `crates/lushtext-ui/src/ui/window/composition/test_policy.rs` — collapse to one dispatch, hold before a stage, and the smoke-only `composition-hold` feature's timed hold
- mutation parity: **gain from zero**, anchor `crates/lushtext-ui/src/ui/window/composition/policy.rs` — a new module, never in scope before

### WFR-TAB-STRIP

**Role home: per-workflow subdirectory** `crates/lushtext-ui/src/ui/window/tab_strip/`.

- facade: `crates/lushtext-ui/src/ui/window/tab_strip/mod.rs` — **217 physical lines of 370**
- policy: `crates/lushtext-ui/src/ui/window/tab_strip/policy.rs`
- coordination: `crates/lushtext-ui/src/ui/window/tab_strip/close_execution.rs` (`execution`, stage-order-qualified) — the close stage order and its cancellable-detach inversion. Qualified because this workflow owns several ordered sequences and only this one needs a coordination module
- evidence: `crates/lushtext-ui/src/ui/window/tab_strip/evidence.rs` — `test-utils`-gated
- seam value objects: `TabLayoutEntry`, in `policy.rs` — the value the GTK adapter and the pure policy both name
- called presentation surfaces: `crates/lushtext-ui/src/ui/window/tab_strip/surfaces.rs` — live `AdwTabView` page order, the context-menu model, the five menu-backed actions' enabled state, and the pin indicator
- mutation parity: **gain from zero**, anchor `crates/lushtext-ui/src/ui/window/tab_strip/policy.rs` — **0 mutants before, 46 after: 46 caught, 0 unviable, 0 survivors**, path-filtered from `outcomes.json`

**Called presentation surface, carrying no role:** `surfaces.rs` — page-order
snapshots, the context-menu model, action enablement, and the pin indicator.

**Slot 7a's teardown-before-close fix crossed the move without being
duplicated**, and that was proved rather than asserted: the pre-fix shape was
deliberately reinstated and
`sidebar::test_close_tab_for_path_defers_teardown_until_the_page_detaches`
failed on it, then passed again once restored. The teardown exists **once**, in
the detach terminal.

### WFR-TAB-OVERFLOW-NAVIGATION

**Role home: per-workflow subdirectory** `crates/lushtext-ui/src/ui/window/tab_overflow/`: `ui/window/` hosts many workflows and its flat `policy.rs` / `evidence.rs` names are taken.

- facade: `crates/lushtext-ui/src/ui/window/tab_overflow/mod.rs` — **181 physical lines of 370**, narrating install, observe → reconcile (the settle-deferred inversion and the projection-batch terminal), scroll (the repeat inversion), the yield to the strip's own input, the selection reveal (the tick-callback inversion) and list → filter → select (the row-activation callback and the re-snapshot `Debounce`)
- policy: `crates/lushtext-ui/src/ui/window/tab_overflow/policy.rs`
- coordination: `crates/lushtext-ui/src/ui/window/tab_overflow/watch.rs` (`watch`: the observers, the `SettleBurst` reconcile and the projection deferral), `crates/lushtext-ui/src/ui/window/tab_overflow/scroll_execution.rs` (`execution`, stage-order-qualified, stages 3–5: the scroller and tab lookups, both scrollers' extents and the pinned overflow read, the step animation, the hold repeat, the cancellation, the selection reveal with its tick callback and owed `map` handler, and the selected tab's in-view read) and `crates/lushtext-ui/src/ui/window/tab_overflow/all_tabs_execution.rs` (`execution`, stage-order-qualified, stage 6: the snapshot and its re-snapshot `Debounce` with the per-page handlers, the popup wiring, the focus save and generation-guarded restore, the search entry's Escape latch, and `select_tab_from_all_tabs`)
- evidence: `crates/lushtext-ui/src/ui/window/tab_overflow/evidence.rs` — `test-utils`-gated; driven by `crates/lushtext/tests/widget/tab_overflow_navigation.rs`
- test policy: `crates/lushtext-ui/src/ui/window/tab_overflow/test_policy.rs` — immediate steps and the hold timing
- seam value objects: `StripScrollExtent`, `OverflowFacts`, `OverflowControlsInputs` / `OverflowControlsPlan`, `RevealProgress` and `AllTabsCandidate`, in `policy.rs`
- called presentation surfaces: `crates/lushtext-ui/src/ui/window/tab_overflow/controls.rs` — the end group, the two scroll buttons with their hold gestures, the All Tabs menu button with its count, and the focus moves between them; and in the widget subdirectory `crates/lushtext-ui/src/ui/window/tab_overflow/all_tabs_popover/`: `crates/lushtext-ui/src/ui/window/tab_overflow/all_tabs_popover/mod.rs` (the `LushtextAllTabsPopover` wrapper and its facts), `crates/lushtext-ui/src/ui/window/tab_overflow/all_tabs_popover/imp.rs` (template binding, the row factory, filter, highlight, keys, staged publish and sliced retirement) and `crates/lushtext-ui/src/ui/window/tab_overflow/all_tabs_popover/item.rs` (the row data, the row object and the lazy list model); template `resources/ui/all-tabs-popover.blp`
- mutation parity: **gain from zero**, anchor `crates/lushtext-ui/src/ui/window/tab_overflow/policy.rs` — a new module, **73 mutants listed** by `invowk cmd mutants list` (53 after the scroll half)

### WFR-ZOOM

**Role home: per-workflow subdirectory** `crates/lushtext-ui/src/ui/window/zoom/`: graduated from retired ui/window/zoom.rs because `WFR-ZOOM` owns pure milli-unit policy (`policy.rs`), superseding indicator/linger/pill timers and capture scroll/pinch gesture handlers (`execution.rs`), and an observable evidence surface (`evidence.rs`).

- facade: `crates/lushtext-ui/src/ui/window/zoom/mod.rs` — **98 physical lines of 370**, narrating action/control setup, gesture capture, projection + Focus Mode/preview refresh, timer inversions, and shell handoffs
- policy: `crates/lushtext-ui/src/ui/window/zoom/policy.rs`
- coordination: `crates/lushtext-ui/src/ui/window/zoom/execution.rs` (`execution`: `ZoomState`, action enablement sync, `SupersedingTimer`s for highlight/linger/pill, `Ctrl+Scroll` + `GtkGestureZoom` capture, throttled speech announcements)
- evidence: `crates/lushtext-ui/src/ui/window/zoom/evidence.rs` — `test-utils`-gated; driven by `crates/lushtext/tests/widget/zoom.rs`
- test policy: `crates/lushtext-ui/src/ui/window/zoom/test_policy.rs` — timer durations and synthetic scroll input overrides (`test-utils`)
- seam value objects: `ZoomTransitionPlan`, `ScrollAccumulation`, `ZoomActionsEnabled`, `StatusZoomPhase`, `FocusModePillState`, `TimerDirective`, `TabPresence`, and `FocusModePresence`, in `policy.rs`
- called presentation surface: `crates/lushtext-ui/src/ui/window/zoom/controls.rs` — hamburger menu `[−] [100%] [+]` row, status-bar zoom indicator projection and click handler, Focus Mode pill projection
- mutation parity: **gain from zero**, anchor `crates/lushtext-ui/src/ui/window/zoom/policy.rs` — a new module in `ui/**/policy.rs` scope (pure integer policy with co-located unit and `proptest` suites)

### WFR-PROTECTED-VIEW

**Role home: per-workflow subdirectory** `crates/lushtext-ui/src/ui/editor_page/protected_view/`, like `save/` and `load/`, because `ui/editor_page/` hosts several workflows and `policy.rs`/`evidence.rs` are one per workflow.

- facade: `crates/lushtext-ui/src/ui/editor_page/protected_view/mod.rs` — **89 physical lines of 370**, narrating the two entries, the caret-free stage, the reads served from the source, reading and navigation, the notices and the two exits
- policy: `crates/lushtext-ui/src/ui/editor_page/protected_view/policy.rs`
- coordination: `crates/lushtext-ui/src/ui/editor_page/protected_view/execution.rs` (`execution`: the session, both entries, the entry undo), `crates/lushtext-ui/src/ui/editor_page/protected_view/inspector_execution.rs` (`execution`, stage-order-qualified: the Line Inspector's window reads, Copy Whole Line and navigation), `crates/lushtext-ui/src/ui/editor_page/protected_view/notice_execution.rs` (`execution`, stage-order-qualified: the alert and the rate-limited notice), `crates/lushtext-ui/src/ui/editor_page/protected_view/capture_execution.rs` (`execution`, stage-order-qualified: the edit entry's source capture), `crates/lushtext-ui/src/ui/editor_page/protected_view/find_execution.rs` (`execution`, stage-order-qualified: the worker find), `crates/lushtext-ui/src/ui/editor_page/protected_view/interaction_execution.rs` (`execution`, stage-order-qualified: the caret-free interaction and the copy route)
- evidence: `crates/lushtext-ui/src/ui/editor_page/protected_view/evidence.rs` — always compiled; driven by `crates/lushtext/tests/widget/protected_view.rs` and `crates/lushtext/tests/widget/protected_view_surfaces.rs`
- seam value objects: `ProtectedViewTicket`, `ProtectedViewFacts` and `ProtectedTextSource`, in `crates/lushtext-ui/src/ui/editor_page/protected_view/seams.rs`
- mutation parity: **gain from zero**, anchor `crates/lushtext-ui/src/ui/editor_page/protected_view/policy.rs` — a new module, never in scope before

**Called presentation surfaces, carrying no role:** `ui/protected_fold.rs` (the
fold tag and the folded insert the install turns call; its pure half is
`model/document/protected_fold.rs`, cross-cutting because three install workflows and
this row read it), the search bar's external-find routing, and in the role home
`crates/lushtext-ui/src/ui/editor_page/protected_view/inspector.rs` (the Line
Inspector dialog, `resources/ui/line-inspector.blp`),
`crates/lushtext-ui/src/ui/editor_page/protected_view/menu.rs` (the Protected
View menu) and `crates/lushtext-ui/src/ui/editor_page/protected_view/fold_gutter.rs`
(the fold-marker gutter renderer).

**Cross-cutting coordination beside this row, carrying no role:**
`ui/folded_text.rs` (copies of a folded read-only surface served from its
source, with its lazy chunked `SourceTextProvider`, which Copy Whole Line also
uses, and the slice step the local-history preview and the note editors share;
its owners are this row, `WFR-LOCAL-HISTORY` and `WFR-NOTES-BOOKMARKS`) and
`ui/entry_paste_cap.rs` (the 16 KiB cap on one insertion into a single-line
entry, called wherever such an entry is built).

## Completion Rule

A workflow may be marked `migrated` only when all of the following hold, and
`invowk cmd check policy` enforces the mechanical parts:

- The row names the facade, coordination, policy, and evidence roles that exist.
- Any pure policy the workflow owns lives in a `policy.rs` inside the
  workflow's directory, contains no `gtk4`, `glib`, `gio`, `libadwaita`, or
  `sourceview5` import, and is reachable by the mutation scope.
- Mutation coverage parity evidence exists for every relocated policy module.
- The seam value object named in the row exists, is constructed once at the
  workflow entry point, and is validated as a unit.
- The workflow's inspection seams are readable from one evidence surface, the
  retired per-field functions have no remaining callers, and the project test
  count has not decreased.
- Any automation snapshot field for this workflow projects from the evidence
  surface, with the exported D-Bus fields, names, and semantics unchanged.
- Every `.rs` file in the row's role home is the facade, `imp.rs`, a fixed role
  name, a bounded or stage-qualified coordination role, or is named by a
  **backticked repository path** in this row's own matrix text. The declaration
  must be resolvable: a bare stem or a brace expansion classifies a module for a
  human reader while leaving the check blind, which is how nine correctly
  classified modules read as undeclared until
  `harden-workflow-convention-guidance` restated them as paths.
- The externally reachable `*_for_test` count stays within the ceiling recorded
  under [Externally reachable test-seam ceiling](#externally-reachable-test-seam-ceiling).
  Raising it is permitted, in the same change, with a stated reason.

### Slot 2b amendment re-check

**Slot 2b's amendment, and the per-row re-check it owed.** Slot 2b added
`journal` to the bounded coordination role set. Adding a role name cannot
invalidate an existing correct name, so the obligation was a confirmation rather
than a rename, and each already-migrated row was checked explicitly:

| Row | Declared coordination names | Verdict under the amended set |
| --- | --- | --- |
| `WFR-SEARCH-REPLACE` | `execution`, `retirement`, `replace_execution`, `replace_admission`, `journal` | correct. `replace_admission` (`replace-all-confirm-disposal-lane`) is stage 4's wait for disposal capacity, an admission job. `journal` is the newly added name and is the accurate one for that module; the other three are unchanged and still accurate |
| `WFR-COMMAND-PALETTE` | `query_execution`, `index_admission`, `index_execution`, `retirement` | correct and unchanged. None of the four is a durable generation-guarded record a later stage reads back, so none should become `journal`. `retirement.rs` there is index-retirement accounting, which is destruction, not preservation |

No rename was required, and no second generation of the convention exists in the
tree. The other settled conventions were re-checked too and are unchanged by this
amendment: the facade budget stays 370 (both migrated facades measured against
it — search 369, palette 335), the seam value-object shape is unchanged, and the
evidence-surface visibility rule is unchanged.

**Two things about the amendment a future adopter must not have to rediscover.**

- **The role list is now closed, where it used to read as open.** The
  pre-amendment spec sentence said the coordination role is named "from a bounded
  set of role names that state the job the module performs, **such as** admission,
  execution, retirement, or watch". Slot 2b's delta replaces that with a closed
  enumeration: "`admission`, `execution`, `retirement`, `watch`, and `journal`".
  That is a deliberate tightening, disclosed here because it is easy to miss in a
  diff that reads like it only appends a fifth name. It changes nothing
  operationally — the same requirement already said a job no existing name
  describes "MUST be added to the bounded set by amending this specification", so
  an off-list name always required an amendment — and it matches how the
  convention is written everywhere else it is normative (`.agents/rules/rust.md`'s
  bounded set and the programme record both enumerate rather than exemplify). Any
  future off-list name still requires amending
  `openspec/specs/gtk-adapter-module-boundaries/spec.md`.
- **`journal` includes its admission gate; it is not a persistence-only role.**
  The role covers the mutual-exclusion gate that serializes the workflow's apply
  and undo transactions, and the disposal reservation those transactions take,
  as well as the generation-guarded install and clear, the worker-side write and
  delete, startup recovery with stale-record cleanup, and the hand-back. Slot 2b
  considered splitting the gate and the reservation into a separate
  `undo_admission.rs` and **rejected it**: two small jobs whose whole purpose is
  to protect one durable record do not justify a third module plus the facade
  narration churn of a sixth stage. The next `journal` adopter should copy that
  boundary rather than re-derive it — a `journal` module is expected to own the
  admission of the thing it journals.

### Evidence pointer form

`invowk cmd check workflow-boundaries` resolves a **live-form** pointer under the live changes directory
against the matching archived change directory,
but it does **not** resolve an archive-prefixed claim before the change is
actually archived. The tolerance runs one way only, which has a practical
consequence worth recording once:

- **A live change records its own evidence pointers in live form.** An
  archive-prefixed pointer fails the gate immediately, because the archive
  directory does not exist yet.
- **An archived change's pointers are rewritten to archive form**, so a human
  following the path finds the file. The gate accepts both at that point, but
  only the archive form is a real path on disk.

Slot 3a fixed the two already-archived pointers that were still in live form
(slot 1's search-policy parity reference and the palette row's parity pointer)
and left its own in live form, which is the only form that can pass while the
change is live. Rewriting it is part of archiving.

### Slot 3a amendment re-check

**Slot 3a's amendment, and the per-row re-check it owed.** Slot 3a amended
`gtk-adapter-module-boundaries` to add the **per-workflow subdirectory** as a
second permitted role home, because `ui/editor_page/` hosts eight workflows and
the fixed `policy.rs` / `evidence.rs` names cannot be shared. Adding a permitted
*location* cannot invalidate a correct existing location, so the obligation was
again a confirmation rather than a rename, and each already-migrated row was
checked explicitly:

| Row | Declared role home | Verdict under the amended text |
| --- | --- | --- |
| `WFR-SEARCH-REPLACE` | dedicated directory `ui/search_panel/` with `mod.rs` as the facade | correct and unchanged. The directory hosts exactly one workflow, so its flat `policy.rs` / `evidence.rs` / bounded coordination names collide with nothing and the amendment leaves them untouched. No rename |
| `WFR-COMMAND-PALETTE` | dedicated directory `ui/command_palette/` with `mod.rs` as the facade | correct and unchanged, for the same reason. Its two stage-order-qualified execution modules are a separate rule (slot 2a's) that this amendment does not touch. No rename |

Zero renames, and no second generation of the convention exists in the tree. The
other settled conventions were re-checked and are unchanged by this amendment:
**the facade budget stays 370** with both migrated facades measured against it
(search 369, palette 335) and the new save facade measured against the same
number; the bounded coordination role set is unchanged at `admission`,
`execution`, `retirement`, `watch`, `journal`; the seam value-object shape
(Ticket + Facts + one predicate, or a coordinator that owns the generation) is
unchanged; and the evidence-surface visibility rule is unchanged.

**One word of preserved scenario text moved, disclosed so it is not read as a
silent rewrite.** The existing scenario "One directory hosting several workflows
keeps flat role names" ended "migration does not require restructuring the
directory into one subdirectory per workflow"; it now reads "restructuring the
**whole** directory into one subdirectory per workflow". Without that word the
sentence can be read as forbidding the per-workflow subdirectory the amendment
permits, when what it actually rules out is a wholesale directory restructuring.
The scenario's force is unchanged.

**Cost note for the next amendment.** Three migrated rows now exist, so the next
convention amendment owes three per-row re-checks rather than two.

### Slot 3b amendment re-check

**Slot 3b's amendment.** Slot 3b amended `workflow-evidence-surfaces` to promote
the **evidence-surface reentrancy constraint** from a per-workflow module note on
the exemplar into stated convention, with a required proof test. Slot 2b handed
this promotion forward explicitly, having obeyed the constraint while adding ten
fields and recorded that it "should become a stated convention, not a
per-workflow module note".

**Unlike the previous two amendments, this one was not a confirmation.** The
amended requirement's content *is* a proof obligation, so "the constraint already
held" is not enough — each migrated row owed the test, in the right shape. Three
rows were migrated when this change started; each was checked individually, and
the verdict is recorded per row:

| Row | Proof test | Verdict |
| --- | --- | --- |
| `WFR-SEARCH-REPLACE` | `search_panel::test_evidence_reads_stay_side_effect_free_across_journal_mutation` | **existed**, written by slot 2b as the reference implementation. Re-read against the amended text: it drives the workflow through each operation taking a mutable borrow of the state the accessor reads (query, preview enter/exit, undo-backup install, undo-backup clear), reads after each, and asserts repeated reads of unchanged state are identical. Correct shape, no change needed |
| `WFR-DOCUMENT-SAVE` | `editor_page::test_save_evidence_reads_stay_side_effect_free_across_save_mutation` | **existed**, written by slot 3a. Verified for *both* halves of the obligation: it reads after the queue stage, after the admitted ticket is installed under a `borrow_mut()`, and after the terminal clears it, and it asserts `first_read == second_read`. It does **not** read the surface while a borrow is held. Correct shape, no change needed |
| `WFR-COMMAND-PALETTE` | `command_palette::test_evidence_reads_stay_side_effect_free_across_palette_mutation` | **missing — written by slot 3b.** The palette had only a teardown-observation test (`test_evidence_reads_survive_widget_disposal`), which proves a different property. The new test drives the workflow through source installation, mode change, query submission into the single-flight coordinator, and three bounded index mutations, reading after each, then asserts repeated reads of query, mode, result count, searching, source counts, queue depth, queue bytes, and coordinator counters are identical |

This is the amendment the retroactive rule was written for: one row genuinely
lacked the proof, and leaving it would have meant two generations of the
convention coexisting — one where the constraint is proved and one where it is
merely true.

**The other settled conventions were re-checked and are unchanged by this
amendment**: the facade budget stays **370** with all four migrated facades
measured against it (search 369, palette 335, save 223, load 273); the bounded
coordination role set is unchanged at `admission`, `execution`, `retirement`,
`watch`, `journal`; the seam value-object shape (Ticket + Facts + one predicate,
the `is_current(&editor)` variant, or a coordinator that owns the generation) is
unchanged; the evidence-surface **visibility** rule is unchanged; and slot 3a's
per-workflow subdirectory role home is unchanged — slot 3b is its second adopter
and changed nothing about it.

**Cost note for the next amendment.** Four migrated rows now exist, so the next
convention amendment owes four per-row re-checks. Slot 4 migrates four more rows,
which would take it to eight. The record's warning that the cheapest moment to
correct a convention is early is now measurably true: this amendment cost one
test to write; the same amendment after slot 4 would have cost up to five.

### Slot 4 amendment re-check

**Slot 4's two amendments.** Slot 4 amended `workflow-readability-boundaries`
twice, both closing adjacencies the convention already sanctioned:

- **(a) A migrated workflow whose only pure policy is cross-cutting is a complete
  row.** `scripts/check-workflow-boundaries.py` already lists `policy` in
  `OPTIONAL_ROLE_VALUES`, so `policy: none` was gate-tolerated, but **no spec
  scenario said such a row is complete** — the permission read as gate tolerance
  rather than convention. Confirmed from the code and the main spec before
  amending.
- **(b) A migration re-derives its row's measured cells rather than inheriting
  them.** Confirmed from three friction-section instructions: "**Re-derive, and
  expect the answer to move in either direction**" (slot 3b), "**Re-derive
  row-scoped counts before sizing evidence work**" (slot 3a), and "**Write the
  narration from the code, every time**" (slot 3a, on the adjacent stage-trace
  case).

**(a) is a confirmation for all four rows.** None of `WFR-SEARCH-REPLACE`,
`WFR-COMMAND-PALETTE`, `WFR-DOCUMENT-SAVE`, or `WFR-DOCUMENT-LOAD` declares
`policy: none`; each declares a relocated or extracted `policy.rs`. Nothing to
fill.

**(b) is not a confirmation. Two of the four rows had gaps, and slot 4 filled
them.** This is the second consecutive amendment where "it must already hold" was
not a discharge.

| Row | Verdict against (b) | Action |
| --- | --- | --- |
| `WFR-DOCUMENT-SAVE` | **compliant.** Slot 3a re-derived `5 files, 1,855 production lines`, counted non-`#[cfg(test)]` lines only, stated the old cell was "wrong in both directions", and named the pooled population (`editor_io.rs` 3,035 and `durable_write.rs` 1,228) with the rows that share it | none |
| `WFR-DOCUMENT-LOAD` | **compliant.** Slot 3b re-derived `7 files, 2,375 production lines`, named the pooled `editor_io.rs` and the window files the row only calls, and named the rows sharing them | none |
| `WFR-SEARCH-REPLACE` | **gap.** The size cell still carried the census figure `19 files, 13,686 lines (ui 5,422 / model 2,369 / services 5,895)` with `exemplar scope 4,762` appended. The `services 5,895` subtotal was never row-scoped and the pooled population was never named. The `Seams` cell *was* re-derived | size cell re-derived below |
| `WFR-COMMAND-PALETTE` | **partial gap.** The size cell re-derived the `ui` subtotal and named one census misattribution (the retired ui/window/focus_indexing.rs, 856, which "stays window code"), but kept `services 7,897` pooled with no sharing rows named | size cell completed below |

#### Filled: `WFR-SEARCH-REPLACE` row-scoped size

**14 files, 5,527 production lines** in `ui/search_panel/**`, non-`#[cfg(test)]`
only: `mod.rs` 369, `imp.rs` 828, `journal.rs` 692, `execution.rs` 537,
`replace_execution.rs` 530, `evidence.rs` 515, `list_factory.rs` 503,
`retirement.rs` 375, `policy.rs` 349 (of 728; 379 are the module's co-located
unit tests), `history.rs` 212, `results.rs` 194, `item.rs` 164,
`test_policy.rs` 155, `accessibility.rs` 104.

Pooled population the old `services 5,895` had shared, now named:
`services/search/content_search/**` (1,978 production lines: `replace.rs` 1,533 of
3,104, `search.rs` 414 of 1,336, `mod.rs` 31) shared with `WFR-EDITOR-FIND` and
the fault-injection lane; `services/search/search_backup.rs` (1,073 of 1,825), which
slot 2b decided stays in services; and `services/search/saved_searches.rs` (68 of 175),
shared with the palette's saved-search source. The census figure counted whole
files including their co-located tests.

#### Filled: `WFR-COMMAND-PALETTE` row-scoped size

**10 files, 2,534 production lines** in `ui/command_palette/**`,
non-`#[cfg(test)]` only: `imp.rs` 705, `policy.rs` 419 (of 860; 441 are
co-located unit tests), `mod.rs` 335, `evidence.rs` 210, `item.rs` 185,
`query_execution.rs` 186, `index_execution.rs` 176, `index_admission.rs` 119,
`test_policy.rs` 100, `retirement.rs` 99.

Pooled population the old `services 7,897` had shared, now named:
`services/palette/**` is 4,829 production lines once
`services/palette/tests.rs` (1,223) is excluded — it is a separate file declared
`#[cfg(test)] mod tests;`, so a naive per-file scan counts it as production. Of
that, `notes.rs` (2,163 of 3,428) is shared with **`WFR-NOTES-BOOKMARKS`**
(slot 5) and must not be re-derived from that side; `index.rs` (1,288 of 1,523),
`commands.rs` (507 of 570), `fuzzy.rs` (358 of 467), `grouped.rs` (290),
`runtime.rs` (86 of 130), `charge_scope.rs` (77), and `mod.rs` (60 of 62) are the
palette's own service half and stay in services.

**The other settled conventions were re-checked and are unchanged by these
amendments**: the facade budget stays **370**; the bounded coordination role set
is unchanged at `admission`, `execution`, `retirement`, `watch`, `journal` —
slot 4's `journal` verdict used the existing name for all three of its durable
rows and needed no addition; the seam value-object shape is unchanged; the
evidence-surface visibility rule and slot 3b's reentrancy constraint are
unchanged; cross-cutting eligibility is unchanged and amendment (a) only states
its already-implied consequence; the evidence pointer form is unchanged; and slot
3a's per-workflow subdirectory role home is unchanged, with slot 4 as its third
through sixth adopters.

**Cost note.** This re-check cost two size-cell re-derivations across two rows.
After slot 4 the count of migrated rows is eight, so the next amendment owes
**eight** per-row re-checks.

#### Re-derive at the end, not when the role file is written

Slot 4's own four size cells were re-measured once every edit was final, and
**three of the four had drifted during the change itself**:

| Row | Cell when written | Cell at final measurement |
| --- | --- | --- |
| `WFR-BUFFER-REPLACEMENT` | 1,455 (execution 897 of 948, policy 220 of 359) | **1,462** (execution 912 of 964, policy 212 of 339) |
| `WFR-SESSION-RESTORE` | 1,744 (policy 541 of 766) | **1,756** (policy 553 of 1,172) |
| `WFR-LOCAL-HISTORY` | 2,995 (policy 313 of 558) | **3,001** (policy 319 of 650) |
| `WFR-DRAFT-RECOVERY` | 3,106 | **3,106** — unchanged |

The cause is mundane and will recur in every slot: the size cell gets written when
the role file is finished, and then **mutation-survivor triage adds tests and
occasionally moves a line of production code**. Session restore's policy file grew
from 766 raw lines to 1,172 that way — its co-located test module more than
doubled while its production half moved by only 12 lines.

So amendment (b) needs a *timing* rider, and this is it: **re-derive the measured
cells as the last documentation step, after the final test and mutation runs**, not
when the module is written. A cell measured mid-change is stale by construction if
any survivor is closed afterwards, and closing survivors is a required step of
every migration. Note also which direction the drift ran — production sizes moved
by 6 to 12 lines while raw totals moved by up to 406, so a reviewer eyeballing raw
`wc -l` would badly misjudge whether production code had grown.

### Production cross-widget reach-throughs still open, by owning row

Recorded here rather than only in a change directory, because these outlive the
change that catalogued them. `ui/automation.rs` catalogued **eight** `.imp().`
reads that cross a workflow boundary; slot 5b retired **two** and slot 6 retired
**four** plus a fifth it discovered, so **two** remain — both `WFR-SHELL-LAYOUT`'s.
Each is a projection decision for the row that owns it, and fixing one from
another row's change is how a row acquires a change nobody planned.

| Site | Reads | Owning row |
| --- | --- | --- |
| ~~`:766` (readiness blocker), `:927` (workspace snapshot)~~ | ~~`imp.sidebar.imp().workspace_filter_animation_active`~~ | **RETIRED by slot 5b.** Both now read facade accessors, and the snapshot projects from `ui/sidebar/evidence.rs`. The one surviving `.imp()` at `:918` is `window.imp().sidebar`, a window reading its own template child, which is ordinary private access rather than a cross-boundary reach |
| `:517`, `:518` | `window.imp().tab_view` | `WFR-SHELL-LAYOUT` / the tabs workflow — slot 7 |
| ~~`:1152`, `:1159`, `:1177`, `:1239`~~ | ~~`editor.imp().scrolled_window`, `editor.imp().minimap_overlay`, `editor.imp().minimap.source_map`, `editor.imp().minimap.marker_strip`~~ | **RETIRED by slot 6.** All four now read named operations: `editor_viewport_widget()` on the editor page, and `minimap_shell_widget()` / `minimap_source_map_widget()` / `minimap_marker_strip_widget()` from `ui/editor_page/minimap/widgets.rs`, a recorded called presentation surface. A **fifth** minimap reach-through of the same class was found during the retirement and was not in this table — `editor.imp().minimap.render_hold` for the freeze cover — and it retired with them through `minimap_reflow_freeze_cover()`. `ui/automation.rs` now contains **zero** `editor.imp()` reads. The widget harness's **four** copy-pasted `minimap_source_map`/`minimap_marker_strip` helpers (two each in `tests/widget/editor_page.rs` and `tests/widget/window.rs`) retired onto the same accessors, widened to `pub` under `#[cfg(feature = "test-utils")]` only, so `tests/widget/**` also holds zero `.imp().minimap` reads |

A sweep of `ui/` found no other cross-boundary reach: every other `.imp().` hit is
a widget reaching into its own module family's `imp`, which is ordinary private
access. Line numbers are as of slot 5b's fix cycle; match on the reading
expression rather than the line.

### Slot 5a amendment re-check

Slot 5a amends two capabilities with **four** statements, so under section 8 every
already-migrated row is re-checked against all four. Three were *expected* to be
confirmations. **One was not, and it was not**: statement (b) found **three of eight
rows** owning a module that is none of the five roles and recording it under an
undefined label rather than as a called presentation surface — `WFR-SEARCH-REPLACE`
(six such modules), `WFR-COMMAND-PALETTE` (two), and `WFR-LOCAL-HISTORY` (one,
already named in this matrix but unclassified in its own module doc). Nine modules
across three rows. Slot 3b's re-check
found one of three rows non-compliant and slot 4's found two of four; this is the
widest gap the obligation has surfaced, and it is filled here.

The four statements:

- **(a)** a migrating workflow *classifies* its pre-convention focused siblings
  rather than choosing between the topical requirement and the role requirement;
- **(b)** a called presentation surface is **not a role**, is outside the
  five-name taxonomy, owns no `policy.rs` and no `evidence.rs`, and is recorded in
  its own module doc **and** named in its matrix row;
- **(c)** the two permitted role homes MAY be **nested**;
- **evidence surfaces** MUST NOT materialize toolkit state or advance a metric
  they report, and a field aggregated over a variable-sized child collection MUST
  be bounded, honest at zero, and skip a disposed child.

| Row | (a) topic name without a role | (b) module that is none of the five | (c) role home | evidence reads a lazy collection or its own counter |
| --- | --- | --- | --- | --- |
| `WFR-SEARCH-REPLACE` | none — not in a directory governed by (a) | **yes, six**: `imp.rs`, `list_factory.rs`, `item.rs`, `results.rs`, `history.rs`, `accessibility.rs`. Recorded in the facade's role table as "adapter detail", which is **not** a defined category. **Filled here**: named below and classified in each module doc | flat | no |
| `WFR-COMMAND-PALETTE` | none | **yes, two**: `imp.rs`, `item.rs`, likewise recorded as "adapter detail". **Filled here** | flat | no — `evidence()` reads a `gio::ListStore` length, which is fully materialized |
| `WFR-DOCUMENT-SAVE` | none | **no** — the row's five modules are all roles; `ui/editor_page/imp.rs` is the editor page's own shared state, not this row's | per-workflow subdirectory | no |
| `WFR-DOCUMENT-LOAD` | none | **no** — seven modules, all roles | per-workflow subdirectory | no |
| `WFR-BUFFER-REPLACEMENT` | none | **no** — four modules, all roles | per-workflow subdirectory | no |
| `WFR-SESSION-RESTORE` | none | **no** — six modules, all roles | per-workflow subdirectory | no |
| `WFR-LOCAL-HISTORY` | none | **yes, one**: `ui/editor_page/local_history.rs`. Slot 4 **did** name it in this matrix as a "called surface", so the matrix half held — but its **module doc** stated the ownership *rationale* without classifying the module, so the two-place requirement was half met. **Filled here** | nested-adjacent: canonical role home plus a called surface in a sibling directory | no |
| `WFR-DRAFT-RECOVERY` | none | **no** — ten modules, all roles plus `seams.rs` and `test_policy.rs` | per-workflow subdirectory | no |

**Statement (a) is a confirmation across all eight**, as expected: the two topical
requirements govern `ui/window/notes` and `ui/sidebar/workspace_section`, and no
migrated row lives in either. Slot 5a is the first row (a) applies to, and it
classified all four of its focused siblings.

**Statement (c) is a confirmation across all eight**: no migrated row has a nested
role home. `WFR-LOCAL-HISTORY` spans two *sibling* directories, which slot 4
resolved with canonical-home-plus-called-surface — the resolution (c) generalizes
to the nested case, not an instance of it. `WFR-WORKSPACE-TREE` will be (c)'s first
adopter when slot 5b migrates it; the analysis is already recorded in
`evidence/shared-ownership-decisions.md` §2.5.

**The evidence-surface statement is a confirmation across all eight**, and the
reason is worth stating rather than asserting: the hazard needs a **lazily created**
toolkit collection, and only `GtkTreeListModel` creates children on demand.
`WFR-COMMAND-PALETTE` and `WFR-SEARCH-REPLACE` read `gio::ListStore` lengths,
which are fully materialized; the four editor-page and window rows read scalars,
`RefCell` counts, and one manifest **count that is never cloned**. `WFR-WORKSPACE-TREE`
is the row the statement exists for, and slot 5a's own row proved the sibling
disposal half of it by **panicking**: the notes surface's first draft called
`active_editor()`, whose `TemplateChild<AdwTabView>` accessor panics after
`dispose()`, and the mandatory disposal proof caught it before it shipped.

#### The gap (b) found, and how it is filled

Three rows recorded a total of nine widget-projection modules as **"adapter
detail"**. That label
appears in two facade role tables and in this matrix, and it is defined **nowhere**
— not in `gtk-adapter-module-boundaries`, not in
`workflow-readability-boundaries`, not in `.agents/rules/`. It was doing exactly
the job statement (b) now names, under a name no gate and no reader could check.

Filled in this change, in both required places:

| Row | Called presentation surfaces, now named |
| --- | --- |
| `WFR-SEARCH-REPLACE` | `ui/search_panel/imp.rs` (subclass state and template children), `list_factory.rs` (result-row projection), `item.rs` (row model object), `results.rs` (result tree projection), `history.rs` (history popover projection), `accessibility.rs` (accessible-state projection) |
| `WFR-COMMAND-PALETTE` | `ui/command_palette/imp.rs` (subclass state, template children, list factory, accessible-state projection), `item.rs` (row model object) |
| `WFR-LOCAL-HISTORY` | `ui/editor_page/local_history.rs` (per-tab capture surface) — matrix half already held; the module doc now classifies it |
| `WFR-NOTES-BOOKMARKS` | `ui/window/notes/browser.rs`, `menu.rs`, `chrome.rs`, `targets.rs` |

Each of those modules' own doc now states that it is a called presentation
surface of its workflow, carries no role, and owns no `policy.rs` or
`evidence.rs`. **"Adapter detail" is retired as a label**: the two facade role
tables that used it now say "called presentation surface (no role)".

**None of the settled conventions is otherwise touched.** Re-confirmed
individually: role file names (`policy.rs`, `evidence.rs`, one of each per
workflow) unchanged; the bounded coordination role set
(`admission`, `execution`, `retirement`, `watch`, `journal`) unchanged and **not**
widened — statement (b) states the taxonomy's *scope* rather than adding a sixth
name; the facade budget line unchanged at 370 and **not edited**, with slot 5a's
facade measuring 178; the seam value-object Ticket/Facts/predicate shape unchanged;
the evidence-surface visibility rule unchanged; the reentrancy constraint
unchanged and proved again; cross-cutting eligibility counted in owning workflows
unchanged; the row-cell re-derivation obligation unchanged and discharged in
`openspec/changes/archive/2026-08-27-migrate-workspace-tree-and-notes-workflow-readability/evidence/census-reverification.md`;
and the evidence pointer form unchanged, in live change-directory form rather than
archive-prefixed form.


### Slot 5b amendment re-check

Slot 5b amends two capabilities with **four** statements — dissolution-before-escalation
and already-correctly-named for `gtk-adapter-module-boundaries`, and the unfilterable
mutation floor plus parity-versus-gain separation for `mutation-testing` — so under
section 8 every already-migrated row is re-checked against all four. That is **nine**
rows, the largest retroactive cost the programme has paid.

**This is the fourth consecutive not-a-confirmation, and it found eight gaps.** Slot
3b's re-check found one of three rows non-compliant, slot 4's found two of four, slot
5a's found three of eight (nine modules) — and slot 5b's finds gaps in two migrated
rows, one partial in a third, both prior focused-mutation changes, and two defects
that are not row-scoped at all. The streak is now long enough that a re-check
budgeted as a formality should be treated as a planning error.

Full per-row working in
[`retroactive-recheck.md`](../openspec/changes/archive/2026-08-28-migrate-workspace-tree-workflow-readability/evidence/retroactive-recheck.md).

#### Question 1 — a coordination module that is not one cohesive job, or names a topic

Seven of nine rows clean. Two findings:

- **G1, `WFR-DRAFT-RECOVERY` — an undeclared role module.**
  `crates/lushtext-ui/src/ui/window/drafts/retirement.rs` exists (142 lines, created
  by slot 4's own commit) and its module doc opens *"The `retirement` coordination job
  for `WFR-DRAFT-RECOVERY`"* — but the row declares **four** coordination modules and
  its prose reads as a denial, saying `retirement` "was checked against it and
  **rejected**". Slot 5a's own table then counted ten modules as "all roles", which
  only sums if retirement *is* a role. The matrix has been self-contradictory since
  slot 4, and **no gate catches an undeclared role module** — `check-workflow-boundaries`
  validates that declared paths exist, not that existing role modules are declared.
  **Correction**: `WFR-DRAFT-RECOVERY` owns **five** coordination modules, including
  `retirement.rs`. This supersedes the "checked and rejected" wording in slot 4's
  archived evidence, which is history and is not rewritten.
- **G2, `WFR-NOTES-BOOKMARKS` — partial.** `bookmark_execution.rs` self-declares
  "**Two of** ... stage orders live here" and records its own cohesion basis, but the
  matrix cell states it as a bare "and" with no amendment-(a) cohesion determination
  recorded. **Correction**: the cell now names the module's recorded cohesion basis
  rather than implying two unrelated jobs share a file.

#### Question 2 — an already-correctly-named sibling renamed for symmetry

Eight of nine rows clean, and `WFR-SEARCH-REPLACE` is the **precedent this statement
codifies**: it declined to rename `execution.rs` when it added qualified siblings, and
that judgement is exactly what the amendment now makes normative.

- **G3, `WFR-COMMAND-PALETTE` — partial.** `index_admission.rs` carries a stage-order
  qualifier on a bounded name (`admission`) that was **never spent** by another stage
  order of that workflow, so the qualification bought nothing. The row justifies why
  `retirement` is *not* qualified but never justifies why `admission` is.
  **Correction**: recorded as a qualification that the amendment would not now
  require. **Not renamed** — renaming a stable correct module is precisely the churn
  the same amendment forbids, so the finding is recorded and the file left alone.

#### Question 3 — mutation evidence: floor stated, parity separated from gain

| Change | (i) floor stated | (ii) parity separated from gain |
| --- | --- | --- |
| slot 3a (`2026-08-26-migrate-document-save-workflow-readability`) | **GAP (G4)** — no floor stated, and the cause is *misdiagnosed*: it attributes the extra mutants to "the regex is not anchored, so both runs also swept a small number of unrelated `services/` mutants". The real cause is that `--re` does not apply to field-deletion mutants **at all** | **exemplary** — the programme's reference split: 42 relocated at exact parity, 16 gained |
| slot 4 (`2026-08-27-migrate-user-content-restore-workflow-readability`) | **partial (G5)** — the floor *is* stated and correctly diagnosed ("**32** ... ran regardless of the regex ... **16 survived** — 11 in `file_tree.rs`, 5 in `draft_service.rs`"), but **32 is superseded by slot 5b's measured 34**, and the `file_tree.rs` share is **12 generated**, not 11 | **GAP (G6)** — session-restore and draft-recovery separate the two claims **in prose only**, pooling one count each (83, 54), then closing on a figure pooled across all four rows |
| slot 5a (`2026-08-27-migrate-workspace-tree-and-notes-workflow-readability`) | **compliant — the best instance in the tree.** A dedicated "field-deletion floor, stated so it is not misattributed" section that correctly distinguishes `--file` from `--re` and warns that a future `--re` run will carry the floor | **compliant** — "gain from zero with **no parity claim attached**" |

**Corrections carried into the live cells**: the floor is **34** across the configured
scope, measured from the tool rather than recalled
(`MUTANTS_RE='ZZZ_NO_SUCH_MUTANT_ZZZ' invowk cmd mutants list` → 34 mutants, all
`delete field`), of which **12** are in `services/workspace/file_tree.rs`. A refinement worth
recording for future focused runs: the floor is a property of the **name filter**
only — `--in-diff` genuinely bounds a run, and slot 5b used it to obtain a 4-mutant
proof with no floor at all.

#### Two findings beyond the three questions

- **G7 — a false claim in the live matrix, not in history.** The `WFR-DRAFT-RECOVERY`
  cell claims the allocator relocated "**with parity proved**". Its own cited evidence
  says the opposite: *"the old location was outside the mutation scope ... the move is
  a coverage gain rather than a parity case."* **Correction**: that relocation was a
  **gain from zero**, not a parity case — which is exactly the conflation this
  change's amendment (ii) exists to prevent, found in the live matrix while the
  amendment was being written.
- **G8 — twelve dangling evidence pointers.** Twelve pointer occurrences across four
  archived changes (slots 3a, 3b, 4, 5a) were still in **live** form and none resolved
  on disk, so a human following any of them found nothing. The matrix's own rule
  states that an archived change's pointers are rewritten to archive form; four
  archivings missed it, and **the gate cannot catch this** because it resolves
  live-form paths against the archive directory, so a stale pointer stays green
  forever. **All twelve are repaired in slot 5b** and each verified to resolve.
  Slot 5b's own pointers become archive-form at its archive time — the step four
  prior changes missed.

**Recorded for the next slot**: the retroactive cost now stands at **nine rows plus
three changes' mutation evidence**, and two of this re-check's eight findings (G1, G8)
are invisible to every gate. A re-check that only re-reads the matrix will not find
them; both required reading the code and the filesystem.

### Retroactive amendment

A change that amends the convention MUST re-migrate every row already marked
`migrated` in the same change. Two generations of the convention MUST NOT
coexist in the tree.

This applies to the role names, the facade budget number, the seam value-object
shape, the evidence-surface visibility rule, and anything else recorded in
[Settled Conventions](#settled-conventions) or the two capability specs. A later
migration therefore cannot fork the convention: either it follows what is
recorded here, or it pays to re-migrate every earlier workflow. The practical
consequence is that the cheapest moment to correct a convention is while exactly
one workflow is migrated, which is slot 2. The same rule is recorded in
`docs/next/workflow-readability.md` and `AGENTS.md`.
