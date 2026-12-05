// SPDX-License-Identifier: GPL-3.0-or-later

//! Minimap marker binning (`bin-minimap-markers-per-row`): every marker of
//! every kind on a line the strip shows is drawn, with no count cap; the
//! strip follows the map when it scrolls; modified-since-save tracking is a
//! property-less tag that leaves no trace in the document; and the marker
//! work fits the interaction budgets at 131,072 markers of each kind.
//!
//! `minimap_marker_count` and `minimap_marker_bounds` report the runs drawn
//! in the band the map shows, so an assertion about a marker far down the
//! document scrolls the map to it first.

use crate::common::{
    ensure_gtk_init, flush_events, test_application, timing_verdicts_enforced,
    wait_for_painted_frame, wait_until, worst_dispatch_until,
};
use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk4::gio::prelude::SettingsExt;
use gtk4::prelude::*;
use lushtext_model::budgets::responsiveness_budget::{B_INTERACT_US, B_SETTLE_US};
use lushtext_ui::config::keys;
use lushtext_ui::ui::editor_page::{LushtextEditorPage, MinimapMarkerKind};
use sourceview5::prelude::SearchSettingsExt;
use std::time::{Duration, Instant};

/// 131,072 marked lines, the density the change measures.
const DENSE: i32 = 1 << 17;
/// 65,536 long lines, the most that fit under the minimap size tier.
const LONG: i32 = 1 << 16;

const KINDS: [MinimapMarkerKind; 4] = [
    MinimapMarkerKind::Bookmark,
    MinimapMarkerKind::Search,
    MinimapMarkerKind::Modified,
    MinimapMarkerKind::LongLine,
];

fn enable_minimap(long_line_markers: bool) {
    let settings = lushtext_ui::ui::settings_writes::shared();
    settings
        .set_boolean(keys::SHOW_MINIMAP, true)
        .expect("enable minimap");
    settings
        .set_boolean(keys::MINIMAP_LONG_LINE_MARKERS_VISIBLE, long_line_markers)
        .expect("long-line markers");
}

fn present(page: &LushtextEditorPage, height: i32) -> gtk4::ApplicationWindow {
    let window = gtk4::ApplicationWindow::builder()
        .application(&test_application())
        .default_width(1000)
        .default_height(height)
        .child(page)
        .build();
    window.present();
    flush_events();
    wait_until(Duration::from_secs(5), || {
        page.source_view().is_mapped() && page.source_view().visible_rect().height() > 0
    });
    wait_until(Duration::from_secs(10), || {
        let (Some(map), Some(strip)) = (
            page.minimap_source_map_widget(),
            page.minimap_marker_strip_widget(),
        ) else {
            return false;
        };
        page.is_minimap_visible()
            && map.is_mapped()
            && strip.is_mapped()
            && strip.height() > 0
            && map.height() > 0
    });
    window
}

fn map_value(page: &LushtextEditorPage) -> f64 {
    page.minimap_source_map_widget()
        .and_then(|map| map.vadjustment())
        .map_or(0.0, |adjustment| adjustment.value())
}

/// Scroll the editor to `fraction` of its range and wait until the map
/// followed (the map scrolls with its view).
fn scroll_editor_to(page: &LushtextEditorPage, fraction: f64) {
    let adjustment = page.source_view().vadjustment().expect("editor adjustment");
    let before = map_value(page);
    let target = adjustment.lower() + (adjustment.upper() - adjustment.page_size()) * fraction;
    adjustment.set_value(target);
    let _ = worst_dispatch_until(Duration::from_secs(3), || {
        (map_value(page) - before).abs() > 0.5
    });
    flush_events();
}

/// Scroll the editor until `line` is drawn inside the marker strip (the map
/// scrolls with its view), through a mark so unvalidated lines settle first.
fn show_line_in_map(page: &LushtextEditorPage, line: i32) {
    let buffer = page.buffer();
    let iter = buffer.iter_at_line(line).expect("line");
    let mark = buffer.create_mark(None, &iter, true);
    let strip_height = f64::from(page.minimap_marker_strip_widget().expect("strip").height());
    let (shown, _) = worst_dispatch_until(Duration::from_secs(10), || {
        page.source_view()
            .scroll_to_mark(&mark, 0.0, true, 0.0, 0.5);
        let (top, bottom) = line_rows_in_strip(page, line);
        top >= 0.0 && bottom <= strip_height
    });
    buffer.delete_mark(&mark);
    assert!(shown, "line {line} is drawn in the strip");
    flush_events();
}

/// Open the search bar on `needle` and wait until its context has scanned for it.
///
/// The search entry hands its text to the context only after its search delay
/// (`search-changed`), and a context whose search text is still empty already
/// reads a count of 0, so the scan is waited on for `needle` itself: waiting
/// on the count alone let a test act on an empty search
/// (`minimap_markers::test_minimap_replace_all_of_many_matches_keeps_one_pending_refresh`
/// replaced nothing and was `FLAKY`).
fn wait_for_scan(page: &LushtextEditorPage, needle: &str) {
    page.show_search();
    page.search_bar().search_entry().set_text(needle);
    wait_until(Duration::from_secs(60), || {
        page.search_bar().search_context().is_some_and(|context| {
            context.settings().search_text().as_deref() == Some(needle)
                && context.occurrences_count() >= 0
        })
    });
}

/// `pairs` pairs of lines: a marked line (`needle`, a long tail when `long`)
/// then a plain one, so no two marked lines are adjacent.
fn alternating_document(pairs: i32, long: bool) -> String {
    let tail = "x".repeat(130);
    let mut text =
        String::with_capacity(usize::try_from(pairs).unwrap_or(0) * if long { 150 } else { 12 });
    for index in 0..pairs {
        text.push('n');
        text.push_str(&(index % 100).to_string());
        text.push_str(" needle");
        if long {
            text.push(' ');
            text.push_str(&tail);
        }
        text.push_str("\nz\n");
    }
    text
}

/// The strip rows `[top, bottom)` the map draws `line` on, as a fresh
/// projection through the map's own geometry.
fn line_rows_in_strip(page: &LushtextEditorPage, line: i32) -> (f64, f64) {
    let map = page.minimap_source_map_widget().expect("map");
    let strip = page.minimap_marker_strip_widget().expect("strip");
    let map_y = f64::from(map.compute_bounds(&strip).expect("map in strip").y());
    let iter = map.buffer().iter_at_line(line).expect("line");
    let (y, height) = map.line_yrange(&iter);
    let (_, top) = map.buffer_to_window_coords(gtk4::TextWindowType::Widget, 0, y);
    let (_, bottom) = map.buffer_to_window_coords(gtk4::TextWindowType::Widget, 0, y + height);
    (map_y + f64::from(top), map_y + f64::from(bottom))
}

/// Whether a drawn run covers a line drawn on `rows`. A line the map has not
/// laid out yet (or a hidden one) has zero height and belongs to the row group
/// above it (ledger A99), so it is matched against the row just above.
fn overlaps(
    bounds: &[lushtext_ui::ui::editor_page::MinimapMarkerBounds],
    rows: (f64, f64),
) -> bool {
    let rows = if rows.1 > rows.0 {
        rows
    } else {
        (rows.0 - 1.0, rows.0)
    };
    bounds
        .iter()
        .any(|bound| bound.top < rows.1 && rows.0 < bound.bottom)
}

