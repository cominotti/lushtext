## Architecture & Design Decisions

### D1. `held_input` Kani verification (`crates/lushtext-model/src/document/held_input/kani_proofs.rs`)

- **Decision:** Add `#[cfg(kani)] mod kani_proofs;` to `crates/lushtext-model/src/document/held_input.rs` checking both:
  1. **Pure policy tables:** Exhaustive symbolic verification over `InsertFacts`, `RemovalFacts`, `SettleFacts`, `HeldEpisode`, `ContentDisposition`, `HeldTextPresence`, and `BufferWorkflowOwnership` (no foreign locked edit passes; held text is never dropped; `SettleFacts::broken` yields `RescueNoDocument(NoDocumentCause::Replaced)` when not waiting/view-only/evicted/not-loaded; `CloseDisposition::Busy` whenever owned and non-empty).
  2. **Bounded `HeldText` string/cap invariants:** Bounded small UTF-8 inputs (1–4 byte scalars including `é`, `a`, and near-cap byte checks via bounded capacity arithmetic or small test-sized wrappers driving the real `HeldText` methods) proving whole-or-nothing `hold` under `HELD_TEXT_CAP_BYTES` (`4096`), `truncate_to` char-boundary safety, `backspace` decrement, and `delete_surrounding` rejection of `i32::MIN`, `n_chars <= 0`, `n_chars > back`, and `back > held`.
  3. **Guard pin (`#[kani::should_panic]`):** A dedicated `#[kani::should_panic]` harness pinning that dropping the `HELD_TEXT_CAP_BYTES` guard or the lock/hold precedence guard breaks the invariant.
- **Rationale:** `held_input.rs` already carries `#[cfg_attr(kani, derive(kani::Arbitrary))]` on four enums/structs, so wiring `kani_proofs.rs` beside it completes an intended proof without touching any production logic.
- **Alternative rejected:** Checking only the `const fn` enum dispositions and skipping `HeldText`. Rejected because `truncate_to`, `delete_surrounding`, and `hold` UTF-8/cap arithmetic are the exact edge-case surfaces where an off-by-one or unchecked `checked_neg()`/`is_char_boundary()` bug would corrupt or panic on held typing. Unbounded multi-kilobyte `String` symbolic allocation in CBMC is also avoided by bounding string lengths to small multi-byte sequences and checking `HELD_TEXT_CAP_BYTES` arithmetic at the boundary.

### D2. `single_flight` Kani verification (`crates/lushtext-services/src/coordination/single_flight/core.rs` + `core/kani_proofs.rs`)

- **Decision:** Keep `Arc<AtomicBool>` (`FlightCancellation`) outside the Kani-checked module so `scripts/check-arc-safety.py` passes with **zero** exemptions (`arc_in_policy_or_kani` has ceiling `0` and forbids any `Arc` usage, including `use std::sync::Arc` flagged by `prod_for_arc`, inside a file containing `#[cfg(kani)] mod kani_proofs;`):
  1. Extract the pure `Arc`-free state machine (`SingleFlightCore<R, G>`, `FlightState<R, G>`, `SingleFlightSnapshot`, generation advancement, and submit/finish/invalidate/clear_pending state transitions) into `crates/lushtext-services/src/coordination/single_flight/core.rs` with `#[cfg(kani)] mod kani_proofs;` (`crates/lushtext-services/src/coordination/single_flight/core/kani_proofs.rs`).
  2. Keep `FlightCancellation` (`Arc<AtomicBool>`), `SingleFlightStart`, `FlightSubmission`, and `SingleFlightCoordinator<R, G>` in `crates/lushtext-services/src/coordination/single_flight.rs` as a thin wrapper delegating state transitions to `SingleFlightCore` and triggering `FlightCancellation::cancel()` when `SingleFlightCore` reports a supersede/invalidation cancellation, with zero behavior or public API change.
  3. Drive `SingleFlightCore<u8, FlightGeneration>` in `core/kani_proofs.rs` over bounded symbolic action sequences (`submit_outcome`, `submit`, `finish` with current or arbitrary generation, `invalidate`, `clear_pending`), asserting after every step:
     - `snapshot().active <= 1` and `snapshot().pending <= 1` (and high-water marks `<= 1`),
     - `has_work() == (active == 1)`, `active_generation().is_some() == has_work()`,
     - `submit_outcome` while `Active`/`ActiveWithPending` signals cancellation of the superseded active generation (incrementing `cancellation_requests` on the first supersede/invalidate and returning the cancellation flag/token for the `single_flight.rs` wrapper to call `FlightCancellation::cancel()`) and retains only the latest pending request,
     - `finish(wrong_gen)` leaves state and active generation unchanged,
     - `clear_pending()` drops pending while leaving any active generation uncancelled,
     - `is_current` matches only the latest `advance_generation()` token.
     Include a `#[kani::should_panic]` guard pin demonstrating that skipping active-generation matching in `finish` or skipping supersede cancellation signaling breaks the invariant.
