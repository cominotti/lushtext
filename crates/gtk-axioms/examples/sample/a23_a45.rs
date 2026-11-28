// SPDX-License-Identifier: MIT OR Apache-2.0

//! Interactive builders for `a23_a45`.

pub(super) mod a23 {
    //! Sample for A23: a `GtkTextView` lays a paragraph out as one
    //! `PangoLayout`. Load a single paragraph of 2k, 20k or 200k characters,
    //! wrapped or not: the readout shows that the paragraph's display height is
    //! its whole wrap count even though only its top is on screen, and how long
    //! its first layout took.

    use crate::support;
    use std::cell::Cell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::TextViewFixture;
    use gtk_lush_axioms::fixtures::a23::{LENGTHS, first_layout_us, paragraph_geometry};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = TextViewFixture::new(gtk4::WrapMode::WordChar);
        ui.set_fixture(&fixture.scrolled);
        let last_layout = Rc::new(Cell::new((0usize, 0u128)));
        for chars in LENGTHS {
            let (fixture, last_layout) = (fixture.clone(), last_layout.clone());
            ui.add_control(&format!("Load {}k characters", chars / 1_000), move || {
                last_layout.set((chars, first_layout_us(&fixture, chars)));
            });
        }
        let toggler = fixture.clone();
        ui.add_control("Toggle wrapping", move || {
            let next = if toggler.view.wrap_mode() == gtk4::WrapMode::None {
                gtk4::WrapMode::WordChar
            } else {
                gtk4::WrapMode::None
            };
            toggler.view.set_wrap_mode(next);
        });
        ui.set_readout(move || {
            let geometry = paragraph_geometry(&fixture);
            let (chars, micros) = last_layout.get();
            format!(
                "wrap {:?}   viewport height {}   paragraph height {}   last char bottom {}   \
                 line height {}\nlast load: {chars} chars, first layout {micros} µs",
                fixture.view.wrap_mode(),
                fixture.scrolled.height(),
                geometry.height,
                geometry.last_char_bottom,
                geometry.line_height,
            )
        });
    }
}

pub(super) mod a24 {
    //! Sample for A24: text tagged `invisible` is left out of the layout. Load a
    //! visible head followed by a long tail, hide the tail, show it again, or load
    //! the head alone: the readout shows that a hidden tail adds no height and
    //! does not move the head, and how long each tag change took.

    use crate::support;
    use std::cell::Cell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a24::{head_geometry, load, tail_bounds};
    use gtk_lush_axioms::fixtures::{TextViewFixture, invisible_tag, time_us};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = TextViewFixture::new(gtk4::WrapMode::WordChar);
        let tag = invisible_tag(&fixture.buffer);
        ui.set_fixture(&fixture.scrolled);
        let last = Rc::new(Cell::new(("nothing yet", 0u128)));
        {
            let (fixture, last) = (fixture.clone(), last.clone());
            ui.add_control("Load the head alone", move || {
                let _: u128 = load(&fixture, None);
                last.set(("loaded the head alone", 0));
            });
        }
        {
            let (fixture, tag, last) = (fixture.clone(), tag.clone(), last.clone());
            ui.add_control("Load head + tail, hide the tail", move || {
                last.set(("hid the tail", load(&fixture, Some(&tag))));
            });
        }
        {
            let (fixture, last) = (fixture.clone(), last.clone());
            ui.add_control("Show the tail", move || {
                let (start, end) = tail_bounds(&fixture);
                let ((), micros) = time_us(|| {
                    fixture.buffer.remove_tag(&tag, &start, &end);
                    let _ = head_geometry(&fixture);
                });
                last.set(("showed the tail", micros));
            });
        }
        ui.set_readout(move || {
            let geometry = head_geometry(&fixture);
            let (what, micros) = last.get();
            format!(
                "paragraph height {}   head end (x, y, w, h) {:?}\nlast: {what} ({micros} µs)",
                geometry.paragraph_height, geometry.head_end
            )
        });
    }
}