/// Rows of the strip's **rendered** pixels (its cached render node, through
/// `GtkWidgetPaintable`) that have paint in the strip's rightmost column.
fn rendered_marker_rows(strip: &gtk4::DrawingArea) -> Vec<i32> {
    let width = strip.width();
    let height = strip.height();
    let paintable = gtk4::WidgetPaintable::new(Some(strip));
    let snapshot = gtk4::Snapshot::new();
    paintable.snapshot(&snapshot, f64::from(width), f64::from(height));
    let Some(node) = snapshot.to_node() else {
        return Vec::new();
    };
    let renderer = strip
        .native()
        .expect("native")
        .renderer()
        .expect("renderer");
    let bounds = gtk4::graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
    let texture = renderer.render_texture(&node, Some(&bounds));
    let stride = usize::try_from(texture.width()).unwrap_or(0) * 4;
    let mut bytes = vec![0u8; stride * usize::try_from(texture.height()).unwrap_or(0)];
    texture.download(&mut bytes, stride);
    let column = usize::try_from(texture.width() - 1).unwrap_or(0);
    (0..texture.height())
        .filter(|&row| {
            let offset = usize::try_from(row).unwrap_or(0) * stride + column * 4;
            bytes.get(offset + 3).copied().unwrap_or(0) > 0
        })
        .collect()
}

fn projected_rows(page: &LushtextEditorPage, kind: MinimapMarkerKind) -> Vec<i32> {
    let mut rows: Vec<i32> = page
        .minimap_marker_bounds(kind)
        .iter()
        .flat_map(|bound| {
            #[expect(clippy::cast_possible_truncation, reason = "whole-pixel runs")]
            {
                (bound.top as i32)..(bound.bottom as i32)
            }
        })
        .collect();
    rows.sort_unstable();
    rows.dedup();
    rows
}

/// 3.1: search matches past the former 2,048 cap are drawn at the end of the
/// document as they are at its top.
#[test]
fn test_minimap_search_markers_past_the_former_cap_are_drawn() {
    ensure_gtk_init();
    enable_minimap(false);
    let page = LushtextEditorPage::new();
    page.buffer().set_text(&alternating_document(DENSE, false));
    let window = present(&page, 800);
    wait_for_scan(&page, "needle");
    let last_needle_line = 2 * (DENSE - 1);
    show_line_in_map(&page, last_needle_line);
    wait_until(Duration::from_secs(5), || {
        page.minimap_marker_count(MinimapMarkerKind::Search) >= 10
    });
    let rows = line_rows_in_strip(&page, last_needle_line);
    assert!(
        overlaps(&page.minimap_marker_bounds(MinimapMarkerKind::Search), rows),
        "the last match, line {last_needle_line}, is drawn: {rows:?}"
    );
    window.destroy();
}

/// 3.2: an edit past the former 2,048-line cap is marked, and an edit whose
/// line number an earlier, shifted edit once had is marked too (`main`'s
/// line-number cache went stale when lines moved).
#[test]
fn test_minimap_modified_markers_past_the_former_cap_and_after_lines_shift() {
    ensure_gtk_init();
    enable_minimap(false);
    let page = LushtextEditorPage::new();
    let text: String = (0..6_000).map(|line| format!("line {line}\n")).collect();
    page.buffer().set_text(&text);
    page.buffer().set_modified(false);
    let window = present(&page, 800);
    let buffer = page.buffer();
    for line in (0..4_098).step_by(2) {
        let mut iter = buffer.iter_at_line(line).expect("line");
        buffer.insert(&mut iter, "m");
    }
    let mut iter = buffer.iter_at_line(5_900).expect("line 5900");
    buffer.insert(&mut iter, "late edit ");
    show_line_in_map(&page, 5_900);
    wait_until(Duration::from_secs(5), || {
        page.minimap_marker_count(MinimapMarkerKind::Modified) > 0
    });
    assert!(
        overlaps(
            &page.minimap_marker_bounds(MinimapMarkerKind::Modified),
            line_rows_in_strip(&page, 5_900)
        ),
        "the 2,050th edited line is marked"
    );

    // The stale line-number cache: edit line 10, push it down by ten lines,
    // then edit the new line 10.
    buffer.set_modified(false);
    show_line_in_map(&page, 0);
    let mut iter = buffer.iter_at_line(10).expect("line 10");
    buffer.insert(&mut iter, "first ");
    let mut iter = buffer.iter_at_line(0).expect("line 0");
    buffer.insert(&mut iter, &"\n".repeat(10));
    // Lines 0-10 are now modified (the inserted run); untag them by saving
    // the state, then re-create only the shifted edit at line 20.
    buffer.set_modified(false);
    let mut iter = buffer.iter_at_line(20).expect("line 20");
    buffer.insert(&mut iter, "shifted ");
    let mut iter = buffer.iter_at_line(10).expect("line 10");
    buffer.insert(&mut iter, "second ");
    wait_until(Duration::from_secs(3), || {
        page.minimap_marker_count(MinimapMarkerKind::Modified) >= 2
    });
    let bounds = page.minimap_marker_bounds(MinimapMarkerKind::Modified);
    assert!(
        overlaps(&bounds, line_rows_in_strip(&page, 10)),
        "line 10 is marked: {bounds:?}, line 10 at {:?}, line 20 at {:?}, map value {}",
        line_rows_in_strip(&page, 10),
        line_rows_in_strip(&page, 20),
        map_value(&page)
    );
    assert!(
        overlaps(&bounds, line_rows_in_strip(&page, 20)),
        "line 20 is marked"
    );
    window.destroy();
}

/// 3.3: long lines past the former cap are marked at the end of a document
/// with 65,536 of them (9.6 MB, inside the minimap's size tier).
#[test]
fn test_minimap_long_line_markers_past_the_former_cap_are_drawn() {
    ensure_gtk_init();
    enable_minimap(true);
    let page = LushtextEditorPage::new();
    page.buffer().set_text(&alternating_document(LONG, true));
    let window = present(&page, 800);
    wait_until(Duration::from_secs(60), || {
        page.minimap_evidence().marker_cache_owned
    });
    assert_eq!(
        page.minimap_evidence().long_line_warning_count,
        usize::try_from(LONG).expect("count")
    );
    show_line_in_map(&page, 2 * (LONG - 1));
    wait_until(Duration::from_secs(5), || {
        page.minimap_marker_count(MinimapMarkerKind::LongLine) >= 10
    });
    assert!(overlaps(
        &page.minimap_marker_bounds(MinimapMarkerKind::LongLine),
        line_rows_in_strip(&page, 2 * (LONG - 1))
    ));
    window.destroy();
}

