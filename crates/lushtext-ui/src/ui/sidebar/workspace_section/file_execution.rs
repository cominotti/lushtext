// SPDX-License-Identifier: GPL-3.0-or-later

//! `execution` role for the workspace tree workflow's **file operation** stage order:
//! create, inline rename, and confirmed delete.
//!
//! # Role
//!
//! Coordination, `execution`, qualified by the stage order it serves, nested under the
//! workflow's canonical role home in `ui/sidebar/`. Renamed from `actions.rs`, which
//! named no job at all: "actions" described the GTK plumbing the entry points happen to
//! arrive through, not the ordered stages this module owns.
//!
//! # Inversions to be aware of
//!
//! Every destructive stage here crosses a worker. `show_delete_confirmation` captures the
//! confirmed object's `link_inode` while the **user-paced** dialog is open and rechecks it
//! under the target write guard on the worker, so control resumes in the completion, not
//! at the dialog. `create_unique` and the rename stage carry a `FileOperationTicket` for
//! the same reason: the row, the section's live context, and the name on disk can all
//! change while the worker runs.

use super::{DirectoryEmptiness, FileTreeItem};
use crate::ui::accessibility;
use crate::ui::sidebar::policy::{
    self, MAX_UNIQUE_NAME_ATTEMPTS, RENAME_DURABILITY_WARNING_SEVERITY, RenameDurability,
    RenameIntent, WorkspaceRenameRefusal, rename_durability_warning,
};
use crate::ui::sidebar::seams::{FileOperationFacts, FileOperationTargetKind, FileOperationTicket};
use glib::prelude::*;
use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk4::prelude::*;
use libadwaita::prelude::*;
use lushtext_model::persistence::migration_ledger::MigrationKind;
use lushtext_model::values::SharedPath;
use lushtext_services::coordination::notifications::NotificationSeverity;
use lushtext_services::filesystem::{
    metadata as fs_metadata, mutate as fs_mutate, write as fs_write,
};
use lushtext_services::persistence::{
    json_store,
    migration_ledger::{self, TrackedRenameDurability, TrackedRenameError, TrackedRenameRequest},
};
use std::path::{Path, PathBuf};

/// Result of one user-confirmed delete, separating a safety refusal from a failure.
///
/// # Why a refusal is its own outcome
///
/// The delete confirmation is user-paced, so an unbounded amount of time passes
/// between the dialog naming an object and the user answering. The path is only a
/// *name*; over that window the sidebar's own inline rename, an editor Save As, or
/// an external `mv` can make the name refer to a different object. Deleting the
/// name rather than the confirmed object destroys whatever now answers to it —
/// and the confirmed-directory branch is deliberately recursive, so the blast
/// radius is a whole unrelated subtree with no undo.
///
/// Kind substitution alone fails safe (`remove_dir_all` on a regular file is
/// `ENOTDIR`, `remove_file` on a directory is `EISDIR`), so the dangerous case is
/// **same-kind** substitution, which the inode recheck is what catches.
///
/// A refusal is therefore not an error: nothing was destroyed, and the tree row is
/// left alone because it no longer describes what the user confirmed.
enum ConfirmedDeleteOutcome {
    /// The confirmed object was removed, or was already gone.
    ///
    /// Both reach the same completion because the user's intent is satisfied either
    /// way and the tree row must be reconciled either way.
    Removed,
    /// The path refers to a **different** object than the one confirmed, or the
    /// confirmed object's identity was never readable; nothing was deleted.
    RefusedIdentityChanged,
    /// The removal was attempted against the confirmed object and failed.
    Failed(std::io::Error),
}

impl super::LushtextWorkspaceSection {
    // --- File tree operations ---

