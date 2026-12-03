// SPDX-License-Identifier: GPL-3.0-or-later

//! Called presentation surface in `Preferences > Data` for discovering,
//! relinking (with bounded advisory suggestions), and deleting orphaned sidecars
//! and local history lineages (`WFR-LOCAL-HISTORY`, `WFR-NOTES-BOOKMARKS`).

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gio::prelude::*;
use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk4::prelude::*;
use libadwaita::prelude::*;
use lushtext_model::persistence::orphan_relink::{
    AdvisoryRelinkSuggestion, ORPHAN_SUGGESTION_MAX_CANDIDATES, ORPHAN_SUGGESTION_MAX_MILLIS,
    OrphanDetails, OrphanedSidecar, SuggestionConfidence,
};
use lushtext_model::values::ScanGeneration;
use lushtext_services::persistence::json_store;
use lushtext_services::persistence::orphan_relink::{
    DeleteOrphanRequest, RelinkOrphanOutcome, RelinkOrphanRequest, delete_orphaned_sidecar,
    find_advisory_suggestions, relink_orphaned_sidecar, scan_orphaned_sidecars,
};
use lushtext_services::workspace::workspace_manager;

use super::LushtextPreferences;
use crate::ui::accessibility;

/// Maximum orphaned sidecar rows rendered before an omitted-count summary row.
///
/// Kind: presentation cap; a power of two, never rounded down (`power-of-two-thresholds` D12):
/// bounds GTK widget allocation in `Preferences > Data`.
const ORPHAN_RELINK_MAX_RENDERED_ROWS: usize = 32;

/// Standalone `Orphaned History & Notes` preferences group mounted into
/// `Preferences > Data` once per dialog instance.
#[derive(Clone)]
pub struct OrphanRelinkGroup(Rc<OrphanRelinkState>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OrphanScanPhase {
    Pending,
    Ready,
}

struct OrphanRelinkData {
    rows: Vec<libadwaita::ActionRow>,
    items: Vec<OrphanedSidecar>,
    workspace_folder_paths: Vec<PathBuf>,
    scan_generation: ScanGeneration,
    scan_phase: OrphanScanPhase,
}

impl Default for OrphanRelinkData {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            items: Vec::new(),
            workspace_folder_paths: Vec::new(),
            scan_generation: ScanGeneration::default(),
            scan_phase: OrphanScanPhase::Pending,
        }
    }
}

struct OrphanRelinkState {
    prefs: glib::WeakRef<LushtextPreferences>,
    group: libadwaita::PreferencesGroup,
    data: RefCell<OrphanRelinkData>,
}

impl OrphanRelinkGroup {
    fn new(prefs: &LushtextPreferences) -> Self {
        let group = libadwaita::PreferencesGroup::builder()
            .title("Orphaned History &amp; Notes")
            .description(
                "Saved local history, notes, or bookmarks whose original file or folder is missing.",
            )
            .visible(false)
            .build();
        accessibility::set_labelled_description(
            &group,
            "Orphaned History & Notes",
            "Review saved local history, bookmarks, and notes whose recorded file or folder is missing, and explicitly relink or delete them.",
        );
        let prefs_weak = glib::WeakRef::new();
        prefs_weak.set(Some(prefs));
        Self(Rc::new(OrphanRelinkState {
            prefs: prefs_weak,
            group,
            data: RefCell::new(OrphanRelinkData::default()),
        }))
    }

    /// Underlying Libadwaita preferences group widget.
    #[must_use]
    pub fn widget(&self) -> &libadwaita::PreferencesGroup {
        &self.0.group
    }

    /// Snapshot of orphaned items currently rendered in this group.
    #[must_use]
    pub fn items(&self) -> Vec<OrphanedSidecar> {
        self.0.data.borrow().items.clone()
    }

    /// Whether the most recent asynchronous scan has completed.
    #[must_use]
    pub fn scan_completed(&self) -> bool {
        matches!(self.0.data.borrow().scan_phase, OrphanScanPhase::Ready)
    }

    /// Re-scan app data off the GTK main thread and refresh group visibility and rows.
    pub fn refresh(&self) {
        let generation = {
            let mut data = self.0.data.borrow_mut();
            let next = data.scan_generation.next();
            data.scan_generation = next;
            data.scan_phase = OrphanScanPhase::Pending;
            next
        };
        let group_weak = Rc::downgrade(&self.0);

        gtk_lush_tasks::spawn_blocking_then_weak(
            &self.0.group,
            move || {
                let data_dir = json_store::data_dir();
                let report = scan_orphaned_sidecars(&data_dir);
                let folder_paths: Vec<PathBuf> = workspace_manager::load(&data_dir)
                    .unwrap_or_default()
                    .workspaces
                    .into_iter()
                    .flat_map(|ws| ws.folders.into_iter().map(|folder| folder.path))
                    .collect();
                (report, folder_paths)
            },
            move |_, (report_result, folder_paths)| {
                let Some(state) = group_weak.upgrade() else {
                    return;
                };
                let group = OrphanRelinkGroup(state);
                {
                    let mut data = group.0.data.borrow_mut();
                    if data.scan_generation != generation {
                        return;
                    }
                    data.scan_phase = OrphanScanPhase::Ready;
                    data.workspace_folder_paths = folder_paths;
                }
                match report_result {
                    Ok(report) => group.render_items(report.items),
                    Err(error) => {
                        tracing::warn!("Failed to scan orphaned sidecars: {error}");
                        group.render_items(Vec::new());
                    }
                }
            },
        );
    }