/// 3.4: the strip's rendered pixels follow the map when it scrolls, matching
/// a fresh projection of the visible lines (ledger A101: an overlay sibling
/// is not redrawn unless it asks).
#[test]
fn test_minimap_rendered_markers_follow_the_map_when_it_scrolls() {
    ensure_gtk_init();
    enable_minimap(false);
    let page = LushtextEditorPage::new();
    let text: String = (0..3_000)
        .map(|line| {
            if line % 37 == 0 {
                format!("line {line} needle\n")
            } else {
                format!("line {line}\n")
            }
        })
        .collect();
    page.buffer().set_text(&text);
    page.buffer().set_modified(false);
    let window = present(&page, 800);
    wait_for_scan(&page, "needle");
    wait_until(Duration::from_secs(3), || {
        page.minimap_marker_count(MinimapMarkerKind::Search) > 0
    });
    let strip = page.minimap_marker_strip_widget().expect("strip");
    let mut previous_value = map_value(&page);
    for fraction in [0.3, 0.55, 0.8] {
        scroll_editor_to(&page, fraction);
        let value = map_value(&page);
        assert!(
            value > previous_value + 1.0,
            "the map scrolled: {previous_value} -> {value}"
        );
        previous_value = value;
        // Frames for the map's own scroll and any strip redraw it queued.
        let _ = worst_dispatch_until(Duration::from_millis(300), || false);
        let rendered = rendered_marker_rows(&strip);
        let projected = projected_rows(&page, MinimapMarkerKind::Search);
        assert!(
            !projected.is_empty(),
            "matches are in the band at {fraction}"
        );
        assert_eq!(
            rendered, projected,
            "rendered marker rows match a fresh projection after the map scrolled to {fraction}"
        );
    }
    window.destroy();
}

/// 3.5: a folded (zero-height) range holding a modified line is drawn on the
/// row group whose line range contains it.
#[test]
fn test_minimap_hidden_modified_line_marks_its_row_group() {
    ensure_gtk_init();
    enable_minimap(false);
    let page = LushtextEditorPage::new();
    let text: String = (0..60).map(|line| format!("line {line}\n")).collect();
    page.buffer().set_text(&text);
    page.buffer().set_modified(false);
    let window = present(&page, 800);
    let buffer = page.buffer();
    let mut iter = buffer.iter_at_line(25).expect("line 25");
    buffer.insert(&mut iter, "edited ");
    let hidden = buffer
        .create_tag(Some("test-fold"), &[("invisible", &true)])
        .expect("fold tag");
    let (start, end) = (
        buffer.iter_at_line(20).expect("line 20"),
        buffer.iter_at_line(31).expect("line 31"),
    );
    buffer.apply_tag(&hidden, &start, &end);
    wait_until(Duration::from_secs(3), || {
        page.minimap_marker_count(MinimapMarkerKind::Modified) > 0
    });
    let line_19 = line_rows_in_strip(&page, 19);
    let line_31 = line_rows_in_strip(&page, 31);
    let bounds = page.minimap_marker_bounds(MinimapMarkerKind::Modified);
    assert!(
        overlaps(&bounds, (line_19.0, line_31.0)),
        "the group showing lines 19-30 draws the modified lane: {bounds:?}, {line_19:?} {line_31:?}"
    );
    window.destroy();
}

fn modified_tag_names(page: &LushtextEditorPage) -> Vec<String> {
    let mut names = Vec::new();
    page.buffer().tag_table().foreach(|tag| {
        if let Some(name) = tag.name()
            && name.starts_with("lushtext-minimap-modified-")
        {
            names.push(name.to_string());
        }
    });
    names
}

/// 3.6: tracking leaves no trace: undo restores text only, saved bytes are the
/// buffer text, a paste into another tab carries no tag, a load is not
/// tracked, and a clean transition clears the markers in its own dispatch.
#[test]
fn test_minimap_modified_tracking_leaves_no_trace_in_the_document() {
    ensure_gtk_init();
    enable_minimap(false);
    let page = LushtextEditorPage::new();
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("tracked.txt");
    lushtext_services::filesystem::fixture::write_text(&path, "alpha\nbeta\ngamma\n");
    let window = present(&page, 800);
    page.set_file_path(&path);
    page.load_file_async(&path);
    wait_until(Duration::from_secs(5), || {
        page.load_state() == lushtext_ui::ui::editor_page::EditorLoadState::Loaded
    });
    flush_events();
    assert_eq!(
        page.minimap_marker_count(MinimapMarkerKind::Modified),
        0,
        "a load is not recorded as an edit"
    );

    let buffer = page.buffer();
    buffer.begin_user_action();
    let mut iter = buffer.iter_at_line(1).expect("line 1");
    buffer.insert(&mut iter, "X");
    buffer.end_user_action();
    wait_until(Duration::from_secs(3), || {
        page.minimap_marker_count(MinimapMarkerKind::Modified) > 0
    });
    buffer.undo();
    let (start, end) = buffer.bounds();
    assert_eq!(buffer.text(&start, &end, true), "alpha\nbeta\ngamma\n");
    assert!(
        !buffer.can_undo(),
        "the undo history held only the text edit"
    );

    let mut iter = buffer.iter_at_line(2).expect("line 2");
    buffer.insert(&mut iter, "Y");
    let done = std::rc::Rc::new(std::cell::Cell::new(false));
    let done_clone = done.clone();
    page.save_file_async(move |result| {
        result.expect("save");
        done_clone.set(true);
    });
    wait_until(Duration::from_secs(5), || done.get());
    let (start, end) = buffer.bounds();
    assert_eq!(
        lushtext_services::filesystem::fixture::read_text(&path),
        buffer.text(&start, &end, true).to_string(),
        "the saved bytes are exactly the buffer text"
    );
    assert_eq!(page.minimap_marker_count(MinimapMarkerKind::Modified), 0);

    // A paste into another tab is plain text: only that tab's own tag.
    let mut iter = buffer.iter_at_line(0).expect("line 0");
    buffer.insert(&mut iter, "tagged ");
    let other = LushtextEditorPage::new();
    let other_window = present(&other, 600);
    let clipboard = gtk4::prelude::WidgetExt::clipboard(&page);
    let (start, end) = buffer.bounds();
    buffer.select_range(&start, &end);
    buffer.copy_clipboard(&clipboard);
    other.buffer().paste_clipboard(&clipboard, None, true);
    wait_until(Duration::from_secs(5), || other.buffer().char_count() > 0);
    let other_tags = modified_tag_names(&other);
    assert!(
        other_tags.len() <= 1,
        "only the other tab's own tag: {other_tags:?}"
    );

    // The clean transition clears the markers in its own dispatch.
    wait_until(Duration::from_secs(3), || {
        page.minimap_marker_count(MinimapMarkerKind::Modified) > 0
    });
    buffer.set_modified(false);
    assert_eq!(
        page.minimap_marker_count(MinimapMarkerKind::Modified),
        0,
        "no main-loop turn between the clean transition and the cleared markers"
    );
    other_window.destroy();
    window.destroy();
}

