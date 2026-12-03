// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests for LushtextPreferences dialog.

use crate::common::{ensure_gtk_init, fixture, fs_metadata, isolated_data_dir, wait_until};
use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk4::prelude::*;
use libadwaita::prelude::*;
use lushtext_services::persistence::format_upgrade::{
    FORMAT_UPGRADE_BACKUP_DIR, test_support::ConverterRegistry,
};
use lushtext_services::persistence::json_format::{
    KIND_BOOKMARK_SIDECAR, KIND_SESSION, supported_version,
};
use lushtext_ui::config::keys;
use lushtext_ui::ui::accessibility::{AnnouncementLane, test_audit::AccessibleAudit};
use lushtext_ui::ui::preferences::LushtextPreferences;
use serde_json::json;
use std::time::{Duration, Instant};

const FAST_SCAN_VISIBLE_DWELL: Duration = Duration::from_millis(900);

fn has_accessible_role(root: &impl IsA<gtk4::Widget>, role: gtk4::AccessibleRole) -> bool {
    let mut stack = vec![root.as_ref().clone()];
    while let Some(widget) = stack.pop() {
        if widget.accessible_role() == role {
            return true;
        }
        let mut child = widget.first_child();
        while let Some(current) = child {
            stack.push(current.clone());
            child = current.next_sibling();
        }
    }
    false
}

fn find_scrolled_window(root: &impl IsA<gtk4::Widget>) -> Option<gtk4::ScrolledWindow> {
    let mut stack = vec![root.as_ref().clone()];
    while let Some(widget) = stack.pop() {
        if let Ok(scroller) = widget.clone().downcast::<gtk4::ScrolledWindow>() {
            return Some(scroller);
        }
        let mut child = widget.first_child();
        while let Some(current) = child {
            stack.push(current.clone());
            child = current.next_sibling();
        }
    }
    None
}

fn list_box_child_count(list: &gtk4::ListBox) -> usize {
    let mut count = 0;
    let mut child = list.first_child();
    while let Some(current) = child {
        count += 1;
        child = current.next_sibling();
    }
    count
}

#[test]
fn test_new() {
    ensure_gtk_init();
    let _prefs = LushtextPreferences::new();
}

#[test]
fn test_default_equals_new() {
    ensure_gtk_init();
    let _prefs: LushtextPreferences = LushtextPreferences::default();
}

#[test]
fn test_preferences_controls_expose_accessibility_roles() {
    ensure_gtk_init();
    let prefs = LushtextPreferences::new();
    let imp = prefs.imp();

    assert_eq!(
        imp.style_scheme_row.accessible_role(),
        gtk4::AccessibleRole::ComboBox
    );
    assert_eq!(
        imp.workspace_sidebar_width_row.accessible_role(),
        gtk4::AccessibleRole::ComboBox
    );
    assert_eq!(
        imp.word_wrap_row.accessible_role(),
        gtk4::AccessibleRole::Switch
    );
    assert_eq!(
        imp.tab_width_row.accessible_role(),
        gtk4::AccessibleRole::Group
    );
    assert!(
        has_accessible_role(&*imp.tab_width_row, gtk4::AccessibleRole::SpinButton),
        "numeric tab width row should expose an internal spin button"
    );
    assert!(
        has_accessible_role(&*imp.font_button, gtk4::AccessibleRole::Button),
        "font chooser should expose a button role"
    );
    assert!(
        has_accessible_role(&*imp.transparency_button, gtk4::AccessibleRole::Button),
        "background opacity menu should expose a button role"
    );
    assert_eq!(
        imp.data_scan_button.accessible_role(),
        gtk4::AccessibleRole::Button
    );
    assert_eq!(
        imp.data_convert_button.accessible_role(),
        gtk4::AccessibleRole::Button
    );
    AccessibleAudit::new()
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
        ])
        .assert_on(&*imp.transparency_button);
    AccessibleAudit::new()
        .role(gtk4::AccessibleRole::List)
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
        ])
        .assert_on(&imp.data_details_list);
}

// --- GSettings binding tests ---

#[test]
fn test_word_wrap_row_bound_to_settings() {
    ensure_gtk_init();
    let prefs = LushtextPreferences::new();
    let imp = prefs.imp();

    // Schema default: word-wrap = true
    assert!(imp.word_wrap_row.is_active());
}

#[test]
fn test_show_line_numbers_row_bound_to_settings() {
    ensure_gtk_init();
    let prefs = LushtextPreferences::new();
    let imp = prefs.imp();

    // Schema default: show-line-numbers = true
    assert!(imp.show_line_numbers_row.is_active());
}

#[test]
fn test_highlight_line_row_bound_to_settings() {
    ensure_gtk_init();
    let prefs = LushtextPreferences::new();
    let imp = prefs.imp();

    assert!(imp.highlight_line_row.is_active());
}

#[test]
fn test_show_minimap_row_bound_to_settings() {
    ensure_gtk_init();
    let prefs = LushtextPreferences::new();
    let imp = prefs.imp();

    assert!(!imp.show_minimap_row.is_active());
}

#[test]
fn test_minimap_long_line_markers_row_defaults_off_and_updates_setting() {
    ensure_gtk_init();
    let settings = lushtext_ui::ui::settings_writes::shared();
    settings.reset(keys::MINIMAP_LONG_LINE_MARKERS_VISIBLE);

    let prefs = LushtextPreferences::new();
    let imp = prefs.imp();

    assert!(!settings.boolean(keys::MINIMAP_LONG_LINE_MARKERS_VISIBLE));
    assert!(!imp.minimap_long_line_markers_row.is_active());

    imp.minimap_long_line_markers_row.set_active(true);
    while glib::MainContext::default().iteration(false) {}

    assert!(settings.boolean(keys::MINIMAP_LONG_LINE_MARKERS_VISIBLE));
}

#[test]
fn test_minimap_controls_are_grouped_on_editor_page() {
    ensure_gtk_init();
    let prefs = LushtextPreferences::new();
    let imp = prefs.imp();

    assert_eq!(imp.minimap_group.title().as_str(), "Minimap");
    assert!(imp.show_minimap_row.is_ancestor(&*imp.minimap_group));
    assert!(
        imp.minimap_long_line_markers_row
            .is_ancestor(&*imp.minimap_group)
    );
}

#[test]
fn test_focus_mode_column_width_row_bound_to_settings() {
    ensure_gtk_init();
    let prefs = LushtextPreferences::new();
    let imp = prefs.imp();

    assert_eq!(imp.focus_mode_target_columns_row.value(), 80.0);
}

#[test]
fn test_focus_mode_typewriter_scrolling_defaults_off() {
    ensure_gtk_init();
    let prefs = LushtextPreferences::new();
    let imp = prefs.imp();

    assert!(!imp.focus_mode_typewriter_scrolling_row.is_active());
}

