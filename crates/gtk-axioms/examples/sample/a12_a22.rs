// SPDX-License-Identifier: MIT OR Apache-2.0

//! Interactive builders for `a12_a22`.

pub(super) mod a13 {
    //! Sample for A13: moving the outer adjustment from inside layout does not
    //! reliably schedule a relayout. The host re-allocates on every outer move, as
    //! a slice bin re-slices; a move made from an idle re-allocates it, while the
    //! same move made inside its own allocation leaves the count unchanged.

    use crate::support;

    use gtk_lush_axioms::fixtures::ReslicingHost;
    use gtk_lush_axioms::fixtures::a13::{IDLE_MOVE, IN_LAYOUT_MOVE};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = ReslicingHost::new();
        ui.set_fixture(&fixture.scroller);
        let outer = fixture.scroller.vadjustment();
        ui.add_control(
            &format!("Move outer to {IDLE_MOVE} from an idle"),
            move || {
                outer.set_value(IDLE_MOVE);
            },
        );
        let in_layout = fixture.clone();
        ui.add_control(
            &format!("Move outer to {IN_LAYOUT_MOVE} inside the next allocation"),
            move || {
                drop(in_layout.move_outer_inside_next_allocation(IN_LAYOUT_MOVE));
            },
        );
        let outer = fixture.scroller.vadjustment();
        ui.add_control("Back to the top", move || {
            outer.set_value(0.0);
        });
        let outer = fixture.scroller.vadjustment();
        let host = fixture.host;
        ui.set_readout(move || {
            format!(
                "outer value {}   host allocations {}",
                outer.value(),
                host.allocations()
            )
        });
    }
}

pub(super) mod a14 {
    //! Sample for A14: a `max-width: 601sp` breakpoint on an `AdwBreakpointBin`
    //! that the host allocates at an exact width. Step the width across the edge
    //! and change the text scale: the breakpoint matches up to and including
    //! floor(601 × scale) px — 601, 751, 901 at 1.0, 1.25, 1.5.

    use crate::support;

    use gtk_lush_axioms::fixtures::a14::{APPLIED_LABEL, CONDITION_SP, RESCALE_WIDTH, TEXT_SCALES};
    use gtk_lush_axioms::fixtures::{BASE_XFT_DPI, BreakpointFixture, set_text_scale};
    use libadwaita::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = BreakpointFixture::new(RESCALE_WIDTH);
        let Some(breakpoint) = fixture.add_max_width_breakpoint(CONDITION_SP, APPLIED_LABEL) else {
            return;
        };
        ui.set_fixture(&fixture.host);
        for scale in TEXT_SCALES {
            ui.add_control(&format!("Text scale {scale}‰"), move || {
                set_text_scale(scale);
            });
        }
        for scale in TEXT_SCALES {
            let edge = CONDITION_SP * scale / 1000;
            for width in [edge, edge + 1] {
                let host = fixture.host.clone();
                ui.add_control(&format!("Width {width} px"), move || {
                    host.set_child_width(width);
                });
            }
        }
        ui.set_readout(move || {
            let dpi = gtk4::Settings::default().map_or(-1, |settings| settings.gtk_xft_dpi());
            let applied = fixture.is_current(&breakpoint);
            format!(
                "gtk-xft-dpi {dpi} (base {BASE_XFT_DPI})   bin width {} px   max-width: \
                 {CONDITION_SP}sp applied: {applied}",
                fixture.bin.width()
            )
        });
    }
}

