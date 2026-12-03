// SPDX-License-Identifier: GPL-3.0-or-later

//! Two-phase write-ahead tracked rename execution (`PreRename` -> disk rename
//! -> `Committed` -> sequential migration of all six categories).

use std::path::Path;

use lushtext_model::persistence::migration_ledger::{MigrationEntry, MigrationKind};
use lushtext_model::values::{MigrationGeneration, UnixSecs};

use crate::filesystem::{metadata as fs_metadata, types::WriteLabel, write as fs_write};

use super::{
    MigrationDiagnostic, MigrationLedgerError, abort_pre_rename, begin_pre_rename, commit_rename,
    mark_kind_completed, mark_kind_failed_at_limit, migration_operation_lock, run_migration_kind,
};

/// Inputs for one 2-phase write-ahead tracked rename execution.
#[derive(Debug, Clone, Copy)]
pub struct TrackedRenameRequest<'a> {
    /// Application data directory holding `migration-ledger.json` and sidecars.
    pub data_dir: &'a Path,
    /// Source user file or directory path before rename.
    pub old_path: &'a Path,
    /// Target user file or directory path after rename.
    pub new_path: &'a Path,
    /// Sidecar/history/draft/recent kinds to migrate after rename succeeds.
    pub kinds: &'a [MigrationKind],
}

/// Post-rename filesystem durability outcome for a completed [`execute_tracked_rename`].
#[derive(Debug)]
pub enum TrackedRenameDurability {
    /// Disk rename and directory sync completed cleanly.
    Confirmed,
    /// Disk rename succeeded, but trailing parent directory sync failed.
    Unconfirmed(std::io::Error),
}

/// Outcome of a tracked rename whose user file/directory on disk has been renamed.
#[derive(Debug)]
pub struct TrackedRenameOutcome {
    /// Ledger generation allocated before the filesystem rename.
    pub generation: MigrationGeneration,
    /// Filesystem durability status of the disk rename itself.
    pub durability: TrackedRenameDurability,
    /// Per-kind migration failures left pending in the ledger for later retry.
    pub kind_failures: Vec<MigrationDiagnostic>,
    /// Optional warning if promoting `PreRename -> Committed` failed after the rename succeeded.
    pub post_rename_commit_warning: Option<String>,
}