    fn render_items(&self, items: Vec<OrphanedSidecar>) {
        let old_rows = std::mem::take(&mut self.0.data.borrow_mut().rows);
        for row in old_rows {
            self.0.group.remove(&row);
        }
        let is_empty = items.is_empty();
        self.0.group.set_visible(!is_empty);

        let shown = items.len().min(ORPHAN_RELINK_MAX_RENDERED_ROWS);
        let mut new_rows: Vec<libadwaita::ActionRow> = items
            .iter()
            .take(shown)
            .map(|item| {
                let row = self.build_row(item);
                self.0.group.add(&row);
                row
            })
            .collect();
        if items.len() > shown {
            let omitted = items.len() - shown;
            let summary_row = libadwaita::ActionRow::builder()
                .title(format!("{omitted} more orphaned items omitted"))
                .subtitle("Relink or delete shown entries to reveal the remaining items")
                .build();
            summary_row.set_widget_name("orphan-relink-omitted-row");
            self.0.group.add(&summary_row);
            new_rows.push(summary_row);
        }
        let mut data = self.0.data.borrow_mut();
        data.items = items;
        data.rows = new_rows;
    }

    fn build_row(&self, item: &OrphanedSidecar) -> libadwaita::ActionRow {
        let title = orphan_row_title(item);
        let subtitle = orphan_row_subtitle(item);
        let row = libadwaita::ActionRow::builder()
            .title(&title)
            .subtitle(&subtitle)
            .use_markup(false)
            .build();
        accessibility::set_labelled_description(&row, &title, &subtitle);

        let relink_button = gtk4::Button::builder()
            .label("Relink…")
            .name(format!(
                "orphan-relink-{}",
                item.identity.sidecar_id().as_str()
            ))
            .valign(gtk4::Align::Center)
            .css_classes(["flat"])
            .build();
        accessibility::set_labelled_description(
            &relink_button,
            &format!("Relink {title}"),
            "Look for a matching target or choose a replacement path on disk",
        );
        let state_relink = Rc::downgrade(&self.0);
        let item_relink = item.clone();
        relink_button.connect_clicked(move |_| {
            if let Some(state) = state_relink.upgrade() {
                OrphanRelinkGroup(state).prompt_relink_orphan(&item_relink);
            }
        });
        row.add_suffix(&relink_button);

        let delete_button = gtk4::Button::builder()
            .icon_name("user-trash-symbolic")
            .name(format!(
                "orphan-delete-{}",
                item.identity.sidecar_id().as_str()
            ))
            .tooltip_text("Delete orphaned data")
            .valign(gtk4::Align::Center)
            .css_classes(["flat", "destructive-action"])
            .build();
        accessibility::set_labelled_description(
            &delete_button,
            &format!("Delete orphaned data for {title}"),
            "Permanently delete this orphaned sidecar after confirmation",
        );
        let state_delete = Rc::downgrade(&self.0);
        let item_delete = item.clone();
        delete_button.connect_clicked(move |_| {
            if let Some(state) = state_delete.upgrade() {
                OrphanRelinkGroup(state).prompt_delete_orphan(&item_delete);
            }
        });
        row.add_suffix(&delete_button);

        row
    }

    /// Run bounded advisory suggestion discovery for `orphan`, then present an
    /// explicit confirmation dialog (if a match was found) or target file/folder chooser.
    pub fn prompt_relink_orphan(&self, orphan: &OrphanedSidecar) {
        let folder_paths = self.0.data.borrow().workspace_folder_paths.clone();
        let orphan_bg = orphan.clone();
        let orphan_ui = orphan.clone();
        let group_weak = Rc::downgrade(&self.0);

        gtk_lush_tasks::spawn_blocking_then_weak(
            &self.0.group,
            move || {
                find_advisory_suggestions(
                    &orphan_bg,
                    &folder_paths,
                    None,
                    ORPHAN_SUGGESTION_MAX_CANDIDATES,
                    Duration::from_millis(ORPHAN_SUGGESTION_MAX_MILLIS),
                )
            },
            move |_, suggestions| {
                if let Some(state) = group_weak.upgrade() {
                    OrphanRelinkGroup(state).present_relink_choice(&orphan_ui, &suggestions);
                }
            },
        );
    }

