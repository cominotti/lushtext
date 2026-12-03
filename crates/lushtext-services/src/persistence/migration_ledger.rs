// SPDX-License-Identifier: GPL-3.0-or-later

//! Durable retry ledger for post-rename sidecar and local-history migrations.
//!
//! Rename workflows update user files first, then migrate app-owned sidecars in
//! background workers. This service records that follow-up work before it runs
//! and retries incomplete kinds on later startup without a tight retry loop.

#[path = "migration_ledger/tracked_move.rs"]
mod tracked_move;
#[path = "migration_ledger/tracked_rename.rs"]
mod tracked_rename;

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};

use crate::filesystem::metadata as fs_metadata;
use crate::persistence::app_data_layout::{AppDataLayout, AppDataLocation};
use crate::persistence::json_format::KIND_MIGRATION_LEDGER;
use crate::persistence::recovery_metadata::{
    RecoveryDiagnostic, RecoveryLoad, RecoveryLoadConfig, RecoveryMetadataClass,
    RecoveryMetadataError, load_enveloped_json_or_default, save_enveloped_json_path,
};
use crate::{
    notes::bookmark_service, notes::document_note_service, notes::folder_note_service,
    persistence::draft_service, persistence::local_history_service, persistence::recent_documents,
};
use lushtext_model::persistence::migration_ledger::{
    MigrationEntry, MigrationKind, MigrationKindState, MigrationLedgerDocument, MigrationStage,
    protocol::{
        self, KindFailureTransition, KindRetryDisposition, PreRenamePathObservation,
        PreRenameResolution,
    },
};
use lushtext_model::values::{FileIdentity, MigrationGeneration, SharedPath, SharedStr, UnixSecs};

/// Typed errors returned by migration-ledger tracking, update, and reconciliation operations.
#[derive(Debug, thiserror::Error)]
pub enum MigrationLedgerError {
    /// Process-local mutex serializing ledger load/mutate/save cycles was poisoned.
    #[error("migration-ledger lock poisoned")]
    LockPoisoned,
    /// Process-local mutex serializing tracked rename operations was poisoned.
    #[error("migration-operation lock poisoned")]
    OperationLockPoisoned,
    /// Existing migration ledger metadata could not be quarantined or safely replaced.
    #[error("migration ledger is not safe to replace at {}: {detail}", path.display())]
    UnsafeReplacement {
        /// Ledger file path that could not be replaced safely.
        path: PathBuf,
        /// Recovery diagnostics preventing replacement.
        detail: String,
    },
    /// Writing the migration ledger file failed.
    #[error("failed to save {}: {source}", path.display())]
    Save {
        /// Ledger file path that could not be written.
        path: PathBuf,
        /// Underlying recovery-metadata write error.
        #[source]
        source: RecoveryMetadataError,
    },
    /// A tracked rename operation or kind migration returned a typed error.
    #[error(transparent)]
    Operation(Box<dyn std::error::Error + Send + Sync>),
}

#[derive(Debug, thiserror::Error)]
enum ReconcileKindError {
    #[error(transparent)]
    Bookmarks(#[from] bookmark_service::BookmarkServiceError),
    #[error(transparent)]
    DocumentNotes(#[from] document_note_service::DocumentNoteError),
    #[error(transparent)]
    FolderNotes(#[from] folder_note_service::FolderNoteError),
    #[error(transparent)]
    LocalHistory(#[from] local_history_service::LocalHistoryError),
    #[error(transparent)]
    ClosedDrafts(#[from] draft_service::DraftPathMigrationError),
    #[error(transparent)]
    RecentDocuments(#[from] recent_documents::RecentDocumentsError),
}

pub use tracked_move::{
    MoveTargetKind, TrackedMoveError, TrackedMoveRequest, execute_tracked_move,
};
pub use tracked_rename::{
    TrackedRenameDurability, TrackedRenameError, TrackedRenameOutcome, TrackedRenameRequest,
    execute_tracked_rename,
};

/// Summary of an unresolved ledger entry requiring explicit Retry or Dismiss in Preferences.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionableMigrationEntry {
    /// Unique ledger generation for Retry / Dismiss commands.
    pub generation: MigrationGeneration,
    /// Source path recorded before the rename.
    pub old_path: SharedPath,
    /// Destination path recorded for the rename.
    pub new_path: SharedPath,
    /// Current entry stage (`NeedsAttention` or `Committed` with exhausted kinds).
    pub stage: MigrationStage,
    /// Incomplete kinds (`Pending` or `Exhausted`) attached to this entry.
    pub incomplete_kinds: Vec<MigrationKindState>,
    /// Last modification timestamp in Unix seconds.
    pub updated_at_secs: UnixSecs,
}

/// Stop automatic startup retry after this many failures for one kind.
///
/// Kind: retry budget; 3 rounded up to a power of two
/// (`power-of-two-thresholds` D6).
pub const MAX_MIGRATION_ATTEMPTS: u32 = 4;

fn ledger_lock() -> &'static Mutex<()> {
    // Process-local mutex serializes the JSON load/mutate/save cycle so
    // concurrent completions do not overwrite attempts or stale generations.
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

/// Serializes a **whole tracked rename** — its ledger entry and every kind — not
/// just ledger writes, and not merely one kind at a time.
///
/// `ledger_lock` protects the ledger's own load/mutate/save cycle, which is a
/// different and much shorter critical section than the migration itself.
///
/// Lock ordering is always **operation → ledger**, never the reverse: nothing
/// holding `ledger_lock` acquires this one.
pub(crate) fn migration_operation_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

/// Result of a ledger state mutation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LedgerUpdateOutcome {
    /// The ledger entry and kind were found and updated.
    Updated,
    /// The generation no longer exists, usually because newer work completed it.
    EntryMissing,
    /// The entry exists but does not track the requested kind.
    KindMissing,
}

/// One retry or skip diagnostic emitted while reconciling pending migrations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationDiagnostic {
    /// Entry generation that produced the diagnostic.
    pub generation: MigrationGeneration,
    /// Data category affected by the diagnostic.
    pub kind: MigrationKind,
    /// Human-readable diagnostic summary.
    pub message: String,
}

/// Aggregate result from one reconciliation pass.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct MigrationReconcileReport {
    /// Number of incomplete kinds considered for retry.
    pub considered: usize,
    /// Number of kinds retried during this pass.
    pub attempted: usize,
    /// Number of kinds completed during this pass.
    pub completed: usize,
    /// Number of kinds skipped because their failure budget is exhausted.
    pub skipped: usize,
    /// Number of interrupted `PreRename` entries aborted because the disk rename never ran.
    pub aborted_pre_rename: usize,
    /// Number of interrupted `PreRename` entries promoted to `Committed` because disk rename completed.
    pub promoted_pre_rename: usize,
    /// Number of entries in `NeedsAttention` awaiting manual Retry/Dismiss.
    pub needs_attention: usize,
    /// Number of kinds currently in `Exhausted` awaiting manual Retry/Dismiss.
    pub exhausted_kinds: usize,
    /// Retry failures and skipped-kind summaries.
    pub diagnostics: Vec<MigrationDiagnostic>,
}

/// Path to the durable migration ledger file.
#[must_use]
pub fn ledger_path(data_dir: &Path) -> std::path::PathBuf {
    AppDataLayout::new(data_dir).path(AppDataLocation::MigrationLedger)
}

/// Load the migration ledger through recovery-aware metadata handling.
#[must_use]
pub fn load_recovering(data_dir: &Path) -> RecoveryLoad<MigrationLedgerDocument> {
    let path = ledger_path(data_dir);
    load_enveloped_json_or_default(
        &RecoveryLoadConfig::new(data_dir, &path, RecoveryMetadataClass::MigrationLedger),
        KIND_MIGRATION_LEDGER,
    )
}

/// Record a 2-phase `PreRename` ledger entry *before* executing the filesystem rename.
///
/// # Errors
///
/// Returns an error if the ledger is unsafe to replace or cannot be written.
pub fn begin_pre_rename(
    data_dir: &Path,
    old_path: &Path,
    new_path: &Path,
    expected_identity: Option<FileIdentity>,
    kinds: &[MigrationKind],
) -> Result<MigrationGeneration, MigrationLedgerError> {
    let _guard = ledger_lock()
        .lock()
        .map_err(|_| MigrationLedgerError::LockPoisoned)?;
    let now = UnixSecs::now();
    let mut ledger = load_for_update(data_dir)?;
    ledger.remove_completed();

    let generation = ledger.allocate_generation();
    ledger.entries.push(MigrationEntry::pre_rename(
        generation,
        old_path.to_path_buf(),
        new_path.to_path_buf(),
        expected_identity,
        kinds,
        now,
    ));
    save(data_dir, &ledger)?;
    Ok(generation)
}

/// Outcome of removing an unstarted `PreRename` entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreRenameAbortOutcome {
    /// The `PreRename` entry was removed before touching sidecars.
    Aborted,
    /// The generation was missing or no longer in `PreRename`.
    Skipped,
}

/// Outcome of dismissing an actionable ledger entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryDismissOutcome {
    /// The entry was permanently removed from the ledger.
    Dismissed,
    /// No matching entry existed for the generation.
    EntryMissing,
}

