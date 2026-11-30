// SPDX-License-Identifier: GPL-3.0-or-later

//! Command palette GObject implementation: template binding, search scheduling,
//! grouped result presentation, and the category view
//! (`drill-down-palette-categories`): entering and leaving it, its navigation
//! without a walk, and its accessible projection.
//!
//! # Role
//!
//! This module carries **no role**. It is a **called presentation surface** of
//! `WFR-COMMAND-PALETTE` — it projects the workflow onto widgets (subclass state, template children, the list factory, and accessible-state projection) — so under
//! `gtk-adapter-module-boundaries` it is outside the five-name role taxonomy,
//! takes none of those names, and owns no `policy.rs` and no `evidence.rs`. Its
//! behavior obligations are unchanged. Named in that workflow's matrix row.

use crate::ui::accessibility;
use crate::ui::command_palette::PaletteEscape;
use crate::ui::command_palette::category_model::PaletteCategoryModel;
use crate::ui::command_palette::item::PaletteItem;
use crate::ui::command_palette::policy::{self, BackspaceLeaveTracker};
use crate::ui::command_palette::query_execution::PaletteQueryRequest;
use crate::ui::command_palette::row_factory::PaletteView;
use crate::ui::plain_disposal::DisposalOwned;
use gtk_lush_settle::Debounce;
use gtk4::prelude::*;
use gtk4::subclass::prelude::*;
use gtk4::{self, CompositeTemplate, gio, glib};
use lushtext_model::workspace::palette::{
    PaletteCategory, PaletteFileEntry, PaletteNoteEntry, SearchMode,
};
use lushtext_services::palette::{self, FileIndex};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

type ActivateCallback = Rc<dyn Fn(&PaletteItem)>;
type EscapeCallback = Rc<dyn Fn(PaletteEscape)>;

/// Installed source snapshots owned by [`LushtextCommandPalette`].
pub(super) struct PaletteSources {
    pub(super) file_index: Arc<DisposalOwned<FileIndex>>,
    pub(super) open_tabs: Arc<[PaletteFileEntry]>,
    pub(super) note_entries: Arc<DisposalOwned<Box<[PaletteNoteEntry]>>>,
    pub(super) workspace_group_label: String,
}

impl Default for PaletteSources {
    fn default() -> Self {
        Self {
            file_index: Arc::new(DisposalOwned::small_unreserved(FileIndex::default())),
            open_tabs: Arc::from(Vec::<PaletteFileEntry>::new()),
            note_entries: Arc::new(DisposalOwned::small_unreserved(
                Vec::<PaletteNoteEntry>::new().into_boxed_slice(),
            )),
            workspace_group_label: "All Workspaces".to_string(),
        }
    }
}

/// Consolidated query-flight, mode, visibility, and callback state.
#[derive(Default)]
pub(super) struct PaletteSearchRuntime {
    pub(super) mode: SearchMode,
    pub(super) syncing_mode_selector: bool,
    pub(super) searching: bool,
    pub(super) palette_open: bool,
    pub(super) search_flight: palette::PaletteSearchCoordinator<PaletteQueryRequest>,
    #[cfg(feature = "test-utils")]
    pub(super) observed_search_cancellations: usize,
    #[cfg(feature = "test-utils")]
    pub(super) last_cancelled_search_examined: usize,
    pub(super) activate_callback: Option<ActivateCallback>,
    pub(super) escape_callback: Option<EscapeCallback>,
}

/// Consolidated category-drilldown view state and row bindings.
#[derive(Default)]
pub(super) struct PaletteCategoryRuntime {
    pub(super) category: Option<PaletteCategory>,
    pub(super) retirement: Option<crate::ui::list_retirement::RowRetirement>,
    pub(super) growth: Option<crate::ui::list_growth::RowGrowth>,
    pub(super) matching: usize,
    pub(super) limited: bool,
    pub(super) leaving_category: Option<PaletteCategory>,
    pub(super) backspace: BackspaceLeaveTracker,
    pub(super) announced_notice: Option<String>,
    pub(super) entry_announcements: u64,
    pub(super) notice_announcements: u64,
    pub(super) note_source_cut: Option<(usize, usize, bool)>,
    pub(super) published_query: Option<String>,
    pub(super) bound_rows: HashMap<gtk4::ListItem, (PaletteItem, glib::SignalHandlerId)>,
}