    /// Create a new file or directory inside (or alongside) the right-clicked item.
    /// The filesystem operation runs on a background thread to avoid blocking
    /// the UI, especially when `create_unique` retries on name collisions.
    pub(crate) fn create_new_item(&self, is_dir: bool) {
        let imp = self.imp();
        let target = imp.tree_state.borrow().context_menus.target.clone();
        let Some(target) = target else {
            return;
        };
        let context_path = target.path;

        let target_dir = if target.is_dir {
            context_path.clone()
        } else {
            match context_path.parent() {
                Some(p) => SharedPath::from(p),
                None => return,
            }
        };

        let base = if is_dir { "New Folder" } else { "New File" };
        let context_is_dir = target.is_dir;
        let target_dir_for_bg = target_dir.clone();

        gtk_lush_tasks::spawn_blocking_then(
            self.clone(),
            move || create_unique(&target_dir_for_bg, base, is_dir),
            move |section, result| {
                let temp_path = match result {
                    Ok(p) => p,
                    Err(e) => {
                        tracing::error!(
                            "Failed to create new item in {}: {}",
                            target_dir.display(),
                            e
                        );
                        return;
                    }
                };

                let mut was_collapsed = false;
                if context_is_dir
                    && let Some(row) = section.find_dir_row(&context_path)
                    && !row.is_expanded()
                {
                    was_collapsed = true;
                    row.set_expanded(true);
                }

                let new_item = FileTreeItem::new(temp_path, is_dir, DirectoryEmptiness::Unchecked);
                new_item.set_pending_rename(true);
                section.imp().update_flags(|f| f.is_new_item = true);

                if was_collapsed {
                    let section_weak = section.downgrade();
                    // Schedule on GTK's main loop after expansion so the child
                    // model exists before this code looks up and appends to its store.
                    glib::idle_add_local_once(move || {
                        if let Some(section) = section_weak.upgrade()
                            && let Some(store) = section.find_store_for_dir(&target_dir)
                        {
                            section.append_item_preserving_placeholder(
                                &store,
                                &target_dir,
                                &new_item,
                            );
                        }
                    });
                } else if let Some(store) = section.find_store_for_dir(&target_dir) {
                    section.append_item_preserving_placeholder(&store, &target_dir, &new_item);
                }
            },
        );
    }

