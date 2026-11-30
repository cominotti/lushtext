// SPDX-License-Identifier: GPL-3.0-or-later

//! Mounting restored pages, and settling which one the user ends up on.
//!
//! Everything here is widget work the admission half must not do: creating a tab
//! for one admitted descriptor, handing its planning terminal to the load
//! workflow, and choosing the selected page at the end without overriding an
//! intent the user expressed while the restore was still running.

use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk4::glib;
use gtk4::prelude::*;

use crate::ui::editor_page::LushtextEditorPage;
use lushtext_model::values::RestoreGeneration;

use super::admission::SessionRestoreRuntime;
use super::policy::{
    SessionRestoreAdmission, SessionRestoreAdmissionKind, SessionRestorePlanPermit,
};
use crate::ui::window::LushtextWindow;
use crate::ui::window::documents::RestoredDocumentOpen;

impl LushtextWindow {
    /// Mount one restored page for an admitted descriptor.
    ///
    /// Returning a permit means **no background planning was started** — the path
    /// already had a live page, or no page could be created at all — so the
    /// caller must release it after the current bounded turn instead of waiting
    /// for a terminal that will never arrive.
    pub(super) fn mount_restored_page(
        &self,
        generation: RestoreGeneration,
        admission: SessionRestoreAdmission,
    ) -> Option<SessionRestorePlanPermit> {
        let SessionRestoreAdmission { ordinal, kind } = admission;
        let _restore_guard = crate::ui::ReentrancyGuard::enter(
            || {
                self.imp()
                    .session
                    .update_flags(|f| f.applying_restore_selection = true);
            },
            || {
                self.imp()
                    .session
                    .update_flags(|f| f.applying_restore_selection = false);
            },
        );
        let (page, tab, is_untitled, inline_release) = match kind {
            SessionRestoreAdmissionKind::FileBacked { path, tab, permit } => {
                let window_weak = self.downgrade();
                // `load_file_async_with_planning_terminal` is the load workflow's own
                // entry point for exactly this: it guarantees the terminal fires once
                // on every path, including the ones that park or discard the request.
                let opened = self.open_document_from_session_restore(&path, move || {
                    if let Some(window) = window_weak.upgrade() {
                        window.release_session_restore_plan_permit(permit);
                    }
                });
                match opened {
                    RestoredDocumentOpen::StartedLoad(page) => (Some(page), tab, false, None),
                    RestoredDocumentOpen::AlreadyOpen(page) => {
                        (Some(page), tab, false, Some(permit))
                    }
                    RestoredDocumentOpen::NotOpened => (None, tab, false, Some(permit)),
                }
            }
            SessionRestoreAdmissionKind::Untitled { tab } => {
                self.new_tab();
                (self.imp().tab_view.selected_page(), tab, true, None)
            }
        };
        drop(_restore_guard);

        if let Some(page) = page {
            self.restore_tab_pinned_state(&page, tab.pinned);
            if let Some(editor) = page.child().downcast_ref::<LushtextEditorPage>() {
                editor.set_restore_position(
                    tab.cursor_line,
                    tab.cursor_col,
                    lushtext_model::values::LineIndex::from(tab.scroll_line),
                );
                if is_untitled && let Some(draft_id) = tab.draft_id.as_ref() {
                    editor.set_draft_id(draft_id.clone());
                    self.check_draft_by_id(editor, draft_id);
                }
            }
            self.imp().session.with_restore_runtime_mut(|runtime| {
                if runtime.policy.generation() == generation
                    && runtime.policy.requested_active_ordinal() == Some(ordinal)
                {
                    runtime.requested_page = Some(page.downgrade());
                }
            });
        }

        inline_release
    }
}

/// Select one page without letting restore look like user selection intent.
///
/// The `applying_restore_selection` flag is what keeps the selection generation
/// from advancing, so a restore-owned transient selection cannot be mistaken for
/// the user choosing a tab.
pub(super) fn apply_restore_selection(window: &LushtextWindow, page: &libadwaita::TabPage) {
    let _guard = crate::ui::ReentrancyGuard::enter(
        || {
            window
                .imp()
                .session
                .update_flags(|f| f.applying_restore_selection = true);
        },
        || {
            window
                .imp()
                .session
                .update_flags(|f| f.applying_restore_selection = false);
        },
    );
    window.imp().tab_view.set_selected_page(page);
}

/// Choose the final selected page as the generation reaches its terminal.
///
/// The precedence is deliberate and user-first: if the user selected a tab while
/// the restore was running, the selection generation has moved and **nothing
/// here overrides it**. Otherwise a pre-existing selection wins over the
/// persisted one, because the window already had a document the user was
/// looking at.
pub(super) fn settle_restore_selection(
    window: &LushtextWindow,
    runtime: &mut SessionRestoreRuntime,
) {
    let selection_intent_is_current =
        runtime.selection_generation == window.imp().session.flags().selection_generation;
    if !selection_intent_is_current {
        return;
    }

    if runtime.preserve_existing_selection {
        if let Some(page) = runtime
            .selected_before
            .as_ref()
            .and_then(glib::WeakRef::upgrade)
        {
            apply_restore_selection(window, &page);
        }
        return;
    }

    let Some(ordinal) = runtime.policy.requested_active_ordinal() else {
        return;
    };
    let requested = runtime
        .requested_page
        .as_ref()
        .and_then(glib::WeakRef::upgrade);
    if let Some(page) = requested {
        apply_restore_selection(window, &page);
    } else if window.imp().tab_view.n_pages() > 0 {
        let max_ordinal = window.imp().tab_view.n_pages().saturating_sub(1);
        // The requested ordinal can exceed what actually mounted — a descriptor
        // may have failed to open — so it is clamped rather than trusted.
        let clamped = i32::try_from(ordinal).unwrap_or(i32::MAX).min(max_ordinal);
        let page = window.imp().tab_view.nth_page(clamped);
        apply_restore_selection(window, &page);
    }
}
