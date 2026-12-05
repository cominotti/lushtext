// SPDX-License-Identifier: GPL-3.0-or-later

//! Widget tests for `WFR-ZOOM`: persistent non-default status-bar indicator,
//! `100%` linger collapse/cancellation, click-reset with active-surface focus
//! return, Focus Mode bottom-right pill and column recalculation, proportional
//! Markdown preview zoom, `Ctrl+Scroll` and two-finger `GestureZoom` pinch,
//! multi-window synchronization, accessibility, and narrow `640 px` layout.

use std::path::Path;
use std::time::Duration;

use crate::common::{
    activate_action, ensure_gtk_init, fixture, flush_after_delay, flush_events, present_window,
    test_window, test_window_with_restored_size, wait_for_painted_frame, wait_until,
};
use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk4::gio::prelude::{ActionGroupExt, ListModelExt};
use gtk4::prelude::*;
use libadwaita::prelude::AdwDialogExt;
use lushtext_services::coordination::notifications::NotificationSeverity;
use lushtext_ui::config::keys;
use lushtext_ui::ui::editor_page::{EditorLoadState, LushtextEditorPage};
use lushtext_ui::ui::font_zoom;
use lushtext_ui::ui::markdown_preview::{LushtextMarkdownPreview, MarkdownPreviewRenderContext};
use lushtext_ui::ui::settings_writes;
use lushtext_ui::ui::window::{
    LushtextWindow, ScrollUnit, StatusZoomPhase, ZoomScrollInputOverride, ZoomTestTiming,
    set_zoom_test_timing, zoom_evidence,
};

struct TimingGuard;

impl Drop for TimingGuard {
    fn drop(&mut self) {
        set_zoom_test_timing(ZoomTestTiming::default());
        settings_writes::set_uint(keys::ZOOM_LEVEL, 100);
    }
}

fn editor_at(window: &LushtextWindow, index: i32) -> LushtextEditorPage {
    window
        .imp()
        .tab_view
        .nth_page(index)
        .child()
        .downcast::<LushtextEditorPage>()
        .expect("editor page")
}

fn open_loaded(window: &LushtextWindow, path: &Path) -> LushtextEditorPage {
    window.open_document(path);
    let index = window.imp().tab_view.n_pages() - 1;
    let editor = editor_at(window, index);
    wait_until(Duration::from_secs(10), || {
        matches!(editor.load_state(), EditorLoadState::Loaded)
    });
    flush_events();
    editor
}

fn close_all_tabs(window: &LushtextWindow) {
    let tab_view = window.imp().tab_view.clone();
    for _ in 0..32 {
        if tab_view.n_pages() == 0 {
            break;
        }
        tab_view.close_page(&tab_view.nth_page(0));
        flush_events();
    }
    assert_eq!(tab_view.n_pages(), 0);
}

fn descendants(root: &impl IsA<gtk4::Widget>) -> Vec<gtk4::Widget> {
    let mut out = Vec::new();
    let mut stack = vec![root.upcast_ref::<gtk4::Widget>().clone()];
    while let Some(widget) = stack.pop() {
        let mut child = widget.first_child();
        while let Some(node) = child {
            out.push(node.clone());
            stack.push(node.clone());
            child = node.next_sibling();
        }
    }
    out
}

fn find_scroll_controller(widget: &impl IsA<gtk4::Widget>) -> Option<gtk4::EventControllerScroll> {
    let controllers = widget.observe_controllers();
    for idx in 0..controllers.n_items() {
        if let Some(ctrl) = controllers
            .item(idx)
            .and_then(|obj| obj.downcast::<gtk4::EventControllerScroll>().ok())
        {
            return Some(ctrl);
        }
    }
    None
}

fn find_zoom_gesture(widget: &impl IsA<gtk4::Widget>) -> Option<gtk4::GestureZoom> {
    let controllers = widget.observe_controllers();
    for idx in 0..controllers.n_items() {
        if let Some(gesture) = controllers
            .item(idx)
            .and_then(|obj| obj.downcast::<gtk4::GestureZoom>().ok())
        {
            return Some(gesture);
        }
    }
    None
}

#[test]
fn test_zoom_evidence_is_side_effect_free_disposal_honest_and_non_materializing() {
    ensure_gtk_init();
    let _guard = TimingGuard;
    set_zoom_test_timing(ZoomTestTiming {
        highlight_ms: 40,
        linger_ms: 120,
        focus_pill_ms: 80,
        ..ZoomTestTiming::default()
    });

    let window = test_window();
    present_window(&window);
    window.new_tab();
    flush_events();

    let children_before = descendants(&window).len();
    let e0 = zoom_evidence(&window);
    assert_eq!(zoom_evidence(&window), e0);
    assert_eq!(descendants(&window).len(), children_before);
    assert_eq!(e0.zoom_level, 100);
    assert_eq!(e0.status_phase, StatusZoomPhase::Hidden);

    activate_action(&window, "zoom-in");
    activate_action(&window, "zoom-in");
    flush_events();
    let e1 = zoom_evidence(&window);
    assert_eq!(zoom_evidence(&window), e1);
    assert_eq!(e1.zoom_level, 120);
    assert_eq!(
        e1.status_phase,
        StatusZoomPhase::Visible {
            zoom: 120,
            highlighted: true,
        }
    );

    ActionGroupExt::activate_action(&window, "set-focus-mode", Some(&true.to_variant()));
    flush_events();
    let e2 = zoom_evidence(&window);
    assert_eq!(zoom_evidence(&window), e2);
    assert!(!e2.focus_pill_revealed);

    ActionGroupExt::activate_action(&window, "set-focus-mode", Some(&false.to_variant()));
    flush_events();

    window.close();
    flush_events();
    // SAFETY: this test window is disposed exactly once, and everything after
    // this point only reads the evidence surface.
    unsafe { window.run_dispose() };
    let disposed = zoom_evidence(&window);
    assert_eq!(disposed, zoom_evidence(&window));
    assert!(!disposed.status_revealer_revealed);
    assert!(!disposed.focus_pill_revealed);
    assert!(disposed.menu_label.is_empty());
}

