// SPDX-License-Identifier: MIT OR Apache-2.0

//! Interactive builders for `a01_a11`.

pub(super) mod a01 {
    //! Sample for A1: a `GtkListView` realizes about 200 rows (205 measured) per
    //! visible range, however tall its viewport. Give it a 10 000 px viewport and
    //! the realized rows stop near row 204, leaving the rest of the viewport
    //! blank. The "Jump" controls also show the lag the probe records: the first
    //! host jump past the realized rows maps nothing until a second move.

    use crate::support;

    use gtk_lush_axioms::fixtures::a01::{SCROLLED_ROW, TALL_VIEWPORT};
    use gtk_lush_axioms::fixtures::{
        HostedList, LIST_HEIGHT, ROWS, realized_rows, row_index_range, row_stride,
    };
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let hosted = HostedList::new();
        let scroller = gtk4::ScrolledWindow::builder()
            .child(&hosted.host)
            .vscrollbar_policy(gtk4::PolicyType::Automatic)
            .build();
        ui.set_fixture(&scroller);
        let host = hosted.host.clone();
        ui.add_control(&format!("Tall viewport ({TALL_VIEWPORT} px)"), move || {
            host.set_child_height(TALL_VIEWPORT);
            host.set_size_request(-1, TALL_VIEWPORT);
        });
        let host = hosted.host.clone();
        ui.add_control(&format!("Resting viewport ({LIST_HEIGHT} px)"), move || {
            host.set_child_height(LIST_HEIGHT);
            host.set_size_request(-1, -1);
        });
        let adjustment = hosted.adjustment.clone();
        ui.add_control(&format!("Jump to row {SCROLLED_ROW}"), move || {
            adjustment.set_value(f64::from(SCROLLED_ROW) * row_stride(&adjustment, ROWS));
        });
        let adjustment = hosted.adjustment.clone();
        ui.add_control("Nudge 1 px", move || {
            adjustment.set_value(adjustment.value() + 1.0);
        });
        let list = hosted.list.clone();
        let adjustment = hosted.adjustment;
        ui.set_readout(move || {
            let rows = realized_rows(&list);
            let mapped = rows.iter().filter(|row| row.is_mapped()).count();
            format!(
                "realized {} rows {:?}   mapped {mapped}   value {}   page {}",
                rows.len(),
                row_index_range(&rows),
                adjustment.value(),
                adjustment.page_size()
            )
        });
    }
}

pub(super) mod a02 {
    //! Sample for A2: a list outside a scroller reports its whole content as its
    //! minimum height. The readout measures the list directly; its minimum stays
    //! the full content height whatever height the host allocates it.

    use crate::support;

    use gtk_lush_axioms::fixtures::{HostedList, LIST_HEIGHT};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let hosted = HostedList::new();
        ui.set_fixture(&hosted.host);
        for (label, height) in [("Allocate 150 px", 150), ("Allocate 300 px", LIST_HEIGHT)] {
            let host = hosted.host.clone();
            ui.add_control(label, move || {
                host.set_child_height(height);
            });
        }
        let list = hosted.list.clone();
        let adjustment = hosted.adjustment.clone();
        let host = hosted.host;
        ui.set_readout(move || {
            // Measure only once the list is on screen, for the width it has.
            if !list.is_mapped() || list.width() <= 0 {
                return "measuring once the list is shown…".to_owned();
            }
            let (minimum, natural, _, _) = list.measure(gtk4::Orientation::Vertical, list.width());
            format!(
                "allocated {} px   content (upper) {}   measured minimum {minimum}   natural {natural}",
                host.child_height(),
                adjustment.upper()
            )
        });
    }
}

pub(super) mod a03 {
    //! Sample for A3: a `GtkViewport` allocates a non-scrollable child its
    //! minimum in the scroll direction. The host asks for 2000 px minimum and
    //! 5000 px natural; switch the viewport's policy to see which one it gets.

    use crate::support;

