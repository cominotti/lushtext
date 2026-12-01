// SPDX-License-Identifier: MIT OR Apache-2.0

//! A136: `font-size: <N>%` on a `GtkTextView` and its direct `> text` child
//! subnode (`textview.preview.<class>, textview.preview.<class> > text`) scales
//! body text, relative `TextTag:scale` multipliers, and anchored `GtkLabel`
//! children proportionally without double-scaling an anchored child `GtkTextView`
//! carrying `.monospace.<class> { font-size: <pt>; }`.
//!
//! By contrast, a descendant `textview.preview.<class> text` rule (without `>`)
//! matches the nested `GtkTextView`'s own `text` CSS subnode at higher
//! specificity and overrides its explicit `pt` size with `<N>%`.

use gtk4::prelude::*;

use super::LAYOUT_SETTLE;
use crate::observation::Recorder;
use crate::session::{Presented, settle};
use crate::{AxiomId, Observation};

/// CSS class for the preview text view.
pub const PREVIEW_SURFACE_CLASS: &str = "tab-content-preview-surface";
/// CSS class for the zoomed 150% state (child combinator `> text`).
pub const ZOOM_150_CLASS: &str = "lza136-150";
/// CSS class demonstrating the descendant-combinator specificity collision.
pub const ZOOM_DESCENDANT_BAD_CLASS: &str = "lza136-bad-150";
/// CSS class for `.monospace` at explicit `pt` size.
pub const MONO_150_CLASS: &str = "lza136-mono-150";

/// Display CSS rules pinning A136.
#[must_use]
pub fn preview_zoom_css() -> String {
    format!(
        "\
textview.{PREVIEW_SURFACE_CLASS}.{ZOOM_150_CLASS}, textview.{PREVIEW_SURFACE_CLASS}.{ZOOM_150_CLASS} > text {{ font-size: 150%; }}
textview.{PREVIEW_SURFACE_CLASS}.{ZOOM_DESCENDANT_BAD_CLASS}, textview.{PREVIEW_SURFACE_CLASS}.{ZOOM_DESCENDANT_BAD_CLASS} text {{ font-size: 150%; }}
.monospace.{MONO_150_CLASS} {{ font-size: 16.5pt; }}
"
    )
}

/// Fixture holding a preview `GtkTextView` with anchored `GtkLabel` and
/// `.monospace` child `GtkTextView`, plus a standalone `.monospace` reference.
pub struct PreviewZoomFixture {
    display: gtk4::gdk::Display,
    provider: gtk4::CssProvider,
    /// Root container presented in the probe/sample window.
    pub root: gtk4::Box,
    /// Outer preview `GtkTextView`.
    pub preview_view: gtk4::TextView,
    /// Anchored `GtkLabel` (table-cell stand-in).
    pub anchored_label: gtk4::Label,
    /// Anchored child `GtkTextView` (code-block stand-in) carrying `.monospace`.
    pub anchored_code_view: gtk4::TextView,
    /// Standalone `.monospace` `GtkTextView` control at the same `pt` rule.
    pub control_code_view: gtk4::TextView,
    /// Offset of the `scale = 2.0` heading line in `preview_view`.
    pub heading_line: i32,
}

impl PreviewZoomFixture {
    /// Build the fixture and attach its display CSS provider.
    #[must_use]
    pub fn new() -> Option<Self> {
        let display = gtk4::gdk::Display::default()?;
        let provider = gtk4::CssProvider::new();
        provider.load_from_string(&preview_zoom_css());
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_USER,
        );

        let root = gtk4::Box::new(gtk4::Orientation::Vertical, 8);

        let preview_view = gtk4::TextView::new();
        preview_view.set_editable(false);
        preview_view.set_cursor_visible(false);
        preview_view.add_css_class(PREVIEW_SURFACE_CLASS);

        let buffer = preview_view.buffer();
        let heading_tag = gtk4::TextTag::new(Some("h1"));
        heading_tag.set_scale(2.0);
        buffer.tag_table().add(&heading_tag);

        let mut iter = buffer.start_iter();
        buffer.insert(&mut iter, "Body sample line\n");
        let heading_line = iter.line();
        let h_start = iter.offset();
        buffer.insert(&mut iter, "Heading sample\n");
        let h_begin = buffer.iter_at_offset(h_start);
        buffer.apply_tag(&heading_tag, &h_begin, &iter);

        let anchored_label = gtk4::Label::new(Some("Table cell"));
        let label_anchor = buffer.create_child_anchor(&mut iter);
        preview_view.add_child_at_anchor(&anchored_label, &label_anchor);
        buffer.insert(&mut iter, "\n");

        let anchored_code_view = gtk4::TextView::new();
        anchored_code_view.set_editable(false);
        anchored_code_view.set_monospace(true);
        anchored_code_view.add_css_class("monospace");
        anchored_code_view.add_css_class(MONO_150_CLASS);
        anchored_code_view.buffer().set_text("let x = 1;");
        let code_anchor = buffer.create_child_anchor(&mut iter);
        preview_view.add_child_at_anchor(&anchored_code_view, &code_anchor);

        let control_code_view = gtk4::TextView::new();
        control_code_view.set_editable(false);
        control_code_view.set_monospace(true);
        control_code_view.add_css_class("monospace");
        control_code_view.add_css_class(MONO_150_CLASS);
        control_code_view.buffer().set_text("let x = 1;");

