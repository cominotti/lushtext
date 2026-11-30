// SPDX-License-Identifier: GPL-3.0-or-later

//! Widget tests for the virtualized, budget-bounded notes browser
//! (`bound-notes-browser-by-budget`): every admitted row listed and reachable,
//! realized rows bounded, the selection kept across queries, the sliced
//! open-editor capture, and "Showing X of Y" with one announcement.

use crate::common::{
    NotesBrowserList, activate_action, ensure_gtk_init, find_descendant, find_notes_browser_list,
    fixture, flush_after_delay, flush_events, labels_in, mapped_list_rows,
    phase_split_dispatch_until, present_window, timing_verdicts_enforced, wait_until,
    worst_dispatch_until,
};
use gio::prelude::{ActionGroupExt, ListModelExt};
use glib::prelude::{Cast, CastNone, ToVariant};
use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk4::prelude::*;
use libadwaita::prelude::{AdwApplicationWindowExt, AdwDialogExt};
use lushtext_model::budgets::responsiveness_budget::{B_INTERACT_US, B_SETTLE_US};
use lushtext_model::persistence::bookmark::BookmarkRecord;
use lushtext_model::persistence::note::RichNoteBody;
use lushtext_model::values::LineIndex;
use lushtext_model::workspace::{WorkspaceConfig, WorkspaceId, WorkspaceScope, WorkspacesFile};
use lushtext_services::{
    notes::bookmark_service, notes::document_note_service, notes::folder_note_service,
    persistence::json_store, workspace::workspace_manager,
};
use lushtext_ui::ui::editor_page::LushtextEditorPage;
use lushtext_ui::ui::window::{
    LushtextWindow, NotesBrowserRuntimeSnapshot, set_notes_browser_budgets_for_test,
};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Restores the browser's production text budget when a test ends.
struct TextBudgetReset;

impl Drop for TextBudgetReset {
    fn drop(&mut self) {
        set_notes_browser_budgets_for_test(0, 0);
    }
}

/// The absolute length, in bytes, of the folder [`seed_workspace_of_fixed_length`]
/// creates: longer than any test scope's temporary root.
const FIXED_FOLDER_PATH_BYTES: usize = 112;

/// One workspace folder, returned with the tempdir that owns it.
fn seed_workspace() -> (tempfile::TempDir, PathBuf) {
    ensure_gtk_init();
    let folders = tempfile::tempdir().expect("workspace tempdir");
    let folder = folders.path().join("w");
    seed_workspace_folder(folders, folder)
}

/// One workspace folder whose absolute path is [`FIXED_FOLDER_PATH_BYTES`]
/// long, whatever the temporary root.
///
/// A bookmark row retains its document's path several times, so the rows that
/// fit the retained ceiling, and with them the construction room left for
/// counting the rest, follow the length of the temporary root, which holds
/// process ids. With the root's own length, the 131,072-row case found every
/// row on a host whose process ids have seven digits and stopped counting at
/// 103,424 rows in a container whose ids have two
/// (`diagnose-ci-only-reflow-guard-failure`).
fn seed_workspace_of_fixed_length() -> (tempfile::TempDir, PathBuf) {
    ensure_gtk_init();
    let folders = tempfile::tempdir().expect("workspace tempdir");
    let root = folders.path().as_os_str().len();
    assert!(
        root + 2 < FIXED_FOLDER_PATH_BYTES,
        "the temporary root {} is {root} bytes, too long for a {FIXED_FOLDER_PATH_BYTES}-byte folder",
        folders.path().display()
    );
    let name = format!("w{}", "x".repeat(FIXED_FOLDER_PATH_BYTES - root - 2));
    let folder = folders.path().join(name);
    assert_eq!(folder.as_os_str().len(), FIXED_FOLDER_PATH_BYTES);
    seed_workspace_folder(folders, folder)
}

/// Create `folder` and save it as the one workspace's folder.
fn seed_workspace_folder(
    folders: tempfile::TempDir,
    folder: PathBuf,
) -> (tempfile::TempDir, PathBuf) {
    fixture::create_dir_all(&folder);
    let workspaces = WorkspacesFile {
        current_scope: WorkspaceScope::All,
        workspaces: vec![WorkspaceConfig::with_one_folder(
            WorkspaceId::new("ws"),
            "w",
            folder.clone(),
        )],
    };
    workspace_manager::save(&json_store::data_dir(), &workspaces).expect("save workspace");
    (folders, folder)
}

/// `files` closed files with `per_file` unlabelled bookmarks each.
fn seed_closed_bookmarks(folder: &Path, files: usize, per_file: usize) {
    for file in 0..files {
        let path = folder.join(format!("c{file:03}.rs"));
        fixture::write_text(&path, "x\n");
        let bookmarks = (0..per_file)
            .map(|line| {
                BookmarkRecord::new(LineIndex::new(u32::try_from(line).expect("line")), None)
            })
            .collect::<Vec<_>>();
        bookmark_service::save_for_path(&json_store::data_dir(), &path, &bookmarks)
            .expect("save bookmarks");
    }
}