#[test]
fn test_status_bar_zoom_indicator_lifecycle_linger_rapid_rezoom_and_empty_window() {
    ensure_gtk_init();
    let _guard = TimingGuard;
    set_zoom_test_timing(ZoomTestTiming {
        highlight_ms: 50,
        linger_ms: 140,
        focus_pill_ms: 90,
        ..ZoomTestTiming::default()
    });

    let window = test_window();
    present_window(&window);
    let dir = tempfile::tempdir().expect("tempdir");
    let a = dir.path().join("a.txt");
    let b = dir.path().join("b.txt");
    fixture::write_text(&a, "alpha\n");
    fixture::write_text(&b, "beta\n");
    let _ea = open_loaded(&window, &a);
    let _eb = open_loaded(&window, &b);

    // At 100% with open tabs: status bar hides indicator while hamburger shows 100%.
    let init = zoom_evidence(&window);
    assert_eq!(init.status_phase, StatusZoomPhase::Hidden);
    assert!(!init.status_revealer_revealed);
    assert_eq!(init.menu_label, "100%");

    // Publish an ordinary status message and confirm zooming does NOT flash message_area_box.
    window.publish_status_message("File saved", NotificationSeverity::Info);
    flush_events();
    wait_until(Duration::from_secs(2), || {
        let area = &window.imp().status_bar.imp().message_area_box;
        !area.has_css_class("status-pulse-info")
    });

    activate_action(&window, "zoom-in");
    activate_action(&window, "zoom-in");
    flush_events();
    let zoomed = zoom_evidence(&window);
    assert_eq!(zoomed.zoom_level, 120);
    assert!(zoomed.status_revealer_revealed);
    assert!(zoomed.status_button_sensitive);
    assert!(zoomed.status_button_can_focus);
    assert!(!zoomed.status_button_accessible_hidden);
    assert_eq!(zoomed.status_button_label, "120%");
    assert!(zoomed.status_button_highlighted);
    let area = &window.imp().status_bar.imp().message_area_box;
    assert!(!area.has_css_class("status-pulse-info"));
    assert_eq!(
        window.imp().status_bar.imp().message_label.label().as_str(),
        "File saved"
    );

    // Highlight fades back while persistent indicator remains visible.
    wait_until(Duration::from_secs(2), || {
        !zoom_evidence(&window).status_button_highlighted
    });
    assert!(zoom_evidence(&window).status_revealer_revealed);

    // Closing all tabs hides indicator immediately; opening a tab reveals 120% again.
    close_all_tabs(&window);
    let empty = zoom_evidence(&window);
    assert_eq!(empty.status_phase, StatusZoomPhase::Hidden);
    assert!(!empty.status_revealer_revealed);

    let _reopened = open_loaded(&window, &a);
    let _second = open_loaded(&window, &b);
    let restored = zoom_evidence(&window);
    assert!(restored.status_revealer_revealed);
    assert_eq!(restored.status_button_label, "120%");

    // Resetting to 100% enters non-interactive linger; switching tabs preserves it.
    activate_action(&window, "zoom-reset");
    flush_events();
    let lingering = zoom_evidence(&window);
    assert!(lingering.status_revealer_revealed);
    assert_eq!(lingering.status_button_label, "100%");
    assert!(!lingering.status_button_sensitive);
    assert!(!lingering.status_button_can_focus);
    assert!(lingering.status_button_accessible_hidden);
    assert!(lingering.status_linger_timer_armed);

    let first_page = window.imp().tab_view.nth_page(0);
    window.imp().tab_view.set_selected_page(&first_page);
    flush_events();
    assert!(zoom_evidence(&window).status_linger_timer_armed);

    // Leaving 100% during linger cancels collapse in place (100% -> 90%).
    activate_action(&window, "zoom-out");
    flush_events();
    let rezoomed = zoom_evidence(&window);
    assert_eq!(rezoomed.zoom_level, 90);
    assert!(!rezoomed.status_linger_timer_armed);
    assert!(rezoomed.status_revealer_revealed);
    assert_eq!(rezoomed.status_button_label, "90%");

    // Closing the last tab during linger cancels collapse and hides immediately.
    activate_action(&window, "zoom-reset");
    flush_events();
    assert!(zoom_evidence(&window).status_linger_timer_armed);
    close_all_tabs(&window);
    let after_close = zoom_evidence(&window);
    assert_eq!(after_close.status_phase, StatusZoomPhase::Hidden);
    assert!(!after_close.status_linger_timer_armed);
    assert!(!after_close.status_revealer_revealed);

    // Full linger expiry collapses naturally when tabs stay open.
    let _tab = open_loaded(&window, &a);
    activate_action(&window, "zoom-in");
    flush_events();
    activate_action(&window, "zoom-reset");
    flush_events();
    assert!(zoom_evidence(&window).status_revealer_revealed);
    wait_until(Duration::from_secs(2), || {
        !zoom_evidence(&window).status_revealer_revealed
    });
    assert_eq!(zoom_evidence(&window).status_phase, StatusZoomPhase::Hidden);
}