/// Remove an unstarted `PreRename` ledger entry when the disk rename refused or failed before moving.
///
/// # Errors
///
/// Returns an error if the ledger cannot be loaded or saved.
pub fn abort_pre_rename(
    data_dir: &Path,
    generation: MigrationGeneration,
) -> Result<PreRenameAbortOutcome, MigrationLedgerError> {
    let _guard = ledger_lock()
        .lock()
        .map_err(|_| MigrationLedgerError::LockPoisoned)?;
    let mut ledger = load_for_update(data_dir)?;
    let Some(entry) = ledger.entry_mut(generation) else {
        return Ok(PreRenameAbortOutcome::Skipped);
    };
    if !entry.is_pre_rename() {
        return Ok(PreRenameAbortOutcome::Skipped);
    }
    ledger.remove_entry(generation);
    save(data_dir, &ledger)?;
    Ok(PreRenameAbortOutcome::Aborted)
}

/// Promote a `PreRename` entry to `Committed` after the disk rename succeeded.
///
/// # Errors
///
/// Returns an error if the ledger cannot be loaded or saved.
pub fn commit_rename(
    data_dir: &Path,
    generation: MigrationGeneration,
) -> Result<LedgerUpdateOutcome, MigrationLedgerError> {
    let _guard = ledger_lock()
        .lock()
        .map_err(|_| MigrationLedgerError::LockPoisoned)?;
    let now = UnixSecs::now();
    let mut ledger = load_for_update(data_dir)?;
    let Some(entry) = ledger.entry_mut(generation) else {
        return Ok(LedgerUpdateOutcome::EntryMissing);
    };
    if entry.is_pre_rename() {
        entry.stage = MigrationStage::Committed;
        entry.updated_at_secs = now;
        ledger.remove_completed();
        save(data_dir, &ledger)?;
    }
    Ok(LedgerUpdateOutcome::Updated)
}

fn mark_needs_attention(
    data_dir: &Path,
    generation: MigrationGeneration,
    reason: SharedStr,
) -> Result<LedgerUpdateOutcome, MigrationLedgerError> {
    let _guard = ledger_lock()
        .lock()
        .map_err(|_| MigrationLedgerError::LockPoisoned)?;
    let now = UnixSecs::now();
    let mut ledger = load_for_update(data_dir)?;
    let Some(entry) = ledger.entry_mut(generation) else {
        return Ok(LedgerUpdateOutcome::EntryMissing);
    };
    let expected_identity = match &entry.stage {
        MigrationStage::PreRename { expected_identity }
        | MigrationStage::NeedsAttention {
            expected_identity, ..
        } => *expected_identity,
        MigrationStage::Committed => None,
    };
    entry.stage = MigrationStage::NeedsAttention {
        reason,
        expected_identity,
    };
    entry.updated_at_secs = now;
    save(data_dir, &ledger)?;
    Ok(LedgerUpdateOutcome::Updated)
}

/// Record or extend a committed pending rename migration entry.
///
/// Prefer [`execute_tracked_rename`] for live user renames; this helper remains
/// for already-renamed integration fixtures and recovery tests.
///
/// # Errors
///
/// Returns an error if the ledger is unsafe to replace or cannot be written.
pub fn record_pending(
    data_dir: &Path,
    old_path: &Path,
    new_path: &Path,
    kinds: &[MigrationKind],
) -> Result<MigrationGeneration, MigrationLedgerError> {
    let _guard = ledger_lock()
        .lock()
        .map_err(|_| MigrationLedgerError::LockPoisoned)?;
    let now = UnixSecs::now();
    let mut ledger = load_for_update(data_dir)?;
    ledger.remove_completed();

    if let Some(entry) = ledger
        .entries
        .iter_mut()
        .find(|entry| entry.matches_paths(old_path, new_path) && entry.is_committed())
    {
        entry.ensure_kinds(kinds, now);
        let generation = entry.generation;
        save(data_dir, &ledger)?;
        return Ok(generation);
    }

    let generation = ledger.allocate_generation();
    ledger.entries.push(MigrationEntry::new(
        generation,
        old_path.to_path_buf(),
        new_path.to_path_buf(),
        kinds,
        now,
    ));
    save(data_dir, &ledger)?;
    Ok(generation)
}

