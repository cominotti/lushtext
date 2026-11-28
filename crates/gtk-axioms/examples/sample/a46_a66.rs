// SPDX-License-Identifier: MIT OR Apache-2.0

//! Interactive builders for `a46_a66`.

pub(super) mod a46 {
    //! Sample for A46: the first toplevel this process realizes paid a one-time
    //! cost — the sample's own window, realized before it showed. Realize more
    //! windows and compare: a later realize does not pay it again.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::{fixture_window, timed_realize};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let explanation = gtk4::Label::builder()
            .label(
                "This window was the process's first toplevel, so its realize paid the one-time \
                 cost. Each button press builds and realizes another window and shows how long \
                 its realize took.",
            )
            .wrap(true)
            .margin_start(12)
            .margin_end(12)
            .margin_top(12)
            .margin_bottom(12)
            .build();
        ui.set_fixture(&explanation);
        let timings = Rc::new(RefCell::new(Vec::<i64>::new()));
        let windows = Rc::new(RefCell::new(Vec::<libadwaita::Window>::new()));
        let recorder = Rc::clone(&timings);
        let keeper = Rc::clone(&windows);
        ui.add_control("Realize another toplevel", move || {
            let window = fixture_window("A46 later toplevel");
            recorder.borrow_mut().push(timed_realize(&window));
            window.present();
            keeper.borrow_mut().push(window);
        });
        ui.set_readout(move || {
            let timings = timings.borrow();
            if timings.is_empty() {
                "no later toplevel realized yet".to_owned()
            } else {
                format!(
                    "later realizes (µs): {}",
                    timings
                        .iter()
                        .map(i64::to_string)
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            }
        });
    }
}

pub(super) mod a47 {
    //! Sample for A47: two counting widgets, one visible and one invisible.
    //! Presenting the window measured neither; the first frame's layout measured
    //! the visible one, and the invisible one has never been measured or mapped.
    //! Show it, and watch it be measured in the next frame.

    use crate::support;

    use gtk_lush_axioms::fixtures::CountingWidget;
    use gtk_lush_axioms::fixtures::a47::COUNTING_WIDTH;
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let visible = CountingWidget::new(COUNTING_WIDTH);
        let invisible = CountingWidget::new(COUNTING_WIDTH);
        invisible.set_visible(false);
        let content = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        content.append(&visible);
        content.append(&invisible);
        ui.set_fixture(&content);
        let target = invisible.clone();
        ui.add_control("Show the invisible widget", move || {
            target.set_visible(true);
        });
        let target = invisible.clone();
        ui.add_control("Hide it again", move || target.set_visible(false));
        ui.set_readout(move || {
            format!(
                "visible: measures {} allocations {} mapped {}   invisible: measures {} allocations {} mapped {}",
                visible.measures(),
                visible.allocations(),
                visible.is_mapped(),
                invisible.measures(),
                invisible.allocations(),
                invisible.is_mapped(),
            )
        });
    }
}

pub(super) mod a48 {
    //! Sample for A48: in a mapped window, making a counting widget visible, or
    //! appending a new one, measures nothing at the call; the readout shows the
    //! measure arriving in a later frame, with the frame counter at the call.

    use crate::support;
    use std::cell::Cell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::CountingWidget;
    use gtk_lush_axioms::fixtures::a47::COUNTING_WIDTH;
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let content = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        let late = CountingWidget::new(COUNTING_WIDTH);
        late.set_visible(false);
        content.append(&late);
        ui.set_fixture(&content);
        let at_call = Rc::new(Cell::new((0u32, -1i64)));
        let record = Rc::clone(&at_call);
        let target = late.clone();
        ui.add_control("Make it visible", move || {
            target.set_visible(true);
            let frame = target
                .frame_clock()
                .map_or(-1, |clock| clock.frame_counter());
            record.set((target.measures(), frame));
        });
        let parent = content;
        ui.add_control("Append another", move || {
            parent.append(&CountingWidget::new(COUNTING_WIDTH));
        });
        ui.set_readout(move || {
            let (measures, frame) = at_call.get();
            let now = late.frame_clock().map_or(-1, |clock| clock.frame_counter());
            format!(
                "at the call: measures {measures} (frame {frame})   now: measures {} (frame {now})",
                late.measures()
            )
        });
    }
}

