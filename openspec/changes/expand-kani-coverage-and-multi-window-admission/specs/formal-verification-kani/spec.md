## ADDED Requirements

### Requirement: Held typing, single-flight coordination, and GTK primitives are Kani-checked
The Kani lane SHALL verify `held_input` (UTF-8/cap/rescue/close invariants and a `should_panic` pin), `single_flight` (1-active/1-latest, generation, cancellation, and a `should_panic` pin), `gtk-lush-settle` (`GenerationGate` wrap-around), `gtk-lush-viewport` (`RestEdgeState`/`RestState` pause depth and finite `rests_at_lower`), and unified `journal_core` claim and cleanup-ownership rules shared by `admission.rs` and `journal_model.rs`.

#### Scenario: Held typing invariants and guard pin
- **WHEN** the `core-held-input` Kani shard runs on `crates/lushtext-model/src/document/held_input.rs`
- **THEN** it proves over bounded UTF-8 inputs (including multi-byte `é`) that `HeldText::hold` is whole-or-nothing under `HELD_TEXT_CAP_BYTES` (4096 bytes; e.g., appending `"é"` at 4095 bytes returns `HoldOutcome::Overflow` and leaves 4095 bytes unchanged), `truncate_to` ignores non-char boundaries, and `delete_surrounding` rejects `i32::MIN`, `n_chars <= 0`, `n_chars > back`, and `back > held`
- **AND** it proves over all `InsertFacts`, `RemovalFacts`, `SettleFacts`, `HeldEpisode`, and `CloseDisposition` combinations that foreign locked edits never `Pass`, held text is never discarded (`SettleFacts::broken` rescues as `RescueNoDocument(NoDocumentCause::Replaced)`), and a `#[kani::should_panic]` harness pins the safety guard against regression

#### Scenario: Single-flight coordination invariants and guard pin
- **WHEN** the `core-single-flight` Kani shard runs on `crates/lushtext-services/src/coordination/single_flight/core.rs` over bounded action sequences of `submit_outcome`, `submit`, `finish`, `invalidate`, and `clear_pending` (while `single_flight.rs` wraps it with `FlightCancellation` outside the Kani-checked module)
- **THEN** it proves `snapshot().active <= 1`, `snapshot().pending <= 1`, `active_high_water <= 1`, `pending_high_water <= 1`, monotonic `FlightGeneration` advancement (`is_current`), cancellation signaling for the superseded active slot, no-op on stale `finish(wrong_gen)`, and `clear_pending` leaving the active slot uncancelled
- **AND** a `#[kani::should_panic]` harness fails when the active-generation or supersede-cancellation guard is bypassed

#### Scenario: GTK Lush settle and viewport primitives
- **WHEN** the `gtk-lush-primitives` Kani shard runs on `crates/gtk-lush/settle/src/lib.rs` and `crates/gtk-lush/viewport/src/lib.rs`
- **THEN** it proves `GenerationGate` advance across `u32::MAX` wraps to `TimerToken(0)` while invalidating the previous token and keeping `is_current(TimerToken(0))` true
- **AND** it proves `RestEdgeState` axis updates are independent, nested `RestState`/`RestPause` handles keep `is_paused() == true` and `record_value` returning `false` until the last handle drops or finishes without underflow, `rests_at_lower` obeys `LOWER_EDGE_EPSILON` (`0.5`, e.g., `0.49` at `0.0` is true and `0.51` is false), and `initial_observed_page_size` / `accept_page_size_change` ignore `f64::NAN`, `f64::INFINITY`, and `f64::NEG_INFINITY` without poisoning state

#### Scenario: Unified multi-window draft claim and cleanup ownership
- **WHEN** `ui/window/drafts/admission.rs` (`claim_draft_id`, `owns_process_orphan_cleanup`) and `journal_model.rs` (`open`, `inspect`) resolve draft-id claims and orphan-cleanup ownership
- **THEN** both call the same pure `Copy`-fact functions in `journal_core.rs` rather than duplicating the branch logic inline, with `admission.rs` evaluating `has_editor_for_draft_id` lazily only when `Some(owner)` differs from `key`
- **AND** `core-journal-and-write` pins those `journal_core` rules for all inputs while `core-multi-window` (`TWO_WINDOW_STEPS = 7`) proves S1–S4 and single owning window per draft id against the unified core

#### Scenario: Shards, oracles, and runner budgets stay registered
- **WHEN** `invowk cmd check kani-shards` runs on the finished change
- **THEN** `PACKAGES` includes `gtk-lush-settle` and `gtk-lush-viewport`, `core-held-input`, `core-single-flight`, `gtk-lush-primitives`, `core-journal-and-write`, and `core-multi-window` own every new and existing harness uniquely, every non-pin harness appears in `ORACLES` (with explicit `functions=(...)` scoping on `settle/src/lib.rs` and `viewport/src/lib.rs` to exclude GLib/GTK runtime wrappers; and each pin in `NOT_ORACLE_HARNESSES`), and before archive every new or changed shard replaces its local `PENDING DISPATCH` budget with the maximum of two `workflow_dispatch` CI runs within 25 minutes and 12 GiB (15 minutes if gated `pull-request`)
