// SPDX-License-Identifier: GPL-3.0-or-later

//! Kani proofs for the 2-phase write-ahead `migration_ledger::protocol` core.

use super::{
    FileIdentity, KindFailureTransition, KindRetryDisposition, MigrationProtocolModel,
    ModelStepOutcome, PROTOCOL_KIND_COUNT, PathSlot, PreRenamePathObservation, PreRenameResolution,
    ProtoKindStatus, ProtoStage, classify_kind_for_reconcile, next_kind_failure_transition,
    resolve_pre_rename_disk_state,
};

fn any_identity() -> FileIdentity {
    FileIdentity {
        device: kani::any(),
        inode: kani::any(),
    }
}

#[kani::proof]
fn pre_rename_resolution_is_conservative_and_exact() {
    let expected: Option<FileIdentity> = kani::any();
    let old: PreRenamePathObservation = kani::any();
    let new: PreRenamePathObservation = kani::any();

    let res = resolve_pre_rename_disk_state(expected, old, new);

    kani::cover!(res == PreRenameResolution::AbortUnstarted);
    kani::cover!(res == PreRenameResolution::PromoteToCommitted);
    kani::cover!(res == PreRenameResolution::MarkNeedsAttention);

    match res {
        PreRenameResolution::AbortUnstarted => {
            let Some(exp) = expected else {
                panic!("expected_identity must be Some for AbortUnstarted");
            };
            assert_eq!(old, PreRenamePathObservation::Present(Some(exp)));
            assert_eq!(new, PreRenamePathObservation::Missing);
        }
        PreRenameResolution::PromoteToCommitted => {
            let Some(exp) = expected else {
                panic!("expected_identity must be Some for PromoteToCommitted");
            };
            assert_eq!(old, PreRenamePathObservation::Missing);
            assert_eq!(new, PreRenamePathObservation::Present(Some(exp)));
        }
        PreRenameResolution::MarkNeedsAttention => {
            if let Some(exp) = expected {
                let is_abort_shape = old == PreRenamePathObservation::Present(Some(exp))
                    && new == PreRenamePathObservation::Missing;
                let is_promote_shape = old == PreRenamePathObservation::Missing
                    && new == PreRenamePathObservation::Present(Some(exp));
                assert!(!is_abort_shape && !is_promote_shape);
            }
        }
    }
}

#[kani::proof]
fn pre_rename_crash_before_disk_rename_aborts_without_moving_sidecars() {
    let id = any_identity();
    let mut model = MigrationProtocolModel::new_at_a(id, 4);
    assert_eq!(
        model.begin_pre_rename(PathSlot::A, PathSlot::B, false),
        ModelStepOutcome::Ok
    );

    // Crash after PreRename was written, before disk rename executes.
    model.simulate_crash();
    let fail_kind: bool = kani::any();
    assert_eq!(model.reconcile_entry(0, fail_kind), ModelStepOutcome::Ok);

    assert!(model.entries[0].is_none());
    assert_eq!(model.disk_slots[PathSlot::A.index()], Some(id));
    assert_eq!(model.disk_slots[PathSlot::B.index()], None);
    for sidecar in model.sidecars {
        assert_eq!(sidecar, PathSlot::A);
    }
}

#[kani::proof]
#[kani::unwind(8)]
fn pre_rename_crash_after_disk_rename_promotes_and_migrates_all_kinds() {
    let id = any_identity();
    let mut model = MigrationProtocolModel::new_at_a(id, 4);
    assert_eq!(
        model.begin_pre_rename(PathSlot::A, PathSlot::B, false),
        ModelStepOutcome::Ok
    );
    assert_eq!(model.execute_disk_rename(false), ModelStepOutcome::Ok);

    // Crash after disk rename succeeded, before Committed was written.
    model.simulate_crash();
    let fail_kind: bool = kani::any();
    assert_eq!(model.reconcile_entry(0, fail_kind), ModelStepOutcome::Ok);

    assert_eq!(model.disk_slots[PathSlot::A.index()], None);
    assert_eq!(model.disk_slots[PathSlot::B.index()], Some(id));

    if fail_kind {
        let entry = model.entries[0].expect("entry stays pending on kind failure");
        assert_eq!(entry.stage, ProtoStage::Committed);
        for ks in entry.kinds {
            assert_eq!(ks.status, ProtoKindStatus::Pending);
            assert_eq!(ks.attempts, 1);
        }
        for sidecar in model.sidecars {
            assert_eq!(sidecar, PathSlot::A);
        }
    } else {
        assert!(model.entries[0].is_none());
        for sidecar in model.sidecars {
            assert_eq!(sidecar, PathSlot::B);
        }
    }
}