#[test]
fn test_clicking_status_bar_indicator_resets_zoom_and_returns_focus_to_active_surface() {
    ensure_gtk_init();
    let _guard = TimingGuard;
    set_zoom_test_timing(ZoomTestTiming {
        highlight_ms: 40,
        linger_ms: 120,
        ..ZoomTestTiming::default()
    });

    let dir = tempfile::tempdir().expect("tempdir");
    let md = dir.path().join("doc.md");
    fixture::write_text(&md, "# Heading\n\nBody paragraph.\n");

    let window = test_window();
    present_window(&window);
    let editor = open_loaded(&window, &md);

    activate_action(&window, "zoom-in");
    activate_action(&window, "zoom-in");
    activate_action(&window, "zoom-in");
    flush_events();
    assert_eq!(zoom_evidence(&window).zoom_level, 130);

    // Click indicator in source-editing mode -> resets to 100% and focuses editor.
    window.imp().status_bar.zoom_button().emit_clicked();
    flush_events();
    assert_eq!(zoom_evidence(&window).zoom_level, 100);
    wait_until(Duration::from_secs(2), || {
        gtk4::prelude::GtkWindowExt::focus(&window).is_some_and(|w| {
            let view: gtk4::Widget = editor.source_view().clone().upcast();
            w == view || w.is_ancestor(&view)
        })
    });

    // Enter preview-only mode and zoom to 130%, then click indicator -> focuses preview text_view.
    activate_action(&window, "toggle-preview-mode");
    flush_events();
    assert!(window.imp().preview().is_preview_only());
    activate_action(&window, "zoom-in");
    activate_action(&window, "zoom-in");
    activate_action(&window, "zoom-in");
    flush_events();

    window.imp().status_bar.zoom_button().emit_clicked();
    flush_events();
    assert_eq!(zoom_evidence(&window).zoom_level, 100);
    let preview_view: gtk4::Widget = window.imp().markdown_preview.text_view().upcast();
    wait_until(Duration::from_secs(2), || {
        gtk4::prelude::GtkWindowExt::focus(&window)
            .is_some_and(|w| w == preview_view || w.is_ancestor(&preview_view))
    });
}

#[test]
fn test_zoom_action_enablement_and_multi_window_synchronization() {
    ensure_gtk_init();
    let _guard = TimingGuard;

    let first = test_window();
    present_window(&first);
    first.new_tab();
    flush_events();

    let app = first.application().expect("app");
    let second = LushtextWindow::new(app.downcast_ref().expect("adwaita app"));
    present_window(&second);
    second.new_tab();
    flush_events();

    settings_writes::set_uint(keys::ZOOM_LEVEL, 400);
    flush_events();
    for win in [&first, &second] {
        let ev = zoom_evidence(win);
        assert_eq!(ev.zoom_level, 400);
        assert_eq!(ev.status_button_label, "400%");
        assert_eq!(ev.menu_label, "400%");
        assert!(!ev.zoom_in_action_enabled);
        assert!(!ev.menu_zoom_in_sensitive);
        assert!(ev.zoom_out_action_enabled);
        assert!(ev.menu_zoom_out_sensitive);
        assert!(ev.zoom_reset_action_enabled);
    }

    settings_writes::set_uint(keys::ZOOM_LEVEL, 50);
    flush_events();
    for win in [&first, &second] {
        let ev = zoom_evidence(win);
        assert_eq!(ev.zoom_level, 50);
        assert_eq!(ev.status_button_label, "50%");
        assert_eq!(ev.menu_label, "50%");
        assert!(ev.zoom_in_action_enabled);
        assert!(ev.menu_zoom_in_sensitive);
        assert!(!ev.zoom_out_action_enabled);
        assert!(!ev.menu_zoom_out_sensitive);
        assert!(ev.zoom_reset_action_enabled);
    }

    second.destroy();
    flush_events();
}

