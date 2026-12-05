// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests for the LushtextEditorPage widget.

use crate::common::{
    accessible_hidden, ensure_gtk_init, fixture, flush_after_delay, flush_events, fs_read,
    isolated_data_dir, observed_between_dispatches, present_window, rect_within, short_lines,
    test_application, wait_until,
};
use gio::prelude::ListModelExt;
use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk_lush_tasks::spawn_blocking_then;
use gtk4::prelude::*;
use lushtext_model::document::document_scale::LocalHistoryAvailability;
use lushtext_model::document::editor_memory::EVICTED_EDITOR_BOOKKEEPING_BYTES;
use lushtext_model::document::encoding::{DocumentEncoding, DocumentEncodingState};
use lushtext_model::document::formatting_overrides::{
    FormattingOverrides, TrailingWhitespacePolicy,
};
use lushtext_model::document::paragraph_boundary::DocumentProfile;
use lushtext_model::document::protected_install::PROTECTED_TAIL_SLICE_BYTES;
use lushtext_services::coordination::notifications::{
    InlineActionNotification, InlineNotificationStyle,
};
use lushtext_services::editor_io::{self, EditorLoadError, LoadResult};
use lushtext_services::persistence::local_history_service;
use lushtext_ui::config::keys;
use lushtext_ui::ui::accessibility::{AnnouncementLane, test_audit::AccessibleAudit};
use lushtext_ui::ui::editor_page::save::policy::{SaveCaptureMode, SaveWriteClassification};
use lushtext_ui::ui::editor_page::{
    BookmarkEditError, BookmarkNavigationDirection, BookmarkToggleState,
    BufferReplacementCancelReason, BufferReplacementWorkflow, BufferSnapshotCancelReason,
    BufferSnapshotOutcome, BufferSnapshotTestEdit, BufferSnapshotTestMutation,
    BufferSnapshotTestTrigger, EditorLoadState, EditorSaveError, InlineAlertLifetime, LoadOutcome,
    LushtextEditorPage, MinimapAvailability, MinimapMarkerKind, buffer_snapshot_evidence,
    coalesce_snapshot_payload_for_test, set_next_load_body_disposal_probe_for_test,
    set_next_load_disposal_reservation_weight_for_test, snapshot_buffer_text_async_for_test,
};
// The row's only test seam retired: the throttling key is production pure
// policy now, so the test reads the same function production reads.
use lushtext_ui::ui::plain_disposal::{hold_disposal_capacity_for_test, plain_disposal_evidence};
use lushtext_ui::ui::window::inline_alert_announcement_key;
use sourceview5::prelude::*;
use std::assert_matches;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

struct SaveWriteDelayReset;

impl Drop for SaveWriteDelayReset {
    fn drop(&mut self) {
        editor_io::set_save_write_delay_for_test(0);
    }
}

fn button_label(button: &gtk4::Button) -> gtk4::Label {
    button
        .child()
        .expect("button child")
        .downcast::<gtk4::Label>()
        .expect("button label")
}

fn editor_buffer_text(page: &LushtextEditorPage) -> String {
    let buffer = page.buffer();
    buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), true)
        .to_string()
}

fn wait_until_observing_each_dispatch(timeout: Duration, mut predicate: impl FnMut() -> bool) {
    let deadline = Instant::now() + timeout;
    let context = glib::MainContext::default();
    while Instant::now() < deadline {
        if predicate() {
            return;
        }
        if !context.iteration(false) {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    panic!("condition was not met within {timeout:?}");
}

fn wait_for_save_snapshot(page: &LushtextEditorPage) {
    let timeout = Duration::from_secs(10);
    let deadline = Instant::now() + timeout;
    let context = glib::MainContext::default();
    while Instant::now() < deadline {
        if page.save_evidence().capture_in_flight {
            return;
        }
        if !context.iteration(false) {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    panic!(
        "save snapshot was not installed within {timeout:?}: saving={} admission={:?} disposal={:?}",
        page.is_saving(),
        page.save_evidence(),
        plain_disposal_evidence().ordinary.snapshot
    );
}

fn wait_for_save_result(
    page: &LushtextEditorPage,
    result: &RefCell<Option<Result<(), EditorSaveError>>>,
) {
    let timeout = Duration::from_secs(10);
    let deadline = Instant::now() + timeout;
    let context = glib::MainContext::default();
    while Instant::now() < deadline {
        if result.borrow().is_some() {
            return;
        }
        if !context.iteration(false) {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    let snapshot = page
        .imp()
        .save
        .snapshot
        .borrow()
        .as_ref()
        .and_then(|handle| buffer_snapshot_evidence(Some(handle)).session);
    panic!(
        "save did not finish within {timeout:?}: saving={} snapshot={snapshot:?} admission={:?} disposal={:?}",
        page.is_saving(),
        page.save_evidence(),
        plain_disposal_evidence().ordinary.snapshot
    );
}

fn same_widget(widget: &gtk4::Widget, target: &impl IsA<gtk4::Widget>) -> bool {
    widget.as_ptr() == target.as_ref().as_ptr()
}

fn visible_alert_action_order(page: &LushtextEditorPage) -> Vec<&'static str> {
    let imp = page.info_bar().imp();
    let mut order = Vec::new();
    let mut child = imp.actions_box.first_child();

    while let Some(widget) = child {
        child = widget.next_sibling();
        if !widget.is_visible() {
            continue;
        }

        if same_widget(&widget, &*imp.retry_button) {
            order.push("retry");
        } else if same_widget(&widget, &*imp.discard_button) {
            order.push("discard");
        } else if same_widget(&widget, &*imp.save_button) {
            order.push("save");
        } else if same_widget(&widget, &*imp.dismiss_button) {
            order.push("dismiss");
        } else {
            panic!(
                "unexpected visible inline-alert action: {}",
                widget.type_().name()
            );
        }
    }

    order
}

fn descendants(root: &impl IsA<gtk4::Widget>) -> Vec<gtk4::Widget> {
    let mut result = Vec::new();
    let mut stack = vec![root.clone().upcast::<gtk4::Widget>()];
    while let Some(widget) = stack.pop() {
        let mut child = widget.first_child();
        while let Some(current) = child {
            result.push(current.clone());
            stack.push(current.clone());
            child = current.next_sibling();
        }
    }
    result
}

fn minimap_controller_types(widget: &impl IsA<gtk4::Widget>) -> Vec<String> {
    let controllers = widget.observe_controllers();
    let mut types = Vec::new();
    for index in 0..controllers.n_items() {
        let controller = controllers
            .item(index)
            .expect("controller should still exist");
        types.push(controller.type_().name().to_string());
    }
    types.sort();
    types
}

fn baseline_source_map_for_view(view: &sourceview5::View) -> sourceview5::Map {
    let map = sourceview5::Map::new();
    map.set_view(view);
    map.set_editable(false);
    map.set_cursor_visible(false);
    map.set_can_focus(false);
    map.set_wrap_mode(gtk4::WrapMode::None);
    map.set_show_line_numbers(false);
    map.set_show_line_marks(false);
    map.set_highlight_current_line(false);
    map.set_monospace(true);
    map.set_top_margin(5);
    map.set_bottom_margin(view.bottom_margin());
    map.set_left_margin(0);
    map.set_right_margin(0);
    map.set_overflow(gtk4::Overflow::Visible);
    map.add_css_class("monospace");
    map.add_css_class("minimap-view");
    map.set_hexpand(true);
    map.set_vexpand(true);
    map
}

/// The bottom margin the minimap gives its map for `view`: the editor's
/// overscroll margin copied below GtkSourceView 5.22, scaled by the map's text
/// scale from 5.22 (the slider follows the content heights, GTK axiom A106).
/// `None` from 5.22 while either document height is not laid out yet.
fn expected_source_map_bottom_margin(
    view: &sourceview5::View,
    map: &sourceview5::Map,
) -> Option<i32> {
    let release = (
        sourceview5::major_version(),
        sourceview5::minor_version(),
        sourceview5::micro_version(),
    );
    if release < (5, 22, 0) {
        return Some(view.bottom_margin());
    }
    let end = view.buffer().end_iter();
    let editor_end = view.iter_location(&end);
    let map_end = map.iter_location(&end);
    let editor_height = i64::from(editor_end.y() + editor_end.height());
    let map_height = i64::from(map_end.y() + map_end.height());
    if editor_height <= 0 || map_height < 0 {
        return None;
    }
    let margins = i64::from(view.top_margin() + view.bottom_margin());
    let scaled = (margins * map_height + editor_height / 2) / editor_height;
    i32::try_from((scaled - i64::from(map.top_margin())).max(0)).ok()
}

fn enable_minimap_for_tests(long_line_markers: bool) -> gio::Settings {
    let settings = lushtext_ui::ui::settings_writes::shared();
    settings
        .set_boolean(keys::SHOW_MINIMAP, true)
        .expect("enable minimap");
    settings
        .set_boolean(keys::MINIMAP_LONG_LINE_MARKERS_VISIBLE, long_line_markers)
        .expect("set long-line minimap markers");
    settings
}

fn minimap_source_map(page: &LushtextEditorPage) -> sourceview5::Map {
    page.minimap_source_map_widget()
        .expect("source map should be created during construction")
}

fn minimap_marker_strip(page: &LushtextEditorPage) -> gtk4::DrawingArea {
    page.minimap_marker_strip_widget()
        .expect("marker strip should be created during construction")
}

fn present_editor_page(page: &LushtextEditorPage) -> gtk4::ApplicationWindow {
    present_editor_page_with_size(page, 1000, 800)
}

fn present_editor_page_with_size(
    page: &LushtextEditorPage,
    width: i32,
    height: i32,
) -> gtk4::ApplicationWindow {
    let app = test_application();
    let window = gtk4::ApplicationWindow::builder()
        .application(&app)
        .default_width(width)
        .default_height(height)
        .child(page)
        .build();
    // Present and drain; a raw ApplicationWindow with a heavy editor child may
    // not report a non-zero window allocation quickly, so realization is proven
    // by the editor's own source-view mapping below rather than the shared
    // `present_window` window-size wait.
    window.present();
    flush_events();
    wait_until(std::time::Duration::from_secs(2), || {
        page.source_view().is_mapped() && page.source_view().visible_rect().height() > 0
    });
    window
}

#[test]
fn test_new() {
    ensure_gtk_init();
    let _page = LushtextEditorPage::new();
}

#[test]
fn test_inline_alert_uses_supported_widgets() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let widget_types: Vec<_> = descendants(page.info_bar())
        .into_iter()
        .map(|widget| widget.type_().name().to_string())
        .collect();

    assert!(
        widget_types.iter().any(|name| name == "GtkRevealer"),
        "inline alert should use a supported GtkRevealer"
    );
    assert!(
        !widget_types.iter().any(|name| name == "GtkInfoBar"),
        "inline alert must not instantiate deprecated GtkInfoBar"
    );
    assert_eq!(
        page.info_bar().imp().alert_box.accessible_role(),
        gtk4::AccessibleRole::Group,
        "inline alert surface should keep sibling actions reachable to assistive technology"
    );
    assert_eq!(
        page.info_bar().imp().alert_title.accessible_role(),
        gtk4::AccessibleRole::Alert,
        "inline alert title should keep high-priority alert semantics for assistive technology"
    );
}

#[test]
fn test_inline_alert_buttons_use_scoped_contrast_class() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let imp = page.info_bar().imp();

    for (name, button) in [
        ("retry", &*imp.retry_button),
        ("discard", &*imp.discard_button),
        ("save", &*imp.save_button),
        ("dismiss", &*imp.dismiss_button),
    ] {
        assert!(
            button.has_css_class("inline-alert-button"),
            "{name} inline-alert button should opt into scoped contrast styling"
        );
    }

    assert_eq!(
        imp.dismiss_button.tooltip_text().as_deref(),
        Some("Dismiss"),
        "icon-only dismiss action should keep an accessible text affordance"
    );

    let css = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../resources/style/style.css"
    ));
    assert!(
        css.contains(".editor-inline-alert .inline-alert-button"),
        "inline-alert contrast styling should be scoped through the alert button class"
    );
    assert!(
        !css.contains(".editor-inline-alert button {"),
        "inline-alert contrast styling should not target every nested button"
    );
}

#[test]
fn test_inline_alert_uses_balanced_compact_padding() {
    let css = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../resources/style/style.css"
    ));
    let alert_block = css
        .split(".editor-inline-alert {")
        .nth(1)
        .and_then(|tail| tail.split('}').next())
        .expect("inline-alert CSS block should exist");

    assert!(
        alert_block.contains("padding: 6px 12px;"),
        "inline alert should keep balanced compact vertical padding"
    );
    assert!(
        !alert_block.contains("padding: 8px 12px 4px;"),
        "inline alert should not use asymmetric one-off alignment padding"
    );
    assert!(
        alert_block.contains("border-bottom: 1px solid @borders;"),
        "inline alert should preserve the existing bottom divider"
    );
}

// --- Adaptive inline-alert layout (AdwWrapBox) -----------------------------

fn warning_notification() -> InlineActionNotification {
    InlineActionNotification {
        style: InlineNotificationStyle::Warning,
        title: "Draft Changes Restored".to_string(),
        body: "Unsaved changes from a previous session have been restored.".to_string(),
        primary_button: Some("_Discard…".to_string()),
        secondary_button: Some("_Save…".to_string()),
    }
}

fn present_editor_page_sized(page: &LushtextEditorPage, width: i32) -> gtk4::ApplicationWindow {
    let app = test_application();
    let window = gtk4::ApplicationWindow::builder()
        .application(&app)
        .default_width(width)
        .default_height(700)
        .child(page)
        .build();
    // Present and drain; a raw ApplicationWindow with a heavy editor child may
    // not report a non-zero window allocation quickly, so realization is proven
    // by the editor's own source-view mapping below rather than the shared
    // `present_window` window-size wait.
    window.present();
    flush_events();
    wait_until(std::time::Duration::from_secs(2), || {
        page.source_view().is_mapped() && page.source_view().visible_rect().height() > 0
    });
    window
}

/// Bounds of `widget` expressed in the coordinate space of `ancestor`.
fn wait_for_minimap_ready(page: &LushtextEditorPage) {
    // Realization, mapping and first allocation of the native source map are
    // frame-clock driven, so this is the generous-budget class per
    // `.agents/rules/widget-wiring.md` ("Budget the wait"): the predicate
    // returns the instant the widgets are ready, so a high ceiling costs
    // nothing on the fast path and only matters when a loaded machine delays
    // a frame.
    wait_until(std::time::Duration::from_secs(10), || {
        let source_map = minimap_source_map(page);
        let marker_strip = minimap_marker_strip(page);
        page.is_minimap_visible()
            && source_map.is_mapped()
            && marker_strip.is_mapped()
            && marker_strip.height() > 0
            && source_map.height() > 0
            && source_map.bottom_margin() > 6
    });
}

fn minimap_test_document(
    line_count: usize,
    needle_lines: &[usize],
    long_line_lines: &[usize],
) -> String {
    let long_tail = "x".repeat(150);
    (0..line_count)
        .map(|line| {
            let mut text = format!("line {line:03}");
            if needle_lines.contains(&line) {
                text.push_str(" needle");
            }
            if long_line_lines.contains(&line) {
                text.push(' ');
                text.push_str(&long_tail);
            }
            text
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn show_search_and_wait_for_minimap_marker(page: &LushtextEditorPage, needle: &str) {
    page.show_search();
    page.search_bar().search_entry().set_text(needle);
    wait_until(std::time::Duration::from_secs(2), || {
        page.minimap_marker_count(MinimapMarkerKind::Search) > 0
            && !page
                .minimap_marker_bounds(MinimapMarkerKind::Search)
                .is_empty()
    });
}

fn source_map_content_bottom(page: &LushtextEditorPage) -> f64 {
    let source_map = minimap_source_map(page);
    let marker_strip = minimap_marker_strip(page);
    let map_bounds = source_map
        .compute_bounds(&marker_strip)
        .expect("source map should have marker-strip-relative bounds");
    let buffer = source_map.buffer();
    let end_iter = buffer.end_iter();
    let last_line = buffer.iter_at_line(end_iter.line()).unwrap_or(end_iter);
    let (line_y, line_height) = source_map.line_yrange(&last_line);
    let (_, widget_y) = source_map.buffer_to_window_coords(
        gtk4::TextWindowType::Widget,
        0,
        line_y.saturating_add(line_height.max(0)),
    );

    f64::from(map_bounds.y()) + f64::from(widget_y)
}

fn assert_marker_bounds_within_source_content(
    page: &LushtextEditorPage,
    kind: MinimapMarkerKind,
) -> Vec<lushtext_ui::ui::editor_page::MinimapMarkerBounds> {
    let bounds = page.minimap_marker_bounds(kind);
    assert!(
        !bounds.is_empty(),
        "expected projected {kind:?} marker bounds"
    );

    let content_bottom = source_map_content_bottom(page);
    let strip_height = f64::from(minimap_marker_strip(page).height());
    for bound in &bounds {
        assert!(
            bound.top >= -0.5,
            "{kind:?} marker should not start above the marker strip: {bound:?}"
        );
        assert!(
            bound.bottom <= content_bottom + 0.5,
            "{kind:?} marker should stop at rendered content bottom {content_bottom}, got {bound:?}"
        );
        assert!(
            bound.bottom <= strip_height + 0.5,
            "{kind:?} marker should remain inside strip height {strip_height}, got {bound:?}"
        );
        assert!(
            bound.bottom > bound.top,
            "{kind:?} marker should have positive height: {bound:?}"
        );
    }

    bounds
}

#[test]
fn test_inline_alert_uses_adw_wrap_box_container() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let imp = page.info_bar().imp();

    // The message and action group are the two children of one AdwWrapBox.
    assert_eq!(
        imp.content_wrap.get().type_().name(),
        "AdwWrapBox",
        "inline alert should host its content in an AdwWrapBox"
    );
    assert!(
        same_widget(
            &imp.actions_box.parent().expect("actions parent"),
            &imp.content_wrap.get(),
        ),
        "action group should be a single direct (atomic) child of the wrap box"
    );

    let names: Vec<_> = descendants(page.info_bar())
        .into_iter()
        .map(|w| w.type_().name().to_string())
        .collect();
    assert!(
        names.iter().any(|n| n == "AdwWrapBox"),
        "adaptive layout should use the AdwWrapBox container"
    );
    assert!(
        !names.iter().any(|n| n == "GtkInfoBar"),
        "adaptive layout must not reintroduce GtkInfoBar"
    );
}

#[test]
fn test_inline_alert_message_and_actions_share_row_when_wide() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let _window = present_editor_page_sized(&page, 1000);

    let imp = page.info_bar().imp();
    // The widget harness does not advance the revealer's slide-animation frame
    // clock, so reveal instantly to obtain a real allocation for geometry checks.
    imp.alert_revealer.set_transition_duration(0);
    page.emit_inline_notification(
        warning_notification(),
        InlineAlertLifetime::SupersededByLoad,
    );
    wait_until(std::time::Duration::from_secs(2), || {
        imp.actions_box.width() > 0 && imp.discard_button.width() > 0
    });

    let wrap = imp.content_wrap.get();
    let message_box = wrap.first_child().expect("message box");
    let msg = rect_within(&message_box, &wrap);
    let act = rect_within(&*imp.actions_box, &wrap);

    // Same row: the action group overlaps the message vertically instead of
    // sitting on its own line beneath it.
    assert!(
        act.y() < msg.y() + msg.height(),
        "wide editor: actions should share the message row (msg y={} h={}, act y={})",
        msg.y(),
        msg.height(),
        act.y()
    );
    // Trailing: the action group sits to the right of the message.
    assert!(
        act.x() >= msg.x() + msg.width() - 1.0,
        "wide editor: actions should trail the message (msg x={} w={}, act x={})",
        msg.x(),
        msg.width(),
        act.x()
    );

    // Action buttons stay grouped with positive allocation.
    for (name, button) in [
        ("discard", &*imp.discard_button),
        ("save", &*imp.save_button),
        ("dismiss", &*imp.dismiss_button),
    ] {
        assert!(
            button.property::<bool>("visible"),
            "{name} should be visible"
        );
        assert!(
            button.width() > 0 && button.height() > 0,
            "{name} should have a positive allocation"
        );
        assert!(
            same_widget(&button.parent().expect("button parent"), &*imp.actions_box),
            "{name} should stay in the single horizontal action group"
        );
    }
}

#[test]
fn test_inline_alert_actions_wrap_below_message_when_narrow() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let _window = present_editor_page_sized(&page, 360);

    let imp = page.info_bar().imp();
    // The widget harness does not advance the revealer's slide-animation frame
    // clock, so reveal instantly to obtain a real allocation for geometry checks.
    imp.alert_revealer.set_transition_duration(0);
    page.emit_inline_notification(
        warning_notification(),
        InlineAlertLifetime::SupersededByLoad,
    );
    wait_until(std::time::Duration::from_secs(2), || {
        imp.actions_box.width() > 0 && imp.discard_button.width() > 0
    });

    let wrap = imp.content_wrap.get();
    let message_box = wrap.first_child().expect("message box");
    let msg = rect_within(&message_box, &wrap);
    let act = rect_within(&*imp.actions_box, &wrap);

    // Wrapped: the action group sits on its own row beneath the message.
    assert!(
        act.y() >= msg.y() + msg.height() - 1.0,
        "narrow editor: actions should wrap beneath the message (msg y={} h={}, act y={})",
        msg.y(),
        msg.height(),
        act.y()
    );

    // The action group stays one horizontal row with positive per-button
    // allocation even after wrapping (AdwWrapBox treats it as one atomic child).
    let discard = rect_within(&*imp.discard_button, &*imp.actions_box);
    let save = rect_within(&*imp.save_button, &*imp.actions_box);
    let dismiss = rect_within(&*imp.dismiss_button, &*imp.actions_box);
    for (name, r) in [("discard", discard), ("save", save), ("dismiss", dismiss)] {
        assert!(
            r.width() > 0.0 && r.height() > 0.0,
            "{name} should have a positive allocation"
        );
    }
    assert!(
        (discard.y() - save.y()).abs() < 1.0 && (save.y() - dismiss.y()).abs() < 1.0,
        "wrapped action buttons must stay on a single row (discard y={}, save y={}, dismiss y={})",
        discard.y(),
        save.y(),
        dismiss.y()
    );
}

#[test]
fn test_starts_unmodified() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    assert!(!page.is_modified());
}

#[test]
fn test_file_path_initially_none() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    assert!(page.file_path().is_none());
}

#[test]
fn test_title_untitled_when_no_path() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    assert_eq!(page.title(), "Untitled");
}

#[test]
fn test_buffer_accessible() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let buffer = page.buffer();
    // Buffer should be a sourceview5::Buffer
    assert!(!buffer.is_modified());
}

#[test]
fn test_source_view_accessible() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let view = page.source_view();

    assert!(view.is_visible());
    AccessibleAudit::new()
        .role(gtk4::AccessibleRole::TextBox)
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
            gtk4::AccessibleProperty::MultiLine,
            gtk4::AccessibleProperty::ReadOnly,
        ])
        .assert_on(view);
    assert!(!gtk4::test_accessible_has_state(
        view,
        gtk4::AccessibleState::Busy
    ));
}

#[test]
fn test_source_view_accessibility_tracks_loading_state() {
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("accessibility loading tempdir");
    let path = dir.path().join("accessibility-main.rs");
    fixture::write_text(&path, "fn main() {}\n");
    let page = LushtextEditorPage::new();

    // Drive the real workflow rather than forging its state: the entry stage
    // publishes provisional identity and `Loading` synchronously, and the
    // background completion cannot run without a main-loop turn.
    page.load_file_async(&path);
    assert_eq!(page.load_evidence().load_state, EditorLoadState::Loading);
    page.refresh_accessibility_metadata_for_test();

    AccessibleAudit::new()
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
            gtk4::AccessibleProperty::ReadOnly,
        ])
        .states(&[gtk4::AccessibleState::Busy])
        .assert_on(page.source_view());

    page.set_file_path(&path);
    assert_eq!(page.load_evidence().load_state, EditorLoadState::Loaded);
    page.refresh_accessibility_metadata_for_test();
    assert!(!gtk4::test_accessible_has_state(
        page.source_view(),
        gtk4::AccessibleState::Busy
    ));
}

#[test]
fn test_source_view_accessibility_tracks_failed_load_state() {
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("accessibility failure tempdir");
    let path = dir.path().join("broken-document.txt");
    fixture::write_text(&path, "unreadable\n");
    let page = LushtextEditorPage::new();

    // Reach `Failed` through the production publish path: a load request, then
    // a failed completion accepted against its own generation.
    page.load_file_async(&path);
    let generation = page.load_evidence().generation;
    assert!(page.apply_load_result_for_test(
        generation,
        Err(EditorLoadError::Changed { path: path.clone() })
    ));
    assert_eq!(page.load_evidence().load_state, EditorLoadState::Failed);
    page.refresh_accessibility_metadata_for_test();

    AccessibleAudit::new()
        .states(&[
            gtk4::AccessibleState::Disabled,
            gtk4::AccessibleState::Invalid,
        ])
        .assert_on(page.source_view());

    page.set_file_path(&path);
    page.refresh_accessibility_metadata_for_test();
    assert!(!gtk4::test_accessible_has_state(
        page.source_view(),
        gtk4::AccessibleState::Disabled
    ));
    assert!(!gtk4::test_accessible_has_state(
        page.source_view(),
        gtk4::AccessibleState::Invalid
    ));
}

#[test]
fn test_source_view_accessibility_tracks_preview_only_state() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();

    page.set_preview_only_accessibility_for_test(true);
    AccessibleAudit::new()
        .states(&[
            gtk4::AccessibleState::Disabled,
            gtk4::AccessibleState::Hidden,
        ])
        .assert_on(page.source_view());

    page.set_preview_only_accessibility_for_test(false);
    assert!(!accessible_hidden(page.source_view()));
    assert!(!gtk4::test_accessible_has_state(
        page.source_view(),
        gtk4::AccessibleState::Disabled
    ));
}

#[test]
fn test_source_view_accessibility_keeps_large_file_editable_state() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();

    page.apply_loaded_content_for_test("large file marker", 64 * 1024 * 1024 + 1);

    let scale = page.document_scale();
    assert!(!scale.undo_enabled && !scale.syntax_enabled);
    assert_eq!(scale.local_history, LocalHistoryAvailability::Unavailable);
    AccessibleAudit::new()
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
            gtk4::AccessibleProperty::ReadOnly,
        ])
        .assert_on(page.source_view());
    assert!(!gtk4::test_accessible_has_state(
        page.source_view(),
        gtk4::AccessibleState::Disabled
    ));
}

#[test]
fn test_buffer_text_manipulation() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let buffer = page.buffer();

    buffer.set_text("hello world");
    let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
    assert_eq!(text.as_str(), "hello world");
}

#[test]
fn test_buffer_modified_flag() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let buffer = page.buffer();

    assert!(!page.is_modified());

    // Setting text triggers modified
    buffer.set_text("new content");
    assert!(page.is_modified());

    // Clearing modified flag
    buffer.set_modified(false);
    assert!(!page.is_modified());
}

#[test]
fn test_save_file_no_path_returns_error() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    // save_file_async calls callback synchronously when no path is set
    let result: std::rc::Rc<
        std::cell::RefCell<Option<Result<(), lushtext_ui::ui::editor_page::EditorSaveError>>>,
    > = std::rc::Rc::new(std::cell::RefCell::new(None));
    let result_clone = result.clone();
    page.save_file_async(move |r| {
        *result_clone.borrow_mut() = Some(r);
    });
    let result = result
        .borrow_mut()
        .take()
        .expect("expected operation to succeed");
    assert_matches!(
        result,
        Err(lushtext_ui::ui::editor_page::EditorSaveError::NoPath)
    );
}

#[test]
fn test_save_file_writes_content() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let buffer = page.buffer();

    let tmp = tempfile::NamedTempFile::new().expect("expected operation to succeed");
    let path = tmp.path().to_path_buf();

    page.set_file_path_for_test(path.clone());

    buffer.set_text("saved content");

    // Spin the main loop until the background save callback runs.
    let done = std::rc::Rc::new(std::cell::Cell::new(false));
    let done_clone = done.clone();
    page.save_file_async(move |r| {
        r.expect("expected operation to succeed");
        done_clone.set(true);
    });
    while !done.get() {
        glib::MainContext::default().iteration(true);
    }
    let saved = fs_read::text(&path).expect("expected operation to succeed");
    assert_eq!(saved, "saved content");

    // Buffer should no longer be modified after save
    assert!(!page.is_modified());
}

#[test]
fn test_large_untitled_buffer_uses_chunked_save_snapshot_policy() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    page.buffer().set_text(&"x".repeat(2_500_000));

    assert_eq!(
        page.save_evidence().capture_mode,
        SaveCaptureMode::Chunked,
        "large untitled buffers should not be copied in one synchronous snapshot"
    );
}

#[test]
fn test_file_that_grew_in_memory_uses_chunked_save_snapshot_policy() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    page.set_file_size_for_test(Some(1_024));
    page.buffer().set_text(&"x".repeat(2_500_000));

    assert_eq!(
        page.save_evidence().capture_mode,
        SaveCaptureMode::Chunked,
        "snapshot policy should follow live buffer size, not only loaded file size"
    );
}

#[test]
fn test_chunked_save_snapshot_refuses_a_mutation_and_writes_the_captured_text() {
    // The save holds the buffer-level edit lock (`edit_lock.rs`) for its
    // whole capture, so an edit arriving mid-capture is refused: the save
    // writes the text it started capturing, and the buffer, the modified flag
    // and the file all agree afterwards.
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let file = tempfile::NamedTempFile::new().expect("temp file");
    fixture::write_text(file.path(), "old on disk");
    page.set_file_path(file.path());
    page.source_view().set_editable(true);
    page.source_view().set_cursor_visible(true);
    let captured = short_lines('x', 2_500_001);
    page.buffer().set_text(&captured);
    page.buffer().set_modified(true);
    page.reset_transient_save_admission_for_test();
    page.pause_next_save_snapshot_for_test();
    let result = Rc::new(RefCell::new(None));
    let result_for_callback = Rc::clone(&result);

    page.save_file_async(move |save_result| {
        result_for_callback.borrow_mut().replace(save_result);
    });
    wait_for_save_snapshot(&page);
    assert!(page.save_evidence().capture_in_flight);
    assert!(!page.accepts_user_edits());
    assert!(!page.source_view().is_cursor_visible());
    let mut end = page.buffer().end_iter();
    page.buffer()
        .insert(&mut end, "mutated during save capture");
    assert_eq!(
        page.buffer().char_count(),
        i32::try_from(captured.chars().count()).expect("char count"),
        "the edit was refused"
    );
    page.resume_save_snapshot_for_test();
    wait_for_save_result(&page, &result);

    assert!(matches!(result.borrow().as_ref(), Some(Ok(()))));
    assert!(!page.is_saving());
    assert!(!page.save_evidence().capture_in_flight);
    assert!(page.accepts_user_edits());
    assert!(page.source_view().is_cursor_visible());
    assert!(!page.is_modified());
    assert_eq!(editor_buffer_text(&page), captured);
    assert_eq!(fs_read::text(file.path()).expect("read saved"), captured);
}