pub(super) mod a49 {
    //! Sample for A49: a concealed `slide-down` revealer whose child requests a
    //! fixed width. While the child is visible the concealed revealer measures
    //! it at full width (the window cannot shrink below it); hide the child and
    //! the revealer measures 0 without measuring it.

    use crate::support;

    use gtk_lush_axioms::fixtures::a49::CHILD_WIDTH;
    use gtk_lush_axioms::fixtures::concealed_revealer;
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let (revealer, child) = concealed_revealer(gtk4::RevealerTransitionType::SlideDown);
        ui.set_fixture(&revealer);
        let target = child.clone();
        ui.add_control("Hide the child", move || target.set_visible(false));
        let target = child.clone();
        ui.add_control("Show the child", move || target.set_visible(true));
        let target = revealer.clone();
        ui.add_control("Toggle reveal-child", move || {
            target.set_reveal_child(!target.reveals_child());
        });
        ui.set_readout(move || {
            let (width, _, _, _) = revealer.measure(gtk4::Orientation::Horizontal, -1);
            format!(
                "child requests {CHILD_WIDTH} px, visible {}   concealed revealer measures {width} px \
                 wide   child measured {} times",
                child.is_visible(),
                child.horizontal_measures()
            )
        });
    }
}

pub(super) mod a50 {
    //! Sample for A50: a bin with a `max-width: 600sp` breakpoint whose setter
    //! writes the label. Resize the bin across the condition, or add a second
    //! matching breakpoint after map, and watch the child-visible flag drop for
    //! one frame while the bin draws a snapshot of the old state.

    use crate::support;
    use std::cell::Cell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::BreakpointFixture;
    use gtk_lush_axioms::fixtures::a50::{CONDITION_SP, MATCHING_WIDTH, WIDE_WIDTH};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = BreakpointFixture::new(WIDE_WIDTH);
        if fixture
            .add_max_width_breakpoint(CONDITION_SP, "applied")
            .is_none()
        {
            return;
        }
        ui.set_fixture(&fixture.host);
        for width in [WIDE_WIDTH, MATCHING_WIDTH] {
            let host = fixture.host.clone();
            ui.add_control(&format!("Width {width} px"), move || {
                host.set_child_width(width);
            });
        }
        let adder = fixture.clone();
        ui.add_control("Add a matching breakpoint", move || {
            let _ = adder.add_max_width_breakpoint(CONDITION_SP + 400, "added after map");
        });
        let hidden_frames = Rc::new(Cell::new(0u32));
        let counter = Rc::clone(&hidden_frames);
        let content = fixture.content.clone();
        let _tick = fixture.host.add_tick_callback(move |_, _| {
            if !content.is_child_visible() {
                counter.set(counter.get() + 1);
            }
            gtk4::glib::ControlFlow::Continue
        });
        let label = fixture.label;
        ui.set_readout(move || {
            format!(
                "label: {}   frames drawn from the snapshot so far: {}",
                label.text(),
                hidden_frames.get()
            )
        });
    }
}

pub(super) mod a51 {
    //! Sample for A51: compose a window by realizing it in one idle and
    //! presenting it in a later one, or both in one idle, and read every
    //! `after-paint` of its frame clock: whether the window was mapped, the frame
    //! counter, the frame time and the presentation time. The split order shows an
    //! unmapped, never-presented frame and a first visible frame about one
    //! `FRAME_INTERVAL` later; the merged order shows none.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a51::{Composed, FRAME_INTERVAL_US, Order};

