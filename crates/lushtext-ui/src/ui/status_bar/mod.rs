// SPDX-License-Identifier: GPL-3.0-or-later

//! Bottom status bar widget for the workspace toggle, feedback messages,
//! and compact metadata for the active document.

// GTK custom widgets split the public wrapper (`mod.rs`) from private subclass
// state (`imp.rs`) because the GObject type system constructs the implementation.
mod imp;

use std::time::Duration;

use crate::ui::accessibility::{self, AnnouncementLane};
use glib::Object;
use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk4::glib;
use gtk4::prelude::*;
use lushtext_services::coordination::notifications::{NotificationSeverity, StatusMessage};

pub use lushtext_services::coordination::notifications::NotificationSeverity as MessageKind;

/// Observable snapshot of the status-bar zoom indicator for `WFR-ZOOM` evidence.
#[cfg(feature = "test-utils")]
#[derive(Clone, Debug, Default, Eq, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "read-only workflow evidence DTO"
)]
pub struct ZoomIndicatorSnapshot {
    pub revealer_revealed: bool,
    pub container_visible: bool,
    pub button_sensitive: bool,
    pub button_can_focus: bool,
    pub button_accessible_hidden: bool,
    pub button_highlighted: bool,
    pub button_label: String,
}

/// Duration of the visible status-message acknowledgement pulse.
///
/// This mirrors the CSS animation length: shorter values can be missed when
/// users repeat an action quickly, while much longer values make routine
/// messages feel noisy instead of confirmatory.
const STATUS_MESSAGE_PULSE_DURATION: Duration = Duration::from_millis(420);

// `glib::wrapper!` exposes the Rust-facing widget type and records the GTK
// inheritance/interfaces that templates, CSS, accessibility, and layout use.
glib::wrapper! {
    /// Bottom status-bar widget for window feedback, the workspace toggle, and
    /// compact metadata for the active document.
    pub struct LushtextStatusBar(ObjectSubclass<imp::LushtextStatusBar>)
        @extends gtk4::Box, gtk4::Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget, gtk4::Orientable;
}

impl LushtextStatusBar {
    /// Create a status bar from its GTK composite template.
    #[must_use]
    pub fn new() -> Self {
        Object::builder().build()
    }

    /// Render the current status-bar notification view from the notification store.
    ///
    /// Silent: the notification workflow announces a status message when it is
    /// published and wins the lane (its Acknowledge stage), not every time an
    /// unrelated pass re-renders the lane.
    pub fn render_message(&self, message: Option<&StatusMessage>) {
        let label = &*self.imp().message_label;
        clear_message_classes(label);
        let Some(message) = message else {
            self.clear_message_area_pulse();
            label.set_label("");
            accessibility::set_description(label, "Current editor status and feedback");
            return;
        };

        label.add_css_class(match message.severity {
            NotificationSeverity::Info => "status-info",
            NotificationSeverity::Warning => "status-warning",
            NotificationSeverity::Error => "status-error",
        });
        label.set_label(&message.text);
        accessibility::set_description(label, &message.text);
    }

    /// Briefly flash the full status-message lane using the given severity.
    ///
    /// The visual state lives on `message_area_box`, not on the label, so short
    /// messages still acknowledge the whole horizontal area reserved for
    /// feedback between the sidebar toggle and document metadata controls.
    pub fn pulse_message_area(&self, severity: NotificationSeverity) {
        let imp = self.imp();
        let area = &*imp.message_area_box;
        clear_message_area_pulse_classes(area);

        area.add_css_class(match severity {
            NotificationSeverity::Info => "status-pulse-info",
            NotificationSeverity::Warning => "status-pulse-warning",
            NotificationSeverity::Error => "status-pulse-error",
        });

        let alt_class = if imp.pulse_alt.get() {
            "status-pulse-b"
        } else {
            "status-pulse-a"
        };
        imp.pulse_alt.set(!imp.pulse_alt.get());
        area.add_css_class(alt_class);

        // CSS animation timing is visual, but cleanup is widget state. The
        // superseding timer lets a later pulse keep its classes if an older
        // cleanup would fire after rapid repeated notifications.
        imp.pulse_cleanup_timer
            .arm(self, STATUS_MESSAGE_PULSE_DURATION, move |bar, _| {
                let imp = bar.imp();
                clear_message_area_pulse_classes(&imp.message_area_box);
            });
    }

