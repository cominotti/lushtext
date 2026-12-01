// SPDX-License-Identifier: GPL-3.0-or-later

//! Document lifecycle and window chrome helpers for the main window.
//!
//! **This module carries no workflow role**, and that is its classification
//! rather than an omission. It is a **called presentation surface** of two
//! migrated rows that each record it as a neighbour they call and do not own:
//! `WFR-DOCUMENT-LOAD` (the `open_document*` family and the failed-placeholder
//! policy) and `WFR-DOCUMENT-SAVE` (`save_current`, `discard_changes`, and the
//! discard action's enablement). The tab-dependent refresh helpers
//! (`update_content_stack`, `refresh_status_bar`, `refresh_header_bar`,
//! `refresh_tab_model_projections`, `refresh_sidebar_file_row_states`) are shell
//! projection that every structural tab operation must pair with, per
//! `.agents/rules/widget-wiring.md`.
//!
//! **The close/delete half left in slot 7b.** `close_tab_for_path` now lives in
//! `ui/window/tab_strip/close_execution.rs`, which owns `WFR-TAB-STRIP`'s close
//! stage order and the single teardown terminal. Do not re-add a tab teardown
//! here: `close_page` is cancellable, and running teardown before the detach
//! terminal strands a cancelled tab's draft.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
#[cfg(feature = "test-utils")]
use std::sync::atomic::{AtomicU64, Ordering};

use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk_lush_tasks::spawn_blocking_then;
use gtk4::gio;
use gtk4::prelude::*;

use crate::config::keys;
use crate::ui::accessibility::AnnouncementLane;
use crate::ui::editor_page::{EditorLoadState, LushtextEditorPage};
use crate::ui::responsiveness_probe::PostOpenSpan;
use crate::ui::sidebar::seams::SidebarFileRowStateSnapshot;
use crate::ui::status_bar::MessageKind;
use lushtext_services::coordination::notifications::InlineActionNotification;
use lushtext_services::coordination::notifications::InlineAlertAction;
use lushtext_services::filesystem::metadata as fs_metadata;
use lushtext_services::persistence::draft_service::journal_core;
use lushtext_services::workspace::editorconfig;

use super::LushtextWindow;

#[cfg(feature = "test-utils")]
static CANONICAL_REFRESH_DELAY_MS: AtomicU64 = AtomicU64::new(0);

/// Configure an artificial canonical-refresh delay for window identity tests.
#[cfg(feature = "test-utils")]
pub fn set_canonical_refresh_delay_for_test(delay_ms: u64) {
    CANONICAL_REFRESH_DELAY_MS.store(delay_ms, Ordering::Release);
}

/// Return the key used for duplicate-tab bookkeeping.
///
/// The GTK thread uses the path spelling it already has; canonical filesystem
/// identity is reconciled later from the background load result.
pub(super) fn open_path_key(path: &Path) -> PathBuf {
    path.to_path_buf()
}

/// Source of a document-open request.
#[derive(Clone, Copy, Eq, PartialEq)]
enum OpenDocumentIntent {
    /// In-app navigation such as sidebar rows, command palette results, and
    /// recent-document activation.
    InApp,
    /// Desktop, CLI, or file-manager activation explicitly requesting a file.
    ExternalActivation,
    /// Startup session restore should reopen tabs without reshuffling recents.
    SessionRestore,
}

impl OpenDocumentIntent {
    fn records_recent(self) -> bool {
        !matches!(self, Self::SessionRestore)
    }

    fn bypasses_failed_placeholder(self) -> bool {
        matches!(self, Self::ExternalActivation)
    }
}

/// Outcome of opening a document page for session restore or interactive open.
pub(super) enum RestoredDocumentOpen {
    /// A new tab was appended and started an asynchronous file load.
    StartedLoad(libadwaita::TabPage),
    /// The file was already open in this window and selected synchronously.
    AlreadyOpen(libadwaita::TabPage),
    /// Opening was delegated to another window or did not open in this one.
    NotOpened,
}

impl RestoredDocumentOpen {
    fn is_opened(&self) -> bool {
        !matches!(self, Self::NotOpened)
    }
}

impl LushtextWindow {
    /// Return whether this page currently owns the selected tab.
    /// Before the window is mapped, keep only the selected tab's editor view
    /// laying out its document (`editor_page::view_attachment`); once mapped,
    /// each page's `map` and `unmap` decide.
    pub(super) fn follow_selection_in_unmapped_window(&self) {
        if self.is_mapped() {
            return;
        }
        let tab_view = &self.imp().tab_view;
        let selected = tab_view.selected_page();
        for index in 0..tab_view.n_pages() {
            let page = tab_view.nth_page(index);
            if let Some(editor) = page.child().downcast_ref::<LushtextEditorPage>() {
                editor.follow_unmapped_window_selection(selected.as_ref() == Some(&page));
            }
        }
    }

    pub(crate) fn is_selected_editor(&self, editor: &LushtextEditorPage) -> bool {
        self.imp().tab_view.selected_page().is_some_and(|page| {
            page.child().as_ptr() == editor.upcast_ref::<gtk4::Widget>().as_ptr()
        })
    }

    /// Saturating residency estimate for pages the live-memory policy protects.
    pub(crate) fn protected_editor_residency_bytes(&self) -> u64 {
        self.imp()
            .editor_memory
            .ledger
            .borrow()
            .protected_bytes()
            .as_bytes()
    }

    /// Speak a bounded workflow milestone through the shared status-bar target.
    pub(super) fn announce_workflow_update(
        &self,
        lane: AnnouncementLane,
        key: &str,
        message: &str,
    ) -> bool {
        self.imp()
            .status_bar
            .announce_workflow_update(lane, key, message)
    }

    /// Apply sidebar rename effects across tabs, sidecars, search indexes, and status.
    pub(super) fn handle_sidebar_file_renamed(&self, old_path: &Path, new_path: &Path) {
        self.update_tab_path(old_path, new_path);
        self.migrate_note_sidecars_after_rename(old_path, new_path);
        self.migrate_local_history_after_rename(old_path, new_path);
        self.imp()
            .command_palette
            .update_index_file_renamed(old_path, new_path);
        let name = new_path
            .file_name()
            .map_or_default(|n| n.to_string_lossy().into_owned());
        self.publish_status_message(&format!("Renamed to {name}"), MessageKind::Info);
    }