/// An open editor holding `count` bookmarks, labelled with `label_bytes`
/// bytes each when non-zero.
fn open_editor_with_bookmarks(
    window: &LushtextWindow,
    folder: &Path,
    name: &str,
    count: usize,
    label_bytes: usize,
) -> PathBuf {
    let path = folder.join(name);
    let content = (0..count)
        .map(|line| format!("l{line}\n"))
        .collect::<String>();
    fixture::write_text(&path, &content);
    let bookmarks = (0..count)
        .map(|line| {
            BookmarkRecord::new(
                LineIndex::new(u32::try_from(line).expect("line")),
                (label_bytes > 0).then(|| format!("{line:08}{}", "x".repeat(label_bytes))),
            )
        })
        .collect::<Vec<_>>();
    bookmark_service::save_for_path(&json_store::data_dir(), &path, &bookmarks)
        .expect("save editor bookmarks");
    window.open_document(&path);
    wait_until(Duration::from_secs(60), || {
        window.notes_evidence().active_document_bookmark_count == count
    });
    path
}

fn new_window() -> LushtextWindow {
    let window = crate::common::test_window();
    present_window(&window);
    wait_until(Duration::from_secs(10), || {
        !window.imp().sidebar.all_workspace_folder_paths().is_empty()
    });
    window
}

fn browser(window: &LushtextWindow) -> NotesBrowserRuntimeSnapshot {
    window.notes_evidence().browser.expect("notes browser open")
}

fn dialog(window: &LushtextWindow) -> libadwaita::Dialog {
    window
        .visible_dialog()
        .and_then(|dialog| dialog.downcast::<libadwaita::Dialog>().ok())
        .expect("notes browser dialog")
}

fn notes_list(window: &LushtextWindow) -> NotesBrowserList {
    find_notes_browser_list(&dialog(window).child().expect("dialog child")).expect("notes list")
}

/// Open Browse Notes and wait until its first query has published `rows`.
fn open_browser_and_wait(window: &LushtextWindow, rows: u32) {
    activate_action(window, "show-notes");
    wait_until(Duration::from_secs(120), || {
        window.notes_evidence().browser.is_some_and(|b| {
            b.source_ready
                && b.query.active == 0
                && b.query.pending == 0
                && b.listed_rows == rows
                && b.growing_rows == 0
        })
    });
}

/// Labels of the list rows GTK draws inside the scroller's viewport (A10).
fn drawn_row_titles(list: &NotesBrowserList) -> Vec<String> {
    let scroller = list
        .list_view
        .parent()
        .and_then(|parent| parent.downcast::<gtk4::ScrolledWindow>().ok())
        .expect("the list's own scroller");
    let viewport = f64::from(scroller.height());
    mapped_list_rows(&list.list_view)
        .filter(|row| row.css_name() == "row")
        .filter(|row| {
            row.compute_bounds(&scroller).is_some_and(|bounds| {
                f64::from(bounds.y() + bounds.height()) > 0.0 && f64::from(bounds.y()) < viewport
            })
        })
        .filter_map(|row| labels_in(&row).into_iter().next())
        .collect()
}

/// D1/D2: 20,000 closed-file bookmarks plus 20,000 open-editor bookmarks are
/// all listed, the last is reached and drawn, nothing says "refine", and the
/// realized rows stay within GTK's cap (A1).
#[test]
fn test_every_note_and_bookmark_is_listed_and_the_last_is_drawn() {
    let (_folders, folder) = seed_workspace();
    seed_closed_bookmarks(&folder, 20, 1_000);
    let window = new_window();
    open_editor_with_bookmarks(&window, &folder, "zz-open.rs", 20_000, 0);
    open_browser_and_wait(&window, 40_000);

    let snapshot = browser(&window);
    assert_eq!(snapshot.source_rows, 40_000);
    assert_eq!(snapshot.rows_found, 40_000);
    assert!(!snapshot.limited);
    let list = notes_list(&window);
    assert_eq!(list.items().n_items(), 40_000);
    assert!(
        !labels_in(&dialog(&window).child().expect("child"))
            .iter()
            .any(|label| label.contains("Refine") || label.contains("Showing")),
        "no refine or limit notice"
    );

    // The last row: reach it the way End does, by scrolling to it with focus.
    list.list_view.scroll_to(
        39_999,
        gtk4::ListScrollFlags::FOCUS | gtk4::ListScrollFlags::SELECT,
        None,
    );
    flush_after_delay(Duration::from_millis(300));
    assert_eq!(list.selected(), Some(39_999));
    let selected = browser(&window).selected_source_index.expect("selected");
    assert!(selected < 40_000);
    let drawn = drawn_row_titles(&list);
    assert!(!drawn.is_empty(), "rows are drawn at the end of the list");
    let realized = browser(&window).realized_row_widgets;
    assert!(
        realized <= 256,
        "realized row widgets stay within GTK's cap, got {realized}"
    );
    dialog(&window).close();
    flush_events();
}