/// Errors returned ONLY when the user file rename itself did NOT happen.
#[derive(Debug, thiserror::Error)]
pub enum TrackedRenameError {
    /// Process-local mutex serializing tracked rename operations was poisoned.
    #[error("migration-operation lock poisoned")]
    OperationLockPoisoned,
    /// Recording the pre-rename write-ahead ledger entry failed; the user file was not touched.
    #[error("failed to record pre-rename ledger entry: {0}")]
    PreRenameLedger(#[source] MigrationLedgerError),
    /// Destination path already exists (or aliases the source); the user file was not touched.
    #[error("destination already exists: {name}")]
    DestinationExists {
        /// Basename of the existing destination target.
        name: String,
    },
    /// Filesystem rename failed before moving the target; the user file was not moved.
    #[error("rename failed: {0}")]
    RenameIo(#[source] std::io::Error),
}

/// Execute a 2-phase write-ahead tracked rename + sequential migration of all
/// requested kinds under `migration_operation_lock`.
///
/// Returns `Err(TrackedRenameError)` **only** when the user file rename itself
/// did not take place (pre-rename ledger error/refusal, destination conflict,
/// or before-rename filesystem error). Once the disk rename succeeds, any
/// post-rename kind or ledger errors stay in the returned
/// [`TrackedRenameOutcome`] so the caller updates open tabs and UI state and
/// can surface diagnostics without pretending the disk rename did not happen.
///
/// # Errors
///
/// Returns [`TrackedRenameError`] if recording `PreRename` fails before touching
/// disk, the destination already exists, or the rename fails before moving.
#[cfg(test)]
pub(super) static CROSS_DEVICE_FILE_FALLBACKS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CrossDevicePolicy {
    Refuse,
    DurableFileFallback,
}

/// Perform an exclusive, crash-safe file/folder rename and migrate all
/// requested sidecar/history/draft/recent kinds under the single global
/// migration-operation critical section.
///
/// # Errors
///
/// Returns [`TrackedRenameError`] if recording `PreRename` fails before touching
/// disk, the destination already exists, or the rename fails before moving.
pub fn execute_tracked_rename(
    request: TrackedRenameRequest<'_>,
) -> Result<TrackedRenameOutcome, TrackedRenameError> {
    execute_tracked_rename_with_policy(request, CrossDevicePolicy::Refuse)
}

pub(super) fn execute_tracked_rename_with_policy(
    request: TrackedRenameRequest<'_>,
    cross_device: CrossDevicePolicy,
) -> Result<TrackedRenameOutcome, TrackedRenameError> {
    let _operation_guard = migration_operation_lock()
        .lock()
        .map_err(|_| TrackedRenameError::OperationLockPoisoned)?;

    let expected_identity = fs_metadata::link_identity(request.old_path).ok().flatten();
    let generation = begin_pre_rename(
        request.data_dir,
        request.old_path,
        request.new_path,
        expected_identity,
        request.kinds,
    )
    .map_err(TrackedRenameError::PreRenameLedger)?;

    let durability = match rename_target_guarded(request.old_path, request.new_path, cross_device) {
        Ok(durability) => durability,
        Err(err) => {
            if let Err(abort_err) = abort_pre_rename(request.data_dir, generation) {
                tracing::warn!(
                    "Failed to abort pre-rename entry {} after rename refusal: {abort_err}",
                    generation.get()
                );
            }
            return Err(err);
        }
    };

    let mut post_rename_commit_warning = None;
    if let Err(err) = commit_rename(request.data_dir, generation) {
        tracing::warn!(
            "Failed to promote pre-rename entry {} to committed after rename: {err}",
            generation.get()
        );
        post_rename_commit_warning = Some(err.to_string());
    }

    let entry = MigrationEntry::new(
        generation,
        request.old_path.to_path_buf(),
        request.new_path.to_path_buf(),
        request.kinds,
        UnixSecs::now(),
    );

    let mut kind_failures = Vec::new();
    for kind in request.kinds {
        match run_migration_kind(request.data_dir, &entry, *kind) {
            Ok(()) => {
                if let Err(err) = mark_kind_completed(request.data_dir, generation, *kind) {
                    tracing::warn!(
                        "Failed to mark {} completed for entry {}: {err}",
                        kind.label(),
                        generation.get()
                    );
                }
            }
            Err(err) => {
                if let Err(ledger_err) =
                    mark_kind_failed_at_limit(request.data_dir, generation, *kind, &err)
                {
                    tracing::warn!(
                        "Failed to record {} failure for entry {}: {ledger_err}",
                        kind.label(),
                        generation.get()
                    );
                }
                kind_failures.push(MigrationDiagnostic {
                    generation,
                    kind: *kind,
                    message: err.to_string(),
                });
            }
        }
    }

    Ok(TrackedRenameOutcome {
        generation,
        durability,
        kind_failures,
        post_rename_commit_warning,
    })
}

pub(super) fn rename_target_guarded(
    old_path: &Path,
    new_path: &Path,
    cross_device: CrossDevicePolicy,
) -> Result<TrackedRenameDurability, TrackedRenameError> {
    let source =
        fs_write::resolve_target_identity(old_path).map_err(TrackedRenameError::RenameIo)?;
    let destination =
        fs_write::resolve_target_identity(new_path).map_err(TrackedRenameError::RenameIo)?;

    let destination_name = || {
        new_path
            .file_name()
            .map_or_default(|name| name.to_string_lossy().into_owned())
    };

    if source == destination {
        return Err(TrackedRenameError::DestinationExists {
            name: destination_name(),
        });
    }

    let (first, second) = if source.as_path() <= destination.as_path() {
        (source, destination)
    } else {
        (destination, source)
    };
    let _first = fs_write::TargetWriteGuard::from_identity(first);
    let _second = fs_write::TargetWriteGuard::from_identity(second);

    match fs_write::rename_durable_no_replace_or_checked(old_path, new_path) {
        Ok(()) => Ok(TrackedRenameDurability::Confirmed),
        Err(fs_write::DurableWriteError::AfterRename(error)) => {
            Ok(TrackedRenameDurability::Unconfirmed(error))
        }
        Err(fs_write::DurableWriteError::BeforeRename(error))
            if error.kind() == std::io::ErrorKind::AlreadyExists =>
        {
            Err(TrackedRenameError::DestinationExists {
                name: destination_name(),
            })
        }
        Err(fs_write::DurableWriteError::BeforeRename(error))
            if matches!(cross_device, CrossDevicePolicy::DurableFileFallback)
                && fs_write::is_cross_device(&error) =>
        {
            if matches!(
                fs_metadata::path_status(new_path),
                Ok(crate::filesystem::types::PathStatus::File
                    | crate::filesystem::types::PathStatus::Directory
                    | crate::filesystem::types::PathStatus::Other)
            ) {
                return Err(TrackedRenameError::DestinationExists {
                    name: destination_name(),
                });
            }
            #[cfg(test)]
            CROSS_DEVICE_FILE_FALLBACKS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            match fs_write::move_durable_no_replace(old_path, new_path, WriteLabel::SIDEBAR_MOVE) {
                Ok(()) => Ok(TrackedRenameDurability::Confirmed),
                Err(move_err) if move_err.kind() == std::io::ErrorKind::AlreadyExists => {
                    Err(TrackedRenameError::DestinationExists {
                        name: destination_name(),
                    })
                }
                Err(move_err) => Err(TrackedRenameError::RenameIo(move_err)),
            }
        }
        Err(fs_write::DurableWriteError::BeforeRename(error)) => {
            Err(TrackedRenameError::RenameIo(error))
        }
    }
}