    pub(crate) fn build(ui: &support::SampleUi) {
        let explanation = gtk4::Label::builder()
            .label(format!(
                "Each button composes a new window. 'Split' realizes it in one idle and presents \
                 it in a later one; 'Merged' does both in one idle. The readout lists the last \
                 window's frames; an unmapped frame paces the next one {FRAME_INTERVAL_US} µs later."
            ))
            .wrap(true)
            .margin_start(12)
            .margin_end(12)
            .margin_top(12)
            .margin_bottom(12)
            .build();
        ui.set_fixture(&explanation);
        let last = Rc::new(RefCell::new(None::<Composed>));
        for (label, order) in [
            ("Split: realize, then present", Order::Split),
            ("Merged: realize and present", Order::Merged),
        ] {
            let slot = Rc::clone(&last);
            ui.add_control(label, move || {
                slot.replace(Some(Composed::queue(order, "A51 sample window")));
            });
        }
        ui.set_readout(move || {
            let last = last.borrow();
            let Some(composed) = last.as_ref() else {
                return "no window composed yet".to_owned();
            };
            let paints = composed.paints();
            let first_time = paints.first().map_or(0, |paint| paint.frame_time_us);
            paints
                .iter()
                .take(4)
                .map(|paint| {
                    format!(
                        "#{} {} +{} µs presented {}",
                        paint.counter,
                        if paint.mapped { "mapped" } else { "UNMAPPED" },
                        paint.frame_time_us - first_time,
                        composed.presentation_us(paint.counter) != 0
                    )
                })
                .collect::<Vec<_>>()
                .join("   ")
        });
    }
}

pub(super) mod a52 {
    //! Sample for A52: two views of one buffer; "Unparent the right view" removes
    //! it from the window but keeps it alive, and "Grow the paragraph" appends
    //! text. The readout shows the paragraph height each view's layout records:
    //! the unparented view's grows too, because it still lays the buffer out.

    use crate::support;
    use gtk_lush_axioms::fixtures::a52::{APPENDED_CHARS, SharedBufferViews};

    pub(crate) fn build(ui: &support::SampleUi) {
        let views = SharedBufferViews::new();
        ui.set_fixture(&views.container);
        {
            let views = views.clone();
            ui.add_control("Unparent the right view", move || views.unparent_retired());
        }
        {
            let views = views.clone();
            ui.add_control("Grow the paragraph", move || {
                views.grow_paragraph(APPENDED_CHARS);
            });
        }
        ui.set_readout(move || {
            format!(
                "kept paragraph height {}   unparented paragraph height {}",
                SharedBufferViews::paragraph_height(&views.kept.view),
                SharedBufferViews::paragraph_height(&views.retired.view)
            )
        });
    }
}

pub(super) mod a53 {
    //! Sample for A53: two long paragraphs in a word-wrapping view. "Tag the first
    //! character" puts a wrap-mode-none tag on the first paragraph's first
    //! character only, which unwraps that whole paragraph; "Type before it"
    //! inserts an untagged character in front, and the paragraph wraps again.

    use crate::support;
    use gtk_lush_axioms::fixtures::a53::FirstCharacterWrap;

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = FirstCharacterWrap::new();
        ui.set_fixture(&fixture.fixture.scrolled);
        {
            let fixture = fixture.clone();
            ui.add_control("Tag the first character", move || {
                fixture.tag_first_character();
            });
        }
        {
            let fixture = fixture.clone();
            ui.add_control("Type before it", move || {
                fixture.insert_at_paragraph_start();
            });
        }
        ui.set_readout(move || {
            format!(
                "first paragraph height {}   second paragraph height {}",
                fixture.paragraph_height(0),
                fixture.paragraph_height(1)
            )
        });
    }
}

