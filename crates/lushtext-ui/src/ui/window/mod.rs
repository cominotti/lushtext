// SPDX-License-Identifier: GPL-3.0-or-later

//! Main application window.
//!
//! The window is the top-level driving adapter for the application shell. Its
//! public API stays here, while each workflow lives in its own module or role
//! home: document lifecycle, action wiring, notifications, the command palette's
//! window side (`palette_shell`), editor-memory eviction, adaptive shell geometry
//! (`geometry/`), the tab strip (`tab_strip/`), Focus Mode (`focus_mode/`),
//! transient-surface dismissal (`transient_dismissal/`), and the recent-documents
//! journal.
//!
//! **`setup_theme_selector` below is deliberately not a workflow.** It is a
//! `gio::Settings` -> `libadwaita::StyleManager` projection installed once plus a
//! dark-notify handler, and it is recorded in the matrix's
//! no-coordination-tier list: it reads no paned position, no allocation, no
//! breakpoint condition, and no width key, and nothing in the geometry sequence
//! calls it. Do not read its position here as membership in the shell geometry
//! workflow.

mod actions;
mod attention_refresh;
mod composition;
mod construction;
mod dialogs;
mod documents;
mod drafts;
mod editor_focus;
mod editor_memory_eviction;
mod encoding;
pub(crate) mod focus_mode;
mod geometry;
// gtk-rs keeps the private GObject subclass implementation in `imp.rs`; this
// public module exposes the safe wrapper and workflow methods callers use.
mod imp;
pub(crate) mod local_history;
mod notes;
pub(crate) mod notifications;
mod palette_shell;
mod preview;
mod print;
mod recent_documents_journal;
mod recent_open;
mod replace_in_editor;
mod search;
mod search_progress_execution;
mod session_restore;
mod set_aside_review;
mod startup_data;
mod tab_overflow;
mod tab_strip;
mod transient_dismissal;
mod workspace_scope;
pub(crate) mod zoom;

use crate::config::keys;
use glib::Object;
use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk4::gio;
use gtk4::prelude::*;

pub use attention_refresh::{AttentionSurfaces, ModalSurfaceGuard};
pub use composition::evidence::CompositionEvidence;
pub use composition::policy::{CompositionStage, StageSet};
pub(crate) use composition::{
    PendingWindowRequest, StagedSurface, conceal_revealed_child_while_hidden,
    drop_pending_window_request, request_window,
};
#[cfg(feature = "test-utils")]
pub use composition::{set_composition_collapsed_for_test, set_composition_hold_before_for_test};
pub use drafts::DraftFlushError;
pub use set_aside_review::SetAsideReviewState;

#[cfg(feature = "test-utils")]
pub use dialogs::set_close_safety_completion_delay_for_test;
#[cfg(feature = "test-utils")]
pub use documents::set_canonical_refresh_delay_for_test;
#[cfg(feature = "test-utils")]
pub use drafts::{
    DraftMutationFailurePlan, fail_next_draft_mutations_for_test,
    set_automatic_draft_limit_for_test, set_draft_manifest_completion_delay_for_test,
    set_draft_mutation_delays_for_test, set_draft_restore_delay_for_test,
    set_first_dirty_autosave_delay_for_test, set_lazy_draft_read_delay_for_test,
    set_next_draft_body_disposal_probe_for_test, set_orphan_cleanup_delays_for_test,
};
#[cfg(feature = "test-utils")]
pub use encoding::set_lossy_encoding_analysis_delay_for_test;
pub use focus_mode::FOCUS_MODE_AFFORDANCE_REVEAL_BUDGET;
// The inline-alert throttling key is production pure policy that the info bar (a
// called presentation surface) and a widget test both read. Re-exported here so
// the module itself stays crate-internal, matching the `print` pattern rather
// than publishing the whole workflow.
pub use notifications::policy::inline_alert_announcement_key;
// The draft-candidate predicate is pure policy the tab/close regression test
// evaluates directly, rather than asserting a proxy for the autosave contract.
pub use drafts::policy::{DraftCandidateFacts, draft_candidate_is_eligible};
pub use local_history::{
    LocalHistoryPreviewInstallEvidence, local_history_preview_install_evidence,
};
// The four evidence surfaces are re-exported together, behind one gate, so the
// role has one visibility rule instead of three. Widget tests are their only
// out-of-crate readers and they build with `test-utils`; field access through the
// accessor needs no import, so nothing on the production path depends on these
// names being reachable from outside the crate.
#[cfg(feature = "test-utils")]
pub use drafts::evidence::DraftEvidence;
#[cfg(feature = "test-utils")]
pub use editor_memory_eviction::evidence::{
    EditorMemoryEvictionEvidence, editor_memory_eviction_evidence,
};
#[cfg(feature = "test-utils")]
pub use focus_mode::evidence::{FocusModeEvidence, focus_mode_evidence};
#[cfg(feature = "test-utils")]
pub use focus_mode::policy::{FocusModeEntry, FocusModeRestore};
#[cfg(feature = "test-utils")]
pub use geometry::evidence::{
    ShellGeometryEvidence, WindowConstructionEvidence, shell_geometry_evidence,
};
pub use tab_overflow::SelectedTabVisibility;
pub use tab_overflow::all_tabs_popover::LushtextAllTabsPopover;
#[cfg(feature = "test-utils")]
pub use tab_overflow::evidence::{TabOverflowEvidence, tab_overflow_evidence};
#[cfg(feature = "test-utils")]
pub use tab_overflow::find_tab_scroller;
#[cfg(feature = "test-utils")]
pub use tab_overflow::policy::StripScrollExtent;
pub use tab_overflow::policy::{AllTabsCandidate, rank_all_tabs};
#[cfg(feature = "test-utils")]
pub use tab_overflow::test_policy::{TabOverflowTestTiming, set_tab_overflow_test_timing};

