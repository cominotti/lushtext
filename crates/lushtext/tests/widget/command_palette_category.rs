// SPDX-License-Identifier: GPL-3.0-or-later

//! Widget tests for the command palette's "More" rows and category view
//! (`drill-down-palette-categories`, tasks 3.1–3.8): no visible loss, ranking
//! identity, leaving one level per Escape, freshness, no item walk,
//! accessibility, the uncounted note source, and More-row activation.

use crate::common::{
    ensure_gtk_init, fixture, flush_events, isolated_data_dir, present_window, wait_until,
};
use glib::prelude::ToValue;
use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk4::prelude::*;
use lushtext_model::budgets::responsiveness_budget::B_SETTLE_US;
use lushtext_model::persistence::bookmark::BookmarkRecord;
use lushtext_model::values::{LineIndex, SharedPath};
use lushtext_model::workspace::palette::{
    FileOrdinal, PaletteCategory, PaletteFileEntry, PaletteFileIdentity, PaletteNoteCategory,
    PaletteNoteEntry, PaletteNoteTarget, SearchMode,
};
use lushtext_services::palette::{FileIndex, MAX_INDEXED_FILES};
use lushtext_ui::ui::command_palette::item::PaletteItem;
use lushtext_ui::ui::command_palette::policy::MAX_CATEGORY_VIEW_ROWS;
use lushtext_ui::ui::command_palette::{CommandPaletteTestPolicy, LushtextCommandPalette};
use lushtext_ui::ui::editor_page::LushtextEditorPage;
use lushtext_ui::ui::window::LushtextWindow;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

/// GTK's realized-row cap for one list view (ledger A1: about 205).
const REALIZED_ROWS: u64 = 205;

/// Restores the palette's production posture on scope exit.
struct PolicyReset;

impl Drop for PolicyReset {
    fn drop(&mut self) {
        CommandPaletteTestPolicy::reset();
        lushtext_ui::ui::window::set_notes_browser_budgets_for_test(0, 0);
    }
}

fn synthetic_index(count: usize) -> FileIndex {
    let root = SharedPath::from("/synthetic/category");
    // Streamed: a 2^20-file fixture never holds its files as owned rows.
    FileIndex::from_paths((0..count).map(|index| {
        let path = root.join(format!("d{}/f-{index:06}.rs", index % 13));
        (
            path.clone(),
            PaletteFileIdentity::canonical(path),
            root.clone(),
        )
    }))
}

fn file_path(index: &FileIndex, position: usize) -> PathBuf {
    index
        .file(FileOrdinal(
            u32::try_from(position).expect("an index position"),
        ))
        .expect("a file at the position")
        .path()
}

fn open_tabs_for(index: &FileIndex, count: usize) -> Vec<PaletteFileEntry> {
    index
        .files()
        .take(count)
        .map(|file| {
            PaletteFileEntry::new(
                file.name().to_string(),
                file.relative_display(),
                file.path(),
                file.identity(),
            )
        })
        .collect()
}

fn bookmark_notes(count: usize) -> Vec<PaletteNoteEntry> {
    (0..count)
        .map(|index| PaletteNoteEntry {
            category: PaletteNoteCategory::Bookmarks,
            title: format!("f mark {index:04}"),
            subtitle: "notes.rs".to_string(),
            detail: None,
            note_text: None,
            target: PaletteNoteTarget::Bookmark {
                path: PathBuf::from("/synthetic/notes.rs"),
                line: u32::try_from(index).unwrap_or(u32::MAX),
                workspace_folders: Vec::new(),
            },
        })
        .collect()
}

fn emit_key(widget: &impl IsA<gtk4::Widget>, key: gtk4::gdk::Key, signal: &str) -> bool {
    let controllers = widget.as_ref().observe_controllers();
    for index in 0..controllers.n_items() {
        if let Some(controller) = controllers
            .item(index)
            .and_then(|object| object.downcast::<gtk4::EventControllerKey>().ok())
        {
            let args: [&dyn ToValue; 3] = [&key, &0u32, &gtk4::gdk::ModifierType::empty()];
            if signal == "key-released" {
                glib::object::ObjectExt::emit_by_name::<()>(&controller, signal, &args);
                return false;
            }
            return glib::object::ObjectExt::emit_by_name(&controller, signal, &args);
        }
    }
    panic!("widget had no EventControllerKey");
}

fn press(palette: &LushtextCommandPalette, key: gtk4::gdk::Key) -> bool {
    emit_key(&*palette.imp().search_entry, key, "key-pressed")
}

fn release(palette: &LushtextCommandPalette, key: gtk4::gdk::Key) {
    let _ = emit_key(&*palette.imp().search_entry, key, "key-released");
}

fn more_hidden(palette: &LushtextCommandPalette, category: PaletteCategory) -> Option<usize> {
    palette
        .evidence()
        .more_rows
        .into_iter()
        .find(|(candidate, _)| *candidate == category)
        .map(|(_, hidden)| hidden)
}

fn more_position(palette: &LushtextCommandPalette, category: PaletteCategory) -> u32 {
    let store = palette.imp().results_store.clone();
    (0..store.n_items())
        .find(|position| {
            store
                .item(*position)
                .and_downcast::<PaletteItem>()
                .is_some_and(|item| item.is_more() && item.category() == Some(category))
        })
        .expect("More row present")
}

fn select_grouped(palette: &LushtextCommandPalette, position: u32) {
    palette
        .imp()
        .results_view
        .model()
        .and_downcast::<gtk4::SingleSelection>()
        .expect("grouped selection")
        .set_selected(position);
}

fn select_category_row(palette: &LushtextCommandPalette, position: u32) {
    palette
        .imp()
        .category_view
        .model()
        .and_downcast::<gtk4::SingleSelection>()
        .expect("category selection")
        .set_selected(position);
}

/// Select `category`'s More row and press Enter in the query entry.
fn enter_by_more_row(palette: &LushtextCommandPalette, category: PaletteCategory) {
    wait_until(Duration::from_secs(20), || {
        more_hidden(palette, category).is_some()
    });
    select_grouped(palette, more_position(palette, category));
    palette.imp().search_entry.emit_activate();
    wait_until(Duration::from_secs(20), || {
        let evidence = palette.evidence();
        evidence.category == Some(category)
            && !evidence.searching
            && evidence.category_rows > 0
            && evidence.category_growing_rows == 0
    });
}

