// SPDX-License-Identifier: GPL-3.0-or-later

//! Pure, `Arc`-free 2-phase write-ahead rename ledger protocol and Kani proofs.
//!
//! This module owns the decision rules and the bounded state-machine model for
//! `migration-ledger.json`:
//! - `PreRename { expected_identity }` recorded *before* the filesystem rename;
//! - conservative `lstat` resolution on startup crash recovery (`AbortUnstarted`,
//!   `PromoteToCommitted`, or `MarkNeedsAttention`);
//! - bounded retry transition to `Exhausted` at `max_attempts`;
//! - sequential `A -> B -> C` renames under `migration_operation_lock` without
//!   sidecar stranding.

#[cfg(kani)]
mod kani_proofs;

use crate::values::{FileIdentity, MigrationGeneration};

/// `lstat` observation of one path (`old_path` or `new_path`) during `PreRename` recovery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub enum PreRenamePathObservation {
    /// Entry does not exist (`NotFound`).
    Missing,
    /// Entry exists (`lstat` succeeded); carries `(device, inode)` when available.
    Present(Option<FileIdentity>),
    /// Entry metadata could not be inspected (`EACCES`, `EIO`, etc.).
    Unreadable,
}

/// Conservative startup resolution for an interrupted `PreRename` ledger entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreRenameResolution {
    /// `old_path` still holds `expected_identity` and `new_path` is absent:
    /// the filesystem rename never happened, so abort the entry without moving sidecars.
    AbortUnstarted,
    /// `old_path` is absent and `new_path` holds `expected_identity`:
    /// the filesystem rename completed before the crash, so promote to `Committed`
    /// and migrate sidecars.
    PromoteToCommitted,
    /// Disk state is ambiguous (both exist, neither matches, `expected_identity`
    /// was unavailable, or metadata was unreadable): mark `NeedsAttention` without
    /// guessing or moving any sidecars.
    MarkNeedsAttention,
}

/// Resolve an interrupted `PreRename` entry conservatively from `lstat` observations.
///
/// Never guesses on ambiguity: only exact identity match on one side with
/// confirmed absence on the other side triggers automatic abort or promotion.
#[must_use]
pub const fn resolve_pre_rename_disk_state(
    expected_identity: Option<FileIdentity>,
    old: PreRenamePathObservation,
    new: PreRenamePathObservation,
) -> PreRenameResolution {
    let Some(expected) = expected_identity else {
        return PreRenameResolution::MarkNeedsAttention;
    };
    match (old, new) {
        (PreRenamePathObservation::Present(Some(old_id)), PreRenamePathObservation::Missing)
            if old_id.device == expected.device && old_id.inode == expected.inode =>
        {
            PreRenameResolution::AbortUnstarted
        }
        (PreRenamePathObservation::Missing, PreRenamePathObservation::Present(Some(new_id)))
            if new_id.device == expected.device && new_id.inode == expected.inode =>
        {
            PreRenameResolution::PromoteToCommitted
        }
        _ => PreRenameResolution::MarkNeedsAttention,
    }
}

/// Pure status of one migration kind inside the protocol model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub enum ProtoKindStatus {
    /// Pending automatic retry.
    #[default]
    Pending,
    /// Completed migration.
    Completed,
    /// Exceeded `max_attempts`; awaiting explicit user Retry or Dismiss.
    Exhausted,
}

/// Startup reconciliation disposition for one migration kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KindRetryDisposition {
    /// Kind already completed; skip.
    AlreadyCompleted,
    /// Kind already marked `Exhausted`; skip automatic retry.
    AlreadyExhausted,
    /// Older `Pending` state already reached `max_attempts`; transition to `Exhausted` and skip.
    SkipAndMarkExhausted,
    /// Kind is still below `max_attempts`; attempt migration now.
    AttemptRetry,
}

/// Decide what startup reconciliation should do for one migration kind.
#[must_use]
pub const fn classify_kind_for_reconcile(
    status: ProtoKindStatus,
    attempts: u32,
    max_attempts: u32,
) -> KindRetryDisposition {
    match status {
        ProtoKindStatus::Completed => KindRetryDisposition::AlreadyCompleted,
        ProtoKindStatus::Exhausted => KindRetryDisposition::AlreadyExhausted,
        ProtoKindStatus::Pending => {
            if attempts >= max_attempts {
                KindRetryDisposition::SkipAndMarkExhausted
            } else {
                KindRetryDisposition::AttemptRetry
            }
        }
    }
}

