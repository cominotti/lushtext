// SPDX-License-Identifier: MIT OR Apache-2.0

//! Interactive builders for `a112_a135`.

pub(super) mod a112 {
    //! Sample for A112: a text view's vertical adjustment, logging each
    //! `changed` and `value-changed` with the value it read. "Scroll to line
    //! 1,000" calls `scroll_to_mark` (value-changed to a value no changed
    //! carried); resizing the window reconfigures the adjustment (changed first,
    //! already carrying the value its value-changed then reports).

    use crate::support;
    use gtk_lush_axioms::fixtures::a112::{EmissionLog, document_view, scroll_to_target};

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = document_view();
        ui.set_fixture(&fixture.scrolled);
        let log = EmissionLog::attach(&fixture.scrolled.vadjustment());
        ui.add_control("Scroll to line 1,000", move || scroll_to_target(&fixture));
        ui.set_readout(move || {
            let emissions = log.emissions.borrow();
            let tail = emissions.len().saturating_sub(4);
            format!("last emissions {:?}", &emissions[tail..])
        });
    }
}

pub(super) mod a113 {
    //! Sample for A113: a text view with a 6 px top margin. "Scroll to line one"
    //! asks GTK for the aligned scroll to the first line (`scroll_to_iter`,
    //! `use_align`, `yalign` 0): the value comes to rest at the top margin, and
    //! the margin scrolls out of sight. "Rest at lower" sets the value to
    //! `lower`, which shows it again.

    use crate::support;
    use gtk_lush_axioms::fixtures::a113::{document_view, scroll_to_first_line};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = document_view();
        ui.set_fixture(&fixture.scrolled);
        let adjustment = fixture.scrolled.vadjustment();
        ui.add_control("Scroll to line one", {
            let fixture = fixture.clone();
            move || scroll_to_first_line(&fixture, false)
        });
        ui.add_control("Rest at lower", {
            let adjustment = adjustment.clone();
            move || adjustment.set_value(adjustment.lower())
        });
        ui.set_readout(move || {
            format!(
                "value {:.1}, lower {:.1}, top margin {}",
                adjustment.value(),
                adjustment.lower(),
                fixture.view.top_margin()
            )
        });
    }
}

pub(super) mod a114 {
    //! Sample for A114: two directory rows, the first expanded over 4,096
    //! children so the second lies far outside the realized band. "Hold far row"
    //! fetches the second row's object and connects a counting
    //! `notify::expanded` handler to it; "Drop and toggle" drops it and toggles
    //! the row through a fresh fetch, which the dead object's handler never sees.

    use crate::support;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a114::row_object_fixture;
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = Rc::new(row_object_fixture());
        ui.set_fixture(&fixture.scroller);
        let held: Rc<RefCell<Option<gtk4::TreeListRow>>> = Rc::new(RefCell::new(None));
        let notified = Rc::new(Cell::new(0u32));
        let dead = Rc::new(Cell::new(false));
        {
            let (fixture, held, notified) =
                (Rc::clone(&fixture), Rc::clone(&held), Rc::clone(&notified));
            ui.add_control("Hold far row", move || {
                if let Some(row) = fixture.second_row() {
                    let notified = Rc::clone(&notified);
                    row.connect_notify_local(Some("expanded"), move |_, _| {
                        notified.set(notified.get() + 1);
                    });
                    held.replace(Some(row));
                }
            });
        }
        {
            let (fixture, held, dead) = (Rc::clone(&fixture), Rc::clone(&held), Rc::clone(&dead));
            ui.add_control("Drop and toggle", move || {
                let weak = held.take().map(|row| row.downgrade());
                dead.set(weak.is_some_and(|weak| weak.upgrade().is_none()));
                if let Some(row) = fixture.second_row() {
                    row.set_expanded(!row.is_expanded());
                }
            });
        }
        ui.set_readout(move || {
            format!(
                "held {} · handler fired {} · dropped object died {}",
                held.borrow().is_some(),
                notified.get(),
                dead.get()
            )
        });
    }
}

pub(super) mod a115 {
    //! Sample for A115: a labelled widget with an accessible description. The
    //! readout shows `GTK_A11Y`, the widget's AT context type, whether the
    //! description is queryable, and whether `org.a11y.Bus` is on the session
    //! bus. Run it with `GTK_A11Y=test` and without to compare. `--check` runs
    //! the probe, whose control runs in a nested private session.