/// Rows of one grouped category, as display names, in order.
fn grouped_rows(palette: &LushtextCommandPalette, category: PaletteCategory) -> Vec<String> {
    let store = palette.imp().results_store.clone();
    (0..store.n_items())
        .filter_map(|position| store.item(position).and_downcast::<PaletteItem>())
        .filter(|item| item.is_result() && item.category() == Some(category))
        .map(|item| format!("{}|{}", item.display_name(), item.subtitle()))
        .collect()
}

fn category_rows(palette: &LushtextCommandPalette, count: u32) -> Vec<String> {
    let model = palette.imp().category_model.clone();
    (0..count.min(model.len()))
        .filter_map(|position| model.item(position).and_downcast::<PaletteItem>())
        .map(|item| format!("{}|{}", item.display_name(), item.subtitle()))
        .collect()
}

fn quiet(palette: &LushtextCommandPalette) {
    wait_until(Duration::from_secs(20), || {
        let evidence = palette.evidence();
        !evidence.searching && evidence.category_growing_rows == 0
    });
    flush_events();
}

/// `scale-file-index` task 2.8, design D8: a 2^20-file index whose query
/// matches every file lists the category view's row cap, the best 131,072,
/// and says so. A far select-and-scroll to the last row and back to the
/// first each stays within twice `B_INTERACT_US` on the optimized widget
/// build: the harness guard DP's tests use; the verdict at `B_INTERACT_US` is
/// lane case "End in the category view" (design D10).
#[test]
fn test_palette_category_of_a_million_files_is_cut_at_the_row_cap() {
    use lushtext_model::budgets::responsiveness_budget::B_INTERACT_US;
    ensure_gtk_init();
    let palette = LushtextCommandPalette::new();
    let window = gtk4::Window::new();
    window.set_default_size(900, 700);
    window.set_child(Some(&palette));
    present_window(&window);
    palette.set_file_index(synthetic_index(MAX_INDEXED_FILES));
    palette.open();
    palette.set_search_mode(SearchMode::Files);
    palette.set_query("f");
    quiet(&palette);
    assert_eq!(
        more_hidden(&palette, PaletteCategory::WorkspaceFiles),
        Some(MAX_INDEXED_FILES - 64),
        "the grouped view counts every match"
    );
    enter_by_more_row(&palette, PaletteCategory::WorkspaceFiles);
    quiet(&palette);
    let evidence = palette.evidence();
    assert_eq!(evidence.category_rows as usize, MAX_CATEGORY_VIEW_ROWS);
    assert!(evidence.category_limited);
    assert_eq!(
        evidence.category_notice.as_deref(),
        Some("Showing 131,072 of 1,048,576 results")
    );

    let len = evidence.category_rows;
    let view = palette.imp().category_view.clone();
    let flags = gtk4::ListScrollFlags::SELECT | gtk4::ListScrollFlags::FOCUS;
    let start = std::time::Instant::now();
    view.scroll_to(len - 1, flags, None);
    let to_last = start.elapsed();
    flush_events();
    assert_eq!(palette.evidence().selected_position, Some(len - 1));
    let start = std::time::Instant::now();
    view.scroll_to(0, flags, None);
    let to_first = start.elapsed();
    flush_events();
    assert_eq!(palette.evidence().selected_position, Some(0));
    println!(
        "palette-category-million to_last_us={} to_first_us={}",
        to_last.as_micros(),
        to_first.as_micros()
    );
    if crate::common::timing_verdicts_enforced() {
        let bound = Duration::from_micros(2 * B_INTERACT_US.as_us());
        assert!(
            to_last <= bound,
            "far select-and-scroll to the last row: {to_last:?}"
        );
        assert!(
            to_first <= bound,
            "far select-and-scroll to the first row: {to_first:?}"
        );
    }
    palette.close();
    window.close();
}

#[test]
fn test_palette_category_no_visible_loss_at_the_row_cap() {
    ensure_gtk_init();
    let index = synthetic_index(MAX_CATEGORY_VIEW_ROWS);
    let last_path = file_path(&index, MAX_CATEGORY_VIEW_ROWS - 1);
    for open in [0usize, 32] {
        let palette = LushtextCommandPalette::new();
        let opened = Rc::new(RefCell::new(None));
        let opened_clone = Rc::clone(&opened);
        palette.connect_item_activated(move |item| {
            opened_clone.replace(item.file_path());
        });
        palette.set_file_index(synthetic_index(MAX_CATEGORY_VIEW_ROWS));
        palette.set_open_tabs(open_tabs_for(&index, open));
        palette.open();
        wait_until(Duration::from_secs(20), || {
            more_hidden(&palette, PaletteCategory::WorkspaceFiles).is_some()
        });
        assert_eq!(
            more_hidden(&palette, PaletteCategory::WorkspaceFiles),
            Some(MAX_CATEGORY_VIEW_ROWS - open - 64),
            "the empty query states the exact hidden count with {open} open tabs"
        );

        enter_by_more_row(&palette, PaletteCategory::WorkspaceFiles);
        let len = palette.evidence().category_rows;
        assert_eq!(len as usize, MAX_CATEGORY_VIEW_ROWS - open);
        assert!(!palette.evidence().category_limited);

        // Page Down reaches the last file and Enter opens it.
        select_category_row(&palette, len - 5);
        assert!(press(&palette, gtk4::gdk::Key::Page_Down));
        assert_eq!(palette.evidence().selected_position, Some(len - 1));
        palette.imp().search_entry.emit_activate();
        assert_eq!(opened.borrow().as_ref(), Some(&last_path));

        // A pointer double-click on a far row opens it.
        opened.replace(None);
        palette
            .imp()
            .category_view
            .emit_by_name::<()>("activate", &[&(len - 2)]);
        assert_eq!(
            opened.borrow().as_ref(),
            Some(&file_path(&index, MAX_CATEGORY_VIEW_ROWS - 2))
        );
        palette.close();
    }
}