/// 3.8: with a search active, an edit sends the occurrence count to -1 until
/// its rescan ends (ledger A100); a map scroll inside that window drops the
/// search lane, which returns within the rescan's idle cycle.
#[test]
fn test_minimap_search_lane_returns_after_an_edit_and_a_scroll() {
    ensure_gtk_init();
    enable_minimap(false);
    let page = LushtextEditorPage::new();
    let text: String = (0..2_000)
        .map(|line| {
            if line % 10 == 0 {
                format!("line {line} needle\n")
            } else {
                format!("line {line}\n")
            }
        })
        .collect();
    page.buffer().set_text(&text);
    let window = present(&page, 800);
    wait_for_scan(&page, "needle");
    wait_until(Duration::from_secs(3), || {
        page.minimap_marker_count(MinimapMarkerKind::Search) > 0
    });
    let buffer = page.buffer();
    let mut iter = buffer.iter_at_line(5).expect("line 5");
    buffer.insert(&mut iter, "typed");
    let adjustment = page.source_view().vadjustment().expect("adjustment");
    adjustment.set_value(adjustment.value() + 400.0);
    let start = Instant::now();
    let (returned, worst) = worst_dispatch_until(Duration::from_secs(2), || {
        page.minimap_marker_count(MinimapMarkerKind::Search) > 0
            && page
                .search_bar()
                .search_context()
                .is_some_and(|context| context.occurrences_count() >= 0)
    });
    println!(
        "bmm-evidence {{\"m\":\"search-after-edit\",\"returned_us\":{},\"worst_us\":{}}}",
        start.elapsed().as_micros(),
        worst.as_micros()
    );
    assert!(returned, "the search lane returns once the rescan ends");
    if timing_verdicts_enforced() {
        assert!(
            worst.as_micros() < u128::from(B_INTERACT_US.as_us()),
            "{worst:?}"
        );
    }
    window.destroy();
}

/// D5: an edit makes the search context report -1 until its rescan of the
/// edited region ends (A100). While the query and every draw input hold, the
/// strip keeps the completed scan's search runs instead of dropping the lane
/// for that window. The band here shows far more than
/// `MINIMAP_INTERIM_SEARCH_CHARS` characters, so the interim search of the
/// band's own text cannot stand in for them.
#[test]
fn test_minimap_search_lane_is_kept_while_an_edit_rescans() {
    ensure_gtk_init();
    enable_minimap(false);
    let page = LushtextEditorPage::new();
    let tail = "y".repeat(400);
    let text: String = (0..3_000)
        .map(|line| {
            if line % 10 == 0 {
                format!("{line} needle {tail}\n")
            } else {
                format!("{line} {tail}\n")
            }
        })
        .collect();
    page.buffer().set_text(&text);
    let window = present(&page, 800);
    wait_for_scan(&page, "needle");
    wait_until(Duration::from_secs(3), || {
        page.minimap_marker_count(MinimapMarkerKind::Search) > 0
    });
    let before = page.minimap_marker_bounds(MinimapMarkerKind::Search);
    let buffer = page.buffer();
    let mut iter = buffer.iter_at_line_offset(5, 3).expect("line 5");
    buffer.insert(&mut iter, "typed");
    assert!(
        page.search_bar()
            .search_context()
            .is_some_and(|context| context.occurrences_count() < 0),
        "the edit's rescan has not run yet"
    );
    assert_eq!(
        page.minimap_marker_bounds(MinimapMarkerKind::Search),
        before,
        "the scan's search runs are kept while the edit rescans"
    );
    wait_until(Duration::from_secs(3), || {
        page.search_bar()
            .search_context()
            .is_some_and(|context| context.occurrences_count() >= 0)
    });
    assert_eq!(
        page.minimap_marker_bounds(MinimapMarkerKind::Search),
        before
    );
    window.destroy();
}

/// D5's progressive fallback: while the search context's own scan of a
/// large document still runs behind the views' layout validation, the
/// markers of the lines the map shows come from a synchronous search of a
/// private copy of the band's own text (at most
/// `MINIMAP_INTERIM_SEARCH_CHARS` characters; `forward_async` was dropped,
/// ledger A102), long before the scan ends and without a long dispatch. A
/// 262,144-line document whose only match is on its last line, the map at
/// the end: `main` showed it after one 70-80 ms synchronous scan.
#[test]
fn test_minimap_search_markers_appear_before_the_scan_completes() {
    ensure_gtk_init();
    enable_minimap(false);
    let page = LushtextEditorPage::new();
    let mut text: String = (0..(1 << 18) - 1)
        .map(|line| format!("r{}\n", line % 1000))
        .collect();
    text.push_str("needle\n");
    page.buffer().set_text(&text);
    let window = present(&page, 800);
    let last = (1 << 18) - 1;
    show_line_in_map(&page, last);
    let _ = worst_dispatch_until(Duration::from_millis(500), || false);
    page.show_search();
    let start = Instant::now();
    page.search_bar().search_entry().set_text("needle");
    let (shown, worst) = worst_dispatch_until(Duration::from_secs(20), || {
        page.minimap_marker_count(MinimapMarkerKind::Search) > 0
    });
    let shown_us = start.elapsed().as_micros();
    let scanned = page
        .search_bar()
        .search_context()
        .is_some_and(|context| context.occurrences_count() >= 0);
    println!(
        "bmm-evidence {{\"m\":\"progressive\",\"shown_us\":{shown_us},\"scan_done_when_shown\":{scanned},\"worst_us\":{}}}",
        worst.as_micros()
    );
    assert!(shown, "the last line's match is drawn");
    assert!(overlaps(
        &page.minimap_marker_bounds(MinimapMarkerKind::Search),
        line_rows_in_strip(&page, last)
    ));
    if timing_verdicts_enforced() {
        assert!(
            worst.as_micros() < u128::from(B_INTERACT_US.as_us()),
            "{worst:?}"
        );
    }
    window.destroy();
}

/// An in-tab Replace All of 70,000 matches emits 70,000 deletions and
/// insertions in one dispatch, each re-arming the minimap refresh. The refresh
/// debounce kept one GLib source and one weak reference to the editor per
/// arm until its deadline, past GLib's per-object limit, which logged
/// `GLib-GObject-CRITICAL: Too many GWeakRef registered` (pre-existing on
/// `main`, found by this change's 131,072-match measurement). The widget lane
/// fails on that CRITICAL; the markers still settle.
#[test]
fn test_minimap_replace_all_of_many_matches_keeps_one_pending_refresh() {
    ensure_gtk_init();
    enable_minimap(false);
    let page = LushtextEditorPage::new();
    page.buffer().set_text(&"needle\n".repeat(70_000));
    page.buffer().set_modified(false);
    let window = present(&page, 800);
    wait_for_scan(&page, "needle");
    page.search_bar().set_replace_mode(true);
    page.search_bar().replace_entry().set_text("pin");
    page.search_bar().replace_all();
    wait_until(Duration::from_secs(10), || {
        page.minimap_marker_count(MinimapMarkerKind::Modified) > 0
            && page.minimap_marker_count(MinimapMarkerKind::Search) == 0
            && !page.minimap_evidence().work_pending
    });
    window.destroy();
}

