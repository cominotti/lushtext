// SPDX-License-Identifier: GPL-3.0-or-later

//! Headless adoption checks for GTK Lush crates consumed outside LushText.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use crate::common::{
    LogCapture, RowPlacement, RowStillnessProbe, assert_reveal_then_rest,
    assert_rows_still_across_selection, ensure_gtk_init, first_label, flush_after_delay,
    flush_events, force_layout, mapped_list_rows, mapped_row_with_label, numbered_label_list,
    observed_between_dispatches, pin_scroller_height, placement_relative_to, present_window,
    row_straddling_bottom, sample_placements, test_application, wait_until, wait_until_or_false,
};
use gtk_lush_tasks::{FreshnessToken, spawn_blocking_then};
use gtk_lush_viewport::{ViewportAxis, ViewportObserver};
use gtk_lush_widgets::{ClipBin, RenderHoldCapture, RenderHoldOverlay, ViewportSliceBin};
use gtk4::prelude::*;

#[test]
fn test_adoption_render_hold_captures_mapped_overlay() {
    ensure_gtk_init();
    let app = test_application();
    let overlay = gtk4::Overlay::new();
    overlay.set_size_request(320, 160);

    let live_child = gtk4::Label::new(Some("render hold mapped adoption surface"));
    live_child.set_hexpand(true);
    live_child.set_vexpand(true);
    live_child.add_css_class("title-2");
    overlay.set_child(Some(&live_child));

    let hold = RenderHoldOverlay::new(&overlay, &live_child);
    let window = libadwaita::ApplicationWindow::builder()
        .application(&app)
        .default_width(420)
        .default_height(240)
        .content(&overlay)
        .build();

    present_window(&window);
    wait_until(Duration::from_secs(2), || {
        overlay.is_mapped()
            && live_child.is_mapped()
            && overlay.width() > 0
            && overlay.height() > 0
            && live_child.width() > 0
            && live_child.height() > 0
    });

    assert_eq!(hold.capture(), RenderHoldCapture::Captured);
    assert!(hold.is_active());
    assert!(hold.cover_is_visible());
    assert!(!hold.cover_can_target());
    assert_eq!(live_child.opacity(), 0.0);

    hold.warm_live_child();
    assert!(hold.is_warmed());
    assert_eq!(live_child.opacity(), 1.0);

    hold.clear();
    assert!(!hold.is_active());
    assert!(!hold.cover_is_visible());
}

#[test]
fn test_adoption_clipbin_constrains_wide_child_without_root_horizontal_scrollbar() {
    ensure_gtk_init();
    let app = test_application();

    let label = gtk4::Label::new(Some(
        "a deliberately wide adoption label that must yield to constrained chrome",
    ));
    label.set_hexpand(true);
    label.set_xalign(0.0);
    label.set_ellipsize(gtk4::pango::EllipsizeMode::End);

    let clip_bin = ClipBin::with_child(&label);
    let scroller = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .vscrollbar_policy(gtk4::PolicyType::Never)
        .propagate_natural_width(false)
        .min_content_width(180)
        .child(&clip_bin)
        .build();
    let window = libadwaita::ApplicationWindow::builder()
        .application(&app)
        .default_width(220)
        .default_height(120)
        .content(&scroller)
        .build();

    present_window(&window);
    wait_until(Duration::from_secs(2), || {
        clip_bin.is_mapped() && clip_bin.width() > 0 && label.is_mapped()
    });

    assert_eq!(scroller.hscrollbar_policy(), gtk4::PolicyType::Never);
    assert!(clip_bin.width() <= scroller.width());
    assert!(clip_bin.child().is_some());
}

#[test]
fn test_adoption_viewport_observer_watches_real_scrollable_adjustments() {
    ensure_gtk_init();
    let app = test_application();

    let text_view = gtk4::TextView::new();
    text_view.set_monospace(true);
    text_view.set_wrap_mode(gtk4::WrapMode::None);
    text_view.buffer().set_text(&long_viewport_text());

    let scroller = gtk4::ScrolledWindow::builder()
        .hscrollbar_policy(gtk4::PolicyType::Automatic)
        .vscrollbar_policy(gtk4::PolicyType::Automatic)
        .min_content_width(260)
        .min_content_height(160)
        .child(&text_view)
        .build();
    let window = libadwaita::ApplicationWindow::builder()
        .application(&app)
        .default_width(360)
        .default_height(240)
        .content(&scroller)
        .build();

    present_window(&window);
    wait_until(Duration::from_secs(2), || {
        text_view.is_mapped() && text_view.width() > 0 && text_view.height() > 0
    });

    let bounds_events = Rc::new(Cell::new(0u32));
    let value_events = Rc::new(Cell::new(0u32));
    let Some(observer) = ViewportObserver::for_scrollable(
        &text_view,
        {
            let bounds_events = Rc::clone(&bounds_events);
            move |change| {
                if change.axis() == ViewportAxis::Vertical {
                    bounds_events.set(bounds_events.get().saturating_add(1));
                }
            }
        },
        {
            let value_events = Rc::clone(&value_events);
            move |change| {
                if change.axis() == ViewportAxis::Vertical && !change.rests_at_lower() {
                    value_events.set(value_events.get().saturating_add(1));
                }
            }
        },
    ) else {
        panic!("text view should expose scrollable adjustments after mapping");
    };
    assert_eq!(observer.len(), 4);

    let Some(vadjustment) = text_view.vadjustment() else {
        panic!("text view should expose a vertical adjustment");
    };
    let page_size = (vadjustment.page_size() + 24.0).max(48.0);
    vadjustment.configure(12.0, 0.0, 1_000.0, 1.0, 80.0, page_size);
    vadjustment.set_value(36.0);
    flush_events();

    assert!(bounds_events.get() >= 1);
    assert!(value_events.get() >= 1);
}

#[test]
fn test_adoption_task_completion_returns_to_main_loop_with_freshness() {
    ensure_gtk_init();

    let completed = Rc::new(Cell::new(false));
    let accepted = Rc::new(Cell::new(false));
    let requested = FreshnessToken::new(3);

    spawn_blocking_then(requested, || String::from("adoption payload"), {
        let completed = Rc::clone(&completed);
        let accepted = Rc::clone(&accepted);
        move |token, payload| {
            accepted.set(
                token
                    .accept(FreshnessToken::new(3), payload)
                    .is_ok_and(|fresh| fresh.into_inner() == "adoption payload"),
            );
            completed.set(true);
        }
    });

    wait_until(Duration::from_secs(2), || completed.get());
    assert!(accepted.get());
}

/// Lines in the validation-backlog document: enough that a hidden text view
/// takes many 2000 px validation batches (ledger A31) to lay it out.
const BACKLOG_LINES: usize = 1 << 15;

/// A worker completion reaches the main loop while a text view still has
/// lines to validate. GtkTextView's incremental validation idle
/// (`GDK_PRIORITY_REDRAW + 5`) is ready again after every batch, so a
/// completion delivered below it waits for the whole backlog (ledger A80): a
/// document restored into a background tab held back every later load,
/// save and draft completion for seconds. The view here sits on a hidden
/// stack page, like a background tab of an `AdwTabView`.
#[test]
fn test_adoption_task_completion_is_not_held_behind_text_validation() {
    ensure_gtk_init();
    let app = test_application();
    let view = gtk4::TextView::new();
    view.set_monospace(true);
    let scrolled = gtk4::ScrolledWindow::builder().child(&view).build();
    let stack = gtk4::Stack::new();
    stack.add_named(&gtk4::Label::new(Some("visible page")), Some("visible"));
    stack.add_named(&scrolled, Some("background"));
    stack.set_visible_child_name("visible");
    let window = libadwaita::ApplicationWindow::builder()
        .application(&app)
        .default_width(640)
        .default_height(480)
        .content(&stack)
        .build();
    present_window(&window);
    let last_line_y = {
        let view = view.clone();
        move || view.line_yrange(&view.buffer().end_iter()).0
    };

    let text: String = (0..BACKLOG_LINES)
        .map(|line| format!("background row {line:>6} of a large restored document\n"))
        .collect();
    view.buffer().set_text(&text);
    let delivered_at_y = Rc::new(Cell::new(None::<i32>));
    spawn_blocking_then((), || (), {
        let delivered_at_y = Rc::clone(&delivered_at_y);
        let last_line_y = last_line_y.clone();
        move |(), ()| delivered_at_y.set(Some(last_line_y()))
    });

    // Let the backlog finish: the last line's y stops growing.
    let mut previous = -1;
    let settled = wait_until_or_false(Duration::from_secs(30), || {
        let now = last_line_y();
        let still = now == previous && delivered_at_y.get().is_some();
        previous = now;
        still
    });
    assert!(settled, "the background view finished validating");
    let final_y = last_line_y();
    assert!(
        final_y >= 16 * 2000,
        "the document took at least 16 validation batches (final y {final_y})"
    );
    let delivered = delivered_at_y.get().expect("the completion ran");
    assert!(
        delivered < final_y / 2,
        "the completion ran at y {delivered} of {final_y}: it waited for the validation backlog"
    );
    window.destroy();
    flush_events();
}