#[kani::proof]
fn pre_rename_ambiguous_disk_state_marks_needs_attention_without_moving() {
    let id = any_identity();
    let other_id = FileIdentity {
        device: id.device,
        inode: id.inode.wrapping_add(1),
    };
    let mut model = MigrationProtocolModel::new_at_a(id, 4);
    assert_eq!(
        model.begin_pre_rename(PathSlot::A, PathSlot::B, false),
        ModelStepOutcome::Ok
    );
    model.simulate_crash();

    // Inject one of three ambiguous disk situations:
    // 0: both A and B exist; 1: neither A nor B exists; 2: B exists with a different inode.
    let mode: u8 = kani::any();
    kani::assume(mode < 3);
    if mode == 0 {
        model.disk_slots[PathSlot::B.index()] = Some(other_id);
    } else if mode == 1 {
        model.disk_slots[PathSlot::A.index()] = None;
        model.disk_slots[PathSlot::B.index()] = None;
    } else {
        model.disk_slots[PathSlot::A.index()] = None;
        model.disk_slots[PathSlot::B.index()] = Some(other_id);
    }

    assert_eq!(model.reconcile_entry(0, false), ModelStepOutcome::Ok);
    let entry = model.entries[0].expect("ambiguous PreRename must remain NeedsAttention");
    assert!(matches!(entry.stage, ProtoStage::NeedsAttention { .. }));
    for sidecar in model.sidecars {
        assert_eq!(sidecar, PathSlot::A);
    }
}

#[kani::proof]
#[kani::unwind(10)]
fn sequential_renames_a_to_b_to_c_never_strand_sidecars_at_b() {
    let id = any_identity();
    let mut model = MigrationProtocolModel::new_at_a(id, 4);

    // Phase 1: A -> B begins under migration_operation_lock.
    assert_eq!(
        model.begin_pre_rename(PathSlot::A, PathSlot::B, false),
        ModelStepOutcome::Ok
    );
    // Any concurrent B -> C while A -> B holds the operation lock is serialized/rejected.
    assert_eq!(
        model.begin_pre_rename(PathSlot::B, PathSlot::C, false),
        ModelStepOutcome::BusyOperationLock
    );

    assert_eq!(model.execute_disk_rename(false), ModelStepOutcome::Ok);
    assert_eq!(model.commit_rename(false), ModelStepOutcome::Ok);

    // Complete k kinds (`0..=6`) before crashing, then reconcile the rest.
    let prefix_kinds: usize = kani::any();
    kani::assume(prefix_kinds <= PROTOCOL_KIND_COUNT);
    let mut i = 0;
    while i < prefix_kinds {
        assert_eq!(model.step_next_kind(false), ModelStepOutcome::Ok);
        i += 1;
    }

    if prefix_kinds < PROTOCOL_KIND_COUNT {
        // B -> C still cannot preempt A -> B while A -> B holds the lock.
        assert_eq!(
            model.begin_pre_rename(PathSlot::B, PathSlot::C, false),
            ModelStepOutcome::BusyOperationLock
        );
        // Crash mid-migration and recover via startup reconcile.
        model.simulate_crash();
        assert_eq!(model.reconcile_entry(0, false), ModelStepOutcome::Ok);
    }

    // All 6 kinds of A -> B are now at B and the A -> B ledger entry is retired.
    assert!(model.entries[0].is_none());
    for sidecar in model.sidecars {
        assert_eq!(sidecar, PathSlot::B);
    }

    // Phase 2: B -> C executes cleanly under the same protocol.
    assert_eq!(
        model.begin_pre_rename(PathSlot::B, PathSlot::C, false),
        ModelStepOutcome::Ok
    );
    assert_eq!(model.execute_disk_rename(false), ModelStepOutcome::Ok);
    assert_eq!(model.commit_rename(false), ModelStepOutcome::Ok);
    let mut j = 0;
    while j < PROTOCOL_KIND_COUNT {
        assert_eq!(model.step_next_kind(false), ModelStepOutcome::Ok);
        j += 1;
    }

    assert!(model.entries[0].is_none() && model.entries[1].is_none());
    assert_eq!(model.disk_slots[PathSlot::C.index()], Some(id));
    for sidecar in model.sidecars {
        assert_eq!(sidecar, PathSlot::C);
    }
}