/// Mark one migration kind as completed.
///
/// # Errors
///
/// Returns an error if the ledger cannot be written.
pub fn mark_kind_completed(
    data_dir: &Path,
    generation: MigrationGeneration,
    kind: MigrationKind,
) -> Result<LedgerUpdateOutcome, MigrationLedgerError> {
    update_kind_state(data_dir, generation, kind, |state, now| {
        state.mark_completed(now);
    })
}

/// Mark one migration kind as failed and increment its attempt count, transitioning
/// to `Exhausted` once `MAX_MIGRATION_ATTEMPTS` is reached.
///
/// # Errors
///
/// Returns an error if the ledger cannot be written.
pub fn mark_kind_failed(
    data_dir: &Path,
    generation: MigrationGeneration,
    kind: MigrationKind,
    error: &(impl std::fmt::Display + ?Sized),
) -> Result<LedgerUpdateOutcome, MigrationLedgerError> {
    let detail = error.to_string();
    update_kind_state(data_dir, generation, kind, move |state, now| {
        state.record_failure_with_limit(now, detail, MAX_MIGRATION_ATTEMPTS);
    })
}

fn mark_kind_failed_at_limit(
    data_dir: &Path,
    generation: MigrationGeneration,
    kind: MigrationKind,
    error: &(impl std::fmt::Display + ?Sized),
) -> Result<Option<KindFailureTransition>, MigrationLedgerError> {
    let detail = error.to_string();
    let mut transition = None;
    let outcome = update_kind_state(data_dir, generation, kind, |state, now| {
        transition = Some(protocol::next_kind_failure_transition(
            state.attempts(),
            MAX_MIGRATION_ATTEMPTS,
        ));
        state.record_failure_with_limit(now, detail, MAX_MIGRATION_ATTEMPTS);
    })?;
    if outcome == LedgerUpdateOutcome::Updated {
        Ok(transition)
    } else {
        Ok(None)
    }
}

fn mark_kind_exhausted(
    data_dir: &Path,
    generation: MigrationGeneration,
    kind: MigrationKind,
) -> Result<LedgerUpdateOutcome, MigrationLedgerError> {
    update_kind_state(data_dir, generation, kind, |state, now| {
        state.mark_exhausted(now);
    })
}

/// A rename whose ledger entry and every kind run inside one critical section.
pub struct TrackedRename {
    /// Live operation-lock guard. Dropping this ends the rename's exclusivity.
    _guard: MutexGuard<'static, ()>,
    /// Ledger generation `record_pending` allocated for this rename.
    generation: MigrationGeneration,
}

impl TrackedRename {
    /// Return the ledger generation this rename's kinds complete against.
    #[must_use]
    pub const fn generation(&self) -> MigrationGeneration {
        self.generation
    }

    /// Run one migration kind and record its result against this rename.
    ///
    /// # Errors
    ///
    /// Returns the migration error, or a ledger update error if state
    /// persistence fails after the migration operation succeeds.
    pub fn run_kind<T, E: std::error::Error + Send + Sync + 'static>(
        &self,
        data_dir: &Path,
        kind: MigrationKind,
        operation: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, MigrationLedgerError> {
        match operation() {
            Ok(value) => {
                mark_kind_completed(data_dir, self.generation, kind)?;
                Ok(value)
            }
            Err(error) => {
                if let Err(ledger_error) = mark_kind_failed(data_dir, self.generation, kind, &error)
                {
                    tracing::warn!(
                        "Failed to update migration ledger after {} failure: {ledger_error}",
                        kind.label()
                    );
                }
                Err(MigrationLedgerError::Operation(Box::new(error)))
            }
        }
    }
}

/// Record a rename's pending kinds and run all of them under one lock.
///
/// # Errors
///
/// Returns an error if the ledger entry cannot be recorded, or whatever `body`
/// returns.
pub fn run_tracked_rename<T, E: std::error::Error + Send + Sync + 'static>(
    data_dir: &Path,
    old_path: &Path,
    new_path: &Path,
    kinds: &[MigrationKind],
    body: impl FnOnce(&TrackedRename) -> Result<T, E>,
) -> Result<T, MigrationLedgerError> {
    let rename = TrackedRename {
        _guard: migration_operation_lock()
            .lock()
            .map_err(|_| MigrationLedgerError::OperationLockPoisoned)?,
        generation: record_pending(data_dir, old_path, new_path, kinds)?,
    };
    body(&rename).map_err(|error| MigrationLedgerError::Operation(Box::new(error)))
}

/// Retry all recoverable migration entries and resolve interrupted `PreRename` entries.
///
/// # Errors
///
/// Returns an error if the ledger cannot be loaded or updated. Individual
/// migration failures are reported in the returned diagnostics and left pending
/// (or transitioned to `Exhausted` at `MAX_MIGRATION_ATTEMPTS`).
pub fn reconcile_pending(
    data_dir: &Path,
) -> Result<MigrationReconcileReport, MigrationLedgerError> {
    let operation_guard = migration_operation_lock()
        .lock()
        .map_err(|_| MigrationLedgerError::OperationLockPoisoned)?;
    let load = load_recovering(data_dir);
    ensure_replacement_allowed(data_dir, &load)?;

    let mut report = MigrationReconcileReport::default();
    let generations: Vec<MigrationGeneration> =
        load.value.entries.iter().map(|e| e.generation).collect();

    for generation in generations {
        reconcile_entry_locked(data_dir, generation, &mut report, &operation_guard)?;
    }

    Ok(report)
}

/// List ledger entries requiring user action (`NeedsAttention` or `Exhausted` kinds).
///
/// # Errors
///
/// Returns an error if the ledger lock is poisoned or replacement is unsafe.
pub fn list_actionable_entries(
    data_dir: &Path,
) -> Result<Vec<ActionableMigrationEntry>, MigrationLedgerError> {
    let _guard = ledger_lock()
        .lock()
        .map_err(|_| MigrationLedgerError::LockPoisoned)?;
    let ledger = load_for_update(data_dir)?;
    Ok(ledger
        .entries
        .into_iter()
        .filter(MigrationEntry::is_actionable)
        .map(|entry| ActionableMigrationEntry {
            generation: entry.generation,
            old_path: entry.old_path,
            new_path: entry.new_path,
            stage: entry.stage,
            incomplete_kinds: entry
                .kinds
                .into_iter()
                .filter(|state| !state.is_completed())
                .collect(),
            updated_at_secs: entry.updated_at_secs,
        })
        .collect())
}