fn long_viewport_text() -> String {
    (0..80)
        .map(|line| format!("viewport row {line} with a long adoption surface sample"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// W2 of `adopt-gnome-51`, GTK axiom A104: from GTK 4.24 a vertical
/// `GtkListView` is height-for-width, so a width measured for a height below
/// its minimum (its unscrolled content, A2) logs `Trying to measure GtkListView
/// … for height of 0, but it needs at least N`. A parent box asks the bin for
/// its width at the height it hands it, which can be 0 for an empty or
/// collapsed section. The child is never allocated the bin's height (it gets
/// the visible band), so the bin measures the child's width for no height.
#[test]
fn test_adoption_slice_bin_width_is_measured_for_no_child_height() {
    ensure_gtk_init();
    let list = adoption_list(40);
    let bin = ViewportSliceBin::with_child(&list);
    let window = libadwaita::ApplicationWindow::builder()
        .default_width(240)
        .default_height(320)
        .content(&bin)
        .build();
    present_window(&window);
    let capture = LogCapture::start();
    let for_no_height = bin.measure(gtk4::Orientation::Horizontal, 0);
    let unconstrained = bin.measure(gtk4::Orientation::Horizontal, -1);
    let warnings: Vec<String> = capture
        .entries()
        .into_iter()
        .filter(|entry| entry.message.contains("GtkListView"))
        .map(|entry| entry.message)
        .collect();
    window.close();
    assert!(
        warnings.is_empty(),
        "measuring the bin's width for a height must not measure the list below its minimum: {warnings:?}"
    );
    assert_eq!(
        (for_no_height.0, for_no_height.1),
        (unconstrained.0, unconstrained.1),
        "the bin's width does not depend on the height it is given"
    );
}

// --- ViewportSliceBin: the outer scroller belongs to the user -----------------
//
// A slice bin advertises its child's full height to an outer scroller and
// allocates only the band the viewport shows. It may move the outer scroller,
// but *only* to honour a request its child made (`scroll_to`, keyboard focus).
// A bin that also moves it while merely resting fights the user: with content
// above it, it scrolls that content out of view and pins itself to the top;
// with two bins in one scroller, each pulls the other's correction back and the
// view oscillates forever. These checks are here rather than in the LushText
// sidebar suite because the contract is the widget's, not the sidebar's — any
// consumer that puts chrome above a slice bin depends on it.

/// Rows per bin: comfortably past `GTK_LIST_VIEW_MAX_LIST_ITEMS` so the bin is
/// taller than any test viewport and the outer scroller has real range.
const SLICE_ADOPTION_ROWS: u32 = 400;
/// Height of the chrome placed above a slice bin inside the outer scroller.
const SLICE_ADOPTION_HEADER_HEIGHT: i32 = 54;
/// Scroll positions within this many logical pixels count as the same place.
const SCROLL_TOLERANCE: f64 = 1.0;
/// CSS class giving the padded fixture list the same asymmetric vertical
/// padding Libadwaita's `navigation-sidebar` rule gives LushText's tree
/// (`padding-top: 6px; padding-bottom: 4px`). A `GtkListView` works in its CSS
/// content box, so this is what makes it disagree with a host that hands it
/// border-box geometry; an unpadded list cannot see that defect.
const SLICE_ADOPTION_PADDED_CLASS: &str = "slice-adoption-padded";

fn install_padded_list_css() {
    // One provider per process: the selector is inert on every other widget,
    // and the harness runs the whole suite in one display.
    thread_local! {
        static INSTALLED: Cell<bool> = const { Cell::new(false) };
    }
    if INSTALLED.replace(true) {
        return;
    }
    let provider = gtk4::CssProvider::new();
    provider.load_from_string(&format!(
        "listview.{SLICE_ADOPTION_PADDED_CLASS} {{ padding-top: 6px; padding-bottom: 4px; }}"
    ));
    let display = gtk4::gdk::Display::default().expect("a display for the padded list css");
    gtk4::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

fn adoption_list(rows: u32) -> gtk4::ListView {
    numbered_label_list(
        rows,
        |model| gtk4::SingleSelection::new(Some(model)).upcast(),
        |label| label.set_xalign(0.0),
    )
}

/// A scroller whose content is `sections` copies of "header then slice bin".
struct SliceAdoptionFixture {
    window: libadwaita::ApplicationWindow,
    scroller: gtk4::ScrolledWindow,
    headers: Vec<gtk4::Label>,
    lists: Vec<gtk4::ListView>,
    bins: Vec<ViewportSliceBin>,
}

impl SliceAdoptionFixture {
    fn present(sections: usize) -> Self {
        Self::present_with(sections, false)
    }

    /// `padded` gives every list the `navigation-sidebar`-like vertical padding.
    fn present_with(sections: usize, padded: bool) -> Self {
        ensure_gtk_init();
        if padded {
            install_padded_list_css();
        }
        let app = test_application();
        let content = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
        let mut headers = Vec::new();
        let mut lists = Vec::new();
        let mut bins = Vec::new();
        for index in 0..sections {
            let header = gtk4::Label::new(Some(&format!("section {index}")));
            header.set_height_request(SLICE_ADOPTION_HEADER_HEIGHT);
            header.set_xalign(0.0);
            content.append(&header);
            let list = adoption_list(SLICE_ADOPTION_ROWS);
            if padded {
                list.add_css_class(SLICE_ADOPTION_PADDED_CLASS);
            }
            let bin = ViewportSliceBin::with_child(&list);
            content.append(&bin);
            headers.push(header);
            lists.push(list);
            bins.push(bin);
        }
        let scroller = gtk4::ScrolledWindow::builder()
            .vexpand(true)
            .hscrollbar_policy(gtk4::PolicyType::Never)
            .child(&content)
            .build();
        let window = libadwaita::ApplicationWindow::builder()
            .application(&app)
            .default_width(420)
            .default_height(600)
            .content(&scroller)
            .build();
        present_window(&window);
        let fixture = Self {
            window,
            scroller,
            headers,
            lists,
            bins,
        };
        wait_until(Duration::from_secs(10), || {
            fixture.adjustment().upper() > f64::from(fixture.scroller.height())
        });
        flush_after_delay(Duration::from_millis(400));
        fixture
    }

    fn adjustment(&self) -> gtk4::Adjustment {
        self.scroller.vadjustment()
    }

    /// Sample the outer scroll position repeatedly, so a value that merely
    /// looks right at one instant cannot pass for a stable one.
    fn settled_values(&self, samples: usize) -> Vec<f64> {
        (0..samples)
            .map(|_| {
                flush_after_delay(Duration::from_millis(120));
                self.adjustment().value()
            })
            .collect()
    }

    fn top_of(&self, widget: &impl IsA<gtk4::Widget>) -> Option<f64> {
        widget
            .as_ref()
            .compute_bounds(&self.scroller)
            .map(|bounds| f64::from(bounds.y()))
    }

    fn fully_visible(&self, widget: &impl IsA<gtk4::Widget>) -> bool {
        widget
            .as_ref()
            .compute_bounds(&self.scroller)
            .is_some_and(|bounds| {
                f64::from(bounds.y()) >= -0.5
                    && f64::from(bounds.y() + bounds.height())
                        <= f64::from(self.scroller.height()) + 0.5
            })
    }
}

#[test]
fn test_adoption_slice_bin_leaves_the_outer_scroller_at_rest() {
    let fixture = SliceAdoptionFixture::present(1);
    let values = fixture.settled_values(12);
    assert!(
        values.iter().all(|value| *value < SCROLL_TOLERANCE),
        "a resting slice bin must not scroll the outer window away from the top; saw {values:?}"
    );
    assert!(
        fixture.fully_visible(&fixture.headers[0]),
        "chrome above the slice bin must stay visible; header top {:?}, viewport height {}",
        fixture.top_of(&fixture.headers[0]),
        fixture.scroller.height()
    );
    drop(fixture.window);
}

#[test]
fn test_adoption_slice_bin_lets_the_outer_scroller_return_to_the_top() {
    let fixture = SliceAdoptionFixture::present(1);
    let adjustment = fixture.adjustment();
    adjustment.set_value(adjustment.upper() - adjustment.page_size());
    flush_after_delay(Duration::from_millis(400));
    assert!(
        adjustment.value() > 0.0,
        "the scroller must reach the bottom"
    );

    adjustment.set_value(0.0);
    let values = fixture.settled_values(12);
    assert!(
        values.iter().all(|value| *value < SCROLL_TOLERANCE),
        "scrolling back to the top must stick instead of snapping to the list's first row; saw {values:?}"
    );
    assert!(fixture.fully_visible(&fixture.headers[0]));
    drop(fixture.window);
}

#[test]
fn test_adoption_two_slice_bins_in_one_scroller_do_not_oscillate() {
    let fixture = SliceAdoptionFixture::present(2);
    let adjustment = fixture.adjustment();
    let bottom = adjustment.upper() - adjustment.page_size();
    adjustment.set_value(bottom);
    let values = fixture.settled_values(15);
    assert!(
        values
            .iter()
            .all(|value| (value - bottom).abs() < SCROLL_TOLERANCE),
        "two slice bins must not pull the outer scroller back and forth, and the end of the \
         content must stay reachable; wanted {bottom}, saw {values:?}"
    );
    drop(fixture.window);
}

#[test]
fn test_adoption_slice_bin_still_forwards_a_child_scroll_request() {
    // The positive control for the two checks above: suppressing the bin's
    // unrequested scrolling must not suppress the requested kind.
    let fixture = SliceAdoptionFixture::present(1);
    let adjustment = fixture.adjustment();
    assert!(adjustment.value() < SCROLL_TOLERANCE);

    let target = SLICE_ADOPTION_ROWS - 1;
    fixture.lists[0].scroll_to(target, gtk4::ListScrollFlags::NONE, None);
    wait_until(Duration::from_secs(5), || adjustment.value() > 0.0);
    flush_after_delay(Duration::from_millis(400));
    assert!(
        adjustment.value() > 0.0,
        "a child scroll_to must still move the outer scroller"
    );

    let values = fixture.settled_values(10);
    let first = values[0];
    assert!(
        values
            .iter()
            .all(|value| (value - first).abs() < SCROLL_TOLERANCE),
        "an honoured request must settle instead of re-asking; saw {values:?}"
    );
    drop(fixture.window);
}

#[test]
fn test_adoption_slice_bin_reports_a_forwarded_request_until_its_idle_applies_it() {
    let fixture = SliceAdoptionFixture::present(1);
    let bin = &fixture.bins[0];
    let adjustment = fixture.adjustment();
    for _ in 0..6 {
        fixture.force_layout();
        assert!(
            !bin.outer_request_pending(),
            "a bin re-allocated with no input must report no pending request"
        );
    }
    let corrections = bin.correction_count();
    let resting = adjustment.value();

    fixture.lists[0].scroll_to(SLICE_ADOPTION_ROWS - 1, gtk4::ListScrollFlags::NONE, None);
    let mut outer_when_pending = None;
    let seen = observed_between_dispatches(Duration::from_secs(5), || {
        let pending = bin.outer_request_pending();
        if pending {
            outer_when_pending = Some(adjustment.value());
        }
        pending
    });
    assert!(
        seen,
        "a forwarded scroll_to must be reported pending before its idle runs"
    );
    assert_eq!(
        outer_when_pending,
        Some(resting),
        "while the request is pending the outer scroller has not moved yet"
    );

    wait_until(Duration::from_secs(5), || {
        !bin.outer_request_pending() && adjustment.value() > resting
    });
    flush_after_delay(Duration::from_millis(400));
    assert!(
        !bin.outer_request_pending(),
        "once the idle has moved the outer scroller nothing is pending"
    );
    assert!(adjustment.value() > resting, "the request was applied");
    assert_eq!(
        bin.correction_count(),
        corrections,
        "an honoured request is not a correction"
    );
    drop(fixture.window);
}

#[test]
fn test_adoption_slice_bin_reports_a_forwarded_request_until_it_reslices() {
    // The forwarding idle moves the outer scroller, but the bin re-slices from
    // that value only in the next layout pass. A caller polling between the
    // two (the workspace path reveal does, every 16 ms) must still see the
    // request pending: the rows there are drawn where the old band put them.
    let fixture = SliceAdoptionFixture::present(1);
    let bin = &fixture.bins[0];
    let adjustment = fixture.adjustment();
    for _ in 0..6 {
        fixture.force_layout();
    }
    assert!(!bin.outer_request_pending());
    let resting = adjustment.value();
    let target = SLICE_ADOPTION_ROWS - 1;
    fixture.lists[0].scroll_to(target, gtk4::ListScrollFlags::NONE, None);
    let mut at_move = None;
    let moved = observed_between_dispatches(Duration::from_secs(5), || {
        let moved = (adjustment.value() - resting).abs() > SCROLL_TOLERANCE;
        if moved && at_move.is_none() {
            at_move = Some((bin.outer_request_pending(), bin.allocation_count()));
        }
        moved
    });
    assert!(
        moved,
        "the forwarded scroll_to must move the outer scroller"
    );
    let (pending_at_move, allocations_at_move) = at_move.expect("observed at the move");
    assert!(
        pending_at_move,
        "right after the forwarding idle moved the outer scroller, before any frame, the \
         bin must still report the request pending: it has not re-sliced yet"
    );
    wait_until(Duration::from_secs(5), || !bin.outer_request_pending());
    assert!(
        bin.allocation_count() > allocations_at_move,
        "the request may stop being pending only once the bin has re-sliced"
    );
    let label = format!("row {target:04}");
    let row = mapped_row_with_label(&fixture.lists[0], &label);
    assert!(
        row.as_ref().is_some_and(|row| fixture.fully_visible(row)),
        "once nothing is pending the requested row is where it is drawn: {:?}",
        row.and_then(|row| row.compute_bounds(&fixture.scroller))
    );
    drop(fixture.window);
}

#[test]
fn test_adoption_two_slice_bins_requesting_in_one_turn_do_not_add_up() {
    // Two bins in one scroller each forward a child request measured against
    // the same outer value. Their idles run one after the other, so if each
    // adds its delta to the outer value the other already moved, the outer
    // lands at the sum and neither request is honoured. "Last applied wins":
    // the second list's row must end up on screen, and both bins must rest.
    let fixture = SliceAdoptionFixture::present(2);
    let outer = fixture.adjustment();
    // Rest with the boundary between the two sections mid-viewport, so both
    // bins show rows and both can request (A5).
    let boundary = fixture
        .top_of(&fixture.headers[1])
        .expect("the second header is allocated");
    outer.set_value(boundary - f64::from(fixture.scroller.height()) / 2.0);
    flush_after_delay(Duration::from_millis(400));
    let resting = outer.value();
    // One row far above the first bin's band and one below the second's.
    let (row_a, row_b) = (250, 40);
    fixture.lists[0].scroll_to(row_a, gtk4::ListScrollFlags::NONE, None);
    fixture.lists[1].scroll_to(row_b, gtk4::ListScrollFlags::NONE, None);
    wait_until(Duration::from_secs(5), || {
        (outer.value() - resting).abs() > SCROLL_TOLERANCE
    });
    let values = fixture.settled_values(8);
    let label_b = format!("row {row_b:04}");
    let row = mapped_row_with_label(&fixture.lists[1], &label_b);
    assert!(
        row.as_ref().is_some_and(|row| fixture.fully_visible(row)),
        "the last-applied request ({label_b} of the second bin) must be honoured; the outer \
         scroller settled at {values:?}, bounds {:?}",
        row.and_then(|row| row.compute_bounds(&fixture.scroller))
    );
    assert!(
        values
            .iter()
            .all(|value| (value - values[0]).abs() < SCROLL_TOLERANCE),
        "simultaneous requests must come to rest; saw {values:?}"
    );
    let counts = |bin: &ViewportSliceBin| (bin.allocation_count(), bin.correction_count());
    let before: Vec<_> = fixture.bins.iter().map(counts).collect();
    flush_after_delay(Duration::from_millis(400));
    let after: Vec<_> = fixture.bins.iter().map(counts).collect();
    assert_eq!(
        before, after,
        "both bins must stop allocating and correcting at rest"
    );
    drop(fixture.window);
}

impl SliceAdoptionFixture {
    fn selection(&self, section: usize) -> gtk4::SingleSelection {
        self.lists[section]
            .model()
            .and_downcast::<gtk4::SingleSelection>()
            .expect("the adoption list uses a SingleSelection")
    }

    fn row_index(label: &str) -> u32 {
        label
            .strip_prefix("row ")
            .and_then(|digits| digits.parse().ok())
            .expect("adoption rows are labelled `row NNNN`")
    }

    /// Where the row labelled `label` is drawn relative to its section header.
    fn placement(&self, section: usize, label: &str) -> Option<RowPlacement> {
        let row = mapped_row_with_label(&self.lists[section], label)?;
        placement_relative_to(&row, &self.headers[section])
    }

    fn force_layout(&self) {
        force_layout(self.bins.iter().map(Cast::upcast_ref::<gtk4::Widget>));
    }

    fn sampled_placements(&self, section: usize, label: &str, samples: usize) -> Vec<RowPlacement> {
        sample_placements(
            samples,
            || self.force_layout(),
            || self.placement(section, label),
        )
    }

    /// Labels of the rows currently drawn wholly inside the outer viewport.
    fn fully_visible_labels(&self, section: usize) -> Vec<String> {
        mapped_list_rows(&self.lists[section])
            .filter(|row| self.fully_visible(row))
            .filter_map(|row| first_label(&row).map(|label| label.text().to_string()))
            .collect()
    }

    fn assert_rows_still_across_selection(&self, when: &str) {
        let outer = self.adjustment();
        let visible_labels = || self.fully_visible_labels(0);
        let select = |label: &str| self.selection(0).set_selected(Self::row_index(label));
        let focus = |label: &str| {
            if let Some(row) = mapped_row_with_label(&self.lists[0], label) {
                row.grab_focus();
            }
        };
        let sample = |label: &str, samples: usize| self.sampled_placements(0, label, samples);
        assert_rows_still_across_selection(
            &RowStillnessProbe {
                outer: &outer,
                visible_labels: &visible_labels,
                select: &select,
                focus: &focus,
                sample: &sample,
            },
            when,
        );
    }
}

#[test]
fn test_adoption_padded_slice_bin_keeps_rows_still_across_selection_at_the_top() {
    // The list's CSS padding makes it work in a content box 10px shorter than
    // the border box the bin measures; the bin must publish geometry the list
    // does not correct, or the list re-derives its value a few pixels off on
    // every anchor change and draws its rows there.
    let fixture = SliceAdoptionFixture::present_with(1, true);
    assert!(fixture.adjustment().value() < SCROLL_TOLERANCE);
    fixture.assert_rows_still_across_selection("at the top");
    drop(fixture.window);
}

#[test]
fn test_adoption_padded_slice_bin_keeps_rows_still_across_selection_mid_content() {
    let fixture = SliceAdoptionFixture::present_with(1, true);
    let outer = fixture.adjustment();
    outer.set_value((outer.upper() - outer.page_size()) / 2.0);
    flush_after_delay(Duration::from_millis(400));
    assert!(
        outer.value() > SCROLL_TOLERANCE,
        "the fixture must have scrolled"
    );
    fixture.assert_rows_still_across_selection("mid-content");
    drop(fixture.window);
}

#[test]
fn test_adoption_padded_slice_bin_still_reveals_a_clipped_row_and_then_rests() {
    // Positive control for the stillness checks; the travel is the list's
    // decision (see `gtk_lush_widgets::outer_scroll_request`).
    let fixture = SliceAdoptionFixture::present_with(1, true);
    let outer = fixture.adjustment();
    // Nudge so no row boundary coincides with the viewport bottom.
    outer.set_value(7.0);
    flush_after_delay(Duration::from_millis(300));
    let resting = outer.value();
    let (row, overflow) = row_straddling_bottom(&fixture.lists[0], &fixture.scroller)
        .expect("a row straddling the viewport bottom");
    let label = first_label(&row)
        .expect("a labelled row")
        .text()
        .to_string();
    fixture.lists[0].scroll_to(
        SliceAdoptionFixture::row_index(&label),
        gtk4::ListScrollFlags::FOCUS,
        None,
    );
    wait_until(Duration::from_secs(5), || {
        (outer.value() - resting).abs() > 0.5
    });
    assert_reveal_then_rest(resting, overflow, &fixture.settled_values(6), &label);
    let row =
        mapped_row_with_label(&fixture.lists[0], &label).expect("the revealed row stays rendered");
    assert!(
        fixture.fully_visible(&row),
        "{label} must be fully inside the viewport after the request"
    );
    drop(fixture.window);
}

#[test]
fn test_adoption_padded_slice_bin_stops_allocating_and_correcting_at_rest() {
    // The bin learns the child's content-box inset from its first allocation
    // and republishes geometry in the child's frame. From then on an ordinary
    // allocation leaves the child nothing to correct, so at rest the bin must
    // neither keep allocating nor keep writing its offset back: a count that
    // grows across idle passes is a layout loop, and a correction that keeps
    // firing means the child still disagrees with what it is handed.
    let fixture = SliceAdoptionFixture::present_with(1, true);
    let outer = fixture.adjustment();
    outer.set_value((outer.upper() - outer.page_size()) / 2.0);
    flush_after_delay(Duration::from_millis(400));
    let bin = &fixture.bins[0];
    let corrections_after_settling = bin.correction_count();
    let allocations: Vec<u64> = (0..6)
        .map(|_| {
            flush_after_delay(Duration::from_millis(120));
            bin.allocation_count()
        })
        .collect();
    assert!(
        allocations.iter().all(|count| *count == allocations[0]),
        "a resting bin must not keep allocating; saw {allocations:?}"
    );
    assert_eq!(
        bin.correction_count(),
        corrections_after_settling,
        "a resting bin must not keep correcting the child's value"
    );
    // A selection change on an already visible row is an ordinary allocation
    // too: it may allocate, but it must not need a correction.
    let visible = fixture.fully_visible_labels(0);
    fixture
        .selection(0)
        .set_selected(SliceAdoptionFixture::row_index(&visible[2]));
    fixture.force_layout();
    assert_eq!(
        bin.correction_count(),
        corrections_after_settling,
        "an ordinary allocation must not need a correction once the inset is known"
    );
    drop(fixture.window);
}

// --- ViewportSliceBin: a request made while the child's geometry moves ------
//
// A `GtkListView` realizes rows during its own allocation, and when their real
// heights differ from the estimate it measured them at, it rewrites the
// adjustment's `upper` in the same allocation in which it applies a pending
// `scroll_to`. The bin reads a divergence no larger than that correction as a
// possible settle, which it cannot tell from a small request in that frame. It
// must not erase it: the requested row has to end up inside the viewport all
// the same.
//
// Neither real consumer reaches this case on demand: a `GtkListView` realizes
// the rows around a new anchor when `scroll_to` sets it, before the next
// measure, so the upper it writes back in allocation matches what the bin was
// measured at (probed with variable-height rows, mid-content, focus and
// non-focus requests: the correction was zero every time). So this fixture is
// a synthetic `GtkScrollable` that does exactly the two things the case needs,
// in the order `GtkListBase` does them: it discovers more content during an
// allocation and applies a pending reveal against the value it holds there,
// and it re-anchors on any value-changed it did not emit itself.

mod synthetic_scrollable {
    use std::cell::{Cell, RefCell};
    use std::sync::LazyLock;

    use gtk4::prelude::*;
    use gtk4::subclass::prelude::*;
    use gtk4::{glib, graphene, gsk};

    /// Height of every synthetic row, in logical pixels.
    pub const ROW_HEIGHT: i32 = 40;

    fn row_top(index: u32) -> f64 {
        f64::from(index) * f64::from(ROW_HEIGHT)
    }

    mod imp {
        use super::{Cell, LazyLock, ROW_HEIGHT, RefCell, glib, graphene, gsk, row_top};
        use gtk4::prelude::*;
        use gtk4::subclass::prelude::*;

        #[derive(Default)]
        pub struct SyntheticScrollable {
            pub rows: RefCell<Vec<gtk4::Label>>,
            /// Rows the widget has discovered; only these are measured.
            pub known_rows: Cell<u32>,
            pub vadjustment: RefCell<Option<(gtk4::Adjustment, glib::SignalHandlerId)>>,
            pub hadjustment: RefCell<Option<gtk4::Adjustment>>,
            /// The value the widget renders at, like `GtkListBase`'s anchor.
            pub anchor: Cell<f64>,
            /// A reveal applied in the next allocation, with how many more
            /// rows that same allocation discovers.
            pub pending: Cell<Option<(u32, u32)>>,
            /// Armed before an outer scroll: pass 1 moves it into
            /// `second_alloc_settle`, and pass 2 (the post-publish second
            /// `child.allocate`) discovers `discovered` rows and settles `value`
            /// by `settle_delta`.
            pub arm_second_alloc_settle: Cell<Option<(u32, f64)>>,
            pub second_alloc_settle: Cell<Option<(u32, f64)>>,
        }

        #[glib::object_subclass]
        impl ObjectSubclass for SyntheticScrollable {
            const NAME: &str = "LushtextTestSyntheticScrollable";
            type Type = super::SyntheticScrollable;
            type ParentType = gtk4::Widget;
            type Interfaces = (gtk4::Scrollable,);
        }

        impl ObjectImpl for SyntheticScrollable {
            fn properties() -> &'static [glib::ParamSpec] {
                static PROPERTIES: LazyLock<Vec<glib::ParamSpec>> = LazyLock::new(|| {
                    [
                        "hadjustment",
                        "vadjustment",
                        "hscroll-policy",
                        "vscroll-policy",
                    ]
                    .into_iter()
                    .map(glib::ParamSpecOverride::for_interface::<gtk4::Scrollable>)
                    .collect()
                });
                PROPERTIES.as_ref()
            }

            fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
                match pspec.name() {
                    "vadjustment" => self.set_vadjustment(value.get().expect("an adjustment")),
                    "hadjustment" => {
                        self.hadjustment
                            .replace(value.get().expect("an adjustment"));
                    }
                    _ => {}
                }
            }

            fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
                match pspec.name() {
                    "vadjustment" => self
                        .vadjustment
                        .borrow()
                        .as_ref()
                        .map(|(adjustment, _)| adjustment.clone())
                        .to_value(),
                    "hadjustment" => self.hadjustment.borrow().to_value(),
                    _ => gtk4::ScrollablePolicy::Minimum.to_value(),
                }
            }

            fn dispose(&self) {
                for row in self.rows.take() {
                    row.unparent();
                }
            }
        }

        impl WidgetImpl for SyntheticScrollable {
            fn measure(
                &self,
                orientation: gtk4::Orientation,
                _for_size: i32,
            ) -> (i32, i32, i32, i32) {
                match orientation {
                    gtk4::Orientation::Vertical => {
                        let height = self.content_height();
                        (height, height, -1, -1)
                    }
                    _ => (0, 0, -1, -1),
                }
            }

            fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
                let page = f64::from(height);
                let mut value = self.anchor.get();
                if let Some((row, discovered)) = self.pending.take() {
                    let total = u32::try_from(self.rows.borrow().len()).expect("few rows");
                    self.known_rows
                        .set((self.known_rows.get() + discovered).min(total));
                    let top = row_top(row);
                    let bottom = top + f64::from(ROW_HEIGHT);
                    if bottom > value + page {
                        value = bottom - page;
                    } else if top < value {
                        value = top;
                    }
                    // The measured height follows the discovery one frame
                    // later, as it does for a list that realized new rows.
                    let widget = self.obj().downgrade();
                    glib::idle_add_local_once(move || {
                        if let Some(widget) = widget.upgrade() {
                            widget.queue_resize();
                        }
                    });
                }
                let mut emitted_settle = false;
                if let Some((discovered, settle_delta)) = self.second_alloc_settle.take() {
                    let total = u32::try_from(self.rows.borrow().len()).expect("few rows");
                    self.known_rows
                        .set((self.known_rows.get() + discovered).min(total));
                    value += settle_delta;
                    emitted_settle = true;
                } else if let Some(armed) = self.arm_second_alloc_settle.take() {
                    self.second_alloc_settle.set(Some(armed));
                }
                let upper = f64::from(self.content_height()).max(page);
                value = value.clamp(0.0, upper - page);
                self.anchor.set(value);
                if let Some((adjustment, handler)) = self.vadjustment.borrow().as_ref() {
                    if emitted_settle {
                        adjustment.configure(value, 0.0, upper, f64::from(ROW_HEIGHT), page, page);
                    } else {
                        adjustment.block_signal(handler);
                        adjustment.configure(value, 0.0, upper, f64::from(ROW_HEIGHT), page, page);
                        adjustment.unblock_signal(handler);
                    }
                }
                let known = self.known_rows.get();
                for (index, row) in (0u32..).zip(self.rows.borrow().iter()) {
                    row.set_child_visible(index < known);
                    if index < known {
                        #[expect(
                            clippy::cast_possible_truncation,
                            reason = "synthetic row offsets stay far inside f32 range"
                        )]
                        let y = (row_top(index) - value) as f32;
                        let transform =
                            gsk::Transform::new().translate(&graphene::Point::new(0.0, y));
                        row.allocate(width, ROW_HEIGHT, -1, Some(transform));
                    }
                }
            }
        }

        impl ScrollableImpl for SyntheticScrollable {}

        impl SyntheticScrollable {
            fn content_height(&self) -> i32 {
                i32::try_from(self.known_rows.get()).expect("few rows") * ROW_HEIGHT
            }

            fn set_vadjustment(&self, adjustment: Option<gtk4::Adjustment>) {
                if let Some((old, handler)) = self.vadjustment.take() {
                    old.disconnect(handler);
                }
                let Some(adjustment) = adjustment else {
                    return;
                };
                // Any value-changed this widget did not emit itself is a
                // scroll it follows, exactly as `GtkListBase` re-anchors on
                // the value and drops a pending request.
                let widget = self.obj().downgrade();
                let handler = adjustment.connect_value_changed(move |adjustment| {
                    if let Some(widget) = widget.upgrade() {
                        widget.imp().anchor.set(adjustment.value());
                        widget.queue_allocate();
                    }
                });
                self.vadjustment.replace(Some((adjustment, handler)));
            }
        }
    }

    glib::wrapper! {
        pub struct SyntheticScrollable(ObjectSubclass<imp::SyntheticScrollable>)
            @extends gtk4::Widget,
            @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget,
                gtk4::Scrollable;
    }

    impl SyntheticScrollable {
        /// `total_rows` labelled rows, of which the first `known_rows` are
        /// discovered up front.
        pub fn new(total_rows: u32, known_rows: u32) -> Self {
            let widget: Self = glib::Object::new();
            let rows: Vec<gtk4::Label> = (0..total_rows)
                .map(|index| {
                    let label = gtk4::Label::new(Some(&format!("row {index:04}")));
                    label.set_parent(&widget);
                    label
                })
                .collect();
            widget.imp().rows.replace(rows);
            widget.imp().known_rows.set(known_rows.min(total_rows));
            widget
        }

        /// Reveal `row` in the next allocation, which also discovers
        /// `discovered` more rows below the known content.
        ///
        /// A resize rather than an allocate is queued, as a `GtkListView`
        /// effectively does by parenting the rows its new anchor realizes:
        /// the pass then allocates the whole bin, so the child reconfigures
        /// inside the bin's own allocation instead of in an isolated
        /// re-allocation of the child alone.
        pub fn scroll_to_discovering(&self, row: u32, discovered: u32) {
            self.imp().pending.set(Some((row, discovered)));
            self.queue_resize();
        }

        /// Arm a reconfigure + settle (`settle_delta` within `discovered * ROW_HEIGHT`)
        /// to run inside the second `child.allocate` after the next pass-1 allocation.
        pub fn arm_second_allocate_settle(&self, discovered: u32, settle_delta: f64) {
            self.imp()
                .arm_second_alloc_settle
                .set(Some((discovered, settle_delta)));
        }

        pub fn known_rows(&self) -> u32 {
            self.imp().known_rows.get()
        }

        pub fn row(&self, index: u32) -> gtk4::Label {
            self.imp().rows.borrow()[usize::try_from(index).expect("few rows")].clone()
        }
    }
}

