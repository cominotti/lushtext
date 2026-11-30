// SPDX-License-Identifier: GPL-3.0-or-later

//! Private implementation for the multi-workspace sidebar.
//!
//! Manages workspace sections, the fixed workspace selector row, and debounced
//! persistence of workspace state to disk.
//!
//! # Role: called presentation surface — **not** one of the five roles
//!
//! The sidebar subclass's private state, template children, construction, and
//! disposal. GTK subclass plumbing, not coordination.
//!
//! It owns no `policy.rs` and no `evidence.rs`, and it keeps every behavior obligation
//! stated below and in the workflow's matrix row.

use crate::ui::accessibility;
use crate::ui::sidebar::policy::WorkspacePersistenceState;
use crate::ui::sidebar::seams::SidebarFileRowStateSnapshot;
use gtk_lush_settle::{Debounce, SupersedingTimer};
use gtk4::prelude::*;
use gtk4::subclass::prelude::*;
use gtk4::{self, CompositeTemplate, glib};
use lushtext_model::workspace::{WorkspaceScope, WorkspacesFile};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::workspace_section::LushtextWorkspaceSection;

/// Scalar boolean guards for workspace adoption and scope-filter transitions.
#[derive(Clone, Copy, Default)]
pub(super) struct SidebarFlags {
    /// Whether any workspace **load** has been adopted into `workspaces_file` yet.
    ///
    /// **Only the load-adoption path may set this.**
    pub(super) load_adopted: bool,
    /// Guard to suppress selector callbacks while the dropdown is being rebuilt.
    pub(super) syncing_workspace_filter: bool,
    /// Guard tracking the fade-out/fade-in sequence for selector changes.
    pub(super) workspace_filter_animation_active: bool,
}

/// Workspace configuration, active scope filter, and row-projection snapshot.
pub(super) struct SidebarWorkspaceState {
    /// Current in-memory workspace configuration.
    pub(super) workspaces_file: WorkspacesFile,
    /// Window-owned tab projection forwarded into every workspace section.
    pub(super) file_row_state_snapshot: Rc<SidebarFileRowStateSnapshot>,
    /// Current workspace scope mirrored into the selector row and section visibility.
    pub(super) current_scope: WorkspaceScope,
    /// Maps dropdown positions to concrete scope values.
    pub(super) filter_options: Vec<WorkspaceScope>,
    /// Scope currently applied to the visible workspace list.
    pub(super) applied_filter: WorkspaceScope,
}

impl Default for SidebarWorkspaceState {
    fn default() -> Self {
        Self {
            workspaces_file: WorkspacesFile::default(),
            file_row_state_snapshot: Rc::default(),
            current_scope: WorkspaceScope::All,
            filter_options: Vec::default(),
            applied_filter: WorkspaceScope::All,
        }
    }
}

/// Workspace persistence state paired with close-flush completion waiters.
#[derive(Default)]
pub struct SidebarPersistenceRuntime {
    pub state: WorkspacePersistenceState,
    pub(super) flush_waiters: Vec<super::persist_execution::WorkspacePersistenceFlushCallback>,
}

/// Private template implementation for the multi-workspace sidebar.
///
/// Owns the fixed selector row, scrollable workspace-section list, persistence
/// state, and callback glue that forwards row actions to the window.
#[derive(CompositeTemplate)]
#[template(resource = "/dev/cominotti/lushtext/ui/sidebar.ui")]
pub struct LushtextSidebar {
    /// Outer scroller containing the workspace section list.
    #[template_child]
    pub outer_scrolled_window: TemplateChild<gtk4::ScrolledWindow>,
    /// Vertical box that hosts live workspace section widgets.
    #[template_child]
    pub sections_box: TemplateChild<gtk4::Box>,
    /// Fixed top row containing workspace scope and add-workspace controls.
    #[template_child]
    pub new_workspace_box: TemplateChild<gtk4::Box>,
    /// Dropdown selecting all workspaces or one concrete workspace.
    #[template_child]
    pub workspace_filter_dropdown: TemplateChild<gtk4::DropDown>,
    /// Revealer used for workspace-list filter transitions.
    #[template_child]
    pub workspace_list_revealer: TemplateChild<gtk4::Revealer>,
    /// Button that creates a new workspace from a selected folder.
    #[template_child]
    pub new_workspace_button: TemplateChild<gtk4::Button>,

    pub(super) flags: Cell<SidebarFlags>,
    pub(super) workspace_state: RefCell<SidebarWorkspaceState>,
    /// Live workspace section widgets in display order.
    pub sections: RefCell<Vec<LushtextWorkspaceSection>>,
    /// Safety-net timer that reapplies the workspace filter if the revealer's
    /// child-revealed notification does not fire (test/headless frame clocks).
    /// Superseding semantics remove a stale arm when the animation re-arms.
    pub workspace_filter_settle_timer: SupersedingTimer,

    /// Debounce for workspace persistence (150ms).
    pub persist_debounce: Debounce,
    pub persistence: RefCell<SidebarPersistenceRuntime>,
    /// Application settings for feature toggles.
    pub settings: gio::Settings,
    /// Settings handlers for the visibility keys, released on dispose so a
    /// destroyed sidebar never refreshes sections it no longer owns.
    pub visibility_signals: gtk_lush_signals::SignalBag,
    /// The window's workspace path reveal: latest status and the one active reveal.
    pub(super) reveal: super::reveal_execution::RevealState,
}

