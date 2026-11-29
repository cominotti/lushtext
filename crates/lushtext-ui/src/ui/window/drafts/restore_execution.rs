// SPDX-License-Identifier: GPL-3.0-or-later

//! Installing a recovered draft back into the user's buffer.
//!
//! Stage-order-qualified `restore_execution` because this workflow owns **two**
//! execution-shaped coordination jobs — restoring, and the autosave/close write
//! pipelines — and both are new here, so neither is a stable sibling renamed for
//! symmetry.
//!
//! Every path through this module validates
//! `draft_restore_is_current(ticket, facts)` **again** immediately before it
//! publishes, not only when the worker returns: the bounded buffer replacement
//! that installs the body spans main-loop turns, and a tab that was reopened,
//! renamed, or edited in between must not receive a stale recovery body.
//!
//! The replacement suspends the buffer handlers that draw the "•" title and
//! mark the tab draft-dirty, so both terminals re-project the modified
//! indicator. Only the set-aside open owes a draft (`note_draft_owed`): a
//! startup-recovered body is the draft itself, and marking it would rewrite
//! every recovered draft on the first tick (`restore-main-ci` D1).

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk4::glib;
use gtk4::prelude::*;

use crate::ui::editor_page::{
    BufferReplacementOutcome, BufferReplacementRequest, BufferReplacementTicket,
    BufferReplacementWorkflow, InlineAlertLifetime, LushtextEditorPage,
};
use lushtext_model::persistence::draft::{
    FileDraftRestoreSkip, PreloadedDraftSkip, StaleDraftPreservation,
};
use lushtext_model::values::BufferReplacementGeneration;
use lushtext_services::coordination::notifications::{
    InlineActionNotification, InlineNotificationStyle,
};
use lushtext_services::persistence::draft_service;
use lushtext_services::persistence::draft_service::journal_core::{self, RestoreEnding};

use super::policy;
use super::seams::{
    DraftRestoreTicket, DraftRestoreTracking, GuardedDraftRestoreResolution,
    GuardedPreloadedDraftRestore,
};
use crate::ui::window::LushtextWindow;

impl LushtextWindow {
    /// Load draft content for an untitled tab by draft ID.
    pub fn check_draft_by_id(
        &self,
        editor: &LushtextEditorPage,
        draft_id: &lushtext_model::values::DraftId,
    ) {
        let entry = self.draft_manifest_entry(draft_id);

        let Some(entry) = entry else {
            return;
        };

        if let Some(preloaded) = self.take_preloaded_draft(draft_id) {
            match preloaded {
                GuardedPreloadedDraftRestore::Content(draft_content, profile) => {
                    self.note_draft_restore_started();
                    self.apply_draft(
                        &DraftRestoreTicket::capture(editor, entry),
                        draft_content,
                        *profile,
                        DraftRestoreTracking::Ordinary,
                    );
                }
                GuardedPreloadedDraftRestore::Compact(PreloadedDraftSkip::StaleFile(_)) => {
                    tracing::warn!(
                        "Untitled draft {draft_id} unexpectedly carried a stale file warning"
                    );
                }
                GuardedPreloadedDraftRestore::Compact(PreloadedDraftSkip::Oversized) => {
                    Self::show_oversized_draft_skipped(editor);
                    // Never applied, so the next autosave would overwrite it.
                    self.dispose_unapplied_restore(RestoreEnding::Oversized, entry);
                }
                GuardedPreloadedDraftRestore::Compact(PreloadedDraftSkip::LazyAggregateBudget) => {
                    self.queue_lazy_draft_restore(editor, entry);
                }
            }
            return;
        }

        self.queue_lazy_draft_restore(editor, entry);
    }

    /// Check whether a file-backed editor has restored draft content available.
    pub fn check_draft_on_open(&self, editor: &LushtextEditorPage, path: &Path) {
        // A draft another window of the process owns stays that window's: a
        // second copy restored here would be edited and written separately.
        let draft_id = draft_service::draft_id_for_path(path);
        if !journal_core::window_may_journal_draft(self.claim_draft_id(&draft_id)) {
            self.report_draft_claim_hold(&draft_id, editor);
            return;
        }
        if self.apply_preloaded_draft_for_path(editor, path) {
            return;
        }

        let draft_entry = self
            .imp()
            .drafts
            .manifest
            .borrow()
            .find_by_path(path)
            .cloned();

        let Some(entry) = draft_entry else {
            return;
        };

        self.queue_lazy_draft_restore(editor, entry);
    }

