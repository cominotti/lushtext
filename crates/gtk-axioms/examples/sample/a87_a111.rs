// SPDX-License-Identifier: MIT OR Apache-2.0

//! Interactive builders for `a87_a111`.

pub(super) mod a87 {
    //! Sample for A87: time 256 single appends, and one 256-item splice, to a
    //! store under a list view at two store sizes, with the list unparented,
    //! under an invisible scrolled window, and presented. No state grows with
    //! the store; on the presented list one splice costs a fraction of the
    //! single appends.

    use crate::support;
    use std::cell::RefCell;
    use std::fmt::Write as _;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a87::{
        APPENDS, ListState, SIZES, time_one_splice, time_single_appends,
    };

    pub(crate) fn build(ui: &support::SampleUi) {
        let note = gtk4::Label::new(Some(&format!(
            "Times {APPENDS} single appends at {SIZES:?} rows in each list state."
        )));
        note.set_wrap(true);
        ui.set_fixture(&note);
        let readout = Rc::new(RefCell::new(String::from("press the button")));
        {
            let readout = Rc::clone(&readout);
            ui.add_control("Measure", move || {
                let mut text = String::new();
                for state in [
                    ListState::Unparented,
                    ListState::HiddenInPresentedWindow,
                    ListState::Presented,
                ] {
                    let costs: Vec<u128> = SIZES
                        .iter()
                        .map(|rows| time_single_appends(*rows, state).as_micros())
                        .collect();
                    let splices: Vec<u128> = SIZES
                        .iter()
                        .map(|rows| time_one_splice(*rows, state).as_micros())
                        .collect();
                    let _ = writeln!(
                        text,
                        "{state:?}: appends {costs:?} us, one splice {splices:?} us"
                    );
                }
                *readout.borrow_mut() = text;
            });
        }
        ui.set_readout(move || readout.borrow().clone());
    }
}

pub(super) mod a88 {
    //! Sample for A88: splice a 256-row batch at the end of an expanded row's
    //! child store under a presented tree list, at two store sizes. The cost
    //! follows the batch, not the store.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a88::{BATCH, SIZES, time_end_batch};

    pub(crate) fn build(ui: &support::SampleUi) {
        let note = gtk4::Label::new(Some(&format!(
            "Splices {BATCH} rows at the end of child stores of {SIZES:?} rows."
        )));
        note.set_wrap(true);
        ui.set_fixture(&note);
        let readout = Rc::new(RefCell::new(String::from("press the button")));
        {
            let readout = Rc::clone(&readout);
            ui.add_control("Measure", move || {
                let costs: Vec<String> = SIZES
                    .iter()
                    .map(|rows| {
                        let (cost, items) = time_end_batch(*rows);
                        format!("{rows} rows: {} us ({items} flattened)", cost.as_micros())
                    })
                    .collect();
                *readout.borrow_mut() = costs.join("\n");
            });
        }
        ui.set_readout(move || readout.borrow().clone());
    }
}

pub(super) mod a89 {
    //! Sample for A89: expand the last row of a flattened tree of two sizes. The
    //! cost follows the children added, not the row's position.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a89::{CHILDREN, SIZES, time_tail_expansion};

    pub(crate) fn build(ui: &support::SampleUi) {
        let note = gtk4::Label::new(Some(&format!(
            "Expands the tail rows ({CHILDREN} children each) of trees of {SIZES:?} rows."
        )));
        note.set_wrap(true);
        ui.set_fixture(&note);
        let readout = Rc::new(RefCell::new(String::from("press the button")));
        {
            let readout = Rc::clone(&readout);
            ui.add_control("Measure", move || {
                let costs: Vec<String> = SIZES
                    .iter()
                    .map(|rows| {
                        format!(
                            "{rows} rows: {} us",
                            time_tail_expansion(*rows).0.as_micros()
                        )
                    })
                    .collect();
                *readout.borrow_mut() = costs.join("\n");
            });
        }
        ui.set_readout(move || readout.borrow().clone());
    }
}

pub(super) mod a90 {
    //! Sample for A90: reveal a list view whose scrolled window was invisible,
    //! over models of two sizes. The cost follows the realized rows, not the
    //! model.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a90::{SIZES, time_first_reveal};

