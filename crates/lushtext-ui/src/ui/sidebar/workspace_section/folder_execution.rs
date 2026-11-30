// SPDX-License-Identifier: GPL-3.0-or-later

//! `execution` role for the workspace tree workflow's **top-level folder row** stage
//! order: folder-tree loading, the emptiness probe, drill-down focus, and expansion.
//!
//! # Role
//!
//! Coordination, `execution`, qualified by the stage order it serves, nested under the
//! workflow's canonical role home in `ui/sidebar/`. Renamed from `folders.rs`, a topic
//! label rather than a job: it said what the module is about without saying what it is
//! to the workflow.
//!
//! Keeping the tree-model and drill-down orchestration together lets the public facade
//! stay focused on the widget API and callback surface.
//!
//! # Inversion to be aware of
//!
//! The emptiness probe is admitted through `scan_admission` and reads the directory on a
//! worker, so a folder row's final expander state is decided at that completion rather
//! than when the row is built. A refused probe is re-armed by the admission retry, not by
//! this module.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use gtk4::prelude::*;
use gtk4::subclass::prelude::ObjectSubclassIsExt;
use gtk4::{gio, glib};

use crate::ui::accessibility;
use crate::ui::sidebar::file_tree_item::{DirectoryEmptiness, FileTreeItem};
use crate::ui::sidebar::policy::{
    WorkspaceScanFinish as ChildScanFinish, WorkspaceScanFlight,
    WorkspaceScanSubmission as ChildScanSubmission, WorkspaceScanTicket as ChildScanTicket,
};
use lushtext_model::values::SharedPath;
use lushtext_model::workspace::workspace_visibility::WorkspaceEntryVisibility;
use lushtext_model::workspace::{FolderTreeEntry, WorkspaceFolder, WorkspaceFolderId};

use super::LushtextWorkspaceSection;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum FolderEmptyProbeKey {
    Stable(WorkspaceFolderId),
    Path(SharedPath),
}

pub(super) struct ActiveFolderEmptyProbe {
    ticket: ChildScanTicket,
    folder_path: SharedPath,
}

pub(super) struct PendingFolderEmptyProbe {
    ticket: ChildScanTicket,
    store: glib::WeakRef<gio::ListStore>,
    item: glib::WeakRef<FileTreeItem>,
    folder_path: SharedPath,
    initial_index: u32,
    visibility: WorkspaceEntryVisibility,
}

impl LushtextWorkspaceSection {
    /// Load workspace folder paths into the file tree.
    pub fn load_folders(&self, folders: &[FolderTreeEntry]) {
        {
            let mut tree = self.imp().tree_state.borrow_mut();
            tree.original_folders = folders.to_vec();
            tree.workspace_folder_ids.clear();
            tree.drilldown_stack.clear();
        }
        self.imp().drilldown_header_box.set_visible(false);
        self.load_folder_model(folders, false);
    }

    /// Load persisted workspace folders, preserving their stable folder ids.
    pub fn load_workspace_folders(&self, folders: &[WorkspaceFolder]) {
        let entries = folders
            .iter()
            .map(|folder| FolderTreeEntry::Directory {
                path: folder.path.clone(),
            })
            .collect::<Vec<_>>();
        {
            let mut tree = self.imp().tree_state.borrow_mut();
            tree.workspace_folder_ids = folders
                .iter()
                .map(|folder| (folder.path.clone(), folder.id.clone()))
                .collect();
            tree.original_folders = entries.clone();
            tree.drilldown_stack.clear();
        }
        self.imp().drilldown_header_box.set_visible(false);
        self.load_folder_model(&entries, false);
        self.sync_workspace_folder_reorder_handles();
        self.sync_file_row_states();
    }