/// D2: realized row widgets at 131,072 rows stay within the A1 cap, and the
/// byte budgets, not a count, bound the source. The rows' size is fixed
/// ([`seed_workspace_of_fixed_length`]), so the room left for counting does
/// not follow the host.
#[test]
fn test_the_list_stays_virtualized_at_131072_rows() {
    let (_folders, folder) = seed_workspace_of_fixed_length();
    seed_closed_bookmarks(&folder, 128, 1_024);
    let window = new_window();
    activate_action(&window, "show-notes");
    wait_until(Duration::from_secs(300), || {
        window.notes_evidence().browser.is_some_and(|b| {
            b.source_ready && b.query.active == 0 && b.query.pending == 0 && b.listed_rows > 0
        })
    });
    flush_after_delay(Duration::from_millis(300));
    let snapshot = browser(&window);
    assert_eq!(u64::from(snapshot.listed_rows), snapshot.source_rows as u64);
    // The retained-graph budget, not a count, bounds the source: every row is
    // found, the ones that fit are listed, and the cut is stated.
    assert!(
        snapshot.source_rows >= 64 * 1024,
        "the byte budgets retain most of the source, got {}",
        snapshot.source_rows
    );
    assert_eq!(
        snapshot.rows_found,
        128 * 1024,
        "every row is found: found {} (lower bound {}), source {} rows, truncated {}, source {:?}",
        snapshot.rows_found,
        snapshot.found_is_lower_bound,
        snapshot.source_rows,
        snapshot.source_truncated,
        snapshot.source,
    );
    assert_eq!(snapshot.limited, snapshot.source_rows < snapshot.rows_found);
    assert!(
        snapshot.realized_row_widgets <= 256,
        "realized rows {} within GTK's cap",
        snapshot.realized_row_widgets
    );
    dialog(&window).close();
    flush_events();
}

/// D6/task 8.2: the browser's dispatches at the 16,384-row reference case on
/// the optimized widget build (`bound-notes-browser-by-budget`; revised by
/// `lighten-notes-browser-rows` D6 and task 8.2).
///
/// Frames are judged by their **layout phase**: under the harness's cairo
/// renderer the dialog's animation frames cost 16–30 ms of paint whatever its
/// rows (ledger A111), so whole-frame worst values are printed, never
/// asserted. The query frame's layout and the close input dispatch fit
/// `B_INTERACT_US` (rows measured without shaping, A108; rows retired in
/// slices after the close, A110), and so does every retirement turn. The
/// frames that first show the rows realize them in steps of 32 (D5), each
/// within the frame budget in layout.
#[test]
fn test_browser_dispatches_stay_within_their_measured_bounds() {
    const MS: u128 = 1_000;
    let (_folders, folder) = seed_workspace();
    seed_closed_bookmarks(&folder, 16, 1_024);
    let window = new_window();
    flush_after_delay(Duration::from_millis(300));

    let started = Instant::now();
    gio::prelude::ActionGroupExt::activate_action(&window, "show-notes", None);
    let open_action = started.elapsed();
    let (held, until_rows) = worst_dispatch_until(Duration::from_secs(120), || {
        window.notes_evidence().browser.is_some_and(|b| {
            b.source_ready
                && b.query.active == 0
                && b.query.pending == 0
                && b.listed_rows == 16 * 1024
        })
    });
    assert!(held, "the browser lists every row");
    let (_, first_frames) =
        phase_split_dispatch_until(&window, Duration::from_millis(700), || false);

    let child = dialog(&window).child().expect("child");
    let entry = find_descendant(&child, glib::object::ObjectExt::is::<gtk4::SearchEntry>)
        .and_then(|widget| widget.downcast::<gtk4::SearchEntry>().ok())
        .expect("search entry");
    let queries = browser(&window).query.started;
    let typed = Instant::now();
    entry.set_text("c000.rs");
    let keystroke = typed.elapsed();
    let (held, query_publish) = worst_dispatch_until(Duration::from_secs(60), || {
        window.notes_evidence().browser.is_some_and(|b| {
            b.query.started > queries && b.query.active == 0 && b.listed_rows == 1_024
        })
    });
    assert!(held, "the query publishes");
    let (_, query_frames) =
        phase_split_dispatch_until(&window, Duration::from_millis(500), || false);

    let closing = Instant::now();
    dialog(&window).close();
    let close_input = closing.elapsed();
    let (retired, close_frames) =
        phase_split_dispatch_until(&window, Duration::from_secs(10), || {
            window.notes_evidence().retiring_rows == 0
        });
    assert!(retired, "the closed browser's rows are retired");
    let retirement_turn = window.notes_evidence().longest_row_retirement_turn_us;
    println!(
        "list-budget-evidence {{\"case\":\"notes16384\",\"open_action_us\":{},\"until_rows_us\":{},\"first_frames_us\":{},\"first_frame_layout_us\":{},\"first_frame_paint_us\":{},\"keystroke_us\":{},\"query_publish_us\":{},\"query_frames_us\":{},\"query_frame_layout_us\":{},\"close_input_us\":{},\"close_frames_us\":{},\"close_frame_layout_us\":{},\"retirement_turn_us\":{}}}",
        open_action.as_micros(),
        until_rows.as_micros(),
        first_frames.dispatch.as_micros(),
        first_frames.layout.as_micros(),
        first_frames.paint.as_micros(),
        keystroke.as_micros(),
        query_publish.as_micros(),
        query_frames.dispatch.as_micros(),
        query_frames.layout.as_micros(),
        close_input.as_micros(),
        close_frames.dispatch.as_micros(),
        close_frames.layout.as_micros(),
        retirement_turn,
    );
    if timing_verdicts_enforced() {
        let interact = u128::from(B_INTERACT_US.as_us());
        assert!(
            open_action.as_micros() < u128::from(B_SETTLE_US.as_us()),
            "{open_action:?}"
        );
        assert!(until_rows.as_micros() < 40 * MS, "{until_rows:?}");
        assert!(
            first_frames.layout.as_micros() < u128::from(FIRST_FRAME_LAYOUT_BOUND_US),
            "the first frame's layout: {first_frames:?}"
        );
        assert!(keystroke.as_micros() < interact, "{keystroke:?}");
        // The publish rebinds about 205 realized rows, each checking its
        // primary font's coverage of the new text (D2): 5.6–5.7 ms on the
        // optimized build (`main` 2.2–2.8, whose 18–19 ms of text measurement
        // ran in the frame after it instead).
        assert!(query_publish.as_micros() < interact, "{query_publish:?}");
        assert!(
            query_frames.layout.as_micros() < interact,
            "the query frame's layout: {query_frames:?}"
        );
        assert!(
            close_input.as_micros() < interact,
            "the close input dispatch: {close_input:?}"
        );
        assert!(
            close_frames.layout.as_micros() < u128::from(B_SETTLE_US.as_us()),
            "the close frames' layout (the dialog unmapped at the animation's end): {close_frames:?}"
        );
        assert!(
            u128::from(retirement_turn) < interact,
            "a retirement turn: {retirement_turn} us"
        );
    }
}