impl Default for LushtextSidebar {
    fn default() -> Self {
        Self {
            outer_scrolled_window: TemplateChild::default(),
            sections_box: TemplateChild::default(),
            new_workspace_box: TemplateChild::default(),
            workspace_filter_dropdown: TemplateChild::default(),
            workspace_list_revealer: TemplateChild::default(),
            new_workspace_button: TemplateChild::default(),
            flags: Cell::default(),
            workspace_state: RefCell::default(),
            sections: RefCell::default(),
            workspace_filter_settle_timer: SupersedingTimer::default(),
            persist_debounce: Debounce::default(),
            persistence: RefCell::default(),
            settings: crate::ui::settings_writes::shared(),
            visibility_signals: gtk_lush_signals::SignalBag::new(),
            reveal: super::reveal_execution::RevealState::default(),
        }
    }
}

impl LushtextSidebar {
    pub(super) fn flags(&self) -> SidebarFlags {
        self.flags.get()
    }

    pub(super) fn update_flags<R>(&self, f: impl FnOnce(&mut SidebarFlags) -> R) -> R {
        let mut flags = self.flags.get();
        let out = f(&mut flags);
        self.flags.set(flags);
        out
    }
}

#[glib::object_subclass]
impl ObjectSubclass for LushtextSidebar {
    const NAME: &str = "LushtextSidebar";
    type Type = super::LushtextSidebar;
    type ParentType = gtk4::Box;

    fn class_init(klass: &mut Self::Class) {
        // The sidebar template embeds workspace-section custom widgets, so the
        // type must be registered before GTK binds the XML template.
        LushtextWorkspaceSection::ensure_type();
        klass.bind_template();
    }

    fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
        obj.init_template();
    }
}

impl ObjectImpl for LushtextSidebar {
    fn signals() -> &'static [glib::subclass::Signal] {
        static SIGNALS: std::sync::OnceLock<Vec<glib::subclass::Signal>> =
            std::sync::OnceLock::new();
        SIGNALS.get_or_init(|| {
            vec![
                glib::subclass::Signal::builder("sidebar-event")
                    .param_types([super::callbacks::BoxedSidebarEvent::static_type()])
                    .build(),
            ]
        })
    }

    fn dispose(&self) {
        self.visibility_signals.clear();
        // A reveal in flight ends here rather than resuming against a torn-down tree.
        self.obj().supersede_active_reveal();
    }

    fn constructed(&self) {
        self.parent_constructed();

        // One subscription for the whole sidebar; sections come and go with
        // workspace mutations, so they must not subscribe individually.
        let sidebar_weak = self.obj().downgrade();
        for handler_id in
            crate::ui::workspace_visibility::connect_visibility_changed(&self.settings, move || {
                if let Some(sidebar) = sidebar_weak.upgrade() {
                    sidebar.refresh_folder_trees_silently();
                }
            })
        {
            self.visibility_signals.track(&self.settings, handler_id);
        }

        accessibility::set_labelled_description(
            &*self.workspace_filter_dropdown,
            "Workspace scope",
            "Choose whether the sidebar shows all workspaces or one workspace",
        );
        accessibility::set_labelled_description(
            &*self.new_workspace_button,
            "New Workspace",
            "Create a named workspace",
        );

        // Wire the fixed workspace selector row at the top of the sidebar.
        let sidebar_weak = self.obj().downgrade();
        self.workspace_filter_dropdown
            .connect_selected_notify(move |dropdown| {
                let Some(sidebar) = sidebar_weak.upgrade() else {
                    return;
                };
                if sidebar.imp().flags().syncing_workspace_filter {
                    return;
                }
                let index = dropdown.selected() as usize;
                let (scope, current_scope) = {
                    let ws = sidebar.imp().workspace_state.borrow();
                    let scope = ws
                        .filter_options
                        .get(index)
                        .cloned()
                        .unwrap_or(WorkspaceScope::All);
                    (scope, ws.current_scope.clone())
                };
                if current_scope == scope {
                    return;
                }
                sidebar.change_scope_from_selector(scope);
            });

        let sidebar_weak = self.obj().downgrade();
        self.workspace_list_revealer
            .connect_child_revealed_notify(move |revealer| {
                let Some(sidebar) = sidebar_weak.upgrade() else {
                    return;
                };
                if !sidebar.imp().flags().workspace_filter_animation_active {
                    return;
                }

                if !revealer.reveals_child() && !revealer.is_child_revealed() {
                    sidebar.apply_workspace_filter_visibility();
                    revealer.set_reveal_child(true);
                    return;
                }

                if revealer.reveals_child() && revealer.is_child_revealed() {
                    sidebar
                        .imp()
                        .update_flags(|flags| flags.workspace_filter_animation_active = false);
                    let needs_reanimate = {
                        let ws = sidebar.imp().workspace_state.borrow();
                        ws.applied_filter != ws.current_scope
                    };
                    if needs_reanimate {
                        sidebar.animate_workspace_filter_change();
                    }
                }
            });

        // Wire the fixed "New Workspace" button at the top of the sidebar.
        let sidebar_weak = self.obj().downgrade();
        self.new_workspace_button.connect_clicked(move |_| {
            if let Some(sidebar) = sidebar_weak.upgrade() {
                sidebar.create_new_workspace();
            }
        });

        self.obj().refresh_workspace_filter_dropdown();
    }
}

impl WidgetImpl for LushtextSidebar {
    fn unroot(&self) {
        // Leaving the window (its destruction included) ends a reveal in flight:
        // nothing it scrolls can come to rest in a sidebar no window draws.
        self.obj().supersede_active_reveal();
        self.parent_unroot();
    }
}
impl BoxImpl for LushtextSidebar {}