    pub(super) fn load_folder_model(&self, folders: &[FolderTreeEntry], auto_expand: bool) {
        self.prepare_workspace_watch_model(folders);
        self.dismiss_peek_for_rebuild();
        self.save_expanded_paths();
        super::scan_execution::retire_all_dir_listings(self);
        self.reset_item_cache();
        let top_level_store = gio::ListStore::new::<FileTreeItem>();
        let visibility = current_entry_visibility();
        for entry in folders {
            let folder_path = SharedPath::from(entry.path());
            let is_dir = entry.is_dir();
            let item = self.file_item_for_folder_entry(&folder_path, is_dir);
            let index = top_level_store.n_items();
            top_level_store.append(&item);
            self.cache_top_level_item(folder_path.to_path_buf(), index as usize);
            if is_dir {
                schedule_folder_empty_check(
                    self,
                    &top_level_store,
                    &item,
                    folder_path,
                    index,
                    visibility.clone(),
                );
            }
        }

        let section_weak = self.downgrade();
        // GTK4 trees are built from three pieces: ListStore holds observable row
        // data, TreeListModel flattens parent/child stores, and ListView/TreeExpander
        // render the flattened rows with indentation and arrows.
        let tree_model =
            gtk4::TreeListModel::new(top_level_store.clone(), false, false, move |item| {
                let section = section_weak.upgrade()?;
                let file_item = item.downcast_ref::<FileTreeItem>()?;
                if !file_item.is_dir() || file_item.emptiness().is_empty() {
                    return None;
                }
                file_item.path().map(|path| {
                    super::scan_execution::build_children_model(&section, &path)
                        .upcast::<gio::ListModel>()
                })
            });

        let selection = gtk4::SingleSelection::new(Some(tree_model.clone()));
        self.install_peek_selection_model(&selection);
        let imp = self.imp();
        imp.file_tree_view.set_model(Some(&selection));
        let (old_store, old_model) = {
            let mut tree = imp.tree_state.borrow_mut();
            (
                tree.top_level_store.replace(top_level_store),
                tree.tree_model.replace(tree_model.clone()),
            )
        };
        drop(old_model);
        drop(old_store);
        self.install_workspace_watch_model(&tree_model);
        self.sync_section_body_visibility();
        self.update_button_state();
        self.sync_workspace_folder_reorder_handles();
        self.restore_folder_model_state(auto_expand);
        self.sync_file_row_states();
    }

    /// Add a single folder path to an existing file tree.
    pub fn add_folder(&self, path: &Path, is_dir: bool) {
        self.add_folder_with_id(path, is_dir, None);
    }

    /// Add a workspace folder row with its persisted stable folder id.
    pub fn add_workspace_folder(&self, folder_id: &WorkspaceFolderId, path: &Path) {
        self.add_folder_with_id(path, true, Some(folder_id));
    }

    fn add_folder_with_id(&self, path: &Path, is_dir: bool, folder_id: Option<&WorkspaceFolderId>) {
        let new_entry = if is_dir {
            FolderTreeEntry::Directory {
                path: path.to_path_buf(),
            }
        } else {
            FolderTreeEntry::File {
                path: path.to_path_buf(),
            }
        };
        let (has_store, already_exists, top_level_store) = {
            let mut tree = self.imp().tree_state.borrow_mut();
            let has_store = !tree.original_folders.is_empty();
            if let Some(folder_id) = folder_id {
                tree.workspace_folder_ids
                    .insert(path.to_path_buf(), folder_id.clone());
            }
            let already_exists = has_store
                && tree
                    .original_folders
                    .iter()
                    .any(|entry| entry.path() == path);
            if has_store && !already_exists {
                tree.original_folders.push(new_entry.clone());
            } else if !has_store {
                tree.original_folders = vec![new_entry.clone()];
            }
            let top_level_store = if has_store && !already_exists && tree.drilldown_stack.is_empty()
            {
                tree.top_level_store.clone()
            } else {
                None
            };
            (has_store, already_exists, top_level_store)
        };
        if has_store {
            if !already_exists && let Some(top_level_store) = top_level_store {
                let item = self.file_item_for_folder_entry(path, is_dir);
                let index = top_level_store.n_items();
                top_level_store.append(&item);
                self.cache_top_level_item(path.to_path_buf(), index as usize);
                if is_dir {
                    schedule_folder_empty_check(
                        self,
                        &top_level_store,
                        &item,
                        SharedPath::from(path),
                        index,
                        current_entry_visibility(),
                    );
                }
            }
        } else {
            self.load_folder_model(&[new_entry], false);
        }
        self.update_button_state();
        self.sync_workspace_folder_reorder_handles();
        self.sync_file_row_states();
    }

    /// Remove one persisted workspace folder from the top-level section model.
    pub fn remove_workspace_folder(&self, folder_id: &WorkspaceFolderId, path: &Path) {
        let in_root = {
            let mut tree = self.imp().tree_state.borrow_mut();
            tree.workspace_folder_ids
                .retain(|folder_path, cached_folder_id| {
                    cached_folder_id != folder_id && folder_path.as_path() != path
                });
            tree.original_folders.retain(|entry| entry.path() != path);
            tree.drilldown_stack.is_empty()
        };

        if in_root {
            let _ = self.remove_from_model(path);
            self.sync_section_body_visibility();
        }

        self.update_button_state();
        self.sync_workspace_folder_reorder_handles();
        self.sync_file_row_states();
    }

    /// Return whether one configured folder can move earlier or later in this section.
    pub(super) fn workspace_folder_move_availability(
        &self,
        folder_id: &WorkspaceFolderId,
    ) -> (bool, bool) {
        let tree = self.imp().tree_state.borrow();
        let Some(index) = tree.original_folders.iter().position(|entry| {
            tree.workspace_folder_ids
                .get(entry.path())
                .is_some_and(|candidate_id| candidate_id == folder_id)
        }) else {
            return (false, false);
        };

        (index > 0, index + 1 < tree.original_folders.len())
    }

