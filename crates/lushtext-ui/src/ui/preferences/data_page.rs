// SPDX-License-Identifier: GPL-3.0-or-later

//! Preferences Data page workflow for app-owned metadata format scans.
//!
//! The preferences implementation owns the template children, while this module
//! owns the background scan/convert commands and their read-model projection
//! back into the Data page rows.

use std::time::{Duration, Instant};

use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk_lush_tasks::spawn_blocking_then_weak;
use gtk4::glib;
use gtk4::prelude::*;
use libadwaita::prelude::*;

use crate::ui::accessibility;
use lushtext_services::{persistence::format_upgrade, persistence::json_store};

use super::LushtextPreferences;

/// Maximum rows rendered per metadata group before showing an omitted-count row.
///
/// Kind: presentation cap; a power of two, never rounded down
/// (`power-of-two-thresholds` D12): it cuts a list before an omitted-count row.
const DATA_DETAILS_MAX_ROWS_PER_GROUP: usize = 32;
/// Minimum time a successful fast scan remains visibly "checking" in Preferences.
///
/// One second is long enough for users to perceive that Refresh did work while
/// staying short enough that genuinely slow scans are not delayed further.
const DATA_SCAN_MINIMUM_VISIBLE_DURATION: Duration = Duration::from_secs(1);

/// Last failed conversion attempt shown in the Preferences Data page.
struct DataPageAttemptFailure<'a> {
    detail: &'a str,
    backup_manifest_path: Option<&'a format_upgrade::FormatItemPath>,
}

/// Background conversion result returned to the Preferences Data page on the GTK main thread.
enum DataConvertWorkerResult {
    NoConvert(format_upgrade::FormatPlan),
    Applied {
        plan: format_upgrade::FormatPlan,
        result: Result<format_upgrade::FormatApplyOutcome, format_upgrade::FormatApplyError>,
    },
}

/// Presentation policy for a Data page scan result.
#[derive(Clone, Copy)]
enum DataScanPresentation {
    /// Initial scan on dialog open; companion groups already run their own startup scans.
    Initial,
    /// Post-conversion scan should reveal updated state and refresh companion groups immediately.
    PostConvert,
    /// Manual Refresh keeps the checking state visible long enough to prove the click did work.
    VisibleDwell,
}

impl DataScanPresentation {
    fn minimum_visible_duration(self) -> Duration {
        match self {
            Self::Initial | Self::PostConvert => Duration::ZERO,
            Self::VisibleDwell => DATA_SCAN_MINIMUM_VISIBLE_DURATION,
        }
    }

    const fn refreshes_companions(self) -> bool {
        match self {
            Self::Initial => false,
            Self::PostConvert | Self::VisibleDwell => true,
        }
    }
}

impl LushtextPreferences {
    /// Run the initial startup Data-page scan without extra dwell or duplicate companion scans.
    pub(super) fn run_data_scan_initial(&self) {
        self.run_data_scan(DataScanPresentation::Initial);
    }

    /// Run a post-conversion Data-page scan and refresh companion diagnostics/orphan groups.
    pub(super) fn run_data_scan_post_convert(&self) {
        self.run_data_scan(DataScanPresentation::PostConvert);
    }

    /// Run a manual scan that keeps the checking state visible for a short dwell.
    pub(super) fn run_data_scan_visible_dwell(&self) {
        self.run_data_scan(DataScanPresentation::VisibleDwell);
    }

    /// Run a Data-page scan on a background thread.
    fn run_data_scan(&self, presentation: DataScanPresentation) {
        let imp = self.imp();
        if !imp.begin_data_operation() {
            return;
        }
        self.show_data_operation_in_progress("Verifying app data formats");

        let prefs = self.clone();
        let scan_started_at = Instant::now();
        let minimum_visible_duration = presentation.minimum_visible_duration();
        let refresh_companions = presentation.refreshes_companions();
        spawn_blocking_then_weak(
            &prefs,
            || {
                let data_dir = json_store::data_dir();
                let inventory = format_upgrade::scan(&data_dir);
                format_upgrade::build_plan(&inventory)
            },
            move |prefs, plan| {
                let remaining = minimum_visible_duration.saturating_sub(scan_started_at.elapsed());
                if remaining.is_zero() {
                    prefs.complete_data_scan(&plan, refresh_companions);
                } else {
                    let prefs_weak = prefs.downgrade();
                    // GLib timeout callbacks run on the GTK main loop; the
                    // weak dialog reference prevents a delayed fast-scan result
                    // from keeping a closed Preferences dialog alive.
                    glib::timeout_add_local_once(remaining, move || {
                        if let Some(prefs) = prefs_weak.upgrade() {
                            prefs.complete_data_scan(&plan, refresh_companions);
                        }
                    });
                }
            },
        );
    }