/// 3.9: retiring tags queue: two saves while the first still retires retire
/// both and remove them from the table, the current tag is untouched, edits
/// between slices do not disturb the cursor, and dispose cancels the slices.
#[test]
fn test_minimap_modified_tag_retirement_queues_and_cancels() {
    ensure_gtk_init();
    enable_minimap(false);
    let page = LushtextEditorPage::new();
    let text: String = (0..40_000).map(|line| format!("l{line}\n")).collect();
    page.buffer().set_text(&text);
    page.buffer().set_modified(false);
    let window = present(&page, 800);
    wait_until(Duration::from_secs(5), || {
        page.minimap_evidence().retiring_modified_tags == 0
    });
    let buffer = page.buffer();
    for line in (0..40_000).step_by(2) {
        let mut iter = buffer.iter_at_line(line).expect("line");
        buffer.insert(&mut iter, "e");
    }
    let slices_before = page.minimap_evidence().retirement_slices;
    buffer.set_modified(false);
    let mut iter = buffer.iter_at_line(3).expect("line 3");
    buffer.insert(&mut iter, "again");
    buffer.set_modified(false);
    assert_eq!(page.minimap_evidence().retiring_modified_tags, 2);
    // One slice, then an edit above the cursor, then the rest.
    let _ = worst_dispatch_until(Duration::from_secs(2), || {
        page.minimap_evidence().retirement_slices > slices_before
    });
    let mut iter = buffer.start_iter();
    buffer.insert(&mut iter, "new first line\n");
    let current_line = 0;
    show_line_in_map(&page, current_line);
    wait_until(Duration::from_secs(10), || {
        page.minimap_evidence().retiring_modified_tags == 0
    });
    let evidence = page.minimap_evidence();
    assert!(
        evidence.retirement_slices >= slices_before + 3,
        "{evidence:?}"
    );
    assert!(!evidence.retirement_armed);
    assert_eq!(
        modified_tag_names(&page).len(),
        1,
        "both retired tags left the table; only the current one remains"
    );
    wait_until(Duration::from_secs(3), || {
        page.minimap_marker_count(MinimapMarkerKind::Modified) > 0
    });
    assert!(overlaps(
        &page.minimap_marker_bounds(MinimapMarkerKind::Modified),
        line_rows_in_strip(&page, current_line)
    ));

    // Dispose mid-retirement cancels the slices.
    for line in (0..40_000).step_by(2) {
        let mut iter = buffer.iter_at_line(line).expect("line");
        buffer.insert(&mut iter, "f");
    }
    buffer.set_modified(false);
    assert!(page.minimap_evidence().retirement_armed);
    window.destroy();
    flush_events();
    let evidence = page.minimap_evidence();
    assert!(
        !evidence.retirement_armed,
        "dispose removed the slice source"
    );
    assert_eq!(evidence.retiring_modified_tags, 0);
}

/// 3.7: the minimap's own marker work (bins, refresh, retirement slices) fits
/// `B_INTERACT_US`, and the frames that show it `B_SETTLE_US`, at 131,072
/// search matches and modified runs, in strips of 713 and 1,425 rows. The
/// optimized widget build enforces them at 131,072; the debug suite runs the
/// same flow at 2,048 markers and prints the figures, because its 131,072
/// separate edits alone take minutes unoptimized.
#[test]
fn test_minimap_marker_work_fits_the_budgets_at_131072_markers() {
    ensure_gtk_init();
    enable_minimap(false);
    let pairs = if timing_verdicts_enforced() {
        DENSE
    } else {
        1 << 11
    };
    for height in [800, 1_600] {
        let page = LushtextEditorPage::new();
        page.buffer().set_text(&alternating_document(pairs, false));
        page.buffer().set_modified(false);
        let window = present(&page, height);
        // Edits before the search: with every match highlighted,
        // GtkSourceView's search context updates on each edit.
        let buffer = page.buffer();
        for line in (0..2 * pairs).step_by(2) {
            let mut iter = buffer.iter_at_line(line).expect("line");
            buffer.insert(&mut iter, "m");
        }
        let (_, refresh_worst) = worst_dispatch_until(Duration::from_secs(3), || {
            !page.minimap_evidence().work_pending
        });
        wait_for_scan(&page, "needle");
        let mut bins_worst = Duration::ZERO;
        let mut frame_worst = Duration::ZERO;
        for step in 0..=20 {
            scroll_editor_to(&page, f64::from(step) / 20.0);
            let start = Instant::now();
            for kind in KINDS {
                let _ = page.minimap_marker_bounds(kind);
            }
            bins_worst = bins_worst.max(start.elapsed());
            let (_, frame) = worst_dispatch_until(Duration::from_millis(120), || false);
            frame_worst = frame_worst.max(frame);
        }
        let evidence = page.minimap_evidence();
        assert!(
            evidence.search_queries <= evidence.row_groups + 1,
            "{evidence:?}"
        );
        assert!(
            evidence.modified_queries <= evidence.row_groups + 1,
            "{evidence:?}"
        );
        assert!(page.minimap_marker_count(MinimapMarkerKind::Search) > 0);
        assert!(page.minimap_marker_count(MinimapMarkerKind::Modified) > 0);
        let save_start = Instant::now();
        buffer.set_modified(false);
        let save_us = save_start.elapsed();
        assert_eq!(page.minimap_marker_count(MinimapMarkerKind::Modified), 0);
        let (_, retire_worst) = worst_dispatch_until(Duration::from_secs(10), || {
            page.minimap_evidence().retiring_modified_tags == 0
        });
        let slice_worst_us = page.minimap_evidence().retirement_slice_worst_us;
        println!(
            "bmm-evidence {{\"m\":\"budget\",\"pairs\":{pairs},\"rows\":{},\"groups\":{},\"refresh_worst_us\":{},\"bins_worst_us\":{},\"scroll_frame_worst_us\":{},\"save_us\":{},\"retire_worst_us\":{},\"slice_worst_us\":{slice_worst_us},\"retire_slices\":{}}}",
            evidence.binned_rows,
            evidence.row_groups,
            refresh_worst.as_micros(),
            bins_worst.as_micros(),
            frame_worst.as_micros(),
            save_us.as_micros(),
            retire_worst.as_micros(),
            page.minimap_evidence().retirement_slices,
        );
        if timing_verdicts_enforced() {
            let interact = u128::from(B_INTERACT_US.as_us());
            assert!(bins_worst.as_micros() < interact, "bins {bins_worst:?}");
            assert!(save_us.as_micros() < interact, "save {save_us:?}");
            // A slice's own work is the minimap's; the window it runs in also
            // holds the frames that show the cleared strip (`B_SETTLE_US`).
            assert!(
                u128::from(slice_worst_us) < interact,
                "slice {slice_worst_us} µs"
            );
            assert!(
                retire_worst.as_micros() < u128::from(B_SETTLE_US.as_us()),
                "retirement {retire_worst:?}"
            );
            assert!(
                frame_worst.as_micros() < u128::from(B_SETTLE_US.as_us()),
                "frame {frame_worst:?}"
            );
        }
        window.destroy();
        flush_events();
    }
}

struct MinimapZoomGuard {
    show_minimap: bool,
    zoom_level: u32,
    use_system_font: bool,
    custom_font: String,
    gtk_xft_dpi: Option<i32>,
}

impl MinimapZoomGuard {
    fn capture() -> Self {
        let settings = lushtext_ui::ui::settings_writes::shared();
        let gtk_xft_dpi = gtk4::gdk::Display::default()
            .map(|display| gtk4::Settings::for_display(&display).gtk_xft_dpi());
        Self {
            show_minimap: settings.boolean(keys::SHOW_MINIMAP),
            zoom_level: settings.uint(keys::ZOOM_LEVEL),
            use_system_font: settings.boolean(keys::USE_SYSTEM_FONT),
            custom_font: settings.string(keys::CUSTOM_FONT).to_string(),
            gtk_xft_dpi,
        }
    }
}

