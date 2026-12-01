// SPDX-License-Identifier: GPL-3.0-or-later

//! Private implementation for the Markdown preview widget.
//!
//! Contains a read-only `GtkTextView` inside a `GtkScrolledWindow` for rendered
//! Markdown output, and an `AdwStatusPage` placeholder for non-Markdown files.
//! TextTags are created in `constructed()` and updated on dark/light mode changes
//! via `StyleManager::connect_dark_notify()`. Tables and local image blocks are
//! embedded as anchored child widgets so the preview can stay GTK-native
//! without replacing the surrounding text-buffer renderer.

use gtk_lush_signals::SignalBag;
use gtk4::subclass::prelude::*;
use gtk4::{self, CompositeTemplate, glib};
use libadwaita::prelude::*;
use std::cell::RefCell;

use super::projection_execution::create_or_update_tags;
use super::seams::{
    PreviewImageRuntime, PreviewLayoutState, PreviewPlanningRuntime, PreviewRetirementRuntime,
};
use crate::ui::accessibility;

/// Private template implementation for the Markdown preview widget.
///
/// Owns the preview text view, placeholder, and consolidated render-time state so
/// rerenders can clean up embedded GTK children deterministically.
#[derive(CompositeTemplate, Default)]
#[template(resource = "/dev/cominotti/lushtext/ui/markdown-preview.ui")]
pub struct LushtextMarkdownPreview {
    /// Read-only text surface receiving rendered Markdown tags and anchors.
    #[template_child]
    pub text_view: TemplateChild<gtk4::TextView>,
    /// Scroller that provides preview viewport geometry.
    #[template_child]
    pub scrolled_window: TemplateChild<gtk4::ScrolledWindow>,
    /// Placeholder shown for non-Markdown files or empty preview states.
    #[template_child]
    pub placeholder: TemplateChild<libadwaita::StatusPage>,

    /// Global theme/settings handlers that must disconnect when the preview is disposed.
    pub global_signals: SignalBag,
    /// Layout, embedded widgets, clickable links, opacity, and deferred code-block width repairs.
    pub(super) layout_ui: RefCell<PreviewLayoutState>,
    /// Source-snapshot capture, render generation state machine, and planner worker coordination.
    pub(super) planning: RefCell<PreviewPlanningRuntime>,
    /// Bounded retirement and deferred-work backpressure for detached render generations.
    pub(super) retirement_state: RefCell<PreviewRetirementRuntime>,
    /// Compact local-image descriptor queue, active decoder slot, and admission budget.
    pub(super) images: RefCell<PreviewImageRuntime>,
    /// Shared atomic telemetry and stale-generation mirror across GTK and background threads.
    pub(super) telemetry: std::sync::Arc<super::seams::PreviewTelemetry>,
}

#[glib::object_subclass]
// Register the preview as a GtkBox subclass so anchored child widgets and
// deferred layout repairs stay owned by one template-backed widget instance.
impl ObjectSubclass for LushtextMarkdownPreview {
    const NAME: &str = "LushtextMarkdownPreview";
    type Type = super::LushtextMarkdownPreview;
    type ParentType = gtk4::Box;

    fn class_init(klass: &mut Self::Class) {
        klass.bind_template();
    }

    fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
        obj.init_template();
    }
}

