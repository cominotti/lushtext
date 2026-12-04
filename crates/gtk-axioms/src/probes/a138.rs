// SPDX-License-Identifier: MIT OR Apache-2.0

//! A138: Under `GTK_FONT_RENDERING_AUTOMATIC` (`GTK >= 4.16`, 1x scale),
//! `GskGpuGlyphCache` (Vulkan/GL) allocates glyph atlas tiles from unhinted
//! `pango_font_get_glyph_extents` `ink_rect` while Cairo/FreeType rasterizes
//! with `CAIRO_HINT_STYLE_SLIGHT`, clipping the top pixel row when hinted cap
//! height rounds above unhinted `ink_rect` (such as `Adwaita Mono 12.1pt` =
//! `110%` of `11pt`). Setting `GtkSettings: gtk-font-rendering = Manual` and
//! `gtk-hint-font-metrics = true` aligns Pango ink metrics to the hinted
//! raster bitmap with zero top-row clipping.

use gtk4::gdk;
use gtk4::prelude::*;

use super::LAYOUT_SETTLE;
use crate::observation::Recorder;
use crate::session::{Presented, settle};
use crate::{AxiomId, Observation};

/// CSS class for the presented 12.1pt monospace test surface.
pub const FONT_SURFACE_CLASS: &str = "lza138-surface";

/// Snapshot of glyph metrics and optional GPU pixel ink under one `GtkSettings` mode.
#[derive(Clone, Debug)]
pub struct GlyphMetricSnapshot {
    /// Active GSK renderer class name.
    pub renderer: String,
    /// Pango ink `y` offset in Pango units.
    pub ink_y_units: i32,
    /// Pango ink height in Pango units.
    pub ink_height_units: i32,
    /// Optional GPU top-row max alpha (`None` on Cairo).
    pub gpu_top_row_ink: Option<u8>,
}

/// Fixture presenting a `GtkTextView` styled at `12.1pt` (`110%` of `11pt`).
pub struct GlyphMetricsFixture {
    display: gdk::Display,
    provider: gtk4::CssProvider,
    /// Root container.
    pub root: gtk4::Box,
    /// Presented monospace label showing uppercase `E` for sharp cap-row reads.
    pub glyph_label: gtk4::Label,
    /// Presented `GtkTextView` showing uppercase `E` at `12.1pt`.
    pub text_view: gtk4::TextView,
}

impl GlyphMetricsFixture {
    /// Build the fixture and register its display CSS rule.
    #[must_use]
    pub fn new() -> Option<Self> {
        let display = gdk::Display::default()?;
        let provider = gtk4::CssProvider::new();
        provider.load_from_string(&format!(
            ".{FONT_SURFACE_CLASS}, .{FONT_SURFACE_CLASS} text {{ \
             font-family: \"Adwaita Mono\", \"Monospace\"; \
             font-size: 12.1pt; \
             color: #ffffff; \
             background-color: #000000; \
             }}"
        ));
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_USER,
        );

        let root = gtk4::Box::new(gtk4::Orientation::Vertical, 6);
        let glyph_label = gtk4::Label::new(Some("E"));
        glyph_label.add_css_class(FONT_SURFACE_CLASS);

        let text_view = gtk4::TextView::new();
        text_view.set_editable(false);
        text_view.set_cursor_visible(false);
        text_view.add_css_class(FONT_SURFACE_CLASS);
        text_view.buffer().set_text("README\nE");

        root.append(&glyph_label);
        root.append(&text_view);

        Some(Self {
            display,
            provider,
            root,
            glyph_label,
            text_view,
        })
    }

    /// Measure `"E"` `ink_rect` (Pango units) on the widget context, plus GPU top
    /// stroke alpha when running under Vulkan or GL.
    #[must_use]
    pub fn measure_glyph(&self, window: &libadwaita::Window) -> GlyphMetricSnapshot {
        let layout = self.glyph_label.create_pango_layout(Some("E"));
        let (ink, _logical) = layout.extents();
        let renderer = window
            .renderer()
            .map_or_else(|| "none".to_owned(), |r| r.type_().name().to_owned());

        let gpu_top_row_ink = if is_gpu_renderer(&renderer) {
            capture_top_row_alpha(&self.glyph_label, window)
        } else {
            None
        };

        GlyphMetricSnapshot {
            renderer,
            ink_y_units: ink.y(),
            ink_height_units: ink.height(),
            gpu_top_row_ink,
        }
    }
}

impl Drop for GlyphMetricsFixture {
    fn drop(&mut self) {
        gtk4::style_context_remove_provider_for_display(&self.display, &self.provider);
    }
}

fn is_gpu_renderer(renderer: &str) -> bool {
    renderer.contains("Vulkan") || renderer.contains("GLRenderer") || renderer.contains("Ngl")
}