#[cfg(feature = "test-utils")]
pub use local_history::LocalHistoryEvidence;
#[cfg(feature = "test-utils")]
pub use local_history::{
    set_local_history_baseline_delay_for_test, set_local_history_baseline_failures_for_test,
    set_local_history_preview_install_delay_for_test,
    set_local_history_preview_read_delay_for_test,
};
#[cfg(feature = "test-utils")]
pub use notes::{
    NotesBrowserRuntimeSnapshot, NotesEvidence, OpenEditorNoteCaptureEvidence,
    OpenEditorSnapshotEvidence, set_bookmark_excerpt_preview_delay_for_test,
    set_note_source_delay_for_test, set_notes_browser_budgets_for_test,
    set_notes_browser_query_delay_for_test,
};
#[cfg(feature = "test-utils")]
pub use notifications::evidence::{
    InlineAlertAnnouncementCounts, NotificationEvidence, notification_evidence,
};
#[cfg(feature = "test-utils")]
pub use print::{
    PrintDocumentFacts, PrintEvidence, policy::PrintOutcome, print_evidence,
    with_print_runner_for_test,
};
#[cfg(feature = "test-utils")]
pub use search::set_replace_reload_facts_delay_for_test;
#[cfg(feature = "test-utils")]
pub use session_restore::evidence::SessionRestoreEvidence;
#[cfg(feature = "test-utils")]
pub use tab_strip::evidence::{TabStripEvidence, tab_strip_evidence};
#[cfg(feature = "test-utils")]
pub use tab_strip::policy::TabLayoutEntry;
#[cfg(feature = "test-utils")]
pub use transient_dismissal::evidence::{TransientDismissalEvidence, transient_dismissal_evidence};
#[cfg(feature = "test-utils")]
pub use transient_dismissal::policy::{
    EscapeOutcome, TransientDismissal, TransientSurfaceSnapshot,
};
#[cfg(feature = "test-utils")]
pub use zoom::evidence::{ZoomEvidence, zoom_evidence};
pub(crate) use zoom::install_surface_zoom_gestures;
#[cfg(feature = "test-utils")]
pub use zoom::policy::{FocusModePillState, ScrollUnit, StatusZoomPhase};
#[cfg(feature = "test-utils")]
pub use zoom::test_policy::{ZoomScrollInputOverride, ZoomTestTiming, set_zoom_test_timing};

pub use preview::{PreviewPresentation, PreviewSurface};

/// Disposal lifecycle of a [`LushtextWindow`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WindowShellLifecycle {
    #[default]
    Active,
    Disposing,
}

/// Consolidated scalar shell flags, projection batch depth, and last synced width.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowShellFlags {
    pub transient_child_escape_handled: bool,
    pub user_input_since_map: bool,
    pub opened_document_handoff_pending: bool,
    pub tab_projection_refresh_defer_depth: u32,
    pub lifecycle: WindowShellLifecycle,
    pub split_width_synced_for_width: lushtext_model::values::Sp,
    #[cfg(feature = "responsiveness-probes")]
    pub layout_probe_spans: u32,
}

impl WindowShellFlags {
    /// True once `dispose()` has begun on this window.
    #[must_use]
    pub const fn is_disposing(self) -> bool {
        matches!(self.lifecycle, WindowShellLifecycle::Disposing)
    }
}