    /// Apply startup-preloaded draft data for a path, if one was prepared.
    ///
    /// Failed first-open placeholders use this before their path identity is
    /// cleared so crash-recovered edits remain tied to the user-requested file.
    pub(crate) fn apply_preloaded_draft_for_path(
        &self,
        editor: &LushtextEditorPage,
        path: &Path,
    ) -> bool {
        let draft_id = draft_service::draft_id_for_path(path);
        let Some(preloaded) = self.take_preloaded_draft(&draft_id) else {
            return false;
        };
        match preloaded {
            GuardedPreloadedDraftRestore::Content(draft_content, profile) => {
                let Some(entry) = self.draft_manifest_entry(&draft_id) else {
                    return false;
                };
                self.note_draft_restore_started();
                self.apply_draft(
                    &DraftRestoreTicket::capture(editor, entry),
                    draft_content,
                    *profile,
                    DraftRestoreTracking::Ordinary,
                );
            }
            GuardedPreloadedDraftRestore::Compact(PreloadedDraftSkip::StaleFile(
                StaleDraftPreservation::Kept,
            )) => {
                // Startup could not preserve (or was not trusted to retire) the
                // stale body; retry through the journal before any autosave of
                // this id can overwrite it. The warning follows its outcome.
                editor.set_draft_restored(false);
                let entry = self.draft_manifest_entry(&draft_id);
                match entry {
                    Some(entry) => self.dispose_unapplied_restore(RestoreEnding::Stale, entry),
                    None => Self::show_stale_draft_skipped(editor, StaleDraftPreservation::Kept),
                }
            }
            GuardedPreloadedDraftRestore::Compact(PreloadedDraftSkip::StaleFile(preservation)) => {
                Self::show_stale_draft_skipped(editor, preservation);
            }
            GuardedPreloadedDraftRestore::Compact(PreloadedDraftSkip::Oversized) => {
                Self::show_oversized_draft_skipped(editor);
                // Never applied, so the next autosave would overwrite it.
                let entry = self.draft_manifest_entry(&draft_id);
                if let Some(entry) = entry {
                    self.dispose_unapplied_restore(RestoreEnding::Oversized, entry);
                }
            }
            GuardedPreloadedDraftRestore::Compact(PreloadedDraftSkip::LazyAggregateBudget) => {
                let Some(entry) = self.draft_manifest_entry(&draft_id) else {
                    return false;
                };
                self.queue_lazy_draft_restore(editor, entry);
            }
        }
        true
    }

    /// Apply one worker result only while its complete editor and manifest ticket is current.
    pub(super) fn finish_draft_restore(
        &self,
        ticket: &DraftRestoreTicket,
        result: std::result::Result<GuardedDraftRestoreResolution, draft_service::DraftReadError>,
        tracking: DraftRestoreTracking,
    ) {
        self.release_draft_restore(&ticket.entry.draft_id);
        let Some(editor) = ticket.current_editor(self) else {
            // The tab was edited before its recovery body could be applied.
            // Autosave held off while the restore was pending, so the body is
            // still on disk: keep a preserved copy before the next autosave
            // replaces it, instead of silently dropping it.
            if let Some(editor) = ticket.editor.upgrade()
                && editor.has_draft_id(&ticket.entry.draft_id)
                && self.draft_manifest_entry_is_current(&ticket.entry)
            {
                let ending = match &result {
                    Ok(GuardedDraftRestoreResolution::Compact(
                        skip @ (FileDraftRestoreSkip::MissingDraft
                        | FileDraftRestoreSkip::Unavailable),
                    )) => RestoreEnding::from(*skip),
                    _ => RestoreEnding::EditedOver,
                };
                self.dispose_unapplied_restore(ending, ticket.entry.clone());
            }
            self.finish_draft_restore_tracking(tracking);
            return;
        };
        let draft_id = ticket.entry.draft_id.clone();
        match result {
            Ok(GuardedDraftRestoreResolution::Restore(content, profile)) => {
                self.apply_draft(ticket, content, *profile, tracking);
                return;
            }
            Ok(GuardedDraftRestoreResolution::Compact(skip)) => {
                match skip {
                    // Preserve first, then retire, through the journal's
                    // serialized delete; the warning is published once the
                    // destination is known.
                    FileDraftRestoreSkip::Stale => editor.set_draft_restored(false),
                    // Never applied, so the next autosave would overwrite it.
                    FileDraftRestoreSkip::Oversized => Self::show_oversized_draft_skipped(&editor),
                    FileDraftRestoreSkip::Unavailable | FileDraftRestoreSkip::MissingDraft => {}
                }
                self.dispose_unapplied_restore(RestoreEnding::from(skip), ticket.entry.clone());
            }
            Err(error) => {
                tracing::warn!("Failed to restore draft {draft_id}: {error}");
                editor.emit_inline_notification(InlineActionNotification {
                    style: InlineNotificationStyle::Warning,
                    title: "Draft Restore Failed".to_string(),
                    body: "The preserved recovery draft could not be read. The tab remains usable and the recovery files were kept.".to_string(),
                    primary_button: None,
                    secondary_button: None,
                }, InlineAlertLifetime::OutlivesLoad);
                // Keep the promise above before the next autosave overwrites it.
                self.dispose_unapplied_restore(RestoreEnding::ReadFailed, ticket.entry.clone());
            }
        }
        self.finish_draft_restore_tracking(tracking);
    }

