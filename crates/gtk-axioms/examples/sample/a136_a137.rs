// SPDX-License-Identifier: MIT OR Apache-2.0

//! Samples for A136 (preview percentage font scaling without nested code-block
//! double scaling) and A137 (Capture-phase Ctrl+Scroll over nested scrollers).

pub(super) mod a136 {
    //! Sample for A136: toggle between `100%`, `> text` `150%`, and the broken
    //! descendant `text` `150%` rule to compare the preview and nested
    //! `.monospace` `GtkTextView` heights.

    use crate::support;
    use gtk_lush_axioms::{PreviewZoomFixture, ZOOM_150_CLASS, ZOOM_DESCENDANT_BAD_CLASS};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let Some(fixture) = PreviewZoomFixture::new() else {
            return;
        };
        ui.set_fixture(&fixture.root);
        let current = std::rc::Rc::new(std::cell::Cell::new("100%"));
        for (label, class) in [
            ("100% (default)", None),
            ("150% (> text)", Some(ZOOM_150_CLASS)),
            (
                "150% (bad descendant text)",
                Some(ZOOM_DESCENDANT_BAD_CLASS),
            ),
        ] {
            let root = fixture.root.clone();
            let preview = fixture.preview_view.clone();
            let current = std::rc::Rc::clone(&current);
            let _keep_provider = &fixture;
            ui.add_control(label, move || {
                preview.remove_css_class(ZOOM_150_CLASS);
                preview.remove_css_class(ZOOM_DESCENDANT_BAD_CLASS);
                if let Some(class) = class {
                    preview.add_css_class(class);
                }
                current.set(label);
                root.queue_resize();
            });
        }
        // Keep fixture alive for the sample UI lifetime.
        let anchored_code = fixture.anchored_code_view.clone();
        let control_code = fixture.control_code_view.clone();
        let preview_view = fixture.preview_view.clone();
        let anchored_label = fixture.anchored_label.clone();
        let _retained = std::rc::Rc::new(fixture);
        ui.set_readout(move || {
            let _ = &_retained;
            format!(
                "mode {} | preview pango {} | label pango {} | anchored code line {}px | control code line {}px",
                current.get(),
                PreviewZoomFixture::pango_size(&preview_view),
                PreviewZoomFixture::pango_size(&anchored_label),
                PreviewZoomFixture::line_height(&anchored_code, 0),
                PreviewZoomFixture::line_height(&control_code, 0),
            )
        });
    }
}

pub(super) mod a137 {
    //! Sample for A137: outer `GtkScrolledWindow` with a `Capture`-phase
    //! `EventControllerScroll` wrapping a nested scrollable area. Hold `Ctrl`
    //! while scrolling over the nested box to verify the outer controller
    //! intercepts it without moving either scrollbar.

    use crate::support;
    use gtk4::gdk;
    use gtk4::glib;
    use gtk4::prelude::*;
    use std::cell::Cell;
    use std::rc::Rc;

    pub(crate) fn build(ui: &support::SampleUi) {
        let nested_box = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
        for line in 0..80 {
            let label = gtk4::Label::new(Some(&format!("Nested code block line {line:02}")));
            label.set_xalign(0.0);
            nested_box.append(&label);
        }
        let nested = gtk4::ScrolledWindow::builder()
            .hexpand(true)
            .height_request(180)
            .child(&nested_box)
            .build();

        let outer_box = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
        outer_box.append(&nested);
        for line in 0..60 {
            let label = gtk4::Label::new(Some(&format!("Outer paragraph {line:02}")));
            label.set_xalign(0.0);
            outer_box.append(&label);
        }
        let outer = gtk4::ScrolledWindow::builder()
            .hexpand(true)
            .vexpand(true)
            .child(&outer_box)
            .build();

        let ctrl_hits = Rc::new(Cell::new(0u32));
        let plain_hits = Rc::new(Cell::new(0u32));
        let controller =
            gtk4::EventControllerScroll::new(gtk4::EventControllerScrollFlags::BOTH_AXES);
        controller.set_propagation_phase(gtk4::PropagationPhase::Capture);
        {
            let ctrl_hits = Rc::clone(&ctrl_hits);
            let plain_hits = Rc::clone(&plain_hits);
            controller.connect_scroll(move |ctrl, _dx, _dy| {
                if ctrl
                    .current_event_state()
                    .contains(gdk::ModifierType::CONTROL_MASK)
                {
                    ctrl_hits.set(ctrl_hits.get() + 1);
                    glib::Propagation::Stop
                } else {
                    plain_hits.set(plain_hits.get() + 1);
                    glib::Propagation::Proceed
                }
            });
        }
        outer.add_controller(controller);

        ui.set_fixture(&outer);
        let nested_vadj = nested.vadjustment();
        let outer_vadj = outer.vadjustment();
        ui.set_readout(move || {
            format!(
                "ctrl_hits {} | plain_hits {} | nested_v {:.1} | outer_v {:.1}",
                ctrl_hits.get(),
                plain_hits.get(),
                nested_vadj.value(),
                outer_vadj.value(),
            )
        });
    }
}
