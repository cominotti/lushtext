// SPDX-License-Identifier: GPL-3.0-or-later

//! Local-history persistence helpers for saved documents.
//!
//! This service owns the filesystem-facing local-history workflow: resolve
//! stable saved-file identity, write normalized full-text snapshots, prune old
//! snapshots, migrate lineages after in-app renames, and load snapshot metadata
//! or bodies for the browser UI. Everything here stays GTK-free so capture and
//! browse work can run on background threads.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
// `AtomicU64`/`Ordering` back only the test-utils preview-read delay seam now
// that the cancellation token aliases the shared single-flight primitive.
#[cfg(feature = "test-utils")]
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub use super::local_history_error::LocalHistoryError;
use super::local_history_error::{PathPresence, path_presence, scan_dir_entries};
use crate::persistence::app_data_layout::{
    AppDataLayout, AppDataLocation, lineage_index_file_name,
};
use crate::persistence::recovery_metadata::{
    RecoveryDiagnostic, RecoveryLoad, RecoveryLoadOutcome, RecoveryMetadataClass,
};
use crate::{
    editor_io,
    filesystem::{
        DirectoryScanPolicy, FileKind, WriteLabel, metadata as fs_metadata, mutate as fs_mutate,
        read as fs_read, tree as fs_tree, write as fs_write,
    },
    notes::note_storage,
};
use lushtext_model::budgets::size_units::iec_size;
use lushtext_model::document::document_scale::{DocumentScale, HISTORY_UNAVAILABLE_BYTES};
use lushtext_model::persistence::local_history::{
    LocalHistoryDocument, LocalHistorySnapshot, LocalHistorySnapshotMeta,
    LocalHistorySnapshotOrigin, retention_policy,
};
use lushtext_model::persistence::sidecar_identity::{DocumentSidecarIdentity, sha256_digest};
use lushtext_model::values::{Bytes, HistoryPreviewGeneration, SnapshotId, UnixMillis};

/// Snapshot files stay plain UTF-8 text so restore and debugging remain simple.
const SNAPSHOT_EXTENSION: &str = "txt";

/// Keep at most this many snapshots per document before older entries are trimmed.
///
/// Sixty-four entries comfortably cover a full work day of baseline, periodic,
/// save, and restore-safety points without letting one document dominate disk use.
///
/// Kind: retention tier; 48 rounded up to a power of two
/// (`power-of-two-thresholds` D6; a lower tier would prune stored history).
const PER_DOCUMENT_SNAPSHOT_CAP: usize = 64;
/// Keep at most this many snapshots across the whole app data directory.
///
/// Two hundred fifty-six entries keep the store bounded even when the user
/// touches many files in one session, while still leaving enough room for
/// several active documents to retain rich history.
///
/// Kind: retention tier; 240 rounded up to a power of two
/// (`power-of-two-thresholds` D6; a lower tier would prune stored history).
const GLOBAL_SNAPSHOT_CAP: usize = 256;
/// Maximum lineage directories scanned during one startup reconciliation pass.
///
/// This keeps recovery work bounded on very large history stores. Any deferred
/// work remains on disk for the next startup or browse-triggered pass.
///
/// Kind: cap; a power of two, rounded down.
const DEFAULT_RECONCILE_MAX_LINEAGES: usize = 512;
/// Maximum wall-clock time spent on one startup lineage reconciliation pass.
///
/// Fifty milliseconds is intentionally short because this command can run
/// before browse surfaces are ready; deeper manual or benchmark runs can pass a
/// larger budget.
const DEFAULT_RECONCILE_MAX_MILLIS: u64 = 50;
/// Maximum total snapshot body bytes read while repairing one corrupt index.
///
/// Local-history browse still allows one large-but-supported snapshot, but index
/// repair must not sequentially load a whole retained history for a damaged
/// lineage. When this budget is exceeded, all snapshot files stay preserved and
/// the index remains unavailable until a manual or future streaming repair path.
///
/// Kind: presentation cap; a power of two, never rounded down (`power-of-two-thresholds` D12).
const MAX_INDEX_REPAIR_SNAPSHOT_BYTES: u64 = 64 * 1024 * 1024;
#[cfg(feature = "test-utils")]
static LOCAL_HISTORY_PREVIEW_READ_DELAY_MS: AtomicU64 = AtomicU64::new(0);

/// Delay each bounded preview-read cancellation check for deterministic tests.
#[cfg(feature = "test-utils")]
pub fn set_local_history_preview_read_delay_for_test(delay_ms: u64) {
    LOCAL_HISTORY_PREVIEW_READ_DELAY_MS.store(delay_ms, Ordering::Release);
}

fn delay_local_history_preview_read_for_test() {
    #[cfg(feature = "test-utils")]
    {
        let delay_ms = LOCAL_HISTORY_PREVIEW_READ_DELAY_MS.load(Ordering::Acquire);
        if delay_ms > 0 {
            std::thread::sleep(Duration::from_millis(delay_ms));
        }
    }
}

/// Compact local-history selection retained by the latest preview slot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalHistoryPreviewRequest {
    /// Saved document whose lineage owns the snapshot.
    pub path: PathBuf,
    /// Stable snapshot identifier revalidated against current metadata.
    pub snapshot_id: SnapshotId,
}

/// Cooperative cancellation observed between bounded file-read chunks.
///
/// Aliases the shared single-flight token (following the `bookmark_excerpt`
/// precedent) instead of maintaining a structural copy.
pub type LocalHistoryPreviewCancellation = crate::coordination::single_flight::FlightCancellation;

/// Typed terminal outcome from one bounded snapshot load.
#[derive(Debug)]
pub enum LocalHistoryPreviewLoadOutcome {
    /// Current metadata and body were loaded successfully.
    Loaded(LocalHistorySnapshot),
    /// Current metadata no longer contains the requested snapshot.
    Missing,
    /// Cooperative cancellation stopped the bounded body read.
    Cancelled,
}

/// One request admitted as the sole active preview load.
pub type LocalHistoryPreviewStart = crate::coordination::single_flight::SingleFlightStart<
    LocalHistoryPreviewRequest,
    HistoryPreviewGeneration,
>;

/// Scalar one-active/one-latest ownership evidence.
pub type LocalHistoryPreviewCoordinatorSnapshot =
    crate::coordination::single_flight::SingleFlightSnapshot;

/// Serialize preview loads while retaining only the latest superseding selection.
pub type LocalHistoryPreviewCoordinator =
    crate::coordination::single_flight::SingleFlightCoordinator<
        LocalHistoryPreviewRequest,
        HistoryPreviewGeneration,
    >;

/// Test-only switch for deterministic obsolete-lineage cleanup failures.
///
/// Permission-bit fixtures do not fail when CI containers run tests as root, so
/// integration tests use this seam to exercise the retryable cleanup path
/// without depending on host user privileges.
#[cfg(any(test, feature = "test-utils"))]
#[derive(Debug)]
enum ObsoleteLineageCleanupFailure {
    Path(PathBuf),
}

/// Size-policy view used by the editor and window layers (owned by the
/// document scale policy, which derives it from total bytes).
pub use lushtext_model::document::document_scale::LocalHistoryAvailability;

/// Duplicate-handling policy for one capture boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalHistoryCapturePolicy {
    /// Skip storing the snapshot when it matches the newest stored text.
    DeduplicateLatest,
    /// Always keep a fresh snapshot even if it repeats the newest stored text.
    PreserveDuplicate,
}

/// Result of trying to capture one local-history snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalHistoryCaptureOutcome {
    /// A new snapshot was stored and kept after retention pruning.
    Stored(LocalHistorySnapshotMeta),
    /// The candidate matched the newest snapshot and was intentionally skipped.
    SkippedDuplicate,
}

/// Snapshot metadata plus diagnostics from a recovery-aware history listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalHistorySnapshotListing {
    /// Snapshot metadata safe to show in the history browser.
    pub snapshots: Vec<LocalHistorySnapshotMeta>,
    /// Recovery diagnostics produced while loading or repairing the lineage index.
    pub diagnostics: Vec<RecoveryDiagnostic>,
}

/// Bounded work budget for local-history lineage reconciliation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalHistoryReconcileBudget {
    /// Maximum lineage directories to inspect in this pass.
    pub max_lineages: usize,
    /// Maximum elapsed time before remaining work is deferred.
    pub max_elapsed: Duration,
}

impl Default for LocalHistoryReconcileBudget {
    fn default() -> Self {
        Self {
            max_lineages: DEFAULT_RECONCILE_MAX_LINEAGES,
            max_elapsed: Duration::from_millis(DEFAULT_RECONCILE_MAX_MILLIS),
        }
    }
}

impl LocalHistoryReconcileBudget {
    /// Build an explicit reconciliation budget for tests, benchmarks, or tools.
    #[must_use]
    pub const fn new(max_lineages: usize, max_elapsed: Duration) -> Self {
        Self {
            max_lineages,
            max_elapsed,
        }
    }

    fn scan_policy(self) -> DirectoryScanPolicy {
        DirectoryScanPolicy {
            max_entries: self.max_lineages.saturating_add(1),
            include_hidden: false,
        }
    }

    fn elapsed(self, started_at: Instant) -> bool {
        self.max_elapsed.is_zero() || started_at.elapsed() >= self.max_elapsed
    }
}

/// Summary of one local-history lineage reconciliation pass.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LocalHistoryReconcileReport {
    /// Directory lineages inspected during this pass.
    pub scanned_lineages: usize,
    /// Lineages with no trusted index or a non-directory entry in the history root.
    pub orphaned_lineages: usize,
    /// Valid indexes stored in the wrong lineage directory.
    pub mismatched_lineages: usize,
    /// Mismatched or duplicate lineages merged into their canonical directory.
    pub reconciled_lineages: usize,
    /// Reconciliations whose target write succeeded but obsolete cleanup failed.
    pub cleanup_failures: usize,
    /// Work intentionally left for a later pass because a bound was reached.
    pub deferred_lineages: usize,
    /// Recovery diagnostics produced while loading or reconciling lineages.
    pub diagnostics: Vec<RecoveryDiagnostic>,
}

impl LocalHistoryReconcileReport {
    /// Return whether another reconciliation pass may still have useful work.
    #[must_use]
    pub const fn has_deferred_work(&self) -> bool {
        self.deferred_lineages > 0
    }
}

#[cfg(any(test, feature = "test-utils"))]
mod caps;
#[cfg(any(test, feature = "test-utils"))]
pub use caps::{
    LocalHistoryRetentionCaps, capture_snapshot_for_path_with_caps, move_path_tree_with_caps,
    preserve_snapshot_for_path_with_caps,
};

#[derive(Debug, Clone, Copy)]
struct RetentionPolicy {
    per_document_cap: usize,
    global_cap: usize,
}

const DEFAULT_RETENTION_POLICY: RetentionPolicy = RetentionPolicy {
    per_document_cap: PER_DOCUMENT_SNAPSHOT_CAP,
    global_cap: GLOBAL_SNAPSHOT_CAP,
};

#[derive(Debug)]
struct LoadedHistoryDocument {
    dir: PathBuf,
    document: LocalHistoryDocument,
}

/// Outcome of deterministic index repair from surviving snapshot text files.
enum LocalHistoryIndexRepair {
    Repaired(LocalHistoryDocument),
    Skipped(String),
}

/// What the user is told when a document is too large for local history to
/// browse at all: the unavailable tier, in IEC units (`power-of-two-thresholds`
/// design D3). Both eligibility checks (the open editor's and the explicit-path
/// worker's) show this one text.
#[must_use]
pub fn unavailable_message() -> String {
    format!(
        "Local history is unavailable for files above {}",
        iec_size(HISTORY_UNAVAILABLE_BYTES)
    )
}

/// Resolve the local-history base directory under the app data home.
#[must_use]
pub fn local_history_dir(data_dir: &Path) -> PathBuf {
    AppDataLayout::new(data_dir).path(AppDataLocation::LocalHistoryDir)
}

/// Resolve the stable identity for a saved document path.
///
/// # Errors
///
/// Returns an error if the path cannot be canonicalized.
pub fn resolve_document_identity(
    path: &Path,
) -> Result<DocumentSidecarIdentity, LocalHistoryError> {
    note_storage::resolve_document_identity(path).map_err(|error| {
        LocalHistoryError::ResolveIdentity {
            path: path.to_path_buf(),
            source: Box::new(error),
        }
    })
}

/// The local-history behaviour of a document scale (a byte tier: the 10 MB
/// save-only and 50 MB unavailable tiers of the total size).
#[must_use]
pub fn availability_for_scale(scale: DocumentScale) -> LocalHistoryAvailability {
    scale.local_history
}

/// Classify local-history capture from the current GTK buffer character count.
///
/// GTK exposes scalar count in O(1), while persistence policy is byte-based.
/// Multiplying by the maximum UTF-8 scalar width deliberately gives a
/// conservative bound so periodic capture never copies a buffer that may have
/// outgrown the full-history limit.
#[must_use]
pub fn availability_for_live_buffer_chars(char_count: i32) -> LocalHistoryAvailability {
    let char_count = u64::try_from(char_count).unwrap_or(u64::MAX);
    availability_for_scale(DocumentScale::for_total_bytes(Bytes::from_bytes(
        char_count.saturating_mul(4),
    )))
}

/// Classify an incoming immutable UTF-8 body before GTK installation.
#[must_use]
pub fn availability_for_utf8_bytes(byte_len: usize) -> LocalHistoryAvailability {
    let byte_len = u64::try_from(byte_len).unwrap_or(u64::MAX);
    availability_for_scale(DocumentScale::for_total_bytes(Bytes::from_bytes(byte_len)))
}

/// Fail obsolete local-history lineage cleanup only for a specific path.
///
/// # Panics
///
/// Panics if the test-only failure hook mutex was poisoned by an earlier panic.
#[cfg(any(test, feature = "test-utils"))]
pub fn fail_next_obsolete_lineage_cleanup_for_path_for_test(path: &Path) {
    *obsolete_lineage_cleanup_failure()
        .lock()
        .expect("obsolete-lineage cleanup failure hook poisoned") =
        Some(ObsoleteLineageCleanupFailure::Path(path.to_path_buf()));
}

#[cfg(test)]
fn force_next_mismatched_reconcile_budget_elapsed_for_test() {
    MISMATCHED_RECONCILE_BUDGET_ELAPSED.with(|should_expire| should_expire.set(true));
}