    /// Returns true if this section has at least one folder loaded.
    #[must_use]
    pub fn has_folders(&self) -> bool {
        !self.imp().tree_state.borrow().original_folders.is_empty()
    }

    fn file_item_for_folder_entry(&self, path: &Path, is_dir: bool) -> FileTreeItem {
        let tree = self.imp().tree_state.borrow();
        if is_dir
            && tree.drilldown_stack.is_empty()
            && let Some(folder_id) = tree.workspace_folder_ids.get(path).cloned()
        {
            FileTreeItem::new_workspace_folder(
                path.to_path_buf(),
                folder_id,
                DirectoryEmptiness::Unchecked,
            )
        } else {
            FileTreeItem::new(path.to_path_buf(), is_dir, DirectoryEmptiness::Unchecked)
        }
    }

    /// Focus the workspace panel on a specific deep directory.
    pub fn focus_folder(&self, dir_path: &Path) {
        self.imp()
            .tree_state
            .borrow_mut()
            .drilldown_stack
            .push(dir_path.to_path_buf());

        let path_str = dir_path.to_string_lossy();
        self.imp().drilldown_path_label.set_label(&path_str);
        self.imp()
            .drilldown_path_label
            .set_tooltip_text(Some(&path_str));

        self.load_folder_model(
            &[FolderTreeEntry::Directory {
                path: dir_path.to_path_buf(),
            }],
            true,
        );
        self.notify_folder_focused();
    }

    /// Navigate one level up the drill-down stack.
    pub fn navigate_back(&self) {
        enum BackTarget {
            Parent(PathBuf),
            Original(Vec<FolderTreeEntry>),
        }
        let target = {
            let mut tree = self.imp().tree_state.borrow_mut();
            let popped_path = tree.drilldown_stack.pop();
            if let Some(target) = popped_path {
                tree.pending_selection = Some(target);
            }
            if let Some(parent_path) = tree.drilldown_stack.last().cloned() {
                BackTarget::Parent(parent_path)
            } else {
                BackTarget::Original(tree.original_folders.clone())
            }
        };
        match target {
            BackTarget::Parent(parent_path) => {
                let path_str = parent_path.to_string_lossy();
                self.imp().drilldown_path_label.set_label(&path_str);
                self.imp()
                    .drilldown_path_label
                    .set_tooltip_text(Some(&path_str));
                self.load_folder_model(&[FolderTreeEntry::Directory { path: parent_path }], true);
            }
            BackTarget::Original(original) => {
                self.load_folder_model(&original, true);
            }
        }
    }

    /// Return whether the workspace header has hidden this section's folder body.
    #[must_use]
    pub fn is_section_body_collapsed(&self) -> bool {
        self.imp().flags().section_body_collapsed
    }

    /// Hide or reveal the section body without changing folder-row expansion state.
    pub fn set_section_body_collapsed(&self, collapsed: bool) {
        let changed = self.imp().update_flags(|f| {
            std::mem::replace(&mut f.section_body_collapsed, collapsed) != collapsed
        });
        if changed && collapsed {
            self.dismiss_peek_for_rebuild();
        }
        self.sync_section_body_visibility();
    }

    /// Toggle the workspace-level body collapse state from the header affordance.
    pub fn toggle_section_body_collapsed(&self) {
        self.set_section_body_collapsed(!self.is_section_body_collapsed());
    }

    fn sync_section_body_visibility(&self) {
        let imp = self.imp();
        let collapsed = imp.flags().section_body_collapsed;
        let (has_tree_rows, in_drilldown) = {
            let tree = imp.tree_state.borrow();
            (
                tree.top_level_store
                    .as_ref()
                    .is_some_and(|store| store.n_items() > 0),
                !tree.drilldown_stack.is_empty(),
            )
        };
        let show_body = !collapsed;

        imp.drilldown_header_box
            .set_visible(show_body && in_drilldown);
        imp.file_tree_slice.set_visible(show_body && has_tree_rows);
        imp.empty_folder_set_label
            .set_visible(show_body && !has_tree_rows && !in_drilldown);
        imp.collapse_button.set_icon_name(if collapsed {
            "pan-end-symbolic"
        } else {
            "pan-down-symbolic"
        });
        let (label, description) = if collapsed {
            ("Expand Workspace", "Show this workspace's folder list")
        } else {
            ("Collapse Workspace", "Hide this workspace's folder list")
        };
        imp.collapse_button.set_tooltip_text(Some(label));
        accessibility::set_labelled_description(&*imp.collapse_button, label, description);
        accessibility::set_expanded(&*imp.collapse_button, Some(!collapsed));
        accessibility::set_hidden(&*imp.file_tree_view, !show_body || !has_tree_rows);
        accessibility::set_hidden(
            &*imp.empty_folder_set_label,
            !show_body || has_tree_rows || in_drilldown,
        );
        let tree_value_text = if collapsed {
            "Workspace folder tree collapsed"
        } else if in_drilldown {
            "Focused folder view"
        } else if !has_tree_rows {
            "No folders in this workspace"
        } else {
            "Workspace folder tree"
        };
        accessibility::set_value_text(&*imp.file_tree_view, tree_value_text);
        self.sync_workspace_folder_reorder_handles();
        self.sync_file_row_states();
    }