pub(super) mod a54 {
    //! Sample for A54: a view with the cursor in the middle of a long paragraph.
    //! "Ask for surrounding text" queries the view's input-method context; GTK's
    //! own answer starts at the paragraph's start. "Connect a bounded answer"
    //! connects a handler answering with a short window after the view's; the
    //! readout shows it is never called and the answer stays the paragraph.
    //! "Time the answer on 50k characters" records, on a second view, the median
    //! of five answers on a 50,000-character paragraph: cold, repeated, and right
    //! after a one-character insert.

    use crate::support;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::TextViewFixture;
    use gtk_lush_axioms::fixtures::a54::{
        COST_PARAGRAPH_CHARS, connect_bounded_answer, fixture, surrounding_costs, view_im_context,
    };
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = fixture();
        ui.set_fixture(&fixture.scrolled);
        let note = Rc::new(RefCell::new(String::from("not asked yet")));
        {
            let (view, note) = (fixture.view.clone(), note.clone());
            ui.add_control("Ask for surrounding text", move || {
                let answer = view_im_context(&view).and_then(|im| im.surrounding_with_selection());
                *note.borrow_mut() = answer.map_or_else(
                    || "no answer".to_owned(),
                    |(text, cursor, _)| {
                        format!(
                            "{} characters, cursor at byte {cursor}",
                            text.chars().count()
                        )
                    },
                );
            });
        }
        let costs = Rc::new(RefCell::new(String::from("not timed yet")));
        {
            let costs = costs.clone();
            let costly = TextViewFixture::new(gtk4::WrapMode::Word);
            ui.add_control("Time the answer on 50k characters", move || {
                *costs.borrow_mut() = view_im_context(&costly.view).map_or_else(
                    || "no input-method context".to_owned(),
                    |im| {
                        let measured = surrounding_costs(&costly, &im);
                        format!(
                            "{COST_PARAGRAPH_CHARS} characters, median of 5: cold {} µs, repeat {} µs, \
                             after an insert {} µs",
                            measured.cold_us, measured.repeat_us, measured.after_insert_us
                        )
                    },
                );
            });
        }
        let calls: Rc<RefCell<Option<Rc<Cell<u32>>>>> = Rc::default();
        {
            let (view, calls) = (fixture.view, calls.clone());
            ui.add_control("Connect a bounded answer", move || {
                if calls.borrow().is_none()
                    && let Some(im) = view_im_context(&view)
                {
                    *calls.borrow_mut() = Some(connect_bounded_answer(&im, &view));
                }
            });
        }
        ui.set_readout(move || {
            let later = calls.borrow().as_ref().map_or_else(
                || "not connected".to_owned(),
                |calls| format!("called {} times", calls.get()),
            );
            format!(
                "last answer: {}; bounded handler: {later}\ncost: {}",
                note.borrow(),
                costs.borrow()
            )
        });
    }
}

pub(super) mod a59 {
    //! Sample for A59: a protected-configuration text view (not editable, no
    //! cursor). Click, middle-click, right-click and drag in it with and without
    //! the capture-phase claim: without it the view's own gestures move the
    //! insert mark, select and open the context menu; with it nothing changes.
    //! `--check` drives the presses through the headless compositor.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a59::{
        CaptureClaim, mark_state, observe_stock_gestures, popover_visible, protected_view,
    };
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = protected_view();
        let log = observe_stock_gestures(&fixture.view);
        ui.set_fixture(&fixture.scrolled);
        let claim: Rc<RefCell<Option<CaptureClaim>>> = Rc::new(RefCell::new(None));
        {
            let (fixture, claim) = (fixture.clone(), claim.clone());
            ui.add_control("Toggle the capture claim", move || {
                let current = claim.borrow_mut().take();
                match current {
                    Some(installed) => installed.remove(&fixture.view),
                    None => *claim.borrow_mut() = Some(CaptureClaim::install(&fixture.view)),
                }
            });
        }
        {
            let (fixture, log) = (fixture.clone(), log.clone());
            ui.add_control("Reset marks and counts", move || {
                fixture.buffer.place_cursor(&fixture.buffer.start_iter());
                if let Some(log) = &log {
                    log.clear();
                }
            });
        }
        ui.set_readout(move || {
            let state = mark_state(&fixture);
            let (pressed, drags) = log.as_ref().map_or((Vec::new(), 0), |log| {
                (log.pressed.borrow().clone(), log.drag_updates.get())
            });
            format!(
                "claim installed {}   insert {}   selection bound {}   menu open {}\n\
                 view's click gesture pressed (buttons) {pressed:?}   drag updates {drags}",
                claim.borrow().is_some(),
                state.insert,
                state.selection_bound,
                popover_visible(&fixture.view)
            )
        });
    }
}