#[test]
fn test_focus_mode_zoom_pill_and_column_recalculation() {
    ensure_gtk_init();
    let _guard = TimingGuard;
    set_zoom_test_timing(ZoomTestTiming {
        highlight_ms: 40,
        linger_ms: 100,
        focus_pill_ms: 120,
        ..ZoomTestTiming::default()
    });

    let dir = tempfile::tempdir().expect("tempdir");
    let md = dir.path().join("focus.md");
    fixture::write_text(&md, "# Focus\n\nSome prose.\n\n```rust\nlet x = 1;\n```\n");

    let window = test_window_with_restored_size(1200, 800);
    present_window(&window);
    let editor = open_loaded(&window, &md);

    settings_writes::set_uint(keys::ZOOM_LEVEL, 120);
    flush_events();

    // Entering Focus Mode without zooming must keep the zoom pill hidden.
    ActionGroupExt::activate_action(&window, "set-focus-mode", Some(&true.to_variant()));
    flush_events();
    let on_enter = zoom_evidence(&window);
    assert!(!on_enter.focus_pill_revealed);
    assert!(on_enter.focus_pill_accessible_hidden);
    assert!(!on_enter.focus_pill_can_target);

    wait_until(Duration::from_secs(2), || {
        wait_for_painted_frame(&window);
        window.is_fullscreen()
            && editor.source_view().width() > 0
            && editor.focus_mode_left_margin() > 24
    });
    let margin_120 = editor.focus_mode_left_margin();
    settings_writes::set_uint(keys::ZOOM_LEVEL, 180);
    flush_events();
    let zoomed = zoom_evidence(&window);
    assert!(zoomed.focus_pill_revealed);
    assert_eq!(zoomed.focus_pill_label, "180%");
    assert!(!zoomed.focus_pill_accessible_hidden);
    assert!(!zoomed.focus_pill_can_target);
    wait_until(Duration::from_secs(2), || {
        wait_for_painted_frame(&window);
        editor.focus_mode_left_margin() != margin_120
    });
    let margin_180 = editor.focus_mode_left_margin();
    assert_ne!(
        margin_180, margin_120,
        "Focus Mode source column margins must recalculate on zoom"
    );

    // Wait for Focus Mode pill auto-expiry without losing editor focus.
    wait_until(Duration::from_secs(2), || {
        !zoom_evidence(&window).focus_pill_revealed
    });
    assert!(zoom_evidence(&window).focus_pill_accessible_hidden);

    // Resetting to 100% inside Focus Mode still shows the ephemeral 100% pill, then switch to preview-only and zoom.
    activate_action(&window, "zoom-reset");
    flush_events();
    assert!(zoom_evidence(&window).focus_pill_revealed);
    assert_eq!(zoom_evidence(&window).focus_pill_label, "100%");

    activate_action(&window, "toggle-preview-mode");
    flush_events();
    wait_until(Duration::from_secs(2), || {
        window.imp().markdown_preview.is_showing_content()
    });
    wait_until(Duration::from_secs(2), || {
        wait_for_painted_frame(&window);
        window.imp().markdown_preview.text_view().width() > 0
            && window.imp().markdown_preview.content_margins().0 > 24
    });
    let (preview_left_100, _) = window.imp().markdown_preview.content_margins();
    let preview_traversals_before = window
        .imp()
        .markdown_preview
        .evidence()
        .code_blocks
        .width_traversal_count;
    settings_writes::set_uint(keys::ZOOM_LEVEL, 250);
    flush_events();
    assert!(zoom_evidence(&window).focus_pill_revealed);
    assert_eq!(zoom_evidence(&window).focus_pill_label, "250%");
    wait_until(Duration::from_secs(2), || {
        wait_for_painted_frame(&window);
        window.imp().markdown_preview.content_margins().0 != preview_left_100
    });
    let (preview_left_250, _) = window.imp().markdown_preview.content_margins();
    assert_ne!(
        preview_left_250, preview_left_100,
        "Focus Mode preview-only column margins must recalculate on zoom"
    );
    assert!(
        window
            .imp()
            .markdown_preview
            .evidence()
            .code_blocks
            .width_traversal_count
            > preview_traversals_before,
        "zoom change that updates Focus Mode preview column width must refresh embedded code-block widths"
    );

    // Exiting Focus Mode hides the pill immediately and hands non-default zoom off to status bar.
    ActionGroupExt::activate_action(&window, "set-focus-mode", Some(&false.to_variant()));
    flush_events();
    let on_exit = zoom_evidence(&window);
    assert!(!on_exit.focus_pill_revealed);
    assert!(!on_exit.focus_pill_timer_armed);
    assert!(on_exit.status_revealer_revealed);
    assert_eq!(on_exit.status_button_label, "250%");
}

#[test]
fn test_markdown_preview_proportional_zoom_and_notes_preview_scaling() {
    ensure_gtk_init();
    let _guard = TimingGuard;

    let tempdir = tempfile::tempdir().expect("tempdir");
    fixture::write_text(
        &tempdir.path().join("diagram.svg"),
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="160" height="100"><rect width="160" height="100" fill="#1565c0"/></svg>"##,
    );
    let md_path = tempdir.path().join("readme.md");
    fixture::write_text(
        &md_path,
        "# Main Heading\n\nBody paragraph text.\n\n> Note alert quote\n\n| A | B |\n| --- | --- |\n| cell1 | cell2 |\n\n```rust\nfn demo() {}\n```\n\n![Diagram](diagram.svg)\n",
    );

    let window = test_window();
    present_window(&window);
    let _editor = open_loaded(&window, &md_path);
    activate_action(&window, "toggle-preview-mode");
    flush_events();

    let preview = window.imp().markdown_preview.clone();
    wait_until(Duration::from_secs(5), || {
        !preview.render_pending()
            && !descendants(&preview)
                .into_iter()
                .filter_map(|w| w.downcast::<gtk4::Picture>().ok())
                .collect::<Vec<_>>()
                .is_empty()
    });
    wait_for_painted_frame(&window);
    flush_after_delay(Duration::from_millis(50));

    let preview_view = preview.text_view();
    let start = preview_view.buffer().start_iter();
    let body_line_height_100 = preview_view.line_yrange(&start).1;
    let decoded_before = preview.evidence().images.decoded_results;
    let providers_before = font_zoom::evidence().provider_loads;

    let code_view = descendants(&preview)
        .into_iter()
        .filter_map(|w| w.downcast::<sourceview5::View>().ok())
        .find(|w| w.has_css_class("markdown-code-block-view"))
        .expect("embedded code block source view");
    let code_start = code_view.buffer().start_iter();
    let code_line_100 = code_view.line_yrange(&code_start).1;

    // Step to 200% so prose visibly doubles without reloading CSS or re-decoding images.
    settings_writes::set_uint(keys::ZOOM_LEVEL, 200);
    flush_events();
    wait_for_painted_frame(&window);
    flush_after_delay(Duration::from_millis(50));

    let providers_after = font_zoom::evidence().provider_loads;
    assert_eq!(
        providers_after, providers_before,
        "preview zoom must swap classes without reloading CSS providers (A86)"
    );
    assert!(
        font_zoom::provider_texts()
            .iter()
            .any(|css| css.contains(".tab-content-preview-surface > text")
                && css.contains("font-size: 200%;")),
        "provider text must emit preview percentage rule"
    );

    let start_200 = preview_view.buffer().start_iter();
    let body_line_height_200 = preview_view.line_yrange(&start_200).1;
    assert!(
        body_line_height_200 > body_line_height_100,
        "Markdown heading/prose must scale at 200% ({body_line_height_100} -> {body_line_height_200})"
    );

    let code_start_200 = code_view.buffer().start_iter();
    let code_line_200 = code_view.line_yrange(&code_start_200).1;
    assert!(
        code_line_200 > code_line_100 && code_line_200 <= code_line_100 * 3,
        "embedded monospace code block must scale once at 200% ({code_line_100} -> {code_line_200}), not 400% compound"
    );

    assert_eq!(
        preview.evidence().images.decoded_results,
        decoded_before,
        "zoom changes must not re-decode local preview images"
    );
    let picture = descendants(&preview)
        .into_iter()
        .filter_map(|w| w.downcast::<gtk4::Picture>().ok())
        .next()
        .expect("preview image picture");
    let intrinsic_width = picture
        .paintable()
        .expect("preview picture paintable")
        .intrinsic_width();
    let measured_nat_width = picture.measure(gtk4::Orientation::Horizontal, -1).1;
    assert!((72..=640).contains(&intrinsic_width));
    assert!((72..=640).contains(&measured_nat_width));
    let code_block_container = descendants(&preview)
        .into_iter()
        .find(|w| w.has_css_class("markdown-code-block"))
        .expect("embedded code block container");
    assert!(
        code_block_container.width_request() > 0,
        "embedded code block container must remain sized to the preview column after zoom"
    );

    // Notes-hosted LushtextMarkdownPreview scales and accepts surface zoom gestures too.
    let notes_preview = LushtextMarkdownPreview::new();
    let _ctx = MarkdownPreviewRenderContext::default();
    notes_preview.render_markdown("# Note\n\nBody\n");
    assert!(font_zoom::is_registered(&notes_preview.text_view()));
    assert!(find_scroll_controller(&notes_preview.imp().scrolled_window.get()).is_some());
    assert!(find_zoom_gesture(&notes_preview.imp().scrolled_window.get()).is_some());
}