    /// Set `row`'s expansion state and mirror the transition directly.
    ///
    /// A `GtkTreeListRow` outside the realized band can be a fresh object with
    /// no `notify::expanded` hook installed (ledger A114, design R4/D20). Calling
    /// `record_row_expansion_transition` and `refresh_workspace_watch_row` here
    /// keeps `expanded_paths` and watch targets consistent even for unhooked rows;
    /// both helpers are idempotent when the hook also fires on a bound row.
    pub(in crate::ui::sidebar) fn set_row_expanded_and_record(
        &self,
        row: &gtk4::TreeListRow,
        expanded: bool,
    ) {
        row.set_expanded(expanded);
        self.record_row_expansion_transition(row);
        self.refresh_workspace_watch_row(row);
    }

    /// Collapses the top-level folders of this workspace section.
    pub fn collapse_folders(&self) {
        for row in self.expanded_folder_rows() {
            self.set_row_expanded_and_record(&row, false);
        }
        self.sync_file_row_states();
    }

    /// Expands the top-level folders of this workspace section if they are not confirmed empty.
    pub fn expand_folders(&self) {
        for row in self.collapsed_non_empty_folder_rows() {
            self.set_row_expanded_and_record(&row, true);
        }
        self.sync_file_row_states();
    }

    /// Toggle the expansion state of the top-level folders as one group.
    pub fn toggle_folders(&self) {
        let rows = self.toggleable_folder_rows();
        let any_collapsed = rows.iter().any(|row| !row.is_expanded());
        for row in rows {
            self.set_row_expanded_and_record(&row, any_collapsed);
        }
        self.sync_file_row_states();
    }

    /// Select and scroll to a path after its row exists in the flattened tree model.
    ///
    /// Also the last stage of a workspace path reveal (`ui/sidebar/reveal_execution.rs`),
    /// which is why it is visible to the whole workflow: the reveal must reach its row
    /// through the list's own `scroll_to`, never by moving the outer scroller.
    pub(in crate::ui::sidebar) fn select_and_scroll_to(&self, target_path: &Path) {
        if let Some((position, _)) = self.flattened_row_for_path(target_path) {
            self.select_and_scroll_to_position(position);
        }
    }

    /// Restore `target_path`'s selection after a background refresh, moving
    /// the keyboard focus with it only when the selection moved and no widget
    /// inside a row holds the focus. A refresh must not take the focus from a
    /// widget inside a row, such as an inline-rename entry: that would end the
    /// rename the user is typing into.
    ///
    /// A refresh that left the selection on `target_path` restores nothing:
    /// `GtkSingleSelection` and the list's focus tracker both follow their
    /// items through in-place splices, and a `scroll_to(FOCUS)` there would
    /// move the focus from a row the user focused off the selection back to
    /// the selected one (originating in `slice-large-directory-collapse`,
    /// design R13).
    pub(in crate::ui::sidebar) fn restore_selection(&self, target_path: &Path) {
        let Some((position, _)) = self.flattened_row_for_path(target_path) else {
            return;
        };
        let list = &*self.imp().file_tree_view;
        if list
            .model()
            .and_downcast::<gtk4::SingleSelection>()
            .is_some_and(|selection| selection.selected() == position)
        {
            self.imp().tree_state.borrow_mut().pending_selection = None;
            return;
        }
        let list_widget: &gtk4::Widget = list.upcast_ref();
        let focus_inside_a_row = list
            .root()
            .and_then(|root| root.focus())
            .is_some_and(|focus| {
                &focus != list_widget
                    && focus.parent().as_ref() != Some(list_widget)
                    && focus.is_ancestor(list_widget)
            });
        if focus_inside_a_row {
            if let Some(selection) = list.model().and_downcast::<gtk4::SingleSelection>() {
                selection.set_selected(position);
                list.scroll_to(position, gtk4::ListScrollFlags::NONE, None);
            }
            self.imp().tree_state.borrow_mut().pending_selection = None;
        } else {
            self.select_and_scroll_to_position(position);
        }
    }

    /// Select and `scroll_to` the flattened-model `position`, and drop any pending
    /// selection: the half of [`Self::select_and_scroll_to`] after its lookup, for
    /// a caller that already holds the row's position.
    pub(in crate::ui::sidebar) fn select_and_scroll_to_position(&self, position: u32) {
        if let Some(selection) = self
            .imp()
            .file_tree_view
            .model()
            .and_downcast::<gtk4::SingleSelection>()
        {
            selection.set_selected(position);
            self.imp()
                .file_tree_view
                .scroll_to(position, gtk4::ListScrollFlags::FOCUS, None);
        }
        self.imp().tree_state.borrow_mut().pending_selection = None;
    }