    use crate::support;
    use gtk_lush_axioms::{A11Y_BUS_NAME, session_bus_has_name};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let label = gtk4::Label::new(Some("A labelled fixture"));
        label.update_property(&[gtk4::accessible::Property::Description(
            "the accessible property the probe reads back",
        )]);
        ui.set_fixture(&label);
        // Changing the description shows the AT context keeping state under
        // every backend; only `atspi` also exports it on a bus.
        let edited = label.clone();
        ui.add_control("Change the description", move || {
            edited.update_property(&[gtk4::accessible::Property::Description(
                "a description changed from the sample",
            )]);
        });
        ui.set_readout(move || {
            let bus = session_bus_has_name(A11Y_BUS_NAME)
                .map_or_else(|error| format!("unknown ({error})"), |present| present.to_string());
            format!(
                "GTK_A11Y={}; AT context: {}; description queryable: {}; {A11Y_BUS_NAME} on the bus: {bus}",
                std::env::var("GTK_A11Y").unwrap_or_else(|_| "(unset)".to_owned()),
                label.at_context().type_().name(),
                gtk4::test_accessible_has_property(&label, gtk4::AccessibleProperty::Description),
            )
        });
    }
}

pub(super) mod a116 {
    //! Sample for A116: a plain Libadwaita window. The readout shows
    //! `ADW_DISABLE_PORTAL`, `GDK_DEBUG`, the style manager's color scheme, and
    //! whether `org.freedesktop.portal.Desktop` is on the session bus. Run it
    //! with `ADW_DISABLE_PORTAL=1` and without to compare. `--check` runs the
    //! probe, whose control runs in a nested private session.

    use crate::support;
    use gtk_lush_axioms::{PORTAL_DESKTOP_NAME, session_bus_has_name};

    pub(crate) fn build(ui: &support::SampleUi) {
        let label = gtk4::Label::new(Some(
            "Libadwaita initialized for this window; with ADW_DISABLE_PORTAL unset it asked the \
             settings portal for the color scheme.",
        ));
        label.set_wrap(true);
        ui.set_fixture(&label);
        // Libadwaita follows the portal's color scheme only while it uses the
        // portal; forcing a scheme shows the style manager answering locally.
        ui.add_control("Follow the system scheme", || {
            libadwaita::StyleManager::default().set_color_scheme(libadwaita::ColorScheme::Default);
        });
        ui.add_control("Force dark", || {
            libadwaita::StyleManager::default()
                .set_color_scheme(libadwaita::ColorScheme::ForceDark);
        });
        ui.set_readout(|| {
            let bus = session_bus_has_name(PORTAL_DESKTOP_NAME)
                .map_or_else(|error| format!("unknown ({error})"), |present| present.to_string());
            let variable = |key: &str| std::env::var(key).unwrap_or_else(|_| "(unset)".to_owned());
            format!(
                "ADW_DISABLE_PORTAL={}; GDK_DEBUG={}; color scheme: {:?}; {PORTAL_DESKTOP_NAME} on the bus: {bus}",
                variable("ADW_DISABLE_PORTAL"),
                variable("GDK_DEBUG"),
                libadwaita::StyleManager::default().color_scheme(),
            )
        });
    }
}

pub(super) mod a117 {
    //! Sample for A117: announcing through a `GtkTestATContext` kills the
    //! process. The fixture is a label; the two controls run the announcement in
    //! a child of this sample, under `GTK_A11Y=test` and under `GTK_A11Y=none`,
    //! so the crash never takes the sample window with it. The readout shows
    //! this window's own AT context and each child's outcome (the `test` child is
    //! killed by signal 11; the `none` child returns and exits 0). `--check` runs
    //! the probe.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::announce_in_child;
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let label = gtk4::Label::new(Some("A labelled fixture"));
        ui.set_fixture(&label);
        let outcomes = Rc::new(RefCell::new(Vec::<String>::new()));
        for backend in ["test", "none"] {
            let outcomes = Rc::clone(&outcomes);
            ui.add_control(
                &format!("Announce in a GTK_A11Y={backend} child"),
                move || {
                    let outcome = announce_in_child(backend).map_or_else(
                        |error| format!("did not start ({error})"),
                        |outcome| outcome.summary(),
                    );
                    outcomes
                        .borrow_mut()
                        .push(format!("GTK_A11Y={backend}: {outcome}"));
                },
            );
        }
        ui.set_readout(move || {
            let own = if std::env::var("GTK_A11Y").as_deref() == Ok("none") {
                "(no context)".to_owned()
            } else {
                label.at_context().type_().name().to_owned()
            };
            let children = outcomes.borrow();
            let last = if children.is_empty() {
                "no child run yet".to_owned()
            } else {
                children.join("; ")
            };
            format!(
                "GTK_A11Y={}; this window's AT context: {own}; {last}",
                std::env::var("GTK_A11Y").unwrap_or_else(|_| "(unset)".to_owned()),
            )
        });
    }
}