#[test]
fn test_minimap_long_line_warning_scan_preserves_small_document_markers() {
    ensure_gtk_init();
    enable_minimap_for_tests(true);
    let page = LushtextEditorPage::new();
    page.buffer()
        .set_text(&format!("short\n{}", "x".repeat(121)));

    wait_until(Duration::from_secs(2), || {
        page.minimap_evidence().cache_owned
    });
    assert_eq!(page.minimap_evidence().long_line_warning_count, 1);
}

#[test]
fn test_minimap_wrapped_classifier_uses_live_estimated_bytes_without_text_scan() {
    ensure_gtk_init();
    let settings = enable_minimap_for_tests(false);
    settings
        .set_boolean(keys::WORD_WRAP, true)
        .expect("enable word wrap");
    let page = LushtextEditorPage::new();
    let threshold = 2 * 1024 * 1024;
    let one_over_threshold_scalars =
        usize::try_from(threshold / 4 + 1).expect("minimap threshold should fit usize");

    page.set_memory_estimate_for_test(Some(threshold));
    assert!(!page.minimap_evidence().wrapped_layout_analysis_required);
    page.set_memory_estimate_for_test(Some(threshold + 1));
    assert!(page.minimap_evidence().wrapped_layout_analysis_required);

    page.source_view().set_wrap_mode(gtk4::WrapMode::None);
    page.set_memory_estimate_for_test(Some(u64::MAX));
    assert!(!page.minimap_evidence().wrapped_layout_analysis_required);
    page.source_view().set_wrap_mode(gtk4::WrapMode::WordChar);
    page.set_memory_estimate_for_test(None);

    page.buffer()
        .set_text(&"é".repeat(one_over_threshold_scalars));
    assert_eq!(page.file_size(), None);
    assert_eq!(page.estimated_live_buffer_bytes(), threshold + 4);
    assert!(
        page.minimap_evidence().wrapped_layout_analysis_required,
        "untitled multibyte content must use the conservative live estimate"
    );

    page.apply_loaded_content_for_test("tiny", threshold);
    assert_eq!(page.estimated_live_buffer_bytes(), threshold);
    assert!(!page.minimap_evidence().wrapped_layout_analysis_required);
    page.apply_loaded_content_for_test("tiny", threshold + 1);
    assert_eq!(page.estimated_live_buffer_bytes(), threshold + 1);
    assert!(page.minimap_evidence().wrapped_layout_analysis_required);

    page.buffer()
        .set_text(&"🙂".repeat(one_over_threshold_scalars));
    assert_eq!(page.estimated_live_buffer_bytes(), threshold + 4);
    assert!(
        page.minimap_evidence().wrapped_layout_analysis_required,
        "modified multibyte content must overtake a smaller known-file floor"
    );
}

#[test]
fn test_minimap_long_line_warning_scan_slices_large_many_short_buffer() {
    ensure_gtk_init();
    let settings = enable_minimap_for_tests(true);
    settings
        .set_boolean(keys::WORD_WRAP, true)
        .expect("enable word wrap");
    let page = LushtextEditorPage::new();
    let text = format!("{}\n", "s".repeat(96)).repeat(23_000);
    assert!(text.len() > 2 * 1024 * 1024);
    page.set_file_size_for_test(Some(
        u64::try_from(text.len()).expect("test document length fits u64"),
    ));
    let heartbeat = Rc::new(Cell::new(false));
    let heartbeat_for_hook = Rc::clone(&heartbeat);
    page.set_after_minimap_analysis_slice_hook_for_test(move || {
        glib::idle_add_local_once(move || heartbeat_for_hook.set(true));
    });
    page.buffer().set_text(&text);
    let _window = present_editor_page_with_size(&page, 1000, 520);

    wait_until(Duration::from_secs(10), || {
        let snapshot = page.minimap_evidence();
        snapshot.cache_owned && !snapshot.active && heartbeat.get()
    });
    let snapshot = page.minimap_evidence();

    assert!(page.is_minimap_visible());
    assert_eq!(snapshot.long_line_warning_count, 0);
    assert!(snapshot.slices > 1);
    assert!(
        snapshot.chars_per_slice_high_water
            <= LushtextEditorPage::minimap_analysis_slice_limit_for_test()
    );
    assert_eq!(snapshot.cached_characters, 2_231_000);
    eprintln!(
        "minimap-analysis-evidence cached_characters={} slices={} chars_per_slice_high_water={} slice_limit={} gtk_heartbeat={} cache_owned={} current_generation={} visible={}",
        snapshot.cached_characters,
        snapshot.slices,
        snapshot.chars_per_slice_high_water,
        LushtextEditorPage::minimap_analysis_slice_limit_for_test(),
        heartbeat.get(),
        snapshot.cache_owned,
        snapshot.cache_generation == Some(snapshot.generation),
        page.is_minimap_visible(),
    );
}

#[test]
fn test_minimap_mid_scan_edit_cancels_stale_generation_and_publishes_latest() {
    ensure_gtk_init();
    let settings = enable_minimap_for_tests(true);
    settings
        .set_boolean(keys::WORD_WRAP, true)
        .expect("enable word wrap");
    let page = LushtextEditorPage::new();
    page.set_file_size_for_test(Some(3 * 1024 * 1024));
    let page_weak = page.downgrade();
    page.set_after_minimap_analysis_slice_hook_for_test(move || {
        if let Some(page) = page_weak.upgrade() {
            let mut end = page.buffer().end_iter();
            page.buffer()
                .insert(&mut end, &format!("latest marker {}\n", "z".repeat(121)));
        }
    });
    page.buffer().set_text(&"short\n".repeat(40_000));
    let _window = present_editor_page_with_size(&page, 1000, 520);

    wait_until(Duration::from_secs(10), || {
        let snapshot = page.minimap_evidence();
        snapshot.cancellations >= 1
            && snapshot.terminals >= 1
            && snapshot.cache_generation == Some(snapshot.generation)
            && !snapshot.active
    });
    let snapshot = page.minimap_evidence();

    assert_eq!(snapshot.long_line_warning_count, 1);
    assert_eq!(
        snapshot.cached_characters,
        u64::try_from(page.buffer().char_count()).expect("non-negative GTK character count")
    );
    assert!(page.is_minimap_visible());
    eprintln!(
        "minimap-cancellation-evidence cancellations={} terminals={} cache_generation={:?} current_generation={} cached_characters={}",
        snapshot.cancellations,
        snapshot.terminals,
        snapshot.cache_generation,
        snapshot.generation,
        snapshot.cached_characters,
    );
}

/// Evidence proof 1 of 3 — reentrancy.
///
/// One accessor reads the whole minimap surface through shared borrows, so no
/// field may be read from inside a mutable borrow of the state it reads. This
/// drives the workflow through each operation that takes such a borrow —
/// analysis installation, a slice, cancellation, modified-line recording, the
/// reflow settle — reads the surface **after** each one, and asserts that
/// repeated reads of unchanged state are identical. Reading *while* a borrow is
/// held is the panic the constraint prevents, not a demonstration of it.
#[test]
fn test_minimap_evidence_reads_stay_side_effect_free_across_analysis_mutation() {
    ensure_gtk_init();
    let settings = enable_minimap_for_tests(true);
    settings
        .set_boolean(keys::WORD_WRAP, true)
        .expect("enable word wrap");
    let page = LushtextEditorPage::new();

    let idle = page.minimap_evidence();
    assert_eq!(
        idle,
        page.minimap_evidence(),
        "idle reads must be identical"
    );

    // `record_modified_lines` holds `modified_lines_cache` and `modified_marks`
    // mutably across `create_source_mark`, which emits `mark-set`.
    page.buffer().set_text("alpha\nbeta\ngamma\n");
    let after_edit = page.minimap_evidence();
    assert_eq!(after_edit, page.minimap_evidence());

    // `ensure_minimap_analysis` replaces the session under `borrow_mut()`, and
    // each slice takes it back out and puts it back.
    let text = format!("{}\nshort\n", "m".repeat(121));
    page.buffer().set_text(&text);
    let after_install = page.minimap_evidence();
    assert_eq!(after_install, page.minimap_evidence());

    wait_until(Duration::from_secs(10), || {
        page.minimap_evidence().cache_owned
    });
    let after_publish = page.minimap_evidence();
    assert_eq!(after_publish, page.minimap_evidence());
    assert!(after_publish.cache_owned);

    // Cancellation takes the session and the source id, and mutates the cache.
    page.buffer().set_text("cancelled\n");
    let after_cancel = page.minimap_evidence();
    assert_eq!(after_cancel, page.minimap_evidence());

    // The reflow settle burst is driven from the shell, not from a page-local
    // seam, so it is covered by the window-level reflow tests rather than by a
    // new actuation seam here. The surface still reports it, and reading it is
    // asserted inert in the second proof below.
    assert!(!after_cancel.reflow_settle_pending);
}

/// Evidence proof 2 of 3 — the observer must not change what it observes.
///
/// The surface reports four analysis metrics and two generations. Reading it
/// must not advance any of them, and must not re-arm the debounce or the settle
/// burst it reports as pending. Proved by reading repeatedly with analysis idle
/// and again with an accepted cache present, and comparing every counter.
#[test]
fn test_minimap_evidence_reads_do_not_advance_the_metrics_they_report() {
    ensure_gtk_init();
    let settings = enable_minimap_for_tests(true);
    settings
        .set_boolean(keys::WORD_WRAP, true)
        .expect("enable word wrap");
    let page = LushtextEditorPage::new();

    let before_any_work = page.minimap_evidence();
    for _ in 0..5 {
        let repeated = page.minimap_evidence();
        assert_eq!(repeated.slices, before_any_work.slices);
        assert_eq!(repeated.cancellations, before_any_work.cancellations);
        assert_eq!(repeated.terminals, before_any_work.terminals);
        assert_eq!(
            repeated.chars_per_slice_high_water,
            before_any_work.chars_per_slice_high_water
        );
        assert_eq!(repeated.generation, before_any_work.generation);
        assert_eq!(repeated.cache_generation, before_any_work.cache_generation);
    }

    page.buffer()
        .set_text(&format!("{}\nshort\n", "m".repeat(121)));
    wait_until(Duration::from_secs(10), || {
        page.minimap_evidence().cache_owned
    });

    let settled = page.minimap_evidence();
    for _ in 0..5 {
        let repeated = page.minimap_evidence();
        assert_eq!(
            repeated.slices, settled.slices,
            "reads must not add a slice"
        );
        assert_eq!(
            repeated.cancellations, settled.cancellations,
            "reads must not cancel"
        );
        assert_eq!(
            repeated.terminals, settled.terminals,
            "reads must not publish"
        );
        assert_eq!(
            repeated.chars_per_slice_high_water,
            settled.chars_per_slice_high_water
        );
        assert_eq!(repeated.generation, settled.generation);
        assert_eq!(repeated.cache_generation, settled.cache_generation);
        assert_eq!(repeated.cached_characters, settled.cached_characters);
        assert_eq!(repeated.work_pending, settled.work_pending);
        assert_eq!(
            repeated.reflow_settle_pending,
            settled.reflow_settle_pending
        );
    }
}

/// Evidence proof 3 of 3 — a disposed widget is a stage.
///
/// GTK4 clears template children in `dispose()` before Rust's `Drop`, so the
/// overlay-derived fields read through `try_get()` and answer honestly instead
/// of panicking. The widget-owned slots are taken by the same `dispose()`, so
/// they answer `false`/`None` too, and the timers are retired there so nothing
/// stays armed over cleared children.
#[test]
fn test_minimap_evidence_reads_stay_honest_after_dispose() {
    ensure_gtk_init();
    let _settings = enable_minimap_for_tests(true);
    let page = LushtextEditorPage::new();
    page.buffer().set_text("alpha\nbeta\n");

    let live = page.minimap_evidence();
    assert!(live.overlay_width_request.is_some());

    // SAFETY: this standalone test page is disposed exactly once, and every
    // assertion after it reads only the evidence surface, which is required to
    // answer honestly on a disposed widget rather than panicking.
    unsafe { page.run_dispose() };

    let disposed = page.minimap_evidence();
    assert_eq!(disposed.overlay_width_request, None);
    assert_eq!(disposed.source_map_bounds_in_shell, None);
    assert_eq!(disposed.viewport_bounds, None);
    assert_eq!(disposed.first_content_row_bounds, None);
    assert!(!disposed.projection_attached);
    assert!(!disposed.active);
    assert!(!disposed.source_armed);
    assert!(!disposed.reflow_settle_pending);
    assert!(!disposed.work_pending, "dispose retires the minimap timers");
    assert_eq!(disposed.long_line_warning_count, 0);
    assert!(!disposed.viewport_indicator_animating);
    assert!(!disposed.viewport_indicator_held);
    assert!(!disposed.viewport_indicator_armed);
    assert!(!disposed.zoom_settle_pending);
    assert_eq!(disposed.viewport_indicator_band_px, None);
    assert_eq!(disposed.viewport_indicator_target_px, None);
    assert_eq!(disposed.viewport_indicator_bounds, None);
    assert_eq!(disposed, page.minimap_evidence(), "repeat reads are stable");

    // A teardown observation must survive the debounce and settle windows that
    // were armed before dispose, which is what retiring them in `dispose()` buys.
    flush_after_delay(Duration::from_millis(250));
    assert_eq!(disposed, page.minimap_evidence());
}

#[test]
fn test_minimap_marker_toggle_releases_marker_cache_and_reuses_layout_evidence() {
    ensure_gtk_init();
    let settings = enable_minimap_for_tests(true);
    let page = LushtextEditorPage::new();
    page.buffer()
        .set_text(&format!("{}\nshort\n", "m".repeat(121)));

    wait_until(Duration::from_secs(2), || {
        page.minimap_evidence().long_line_warning_count == 1
    });
    let before = page.minimap_evidence();
    settings
        .set_boolean(keys::MINIMAP_LONG_LINE_MARKERS_VISIBLE, false)
        .expect("disable markers");
    wait_until(Duration::from_secs(2), || {
        let snapshot = page.minimap_evidence();
        snapshot.cache_owned
            && !snapshot.marker_cache_owned
            && page.minimap_evidence().long_line_warning_count == 0
    });
    let disabled = page.minimap_evidence();
    assert_eq!(disabled.slices, before.slices);

    settings
        .set_boolean(keys::MINIMAP_LONG_LINE_MARKERS_VISIBLE, true)
        .expect("re-enable markers");
    wait_until(Duration::from_secs(2), || {
        page.minimap_evidence().long_line_warning_count == 1
            && page.minimap_evidence().marker_cache_owned
    });
    assert!(page.minimap_evidence().slices > disabled.slices);
}

#[test]
fn test_minimap_teardown_cancels_cursor_and_continuation_source() {
    ensure_gtk_init();
    let settings = enable_minimap_for_tests(false);
    settings
        .set_boolean(keys::WORD_WRAP, true)
        .expect("enable word wrap");
    let page = LushtextEditorPage::new();
    page.set_file_size_for_test(Some(3 * 1024 * 1024));
    let page_weak = page.downgrade();
    page.set_after_minimap_analysis_slice_hook_for_test(move || {
        if let Some(page) = page_weak.upgrade() {
            // SAFETY: the one-shot hook disposes this standalone test widget
            // exactly once; later assertions read only plain imp counters.
            unsafe { page.run_dispose() };
        }
    });
    page.buffer().set_text(&"short\n".repeat(40_000));

    wait_until(Duration::from_secs(2), || {
        let snapshot = page.minimap_evidence();
        snapshot.cancellations >= 1 && !snapshot.active && !snapshot.source_armed
    });
    let snapshot = page.minimap_evidence();
    assert!(!snapshot.cache_owned);
    assert_eq!(snapshot.terminals, 0);
}

#[test]
fn test_minimap_wrapped_budget_stops_after_sliced_extreme_line_evidence() {
    ensure_gtk_init();
    let settings = enable_minimap_for_tests(false);
    settings
        .set_boolean(keys::WORD_WRAP, true)
        .expect("enable word wrap");

    let page = LushtextEditorPage::new();
    page.set_file_size_for_test(Some(3 * 1024 * 1024));
    page.buffer().set_text(&"x".repeat(2_500_001));
    let _window = present_editor_page_with_size(&page, 1000, 520);

    // The edit-time paragraph watch, not the wrapped-layout analysis, keeps
    // the map away from a paragraph over `L_MINIMAP`.
    wait_until(std::time::Duration::from_secs(2), || {
        page.minimap_availability() == MinimapAvailability::Reduced
    });

    assert!(!page.is_minimap_visible());
    assert!(!page.minimap_evidence().projection_attached);
}

#[test]
fn test_stale_load_generation_result_does_not_mutate_current_editor_state() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    page.buffer().set_text("current buffer\n");

    let stale_generation = page.load_evidence().generation;
    page.cancel_load();
    let stale_result = LoadResult {
        metadata: editor_io::LoadMetadata {
            size: 17,
            profile: DocumentProfile::EMPTY,
            canonical_path: Some(std::path::PathBuf::from("/tmp/stale.txt")),
            mtime: Some(lushtext_model::values::UnixSecs::new(123)),
            encoding_state: DocumentEncodingState::default(),
            has_bom: false,
            file_health: Vec::new(),
            decode_round_trip: editor_io::DecodeRoundTripStatus::NotChecked,
        },
        content: "stale disk bytes\n".to_string(),
    };

    assert!(
        !page.apply_load_result_for_test(stale_generation, Ok(stale_result)),
        "stale load generations should be rejected before touching the editor"
    );
    assert_eq!(editor_buffer_text(&page), "current buffer\n");
    assert_eq!(page.file_size(), None);
}

#[test]
fn test_failed_reload_restores_file_monitor_for_preserved_buffer() {
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("reload monitor tempdir");
    let path = dir.path().join("watched.txt");
    fixture::write_text(&path, "preserved buffer\n");
    let page = LushtextEditorPage::new();
    page.set_file_path(&path);
    page.buffer().set_text("preserved buffer\n");
    // A real reload request, not a forged `Loading`: this rotates identity the
    // same way the user's reload does, so the failure below is accepted against
    // the generation the workflow actually published.
    page.load_file_async(&path);
    page.stop_file_monitor();
    assert!(page.imp().monitor.file_monitor.borrow().is_none());

    let generation = page.load_evidence().generation;
    assert!(page.apply_reload_error_for_test(generation, EditorLoadError::Changed { path },));

    assert_eq!(page.load_state(), EditorLoadState::Loaded);
    assert_eq!(editor_buffer_text(&page), "preserved buffer\n");
    assert!(
        page.imp().monitor.file_monitor.borrow().is_some(),
        "a failed reload that restores Loaded must resume external-change monitoring"
    );
}

#[test]
fn test_large_unicode_load_installs_in_exact_bounded_slices() {
    ensure_gtk_init();
    let _settings = enable_minimap_for_tests(false);
    let dir = tempfile::tempdir().expect("chunked load tempdir");
    let path = dir.path().join("unicode-large.txt");
    let content = "prefix🙂é\r\n".repeat(140_000);
    fixture::write_text(&path, &content);
    let page = LushtextEditorPage::new();
    page.reset_transient_load_admission_for_test();
    let gtk_thread = std::thread::current().id();
    let (drop_tx, drop_rx) = mpsc::channel();
    set_next_load_body_disposal_probe_for_test(drop_tx);

    let main_loop_progress = Rc::new(Cell::new(0u64));
    let maximum_active_weight = Rc::new(Cell::new(0u64));
    let maximum_queued_count = Rc::new(Cell::new(0usize));
    let page_for_tick = page.clone();
    let progress_for_tick = Rc::clone(&main_loop_progress);
    let active_for_tick = Rc::clone(&maximum_active_weight);
    let queued_for_tick = Rc::clone(&maximum_queued_count);
    glib::timeout_add_local(Duration::from_millis(1), move || {
        if page_for_tick.load_evidence().installation_active {
            progress_for_tick.set(progress_for_tick.get().saturating_add(1));
            let snapshot = page_for_tick.load_evidence();
            active_for_tick.set(active_for_tick.get().max(snapshot.active_weight));
            queued_for_tick.set(queued_for_tick.get().max(snapshot.queued_count));
        }
        if matches!(
            page_for_tick.load_state(),
            EditorLoadState::Loaded | EditorLoadState::Failed
        ) {
            glib::ControlFlow::Break
        } else {
            glib::ControlFlow::Continue
        }
    });

    page.load_file_async(&path);
    wait_until(Duration::from_secs(15), || {
        page.load_evidence().installation_active
    });
    assert!(page.load_evidence().projection_suspended);
    assert!(!page.minimap_evidence().projection_attached);
    assert!(!page.accepts_user_edits());
    wait_until(Duration::from_secs(15), || {
        page.load_state() == EditorLoadState::Loaded
    });

    assert_eq!(editor_buffer_text(&page), content);
    assert!(page.load_evidence().installation_slice_count > 1);
    assert!(!page.load_evidence().installation_active);
    assert!(!page.load_evidence().projection_suspended);
    assert!(page.minimap_evidence().projection_attached);
    assert!(!page.is_modified());
    assert!(!page.draft_dirty());
    assert!(page.accepts_user_edits());
    assert!(
        main_loop_progress.get() > 0,
        "the GTK main loop must run between bounded installation slices"
    );
    assert!(maximum_active_weight.get() > 0);
    eprintln!(
        "transient-load-runtime-evidence active_payload_weight={} queued_scalar_count={} installation_slices={} main_loop_progress={} final_editor_residency={}",
        maximum_active_weight.get(),
        maximum_queued_count.get(),
        page.load_evidence().installation_slice_count,
        main_loop_progress.get(),
        page.estimated_live_buffer_bytes()
    );
    wait_until(Duration::from_secs(5), || {
        page.load_evidence().active_count == 0
    });
    page.evict();
    wait_until(Duration::from_secs(10), || page.is_evicted());
    let destructor_thread = drop_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("guarded load body must reach the disposal worker");
    assert_ne!(destructor_thread, gtk_thread);
    eprintln!(
        "transient-load-disposal-evidence transient_released=true disposal_released=true destructor_off_gtk=true baseline_transferred=true heartbeat={}",
        main_loop_progress.get()
    );
}

#[test]
fn test_file_loaded_callback_reentering_registration_does_not_borrow_panic() {
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("reentrant file-loaded tempdir");
    let first = dir.path().join("reentrant-a.txt");
    let second = dir.path().join("reentrant-b.txt");
    fixture::write_text(&first, "first\n");
    fixture::write_text(&second, "second\n");
    let page = LushtextEditorPage::new();

    let invocations = Rc::new(Cell::new(0u32));
    let reentrant_registered = Rc::new(Cell::new(false));

    let page_weak = page.downgrade();
    let invocations_outer = Rc::clone(&invocations);
    let reentrant_registered_outer = Rc::clone(&reentrant_registered);
    page.connect_file_loaded(move || {
        invocations_outer.set(invocations_outer.get().saturating_add(1));
        // Re-enter registration from inside the callback. This used to panic
        // with BorrowMutError because the callback collection stayed borrowed
        // across the invocation; the snapshot-then-invoke fix must let this
        // register cleanly.
        if !reentrant_registered_outer.replace(true)
            && let Some(page) = page_weak.upgrade()
        {
            let invocations_inner = Rc::clone(&invocations_outer);
            page.connect_file_loaded(move || {
                invocations_inner.set(invocations_inner.get().saturating_add(1));
            });
        }
    });

    page.load_file_async(&first);
    wait_until(Duration::from_secs(15), || {
        page.load_state() == EditorLoadState::Loaded
    });
    assert!(reentrant_registered.get(), "re-entrant registration ran");
    let after_first = invocations.get();
    assert!(after_first >= 1, "the file-loaded callback fired");

    // A reload must fire both the original and the callback registered during
    // the first invocation, proving the snapshot restore appended (not dropped)
    // the re-entrant registration.
    page.load_file_async(&second);
    wait_until(Duration::from_secs(15), || {
        page.load_state() == EditorLoadState::Loaded
            && page.file_path().as_deref() == Some(second.as_path())
    });
    assert!(
        invocations.get() >= after_first + 2,
        "both the original and the re-entrant-registered callback fire on reload \
         (before={after_first}, after={})",
        invocations.get()
    );
}

#[test]
fn test_nine_accepted_load_baselines_do_not_exhaust_transit_slots() {
    ensure_gtk_init();
    let _settings = enable_minimap_for_tests(false);
    let dir = tempfile::tempdir().expect("nine baseline fixture");
    let before = plain_disposal_evidence().ordinary.snapshot;
    let mut pages = Vec::new();

    for index in 0..9 {
        let path = dir.path().join(format!("baseline-{index}.txt"));
        fixture::write_text(&path, &format!("accepted baseline {index}\n"));
        let page = LushtextEditorPage::new();
        page.load_file_async(&path);
        wait_until(Duration::from_secs(5), || {
            page.load_state() == EditorLoadState::Loaded
        });
        wait_until(Duration::from_secs(2), || {
            let snapshot = plain_disposal_evidence().ordinary.snapshot;
            snapshot.queued_jobs <= before.queued_jobs
                && snapshot.retained_bytes <= before.retained_bytes
        });
        pages.push(page);
    }

    assert_eq!(pages.len(), 9);
    assert!(pages.iter().all(|page| !page.is_modified()));
    let after = plain_disposal_evidence().ordinary.snapshot;
    assert_eq!(after.queued_jobs, before.queued_jobs);
    assert_eq!(after.retained_bytes, before.retained_bytes);
    eprintln!(
        "transient-load-baseline-count-evidence retained_baselines=9 transit_queued={} transit_bytes={}",
        after.queued_jobs, after.retained_bytes
    );
}

#[test]
fn test_overweight_load_reservation_progresses_with_retained_baseline() {
    ensure_gtk_init();
    let _settings = enable_minimap_for_tests(false);
    let dir = tempfile::tempdir().expect("overweight reservation fixture");
    let first_path = dir.path().join("first.txt");
    let second_path = dir.path().join("second.txt");
    fixture::write_text(&first_path, "first retained baseline\n");
    fixture::write_text(&second_path, "second accepted body\n");
    let first = LushtextEditorPage::new();
    first.load_file_async(&first_path);
    wait_until(Duration::from_secs(5), || {
        first.load_state() == EditorLoadState::Loaded
    });

    set_next_load_disposal_reservation_weight_for_test(150_000_000);
    let second = LushtextEditorPage::new();
    second.load_file_async(&second_path);
    wait_until(Duration::from_secs(5), || {
        second.load_state() == EditorLoadState::Loaded
    });

    let snapshot = plain_disposal_evidence().ordinary.snapshot;
    assert!(snapshot.overweight_bytes_high_water >= 150_000_000);
    assert!(!snapshot.overweight_exclusive);
    assert_eq!(editor_buffer_text(&second), "second accepted body\n");
    eprintln!(
        "transient-load-overweight-evidence reservation_bytes=150000000 overweight_high_water={} additive_total_high_water={} terminal_exclusive={}",
        snapshot.overweight_bytes_high_water,
        snapshot.overweight_total_bytes_high_water,
        snapshot.overweight_exclusive
    );
    drop((first, second));
}

#[test]
fn test_cancelled_disposal_blocked_load_disarms_capacity_wakeup() {
    ensure_gtk_init();
    wait_until(Duration::from_secs(5), || {
        let snapshot = plain_disposal_evidence().ordinary.snapshot;
        snapshot.is_quiesced()
    });
    let capacity_hold = hold_disposal_capacity_for_test();
    let dir = tempfile::tempdir().expect("blocked load fixture");
    let path = dir.path().join("blocked.txt");
    fixture::write_text(&path, "blocked load\n");
    let page = LushtextEditorPage::new();
    page.reset_transient_load_admission_for_test();

    page.load_file_async(&path);
    wait_until(Duration::from_secs(5), || {
        page.load_evidence().queued_count == 1 && page.load_evidence().disposal_wakeup_armed
    });
    page.cancel_load();
    wait_until(Duration::from_secs(5), || {
        page.load_evidence().queued_count == 0 && !page.load_evidence().disposal_wakeup_armed
    });

    assert_eq!(page.load_state(), EditorLoadState::Failed);
    drop(capacity_hold);
}

#[test]
fn test_direct_text_buffer_installation_records_unicode_baseline() {
    ensure_gtk_init();
    for size_mib in [1usize, 16] {
        let pattern = "🙂é\r\n";
        let repetitions = size_mib * 1024 * 1024 / pattern.len();
        let content = pattern.repeat(repetitions);
        let buffer = sourceview5::Buffer::new(None::<&gtk4::TextTagTable>);
        let started = Instant::now();
        buffer.set_text(&content);
        let elapsed = started.elapsed();
        assert_eq!(
            buffer
                .text(&buffer.start_iter(), &buffer.end_iter(), true)
                .as_str(),
            content
        );
        eprintln!(
            "transient-load-baseline direct-set-text size_mib={size_mib} elapsed_us={}",
            elapsed.as_micros()
        );
    }
}

#[test]
fn test_chunked_load_cancellation_clears_partial_text_and_releases_admission() {
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("cancelled load tempdir");
    let path = dir.path().join("cancelled-large.txt");
    fixture::write_repeated_bytes(&path, "🙂".as_bytes(), 8 * 1024 * 1024);
    let page = LushtextEditorPage::new();
    page.reset_transient_load_admission_for_test();

    page.load_file_async(&path);
    wait_until(Duration::from_secs(15), || {
        page.load_evidence().installation_active
    });
    assert!(page.load_evidence().installation_weight.is_some());
    page.cancel_load();
    assert_eq!(page.load_state(), EditorLoadState::Loading);
    assert!(page.load_evidence().installation_active);
    assert!(!page.accepts_user_edits());
    wait_until(Duration::from_secs(5), || {
        !page.load_evidence().installation_active && page.load_evidence().active_count == 0
    });

    assert_eq!(editor_buffer_text(&page), "");
    assert_eq!(page.load_state(), EditorLoadState::Failed);
    assert!(!page.load_evidence().projection_suspended);
    assert!(page.accepts_user_edits());
    let info = page.info_bar().imp();
    assert_eq!(info.alert_title.label().as_str(), "Loading Cancelled");
    assert!(info.alert_revealer.reveals_child());
    assert_eq!(visible_alert_action_order(&page), vec!["retry", "dismiss"]);

    let save_was_blocked = Rc::new(Cell::new(false));
    let save_was_blocked_for_callback = Rc::clone(&save_was_blocked);
    page.save_file_async(move |result| {
        assert_matches!(
            result,
            Err(lushtext_ui::ui::editor_page::EditorSaveError::IncompleteLoadInstallation)
        );
        save_was_blocked_for_callback.set(true);
    });
    assert!(save_was_blocked.get());
    assert_eq!(
        fs_read::bytes(&path).expect("original load fixture").len(),
        8 * 1024 * 1024
    );
}

