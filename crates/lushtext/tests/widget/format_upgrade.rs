// SPDX-License-Identifier: GPL-3.0-or-later

//! Widget tests for `M-5` scan diagnostics and `M-6` partial Convert backup
//! manifest surfacing in startup preflight and `Preferences > Data`.

use std::time::Duration;

use crate::common::{
    ensure_gtk_init, fixture, flush_events, isolated_data_dir, present_window, test_window,
    wait_until,
};
use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk4::prelude::*;
use libadwaita::prelude::*;
use lushtext_services::persistence::format_upgrade::{
    FORMAT_UPGRADE_BACKUP_DIR, FormatConverterError, test_support::ConverterRegistry,
};
use lushtext_services::persistence::json_format::{
    KIND_SAVED_SEARCHES, KIND_SESSION, KIND_WORKSPACE_STATE, supported_version,
};
use lushtext_ui::ui::preferences::LushtextPreferences;
use lushtext_ui::ui::window::LushtextWindow;
use serde_json::json;

fn collect_widget_texts(root: &impl IsA<gtk4::Widget>) -> Vec<String> {
    let mut texts = Vec::new();
    let mut stack = vec![root.as_ref().clone()];
    while let Some(widget) = stack.pop() {
        if let Ok(label) = widget.clone().downcast::<gtk4::Label>() {
            let t = label.text();
            if !t.is_empty() {
                texts.push(t.to_string());
            }
        }
        if let Ok(row) = widget.clone().downcast::<libadwaita::ActionRow>() {
            let title = row.title();
            if !title.is_empty() {
                texts.push(title.to_string());
            }
            if let Some(sub) = row.subtitle()
                && !sub.is_empty()
            {
                texts.push(sub.to_string());
            }
        }
        let mut child = widget.first_child();
        while let Some(current) = child {
            stack.push(current.clone());
            child = current.next_sibling();
        }
    }
    texts
}

fn visible_alert_dialog(window: &LushtextWindow) -> Option<libadwaita::AlertDialog> {
    window
        .visible_dialog()
        .and_then(|dialog| dialog.downcast::<libadwaita::AlertDialog>().ok())
}

fn convert_ws_v0(_bytes: &[u8]) -> Result<Vec<u8>, FormatConverterError> {
    Ok(serde_json::to_vec_pretty(&json!({
        "kind": KIND_WORKSPACE_STATE,
        "version": supported_version(KIND_WORKSPACE_STATE).unwrap_or(1),
        "data": {"current_scope": {"kind": "all"}, "workspaces": []}
    }))?)
}

fn convert_session_v0(_bytes: &[u8]) -> Result<Vec<u8>, FormatConverterError> {
    Ok(serde_json::to_vec_pretty(&json!({
        "kind": KIND_SESSION,
        "version": supported_version(KIND_SESSION).unwrap_or(1),
        "data": {"tabs": [], "active_tab_index": null}
    }))?)
}

fn convert_fail(_bytes: &[u8]) -> Result<Vec<u8>, FormatConverterError> {
    Err(std::io::Error::other("synthetic partial conversion failure").into())
}

#[test]
fn test_data_page_surfaces_scan_diagnostics_without_verified_current() {
    ensure_gtk_init();
    let data_dir = isolated_data_dir();
    fixture::write_text(&data_dir.path().join("bookmarks"), "not a directory");

    let prefs = LushtextPreferences::new();
    let imp = prefs.imp();

    wait_until(Duration::from_secs(10), || {
        !imp.is_data_operation_inflight()
            && imp
                .data_status_row
                .subtitle()
                .is_some_and(|s| s.as_str() != "Verifying app data formats")
    });

    assert!(
        !imp.data_current_indicator.is_visible(),
        "verified-current indicator must stay hidden when scan diagnostics exist"
    );
    assert_ne!(
        imp.data_status_row.subtitle().as_deref(),
        Some("Data format is current"),
        "scan diagnostics must not report Data format is current"
    );
    let details_text = collect_widget_texts(&imp.data_details_list).join("\n");
    assert!(
        details_text.contains("bookmarks"),
        "expected bookmarks diagnostic in Data details list, got:\n{details_text}"
    );
}

