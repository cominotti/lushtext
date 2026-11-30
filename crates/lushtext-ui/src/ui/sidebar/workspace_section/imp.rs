// SPDX-License-Identifier: GPL-3.0-or-later

//! Private implementation for the workspace section widget.
//!
//! Each section manages one workspace's file tree (GtkListView + TreeListModel),
//! context menus for files and the workspace header, and callback forwarding
//! to the parent sidebar.
//!
//! # Role: called presentation surface — **not** one of the five roles
//!
//! The section subclass's private state, template children, construction, and
//! disposal, including the runtime state structs the coordination roles read and
//! write. GTK subclass plumbing, not coordination.
//!
//! It owns no `policy.rs` and no `evidence.rs`, and it keeps every behavior obligation
//! stated below and in the workflow's matrix row.

use super::context_menus::FileContextMenuWiring;
pub(super) use super::context_menus::FileContextTarget;
use super::folder_execution::{
    ActiveFolderEmptyProbe, FolderEmptyProbeKey, PendingFolderEmptyProbe,
};
use super::peek_execution::{PeekSession, PeekWidgets};
use super::refresh_execution::RefreshRuntimeState;
use super::scan_execution::{ActiveChildScan, PendingChildScan, RetiringListing};
use super::watch::WatchRuntimeState;
use crate::ui::sidebar::policy::WorkspaceScanFlight;
use crate::ui::sidebar::seams::SidebarFileRowStateSnapshot;
use gtk4::gio;
use gtk4::prelude::*;
use gtk4::subclass::prelude::*;
use gtk4::{self, CompositeTemplate, glib};
use lushtext_model::values::MirrorGeneration;
use lushtext_model::workspace::{FolderTreeEntry, WorkspaceFolderId, WorkspaceId};
use lushtext_services::workspace::file_tree::DirectoryRowState;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// Cached position of a file tree item for O(1) model removal.
/// Stores the parent directory (or `None` for configured top-level rows) and
/// the index within the parent's `ListStore`.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct ItemLocation {
    /// Parent directory store containing the item; `None` means top-level folder row.
    pub parent_dir: Option<PathBuf>,
    /// Current index within that parent `ListStore` for direct removal.
    pub index: usize,
}

/// Section lifetime generation invalidating prior queued/admitted child scans.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct ChildScanLifetime(u64);

impl ChildScanLifetime {
    pub(super) fn raw(self) -> u64 {
        self.0
    }

    pub(super) fn wrapping_next(self) -> Self {
        Self(self.0.wrapping_add(1))
    }
}

/// Unified per-folder emptiness-probe slot consolidating the four `FolderEmptyProbeKey` maps.
#[derive(Default)]
pub(super) struct FolderEmptyProbeSlot {
    pub(super) flight: Option<WorkspaceScanFlight>,
    pub(super) active: Option<ActiveFolderEmptyProbe>,
    pub(super) pending: Option<PendingFolderEmptyProbe>,
    pub(super) admission: Option<PendingFolderEmptyProbe>,
}

/// Consolidated configured-folder emptiness probe and shared admission-retry registry.
#[derive(Default)]
pub(super) struct FolderProbeRegistry {
    pub(super) slots: HashMap<FolderEmptyProbeKey, FolderEmptyProbeSlot>,
    pub(super) admission_source: Option<glib::SourceId>,
}

impl FolderProbeRegistry {
    pub(super) fn active_count(&self) -> usize {
        self.slots.values().filter(|s| s.active.is_some()).count()
    }

    pub(super) fn pending_count(&self) -> usize {
        self.slots.values().filter(|s| s.pending.is_some()).count()
    }

    pub(super) fn admission_count(&self) -> usize {
        self.slots
            .values()
            .filter(|s| s.admission.is_some())
            .count()
    }

    pub(super) fn has_waiting_admission(&self) -> bool {
        self.slots.values().any(|s| s.admission.is_some())
    }

