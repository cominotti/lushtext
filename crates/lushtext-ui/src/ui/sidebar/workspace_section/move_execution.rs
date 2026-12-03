// SPDX-License-Identifier: GPL-3.0-or-later

//! `execution` role for the workspace tree workflow's **move to folder** stage
//! order: folder-chooser prompt, pure pre-flight and worker authorization, tracked
//! filesystem/sidecar migration, and tree/tab projection.
//!
//! # Role
//!
//! Coordination, `execution`, qualified by the stage order it serves, nested under the
//! workflow's canonical role home in `ui/sidebar/`.

use std::path::{Path, PathBuf};

use glib::prelude::*;
use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk4::prelude::*;
use lushtext_model::persistence::move_target::{
    DestinationTargetState, MoveEntryKind, MoveRefusal, MoveSourceScope, MoveTargetFacts,
    MoveTargetVerdict, classify_destination_relation, move_target_disposition,
};
use lushtext_model::values::SharedPath;
use lushtext_services::coordination::notifications::NotificationSeverity;
use lushtext_services::filesystem::{
    metadata as fs_metadata,
    types::{FileKind, PathStatus},
};
use lushtext_services::persistence::{
    json_store,
    migration_ledger::{
        self, MigrationDiagnostic, MoveTargetKind, TrackedMoveError, TrackedMoveRequest,
        TrackedRenameDurability, TrackedRenameError,
    },
};

use super::FileTreeItem;
use super::file_execution::report_post_transition_warnings;
use crate::ui::sidebar::policy::RenameDurability;

struct CompletedMove {
    old_path: PathBuf,
    new_path: PathBuf,
    destination_dir: PathBuf,
    is_dir: bool,
    durability: RenameDurability,
    kind_failures: Vec<MigrationDiagnostic>,
    commit_warning: Option<String>,
}

enum MoveFailure {
    Refused(MoveRefusal),
    LedgerRefusal(String),
    Io(String),
}

impl super::LushtextWorkspaceSection {
    /// Open a folder chooser for the targeted non-root file or directory and
    /// dispatch [`Self::move_item_to_folder`] on explicit confirmation.
    pub(crate) fn prompt_move_to_folder(&self) {
        let target_path = {
            let imp = self.imp();
            let context_target = imp
                .tree_state
                .borrow()
                .context_menus
                .target
                .as_ref()
                .map(|target| target.path.clone());
            let selected_target = imp
                .file_tree_view
                .model()
                .and_downcast::<gtk4::SingleSelection>()
                .and_then(|sel| sel.selected_item())
                .and_downcast::<gtk4::TreeListRow>()
                .and_then(|row| row.item())
                .and_downcast::<FileTreeItem>()
                .and_then(|item| item.path())
                .map(SharedPath::from);
            context_target.or(selected_target)
        };
        let Some(source_path) = target_path else {
            return;
        };
        if self.is_top_level_workspace_folder(&source_path) {
            self.emit_message(
                MoveRefusal::TopLevelFolderCannotMove.message(),
                NotificationSeverity::Warning,
            );
            return;
        }
        let Some(window) = self.root().and_downcast::<gtk4::Window>() else {
            return;
        };

        let mut builder = gtk4::FileDialog::builder()
            .title("Move to Folder")
            .modal(true);
        if let Some(parent) = source_path.parent() {
            builder = builder.initial_folder(&gio::File::for_path(parent));
        }
        let dialog = builder.build();
        let section_weak = self.downgrade();
        let source_for_dialog = source_path;
        dialog.select_folder(Some(&window), gio::Cancellable::NONE, move |result| {
            let Ok(folder) = result else {
                return;
            };
            let Some(destination_dir) = folder.path() else {
                return;
            };
            if let Some(section) = section_weak.upgrade() {
                section.move_item_to_folder(&source_for_dialog, &destination_dir);
            }
        });
    }

