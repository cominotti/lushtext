// SPDX-License-Identifier: GPL-3.0-or-later

//! Non-blocking advisory file locks (`flock`) owned by the filesystem boundary.

use std::path::{Path, PathBuf};

use thiserror::Error;

use super::sys::{self, RawLockError, RawLockHandle};

/// Error returned when acquiring an exclusive advisory lock fails.
#[derive(Debug, Error)]
pub enum InstanceLockError {
    /// Another process already holds an exclusive `flock` on the lockfile.
    #[error("data directory lock {path} is already held by another process")]
    AlreadyLocked {
        /// Path of the contended lockfile.
        path: PathBuf,
    },
    /// Opening or locking the lockfile failed due to an underlying I/O error.
    #[error("failed to acquire data directory lock {path}: {source}")]
    Io {
        /// Path of the lockfile (or its parent directory) that failed.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
}

/// RAII handle holding an exclusive advisory `flock` on a lockfile.
///
/// Dropping the guard closes the underlying file descriptor, releasing the
/// kernel lock without unlinking the lockfile. Leaving the inode in place
/// avoids the classic unlink-vs-lock race where a new process creates a fresh
/// inode while a peer still holds a lock on the unlinked one.
#[derive(Debug)]
pub struct InstanceLockGuard {
    path: PathBuf,
    _handle: RawLockHandle,
}

impl InstanceLockGuard {
    /// The path of the held lockfile.
    #[must_use]
    pub fn lock_path(&self) -> &Path {
        &self.path
    }
}

/// Attempt a non-blocking exclusive advisory lock (`LOCK_EX | LOCK_NB`) on `path`.
///
/// # Errors
///
/// Returns [`InstanceLockError::AlreadyLocked`] if another process holds the
/// lock, or [`InstanceLockError::Io`] if opening or locking `path` fails.
pub fn try_lock_exclusive(path: &Path) -> Result<InstanceLockGuard, InstanceLockError> {
    match sys::try_lock_exclusive(path) {
        Ok(handle) => Ok(InstanceLockGuard {
            path: path.to_path_buf(),
            _handle: handle,
        }),
        Err(RawLockError::AlreadyLocked) => Err(InstanceLockError::AlreadyLocked {
            path: path.to_path_buf(),
        }),
        Err(RawLockError::Io(source)) => Err(InstanceLockError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}