    /// The flattened tree row currently showing `path`, with its position, if it
    /// is in the model.
    ///
    /// A linear walk of the flattened model, so callers use it once per reveal
    /// stage rather than per frame. It reads rows the model already holds and
    /// expands nothing.
    pub(in crate::ui::sidebar) fn flattened_row_for_path(
        &self,
        path: &Path,
    ) -> Option<(u32, gtk4::TreeListRow)> {
        let tree_model = self.imp().tree_state.borrow().tree_model.as_ref()?.clone();
        (0..tree_model.n_items()).find_map(|index| {
            let row = tree_model.item(index).and_downcast::<gtk4::TreeListRow>()?;
            let item = row.item().and_downcast::<FileTreeItem>()?;
            (item.path().as_deref() == Some(path)).then_some((index, row))
        })
    }

    /// The flattened tree row currently showing `path`, if it is in the model.
    pub(in crate::ui::sidebar) fn tree_row_for_path(
        &self,
        path: &Path,
    ) -> Option<gtk4::TreeListRow> {
        self.flattened_row_for_path(path).map(|(_, row)| row)
    }

    /// Whether any child scan, admission retry, or batched reconciliation is still
    /// in flight for this section — the reveal's "await the admitted scan" gate.
    pub(in crate::ui::sidebar) fn child_scans_pending(&self) -> bool {
        super::scan_execution::child_scan_blocks_readiness(self)
    }

    /// The last entry a truncated directory listing kept, read from the expanded
    /// `dir_row`'s child store; `None` when the listing is complete.
    pub(in crate::ui::sidebar) fn truncated_listing_tail(
        dir_row: &gtk4::TreeListRow,
    ) -> Option<(PathBuf, bool)> {
        let children = dir_row.children()?;
        let count = children.n_items();
        let last = children
            .item(count.checked_sub(1)?)?
            .downcast::<FileTreeItem>()
            .ok()?;
        if !last.is_placeholder() {
            return None;
        }
        let kept = children
            .item(count.checked_sub(2)?)?
            .downcast::<FileTreeItem>()
            .ok()?;
        Some((kept.path()?, kept.is_dir()))
    }

    /// The realized, mapped row widget whose item is `path`, if GTK currently
    /// draws one. Walks only the realized children of the list view.
    pub(in crate::ui::sidebar) fn mapped_row_widget_for_path(
        &self,
        path: &Path,
    ) -> Option<gtk4::Widget> {
        self.mapped_row_widgets()
            .into_iter()
            .find(|(_, row_path)| row_path.as_deref() == Some(path))
            .map(|(widget, _)| widget)
    }

    /// Up to `per_side` mapped rows on each side of `row`, in list order.
    pub(in crate::ui::sidebar) fn mapped_neighbour_rows(
        &self,
        row: &gtk4::Widget,
        per_side: usize,
    ) -> Vec<gtk4::Widget> {
        let list_view = self.imp().file_tree_view.get();
        let mut rows: Vec<(f32, gtk4::Widget)> = self
            .mapped_row_widgets()
            .into_iter()
            .filter_map(|(widget, _)| {
                widget
                    .compute_bounds(&list_view)
                    .map(|bounds| (bounds.y(), widget))
            })
            .collect();
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        let Some(position) = rows.iter().position(|(_, widget)| widget == row) else {
            return Vec::new();
        };
        let first = position.saturating_sub(per_side);
        let end = position
            .saturating_add(per_side)
            .saturating_add(1)
            .min(rows.len());
        rows[first..position]
            .iter()
            .chain(&rows[position.saturating_add(1)..end])
            .map(|(_, widget)| widget.clone())
            .collect()
    }

    /// The root of the focused-folder drilldown, when one is active.
    pub(in crate::ui::sidebar) fn focused_root(&self) -> Option<PathBuf> {
        self.imp()
            .tree_state
            .borrow()
            .drilldown_stack
            .last()
            .cloned()
    }

    /// The slice bin hosting the file tree, read for its forwarded-request evidence.
    pub(in crate::ui::sidebar) fn file_tree_slice_bin(&self) -> gtk_lush_widgets::ViewportSliceBin {
        self.imp().file_tree_slice.get()
    }

    /// The section header, the chrome drawn directly above the file tree.
    pub(in crate::ui::sidebar) fn header_widget(&self) -> gtk4::Widget {
        self.imp().header_box.get().upcast()
    }

    /// Mapped realized row widgets with the path of the item each one shows,
    /// read through the section's one realized-row walk.
    fn mapped_row_widgets(&self) -> Vec<(gtk4::Widget, Option<SharedPath>)> {
        let mut rows = Vec::new();
        super::for_each_realized_file_row_overlay(self, |overlay| {
            if let Some(row_widget) = overlay.parent()
                && row_widget.is_mapped()
            {
                rows.push((row_widget, super::file_row_overlay_path(&overlay)));
            }
        });
        rows
    }

