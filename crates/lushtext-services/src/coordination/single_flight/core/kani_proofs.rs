// SPDX-License-Identifier: GPL-3.0-or-later

//! Kani harnesses over the pure [`SingleFlightCore`] state machine.
//!
//! Domain: any sequence of [`ACTION_STEPS`] (`6`) operations among
//! `submit_outcome`, `submit`, `finish` (either the active generation or an
//! arbitrary generation), `invalidate`, and `clear_pending` on
//! `SingleFlightCore<u8, FlightGeneration>`.
//!
//! Compiled only under `cfg(kani)` (`invowk cmd kani`).

use super::{CoreStart, CoreSubmission, SingleFlightCore};
use lushtext_model::values::{FlightGeneration, GenerationCounter};

const ACTION_STEPS: usize = 6;

#[derive(Clone, Copy)]
enum CoreAction {
    SubmitOutcome(u8),
    Submit(u8),
    FinishCurrent,
    FinishArbitrary(u64),
    Invalidate,
    ClearPending,
}

fn any_action() -> CoreAction {
    match kani::any::<u8>() % 6 {
        0 => CoreAction::SubmitOutcome(kani::any()),
        1 => CoreAction::Submit(kani::any()),
        2 => CoreAction::FinishCurrent,
        3 => CoreAction::FinishArbitrary(kani::any()),
        4 => CoreAction::Invalidate,
        _ => CoreAction::ClearPending,
    }
}

