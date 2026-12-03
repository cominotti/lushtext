// SPDX-License-Identifier: GPL-3.0-or-later

//! Advisory single-writer lock for the application data directory.
//!
//! Each OS process that owns the primary D-Bus instance holds an exclusive
//! non-blocking `flock` on [`AppDataLocation::InstanceLock`] (`.instance.lock`)
//! for the lifetime of its [`ProcessInstanceLockGuard`]. Two processes sharing
//! the same `LUSHTEXT_DATA_DIR` (for instance, with different `--application-id`
//! flags or after D-Bus name isolation) cannot open the persistence directory
//! concurrently: the second process fails closed with
//! [`InstanceLockError::AlreadyLocked`] before touching any persistence file.
//!
//! Within one OS process, Linux `flock(2)` tracks locks per open file
//! description rather than per PID, so opening `.instance.lock` a second time
//! inside the same process (such as multi-application widget tests) would
//! self-contend. [`acquire_for_process`] shares one `Arc<InstanceLockGuard>` per
//! canonicalized data directory inside the same process while still enforcing
//! OS `flock` exclusion against every external process.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};

pub use crate::filesystem::lock::{InstanceLockError, InstanceLockGuard};
use crate::filesystem::{metadata, mutate};
use crate::persistence::app_data_layout::{AppDataLayout, AppDataLocation};

pub mod policy;

/// Process-scoped RAII lease of [`InstanceLockGuard`] for one `data_dir`.
///
/// The OS `flock` stays held until the last active clone/handle for that
/// canonicalized `data_dir` in this process is dropped; `.instance.lock` is
/// never unlinked on drop.
#[derive(Debug)]
pub struct ProcessInstanceLockGuard {
    guard: Arc<InstanceLockGuard>,
}

impl ProcessInstanceLockGuard {
    /// The path of the locked `.instance.lock` file.
    #[must_use]
    pub fn lock_path(&self) -> &Path {
        self.guard.lock_path()
    }
}

fn process_locks() -> &'static Mutex<HashMap<PathBuf, Weak<InstanceLockGuard>>> {
    static LOCKS: OnceLock<Mutex<HashMap<PathBuf, Weak<InstanceLockGuard>>>> = OnceLock::new();
    LOCKS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Resolve the `.instance.lock` path inside `data_dir`.
#[must_use]
pub fn lock_path(data_dir: &Path) -> PathBuf {
    AppDataLayout::new(data_dir).path(AppDataLocation::InstanceLock)
}

/// Acquire a direct non-blocking OS `flock` on `data_dir/.instance.lock`.
///
/// Always opens a fresh descriptor and attempts `LOCK_EX | LOCK_NB`, so calling
/// this a second time while a guard for the same directory is still alive fails
/// with [`InstanceLockError::AlreadyLocked`] even inside the same OS process.
///
/// # Errors
///
/// Returns [`InstanceLockError::AlreadyLocked`] if another lock guard already
/// holds the file, or [`InstanceLockError::Io`] if creating `data_dir` or
/// locking `.instance.lock` fails.
pub fn acquire(data_dir: &Path) -> Result<InstanceLockGuard, InstanceLockError> {
    let path = lock_path(data_dir);
    mutate::create_dir_all(data_dir).map_err(|source| InstanceLockError::Io {
        path: path.clone(),
        source,
    })?;
    crate::filesystem::lock::try_lock_exclusive(&path)
}