    pub(crate) fn build(ui: &support::SampleUi) {
        let note = gtk4::Label::new(Some(&format!(
            "Reveals list views over {SIZES:?} rows in a separate window."
        )));
        note.set_wrap(true);
        ui.set_fixture(&note);
        let readout = Rc::new(RefCell::new(String::from("press the button")));
        {
            let readout = Rc::clone(&readout);
            ui.add_control("Measure", move || {
                let costs: Vec<String> = SIZES
                    .iter()
                    .map(|rows| {
                        let (cost, realized) = time_first_reveal(*rows);
                        format!("{rows} rows: {} us, {realized} realized", cost.as_micros())
                    })
                    .collect();
                *readout.borrow_mut() = costs.join("\n");
            });
        }
        ui.set_readout(move || readout.borrow().clone());
    }
}

pub(super) mod a91 {
    //! Sample for A91: collapse a row expanded over child stores of two sizes,
    //! under a presented tree list. The cost follows the children removed.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a91::{SIZES, time_collapse};

    pub(crate) fn build(ui: &support::SampleUi) {
        let note = gtk4::Label::new(Some(&format!(
            "Collapses a row expanded over child stores of {SIZES:?} rows."
        )));
        note.set_wrap(true);
        ui.set_fixture(&note);
        let readout = Rc::new(RefCell::new(String::from("press the button")));
        {
            let readout = Rc::clone(&readout);
            ui.add_control("Measure", move || {
                let costs: Vec<String> = SIZES
                    .iter()
                    .map(|rows| {
                        format!("{rows} children: {} us", time_collapse(*rows).0.as_micros())
                    })
                    .collect();
                *readout.borrow_mut() = costs.join("\n");
            });
        }
        ui.set_readout(move || readout.borrow().clone());
    }
}

pub(super) mod a92 {
    //! Sample for A92: repopulate a presented `AdwSidebar` with 512 and 16,384
    //! items and count the row widgets it built; every item gets one.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a92::{SIZES, time_repopulate};