#[test]
fn test_reload_during_chunked_install_only_publishes_newest_content() {
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("reload during install tempdir");
    let first_path = dir.path().join("first-large.txt");
    let second_path = dir.path().join("second.txt");
    fixture::write_repeated_bytes(&first_path, "first🙂\n".as_bytes(), 8 * 1024 * 1024);
    fixture::write_text(&second_path, "second accepted\n");
    let page = LushtextEditorPage::new();
    page.reset_transient_load_admission_for_test();

    page.load_file_async(&first_path);
    wait_until(Duration::from_secs(15), || {
        page.load_evidence().installation_active
    });
    page.load_file_async(&second_path);
    wait_until(Duration::from_secs(15), || {
        page.load_state() == EditorLoadState::Loaded
            && editor_buffer_text(&page) == "second accepted\n"
    });

    assert_eq!(page.file_path().as_deref(), Some(second_path.as_path()));
    assert_eq!(page.load_evidence().installation_slice_count, 0);
    wait_until(Duration::from_secs(5), || {
        page.load_evidence().active_count == 0
    });
}

#[test]
fn test_reload_reentrant_from_final_mark_deletion_is_drained_after_finalization() {
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("finalizing reload tempdir");
    let first_path = dir.path().join("first-large.txt");
    let second_path = dir.path().join("second.txt");
    fixture::write_repeated_bytes(&first_path, "first🙂\n".as_bytes(), 4 * 1024 * 1024);
    fixture::write_text(&second_path, "newest after finalization\n");
    let page = LushtextEditorPage::new();
    page.reset_transient_load_admission_for_test();
    let requested = Rc::new(Cell::new(false));
    let requested_for_signal = Rc::clone(&requested);
    let page_weak = page.downgrade();
    let second_for_signal = second_path.clone();
    page.buffer().connect_mark_deleted(move |_, _| {
        let Some(page) = page_weak.upgrade() else {
            return;
        };
        if page.load_evidence().installation_active && !requested_for_signal.replace(true) {
            page.load_file_async(&second_for_signal);
        }
    });

    page.load_file_async(&first_path);
    wait_until(Duration::from_secs(15), || {
        requested.get()
            && page.load_state() == EditorLoadState::Loaded
            && editor_buffer_text(&page) == "newest after finalization\n"
    });

    assert_eq!(page.file_path().as_deref(), Some(second_path.as_path()));
    assert!(!page.load_evidence().installation_active);
    assert!(!page.load_evidence().projection_suspended);
}

#[test]
fn test_closing_search_during_chunked_install_does_not_reattach_stale_context() {
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("search close during load tempdir");
    let path = dir.path().join("large.txt");
    fixture::write_repeated_bytes(&path, "search🙂\n".as_bytes(), 4 * 1024 * 1024);
    let page = LushtextEditorPage::new();
    page.show_search();
    assert!(page.is_search_visible());
    assert!(page.search_bar().search_context().is_some());

    page.load_file_async(&path);
    wait_until(Duration::from_secs(15), || {
        page.load_evidence().installation_active
    });
    assert!(page.search_bar().search_context().is_none());
    page.hide_search();
    wait_until(Duration::from_secs(15), || {
        page.load_state() == EditorLoadState::Loaded
    });

    assert!(!page.is_search_visible());
    assert!(page.search_bar().search_context().is_none());
}

#[test]
fn test_small_reload_of_large_buffer_uses_bounded_clear_phase() {
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("large-buffer small-reload tempdir");
    let path = dir.path().join("reload.txt");
    fixture::write_repeated_bytes(&path, b"large line\n", 4 * 1024 * 1024);
    let page = LushtextEditorPage::new();
    page.reset_transient_load_admission_for_test();

    page.load_file_async(&path);
    wait_until(Duration::from_secs(15), || {
        page.load_state() == EditorLoadState::Loaded
    });
    fixture::write_text(&path, "small replacement\n");
    page.load_file_async(&path);
    wait_until(Duration::from_secs(10), || {
        page.load_evidence().installation_active
    });
    assert!(page.load_evidence().projection_suspended);
    wait_until(Duration::from_secs(15), || {
        page.load_state() == EditorLoadState::Loaded
            && editor_buffer_text(&page) == "small replacement\n"
    });
    assert_eq!(page.load_evidence().installation_slice_count, 1);
}

#[test]
fn test_reentrant_cancel_from_insert_signal_uses_bounded_cleanup_without_panic() {
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("reentrant cancel tempdir");
    let path = dir.path().join("reentrant.txt");
    fixture::write_repeated_bytes(&path, "reentrant🙂\n".as_bytes(), 4 * 1024 * 1024);
    let page = LushtextEditorPage::new();
    page.reset_transient_load_admission_for_test();
    let cancelled = Rc::new(Cell::new(false));
    let cancelled_for_signal = Rc::clone(&cancelled);
    let page_weak = page.downgrade();
    page.buffer().connect_changed(move |_| {
        let Some(page) = page_weak.upgrade() else {
            return;
        };
        if page.load_evidence().installation_active && !cancelled_for_signal.replace(true) {
            page.cancel_load();
        }
    });

    page.load_file_async(&path);
    wait_until(Duration::from_secs(15), || {
        cancelled.get()
            && page.load_state() == EditorLoadState::Failed
            && !page.load_evidence().installation_active
    });
    assert_eq!(editor_buffer_text(&page), "");
    wait_until(Duration::from_secs(5), || {
        page.load_evidence().active_count == 0
    });
}

#[test]
fn test_dispose_during_chunked_install_releases_admission() {
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("dispose during install tempdir");
    let path = dir.path().join("dispose-large.txt");
    fixture::write_repeated_bytes(&path, "dispose🙂\n".as_bytes(), 8 * 1024 * 1024);
    let page = LushtextEditorPage::new();
    page.reset_transient_load_admission_for_test();

    page.load_file_async(&path);
    wait_until(Duration::from_secs(15), || {
        page.load_evidence().installation_active
    });
    assert!(page.load_evidence().installation_weight.is_some());
    let weak_page = page.downgrade();
    let admission_probe = LushtextEditorPage::new();
    drop(page);
    wait_until(Duration::from_secs(5), || {
        weak_page.upgrade().is_none() && admission_probe.load_evidence().active_count == 0
    });
}

#[test]
fn test_live_memory_estimate_tracks_untitled_unicode_and_growth() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();

    page.buffer().set_text("abc");
    assert_eq!(page.estimated_live_buffer_bytes(), 12);

    page.buffer().set_text("é🙂");
    assert_eq!(
        page.estimated_live_buffer_bytes(),
        8,
        "two Unicode scalars use the conservative four-byte bound"
    );

    page.apply_loaded_content_for_test("abc", 100);
    assert_eq!(page.estimated_live_buffer_bytes(), 100);
    page.buffer().set_text(&"x".repeat(30));
    assert_eq!(page.estimated_live_buffer_bytes(), 120);
}

#[test]
fn test_live_memory_estimate_updates_after_save_and_eviction() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let temp = tempfile::NamedTempFile::new().expect("memory estimate temp file");
    page.set_file_path(temp.path());
    page.buffer().set_text("saved unicode 🙂\n");

    let before_save = page.estimated_live_buffer_bytes();
    let done = Rc::new(Cell::new(false));
    let done_clone = done.clone();
    page.save_file_async(move |result| {
        result.expect("memory estimate save should succeed");
        done_clone.set(true);
    });
    wait_until(std::time::Duration::from_secs(5), || done.get());

    assert!(!page.is_saving());
    assert!(page.file_size().is_some());
    assert_eq!(page.estimated_live_buffer_bytes(), before_save);

    page.evict();
    assert_eq!(
        page.estimated_live_buffer_bytes(),
        EVICTED_EDITOR_BOOKKEEPING_BYTES.as_bytes()
    );
}

#[test]
fn test_document_sized_eviction_releases_residency_only_after_bounded_clear() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let content = "large eviction body\n".repeat(80_000);
    page.apply_loaded_content_for_test(
        &content,
        u64::try_from(content.len()).expect("fixture size fits u64"),
    );

    page.evict();

    assert!(!page.is_evicted());
    assert!(page.buffer_replacement_evidence().in_progress);
    assert!(!page.accepts_user_edits());
    assert_ne!(
        page.estimated_live_buffer_bytes(),
        EVICTED_EDITOR_BOOKKEEPING_BYTES.as_bytes()
    );

    wait_until(Duration::from_secs(10), || page.is_evicted());

    assert_eq!(editor_buffer_text(&page), "");
    assert_eq!(
        page.estimated_live_buffer_bytes(),
        EVICTED_EDITOR_BOOKKEEPING_BYTES.as_bytes()
    );
    assert!(page.buffer_replacement_evidence().slice_count > 1);
    assert!(page.accepts_user_edits());
    let diagnostic = page
        .buffer_replacement_evidence()
        .last_terminal
        .expect("eviction terminal diagnostic");
    assert_eq!(
        diagnostic.ticket.workflow,
        BufferReplacementWorkflow::MemoryEviction
    );
    assert!(diagnostic.metrics.slice_count > 1);
    assert_eq!(diagnostic.metrics.peak_retained_bodies, 1);
    assert!(diagnostic.source_released && diagnostic.guard_released);
}

#[test]
fn test_new_load_cancels_previous_token_without_reusing_identity() {
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("load token tempdir");
    let first_path = dir.path().join("first.txt");
    let second_path = dir.path().join("second.txt");
    fixture::write_text(&first_path, "first\n");
    fixture::write_text(&second_path, "second\n");

    let page = LushtextEditorPage::new();
    page.load_file_async(&first_path);
    let first = page.load_evidence();
    assert!(
        !first.cancel_requested,
        "newly started load token should begin active"
    );

    page.load_file_async(&second_path);
    let second = page.load_evidence();

    assert_eq!(
        second.previous_request_cancelled,
        lushtext_ui::ui::editor_page::load::RetiredRequestCancellation::Cancelled,
        "starting a newer load must permanently cancel the previous token"
    );
    assert!(
        !second.cancel_requested,
        "the replacement token should remain active for the newer load"
    );
    assert_ne!(
        first.cancel_token_identity, second.cancel_token_identity,
        "new loads should rotate token identity instead of clearing the old token"
    );
}

#[test]
fn test_large_save_keeps_snapshot_consistent_and_read_only_until_write_finishes() {
    ensure_gtk_init();
    let _delay_reset = SaveWriteDelayReset;
    editor_io::set_save_write_delay_for_test(250);
    let page = LushtextEditorPage::new();
    let buffer = page.buffer();
    let tmp = tempfile::NamedTempFile::new().expect("expected operation to succeed");
    let path = tmp.path().to_path_buf();
    let content = format!("{}\n", "x".repeat(2_000)).repeat(5_500);
    assert!(content.len() > 10 * 1024 * 1024);

    page.set_file_path_for_test(path.clone());
    page.set_file_size_for_test(Some(u64::try_from(content.len()).unwrap_or(u64::MAX)));
    buffer.set_text(&content);
    buffer.set_modified(true);
    page.reset_transient_save_admission_for_test();
    let counters_before = buffer_snapshot_evidence(None).handoff;
    let sentinel = Rc::new(Cell::new(false));
    glib::idle_add_local_once({
        let sentinel = Rc::clone(&sentinel);
        move || sentinel.set(true)
    });

    let done = std::rc::Rc::new(std::cell::Cell::new(false));
    let done_clone = done.clone();
    page.save_file_async(move |r| {
        r.expect("expected operation to succeed");
        done_clone.set(true);
    });

    wait_until_observing_each_dispatch(std::time::Duration::from_secs(10), || {
        page.is_saving() && !page.accepts_user_edits()
    });
    assert!(page.is_saving());
    assert!(page.is_modified());
    assert!(!page.accepts_user_edits());
    assert!(!page.source_view().is_cursor_visible());
    assert!(gtk4::test_accessible_has_state(
        page.source_view(),
        gtk4::AccessibleState::Busy
    ));

    wait_until(std::time::Duration::from_secs(30), || done.get());
    assert!(sentinel.get());
    assert!(!page.is_saving());
    assert!(!page.is_modified());
    assert!(page.accepts_user_edits());
    assert!(page.source_view().is_cursor_visible());
    assert!(!gtk4::test_accessible_has_state(
        page.source_view(),
        gtk4::AccessibleState::Busy
    ));
    assert_eq!(
        fs_read::text(&path).expect("expected operation to succeed"),
        content
    );
    let admission = page.save_evidence();
    assert_eq!(admission.active_count, 0);
    assert_eq!(admission.queued_count, 0);
    assert!(admission.high_water_weight > 0);
    let counters_after = buffer_snapshot_evidence(None).handoff;
    assert_eq!(counters_after.gtk_coalesces, counters_before.gtk_coalesces);
    assert_eq!(counters_after.gtk_drops, counters_before.gtk_drops);
    assert!(counters_after.worker_coalesces > counters_before.worker_coalesces);
    assert!(counters_after.worker_drops > counters_before.worker_drops);
}

#[test]
fn test_document_sized_save_formatting_stays_inflight_until_bounded_install_finishes() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let tmp = tempfile::NamedTempFile::new().expect("save formatting temp file");
    let source = "line with trailing spaces   \n".repeat(100_000);
    let expected = "line with trailing spaces\n".repeat(100_000);

    page.set_file_path(tmp.path());
    page.apply_editorconfig_overrides(FormattingOverrides {
        trim_trailing_whitespace: Some(TrailingWhitespacePolicy::Trim),
        ..FormattingOverrides::default()
    });
    page.buffer().set_text(&source);

    let done = Rc::new(Cell::new(false));
    let done_clone = Rc::clone(&done);
    page.save_file_async(move |result| {
        result.expect("formatted save should succeed");
        done_clone.set(true);
    });

    // `in_progress` is transient: sample it before every dispatch, because one
    // `wait_until` drain can run the whole sliced mirror-back to its terminal
    // when its 1 ms turns overrun on a loaded host.
    assert!(
        observed_between_dispatches(Duration::from_secs(5), || {
            page.buffer_replacement_evidence().in_progress
        }),
        "the formatted save should mirror its text back in bounded turns"
    );
    assert!(page.is_saving());
    assert!(!done.get());
    assert!(!page.accepts_user_edits());

    wait_until(Duration::from_secs(15), || done.get());
    assert!(!page.is_saving());
    assert!(!page.is_modified());
    assert!(page.accepts_user_edits());
    assert_eq!(editor_buffer_text(&page), expected);
    assert_eq!(
        fs_read::text(tmp.path()).expect("formatted save should reach disk"),
        expected
    );
    assert!(page.buffer_replacement_evidence().slice_count > 1);
    let diagnostic = page
        .buffer_replacement_evidence()
        .last_terminal
        .expect("save-formatting terminal diagnostic");
    assert_eq!(
        diagnostic.ticket.workflow,
        BufferReplacementWorkflow::SaveFormatting
    );
    assert!(diagnostic.metrics.slice_count > 1);
    assert_eq!(diagnostic.metrics.peak_retained_bodies, 1);
    assert!(diagnostic.source_released && diagnostic.guard_released);
}

#[test]
fn test_stale_save_formatting_never_publishes_a_partial_save() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let tmp = tempfile::NamedTempFile::new().expect("stale save formatting temp file");
    let source = "stale trailing spaces   \n".repeat(100_000);
    let expected_disk = "stale trailing spaces\n".repeat(100_000);

    page.set_file_path(tmp.path());
    page.apply_editorconfig_overrides(FormattingOverrides {
        trim_trailing_whitespace: Some(TrailingWhitespacePolicy::Trim),
        ..FormattingOverrides::default()
    });
    page.buffer().set_text(&source);
    page.make_buffer_replacement_stale_after_slices_for_test(1);
    page.reset_transient_save_admission_for_test();
    let disposal_before = plain_disposal_evidence().ordinary.snapshot;

    let result = Rc::new(RefCell::new(None));
    let result_clone = Rc::clone(&result);
    page.save_file_async(move |save_result| {
        result_clone.replace(Some(save_result));
    });

    wait_until(Duration::from_secs(15), || result.borrow().is_some());
    assert_matches!(
        result.borrow_mut().take().expect("save callback result"),
        Err(lushtext_ui::ui::editor_page::EditorSaveError::SnapshotCancelled)
    );
    assert!(!page.is_saving());
    assert!(page.is_modified());
    assert!(!page.buffer_replacement_evidence().in_progress);
    assert_eq!(editor_buffer_text(&page), "");
    assert_eq!(
        fs_read::text(tmp.path()).expect("durable write should remain exact"),
        expected_disk
    );
    wait_until(Duration::from_secs(10), || {
        plain_disposal_evidence().ordinary.snapshot.completed_jobs > disposal_before.completed_jobs
    });
    let admission = page.save_evidence();
    assert_eq!(admission.active_count, 0);
    assert_eq!(admission.queued_count, 0);
}

#[test]
fn test_large_save_teardown_releases_snapshot_and_permit_without_writing() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let tmp = tempfile::NamedTempFile::new().expect("save teardown temp file");
    page.set_file_path(tmp.path());
    page.buffer().set_text(&"x".repeat(2_500_001));
    page.buffer().set_modified(true);
    assert_eq!(page.save_evidence().capture_mode, SaveCaptureMode::Chunked);
    page.reset_transient_load_admission_for_test();
    page.reset_transient_save_admission_for_test();
    page.pause_next_save_snapshot_for_test();
    let counters_before = buffer_snapshot_evidence(None).handoff;
    let callback_count = Rc::new(Cell::new(0));
    let callback_count_for_save = Rc::clone(&callback_count);
    page.save_file_async(move |_| callback_count_for_save.set(callback_count_for_save.get() + 1));
    wait_for_save_snapshot(&page);

    // SAFETY: this standalone test page is disposed exactly once after its
    // save snapshot starts; subsequent assertions inspect only test counters.
    unsafe { page.run_dispose() };
    wait_until(Duration::from_secs(10), || {
        page.save_evidence().active_count == 0
            && buffer_snapshot_evidence(None).handoff.worker_drops > counters_before.worker_drops
    });

    assert_eq!(callback_count.get(), 0);
    assert_eq!(
        fs_read::bytes(tmp.path()).expect("teardown target bytes"),
        b""
    );
    let admission = page.save_evidence();
    assert_eq!(admission.active_count, 0);
    assert_eq!(admission.queued_count, 0);
    let counters_after = buffer_snapshot_evidence(None).handoff;
    assert_eq!(counters_after.gtk_coalesces, counters_before.gtk_coalesces);
    assert_eq!(counters_after.gtk_drops, counters_before.gtk_drops);
}

#[test]
fn test_save_rejects_duplicate_while_first_save_is_in_progress() {
    ensure_gtk_init();
    let _delay_reset = SaveWriteDelayReset;
    editor_io::set_save_write_delay_for_test(250);
    let page = LushtextEditorPage::new();
    let tmp = tempfile::NamedTempFile::new().expect("expected operation to succeed");

    page.set_file_path_for_test(tmp.path().to_path_buf());
    page.set_file_size_for_test(Some(10_000_000));
    page.buffer().set_text(&short_lines('x', 70_000));

    let first_done = std::rc::Rc::new(std::cell::Cell::new(false));
    let first_done_clone = first_done.clone();
    page.save_file_async(move |r| {
        r.expect("expected operation to succeed");
        first_done_clone.set(true);
    });
    wait_until(std::time::Duration::from_secs(2), || {
        page.is_saving() && !page.accepts_user_edits()
    });
    assert!(page.is_saving());
    assert!(!page.accepts_user_edits());
    assert!(!page.source_view().is_cursor_visible());
    assert!(gtk4::test_accessible_has_state(
        page.source_view(),
        gtk4::AccessibleState::Busy
    ));

    let duplicate_result: std::rc::Rc<
        std::cell::RefCell<Option<Result<(), lushtext_ui::ui::editor_page::EditorSaveError>>>,
    > = std::rc::Rc::new(std::cell::RefCell::new(None));
    let duplicate_result_clone = duplicate_result.clone();
    page.save_file_async(move |r| {
        *duplicate_result_clone.borrow_mut() = Some(r);
    });

    let duplicate_result = duplicate_result
        .borrow_mut()
        .take()
        .expect("duplicate save should finish synchronously");
    assert_matches!(
        duplicate_result,
        Err(lushtext_ui::ui::editor_page::EditorSaveError::SaveInProgress)
    );

    wait_until(std::time::Duration::from_secs(2), || first_done.get());
    assert!(!page.is_saving());
    assert!(page.accepts_user_edits());
    assert!(page.source_view().is_cursor_visible());
    assert!(!gtk4::test_accessible_has_state(
        page.source_view(),
        gtk4::AccessibleState::Busy
    ));
    assert_eq!(
        fs_read::text(tmp.path()).expect("saved duplicate test file"),
        short_lines('x', 70_000)
    );
}

#[test]
fn test_failed_save_restores_previous_modified_state() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let dir = tempfile::TempDir::new().expect("expected operation to succeed");

    page.set_file_path_for_test(dir.path().to_path_buf());
    page.buffer().set_text("unsaved content");

    let done = std::rc::Rc::new(std::cell::Cell::new(false));
    let done_clone = done.clone();
    page.save_file_async(move |r| {
        assert!(r.is_err());
        done_clone.set(true);
    });

    wait_until(std::time::Duration::from_secs(2), || done.get());
    assert!(!page.is_saving());
    assert!(page.is_modified());
    assert!(page.accepts_user_edits());
    assert!(!gtk4::test_accessible_has_state(
        page.source_view(),
        gtk4::AccessibleState::Busy
    ));
}

#[test]
fn test_title_with_file_path() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();

    page.set_file_path_for_test("/home/user/project/main.rs".into());

    assert_eq!(page.title(), "main.rs");
}

#[test]
fn test_show_search_reveals_search_bar() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();

    let revealer = &page.imp().search_revealer;

    // Initially hidden
    assert!(!revealer.reveals_child());

    // Show search
    page.show_search();
    assert!(revealer.reveals_child());

    // show_search is NOT a toggle — calling it again keeps the bar open
    page.show_search();
    assert!(revealer.reveals_child());
}

fn select_buffer_chars(page: &LushtextEditorPage, start_offset: i32, end_offset: i32) {
    let buffer = page.buffer();
    let start = buffer.iter_at_offset(start_offset);
    let end = buffer.iter_at_offset(end_offset);
    buffer.select_range(&start, &end);
}

fn assert_search_query_focused_and_selected(page: &LushtextEditorPage, expected: &str) {
    let entry = page.search_bar().search_entry();
    wait_until(std::time::Duration::from_secs(2), || {
        let Some(window) = page.root().and_downcast::<gtk4::Window>() else {
            return false;
        };
        let mut focus = gtk4::prelude::GtkWindowExt::focus(&window);
        while let Some(widget) = focus {
            if same_widget(&widget, entry) {
                return true;
            }
            focus = widget.parent();
        }
        false
    });
    assert_eq!(entry.text().as_str(), expected);
    assert_eq!(
        entry.selection_bounds(),
        Some((
            0,
            i32::try_from(expected.chars().count()).expect("small query")
        )),
        "the complete existing query should be selected for replacement"
    );
}

#[test]
fn test_search_prefill_empty_and_exact_limit_keep_query_surface_usable() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let window = present_editor_page(&page);
    let entry = page.search_bar().search_entry();

    page.buffer().set_text("plain text");
    entry.set_text("existing");
    page.show_search();
    assert_search_query_focused_and_selected(&page, "existing");

    page.hide_search();
    flush_after_delay(Duration::from_millis(300));
    let exact = "x".repeat(1_024);
    page.buffer().set_text(&exact);
    select_buffer_chars(&page, 0, 1_024);
    page.show_search();
    assert_search_query_focused_and_selected(&page, &exact);

    window.destroy();
}

#[test]
fn test_replace_prefill_rejects_one_over_and_large_selection_without_copying() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let window = present_editor_page(&page);
    let entry = page.search_bar().search_entry();
    let one_over = "z".repeat(1_025);
    page.buffer().set_text(&one_over);
    select_buffer_chars(&page, 0, 1_025);
    entry.set_text("keep me");
    page.show_replace();
    assert!(page.search_bar().imp().replace_mode_button.is_active());
    assert_search_query_focused_and_selected(&page, "keep me");

    window.destroy();

    let large_page = LushtextEditorPage::new();
    let large_entry = large_page.search_bar().search_entry();
    large_page.buffer().set_text(&short_lines('z', 100_000));
    select_buffer_chars(&large_page, 0, 100_000);
    large_entry.set_text("still bounded");
    large_page.show_replace();
    assert!(
        large_page
            .search_bar()
            .imp()
            .replace_mode_button
            .is_active()
    );
    assert_eq!(large_entry.text().as_str(), "still bounded");
    assert_eq!(large_entry.selection_bounds(), Some((0, 13)));
}

#[test]
fn test_search_prefill_counts_unicode_scalars_and_repeated_open_does_not_reprefill() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let window = present_editor_page(&page);
    let unicode = "é🙂漢字".repeat(25);
    let unicode_chars = i32::try_from(unicode.chars().count()).expect("small Unicode fixture");
    page.buffer().set_text(&format!("{unicode}later"));
    select_buffer_chars(&page, 0, unicode_chars);

    page.show_search();
    assert_search_query_focused_and_selected(&page, &unicode);

    select_buffer_chars(&page, unicode_chars, unicode_chars + 5);
    page.show_replace();
    assert!(page.search_bar().imp().replace_mode_button.is_active());
    assert_search_query_focused_and_selected(&page, &unicode);

    window.destroy();
}

#[test]
fn test_periodic_local_history_edit_cancels_chunked_snapshot_without_persistence() {
    ensure_gtk_init();
    let data_dir = isolated_data_dir();
    let document = data_dir.path().join("periodic-edit.md");
    fixture::write_text(&document, "saved\n");
    let page = LushtextEditorPage::new();
    page.set_file_path(&document);
    let buffer = page.buffer();
    // Many short lines: a single 2M-character paragraph would enter
    // Protected View, whose capture reads the text source instead of a
    // chunked buffer snapshot. 2,097,152 characters is exactly the 8 MiB
    // estimate at which the snapshot is chunked and periodic capture is
    // still allowed.
    buffer.set_text(&format!("{}\n", "x".repeat(1_023)).repeat(2_048));
    buffer.set_modified(true);
    assert!(!page.is_protected_view());

    page.run_local_history_periodic_capture_for_test();
    assert!(page.local_history_evidence().periodic_snapshot_inflight);

    let mut end = buffer.end_iter();
    buffer.insert(&mut end, "edited while chunking");
    flush_after_delay(Duration::from_millis(100));

    assert!(!page.local_history_evidence().periodic_snapshot_inflight);
    let snapshots = local_history_service::list_snapshots_for_path(data_dir.path(), &document)
        .expect("list local-history snapshots");
    assert!(
        snapshots.is_empty(),
        "an edit-stale periodic snapshot must never reach persistence"
    );
}

#[test]
fn test_periodic_local_history_clean_dirty_cycles_own_one_latest_timer() {
    ensure_gtk_init();
    let data_dir = isolated_data_dir();
    let first_path = data_dir.path().join("periodic-cycle-one.md");
    let second_path = data_dir.path().join("periodic-cycle-two.md");
    fixture::write_text(&first_path, "saved\n");
    fixture::write_text(&second_path, "saved\n");
    let page = LushtextEditorPage::new();
    page.set_file_path(&first_path);
    page.buffer().set_text("working");

    for _ in 0..3 {
        page.buffer().set_modified(true);
        assert!(page.local_history_evidence().periodic_timer_pending);
        assert!(!page.local_history_evidence().periodic_snapshot_inflight);
        page.buffer().set_modified(false);
        assert!(!page.local_history_evidence().periodic_timer_pending);
        assert!(!page.local_history_evidence().periodic_snapshot_inflight);
    }

    page.buffer().set_modified(true);
    assert!(page.local_history_evidence().periodic_timer_pending);
    page.set_file_path(&second_path);
    assert!(!page.local_history_evidence().periodic_timer_pending);
    assert!(!page.local_history_evidence().periodic_snapshot_inflight);
}

#[test]
fn test_chunked_buffer_snapshot_cancels_for_edits_before_and_after_progress_mark() {
    ensure_gtk_init();

    for edit in [
        BufferSnapshotTestEdit::InsertBeforeMark,
        BufferSnapshotTestEdit::InsertAfterMark,
        BufferSnapshotTestEdit::DeleteBeforeMark,
        BufferSnapshotTestEdit::DeleteAfterMark,
    ] {
        let buffer = gtk4::TextBuffer::new(None::<&gtk4::TextTagTable>);
        buffer.set_text(&"x".repeat(200_000));
        let outcomes = Rc::new(RefCell::new(Vec::new()));
        let outcomes_for_callback = Rc::clone(&outcomes);

        let handle = snapshot_buffer_text_async_for_test(
            buffer,
            None,
            Some(BufferSnapshotTestMutation {
                trigger: BufferSnapshotTestTrigger::AfterSlice(1),
                edit,
            }),
            move |outcome| outcomes_for_callback.borrow_mut().push(outcome),
        );

        assert_eq!(
            outcomes.borrow().as_slice(),
            &[BufferSnapshotOutcome::Cancelled(
                BufferSnapshotCancelReason::SourceMutated
            )],
            "{edit:?} must reject every partial chunk"
        );
        assert_eq!(buffer_snapshot_evidence(Some(&handle)).session, None);
    }
}

