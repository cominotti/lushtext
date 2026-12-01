// SPDX-License-Identifier: GPL-3.0-or-later

//! Admission to the draft journal: the process's one journal lane, draft-id
//! ownership across windows, once-per-process startup restore, and bounded
//! admission for restoring draft bodies into GTK.
//!
//! ## One journal per process
//!
//! The manifest write lock and the stable target guard are process-wide, but
//! they serialize single I/O steps only. What keeps orphan cleanup out of a
//! register → body write → commit pass, and out of a deletion's body-then-entry
//! steps, is the journal **lane**, and it has to be process-wide too: with a
//! lane per window, one window's cleanup retired the entry another window had
//! just registered, and deleted an untitled body another window had written
//! but not yet committed (the two-window Kani journal harness found both; see
//! the programme record, phase 4). [`ProcessDraftJournal`] is that lane, plus
//! the two other things a second window must not repeat: the claim on each
//! draft id (one window's autosave, restore, and deletion per id), and the
//! startup session restore, which the first window to reach it performs and no
//! later window repeats. It also keeps every window's manifest copy the
//! persisted one: a commit, an authority change, or a cleanup removal in one
//! window is mirrored into every other window's copy, so no window acts on a
//! stale entry another window already retired.
//!
//! It is per application, not a process global: widget tests build many
//! applications in one process, and each must start with its own journal.
//! Production has one application per process, so the two coincide. The
//! per-window `mutation_inflight` / `orphan_cleanup_inflight` flags stay, as
//! projections of "this window holds the lane" that `DraftEvidence` and the
//! `draft-autosave` readiness blocker read.
//!
//! ## Restoring bodies
//!
//! *Reserve then settle.* A restored draft body can be 64 MiB, so exactly one
//! crosses the worker boundary at a time and each one holds a disposal
//! reservation for its whole life. Startup's eagerly-preloaded bodies take a
//! **replacement** reservation out of the aggregate permit rather than a new one,
//! so the total never exceeds what the progress lane accounted for; when there is
//! no headroom, every eager body is demoted to a compact lazy marker *before*
//! this module returns, so GTK never owns an unguarded recovery body.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use lushtext_model::values::{DraftId, SessionGeneration};

use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk_lush_tasks::spawn_blocking_then;
use gtk4::glib;
use gtk4::prelude::*;

use crate::ui::editor_page::LushtextEditorPage;
use lushtext_model::persistence::draft::{
    DraftEntry, FileDraftRestoreResolution, PreloadedDraftRestore, PreloadedDraftSkip,
};
use lushtext_model::persistence::draft::{DraftManifest, DraftManifestAuthority};
use lushtext_services::persistence::draft_service::journal_core::{
    self, CleanupOwnerState, DraftClaim, DraftClaimOwner, JournalLaneAdmission, JournalLaneHolder,
};
use lushtext_services::{persistence::draft_service, persistence::json_store};

use super::policy;
use super::seams::{
    DraftJournalMembership, DraftRestoreTicket, DraftRestoreTracking,
    GuardedDraftRestoreResolution, GuardedPreloadedDraftRestore,
};
use super::{
    DRAFT_RESTORE_DISPOSAL_RESERVATION_BYTES, attach_draft_body_disposal_probe,
    delay_draft_restore_for_test,
};
use crate::ui::window::LushtextWindow;