- **Rationale:** Satisfies `scripts/check-arc-safety.py` (`arc_in_policy_or_kani == 0`) cleanly by isolating the pure state machine in `single_flight/core.rs` while `SingleFlightCoordinator` continues to delegate every state transition directly to it with zero divergence.
- **Alternative rejected:** Adding an exemption to `scripts/check-arc-safety.py` for `single_flight.rs` or mocking `Arc<AtomicBool>` inside Kani. Rejected because `check-arc-safety.py` intentionally enforces `arc_in_policy_or_kani` at ceiling `0`, and separating `SingleFlightCore` keeps CBMC free of atomic heap-allocated `Arc` state without altering runtime behavior or API.

### D3. GTK Lush pure primitives (`gtk-lush-settle` and `gtk-lush-viewport`)

- **Decision:** Add `#[cfg(kani)] mod kani_proofs;` to:
  - `crates/gtk-lush/settle/src/lib.rs` (`src/kani_proofs.rs`): verify `GenerationGate` (`advance`, `invalidate`, `is_current`) including wrap-around at `u32::MAX -> TimerToken(0)` and pairwise distinctness across consecutive steps.
  - `crates/gtk-lush/viewport/src/lib.rs` (`src/kani_proofs.rs`): verify `RestEdgeState` (`has`, `with` axis independence), `RestState` / `RestPause` nested `pause_depth` counting (no underflow on drop/finish, `is_paused()` blocks `record_value` until the outermost/last `RestPause` ends), `rests_at_lower` (`LOWER_EDGE_EPSILON = 0.5`), and `initial_observed_page_size` / `accept_page_size_change` non-finite (`NaN`, `±Inf`) non-poisoning behavior.
  Register `"gtk-lush-settle"` and `"gtk-lush-viewport"` in `scripts/kani-shards.py` `PACKAGES`, and group their harnesses into one shard `gtk-lush-primitives` using `Shard.extra_packages` (matching the existing `core-second-writer` and `core-post-open-settle` pattern).
- **Rationale:** Keeps both crates as zero-extra-dependency leaf crates per `crates/gtk-lush/GOVERNANCE.md` (`[lints] workspace = true` already supplies `unexpected_cfgs = { check-cfg = ['cfg(kani)'] }` from root `Cargo.toml`).
- **Alternative rejected:** Extracting `GenerationGate` or `RestEdgeState` into `lushtext-model` or a new shared crate. Rejected because `gtk-lush-settle` and `gtk-lush-viewport` must stay independently adoptable leaf crates without depending on LushText internal crates or adding new family crates.

### D4. Unifying multi-window draft claim and cleanup ownership in `journal_core.rs`

- **Decision:** Extract two pure `Copy`-fact decisions in `crates/lushtext-services/src/persistence/draft_service/journal_core.rs`:
  1. **Draft-id claim resolution** (e.g., `DraftClaimFacts { current_owner_same_window: bool, has_current_owner: bool, owner_has_editor: bool }` or an explicit enum `DraftClaimOwnerState { Unclaimed, SameWindow, OtherWindowWithEditor, OtherWindowWithoutEditor }` -> `DraftClaimResolution { claim: DraftClaim, assign_to_caller: bool }`):
     - `Unclaimed` -> `DraftClaim::ThisWindow`, `assign_to_caller = true`;
     - `SameWindow` -> `DraftClaim::ThisWindow`, `assign_to_caller = false`;
     - `OtherWindowWithEditor` -> `DraftClaim::OtherWindow`, `assign_to_caller = false`;
     - `OtherWindowWithoutEditor` -> `DraftClaim::ThisWindow`, `assign_to_caller = true`.
  2. **Process orphan-cleanup ownership resolution** (e.g., `CleanupOwnerState { Unassigned, ThisWindow, OtherWindow }` -> `CleanupOwnerDecision { owns_cleanup: bool, assign_to_caller: bool }`):
     - `Unassigned` -> `owns_cleanup = true`, `assign_to_caller = true`;
     - `ThisWindow` -> `owns_cleanup = true`, `assign_to_caller = false`;
     - `OtherWindow` -> `owns_cleanup = false`, `assign_to_caller = false`.
  Route both `crates/lushtext-ui/src/ui/window/drafts/admission.rs` (`claim_draft_id`, `owns_process_orphan_cleanup`) and `crates/lushtext-services/src/persistence/draft_service/journal_model.rs` (`open`, `inspect`) through these `journal_core` functions, add characterization unit tests in `journal_core.rs`, and pin both decision tables in `journal_decisions_follow_their_documented_rules` (`core-journal-and-write`).
  In `admission.rs::claim_draft_id`, `has_editor_for_draft_id` MUST be evaluated **lazily ONLY when `Some(owner)` differs from `key`** (matching the existing `match owner` short-circuit when `owner` is `None` or `Some(owner) if owner == key`, so no extra window/tab scans occur and the zero-cost structural timing exemption holds).