    use gtk_lush_axioms::fixtures::ViewportedHost;
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let fixture = ViewportedHost::new();
        ui.set_fixture(&fixture.scroller);
        for (label, policy) in [
            ("Policy: minimum (default)", gtk4::ScrollablePolicy::Minimum),
            ("Policy: natural", gtk4::ScrollablePolicy::Natural),
        ] {
            let viewport = fixture.viewport.clone();
            ui.add_control(label, move || {
                if let Some(viewport) = viewport.as_ref() {
                    viewport.set_vscroll_policy(policy);
                }
            });
        }
        let host = fixture.host.clone();
        let scroller = fixture.scroller.clone();
        let viewport = fixture.viewport;
        ui.set_readout(move || {
            format!(
                "policy {:?}   host allocated {} px   scroller range {}",
                viewport
                    .as_ref()
                    .map(gtk4::prelude::ScrollableExt::vscroll_policy),
                host.height(),
                scroller.vadjustment().upper()
            )
        });
    }
}

pub(super) mod a04 {
    //! Sample for A4: a `GtkListView` applies `scroll_to` and focus scrolling
    //! inside its own allocation. The readout counts `value-changed` emissions
    //! and how many fired while the host was allocating the list: always all.

    use crate::support;

    use gtk_lush_axioms::fixtures::a04::{FAR_ROW, FOCUS_ROW};
    use gtk_lush_axioms::fixtures::{EmissionSites, HostedList};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let hosted = HostedList::new();
        ui.set_fixture(&hosted.host);
        let sites = EmissionSites::watch(&hosted.adjustment, &hosted.host);
        let list = hosted.list.clone();
        ui.add_control(&format!("scroll_to row {FAR_ROW}"), move || {
            list.scroll_to(FAR_ROW, gtk4::ListScrollFlags::NONE, None);
        });
        let list = hosted.list.clone();
        ui.add_control(&format!("Focus row {FOCUS_ROW}"), move || {
            list.scroll_to(FOCUS_ROW, gtk4::ListScrollFlags::FOCUS, None);
        });
        let adjustment = hosted.adjustment;
        ui.set_readout(move || {
            format!(
                "value {}   value-changed ×{}, inside the list's allocation ×{}",
                adjustment.value(),
                sites.total(),
                sites.inside_allocation()
            )
        });
    }
}

pub(super) mod a05 {
    //! Sample for A5: a zero-height allocation makes a `GtkListView` rewrite the
    //! adjustment its host owns. Publish a value, then allocate zero height: the
    //! value jumps and `value-changed` fires although nothing asked to scroll.

    use crate::support;

    use gtk_lush_axioms::fixtures::a05::PUBLISHED_VALUE;
    use gtk_lush_axioms::fixtures::{HostedList, LIST_HEIGHT, count_value_changes};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let hosted = HostedList::new();
        ui.set_fixture(&hosted.host);
        let emissions = count_value_changes(&hosted.adjustment);
        let adjustment = hosted.adjustment.clone();
        ui.add_control(&format!("Publish value {PUBLISHED_VALUE}"), move || {
            adjustment.set_value(PUBLISHED_VALUE);
        });
        let host = hosted.host.clone();
        ui.add_control("Allocate zero height", move || {
            host.set_child_height(0);
        });
        let host = hosted.host.clone();
        ui.add_control(&format!("Restore {LIST_HEIGHT} px"), move || {
            host.set_child_height(LIST_HEIGHT);
        });
        let adjustment = hosted.adjustment.clone();
        let host = hosted.host;
        ui.set_readout(move || {
            format!(
                "allocated {} px   value {}   page {}   upper {}   value-changed ×{}",
                host.child_height(),
                adjustment.value(),
                adjustment.page_size(),
                adjustment.upper(),
                emissions.get()
            )
        });
    }
}

pub(super) mod a06 {
    //! Sample for A6: a `GtkScrollable` works in its CSS content box. Pad the
    //! list 7 px top and 5 px bottom and its published page drops from 300 to
    //! 288: the allocation minus the inset.

    use crate::support;
    use std::cell::RefCell;
    use std::rc::Rc;