#[test]
fn test_insert_spaces_row_bound_to_settings() {
    ensure_gtk_init();
    let prefs = LushtextPreferences::new();
    let imp = prefs.imp();

    assert!(imp.insert_spaces_row.is_active());
}

#[test]
fn test_use_system_font_row_bound_to_settings() {
    ensure_gtk_init();
    let prefs = LushtextPreferences::new();
    let imp = prefs.imp();

    assert!(imp.use_system_font_row.is_active());
}

#[test]
fn test_workspace_auto_collapse_row_bound_to_settings() {
    ensure_gtk_init();
    let prefs = LushtextPreferences::new();
    let imp = prefs.imp();

    assert!(imp.workspace_auto_collapse_row.is_active());
}

#[test]
fn test_workspace_empty_folder_lookahead_cap_row_bound_to_settings() {
    ensure_gtk_init();
    let prefs = LushtextPreferences::new();
    let imp = prefs.imp();

    assert_eq!(imp.workspace_empty_folder_lookahead_cap_row.value(), 1000.0);
}

#[test]
fn test_custom_font_row_disabled_when_system_font() {
    ensure_gtk_init();
    let prefs = LushtextPreferences::new();
    let imp = prefs.imp();

    // System font is on by default → custom font row should be insensitive
    assert!(!imp.custom_font_row.is_sensitive());
}

#[test]
fn test_color_scheme_row_populated() {
    ensure_gtk_init();
    let prefs = LushtextPreferences::new();
    let imp = prefs.imp();

    // The combo row model should have been populated with available schemes
    assert!(imp.style_scheme_row.model().is_some());
}

#[test]
fn test_background_opacity_row_is_visible_with_default_percentage() {
    ensure_gtk_init();
    let settings = lushtext_ui::ui::settings_writes::shared();
    settings
        .set_double(keys::TAB_CONTENT_OPACITY, 1.0)
        .expect("reset tab-content-opacity");

    let prefs = LushtextPreferences::new();
    let imp = prefs.imp();

    assert!(imp.transparency_row.is_visible());
    assert_eq!(imp.transparency_row.title().as_str(), "Background Opacity");
    assert_eq!(
        imp.transparency_row.subtitle().as_deref(),
        Some("Lower values make editor and Markdown preview backgrounds more transparent")
    );
    assert_eq!(imp.transparency_adjustment.value(), 1.0);
    assert_eq!(imp.transparency_label.label().as_str(), "100%");
    AccessibleAudit::new()
        .properties(&[gtk4::AccessibleProperty::ValueText])
        .assert_on(&*imp.transparency_button);
}

#[test]
fn test_background_opacity_row_updates_setting_and_label() {
    ensure_gtk_init();
    let settings = lushtext_ui::ui::settings_writes::shared();
    settings
        .set_double(keys::TAB_CONTENT_OPACITY, 1.0)
        .expect("reset tab-content-opacity");

    let prefs = LushtextPreferences::new();
    let imp = prefs.imp();
    imp.transparency_adjustment.set_value(0.85);

    while glib::MainContext::default().iteration(false) {}

    assert!((settings.double(keys::TAB_CONTENT_OPACITY) - 0.85).abs() < f64::EPSILON);
    assert_eq!(imp.transparency_label.label().as_str(), " 85%");
    AccessibleAudit::new()
        .properties(&[gtk4::AccessibleProperty::ValueText])
        .assert_on(&*imp.transparency_button);
    assert_ne!(
        imp.transparency_label.label().as_str(),
        " 15%",
        "the row displays opacity, not inverted transparency"
    );
}

#[test]
fn test_background_opacity_row_restores_persisted_percentage() {
    ensure_gtk_init();
    let settings = lushtext_ui::ui::settings_writes::shared();
    settings
        .set_double(keys::TAB_CONTENT_OPACITY, 0.65)
        .expect("set tab-content-opacity");

    let prefs = LushtextPreferences::new();
    let imp = prefs.imp();

    assert!((imp.transparency_adjustment.value() - 0.65).abs() < f64::EPSILON);
    assert_eq!(imp.transparency_label.label().as_str(), " 65%");
}

#[test]
fn test_workspace_sidebar_width_row_lists_all_presets() {
    ensure_gtk_init();
    let settings = lushtext_ui::ui::settings_writes::shared();
    settings
        .set_double(keys::WORKSPACE_SIDEBAR_WIDTH_FRACTION, 0.3)
        .expect("set comfy preset");

    let prefs = LushtextPreferences::new();
    let model = prefs
        .imp()
        .workspace_sidebar_width_row
        .model()
        .and_downcast::<gtk4::StringList>()
        .expect("workspace width row should use a StringList model");

    assert_eq!(model.n_items(), 3);
    assert_eq!(model.string(0).as_deref(), Some("Small"));
    assert_eq!(model.string(1).as_deref(), Some("Comfy"));
    assert_eq!(model.string(2).as_deref(), Some("Large"));
    assert_eq!(prefs.imp().workspace_sidebar_width_row.selected(), 1);
}

#[test]
fn test_workspace_sidebar_width_row_updates_setting() {
    ensure_gtk_init();
    let settings = lushtext_ui::ui::settings_writes::shared();
    settings
        .set_double(keys::WORKSPACE_SIDEBAR_WIDTH_FRACTION, 0.3)
        .expect("set comfy preset");

    let prefs = LushtextPreferences::new();
    prefs.imp().workspace_sidebar_width_row.set_selected(2);

    while glib::MainContext::default().iteration(false) {}

    assert_eq!(settings.double(keys::WORKSPACE_SIDEBAR_WIDTH_FRACTION), 0.4);
}

#[test]
fn test_data_page_reports_current_format_hides_actions_and_shows_verified_current() {
    let _data_dir = isolated_data_dir();
    let prefs = LushtextPreferences::new();
    let imp = prefs.imp();

    wait_until(Duration::from_secs(10), || {
        !imp.is_data_operation_inflight()
            && imp.data_status_row.subtitle().as_deref() == Some("Data format is current")
    });

    assert_eq!(imp.data_status_row.title().as_str(), "Data Format");
    assert_eq!(
        imp.data_status_row.subtitle().as_deref(),
        Some("Data format is current")
    );
    assert!(imp.data_current_indicator.is_visible());
    assert!(
        !imp.data_actions_group.is_visible(),
        "current state should not leave an empty Actions group visible"
    );
    assert!(!imp.data_convert_row.is_visible());
    assert!(!imp.data_convert_button.is_sensitive());
    AccessibleAudit::new()
        .properties(&[gtk4::AccessibleProperty::ValueText])
        .assert_on(&*imp.data_status_row);
    AccessibleAudit::new()
        .states(&[gtk4::AccessibleState::Hidden])
        .assert_on(&*imp.data_convert_row);
    AccessibleAudit::new()
        .states(&[gtk4::AccessibleState::Disabled])
        .assert_on(&*imp.data_convert_button);
    assert!(
        !imp.data_announcement_throttler.should_announce_at(
            AnnouncementLane::StatusUpdate,
            "app-data-format-scan",
            Instant::now()
        ),
        "completed Data page scans should announce through the shared status-update lane"
    );
    assert!(
        imp.data_details_list.first_child().is_some(),
        "current state should still render a concise details row"
    );
}