pub(super) mod a15 {
    //! Sample for A15: the bin rests at 700 px while the buttons move its
    //! breakpoint's condition across that width with `set_condition`. The readout
    //! shows what `set_condition` left behind as it returned, and the live state:
    //! the breakpoint changes only at the bin's next allocation, a frame later.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::BreakpointFixture;
    use gtk_lush_axioms::fixtures::a15::{APPLIED_LABEL, NARROW_SP, REST_WIDTH, WIDE_SP};

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = BreakpointFixture::new(REST_WIDTH);
        let Some(breakpoint) = fixture.add_max_width_breakpoint(NARROW_SP, APPLIED_LABEL) else {
            return;
        };
        ui.set_fixture(&fixture.host);
        let at_return = Rc::new(RefCell::new(String::from("—")));
        for sp in [WIDE_SP, NARROW_SP] {
            let breakpoint = breakpoint.clone();
            let fixture = fixture.clone();
            let at_return = at_return.clone();
            ui.add_control(&format!("set_condition(max-width: {sp}sp)"), move || {
                BreakpointFixture::set_max_width(&breakpoint, sp);
                let applied = fixture.is_current(&breakpoint);
                at_return.replace(format!("max-width: {sp}sp → applied at return: {applied}"));
            });
        }
        ui.set_readout(move || {
            let applied = fixture.is_current(&breakpoint);
            format!(
                "{}   now applied: {applied}   setter target: {}",
                at_return.borrow(),
                fixture.label.text()
            )
        });
    }
}

pub(super) mod a16 {
    //! Sample for A16. Top: a `max-width: 600sp` breakpoint whose setter writes
    //! the label. Resize the bin across the edge, and write the label yourself
    //! while the breakpoint is applied: the next unapply restores the text the
    //! label had when the setter was added, not your write.
    //!
    //! Bottom: two nested breakpoints, `max-width: 900sp` (writes `outer`) added
    //! before `max-width: 500sp` (writes `inner`), both setting the same label.
    //! Switch between them directly — width 700 ↔ 450 px, or at 900 px text
    //! scale 1.0 ↔ 2.0 — and watch the signal and `notify::label` log: the
    //! outgoing unapply, one notify carrying the incoming value, then the
    //! incoming apply; the add-time text never appears until both are left
    //! (width 1000 px).

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::a16::{
        APPLIED_LABEL, CONDITION_SP, DOUBLED_TEXT_SCALE, INNER_SP, INNER_VALUE, INSIDE_BOTH_WIDTH,
        NARROW_WIDTH, OUTER_ONLY_WIDTH, OUTER_SP, OUTER_VALUE, OUTSIDE_BOTH_WIDTH,
        RESCALE_REST_WIDTH, WIDE_WIDTH, WRITE_BEFORE_ADDING_BOTH_SETTERS,
        WRITE_BEFORE_ADDING_THE_SETTER, WRITE_WHILE_APPLIED,
    };
    use gtk_lush_axioms::fixtures::{BreakpointFixture, set_text_scale};
    use libadwaita::prelude::*;

    /// How many log entries the readout keeps.
    const LOG_LENGTH: usize = 6;

