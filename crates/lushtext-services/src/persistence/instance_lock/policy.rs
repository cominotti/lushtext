// SPDX-License-Identifier: GPL-3.0-or-later

//! Pure, `Arc`-free admission policy for `.instance.lock` acquisition and
//! process-local handle sharing.

#[cfg(kani)]
mod kani_proofs;

/// Whether the application is running before or after D-Bus primary ownership
/// has been confirmed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub enum StartupPhase {
    /// Secondary remote activation or pre-registration startup: must not
    /// acquire or refuse the lock.
    PreDbusPrimary,
    /// Primary instance startup (`ApplicationImpl::startup`): must hold the
    /// lock before initializing or mutating persistence.
    PostDbusPrimary,
}

/// Outcome of attempting to acquire `.instance.lock`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub enum LockAttemptOutcome {
    /// Exclusive `flock` succeeded (or an active in-process holder was reused).
    Acquired,
    /// Another OS process already holds `.instance.lock`.
    RefusedAlreadyLocked,
    /// Opening or locking `.instance.lock` failed with an I/O error.
    RefusedIoError,
}

/// Resulting action for application startup after consulting the lock policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartupLockAction {
    /// Do not acquire `.instance.lock` or touch persistence yet.
    DoNotTouchLockYet,
    /// Lock is held; startup may proceed with persistence and window setup.
    ProceedWithPersistence,
    /// Refuse startup immediately without creating, repairing, or sweeping
    /// any persistence state.
    FailClosedWithoutMutatingPersistence,
}

impl StartupLockAction {
    /// Whether persistence directories/files may be mutated after this decision.
    #[must_use]
    pub const fn may_mutate_persistence(self) -> bool {
        matches!(self, Self::ProceedWithPersistence)
    }
}

/// How the process-local slot table resolves an
/// [`super::acquire_for_process`] call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessSlotAction {
    /// Reuse the existing in-process `Arc<InstanceLockGuard>` for this
    /// canonicalized data directory.
    ReuseExisting,
    /// No live holder exists in this process; acquire an OS `flock`.
    AcquireOsLock,
}

/// Decide whether startup may proceed with persistence given the D-Bus
/// primary phase and lock outcome.
#[must_use]
pub const fn evaluate_startup_lock(
    phase: StartupPhase,
    outcome: Option<LockAttemptOutcome>,
) -> StartupLockAction {
    match (phase, outcome) {
        (StartupPhase::PreDbusPrimary, _) => StartupLockAction::DoNotTouchLockYet,
        (StartupPhase::PostDbusPrimary, Some(LockAttemptOutcome::Acquired)) => {
            StartupLockAction::ProceedWithPersistence
        }
        (
            StartupPhase::PostDbusPrimary,
            None
            | Some(LockAttemptOutcome::RefusedAlreadyLocked | LockAttemptOutcome::RefusedIoError),
        ) => StartupLockAction::FailClosedWithoutMutatingPersistence,
    }
}

/// Decide whether [`super::acquire_for_process`] may reuse an existing
/// in-process holder or must acquire a fresh OS `flock`.
#[must_use]
pub const fn process_slot_action(existing_live_holder: bool) -> ProcessSlotAction {
    if existing_live_holder {
        ProcessSlotAction::ReuseExisting
    } else {
        ProcessSlotAction::AcquireOsLock
    }
}