    pub(super) fn next_admission_key(&self) -> Option<FolderEmptyProbeKey> {
        self.slots
            .iter()
            .find_map(|(k, s)| s.admission.is_some().then(|| k.clone()))
    }
}

/// Unified per-child-store slot consolidating the nine `StoreKey`-keyed maps (Change 4 D2).
#[derive(Default)]
pub(in crate::ui::sidebar) struct ChildStoreSlot {
    pub(super) flight: Option<WorkspaceScanFlight>,
    pub(super) active_scan: Option<ActiveChildScan>,
    pub(super) pending_scan: Option<PendingChildScan>,
    pub(super) admission_scan: Option<PendingChildScan>,
    pub(super) store_ref: Option<glib::WeakRef<gio::ListStore>>,
    pub(in crate::ui::sidebar) row_mirror: Option<Vec<DirectoryRowState>>,
    pub(in crate::ui::sidebar) store_path: Option<PathBuf>,
    pub(super) mirror_generation: MirrorGeneration,
    pub(super) reconcile_source: Option<(Arc<AtomicBool>, glib::SourceId)>,
}

/// Consolidated child-store slots, cache ownership, retirement, and materialization registry.
#[derive(Default)]
pub(in crate::ui::sidebar) struct ChildStoreRegistry {
    pub(in crate::ui::sidebar) slots: HashMap<lushtext_model::values::StoreKey, ChildStoreSlot>,
    pub(super) cache_owners: HashMap<PathBuf, lushtext_model::values::StoreKey>,
    pub(super) retained_child_stores: HashMap<PathBuf, gio::ListStore>,
    pub(super) retiring_child_stores: VecDeque<RetiringListing>,
    pub(super) retirement_source: Option<glib::SourceId>,
    pub(super) pending_materializations:
        VecDeque<super::materialization_execution::PendingMaterialization>,
    pub(super) materialization_drain_source: Option<glib::SourceId>,
}

impl ChildStoreRegistry {
    pub(super) fn active_scan_count(&self) -> usize {
        self.slots
            .values()
            .filter(|s| s.active_scan.is_some())
            .count()
    }

    pub(super) fn pending_scan_count(&self) -> usize {
        self.slots
            .values()
            .filter(|s| s.pending_scan.is_some())
            .count()
    }

    pub(super) fn admission_scan_count(&self) -> usize {
        self.slots
            .values()
            .filter(|s| s.admission_scan.is_some())
            .count()
    }

    pub(in crate::ui::sidebar) fn reconcile_source_count(&self) -> usize {
        self.slots
            .values()
            .filter(|s| s.reconcile_source.is_some())
            .count()
    }

    pub(super) fn registered_store_count(&self) -> usize {
        self.slots
            .values()
            .filter(|s| s.store_path.is_some())
            .count()
    }

    pub(in crate::ui::sidebar) fn registered_store_paths(&self) -> Vec<PathBuf> {
        self.slots
            .values()
            .filter_map(|s| s.store_path.clone())
            .collect()
    }

    pub(super) fn next_admission_key(&self) -> Option<lushtext_model::values::StoreKey> {
        self.slots
            .iter()
            .find_map(|(key, slot)| slot.admission_scan.is_some().then_some(*key))
    }
}

/// Disposal lifecycle of a [`LushtextWorkspaceSection`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum SectionLifecycle {
    #[default]
    Active,
    Disposed,
}

/// Scalar boolean and generation flags owned by [`LushtextWorkspaceSection`].
#[derive(Clone, Copy, Default)]
pub struct SectionFlags {
    /// Whether this section's folder body is hidden by the workspace header disclosure.
    pub section_body_collapsed: bool,
    /// True while a New File/Folder flow is active (rename-after-create vs user rename).
    pub is_new_item: bool,
    /// Section lifetime invalidating every queued or admitted child scan.
    pub(super) child_scan_lifetime: ChildScanLifetime,
    /// Whether the `Priority::HIGH` materialization drain is currently armed.
    pub(super) materialization_drain_armed: bool,
    /// Whether `dispose()` has run on this section widget.
    pub(super) lifecycle: SectionLifecycle,
}