/// The three mandated proofs for the buffer-snapshot lane's evidence surface.
///
/// This lane is `cross-cutting`, not a workflow: it owes no facade, but it owes
/// the surface rules, because those follow from "one accessor reads the whole
/// surface" plus interior mutability and do not depend on being a workflow. The
/// surface replaced **three parallel typed observation types**, so these proofs
/// are what makes the consolidation trustworthy rather than merely tidier.
#[test]
fn test_buffer_snapshot_evidence_discharges_its_three_surface_proofs() {
    ensure_gtk_init();

    // ── Proof 1: reentrancy ───────────────────────────────────────────────
    // Drive the lane through each operation that takes a mutable borrow of the
    // session state the accessor reads, read the surface *after* each one, and
    // assert repeated reads of unchanged state are identical. Reading the
    // surface *while* a borrow is held is the panic the constraint prevents, not
    // a demonstration of it, so this deliberately does not do that.
    let buffer = gtk4::TextBuffer::new(None::<&gtk4::TextTagTable>);
    buffer.set_text(&"y".repeat(200_000));
    let outcomes = Rc::new(RefCell::new(Vec::new()));
    let outcomes_for_callback = Rc::clone(&outcomes);
    let handle = snapshot_buffer_text_async_for_test(
        buffer,
        None,
        Some(BufferSnapshotTestMutation {
            trigger: BufferSnapshotTestTrigger::AfterSlice(1),
            edit: BufferSnapshotTestEdit::Pause,
        }),
        move |outcome| outcomes_for_callback.borrow_mut().push(outcome),
    );

    // `handoff` is deliberately excluded from every equality below. It carries
    // **process-wide** counters, and `SNAPSHOT_WORKER_DROPS` is an `AtomicU64`
    // bumped from `Drop for SnapshotChunks` **on a worker thread** — so it can
    // advance between any two consecutive reads without either read having caused
    // it. Comparing whole surfaces here made this proof assert "no retirement
    // landed while I was looking", which is not the constraint and is not even
    // stable. The constraint is about *session* state under a mutable borrow, so
    // that is what is compared; the counters get their own attributable proof in
    // proof 3.
    let paused = buffer_snapshot_evidence(Some(&handle));
    assert_eq!(
        buffer_snapshot_evidence(Some(&handle)).session,
        paused.session,
        "repeated reads of unchanged session state must be identical"
    );
    let paused_session = paused
        .session
        .expect("a paused capture must still report a live session");
    assert!(paused_session.active);

    // `resume_for_test` takes a mutable borrow of exactly the state the accessor
    // reads; read after it, not during it.
    handle.resume_for_test();
    let resumed = buffer_snapshot_evidence(Some(&handle));
    assert_eq!(
        buffer_snapshot_evidence(Some(&handle)).session,
        resumed.session
    );

    // `cancel` is the other mutable-borrow operation on that state.
    handle.cancel_for_test();
    let cancelled = buffer_snapshot_evidence(Some(&handle));
    assert_eq!(
        buffer_snapshot_evidence(Some(&handle)).session,
        cancelled.session,
        "repeated reads after cancellation must stay identical"
    );

    // ── Proof 2: disposal ─────────────────────────────────────────────────
    // Load-bearing for this lane specifically: its whole subject is a live
    // `GtkTextBuffer`, and the handle holds the session **weakly**, so once the
    // session reaches its terminal and is released the surface must answer
    // honestly instead of panicking or reporting a zeroed record that reads like
    // a live idle capture. `None` is that honest answer.
    //
    // Sequencing matters here, and getting it wrong is how this proof first went
    // green-then-red: a `Dispose` test edit at slice 1 does **not** release the
    // session — it leaves it alive with a slice still scheduled. Only the
    // terminal does. So the proof drives a real terminal.
    let terminal_handle = {
        let buffer = gtk4::TextBuffer::new(None::<&gtk4::TextTagTable>);
        buffer.set_text(&"z".repeat(200_000));
        let sink = Rc::new(RefCell::new(Vec::new()));
        let sink_for_callback = Rc::clone(&sink);
        let handle = snapshot_buffer_text_async_for_test(
            buffer,
            None,
            Some(BufferSnapshotTestMutation {
                trigger: BufferSnapshotTestTrigger::AfterSlice(1),
                edit: BufferSnapshotTestEdit::InsertAfterMark,
            }),
            move |outcome| sink_for_callback.borrow_mut().push(outcome),
        );
        assert_eq!(
            sink.borrow().as_slice(),
            &[BufferSnapshotOutcome::Cancelled(
                BufferSnapshotCancelReason::SourceMutated
            )],
            "the mutation must drive this capture to its terminal"
        );
        handle
    };
    flush_events();

    let after_terminal = buffer_snapshot_evidence(Some(&terminal_handle));
    assert_eq!(
        after_terminal.session, None,
        "a released session must report None rather than a zeroed live record"
    );
    assert_eq!(
        buffer_snapshot_evidence(Some(&terminal_handle)).session,
        after_terminal.session,
        "repeated reads of a released session must stay identical"
    );
    // The counters remain readable with no session at all, which is the state
    // before any capture starts and after every capture ends.
    let _ = buffer_snapshot_evidence(None);

    // ── Proof 3: non-materialization ──────────────────────────────────────
    // The surface covers no lazily created toolkit collection — it reads scalars
    // and vector lengths off one already-owned session, plus process-wide
    // counters. The observable proxy is asserted rather than the claim: reading
    // the surface repeatedly must not advance any counter the surface itself
    // reports, which is the "an observer that changes the metric it observes is
    // not an observation" rule.
    // Quiesce the disposal lane before sampling. This test has just driven two
    // captures to their terminals, and retiring their payloads bumps
    // `worker_drops` from the lane's worker thread at a time the GTK thread does
    // not control. Sampling across an in-flight retirement measures the
    // retirement, not the reads — which is exactly how this proof failed, with
    // `worker_drops` going 0 -> 1 across eight reads that touch no payload.
    //
    // Waiting for quiescence **strengthens** the proof rather than relaxing it:
    // once the lane is idle and verified still idle afterwards, any advancement
    // is attributable to the reads, which is the claim being made.
    wait_until(Duration::from_secs(10), || {
        let lane = plain_disposal_evidence().ordinary.snapshot;
        lane.is_quiesced()
    });

    let before = buffer_snapshot_evidence(None).handoff;
    for _ in 0..8 {
        let _ = buffer_snapshot_evidence(None);
        let _ = buffer_snapshot_evidence(Some(&terminal_handle));
    }
    let lane_after = plain_disposal_evidence().ordinary.snapshot;
    assert_eq!(
        (lane_after.running_jobs, lane_after.queued_jobs),
        (0, 0),
        "the lane must stay idle across the reads, or the counter comparison \
         below is not attributable to them"
    );
    assert_eq!(
        buffer_snapshot_evidence(None).handoff,
        before,
        "reading the surface must not advance the handoff counters it reports"
    );

    // The lane's own outcome is unaffected by having been observed.
    assert!(cancelled.session.is_none() || !outcomes.borrow().is_empty());
}

#[test]
fn test_chunked_buffer_snapshot_waits_for_disposal_capacity_before_copying() {
    ensure_gtk_init();
    wait_until(Duration::from_secs(5), || {
        let snapshot = plain_disposal_evidence().ordinary.snapshot;
        snapshot.is_quiesced()
    });
    let capacity_hold = hold_disposal_capacity_for_test();
    let buffer = gtk4::TextBuffer::new(None::<&gtk4::TextTagTable>);
    buffer.set_text(&"x".repeat(200_000));
    let outcomes = Rc::new(RefCell::new(Vec::new()));
    let outcomes_for_callback = Rc::clone(&outcomes);

    let handle = snapshot_buffer_text_async_for_test(buffer, None, None, move |outcome| {
        outcomes_for_callback.borrow_mut().push(outcome);
    });

    let pending = buffer_snapshot_evidence(Some(&handle))
        .session
        .expect("expected a live capture session");
    assert!(pending.active);
    assert!(pending.admission_retry_source_live);
    assert!(pending.callback_pending);
    assert!(!pending.progress_mark_live);
    assert!(!pending.changed_handler_live);
    assert!(!pending.scheduled_source_live);
    assert_eq!(pending.capture.slice_count, 0);
    assert_eq!(pending.capture.chunk_count, 0);
    assert_eq!(
        pending.capture.captured_bytes,
        lushtext_model::values::Bytes::ZERO
    );
    assert!(outcomes.borrow().is_empty());

    drop(capacity_hold);
    wait_until(Duration::from_secs(10), || !outcomes.borrow().is_empty());

    assert!(matches!(
        outcomes.borrow().as_slice(),
        [BufferSnapshotOutcome::Captured(payload)]
            if payload.capture_metrics().captured_bytes == lushtext_model::values::Bytes::from_bytes(200_000)
    ));
    assert_eq!(buffer_snapshot_evidence(Some(&handle)).session, None);
}

#[test]
fn test_chunked_buffer_snapshot_capacity_wait_is_explicitly_cancellable() {
    ensure_gtk_init();
    wait_until(Duration::from_secs(5), || {
        let snapshot = plain_disposal_evidence().ordinary.snapshot;
        snapshot.is_quiesced()
    });
    let capacity_hold = hold_disposal_capacity_for_test();
    let buffer = gtk4::TextBuffer::new(None::<&gtk4::TextTagTable>);
    buffer.set_text(&"x".repeat(200_000));
    let outcomes = Rc::new(RefCell::new(Vec::new()));
    let outcomes_for_callback = Rc::clone(&outcomes);
    let handle = snapshot_buffer_text_async_for_test(buffer, None, None, move |outcome| {
        outcomes_for_callback.borrow_mut().push(outcome);
    });

    handle.cancel_for_test();
    assert!(outcomes.borrow().is_empty());
    wait_until(Duration::from_secs(5), || !outcomes.borrow().is_empty());

    assert_eq!(
        outcomes.borrow().as_slice(),
        &[BufferSnapshotOutcome::Cancelled(
            BufferSnapshotCancelReason::Superseded
        )]
    );
    assert_eq!(buffer_snapshot_evidence(Some(&handle)).session, None);
    drop(capacity_hold);
}

#[test]
fn test_chunked_buffer_snapshot_rejects_final_slice_mutation_once() {
    ensure_gtk_init();
    let buffer = gtk4::TextBuffer::new(None::<&gtk4::TextTagTable>);
    buffer.set_text(&"x".repeat(100_000));
    let outcomes = Rc::new(RefCell::new(Vec::new()));
    let outcomes_for_callback = Rc::clone(&outcomes);
    let handle = snapshot_buffer_text_async_for_test(
        buffer,
        None,
        Some(BufferSnapshotTestMutation {
            trigger: BufferSnapshotTestTrigger::FinalSlice,
            edit: BufferSnapshotTestEdit::InsertAfterMark,
        }),
        move |outcome| outcomes_for_callback.borrow_mut().push(outcome),
    );

    wait_until(Duration::from_secs(5), || !outcomes.borrow().is_empty());

    assert_eq!(
        outcomes.borrow().as_slice(),
        &[BufferSnapshotOutcome::Cancelled(
            BufferSnapshotCancelReason::SourceMutated
        )]
    );
    flush_after_delay(Duration::from_millis(20));
    assert_eq!(outcomes.borrow().len(), 1);
    assert_eq!(buffer_snapshot_evidence(Some(&handle)).session, None);
}

#[test]
fn test_large_ascii_and_multibyte_snapshots_use_bounded_chunks_and_worker_coalescing() {
    ensure_gtk_init();

    for (source, expected_character, expected_char_count) in [
        ("a".repeat(11 * 1024 * 1024), 'a', 11 * 1024 * 1024),
        ("é".repeat(6 * 1024 * 1024), 'é', 6 * 1024 * 1024),
    ] {
        let buffer = gtk4::TextBuffer::new(None::<&gtk4::TextTagTable>);
        let expected_bytes = source.len();
        buffer.set_text(&source);
        drop(source);

        let before = buffer_snapshot_evidence(None).handoff;
        let sentinel_ran = Rc::new(Cell::new(false));
        glib::idle_add_local_once({
            let sentinel_ran = Rc::clone(&sentinel_ran);
            move || sentinel_ran.set(true)
        });
        let verification = Rc::new(RefCell::new(None));
        let verification_for_callback = Rc::clone(&verification);
        let sentinel_for_callback = Rc::clone(&sentinel_ran);
        let metrics = Rc::new(RefCell::new(None));
        let metrics_for_callback = Rc::clone(&metrics);
        let handle = snapshot_buffer_text_async_for_test(buffer, None, None, move |outcome| {
            let BufferSnapshotOutcome::Captured(payload) = outcome else {
                panic!("large snapshot should complete");
            };
            metrics_for_callback.replace(Some(payload.capture_metrics()));
            spawn_blocking_then(
                (),
                move || {
                    let text = coalesce_snapshot_payload_for_test(payload);
                    (
                        text.len() == expected_bytes
                            && text.chars().count() == expected_char_count
                            && text
                                .chars()
                                .all(|character| character == expected_character),
                        text.len(),
                    )
                },
                move |(), result| {
                    verification_for_callback.replace(Some((
                        result.0,
                        result.1,
                        sentinel_for_callback.get(),
                    )));
                },
            );
        });

        wait_until(Duration::from_secs(20), || verification.borrow().is_some());
        let (exact, actual_bytes, sentinel_before_completion) = verification
            .borrow_mut()
            .take()
            .expect("worker verification");
        assert!(exact);
        assert_eq!(actual_bytes, expected_bytes);
        assert!(sentinel_before_completion);
        let metrics = metrics.borrow_mut().take().expect("snapshot metrics");
        assert!(metrics.slice_count > 1);
        assert_eq!(metrics.chunk_count, metrics.slice_count);
        assert!(metrics.reserved_chunk_capacity >= metrics.chunk_count);
        assert!(metrics.max_chunk_bytes <= lushtext_model::values::Bytes::from_bytes(256 * 1024));
        assert_eq!(
            metrics.captured_bytes,
            lushtext_model::values::Bytes::from_usize_saturating(expected_bytes)
        );
        assert_eq!(buffer_snapshot_evidence(Some(&handle)).session, None);

        let after = buffer_snapshot_evidence(None).handoff;
        assert_eq!(after.gtk_coalesces, before.gtk_coalesces);
        assert_eq!(after.gtk_drops, before.gtk_drops);
        assert!(after.worker_coalesces > before.worker_coalesces);
        assert!(after.worker_drops > before.worker_drops);
    }
}

#[test]
fn test_chunked_buffer_snapshot_explicit_cancel_cleans_resources_and_calls_back_once() {
    ensure_gtk_init();
    let buffer = gtk4::TextBuffer::new(None::<&gtk4::TextTagTable>);
    buffer.set_text(&"x".repeat(200_000));
    let deleted_marks = Rc::new(Cell::new(0));
    buffer.connect_mark_deleted({
        let deleted_marks = Rc::clone(&deleted_marks);
        move |_, _| deleted_marks.set(deleted_marks.get() + 1)
    });
    let outcomes = Rc::new(RefCell::new(Vec::new()));
    let outcomes_for_callback = Rc::clone(&outcomes);
    let handle = snapshot_buffer_text_async_for_test(buffer, None, None, move |outcome| {
        outcomes_for_callback.borrow_mut().push(outcome);
    });
    let active = buffer_snapshot_evidence(Some(&handle))
        .session
        .expect("expected a live capture session");
    assert!(active.active);
    assert!(active.progress_mark_live);
    assert!(active.changed_handler_live);
    assert!(active.scheduled_source_live);
    assert!(active.callback_pending);

    handle.cancel_for_test();
    wait_until(Duration::from_secs(5), || !outcomes.borrow().is_empty());

    assert_eq!(
        outcomes.borrow().as_slice(),
        &[BufferSnapshotOutcome::Cancelled(
            BufferSnapshotCancelReason::Superseded
        )]
    );
    flush_after_delay(Duration::from_millis(20));
    assert_eq!(outcomes.borrow().len(), 1);
    assert_eq!(deleted_marks.get(), 1);
    assert_eq!(buffer_snapshot_evidence(Some(&handle)).session, None);
}

#[test]
fn test_chunked_buffer_snapshot_overflow_and_disposal_are_terminal_and_leak_free() {
    ensure_gtk_init();
    let overflow_buffer = gtk4::TextBuffer::new(None::<&gtk4::TextTagTable>);
    overflow_buffer.set_text(&"x".repeat(200_000));
    let overflow_outcomes = Rc::new(RefCell::new(Vec::new()));
    let outcomes_for_callback = Rc::clone(&overflow_outcomes);
    let overflow_handle =
        snapshot_buffer_text_async_for_test(overflow_buffer, Some(10), None, move |outcome| {
            outcomes_for_callback.borrow_mut().push(outcome);
        });
    assert!(matches!(
        overflow_outcomes.borrow().as_slice(),
        [BufferSnapshotOutcome::ExceededLimit {
            observed_at_least: 11..
        }]
    ));
    assert_eq!(
        buffer_snapshot_evidence(Some(&overflow_handle)).session,
        None
    );

    let disposed_buffer = gtk4::TextBuffer::new(None::<&gtk4::TextTagTable>);
    disposed_buffer.set_text(&"x".repeat(200_000));
    let deleted_marks = Rc::new(Cell::new(0));
    disposed_buffer.connect_mark_deleted({
        let deleted_marks = Rc::clone(&deleted_marks);
        move |_, _| {
            deleted_marks.set(deleted_marks.get() + 1);
        }
    });
    let callback_count = Rc::new(Cell::new(0));
    let callback_count_for_snapshot = Rc::clone(&callback_count);
    let disposed_handle =
        snapshot_buffer_text_async_for_test(disposed_buffer, None, None, move |_| {
            callback_count_for_snapshot.set(callback_count_for_snapshot.get() + 1);
        });
    assert!(
        buffer_snapshot_evidence(Some(&disposed_handle))
            .session
            .expect("expected a live session before disposal")
            .scheduled_source_live
    );

    disposed_handle.dispose_for_test();
    flush_after_delay(Duration::from_millis(20));

    assert_eq!(callback_count.get(), 0);
    assert_eq!(deleted_marks.get(), 1);
    assert_eq!(
        buffer_snapshot_evidence(Some(&disposed_handle)).session,
        None
    );
}

#[test]
fn test_minimap_source_map_matches_upstream_geometry_contract() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let source_map = page
        .imp()
        .minimap
        .source_map
        .borrow()
        .as_ref()
        .cloned()
        .expect("source map should be created during construction");
    let baseline_map = baseline_source_map_for_view(page.source_view());

    assert!(
        source_map
            .view()
            .is_some_and(|view| view.as_ptr() == page.source_view().as_ptr())
    );
    assert!(!source_map.is_editable());
    assert!(!source_map.is_cursor_visible());
    assert!(!source_map.shows_line_numbers());
    assert!(!source_map.shows_line_marks());
    assert!(!source_map.is_highlight_current_line());
    assert!(source_map.is_monospace());
    assert!(source_map.has_css_class("monospace"));
    assert!(source_map.has_css_class("minimap-view"));
    assert!(source_map.hexpands());
    assert!(source_map.vexpands());
    assert_eq!(source_map.margin_start(), 13);
    assert_eq!(source_map.margin_end(), 13);
    assert_eq!(source_map.wrap_mode(), baseline_map.wrap_mode());
    assert_eq!(source_map.top_margin(), baseline_map.top_margin());
    if let Some(expected) = expected_source_map_bottom_margin(page.source_view(), &source_map) {
        assert_eq!(source_map.bottom_margin(), expected);
    }
    assert_eq!(source_map.left_margin(), baseline_map.left_margin());
    assert_eq!(source_map.right_margin(), baseline_map.right_margin());
    assert_eq!(source_map.overflow(), baseline_map.overflow());
    assert!(!source_map.can_focus());
}

#[test]
fn test_short_document_minimap_closes_zero_range_child_adjustment() {
    ensure_gtk_init();
    let _settings = enable_minimap_for_tests(false);
    let page = LushtextEditorPage::new();
    page.buffer().set_text("short document\n");
    let source_map = minimap_source_map(&page);
    let _window = present_editor_page(&page);

    wait_until(Duration::from_secs(2), || {
        let Some(source_adjustment) = page.source_view().vadjustment() else {
            return false;
        };
        let Some(map_adjustment) = source_map.vadjustment() else {
            return false;
        };
        let source_range = source_adjustment.upper() - source_adjustment.page_size();
        let map_range = map_adjustment.upper() - map_adjustment.page_size();
        source_range.is_finite()
            && map_range.is_finite()
            && source_range.abs() <= f64::EPSILON
            && map_range.abs() <= f64::EPSILON
    });
}

#[test]
fn test_minimap_pending_refresh_marks_work_pending() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();

    wait_until(std::time::Duration::from_secs(2), || {
        !page.minimap_evidence().work_pending
    });
    assert!(!page.minimap_evidence().work_pending);
    {
        // Drive a real refresh through the production path — the buffer's
        // `insert-text` handler schedules the debounced marker refresh — rather
        // than setting the pending flag through a test-only actuation seam.
        use gtk4::prelude::TextBufferExt;
        page.buffer().insert_at_cursor("x");
    }
    assert!(page.minimap_evidence().work_pending);
}

#[test]
fn test_minimap_source_map_stays_unwrapped_across_editor_wrap_mode_changes() {
    ensure_gtk_init();
    let settings = lushtext_ui::ui::settings_writes::shared();
    settings
        .set_boolean(keys::WORD_WRAP, true)
        .expect("enable word wrap");
    let page = LushtextEditorPage::new();
    let source_map = minimap_source_map(&page);

    assert_eq!(page.source_view().wrap_mode(), gtk4::WrapMode::WordChar);
    assert_eq!(source_map.wrap_mode(), gtk4::WrapMode::None);

    settings
        .set_boolean(keys::WORD_WRAP, false)
        .expect("disable word wrap");
    wait_until(std::time::Duration::from_secs(2), || {
        page.source_view().wrap_mode() == gtk4::WrapMode::None
            && source_map.wrap_mode() == gtk4::WrapMode::None
    });

    settings
        .set_boolean(keys::WORD_WRAP, true)
        .expect("re-enable word wrap");
    wait_until(std::time::Duration::from_secs(2), || {
        page.source_view().wrap_mode() == gtk4::WrapMode::WordChar
            && source_map.wrap_mode() == gtk4::WrapMode::None
    });
}

#[test]
fn test_editor_wraps_long_unbreakable_token_within_viewport() {
    ensure_gtk_init();
    let _app = test_application();
    let settings = lushtext_ui::ui::settings_writes::shared();
    let orig_wrap = settings.boolean(keys::WORD_WRAP);
    let _ = settings.set_boolean(keys::WORD_WRAP, true);

    let page = LushtextEditorPage::new();
    page.buffer().set_text(&"w".repeat(200));
    let window = gtk4::ApplicationWindow::builder()
        .application(&test_application())
        .default_width(520)
        .default_height(320)
        .child(&page)
        .build();
    window.present();
    crate::common::wait_for_painted_frame(&window);

    let view = page.source_view();
    assert_eq!(view.wrap_mode(), gtk4::WrapMode::WordChar);
    let start_y = view.iter_location(&page.buffer().start_iter()).y();
    let end_y = view.iter_location(&page.buffer().end_iter()).y();
    assert!(
        end_y > start_y,
        "200-char unbreakable token must wrap across visual lines under WordChar ({start_y} -> {end_y})"
    );
    let hadj = view.hadjustment().expect("source view hadjustment");
    assert!(
        hadj.upper() <= hadj.page_size() + 1.0,
        "wrapped 200-char token must fit viewport width without horizontal overflow ({} > {})",
        hadj.upper(),
        hadj.page_size()
    );

    window.destroy();
    let _ = settings.set_boolean(keys::WORD_WRAP, orig_wrap);
    flush_events();
}

#[test]
fn test_minimap_wrapped_layout_analysis_does_not_decide_availability() {
    ensure_gtk_init();
    let settings = enable_minimap_for_tests(false);
    settings
        .set_boolean(keys::WORD_WRAP, true)
        .expect("enable word wrap");

    let page = LushtextEditorPage::new();
    page.set_file_size_for_test(Some(3 * 1024 * 1024));
    page.buffer().set_text(&format!("{}\n", "x".repeat(9_000)));
    let _window = present_editor_page_with_size(&page, 1000, 520);

    // A 9,000-character wrapped line is over the wrapped-layout budget but
    // under `L_MINIMAP`: the analysis finishes and feeds markers only, and the
    // minimap stays available because the scale policy allows it.
    wait_until(std::time::Duration::from_secs(10), || {
        page.minimap_evidence().cache_owned
    });
    assert!(page.document_scale().minimap_allowed);
    assert_eq!(page.minimap_availability(), MinimapAvailability::Visible);
}

#[test]
fn test_minimap_source_map_keeps_native_navigation_controller_set() {
    ensure_gtk_init();

    let page = LushtextEditorPage::new();
    let source_map = page
        .imp()
        .minimap
        .source_map
        .borrow()
        .as_ref()
        .cloned()
        .expect("source map should be created during construction");

    let baseline_view = sourceview5::View::new();
    let baseline_map = baseline_source_map_for_view(&baseline_view);

    assert_eq!(
        minimap_controller_types(&source_map),
        minimap_controller_types(&baseline_map),
        "the editor minimap should not add app-owned click/drag controller overrides on top of GtkSourceMap"
    );
}

#[test]
fn test_minimap_slider_css_preserves_native_viewport_effect() {
    let css = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../resources/style/style.css"
    ));
    let selector = ".minimap-shell textview.GtkSourceMap slider,\n.minimap-shell textview.GtkSourceMap slider:hover";
    let (_, after_selector) = css
        .split_once(selector)
        .expect("minimap slider rule should exist");
    let (rule_body, _) = after_selector
        .split_once('}')
        .expect("minimap slider rule should be closed");

    assert!(
        rule_body.contains("background-color: transparent;"),
        "native GtkSourceMap slider should stay transparent under A141 overlay drawing"
    );
    assert!(
        rule_body.contains("border: 1px solid transparent;"),
        "native GtkSourceMap slider should keep transparent 1px border for A141 height allocation"
    );
    assert!(
        !rule_body.contains("@accent_color") && !rule_body.contains("@accent_bg_color"),
        "native GtkSourceMap slider should not adopt semantic marker colors"
    );
    assert!(
        rule_body.contains("border-radius: 0;"),
        "native slider should remain a square-cornered geometry shell"
    );

    let (_, after_indicator) = css
        .split_once(".minimap-viewport-indicator")
        .expect("minimap viewport indicator CSS rule should exist");
    let (indicator_body, _) = after_indicator
        .split_once('}')
        .expect("minimap viewport indicator CSS rule should be closed");
    assert!(
        indicator_body.contains("color: @view_fg_color;"),
        "overlay viewport indicator must use @view_fg_color so fill/border match native luminance"
    );
}

/// W1 of `adopt-gnome-51`, GTK axiom A103: on GtkSourceView 5.22 a class that
/// moves the native slider's margins leaves the slider unallocated when the map
/// is drawn (`Trying to snapshot GtkSourceMapSlider … without a current
/// allocation`). The one-pixel wide-editor correction class is therefore
/// applied only below 5.22, in both wrap states and across the switch between
/// them (each projection re-decides it).
#[test]
fn test_minimap_slider_correction_class_follows_the_sourceview_release() {
    ensure_gtk_init();
    let settings = enable_minimap_for_tests(false);
    settings
        .set_boolean(keys::WORD_WRAP, false)
        .expect("disable word wrap");
    let page = LushtextEditorPage::new();
    page.buffer()
        .set_text(&minimap_test_document(120, &[], &[]));
    let _window = present_editor_page_with_size(&page, 1000, 700);
    wait_for_minimap_ready(&page);
    let source_map = minimap_source_map(&page);
    let corrected_release = (
        sourceview5::major_version(),
        sourceview5::minor_version(),
        sourceview5::micro_version(),
    ) < (5, 22, 0);
    let mut saw_class = false;
    for wrap in [false, true, false] {
        settings
            .set_boolean(keys::WORD_WRAP, wrap)
            .expect("toggle word wrap");
        flush_after_delay(Duration::from_millis(150));
        wait_for_minimap_ready(&page);
        let has_class = source_map.has_css_class("minimap-wide-editor-slider-offset");
        saw_class |= has_class;
        if !corrected_release {
            assert!(
                !has_class,
                "GtkSourceView >= 5.22 must not carry the slider correction class (wrap={wrap})"
            );
        }
    }
    if corrected_release {
        assert!(
            saw_class,
            "below GtkSourceView 5.22 the wide editor applies the slider correction class"
        );
    }
}

/// The native slider's top minus the map's drawing of the editor's first
/// visible line, in map widget pixels.
fn native_slider_offset_from_visible_text(page: &LushtextEditorPage) -> i32 {
    let source_map = minimap_source_map(page);
    let view = page.source_view();
    let (top_iter, _) = view.line_at_y(view.visible_rect().y());
    let in_map = source_map.iter_location(&top_iter);
    let (_, line_y) =
        source_map.buffer_to_window_coords(gtk4::TextWindowType::Widget, in_map.x(), in_map.y());
    let mut child = source_map.first_child();
    while let Some(widget) = child {
        if widget.type_().name() == "GtkSourceMapSlider" {
            let bounds = widget
                .compute_bounds(&source_map)
                .expect("the native slider has bounds in its map");
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a slider coordinate inside a map a few hundred pixels tall"
            )]
            let slider_y = bounds.y().round() as i32;
            return slider_y - line_y;
        }
        child = widget.next_sibling();
    }
    panic!("the source map has no native slider");
}

#[test]
fn test_minimap_native_slider_covers_the_visible_text_with_an_overscroll_margin() {
    // GtkSourceView 5.22 places the slider from the views' content heights,
    // margins included (GTK axiom A106): the editor's end-of-document overscroll
    // margin copied 1:1 onto the map drew the slider below the visible text
    // (`minimap-sidebar-mid` visual geometry, red on GTK 4.24 before the fix).
    ensure_gtk_init();
    let settings = enable_minimap_for_tests(false);
    settings
        .set_boolean(keys::WORD_WRAP, false)
        .expect("disable word wrap");
    let page = LushtextEditorPage::new();
    page.buffer()
        .set_text(&minimap_test_document(2_000, &[], &[]));
    let _window = present_editor_page_with_size(&page, 1000, 700);
    wait_for_minimap_ready(&page);
    assert!(
        page.source_view().bottom_margin() > 100,
        "precondition: the editor carries an end-of-document overscroll margin ({})",
        page.source_view().bottom_margin()
    );
    // Let the first layout and minimap reflow settle (a reflow that began at
    // the top re-anchors the top), then scroll through the insert mark,
    // re-requested until the line is shown and stays shown.
    flush_after_delay(Duration::from_millis(500));
    let buffer = page.buffer();
    buffer.place_cursor(&buffer.iter_at_line(1_000).expect("mid-document line"));
    wait_until(Duration::from_secs(10), || {
        page.source_view()
            .scroll_to_mark(&buffer.get_insert(), 0.0, true, 0.0, 0.5);
        flush_after_delay(Duration::from_millis(100));
        page.source_view().visible_rect().y() > 10_000
    });
    flush_after_delay(Duration::from_millis(250));
    wait_for_minimap_ready(&page);
    flush_after_delay(Duration::from_millis(150));
    assert!(
        page.source_view().visible_rect().y() > 10_000,
        "precondition: the editor stays scrolled to the middle ({:?})",
        page.source_view().visible_rect()
    );
    let offset = native_slider_offset_from_visible_text(&page);
    // The map keeps its own 5 px top inset (`MINIMAP_TOP_CONTENT_MARGIN`)
    // where the editor has a 6 px one, so on GtkSourceView 5.22 the slider
    // sits that inset minus the editor's scaled inset (about 4 px) above the
    // text: a constant residual, not the margin-proportional drift.
    assert!(
        offset.abs() <= 5,
        "the native slider must cover the map's drawing of the visible text: offset {offset} px, \
         editor margins {}/{}, map margins {}/{}, editor visible {:?}",
        page.source_view().top_margin(),
        page.source_view().bottom_margin(),
        minimap_source_map(&page).top_margin(),
        minimap_source_map(&page).bottom_margin(),
        page.source_view().visible_rect(),
    );
}