impl LushtextWindow {
    /// Move one eager body together with a replacement disposal reservation.
    ///
    /// The aggregate startup permit continues to own all other bodies until
    /// they are detached for worker retirement. If replacement headroom is
    /// unavailable, every eager body becomes a compact lazy marker before this
    /// method returns, so GTK never owns an unguarded recovery body.
    pub(super) fn take_preloaded_draft(
        &self,
        draft_id: &DraftId,
    ) -> Option<GuardedPreloadedDraftRestore> {
        let mut preloaded = self.imp().drafts.preloaded.borrow_mut();
        let (content, profile) = match preloaded.remove(draft_id)? {
            PreloadedDraftRestore::Skip(skip) => {
                return Some(GuardedPreloadedDraftRestore::Compact(skip));
            }
            PreloadedDraftRestore::Content(content, profile) => (content, profile),
        };
        let body_weight = u64::try_from(content.capacity()).unwrap_or(u64::MAX);
        let reservation = preloaded.reservation_weight().map_or_else(
            || crate::ui::plain_disposal::try_reserve_progress_for_gtk(body_weight),
            |aggregate_weight| {
                crate::ui::plain_disposal::try_reserve_progress_replacement_for_gtk(
                    body_weight,
                    aggregate_weight,
                )
            },
        );
        let Some(reservation) = reservation else {
            // Reinsert the body so the aggregate release retires it on a worker
            // together with its peers; it must not drop on the GTK thread.
            preloaded.insert(
                draft_id.clone(),
                PreloadedDraftRestore::Content(content, profile),
            );
            super::retirement::release_eager_preloads(&mut preloaded);
            preloaded.remove(draft_id);
            return Some(GuardedPreloadedDraftRestore::Compact(
                PreloadedDraftSkip::LazyAggregateBudget,
            ));
        };

        if let Some(aggregate_weight) = preloaded.reservation_weight() {
            preloaded.shrink_reservation_to(aggregate_weight.saturating_sub(body_weight));
        }
        Some(GuardedPreloadedDraftRestore::Content(
            attach_draft_body_disposal_probe(reservation.own(content)),
            Box::new(profile),
        ))
    }

    /// Enqueue one non-preloaded body and start the serialized reader.
    ///
    /// Startup aggregate-budget skips and later on-demand fallbacks share this
    /// gate so completed 64 MiB reads cannot accumulate behind GTK installers.
    pub(super) fn queue_lazy_draft_restore(&self, editor: &LushtextEditorPage, entry: DraftEntry) {
        self.hold_draft_restore(&entry.draft_id);
        self.imp()
            .drafts
            .runtime
            .borrow_mut()
            .lazy_restore_queue
            .push_back(DraftRestoreTicket::capture(editor, entry));
        self.drive_lazy_draft_restore_queue();
    }

    /// Admit at most one lazy draft body to GTK and reject stale completions.
    pub(super) fn drive_lazy_draft_restore_queue(&self) {
        if self.imp().drafts.is_lazy_restore_inflight() {
            return;
        }
        if self
            .imp()
            .drafts
            .runtime
            .borrow()
            .lazy_restore_queue
            .is_empty()
        {
            return;
        }
        let observed_epoch = crate::ui::plain_disposal::progress_disposal_capacity_epoch();
        let Some(reservation) = crate::ui::plain_disposal::try_reserve_progress_for_gtk(
            DRAFT_RESTORE_DISPOSAL_RESERVATION_BYTES,
        ) else {
            let window_weak = self.downgrade();
            self.imp()
                .drafts
                .lazy_restore_capacity_wakeup
                .arm(observed_epoch, move || {
                    if let Some(window) = window_weak.upgrade() {
                        window.drive_lazy_draft_restore_queue();
                    }
                });
            return;
        };
        let Some(candidate) = self
            .imp()
            .drafts
            .runtime
            .borrow_mut()
            .lazy_restore_queue
            .pop_front()
        else {
            return;
        };
        self.imp().drafts.set_lazy_restore_inflight(true);
        self.note_draft_restore_started();
        let data_dir = json_store::data_dir();
        let entry = candidate.entry.clone();
        let window_weak = self.downgrade();
        spawn_blocking_then(
            (),
            move || {
                delay_draft_restore_for_test();
                let mut reservation = reservation;
                draft_service::resolve_draft_restore(&data_dir, &entry).map(|resolution| {
                    match resolution {
                        FileDraftRestoreResolution::Restore { content, profile } => {
                            reservation
                                .shrink_to(u64::try_from(content.capacity()).unwrap_or(u64::MAX));
                            GuardedDraftRestoreResolution::Restore(
                                attach_draft_body_disposal_probe(reservation.own(content)),
                                Box::new(profile),
                            )
                        }
                        FileDraftRestoreResolution::Skip(skip) => {
                            GuardedDraftRestoreResolution::Compact(skip)
                        }
                    }
                })
            },
            move |(), result| {
                let Some(window) = window_weak.upgrade() else {
                    return;
                };
                window.finish_draft_restore(&candidate, result, DraftRestoreTracking::Lazy);
            },
        );
    }

    pub(super) fn note_draft_restore_started(&self) {
        self.imp().drafts.update_flags(|f| {
            f.restore_inflight_count = f.restore_inflight_count.saturating_add(1);
        });
    }