    /// Run a supported conversion from the Data page.
    pub(super) fn run_data_convert(&self) {
        let imp = self.imp();
        if !imp.begin_data_operation() {
            return;
        }
        if !imp.data_last_scan_offers_convert() {
            imp.update_data_flags(|f| f.operation_inflight = false);
            return;
        }

        self.show_data_operation_in_progress("Updating supported older app data");

        let prefs = self.clone();
        spawn_blocking_then_weak(
            &prefs,
            move || {
                let data_dir = json_store::data_dir();
                let inventory = format_upgrade::scan(&data_dir);
                let plan = format_upgrade::build_plan(&inventory);
                if !plan.offers_convert() {
                    return DataConvertWorkerResult::NoConvert(plan);
                }
                let result = format_upgrade::apply_plan(&data_dir, &plan);
                DataConvertWorkerResult::Applied { plan, result }
            },
            |prefs, result| {
                let imp = prefs.imp();
                imp.update_data_flags(|f| f.operation_inflight = false);
                imp.data_scan_button.set_sensitive(true);
                match result {
                    DataConvertWorkerResult::NoConvert(plan) => {
                        let detail = if plan.has_no_action() {
                            None
                        } else {
                            Some("No supported conversion is available for the current scan")
                        };
                        let attempt_failure = detail.map(|detail| DataPageAttemptFailure {
                            detail,
                            backup_manifest_path: None,
                        });
                        prefs.render_data_plan(&plan, attempt_failure.as_ref());
                    }
                    DataConvertWorkerResult::Applied {
                        result: Ok(outcome),
                        ..
                    } if outcome.is_success() => prefs.run_data_scan_post_convert(),
                    DataConvertWorkerResult::Applied {
                        plan,
                        result: Ok(outcome),
                    } => {
                        let detail = outcome.failures.first().map_or_else(
                            || "The data update did not complete.".to_string(),
                            |failure| format!("{}: {}", failure.path.display(), failure.detail),
                        );
                        let attempt_failure = DataPageAttemptFailure {
                            detail: &detail,
                            backup_manifest_path: outcome.backup_manifest_path.as_ref(),
                        };
                        prefs.render_data_plan(&plan, Some(&attempt_failure));
                    }
                    DataConvertWorkerResult::Applied {
                        plan,
                        result: Err(error),
                    } => {
                        let detail = error.to_string();
                        let attempt_failure = DataPageAttemptFailure {
                            detail: &detail,
                            backup_manifest_path: None,
                        };
                        prefs.render_data_plan(&plan, Some(&attempt_failure));
                    }
                }
            },
        );
    }

    /// Render one scanned format plan into Data page status, details, and action state.
    fn render_data_plan(
        &self,
        plan: &format_upgrade::FormatPlan,
        failure: Option<&DataPageAttemptFailure<'_>>,
    ) {
        let imp = self.imp();
        let status = data_plan_status(plan, failure);
        let offers_convert = plan.offers_convert();
        let verified_current = failure.is_none() && plan.is_clean();
        imp.data_status_row.set_subtitle(&status);
        imp.data_current_indicator.set_visible(verified_current);
        imp.data_actions_group.set_visible(offers_convert);
        imp.data_convert_row.set_visible(offers_convert);
        imp.data_convert_button.set_sensitive(offers_convert);
        imp.data_convert_button.set_label(if failure.is_some() {
            "Retry"
        } else {
            "Convert"
        });
        imp.update_data_flags(|f| f.last_scan_offers_convert = offers_convert);
        self.render_data_details(plan, failure);
        self.refresh_data_accessibility_state();
        self.announce_data_plan_status(&status, failure.is_some());
    }

    /// Present an active Data-page operation before its background result lands.
    fn show_data_operation_in_progress(&self, subtitle: &str) {
        let imp = self.imp();
        imp.data_current_indicator.set_visible(false);
        imp.data_scan_button.set_sensitive(false);
        imp.data_convert_button.set_sensitive(false);
        imp.data_status_row.set_subtitle(subtitle);
        self.refresh_data_accessibility_state();
    }

    /// Accept a completed scan after any visible verification dwell has elapsed.
    fn complete_data_scan(&self, plan: &format_upgrade::FormatPlan, refresh_companions: bool) {
        let imp = self.imp();
        imp.update_data_flags(|f| f.operation_inflight = false);
        imp.data_scan_button.set_sensitive(true);
        self.render_data_plan(plan, None);
        if refresh_companions {
            if let Some(diagnostics) = imp.data_groups.migration_diagnostics.get() {
                diagnostics.refresh();
            }
            if let Some(orphan_relink) = imp.data_groups.orphan_relink.get() {
                orphan_relink.refresh();
            }
        }
    }

