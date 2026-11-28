// SPDX-License-Identifier: MIT OR Apache-2.0

//! Interactive builders for `a67_a86`.

pub(super) mod a67 {
    //! Sample for A67: a language parses its definitions at its first attach and
    //! shares the parse through the language object. Attach each language with a
    //! fresh private manager and read the first, shared and post-release attach
    //! costs; build the language catalog on a worker and read what it answered.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a67::{LANGUAGES, SNIPPET, attach_costs, worker_catalog};
    use gtk4::prelude::*;
    use sourceview5::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let view = sourceview5::View::new();
        if let Some(language) = sourceview5::LanguageManager::new().language("html")
            && let Some(buffer) = view.buffer().downcast_ref::<sourceview5::Buffer>()
        {
            buffer.set_language(Some(&language));
            buffer.set_text(SNIPPET);
        }
        view.set_monospace(true);
        ui.set_fixture(&view);
        let lines = Rc::new(RefCell::new(Vec::<String>::new()));
        {
            let lines = lines.clone();
            ui.add_control("Attach each language with a fresh manager", move || {
                for id in LANGUAGES {
                    if let Some(cost) = attach_costs(id) {
                        lines.borrow_mut().push(format!(
                            "{id}: first {} us, shared {} us, after release {} us",
                            cost.first_us, cost.shared_us, cost.released_us
                        ));
                    }
                }
            });
        }
        {
            let lines = lines.clone();
            ui.add_control("Build the catalog on a worker", move || {
                if let Some(catalog) = worker_catalog() {
                    lines.borrow_mut().push(format!(
                        "worker: {} languages in {} us, index.html -> {:?}",
                        catalog.ids.len(),
                        catalog.list_us,
                        catalog.guess
                    ));
                }
            });
        }
        ui.set_readout(move || lines.borrow().join("\n"));
    }
}

pub(super) mod a68 {
    //! Sample for A68: turning highlighting on refreshes the whole buffer inside
    //! the call, and inserts into a language-attached buffer only invalidate. Run
    //! the toggle at each size and the sliced inserts, and read the costs.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a68::{TOGGLE_SIZES, insert_run, toggle_run};

    pub(crate) fn build(ui: &support::SampleUi) {
        let label = gtk4::Label::new(Some("No fixture view: the probe uses bare buffers."));
        ui.set_fixture(&label);
        let lines = Rc::new(RefCell::new(Vec::<String>::new()));
        {
            let lines = lines.clone();
            ui.add_control("Turn highlighting on at each size", move || {
                for bytes in TOGGLE_SIZES {
                    if let Some(run) = toggle_run(bytes) {
                        lines.borrow_mut().push(format!(
                            "{bytes} B: {} us, {} emission(s) inside the call",
                            run.toggle_us, run.emissions_inside
                        ));
                    }
                }
            });
        }
        {
            let lines = lines.clone();
            ui.add_control("Insert 1 MiB in 256 KiB slices", move || {
                if let Some(run) = insert_run(true) {
                    lines.borrow_mut().push(format!(
                        "attach {} us; inserts {:?} us; {} emissions inside, {} after",
                        run.attach_us, run.insert_us, run.emissions_inside, run.emissions_after
                    ));
                }
            });
        }
        ui.set_readout(move || lines.borrow().join("\n"));
    }
}

pub(super) mod a71 {
    //! Sample for A71: the first write through a keyfile backend over a missing
    //! file. Make the write (in an existing directory and in a missing one) and
    //! read the changed emissions on each instance.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a71::first_write;

    pub(crate) fn build(ui: &support::SampleUi) {
        let label = gtk4::Label::new(Some("A private keyfile backend; no widget is involved."));
        ui.set_fixture(&label);
        let lines = Rc::new(RefCell::new(Vec::<String>::new()));
        {
            let lines = lines.clone();
            ui.add_control("Make the first write", move || {
                for create_dir in [true, false] {
                    if let Some(run) = first_write(create_dir) {
                        lines.borrow_mut().push(format!(
                            "directory existed {create_dir}: peer changed inside/after {}/{}, {} \
                             changed inside/after {}/{}",
                            run.peer.0, run.peer.1, run.other.3, run.other.0, run.other.1
                        ));
                    }
                }
            });
        }
        ui.set_readout(move || lines.borrow().join("\n"));
    }
}