    /// Move a non-root workspace file or folder into `destination_dir` using
    /// pure policy validation, [`migration_ledger::execute_tracked_move`], and
    /// open-tab / tree updates.
    pub fn move_item_to_folder(&self, source_path: &Path, destination_dir: &Path) {
        let source_scope = if self.is_top_level_workspace_folder(source_path) {
            MoveSourceScope::TopLevelFolder
        } else {
            MoveSourceScope::NestedWorkspaceItem
        };
        let relation = classify_destination_relation(source_path, destination_dir);
        let preflight = move_target_disposition(MoveTargetFacts {
            source_scope,
            entry_kind: MoveEntryKind::File,
            relation,
            target_state: DestinationTargetState::FreeSameFilesystem,
        });
        if let MoveTargetVerdict::Refuse(refusal) = preflight {
            self.emit_message(refusal.message(), NotificationSeverity::Warning);
            return;
        }

        let Some(file_name) = source_path.file_name() else {
            self.emit_message(
                "Cannot move path without a filename.",
                NotificationSeverity::Warning,
            );
            return;
        };
        let old_path = source_path.to_path_buf();
        let dest_dir = destination_dir.to_path_buf();
        let new_path = dest_dir.join(file_name);
        let display_name = super::super::file_tree_item::display_name_for_path(&new_path);

        gtk_lush_tasks::spawn_blocking_then(
            self.clone(),
            move || execute_move_on_worker(&old_path, &dest_dir, &new_path),
            move |section, result| match result {
                Ok(completed) => {
                    let _ = section.remove_from_model(&completed.old_path);
                    if completed.is_dir {
                        section.rename_expanded_subtree(&completed.old_path, &completed.new_path);
                    }
                    let mut refresh = vec![completed.destination_dir.clone()];
                    if let Some(dest_parent) = completed.destination_dir.parent() {
                        refresh.push(dest_parent.to_path_buf());
                    }
                    if let Some(src_parent) = completed.old_path.parent() {
                        refresh.push(src_parent.to_path_buf());
                    }
                    section.queue_auto_refresh(refresh);
                    section.notify_file_renamed(&completed.old_path, &completed.new_path);

                    report_post_transition_warnings(
                        &section,
                        "Moved",
                        &completed.old_path,
                        &completed.new_path,
                        &display_name,
                        &completed.durability,
                        &completed.kind_failures,
                        completed.commit_warning.as_deref(),
                    );
                }
                Err(MoveFailure::Refused(refusal)) => {
                    section.emit_message(refusal.message(), NotificationSeverity::Warning);
                }
                Err(MoveFailure::LedgerRefusal(detail)) => {
                    tracing::warn!(
                        "Refused move: pre-rename migration journal failed: {}",
                        detail
                    );
                    section.emit_message(
                        "Move refused: migration journal unavailable; item was left untouched.",
                        NotificationSeverity::Warning,
                    );
                }
                Err(MoveFailure::Io(error)) => {
                    tracing::error!("Failed to move item: {}", error);
                    section.emit_message(
                        &format!("Could not move item: {error}"),
                        NotificationSeverity::Error,
                    );
                }
            },
        );
    }

    fn is_top_level_workspace_folder(&self, path: &Path) -> bool {
        let tree = self.imp().tree_state.borrow();
        tree.workspace_folder_ids.contains_key(path)
            || tree
                .original_folders
                .iter()
                .any(|entry| entry.path() == path)
    }
}

fn execute_move_on_worker(
    old_path: &Path,
    destination_dir: &Path,
    new_path: &Path,
) -> Result<CompletedMove, MoveFailure> {
    let source_facts =
        fs_metadata::file_facts(old_path).map_err(|e| MoveFailure::Io(e.to_string()))?;
    let dest_facts =
        fs_metadata::file_facts(destination_dir).map_err(|e| MoveFailure::Io(e.to_string()))?;
    let is_dir = source_facts.kind == FileKind::Directory;
    let entry_kind = if is_dir {
        MoveEntryKind::Directory
    } else {
        MoveEntryKind::File
    };
    let target_status = fs_metadata::path_status(new_path);
    let target_state = match target_status {
        Ok(PathStatus::Missing) => {
            let cross_device = match (source_facts.identity(), dest_facts.identity()) {
                (Some(src_id), Some(dst_id)) => src_id.device != dst_id.device,
                _ => false,
            };
            if cross_device {
                DestinationTargetState::FreeCrossDevice
            } else {
                DestinationTargetState::FreeSameFilesystem
            }
        }
        Ok(PathStatus::File | PathStatus::Directory | PathStatus::Other) => {
            DestinationTargetState::Occupied
        }
        Err(error) => return Err(MoveFailure::Io(error.to_string())),
    };

    let verdict = move_target_disposition(MoveTargetFacts {
        source_scope: MoveSourceScope::NestedWorkspaceItem,
        entry_kind,
        relation: classify_destination_relation(old_path, destination_dir),
        target_state,
    });
    if let MoveTargetVerdict::Refuse(refusal) = verdict {
        return Err(MoveFailure::Refused(refusal));
    }

    let move_kind = if is_dir {
        MoveTargetKind::Directory
    } else {
        MoveTargetKind::File
    };
    let data_dir = json_store::data_dir();
    let outcome = migration_ledger::execute_tracked_move(TrackedMoveRequest::new(
        &data_dir, old_path, new_path, move_kind,
    ))
    .map_err(|error| match error {
        TrackedMoveError::CrossDeviceDirectory => {
            MoveFailure::Refused(MoveRefusal::CrossDeviceDirectoryUnsupported)
        }
        TrackedMoveError::Rename(TrackedRenameError::DestinationExists { .. }) => {
            MoveFailure::Refused(MoveRefusal::DestinationAlreadyExists)
        }
        TrackedMoveError::Rename(TrackedRenameError::PreRenameLedger(err)) => {
            MoveFailure::LedgerRefusal(err.to_string())
        }
        TrackedMoveError::Rename(TrackedRenameError::OperationLockPoisoned) => {
            MoveFailure::LedgerRefusal("migration lock poisoned".to_string())
        }
        TrackedMoveError::Rename(TrackedRenameError::RenameIo(err)) => {
            MoveFailure::Io(err.to_string())
        }
    })?;

    let durability = match outcome.durability {
        TrackedRenameDurability::Confirmed => RenameDurability::Confirmed,
        TrackedRenameDurability::Unconfirmed(err) => RenameDurability::Unconfirmed(err),
    };
    Ok(CompletedMove {
        old_path: old_path.to_path_buf(),
        new_path: new_path.to_path_buf(),
        destination_dir: destination_dir.to_path_buf(),
        is_dir,
        durability,
        kind_failures: outcome.kind_failures,
        commit_warning: outcome.post_rename_commit_warning,
    })
}