    /// Announce the compact Data-page result row after a scan or apply attempt.
    fn announce_data_plan_status(&self, status: &str, has_failure: bool) {
        let imp = self.imp();
        let lane = if has_failure {
            accessibility::AnnouncementLane::Alert
        } else {
            accessibility::AnnouncementLane::StatusUpdate
        };
        let key = if has_failure {
            "app-data-format-failed"
        } else {
            "app-data-format-scan"
        };
        imp.data_announcement_throttler.announce_if_allowed(
            &*imp.data_status_row,
            lane,
            key,
            &format!("App data format scan complete: {status}"),
        );
    }

    /// Rebuild the bounded per-file detail list for the current Data page plan.
    fn render_data_details(
        &self,
        plan: &format_upgrade::FormatPlan,
        failure: Option<&DataPageAttemptFailure<'_>>,
    ) {
        let imp = self.imp();
        while let Some(child) = imp.data_details_list.first_child() {
            imp.data_details_list.remove(&child);
        }

        if let Some(attempt_failure) = failure {
            let row = libadwaita::ActionRow::builder()
                .title("Last Attempt Failed")
                .subtitle(attempt_failure.detail)
                .build();
            accessibility::apply_row_accessibility(
                &row,
                accessibility::RowAccessibility::new("Last app data update attempt failed")
                    .description(attempt_failure.detail),
            );
            imp.data_details_list.append(&row);

            if let Some(manifest_path) = attempt_failure.backup_manifest_path {
                let manifest_display = manifest_path.display();
                let row = libadwaita::ActionRow::builder()
                    .title("Backup Manifest")
                    .subtitle(&manifest_display)
                    .build();
                accessibility::apply_row_accessibility(
                    &row,
                    accessibility::RowAccessibility::new("Backup Manifest")
                        .description(&manifest_display),
                );
                imp.data_details_list.append(&row);
            }
        }

        if plan.is_clean() {
            let row = libadwaita::ActionRow::builder()
                .title("Current")
                .subtitle("No app data files require a format update")
                .build();
            accessibility::apply_row_accessibility(
                &row,
                accessibility::RowAccessibility::new("App data format current")
                    .description("No app data files require a format update"),
            );
            imp.data_details_list.append(&row);
            return;
        }

        let mut position = 1i32;
        let total_rows = data_details_row_count(plan, failure);
        for diagnostic in plan
            .diagnostics
            .iter()
            .take(DATA_DETAILS_MAX_ROWS_PER_GROUP)
        {
            let title = format!("Scan Warning: {}", diagnostic.directory().display());
            let subtitle = diagnostic.summary();
            let row = libadwaita::ActionRow::builder()
                .title(&title)
                .subtitle(&subtitle)
                .build();
            accessibility::apply_row_accessibility(
                &row,
                accessibility::RowAccessibility::new(&title)
                    .description(&subtitle)
                    .position(position, total_rows),
            );
            imp.data_details_list.append(&row);
            position += 1;
        }
        let omitted_diagnostics = plan
            .diagnostics
            .len()
            .saturating_sub(DATA_DETAILS_MAX_ROWS_PER_GROUP);
        if omitted_diagnostics > 0 {
            let title = format!("Scan Warnings: {omitted_diagnostics} more item(s)");
            let subtitle = "Additional directories reported scan errors";
            let row = libadwaita::ActionRow::builder()
                .title(&title)
                .subtitle(subtitle)
                .build();
            accessibility::apply_row_accessibility(
                &row,
                accessibility::RowAccessibility::new(&title)
                    .description(subtitle)
                    .position(position, total_rows),
            );
            imp.data_details_list.append(&row);
            position += 1;
        }
        for group in &plan.groups {
            for planned in group.actions.iter().take(DATA_DETAILS_MAX_ROWS_PER_GROUP) {
                let title = format!(
                    "{}: {}",
                    group.metadata_kind.label(),
                    planned.item.path.display()
                );
                let subtitle = action_summary(planned);
                let row = libadwaita::ActionRow::builder()
                    .title(&title)
                    .subtitle(&subtitle)
                    .build();
                accessibility::apply_row_accessibility(
                    &row,
                    accessibility::RowAccessibility::new(&title)
                        .description(&subtitle)
                        .position(position, total_rows),
                );
                imp.data_details_list.append(&row);
                position += 1;
            }
            let omitted = group
                .actions
                .len()
                .saturating_sub(DATA_DETAILS_MAX_ROWS_PER_GROUP);
            if omitted > 0 {
                let title = format!("{}: {} more item(s)", group.metadata_kind.label(), omitted);
                let subtitle = "Additional matching app data is included in the action";
                let row = libadwaita::ActionRow::builder()
                    .title(&title)
                    .subtitle("Additional matching app data is included in the action")
                    .build();
                accessibility::apply_row_accessibility(
                    &row,
                    accessibility::RowAccessibility::new(&title)
                        .description(subtitle)
                        .position(position, total_rows),
                );
                imp.data_details_list.append(&row);
                position += 1;
            }
        }
    }