#[test]
fn test_ctrl_scroll_and_pinch_gestures_and_protected_view_compatibility() {
    ensure_gtk_init();
    let _guard = TimingGuard;

    let tempdir = tempfile::tempdir().expect("tempdir");
    let path = tempdir.path().join("sample.md");
    let mut text = String::from("# Scroll & Pinch\n\n");
    for idx in 0..80 {
        text.push_str(&format!(
            "Line {idx}: content for scroll invariance test.\n"
        ));
    }
    text.push_str("\n```rust\n");
    for idx in 0..40 {
        text.push_str(&format!(
            "let nested_line_{idx} = \"very long horizontal content {};\";\n",
            "x".repeat(80)
        ));
    }
    text.push_str("```\n");
    fixture::write_text(&path, &text);

    let window = test_window();
    present_window(&window);
    let editor = open_loaded(&window, &path);

    let editor_scroller = editor.imp().scrolled_window.get();
    let scroll_ctrl = find_scroll_controller(&editor_scroller).expect("editor scroll controller");
    assert_eq!(
        scroll_ctrl.propagation_phase(),
        gtk4::PropagationPhase::Capture
    );
    assert_eq!(
        scroll_ctrl.flags(),
        gtk4::EventControllerScrollFlags::BOTH_AXES
    );
    assert!(find_zoom_gesture(&editor_scroller).is_some());

    // Chrome outside editor/preview ignores Ctrl+Scroll zoom.
    assert!(find_zoom_gesture(&*window.imp().sidebar).is_none());
    assert!(find_zoom_gesture(&*window.imp().search_panel).is_none());
    assert!(find_zoom_gesture(&*window.imp().tab_bar).is_none());

    // Non-Ctrl scroll passes through without changing zoom.
    set_zoom_test_timing(ZoomTestTiming {
        scroll_input: ZoomScrollInputOverride::WithoutCtrl(ScrollUnit::Wheel),
        ..ZoomTestTiming::default()
    });
    let consumed_plain = scroll_ctrl.emit_by_name::<bool>("scroll", &[&0.0f64, &-1.0f64]);
    assert!(!consumed_plain);
    assert_eq!(zoom_evidence(&window).zoom_level, 100);

    // Ctrl+Scroll discrete Wheel Up zooms 100 -> 110 and stops propagation.
    set_zoom_test_timing(ZoomTestTiming {
        scroll_input: ZoomScrollInputOverride::WithCtrl(ScrollUnit::Wheel),
        ..ZoomTestTiming::default()
    });
    let consumed_up = scroll_ctrl.emit_by_name::<bool>("scroll", &[&0.0f64, &-1.0f64]);
    assert!(consumed_up);
    assert_eq!(zoom_evidence(&window).zoom_level, 110);

    // Touchpad Surface accumulation: horizontal leak consumed, reversal & scroll-end reset remainder.
    set_zoom_test_timing(ZoomTestTiming {
        scroll_input: ZoomScrollInputOverride::WithCtrl(ScrollUnit::Surface),
        ..ZoomTestTiming::default()
    });
    assert!(scroll_ctrl.emit_by_name::<bool>("scroll", &[&4.0f64, &-18.0f64]));
    assert_eq!(zoom_evidence(&window).zoom_level, 110);
    scroll_ctrl.emit_by_name::<()>("scroll-end", &[]);
    // Because scroll-end cleared the -18 remainder, another -18 should NOT step yet!
    assert!(scroll_ctrl.emit_by_name::<bool>("scroll", &[&0.0f64, &-18.0f64]));
    assert_eq!(zoom_evidence(&window).zoom_level, 110);
    // Crossing 32 cumulative delta steps 110 -> 120.
    assert!(scroll_ctrl.emit_by_name::<bool>("scroll", &[&0.0f64, &-20.0f64]));
    assert_eq!(zoom_evidence(&window).zoom_level, 120);

    // Nested preview code block scroller stays untouched while Ctrl+Scroll on preview zooms.
    activate_action(&window, "toggle-preview-mode");
    flush_events();
    let preview = window.imp().markdown_preview.clone();
    wait_until(Duration::from_secs(5), || !preview.render_pending());
    let preview_scroller = preview.imp().scrolled_window.get();
    let preview_scroll = find_scroll_controller(&preview_scroller).expect("preview scroll ctrl");
    preview_scroller.vadjustment().set_value(0.0);
    assert!(preview_scroll.emit_by_name::<bool>("scroll", &[&0.0f64, &1.0f64]));
    // Using Wheel unit for quick check back down to 110.
    set_zoom_test_timing(ZoomTestTiming {
        scroll_input: ZoomScrollInputOverride::WithCtrl(ScrollUnit::Wheel),
        ..ZoomTestTiming::default()
    });
    assert!(preview_scroll.emit_by_name::<bool>("scroll", &[&0.0f64, &1.0f64]));
    assert_eq!(zoom_evidence(&window).zoom_level, 110);
    assert!((preview_scroller.vadjustment().value() - 0.0).abs() < f64::EPSILON);

    // Pinch GtkGestureZoom: deadzone, 1.22x quantization, hysteresis, cancel, zero CSS reloads.
    set_zoom_test_timing(ZoomTestTiming::default());
    settings_writes::set_uint(keys::ZOOM_LEVEL, 100);
    flush_events();
    let providers_before = font_zoom::evidence().provider_loads;
    let pinch = find_zoom_gesture(&preview_scroller).expect("preview pinch gesture");
    let seq: Option<&gtk4::gdk::EventSequence> = None;
    pinch.emit_by_name::<()>("begin", &[&seq]);
    pinch.emit_by_name::<()>("scale-changed", &[&1.04f64]);
    assert_eq!(zoom_evidence(&window).zoom_level, 100);
    pinch.emit_by_name::<()>("scale-changed", &[&1.22f64]);
    assert_eq!(zoom_evidence(&window).zoom_level, 120);
    pinch.emit_by_name::<()>("scale-changed", &[&1.145f64]);
    assert_eq!(zoom_evidence(&window).zoom_level, 120);
    pinch.emit_by_name::<()>("cancel", &[&seq]);
    assert_eq!(zoom_evidence(&window).zoom_level, 120);
    assert_eq!(font_zoom::evidence().provider_loads, providers_before);

    // Protected View long-line document still accepts zoom gestures cleanly.
    let long_line_path = tempdir.path().join("protected.txt");
    fixture::write_text(&long_line_path, &"a".repeat(60_000));
    let protected = open_loaded(&window, &long_line_path);
    assert!(protected.is_protected_view());
    let prot_pinch = find_zoom_gesture(&protected.imp().scrolled_window.get()).expect("prot pinch");
    prot_pinch.emit_by_name::<()>("begin", &[&seq]);
    prot_pinch.emit_by_name::<()>("scale-changed", &[&0.80f64]);
    prot_pinch.emit_by_name::<()>("end", &[&seq]);
    assert_eq!(zoom_evidence(&window).zoom_level, 100);
}