#[test]
fn test_adoption_slice_bin_honours_a_request_made_while_the_child_reconfigures() {
    use synthetic_scrollable::{ROW_HEIGHT, SyntheticScrollable};

    ensure_gtk_init();
    let app = test_application();
    let header = gtk4::Label::new(Some("section"));
    header.set_height_request(SLICE_ADOPTION_HEADER_HEIGHT);
    let child = SyntheticScrollable::new(400, 200);
    let bin = ViewportSliceBin::with_child(&child);
    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    content.append(&header);
    content.append(&bin);
    let scroller = gtk4::ScrolledWindow::builder()
        .vexpand(true)
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .child(&content)
        .build();
    let window = libadwaita::ApplicationWindow::builder()
        .application(&app)
        .default_width(420)
        .default_height(600)
        .content(&scroller)
        .build();
    present_window(&window);
    let outer = scroller.vadjustment();
    wait_until(Duration::from_secs(10), || {
        outer.upper() > f64::from(scroller.height())
    });
    // Mid-content, nudged so no row boundary meets the viewport bottom.
    outer.set_value(2_007.0);
    flush_after_delay(Duration::from_millis(400));

    let viewport = f64::from(scroller.height());
    let bounds = |index: u32| {
        child.row(index).compute_bounds(&scroller).map(|bounds| {
            (
                f64::from(bounds.y()),
                f64::from(bounds.y() + bounds.height()),
            )
        })
    };
    let (target, overflow) = (0..child.known_rows())
        .find_map(|index| {
            let (top, bottom) = bounds(index)?;
            (top < viewport && bottom - viewport > gtk_lush_widgets::ADJUSTMENT_EPSILON)
                .then_some((index, bottom - viewport))
        })
        .expect("a row straddling the viewport bottom");
    // Ten rows discovered in the same allocation: a 400px correction, ten
    // times the at most one-row reveal, so the correction bounds the request.
    let discovered = 10;
    assert!(overflow < f64::from(discovered) * f64::from(ROW_HEIGHT));
    let resting = outer.value();
    child.scroll_to_discovering(target, discovered);

    let fully_visible =
        || bounds(target).is_some_and(|(top, bottom)| top >= -0.5 && bottom <= viewport + 0.5);
    let revealed = wait_until_or_false(Duration::from_secs(5), fully_visible);
    let settled: Vec<f64> = (0..8)
        .map(|_| {
            flush_after_delay(Duration::from_millis(120));
            outer.value()
        })
        .collect();
    assert!(
        revealed && fully_visible(),
        "row {target}, clipped by {overflow:.1}px and requested in the allocation that also \
         discovered {discovered} rows, must end fully inside the {viewport}px viewport; it is \
         drawn at {:?} with the outer at {settled:?} (from {resting})",
        bounds(target)
    );
    assert!(
        settled
            .iter()
            .all(|value| (value - settled[0]).abs() < SCROLL_TOLERANCE),
        "an honoured request must settle instead of re-asking; saw {settled:?}"
    );
    let counts: Vec<(u64, u64)> = (0..6)
        .map(|_| {
            flush_after_delay(Duration::from_millis(120));
            (bin.allocation_count(), bin.correction_count())
        })
        .collect();
    assert!(
        counts.iter().all(|sample| *sample == counts[0]),
        "the bin must come to rest once the request is honoured; saw \
         (allocations, corrections) {counts:?}"
    );
    drop(window);
}

