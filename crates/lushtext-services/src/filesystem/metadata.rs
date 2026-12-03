// SPDX-License-Identifier: GPL-3.0-or-later

//! Metadata and identity queries for filesystem callers.
//!
//! These helpers gather common facts in one place so callers do not need to mix
//! direct metadata reads, canonicalization, and mtime conversion by hand.

use std::path::{Path, PathBuf};

use super::sys;
use super::types::{
    FileFacts, FileIdentity, FileKind, FilePlatformStat, FileTimestamp, PathStatus,
};

/// Read coarse metadata facts for `path`.
///
/// # Errors
///
/// Returns an error when the target metadata cannot be read.
pub fn file_facts(path: &Path) -> std::io::Result<FileFacts> {
    let metadata = sys::metadata(path)?;
    Ok(FileFacts {
        path: path.to_path_buf(),
        canonical_path: sys::canonicalize(path).ok(),
        kind: kind_from_metadata(&metadata),
        byte_size: sys::descriptor_file_len(path).unwrap_or(metadata.len()),
        stat: FilePlatformStat {
            modified_at: modified_at(&metadata),
            identity: sys::file_identity(&metadata),
        },
    })
}

/// Read kind, size, modification time, and identity for `path` from one
/// metadata call.
///
/// The cheap form of [`file_facts`] for callers scanning many entries: it
/// does not canonicalize (`canonical_path` is always `None`) and takes the
/// size from that same metadata.
///
/// # Errors
///
/// Returns an error when the target metadata cannot be read.
pub fn file_stat(path: &Path) -> std::io::Result<FileFacts> {
    let metadata = sys::metadata(path)?;
    Ok(FileFacts {
        path: path.to_path_buf(),
        canonical_path: None,
        kind: kind_from_metadata(&metadata),
        byte_size: metadata.len(),
        stat: FilePlatformStat {
            modified_at: modified_at(&metadata),
            identity: sys::file_identity(&metadata),
        },
    })
}

/// Read only existence and coarse kind for `path`.
///
/// Missing paths are reported as [`PathStatus::Missing`]; other metadata
/// failures are returned so callers can decide whether to surface them.
///
/// # Errors
///
/// Returns an error when the platform reports a metadata failure other than
/// the target being absent.
pub fn path_status(path: &Path) -> std::io::Result<PathStatus> {
    match sys::metadata(path) {
        Ok(metadata) => Ok(PathStatus::from(kind_from_metadata(&metadata))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(PathStatus::Missing),
        Err(error) => Err(error),
    }
}

/// Return whether `path` currently exists, treating metadata errors as absent.
///
/// Use [`path_status`] when the caller must distinguish missing paths from
/// permission, parent, or other platform errors.
#[must_use]
pub fn exists(path: &Path) -> bool {
    sys::path_exists(path)
}

/// Canonicalize a path through the filesystem boundary.
///
/// # Errors
///
/// Returns an error when the path cannot be resolved by the platform.
pub fn canonical_path(path: &Path) -> std::io::Result<PathBuf> {
    sys::canonicalize(path)
}

/// Whether a path itself (not following symlinks) is a symbolic link.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SymlinkStatus {
    /// Target path is not a symbolic link.
    NotSymlink,
    /// Target path itself is a symbolic link.
    Symlink,
}

impl SymlinkStatus {
    /// Whether this entry is a symbolic link.
    #[must_use]
    pub const fn is_symlink(self) -> bool {
        matches!(self, Self::Symlink)
    }
}

/// Inspect whether `path` itself is a symbolic link.
///
/// # Errors
///
/// Returns an error when the path cannot be inspected.
pub fn symlink_status(path: &Path) -> std::io::Result<SymlinkStatus> {
    sys::symlink_metadata(path).map(|metadata| {
        if metadata.file_type().is_symlink() {
            SymlinkStatus::Symlink
        } else {
            SymlinkStatus::NotSymlink
        }
    })
}

/// Return a file's Unix mode bits for tests and metadata-preservation checks.
///
/// # Errors
///
/// Returns an error when mode bits are unavailable or the path cannot be read.
pub fn mode(path: &Path) -> std::io::Result<u32> {
    sys::mode(path)
}

/// Return a file's Unix inode for tests that verify identity preservation.
///
/// # Errors
///
/// Returns an error when inode identity is unavailable or the path cannot be read.
pub fn inode(path: &Path) -> std::io::Result<u64> {
    sys::inode(path)
}

/// Identity of the entry itself, not of a symlink's target.
///
/// Use this when the object being identified is the directory entry the user pointed
/// at — a confirmed delete, for example. `inode` follows the link, so a dangling
/// symlink has no identity under it and any identity check would refuse forever.
///
/// # Errors
///
/// Returns the platform error when the entry cannot be inspected — including when it
/// does not exist — or `Unsupported` on non-Unix targets.
pub fn link_inode(path: &Path) -> std::io::Result<u64> {
    sys::link_inode(path)
}

/// Device and inode identity of `path` itself, without following a final symlink (`lstat`).
///
/// # Errors
///
/// Returns the platform error when the entry cannot be inspected (including
/// `NotFound` when absent).
pub fn link_identity(path: &Path) -> std::io::Result<Option<FileIdentity>> {
    sys::link_identity(path)
}

pub(crate) fn modified_at(metadata: &sys::Metadata) -> Option<FileTimestamp> {
    metadata
        .modified()
        .ok()
        .and_then(FileTimestamp::from_system_time)
}

pub(crate) fn kind_from_metadata(metadata: &sys::Metadata) -> FileKind {
    let file_type = metadata.file_type();
    if file_type.is_file() {
        FileKind::File
    } else if file_type.is_dir() {
        FileKind::Directory
    } else {
        FileKind::Other
    }
}

#[cfg(any(test, feature = "test-utils"))]
thread_local! {
    static TEST_FREE_SPACE: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

/// Bytes an unprivileged process may still write on the filesystem holding
/// `path`, from `statvfs` (`f_bavail * f_frsize`).
///
/// Callers treat an error as "unknown" and rely on a failing write being
/// classified before its rename.
///
/// # Errors
///
/// Returns the platform's error, or `Unsupported` where no probe exists.
pub fn free_space(path: &Path) -> std::io::Result<u64> {
    #[cfg(any(test, feature = "test-utils"))]
    if let Some(fake) = TEST_FREE_SPACE.with(std::cell::Cell::get) {
        return Ok(fake);
    }
    sys::free_space(path)
}

/// Restores the real free-space probe on this thread when dropped.
#[cfg(any(test, feature = "test-utils"))]
#[must_use = "dropping the guard restores the real probe at once"]
pub struct FakeFreeSpaceGuard {
    previous: Option<u64>,
}

#[cfg(any(test, feature = "test-utils"))]
impl Drop for FakeFreeSpaceGuard {
    fn drop(&mut self) {
        TEST_FREE_SPACE.with(|cell| cell.set(self.previous));
    }
}

/// Make [`free_space`] report `bytes` on this thread until the guard drops.
#[cfg(any(test, feature = "test-utils"))]
pub fn fake_free_space_for_test(bytes: u64) -> FakeFreeSpaceGuard {
    FakeFreeSpaceGuard {
        previous: TEST_FREE_SPACE.with(|cell| cell.replace(Some(bytes))),
    }
}