    /// Apply sidebar deletion effects across open tabs, palette index, and status.
    pub(super) fn handle_sidebar_file_deleted(&self, path: &Path) {
        self.close_tab_for_path(path);
        self.imp().command_palette.update_index_file_deleted(path);
        self.publish_status_message("Deleted", MessageKind::Info);
    }

    /// Apply sidebar creation effects by opening the new file and indexing it.
    pub(super) fn handle_sidebar_file_created(&self, path: &Path) {
        self.open_document(path);
        self.imp().command_palette.update_index_file_created(path);
    }

    /// Report an activation input that GTK could not expose as a local path.
    pub fn report_unsupported_open_file(&self, file: &gio::File) {
        let uri = file.uri();
        self.publish_status_message(
            &format!("Could not open {uri}: only local files are supported"),
            MessageKind::Error,
        );
        self.refresh_status_bar();
    }

    /// Open a file in a new tab, or focus the existing tab if already open.
    ///
    /// This remains the single authority for real document opening, so sidebar
    /// double-click, `Enter`, Save As handoff, and file-peek promotion all
    /// reuse the same duplicate-tab and editor-focus behavior.
    pub fn open_document(&self, path: &Path) {
        let _ = self.open_document_with_intent(path, OpenDocumentIntent::InApp);
    }

    /// Open a file requested by desktop, CLI, or file-manager activation.
    ///
    /// Unlike ordinary in-app opens, explicit activation bypasses failed
    /// placeholders for the same path so the requested file can load in a fresh
    /// selected tab while any recoverable failed buffer remains visible.
    ///
    /// Returns whether a page was added or selected in **this** window: not
    /// when the open waits for the startup gate, and not when another window
    /// owns the path and was presented instead.
    #[must_use = "whether the open added or selected a page in this window"]
    pub fn open_document_from_activation(&self, path: &Path) -> bool {
        if self.queue_activation_open_if_startup_pending(path) {
            return false;
        }
        self.open_document_with_intent(path, OpenDocumentIntent::ExternalActivation)
    }

    /// Open a file while restoring startup session state without updating recent history.
    pub(super) fn open_document_from_session_restore<F>(
        &self,
        path: &Path,
        on_planning_terminal: F,
    ) -> RestoredDocumentOpen
    where
        F: FnOnce() + 'static,
    {
        self.open_document_with_intent_and_planning_terminal(
            path,
            OpenDocumentIntent::SessionRestore,
            Some(Box::new(on_planning_terminal)),
        )
    }

    /// Exercise the session-restore open intent from the external widget harness.
    #[cfg(feature = "test-utils")]
    pub fn open_document_from_session_restore_for_test(&self, path: &Path) {
        let _ = self.open_document_from_session_restore(path, || {});
    }

    /// Open `path`; whether a page was added or selected in this window.
    fn open_document_with_intent(&self, path: &Path, intent: OpenDocumentIntent) -> bool {
        crate::ui::responsiveness_probe::span("open_document", || {
            self.open_document_with_intent_and_planning_terminal(path, intent, None)
                .is_opened()
        })
    }

    fn open_document_with_intent_and_planning_terminal(
        &self,
        path: &Path,
        intent: OpenDocumentIntent,
        planning_terminal: Option<Box<dyn FnOnce()>>,
    ) -> RestoredDocumentOpen {
        let _span = PostOpenSpan::begin("post_open_activation");
        let tab_view = &self.imp().tab_view;
        let key = open_path_key(path);
        if let Some(page) = self.find_open_document_page(&key, intent) {
            tab_view.set_selected_page(&page);
            if intent.records_recent()
                && let Some(editor) = page.child().downcast_ref::<LushtextEditorPage>()
            {
                self.record_recent_open_for_editor(editor, path);
            }
            return RestoredDocumentOpen::AlreadyOpen(page);
        }
        // The draft id derives from the path, so a second editor for a file
        // another window has open would share that window's draft: present
        // the owner's tab instead (`journal_core::draft_open_decision`).
        // Session restore runs in one window per process and is left to the
        // claim backstop, since its caller owns the page it returns.
        let other_owner = if intent == OpenDocumentIntent::SessionRestore {
            None
        } else {
            self.open_document_page_in_other_window(&key, intent)
        };
        let claim = if other_owner.is_some() {
            journal_core::DraftClaim::OtherWindow
        } else {
            journal_core::DraftClaim::Unclaimed
        };
        if let (journal_core::DraftOpenDecision::PresentOwner, Some((owner, page))) =
            (journal_core::draft_open_decision(claim), other_owner)
        {
            owner.imp().tab_view.set_selected_page(&page);
            owner.present();
            if intent.records_recent()
                && let Some(editor) = page.child().downcast_ref::<LushtextEditorPage>()
            {
                owner.record_recent_open_for_editor(editor, path);
            }
            return RestoredDocumentOpen::NotOpened;
        }

        self.imp().shell_runtime.borrow_mut().open_paths.insert(key);
        let editor_page = {
            let _span = PostOpenSpan::begin("post_open_editor_construct");
            LushtextEditorPage::new()
        };
        self.wire_info_bar(&editor_page);
        self.wire_note_callbacks(&editor_page);
        // EditorConfig is resolved by the load's planning worker and applied
        // before the first insert (`bound-post-open-settle`, D6.2).
        editor_page.set_file_path_for_pending_load(path);
        self.assign_draft_id(&editor_page);

        let page = tab_view.append(&editor_page);
        page.set_title(&editor_page.title());
        self.wire_modified_indicator(&page, &editor_page);
        self.wire_preview_projection(&page, &editor_page);
        self.configure_tab_page(&page);
        self.track_editor_memory(&editor_page);

        let window_weak = self.downgrade();
        let path_for_draft = path.to_path_buf();
        let path_for_recent = path.to_path_buf();
        let record_recent = intent.records_recent();
        let editor_weak = editor_page.downgrade();
        editor_page.connect_load_completed_once(move || {
            // The window the tab is in now: a tab moved to another window
            // mid-load completes there (`adopt_transferred_tab`).
            if let Some(editor) = editor_weak.upgrade()
                && let Some(window) = editor
                    .root()
                    .and_downcast::<Self>()
                    .or_else(|| window_weak.upgrade())
            {
                if record_recent {
                    window.record_recent_open_for_editor(&editor, &path_for_recent);
                }
                if window.close_loaded_canonical_duplicate(&editor) {
                    if !window.tab_projection_refresh_deferred() {
                        window.refresh_sidebar_file_row_states();
                        window.refresh_open_popover_rows();
                    }
                    return;
                }
                window.check_draft_on_open(&editor, &path_for_draft);
                if !window.tab_projection_refresh_deferred() {
                    window.refresh_sidebar_file_row_states();
                    window.refresh_open_popover_rows();
                    window.refresh_status_bar();
                }
                if record_recent {
                    let title = editor.title();
                    window.announce_workflow_update(
                        AnnouncementLane::StatusUpdate,
                        &format!("document-load:{title}"),
                        &format!("Loaded {title}"),
                    );
                }
            }
        });

        let window_weak = self.downgrade();
        let editor_weak = editor_page.downgrade();
        let page_weak = page.downgrade();
        let path_for_failure = path.to_path_buf();
        editor_page.connect_load_failed_once(move |error| {
            let Some(window) = window_weak.upgrade() else {
                return;
            };
            window.publish_status_message(
                &format!("Could not open {}: {error}", path_for_failure.display()),
                MessageKind::Error,
            );
            let Some(editor) = editor_weak.upgrade() else {
                if !window.tab_projection_refresh_deferred() {
                    window.reconcile_open_paths_from_tabs();
                    window.refresh_sidebar_file_row_states();
                    window.refresh_open_popover_rows();
                }
                return;
            };
            let first_open_failed = editor.load_state() == EditorLoadState::Failed;
            if !first_open_failed {
                if !window.tab_projection_refresh_deferred() {
                    window.refresh_header_bar();
                    window.refresh_status_bar();
                    window.refresh_sidebar_file_row_states();
                    window.refresh_open_popover_rows();
                }
                return;
            }
            if !window.tab_projection_refresh_deferred() {
                window.reconcile_open_paths_from_tabs();
            }
            window.apply_preloaded_draft_for_path(&editor, &path_for_failure);
            // A failed load can arrive after the user typed into the tab; keep
            // that buffer instead of demoting the page and rewriting its draft identity.
            if editor.is_modified() {
                if !window.tab_projection_refresh_deferred() {
                    window.refresh_header_bar();
                    window.refresh_status_bar();
                    window.refresh_sidebar_file_row_states();
                    window.refresh_open_popover_rows();
                }
                return;
            }
            if let Some(page) = page_weak.upgrade() {
                page.set_title(&editor.title());
            }
            if !window.tab_projection_refresh_deferred() {
                window.refresh_sidebar_file_row_states();
                window.refresh_open_popover_rows();
                window.refresh_header_bar();
                window.refresh_status_bar();
            }
        });

        tab_view.set_selected_page(&page);
        if !self.tab_projection_refresh_deferred() {
            self.update_content_stack();
            self.refresh_command_palette_sources();
            self.refresh_status_bar();
        }
        if let Some(callback) = planning_terminal {
            editor_page.load_file_async_with_planning_terminal(path, callback);
        } else {
            editor_page.load_file_async(path);
        }
        RestoredDocumentOpen::StartedLoad(page)
    }