/// Consolidated non-template shell collections, browser/note captures, and workspace scope.
#[derive(Default)]
pub struct WindowShellRuntime {
    pub construction: lushtext_model::budgets::construction_spans::WindowConstructionSpans,
    pub open_paths: std::collections::HashSet<std::path::PathBuf>,
    pub(in crate::ui::window) active_notes_browser: Option<notes::ActiveNotesBrowser>,
    pub(crate) notes_row_retirements: Vec<crate::ui::list_retirement::RowRetirement>,
    pub note_save_snapshots: Vec<crate::ui::buffer_snapshot::BufferSnapshotHandle>,
    pub notification_sweep_source_id: Option<gtk4::glib::SourceId>,
    pub workspace_scope: lushtext_model::workspace::WorkspaceScope,
}

/// RAII guard for a coalesced tab-model projection refresh batch.
pub struct TabProjectionBatchGuard {
    window: gtk4::glib::WeakRef<LushtextWindow>,
    publish: bool,
}

impl TabProjectionBatchGuard {
    #[must_use]
    pub fn new(window: &LushtextWindow) -> Self {
        window.begin_tab_projection_refresh_batch();
        Self {
            window: gtk4::prelude::ObjectExt::downgrade(window),
            publish: true,
        }
    }

    pub fn cancel(mut self) {
        self.publish = false;
    }
}

impl Drop for TabProjectionBatchGuard {
    fn drop(&mut self) {
        if let Some(window) = self.window.upgrade() {
            window.release_tab_projection_refresh_batch(self.publish);
        }
    }
}

/// Map a GSettings `color-scheme` string to its `libadwaita::ColorScheme` variant.
/// Unknown values fall back to `Default` (follow system).
#[must_use]
pub fn parse_color_scheme(value: &str) -> libadwaita::ColorScheme {
    match value {
        "force-light" => libadwaita::ColorScheme::ForceLight,
        "force-dark" => libadwaita::ColorScheme::ForceDark,
        _ => libadwaita::ColorScheme::Default,
    }
}

// glib::wrapper! generates the public wrapper type for this widget.
// @extends declares the GTK class hierarchy; @implements lists interfaces.
glib::wrapper! {
    /// Top-level Libadwaita application window for one LushText shell.
    ///
    /// This GObject wrapper owns the GTK widget hierarchy and delegates document,
    /// workspace, command-palette, transient-surface, and persistence workflows
    /// to sibling window modules. Like all GTK widgets, it is main-thread only.
    pub struct LushtextWindow(ObjectSubclass<imp::LushtextWindow>)
        @extends libadwaita::ApplicationWindow, gtk4::ApplicationWindow, gtk4::Window, gtk4::Widget,
        @implements gio::ActionMap, gio::ActionGroup, gtk4::Accessible, gtk4::Buildable,
                    gtk4::ConstraintTarget, gtk4::Native, gtk4::Root, gtk4::ShortcutManager;
}

impl LushtextWindow {
    /// Construct a fully wired application window for the given application.
    ///
    /// This runs on the GTK main thread, builds the composite template, installs
    /// window actions and surface dismissal, and starts notification rendering.
    /// Callers receive a ready-to-present shell; this constructor performs no
    /// disk writes. It is stage C of window composition (`composition/`): the
    /// staged content stays invisible until the window is presented and its
    /// frames reveal it, or an operation forces it (`ensure_composed`).
    #[must_use]
    pub fn new(app: &libadwaita::Application) -> Self {
        Self::new_composed(app, false, crate::ui::construction_spans::now_us())
    }

    /// Stage C for a window request: `warmed` is whether the request ran
    /// stage W, and `origin_us` when the request (or this construction) began.
    pub(in crate::ui::window) fn new_composed(
        app: &libadwaita::Application,
        warmed: bool,
        origin_us: lushtext_model::values::MonotonicMicros,
    ) -> Self {
        let started_us = crate::ui::construction_spans::now_us();
        let window: Self = Object::builder().property("application", app).build();
        window.begin_construction_record(started_us);
        window.begin_composition(
            warmed,
            lushtext_model::values::MonotonicMicros::new(origin_us.get().min(started_us.get())),
        );
        let mut stages = construction::ConstructionStages::new(&window);
        stages.run("join_draft_journal", || {
            window.join_process_draft_journal(app);
        });
        stages.run("actions", || window.setup_actions());
        stages.run("tab_management", || window.setup_tab_management());
        stages.run("fullscreen", || window.setup_fullscreen());
        stages.run("focus_mode", || window.setup_focus_mode());
        stages.run("transient_dismissal", || {
            window.setup_transient_surface_dismissal();
        });
        stages.run("opened_document_focus", || {
            window.setup_opened_document_focus();
        });
        stages.run("theme_selector", || window.setup_theme_selector());
        stages.run("preview_actions", || {
            preview::setup_preview_actions(&window);
        });
        stages.run("print_action", || print::setup_print_action(&window));
        stages.run("zoom", || {
            window.setup_zoom_actions();
            window.setup_zoom_controls();
        });
        stages.run("search_panel", || search::setup_search_panel(&window));
        stages.run("notification_sweep", || {
            window.start_notification_sweep_timer();
        });
        stages.run("shortcuts", || window.setup_shortcuts());
        stages.run("recent_documents", || window.load_recent_documents_async());
        stages.run("initial_projection", || {
            window.update_content_stack();
            window.refresh_status_bar();
            window.render_notifications();
        });
        stages.run("startup_data_flow", || window.begin_startup_data_flow());
        window
    }