impl ObjectImpl for LushtextMarkdownPreview {
    fn constructed(&self) {
        self.parent_constructed();

        // Create the initial tag table based on current theme.
        let is_dark = libadwaita::StyleManager::default().is_dark();
        create_or_update_tags(&self.text_view.buffer(), is_dark);
        self.apply_accessibility_metadata();
        crate::ui::font_zoom::follow_preview_zoom(&*self.text_view);
        crate::ui::window::install_surface_zoom_gestures(&self.scrolled_window);
        self.obj().setup_link_interaction();
        self.layout_ui.borrow_mut().background_opacity = crate::ui::settings_writes::shared()
            .double(crate::config::keys::TAB_CONTENT_OPACITY)
            .clamp(0.0, 1.0);

        crate::ui::settings_writes::connect_changed_for(
            &*self.obj(),
            crate::config::keys::ZOOM_LEVEL,
            |preview, _| {
                preview.queue_code_block_width_refresh();
            },
        );

        crate::ui::settings_writes::connect_changed_for(
            &*self.obj(),
            crate::config::keys::TAB_CONTENT_OPACITY,
            |preview, s| {
                preview.imp().layout_ui.borrow_mut().background_opacity = s
                    .double(crate::config::keys::TAB_CONTENT_OPACITY)
                    .clamp(0.0, 1.0);
            },
        );

        // Re-create tags when the dark/light mode changes so colors stay correct.
        let obj_weak = self.obj().downgrade();
        let style_manager = libadwaita::StyleManager::default();
        let handler_id = style_manager.connect_dark_notify(move |sm| {
            if let Some(obj) = obj_weak.upgrade() {
                create_or_update_tags(&obj.imp().text_view.buffer(), sm.is_dark());
            }
        });
        self.global_signals.track(&style_manager, handler_id);

        // Code blocks are embedded as child-anchor widgets, so they need to
        // follow the final text-view column width rather than the outer box.
        // The width itself is observed through the text view's horizontal
        // adjustment, whose page size GTK sets from the text view's allocated
        // width: this `GtkBox` subclass is allocated by its `GtkBoxLayout`,
        // which calls no `size_allocate` override, and `GtkWidget` has no
        // `width` property to notify (`widget-wiring.md`, "Size-Dependent
        // Constraints"). The adjustment changes inside the text view's
        // allocation, so the repair runs from the deferred passes only.
        let obj_weak = self.obj().downgrade();
        let width_observer = gtk_lush_viewport::ViewportObserver::for_scrollable(
            &*self.text_view,
            move |change| {
                if change.axis() == gtk_lush_viewport::ViewportAxis::Horizontal
                    && let Some(obj) = obj_weak.upgrade()
                {
                    obj.queue_code_block_width_refresh_after_allocation();
                }
            },
            |_| {},
        );
        debug_assert!(
            width_observer.is_some(),
            "the template's scrolled window gives the preview text view its adjustments"
        );
        self.layout_ui
            .borrow_mut()
            .code_block_refresh
            .width_observer = width_observer;
        for property_name in ["left-margin", "right-margin"] {
            let obj_weak = self.obj().downgrade();
            self.text_view
                .connect_notify_local(Some(property_name), move |_, _| {
                    if let Some(obj) = obj_weak.upgrade()
                        && !obj
                            .imp()
                            .layout_ui
                            .borrow()
                            .focus_mode_column
                            .applying_margins
                    {
                        obj.queue_code_block_width_refresh();
                    }
                });
        }

        let obj_weak = self.obj().downgrade();
        self.obj().connect_map(move |_| {
            if let Some(obj) = obj_weak.upgrade() {
                obj.queue_code_block_width_refresh();
            }
        });
    }

    fn dispose(&self) {
        if let Some(cancel) = self.planning.borrow_mut().planning_cancel_token.take() {
            cancel.store(true, std::sync::atomic::Ordering::Release);
        }
        self.obj().cancel_queued_image_work();
        let (queued_plan, snapshot, generation) = {
            let mut planning = self.planning.borrow_mut();
            let queued_plan = planning.queued_plan.take();
            let snapshot = planning.source_snapshot.take();
            let generation = planning.render_session.cancel();
            (queued_plan, snapshot, generation)
        };
        if let Some(retired) = queued_plan {
            self.obj().retire_guarded_markdown(retired);
        }
        let deferred = self.retirement_state.borrow_mut().deferred_work.take();
        if let Some(retired) = deferred {
            self.obj().retire_markdown_work(retired);
        }
        self.telemetry.render_generation.store(generation);
        if let Some(snapshot) = snapshot {
            snapshot.dispose();
        }
        self.global_signals.clear();
        let (idle_source, timeout_source) = {
            let mut layout = self.layout_ui.borrow_mut();
            let refresh = &mut layout.code_block_refresh;
            refresh.width_observer.take();
            refresh.completion_callbacks.clear();
            (refresh.timers.idle.take(), refresh.timers.timeout.take())
        };
        if let Some(source_id) = idle_source {
            source_id.remove();
        }
        if let Some(source_id) = timeout_source {
            source_id.remove();
        }
    }
}

impl WidgetImpl for LushtextMarkdownPreview {}
impl BoxImpl for LushtextMarkdownPreview {}

impl LushtextMarkdownPreview {
    /// Mark the preview as a read-only document surface before any content is rendered.
    fn apply_accessibility_metadata(&self) {
        accessibility::set_role(&*self.obj(), gtk4::AccessibleRole::Document);
        accessibility::set_labelled_description(
            &*self.obj(),
            "Markdown preview",
            "Read-only rendered Markdown document preview",
        );
        accessibility::set_role(&*self.scrolled_window, gtk4::AccessibleRole::Region);
        accessibility::set_labelled_description(
            &*self.scrolled_window,
            "Markdown preview scroll area",
            "Scrollable read-only rendered Markdown content",
        );
        // GtkTextView already owns GTK_ACCESSIBLE_ROLE_TEXT_BOX; keep the
        // projection to state and names so GTK does not emit duplicate-role criticals.
        accessibility::set_labelled_description(
            &*self.text_view,
            "Rendered Markdown content",
            "Read-only rendered Markdown text",
        );
        accessibility::set_read_only(&*self.text_view, true);
        accessibility::set_multi_line(&*self.text_view, true);
        accessibility::set_role(&*self.placeholder, gtk4::AccessibleRole::Status);
        accessibility::set_labelled_description(
            &*self.placeholder,
            "Markdown preview placeholder",
            "Open a Markdown file to see a rendered preview",
        );
        accessibility::set_hidden(&*self.placeholder, true);
    }
}
