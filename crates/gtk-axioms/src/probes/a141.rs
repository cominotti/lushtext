// SPDX-License-Identifier: MIT OR Apache-2.0

//! A141: Styling `GtkSourceMap`'s slider transparent (`background-color: transparent;
//! border: 1px solid transparent; box-shadow: none;` preserving its `-13px` outset and
//! `13px` horizontal padding across default, `:hover`, and `.dragging:hover` states)
//! keeps `GtkSourceMapSlider` allocated (zero A103 warnings) while a `can-target = false`
//! `GtkOverlay` `DrawingArea` sibling with `set_measure_overlay(false)` renders above the
//! map without changing `GtkOverlay`'s measured width and forwards pointer click/drag
//! events through to `GtkSourceMap` to scroll the paired view.

use gtk4::gdk;
use gtk4::prelude::*;
use sourceview5::prelude::*;

use super::LAYOUT_SETTLE;
use super::a103::{SLIDER_WARNING, slider};
use super::remote_input::{BUTTON_PRIMARY, RemoteInput, centre_on_screen, fullscreen_window};
use super::text::LogCapture;
use crate::observation::Recorder;
use crate::session::{Presented, settle};
use crate::{AxiomId, Observation};

/// CSS class marking the isolated overlay `GtkSourceMap` in A141.
pub const MAP_OVERLAY_CLASS: &str = "lza141-minimap";

/// CSS class marking the non-targetable viewport overlay `DrawingArea`.
pub const INDICATOR_CLASS: &str = "lza141-viewport-indicator";

/// Number of buffer lines long enough for clear vertical scroll scrubbing.
pub const LINES: usize = 600;

/// Fixture holding a paired `GtkSourceView` and overlay-wrapped `GtkSourceMap`
/// with a transparent slider and a non-targetable overlay `DrawingArea`.
pub struct TransparentSliderOverlayFixture {
    display: gdk::Display,
    provider: gtk4::CssProvider,
    /// Fullscreen/box host containing editor view and overlay-wrapped minimap.
    pub root: gtk4::Box,
    /// Main editor `sourceview5::View`.
    pub view: sourceview5::View,
    /// Minimap `GtkOverlay` hosting `source_map` and the indicator sibling.
    pub overlay: gtk4::Overlay,
    /// Underlying `sourceview5::Map`.
    pub map: sourceview5::Map,
    /// Non-targetable `DrawingArea` overlay sibling (`measure-overlay = false`).
    pub indicator: gtk4::DrawingArea,
}

impl TransparentSliderOverlayFixture {
    /// Build the overlay-wrapped minimap fixture with transparent slider CSS.
    #[must_use]
    pub fn new() -> Option<Self> {
        let display = gdk::Display::default()?;
        let provider = gtk4::CssProvider::new();
        provider.load_from_string(&format!(
            ".{MAP_OVERLAY_CLASS}, .{MAP_OVERLAY_CLASS} text {{ \
             font-family: \"BuilderBlocks\"; font-size: 2.33px; line-height: 5px; }}\n\
             .{MAP_OVERLAY_CLASS} slider, \
             .{MAP_OVERLAY_CLASS} slider:hover, \
             .{MAP_OVERLAY_CLASS} slider.dragging:hover {{ \
             background-color: transparent; border: 1px solid transparent; border-radius: 0; \
             box-shadow: none; margin-left: -13px; margin-right: -13px; \
             padding-left: 13px; padding-right: 13px; }}\n\
             .{INDICATOR_CLASS} {{ background: transparent; }}"
        ));
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
        );

        let view = sourceview5::View::new();
        view.set_hexpand(true);
        view.set_vexpand(true);
        let text = (0..LINES)
            .map(|idx| format!("line {idx:04}: const SAMPLE_IDENTIFIER = {idx};\n"))
            .collect::<String>();
        view.buffer().set_text(&text);

        let scroller = gtk4::ScrolledWindow::builder()
            .hexpand(true)
            .vexpand(true)
            .child(&view)
            .build();

        let map = sourceview5::Map::new();
        map.set_view(&view);
        map.set_hexpand(false);
        map.set_vexpand(true);
        map.set_wrap_mode(gtk4::WrapMode::None);
        map.set_margin_start(13);
        map.set_margin_end(13);
        map.add_css_class(MAP_OVERLAY_CLASS);

        let indicator = gtk4::DrawingArea::new();
        indicator.set_can_target(false);
        indicator.set_hexpand(true);
        indicator.set_vexpand(true);
        indicator.set_halign(gtk4::Align::Fill);
        indicator.set_valign(gtk4::Align::Fill);
        indicator.set_content_width(240);
        indicator.add_css_class(INDICATOR_CLASS);
        indicator.set_draw_func(|_area, cr, width, height| {
            let w = f64::from(width.max(1));
            let h = f64::from(height.clamp(2, 40));
            cr.set_source_rgba(0.5, 0.5, 0.5, 0.46);
            cr.rectangle(0.0, 0.0, w, 1.0);
            cr.rectangle(0.0, h - 1.0, w, 1.0);
            let _ = cr.fill();
        });