/// The frames that first show 16,384 rows: each one's layout phase. A staged
/// first publish lists 32 rows, then 32 more a frame (D5), so each frame
/// realizes about 32 rows (5–6 ms of layout on the optimized build, where
/// `main` laid out about 205 in 36–38 ms); bounded by the frame budget.
const FIRST_FRAME_LAYOUT_BOUND_US: u64 = B_SETTLE_US.as_us();

/// D2: a query that still lists the selected row keeps it selected and does
/// not reload its preview.
#[test]
fn test_the_selection_survives_a_query_without_reloading_the_preview() {
    let (_folders, folder) = seed_workspace();
    seed_closed_bookmarks(&folder, 3, 4);
    let window = new_window();
    open_browser_and_wait(&window, 12);
    let list = notes_list(&window);
    list.set_selected(5);
    wait_until(Duration::from_secs(10), || {
        browser(&window).preview.active == 0 && browser(&window).preview.started > 0
    });
    let selected = browser(&window).selected_source_index.expect("selected");
    let previews_started = browser(&window).preview.started;
    // Narrow to the selected row's own file, which still lists it.
    let subtitle = list
        .item(5)
        .and_then(|item| item.subtitle())
        .expect("subtitle");
    let file = ["c000", "c001", "c002"]
        .into_iter()
        .find(|name| subtitle.contains(name))
        .expect("the row names its file");
    let started = browser(&window).query.started;
    ActionGroupExt::activate_action(&window, "set-notes-browser-query", Some(&file.to_variant()));
    wait_until(Duration::from_secs(10), || {
        let b = browser(&window);
        b.query.started > started
            && b.query.active == 0
            && b.listed_rows == 4
            && b.growing_rows == 0
    });
    let after = browser(&window);
    assert_eq!(after.selected_source_index, Some(selected));
    assert_eq!(
        after.preview.started, previews_started,
        "the kept selection's preview is not loaded again"
    );
    dialog(&window).close();
    flush_events();
}

/// D1: a section header is not a row, so the flat index of
/// `win.select-notes-browser-row` and keyboard moves across a section
/// boundary land on items; Enter previews without opening.
#[test]
fn test_rows_cross_section_boundaries_without_headers() {
    let (_folders, folder) = seed_workspace();
    seed_closed_bookmarks(&folder, 1, 2);
    folder_note_service::save_for_folder(
        &json_store::data_dir(),
        &folder,
        &RichNoteBody::new("folder body"),
    )
    .expect("save folder note");
    let doc = folder.join("doc.md");
    fixture::write_text(&doc, "doc\n");
    document_note_service::save_for_path(&json_store::data_dir(), &doc, &RichNoteBody::new("doc"))
        .expect("save document note");
    let window = new_window();
    open_browser_and_wait(&window, 4);
    let list = notes_list(&window);
    assert_eq!(
        list.section_titles(),
        ["Bookmarks", "Folder Notes", "Document Notes"]
    );

    // Flat automation index 2 is the folder note: headers are not counted.
    ActionGroupExt::activate_action(
        &window,
        "select-notes-browser-row",
        Some(&2u32.to_variant()),
    );
    flush_events();
    assert_eq!(list.selected(), Some(2));
    let child = dialog(&window).child().expect("child");
    wait_until(Duration::from_secs(5), || {
        labels_in(&child)
            .iter()
            .any(|label| label.starts_with("Folder Note"))
    });

    // Headers take no keyboard focus (A94).
    let mut child_widget = list.list_view.first_child();
    while let Some(widget) = child_widget {
        if widget.css_name() == "header" {
            assert!(
                !widget.is_focusable() && !widget.can_focus()
                    || find_descendant(&widget, WidgetExt::is_focusable).is_none(),
                "a section header is not a focus stop"
            );
        }
        child_widget = widget.next_sibling();
    }

    // Enter on the last bookmark previews it and opens nothing.
    list.activate(1);
    flush_events();
    assert_eq!(list.selected(), Some(1));
    assert!(window.visible_dialog().is_some(), "Enter does not open");
    dialog(&window).close();
    flush_events();
}