#[test]
fn test_palette_category_view_begins_with_the_grouped_rows() {
    ensure_gtk_init();
    let palette = LushtextCommandPalette::new();
    let index = synthetic_index(4_000);
    palette.set_open_tabs(open_tabs_for(&index, 80));
    palette.set_file_index(index);
    palette.set_note_entries(bookmark_notes(300));
    palette.open();
    palette.set_query("f");
    quiet(&palette);
    for category in [
        PaletteCategory::OpenTabs,
        PaletteCategory::WorkspaceFiles,
        PaletteCategory::Note(PaletteNoteCategory::Bookmarks),
    ] {
        let grouped = grouped_rows(&palette, category);
        assert_eq!(grouped.len(), 64, "{category:?} is cut in All mode");
        enter_by_more_row(&palette, category);
        assert_eq!(
            category_rows(&palette, 64),
            grouped,
            "{category:?}: the category view begins with the grouped rows"
        );
        assert!(palette.leave_category());
        quiet(&palette);
    }
}

fn window_with_commands_cut(per_source: usize) -> LushtextWindow {
    CommandPaletteTestPolicy::current()
        .with_results_per_source(per_source)
        .install();
    let window = crate::common::test_window();
    window.new_tab();
    present_window(&window);
    window
}

fn activate_action(window: &LushtextWindow, name: &str) {
    ActionGroupExt::activate_action(window, name, None);
    flush_events();
}

fn activate_string_action(window: &LushtextWindow, name: &str, value: &str) {
    ActionGroupExt::activate_action(window, name, Some(&value.to_variant()));
    flush_events();
}

fn open_commands_category(window: &LushtextWindow) -> LushtextCommandPalette {
    activate_action(window, "toggle-command-palette");
    let palette = window.imp().command_palette.clone();
    palette.set_search_mode(SearchMode::Commands);
    enter_by_more_row(&palette, PaletteCategory::Commands);
    palette
}

fn active_editor(window: &LushtextWindow) -> LushtextEditorPage {
    window
        .imp()
        .tab_view
        .selected_page()
        .and_then(|page| page.child().downcast::<LushtextEditorPage>().ok())
        .expect("active editor")
}

#[test]
fn test_palette_category_one_escape_leaves_one_level() {
    ensure_gtk_init();
    let _reset = PolicyReset;
    let window = window_with_commands_cut(4);
    activate_action(&window, "toggle-search-panel");
    wait_until(Duration::from_secs(5), || {
        window.imp().search_panel_revealer.reveals_child()
    });
    let palette = open_commands_category(&window);

    // Escape in the entry: `stop-search` leaves, and the window's own
    // controller then sees the same key press and must do nothing more.
    palette.imp().search_entry.emit_stop_search();
    assert!(window.handle_transient_escape_for_test());
    flush_events();
    assert_eq!(palette.category(), None);
    assert!(
        window.imp().palette_revealer.reveals_child(),
        "the first Escape leaves the category and keeps the palette open"
    );
    assert!(window.imp().search_panel_revealer.reveals_child());
    quiet(&palette);
    assert_eq!(
        palette.evidence().selected_more,
        Some(PaletteCategory::Commands),
        "the More row is selected again"
    );

    // A second Escape closes the palette, and only the palette.
    palette.imp().search_entry.emit_stop_search();
    assert!(window.handle_transient_escape_for_test());
    flush_events();
    assert!(!window.imp().palette_revealer.reveals_child());
    assert!(window.imp().search_panel_revealer.reveals_child());
}

#[test]
fn test_palette_category_escape_from_the_editor_and_the_list_leaves() {
    ensure_gtk_init();
    let _reset = PolicyReset;
    let window = window_with_commands_cut(4);
    let palette = open_commands_category(&window);
    palette.set_query("");
    quiet(&palette);

    // Focus in the editor: the window's ladder leaves the category.
    active_editor(&window).source_view().grab_focus();
    assert!(window.handle_transient_escape_for_test());
    flush_events();
    assert_eq!(palette.category(), None);
    assert!(window.imp().palette_revealer.reveals_child());

    // Focus in the category list: the same rung.
    assert!(palette.show_category(PaletteCategory::Commands));
    quiet(&palette);
    palette.imp().category_view.grab_focus();
    assert!(window.handle_transient_escape_for_test());
    flush_events();
    assert_eq!(palette.category(), None);
    assert!(window.imp().palette_revealer.reveals_child());
    assert!(window.handle_transient_escape_for_test());
    assert!(!window.imp().palette_revealer.reveals_child());
}

#[test]
fn test_palette_category_backspace_back_button_and_tab_leave_with_the_query_kept() {
    ensure_gtk_init();
    let _reset = PolicyReset;
    let window = window_with_commands_cut(4);
    let palette = open_commands_category(&window);

    // Backspace on the query that was already empty.
    assert!(press(&palette, gtk4::gdk::Key::BackSpace));
    assert_eq!(palette.category(), None);
    quiet(&palette);
    assert_eq!(
        palette.evidence().selected_more,
        Some(PaletteCategory::Commands)
    );

    // The back button.
    assert!(palette.show_category(PaletteCategory::Commands));
    quiet(&palette);
    palette.imp().category_back_button.emit_clicked();
    assert_eq!(palette.category(), None);

    // Tab changes the mode and leaves, keeping the query.
    palette.set_query("o");
    quiet(&palette);
    assert!(palette.show_category(PaletteCategory::Commands));
    quiet(&palette);
    assert!(press(&palette, gtk4::gdk::Key::Tab));
    assert_eq!(palette.category(), None);
    assert_eq!(palette.mode(), SearchMode::All);
    assert_eq!(palette.query(), "o");
}

