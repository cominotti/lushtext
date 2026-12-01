// SPDX-License-Identifier: MIT OR Apache-2.0

//! A137: A `PropagationPhase::Capture` `EventControllerScroll` (`BOTH_AXES`)
//! on an outer `GtkScrolledWindow` intercepts `CONTROL_MASK` scroll events
//! (`Propagation::Stop`) even when the pointer is over a nested child
//! `GtkScrolledWindow`, leaving both scrollers' adjustments unchanged, while
//! returning `Propagation::Proceed` without `Ctrl` lets the nested scroller
//! scroll normally.

use std::cell::Cell;
use std::rc::Rc;

use gtk4::gdk;
use gtk4::glib;
use gtk4::prelude::*;

use super::LAYOUT_SETTLE;
use super::remote_input::{RemoteInput, centre_on_screen, fullscreen_window, keysym};
use crate::observation::Recorder;
use crate::session::{Presented, settle};
use crate::{AxiomId, Observation};

/// Fixture holding an outer `GtkScrolledWindow` containing a scrollable child
/// `GtkScrolledWindow`, plus a capture-phase scroll controller on the outer.
pub struct NestedScrollCaptureFixture {
    /// Fullscreen window so pointer coordinates match screen coordinates.
    pub window: libadwaita::Window,
    /// Outer scrolled window owning the `Capture` controller.
    pub outer: gtk4::ScrolledWindow,
    /// Nested scrollable child (code-block stand-in).
    pub nested: gtk4::ScrolledWindow,
    /// Count of `Ctrl`-modified scroll events intercepted at `Capture`.
    pub ctrl_intercepted: Rc<Cell<u32>>,
    /// Count of non-`Ctrl` scroll events seen at `Capture`.
    pub non_ctrl_seen: Rc<Cell<u32>>,
}

impl NestedScrollCaptureFixture {
    /// Build the nested scroller fixture inside a fullscreen window.
    #[must_use]
    pub fn new() -> Self {
        let nested_box = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        for line in 0..80 {
            let label = gtk4::Label::new(Some(&format!("Nested code block line {line:02}")));
            label.set_xalign(0.0);
            nested_box.append(&label);
        }
        let nested = gtk4::ScrolledWindow::builder()
            .hexpand(true)
            .height_request(240)
            .child(&nested_box)
            .build();

        let outer_box = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        outer_box.set_margin_top(24);
        outer_box.set_margin_bottom(24);
        outer_box.set_margin_start(24);
        outer_box.set_margin_end(24);
        outer_box.append(&nested);
        for line in 0..80 {
            let label = gtk4::Label::new(Some(&format!("Outer document paragraph {line:02}")));
            label.set_xalign(0.0);
            outer_box.append(&label);
        }
        let outer = gtk4::ScrolledWindow::builder()
            .hexpand(true)
            .vexpand(true)
            .child(&outer_box)
            .build();

        let ctrl_intercepted = Rc::new(Cell::new(0));
        let non_ctrl_seen = Rc::new(Cell::new(0));
        let controller =
            gtk4::EventControllerScroll::new(gtk4::EventControllerScrollFlags::BOTH_AXES);
        controller.set_propagation_phase(gtk4::PropagationPhase::Capture);
        {
            let ctrl_intercepted = Rc::clone(&ctrl_intercepted);
            let non_ctrl_seen = Rc::clone(&non_ctrl_seen);
            controller.connect_scroll(move |ctrl, _dx, _dy| {
                if ctrl
                    .current_event_state()
                    .contains(gdk::ModifierType::CONTROL_MASK)
                {
                    ctrl_intercepted.set(ctrl_intercepted.get() + 1);
                    glib::Propagation::Stop
                } else {
                    non_ctrl_seen.set(non_ctrl_seen.get() + 1);
                    glib::Propagation::Proceed
                }
            });
        }
        outer.add_controller(controller);

        let window = fullscreen_window(&outer);
        Self {
            window,
            outer,
            nested,
            ctrl_intercepted,
            non_ctrl_seen,
        }
    }
}

impl Default for NestedScrollCaptureFixture {
    fn default() -> Self {
        Self::new()
    }
}

/// Probe A137.
#[must_use]
pub fn probe_a137() -> Observation {
    Recorder::run(AxiomId::new(137), |recorder| {
        let fixture = NestedScrollCaptureFixture::new();
        let _shown = Presented::checked_window(
            recorder,
            fixture.window,
            "control: nested scroll capture window presented",
        )?;
        settle(LAYOUT_SETTLE);

        let input = recorder.require(RemoteInput::start().ok(), "control: RemoteInput started")?;
        let (x, y) = recorder.require(
            centre_on_screen(&fixture.nested),
            "control: nested scroller coordinates resolved",
        )?;
        recorder.control(
            input.move_to(x, y).is_ok(),
            "control: RemoteInput moved pointer onto nested scroller",
        )?;

        let nested_vadj = fixture.nested.vadjustment();
        let outer_vadj = fixture.outer.vadjustment();

        // 1. Control: scrolling without Ctrl scrolls the nested child scroller.
        let nested_before = nested_vadj.value();
        let outer_before = outer_vadj.value();
        recorder.control(
            input.scroll_vertical_discrete(2).is_ok(),
            "control: non-Ctrl scroll event injected",
        )?;
        settle(LAYOUT_SETTLE);
        let nested_after_plain = nested_vadj.value();
        let outer_after_plain = outer_vadj.value();
        let non_ctrl_seen = fixture.non_ctrl_seen.get();
        recorder.measure("nested_before", nested_before);
        recorder.measure("nested_after_plain", nested_after_plain);
        recorder.measure("outer_after_plain", outer_after_plain);
        recorder.measure("non_ctrl_seen", non_ctrl_seen);
        recorder.control(
            non_ctrl_seen > 0
                && nested_after_plain > nested_before
                && (outer_after_plain - outer_before).abs() < 0.5,
            "control: non-Ctrl scroll passed through Capture to nested scroller",
        )?;

        // 2. Axiom: scrolling with Ctrl held is intercepted at Capture and moves neither scroller.
        let ctrl_before = fixture.ctrl_intercepted.get();
        recorder.control(
            input.key(keysym::CONTROL_L, true).is_ok(),
            "control: Ctrl key pressed",
        )?;
        let scroll_down_ok = input.scroll_vertical_discrete(2).is_ok();
        let scroll_up_ok = input.scroll_vertical_discrete(-2).is_ok();
        let release_ok = input.key(keysym::CONTROL_L, false).is_ok();
        recorder.control(
            scroll_down_ok && scroll_up_ok && release_ok,
            "control: Ctrl+Scroll events injected cleanly",
        )?;
        settle(LAYOUT_SETTLE);

        let nested_after_ctrl = nested_vadj.value();
        let outer_after_ctrl = outer_vadj.value();
        let ctrl_delta = fixture.ctrl_intercepted.get() - ctrl_before;
        recorder.measure("ctrl_intercepted", ctrl_delta);
        recorder.measure("nested_after_ctrl", nested_after_ctrl);
        recorder.measure("outer_after_ctrl", outer_after_ctrl);
        recorder.axiom(
            ctrl_delta >= 2
                && (nested_after_ctrl - nested_after_plain).abs() < 0.5
                && (outer_after_ctrl - outer_after_plain).abs() < 0.5,
            "A137: Capture-phase EventControllerScroll intercepts Ctrl+Scroll over nested scroller",
        )
    })
}
