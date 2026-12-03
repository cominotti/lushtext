// SPDX-License-Identifier: GPL-3.0-or-later

//! Folder-note persistence and listing helpers.
//!
//! Folder notes are keyed by the canonical workspace folder rather than by a
//! transient UI slot identifier, so removing and re-adding the same folder can
//! restore the same note.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

#[cfg(test)]
use crate::filesystem::write as fs_write;
use crate::filesystem::{
    DirectoryScanPolicy, metadata as fs_metadata, mutate as fs_mutate, tree as fs_tree,
};
use crate::persistence::app_data_layout::{AppDataLayout, AppDataLocation};
use crate::persistence::recovery_metadata::{
    RecoveryDiagnostic, RecoveryMetadataClass, RecoveryMetadataError,
};
use lushtext_model::persistence::folder_note::{FolderNoteDocument, FolderNoteIdentity};
use lushtext_model::persistence::note::{RichNoteBody, RichNoteMergeDecision};
use lushtext_model::values::Bytes;
use lushtext_model::workspace::{WorkspaceConfig, WorkspaceScope};

use super::note_storage::{self, NoteStorageError};

/// Typed errors returned by folder-note sidecar persistence and workspace listing operations.
#[derive(Debug, thiserror::Error)]
pub enum FolderNoteError {
    /// Resolving the canonical identity for a workspace folder failed.
    #[error("failed to canonicalize {}: {source}", path.display())]
    Canonicalize {
        /// Workspace folder path that could not be canonicalized.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// Recovery-aware metadata validation or durable replacement failed.
    #[error(transparent)]
    Recovery(#[from] RecoveryMetadataError),
    /// Deleting a folder-note sidecar failed.
    #[error("failed to delete folder note sidecar {}: {source}", path.display())]
    DeleteSidecar {
        /// Folder-note sidecar file path that could not be deleted.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// Deleting an obsolete folder-note sidecar after migration failed.
    #[error("failed to delete obsolete folder note sidecar {}: {source}", path.display())]
    DeleteObsoleteSidecar {
        /// Obsolete sidecar file path that could not be removed.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// Inspecting a folder-note sidecar directory failed.
    #[error("failed to inspect {}: {source}", path.display())]
    InspectDir {
        /// Folder-note sidecar directory path that could not be inspected.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// Scanning a folder-note sidecar directory failed.
    #[error("failed to read {}: {source}", path.display())]
    ScanDir {
        /// Folder-note sidecar directory path that could not be scanned.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// Both source and target sidecars exist with equal timestamps and differing text.
    #[error(
        "ambiguous folder note sidecar conflict for {}; both copies were preserved",
        path.display()
    )]
    AmbiguousConflict {
        /// Target folder display path whose sidecar merge conflicted.
        path: PathBuf,
    },
    /// One or more folder-note sidecars could not be migrated during a rename pass.
    #[error("{failures} folder-note sidecar(s) could not be migrated; {migrated} succeeded")]
    IncompleteMigration {
        /// Number of folder-note sidecars that failed migration.
        failures: usize,
        /// Number of folder-note sidecars that succeeded.
        migrated: usize,
    },
}

impl From<NoteStorageError> for FolderNoteError {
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

/// Lightweight workspace-facing note row for unified note browsers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedFolderNote {
    /// User-visible workspace label from the current workspace configuration.
    pub workspace_name: String,
    /// Workspace folder path associated with this note.
    pub folder: PathBuf,
    /// Stored rich note body.
    pub note: RichNoteBody,
}

/// Folder-note rows plus diagnostics for folders with skipped sidecars.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderNoteListing {
    /// Folder-note rows safe to display in note browsers.
    pub notes: Vec<ListedFolderNote>,
    /// Recovery diagnostics for malformed or unreadable folder-note sidecars.
    pub diagnostics: Vec<RecoveryDiagnostic>,
}

/// Result of loading one concrete folder note with recovery diagnostics.
#[derive(Debug, Default)]
pub struct FolderNoteLoad {
    /// Loaded folder-note document when a supported sidecar could be read.
    pub document: Option<FolderNoteDocument>,
    /// Recovery diagnostics for malformed or unreadable sidecars encountered.
    pub diagnostics: Vec<RecoveryDiagnostic>,
}

/// Resolve the folder-note sidecar directory under the app data home.
#[must_use]
pub fn folder_notes_dir(data_dir: &Path) -> PathBuf {
    AppDataLayout::new(data_dir).path(AppDataLocation::FolderNotes)
}

pub(crate) fn legacy_folder_notes_dir(data_dir: &Path) -> PathBuf {
    AppDataLayout::new(data_dir).path(AppDataLocation::LegacyFolderNotes)
}

#[cfg(test)]
pub(crate) fn legacy_folder_note_envelope_kind() -> &'static str {
    crate::persistence::json_format::KIND_LEGACY_WORKSPACE_NOTE_SIDECAR
}

fn folder_note_sidecar_path(data_dir: &Path, identity: &FolderNoteIdentity) -> PathBuf {
    folder_notes_dir(data_dir).join(note_storage::sidecar_filename(&identity.sidecar_id))
}

fn legacy_folder_note_sidecar_path(data_dir: &Path, identity: &FolderNoteIdentity) -> PathBuf {
    legacy_folder_notes_dir(data_dir).join(note_storage::sidecar_filename(&identity.sidecar_id))
}

/// Resolve the stable identity for one workspace folder.
///
/// # Errors
///
/// Returns an error if the folder cannot be canonicalized.
pub fn resolve_folder_note_identity(folder: &Path) -> Result<FolderNoteIdentity, FolderNoteError> {
    let display_folder = folder.to_path_buf();
    let canonical_folder =
        fs_metadata::canonical_path(folder).map_err(|source| FolderNoteError::Canonicalize {
            path: folder.to_path_buf(),
            source,
        })?;
    Ok(FolderNoteIdentity::from_folders(
        display_folder,
        canonical_folder,
    ))
}

/// Load the note for one workspace folder, returning `None` when no note exists yet.
///
/// # Errors
///
/// Returns an error if the folder identity cannot be resolved. Malformed or
/// unreadable sidecars are preserved through recovery diagnostics and treated
/// as absent.
pub fn load_for_folder(
    data_dir: &Path,
    folder: &Path,
) -> Result<Option<FolderNoteDocument>, FolderNoteError> {
    Ok(load_for_folder_recovering(data_dir, folder)?.document)
}

/// Load the note for one workspace folder while preserving recovery diagnostics.
///
/// # Errors
///
/// Returns an error if the folder identity cannot be resolved.
pub fn load_for_folder_recovering(
    data_dir: &Path,
    folder: &Path,
) -> Result<FolderNoteLoad, FolderNoteError> {
    let identity = resolve_folder_note_identity(folder)?;
    Ok(load_for_identity_recovering(
        data_dir,
        &identity,
        Bytes::from_bytes(crate::persistence::recovery_metadata::DEFAULT_MAX_METADATA_BYTES),
    ))
}

pub(crate) fn load_for_identity_recovering(
    data_dir: &Path,
    identity: &FolderNoteIdentity,
    max_bytes: Bytes,
) -> FolderNoteLoad {
    let mut diagnostics = Vec::new();
    let path = folder_note_sidecar_path(data_dir, identity);
    let load = load_folder_note_sidecar(data_dir, &path, max_bytes);
    note_storage::trace_recovery_diagnostics(&load.diagnostics);
    diagnostics.extend(load.diagnostics);
    if load.value.is_some() {
        return FolderNoteLoad {
            document: load.value,
            diagnostics,
        };
    }

    let legacy_path = legacy_folder_note_sidecar_path(data_dir, identity);
    if legacy_path == path {
        return FolderNoteLoad {
            document: None,
            diagnostics,
        };
    }
    let legacy_load = load_folder_note_sidecar(data_dir, &legacy_path, max_bytes);
    note_storage::trace_recovery_diagnostics(&legacy_load.diagnostics);
    diagnostics.extend(legacy_load.diagnostics);
    FolderNoteLoad {
        document: legacy_load.value,
        diagnostics,
    }
}

fn load_folder_note_sidecar(
    data_dir: &Path,
    path: &Path,
    max_bytes: Bytes,
) -> crate::persistence::recovery_metadata::RecoveryLoad<Option<FolderNoteDocument>> {
    note_storage::load_json_file_recovering_with_max_bytes::<FolderNoteDocument>(
        data_dir,
        path,
        RecoveryMetadataClass::FolderNoteSidecar,
        max_bytes,
    )
}

pub(crate) fn sidecar_lookup_for_folder(
    data_dir: &Path,
    folder: &Path,
) -> Result<(FolderNoteIdentity, [PathBuf; 2]), FolderNoteError> {
    let identity = resolve_folder_note_identity(folder)?;
    let paths = [
        folder_note_sidecar_path(data_dir, &identity),
        legacy_folder_note_sidecar_path(data_dir, &identity),
    ];
    Ok((identity, paths))
}

/// Save the current note for one workspace folder.
///
/// Empty note bodies delete the sidecar instead of persisting an empty payload.
///
/// # Errors
///
/// Returns an error if the folder identity cannot be resolved or the sidecar
/// cannot be written or deleted.
pub fn save_for_folder(
    data_dir: &Path,
    folder: &Path,
    note: &RichNoteBody,
) -> Result<FolderNoteIdentity, FolderNoteError> {
    let identity = resolve_folder_note_identity(folder)?;
    save_document(
        data_dir,
        &FolderNoteDocument {
            identity: identity.clone(),
            note: note.clone(),
        },
    )?;
    Ok(identity)
}

/// Save one fully shaped folder-note document.
///
/// # Errors
///
/// Returns an error if the sidecar cannot be written or deleted.
pub fn save_document(
    data_dir: &Path,
    document: &FolderNoteDocument,
) -> Result<(), FolderNoteError> {
    let path = folder_note_sidecar_path(data_dir, &document.identity);
    let _guard = if document.note.is_empty() {
        crate::persistence::recovery_metadata::acquire_existing_parent_target_guard(&path)?
    } else {
        Some(crate::persistence::recovery_metadata::acquire_guarded_parent_and_target(&path)?)
    };
    save_document_guarded(data_dir, &path, document)
}

fn save_document_guarded(
    data_dir: &Path,
    path: &Path,
    document: &FolderNoteDocument,
) -> Result<(), FolderNoteError> {
    if document.note.is_empty() {
        return delete_sidecar_file(data_dir, &document.identity);
    }

    Ok(note_storage::save_json_file_recovering(
        data_dir,
        path,
        RecoveryMetadataClass::FolderNoteSidecar,
        document,
    )?)
}

/// Delete the note for one workspace folder if it exists.
///
/// # Errors
///
/// Returns an error if the folder identity cannot be resolved or an existing
/// sidecar cannot be deleted.
pub fn delete_for_folder(data_dir: &Path, folder: &Path) -> Result<(), FolderNoteError> {
    let identity = resolve_folder_note_identity(folder)?;
    let path = folder_note_sidecar_path(data_dir, &identity);
    let _guard =
        crate::persistence::recovery_metadata::acquire_existing_parent_target_guard(&path)?;
    delete_sidecar_file(data_dir, &identity)
}

fn delete_sidecar_file(
    data_dir: &Path,
    identity: &FolderNoteIdentity,
) -> Result<(), FolderNoteError> {
    for path in [
        folder_note_sidecar_path(data_dir, identity),
        legacy_folder_note_sidecar_path(data_dir, identity),
    ] {
        fs_mutate::remove_file_if_exists(&path)
            .map_err(|source| FolderNoteError::DeleteSidecar { path, source })?;
    }
    Ok(())
}

/// Delete one orphaned folder-note sidecar file directly by `sidecar_id`.
pub(crate) fn delete_sidecar_by_id(
    data_dir: &Path,
    sidecar_id: &lushtext_model::values::SidecarId,
) -> Result<(), FolderNoteError> {
    let filename = note_storage::sidecar_filename(sidecar_id);
    for path in [
        folder_notes_dir(data_dir).join(&filename),
        legacy_folder_notes_dir(data_dir).join(&filename),
    ] {
        fs_mutate::remove_file_if_exists(&path)
            .map_err(|source| FolderNoteError::DeleteSidecar { path, source })?;
    }
    Ok(())
}

/// Explicitly relink one orphaned folder-note sidecar (modern or legacy
/// `workspace-notes/`) to `new_folder`, preserving both sides if `new_folder`
/// already holds another distinct non-empty note.
pub(crate) fn relink_sidecar_by_id(
    data_dir: &Path,
    source_sidecar_id: &lushtext_model::values::SidecarId,
    new_folder: &Path,
) -> Result<note_storage::NoteRelinkOutcome, FolderNoteError> {
    use lushtext_model::persistence::orphan_relink::policy::{RelinkConflictDecision, RelinkKind};

    let filename = note_storage::sidecar_filename(source_sidecar_id);
    let primary_path = folder_notes_dir(data_dir).join(&filename);
    let primary_load = note_storage::load_json_file_recovering::<FolderNoteDocument>(
        data_dir,
        &primary_path,
        RecoveryMetadataClass::FolderNoteSidecar,
    );
    note_storage::trace_recovery_diagnostics(&primary_load.diagnostics);

    let (source_path, doc) = if let Some(doc) = primary_load.value {
        (primary_path, doc)
    } else {
        let legacy_path = legacy_folder_notes_dir(data_dir).join(&filename);
        let legacy_load = note_storage::load_json_file_recovering::<FolderNoteDocument>(
            data_dir,
            &legacy_path,
            RecoveryMetadataClass::FolderNoteSidecar,
        );
        note_storage::trace_recovery_diagnostics(&legacy_load.diagnostics);
        let Some(doc) = legacy_load.value else {
            return Err(FolderNoteError::DeleteSidecar {
                path: primary_path,
                source: std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "orphaned folder-note sidecar missing",
                ),
            });
        };
        (legacy_path, doc)
    };

    let new_identity = resolve_folder_note_identity(new_folder)?;
    let new_sidecar_path = folder_note_sidecar_path(data_dir, &new_identity);
    let _guard =
        crate::persistence::recovery_metadata::acquire_guarded_parent_and_target(&new_sidecar_path)
            .map_err(FolderNoteError::from)?;

    let target_load = load_for_identity_recovering(
        data_dir,
        &new_identity,
        Bytes::from_bytes(crate::persistence::recovery_metadata::DEFAULT_MAX_METADATA_BYTES),
    );
    let existing_text = target_load
        .document
        .as_ref()
        .map(|existing| existing.note.text.as_str());
    let decision = note_storage::note_relink_conflict_decision(
        RelinkKind::FolderNote,
        source_path == new_sidecar_path,
        existing_text,
        doc.note.text.as_str(),
    );
    if matches!(decision, RelinkConflictDecision::KeepTargetRejectOverwrite) {
        return Ok(note_storage::NoteRelinkOutcome::ConflictPreserved);
    }
    if target_load
        .document
        .as_ref()
        .is_some_and(|existing| existing.note.text == doc.note.text)
        && source_path != new_sidecar_path
    {
        fs_mutate::remove_file_if_exists(&source_path).map_err(|source| {
            FolderNoteError::DeleteSidecar {
                path: source_path,
                source,
            }
        })?;
        return Ok(note_storage::NoteRelinkOutcome::Relinked(
            new_identity.sidecar_id,
        ));
    }

    let updated = FolderNoteDocument {
        identity: new_identity.clone(),
        note: doc.note,
    };
    save_document_guarded(data_dir, &new_sidecar_path, &updated)?;
    if source_path != new_sidecar_path {
        fs_mutate::remove_file_if_exists(&source_path).map_err(|source| {
            FolderNoteError::DeleteSidecar {
                path: source_path,
                source,
            }
        })?;
    }
    Ok(note_storage::NoteRelinkOutcome::Relinked(
        new_identity.sidecar_id,
    ))
}

/// Move folder-note sidecars after an in-app folder-directory rename.
///
/// Returns the number of sidecars that were rewritten.
///
/// # Errors
///
/// Returns an error if the sidecar directory cannot be scanned or a migrated
/// sidecar cannot be read, rewritten, or cleaned up.
pub fn move_folder_tree(
    data_dir: &Path,
    old_folder: &Path,
    new_folder: &Path,
) -> Result<usize, FolderNoteError> {
    let mut tally = note_storage::SidecarMigrationTally::new("folder-note");
    for dir in [
        folder_notes_dir(data_dir),
        legacy_folder_notes_dir(data_dir),
    ] {
        let dir_present = fs_metadata::path_status(&dir)
            .map_err(|source| FolderNoteError::InspectDir {
                path: dir.clone(),
                source,
            })?
            .is_present();
        if !dir_present {
            continue;
        }

        for entry in fs_tree::scan_directory(&dir, DirectoryScanPolicy::visible_workspace())
            .map_err(|source| FolderNoteError::ScanDir {
                path: dir.clone(),
                source,
            })?
        {
            let sidecar_path = entry.path;
            if sidecar_path.extension().and_then(OsStr::to_str) != Some("json") {
                continue;
            }

            let load = load_folder_note_sidecar(
                data_dir,
                &sidecar_path,
                Bytes::from_bytes(
                    crate::persistence::recovery_metadata::DEFAULT_MAX_METADATA_BYTES,
                ),
            );
            note_storage::trace_recovery_diagnostics(&load.diagnostics);
            let Some(document) = load.value else {
                continue;
            };
            let Some((display_folder, canonical_folder)) =
                rebase_folder_note_identity(&document.identity, old_folder, new_folder)
            else {
                continue;
            };

            let new_identity = FolderNoteIdentity::from_folders(display_folder, canonical_folder);
            let new_sidecar_path = folder_note_sidecar_path(data_dir, &new_identity);
            // Per-item isolation; `SidecarMigrationTally` documents the failure
            // mode this prevents.
            // Hold TargetWriteGuard across target read -> merge -> write so a
            // concurrent save on `new_folder` cannot be overwritten.
            let outcome = crate::persistence::recovery_metadata::acquire_guarded_parent_and_target(
                &new_sidecar_path,
            )
            .map_err(FolderNoteError::from)
            .and_then(|_guard| {
                merge_folder_note_target(data_dir, &new_sidecar_path, document, new_identity)
                    .and_then(|document| {
                        save_document_guarded(data_dir, &new_sidecar_path, &document)
                    })
                    .and_then(|()| {
                        if sidecar_path == new_sidecar_path {
                            Ok(())
                        } else {
                            remove_obsolete_sidecar(&sidecar_path)
                        }
                    })
            });
            tally.record(&sidecar_path, outcome);
        }
    }

    Ok(tally.finish()?)
}

fn merge_folder_note_target(
    data_dir: &Path,
    target_path: &Path,
    mut source: FolderNoteDocument,
    target_identity: FolderNoteIdentity,
) -> Result<FolderNoteDocument, FolderNoteError> {
    let load = note_storage::load_json_file_recovering::<FolderNoteDocument>(
        data_dir,
        target_path,
        RecoveryMetadataClass::FolderNoteSidecar,
    );
    note_storage::trace_recovery_diagnostics(&load.diagnostics);
    let Some(target) = load.value else {
        source.identity = target_identity;
        return Ok(source);
    };

    merge_folder_note_documents(source, target, target_identity)
}

/// Merge a moved folder note into an existing target without guessing conflicts.
fn merge_folder_note_documents(
    source: FolderNoteDocument,
    mut target: FolderNoteDocument,
    target_identity: FolderNoteIdentity,
) -> Result<FolderNoteDocument, FolderNoteError> {
    match source.note.merge_decision_against(&target.note) {
        RichNoteMergeDecision::UseSelf => Ok(FolderNoteDocument {
            identity: target_identity,
            note: source.note,
        }),
        RichNoteMergeDecision::UseOther => {
            target.identity = target_identity;
            Ok(target)
        }
        RichNoteMergeDecision::Conflict => Err(FolderNoteError::AmbiguousConflict {
            path: target_identity.display_folder,
        }),
    }
}

fn remove_obsolete_sidecar(path: &Path) -> Result<(), FolderNoteError> {
    fs_mutate::remove_file_if_exists(path).map_err(|source| {
        FolderNoteError::DeleteObsoleteSidecar {
            path: path.to_path_buf(),
            source,
        }
    })?;
    Ok(())
}

/// Collect folder notes covered by the current shared workspace scope.
///
/// # Errors
///
/// Returns an error if one stored note cannot be read or parsed.
pub fn list_folder_notes_for_scope(
    data_dir: &Path,
    workspaces: &[WorkspaceConfig],
    scope: &WorkspaceScope,
) -> Result<Vec<ListedFolderNote>, FolderNoteError> {
    Ok(list_folder_notes_for_scope_recovering(data_dir, workspaces, scope)?.notes)
}

/// Collect folder notes in workspace/folder order and preserve partial-recovery diagnostics.
///
/// # Errors
///
/// Returns an error if a workspace folder cannot be resolved.
pub fn list_folder_notes_for_scope_recovering(
    data_dir: &Path,
    workspaces: &[WorkspaceConfig],
    scope: &WorkspaceScope,
) -> Result<FolderNoteListing, FolderNoteError> {
    let visible_workspaces: Vec<&WorkspaceConfig> = match scope {
        WorkspaceScope::All => workspaces.iter().collect(),
        WorkspaceScope::Workspace(workspace_id) => workspaces
            .iter()
            .filter(|workspace| &workspace.id == workspace_id)
            .collect(),
    };

    let mut notes = Vec::new();
    let mut diagnostics = Vec::new();
    for workspace in visible_workspaces {
        for folder_path in workspace.folder_paths() {
            let identity = resolve_folder_note_identity(&folder_path)?;
            let load = load_for_identity_recovering(
                data_dir,
                &identity,
                Bytes::from_bytes(
                    crate::persistence::recovery_metadata::DEFAULT_MAX_METADATA_BYTES,
                ),
            );
            diagnostics.extend(load.diagnostics);
            let Some(document) = load.document else {
                continue;
            };
            notes.push(ListedFolderNote {
                workspace_name: workspace.name.clone(),
                folder: folder_path,
                note: document.note,
            });
        }
    }

    Ok(FolderNoteListing { notes, diagnostics })
}

fn rebase_folder_note_identity(
    identity: &FolderNoteIdentity,
    old_folder: &Path,
    new_folder: &Path,
) -> Option<(PathBuf, PathBuf)> {
    note_storage::rebase_display_and_canonical_paths(
        &identity.display_folder,
        &identity.canonical_folder,
        old_folder,
        new_folder,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filesystem::fixture;
    use lushtext_model::values::UnixSecs;
    use lushtext_model::workspace::{WorkspaceConfig, WorkspaceFolder, WorkspaceId};
    use tempfile::TempDir;

    fn create_dir(path: &Path) {
        fixture::create_dir_all(path);
    }

    fn folder_note_document(folder: &Path, text: &str, updated_at_secs: u64) -> FolderNoteDocument {
        FolderNoteDocument {
            identity: FolderNoteIdentity::from_folders(folder.to_path_buf(), folder.to_path_buf()),
            note: RichNoteBody {
                text: text.to_string(),
                created_at_secs: UnixSecs::new(1),
                updated_at_secs: UnixSecs::new(updated_at_secs),
            },
        }
    }

    #[test]
    fn folder_note_sidecar_directories_keep_current_and_legacy_names() {
        let data_dir = Path::new("/tmp/lushtext-data");

        assert_eq!(folder_notes_dir(data_dir), data_dir.join("folder-notes"));
        assert_eq!(
            legacy_folder_notes_dir(data_dir),
            data_dir.join("workspace-notes")
        );
    }

    #[test]
    fn save_and_load_roundtrip() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let folder = dir.path().join("workspace");
        create_dir(&folder);

        save_for_folder(dir.path(), &folder, &RichNoteBody::new("Project summary"))
            .expect("expected operation to succeed");
        let loaded = load_for_folder(dir.path(), &folder).expect("expected operation to succeed");

        let loaded = loaded.expect("expected folder note");
        assert_eq!(loaded.identity.display_folder, folder);
        assert_eq!(loaded.note.text, "Project summary");
    }

    #[test]
    fn load_for_folder_reads_legacy_sidecar_payload() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let folder = dir.path().join("workspace");
        create_dir(&folder);
        let identity = resolve_folder_note_identity(&folder).expect("folder identity");
        let legacy_path = legacy_folder_note_sidecar_path(dir.path(), &identity);
        fixture::create_dir_all(&legacy_folder_notes_dir(dir.path()));
        fixture::write_text(
            &legacy_path,
            &serde_json::json!({
                "kind": crate::persistence::json_format::KIND_LEGACY_WORKSPACE_NOTE_SIDECAR,
                "version": 1,
                "data": {
                    "identity": {
                        "display_root": folder,
                        "canonical_root": identity.canonical_folder,
                        "sidecar_id": identity.sidecar_id,
                    },
                    "note": RichNoteBody::new("Legacy project note"),
                }
            })
            .to_string(),
        );

        let loaded = load_for_folder(dir.path(), &folder)
            .expect("legacy sidecar should load")
            .expect("legacy note exists");

        assert_eq!(loaded.identity.display_folder, folder);
        assert_eq!(loaded.note.text, "Legacy project note");
    }

