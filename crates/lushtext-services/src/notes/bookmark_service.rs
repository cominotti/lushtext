// SPDX-License-Identifier: GPL-3.0-or-later

//! Bookmark sidecar persistence and workspace listing helpers.
//!
//! This service owns the filesystem-facing bookmark workflow: resolve a stable
//! canonical-path identity, load/save sidecar JSON, migrate records after
//! in-app renames, and collect bookmark rows for browse surfaces.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

#[cfg(test)]
use crate::filesystem::write as fs_write;
use crate::filesystem::{
    DirectoryScanPolicy, metadata as fs_metadata, mutate as fs_mutate, tree as fs_tree,
};
use crate::persistence::app_data_layout::{AppDataLayout, AppDataLocation};
use lushtext_model::persistence::bookmark::{BookmarkDocument, BookmarkId, BookmarkRecord};
use lushtext_model::persistence::sidecar_identity::DocumentSidecarIdentity;
#[cfg(feature = "test-utils")]
use std::collections::HashMap;
#[cfg(feature = "test-utils")]
use std::sync::{Mutex, OnceLock};

use crate::notes::note_storage::{self, NoteStorageError};
use crate::persistence::recovery_metadata::{
    RecoveryDiagnostic, RecoveryMetadataClass, RecoveryMetadataError,
};