    /// Start inline rename for the right-clicked item.
    pub(crate) fn begin_rename(&self) {
        let imp = self.imp();
        let target = imp.tree_state.borrow().context_menus.target.clone();
        let Some(target) = target else { return };
        let path = target.path;
        let expander = target.expander;

        let content_box = expander
            .child()
            .and_downcast::<gtk4::Box>()
            .expect("expander child is Box");

        let mut child = content_box.first_child();
        let mut icon = None;
        while let Some(widget) = child {
            child = widget.next_sibling();
            if let Ok(image) = widget.downcast::<gtk4::Image>() {
                icon = Some(image);
                break;
            }
        }
        let icon = icon.expect("row content contains Image");

        let label = icon
            .next_sibling()
            .and_downcast::<gtk4::Label>()
            .expect("second child is Label");

        let name = path
            .file_name()
            .map_or_default(|n| n.to_string_lossy().into_owned());

        let entry = gtk4::Entry::new();
        crate::ui::entry_paste_cap::cap_single_line_inserts(&entry);
        entry.set_text(&name);
        entry.set_hexpand(true);
        let is_new = imp.flags().is_new_item;
        let kind = if target.is_dir { "folder" } else { "file" };
        let entry_label = if is_new {
            format!("Name new {kind}")
        } else {
            format!("Rename {name}")
        };
        let entry_description = if is_new {
            format!(
                "Enter confirms the new {kind}. Escape cancels and removes the temporary {kind}."
            )
        } else {
            "Enter confirms the new name. Escape cancels rename.".to_string()
        };
        accessibility::set_labelled_description(&entry, &entry_label, &entry_description);
        accessibility::set_key_shortcuts(&entry, "Enter, Escape");
        entry.set_tooltip_text(Some(&entry_description));

        label.set_visible(false);
        content_box.append(&entry);
        entry.grab_focus();
        entry.select_region(0, -1);

        // Entry, key, and focus handlers use weak row widgets so the signal
        // closures cannot keep recycled or detached inline-rename rows alive.
        let section_weak = self.downgrade();
        let path_c = path.clone();
        let label_weak = label.downgrade();
        let box_weak = content_box.downgrade();
        entry.connect_activate(move |entry| {
            if let (Some(section), Some(label), Some(content_box)) = (
                section_weak.upgrade(),
                label_weak.upgrade(),
                box_weak.upgrade(),
            ) {
                section.confirm_rename(&path_c, entry, &label, &content_box, is_new);
            }
        });

        let key_ctl = gtk4::EventControllerKey::new();
        let section_weak = self.downgrade();
        let path_c = path.clone();
        let entry_weak = entry.downgrade();
        let label_weak = label.downgrade();
        let box_weak = content_box.downgrade();
        key_ctl.connect_key_pressed(move |_, key, _, _| {
            if key == gdk4::Key::Escape {
                if let (Some(entry), Some(label), Some(content_box)) = (
                    entry_weak.upgrade(),
                    label_weak.upgrade(),
                    box_weak.upgrade(),
                ) {
                    if is_new {
                        if let Some(section) = section_weak.upgrade() {
                            section.cancel_new_item(&path_c, &entry, &label, &content_box);
                        }
                    } else {
                        cancel_rename(&entry, &label, &content_box);
                    }
                }
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        entry.add_controller(key_ctl);

        let focus_ctl = gtk4::EventControllerFocus::new();
        let section_weak = self.downgrade();
        let path_c = path;
        let entry_weak = entry.downgrade();
        let label_weak = label.downgrade();
        let box_weak = content_box.downgrade();
        // `leave` is emitted inside GTK's focus crossing, while the window
        // still walks from the old focus (the entry's text) to the common
        // ancestor. Removing the entry there cuts that walk off, and GTK 4.24
        // then spins on `gtk_widget_get_parent (NULL)` (`gtkwindow.c`,
        // `synthesize_focus_change_events`; originating in
        // `slice-large-directory-collapse` task 9.12). So the teardown runs
        // after the crossing, and only if the window's focus is no longer in
        // the entry: a window that merely lost activation (another window
        // took the focus) also emits `leave`, and keeps the rename.
        focus_ctl.connect_leave(move |_| {
            let section_weak = section_weak.clone();
            let path_c = path_c.clone();
            let entry_weak = entry_weak.clone();
            let label_weak = label_weak.clone();
            let box_weak = box_weak.clone();
            glib::idle_add_local_once(move || {
                let (Some(entry), Some(label), Some(content_box)) = (
                    entry_weak.upgrade(),
                    label_weak.upgrade(),
                    box_weak.upgrade(),
                ) else {
                    return;
                };
                let focus_in_entry = entry
                    .root()
                    .and_then(|root| root.focus())
                    .is_some_and(|focus| focus == entry || focus.is_ancestor(&entry));
                if focus_in_entry {
                    return;
                }
                if is_new {
                    if let Some(section) = section_weak.upgrade() {
                        section.cancel_new_item(&path_c, &entry, &label, &content_box);
                    }
                } else {
                    cancel_rename(&entry, &label, &content_box);
                }
            });
        });
        entry.add_controller(focus_ctl);
    }

    fn confirm_rename(
        &self,
        old_path: &SharedPath,
        entry: &gtk4::Entry,
        label: &gtk4::Label,
        content_box: &gtk4::Box,
        is_new: bool,
    ) {
        // Guard: if the entry was already removed from its parent box (by a
        // prior confirm or cancel), this is a double-fire from the focus-out
        // handler. Skip to avoid operating on a detached widget.
        if entry.parent().is_none() {
            return;
        }

        let intent = policy::rename_intent(old_path, entry.text().as_str());
        let RenameIntent::Rename {
            new_path,
            new_name: new_name_owned,
        } = intent
        else {
            if is_new {
                self.cancel_new_item(old_path, entry, label, content_box);
            } else {
                cancel_rename(entry, label, content_box);
            }
            return;
        };

        // Captured once, at dispatch. The live `context_target` cell is replaced
        // by any right-click, by a new-item bind, and cleared on row recycling,
        // so re-reading it in the completion could apply this rename's row
        // projection to a different file's row. See `sidebar::seams`.
        let (is_dir, row) = {
            let tree = self.imp().tree_state.borrow();
            (
                tree.context_menus
                    .target
                    .as_ref()
                    .is_some_and(|target| target.is_dir),
                tree.context_menus
                    .target
                    .as_ref()
                    .and_then(|target| target.expander.list_row()),
            )
        };
        let ticket =
            FileOperationTicket::new(old_path.clone(), FileOperationTargetKind { is_dir, is_new });

        // Restore the row immediately so focus-out cannot start a second rename
        // while the filesystem rename runs.
        let label = label.clone();
        cancel_rename(entry, &label, content_box);

        let worker_ticket = ticket.clone();
        gtk_lush_tasks::spawn_blocking_then(
            self.clone(),
            move || {
                #[cfg(feature = "test-utils")]
                crate::ui::sidebar::test_policy::delay_rename_worker();
                let outcome = if worker_ticket.is_new() {
                    rename_target_guarded(worker_ticket.path(), &new_path)
                        .map(|durability| (durability, Vec::new(), None))
                } else {
                    let data_dir = json_store::data_dir();
                    match migration_ledger::execute_tracked_rename(TrackedRenameRequest {
                        data_dir: &data_dir,
                        old_path: worker_ticket.path(),
                        new_path: &new_path,
                        kinds: &MigrationKind::ALL,
                    }) {
                        Ok(result) => {
                            let durability = match result.durability {
                                TrackedRenameDurability::Confirmed => RenameDurability::Confirmed,
                                TrackedRenameDurability::Unconfirmed(error) => {
                                    RenameDurability::Unconfirmed(error)
                                }
                            };
                            Ok((
                                durability,
                                result.kind_failures,
                                result.post_rename_commit_warning,
                            ))
                        }
                        Err(TrackedRenameError::DestinationExists { name }) => {
                            Err(RenameFailure::Refused(
                                WorkspaceRenameRefusal::DestinationExists { name },
                            ))
                        }
                        Err(TrackedRenameError::PreRenameLedger(error)) => {
                            Err(RenameFailure::LedgerRefusal(error.to_string()))
                        }
                        Err(TrackedRenameError::RenameIo(error)) => Err(RenameFailure::Io(error)),
                        Err(TrackedRenameError::OperationLockPoisoned) => Err(RenameFailure::Io(
                            std::io::Error::other("migration-operation lock poisoned"),
                        )),
                    }
                };
                (SharedPath::from(new_path), outcome)
            },
            move |section, (new_path, outcome)| {
                let imp = section.imp();
                let old_path = ticket.shared_path().clone();
                match outcome {
                    // One arm for both durabilities: a rename whose directory
                    // sync failed has still happened, so it is projected exactly
                    // like a confirmed one (row, cache, watch, callbacks), and
                    // only then warned about.
                    Ok((durability, kind_failures, commit_warning)) => {
                        let facts = FileOperationFacts::new(
                            row.as_ref()
                                .and_then(gtk4::TreeListRow::item)
                                .and_downcast::<FileTreeItem>()
                                .and_then(|item| item.shared_path()),
                        );
                        if let Some(tree_row) = row.as_ref()
                            && ticket.row_is_current(&facts)
                            && let Some(file_item) = tree_row.item().and_downcast::<FileTreeItem>()
                        {
                            if ticket.is_dir() {
                                // Move expansion intent to the new prefix before
                                // the old subtree state is retired; the renamed
                                // rows stay expanded in place.
                                section.rename_expanded_subtree(&old_path, &new_path);
                                super::scan_execution::retire_dir_subtrees(
                                    &section,
                                    &[old_path.to_path_buf()],
                                );
                                imp.tree_state
                                    .borrow_mut()
                                    .dir_rows
                                    .insert(new_path.to_path_buf(), tree_row.downgrade());
                            }
                            file_item.set_shared_path(new_path.clone());
                            // `set_path` mutates the row model in place, so the
                            // flattened model emits no splice for the watcher mirror.
                            section.refresh_workspace_watch_row(tree_row);
                            section.rename_cached_item(&old_path, &new_path);
                            if file_item.emptiness().is_empty() {
                                label.set_markup(&format!(
                                    "{} <span alpha=\"60%\"><i>(Empty)</i></span>",
                                    glib::markup_escape_text(&new_name_owned)
                                ));
                            } else {
                                label.set_label(&new_name_owned);
                            }
                        } else {
                            // The row this rename was issued for is gone or now
                            // describes another file. The rename itself
                            // succeeded, so repair the watcher mirror and the
                            // item cache through the section rather than through
                            // a stale row, and let the next refresh re-project.
                            if ticket.is_dir() {
                                section.rename_expanded_subtree(&old_path, &new_path);
                                super::scan_execution::retire_dir_subtrees(
                                    &section,
                                    &[old_path.to_path_buf()],
                                );
                            }
                            section.rename_cached_item(&old_path, &new_path);
                            section.request_workspace_watch_restart();
                        }
                        imp.update_flags(|f| f.is_new_item = false);

                        if ticket.is_new() && !ticket.is_dir() {
                            section.notify_file_created(&new_path);
                        } else if !ticket.is_new() {
                            section.notify_file_renamed(&old_path, &new_path);
                        }

                        report_post_transition_warnings(
                            &section,
                            "Renamed",
                            &old_path,
                            &new_path,
                            &new_name_owned,
                            &durability,
                            &kind_failures,
                            commit_warning.as_deref(),
                        );
                    }
                    Err(RenameFailure::Refused(refusal)) => {
                        // Refusing is the whole point: the platform rename
                        // silently replaces a regular destination, and the
                        // replaced file's contents are unrecoverable.
                        section.emit_message(&refusal.message(), NotificationSeverity::Warning);
                        if ticket.is_new() {
                            imp.update_flags(|f| f.is_new_item = false);
                            // A refused *first* name still leaves the created
                            // placeholder on disk and in the tree, so it needs the
                            // same cleanup an I/O failure gets.
                            spawn_temp_item_cleanup(old_path.clone(), ticket.is_dir());
                            let _ = section.remove_from_model(&old_path);
                        }
                    }
                    Err(RenameFailure::LedgerRefusal(detail)) => {
                        tracing::warn!(
                            "Refused rename {} -> {}: pre-rename migration journal failed: {}",
                            old_path.display(),
                            new_path.display(),
                            detail
                        );
                        section.emit_message(
                            "Rename refused: migration journal unavailable; file was left untouched.",
                            NotificationSeverity::Warning,
                        );
                    }
                    // Reached only when nothing moved: identity resolution or a
                    // before-rename failure of the rename step itself.
                    Err(RenameFailure::Io(error)) => {
                        tracing::error!("Failed to rename {}: {}", old_path.display(), error);
                        if ticket.is_new() {
                            imp.update_flags(|f| f.is_new_item = false);
                            spawn_temp_item_cleanup(old_path.clone(), ticket.is_dir());
                            let _ = section.remove_from_model(&old_path);
                        }
                    }
                }
            },
        );
    }

    fn cancel_new_item(
        &self,
        temp_path: &SharedPath,
        entry: &gtk4::Entry,
        label: &gtk4::Label,
        content_box: &gtk4::Box,
    ) {
        if entry.parent().is_none() {
            return;
        }
        cancel_rename(entry, label, content_box);
        self.imp().update_flags(|f| f.is_new_item = false);

        // Uses the captured context target instead of stat to avoid a synchronous syscall.
        let is_dir = self
            .imp()
            .tree_state
            .borrow()
            .context_menus
            .target
            .as_ref()
            .is_some_and(|target| target.is_dir);
        spawn_temp_item_cleanup(temp_path.clone(), is_dir);

        let _ = self.remove_from_model(temp_path);
    }

    pub(crate) fn show_delete_confirmation(&self) {
        let imp = self.imp();
        let target = imp.tree_state.borrow().context_menus.target.clone();
        let Some(target) = target else { return };
        let path = target.path;
        let is_dir = target.is_dir;

        let name = super::super::file_tree_item::display_name_for_path(&path);

        let kind = if is_dir { "directory" } else { "file" };

        let dialog = libadwaita::AlertDialog::builder()
            .heading(format!("Delete '{name}'?"))
            .body(format!("This will permanently delete the {kind}."))
            .build();
        dialog.add_response("cancel", "Cancel");
        dialog.add_response("delete", "Delete");
        dialog.set_response_appearance("delete", libadwaita::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");

        // Identity of the object the dialog's heading names, captured while the
        // user is being asked. The confirmation window is user-paced and
        // unbounded, so the name can come to refer to a different object before
        // the answer arrives; see `ConfirmedDeleteOutcome`.
        // `link_inode`, not `inode`: the object the user confirmed is the directory
        // entry they pointed at. `inode` follows a final symlink, so a dangling link
        // has no readable identity and the recheck below would refuse forever, leaving
        // a confirmed delete silently doing nothing.
        let expected_inode = fs_metadata::link_inode(&path).ok();

        let section_weak = self.downgrade();
        let path_c = path;
        dialog.connect_response(None::<&str>, move |_, response| {
            if response != "delete" {
                return;
            }
            let Some(section) = section_weak.upgrade() else {
                return;
            };

            let path_for_io = path_c.clone();
            gtk_lush_tasks::spawn_blocking_then(
                section,
                move || {
                    // Ordered against in-app writers for the same target: an
                    // editor save in flight must not have its temp-file rename
                    // land after this unlink and resurrect the deleted name.
                    //
                    // The directory branch is `remove_dir_all_if_exists` and is
                    // deliberately **recursive** — this is the user's explicit,
                    // confirmed "Delete this directory". That is unlike the
                    // placeholder cleanup below, whose directory branch is
                    // empty-only precisely because nothing there was confirmed.
                    let _guard = match fs_write::TargetWriteGuard::acquire(&path_for_io) {
                        Ok(guard) => guard,
                        Err(error) => {
                            return (path_for_io, ConfirmedDeleteOutcome::Failed(error));
                        }
                    };
                    // Recheck identity under the guard, exactly as
                    // `spawn_temp_item_cleanup` does and as its own contract
                    // requires: never delete by path alone. The decision itself
                    // is pure and lives in `policy`, so it carries mutation
                    // coverage rather than sitting inline in a GTK closure.
                    let current_inode = fs_metadata::link_inode(&path_for_io).ok();
                    match policy::confirmed_delete_verdict(expected_inode, current_inode) {
                        policy::ConfirmedDeleteVerdict::Proceed => {}
                        policy::ConfirmedDeleteVerdict::ReconcileAlreadyGone => {
                            // Nothing to destroy: the confirmed object is already gone.
                            // Reconcile the row exactly as the pre-recheck code did
                            // through `remove_*_if_exists`, rather than reporting a
                            // failed delete for an object that is not there.
                            return (path_for_io, ConfirmedDeleteOutcome::Removed);
                        }
                        policy::ConfirmedDeleteVerdict::RefuseIdentityChanged => {
                            return (path_for_io, ConfirmedDeleteOutcome::RefusedIdentityChanged);
                        }
                    }
                    let outcome = if is_dir {
                        fs_mutate::remove_dir_all_if_exists(&path_for_io)
                    } else {
                        fs_mutate::remove_file_if_exists(&path_for_io)
                    };
                    let outcome = match outcome {
                        Ok(_) => ConfirmedDeleteOutcome::Removed,
                        Err(error) => ConfirmedDeleteOutcome::Failed(error),
                    };
                    (path_for_io, outcome)
                },
                |section, (path, outcome)| match outcome {
                    ConfirmedDeleteOutcome::Removed => {
                        let _ = section.remove_from_model(&path);
                        section.notify_file_deleted(&path);
                    }
                    ConfirmedDeleteOutcome::RefusedIdentityChanged => {
                        // Not an error: nothing was destroyed, and the tree row is
                        // deliberately left alone because it no longer describes what
                        // the user confirmed. But a destructive action that silently
                        // does nothing is its own defect, so say so.
                        tracing::warn!(
                            "Refused to delete {}: the path no longer refers to the confirmed item",
                            path.display()
                        );
                        section.emit_message(
                            "That item changed on disk and was not deleted.",
                            NotificationSeverity::Warning,
                        );
                    }
                    ConfirmedDeleteOutcome::Failed(error) => {
                        tracing::error!("Failed to delete {}: {}", path.display(), error);
                    }
                },
            );
        });

        accessibility::announce_with_lane(
            self,
            &format!("Delete {name}? This will permanently delete the {kind}."),
            accessibility::AnnouncementLane::Alert,
        );
        if let Some(root) = self.root() {
            dialog.present(Some(&root));
        }
    }

    pub(crate) fn show_remove_folder_confirmation(&self) {
        let imp = self.imp();
        let target = imp.tree_state.borrow().context_menus.target.clone();
        let Some(target) = target else { return };
        let path = target.path;
        let Some(folder_id) = target.workspace_folder_id else {
            return;
        };

        let name = super::super::file_tree_item::display_name_for_path(&path);

        let dialog = libadwaita::AlertDialog::builder()
            .heading(format!("Remove '{name}' from workspace?"))
            .body("The folder will be removed from this workspace. Files on disk and folder notes will be kept.")
            .build();
        dialog.add_response("cancel", "Cancel");
        dialog.add_response("remove", "Remove");
        dialog.set_response_appearance("remove", libadwaita::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");

        let section_weak = self.downgrade();
        dialog.connect_response(None::<&str>, move |_, response| {
            if response != "remove" {
                return;
            }
            if let Some(section) = section_weak.upgrade() {
                section.notify_remove_folder_requested(&folder_id, &path);
            }
        });

        accessibility::announce_with_lane(
            self,
            &format!("Remove {name} from workspace? Files on disk and folder notes will be kept."),
            accessibility::AnnouncementLane::Alert,
        );
        if let Some(root) = self.root() {
            dialog.present(Some(&root));
        }
    }
}

/// Why a guarded workspace rename did not happen.
///
/// A rename that took effect is never one of these, even when a directory sync
/// after it failed: that is `Ok(RenameDurability::Unconfirmed(_))`.
enum RenameFailure {
    /// The workflow refused the rename; the user is told why.
    Refused(WorkspaceRenameRefusal),
    /// Recording the pre-rename write-ahead ledger entry failed; file left untouched.
    LedgerRefusal(String),
    /// Resolving the targets, or the rename step itself, failed; nothing moved.
    Io(std::io::Error),
}

/// Rename one workspace path under the shared write guard, refusing to replace.
///
/// Three data-safety properties live here and nowhere else:
///
/// 1. **The destination is never replaced.** `rename_durable` is `rename(2)`,
///    which silently replaces a regular destination; the replaced file's
///    contents are unrecoverable. The existence check therefore happens *inside*
///    the worker while the guard is held, not on the GTK thread where it would
///    already be stale.
/// 2. **The rename is ordered against in-app writers.** An editor save resolves
///    its target, writes a temp file, and renames it into place. Without the
///    guard, a sidebar rename interleaved with that sequence lets the save's
///    final `rename()` **re-create the old filename** with the buffer bytes,
///    leaving the tab's new path stale on disk while the UI reports success.
/// 3. **Two guards cannot deadlock, and one target cannot deadlock against
///    itself.** This is subtler than it looks and the first version got it wrong:
///    `TargetWriteGuard` keys on the **resolved** identity — symlinks
///    canonicalize to their target, and a missing file resolves to its canonical
///    parent plus its name — while the obvious implementation sorts the **raw**
///    paths. Sorting raw paths orders nothing about the keys, so two concurrent
///    renames could still take the same pair in opposite order. Worse, renaming
///    the symlink `link` (→ `target`) to the name `target` resolves **both** paths
///    to the same key, and the second acquire would block on the first forever,
///    holding a worker slot until the process exits. Both are avoided by
///    resolving first, deduplicating, and acquiring in **resolved** order.
fn rename_target_guarded(
    old_path: &Path,
    new_path: &Path,
) -> Result<RenameDurability, RenameFailure> {
    let source = fs_write::resolve_target_identity(old_path).map_err(RenameFailure::Io)?;
    let destination = fs_write::resolve_target_identity(new_path).map_err(RenameFailure::Io)?;

    let refuse_existing_destination = || {
        Err(RenameFailure::Refused(
            WorkspaceRenameRefusal::DestinationExists {
                name: new_path
                    .file_name()
                    .map_or_default(|name| name.to_string_lossy().into_owned()),
            },
        ))
    };

    if source == destination {
        // The two names already denote one target — a symlink renamed onto the
        // file it points at, most plainly. Refusing here is both the correct
        // answer and what keeps the two acquires below from deadlocking.
        return refuse_existing_destination();
    }

    let (first, second) = if source.as_path() <= destination.as_path() {
        (source, destination)
    } else {
        (destination, source)
    };
    let _first = fs_write::TargetWriteGuard::from_identity(first);
    let _second = fs_write::TargetWriteGuard::from_identity(second);

    // Atomic where the kernel supports it: `RENAME_NOREPLACE` makes "does the
    // destination exist" and "rename" one operation, so no other process can
    // create the destination between them. An `exists()` check plus a rename is
    // two syscalls and is therefore only best-effort against external writers —
    // adequate against LushText's own writers, which the guards above serialize,
    // but not against a concurrent `mv`.
    // Older kernels and filesystems without the flag fall back to the
    // best-effort check, which still closes the in-app window.
    // The class decides before the kind: only a before-rename `AlreadyExists`
    // is a collision. A directory sync that failed after the rename (with any
    // kind, `Unsupported` included) is a completed rename.
    match fs_write::rename_durable_no_replace_or_checked(old_path, new_path) {
        Ok(()) => Ok(RenameDurability::Confirmed),
        Err(fs_write::DurableWriteError::AfterRename(error)) => {
            Ok(RenameDurability::Unconfirmed(error))
        }
        Err(fs_write::DurableWriteError::BeforeRename(error))
            if error.kind() == std::io::ErrorKind::AlreadyExists =>
        {
            refuse_existing_destination()
        }
        Err(fs_write::DurableWriteError::BeforeRename(error)) => Err(RenameFailure::Io(error)),
    }
}

/// Atomically create a file or directory with a unique name.
fn create_unique(dir: &Path, base: &str, is_dir: bool) -> std::io::Result<PathBuf> {
    for attempt in 1..MAX_UNIQUE_NAME_ATTEMPTS {
        let path = dir.join(policy::unique_name_candidate(base, attempt));
        let result = if is_dir {
            fs_write::create_dir_durable(&path)
        } else {
            fs_write::create_new_empty_file_durable(&path)
        };
        match result {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other("could not find unique name"))
}

/// Discard a temporary or failed inline placeholder, by **identity**, not by path.
///
/// Both the cancelled-new-item flow and the failed-rename recovery flow need to
/// remove a placeholder the workflow itself created. This used to be a plain
/// detached `std::thread::spawn` doing a path-only `remove_file_if_exists` with
/// no ordering against any other writer — so cancelling a `New File` placeholder
/// and then renaming a real file onto that same name could unlink **the user's
/// real file**. The repository already states the rule for the analogous draft
/// orphan-body case: record the candidate inode, acquire the stable write guard,
/// and recheck inode before deleting. Never delete by path alone.
///
/// The removal runs on the guarded worker pool so it is ordered against every
/// other in-app writer for the same target, and the `is_dir` branch stays
/// conservative: an empty-only `remove_dir_if_exists`, never a recursive delete.
fn spawn_temp_item_cleanup(path: SharedPath, is_dir: bool) {
    let expected_inode = fs_metadata::inode(&path).ok();
    gtk_lush_tasks::spawn_blocking_then(
        (),
        move || {
            #[cfg(feature = "test-utils")]
            crate::ui::sidebar::test_policy::delay_placeholder_cleanup();
            let guard = fs_write::TargetWriteGuard::acquire(&path);
            let Ok(_guard) = guard else {
                tracing::warn!(
                    "Skipping temporary-item cleanup for {}: write target could not be resolved",
                    path.display()
                );
                return None;
            };
            // Recheck identity under the guard: if the name now refers to a
            // different inode, another flow created or renamed something into
            // this path and it is not ours to delete.
            let current_inode = fs_metadata::inode(&path).ok();
            if expected_inode.is_none() || current_inode != expected_inode {
                tracing::debug!(
                    "Skipping temporary-item cleanup for {}: identity changed",
                    path.display()
                );
                return None;
            }
            let result = if is_dir {
                fs_mutate::remove_dir_if_exists(&path)
            } else {
                fs_mutate::remove_file_if_exists(&path)
            };
            Some((path, result.err()))
        },
        |(), reported| {
            if let Some((path, Some(error))) = reported {
                tracing::warn!(
                    "Failed to clean up temporary item {}: {}",
                    path.display(),
                    error
                );
            }
        },
    );
}

/// Remove the rename entry and restore the label.
pub(super) fn cancel_rename(entry: &gtk4::Entry, label: &gtk4::Label, content_box: &gtk4::Box) {
    if entry.parent().is_none() {
        return;
    }
    content_box.remove(entry);
    label.set_visible(true);
}

#[expect(
    clippy::too_many_arguments,
    reason = "shared warning emitter for inline rename and tracked move completions"
)]
pub(super) fn report_post_transition_warnings(
    section: &super::LushtextWorkspaceSection,
    verb: &str,
    old_path: &Path,
    new_path: &Path,
    display_name: &str,
    durability: &RenameDurability,
    kind_failures: &[lushtext_services::persistence::migration_ledger::MigrationDiagnostic],
    commit_warning: Option<&str>,
) {
    if let RenameDurability::Unconfirmed(error) = durability {
        tracing::warn!(
            "{verb} {} to {}, but its durability is unconfirmed: {}",
            old_path.display(),
            new_path.display(),
            error
        );
    }
    if let Some(warning) = rename_durability_warning(durability, display_name) {
        section.emit_message(&warning, RENAME_DURABILITY_WARNING_SEVERITY);
    }
    if !kind_failures.is_empty() || commit_warning.is_some() {
        if let Some(msg) = commit_warning {
            tracing::warn!(
                "Post-{verb} ledger commit warning for {} -> {}: {}",
                old_path.display(),
                new_path.display(),
                msg
            );
        }
        for diag in kind_failures {
            tracing::warn!(
                "Post-{verb} {} migration deferred (generation {}): {}",
                diag.kind.label(),
                diag.generation,
                diag.message
            );
        }
        section.emit_message(
            &format!(
                "{verb} to {display_name}, but some app metadata could not move yet; check Preferences → Data."
            ),
            NotificationSeverity::Warning,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lushtext_services::filesystem::fixture;

    /// `rust-1-100-adoption` A8: a rename whose directory sync fails after it
    /// took effect is a completed rename, whatever the sync's error kind; an
    /// `Unsupported` sync once came back as "a file named … already exists".
    #[test]
    fn a_rename_whose_directory_sync_fails_is_a_completed_rename() {
        let mut wrong = Vec::new();
        for kind in [std::io::ErrorKind::Unsupported, std::io::ErrorKind::Other] {
            let dir = tempfile::tempdir().expect("tempdir");
            let old_path = dir.path().join("old.txt");
            let new_path = dir.path().join("new.txt");
            fixture::write_text(&old_path, "body");
            fs_write::fail_next_parent_sync_for_test(kind);

            match rename_target_guarded(&old_path, &new_path) {
                Ok(RenameDurability::Unconfirmed(error)) => {
                    assert_eq!(error.kind(), kind, "the sync's own error is kept");
                }
                Ok(RenameDurability::Confirmed) => {
                    wrong.push(format!("{kind:?}: a failed sync was reported as durable"));
                }
                Err(RenameFailure::Refused(refusal)) => {
                    wrong.push(format!("{kind:?}: refused: {}", refusal.message()));
                }
                Err(RenameFailure::LedgerRefusal(detail)) => {
                    wrong.push(format!("{kind:?}: ledger refusal: {detail}"));
                }
                Err(RenameFailure::Io(error)) => {
                    wrong.push(format!("{kind:?}: reported as failed: {error}"));
                }
            }
            fixture::assert_text(&new_path, "body");
            assert!(
                !fixture::exists(&old_path),
                "{kind:?}: the rename took effect"
            );
        }
        assert!(
            wrong.is_empty(),
            "completed renames misreported: {wrong:#?}"
        );
    }
}