#[test]
fn test_data_page_refresh_keeps_verifying_state_visible_for_fast_current_scan() {
    let _data_dir = isolated_data_dir();
    let prefs = LushtextPreferences::new();
    let imp = prefs.imp();

    wait_until(Duration::from_secs(10), || {
        !imp.is_data_operation_inflight()
            && imp.data_status_row.subtitle().as_deref() == Some("Data format is current")
    });

    imp.data_scan_button.emit_clicked();
    let started_at = Instant::now();

    assert!(imp.is_data_operation_inflight());
    assert_eq!(
        imp.data_status_row.subtitle().as_deref(),
        Some("Verifying app data formats")
    );
    assert!(!imp.data_scan_button.is_sensitive());
    assert!(!imp.data_convert_button.is_sensitive());
    assert!(!imp.data_current_indicator.is_visible());
    AccessibleAudit::new()
        .states(&[gtk4::AccessibleState::Busy])
        .assert_on(&*imp.data_status_row);
    AccessibleAudit::new()
        .states(&[gtk4::AccessibleState::Busy, gtk4::AccessibleState::Disabled])
        .assert_on(&*imp.data_scan_button);

    while started_at.elapsed() < FAST_SCAN_VISIBLE_DWELL {
        glib::MainContext::default().iteration(false);
        assert!(
            imp.is_data_operation_inflight(),
            "fast current scan should stay visibly verifying for a perceptible dwell"
        );
        assert_eq!(
            imp.data_status_row.subtitle().as_deref(),
            Some("Verifying app data formats")
        );
        assert!(!imp.data_scan_button.is_sensitive());
        assert!(!imp.data_current_indicator.is_visible());
    }

    wait_until(Duration::from_secs(10), || {
        !imp.is_data_operation_inflight()
            && imp.data_status_row.subtitle().as_deref() == Some("Data format is current")
    });

    assert!(imp.data_scan_button.is_sensitive());
    assert!(imp.data_current_indicator.is_visible());
    assert!(!imp.data_actions_group.is_visible());
    AccessibleAudit::new()
        .states(&[gtk4::AccessibleState::Hidden])
        .assert_on(&*imp.data_convert_row);
}

#[test]
fn test_data_page_does_not_offer_convert_for_future_version() {
    let data_dir = isolated_data_dir();
    let future_session = json!({
        "kind": KIND_SESSION,
        "version": 2,
        "data": { "tabs": [], "active_tab_index": null }
    });
    fixture::write_text(
        &data_dir.path().join("session.json"),
        &serde_json::to_string_pretty(&future_session).expect("future session JSON"),
    );

    let prefs = LushtextPreferences::new();
    let imp = prefs.imp();

    wait_until(Duration::from_secs(10), || {
        !imp.is_data_operation_inflight()
            && imp
                .data_status_row
                .subtitle()
                .is_some_and(|subtitle| subtitle.contains("created by a newer LushText"))
    });

    assert_eq!(
        imp.data_status_row.subtitle().as_deref(),
        Some("Some app data was created by a newer LushText")
    );
    assert!(
        !imp.data_convert_row.is_visible(),
        "newer/future metadata must not be presented as convertible"
    );
    assert!(!imp.data_actions_group.is_visible());
    assert!(!imp.data_convert_button.is_sensitive());
    assert!(!imp.data_current_indicator.is_visible());
    assert!(
        !imp.data_last_scan_offers_convert(),
        "future metadata must not arm the Convert action"
    );
}

#[test]
fn test_data_page_keeps_many_awkward_items_in_bounded_details_scroller() {
    let data_dir = isolated_data_dir();
    let bookmarks_dir = data_dir.path().join("bookmarks");
    fixture::create_dir_all(&bookmarks_dir);
    for index in 0..16 {
        let path = bookmarks_dir.join(format!(
            "{index:02}-very-long-bookmark-sidecar-name-that-should-not-expand-the-dialog.json"
        ));
        fixture::write_text(
            &path,
            &serde_json::to_string_pretty(&json!({
                "kind": KIND_BOOKMARK_SIDECAR,
                "version": supported_version(KIND_BOOKMARK_SIDECAR).unwrap_or(1) + 1,
                "data": { "bookmarks": [] }
            }))
            .expect("future bookmark sidecar JSON"),
        );
    }

    let prefs = LushtextPreferences::new();
    let imp = prefs.imp();

    wait_until(Duration::from_secs(10), || {
        !imp.is_data_operation_inflight()
            && imp
                .data_status_row
                .subtitle()
                .is_some_and(|subtitle| subtitle.contains("created by a newer LushText"))
    });

    let scroller = find_scrolled_window(&*imp.data_details_group).expect("data details scroller");
    assert_eq!(scroller.hscrollbar_policy(), gtk4::PolicyType::Never);
    assert_eq!(scroller.max_content_height(), 240);
    assert!(list_box_child_count(&imp.data_details_list) >= 16);
    assert!(!imp.data_actions_group.is_visible());
    assert!(!imp.data_convert_row.is_visible());
}

#[test]
fn test_data_page_shows_convert_only_for_registered_supported_legacy_plan() {
    let data_dir = isolated_data_dir();
    let session_path = data_dir.path().join("session.json");
    fixture::write_text(
        &session_path,
        &serde_json::to_string_pretty(&json!({
            "kind": KIND_SESSION,
            "version": 0,
            "data": { "tabs": [], "active_tab_index": null }
        }))
        .expect("legacy session JSON"),
    );
    let session_version = supported_version(KIND_SESSION).unwrap_or(1);
    let registry =
        ConverterRegistry::production().with_converter(KIND_SESSION, 0, session_version, |_| {
            let session_version = supported_version(KIND_SESSION).unwrap_or(1);
            Ok(serde_json::to_vec(&json!({
                "kind": KIND_SESSION,
                "version": session_version,
                "data": { "tabs": [], "active_tab_index": null }
            }))
            .expect("converted session JSON"))
        });
    let _registry_override = ConverterRegistry::override_production_for_test(registry);

    let prefs = LushtextPreferences::new();
    let imp = prefs.imp();

    wait_until(Duration::from_secs(10), || {
        !imp.is_data_operation_inflight() && imp.data_convert_row.is_visible()
    });

    assert!(imp.data_actions_group.is_visible());
    assert!(imp.data_convert_button.is_sensitive());
    assert_eq!(imp.data_convert_button.label().as_deref(), Some("Convert"));
    assert!(!imp.data_current_indicator.is_visible());

    imp.data_convert_button.emit_clicked();
    wait_until(Duration::from_secs(10), || {
        !imp.is_data_operation_inflight()
            && imp.data_status_row.subtitle().as_deref() == Some("Data format is current")
    });

    assert!(imp.data_current_indicator.is_visible());
    assert!(!imp.data_actions_group.is_visible());
    assert!(!imp.data_convert_row.is_visible());
    let value: serde_json::Value =
        serde_json::from_str(&fixture::read_text(&session_path)).expect("converted session");
    assert_eq!(
        value.get("version").and_then(serde_json::Value::as_u64),
        Some(u64::from(session_version))
    );
}