// --- ViewportSliceBin: a viewport height change after an outer scroll --------
//
// When the bin publishes a new offset, the value-changed it emits re-anchors
// the list, and GTK 4.22 was measured leaving that anchor far from the view
// with an alignment outside [0, 1] (ledger A7). Nothing re-anchors it while
// the outer scroller rests, so a later change of the page alone — the window
// was resized or maximized — makes the list re-derive its value along that
// line: after scrolling 3000 px, growing the viewport from 600 to 1600 px
// moved the list's value 4664 px. The bin must not forward that settle as a
// request: the outer scroller belongs to the user.

#[test]
fn test_adoption_slice_bin_keeps_the_outer_still_when_the_viewport_height_changes() {
    let fixture = SliceAdoptionFixture::present_with(1, true);
    pin_scroller_height(&fixture.scroller, 600);
    flush_after_delay(Duration::from_millis(400));
    let outer = fixture.adjustment();
    for (scroll, height) in [(3000.0, 450), (7000.0, 700), (1000.0, 520)] {
        outer.set_value(scroll);
        flush_after_delay(Duration::from_millis(400));
        let before = outer.value();
        let top_row = fixture.fully_visible_labels(0).first().cloned();
        pin_scroller_height(&fixture.scroller, height);
        let values = fixture.settled_values(6);
        assert!(
            values
                .iter()
                .all(|value| (value - before).abs() < SCROLL_TOLERANCE),
            "a viewport height change must not scroll the outer: it rested at {before} and then \
             moved to {values:?} (viewport {height} px)"
        );
        assert_eq!(
            fixture.fully_visible_labels(0).first().cloned(),
            top_row,
            "the row at the top of the viewport must stay there across the height change"
        );
    }
    drop(fixture.window);
}