    /// Open a preserved set-aside draft's text in a new untitled tab.
    ///
    /// The set-aside copy stays where it is — only the user's confirmed Delete
    /// removes it — and the new tab is modified, so autosave protects it as an
    /// ordinary untitled draft from then on. The body is bounded by the
    /// automatic-draft limit by the reader, and installs through the bounded
    /// buffer replacement like any recovered body.
    pub fn open_set_aside_draft(
        &self,
        text: String,
        profile: lushtext_model::document::paragraph_boundary::DocumentProfile,
    ) {
        self.new_tab();
        let Some(editor) = self.active_editor() else {
            return;
        };
        let editor_weak = editor.downgrade();
        let window_weak = self.downgrade();
        let request = BufferReplacementRequest::new(
            BufferReplacementTicket {
                workflow: BufferReplacementWorkflow::DraftRecovery,
                generation: BufferReplacementGeneration::new(editor.draft_generation().get()),
            },
            text,
            |_| true,
            move |outcome| {
                if matches!(outcome, BufferReplacementOutcome::Complete { .. })
                    && let Some(editor) = editor_weak.upgrade()
                {
                    editor.buffer().set_modified(true);
                    // The bounded install suspends the buffer handlers that
                    // draw the bullet and mark the tab draft-dirty, and
                    // autosave writes only draft-dirty tabs. Project both here,
                    // so the text reaches its own draft even if the user
                    // deletes the set-aside copy before typing anything.
                    if let Some(window) = window_weak.upgrade() {
                        window.reproject_modified_indicator(&editor);
                        window.note_draft_owed(&editor);
                    } else {
                        editor.set_draft_dirty(true);
                    }
                }
            },
        )
        .with_profile(profile);
        editor.replace_buffer_bounded(request);
    }

    /// Install restored draft content without publishing partial recovery state.
    pub(super) fn apply_draft(
        &self,
        ticket: &DraftRestoreTicket,
        content: crate::ui::plain_disposal::DisposalOwned<String>,
        profile: lushtext_model::document::paragraph_boundary::DocumentProfile,
        tracking: DraftRestoreTracking,
    ) {
        let Some(editor) = ticket.current_editor(self) else {
            self.finish_draft_restore_tracking(tracking);
            return;
        };
        let freshness_window = self.downgrade();
        let terminal_window = self.downgrade();
        let freshness_ticket = ticket.clone();
        let terminal_ticket = ticket.clone();
        let accepted_body = Rc::new(RefCell::new(None));
        let accepted_body_for_terminal = Rc::clone(&accepted_body);
        let request = BufferReplacementRequest::new_guarded_returning_body_on_complete(
            BufferReplacementTicket {
                workflow: BufferReplacementWorkflow::DraftRecovery,
                generation: BufferReplacementGeneration::new(ticket.dirty_generation.get()),
            },
            content,
            move |_| {
                freshness_window
                    .upgrade()
                    .and_then(|window| freshness_ticket.current_editor(&window))
                    .is_some()
            },
            move |outcome| {
                let Some(window) = terminal_window.upgrade() else {
                    return;
                };
                if let BufferReplacementOutcome::Complete {
                    ticket:
                        BufferReplacementTicket {
                            workflow: BufferReplacementWorkflow::DraftRecovery,
                            generation,
                        },
                    ..
                } = outcome
                    && generation.get() == terminal_ticket.dirty_generation.get()
                    && let Some(editor) = terminal_ticket.current_editor(&window)
                    && let Some(body) = accepted_body_for_terminal.borrow_mut().take()
                {
                    Self::finish_applied_draft(&editor, body);
                    // The bullet only: the draft already holds this body, so
                    // the tab owes it nothing until the user edits.
                    window.reproject_modified_indicator(&editor);
                } else if matches!(outcome, BufferReplacementOutcome::Cancelled { .. })
                    && window.draft_manifest_entry_is_current(&terminal_ticket.entry)
                {
                    // The install was superseded or went stale, so the body was
                    // never applied; keep it before an autosave replaces it.
                    window.dispose_unapplied_restore(
                        RestoreEnding::InstallCancelled,
                        terminal_ticket.entry.clone(),
                    );
                }
                window.finish_draft_restore_tracking(tracking);
            },
            move |body| {
                accepted_body.borrow_mut().replace(body);
            },
        )
        .with_profile(profile);
        editor.replace_buffer_bounded(request);
    }