#[test]
fn test_palette_category_holding_backspace_to_clear_the_query_stays() {
    ensure_gtk_init();
    let _reset = PolicyReset;
    let window = window_with_commands_cut(1);
    activate_action(&window, "toggle-command-palette");
    let palette = window.imp().command_palette.clone();
    palette.set_search_mode(SearchMode::Commands);
    palette.set_query("rs");
    quiet(&palette);
    enter_by_more_row(&palette, PaletteCategory::Commands);

    // Auto-repeat: presses without a release while the query empties.
    assert!(!press(&palette, gtk4::gdk::Key::BackSpace));
    palette.imp().search_entry.set_text("r");
    assert!(!press(&palette, gtk4::gdk::Key::BackSpace));
    palette.imp().search_entry.set_text("");
    assert!(
        !press(&palette, gtk4::gdk::Key::BackSpace),
        "a repeat on the now-empty query does not leave"
    );
    assert!(!press(&palette, gtk4::gdk::Key::BackSpace));
    assert_eq!(palette.category(), Some(PaletteCategory::Commands));

    // Release, then press: leaves.
    release(&palette, gtk4::gdk::Key::BackSpace);
    assert!(press(&palette, gtk4::gdk::Key::BackSpace));
    assert_eq!(palette.category(), None);
}

#[test]
fn test_palette_category_completions_publish_only_into_their_view() {
    ensure_gtk_init();
    let _reset = PolicyReset;
    let palette = LushtextCommandPalette::new();
    palette.set_file_index(synthetic_index(500));
    palette.open();
    quiet(&palette);

    // A category completion arriving after leaving publishes nothing.
    CommandPaletteTestPolicy::current()
        .with_search_worker_delay(Duration::from_millis(300))
        .install();
    assert!(palette.show_category(PaletteCategory::WorkspaceFiles));
    assert!(palette.leave_category());
    quiet(&palette);
    assert_eq!(palette.evidence().category_rows, 0);
    assert!(!palette.evidence().category_holds_sources);
    assert_eq!(palette.evidence().more_rows.len(), 1);

    // A grouped completion arriving after entering publishes nothing.
    let grouped_before = palette.imp().results_store.n_items();
    palette.set_query("f-00001");
    assert!(palette.show_category(PaletteCategory::WorkspaceFiles));
    quiet(&palette);
    assert_eq!(palette.imp().results_store.n_items(), grouped_before);
    let evidence = palette.evidence();
    assert!(evidence.category_rows > 0);
    assert_eq!(evidence.category_rows as usize, evidence.category_total);
    CommandPaletteTestPolicy::reset();

    // An index replacement republishes the shown category.
    palette.set_query("");
    wait_until(Duration::from_secs(10), || {
        palette.evidence().category_total == 500 && !palette.evidence().searching
    });
    palette.set_file_index(synthetic_index(900));
    wait_until(Duration::from_secs(10), || {
        palette.evidence().category_total == 900 && !palette.evidence().searching
    });
    assert_eq!(palette.category(), Some(PaletteCategory::WorkspaceFiles));
}

#[test]
fn test_palette_category_view_creates_rows_only_around_the_realized_ones() {
    ensure_gtk_init();
    let palette = LushtextCommandPalette::new();
    let window = gtk4::Window::new();
    window.set_default_size(640, 480);
    window.set_child(Some(&palette));
    present_window(&window);
    palette.set_file_index(synthetic_index(MAX_CATEGORY_VIEW_ROWS));
    palette.open();
    enter_by_more_row(&palette, PaletteCategory::WorkspaceFiles);
    palette.set_query("f");
    quiet(&palette);
    for _ in 0..3 {
        assert!(press(&palette, gtk4::gdk::Key::Page_Down));
        assert!(press(&palette, gtk4::gdk::Key::Down));
    }
    palette.refresh_accessibility_state_for_test();
    flush_events();
    let evidence = palette.evidence();
    assert_eq!(evidence.category_rows as usize, MAX_CATEGORY_VIEW_ROWS);
    assert!(
        evidence.category_item_requests <= 4 * REALIZED_ROWS,
        "{} row objects for {} rows",
        evidence.category_item_requests,
        evidence.category_rows
    );
    // Leaving releases the sources the projection held, from a low-priority
    // idle after the leave's own dispatch.
    assert!(palette.leave_category());
    wait_until(Duration::from_secs(5), || {
        !palette.evidence().category_holds_sources
    });
    palette.close();
    window.close();
}

#[test]
fn test_palette_category_accessibility_names_and_announcements() {
    ensure_gtk_init();
    let _reset = PolicyReset;
    let palette = LushtextCommandPalette::new();
    palette.set_file_index(synthetic_index(100));
    palette.open();
    wait_until(Duration::from_secs(10), || {
        more_hidden(&palette, PaletteCategory::WorkspaceFiles) == Some(36)
    });
    let more = palette
        .imp()
        .results_store
        .item(more_position(&palette, PaletteCategory::WorkspaceFiles))
        .and_downcast::<PaletteItem>()
        .expect("More row");
    assert_eq!(more.display_name(), "36 more…");
    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    lushtext_ui::ui::command_palette::apply_palette_row_accessibility_for_test(
        &row, &more, true, 66, 66,
    );
    lushtext_ui::ui::accessibility::test_audit::AccessibleAudit::new()
        .properties(&[
            gtk4::AccessibleProperty::Label,
            gtk4::AccessibleProperty::Description,
        ])
        .assert_on(&row);

    CommandPaletteTestPolicy::current()
        .with_category_row_limit(10)
        .install();
    enter_by_more_row(&palette, PaletteCategory::WorkspaceFiles);
    for query in ["f", "f-", "f-0"] {
        palette.set_query(query);
        quiet(&palette);
    }
    let evidence = palette.evidence();
    assert_eq!(
        evidence.category_entry_announcements, 1,
        "one entry announcement"
    );
    assert!(evidence.category_limited);
    assert_eq!(
        evidence.category_notice.as_deref(),
        Some("Showing 10 of 100 results")
    );
    assert_eq!(
        evidence.category_notice_announcements, 1,
        "the unchanged cut is announced once"
    );
    lushtext_ui::ui::accessibility::test_audit::AccessibleAudit::new()
        .role(gtk4::AccessibleRole::List)
        .properties(&[gtk4::AccessibleProperty::Label])
        .assert_on(&*palette.imp().category_view);
    lushtext_ui::ui::accessibility::test_audit::AccessibleAudit::new()
        .properties(&[gtk4::AccessibleProperty::Label])
        .assert_on(&*palette.imp().category_back_button);
}