#[kani::proof]
#[kani::unwind(8)]
fn exhausted_kind_transitions_at_limit_and_recovers_on_retry_or_dismiss() {
    let current_attempts: u32 = kani::any();
    kani::assume(current_attempts <= 4);
    let transition = next_kind_failure_transition(current_attempts, 4);
    if current_attempts + 1 >= 4 {
        assert_eq!(
            transition,
            KindFailureTransition::BecomeExhausted {
                attempts: current_attempts + 1
            }
        );
    } else {
        assert_eq!(
            transition,
            KindFailureTransition::StayPending {
                attempts: current_attempts + 1
            }
        );
    }

    // Exercise the full Exhausted -> Retry / Dismiss lifecycle on the model.
    let id = any_identity();
    let mut model = MigrationProtocolModel::new_at_a(id, 4);
    assert_eq!(
        model.begin_pre_rename(PathSlot::A, PathSlot::B, false),
        ModelStepOutcome::Ok
    );
    assert_eq!(model.execute_disk_rename(false), ModelStepOutcome::Ok);
    assert_eq!(model.commit_rename(false), ModelStepOutcome::Ok);
    let mut i = 0;
    while i < PROTOCOL_KIND_COUNT {
        assert_eq!(model.step_next_kind(true), ModelStepOutcome::Ok);
        i += 1;
    }

    // Three startup reconcile failures push attempts from 1 -> 2 -> 3 -> 4 (Exhausted).
    assert_eq!(model.reconcile_entry(0, true), ModelStepOutcome::Ok);
    assert_eq!(model.reconcile_entry(0, true), ModelStepOutcome::Ok);
    assert_eq!(model.reconcile_entry(0, true), ModelStepOutcome::Ok);

    let entry = model.entries[0].expect("exhausted entry remains persisted");
    for ks in entry.kinds {
        assert_eq!(ks.status, ProtoKindStatus::Exhausted);
        assert_eq!(ks.attempts, 4);
        assert_eq!(
            classify_kind_for_reconcile(ks.status, ks.attempts, 4),
            KindRetryDisposition::AlreadyExhausted
        );
    }

    // Automatic reconcile no longer retries Exhausted kinds.
    assert_eq!(model.reconcile_entry(0, false), ModelStepOutcome::Ok);
    for sidecar in model.sidecars {
        assert_eq!(sidecar, PathSlot::A);
    }

    // Explicit Retry resets attempts and completes migration; Dismiss clears the entry.
    let do_retry: bool = kani::any();
    if do_retry {
        assert_eq!(model.retry_entry(0, false), ModelStepOutcome::Ok);
        assert!(model.entries[0].is_none());
        for sidecar in model.sidecars {
            assert_eq!(sidecar, PathSlot::B);
        }
    } else {
        assert_eq!(model.dismiss_entry(0), ModelStepOutcome::Ok);
        assert!(model.entries[0].is_none());
    }
}

#[kani::proof]
#[kani::should_panic]
fn unconditional_pre_rename_promotion_strands_sidecars_on_pre_rename_crash() {
    let id = any_identity();
    let mut model = MigrationProtocolModel::new_at_a(id, 4);
    assert_eq!(
        model.begin_pre_rename(PathSlot::A, PathSlot::B, false),
        ModelStepOutcome::Ok
    );
    // Crash BEFORE execute_disk_rename: file is still at A.
    model.simulate_crash();

    // Buggy mutant: blindly treat PreRename as Committed without consulting `resolve_pre_rename_disk_state`.
    if let Some(ref mut entry) = model.entries[0] {
        entry.stage = ProtoStage::Committed;
    }
    let _ = model.reconcile_entry(0, false);

    // Sidecars must never move to B when the file itself is still at A.
    assert_eq!(model.sidecars[0], PathSlot::A);
}
