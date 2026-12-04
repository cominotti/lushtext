// SPDX-License-Identifier: MIT OR Apache-2.0

//! Samples for A138 (display `FontRendering::Manual` + `gtk-hint-font-metrics`),
//! A139 (`GtkSourceMap` CSS priority/subnode isolation), and A140 (post-zoom
//! `queue_allocate` and A106 scaled bottom-margin resync).

pub(super) mod a138 {
    //! Sample for A138: toggle `GtkSettings` between `Automatic` (unhinted
    //! Pango `ink_rect`) and `Manual + gtk-hint-font-metrics = true`.

    use crate::support;
    use gtk_lush_axioms::{GlyphMetricsFixture, apply_font_settings};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let Some(fixture) = GlyphMetricsFixture::new() else {
            return;
        };
        ui.set_fixture(&fixture.root);
        let root_auto = fixture.root.clone();
        ui.add_control("Automatic (unhinted)", move || {
            apply_font_settings(gtk4::FontRendering::Automatic, false, &root_auto);
        });
        let root_manual = fixture.root.clone();
        ui.add_control("Manual + Hint Metrics", move || {
            apply_font_settings(gtk4::FontRendering::Manual, true, &root_manual);
        });
        let label = fixture.glyph_label.clone();
        let _retained = std::rc::Rc::new(fixture);
        ui.set_readout(move || {
            let _ = &_retained;
            let layout = label.create_pango_layout(Some("E"));
            let (ink, _) = layout.extents();
            let manual = gtk4::Settings::default().is_some_and(|s| {
                s.gtk_font_rendering() == gtk4::FontRendering::Manual
                    && s.is_gtk_hint_font_metrics()
            });
            format!(
                "manual_hint={} | E ink_y={} ink_h={} (px={:.3})",
                manual,
                ink.y(),
                ink.height(),
                f64::from(ink.height()) / f64::from(pango::SCALE),
            )
        });
    }
}

pub(super) mod a139 {
    //! Sample for A139: toggle between isolated `.minimap-view, .minimap-view text`
    //! (`2.33px`), node-only `.lza139-node-only`, and leaked `.monospace` zoom rule.

    use crate::support;
    use gtk_lush_axioms::{BAD_ZOOM_MONO_CLASS, MINIMAP_CLASS, MinimapCssFixture};
    use gtk4::prelude::*;

    pub(crate) fn build(ui: &support::SampleUi) {
        let Some(fixture) = MinimapCssFixture::new() else {
            return;
        };
        ui.set_fixture(&fixture.root);
        let map_ok = fixture.map.clone();
        ui.add_control("Isolated px", move || {
            map_ok.remove_css_class("monospace");
            map_ok.remove_css_class(BAD_ZOOM_MONO_CLASS);
            map_ok.add_css_class(MINIMAP_CLASS);
        });
        let map_leak = fixture.map.clone();
        ui.add_control("Leaked .monospace zoom", move || {
            map_leak.add_css_class(MINIMAP_CLASS);
            map_leak.add_css_class("monospace");
            map_leak.add_css_class(BAD_ZOOM_MONO_CLASS);
        });
        let retained = std::rc::Rc::new(fixture);
        ui.set_readout(move || {
            let m = retained.measure();
            format!(
                "measure_w={} alloc_w={} line_h={}px",
                m.map_measure_natural_w, m.map_allocated_w, m.map_line_height_px
            )
        });
    }
}

pub(super) mod a140 {
    //! Sample for A140: zoom a paired `GtkSourceView` between `100%` and `200%`
    //! with EOF bottom margin and observe the scaled `GtkSourceMap` margin update.

    use crate::support;
    use gtk_lush_axioms::{
        A140_EDITOR_SURFACE_CLASS, A140_EDITOR_ZOOM_200_CLASS, A140_MAP_ISOLATED_CLASS, MapFixture,
    };
    use gtk4::prelude::*;
    use std::cell::Cell;
    use std::rc::Rc;

    pub(crate) fn build(ui: &support::SampleUi) {
        let Some(display) = gtk4::gdk::Display::default() else {
            return;
        };
        let provider = gtk4::CssProvider::new();
        provider.load_from_string(&format!(
            "textview.{A140_EDITOR_SURFACE_CLASS}, textview.{A140_EDITOR_SURFACE_CLASS} text {{ \
             font-family: \"Monospace\"; font-size: 10pt; }}\n\
             textview.{A140_EDITOR_SURFACE_CLASS}.{A140_EDITOR_ZOOM_200_CLASS}, \
             textview.{A140_EDITOR_SURFACE_CLASS}.{A140_EDITOR_ZOOM_200_CLASS} text {{ \
             font-family: \"Monospace\"; font-size: 20pt; }}\n\
             .{A140_MAP_ISOLATED_CLASS}, .{A140_MAP_ISOLATED_CLASS} text {{ \
             font-family: \"BuilderBlocks\"; font-size: 2.33px; line-height: 5px; }}"
        ));
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_USER,
        );
        let fixture = Rc::new(MapFixture::new(200));
        fixture.view.add_css_class(A140_EDITOR_SURFACE_CLASS);
        fixture.map.add_css_class(A140_MAP_ISOLATED_CLASS);
        fixture.view.set_bottom_margin(400);
        ui.set_fixture(&fixture.root);
        let zoomed = Rc::new(Cell::new(false));
        let f_toggle = Rc::clone(&fixture);
        let z_toggle = Rc::clone(&zoomed);
        ui.add_control("Toggle 100% / 200%", move || {
            let next = !z_toggle.get();
            z_toggle.set(next);
            if next {
                f_toggle.view.add_css_class(A140_EDITOR_ZOOM_200_CLASS);
            } else {
                f_toggle.view.remove_css_class(A140_EDITOR_ZOOM_200_CLASS);
            }
            f_toggle.view.queue_allocate();
        });
        let z_read = Rc::clone(&zoomed);
        ui.set_readout(move || {
            let _ = &provider;
            let rect = fixture
                .view
                .iter_location(&fixture.view.buffer().end_iter());
            format!(
                "zoom={} view_doc={}px",
                if z_read.get() { "200%" } else { "100%" },
                rect.y() + rect.height()
            )
        });
    }
}