    pub(super) fn note_draft_restore_finished(&self) {
        self.imp().drafts.update_flags(|f| {
            f.restore_inflight_count = f.restore_inflight_count.saturating_sub(1);
        });
    }

    pub(super) fn finish_draft_restore_tracking(&self, tracking: DraftRestoreTracking) {
        if matches!(tracking, DraftRestoreTracking::Lazy) {
            self.imp().drafts.set_lazy_restore_inflight(false);
        }
        self.note_draft_restore_finished();
        if matches!(tracking, DraftRestoreTracking::Lazy) {
            self.drive_lazy_draft_restore_queue();
        }
    }

    /// Whether draft persistence or deferred startup restore blocks readiness.
    ///
    /// Reads the live draft state and delegates the verdict to
    /// `policy::draft_workflow_blocks_readiness`, which is the same function the
    /// evidence surface calls. Both paths must agree by construction: this
    /// accessor is the cheap one the readiness poller uses, and the surface is
    /// the one automation projects, so a hand-written second copy of the
    /// disjunction here could drift from the projected answer without any test
    /// comparing them.
    pub(crate) fn draft_workflow_blocks_readiness(&self) -> bool {
        let drafts = &self.imp().drafts;
        let flags = drafts.flags();
        let rt = drafts.runtime.borrow();
        policy::draft_workflow_blocks_readiness(policy::DraftReadinessFacts {
            autosave_inflight: drafts.is_autosave_inflight(),
            mutation_inflight: drafts.is_mutation_inflight(),
            pending_deletes: !rt.pending_deletes.is_empty(),
            restores_inflight: flags.restore_inflight_count > 0,
            lazy_restore_inflight: drafts.is_lazy_restore_inflight(),
            lazy_queue_non_empty: !rt.lazy_restore_queue.is_empty(),
        })
    }
}

/// Identity of one window inside its application's draft journal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct JournalWindowKey(u64);

impl JournalWindowKey {
    const fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

/// Consolidated scalar journal ownership and startup-restore flags.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ProcessDraftJournalMeta {
    next_key: JournalWindowKey,
    /// The window holding the journal lane.
    lane: Option<JournalWindowKey>,
    /// Whether a wakeup of the windows waiting for the lane is queued.
    wake_queued: bool,
    /// Whether a window already ran the startup session restore.
    session_restored: bool,
    /// The window that schedules orphan cleanup for the process.
    cleanup_owner: Option<JournalWindowKey>,
    /// Process-wide ordering for session saves from any window.
    session_generation: SessionGeneration,
}

/// Live window list and draft-ID ownership registry.
#[derive(Default)]
struct ProcessDraftJournalRegistry {
    /// Every live window, in creation order (the order session saves use).
    windows: Vec<(JournalWindowKey, glib::WeakRef<LushtextWindow>)>,
    /// Which window owns each draft id it has restored, autosaved, or deleted.
    claims: HashMap<DraftId, JournalWindowKey>,
}

/// The draft journal state every window of one application shares.
///
/// GTK-thread only: every field is reached through the `Rc` each window keeps
/// from its construction.
#[derive(Default)]
pub(crate) struct ProcessDraftJournal {
    /// The application this journal belongs to.
    application: glib::WeakRef<gtk4::Application>,
    meta: Cell<ProcessDraftJournalMeta>,
    registry: RefCell<ProcessDraftJournalRegistry>,
}

thread_local! {
    /// One journal per live application; dead entries are pruned on lookup.
    static JOURNALS: RefCell<Vec<Rc<ProcessDraftJournal>>> = const { RefCell::new(Vec::new()) };
}

impl ProcessDraftJournal {
    fn update_meta<R>(&self, f: impl FnOnce(&mut ProcessDraftJournalMeta) -> R) -> R {
        let mut meta = self.meta.get();
        let out = f(&mut meta);
        self.meta.set(meta);
        out
    }