/// Present a 2,000-line unwrapped document at the top, minimap shown, every
/// first-layout reflow settled.
fn present_settled_minimap_document() -> (LushtextEditorPage, gtk4::ApplicationWindow, gio::Settings)
{
    let settings = enable_minimap_for_tests(false);
    settings
        .set_boolean(keys::WORD_WRAP, false)
        .expect("disable word wrap");
    let page = LushtextEditorPage::new();
    page.buffer()
        .set_text(&minimap_test_document(2_000, &[], &[]));
    let window = present_editor_page_with_size(&page, 1000, 700);
    wait_for_minimap_ready(&page);
    flush_after_delay(Duration::from_millis(800));
    // The first layout's own width bursts must be over: a test that acts
    // while one is still pending shares its pause and its scroll flag, so on
    // a loaded host its action could land in a burst the test did not open.
    wait_until(Duration::from_secs(10), || {
        !page.minimap_evidence().reflow_settle_pending
    });
    assert_rests_at_lower(&page, "precondition: presented at the top");
    (page, window, settings)
}

/// Assert that `page`'s vertical value rests at `lower`, within the rest
/// state's 0.5 px edge epsilon (`gtk_lush_viewport::rests_at_lower`): a pixel
/// tolerance such as `visible_rect().y() < 10` let a view resting 8 px below
/// its top pass, with its top-anchor repair disarmed
/// (`diagnose-ci-only-reflow-guard-failure`).
fn assert_rests_at_lower(page: &LushtextEditorPage, what: &str) {
    let adjustment = page.source_view().vadjustment().expect("vadjustment");
    assert!(
        (adjustment.value() - adjustment.lower()).abs() <= 0.5,
        "{what}: vertical value {} is not at lower {} ({:?})",
        adjustment.value(),
        adjustment.lower(),
        page.source_view().visible_rect()
    );
}

/// Hide (or show) the minimap and wait until the editor's width changed. The
/// burst it opened may already have settled on a slow host: a test that must
/// act inside the burst uses [`act_during_minimap_width_reflow`].
fn open_minimap_width_reflow(page: &LushtextEditorPage, settings: &gio::Settings, show: bool) {
    let width_before = page.source_view().visible_rect().width();
    settings
        .set_boolean(keys::SHOW_MINIMAP, show)
        .expect("toggle the minimap");
    wait_until(Duration::from_secs(5), || {
        page.source_view().visible_rect().width() != width_before
    });
}

/// Hide the minimap and wait until the width reflow burst that opened has
/// settled, so the next test step opens its own burst by showing it.
///
/// The D2 tests open their burst by *showing* the minimap: while it is hidden,
/// every minimap refresh cancels a pending reflow settle
/// (`run_minimap_refresh` clears it before syncing the retired map), and on a
/// starved host the hide's own deferred refresh landed after the width change
/// and cancelled the burst the test was acting in (`restore-main-ci` stage 4;
/// the trace showed no settle at all).
fn hide_minimap_and_settle(page: &LushtextEditorPage, settings: &gio::Settings) {
    open_minimap_width_reflow(page, settings, false);
    flush_after_delay(Duration::from_millis(300));
    wait_until(Duration::from_secs(10), || {
        !page.minimap_evidence().reflow_settle_pending
    });
}

/// Wait until the passive width reflow burst has settled (its settle ran, or
/// a refresh cancelled it), then drain what the settle queued. A fixed 600 ms
/// was the earlier wait; CI's runners are slow enough that a burst can still
/// be pending after it.
fn settle_width_reflow(page: &LushtextEditorPage) {
    wait_until(Duration::from_secs(10), || {
        !page.minimap_evidence().reflow_settle_pending
    });
    flush_after_delay(Duration::from_millis(100));
}

/// Record every vertical `changed` and `value-changed` from now on, marking a
/// `value-changed` to a value no `changed` carried (the scroll signature,
/// ledger A112), for a failure message.
fn record_vertical_emissions(page: &LushtextEditorPage) -> Rc<RefCell<Vec<String>>> {
    let adjustment = page.source_view().vadjustment().expect("vadjustment");
    let log: Rc<RefCell<Vec<String>>> = Rc::default();
    let carried = Rc::new(Cell::new(adjustment.value()));
    adjustment.connect_changed({
        let log = Rc::clone(&log);
        let carried = Rc::clone(&carried);
        move |adjustment| {
            carried.set(adjustment.value());
            log.borrow_mut().push(format!(
                "C({:.0},u{:.0},p{:.0})",
                adjustment.value(),
                adjustment.upper(),
                adjustment.page_size()
            ));
        }
    });
    adjustment.connect_value_changed({
        let log = Rc::clone(&log);
        move |adjustment| {
            let bare = (adjustment.value() - carried.get()).abs() > 0.5;
            log.borrow_mut().push(format!(
                "V({:.0}{})",
                adjustment.value(),
                if bare { ",bare" } else { "" }
            ));
        }
    });
    log
}

/// Narrow (or widen back) the editor by `delta` px through its scrolled
/// window's end margin, a passive width reflow with the minimap left shown.
fn shift_editor_width(page: &LushtextEditorPage, delta: i32) {
    let width_before = page.source_view().visible_rect().width();
    let scroller = page
        .source_view()
        .parent()
        .and_downcast::<gtk4::ScrolledWindow>()
        .expect("the editor view scrolls in a GtkScrolledWindow");
    scroller.set_margin_end(scroller.margin_end() + delta);
    wait_until(Duration::from_secs(5), || {
        page.source_view().visible_rect().width() != width_before
    });
}

/// A one-shot test step run against the editor page.
type PageAction = Box<dyn FnOnce(&LushtextEditorPage)>;

/// Hide (or show) the minimap and run `action` right after the passive width
/// reflow burst the toggle opens (none may be pending before it): from a
/// high-priority idle queued by the first horizontal page-size change, which
/// the editor's own `changed` handler (connected first) has already turned
/// into a pending settle. Waiting for the width change and acting afterwards
/// let a slow runner's main-loop drain run the 150 ms settle before the test
/// acted, so the CI run of the configure guard saw no burst at all
/// (`restore-main-ci` stage 4). Returns once `action` ran, asserting the burst
/// was still pending then.
fn act_during_minimap_width_reflow(
    page: &LushtextEditorPage,
    settings: &gio::Settings,
    show: bool,
    action: impl FnOnce(&LushtextEditorPage) + 'static,
) {
    act_during_width_reflow(
        page,
        || {
            settings
                .set_boolean(keys::SHOW_MINIMAP, show)
                .expect("toggle the minimap");
        },
        action,
    );
}

/// Run `open`, which must change the editor's width, and run `action` right
/// after the passive width reflow burst it opens, as
/// [`act_during_minimap_width_reflow`] does for a minimap toggle.
fn act_during_width_reflow(
    page: &LushtextEditorPage,
    open: impl FnOnce(),
    action: impl FnOnce(&LushtextEditorPage) + 'static,
) {
    let hadjustment = page.source_view().hadjustment().expect("hadjustment");
    let page_size_before = hadjustment.page_size();
    let pending_at_action: Rc<Cell<Option<bool>>> = Rc::default();
    let action: Rc<RefCell<Option<PageAction>>> = Rc::new(RefCell::new(Some(Box::new(action))));
    let handler_id = hadjustment.connect_changed({
        let page_weak = page.downgrade();
        let pending_at_action = Rc::clone(&pending_at_action);
        move |adjustment| {
            if (adjustment.page_size() - page_size_before).abs() <= 0.5 {
                return;
            }
            let Some(action) = action.borrow_mut().take() else {
                return;
            };
            let page_weak = page_weak.clone();
            let pending_at_action = Rc::clone(&pending_at_action);
            let mut action = Some(action);
            glib::idle_add_local_full(glib::Priority::HIGH, move || {
                if let (Some(page), Some(action)) = (page_weak.upgrade(), action.take()) {
                    pending_at_action.set(Some(page.minimap_evidence().reflow_settle_pending));
                    action(&page);
                }
                glib::ControlFlow::Break
            });
        }
    });
    assert!(
        !page.minimap_evidence().reflow_settle_pending,
        "precondition: no width reflow burst is pending before the test opens one"
    );
    open();
    wait_until(Duration::from_secs(5), || pending_at_action.get().is_some());
    hadjustment.disconnect(handler_id);
    assert_eq!(
        pending_at_action.get(),
        Some(true),
        "precondition: the action ran while the width reflow burst was pending"
    );
}

/// `restore-main-ci` D2, the CI flake of
/// `test_minimap_native_slider_covers_the_visible_text_with_an_overscroll_margin`:
/// a scroll made while a passive width reflow burst is pending must survive
/// the burst's settle. The settle's top-anchor repair moved the view back to
/// the top (`y = -6`), because the rest state still said "at top": it was
/// paused for the whole burst, so it never saw the scroll.
#[test]
fn test_a_scroll_during_a_passive_width_reflow_survives_the_settle() {
    ensure_gtk_init();
    let (page, _window, settings) = present_settled_minimap_document();
    // Whether the burst was still pending when the mark scroll landed (it
    // lands in the view's next allocation, a frame after the request).
    let pending_at_landing: Rc<Cell<Option<bool>>> = Rc::default();
    let vadjustment = page.source_view().vadjustment().expect("vadjustment");
    let landing_handler = vadjustment.connect_value_changed({
        let page_weak = page.downgrade();
        let pending_at_landing = Rc::clone(&pending_at_landing);
        move |adjustment| {
            if pending_at_landing.get().is_none()
                && adjustment.value() - adjustment.lower() > 10_000.0
                && let Some(page) = page_weak.upgrade()
            {
                pending_at_landing.set(Some(page.minimap_evidence().reflow_settle_pending));
            }
        }
    });
    hide_minimap_and_settle(&page, &settings);
    act_during_minimap_width_reflow(&page, &settings, true, |page| {
        let buffer = page.buffer();
        buffer.place_cursor(&buffer.iter_at_line(1_000).expect("mid-document line"));
        page.source_view()
            .scroll_to_mark(&buffer.get_insert(), 0.0, true, 0.0, 0.5);
    });
    wait_until(Duration::from_secs(10), || {
        pending_at_landing.get().is_some()
    });
    vadjustment.disconnect(landing_handler);
    assert_eq!(
        pending_at_landing.get(),
        Some(true),
        "precondition: the scroll landed while the width reflow burst was pending"
    );
    settle_width_reflow(&page);
    let rect = page.source_view().visible_rect();
    assert!(
        rect.y() > 10_000,
        "a scroll made during a passive width reflow was undone ({rect:?})"
    );
}

/// A scroll kept through one settle stays kept: the settle re-records the
/// rest state, so neither the next width reflow's top-anchor repair nor the
/// next height-only change's top-edge clamp reads the stale "at top" the
/// paused burst left behind (`restore-main-ci` D2, "A kept scroll survives
/// later reflows").
///
/// The scroll here is one `set_value` during the burst (a scrollbar drag or
/// an application scroll), not `scroll_to_mark`: the mark scroll keeps
/// refining its value after the burst settles, and that later `value-changed`
/// would record the rest state by itself, hiding a missing re-record.
#[test]
fn test_a_kept_reflow_scroll_survives_later_reflows() {
    ensure_gtk_init();
    let (page, _window, settings) = present_settled_minimap_document();
    hide_minimap_and_settle(&page, &settings);
    act_during_minimap_width_reflow(&page, &settings, true, |page| {
        let adjustment = page.source_view().vadjustment().expect("vadjustment");
        adjustment.set_value(adjustment.lower() + 20_000.0);
    });
    settle_width_reflow(&page);
    assert!(
        page.source_view().visible_rect().y() > 10_000,
        "precondition: the scroll survived its own burst ({:?})",
        page.source_view().visible_rect()
    );

    // A later width reflow, with no scroll in it (the minimap stays shown,
    // so no refresh cancels its settle).
    shift_editor_width(&page, 120);
    settle_width_reflow(&page);
    let rect = page.source_view().visible_rect();
    shift_editor_width(&page, -120);
    flush_after_delay(Duration::from_millis(300));
    assert!(
        rect.y() > 10_000,
        "a later width reflow undid the kept scroll ({rect:?})"
    );

    // A later height-only change: the view loses 120 px of height.
    let height_before = page.source_view().visible_rect().height();
    let scroller = page
        .source_view()
        .parent()
        .and_downcast::<gtk4::ScrolledWindow>()
        .expect("the editor view scrolls in a GtkScrolledWindow");
    scroller.set_margin_bottom(scroller.margin_bottom() + 120);
    wait_until(Duration::from_secs(5), || {
        page.source_view().visible_rect().height() != height_before
    });
    settle_width_reflow(&page);
    let rect = page.source_view().visible_rect();
    scroller.set_margin_bottom(scroller.margin_bottom() - 120);
    assert!(
        rect.y() > 10_000,
        "a later height-only change undid the kept scroll ({rect:?})"
    );
}

/// A kept scroll survives later reflows with the minimap hidden too. While
/// it is hidden, a minimap refresh (here closing the search bar, which runs
/// one synchronously) used to cancel the pending reflow settle and drop its
/// pause, so the settle that re-records the rest state after a scroll made
/// during the burst never ran: the rest state still said "at top", and the
/// next width reflow's settle snapped the view back (`restore-main-ci`
/// stage 4, design R8).
#[test]
fn test_a_kept_reflow_scroll_survives_a_minimap_refresh_while_hidden() {
    ensure_gtk_init();
    let (page, _window, settings) = present_settled_minimap_document();
    hide_minimap_and_settle(&page, &settings);
    let scroller = page
        .source_view()
        .parent()
        .and_downcast::<gtk4::ScrolledWindow>()
        .expect("the editor view scrolls in a GtkScrolledWindow");
    act_during_width_reflow(
        &page,
        || scroller.set_margin_end(scroller.margin_end() + 120),
        |page| {
            let adjustment = page.source_view().vadjustment().expect("vadjustment");
            adjustment.set_value(adjustment.lower() + 20_000.0);
            page.hide_search();
        },
    );
    settle_width_reflow(&page);
    assert!(
        page.source_view().visible_rect().y() > 10_000,
        "precondition: the scroll survived its own burst ({:?})",
        page.source_view().visible_rect()
    );

    // A later width reflow, with no scroll in it.
    shift_editor_width(&page, -120);
    settle_width_reflow(&page);
    let rect = page.source_view().visible_rect();
    assert!(
        rect.y() > 10_000,
        "a later width reflow undid the kept scroll ({rect:?})"
    );

    // A later height-only change.
    let height_before = page.source_view().visible_rect().height();
    scroller.set_margin_bottom(scroller.margin_bottom() + 120);
    wait_until(Duration::from_secs(5), || {
        page.source_view().visible_rect().height() != height_before
    });
    settle_width_reflow(&page);
    let rect = page.source_view().visible_rect();
    scroller.set_margin_bottom(scroller.margin_bottom() - 120);
    settings
        .set_boolean(keys::SHOW_MINIMAP, true)
        .expect("restore minimap");
    assert!(
        rect.y() > 10_000,
        "a later height-only change undid the kept scroll ({rect:?})"
    );
}

/// The top-anchor repair a kept scroll must not disable: at the top, a
/// reallocation during a width reflow burst that leaves a preserved offset is
/// still undone at the settle. GTK delivers that offset through
/// `gtk_adjustment_configure` together with the bounds the rewrap changed
/// (`changed` already carrying the value, then `value-changed`, ledger A112),
/// which is what the test does: on GTK 4.24 no
/// editor-page test or minimap visual case reached this repair, so it is
/// emulated (`restore-main-ci` 2.1b).
#[test]
fn test_a_reallocation_offset_at_the_top_is_still_repaired_after_a_reflow() {
    ensure_gtk_init();
    let (page, _window, settings) = present_settled_minimap_document();
    hide_minimap_and_settle(&page, &settings);
    // Read where the offset left the view inside the action: on a starved
    // host the settle can already have repaired it by the time the helper
    // returns, which is the behaviour under test, not a broken precondition.
    let offset_y = Rc::new(Cell::new(0));
    let emissions = record_vertical_emissions(&page);
    act_during_minimap_width_reflow(&page, &settings, true, {
        let offset_y = Rc::clone(&offset_y);
        move |page| {
            let adjustment = page.source_view().vadjustment().expect("vadjustment");
            // A rewrap reconfigures the bounds and the value together.
            adjustment.configure(
                adjustment.lower() + 120.0,
                adjustment.lower(),
                adjustment.upper() + 240.0,
                adjustment.step_increment(),
                adjustment.page_increment(),
                adjustment.page_size(),
            );
            offset_y.set(page.source_view().visible_rect().y());
        }
    });
    assert!(
        offset_y.get() > 100,
        "precondition: the reallocation left an offset ({} px)",
        offset_y.get()
    );
    settle_width_reflow(&page);
    let rect = page.source_view().visible_rect();
    let adjustment = page.source_view().vadjustment().expect("vadjustment");
    assert!(
        (adjustment.value() - adjustment.lower()).abs() <= 0.5,
        "the settle must restore the top a reallocation offset moved ({rect:?}, value {}, \
         lower {}); settle pending {}, vertical emissions {}",
        adjustment.value(),
        adjustment.lower(),
        page.minimap_evidence().reflow_settle_pending,
        emissions.borrow().join(" ")
    );
}

#[test]
fn test_minimap_native_viewport_effect_projects_inside_source_map() {
    ensure_gtk_init();
    let settings = enable_minimap_for_tests(false);
    settings
        .set_boolean(keys::WORD_WRAP, false)
        .expect("disable word wrap");
    let page = LushtextEditorPage::new();
    page.buffer()
        .set_text(&minimap_test_document(120, &[], &[]));
    let _window = present_editor_page_with_size(&page, 1000, 700);
    wait_for_minimap_ready(&page);

    let source_map = minimap_source_map(&page);
    let map_width = f64::from(source_map.width());
    let map_height = f64::from(source_map.height());
    // GtkSourceMap draws its native slider from a private CSS node that can
    // extend a little beyond the text projection; keep the assertion about the
    // native effect's historical geometry, not an app-owned replacement.
    let native_slider_outset = 13.0;
    let viewport_bounds = page
        .minimap_evidence()
        .viewport_bounds
        .expect("visible minimap should project native viewport bounds");

    assert!(
        viewport_bounds.width > 0.0 && viewport_bounds.height > 0.0,
        "native viewport bounds should be positive: {viewport_bounds:?}"
    );
    assert!(
        viewport_bounds.x >= -native_slider_outset - 0.5,
        "native viewport should not start left of the source map: {viewport_bounds:?}, map_width={map_width}"
    );
    assert!(
        viewport_bounds.x + viewport_bounds.width <= map_width + native_slider_outset + 0.5,
        "native viewport should not extend right of the source map: {viewport_bounds:?}, map_width={map_width}"
    );
    assert!(
        viewport_bounds.y >= -0.5,
        "native viewport should not start above the source map: {viewport_bounds:?}, map_height={map_height}"
    );
    // Use a loose upper bound: the regression made the viewport nearly
    // full-height, while valid GTK font/theme differences stay well below this.
    assert!(
        viewport_bounds.height < map_height * 0.75,
        "long-document native viewport should not cover almost the whole minimap: {viewport_bounds:?}, map_height={map_height}"
    );
}

#[test]
fn test_minimap_viewport_top_delta_to_first_content_row_survives_width_changes() {
    fn projected_top_delta(width: i32) -> f64 {
        let settings = enable_minimap_for_tests(false);
        settings
            .set_boolean(keys::WORD_WRAP, false)
            .expect("disable word wrap");
        let page = LushtextEditorPage::new();
        page.buffer()
            .set_text(&minimap_test_document(140, &[], &[]));
        let _window = present_editor_page_with_size(&page, width, 700);
        wait_for_minimap_ready(&page);

        let viewport = page
            .minimap_evidence()
            .viewport_bounds
            .expect("visible minimap should project viewport bounds");
        let content = page
            .minimap_evidence()
            .first_content_row_bounds
            .expect("visible minimap should project first content row");
        viewport.y - content.y
    }

    ensure_gtk_init();
    let narrow_delta = projected_top_delta(900);
    let wide_delta = projected_top_delta(1300);

    // Allow half a logical pixel for GTK's fractional allocation and rounding.
    assert!(
        (narrow_delta - wide_delta).abs() <= 0.5,
        "viewport top should keep the same content-row anchor delta across widths: narrow={narrow_delta}, wide={wide_delta}"
    );
}

#[test]
fn test_minimap_native_viewport_effect_reprojects_after_mid_file_scroll() {
    ensure_gtk_init();
    let settings = enable_minimap_for_tests(false);
    settings
        .set_boolean(keys::WORD_WRAP, false)
        .expect("disable word wrap");
    let page = LushtextEditorPage::new();
    page.buffer()
        .set_text(&minimap_test_document(260, &[], &[]));
    let _window = present_editor_page_with_size(&page, 1000, 700);
    wait_for_minimap_ready(&page);

    let top_bounds = page
        .minimap_evidence()
        .viewport_bounds
        .expect("top-of-file viewport should project");
    let buffer = page.buffer();
    let mid_iter = buffer
        .iter_at_line(180)
        .expect("mid-file line should exist in the minimap fixture");
    buffer.place_cursor(&mid_iter);
    page.source_view()
        .scroll_to_mark(&buffer.get_insert(), 0.0, true, 0.0, 0.0);
    // `scroll_to_mark` updates adjustments asynchronously through the GTK main
    // loop, so this waits on a frame clock rather than on a synchronous UI flip.
    // That is the generous-budget class: 3s was enough in isolation but failed
    // once under parallel load, which is a mis-budgeted wait rather than a
    // machine problem.
    flush_after_delay(std::time::Duration::from_millis(100));
    wait_until(std::time::Duration::from_secs(10), || {
        page.source_view().visible_rect().y() > 0
            && page
                .minimap_evidence()
                .viewport_bounds
                .is_some_and(|bounds| bounds.y > top_bounds.y + 1.0)
    });

    let source_map = minimap_source_map(&page);
    let map_height = f64::from(source_map.height());
    let scrolled_bounds = page
        .minimap_evidence()
        .viewport_bounds
        .expect("mid-file viewport should project");

    assert!(
        scrolled_bounds.y >= -0.5 && scrolled_bounds.bottom() <= map_height + 0.5,
        "mid-file native viewport should remain inside source-map bounds: {scrolled_bounds:?}, map_height={map_height}"
    );
    // Use the same loose anti-regression bound as the top-of-file projection:
    // this catches full-height projection failures without overfitting pixels.
    assert!(
        scrolled_bounds.height < map_height * 0.75,
        "mid-file native viewport should remain a visible-window slice, not the full minimap: {scrolled_bounds:?}, map_height={map_height}"
    );
}

#[test]
fn test_editor_page_adds_dynamic_eof_overscroll_after_allocation() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let _window = present_editor_page(&page);

    wait_until(std::time::Duration::from_secs(2), || {
        page.source_view().bottom_margin() > 6
    });

    let visible_rect = page.source_view().visible_rect();
    #[expect(
        clippy::cast_possible_truncation,
        reason = "The test mirrors the production overscroll rounding from a GTK-provided i32 visible height"
    )]
    let expected_margin = ((f64::from(visible_rect.height()) * 0.75).round() as i32).max(6);

    assert_eq!(page.source_view().bottom_margin(), expected_margin);
}

#[test]
fn test_minimap_source_map_inherits_dynamic_eof_tail_geometry() {
    ensure_gtk_init();
    // A hidden minimap has no map instance: the refresh retires it (ledger
    // A45) and builds a fresh one when it is shown, so enable it and read the
    // live map on every poll rather than the one built at construction.
    let _settings = enable_minimap_for_tests(false);
    let page = LushtextEditorPage::new();
    let _window = present_editor_page(&page);

    // Width-reflow bursts pin minimap geometry sync until the viewport
    // settles, so wait for the map to actually mirror the editor's dynamic
    // EOF margin instead of accepting the first margin above the baseline.
    // From GtkSourceView 5.22 the map carries the margin scaled by its text
    // scale rather than copied (GTK axiom A106).
    wait_until(std::time::Duration::from_secs(5), || {
        let editor_margin = page.source_view().bottom_margin();
        editor_margin > 6
            && page.minimap_source_map_widget().is_some_and(|map| {
                expected_source_map_bottom_margin(page.source_view(), &map)
                    .is_some_and(|expected| expected > 6 && map.bottom_margin() == expected)
            })
    });

    let source_map = minimap_source_map(&page);
    assert_eq!(
        Some(source_map.bottom_margin()),
        expected_source_map_bottom_margin(page.source_view(), &source_map)
    );
    assert!(source_map.bottom_margin() > 6);
}

#[test]
fn test_minimap_search_markers_stop_before_dynamic_eof_tail() {
    ensure_gtk_init();
    let _settings = enable_minimap_for_tests(false);
    let page = LushtextEditorPage::new();
    page.buffer()
        .set_text(&minimap_test_document(80, &[0, 24, 79], &[]));
    let _window = present_editor_page(&page);
    wait_for_minimap_ready(&page);

    show_search_and_wait_for_minimap_marker(&page, "needle");

    let content_bottom = source_map_content_bottom(&page);
    let strip_height = f64::from(minimap_marker_strip(&page).height());
    assert!(
        content_bottom + 1.0 < strip_height,
        "test needs a visible blank EOF tail: content bottom {content_bottom}, strip {strip_height}"
    );

    let bounds = assert_marker_bounds_within_source_content(&page, MinimapMarkerKind::Search);
    assert!(
        bounds
            .iter()
            .any(|bound| (content_bottom - bound.bottom).abs() <= 0.5),
        "a match on the last real line should project to the content bottom, not the strip bottom: {bounds:?}"
    );
}

#[test]
fn test_minimap_all_marker_kinds_share_source_map_content_boundary() {
    ensure_gtk_init();
    let _settings = enable_minimap_for_tests(true);
    let page = LushtextEditorPage::new();
    page.buffer()
        .set_text(&minimap_test_document(90, &[89], &[89]));
    let _window = present_editor_page(&page);
    wait_for_minimap_ready(&page);

    let line = page.buffer().iter_at_line(89).expect("line 89");
    page.buffer().place_cursor(&line);
    let _ = page.toggle_bookmark_at_cursor();
    show_search_and_wait_for_minimap_marker(&page, "needle");

    wait_until(std::time::Duration::from_secs(2), || {
        page.minimap_marker_count(MinimapMarkerKind::Bookmark) > 0
            && page.minimap_marker_count(MinimapMarkerKind::Modified) > 0
            && page.minimap_marker_count(MinimapMarkerKind::LongLine) > 0
    });

    for kind in [
        MinimapMarkerKind::Bookmark,
        MinimapMarkerKind::Search,
        MinimapMarkerKind::Modified,
        MinimapMarkerKind::LongLine,
    ] {
        assert_marker_bounds_within_source_content(&page, kind);
    }
}

#[test]
fn test_minimap_search_marker_bounds_clear_when_search_closes() {
    ensure_gtk_init();
    let _settings = enable_minimap_for_tests(false);
    let page = LushtextEditorPage::new();
    page.buffer()
        .set_text(&minimap_test_document(70, &[5, 35, 69], &[]));
    let _window = present_editor_page(&page);
    wait_for_minimap_ready(&page);

    show_search_and_wait_for_minimap_marker(&page, "needle");
    assert_marker_bounds_within_source_content(&page, MinimapMarkerKind::Search);

    page.hide_search();
    wait_until(std::time::Duration::from_secs(2), || {
        page.minimap_marker_count(MinimapMarkerKind::Search) == 0
            && page
                .minimap_marker_bounds(MinimapMarkerKind::Search)
                .is_empty()
    });
}

#[test]
fn test_minimap_modified_bounds_clear_after_save_and_reproject_after_later_edit() {
    ensure_gtk_init();
    let _settings = enable_minimap_for_tests(false);
    let page = LushtextEditorPage::new();
    let temp = tempfile::NamedTempFile::new().expect("temp file");
    page.set_file_path(temp.path());
    page.buffer().set_text(&minimap_test_document(75, &[], &[]));
    let _window = present_editor_page(&page);
    wait_for_minimap_ready(&page);

    wait_until(std::time::Duration::from_secs(2), || {
        !page
            .minimap_marker_bounds(MinimapMarkerKind::Modified)
            .is_empty()
    });
    assert_marker_bounds_within_source_content(&page, MinimapMarkerKind::Modified);

    let done = Rc::new(Cell::new(false));
    let done_clone = done.clone();
    page.save_file_async(move |result| {
        result.expect("save should succeed");
        done_clone.set(true);
    });
    wait_until(std::time::Duration::from_secs(2), || done.get());
    wait_until(std::time::Duration::from_secs(2), || {
        page.minimap_marker_count(MinimapMarkerKind::Modified) == 0
            && page
                .minimap_marker_bounds(MinimapMarkerKind::Modified)
                .is_empty()
    });

    let buffer = page.buffer();
    let mut iter = buffer.iter_at_line(40).expect("line 40");
    buffer.insert(&mut iter, " changed");
    wait_until(std::time::Duration::from_secs(2), || {
        !page
            .minimap_marker_bounds(MinimapMarkerKind::Modified)
            .is_empty()
    });
    assert_marker_bounds_within_source_content(&page, MinimapMarkerKind::Modified);
}

#[test]
fn test_minimap_long_line_toggle_preserves_other_projected_markers() {
    ensure_gtk_init();
    let settings = enable_minimap_for_tests(true);
    let page = LushtextEditorPage::new();
    page.buffer()
        .set_text(&minimap_test_document(85, &[42, 84], &[84]));
    let _window = present_editor_page(&page);
    wait_for_minimap_ready(&page);

    let line = page.buffer().iter_at_line(84).expect("line 84");
    page.buffer().place_cursor(&line);
    let _ = page.toggle_bookmark_at_cursor();
    show_search_and_wait_for_minimap_marker(&page, "needle");
    wait_until(std::time::Duration::from_secs(2), || {
        !page
            .minimap_marker_bounds(MinimapMarkerKind::LongLine)
            .is_empty()
    });

    let search_before =
        assert_marker_bounds_within_source_content(&page, MinimapMarkerKind::Search);
    let bookmark_before =
        assert_marker_bounds_within_source_content(&page, MinimapMarkerKind::Bookmark);

    settings
        .set_boolean(keys::MINIMAP_LONG_LINE_MARKERS_VISIBLE, false)
        .expect("disable long-line minimap markers");
    wait_until(std::time::Duration::from_secs(2), || {
        page.minimap_marker_count(MinimapMarkerKind::LongLine) == 0
            && page
                .minimap_marker_bounds(MinimapMarkerKind::LongLine)
                .is_empty()
    });

    let search_after = assert_marker_bounds_within_source_content(&page, MinimapMarkerKind::Search);
    let bookmark_after =
        assert_marker_bounds_within_source_content(&page, MinimapMarkerKind::Bookmark);
    assert_eq!(search_before.len(), search_after.len());
    assert_eq!(bookmark_before.len(), bookmark_after.len());
    assert!(
        (search_before[0].top - search_after[0].top).abs() < 1.0,
        "search marker should keep its projected alignment after long-line toggle"
    );
    assert!(
        (bookmark_before[0].bottom - bookmark_after[0].bottom).abs() < 1.0,
        "bookmark marker should keep its projected alignment after long-line toggle"
    );
}