#[test]
fn test_zoom_narrow_status_bar_accessibility_and_shortcuts_ui() {
    ensure_gtk_init();
    let _guard = TimingGuard;

    let window = test_window_with_restored_size(640, 480);
    present_window(&window);
    let tempdir = tempfile::tempdir().expect("tempdir");
    fixture::write_text(
        &tempdir.path().join(".editorconfig"),
        "root = true\n[*]\nindent_style = space\nindent_size = 2\n",
    );
    let doc = tempdir.path().join("narrow.rs");
    fixture::write_text(&doc, "fn main() {}\n");
    let _editor = open_loaded(&window, &doc);

    settings_writes::set_uint(keys::ZOOM_LEVEL, 400);
    window.publish_status_message(
        "Very long status notification message that must ellipsize inside narrow windows",
        NotificationSeverity::Info,
    );
    flush_events();
    wait_for_painted_frame(&window);
    flush_after_delay(Duration::from_millis(50));

    let bar = window.imp().status_bar.clone();
    assert!(bar.height() < 64, "status bar stayed single-row");
    assert!(bar.zoom_button().width() >= 44);
    assert!(bar.imp().line_ending_button.width() > 0);
    assert!(bar.imp().encoding_button.width() > 0);
    assert!(bar.imp().message_label.width() > 0);

    let ev = zoom_evidence(&window);
    assert!(ev.announcements >= 1);
    assert!(
        ev.last_announcement
            .as_deref()
            .is_some_and(|msg| msg.contains("400%"))
    );

    // Shortcuts UI parses cleanly via GtkBuilder with zero runtime warnings.
    let builder = gtk4::Builder::from_resource("/dev/cominotti/lushtext/ui/shortcuts.ui");
    let dialog = builder
        .object::<libadwaita::ShortcutsDialog>("shortcuts_dialog")
        .expect("shortcuts_dialog parses cleanly");
    assert_eq!(dialog.title().as_str(), "Keyboard Shortcuts");
}

struct MinimapAnimationGuard {
    show_minimap: bool,
    zoom_level: u32,
    previous_enable_animations: Option<bool>,
}

impl MinimapAnimationGuard {
    fn capture(enable_animations: bool) -> Self {
        let settings = settings_writes::shared();
        let previous_enable_animations = gtk4::gdk::Display::default().map(|display| {
            let gtk_settings = gtk4::Settings::for_display(&display);
            let prev = gtk_settings.is_gtk_enable_animations();
            gtk_settings.set_gtk_enable_animations(enable_animations);
            prev
        });
        Self {
            show_minimap: settings.boolean(keys::SHOW_MINIMAP),
            zoom_level: settings.uint(keys::ZOOM_LEVEL),
            previous_enable_animations,
        }
    }
}