/// Capture one snapshot for a saved document path using the default retention policy.
///
/// # Errors
///
/// Returns an error if the document identity cannot be resolved or the snapshot
/// metadata/text cannot be written.
pub fn capture_snapshot_for_path(
    data_dir: &Path,
    path: &Path,
    text: &str,
    origin: LocalHistorySnapshotOrigin,
    policy: LocalHistoryCapturePolicy,
) -> Result<LocalHistoryCaptureOutcome, LocalHistoryError> {
    capture_snapshot_for_path_with_retention(
        data_dir,
        path,
        text,
        origin,
        policy,
        DEFAULT_RETENTION_POLICY,
    )
}

/// Durably keep `text` as one snapshot of `path` stamped at `captured_at_millis`.
///
/// This is how a stale draft body becomes an alternative version of its file.
/// It returns `Ok(false)`, having written nothing that survives, when the text
/// would not be stored byte-identically (snapshot normalization rewrites
/// carriage returns) or when retention would prune the back-dated snapshot
/// immediately; the caller then keeps the body elsewhere. `Ok(true)` means the
/// snapshot body and index were durably written and the snapshot survived
/// retention.
///
/// Outcome of preserving a stale draft snapshot in local history.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnapshotPreservation {
    /// Snapshot was captured and persisted in the lineage document.
    Stored,
    /// Snapshot was skipped (for example carriage returns needing normalization or not retained).
    Skipped,
}

/// Persist one already-stored snapshot copy under `data_dir` for `path`.
///
/// # Errors
///
/// Returns an error if the document identity cannot be resolved or the snapshot
/// metadata/text cannot be written.
pub fn preserve_snapshot_for_path(
    data_dir: &Path,
    path: &Path,
    text: &str,
    origin: LocalHistorySnapshotOrigin,
    captured_at_millis: UnixMillis,
) -> Result<SnapshotPreservation, LocalHistoryError> {
    preserve_snapshot_for_path_with_retention(
        data_dir,
        path,
        text,
        origin,
        captured_at_millis,
        DEFAULT_RETENTION_POLICY,
    )
}

fn preserve_snapshot_for_path_with_retention(
    data_dir: &Path,
    path: &Path,
    text: &str,
    origin: LocalHistorySnapshotOrigin,
    captured_at_millis: UnixMillis,
    retention: RetentionPolicy,
) -> Result<SnapshotPreservation, LocalHistoryError> {
    // Normalization rewrites exactly the carriage returns.
    if text.contains('\r') {
        return Ok(SnapshotPreservation::Skipped);
    }
    let _guard = local_history_lock()
        .lock()
        .map_err(|_| LocalHistoryError::LockPoisoned)?;
    let identity = resolve_document_identity(path)?;
    let outcome = capture_snapshot_for_identity_at_locked(
        data_dir,
        identity.clone(),
        text,
        origin,
        LocalHistoryCapturePolicy::PreserveDuplicate,
        retention,
        Some(captured_at_millis),
    )?;
    let LocalHistoryCaptureOutcome::Stored(meta) = outcome else {
        return Ok(SnapshotPreservation::Skipped);
    };
    let document = load_document_for_identity(data_dir, identity)?;
    if document
        .snapshots
        .iter()
        .any(|stored| stored.snapshot_id == meta.snapshot_id)
    {
        Ok(SnapshotPreservation::Stored)
    } else {
        Ok(SnapshotPreservation::Skipped)
    }
}

/// List snapshot metadata for the saved document, newest first.
///
/// # Errors
///
/// Returns an error if the document identity cannot be resolved. Malformed or
/// unreadable indexes are repaired or treated as empty here; use
/// [`list_snapshots_for_path_recovering`] when callers need the diagnostics.
pub fn list_snapshots_for_path(
    data_dir: &Path,
    path: &Path,
) -> Result<Vec<LocalHistorySnapshotMeta>, LocalHistoryError> {
    Ok(list_snapshots_for_path_recovering(data_dir, path)?.snapshots)
}

/// List snapshot metadata and preserve recovery diagnostics for the browser UI.
///
/// # Errors
///
/// Returns an error if the document identity cannot be resolved or a
/// deterministic repair cannot be durably recorded.
pub fn list_snapshots_for_path_recovering(
    data_dir: &Path,
    path: &Path,
) -> Result<LocalHistorySnapshotListing, LocalHistoryError> {
    let _guard = local_history_lock()
        .lock()
        .map_err(|_| LocalHistoryError::LockPoisoned)?;
    let identity = resolve_document_identity(path)?;
    let load = load_document_for_identity_recovering(data_dir, identity)?;
    Ok(LocalHistorySnapshotListing {
        snapshots: load.value.snapshots,
        diagnostics: load.diagnostics,
    })
}

/// Load one snapshot body for the saved document.
///
/// # Errors
///
/// Returns an error if the document identity cannot be resolved, metadata
/// cannot be read, or the selected snapshot file cannot be read as bounded UTF-8.
pub fn load_snapshot_for_path(
    data_dir: &Path,
    path: &Path,
    snapshot_id: &SnapshotId,
) -> Result<Option<LocalHistorySnapshot>, LocalHistoryError> {
    let cancellation = LocalHistoryPreviewCancellation::default();
    match load_snapshot_for_path_cancellable(data_dir, path, snapshot_id, &cancellation)? {
        LocalHistoryPreviewLoadOutcome::Loaded(snapshot) => Ok(Some(snapshot)),
        LocalHistoryPreviewLoadOutcome::Missing => Ok(None),
        #[expect(
            clippy::unreachable,
            reason = "local default cancellation token is never cancelled"
        )]
        LocalHistoryPreviewLoadOutcome::Cancelled => {
            unreachable!("a fresh cancellation token cannot cancel")
        }
    }
}

/// Load one snapshot with cooperative cancellation between bounded read chunks.
///
/// # Errors
///
/// Returns an error if identity or metadata recovery fails, the body exceeds
/// policy, the file disappears, or its bytes are not valid UTF-8.
pub fn load_snapshot_for_path_cancellable(
    data_dir: &Path,
    path: &Path,
    snapshot_id: &SnapshotId,
    cancellation: &LocalHistoryPreviewCancellation,
) -> Result<LocalHistoryPreviewLoadOutcome, LocalHistoryError> {
    if cancellation.is_cancelled() {
        return Ok(LocalHistoryPreviewLoadOutcome::Cancelled);
    }
    let _guard = local_history_lock()
        .lock()
        .map_err(|_| LocalHistoryError::LockPoisoned)?;
    if cancellation.is_cancelled() {
        return Ok(LocalHistoryPreviewLoadOutcome::Cancelled);
    }
    let identity = resolve_document_identity(path)?;
    let document = load_document_for_identity(data_dir, identity.clone())?;
    let Some(meta) = document
        .snapshots
        .iter()
        .find(|meta| &meta.snapshot_id == snapshot_id)
        .cloned()
    else {
        return Ok(LocalHistoryPreviewLoadOutcome::Missing);
    };

    let snapshot_path = snapshot_path(&document_dir(data_dir, &identity), &meta.snapshot_id);
    let Some(text) = load_snapshot_text_bounded_cancellable(&snapshot_path, cancellation)? else {
        return Ok(LocalHistoryPreviewLoadOutcome::Cancelled);
    };
    Ok(LocalHistoryPreviewLoadOutcome::Loaded(
        LocalHistorySnapshot { meta, text },
    ))
}

/// Delete an orphaned local-history lineage directory by `sidecar_id`.
pub(crate) fn delete_lineage_by_id(
    data_dir: &Path,
    sidecar_id: &lushtext_model::values::SidecarId,
) -> Result<(), LocalHistoryError> {
    let dir = local_history_dir(data_dir).join(sidecar_id.as_str());
    remove_obsolete_lineage(&dir)
}

/// Relink one orphaned local-history lineage to `new_path`, merging into any
/// existing destination lineage cleanly via [`migrate_loaded_document`].
pub(crate) fn relink_lineage_by_id(
    data_dir: &Path,
    source_sidecar_id: &lushtext_model::values::SidecarId,
    new_path: &Path,
) -> Result<lushtext_model::values::SidecarId, LocalHistoryError> {
    let doc_dir = local_history_dir(data_dir).join(source_sidecar_id.as_str());
    let index_path = doc_dir.join(lineage_index_file_name());
    let load = load_history_index(data_dir, &index_path);
    note_storage::trace_recovery_diagnostics(&load.diagnostics);
    let Some(document) = load.value else {
        return Err(LocalHistoryError::Inspect {
            path: index_path,
            source: std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "orphaned local-history index missing",
            ),
        });
    };
    let new_identity = resolve_document_identity(new_path)?;
    let target_id = new_identity.sidecar_id.clone();
    let mut loaded = LoadedHistoryDocument {
        dir: doc_dir,
        document,
    };
    migrate_loaded_document(
        data_dir,
        &mut loaded,
        new_identity,
        DEFAULT_RETENTION_POLICY.per_document_cap,
    )?;
    Ok(target_id)
}

/// Move local-history lineages after an in-app rename of a file or directory tree.
///
/// Returns the number of history documents that were migrated.
///
/// # Errors
///
/// Returns an error if history directories cannot be scanned, merged, or rewritten.
pub fn move_path_tree(
    data_dir: &Path,
    old_path: &Path,
    new_path: &Path,
) -> Result<usize, LocalHistoryError> {
    move_path_tree_with_retention(data_dir, old_path, new_path, DEFAULT_RETENTION_POLICY)
}

fn move_path_tree_with_retention(
    data_dir: &Path,
    old_path: &Path,
    new_path: &Path,
    retention: RetentionPolicy,
) -> Result<usize, LocalHistoryError> {
    let _guard = local_history_lock()
        .lock()
        .map_err(|_| LocalHistoryError::LockPoisoned)?;
    let base_dir = local_history_dir(data_dir);
    if !path_presence(&base_dir)?.is_present() {
        return Ok(0);
    }

    let mut migrated = 0usize;
    let mut loaded_documents = load_all_documents_from_base(&base_dir)?;
    for loaded in &mut loaded_documents {
        let Some((display_path, canonical_path)) =
            note_storage::rebase_identity_paths(&loaded.document.identity, old_path, new_path)
        else {
            continue;
        };

        let new_identity = note_storage::document_identity_from_paths(display_path, canonical_path);
        migrate_loaded_document(data_dir, loaded, new_identity, retention.per_document_cap)?;
        migrated += 1;
    }

    cleanup_empty_fallback_lineage(data_dir, old_path)?;
    enforce_global_retention_locked(data_dir, retention)?;
    Ok(migrated)
}

/// Reconcile interrupted or duplicate local-history lineages with the default startup budget.
///
/// # Errors
///
/// Returns an error if the history root cannot be scanned. Per-lineage merge or
/// cleanup failures are preserved in the returned diagnostics so startup can
/// continue with unaffected lineages.
pub fn reconcile_lineages(
    data_dir: &Path,
) -> Result<LocalHistoryReconcileReport, LocalHistoryError> {
    reconcile_lineages_with_budget(data_dir, LocalHistoryReconcileBudget::default())
}

/// Reconcile interrupted or duplicate local-history lineages within an explicit budget.
///
/// This command only repairs evidence that is deterministic: a valid index in
/// the wrong directory is moved or merged into that index's canonical lineage
/// directory. Corrupt or orphaned directories are reported and preserved.
///
/// # Errors
///
/// Returns an error if the history root cannot be scanned.
pub fn reconcile_lineages_with_budget(
    data_dir: &Path,
    budget: LocalHistoryReconcileBudget,
) -> Result<LocalHistoryReconcileReport, LocalHistoryError> {
    let _guard = local_history_lock()
        .lock()
        .map_err(|_| LocalHistoryError::LockPoisoned)?;
    reconcile_lineages_locked(data_dir, budget)
}

fn capture_snapshot_for_path_with_retention(
    data_dir: &Path,
    path: &Path,
    text: &str,
    origin: LocalHistorySnapshotOrigin,
    capture_policy: LocalHistoryCapturePolicy,
    retention: RetentionPolicy,
) -> Result<LocalHistoryCaptureOutcome, LocalHistoryError> {
    let _guard = local_history_lock()
        .lock()
        .map_err(|_| LocalHistoryError::LockPoisoned)?;
    let identity = resolve_document_identity(path)?;
    capture_snapshot_for_identity_locked(
        data_dir,
        identity,
        text,
        origin,
        capture_policy,
        retention,
    )
}

fn capture_snapshot_for_identity_locked(
    data_dir: &Path,
    identity: DocumentSidecarIdentity,
    text: &str,
    origin: LocalHistorySnapshotOrigin,
    capture_policy: LocalHistoryCapturePolicy,
    retention: RetentionPolicy,
) -> Result<LocalHistoryCaptureOutcome, LocalHistoryError> {
    capture_snapshot_for_identity_at_locked(
        data_dir,
        identity,
        text,
        origin,
        capture_policy,
        retention,
        None,
    )
}

fn capture_snapshot_for_identity_at_locked(
    data_dir: &Path,
    identity: DocumentSidecarIdentity,
    text: &str,
    origin: LocalHistorySnapshotOrigin,
    capture_policy: LocalHistoryCapturePolicy,
    retention: RetentionPolicy,
    captured_at_millis: Option<UnixMillis>,
) -> Result<LocalHistoryCaptureOutcome, LocalHistoryError> {
    let normalized = normalize_snapshot_text(text);
    let byte_len = Bytes::from_usize_saturating(normalized.len());
    let content_sha256 = sha256_digest(normalized.as_bytes());
    let load = load_document_for_identity_recovering(data_dir, identity.clone())?;
    if load.outcome == crate::persistence::recovery_metadata::RecoveryLoadOutcome::PreservedDefault
    {
        let path = document_dir(data_dir, &identity).join(lineage_index_file_name());
        return Err(LocalHistoryError::Inspect {
            path,
            source: std::io::Error::other("local-history index preserved in place"),
        });
    }
    let mut document = load.value;

    if capture_policy == LocalHistoryCapturePolicy::DeduplicateLatest
        && retention_policy::should_deduplicate_latest(&document, byte_len, &content_sha256)
    {
        return Ok(LocalHistoryCaptureOutcome::SkippedDuplicate);
    }

    let mut meta = LocalHistorySnapshotMeta::new(origin, byte_len, content_sha256);
    if let Some(captured_at_millis) = captured_at_millis {
        meta.captured_at_millis = captured_at_millis;
    }
    let doc_dir = document_dir(data_dir, &identity);
    fs_write::create_dir_all_durable(&doc_dir)
        .map_err(|e| LocalHistoryError::create_dir(&doc_dir, e))?;
    // Write the body before the index so a crash leaves repairable text
    // evidence instead of metadata that points at a missing snapshot.
    let body_path = snapshot_path(&doc_dir, &meta.snapshot_id);
    editor_io::write_snapshot_to_path(&body_path, &normalized).map_err(|error| {
        LocalHistoryError::WriteSnapshotBody {
            path: body_path,
            source: Box::new(error),
        }
    })?;

    document.identity = identity;
    document.snapshots.push(meta.clone());
    document.sort_newest_first();
    let pruned = trim_document_to_retention(&mut document, retention.per_document_cap);
    // Persist the trimmed index before deleting pruned bodies so a failed
    // index write never leaves `index.json` pointing at a removed snapshot.
    save_document_index(&doc_dir, &document)?;
    remove_snapshot_files(&doc_dir, &pruned);
    enforce_global_retention_locked(data_dir, retention)?;

    Ok(LocalHistoryCaptureOutcome::Stored(meta))
}