    fn find_open_document_page(
        &self,
        key: &Path,
        intent: OpenDocumentIntent,
    ) -> Option<libadwaita::TabPage> {
        if !self.imp().shell_runtime.borrow().open_paths.contains(key) {
            return None;
        }

        let tab_view = &self.imp().tab_view;
        for i in 0..tab_view.n_pages() {
            let page = tab_view.nth_page(i);
            let child = page.child();
            let Some(editor) = child.downcast_ref::<LushtextEditorPage>() else {
                continue;
            };
            let matches_key = editor
                .file_path()
                .is_some_and(|editor_path| open_path_key(&editor_path) == key);
            if !matches_key {
                continue;
            }
            if intent.bypasses_failed_placeholder()
                && editor.load_state() == EditorLoadState::Failed
            {
                continue;
            }
            return Some(page);
        }
        None
    }

    /// Another window of the process with a tab for `key`, if any.
    fn open_document_page_in_other_window(
        &self,
        key: &Path,
        intent: OpenDocumentIntent,
    ) -> Option<(Self, libadwaita::TabPage)> {
        self.process_windows()
            .into_iter()
            .filter(|window| window != self)
            .find_map(|window| {
                let page = window.find_open_document_page(key, intent)?;
                Some((window, page))
            })
    }

    /// Close a just-loaded tab when another open tab already owns the same canonical file.
    ///
    /// Canonical path resolution happens in the background load service. This
    /// keeps desktop activation responsive on slow filesystems while preserving
    /// the "do not keep two tabs for the same real file" contract after load.
    fn close_loaded_canonical_duplicate(&self, editor: &LushtextEditorPage) -> bool {
        let Some(canonical_path) = editor.canonical_file_path() else {
            return false;
        };

        let tab_view = &self.imp().tab_view;
        let mut current_page = None;
        let mut existing_page = None;

        for i in 0..tab_view.n_pages() {
            let page = tab_view.nth_page(i);
            let child = page.child();
            let Some(candidate) = child.downcast_ref::<LushtextEditorPage>() else {
                continue;
            };
            if candidate.as_ptr() == editor.as_ptr() {
                current_page = Some(page);
                continue;
            }
            if candidate
                .canonical_file_path()
                .is_some_and(|candidate_path| candidate_path == canonical_path)
            {
                existing_page = Some(page);
            }
        }

        let (Some(current_page), Some(existing_page)) = (current_page, existing_page) else {
            self.imp()
                .shell_runtime
                .borrow_mut()
                .open_paths
                .insert(canonical_path);
            self.refresh_sidebar_file_row_states();
            self.refresh_open_popover_rows();
            return false;
        };

        self.imp()
            .shell_runtime
            .borrow_mut()
            .open_paths
            .insert(canonical_path);
        editor.imp().backing.borrow_mut().take_canonical_path();
        tab_view.set_selected_page(&existing_page);
        tab_view.close_page(&current_page);
        self.refresh_sidebar_file_row_states();
        self.refresh_open_popover_rows();
        true
    }