pub(super) mod a25 {
    //! Sample for A25: text inserted exactly at a tagged (bold) run's start or end
    //! is untagged; text inserted strictly inside it is tagged. Each button
    //! rebuilds the buffer and inserts at one site; bold shows which side of the
    //! toggle the new text landed on.

    use crate::support;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a25::{INSERTED, Site, tagged_buffer, tagged_inserted_chars};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let view = gtk4::TextView::new();
        view.set_monospace(true);
        ui.set_fixture(&view);
        let (buffer, _) = tagged_buffer();
        view.set_buffer(Some(&buffer));
        let view = Rc::new(view);
        for (label, site) in [
            ("Insert at the run's start", Site::Start),
            ("Insert inside the run", Site::Interior),
            ("Insert at the run's end", Site::End),
        ] {
            let view = view.clone();
            ui.add_control(label, move || {
                let (buffer, _) = tagged_buffer();
                let mut at = buffer.iter_at_offset(site.offset());
                buffer.insert(&mut at, INSERTED);
                view.set_buffer(Some(&buffer));
            });
        }
        ui.set_readout(move || {
            format!(
                "tagged inserted characters: start {}   inside {}   end {} (of {})",
                tagged_inserted_chars(Site::Start),
                tagged_inserted_chars(Site::Interior),
                tagged_inserted_chars(Site::End),
                INSERTED.len()
            )
        });
    }
}

pub(super) mod a26 {
    //! Sample for A26: word boundaries are computed over the whole paragraph,
    //! hidden text included. The view shows a head whose last word continues into
    //! a hidden run; moving to the word's end lands inside the hidden text. The
    //! cost button times one word movement in a long paragraph: first call,
    //! repeat, and after an edit on another line.

    use crate::support;
    use std::cell::Cell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a26::{
        HEAD, spanning_word_buffer, spanning_word_start, word_movement_costs,
    };
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let buffer = spanning_word_buffer();
        let view = gtk4::TextView::with_buffer(&buffer);
        view.set_monospace(true);
        ui.set_fixture(&view);
        let costs = Rc::new(Cell::new((0u128, 0u128, 0u128)));
        {
            let buffer = buffer.clone();
            ui.add_control("Move to the spanning word's end", move || {
                let mut iter = buffer.iter_at_offset(spanning_word_start());
                iter.forward_word_end();
                buffer.place_cursor(&iter);
            });
        }
        {
            let costs = costs.clone();
            ui.add_control("Time word movement in a long paragraph", move || {
                costs.set(word_movement_costs());
            });
        }
        ui.set_readout(move || {
            let cursor = buffer.iter_at_mark(&buffer.get_insert()).offset();
            let (first, repeat, after_edit) = costs.get();
            format!(
                "head ends at offset {}   cursor at {cursor}\nword end: first {first} µs   \
                 repeat {repeat} µs   after an edit elsewhere {after_edit} µs",
                HEAD.len()
            )
        });
    }
}

pub(super) mod a27 {
    //! Sample for A27: applying or removing a tag emits no `changed`, leaves the
    //! buffer unmodified, and records no undo step. Hide and show the text's tail
    //! with an invisible tag, then type a character: only the typing counts.

    use crate::support;
    use std::cell::Cell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::{ParagraphKind, invisible_tag, paragraph};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let buffer = gtk4::TextBuffer::new(None);
        buffer.set_text(&paragraph(ParagraphKind::Ascii, 2_000, 27));
        buffer.set_modified(false);
        let tag = invisible_tag(&buffer);
        let view = gtk4::TextView::with_buffer(&buffer);
        view.set_wrap_mode(gtk4::WrapMode::WordChar);
        ui.set_fixture(&view);
        let changes = Rc::new(Cell::new(0u32));
        let counter = changes.clone();
        buffer.connect_changed(move |_| counter.set(counter.get() + 1));
        for (label, hide) in [("Hide the tail", true), ("Show the tail", false)] {
            let (buffer, tag) = (buffer.clone(), tag.clone());
            ui.add_control(label, move || {
                let (start, end) = (buffer.iter_at_offset(100), buffer.end_iter());
                if hide {
                    buffer.apply_tag(&tag, &start, &end);
                } else {
                    buffer.remove_tag(&tag, &start, &end);
                }
            });
        }
        {
            let buffer = buffer.clone();
            ui.add_control("Type one character", move || {
                buffer.insert_at_cursor("x");
            });
        }
        ui.set_readout(move || {
            format!(
                "changed emissions {}   modified {}   can undo {}",
                changes.get(),
                buffer.is_modified(),
                buffer.can_undo()
            )
        });
    }
}