/// Next state after recording one migration-kind failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KindFailureTransition {
    /// Stay `Pending` with the incremented attempt count.
    StayPending { attempts: u32 },
    /// Attempt count reached `max_attempts`; transition to `Exhausted`.
    BecomeExhausted { attempts: u32 },
}

/// Compute the next outcome for a migration kind after a failed attempt.
#[must_use]
pub const fn next_kind_failure_transition(
    current_attempts: u32,
    max_attempts: u32,
) -> KindFailureTransition {
    let attempts = current_attempts.saturating_add(1);
    if attempts >= max_attempts {
        KindFailureTransition::BecomeExhausted { attempts }
    } else {
        KindFailureTransition::StayPending { attempts }
    }
}

/// Logical filesystem path slot in the bounded protocol model (`A -> B -> C`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub enum PathSlot {
    /// Initial path `A`.
    #[default]
    A = 0,
    /// Intermediate path `B`.
    B = 1,
    /// Final path `C`.
    C = 2,
    /// Unrelated extra path slot.
    Other = 3,
}

impl PathSlot {
    const fn index(self) -> usize {
        self as usize
    }
}

/// Total migration kinds modeled (`Bookmarks`, `DocumentNotes`, `FolderNotes`,
/// `LocalHistory`, `ClosedDrafts`, `RecentDocuments`).
///
/// Kind: out: tool; a verification model scope.
pub const PROTOCOL_KIND_COUNT: usize = 6;

/// Stage of an entry in the `Arc`-free protocol model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProtoStage {
    /// Recorded before the disk rename.
    PreRename {
        expected_identity: Option<FileIdentity>,
    },
    /// Disk rename succeeded; kinds may migrate.
    Committed,
    /// Ambiguous disk state on recovery; awaiting user Retry or Dismiss.
    NeedsAttention {
        expected_identity: Option<FileIdentity>,
    },
}

/// Per-kind state in the `Arc`-free protocol model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProtoKindState {
    /// Kind outcome.
    pub status: ProtoKindStatus,
    /// Failed attempts observed so far.
    pub attempts: u32,
}

/// One ledger entry in the `Arc`-free protocol model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProtoEntry {
    /// Generation identifier (non-zero).
    pub generation: MigrationGeneration,
    /// Source path slot.
    pub old_slot: PathSlot,
    /// Destination path slot.
    pub new_slot: PathSlot,
    /// Stage of the 2-phase rename.
    pub stage: ProtoStage,
    /// Per-kind progress across all 6 categories.
    pub kinds: [ProtoKindState; PROTOCOL_KIND_COUNT],
}

impl ProtoEntry {
    const fn new_pre_rename(
        generation: MigrationGeneration,
        old_slot: PathSlot,
        new_slot: PathSlot,
        expected_identity: Option<FileIdentity>,
    ) -> Self {
        Self {
            generation,
            old_slot,
            new_slot,
            stage: ProtoStage::PreRename { expected_identity },
            kinds: [ProtoKindState {
                status: ProtoKindStatus::Pending,
                attempts: 0,
            }; PROTOCOL_KIND_COUNT],
        }
    }

    /// Whether every tracked kind completed under `Committed`.
    #[must_use]
    pub const fn is_complete(&self) -> bool {
        if !matches!(self.stage, ProtoStage::Committed) {
            return false;
        }
        let mut idx = 0;
        while idx < PROTOCOL_KIND_COUNT {
            if !matches!(self.kinds[idx].status, ProtoKindStatus::Completed) {
                return false;
            }
            idx += 1;
        }
        true
    }
}

/// In-flight step of a tracked rename worker holding `migration_operation_lock`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActiveWorkerPhase {
    /// `PreRename` recorded; disk rename not yet executed.
    PreRenameRecorded,
    /// Disk rename succeeded; `Committed` not yet persisted.
    DiskRenamed,
    /// `Committed` persisted; migrating kinds sequentially.
    MigratingKinds { next_kind: usize },
}

/// Active worker holding `migration_operation_lock`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActiveRenameWorker {
    /// Generation of the active ledger entry.
    pub generation: MigrationGeneration,
    /// Current protocol phase inside the critical section.
    pub phase: ActiveWorkerPhase,
}