impl Drop for MinimapZoomGuard {
    fn drop(&mut self) {
        if let Some(dpi) = self.gtk_xft_dpi
            && let Some(display) = gtk4::gdk::Display::default()
        {
            gtk4::Settings::for_display(&display).set_gtk_xft_dpi(dpi);
        }
        lushtext_ui::ui::settings_writes::set_boolean(keys::USE_SYSTEM_FONT, self.use_system_font);
        lushtext_ui::ui::settings_writes::set_string(keys::CUSTOM_FONT, &self.custom_font);
        lushtext_ui::ui::settings_writes::set_uint(keys::ZOOM_LEVEL, self.zoom_level);
        lushtext_ui::ui::settings_writes::set_boolean(keys::SHOW_MINIMAP, self.show_minimap);
        flush_events();
    }
}

#[test]
fn test_minimap_width_stays_capped_across_zoom_and_custom_font() {
    ensure_gtk_init();
    let _app = test_application();
    let _guard = MinimapZoomGuard::capture();

    lushtext_ui::ui::settings_writes::set_boolean(keys::SHOW_MINIMAP, true);
    lushtext_ui::ui::settings_writes::set_boolean(keys::USE_SYSTEM_FONT, true);
    lushtext_ui::ui::settings_writes::set_uint(keys::ZOOM_LEVEL, 100);
    let page = LushtextEditorPage::new();
    let body: String = (0..400)
        .map(|i| format!("line {i:03}: {}", "W".repeat(120)))
        .collect::<Vec<_>>()
        .join("\n");
    page.buffer().set_text(&body);
    let window = present(&page, 600);
    wait_for_painted_frame(&window);
    let baseline_w = page
        .minimap_source_map_widget()
        .expect("source map")
        .width();
    assert!(
        baseline_w > 0 && baseline_w <= 160,
        "baseline minimap width {baseline_w} outside 1..=160"
    );

    for zoom in [50, 110, 160, 260, 400] {
        lushtext_ui::ui::settings_writes::set_uint(keys::ZOOM_LEVEL, zoom);
        wait_until(Duration::from_secs(3), || {
            !lushtext_ui::ui::font_zoom::swap_pending()
        });
        wait_for_painted_frame(&window);
        let map = page.minimap_source_map_widget().expect("source map");
        let w = map.width();
        assert_eq!(
            w, baseline_w,
            "minimap width {w} drifted from baseline {baseline_w} under zoom {zoom}%"
        );
        assert!(
            w > 0 && w <= 160,
            "minimap width {w} must stay capped at <= 160 under zoom {zoom}%"
        );
        assert!(!lushtext_ui::ui::font_zoom::is_monospace_managed(&map));
        assert!(
            map.css_classes().iter().all(
                |c| !c.starts_with("lushtext-font-") && !c.starts_with("lushtext-chrome-font-")
            )
        );
    }

    lushtext_ui::ui::settings_writes::set_boolean(keys::USE_SYSTEM_FONT, false);
    lushtext_ui::ui::settings_writes::set_string(keys::CUSTOM_FONT, "Monospace 20");
    wait_until(Duration::from_secs(3), || {
        !lushtext_ui::ui::font_zoom::swap_pending()
    });
    wait_for_painted_frame(&window);
    let map = page.minimap_source_map_widget().expect("source map");
    let w = map.width();
    assert_eq!(
        w, baseline_w,
        "minimap width {w} drifted from baseline {baseline_w} under Monospace 20 @ 400%"
    );
    assert!(
        w > 0 && w <= 160,
        "minimap width {w} must stay capped at <= 160 under Monospace 20 @ 400%"
    );

    window.destroy();
    flush_events();

    let display = gtk4::gdk::Display::default().expect("display");
    let gtk_settings = gtk4::Settings::for_display(&display);
    gtk_settings.set_gtk_xft_dpi(96 * 1024 * 3 / 2);
    let page_dpi = LushtextEditorPage::new();
    page_dpi.buffer().set_text(&body);
    let window_dpi = present(&page_dpi, 600);
    wait_for_painted_frame(&window_dpi);
    let dpi_baseline_w = page_dpi
        .minimap_source_map_widget()
        .expect("source map")
        .width();
    assert_eq!(
        dpi_baseline_w, baseline_w,
        "minimap width {dpi_baseline_w} differed from 1x baseline {baseline_w} under 1.5x text scale"
    );
    assert!(
        dpi_baseline_w > 0 && dpi_baseline_w <= 160,
        "minimap width {dpi_baseline_w} exceeded 160 under 1.5x text scale"
    );
    lushtext_ui::ui::settings_writes::set_uint(keys::ZOOM_LEVEL, 100);
    wait_until(Duration::from_secs(3), || {
        !lushtext_ui::ui::font_zoom::swap_pending()
    });
    wait_for_painted_frame(&window_dpi);
    let dpi_100_w = page_dpi
        .minimap_source_map_widget()
        .expect("source map")
        .width();
    assert_eq!(
        dpi_100_w, baseline_w,
        "minimap width {dpi_100_w} drifted under 1.5x text scale across zoom"
    );

    window_dpi.destroy();
}

