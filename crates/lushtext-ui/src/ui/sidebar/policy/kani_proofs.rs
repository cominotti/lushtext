// SPDX-License-Identifier: GPL-3.0-or-later

//! Kani proofs over [`super::WorkspacePersistenceState::close_decision`] and
//! in-flight workspace membership tracking (`S5B-4`).
//!
//! Domain: arbitrary generation values (`u64`), optional in-flight save
//! generation, and arbitrary `in_flight_membership_ops: usize`, plus bounded
//! state-machine sequences of `begin_membership_op`, `finish_membership_op`,
//! `request_mutation`, `start`, and `apply_success`.
//!
//! Compiled only under `cfg(kani)`.

use super::{
    WorkspacePersistenceCloseDecision, WorkspacePersistenceGeneration,
    WorkspacePersistenceStartReason, WorkspacePersistenceState, WorkspacePersistenceTerminalEffect,
};

#[kani::proof]
fn close_decision_blocks_immediate_close_while_membership_or_save_pending() {
    let requested = WorkspacePersistenceGeneration(kani::any());
    let durable = WorkspacePersistenceGeneration(kani::any());
    let has_in_flight_save: bool = kani::any();
    let in_flight = has_in_flight_save.then(|| WorkspacePersistenceGeneration(kani::any()));
    let in_flight_membership_ops: usize = kani::any();

    let state = WorkspacePersistenceState {
        requested,
        durable,
        in_flight,
        failed: None,
        in_flight_membership_ops,
    };

    let decision = state.close_decision();

    if let Some(generation) = in_flight {
        assert_eq!(
            decision,
            WorkspacePersistenceCloseDecision::WaitForInFlight(Some(generation))
        );
    } else if in_flight_membership_ops > 0 {
        assert_eq!(
            decision,
            WorkspacePersistenceCloseDecision::WaitForInFlight(None)
        );
    } else if requested == durable {
        assert_eq!(decision, WorkspacePersistenceCloseDecision::Durable);
    } else {
        assert_eq!(
            decision,
            WorkspacePersistenceCloseDecision::StartNow(requested)
        );
    }

    if in_flight.is_some() || in_flight_membership_ops > 0 || requested != durable {
        assert_ne!(decision, WorkspacePersistenceCloseDecision::Durable);
    }

    kani::cover!(decision == WorkspacePersistenceCloseDecision::Durable);
    kani::cover!(matches!(
        decision,
        WorkspacePersistenceCloseDecision::WaitForInFlight(Some(_))
    ));
    kani::cover!(
        decision == WorkspacePersistenceCloseDecision::WaitForInFlight(None)
            && requested == durable
    );
    kani::cover!(
        decision == WorkspacePersistenceCloseDecision::WaitForInFlight(None)
            && requested != durable
    );
    kani::cover!(matches!(
        decision,
        WorkspacePersistenceCloseDecision::StartNow(_)
    ));
}

#[kani::proof]
fn membership_op_and_save_lifecycle_never_permits_premature_close() {
    let mut state = WorkspacePersistenceState::default();
    assert_eq!(
        state.close_decision(),
        WorkspacePersistenceCloseDecision::Durable
    );

    state.begin_membership_op();
    assert_eq!(state.in_flight_membership_ops(), 1);
    assert_eq!(
        state.close_decision(),
        WorkspacePersistenceCloseDecision::WaitForInFlight(None)
    );

    let overlap: bool = kani::any();
    if overlap {
        state.begin_membership_op();
        assert_eq!(state.in_flight_membership_ops(), 2);
        state.finish_membership_op();
        assert_eq!(state.in_flight_membership_ops(), 1);
        assert_eq!(
            state.close_decision(),
            WorkspacePersistenceCloseDecision::WaitForInFlight(None)
        );
    }

    let mutates: bool = kani::any();
    if mutates {
        let generation = state.request_mutation();
        assert_eq!(
            state.close_decision(),
            WorkspacePersistenceCloseDecision::WaitForInFlight(None)
        );
        state.finish_membership_op();
        assert_eq!(state.in_flight_membership_ops(), 0);
        assert_eq!(
            state.close_decision(),
            WorkspacePersistenceCloseDecision::StartNow(generation)
        );
        assert_eq!(
            state.start(WorkspacePersistenceStartReason::CloseFlush),
            Some(generation)
        );
        assert_eq!(
            state.close_decision(),
            WorkspacePersistenceCloseDecision::WaitForInFlight(Some(generation))
        );
        assert_eq!(
            state.apply_success(generation),
            WorkspacePersistenceTerminalEffect::Settled
        );
        assert_eq!(
            state.close_decision(),
            WorkspacePersistenceCloseDecision::Durable
        );
    } else {
        state.finish_membership_op();
        assert_eq!(state.in_flight_membership_ops(), 0);
        assert_eq!(
            state.close_decision(),
            WorkspacePersistenceCloseDecision::Durable
        );
    }

    kani::cover!(overlap && mutates);
    kani::cover!(!overlap && !mutates);
}