    #[test]
    fn load_for_folder_recovering_reports_corrupt_sidecar() {
        let dir = TempDir::new().expect("tempdir");
        let folder = dir.path().join("workspace");
        create_dir(&folder);
        let identity = resolve_folder_note_identity(&folder).expect("folder identity");
        let corrupt_sidecar =
            folder_notes_dir(dir.path()).join(note_storage::sidecar_filename(&identity.sidecar_id));
        fixture::create_dir_all(&folder_notes_dir(dir.path()));
        fixture::write_text(&corrupt_sidecar, "not folder note json");

        let load = load_for_folder_recovering(dir.path(), &folder)
            .expect("corrupt sidecar is recoverable");

        assert!(load.document.is_none());
        assert_eq!(load.diagnostics.len(), 1);
        assert_eq!(
            load.diagnostics[0].class,
            RecoveryMetadataClass::FolderNoteSidecar
        );
        assert!(
            !fs_metadata::exists(&corrupt_sidecar),
            "corrupt direct-load sidecar should be moved out of the normal load path"
        );
    }

    #[test]
    fn save_document_rewrites_legacy_kind_to_folder_note_kind() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let folder = dir.path().join("workspace");
        create_dir(&folder);
        let identity = resolve_folder_note_identity(&folder).expect("folder identity");
        let sidecar_path = folder_note_sidecar_path(dir.path(), &identity);
        fixture::create_dir_all(&folder_notes_dir(dir.path()));
        fixture::write_text(
            &sidecar_path,
            &serde_json::json!({
                "kind": crate::persistence::json_format::KIND_LEGACY_WORKSPACE_NOTE_SIDECAR,
                "version": 1,
                "data": {
                    "identity": {
                        "display_root": folder,
                        "canonical_root": identity.canonical_folder,
                        "sidecar_id": identity.sidecar_id,
                    },
                    "note": RichNoteBody::new("Legacy project note"),
                }
            })
            .to_string(),
        );

