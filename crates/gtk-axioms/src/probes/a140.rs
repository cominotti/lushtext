// SPDX-License-Identifier: MIT OR Apache-2.0

//! A140: Swapping a zoom CSS class on a presented `GtkSourceView` paired with a
//! `GtkSourceMap` changes `editor_document_height / source_map_document_height`.
//! Because GtkSourceView >= 5.22 (A106) derives the native slider position from
//! both views' scaled content heights, post-zoom layout requires queuing
//! allocation (`queue_allocate`, A37) and recomputing `scaled_bottom_margin` after
//! the zoomed CSS layout settles so the slider stays aligned with visible lines.

use gtk4::gdk;
use gtk4::prelude::*;

use super::LAYOUT_SETTLE;
use super::a99::MapFixture;
use super::a103::slider;
use super::a106::{ALIGNED_PX, LINES, VIEW_BOTTOM_MARGIN};
use crate::observation::Recorder;
use crate::session::{Presented, settle};
use crate::{AxiomId, Observation};

/// Editor view CSS class for A140 zoom transition.
pub const EDITOR_SURFACE_CLASS: &str = "lza140-editor";
/// Class doubling editor font size from `10pt` to `20pt`.
pub const EDITOR_ZOOM_200_CLASS: &str = "lza140-zoom-200";
/// Class keeping `GtkSourceMap` isolated at pixel scale.
pub const MAP_ISOLATED_CLASS: &str = "lza140-map";

fn document_height(view: &impl IsA<gtk4::TextView>) -> i32 {
    let view = view.as_ref();
    let rect = view.iter_location(&view.buffer().end_iter());
    rect.y() + rect.height()
}

fn scaled_bottom_margin(fixture: &MapFixture) -> i32 {
    let view_doc = i64::from(document_height(&fixture.view));
    let map_doc = i64::from(document_height(&fixture.map));
    if view_doc <= 0 {
        return 0;
    }
    let view_margins = i64::from(fixture.view.top_margin() + fixture.view.bottom_margin());
    let scaled = (view_margins * map_doc + view_doc / 2) / view_doc;
    i32::try_from(scaled - i64::from(fixture.map.top_margin())).map_or(0, |margin| margin.max(0))
}

fn slider_top_minus_line_y(fixture: &MapFixture) -> Option<i32> {
    let vadjustment = fixture.view.vadjustment()?;
    let middle = (vadjustment.upper() - vadjustment.page_size()) / 2.0;
    vadjustment.set_value(middle.floor());
    settle(LAYOUT_SETTLE);
    settle(LAYOUT_SETTLE);
    let visible = fixture.view.visible_rect();
    let (top_iter, _) = fixture.view.line_at_y(visible.y());
    let in_map = fixture.map.iter_location(&top_iter);
    let (_, line_y) =
        fixture
            .map
            .buffer_to_window_coords(gtk4::TextWindowType::Widget, in_map.x(), in_map.y());
    let bounds = slider(&fixture.map)?.compute_bounds(&fixture.map)?;
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a slider coordinate inside a map a few hundred pixels tall"
    )]
    let slider_y = bounds.y().round() as i32;
    Some(slider_y - line_y)
}

/// Probe A140. See module documentation.
#[must_use]
pub fn probe_a140() -> Observation {
    Recorder::run(AxiomId::new(140), |recorder| {
        let Some(display) = gdk::Display::default() else {
            return recorder.control(false, "control: a default GDK display is present");
        };
        let provider = gtk4::CssProvider::new();
        provider.load_from_string(&format!(
            "textview.{EDITOR_SURFACE_CLASS}, textview.{EDITOR_SURFACE_CLASS} text {{ \
             font-family: \"Monospace\"; font-size: 10pt; }}\n\
             textview.{EDITOR_SURFACE_CLASS}.{EDITOR_ZOOM_200_CLASS}, \
             textview.{EDITOR_SURFACE_CLASS}.{EDITOR_ZOOM_200_CLASS} text {{ \
             font-family: \"Monospace\"; font-size: 20pt; }}\n\
             .{MAP_ISOLATED_CLASS}, .{MAP_ISOLATED_CLASS} text {{ \
             font-family: \"BuilderBlocks\"; font-size: 2.33px; line-height: 5px; }}"
        ));
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_USER,
        );

        let fixture = MapFixture::new(LINES);
        fixture.view.add_css_class(EDITOR_SURFACE_CLASS);
        fixture.map.add_css_class(MAP_ISOLATED_CLASS);

        let window = libadwaita::Window::builder()
            .default_width(960)
            .default_height(640)
            .content(&fixture.root)
            .build();
        let _shown = Presented::shown(window);

        fixture.view.set_bottom_margin(VIEW_BOTTOM_MARGIN);
        fixture.view.queue_allocate();
        settle(LAYOUT_SETTLE);

        let margin_100 = scaled_bottom_margin(&fixture);
        fixture.map.set_bottom_margin(margin_100);
        fixture.map.queue_allocate();
        let view_doc_100 = document_height(&fixture.view);
        let offset_100 = slider_top_minus_line_y(&fixture);

        // Zoom editor from 100% (10pt) to 200% (20pt) while keeping map isolated, then queue_allocate.
        fixture.view.add_css_class(EDITOR_ZOOM_200_CLASS);
        fixture.view.queue_allocate();
        settle(LAYOUT_SETTLE);
        settle(LAYOUT_SETTLE);

        let view_doc_200 = document_height(&fixture.view);
        let margin_200 = scaled_bottom_margin(&fixture);
        fixture.map.set_bottom_margin(margin_200);
        fixture.map.queue_allocate();
        let offset_200 = slider_top_minus_line_y(&fixture);

        gtk4::style_context_remove_provider_for_display(&display, &provider);

        recorder.measure("view_doc_100_px", view_doc_100);
        recorder.measure("view_doc_200_px", view_doc_200);
        recorder.measure("scaled_margin_100_px", margin_100);
        recorder.measure("scaled_margin_200_px", margin_200);
        recorder.measure("offset_100_px", offset_100.unwrap_or(9999));
        recorder.measure("offset_200_px", offset_200.unwrap_or(9999));

        recorder.control(
            offset_100.is_some_and(|delta| delta.abs() <= ALIGNED_PX),
            "control: slider aligns within 3 px at 100% with scaled bottom margin",
        )?;

        recorder.axiom(
            view_doc_200 > view_doc_100 && margin_200 < margin_100,
            "A140: zooming editor changes document height ratio and shrinks scaled map bottom margin",
        )?;

        recorder.axiom(
            offset_200.is_some_and(|delta| delta.abs() <= ALIGNED_PX),
            "A140: post-zoom queue_allocate and scaled bottom-margin resync keep slider within 3 px",
        )
    })
}