#[test]
fn test_data_page_keeps_failed_convert_retryable() {
    let data_dir = isolated_data_dir();
    let session_path = data_dir.path().join("session.json");
    fixture::write_text(
        &session_path,
        &serde_json::to_string_pretty(&json!({
            "kind": KIND_SESSION,
            "version": 0,
            "data": { "tabs": [], "active_tab_index": null }
        }))
        .expect("legacy session JSON"),
    );
    let registry = ConverterRegistry::production().with_converter(
        KIND_SESSION,
        0,
        supported_version(KIND_SESSION).unwrap_or(1),
        |_| Err(std::io::Error::other("synthetic conversion failure").into()),
    );
    let _registry_override = ConverterRegistry::override_production_for_test(registry);

    let prefs = LushtextPreferences::new();
    let imp = prefs.imp();
    wait_until(Duration::from_secs(10), || {
        !imp.is_data_operation_inflight() && imp.data_convert_row.is_visible()
    });

    imp.data_convert_button.emit_clicked();
    wait_until(Duration::from_secs(10), || {
        !imp.is_data_operation_inflight()
            && imp.data_convert_button.label().as_deref() == Some("Retry")
    });

    assert!(imp.data_actions_group.is_visible());
    assert!(imp.data_convert_row.is_visible());
    assert!(imp.data_convert_button.is_sensitive());
    assert!(!imp.data_current_indicator.is_visible());
    assert!(
        imp.data_status_row
            .subtitle()
            .is_some_and(|subtitle| subtitle.contains("Data update failed")),
        "retry state should keep failure detail visible"
    );
    let value: serde_json::Value =
        serde_json::from_str(&fixture::read_text(&session_path)).expect("retryable session");
    assert_eq!(
        value.get("version").and_then(serde_json::Value::as_u64),
        Some(0)
    );
    assert!(
        fs_metadata::exists(&data_dir.path().join(FORMAT_UPGRADE_BACKUP_DIR)),
        "failed convert should still leave backup evidence before retry"
    );
}

/// The per-draft rows the Preserved Drafts list shows, in order.
fn set_aside_rows(prefs: &LushtextPreferences) -> Vec<libadwaita::ActionRow> {
    let mut rows = Vec::new();
    let mut child = prefs.imp().data_set_aside_list.first_child();
    while let Some(current) = child {
        child = current.next_sibling();
        if let Ok(row) = current.downcast::<libadwaita::ActionRow>() {
            rows.push(row);
        }
    }
    rows
}

/// The fingerprint the group listed for the body at `path`.
fn listed_fingerprint(
    prefs: &LushtextPreferences,
    path: &std::path::Path,
) -> lushtext_services::persistence::draft_service::set_aside_retention::SetAsideFingerprint {
    prefs
        .imp()
        .data_set_aside_listing
        .borrow()
        .as_ref()
        .and_then(|listing| {
            listing
                .drafts
                .iter()
                .find(|draft| draft.body.path == path)
                .map(|draft| draft.body.fingerprint.clone())
        })
        .expect("the body is listed")
}

fn seed_set_aside(data_dir: &std::path::Path, name: &str, body: &str) -> std::path::PathBuf {
    let area = lushtext_services::persistence::draft_service::set_aside_dir(data_dir);
    fixture::create_dir_all(&area);
    let path = area.join(name);
    fixture::write_text(&path, body);
    path
}

#[test]
fn test_data_page_hides_preserved_drafts_when_none_are_set_aside() {
    let _data_dir = isolated_data_dir();
    let prefs = LushtextPreferences::new();
    let imp = prefs.imp();
    wait_until(Duration::from_secs(10), || {
        !imp.is_data_operation_inflight()
    });
    // Let the set-aside listing land too.
    crate::common::flush_after_delay(Duration::from_millis(200));
    assert!(
        !imp.data_set_aside_group.is_visible(),
        "an empty set-aside area must not leave an empty Preserved Drafts group"
    );
    assert!(set_aside_rows(&prefs).is_empty());
}

#[test]
fn test_data_page_lists_preserved_drafts_newest_first_and_deletes_one() {
    let data_dir = isolated_data_dir();
    let older = seed_set_aside(
        data_dir.path(),
        "abcdef0123456789.1700000000.draft",
        "older",
    );
    let newer = seed_set_aside(
        data_dir.path(),
        "untitled-00000000000000aa.1700000100.draft",
        "newer",
    );
    let prefs = LushtextPreferences::new();
    let imp = prefs.imp();
    wait_until(Duration::from_secs(10), || {
        set_aside_rows(&prefs).len() == 2
    });

    assert!(imp.data_set_aside_group.is_visible());
    assert_eq!(
        set_aside_summary(&prefs).map(|(title, _)| title).as_deref(),
        Some("2 preserved drafts")
    );
    let titles: Vec<String> = set_aside_rows(&prefs)
        .iter()
        .map(|row| row.title().to_string())
        .collect();
    assert_eq!(titles, vec!["Untitled document", "Unknown file"]);
    for row in &set_aside_rows(&prefs) {
        let subtitle = row.subtitle().map_or_default(|text| text.to_string());
        assert!(
            subtitle.starts_with("Kept "),
            "row subtitle names when: {subtitle}"
        );
        AccessibleAudit::new()
            .properties(&[gtk4::AccessibleProperty::Label])
            .assert_on(row);
    }

    prefs.delete_set_aside_draft(listed_fingerprint(&prefs, &older));
    wait_until(Duration::from_secs(10), || {
        set_aside_rows(&prefs).len() == 1
    });
    assert!(
        !fs_metadata::exists(&older),
        "the confirmed delete removes the body"
    );
    assert!(fs_metadata::exists(&newer));

    assert_eq!(
        set_aside_summary(&prefs).map(|(title, _)| title).as_deref(),
        Some("1 preserved draft")
    );
    prefs.delete_set_aside_draft(listed_fingerprint(&prefs, &newer));
    wait_until(Duration::from_secs(10), || {
        !imp.data_set_aside_group.is_visible()
    });
    assert!(set_aside_rows(&prefs).is_empty());
}