    /// The journal of `application`, created on first use.
    fn of(application: &gtk4::Application) -> Rc<Self> {
        JOURNALS.with(|journals| {
            let mut journals = journals.borrow_mut();
            journals.retain(|journal| journal.application.upgrade().is_some());
            if let Some(journal) = journals
                .iter()
                .find(|journal| journal.application.upgrade().as_ref() == Some(application))
            {
                return Rc::clone(journal);
            }
            let journal = Rc::new(Self::default());
            journal.application.set(Some(application));
            // A destroyed window leaves the application at once (ledger A21)
            // but is disposed only when its last reference drops, so the
            // journal is left from `window-removed`, not only from dispose: a
            // window a caller still references must not keep the lane, its
            // claims, or its tabs.
            application.connect_window_removed(|_, window| {
                if let Some(window) = window.downcast_ref::<LushtextWindow>() {
                    window.leave_process_draft_journal_unless_busy();
                }
            });
            journals.push(Rc::clone(&journal));
            journal
        })
    }

    fn window(&self, key: JournalWindowKey) -> Option<LushtextWindow> {
        self.registry
            .borrow()
            .windows
            .iter()
            .find(|(candidate, _)| *candidate == key)
            .and_then(|(_, window)| window.upgrade())
    }

    /// Every live window except `key`, in creation order.
    fn peers(&self, key: JournalWindowKey) -> Vec<LushtextWindow> {
        self.registry
            .borrow()
            .windows
            .iter()
            .filter(|(candidate, _)| *candidate != key)
            .filter_map(|(_, window)| window.upgrade())
            .collect()
    }

    fn holder(&self, key: JournalWindowKey) -> JournalLaneHolder {
        match self.meta.get().lane {
            None => JournalLaneHolder::Nobody,
            Some(holder) if holder == key => JournalLaneHolder::ThisWindow,
            Some(_) => JournalLaneHolder::OtherWindow,
        }
    }

    /// Release the lane when `key` holds it, and wake the windows that were
    /// marked pending while it was held.
    fn release(self: &Rc<Self>, key: JournalWindowKey) {
        let already_queued = self.update_meta(|m| {
            if m.lane != Some(key) {
                return Some(());
            }
            m.lane = None;
            let was = m.wake_queued;
            m.wake_queued = true;
            was.then_some(())
        });
        if already_queued.is_some() {
            return;
        }
        let journal = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            let Some(journal) = journal.upgrade() else {
                return;
            };
            journal.update_meta(|m| m.wake_queued = false);
            let waiting: Vec<LushtextWindow> = journal
                .registry
                .borrow()
                .windows
                .iter()
                .filter_map(|(_, window)| window.upgrade())
                .collect();
            for window in waiting {
                if journal.meta.get().lane.is_some() {
                    break;
                }
                window.drive_pending_draft_mutations();
            }
        });
    }
}

impl LushtextWindow {
    /// Join the draft journal of `application`. Called once, at construction.
    pub(in crate::ui::window) fn join_process_draft_journal(
        &self,
        application: &libadwaita::Application,
    ) {
        let journal = ProcessDraftJournal::of(application.upcast_ref());
        let key = journal.update_meta(|m| {
            m.next_key = m.next_key.next();
            m.next_key
        });
        journal
            .registry
            .borrow_mut()
            .windows
            .push((key, self.downgrade()));
        self.imp().drafts.runtime.borrow_mut().journal_membership =
            DraftJournalMembership::Joined { key, journal };
    }

    /// Leave the journal when the window leaves its application, or at the
    /// latest at dispose: release the lane and every claim this window holds,
    /// exactly once however often either path runs.
    pub(in crate::ui::window) fn leave_process_draft_journal(&self) {
        let DraftJournalMembership::Joined { key, journal } =
            std::mem::take(&mut self.imp().drafts.runtime.borrow_mut().journal_membership)
        else {
            return;
        };
        {
            let mut registry = journal.registry.borrow_mut();
            registry.windows.retain(|(candidate, _)| *candidate != key);
            registry.claims.retain(|_, owner| *owner != key);
        }
        journal.update_meta(|m| {
            if m.cleanup_owner == Some(key) {
                m.cleanup_owner = None;
            }
        });
        journal.release(key);
    }

    /// Leave on `window-removed`, unless this window's journal work is still
    /// in flight: its lane must stay held until that work's completion
    /// releases it, or another window's cleanup could run inside the pass.
    /// The completion then leaves (`release_journal_lane`), and dispose does
    /// at the latest.
    fn leave_process_draft_journal_unless_busy(&self) {
        let drafts = &self.imp().drafts;
        if drafts.is_mutation_inflight() || drafts.is_orphan_cleanup_inflight() {
            return;
        }
        self.leave_process_draft_journal();
    }