- **Rationale:** Closes the drift recorded in `docs/next/formal-verification.md` (lines 3155–3161) so `core-multi-window` and `core-journal-and-write` verify the exact claim and cleanup-ownership branches executed by `ui/window/drafts/admission.rs`.
- **Alternative rejected:** Leaving `admission.rs` and `journal_model.rs` separate and adding an equivalence comment. Rejected because comments drift while a shared pure `Copy`-fact function is checked directly by Kani and unit tests.

### D5. Shard placement, proof-strength oracles, and CI budget workflow

- **Decision:** Add three new shards to `scripts/kani-shards.py`:
  - `core-held-input` (`lushtext-model`)
  - `core-single-flight` (`lushtext-services`)
  - `gtk-lush-primitives` (`gtk-lush-settle`, with `extra_packages=(("gtk-lush-viewport", ("kani_proofs::",)),)`)
  Add the four oracle modules (`crates/lushtext-model/src/document/held_input.rs`, `crates/lushtext-services/src/coordination/single_flight/core.rs`, `crates/gtk-lush/settle/src/lib.rs`, `crates/gtk-lush/viewport/src/lib.rs`) to `ORACLES`, and add any `should_panic` pin harnesses to `NOT_ORACLE_HARNESSES` with explicit reasons. Because `settle/src/lib.rs` and `viewport/src/lib.rs` also contain GLib/GTK runtime wrappers outside Kani reach, specify explicit `functions=(...)` tuples on their `ORACLES` entries so `scripts/proof-strength.py` mutates only the Kani-verified pure primitives:
  - `crates/gtk-lush/settle/src/lib.rs`: `functions=("GenerationGate::advance", "GenerationGate::invalidate", "GenerationGate::is_current", "TimerToken::value")` (NOT `Debounce`/`SettleBurst`/`SupersedingTimer`/`run_if_current` GLib runtime wrappers).
  - `crates/gtk-lush/viewport/src/lib.rs`: `functions=("RestEdgeState::has", "RestEdgeState::with", "RestState::record_value", "RestState::set_at_lower", "RestState::at_lower", "RestState::pause", "RestState::is_paused", "RestPause::finish", "<impl Drop for RestPause>::drop", "rests_at_lower", "initial_observed_page_size", "accept_page_size_change")` (NOT `ViewportObserver`/`SignalRegistration`/`RestState::record_adjustment` GTK wrappers).
  Measure locally with `invowk cmd kani --shard <name> --measure ...`, record provisional `PENDING DISPATCH (owed by expand-kani-coverage-and-multi-window-admission)` entries so `invowk cmd check kani-shards` passes for push, run `invowk cmd kani proof-strength`, and before archive replace provisional figures with the max of two `workflow_dispatch` CI runs of `.github/workflows/kani.yml` (gating `pull-request` only for shards measured <= 15.0 min and <= 12.0 GiB, otherwise `scheduled`).
- **Alternative rejected:** Appending all new harnesses to `core-journal-and-write` or `core-second-writer`, or leaving `functions=()` unset on `settle/src/lib.rs` and `viewport/src/lib.rs`. Rejected because `core-journal-and-write` is already at 21.9 min (near the 25-min margin), `core-held-input` / `core-single-flight` / `gtk-lush-primitives` are cohesive crate-scoped shards, and unscoped `ORACLES` entries would cause `proof-strength.py` to mutate unreachable GLib/GTK runtime wrappers.

## Ledger Axioms & Budget Exceptions

- **Ledger axioms relied on:**
  - **A21** (`gtk_window_destroy` fires `window-removed` before returning while `dispose` waits until the last strong reference drops): relied on by `ProcessDraftJournal` leave and cleanup-owner release in `crates/lushtext-ui/src/ui/window/drafts/admission.rs`. Unchanged; no new axiom added.
- **Budget exceptions:** None.

## Timing Declaration

- **Timing: none (zero-cost structural refactor: pure Copy-fact extraction in journal_core and cfg(kani)-only harnesses; no runtime allocation, clone, lock, or dispatch changes)**
  - `held_input/kani_proofs.rs`, `single_flight/core/kani_proofs.rs`, `settle/src/kani_proofs.rs`, and `viewport/src/kani_proofs.rs` compile solely under `#[cfg(kani)]` and emit zero code in runtime or benchmark builds.
  - `SingleFlightCoordinator` wrapping `SingleFlightCore` in `single_flight.rs` preserves identical struct fields, `FlightCancellation` ownership, and runtime work with zero new allocations, clones, locks, or async dispatches.
  - `claim_draft_id` and `owns_process_orphan_cleanup` in `ui/window/drafts/admission.rs` perform the exact same boolean/owner checks via `const fn` `Copy`-fact helpers in `journal_core.rs` — with `has_editor_for_draft_id` evaluated lazily ONLY when `Some(owner)` differs from `key` — with zero new allocations, clones, locks, or async dispatches.
  - Both spec review (intent) and final code review (implemented diff) must explicitly confirm this exemption per `.agents/rules/verification-runs.md`.