/// Result of one `MigrationProtocolModel` action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelStepOutcome {
    /// Step progressed cleanly.
    Ok,
    /// Refused because `migration_operation_lock` is currently held by another worker.
    BusyOperationLock,
    /// Refused because `begin_pre_rename` could not write `migration-ledger.json`.
    JournalUnavailable,
    /// Refused because destination already exists or source was missing; `PreRename` aborted.
    RenameRefusedOrFailed,
    /// No matching entry was present.
    EntryMissing,
}

/// Bounded `Arc`-free model of disk state + 2-phase ledger + sequential workers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MigrationProtocolModel {
    /// Maximum automatic retry attempts (`MAX_MIGRATION_ATTEMPTS`).
    pub max_attempts: u32,
    /// Next generation to allocate.
    pub next_generation: MigrationGeneration,
    /// Identity currently at each disk path slot (`A`, `B`, `C`, `Other`).
    pub disk_slots: [Option<FileIdentity>; 4],
    /// Whether each slot is readable (`false` models an `lstat` error).
    pub slot_readable: [bool; 4],
    /// Path slot where each of the 6 sidecar kinds currently lives.
    pub sidecars: [PathSlot; PROTOCOL_KIND_COUNT],
    /// Up to 2 persisted entries in `migration-ledger.json`.
    pub entries: [Option<ProtoEntry>; 2],
    /// Current holder of `migration_operation_lock`, if any.
    pub active_worker: Option<ActiveRenameWorker>,
}

impl MigrationProtocolModel {
    /// Create a fresh model with `file_identity` and all 6 sidecars at `PathSlot::A`.
    #[must_use]
    pub const fn new_at_a(file_identity: FileIdentity, max_attempts: u32) -> Self {
        Self {
            max_attempts,
            next_generation: MigrationGeneration::new(1),
            disk_slots: [Some(file_identity), None, None, None],
            slot_readable: [true; 4],
            sidecars: [PathSlot::A; PROTOCOL_KIND_COUNT],
            entries: [None, None],
            active_worker: None,
        }
    }

    /// Observe one slot using `lstat` semantics.
    #[must_use]
    pub const fn observe_slot(&self, slot: PathSlot) -> PreRenamePathObservation {
        let idx = slot.index();
        if !self.slot_readable[idx] {
            return PreRenamePathObservation::Unreadable;
        }
        match self.disk_slots[idx] {
            Some(id) => PreRenamePathObservation::Present(Some(id)),
            None => PreRenamePathObservation::Missing,
        }
    }

    fn find_entry_index(&self, generation: MigrationGeneration) -> Option<usize> {
        if self.entries[0].is_some_and(|e| e.generation == generation) {
            Some(0)
        } else if self.entries[1].is_some_and(|e| e.generation == generation) {
            Some(1)
        } else {
            None
        }
    }

    fn find_free_entry_slot(&self) -> Option<usize> {
        if self.entries[0].is_none() {
            Some(0)
        } else if self.entries[1].is_none() {
            Some(1)
        } else {
            None
        }
    }

    fn prune_completed(&mut self) {
        for slot in &mut self.entries {
            if slot.is_some_and(|e| e.is_complete()) {
                *slot = None;
            }
        }
    }

    /// Step 1: Acquire `migration_operation_lock` and write `PreRename` before touching disk.
    pub fn begin_pre_rename(
        &mut self,
        old_slot: PathSlot,
        new_slot: PathSlot,
        fail_ledger_write: bool,
    ) -> ModelStepOutcome {
        if self.active_worker.is_some() {
            return ModelStepOutcome::BusyOperationLock;
        }
        if fail_ledger_write {
            return ModelStepOutcome::JournalUnavailable;
        }
        let expected_identity = match self.observe_slot(old_slot) {
            PreRenamePathObservation::Present(id) => id,
            PreRenamePathObservation::Missing | PreRenamePathObservation::Unreadable => {
                return ModelStepOutcome::RenameRefusedOrFailed;
            }
        };
        self.prune_completed();
        let Some(entry_slot) = self.find_free_entry_slot() else {
            return ModelStepOutcome::JournalUnavailable;
        };
        let generation = self.next_generation;
        self.next_generation = self.next_generation.next();
        self.entries[entry_slot] = Some(ProtoEntry::new_pre_rename(
            generation,
            old_slot,
            new_slot,
            expected_identity,
        ));
        self.active_worker = Some(ActiveRenameWorker {
            generation,
            phase: ActiveWorkerPhase::PreRenameRecorded,
        });
        ModelStepOutcome::Ok
    }