// --- ViewportSliceBin: a request in a bin the viewport has scrolled past -----
//
// The child decides from its own band whether a row is on screen. A bin whose
// content the viewport has left used to keep a full viewport-height band at
// its edge, so its child believed that band's rows were visible and a
// `scroll_to` of one of them was a no-op. The band is now what shows, or one
// pixel at the nearest edge; the row covering that pixel is the recorded
// edge-row residual (GTK treats a row that covers its whole view as visible).

#[test]
fn test_adoption_slice_bin_honours_a_request_in_a_bin_scrolled_past() {
    let fixture = SliceAdoptionFixture::present(2);
    let outer = fixture.adjustment();
    outer.set_value(outer.upper() - outer.page_size());
    flush_after_delay(Duration::from_millis(400));
    assert!(
        fixture.fully_visible_labels(0).is_empty(),
        "the first bin must be scrolled past for this check"
    );
    let row = SLICE_ADOPTION_ROWS - 12;
    fixture.lists[0].scroll_to(row, gtk4::ListScrollFlags::NONE, None);
    let label = format!("row {row:04}");
    let drawn = wait_until_or_false(Duration::from_secs(5), || {
        mapped_row_with_label(&fixture.lists[0], &label)
            .is_some_and(|row| fixture.fully_visible(&row))
    });
    assert!(
        drawn,
        "{label} of the scrolled-past bin must be scrolled on screen; the outer is at {}",
        outer.value()
    );
    // Once the band is on screen again the child may re-derive its value
    // against the taller page and the bin forwards that too (A7); the row
    // must stay on screen and the loop must come to rest.
    flush_after_delay(Duration::from_millis(400));
    let values = fixture.settled_values(6);
    assert!(
        values
            .iter()
            .all(|value| (value - values[0]).abs() < SCROLL_TOLERANCE),
        "the request must come to rest; saw {values:?}"
    );
    assert!(
        mapped_row_with_label(&fixture.lists[0], &label)
            .is_some_and(|row| fixture.fully_visible(&row)),
        "{label} must still be on screen at rest"
    );
    drop(fixture.window);
}