pub(super) mod a28 {
    //! Sample for A28: Pango measures a line in `int32` units of 1/1024 px. The
    //! readout predicts, from the monospace advance, the line length at which a
    //! line's width overflows, and shows the x positions just below and past it:
    //! past the overflow they stop growing and wrap negative. The view shows a
    //! line just past the overflow; scroll to its end.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::TextViewFixture;
    use gtk_lush_axioms::fixtures::a28::{
        PAST_OVERFLOW_CHARS, predicted_overflow_length, x_positions,
    };
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = TextViewFixture::new(gtk4::WrapMode::None);
        ui.set_fixture(&fixture.scrolled);
        let readout = Rc::new(RefCell::new(String::from("press a button")));
        {
            let (fixture, readout) = (fixture.clone(), readout.clone());
            ui.add_control("Measure around the overflow length", move || {
                let (advance, overflow) = predicted_overflow_length(&fixture.view);
                let indexes = [overflow - 1_000, overflow - 1, overflow, overflow + 1];
                let (positions, micros) =
                    x_positions(&fixture.view, overflow + PAST_OVERFLOW_CHARS, &indexes);
                readout.replace(format!(
                    "advance {advance} units/char   predicted overflow at {overflow} chars   \
                     layout {micros} µs\nx (units) at {indexes:?}: {positions:?}"
                ));
            });
        }
        {
            ui.add_control("Load a line just past the overflow", move || {
                let (_, overflow) = predicted_overflow_length(&fixture.view);
                fixture
                    .buffer
                    .set_text(&"a".repeat(overflow + PAST_OVERFLOW_CHARS));
            });
        }
        ui.set_readout(move || readout.borrow().clone());
    }
}

pub(super) mod a29 {
    //! Sample for A29: the GtkSourceView context engine analyses a line in one
    //! call and gives up after 2000 ms, disabling highlighting for the whole
    //! buffer. It also highlights text hidden by an invisible tag. Run one
    //! highlighting attempt at a chosen line length (the window freezes for the
    //! call's duration, which is the point) and read what happened.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a29::{FIRST_LENGTH, highlight_attempt};

    pub(crate) fn build(ui: &support::SampleUi) {
        let label = gtk4::Label::new(Some(
            "Each button highlights a fresh one-line minified-markup buffer in one call.",
        ));
        label.set_wrap(true);
        ui.set_fixture(&label);
        let readout = Rc::new(RefCell::new(String::from("press a button")));
        for multiple in [1usize, 2, 4, 8, 16, 32] {
            let readout = readout.clone();
            let chars = FIRST_LENGTH * multiple;
            ui.add_control(&format!("Highlight {chars} chars"), move || {
                let text = match highlight_attempt(chars) {
                    Some(attempt) => format!(
                        "{} chars: {} µs, cut-off {}, later line tags [{}]\n{}",
                        attempt.chars,
                        attempt.micros,
                        attempt.cut_off,
                        attempt.later_line_tags.join(", "),
                        attempt.messages.join("\n")
                    ),
                    None => "GtkSourceView has no html language".to_owned(),
                };
                readout.replace(text);
            });
        }
        ui.set_readout(move || readout.borrow().clone());
    }
}

pub(super) mod a30 {
    //! Sample for A30: an input method that asks for surrounding text gets the
    //! cursor's whole paragraph. The view uses the crate's probe input method
    //! (selected for this view only, through its `im-module` property); click in
    //! the long second line, use the arrow keys, type or scroll, and the readout
    //! lists each surrounding-text request: what armed it, how many characters
    //! the view handed over, and how long that took.