    pub(crate) fn build(ui: &support::SampleUi) {
        let single = BreakpointFixture::new(WIDE_WIDTH);
        single.label.set_text(WRITE_BEFORE_ADDING_THE_SETTER);
        let Some(breakpoint) = single.add_max_width_breakpoint(CONDITION_SP, APPLIED_LABEL) else {
            return;
        };

        let pair = BreakpointFixture::new(OUTER_ONLY_WIDTH);
        pair.label.set_text(WRITE_BEFORE_ADDING_BOTH_SETTERS);
        let (Some(outer), Some(inner)) = (
            pair.add_max_width_breakpoint(OUTER_SP, OUTER_VALUE),
            pair.add_max_width_breakpoint(INNER_SP, INNER_VALUE),
        ) else {
            return;
        };
        let log = Rc::new(RefCell::new(Vec::<String>::new()));
        let push = {
            let log = log.clone();
            move |entry: String| {
                let mut log = log.borrow_mut();
                log.push(entry);
                let excess = log.len().saturating_sub(LOG_LENGTH);
                log.drain(..excess);
            }
        };
        for (bp, name) in [(&outer, "outer"), (&inner, "inner")] {
            let (push_apply, push_unapply) = (push.clone(), push.clone());
            bp.connect_apply(move |_| push_apply(format!("apply {name}")));
            bp.connect_unapply(move |_| push_unapply(format!("unapply {name}")));
        }
        pair.label
            .connect_label_notify(move |label| push(format!("notify[{}]", label.text())));

        let column = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        column.append(&single.host);
        column.append(&pair.host);
        ui.set_fixture(&column);

        for width in [NARROW_WIDTH, WIDE_WIDTH] {
            let host = single.host.clone();
            ui.add_control(&format!("Top width {width} px"), move || {
                host.set_child_width(width);
            });
        }
        let label = single.label.clone();
        ui.add_control("Write the top label", move || {
            label.set_text(WRITE_WHILE_APPLIED);
        });
        for width in [
            INSIDE_BOTH_WIDTH,
            OUTER_ONLY_WIDTH,
            RESCALE_REST_WIDTH,
            OUTSIDE_BOTH_WIDTH,
        ] {
            let host = pair.host.clone();
            ui.add_control(&format!("Bottom width {width} px"), move || {
                host.set_child_width(width);
            });
        }
        for scale in [1000, DOUBLED_TEXT_SCALE] {
            ui.add_control(&format!("Text scale {scale}‰"), move || {
                set_text_scale(scale);
            });
        }

        let (pair_bin, pair_label) = (pair.bin, pair.label);
        ui.set_readout(move || {
            let applied = single.is_current(&breakpoint);
            let current = match pair_bin.current_breakpoint() {
                Some(current) if current == outer => "outer",
                Some(current) if current == inner => "inner",
                _ => "none",
            };
            format!(
                "top: bin width {} px   applied: {applied}   label: {}\nbottom: bin width {} px   \
                 current: {current}   label: {}\nlog: {}",
                single.bin.width(),
                single.label.text(),
                pair_bin.width(),
                pair_label.text(),
                log.borrow().join(" | ")
            )
        });
    }
}

pub(super) mod a17 {
    //! Sample for A17: an `AdwOverlaySplitView` whose sidebar is its fraction of
    //! the width, clamped to its sp minimum and maximum. Change the sizing and the
    //! text scale, and toggle `show-sidebar` and `collapsed`: the sidebar moves,
    //! the window does not.

    use crate::support;

    use gtk_lush_axioms::fixtures::a17::{SCALED_TEXT, SIDEBAR_REQUEST, WINDOW_WIDTH};
    use gtk_lush_axioms::fixtures::{SplitViewFixture, set_text_scale};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = SplitViewFixture::new();
        ui.set_fixture(&fixture.split);
        for (label, fraction, min, max) in [
            ("0.25 in [180, 280] sp (default)", 0.25, 180.0, 280.0),
            ("0.25 in [300, 400] sp", 0.25, 300.0, 400.0),
            ("0.5 in [100, 200] sp", 0.5, 100.0, 200.0),
        ] {
            let fixture = fixture.clone();
            ui.add_control(label, move || fixture.size_sidebar(fraction, min, max));
        }
        for scale in [1_000, SCALED_TEXT] {
            ui.add_control(&format!("Text scale {scale}‰"), move || {
                set_text_scale(scale);
            });
        }
        let sidebar = fixture.sidebar.clone();
        ui.add_control(&format!("Sidebar asks {SIDEBAR_REQUEST} px"), move || {
            let request = if sidebar.width_request() == SIDEBAR_REQUEST {
                -1
            } else {
                SIDEBAR_REQUEST
            };
            sidebar.set_width_request(request);
        });
        let split = fixture.split.clone();
        ui.add_control("Toggle show-sidebar", move || {
            split.set_show_sidebar(!split.shows_sidebar());
        });
        let split = fixture.split.clone();
        ui.add_control("Toggle collapsed", move || {
            split.set_collapsed(!split.is_collapsed());
        });
        let split = fixture.split.clone();
        let sidebar = fixture.sidebar.clone();
        let content = fixture.content;
        ui.set_readout(move || {
            let window = split
                .root()
                .map_or(0, |root| root.upcast_ref::<gtk4::Widget>().width());
            format!(
                "split {} px (the probe uses {WINDOW_WIDTH})   sidebar {} px   content {} px   \
                 window {window} px   shown {}   collapsed {}",
                split.width(),
                sidebar.width(),
                content.width(),
                split.shows_sidebar(),
                split.is_collapsed()
            )
        });
    }
}