#[test]
fn test_minimap_resyncs_geometry_after_zoom_steps() {
    ensure_gtk_init();
    let window = crate::common::test_window();
    let _guard = MinimapZoomGuard::capture();

    lushtext_ui::ui::settings_writes::set_boolean(keys::SHOW_MINIMAP, true);
    lushtext_ui::ui::settings_writes::set_uint(keys::ZOOM_LEVEL, 100);
    let dir = tempfile::tempdir().expect("tempdir");
    let active_path = dir.path().join("active.txt");
    let bg_path = dir.path().join("detached-background.txt");
    let body: String = (0..500)
        .map(|i| format!("line {i:03}: {}", "abc ".repeat(24)))
        .collect::<Vec<_>>()
        .join("\n");
    crate::common::fixture::write_text(&active_path, &body);
    crate::common::fixture::write_text(&bg_path, &body);
    window.set_default_size(1100, 760);
    crate::common::present_window(&window);
    // Open the background tab first, then open the active document so tab 0
    // remains unmapped/detached while tab 1 becomes the active selected tab.
    window.open_document(&bg_path);
    window.open_document(&active_path);
    let bg_editor = window
        .imp()
        .tab_view
        .nth_page(0)
        .child()
        .downcast::<LushtextEditorPage>()
        .expect("background editor page");
    let editor = crate::common::active_editor(&window);
    wait_until(Duration::from_secs(10), || {
        matches!(
            editor.load_state(),
            lushtext_ui::ui::editor_page::EditorLoadState::Loaded
        ) && matches!(
            bg_editor.load_state(),
            lushtext_ui::ui::editor_page::EditorLoadState::Loaded
        )
    });
    wait_for_painted_frame(&window);
    assert!(
        !bg_editor.view_shows_document(),
        "background tab must remain detached before any switch"
    );

    wait_until(Duration::from_secs(5), || {
        editor.is_mapped()
            && editor.source_view().is_mapped()
            && editor
                .minimap_source_map_widget()
                .is_some_and(|m| m.width() > 0)
            && !editor.minimap_evidence().work_pending
    });

    if let Some(vadj) = editor.source_view().vadjustment() {
        let mid = ((vadj.upper() - vadj.page_size()).max(0.0)) * 0.5;
        vadj.set_value(mid);
        wait_for_painted_frame(&window);
    }

    let before_evidence = editor.minimap_evidence();
    assert!(before_evidence.viewport_bounds.is_some());
    assert!(before_evidence.source_map_bounds_in_shell.is_some());

    for zoom in [115, 200, 100] {
        lushtext_ui::ui::settings_writes::set_uint(keys::ZOOM_LEVEL, zoom);
        wait_until(Duration::from_secs(3), || {
            !lushtext_ui::ui::font_zoom::swap_pending()
        });
        wait_for_painted_frame(&window);
        wait_until(Duration::from_secs(3), || {
            !editor.minimap_evidence().work_pending
        });
        let map = editor.minimap_source_map_widget().expect("source map");
        let w = map.width();
        assert!(
            w > 0 && w <= 160,
            "minimap width {w} exceeded cap 160 after zoom {zoom}%"
        );
        let ev = editor.minimap_evidence();
        let vp = ev.viewport_bounds.expect("viewport bounds");
        let sm = ev.source_map_bounds_in_shell.expect("source map bounds");
        assert!(vp.y >= 0.0 && vp.y + vp.height <= sm.height + 1.0);
        assert!(vp.x + vp.width <= sm.width + 16.0);
        assert!(
            !bg_editor.view_shows_document(),
            "detached background tab must stay unmaterialized during zoom {zoom}%"
        );
        assert_ne!(
            bg_editor.source_view().buffer(),
            bg_editor.buffer(),
            "detached background tab must keep placeholder buffer during zoom {zoom}%"
        );
        assert!(
            !bg_editor.source_view().is_mapped(),
            "detached background tab source_view must remain unmapped during zoom {zoom}%"
        );
    }

    // Verify EOF bottom-margin synchronization (A106) across zoom steps.
    if let Some(vadj) = editor.source_view().vadjustment() {
        let eof = (vadj.upper() - vadj.page_size()).max(0.0);
        vadj.set_value(eof);
        wait_for_painted_frame(&window);
    }
    for zoom in [150, 80] {
        lushtext_ui::ui::settings_writes::set_uint(keys::ZOOM_LEVEL, zoom);
        wait_until(Duration::from_secs(3), || {
            !lushtext_ui::ui::font_zoom::swap_pending()
        });
        wait_for_painted_frame(&window);
        wait_until(Duration::from_secs(3), || {
            !editor.minimap_evidence().work_pending
        });
        let map = editor.minimap_source_map_widget().expect("source map");
        assert!(
            map.bottom_margin() > 0,
            "source_map bottom_margin must stay synchronized near EOF under zoom {zoom}% (got {})",
            map.bottom_margin()
        );
        let ev = editor.minimap_evidence();
        let vp = ev.viewport_bounds.expect("eof viewport bounds");
        let sm = ev
            .source_map_bounds_in_shell
            .expect("eof source map bounds");
        assert!(vp.y >= 0.0 && vp.y + vp.height <= sm.height + 1.0);
    }

    window.destroy();
}

#[test]
fn test_minimap_viewport_indicator_overlay_z_order_targetability_and_dispose() {
    ensure_gtk_init();
    let window = crate::common::test_window();
    let _guard = MinimapZoomGuard::capture();

    lushtext_ui::ui::settings_writes::set_boolean(keys::SHOW_MINIMAP, true);
    lushtext_ui::ui::settings_writes::set_uint(keys::ZOOM_LEVEL, 100);
    let dir = tempfile::tempdir().expect("tempdir");
    let doc_path = dir.path().join("viewport-z-order.txt");
    let body: String = (0..300)
        .map(|i| format!("line {i:03}: {}", "abcd ".repeat(16)))
        .collect::<Vec<_>>()
        .join("\n");
    crate::common::fixture::write_text(&doc_path, &body);
    window.set_default_size(1100, 760);
    crate::common::present_window(&window);
    window.open_document(&doc_path);
    let editor = crate::common::active_editor(&window);
    wait_until(Duration::from_secs(10), || {
        matches!(
            editor.load_state(),
            lushtext_ui::ui::editor_page::EditorLoadState::Loaded
        )
    });
    wait_for_painted_frame(&window);
    wait_until(Duration::from_secs(5), || {
        !editor.minimap_evidence().work_pending
    });

    let indicator = editor
        .minimap_viewport_indicator_widget()
        .expect("viewport indicator widget");
    let strip = editor
        .minimap_marker_strip_widget()
        .expect("marker strip widget");
    let source_map = editor
        .minimap_source_map_widget()
        .expect("source map widget");
    assert!(
        !indicator.can_target(),
        "indicator must not intercept pointer events"
    );
    assert!(!indicator.can_focus(), "indicator must stay non-focusable");

    let overlay = editor.imp().minimap_overlay.get();
    let children: Vec<gtk4::Widget> =
        std::iter::successors(overlay.first_child(), gtk4::Widget::next_sibling).collect();
    let pos_of = |target: &gtk4::Widget| children.iter().position(|w| w == target);
    let map_idx = pos_of(source_map.upcast_ref()).expect("source_map child in overlay");
    let indicator_idx = pos_of(indicator.upcast_ref()).expect("indicator overlay in overlay");
    let strip_idx = pos_of(strip.upcast_ref()).expect("strip overlay in overlay");
    assert!(
        map_idx < indicator_idx && indicator_idx < strip_idx,
        "z-order must place indicator between source_map/render_hold ({map_idx}) and marker_strip ({strip_idx}), got {indicator_idx}"
    );
    if let Some(cover) = editor
        .imp()
        .minimap
        .render_hold
        .borrow()
        .as_ref()
        .map(|hold| hold.cover().clone())
        && let Some(cover_idx) = pos_of(cover.upcast_ref())
    {
        assert!(
            cover_idx < indicator_idx && indicator_idx < strip_idx,
            "indicator ({indicator_idx}) must sit above RenderHoldOverlay::cover ({cover_idx}) and below marker_strip ({strip_idx})"
        );
    }

    let ticks_before_scroll = editor.minimap_evidence().viewport_indicator_ticks;
    if let Some(vadj) = editor.source_view().vadjustment() {
        let mid = ((vadj.upper() - vadj.page_size()).max(0.0)) * 0.5;
        vadj.set_value(mid);
        wait_for_painted_frame(&window);
    }
    let after_scroll = editor.minimap_evidence();
    assert!(
        !after_scroll.viewport_indicator_animating,
        "direct scroll must snap 1:1 without starting an animation tick"
    );
    assert_eq!(
        after_scroll.viewport_indicator_ticks, ticks_before_scroll,
        "direct scroll must not run frame ticks"
    );
    let band = after_scroll
        .viewport_indicator_band_px
        .expect("viewport indicator band px");
    let target = after_scroll
        .viewport_indicator_target_px
        .expect("viewport indicator target px");
    assert_eq!(band, target);
    assert!(after_scroll.viewport_indicator_bounds.is_some());

    // Hit-test across the non-targetable viewport indicator reaches `source_map`.
    let overlay_rect = overlay
        .compute_bounds(&window)
        .expect("overlay bounds in window");
    let picked = window
        .pick(
            f64::from(overlay_rect.x()) + f64::from(overlay_rect.width()) * 0.5,
            f64::from(overlay_rect.y()) + f64::from(band.top) + f64::from(band.height) * 0.5,
            gtk4::PickFlags::DEFAULT,
        )
        .expect("window.pick over minimap viewport indicator");
    assert_ne!(picked, *indicator.upcast_ref::<gtk4::Widget>());
    assert!(
        picked == *source_map.upcast_ref::<gtk4::Widget>() || picked.is_ancestor(&source_map),
        "pointer pick through indicator must hit source_map, got {picked:?}"
    );

    // Mid-animation A112 layout adjustment (`configure` emitting `changed` + `value-changed`)
    // keeps `viewport_indicator_animating` intact, whereas a direct scroll snaps immediately.
    if let Some(display) = gtk4::gdk::Display::default() {
        gtk4::Settings::for_display(&display).set_gtk_enable_animations(true);
    }
    crate::common::activate_action(&window, "zoom-in");
    wait_until(Duration::from_secs(3), || {
        editor.minimap_evidence().viewport_indicator_animating
    });
    if let Some(vadj) = editor.source_view().vadjustment() {
        let cur = vadj.value();
        vadj.configure(
            cur,
            vadj.lower(),
            vadj.upper() + 64.0,
            vadj.step_increment(),
            vadj.page_increment(),
            vadj.page_size(),
        );
        vadj.emit_by_name::<()>("value-changed", &[]);
        assert!(
            editor.minimap_evidence().viewport_indicator_animating,
            "A112 bounds-driven value-changed must emit LayoutSync without cancelling active animation"
        );
        let next = (cur + 40.0).min((vadj.upper() - vadj.page_size()).max(0.0));
        vadj.set_value(next);
        let ev = editor.minimap_evidence();
        assert!(
            !ev.viewport_indicator_animating,
            "direct user scroll during animation must snap 1:1 immediately; cur={cur} next={next} val={} upper={} page={} restyle={} ev={ev:?}",
            vadj.value(),
            vadj.upper(),
            vadj.page_size(),
            editor.load_evidence().restyle.pending,
        );
    }
    wait_until(Duration::from_secs(5), || {
        !editor.minimap_evidence().work_pending
    });

    // Side-effect-free read and clean teardown without warnings.
    let ev_a = editor.minimap_evidence();
    let ev_b = editor.minimap_evidence();
    assert_eq!(ev_a, ev_b);
    drop(children);
    drop(indicator);
    drop(strip);
    drop(source_map);
    drop(overlay);
    window.destroy();
    flush_events();
}

