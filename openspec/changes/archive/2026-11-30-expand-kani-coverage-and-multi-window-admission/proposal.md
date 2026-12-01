## Why

LushText's formal verification programme has focused on geometry policies, document scale/folding, Replace All, and the draft journal, leaving four foundational state machines and pure primitives verified only by unit and widget tests:

1. **Held typing (`crates/lushtext-model/src/document/held_input.rs`, 708 lines, 0 Kani harnesses):** Already carries `#[cfg_attr(kani, derive(kani::Arbitrary))]` on `ContentDisposition`, `InsertFacts`, `RemovalFacts`, and `SettleFacts`, yet `rg -n "held_input" crates --glob '*kani*'` returns zero matches. `HeldText` (`HELD_TEXT_CAP_BYTES = 4096`, `truncate_to`, `delete_surrounding`), `HeldEpisode`, `insert_disposition`, `removal_disposition`, `settle_verdict`, and `close_disposition` are verified only by unit tests and `crates/lushtext/tests/widget/held_typing.rs`.
2. **Single-flight coordination (`crates/lushtext-services/src/coordination/single_flight.rs`, 329 lines, 0 Kani harnesses):** `SingleFlightCoordinator<R, G>` enforces one-active/one-latest background request admission, `FlightGeneration` currency, and `FlightCancellation` across five workflows (command palette, notes, bookmark previews, local-history previews, workspace search) with only three unit tests. Because `single_flight.rs` holds `Arc<AtomicBool>` (`FlightCancellation`), `scripts/check-arc-safety.py` (`arc_in_policy_or_kani`, ceiling `0`, and `prod_for_arc` flagging `use std::sync::Arc`) forbids adding `#[cfg(kani)] mod kani_proofs;` directly inside `single_flight.rs`.
3. **GTK Lush pure primitives (`crates/gtk-lush/settle/src/lib.rs`, 982 lines, 0 Kani harnesses; `crates/gtk-lush/viewport/src/lib.rs`, 510 lines, 0 Kani harnesses):** Neither crate is in `scripts/kani-shards.py`'s `PACKAGES` table. `GenerationGate` (`u32::MAX` wrap-around) and `RestEdgeState`/`RestState`/`RestPause`/`rests_at_lower`/`accept_page_size_change` (`LOWER_EDGE_EPSILON = 0.5`, non-finite guards) have no Kani proofs.
4. **Multi-window draft admission drift (`docs/next/formal-verification.md`, follow-up item):** `crates/lushtext-ui/src/ui/window/drafts/admission.rs` still keeps `claim_draft_id` (lines 551–573) and `owns_process_orphan_cleanup` (lines 593–605) inline while `crates/lushtext-services/src/persistence/draft_service/journal_model.rs` re-states those rules inline in `open` (lines 944–948) and `inspect` (lines 1304–1312) instead of both calling `journal_core.rs`.

### Measured Baseline

Reproduced in this worktree via `python3 scripts/kani-shards.py list`:
- **36 shards**, **206 harnesses**, **486.6 total CI runner minutes**.
- `core-journal-and-write`: 15 harnesses, 21.9 min / 4.6 GiB on the runner (`scheduled`).
- `core-multi-window`: 1 harness (`journal_invariants_hold_across_two_windows`), 12.8 min / 3.9 GiB on the runner (`scheduled`).
- `held_input.rs`, `single_flight.rs`, `gtk-lush-settle`, `gtk-lush-viewport`: **0 shards, 0 harnesses**.

## What Changes

- Add `#[cfg(kani)] mod kani_proofs;` harnesses for:
  - `crates/lushtext-model/src/document/held_input.rs` (`held_input/kani_proofs.rs`): bounded UTF-8/cap/`truncate_to`/`delete_surrounding` invariants, `HeldEpisode`/`insert_disposition`/`removal_disposition`/`settle_verdict`/`close_disposition` contract proofs, and a `#[kani::should_panic]` guard pin.
  - `crates/lushtext-services/src/coordination/single_flight/core.rs` (`single_flight/core/kani_proofs.rs`): extract the pure state machine (`SingleFlightCore` / `FlightState` + transitions, no `Arc`) out of `single_flight.rs` so `single_flight.rs` wraps it with `FlightCancellation` (`Arc<AtomicBool>`) with zero behavior/API change and zero `scripts/check-arc-safety.py` exemptions, and prove bounded action sequences over `SingleFlightCore<u8, FlightGeneration>` (1-active/1-latest snapshot bounds, monotonic generation currency, cancellation signaling on supersede, stale `finish` no-op, `clear_pending` isolation) plus a `#[kani::should_panic]` guard pin.
  - `crates/gtk-lush/settle/src/lib.rs` (`src/kani_proofs.rs`): `GenerationGate` advance, invalidate, and `u32::MAX -> 0` wrap-around proofs.
  - `crates/gtk-lush/viewport/src/lib.rs` (`src/kani_proofs.rs`): `RestEdgeState` axis independence, `RestState`/`RestPause` nested `pause_depth` counting and pause exclusion, `rests_at_lower`, and `initial_observed_page_size`/`accept_page_size_change` non-finite (`NaN`/`±Inf`) non-poisoning proofs.
- Extract pure `Copy`-fact claim-resolution and cleanup-ownership decisions into `crates/lushtext-services/src/persistence/draft_service/journal_core.rs` with unit tests and Kani rule pins in `journal_decisions_follow_their_documented_rules` (`core-journal-and-write`).
- Route both `crates/lushtext-services/src/persistence/draft_service/journal_model.rs` (`core-multi-window`) and `crates/lushtext-ui/src/ui/window/drafts/admission.rs` (`claim_draft_id`, `owns_process_orphan_cleanup`) through those `journal_core` decisions.
- Register `gtk-lush-settle` and `gtk-lush-viewport` in `scripts/kani-shards.py` `PACKAGES`, add shards `core-held-input`, `core-single-flight`, and `gtk-lush-primitives`, update `ORACLES` (covering `single_flight/core.rs` and function-scoped `functions=(...)` tuples for `settle/src/lib.rs` and `viewport/src/lib.rs`) and `NOT_ORACLE_HARNESSES`, measure locally, run `invowk cmd kani proof-strength` on the new oracle modules, and replace provisional figures with two dispatched CI `kani.yml` runs before archive.

## Non-goals

- Changing any user-facing editor, single-flight, or multi-window draft runtime behaviour.
- Moving GLib timer/source handling (`Debounce`, `SettleBurst`, `SupersedingTimer`) or `GtkAdjustment` signal wiring (`ViewportObserver`) out of their GTK adapters or mocking GLib in Kani.
- Modifying `write_protocol.rs`, `set_aside_retention.rs`, or the existing `A6` two-process `should_panic` pin.
- Reopening GTK Lush crate publication or modifying any sibling OpenSpec change in `openspec/changes/`.

## Capabilities

### New Capabilities

<!-- none -->

### Modified Capabilities

- `formal-verification-kani`: ADDED requirement `Held typing, single-flight coordination, and GTK primitives are Kani-checked` covering the four new harness modules, their `should_panic` pins, unified `journal_core` multi-window admission decisions, and shard/oracle registration.

## User-Visible Impact

- **None.** No UI change, no GSettings/persisted-format/automation change, and no loss compared with `main`. All Kani harnesses sit behind `#[cfg(kani)]`, and the `journal_core` extraction is a zero-cost pure `Copy`-fact refactor preserving identical runtime behaviour in `ui/window/drafts/admission.rs`.