    use crate::support;
    use gtk_lush_axioms::fixtures::a30::{describe, probe_im_view};
    use gtk_lush_axioms::fixtures::take_im_requests;
    use std::cell::RefCell;
    use std::rc::Rc;

    pub(crate) fn build(ui: &support::SampleUi) {
        let Some(fixture) = probe_im_view() else {
            ui.set_readout(|| "the probe input method could not be registered".to_owned());
            return;
        };
        ui.set_fixture(&fixture.scrolled);
        let log = Rc::new(RefCell::new(Vec::new()));
        {
            let log = log.clone();
            ui.add_control("Clear the request log", move || {
                log.borrow_mut().clear();
                let _ = take_im_requests();
            });
        }
        ui.set_readout(move || {
            let mut entries = log.borrow_mut();
            entries.extend(take_im_requests());
            let start = entries.len().saturating_sub(8);
            format!(
                "last requests (trigger:chars:time): {}",
                describe(&entries[start..])
            )
        });
    }
}

pub(super) mod a31 {
    //! Sample for A31: after the on-screen part, a `GtkTextView` lays out the rest
    //! of its buffer in idle batches of 2000 px. Load a document of short lines
    //! and watch the scrollbar grow: the readout lists how `upper` grew, batch by
    //! batch, and the rows each batch covered.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::TextViewFixture;
    use gtk_lush_axioms::fixtures::a31::{record_upper_changes, short_lines};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = TextViewFixture::new(gtk4::WrapMode::None);
        ui.set_fixture(&fixture.scrolled);
        let uppers = Rc::new(RefCell::new(Vec::<f64>::new()));
        record_upper_changes(&fixture.scrolled.vadjustment(), &uppers);
        {
            let uppers = uppers.clone();
            ui.add_control("Load 6000 short lines", move || {
                uppers.borrow_mut().clear();
                fixture.buffer.set_text(&short_lines());
            });
        }
        ui.set_readout(move || {
            let values = uppers.borrow();
            let steps: Vec<String> = values
                .array_windows::<2>()
                .map(|[before, after]| format!("{:.0}", after - before))
                .take(12)
                .collect();
            format!(
                "upper changes {}   final upper {:.0}\nfirst steps (px): {}",
                values.len(),
                values.last().copied().unwrap_or_default(),
                steps.join(", ")
            )
        });
    }
}

pub(super) mod a32 {
    //! Sample for A32 (a defect axiom): detaching a `GtkSourceMap` from its view
    //! while its update tick is pending logs GTK `CRITICAL`s. "Scroll, then
    //! detach" does both in one main-loop turn; watch the terminal for the
    //! criticals (this sample does not capture them). "Reattach" restores the
    //! map.

    use crate::support;
    use gtk_lush_axioms::fixtures::a32::MappedView;
    use sourceview5::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let Some(fixture) = MappedView::new() else {
            ui.set_readout(|| "GtkSourceView has no html language".to_owned());
            return;
        };
        ui.set_fixture(&fixture.container);
        {
            let fixture = fixture.clone();
            ui.add_control("Scroll the view", move || fixture.scroll());
        }
        {
            let fixture = fixture.clone();
            ui.add_control("Scroll, then detach the map", move || {
                fixture.scroll();
                fixture.detach();
            });
        }
        {
            let fixture = fixture.clone();
            ui.add_control("Reattach the map", move || {
                fixture.map.set_view(&fixture.source.view);
            });
        }
        ui.set_readout(move || format!("map attached: {}", fixture.map.view().is_some()));
    }
}

pub(super) mod a33 {
    //! Sample for A33: `GtkSourceSearchContext` skips hidden text by default
    //! (`visible-only` is true). With `visible-only` false, the plain-text search
    //! finds the matches inside hidden text and the regex search still does not.
    //! The view shows the visible part of a line whose tail (three more
    //! "needle"s) is hidden.

    use crate::support;
    use gtk4::prelude::*;