pub(super) mod a18 {
    //! Sample for A18: one bin carries a `max-width: 900sp` breakpoint added
    //! first and a `max-width: 500sp` breakpoint added second, each writing its
    //! name into the label. Below both edges both match, and only the last one
    //! added applies. (The probe also measures the window-minimum half of the
    //! axiom on three plain windows; that half needs no interaction.)

    use crate::support;

    use gtk_lush_axioms::fixtures::BreakpointFixture;
    use gtk_lush_axioms::fixtures::a18::{BELOW_BOTH_WIDTH, BETWEEN_WIDTH, NARROW_SP, WIDE_SP};
    use libadwaita::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = BreakpointFixture::new(BETWEEN_WIDTH);
        let (Some(wide), Some(narrow)) = (
            fixture.add_max_width_breakpoint(WIDE_SP, "wide"),
            fixture.add_max_width_breakpoint(NARROW_SP, "narrow"),
        ) else {
            return;
        };
        ui.set_fixture(&fixture.host);
        for width in [BETWEEN_WIDTH, BELOW_BOTH_WIDTH] {
            let host = fixture.host.clone();
            ui.add_control(&format!("Width {width} px"), move || {
                host.set_child_width(width);
            });
        }
        let bin = fixture.bin.clone();
        let label = fixture.label;
        ui.set_readout(move || {
            let current = bin.current_breakpoint();
            let name = if current.as_ref() == Some(&wide) {
                "wide (900sp, added first)"
            } else if current.as_ref() == Some(&narrow) {
                "narrow (500sp, added last)"
            } else {
                "none"
            };
            format!(
                "bin width {} px   current breakpoint: {name}   label: {}",
                bin.width(),
                label.text()
            )
        });
    }
}

pub(super) mod a19 {
    //! Sample for A19: a `GtkViewport` emits `notify::page-size` only after it
    //! has allocated its child. Scroll to the end, then grow the viewport: the
    //! readout shows the clamp's `value-changed` before the child's allocation,
    //! and both notifications after it, all in one frame. "Queue from the next
    //! page-size notify" followed by a resize shows that allocation not being
    //! served in its frame.

    use crate::support;

    use gtk_lush_axioms::fixtures::ViewportOrder;
    use gtk_lush_axioms::fixtures::a19::{
        GROWN_HEIGHT, RESTING_HEIGHT, SHRUNK_HEIGHT, VIEWPORT_WIDTHS,
    };
    use gtk4::prelude::*;

    /// How many of the latest logged events the readout shows.
    const SHOWN_EVENTS: usize = 8;

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = ViewportOrder::new();
        ui.set_fixture(&fixture.host);
        let watching = fixture.clone();
        fixture.probe.connect_map(move |_| {
            let _ = watching.watch_layout_ends();
        });
        let scrolling = fixture.clone();
        ui.add_control("Scroll to the end", move || scrolling.scroll_to_end());
        for (label, width, height) in [
            ("Rest", VIEWPORT_WIDTHS[0], RESTING_HEIGHT),
            ("Grow", VIEWPORT_WIDTHS[1], GROWN_HEIGHT),
            ("Shrink", VIEWPORT_WIDTHS[2], SHRUNK_HEIGHT),
        ] {
            let resizing = fixture.clone();
            ui.add_control(&format!("{label} ({width} × {height})"), move || {
                resizing.set_viewport_size(width, height);
            });
        }
        let queueing = fixture.clone();
        ui.add_control("Queue from the next page-size notify", move || {
            queueing.queue_allocate_from_next_page_notify();
        });
        ui.set_readout(move || {
            let log = fixture.log();
            let latest = log
                .iter()
                .skip(log.len().saturating_sub(SHOWN_EVENTS))
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(" | ");
            format!(
                "child allocations {}   last queue {:?}\n{latest}",
                fixture.probe.allocations(),
                fixture.queued_from_notify()
            )
        });
    }
}

