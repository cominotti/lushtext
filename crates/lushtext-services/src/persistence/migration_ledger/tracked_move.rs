// SPDX-License-Identifier: GPL-3.0-or-later

//! Tracked sidebar file and folder moves built on top of [`super::tracked_rename`].

use std::path::Path;
use thiserror::Error;

use crate::filesystem::write as fs_write;

use super::tracked_rename::{CrossDevicePolicy, execute_tracked_rename_with_policy};
use super::{MigrationKind, TrackedRenameError, TrackedRenameOutcome, TrackedRenameRequest};

/// Kind of filesystem entry moved from the sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveTargetKind {
    /// Regular file move; falls back to [`fs_write::move_durable`] on `EXDEV`.
    File,
    /// Directory move; refuses `EXDEV` rather than copying whole trees across volumes.
    Directory,
}

/// Request to execute an in-app sidebar move with durable sidecar/history migration.
#[derive(Debug, Clone, Copy)]
pub struct TrackedMoveRequest<'a> {
    /// Application data directory holding sidecar and ledger state.
    pub data_dir: &'a Path,
    /// Existing path being moved.
    pub old_path: &'a Path,
    /// Destination path (must not exist yet).
    pub new_path: &'a Path,
    /// Whether the moved entry is a single file or a directory subtree.
    pub kind: MoveTargetKind,
}

impl<'a> TrackedMoveRequest<'a> {
    /// Construct a tracked move request.
    #[must_use]
    pub const fn new(
        data_dir: &'a Path,
        old_path: &'a Path,
        new_path: &'a Path,
        kind: MoveTargetKind,
    ) -> Self {
        Self {
            data_dir,
            old_path,
            new_path,
            kind,
        }
    }
}

/// Pre-move failure that aborted cleanly without partial filesystem mutation.
#[derive(Debug, Error)]
pub enum TrackedMoveError {
    /// Moving a directory across different filesystems is unsupported.
    #[error("moving a folder across different filesystems is not supported")]
    CrossDeviceDirectory,
    /// Underlying tracked rename or ledger pre-flight failure.
    #[error(transparent)]
    Rename(TrackedRenameError),
}

impl From<TrackedRenameError> for TrackedMoveError {
    fn from(error: TrackedRenameError) -> Self {
        Self::Rename(error)
    }
}

/// Execute an in-app move within the tracked rename ledger lifecycle.
///
/// # Errors
///
/// Returns [`TrackedMoveError::CrossDeviceDirectory`] when a directory move hits
/// `EXDEV`, or [`TrackedMoveError::Rename`] when pre-move checks or rename fail.
pub fn execute_tracked_move(
    request: TrackedMoveRequest<'_>,
) -> Result<TrackedRenameOutcome, TrackedMoveError> {
    let cross_device = match request.kind {
        MoveTargetKind::File => CrossDevicePolicy::DurableFileFallback,
        MoveTargetKind::Directory => CrossDevicePolicy::Refuse,
    };
    match execute_tracked_rename_with_policy(
        TrackedRenameRequest {
            data_dir: request.data_dir,
            old_path: request.old_path,
            new_path: request.new_path,
            kinds: &MigrationKind::ALL,
        },
        cross_device,
    ) {
        Ok(outcome) => Ok(outcome),
        Err(TrackedRenameError::RenameIo(ref err))
            if matches!(request.kind, MoveTargetKind::Directory)
                && fs_write::is_cross_device(err) =>
        {
            Err(TrackedMoveError::CrossDeviceDirectory)
        }
        Err(err) => Err(TrackedMoveError::Rename(err)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filesystem::backend_tap::{self, Address, Call, Injected, Injection, ProtocolKind};
    use crate::filesystem::{fixture, metadata as fs_metadata};
    use crate::notes::document_note_service;
    use tempfile::TempDir;

    fn arm_rename_no_replace_cross_device() {
        backend_tap::arm(Injection {
            at: Address::NextInAction {
                kind: ProtocolKind::Rename,
                action: "Rename",
                call: Call::RenameNoReplace,
            },
            error: Injected::CrossDevice,
        });
    }

    #[test]
    fn tracked_move_file_uses_durable_fallback_on_cross_device_and_migrates_sidecars() {
        let dir = TempDir::new().expect("tempdir");
        let data_dir = dir.path().join("data");
        fixture::create_dir_all(&data_dir);
        let src_dir = dir.path().join("src");
        let dst_dir = dir.path().join("dst");
        fixture::create_dir_all(&src_dir);
        fixture::create_dir_all(&dst_dir);
        let old_path = src_dir.join("note.txt");
        let new_path = dst_dir.join("note.txt");
        fixture::write_text(&old_path, "cross device payload\n");
        let note = lushtext_model::persistence::note::RichNoteBody::new("file note\n");
        document_note_service::save_for_path(&data_dir, &old_path, &note).expect("save doc note");

        let before_fallbacks = super::super::tracked_rename::CROSS_DEVICE_FILE_FALLBACKS
            .load(std::sync::atomic::Ordering::SeqCst);
        arm_rename_no_replace_cross_device();
        let outcome = execute_tracked_move(TrackedMoveRequest::new(
            &data_dir,
            &old_path,
            &new_path,
            MoveTargetKind::File,
        ))
        .expect("single-file cross-device fallback should succeed");
        assert!(
            super::super::tracked_rename::CROSS_DEVICE_FILE_FALLBACKS
                .load(std::sync::atomic::Ordering::SeqCst)
                > before_fallbacks,
            "single-file move must actually hit the EXDEV move_durable fallback"
        );
        assert!(outcome.kind_failures.is_empty());
        assert!(!fs_metadata::exists(&old_path));
        assert_eq!(fixture::read_text(&new_path), "cross device payload\n");
        assert_eq!(
            document_note_service::load_for_path(&data_dir, &new_path)
                .expect("load note")
                .map(|doc| doc.note.text),
            Some("file note".to_string())
        );
    }

    #[test]
    fn tracked_move_directory_refuses_cross_device_without_touching_source_or_ledger() {
        let dir = TempDir::new().expect("tempdir");
        let data_dir = dir.path().join("data");
        fixture::create_dir_all(&data_dir);
        let old_dir = dir.path().join("src/folder");
        let dst_dir = dir.path().join("dst/folder");
        fixture::create_dir_all(&old_dir);
        fixture::create_dir_all(&dir.path().join("dst"));
        fixture::write_text(&old_dir.join("a.txt"), "keep me\n");

        arm_rename_no_replace_cross_device();
        let err = execute_tracked_move(TrackedMoveRequest::new(
            &data_dir,
            &old_dir,
            &dst_dir,
            MoveTargetKind::Directory,
        ))
        .expect_err("directory cross-device move must be refused");
        assert!(matches!(err, TrackedMoveError::CrossDeviceDirectory));
        assert!(fs_metadata::exists(&old_dir.join("a.txt")));
        assert!(!fs_metadata::exists(&dst_dir));
        assert!(
            super::super::load_recovering(&data_dir)
                .value
                .entries
                .is_empty()
        );
    }
}
