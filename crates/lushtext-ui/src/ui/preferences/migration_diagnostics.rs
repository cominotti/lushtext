// SPDX-License-Identifier: GPL-3.0-or-later

//! Preferences > Data > Pending Rename Migrations: Retry and Dismiss controls
//! for unresolved (`NeedsAttention`) or retry-exhausted (`Exhausted`) entries
//! in `migration-ledger.json` (`M-9`).

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;

use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk_lush_tasks::spawn_blocking_then_weak;
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita::prelude::*;

use crate::ui::accessibility::{self, AnnouncementLane};
use lushtext_model::persistence::migration_ledger::MigrationStage;
use lushtext_model::values::MigrationGeneration;
use lushtext_services::persistence::{
    json_store,
    migration_ledger::{self, ActionableMigrationEntry},
};

use super::LushtextPreferences;

/// Standalone controller + `AdwPreferencesGroup` for surfacing failed or
/// ambiguous rename migrations and allowing explicit user Retry or Dismiss.
#[derive(Clone)]
pub struct MigrationDiagnosticsGroup {
    group: libadwaita::PreferencesGroup,
    rows: Rc<RefCell<Vec<libadwaita::ActionRow>>>,
    refresh_generation: Rc<Cell<u64>>,
}

impl Default for MigrationDiagnosticsGroup {
    fn default() -> Self {
        Self::new()
    }
}

impl MigrationDiagnosticsGroup {
    /// Construct an initially hidden diagnostics group for `Preferences > Data`.
    #[must_use]
    pub fn new() -> Self {
        let group = libadwaita::PreferencesGroup::builder()
            .title("Pending Rename Migrations")
            .description("Unresolved metadata updates from earlier file or folder renames")
            .visible(false)
            .build();
        group.set_widget_name("migration-diagnostics-group");
        accessibility::set_label(&group, "Pending Rename Migrations");
        accessibility::set_description(
            &group,
            "Lists interrupted or failed file rename metadata migrations with retry and dismiss actions",
        );

        Self {
            group,
            rows: Rc::new(RefCell::new(Vec::new())),
            refresh_generation: Rc::new(Cell::new(0)),
        }
    }

    /// Underlying `libadwaita::PreferencesGroup` widget to mount into `Preferences > Data`.
    #[must_use]
    pub fn widget(&self) -> &libadwaita::PreferencesGroup {
        &self.group
    }

    /// Reload unresolved entries off the GTK thread and rebuild the row list.
    pub fn refresh(&self) {
        let generation = self.refresh_generation.get().wrapping_add(1);
        self.refresh_generation.set(generation);
        let this = self.clone();
        spawn_blocking_then_weak(
            &self.group,
            || migration_ledger::list_actionable_entries(&json_store::data_dir()),
            move |_group, result| {
                if this.refresh_generation.get() != generation {
                    return;
                }
                match result {
                    Ok(entries) => this.render_entries(&entries),
                    Err(error) => {
                        tracing::warn!("Could not load pending rename migrations: {error}");
                        this.render_error(&error.to_string());
                    }
                }
            },
        );
    }

    fn clear_rows(&self) {
        let mut rows = self.rows.borrow_mut();
        for row in rows.drain(..) {
            self.group.remove(&row);
        }
    }

    fn render_error(&self, error_detail: &str) {
        self.clear_rows();
        let row = libadwaita::ActionRow::builder()
            .title("Could not inspect rename migration ledger")
            .subtitle(glib::markup_escape_text(error_detail).as_str())
            .build();
        row.set_widget_name("migration-diagnostics-error-row");
        self.group.add(&row);
        self.rows.borrow_mut().push(row);
        self.group.set_visible(true);
    }

    fn render_entries(&self, entries: &[ActionableMigrationEntry]) {
        self.clear_rows();
        if entries.is_empty() {
            self.group.set_visible(false);
            return;
        }

        for entry in entries {
            let row = self.build_entry_row(entry);
            self.group.add(&row);
            self.rows.borrow_mut().push(row);
        }
        self.group.set_visible(true);
    }