#[test]
fn test_minimap_marker_projection_refreshes_after_taller_allocation() {
    ensure_gtk_init();
    let _settings = enable_minimap_for_tests(false);
    let page = LushtextEditorPage::new();
    page.buffer()
        .set_text(&minimap_test_document(80, &[79], &[]));
    let window = present_editor_page_with_size(&page, 1000, 520);
    wait_for_minimap_ready(&page);

    show_search_and_wait_for_minimap_marker(&page, "needle");
    let initial_strip_height = minimap_marker_strip(&page).height();
    let initial_tail = f64::from(initial_strip_height) - source_map_content_bottom(&page);
    assert_marker_bounds_within_source_content(&page, MinimapMarkerKind::Search);

    window.set_size_request(1000, 900);
    window.queue_resize();
    wait_until(std::time::Duration::from_secs(2), || {
        minimap_marker_strip(&page).height() > initial_strip_height + 80
    });
    wait_until(std::time::Duration::from_secs(2), || {
        !page
            .minimap_marker_bounds(MinimapMarkerKind::Search)
            .is_empty()
    });

    let resized_tail =
        f64::from(minimap_marker_strip(&page).height()) - source_map_content_bottom(&page);
    assert!(
        resized_tail > initial_tail + 40.0,
        "taller allocation should expose more EOF tail while markers remain content-bound"
    );
    assert_marker_bounds_within_source_content(&page, MinimapMarkerKind::Search);
}

#[test]
fn test_minimap_markers_remain_content_bound_with_word_wrap_disabled() {
    ensure_gtk_init();
    let settings = enable_minimap_for_tests(false);
    settings
        .set_boolean(keys::WORD_WRAP, false)
        .expect("disable word wrap");
    let page = LushtextEditorPage::new();
    page.buffer()
        .set_text(&minimap_test_document(80, &[10, 40, 79], &[40]));
    let _window = present_editor_page(&page);
    wait_for_minimap_ready(&page);

    assert_eq!(page.source_view().wrap_mode(), gtk4::WrapMode::None);
    assert_eq!(minimap_source_map(&page).wrap_mode(), gtk4::WrapMode::None);
    show_search_and_wait_for_minimap_marker(&page, "needle");
    assert_marker_bounds_within_source_content(&page, MinimapMarkerKind::Search);
}

#[test]
fn test_default_equals_new() {
    ensure_gtk_init();
    // Verify Default impl works (it delegates to new())
    let _page: LushtextEditorPage = LushtextEditorPage::default();
}

#[test]
fn test_bookmark_toggle_and_navigation() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let buffer = page.buffer();
    buffer.set_text("one\ntwo\nthree\nfour\nfive\n");

    let line_two = buffer
        .iter_at_line(1)
        .expect("expected operation to succeed");
    buffer.place_cursor(&line_two);
    assert_eq!(
        page.toggle_bookmark_at_cursor(),
        BookmarkToggleState::Added(1)
    );

    let line_five = buffer
        .iter_at_line(4)
        .expect("expected operation to succeed");
    buffer.place_cursor(&line_five);
    assert_eq!(
        page.toggle_bookmark_at_cursor(),
        BookmarkToggleState::Added(4)
    );

    assert_eq!(
        page.bookmark_records()
            .into_iter()
            .map(|bookmark| bookmark.line)
            .collect::<Vec<_>>(),
        vec![
            lushtext_model::values::LineIndex::new(1),
            lushtext_model::values::LineIndex::new(4),
        ]
    );

    let line_one = buffer
        .iter_at_line(0)
        .expect("expected operation to succeed");
    buffer.place_cursor(&line_one);
    let jumped = page
        .navigate_bookmark(BookmarkNavigationDirection::Next)
        .expect("expected operation to succeed");
    assert_eq!(jumped.line, lushtext_model::values::LineIndex::new(1));
    assert_eq!(page.cursor_position().0, 1);

    let wrapped = page
        .navigate_bookmark(BookmarkNavigationDirection::Previous)
        .expect("expected operation to succeed");
    assert_eq!(wrapped.line, lushtext_model::values::LineIndex::new(4));
    assert_eq!(page.cursor_position().0, 4);
}

#[test]
fn test_bookmark_edit_moves_existing_id_across_lines() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let buffer = page.buffer();
    buffer.set_text("one\ntwo\nthree\nfour\nfive");

    let line_three = buffer.iter_at_line(2).expect("line three");
    buffer.place_cursor(&line_three);
    assert_eq!(
        page.toggle_bookmark_at_cursor(),
        BookmarkToggleState::Added(2)
    );

    let bookmark_id = page.bookmark_records()[0].id.clone();
    let outcome = page
        .update_bookmark(&bookmark_id, Some("  Last line  ".to_string()), 5)
        .expect("move to last line");
    assert_eq!(outcome.line, 4);
    let updated = page.bookmark_at_line(4).expect("moved bookmark");
    assert_eq!(updated.id, bookmark_id);
    assert_eq!(updated.label.as_deref(), Some("Last line"));
    assert_eq!(
        page.bookmark_at_line(4).map(|bookmark| bookmark.id),
        Some(bookmark_id.clone())
    );

    let outcome = page
        .update_bookmark(&bookmark_id, Some("First line".to_string()), 1)
        .expect("move to first line");
    assert_eq!(outcome.line, 0);
    assert_eq!(
        page.bookmark_at_line(0).map(|bookmark| bookmark.id),
        Some(bookmark_id.clone())
    );

    let outcome = page
        .update_bookmark(&bookmark_id, Some("Middle line".to_string()), 3)
        .expect("move back to middle line");
    assert_eq!(outcome.line, 2);
    assert_eq!(
        page.bookmark_records()
            .into_iter()
            .map(|bookmark| (bookmark.id, bookmark.line, bookmark.label))
            .collect::<Vec<_>>(),
        vec![(
            bookmark_id,
            lushtext_model::values::LineIndex::new(2),
            Some("Middle line".to_string()),
        )]
    );
}

#[test]
fn test_bookmark_edit_rejects_invalid_lines_without_mutating() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let buffer = page.buffer();
    buffer.set_text("one\ntwo\nthree\nfour");

    let line_one = buffer.iter_at_line(0).expect("line one");
    buffer.place_cursor(&line_one);
    let _ = page.toggle_bookmark_at_cursor();
    let first_id = page.bookmark_records()[0].id.clone();

    let line_three = buffer.iter_at_line(2).expect("line three");
    buffer.place_cursor(&line_three);
    let _ = page.toggle_bookmark_at_cursor();
    let before = page.bookmark_records();

    assert_eq!(
        page.update_bookmark(&first_id, Some("changed".to_string()), 3),
        Err(BookmarkEditError::LineOccupied { line: 3 })
    );
    assert_eq!(page.bookmark_records(), before);

    assert_matches!(
        page.update_bookmark(&first_id, Some("changed".to_string()), 0),
        Err(BookmarkEditError::LineOutOfRange {
            requested_line: 0,
            max_line: 4
        })
    );
    assert_eq!(page.bookmark_records(), before);

    assert_matches!(
        page.update_bookmark(&first_id, Some("changed".to_string()), 99),
        Err(BookmarkEditError::LineOutOfRange {
            requested_line: 99,
            max_line: 4
        })
    );
    assert_eq!(page.bookmark_records(), before);
}

#[test]
fn test_bookmark_activation_callback_only_fires_for_bookmark_lines() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let buffer = page.buffer();
    buffer.set_text("one\ntwo\nthree");

    let line_two = buffer.iter_at_line(1).expect("line two");
    buffer.place_cursor(&line_two);
    let _ = page.toggle_bookmark_at_cursor();
    let bookmark_id = page.bookmark_records()[0].id.clone();

    let activated = Rc::new(RefCell::new(Vec::new()));
    let activated_for_callback = activated.clone();
    page.connect_bookmark_activated(move |bookmark| {
        activated_for_callback.borrow_mut().push(bookmark);
    });

    let activated_bookmark = page
        .activate_bookmark_at_line(1)
        .expect("bookmark activation");
    assert_eq!(activated_bookmark.id, bookmark_id);
    assert!(page.activate_bookmark_at_line(0).is_none());

    let activated = activated.borrow();
    assert_eq!(activated.len(), 1);
    assert_eq!(activated[0].id, bookmark_id);
    assert_eq!(activated[0].line, lushtext_model::values::LineIndex::new(1));
}

// --- Search bar integration ---

#[test]
fn test_stop_search_does_not_fire_during_grab_focus() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let fired = std::rc::Rc::new(std::cell::Cell::new(false));
    let fired_clone = fired.clone();

    // Attach a spy to detect unexpected stop-search emissions
    page.imp()
        .search_bar
        .search_entry()
        .connect_stop_search(move |_| {
            fired_clone.set(true);
        });

    // Show the search bar (which calls grab_focus on the entry)
    page.show_search();
    while glib::MainContext::default().iteration(false) {}

    assert!(
        !fired.get(),
        "stop-search should NOT fire during grab_focus"
    );
    assert!(
        page.imp().search_revealer.reveals_child(),
        "search bar should remain visible"
    );
}

#[test]
fn test_search_bar_starts_hidden() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();

    assert!(!page.imp().search_revealer.reveals_child());
}

#[test]
fn test_close_button_hides_search() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();

    // Show the search bar
    page.show_search();

    assert!(page.imp().search_revealer.reveals_child());

    // Click the close button (calls hide_search internally)
    page.imp().search_bar.close_button().emit_clicked();

    // Search bar should be hidden
    assert!(!page.imp().search_revealer.reveals_child());
}

#[test]
fn test_warning_inline_alert_wraps_titles_and_action_labels() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();

    page.emit_inline_notification(
        InlineActionNotification {
            style: InlineNotificationStyle::Warning,
            title: "Draft Changes Restored".to_string(),
            body: "Unsaved changes to the document have been restored.".to_string(),
            primary_button: Some("_Discard…".to_string()),
            secondary_button: Some("_Save…".to_string()),
        },
        InlineAlertLifetime::SupersededByLoad,
    );

    let imp = page.info_bar().imp();
    assert!(
        imp.alert_revealer.reveals_child(),
        "warning inline alert should be shown"
    );
    assert!(imp.alert_box.has_css_class("warning"));
    assert!(!imp.alert_box.has_css_class("error"));
    assert!(imp.alert_title.wraps(), "warning title should wrap");
    assert_eq!(imp.alert_title.wrap_mode(), gtk4::pango::WrapMode::WordChar);
    assert!(imp.alert_body.wraps(), "warning body should wrap");
    assert_eq!(imp.alert_body.wrap_mode(), gtk4::pango::WrapMode::WordChar);

    let discard_label = button_label(&imp.discard_button);
    assert!(discard_label.wraps(), "discard action label should wrap");
    assert_eq!(discard_label.wrap_mode(), gtk4::pango::WrapMode::WordChar);
    assert_eq!(
        discard_label.justify(),
        gtk4::Justification::Center,
        "discard action label should stay centered when it wraps"
    );

    let save_label = button_label(&imp.save_button);
    assert!(save_label.wraps(), "save action label should wrap");
    assert_eq!(save_label.wrap_mode(), gtk4::pango::WrapMode::WordChar);
    assert_eq!(save_label.justify(), gtk4::Justification::Center);
}

#[test]
fn test_warning_inline_alert_groups_workflow_actions_and_dismiss() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();

    page.emit_inline_notification(
        InlineActionNotification {
            style: InlineNotificationStyle::Warning,
            title: "Draft Changes Restored".to_string(),
            body: "Unsaved changes to the document have been restored.".to_string(),
            primary_button: Some("_Discard...".to_string()),
            secondary_button: Some("_Save...".to_string()),
        },
        InlineAlertLifetime::SupersededByLoad,
    );

    let imp = page.info_bar().imp();
    assert!(imp.actions_box.property::<bool>("visible"));
    assert!(
        same_widget(
            &imp.dismiss_button.parent().expect("dismiss button parent"),
            &*imp.actions_box,
        ),
        "dismiss should be part of the same horizontal action row"
    );
    assert_eq!(
        visible_alert_action_order(&page),
        vec!["discard", "save", "dismiss"],
        "Draft Changes Restored should group Discard, Save, and dismiss in order"
    );
}

#[test]
fn test_error_inline_alert_groups_retry_and_dismiss() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();

    page.emit_inline_notification(
        InlineActionNotification {
            style: InlineNotificationStyle::Error,
            title: "Could Not Open File".to_string(),
            body: "Permission denied".to_string(),
            primary_button: Some("_Retry".to_string()),
            secondary_button: None,
        },
        InlineAlertLifetime::SupersededByLoad,
    );

    let imp = page.info_bar().imp();
    assert!(imp.actions_box.property::<bool>("visible"));
    assert!(
        same_widget(
            &imp.dismiss_button.parent().expect("dismiss button parent"),
            &*imp.actions_box,
        ),
        "dismiss should stay in the same horizontal action row for errors"
    );
    assert_eq!(
        visible_alert_action_order(&page),
        vec!["retry", "dismiss"],
        "error alerts should group Retry and dismiss in order"
    );
}

#[test]
fn test_inline_alert_announcements_use_shared_throttling_policy() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();

    let warning = InlineActionNotification {
        style: InlineNotificationStyle::Warning,
        title: "Draft Changes Restored".to_string(),
        body: "Unsaved changes to the document have been restored.".to_string(),
        primary_button: Some("_Discard...".to_string()),
        secondary_button: Some("_Save...".to_string()),
    };
    page.emit_inline_notification(warning.clone(), InlineAlertLifetime::SupersededByLoad);

    let warning_key = inline_alert_announcement_key(&warning);
    assert!(
        !page
            .info_bar()
            .imp()
            .alert_announcement_throttler
            .should_announce_at(AnnouncementLane::StatusUpdate, &warning_key, Instant::now()),
        "warning inline alerts should be throttled after render announces them"
    );

    let error = InlineActionNotification {
        style: InlineNotificationStyle::Error,
        title: "Could Not Open File".to_string(),
        body: "Permission denied".to_string(),
        primary_button: Some("_Retry".to_string()),
        secondary_button: None,
    };
    page.emit_inline_notification(error.clone(), InlineAlertLifetime::SupersededByLoad);

    let error_key = inline_alert_announcement_key(&error);
    assert!(
        page.info_bar()
            .imp()
            .alert_announcement_throttler
            .should_announce_at(AnnouncementLane::Alert, &error_key, Instant::now()),
        "error inline alerts should keep the high-priority alert lane unthrottled"
    );
}

#[test]
fn test_document_restored_inline_alert_keeps_save_as_visible() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();

    page.emit_inline_notification(
        InlineActionNotification {
            style: InlineNotificationStyle::Warning,
            title: "Document Restored".to_string(),
            body: "Unsaved document has been restored.".to_string(),
            primary_button: None,
            secondary_button: Some("Save _As…".to_string()),
        },
        InlineAlertLifetime::SupersededByLoad,
    );

    let imp = page.info_bar().imp();
    assert!(
        imp.alert_revealer.reveals_child(),
        "restored-document inline alert should be shown"
    );
    assert!(
        !imp.discard_button.property::<bool>("visible"),
        "untitled restore should not expose discard"
    );
    assert!(
        imp.save_button.property::<bool>("visible"),
        "Save As must stay visible"
    );

    let save_label = button_label(&imp.save_button);
    assert_eq!(save_label.label(), "Save _As…");
    assert!(
        save_label.wraps(),
        "Save As label should wrap instead of disappearing"
    );
}

#[test]
fn test_inline_alert_action_callbacks_are_routed() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let retry_clicked = Rc::new(Cell::new(false));
    let discard_clicked = Rc::new(Cell::new(false));
    let save_clicked = Rc::new(Cell::new(false));

    page.info_bar().connect_action({
        let retry_clicked = retry_clicked.clone();
        let discard_clicked = discard_clicked.clone();
        let save_clicked = save_clicked.clone();
        move |action| match action {
            lushtext_services::coordination::notifications::InlineAlertAction::Retry => {
                retry_clicked.set(true);
            }
            lushtext_services::coordination::notifications::InlineAlertAction::Primary => {
                discard_clicked.set(true);
            }
            lushtext_services::coordination::notifications::InlineAlertAction::Secondary => {
                save_clicked.set(true);
            }
            lushtext_services::coordination::notifications::InlineAlertAction::Dismiss => {}
        }
    });

    page.emit_inline_notification(
        InlineActionNotification {
            style: InlineNotificationStyle::Error,
            title: "Could Not Open File".to_string(),
            body: "Permission denied".to_string(),
            primary_button: Some("_Retry".to_string()),
            secondary_button: None,
        },
        InlineAlertLifetime::SupersededByLoad,
    );
    page.info_bar().imp().retry_button.emit_clicked();
    assert!(retry_clicked.get(), "retry callback should fire");

    page.emit_inline_notification(
        InlineActionNotification {
            style: InlineNotificationStyle::Warning,
            title: "Draft Changes Restored".to_string(),
            body: "Unsaved changes were restored.".to_string(),
            primary_button: Some("_Discard...".to_string()),
            secondary_button: Some("_Save...".to_string()),
        },
        InlineAlertLifetime::SupersededByLoad,
    );
    page.info_bar().imp().discard_button.emit_clicked();
    page.info_bar().imp().save_button.emit_clicked();
    assert!(discard_clicked.get(), "discard callback should fire");
    assert!(save_clicked.get(), "save callback should fire");
}

#[test]
fn test_warning_inline_alert_without_workflow_actions_keeps_only_dismiss_action() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();

    page.emit_inline_notification(
        InlineActionNotification {
            style: InlineNotificationStyle::Warning,
            title: "Draft Not Restored".to_string(),
            body: "The file changed on disk.".to_string(),
            primary_button: None,
            secondary_button: None,
        },
        InlineAlertLifetime::SupersededByLoad,
    );

    let imp = page.info_bar().imp();
    assert!(imp.alert_revealer.reveals_child());
    assert!(imp.actions_box.property::<bool>("visible"));
    assert!(!imp.retry_button.property::<bool>("visible"));
    assert!(!imp.discard_button.property::<bool>("visible"));
    assert!(!imp.save_button.property::<bool>("visible"));
    assert!(imp.dismiss_button.property::<bool>("visible"));
    assert_eq!(
        visible_alert_action_order(&page),
        vec!["dismiss"],
        "warnings without workflow actions should still expose dismiss in the action row"
    );
}

#[test]
fn test_escape_hides_search() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();

    // Show the search bar
    page.show_search();

    assert!(page.imp().search_revealer.reveals_child());

    // Emit stop-search (Escape key fires close callback)
    page.imp().search_bar.search_entry().emit_stop_search();

    // Search bar should be hidden
    assert!(!page.imp().search_revealer.reveals_child());
}

#[test]
fn test_search_show_hide_cycle() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();

    // Cycle: show → close → show → escape → show → hide
    page.show_search();
    assert!(page.imp().search_revealer.reveals_child());

    page.imp().search_bar.close_button().emit_clicked();
    assert!(!page.imp().search_revealer.reveals_child());

    page.show_search();
    assert!(page.imp().search_revealer.reveals_child());

    page.imp().search_bar.search_entry().emit_stop_search();
    assert!(!page.imp().search_revealer.reveals_child());

    page.show_search();
    assert!(page.imp().search_revealer.reveals_child());

    page.hide_search();
    assert!(!page.imp().search_revealer.reveals_child());
}

// --- GSettings integration ---

#[test]
fn test_settings_word_wrap_default_enabled() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    // Schema default: word-wrap = true → WrapMode::WordChar
    assert_eq!(page.source_view().wrap_mode(), gtk4::WrapMode::WordChar);
}

#[test]
fn test_settings_minimap_width_bounds_overlay_width_request() {
    ensure_gtk_init();
    let settings = lushtext_ui::ui::settings_writes::shared();
    let original_width = settings.int(keys::MINIMAP_WIDTH);
    settings
        .set_int(keys::MINIMAP_WIDTH, 88)
        .expect("set minimap width");

    // Setting before construction proves `Settings::bind(...).sync_create()`
    // initializes the overlay width from persisted state.
    let page = LushtextEditorPage::new();
    assert_eq!(
        page.minimap_evidence().overlay_width_request,
        Some(88),
        "new editor pages should initialize minimap width from GSettings"
    );

    // Later setting changes prove the live binding updates the existing page
    // without the old imperative width setter.
    settings
        .set_int(keys::MINIMAP_WIDTH, 160)
        .expect("set maximum minimap width");
    wait_until(std::time::Duration::from_secs(2), || {
        page.minimap_evidence().overlay_width_request == Some(160)
    });

    settings
        .set_int(keys::MINIMAP_WIDTH, 64)
        .expect("set minimum minimap width");
    wait_until(std::time::Duration::from_secs(2), || {
        page.minimap_evidence().overlay_width_request == Some(64)
    });

    settings
        .set_int(keys::MINIMAP_WIDTH, original_width)
        .expect("restore minimap width");
}

#[test]
fn test_settings_show_line_numbers_default() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    assert!(page.source_view().shows_line_numbers());
}

#[test]
fn test_settings_highlight_current_line_default() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    assert!(page.source_view().is_highlight_current_line());
}

#[test]
fn test_settings_tab_width_default() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    assert_eq!(page.source_view().tab_width(), 4);
}

#[test]
fn test_settings_insert_spaces_default() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    assert!(page.source_view().is_insert_spaces_instead_of_tabs());
}

// --- set_file_path ---

#[test]
fn test_set_file_path_updates_path() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    assert!(page.file_path().is_none());

    let path = std::path::PathBuf::from("/tmp/test_file.rs");
    page.set_file_path(&path);
    assert_eq!(page.file_path(), Some(path));
}

#[test]
fn test_set_file_path_updates_title() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    assert_eq!(page.title(), "Untitled");

    page.set_file_path(std::path::Path::new("/home/user/project/hello.rs"));
    assert_eq!(page.title(), "hello.rs");
}

#[test]
fn test_set_file_path_detects_language() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();

    // No language detected for untitled
    assert!(page.buffer().language().is_none());

    // Setting a .rs path should detect Rust language
    page.set_file_path(std::path::Path::new("/tmp/test.rs"));
    if let Some(lang) = page.buffer().language() {
        assert_eq!(lang.id().as_str(), "rust");
    }
    // If Rust language spec is not installed, just verify no panic
}

#[test]
fn test_set_file_path_overwrites_previous() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();

    page.set_file_path(std::path::Path::new("/a/first.txt"));
    assert_eq!(page.title(), "first.txt");

    page.set_file_path(std::path::Path::new("/b/second.rs"));
    assert_eq!(page.title(), "second.rs");
}

// --- Search bar cursor restore regression tests ---

#[test]
fn test_hide_search_restores_cursor_position() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let buffer = page.buffer();

    // Set up content and place cursor in the middle.
    buffer.set_text("line1\nline2\nline3\nline4\nline5");
    if let Some(mut iter) = buffer.iter_at_line(2) {
        iter.forward_chars(3);
        buffer.place_cursor(&iter);
    }
    let (pre_line, pre_col) = page.cursor_position();
    assert_eq!(pre_line, 2);
    assert_eq!(pre_col, 3);

    // Show then hide — cursor should return to (2, 3).
    page.show_search();
    page.hide_search();

    let (post_line, post_col) = page.cursor_position();
    assert_eq!(post_line, pre_line, "cursor line changed after close");
    assert_eq!(post_col, pre_col, "cursor column changed after close");
}

#[test]
fn test_hide_search_cleans_up_pre_search_mark() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let buffer = page.buffer();

    assert!(
        buffer.mark("pre-search-cursor").is_none(),
        "mark should not exist before search"
    );

    page.show_search();
    assert!(
        buffer.mark("pre-search-cursor").is_some(),
        "mark should exist while search is open"
    );

    page.hide_search();
    assert!(
        buffer.mark("pre-search-cursor").is_none(),
        "mark should be deleted after search closes"
    );
}

#[test]
fn test_close_button_restores_cursor_position() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let buffer = page.buffer();

    buffer.set_text("aaa\nbbb\nccc\nddd");
    if let Some(iter) = buffer.iter_at_line(1) {
        buffer.place_cursor(&iter);
    }
    let (pre_line, _) = page.cursor_position();

    page.show_search();
    // Close via the close button (the path that was scrolling to the end).
    page.imp().search_bar.close_button().emit_clicked();

    let (post_line, _) = page.cursor_position();
    assert_eq!(
        post_line, pre_line,
        "close button should restore cursor to pre-search line"
    );
}

#[test]
fn test_escape_restores_cursor_position() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let buffer = page.buffer();

    buffer.set_text("first\nsecond\nthird");
    if let Some(iter) = buffer.iter_at_line(2) {
        buffer.place_cursor(&iter);
    }
    let (pre_line, _) = page.cursor_position();

    page.show_search();
    // Close via Escape (stop-search signal).
    page.imp().search_bar.search_entry().emit_stop_search();

    let (post_line, _) = page.cursor_position();
    assert_eq!(
        post_line, pre_line,
        "Escape should restore cursor to pre-search line"
    );
}

#[test]
fn test_buffer_replacement_evidence_reads_stay_side_effect_free_across_replacement_mutation() {
    // The reentrancy constraint is stated normatively in
    // `openspec/specs/workflow-evidence-surfaces/spec.md`, and its proof pattern
    // is required of every migrated workflow. This is bounded buffer
    // replacement's: drive the workflow through each operation that takes a
    // mutable borrow of the state the accessor reads, read *after* each one, and
    // assert that repeated reads of unchanged state are identical. It
    // deliberately does not read the surface while a borrow is held — that is
    // the panic the constraint prevents, not a demonstration of it.
    //
    // The accessor borrows three `RefCell`s: the active session, the parked
    // pending request, and the last terminal diagnostic. Every stage below
    // mutates at least one of them under `borrow_mut()`.
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    page.buffer().set_text(&"old".repeat(200_000));

    let idle = page.buffer_replacement_evidence();
    assert!(!idle.in_progress);
    assert!(!idle.pending_request);
    assert!(!idle.projection_suspended);
    assert!(idle.active_workflow.is_none());
    assert!(idle.phase.is_none());
    assert!(idle.last_terminal.is_none());
    assert!(idle.buffer_char_count.is_some());
    let _ = page.buffer_replacement_evidence();

    // Stage 1/2: the session is installed under `active`'s `borrow_mut()` and
    // the guard suspends projection.
    let first_current = Rc::new(Cell::new(true));
    let outcomes = Rc::new(RefCell::new(Vec::new()));
    page.replace_buffer_for_test(
        "paragraph\n".repeat(200_000),
        7,
        Rc::clone(&first_current),
        Rc::clone(&outcomes),
    );
    let started = page.buffer_replacement_evidence();
    assert!(started.in_progress);
    assert!(started.projection_suspended);
    assert_eq!(
        started.active_generation,
        Some(lushtext_model::values::BufferReplacementGeneration::new(7))
    );
    assert_eq!(
        started.active_workflow,
        Some(BufferReplacementWorkflow::Test)
    );
    assert!(started.phase.is_some());
    let _ = page.buffer_replacement_evidence();

    // Stages 4/5: each scheduled turn mutates the session's phase, offset, and
    // metrics under the same borrow. `mutation_started` holds only while the
    // session is in flight, and its turns are 1 ms timeouts: when a turn takes
    // longer than that (a loaded host), each one is already due when it
    // returns, so one `wait_until` drain runs the whole replacement to its
    // terminal and never sees the state. Sample before every dispatch instead.
    assert!(
        observed_between_dispatches(Duration::from_secs(10), || {
            page.buffer_replacement_evidence().mutation_started
        }),
        "the first scheduled turn should start mutating the buffer"
    );
    let mutating = page.buffer_replacement_evidence();
    assert!(mutating.mutation_started);
    let _ = page.buffer_replacement_evidence();

    // Stage 1 again: a newer request parks itself under `pending`'s
    // `borrow_mut()` while the superseded session clears its partial buffer.
    let second_current = Rc::new(Cell::new(true));
    page.replace_buffer_for_test(
        "second body\n".to_string(),
        8,
        Rc::clone(&second_current),
        Rc::clone(&outcomes),
    );
    let _ = page.buffer_replacement_evidence();

    // Stage 7: the terminal takes the session, records the diagnostic under
    // `last_terminal`'s `borrow_mut()`, and hands ownership to the parked
    // request — which then reaches its own terminal.
    wait_until(Duration::from_secs(20), || {
        let evidence = page.buffer_replacement_evidence();
        !evidence.in_progress && !evidence.pending_request && outcomes.borrow().len() == 2
    });
    let settled = page.buffer_replacement_evidence();
    assert!(settled.last_terminal.is_some());
    assert!(!settled.projection_suspended);
    let _ = page.buffer_replacement_evidence();

    // Stage 6 as disposal reaches it: takes both the pending request and the
    // active session.
    page.dispose_buffer_replacement_for_test();
    let _ = page.buffer_replacement_evidence();

    // Repeated reads of unchanged state must be identical: reading evidence must
    // not schedule a turn, advance a generation, cancel a session, or record a
    // terminal.
    let first_read = page.buffer_replacement_evidence();
    let second_read = page.buffer_replacement_evidence();
    assert_eq!(first_read, second_read);
    assert_eq!(first_read.slice_count, second_read.slice_count);
    assert_eq!(first_read.last_terminal, second_read.last_terminal);
    assert_eq!(first_read.buffer_char_count, second_read.buffer_char_count);
}