#[test]
fn test_palette_more_row_activation_stays_in_the_palette() {
    ensure_gtk_init();
    let _reset = PolicyReset;
    let window = window_with_commands_cut(4);
    activate_action(&window, "toggle-command-palette");
    let palette = window.imp().command_palette.clone();
    // The window's activate callback opens or runs the row and then closes
    // the palette, so a palette still revealed after the activation proves
    // the More row never reached it.
    palette.set_search_mode(SearchMode::Commands);
    enter_by_more_row(&palette, PaletteCategory::Commands);
    assert!(
        window.imp().palette_revealer.reveals_child(),
        "activating a More row keeps the palette open"
    );

    // Click-away from the category view closes the palette once.
    let bounds = palette
        .compute_bounds(&window)
        .expect("palette bounds in window");
    let x = f64::from(bounds.x() + bounds.width() + 4.0).min(f64::from(window.width() - 2));
    let y = f64::from(window.height() - 4);
    assert!(window.handle_command_palette_pointer_press_for_test(x, y));
    flush_events();
    assert!(!window.imp().palette_revealer.reveals_child());
    assert_eq!(palette.category(), None);
    activate_action(&window, "toggle-command-palette");
    assert_eq!(palette.category(), None, "reopening shows the grouped view");
}

#[test]
fn test_palette_category_action_opens_refuses_and_leaves() {
    ensure_gtk_init();
    let _reset = PolicyReset;
    let window = window_with_commands_cut(4);
    activate_action(&window, "toggle-command-palette");
    let palette = window.imp().command_palette.clone();
    palette.set_search_mode(SearchMode::Commands);
    quiet(&palette);
    activate_string_action(&window, "set-command-palette-category", "nonexistent");
    assert_eq!(palette.category(), None);
    activate_string_action(&window, "set-command-palette-category", "workspace-files");
    assert_eq!(palette.category(), None, "not a group of Commands mode");
    activate_string_action(&window, "set-command-palette-category", "commands");
    quiet(&palette);
    let evidence = palette.evidence();
    assert_eq!(evidence.category, Some(PaletteCategory::Commands));
    assert_eq!(
        evidence.category_rows as usize, evidence.category_total,
        "every command listed"
    );
    activate_string_action(&window, "set-command-palette-category", "");
    assert_eq!(palette.category(), None);
    let evidence = palette.evidence();
    assert_eq!((evidence.category_rows, evidence.category_total), (0, 0));
}

#[test]
fn test_palette_note_capture_is_sliced_and_uncounted() {
    ensure_gtk_init();
    let _reset = PolicyReset;
    let _data_dir = isolated_data_dir();
    let files = tempfile::tempdir().expect("palette capture tempdir");
    let path = files.path().join("marks.rs");
    fixture::write_text(&path, &"line\n".repeat(20_001));
    let window = crate::common::test_window();
    present_window(&window);
    window.open_document(&path);
    wait_until(Duration::from_secs(10), || {
        active_editor(&window).file_path().as_deref() == Some(path.as_path())
            && active_editor(&window).load_state()
                == lushtext_ui::ui::editor_page::EditorLoadState::Loaded
    });
    let bookmarks: Vec<_> = (0..20_000)
        .map(|line| BookmarkRecord::new(LineIndex::new(line), None))
        .collect();
    active_editor(&window).load_bookmarks(&bookmarks);
    // Four slices a turn: the capture of 20,000 bookmarks takes many turns.
    lushtext_ui::ui::window::set_notes_browser_budgets_for_test(0, 4);

    activate_action(&window, "toggle-command-palette");
    let palette = window.imp().command_palette.clone();
    palette.set_search_mode(SearchMode::Notes);
    wait_until(Duration::from_secs(30), || {
        let more: usize = palette
            .evidence()
            .more_rows
            .iter()
            .map(|(_, hidden)| *hidden)
            .sum();
        more + 64 >= 20_000
    });
    let capture = window.command_palette_note_capture_evidence();
    assert!(capture.turns > 1, "the capture ran in turns: {capture:?}");
    assert_eq!(capture.rows_counted_not_retained, 0, "4 MiB holds them all");
    assert!(
        capture.worst_turn_us <= 2 * B_SETTLE_US.as_us(),
        "worst capture turn {} µs",
        capture.worst_turn_us
    );
}

#[test]
fn test_palette_category_bar_and_list_fit_a_narrow_overlay() {
    ensure_gtk_init();
    let palette = LushtextCommandPalette::new();
    let window = gtk4::Window::new();
    window.set_default_size(360, 520);
    window.set_child(Some(&palette));
    present_window(&window);
    palette.set_workspace_group_label(
        "A Workspace With A Very Long Name That Would Not Fit A Narrow Palette",
    );
    palette.set_file_index(synthetic_index(400));
    palette.open();
    enter_by_more_row(&palette, PaletteCategory::WorkspaceFiles);
    crate::common::flush_after_delay(Duration::from_millis(200));
    let width = palette.width();
    let imp = palette.imp();
    for (name, widget) in [
        (
            "category bar",
            imp.category_bar.clone().upcast::<gtk4::Widget>(),
        ),
        ("category scroller", imp.category_scroll.clone().upcast()),
        ("back button", imp.category_back_button.clone().upcast()),
        ("title", imp.category_title_label.clone().upcast()),
    ] {
        let bounds = widget
            .compute_bounds(&palette)
            .unwrap_or_else(|| panic!("{name} has bounds"));
        assert!(
            bounds.x() >= 0.0 && f64::from(bounds.x() + bounds.width()) <= f64::from(width) + 0.5,
            "{name} fits the palette's {width} px: {bounds:?}"
        );
        assert!(
            widget.width() > 0 && widget.height() > 0,
            "{name} is allocated"
        );
    }
    assert!(
        imp.category_scroll.height() <= 400,
        "max-content-height bounds the category list"
    );
    assert!(
        !imp.results_scroll.is_visible(),
        "the grouped list is hidden"
    );
    window.close();
}