    /// Refresh dynamic accessibility state for the Preferences Data page.
    pub(super) fn refresh_data_accessibility_state(&self) {
        let imp = self.imp();
        let status = imp
            .data_status_row
            .subtitle()
            .unwrap_or_else(|| "Checking app data formats".into());
        accessibility::set_value_text(&*imp.data_status_row, status.as_str());
        accessibility::set_busy(&*imp.data_status_row, imp.is_data_operation_inflight());
        accessibility::set_busy(&*imp.data_scan_button, imp.is_data_operation_inflight());
        accessibility::set_disabled(&*imp.data_scan_button, !imp.data_scan_button.is_sensitive());
        accessibility::set_disabled(
            &*imp.data_convert_button,
            !imp.data_convert_button.is_sensitive(),
        );
        accessibility::set_hidden(&*imp.data_convert_row, !imp.data_convert_row.is_visible());
        accessibility::set_hidden(
            &*imp.data_current_indicator,
            !imp.data_current_indicator.is_visible(),
        );
        accessibility::set_value_text(&*imp.transparency_button, &imp.transparency_label.text());
    }
}

/// Summarize a scan/apply result in the compact Data page status row.
fn data_plan_status(
    plan: &format_upgrade::FormatPlan,
    failure: Option<&DataPageAttemptFailure<'_>>,
) -> String {
    if let Some(attempt_failure) = failure {
        return format!("Data update failed: {}", attempt_failure.detail);
    }
    if plan.is_clean() {
        "Data format is current".to_string()
    } else if plan.has_future_version_blocker() {
        "Some app data was created by a newer LushText".to_string()
    } else if plan.offers_convert() {
        "Supported older app data can be updated".to_string()
    } else if plan.has_diagnostics() && !plan.has_planned_actions() {
        "App data format scan reported warnings".to_string()
    } else {
        "Some app data needs preservation or recovery".to_string()
    }
}

/// Count the rows rendered into the Data-page details list for position metadata.
fn data_details_row_count(
    plan: &format_upgrade::FormatPlan,
    failure: Option<&DataPageAttemptFailure<'_>>,
) -> i32 {
    let failure_rows = match failure {
        Some(attempt_failure) => 1 + i32::from(attempt_failure.backup_manifest_path.is_some()),
        None => 0,
    };
    if plan.is_clean() {
        return failure_rows + 1;
    }

    let diagnostic_visible = plan.diagnostics.len().min(DATA_DETAILS_MAX_ROWS_PER_GROUP);
    let diagnostic_omitted = usize::from(plan.diagnostics.len() > DATA_DETAILS_MAX_ROWS_PER_GROUP);
    let planned_rows = plan.groups.iter().fold(0usize, |count, group| {
        let visible = group.actions.len().min(DATA_DETAILS_MAX_ROWS_PER_GROUP);
        let omitted = usize::from(group.actions.len() > DATA_DETAILS_MAX_ROWS_PER_GROUP);
        count + visible + omitted
    });
    i32::try_from(diagnostic_visible + diagnostic_omitted + planned_rows)
        .unwrap_or(i32::MAX - failure_rows)
        .saturating_add(failure_rows)
}

/// Convert one planned item into the short subtitle shown in the details list.
fn action_summary(planned: &format_upgrade::FormatPlannedItem) -> String {
    match &planned.action {
        format_upgrade::FormatPlanAction::NoAction => "No action required".to_string(),
        format_upgrade::FormatPlanAction::ConvertToLatest {
            from_version,
            to_version,
        } => format!("Convert from v{from_version} to v{to_version}"),
        format_upgrade::FormatPlanAction::StartFreshOnly => {
            "No converter is available; Start Fresh preserves this data first".to_string()
        }
        format_upgrade::FormatPlanAction::ReportOnly => {
            "Recovery metadata will preserve or report this issue".to_string()
        }
    }
}