pub(super) mod a72 {
    //! Sample for A72: a dense document restyled through a lowest-priority tag
    //! (family, relative scale) or through view CSS. Toggle the tag's zoom, the
    //! view's CSS zoom, and the hidden paragraphs, and watch the view and its map.

    use crate::support;
    use std::cell::Cell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a72::{
        DisplayCss, NEW_ZOOM, ZOOM, document, document_tag, style_css,
    };
    use gtk_lush_axioms::fixtures::post_open::DenseView;
    use gtk4::prelude::*;
    use sourceview5::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let dense = DenseView::new(gtk4::WrapMode::Word);
        dense.view.set_show_line_numbers(true);
        dense.buffer.set_text(&document());
        let map = sourceview5::Map::new();
        map.set_view(&dense.view);
        let container = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        container.append(&dense.scrolled);
        container.append(&map);
        ui.set_fixture(&container);
        let tag = document_tag(&dense.buffer, ZOOM, None);
        let css = Rc::new(DisplayCss::install(&style_css(ZOOM, None)));
        let zoomed = Cell::new(false);
        {
            let tag = tag.clone();
            ui.add_control("Toggle the tag's zoom", move || {
                zoomed.set(!zoomed.get());
                tag.set_scale(if zoomed.get() { NEW_ZOOM } else { ZOOM });
            });
        }
        {
            let dense = dense.clone();
            ui.add_control("Move the view under the zoom CSS", move || {
                let _ = &css;
                dense.view.add_css_class("gtk-lush-axioms-a72-property");
            });
        }
        {
            let dense = dense.clone();
            ui.add_control("Toggle wrapping", move || {
                let wrap = if dense.view.wrap_mode() == gtk4::WrapMode::None {
                    gtk4::WrapMode::Word
                } else {
                    gtk4::WrapMode::None
                };
                dense.view.set_wrap_mode(wrap);
            });
        }
        ui.set_readout(move || {
            let (width, height) = dense.uppers();
            format!(
                "tag scale {:.2}   content {width:.0} x {height:.0} px   map {:.0} px",
                tag.scale(),
                map.vadjustment()
                    .map_or(0.0, |adjustment| adjustment.upper())
            )
        });
    }
}

pub(super) mod a73 {
    //! Sample for A73: a pixels-below-lines tag as end-of-document overscroll.
    //! Tag the last paragraph (empty when the text ends in a newline) or the one
    //! before it, set the view's bottom margin, and watch the current-line
    //! highlight, the gutter and the map.

    use crate::support;
    use gtk_lush_axioms::fixtures::a73::{ENDS_IN_NEWLINE, OVERSCROLL_PX};
    use gtk_lush_axioms::fixtures::post_open::DenseView;
    use gtk4::prelude::*;
    use sourceview5::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let dense = DenseView::new(gtk4::WrapMode::Word);
        dense.view.set_show_line_numbers(true);
        dense.view.set_highlight_current_line(true);
        dense.buffer.set_text(ENDS_IN_NEWLINE);
        let map = sourceview5::Map::new();
        map.set_view(&dense.view);
        let container = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        container.append(&dense.scrolled);
        container.append(&map);
        ui.set_fixture(&container);
        let tag = gtk4::TextTag::builder()
            .pixels_below_lines(OVERSCROLL_PX)
            .build();
        dense.buffer.tag_table().add(&tag);
        for line in [2, 1] {
            let (buffer, tag) = (dense.buffer.clone(), tag.clone());
            ui.add_control(&format!("Tag line {line}"), move || {
                let start = buffer
                    .iter_at_line(line)
                    .unwrap_or_else(|| buffer.end_iter());
                let end = buffer
                    .iter_at_line(line + 1)
                    .unwrap_or_else(|| buffer.end_iter());
                buffer.apply_tag(&tag, &start, &end);
            });
        }
        {
            let dense = dense.clone();
            ui.add_control("Toggle the bottom margin", move || {
                let margin = if dense.view.bottom_margin() == 0 {
                    OVERSCROLL_PX
                } else {
                    0
                };
                dense.view.set_bottom_margin(margin);
            });
        }
        ui.set_readout(move || {
            let last = dense.buffer.end_iter();
            let (y, height) = dense.view.line_yrange(&last);
            format!(
                "last line y {y} h {height}   view upper {:.0}   map upper {:.0}   map bottom margin {}",
                dense.uppers().1,
                map.vadjustment().map_or(0.0, |adjustment| adjustment.upper()),
                map.bottom_margin()
            )
        });
    }
}