fn reconcile_lineages_locked(
    data_dir: &Path,
    budget: LocalHistoryReconcileBudget,
) -> Result<LocalHistoryReconcileReport, LocalHistoryError> {
    let mut report = LocalHistoryReconcileReport::default();
    let base_dir = local_history_dir(data_dir);
    if !path_presence(&base_dir)?.is_present() {
        return Ok(report);
    }

    let started_at = Instant::now();
    let mut entries = scan_dir_entries(&base_dir, budget.scan_policy())?;
    if entries.len() > budget.max_lineages {
        entries.truncate(budget.max_lineages);
        report.deferred_lineages += 1;
    }

    let mut mismatched = Vec::new();
    for entry in entries {
        if budget.elapsed(started_at) {
            report.deferred_lineages += 1;
            break;
        }

        if entry.kind != FileKind::Directory {
            report.orphaned_lineages += 1;
            report.diagnostics.push(RecoveryDiagnostic::repair_skipped(
                RecoveryMetadataClass::LocalHistoryIndex,
                &entry.path,
                "local-history root contained a non-directory entry; evidence was preserved",
            ));
            continue;
        }

        report.scanned_lineages += 1;
        let index_path = entry.path.join(lineage_index_file_name());
        let load = load_history_index(data_dir, &index_path);
        note_storage::trace_recovery_diagnostics(&load.diagnostics);
        report.diagnostics.extend(load.diagnostics);
        let Some(mut document) = load.value else {
            report.orphaned_lineages += 1;
            if !fs_metadata::exists(&index_path) && remove_empty_lineage_dir_if_exists(&entry.path)?
            {
                report.reconciled_lineages += 1;
            } else if !fs_metadata::exists(&index_path) {
                report.diagnostics.push(RecoveryDiagnostic::repair_skipped(
                    RecoveryMetadataClass::LocalHistoryIndex,
                    &index_path,
                    "lineage directory has no trusted index; snapshot bodies were preserved",
                ));
            }
            continue;
        };

        document.sort_newest_first();
        let expected_dir = document_dir(data_dir, &document.identity);
        if expected_dir != entry.path {
            report.mismatched_lineages += 1;
            mismatched.push(LoadedHistoryDocument {
                dir: entry.path,
                document,
            });
        }
    }

    for mut loaded in mismatched {
        if mismatched_reconcile_budget_elapsed(budget, started_at) {
            report.deferred_lineages += 1;
            break;
        }

        let source_dir = loaded.dir.clone();
        let index_path = source_dir.join(lineage_index_file_name());
        let identity = loaded.document.identity.clone();
        match migrate_loaded_document(data_dir, &mut loaded, identity, PER_DOCUMENT_SNAPSHOT_CAP) {
            Ok(()) => report.reconciled_lineages += 1,
            Err(error) => {
                if is_obsolete_lineage_cleanup_error(&error) {
                    report.cleanup_failures += 1;
                }
                report.diagnostics.push(RecoveryDiagnostic::repair_skipped(
                    RecoveryMetadataClass::LocalHistoryIndex,
                    &index_path,
                    format!("lineage reconciliation was incomplete: {error}"),
                ));
            }
        }
    }

    Ok(report)
}

/// Check the second-pass reconciliation budget, with a deterministic test seam.
fn mismatched_reconcile_budget_elapsed(
    budget: LocalHistoryReconcileBudget,
    started_at: Instant,
) -> bool {
    // The test seam is consumed only when the real budget has not elapsed,
    // as before; the production build reduces to the budget alone.
    #[cfg(test)]
    if !budget.elapsed(started_at) && take_mismatched_reconcile_budget_elapsed_for_test() {
        return true;
    }

    budget.elapsed(started_at)
}

fn load_document_for_identity(
    data_dir: &Path,
    identity: DocumentSidecarIdentity,
) -> Result<LocalHistoryDocument, LocalHistoryError> {
    Ok(load_document_for_identity_recovering(data_dir, identity)?.value)
}

fn load_document_for_identity_recovering(
    data_dir: &Path,
    identity: DocumentSidecarIdentity,
) -> Result<RecoveryLoad<LocalHistoryDocument>, LocalHistoryError> {
    let dir = document_dir(data_dir, &identity);
    let index_path = dir.join(lineage_index_file_name());
    let load = load_history_index(data_dir, &index_path);
    note_storage::trace_recovery_diagnostics(&load.diagnostics);
    let mut diagnostics = load.diagnostics;
    if let Some(mut document) = load.value {
        document.sort_newest_first();
        return Ok(RecoveryLoad {
            value: document,
            outcome: load.outcome,
            diagnostics,
        });
    }

    if diagnostics.is_empty() {
        return Ok(RecoveryLoad {
            value: LocalHistoryDocument::empty(identity),
            outcome: load.outcome,
            diagnostics,
        });
    }

    if !diagnostics
        .iter()
        .all(RecoveryDiagnostic::replacement_allowed)
    {
        diagnostics.push(RecoveryDiagnostic::repair_skipped(
            RecoveryMetadataClass::LocalHistoryIndex,
            &index_path,
            "lineage index was preserved in place, so automatic repair cannot replace it safely",
        ));
        return Ok(RecoveryLoad {
            value: LocalHistoryDocument::empty(identity),
            outcome: RecoveryLoadOutcome::PreservedDefault,
            diagnostics,
        });
    }

    match repair_history_index_from_snapshots(&dir, &index_path, identity.clone())? {
        LocalHistoryIndexRepair::Repaired(mut document) => {
            document.sort_newest_first();
            diagnostics.push(RecoveryDiagnostic::repaired(
                RecoveryMetadataClass::LocalHistoryIndex,
                &index_path,
                format!(
                    "rebuilt local-history index from {} snapshot text file(s)",
                    document.snapshots.len()
                ),
            ));
            Ok(RecoveryLoad {
                value: document,
                outcome: RecoveryLoadOutcome::Partial,
                diagnostics,
            })
        }
        LocalHistoryIndexRepair::Skipped(detail) => {
            diagnostics.push(RecoveryDiagnostic::repair_skipped(
                RecoveryMetadataClass::LocalHistoryIndex,
                &index_path,
                detail,
            ));
            Ok(RecoveryLoad {
                value: LocalHistoryDocument::empty(identity),
                outcome: RecoveryLoadOutcome::QuarantinedDefault,
                diagnostics,
            })
        }
    }
}

fn document_dir(data_dir: &Path, identity: &DocumentSidecarIdentity) -> PathBuf {
    local_history_dir(data_dir).join(identity.sidecar_id.as_str())
}

fn snapshot_path(document_dir: &Path, snapshot_id: &SnapshotId) -> PathBuf {
    document_dir.join(format!("{}.{SNAPSHOT_EXTENSION}", snapshot_id.as_str()))
}

fn repair_history_index_from_snapshots(
    document_dir: &Path,
    _index_path: &Path,
    identity: DocumentSidecarIdentity,
) -> Result<LocalHistoryIndexRepair, LocalHistoryError> {
    if !path_presence(document_dir)?.is_present() {
        return Ok(LocalHistoryIndexRepair::Skipped(
            "lineage directory is missing".to_string(),
        ));
    }

    let mut snapshots = Vec::new();
    let mut repair_body_bytes = 0u64;
    for entry in scan_dir_entries(document_dir, DirectoryScanPolicy::visible_workspace())? {
        if entry.kind != FileKind::File
            || entry.path.file_name().and_then(OsStr::to_str) == Some(lineage_index_file_name())
        {
            continue;
        }
        if entry.path.extension().and_then(OsStr::to_str) != Some(SNAPSHOT_EXTENSION) {
            return Ok(LocalHistoryIndexRepair::Skipped(format!(
                "unsupported local-history file {} prevents deterministic repair",
                entry.path.display()
            )));
        }
        let Some(snapshot_id) = entry
            .path
            .file_stem()
            .and_then(OsStr::to_str)
            .map(SnapshotId::new)
        else {
            return Ok(LocalHistoryIndexRepair::Skipped(format!(
                "snapshot filename {} is not valid UTF-8",
                entry.path.display()
            )));
        };
        let Some(captured_at_millis) = captured_millis_from_snapshot_id(snapshot_id.as_str())
        else {
            return Ok(LocalHistoryIndexRepair::Skipped(format!(
                "snapshot filename {} cannot prove capture time",
                entry.path.display()
            )));
        };
        let snapshot_bytes = match validate_snapshot_body_size(&entry.path) {
            Ok(bytes) => bytes,
            Err(error) => {
                return Ok(LocalHistoryIndexRepair::Skipped(format!(
                    "snapshot body {} cannot be read for deterministic repair: {error}",
                    entry.path.display()
                )));
            }
        };
        if repair_body_bytes.saturating_add(snapshot_bytes) > MAX_INDEX_REPAIR_SNAPSHOT_BYTES {
            return Ok(LocalHistoryIndexRepair::Skipped(format!(
                "snapshot repair would exceed the {} MiB local-history repair read budget",
                MAX_INDEX_REPAIR_SNAPSHOT_BYTES / 1024 / 1024
            )));
        }
        repair_body_bytes = repair_body_bytes.saturating_add(snapshot_bytes);
        let text = match read_snapshot_text_after_size_check(&entry.path, snapshot_bytes) {
            Ok(text) => text,
            Err(error) => {
                return Ok(LocalHistoryIndexRepair::Skipped(format!(
                    "snapshot body {} cannot be read for deterministic repair: {error}",
                    entry.path.display()
                )));
            }
        };
        snapshots.push(LocalHistorySnapshotMeta {
            snapshot_id,
            captured_at_millis,
            origin: LocalHistorySnapshotOrigin::Recovered,
            byte_len: Bytes::from_usize_saturating(text.len()),
            content_sha256: sha256_digest(text.as_bytes()),
        });
    }

    if snapshots.is_empty() {
        return Ok(LocalHistoryIndexRepair::Skipped(
            "no snapshot text files were available to rebuild the lineage".to_string(),
        ));
    }

    let mut document = LocalHistoryDocument {
        identity,
        snapshots,
    };
    document.sort_newest_first();
    save_document_index(document_dir, &document)?;
    Ok(LocalHistoryIndexRepair::Repaired(document))
}

fn load_snapshot_text_bounded_cancellable(
    path: &Path,
    cancellation: &LocalHistoryPreviewCancellation,
) -> Result<Option<String>, LocalHistoryError> {
    let byte_size = validate_snapshot_body_size(path)?;
    read_snapshot_text_after_size_check_cancellable(path, byte_size, cancellation)
}

fn validate_snapshot_body_size(path: &Path) -> Result<u64, LocalHistoryError> {
    let facts = fs_metadata::file_facts(path).map_err(|e| LocalHistoryError::inspect(path, e))?;
    if facts.kind != FileKind::File {
        return Err(LocalHistoryError::SnapshotNotAFile {
            path: path.to_path_buf(),
        });
    }
    if !availability_for_scale(DocumentScale::for_total_bytes(Bytes::from_bytes(
        facts.byte_size,
    )))
    .allows_browsing()
    {
        return Err(LocalHistoryError::SnapshotTooLarge {
            path: path.to_path_buf(),
            limit: iec_size(HISTORY_UNAVAILABLE_BYTES),
        });
    }
    Ok(facts.byte_size)
}

fn read_snapshot_text_after_size_check(
    path: &Path,
    byte_size: u64,
) -> Result<String, LocalHistoryError> {
    let cancellation = LocalHistoryPreviewCancellation::default();
    read_snapshot_text_after_size_check_cancellable(path, byte_size, &cancellation)?
        .ok_or(LocalHistoryError::UnexpectedCancellation)
}

fn read_snapshot_text_after_size_check_cancellable(
    path: &Path,
    byte_size: u64,
    cancellation: &LocalHistoryPreviewCancellation,
) -> Result<Option<String>, LocalHistoryError> {
    read_snapshot_text_with_cancel_check(path, byte_size, || {
        delay_local_history_preview_read_for_test();
        cancellation.is_cancelled()
    })
}

fn read_snapshot_text_with_cancel_check(
    path: &Path,
    byte_size: u64,
    mut cancelled: impl FnMut() -> bool,
) -> Result<Option<String>, LocalHistoryError> {
    let bytes =
        match fs_read::bounded_bytes(path, HISTORY_UNAVAILABLE_BYTES, byte_size, &mut cancelled) {
            Ok(bytes) => bytes,
            Err(fs_read::BoundedFileReadError::Cancelled) => return Ok(None),
            Err(source) => {
                return Err(LocalHistoryError::ReadSnapshot {
                    path: path.to_path_buf(),
                    source,
                });
            }
        };
    let text =
        simdutf8::basic::from_utf8(&bytes).map_err(|source| LocalHistoryError::InvalidUtf8 {
            path: path.to_path_buf(),
            source,
        })?;
    Ok(Some(text.to_string()))
}

fn captured_millis_from_snapshot_id(snapshot_id: &str) -> Option<UnixMillis> {
    let mut parts = snapshot_id.split('-');
    if parts.next()? != "history" {
        return None;
    }
    let nanos_hex = parts.next()?;
    let counter_hex = parts.next()?;
    if parts.next().is_some() || nanos_hex.len() != 32 || counter_hex.len() != 16 {
        return None;
    }
    let nanos = u128::from_str_radix(nanos_hex, 16).ok()?;
    u64::try_from(nanos / 1_000_000).ok().map(UnixMillis::new)
}

fn normalize_snapshot_text(text: &str) -> String {
    if !text.contains('\r') {
        return text.to_string();
    }

    text.replace("\r\n", "\n").replace('\r', "\n")
}

