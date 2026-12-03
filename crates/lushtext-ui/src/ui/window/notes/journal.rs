// SPDX-License-Identifier: GPL-3.0-or-later

//! Coordination role `journal`: the note-sidecar migration ledger.
//!
//! This is the workflow's durable, generation-guarded record, and it carries the
//! **longest-lived inversion in the codebase**. When a rename completes,
//! [`LushtextWindow::migrate_note_sidecars_after_rename`] records pending work
//! for all three sidecar kinds *before* moving anything, then runs bookmarks,
//! document notes, and folder notes in that fixed order. If the process dies
//! mid-run, control resumes in
//! [`LushtextWindow::reconcile_pending_migrations_on_startup`] **on a later app
//! launch**, bounded by the ledger's own attempt cap.
//!
//! It is a `journal` rather than an `execution` on the role test a later stage of
//! the same workflow reads the record back: startup reconcile is that stage. The
//! mutual-exclusion gate that serializes ledger writes lives inside
//! `services::migration_ledger` with the record it protects, not in a separate
//! `admission` module.
//!
//! Ordering that must not change: the rename's own cache, watch-row, and
//! expansion updates settle first — that guarantee belongs to
//! `WFR-WORKSPACE-TREE`, which calls this operation through
//! `ui/window/documents.rs` — and once called, `record_pending` precedes every
//! `run_tracked_kind`.

use std::path::Path;

use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk_lush_tasks::spawn_blocking_then;
use gtk4::prelude::*;

use crate::ui::status_bar::MessageKind;
use lushtext_services::{
    persistence::json_store, persistence::local_history_service, persistence::migration_ledger,
    persistence::recent_documents,
};

use super::LushtextWindow;

#[derive(Debug, thiserror::Error)]
enum StartupMigrationReconcileError {
    #[error(transparent)]
    Ledger(#[from] migration_ledger::MigrationLedgerError),
    #[error(transparent)]
    LocalHistory(#[from] local_history_service::LocalHistoryError),
}

impl LushtextWindow {
    /// Re-resolve note sidecars, command palette note sources, and in-memory
    /// recent documents after a tracked rename completed.
    pub(in crate::ui::window) fn refresh_open_editor_notes_after_rename(
        &self,
        old_path: &Path,
        new_path: &Path,
    ) {
        let rebased_recents = {
            let mut entries = self.imp().recent_documents.entries.borrow_mut();
            recent_documents::rebase_entries(&mut entries, old_path, new_path)
        };
        if rebased_recents > 0 {
            self.imp()
                .recent_documents
                .update_flags(|f| f.generation = f.generation.next());
            self.refresh_open_popover_rows();
        }
        self.refresh_command_palette_note_source_debounced();
        self.resolve_notes_for_open_editors();
    }

    /// Retry persisted sidecar or local-history migrations left by an
    /// interrupted rename flow.
    ///
    /// Visibility note: `pub` rather than `pub(in crate::ui::window)` because the
    /// external widget harness drives this operation directly to prove that its
    /// completion re-resolves open editors' note sidecars. It is an intent-named
    /// workflow operation, not a test seam, so it is widened rather than
    /// duplicated behind a `*_for_test` name.
    pub fn reconcile_pending_migrations_on_startup(&self) {
        let window_weak = self.downgrade();
        spawn_blocking_then(
            (),
            move || {
                let data_dir = json_store::data_dir();
                let migration_report = migration_ledger::reconcile_pending(&data_dir)?;
                let local_history_report = local_history_service::reconcile_lineages(&data_dir)?;
                Ok::<_, StartupMigrationReconcileError>((migration_report, local_history_report))
            },
            move |(), result| match result {
                Ok((migration_report, local_history_report)) => {
                    if migration_report.completed > 0 {
                        tracing::info!(
                            "Recovered {} pending migration kind(s)",
                            migration_report.completed
                        );
                        // Restored tabs may already have read a sidecar this
                        // reconcile has just moved, so they are showing stale or
                        // empty note state. Re-resolve them now rather than
                        // waiting for the user's next edit — which, before the
                        // unread-sidecar guard in `bookmark_execution`, would
                        // have written the stale set back over the migrated one.
                        if let Some(window) = window_weak.upgrade() {
                            window.resolve_notes_for_open_editors();
                        }
                    }
                    if local_history_report.reconciled_lineages > 0 {
                        tracing::info!(
                            "Reconciled {} local-history lineage(s)",
                            local_history_report.reconciled_lineages
                        );
                    }
                    let deferred_local_history_work = local_history_report.has_deferred_work();
                    if deferred_local_history_work {
                        tracing::warn!(
                            "Deferred local-history reconciliation after scanning {} lineage(s)",
                            local_history_report.scanned_lineages
                        );
                    }
                    for diagnostic in &migration_report.diagnostics {
                        tracing::warn!(
                            "Migration recovery {} generation {}: {}",
                            diagnostic.kind.label(),
                            diagnostic.generation,
                            diagnostic.message
                        );
                    }
                    for diagnostic in &local_history_report.diagnostics {
                        tracing::warn!(
                            "Local-history recovery diagnostic: {}",
                            diagnostic.summary()
                        );
                    }
                    // Only the user-facing message is conditional; the warnings
                    // above are no-ops when their diagnostic lists are empty.
                    if (deferred_local_history_work
                        || migration_report.needs_attention > 0
                        || migration_report.exhausted_kinds > 0
                        || !migration_report.diagnostics.is_empty()
                        || !local_history_report.diagnostics.is_empty())
                        && let Some(window) = window_weak.upgrade()
                    {
                        let message = if migration_report.needs_attention > 0
                            || migration_report.exhausted_kinds > 0
                        {
                            "Some rename migrations need attention in Preferences → Data"
                        } else {
                            "Some rename recovery work still needs attention"
                        };
                        window.publish_status_message(message, MessageKind::Warning);
                    }
                }
                Err(error) => {
                    tracing::warn!("Failed to reconcile pending migrations: {error}");
                    if let Some(window) = window_weak.upgrade() {
                        window.publish_status_message(
                            "Rename recovery state could not be checked",
                            MessageKind::Warning,
                        );
                    }
                }
            },
        );
    }
}