        save_document(
            dir.path(),
            &FolderNoteDocument {
                identity,
                note: RichNoteBody::new("Renamed folder note"),
            },
        )
        .expect("legacy-compatible replacement should save");

        let bytes = fixture::read_bytes(&sidecar_path);
        let saved: FolderNoteDocument = crate::persistence::json_format::parse_v1_payload(
            &bytes,
            crate::persistence::json_format::KIND_FOLDER_NOTE_SIDECAR,
        )
        .expect("saved sidecar should use the folder-note kind");
        assert_eq!(saved.note.text, "Renamed folder note");
    }

    #[test]
    fn empty_save_deletes_sidecar() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let folder = dir.path().join("workspace");
        create_dir(&folder);

        let identity = save_for_folder(dir.path(), &folder, &RichNoteBody::new("Remember this"))
            .expect("expected operation to succeed");
        save_for_folder(dir.path(), &folder, &RichNoteBody::new("   "))
            .expect("expected operation to succeed");

        let sidecar_path =
            folder_notes_dir(dir.path()).join(note_storage::sidecar_filename(&identity.sidecar_id));
        assert!(!fs_metadata::exists(&sidecar_path));
    }

    #[test]
    fn delete_for_folder_removes_existing_sidecar_and_ignores_missing() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let folder = dir.path().join("workspace");
        create_dir(&folder);

        let identity = save_for_folder(dir.path(), &folder, &RichNoteBody::new("Remember this"))
            .expect("expected operation to succeed");
        let sidecar_path =
            folder_notes_dir(dir.path()).join(note_storage::sidecar_filename(&identity.sidecar_id));

        delete_for_folder(dir.path(), &folder).expect("expected operation to succeed");
        assert!(!fs_metadata::exists(&sidecar_path));
        delete_for_folder(dir.path(), &folder).expect("expected missing sidecar to be a no-op");
    }

    #[test]
    fn delete_for_folder_reports_non_file_sidecar_errors() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let folder = dir.path().join("workspace");
        create_dir(&folder);

        let identity = save_for_folder(dir.path(), &folder, &RichNoteBody::new("Remember this"))
            .expect("expected operation to succeed");
        let sidecar_path =
            folder_notes_dir(dir.path()).join(note_storage::sidecar_filename(&identity.sidecar_id));
        fixture::remove_file(&sidecar_path);
        fixture::create_dir(&sidecar_path);

        let error =
            delete_for_folder(dir.path(), &folder).expect_err("directory sidecar should fail");
        assert!(matches!(
            error,
            FolderNoteError::DeleteSidecar { ref path, .. } if path == &sidecar_path
        ));
    }

    #[test]
    fn resolve_folder_note_identity_reports_canonicalize_error_for_missing_folder() {
        let dir = TempDir::new().expect("tempdir");
        let missing = dir.path().join("missing-folder");

        let error = resolve_folder_note_identity(&missing).expect_err("missing folder should fail");

        assert!(matches!(
            error,
            FolderNoteError::Canonicalize { ref path, .. } if path == &missing
        ));
    }

    #[test]
    fn move_folder_tree_reports_scan_error_when_sidecar_dir_is_file() {
        let dir = TempDir::new().expect("tempdir");
        let notes_root = folder_notes_dir(dir.path());
        fixture::write_text(&notes_root, "not a directory");

        let error = move_folder_tree(dir.path(), &dir.path().join("old"), &dir.path().join("new"))
            .expect_err("file at folder_notes_dir should fail scan");

        assert!(matches!(
            error,
            FolderNoteError::ScanDir { ref path, .. } if path == &notes_root
        ));
    }

    #[test]
    fn merge_folder_note_documents_returns_ambiguous_conflict_variant() {
        let source_folder = Path::new("/workspace/old");
        let target_folder = Path::new("/workspace/new");
        let source = folder_note_document(source_folder, "source folder note", 10);
        let target = folder_note_document(target_folder, "target folder note", 10);
        let target_identity = FolderNoteIdentity::from_folders(
            target_folder.to_path_buf(),
            target_folder.to_path_buf(),
        );

        let error = merge_folder_note_documents(source, target, target_identity)
            .expect_err("equal-timestamp distinct folder notes should conflict");

        assert!(matches!(
            error,
            FolderNoteError::AmbiguousConflict { ref path } if path == target_folder
        ));
    }

    #[test]
    fn move_folder_tree_returns_zero_when_sidecar_dir_is_missing() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let old_folder = dir.path().join("old");
        let new_folder = dir.path().join("new");

        let migrated = move_folder_tree(dir.path(), &old_folder, &new_folder)
            .expect("expected operation to succeed");

        assert_eq!(migrated, 0);
    }

    #[test]
    fn move_folder_tree_rewrites_note_identity_and_removes_old_sidecar() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let old_folder = dir.path().join("old-workspace");
        let new_folder = dir.path().join("new-workspace");
        create_dir(&old_folder);

        let old_identity =
            save_for_folder(dir.path(), &old_folder, &RichNoteBody::new("Project note"))
                .expect("expected operation to succeed");
        let old_sidecar_path = folder_notes_dir(dir.path())
            .join(note_storage::sidecar_filename(&old_identity.sidecar_id));

        fixture::rename(&old_folder, &new_folder);
        let migrated = move_folder_tree(dir.path(), &old_folder, &new_folder)
            .expect("expected operation to succeed");

        assert_eq!(migrated, 1);
        assert!(!fs_metadata::exists(&old_sidecar_path));
        let loaded =
            load_for_folder(dir.path(), &new_folder).expect("expected operation to succeed");
        let loaded = loaded.expect("expected moved folder note");
        assert_eq!(loaded.identity.display_folder, new_folder);
        assert_eq!(loaded.note.text, "Project note");
        let json_sidecars = fs_tree::scan_directory(
            &folder_notes_dir(dir.path()),
            DirectoryScanPolicy::visible_workspace(),
        )
        .expect("expected operation to succeed")
        .into_iter()
        .filter(|entry| entry.path.extension().and_then(OsStr::to_str) == Some("json"))
        .count();
        assert_eq!(json_sidecars, 1);
    }

    #[test]
    fn move_folder_tree_keeps_newest_duplicate_folder_note() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let old_folder = dir.path().join("old-workspace");
        let new_folder = dir.path().join("new-workspace");
        create_dir(&old_folder);
        create_dir(&new_folder);
        let old_identity = resolve_folder_note_identity(&old_folder).expect("old identity");
        let new_identity = resolve_folder_note_identity(&new_folder).expect("new identity");
        let old_sidecar_path = folder_notes_dir(dir.path())
            .join(note_storage::sidecar_filename(&old_identity.sidecar_id));
        save_document(
            dir.path(),
            &FolderNoteDocument {
                identity: old_identity,
                note: RichNoteBody {
                    text: "newer source folder note".to_string(),
                    created_at_secs: UnixSecs::new(1),
                    updated_at_secs: UnixSecs::new(20),
                },
            },
        )
        .expect("save old duplicate folder note");
        save_document(
            dir.path(),
            &FolderNoteDocument {
                identity: new_identity,
                note: RichNoteBody {
                    text: "older target folder note".to_string(),
                    created_at_secs: UnixSecs::new(1),
                    updated_at_secs: UnixSecs::new(10),
                },
            },
        )
        .expect("save target duplicate folder note");

        let migrated = move_folder_tree(dir.path(), &old_folder, &new_folder)
            .expect("newest note should merge");

        assert_eq!(migrated, 1);
        assert!(!fs_metadata::exists(&old_sidecar_path));
        let loaded = load_for_folder(dir.path(), &new_folder)
            .expect("load merged note")
            .expect("merged note exists");
        assert_eq!(loaded.note.text, "newer source folder note");
        assert_eq!(loaded.note.updated_at_secs, UnixSecs::new(20));
    }

    #[test]
    fn move_folder_tree_preserves_ambiguous_folder_note_conflict() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let old_folder = dir.path().join("old-workspace");
        let new_folder = dir.path().join("new-workspace");
        create_dir(&old_folder);
        create_dir(&new_folder);
        let old_identity = resolve_folder_note_identity(&old_folder).expect("old identity");
        let new_identity = resolve_folder_note_identity(&new_folder).expect("new identity");
        let old_sidecar_path = folder_notes_dir(dir.path())
            .join(note_storage::sidecar_filename(&old_identity.sidecar_id));
        let new_sidecar_path = folder_notes_dir(dir.path())
            .join(note_storage::sidecar_filename(&new_identity.sidecar_id));
        save_document(
            dir.path(),
            &FolderNoteDocument {
                identity: old_identity,
                note: RichNoteBody {
                    text: "source folder note".to_string(),
                    created_at_secs: UnixSecs::new(1),
                    updated_at_secs: UnixSecs::new(10),
                },
            },
        )
        .expect("save old duplicate folder note");
        save_document(
            dir.path(),
            &FolderNoteDocument {
                identity: new_identity,
                note: RichNoteBody {
                    text: "target folder note".to_string(),
                    created_at_secs: UnixSecs::new(1),
                    updated_at_secs: UnixSecs::new(10),
                },
            },
        )
        .expect("save target duplicate folder note");

        let error = move_folder_tree(dir.path(), &old_folder, &new_folder)
            .expect_err("ambiguous equal-timestamp notes should not be guessed");

        // The aggregate message reports the incomplete kind; the per-item cause
        // stays in the warning log.
        assert!(matches!(
            error,
            FolderNoteError::IncompleteMigration {
                failures: 1,
                migrated: 0,
            }
        ));
        assert!(fs_metadata::exists(&old_sidecar_path));
        assert!(fs_metadata::exists(&new_sidecar_path));
    }

    #[test]
    fn merge_folder_note_documents_keeps_newer_target_and_rehomes_identity() {
        let source_folder = Path::new("/workspace/old");
        let target_folder = Path::new("/workspace/new");
        let source = folder_note_document(source_folder, "older source note", 10);
        let target = folder_note_document(target_folder, "newer target note", 20);
        let target_identity = FolderNoteIdentity::from_folders(
            target_folder.to_path_buf(),
            target_folder.to_path_buf(),
        );

        let merged = merge_folder_note_documents(source, target, target_identity.clone())
            .expect("newer target should win");

        assert_eq!(merged.identity, target_identity);
        assert_eq!(merged.note.text, "newer target note");
        assert_eq!(merged.note.updated_at_secs, UnixSecs::new(20));
    }

    #[test]
    fn merge_folder_note_documents_accepts_same_note_at_same_timestamp() {
        let source_folder = Path::new("/workspace/old");
        let target_folder = Path::new("/workspace/new");
        let source = folder_note_document(source_folder, "same note", 10);
        let target = folder_note_document(target_folder, "same note", 10);
        let target_identity = FolderNoteIdentity::from_folders(
            target_folder.to_path_buf(),
            target_folder.to_path_buf(),
        );

        let merged = merge_folder_note_documents(source, target, target_identity.clone())
            .expect("identical equal-timestamp notes should merge without conflict");

        assert_eq!(merged.identity, target_identity);
        assert_eq!(merged.note.text, "same note");
        assert_eq!(merged.note.updated_at_secs, UnixSecs::new(10));
    }

    #[test]
    fn rebase_folder_note_identity_handles_display_and_canonical_prefixes() {
        let old_folder = Path::new("/project/old");
        let new_folder = Path::new("/project/new");
        let display_nested = FolderNoteIdentity::from_folders(
            PathBuf::from("/project/old/nested"),
            PathBuf::from("/canonical/elsewhere"),
        );
        let canonical_nested = FolderNoteIdentity::from_folders(
            PathBuf::from("/visible/elsewhere"),
            PathBuf::from("/project/old/nested"),
        );
        let unrelated = FolderNoteIdentity::from_folders(
            PathBuf::from("/project/other"),
            PathBuf::from("/canonical/other"),
        );

        let (display_folder, canonical_folder) =
            rebase_folder_note_identity(&display_nested, old_folder, new_folder)
                .expect("display folder should rebase");
        assert_eq!(display_folder, PathBuf::from("/project/new/nested"));
        assert_eq!(canonical_folder, PathBuf::from("/project/new/nested"));

        let (display_folder, canonical_folder) =
            rebase_folder_note_identity(&canonical_nested, old_folder, new_folder)
                .expect("canonical folder should rebase");
        assert_eq!(display_folder, PathBuf::from("/project/new/nested"));
        assert_eq!(canonical_folder, PathBuf::from("/project/new/nested"));

        assert!(rebase_folder_note_identity(&unrelated, old_folder, new_folder).is_none());
    }

    #[test]
    fn list_for_scope_uses_folder_identity_not_workspace_slot() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let folder = dir.path().join("workspace");
        create_dir(&folder);

        save_for_folder(dir.path(), &folder, &RichNoteBody::new("Reusable note"))
            .expect("expected operation to succeed");

        let workspaces = vec![WorkspaceConfig::with_one_folder(
            WorkspaceId::new("new-slot"),
            "Workspace",
            folder,
        )];
        let notes = list_folder_notes_for_scope(
            dir.path(),
            &workspaces,
            &WorkspaceScope::Workspace(WorkspaceId::new("new-slot")),
        )
        .expect("expected operation to succeed");

        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].note.text, "Reusable note");
    }

    #[test]
    fn list_for_scope_preserves_workspace_and_folder_order() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let first_parent = dir.path().join("first-parent");
        let first_child = first_parent.join("nested");
        let second_folder = dir.path().join("second");
        create_dir(&first_child);
        create_dir(&second_folder);

        save_for_folder(
            dir.path(),
            &first_parent,
            &RichNoteBody::new("first parent"),
        )
        .expect("save first parent folder note");
        save_for_folder(dir.path(), &first_child, &RichNoteBody::new("first child"))
            .expect("save first child folder note");
        save_for_folder(dir.path(), &second_folder, &RichNoteBody::new("second"))
            .expect("save second workspace folder note");

        let workspaces = vec![
            WorkspaceConfig::with_one_folder(
                WorkspaceId::new("z-second-but-listed-first"),
                "Zeta",
                second_folder.clone(),
            ),
            WorkspaceConfig::with_folders(
                WorkspaceId::new("a-first-but-listed-second"),
                "Alpha",
                vec![
                    WorkspaceFolder::new(first_parent.clone()),
                    WorkspaceFolder::new(first_child.clone()),
                ],
            ),
        ];

        let notes = list_folder_notes_for_scope(dir.path(), &workspaces, &WorkspaceScope::All)
            .expect("list folder notes");

        let folders = notes
            .iter()
            .map(|note| note.folder.clone())
            .collect::<Vec<_>>();
        assert_eq!(
            folders,
            vec![second_folder, first_parent, first_child],
            "Browse Notes folder-note rows should follow workspace order and then folder order"
        );
    }

    #[test]
    fn corrupt_folder_note_sidecar_is_quarantined_without_blocking_workspace() {
        let dir = TempDir::new().expect("tempdir");
        let folder = dir.path().join("workspace");
        create_dir(&folder);
        let identity = resolve_folder_note_identity(&folder).expect("folder identity");
        let corrupt_sidecar =
            folder_notes_dir(dir.path()).join(note_storage::sidecar_filename(&identity.sidecar_id));
        fixture::create_dir_all(&folder_notes_dir(dir.path()));
        fixture::write_text(&corrupt_sidecar, "not folder note json");

        let workspaces = vec![WorkspaceConfig::with_one_folder(
            WorkspaceId::new("workspace"),
            "Workspace",
            folder,
        )];
        let listing =
            list_folder_notes_for_scope_recovering(dir.path(), &workspaces, &WorkspaceScope::All)
                .expect("corrupt sidecar becomes absent");

        assert!(listing.notes.is_empty());
        assert_eq!(listing.diagnostics.len(), 1);
        assert_eq!(
            listing.diagnostics[0].class,
            RecoveryMetadataClass::FolderNoteSidecar
        );
        assert!(
            !fs_metadata::exists(&corrupt_sidecar),
            "corrupt sidecar should be moved out of normal load path"
        );
    }

    #[test]
    fn move_folder_tree_holds_target_write_guard_across_read_merge_write() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::Duration;

        let dir = TempDir::new().expect("tempdir");
        let old_folder = dir.path().join("old-workspace");
        let new_folder = dir.path().join("new-workspace");
        create_dir(&old_folder);
        create_dir(&new_folder);

        let old_identity = resolve_folder_note_identity(&old_folder).expect("old identity");
        let new_identity = resolve_folder_note_identity(&new_folder).expect("new identity");
        let new_sidecar_path = folder_note_sidecar_path(dir.path(), &new_identity);

        save_document(
            dir.path(),
            &FolderNoteDocument {
                identity: old_identity,
                note: RichNoteBody {
                    text: "older source folder note".to_string(),
                    created_at_secs: UnixSecs::new(1),
                    updated_at_secs: UnixSecs::new(15),
                },
            },
        )
        .expect("save old folder note");
        save_document(
            dir.path(),
            &FolderNoteDocument {
                identity: new_identity.clone(),
                note: RichNoteBody {
                    text: "stale target folder note".to_string(),
                    created_at_secs: UnixSecs::new(1),
                    updated_at_secs: UnixSecs::new(10),
                },
            },
        )
        .expect("save initial target folder note");

        let guard = fs_write::TargetWriteGuard::acquire(&new_sidecar_path).expect("target guard");
        let finished = Arc::new(AtomicBool::new(false));
        let finished_bg = Arc::clone(&finished);
        let data_dir = dir.path().to_path_buf();
        let old_bg = old_folder;
        let new_bg = new_folder.clone();
        let handle = std::thread::spawn(move || {
            let result = move_folder_tree(&data_dir, &old_bg, &new_bg);
            finished_bg.store(true, Ordering::SeqCst);
            result
        });

        std::thread::sleep(Duration::from_millis(80));
        assert!(
            !finished.load(Ordering::SeqCst),
            "move_folder_tree must block on TargetWriteGuard before reading target sidecar"
        );

        note_storage::save_json_file_recovering(
            dir.path(),
            &new_sidecar_path,
            RecoveryMetadataClass::FolderNoteSidecar,
            &FolderNoteDocument {
                identity: new_identity,
                note: RichNoteBody {
                    text: "concurrent newer folder note".to_string(),
                    created_at_secs: UnixSecs::new(1),
                    updated_at_secs: UnixSecs::new(50),
                },
            },
        )
        .expect("write concurrent target update under guard");
        drop(guard);

        let migrated = handle.join().expect("thread").expect("move_folder_tree");
        assert_eq!(migrated, 1);

        let loaded = load_for_folder(dir.path(), &new_folder)
            .expect("load merged folder note")
            .expect("merged folder note exists");
        assert_eq!(loaded.note.text, "concurrent newer folder note");
    }
}