fn save_document_index(
    document_dir: &Path,
    document: &LocalHistoryDocument,
) -> Result<(), LocalHistoryError> {
    let index_path = document_dir.join(lineage_index_file_name());
    let data_dir = document_dir
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| LocalHistoryError::IndexOutsideAppData {
            path: index_path.clone(),
        })?;
    note_storage::save_json_file_recovering(
        data_dir,
        &index_path,
        RecoveryMetadataClass::LocalHistoryIndex,
        document,
    )
    .map_err(|error| LocalHistoryError::SaveIndex {
        path: index_path,
        source: Box::new(error),
    })
}

fn trim_document_to_retention(
    document: &mut LocalHistoryDocument,
    per_document_cap: usize,
) -> Vec<LocalHistorySnapshotMeta> {
    retention_policy::trim_document_to_cap(document, per_document_cap)
}

fn enforce_global_retention_locked(
    data_dir: &Path,
    retention: RetentionPolicy,
) -> Result<(), LocalHistoryError> {
    let base_dir = local_history_dir(data_dir);
    if !path_presence(&base_dir)?.is_present() {
        return Ok(());
    }

    let mut documents = load_all_documents_from_base(&base_dir)?;
    let total_snapshots: usize = documents
        .iter()
        .map(|loaded| loaded.document.snapshots.len())
        .sum();
    if total_snapshots <= retention.global_cap {
        return Ok(());
    }

    let mut entries = Vec::with_capacity(total_snapshots);
    let mut keys = Vec::with_capacity(total_snapshots);
    for (document_index, loaded) in documents.iter().enumerate() {
        for meta in &loaded.document.snapshots {
            entries.push((document_index, &meta.snapshot_id));
            keys.push((meta.captured_at_millis, &meta.snapshot_id));
        }
    }

    let mut keep_by_document: HashMap<usize, HashSet<SnapshotId>> = HashMap::new();
    for kept_idx in retention_policy::select_global_retained_indices(&keys, retention.global_cap) {
        let (doc_index, snapshot_id) = entries[kept_idx];
        keep_by_document
            .entry(doc_index)
            .or_default()
            .insert(snapshot_id.clone());
    }

    for (index, loaded) in documents.iter_mut().enumerate() {
        let Some(keep_ids) = keep_by_document.get(&index) else {
            let _ = fs_mutate::remove_dir_all_if_exists(&loaded.dir);
            continue;
        };

        let removed: Vec<_> = loaded
            .document
            .snapshots
            .iter()
            .filter(|meta| !keep_ids.contains(&meta.snapshot_id))
            .cloned()
            .collect();
        if removed.is_empty() {
            continue;
        }

        loaded
            .document
            .snapshots
            .retain(|meta| keep_ids.contains(&meta.snapshot_id));
        if loaded.document.snapshots.is_empty() {
            let _ = fs_mutate::remove_dir_all_if_exists(&loaded.dir);
            continue;
        }

        save_document_index(&loaded.dir, &loaded.document)?;
        remove_snapshot_files(&loaded.dir, &removed);
    }

    Ok(())
}

fn load_all_documents_from_base(
    base_dir: &Path,
) -> Result<Vec<LoadedHistoryDocument>, LocalHistoryError> {
    let mut documents = Vec::new();
    for entry in scan_dir_entries(base_dir, DirectoryScanPolicy::visible_workspace())? {
        let path = entry.path;
        if entry.kind != FileKind::Directory {
            continue;
        }

        let Some(mut document) = note_storage::peek_json_file::<LocalHistoryDocument>(
            &path.join(lineage_index_file_name()),
            RecoveryMetadataClass::LocalHistoryIndex,
        ) else {
            continue;
        };
        document.sort_newest_first();
        documents.push(LoadedHistoryDocument {
            dir: path,
            document,
        });
    }
    Ok(documents)
}

fn migrate_loaded_document(
    data_dir: &Path,
    loaded: &mut LoadedHistoryDocument,
    new_identity: DocumentSidecarIdentity,
    per_document_cap: usize,
) -> Result<(), LocalHistoryError> {
    let target_dir = document_dir(data_dir, &new_identity);
    if loaded.dir == target_dir {
        if let Some(disk_doc) =
            load_history_index(data_dir, &loaded.dir.join(lineage_index_file_name())).value
        {
            if disk_doc.identity == new_identity {
                return Ok(());
            }
            loaded.document = disk_doc;
        }
        loaded.document.identity = new_identity;
        loaded.document.sort_newest_first();
        save_document_index(&loaded.dir, &loaded.document)?;
        return Ok(());
    }

    if !path_presence(&target_dir)?.is_present() {
        if let Some(parent) = target_dir.parent() {
            fs_write::create_dir_all_durable(parent)
                .map_err(|e| LocalHistoryError::create_dir(parent, e))?;
        }
        fs_write::rename_durable(&loaded.dir, &target_dir).map_err(|source| {
            LocalHistoryError::MoveLineage {
                from: loaded.dir.clone(),
                to: target_dir.clone(),
                source,
            }
        })?;
        loaded.dir = target_dir;
        loaded.document.identity = new_identity;
        let mut present = Vec::with_capacity(loaded.document.snapshots.len());
        for meta in &loaded.document.snapshots {
            if path_presence(&snapshot_path(&loaded.dir, &meta.snapshot_id))?.is_present() {
                present.push(meta.clone());
            }
        }
        loaded.document.snapshots = present;
        loaded.document.sort_newest_first();
        save_document_index(&loaded.dir, &loaded.document)?;
        return Ok(());
    }

    let target_load = load_document_for_identity_recovering(data_dir, new_identity.clone())?;
    if target_load.outcome
        == crate::persistence::recovery_metadata::RecoveryLoadOutcome::PreservedDefault
    {
        return Err(LocalHistoryError::Inspect {
            path: target_dir.join(lineage_index_file_name()),
            source: std::io::Error::other("local-history index preserved in place"),
        });
    }
    let mut target_document = target_load.value;

    let mut migrated_snapshots = Vec::new();
    for meta in &loaded.document.snapshots {
        let from = snapshot_path(&loaded.dir, &meta.snapshot_id);
        let to = snapshot_path(&target_dir, &meta.snapshot_id);
        let source_presence = path_presence(&from)?;
        let target_presence = path_presence(&to)?;
        if source_presence == PathPresence::Missing && target_presence == PathPresence::Missing {
            continue;
        }
        if source_presence == PathPresence::Present && target_presence == PathPresence::Missing {
            // Prefer rename to preserve metadata. Copy only when the rename
            // failed because the lineages are on different filesystems: any
            // other failure, including a parent sync after the rename took
            // effect, propagates so a retry resumes from the source-absent,
            // target-present branch above. The source lineage is deleted only
            // after the target index has been rewritten, leaving retryable
            // evidence if cleanup later fails.
            fs_write::rename_durable(&from, &to)
                .or_else(|error| {
                    if fs_write::is_cross_device(&error) {
                        fs_write::move_durable(&from, &to, WriteLabel::LOCAL_HISTORY_COPY)
                    } else {
                        Err(error)
                    }
                })
                .map_err(|source| LocalHistoryError::MoveSnapshot { from, to, source })?;
        }
        migrated_snapshots.push(meta.clone());
    }

    target_document.identity = new_identity;
    let pruned = retention_policy::merge_lineage_snapshots(
        &mut target_document,
        migrated_snapshots,
        per_document_cap,
    );
    save_document_index(&target_dir, &target_document)?;
    remove_snapshot_files(&target_dir, &pruned);
    remove_obsolete_lineage(&loaded.dir)?;
    loaded.dir = target_dir;
    loaded.document = target_document;
    Ok(())
}

fn remove_obsolete_lineage(path: &Path) -> Result<(), LocalHistoryError> {
    maybe_fail_obsolete_lineage_cleanup_for_test(path)?;
    fs_mutate::remove_dir_all_if_exists(path)
        .map(|_| ())
        .map_err(|source| LocalHistoryError::ObsoleteLineageCleanup {
            path: path.to_path_buf(),
            source,
        })
}

/// Inject the cleanup failure used by cross-environment retry tests.
#[cfg(any(test, feature = "test-utils"))]
fn maybe_fail_obsolete_lineage_cleanup_for_test(path: &Path) -> Result<(), LocalHistoryError> {
    let should_fail = {
        let mut failure = obsolete_lineage_cleanup_failure()
            .lock()
            .expect("obsolete-lineage cleanup failure hook poisoned");
        let should_fail = match failure.as_ref() {
            Some(ObsoleteLineageCleanupFailure::Path(target)) => target == path,
            None => false,
        };
        if should_fail {
            *failure = None;
        }
        should_fail
    };

    if should_fail {
        return Err(LocalHistoryError::ObsoleteLineageCleanup {
            path: path.to_path_buf(),
            source: std::io::Error::other("injected cleanup failure"),
        });
    }
    Ok(())
}

#[cfg(any(test, feature = "test-utils"))]
fn obsolete_lineage_cleanup_failure() -> &'static Mutex<Option<ObsoleteLineageCleanupFailure>> {
    static FAILURE: OnceLock<Mutex<Option<ObsoleteLineageCleanupFailure>>> = OnceLock::new();
    FAILURE.get_or_init(|| Mutex::new(None))
}

#[cfg(test)]
fn take_mismatched_reconcile_budget_elapsed_for_test() -> bool {
    MISMATCHED_RECONCILE_BUDGET_ELAPSED.with(|should_expire| should_expire.replace(false))
}

#[cfg(test)]
thread_local! {
    // Sleeping until the wall-clock budget expires would make reconciliation
    // tests flaky. Thread-local ownership prevents one parallel test from
    // consuming another test's deterministic one-shot branch.
    static MISMATCHED_RECONCILE_BUDGET_ELAPSED: std::cell::Cell<bool> = const {
        std::cell::Cell::new(false)
    };
}

#[cfg(not(any(test, feature = "test-utils")))]
fn maybe_fail_obsolete_lineage_cleanup_for_test(_path: &Path) -> Result<(), LocalHistoryError> {
    Ok(())
}

fn is_obsolete_lineage_cleanup_error(error: &LocalHistoryError) -> bool {
    matches!(error, LocalHistoryError::ObsoleteLineageCleanup { .. })
}

fn cleanup_empty_fallback_lineage(
    data_dir: &Path,
    old_path: &Path,
) -> Result<bool, LocalHistoryError> {
    // Fallback identities used the displayed path as their canonical key. Only
    // an empty directory is removed here, so any non-empty or symlink-derived
    // evidence stays available for the general reconciliation pass.
    let fallback_identity =
        DocumentSidecarIdentity::from_paths(old_path.to_path_buf(), old_path.to_path_buf());
    let fallback_dir = document_dir(data_dir, &fallback_identity);
    remove_empty_lineage_dir_if_exists(&fallback_dir)
}

fn remove_empty_lineage_dir_if_exists(path: &Path) -> Result<bool, LocalHistoryError> {
    if !fs_metadata::path_status(path)
        .map_err(|e| LocalHistoryError::inspect(path, e))?
        .is_directory()
    {
        return Ok(false);
    }
    let entries = fs_tree::scan_directory(
        path,
        DirectoryScanPolicy {
            max_entries: 1,
            include_hidden: true,
        },
    )
    .map_err(|e| LocalHistoryError::scan_dir(path, e))?;
    if !entries.is_empty() {
        return Ok(false);
    }
    remove_obsolete_lineage(path)?;
    Ok(true)
}

fn load_history_index(
    data_dir: &Path,
    index_path: &Path,
) -> crate::persistence::recovery_metadata::RecoveryLoad<Option<LocalHistoryDocument>> {
    note_storage::load_json_file_recovering(
        data_dir,
        index_path,
        RecoveryMetadataClass::LocalHistoryIndex,
    )
}

fn remove_snapshot_files(document_dir: &Path, snapshots: &[LocalHistorySnapshotMeta]) {
    for meta in snapshots {
        let path = snapshot_path(document_dir, &meta.snapshot_id);
        if let Err(error) = fs_mutate::remove_file_if_exists(&path) {
            tracing::warn!(
                "Failed to delete pruned history snapshot {}: {error}",
                path.display()
            );
        }
    }
}

fn local_history_lock() -> &'static Mutex<()> {
    // Process-local mutex serializes read-modify-write sequences for history
    // indexes; `OnceLock` creates it lazily without global constructor order.
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

#[cfg(test)]
mod tests {
    use std::assert_matches;
    use std::time::Duration;

    use tempfile::TempDir;

    use super::*;
    use crate::filesystem::fixture;
    use lushtext_model::values::ContentSha256;

    fn seed_file(dir: &TempDir, rel: &str, content: &str) -> PathBuf {
        let path = dir.path().join(rel);
        if let Some(parent) = path.parent() {
            fixture::create_dir_all(parent);
        }
        fixture::write_text(&path, content);
        path
    }

    fn stored_meta(outcome: LocalHistoryCaptureOutcome) -> LocalHistorySnapshotMeta {
        match outcome {
            LocalHistoryCaptureOutcome::Stored(meta) => meta,
            LocalHistoryCaptureOutcome::SkippedDuplicate => {
                panic!("capture should have stored a snapshot")
            }
        }
    }

    fn history_dir_for_path(data_dir: &Path, path: &Path) -> PathBuf {
        let identity = resolve_document_identity(path).expect("resolve identity");
        document_dir(data_dir, &identity)
    }

    #[test]
    fn preview_coordinator_retains_only_one_active_and_one_latest_selection() {
        let mut coordinator = LocalHistoryPreviewCoordinator::default();
        let request = |snapshot_id: &str| LocalHistoryPreviewRequest {
            path: PathBuf::from("/workspace/file.txt"),
            snapshot_id: SnapshotId::new(snapshot_id),
        };
        let first = coordinator
            .submit(request("first"))
            .expect("first selection starts");
        assert!(coordinator.submit(request("middle")).is_none());
        assert!(coordinator.submit(request("latest")).is_none());
        assert!(first.cancellation.is_cancelled());
        assert_eq!(coordinator.snapshot().active, 1);
        assert_eq!(coordinator.snapshot().pending, 1);

        let latest = coordinator
            .finish(first.generation)
            .expect("latest selection starts");
        assert_eq!(latest.request.snapshot_id.as_str(), "latest");
        assert_eq!(coordinator.snapshot().active_high_water, 1);
        assert_eq!(coordinator.snapshot().pending_high_water, 1);
    }