    /// Save the active tab's file. If untitled, shows Save As dialog.
    pub(super) fn save_current(&self) {
        let Some(editor) = self.active_editor() else {
            return;
        };
        if editor.file_path().is_none() {
            self.show_save_as_dialog();
            return;
        }
        // An unmodified Protected View document holds exactly the file's
        // text: Save has nothing to write (`long-line-protected-view` D9).
        if editor.is_protected_view() && !editor.is_modified() {
            return;
        }
        let window = self.clone();
        let editor_for_retry = editor.clone();
        let save_path = editor.file_path();
        let draft_id = editor.draft_id();
        editor.save_file_async(move |result| match result {
            Ok(()) => {
                if let Some(ref draft_id) = draft_id {
                    window.delete_draft_by_id(draft_id);
                }
                if let Some(ref path) = save_path {
                    let mut runtime = window.imp().shell_runtime.borrow_mut();
                    let open_paths = &mut runtime.open_paths;
                    open_paths.insert(open_path_key(path));
                    if let Some(canonical_path) = editor_for_retry.canonical_file_path() {
                        open_paths.insert(canonical_path);
                    }
                }
                window.reconcile_open_paths_from_tabs();
                window.refresh_sidebar_file_row_states();
                window.refresh_open_popover_rows();
                if let Some(editor) = window.active_editor() {
                    editor.set_draft_restored(false);
                    window.dismiss_editor_notifications(&editor);
                }
                window.publish_status_message("File saved", MessageKind::Info);
                window.announce_workflow_update(
                    AnnouncementLane::StatusUpdate,
                    "document-save",
                    "File saved",
                );
                window.refresh_status_bar();
            }
            Err(crate::ui::editor_page::EditorSaveError::LossyEncoding { preview, .. }) => {
                let window_for_retry = window.clone();
                window.confirm_lossy_save(&editor_for_retry, &preview, move || {
                    window_for_retry.save_current();
                });
            }
            Err(crate::ui::editor_page::EditorSaveError::DurabilityUnconfirmed {
                path,
                source,
            }) => {
                // The bytes are already at the destination, but the directory
                // fsync that proves the rename durable failed. Keep the document
                // modified (the Err path does this) and tell the user the change
                // is on disk yet unconfirmed, rather than implying it was lost.
                tracing::warn!(
                    "Saved {}, but durability sync failed: {source}",
                    path.display()
                );
                window.publish_status_message(
                    "Saved, but the change is not yet confirmed on disk — save again to retry",
                    MessageKind::Warning,
                );
                window.refresh_status_bar();
            }
            Err(e) => {
                tracing::error!("Failed to save: {}", e);
                window.publish_status_message(&format!("Save failed: {e}"), MessageKind::Error);
            }
        });
    }

    /// Discard unsaved changes and reload the file from disk.
    /// Shows a confirmation dialog before proceeding.
    pub(super) fn discard_changes(&self) {
        let Some(editor) = self.active_editor() else {
            return;
        };
        let Some(path) = editor.file_path() else {
            return;
        };
        if !editor.is_modified() {
            return;
        }
        let window_weak = self.downgrade();
        let editor_weak = editor.downgrade();
        self.show_discard_changes_dialog(&editor.title(), move |confirmed| {
            if !confirmed {
                return;
            }
            let Some(editor) = editor_weak.upgrade() else {
                return;
            };
            if let Some(window) = window_weak.upgrade() {
                if let Some(draft_id) = editor.draft_id() {
                    window.delete_draft_by_id(&draft_id);
                } else {
                    window.delete_draft_for_path(&path);
                }
            }
            editor.set_draft_restored(false);
            if let Some(window) = window_weak.upgrade() {
                window.dismiss_editor_notifications(&editor);
            }
            editor.reload_preserving_position(&path);
        });
    }

    /// Update the enabled state of the discard-changes action based on the
    /// active tab's modified state and whether it has a backing file.
    pub(super) fn update_discard_action(&self) {
        if let Some(action) = self.lookup_action("discard-changes")
            && let Some(simple) = action.downcast_ref::<gio::SimpleAction>()
        {
            let enabled = self
                .active_editor()
                .is_some_and(|e| e.is_modified() && e.file_path().is_some());
            simple.set_enabled(enabled);
        }
    }

    /// Adopt a tab another window transferred into this one: the wiring and
    /// bookkeeping `open_document` and `new_tab` give a page they create.
    /// The source window kept the editor's load and file monitor running.
    pub(super) fn adopt_transferred_tab(
        &self,
        page: &libadwaita::TabPage,
        editor: &LushtextEditorPage,
    ) {
        if let Some(path) = editor.file_path() {
            let mut runtime = self.imp().shell_runtime.borrow_mut();
            let paths = &mut runtime.open_paths;
            paths.insert(open_path_key(&path));
            if let Some(canonical_path) = editor.canonical_file_path() {
                paths.insert(canonical_path);
            }
        }
        self.wire_info_bar(editor);
        self.wire_note_callbacks(editor);
        self.wire_modified_indicator(page, editor);
        self.wire_preview_projection(page, editor);
        self.configure_tab_page(page);
        self.track_editor_memory(editor);
        if !self.tab_projection_refresh_deferred() {
            self.refresh_tab_model_projections();
        }
        self.save_session_debounced();
    }

    /// Create a new untitled tab.
    pub fn new_tab(&self) {
        let editor_page = LushtextEditorPage::new();
        self.assign_draft_id(&editor_page);
        let page = self.imp().tab_view.append(&editor_page);
        page.set_title("Untitled");
        self.wire_modified_indicator(&page, &editor_page);
        self.wire_preview_projection(&page, &editor_page);
        self.wire_info_bar(&editor_page);
        self.configure_tab_page(&page);
        self.track_editor_memory(&editor_page);
        self.imp().tab_view.set_selected_page(&page);
        self.exit_preview_only_mode_now();
        if !self.tab_projection_refresh_deferred() {
            self.update_content_stack();
            self.refresh_sidebar_file_row_states();
            self.refresh_open_popover_rows();
            self.refresh_status_bar();
        }
    }

