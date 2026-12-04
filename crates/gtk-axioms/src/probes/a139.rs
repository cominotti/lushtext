// SPDX-License-Identifier: MIT OR Apache-2.0

//! A139: `GtkSourceMap` installs a widget CSS provider at priority `599`
//! (`STYLE_PROVIDER_PRIORITY_APPLICATION - 1`) containing
//! `textview, textview text { font-family: BuilderBlocks; font-size: 4px; line-height: 8px; }`.
//!
//! Therefore:
//! 1. Adding `.monospace` with a `STYLE_PROVIDER_PRIORITY_USER` (`800`) rule
//!    overrides `BuilderBlocks` and inflates `GtkSourceMap::measure(Horizontal)`
//!    past `width-request`, widening the widget because `width-request` is only
//!    a minimum floor in GTK4.
//! 2. An application CSS rule targeting only `.minimap-view` (omitting
//!    `.minimap-view text`) at priority `600` leaves `GtkSourceMap`'s priority-`599`
//!    `textview text` rule in control (`8 px` line height instead of `5 px`).
//! 3. Targeting both `.minimap-view` and `.minimap-view text` with
//!    `font-family: "BuilderBlocks"; font-size: 2.33px; line-height: 5px;`
//!    without `.monospace` keeps `GtkSourceMap::measure(Horizontal)` compact and
//!    invariant under desktop `gtk-xft-dpi` scaling.

use gtk4::gdk;
use gtk4::prelude::*;
use sourceview5::prelude::*;

use super::LAYOUT_SETTLE;
use crate::observation::Recorder;
use crate::session::{Presented, settle};
use crate::{AxiomId, Observation};

/// CSS class styled as LushText's minimap surface.
pub const MINIMAP_CLASS: &str = "minimap-view";
/// Bad `PRIORITY_USER` class simulating a leaked editor font-zoom rule.
pub const BAD_ZOOM_MONO_CLASS: &str = "lza139-zoom-mono";
/// Fixture holding a `GtkSourceView` paired with `GtkSourceMap` inside a horizontal `GtkBox`.
/// Measured widths and line metrics of the `GtkSourceMap` fixture.
#[derive(Clone, Copy, Debug)]
pub struct MinimapCssMeasurement {
    /// `GtkSourceMap::measure(Horizontal, -1)` natural width.
    pub map_measure_natural_w: i32,
    /// `GtkSourceMap` allocated width inside the horizontal `GtkBox`.
    pub map_allocated_w: i32,
    /// Line height of line 0 inside `GtkSourceMap`.
    pub map_line_height_px: i32,
}

/// Fixture holding a `GtkSourceView` paired with `GtkSourceMap` inside a horizontal `GtkBox`.
pub struct MinimapCssFixture {
    display: gdk::Display,
    app_provider: gtk4::CssProvider,
    user_provider: gtk4::CssProvider,
    /// Horizontal outer box matching `editor_body` (`hexpand: false` on map).
    pub root: gtk4::Box,
    /// Paired `sourceview5::View`.
    pub view: sourceview5::View,
    /// Paired `sourceview5::Map`.
    pub map: sourceview5::Map,
}

impl MinimapCssFixture {
    /// Build the fixture and register its `PRIORITY_APPLICATION` + `PRIORITY_USER` providers.
    #[must_use]
    pub fn new() -> Option<Self> {
        let display = gdk::Display::default()?;

        let app_provider = gtk4::CssProvider::new();
        app_provider.load_from_string(&format!(
            ".{MINIMAP_CLASS}, .{MINIMAP_CLASS} text {{ \
             font-family: \"BuilderBlocks\"; \
             font-size: 2.33px; \
             line-height: 5px; \
             }}"
        ));
        gtk4::style_context_add_provider_for_display(
            &display,
            &app_provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );

        let user_provider = gtk4::CssProvider::new();
        user_provider.load_from_string(&format!(
            ".monospace.{BAD_ZOOM_MONO_CLASS} {{ font-family: \"Monospace\"; font-size: 16.5pt; }}"
        ));
        gtk4::style_context_add_provider_for_display(
            &display,
            &user_provider,
            gtk4::STYLE_PROVIDER_PRIORITY_USER,
        );

        let view = sourceview5::View::new();
        view.set_hexpand(true);
        view.set_vexpand(true);
        let text =
            "const long_sample_identifier_for_minimap_width_probe = 1234567890;\n".repeat(30);
        view.buffer().set_text(&text);

        let map = sourceview5::Map::new();
        map.set_view(&view);
        map.set_hexpand(false);
        map.set_vexpand(true);
        map.set_width_request(90);
        map.add_css_class(MINIMAP_CLASS);

        let root = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        root.append(&view);
        root.append(&map);

        Some(Self {
            display,
            app_provider,
            user_provider,
            root,
            view,
            map,
        })
    }