pub(super) mod a118 {
    //! Sample for A118: a directory row expanded over 256 entries with 400 rows
    //! after it. "Remove 16 bound" removes the first 16 children (their row
    //! widgets are destroyed, and as many created for the rows moving into the
    //! band); "Remove unbound after" removes the children after the band (no row
    //! widget changes). The readout counts the row widgets created and destroyed.

    use crate::support;
    use gtk_lush_axioms::fixtures::a118::{AFTER_ROWS, SMALL_CHILDREN, tree_fixture};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = tree_fixture(SMALL_CHILDREN, AFTER_ROWS);
        ui.set_fixture(&fixture.column);
        {
            let fixture = fixture.clone();
            ui.add_control("Remove 16 bound", move || {
                let _ = fixture.remove_children(0, 16.min(fixture.children.n_items()));
            });
        }
        {
            let fixture = fixture.clone();
            ui.add_control("Remove unbound after", move || {
                if let Some(&high) = fixture.bound_children().last() {
                    let len = fixture.children.n_items();
                    if high + 1 < len {
                        let _ = fixture.remove_children(high + 1, len - high - 1);
                    }
                }
            });
        }
        {
            let fixture = fixture.clone();
            ui.add_control("Reset counters", move || fixture.counters.reset());
        }
        ui.set_readout(move || {
            format!(
                "children {}, bound {}; created {}, destroyed {}",
                fixture.children.n_items(),
                fixture.bound().len(),
                fixture.counters.setups.get(),
                fixture.counters.teardowns.get()
            )
        });
    }
}

pub(super) mod a122 {
    //! Sample for A122: a text view with an `extend-selection` handler that
    //! answers FALSE. Double-click a word: the handler passes the emission on and
    //! GtkTextView selects the word. "Answer TRUE" makes the handler claim the
    //! emission instead, and a double click no longer selects the word; "Answer
    //! FALSE" passes it on again.

    use crate::support;
    use std::cell::Cell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a122::{connect_answer, document_view};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = document_view();
        ui.set_fixture(&fixture.scrolled);
        let answer = Rc::new(Cell::new(false));
        let (_handler, calls) = connect_answer(&fixture.view, Rc::clone(&answer), false);
        ui.add_control("Answer TRUE", {
            let answer = Rc::clone(&answer);
            move || answer.set(true)
        });
        ui.add_control("Answer FALSE", {
            let answer = Rc::clone(&answer);
            move || answer.set(false)
        });
        ui.set_readout(move || {
            let selection = fixture
                .buffer
                .selection_bounds()
                .map(|(start, end)| fixture.buffer.text(&start, &end, false).to_string())
                .unwrap_or_default();
            format!(
                "handler answers {}, {} emissions seen, selection {selection:?}",
                if answer.get() { "TRUE" } else { "FALSE" },
                calls.get()
            )
        });
    }
}

pub(super) mod a127 {
    //! Sample for A127: a regex Replace All in a GtkSourceView buffer. Each
    //! button runs `replace_all` with one replacement on a fresh copy of the
    //! text, so `\2-\1`, `\g<first>!`, `\g<1>0` and `$1` show how GRegex
    //! expands references: `$1` stays literal.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a127::{DOCUMENT, EXPANSIONS, PATTERN, replace_all_with};