// --- Migrated ClipBin & RenderHoldOverlay tests + hardening checks -----------

#[test]
fn test_adoption_clipbin_starts_empty() {
    ensure_gtk_init();
    let bin = ClipBin::new();
    assert!(bin.child().is_none());
}

#[test]
fn test_adoption_clipbin_sets_replaces_and_clears_child() {
    ensure_gtk_init();
    let bin = ClipBin::new();
    let first = gtk4::Label::new(Some("first"));
    let second = gtk4::Label::new(Some("second"));

    bin.set_child(Some(&first));
    assert!(bin.child().is_some());

    bin.set_child(Some(&first));
    assert!(bin.child().is_some());

    bin.set_child(Some(&second));
    assert!(bin.child().is_some());
    assert!(first.parent().is_none());

    bin.set_child(None::<&gtk4::Widget>);
    assert!(bin.child().is_none());
    assert!(second.parent().is_none());
}

#[test]
fn test_adoption_clipbin_delegates_request_mode_and_guards_parented_child() {
    ensure_gtk_init();
    let wrapped = gtk4::Label::new(Some("wrapped height-for-width label"));
    wrapped.set_wrap(true);
    assert_eq!(
        wrapped.request_mode(),
        gtk4::SizeRequestMode::HeightForWidth
    );

    let bin = ClipBin::with_child(&wrapped);
    assert_eq!(
        bin.request_mode(),
        gtk4::SizeRequestMode::HeightForWidth,
        "ClipBin must delegate request_mode to its child"
    );

    let other_box = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    let foreign = gtk4::Label::new(Some("already parented"));
    other_box.append(&foreign);

    let capture = LogCapture::start();
    bin.set_child(Some(&foreign));
    let criticals: Vec<_> = capture
        .entries()
        .into_iter()
        .filter(|entry| entry.message.contains("CRITICAL") || entry.message.contains("WARNING"))
        .collect();
    assert!(
        criticals.is_empty(),
        "rejecting an already-parented child must emit no GTK warnings: {criticals:?}"
    );
    assert_eq!(
        bin.child().as_ref(),
        Some(wrapped.upcast_ref()),
        "old child must remain attached when an already-parented new child is rejected"
    );
    assert_eq!(wrapped.parent().as_ref(), Some(bin.upcast_ref()));
    assert_eq!(foreign.parent().as_ref(), Some(other_box.upcast_ref()));

    // Reject an unparented ancestor of `bin` cleanly without unparenting `wrapped`.
    let ancestor_box = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    ancestor_box.append(&bin);
    let ancestor_capture = LogCapture::start();
    bin.set_child(Some(&ancestor_box));
    let ancestor_criticals: Vec<_> = ancestor_capture
        .entries()
        .into_iter()
        .filter(|entry| entry.message.contains("CRITICAL") || entry.message.contains("WARNING"))
        .collect();
    assert!(
        ancestor_criticals.is_empty(),
        "rejecting an unparented ancestor child must emit no GTK warnings: {ancestor_criticals:?}"
    );
    assert_eq!(
        bin.child().as_ref(),
        Some(wrapped.upcast_ref()),
        "old child must remain attached when an ancestor is rejected"
    );
    assert_eq!(wrapped.parent().as_ref(), Some(bin.upcast_ref()));
    ancestor_box.remove(&bin);

    // Verify `child()` is already updated when `notify::parent` fires on attach.
    let fresh = gtk4::Label::new(Some("fresh"));
    let observed_child_during_parent_notify = Rc::new(Cell::new(false));
    fresh.connect_parent_notify({
        let bin = bin.clone();
        let observed = Rc::clone(&observed_child_during_parent_notify);
        move |child| {
            if child.parent().is_some() {
                observed.set(bin.child().as_ref() == Some(child.upcast_ref()));
            }
        }
    });
    bin.set_child(Some(&fresh));
    assert!(
        observed_child_during_parent_notify.get(),
        "ClipBin::child() must already point to the new child during notify::parent"
    );
}

#[test]
fn test_adoption_render_hold_cover_is_non_targetable() {
    ensure_gtk_init();
    let overlay = gtk4::Overlay::new();
    let label = gtk4::Label::new(Some("live"));
    overlay.set_child(Some(&label));

    let hold = RenderHoldOverlay::new(&overlay, &label);

    assert!(!hold.cover_can_target());
    assert!(!hold.cover_is_visible());
}

#[test]
fn test_adoption_render_hold_unmapped_capture_is_not_ready() {
    ensure_gtk_init();
    let overlay = gtk4::Overlay::new();
    let label = gtk4::Label::new(Some("live"));
    overlay.set_child(Some(&label));
    let hold = RenderHoldOverlay::new(&overlay, &label);

    assert_eq!(
        hold.capture(),
        RenderHoldCapture::NotReady(gtk_lush_widgets::RenderHoldNotReady::NotMapped)
    );
}

#[test]
fn test_adoption_render_hold_warm_and_clear_restore_opacity() {
    ensure_gtk_init();
    let app = test_application();
    let overlay = gtk4::Overlay::new();
    overlay.set_size_request(240, 120);
    let label = gtk4::Label::new(Some("live"));
    label.set_opacity(0.42);
    let expected_opacity = label.opacity();
    overlay.set_child(Some(&label));

    let hold = RenderHoldOverlay::new(&overlay, &label);
    let window = libadwaita::ApplicationWindow::builder()
        .application(&app)
        .default_width(320)
        .default_height(180)
        .content(&overlay)
        .build();
    present_window(&window);
    wait_until(Duration::from_secs(5), || {
        overlay.is_mapped()
            && label.is_mapped()
            && overlay.width() > 0
            && overlay.height() > 0
            && label.width() > 0
            && label.height() > 0
    });

    assert_eq!(hold.capture(), RenderHoldCapture::Captured);
    assert!(hold.is_active());
    assert_eq!(label.opacity(), 0.0);

    let paintable = hold
        .cover()
        .paintable()
        .expect("capture must populate cover paintable");
    let scale = overlay.scale_factor().max(1);
    assert_eq!(paintable.intrinsic_width(), overlay.width() * scale);
    assert_eq!(paintable.intrinsic_height(), overlay.height() * scale);

    hold.warm_live_child();
    assert!(hold.is_warmed());
    assert_eq!(label.opacity(), expected_opacity);

    hold.clear();
    assert!(!hold.is_active());
    assert!(!hold.is_warmed());
    assert_eq!(label.opacity(), expected_opacity);
    assert!(!hold.cover_is_visible());

    assert_eq!(hold.capture(), RenderHoldCapture::Captured);
    assert!(hold.is_active());
    assert_eq!(label.opacity(), 0.0);
    hold.reveal();
    assert!(!hold.is_active());
    assert!(!hold.is_warmed());
    assert_eq!(label.opacity(), expected_opacity);
    assert!(!hold.cover_is_visible());

    // Dropping an active RenderHoldOverlay must clear the hold, remove its cover,
    // and restore default child opacity (1.0).
    drop(hold);
    label.set_opacity(1.0);
    let drop_hold = RenderHoldOverlay::new(&overlay, &label);
    let drop_cover = drop_hold.cover().clone();
    assert_eq!(drop_hold.capture(), RenderHoldCapture::Captured);
    assert!(drop_hold.is_active());
    assert_eq!(label.opacity(), 0.0);
    drop(drop_hold);
    assert_eq!(label.opacity(), 1.0);
    assert!(drop_cover.parent().is_none());
    drop(window);
}

#[test]
fn test_adoption_render_hold_dropped_live_child_is_not_kept_alive() {
    ensure_gtk_init();
    let overlay = gtk4::Overlay::new();
    let label = gtk4::Label::new(Some("live"));
    overlay.set_child(Some(&label));
    let hold = RenderHoldOverlay::new(&overlay, &label);
    let weak = label.downgrade();

    overlay.set_child(None::<&gtk4::Widget>);
    drop(label);

    assert!(
        weak.upgrade().is_none(),
        "the hold must not keep its child alive"
    );
    assert!(hold.live_child().is_none());
    assert_eq!(
        hold.capture(),
        RenderHoldCapture::NotReady(gtk_lush_widgets::RenderHoldNotReady::NotMapped)
    );
    hold.clear();
}