impl Drop for MinimapAnimationGuard {
    fn drop(&mut self) {
        if let Some(prev) = self.previous_enable_animations
            && let Some(display) = gtk4::gdk::Display::default()
        {
            gtk4::Settings::for_display(&display).set_gtk_enable_animations(prev);
        }
        settings_writes::set_uint(keys::ZOOM_LEVEL, self.zoom_level);
        settings_writes::set_boolean(keys::SHOW_MINIMAP, self.show_minimap);
        flush_events();
    }
}

#[test]
fn test_zoom_arms_and_coalesces_minimap_viewport_indicator_animation() {
    ensure_gtk_init();
    let _timing_guard = TimingGuard;
    let _anim_guard = MinimapAnimationGuard::capture(true);
    settings_writes::set_boolean(keys::SHOW_MINIMAP, true);
    settings_writes::set_uint(keys::ZOOM_LEVEL, 100);

    let window = test_window();
    window.set_default_size(1100, 760);
    present_window(&window);
    let tempdir = tempfile::tempdir().expect("tempdir");

    // 1. A source map starting at 0 bottom_margin preserves 0 across zoom prediction (`0 -> 0`).
    let short_path = tempdir.path().join("short.txt");
    fixture::write_text(&short_path, "one\ntwo\nthree\n");
    let short_editor = open_loaded(&window, &short_path);
    wait_for_painted_frame(&window);
    wait_until(Duration::from_secs(3), || {
        !short_editor.minimap_evidence().work_pending
    });
    let short_map = short_editor
        .minimap_source_map_widget()
        .expect("short source map");
    short_map.set_bottom_margin(0);
    assert_eq!(short_map.bottom_margin(), 0);
    activate_action(&window, "zoom-in");
    flush_events();
    assert_eq!(
        short_map.bottom_margin(),
        0,
        "0 bottom_margin must stay 0 across zoom prediction"
    );
    wait_until(Duration::from_secs(3), || {
        !short_editor.minimap_evidence().work_pending
    });
    settings_writes::set_uint(keys::ZOOM_LEVEL, 100);
    wait_until(Duration::from_secs(3), || {
        !font_zoom::swap_pending() && !short_editor.minimap_evidence().work_pending
    });

    // 2. Scrolled non-dense wrapped doc arms zoom transition, coalesces burst, and animates smoothly.
    let long_path = tempdir.path().join("long-wrapped.txt");
    let body: String = (0..260)
        .map(|i| format!("line {i:03}: {}", "wrap ".repeat(8)))
        .collect::<Vec<_>>()
        .join("\n");
    fixture::write_text(&long_path, &body);
    let editor = open_loaded(&window, &long_path);
    assert!(
        editor.document_scale_evidence().worst_batch_chars
            <= lushtext_model::document::buffer_replacement::V_SLICE,
        "non-dense fixture must exercise ZoomTransitionArmed path"
    );
    wait_for_painted_frame(&window);
    wait_until(Duration::from_secs(5), || {
        !font_zoom::swap_pending()
            && !editor.minimap_evidence().work_pending
            && editor
                .minimap_evidence()
                .viewport_indicator_band_px
                .is_some()
    });
    if let Some(vadj) = editor.source_view().vadjustment() {
        let mid = ((vadj.upper() - vadj.page_size()).max(0.0)) * 0.5;
        vadj.set_value(mid);
        wait_for_painted_frame(&window);
    }

    let before_margin = editor
        .minimap_source_map_widget()
        .expect("source map")
        .bottom_margin();
    let sv_ver = (
        sourceview5::major_version(),
        sourceview5::minor_version(),
        sourceview5::micro_version(),
    );
    let expected_110 =
        lushtext_model::document::minimap_viewport::predict_scaled_source_map_bottom_margin(
            before_margin,
            editor
                .minimap_source_map_widget()
                .expect("source map")
                .top_margin(),
            lushtext_model::document::minimap_viewport::ZoomScaleTransition {
                old_zoom: 100,
                new_zoom: 110,
            },
        )
        .expect("predicted margin for 100->110");
    let map = editor.minimap_source_map_widget().expect("source map");
    let before_zoom_ticks = editor.minimap_evidence().viewport_indicator_ticks;

    // Rapid 3-step zoom burst within one main-loop batch coalesces into one 120 ms settle.
    activate_action(&window, "zoom-in");
    if sv_ver.0 > 5 || (sv_ver.0 == 5 && sv_ver.1 >= 22) {
        assert!(
            before_margin == 0
                || expected_110.abs_diff(before_margin) <= 1
                || map.bottom_margin() == expected_110,
            "single zoom-in predictive bottom_margin {} must match predicted {} (from {})",
            map.bottom_margin(),
            expected_110,
            before_margin
        );
    }
    activate_action(&window, "zoom-in");
    activate_action(&window, "zoom-in");
    let mid_burst = editor.minimap_evidence();
    assert!(
        mid_burst.viewport_indicator_armed && mid_burst.zoom_settle_pending,
        "zoom burst must arm transition AND coalesced zoom_settle synchronously; armed={} settle={} animating={} band={:?} swap_pending={}",
        mid_burst.viewport_indicator_armed,
        mid_burst.zoom_settle_pending,
        mid_burst.viewport_indicator_animating,
        mid_burst.viewport_indicator_band_px,
        font_zoom::swap_pending(),
    );
    assert!(
        map.bottom_margin() > 0,
        "scrolled doc bottom_margin must stay positive under predictive scaling"
    );

    let mut observed_animating = false;
    wait_until(Duration::from_secs(5), || {
        let ev = editor.minimap_evidence();
        if ev.viewport_indicator_animating {
            observed_animating = true;
        }
        !font_zoom::swap_pending()
            && !ev.zoom_settle_pending
            && !ev.viewport_indicator_animating
            && !ev.work_pending
    });
    assert!(
        observed_animating,
        "animated zoom must observe intermediate animating state before settle"
    );
    let settled_animated = editor.minimap_evidence();
    assert!(
        settled_animated.viewport_indicator_ticks > before_zoom_ticks,
        "Q24 easing must drive at least one animation tick when animations are enabled"
    );
    assert_eq!(
        settled_animated.viewport_indicator_band_px,
        settled_animated.viewport_indicator_target_px
    );

    // Hysteresis gate: `±1 px` margin delta is suppressed cleanly.
    assert!(
        !lushtext_model::document::minimap_viewport::should_apply_bottom_margin_update(40, 41),
        "1 px margin churn above 0 must be suppressed by hysteresis"
    );

    // 3. Reduced motion snaps immediately with zero additional ticks.
    if let Some(display) = gtk4::gdk::Display::default() {
        gtk4::Settings::for_display(&display).set_gtk_enable_animations(false);
    }
    let ticks_before_reduced = editor.minimap_evidence().viewport_indicator_ticks;
    activate_action(&window, "zoom-out");
    wait_until(Duration::from_secs(5), || {
        let ev = editor.minimap_evidence();
        !font_zoom::swap_pending()
            && !ev.zoom_settle_pending
            && !ev.viewport_indicator_animating
            && !ev.work_pending
    });
    let settled_reduced = editor.minimap_evidence();
    assert_eq!(
        settled_reduced.viewport_indicator_ticks, ticks_before_reduced,
        "reduced motion must snap directly without frame ticks"
    );
    assert_eq!(
        settled_reduced.viewport_indicator_band_px,
        settled_reduced.viewport_indicator_target_px
    );

    drop(_anim_guard);
    drop(_timing_guard);
    flush_events();
    window.destroy();
    flush_events();
}