/// Explicitly retry an `Exhausted` or `NeedsAttention` entry by generation.
///
/// # Errors
///
/// Returns an error if the ledger cannot be loaded, reset, or updated.
pub fn retry_entry(
    data_dir: &Path,
    generation: MigrationGeneration,
) -> Result<MigrationReconcileReport, MigrationLedgerError> {
    let operation_guard = migration_operation_lock()
        .lock()
        .map_err(|_| MigrationLedgerError::OperationLockPoisoned)?;

    {
        let _ledger_guard = ledger_lock()
            .lock()
            .map_err(|_| MigrationLedgerError::LockPoisoned)?;
        let now = UnixSecs::now();
        let mut ledger = load_for_update(data_dir)?;
        let Some(entry) = ledger.entry_mut(generation) else {
            return Ok(MigrationReconcileReport::default());
        };
        if let MigrationStage::NeedsAttention {
            expected_identity, ..
        } = entry.stage
        {
            entry.stage = MigrationStage::PreRename { expected_identity };
        }
        for state in &mut entry.kinds {
            if state.is_exhausted() {
                state.reset_for_retry(now);
            }
        }
        entry.updated_at_secs = now;
        save(data_dir, &ledger)?;
    }

    let mut report = MigrationReconcileReport::default();
    reconcile_entry_locked(data_dir, generation, &mut report, &operation_guard)?;
    Ok(report)
}

/// Dismiss an unresolved entry permanently from `migration-ledger.json`.
///
/// # Errors
///
/// Returns an error if the ledger lock is poisoned or saving fails.
pub fn dismiss_entry(
    data_dir: &Path,
    generation: MigrationGeneration,
) -> Result<EntryDismissOutcome, MigrationLedgerError> {
    let _operation_guard = migration_operation_lock()
        .lock()
        .map_err(|_| MigrationLedgerError::OperationLockPoisoned)?;
    let _ledger_guard = ledger_lock()
        .lock()
        .map_err(|_| MigrationLedgerError::LockPoisoned)?;
    let mut ledger = load_for_update(data_dir)?;
    let removed = ledger.remove_entry(generation);
    if removed {
        save(data_dir, &ledger)?;
        Ok(EntryDismissOutcome::Dismissed)
    } else {
        Ok(EntryDismissOutcome::EntryMissing)
    }
}

fn observe_path_for_pre_rename(path: &Path) -> PreRenamePathObservation {
    match fs_metadata::link_identity(path) {
        Ok(id) => PreRenamePathObservation::Present(id),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => PreRenamePathObservation::Missing,
        Err(_) => PreRenamePathObservation::Unreadable,
    }
}

fn reconcile_entry_locked(
    data_dir: &Path,
    generation: MigrationGeneration,
    report: &mut MigrationReconcileReport,
    _operation_guard: &MutexGuard<'static, ()>,
) -> Result<(), MigrationLedgerError> {
    let entry = {
        let _ledger_guard = ledger_lock()
            .lock()
            .map_err(|_| MigrationLedgerError::LockPoisoned)?;
        let ledger = load_for_update(data_dir)?;
        let Some(entry) = ledger
            .entries
            .into_iter()
            .find(|entry| entry.generation == generation)
        else {
            return Ok(());
        };
        entry
    };

    match &entry.stage {
        MigrationStage::PreRename { expected_identity } => {
            let old_obs = observe_path_for_pre_rename(&entry.old_path);
            let new_obs = observe_path_for_pre_rename(&entry.new_path);
            match protocol::resolve_pre_rename_disk_state(*expected_identity, old_obs, new_obs) {
                PreRenameResolution::AbortUnstarted => {
                    abort_pre_rename(data_dir, entry.generation)?;
                    report.aborted_pre_rename += 1;
                    return Ok(());
                }
                PreRenameResolution::PromoteToCommitted => {
                    commit_rename(data_dir, entry.generation)?;
                    report.promoted_pre_rename += 1;
                }
                PreRenameResolution::MarkNeedsAttention => {
                    let reason = SharedStr::from(format!(
                        "Ambiguous disk state for rename {} -> {}: manual verification required",
                        entry.old_path.as_path().display(),
                        entry.new_path.as_path().display()
                    ));
                    mark_needs_attention(data_dir, entry.generation, reason.clone())?;
                    report.needs_attention += 1;
                    let diag_kind = entry
                        .kinds
                        .first()
                        .map_or(MigrationKind::Bookmarks, |s| s.kind);
                    report.diagnostics.push(MigrationDiagnostic {
                        generation: entry.generation,
                        kind: diag_kind,
                        message: reason.to_string(),
                    });
                    return Ok(());
                }
            }
        }
        MigrationStage::NeedsAttention { reason, .. } => {
            report.needs_attention += 1;
            let diag_kind = entry
                .kinds
                .first()
                .map_or(MigrationKind::Bookmarks, |s| s.kind);
            report.diagnostics.push(MigrationDiagnostic {
                generation: entry.generation,
                kind: diag_kind,
                message: reason.to_string(),
            });
            return Ok(());
        }
        MigrationStage::Committed => {}
    }

    for state in entry.kinds.iter().filter(|state| !state.is_completed()) {
        report.considered += 1;
        match protocol::classify_kind_for_reconcile(
            state.proto_status(),
            state.attempts(),
            MAX_MIGRATION_ATTEMPTS,
        ) {
            KindRetryDisposition::AlreadyCompleted => {}
            KindRetryDisposition::AlreadyExhausted => {
                report.skipped += 1;
                report.exhausted_kinds += 1;
                report.diagnostics.push(MigrationDiagnostic {
                    generation: entry.generation,
                    kind: state.kind,
                    message: format!(
                        "{} migration exhausted retries after {} attempts",
                        state.kind.label(),
                        state.attempts()
                    ),
                });
            }
            KindRetryDisposition::SkipAndMarkExhausted => {
                mark_kind_exhausted(data_dir, entry.generation, state.kind)?;
                report.skipped += 1;
                report.exhausted_kinds += 1;
                report.diagnostics.push(MigrationDiagnostic {
                    generation: entry.generation,
                    kind: state.kind,
                    message: format!(
                        "{} migration reached retry limit after {} attempts",
                        state.kind.label(),
                        state.attempts()
                    ),
                });
            }
            KindRetryDisposition::AttemptRetry => {
                report.attempted += 1;
                match run_migration_kind(data_dir, &entry, state.kind) {
                    Ok(()) => {
                        let outcome = mark_kind_completed(data_dir, entry.generation, state.kind)?;
                        if outcome == LedgerUpdateOutcome::Updated {
                            report.completed += 1;
                        }
                    }
                    Err(error) => {
                        if let Some(KindFailureTransition::BecomeExhausted { .. }) =
                            mark_kind_failed_at_limit(
                                data_dir,
                                entry.generation,
                                state.kind,
                                &error,
                            )?
                        {
                            report.exhausted_kinds += 1;
                        }
                        report.diagnostics.push(MigrationDiagnostic {
                            generation: entry.generation,
                            kind: state.kind,
                            message: error.to_string(),
                        });
                    }
                }
            }
        }
    }

    Ok(())
}