#[test]
fn test_adoption_render_hold_non_direct_child_and_preremoved_cover_drop() {
    ensure_gtk_init();
    let app = test_application();
    let root_box = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    let overlay = gtk4::Overlay::new();
    overlay.set_size_request(180, 90);
    let placeholder = gtk4::Label::new(Some("overlay child"));
    overlay.set_child(Some(&placeholder));
    let non_child = gtk4::Label::new(Some("sibling outside overlay"));
    root_box.append(&overlay);
    root_box.append(&non_child);

    let hold = RenderHoldOverlay::new(&overlay, &non_child);
    let window = libadwaita::ApplicationWindow::builder()
        .application(&app)
        .default_width(300)
        .default_height(200)
        .content(&root_box)
        .build();
    present_window(&window);
    wait_until(Duration::from_secs(5), || {
        overlay.is_mapped() && non_child.is_mapped() && overlay.width() > 0 && non_child.width() > 0
    });

    let capture = LogCapture::start();
    assert_eq!(
        hold.capture(),
        RenderHoldCapture::NotReady(gtk_lush_widgets::RenderHoldNotReady::NotDirectChild)
    );
    overlay.remove_overlay(hold.cover());
    drop(hold);
    let criticals: Vec<_> = capture
        .entries()
        .into_iter()
        .filter(|entry| entry.message.contains("CRITICAL") || entry.message.contains("WARNING"))
        .collect();
    assert!(
        criticals.is_empty(),
        "non-direct-child capture and pre-removed cover drop must emit no GTK warnings: {criticals:?}"
    );
    drop(window);
}

#[test]
fn test_adoption_slice_bin_unroot_and_reroot_clears_stale_pending_requests() {
    let fixture = SliceAdoptionFixture::present(1);
    let outer = fixture.adjustment();
    let bin = fixture.bins[0].clone();
    let initial_value = outer.value();

    fixture.lists[0].scroll_to(SLICE_ADOPTION_ROWS - 1, gtk4::ListScrollFlags::NONE, None);
    let saw_pending =
        observed_between_dispatches(Duration::from_secs(5), || bin.outer_request_pending());
    assert!(saw_pending, "scroll_to must queue a pending outer request");

    // Unroot the bin before the pending idle fires; stale pending state must clear
    // and must not move the old outer scroller once events flush.
    let parent_box = bin
        .parent()
        .and_downcast::<gtk4::Box>()
        .expect("bin parent is the content box");
    parent_box.remove(&bin);
    assert!(
        !bin.outer_request_pending(),
        "unroot must clear pending outer request state immediately"
    );
    flush_after_delay(Duration::from_millis(200));
    assert!(
        (outer.value() - initial_value).abs() < SCROLL_TOLERANCE,
        "an unrooted bin's stale request must not move the old outer scroller"
    );

    // Re-root the bin under a fresh scroller and confirm it works cleanly again.
    let new_scroller = gtk4::ScrolledWindow::builder()
        .vexpand(true)
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .child(&bin)
        .build();
    let app = test_application();
    let new_window = libadwaita::ApplicationWindow::builder()
        .application(&app)
        .default_width(420)
        .default_height(600)
        .content(&new_scroller)
        .build();
    present_window(&new_window);
    let new_outer = new_scroller.vadjustment();
    wait_until(Duration::from_secs(10), || {
        new_outer.upper() > f64::from(new_scroller.height())
    });
    flush_after_delay(Duration::from_millis(300));
    assert!(!bin.outer_request_pending());
    let target = SLICE_ADOPTION_ROWS - 1;
    fixture.lists[0].scroll_to(target, gtk4::ListScrollFlags::NONE, None);
    wait_until(Duration::from_secs(5), || new_outer.value() > 0.0);
    drop(new_window);
    drop(fixture.window);
}

#[test]
fn test_adoption_slice_bin_mid_frame_set_child_and_dispose_detach_adjustments() {
    let fixture = SliceAdoptionFixture::present(1);
    let outer = fixture.adjustment();
    let bin = fixture.bins[0].clone();
    let old_list = fixture.lists[0].clone();
    let old_vadj = old_list.vadjustment().expect("list has bin vadjustment");
    let initial_value = outer.value();

    old_list.scroll_to(SLICE_ADOPTION_ROWS - 1, gtk4::ListScrollFlags::NONE, None);
    let saw_pending =
        observed_between_dispatches(Duration::from_secs(5), || bin.outer_request_pending());
    assert!(saw_pending, "scroll_to must queue a pending outer request");

    let replacement = adoption_list(SLICE_ADOPTION_ROWS);
    bin.set_child(Some(&replacement));
    assert!(
        !bin.outer_request_pending(),
        "set_child must clear pending outer request state immediately"
    );
    assert_ne!(
        old_list.vadjustment().as_ref(),
        Some(&old_vadj),
        "old child's vadjustment must be detached on set_child"
    );
    flush_after_delay(Duration::from_millis(200));
    assert!(
        (outer.value() - initial_value).abs() < SCROLL_TOLERANCE,
        "stale request from replaced child must not scroll the outer scroller"
    );

    let rep_vadj = replacement
        .vadjustment()
        .expect("replacement list has bin vadjustment");
    let parent_box = bin
        .parent()
        .and_downcast::<gtk4::Box>()
        .expect("bin parent is content box");
    parent_box.remove(&bin);
    let SliceAdoptionFixture { window, .. } = fixture;
    drop(parent_box);
    // Explicitly dispose `bin` deterministically (GtkWidget disposal on
    // unparented widgets in tests uses `run_dispose()`).
    // SAFETY: `bin` is unparented and disposed once for this test assertion.
    unsafe { bin.run_dispose() };
    drop(bin);
    window.destroy();
    drop(window);
    flush_events();
    assert_ne!(
        replacement.vadjustment().as_ref(),
        Some(&rep_vadj),
        "dispose must detach bin adjustments from GtkScrollable child"
    );

    // Also confirm a standalone ViewportSliceBin has no reference cycles.
    let standalone_list = adoption_list(10);
    let standalone_bin = ViewportSliceBin::with_child(&standalone_list);
    let weak_standalone = standalone_bin.downgrade();
    drop(standalone_bin);
    assert!(
        weak_standalone.upgrade().is_none(),
        "ViewportSliceBin must finalize without reference cycles"
    );
}

#[test]
fn test_adoption_slice_bin_follows_outer_vadjustment_replacement() {
    let fixture = SliceAdoptionFixture::present(1);
    let bin = &fixture.bins[0];
    let replacement = gtk4::Adjustment::new(0.0, 0.0, 100.0, 1.0, 10.0, 100.0);
    fixture.scroller.set_vadjustment(Some(&replacement));
    flush_after_delay(Duration::from_millis(200));

    let bottom = (replacement.upper() - replacement.page_size()).max(0.0);
    assert!(bottom > 0.0, "replacement adjustment must inherit range");
    let target_label = format!("row {:04}", SLICE_ADOPTION_ROWS - 5);
    let allocs_before = bin.allocation_count();
    replacement.set_value(bottom);
    let reached_bottom = wait_until_or_false(Duration::from_secs(5), || {
        mapped_row_with_label(&fixture.lists[0], &target_label)
            .is_some_and(|row| fixture.fully_visible(&row))
    });
    assert!(
        reached_bottom,
        "ViewportSliceBin must watch outer notify::vadjustment and re-slice on the new adjustment"
    );
    assert!(
        bin.allocation_count() > allocs_before,
        "replacing outer vadjustment and scrolling must allocate the slice bin"
    );
    drop(fixture.window);
}

#[test]
fn test_adoption_slice_bin_overscan_and_outer_property_validation() {
    let fixture = SliceAdoptionFixture::present(1);
    let bin = &fixture.bins[0];
    let overscan_notifies = Rc::new(Cell::new(0u32));
    bin.connect_notify_local(Some("overscan"), {
        let count = Rc::clone(&overscan_notifies);
        move |_, _| count.set(count.get() + 1)
    });

    let capture = LogCapture::start();
    bin.set_overscan(-12.0);
    bin.set_overscan(f64::NAN);
    bin.set_overscan(f64::INFINITY);
    bin.set_overscan(f64::NEG_INFINITY);
    assert_eq!(bin.overscan(), 0.0);
    assert_eq!(
        overscan_notifies.get(),
        0,
        "clamping negative or rejecting non-finite overscan at 0.0 must not emit spurious notify"
    );

    bin.set_overscan(64.0);
    assert_eq!(bin.overscan(), 64.0);
    assert_eq!(overscan_notifies.get(), 1);
    flush_after_delay(Duration::from_millis(150));

    bin.set_overscan(-3.0);
    assert_eq!(bin.overscan(), 0.0);
    assert_eq!(overscan_notifies.get(), 2);

    let outer_notifies = Rc::new(Cell::new(0u32));
    bin.connect_notify_local(Some("outer-scrolled-window"), {
        let count = Rc::clone(&outer_notifies);
        move |_, _| count.set(count.get() + 1)
    });
    bin.set_outer_scrolled_window(Some(&fixture.scroller));
    assert_eq!(outer_notifies.get(), 1);
    bin.set_outer_scrolled_window(Some(&fixture.scroller));
    assert_eq!(
        outer_notifies.get(),
        1,
        "setting identical outer-scrolled-window must short-circuit without notify"
    );

    let warnings: Vec<_> = capture
        .entries()
        .into_iter()
        .filter(|entry| entry.message.contains("CRITICAL") || entry.message.contains("WARNING"))
        .collect();
    assert!(
        warnings.is_empty(),
        "overscan validation and outer property checks must emit no warnings: {warnings:?}"
    );
    drop(fixture.window);
}