/// Consolidated bounded file-index incremental mutation state.
#[derive(Default)]
pub(super) struct PaletteIndexUpdateRuntime {
    pub(super) pending_updates: Vec<policy::FileIndexUpdate>,
    pub(super) pending_update_bytes: lushtext_model::values::Bytes,
    pub(super) rebuild_pending: bool,
    pub(super) worker_running: bool,
    pub(super) generation: lushtext_model::values::FileIndexGeneration,
}

// CompositeTemplate loads the UI layout from a compiled XML file (bundled
// as a GResource). Each #[template_child] is auto-bound to the widget with
// the matching `id` attribute in the XML.
/// Implementation object for the template-backed command palette widget.
#[derive(CompositeTemplate)]
#[template(resource = "/dev/cominotti/lushtext/ui/command-palette.ui")]
pub struct LushtextCommandPalette {
    /// Search entry that receives text, activation, Escape, and key-navigation events.
    #[template_child]
    pub search_entry: TemplateChild<gtk4::SearchEntry>,
    /// Dropdown showing the current search mode ("All", "Files", "Notes", "Commands").
    #[template_child]
    pub mode_dropdown: TemplateChild<gtk4::DropDown>,
    /// ListView that renders result rows backed by `results_store`.
    #[template_child]
    pub results_view: TemplateChild<gtk4::ListView>,
    /// "No results" message shown when a non-empty query has zero matches.
    #[template_child]
    pub no_results_label: TemplateChild<gtk4::Label>,
    /// Scroller of the grouped results, hidden while a category view is shown.
    #[template_child]
    pub results_scroll: TemplateChild<gtk4::ScrolledWindow>,
    /// The category view's bar: back button, title and notice.
    #[template_child]
    pub category_bar: TemplateChild<gtk4::Box>,
    /// "Back to all results".
    #[template_child]
    pub category_back_button: TemplateChild<gtk4::Button>,
    /// "{category} · {N} results".
    #[template_child]
    pub category_title_label: TemplateChild<gtk4::Label>,
    /// The budget or note-source notice, when one applies.
    #[template_child]
    pub category_notice_label: TemplateChild<gtk4::Label>,
    /// Scroller of the category view.
    #[template_child]
    pub category_scroll: TemplateChild<gtk4::ScrolledWindow>,
    /// The category view's list over `category_model`.
    #[template_child]
    pub category_view: TemplateChild<gtk4::ListView>,

    /// GObject observable list watched by the results ListView.
    pub results_store: gio::ListStore,
    /// The category view's lazy model.
    pub category_model: PaletteCategoryModel,
    /// Debounce for non-empty text queries; the runtime coordinator owns freshness.
    pub search_debounce: Debounce,
    /// Debounce for coalescing index update flushes (75ms).
    pub(super) index_update_debounce: Debounce,
    /// One paced retry after replacement admission reports memory pressure.
    pub(super) index_update_capacity_wakeup: crate::ui::plain_disposal::DisposalCapacityWakeup,

    /// Installed file index, open tabs, note rows, and workspace group label.
    pub(super) sources: RefCell<PaletteSources>,
    /// Active query flight, search mode, open state, and user callbacks.
    pub(super) search: RefCell<PaletteSearchRuntime>,
    /// Drill-down category view, retirement/growth, announcements, and row handlers.
    pub(super) category_state: RefCell<PaletteCategoryRuntime>,
    /// Bounded incremental file-index mutation queue and generation state.
    pub(super) index_updates: RefCell<PaletteIndexUpdateRuntime>,
}

impl Default for LushtextCommandPalette {
    fn default() -> Self {
        Self {
            search_entry: TemplateChild::default(),
            mode_dropdown: TemplateChild::default(),
            results_view: TemplateChild::default(),
            no_results_label: TemplateChild::default(),
            results_scroll: TemplateChild::default(),
            category_bar: TemplateChild::default(),
            category_back_button: TemplateChild::default(),
            category_title_label: TemplateChild::default(),
            category_notice_label: TemplateChild::default(),
            category_scroll: TemplateChild::default(),
            category_view: TemplateChild::default(),
            results_store: gio::ListStore::new::<PaletteItem>(),
            category_model: PaletteCategoryModel::default(),
            search_debounce: Debounce::default(),
            index_update_debounce: Debounce::default(),
            index_update_capacity_wakeup:
                crate::ui::plain_disposal::DisposalCapacityWakeup::default(),
            sources: RefCell::default(),
            search: RefCell::default(),
            category_state: RefCell::default(),
            index_updates: RefCell::default(),
        }
    }
}