        let scroller = gtk4::ScrolledWindow::builder()
            .hexpand(true)
            .vexpand(true)
            .child(&preview_view)
            .build();
        root.append(&scroller);
        root.append(&control_code_view);

        Some(Self {
            display,
            provider,
            root,
            preview_view,
            anchored_label,
            anchored_code_view,
            control_code_view,
            heading_line,
        })
    }

    /// Select no zoom, child-combinator 150%, or descendant-combinator 150%.
    pub fn set_mode(&self, class: Option<&str>) {
        self.preview_view.remove_css_class(ZOOM_150_CLASS);
        self.preview_view
            .remove_css_class(ZOOM_DESCENDANT_BAD_CLASS);
        if let Some(class) = class {
            self.preview_view.add_css_class(class);
        }
    }

    /// Pango font size (in Pango units) of a widget's context.
    #[must_use]
    pub fn pango_size(widget: &impl IsA<gtk4::Widget>) -> i32 {
        widget
            .pango_context()
            .font_description()
            .map_or(0, |desc| desc.size())
    }

    /// Rendered pixel height of `line` inside `view`.
    #[must_use]
    pub fn line_height(view: &gtk4::TextView, line: i32) -> i32 {
        let buffer = view.buffer();
        let iter = buffer
            .iter_at_line(line)
            .unwrap_or_else(|| buffer.start_iter());
        view.line_yrange(&iter).1
    }
}

impl Drop for PreviewZoomFixture {
    fn drop(&mut self) {
        gtk4::style_context_remove_provider_for_display(&self.display, &self.provider);
    }
}

/// Probe A136.
#[must_use]
pub fn probe_a136() -> Observation {
    Recorder::run(AxiomId::new(136), |recorder| {
        let fixture = recorder.require(PreviewZoomFixture::new(), "control: display available")?;
        let _shown = Presented::checked_sized(
            recorder,
            &fixture.root,
            (640, 480),
            "control: preview zoom fixture presented",
        )?;
        settle(LAYOUT_SETTLE);

        // Baseline at 100%.
        let body_100 = PreviewZoomFixture::pango_size(&fixture.preview_view);
        let body_line_100 = PreviewZoomFixture::line_height(&fixture.preview_view, 0);
        let heading_line_100 =
            PreviewZoomFixture::line_height(&fixture.preview_view, fixture.heading_line);
        let label_100 = PreviewZoomFixture::pango_size(&fixture.anchored_label);
        let control_code_line = PreviewZoomFixture::line_height(&fixture.control_code_view, 0);
        let anchored_code_100 = PreviewZoomFixture::line_height(&fixture.anchored_code_view, 0);
        recorder.measure("body_100_pango", body_100);
        recorder.measure("body_line_100_px", body_line_100);
        recorder.measure("heading_line_100_px", heading_line_100);
        recorder.measure("label_100_pango", label_100);
        recorder.measure("control_code_line_px", control_code_line);
        recorder.measure("anchored_code_line_100_px", anchored_code_100);
        recorder.control(
            body_100 > 0
                && label_100 > 0
                && body_line_100 > 0
                && heading_line_100 > body_line_100
                && control_code_line > 0
                && anchored_code_100 == control_code_line,
            "control: baseline 100% fonts and anchored code control resolved",
        )?;

        // Child combinator (> text) at 150%.
        fixture.set_mode(Some(ZOOM_150_CLASS));
        settle(LAYOUT_SETTLE);

        let body_150 = PreviewZoomFixture::pango_size(&fixture.preview_view);
        let body_line_150 = PreviewZoomFixture::line_height(&fixture.preview_view, 0);
        let heading_line_150 =
            PreviewZoomFixture::line_height(&fixture.preview_view, fixture.heading_line);
        let label_150 = PreviewZoomFixture::pango_size(&fixture.anchored_label);
        let anchored_code_150 = PreviewZoomFixture::line_height(&fixture.anchored_code_view, 0);
        recorder.measure("body_150_pango", body_150);
        recorder.measure("body_line_150_px", body_line_150);
        recorder.measure("heading_line_150_px", heading_line_150);
        recorder.measure("label_150_pango", label_150);
        recorder.measure("anchored_code_line_150_px", anchored_code_150);

        let expected_body_150 = (body_100 * 3 + 1) / 2;
        let expected_label_150 = (label_100 * 3 + 1) / 2;
        recorder.axiom(
            (body_150 - expected_body_150).abs() <= 256
                && body_line_150 > body_line_100
                && heading_line_150 > heading_line_100
                && heading_line_150 > body_line_150
                && (label_150 - expected_label_150).abs() <= 256,
            "A136: > text scales body text, relative TextTag:scale, and anchored GtkLabel proportionally",
        )?;
        recorder.axiom(
            anchored_code_150 == control_code_line,
            "A136: anchored child GtkTextView with explicit .monospace pt rule is not double-scaled",
        )?;

        // Observation: check descendant combinator as well for toolkit comparison.
        fixture.set_mode(Some(ZOOM_DESCENDANT_BAD_CLASS));
        settle(LAYOUT_SETTLE);
        let anchored_code_descendant =
            PreviewZoomFixture::line_height(&fixture.anchored_code_view, 0);
        recorder.measure("anchored_code_line_descendant_px", anchored_code_descendant);
        Ok(())
    })
}