/// Every [`ACTION_STEPS`]-step interleaving of `submit_outcome`, `submit`,
/// `finish`, `invalidate`, and `clear_pending` preserves:
/// - `active <= 1`, `pending <= 1`, `pending == 1 => active == 1`, and
///   high-water marks `<= 1`;
/// - `has_work() == (active == 1)` and `active_generation().is_some() == has_work()`;
/// - strict generation monotonicity and `is_current` currency;
/// - stale `finish(wrong_gen)` no-op;
/// - `clear_pending()` drops pending while keeping active generation and
///   cancellation state intact;
/// - `finish(active)` promotes the latest pending request (or returns to idle);
/// - first supersede / `invalidate` sets active cancellation and increments
///   `cancellation_requests` exactly once per active generation.
#[kani::proof]
#[kani::unwind(8)]
fn single_flight_core_invariants_hold_over_six_steps() {
    let mut core: SingleFlightCore<u8, FlightGeneration> = SingleFlightCore::default();

    let mut latest_gen = FlightGeneration::ZERO;
    let mut active_gen: Option<FlightGeneration> = None;
    let mut active_cancelled = false;
    let mut pending: Option<(FlightGeneration, u8)> = None;
    let mut expected_started: usize = 0;
    let mut expected_cancels: usize = 0;

    let mut saw_started = false;
    let mut saw_superseded = false;
    let mut saw_finish_promote = false;
    let mut saw_finish_idle = false;
    let mut saw_stale_finish = false;
    let mut saw_invalidate_active = false;
    let mut saw_clear_pending = false;

    for _ in 0..ACTION_STEPS {
        let action = any_action();
        let old_latest = latest_gen;
        match action {
            CoreAction::SubmitOutcome(req) => {
                let next_gen = latest_gen.next();
                assert!(next_gen > latest_gen);
                latest_gen = next_gen;

                match core.submit_outcome(req) {
                    CoreSubmission::Started(CoreStart {
                        generation,
                        request,
                    }) => {
                        assert!(active_gen.is_none());
                        assert_eq!(generation, latest_gen);
                        assert_eq!(request, req);
                        active_gen = Some(generation);
                        active_cancelled = false;
                        expected_started += 1;
                        saw_started = true;
                    }
                    CoreSubmission::Superseded {
                        active_generation,
                        cancel_active,
                    } => {
                        let expected_active = active_gen.expect("superseded requires active");
                        assert_eq!(active_generation, expected_active);
                        assert_eq!(cancel_active, !active_cancelled);
                        if !active_cancelled {
                            active_cancelled = true;
                            expected_cancels += 1;
                        }
                        pending = Some((latest_gen, req));
                        saw_superseded = true;
                    }
                }
            }
            CoreAction::Submit(req) => {
                let next_gen = latest_gen.next();
                assert!(next_gen > latest_gen);
                latest_gen = next_gen;

                let started = core.submit(req);
                if active_gen.is_none() {
                    let start = started.expect("idle submit starts");
                    assert_eq!(start.generation, latest_gen);
                    assert_eq!(start.request, req);
                    active_gen = Some(start.generation);
                    active_cancelled = false;
                    expected_started += 1;
                    saw_started = true;
                } else {
                    assert!(started.is_none());
                    if !active_cancelled {
                        active_cancelled = true;
                        expected_cancels += 1;
                    }
                    pending = Some((latest_gen, req));
                    saw_superseded = true;
                }
            }
            CoreAction::FinishCurrent => {
                if let Some(current_active) = active_gen {
                    let promoted = core.finish(current_active);
                    if let Some((pend_gen, pend_req)) = pending.take() {
                        let start = promoted.expect("pending request must be promoted");
                        assert_eq!(start.generation, pend_gen);
                        assert_eq!(start.request, pend_req);
                        active_gen = Some(pend_gen);
                        active_cancelled = false;
                        expected_started += 1;
                        saw_finish_promote = true;
                    } else {
                        assert!(promoted.is_none());
                        active_gen = None;
                        active_cancelled = false;
                        saw_finish_idle = true;
                    }
                } else {
                    assert!(core.finish(latest_gen).is_none());
                }
            }
            CoreAction::FinishArbitrary(raw) => {
                let probe = FlightGeneration::new(raw);
                let promoted = core.finish(probe);
                if Some(probe) == active_gen {
                    if let Some((pend_gen, pend_req)) = pending.take() {
                        let start = promoted.expect("pending request must be promoted");
                        assert_eq!(start.generation, pend_gen);
                        assert_eq!(start.request, pend_req);
                        active_gen = Some(pend_gen);
                        active_cancelled = false;
                        expected_started += 1;
                        saw_finish_promote = true;
                    } else {
                        assert!(promoted.is_none());
                        active_gen = None;
                        active_cancelled = false;
                        saw_finish_idle = true;
                    }
                } else {
                    assert!(promoted.is_none());
                    saw_stale_finish = true;
                }
            }
            CoreAction::Invalidate => {
                let next_gen = latest_gen.next();
                assert!(next_gen > latest_gen);
                latest_gen = next_gen;

                let cancel_active = core.invalidate();
                pending = None;
                if active_gen.is_some() {
                    assert_eq!(cancel_active, !active_cancelled);
                    if !active_cancelled {
                        active_cancelled = true;
                        expected_cancels += 1;
                    }
                    saw_invalidate_active = true;
                } else {
                    assert!(!cancel_active);
                }
            }
            CoreAction::ClearPending => {
                let had_pending = pending.is_some();
                core.clear_pending();
                pending = None;
                if had_pending {
                    saw_clear_pending = true;
                }
            }
        }

        let snap = core.snapshot();
        assert!(snap.active <= 1);
        assert!(snap.pending <= 1);
        assert!(snap.active_high_water <= 1);
        assert!(snap.pending_high_water <= 1);
        assert!(!(snap.pending == 1 && snap.active == 0));
        assert_eq!(snap.active, usize::from(active_gen.is_some()));
        assert_eq!(snap.pending, usize::from(pending.is_some()));
        assert_eq!(snap.started, expected_started);
        assert_eq!(snap.cancellation_requests, expected_cancels);
        assert_eq!(core.has_work(), snap.active == 1);
        assert_eq!(core.active_generation().is_some(), core.has_work());
        assert_eq!(core.active_generation(), active_gen);
        assert_eq!(core.active_is_cancelled(), active_cancelled);
        assert!(core.is_current(latest_gen));
        if latest_gen != old_latest {
            assert!(!core.is_current(old_latest));
        }
    }

    kani::cover!(saw_started);
    kani::cover!(saw_superseded);
    kani::cover!(saw_finish_promote);
    kani::cover!(saw_finish_idle);
    kani::cover!(saw_stale_finish);
    kani::cover!(saw_invalidate_active);
    kani::cover!(saw_clear_pending);
}

/// Pin: if `finish` dropped the `active.generation == generation` check, a stale
/// completion from an older generation would discard the currently active flight.
#[kani::proof]
#[kani::should_panic]
fn finish_without_active_generation_match_drops_active() {
    let mut core: SingleFlightCore<u8, FlightGeneration> = SingleFlightCore::default();
    let first = core.submit(1).expect("first starts");
    assert!(core.submit(2).is_none());
    let second = core.finish(first.generation).expect("second starts");
    assert_eq!(core.active_generation(), Some(second.generation));

    // Broken finish bypassing SingleFlightCore::finish's
    // `active.generation == generation` guard:
    let _stale = first.generation;
    let _ = std::mem::replace(&mut core.state, super::FlightStateCore::Idle);
    assert_eq!(
        core.active_generation(),
        Some(second.generation),
        "stale finish must not retire active flight"
    );
}
