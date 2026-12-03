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
    DestinationRelation, DestinationTargetState, MoveEntryKind, MoveSourceScope, MoveTargetFacts,
    MoveTargetVerdict, WorkspacePersistenceCloseDecision, WorkspacePersistenceGeneration,
    WorkspacePersistenceStartReason, WorkspacePersistenceState, WorkspacePersistenceTerminalEffect,
    move_target_disposition,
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

fn any_move_target_facts() -> MoveTargetFacts {
    let source_scope = if kani::any::<bool>() {
        MoveSourceScope::TopLevelFolder
    } else {
        MoveSourceScope::NestedWorkspaceItem
    };
    let entry_kind = if kani::any::<bool>() {
        MoveEntryKind::File
    } else {
        MoveEntryKind::Directory
    };
    let relation = match kani::any::<u8>() % 3 {
        0 => DestinationRelation::DistinctFolder,
        1 => DestinationRelation::SameParent,
        _ => DestinationRelation::SelfOrDescendant,
    };
    let target_state = match kani::any::<u8>() % 3 {
        0 => DestinationTargetState::FreeSameFilesystem,
        1 => DestinationTargetState::FreeCrossDevice,
        _ => DestinationTargetState::Occupied,
    };
    MoveTargetFacts {
        source_scope,
        entry_kind,
        relation,
        target_state,
    }
}

#[kani::proof]
fn move_target_refuses_roots_cycles_collisions_and_cross_device_dirs() {
    let facts = any_move_target_facts();
    let verdict = move_target_disposition(facts);
    let invalid = matches!(facts.source_scope, MoveSourceScope::TopLevelFolder)
        || !matches!(facts.relation, DestinationRelation::DistinctFolder)
        || matches!(facts.target_state, DestinationTargetState::Occupied)
        || (matches!(facts.entry_kind, MoveEntryKind::Directory)
            && matches!(facts.target_state, DestinationTargetState::FreeCrossDevice));
    assert_eq!(matches!(verdict, MoveTargetVerdict::Refuse(_)), invalid);
    kani::cover!(verdict == MoveTargetVerdict::AllowSameFilesystem);
    kani::cover!(verdict == MoveTargetVerdict::AllowCrossDeviceFile);
    kani::cover!(matches!(verdict, MoveTargetVerdict::Refuse(_)));
}