    /// Keep manual refresh reachable even when there are no folders to reload.
    fn update_button_state(&self) {
        self.imp().refresh_button.set_sensitive(true);
    }

    fn folder_rows(&self) -> Vec<gtk4::TreeListRow> {
        let Some(tree_model) = self.imp().tree_state.borrow().tree_model.as_ref().cloned() else {
            return Vec::new();
        };
        let mut rows = Vec::new();
        for i in 0..tree_model.n_items() {
            if let Some(row) = tree_model.item(i).and_downcast::<gtk4::TreeListRow>()
                && row.depth() == 0
            {
                rows.push(row);
            }
        }
        rows
    }

    fn expanded_folder_rows(&self) -> Vec<gtk4::TreeListRow> {
        self.folder_rows()
            .into_iter()
            .filter(gtk4::TreeListRow::is_expanded)
            .collect()
    }

    fn collapsed_non_empty_folder_rows(&self) -> Vec<gtk4::TreeListRow> {
        self.folder_rows()
            .into_iter()
            .filter(|row| !row.is_expanded())
            .filter(|row| {
                row.item()
                    .and_downcast::<FileTreeItem>()
                    .is_some_and(|item| !item.emptiness().is_empty())
            })
            .collect()
    }

    fn toggleable_folder_rows(&self) -> Vec<gtk4::TreeListRow> {
        self.folder_rows()
            .into_iter()
            .filter(|row| {
                row.item()
                    .and_downcast::<FileTreeItem>()
                    .is_some_and(|item| {
                        item.is_dir() && !item.is_placeholder() && !item.emptiness().is_empty()
                    })
            })
            .collect()
    }

    fn restore_folder_model_state(&self, auto_expand: bool) {
        let section_weak = self.downgrade();
        glib::idle_add_local_once(move || {
            let Some(section) = section_weak.upgrade() else {
                return;
            };

            for row in section.folder_rows() {
                let should_expand = auto_expand
                    || row
                        .item()
                        .and_downcast::<FileTreeItem>()
                        .and_then(|item| item.path())
                        .is_some_and(|path| {
                            section
                                .imp()
                                .tree_state
                                .borrow()
                                .expanded_paths
                                .contains(&path)
                        });
                if should_expand {
                    section.set_row_expanded_and_record(&row, true);
                }
            }

            let pending_selection = section.imp().tree_state.borrow().pending_selection.clone();
            if let Some(target_path) = pending_selection {
                section.select_and_scroll_to(&target_path);
            }
        });
    }
}

/// Read the visibility rule once for a batch of folder-empty probes.
pub(super) fn current_entry_visibility() -> WorkspaceEntryVisibility {
    crate::ui::workspace_visibility::workspace_entry_visibility(
        &crate::ui::settings_writes::shared(),
    )
}

pub(super) fn schedule_folder_empty_check(
    section: &LushtextWorkspaceSection,
    top_level_store: &gio::ListStore,
    item: &FileTreeItem,
    folder_path: SharedPath,
    initial_index: u32,
    visibility: WorkspaceEntryVisibility,
) {
    let key = item.workspace_folder_id().map_or_else(
        || FolderEmptyProbeKey::Path(folder_path.clone()),
        FolderEmptyProbeKey::Stable,
    );
    let lifetime = section.imp().flags().child_scan_lifetime.raw();
    let (submission, metrics) = {
        let mut probes = section.imp().folder_probes.borrow_mut();
        let slot = probes.slots.entry(key.clone()).or_default();
        let flight = slot.flight.get_or_insert_with(WorkspaceScanFlight::default);
        let submission = flight.submit(lifetime);
        (submission, flight.metrics())
    };
    section.imp().refresh_runtime.update_metrics(|m| {
        m.empty_probe_active_per_folder_high_water = m
            .empty_probe_active_per_folder_high_water
            .max(metrics.active_high_water);
        m.empty_probe_pending_per_folder_high_water = m
            .empty_probe_pending_per_folder_high_water
            .max(metrics.pending_high_water);
    });
    let ticket = match submission {
        ChildScanSubmission::Start(ticket) | ChildScanSubmission::QueueLatest { ticket, .. } => {
            ticket
        }
    };
    let request = PendingFolderEmptyProbe {
        ticket,
        store: top_level_store.downgrade(),
        item: item.downgrade(),
        folder_path,
        initial_index,
        visibility,
    };

    match submission {
        ChildScanSubmission::Start(_) => start_folder_empty_probe(section, key, request),
        ChildScanSubmission::QueueLatest { cancel_active, .. } => {
            let cancelled_before_admission = {
                let mut probes = section.imp().folder_probes.borrow_mut();
                let slot = probes.slots.entry(key.clone()).or_default();
                slot.pending = Some(request);
                slot.admission.take().is_some_and(|waiting| {
                    let matches = waiting.ticket == cancel_active;
                    if !matches {
                        slot.admission = Some(waiting);
                    }
                    matches
                })
            };
            if cancelled_before_admission {
                finish_folder_empty_probe(section, key, cancel_active);
            } else {
                super::scan_execution::sync_child_scan_busy_state(section);
            }
        }
    }
}