    /// Return the compact secondary-surface owner as a stable automation label.
    #[must_use]
    pub(crate) fn compact_surface_label(&self) -> Option<&'static str> {
        match self.imp().secondary_surfaces.compact_surface.get() {
            Some(imp::SecondarySurface::Workspace) => Some("workspace"),
            Some(imp::SecondarySurface::DocumentProperties) => Some("document-properties"),
            None => None,
        }
    }

    /// Create the theme selector widget (follow-system/light/dark circles)
    /// matching GNOME Text Editor's visual pattern, and insert it into
    /// the hamburger menu's popover as a custom child.
    fn setup_theme_selector(&self) {
        let settings = &self.imp().settings;
        let style_manager = libadwaita::StyleManager::default();

        // Container with the CSS class that targets the custom styling.
        let container = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
        container.add_css_class("theme-selector");
        container.set_hexpand(true);
        container.set_halign(gtk4::Align::Center);

        // GtkCheckButton radio group — CSS hides the radio indicator
        // and styles each button as a 44px colored circle.
        let follow_btn = gtk4::CheckButton::builder()
            .tooltip_text("Follow System Style")
            .halign(gtk4::Align::Center)
            .hexpand(true)
            .focus_on_click(false)
            .build();
        follow_btn.add_css_class("follow");

        let light_btn = gtk4::CheckButton::builder()
            .tooltip_text("Light Style")
            .halign(gtk4::Align::Center)
            .hexpand(true)
            .focus_on_click(false)
            .group(&follow_btn)
            .build();
        light_btn.add_css_class("light");

        let dark_btn = gtk4::CheckButton::builder()
            .tooltip_text("Dark Style")
            .halign(gtk4::Align::Center)
            .hexpand(true)
            .focus_on_click(false)
            .group(&follow_btn)
            .build();
        dark_btn.add_css_class("dark");

        container.append(&follow_btn);
        container.append(&light_btn);
        container.append(&dark_btn);

        let scheme = settings.string(keys::COLOR_SCHEME);
        match parse_color_scheme(scheme.as_str()) {
            libadwaita::ColorScheme::ForceLight => light_btn.set_active(true),
            libadwaita::ColorScheme::ForceDark => dark_btn.set_active(true),
            _ => follow_btn.set_active(true),
        }

        {
            let sm = style_manager.clone();
            // GTK signals are observer callbacks; every radio toggle emits, so
            // persist only when this button becomes active.
            light_btn.connect_toggled(move |btn| {
                if btn.is_active() {
                    sm.set_color_scheme(libadwaita::ColorScheme::ForceLight);
                    crate::ui::settings_writes::set_string(keys::COLOR_SCHEME, "force-light");
                }
            });
        }
        {
            let sm = style_manager.clone();
            follow_btn.connect_toggled(move |btn| {
                if btn.is_active() {
                    sm.set_color_scheme(libadwaita::ColorScheme::Default);
                    crate::ui::settings_writes::set_string(keys::COLOR_SCHEME, "default");
                }
            });
        }
        {
            let sm = style_manager;
            dark_btn.connect_toggled(move |btn| {
                if btn.is_active() {
                    sm.set_color_scheme(libadwaita::ColorScheme::ForceDark);
                    crate::ui::settings_writes::set_string(keys::COLOR_SCHEME, "force-dark");
                }
            });
        }

        let menu_button = &self.imp().primary_menu_button;
        let Some(popover) = menu_button.popover() else {
            tracing::error!("setup_theme_selector: primary_menu_button has no popover");
            return;
        };
        // MenuButton exposes the generic popover base. The runtime-checked
        // GObject cast unlocks PopoverMenu APIs only for the expected template.
        let Ok(popover_menu) = popover.downcast::<gtk4::PopoverMenu>() else {
            tracing::error!("setup_theme_selector: popover is not a PopoverMenu");
            return;
        };
        if !popover_menu.add_child(&container, "theme") {
            tracing::error!(
                "setup_theme_selector: failed to add theme widget \
                 (missing 'theme' custom slot in menu XML?)"
            );
        }
    }
}