pub(super) mod a60 {
    //! Sample for A60: a text view using the probe input method beside a
    //! button. Toggle `editable`, move focus between the button and the view and
    //! type: the readout shows whether the view's key controller carries an
    //! input-method context and what the input method was asked for.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a60::{focus_pair, key_controller_has_im};
    use gtk_lush_axioms::fixtures::take_im_requests;
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let Some((content, button, fixture)) = focus_pair() else {
            ui.set_readout(|| "the probe input method could not be registered".to_owned());
            return;
        };
        ui.set_fixture(&content);
        {
            let view = fixture.view.clone();
            ui.add_control("Toggle editable", move || {
                view.set_editable(!view.is_editable());
            });
        }
        ui.add_control("Focus the button", move || {
            button.grab_focus();
        });
        {
            let view = fixture.view.clone();
            ui.add_control("Focus the view", move || {
                view.grab_focus();
            });
        }
        let seen = Rc::new(RefCell::new(Vec::new()));
        ui.set_readout(move || {
            seen.borrow_mut().extend(
                take_im_requests()
                    .into_iter()
                    .map(|request| request.trigger),
            );
            let mut seen = seen.borrow_mut();
            let excess = seen.len().saturating_sub(12);
            seen.drain(..excess);
            format!(
                "editable {}   key controller has an input method {:?}\nlast input-method requests: {}",
                fixture.view.is_editable(),
                key_controller_has_im(&fixture.view),
                seen.join(", ")
            )
        });
    }
}

pub(super) mod a61 {
    //! Sample for A61: a cursor-less view with caret browsing and the
    //! move-cursor intercept switchable. With caret browsing on, Page Down moves
    //! the insert mark; with the intercept installed it only scrolls.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a34::{caret_and_scroll, cursorless_view, page_down};
    use gtk_lush_axioms::fixtures::a61::{connect_intercept, marks};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = cursorless_view();
        ui.set_fixture(&fixture.scrolled);
        let intercept = Rc::new(RefCell::new(None));
        {
            let (fixture, intercept) = (fixture.clone(), intercept.clone());
            ui.add_control("Toggle the intercept", move || {
                let current = intercept.borrow_mut().take();
                match current {
                    Some((handler, _)) => fixture.view.disconnect(handler),
                    None => *intercept.borrow_mut() = Some(connect_intercept(&fixture)),
                }
            });
        }
        ui.add_control("Toggle caret browsing", || {
            if let Some(settings) = gtk4::Settings::default() {
                settings.set_gtk_keynav_use_caret(!settings.is_gtk_keynav_use_caret());
            }
        });
        {
            let fixture = fixture.clone();
            ui.add_control("Page Down (move-cursor)", move || page_down(&fixture));
        }
        ui.set_readout(move || {
            let (_, scroll) = caret_and_scroll(&fixture);
            let (insert, bound) = marks(&fixture);
            let browsing =
                gtk4::Settings::default().is_some_and(|settings| settings.is_gtk_keynav_use_caret());
            format!(
                "intercept {}   caret browsing {browsing}   insert {insert}   selection bound {bound}   \
                 scroll {scroll:.0}",
                intercept.borrow().is_some()
            )
        });
    }
}