/// D5: a text-budget cut shows "Showing X of Y", lists the rows after the
/// refused one, and announces once across later queries.
#[test]
fn test_a_text_cut_says_showing_x_of_y_and_announces_once() {
    let _reset = TextBudgetReset;
    let (_folders, folder) = seed_workspace();
    let path = folder.join("big.rs");
    fixture::write_text(&path, "a\nb\n");
    bookmark_service::save_for_path(
        &json_store::data_dir(),
        &path,
        &[
            BookmarkRecord::new(LineIndex::ZERO, Some("a".repeat(4_096))),
            BookmarkRecord::new(LineIndex::new(1), Some("b".repeat(4_096))),
        ],
    )
    .expect("save bookmarks");
    folder_note_service::save_for_folder(
        &json_store::data_dir(),
        &folder,
        &RichNoteBody::new("folder"),
    )
    .expect("save folder note");
    set_notes_browser_budgets_for_test(6_000, 0);
    let window = new_window();
    open_browser_and_wait(&window, 2);

    let snapshot = browser(&window);
    assert_eq!(snapshot.source_rows, 2, "one bookmark and the folder note");
    assert_eq!(snapshot.rows_found, 3);
    assert!(snapshot.limited);
    assert_eq!(snapshot.limit_announcements, 1);
    let child = dialog(&window).child().expect("child");
    assert!(
        labels_in(&child).iter().any(|label| label
            == "Showing 2 of 3 notes and bookmarks. The rest exceed the memory budget."),
        "the limit label states X of Y"
    );
    assert_eq!(
        notes_list(&window).section_titles(),
        ["Bookmarks", "Folder Notes"]
    );
    // The limit label is a status whose accessible name is its visible text.
    let limit_label = find_descendant(&child, |widget| {
        widget
            .downcast_ref::<gtk4::Label>()
            .is_some_and(|label| label.text().starts_with("Showing "))
    })
    .expect("limit label");
    lushtext_ui::ui::accessibility::test_audit::AccessibleAudit::new()
        .role(gtk4::AccessibleRole::Status)
        .properties(&[gtk4::AccessibleProperty::Label])
        .assert_on(&limit_label);
    // The automation snapshot projects the same facts (D9).
    let app = window
        .application()
        .and_then(|app| app.downcast::<lushtext_ui::app::LushtextApplication>().ok())
        .expect("lushtext application");
    let notes = lushtext_ui::ui::automation::app_snapshot(&app)
        .window
        .expect("window snapshot")
        .notes;
    assert!(notes.browser_open);
    assert_eq!(notes.browser_row_count, 2);
    assert_eq!(notes.browser_rows_found, 3);
    assert!(notes.browser_limited);

    for query in ["folder", "a", ""] {
        let started = browser(&window).query.started;
        ActionGroupExt::activate_action(
            &window,
            "set-notes-browser-query",
            Some(&query.to_variant()),
        );
        wait_until(Duration::from_secs(10), || {
            let b = browser(&window);
            b.query.started > started && b.query.active == 0 && b.query.pending == 0
        });
    }
    assert_eq!(browser(&window).limit_announcements, 1, "announced once");
    dialog(&window).close();
    flush_events();
}

/// D4: 20,000 open-editor bookmarks are captured across several turns, each
/// within B_SETTLE, with no count.
#[test]
fn test_a_20000_bookmark_editor_is_captured_in_bounded_turns() {
    let _reset = TextBudgetReset;
    let (_folders, folder) = seed_workspace();
    let window = new_window();
    open_editor_with_bookmarks(&window, &folder, "open.rs", 20_000, 0);
    // A turn ends at the first unit started at or after the slice; on a fast
    // host 20,000 bookmarks fit one slice, so the test caps units per turn to
    // see the turns, and the clock-driven bound is checked by the timing below.
    set_notes_browser_budgets_for_test(0, 8);
    open_browser_and_wait(&window, 20_000);
    let snapshot = browser(&window);
    assert!(
        snapshot.snapshot.turns > 1,
        "the capture took {} turns",
        snapshot.snapshot.turns
    );
    assert!(!snapshot.limited);
    println!(
        "list-budget-evidence {{\"case\":\"capture20000\",\"turns\":{},\"worst_turn_us\":{}}}",
        snapshot.snapshot.turns, snapshot.snapshot.worst_turn_us
    );
    if timing_verdicts_enforced() {
        assert!(snapshot.snapshot.worst_turn_us < B_SETTLE_US.as_us());
    }
    dialog(&window).close();
    flush_events();
}