// ObjectSubclass registers this struct with GLib's runtime type system.
// NAME must match the `class` attribute in the UI template XML.
#[glib::object_subclass]
impl ObjectSubclass for LushtextCommandPalette {
    const NAME: &str = "LushtextCommandPalette";
    type Type = super::LushtextCommandPalette;
    type ParentType = gtk4::Box;

    fn class_init(klass: &mut Self::Class) {
        // Register PaletteItem with GLib before template/class setup needs it;
        // custom GObject types must be known before GTK can store them.
        PaletteItem::ensure_type();
        klass.bind_template();
    }

    fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
        obj.init_template();
    }
}

impl ObjectImpl for LushtextCommandPalette {
    fn constructed(&self) {
        // ObjectImpl hosts GObject lifecycle callbacks. constructed() runs
        // after template children are initialized, so models and signals are
        // safe to wire here.
        self.parent_constructed();
        crate::ui::entry_paste_cap::cap_single_line_inserts(&*self.search_entry);

        let selection = gtk4::SingleSelection::new(Some(self.results_store.clone()));
        selection.set_autoselect(true);
        let obj_weak = self.obj().downgrade();
        selection.connect_selected_notify(move |_| {
            if let Some(obj) = obj_weak.upgrade() {
                obj.imp().refresh_accessibility_state();
            }
        });
        self.results_view.set_model(Some(&selection));

        let category_selection = gtk4::SingleSelection::new(Some(self.category_model.clone()));
        category_selection.set_autoselect(false);
        let obj_weak = self.obj().downgrade();
        category_selection.connect_selected_notify(move |_| {
            if let Some(obj) = obj_weak.upgrade() {
                obj.imp().refresh_accessibility_state();
            }
        });
        self.category_view.set_model(Some(&category_selection));
        let obj_weak = self.obj().downgrade();
        self.category_back_button.connect_clicked(move |_| {
            if let Some(obj) = obj_weak.upgrade() {
                obj.imp().leave_category();
                obj.imp().search_entry.grab_focus();
            }
        });

        self.setup_factory(PaletteView::Grouped);
        self.setup_factory(PaletteView::Category);
        self.setup_mode_selector();
        self.setup_search();
        self.setup_key_controller();
        self.setup_list_activation();
        self.apply_accessibility_metadata();
    }

    fn dispose(&self) {
        self.index_update_capacity_wakeup.cancel();
        self.cancel_category_clear();
    }
}

impl WidgetImpl for LushtextCommandPalette {}
impl BoxImpl for LushtextCommandPalette {}

impl LushtextCommandPalette {
    /// Wire the dropdown to the same mode state that Tab cycling uses.
    fn setup_mode_selector(&self) {
        let model = gtk4::StringList::new(SearchMode::labels());
        self.mode_dropdown.set_model(Some(&model));
        let mode_pos = self.search.borrow().mode.position();
        self.mode_dropdown.set_selected(mode_pos);

        let obj_weak = self.obj().downgrade();
        self.mode_dropdown.connect_selected_notify(move |dropdown| {
            let Some(obj) = obj_weak.upgrade() else {
                return;
            };
            let imp = obj.imp();
            if imp.search.borrow().syncing_mode_selector {
                return;
            }
            imp.set_mode(SearchMode::from_position(dropdown.selected()));
            imp.restart_query();
            imp.search_entry.grab_focus();
        });
    }

    fn setup_search(&self) {
        let obj_weak = self.obj().downgrade();
        self.search_entry.connect_search_changed(move |entry| {
            let Some(obj) = obj_weak.upgrade() else {
                return;
            };
            let imp = obj.imp();
            if !imp.search.borrow().palette_open {
                return;
            }
            let query = entry.text().to_string();

            // Empty queries bypass debounce so default results update
            // immediately when the query is cleared.
            if query.is_empty() {
                obj.start_query_flight(query);
                return;
            }

            // Inversion: control resumes in this callback, which re-enters
            // query stage 1 with the query text captured at keystroke time.
            imp.search_debounce.schedule(
                &obj,
                std::time::Duration::from_millis(policy::SEARCH_DEBOUNCE_MS),
                move |obj, _| {
                    obj.start_query_flight(query);
                },
            );
        });
    }