fn start_folder_empty_probe(
    section: &LushtextWorkspaceSection,
    key: FolderEmptyProbeKey,
    request: PendingFolderEmptyProbe,
) {
    let lifetime = section.imp().flags().child_scan_lifetime.raw();
    let probes = section.imp().folder_probes.borrow();
    let is_active = probes
        .slots
        .get(&key)
        .and_then(|slot| slot.flight.as_ref())
        .is_some_and(|flight| flight.active() == Some(request.ticket));
    drop(probes);
    if !is_active || request.ticket.lifetime != lifetime {
        finish_folder_empty_probe(section, key, request.ticket);
        return;
    }
    let Some(permit) = super::scan_admission::try_acquire_workspace_scan_permit() else {
        section
            .imp()
            .folder_probes
            .borrow_mut()
            .slots
            .entry(key)
            .or_default()
            .admission = Some(request);
        super::scan_admission::arm_workspace_scan_admission_retry(section);
        super::scan_execution::sync_child_scan_busy_state(section);
        return;
    };
    let mut probes = section.imp().folder_probes.borrow_mut();
    if let Some(slot) = probes.slots.get_mut(&key) {
        slot.admission = None;
    }
    drop(probes);
    let Some(top_level_store) = request.store.upgrade() else {
        drop(permit);
        finish_folder_empty_probe(section, key, request.ticket);
        return;
    };
    let Some(item) = request.item.upgrade() else {
        drop(permit);
        finish_folder_empty_probe(section, key, request.ticket);
        return;
    };
    section
        .imp()
        .folder_probes
        .borrow_mut()
        .slots
        .entry(key.clone())
        .or_default()
        .active = Some(ActiveFolderEmptyProbe {
        ticket: request.ticket,
        folder_path: request.folder_path.clone(),
    });
    super::scan_execution::sync_child_scan_busy_state(section);

    let section_weak = section.downgrade();
    let path_for_check = request.folder_path.clone();
    let ticket = request.ticket;
    let initial_index = request.initial_index;
    let visibility = request.visibility;
    #[cfg(feature = "test-utils")]
    let scan_delay = section.imp().refresh_runtime.metrics().test_scan_delay;
    #[cfg(feature = "test-utils")]
    let empty_probe_reads = section.imp().refresh_runtime.test_empty_probe_reads.clone();
    gtk_lush_tasks::spawn_blocking_then(
        (top_level_store, item, request.folder_path, permit),
        move || {
            let is_empty =
                lushtext_services::workspace::file_tree::is_dir_empty(&path_for_check, &visibility);
            #[cfg(feature = "test-utils")]
            {
                empty_probe_reads.increment();
                if !scan_delay.is_zero() {
                    std::thread::sleep(scan_delay);
                }
            }
            is_empty
        },
        move |(top_level_store, item, folder_path, _permit), is_empty| {
            let Some(section) = section_weak.upgrade() else {
                return;
            };
            let lifetime = section.imp().flags().child_scan_lifetime.raw();
            let (current, owns_active) = {
                let probes = section.imp().folder_probes.borrow();
                let slot = probes.slots.get(&key);
                (
                    slot.and_then(|s| s.flight.as_ref())
                        .is_some_and(|flight| flight.is_current(ticket, lifetime)),
                    slot.and_then(|s| s.active.as_ref()).is_some_and(|active| {
                        active.ticket == ticket && active.folder_path == folder_path
                    }),
                )
            };
            let (owns_store, in_root) = {
                let tree = section.imp().tree_state.borrow();
                (
                    tree.top_level_store
                        .as_ref()
                        .is_some_and(|owned| owned.as_ptr() == top_level_store.as_ptr()),
                    tree.drilldown_stack.is_empty(),
                )
            };
            if !current
                || !owns_active
                || !owns_store
                || !in_root
                || item.path().as_deref() != Some(folder_path.as_path())
            {
                reject_stale_folder_empty_probe(&section, key, ticket);
                return;
            }

            let current_index = if top_level_store
                .item(initial_index)
                .and_downcast::<FileTreeItem>()
                .is_some_and(|current| {
                    current.path().as_deref() == Some(folder_path.as_path())
                        && current.workspace_folder_id() == item.workspace_folder_id()
                }) {
                Some(initial_index)
            } else {
                (0..top_level_store.n_items()).find(|candidate_index| {
                    top_level_store
                        .item(*candidate_index)
                        .and_downcast::<FileTreeItem>()
                        .is_some_and(|current| {
                            current.path().as_deref() == Some(folder_path.as_path())
                                && current.workspace_folder_id() == item.workspace_folder_id()
                        })
                })
            };

            let Some(current_index) = current_index else {
                finish_folder_empty_probe(&section, key, ticket);
                return;
            };

            // Publishing splices the folder's top-level item, and a splice
            // gives it a fresh, collapsed `TreeListRow`. The probe was only
            // scheduled for a collapsed folder; if the user expanded it while
            // the worker ran, the expansion's own child scan now owns what the
            // folder shows, and splicing would silently collapse it while
            // `expanded_paths` still records it as open — with no deferred
            // restore queued to put it back. Treat the probe as superseded.
            if top_level_folder_row_is_expanded(&section, current_index) {
                reject_stale_folder_empty_probe(&section, key, ticket);
                return;
            }

            item.set_emptiness(
                lushtext_services::workspace::file_tree::DirectoryEmptiness::from_checked(is_empty),
            );
            top_level_store.splice(current_index, 1, &[item]);
            section.imp().refresh_runtime.update_metrics(|m| {
                m.empty_probe_terminal_publications =
                    m.empty_probe_terminal_publications.saturating_add(1);
            });
            finish_folder_empty_probe(&section, key, ticket);
        },
    );
}