#[test]
fn test_data_page_opens_a_preserved_draft_in_a_new_untitled_tab_and_keeps_it() {
    let data_dir = isolated_data_dir();
    let kept = seed_set_aside(
        data_dir.path(),
        "abcdef0123456789.1700000200.draft",
        "preserved unsaved edits\n",
    );
    let window = crate::common::test_window();
    crate::common::present_window(&window);
    let prefs = LushtextPreferences::new();
    prefs.present(Some(&window));
    let pages_before = window.imp().tab_view.n_pages();

    prefs.open_set_aside_draft(&kept);

    let text_of_last_tab = || {
        let pages = window.imp().tab_view.n_pages();
        (pages > pages_before).then(|| {
            let child = window.imp().tab_view.nth_page(pages - 1).child();
            let editor = child
                .downcast_ref::<lushtext_ui::ui::editor_page::LushtextEditorPage>()
                .expect("an editor page")
                .clone();
            let buffer = editor.buffer();
            let (start, end) = buffer.bounds();
            (
                buffer.text(&start, &end, false).to_string(),
                buffer.is_modified(),
            )
        })
    };
    wait_until(Duration::from_secs(10), || {
        text_of_last_tab().is_some_and(|(text, _)| text == "preserved unsaved edits\n")
    });
    let (_, modified) = text_of_last_tab().expect("the new tab");
    assert!(
        modified,
        "the opened draft is unsaved work autosave must protect"
    );
    assert!(
        fs_metadata::exists(&kept),
        "opening keeps the set-aside copy"
    );

    // Modified is not enough: autosave only writes draft-dirty tabs, and the
    // bounded install suspends the buffer handlers that would mark it. The
    // user may delete the set-aside copy right after opening it, so the new
    // tab must reach its own draft without waiting for a keystroke.
    let pages = window.imp().tab_view.n_pages();
    let child = window.imp().tab_view.nth_page(pages - 1).child();
    let editor = child
        .downcast_ref::<lushtext_ui::ui::editor_page::LushtextEditorPage>()
        .expect("an editor page")
        .clone();
    assert!(
        editor.draft_dirty(),
        "the opened draft must be offered to autosave"
    );
    // GTK set the modified flag on the install's first insert, while the
    // handler that draws the bullet was suspended (`restore-main-ci` D1).
    let title = window.imp().tab_view.nth_page(pages - 1).title();
    assert!(
        title.starts_with("• "),
        "the opened draft's tab shows it is modified: {title:?}"
    );
    let draft_id = editor.draft_id().expect("the new tab has a draft id");
    window.autosave_tick_for_test();
    wait_until(Duration::from_secs(10), || {
        lushtext_services::persistence::draft_service::read_draft(data_dir.path(), &draft_id)
            .ok()
            .flatten()
            .as_deref()
            == Some("preserved unsaved edits\n")
    });
    drop(window);
}

/// Seed `count` one-byte set-aside bodies with stamps `1..=count`.
fn seed_set_aside_bodies(data_dir: &std::path::Path, count: u64) {
    for stamp in 1..=count {
        seed_set_aside(data_dir, &format!("abcdef0123456789.{stamp}.draft"), "x");
    }
}

fn set_aside_summary(prefs: &LushtextPreferences) -> Option<(String, String)> {
    let imp = prefs.imp();
    imp.data_set_aside_listing.borrow().as_ref().map(|_| {
        let row = &imp.data_set_aside_summary;
        (
            row.title().to_string(),
            row.subtitle().map_or_default(|text| text.to_string()),
        )
    })
}

fn set_aside_names(data_dir: &std::path::Path) -> Vec<String> {
    let mut names = fixture::entry_names(
        &lushtext_services::persistence::draft_service::set_aside_dir(data_dir),
    );
    names.sort();
    names
}

#[test]
fn test_data_page_summarizes_preserved_drafts_over_the_soft_bound() {
    let data_dir = isolated_data_dir();
    seed_set_aside_bodies(data_dir.path(), 129);
    let prefs = LushtextPreferences::new();
    let imp = prefs.imp();
    wait_until(Duration::from_secs(10), || {
        set_aside_rows(&prefs).len() == 129
    });

    let (title, subtitle) = set_aside_summary(&prefs).expect("a summary row");
    assert_eq!(title, "129 preserved drafts");
    assert!(
        subtitle.contains("over the suggested limit"),
        "over the bound: {subtitle}"
    );
    assert!(
        !subtitle.contains("showing"),
        "every body is listed: {subtitle}"
    );
    let delete_all = imp.data_set_aside_delete_all.clone();
    assert_eq!(delete_all.title().as_str(), "Delete All Preserved Drafts…");
    AccessibleAudit::new()
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
        ])
        .assert_on(&delete_all);
    let summary = imp.data_set_aside_summary.clone();
    AccessibleAudit::new()
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
        ])
        .assert_on(&summary);
    assert_eq!(
        set_aside_names(data_dir.path()).len(),
        129,
        "nothing deleted"
    );
}

#[test]
fn test_data_page_states_when_only_the_newest_preserved_drafts_are_listed() {
    let data_dir = isolated_data_dir();
    seed_set_aside_bodies(data_dir.path(), 300);
    // A narrow, short window: the dense list must scroll inside its own
    // bounded region while the summary and bulk action stay usable.
    let window = crate::common::test_window();
    window.set_default_size(360, 560);
    crate::common::present_window(&window);
    let prefs = LushtextPreferences::new();
    prefs.show_preserved_drafts();
    prefs.present(Some(&window));
    let imp = prefs.imp();
    wait_until(Duration::from_secs(10), || {
        set_aside_rows(&prefs).len() == 256
    });
    crate::common::flush_after_delay(Duration::from_millis(100));
    let list_scroller = imp
        .data_set_aside_list
        .parent()
        .and_then(|viewport| viewport.parent())
        .and_downcast::<gtk4::ScrolledWindow>()
        .expect("the list sits in its own scroller");
    assert!(
        list_scroller.height() <= 320,
        "the dense list is bounded, got {}",
        list_scroller.height()
    );
    assert!(imp.data_set_aside_summary.width() > 0 && imp.data_set_aside_delete_all.width() > 0);
    assert!(
        imp.data_set_aside_delete_all.width() <= prefs.width(),
        "the bulk action fits the narrow dialog"
    );

    let (title, subtitle) = set_aside_summary(&prefs).expect("a summary row");
    assert_eq!(title, "300 preserved drafts");
    assert!(
        subtitle.contains("showing the newest 256 of 300"),
        "truncation is stated: {subtitle}"
    );
    let newest = set_aside_rows(&prefs)[0]
        .subtitle()
        .map_or_default(|text| text.to_string());
    assert!(newest.starts_with("Kept "), "{newest}");
    let stamps = imp.data_set_aside_listing.borrow().as_ref().map(|listing| {
        (
            listing.drafts[0].body.stamp_secs,
            listing.drafts[255].body.stamp_secs,
        )
    });
    assert_eq!(
        stamps,
        Some((
            lushtext_model::values::UnixSecs::new(300),
            lushtext_model::values::UnixSecs::new(45),
        )),
        "the newest 256, newest first"
    );
    prefs.close();
    drop(window);
}