#[test]
fn test_buffer_replacement_evidence_reads_survive_widget_disposal() {
    // A disposed page is a stage. GTK4 clears template children in `dispose()`
    // before Rust's `Drop`, and this workflow's whole subject is the source
    // view's buffer — so `buffer_char_count` is derived from a template child
    // and must read through `try_get()`. The panicking accessor would turn a
    // teardown observation into a crash.
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    page.buffer().set_text("content\n");

    let before = page.buffer_replacement_evidence();
    assert_eq!(before.buffer_char_count, Some(8));

    // SAFETY: this standalone test page is disposed exactly once, and the
    // assertions afterwards only read the evidence surface.
    unsafe { page.run_dispose() };

    let after = page.buffer_replacement_evidence();
    assert_eq!(
        after.buffer_char_count, None,
        "a disposed page must answer honestly rather than reporting zero characters"
    );
    assert!(!after.in_progress);
    assert!(!after.pending_request);

    // Repeated reads after disposal stay identical and still do not panic.
    assert_eq!(after, page.buffer_replacement_evidence());
}

#[test]
fn test_local_history_evidence_reads_stay_side_effect_free_across_capture_mutation() {
    // The reentrancy constraint's required proof for this workflow. The accessor
    // borrows three `RefCell`s — the clean-baseline slot, the periodic snapshot
    // handle, and the undo body — and every stage below mutates at least one of
    // them under `borrow_mut()`.
    //
    // Notable for this row: the surface spans **two directories**. The capture
    // state it reads lives on the editor page, while the workflow's role home is
    // `ui/window/local_history/`. One surface, one accessor, either way.
    ensure_gtk_init();
    let _settings = enable_minimap_for_tests(false);
    let dir = tempfile::tempdir().expect("local-history evidence tempdir");
    let path = dir.path().join("history.md");
    fixture::write_text(&path, "clean baseline\n");
    let page = LushtextEditorPage::new();
    page.reset_transient_load_admission_for_test();
    page.load_file_async(&path);
    wait_until(Duration::from_secs(10), || {
        page.load_state() == EditorLoadState::Loaded
    });

    let idle = page.local_history_evidence();
    assert!(idle.browse_available);
    assert!(idle.buffer_char_count.is_some());
    assert!(!idle.restore_undo_available);
    let _ = page.local_history_evidence();

    // Stage A1/A2: becoming modified replaces the clean baseline under
    // `last_clean_text`'s `borrow_mut()` and admits a capture.
    page.buffer().set_text("edited once\n");
    page.buffer().set_modified(true);
    let modified = page.local_history_evidence();
    assert!(modified.edit_generation > idle.edit_generation);
    let _ = page.local_history_evidence();

    // Stage A3: the periodic timer is armed, advancing the periodic generation.
    page.run_local_history_periodic_capture_for_test();
    let periodic = page.local_history_evidence();
    assert!(periodic.periodic_generation > modified.periodic_generation);
    let _ = page.local_history_evidence();

    // Stage A2 again, explicitly through the production admission path.
    page.capture_local_history_baseline_for_test();
    let _ = page.local_history_evidence();

    wait_until(Duration::from_secs(15), || {
        !page.local_history_evidence().automatic_capture_inflight
    });
    let settled = page.local_history_evidence();
    let _ = page.local_history_evidence();

    // Repeated reads of unchanged state must be identical: reading evidence must
    // not arm the periodic timer, advance a capture generation, or submit a read.
    let first_read = page.local_history_evidence();
    let second_read = page.local_history_evidence();
    assert_eq!(first_read, second_read);
    assert_eq!(
        first_read.periodic_generation,
        second_read.periodic_generation
    );
    assert_eq!(first_read.edit_generation, second_read.edit_generation);
    assert_eq!(
        first_read.clean_baseline_generation,
        second_read.clean_baseline_generation
    );
    assert_eq!(settled.editor_generation, second_read.editor_generation);
}

#[test]
fn test_local_history_evidence_reads_survive_widget_disposal() {
    // A disposed page is a stage. The capture half's subject is the editor's
    // buffer, so `buffer_char_count` reads through `try_get()` and answers
    // `None` rather than a misleading zero. `editor_generation` is additionally
    // *advanced* by dispose, which is what migrated save's completion ticket
    // relies on to reject a completion for a torn-down tab.
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    page.buffer().set_text("history content\n");

    let before = page.local_history_evidence();
    assert_eq!(before.buffer_char_count, Some(16));

    // SAFETY: this standalone test page is disposed exactly once, and the
    // assertions afterwards only read the evidence surface.
    unsafe { page.run_dispose() };

    let after = page.local_history_evidence();
    assert_eq!(
        after.buffer_char_count, None,
        "a disposed page must answer honestly rather than reporting zero characters"
    );
    assert!(
        after.editor_generation > before.editor_generation,
        "dispose advances the generation migrated save's completion ticket checks"
    );
    assert!(!after.periodic_timer_pending);

    // Repeated reads after disposal stay identical and still do not panic.
    assert_eq!(after, page.local_history_evidence());
}

#[test]
fn test_bounded_buffer_replacement_preserves_unicode_and_terminal_guard_cleanup() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    page.buffer().set_text(&short_lines('o', 300_000));
    let expected = format!("{}🙂e\u{301}tail", "a".repeat(1024 * 1024 + 17));
    let current = Rc::new(Cell::new(true));
    let outcomes = Rc::new(RefCell::new(Vec::new()));
    page.replace_buffer_for_test(
        expected.clone(),
        1,
        Rc::clone(&current),
        Rc::clone(&outcomes),
    );
    assert!(page.buffer_replacement_evidence().in_progress);
    assert!(!page.accepts_user_edits());

    let main_loop_progressed = Rc::new(Cell::new(false));
    let main_loop_progressed_clone = Rc::clone(&main_loop_progressed);
    glib::timeout_add_local_once(Duration::from_millis(1), move || {
        main_loop_progressed_clone.set(true);
    });
    wait_until(Duration::from_secs(2), || main_loop_progressed.get());
    assert!(outcomes.borrow().is_empty());

    wait_until(Duration::from_secs(10), || outcomes.borrow().len() == 1);

    assert_eq!(editor_buffer_text(&page), expected);
    assert!(page.accepts_user_edits());
    assert!(!page.buffer_replacement_evidence().in_progress);
    let outcomes = outcomes.borrow();
    assert_eq!(outcomes[0].body.as_deref(), Some(expected.as_str()));
    assert!(outcomes[0].cancel_reason.is_none());
    assert!(outcomes[0].metrics.slice_count > 1);
    assert_eq!(outcomes[0].metrics.peak_retained_bodies, 1);
}

#[test]
fn test_bounded_buffer_replacement_stale_partial_body_is_cleared_not_published() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let old = short_lines('o', 600_000);
    page.buffer().set_text(&old);
    let current = Rc::new(Cell::new(true));
    let outcomes = Rc::new(RefCell::new(Vec::new()));
    page.make_buffer_replacement_stale_after_slices_for_test(1);

    page.replace_buffer_for_test(
        "new".repeat(400_000),
        2,
        Rc::clone(&current),
        Rc::clone(&outcomes),
    );
    wait_until(Duration::from_secs(10), || outcomes.borrow().len() == 1);

    assert_eq!(editor_buffer_text(&page), "");
    assert_eq!(
        outcomes.borrow()[0].cancel_reason,
        Some(BufferReplacementCancelReason::Stale)
    );
    assert!(outcomes.borrow()[0].body.is_none());
    assert!(page.accepts_user_edits());
}

#[test]
fn test_bounded_buffer_replacement_supersession_publishes_only_latest_body() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    page.buffer().set_text("preserved until first slice");
    let first_current = Rc::new(Cell::new(true));
    let latest_current = Rc::new(Cell::new(true));
    let outcomes = Rc::new(RefCell::new(Vec::new()));
    let latest = "latest🙂".repeat(150_000);

    page.replace_buffer_for_test(
        "obsolete".repeat(200_000),
        10,
        first_current,
        Rc::clone(&outcomes),
    );
    page.replace_buffer_for_test(latest.clone(), 11, latest_current, Rc::clone(&outcomes));
    wait_until(Duration::from_secs(10), || outcomes.borrow().len() == 2);

    assert_eq!(editor_buffer_text(&page), latest);
    let outcomes = outcomes.borrow();
    assert_eq!(
        outcomes[0].cancel_reason,
        Some(BufferReplacementCancelReason::Superseded)
    );
    assert_eq!(outcomes[1].body.as_deref(), Some(latest.as_str()));
}

fn assert_changed_reentrant_replacement(initial: &str, expected_first_signal: &'static str) {
    let page = LushtextEditorPage::new();
    page.buffer().set_text(initial);
    page.buffer().set_modified(false);
    let outcomes = Rc::new(RefCell::new(Vec::new()));
    let latest = format!(
        "latest-{expected_first_signal}-🙂{}",
        "z".repeat(1024 * 1024)
    );
    let armed = Rc::new(Cell::new(true));
    let signal_count = Rc::new(Cell::new(0u64));

    let page_for_signal = page.clone();
    let outcomes_for_signal = Rc::clone(&outcomes);
    let latest_for_signal = latest.clone();
    let armed_for_signal = Rc::clone(&armed);
    let signal_count_for_signal = Rc::clone(&signal_count);
    page.buffer().connect_changed(move |_| {
        signal_count_for_signal.set(signal_count_for_signal.get().saturating_add(1));
        if armed_for_signal.replace(false) {
            page_for_signal.replace_buffer_for_test(
                latest_for_signal.clone(),
                31,
                Rc::new(Cell::new(true)),
                Rc::clone(&outcomes_for_signal),
            );
        }
    });

    page.replace_buffer_for_test(
        format!(
            "obsolete-{expected_first_signal}-{}",
            "x".repeat(1024 * 1024)
        ),
        30,
        Rc::new(Cell::new(true)),
        Rc::clone(&outcomes),
    );
    wait_until(Duration::from_secs(10), || outcomes.borrow().len() == 2);

    assert!(signal_count.get() > 1);
    assert_eq!(editor_buffer_text(&page), latest);
    assert!(page.accepts_user_edits());
    assert!(page.is_modified());
    assert!(!page.buffer_replacement_evidence().in_progress);
    assert!(!page.buffer_replacement_evidence().projection_suspended);
    let outcomes = outcomes.borrow();
    assert_eq!(outcomes.len(), 2);
    assert_eq!(
        outcomes[0].ticket.generation,
        lushtext_model::values::BufferReplacementGeneration::new(30)
    );
    assert_eq!(
        outcomes[0].cancel_reason,
        Some(BufferReplacementCancelReason::Superseded)
    );
    assert!(outcomes[0].body.is_none());
    assert_eq!(
        outcomes[1].ticket.generation,
        lushtext_model::values::BufferReplacementGeneration::new(31)
    );
    assert!(outcomes[1].cancel_reason.is_none());
    assert_eq!(outcomes[1].body.as_deref(), Some(latest.as_str()));
    eprintln!(
        "buffer-replacement-reentrant-evidence first_signal={expected_first_signal} terminal_outcomes={} final_generation={} editable={} modified={} projection_suspended={}",
        outcomes.len(),
        outcomes[1].ticket.generation,
        page.accepts_user_edits(),
        page.is_modified(),
        page.buffer_replacement_evidence().projection_suspended,
    );
}

#[test]
fn test_first_synchronous_delete_signal_can_supersede_buffer_replacement() {
    ensure_gtk_init();
    assert_changed_reentrant_replacement("old text", "delete");
}

#[test]
fn test_first_synchronous_insert_signal_can_supersede_buffer_replacement() {
    ensure_gtk_init();
    assert_changed_reentrant_replacement("", "insert");
}

#[test]
fn test_direct_reentrant_supersession_returns_cancelled_body() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    page.buffer().set_text("old");
    let outcomes = Rc::new(RefCell::new(Vec::new()));
    let cancelled_bodies = Rc::new(RefCell::new(Vec::new()));
    let obsolete = "obsolete direct body".to_string();
    let armed = Rc::new(Cell::new(true));

    let page_for_signal = page.clone();
    let outcomes_for_signal = Rc::clone(&outcomes);
    let armed_for_signal = Rc::clone(&armed);
    page.buffer().connect_changed(move |_| {
        if armed_for_signal.replace(false) {
            page_for_signal.replace_buffer_for_test(
                "latest direct body".to_string(),
                42,
                Rc::new(Cell::new(true)),
                Rc::clone(&outcomes_for_signal),
            );
        }
    });

    page.replace_buffer_returning_cancelled_body_for_test(
        obsolete.clone(),
        41,
        Rc::new(Cell::new(true)),
        Rc::clone(&outcomes),
        Rc::clone(&cancelled_bodies),
        false,
    );
    wait_until(Duration::from_secs(2), || outcomes.borrow().len() == 2);

    assert_eq!(cancelled_bodies.borrow().as_slice(), [obsolete]);
    assert_eq!(editor_buffer_text(&page), "latest direct body");
    assert_eq!(
        outcomes.borrow()[0].cancel_reason,
        Some(BufferReplacementCancelReason::Superseded)
    );
}

#[test]
fn test_bounded_buffer_replacement_disposal_terminal_releases_source_and_body() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    page.buffer().set_text("existing");
    let outcomes = Rc::new(RefCell::new(Vec::new()));

    page.replace_buffer_for_test(
        "replacement".repeat(200_000),
        20,
        Rc::new(Cell::new(true)),
        Rc::clone(&outcomes),
    );
    page.dispose_buffer_replacement_for_test();

    assert_eq!(outcomes.borrow().len(), 1);
    assert_eq!(
        outcomes.borrow()[0].cancel_reason,
        Some(BufferReplacementCancelReason::Disposed)
    );
    assert!(outcomes.borrow()[0].body.is_none());
    assert!(!page.buffer_replacement_evidence().in_progress);
}

#[test]
fn test_save_evidence_reads_stay_side_effect_free_across_save_mutation() {
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("save-evidence tempdir");
    let path = dir.path().join("evidence.txt");
    fixture::write_text(&path, "disk\n");
    let page = LushtextEditorPage::new();
    page.reset_transient_save_admission_for_test();
    page.set_file_path(&path);
    page.buffer().set_text("evidence\n");
    page.buffer().set_modified(true);

    // Read at every point the workflow mutates the state the accessor borrows,
    // including immediately after operations that take `borrow_mut()` on the
    // admitted ticket and the chunked-capture handle. A live path holding one of
    // those borrows across an evidence read would panic here.
    let idle = page.save_evidence();
    assert!(!idle.inflight);
    assert!(idle.admitted_path.is_none());
    assert_eq!(idle.write_classification, SaveWriteClassification::None);

    let result = Rc::new(RefCell::new(None));
    let result_for_callback = Rc::clone(&result);
    editor_io::set_save_write_delay_for_test(250);
    page.save_file_async(move |save_result| {
        result_for_callback.borrow_mut().replace(save_result);
    });

    // Queue stage: ownership is published, no ticket admitted yet.
    let queued = page.save_evidence();
    assert!(queued.inflight);
    let _ = page.save_evidence();

    // Admission stage: the ticket is installed under a `borrow_mut()`.
    wait_until(Duration::from_secs(10), || {
        page.save_evidence().admitted_path.is_some()
    });
    let admitted = page.save_evidence();
    assert_eq!(admitted.admitted_path.as_deref(), Some(path.as_path()));
    assert_eq!(admitted.admitted_explicit_destination, Some(false));
    assert_eq!(admitted.admitted_required_modified, Some(true));
    assert!(admitted.admitted_close_session_identity.is_none());
    let _ = page.save_evidence();

    editor_io::set_save_write_delay_for_test(0);
    wait_until(Duration::from_secs(10), || result.borrow().is_some());

    // Terminal stage: the ticket is cleared under a `borrow_mut()`.
    let accepted = page.save_evidence();
    assert!(!accepted.inflight);
    assert!(accepted.admitted_path.is_none());
    assert_eq!(
        accepted.write_classification,
        SaveWriteClassification::Accepted
    );

    // Repeated reads of unchanged state must be identical: reading evidence must
    // not advance a generation, drain a queue, or charge an admission.
    let first_read = page.save_evidence();
    let second_read = page.save_evidence();
    assert_eq!(first_read, second_read);
    assert_eq!(first_read.generation, second_read.generation);
    assert_eq!(first_read.queued_count, second_read.queued_count);
    assert_eq!(first_read.active_count, second_read.active_count);
}

/// Wait for one load request to reach a terminal, whatever that terminal is.
fn wait_for_load_terminal(page: &LushtextEditorPage) {
    wait_until(Duration::from_secs(20), || {
        let evidence = page.load_evidence();
        !evidence.installation_active
            && matches!(
                evidence.load_state,
                EditorLoadState::Loaded | EditorLoadState::Failed
            )
    });
}

#[test]
fn test_small_file_takes_the_direct_install_and_publishes_its_content() {
    ensure_gtk_init();
    let _settings = enable_minimap_for_tests(false);
    let dir = tempfile::tempdir().expect("direct install tempdir");
    let path = dir.path().join("small.txt");
    fixture::write_text(&path, "one\ntwo\nthree\n");
    let page = LushtextEditorPage::new();
    page.reset_transient_load_admission_for_test();

    page.load_file_async(&path);
    wait_for_load_terminal(&page);

    let evidence = page.load_evidence();
    assert_eq!(evidence.load_state, EditorLoadState::Loaded);
    assert_eq!(evidence.outcome, LoadOutcome::Loaded);
    assert!(
        !evidence.installation_chunked,
        "a small payload into an empty buffer must install in one turn"
    );
    assert_eq!(
        evidence.installation_slice_count, 0,
        "the direct path runs no bounded slices"
    );
    assert!(!evidence.installation_incomplete);
    assert!(!evidence.projection_suspended);
    assert_eq!(editor_buffer_text(&page), "one\ntwo\nthree\n");
}

#[test]
fn test_empty_file_loads_to_an_empty_buffer_without_slicing() {
    ensure_gtk_init();
    let _settings = enable_minimap_for_tests(false);
    let dir = tempfile::tempdir().expect("empty load tempdir");
    let path = dir.path().join("empty.txt");
    fixture::write_text(&path, "");
    let page = LushtextEditorPage::new();
    page.reset_transient_load_admission_for_test();

    page.load_file_async(&path);
    wait_for_load_terminal(&page);

    let evidence = page.load_evidence();
    assert_eq!(evidence.load_state, EditorLoadState::Loaded);
    assert_eq!(evidence.outcome, LoadOutcome::Loaded);
    assert!(!evidence.installation_chunked);
    assert_eq!(evidence.installation_slice_count, 0);
    assert_eq!(editor_buffer_text(&page), "");
    assert!(!page.is_modified());
}

#[test]
fn test_a_paragraph_larger_than_the_slice_budget_installs_in_hidden_tail_slices() {
    // The paragraph-boundary contract, measured rather than asserted. GTK
    // validates layout a paragraph at a time, so a slice that stopped inside a
    // *visible* paragraph would re-lay-out it on every later slice — the
    // quadratic behavior that once froze crash recovery of a 33 MB single-line
    // draft. A paragraph over the slice budget is far over `L_PROTECT_EDIT`, so
    // it is protected: its head goes in once and its hidden tail in bounded
    // slices that are never laid out (`sliced-protected-install`, ledger A77),
    // one hidden slice per turn. A same-sized document of ordinary lines
    // slices at paragraph ends.
    ensure_gtk_init();
    let _settings = enable_minimap_for_tests(false);
    let dir = tempfile::tempdir().expect("paragraph budget tempdir");

    let single_paragraph = dir.path().join("single-paragraph.txt");
    let one_line = "x".repeat(6 * 256 * 1024);
    fixture::write_text(&single_paragraph, &one_line);

    let many_paragraphs = dir.path().join("many-paragraphs.txt");
    // Same decoded byte count, split into short lines.
    let lines = "y".repeat(63) + "\n";
    fixture::write_text(&many_paragraphs, &lines.repeat(6 * 256 * 1024 / 64));

    let page = LushtextEditorPage::new();
    page.reset_transient_load_admission_for_test();

    let started = std::time::Instant::now();
    page.load_file_async(&single_paragraph);
    wait_for_load_terminal(&page);
    let single_elapsed = started.elapsed();
    let single = page.load_evidence();
    assert_eq!(single.load_state, EditorLoadState::Loaded);
    assert!(
        single.installation_chunked,
        "a payload over the synchronous threshold must take the bounded path"
    );
    assert_eq!(
        single.installation_slice_count, single.protected.tail_slices,
        "one oversized paragraph installs one hidden-tail slice per turn"
    );
    assert!(
        single.protected.tail_slices
            >= u64::try_from(
                one_line.len()
                    / usize::try_from(PROTECTED_TAIL_SLICE_BYTES.as_bytes()).expect("fits")
            )
            .expect("fits")
    );
    assert!(single.protected.largest_tail_slice_bytes <= PROTECTED_TAIL_SLICE_BYTES);

    let page = LushtextEditorPage::new();
    page.reset_transient_load_admission_for_test();
    let started = std::time::Instant::now();
    page.load_file_async(&many_paragraphs);
    wait_for_load_terminal(&page);
    let many_elapsed = started.elapsed();
    let many = page.load_evidence();
    assert_eq!(many.load_state, EditorLoadState::Loaded);
    assert!(many.installation_chunked);
    assert!(
        many.installation_slice_count > 1,
        "a paragraph-rich document of the same size must slice, got {}",
        many.installation_slice_count
    );

    // Linear, not quadratic: the sliced document pays roughly one pass per
    // slice, so its cost stays within a small multiple of the install of the
    // same bytes as one paragraph. A mid-paragraph cut would make this ratio grow
    // with the slice count instead.
    eprintln!(
        "load-install-linearity single_slices={} single_ms={} many_slices={} many_ms={}",
        single.installation_slice_count,
        single_elapsed.as_millis(),
        many.installation_slice_count,
        many_elapsed.as_millis()
    );
    assert!(
        many_elapsed < single_elapsed * 40 + Duration::from_secs(10),
        "bounded installation must stay linear in slice count: single={single_elapsed:?} many={many_elapsed:?}"
    );
}

#[test]
fn test_undecodable_bytes_in_the_requested_encoding_report_a_decode_failure() {
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("decode failure tempdir");
    let path = dir.path().join("invalid.txt");
    // Lone continuation bytes are not valid UTF-8 in any position.
    fixture::write_bytes(&path, [0x41, 0x80, 0x81, 0x0a]);
    let page = LushtextEditorPage::new();
    page.reset_transient_load_admission_for_test();

    page.load_file_async_with_encoding(&path, Some(DocumentEncoding::Utf8));
    wait_for_load_terminal(&page);

    let evidence = page.load_evidence();
    assert_eq!(evidence.load_state, EditorLoadState::Failed);
    assert_eq!(evidence.outcome, LoadOutcome::Failed);
    assert_eq!(
        editor_buffer_text(&page),
        "",
        "a failed decode must not publish partial text"
    );
}

#[test]
fn test_missing_and_unreadable_paths_fail_without_publishing_content() {
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("unreadable load tempdir");

    let missing = dir.path().join("absent.txt");
    let page = LushtextEditorPage::new();
    page.reset_transient_load_admission_for_test();
    page.load_file_async(&missing);
    wait_for_load_terminal(&page);
    let absent = page.load_evidence();
    assert_eq!(absent.load_state, EditorLoadState::Failed);
    assert_eq!(absent.outcome, LoadOutcome::Failed);
    assert_eq!(editor_buffer_text(&page), "");

    // A directory is an unreadable target that needs no ambient permission
    // change, so this failure path is deterministic even when the test process
    // runs as root.
    let directory = dir.path().join("a-directory");
    fixture::create_dir_all(&directory);
    let page = LushtextEditorPage::new();
    page.reset_transient_load_admission_for_test();
    page.load_file_async(&directory);
    wait_for_load_terminal(&page);
    let unreadable = page.load_evidence();
    assert_eq!(unreadable.load_state, EditorLoadState::Failed);
    assert_eq!(unreadable.outcome, LoadOutcome::Failed);
    assert_eq!(editor_buffer_text(&page), "");
}

#[test]
fn test_reopen_with_a_different_encoding_replaces_the_loaded_content() {
    ensure_gtk_init();
    let _settings = enable_minimap_for_tests(false);
    let dir = tempfile::tempdir().expect("reopen encoding tempdir");
    let path = dir.path().join("windows1252.txt");
    // `é` is the single byte 0xE9 in Windows-1252, which is not valid UTF-8.
    fixture::write_bytes(&path, [0x63, 0x61, 0x66, 0xe9, 0x0a]);
    let page = LushtextEditorPage::new();
    page.reset_transient_load_admission_for_test();

    page.load_file_async_with_encoding(&path, Some(DocumentEncoding::Utf8));
    wait_for_load_terminal(&page);
    let failed = page.load_evidence();
    assert_eq!(failed.load_state, EditorLoadState::Failed);
    assert_eq!(failed.outcome, LoadOutcome::Failed);
    assert_eq!(editor_buffer_text(&page), "");

    // Reopening is a new request against the same path: identity rotates and the
    // content is replaced rather than appended to.
    page.load_file_async_with_encoding(&path, Some(DocumentEncoding::Windows1252));
    wait_for_load_terminal(&page);
    let reopened = page.load_evidence();
    assert_ne!(reopened.generation, failed.generation);
    assert_eq!(reopened.load_state, EditorLoadState::Loaded);
    assert_eq!(reopened.outcome, LoadOutcome::Loaded);
    assert_eq!(
        editor_buffer_text(&page),
        "café\n",
        "reopening with an encoding that can read the bytes must replace content"
    );
}

#[test]
fn test_a_newer_load_of_a_different_path_refuses_the_older_completion() {
    ensure_gtk_init();
    let _settings = enable_minimap_for_tests(false);
    let dir = tempfile::tempdir().expect("supersession tempdir");
    let first = dir.path().join("first.txt");
    let second = dir.path().join("second.txt");
    fixture::write_text(&first, "first content\n");
    fixture::write_text(&second, "second content\n");
    let page = LushtextEditorPage::new();
    page.reset_transient_load_admission_for_test();

    // Hold the first read on the worker so the second request supersedes it
    // while it is genuinely in flight.
    editor_io::set_payload_load_delay_for_test(400);
    page.load_file_async(&first);
    let first_ticket_generation = page.load_evidence().generation;

    editor_io::set_payload_load_delay_for_test(0);
    page.load_file_async(&second);
    let second_ticket_generation = page.load_evidence().generation;
    assert_ne!(first_ticket_generation, second_ticket_generation);

    wait_for_load_terminal(&page);
    // Give the superseded worker time to come back and be refused.
    flush_after_delay(Duration::from_millis(600));

    let evidence = page.load_evidence();
    assert_eq!(evidence.load_state, EditorLoadState::Loaded);
    assert_eq!(
        editor_buffer_text(&page),
        "second content\n",
        "the stale completion for a different path must publish nothing"
    );
    assert_eq!(
        page.file_path().as_deref(),
        Some(second.as_path()),
        "the editor must keep the newest request's identity"
    );
}

#[test]
fn test_a_load_whose_editor_is_disposed_before_the_worker_returns_publishes_nothing() {
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("disposed load tempdir");
    let path = dir.path().join("late.txt");
    fixture::write_text(&path, "late content\n");
    let page = LushtextEditorPage::new();
    page.reset_transient_load_admission_for_test();

    editor_io::set_payload_load_delay_for_test(400);
    page.load_file_async(&path);
    let before = page.load_evidence();
    assert_eq!(before.load_state, EditorLoadState::Loading);

    // SAFETY: this standalone test page is disposed exactly once; afterwards the
    // test only reads the evidence surface and drains the main loop.
    unsafe { page.run_dispose() };
    editor_io::set_payload_load_delay_for_test(0);
    flush_after_delay(Duration::from_millis(800));

    let after = page.load_evidence();
    assert_ne!(
        after.generation, before.generation,
        "disposal must advance identity so the in-flight worker is refused"
    );
    assert!(after.cancel_requested);
    assert_ne!(
        after.load_state,
        EditorLoadState::Loaded,
        "a disposed page must not publish a late completion"
    );
    assert!(!after.installation_active);
    // The lane must not be left holding the disposed request's charge.
    wait_until(Duration::from_secs(10), || {
        page.load_evidence().active_count == 0
    });
}

#[test]
fn test_cancelling_a_live_installation_blocks_saving_the_emptied_buffer() {
    // The precondition the save workflow's admission-time guard depends on.
    //
    // A cancelled bounded installation empties the buffer on purpose, so a save
    // allowed to run against it would write a truncated file over the user's
    // document. `installation_incomplete` is what forbids that, and it must be
    // set by the cancellation itself — before any save can be admitted — not by
    // a later cleanup step.
    ensure_gtk_init();
    let _settings = enable_minimap_for_tests(false);
    let dir = tempfile::tempdir().expect("incomplete install tempdir");
    let path = dir.path().join("large.txt");
    let original = "paragraph line\n".repeat(200_000);
    fixture::write_text(&path, &original);
    let page = LushtextEditorPage::new();
    page.reset_transient_load_admission_for_test();

    page.load_file_async(&path);
    wait_until(Duration::from_secs(10), || {
        page.load_evidence().installation_active
    });
    assert!(!page.load_evidence().installation_incomplete);

    page.cancel_load();

    // Set synchronously by the cancellation, so the flag is already true at the
    // instant a queued save could be admitted.
    assert!(
        page.load_evidence().installation_incomplete,
        "cancelling a live installation must mark the load incomplete immediately"
    );

    // A save queued now is refused rather than writing the emptied buffer. Which
    // refusal it is depends on which gate is reached first: a plain save still
    // sees `load_state == Loading` — cancellation defers the user-visible
    // terminal until bounded cleanup finishes — so it is refused as
    // `LoadInProgress`, while a save that pre-empts the load reaches the
    // `installation_incomplete` gate and is refused as
    // `IncompleteLoadInstallation`. Both protect the same thing, and the thing
    // they protect is what this test asserts.
    let outcome = Rc::new(RefCell::new(None));
    let outcome_for_callback = Rc::clone(&outcome);
    page.save_file_async(move |result| {
        outcome_for_callback.borrow_mut().replace(result);
    });
    let refused = outcome
        .borrow_mut()
        .take()
        .expect("save refused synchronously");
    assert!(
        matches!(
            refused,
            Err(EditorSaveError::LoadInProgress | EditorSaveError::IncompleteLoadInstallation)
        ),
        "a save queued against a cancelled installation must be refused"
    );

    // And the file on disk is untouched — nothing partial was written.
    fixture::assert_text(&path, &original);
}