#[test]
fn test_zoom_unmap_tab_switch_and_off_grid_swap_ordering() {
    ensure_gtk_init();
    let _timing_guard = TimingGuard;
    let _anim_guard = MinimapAnimationGuard::capture(true);
    settings_writes::set_boolean(keys::SHOW_MINIMAP, true);
    settings_writes::set_uint(keys::ZOOM_LEVEL, 100);

    let window = test_window();
    window.set_default_size(1100, 760);
    present_window(&window);
    let tempdir = tempfile::tempdir().expect("tempdir");

    let doc1 = tempdir.path().join("tab1.txt");
    let doc2 = tempdir.path().join("tab2.txt");
    let body: String = (0..320)
        .map(|i| format!("line {i:03}: {}", "token ".repeat(20)))
        .collect::<Vec<_>>()
        .join("\n");
    fixture::write_text(&doc1, &body);
    fixture::write_text(&doc2, "second tab\n");
    let editor1 = open_loaded(&window, &doc1);
    let _editor2 = open_loaded(&window, &doc2);
    let page1 = window.imp().tab_view.nth_page(0);
    let page2 = window.imp().tab_view.nth_page(1);
    window.imp().tab_view.set_selected_page(&page1);
    wait_for_painted_frame(&window);
    wait_until(Duration::from_secs(5), || {
        !font_zoom::swap_pending()
            && !editor1.minimap_evidence().work_pending
            && editor1
                .minimap_evidence()
                .viewport_indicator_band_px
                .is_some()
    });

    // Zoom `tab1`, then switch to `tab2` immediately while `zoom_settle` is still pending.
    activate_action(&window, "zoom-in");
    assert!(
        editor1.minimap_evidence().work_pending,
        "zoom must mark active editor minimap work outstanding before tab switch"
    );
    window.imp().tab_view.set_selected_page(&page2);
    wait_for_painted_frame(&window);
    let bg_ev = editor1.minimap_evidence();
    assert!(!bg_ev.zoom_settle_pending, "unmap must clear zoom_settle");
    assert!(
        !bg_ev.viewport_indicator_armed,
        "unmap must clear ZoomTransitionArmed"
    );
    assert!(
        !bg_ev.viewport_indicator_animating,
        "unmap must stop frame ticks"
    );
    wait_until(Duration::from_secs(2), || {
        !editor1.minimap_evidence().work_pending
    });

    // Switching back re-initializes and tracks cleanly.
    window.imp().tab_view.set_selected_page(&page1);
    wait_for_painted_frame(&window);
    wait_until(Duration::from_secs(5), || {
        !editor1.minimap_evidence().work_pending
    });
    assert!(
        editor1
            .minimap_evidence()
            .viewport_indicator_band_px
            .is_some()
    );

    // Off-grid zoom step (`105%`) defers transition via `font_zoom::swap_pending()` without stalling.
    settings_writes::set_uint(keys::ZOOM_LEVEL, 105);
    wait_until(Duration::from_secs(5), || {
        let ev = editor1.minimap_evidence();
        !font_zoom::swap_pending()
            && !ev.zoom_settle_pending
            && !ev.viewport_indicator_animating
            && !ev.work_pending
    });
    assert_eq!(
        editor1.minimap_evidence().viewport_indicator_band_px,
        editor1.minimap_evidence().viewport_indicator_target_px
    );

    drop(_anim_guard);
    drop(_timing_guard);
    flush_events();
    window.destroy();
    flush_events();
}