#[test]
fn test_minimap_viewport_indicator_reflow_hold_and_focus_mode_cleanup() {
    ensure_gtk_init();
    let window = crate::common::test_window();
    let _guard = MinimapZoomGuard::capture();

    lushtext_ui::ui::settings_writes::set_boolean(keys::SHOW_MINIMAP, true);
    lushtext_ui::ui::settings_writes::set_uint(keys::ZOOM_LEVEL, 100);
    let dir = tempfile::tempdir().expect("tempdir");
    let doc_path = dir.path().join("hold-release.txt");
    let body: String = (0..400)
        .map(|i| format!("line {i:03}: {}", "xyz ".repeat(30)))
        .collect::<Vec<_>>()
        .join("\n");
    crate::common::fixture::write_text(&doc_path, &body);
    window.set_default_size(1100, 760);
    crate::common::present_window(&window);
    window.open_document(&doc_path);
    let editor = crate::common::active_editor(&window);
    wait_until(Duration::from_secs(10), || {
        matches!(
            editor.load_state(),
            lushtext_ui::ui::editor_page::EditorLoadState::Loaded
        )
    });
    wait_for_painted_frame(&window);
    wait_until(Duration::from_secs(5), || {
        !editor.minimap_evidence().work_pending
    });

    // Sidebar width-reflow freeze holds the indicator while frozen and releases cleanly.
    crate::common::activate_action(&window, "toggle-sidebar");
    flush_events();
    wait_until(Duration::from_secs(5), || {
        let ev = editor.minimap_evidence();
        !ev.work_pending && !ev.viewport_indicator_held
    });
    assert!(
        editor
            .minimap_evidence()
            .viewport_indicator_bounds
            .is_some(),
        "released indicator must keep valid bounds"
    );

    // Dense buffer holds the indicator while paced `restyle_everywhere` runs and releases on settle.
    let dense_path = dir.path().join("dense-restyle.txt");
    let dense_body: String = (0..2_200)
        .map(|i| format!("line {i:04}: {}", "restyle ".repeat(24)))
        .collect::<Vec<_>>()
        .join("\n");
    crate::common::fixture::write_text(&dense_path, &dense_body);
    window.open_document(&dense_path);
    let dense_editor = crate::common::active_editor(&window);
    wait_until(Duration::from_secs(10), || {
        matches!(
            dense_editor.load_state(),
            lushtext_ui::ui::editor_page::EditorLoadState::Loaded
        ) && !dense_editor.load_evidence().restyle.pending
            && !dense_editor.minimap_evidence().work_pending
    });
    wait_for_painted_frame(&window);
    lushtext_ui::ui::settings_writes::set_uint(keys::ZOOM_LEVEL, 130);
    let mut saw_held = false;
    wait_until(Duration::from_secs(8), || {
        let ev = dense_editor.minimap_evidence();
        if dense_editor.load_evidence().restyle.pending && ev.viewport_indicator_held {
            saw_held = true;
        }
        !ev.work_pending
            && !ev.viewport_indicator_held
            && !dense_editor.load_evidence().restyle.pending
    });
    assert!(
        saw_held || dense_editor.load_evidence().restyle.restyles > 0,
        "dense restyle must exercise paced restyle hold/release"
    );

    // Toggling `SHOW_MINIMAP = false` or Focus Mode hides the minimap and clears zoom_settle / ticks.
    lushtext_ui::ui::settings_writes::set_uint(keys::ZOOM_LEVEL, 150);
    lushtext_ui::ui::settings_writes::set_boolean(keys::SHOW_MINIMAP, false);
    wait_until(Duration::from_secs(3), || {
        let ev = dense_editor.minimap_evidence();
        !ev.zoom_settle_pending && !ev.viewport_indicator_animating && !ev.work_pending
    });

    lushtext_ui::ui::settings_writes::set_boolean(keys::SHOW_MINIMAP, true);
    flush_events();
    lushtext_ui::ui::settings_writes::set_uint(keys::ZOOM_LEVEL, 160);
    crate::common::activate_action(&window, "toggle-focus-mode");
    flush_events();
    let hidden_ev = dense_editor.minimap_evidence();
    assert!(!hidden_ev.zoom_settle_pending);
    assert!(!hidden_ev.viewport_indicator_animating);
    wait_until(Duration::from_secs(3), || {
        !dense_editor.minimap_evidence().work_pending
    });

    crate::common::activate_action(&window, "toggle-focus-mode");
    drop(_guard);
    flush_events();
    window.destroy();
    flush_events();
}
