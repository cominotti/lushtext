// SPDX-License-Identifier: GPL-3.0-or-later

//! **Called presentation surface** of `WFR-ZOOM` — not a role.
//!
//! Projects global zoom state onto three widget surfaces without owning any
//! decision logic, timer, or generation state:
//! - the hamburger menu `[−] [100%] [+]` row in `primary_menu_button`;
//! - the status-bar `zoom_revealer` / `zoom_button` indicator;
//! - the Focus Mode bottom-right `focus_mode_zoom_revealer` / `focus_mode_zoom_label` pill.

use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk4::prelude::*;

use super::super::LushtextWindow;
use super::policy::{
    FocusModePillState, StatusZoomPhase, ZOOM_DEFAULT, ZOOM_MAX, ZOOM_MIN, ZOOM_STEP,
};
use crate::config::keys;
use crate::ui::accessibility;
use crate::ui::settings_writes;

/// Widget handles for the primary hamburger menu's `[−] [100%] [+]` zoom row.
#[derive(Clone, Debug)]
pub(super) struct ZoomMenuControls {
    zoom_out_btn: gtk4::Button,
    zoom_label_btn: gtk4::Button,
    zoom_in_btn: gtk4::Button,
}

impl ZoomMenuControls {
    /// Synchronize the menu's percentage label and `[−]` / `[+]` sensitivity.
    pub(super) fn sync(&self, zoom: u32) {
        self.zoom_label_btn.set_label(&format!("{zoom}%"));
        self.zoom_in_btn.set_sensitive(zoom < ZOOM_MAX);
        self.zoom_out_btn.set_sensitive(zoom > ZOOM_MIN);
    }

    #[cfg(feature = "test-utils")]
    pub(super) fn snapshot(&self) -> (String, bool, bool) {
        (
            self.zoom_label_btn
                .label()
                .map_or_else(String::new, |label| label.to_string()),
            self.zoom_in_btn.is_sensitive(),
            self.zoom_out_btn.is_sensitive(),
        )
    }
}

/// Build `[−] [100%] [+]`, mount it into `primary_menu_button`'s popover, and
/// wire status-bar indicator click-to-reset + active-surface focus return.
pub(super) fn build_and_mount_controls(window: &LushtextWindow) -> ZoomMenuControls {
    let settings = &window.imp().settings;

    let container = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    container.add_css_class("zoom-controls");
    container.set_hexpand(true);
    container.set_halign(gtk4::Align::Center);

    let zoom_out_btn = gtk4::Button::builder()
        .icon_name("zoom-out-symbolic")
        .tooltip_text("Zoom Out")
        .build();
    zoom_out_btn.add_css_class("circular");
    zoom_out_btn.add_css_class("flat");

    let zoom_label_btn = gtk4::Button::builder()
        .tooltip_text("Reset Zoom")
        .hexpand(true)
        .build();
    zoom_label_btn.add_css_class("flat");
    zoom_label_btn.add_css_class("pill");

    let zoom_in_btn = gtk4::Button::builder()
        .icon_name("zoom-in-symbolic")
        .tooltip_text("Zoom In")
        .build();
    zoom_in_btn.add_css_class("circular");
    zoom_in_btn.add_css_class("flat");

    container.append(&zoom_out_btn);
    container.append(&zoom_label_btn);
    container.append(&zoom_in_btn);

    let controls = ZoomMenuControls {
        zoom_out_btn: zoom_out_btn.clone(),
        zoom_label_btn: zoom_label_btn.clone(),
        zoom_in_btn: zoom_in_btn.clone(),
    };
    let initial = settings.uint(keys::ZOOM_LEVEL).clamp(ZOOM_MIN, ZOOM_MAX);
    controls.sync(initial);

    {
        let s = settings.clone();
        zoom_in_btn.connect_clicked(move |_| {
            let current = s.uint(keys::ZOOM_LEVEL).clamp(ZOOM_MIN, ZOOM_MAX);
            if current < ZOOM_MAX {
                settings_writes::set_uint(keys::ZOOM_LEVEL, (current + ZOOM_STEP).min(ZOOM_MAX));
            }
        });
    }
    {
        let s = settings.clone();
        zoom_out_btn.connect_clicked(move |_| {
            let current = s.uint(keys::ZOOM_LEVEL).clamp(ZOOM_MIN, ZOOM_MAX);
            if current > ZOOM_MIN {
                settings_writes::set_uint(keys::ZOOM_LEVEL, (current - ZOOM_STEP).max(ZOOM_MIN));
            }
        });
    }
    zoom_label_btn.connect_clicked(|_| {
        settings_writes::set_uint(keys::ZOOM_LEVEL, ZOOM_DEFAULT);
    });

    // Clicking the status-bar indicator resets zoom to 100% and returns focus
    // to the active document surface (source editor or preview-only Markdown).
    let window_weak = window.downgrade();
    window
        .imp()
        .status_bar
        .zoom_button()
        .connect_clicked(move |_| {
            if let Some(window) = window_weak.upgrade() {
                window.reset_zoom_from_indicator();
            }
        });

    let menu_button = &window.imp().primary_menu_button;
    let Some(popover) = menu_button.popover() else {
        tracing::error!("setup_zoom_controls: primary_menu_button has no popover");
        return controls;
    };
    let Ok(popover_menu) = popover.downcast::<gtk4::PopoverMenu>() else {
        tracing::error!("setup_zoom_controls: popover is not a PopoverMenu");
        return controls;
    };
    if !popover_menu.add_child(&container, "zoom") {
        tracing::error!(
            "setup_zoom_controls: failed to add zoom widget \
             (missing 'zoom' custom slot in menu XML?)"
        );
    }
    controls
}

/// Project `phase` onto the window's status bar indicator.
pub(super) fn project_status_indicator(window: &LushtextWindow, phase: StatusZoomPhase) {
    if let Some(bar) = window.imp().status_bar.try_get() {
        bar.render_zoom_indicator(phase);
    }
}

/// Project `pill` onto the bottom-right Focus Mode overlay pill.
pub(super) fn project_focus_mode_pill(window: &LushtextWindow, pill: FocusModePillState) {
    let imp = window.imp();
    if let Some(label) = imp.focus_mode_zoom_label.try_get() {
        if pill.revealed {
            label.set_label(&format!("{}%", pill.zoom));
        }
        accessibility::set_hidden(&label, !pill.revealed);
    }
    if let Some(revealer) = imp.focus_mode_zoom_revealer.try_get() {
        revealer.set_reveal_child(pill.revealed);
    }
}