impl SectionFlags {
    /// Whether `dispose()` has run on this section widget.
    #[must_use]
    pub(super) const fn is_disposed(self) -> bool {
        matches!(self.lifecycle, SectionLifecycle::Disposed)
    }
}

/// Widgets and action handles for the file-row context menu popover.
#[derive(Clone)]
pub struct FileContextMenuWidgets {
    /// Popover for the right-click context menu on file rows.
    pub popover: gtk4::Popover,
    /// Vertical action list inside the file-tree context popover.
    pub menu_box: gtk4::Box,
    /// Action/menu handles reused by pointer, keyboard, and automation-opened menus.
    pub(super) wiring: FileContextMenuWiring,
}

/// Widgets for the workspace-header context menu popover.
#[derive(Clone)]
pub struct HeaderContextMenuWidgets {
    /// Popover for the right-click context menu on the workspace header.
    pub popover: gtk4::Popover,
    /// Vertical action list inside the workspace-header context popover.
    pub menu_box: gtk4::Box,
}

/// Grouped context-menu popovers and active row target for [`SectionTreeState`].
#[derive(Default)]
pub struct SectionContextMenus {
    /// File-row context popover and its action wiring.
    pub file_menu: Option<FileContextMenuWidgets>,
    /// Workspace-header context popover.
    pub header_menu: Option<HeaderContextMenuWidgets>,
    /// Row targeted by the file context menu and later action handlers.
    pub(super) target: Option<FileContextTarget>,
}

/// Flattened tree model, path caches, drill-down navigation, and context-menu state.
#[derive(Default)]
pub struct SectionTreeState {
    /// Unique ID for this workspace (matches `WorkspaceConfig.id`).
    pub workspace_id: WorkspaceId,
    /// Stack of paths for deep-nesting drill-down navigation.
    pub drilldown_stack: Vec<PathBuf>,
    /// Original top-level folder tree seeds to restore when exiting drill-down.
    pub original_folders: Vec<FolderTreeEntry>,
    /// Stable ids for configured top-level workspace folders, keyed by path.
    pub workspace_folder_ids: HashMap<PathBuf, WorkspaceFolderId>,
    /// Remember expanded paths across drill-downs to restore tree state.
    pub expanded_paths: HashSet<PathBuf>,
    /// Path to select and scroll to once it loads (used after navigating back).
    pub pending_selection: Option<PathBuf>,
    /// File-row and header context menus plus the active target row.
    pub context_menus: SectionContextMenus,
    /// The flattened tree model that GtkListView renders.
    pub tree_model: Option<gtk4::TreeListModel>,
    /// Top-level ListStore backing the TreeListModel's configured folder rows.
    pub top_level_store: Option<gio::ListStore>,
    /// Weak refs to expanded directory rows for fast lookup by path.
    pub dir_rows: HashMap<PathBuf, glib::WeakRef<gtk4::TreeListRow>>,
    /// Weak refs to child ListStores for direct model manipulation.
    pub dir_stores: HashMap<PathBuf, glib::WeakRef<gio::ListStore>>,
    /// Latest window-owned open/active tab projection for file-row decoration.
    pub(crate) file_row_state_snapshot: Rc<SidebarFileRowStateSnapshot>,
    /// Ordered folder paths in the folder ListStore.
    pub folder_paths: Vec<PathBuf>,
    /// Ordered child paths per parent directory.
    pub child_paths: HashMap<PathBuf, Vec<PathBuf>>,
    /// Visible path occurrence counts across top-level and child rows.
    pub visible_path_counts: HashMap<PathBuf, usize>,
    /// O(1) path -> (parent, index) lookup for fast model removal.
    pub item_locations: HashMap<PathBuf, ItemLocation>,
}