fn ensure_replacement_allowed(
    data_dir: &Path,
    load: &RecoveryLoad<MigrationLedgerDocument>,
) -> Result<(), MigrationLedgerError> {
    if !load.replacement_allowed() {
        let detail = load
            .diagnostics
            .iter()
            .map(RecoveryDiagnostic::summary)
            .collect::<Vec<_>>()
            .join("; ");
        return Err(MigrationLedgerError::UnsafeReplacement {
            path: ledger_path(data_dir),
            detail,
        });
    }
    Ok(())
}

fn load_for_update(data_dir: &Path) -> Result<MigrationLedgerDocument, MigrationLedgerError> {
    let load = load_recovering(data_dir);
    ensure_replacement_allowed(data_dir, &load)?;
    Ok(load.value)
}

fn save(data_dir: &Path, ledger: &MigrationLedgerDocument) -> Result<(), MigrationLedgerError> {
    let path = ledger_path(data_dir);
    let config = RecoveryLoadConfig::new(data_dir, &path, RecoveryMetadataClass::MigrationLedger);
    let diagnostics = save_enveloped_json_path(&config, KIND_MIGRATION_LEDGER, ledger)
        .map_err(|source| MigrationLedgerError::Save { path, source })?;
    for diagnostic in diagnostics {
        tracing::warn!("{}", diagnostic.summary());
    }
    Ok(())
}

fn update_kind_state(
    data_dir: &Path,
    generation: MigrationGeneration,
    kind: MigrationKind,
    update: impl FnOnce(&mut MigrationKindState, UnixSecs),
) -> Result<LedgerUpdateOutcome, MigrationLedgerError> {
    let _guard = ledger_lock()
        .lock()
        .map_err(|_| MigrationLedgerError::LockPoisoned)?;
    let now = UnixSecs::now();
    let mut ledger = load_for_update(data_dir)?;
    let Some(entry) = ledger.entry_mut(generation) else {
        return Ok(LedgerUpdateOutcome::EntryMissing);
    };
    let Some(state) = entry.kind_state_mut(kind) else {
        return Ok(LedgerUpdateOutcome::KindMissing);
    };

    update(state, now);
    entry.updated_at_secs = now;
    ledger.remove_completed();
    save(data_dir, &ledger)?;
    Ok(LedgerUpdateOutcome::Updated)
}