    pub(crate) fn build(ui: &support::SampleUi) {
        let label = gtk4::Label::new(Some(DOCUMENT));
        label.set_selectable(true);
        ui.set_fixture(&label);
        let last = Rc::new(RefCell::new(String::from("none yet")));
        for (replacement, _) in EXPANSIONS {
            let label = label.clone();
            let last = Rc::clone(&last);
            ui.add_control(&format!("Replace with {replacement}"), move || {
                let result = replace_all_with(replacement);
                let text = match &result {
                    Ok((_, text)) => text.clone(),
                    Err(error) => error.clone(),
                };
                label.set_text(&text);
                *last.borrow_mut() = format!("{replacement} -> {result:?}");
            });
        }
        ui.set_readout(move || {
            format!(
                "pattern {PATTERN} over {DOCUMENT:?}\nlast: {}",
                last.borrow()
            )
        });
    }
}

pub(super) mod a128 {
    //! Sample for A128: the occurrences of "foo" that GtkSourceView finds with
    //! at-word-boundaries on, plain-text and regex, beside the ones workspace
    //! search's whole-word rule finds, on an ASCII-identifier line and on a
    //! non-ASCII one. "Show one line" switches the shown fixture between the
    //! two.

    use crate::support;
    use gtk_lush_axioms::fixtures::a128::{
        ASCII_DOCUMENT, NEEDLE, UNICODE_DOCUMENT, UNICODE_NEEDLE, ascii_whole_word_offsets,
        unicode_whole_word_offsets, word_boundary_offsets,
    };

    pub(crate) fn build(ui: &support::SampleUi) {
        let label = gtk4::Label::new(Some(&format!("{ASCII_DOCUMENT}\n{UNICODE_DOCUMENT}")));
        ui.set_fixture(&label);
        ui.add_control("Show one line", move || {
            let next = if label.text() == ASCII_DOCUMENT {
                UNICODE_DOCUMENT
            } else {
                ASCII_DOCUMENT
            };
            label.set_text(next);
        });
        ui.set_readout(move || {
            format!(
                "ASCII, \"{NEEDLE}\": workspace {:?}, plain {:?}, regex {:?}\n\
                 non-ASCII, \"{UNICODE_NEEDLE}\": workspace {:?}, plain {:?}, regex {:?}",
                ascii_whole_word_offsets(ASCII_DOCUMENT, NEEDLE),
                word_boundary_offsets(ASCII_DOCUMENT, NEEDLE, false),
                word_boundary_offsets(ASCII_DOCUMENT, NEEDLE, true),
                unicode_whole_word_offsets(UNICODE_DOCUMENT, UNICODE_NEEDLE),
                word_boundary_offsets(UNICODE_DOCUMENT, UNICODE_NEEDLE, false),
                word_boundary_offsets(UNICODE_DOCUMENT, UNICODE_NEEDLE, true),
            )
        });
    }
}

pub(super) mod a129 {
    //! Sample for A129: each Rust-`regex` construct "Open and Replace in Editor"
    //! passes through, compiled by GtkSourceView's GRegex search over one line,
    //! with the first match it finds beside the one the Rust engine finds.
    //! "Add an invalid pattern" shows the compile error GRegex reports for `[`,
    //! the probe's control.

    use crate::support;
    use std::cell::Cell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a129::{CONSTRUCTS, DOCUMENT, first_match};

    pub(crate) fn build(ui: &support::SampleUi) {
        let label = gtk4::Label::new(Some(DOCUMENT));
        ui.set_fixture(&label);
        let invalid = Rc::new(Cell::new(false));
        ui.add_control("Add an invalid pattern", {
            let invalid = Rc::clone(&invalid);
            move || invalid.set(true)
        });
        ui.set_readout(move || {
            let mut lines: Vec<String> = CONSTRUCTS
                .iter()
                .map(|(name, pattern, expected)| {
                    format!(
                        "{name}: {pattern} -> {:?} (Rust: {expected})",
                        first_match(pattern)
                    )
                })
                .collect();
            if invalid.get() {
                lines.push(format!("invalid: [ -> {:?}", first_match("[")));
            }
            lines.join("\n")
        });
    }
}

pub(super) mod a132 {
    //! Sample for A132: a tab strip of many tabs. "Forward one page" writes the
    //! unpinned scroller's adjustment from outside the bar, as LushText's scroll
    //! button does; the tabs move by the page increment and stay there. "Select
    //! last tab" starts the strip's own scroll animation; "Right-to-left" flips
    //! the bar's direction.