/// The category view's dispatches at 131,072 files on the optimized widget
/// build (`drill-down-palette-categories`, revised by
/// `lighten-notes-browser-rows` D6 and task 8.2). Every input dispatch (Enter
/// on the More row, Escape) fits `B_INTERACT_US`; X1, the frame after the
/// first category publish, is judged by its layout phase (its paint is the
/// harness renderer's, ledger A111) against `X1_LAYOUT_BOUND`; after Escape
/// every turn retiring the left view's rows fits `B_INTERACT_US` (the rows go
/// in slices, A110, where one deferred clear tore them down in 8–12 ms), and
/// the frames that show the grouped view again fit `B_SETTLE_US` in layout.
/// Whole-frame worst values are printed only.
#[test]
fn test_palette_category_dispatches_stay_within_their_budgets() {
    use lushtext_model::budgets::responsiveness_budget::B_INTERACT_US;
    ensure_gtk_init();
    let palette = LushtextCommandPalette::new();
    let window = gtk4::Window::new();
    window.set_default_size(900, 700);
    window.set_child(Some(&palette));
    present_window(&window);
    palette.set_file_index(synthetic_index(MAX_CATEGORY_VIEW_ROWS));
    palette.open();
    palette.set_search_mode(SearchMode::Files);
    wait_until(Duration::from_secs(30), || {
        more_hidden(&palette, PaletteCategory::WorkspaceFiles).is_some()
    });
    select_grouped(
        &palette,
        more_position(&palette, PaletteCategory::WorkspaceFiles),
    );
    let start = std::time::Instant::now();
    palette.imp().search_entry.emit_activate();
    let enter_input = start.elapsed();
    let (held, publish) = crate::common::worst_dispatch_until(Duration::from_secs(30), || {
        let evidence = palette.evidence();
        evidence.category.is_some() && !evidence.searching && evidence.category_rows > 0
    });
    assert!(held, "the category view published");
    let (_, frame) =
        crate::common::phase_split_dispatch_until(&window, Duration::from_millis(200), || false);
    let start = std::time::Instant::now();
    palette.imp().search_entry.emit_stop_search();
    let escape_input = start.elapsed();
    let (released, leave) =
        crate::common::phase_split_dispatch_until(&window, Duration::from_secs(10), || {
            !palette.evidence().category_holds_sources
        });
    assert!(released, "the left view releases its sources");
    assert!(!palette.evidence().category_rows_retiring);
    let retirement_turn = palette.evidence().category_retirement_longest_turn_us;
    println!(
        "palette-category-budgets enter_input_us={} publish_us={} frame_us={} frame_layout_us={} frame_paint_us={} escape_input_us={} leave_worst_us={} leave_layout_us={} retirement_turn_us={retirement_turn}",
        enter_input.as_micros(),
        publish.as_micros(),
        frame.dispatch.as_micros(),
        frame.layout.as_micros(),
        frame.paint.as_micros(),
        escape_input.as_micros(),
        leave.dispatch.as_micros(),
        leave.layout.as_micros(),
    );
    if crate::common::timing_verdicts_enforced() {
        let interact = Duration::from_micros(B_INTERACT_US.as_us());
        let settle = Duration::from_micros(B_SETTLE_US.as_us());
        assert!(
            enter_input <= interact,
            "Enter on a More row: {enter_input:?}"
        );
        assert!(escape_input <= interact, "Escape: {escape_input:?}");
        assert!(publish <= settle, "the first category publish: {publish:?}");
        assert!(
            frame.layout <= X1_LAYOUT_BOUND,
            "X1's layout, the frame after it: {frame:?}"
        );
        assert!(
            Duration::from_micros(retirement_turn) <= interact,
            "a turn retiring the left view's rows: {retirement_turn} us"
        );
        assert!(
            leave.layout <= settle,
            "the frames after the leave (the grouped view shown again): {leave:?}"
        );
    }
    palette.close();
    window.close();
}

/// X1's layout phase bound (task 8.2): the frame budget. With the staged
/// first publish (D5) every frame after it realizes about 32 rows; X1
/// measured 3.5–4.0 ms of layout under GL and 6.6–8.0 ms under the harness's
/// cairo on the optimized build (`main`: 13.7–14.5 under either), so it meets
/// the `B_INTERACT_US` target of task 2.3 under GL. The bound stays the frame
/// budget because the harness's cairo run reaches that target's edge
/// (`lighten-notes-browser-rows` design D7).
const X1_LAYOUT_BOUND: Duration = Duration::from_micros(B_SETTLE_US.as_us());

/// BN's crash regression shape on the category model: repeated publishes
/// that shrink and grow the list while GTK holds realized rows, each emission
/// matching the length the model reports, and the retargeted rows rebinding
/// in place (no warning, the rows read the new ranking).
#[test]
fn test_palette_category_republishes_over_realized_rows() {
    ensure_gtk_init();
    let palette = LushtextCommandPalette::new();
    let window = gtk4::Window::new();
    window.set_default_size(640, 480);
    window.set_child(Some(&palette));
    present_window(&window);
    palette.set_file_index(synthetic_index(2_000));
    palette.open();
    enter_by_more_row(&palette, PaletteCategory::WorkspaceFiles);
    for query in [
        "f-0001", "f-00", "f-000019", "", "f-001", "f-0001", "zzzz", "f",
    ] {
        palette.set_query(query);
        quiet(&palette);
        crate::common::flush_after_delay(Duration::from_millis(60));
        let evidence = palette.evidence();
        assert_eq!(evidence.category, Some(PaletteCategory::WorkspaceFiles));
        assert_eq!(
            evidence.category_rows as usize, evidence.category_total,
            "{query:?}"
        );
        if evidence.category_rows > 0 {
            let first = palette
                .imp()
                .category_model
                .item(0)
                .and_downcast::<PaletteItem>()
                .expect("row 0");
            assert!(first.is_file(), "{query:?}");
        }
    }
    // `lighten-notes-browser-rows` task 2.5: leave, then enter again while the
    // left view's rows are still being retired. The new publish lands over
    // the rows left (every emission matching the reported length; the
    // widget lane fails on any GTK warning) and lists the new ranking.
    palette.set_query("f-00");
    quiet(&palette);
    crate::common::flush_after_delay(Duration::from_millis(60));
    assert!(palette.leave_category());
    assert!(palette.evidence().category_rows_retiring);
    assert!(palette.show_category(PaletteCategory::WorkspaceFiles));
    assert!(
        !palette.evidence().category_rows_retiring,
        "entering cancels it"
    );
    quiet(&palette);
    crate::common::flush_after_delay(Duration::from_millis(60));
    let evidence = palette.evidence();
    assert_eq!(evidence.category, Some(PaletteCategory::WorkspaceFiles));
    assert_eq!(evidence.category_rows as usize, evidence.category_total);
    assert!(
        palette.imp().category_scroll.is_visible(),
        "the list is shown again"
    );
    let first = palette
        .imp()
        .category_model
        .item(0)
        .and_downcast::<PaletteItem>()
        .expect("row 0");
    assert!(first.is_file());
    assert!(palette.leave_category());
    wait_until(Duration::from_secs(10), || {
        !palette.evidence().category_holds_sources
    });
    assert!(!palette.evidence().category_holds_sources);
    assert_eq!(palette.imp().category_model.len(), 0);
    palette.close();
    window.close();
}