    /// Step 2: Execute guarded disk rename; aborts `PreRename` on refusal/failure before rename.
    pub fn execute_disk_rename(&mut self, fail_or_refuse: bool) -> ModelStepOutcome {
        let Some(worker) = self.active_worker else {
            return ModelStepOutcome::EntryMissing;
        };
        if !matches!(worker.phase, ActiveWorkerPhase::PreRenameRecorded) {
            return ModelStepOutcome::EntryMissing;
        }
        let Some(entry_idx) = self.find_entry_index(worker.generation) else {
            return ModelStepOutcome::EntryMissing;
        };
        let Some(entry) = self.entries[entry_idx] else {
            return ModelStepOutcome::EntryMissing;
        };
        let old_idx = entry.old_slot.index();
        let new_idx = entry.new_slot.index();
        if fail_or_refuse
            || old_idx == new_idx
            || self.disk_slots[old_idx].is_none()
            || self.disk_slots[new_idx].is_some()
        {
            self.entries[entry_idx] = None;
            self.active_worker = None;
            return ModelStepOutcome::RenameRefusedOrFailed;
        }
        self.disk_slots[new_idx] = self.disk_slots[old_idx].take();
        self.active_worker = Some(ActiveRenameWorker {
            generation: worker.generation,
            phase: ActiveWorkerPhase::DiskRenamed,
        });
        ModelStepOutcome::Ok
    }

    /// Step 3: Promote `PreRename` to `Committed` immediately after disk rename succeeds.
    pub fn commit_rename(&mut self, fail_ledger_write: bool) -> ModelStepOutcome {
        let Some(worker) = self.active_worker else {
            return ModelStepOutcome::EntryMissing;
        };
        if !matches!(worker.phase, ActiveWorkerPhase::DiskRenamed) {
            return ModelStepOutcome::EntryMissing;
        }
        if fail_ledger_write {
            return ModelStepOutcome::JournalUnavailable;
        }
        let Some(entry_idx) = self.find_entry_index(worker.generation) else {
            return ModelStepOutcome::EntryMissing;
        };
        if let Some(ref mut entry) = self.entries[entry_idx] {
            entry.stage = ProtoStage::Committed;
        }
        self.active_worker = Some(ActiveRenameWorker {
            generation: worker.generation,
            phase: ActiveWorkerPhase::MigratingKinds { next_kind: 0 },
        });
        ModelStepOutcome::Ok
    }

    /// Step 4: Execute the next migration kind sequentially inside `migration_operation_lock`.
    pub fn step_next_kind(&mut self, fail_kind: bool) -> ModelStepOutcome {
        let Some(worker) = self.active_worker else {
            return ModelStepOutcome::EntryMissing;
        };
        let ActiveWorkerPhase::MigratingKinds { next_kind } = worker.phase else {
            return ModelStepOutcome::EntryMissing;
        };
        if next_kind >= PROTOCOL_KIND_COUNT {
            return ModelStepOutcome::EntryMissing;
        }
        let Some(entry_idx) = self.find_entry_index(worker.generation) else {
            return ModelStepOutcome::EntryMissing;
        };
        let Some(mut entry) = self.entries[entry_idx] else {
            return ModelStepOutcome::EntryMissing;
        };

        if fail_kind {
            match next_kind_failure_transition(entry.kinds[next_kind].attempts, self.max_attempts) {
                KindFailureTransition::StayPending { attempts } => {
                    entry.kinds[next_kind] = ProtoKindState {
                        status: ProtoKindStatus::Pending,
                        attempts,
                    };
                }
                KindFailureTransition::BecomeExhausted { attempts } => {
                    entry.kinds[next_kind] = ProtoKindState {
                        status: ProtoKindStatus::Exhausted,
                        attempts,
                    };
                }
            }
        } else {
            if self.sidecars[next_kind] == entry.old_slot {
                self.sidecars[next_kind] = entry.new_slot;
            }
            entry.kinds[next_kind].status = ProtoKindStatus::Completed;
        }

        self.entries[entry_idx] = Some(entry);
        let next = next_kind + 1;
        if next >= PROTOCOL_KIND_COUNT {
            self.prune_completed();
            self.active_worker = None;
        } else {
            self.active_worker = Some(ActiveRenameWorker {
                generation: worker.generation,
                phase: ActiveWorkerPhase::MigratingKinds { next_kind: next },
            });
        }
        ModelStepOutcome::Ok
    }

    /// Release `migration_operation_lock` on process crash (in-memory state disappears;
    /// disk slots, sidecars, and persisted ledger entries remain).
    pub const fn simulate_crash(&mut self) {
        self.active_worker = None;
    }