    use crate::support;
    use gtk_lush_axioms::fixtures::a132::{describe_adjustment, fixture, write_scroll_value};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let strip = std::rc::Rc::new(fixture());
        ui.set_fixture(&strip.root);
        ui.add_control("Forward one page", {
            let strip = std::rc::Rc::clone(&strip);
            move || {
                if let Some(scroller) = strip.unpinned() {
                    let adjustment = scroller.hadjustment();
                    let target = (adjustment.value() + adjustment.page_increment())
                        .min(adjustment.upper() - adjustment.page_size());
                    write_scroll_value(&strip, target);
                }
            }
        });
        ui.add_control("Select last tab", {
            let strip = std::rc::Rc::clone(&strip);
            move || {
                if let Some(page) = strip.pages().last() {
                    strip.tab_view.set_selected_page(page);
                }
            }
        });
        ui.add_control("Right-to-left", {
            move || {
                let next = if gtk4::Widget::default_direction() == gtk4::TextDirection::Rtl {
                    gtk4::TextDirection::Ltr
                } else {
                    gtk4::TextDirection::Rtl
                };
                gtk4::Widget::set_default_direction(next);
            }
        });
        ui.set_readout(move || {
            strip.unpinned().map_or_else(
                || "no unpinned scroller found".to_owned(),
                |scroller| describe_adjustment(&scroller.hadjustment()),
            )
        });
    }
}

pub(super) mod a133 {
    //! Sample for A133: a tab strip that starts with two tabs. Add tabs until it
    //! overflows and watch `is-overflowing`; attach the three-button end widget
    //! and see the unpinned tabs keep overflowing and the bar keep its height.
    //! "Re-announce selection" notifies the unchanged `selected-page`: scroll the
    //! strip away from the selected tab first and watch it scroll back.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a133::{end_group, fixture, overflows, record_notifies};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let strip = Rc::new(fixture());
        ui.set_fixture(&strip.root);
        let notifies = record_notifies(&strip);
        ui.add_control("Add tab", {
            let strip = Rc::clone(&strip);
            move || {
                let _ = strip.append_tab();
            }
        });
        let group: Rc<RefCell<Option<gtk4::Box>>> = Rc::new(RefCell::new(None));
        ui.add_control("Toggle end widget", {
            let strip = Rc::clone(&strip);
            let group = Rc::clone(&group);
            move || {
                let attached = group.borrow_mut().take();
                if attached.is_some() {
                    strip.bar.set_end_action_widget(None::<&gtk4::Widget>);
                } else {
                    let widget = end_group();
                    strip.bar.set_end_action_widget(Some(&widget));
                    group.replace(Some(widget));
                }
            }
        });
        ui.add_control("Re-announce selection", {
            let strip = Rc::clone(&strip);
            move || strip.tab_view.notify("selected-page")
        });
        ui.set_readout(move || {
            let unpinned = strip
                .unpinned()
                .is_some_and(|scroller| overflows(&scroller.hadjustment()));
            format!(
                "{} tabs, is-overflowing {}, unpinned overflows {unpinned}, bar height {}, {} notifies",
                strip.tab_view.n_pages(),
                strip.bar.is_overflowing(),
                strip.bar.height(),
                notifies.borrow().len()
            )
        });
    }
}

pub(super) mod a134 {
    //! Sample for A134: a popover repositioned right after its first buffer is
    //! committed. GTK 4.24 prints `gdk_frame_timings_presented() called on
    //! discarded frame.` once per process when the compositor discards that
    //! buffer's feedback and the toplevel's feedback of the same frame is
    //! presented after it. The control runs the fixture (a toplevel with a row
    //! column and a peek-like popover, 60 popup/content/popdown cycles, each
    //! repositioned in the frame clock's `after-paint`) in a child of this sample
    //! with `WAYLAND_DEBUG=client`, so the once-per-process warning is the
    //! child's; the readout shows what its protocol trace and its stderr held.
    //! The control blocks the sample while the child runs, a few seconds.
    //! `--check` runs the probe.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::popover_frames_in_child;