/// Acquire `.instance.lock` for the current OS process, sharing one underlying
/// [`InstanceLockGuard`] across multiple in-process handles targeting the same
/// canonicalized `data_dir` while rejecting every competing OS process.
///
/// # Errors
///
/// Returns [`InstanceLockError::AlreadyLocked`] if another OS process already
/// holds `.instance.lock`, or [`InstanceLockError::Io`] if creating `data_dir`
/// or locking `.instance.lock` fails.
pub fn acquire_for_process(data_dir: &Path) -> Result<ProcessInstanceLockGuard, InstanceLockError> {
    let path = lock_path(data_dir);
    mutate::create_dir_all(data_dir).map_err(|source| InstanceLockError::Io {
        path: path.clone(),
        source,
    })?;
    let key = metadata::canonical_path(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());

    let mut table = process_locks()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    table.retain(|_, weak| weak.strong_count() > 0);

    let existing = table.get(&key).and_then(Weak::upgrade);
    match (policy::process_slot_action(existing.is_some()), existing) {
        (policy::ProcessSlotAction::ReuseExisting, Some(guard)) => {
            Ok(ProcessInstanceLockGuard { guard })
        }
        (policy::ProcessSlotAction::AcquireOsLock, _)
        | (policy::ProcessSlotAction::ReuseExisting, None) => {
            let guard = Arc::new(crate::filesystem::lock::try_lock_exclusive(&path)?);
            table.insert(key, Arc::downgrade(&guard));
            drop(table);
            Ok(ProcessInstanceLockGuard { guard })
        }
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::policy::{
        LockAttemptOutcome, ProcessSlotAction, StartupLockAction, StartupPhase,
        evaluate_startup_lock, process_slot_action,
    };
    use super::*;
    use crate::filesystem::metadata;

    #[test]
    fn direct_acquire_fails_when_already_locked_and_releases_on_drop_without_unlinking() {
        let dir = TempDir::new().expect("temp dir");
        let first = acquire(dir.path()).expect("first lock");
        assert_eq!(first.lock_path(), dir.path().join(".instance.lock"));
        assert!(metadata::exists(first.lock_path()));

        let err = acquire(dir.path()).expect_err("second concurrent lock must fail");
        assert!(matches!(err, InstanceLockError::AlreadyLocked { .. }));

        let lock_file = first.lock_path().to_path_buf();
        drop(first);
        assert!(
            metadata::exists(&lock_file),
            ".instance.lock inode must remain un-unlinked on drop"
        );

        let reacquired = acquire(dir.path()).expect("lock must be re-acquirable after drop");
        drop(reacquired);
    }

    #[test]
    fn process_acquire_shares_same_dir_in_process_and_blocks_direct_contender() {
        let dir = TempDir::new().expect("temp dir");
        let first = acquire_for_process(dir.path()).expect("first process lock");
        let second = acquire_for_process(dir.path()).expect("same-process reuse succeeds");

        let direct_err =
            acquire(dir.path()).expect_err("fresh fd lock must still observe flock held");
        assert!(matches!(
            direct_err,
            InstanceLockError::AlreadyLocked { .. }
        ));

        drop(first);
        let direct_err_still_held =
            acquire(dir.path()).expect_err("second in-process lease still holds flock");
        assert!(matches!(
            direct_err_still_held,
            InstanceLockError::AlreadyLocked { .. }
        ));

        drop(second);
        let reacquired = acquire_for_process(dir.path()).expect("lock available after all drop");
        drop(reacquired);
    }

    #[test]
    fn policy_fails_closed_for_every_non_acquired_post_dbus_outcome() {
        assert_eq!(
            evaluate_startup_lock(StartupPhase::PreDbusPrimary, None),
            StartupLockAction::DoNotTouchLockYet
        );
        assert!(
            !evaluate_startup_lock(StartupPhase::PreDbusPrimary, None).may_mutate_persistence()
        );
        assert_eq!(
            evaluate_startup_lock(
                StartupPhase::PostDbusPrimary,
                Some(LockAttemptOutcome::Acquired)
            ),
            StartupLockAction::ProceedWithPersistence
        );
        assert!(
            evaluate_startup_lock(
                StartupPhase::PostDbusPrimary,
                Some(LockAttemptOutcome::Acquired)
            )
            .may_mutate_persistence()
        );
        for outcome in [
            None,
            Some(LockAttemptOutcome::RefusedAlreadyLocked),
            Some(LockAttemptOutcome::RefusedIoError),
        ] {
            let action = evaluate_startup_lock(StartupPhase::PostDbusPrimary, outcome);
            assert_eq!(
                action,
                StartupLockAction::FailClosedWithoutMutatingPersistence
            );
            assert!(!action.may_mutate_persistence());
        }
        assert_eq!(process_slot_action(true), ProcessSlotAction::ReuseExisting);
        assert_eq!(process_slot_action(false), ProcessSlotAction::AcquireOsLock);
    }
}