/// Typed errors returned by bookmark sidecar persistence and workspace listing operations.
#[derive(Debug, thiserror::Error)]
pub enum BookmarkServiceError {
    /// Resolving the canonical identity for a bookmarked document failed.
    #[error("failed to canonicalize {}: {source}", path.display())]
    Canonicalize {
        /// Saved document path that could not be canonicalized.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// Recovery-aware metadata validation or durable replacement failed.
    #[error(transparent)]
    Recovery(#[from] RecoveryMetadataError),
    /// Deleting an empty or superseded bookmark sidecar failed.
    #[error("failed to delete bookmark sidecar {}: {source}", path.display())]
    DeleteSidecar {
        /// Bookmark sidecar file path that could not be deleted.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// Deleting an obsolete bookmark sidecar after migration failed.
    #[error("failed to delete obsolete bookmark sidecar {}: {source}", path.display())]
    DeleteObsoleteSidecar {
        /// Obsolete sidecar file path that could not be removed.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// Inspecting the bookmark sidecar directory failed.
    #[error("failed to inspect {}: {source}", path.display())]
    InspectDir {
        /// Bookmark sidecar directory path that could not be inspected.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// Scanning the bookmark sidecar directory failed.
    #[error("failed to read {}: {source}", path.display())]
    ScanDir {
        /// Bookmark sidecar directory path that could not be scanned.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// One or more bookmark sidecars could not be migrated during a rename pass.
    #[error("{failures} bookmark sidecar(s) could not be migrated; {migrated} succeeded")]
    IncompleteMigration {
        /// Number of bookmark sidecars that failed migration.
        failures: usize,
        /// Number of bookmark sidecars that succeeded.
        migrated: usize,
    },
    /// Injected test-only bookmark persistence failure.
    #[cfg(feature = "test-utils")]
    #[error("injected bookmark persistence failure ({remaining} remaining)")]
    InjectedSaveFailure {
        /// Remaining injected failures armed for this sidecar path.
        remaining: u32,
    },
}

impl From<NoteStorageError> for BookmarkServiceError {
    fn from(error: NoteStorageError) -> Self {
        match error {
            NoteStorageError::Canonicalize { path, source } => Self::Canonicalize { path, source },
            NoteStorageError::IncompleteMigration {
                failures, migrated, ..
            } => Self::IncompleteMigration { failures, migrated },
            NoteStorageError::Recovery(source) => Self::Recovery(source),
        }
    }
}

/// Lightweight workspace-facing bookmark row for browse dialogs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceBookmark {
    /// Path of the bookmarked file.
    pub path: PathBuf,
    /// Bookmark identity for label editing and row activation.
    pub bookmark_id: BookmarkId,
    /// Zero-based line number used for editor navigation.
    pub line: u32,
    /// Optional label shown in the bookmark list.
    pub label: Option<String>,
}

/// Workspace bookmark rows plus diagnostics for sidecars skipped during listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceBookmarkListing {
    /// Bookmark rows safe to display in browse surfaces.
    pub bookmarks: Vec<WorkspaceBookmark>,
    /// Recovery diagnostics for malformed or unreadable bookmark sidecars.
    pub diagnostics: Vec<RecoveryDiagnostic>,
}

impl WorkspaceBookmark {
    /// Human-friendly title used in bookmark rows.
    #[must_use]
    pub fn display_label(&self) -> String {
        self.label
            .clone()
            .unwrap_or_else(|| format!("Line {}", self.line.saturating_add(1)))
    }
}

/// Resolve the bookmark sidecar directory under the app data home.
#[must_use]
pub fn bookmarks_dir(data_dir: &Path) -> PathBuf {
    AppDataLayout::new(data_dir).path(AppDataLocation::Bookmarks)
}

/// Resolve the stable identity for a saved document path.
///
/// # Errors
///
/// Returns an error if the path cannot be canonicalized.
pub fn resolve_document_identity(
    path: &Path,
) -> Result<DocumentSidecarIdentity, BookmarkServiceError> {
    Ok(note_storage::resolve_document_identity(path)?)
}

/// Load bookmarks for a saved file, returning an empty document if no sidecar exists yet.
///
/// # Errors
///
/// Returns an error if the document identity cannot be resolved. Malformed or
/// unreadable sidecars are preserved through recovery diagnostics and treated
/// as absent.
pub fn load_for_path(
    data_dir: &Path,
    path: &Path,
) -> Result<BookmarkDocument, BookmarkServiceError> {
    let identity = resolve_document_identity(path)?;
    Ok(load_for_identity(data_dir, identity))
}

fn load_for_identity(data_dir: &Path, identity: DocumentSidecarIdentity) -> BookmarkDocument {
    let filename = note_storage::sidecar_filename(&identity.sidecar_id);
    let path = bookmarks_dir(data_dir).join(&filename);
    let load = note_storage::load_json_file_recovering::<BookmarkDocument>(
        data_dir,
        &path,
        RecoveryMetadataClass::BookmarkSidecar,
    );
    note_storage::trace_recovery_diagnostics(&load.diagnostics);
    match load.value {
        Some(mut document) => {
            document.sort_stable();
            document
        }
        None => BookmarkDocument::empty(identity),
    }
}

/// Save bookmarks for a document path. Empty bookmark sets delete the sidecar file.
///
/// # Errors
///
/// Returns an error if the document identity cannot be resolved or the sidecar
/// cannot be written or deleted.
pub fn save_for_path(
    data_dir: &Path,
    path: &Path,
    bookmarks: &[BookmarkRecord],
) -> Result<DocumentSidecarIdentity, BookmarkServiceError> {
    let identity = resolve_document_identity(path)?;
    save_document(
        data_dir,
        BookmarkDocument {
            identity: identity.clone(),
            bookmarks: bookmarks.to_vec(),
        },
    )?;
    Ok(identity)
}

/// One armed bookmark-save fault, keyed by the sidecar path it applies to.
#[cfg(feature = "test-utils")]
fn bookmark_save_faults_for_test() -> &'static Mutex<HashMap<PathBuf, u32>> {
    static FAULTS: OnceLock<Mutex<HashMap<PathBuf, u32>>> = OnceLock::new();
    FAULTS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Cleanup ownership for one armed bookmark-save fault registration.
///
/// Dropping the guard removes any unconsumed failures, so a test that arms the
/// seam and fails early cannot leak them into a later save of the same sidecar in
/// this process. Keyed by sidecar path and returning cleanup ownership, per the
/// filesystem fault-seam rule: no process-global slot a parallel test can consume.
#[cfg(feature = "test-utils")]
#[must_use = "dropping the guard immediately would disarm the fault"]
pub struct BookmarkSaveFaultGuard {
    path: PathBuf,
}

#[cfg(feature = "test-utils")]
impl Drop for BookmarkSaveFaultGuard {
    fn drop(&mut self) {
        bookmark_save_faults_for_test()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.path);
    }
}

/// Fail the next `failures` bookmark sidecar writes for one document path.
///
/// **One counted actuation-adjacent seam, justified individually.** The bookmark
/// write's bounded failure retry (`policy::MAX_BOOKMARK_SAVE_ATTEMPTS`) has no
/// other reachable trigger: the write only fails when the filesystem refuses it,
/// and a widget test cannot make an isolated tempdir refuse a small JSON write
/// without either running as an unprivileged user (CI containers run as root, so
/// mode bits do not fail) or corrupting the data directory. Without this the
/// retry mechanism could only be tested by pinning its constant — which is what
/// the reviewer correctly called insufficient.
///
/// # Panics
///
/// Panics when `path` has no resolvable document identity. Test-only: a fault
/// armed against an unresolvable path would silently never fire, which is worse
/// than failing loudly in the test that armed it.
#[cfg(feature = "test-utils")]
pub fn fail_next_saves_for_path_for_test(
    data_dir: &Path,
    path: &Path,
    failures: u32,
) -> BookmarkSaveFaultGuard {
    let identity = note_storage::resolve_document_identity(path)
        .expect("bookmark fault seam needs a resolvable document identity");
    let sidecar =
        bookmarks_dir(data_dir).join(note_storage::sidecar_filename(&identity.sidecar_id));
    bookmark_save_faults_for_test()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(sidecar.clone(), failures);
    BookmarkSaveFaultGuard { path: sidecar }
}

/// Return how many injected bookmark-save failures remain for one sidecar path.
#[cfg(feature = "test-utils")]
#[must_use]
pub fn pending_save_failures_for_path_for_test(data_dir: &Path, path: &Path) -> u32 {
    let Ok(identity) = note_storage::resolve_document_identity(path) else {
        return 0;
    };
    let sidecar =
        bookmarks_dir(data_dir).join(note_storage::sidecar_filename(&identity.sidecar_id));
    bookmark_save_faults_for_test()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&sidecar)
        .copied()
        .unwrap_or(0)
}

/// Save a fully shaped bookmark document.
///
/// Coordinates whole-sidecar writes against each other through the shared target
/// write guard. This write replaces the **entire** document and deletes the file
/// when the set is empty, so two writers for the same sidecar are not merely
/// racing bytes: a later-issued write that lands first is silently reverted by an
/// older one, and the bookmark the user just added disappears. The window is real
/// — persistence is debounced on a worker while the close path flushes
/// synchronously on the GTK thread.
///
/// # Errors
///
/// Returns an error when the sidecar cannot be written or, for an empty bookmark
/// set, cannot be deleted.
pub fn save_document(
    data_dir: &Path,
    mut document: BookmarkDocument,
) -> Result<(), BookmarkServiceError> {
    document.sort_stable();

    let path = bookmarks_dir(data_dir).join(note_storage::sidecar_filename(
        &document.identity.sidecar_id,
    ));
    let _guard = if document.bookmarks.is_empty() {
        crate::persistence::recovery_metadata::acquire_existing_parent_target_guard(&path)?
    } else {
        Some(crate::persistence::recovery_metadata::acquire_guarded_parent_and_target(&path)?)
    };
    save_document_guarded(data_dir, &path, document)
}

fn save_document_guarded(
    data_dir: &Path,
    path: &Path,
    mut document: BookmarkDocument,
) -> Result<(), BookmarkServiceError> {
    document.sort_stable();

    #[cfg(feature = "test-utils")]
    {
        let mut faults = bookmark_save_faults_for_test()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(remaining) = faults.get_mut(path)
            && *remaining > 0
        {
            *remaining -= 1;
            let left = *remaining;
            drop(faults);
            return Err(BookmarkServiceError::InjectedSaveFailure { remaining: left });
        }
    }

    if document.bookmarks.is_empty() {
        return delete_sidecar_file(data_dir, &document.identity);
    }

    Ok(note_storage::save_json_file_recovering(
        data_dir,
        path,
        RecoveryMetadataClass::BookmarkSidecar,
        &document,
    )?)
}

/// Delete the bookmark sidecar for a saved file path if it exists.
///
/// # Errors
///
/// Returns an error if the document identity cannot be resolved or an existing
/// sidecar cannot be deleted.
pub fn delete_for_path(data_dir: &Path, path: &Path) -> Result<(), BookmarkServiceError> {
    let identity = resolve_document_identity(path)?;
    delete_sidecar_file(data_dir, &identity)
}

fn delete_sidecar_file(
    data_dir: &Path,
    identity: &DocumentSidecarIdentity,
) -> Result<(), BookmarkServiceError> {
    let path = bookmarks_dir(data_dir).join(note_storage::sidecar_filename(&identity.sidecar_id));
    fs_mutate::remove_file_if_exists(&path)
        .map_err(|source| BookmarkServiceError::DeleteSidecar { path, source })?;
    Ok(())
}

/// Delete one orphaned bookmark sidecar file directly by `sidecar_id`.
pub(crate) fn delete_sidecar_by_id(
    data_dir: &Path,
    sidecar_id: &lushtext_model::values::SidecarId,
) -> Result<(), BookmarkServiceError> {
    let path = bookmarks_dir(data_dir).join(note_storage::sidecar_filename(sidecar_id));
    fs_mutate::remove_file_if_exists(&path)
        .map_err(|source| BookmarkServiceError::DeleteSidecar { path, source })?;
    Ok(())
}

/// Explicitly relink one orphaned bookmark sidecar to `new_path` under `TargetWriteGuard`.
pub(crate) fn relink_sidecar_by_id(
    data_dir: &Path,
    source_sidecar_id: &lushtext_model::values::SidecarId,
    new_path: &Path,
) -> Result<lushtext_model::values::SidecarId, BookmarkServiceError> {
    let dir = bookmarks_dir(data_dir);
    let source_path = dir.join(note_storage::sidecar_filename(source_sidecar_id));
    let load = note_storage::load_json_file_recovering::<BookmarkDocument>(
        data_dir,
        &source_path,
        RecoveryMetadataClass::BookmarkSidecar,
    );
    note_storage::trace_recovery_diagnostics(&load.diagnostics);
    let Some(doc) = load.value else {
        return Err(BookmarkServiceError::DeleteSidecar {
            path: source_path,
            source: std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "orphaned bookmark sidecar missing",
            ),
        });
    };

    let new_identity = resolve_document_identity(new_path)?;
    let new_sidecar_path = dir.join(note_storage::sidecar_filename(&new_identity.sidecar_id));
    let target_id = new_identity.sidecar_id.clone();

    let _guard =
        crate::persistence::recovery_metadata::acquire_guarded_parent_and_target(&new_sidecar_path)
            .map_err(BookmarkServiceError::from)?;
    let occupancy = if source_path == new_sidecar_path {
        lushtext_model::persistence::orphan_relink::policy::TargetSidecarOccupancy::ResolvableOrSameLineage
    } else {
        lushtext_model::persistence::orphan_relink::policy::TargetSidecarOccupancy::AmbiguousExistingNote
    };
    let document_to_write = match lushtext_model::persistence::orphan_relink::policy::relink_conflict_decision(
        lushtext_model::persistence::orphan_relink::policy::RelinkKind::Bookmark,
        occupancy,
    ) {
        lushtext_model::persistence::orphan_relink::policy::RelinkConflictDecision::MergeRecordsPreserveAll => {
            merge_bookmark_target(data_dir, &new_sidecar_path, doc, new_identity)
        }
        _ => BookmarkDocument {
            identity: new_identity,
            ..doc
        },
    };
    save_document_guarded(data_dir, &new_sidecar_path, document_to_write)?;
    if source_path != new_sidecar_path {
        fs_mutate::remove_file_if_exists(&source_path).map_err(|source| {
            BookmarkServiceError::DeleteSidecar {
                path: source_path,
                source,
            }
        })?;
    }
    Ok(target_id)
}

/// Move bookmark sidecars after an in-app rename of a file or directory tree.
///
/// Returns the number of bookmark documents that were rewritten.
///
/// # Errors
///
/// Returns an error if the sidecar directory cannot be scanned or a migrated
/// document cannot be read, rewritten, or cleaned up.
pub fn move_path_tree(
    data_dir: &Path,
    old_path: &Path,
    new_path: &Path,
) -> Result<usize, BookmarkServiceError> {
    let dir = bookmarks_dir(data_dir);
    let dir_present = fs_metadata::path_status(&dir)
        .map_err(|source| BookmarkServiceError::InspectDir {
            path: dir.clone(),
            source,
        })?
        .is_present();
    if !dir_present {
        return Ok(0);
    }

    let mut tally = note_storage::SidecarMigrationTally::new("bookmark");
    for entry in fs_tree::scan_directory(&dir, DirectoryScanPolicy::visible_workspace()).map_err(
        |source| BookmarkServiceError::ScanDir {
            path: dir.clone(),
            source,
        },
    )? {
        let sidecar_path = entry.path;
        if sidecar_path.extension().and_then(OsStr::to_str) != Some("json") {
            continue;
        }

        let load = note_storage::load_json_file_recovering::<BookmarkDocument>(
            data_dir,
            &sidecar_path,
            RecoveryMetadataClass::BookmarkSidecar,
        );
        note_storage::trace_recovery_diagnostics(&load.diagnostics);
        let Some(document) = load.value else {
            continue;
        };
        let Some((display_path, canonical_path)) =
            note_storage::rebase_identity_paths(&document.identity, old_path, new_path)
        else {
            continue;
        };

        let new_identity = note_storage::document_identity_from_paths(display_path, canonical_path);
        let new_sidecar_path = dir.join(note_storage::sidecar_filename(&new_identity.sidecar_id));
        // Per-item isolation; `SidecarMigrationTally` documents the failure mode
        // this prevents (one poisoned sidecar abandoning every later one).
        // Hold TargetWriteGuard across the entire target read -> merge -> write
        // so a concurrent bookmark save on `new_path` cannot be overwritten.
        let outcome = crate::persistence::recovery_metadata::acquire_guarded_parent_and_target(
            &new_sidecar_path,
        )
        .map_err(BookmarkServiceError::from)
        .and_then(|_guard| {
            let merged = merge_bookmark_target(data_dir, &new_sidecar_path, document, new_identity);
            save_document_guarded(data_dir, &new_sidecar_path, merged).and_then(|()| {
                if sidecar_path == new_sidecar_path {
                    Ok(())
                } else {
                    remove_obsolete_sidecar(&sidecar_path)
                }
            })
        });
        tally.record(&sidecar_path, outcome);
    }

    Ok(tally.finish()?)
}

fn merge_bookmark_target(
    data_dir: &Path,
    target_path: &Path,
    mut source: BookmarkDocument,
    target_identity: DocumentSidecarIdentity,
) -> BookmarkDocument {
    let load = note_storage::load_json_file_recovering::<BookmarkDocument>(
        data_dir,
        target_path,
        RecoveryMetadataClass::BookmarkSidecar,
    );
    note_storage::trace_recovery_diagnostics(&load.diagnostics);
    let Some(target) = load.value else {
        source.identity = target_identity;
        return source;
    };

    merge_bookmark_documents(source, target, target_identity)
}

/// Merge a moved sidecar into an existing target sidecar without guessing on conflicts.
fn merge_bookmark_documents(
    source: BookmarkDocument,
    mut target: BookmarkDocument,
    target_identity: DocumentSidecarIdentity,
) -> BookmarkDocument {
    for source_bookmark in source.bookmarks {
        match target
            .bookmarks
            .iter_mut()
            .find(|bookmark| bookmark.id == source_bookmark.id)
        {
            Some(existing) if source_bookmark.updated_at_secs > existing.updated_at_secs => {
                *existing = source_bookmark;
            }
            Some(_) => {}
            None => target.bookmarks.push(source_bookmark),
        }
    }
    target.identity = target_identity;
    target.sort_stable();
    target
}

fn remove_obsolete_sidecar(path: &Path) -> Result<(), BookmarkServiceError> {
    fs_mutate::remove_file_if_exists(path).map_err(|source| {
        BookmarkServiceError::DeleteObsoleteSidecar {
            path: path.to_path_buf(),
            source,
        }
    })?;
    Ok(())
}

/// Collect all bookmarks under the current workspace folders for browse dialogs.
///
/// # Errors
///
/// Returns an error if the sidecar directory cannot be scanned or a bookmark
/// document cannot be read or parsed.
#[cfg(test)]
pub fn list_workspace_bookmarks(
    data_dir: &Path,
    workspace_folders: &[PathBuf],
) -> Result<Vec<WorkspaceBookmark>, BookmarkServiceError> {
    Ok(list_workspace_bookmarks_recovering(data_dir, workspace_folders)?.bookmarks)
}

/// Collect workspace bookmarks and preserve partial-recovery diagnostics.
///
/// # Errors
///
/// Returns an error only when the sidecar directory itself cannot be scanned.
#[cfg(test)]
pub fn list_workspace_bookmarks_recovering(
    data_dir: &Path,
    workspace_folders: &[PathBuf],
) -> Result<WorkspaceBookmarkListing, BookmarkServiceError> {
    let canonical_folders = note_storage::canonicalize_folders(workspace_folders);
    let dir = bookmarks_dir(data_dir);
    let dir_present = fs_metadata::path_status(&dir)
        .map_err(|source| BookmarkServiceError::InspectDir {
            path: dir.clone(),
            source,
        })?
        .is_present();
    if !dir_present {
        return Ok(WorkspaceBookmarkListing {
            bookmarks: Vec::new(),
            diagnostics: Vec::new(),
        });
    }

    let mut bookmarks = Vec::new();
    let mut diagnostics = Vec::new();
    for entry in fs_tree::scan_directory(&dir, DirectoryScanPolicy::visible_workspace()).map_err(
        |source| BookmarkServiceError::ScanDir {
            path: dir.clone(),
            source,
        },
    )? {
        let load = note_storage::load_json_file_recovering::<BookmarkDocument>(
            data_dir,
            &entry.path,
            RecoveryMetadataClass::BookmarkSidecar,
        );
        note_storage::trace_recovery_diagnostics(&load.diagnostics);
        diagnostics.extend(load.diagnostics);
        let Some(document) = load.value else {
            continue;
        };
        if !note_storage::matches_any_folder(&document.identity, &canonical_folders) {
            continue;
        }
        let display_path = document.identity.display_path.clone();

        bookmarks.extend(
            document
                .bookmarks
                .into_iter()
                .map(|bookmark| WorkspaceBookmark {
                    path: display_path.clone(),
                    bookmark_id: bookmark.id,
                    line: bookmark.line.get(),
                    label: bookmark.label,
                }),
        );
    }

    bookmarks.sort_by(|left, right| {
        left.path
            .cmp(&right.path)
            .then_with(|| left.line.cmp(&right.line))
            .then_with(|| left.bookmark_id.0.cmp(&right.bookmark_id.0))
    });
    Ok(WorkspaceBookmarkListing {
        bookmarks,
        diagnostics,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filesystem::fixture;
    use lushtext_model::persistence::bookmark::BookmarkRecord;
    use lushtext_model::values::{LineIndex, UnixSecs};
    use tempfile::TempDir;

    fn write_file(path: &Path, contents: &str) {
        if let Some(parent) = path.parent() {
            fixture::create_dir_all(parent);
        }
        fixture::write_text(path, contents);
    }

    fn sidecar_path_for_identity(data_dir: &Path, identity: &DocumentSidecarIdentity) -> PathBuf {
        bookmarks_dir(data_dir).join(note_storage::sidecar_filename(&identity.sidecar_id))
    }

    #[test]
    fn workspace_bookmark_display_label_prefers_label_and_falls_back_to_line() {
        let labeled = WorkspaceBookmark {
            path: PathBuf::from("/workspace/file.rs"),
            bookmark_id: BookmarkId("bookmark-labeled".to_string()),
            line: 41,
            label: Some("Review this".to_string()),
        };
        let unlabeled = WorkspaceBookmark {
            path: PathBuf::from("/workspace/file.rs"),
            bookmark_id: BookmarkId("bookmark-unlabeled".to_string()),
            line: 0,
            label: None,
        };

        assert_eq!(labeled.display_label(), "Review this");
        assert_eq!(unlabeled.display_label(), "Line 1");
    }

    #[test]
    fn save_and_load_roundtrip() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let file_path = dir.path().join("src/main.rs");
        write_file(&file_path, "fn main() {}\n");

        let bookmarks = vec![
            BookmarkRecord::new(LineIndex::new(4), Some("Important".to_string())),
            BookmarkRecord::new(LineIndex::new(1), None),
        ];

        save_for_path(dir.path(), &file_path, &bookmarks).expect("expected operation to succeed");
        let loaded = load_for_path(dir.path(), &file_path).expect("expected operation to succeed");

        assert_eq!(loaded.bookmarks.len(), 2);
        assert_eq!(loaded.bookmarks[0].line, LineIndex::new(1));
        assert_eq!(loaded.bookmarks[1].label.as_deref(), Some("Important"));
    }

    #[test]
    fn empty_save_deletes_sidecar() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let file_path = dir.path().join("src/main.rs");
        write_file(&file_path, "fn main() {}\n");

        let identity = save_for_path(
            dir.path(),
            &file_path,
            &[BookmarkRecord::new(LineIndex::ZERO, None)],
        )
        .expect("expected operation to succeed");
        save_for_path(dir.path(), &file_path, &[]).expect("expected operation to succeed");

        let sidecar_path = sidecar_path_for_identity(dir.path(), &identity);
        assert!(!fs_metadata::exists(&sidecar_path));
    }

    #[test]
    fn delete_for_path_removes_existing_sidecar_and_ignores_missing() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let file_path = dir.path().join("src/main.rs");
        write_file(&file_path, "fn main() {}\n");
        let identity = save_for_path(
            dir.path(),
            &file_path,
            &[BookmarkRecord::new(LineIndex::ZERO, None)],
        )
        .expect("expected operation to succeed");
        let sidecar_path = sidecar_path_for_identity(dir.path(), &identity);

        delete_for_path(dir.path(), &file_path).expect("delete sidecar");

        assert!(!fs_metadata::exists(&sidecar_path));
        delete_for_path(dir.path(), &file_path).expect("missing sidecar should be ignored");
    }