    use gtk_lush_axioms::fixtures::{HostedList, INSET_CLASS, InsetStyle};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let hosted = HostedList::new();
        ui.set_fixture(&hosted.host);
        let style: Rc<RefCell<Option<InsetStyle>>> = Rc::default();
        let list = hosted.list.clone();
        let installed = style.clone();
        ui.add_control("Pad the list (7 px + 5 px)", move || {
            installed
                .borrow_mut()
                .get_or_insert_with(InsetStyle::install);
            list.add_css_class(INSET_CLASS);
        });
        let list = hosted.list.clone();
        ui.add_control("Remove the padding", move || {
            list.remove_css_class(INSET_CLASS);
        });
        let list = hosted.list.clone();
        let adjustment = hosted.adjustment.clone();
        let host = hosted.host;
        ui.set_readout(move || {
            let _keep_style_alive = &style;
            format!(
                "allocated {} px   content box {} px   published page {}",
                host.child_height(),
                list.height(),
                adjustment.page_size()
            )
        });
    }
}

pub(super) mod a07 {
    //! Sample for A7: a `GtkListView` re-derives its value from its scroll anchor
    //! when its page changes. Move the value (as a host does, or with
    //! `scroll_to`), then change the page: the value moves although nobody wrote
    //! it, on a straight line in the page height.

    use crate::support;

    use gtk_lush_axioms::fixtures::a07::{BOTTOM_ANCHORED_ROW, HOST_VALUE_ROW, PAGE_SWEEP};
    use gtk_lush_axioms::fixtures::{HostedList, LIST_HEIGHT, ROWS, row_stride};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let hosted = HostedList::new();
        ui.set_fixture(&hosted.host);
        let adjustment = hosted.adjustment.clone();
        ui.add_control(&format!("Host value → row {HOST_VALUE_ROW}"), move || {
            adjustment.set_value(f64::from(HOST_VALUE_ROW) * row_stride(&adjustment, ROWS));
        });
        let list = hosted.list.clone();
        ui.add_control(&format!("scroll_to row {BOTTOM_ANCHORED_ROW}"), move || {
            list.scroll_to(BOTTOM_ANCHORED_ROW, gtk4::ListScrollFlags::NONE, None);
        });
        for page in std::iter::once(LIST_HEIGHT).chain(PAGE_SWEEP) {
            let host = hosted.host.clone();
            ui.add_control(&format!("Page {page}"), move || {
                host.set_child_height(page);
            });
        }
        let adjustment = hosted.adjustment;
        ui.set_readout(move || {
            format!(
                "value {}   page {}   upper {}",
                adjustment.value(),
                adjustment.page_size(),
                adjustment.upper()
            )
        });
    }
}

pub(super) mod a09 {
    //! Sample for A9: a `GtkListBase` drops a pending `scroll_to` on any
    //! `value-changed` of its adjustment. `scroll_to` row 200 alone lands on the
    //! row; nudging the adjustment 10 px before the request applies leaves the
    //! list at the nudge.

    use crate::support;

    use gtk_lush_axioms::fixtures::HostedList;
    use gtk_lush_axioms::fixtures::a09::{NUDGE, TARGET_ROW};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let hosted = HostedList::new();
        ui.set_fixture(&hosted.host);
        let list = hosted.list.clone();
        ui.add_control(&format!("scroll_to row {TARGET_ROW}"), move || {
            list.scroll_to(TARGET_ROW, gtk4::ListScrollFlags::NONE, None);
        });
        let list = hosted.list.clone();
        let adjustment = hosted.adjustment.clone();
        ui.add_control(
            &format!("scroll_to row {TARGET_ROW}, nudged {NUDGE} px before it applies"),
            move || {
                list.scroll_to(TARGET_ROW, gtk4::ListScrollFlags::NONE, None);
                adjustment.set_value(adjustment.value() + NUDGE);
            },
        );
        let adjustment = hosted.adjustment.clone();
        ui.add_control("Back to the top", move || {
            adjustment.set_value(0.0);
        });
        let adjustment = hosted.adjustment;
        ui.set_readout(move || {
            format!(
                "value {}   page {}   upper {}",
                adjustment.value(),
                adjustment.page_size(),
                adjustment.upper()
            )
        });
    }
}

pub(super) mod a10 {
    //! Sample for A10: `mapped` does not mean drawn on screen. A 300 px list of
    //! 34 px rows maps a row wholly below its allocation at rest, and a row
    //! wholly outside each edge when its value falls on a row boundary; at a
    //! value between boundaries every mapped row is in view. The readout lists
    //! the mapped rows whose bounds miss the list's allocation, as `row@top`.

    use crate::support;