    /// Startup reconciliation for one entry index.
    pub fn reconcile_entry(&mut self, entry_idx: usize, fail_kind: bool) -> ModelStepOutcome {
        if self.active_worker.is_some() {
            return ModelStepOutcome::BusyOperationLock;
        }
        let Some(mut entry) = self.entries[entry_idx] else {
            return ModelStepOutcome::EntryMissing;
        };
        match entry.stage {
            ProtoStage::PreRename { expected_identity } => {
                let old_obs = self.observe_slot(entry.old_slot);
                let new_obs = self.observe_slot(entry.new_slot);
                match resolve_pre_rename_disk_state(expected_identity, old_obs, new_obs) {
                    PreRenameResolution::AbortUnstarted => {
                        self.entries[entry_idx] = None;
                        return ModelStepOutcome::Ok;
                    }
                    PreRenameResolution::PromoteToCommitted => {
                        entry.stage = ProtoStage::Committed;
                        self.entries[entry_idx] = Some(entry);
                    }
                    PreRenameResolution::MarkNeedsAttention => {
                        entry.stage = ProtoStage::NeedsAttention { expected_identity };
                        self.entries[entry_idx] = Some(entry);
                        return ModelStepOutcome::Ok;
                    }
                }
            }
            ProtoStage::NeedsAttention { .. } => {
                return ModelStepOutcome::Ok;
            }
            ProtoStage::Committed => {}
        }

        let mut kind_idx = 0;
        while kind_idx < PROTOCOL_KIND_COUNT {
            let ks = entry.kinds[kind_idx];
            match classify_kind_for_reconcile(ks.status, ks.attempts, self.max_attempts) {
                KindRetryDisposition::AlreadyCompleted | KindRetryDisposition::AlreadyExhausted => {
                }
                KindRetryDisposition::SkipAndMarkExhausted => {
                    entry.kinds[kind_idx].status = ProtoKindStatus::Exhausted;
                }
                KindRetryDisposition::AttemptRetry => {
                    if fail_kind {
                        match next_kind_failure_transition(ks.attempts, self.max_attempts) {
                            KindFailureTransition::StayPending { attempts } => {
                                entry.kinds[kind_idx] = ProtoKindState {
                                    status: ProtoKindStatus::Pending,
                                    attempts,
                                };
                            }
                            KindFailureTransition::BecomeExhausted { attempts } => {
                                entry.kinds[kind_idx] = ProtoKindState {
                                    status: ProtoKindStatus::Exhausted,
                                    attempts,
                                };
                            }
                        }
                    } else {
                        if self.sidecars[kind_idx] == entry.old_slot {
                            self.sidecars[kind_idx] = entry.new_slot;
                        }
                        entry.kinds[kind_idx].status = ProtoKindStatus::Completed;
                    }
                }
            }
            kind_idx += 1;
        }
        self.entries[entry_idx] = Some(entry);
        self.prune_completed();
        ModelStepOutcome::Ok
    }

    /// Explicit user Retry from `Preferences > Data` (`M-9`).
    pub fn retry_entry(&mut self, entry_idx: usize, fail_kind: bool) -> ModelStepOutcome {
        if self.active_worker.is_some() {
            return ModelStepOutcome::BusyOperationLock;
        }
        let Some(mut entry) = self.entries[entry_idx] else {
            return ModelStepOutcome::EntryMissing;
        };
        match entry.stage {
            ProtoStage::NeedsAttention { expected_identity } => {
                entry.stage = ProtoStage::PreRename { expected_identity };
            }
            ProtoStage::Committed => {
                let mut idx = 0;
                while idx < PROTOCOL_KIND_COUNT {
                    if matches!(entry.kinds[idx].status, ProtoKindStatus::Exhausted) {
                        entry.kinds[idx] = ProtoKindState {
                            status: ProtoKindStatus::Pending,
                            attempts: 0,
                        };
                    }
                    idx += 1;
                }
            }
            ProtoStage::PreRename { .. } => {}
        }
        self.entries[entry_idx] = Some(entry);
        self.reconcile_entry(entry_idx, fail_kind)
    }

    /// Explicit user Dismiss from `Preferences > Data` (`M-9`).
    pub fn dismiss_entry(&mut self, entry_idx: usize) -> ModelStepOutcome {
        if self.entries[entry_idx].is_none() {
            return ModelStepOutcome::EntryMissing;
        }
        self.entries[entry_idx] = None;
        ModelStepOutcome::Ok
    }
}