    pub(super) fn finish_applied_draft(
        editor: &LushtextEditorPage,
        content: crate::ui::plain_disposal::DisposalOwned<String>,
    ) {
        let buffer = editor.buffer();
        editor.seed_local_history_from_guarded_restored_draft(content);
        buffer.set_modified(true);
        editor.capture_restored_draft_baseline();
        if editor.file_path().is_some() {
            editor.mark_entire_buffer_modified();
        } else {
            editor.schedule_minimap_refresh();
        }
        let has_backing_file = editor.file_path().is_some();
        editor.set_draft_restored(true);
        // A protected recovered draft shows one merged alert: the restored-draft
        // actions plus the view-only explanation (`protected-view-inspector-and-surfaces`).
        if editor.is_protected_view() {
            editor.publish_protected_alert();
            return;
        }
        editor.emit_inline_notification(
            InlineActionNotification {
                style: InlineNotificationStyle::Warning,
                title: if has_backing_file {
                    "Draft Changes Restored".to_string()
                } else {
                    "Document Restored".to_string()
                },
                body: if has_backing_file {
                    "Unsaved changes from a previous session have been restored.".to_string()
                } else {
                    "Unsaved document has been restored.".to_string()
                },
                primary_button: Some("_Discard…".to_string()),
                secondary_button: Some(if has_backing_file {
                    "_Save…".to_string()
                } else {
                    "Save _As…".to_string()
                }),
            },
            InlineAlertLifetime::SupersededByLoad,
        );
    }

    /// Warn that a file-backed draft was skipped because the file changed on
    /// disk, naming where its unsaved edits were kept.
    pub(super) fn show_stale_draft_skipped(
        editor: &LushtextEditorPage,
        preservation: StaleDraftPreservation,
    ) {
        editor.set_draft_restored(false);
        let notification = InlineActionNotification {
            style: InlineNotificationStyle::Warning,
            title: "Draft Not Restored".to_string(),
            body: policy::stale_draft_alert_body(
                preservation,
                &draft_service::set_aside_dir(
                    &lushtext_services::persistence::json_store::data_dir(),
                ),
            ),
            primary_button: (preservation == StaleDraftPreservation::LocalHistory)
                .then(|| policy::SHOW_IN_LOCAL_HISTORY_LABEL.to_string()),
            secondary_button: None,
        };
        if preservation == StaleDraftPreservation::LocalHistory {
            editor.emit_inline_notification_with_warning_action(
                notification,
                crate::ui::editor_page::PendingWarningAction::ShowLocalHistory,
                InlineAlertLifetime::OutlivesLoad,
            );
        } else {
            editor.emit_inline_notification(notification, InlineAlertLifetime::OutlivesLoad);
        }
    }

    /// Warn that a draft was preserved on disk but skipped because it is too large.
    pub(super) fn show_oversized_draft_skipped(editor: &LushtextEditorPage) {
        editor.set_draft_restored(false);
        editor.emit_inline_notification(InlineActionNotification {
            style: InlineNotificationStyle::Warning,
            title: "Draft Not Restored".to_string(),
            body: "Unsaved changes from a previous session were not restored automatically because the draft is very large.".to_string(),
            primary_button: None,
            secondary_button: None,
        }, InlineAlertLifetime::OutlivesLoad);
    }

    /// Warn that the current buffer is too large for automatic crash recovery.
    pub(super) fn show_automatic_recovery_limit(editor: &LushtextEditorPage) {
        editor.set_automatic_recovery_limited(true);
        editor.emit_inline_notification(InlineActionNotification {
            style: InlineNotificationStyle::Warning,
            title: "Automatic Recovery Paused".to_string(),
            body: "This document is over the 64 MiB automatic recovery limit. Keep editing, or use Save / Save As to protect the latest changes.".to_string(),
            primary_button: None,
            secondary_button: None,
        }, InlineAlertLifetime::SupersededByLoad);
    }

    /// Clear the limit warning only after a matching generation is accepted.
    pub(super) fn clear_automatic_recovery_limit(&self, editor: &LushtextEditorPage) {
        if editor.automatic_recovery_limited() {
            editor.set_automatic_recovery_limited(false);
            let warning_is_visible = self
                .imp()
                .notification_bus
                .editor_info_bar_view(editor.notification_owner_id())
                .is_some_and(|notification| notification.title == "Automatic Recovery Paused");
            if warning_is_visible {
                self.resolve_editor_inline_notification(editor);
            }
        }
    }
}