#[test]
fn test_delete_all_preserved_drafts_states_count_and_size_and_cancel_deletes_nothing() {
    let data_dir = isolated_data_dir();
    seed_set_aside(data_dir.path(), "aaaa000000000001.1.draft", "one");
    seed_set_aside(data_dir.path(), "aaaa000000000002.2.draft", "two");
    seed_set_aside(data_dir.path(), "aaaa000000000003.3.draft", "three");
    let window = crate::common::test_window();
    crate::common::present_window(&window);
    let prefs = LushtextPreferences::new();
    prefs.present(Some(&window));
    wait_until(Duration::from_secs(10), || {
        set_aside_rows(&prefs).len() == 3
    });

    let dialog = prefs
        .confirm_delete_all_set_aside_drafts()
        .expect("a confirmation");
    let body = dialog.body().to_string();
    let size = glib::format_size(11).to_string();
    assert!(
        body.contains(&format!("3 preserved drafts ({size})")),
        "exact count and size: {body}"
    );
    assert_eq!(dialog.default_response().as_deref(), Some("cancel"));
    assert_eq!(dialog.close_response().as_str(), "cancel");
    assert_eq!(
        dialog.response_appearance("delete"),
        libadwaita::ResponseAppearance::Destructive
    );

    dialog.emit_by_name::<()>("response", &[&"cancel"]);
    crate::common::flush_after_delay(Duration::from_millis(200));

    assert_eq!(
        set_aside_names(data_dir.path()).len(),
        3,
        "cancel deletes nothing"
    );
    assert_eq!(set_aside_rows(&prefs).len(), 3);
    drop(window);
}

#[test]
fn test_delete_all_preserved_drafts_removes_exactly_the_confirmed_set() {
    let data_dir = isolated_data_dir();
    seed_set_aside(data_dir.path(), "aaaa000000000001.1.draft", "one");
    seed_set_aside(data_dir.path(), "aaaa000000000002.2.draft", "two");
    seed_set_aside(data_dir.path(), "aaaa000000000003.3.draft", "three");
    let window = crate::common::test_window();
    crate::common::present_window(&window);
    let prefs = LushtextPreferences::new();
    prefs.present(Some(&window));
    wait_until(Duration::from_secs(10), || {
        set_aside_rows(&prefs).len() == 3
    });
    let dialog = prefs
        .confirm_delete_all_set_aside_drafts()
        .expect("a confirmation");

    // While the dialog is open: a new body is set aside, and one listed body
    // is replaced by different content under its name.
    seed_set_aside(data_dir.path(), "aaaa000000000004.4.draft", "four");
    let changed = lushtext_services::persistence::draft_service::set_aside_dir(data_dir.path())
        .join("aaaa000000000002.2.draft");
    fixture::remove_file(&changed);
    fixture::write_text(&changed, "two, rewritten after the confirmation");

    dialog.emit_by_name::<()>("response", &[&"delete"]);
    wait_until(Duration::from_secs(10), || {
        set_aside_rows(&prefs).len() == 2
    });

    assert_eq!(
        set_aside_names(data_dir.path()),
        vec!["aaaa000000000002.2.draft", "aaaa000000000004.4.draft"],
        "only the confirmed, unchanged bodies went"
    );
    fixture::assert_text(&changed, "two, rewritten after the confirmation");
    drop(window);
}

/// Every file under `root`, with its size, so a notice or action that wrote
/// anything would show up.
fn app_data_files(root: &std::path::Path) -> Vec<(std::path::PathBuf, u64)> {
    let mut files = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for name in fixture::entry_names(&dir) {
            let path = dir.join(&name);
            match fs_metadata::path_status(&path) {
                Ok(status) if status.is_directory() => pending.push(path),
                Ok(_) => {
                    let size = fs_metadata::file_facts(&path).map_or(0, |facts| facts.byte_size);
                    files.push((path, size));
                }
                Err(_) => {}
            }
        }
    }
    files.sort();
    files
}

#[test]
fn test_preserved_drafts_over_the_bound_notify_once_and_the_review_action_opens_them() {
    use lushtext_services::persistence::draft_service;
    let data_dir = isolated_data_dir();
    seed_set_aside_bodies(data_dir.path(), 129);
    let window = crate::common::test_window();
    crate::common::present_window(&window);
    let app = window
        .application()
        .and_downcast::<lushtext_ui::app::LushtextApplication>()
        .expect("a LushText application");

    window.load_session_and_drafts();
    wait_until(Duration::from_secs(10), || {
        app.set_aside_review_state().notices_published == 1
    });
    let message = window
        .imp()
        .status_bar
        .imp()
        .message_label
        .label()
        .to_string();
    assert!(
        message.starts_with("LushText is keeping 129 preserved drafts (")
            && message.ends_with("Review them with Review Preserved Drafts."),
        "the notice names the count, the size, and the action: {message}"
    );
    assert_eq!(
        set_aside_names(data_dir.path()).len(),
        129,
        "nothing deleted"
    );

    // A later placement without material growth publishes nothing more.
    let kept_id = lushtext_model::values::DraftId::from("untitled-00000000000000bb");
    draft_service::fixture::write_body(data_dir.path(), &kept_id, "kept").expect("draft body");
    draft_service::set_aside::keep_copy(
        data_dir.path(),
        &kept_id,
        lushtext_model::values::UnixSecs::new(7),
    )
    .expect("placement");
    window.autosave_tick_for_test();
    wait_until(Duration::from_secs(10), || {
        let state = app.set_aside_review_state();
        !state.evaluation_inflight()
            && state.placements_seen == draft_service::set_aside::placements()
    });
    assert_eq!(app.set_aside_review_state().notices_published, 1);

    let before = app_data_files(data_dir.path());
    app.activate_action("review-preserved-drafts", None);
    let prefs = window
        .visible_dialog()
        .and_downcast::<LushtextPreferences>()
        .expect("Preferences presented");
    assert_eq!(prefs.visible_page_name().as_deref(), Some("data"));
    let imp = prefs.imp();
    wait_until(Duration::from_secs(10), || {
        set_aside_rows(&prefs).len() == 130
    });
    assert!(imp.data_set_aside_group.property::<bool>("visible"));
    assert!(
        !imp.is_data_set_aside_focus_pending(),
        "the summary row took focus once the listing landed"
    );
    assert!(app.set_aside_review_state().reviewed);

    // After the review, even material growth publishes no further notice.
    seed_set_aside_bodies_from(data_dir.path(), 200, 100);
    draft_service::set_aside::keep_copy(
        data_dir.path(),
        &kept_id,
        lushtext_model::values::UnixSecs::new(8),
    )
    .expect("placement");
    window.autosave_tick_for_test();
    crate::common::flush_after_delay(Duration::from_millis(300));
    assert_eq!(app.set_aside_review_state().notices_published, 1);
    let after_review: Vec<_> = app_data_files(data_dir.path())
        .into_iter()
        .filter(|(path, _)| !path.to_string_lossy().contains("/set-aside/"))
        .collect();
    let before_review: Vec<_> = before
        .into_iter()
        .filter(|(path, _)| !path.to_string_lossy().contains("/set-aside/"))
        .collect();
    assert_eq!(
        after_review, before_review,
        "neither the notice nor the review action writes app data"
    );
    prefs.close();
    drop(window);
}