/// D4: a bookmark added between capture slices restarts that editor, and the
/// listed set is consistent with the final bookmarks.
#[test]
fn test_a_bookmark_change_mid_capture_restarts_the_editor() {
    let _reset = TextBudgetReset;
    // Several units per turn at most, so the capture is still running when
    // the test acts between turns, however fast the host is.
    set_notes_browser_budgets_for_test(0, 8);
    let (_folders, folder) = seed_workspace();
    let window = new_window();
    open_editor_with_bookmarks(&window, &folder, "open.rs", 20_000, 0);
    let editor = window
        .imp()
        .tab_view
        .selected_page()
        .and_then(|page| page.child().downcast::<LushtextEditorPage>().ok())
        .expect("active editor");
    gio::prelude::ActionGroupExt::activate_action(&window, "show-notes", None);
    let context = glib::MainContext::default();
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline
        && !window
            .notes_evidence()
            .browser
            .is_some_and(|b| b.snapshot.turns >= 1 && b.snapshot_capturing)
    {
        context.iteration(false);
    }
    assert!(
        browser(&window).snapshot_capturing,
        "caught the capture mid-way"
    );
    let mut bookmarks = editor.bookmark_records();
    bookmarks.push(BookmarkRecord::new(
        LineIndex::new(20_000),
        Some("added".to_string()),
    ));
    editor.load_bookmarks(&bookmarks);
    wait_until(Duration::from_secs(60), || {
        window.notes_evidence().browser.is_some_and(|b| {
            b.source_ready && b.query.active == 0 && b.query.pending == 0 && b.listed_rows > 0
        })
    });
    let snapshot = browser(&window);
    assert!(snapshot.snapshot.restarts >= 1, "the restart is counted");
    assert_eq!(snapshot.listed_rows, 20_001, "the capture is consistent");
    dialog(&window).close();
    flush_events();
}

/// D4/D5: a snapshot byte cut counts the rows it did not copy into Y.
#[test]
fn test_a_snapshot_byte_cut_counts_the_rows_it_did_not_copy() {
    let (_folders, folder) = seed_workspace();
    let window = new_window();
    // 3,000 bookmarks with 2 KiB labels exceed the 4 MiB capture budget.
    open_editor_with_bookmarks(&window, &folder, "labelled.rs", 3_000, 2_048);
    activate_action(&window, "show-notes");
    wait_until(Duration::from_secs(60), || {
        window.notes_evidence().browser.is_some_and(|b| {
            b.source_ready && b.query.active == 0 && b.query.pending == 0 && b.listed_rows > 0
        })
    });
    let snapshot = browser(&window);
    assert!(snapshot.limited);
    assert!(snapshot.source_rows < 3_000);
    assert_eq!(snapshot.rows_found, 3_000);
    assert_eq!(
        snapshot.snapshot.rows_counted_not_retained,
        u64::try_from(3_000 - snapshot.source_rows).expect("small")
    );
    dialog(&window).close();
    flush_events();
}

/// D4/D5: an in-scope editor the capture reaches only after its byte cut is
/// counted once. The worker reads that file's bookmark sidecar in its place
/// (the editor is not in the snapshot), so counting its live rows as well
/// made "of Y" count them twice.
#[test]
fn test_an_in_scope_editor_past_the_capture_cut_is_counted_once() {
    let (_folders, folder) = seed_workspace();
    let window = new_window();
    // The first editor's 3,000 bookmarks with 2 KiB labels exceed the 4 MiB
    // capture budget, so the second editor's path is never retained.
    open_editor_with_bookmarks(&window, &folder, "labelled.rs", 3_000, 2_048);
    open_editor_with_bookmarks(&window, &folder, "after.rs", 5, 0);
    activate_action(&window, "show-notes");
    wait_until(Duration::from_secs(60), || {
        window.notes_evidence().browser.is_some_and(|b| {
            b.source_ready && b.query.active == 0 && b.query.pending == 0 && b.listed_rows > 0
        })
    });
    let snapshot = browser(&window);
    assert!(snapshot.limited);
    assert_eq!(
        snapshot.rows_found,
        3_000 + 5,
        "every bookmark counted once"
    );
    dialog(&window).close();
    flush_events();
}

/// D4: closing the dialog mid-capture removes the turn source; nothing
/// publishes afterwards.
#[test]
fn test_closing_mid_capture_removes_the_turn_source() {
    let _reset = TextBudgetReset;
    // Several units per turn at most, so the capture is still running when
    // the test acts between turns, however fast the host is.
    set_notes_browser_budgets_for_test(0, 8);
    let (_folders, folder) = seed_workspace();
    let window = new_window();
    open_editor_with_bookmarks(&window, &folder, "open.rs", 20_000, 0);
    gio::prelude::ActionGroupExt::activate_action(&window, "show-notes", None);
    let context = glib::MainContext::default();
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline
        && !window
            .notes_evidence()
            .browser
            .is_some_and(|b| b.snapshot.turns >= 1 && b.snapshot_capturing)
    {
        context.iteration(false);
    }
    assert!(browser(&window).snapshot_capturing);
    dialog(&window).close();
    flush_after_delay(Duration::from_millis(500));
    assert!(window.notes_evidence().browser.is_none());
}