pub(super) mod a63 {
    //! Sample for A63: a text view's drag-and-drop controllers. Drop a string on
    //! it (as GTK's drop dispatch does), toggle `editable`, remove the drop
    //! target: a non-editable view refuses the drop, and once removed there is no
    //! drop target. Dragging text from another application onto the view shows
    //! the same.

    use crate::support;
    use std::cell::Cell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a63::{DOCUMENT, dnd_census, dnd_view, drop_text};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = dnd_view();
        ui.set_fixture(&fixture.scrolled);
        let last = Rc::new(Cell::new(None));
        {
            let (fixture, last) = (fixture.clone(), last.clone());
            ui.add_control("Drop a string at the start", move || {
                last.set(
                    dnd_census(&fixture.view)
                        .drop_targets
                        .first()
                        .map(|target| drop_text(target, 5.0, 5.0)),
                );
            });
        }
        {
            let view = fixture.view.clone();
            ui.add_control("Toggle editable", move || {
                view.set_editable(!view.is_editable());
            });
        }
        {
            let view = fixture.view.clone();
            ui.add_control("Remove the drop target", move || {
                for target in dnd_census(&view).drop_targets {
                    view.remove_controller(&target);
                }
            });
        }
        {
            let buffer = fixture.buffer.clone();
            ui.add_control("Reset the text", move || buffer.set_text(DOCUMENT));
        }
        ui.set_readout(move || {
            let census = dnd_census(&fixture.view);
            format!(
                "editable {}   drop targets {}   drop-motion {}   drag sources {}\nlast drop answered {:?}",
                fixture.view.is_editable(),
                census.drop_targets.len(),
                census.drop_motion,
                census.drag_sources,
                last.get()
            )
        });
    }
}

pub(super) mod a64 {
    //! Sample for A64: a non-editable source view. Press Ctrl+A, F7,
    //! Ctrl+Shift+A (on the 42) or Shift+F10 in it, or emit change-case and
    //! join-lines, with and without the guards: without them the buffer, the
    //! marks or cursor-visible change although the view is not editable.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a64::{
        NUMBER_OFFSET, menu_key_claim, preempt_signals, reset, source_view, view_state,
    };
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let (scrolled, view, _buffer) = source_view();
        view.set_editable(false);
        ui.set_fixture(&scrolled);
        let guards = Rc::new(RefCell::new(None));
        {
            let (view, guards) = (view.clone(), guards.clone());
            ui.add_control("Toggle the guards", move || {
                let current = guards.borrow_mut().take();
                if let Some((handlers, claim)) = current {
                    for handler in handlers {
                        view.disconnect(handler);
                    }
                    view.remove_controller(&claim);
                } else {
                    let claim = menu_key_claim();
                    view.add_controller(claim.clone());
                    *guards.borrow_mut() = Some((preempt_signals(&view), claim));
                }
            });
        }
        {
            let view = view.clone();
            ui.add_control("Reset (cursor in 42)", move || {
                reset(&view, NUMBER_OFFSET, NUMBER_OFFSET);
                view.grab_focus();
            });
        }
        {
            let view = view.clone();
            ui.add_control("Emit change-case (upper) on 'value'", move || {
                reset(&view, 0, 5);
                view.emit_by_name::<()>("change-case", &[&sourceview5::ChangeCaseType::Upper]);
            });
        }
        {
            let view = view.clone();
            ui.add_control("Emit join-lines", move || {
                reset(&view, 0, 40);
                view.emit_by_name::<()>("join-lines", &[]);
            });
        }
        ui.set_readout(move || {
            let state = view_state(&view);
            format!(
                "guards {}   editable {}   insert {}   bound {}   cursor-visible {}\n{}",
                guards.borrow().is_some(),
                view.is_editable(),
                state.insert,
                state.bound,
                state.cursor_visible,
                state.text.trim_end()
            )
        });
    }
}