fn run_migration_kind(
    data_dir: &Path,
    entry: &MigrationEntry,
    kind: MigrationKind,
) -> Result<(), ReconcileKindError> {
    let old_path = entry.old_path.as_path();
    let new_path = entry.new_path.as_path();
    match kind {
        MigrationKind::Bookmarks => {
            bookmark_service::move_path_tree(data_dir, old_path, new_path)?;
        }
        MigrationKind::DocumentNotes => {
            document_note_service::move_path_tree(data_dir, old_path, new_path)?;
        }
        MigrationKind::FolderNotes => {
            folder_note_service::move_folder_tree(data_dir, old_path, new_path)?;
        }
        MigrationKind::LocalHistory => {
            local_history_service::move_path_tree(data_dir, old_path, new_path)?;
        }
        MigrationKind::ClosedDrafts => {
            draft_service::move_path_tree(data_dir, old_path, new_path)?;
        }
        MigrationKind::RecentDocuments => {
            recent_documents::move_path_tree(data_dir, old_path, new_path)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filesystem::fixture;
    use lushtext_model::persistence::bookmark::BookmarkRecord;
    use tempfile::TempDir;

    fn seed_file(folder: &Path, relative: &str) -> std::path::PathBuf {
        let path = folder.join(relative);
        if let Some(parent) = path.parent() {
            fixture::create_dir_all(parent);
        }
        fixture::write_text(&path, "contents\n");
        path
    }

    #[test]
    fn ledger_lock_is_process_wide_singleton() {
        assert!(
            std::ptr::eq(ledger_lock(), ledger_lock()),
            "ledger updates must share one mutex so load/mutate/save cycles stay serialized"
        );
    }

    #[test]
    fn migration_operation_lock_is_a_process_wide_singleton_distinct_from_the_ledger_lock() {
        // Regression guard for a confirmed pre-existing defect: `operation()` ran
        // outside every lock, so two overlapping renames could interleave and
        // strand a sidecar while both ledger entries were retired. The migration
        // operation needs its own, coarser critical section — and it must not be
        // the ledger lock, which is re-entered by `mark_kind_completed` *inside*
        // the operation's own scope and would deadlock.
        assert!(
            std::ptr::eq(migration_operation_lock(), migration_operation_lock()),
            "tracked migrations must share one mutex so overlapping renames serialize"
        );
        assert!(
            !std::ptr::eq(migration_operation_lock(), ledger_lock()),
            "the operation lock must be distinct from the ledger lock, which the \
             operation's own completion re-enters"
        );
    }

    #[test]
    fn run_tracked_rename_admits_no_second_rename_between_its_kinds() {
        // The B1 regression: per-kind locking guarantees a release point
        // *between* kinds, which is exactly where a second rename of the same
        // tree strands a sidecar. This test drives the two-rename interleaving
        // and asserts the property that makes it impossible: while one rename is
        // between two of its kinds, no other rename may start.
        //
        // It fails against a per-kind lock. With the lock taken inside each kind,
        // rename 2 acquires it during rename 1's inter-kind gap, so
        // `peer_started_mid_rename` is observed `true`.
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::time::Duration;

        let dir = TempDir::new().expect("tempdir");
        let data_dir = dir.path().to_path_buf();
        let all_kinds = [
            MigrationKind::Bookmarks,
            MigrationKind::DocumentNotes,
            MigrationKind::FolderNotes,
        ];

        // `renames_active` counts renames inside their critical section.
        // `peer_started_mid_rename` latches if a second rename ever begins while
        // a first one is partway through its kinds.
        let renames_active = Arc::new(AtomicUsize::new(0));
        let peer_started_mid_rename = Arc::new(AtomicBool::new(false));
        let first_rename_between_kinds = Arc::new(AtomicBool::new(false));

        let mut handles = Vec::new();
        for (index, (old_name, new_name)) in [("a", "b"), ("b", "c")].into_iter().enumerate() {
            let data_dir = data_dir.clone();
            let renames_active = Arc::clone(&renames_active);
            let peer_started_mid_rename = Arc::clone(&peer_started_mid_rename);
            let first_rename_between_kinds = Arc::clone(&first_rename_between_kinds);
            handles.push(std::thread::spawn(move || {
                // Stagger so rename 1 reaches its inter-kind gap first.
                if index == 1 {
                    std::thread::sleep(Duration::from_millis(40));
                }
                run_tracked_rename(
                    &data_dir,
                    &data_dir.join(old_name),
                    &data_dir.join(new_name),
                    &all_kinds,
                    |rename| {
                        let concurrent = renames_active.fetch_add(1, Ordering::SeqCst) + 1;
                        if concurrent > 1 || first_rename_between_kinds.load(Ordering::SeqCst) {
                            peer_started_mid_rename.store(true, Ordering::SeqCst);
                        }
                        for (kind_index, kind) in all_kinds.into_iter().enumerate() {
                            rename
                                .run_kind(&data_dir, kind, || Ok::<(), MigrationLedgerError>(()))?;
                            if index == 0 && kind_index == 0 {
                                // The inter-kind gap a per-kind lock would open.
                                first_rename_between_kinds.store(true, Ordering::SeqCst);
                                std::thread::sleep(Duration::from_millis(120));
                                first_rename_between_kinds.store(false, Ordering::SeqCst);
                            }
                        }
                        renames_active.fetch_sub(1, Ordering::SeqCst);
                        Ok::<(), MigrationLedgerError>(())
                    },
                )
            }));
        }
        for handle in handles {
            handle.join().expect("thread").expect("tracked rename");
        }

        assert!(
            !peer_started_mid_rename.load(Ordering::SeqCst),
            "a second rename started while the first was between two of its kinds; \
             the sidecar-stranding window is open"
        );
    }

    #[test]
    fn run_tracked_rename_records_pending_inside_its_own_critical_section() {
        // `record_pending` must be inside the lock, not before it: a rename that
        // records its entry unlocked and then locks per kind leaves the same gap
        // at the start. Observable property: the entry exists by the time the
        // body runs, and the generation the body sees is the one recorded.
        let dir = TempDir::new().expect("tempdir");
        let data_dir = dir.path().to_path_buf();
        let observed = run_tracked_rename(
            &data_dir,
            &data_dir.join("old"),
            &data_dir.join("new"),
            &[MigrationKind::Bookmarks],
            |rename| {
                let ledger = load_for_update(&data_dir).expect("ledger inside rename");
                let entry = ledger
                    .entries
                    .iter()
                    .find(|entry| entry.generation == rename.generation())
                    .expect("pending entry visible to the rename body");
                assert_eq!(entry.kinds.len(), 1);
                assert!(!entry.kinds[0].is_completed());
                Ok::<_, MigrationLedgerError>(rename.generation())
            },
        )
        .expect("tracked rename");
        assert!(observed.get() > 0, "a generation must have been allocated");
    }

    #[test]
    fn record_pending_merges_kinds_for_same_rename() {
        let dir = TempDir::new().expect("tempdir");
        let old_path = dir.path().join("old.txt");
        let new_path = dir.path().join("new.txt");

        let generation = record_pending(
            dir.path(),
            &old_path,
            &new_path,
            &[MigrationKind::Bookmarks],
        )
        .expect("record bookmark");
        let second_generation = record_pending(
            dir.path(),
            &old_path,
            &new_path,
            &[MigrationKind::LocalHistory],
        )
        .expect("record local history");

        assert_eq!(generation, second_generation);
        let ledger = load_recovering(dir.path()).value;
        assert_eq!(ledger.entries.len(), 1);
        assert_eq!(
            ledger.entries[0].incomplete_kinds(),
            vec![MigrationKind::Bookmarks, MigrationKind::LocalHistory]
        );
    }

    #[test]
    fn completed_kind_removes_entry_when_all_work_is_done() {
        let dir = TempDir::new().expect("tempdir");
        let old_path = dir.path().join("old.txt");
        let new_path = dir.path().join("new.txt");
        let generation = record_pending(
            dir.path(),
            &old_path,
            &new_path,
            &[MigrationKind::Bookmarks],
        )
        .expect("record pending");

        let outcome = mark_kind_completed(dir.path(), generation, MigrationKind::Bookmarks)
            .expect("mark completed");

        assert_eq!(outcome, LedgerUpdateOutcome::Updated);
        assert!(load_recovering(dir.path()).value.entries.is_empty());
    }

    #[test]
    fn stale_generation_completion_is_ignored() {
        let dir = TempDir::new().expect("tempdir");

        let outcome = mark_kind_completed(
            dir.path(),
            MigrationGeneration::new(99),
            MigrationKind::Bookmarks,
        )
        .expect("stale update");

        assert_eq!(outcome, LedgerUpdateOutcome::EntryMissing);
    }

    #[test]
    fn failed_kind_tracks_attempts_and_retry_limit_skips_reconcile() {
        let dir = TempDir::new().expect("tempdir");
        let old_path = dir.path().join("old.txt");
        let new_path = dir.path().join("new.txt");
        let generation = record_pending(
            dir.path(),
            &old_path,
            &new_path,
            &[MigrationKind::Bookmarks],
        )
        .expect("record pending");

        #[derive(Debug, thiserror::Error)]
        #[error("simulated failure")]
        struct SimulatedFailure;

        for _ in 0..MAX_MIGRATION_ATTEMPTS {
            mark_kind_failed(
                dir.path(),
                generation,
                MigrationKind::Bookmarks,
                &SimulatedFailure,
            )
            .expect("mark failed");
        }
        let report = reconcile_pending(dir.path()).expect("reconcile");

        assert_eq!(report.considered, 1);
        assert_eq!(report.attempted, 0);
        assert_eq!(report.skipped, 1);
        let ledger = load_recovering(dir.path()).value;
        assert_eq!(
            ledger.entries[0].kinds[0].attempts(),
            MAX_MIGRATION_ATTEMPTS
        );
    }

    #[test]
    fn reconcile_pending_retries_bookmark_migration_and_clears_entry() {
        let dir = TempDir::new().expect("tempdir");
        let old_path = seed_file(dir.path(), "workspace/old.txt");
        bookmark_service::save_for_path(
            dir.path(),
            &old_path,
            &[BookmarkRecord::new(
                lushtext_model::values::LineIndex::new(3),
                Some("important".to_string()),
            )],
        )
        .expect("seed bookmark");
        let new_path = dir.path().join("workspace/new.txt");
        fixture::rename(&old_path, &new_path);
        record_pending(
            dir.path(),
            &old_path,
            &new_path,
            &[MigrationKind::Bookmarks],
        )
        .expect("record pending");

        let report = reconcile_pending(dir.path()).expect("reconcile pending");

        assert_eq!(report.attempted, 1);
        assert_eq!(report.completed, 1);
        assert!(report.diagnostics.is_empty());
        assert!(load_recovering(dir.path()).value.entries.is_empty());
        let migrated =
            bookmark_service::load_for_path(dir.path(), &new_path).expect("load moved bookmarks");
        assert_eq!(migrated.bookmarks.len(), 1);
        assert_eq!(
            migrated.bookmarks[0].line,
            lushtext_model::values::LineIndex::new(3)
        );
    }

    #[test]
    fn record_pending_and_reconcile_report_unsafe_replacement_when_quarantine_blocked() {
        let dir = TempDir::new().expect("tempdir");
        let ledger_file = ledger_path(dir.path());
        fixture::write_text(&ledger_file, "corrupt ledger json");
        fixture::write_text(
            &dir.path()
                .join(crate::persistence::recovery_metadata::QUARANTINE_DIR),
            "blocks quarantine directory creation",
        );

        let record_err = record_pending(
            dir.path(),
            Path::new("/tmp/old.rs"),
            Path::new("/tmp/new.rs"),
            &[MigrationKind::Bookmarks],
        )
        .expect_err("corrupt ledger with blocked quarantine must refuse replacement");
        assert!(matches!(
            record_err,
            MigrationLedgerError::UnsafeReplacement { ref path, .. } if path == &ledger_file
        ));

        let reconcile_err = reconcile_pending(dir.path())
            .expect_err("reconcile must also refuse unsafe ledger replacement");
        assert!(matches!(
            reconcile_err,
            MigrationLedgerError::UnsafeReplacement { ref path, .. } if path == &ledger_file
        ));
    }

    #[test]
    fn run_tracked_rename_propagates_typed_operation_error_and_marks_kind_failed() {
        #[derive(Debug, thiserror::Error)]
        #[error("typed rename failure")]
        struct TypedRenameFailure;

        let dir = TempDir::new().expect("tempdir");
        let old_path = dir.path().join("old.rs");
        let new_path = dir.path().join("new.rs");

        let error = run_tracked_rename(
            dir.path(),
            &old_path,
            &new_path,
            &[MigrationKind::DocumentNotes],
            |rename| {
                rename.run_kind(dir.path(), MigrationKind::DocumentNotes, || {
                    Err::<(), _>(TypedRenameFailure)
                })
            },
        )
        .expect_err("failed kind must propagate typed operation error");

        assert!(matches!(error, MigrationLedgerError::Operation(_)));
        assert_eq!(error.to_string(), "typed rename failure");
        let ledger = load_recovering(dir.path()).value;
        assert_eq!(ledger.entries.len(), 1);
        assert_eq!(ledger.entries[0].kinds[0].attempts(), 1);
        assert_eq!(
            ledger.entries[0].kinds[0].last_error(),
            Some("typed rename failure")
        );
    }

    #[test]
    fn execute_tracked_rename_refuses_before_touching_file_when_ledger_unwritable() {
        let dir = TempDir::new().expect("tempdir");
        let data_dir = dir.path().join("data");
        fixture::create_dir_all(&data_dir);
        let old_path = seed_file(dir.path(), "ws/source.txt");
        let new_path = dir.path().join("ws/dest.txt");

        // Poison the ledger with blocked quarantine so pre-rename recording refuses.
        fixture::write_text(&ledger_path(&data_dir), "corrupt ledger json");
        fixture::write_text(
            &data_dir.join(crate::persistence::recovery_metadata::QUARANTINE_DIR),
            "blocks quarantine directory creation",
        );

        let err = execute_tracked_rename(TrackedRenameRequest {
            data_dir: &data_dir,
            old_path: &old_path,
            new_path: &new_path,
            kinds: &MigrationKind::ALL,
        })
        .expect_err("must refuse rename before touching disk when PreRename ledger cannot save");

        assert!(matches!(err, TrackedRenameError::PreRenameLedger(_)));
        assert!(fs_metadata::exists(&old_path));
        assert!(!fs_metadata::exists(&new_path));
    }

    #[test]
    fn execute_tracked_rename_aborts_pre_rename_when_destination_exists() {
        let dir = TempDir::new().expect("tempdir");
        let data_dir = dir.path().join("data");
        let old_path = seed_file(dir.path(), "ws/a.txt");
        let new_path = seed_file(dir.path(), "ws/b.txt");

        let err = execute_tracked_rename(TrackedRenameRequest {
            data_dir: &data_dir,
            old_path: &old_path,
            new_path: &new_path,
            kinds: &MigrationKind::ALL,
        })
        .expect_err("existing destination must abort PreRename and refuse rename");

        assert!(matches!(err, TrackedRenameError::DestinationExists { .. }));
        assert!(fs_metadata::exists(&old_path));
        assert!(fs_metadata::exists(&new_path));
        assert!(load_recovering(&data_dir).value.entries.is_empty());
    }

    #[test]
    fn execute_tracked_rename_migrates_all_six_kinds_sequentially_across_a_to_b_to_c() {
        let dir = TempDir::new().expect("tempdir");
        let data_dir = dir.path().join("data");
        let path_a = seed_file(dir.path(), "ws/a.txt");
        let path_b = dir.path().join("ws/b.txt");
        let path_c = dir.path().join("ws/c.txt");

        bookmark_service::save_for_path(
            &data_dir,
            &path_a,
            &[BookmarkRecord::new(
                lushtext_model::values::LineIndex::new(2),
                Some("bm".to_string()),
            )],
        )
        .expect("seed bookmark");
        document_note_service::save_for_path(
            &data_dir,
            &path_a,
            &lushtext_model::persistence::note::RichNoteBody::new("doc note"),
        )
        .expect("seed doc note");
        recent_documents::save(
            &data_dir,
            &[
                lushtext_model::persistence::recent_document::RecentDocumentEntry::new(
                    path_a.clone(),
                    Some(path_a.clone()),
                    UnixSecs::new(42),
                ),
            ],
        )
        .expect("seed recent");
        let draft_id_a = draft_service::draft_id_for_path(&path_a);
        draft_service::fixture::write_body(&data_dir, &draft_id_a, "closed draft text")
            .expect("seed draft body");
        draft_service::save_manifest(
            &data_dir,
            &lushtext_model::persistence::draft::DraftManifest {
                drafts: vec![lushtext_model::persistence::draft::DraftEntry::file_backed(
                    draft_id_a,
                    &path_a,
                    lushtext_model::persistence::draft::BackingFreshness::UnknownAtSave,
                    UnixSecs::new(50),
                )],
                cleanup_continuation: None,
            },
        )
        .expect("seed draft manifest");

        let outcome_ab = execute_tracked_rename(TrackedRenameRequest {
            data_dir: &data_dir,
            old_path: &path_a,
            new_path: &path_b,
            kinds: &MigrationKind::ALL,
        })
        .expect("A -> B rename");
        assert!(outcome_ab.kind_failures.is_empty());

        let outcome_bc = execute_tracked_rename(TrackedRenameRequest {
            data_dir: &data_dir,
            old_path: &path_b,
            new_path: &path_c,
            kinds: &MigrationKind::ALL,
        })
        .expect("B -> C rename");
        assert!(outcome_bc.kind_failures.is_empty());
        assert!(load_recovering(&data_dir).value.entries.is_empty());

        assert_eq!(
            bookmark_service::load_for_path(&data_dir, &path_c)
                .expect("bookmarks at C")
                .bookmarks
                .len(),
            1
        );
        assert_eq!(
            document_note_service::load_for_path(&data_dir, &path_c)
                .expect("doc note at C")
                .expect("doc note present")
                .note,
            lushtext_model::persistence::note::RichNoteBody::new("doc note")
        );
        let recents = recent_documents::load(&data_dir);
        assert_eq!(recents.entries.len(), 1);
        assert_eq!(recents.entries[0].path, path_c);
        let draft_id_c = draft_service::draft_id_for_path(&path_c);
        assert_eq!(
            draft_service::read_draft(&data_dir, &draft_id_c)
                .expect("read draft at C")
                .as_deref(),
            Some("closed draft text")
        );
    }

    #[test]
    fn reconcile_pre_rename_aborts_unstarted_and_promotes_completed_and_flags_ambiguous() {
        let dir = TempDir::new().expect("tempdir");
        let data_dir = dir.path().join("data");
        let old_path = seed_file(dir.path(), "ws/file_a.txt");
        let new_path = dir.path().join("ws/file_b.txt");
        let expected_id = fs_metadata::link_identity(&old_path)
            .expect("lstat")
            .expect("unix identity");

        bookmark_service::save_for_path(
            &data_dir,
            &old_path,
            &[BookmarkRecord::new(
                lushtext_model::values::LineIndex::new(5),
                None,
            )],
        )
        .expect("seed bookmark");

        // Case 1: Crash BEFORE disk rename (`old_path` exists with same inode, `new_path` absent).
        begin_pre_rename(
            &data_dir,
            &old_path,
            &new_path,
            Some(expected_id),
            &[MigrationKind::Bookmarks],
        )
        .expect("begin PreRename");
        let abort_report = reconcile_pending(&data_dir).expect("reconcile unstarted PreRename");
        assert_eq!(abort_report.aborted_pre_rename, 1);
        assert!(load_recovering(&data_dir).value.entries.is_empty());
        assert_eq!(
            bookmark_service::load_for_path(&data_dir, &old_path)
                .expect("bookmark stays at A")
                .bookmarks
                .len(),
            1
        );

        // Case 2: Crash AFTER disk rename (`old_path` missing, `new_path` has `expected_id`).
        begin_pre_rename(
            &data_dir,
            &old_path,
            &new_path,
            Some(expected_id),
            &[MigrationKind::Bookmarks],
        )
        .expect("begin PreRename 2");
        fixture::rename(&old_path, &new_path);
        let promote_report = reconcile_pending(&data_dir).expect("reconcile completed PreRename");
        assert_eq!(promote_report.promoted_pre_rename, 1);
        assert_eq!(promote_report.completed, 1);
        assert!(load_recovering(&data_dir).value.entries.is_empty());
        assert_eq!(
            bookmark_service::load_for_path(&data_dir, &new_path)
                .expect("bookmark moved to B")
                .bookmarks
                .len(),
            1
        );

        // Case 3: Ambiguous disk state (`old_path` replaced with new file while `new_path` also exists).
        let other = seed_file(dir.path(), "ws/file_c.txt");
        let wrong_id = fs_metadata::link_identity(&other)
            .expect("lstat file_c")
            .expect("unix identity");
        let ambig_old = seed_file(dir.path(), "ws/ambig_a.txt");
        let ambig_new = seed_file(dir.path(), "ws/ambig_b.txt");
        begin_pre_rename(
            &data_dir,
            &ambig_old,
            &ambig_new,
            Some(wrong_id),
            &[MigrationKind::Bookmarks],
        )
        .expect("begin ambiguous PreRename");
        let ambig_report = reconcile_pending(&data_dir).expect("reconcile ambiguous");
        assert_eq!(ambig_report.needs_attention, 1);
        let actionable = list_actionable_entries(&data_dir).expect("actionable");
        assert_eq!(actionable.len(), 1);
        assert!(matches!(
            actionable[0].stage,
            MigrationStage::NeedsAttention { .. }
        ));
        assert_eq!(
            dismiss_entry(&data_dir, actionable[0].generation).expect("dismiss"),
            EntryDismissOutcome::Dismissed
        );
        assert!(
            list_actionable_entries(&data_dir)
                .expect("empty")
                .is_empty()
        );
    }

    #[test]
    fn exhausted_kind_surfaces_for_retry_and_dismiss() {
        let dir = TempDir::new().expect("tempdir");
        let data_dir = dir.path().join("data");
        let old_path = seed_file(dir.path(), "ws/a.txt");
        let new_path = dir.path().join("ws/b.txt");
        bookmark_service::save_for_path(
            &data_dir,
            &old_path,
            &[BookmarkRecord::new(
                lushtext_model::values::LineIndex::new(1),
                None,
            )],
        )
        .expect("seed bookmark");
        fixture::rename(&old_path, &new_path);

        let generation =
            record_pending(&data_dir, &old_path, &new_path, &[MigrationKind::Bookmarks])
                .expect("record pending");

        #[derive(Debug, thiserror::Error)]
        #[error("persistent failure")]
        struct PersistentFailure;

        for _ in 0..MAX_MIGRATION_ATTEMPTS {
            mark_kind_failed(
                &data_dir,
                generation,
                MigrationKind::Bookmarks,
                &PersistentFailure,
            )
            .expect("fail attempt");
        }

        let actionable = list_actionable_entries(&data_dir).expect("list actionable");
        assert_eq!(actionable.len(), 1);
        assert!(actionable[0].incomplete_kinds[0].is_exhausted());

        let skipped = reconcile_pending(&data_dir).expect("reconcile skips exhausted");
        assert_eq!(skipped.skipped, 1);
        assert_eq!(skipped.exhausted_kinds, 1);

        let retried = retry_entry(&data_dir, generation).expect("retry exhausted entry");
        assert_eq!(retried.completed, 1);
        assert!(
            list_actionable_entries(&data_dir)
                .expect("cleared")
                .is_empty()
        );
    }
}