    /// Connect a buffer's modified-changed signal to update the tab title
    /// and header bar.
    fn wire_modified_indicator(&self, page: &libadwaita::TabPage, editor: &LushtextEditorPage) {
        let buffer = editor.buffer();
        // Buffer signals stay connected until the editor is rewired or dropped.
        // Clearing the group disconnects stale closures before attaching new
        // tab-title and draft-dirty listeners to the same buffer.
        editor.imp().document_buffer_signals.clear();
        let page_weak = page.downgrade();
        let window_weak = self.downgrade();
        let handler_id = buffer.connect_modified_changed(move |buf| {
            let (Some(window), Some(page)) = (window_weak.upgrade(), page_weak.upgrade()) else {
                return;
            };
            let Some(editor) = page.child().downcast::<LushtextEditorPage>().ok() else {
                return;
            };
            if editor.load_projection_suspended() {
                return;
            }
            window.project_modified_indicator(&page, &editor);
            if buf.is_modified() {
                window.note_draft_owed(&editor);
            }
        });
        editor
            .imp()
            .document_buffer_signals
            .track(&buffer, handler_id);

        let window_weak = self.downgrade();
        let page_weak = page.downgrade();
        let changed_handler_id = buffer.connect_changed(move |_| {
            let (Some(window), Some(page)) = (window_weak.upgrade(), page_weak.upgrade()) else {
                return;
            };
            let Some(editor) = page.child().downcast::<LushtextEditorPage>().ok() else {
                return;
            };
            if editor.load_projection_suspended() {
                return;
            }
            window.note_draft_owed(&editor);
            if window.imp().tab_view.selected_page().as_ref() == Some(&page) {
                window.refresh_preview_debounced();
            }
        });
        editor
            .imp()
            .document_buffer_signals
            .track(&buffer, changed_handler_id);
    }

    /// Project an editor's modified flag onto its tab: the "•" title and, for
    /// the selected tab, the header bar and the discard action.
    ///
    /// The buffer's `modified-changed` handler runs it. A whole-buffer
    /// replacement suspends that handler, and GTK sets the flag on the
    /// replacement's first delete or insert, so the terminal's own
    /// `set_modified(true)` emits nothing: a replacement into a clean tab
    /// calls [`Self::reproject_modified_indicator`] instead.
    fn project_modified_indicator(&self, page: &libadwaita::TabPage, editor: &LushtextEditorPage) {
        let name = editor.title();
        if editor.is_modified() {
            page.set_title(&format!("• {name}"));
        } else {
            page.set_title(&name);
        }
        if self.imp().tab_view.selected_page().as_ref() == Some(page) {
            self.refresh_header_bar();
            self.update_discard_action();
        }
    }

    /// Re-project the modified indicator of `editor`'s tab after a
    /// whole-buffer replacement terminal, through the handler's own code.
    pub(in crate::ui::window) fn reproject_modified_indicator(&self, editor: &LushtextEditorPage) {
        let tab_view = &self.imp().tab_view;
        let page = (0..tab_view.n_pages())
            .map(|index| tab_view.nth_page(index))
            .find(|page| page.child() == *editor.upcast_ref::<gtk4::Widget>());
        if let Some(page) = page {
            self.project_modified_indicator(&page, editor);
        }
    }

    /// Refresh the Markdown preview when this tab republishes its content.
    ///
    /// The buffer `changed` handler above stands down while an installation
    /// suspends projections, so the preview would otherwise keep whatever it
    /// rendered at tab-selection time. For when the hook fires, see
    /// [`LushtextEditorPage::connect_content_republished`]. Only the selected
    /// tab re-renders, and a deferred tab-projection batch is left to its own
    /// terminal rebuild, which refreshes the preview once.
    fn wire_preview_projection(&self, page: &libadwaita::TabPage, editor: &LushtextEditorPage) {
        let window_weak = self.downgrade();
        let page_weak = page.downgrade();
        let editor_weak = editor.downgrade();
        editor.connect_content_republished(move || {
            let (Some(window), Some(page)) = (window_weak.upgrade(), page_weak.upgrade()) else {
                return;
            };
            // Open and Replace in Editor waits for this terminal (design D7).
            if let Some(editor) = editor_weak.upgrade() {
                window.resume_pending_editor_replace(&editor);
            }
            if window.imp().tab_view.selected_page().as_ref() != Some(&page)
                || window.tab_projection_refresh_deferred()
            {
                return;
            }
            window.refresh_preview();
        });
    }

    /// Wire inline alert button callbacks for a newly created editor page.
    fn wire_info_bar(&self, editor: &LushtextEditorPage) {
        let window_weak = self.downgrade();
        let editor_weak = editor.downgrade();
        editor.connect_inline_notification(move |notification: InlineActionNotification| {
            if let Some(window) = window_weak.upgrade()
                && let Some(editor) = editor_weak.upgrade()
            {
                window.publish_editor_inline_notification(&editor, notification);
            }
        });
        let window_weak = self.downgrade();
        let editor_weak = editor.downgrade();
        editor.connect_inline_notification_load_settled(move |superseded| {
            let (Some(window), Some(editor)) = (window_weak.upgrade(), editor_weak.upgrade())
            else {
                return false;
            };
            window.settle_editor_inline_notification_after_load(&editor, superseded)
        });

        let editor_weak = editor.downgrade();
        let window_weak = self.downgrade();
        editor.info_bar().connect_action(move |action| {
            let Some(window) = window_weak.upgrade() else {
                return;
            };
            match action {
                InlineAlertAction::Retry => {
                    if let Some(editor) = editor_weak.upgrade() {
                        window.dismiss_editor_notifications(&editor);
                        if let Some(ref path) = editor.file_path() {
                            editor.load_file_async(path);
                        }
                    }
                }
                InlineAlertAction::Primary => {
                    let Some(editor) = editor_weak.upgrade() else {
                        return;
                    };
                    match editor.pending_warning_action() {
                        Some(
                            crate::ui::editor_page::PendingWarningAction::NormalizeLineEndings,
                        ) => {
                            window.show_line_ending_controls_dialog();
                            return;
                        }
                        Some(
                            crate::ui::editor_page::PendingWarningAction::UndoLocalHistoryRestore,
                        ) => {
                            window.undo_local_history_restore(&editor);
                            return;
                        }
                        Some(crate::ui::editor_page::PendingWarningAction::InspectLine) => {
                            editor.open_line_inspector_at_viewport();
                            return;
                        }
                        Some(crate::ui::editor_page::PendingWarningAction::UndoProtectedEntry) => {
                            if editor.undo_protected_entry() {
                                window.dismiss_editor_notifications(&editor);
                            }
                            return;
                        }
                        Some(crate::ui::editor_page::PendingWarningAction::ShowLocalHistory) => {
                            window.dismiss_editor_notifications(&editor);
                            if let Some(path) = editor.file_path() {
                                window.show_local_history_for_path(&path);
                            }
                            return;
                        }
                        None => {}
                    }
                    if editor.is_draft_restored() {
                        if let Some(draft_id) = editor.draft_id() {
                            window.delete_draft_by_id(&draft_id);
                        } else if let Some(ref path) = editor.file_path() {
                            window.delete_draft_for_path(path);
                        }
                        editor.set_draft_restored(false);
                    }
                    window.dismiss_editor_notifications(&editor);
                    if let Some(ref path) = editor.file_path() {
                        editor.reload_preserving_position(path);
                    }
                }
                InlineAlertAction::Secondary => {
                    window.save_current();
                }
                InlineAlertAction::Dismiss => {
                    if let Some(editor) = editor_weak.upgrade() {
                        window.dismiss_editor_notifications(&editor);
                    }
                }
            }
        });
    }