    fn present_relink_choice(
        &self,
        orphan: &OrphanedSidecar,
        suggestions: &[AdvisoryRelinkSuggestion],
    ) {
        let Some(prefs) = self.0.prefs.upgrade() else {
            return;
        };
        let Some(top) = suggestions.first() else {
            self.open_target_chooser(&prefs, orphan);
            return;
        };

        let reason = match top.confidence {
            SuggestionConfidence::FileIdentityMatch => {
                "Matches the original file's filesystem identity."
            }
            SuggestionConfidence::ContentHashMatch => {
                "Matches the latest saved local-history content."
            }
        };
        let suggested_path = top.candidate_path.as_path().to_path_buf();
        let dialog = libadwaita::AlertDialog::builder()
            .heading("Suggested Relink Target Found")
            .body(format!(
                "{reason}\n\nCandidate: {}\n\nNothing is relinked until you confirm.",
                suggested_path.display()
            ))
            .close_response("cancel")
            .default_response("relink")
            .build();
        dialog.add_responses(&[
            ("cancel", "Cancel"),
            ("choose", "Choose Another…"),
            ("relink", "Relink to Suggested"),
        ]);
        dialog.set_response_appearance("relink", libadwaita::ResponseAppearance::Suggested);

        let state_weak = Rc::downgrade(&self.0);
        let orphan_c = orphan.clone();
        let prefs_weak = prefs.downgrade();
        dialog.connect_response(None, move |_, response| {
            let Some(state) = state_weak.upgrade() else {
                return;
            };
            let group = OrphanRelinkGroup(state);
            match response {
                "relink" => group.relink_orphan_to_path(&orphan_c, &suggested_path),
                "choose" => {
                    if let Some(prefs) = prefs_weak.upgrade() {
                        group.open_target_chooser(&prefs, &orphan_c);
                    }
                }
                _ => {}
            }
        });
        dialog.present(Some(&prefs));
    }

    fn open_target_chooser(&self, prefs: &LushtextPreferences, orphan: &OrphanedSidecar) {
        let parent = prefs.root().and_downcast::<gtk4::Window>();
        let title = if orphan.identity.is_folder() {
            "Select Folder for Orphaned Note"
        } else {
            "Select File to Relink"
        };
        let dialog = gtk4::FileDialog::builder().title(title).modal(true).build();
        let state_weak = Rc::downgrade(&self.0);
        let orphan_c = orphan.clone();
        if orphan.identity.is_folder() {
            dialog.select_folder(parent.as_ref(), gio::Cancellable::NONE, move |res| {
                if let Ok(file) = res
                    && let Some(path) = file.path()
                    && let Some(state) = state_weak.upgrade()
                {
                    OrphanRelinkGroup(state).relink_orphan_to_path(&orphan_c, &path);
                }
            });
        } else {
            dialog.open(parent.as_ref(), gio::Cancellable::NONE, move |res| {
                if let Ok(file) = res
                    && let Some(path) = file.path()
                    && let Some(state) = state_weak.upgrade()
                {
                    OrphanRelinkGroup(state).relink_orphan_to_path(&orphan_c, &path);
                }
            });
        }
    }

    /// Execute explicit user-confirmed relinking to `target_path` off-thread.
    pub fn relink_orphan_to_path(&self, orphan: &OrphanedSidecar, target_path: &Path) {
        let orphan_bg = orphan.clone();
        let target_bg = target_path.to_path_buf();
        let group_weak = Rc::downgrade(&self.0);

        gtk_lush_tasks::spawn_blocking_then_weak(
            &self.0.group,
            move || {
                let data_dir = json_store::data_dir();
                relink_orphaned_sidecar(RelinkOrphanRequest {
                    data_dir: &data_dir,
                    orphan: &orphan_bg,
                    new_target_path: &target_bg,
                })
            },
            move |_, result| {
                let Some(state) = group_weak.upgrade() else {
                    return;
                };
                let group = OrphanRelinkGroup(state);
                match result {
                    Ok(RelinkOrphanOutcome::Relinked { destination, .. }) => {
                        let name = destination.as_path().file_name().map_or_else(
                            || destination.as_path().display().to_string(),
                            |n| n.to_string_lossy().into_owned(),
                        );
                        group.show_toast(&format!("Relinked to {name}"));
                    }
                    Ok(RelinkOrphanOutcome::ConflictPreserved { reason }) => {
                        group.show_toast(reason.as_str());
                    }
                    Err(error) => {
                        group.show_toast(&format!("Could not relink item: {error}"));
                    }
                }
                group.refresh();
            },
        );
    }