    use gtk_lush_axioms::fixtures::a33::{forward_matches, mixed_buffer, search_with};

    pub(crate) fn build(ui: &support::SampleUi) {
        let buffer = mixed_buffer();
        let view = sourceview5::View::with_buffer(&buffer);
        ui.set_fixture(&view);
        {
            let buffer = buffer.clone();
            ui.add_control("Reveal the hidden tail", move || {
                let (start, end) = buffer.bounds();
                buffer.remove_all_tags(&start, &end);
            });
        }
        ui.set_readout(move || {
            format!(
                "matches for \"needle\" (5 in the line, 3 of them hidden)\n\
                 default visible-only: plain-text {}   regex {}\n\
                 visible-only false:   plain-text {}   regex {}",
                forward_matches(&search_with(&buffer, false, None)),
                forward_matches(&search_with(&buffer, true, None)),
                forward_matches(&search_with(&buffer, false, Some(false))),
                forward_matches(&search_with(&buffer, true, Some(false))),
            )
        });
    }
}

pub(super) mod a34 {
    //! Sample for A34: with the cursor invisible, Page Down (`move-cursor`)
    //! scrolls the view and leaves the insert mark alone; with caret browsing on
    //! (`gtk-keynav-use-caret`, F7 in many apps) it moves the insert mark.

    use crate::support;
    use gtk_lush_axioms::fixtures::a34::{caret_and_scroll, cursorless_view, page_down};

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = cursorless_view();
        ui.set_fixture(&fixture.scrolled);
        {
            let fixture = fixture.clone();
            ui.add_control("Page Down (move-cursor)", move || page_down(&fixture));
        }
        ui.add_control("Toggle caret browsing", || {
            if let Some(settings) = gtk4::Settings::default() {
                settings.set_gtk_keynav_use_caret(!settings.is_gtk_keynav_use_caret());
            }
        });
        ui.set_readout(move || {
            let (insert, value) = caret_and_scroll(&fixture);
            let browsing = gtk4::Settings::default()
                .is_some_and(|settings| settings.is_gtk_keynav_use_caret());
            format!("insert offset {insert}   scroll value {value:.0}   caret browsing {browsing}")
        });
    }
}

pub(super) mod a37 {
    //! Sample for A37: typing, widening a tag, or widening the view's left margin
    //! (with a redraw of the view: the margin setter queues none) inside a frame
    //! (a tick callback, as GTK handles a key press inside the frame) makes
    //! `GtkTextView` flush its validation from its snapshot and change the scroll
    //! adjustments there; the readout counts those changes, and the terminal may
    //! show `Trying to snapshot GtkGizmo … without a current allocation`. "Queue
    //! allocation before paint" installs the workaround, after which the same
    //! changes count nothing inside the paint. Typing with the keyboard shows the
    //! same.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a37::{FRAMES, FrameChange, LongLineView, PaintPhaseChanges};

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = LongLineView::new();
        ui.set_fixture(&fixture.container);
        let counter: Rc<RefCell<Option<PaintPhaseChanges>>> = Rc::new(RefCell::new(None));
        for (label, change) in [
            ("Type in frames", FrameChange::Type),
            ("Widen a tag in frames", FrameChange::Tag),
            ("Widen the left margin in frames", FrameChange::Margin),
        ] {
            let fixture = fixture.clone();
            let counter = Rc::clone(&counter);
            ui.add_control(label, move || {
                if counter.borrow().is_none() {
                    counter.replace(PaintPhaseChanges::watch(&fixture));
                }
                let _done = fixture.change_in_frames(change, FRAMES);
            });
        }
        {
            let fixture = fixture.clone();
            ui.add_control("Queue allocation before paint", move || {
                let _installed = fixture.queue_allocation_before_paint();
            });
        }
        ui.set_readout(move || {
            let (upper, page) = fixture.horizontal_extent();
            let in_paint = counter.borrow().as_ref().map_or_else(
                || "not counting yet".to_owned(),
                |changes| changes.count().to_string(),
            );
            format!(
                "upper {upper:.0}   page {page:.0}   adjustment changes inside paint: {in_paint}"
            )
        });
    }
}