pub(super) mod a65 {
    //! Sample for A65: insert a 1 or 4 MiB tail hidden after a short head with
    //! one insert_with_tags: the paragraph stays as tall (wrapping) and as wide
    //! (not wrapping) as the head alone. The readout shows the insert's and the
    //! first validation's time.

    use crate::support;
    use std::cell::Cell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a65::{head, insert_hidden_tail, paragraph_extent, tail};
    use gtk_lush_axioms::fixtures::{TextViewFixture, invisible_tag};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = TextViewFixture::new(gtk4::WrapMode::WordChar);
        let tag = invisible_tag(&fixture.buffer);
        fixture.buffer.set_text(&head());
        ui.set_fixture(&fixture.scrolled);
        let last = Rc::new(Cell::new((0usize, 0u128, 0u128)));
        for mib in [1usize, 4] {
            let (fixture, tag, last) = (fixture.clone(), tag.clone(), last.clone());
            ui.add_control(&format!("Head + {mib} MiB hidden tail"), move || {
                fixture.buffer.set_text(&head());
                let (insert, validate) = insert_hidden_tail(&fixture, &tag, &tail(mib));
                last.set((mib, insert, validate));
            });
        }
        {
            let buffer = fixture.buffer.clone();
            ui.add_control("Head alone", move || buffer.set_text(&head()));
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
            let (height, width) = paragraph_extent(&fixture);
            let (mib, insert, validate) = last.get();
            format!(
                "characters {}   paragraph height {height}   layout width {width:.0}\n\
                 last: {mib} MiB, insert {insert} µs, first validation {validate} µs",
                fixture.buffer.char_count()
            )
        });
    }
}

pub(super) mod a66 {
    //! Sample for A66: time one 64 Ki-character chunk read from a two-million
    //! character single-line buffer at each depth, by character offset and by
    //! line and byte index, and the two whole-paragraph walks.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Instant;

    use gtk_lush_axioms::fixtures::a66::{
        DEPTHS, PARAGRAPH_CHARS, read_by_line_index, read_by_offset, single_segment_buffer,
        walk_by_line_index, walk_by_mark,
    };
    use gtk_lush_axioms::fixtures::{ParagraphKind, paragraph};

    fn micros(work: impl FnOnce()) -> u128 {
        let started = Instant::now();
        work();
        started.elapsed().as_micros()
    }

    pub(crate) fn build(ui: &support::SampleUi) {
        let text = paragraph(ParagraphKind::Ascii, PARAGRAPH_CHARS, 66);
        let report = Rc::new(RefCell::new("press a button".to_owned()));
        ui.set_fixture(&gtk4::Label::new(Some(
            "no view: the buffer is not displayed",
        )));
        {
            let (text, report) = (text.clone(), report.clone());
            ui.add_control("Time chunk reads", move || {
                let buffer = single_segment_buffer(&text);
                let rows: Vec<String> = DEPTHS
                    .iter()
                    .map(|&depth| {
                        let offset = micros(|| drop(read_by_offset(&buffer, depth)));
                        let index = micros(|| drop(read_by_line_index(&buffer, depth)));
                        format!(
                            "{}k: offset {offset} µs, byte index {index} µs",
                            depth / 1024
                        )
                    })
                    .collect();
                *report.borrow_mut() = rows.join("\n");
            });
        }
        {
            let report = report.clone();
            ui.add_control("Time both walks", move || {
                let mark_total: u128 = walk_by_mark(&single_segment_buffer(&text)).1.iter().sum();
                let index_total: u128 = walk_by_line_index(&single_segment_buffer(&text))
                    .1
                    .iter()
                    .sum();
                *report.borrow_mut() =
                    format!("mark walk {mark_total} µs   byte-index walk {index_total} µs");
            });
        }
        ui.set_readout(move || report.borrow().clone());
    }
}