/// D2: republishing over realized, selected rows, as queries do, keeps the
/// model consistent with each emission. A model already holding the new rows
/// while its removal was emitted crashed GTK's list item manager
/// (`gtk_rb_tree_node_get_previous` from `gtk_list_item_manager_ensure_items`).
#[test]
fn test_repeated_queries_over_realized_rows_republish_safely() {
    let (_folders, folder) = seed_workspace();
    seed_closed_bookmarks(&folder, 2, 512);
    let window = new_window();
    open_browser_and_wait(&window, 1_024);
    let list = notes_list(&window);
    list.list_view
        .scroll_to(600, gtk4::ListScrollFlags::SELECT, None);
    flush_after_delay(Duration::from_millis(200));
    for (query, rows) in [
        ("c000", 512),
        ("", 1_024),
        ("c001", 512),
        ("zzz-none", 0),
        ("", 1_024),
    ] {
        let started = browser(&window).query.started;
        ActionGroupExt::activate_action(
            &window,
            "set-notes-browser-query",
            Some(&query.to_variant()),
        );
        wait_until(Duration::from_secs(10), || {
            let b = browser(&window);
            b.query.started > started
                && b.query.active == 0
                && b.listed_rows == rows
                && b.growing_rows == 0
        });
        flush_after_delay(Duration::from_millis(100));
    }
    assert_eq!(list.items().n_items(), 1_024);
    // `lighten-notes-browser-rows` task 2.5: close while GTK holds the
    // scrolled band, then open the browser again before the closed one's rows
    // are retired; the new browser lists every row and nothing warns.
    dialog(&window).close();
    assert!(window.notes_evidence().retiring_rows > 0);
    open_browser_and_wait(&window, 1_024);
    // The closed dialog may still be the host's visible one while it fades;
    // once its rows are retired the new browser's list is the one shown.
    wait_until(Duration::from_secs(10), || {
        window.notes_evidence().retiring_rows == 0
    });
    flush_after_delay(Duration::from_millis(300));
    assert_eq!(browser(&window).listed_rows, 1_024);
    assert_eq!(notes_list(&window).items().n_items(), 1_024);
    dialog(&window).close();
    wait_until(Duration::from_secs(10), || {
        window.notes_evidence().retiring_rows == 0
    });
}