/// Review finding (`lighten-notes-browser-rows` stage 4): entering another
/// category while the left view's rows are still being retired keeps those
/// rows listed, hidden, until the new view's first publish. In that gap the
/// view has no rows of its own: Enter activates nothing, arrows move nothing,
/// and the evidence and accessible state report no rows and no selection.
#[test]
fn test_palette_reentry_during_a_retirement_acts_on_no_stale_row() {
    ensure_gtk_init();
    let palette = LushtextCommandPalette::new();
    let window = gtk4::Window::new();
    window.set_default_size(640, 480);
    window.set_child(Some(&palette));
    present_window(&window);
    let index = synthetic_index(2_000);
    palette.set_open_tabs(open_tabs_for(&index, 300));
    palette.set_file_index(index);
    palette.open();
    let activated = Rc::new(RefCell::new(Vec::<String>::new()));
    palette.connect_item_activated({
        let activated = Rc::clone(&activated);
        move |item| activated.borrow_mut().push(item.display_name())
    });
    assert!(palette.show_category(PaletteCategory::WorkspaceFiles));
    quiet(&palette);
    crate::common::flush_after_delay(Duration::from_millis(60));
    select_category_row(&palette, 3);
    assert!(palette.leave_category());
    assert!(palette.show_category(PaletteCategory::OpenTabs));
    // Precondition: the left view's rows are still listed (the retirement
    // was cancelled before its first turn) and the new view has not
    // published yet.
    assert!(
        !palette.imp().category_model.is_empty(),
        "the left rows are still listed"
    );
    assert!(
        palette.evidence().searching,
        "the new view has not published"
    );
    palette.imp().search_entry.emit_activate();
    press(&palette, gtk4::gdk::Key::Down);
    release(&palette, gtk4::gdk::Key::Down);
    assert!(
        activated.borrow().is_empty(),
        "Enter in the gap activated a hidden row of the left view: {:?}",
        activated.borrow()
    );
    let evidence = palette.evidence();
    assert_eq!(evidence.category_rows, 0, "no rows of the new view yet");
    assert_eq!(evidence.selected_position, None, "no selection yet");
    assert_eq!(palette.result_count(), 0);
    quiet(&palette);
    crate::common::flush_after_delay(Duration::from_millis(60));
    let evidence = palette.evidence();
    assert_eq!(evidence.category, Some(PaletteCategory::OpenTabs));
    assert!(evidence.category_rows > 0);
    assert_eq!(evidence.category_rows as usize, evidence.category_total);
    assert!(activated.borrow().is_empty());
    palette.close();
    window.close();
}

/// The in-situ parity rule (`ui.md`, "Realized List Rows"): inside the
/// palette's own rows, each `LushtextRowText` measures, places its baseline
/// and takes its CSS colour like a `GtkLabel` with the same classes and text
/// beside it, under the light and the dark style. CSS sizes the subtitle's
/// `.caption` font and its `line-height` from the row's ancestors, which an
/// isolated window does not reproduce (`lighten-notes-browser-rows` stage 4;
/// the notes browser's twin is
/// `notes_browser::test_notes_row_text_measures_like_a_label_in_the_browser`).
#[test]
fn test_palette_row_text_measures_like_a_label_in_the_palette() {
    use lushtext_ui::ui::row_text::LushtextRowText;
    struct SchemeReset;
    impl Drop for SchemeReset {
        fn drop(&mut self) {
            libadwaita::StyleManager::default().set_color_scheme(libadwaita::ColorScheme::Default);
        }
    }
    ensure_gtk_init();
    let _reset = SchemeReset;
    let palette = LushtextCommandPalette::new();
    let window = gtk4::Window::new();
    window.set_default_size(640, 480);
    window.set_child(Some(&palette));
    present_window(&window);
    palette.set_file_index(synthetic_index(2_000));
    palette.open();
    enter_by_more_row(&palette, PaletteCategory::WorkspaceFiles);
    crate::common::flush_after_delay(Duration::from_millis(100));
    let list = palette.imp().category_view.clone();
    let row = crate::common::mapped_list_rows(&list)
        .next()
        .expect("a drawn row");
    let row_box = row
        .first_child()
        .and_downcast::<gtk4::Box>()
        .expect("the row box");
    let mut pairs = Vec::new();
    let mut child = row_box.first_child();
    while let Some(widget) = child {
        child = widget.next_sibling();
        let Ok(text) = widget.downcast::<LushtextRowText>() else {
            continue;
        };
        if !text.is_visible() || text.text().is_empty() {
            continue;
        }
        let label = gtk4::Label::new(Some(&text.text()));
        label.set_ellipsize(text.ellipsize());
        for class in text.css_classes() {
            label.add_css_class(&class);
        }
        row_box.append(&label);
        pairs.push((text, label));
    }
    assert_eq!(pairs.len(), 2, "a name and a subtitle");
    for scheme in [
        libadwaita::ColorScheme::ForceLight,
        libadwaita::ColorScheme::ForceDark,
    ] {
        libadwaita::StyleManager::default().set_color_scheme(scheme);
        crate::common::flush_after_delay(Duration::from_millis(100));
        for (text, label) in &pairs {
            let (text_min, text_nat, text_base, _) = text.measure(gtk4::Orientation::Vertical, -1);
            let (label_min, label_nat, label_base, _) =
                label.measure(gtk4::Orientation::Vertical, -1);
            assert_eq!(
                (text_min, text_nat, text_base, text.height()),
                (label_min, label_nat, label_base, label.height()),
                "{scheme:?} {:?} {:?}: height and baseline against a label",
                text.css_classes(),
                text.text()
            );
            assert_eq!(
                text.color(),
                label.color(),
                "{scheme:?} {:?}: colour against a label",
                text.css_classes()
            );
        }
    }
    for (_, label) in pairs {
        row_box.remove(&label);
    }
    palette.close();
    window.close();
}

