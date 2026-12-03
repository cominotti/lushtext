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
use lushtext_model::values::{MigrationGeneration, ScanGeneration};
use lushtext_services::persistence::{
    json_store,
    migration_ledger::{self, ActionableMigrationEntry},
};

use super::LushtextPreferences;

/// Maximum unresolved rename-migration rows rendered before an omitted-count summary row.
///
/// Kind: presentation cap; a power of two, never rounded down (`power-of-two-thresholds` D12):
/// bounds GTK widget allocation in `Preferences > Data`.
const MIGRATION_DIAGNOSTICS_MAX_RENDERED_ROWS: usize = 32;

/// Standalone controller + `AdwPreferencesGroup` for surfacing failed or
/// ambiguous rename migrations and allowing explicit user Retry or Dismiss.
#[derive(Clone)]
pub struct MigrationDiagnosticsGroup(Rc<MigrationDiagnosticsState>);

struct MigrationDiagnosticsState {
    group: libadwaita::PreferencesGroup,
    rows: RefCell<Vec<libadwaita::ActionRow>>,
    refresh_generation: Cell<ScanGeneration>,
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

        Self(Rc::new(MigrationDiagnosticsState {
            group,
            rows: RefCell::new(Vec::new()),
            refresh_generation: Cell::new(ScanGeneration::default()),
        }))
    }

    /// Underlying `libadwaita::PreferencesGroup` widget to mount into `Preferences > Data`.
    #[must_use]
    pub fn widget(&self) -> &libadwaita::PreferencesGroup {
        &self.0.group
    }

    /// Reload unresolved entries off the GTK thread and rebuild the row list.
    pub fn refresh(&self) {
        let generation = self.0.refresh_generation.get().next();
        self.0.refresh_generation.set(generation);
        let state_weak = Rc::downgrade(&self.0);
        spawn_blocking_then_weak(
            &self.0.group,
            || migration_ledger::list_actionable_entries(&json_store::data_dir()),
            move |_group, result| {
                let Some(state) = state_weak.upgrade() else {
                    return;
                };
                if state.refresh_generation.get() != generation {
                    return;
                }
                let controller = MigrationDiagnosticsGroup(state);
                match result {
                    Ok(entries) => controller.render_entries(&entries),
                    Err(error) => {
                        tracing::warn!("Could not load pending rename migrations: {error}");
                        controller.render_error(&error.to_string());
                    }
                }
            },
        );
    }

    fn clear_rows(&self) {
        let mut rows = self.0.rows.borrow_mut();
        for row in rows.drain(..) {
            self.0.group.remove(&row);
        }
    }

    fn render_error(&self, error_detail: &str) {
        self.clear_rows();
        let row = libadwaita::ActionRow::builder()
            .title("Could not inspect rename migration ledger")
            .subtitle(glib::markup_escape_text(error_detail).as_str())
            .build();
        row.set_widget_name("migration-diagnostics-error-row");
        self.0.group.add(&row);
        self.0.rows.borrow_mut().push(row);
        self.0.group.set_visible(true);
    }

    fn render_entries(&self, entries: &[ActionableMigrationEntry]) {
        self.clear_rows();
        if entries.is_empty() {
            self.0.group.set_visible(false);
            return;
        }

        let shown = entries.len().min(MIGRATION_DIAGNOSTICS_MAX_RENDERED_ROWS);
        for entry in &entries[..shown] {
            let row = self.build_entry_row(entry);
            self.0.group.add(&row);
            self.0.rows.borrow_mut().push(row);
        }
        if entries.len() > shown {
            let omitted = entries.len() - shown;
            let summary_row = libadwaita::ActionRow::builder()
                .title(format!("{omitted} more pending migrations omitted"))
                .subtitle("Resolve or dismiss shown entries to reveal the remaining items")
                .build();
            summary_row.set_widget_name("migration-diagnostics-omitted-row");
            self.0.group.add(&summary_row);
            self.0.rows.borrow_mut().push(summary_row);
        }
        self.0.group.set_visible(true);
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
        let state_retry = Rc::downgrade(&self.0);
        let retry_for_click = retry_btn.downgrade();
        let dismiss_for_retry = dismiss_btn.downgrade();
        let title_retry = title_plain.clone();
        retry_btn.connect_clicked(move |_| {
            if let Some(btn) = retry_for_click.upgrade() {
                btn.set_sensitive(false);
                accessibility::set_disabled(&btn, true);
            }
            if let Some(btn) = dismiss_for_retry.upgrade() {
                btn.set_sensitive(false);
                accessibility::set_disabled(&btn, true);
            }
            if let Some(state) = state_retry.upgrade() {
                MigrationDiagnosticsGroup(state).trigger_retry(generation, &title_retry);
            }
        });

        let state_dismiss = Rc::downgrade(&self.0);
        let retry_for_dismiss = retry_btn.downgrade();
        let dismiss_for_click = dismiss_btn.downgrade();
        let title_dismiss = title_plain;
        dismiss_btn.connect_clicked(move |_| {
            if let Some(btn) = retry_for_dismiss.upgrade() {
                btn.set_sensitive(false);
                accessibility::set_disabled(&btn, true);
            }
            if let Some(btn) = dismiss_for_click.upgrade() {
                btn.set_sensitive(false);
                accessibility::set_disabled(&btn, true);
            }
            if let Some(state) = state_dismiss.upgrade() {
                MigrationDiagnosticsGroup(state).trigger_dismiss(generation, &title_dismiss);
            }
        });

        row
    }

    fn trigger_retry(&self, generation: MigrationGeneration, label: &str) {
        let state_weak = Rc::downgrade(&self.0);
        let label = label.to_string();
        spawn_blocking_then_weak(
            &self.0.group,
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
                if let Some(state) = state_weak.upgrade() {
                    MigrationDiagnosticsGroup(state).refresh();
                }
            },
        );
    }

    fn trigger_dismiss(&self, generation: MigrationGeneration, label: &str) {
        let state_weak = Rc::downgrade(&self.0);
        let label = label.to_string();
        spawn_blocking_then_weak(
            &self.0.group,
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
                if let Some(state) = state_weak.upgrade() {
                    MigrationDiagnosticsGroup(state).refresh();
                }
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