/// Private template implementation for one workspace section.
///
/// Owns the section header, drill-down chrome, virtualized file tree, context
/// menu state, and callbacks for mutating one workspace's folder set.
#[derive(Default, CompositeTemplate)]
#[template(resource = "/dev/cominotti/lushtext/ui/workspace-section.ui")]
pub struct LushtextWorkspaceSection {
    /// Header row bound from the template and reused for workspace gestures.
    #[template_child]
    pub header_box: TemplateChild<gtk4::Box>,
    /// Disclosure button that hides or reveals this workspace section's folder body.
    #[template_child]
    pub collapse_button: TemplateChild<gtk4::Button>,
    /// Workspace title label; `TemplateChild` delays access until template init.
    #[template_child]
    pub header_label: TemplateChild<gtk4::Label>,
    /// Button that adds another folder membership to this workspace.
    #[template_child]
    pub add_folder_button: TemplateChild<gtk4::Button>,
    /// Manual refresh button shown at the right edge of the section header.
    #[template_child]
    pub refresh_button: TemplateChild<gtk4::Button>,
    /// Drill-down navigation header revealed while the section is focused.
    #[template_child]
    pub drilldown_header_box: TemplateChild<gtk4::Box>,
    /// Back button for leaving the current drill-down folder.
    #[template_child]
    pub drilldown_back_button: TemplateChild<gtk4::Button>,
    /// Label showing the focused folder path in drill-down mode.
    #[template_child]
    pub drilldown_path_label: TemplateChild<gtk4::Label>,
    /// Viewport slice that keeps the list view virtualized inside the sidebar's
    /// outer scroller while its width follows the sidebar, not the deepest row.
    #[template_child]
    pub file_tree_slice: TemplateChild<gtk_lush_widgets::ViewportSliceBin>,
    /// Virtualized tree view rendering the current workspace folder model.
    #[template_child]
    pub file_tree_view: TemplateChild<gtk4::ListView>,
    /// Empty-folder-set message shown when a workspace has no configured folders.
    #[template_child]
    pub empty_folder_set_label: TemplateChild<gtk4::Label>,

    /// Scalar section flags (collapse state, new-item guard, lifetimes, dispose).
    pub flags: Cell<SectionFlags>,
    /// Flattened model, path caches, drill-down state, and context menus.
    pub tree_state: RefCell<SectionTreeState>,
    /// Consolidated child-store scan slots, mirrors, retention, and materializations.
    pub(in crate::ui::sidebar) child_stores: RefCell<ChildStoreRegistry>,
    /// Consolidated top-level folder emptiness probe slots and admission retry source.
    pub(super) folder_probes: RefCell<FolderProbeRegistry>,

    /// Widgets backing the section-owned file peek popover.
    pub peek_widgets: PeekWidgets,
    /// Active peek target, generation, and focus-return contract.
    pub(super) peek_session: PeekSession,
    /// Debounced refresh request state for manual and automatic reloads.
    pub refresh_runtime: RefreshRuntimeState,
    /// Materialized-scope watcher plus GTK-side poll source for automatic refresh.
    pub watch_runtime: WatchRuntimeState,
}

// ObjectSubclass registers this Rust struct as LushtextWorkspaceSection in
// GLib's runtime type system; ParentType makes it behave as a GtkBox.
#[glib::object_subclass]
impl ObjectSubclass for LushtextWorkspaceSection {
    const NAME: &str = "LushtextWorkspaceSection";
    type Type = super::LushtextWorkspaceSection;
    type ParentType = gtk4::Box;

    fn class_init(klass: &mut Self::Class) {
        gtk_lush_widgets::ViewportSliceBin::ensure_type();
        klass.bind_template();
    }

    fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
        obj.init_template();
    }
}