    /// Remove any in-flight message-area pulse and invalidate pending cleanup.
    pub fn clear_message_area_pulse(&self) {
        let imp = self.imp();
        let _ = imp.pulse_cleanup_timer.invalidate();
        clear_message_area_pulse_classes(&imp.message_area_box);
    }

    /// Show or hide the "EditorConfig" indicator in the status bar.
    pub fn set_editorconfig_active(&self, active: bool) {
        self.imp().editorconfig_label.set_visible(active);
        self.imp().editorconfig_separator.set_visible(active);
    }

    /// Update the encoding control label for the active tab.
    pub fn set_encoding_label(&self, label: &str) {
        let button = &*self.imp().encoding_button;
        button.set_label(label);
        accessibility::set_labelled_description(
            button,
            "Choose text encoding",
            &format!("Current text encoding: {label}"),
        );
        accessibility::set_value_text(button, label);
    }

    /// Update the line-ending control label for the active tab.
    pub fn set_line_ending_label(&self, label: &str) {
        let button = &*self.imp().line_ending_button;
        button.set_label(label);
        accessibility::set_labelled_description(
            button,
            "Choose line endings",
            &format!("Current line endings: {label}"),
        );
        accessibility::set_value_text(button, label);
    }

    /// Show or hide the metadata section between the message area and the
    /// workspace toggle. Hidden when no tabs are open.
    pub fn set_metadata_visible(&self, visible: bool) {
        self.imp().metadata_box.set_visible(visible);
        accessibility::set_hidden(&*self.imp().metadata_box, !visible);
    }

    /// Return the clickable zoom-reset indicator button inside `metadata_box`.
    #[must_use]
    pub fn zoom_button(&self) -> gtk4::Button {
        self.imp().zoom_button.get()
    }

    /// Project the current `WFR-ZOOM` status-bar indicator phase onto the status bar.
    pub(crate) fn render_zoom_indicator(
        &self,
        phase: crate::ui::window::zoom::policy::StatusZoomPhase,
    ) {
        use crate::ui::window::zoom::policy::StatusZoomPhase;

        let imp = self.imp();
        let button = &*imp.zoom_button;
        match phase {
            StatusZoomPhase::Hidden => {
                button.set_sensitive(false);
                button.set_can_focus(false);
                button.set_focusable(false);
                button.remove_css_class("zoom-highlight");
                button.remove_css_class("zoom-lingering");
                accessibility::set_hidden(button, true);
                imp.zoom_revealer.set_reveal_child(false);
            }
            StatusZoomPhase::Visible { zoom, highlighted } => {
                let text = format!("{zoom}%");
                button.set_label(&text);
                accessibility::set_labelled_description(
                    button,
                    "Reset zoom",
                    &format!("Zoom level {text}. Activate to reset zoom to 100%"),
                );
                accessibility::set_value_text(button, &text);
                button.set_sensitive(true);
                button.set_can_focus(true);
                button.set_focusable(true);
                button.remove_css_class("zoom-lingering");
                if highlighted {
                    button.add_css_class("zoom-highlight");
                } else {
                    button.remove_css_class("zoom-highlight");
                }
                accessibility::set_hidden(button, false);
                imp.zoom_revealer.set_reveal_child(true);
            }
            StatusZoomPhase::LingeringAtDefault { highlighted } => {
                button.set_label("100%");
                accessibility::set_value_text(button, "100%");
                button.set_sensitive(false);
                button.set_can_focus(false);
                button.set_focusable(false);
                button.add_css_class("zoom-lingering");
                if highlighted {
                    button.add_css_class("zoom-highlight");
                } else {
                    button.remove_css_class("zoom-highlight");
                }
                accessibility::set_hidden(button, true);
                imp.zoom_revealer.set_reveal_child(true);
            }
        }
    }