    /// Measure `map`'s natural width, allocated width, and line 0 height.
    #[must_use]
    pub fn measure(&self) -> MinimapCssMeasurement {
        let (_min, nat, _, _) = self.map.measure(gtk4::Orientation::Horizontal, -1);
        let (_y, line_h) = self.map.line_yrange(&self.map.buffer().start_iter());
        MinimapCssMeasurement {
            map_measure_natural_w: nat,
            map_allocated_w: self.map.width(),
            map_line_height_px: line_h,
        }
    }
}

impl Drop for MinimapCssFixture {
    fn drop(&mut self) {
        gtk4::style_context_remove_provider_for_display(&self.display, &self.app_provider);
        gtk4::style_context_remove_provider_for_display(&self.display, &self.user_provider);
    }
}

/// Probe A139. See module documentation.
#[must_use]
pub fn probe_a139() -> Observation {
    Recorder::run(AxiomId::new(139), |recorder| {
        let Some(fixture) = MinimapCssFixture::new() else {
            return recorder.control(false, "control: a default GDK display is present");
        };
        let window = libadwaita::Window::builder()
            .default_width(960)
            .default_height(640)
            .content(&fixture.root)
            .build();
        let _shown = Presented::shown(window);

        let initial_xft_dpi = gtk4::Settings::default().map_or(-1, |s| s.gtk_xft_dpi());
        settle(LAYOUT_SETTLE);
        let isolated = fixture.measure();

        // 1. Adding `.monospace` + PRIORITY_USER zoom rule inflates GtkSourceMap beyond width-request.
        fixture.map.add_css_class("monospace");
        fixture.map.add_css_class(BAD_ZOOM_MONO_CLASS);
        fixture.root.queue_resize();
        settle(LAYOUT_SETTLE);
        let with_user_mono = fixture.measure();
        fixture.map.remove_css_class("monospace");
        fixture.map.remove_css_class(BAD_ZOOM_MONO_CLASS);

        // 2. Raising gtk-xft-dpi (1.5x accessibility text scale) leaves `px` sizing invariant.
        if let Some(settings) = gtk4::Settings::default() {
            settings.set_gtk_xft_dpi(96 * 1024 * 3 / 2);
        }
        fixture.root.queue_resize();
        settle(LAYOUT_SETTLE);
        let scaled_xft = fixture.measure();
        if let Some(settings) = gtk4::Settings::default() {
            settings.set_gtk_xft_dpi(initial_xft_dpi);
        }

        recorder.measure("isolated_measure_w", isolated.map_measure_natural_w);
        recorder.measure("isolated_line_h_px", isolated.map_line_height_px);
        recorder.measure("user_mono_measure_w", with_user_mono.map_measure_natural_w);
        recorder.measure("user_mono_allocated_w", with_user_mono.map_allocated_w);
        recorder.measure("scaled_xft_measure_w", scaled_xft.map_measure_natural_w);

        recorder.control(
            isolated.map_measure_natural_w > 0 && isolated.map_line_height_px > 0,
            "control: isolated GtkSourceMap measures and lays out BuilderBlocks",
        )?;

        recorder.axiom(
            with_user_mono.map_measure_natural_w >= isolated.map_measure_natural_w * 3
                && with_user_mono.map_allocated_w > 90,
            "A139: PRIORITY_USER .monospace zoom rule overrides BuilderBlocks and expands \
             GtkSourceMap past width-request",
        )?;

        recorder.axiom(
            isolated.map_measure_natural_w <= 110
                && isolated.map_line_height_px == 5
                && scaled_xft.map_measure_natural_w == isolated.map_measure_natural_w,
            "A139: styling `.minimap-view, .minimap-view text` in px outside font_zoom keeps \
             width compact and invariant across gtk-xft-dpi scaling",
        )
    })
}