/// `lighten-notes-browser-rows` task 2.4: a palette row's name and subtitle
/// are `label`s whose accessible label is the bound text, replaced when a
/// publish retargets the row.
#[test]
fn test_palette_row_text_is_a_label_carrying_the_row_text() {
    use lushtext_ui::ui::row_text::LushtextRowText;
    ensure_gtk_init();
    let palette = LushtextCommandPalette::new();
    let window = gtk4::Window::new();
    window.set_default_size(640, 480);
    window.set_child(Some(&palette));
    present_window(&window);
    palette.set_file_index(synthetic_index(2_000));
    palette.open();
    enter_by_more_row(&palette, PaletteCategory::WorkspaceFiles);
    crate::common::flush_after_delay(Duration::from_millis(100));
    let row_texts = |palette: &LushtextCommandPalette| -> Vec<(String, LushtextRowText)> {
        let list = palette.imp().category_view.clone();
        let mut rows: Vec<(f32, gtk4::Widget)> = crate::common::mapped_list_rows(&list)
            .map(|row| {
                let top = row.compute_bounds(&list).map_or(f32::MAX, |b| b.y());
                (top, row)
            })
            .collect();
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        let row = rows.into_iter().next().expect("a drawn row").1;
        let row_box = row.first_child().expect("the row box");
        let name = row_box
            .first_child()
            .and_downcast::<LushtextRowText>()
            .expect("the name");
        let subtitle = row_box
            .last_child()
            .and_downcast::<LushtextRowText>()
            .expect("the subtitle");
        vec![("name".into(), name), ("subtitle".into(), subtitle)]
    };
    let before = row_texts(&palette);
    for (part, text) in &before {
        lushtext_ui::ui::accessibility::test_audit::AccessibleAudit::new()
            .role(gtk4::AccessibleRole::Label)
            .assert_on(text);
        assert!(!text.text().is_empty(), "{part}");
        assert!(
            crate::common::accessible_label_is(text, &text.text()),
            "{part}: the accessible label is the text"
        );
    }
    let first_name = before[0].1.text();
    palette.set_query("f-0001");
    quiet(&palette);
    crate::common::flush_after_delay(Duration::from_millis(100));
    let after = row_texts(&palette);
    assert_ne!(
        after[0].1.text(),
        first_name,
        "the row shows the new ranking"
    );
    assert!(crate::common::accessible_label_is(
        &after[0].1,
        &after[0].1.text()
    ));
    palette.close();
    window.close();
}

/// Review finding R1: a category id that is valid but not a group of the
/// current mode is refused **without changing state**, also while another
/// category view is shown (spec "An unknown category is refused"; `main` of
/// this branch left the shown view first, then refused, stranding the
/// grouped list on the rows of the query it held before entering).
#[test]
fn test_palette_category_action_refusal_keeps_the_shown_view() {
    ensure_gtk_init();
    let _reset = PolicyReset;
    let window = window_with_commands_cut(4);
    let palette = open_commands_category(&window);
    quiet(&palette);
    let before = palette.evidence();
    assert_eq!(before.category, Some(PaletteCategory::Commands));
    activate_string_action(&window, "set-command-palette-category", "workspace-files");
    quiet(&palette);
    let after = palette.evidence();
    assert_eq!(
        after.category,
        Some(PaletteCategory::Commands),
        "a group of another mode is refused and the shown view kept"
    );
    assert_eq!(after.category_rows, before.category_rows);
    assert_eq!(after.query, before.query);
    activate_string_action(&window, "set-command-palette-category", "nonexistent");
    assert_eq!(palette.category(), Some(PaletteCategory::Commands));
}

/// Review finding R2: a republish of the **same query** (a source changed:
/// the index replaced, a file created by a build) keeps the user's place in
/// a category view, clamped to the new length; only a new query (or entering
/// the view) returns to the first row.
#[test]
fn test_palette_category_source_republish_keeps_the_selection() {
    ensure_gtk_init();
    let palette = LushtextCommandPalette::new();
    let window = gtk4::Window::new();
    window.set_default_size(640, 480);
    window.set_child(Some(&palette));
    present_window(&window);
    palette.set_file_index(synthetic_index(2_000));
    palette.open();
    enter_by_more_row(&palette, PaletteCategory::WorkspaceFiles);
    quiet(&palette);
    select_category_row(&palette, 1_500);
    flush_events();
    assert_eq!(palette.evidence().selected_position, Some(1_500));

    palette.set_file_index(synthetic_index(2_000));
    quiet(&palette);
    let evidence = palette.evidence();
    assert_eq!(evidence.category, Some(PaletteCategory::WorkspaceFiles));
    assert_eq!(
        evidence.selected_position,
        Some(1_500),
        "a source republish keeps the selected row"
    );

    palette.set_file_index(synthetic_index(1_000));
    quiet(&palette);
    assert_eq!(
        palette.evidence().selected_position,
        Some(999),
        "clamped to the shorter list"
    );

    palette.set_query("f-0001");
    quiet(&palette);
    assert_eq!(
        palette.evidence().selected_position,
        Some(0),
        "a new query starts at the first row"
    );
    palette.close();
    window.close();
}