    fn build_entry_row(&self, entry: &ActionableMigrationEntry) -> libadwaita::ActionRow {
        let title_plain = entry_title(entry.old_path.as_path(), entry.new_path.as_path());
        let subtitle_plain = entry_subtitle(entry);
        let row = libadwaita::ActionRow::builder()
            .title(glib::markup_escape_text(&title_plain).as_str())
            .subtitle(glib::markup_escape_text(&subtitle_plain).as_str())
            .build();
        row.set_widget_name(&format!("migration-diagnostic-{}", entry.generation.get()));

        let actions = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(6)
            .valign(gtk4::Align::Center)
            .build();

        let retry_btn = gtk4::Button::builder()
            .label("Retry")
            .valign(gtk4::Align::Center)
            .build();
        retry_btn.add_css_class("flat");
        retry_btn.set_widget_name(&format!("migration-retry-{}", entry.generation.get()));
        accessibility::set_label(&retry_btn, &format!("Retry {title_plain}"));
        accessibility::set_description(
            &retry_btn,
            "Re-check disk state and retry moving sidecars for this rename",
        );

        let dismiss_btn = gtk4::Button::builder()
            .label("Dismiss")
            .valign(gtk4::Align::Center)
            .build();
        dismiss_btn.add_css_class("flat");
        dismiss_btn.add_css_class("destructive-action");
        dismiss_btn.set_widget_name(&format!("migration-dismiss-{}", entry.generation.get()));
        accessibility::set_label(&dismiss_btn, &format!("Dismiss {title_plain}"));
        accessibility::set_description(
            &dismiss_btn,
            "Remove this rename migration entry without moving remaining sidecars",
        );

        actions.append(&retry_btn);
        actions.append(&dismiss_btn);
        row.add_suffix(&actions);

        let generation = entry.generation;
        let controller_retry = self.clone();
        let retry_for_click = retry_btn.clone();
        let dismiss_for_retry = dismiss_btn.clone();
        let title_retry = title_plain.clone();
        retry_btn.connect_clicked(move |_| {
            retry_for_click.set_sensitive(false);
            dismiss_for_retry.set_sensitive(false);
            accessibility::set_disabled(&retry_for_click, true);
            accessibility::set_disabled(&dismiss_for_retry, true);
            controller_retry.trigger_retry(generation, &title_retry);
        });

        let controller_dismiss = self.clone();
        let retry_for_dismiss = retry_btn;
        let dismiss_for_click = dismiss_btn.clone();
        let title_dismiss = title_plain;
        dismiss_btn.connect_clicked(move |_| {
            retry_for_dismiss.set_sensitive(false);
            dismiss_for_click.set_sensitive(false);
            accessibility::set_disabled(&retry_for_dismiss, true);
            accessibility::set_disabled(&dismiss_for_click, true);
            controller_dismiss.trigger_dismiss(generation, &title_dismiss);
        });

        row
    }

    fn trigger_retry(&self, generation: MigrationGeneration, label: &str) {
        let this = self.clone();
        let label = label.to_string();
        spawn_blocking_then_weak(
            &self.group,
            move || migration_ledger::retry_entry(&json_store::data_dir(), generation),
            move |group, result| {
                match result {
                    Ok(report) => {
                        let summary = if report.needs_attention > 0 {
                            format!("{label}: disk state still needs manual resolution")
                        } else if !report.diagnostics.is_empty() {
                            format!("{label}: retry did not complete every metadata category")
                        } else {
                            format!("Completed retry for {label}")
                        };
                        accessibility::announce_with_lane(
                            &group,
                            &summary,
                            AnnouncementLane::StatusUpdate,
                        );
                    }
                    Err(error) => {
                        tracing::warn!("Retry failed for generation {generation}: {error}");
                        accessibility::announce_with_lane(
                            &group,
                            &format!("Retry failed for {label}"),
                            AnnouncementLane::StatusUpdate,
                        );
                    }
                }
                this.refresh();
            },
        );
    }

    fn trigger_dismiss(&self, generation: MigrationGeneration, label: &str) {
        let this = self.clone();
        let label = label.to_string();
        spawn_blocking_then_weak(
            &self.group,
            move || migration_ledger::dismiss_entry(&json_store::data_dir(), generation),
            move |group, result| {
                if let Err(error) = result {
                    tracing::warn!("Dismiss failed for generation {generation}: {error}");
                } else {
                    accessibility::announce_with_lane(
                        &group,
                        &format!("Dismissed migration warning for {label}"),
                        AnnouncementLane::StatusUpdate,
                    );
                }
                this.refresh();
            },
        );
    }
}

fn entry_title(old_path: &Path, new_path: &Path) -> String {
    let old_name = old_path.file_name().map_or_else(
        || old_path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let new_name = new_path.file_name().map_or_else(
        || new_path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    format!("{old_name} → {new_name}")
}

fn entry_subtitle(entry: &ActionableMigrationEntry) -> String {
    match &entry.stage {
        MigrationStage::NeedsAttention { reason, .. } => format!("Needs attention: {reason}"),
        MigrationStage::PreRename { .. } => {
            "Interrupted before rename completed; disk verification required".to_string()
        }
        MigrationStage::Committed => {
            let labels: Vec<&str> = entry
                .incomplete_kinds
                .iter()
                .map(|k| k.kind.label())
                .collect();
            let detail = entry
                .incomplete_kinds
                .iter()
                .find_map(|k| k.last_error())
                .unwrap_or("retry limit reached");
            format!("Failed kinds ({}) — {detail}", labels.join(", "))
        }
    }
}

impl LushtextPreferences {
    /// Mount and refresh the standalone migration-diagnostics group on the Data page.
    ///
    /// Idempotent across repeated calls: the group is created once per
    /// `LushtextPreferences` dialog and refreshed on every call.
    #[must_use]
    pub fn mount_migration_diagnostics(&self) -> Option<MigrationDiagnosticsGroup> {
        if let Some(existing) = self.imp().data_groups.migration_diagnostics.get() {
            existing.refresh();
            return Some(existing.clone());
        }
        let page = self
            .imp()
            .data_details_group
            .ancestor(libadwaita::PreferencesPage::static_type())
            .and_downcast::<libadwaita::PreferencesPage>()?;
        let group = MigrationDiagnosticsGroup::new();
        page.add(group.widget());
        let _ = self
            .imp()
            .data_groups
            .migration_diagnostics
            .set(group.clone());
        group.refresh();
        Some(group)
    }
}