pub(super) mod a74 {
    //! Sample for A74: a change of `gtk-enable-animations` restyles every widget.
    //! Toggle the setting, or `gtk-cursor-blink` for comparison, and read the
    //! longest frame after each.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Instant;

    use gtk_lush_axioms::fixtures::a74::rows;
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let content = rows(1_600);
        ui.set_fixture(&content);
        let lines = Rc::new(RefCell::new(Vec::<String>::new()));
        for (label, animations) in [
            ("Toggle gtk-enable-animations", true),
            ("Toggle gtk-cursor-blink", false),
        ] {
            let lines = lines.clone();
            let content = content.clone();
            ui.add_control(label, move || {
                let Some(settings) = gtk4::Settings::default() else {
                    return;
                };
                if animations {
                    settings.set_gtk_enable_animations(!settings.is_gtk_enable_animations());
                } else {
                    settings.set_gtk_cursor_blink(!settings.is_gtk_cursor_blink());
                }
                let Some(clock) = content.frame_clock() else {
                    return;
                };
                let started = Instant::now();
                let lines = lines.clone();
                let handler = Rc::new(RefCell::new(None));
                let slot = handler.clone();
                let clock_for_disconnect = clock.clone();
                handler.replace(Some(clock.connect_after_paint(move |_| {
                    lines.borrow_mut().push(format!(
                        "{label}: next frame painted {} us after the change",
                        started.elapsed().as_micros()
                    ));
                    if let Some(id) = slot.take() {
                        clock_for_disconnect.disconnect(id);
                    }
                })));
                content.queue_draw();
            });
        }
        ui.set_readout(move || lines.borrow().join("\n"));
    }
}

pub(super) mod a75 {
    //! Sample for A75: a wrapping text view of many long paragraphs with a left
    //! gutter. Widen or narrow the gutter and watch the last (offscreen)
    //! paragraph's position move once the view has laid every paragraph out
    //! again; the readout shows how long that revalidation took.

    use crate::support;
    use std::cell::Cell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::TextViewFixture;
    use gtk_lush_axioms::fixtures::a75::{
        NARROW_GUTTER, WIDE_GUTTER, last_paragraph_extent, set_gutter_width, settle_validated, text,
    };
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = TextViewFixture::new(gtk4::WrapMode::WordChar);
        set_gutter_width(&fixture.view, NARROW_GUTTER);
        fixture.buffer.set_text(&text());
        ui.set_fixture(&fixture.scrolled);
        let last = Rc::new(Cell::new(0u128));
        for (label, width) in [
            ("Narrow gutter", NARROW_GUTTER),
            ("Wide gutter", WIDE_GUTTER),
        ] {
            let (fixture, last) = (fixture.clone(), last.clone());
            ui.add_control(label, move || {
                set_gutter_width(&fixture.view, width);
                let (_, took) = settle_validated(&fixture);
                last.set(took.as_millis());
            });
        }
        ui.set_readout(move || {
            let (y, height) = last_paragraph_extent(&fixture);
            format!(
                "last paragraph at y {y}, height {height}\nlast revalidation {} ms",
                last.get()
            )
        });
    }
}

pub(super) mod a76 {
    //! Sample for A76: append 64 tagged 64 KiB slices to a buffer, with and
    //! without a left-gravity mark after each slice, and delete them again range
    //! by range. The readout shows the per-append cost at both ends of the run:
    //! flat with marks, growing without (the segment merge of A36).

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a76::{
        append_tagged_slices, delete_ranges_forwards, ends, slice_text,
    };
    use gtk_lush_axioms::fixtures::{TextViewFixture, invisible_tag};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = TextViewFixture::new(gtk4::WrapMode::WordChar);
        let tag = invisible_tag(&fixture.buffer);
        ui.set_fixture(&fixture.scrolled);
        let last = Rc::new(RefCell::new(String::from("no run yet")));
        for (label, separate) in [("Append with marks", true), ("Append without marks", false)] {
            let (buffer, tag, last) = (fixture.buffer.clone(), tag.clone(), last.clone());
            ui.add_control(label, move || {
                let (costs, marks) = append_tagged_slices(&buffer, &tag, &slice_text(), separate);
                let deletions = if marks.is_empty() {
                    String::from("-")
                } else {
                    format!("{:?}", ends(&delete_ranges_forwards(&buffer, &marks)))
                };
                *last.borrow_mut() = format!(
                    "{label}: append first/last µs {:?}, delete first/last µs {deletions}",
                    ends(&costs)
                );
            });
        }
        ui.set_readout(move || {
            format!(
                "characters {}\n{}",
                fixture.buffer.char_count(),
                last.borrow()
            )
        });
    }
}