    /// Switch the content stack and tab-strip chrome between tabbed and empty states.
    ///
    /// This also enables/disables actions that require an active tab.
    pub(super) fn update_content_stack(&self) {
        let imp = self.imp();
        let has_tabs = imp.tab_view.n_pages() > 0;
        self.sync_tab_bar_visibility();
        if has_tabs {
            imp.content_stack.set_visible_child_name("tabs");
        } else {
            imp.content_stack.set_visible_child_name("empty");
            if imp.preview().is_preview_only() {
                self.exit_preview_only_mode_now();
            }
        }

        for name in [
            "begin-search",
            "set-search-query",
            "begin-replace",
            "next-match",
            "prev-match",
            "toggle-bookmark",
            "inspect-line",
            "copy-whole-line",
            "edit-bookmark-label",
            "next-bookmark",
            "prev-bookmark",
            "save",
            "save-as",
            "show-local-history",
            "close-tab",
            "select-tab",
            "discard-changes",
            "print",
            "toggle-preview-pane",
            "set-preview-pane-visible",
            "toggle-preview-mode",
            "set-preview-mode",
        ] {
            if let Some(action) = self.lookup_action(name)
                && let Some(simple) = action.downcast_ref::<gio::SimpleAction>()
            {
                simple.set_enabled(has_tabs);
            }
        }

        self.update_search_navigation_actions();
    }

    /// Keep the tab strip visible only for normal-mode windows with real tab
    /// targets, or with activation opens queued that will add one: those are
    /// admitted after the first frame (window composition, design D5), and the
    /// strip must not appear a frame later and move the content below it.
    pub(super) fn sync_tab_bar_visibility(&self) {
        let imp = self.imp();
        let has_tabs = imp.tab_view.n_pages() > 0 || self.composition_activation_adds_pages();
        imp.tab_bar
            .set_visible(has_tabs && !self.is_focus_mode_active());
    }

    /// Enable or disable the F4/Shift+F4 search navigation actions.
    pub fn update_search_navigation_actions(&self) {
        let imp = self.imp();
        let enabled = imp.tab_view.n_pages() > 0
            && imp.search_panel_revealer.reveals_child()
            && imp.search_panel.has_results();

        for name in ["search-next-match", "search-prev-match"] {
            if let Some(action) = self.lookup_action(name)
                && let Some(simple) = action.downcast_ref::<gio::SimpleAction>()
            {
                simple.set_enabled(enabled);
            }
        }
    }

    /// Refresh the status bar and header bar for the active tab.
    pub(crate) fn refresh_status_bar(&self) {
        let imp = self.imp();
        let editor = self.active_editor();
        imp.properties_panel.set_active_editor(editor.as_ref());
        if let Some(e) = &editor {
            imp.status_bar.set_metadata_visible(true);
            let ec_active = !e.formatting_overrides().is_empty()
                && imp.settings.boolean(keys::USE_EDITORCONFIG);
            imp.status_bar.set_editorconfig_active(ec_active);
            imp.status_bar
                .set_encoding_label(e.opened_encoding().label());
            let line_ending_label = if e.detected_line_ending().is_mixed() {
                "Mixed"
            } else {
                e.save_line_ending().label()
            };
            imp.status_bar.set_line_ending_label(line_ending_label);
            self.sync_zoom_status_for_tabs(true);
        } else {
            imp.status_bar.set_metadata_visible(false);
            imp.status_bar.set_editorconfig_active(false);
            self.sync_zoom_status_for_tabs(false);
        }
        self.refresh_header_bar_with(editor.as_ref());
        self.update_discard_action();
        self.update_local_history_action();
        self.refresh_notes_menu_state();
    }

    /// Update the header bar title/subtitle to reflect the given editor.
    pub(super) fn refresh_header_bar(&self) {
        self.refresh_header_bar_with(self.active_editor().as_ref());
    }

    fn refresh_header_bar_with(&self, editor: Option<&LushtextEditorPage>) {
        let title_widget = &self.imp().title_widget;
        if let Some(editor) = editor {
            let name = editor.title();
            let title = if editor.is_modified() {
                format!("• {name}")
            } else {
                name
            };
            title_widget.set_title(&title);
            let subtitle = editor
                .file_path()
                .map_or_default(|p| p.display().to_string());
            title_widget.set_subtitle(&subtitle);
        } else {
            title_widget.set_title("LushText");
            title_widget.set_subtitle("");
        }
    }

    /// Resolve EditorConfig overrides for a file on a background thread
    /// and apply them to the editor page when done.
    pub(super) fn resolve_editorconfig_for_editor(&self, editor: &LushtextEditorPage, path: &Path) {
        if !self.imp().settings.boolean(keys::USE_EDITORCONFIG) {
            return;
        }
        let path = path.to_path_buf();
        let window_weak = self.downgrade();
        spawn_blocking_then(
            editor.clone(),
            move || editorconfig::resolve_for_path(&path),
            move |editor, overrides| {
                editor.apply_editorconfig_overrides(overrides);
                if let Some(window) = window_weak.upgrade()
                    && window
                        .active_editor()
                        .as_ref()
                        .is_some_and(|active| active.as_ptr() == editor.as_ptr())
                {
                    window.refresh_status_bar();
                }
            },
        );
    }