/// Seed `count` more one-byte bodies with stamps starting at `first`.
fn seed_set_aside_bodies_from(data_dir: &std::path::Path, first: u64, count: u64) {
    for stamp in first..first + count {
        seed_set_aside(data_dir, &format!("bcdef0123456789a.{stamp}.draft"), "x");
    }
}

fn find_button_by_widget_name(
    root: &impl IsA<gtk4::Widget>,
    target_name: &str,
) -> Option<gtk4::Button> {
    let mut stack = vec![root.as_ref().clone()];
    while let Some(widget) = stack.pop() {
        if widget.widget_name() == target_name
            && let Ok(button) = widget.clone().downcast::<gtk4::Button>()
        {
            return Some(button);
        }
        let mut child = widget.first_child();
        while let Some(current) = child {
            stack.push(current.clone());
            child = current.next_sibling();
        }
    }
    None
}

#[test]
fn test_migration_diagnostics_group_surfaces_exhausted_and_needs_attention_with_retry_and_dismiss()
{
    ensure_gtk_init();
    let data_dir = isolated_data_dir();
    let workspace = data_dir.path().join("ws");
    fixture::create_dir_all(&workspace);

    // Seed an Exhausted bookmark migration entry.
    let old_file = workspace.join("exhausted_a.txt");
    let new_file = workspace.join("exhausted_b.txt");
    fixture::write_text(&old_file, "alpha");
    lushtext_services::notes::bookmark_service::save_for_path(
        data_dir.path(),
        &old_file,
        &[lushtext_model::persistence::bookmark::BookmarkRecord::new(
            lushtext_model::values::LineIndex::new(2),
            Some("bm".to_string()),
        )],
    )
    .expect("seed bookmark");
    fixture::rename(&old_file, &new_file);

    let exhausted_gen = lushtext_services::persistence::migration_ledger::record_pending(
        data_dir.path(),
        &old_file,
        &new_file,
        &[lushtext_model::persistence::migration_ledger::MigrationKind::Bookmarks],
    )
    .expect("record exhausted entry");

    for _ in 0..lushtext_services::persistence::migration_ledger::MAX_MIGRATION_ATTEMPTS {
        lushtext_services::persistence::migration_ledger::mark_kind_failed(
            data_dir.path(),
            exhausted_gen,
            lushtext_model::persistence::migration_ledger::MigrationKind::Bookmarks,
            &"injected persistent failure",
        )
        .expect("fail attempt");
    }

    // Seed an ambiguous PreRename -> NeedsAttention entry.
    let ambig_old = workspace.join("ambig_a.txt");
    let ambig_new = workspace.join("ambig_b.txt");
    fixture::write_text(&ambig_old, "a");
    fixture::write_text(&ambig_new, "b");
    let ambig_gen = lushtext_services::persistence::migration_ledger::begin_pre_rename(
        data_dir.path(),
        &ambig_old,
        &ambig_new,
        None,
        &[lushtext_model::persistence::migration_ledger::MigrationKind::Bookmarks],
    )
    .expect("begin ambiguous entry");
    let _ = lushtext_services::persistence::migration_ledger::reconcile_pending(data_dir.path())
        .expect("reconcile marks needs attention");

    let prefs = LushtextPreferences::new();
    let group = prefs
        .mount_migration_diagnostics()
        .expect("mount migration diagnostics onto Data page");

    let retry_name = format!("migration-retry-{}", exhausted_gen.get());
    let dismiss_name = format!("migration-dismiss-{}", ambig_gen.get());
    wait_until(Duration::from_secs(5), || {
        group.widget().is_visible()
            && find_button_by_widget_name(group.widget(), &retry_name).is_some()
            && find_button_by_widget_name(group.widget(), &dismiss_name).is_some()
    });

    // Dismiss the NeedsAttention row.
    find_button_by_widget_name(group.widget(), &dismiss_name)
        .expect("dismiss button")
        .emit_clicked();
    wait_until(Duration::from_secs(5), || {
        find_button_by_widget_name(group.widget(), &dismiss_name).is_none()
            && find_button_by_widget_name(group.widget(), &retry_name).is_some()
    });

    // Retry the Exhausted row -> moves bookmark to `new_file` and hides the empty group.
    find_button_by_widget_name(group.widget(), &retry_name)
        .expect("retry button")
        .emit_clicked();
    wait_until(Duration::from_secs(5), || {
        !group.widget().is_visible()
            && lushtext_services::persistence::migration_ledger::list_actionable_entries(
                data_dir.path(),
            )
            .expect("list actionable")
            .is_empty()
    });

    let moved =
        lushtext_services::notes::bookmark_service::load_for_path(data_dir.path(), &new_file)
            .expect("load moved bookmark");
    assert_eq!(moved.bookmarks.len(), 1);
}

fn find_button_by_label_in(root: &impl IsA<gtk4::Widget>, target: &str) -> Option<gtk4::Button> {
    let mut stack = vec![root.as_ref().clone()];
    while let Some(widget) = stack.pop() {
        if let Ok(button) = widget.clone().downcast::<gtk4::Button>()
            && button.label().as_deref() == Some(target)
        {
            return Some(button);
        }
        let mut child = widget.first_child();
        while let Some(current) = child {
            stack.push(current.clone());
            child = current.next_sibling();
        }
    }
    None
}