/// Whether the live row for one top-level store item is currently expanded.
///
/// Reads the row straight from the flattened model rather than through the
/// `dir_rows` cache, which can hand back a row a splice has already replaced.
pub(super) fn top_level_folder_row_is_expanded(
    section: &LushtextWorkspaceSection,
    top_level_index: u32,
) -> bool {
    section
        .imp()
        .tree_state
        .borrow()
        .tree_model
        .as_ref()
        .and_then(|model| model.child_row(top_level_index))
        .is_some_and(|row| row.is_expanded())
}

fn reject_stale_folder_empty_probe(
    section: &LushtextWorkspaceSection,
    key: FolderEmptyProbeKey,
    ticket: ChildScanTicket,
) {
    section.imp().refresh_runtime.update_metrics(|m| {
        m.empty_probe_stale_rejections = m.empty_probe_stale_rejections.saturating_add(1);
    });
    finish_folder_empty_probe(section, key, ticket);
}

pub(super) fn retry_one_folder_empty_admission(section: &LushtextWorkspaceSection) -> bool {
    let request = {
        let mut probes = section.imp().folder_probes.borrow_mut();
        probes.next_admission_key().and_then(|key| {
            probes
                .slots
                .get_mut(&key)
                .and_then(|slot| slot.admission.take())
                .map(|req| (key, req))
        })
    };
    let Some((key, request)) = request else {
        return false;
    };
    start_folder_empty_probe(section, key, request);
    true
}

fn finish_folder_empty_probe(
    section: &LushtextWorkspaceSection,
    key: FolderEmptyProbeKey,
    ticket: ChildScanTicket,
) {
    let latest = {
        let mut probes = section.imp().folder_probes.borrow_mut();
        let Some(slot) = probes.slots.get_mut(&key) else {
            return;
        };
        if slot
            .active
            .as_ref()
            .is_some_and(|active| active.ticket == ticket)
        {
            slot.active = None;
        }
        let finish = slot
            .flight
            .as_mut()
            .map_or(ChildScanFinish::Stale, |flight| flight.finish(ticket));
        match finish {
            ChildScanFinish::StartLatest(latest) => {
                let request = slot
                    .pending
                    .take()
                    .filter(|request| request.ticket == latest);
                if request.is_none()
                    && let Some(flight) = slot.flight.as_mut()
                {
                    flight.cancel_all();
                }
                request
            }
            ChildScanFinish::Stale | ChildScanFinish::Terminal => None,
        }
    };
    super::scan_execution::sync_child_scan_busy_state(section);
    if let Some(request) = latest {
        start_folder_empty_probe(section, key, request);
    }
}

pub(super) fn cancel_folder_empty_probes_under_roots(
    section: &LushtextWorkspaceSection,
    roots: &HashSet<PathBuf>,
) {
    let under_removed_root =
        |path: &Path| path.ancestors().any(|ancestor| roots.contains(ancestor));
    let removed = {
        let mut probes = section.imp().folder_probes.borrow_mut();
        probes
            .slots
            .extract_if(|_, slot| {
                slot.active
                    .as_ref()
                    .is_some_and(|a| under_removed_root(&a.folder_path))
                    || slot
                        .pending
                        .as_ref()
                        .is_some_and(|p| under_removed_root(&p.folder_path))
                    || slot
                        .admission
                        .as_ref()
                        .is_some_and(|p| under_removed_root(&p.folder_path))
            })
            .map(|(_, slot)| slot)
            .collect::<Vec<_>>()
    };
    for mut slot in removed {
        if let Some(mut flight) = slot.flight.take() {
            flight.cancel_all();
        }
    }
    super::scan_execution::sync_child_scan_busy_state(section);
}