pub(super) mod a77 {
    //! Sample for A77: grow a 16 MiB hidden tail in 64 slices, with the 10,000
    //! character head in place, with only its first character in place, or
    //! inserted after the tail. The readout shows the view's re-layout and the
    //! x = 0 lookup GtkSourceView's snapshot makes, at both ends of the run.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a76::ends;
    use gtk_lush_axioms::fixtures::a77::{HEAD_CHARS, head, slice_text, sliced_install};
    use gtk_lush_axioms::fixtures::{TextViewFixture, invisible_tag};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = TextViewFixture::new(gtk4::WrapMode::WordChar);
        let tag = invisible_tag(&fixture.buffer);
        ui.set_fixture(&fixture.scrolled);
        let last = Rc::new(RefCell::new(String::from("no run yet")));
        for (label, prefix) in [
            ("Head first", HEAD_CHARS),
            ("First character first", 1),
            ("Tail first", 0),
        ] {
            let (fixture, tag, last) = (fixture.clone(), tag.clone(), last.clone());
            ui.add_control(label, move || {
                let measured = sliced_install(&fixture, &tag, &head(), &slice_text(), prefix);
                *last.borrow_mut() = format!(
                    "{label}: re-layout per append first/last µs {:?}, x=0 lookup first/last µs \
                     {:?}, rest of head {} µs",
                    ends(&measured.relayout_us),
                    ends(&measured.lookup_us),
                    measured.head_us
                );
            });
        }
        {
            let view = fixture.view.clone();
            ui.add_control("Toggle wrapping", move || {
                view.set_wrap_mode(if view.wrap_mode() == gtk4::WrapMode::None {
                    gtk4::WrapMode::WordChar
                } else {
                    gtk4::WrapMode::None
                });
            });
        }
        ui.set_readout(move || {
            format!(
                "characters {}\n{}",
                fixture.buffer.char_count(),
                last.borrow()
            )
        });
    }
}

pub(super) mod a79 {
    //! Sample for A79: a last line holding a short visible head and a hidden run
    //! of 1, 2 or 4 MiB, with or without a delimiter after it. The readout shows
    //! how long mapping a point below the text to an iterator takes: growing with
    //! the hidden bytes on an undelimited last line, flat with a delimiter.

    use crate::support;
    use std::cell::Cell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a79::{below_layout_lookup_us, install};
    use gtk_lush_axioms::fixtures::{TextViewFixture, invisible_tag};

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = TextViewFixture::new(gtk4::WrapMode::None);
        let tag = invisible_tag(&fixture.buffer);
        ui.set_fixture(&fixture.scrolled);
        let last = Rc::new(Cell::new(0u128));
        for (label, mib, delimited) in [
            ("4 MiB hidden, last line", 4, false),
            ("4 MiB hidden, delimited", 4, true),
        ] {
            let (fixture, tag, last) = (fixture.clone(), tag.clone(), last.clone());
            ui.add_control(label, move || {
                install(&fixture, &tag, mib, delimited);
                last.set(below_layout_lookup_us(&fixture));
            });
        }
        ui.set_readout(move || format!("lookup below the text: {} µs", last.get()));
    }
}

pub(super) mod a80 {
    //! Sample for A80: while a `GtkTextView` has lines left to validate, a
    //! `G_PRIORITY_DEFAULT_IDLE` source waits for the whole buffer, while a source
    //! one step above the validation idle runs at once. Load the document into the
    //! view on the hidden page (or the shown one) and read when each source ran.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a80::{DeliveryFixture, DeliveryTrace, Host, LINES};

    fn describe(trace: &DeliveryTrace) -> String {
        let line = |name: &str, delivery: Option<gtk_lush_axioms::fixtures::a80::Delivery>| {
            delivery.map_or_else(
                || format!("{name}: never"),
                |d| {
                    format!(
                        "{name}: iteration {}, {} ms, validated y {}",
                        d.iteration,
                        d.micros / 1000,
                        d.validated_y
                    )
                },
            )
        };
        format!(
            "{}\n{}\nfinal y {}",
            line("G_PRIORITY_DEFAULT_IDLE", trace.default_idle),
            line("one above validation", trace.above_validate),
            trace.final_y
        )
    }