        let overlay = gtk4::Overlay::new();
        overlay.set_hexpand(false);
        overlay.set_vexpand(true);
        overlay.set_width_request(96);
        overlay.set_child(Some(&map));
        overlay.add_overlay(&indicator);
        overlay.set_measure_overlay(&indicator, false);

        let root = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
        root.set_hexpand(true);
        root.set_vexpand(true);
        root.append(&scroller);
        root.append(&overlay);

        Some(Self {
            display,
            provider,
            root,
            view,
            overlay,
            map,
            indicator,
        })
    }
}

impl Drop for TransparentSliderOverlayFixture {
    fn drop(&mut self) {
        gtk4::style_context_remove_provider_for_display(&self.display, &self.provider);
    }
}

/// Probe A141. See module documentation.
#[must_use]
pub fn probe_a141() -> Observation {
    Recorder::run(AxiomId::new(141), |recorder| {
        let Some(fixture) = TransparentSliderOverlayFixture::new() else {
            return recorder.control(false, "control: a default GDK display is present");
        };

        let (_, overlay_nat_with_indicator, _, _) =
            fixture.overlay.measure(gtk4::Orientation::Horizontal, -1);
        fixture.overlay.remove_overlay(&fixture.indicator);
        let (_, overlay_nat_without_indicator, _, _) =
            fixture.overlay.measure(gtk4::Orientation::Horizontal, -1);
        fixture.overlay.add_overlay(&fixture.indicator);
        fixture
            .overlay
            .set_measure_overlay(&fixture.indicator, false);

        let window = fullscreen_window(&fixture.root);
        let log_capture = LogCapture::start();
        let _shown = Presented::checked_window(
            recorder,
            window.clone(),
            "control: overlay-wrapped transparent slider fixture presented",
        )?;
        settle(LAYOUT_SETTLE);
        settle(LAYOUT_SETTLE);

        let slider_widget = slider(&fixture.map);
        let slider_allocated = slider_widget
            .as_ref()
            .is_some_and(|widget| widget.width() > 0 && widget.height() > 0);
        if let Some(ref slider) = slider_widget {
            slider.set_state_flags(gtk4::StateFlags::PRELIGHT, false);
            fixture.overlay.queue_draw();
            settle(LAYOUT_SETTLE);
            slider.unset_state_flags(gtk4::StateFlags::PRELIGHT);
        }

        let pick_center = fixture
            .map
            .compute_bounds(&window)
            .and_then(|bounds| {
                let x = f64::from(bounds.x()) + f64::from(bounds.width()) / 2.0;
                let y = f64::from(bounds.y()) + f64::from(bounds.height()) / 2.0;
                window.pick(x, y, gtk4::PickFlags::DEFAULT)
            })
            .is_some_and(|picked| {
                picked == fixture.map.upcast_ref::<gtk4::Widget>().clone()
                    || picked.is_ancestor(&fixture.map)
            });

        let vadj = fixture.view.vadjustment();
        let scroll_before = vadj.as_ref().map_or(0.0, gtk4::Adjustment::value);
        let input = recorder.require(RemoteInput::start().ok(), "control: RemoteInput started")?;
        let (map_x, map_center_y) = recorder.require(
            centre_on_screen(&fixture.map),
            "control: map coordinates resolved on screen",
        )?;
        let drag_start_y = (map_center_y - 80.0).max(8.0);
        let drag_end_y = map_center_y + 80.0;

        recorder.control(
            slider_allocated && pick_center,
            "control: transparent slider is allocated and pointer picking reaches GtkSourceMap",
        )?;

        recorder.control(
            input.move_to(map_x, drag_start_y).is_ok()
                && input.button(BUTTON_PRIMARY, true).is_ok()
                && input.move_to(map_x, drag_end_y).is_ok()
                && input.button(BUTTON_PRIMARY, false).is_ok(),
            "control: pointer click and drag injected over overlay minimap",
        )?;
        settle(LAYOUT_SETTLE);
        let scroll_after_drag = vadj.as_ref().map_or(0.0, gtk4::Adjustment::value);

        let a103_warnings = log_capture
            .messages()
            .iter()
            .filter(|msg| msg.message.contains(SLIDER_WARNING))
            .count();

        recorder.measure("overlay_nat_with_indicator", overlay_nat_with_indicator);
        recorder.measure(
            "overlay_nat_without_indicator",
            overlay_nat_without_indicator,
        );
        recorder.measure("slider_allocated", slider_allocated);
        recorder.measure("pick_reaches_map", pick_center);
        recorder.measure("scroll_before", scroll_before);
        recorder.measure("scroll_after_drag", scroll_after_drag);
        recorder.measure("a103_warnings", a103_warnings);

        recorder.axiom(
            overlay_nat_with_indicator == overlay_nat_without_indicator,
            "A141: measure-overlay=false DrawingArea sibling keeps GtkOverlay horizontal measure unchanged",
        )?;

        recorder.axiom(
            a103_warnings == 0
                && scroll_after_drag > scroll_before + 100.0
                && slider(&fixture.map).is_some_and(|w| w.width() > 0 && w.height() > 0),
            "A141: transparent .minimap-view slider keeps allocation without A103 warnings and receives pointer scrubbing through can-target=false overlay",
        )
    })
}