    pub(crate) fn build(ui: &support::SampleUi) {
        let label = gtk4::Label::new(Some(
            "The fixture runs in its own window, in a child process",
        ));
        ui.set_fixture(&label);
        let last = Rc::new(RefCell::new(None::<String>));
        ui.add_control("Run the fixture in a traced child", {
            let last = Rc::clone(&last);
            move || {
                let outcome = popover_frames_in_child().map_or_else(
                    |error| format!("did not start ({error})"),
                    |outcome| outcome.summary(),
                );
                last.replace(Some(outcome));
            }
        });
        ui.set_readout(move || {
            format!(
                "GTK {}.{}.{}; {}",
                gtk4::major_version(),
                gtk4::minor_version(),
                gtk4::micro_version(),
                last.borrow()
                    .clone()
                    .unwrap_or_else(|| "no child run yet".to_owned())
            )
        });
    }
}

pub(super) mod a135 {
    //! Sample for A135: `GtkTreeExpander` queries `is_expandable()` synchronously
    //! on every bind (`set_list_row`), rebind, `hide-expander` change, and
    //! `notify::children` after collapse. Watch the live create-call counter tick
    //! when rebinding or collapsing `a`, while `b` (which returned `None`) never
    //! queries again.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a135::{CHILDLESS, EXPANDABLE, ExpanderTree};
    use gtk4::prelude::*;

    fn tree_view(fixture: &ExpanderTree, hide_expander: bool) -> gtk4::ListView {
        let factory = gtk4::SignalListItemFactory::new();
        factory.connect_setup(|_, item| {
            let Some(item) = item.downcast_ref::<gtk4::ListItem>() else {
                return;
            };
            let expander = gtk4::TreeExpander::new();
            expander.set_child(Some(&gtk4::Label::new(None)));
            item.set_child(Some(&expander));
        });
        factory.connect_bind(move |_, item| {
            let Some(item) = item.downcast_ref::<gtk4::ListItem>() else {
                return;
            };
            let row = item.item().and_downcast::<gtk4::TreeListRow>();
            let Some(expander) = item.child().and_downcast::<gtk4::TreeExpander>() else {
                return;
            };
            let text = row
                .as_ref()
                .and_then(|row| row.item().and_downcast::<gtk4::StringObject>())
                .map_or_default(|object| object.string().to_string());
            expander.set_hide_expander(hide_expander);
            expander.set_list_row(row.as_ref());
            if let Some(label) = expander.child().and_downcast::<gtk4::Label>() {
                label.set_text(&text);
            }
        });
        gtk4::ListView::new(
            Some(gtk4::NoSelection::new(Some(fixture.tree.clone()))),
            Some(factory),
        )
    }

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = ExpanderTree::new();
        let list = tree_view(&fixture, false);
        ui.set_fixture(&list);
        let last = Rc::new(RefCell::new(String::from("ready")));

        for (label, name, expanded) in [
            ("Expand a (installs store)", EXPANDABLE, true),
            ("Collapse a (finalizes + re-probes)", EXPANDABLE, false),
            ("Expand b (None; cached empty)", CHILDLESS, true),
        ] {
            let (fixture, last) = (fixture.clone(), last.clone());
            ui.add_control(label, move || {
                let Some((_, row)) = fixture.find(name) else {
                    last.replace(format!("missing row {name}"));
                    return;
                };
                let before = fixture.create_calls();
                row.set_expanded(expanded);
                last.replace(format!(
                    "set_expanded({expanded}) on {name}: +{} create calls, latest alive={}",
                    fixture.create_calls() - before,
                    fixture.latest_store_alive(),
                ));
            });
        }

        let (rebind_fixture, rebind_last, rebind_list) = (fixture.clone(), last.clone(), list);
        ui.add_control("Rebind factory (simulates scroll recycle)", move || {
            let before = rebind_fixture.create_calls();
            let model = rebind_list.model();
            rebind_list.set_model(None::<&gtk4::SelectionModel>);
            rebind_list.set_model(model.as_ref());
            rebind_last.replace(format!(
                "rebind: +{} create calls, latest alive={}",
                rebind_fixture.create_calls() - before,
                rebind_fixture.latest_store_alive(),
            ));
        });

        ui.set_readout(move || {
            format!(
                "create calls {}   returned stores {}   latest alive {}\n{}",
                fixture.create_calls(),
                fixture.returned_store_count(),
                fixture.latest_store_alive(),
                last.borrow(),
            )
        });
    }
}