/// `lighten-notes-browser-rows` D4/task 2.5: closing the browser scrolled to
/// the middle of 16,384 rows retires its rows in slices after the close:
/// no row widget is created while they go (the rows GTK never realized are
/// removed first, ledger A110), the dialog stays alive until its list is empty
/// (finalizing it would tear every row down at once) and is finalized after,
/// and every turn fits `B_INTERACT_US` on the optimized build.
#[test]
fn test_closing_a_scrolled_browser_retires_its_rows_in_slices() {
    let (_folders, folder) = seed_workspace();
    seed_closed_bookmarks(&folder, 16, 1_024);
    let window = new_window();
    open_browser_and_wait(&window, 16 * 1024);
    let list = notes_list(&window);
    list.list_view
        .scroll_to(8_192, gtk4::ListScrollFlags::NONE, None);
    flush_after_delay(Duration::from_millis(300));
    assert!(
        list.row_widgets().len() > 1,
        "the scrolled band is realized"
    );
    let factory = list
        .list_view
        .factory()
        .and_downcast::<gtk4::SignalListItemFactory>()
        .expect("the row factory");
    let setups = std::rc::Rc::new(std::cell::Cell::new(0u32));
    factory.connect_setup({
        let setups = std::rc::Rc::clone(&setups);
        move |_, _| setups.set(setups.get() + 1)
    });
    let dialog_weak = glib::object::ObjectExt::downgrade(&dialog(&window));
    drop(list);
    dialog(&window).close();
    assert!(window.notes_evidence().retiring_rows > 0);
    let deadline = Instant::now() + Duration::from_secs(20);
    while window.notes_evidence().retiring_rows > 0 {
        assert!(Instant::now() < deadline, "the retirement ends");
        assert!(
            dialog_weak.upgrade().is_some(),
            "the dialog lives while its rows are retired"
        );
        flush_events();
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(setups.get(), 0, "no row widget is created while retiring");
    wait_until(Duration::from_secs(10), || dialog_weak.upgrade().is_none());
    assert!(
        dialog_weak.upgrade().is_none(),
        "the dialog is finalized once its rows are gone"
    );
    let turn = window.notes_evidence().longest_row_retirement_turn_us;
    println!("list-budget-evidence {{\"case\":\"notes-retire-scrolled\",\"turn_us\":{turn}}}");
    if timing_verdicts_enforced() {
        assert!(turn < B_INTERACT_US.as_us(), "a retirement turn: {turn} us");
    }
}

/// `lighten-notes-browser-rows` task 2.4: a row's text widgets expose the
/// `label` role and the bound text as their accessible label; a query that
/// retargets the row replaces it, and the section header keeps `heading`.
#[test]
fn test_notes_row_text_is_a_label_carrying_the_row_text() {
    use lushtext_ui::ui::row_text::LushtextRowText;
    let (_folders, folder) = seed_workspace();
    seed_closed_bookmarks(&folder, 2, 2);
    let window = new_window();
    open_browser_and_wait(&window, 4);
    let list = notes_list(&window);
    let first_row =
        |list: &NotesBrowserList| list.row_widgets().into_iter().next().expect("a drawn row");
    let texts = |row: &gtk4::Widget| -> Vec<LushtextRowText> {
        let mut found = Vec::new();
        let mut stack = vec![row.clone()];
        while let Some(widget) = stack.pop() {
            if let Some(text) = widget.downcast_ref::<LushtextRowText>() {
                found.push(text.clone());
            }
            let mut child = widget.last_child();
            while let Some(next) = child {
                child = next.prev_sibling();
                stack.push(next);
            }
        }
        found
    };
    wait_until(Duration::from_secs(5), || !list.row_widgets().is_empty());
    let row = first_row(&list);
    let row_texts = texts(&row);
    assert_eq!(row_texts.len(), 2, "a title and a subtitle");
    for text in &row_texts {
        lushtext_ui::ui::accessibility::test_audit::AccessibleAudit::new()
            .role(gtk4::AccessibleRole::Label)
            .assert_on(text);
        assert!(
            crate::common::accessible_label_is(text, &text.text()),
            "the accessible label is the row text {:?}",
            text.text()
        );
    }
    let before = row_texts[1].text();
    // A query that keeps one file retargets the row in place.
    let started = browser(&window).query.started;
    ActionGroupExt::activate_action(
        &window,
        "set-notes-browser-query",
        Some(&"c001".to_variant()),
    );
    wait_until(Duration::from_secs(10), || {
        let b = browser(&window);
        b.query.started > started
            && b.query.active == 0
            && b.listed_rows == 2
            && b.growing_rows == 0
    });
    flush_after_delay(Duration::from_millis(100));
    let row_texts = texts(&first_row(&list));
    assert_ne!(row_texts[1].text(), before, "the row shows the new entry");
    assert!(crate::common::accessible_label_is(
        &row_texts[1],
        &row_texts[1].text()
    ));
    // The section header keeps the heading role it has with a label.
    let mut header = list.list_view.first_child();
    let mut seen_header = false;
    while let Some(widget) = header {
        if widget.css_name() == "header" && widget.is_visible() {
            let title = widget
                .first_child()
                .and_downcast::<LushtextRowText>()
                .expect("the header's title");
            lushtext_ui::ui::accessibility::test_audit::AccessibleAudit::new()
                .role(gtk4::AccessibleRole::Heading)
                .assert_on(&title);
            assert_eq!(title.text(), "Bookmarks");
            seen_header = true;
        }
        header = widget.next_sibling();
    }
    assert!(seen_header, "a section header is drawn");
    dialog(&window).close();
    wait_until(Duration::from_secs(10), || {
        window.notes_evidence().retiring_rows == 0
    });
}

/// Row-height parity in the browser itself (`lighten-notes-browser-rows`
/// D2): each realized row's title and subtitle measure and allocate what a
/// `GtkLabel` with the same classes and text gets in the same box, so the
/// rows keep `main`'s pitch. The visual smoke showed a one-pixel-shorter row
/// that the isolated `row_text.rs` comparison did not.
#[test]
fn test_notes_row_text_measures_like_a_label_in_the_browser() {
    use lushtext_ui::ui::row_text::LushtextRowText;
    let (_folders, folder) = seed_workspace();
    seed_closed_bookmarks(&folder, 2, 2);
    let window = new_window();
    open_browser_and_wait(&window, 4);
    let list = notes_list(&window);
    wait_until(Duration::from_secs(5), || !list.row_widgets().is_empty());
    let row = list.row_widgets().into_iter().next().expect("a drawn row");
    let mut texts = Vec::new();
    let mut stack = vec![row];
    while let Some(widget) = stack.pop() {
        if let Some(text) = widget.downcast_ref::<LushtextRowText>() {
            texts.push(text.clone());
        }
        let mut child = widget.first_child();
        while let Some(next) = child {
            child = next.next_sibling();
            stack.push(next);
        }
    }
    assert_eq!(texts.len(), 2, "a title and a subtitle");
    let mut pairs = Vec::new();
    for text in &texts {
        let label = gtk4::Label::new(Some(&text.text()));
        label.set_ellipsize(gtk4::pango::EllipsizeMode::End);
        label.set_xalign(0.0);
        for class in text.css_classes() {
            label.add_css_class(&class);
        }
        text.parent()
            .and_downcast::<gtk4::Box>()
            .expect("the title box")
            .append(&label);
        pairs.push((text.clone(), label));
    }
    flush_after_delay(Duration::from_millis(100));
    for (text, label) in &pairs {
        let (text_min, text_nat, text_base, _) = text.measure(gtk4::Orientation::Vertical, -1);
        let (label_min, label_nat, label_base, _) = label.measure(gtk4::Orientation::Vertical, -1);
        assert_eq!(
            (text_min, text_nat, text_base, text.height()),
            (label_min, label_nat, label_base, label.height()),
            "{:?} {:?}: height and baseline against a label",
            text.css_classes(),
            text.text()
        );
    }
    for (_, label) in pairs {
        label.unparent();
    }
    dialog(&window).close();
    wait_until(Duration::from_secs(10), || {
        window.notes_evidence().retiring_rows == 0
    });
}