fn capture_top_row_alpha(label: &gtk4::Label, window: &libadwaita::Window) -> Option<u8> {
    let renderer = window.renderer()?;
    let w = label.width();
    let h = label.height();
    if w <= 0 || h <= 0 {
        return None;
    }
    let paintable = gtk4::WidgetPaintable::new(Some(label));
    let snapshot = gtk4::Snapshot::new();
    paintable.snapshot(&snapshot, f64::from(w), f64::from(h));
    let node = snapshot.to_node()?;
    let texture = renderer.render_texture(&node, None);
    let tw = usize::try_from(texture.width()).ok()?;
    let th = usize::try_from(texture.height()).ok()?;
    if tw == 0 || th == 0 {
        return None;
    }
    let mut downloader = gtk4::gdk::TextureDownloader::new(&texture);
    downloader.set_format(gtk4::gdk::MemoryFormat::R8g8b8a8);
    let (bytes, stride) = downloader.download_bytes();

    // Brightest non-background luminance on the first inked row of white 'E' on black bg.
    for row in 0..th {
        let start = row * stride;
        let end = start + tw * 4;
        let row_slice = bytes.get(start..end)?;
        let max_red = row_slice
            .as_chunks::<4>()
            .0
            .iter()
            .map(|px| px[0])
            .max()
            .unwrap_or(0);
        if max_red > 10 {
            return Some(max_red);
        }
    }
    Some(0)
}

/// Apply `(rendering, hint_metrics)` to display `GtkSettings` and settle layout.
pub fn apply_font_settings(rendering: gtk4::FontRendering, hint_metrics: bool, root: &gtk4::Box) {
    if let Some(settings) = gtk4::Settings::default() {
        settings.set_gtk_font_rendering(rendering);
        settings.set_gtk_hint_font_metrics(hint_metrics);
    }
    root.queue_resize();
    settle(LAYOUT_SETTLE);
}

/// Probe A138. See module documentation.
#[must_use]
pub fn probe_a138() -> Observation {
    Recorder::run(AxiomId::new(138), |recorder| {
        let Some(fixture) = GlyphMetricsFixture::new() else {
            return recorder.control(false, "control: a default GDK display is present");
        };
        let window = libadwaita::Window::builder()
            .default_width(320)
            .default_height(200)
            .content(&fixture.root)
            .build();
        let shown = Presented::shown(window);

        let initial_rendering = gtk4::Settings::default()
            .map_or(gtk4::FontRendering::Automatic, |s| s.gtk_font_rendering());
        let initial_hint = gtk4::Settings::default().is_some_and(|s| s.is_gtk_hint_font_metrics());

        apply_font_settings(gtk4::FontRendering::Automatic, false, &fixture.root);
        let auto_snap = fixture.measure_glyph(shown.window());

        apply_font_settings(gtk4::FontRendering::Manual, true, &fixture.root);
        let manual_snap = fixture.measure_glyph(shown.window());

        apply_font_settings(initial_rendering, initial_hint, &fixture.root);

        recorder.measure("renderer", &manual_snap.renderer);
        recorder.measure("auto_ink_y_units", auto_snap.ink_y_units);
        recorder.measure("auto_ink_height_units", auto_snap.ink_height_units);
        recorder.measure("manual_ink_y_units", manual_snap.ink_y_units);
        recorder.measure("manual_ink_height_units", manual_snap.ink_height_units);
        if let Some(alpha) = auto_snap.gpu_top_row_ink {
            recorder.measure("auto_gpu_top_row_ink", i32::from(alpha));
        }
        if let Some(alpha) = manual_snap.gpu_top_row_ink {
            recorder.measure("manual_gpu_top_row_ink", i32::from(alpha));
        }

        recorder.control(
            auto_snap.ink_height_units > 0 && manual_snap.ink_height_units > 0,
            "control: presented glyph reports positive Pango ink height",
        )?;

        recorder.axiom(
            auto_snap.ink_height_units % pango::SCALE != 0
                && auto_snap.ink_height_units < manual_snap.ink_height_units,
            "A138: under FontRendering::Automatic on 1x scale, Adwaita Mono 12.1pt reports \
             unhinted fractional ink height strictly smaller than hinted height",
        )?;

        let gpu_intact = manual_snap.gpu_top_row_ink.is_none_or(|top| top >= 180);
        recorder.axiom(
            manual_snap.ink_y_units % pango::SCALE == 0
                && manual_snap.ink_height_units % pango::SCALE == 0
                && gpu_intact,
            "A138: FontRendering::Manual + gtk-hint-font-metrics aligns Pango glyph ink bounds \
             to integer pixels without top-row GPU clipping",
        )
    })
}
