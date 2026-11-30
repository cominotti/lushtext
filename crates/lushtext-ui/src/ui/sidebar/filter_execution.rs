// SPDX-License-Identifier: GPL-3.0-or-later

//! `execution` role for the workspace tree workflow's **scope-filter** stage order.
//!
//! # Role
//!
//! Coordination, `execution`, qualified by the stage order it serves: the workspace
//! scope filter's dropdown projection, its visibility application, and the fade
//! sequence with its settle timer.
//!
//! # State this module owns for automation
//!
//! `workspace_filter_animation_active` lives here in spirit and on the subclass in
//! fact. It is the source of the `workspace-filter-animation` readiness blocker and
//! the `filter_animation_active` snapshot field, and its primary resumption point is
//! the revealer's `child-revealed` notification — the headless safety-net timer is a
//! fallback, not the main path.
//!
//! Do not confuse it with `workspace-sidebar-animation`, which is
//! `WFR-SHELL-GEOMETRY`'s: that blocker follows the sidebar show/hide animation, not
//! this row.

use std::time::Duration;

use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk4::glib;
use gtk4::prelude::*;

use crate::ui::accessibility;
use lushtext_model::workspace::WorkspaceScope;

use super::LushtextSidebar;

impl LushtextSidebar {
    /// Refresh the top-row workspace selector from the current in-memory state.
    pub(super) fn refresh_workspace_filter_dropdown(&self) {
        let imp = self.imp();
        let (options, model, selected_index) = {
            let ws = imp.workspace_state.borrow();
            let mut options = Vec::with_capacity(ws.workspaces_file.workspaces.len() + 1);
            let model = gtk4::StringList::new(&[]);
            model.append("All workspaces");
            options.push(WorkspaceScope::All);

            for workspace in &ws.workspaces_file.workspaces {
                model.append(&workspace.name);
                options.push(WorkspaceScope::workspace(workspace.id.clone()));
            }

            let selected_index = options
                .iter()
                .position(|candidate| *candidate == ws.current_scope)
                .unwrap_or(0);
            (options, model, selected_index)
        };

        imp.update_flags(|flags| flags.syncing_workspace_filter = true);
        imp.workspace_filter_dropdown.set_model(Some(&model));
        #[expect(
            clippy::cast_possible_truncation,
            reason = "Workspace selector entries stay far below u32::MAX in practice"
        )]
        imp.workspace_filter_dropdown
            .set_selected(selected_index as u32);
        imp.update_flags(|flags| flags.syncing_workspace_filter = false);

        imp.workspace_state.borrow_mut().filter_options = options;

        let tooltip = if selected_index == 0 {
            "All workspaces".to_string()
        } else {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "Workspace selector entries stay far below u32::MAX in practice"
            )]
            let selected_index = selected_index as u32;
            model
                .string(selected_index)
                .map_or_else(|| "All workspaces".to_string(), |label| label.to_string())
        };
        imp.workspace_filter_dropdown
            .set_tooltip_text(Some(&tooltip));
        accessibility::set_value_text(&*imp.workspace_filter_dropdown, &tooltip);
    }

    /// Show either every workspace section or only the selected one.
    pub(super) fn apply_workspace_filter_visibility(&self) {
        let current_scope = self.imp().workspace_state.borrow().current_scope.clone();
        for section in self.imp().sections.borrow().iter() {
            let section_visible = current_scope.includes_workspace(&section.workspace_id());
            section.set_visible(section_visible);
            if section_visible {
                section.sync_workspace_folder_reorder_handles();
                section.sync_file_row_states();
            }
        }
        self.imp().workspace_state.borrow_mut().applied_filter = current_scope;
    }

    /// Fade the scrollable workspace list out, swap the filter, then fade it back in.
    pub(super) fn animate_workspace_filter_change(&self) {
        let imp = self.imp();
        let filters_equal = {
            let ws = imp.workspace_state.borrow();
            ws.applied_filter == ws.current_scope
        };
        if imp.flags().workspace_filter_animation_active
            || imp.sections.borrow().is_empty()
            || filters_equal
        {
            return;
        }

        imp.update_flags(|flags| flags.workspace_filter_animation_active = true);
        imp.workspace_list_revealer.set_reveal_child(false);

        imp.workspace_filter_settle_timer.arm(
            self,
            Duration::from_millis(300),
            move |sidebar, _token| {
                let imp = sidebar.imp();
                let filters_equal = {
                    let ws = imp.workspace_state.borrow();
                    ws.applied_filter == ws.current_scope
                };
                if !imp.flags().workspace_filter_animation_active || filters_equal {
                    return;
                }

                // The revealer normally applies the filter from its
                // child-revealed notification. This timer is a safety net for
                // test/headless frame clocks where that notification may not
                // fire; a superseding re-arm drops the stale source instead of
                // relying on the boolean guard to neuter it.
                sidebar.apply_workspace_filter_visibility();
                imp.workspace_list_revealer.set_reveal_child(true);
                imp.update_flags(|flags| flags.workspace_filter_animation_active = false);
            },
        );
    }

    /// Notify the window that the current workspace scope changed.
    pub(super) fn notify_workspace_scope_changed(&self) {
        let scope = self.imp().workspace_state.borrow().current_scope.clone();
        self.emit_sidebar_event(super::callbacks::SidebarEvent::WorkspaceScopeChanged(scope));
    }

    /// Apply a selector-driven scope change, persist it, and refresh visible sections.
    pub(super) fn change_scope_from_selector(&self, scope: WorkspaceScope) {
        {
            let mut ws = self.imp().workspace_state.borrow_mut();
            ws.workspaces_file.set_current_scope(scope);
            let normalized_scope = ws.workspaces_file.current_scope();
            if ws.current_scope == normalized_scope {
                return;
            }
            ws.current_scope = normalized_scope;
        }
        self.animate_workspace_filter_change();
        self.persist();
        self.notify_workspace_scope_changed();
    }
}