    fn setup_key_controller(&self) {
        let key_controller = gtk4::EventControllerKey::new();
        // Capture phase lets palette navigation consume Return/Escape/arrow
        // keys before embedded list widgets can turn them into unrelated focus moves.
        key_controller.set_propagation_phase(gtk4::PropagationPhase::Capture);

        let obj_weak = self.obj().downgrade();
        key_controller.connect_key_pressed(move |_, keyval, _, _| {
            let Some(obj) = obj_weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let imp = obj.imp();
            match keyval {
                gdk4::Key::Tab => {
                    let next = imp.search.borrow().mode.next();
                    imp.set_mode(next);
                    imp.restart_query();
                    glib::Propagation::Stop
                }
                gdk4::Key::Page_Up | gdk4::Key::KP_Page_Up => {
                    imp.move_selection(-policy::RESULT_PAGE_ROWS.cast_signed());
                    glib::Propagation::Stop
                }
                gdk4::Key::Page_Down | gdk4::Key::KP_Page_Down => {
                    imp.move_selection(policy::RESULT_PAGE_ROWS.cast_signed());
                    glib::Propagation::Stop
                }
                gdk4::Key::BackSpace
                    if {
                        let empty = imp.search_entry.text().is_empty();
                        let cat = imp.category_state.borrow();
                        cat.category.is_some() && cat.backspace.backspace_pressed(empty)
                    } =>
                {
                    imp.leave_category();
                    glib::Propagation::Stop
                }
                gdk4::Key::ISO_Left_Tab => {
                    let prev = imp.search.borrow().mode.previous();
                    imp.set_mode(prev);
                    imp.restart_query();
                    glib::Propagation::Stop
                }
                gdk4::Key::Up | gdk4::Key::KP_Up => {
                    imp.move_selection(-1);
                    glib::Propagation::Stop
                }
                gdk4::Key::Down | gdk4::Key::KP_Down => {
                    imp.move_selection(1);
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });

        let obj_weak = self.obj().downgrade();
        key_controller.connect_key_released(move |_, _, _, _| {
            if let Some(obj) = obj_weak.upgrade() {
                let imp = obj.imp();
                let empty = imp.search_entry.text().is_empty();
                imp.category_state
                    .borrow_mut()
                    .backspace
                    .key_released(empty);
            }
        });

        self.search_entry.add_controller(key_controller);

        let obj_weak = self.obj().downgrade();
        self.search_entry.connect_changed(move |entry| {
            if let Some(obj) = obj_weak.upgrade() {
                obj.imp()
                    .category_state
                    .borrow_mut()
                    .backspace
                    .query_changed(entry.text().is_empty());
            }
        });

        let obj_weak = self.obj().downgrade();
        self.search_entry.connect_activate(move |_| {
            if let Some(obj) = obj_weak.upgrade() {
                obj.imp().activate_selected();
            }
        });

        let obj_weak = self.obj().downgrade();
        self.search_entry.connect_stop_search(move |_| {
            if let Some(obj) = obj_weak.upgrade() {
                obj.imp().dismiss_one_level();
            }
        });
    }

    fn setup_list_activation(&self) {
        let obj_weak = self.obj().downgrade();
        self.results_view.connect_activate(move |_, position| {
            if let Some(obj) = obj_weak.upgrade() {
                obj.imp().activate_at(position);
            }
        });
        let obj_weak = self.obj().downgrade();
        self.category_view.connect_activate(move |_, position| {
            if let Some(obj) = obj_weak.upgrade() {
                obj.imp().activate_category_at(position);
            }
        });
    }

    /// Update the active search mode and sync all dependent widgets.
    pub fn set_mode(&self, mode: SearchMode) {
        // A mode change leaves a category view; the caller restarts the
        // query in the new mode.
        let _ = self.leave_category_view();
        {
            let mut search = self.search.borrow_mut();
            search.mode = mode;
            search.syncing_mode_selector = true;
        }
        self.mode_dropdown.set_selected(mode.position());
        self.search.borrow_mut().syncing_mode_selector = false;
        self.search_entry
            .set_placeholder_text(Some(mode.placeholder()));
        accessibility::set_value_text(&*self.mode_dropdown, mode.label());
        self.refresh_accessibility_state();
    }
}