    /// Ask for destructive confirmation before deleting an orphaned sidecar.
    pub fn prompt_delete_orphan(&self, orphan: &OrphanedSidecar) {
        let Some(prefs) = self.0.prefs.upgrade() else {
            return;
        };
        let kind_label = orphan_kind_label(orphan);
        let original = orphan.identity.display_path().display().to_string();
        let dialog = libadwaita::AlertDialog::builder()
            .heading(format!("Delete Orphaned {kind_label}?"))
            .body(format!(
                "This permanently deletes the saved {kind_label} previously linked to:\n\n{original}"
            ))
            .close_response("cancel")
            .default_response("cancel")
            .build();
        dialog.add_responses(&[("cancel", "Cancel"), ("delete", "Delete")]);
        dialog.set_response_appearance("delete", libadwaita::ResponseAppearance::Destructive);

        let state_weak = Rc::downgrade(&self.0);
        let orphan_c = orphan.clone();
        dialog.connect_response(None, move |_, response| {
            if response == "delete"
                && let Some(state) = state_weak.upgrade()
            {
                OrphanRelinkGroup(state).delete_orphan_confirmed(&orphan_c);
            }
        });
        dialog.present(Some(&prefs));
    }

    /// Permanently delete `orphan` after explicit confirmation.
    pub fn delete_orphan_confirmed(&self, orphan: &OrphanedSidecar) {
        let orphan_bg = orphan.clone();
        let group_weak = Rc::downgrade(&self.0);

        gtk_lush_tasks::spawn_blocking_then_weak(
            &self.0.group,
            move || {
                let data_dir = json_store::data_dir();
                delete_orphaned_sidecar(DeleteOrphanRequest {
                    data_dir: &data_dir,
                    orphan: &orphan_bg,
                })
            },
            move |_, result| {
                let Some(state) = group_weak.upgrade() else {
                    return;
                };
                let group = OrphanRelinkGroup(state);
                match result {
                    Ok(()) => group.show_toast("Orphaned entry deleted."),
                    Err(error) => group.show_toast(&format!("Could not delete entry: {error}")),
                }
                group.refresh();
            },
        );
    }

    fn show_toast(&self, message: &str) {
        if let Some(prefs) = self.0.prefs.upgrade() {
            prefs.add_toast(libadwaita::Toast::new(message));
        }
    }
}

impl LushtextPreferences {
    /// Mount and refresh the standalone `Orphaned History & Notes` group on the Data page.
    ///
    /// Idempotent across repeated calls: created once per `LushtextPreferences`
    /// dialog and refreshed on every call.
    #[must_use]
    pub fn mount_orphan_relink(&self) -> Option<OrphanRelinkGroup> {
        if let Some(existing) = self.imp().data_groups.orphan_relink.get() {
            existing.refresh();
            return Some(existing.clone());
        }
        let page = self
            .imp()
            .data_details_group
            .ancestor(libadwaita::PreferencesPage::static_type())
            .and_downcast::<libadwaita::PreferencesPage>()?;
        let group = OrphanRelinkGroup::new(self);
        page.add(group.widget());
        let _ = self.imp().data_groups.orphan_relink.set(group.clone());
        group.refresh();
        Some(group)
    }
}

fn orphan_kind_label(item: &OrphanedSidecar) -> &'static str {
    match &item.details {
        OrphanDetails::LocalHistory { .. } => "Local History",
        OrphanDetails::Bookmark { .. } => "Bookmarks",
        OrphanDetails::DocumentNote { .. } => "Document Note",
        OrphanDetails::FolderNote { .. } => "Folder Note",
    }
}

fn orphan_row_title(item: &OrphanedSidecar) -> String {
    let base_name = item.identity.display_path().file_name().map_or_else(
        || item.identity.display_path().display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    match &item.details {
        OrphanDetails::LocalHistory { snapshot_count, .. } => {
            let noun = if *snapshot_count == 1 {
                "snapshot"
            } else {
                "snapshots"
            };
            format!("Local History — {base_name} ({snapshot_count} {noun})")
        }
        OrphanDetails::Bookmark { count } => {
            let noun = if *count == 1 { "bookmark" } else { "bookmarks" };
            format!("Bookmarks — {base_name} ({count} {noun})")
        }
        OrphanDetails::DocumentNote { .. } => format!("Document Note — {base_name}"),
        OrphanDetails::FolderNote { .. } => format!("Folder Note — {base_name}"),
    }
}

fn orphan_row_subtitle(item: &OrphanedSidecar) -> String {
    let path_str = item.identity.display_path().display().to_string();
    match &item.details {
        OrphanDetails::DocumentNote { title_preview, .. }
        | OrphanDetails::FolderNote { title_preview, .. }
            if !title_preview.as_str().is_empty() =>
        {
            format!("{path_str} — {}", title_preview.as_str())
        }
        _ => path_str,
    }
}
