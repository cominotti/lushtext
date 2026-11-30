// SPDX-License-Identifier: GPL-3.0-or-later

//! Serialized worker execution for the palette's file-index mutation stage order.
//!
//! Named `index_execution` rather than `execution` because the palette owns two
//! ordered stage orders and both need an `execution` module; the stage-order
//! qualifier keeps each role name accurate without widening the bounded set (see
//! `openspec/specs/gtk-adapter-module-boundaries/spec.md`).
//!
//! Admission has already decided that a flush may start and has reserved the
//! replacement index's byte weight. This module takes the queue, chooses the
//! batch kind, clones-and-mutates (or rebuilds) on a worker, and arbitrates the
//! result against the live index generation.
//!
//! Three control inversions live here:
//!
//! - [`LushtextCommandPalette::dispatch_index_mutation`] returns as soon as the
//!   worker is spawned. Control resumes in the `spawn_blocking_then` completion
//!   closure, holding the [`policy::FileIndexMutationTicket`] captured at
//!   dispatch.
//! - When the ticket loses to a concurrent full replacement, the completion does
//!   not drop the batch: the queue was already drained when the batch was built,
//!   so the mutations exist nowhere else. It sets the rebuild flag and re-arms
//!   the flush debounce, so control resumes in `index_admission` and the lost
//!   work is replayed through a filesystem rebuild.
//! - When the queue refilled while the worker ran, the completion arms the same
//!   flush debounce for a tail turn.

use std::sync::Arc;

use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk4::glib;

use crate::ui::plain_disposal::DisposalReservation;
use lushtext_model::values::SharedPath;
use lushtext_services::palette::FileIndex;

use super::LushtextCommandPalette;
use super::policy::{
    self, FileIndexMutationArbitration, FileIndexMutationFacts, FileIndexMutationTicket,
    FileIndexRetirementKind, FileIndexUpdate, FileIndexUpdateBatchKind,
};
use super::retirement;

/// The queue contents one flush turn took, plus the kind of work they imply.
struct FileIndexMutationBatch {
    kind: FileIndexUpdateBatchKind,
    updates: Vec<FileIndexUpdate>,
}

impl LushtextCommandPalette {
    /// Install a whole replacement index and advance the mutation generation.
    ///
    /// This is the full-replacement path a workspace-folder change takes. It
    /// does not queue, debounce, or arbitrate — it *is* the event that makes
    /// [`Self::settle_index_mutation`]'s arbitration necessary, because
    /// advancing the generation here is what makes an in-flight incremental
    /// batch stale.
    pub(super) fn install_replacement_file_index(
        &self,
        index: crate::ui::plain_disposal::DisposalOwned<FileIndex>,
    ) {
        let imp = self.imp();
        let index = index.into_retained_current();
        let previous = std::mem::replace(&mut imp.sources.borrow_mut().file_index, Arc::new(index));
        let last_owned = Arc::strong_count(&previous) == 1;
        let released_len = previous.len();
        drop(previous);
        retirement::record_file_index_retirement(
            FileIndexRetirementKind::FullReplacement,
            last_owned,
            released_len,
        );
        {
            let mut updates = imp.index_updates.borrow_mut();
            updates.generation = updates.generation.next();
        }
        imp.restart_query_if_open();
    }

    /// Index stages 4 to 8: take the queue, run the worker, arbitrate the result.
    pub(super) fn dispatch_index_mutation(&self, reservation: DisposalReservation) {
        let imp = self.imp();
        let (batch, ticket) = {
            let mut updates_state = imp.index_updates.borrow_mut();
            let updates = std::mem::take(&mut updates_state.pending_updates);
            updates_state.pending_update_bytes = lushtext_model::values::Bytes::ZERO;
            let rebuild_pending = std::mem::replace(&mut updates_state.rebuild_pending, false);
            let kind = policy::select_batch_kind(rebuild_pending);
            let ticket = FileIndexMutationTicket::new(updates_state.generation, kind);
            updates_state.worker_running = true;
            (FileIndexMutationBatch { kind, updates }, ticket)
        };
        let base = Arc::clone(&imp.sources.borrow().file_index);
        gtk_lush_tasks::spawn_blocking_then(
            self.clone(),
            move || {
                #[cfg(feature = "test-utils")]
                super::test_policy::delay_index_update_worker();
                let index = apply_index_mutation_batch(&base, batch);
                let retained_bytes = index.retained_byte_weight();
                let mut reservation = reservation;
                reservation.shrink_to(retained_bytes);
                reservation.own(index)
            },
            move |palette, index| palette.settle_index_mutation(ticket, index),
        );
    }