    /// The journal this window takes part in; `None` only once it has left
    /// (every window joins at construction). A window that has left runs no
    /// more journal work, so every decision below fails closed on `None`: it
    /// may still be alive (ledger A21), and journal work outside the lane
    /// could run inside another window's pass.
    fn process_draft_journal(&self) -> Option<(JournalWindowKey, Rc<ProcessDraftJournal>)> {
        match &self.imp().drafts.runtime.borrow().journal_membership {
            DraftJournalMembership::Unjoined => None,
            DraftJournalMembership::Joined { key, journal } => Some((*key, Rc::clone(journal))),
        }
    }

    /// Whether journal mutation work may not start now: this window's own
    /// mutation is in flight, or another window's journal work holds the
    /// lane. Every admission pre-check uses this one predicate, so none can
    /// forget the cross-window half.
    pub(super) fn journal_mutation_busy(&self) -> bool {
        self.imp().drafts.is_mutation_inflight()
            || self
                .process_draft_journal()
                .is_some_and(|(key, journal)| journal.holder(key) == JournalLaneHolder::OtherWindow)
    }

    /// Take the lane for journal work, when it is free. Returns whether this
    /// window now holds it; on `false` the caller marks itself pending.
    pub(super) fn take_journal_lane(&self) -> bool {
        let Some((key, journal)) = self.process_draft_journal() else {
            return false;
        };
        if journal_core::journal_lane_admission(journal.holder(key))
            == JournalLaneAdmission::MarkPending
        {
            return false;
        }
        journal.update_meta(|m| m.lane = Some(key));
        true
    }

    /// Release the lane this window's journal work held.
    pub(super) fn release_journal_lane(&self) {
        if let Some((key, journal)) = self.process_draft_journal() {
            journal.release(key);
        }
        // A window removed from its application while this work was in flight
        // deferred leaving the journal to here.
        if self.application().is_none() {
            self.leave_process_draft_journal();
        }
    }

    /// Give back a lane taken in this same GTK turn for work that turned out
    /// to be empty. No other window can have marked itself pending in between,
    /// so none is woken: waking would re-run a pass that just found nothing.
    pub(super) fn return_unused_journal_lane(&self) {
        if let Some((key, journal)) = self.process_draft_journal() {
            journal.update_meta(|m| {
                if m.lane == Some(key) {
                    m.lane = None;
                }
            });
        }
    }

    /// Whether this window has an editor whose draft id is `draft_id`.
    fn has_editor_for_draft_id(&self, draft_id: &DraftId) -> bool {
        let Some(tab_view) = self.imp().tab_view.try_get() else {
            return false;
        };
        (0..tab_view.n_pages()).any(|index| {
            tab_view
                .nth_page(index)
                .child()
                .downcast_ref::<LushtextEditorPage>()
                .is_some_and(|editor| editor.has_draft_id(draft_id))
        })
    }

    /// Claim `draft_id` for this window's restore, autosave, or deletion.
    ///
    /// The first window to claim an id owns it while it keeps an editor for
    /// it; a claim whose owner no longer has one passes to the asking window.
    pub(super) fn claim_draft_id(&self, draft_id: &DraftId) -> DraftClaim {
        let Some((key, journal)) = self.process_draft_journal() else {
            return journal_core::resolve_draft_claim(DraftClaimOwner::Unjoined).claim;
        };
        let owner = journal.registry.borrow().claims.get(draft_id).copied();
        let owner_state = match owner {
            None => DraftClaimOwner::None,
            Some(owner) if owner == key => DraftClaimOwner::SameWindow,
            Some(owner) => {
                // Lazy check: inspect peer tabs only when another window holds the claim.
                if journal
                    .window(owner)
                    .is_some_and(|window| window.has_editor_for_draft_id(draft_id))
                {
                    DraftClaimOwner::OtherWindowWithEditor
                } else {
                    DraftClaimOwner::OtherWindowWithoutEditor
                }
            }
        };
        let resolution = journal_core::resolve_draft_claim(owner_state);
        if resolution.assign_to_asking_window {
            journal
                .registry
                .borrow_mut()
                .claims
                .insert(draft_id.clone(), key);
        }
        resolution.claim
    }