    use gtk_lush_axioms::fixtures::a10::{
        ALIGNED_ROW, FOCUS_ROW, SCROLL_AWAY, SCROLL_TO_ROW, UNALIGNED_VALUE,
    };
    use gtk_lush_axioms::fixtures::{
        HostedList, ROWS, RowPlacement, realized_rows, row_index, row_placement, row_stride,
    };
    use gtk4::prelude::*;

    /// Mapped rows, those intersecting the list's allocation, and the rest.
    fn describe(list: &gtk4::ListView) -> String {
        let mut mapped = 0;
        let mut outside = Vec::new();
        for row in realized_rows(list).iter().filter(|row| row.is_mapped()) {
            mapped += 1;
            if let Some(RowPlacement::Above(top) | RowPlacement::Below(top)) =
                row_placement(row, list)
            {
                let index = row_index(row).map_or_else(|| "?".to_owned(), |i| i.to_string());
                outside.push(format!("{index}@{top}"));
            }
        }
        format!(
            "mapped {mapped}   in view {}   mapped outside [{}]",
            mapped - outside.len(),
            outside.join(" ")
        )
    }

    pub(crate) fn build(ui: &support::SampleUi) {
        let hosted = HostedList::new();
        ui.set_fixture(&hosted.host);
        let adjustment = hosted.adjustment.clone();
        ui.add_control("Rest (value 0)", move || adjustment.set_value(0.0));
        let adjustment = hosted.adjustment.clone();
        ui.add_control(&format!("Value {UNALIGNED_VALUE}"), move || {
            adjustment.set_value(UNALIGNED_VALUE);
        });
        let adjustment = hosted.adjustment.clone();
        ui.add_control(&format!("Top of row {ALIGNED_ROW}"), move || {
            adjustment.set_value(f64::from(ALIGNED_ROW) * row_stride(&adjustment, ROWS));
        });
        let list = hosted.list.clone();
        ui.add_control(&format!("scroll_to row {SCROLL_TO_ROW}"), move || {
            list.scroll_to(SCROLL_TO_ROW, gtk4::ListScrollFlags::NONE, None);
        });
        let list = hosted.list.clone();
        ui.add_control(&format!("Focus row {FOCUS_ROW}"), move || {
            list.scroll_to(FOCUS_ROW, gtk4::ListScrollFlags::FOCUS, None);
        });
        let adjustment = hosted.adjustment.clone();
        ui.add_control(&format!("Scroll {SCROLL_AWAY} px away"), move || {
            adjustment.set_value(adjustment.value() + SCROLL_AWAY);
        });
        let list = hosted.list;
        let adjustment = hosted.adjustment;
        ui.set_readout(move || format!("value {}   {}", adjustment.value(), describe(&list)));
    }
}

pub(super) mod a11 {
    //! Sample for A11: `configure` and `set_value` clamp into
    //! `[lower, upper − page]`, and a `set_value` that leaves the value unchanged
    //! emits nothing. The scrollbar shows the adjustment; the buttons ask for
    //! values outside its range and count the `value-changed` emissions.

    use crate::support;

    use gtk_lush_axioms::fixtures::count_value_changes;
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let adjustment = gtk4::Adjustment::new(0.0, 0.0, 300.0, 1.0, 100.0, 100.0);
        let scrollbar = gtk4::Scrollbar::new(gtk4::Orientation::Horizontal, Some(&adjustment));
        scrollbar.set_valign(gtk4::Align::Center);
        ui.set_fixture(&scrollbar);
        let emissions = count_value_changes(&adjustment);
        for (label, value) in [
            ("set_value(-5)", -5.0),
            ("set_value(150)", 150.0),
            ("set_value(1000)", 1_000.0),
            ("set_value(5000)", 5_000.0),
        ] {
            let adjustment = adjustment.clone();
            ui.add_control(label, move || {
                adjustment.set_value(value);
            });
        }
        let target = adjustment.clone();
        ui.add_control("configure(500, 0, 300, page 100)", move || {
            target.configure(500.0, 0.0, 300.0, 1.0, 100.0, 100.0);
        });
        ui.set_readout(move || {
            format!(
                "value {}   range [{}, {}]   value-changed ×{}",
                adjustment.value(),
                adjustment.lower(),
                adjustment.upper() - adjustment.page_size(),
                emissions.get()
            )
        });
    }
}