impl ObjectImpl for LushtextWorkspaceSection {
    fn signals() -> &'static [glib::subclass::Signal] {
        static SIGNALS: std::sync::OnceLock<Vec<glib::subclass::Signal>> =
            std::sync::OnceLock::new();
        SIGNALS.get_or_init(|| {
            vec![
                glib::subclass::Signal::builder("section-event")
                    .param_types([super::BoxedWorkspaceSectionEvent::static_type()])
                    .build(),
            ]
        })
    }

    fn constructed(&self) {
        self.parent_constructed();
        self.file_tree_view.add_css_class("workspace-file-tree");
        super::row_factory::setup(self);
        self.obj().register_folder_reorder_section();
        super::context_menus::setup_file_context_menu(self);
        super::context_menus::setup_header_context_menu(self);
        super::context_menus::setup_header_double_click(self);
        self.obj().setup_peek();
        super::row_accessibility::apply_section_accessibility(self);

        // Signal closures keep weak section refs so GTK handlers do not keep a
        // disposed sidebar section alive through a strong reference cycle.
        let obj_weak = self.obj().downgrade();
        self.collapse_button.connect_clicked(move |_| {
            if let Some(section) = obj_weak.upgrade() {
                section.toggle_section_body_collapsed();
            }
        });

        let obj_weak = self.obj().downgrade();
        self.add_folder_button.connect_clicked(move |_| {
            if let Some(section) = obj_weak.upgrade() {
                section.notify_add_folder_requested();
            }
        });

        // Manual refresh uses the same refresh controller as the filesystem
        // watcher so manual and automatic updates stay in sync.
        let obj_weak = self.obj().downgrade();
        self.refresh_button.connect_clicked(move |_| {
            if let Some(section) = obj_weak.upgrade() {
                section.request_manual_refresh();
            }
        });

        let obj_weak = self.obj().downgrade();
        self.drilldown_back_button.connect_clicked(move |_| {
            if let Some(section) = obj_weak.upgrade() {
                section.navigate_back();
            }
        });
    }

    fn dispose(&self) {
        self.update_flags(|f| f.lifecycle = SectionLifecycle::Disposed);
        self.obj().unregister_folder_reorder_section();
        self.obj().stop_workspace_watch();
        super::scan_execution::retire_all_dir_listings(&self.obj());
        // A disposed section drains nothing later: release what is retiring.
        let (retirement_source, retiring_listings) = {
            let mut stores = self.child_stores.borrow_mut();
            (
                stores.retirement_source.take(),
                std::mem::take(&mut stores.retiring_child_stores),
            )
        };
        if let Some(source) = retirement_source {
            source.remove();
        }
        drop(retiring_listings);

        let (context_menu, header_context_menu) = {
            let mut tree = self.tree_state.borrow_mut();
            (
                tree.context_menus.file_menu.take().map(|m| m.popover),
                tree.context_menus.header_menu.take().map(|m| m.popover),
            )
        };
        if let Some(popover) = context_menu {
            popover.unparent();
        }
        if let Some(popover) = header_context_menu {
            popover.unparent();
        }
        if let Some(popover) = self.peek_widgets.take_popover() {
            popover.unparent();
        }
    }
}

impl WidgetImpl for LushtextWorkspaceSection {}
impl BoxImpl for LushtextWorkspaceSection {}

impl LushtextWorkspaceSection {
    pub fn flags(&self) -> SectionFlags {
        self.flags.get()
    }

    pub fn update_flags<R>(&self, f: impl FnOnce(&mut SectionFlags) -> R) -> R {
        let mut flags = self.flags.get();
        let out = f(&mut flags);
        self.flags.set(flags);
        out
    }

    /// The context-menu target's path and workspace-folder id, for the evidence surface.
    ///
    /// Returns owned values so `FileContextTarget` stays private to this directory —
    /// the canonical role home needs the two facts, not the type.
    pub(crate) fn context_target_evidence(&self) -> (Option<PathBuf>, Option<WorkspaceFolderId>) {
        let tree = self.tree_state.borrow();
        let target = tree.context_menus.target.as_ref();
        (
            target.map(|target| target.path.to_path_buf()),
            target.and_then(|target| target.workspace_folder_id.clone()),
        )
    }
}