    /// Decide this window's startup restore: the first window of the process
    /// to ask restores the session and owns orphan-cleanup scheduling.
    pub(in crate::ui::window) fn claim_startup_restore(&self) -> journal_core::StartupRestore {
        let Some((key, journal)) = self.process_draft_journal() else {
            return journal_core::StartupRestore::RestoreSession;
        };
        journal.update_meta(|m| {
            let decision = journal_core::startup_restore(m.session_restored);
            if decision == journal_core::StartupRestore::RestoreSession {
                m.session_restored = true;
                m.cleanup_owner = Some(key);
            }
            decision
        })
    }

    /// Whether this window schedules orphan cleanup for the process. The
    /// first window that asks after the owner closed takes it over.
    pub(super) fn owns_process_orphan_cleanup(&self) -> bool {
        let Some((key, journal)) = self.process_draft_journal() else {
            return journal_core::resolve_cleanup_owner(CleanupOwnerState::Unjoined).owns_cleanup;
        };
        journal.update_meta(|m| {
            let state = match m.cleanup_owner {
                None => CleanupOwnerState::None,
                Some(owner) if owner == key => CleanupOwnerState::ThisWindow,
                Some(_) => CleanupOwnerState::OtherWindow,
            };
            let decision = journal_core::resolve_cleanup_owner(state);
            if decision.assign_to_asking_window {
                m.cleanup_owner = Some(key);
            }
            decision.owns_cleanup
        })
    }

    /// Every other live window of this window's journal, in creation order.
    fn journal_peers(&self) -> Vec<Self> {
        self.process_draft_journal()
            .map_or_default(|(key, journal)| journal.peers(key))
    }

    /// Mirror a manifest this window just adopted into every other window's
    /// copy, minus each window's own tombstones, with its authority.
    pub(super) fn mirror_draft_manifest_to_peers(
        &self,
        manifest: &DraftManifest,
        authority: DraftManifestAuthority,
    ) {
        for peer in self.journal_peers() {
            peer.adopt_draft_manifest(manifest.clone(), authority);
        }
    }

    /// Mirror orphan-cleanup removals into every other window's copy.
    pub(super) fn mirror_orphan_removals_to_peers(
        &self,
        committed_by_id: &HashMap<DraftId, draft_service::DraftEntryFingerprint>,
    ) {
        for peer in self.journal_peers() {
            draft_service::merge_committed_orphan_removals(
                &mut peer.imp().drafts.manifest.borrow_mut(),
                committed_by_id,
            );
        }
    }

    /// Mirror a revoked authority into every other window.
    pub(super) fn mirror_draft_authority_to_peers(&self, authority: DraftManifestAuthority) {
        for peer in self.journal_peers() {
            peer.imp()
                .drafts
                .update_flags(|f| f.manifest_authority = authority);
            if !authority.is_trusted() {
                peer.imp().drafts.dispose_orphan_cleanup();
            }
        }
    }

    /// A manifest copy and authority from a window that already has one, for
    /// a window that starts without restoring the session.
    pub(super) fn peer_draft_manifest(&self) -> Option<(DraftManifest, DraftManifestAuthority)> {
        self.journal_peers().first().map(|peer| {
            (
                peer.imp().drafts.manifest.borrow().clone(),
                peer.imp().drafts.flags().manifest_authority,
            )
        })
    }

    /// Every live window of the process, in creation order.
    pub(in crate::ui::window) fn process_windows(&self) -> Vec<Self> {
        self.process_draft_journal().map_or_else(
            || vec![self.clone()],
            |(_, journal)| {
                journal
                    .registry
                    .borrow()
                    .windows
                    .iter()
                    .filter_map(|(_, window)| window.upgrade())
                    .collect()
            },
        )
    }

    /// The next process-wide session-save generation.
    pub(in crate::ui::window) fn next_process_session_generation(&self) -> SessionGeneration {
        let Some((_, journal)) = self.process_draft_journal() else {
            return SessionGeneration::ZERO;
        };
        journal.update_meta(|m| {
            m.session_generation =
                SessionGeneration::new(m.session_generation.get().saturating_add(1));
            m.session_generation
        })
    }
}