    pub(crate) fn build(ui: &support::SampleUi) {
        let note = gtk4::Label::new(Some(&format!(
            "Repopulates an AdwSidebar with {SIZES:?} items and counts its rows."
        )));
        note.set_wrap(true);
        ui.set_fixture(&note);
        let readout = Rc::new(RefCell::new(String::from("press the button")));
        {
            let readout = Rc::clone(&readout);
            ui.add_control("Measure", move || {
                let text = SIZES
                    .iter()
                    .map(|rows| {
                        let (cost, built) = time_repopulate(*rows);
                        format!("{rows} items: {built} rows in {} us", cost.as_micros())
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                *readout.borrow_mut() = text;
            });
        }
        ui.set_readout(move || readout.borrow().clone());
    }
}

pub(super) mod a93 {
    //! Sample for A93: publish 512 and 131,072 rows into a presented, sectioned
    //! list over a lazy model, in one emission and as remove-then-add, and count
    //! the model calls each publish makes.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a93::{Publish, SIZES, fresh_items_keep_working, time_publish};

    pub(crate) fn build(ui: &support::SampleUi) {
        let note = gtk4::Label::new(Some(&format!(
            "Publishes {SIZES:?} rows into a lazy sectioned list and counts get_item calls."
        )));
        note.set_wrap(true);
        ui.set_fixture(&note);
        let readout = Rc::new(RefCell::new(String::from("press the button")));
        {
            let readout = Rc::clone(&readout);
            ui.add_control("Measure", move || {
                let mut lines = Vec::new();
                for publish in [Publish::OneStep, Publish::RemoveThenAdd] {
                    for rows in SIZES {
                        let (cost, items, sections) = time_publish(rows, publish);
                        lines.push(format!(
                            "{publish:?} {rows} rows: {} us, {items} get_item, {sections} get_section",
                            cost.as_micros()
                        ));
                    }
                }
                lines.push(format!(
                    "fresh items accepted: {}",
                    fresh_items_keep_working(SIZES[1])
                ));
                *readout.borrow_mut() = lines.join("\n");
            });
        }
        ui.set_readout(move || readout.borrow().clone());
    }
}

pub(super) mod a94 {
    //! Sample for A94: a sectioned list's headers are not focusable, and focus
    //! moves from a section's last row to the next section's first row.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a94::observe_headers;

    pub(crate) fn build(ui: &support::SampleUi) {
        let note = gtk4::Label::new(Some(
            "Builds a sectioned list, then moves focus down across a section boundary.",
        ));
        note.set_wrap(true);
        ui.set_fixture(&note);
        let readout = Rc::new(RefCell::new(String::from("press the button")));
        {
            let readout = Rc::clone(&readout);
            ui.add_control("Observe", move || {
                let (headers, focusable, role, focused) = observe_headers();
                *readout.borrow_mut() = format!(
                    "{headers} headers, {focusable} focusable, role {role}, focus after Down: {}",
                    focused.unwrap_or_default()
                );
            });
        }
        ui.set_readout(move || readout.borrow().clone());
    }
}

pub(super) mod a95 {
    //! Sample for A95: select and scroll to the last row of 16,384 and 131,072
    //! (and of 262,144 and 1,048,576 when slow probes are included), and count the
    //! model calls each makes.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a95::{SIZES, SLOW_SIZES, time_select_far};
    use gtk_lush_axioms::include_slow_probes;

    fn sizes() -> Vec<u32> {
        let mut sizes = SIZES.to_vec();
        if include_slow_probes() {
            sizes.extend(SLOW_SIZES);
        }
        sizes
    }

    pub(crate) fn build(ui: &support::SampleUi) {
        let sizes = sizes();
        let note = gtk4::Label::new(Some(&format!(
            "Selects and scrolls to the last of {sizes:?} rows."
        )));
        note.set_wrap(true);
        ui.set_fixture(&note);
        let readout = Rc::new(RefCell::new(String::from("press the button")));
        {
            let readout = Rc::clone(&readout);
            ui.add_control("Measure", move || {
                let text = sizes
                    .iter()
                    .map(|rows| {
                        let (cost, items) = time_select_far(*rows);
                        format!("{rows} rows: {} us, {items} get_item", cost.as_micros())
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                *readout.borrow_mut() = text;
            });
        }
        ui.set_readout(move || readout.borrow().clone());
    }
}

pub(super) mod a96 {
    //! Sample for A96: a natural-height lazy list over 512 and 131,072 items,
    //! presented and republished; count the model calls each makes.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a96::{MAX_CONTENT_HEIGHT, SIZES, run};

    pub(crate) fn build(ui: &support::SampleUi) {
        let note = gtk4::Label::new(Some(&format!(
            "Presents a lazy list in a natural-height scroller (max {MAX_CONTENT_HEIGHT} px) over \
             {SIZES:?} items and republishes it."
        )));
        note.set_wrap(true);
        ui.set_fixture(&note);
        let readout = Rc::new(RefCell::new(String::from("press the button")));
        {
            let readout = Rc::clone(&readout);
            ui.add_control("Measure", move || {
                let text = SIZES
                    .iter()
                    .map(|items| {
                        let figures = run(*items);
                        format!(
                            "{items} items: present {} get_item; publish {} us, {} get_item; \
                             height {} px",
                            figures.present_items,
                            figures.publish.as_micros(),
                            figures.publish_items,
                            figures.scroller_height
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                *readout.borrow_mut() = text;
            });
        }
        ui.set_readout(move || readout.borrow().clone());
    }
}

pub(super) mod a97 {
    //! Sample for A97: a search entry with a capture-phase key logger. Press
    //! Escape with and without text, tap Backspace, and hold it on the empty
    //! entry: the log shows the stop-search count, the text each press saw, and
    //! the held key's repeated presses before its one release.

    use crate::support;
    use gtk_lush_axioms::fixtures::a97::{Seen, entry_fixture};

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = entry_fixture();
        ui.set_fixture(&fixture.entry);
        {
            let seen = fixture.seen.clone();
            ui.add_control("Clear the log", move || seen.borrow_mut().clear());
        }
        let seen = fixture.seen.clone();
        let stops = fixture.stops;
        ui.set_readout(move || {
            let events = seen
                .borrow()
                .iter()
                .map(|event| match event {
                    Seen::Press(key, text) => format!("press {key:?} on {text:?}"),
                    Seen::Release(key) => format!("release {key:?}"),
                })
                .collect::<Vec<_>>()
                .join("\n");
            format!("stop-search: {}\n{events}", stops.borrow())
        });
    }
}

pub(super) mod a98 {
    //! Sample for A98: a property-less tag over some lines of a view. Tag a
    //! line, insert lines above it, type, and undo: the readout lists the tagged
    //! lines and whether the buffer can undo. The view never relayouts or
    //! changes how the text looks, and undo only ever reverts text.

    use crate::support;
    use gtk4::prelude::*;

    use gtk_lush_axioms::fixtures::a98::{bookkeeping_tag, numbered_lines, tag_line, tagged_lines};

    pub(crate) fn build(ui: &support::SampleUi) {
        let buffer = sourceview5::Buffer::new(None);
        buffer.begin_irreversible_action();
        buffer.set_text(&numbered_lines(40));
        buffer.end_irreversible_action();
        let tag = bookkeeping_tag(&buffer, "a98-sample");
        let view = sourceview5::View::with_buffer(&buffer);
        let scrolled = gtk4::ScrolledWindow::builder().child(&view).build();
        ui.set_fixture(&scrolled);
        {
            let (buffer, tag) = (buffer.clone(), tag.clone());
            ui.add_control("Tag the caret's line", move || {
                let line = buffer.iter_at_mark(&buffer.get_insert()).line();
                tag_line(&buffer, &tag, line);
            });
        }
        {
            let buffer = buffer.clone();
            ui.add_control("Insert two lines at the top", move || {
                buffer.insert(&mut buffer.start_iter(), "new\nnew\n");
            });
        }
        {
            let buffer = buffer.clone();
            ui.add_control("Undo", move || {
                buffer.undo();
            });
        }
        ui.set_readout(move || {
            format!(
                "tagged lines: {:?}\ncan undo: {}",
                tagged_lines(&buffer, &tag),
                buffer.can_undo()
            )
        });
    }
}

pub(super) mod a99 {
    //! Sample for A99: a view with a source map, lines 200-259 hidden. The
    //! readout sweeps `line_at_y` over every pixel row of the map's document and
    //! reports whether it stayed monotone and whether a hidden line came back.

    use crate::support;
    use gtk4::prelude::*;

    use gtk_lush_axioms::fixtures::a99::{HIDDEN, MapFixture, SWEEP_LINES, sweep};

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = MapFixture::new(SWEEP_LINES);
        fixture.hide_lines(HIDDEN);
        ui.set_fixture(&fixture.root);
        {
            let buffer = fixture.buffer.clone();
            ui.add_control("Reveal the hidden lines", move || {
                let (start, end) = buffer.bounds();
                buffer.remove_all_tags(&start, &end);
            });
        }
        ui.set_readout(move || {
            let lines = sweep(&fixture);
            let monotone = lines
                .array_windows()
                .all(|[earlier, later]| earlier <= later);
            let hidden = lines
                .iter()
                .filter(|line| (HIDDEN.0..HIDDEN.1).contains(line))
                .count();
            format!(
                "rows swept: {}\nmonotone: {monotone}\nhidden lines returned: {hidden}",
                lines.len()
            )
        });
    }
}

pub(super) mod a100 {
    //! Sample for A100: a 262,144-line buffer whose last line holds the only
    //! "needle". The readout shows the occurrence count (-1 while the scan runs)
    //! and how long one `forward` from the start takes now: milliseconds before
    //! the scan ends, microseconds after. "Edit" inserts a character and sends
    //! the count back to -1 until the rescan ends.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk4::prelude::*;

    use gtk_lush_axioms::fixtures::a100::{forward_from_start_us, needle_search, sparse_buffer};

    pub(crate) fn build(ui: &support::SampleUi) {
        let buffer = sparse_buffer(gtk_lush_axioms::fixtures::a100::SPARSE_LINES);
        let context = Rc::new(RefCell::new(needle_search(&buffer)));
        let view = sourceview5::View::with_buffer(&buffer);
        let scrolled = gtk4::ScrolledWindow::builder().child(&view).build();
        ui.set_fixture(&scrolled);
        {
            let (buffer, context) = (buffer.clone(), context.clone());
            ui.add_control("New search (unscanned)", move || {
                *context.borrow_mut() = needle_search(&buffer);
            });
        }
        {
            ui.add_control("Edit near the top", move || {
                if let Some(mut at) = buffer.iter_at_line(10) {
                    buffer.insert(&mut at, "x");
                }
            });
        }
        ui.set_readout(move || {
            let context = context.borrow();
            let count = context.occurrences_count();
            let (line, us) = forward_from_start_us(&context);
            format!("occurrences-count: {count}\nforward from start: line {line:?} in {us} µs")
        });
    }
}

pub(super) mod a101 {
    //! Sample for A101: a view and its source map, with an orange strip overlaid
    //! on the map's right edge. Scroll the view: the map follows, and the strip's
    //! draw count does not move. "Queue a draw" redraws it once.

    use crate::support;
    use gtk4::prelude::*;

    use gtk_lush_axioms::fixtures::a101::OverlaidMap;

    pub(crate) fn build(ui: &support::SampleUi) {
        let overlaid = OverlaidMap::new();
        ui.set_fixture(&overlaid.fixture.root);
        {
            let strip = overlaid.strip.clone();
            ui.add_control("Queue a draw", move || strip.queue_draw());
        }
        {
            let overlaid = overlaid.clone();
            ui.add_control("Scroll to the middle", move || {
                overlaid.scroll_editor_to(0.5);
            });
        }
        ui.set_readout(move || {
            format!(
                "strip draws: {}\nmap scroll value: {:.0}",
                overlaid.draws.get(),
                overlaid.map_value()
            )
        });
    }
}

pub(super) mod a102 {
    //! Sample for A102: a 262,144-line buffer whose last line holds the only
    //! "needle". Each button starts a fresh, unscanned search and walks it with
    //! `forward_async`, from the start or from a hundred lines before the match;
    //! the readout shows the line found, the wall time and the longest dispatch.

    use crate::support;
    use std::cell::Cell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a100::{SPARSE_LINES, needle_search, sparse_buffer};
    use gtk_lush_axioms::fixtures::a102::{AsyncWalk, walk_async};

    pub(crate) fn build(ui: &support::SampleUi) {
        let buffer = sparse_buffer(SPARSE_LINES);
        let view = sourceview5::View::with_buffer(&buffer);
        let scrolled = gtk4::ScrolledWindow::builder().child(&view).build();
        ui.set_fixture(&scrolled);
        let last: Rc<Cell<AsyncWalk>> = Rc::new(Cell::new(AsyncWalk::default()));
        let last_line = i32::try_from(SPARSE_LINES - 1).unwrap_or(i32::MAX);
        {
            let (buffer, last) = (buffer.clone(), last.clone());
            ui.add_control("Walk from the start", move || {
                last.set(walk_async(&needle_search(&buffer), 0));
            });
        }
        {
            let last = last.clone();
            ui.add_control("Walk from near the match", move || {
                last.set(walk_async(&needle_search(&buffer), last_line - 100));
            });
        }
        ui.set_readout(move || {
            let walk = last.get();
            format!(
                "line {:?}\nwall time {} µs\nlongest dispatch {} µs",
                walk.line, walk.elapsed_us, walk.worst_dispatch_us
            )
        });
    }
}

pub(super) mod a103 {
    //! Sample for A103: a view and its source map, with a rule that moves the
    //! slider's margins while the map carries a class. Each button resizes the
    //! map, resizes its slider, or toggles that class, lets frames draw, and shows
    //! how many "Trying to snapshot GtkSourceMapSlider … without a current
    //! allocation" warnings they logged. On GtkSourceView 5.22 the slider resize
    //! and the class toggle log; before 5.22 nothing does.

    use crate::support;
    use std::cell::Cell;
    use std::rc::Rc;

    use gtk4::prelude::*;

    use gtk_lush_axioms::fixtures::a103::{
        LINES, MapFixture, Queued, install_margin_rule, queue_and_count,
    };

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = Rc::new(MapFixture::new(LINES));
        let _provider = install_margin_rule(&fixture.map.display());
        ui.set_fixture(&fixture.root);
        let last: Rc<Cell<Option<(Queued, usize)>>> = Rc::new(Cell::new(None));
        for (label, queued) in [
            ("Resize the map", Queued::Map),
            ("Resize the slider", Queued::Slider),
            ("Toggle the slider margin class", Queued::SliderMarginClass),
        ] {
            let (fixture, last) = (fixture.clone(), last.clone());
            ui.add_control(label, move || {
                last.set(Some((queued, queue_and_count(&fixture, queued))));
            });
        }
        ui.set_readout(move || match last.get() {
            Some((queued, warnings)) => format!("{queued:?}: {warnings} slider warning(s)"),
            None => "press a button".to_owned(),
        });
    }
}

pub(super) mod a104 {
    //! Sample for A104: a numbered list outside a scroller. Each button measures
    //! the list's width for a height (none, its minimum, or zero) and shows the
    //! width and how many "Trying to measure GtkListView … for height of H, but it
    //! needs at least N" warnings it logged. On GTK 4.24 the zero-height measure
    //! logs; before 4.24 none does.

    use crate::support;
    use std::cell::Cell;
    use std::rc::Rc;

    use gtk4::prelude::*;

    use gtk_lush_axioms::fixtures::HostedList;
    use gtk_lush_axioms::fixtures::a104::width_for_height;

    pub(crate) fn build(ui: &support::SampleUi) {
        let hosted = HostedList::new();
        ui.set_fixture(&hosted.host);
        let last: Rc<Cell<Option<(i32, i32, usize)>>> = Rc::new(Cell::new(None));
        for (label, height) in [
            ("Width for no height", Some(-1)),
            ("Width for its minimum height", None),
            ("Width for height 0", Some(0)),
        ] {
            let (list, last) = (hosted.list.clone(), last.clone());
            ui.add_control(label, move || {
                let height = height
                    .unwrap_or_else(|| list.measure(gtk4::Orientation::Vertical, list.width()).0);
                let (width, warnings) = width_for_height(&list, height);
                last.set(Some((height, width, warnings)));
            });
        }
        let list = hosted.list;
        ui.set_readout(move || {
            let mode = list.request_mode();
            match last.get() {
                Some((height, width, warnings)) => format!(
                    "request mode {mode:?}\nheight {height}: width {width}, {warnings} warning(s)"
                ),
                None => format!("request mode {mode:?}"),
            }
        });
    }
}

pub(super) mod a105 {
    //! Sample for A105: a drawing area whose frames are stamped when they begin.
    //! "Request a redraw" queues one and shows when it was requested, when its
    //! frame began, the frame time and the presentation. On GTK 4.24 the frame
    //! time can precede the request; before 4.24 it never does.

    use crate::support;
    use std::cell::Cell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a105::{DrawnRequest, StampedArea};

    pub(crate) fn build(ui: &support::SampleUi) {
        let stamped = Rc::new(StampedArea::new());
        ui.set_fixture(&stamped.area);
        let last: Rc<Cell<Option<DrawnRequest>>> = Rc::new(Cell::new(None));
        let hooked = Rc::new(Cell::new(false));
        {
            let last = last.clone();
            ui.add_control("Request a redraw", move || {
                if !hooked.replace(true) {
                    stamped.hook();
                }
                last.set(stamped.request());
            });
        }
        ui.set_readout(move || match last.get() {
            Some(drawn) => format!(
                "frame began {} µs after the request\nframe time {} µs from the request\npresented {} µs after it",
                drawn.began_us - drawn.requested_us,
                drawn.frame_time_us - drawn.requested_us,
                drawn.presentation_us - drawn.requested_us,
            ),
            None => "press the button".to_owned(),
        });
    }
}

pub(super) mod a106 {
    //! Sample for A106: a view and its source map. Each button gives the view an
    //! end-of-document bottom margin, gives the map none, the same margin copied,
    //! or the margin scaled by the map's text scale, scrolls the view to the middle
    //! and shows how far the slider's top sits from the map's drawing of the
    //! view's first visible line. On GtkSourceView 5.22 the copied margin moves
    //! the slider off the visible text; before 5.22 it does not.

    use crate::support;
    use std::cell::Cell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a106::{LINES, MapFixture, MapMargin, slider_offset};

    /// The last round: the margin and the slider's offset from the text, if any.
    type LastRound = Option<(MapMargin, Option<i32>)>;

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = Rc::new(MapFixture::new(LINES));
        ui.set_fixture(&fixture.root);
        let last: Rc<Cell<LastRound>> = Rc::new(Cell::new(None));
        for (label, margin) in [
            ("No margins", MapMargin::None),
            ("Copy the bottom margin", MapMargin::Copied),
            ("Scale the bottom margin", MapMargin::Scaled),
        ] {
            let (fixture, last) = (fixture.clone(), last.clone());
            ui.add_control(label, move || {
                last.set(Some((margin, slider_offset(&fixture, margin))));
            });
        }
        ui.set_readout(move || match last.get() {
            Some((margin, Some(offset))) => {
                format!("{margin:?}: slider {offset:+} px from the text")
            }
            Some((margin, None)) => format!("{margin:?}: no slider yet"),
            None => "press a button".to_owned(),
        });
    }
}

pub(super) mod a107 {
    //! Sample for A107: one unwrapped line of 10,000 characters. "Visual step"
    //! moves the cursor one position to the right the way the Right key does,
    //! "Logical step" the cheap way; the readout shows where each landed and how
    //! long it took. On this line the visual step takes about a second.

    use crate::support;
    use std::cell::Cell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a107::{LONG_CHARS, START_OFFSET, line_view, step_right};

    /// The last step: its button, where the cursor landed, and how long it took.
    type LastStep = Option<(&'static str, i32, u128)>;

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = line_view(LONG_CHARS);
        ui.set_fixture(&fixture.scrolled);
        let last: Rc<Cell<LastStep>> = Rc::new(Cell::new(None));
        for (label, step) in [
            ("Visual step", gtk4::MovementStep::VisualPositions),
            ("Logical step", gtk4::MovementStep::LogicalPositions),
        ] {
            let (fixture, last) = (fixture.clone(), last.clone());
            ui.add_control(label, move || {
                let (landed, micros) = step_right(&fixture, step, START_OFFSET, START_OFFSET);
                last.set(Some((label, landed, micros)));
            });
        }
        ui.set_readout(move || match last.get() {
            Some((label, landed, micros)) => format!("{label}: landed at {landed} in {micros} us"),
            None => "press a button".to_owned(),
        });
    }
}

pub(super) mod a108 {
    //! Sample for A108: retext every realized row of a 16-row and a 16,384-row
    //! list built from `GtkLabel`s and from a text-independent measure, and read
    //! the next frame's layout and paint.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a108::{BAND_MODEL_ROWS, FEW_ROWS, RowText, retext_frame};

    pub(crate) fn build(ui: &support::SampleUi) {
        let note = gtk4::Label::new(Some(
            "Measure presents each list in its own window, changes the text of every realized \
             row five times, and reports the median frame.",
        ));
        note.set_wrap(true);
        ui.set_fixture(&note);
        let readout = Rc::new(RefCell::new(String::from("press Measure")));
        {
            let readout = Rc::clone(&readout);
            ui.add_control("Measure", move || {
                let mut lines = Vec::new();
                for kind in [RowText::Label, RowText::MeasureFree] {
                    for rows in [FEW_ROWS, BAND_MODEL_ROWS] {
                        let (frame, realized) = retext_frame(kind, rows);
                        lines.push(format!(
                            "{kind:?}, {rows} rows ({realized} realized): layout {} us, paint {} us, \
                             frame {} us",
                            frame.layout_us, frame.paint_us, frame.total_us
                        ));
                    }
                }
                *readout.borrow_mut() = lines.join("\n");
            });
        }
        ui.set_readout(move || readout.borrow().clone());
    }
}

pub(super) mod a109 {
    //! Sample for A109: construct the realized band's worth of `GtkLabel`s and
    //! of `GtkInscription`s and compare the time.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a109::{WIDGETS, construct_us, inscription, label};

    pub(crate) fn build(ui: &support::SampleUi) {
        let note = gtk4::Label::new(Some(&format!(
            "Construct constructs {WIDGETS} labels and {WIDGETS} inscriptions (median of seven \
             rounds each)."
        )));
        note.set_wrap(true);
        ui.set_fixture(&note);
        let readout = Rc::new(RefCell::new(String::from("press Construct")));
        {
            let readout = Rc::clone(&readout);
            ui.add_control("Construct", move || {
                let labels = construct_us(label);
                let inscriptions = construct_us(inscription);
                *readout.borrow_mut() = format!(
                    "{WIDGETS} labels: {labels} us\n{WIDGETS} inscriptions: {inscriptions} us"
                );
            });
        }
        ui.set_readout(move || readout.borrow().clone());
    }
}

pub(super) mod a110 {
    //! Sample for A110: a 16,384-row list scrolled to its middle. "Hide" unmaps
    //! it; "Trim outside" removes the rows GTK never realized after and before
    //! the band; "Remove a unit" removes rows from the end. The readout counts
    //! the row widgets created and destroyed.

    use crate::support;
    use gtk_lush_axioms::fixtures::a110::{BAND_MODEL_ROWS, MIDDLE, RowText, UNIT, row_list};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = row_list(BAND_MODEL_ROWS, RowText::Label);
        ui.set_fixture(&fixture.column);
        {
            let fixture = fixture.clone();
            ui.add_control("Scroll to the middle", move || {
                fixture
                    .list
                    .scroll_to(MIDDLE, gtk4::ListScrollFlags::NONE, None);
            });
        }
        {
            let fixture = fixture.clone();
            ui.add_control("Hide / show", move || {
                fixture.scroller.set_visible(!fixture.scroller.is_visible());
                fixture.counters.reset();
            });
        }
        {
            let fixture = fixture.clone();
            ui.add_control("Trim outside", move || {
                if let Some((low, high)) = fixture.bound_span() {
                    fixture.remove_tail(high + 1);
                    fixture.remove_head(low);
                }
            });
        }
        {
            let fixture = fixture.clone();
            ui.add_control("Remove a unit", move || {
                let len = fixture.model.n_items();
                fixture.remove_tail(len.saturating_sub(UNIT));
            });
        }
        ui.set_readout(move || {
            format!(
                "rows {}, realized {}, mapped {}; since hide: created {}, destroyed {}",
                fixture.model.n_items(),
                fixture.realized_rows(),
                fixture.list.is_mapped(),
                fixture.counters.setups.get(),
                fixture.counters.teardowns.get()
            )
        });
    }
}

pub(super) mod a111 {
    //! Sample for A111: a list inside an `AdwDialog`. "Open dialog" presents it
    //! with its animation; run the sample with `GSK_RENDERER=cairo` and with the
    //! default renderer to compare how smoothly it animates. `--check` runs the
    //! probe, which times the animation frame's node under both renderers.

    use crate::support;
    use gtk_lush_axioms::fixtures::a111::{BAND_MODEL_ROWS, FEW_ROWS, RowText, row_list};
    use libadwaita::prelude::AdwDialogExt;

    pub(crate) fn build(ui: &support::SampleUi) {
        let note = gtk4::Label::new(Some(
            "Open a dialog holding a list of 16 or 16,384 rows; the open and close animations \
             draw the dialog scaled and faded.",
        ));
        note.set_wrap(true);
        ui.set_fixture(&note);
        for rows in [FEW_ROWS, BAND_MODEL_ROWS] {
            let anchor = note.clone();
            ui.add_control(&format!("Open dialog ({rows} rows)"), move || {
                let fixture = row_list(rows, RowText::Label);
                let dialog = libadwaita::Dialog::builder()
                    .content_width(640)
                    .content_height(560)
                    .child(&fixture.column)
                    .build();
                dialog.present(Some(&anchor));
            });
        }
        ui.set_readout(|| {
            format!(
                "renderer: {}",
                std::env::var("GSK_RENDERER").unwrap_or_else(|_| "default".to_owned())
            )
        });
    }
}