pub(super) mod a20 {
    //! Sample for A20: after a host `set_value`, a `GtkListView` keeps its scroll
    //! anchor far from the view, so shrinking the page moves the value steeply.
    //! Re-announcing the value once the list has been allocated there re-anchors
    //! it at the view's edge, and the same shrink moves the value by no more than
    //! the page change. Reset, jump, optionally re-announce, then shrink.

    use crate::support;

    use gtk_lush_axioms::fixtures::a20::{SHRUNK_PAGE, TARGET_ROWS, reannounce_value};
    use gtk_lush_axioms::fixtures::{HostedList, LIST_HEIGHT, ROWS, row_stride};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let hosted = HostedList::new();
        ui.set_fixture(&hosted.host);
        let host = hosted.host.clone();
        let adjustment = hosted.adjustment.clone();
        ui.add_control(&format!("Reset (value 0, page {LIST_HEIGHT})"), move || {
            host.set_child_height(LIST_HEIGHT);
            adjustment.set_value(0.0);
        });
        for row in TARGET_ROWS {
            let adjustment = hosted.adjustment.clone();
            ui.add_control(&format!("Host value → row {row}"), move || {
                adjustment.set_value(f64::from(row) * row_stride(&adjustment, ROWS));
            });
        }
        let adjustment = hosted.adjustment.clone();
        ui.add_control("Re-announce the value", move || {
            reannounce_value(&adjustment);
        });
        let host = hosted.host.clone();
        ui.add_control(&format!("Shrink to page {SHRUNK_PAGE}"), move || {
            host.set_child_height(SHRUNK_PAGE);
        });
        let adjustment = hosted.adjustment;
        ui.set_readout(move || {
            format!(
                "value {}   page {}",
                adjustment.value(),
                adjustment.page_size()
            )
        });
    }
}

pub(super) mod a21 {
    //! Sample for A21: destroying a window of the application removes it from
    //! the application at once, but does not dispose it while the sample still
    //! holds a strong reference; dropping that reference disposes it. Open a
    //! window, destroy it, and watch `window-removed`, the disposals, and the
    //! weak reference before and after dropping the sample's own reference.

    use crate::support;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::{DisposalLog, DisposeCountingWindow};
    use gtk4::prelude::*;

    /// The window under observation and what the sample knows about it.
    #[derive(Default)]
    struct Watched {
        log: RefCell<DisposalLog>,
        strong: RefCell<Option<DisposeCountingWindow>>,
        weak: RefCell<gtk4::glib::WeakRef<DisposeCountingWindow>>,
        removed: Cell<u32>,
    }

    pub(crate) fn build(ui: &support::SampleUi) {
        let explanation = gtk4::Label::builder()
            .label(
                "The sample keeps one strong reference to the window it opens. Destroy it: \
                 window-removed fires and the window leaves the application, yet dispose \
                 has not run. Drop the reference: dispose runs, then finalize.",
            )
            .wrap(true)
            .margin_start(12)
            .margin_end(12)
            .margin_top(12)
            .margin_bottom(12)
            .build();
        ui.set_fixture(&explanation);
        let watched = Rc::new(Watched::default());

        let opener = watched.clone();
        let anchor = explanation;
        ui.add_control("Open a window of the application", move || {
            let Some(application) = anchor
                .root()
                .and_downcast::<gtk4::Window>()
                .and_then(|root| root.application())
            else {
                return;
            };
            let log = DisposalLog::default();
            let window = DisposeCountingWindow::new(&log);
            window.set_title(Some("A21 fixture"));
            window.set_application(Some(&application));
            let counter = opener.clone();
            let target = window.downgrade();
            application.connect_window_removed(move |_, removed| {
                if target
                    .upgrade()
                    .is_some_and(|window| window.upcast_ref::<gtk4::Window>() == removed)
                {
                    counter.removed.set(counter.removed.get() + 1);
                }
            });
            opener.removed.set(0);
            opener.log.replace(log);
            opener.weak.replace(window.downgrade());
            window.present();
            opener.strong.replace(Some(window));
        });
        let destroyer = watched.clone();
        ui.add_control("Destroy it (the sample keeps its reference)", move || {
            if let Some(window) = destroyer.strong.borrow().as_ref() {
                window.destroy();
            }
        });
        let dropper = watched.clone();
        ui.add_control("Drop the sample's reference", move || {
            dropper.strong.replace(None);
        });
        ui.set_readout(move || {
            let log = watched.log.borrow();
            let alive = watched.weak.borrow().upgrade();
            format!(
                "window-removed ×{}   in application {}   disposals {}   finalized {}   \
                 weak ref upgrades {}   sample holds a reference {}",
                watched.removed.get(),
                alive
                    .as_ref()
                    .is_some_and(|window| window.application().is_some()),
                log.disposals(),
                log.finalizations() > 0,
                alive.is_some(),
                watched.strong.borrow().is_some(),
            )
        });
    }
}