#[test]
fn test_load_evidence_reads_stay_side_effect_free_across_load_mutation() {
    ensure_gtk_init();
    let _settings = enable_minimap_for_tests(false);
    let dir = tempfile::tempdir().expect("load-evidence tempdir");
    let small = dir.path().join("small.txt");
    let large = dir.path().join("large.txt");
    fixture::write_text(&small, "small\n");
    fixture::write_text(&large, &"paragraph line\n".repeat(200_000));
    let page = LushtextEditorPage::new();
    page.reset_transient_load_admission_for_test();

    // Read at every point the workflow mutates the state the accessor borrows,
    // including immediately after operations that take `borrow_mut()` on the
    // cancellation token, the installation session, the parked request, and the
    // process-wide coordinator. A live path holding one of those borrows across
    // an evidence read would panic here.
    let idle = page.load_evidence();
    assert_eq!(idle.outcome, LoadOutcome::None);
    assert!(!idle.installation_active);
    assert!(!idle.cancel_requested);

    // Entry stage: identity rotates under the token's `borrow_mut()` and the
    // planned request is queued under the coordinator's.
    page.load_file_async(&large);
    let started = page.load_evidence();
    assert_eq!(started.outcome, LoadOutcome::InFlight);
    assert_eq!(started.load_state, EditorLoadState::Loading);
    assert_ne!(started.generation, idle.generation);
    assert_eq!(
        started.previous_request_cancelled,
        lushtext_ui::ui::editor_page::load::RetiredRequestCancellation::Cancelled
    );
    let _ = page.load_evidence();

    // Install stage: the session is installed under `installation`'s
    // `borrow_mut()`, and each slice mutates it again.
    wait_until(Duration::from_secs(10), || {
        page.load_evidence().installation_active
    });
    let installing = page.load_evidence();
    assert!(installing.installation_chunked);
    assert!(installing.installation_weight.is_some());
    assert!(installing.installation_phase.is_some());
    assert!(installing.projection_suspended);
    let _ = page.load_evidence();

    // A newer request parks itself under `pending_load`'s `borrow_mut()` and
    // asks the live installation to abort.
    page.load_file_async(&small);
    let _ = page.load_evidence();

    wait_until(Duration::from_secs(20), || {
        let evidence = page.load_evidence();
        !evidence.installation_active
            && matches!(
                evidence.load_state,
                EditorLoadState::Loaded | EditorLoadState::Failed
            )
    });
    let settled = page.load_evidence();
    let _ = page.load_evidence();

    // Cancellation takes the parked request and the installation under
    // `borrow_mut()` and advances identity.
    page.cancel_load();
    let cancelled = page.load_evidence();
    assert_ne!(cancelled.generation, settled.generation);
    let _ = page.load_evidence();

    // Repeated reads of unchanged state must be identical: reading evidence must
    // not advance a generation, drain a queue, arm a wakeup, or charge an
    // admission.
    let first_read = page.load_evidence();
    let second_read = page.load_evidence();
    assert_eq!(first_read, second_read);
    assert_eq!(first_read.generation, second_read.generation);
    assert_eq!(first_read.queued_count, second_read.queued_count);
    assert_eq!(first_read.active_count, second_read.active_count);
    assert_eq!(
        first_read.installation_slice_count,
        second_read.installation_slice_count
    );
    assert_eq!(
        first_read.disposal_wakeup_armed,
        second_read.disposal_wakeup_armed
    );
}

#[test]
fn test_load_evidence_reads_survive_widget_disposal() {
    // A disposed page is a legitimate observation point: a teardown test asks
    // what the load workflow recorded after the tab went away. GTK4 clears
    // template children in `dispose()` before Rust's `Drop`, so a surface that
    // derived a field from one would panic here. This surface derives none, and
    // that is proved rather than asserted.
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("load-disposal tempdir");
    let path = dir.path().join("disposed.txt");
    fixture::write_text(&path, "content\n");
    let page = LushtextEditorPage::new();
    page.reset_transient_load_admission_for_test();
    page.load_file_async(&path);

    let before = page.load_evidence();
    assert_eq!(before.load_state, EditorLoadState::Loading);
    assert_eq!(before.outcome, LoadOutcome::InFlight);

    // SAFETY: this standalone test page is disposed exactly once, and the
    // assertions afterwards only read the evidence surface.
    unsafe { page.run_dispose() };

    let after = page.load_evidence();
    assert!(!after.installation_active);
    assert_eq!(after.installation_phase, None);
    assert_eq!(after.installation_weight, None);
    assert!(!after.pending_request_parked);
    assert!(
        after.cancel_requested,
        "disposal must retire the in-flight request's cancellation token"
    );
    assert_ne!(
        after.generation, before.generation,
        "disposal must advance load identity so a live worker cannot publish"
    );

    // Repeated reads after disposal stay identical and still do not panic.
    let second = page.load_evidence();
    assert_eq!(after, second);
}

#[test]
fn test_save_of_a_clean_unmodified_buffer_still_writes_the_buffer() {
    // A clean buffer is queued with `required_modified = false`, so the save is
    // not silently dropped by the staleness predicate. Asserted because the
    // predicate's `required_modified` clause is the one that would swallow it.
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("clean-save tempdir");
    let path = dir.path().join("clean.txt");
    fixture::write_text(&path, "on disk\n");
    let page = LushtextEditorPage::new();
    page.reset_transient_save_admission_for_test();
    page.set_file_path(&path);
    page.buffer().set_text("in buffer\n");
    page.buffer().set_modified(false);
    assert!(!page.is_modified());

    let result = Rc::new(RefCell::new(None));
    let result_clone = Rc::clone(&result);
    page.save_file_async(move |save_result| {
        result_clone.replace(Some(save_result));
    });
    wait_until(Duration::from_secs(10), || result.borrow().is_some());

    assert_matches!(
        result.borrow_mut().take().expect("clean save result"),
        Ok(())
    );
    assert_eq!(
        fs_read::text(&path).expect("clean save should reach disk"),
        "in buffer\n"
    );
    let evidence = page.save_evidence();
    assert!(!evidence.inflight);
    assert_eq!(
        evidence.write_classification,
        SaveWriteClassification::Accepted
    );
    assert!(!evidence.formatting_rewrote_buffer);
    assert!(!page.is_modified());
}

#[test]
fn test_save_failing_before_rename_keeps_previous_bytes_and_leaves_the_tab_modified() {
    // `DurableWriteError::BeforeRename` means the previous bytes are intact, so
    // this must report as an unwritten save and the document must stay modified.
    // Conflating it with the after-rename case is a data-safety failure.
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("before-rename tempdir");
    let path = dir.path().join("before-rename.txt");
    fixture::write_text(&path, "previous bytes\n");
    let page = LushtextEditorPage::new();
    page.reset_transient_save_admission_for_test();
    page.set_file_path(&path);
    page.buffer().set_text("new bytes\n");
    page.buffer().set_modified(true);
    editor_io::fail_next_save_for_path_for_test(&path, editor_io::SaveFailureForTest::BeforeRename);

    let result = Rc::new(RefCell::new(None));
    let result_clone = Rc::clone(&result);
    page.save_file_async(move |save_result| {
        result_clone.replace(Some(save_result));
    });
    wait_until(Duration::from_secs(10), || result.borrow().is_some());

    let error = result
        .borrow_mut()
        .take()
        .expect("before-rename save result")
        .expect_err("before-rename save must fail");
    assert!(
        !matches!(
            error,
            lushtext_ui::ui::editor_page::EditorSaveError::DurabilityUnconfirmed { .. }
        ),
        "a failure before the rename must not be reported as durability unconfirmed: {error}"
    );
    assert_eq!(
        fs_read::text(&path).expect("previous bytes must survive"),
        "previous bytes\n"
    );
    assert!(
        page.is_modified(),
        "an unwritten save must leave the tab modified"
    );
    assert!(!page.is_saving());
    assert!(page.accepts_user_edits());
    assert_eq!(
        page.save_evidence().write_classification,
        SaveWriteClassification::FailedBeforeRename
    );
    editor_io::clear_save_failure_for_test();
}

#[test]
fn test_save_failing_after_rename_reports_durability_unconfirmed_not_a_lost_save() {
    // `DurableWriteError::AfterRename` means the new bytes reached the
    // destination but the directory sync did not complete. It must surface as a
    // distinct durability warning, never as a generic lost save.
    ensure_gtk_init();
    let dir = tempfile::tempdir().expect("after-rename tempdir");
    let path = dir.path().join("after-rename.txt");
    fixture::write_text(&path, "previous bytes\n");
    let page = LushtextEditorPage::new();
    page.reset_transient_save_admission_for_test();
    page.set_file_path(&path);
    page.buffer().set_text("new bytes\n");
    page.buffer().set_modified(true);
    editor_io::fail_next_save_for_path_for_test(&path, editor_io::SaveFailureForTest::AfterRename);

    let result = Rc::new(RefCell::new(None));
    let result_clone = Rc::clone(&result);
    page.save_file_async(move |save_result| {
        result_clone.replace(Some(save_result));
    });
    wait_until(Duration::from_secs(10), || result.borrow().is_some());

    assert_matches!(
        result
            .borrow_mut()
            .take()
            .expect("after-rename save result")
            .expect_err("after-rename save must report a failure"),
        lushtext_ui::ui::editor_page::EditorSaveError::DurabilityUnconfirmed { .. }
    );
    assert_eq!(
        fs_read::text(&path).expect("renamed bytes must be on disk"),
        "new bytes\n",
        "the bytes reached the destination; only the directory sync is unconfirmed"
    );
    assert!(!page.is_saving());
    assert!(page.accepts_user_edits());
    assert_eq!(
        page.save_evidence().write_classification,
        SaveWriteClassification::DurabilityUnconfirmed
    );
    editor_io::clear_save_failure_for_test();
}

/// Counts the editor's scroll-adjustment changes GTK makes *inside* a frame's
/// paint phase. A change there means the view flushed its deferred validation
/// from its snapshot (ledger A37), after the scrollbars were already allocated
/// for the frame.
///
/// The paint phase is bracketed by a one-pixel `GtkDrawingArea` prepended to
/// the page and redrawn in every frame's `before-paint`: GTK snapshots it before
/// the text view (box children snapshot in order), and its draw function runs
/// inside that snapshot, so "after the marker drew and before the frame
/// clock's `after-paint`" is the paint phase even in a frame with no layout.
struct PaintPhaseAdjustmentChanges {
    in_paint: Rc<Cell<bool>>,
    changes: Rc<Cell<u32>>,
    page: LushtextEditorPage,
    marker: gtk4::DrawingArea,
    clock: gtk4::gdk::FrameClock,
    clock_handlers: Vec<glib::SignalHandlerId>,
    adjustment_handlers: Vec<(gtk4::Adjustment, glib::SignalHandlerId)>,
}

impl PaintPhaseAdjustmentChanges {
    fn watch(page: &LushtextEditorPage) -> Self {
        let view = page.source_view();
        let clock = view
            .frame_clock()
            .expect("a realized view has a frame clock");
        let in_paint = Rc::new(Cell::new(false));
        let changes = Rc::new(Cell::new(0u32));
        let marker = gtk4::DrawingArea::builder()
            .content_width(1)
            .content_height(1)
            .build();
        {
            let in_paint = Rc::clone(&in_paint);
            marker.set_draw_func(move |_, _, _, _| in_paint.set(true));
        }
        page.prepend(&marker);
        let redraw = {
            let marker = marker.clone();
            clock.connect_before_paint(move |_| marker.queue_draw())
        };
        let leaving = Rc::clone(&in_paint);
        let clock_handler = clock.connect_after_paint(move |_| leaving.set(false));
        let mut adjustment_handlers = Vec::new();
        for adjustment in [view.hadjustment(), view.vadjustment()]
            .into_iter()
            .flatten()
        {
            let count = {
                let (in_paint, changes) = (Rc::clone(&in_paint), Rc::clone(&changes));
                move || {
                    if in_paint.get() {
                        changes.set(changes.get() + 1);
                    }
                }
            };
            let on_changed = count.clone();
            let changed_id = adjustment.connect_changed(move |_| on_changed());
            let moved_id = adjustment.connect_value_changed(move |_| count());
            adjustment_handlers.push((adjustment.clone(), changed_id));
            adjustment_handlers.push((adjustment, moved_id));
        }
        Self {
            in_paint,
            changes,
            page: page.clone(),
            marker,
            clock,
            clock_handlers: vec![redraw, clock_handler],
            adjustment_handlers,
        }
    }

    fn count(&self) -> u32 {
        self.changes.get()
    }
}

impl Drop for PaintPhaseAdjustmentChanges {
    fn drop(&mut self) {
        for handler in self.clock_handlers.drain(..) {
            self.clock.disconnect(handler);
        }
        for (adjustment, handler) in self.adjustment_handlers.drain(..) {
            adjustment.disconnect(handler);
        }
        self.page.remove(&self.marker);
        self.in_paint.set(false);
    }
}

/// Run `change` once per frame for `frames` frames (passing the 1-based
/// frame number) from the frame clock's update phase, the way GTK delivers a
/// key press: inside the frame, before its layout and paint phases, so the
/// view's validation idle cannot run in between (ledger A37). Returns once the
/// last frame settled.
fn change_in_frames(
    page: &LushtextEditorPage,
    frames: i32,
    change: impl Fn(&sourceview5::View, i32) + 'static,
) {
    let done = Rc::new(Cell::new(0));
    {
        let done = Rc::clone(&done);
        page.source_view().add_tick_callback(move |view, _clock| {
            if done.get() >= frames {
                return glib::ControlFlow::Break;
            }
            done.set(done.get() + 1);
            change(view, done.get());
            glib::ControlFlow::Continue
        });
    }
    wait_until(Duration::from_secs(10), || done.get() >= frames);
    flush_after_delay(Duration::from_millis(100));
}

/// An editor page holding one 500-character line, wrapping off and the
/// minimap off, presented with the caret and the horizontal scroll at the
/// start of the line, which is wider than the viewport.
fn present_long_line_page() -> (LushtextEditorPage, gtk4::ApplicationWindow) {
    let settings = lushtext_ui::ui::settings_writes::shared();
    settings
        .set_boolean(keys::WORD_WRAP, false)
        .expect("wrapping off");
    settings
        .set_boolean(keys::SHOW_MINIMAP, false)
        .expect("minimap off");
    settings
        .set_boolean(keys::SHOW_LINE_NUMBERS, true)
        .expect("line numbers on");

    let page = LushtextEditorPage::new();
    let words = ["lorem", "ipsum", "dolor", "sit", "amet", "consectetur"];
    let mut line = String::new();
    for word in words.iter().cycle() {
        if line.len() >= 500 {
            break;
        }
        line.push_str(word);
        line.push(' ');
    }
    page.buffer().set_text(&line);
    let window = present_editor_page(&page);
    let hadjustment = page
        .source_view()
        .hadjustment()
        .expect("the view scrolls horizontally");
    wait_until(Duration::from_secs(5), || {
        hadjustment.upper() > hadjustment.page_size() + 1.0
    });
    let buffer = page.buffer();
    buffer.place_cursor(&buffer.start_iter());
    hadjustment.set_value(0.0);
    flush_after_delay(Duration::from_millis(100));
    assert!(
        hadjustment.upper() > hadjustment.page_size() + 1.0,
        "control: the line is wider than the viewport ({} vs page {})",
        hadjustment.upper(),
        hadjustment.page_size()
    );
    (page, window)
}

/// Run `drive` on a presented page and assert it grew `adjustment`'s `upper`
/// (the `control`), changed no scroll adjustment inside a paint phase, and
/// made GTK snapshot no widget without an allocation. Destroys the window.
fn assert_scroll_changes_stay_out_of_the_snapshot(
    page: &LushtextEditorPage,
    window: &gtk4::ApplicationWindow,
    adjustment: &gtk4::Adjustment,
    control: &str,
    drive: impl FnOnce(),
) {
    assert_scroll_changes_stay_out_of_the_snapshot_with(
        page,
        window,
        adjustment,
        ("grew", |before, after| after > before),
        control,
        drive,
    );
}

/// [`assert_scroll_changes_stay_out_of_the_snapshot`] with the control's
/// expected effect on `upper` named and checked by `expected`.
fn assert_scroll_changes_stay_out_of_the_snapshot_with(
    page: &LushtextEditorPage,
    window: &gtk4::ApplicationWindow,
    adjustment: &gtk4::Adjustment,
    expected: (&str, fn(f64, f64) -> bool),
    control: &str,
    drive: impl FnOnce(),
) {
    let upper_before = adjustment.upper();

    let capture = crate::common::LogCapture::start();
    let changes = PaintPhaseAdjustmentChanges::watch(page);
    drive();
    let in_paint = changes.count();
    drop(changes);
    // `Gtk`-domain warnings and criticals.
    let warnings: Vec<String> = capture
        .entries()
        .into_iter()
        .filter(|entry| entry.domain == "Gtk")
        .map(|entry| entry.message)
        .collect();
    drop(capture);

    let (effect, holds) = expected;
    assert!(
        holds(upper_before, adjustment.upper()),
        "control: {control} {effect} the adjustment's upper ({upper_before} -> {})",
        adjustment.upper()
    );
    assert_eq!(
        in_paint, 0,
        "the view changed its scroll adjustments inside the paint phase {in_paint} times"
    );
    let allocation_warnings: Vec<&String> = warnings
        .iter()
        .filter(|message| message.contains("without a current allocation"))
        .collect();
    assert!(
        allocation_warnings.is_empty(),
        "GTK snapshotted a widget without an allocation: {allocation_warnings:#?}"
    );
    window.destroy();
    flush_events();
}

/// Typing into a line wider than the viewport must not change the editor's
/// scroll adjustments from inside the snapshot.
///
/// GtkTextView defers its line validation to an idle that a key press, which
/// GTK delivers inside the frame, cannot let run before that frame's paint;
/// its paint then flushes the validation and widens the horizontal adjustment
/// after the scrollbar was allocated, and GTK logs `Trying to snapshot
/// GtkGizmo … without a current allocation` for the scrollbar's trough
/// (ledger A37; first seen by the long-line responsiveness lane on one
/// 500-character line with wrapping off). The editor queues its view's
/// allocation on every edit and caret move, so the validation runs in the
/// layout phase instead.
#[test]
fn test_typing_in_a_long_line_keeps_adjustment_changes_out_of_the_snapshot() {
    ensure_gtk_init();
    let (page, window) = present_long_line_page();
    let hadjustment = page.source_view().hadjustment().expect("hadjustment");
    let buffer = page.buffer();
    assert_scroll_changes_stay_out_of_the_snapshot(&page, &window, &hadjustment, "typing", || {
        change_in_frames(&page, 12, move |view, _| {
            buffer.insert_interactive_at_cursor("x", true);
            view.scroll_mark_onscreen(&buffer.get_insert());
        });
    });
}

/// A tag change made inside a frame must not leave its validation to the
/// snapshot either.
///
/// GtkSourceView changes tags outside the buffer's text — the search context
/// highlights matches after a find jump, the context engine highlights syntax
/// — and a tag that changes a glyph's size invalidates the line like an edit
/// (ledger A37). The lane reproduced the scrollbar warning on find in dense
/// and 1 MB documents. Here each frame's update phase widens the line with a
/// scaled tag.
#[test]
fn test_tag_changes_in_frames_keep_adjustment_changes_out_of_the_snapshot() {
    const FRAMES: i32 = 10;
    ensure_gtk_init();
    let (page, window) = present_long_line_page();
    let buffer = page.buffer();
    let widening = gtk4::TextTag::builder().scale(1.6).build();
    buffer.tag_table().add(&widening);

    let hadjustment = page.source_view().hadjustment().expect("hadjustment");
    assert_scroll_changes_stay_out_of_the_snapshot(
        &page,
        &window,
        &hadjustment,
        "the tags",
        || {
            change_in_frames(&page, FRAMES, move |_, frame| {
                let end = buffer.iter_at_offset(frame * 10);
                buffer.apply_tag(&widening, &buffer.start_iter(), &end);
            });
        },
    );
}

/// A change of the view's bottom margin made inside a frame must not leave
/// its validation to the snapshot either.
///
/// `gtk_text_view_set_bottom_margin`, like every setter of a property that
/// changes the view's default text style, invalidates every line and queues
/// no resize, allocation or redraw, so the first paint that redraws the view
/// flushes the validation and grows the vertical adjustment's `upper` there
/// (ledger A37). The editor's end-of-document overscroll sets the bottom margin
/// from an idle after every viewport height change; the long-line lane hit the
/// scrollbar warning once, on find, after the search bar's slide, when that
/// idle ran just before a frame GTK started from its synthesized motion and the
/// frame redrew the view. Here each frame's update phase grows the margin and
/// redraws the view, which is that ordering made deterministic.
#[test]
fn test_bottom_margin_changes_in_frames_keep_adjustment_changes_out_of_the_snapshot() {
    const FRAMES: i32 = 10;
    const STEP: i32 = 10;
    ensure_gtk_init();
    let (page, window) = present_long_line_page();
    let view = page.source_view();
    let vadjustment = view.vadjustment().expect("vadjustment");

    assert_scroll_changes_stay_out_of_the_snapshot(
        &page,
        &window,
        &vadjustment,
        "the bottom margin",
        || {
            // The paint marker shrinks the viewport, and the overscroll idle
            // then resets the margin; let it, then make the content taller
            // than the viewport so every margin step grows `upper`.
            flush_after_delay(Duration::from_millis(100));
            #[expect(
                clippy::cast_possible_truncation,
                reason = "the page size is a whole number of pixels well inside i32"
            )]
            let page_height = vadjustment.page_size() as i32;
            view.set_bottom_margin(2 * page_height);
            flush_after_delay(Duration::from_millis(100));
            assert!(
                vadjustment.upper() > vadjustment.page_size(),
                "control: the margin makes the content taller than the viewport ({} vs page {})",
                vadjustment.upper(),
                vadjustment.page_size()
            );
            change_in_frames(&page, FRAMES, |view, _| {
                view.set_bottom_margin(view.bottom_margin() + STEP);
                // The setter queues no redraw; in the application a gutter, a
                // state flag or the selection redraws the view.
                view.queue_draw();
            });
        },
    );
}

/// Removing a tag from the tag table inside a frame must not leave its
/// validation to the snapshot either.
///
/// `gtk_text_tag_table_remove` strips the tag from every buffer sharing the
/// table and invalidates the ranges it covered, but emits no `remove-tag`, only
/// the table's `tag-removed` (ledger A37). GtkSourceView does this whenever a
/// search context is disposed — closing the search bar drops it, and its
/// dispose removes the context's match tag — so the long-line lane hit the
/// scrollbar warning on Escape after a find. Here each frame's update phase
/// removes a widening tag from the table and redraws the view.
#[test]
fn test_tag_table_removals_in_frames_keep_adjustment_changes_out_of_the_snapshot() {
    const FRAMES: i32 = 6;
    ensure_gtk_init();
    let (page, window) = present_long_line_page();
    let buffer = page.buffer();
    let tags: Vec<gtk4::TextTag> = (0..FRAMES)
        .map(|_| gtk4::TextTag::builder().scale(1.6).build())
        .collect();
    for (index, tag) in (0..).zip(&tags) {
        buffer.tag_table().add(tag);
        let start = buffer.iter_at_offset(index * 20);
        let end = buffer.iter_at_offset(index * 20 + 20);
        buffer.apply_tag(tag, &start, &end);
    }
    flush_after_delay(Duration::from_millis(100));

    let hadjustment = page.source_view().hadjustment().expect("hadjustment");
    assert_scroll_changes_stay_out_of_the_snapshot_with(
        &page,
        &window,
        &hadjustment,
        ("shrank", |before, after| after < before),
        "removing the tags from the table",
        || {
            let table = buffer.tag_table();
            change_in_frames(&page, FRAMES, move |view, frame| {
                let index = usize::try_from(frame - 1).expect("frames count from one");
                table.remove(&tags[index]);
                // The removal queues no redraw; in the application the
                // closing search bar redraws the view.
                view.queue_draw();
            });
        },
    );
}

/// Characters of the long paragraph the arrow-step tests type into: over the
/// C5 wrap gate's `L_WRAP_EDIT`, so it is one unwrapped display line.
const ARROW_STEP_PARAGRAPH_CHARS: usize = 10_000;
/// The longest one arrow step may block the GTK thread here. GTK's own visual
/// step on this line takes about 1.2 s (ledger A107); a logical one a few
/// milliseconds. Generous for a debug build on a loaded host.
const ARROW_STEP_CEILING: Duration = Duration::from_millis(250);

/// One `move-cursor` step of `step` on `page`'s view from `offset` (the
/// selection bound at `bound`), returning where the insert and the bound
/// landed and how long the emission took.
fn arrow_step(
    page: &LushtextEditorPage,
    step: gtk4::MovementStep,
    count: i32,
    extend: bool,
    (offset, bound): (i32, i32),
) -> ((i32, i32), Duration) {
    let buffer = page.buffer();
    buffer.select_range(
        &buffer.iter_at_offset(offset),
        &buffer.iter_at_offset(bound),
    );
    let started = std::time::Instant::now();
    page.source_view().emit_move_cursor(step, count, extend);
    let elapsed = started.elapsed();
    let insert = buffer.iter_at_mark(&buffer.get_insert()).offset();
    let selection = buffer.iter_at_mark(&buffer.selection_bound()).offset();
    ((insert, selection), elapsed)
}

#[test]
fn test_arrow_steps_in_a_long_left_to_right_paragraph_lay_nothing_out() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let _window = present_editor_page(&page);
    let text: String = "abcdefgh,"
        .chars()
        .cycle()
        .take(ARROW_STEP_PARAGRAPH_CHARS)
        .collect();
    page.buffer().set_text(&format!("{text}\nshort\n"));
    flush_after_delay(Duration::from_millis(200));
    let visual = gtk4::MovementStep::VisualPositions;
    for (count, extend, from, expected) in [
        (1, false, (5, 5), (6, 6)),
        (-1, false, (5, 5), (4, 4)),
        (1, true, (5, 5), (6, 5)),
        (1, true, (7, 5), (8, 5)),
        (-1, true, (7, 5), (6, 5)),
    ] {
        let (landed, elapsed) = arrow_step(&page, visual, count, extend, from);
        assert_eq!(
            landed, expected,
            "a step of {count} (extend {extend}) from {from:?} lands where Right/Left does"
        );
        assert!(
            elapsed < ARROW_STEP_CEILING,
            "a step of {count} (extend {extend}) in a {ARROW_STEP_PARAGRAPH_CHARS}-character \
             paragraph lays nothing out: {elapsed:?}"
        );
    }
    // A selection collapses to its edge (GTK's own path, already cheap).
    let (landed, _) = arrow_step(&page, visual, 1, false, (5, 9));
    assert_eq!(
        landed,
        (9, 9),
        "Right without Shift collapses a selection to its end"
    );
    // At the paragraph's end the step crosses into the next paragraph as before.
    let end = i32::try_from(ARROW_STEP_PARAGRAPH_CHARS).expect("fits");
    let (landed, _) = arrow_step(&page, visual, 1, false, (end, end));
    assert_eq!(
        landed,
        (end + 1, end + 1),
        "Right at the end moves to the next paragraph"
    );
}

#[test]
fn test_arrow_steps_in_a_long_paragraph_with_right_to_left_text_stay_visual() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let _window = present_editor_page(&page);
    // `abc ` then a Hebrew run, then enough ASCII to pass the threshold.
    let tail: String = " def".chars().cycle().take(1_000).collect();
    page.buffer()
        .set_text(&format!("abc \u{05d0}\u{05d1}\u{05d2}\u{05d3}{tail}\n"));
    flush_after_delay(Duration::from_millis(200));
    // Inside the right-to-left run a visual step to the right moves backwards
    // in the buffer (ledger A107: 6 -> 5), where a logical one would reach 7.
    let (landed, _) = arrow_step(&page, gtk4::MovementStep::VisualPositions, 1, false, (6, 6));
    assert_eq!(
        landed,
        (5, 5),
        "a paragraph with right-to-left text keeps GTK's visual step"
    );
}

/// Where GTK's own `move-cursor` step lands in a plain `GtkSourceView` showing
/// `text` with `direction`, from `offset`: the reference the editor's arrow
/// steps must match.
fn reference_visual_step(
    text: &str,
    direction: gtk4::TextDirection,
    count: i32,
    offset: i32,
) -> i32 {
    let view = sourceview5::View::new();
    view.set_direction(direction);
    view.buffer().set_text(text);
    let window = gtk4::Window::builder()
        .default_width(1000)
        .default_height(800)
        .child(&view)
        .build();
    present_window(&window);
    flush_after_delay(Duration::from_millis(100));
    let buffer = view.buffer();
    buffer.place_cursor(&buffer.iter_at_offset(offset));
    view.emit_move_cursor(gtk4::MovementStep::VisualPositions, count, false);
    let landed = buffer.iter_at_mark(&buffer.get_insert()).offset();
    window.destroy();
    landed
}

#[test]
fn test_arrow_steps_in_a_long_paragraph_with_no_left_to_right_text_stay_visual() {
    // A paragraph holding no right-to-left character is not necessarily laid
    // out left to right: one with no strong character at all takes its
    // direction from the paragraph before it (GtkTextView propagates it) or,
    // with none, from the view's direction. Visual and logical steps then
    // differ, so the editor must keep GTK's visual step.
    ensure_gtk_init();
    let neutral: String = "- ".chars().cycle().take(1_000).collect();
    let after_hebrew = format!("\u{05d0}\u{05d1}\u{05d2}\n{neutral}\n");
    let alone = format!("{neutral}\n");
    // A strong left-to-right character makes the paragraph left to right even
    // in a right-to-left view: the logical step stays correct there.
    let letters: String = "ab ".chars().cycle().take(1_000).collect();
    let letters = format!("{letters}\n");
    for (text, direction, offset) in [
        (&after_hebrew, gtk4::TextDirection::Ltr, 10),
        (&alone, gtk4::TextDirection::Rtl, 10),
        (&letters, gtk4::TextDirection::Rtl, 10),
    ] {
        for count in [1, -1] {
            let expected = reference_visual_step(text, direction, count, offset);
            let page = LushtextEditorPage::new();
            page.source_view().set_direction(direction);
            let _window = present_editor_page(&page);
            page.buffer().set_text(text);
            flush_after_delay(Duration::from_millis(200));
            let ((landed, _), _) = arrow_step(
                &page,
                gtk4::MovementStep::VisualPositions,
                count,
                false,
                (offset, offset),
            );
            assert_eq!(
                landed, expected,
                "a step of {count} from {offset} in a neutral paragraph ({direction:?} view) \
                 lands where GTK's visual step does"
            );
        }
    }
}

#[test]
fn test_reentrant_bookmarks_changed_invokes_nested_callback() {
    ensure_gtk_init();
    let page = LushtextEditorPage::new();
    let emissions = Rc::new(Cell::new(0u32));
    let nested_page = page.downgrade();
    let emissions_ref = Rc::clone(&emissions);

    page.connect_bookmarks_changed(move || {
        let count = emissions_ref.get().saturating_add(1);
        emissions_ref.set(count);
        if count == 1
            && let Some(page) = nested_page.upgrade()
        {
            page.buffer().insert_at_cursor("line\n");
            let _ = page.toggle_bookmark_at_cursor();
        }
    });

    let _ = page.toggle_bookmark_at_cursor();
    assert_eq!(
        emissions.get(),
        2,
        "a nested bookmarks-changed emission must still invoke the registered callback"
    );
}