#[test]
fn test_startup_gate_surfaces_scan_diagnostics_on_clean_and_gated_startup() {
    ensure_gtk_init();
    let data_dir = isolated_data_dir();
    fixture::write_text(&data_dir.path().join("bookmarks"), "not a directory");

    let window = test_window();
    present_window(&window);

    wait_until(Duration::from_secs(10), || {
        window.imp().startup_data_flow.completed.get()
            && window
                .imp()
                .notification_bus
                .status_bar_view()
                .is_some_and(|status| status.text.contains("bookmarks"))
    });

    // Also verify when startup IS gated, the dialog includes the scan diagnostic.
    let data_dir2 = isolated_data_dir();
    fixture::write_text(&data_dir2.path().join("bookmarks"), "not a directory");
    fixture::write_text(
        &data_dir2.path().join("session.json"),
        &serde_json::to_string_pretty(&json!({
            "kind": KIND_SESSION,
            "version": 0,
            "data": {"tabs": [], "active_tab_index": null}
        }))
        .expect("json"),
    );
    let registry = ConverterRegistry::production().with_converter(
        KIND_SESSION,
        0,
        supported_version(KIND_SESSION).unwrap_or(1),
        convert_session_v0,
    );
    let _override = ConverterRegistry::override_production_for_test(registry);

    let window2 = test_window();
    present_window(&window2);
    wait_until(Duration::from_secs(10), || {
        visible_alert_dialog(&window2)
            .and_then(|d| d.heading())
            .as_deref()
            == Some("Older LushText Data Can Be Updated")
    });
    let dialog = visible_alert_dialog(&window2).expect("startup dialog");
    let extra = dialog.extra_child().expect("extra child");
    let labels = collect_widget_texts(&extra).join("\n");
    assert!(
        labels.contains("bookmarks"),
        "startup dialog should include scan diagnostic for bookmarks, got:\n{labels}"
    );
}

#[test]
fn test_data_page_partial_convert_failure_shows_backup_manifest_path_and_retry() {
    ensure_gtk_init();
    let data_dir = isolated_data_dir();
    fixture::write_text(
        &data_dir.path().join("workspaces.json"),
        &serde_json::to_string_pretty(&json!({
            "kind": KIND_WORKSPACE_STATE,
            "version": 0,
            "data": {}
        }))
        .expect("json"),
    );
    fixture::write_text(
        &data_dir.path().join("saved-searches.json"),
        &serde_json::to_string_pretty(&json!({
            "kind": KIND_SAVED_SEARCHES,
            "version": 0,
            "data": []
        }))
        .expect("json"),
    );
    let registry = ConverterRegistry::production()
        .with_converter(
            KIND_WORKSPACE_STATE,
            0,
            supported_version(KIND_WORKSPACE_STATE).unwrap_or(1),
            convert_ws_v0,
        )
        .with_converter(
            KIND_SAVED_SEARCHES,
            0,
            supported_version(KIND_SAVED_SEARCHES).unwrap_or(1),
            convert_fail,
        );
    let _override = ConverterRegistry::override_production_for_test(registry);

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

    assert!(imp.data_convert_button.is_sensitive());
    assert!(!imp.data_current_indicator.is_visible());
    let details_text = collect_widget_texts(&imp.data_details_list).join("\n");
    assert!(
        details_text.contains(FORMAT_UPGRADE_BACKUP_DIR) && details_text.contains("manifest.json"),
        "expected backup manifest path in Data details list, got:\n{details_text}"
    );
}

#[test]
fn test_startup_dialog_partial_convert_failure_shows_backup_manifest_path_and_retry() {
    ensure_gtk_init();
    let data_dir = isolated_data_dir();
    fixture::write_text(
        &data_dir.path().join("session.json"),
        &serde_json::to_string_pretty(&json!({
            "kind": KIND_SESSION,
            "version": 0,
            "data": {"tabs": [], "active_tab_index": null}
        }))
        .expect("json"),
    );
    fixture::write_text(
        &data_dir.path().join("workspaces.json"),
        &serde_json::to_string_pretty(&json!({
            "kind": KIND_WORKSPACE_STATE,
            "version": 0,
            "data": {}
        }))
        .expect("json"),
    );
    let registry = ConverterRegistry::production()
        .with_converter(
            KIND_SESSION,
            0,
            supported_version(KIND_SESSION).unwrap_or(1),
            convert_session_v0,
        )
        .with_converter(
            KIND_WORKSPACE_STATE,
            0,
            supported_version(KIND_WORKSPACE_STATE).unwrap_or(1),
            convert_fail,
        );
    let _override = ConverterRegistry::override_production_for_test(registry);

    let window = test_window();
    present_window(&window);

    wait_until(Duration::from_secs(10), || {
        visible_alert_dialog(&window)
            .and_then(|d| d.heading())
            .as_deref()
            == Some("Older LushText Data Can Be Updated")
    });

    let dialog = visible_alert_dialog(&window).expect("startup dialog");
    dialog.emit_by_name::<()>("response", &[&"convert"]);
    flush_events();

    wait_until(Duration::from_secs(10), || {
        visible_alert_dialog(&window)
            .is_some_and(|d| d.response_label("convert").as_str() == "_Retry Convert")
    });

    let retry_dialog = visible_alert_dialog(&window).expect("retry dialog");
    let extra = retry_dialog.extra_child().expect("extra child");
    let labels = collect_widget_texts(&extra).join("\n");
    assert!(
        labels.contains(FORMAT_UPGRADE_BACKUP_DIR) && labels.contains("manifest.json"),
        "expected backup manifest path in re-presented startup dialog, got:\n{labels}"
    );
}