#[test]
fn test_adoption_slice_bin_second_allocate_reconfigure_settle_does_not_scroll_outer() {
    use synthetic_scrollable::SyntheticScrollable;

    ensure_gtk_init();
    let app = test_application();
    let header = gtk4::Label::new(Some("section"));
    header.set_height_request(SLICE_ADOPTION_HEADER_HEIGHT);
    let child = SyntheticScrollable::new(400, 200);
    let bin = ViewportSliceBin::with_child(&child);
    let content = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    content.append(&header);
    content.append(&bin);
    let scroller = gtk4::ScrolledWindow::builder()
        .vexpand(true)
        .hscrollbar_policy(gtk4::PolicyType::Never)
        .child(&content)
        .build();
    let window = libadwaita::ApplicationWindow::builder()
        .application(&app)
        .default_width(420)
        .default_height(600)
        .content(&scroller)
        .build();
    present_window(&window);
    let outer = scroller.vadjustment();
    wait_until(Duration::from_secs(10), || {
        outer.upper() > f64::from(scroller.height())
    });
    outer.set_value(1_000.0);
    flush_after_delay(Duration::from_millis(300));

    // Arm a 2px settle within a 400px (10-row) geometry correction for the
    // second `child.allocate` triggered by an outer scroll (`emitted == true`).
    let corrections_before = bin.correction_count();
    child.arm_second_allocate_settle(10, 2.0);
    outer.set_value(1_200.0);
    let landed = wait_until_or_false(Duration::from_secs(5), || {
        child.known_rows() == 210 && !bin.outer_request_pending()
    });
    assert!(
        landed,
        "second child.allocate reconfigure settle did not settle: known_rows={}, outer_request_pending={}, corrections={}, outer={}",
        child.known_rows(),
        bin.outer_request_pending(),
        bin.correction_count(),
        outer.value()
    );
    assert_eq!(child.known_rows(), 210);
    assert!(
        bin.correction_count() > corrections_before,
        "second child.allocate reconfigure settle must actually run and be written back/deferred"
    );
    let settled: Vec<f64> = (0..6)
        .map(|_| {
            flush_after_delay(Duration::from_millis(80));
            outer.value()
        })
        .collect();
    assert!(
        settled
            .iter()
            .all(|value| (*value - 1_200.0).abs() < SCROLL_TOLERANCE),
        "a reconfigure settle inside the second child.allocate must not scroll the outer scroller away from 1200.0; saw {settled:?}"
    );
    drop(window);
}

// --- gtk-lush-viewport: adjustment page-size and value observation ----------

fn viewport_adjustment(page_size: f64) -> gtk4::Adjustment {
    gtk4::Adjustment::new(0.0, 0.0, 1_000.0, 1.0, 10.0, page_size)
}

#[test]
fn test_adoption_viewport_observer_filters_unchanged_page_size() {
    ensure_gtk_init();
    let hadjustment = viewport_adjustment(100.0);
    let vadjustment = viewport_adjustment(200.0);
    let calls = Rc::new(Cell::new(0));
    let observed_calls = Rc::clone(&calls);
    let _observer = ViewportObserver::new(
        &hadjustment,
        &vadjustment,
        move |_| observed_calls.set(observed_calls.get() + 1),
        |_| {},
    );

    hadjustment.set_page_size(100.25);
    hadjustment.set_page_size(150.0);

    assert_eq!(calls.get(), 1);
}

#[test]
fn test_adoption_viewport_observer_accumulates_sub_epsilon_page_size_steps() {
    ensure_gtk_init();
    let hadjustment = viewport_adjustment(100.0);
    let vadjustment = viewport_adjustment(200.0);
    let calls = Rc::new(Cell::new(0));
    let previous = Rc::new(Cell::new(0.0));
    let observed_calls = Rc::clone(&calls);
    let observed_previous = Rc::clone(&previous);
    let _observer = ViewportObserver::new(
        &hadjustment,
        &vadjustment,
        move |change| {
            observed_calls.set(observed_calls.get() + 1);
            observed_previous.set(change.previous_page_size());
        },
        |_| {},
    );

    hadjustment.set_page_size(100.25);
    hadjustment.set_page_size(100.6);

    assert_eq!(calls.get(), 1);
    assert_eq!(previous.get(), 100.0);
}

#[test]
fn test_adoption_viewport_observer_reports_axis_and_previous_size() {
    ensure_gtk_init();
    let hadjustment = viewport_adjustment(100.0);
    let vadjustment = viewport_adjustment(200.0);
    let axis = Rc::new(Cell::new(None));
    let previous = Rc::new(Cell::new(0.0));
    let observed_axis = Rc::clone(&axis);
    let observed_previous = Rc::clone(&previous);
    let _observer = ViewportObserver::new(
        &hadjustment,
        &vadjustment,
        move |change| {
            observed_axis.set(Some(change.axis()));
            observed_previous.set(change.previous_page_size());
        },
        |_| {},
    );

    vadjustment.set_page_size(225.0);

    assert_eq!(axis.get(), Some(ViewportAxis::Vertical));
    assert_eq!(previous.get(), 200.0);
}

#[test]
fn test_adoption_viewport_observer_disconnects_on_drop() {
    ensure_gtk_init();
    let hadjustment = viewport_adjustment(100.0);
    let vadjustment = viewport_adjustment(200.0);
    let calls = Rc::new(Cell::new(0));
    {
        let observed_calls = Rc::clone(&calls);
        let observer = ViewportObserver::new(
            &hadjustment,
            &vadjustment,
            move |_| observed_calls.set(observed_calls.get() + 1),
            |_| {},
        );
        assert_eq!(observer.len(), 4);
    }

    hadjustment.set_page_size(140.0);

    assert_eq!(calls.get(), 0);
}

#[test]
fn test_adoption_viewport_value_change_reports_rest_state() {
    ensure_gtk_init();
    let hadjustment = viewport_adjustment(100.0);
    let vadjustment = viewport_adjustment(200.0);
    let rests_at_lower = Rc::new(Cell::new(true));
    let observed_rest = Rc::clone(&rests_at_lower);
    let _observer = ViewportObserver::new(
        &hadjustment,
        &vadjustment,
        |_| {},
        move |change| observed_rest.set(change.rests_at_lower()),
    );

    vadjustment.set_value(50.0);

    assert!(!rests_at_lower.get());
}

#[test]
fn test_adoption_clipbin_max_width_caps_wide_child_and_restores_unbounded() {
    ensure_gtk_init();
    let child = gtk4::Label::new(Some(
        "A_very_long_single_token_child_without_wrapping_to_force_large_natural_width_past_max_width_ceiling_1234567890",
    ));
    let bin = ClipBin::with_child(&child);
    assert_eq!(bin.max_width(), gtk_lush_widgets::UNBOUNDED_MAX_WIDTH);
    assert_eq!(bin.property::<i32>("max-width"), -1);

    let (_, unbounded_nat, _, _) = bin.measure(gtk4::Orientation::Horizontal, -1);
    assert!(
        unbounded_nat > 200,
        "test prerequisite: child must measure wider than cap ({unbounded_nat})"
    );

    let notify_count = Rc::new(Cell::new(0u32));
    let count_ref = Rc::clone(&notify_count);
    bin.connect_notify_local(Some("max-width"), move |_, _| {
        count_ref.set(count_ref.get() + 1);
    });

    bin.set_max_width(120);
    assert_eq!(bin.max_width(), 120);
    assert_eq!(notify_count.get(), 1);
    let (capped_min, capped_nat, _, _) = bin.measure(gtk4::Orientation::Horizontal, -1);
    assert_eq!(capped_min, 0);
    assert_eq!(capped_nat, 120);

    // Repeating same value emits no duplicate notify.
    bin.set_max_width(120);
    assert_eq!(notify_count.get(), 1);

    // Negative values normalize to UNBOUNDED_MAX_WIDTH (-1) and restore child natural width.
    bin.set_max_width(-50);
    assert_eq!(bin.max_width(), -1);
    assert_eq!(notify_count.get(), 2);
    let (_, restored_nat, _, _) = bin.measure(gtk4::Orientation::Horizontal, -1);
    assert_eq!(restored_nat, unbounded_nat);
}

#[test]
fn test_adoption_clipbin_max_width_smaller_than_child_min_emits_no_warnings() {
    ensure_gtk_init();
    let capture = LogCapture::start();

    let min_child = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    min_child.set_width_request(220);

    let bin = ClipBin::with_child(&min_child);
    bin.set_max_width(90);
    bin.set_hexpand(false);

    let other = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    other.set_hexpand(true);

    let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    row.append(&other);
    row.append(&bin);

    let window = gtk4::Window::builder()
        .default_width(600)
        .default_height(200)
        .child(&row)
        .build();
    window.present();
    wait_until(std::time::Duration::from_secs(2), || {
        bin.is_mapped() && bin.width() > 0
    });
    crate::common::wait_for_painted_frame(&window);

    assert!(
        bin.width() <= 90,
        "ClipBin inside horizontal Box must stay within max-width=90 (got {})",
        bin.width()
    );
    let (_, nat_v, _, _) = bin.measure(gtk4::Orientation::Vertical, 90);
    assert!(nat_v >= 0);

    let criticals: Vec<_> = capture
        .entries()
        .into_iter()
        .filter(|entry| {
            entry.message.contains("CRITICAL")
                || entry.message.contains("WARNING")
                || entry.message.contains("Allocation")
        })
        .collect();
    assert!(
        criticals.is_empty(),
        "ClipBin max-width < child_min_w must emit no GTK size-request/allocation warnings: {criticals:?}"
    );
    window.close();
}