    /// Handle the `use-editorconfig` GSettings toggle changing.
    pub(super) fn on_use_editorconfig_changed(&self, enabled: bool) {
        let tab_view = &self.imp().tab_view;
        for i in 0..tab_view.n_pages() {
            let page = tab_view.nth_page(i);
            if let Some(editor) = page.child().downcast_ref::<LushtextEditorPage>() {
                if enabled {
                    if let Some(path) = editor.file_path() {
                        self.resolve_editorconfig_for_editor(editor, &path);
                    }
                } else {
                    editor.clear_editorconfig_overrides();
                }
            }
        }
        self.refresh_status_bar();
    }

    /// Get the currently active editor page, if any.
    pub(crate) fn active_editor(&self) -> Option<LushtextEditorPage> {
        self.imp()
            .tab_view
            .selected_page()
            .and_then(|page| page.child().downcast::<LushtextEditorPage>().ok())
    }

    /// Every editor page currently open in the window shell, in tab order.
    ///
    /// The window owns its `AdwTabView`, so callers outside `ui/window/` that need
    /// to inspect all open documents ask for this rather than reaching into
    /// `imp().tab_view` themselves. Pages whose child is not an editor are skipped,
    /// which is the same tolerance every open-coded enumeration applied.
    pub(crate) fn open_editors(&self) -> Vec<LushtextEditorPage> {
        let tab_view = &self.imp().tab_view;
        let count = tab_view.n_pages();
        let mut editors = Vec::with_capacity(usize::try_from(count).unwrap_or(0));
        for index in 0..count {
            if let Ok(editor) = tab_view
                .nth_page(index)
                .child()
                .downcast::<LushtextEditorPage>()
            {
                editors.push(editor);
            }
        }
        editors
    }

    /// Whether `editor` is the tab currently selected in the window shell.
    #[must_use]
    pub(crate) fn is_active_editor(&self, editor: &LushtextEditorPage) -> bool {
        self.active_editor()
            .as_ref()
            .is_some_and(|active| active.as_ptr() == editor.as_ptr())
    }

    /// Whether `editor` is still mounted as an open tab in this window.
    pub(crate) fn contains_editor(&self, editor: &LushtextEditorPage) -> bool {
        let tab_view = &self.imp().tab_view;
        (0..tab_view.n_pages()).any(|index| {
            tab_view
                .nth_page(index)
                .child()
                .downcast_ref::<LushtextEditorPage>()
                .is_some_and(|candidate| candidate.as_ptr() == editor.as_ptr())
        })
    }

    /// Return file identities owned by mounted file-backed editor tabs.
    ///
    /// This is the source of truth for visible UI state. The `open_paths` cache
    /// can be ahead or behind during close/detach and async path refreshes, but
    /// mounted tabs tell the Open popover which files are truly open now.
    pub(super) fn current_open_document_identities(&self) -> HashSet<PathBuf> {
        let tab_view = &self.imp().tab_view;
        let mut identities = HashSet::new();
        for index in 0..tab_view.n_pages() {
            let page = tab_view.nth_page(index);
            let child = page.child();
            let Some(editor) = child.downcast_ref::<LushtextEditorPage>() else {
                continue;
            };
            collect_open_document_identities(&mut identities, editor);
        }
        identities
    }

    /// Rebuild duplicate-detection bookkeeping from the mounted tab model.
    ///
    /// The cache keeps `open_document()` fast, but tab close, Save As, failed
    /// loads, and delayed canonical probes can leave stale identities behind.
    /// Scrubbing from live tabs keeps future duplicate checks healthy without
    /// making the cache the Open popover's visibility source of truth.
    pub(super) fn reconcile_open_paths_from_tabs(&self) {
        let identities = self.current_open_document_identities();
        self.imp().shell_runtime.borrow_mut().open_paths = identities;
    }

    /// Temporarily coalesce tab-model projection refreshes during tab storms.
    pub(super) fn begin_tab_projection_refresh_batch(&self) {
        self.imp().update_shell_flags(|flags| {
            flags.tab_projection_refresh_defer_depth =
                flags.tab_projection_refresh_defer_depth.saturating_add(1);
        });
    }

    /// End a coalesced tab-model refresh and rebuild derived state once.
    pub(super) fn end_tab_projection_refresh_batch(&self) {
        self.release_tab_projection_refresh_batch(true);
    }

    /// Release one projection deferral without publishing during teardown.
    pub(super) fn cancel_tab_projection_refresh_batch(&self) {
        self.release_tab_projection_refresh_batch(false);
    }

    pub(super) fn release_tab_projection_refresh_batch(&self, publish: bool) {
        let finish_at_zero = self.imp().update_shell_flags(|flags| {
            let depth = flags.tab_projection_refresh_defer_depth;
            debug_assert!(depth > 0, "tab projection refresh batch underflow");
            if depth <= 1 {
                flags.tab_projection_refresh_defer_depth = 0;
                true
            } else {
                flags.tab_projection_refresh_defer_depth = depth - 1;
                false
            }
        });
        if finish_at_zero {
            if publish {
                self.refresh_tab_model_projections();
            } else {
                // No terminal publish follows: a tab-overflow reconcile that
                // waited for this batch resumes now.
                self.resume_tab_overflow_after_unpublished_batch();
            }
        }
    }

    /// Whether tab-count notifications should leave derived projections deferred.
    pub(super) fn tab_projection_refresh_deferred(&self) -> bool {
        self.imp().shell_flags().tab_projection_refresh_defer_depth > 0
    }

    /// Rebuild all window projections that derive from the mounted tab model.
    pub(super) fn refresh_tab_model_projections(&self) {
        self.imp().session.update_flags(|f| {
            f.tab_projection_publications = f.tab_projection_publications.saturating_add(1);
        });
        self.reconcile_open_paths_from_tabs();
        self.update_content_stack();
        self.refresh_command_palette_sources();
        self.refresh_selected_tab_model_projections();
        self.schedule_tab_overflow_reconcile();
    }

