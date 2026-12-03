// SPDX-License-Identifier: GPL-3.0-or-later

//! Kani proofs for the pure `.instance.lock` startup and sharing policy.
//!
//! Compiled only under `cfg(kani)` (`invowk cmd kani`).

use super::{
    LockAttemptOutcome, ProcessSlotAction, StartupLockAction, StartupPhase, evaluate_startup_lock,
    process_slot_action,
};

#[kani::proof]
fn startup_lock_policy_fails_closed_unless_post_dbus_primary_and_acquired() {
    let phase: StartupPhase = kani::any();
    let outcome: Option<LockAttemptOutcome> = kani::any();

    let action = evaluate_startup_lock(phase, outcome);
    match phase {
        StartupPhase::PreDbusPrimary => {
            assert_eq!(action, StartupLockAction::DoNotTouchLockYet);
            assert!(!action.may_mutate_persistence());
        }
        StartupPhase::PostDbusPrimary => {
            let acquired = matches!(outcome, Some(LockAttemptOutcome::Acquired));
            assert_eq!(action.may_mutate_persistence(), acquired);
            if acquired {
                assert_eq!(action, StartupLockAction::ProceedWithPersistence);
            } else {
                assert_eq!(
                    action,
                    StartupLockAction::FailClosedWithoutMutatingPersistence
                );
            }
        }
    }

    kani::cover!(action == StartupLockAction::DoNotTouchLockYet);
    kani::cover!(action == StartupLockAction::ProceedWithPersistence);
    kani::cover!(action == StartupLockAction::FailClosedWithoutMutatingPersistence);
}

#[kani::proof]
fn process_slot_policy_only_reuses_live_holder() {
    let live_holder: bool = kani::any();
    let action = process_slot_action(live_holder);
    assert_eq!(action == ProcessSlotAction::ReuseExisting, live_holder);
    assert_eq!(action == ProcessSlotAction::AcquireOsLock, !live_holder);

    kani::cover!(action == ProcessSlotAction::ReuseExisting);
    kani::cover!(action == ProcessSlotAction::AcquireOsLock);
}