#[test]
fn test_orphan_relink_group_stays_hidden_when_empty() {
    let _data_dir = isolated_data_dir();
    let prefs = LushtextPreferences::new();
    let group = prefs
        .mount_orphan_relink()
        .expect("mount orphan relink onto Data page");
    wait_until(Duration::from_secs(5), || group.scan_completed());
    assert!(
        !group.widget().is_visible(),
        "empty orphan relink group should remain hidden"
    );
    assert!(group.items().is_empty());
}

#[test]
fn test_orphan_relink_advisory_match_never_auto_applies_and_relinks_on_confirm() {
    let data_dir = isolated_data_dir();
    let ws_root = tempfile::tempdir().expect("ws root");
    let missing_file = ws_root.path().join("old-location.txt");
    let relocated_file = ws_root.path().join("new-location.txt");
    fixture::write_text(&missing_file, "preserved history payload\n");

    let mut workspaces = lushtext_model::workspace::WorkspacesFile::default();
    workspaces
        .workspaces
        .push(lushtext_model::workspace::WorkspaceConfig::with_one_folder(
            lushtext_model::workspace::WorkspaceId::new("ws-orphan-prefs"),
            "OrphanPrefs",
            ws_root.path().to_path_buf(),
        ));
    lushtext_services::workspace::workspace_manager::save(data_dir.path(), &workspaces)
        .expect("save workspaces.json");

    lushtext_services::persistence::local_history_service::capture_snapshot_for_path(
        data_dir.path(),
        &missing_file,
        "preserved history payload\n",
        lushtext_model::persistence::local_history::LocalHistorySnapshotOrigin::Save,
        lushtext_services::persistence::local_history_service::LocalHistoryCapturePolicy::PreserveDuplicate,
    )
    .expect("capture snapshot");
    let orphan_id =
        lushtext_services::persistence::local_history_service::resolve_document_identity(
            &missing_file,
        )
        .expect("orphan identity")
        .sidecar_id;
    fixture::remove_file(&missing_file);
    fixture::write_text(&relocated_file, "preserved history payload\n");

    let host_window = crate::common::test_window();
    crate::common::present_window(&host_window);
    let prefs = LushtextPreferences::new();
    prefs.present(Some(&host_window));
    wait_until(Duration::from_secs(5), || {
        host_window.visible_dialog().is_some()
    });
    let group = prefs
        .mount_orphan_relink()
        .expect("mount orphan relink onto Data page");
    let relink_name = format!("orphan-relink-{}", orphan_id.as_str());
    wait_until(Duration::from_secs(5), || {
        group.scan_completed()
            && group.widget().is_visible()
            && find_button_by_widget_name(group.widget(), &relink_name).is_some()
    });

    AccessibleAudit::new()
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
        ])
        .assert_on(group.widget());
    let relink_btn =
        find_button_by_widget_name(group.widget(), &relink_name).expect("relink button");
    AccessibleAudit::new()
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
        ])
        .assert_on(&relink_btn);

    relink_btn.emit_clicked();
    wait_until(Duration::from_secs(5), || {
        host_window
            .visible_dialog()
            .and_then(|d| d.downcast::<libadwaita::AlertDialog>().ok())
            .is_some()
    });

    // Advisory suggestion dialog must NOT have modified disk yet.
    assert!(
        lushtext_services::persistence::local_history_service::list_snapshots_for_path(
            data_dir.path(),
            &relocated_file
        )
        .expect("list target snapshots")
        .is_empty(),
        "advisory suggestion must never auto-relink before explicit confirmation"
    );

    let alert = host_window
        .visible_dialog()
        .and_downcast::<libadwaita::AlertDialog>()
        .expect("advisory confirmation alert dialog");
    find_button_by_label_in(&alert, "Relink to Suggested")
        .expect("Relink to Suggested button")
        .emit_clicked();

    wait_until(Duration::from_secs(5), || {
        !group.widget().is_visible() && group.items().is_empty()
    });
    assert_eq!(
        lushtext_services::persistence::local_history_service::list_snapshots_for_path(
            data_dir.path(),
            &relocated_file
        )
        .expect("list snapshots after confirm")
        .len(),
        1
    );
}

#[test]
fn test_orphan_relink_delete_requires_confirmation_and_removes_sidecar() {
    let data_dir = isolated_data_dir();
    let ws_root = tempfile::tempdir().expect("ws root");
    let gone_file = ws_root.path().join("gone-bookmark.txt");
    fixture::write_text(&gone_file, "line 1\n");
    lushtext_services::notes::bookmark_service::save_for_path(
        data_dir.path(),
        &gone_file,
        &[lushtext_model::persistence::bookmark::BookmarkRecord::new(
            lushtext_model::values::LineIndex::new(0),
            Some("Anchor".to_string()),
        )],
    )
    .expect("save bookmark");
    let sidecar_id =
        lushtext_services::notes::bookmark_service::resolve_document_identity(&gone_file)
            .expect("bookmark identity")
            .sidecar_id;
    fixture::remove_file(&gone_file);

    let host_window = crate::common::test_window();
    crate::common::present_window(&host_window);
    let prefs = LushtextPreferences::new();
    prefs.present(Some(&host_window));
    wait_until(Duration::from_secs(5), || {
        host_window.visible_dialog().is_some()
    });
    let group = prefs
        .mount_orphan_relink()
        .expect("mount orphan relink onto Data page");
    let delete_name = format!("orphan-delete-{}", sidecar_id.as_str());
    wait_until(Duration::from_secs(5), || {
        group.scan_completed()
            && group.widget().is_visible()
            && find_button_by_widget_name(group.widget(), &delete_name).is_some()
    });

    let delete_btn =
        find_button_by_widget_name(group.widget(), &delete_name).expect("delete button");
    delete_btn.emit_clicked();
    wait_until(Duration::from_secs(5), || {
        host_window
            .visible_dialog()
            .and_then(|d| d.downcast::<libadwaita::AlertDialog>().ok())
            .is_some()
    });

    // Presenting delete confirmation must leave the orphan sidecar intact until confirmed.
    assert_eq!(group.items().len(), 1);
    let confirm_dialog = host_window
        .visible_dialog()
        .and_downcast::<libadwaita::AlertDialog>()
        .expect("delete confirmation dialog");
    find_button_by_label_in(&confirm_dialog, "Delete")
        .expect("Delete button")
        .emit_clicked();

    wait_until(Duration::from_secs(5), || {
        !group.widget().is_visible() && group.items().is_empty()
    });
    assert!(
        lushtext_services::persistence::orphan_relink::scan_orphaned_sidecars(data_dir.path())
            .expect("rescan orphans")
            .items
            .is_empty()
    );
}