    #[test]
    fn delete_for_path_reports_non_file_sidecar_errors() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let file_path = dir.path().join("src/main.rs");
        write_file(&file_path, "fn main() {}\n");
        let identity = resolve_document_identity(&file_path).expect("resolve identity");
        let sidecar_path = sidecar_path_for_identity(dir.path(), &identity);
        fixture::create_dir_all(&sidecar_path);

        let error = delete_for_path(dir.path(), &file_path).expect_err("delete directory sidecar");

        assert!(matches!(
            error,
            BookmarkServiceError::DeleteSidecar { ref path, .. } if path == &sidecar_path
        ));
    }

    #[test]
    fn load_for_path_reports_canonicalize_error_for_missing_file() {
        let dir = TempDir::new().expect("tempdir");
        let missing = dir.path().join("missing.rs");

        let error = load_for_path(dir.path(), &missing).expect_err("missing file should fail");

        assert!(matches!(
            error,
            BookmarkServiceError::Canonicalize { ref path, .. } if path == &missing
        ));
    }

    #[test]
    fn list_workspace_bookmarks_reports_scan_error_when_bookmarks_dir_is_file() {
        let dir = TempDir::new().expect("tempdir");
        let bookmarks_root = bookmarks_dir(dir.path());
        fixture::write_text(&bookmarks_root, "not a directory");

        let error = list_workspace_bookmarks_recovering(dir.path(), &[])
            .expect_err("file at bookmarks_dir should fail scan");

        assert!(matches!(
            error,
            BookmarkServiceError::ScanDir { ref path, .. } if path == &bookmarks_root
        ));
    }

    #[cfg(feature = "test-utils")]
    #[test]
    fn save_for_path_returns_injected_save_failure_variant() {
        let dir = TempDir::new().expect("tempdir");
        let file_path = dir.path().join("src/main.rs");
        write_file(&file_path, "fn main() {}\n");
        let _guard = fail_next_saves_for_path_for_test(dir.path(), &file_path, 1);

        let error = save_for_path(
            dir.path(),
            &file_path,
            &[BookmarkRecord::new(LineIndex::new(0), None)],
        )
        .expect_err("armed fault should fail save");

        assert!(matches!(
            error,
            BookmarkServiceError::InjectedSaveFailure { remaining: 0 }
        ));
    }

    #[test]
    fn move_path_tree_rewrites_document_identity() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let old_file = dir.path().join("workspace/old.rs");
        let new_file = dir.path().join("workspace/new.rs");
        write_file(&old_file, "fn old() {}\n");

        let old_identity = save_for_path(
            dir.path(),
            &old_file,
            &[BookmarkRecord::new(
                LineIndex::new(2),
                Some("keep".to_string()),
            )],
        )
        .expect("expected operation to succeed");
        let old_sidecar_path = sidecar_path_for_identity(dir.path(), &old_identity);

        fixture::rename(&old_file, &new_file);
        let migrated = move_path_tree(dir.path(), &old_file, &new_file)
            .expect("expected operation to succeed");

        assert_eq!(migrated, 1);
        assert!(
            !fs_metadata::exists(&old_sidecar_path),
            "old sidecar should be removed"
        );
        let loaded = load_for_path(dir.path(), &new_file).expect("expected operation to succeed");
        assert_eq!(loaded.identity.display_path, new_file);
        assert_eq!(loaded.bookmarks.len(), 1);
        assert_eq!(loaded.bookmarks[0].label.as_deref(), Some("keep"));
    }

    #[test]
    fn move_path_tree_merges_duplicate_bookmark_sidecars_before_cleanup() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let old_file = dir.path().join("workspace/old.rs");
        let new_file = dir.path().join("workspace/new.rs");
        write_file(&old_file, "fn old() {}\n");
        write_file(&new_file, "fn new() {}\n");
        let old_identity = resolve_document_identity(&old_file).expect("old identity");
        let new_identity = resolve_document_identity(&new_file).expect("new identity");
        let mut older_target =
            BookmarkRecord::new(LineIndex::new(2), Some("target-old-label".to_string()));
        older_target.id = BookmarkId("bookmark-shared".to_string());
        older_target.updated_at_secs = UnixSecs::new(10);
        let mut newer_source =
            BookmarkRecord::new(LineIndex::new(8), Some("source-new-label".to_string()));
        newer_source.id = BookmarkId("bookmark-shared".to_string());
        newer_source.updated_at_secs = UnixSecs::new(20);
        let extra_target = BookmarkRecord::new(LineIndex::new(1), Some("target-extra".to_string()));

        save_document(
            dir.path(),
            BookmarkDocument {
                identity: old_identity.clone(),
                bookmarks: vec![newer_source],
            },
        )
        .expect("save old bookmark sidecar");
        save_document(
            dir.path(),
            BookmarkDocument {
                identity: new_identity,
                bookmarks: vec![older_target, extra_target],
            },
        )
        .expect("save target bookmark sidecar");
        let old_sidecar_path = sidecar_path_for_identity(dir.path(), &old_identity);

        let migrated = move_path_tree(dir.path(), &old_file, &new_file)
            .expect("duplicate bookmark sidecars should merge");

        assert_eq!(migrated, 1);
        assert!(!fs_metadata::exists(&old_sidecar_path));
        let loaded = load_for_path(dir.path(), &new_file).expect("load merged bookmarks");
        assert_eq!(loaded.bookmarks.len(), 2);
        let shared = loaded
            .bookmarks
            .iter()
            .find(|bookmark| bookmark.id.0 == "bookmark-shared")
            .expect("shared bookmark should survive");
        assert_eq!(shared.line, LineIndex::new(8));
        assert_eq!(shared.label.as_deref(), Some("source-new-label"));
    }

    #[test]
    fn merge_bookmark_documents_keeps_newer_target_bookmark_on_id_conflict() {
        let source_identity = DocumentSidecarIdentity::from_paths(
            PathBuf::from("/workspace/old.rs"),
            PathBuf::from("/workspace/old.rs"),
        );
        let target_identity = DocumentSidecarIdentity::from_paths(
            PathBuf::from("/workspace/new.rs"),
            PathBuf::from("/workspace/new.rs"),
        );
        let mut older_source =
            BookmarkRecord::new(LineIndex::new(8), Some("source-old-label".to_string()));
        older_source.id = BookmarkId("bookmark-shared".to_string());
        older_source.updated_at_secs = UnixSecs::new(10);
        let mut newer_target =
            BookmarkRecord::new(LineIndex::new(2), Some("target-new-label".to_string()));
        newer_target.id = BookmarkId("bookmark-shared".to_string());
        newer_target.updated_at_secs = UnixSecs::new(20);

        let merged = merge_bookmark_documents(
            BookmarkDocument {
                identity: source_identity,
                bookmarks: vec![older_source],
            },
            BookmarkDocument {
                identity: target_identity.clone(),
                bookmarks: vec![newer_target],
            },
            target_identity.clone(),
        );

        assert_eq!(merged.identity, target_identity);
        assert_eq!(merged.bookmarks.len(), 1);
        assert_eq!(merged.bookmarks[0].line, LineIndex::new(2));
        assert_eq!(
            merged.bookmarks[0].label.as_deref(),
            Some("target-new-label")
        );
        assert_eq!(merged.bookmarks[0].updated_at_secs, UnixSecs::new(20));
    }

    #[test]
    fn merge_bookmark_documents_keeps_target_bookmark_on_equal_timestamp_conflict() {
        let source_identity = DocumentSidecarIdentity::from_paths(
            PathBuf::from("/workspace/old.rs"),
            PathBuf::from("/workspace/old.rs"),
        );
        let target_identity = DocumentSidecarIdentity::from_paths(
            PathBuf::from("/workspace/new.rs"),
            PathBuf::from("/workspace/new.rs"),
        );
        let mut source = BookmarkRecord::new(LineIndex::new(8), Some("source-label".to_string()));
        source.id = BookmarkId("bookmark-shared".to_string());
        source.updated_at_secs = UnixSecs::new(20);
        let mut target = BookmarkRecord::new(LineIndex::new(2), Some("target-label".to_string()));
        target.id = BookmarkId("bookmark-shared".to_string());
        target.updated_at_secs = UnixSecs::new(20);

        let merged = merge_bookmark_documents(
            BookmarkDocument {
                identity: source_identity,
                bookmarks: vec![source],
            },
            BookmarkDocument {
                identity: target_identity.clone(),
                bookmarks: vec![target],
            },
            target_identity,
        );

        assert_eq!(merged.bookmarks.len(), 1);
        assert_eq!(merged.bookmarks[0].line, LineIndex::new(2));
        assert_eq!(merged.bookmarks[0].label.as_deref(), Some("target-label"));
    }

    #[test]
    fn list_workspace_bookmarks_filters_folders_and_sorts_rows() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let inside_a = dir.path().join("workspace/a.rs");
        let inside_b = dir.path().join("workspace/b.rs");
        let outside = dir.path().join("other/outside.rs");
        write_file(&inside_a, "fn a() {}\n");
        write_file(&inside_b, "fn b() {}\n");
        write_file(&outside, "fn outside() {}\n");

        save_for_path(
            dir.path(),
            &inside_b,
            &[BookmarkRecord::new(
                LineIndex::new(4),
                Some("B".to_string()),
            )],
        )
        .expect("save b");
        save_for_path(
            dir.path(),
            &inside_a,
            &[
                BookmarkRecord::new(LineIndex::new(3), Some("A3".to_string())),
                BookmarkRecord::new(LineIndex::new(1), None),
            ],
        )
        .expect("save a");
        save_for_path(
            dir.path(),
            &outside,
            &[BookmarkRecord::new(
                LineIndex::ZERO,
                Some("Outside".to_string()),
            )],
        )
        .expect("save outside");

        let bookmarks = list_workspace_bookmarks(dir.path(), &[dir.path().join("workspace")])
            .expect("list bookmarks");

        assert_eq!(bookmarks.len(), 3);
        assert_eq!(bookmarks[0].path, inside_a);
        assert_eq!(bookmarks[0].line, 1);
        assert_eq!(bookmarks[1].path, dir.path().join("workspace/a.rs"));
        assert_eq!(bookmarks[1].line, 3);
        assert_eq!(bookmarks[2].path, inside_b);
        assert!(
            bookmarks.iter().all(|bookmark| bookmark.path != outside),
            "outside workspace bookmarks should be filtered out"
        );
    }

    #[test]
    fn corrupt_bookmark_sidecar_is_quarantined_without_hiding_valid_bookmarks() {
        let dir = TempDir::new().expect("tempdir");
        let valid_path = dir.path().join("workspace/valid.rs");
        let corrupt_path = dir.path().join("workspace/corrupt.rs");
        write_file(&valid_path, "valid\n");
        write_file(&corrupt_path, "corrupt\n");
        save_for_path(
            dir.path(),
            &valid_path,
            &[BookmarkRecord::new(
                LineIndex::new(4),
                Some("valid".to_string()),
            )],
        )
        .expect("save valid bookmark");
        let corrupt_identity = resolve_document_identity(&corrupt_path).expect("corrupt identity");
        let corrupt_sidecar = sidecar_path_for_identity(dir.path(), &corrupt_identity);
        fixture::write_text(&corrupt_sidecar, "not bookmark json");

        let listing =
            list_workspace_bookmarks_recovering(dir.path(), &[dir.path().join("workspace")])
                .expect("list bookmarks despite corrupt sidecar");

        assert_eq!(listing.bookmarks.len(), 1);
        assert_eq!(listing.bookmarks[0].path, valid_path);
        assert_eq!(listing.diagnostics.len(), 1);
        assert_eq!(
            listing.diagnostics[0].class,
            RecoveryMetadataClass::BookmarkSidecar
        );
        assert!(
            !fs_metadata::exists(&corrupt_sidecar),
            "corrupt sidecar should be moved out of normal browse path"
        );
    }

    #[test]
    fn move_path_tree_holds_target_write_guard_across_read_merge_write() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::Duration;

        let dir = TempDir::new().expect("tempdir");
        let old_file = dir.path().join("workspace/old.rs");
        let new_file = dir.path().join("workspace/new.rs");
        write_file(&old_file, "fn old() {}\n");
        write_file(&new_file, "fn new() {}\n");

        let mut source_bookmark =
            BookmarkRecord::new(LineIndex::new(1), Some("from-source".to_string()));
        source_bookmark.id = BookmarkId("bookmark-source".to_string());
        source_bookmark.updated_at_secs = UnixSecs::new(10);
        save_for_path(dir.path(), &old_file, &[source_bookmark]).expect("save source bookmark");

        let mut initial_target =
            BookmarkRecord::new(LineIndex::new(2), Some("initial-target".to_string()));
        initial_target.id = BookmarkId("bookmark-target".to_string());
        initial_target.updated_at_secs = UnixSecs::new(10);
        let new_identity =
            save_for_path(dir.path(), &new_file, &[initial_target.clone()]).expect("save target");
        let new_sidecar_path = sidecar_path_for_identity(dir.path(), &new_identity);

        let guard = fs_write::TargetWriteGuard::acquire(&new_sidecar_path).expect("target guard");
        let finished = Arc::new(AtomicBool::new(false));
        let finished_bg = Arc::clone(&finished);
        let data_dir = dir.path().to_path_buf();
        let old_bg = old_file;
        let new_bg = new_file.clone();
        let handle = std::thread::spawn(move || {
            let result = move_path_tree(&data_dir, &old_bg, &new_bg);
            finished_bg.store(true, Ordering::SeqCst);
            result
        });

        std::thread::sleep(Duration::from_millis(80));
        assert!(
            !finished.load(Ordering::SeqCst),
            "move_path_tree must block on TargetWriteGuard before reading target sidecar"
        );

        let mut concurrent_target =
            BookmarkRecord::new(LineIndex::new(5), Some("concurrent-target".to_string()));
        concurrent_target.id = BookmarkId("bookmark-concurrent".to_string());
        concurrent_target.updated_at_secs = UnixSecs::new(20);
        note_storage::save_json_file_recovering(
            dir.path(),
            &new_sidecar_path,
            RecoveryMetadataClass::BookmarkSidecar,
            &BookmarkDocument {
                identity: new_identity,
                bookmarks: vec![initial_target, concurrent_target],
            },
        )
        .expect("write concurrent target update under guard");
        drop(guard);

        let migrated = handle.join().expect("thread").expect("move_path_tree");
        assert_eq!(migrated, 1);

        let loaded = load_for_path(dir.path(), &new_file).expect("load merged bookmarks");
        assert!(
            loaded
                .bookmarks
                .iter()
                .any(|b| b.id.0 == "bookmark-concurrent"),
            "concurrent bookmark written while TargetWriteGuard was held must survive merge"
        );
        assert!(
            loaded.bookmarks.iter().any(|b| b.id.0 == "bookmark-source"),
            "migrated source bookmark must also be present"
        );
    }
}