    /// Publish projections and policies derived from the selected tab once.
    pub(super) fn refresh_selected_tab_model_projections(&self) {
        self.refresh_sidebar_file_row_states();
        self.refresh_open_popover_rows();
        self.refresh_status_bar();
        // Stamp recency before reload/evaluation so a newly active tab
        // invalidates any earlier LRU candidate.
        if let Some(editor) = self.active_editor() {
            self.mark_editor_memory_accessed(&editor);
        }
        // `reload_if_evicted` must run before `refresh_preview`: its load
        // request sets `Loading` synchronously, which is what sends a
        // re-selected evicted tab to the preview's preparing placeholder
        // instead of an empty render.
        self.reload_if_evicted();
        self.maybe_evict_background_tabs();
        self.save_session_debounced();
        self.refresh_preview();
        // The selected tab decides which alert is perceivable, so a selection
        // change re-projects: a background tab's alert is announced the first
        // time its tab is selected.
        self.render_notifications();
        self.apply_focus_mode_to_editors();
        if let Some(editor) = self.active_editor() {
            editor.refresh_minimap();
            // A background tab's reduced-features notice is announced the
            // first time its tab is selected.
            editor.flush_reduced_features_notice();
        }
    }

    /// Refresh sidebar file-row markers from the current file-backed tabs.
    pub(super) fn refresh_sidebar_file_row_states(&self) {
        let tab_view = &self.imp().tab_view;
        let selected_page = tab_view.selected_page();
        let mut open_identities = HashSet::new();
        let mut active_identities = HashSet::new();

        for index in 0..tab_view.n_pages() {
            let page = tab_view.nth_page(index);
            let child = page.child();
            let Some(editor) = child.downcast_ref::<LushtextEditorPage>() else {
                continue;
            };
            collect_open_document_identities(&mut open_identities, editor);
            if selected_page.as_ref() == Some(&page) {
                collect_open_document_identities(&mut active_identities, editor);
            }
        }

        self.imp().sidebar.set_file_row_state_snapshot(
            SidebarFileRowStateSnapshot::from_identities(open_identities, active_identities),
        );
    }

    /// Update the file path and title for any tab matching `old_path`.
    /// For directory renames, rewrites paths of all files inside the directory.
    pub fn update_tab_path(&self, old_path: &Path, new_path: &Path) {
        let tab_view = &self.imp().tab_view;
        for i in 0..tab_view.n_pages() {
            let page = tab_view.nth_page(i);
            if let Some(editor) = page.child().downcast_ref::<LushtextEditorPage>() {
                let Some(ep) = editor.file_path() else {
                    continue;
                };
                let updated = if ep.as_path() == old_path {
                    new_path.to_path_buf()
                } else if let Ok(suffix) = ep.strip_prefix(old_path) {
                    new_path.join(suffix)
                } else {
                    continue;
                };

                let mut runtime = self.imp().shell_runtime.borrow_mut();
                let paths = &mut runtime.open_paths;
                paths.remove(ep.as_path());
                paths.remove(&open_path_key(&ep));
                if let Some(canonical_path) = editor.canonical_file_path() {
                    paths.remove(&canonical_path);
                }
                paths.insert(open_path_key(&updated));
                drop(runtime);
                editor.set_file_path(&updated);
                // Re-stamp the draft journal against the new identity.
                //
                // A settled autosave has already cleared `draft_dirty`, so without this
                // the persisted `DraftEntry` keeps `original_path` pointing at a path
                // that no longer exists. On the next launch the restore resolves it to
                // `Skip(Unavailable)` — the one arm with neither a notification nor a
                // restore — so the user's unsaved edits sit in an on-disk body no
                // surface ever offers.
                //
                // **Gated on `is_modified()`, and the gate is load-bearing.** Autosave
                // eligibility already requires `is_modified()`, so a clean tab would
                // never become a candidate, `set_draft_dirty(false)` would never run,
                // and the flag would latch `true` forever. The buffer's own
                // `connect_changed` decides whether to schedule the **750 ms
                // first-dirty** autosave from `!draft_dirty()`, so a latched flag would
                // silently downgrade that tab's first durable draft to the 5 s tick —
                // losing exactly the edits the fast path exists to capture.
                if editor.is_modified() {
                    editor.set_draft_dirty(true);
                }
                self.refresh_canonical_path_after_rename(editor, &updated);
                page.set_title(&editor.title());
            }
        }
        self.reconcile_open_paths_from_tabs();
        self.refresh_sidebar_file_row_states();
        self.refresh_open_popover_rows();
        self.refresh_header_bar();
        self.refresh_command_palette_sources();
        self.refresh_status_bar();
    }

    pub(super) fn refresh_canonical_path_after_rename(
        &self,
        editor: &LushtextEditorPage,
        updated: &Path,
    ) {
        let updated_for_probe = updated.to_path_buf();
        let updated_for_apply = updated.to_path_buf();
        let editor_weak = editor.downgrade();
        spawn_blocking_then(
            self.clone(),
            move || {
                delay_canonical_refresh_for_test();
                fs_metadata::canonical_path(&updated_for_probe).ok()
            },
            move |window, canonical| {
                let Some(canonical) = canonical else {
                    return;
                };
                let Some(editor) = editor_weak.upgrade() else {
                    return;
                };
                if !window.contains_editor(&editor)
                    || editor.file_path().as_deref() != Some(updated_for_apply.as_path())
                {
                    return;
                }
                window
                    .imp()
                    .shell_runtime
                    .borrow_mut()
                    .open_paths
                    .insert(canonical.clone());
                // Re-stating an identity the editor already holds must not
                // advance it. A Save As adopts the canonical target its write
                // resolved, so this refresh usually confirms it; advancing the
                // path generation anyway made a save queued in between (a
                // second Save As, or Ctrl+S) complete stale, its written bytes
                // reported as not saved and the tab left modified.
                if editor.canonical_file_path().as_deref() != Some(canonical.as_path()) {
                    editor.set_file_path_with_canonical(&updated_for_apply, Some(canonical));
                }
                window.reconcile_open_paths_from_tabs();
                window.refresh_sidebar_file_row_states();
                window.refresh_open_popover_rows();
            },
        );
    }
}

fn collect_open_document_identities(
    identities: &mut HashSet<PathBuf>,
    editor: &LushtextEditorPage,
) {
    if let Some(path) = editor.file_path() {
        identities.insert(open_path_key(&path));
    }
    if let Some(canonical_path) = editor.canonical_file_path() {
        identities.insert(canonical_path);
    }
}

fn delay_canonical_refresh_for_test() {
    #[cfg(feature = "test-utils")]
    {
        let delay_ms = CANONICAL_REFRESH_DELAY_MS.load(Ordering::Acquire);
        if delay_ms > 0 {
            std::thread::sleep(std::time::Duration::from_millis(delay_ms));
        }
    }
}