    #[test]
    fn bounded_preview_read_observes_cancellation_between_chunks() {
        let file = tempfile::NamedTempFile::new().expect("preview body temp file");
        fixture::write_text(file.path(), &"x".repeat(256 * 1024));
        let mut checks = 0usize;

        let text = read_snapshot_text_with_cancel_check(file.path(), 256 * 1024, || {
            checks = checks.saturating_add(1);
            checks >= 2
        })
        .expect("cancelled preview read");

        assert!(text.is_none());
        assert!(checks >= 2);
    }

    fn seed_lineage_in_dir(document_dir: &Path, identity: DocumentSidecarIdentity, text: &str) {
        fixture::create_dir_all(document_dir);
        let meta = LocalHistorySnapshotMeta {
            snapshot_id: SnapshotId::new(
                lushtext_model::persistence::sidecar_identity::next_record_id("history"),
            ),
            captured_at_millis: UnixMillis::now(),
            origin: LocalHistorySnapshotOrigin::Save,
            byte_len: Bytes::from_usize_saturating(text.len()),
            content_sha256: sha256_digest(text.as_bytes()),
        };
        fixture::write_text(&snapshot_path(document_dir, &meta.snapshot_id), text);
        save_document_index(
            document_dir,
            &LocalHistoryDocument {
                identity,
                snapshots: vec![meta],
            },
        )
        .expect("save seeded lineage index");
    }

    #[test]
    fn local_history_policy_constants_are_stable() {
        assert_eq!(lineage_index_file_name(), "index.json");
        assert_eq!(SNAPSHOT_EXTENSION, "txt");
        assert_eq!(PER_DOCUMENT_SNAPSHOT_CAP, 64);
        assert_eq!(GLOBAL_SNAPSHOT_CAP, 256);
        assert_eq!(DEFAULT_RECONCILE_MAX_LINEAGES, 512);
        assert_eq!(DEFAULT_RECONCILE_MAX_MILLIS, 50);
        assert_eq!(MAX_INDEX_REPAIR_SNAPSHOT_BYTES, 64 * 1024 * 1024);
    }

    #[test]
    fn reconcile_budget_elapsed_reports_zero_budget_or_expired_deadline() {
        assert!(LocalHistoryReconcileBudget::new(10, Duration::ZERO).elapsed(Instant::now()));
        assert!(
            !LocalHistoryReconcileBudget::new(10, Duration::from_secs(60)).elapsed(Instant::now())
        );
        assert!(
            LocalHistoryReconcileBudget::new(10, Duration::from_millis(1)).elapsed(
                Instant::now()
                    .checked_sub(Duration::from_millis(5))
                    .expect("small test duration should fit before now"),
            )
        );
    }

    #[test]
    fn reconcile_report_deferred_work_requires_positive_deferred_lineages() {
        assert!(!LocalHistoryReconcileReport::default().has_deferred_work());
        assert!(
            LocalHistoryReconcileReport {
                deferred_lineages: 1,
                ..LocalHistoryReconcileReport::default()
            }
            .has_deferred_work()
        );
    }

    #[test]
    fn captured_millis_from_snapshot_id_requires_full_history_id_shape() {
        let nanos = 1_234_567_890_123u128;
        let valid = format!("history-{nanos:032x}-{:016x}", 7u64);

        assert_eq!(
            captured_millis_from_snapshot_id(&valid),
            Some(UnixMillis::new(1_234_567))
        );
        assert_eq!(
            captured_millis_from_snapshot_id(&format!("{valid}-extra")),
            None
        );
        assert_eq!(
            captured_millis_from_snapshot_id(
                "draft-00000000000000000000000000000000-0000000000000007"
            ),
            None
        );
        assert_eq!(
            captured_millis_from_snapshot_id("history-abc-0000000000000007"),
            None
        );
        assert_eq!(
            captured_millis_from_snapshot_id("history-00000000000000000000011f71fb04cb-abc"),
            None
        );
    }

    #[test]
    fn availability_policy_maps_file_sizes_to_capture_and_browse_modes() {
        let cases = [
            (0, LocalHistoryAvailability::Full, true, true),
            (1_000_001, LocalHistoryAvailability::Full, true, true),
            (10_000_001, LocalHistoryAvailability::Full, true, true),
            (16 * 1024 * 1024, LocalHistoryAvailability::Full, true, true),
            (
                16 * 1024 * 1024 + 1,
                LocalHistoryAvailability::SaveOnly,
                false,
                true,
            ),
            (50_000_001, LocalHistoryAvailability::SaveOnly, false, true),
            (
                64 * 1024 * 1024,
                LocalHistoryAvailability::SaveOnly,
                false,
                true,
            ),
            (
                64 * 1024 * 1024 + 1,
                LocalHistoryAvailability::Unavailable,
                false,
                false,
            ),
            (
                500_000_001,
                LocalHistoryAvailability::Unavailable,
                false,
                false,
            ),
        ];

        for (bytes, expected, allows_capture, allows_browsing) in cases {
            let availability =
                availability_for_scale(DocumentScale::for_total_bytes(Bytes::from_bytes(bytes)));

            assert_eq!(availability, expected);
            assert_eq!(
                availability.allows_automatic_capture(),
                allows_capture,
                "{bytes} automatic capture policy changed"
            );
            assert_eq!(
                availability.allows_browsing(),
                allows_browsing,
                "{bytes} browsing policy changed"
            );
        }
    }

    #[test]
    fn live_buffer_availability_uses_conservative_utf8_boundaries() {
        assert_eq!(
            availability_for_live_buffer_chars(0),
            LocalHistoryAvailability::Full
        );
        assert_eq!(
            availability_for_live_buffer_chars(4 * 1024 * 1024),
            LocalHistoryAvailability::Full
        );
        assert_eq!(
            availability_for_live_buffer_chars(4 * 1024 * 1024 + 1),
            LocalHistoryAvailability::SaveOnly
        );
        assert_eq!(
            availability_for_live_buffer_chars(16 * 1024 * 1024),
            LocalHistoryAvailability::SaveOnly
        );
        assert_eq!(
            availability_for_live_buffer_chars(16 * 1024 * 1024 + 1),
            LocalHistoryAvailability::Unavailable
        );
        assert_eq!(
            availability_for_live_buffer_chars(-1),
            LocalHistoryAvailability::Unavailable
        );

        let unicode = "é🙂漢字";
        assert!(unicode.len() > unicode.chars().count());
        assert_eq!(
            availability_for_live_buffer_chars(
                i32::try_from(unicode.chars().count()).expect("small fixture")
            ),
            LocalHistoryAvailability::Full
        );
    }

    #[test]
    fn incoming_utf8_availability_uses_exact_body_bytes() {
        assert_eq!(
            availability_for_utf8_bytes(16 * 1024 * 1024),
            LocalHistoryAvailability::Full
        );
        assert_eq!(
            availability_for_utf8_bytes(16 * 1024 * 1024 + 1),
            LocalHistoryAvailability::SaveOnly
        );
        assert_eq!(
            availability_for_utf8_bytes(64 * 1024 * 1024 + 1),
            LocalHistoryAvailability::Unavailable
        );

        let multibyte = "🙂".repeat(4 * 1024 * 1024 + 1);
        assert_eq!(
            availability_for_utf8_bytes(multibyte.len()),
            LocalHistoryAvailability::SaveOnly
        );
    }

    #[test]
    fn capture_snapshot_deduplicates_latest_text() {
        let dir = TempDir::new().expect("tempdir");
        let path = seed_file(&dir, "workspace/file.txt", "one\n");

        let first = capture_snapshot_for_path_with_retention(
            dir.path(),
            &path,
            "one\n",
            LocalHistorySnapshotOrigin::Save,
            LocalHistoryCapturePolicy::DeduplicateLatest,
            RetentionPolicy {
                per_document_cap: 4,
                global_cap: 8,
            },
        )
        .expect("capture first");
        let second = capture_snapshot_for_path_with_retention(
            dir.path(),
            &path,
            "one\n",
            LocalHistorySnapshotOrigin::Save,
            LocalHistoryCapturePolicy::DeduplicateLatest,
            RetentionPolicy {
                per_document_cap: 4,
                global_cap: 8,
            },
        )
        .expect("capture duplicate");

        assert_matches!(first, LocalHistoryCaptureOutcome::Stored(_));
        assert_eq!(second, LocalHistoryCaptureOutcome::SkippedDuplicate);
        assert_eq!(
            list_snapshots_for_path(dir.path(), &path)
                .expect("list snapshots")
                .len(),
            1
        );
    }

    #[test]
    fn capture_snapshot_normalizes_carriage_returns_before_storing() {
        let dir = TempDir::new().expect("tempdir");
        let path = seed_file(&dir, "workspace/file.txt", "one\n");

        let outcome = capture_snapshot_for_path(
            dir.path(),
            &path,
            "one\r\ntwo\rthree\n",
            LocalHistorySnapshotOrigin::Save,
            LocalHistoryCapturePolicy::DeduplicateLatest,
        )
        .expect("capture snapshot");
        let meta = stored_meta(outcome);
        let loaded = load_snapshot_for_path(dir.path(), &path, &meta.snapshot_id)
            .expect("load snapshot")
            .expect("snapshot should exist");

        assert_eq!(loaded.text, "one\ntwo\nthree\n");
        assert_eq!(
            loaded.meta.byte_len,
            Bytes::from_usize_saturating("one\ntwo\nthree\n".len())
        );
        assert_eq!(
            loaded.meta.content_sha256,
            sha256_digest(b"one\ntwo\nthree\n")
        );
    }

    #[test]
    fn capture_snapshot_orders_newest_first() {
        let dir = TempDir::new().expect("tempdir");
        let path = seed_file(&dir, "workspace/file.txt", "one\n");

        capture_snapshot_for_path(
            dir.path(),
            &path,
            "one\n",
            LocalHistorySnapshotOrigin::Baseline,
            LocalHistoryCapturePolicy::DeduplicateLatest,
        )
        .expect("capture baseline");
        std::thread::sleep(Duration::from_millis(2));
        capture_snapshot_for_path(
            dir.path(),
            &path,
            "two\n",
            LocalHistorySnapshotOrigin::Save,
            LocalHistoryCapturePolicy::DeduplicateLatest,
        )
        .expect("capture save");

        let snapshots = list_snapshots_for_path(dir.path(), &path).expect("list snapshots");
        assert_eq!(snapshots.len(), 2);
        assert_eq!(snapshots[0].origin, LocalHistorySnapshotOrigin::Save);
        assert_eq!(snapshots[1].origin, LocalHistorySnapshotOrigin::Baseline);
    }