pub(super) mod a38 {
    //! Sample for A38: every `set_*` through the keyfile backend replaces the
    //! settings file on the calling thread, an unchanged value included. Write a
    //! new value or the same value again and watch the replacement count and the
    //! time the call took.

    use crate::support;
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::Instant;

    use gtk_lush_axioms::fixtures::{INTEGER_KEY, KeyfileSettingsFixture};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let Some(fixture) = KeyfileSettingsFixture::new("a38-sample") else {
            ui.set_fixture(&gtk4::Label::new(Some(
                "The GTK 4 file-chooser schema is not installed.",
            )));
            return;
        };
        let watch = fixture.watch_writes();
        let settings = fixture.settings();
        let label = gtk4::Label::new(Some(&fixture.path().display().to_string()));
        label.set_wrap(true);
        ui.set_fixture(&label);
        let last_us = Rc::new(Cell::new(0u128));
        let value = Rc::new(Cell::new(100i32));
        for (title, change) in [("Write a new value", true), ("Write the same value", false)] {
            let (settings, last_us, value) = (settings.clone(), last_us.clone(), value.clone());
            ui.add_control(title, move || {
                if change {
                    value.set(value.get() + 1);
                }
                let started = Instant::now();
                let _ = settings.set_int(INTEGER_KEY, value.get());
                last_us.set(started.elapsed().as_micros());
            });
        }
        // The readout owns the fixture, so its directory lives as long as the
        // window and is removed with it.
        ui.set_readout(move || {
            let _keep = &fixture;
            format!(
                "value {}   file replacements {}   last set_* took {} us",
                value.get(),
                watch
                    .as_ref()
                    .map_or(0, gtk_lush_axioms::fixtures::WriteWatch::count),
                last_us.get()
            )
        });
    }
}

pub(super) mod a39 {
    //! Sample for A39: a delayed `GSettings` keeps its writes in memory until
    //! `apply()`, which writes them all in one replacement of the settings file.
    //! Toggle a few keys on the delayed instance, compare what it and a plain
    //! instance read, then apply.

    use crate::support;
    use gtk_lush_axioms::fixtures::{BOOLEAN_KEYS, KeyfileSettingsFixture};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let Some(fixture) = KeyfileSettingsFixture::new("a39-sample") else {
            ui.set_fixture(&gtk4::Label::new(Some(
                "The GTK 4 file-chooser schema is not installed.",
            )));
            return;
        };
        let watch = fixture.watch_writes();
        let delayed = fixture.settings();
        delayed.delay();
        let plain = fixture.settings();
        ui.set_fixture(&gtk4::Label::new(Some(
            "A delayed and a plain GSettings instance on one private keyfile backend",
        )));
        for key in BOOLEAN_KEYS {
            let delayed = delayed.clone();
            ui.add_control(&format!("Toggle {key}"), move || {
                let _ = delayed.set_boolean(key, !delayed.boolean(key));
            });
        }
        {
            let delayed = delayed.clone();
            ui.add_control("Apply", move || delayed.apply());
        }
        ui.set_readout(move || {
            let _keep = &fixture;
            let read = |settings: &gtk4::gio::Settings| {
                BOOLEAN_KEYS
                    .iter()
                    .map(|key| if settings.boolean(key) { "1" } else { "0" })
                    .collect::<String>()
            };
            format!(
                "delayed reads {}   plain reads {}   pending {}   file replacements {}",
                read(&delayed),
                read(&plain),
                delayed.has_unapplied(),
                watch
                    .as_ref()
                    .map_or(0, gtk_lush_axioms::fixtures::WriteWatch::count)
            )
        });
    }
}

pub(super) mod a40 {
    //! Sample for A40: a worker thread writes the settings file through a backend
    //! object of its own; the window's backend keeps answering the old value until
    //! its file monitor reloads the file. Write from the worker and watch the value
    //! the window reads and the `changed` count.