    /// Index stages 6 and 7: install the applied batch, or reject and replay it.
    fn settle_index_mutation(
        &self,
        ticket: FileIndexMutationTicket,
        index: crate::ui::plain_disposal::DisposalOwned<FileIndex>,
    ) {
        let imp = self.imp();
        let live_generation = {
            let mut updates_state = imp.index_updates.borrow_mut();
            updates_state.worker_running = false;
            updates_state.generation
        };
        let facts = FileIndexMutationFacts { live_generation };
        match ticket.arbitrate(facts) {
            FileIndexMutationArbitration::Accept { next_generation } => {
                let previous =
                    std::mem::replace(&mut imp.sources.borrow_mut().file_index, Arc::new(index));
                let last_owned = Arc::strong_count(&previous) == 1;
                let released_len = previous.len();
                drop(previous);
                retirement::record_file_index_retirement(
                    FileIndexRetirementKind::AcceptedIncremental,
                    last_owned,
                    released_len,
                );
                imp.index_updates.borrow_mut().generation = next_generation;
                imp.restart_query_if_open();
            }
            FileIndexMutationArbitration::RejectAndReplay => {
                let released_len = index.len();
                drop(index);
                retirement::record_file_index_retirement(
                    FileIndexRetirementKind::RejectedIncremental,
                    true,
                    released_len,
                );
                // A full replacement won the race. Replay this worker's
                // mutations before newer queued ones so neither source of
                // truth is silently lost.
                imp.index_updates.borrow_mut().rebuild_pending = true;
                self.schedule_index_flush();
            }
        }
        // Index stage 8: a queue that refilled during the worker gets a tail turn.
        if !imp.index_updates.borrow().pending_updates.is_empty() {
            self.schedule_index_flush();
        }
    }
}

/// Apply one pending incremental index mutation under its worker batch.
fn apply_file_index_update(
    update: &FileIndexUpdate,
    batch: &mut lushtext_services::palette::FileIndexMutationBatch<'_>,
) {
    match update {
        FileIndexUpdate::Create {
            path,
            workspace_folder,
        } => {
            let folder = SharedPath::from(workspace_folder.as_path());
            batch.add_path(path, &folder);
        }
        FileIndexUpdate::Delete(path) => batch.remove_path(path),
        FileIndexUpdate::Rename { old_path, new_path } => {
            batch.rename_path(old_path, new_path);
        }
    }
}

/// Index stage 5: apply one batch to a worker-owned index on the worker thread.
fn apply_index_mutation_batch(
    base: &Arc<crate::ui::plain_disposal::DisposalOwned<FileIndex>>,
    batch: FileIndexMutationBatch,
) -> FileIndex {
    match batch.kind {
        FileIndexUpdateBatchKind::Incremental => {
            let mut index = (***base).clone();
            let mut mutation = index.begin_mutation_batch();
            for update in &batch.updates {
                apply_file_index_update(update, &mut mutation);
            }
            let ledger = mutation.commit();
            debug_assert_eq!(ledger.retained_bytes(), index.retained_byte_weight());
            debug_assert!(
                ledger.peak_retained_bytes()
                    <= lushtext_services::palette::MAX_FILE_INDEX_RETAINED_BYTES
            );
            drop(batch.updates);
            index
        }
        FileIndexUpdateBatchKind::Rebuild => {
            drop(batch.updates);
            (***base).rebuild_current_workspace_folders()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn each_update_kind_actually_mutates_the_index() {
        use lushtext_model::workspace::palette::PaletteFileIdentity;
        use lushtext_services::palette::OwnedIndexedFile;

        let folder = SharedPath::from("/workspace");
        let indexed = |name: &str| {
            let path = folder.join(name);
            OwnedIndexedFile::new(
                path.clone(),
                PaletteFileIdentity::canonical(path),
                folder.clone(),
            )
        };
        let base = FileIndex::from(vec![indexed("one.rs"), indexed("two.rs")]);

        let mut created = base.clone();
        {
            let mut mutation = created.begin_mutation_batch();
            apply_file_index_update(
                &FileIndexUpdate::Create {
                    path: folder.join("three.rs"),
                    workspace_folder: PathBuf::from("/workspace"),
                },
                &mut mutation,
            );
        }
        assert_eq!(created.len(), 3, "Create must add a file");

        let mut deleted = base.clone();
        {
            let mut mutation = deleted.begin_mutation_batch();
            apply_file_index_update(
                &FileIndexUpdate::Delete(folder.join("one.rs")),
                &mut mutation,
            );
        }
        assert_eq!(deleted.len(), 1, "Delete must remove a file");

        let mut renamed = base;
        {
            let mut mutation = renamed.begin_mutation_batch();
            apply_file_index_update(
                &FileIndexUpdate::Rename {
                    old_path: folder.join("one.rs"),
                    new_path: folder.join("renamed.rs"),
                },
                &mut mutation,
            );
        }
        assert_eq!(renamed.len(), 2, "Rename keeps the count");
        assert!(
            renamed
                .files()
                .any(|file| file.path() == folder.join("renamed.rs")),
            "Rename must move the path"
        );
        assert!(
            !renamed
                .files()
                .any(|file| file.path() == folder.join("one.rs")),
            "Rename must retire the old path"
        );
    }
}