pub(super) mod a22 {
    //! Sample for A22: `TreeListRow::set_expanded(true)` calls the create
    //! function before it returns, so the row's expanded state, its `children()`,
    //! and the flattened model's item count are already final when the call
    //! returns. Row `a` gets a child store, row `b` gets `None` and stays
    //! collapsed. Append a child to `a`'s store as a directory scan would, and
    //! collapse `a` again; the readout shows what each call left behind.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::LazyTree;
    use gtk_lush_axioms::fixtures::a22::{CHILDLESS, EXPANDABLE};
    use gtk4::prelude::*;

    /// A list view showing `fixture`'s flattened model with tree expanders.
    fn tree_view(fixture: &LazyTree) -> gtk4::ListView {
        let factory = gtk4::SignalListItemFactory::new();
        factory.connect_setup(|_, item| {
            let Some(item) = item.downcast_ref::<gtk4::ListItem>() else {
                return;
            };
            let expander = gtk4::TreeExpander::new();
            expander.set_child(Some(&gtk4::Label::new(None)));
            item.set_child(Some(&expander));
        });
        factory.connect_bind(|_, item| {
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

    /// What the last `set_expanded` call saw when it returned.
    #[derive(Default)]
    struct LastCall(RefCell<String>);

    /// Run `set_expanded(expanded)` on the row named `name` and record what
    /// the fixture looked like when the call returned.
    fn expand(fixture: &LazyTree, last: &LastCall, name: &str, expanded: bool) {
        let Some((_, row)) = fixture.find(name) else {
            last.0.replace(format!("no row {name}"));
            return;
        };
        let calls_before = fixture.create_calls();
        row.set_expanded(expanded);
        last.0.replace(format!(
            "set_expanded({expanded}) on {name} returned: create calls +{}, expanded {}, \
             children {}, n_items {}",
            fixture.create_calls() - calls_before,
            row.is_expanded(),
            row.children().is_some(),
            fixture.tree.n_items(),
        ));
    }

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = LazyTree::new();
        ui.set_fixture(&tree_view(&fixture));
        let last = Rc::new(LastCall::default());
        for (label, name, expanded) in [
            ("Expand a (gets a store)", EXPANDABLE, true),
            ("Expand b (gets None)", CHILDLESS, true),
            ("Collapse a", EXPANDABLE, false),
        ] {
            let (fixture, last) = (fixture.clone(), last.clone());
            ui.add_control(label, move || expand(&fixture, &last, name, expanded));
        }
        let appender = fixture.clone();
        let append_log = last.clone();
        ui.add_control("Append a child to a's store", move || {
            let text = match appender.append_child() {
                Some(object) => {
                    let found = appender.find(&object.string());
                    format!(
                        "appended {}: found at {:?} by a linear walk, n_items {}",
                        object.string(),
                        found.map(|(position, _)| position),
                        appender.tree.n_items()
                    )
                }
                None => "a has no store yet: expand it first".to_owned(),
            };
            append_log.0.replace(text);
        });
        ui.set_readout(move || {
            format!(
                "create calls {}   n_items {}\n{}",
                fixture.create_calls(),
                fixture.tree.n_items(),
                last.0.borrow()
            )
        });
    }
}