    use crate::support;
    use std::cell::Cell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::{INTEGER_KEY, KeyfileSettingsFixture, write_on_a_worker};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let Some(fixture) = KeyfileSettingsFixture::new("a40-sample") else {
            ui.set_fixture(&gtk4::Label::new(Some(
                "The GTK 4 file-chooser schema is not installed.",
            )));
            return;
        };
        let reader = fixture.settings();
        ui.set_fixture(&gtk4::Label::new(Some(
            "The window's keyfile backend, and a worker's own backend over the same file",
        )));
        let changes = Rc::new(Cell::new(0u32));
        {
            let changes = changes.clone();
            reader.connect_changed(Some(INTEGER_KEY), move |_, _| {
                changes.set(changes.get() + 1);
            });
        }
        let value = Rc::new(Cell::new(4_000i32));
        let read_right_after = Rc::new(Cell::new(reader.int(INTEGER_KEY)));
        {
            let (path, value, reader, read_right_after) = (
                fixture.path().to_path_buf(),
                value.clone(),
                reader.clone(),
                read_right_after.clone(),
            );
            ui.add_control("Write on a worker's own backend", move || {
                value.set(value.get() + 1);
                let _ = write_on_a_worker(path.clone(), value.get());
                read_right_after.set(reader.int(INTEGER_KEY));
            });
        }
        ui.set_readout(move || {
            let _keep = &fixture;
            format!(
                "worker wrote {}   window read right after {}   window reads now {}   changed {}",
                value.get(),
                read_right_after.get(),
                reader.int(INTEGER_KEY),
                changes.get()
            )
        });
    }
}

pub(super) mod a41 {
    //! Sample for A41: where `changed` arrives. A plain write reaches another
    //! instance inside `set_*`; a write on a delayed instance reaches only that
    //! instance, and the others when it is applied. Write either way, apply, and
    //! read the emission log.

    use crate::support;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::{INTEGER_KEY, KeyfileSettingsFixture};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let Some(fixture) = KeyfileSettingsFixture::new("a41-sample") else {
            ui.set_fixture(&gtk4::Label::new(Some(
                "The GTK 4 file-chooser schema is not installed.",
            )));
            return;
        };
        let writer = fixture.settings();
        let peer = fixture.settings();
        let delayed = fixture.settings();
        delayed.delay();
        ui.set_fixture(&gtk4::Label::new(Some(
            "A writer, a peer and a delayed instance on one private keyfile backend",
        )));
        let phase = Rc::new(Cell::new("idle"));
        let log = Rc::new(RefCell::new(Vec::<String>::new()));
        for (name, settings) in [("peer", &peer), ("delayed", &delayed)] {
            let (phase, log) = (phase.clone(), log.clone());
            settings.connect_changed(Some(INTEGER_KEY), move |settings, _| {
                log.borrow_mut().push(format!(
                    "{name} {} {}",
                    settings.int(INTEGER_KEY),
                    phase.get()
                ));
            });
        }
        let _ = (peer.int(INTEGER_KEY), delayed.int(INTEGER_KEY));
        let value = Rc::new(Cell::new(500i32));
        {
            let (phase, value) = (phase.clone(), value.clone());
            ui.add_control("Plain write", move || {
                value.set(value.get() + 1);
                phase.set("inside set");
                let _ = writer.set_int(INTEGER_KEY, value.get());
                phase.set("idle");
            });
        }
        {
            let (delayed, phase, value) = (delayed.clone(), phase.clone(), value);
            ui.add_control("Delayed write", move || {
                value.set(value.get() + 1);
                phase.set("inside set");
                let _ = delayed.set_int(INTEGER_KEY, value.get());
                phase.set("idle");
            });
        }
        {
            ui.add_control("Apply", move || {
                phase.set("inside apply");
                delayed.apply();
                phase.set("idle");
            });
        }
        ui.set_readout(move || {
            let _keep = &fixture;
            let log = log.borrow();
            let tail: Vec<&String> = log.iter().rev().take(4).collect();
            format!("changed emissions {}: {tail:?}", log.len())
        });
    }
}

