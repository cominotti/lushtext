// SPDX-License-Identifier: MIT OR Apache-2.0

//! Sample for A141: toggle `.minimap-view slider` ink transparency and pointer-transparent
//! indicator overlay over a live `GtkSourceMap`.

use crate::support;
use gtk_lush_axioms::{A141_LINES, A141TransparentSliderOverlayFixture};
use gtk4::prelude::*;

pub(crate) fn build(ui: &support::SampleUi) {
    let Some(fixture) = A141TransparentSliderOverlayFixture::new() else {
        return;
    };
    ui.set_fixture(&fixture.root);
    let indicator_toggle = fixture.indicator.clone();
    ui.add_control("Toggle indicator", move || {
        indicator_toggle.set_visible(!indicator_toggle.is_visible());
    });
    let view_scroll = fixture.view.clone();
    let indicator_redraw = fixture.indicator.clone();
    ui.add_control("Scroll mid", move || {
        if let Some(vadj) = view_scroll.vadjustment() {
            vadj.set_value((vadj.upper() - vadj.page_size()) / 2.0);
        }
        indicator_redraw.queue_draw();
    });
    let retained = std::rc::Rc::new(fixture);
    ui.set_readout(move || {
        let vscroll = retained.view.vadjustment().map_or(0.0, |adj| adj.value());
        format!(
            "lines={} vscroll={vscroll:.1} indicator_can_target={}",
            A141_LINES,
            retained.indicator.can_target()
        )
    });
}