    pub(crate) fn build(ui: &support::SampleUi) {
        // Each run opens its own probe window (the view on screen, or on a hidden
        // stack page) and closes it when the trace ends.
        let note = gtk4::Label::new(Some(
            "Each button opens a probe window, loads the document and reports when a \
             G_PRIORITY_DEFAULT_IDLE source and a source one step above the validation idle ran.",
        ));
        note.set_wrap(true);
        ui.set_fixture(&note);
        let readout = Rc::new(RefCell::new(String::from("press a button")));
        for host in [Host::HiddenPage, Host::Presented] {
            let readout = Rc::clone(&readout);
            ui.add_control(
                &format!("Load {LINES} lines into the {} view", host.name()),
                move || {
                    let text = DeliveryFixture::standalone(host).map_or_else(
                        || "the fixture window never realized".to_owned(),
                        |fixture| describe(&fixture.trace(true)),
                    );
                    *readout.borrow_mut() = text;
                },
            );
        }
        ui.set_readout(move || readout.borrow().clone());
    }
}

pub(super) mod a81 {
    //! Sample for A81: three busy one-shot idles at one priority run in one
    //! main-loop iteration, one step lower waits for the next, and one of the same
    //! priority added during the dispatch runs later. Press the button and read
    //! which callbacks each iteration ran.

    use crate::support;
    use std::cell::RefCell;
    use std::fmt::Write as _;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a81::{BUSY, trace_co_dispatch};

    pub(crate) fn build(ui: &support::SampleUi) {
        let note = gtk4::Label::new(Some(&format!(
            "Arms three idles of {} ms each at G_PRIORITY_DEFAULT_IDLE, one at \
             G_PRIORITY_DEFAULT_IDLE + 1, and one more at the same priority from the first callback.",
            BUSY.as_millis()
        )));
        note.set_wrap(true);
        ui.set_fixture(&note);
        let readout = Rc::new(RefCell::new(String::from("press the button")));
        {
            let readout = Rc::clone(&readout);
            ui.add_control("Arm and iterate", move || {
                let mut text = String::new();
                for (index, iteration) in trace_co_dispatch().iterations.iter().enumerate() {
                    let _ = writeln!(
                        text,
                        "iteration {index}: {:?} in {} us",
                        iteration.ran, iteration.micros
                    );
                }
                *readout.borrow_mut() = text;
            });
        }
        ui.set_readout(move || readout.borrow().clone());
    }
}

pub(super) mod a82 {
    //! Sample for A82: load the same document into a tab page that was never
    //! selected and into one that was selected once and hidden again, and read
    //! how long a G_PRIORITY_DEFAULT_IDLE source waited after each load.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a82::{LINES, LowerDelivery, TabViewFixture, load_and_trace};

    fn describe(name: &str, delivery: Option<LowerDelivery>) -> String {
        delivery.map_or_else(
            || format!("{name}: never"),
            |d| format!("{name}: iteration {}, {} ms", d.iteration, d.micros / 1000),
        )
    }

    pub(crate) fn build(ui: &support::SampleUi) {
        let note = gtk4::Label::new(Some(&format!(
            "Opens a probe window with an AdwTabView and loads {LINES} lines into a page never \
             selected, then into a page selected once and hidden again."
        )));
        note.set_wrap(true);
        ui.set_fixture(&note);
        let readout = Rc::new(RefCell::new(String::from("press the button")));
        {
            let readout = Rc::clone(&readout);
            ui.add_control("Load both hidden pages", move || {
                let text = TabViewFixture::standalone().map_or_else(
                    || "the fixture window never realized".to_owned(),
                    |fixture| {
                        let never = load_and_trace(&fixture.never_shown.1.buffer);
                        fixture.tab_view.set_selected_page(&fixture.shown_once.0);
                        while gtk4::glib::MainContext::default().iteration(false) {}
                        fixture.tab_view.set_selected_page(&fixture.front);
                        let shown = load_and_trace(&fixture.shown_once.1.buffer);
                        format!(
                            "{}\n{}",
                            describe("never selected", never),
                            describe("selected once, hidden", shown)
                        )
                    },
                );
                *readout.borrow_mut() = text;
            });
        }
        ui.set_readout(move || readout.borrow().clone());
    }
}