    #[test]
    fn corrupt_index_is_repaired_from_snapshot_text_without_deleting_body() {
        let dir = TempDir::new().expect("tempdir");
        let path = seed_file(&dir, "workspace/file.txt", "one\n");
        let meta = stored_meta(
            capture_snapshot_for_path(
                dir.path(),
                &path,
                "recoverable body\n",
                LocalHistorySnapshotOrigin::Save,
                LocalHistoryCapturePolicy::DeduplicateLatest,
            )
            .expect("capture snapshot"),
        );
        let doc_dir = history_dir_for_path(dir.path(), &path);
        let index_path = doc_dir.join(lineage_index_file_name());
        let snapshot_file = snapshot_path(&doc_dir, &meta.snapshot_id);
        fixture::create_dir_all(&doc_dir.join("nested-non-snapshot"));
        fixture::write_text(&index_path, "not local-history json");

        let listing =
            list_snapshots_for_path_recovering(dir.path(), &path).expect("list snapshots");

        assert_eq!(listing.snapshots.len(), 1);
        assert_eq!(listing.snapshots[0].snapshot_id, meta.snapshot_id);
        assert_eq!(
            listing.snapshots[0].origin,
            LocalHistorySnapshotOrigin::Recovered
        );
        assert_eq!(
            listing.snapshots[0].byte_len,
            Bytes::from_usize_saturating("recoverable body\n".len())
        );
        assert_eq!(
            listing.snapshots[0].content_sha256,
            sha256_digest(b"recoverable body\n")
        );
        assert!(
            listing
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.summary().contains("repaired")),
            "repair should be diagnostic"
        );
        assert!(
            fs_metadata::exists(&snapshot_file),
            "snapshot text must survive corrupt index recovery"
        );
        assert!(
            fs_metadata::exists(&index_path),
            "a repaired index should be durably written"
        );
    }

    #[test]
    fn corrupt_index_repair_allows_snapshot_bodies_at_exact_cumulative_budget() {
        let dir = TempDir::new().expect("tempdir");
        let path = seed_file(&dir, "workspace/file.txt", "one\n");
        let identity = resolve_document_identity(&path).expect("identity");
        let doc_dir = document_dir(dir.path(), &identity);
        let index_path = doc_dir.join(lineage_index_file_name());
        fixture::create_dir_all(&doc_dir);
        let half_budget = MAX_INDEX_REPAIR_SNAPSHOT_BYTES / 2;

        for _ in 0..2 {
            let snapshot_id = SnapshotId::new(
                lushtext_model::persistence::sidecar_identity::next_record_id("history"),
            );
            fixture::create_sparse_file(&snapshot_path(&doc_dir, &snapshot_id), half_budget);
        }

        let repair = repair_history_index_from_snapshots(&doc_dir, &index_path, identity)
            .expect("exact-budget repair should complete");

        match repair {
            LocalHistoryIndexRepair::Repaired(document) => {
                assert_eq!(document.snapshots.len(), 2);
                assert_eq!(
                    document
                        .snapshots
                        .iter()
                        .map(|snapshot| snapshot.byte_len.as_bytes())
                        .sum::<u64>(),
                    MAX_INDEX_REPAIR_SNAPSHOT_BYTES
                );
            }
            LocalHistoryIndexRepair::Skipped(reason) => {
                panic!("exact cumulative repair budget should not be skipped: {reason}");
            }
        }
    }

    #[test]
    fn load_snapshot_refuses_body_above_browse_limit_before_reading() {
        let dir = TempDir::new().expect("tempdir");
        let path = seed_file(&dir, "workspace/file.txt", "one\n");
        let meta = stored_meta(
            capture_snapshot_for_path(
                dir.path(),
                &path,
                "small body\n",
                LocalHistorySnapshotOrigin::Save,
                LocalHistoryCapturePolicy::DeduplicateLatest,
            )
            .expect("capture snapshot"),
        );
        let doc_dir = history_dir_for_path(dir.path(), &path);
        let snapshot_file = snapshot_path(&doc_dir, &meta.snapshot_id);
        fixture::create_sparse_file(&snapshot_file, HISTORY_UNAVAILABLE_BYTES + 1);

        let error = load_snapshot_for_path(dir.path(), &path, &meta.snapshot_id)
            .expect_err("oversized snapshot body should be refused before read");

        assert!(
            error.to_string().contains("browse limit"),
            "unexpected oversized snapshot error: {error}"
        );
        assert!(
            fs_metadata::exists(&snapshot_file),
            "oversized snapshot evidence should remain on disk"
        );
    }

    #[test]
    fn corrupt_index_repair_skips_oversized_snapshot_body_without_reading() {
        let dir = TempDir::new().expect("tempdir");
        let path = seed_file(&dir, "workspace/file.txt", "one\n");
        let meta = stored_meta(
            capture_snapshot_for_path(
                dir.path(),
                &path,
                "recoverable body\n",
                LocalHistorySnapshotOrigin::Save,
                LocalHistoryCapturePolicy::DeduplicateLatest,
            )
            .expect("capture snapshot"),
        );
        let doc_dir = history_dir_for_path(dir.path(), &path);
        let index_path = doc_dir.join(lineage_index_file_name());
        let snapshot_file = snapshot_path(&doc_dir, &meta.snapshot_id);
        fixture::create_sparse_file(&snapshot_file, HISTORY_UNAVAILABLE_BYTES + 1);
        fixture::write_text(&index_path, "not local-history json");

        let listing =
            list_snapshots_for_path_recovering(dir.path(), &path).expect("list snapshots");

        assert!(
            listing.snapshots.is_empty(),
            "oversized repair should not expose guessed history"
        );
        assert!(
            listing.diagnostics.iter().any(|diagnostic| matches!(
                &diagnostic.problem,
                crate::persistence::recovery_metadata::RecoveryProblem::RepairSkipped { detail }
                    if detail.contains("browse limit")
            )),
            "oversized repair skip should preserve the detailed reason"
        );
        assert!(
            fs_metadata::exists(&snapshot_file),
            "oversized snapshot text must remain for manual inspection"
        );
    }

    #[test]
    fn ambiguous_corrupt_index_repair_preserves_snapshot_text_without_exposing() {
        let dir = TempDir::new().expect("tempdir");
        let path = seed_file(&dir, "workspace/file.txt", "one\n");
        let meta = stored_meta(
            capture_snapshot_for_path(
                dir.path(),
                &path,
                "ambiguous body\n",
                LocalHistorySnapshotOrigin::Save,
                LocalHistoryCapturePolicy::DeduplicateLatest,
            )
            .expect("capture snapshot"),
        );
        let doc_dir = history_dir_for_path(dir.path(), &path);
        let index_path = doc_dir.join(lineage_index_file_name());
        let snapshot_file = snapshot_path(&doc_dir, &meta.snapshot_id);
        let ambiguous_snapshot = doc_dir.join("snapshot-without-time.txt");
        fixture::rename(&snapshot_file, &ambiguous_snapshot);
        fixture::write_text(&index_path, "not local-history json");

        let listing =
            list_snapshots_for_path_recovering(dir.path(), &path).expect("list snapshots");

        assert!(
            listing.snapshots.is_empty(),
            "ambiguous repair should not expose guessed history"
        );
        assert!(
            listing
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.summary().contains("repair-skipped")),
            "skipped repair should be diagnostic"
        );
        assert!(
            fs_metadata::exists(&ambiguous_snapshot),
            "ambiguous snapshot text must remain for manual inspection"
        );
    }

    #[test]
    fn retention_prunes_per_document_cap_and_snapshot_file() {
        let dir = TempDir::new().expect("tempdir");
        let path = seed_file(&dir, "workspace/file.txt", "one\n");
        let retention = RetentionPolicy {
            per_document_cap: 2,
            global_cap: 10,
        };

        let first_meta = stored_meta(
            capture_snapshot_for_path_with_retention(
                dir.path(),
                &path,
                "v1\n",
                LocalHistorySnapshotOrigin::Save,
                LocalHistoryCapturePolicy::DeduplicateLatest,
                retention,
            )
            .expect("capture first"),
        );
        std::thread::sleep(Duration::from_millis(2));
        capture_snapshot_for_path_with_retention(
            dir.path(),
            &path,
            "v2\n",
            LocalHistorySnapshotOrigin::Save,
            LocalHistoryCapturePolicy::DeduplicateLatest,
            retention,
        )
        .expect("capture second");
        std::thread::sleep(Duration::from_millis(2));
        capture_snapshot_for_path_with_retention(
            dir.path(),
            &path,
            "v3\n",
            LocalHistorySnapshotOrigin::Save,
            LocalHistoryCapturePolicy::DeduplicateLatest,
            retention,
        )
        .expect("capture third");

        let snapshots = list_snapshots_for_path(dir.path(), &path).expect("list snapshots");
        let doc_dir = history_dir_for_path(dir.path(), &path);

        assert_eq!(snapshots.len(), 2);
        assert!(
            !snapshots
                .iter()
                .any(|meta| meta.snapshot_id == first_meta.snapshot_id),
            "oldest metadata should be trimmed"
        );
        assert!(
            !fs_metadata::exists(&snapshot_path(&doc_dir, &first_meta.snapshot_id)),
            "oldest snapshot file should be deleted with its metadata"
        );
    }

    #[test]
    fn retention_prunes_global_cap_across_documents() {
        let dir = TempDir::new().expect("tempdir");
        let first = seed_file(&dir, "workspace/a.txt", "a0\n");
        let second = seed_file(&dir, "workspace/b.txt", "b0\n");
        let third = seed_file(&dir, "workspace/c.txt", "c0\n");
        let retention = RetentionPolicy {
            per_document_cap: 10,
            global_cap: 2,
        };

        let first_meta = stored_meta(
            capture_snapshot_for_path_with_retention(
                dir.path(),
                &first,
                "a1\n",
                LocalHistorySnapshotOrigin::Save,
                LocalHistoryCapturePolicy::DeduplicateLatest,
                retention,
            )
            .expect("capture a1"),
        );
        std::thread::sleep(Duration::from_millis(2));
        let second_meta = stored_meta(
            capture_snapshot_for_path_with_retention(
                dir.path(),
                &second,
                "b1\n",
                LocalHistorySnapshotOrigin::Save,
                LocalHistoryCapturePolicy::DeduplicateLatest,
                retention,
            )
            .expect("capture b1"),
        );
        std::thread::sleep(Duration::from_millis(2));
        let third_meta = stored_meta(
            capture_snapshot_for_path_with_retention(
                dir.path(),
                &third,
                "c1\n",
                LocalHistorySnapshotOrigin::Save,
                LocalHistoryCapturePolicy::DeduplicateLatest,
                retention,
            )
            .expect("capture c1"),
        );

        let first_snapshots = list_snapshots_for_path(dir.path(), &first).expect("list a");
        let second_snapshots = list_snapshots_for_path(dir.path(), &second).expect("list b");
        let third_snapshots = list_snapshots_for_path(dir.path(), &third).expect("list c");
        let first_doc_dir = history_dir_for_path(dir.path(), &first);

        assert!(
            first_snapshots.is_empty(),
            "oldest document should be pruned"
        );
        assert_eq!(second_snapshots.len(), 1);
        assert_eq!(third_snapshots.len(), 1);
        assert!(
            !fs_metadata::exists(&first_doc_dir),
            "empty pruned lineage should be removed"
        );
        assert_eq!(sha256_digest(b"b1\n"), second_snapshots[0].content_sha256);
        assert_eq!(sha256_digest(b"c1\n"), third_snapshots[0].content_sha256);
        assert!(!fs_metadata::exists(&snapshot_path(
            &first_doc_dir,
            &first_meta.snapshot_id
        )));
        assert_eq!(
            load_snapshot_for_path(dir.path(), &second, &second_meta.snapshot_id)
                .expect("load kept second")
                .expect("second snapshot should remain")
                .text,
            "b1\n"
        );
        assert_eq!(
            load_snapshot_for_path(dir.path(), &third, &third_meta.snapshot_id)
                .expect("load kept third")
                .expect("third snapshot should remain")
                .text,
            "c1\n"
        );
    }

    #[test]
    fn retention_prunes_per_document_and_global_caps() {
        let dir = TempDir::new().expect("tempdir");
        let first = seed_file(&dir, "workspace/a.txt", "a0\n");
        let second = seed_file(&dir, "workspace/b.txt", "b0\n");
        let retention = RetentionPolicy {
            per_document_cap: 2,
            global_cap: 3,
        };

        capture_snapshot_for_path_with_retention(
            dir.path(),
            &first,
            "a1\n",
            LocalHistorySnapshotOrigin::Save,
            LocalHistoryCapturePolicy::DeduplicateLatest,
            retention,
        )
        .expect("capture a1");
        std::thread::sleep(Duration::from_millis(2));
        capture_snapshot_for_path_with_retention(
            dir.path(),
            &first,
            "a2\n",
            LocalHistorySnapshotOrigin::Save,
            LocalHistoryCapturePolicy::DeduplicateLatest,
            retention,
        )
        .expect("capture a2");
        std::thread::sleep(Duration::from_millis(2));
        capture_snapshot_for_path_with_retention(
            dir.path(),
            &first,
            "a3\n",
            LocalHistorySnapshotOrigin::Save,
            LocalHistoryCapturePolicy::DeduplicateLatest,
            retention,
        )
        .expect("capture a3");
        std::thread::sleep(Duration::from_millis(2));
        capture_snapshot_for_path_with_retention(
            dir.path(),
            &second,
            "b1\n",
            LocalHistorySnapshotOrigin::Save,
            LocalHistoryCapturePolicy::DeduplicateLatest,
            retention,
        )
        .expect("capture b1");

        let first_snapshots = list_snapshots_for_path(dir.path(), &first).expect("list a");
        let second_snapshots = list_snapshots_for_path(dir.path(), &second).expect("list b");

        assert_eq!(first_snapshots.len(), 2, "per-document cap should trim a1");
        assert_eq!(
            second_snapshots.len(),
            1,
            "global cap should keep newest b1"
        );
        assert_eq!(
            first_snapshots[0].content_sha256,
            sha256_digest(b"a3\n"),
            "newest entry should stay first"
        );
        assert!(
            !first_snapshots
                .iter()
                .any(|meta| meta.content_sha256 == sha256_digest(b"a1\n")),
            "oldest snapshot should be pruned"
        );
    }

    #[test]
    fn move_path_tree_preserves_history_lineage_after_rename() {
        let dir = TempDir::new().expect("tempdir");
        let old_path = seed_file(&dir, "workspace/old.txt", "old\n");

        capture_snapshot_for_path(
            dir.path(),
            &old_path,
            "version one\n",
            LocalHistorySnapshotOrigin::Save,
            LocalHistoryCapturePolicy::DeduplicateLatest,
        )
        .expect("capture history");

        let new_path = dir.path().join("workspace/new.txt");
        fixture::rename(&old_path, &new_path);
        let migrated = move_path_tree(dir.path(), &old_path, &new_path).expect("move tree");

        assert_eq!(migrated, 1);
        let snapshots = list_snapshots_for_path(dir.path(), &new_path).expect("list renamed");
        assert_eq!(snapshots.len(), 1);
        let loaded = load_snapshot_for_path(dir.path(), &new_path, &snapshots[0].snapshot_id)
            .expect("load renamed")
            .expect("snapshot should exist");
        assert_eq!(loaded.text, "version one\n");
    }

    #[test]
    fn move_path_tree_merges_existing_target_and_skips_missing_source_files() {
        let dir = TempDir::new().expect("tempdir");
        let old_path = seed_file(&dir, "workspace/old.txt", "old\n");
        let new_path = seed_file(&dir, "workspace/new.txt", "new\n");

        let moved_meta = stored_meta(
            capture_snapshot_for_path(
                dir.path(),
                &old_path,
                "moved body\n",
                LocalHistorySnapshotOrigin::Save,
                LocalHistoryCapturePolicy::DeduplicateLatest,
            )
            .expect("capture moved snapshot"),
        );
        std::thread::sleep(Duration::from_millis(2));
        let missing_meta = stored_meta(
            capture_snapshot_for_path(
                dir.path(),
                &old_path,
                "missing body\n",
                LocalHistorySnapshotOrigin::Periodic,
                LocalHistoryCapturePolicy::DeduplicateLatest,
            )
            .expect("capture missing snapshot"),
        );
        capture_snapshot_for_path(
            dir.path(),
            &new_path,
            "target body\n",
            LocalHistorySnapshotOrigin::Baseline,
            LocalHistoryCapturePolicy::DeduplicateLatest,
        )
        .expect("capture target snapshot");

        let old_doc_dir = history_dir_for_path(dir.path(), &old_path);
        fixture::remove_file(&snapshot_path(&old_doc_dir, &missing_meta.snapshot_id));

        let migrated = move_path_tree(dir.path(), &old_path, &new_path).expect("move tree");

        assert_eq!(migrated, 1);
        assert!(
            !fs_metadata::exists(&old_doc_dir),
            "source lineage should be removed"
        );
        let snapshots = list_snapshots_for_path(dir.path(), &new_path).expect("list merged");
        assert!(
            snapshots
                .iter()
                .any(|meta| meta.snapshot_id == moved_meta.snapshot_id),
            "metadata for moved snapshot should be merged"
        );
        assert!(
            !snapshots
                .iter()
                .any(|meta| meta.snapshot_id == missing_meta.snapshot_id),
            "metadata without a surviving snapshot body should not be merged"
        );
        let loaded = load_snapshot_for_path(dir.path(), &new_path, &moved_meta.snapshot_id)
            .expect("load moved snapshot")
            .expect("moved snapshot should exist");
        assert_eq!(loaded.text, "moved body\n");
    }

    #[test]
    fn move_path_tree_preserves_target_snapshot_body_on_id_collision() {
        let dir = TempDir::new().expect("tempdir");
        let old_path = seed_file(&dir, "workspace/old.txt", "old\n");
        let new_path = seed_file(&dir, "workspace/new.txt", "new\n");
        let old_identity = resolve_document_identity(&old_path).expect("old identity");
        let new_identity = resolve_document_identity(&new_path).expect("new identity");
        let old_doc_dir = document_dir(dir.path(), &old_identity);
        let new_doc_dir = document_dir(dir.path(), &new_identity);
        let snapshot_id = SnapshotId::new(
            lushtext_model::persistence::sidecar_identity::next_record_id("history"),
        );
        let target_meta = LocalHistorySnapshotMeta {
            snapshot_id: snapshot_id.clone(),
            captured_at_millis: UnixMillis::new(20),
            origin: LocalHistorySnapshotOrigin::Save,
            byte_len: Bytes::from_usize_saturating("target body\n".len()),
            content_sha256: sha256_digest(b"target body\n"),
        };
        let source_meta = LocalHistorySnapshotMeta {
            snapshot_id: snapshot_id.clone(),
            captured_at_millis: UnixMillis::new(10),
            origin: LocalHistorySnapshotOrigin::Baseline,
            byte_len: Bytes::from_usize_saturating("source body\n".len()),
            content_sha256: sha256_digest(b"source body\n"),
        };
        fixture::create_dir_all(&old_doc_dir);
        fixture::create_dir_all(&new_doc_dir);
        fixture::write_text(&snapshot_path(&old_doc_dir, &snapshot_id), "source body\n");
        fixture::write_text(&snapshot_path(&new_doc_dir, &snapshot_id), "target body\n");
        save_document_index(
            &old_doc_dir,
            &LocalHistoryDocument {
                identity: old_identity,
                snapshots: vec![source_meta],
            },
        )
        .expect("save source lineage");
        save_document_index(
            &new_doc_dir,
            &LocalHistoryDocument {
                identity: new_identity,
                snapshots: vec![target_meta],
            },
        )
        .expect("save target lineage");

        let migrated = move_path_tree(dir.path(), &old_path, &new_path).expect("move tree");

        assert_eq!(migrated, 1);
        assert!(!fs_metadata::exists(&old_doc_dir));
        let loaded = load_snapshot_for_path(dir.path(), &new_path, &snapshot_id)
            .expect("load merged snapshot")
            .expect("merged snapshot should exist");
        assert_eq!(loaded.text, "target body\n");
        assert_eq!(loaded.meta.content_sha256, sha256_digest(b"target body\n"));
    }

    #[test]
    fn reconcile_lineages_moves_mismatched_index_into_canonical_directory() {
        let dir = TempDir::new().expect("tempdir");
        let path = seed_file(&dir, "workspace/file.txt", "file\n");
        let identity = resolve_document_identity(&path).expect("identity");
        let mismatched_dir = local_history_dir(dir.path()).join("stale-lineage");
        seed_lineage_in_dir(&mismatched_dir, identity.clone(), "recovered body\n");

        let report = reconcile_lineages_with_budget(
            dir.path(),
            LocalHistoryReconcileBudget::new(8, Duration::from_secs(60)),
        )
        .expect("reconcile lineages");

        assert_eq!(report.scanned_lineages, 1);
        assert_eq!(report.mismatched_lineages, 1);
        assert_eq!(report.reconciled_lineages, 1);
        assert!(!fs_metadata::exists(&mismatched_dir));
        let snapshots = list_snapshots_for_path(dir.path(), &path).expect("list reconciled");
        assert_eq!(snapshots.len(), 1);
        let loaded = load_snapshot_for_path(dir.path(), &path, &snapshots[0].snapshot_id)
            .expect("load reconciled")
            .expect("snapshot exists");
        assert_eq!(loaded.text, "recovered body\n");
        assert_eq!(
            history_dir_for_path(dir.path(), &path),
            document_dir(dir.path(), &identity)
        );
    }

    #[test]
    fn reconcile_lineages_default_wrapper_runs_reconciliation_work() {
        let dir = TempDir::new().expect("tempdir");
        let path = seed_file(&dir, "workspace/file.txt", "file\n");
        let identity = resolve_document_identity(&path).expect("identity");
        let mismatched_dir = local_history_dir(dir.path()).join("stale-lineage");
        seed_lineage_in_dir(&mismatched_dir, identity, "recovered body\n");

        let report = reconcile_lineages(dir.path()).expect("default reconcile");

        assert_eq!(report.scanned_lineages, 1);
        assert_eq!(report.mismatched_lineages, 1);
        assert_eq!(report.reconciled_lineages, 1);
        assert!(!fs_metadata::exists(&mismatched_dir));
    }

    #[test]
    fn reconcile_lineages_merges_duplicate_identity_before_cleanup() {
        let dir = TempDir::new().expect("tempdir");
        let path = seed_file(&dir, "workspace/file.txt", "file\n");
        capture_snapshot_for_path(
            dir.path(),
            &path,
            "target body\n",
            LocalHistorySnapshotOrigin::Save,
            LocalHistoryCapturePolicy::PreserveDuplicate,
        )
        .expect("capture target");
        let identity = resolve_document_identity(&path).expect("identity");
        let duplicate_dir = local_history_dir(dir.path()).join("duplicate-lineage");
        seed_lineage_in_dir(&duplicate_dir, identity, "duplicate body\n");

        let report = reconcile_lineages_with_budget(
            dir.path(),
            LocalHistoryReconcileBudget::new(8, Duration::from_secs(60)),
        )
        .expect("reconcile duplicate");

        assert_eq!(report.mismatched_lineages, 1);
        assert_eq!(report.reconciled_lineages, 1);
        assert!(!fs_metadata::exists(&duplicate_dir));
        let snapshots = list_snapshots_for_path(dir.path(), &path).expect("list merged");
        assert_eq!(snapshots.len(), 2);
        let bodies = snapshots
            .iter()
            .map(|meta| {
                load_snapshot_for_path(dir.path(), &path, &meta.snapshot_id)
                    .expect("load snapshot")
                    .expect("snapshot exists")
                    .text
            })
            .collect::<Vec<_>>();
        assert!(bodies.iter().any(|body| body == "target body\n"));
        assert!(bodies.iter().any(|body| body == "duplicate body\n"));
    }

    #[test]
    fn obsolete_lineage_cleanup_error_detection_is_narrow() {
        let cleanup = LocalHistoryError::ObsoleteLineageCleanup {
            path: PathBuf::from("/tmp/example"),
            source: std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied"),
        };
        let unrelated = LocalHistoryError::ScanDir {
            path: PathBuf::from("/tmp/example"),
            source: std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied"),
        };

        assert!(is_obsolete_lineage_cleanup_error(&cleanup));
        assert!(!is_obsolete_lineage_cleanup_error(&unrelated));
    }

    #[test]
    fn validate_snapshot_body_size_rejects_directory_as_snapshot_not_a_file() {
        let dir = TempDir::new().expect("tempdir");
        let snapshot_dir = dir.path().join("snapshot.txt");
        fixture::create_dir(&snapshot_dir);

        let error =
            validate_snapshot_body_size(&snapshot_dir).expect_err("directory is not a snapshot");
        assert!(matches!(error, LocalHistoryError::SnapshotNotAFile { .. }));
    }

    #[test]
    fn cleanup_empty_fallback_lineage_removes_only_empty_directories() {
        let dir = TempDir::new().expect("tempdir");
        let empty_path = dir.path().join("workspace/empty.txt");
        let empty_identity =
            DocumentSidecarIdentity::from_paths(empty_path.clone(), empty_path.clone());
        let empty_dir = document_dir(dir.path(), &empty_identity);
        fixture::create_dir_all(&empty_dir);

        let removed_empty =
            cleanup_empty_fallback_lineage(dir.path(), &empty_path).expect("cleanup empty lineage");

        assert!(removed_empty);
        assert!(!fs_metadata::exists(&empty_dir));

        let preserved_path = dir.path().join("workspace/preserved.txt");
        let preserved_identity =
            DocumentSidecarIdentity::from_paths(preserved_path.clone(), preserved_path.clone());
        let preserved_dir = document_dir(dir.path(), &preserved_identity);
        fixture::create_dir_all(&preserved_dir);
        fixture::write_text(&preserved_dir.join("snapshot.txt"), "body\n");

        let removed_preserved = cleanup_empty_fallback_lineage(dir.path(), &preserved_path)
            .expect("cleanup non-empty lineage");

        assert!(!removed_preserved);
        assert!(fs_metadata::exists(&preserved_dir));
    }

    #[test]
    fn reconcile_lineages_preserves_orphan_directory_and_reports_diagnostic() {
        let dir = TempDir::new().expect("tempdir");
        let orphan_dir = local_history_dir(dir.path()).join("orphan-lineage");
        fixture::create_dir_all(&orphan_dir);
        fixture::write_text(&orphan_dir.join("history-without-index.txt"), "body\n");

        let report = reconcile_lineages_with_budget(
            dir.path(),
            LocalHistoryReconcileBudget::new(8, Duration::from_secs(60)),
        )
        .expect("reconcile orphan");

        assert_eq!(report.scanned_lineages, 1);
        assert_eq!(report.orphaned_lineages, 1);
        assert!(
            fs_metadata::exists(&orphan_dir),
            "orphaned evidence must remain on disk"
        );
        assert!(
            report
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.summary().contains("repair-skipped")),
            "orphan should be diagnostic"
        );
    }

    #[test]
    fn reconcile_lineages_reports_non_directory_root_entries_as_orphaned() {
        let dir = TempDir::new().expect("tempdir");
        let orphan_file = local_history_dir(dir.path()).join("not-a-lineage.txt");
        fixture::create_dir_all(&local_history_dir(dir.path()));
        fixture::write_text(&orphan_file, "not a lineage\n");

        let report = reconcile_lineages_with_budget(
            dir.path(),
            LocalHistoryReconcileBudget::new(8, Duration::from_secs(60)),
        )
        .expect("reconcile non-directory root entry");

        assert_eq!(report.scanned_lineages, 0);
        assert_eq!(report.orphaned_lineages, 1);
        assert!(fs_metadata::exists(&orphan_file));
        assert_eq!(report.diagnostics.len(), 1);
        assert_eq!(
            report.diagnostics[0].class,
            RecoveryMetadataClass::LocalHistoryIndex
        );
    }

    #[test]
    fn reconcile_lineages_defers_immediately_when_elapsed_budget_is_zero() {
        let dir = TempDir::new().expect("tempdir");
        fixture::create_dir_all(&local_history_dir(dir.path()).join("pending-lineage"));

        let report = reconcile_lineages_with_budget(
            dir.path(),
            LocalHistoryReconcileBudget::new(8, Duration::ZERO),
        )
        .expect("zero-budget reconcile");

        assert_eq!(report.scanned_lineages, 0);
        assert_eq!(report.deferred_lineages, 1);
        assert!(report.has_deferred_work());
    }

    #[test]
    fn reconcile_lineages_defers_work_when_scan_budget_is_reached() {
        let dir = TempDir::new().expect("tempdir");
        for index in 0..3 {
            let path = seed_file(&dir, &format!("workspace/file-{index}.txt"), "file\n");
            let identity = resolve_document_identity(&path).expect("identity");
            let mismatched_dir = local_history_dir(dir.path()).join(format!("stale-{index}"));
            seed_lineage_in_dir(&mismatched_dir, identity, "body\n");
        }

        let report = reconcile_lineages_with_budget(
            dir.path(),
            LocalHistoryReconcileBudget::new(1, Duration::from_secs(60)),
        )
        .expect("bounded reconcile");

        assert_eq!(report.scanned_lineages, 1);
        assert!(report.has_deferred_work());
    }

    #[test]
    fn reconcile_lineages_counts_budget_defer_after_mismatch_scan() {
        let dir = TempDir::new().expect("tempdir");
        let path = seed_file(&dir, "workspace/file.txt", "file\n");
        let identity = resolve_document_identity(&path).expect("identity");
        let mismatched_dir = local_history_dir(dir.path()).join("stale-lineage");
        seed_lineage_in_dir(&mismatched_dir, identity, "body\n");
        force_next_mismatched_reconcile_budget_elapsed_for_test();

        let report = reconcile_lineages_with_budget(
            dir.path(),
            LocalHistoryReconcileBudget::new(8, Duration::from_secs(60)),
        )
        .expect("bounded reconcile");

        assert_eq!(report.scanned_lineages, 1);
        assert_eq!(report.mismatched_lineages, 1);
        assert_eq!(report.deferred_lineages, 1);
        assert_eq!(report.reconciled_lineages, 0);
        assert!(report.has_deferred_work());
        assert!(
            fs_metadata::exists(&mismatched_dir),
            "deferred stale lineage should remain available for the next pass"
        );
    }

    #[test]
    fn reconcile_lineages_reports_cleanup_failure_after_target_rewrite() {
        let dir = TempDir::new().expect("tempdir");
        let path = seed_file(&dir, "workspace/file.txt", "file\n");
        capture_snapshot_for_path(
            dir.path(),
            &path,
            "target body\n",
            LocalHistorySnapshotOrigin::Save,
            LocalHistoryCapturePolicy::PreserveDuplicate,
        )
        .expect("capture target");
        let identity = resolve_document_identity(&path).expect("identity");
        let duplicate_dir = local_history_dir(dir.path()).join("duplicate-lineage");
        seed_lineage_in_dir(&duplicate_dir, identity, "duplicate body\n");
        fail_next_obsolete_lineage_cleanup_for_path_for_test(&duplicate_dir);

        let report = reconcile_lineages_with_budget(
            dir.path(),
            LocalHistoryReconcileBudget::new(8, Duration::from_secs(60)),
        )
        .expect("cleanup failure should be reported, not fatal");

        assert_eq!(report.mismatched_lineages, 1);
        assert_eq!(report.cleanup_failures, 1);
        assert!(fs_metadata::exists(&duplicate_dir));
        assert!(
            report
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.summary().contains("repair-skipped")),
            "cleanup failure should stay diagnostic"
        );
    }

    #[test]
    fn reconcile_lineages_does_not_defer_when_scan_count_equals_budget() {
        let dir = TempDir::new().expect("tempdir");
        let first_orphan = local_history_dir(dir.path()).join("orphan-a");
        let second_orphan = local_history_dir(dir.path()).join("orphan-b");
        fixture::create_dir_all(&first_orphan);
        fixture::create_dir_all(&second_orphan);

        let report = reconcile_lineages_with_budget(
            dir.path(),
            LocalHistoryReconcileBudget::new(2, Duration::from_secs(60)),
        )
        .expect("exact-budget reconcile");

        assert_eq!(report.scanned_lineages, 2);
        assert_eq!(report.orphaned_lineages, 2);
        assert_eq!(report.reconciled_lineages, 2);
        assert_eq!(report.deferred_lineages, 0);
        assert!(!report.has_deferred_work());
        assert!(!fs_metadata::exists(&first_orphan));
        assert!(!fs_metadata::exists(&second_orphan));
    }

    #[test]
    fn move_path_tree_reports_cleanup_failure_after_target_write() {
        let dir = TempDir::new().expect("tempdir");
        let old_path = seed_file(&dir, "workspace/old.txt", "old\n");
        let new_path = seed_file(&dir, "workspace/new.txt", "new\n");
        let moved_meta = stored_meta(
            capture_snapshot_for_path(
                dir.path(),
                &old_path,
                "moved body\n",
                LocalHistorySnapshotOrigin::Save,
                LocalHistoryCapturePolicy::DeduplicateLatest,
            )
            .expect("capture source"),
        );
        capture_snapshot_for_path(
            dir.path(),
            &new_path,
            "target body\n",
            LocalHistorySnapshotOrigin::Save,
            LocalHistoryCapturePolicy::DeduplicateLatest,
        )
        .expect("capture target");
        let old_doc_dir = history_dir_for_path(dir.path(), &old_path);

        fail_next_obsolete_lineage_cleanup_for_path_for_test(&old_doc_dir);
        let result = move_path_tree(dir.path(), &old_path, &new_path);
        let error = result.expect_err("source cleanup should fail");

        assert!(
            error
                .to_string()
                .contains("failed to remove obsolete local-history lineage"),
            "unexpected error: {error}"
        );
        assert!(
            fs_metadata::exists(&old_doc_dir),
            "cleanup failure should leave source lineage for retry"
        );
        let snapshots = list_snapshots_for_path(dir.path(), &new_path).expect("list target");
        assert!(
            snapshots
                .iter()
                .any(|meta| meta.snapshot_id == moved_meta.snapshot_id),
            "target index should already contain the moved snapshot before cleanup"
        );
    }

    #[test]
    fn move_path_tree_parent_sync_failure_after_rename_fails_retryably_without_copy() {
        let dir = TempDir::new().expect("tempdir");
        let old_path = seed_file(&dir, "workspace/old.txt", "old\n");
        let new_path = seed_file(&dir, "workspace/new.txt", "new\n");
        let moved_meta = stored_meta(
            capture_snapshot_for_path(
                dir.path(),
                &old_path,
                "moved body\n",
                LocalHistorySnapshotOrigin::Save,
                LocalHistoryCapturePolicy::DeduplicateLatest,
            )
            .expect("capture source"),
        );
        capture_snapshot_for_path(
            dir.path(),
            &new_path,
            "target body\n",
            LocalHistorySnapshotOrigin::Save,
            LocalHistoryCapturePolicy::DeduplicateLatest,
        )
        .expect("capture target");
        let old_doc_dir = history_dir_for_path(dir.path(), &old_path);
        let new_doc_dir = history_dir_for_path(dir.path(), &new_path);
        let moved_source = snapshot_path(&old_doc_dir, &moved_meta.snapshot_id);
        let moved_target = snapshot_path(&new_doc_dir, &moved_meta.snapshot_id);

        // The target lineage already exists, so the merge path moves each
        // snapshot body; the first parent sync on this thread is that rename's.
        crate::filesystem::write::fail_next_parent_sync_for_test(std::io::ErrorKind::Other);
        let error = move_path_tree(dir.path(), &old_path, &new_path)
            .expect_err("an unconfirmed rename must fail the migration");

        let chain = format!("{error:#}");
        assert!(
            chain.contains("injected parent directory sync failure"),
            "the rename's own sync failure must propagate instead of a copy \
             fallback reading the already-moved source: {chain}"
        );
        assert!(
            !fs_metadata::exists(&moved_source) && fs_metadata::exists(&moved_target),
            "the rename took effect: source absent, target present"
        );
        assert!(
            fs_metadata::exists(&old_doc_dir),
            "the source lineage stays for retry"
        );

        let migrated = move_path_tree(dir.path(), &old_path, &new_path).expect("retry completes");

        assert_eq!(migrated, 1);
        assert!(!fs_metadata::exists(&old_doc_dir));
        let loaded = load_snapshot_for_path(dir.path(), &new_path, &moved_meta.snapshot_id)
            .expect("load moved snapshot")
            .expect("moved snapshot should survive the retry");
        assert_eq!(loaded.text, "moved body\n");
    }

    #[test]
    fn move_path_tree_cross_device_rename_uses_copy_fallback() {
        let dir = TempDir::new().expect("tempdir");
        let old_path = seed_file(&dir, "workspace/old.txt", "old\n");
        let new_path = seed_file(&dir, "workspace/new.txt", "new\n");
        let moved_meta = stored_meta(
            capture_snapshot_for_path(
                dir.path(),
                &old_path,
                "moved body\n",
                LocalHistorySnapshotOrigin::Save,
                LocalHistoryCapturePolicy::DeduplicateLatest,
            )
            .expect("capture source"),
        );
        capture_snapshot_for_path(
            dir.path(),
            &new_path,
            "target body\n",
            LocalHistorySnapshotOrigin::Save,
            LocalHistoryCapturePolicy::DeduplicateLatest,
        )
        .expect("capture target");
        let old_doc_dir = history_dir_for_path(dir.path(), &old_path);

        crate::filesystem::write::fail_next_rename_cross_device_for_test();
        let migrated = move_path_tree(dir.path(), &old_path, &new_path)
            .expect("a cross-device rename is answered by the durable copy");

        assert_eq!(migrated, 1);
        assert!(!fs_metadata::exists(&old_doc_dir));
        let loaded = load_snapshot_for_path(dir.path(), &new_path, &moved_meta.snapshot_id)
            .expect("load copied snapshot")
            .expect("copied snapshot should exist");
        assert_eq!(loaded.text, "moved body\n");
    }

    #[test]
    fn deduplicate_snapshot_ids_keeps_first_seen_metadata() {
        let first_digest = ContentSha256::from_bytes([1; 32]);
        let mut snapshots = vec![
            LocalHistorySnapshotMeta {
                snapshot_id: SnapshotId::new("history-a"),
                captured_at_millis: UnixMillis::new(30),
                origin: LocalHistorySnapshotOrigin::Save,
                byte_len: Bytes::from_bytes(3),
                content_sha256: first_digest,
            },
            LocalHistorySnapshotMeta {
                snapshot_id: SnapshotId::new("history-b"),
                captured_at_millis: UnixMillis::new(20),
                origin: LocalHistorySnapshotOrigin::Baseline,
                byte_len: Bytes::from_bytes(3),
                content_sha256: ContentSha256::from_bytes([2; 32]),
            },
            LocalHistorySnapshotMeta {
                snapshot_id: SnapshotId::new("history-a"),
                captured_at_millis: UnixMillis::new(10),
                origin: LocalHistorySnapshotOrigin::Periodic,
                byte_len: Bytes::from_bytes(3),
                content_sha256: ContentSha256::from_bytes([3; 32]),
            },
        ];

        retention_policy::deduplicate_snapshot_ids(&mut snapshots);

        assert_eq!(snapshots.len(), 2);
        assert_eq!(snapshots[0].snapshot_id, SnapshotId::new("history-a"));
        assert_eq!(snapshots[0].content_sha256, first_digest);
        assert_eq!(snapshots[1].snapshot_id, SnapshotId::new("history-b"));
    }

    #[test]
    fn remove_snapshot_files_deletes_present_files_and_ignores_missing() {
        let dir = TempDir::new().expect("tempdir");
        let present = LocalHistorySnapshotMeta {
            snapshot_id: SnapshotId::new("history-present"),
            captured_at_millis: UnixMillis::new(1),
            origin: LocalHistorySnapshotOrigin::Save,
            byte_len: Bytes::from_bytes(4),
            content_sha256: ContentSha256::from_bytes([4; 32]),
        };
        let missing = LocalHistorySnapshotMeta {
            snapshot_id: SnapshotId::new("history-missing"),
            captured_at_millis: UnixMillis::new(2),
            origin: LocalHistorySnapshotOrigin::Save,
            byte_len: Bytes::from_bytes(4),
            content_sha256: ContentSha256::from_bytes([5; 32]),
        };
        let present_path = snapshot_path(dir.path(), &present.snapshot_id);
        fixture::write_text(&present_path, "body");

        remove_snapshot_files(dir.path(), &[present, missing]);

        assert!(!fs_metadata::exists(&present_path));
    }

    #[test]
    fn local_history_lock_is_singleton() {
        assert!(std::ptr::eq(local_history_lock(), local_history_lock()));
    }

    /// `power-of-two-thresholds` D6: a lineage holding 48 snapshots keeps all of
    /// them after one more capture.
    #[test]
    fn upgrading_keeps_a_48_snapshot_lineage_after_one_more_capture() {
        let dir = TempDir::new().expect("tempdir");
        let path = seed_file(&dir, "workspace/lineage.txt", "seed\n");
        for index in 0..49 {
            capture_snapshot_for_path(
                dir.path(),
                &path,
                &format!("version {index}\n"),
                LocalHistorySnapshotOrigin::Save,
                LocalHistoryCapturePolicy::DeduplicateLatest,
            )
            .expect("capture");
        }
        let snapshots = list_snapshots_for_path(dir.path(), &path).expect("list snapshots");
        assert_eq!(snapshots.len(), 49);
    }

    /// A store holding 240 snapshots keeps every one after one more capture.
    #[test]
    fn upgrading_keeps_a_240_snapshot_store_after_one_more_capture() {
        let dir = TempDir::new().expect("tempdir");
        let mut paths = Vec::new();
        for file in 0..6 {
            let path = seed_file(&dir, &format!("workspace/store-{file}.txt"), "seed\n");
            let captures = if file < 5 { 48 } else { 1 };
            for index in 0..captures {
                capture_snapshot_for_path(
                    dir.path(),
                    &path,
                    &format!("file {file} version {index}\n"),
                    LocalHistorySnapshotOrigin::Save,
                    LocalHistoryCapturePolicy::DeduplicateLatest,
                )
                .expect("capture");
            }
            paths.push(path);
        }
        let total: usize = paths
            .iter()
            .map(|path| {
                list_snapshots_for_path(dir.path(), path)
                    .expect("list")
                    .len()
            })
            .sum();
        assert_eq!(total, 241);
    }

    /// A lineage at the per-document tier, with the longest snapshot ids the
    /// service writes, loads in full through the bounded index read.
    #[test]
    fn a_full_lineage_index_loads_in_full() {
        let dir = TempDir::new().expect("tempdir");
        let path = seed_file(&dir, "workspace/full.txt", "seed\n");
        for index in 0..PER_DOCUMENT_SNAPSHOT_CAP {
            capture_snapshot_for_path(
                dir.path(),
                &path,
                &format!("full {index}\n"),
                LocalHistorySnapshotOrigin::Periodic,
                LocalHistoryCapturePolicy::DeduplicateLatest,
            )
            .expect("capture");
        }
        assert_eq!(
            list_snapshots_for_path(dir.path(), &path)
                .expect("list")
                .len(),
            PER_DOCUMENT_SNAPSHOT_CAP
        );
        assert_eq!(PER_DOCUMENT_SNAPSHOT_CAP, 64);
        assert_eq!(GLOBAL_SNAPSHOT_CAP, 256);
    }

    #[test]
    fn the_unavailable_message_names_the_tier_in_iec_units() {
        assert_eq!(
            unavailable_message(),
            "Local history is unavailable for files above 64 MiB"
        );
    }

    #[test]
    fn move_path_tree_merge_repairs_corrupt_target_index_and_preserves_target_snapshots() {
        let dir = TempDir::new().expect("tempdir");
        let old_path = seed_file(&dir, "workspace/old.txt", "old\n");
        let new_path = seed_file(&dir, "workspace/new.txt", "new\n");

        let source_meta = stored_meta(
            capture_snapshot_for_path(
                dir.path(),
                &old_path,
                "source snapshot\n",
                LocalHistorySnapshotOrigin::Save,
                LocalHistoryCapturePolicy::DeduplicateLatest,
            )
            .expect("capture source"),
        );
        let target_meta = stored_meta(
            capture_snapshot_for_path(
                dir.path(),
                &new_path,
                "target snapshot\n",
                LocalHistorySnapshotOrigin::Save,
                LocalHistoryCapturePolicy::DeduplicateLatest,
            )
            .expect("capture target"),
        );

        let target_dir = history_dir_for_path(dir.path(), &new_path);
        fixture::write_text(
            &target_dir.join(lineage_index_file_name()),
            "not valid json",
        );
        fixture::rename(&old_path, &new_path);

        let moved = move_path_tree(dir.path(), &old_path, &new_path).expect("merge move");
        assert_eq!(moved, 1);

        let listed_ids: Vec<SnapshotId> = list_snapshots_for_path(dir.path(), &new_path)
            .expect("list merged target")
            .into_iter()
            .map(|m| m.snapshot_id)
            .collect();
        assert!(
            listed_ids.contains(&target_meta.snapshot_id),
            "repaired target snapshot must survive target-merge"
        );
        assert!(
            listed_ids.contains(&source_meta.snapshot_id),
            "migrated source snapshot must appear after target-merge"
        );
    }

    #[test]
    fn move_path_tree_merge_preserves_preserved_in_place_target_index_without_moving_source() {
        let dir = TempDir::new().expect("tempdir");
        let old_path = seed_file(&dir, "workspace/old.txt", "old\n");
        let new_path = seed_file(&dir, "workspace/new.txt", "new\n");

        let source_meta = stored_meta(
            capture_snapshot_for_path(
                dir.path(),
                &old_path,
                "source snapshot\n",
                LocalHistorySnapshotOrigin::Save,
                LocalHistoryCapturePolicy::DeduplicateLatest,
            )
            .expect("capture source"),
        );
        let _target_meta = stored_meta(
            capture_snapshot_for_path(
                dir.path(),
                &new_path,
                "target snapshot\n",
                LocalHistorySnapshotOrigin::Save,
                LocalHistoryCapturePolicy::DeduplicateLatest,
            )
            .expect("capture target"),
        );

        let source_dir = history_dir_for_path(dir.path(), &old_path);
        let source_body = snapshot_path(&source_dir, &source_meta.snapshot_id);
        let target_index =
            history_dir_for_path(dir.path(), &new_path).join(lineage_index_file_name());
        fixture::remove_file(&target_index);
        fixture::create_dir_all(&target_index);
        fixture::write_text(&target_index.join("marker.txt"), "keep-in-place");

        let err = move_path_tree(dir.path(), &old_path, &new_path)
            .expect_err("PreservedDefault target index must fail closed before merge");
        assert!(
            matches!(err, LocalHistoryError::Inspect { .. }),
            "expected Inspect error for PreservedDefault target index, got {err:?}"
        );
        assert!(
            fs_metadata::path_status(&target_index)
                .is_ok_and(crate::filesystem::PathStatus::is_directory),
            "preserved-in-place target index directory must remain untouched"
        );
        assert!(
            fs_metadata::exists(&source_body),
            "source snapshot body must remain in source lineage when merge fails closed"
        );
    }
}