pub(super) mod a42 {
    //! Sample for A42: text inserted whole into a `GtkTextBuffer` gets Pango's
    //! paragraphs as lines — after `\n`, `\r`, `\r\n` and U+2029, never after
    //! U+2028 or U+0085 — while an edit splits only its own text and a deletion
    //! joins only the lines whose starts it removes. Pick a fresh case or an edit
    //! case; the readout shows the buffer's lines.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a42::{
        CASES, EDIT_CASES, edited_buffer, line_texts, pango_paragraph_starts,
    };
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let view = gtk4::TextView::new();
        view.set_monospace(true);
        ui.set_fixture(&view);
        let note = Rc::new(RefCell::new(String::new()));
        for (label, text) in CASES {
            let (view, note) = (view.clone(), note.clone());
            ui.add_control(label, move || {
                let buffer = gtk4::TextBuffer::new(None);
                buffer.set_text(text);
                view.set_buffer(Some(&buffer));
                *note.borrow_mut() = format!(
                    "{label} (fresh): pango paragraphs at {:?}",
                    pango_paragraph_starts(text)
                );
            });
        }
        for (label, initial, edit, expected) in EDIT_CASES {
            let (view, note) = (view.clone(), note.clone());
            ui.add_control(label, move || {
                view.set_buffer(Some(&edited_buffer(initial, *edit)));
                *note.borrow_mut() = format!("{label} (edited): expected {expected:?}");
            });
        }
        ui.set_readout(move || {
            let lines: Vec<String> = line_texts(&view.buffer())
                .into_iter()
                .map(|(text, chars)| format!("{text:?}:{chars}"))
                .collect();
            format!("{}   buffer lines {}", note.borrow(), lines.join(" "))
        });
    }
}

pub(super) mod a44 {
    //! Sample for A44: clearing the language inside the `insert-text`
    //! after-handler leaves the inserted text untagged. Toggle whether the handler
    //! clears the language, insert a paragraph, and read the tags on it once the
    //! main loop has drained.

    use crate::support;
    use std::cell::Cell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a44::{DowngradingView, INSERTED_CHARS};

    pub(crate) fn build(ui: &support::SampleUi) {
        let Some(fixture) = DowngradingView::new(true) else {
            ui.set_readout(|| "GtkSourceView has no html language".to_owned());
            return;
        };
        ui.set_fixture(&fixture.source.scrolled);
        let last_start = Rc::new(Cell::new(None::<i32>));
        {
            let fixture = fixture.clone();
            ui.add_control("Toggle clearing in the handler", move || {
                let flag = &fixture.clear_on_insert;
                flag.set(!flag.get());
            });
        }
        {
            let (fixture, last_start) = (fixture.clone(), last_start.clone());
            ui.add_control("Insert a paragraph", move || {
                last_start.set(Some(fixture.insert_paragraph()));
            });
        }
        ui.set_readout(move || {
            let tags = last_start
                .get()
                .map_or_default(|start| fixture.tags_from(start).join(", "));
            format!(
                "handler clears the language: {}   inserted {INSERTED_CHARS} chars, tags: [{tags}]",
                fixture.clear_on_insert.get()
            )
        });
    }
}

pub(super) mod a45 {
    //! Sample for A45: a widget unparented while its tick callback is armed never
    //! runs it, while an armed sibling kept in the tree does. "Arm both, then
    //! unparent one" does both in one turn; the readout counts each widget's
    //! ticks.

    use crate::support;
    use gtk_lush_axioms::fixtures::a45::TickPair;

    pub(crate) fn build(ui: &support::SampleUi) {
        let pair = TickPair::new();
        ui.set_fixture(&pair.container);
        {
            let pair = pair.clone();
            ui.add_control("Arm both, then unparent one", move || {
                pair.arm();
                pair.unparent_retired();
            });
        }
        ui.set_readout(move || {
            format!(
                "kept ticks {}   unparented ticks {}",
                pair.kept_ticks.get(),
                pair.retired_ticks.get()
            )
        });
    }
}