    /// Read the status-bar zoom indicator state honestly through `try_get()`.
    #[cfg(feature = "test-utils")]
    #[must_use]
    pub(crate) fn zoom_indicator_snapshot(&self) -> ZoomIndicatorSnapshot {
        let imp = self.imp();
        let revealer_revealed = imp
            .zoom_revealer
            .try_get()
            .is_some_and(|revealer| revealer.reveals_child());
        let container_visible = imp
            .zoom_container
            .try_get()
            .is_some_and(|container| container.is_visible());
        let (
            button_sensitive,
            button_can_focus,
            button_accessible_hidden,
            button_highlighted,
            button_label,
        ) = imp.zoom_button.try_get().map_or(
            (false, false, true, false, String::new()),
            |button| {
                (
                    button.is_sensitive(),
                    button.can_focus(),
                    gtk4::test_accessible_has_state(&button, gtk4::AccessibleState::Hidden),
                    button.has_css_class("zoom-highlight"),
                    button
                        .label()
                        .map_or_else(String::new, |label| label.to_string()),
                )
            },
        );
        ZoomIndicatorSnapshot {
            revealer_revealed,
            container_visible,
            button_sensitive,
            button_can_focus,
            button_accessible_hidden,
            button_highlighted,
            button_label,
        }
    }

    /// Mirror the workspace-sidebar state into the visible toggle button.
    pub fn set_workspace_sidebar_toggle_pressed(&self, pressed: bool) {
        let button = &*self.imp().sidebar_toggle_button;
        if button.is_active() != pressed {
            button.set_active(pressed);
        }
        accessibility::set_pressed(button, pressed);
    }

    /// Announce a just-published status message that won the lane.
    ///
    /// Only warnings and errors carry user-actionable weight; info stays
    /// visual. Returns whether an announcement was emitted, so the workflow can
    /// count it.
    pub(crate) fn announce_visible_status(&self, message: &StatusMessage) -> bool {
        let Some(lane) = status_announcement_lane(message.severity) else {
            return false;
        };

        let key = format!(
            "status:{}:{}",
            status_announcement_key(message.severity),
            message.text
        );
        self.imp()
            .status_announcement_throttler
            .announce_if_allowed(&*self.imp().message_label, lane, &key, &message.text)
    }

    /// Announce an informational workflow event through the status-bar speech target.
    ///
    /// Routine info messages stay visually quiet by default. Callers use this
    /// explicit path for user-initiated completions and long-running workflow
    /// milestones that should be spoken without making every info status noisy.
    /// Returns whether the announcement was accepted by the throttling policy.
    #[must_use]
    pub fn announce_workflow_update(
        &self,
        lane: AnnouncementLane,
        key: &str,
        message: &str,
    ) -> bool {
        let key = format!("workflow:{key}");
        self.imp()
            .status_announcement_throttler
            .announce_if_allowed(&*self.imp().message_label, lane, &key, message)
    }
}

impl Default for LushtextStatusBar {
    fn default() -> Self {
        Self::new()
    }
}

fn clear_message_classes(label: &gtk4::Label) {
    label.remove_css_class("status-info");
    label.remove_css_class("status-warning");
    label.remove_css_class("status-error");
}

fn status_announcement_lane(severity: NotificationSeverity) -> Option<AnnouncementLane> {
    match severity {
        NotificationSeverity::Info => None,
        NotificationSeverity::Warning => Some(AnnouncementLane::StatusUpdate),
        NotificationSeverity::Error => Some(AnnouncementLane::Alert),
    }
}

fn status_announcement_key(severity: NotificationSeverity) -> &'static str {
    match severity {
        NotificationSeverity::Info => "info",
        NotificationSeverity::Warning => "warning",
        NotificationSeverity::Error => "error",
    }
}

/// Remove both severity and alternating animation classes before a pulse resets.
fn clear_message_area_pulse_classes(area: &gtk4::Box) {
    area.remove_css_class("status-pulse-info");
    area.remove_css_class("status-pulse-warning");
    area.remove_css_class("status-pulse-error");
    area.remove_css_class("status-pulse-a");
    area.remove_css_class("status-pulse-b");
}