pub(super) mod a83 {
    //! Sample for A83: load a document into a hidden tab page, give its view an
    //! empty buffer while it validates, then give the document back, and read how
    //! long a G_PRIORITY_DEFAULT_IDLE source waited each time.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a82::{describe, load_and_trace, trace_lower_delivery};
    use gtk_lush_axioms::fixtures::a83::DetachFixture;

    pub(crate) fn build(ui: &support::SampleUi) {
        let note = gtk4::Label::new(Some(
            "Opens a probe window with an AdwTabView, loads a document into the hidden page, \
             detaches its buffer, then attaches it again.",
        ));
        note.set_wrap(true);
        ui.set_fixture(&note);
        let readout = Rc::new(RefCell::new(String::from("press the button")));
        {
            let readout = Rc::clone(&readout);
            ui.add_control("Load, detach, reattach", move || {
                let text = DetachFixture::standalone().map_or_else(
                    || "the fixture window never realized".to_owned(),
                    |fixture| {
                        let loaded = load_and_trace(&fixture.document.buffer);
                        fixture.detach();
                        let detached = trace_lower_delivery();
                        fixture.attach();
                        let reattached = trace_lower_delivery();
                        format!(
                            "loaded hidden: {}\ndetached: {}\nreattached: {}",
                            describe(loaded),
                            describe(detached),
                            describe(reattached)
                        )
                    },
                );
                *readout.borrow_mut() = text;
            });
        }
        ui.set_readout(move || readout.borrow().clone());
    }
}

pub(super) mod a86 {
    //! Sample for A86: a window with a dense source view, 200 `.monospace` labels
    //! and 2,500 (`UNRELATED_ROWS`) unrelated rows; one button per mechanism zooms between 100 % and
    //! 110 % of 11 pt and shows the longest frame-painting dispatch after it, and
    //! one button measures every mechanism's median.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a86::{
        FontScopeFixture, Mechanism, REPS, UNRELATED_ROWS, describe, measure_all,
    };

    pub(crate) fn build(ui: &support::SampleUi) {
        let note = gtk4::Label::new(Some(&format!(
            "Opens a probe window with a dense source view, 200 .monospace labels and {UNRELATED_ROWS} \
             unrelated rows. Each button changes the zoom one way and shows that frame's cost."
        )));
        note.set_wrap(true);
        ui.set_fixture(&note);
        let fixture: Rc<RefCell<Option<FontScopeFixture>>> = Rc::new(RefCell::new(None));
        let readout = Rc::new(RefCell::new(String::from("press a button")));
        let ensure = {
            let fixture = Rc::clone(&fixture);
            move || {
                if fixture.borrow().is_none() {
                    *fixture.borrow_mut() = FontScopeFixture::standalone(UNRELATED_ROWS, true);
                }
                fixture.borrow().is_some()
            }
        };
        for mechanism in Mechanism::ALL {
            let (fixture, readout, ensure) =
                (Rc::clone(&fixture), Rc::clone(&readout), ensure.clone());
            ui.add_control(mechanism.label(), move || {
                if !ensure() {
                    *readout.borrow_mut() = "the fixture window never realized".to_owned();
                    return;
                }
                let guard = fixture.borrow();
                let Some(fixture) = guard.as_ref() else {
                    return;
                };
                fixture.enter(mechanism);
                let micros = fixture.step();
                *readout.borrow_mut() = format!(
                    "{}: last frame {micros} µs, zoom {} %, view size {}, label size {}",
                    mechanism.label(),
                    fixture.zoom(),
                    fixture.view_size(),
                    fixture.label_size()
                );
            });
        }
        {
            let (fixture, readout) = (Rc::clone(&fixture), Rc::clone(&readout));
            ui.add_control("Measure every mechanism", move || {
                if !ensure() {
                    *readout.borrow_mut() = "the fixture window never realized".to_owned();
                    return;
                }
                let guard = fixture.borrow();
                if let Some(fixture) = guard.as_ref() {
                    *readout.borrow_mut() = format!(
                        "medians of {REPS} (µs): {}",
                        describe(&measure_all(fixture, REPS))
                    );
                }
            });
        }
        ui.set_readout(move || readout.borrow().clone());
    }
}
