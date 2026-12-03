// SPDX-License-Identifier: GPL-3.0-or-later

//! Draft persistence, startup recovery, and conservative orphan cleanup.
//!
//! Filesystem-facing operations perform blocking I/O and must run through
//! `spawn_blocking_then`. Cleanup evidence types and merge helpers are GTK-free;
//! inspection reads persisted state but mutates nothing. Draft bodies are plain
//! UTF-8 files beside a JSON manifest under `$XDG_DATA_HOME/lushtext/drafts/`.

use crate::persistence::app_data_layout::{AppDataLayout, AppDataLocation};
use crate::persistence::json_format::KIND_DRAFT_MANIFEST;
use crate::persistence::recovery_metadata::{
    RecoveryDiagnostic, RecoveryLoad, RecoveryLoadConfig, RecoveryLoadOutcome,
    RecoveryMetadataClass, RecoveryMetadataError, RecoveryRepair, RecoveryRepairContext,
    load_enveloped_json_or_default, load_enveloped_json_with_repair, save_enveloped_json_path,
};
use crate::{
    filesystem::{
        DirectoryScanPolicy, FileKind, MutationOutcome, PathStatus, WriteLabel,
        metadata as fs_metadata, mutate as fs_mutate, read as fs_read, tree as fs_tree,
        write as fs_write,
    },
    persistence::local_history_service,
    persistence::session_service,
};
use lushtext_model::document::document_scale::DocumentScale;
use lushtext_model::persistence::draft::{
    BackingFreshness, BackingFreshnessVerdict, DraftCleanupContinuation, DraftEntry, DraftManifest,
    DraftManifestAuthority, DraftManifestCompleteness, FileDraftRestoreResolution,
    FileDraftRestoreSkip, PreloadedDraftRestore, PreloadedDraftSkip, StaleDraftPreservation,
};
use lushtext_model::persistence::local_history::LocalHistorySnapshotOrigin;
use lushtext_model::persistence::session::SessionData;
use lushtext_model::persistence::sidecar_identity::stable_path_hash;
use lushtext_model::values::{Bytes, DraftId, UnixMillis, UnixSecs};
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::{
    Mutex, OnceLock,
    atomic::{AtomicBool, Ordering},
};

/// The envelope-backed manifest's file name beside the draft bodies
/// (`AppDataLocation::DraftManifest`).
fn manifest_file_name() -> &'static str {
    AppDataLocation::DraftManifest.file_name()
}
/// Largest UTF-8 draft body that LushText can automatically write and restore.
///
/// Sixty-four MiB keeps one recovery body bounded on ordinary desktop systems.
/// Capture and read paths must share this policy so the app never promises a
/// draft that startup would later refuse to restore.
///
/// Kind: presentation cap; a power of two, never rounded down (`power-of-two-thresholds` D12).
pub const MAX_AUTOMATIC_DRAFT_BYTES: u64 = 64 * 1024 * 1024;
/// Total draft-body bytes admitted eagerly during one startup restore.
///
/// This separate sixty-four MiB budget protects startup peak memory. Drafts
/// skipped only by this aggregate cap remain eligible for serialized lazy reads.
///
/// Kind: cap; a power of two, rounded down.
pub const MAX_EAGER_DRAFT_PRELOAD_BYTES: u64 = 64 * 1024 * 1024;
/// Maximum directory entries inspected while rebuilding a missing or corrupt manifest.
///
/// This is an aggregate inventory cap, not a page size. Hitting it preserves
/// every body and leaves the manifest untrusted instead of publishing a subset.
///
/// Kind: cap; a power of two, rounded down.
pub const MAX_MANIFEST_REPAIR_DRAFT_SCAN: usize = 2048;
/// Maximum entries retained by one manifest-repair directory page.
///
/// Kind: cap; a power of two, rounded down.
pub const MAX_MANIFEST_REPAIR_PAGE_ENTRIES: usize = 256;
/// Maximum estimated metadata retained by one complete repaired manifest.
///
/// Kind: cap; a power of two, rounded down.
pub const MAX_MANIFEST_REPAIR_METADATA_BYTES: usize = 512 * 1024;
/// Maximum aggregate diagnostics emitted by one manifest-repair attempt.
///
/// Kind: presentation cap; a power of two, never rounded down (`power-of-two-thresholds` D12).
pub const MAX_MANIFEST_REPAIR_DIAGNOSTICS: usize = 4;
/// Conservative fixed ownership charged for each reconstructed manifest entry.
///
/// Kind: coverage window (a conservative per-entry charge that must not
/// under-count); 96 rounded up to a power of two (`power-of-two-thresholds`
/// D5).
const MANIFEST_REPAIR_ENTRY_OVERHEAD_BYTES: usize = 128;
/// The manifest itself shares the drafts directory but is not a draft-body entry.
///
/// Kind: coverage window; a power of two, rounded up.
const MANIFEST_REPAIR_AUXILIARY_ENTRY_ALLOWANCE: usize = 1;
/// Maximum draft files inspected while cleaning orphan draft bodies after restore.
///
/// Matches the 2,048-entry repair bound so deferred cleanup uses the same
/// bounded metadata and allocation budget.
///
/// Kind: cap; a power of two, rounded down.
pub const MAX_ORPHAN_CLEANUP_DRAFT_SCAN: usize = 2048;

mod cleanup_types;
mod draft_error;
#[cfg(any(test, feature = "test-utils"))]
pub mod fixture;
pub(crate) mod freshness;
pub mod journal_core;
#[cfg(any(kani, test, feature = "test-utils", feature = "formal-models"))]
pub mod journal_model;
#[cfg(kani)]
mod kani_proofs;
mod path_migration;
pub mod set_aside;
pub mod set_aside_retention;
#[cfg(test)]
use cleanup_types::saturating_confirmed_cleanup_count;
pub use cleanup_types::*;
pub use draft_error::{
    DraftBodyWriteError, DraftDeleteError, DraftSetAsideError, PreserveStaleDraftError,
};
pub use freshness::capture_backing_freshness;
pub use path_migration::{DraftPathMigrationError, move_path_tree};

/// Deterministic cleanup failure selected by test builds.
///
/// This seam is gated behind Rust's test configuration and the explicit
/// property/integration test features so production callers cannot bypass real
/// filesystem behavior while every test surface can exercise deterministic
/// failures independently of process privileges.
#[cfg(any(test, feature = "property-tests", feature = "test-utils"))]
#[derive(Clone, Copy, Debug)]
pub enum DraftOrphanCleanupFault {
    /// Fail an orphan-body deletion after its identity is revalidated.
    Delete,
    /// Fail the durable manifest commit after removals are selected.
    Manifest,
}

#[derive(Clone, Copy, Debug, Default)]
struct DraftOrphanCleanupFaults {
    fail_delete: bool,
    fail_manifest: bool,
}

/// Draft, session, and diagnostics loaded for startup restore.
#[derive(Debug)]
pub struct RestoreState {
    /// Manifest snapshot used by the window after startup.
    pub manifest: DraftManifest,
    /// Session snapshot used to recreate tabs.
    pub session: SessionData,
    /// Draft bodies or skip markers preloaded for restored tabs.
    pub preloaded_drafts: HashMap<DraftId, PreloadedDraftRestore>,
    /// Recovery diagnostics that should be logged or surfaced after restore.
    pub diagnostics: Vec<RecoveryDiagnostic>,
    /// Completeness and durable replacement authority for the manifest snapshot.
    pub manifest_authority: DraftManifestAuthority,
    /// Direct bounded-inventory evidence from startup repair, if it was needed.
    pub manifest_repair_metrics: DraftManifestRepairMetrics,
}

/// Direct cardinality and ownership evidence for one bounded manifest repair.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DraftManifestRepairMetrics {
    /// Directory pages admitted by the repair workflow.
    pub pages_scanned: usize,
    /// Raw directory entries visited during the single bounded traversal.
    pub raw_entries_visited: usize,
    /// Directory entries classified before terminal or bounded stop.
    pub entries_scanned: usize,
    /// Recognized draft bodies observed across accepted pages.
    pub draft_bodies_seen: usize,
    /// Entries retained in the reconstructed manifest.
    pub manifest_entries_retained: usize,
    /// Conservative metadata bytes retained by reconstructed entries.
    pub retained_metadata_bytes: Bytes,
    /// Aggregate diagnostics emitted for the repair attempt.
    pub diagnostics_emitted: usize,
    /// Whether traversal reached a stable terminal inventory.
    pub reached_terminal_inventory: bool,
    /// File-backed entries reconstructed from a session tab whose path hashes
    /// to an unregistered body's id.
    pub session_attributed_entries: usize,
    /// Unattributable bodies moved, never deleted, into the set-aside area.
    pub bodies_set_aside: usize,
}

/// Successful manifest commit returned only after trusted reconciliation.
#[derive(Debug)]
pub struct DraftManifestCommit {
    /// Complete manifest snapshot durably written by the command.
    pub manifest: DraftManifest,
    /// Authority established by the successful durable commit.
    pub authority: DraftManifestAuthority,
}

/// Retryable manifest-command failure with the strongest authority still proven.
#[derive(Debug, thiserror::Error)]
#[error("{detail}")]
pub struct DraftManifestUpdateError {
    authority: DraftManifestAuthority,
    detail: String,
}

impl DraftManifestUpdateError {
    /// Manifest authority callers must retain after this failed command.
    #[must_use]
    pub const fn authority(&self) -> DraftManifestAuthority {
        self.authority
    }
}

#[derive(Debug)]
struct DraftManifestInventory {
    manifest: DraftManifest,
    completeness: DraftManifestCompleteness,
    metrics: DraftManifestRepairMetrics,
    ambiguous_bodies: usize,
    detail: Option<String>,
}

#[derive(Debug)]
struct DraftManifestLoad {
    load: RecoveryLoad<DraftManifest>,
    authority: DraftManifestAuthority,
    repair_metrics: DraftManifestRepairMetrics,
}

/// Typed failures from reading one draft body.
#[derive(Debug, thiserror::Error)]
pub enum DraftReadError {
    /// The draft exists but is above the startup/preload restore budget.
    #[error(
        "draft {} is too large to restore automatically ({size}, limit {max})",
        path.display()
    )]
    Oversized {
        path: PathBuf,
        size: Bytes,
        max: Bytes,
    },
    /// The draft exists but cannot be read or decoded as UTF-8.
    #[error("failed to read draft {}: {detail}", path.display())]
    Read { path: PathBuf, detail: String },
}

/// Admission result under the per-draft and aggregate startup byte budgets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DraftPreloadDecision {
    /// Read now and charge the body's size to the eager budget.
    Read,
    /// Preserve on disk because the body exceeds automatic recovery policy.
    SkipOversized,
    /// Defer because only the aggregate eager budget is exhausted.
    SkipBudget,
}

fn manifest_write_lock() -> &'static Mutex<()> {
    // Process-local mutex serializes manifest read-modify-write sequences;
    // `OnceLock` creates it lazily without global constructor order.
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

/// Returns the drafts directory, which groups the manifest and bodies in one
/// app-owned directory for bounded cleanup scans: `{data_dir}/drafts/`.
#[must_use]
pub fn drafts_dir(data_dir: &Path) -> PathBuf {
    AppDataLayout::new(data_dir).path(AppDataLocation::DraftsDir)
}

fn manifest_path(data_dir: &Path) -> PathBuf {
    AppDataLayout::new(data_dir).path(AppDataLocation::DraftManifest)
}

pub use set_aside::{SetAsideDraft, SetAsideDraftListing, SetAsideOrigin};

/// Returns the drafts set-aside area: `{data_dir}/drafts/set-aside/`.
///
/// See [`set_aside`], which owns every byte in it.
#[must_use]
pub fn set_aside_dir(data_dir: &Path) -> PathBuf {
    set_aside::dir(data_dir)
}

/// List the newest preserved set-aside bodies, newest first, resolving each
/// one's original path from the manifest or the session when either still
/// names it, with the whole area's totals.
///
/// **Threading:** blocking I/O; call off GTK.
///
/// # Errors
///
/// Returns an error when the set-aside area exists but cannot be read.
pub fn list_set_aside_drafts(data_dir: &Path) -> Result<SetAsideDraftListing, DraftSetAsideError> {
    let listing = set_aside::list(data_dir)?;
    let mut result = SetAsideDraftListing {
        drafts: Vec::with_capacity(listing.rows.len()),
        totals: listing.totals,
    };
    if listing.rows.is_empty() {
        return Ok(result);
    }
    let manifest = load_manifest_recovering(data_dir).value;
    let session = session_service::load_recovering(data_dir).value;
    let session_paths = session_file_paths_by_draft_id(&session);
    result.drafts = listing
        .rows
        .into_iter()
        .map(|body| {
            let origin = if is_untitled_draft_id(&body.draft_id) {
                SetAsideOrigin::Untitled
            } else if let Some(path) = manifest
                .find_by_id(&body.draft_id)
                .and_then(|entry| entry.original_path().map(Path::to_path_buf))
                .or_else(|| {
                    session_paths
                        .get(&body.draft_id)
                        .map(|path| (*path).clone())
                })
            {
                SetAsideOrigin::File(path)
            } else {
                SetAsideOrigin::UnknownFile
            };
            SetAsideDraft { body, origin }
        })
        .collect();
    Ok(result)
}

/// Generate a stable draft ID from an absolute file path.
///
/// Draft IDs are persisted and may be derived again during session restore, so
/// v1 uses the same lossless SHA-256 helper (`stable_path_hash`) as sidecar
/// identities instead of Rust's implementation-defined `DefaultHasher`.
#[must_use]
pub fn draft_id_for_path(path: &Path) -> DraftId {
    DraftId::new(stable_path_hash(path))
}

/// Generate a unique draft ID for an untitled tab using a monotonic
/// counter value. Each untitled tab gets a different ID.
#[must_use]
pub fn draft_id_for_untitled(counter: u64) -> DraftId {
    DraftId::new(format!("untitled-{counter:016x}"))
}

/// Generate a collision-resistant draft ID for a newly created untitled tab.
///
/// Unlike the legacy counter-shaped helper, this remains safe before startup
/// session descriptors have arrived and revealed IDs from an earlier process.
#[must_use]
pub fn new_untitled_draft_id() -> DraftId {
    DraftId::new(
        lushtext_model::persistence::sidecar_identity::next_record_id(UNTITLED_DRAFT_ID_KIND),
    )
}

/// The record kind [`new_untitled_draft_id`] mints; its ids start `untitled-`.
const UNTITLED_DRAFT_ID_KIND: &str = "untitled";

/// Whether `draft_id` names an untitled draft rather than a path-backed one.
#[must_use]
pub fn is_untitled_draft_id(draft_id: &DraftId) -> bool {
    draft_id.is_untitled()
}

/// Load the draft manifest, returning recovered/default state when metadata is
/// missing, unreadable, or malformed.
///
/// **Threading:** blocking I/O, call from background thread.
///
/// This compatibility wrapper does not propagate recovery diagnostics. Use
/// [`load_manifest_recovering`] when the caller must surface preserved evidence.
///
/// # Errors
///
/// The current recovery-aware implementation does not return `Err`; the
/// `Result` shape is retained for compatibility with existing callers.
pub fn load_manifest(data_dir: &Path) -> Result<DraftManifest, RecoveryMetadataError> {
    Ok(load_manifest_recovering(data_dir).value)
}

/// Load the draft manifest through the public v1 envelope contract.
#[must_use]
pub fn load_manifest_recovering(data_dir: &Path) -> RecoveryLoad<DraftManifest> {
    let path = manifest_path(data_dir);
    load_enveloped_json_or_default(
        &RecoveryLoadConfig::new(data_dir, &path, RecoveryMetadataClass::DraftManifest),
        KIND_DRAFT_MANIFEST,
    )
}

/// Save the draft manifest atomically (temp file + rename).
///
/// **Threading:** blocking I/O, call from background thread.
///
/// # Errors
///
/// Returns an error if the manifest cannot be serialized or written.
///
/// # Panics
///
/// Panics if the process-wide manifest write lock is poisoned by an earlier
/// panic while the lock was held.
pub fn save_manifest(
    data_dir: &Path,
    manifest: &DraftManifest,
) -> Result<(), RecoveryMetadataError> {
    let _guard = manifest_write_lock()
        .lock()
        .expect("draft manifest write lock poisoned");
    save_manifest_locked(data_dir, manifest)
}

/// Persist while the caller holds the process-wide manifest write lock.
fn save_manifest_locked(
    data_dir: &Path,
    manifest: &DraftManifest,
) -> Result<(), RecoveryMetadataError> {
    let path = manifest_path(data_dir);
    let config = RecoveryLoadConfig::new(data_dir, &path, RecoveryMetadataClass::DraftManifest);
    let diagnostics = save_enveloped_json_path(&config, KIND_DRAFT_MANIFEST, manifest)?;
    for diagnostic in diagnostics {
        tracing::warn!("{}", diagnostic.summary());
    }
    Ok(())
}

/// Reconcile, mutate, and save the draft manifest under one trusted command.
///
/// `known_authority` is the caller's latest window-owned state. It is never
/// trusted by itself: the service revalidates persisted state and, when needed,
/// completes a fresh bounded inventory while holding the write lock.
///
/// # Errors
///
/// Returns an error if the manifest cannot be read or the updated manifest
/// cannot be written back to disk.
///
/// # Panics
///
/// Panics if the process-wide manifest write lock is poisoned by an earlier
/// panic while the lock was held.
pub fn update_manifest<F>(
    data_dir: &Path,
    session: &SessionData,
    known_authority: DraftManifestAuthority,
    update: F,
) -> std::result::Result<DraftManifestCommit, DraftManifestUpdateError>
where
    F: FnOnce(&mut DraftManifest),
{
    update_manifest_with_explicit_removals(
        data_dir,
        session,
        known_authority,
        &HashSet::new(),
        update,
    )
}

/// Proof that a draft id may receive a body write.
///
/// [`write_draft`] takes one, which is what makes "a body without a manifest
/// entry that explains it" unrepresentable in production builds: the token is only
/// minted by a write-ahead registration that committed ([`register_draft_entries`])
/// or by [`RegisteredDraft::without_registration`] when the journal core says no
/// registration is needed (an untitled id, or a file-backed id the caller's
/// trusted manifest already describes). It is deliberately neither `Clone` nor
/// constructible from a bare id. Test and benchmark fixtures that need an
/// unregistered body use `fixture::write_body`, which, like the generic
/// `services::filesystem::fixture` writers, exists only in `cfg(test)` and
/// `test-utils` builds; `scripts/check-filesystem-boundary.sh` keeps both
/// modules gated and `test-utils` out of every shipping build.
#[derive(Debug, PartialEq, Eq)]
pub struct RegisteredDraft {
    draft_id: DraftId,
}

impl RegisteredDraft {
    /// The token for a draft id that needs no registration, per
    /// [`journal_core::registration_required`]; `None` when it does.
    #[must_use]
    pub fn without_registration(
        draft_id: &DraftId,
        facts: journal_core::RegistrationFacts,
    ) -> Option<Self> {
        (!journal_core::registration_required(facts)).then(|| Self {
            draft_id: draft_id.clone(),
        })
    }

    /// The draft id this token authorizes.
    #[must_use]
    pub fn draft_id(&self) -> &DraftId {
        &self.draft_id
    }
}

/// How [`register_draft_entries`] durably registered new draft ids.
#[derive(Debug)]
pub enum DraftRegistration {
    /// A complete reconciliation committed; the manifest is trusted.
    Committed {
        /// The trusted commit.
        commit: DraftManifestCommit,
        /// One body-write token per registered entry.
        registered: Vec<RegisteredDraft>,
    },
    /// Reconciliation could not prove completeness, so the entries were added
    /// to the persisted manifest without granting authority.
    ///
    /// Adding entries never drops anything the persisted manifest recorded,
    /// so it is safe while the journal is untrusted; it keeps new unsaved
    /// work protected instead of refusing every first body write.
    Additive {
        /// Authority callers must retain: still untrusted.
        authority: DraftManifestAuthority,
        /// One body-write token per registered entry.
        registered: Vec<RegisteredDraft>,
    },
}

impl DraftRegistration {
    /// Take the body-write tokens this registration minted.
    #[must_use]
    pub fn take_registered(&mut self) -> Vec<RegisteredDraft> {
        match self {
            Self::Committed { registered, .. } | Self::Additive { registered, .. } => {
                std::mem::take(registered)
            }
        }
    }
}

/// Durably register draft ids before their first body write.
///
/// Only entries whose id the persisted manifest lacks are inserted; an
/// existing entry already describes its body. A trusted reconciliation is
/// attempted first; when the inventory is not complete the entries are added
/// to the persisted manifest as-is, provided its recovery evidence permits
/// replacement (`journal_core::untrusted_commit_disposition`). Both run as one
/// insert-only command of the manifest writer under one hold of its lock.
///
/// **Threading:** blocking I/O, call from a background thread.
///
/// # Errors
///
/// Returns the reconciliation error when the additive write is not permitted
/// or fails too; the caller must then not write those bodies.
///
/// # Panics
///
/// Panics if the process-wide manifest write lock is poisoned.
pub fn register_draft_entries(
    data_dir: &Path,
    session: &SessionData,
    known_authority: DraftManifestAuthority,
    entries: &[DraftEntry],
) -> std::result::Result<DraftRegistration, DraftManifestUpdateError> {
    // A persisted entry for the same id but another backing mtime describes an
    // older, possibly stale body that the body write about to follow would
    // overwrite. The journal core's ownership check says so; keep a copy
    // first, since refusing is safer than overwriting.
    let current = load_manifest_recovering(data_dir);
    if !current.replacement_allowed() {
        return Err(DraftManifestUpdateError {
            authority: DraftManifestAuthority::default(),
            detail: format!(
                "draft manifest recovery evidence forbids registration ({:?}, prior authority {:?})",
                current.outcome, known_authority,
            ),
        });
    }
    let persisted = current.value;
    for entry in entries {
        let Some(existing) = persisted.find_by_id(&entry.draft_id) else {
            continue;
        };
        let owner = journal_core::ownership(journal_core::BodyFacts {
            body_present: fs_metadata::exists(&draft_body_path(data_dir, &entry.draft_id)),
            entry: if existing.backing_freshness() == entry.backing_freshness() {
                journal_core::EntryState::Current
            } else {
                journal_core::EntryState::Superseded
            },
            restore_pending: false,
            backing_stale: false,
        });
        if journal_core::body_write_decision(owner, false)
            == journal_core::BodyWriteDecision::PreserveThenWrite
            && let Err(error) =
                set_aside::keep_copy(data_dir, &entry.draft_id, existing.saved_at_secs)
        {
            return Err(DraftManifestUpdateError {
                authority: known_authority,
                detail: format!(
                    "could not keep the earlier draft {} before it is overwritten: {error}",
                    entry.draft_id
                ),
            });
        }
    }
    let registered = || {
        entries
            .iter()
            .map(|entry| RegisteredDraft {
                draft_id: entry.draft_id.clone(),
            })
            .collect()
    };
    match run_manifest_command(
        data_dir,
        session,
        known_authority,
        &HashSet::new(),
        ManifestCommandKind::InsertOnly,
        |manifest| {
            for entry in entries {
                manifest.insert_if_absent(entry.clone());
            }
        },
    )? {
        ManifestCommandOutcome::Committed(commit) => Ok(DraftRegistration::Committed {
            commit,
            registered: registered(),
        }),
        ManifestCommandOutcome::Additive { authority } => Ok(DraftRegistration::Additive {
            authority,
            registered: registered(),
        }),
    }
}

/// Remove one manifest entry while preserving its deletion intent across retries.
///
/// A prior attempt may already have committed the manifest removal before its
/// body deletion failed. Passing the ID as an explicit removal prevents bounded
/// reconciliation from reconstructing an untitled orphan or classifying a
/// file-backed orphan as ambiguous on the retry.
///
/// # Errors
///
/// Returns an error if trusted reconciliation or the durable manifest write fails.
pub fn remove_manifest_entry(
    data_dir: &Path,
    session: &SessionData,
    known_authority: DraftManifestAuthority,
    draft_id: &DraftId,
) -> std::result::Result<DraftManifestCommit, DraftManifestUpdateError> {
    let explicitly_removed_ids = HashSet::from([draft_id.clone()]);
    update_manifest_with_explicit_removals(
        data_dir,
        session,
        known_authority,
        &explicitly_removed_ids,
        |manifest| {
            manifest.remove_by_id(draft_id);
        },
    )
}

fn update_manifest_with_explicit_removals<F>(
    data_dir: &Path,
    session: &SessionData,
    known_authority: DraftManifestAuthority,
    requested_removals: &HashSet<DraftId>,
    update: F,
) -> std::result::Result<DraftManifestCommit, DraftManifestUpdateError>
where
    F: FnOnce(&mut DraftManifest),
{
    match run_manifest_command(
        data_dir,
        session,
        known_authority,
        requested_removals,
        ManifestCommandKind::Reconciling,
        update,
    )? {
        ManifestCommandOutcome::Committed(commit) => Ok(commit),
        ManifestCommandOutcome::Additive { authority } => Err(DraftManifestUpdateError {
            authority,
            detail: "a reconciling manifest command never commits additively".to_string(),
        }),
    }
}

/// Whether a manifest command may fall back to an additive commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ManifestCommandKind {
    /// Any mutation: only a complete reconciliation may commit it.
    Reconciling,
    /// A write-ahead registration that only inserts absent entries.
    InsertOnly,
}

/// What one serialized manifest command durably committed.
enum ManifestCommandOutcome {
    /// A complete reconciliation was written: the manifest is trusted.
    Committed(DraftManifestCommit),
    /// Only the inserted entries were added, without granting authority.
    Additive { authority: DraftManifestAuthority },
}

/// The one serialized read-reconcile-write command every manifest mutation
/// runs through, under one hold of the process-wide write lock.
fn run_manifest_command<F>(
    data_dir: &Path,
    session: &SessionData,
    known_authority: DraftManifestAuthority,
    requested_removals: &HashSet<DraftId>,
    kind: ManifestCommandKind,
    update: F,
) -> std::result::Result<ManifestCommandOutcome, DraftManifestUpdateError>
where
    F: FnOnce(&mut DraftManifest),
{
    let cancel = AtomicBool::new(false);
    let _guard = manifest_write_lock()
        .lock()
        .expect("draft manifest write lock poisoned");
    let current = load_manifest_recovering(data_dir);
    if !current.replacement_allowed() {
        return Err(DraftManifestUpdateError {
            authority: DraftManifestAuthority::default(),
            detail: format!(
                "draft manifest recovery evidence forbids replacement ({:?}, prior authority {:?})",
                current.outcome, known_authority,
            ),
        });
    }
    let mut manifest = current.value;
    if manifest
        .cleanup_continuation
        .as_ref()
        .is_some_and(|continuation| !continuation.is_trusted())
    {
        manifest.cleanup_continuation = None;
    }
    let original_ids: HashSet<DraftId> = manifest
        .drafts
        .iter()
        .map(|entry| entry.draft_id.clone())
        .collect();
    update(&mut manifest);
    if kind == ManifestCommandKind::InsertOnly {
        for entry in &manifest.drafts {
            if original_ids.contains(&entry.draft_id) || is_untitled_draft_id(&entry.draft_id) {
                continue;
            }
            let body_path = draft_body_path(data_dir, &entry.draft_id);
            let exists = match fs_metadata::path_status(&body_path) {
                Ok(status) => status.is_present(),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
                Err(error) => {
                    return Err(DraftManifestUpdateError {
                        authority: DraftManifestAuthority::default(),
                        detail: format!(
                            "could not inspect existing draft {} before registering it: {error}",
                            entry.draft_id
                        ),
                    });
                }
            };
            if exists
                && let Err(error) = set_aside::move_in(data_dir, &entry.draft_id, UnixSecs::now())
            {
                return Err(DraftManifestUpdateError {
                    authority: DraftManifestAuthority::default(),
                    detail: format!(
                        "could not set aside pre-existing unattributable draft {} before registration: {error}",
                        entry.draft_id
                    ),
                });
            }
        }
    }
    // The persisted manifest plus exactly this command's inserts, kept for the
    // additive fallback: it forgets nothing the persisted manifest recorded.
    let additive_candidate = (kind == ManifestCommandKind::InsertOnly).then(|| manifest.clone());
    let retained_ids: HashSet<&DraftId> = manifest
        .drafts
        .iter()
        .map(|entry| &entry.draft_id)
        .collect();
    let mut explicitly_removed_ids: HashSet<DraftId> = original_ids
        .into_iter()
        .filter(|draft_id| !retained_ids.contains(draft_id))
        .collect();
    explicitly_removed_ids.extend(requested_removals.iter().cloned());
    let inventory = recoverable_draft_inventory_with_candidate(
        data_dir,
        session,
        &cancel,
        DraftManifestRepairPolicy::DEFAULT,
        manifest,
        &explicitly_removed_ids,
    );
    let failure = if inventory.completeness == DraftManifestCompleteness::Complete {
        let manifest = inventory.manifest;
        match save_manifest_locked(data_dir, &manifest) {
            Ok(()) => {
                return Ok(ManifestCommandOutcome::Committed(DraftManifestCommit {
                    manifest,
                    authority: journal_core::commit_authority(
                        DraftManifestCompleteness::Complete,
                        true,
                    ),
                }));
            }
            Err(error) => {
                return Err(DraftManifestUpdateError {
                    authority: journal_core::commit_authority(
                        DraftManifestCompleteness::Complete,
                        false,
                    ),
                    detail: format!(
                        "failed to persist completely reconciled draft manifest: {error}"
                    ),
                });
            }
        }
    } else {
        DraftManifestUpdateError {
            authority: journal_core::commit_authority(inventory.completeness, false),
            detail: format!(
                "draft manifest remains untrusted after reconciliation ({:?}, prior authority {:?}): {}",
                inventory.completeness,
                known_authority,
                inventory
                    .detail
                    .as_deref()
                    .unwrap_or("inventory was incomplete"),
            ),
        }
    };
    // Replacement was allowed above, under this same lock hold.
    let commit_mode = if additive_candidate.is_some() {
        journal_core::CommitWriteMode::InsertOnly
    } else {
        journal_core::CommitWriteMode::Reconcile
    };
    match (
        journal_core::untrusted_commit_disposition(
            commit_mode,
            journal_core::ExistingBodyReplacement::Allowed,
        ),
        additive_candidate,
    ) {
        (journal_core::UntrustedCommitDisposition::Additive, Some(candidate)) => {
            match save_manifest_locked(data_dir, &candidate) {
                Ok(()) => Ok(ManifestCommandOutcome::Additive {
                    authority: failure.authority(),
                }),
                Err(save_error) => Err(DraftManifestUpdateError {
                    authority: failure.authority(),
                    detail: format!("{failure}; additive registration also failed: {save_error}"),
                }),
            }
        }
        _ => Err(failure),
    }
}

/// Load the manifest, session, and any draft content needed for startup restore.
///
/// This intentionally preserves file-backed session tabs even when their paths
/// are temporarily unavailable, so startup does not turn a transient mount
/// outage into permanent session loss on the next save.
#[must_use]
pub fn load_restore_state(data_dir: &Path) -> RestoreState {
    let cancel = AtomicBool::new(false);
    load_restore_state_with_eager_limit_and_cancel(
        data_dir,
        Bytes::from_bytes(MAX_EAGER_DRAFT_PRELOAD_BYTES),
        &cancel,
    )
}

/// Load startup recovery state with cooperative cancellation owned by the window.
#[must_use]
pub fn load_restore_state_cancellable(data_dir: &Path, cancel: &AtomicBool) -> RestoreState {
    load_restore_state_with_eager_limit_and_cancel(
        data_dir,
        Bytes::from_bytes(MAX_EAGER_DRAFT_PRELOAD_BYTES),
        cancel,
    )
}

/// Build startup state while charging bodies against a caller-supplied eager budget.
#[cfg(test)]
fn load_restore_state_with_eager_limit(data_dir: &Path, eager_limit: Bytes) -> RestoreState {
    let cancel = AtomicBool::new(false);
    load_restore_state_with_eager_limit_and_cancel(data_dir, eager_limit, &cancel)
}

fn load_restore_state_with_eager_limit_and_cancel(
    data_dir: &Path,
    eager_limit: Bytes,
    cancel: &AtomicBool,
) -> RestoreState {
    let session_load = session_service::load_recovering(data_dir);
    let session = session_load.value;
    let mut diagnostics = session_load.diagnostics;

    let manifest_load = load_manifest_for_restore(data_dir, &session, cancel);
    let mut manifest = manifest_load.load.value;
    let mut manifest_authority = manifest_load.authority;
    let manifest_repair_metrics = manifest_load.repair_metrics;
    diagnostics.extend(manifest_load.load.diagnostics);

    let mut preloaded = HashMap::new();
    let mut stale_entries: Vec<DraftEntry> = Vec::new();
    let mut preloaded_bytes = Bytes::ZERO;
    for tab in &session.tabs {
        if cancel.load(Ordering::Acquire) {
            break;
        }
        let draft_id = match &tab.path {
            Some(path) => draft_id_for_path(path),
            None => match &tab.draft_id {
                Some(id) => id.clone(),
                None => continue,
            },
        };
        let Some(entry) = manifest.find_by_id(&draft_id).cloned() else {
            continue;
        };
        if entry.is_file_backed() {
            match draft_preload_decision(data_dir, &draft_id, &mut preloaded_bytes, eager_limit) {
                DraftPreloadDecision::Read => {}
                DraftPreloadDecision::SkipOversized => {
                    tracing::warn!("Skipped automatic restore for oversized draft {draft_id}");
                    preloaded.insert(
                        draft_id,
                        PreloadedDraftRestore::Skip(PreloadedDraftSkip::Oversized),
                    );
                    continue;
                }
                DraftPreloadDecision::SkipBudget => {
                    tracing::warn!("Skipped eager preload for large draft {draft_id}");
                    preloaded.insert(
                        draft_id,
                        PreloadedDraftRestore::Skip(PreloadedDraftSkip::LazyAggregateBudget),
                    );
                    continue;
                }
            }
            match resolve_file_draft_restore(data_dir, &entry) {
                Ok(FileDraftRestoreResolution::Restore { content, profile }) => {
                    preloaded.insert(draft_id, PreloadedDraftRestore::Content(content, profile));
                }
                Ok(FileDraftRestoreResolution::Skip(FileDraftRestoreSkip::Stale)) => {
                    // The warning marker is published after preservation, so it
                    // can name where the edits went.
                    if !stale_entries.iter().any(|stale| stale.draft_id == draft_id) {
                        stale_entries.push(entry);
                    }
                }
                Ok(FileDraftRestoreResolution::Skip(FileDraftRestoreSkip::Oversized)) => {
                    preloaded.insert(
                        draft_id,
                        PreloadedDraftRestore::Skip(PreloadedDraftSkip::Oversized),
                    );
                }
                Ok(FileDraftRestoreResolution::Skip(
                    FileDraftRestoreSkip::Unavailable | FileDraftRestoreSkip::MissingDraft,
                )) => {}
                Err(e) => {
                    tracing::warn!("Failed to pre-resolve draft {draft_id}: {e}");
                }
            }
            continue;
        }

        match draft_preload_decision(data_dir, &draft_id, &mut preloaded_bytes, eager_limit) {
            DraftPreloadDecision::Read => {}
            DraftPreloadDecision::SkipOversized => {
                tracing::warn!("Skipped automatic restore for oversized draft {draft_id}");
                preloaded.insert(
                    draft_id,
                    PreloadedDraftRestore::Skip(PreloadedDraftSkip::Oversized),
                );
                continue;
            }
            DraftPreloadDecision::SkipBudget => {
                tracing::warn!("Skipped eager preload for large draft {draft_id}");
                preloaded.insert(
                    draft_id,
                    PreloadedDraftRestore::Skip(PreloadedDraftSkip::LazyAggregateBudget),
                );
                continue;
            }
        }
        match read_draft(data_dir, &draft_id) {
            Ok(Some(content)) => {
                preloaded.insert(draft_id, PreloadedDraftRestore::content(content));
            }
            Ok(None) => {}
            Err(e) => {
                tracing::warn!("Failed to pre-read draft {draft_id}: {e}");
            }
        }
    }

    let stale_outcomes = if journal_core::startup_may_retire_stale(manifest_authority.is_trusted())
    {
        let (authority, outcomes) = cleanup_stale_restore_entries(
            data_dir,
            &session,
            manifest_authority,
            &mut manifest,
            &stale_entries,
        );
        manifest_authority = authority;
        outcomes
    } else {
        // Without a trusted manifest startup neither preserves nor retires;
        // opening the tab retries both through the journal.
        stale_entries
            .iter()
            .map(|entry| (entry.draft_id.clone(), Some(StaleDraftPreservation::Kept)))
            .collect()
    };
    for (draft_id, outcome) in stale_outcomes {
        // `None` means the body was already gone: there is nothing to warn about.
        if let Some(preservation) = outcome {
            preloaded.insert(
                draft_id,
                PreloadedDraftRestore::Skip(PreloadedDraftSkip::StaleFile(preservation)),
            );
        }
    }
    RestoreState {
        manifest,
        session,
        preloaded_drafts: preloaded,
        diagnostics,
        manifest_authority,
        manifest_repair_metrics,
    }
}

#[derive(Clone, Copy)]
struct DraftManifestRepairPolicy {
    page_entries: usize,
    max_entries: usize,
    max_metadata_bytes: Bytes,
}

impl DraftManifestRepairPolicy {
    const DEFAULT: Self = Self {
        page_entries: MAX_MANIFEST_REPAIR_PAGE_ENTRIES,
        max_entries: MAX_MANIFEST_REPAIR_DRAFT_SCAN,
        max_metadata_bytes: Bytes::from_bytes(MAX_MANIFEST_REPAIR_METADATA_BYTES as u64),
    };
}

struct DraftManifestRepairAttempt {
    repair: RecoveryRepair<DraftManifest>,
    completeness: DraftManifestCompleteness,
    metrics: DraftManifestRepairMetrics,
}

/// Load the manifest through bounded repair and establish durable authority.
fn load_manifest_for_restore(
    data_dir: &Path,
    session: &SessionData,
    cancel: &AtomicBool,
) -> DraftManifestLoad {
    load_manifest_for_restore_with_persist(
        data_dir,
        session,
        cancel,
        DraftManifestRepairPolicy::DEFAULT,
        save_manifest,
    )
}

fn load_manifest_for_restore_with_persist<F>(
    data_dir: &Path,
    session: &SessionData,
    cancel: &AtomicBool,
    policy: DraftManifestRepairPolicy,
    persist: F,
) -> DraftManifestLoad
where
    F: Fn(&Path, &DraftManifest) -> Result<(), RecoveryMetadataError>,
{
    let path = manifest_path(data_dir);
    let config = RecoveryLoadConfig::new(data_dir, &path, RecoveryMetadataClass::DraftManifest);
    let mut attempted_completeness = None;
    let mut repair_metrics = DraftManifestRepairMetrics::default();
    let mut load = load_enveloped_json_with_repair(&config, KIND_DRAFT_MANIFEST, |context| {
        let attempt =
            repair_manifest_from_draft_files(data_dir, session, &context, cancel, policy, false);
        attempted_completeness = Some(attempt.completeness);
        repair_metrics = attempt.metrics;
        attempt.repair
    });

    if load.outcome == RecoveryLoadOutcome::MissingDefault {
        let missing_problem =
            crate::persistence::recovery_metadata::RecoveryProblem::RepairSkipped {
                detail: "manifest is missing".to_string(),
            };
        let missing_preservation =
            crate::persistence::recovery_metadata::RecoveryPreservation::NotNeeded;
        let missing_context = RecoveryRepairContext {
            class: RecoveryMetadataClass::DraftManifest,
            path: &path,
            bytes: None,
            problem: &missing_problem,
            preservation: &missing_preservation,
        };
        let attempt = repair_manifest_from_draft_files(
            data_dir,
            session,
            &missing_context,
            cancel,
            policy,
            true,
        );
        attempted_completeness = Some(attempt.completeness);
        repair_metrics = attempt.metrics;
        apply_manifest_repair_to_missing_load(&mut load, attempt.repair);
    }

    // A syntactically valid manifest can still be an authoritative-looking
    // subset left by an older bounded repair. Reconcile it against every body
    // before granting cleanup authority so a later startup cannot delete the
    // entries that older code omitted beyond its first scan page.
    if load.outcome == RecoveryLoadOutcome::Loaded && load.diagnostics.is_empty() {
        let persisted = load.value.clone();
        let inventory = recoverable_draft_inventory_with_candidate(
            data_dir,
            session,
            cancel,
            policy,
            persisted.clone(),
            &HashSet::new(),
        );
        attempted_completeness = Some(inventory.completeness);
        repair_metrics = inventory.metrics;
        // A no-op when nothing was set aside, which the unchanged arm requires.
        push_set_aside_diagnostic(&mut load.diagnostics, &path, repair_metrics);
        match inventory.completeness {
            DraftManifestCompleteness::Complete
                if inventory.manifest == persisted && repair_metrics.bodies_set_aside == 0 => {}
            DraftManifestCompleteness::Complete => {
                load.value = inventory.manifest;
                load.outcome = RecoveryLoadOutcome::Partial;
                push_repair_diagnostic(
                    &mut load.diagnostics,
                    RecoveryDiagnostic::repaired(
                        RecoveryMetadataClass::DraftManifest,
                        &path,
                        format!(
                            "reconciled {} manifest entries against a complete {}-page draft inventory",
                            load.value.drafts.len(),
                            repair_metrics.pages_scanned,
                        ),
                    ),
                );
            }
            DraftManifestCompleteness::Partial | DraftManifestCompleteness::Failed => {
                load.value = inventory.manifest;
                load.outcome = RecoveryLoadOutcome::Partial;
                push_repair_diagnostic(
                    &mut load.diagnostics,
                    RecoveryDiagnostic::repair_skipped(
                        RecoveryMetadataClass::DraftManifest,
                        &path,
                        inventory.detail.unwrap_or_else(|| {
                            "persisted draft manifest could not be reconciled completely"
                                .to_string()
                        }),
                    ),
                );
                if inventory.ambiguous_bodies > 0 {
                    push_repair_diagnostic(
                        &mut load.diagnostics,
                        RecoveryDiagnostic::repair_skipped(
                            RecoveryMetadataClass::DraftManifest,
                            &path,
                            format!(
                                "preserved {} bodies outside the persisted manifest",
                                inventory.ambiguous_bodies,
                            ),
                        ),
                    );
                }
            }
        }
        repair_metrics.diagnostics_emitted = load.diagnostics.len();
    }

    let continuation_trusted = load
        .value
        .cleanup_continuation
        .as_ref()
        .is_none_or(DraftCleanupContinuation::is_trusted);
    let direct_trust = manifest_load_is_directly_trusted(&load) && continuation_trusted;
    let completeness = attempted_completeness.unwrap_or({
        if direct_trust {
            DraftManifestCompleteness::Complete
        } else {
            DraftManifestCompleteness::Failed
        }
    });
    let complete_missing_empty = load.outcome == RecoveryLoadOutcome::MissingDefault
        && load.diagnostics.is_empty()
        && completeness == DraftManifestCompleteness::Complete
        // Bodies moved into the set-aside area left the inventory empty.
        && repair_metrics.draft_bodies_seen == repair_metrics.bodies_set_aside
        && repair_metrics.reached_terminal_inventory;

    let mut authority = if direct_trust || complete_missing_empty {
        DraftManifestAuthority::TRUSTED
    } else {
        DraftManifestAuthority::untrusted(completeness)
    };
    if load.outcome == RecoveryLoadOutcome::Partial
        && completeness == DraftManifestCompleteness::Complete
        && continuation_trusted
        && load.replacement_allowed()
    {
        match persist(data_dir, &load.value) {
            Ok(()) => authority = DraftManifestAuthority::TRUSTED,
            Err(error) => {
                push_repair_diagnostic(
                    &mut load.diagnostics,
                    RecoveryDiagnostic::repair_skipped(
                        RecoveryMetadataClass::DraftManifest,
                        &path,
                        format!("failed to write repaired manifest: {error}"),
                    ),
                );
                repair_metrics.diagnostics_emitted =
                    load.diagnostics.len().min(MAX_MANIFEST_REPAIR_DIAGNOSTICS);
            }
        }
    }

    DraftManifestLoad {
        load,
        authority,
        repair_metrics,
    }
}

fn manifest_load_is_directly_trusted(load: &RecoveryLoad<DraftManifest>) -> bool {
    load.outcome == RecoveryLoadOutcome::Loaded
        && load.diagnostics.is_empty()
        && load
            .value
            .cleanup_continuation
            .as_ref()
            .is_none_or(DraftCleanupContinuation::is_trusted)
}

/// Rebuild only entries whose untitled identity can be proven from surviving bodies.
fn repair_manifest_from_draft_files(
    data_dir: &Path,
    session: &SessionData,
    context: &RecoveryRepairContext<'_>,
    cancel: &AtomicBool,
    policy: DraftManifestRepairPolicy,
    missing_manifest: bool,
) -> DraftManifestRepairAttempt {
    if !missing_manifest && !context.preservation.allows_replacement() {
        return DraftManifestRepairAttempt {
            repair: RecoveryRepair::Skipped {
                diagnostics: vec![RecoveryDiagnostic::repair_skipped(
                    context.class,
                    context.path,
                    "persisted draft manifest could not be quarantined; preserving draft bodies in place",
                )],
            },
            completeness: DraftManifestCompleteness::Failed,
            metrics: DraftManifestRepairMetrics::default(),
        };
    }
    let inventory = recoverable_draft_inventory(data_dir, session, cancel, policy);
    let mut diagnostics = Vec::new();
    push_set_aside_diagnostic(&mut diagnostics, context.path, inventory.metrics);
    match inventory.completeness {
        DraftManifestCompleteness::Complete => {
            if !inventory.manifest.drafts.is_empty() || !missing_manifest {
                push_repair_diagnostic(
                    &mut diagnostics,
                    RecoveryDiagnostic::repaired(
                        context.class,
                        context.path,
                        format!(
                            "rebuilt {} untitled draft manifest entries from a complete {}-page inventory",
                            inventory.manifest.drafts.len(),
                            inventory.metrics.pages_scanned,
                        ),
                    ),
                );
            }
        }
        DraftManifestCompleteness::Partial | DraftManifestCompleteness::Failed => {
            push_repair_diagnostic(
                &mut diagnostics,
                RecoveryDiagnostic::repair_skipped(
                    context.class,
                    context.path,
                    inventory.detail.clone().unwrap_or_else(|| {
                        "draft manifest inventory did not reach a trusted terminal state"
                            .to_string()
                    }),
                ),
            );
        }
    }
    if inventory.ambiguous_bodies > 0 {
        push_repair_diagnostic(
            &mut diagnostics,
            RecoveryDiagnostic::repair_skipped(
                context.class,
                context.path,
                format!(
                    "preserved {} draft bodies whose recovery metadata could not be proven safely",
                    inventory.ambiguous_bodies,
                ),
            ),
        );
    }

    let mut metrics = inventory.metrics;
    metrics.diagnostics_emitted = diagnostics.len();
    let repair = match inventory.completeness {
        DraftManifestCompleteness::Complete
            if inventory.manifest.drafts.is_empty() && missing_manifest =>
        {
            RecoveryRepair::Unavailable
        }
        DraftManifestCompleteness::Complete | DraftManifestCompleteness::Partial => {
            RecoveryRepair::Repaired {
                value: inventory.manifest,
                diagnostics,
            }
        }
        DraftManifestCompleteness::Failed => RecoveryRepair::Skipped { diagnostics },
    };
    DraftManifestRepairAttempt {
        repair,
        completeness: inventory.completeness,
        metrics,
    }
}

fn recoverable_draft_inventory(
    data_dir: &Path,
    session: &SessionData,
    cancel: &AtomicBool,
    policy: DraftManifestRepairPolicy,
) -> DraftManifestInventory {
    recoverable_draft_inventory_with_candidate(
        data_dir,
        session,
        cancel,
        policy,
        DraftManifest::default(),
        &HashSet::new(),
    )
}

/// Reconcile every body against the manifest state a serialized command wants
/// to commit. Entries already present in `candidate` retain their recovery
/// metadata; IDs removed by that same command are conservatively classified as
/// intentional removals rather than reconstructed as orphaned bodies.
fn recoverable_draft_inventory_with_candidate(
    data_dir: &Path,
    session: &SessionData,
    cancel: &AtomicBool,
    policy: DraftManifestRepairPolicy,
    mut candidate: DraftManifest,
    explicitly_removed_ids: &HashSet<DraftId>,
) -> DraftManifestInventory {
    if candidate
        .cleanup_continuation
        .as_ref()
        .is_some_and(|continuation| !continuation.is_trusted())
    {
        candidate.cleanup_continuation = None;
    }
    let dir = drafts_dir(data_dir);
    match fs_metadata::path_status(&dir) {
        Ok(PathStatus::Missing) => {
            return DraftManifestInventory {
                manifest: candidate,
                completeness: DraftManifestCompleteness::Complete,
                metrics: DraftManifestRepairMetrics {
                    reached_terminal_inventory: true,
                    ..DraftManifestRepairMetrics::default()
                },
                ambiguous_bodies: 0,
                detail: None,
            };
        }
        Ok(PathStatus::Directory) => {}
        Ok(status) => {
            return failed_draft_inventory(format!(
                "drafts path is not a directory during repair: {status:?}"
            ));
        }
        Err(error) => {
            return failed_draft_inventory(format!(
                "failed to inspect drafts directory {}: {error}",
                dir.display()
            ));
        }
    }

    let initial_facts = match fs_metadata::file_facts(&dir) {
        Ok(facts) => facts,
        Err(error) => {
            return failed_draft_inventory(format!(
                "failed to capture initial drafts-directory identity: {error}"
            ));
        }
    };
    let session_untitled_ids = session_untitled_draft_ids(session);
    let session_file_paths = session_file_paths_by_draft_id(session);
    let mut set_aside_candidates = Vec::new();
    let mut attributed_copies = Vec::new();
    let mut manifest = candidate;
    let mut metrics = DraftManifestRepairMetrics::default();
    if manifest.drafts.len() > policy.max_entries {
        metrics.manifest_entries_retained = manifest.drafts.len();
        return partial_draft_inventory(
            manifest,
            metrics,
            1,
            format!(
                "draft manifest candidate exceeded the {}-entry inventory bound",
                policy.max_entries,
            ),
        );
    }
    let mut ambiguous_bodies = 0usize;
    let mut represented_ids = HashSet::new();
    for entry in &manifest.drafts {
        if !represented_ids.insert(entry.draft_id.clone()) {
            return partial_draft_inventory(
                manifest,
                metrics,
                1,
                "draft manifest candidate contains duplicate identities".to_string(),
            );
        }
        let retained_bytes = Bytes::from_usize_saturating(
            MANIFEST_REPAIR_ENTRY_OVERHEAD_BYTES
                .saturating_add(entry.draft_id.as_str().len())
                .saturating_add(
                    entry
                        .original_path()
                        .map_or(0, |path| path.as_os_str().as_encoded_bytes().len()),
                ),
        );
        if metrics
            .retained_metadata_bytes
            .saturating_add(retained_bytes)
            > policy.max_metadata_bytes
        {
            return partial_draft_inventory(
                manifest,
                metrics,
                1,
                format!(
                    "draft manifest candidate exceeded the {}-byte metadata bound",
                    policy.max_metadata_bytes.as_bytes(),
                ),
            );
        }
        metrics.retained_metadata_bytes = metrics
            .retained_metadata_bytes
            .saturating_add(retained_bytes);
    }
    metrics.manifest_entries_retained = manifest.drafts.len();
    let mut discovered_ids = HashSet::new();
    let mut classification_stop = None::<String>;
    let visit = fs_tree::visit_directory_pages_with_cancel(
        &dir,
        DirectoryScanPolicy {
            max_entries: policy
                .max_entries
                .saturating_add(MANIFEST_REPAIR_AUXILIARY_ENTRY_ALLOWANCE),
            include_hidden: false,
        },
        policy.page_entries,
        || cancel.load(Ordering::Acquire),
        |page| {
            metrics.pages_scanned = metrics.pages_scanned.saturating_add(1);
            for entry in page {
                if cancel.load(Ordering::Acquire) {
                    classification_stop = Some(
                        "draft manifest repair was cancelled during entry classification"
                            .to_string(),
                    );
                    return std::ops::ControlFlow::Break(());
                }
                if entry.file_name == manifest_file_name() {
                    continue;
                }
                metrics.entries_scanned = metrics.entries_scanned.saturating_add(1);
                let looks_like_draft = Path::new(&entry.file_name)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("draft"));
                let Some(draft_id) = draft_id_from_draft_file_name(&entry.file_name) else {
                    if looks_like_draft {
                        ambiguous_bodies = ambiguous_bodies.saturating_add(1);
                    }
                    continue;
                };
                metrics.draft_bodies_seen = metrics.draft_bodies_seen.saturating_add(1);
                if entry.kind != FileKind::File
                    || entry.file_name.contains('\u{fffd}')
                    || !discovered_ids.insert(draft_id.clone())
                {
                    ambiguous_bodies = ambiguous_bodies.saturating_add(1);
                    continue;
                }
                if represented_ids.contains(&draft_id) || explicitly_removed_ids.contains(&draft_id)
                {
                    continue;
                }
                // An unregistered body with a stable-path-hash id is a crash
                // leftover from before write-ahead registration existed. A
                // session tab whose path hashes to the id proves which file it
                // belongs to; the entry is rebuilt with an unprovable mtime, so
                // restore preserves it instead of applying it over the file.
                // A body nothing attributes is moved aside after traversal, so
                // it is preserved without keeping every later commit partial.
                let attributed_path = if session_untitled_ids.contains(&draft_id)
                    || is_untitled_draft_id(&draft_id)
                {
                    None
                } else if let Some(path) = session_file_paths.get(&draft_id) {
                    Some((*path).clone())
                } else {
                    set_aside_candidates.push(draft_id);
                    continue;
                };
                if manifest.drafts.len() >= policy.max_entries {
                    ambiguous_bodies = ambiguous_bodies.saturating_add(1);
                    classification_stop = Some(format!(
                        "draft manifest repair exceeded the {}-entry body inventory bound",
                        policy.max_entries,
                    ));
                    return std::ops::ControlFlow::Break(());
                }
                let retained_bytes = Bytes::from_usize_saturating(
                    MANIFEST_REPAIR_ENTRY_OVERHEAD_BYTES
                        .saturating_add(draft_id.as_str().len())
                        .saturating_add(
                            attributed_path
                                .as_ref()
                                .map_or(0, |path| path.as_os_str().as_encoded_bytes().len()),
                        ),
                );
                if metrics
                    .retained_metadata_bytes
                    .saturating_add(retained_bytes)
                    > policy.max_metadata_bytes
                {
                    ambiguous_bodies = ambiguous_bodies.saturating_add(1);
                    classification_stop = Some(format!(
                        "draft manifest repair exceeded the {}-byte metadata bound",
                        policy.max_metadata_bytes.as_bytes(),
                    ));
                    return std::ops::ControlFlow::Break(());
                }
                metrics.retained_metadata_bytes = metrics
                    .retained_metadata_bytes
                    .saturating_add(retained_bytes);
                let saved_at_secs = if attributed_path.is_some() {
                    metrics.session_attributed_entries =
                        metrics.session_attributed_entries.saturating_add(1);
                    // The body's own mtime is when the edits were last saved.
                    let saved_at = fs_metadata::file_facts(&entry.path)
                        .ok()
                        .and_then(|facts| facts.modified_at().map(|ts| ts.secs))
                        .unwrap_or_else(UnixSecs::now);
                    attributed_copies.push((draft_id.clone(), saved_at));
                    saved_at
                } else {
                    UnixSecs::now()
                };
                let rebuilt = match attributed_path {
                    Some(path) => DraftEntry::file_backed(
                        draft_id.clone(),
                        path,
                        BackingFreshness::UnprovenLeftover,
                        saved_at_secs,
                    ),
                    None => DraftEntry::untitled(draft_id.clone(), saved_at_secs),
                };
                manifest.upsert(rebuilt);
                represented_ids.insert(draft_id);
                metrics.manifest_entries_retained = manifest.drafts.len();
            }
            std::ops::ControlFlow::Continue(())
        },
    );
    let visit = match visit {
        Ok(visit) => visit,
        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {
            return partial_draft_inventory(
                manifest,
                metrics,
                ambiguous_bodies,
                "draft manifest repair was cancelled during directory traversal".to_string(),
            );
        }
        Err(error) => {
            return DraftManifestInventory {
                manifest,
                completeness: DraftManifestCompleteness::Failed,
                metrics,
                ambiguous_bodies,
                detail: Some(format!("could not scan draft files for repair: {error}")),
            };
        }
    };
    metrics.raw_entries_visited = visit.raw_entries_visited;
    if let Some(detail) = classification_stop {
        return partial_draft_inventory(manifest, metrics, ambiguous_bodies, detail);
    }
    if !visit.reached_terminal() {
        return partial_draft_inventory(
            manifest,
            metrics,
            ambiguous_bodies,
            format!(
                "draft manifest repair exceeded the {}-entry raw inventory bound",
                policy
                    .max_entries
                    .saturating_add(MANIFEST_REPAIR_AUXILIARY_ENTRY_ALLOWANCE),
            ),
        );
    }
    manifest
        .drafts
        .sort_unstable_by(|left, right| left.draft_id.cmp(&right.draft_id));

    let final_facts = match fs_metadata::file_facts(&dir) {
        Ok(facts) => facts,
        Err(error) => {
            return DraftManifestInventory {
                manifest,
                completeness: DraftManifestCompleteness::Failed,
                metrics,
                ambiguous_bodies,
                detail: Some(format!(
                    "failed to capture terminal drafts-directory identity: {error}"
                )),
            };
        }
    };
    if initial_facts.identity() != final_facts.identity()
        || initial_facts.modified_at() != final_facts.modified_at()
        || initial_facts.byte_size != final_facts.byte_size
    {
        return partial_draft_inventory(
            manifest,
            metrics,
            ambiguous_bodies,
            "drafts directory changed while manifest repair was traversing".to_string(),
        );
    }
    metrics.reached_terminal_inventory = true;
    // Moving happens only after the traversal proved a stable directory, so the
    // identity check above still describes the inventory that was classified.
    let mut set_aside_bodies = 0usize;
    for draft_id in set_aside_candidates {
        match set_aside::move_in(data_dir, &draft_id, UnixSecs::now()) {
            Ok(target) => {
                set_aside_bodies = set_aside_bodies.saturating_add(1);
                if set_aside_bodies <= MAX_MANIFEST_REPAIR_DIAGNOSTICS {
                    tracing::warn!(
                        "Set aside draft body {draft_id} with no manifest entry or session tab as {}",
                        target.display(),
                    );
                }
            }
            Err(error) => {
                ambiguous_bodies = ambiguous_bodies.saturating_add(1);
                tracing::warn!("Preserved unattributable draft body {draft_id} in place: {error}");
            }
        }
    }
    if set_aside_bodies > MAX_MANIFEST_REPAIR_DIAGNOSTICS {
        let dir = set_aside_dir(data_dir);
        tracing::warn!(
            "Set aside {set_aside_bodies} unattributable draft bodies in {}",
            dir.display(),
        );
    }
    metrics.bodies_set_aside = set_aside_bodies;
    // A rebuilt entry records an mtime no file has, which an older build would
    // read as stale and delete; keep a set-aside copy before it can.
    for (draft_id, saved_at) in attributed_copies {
        if let Err(error) = set_aside::keep_copy(data_dir, &draft_id, saved_at) {
            ambiguous_bodies = ambiguous_bodies.saturating_add(1);
            tracing::warn!(
                "Could not keep a set-aside copy of attributed draft {draft_id}: {error}"
            );
        }
    }
    let completeness = if ambiguous_bodies == 0 {
        DraftManifestCompleteness::Complete
    } else {
        DraftManifestCompleteness::Partial
    };
    DraftManifestInventory {
        manifest,
        completeness,
        metrics,
        ambiguous_bodies,
        detail: (ambiguous_bodies > 0).then(|| {
            "draft manifest inventory reached the directory end with ambiguous bodies".to_string()
        }),
    }
}

fn failed_draft_inventory(detail: String) -> DraftManifestInventory {
    DraftManifestInventory {
        manifest: DraftManifest::default(),
        completeness: DraftManifestCompleteness::Failed,
        metrics: DraftManifestRepairMetrics::default(),
        ambiguous_bodies: 0,
        detail: Some(detail),
    }
}

fn partial_draft_inventory(
    manifest: DraftManifest,
    metrics: DraftManifestRepairMetrics,
    ambiguous_bodies: usize,
    detail: String,
) -> DraftManifestInventory {
    DraftManifestInventory {
        manifest,
        completeness: DraftManifestCompleteness::Partial,
        metrics,
        ambiguous_bodies,
        detail: Some(detail),
    }
}

fn push_repair_diagnostic(
    diagnostics: &mut Vec<RecoveryDiagnostic>,
    diagnostic: RecoveryDiagnostic,
) {
    if diagnostics.len() < MAX_MANIFEST_REPAIR_DIAGNOSTICS {
        diagnostics.push(diagnostic);
    }
}

/// Report bodies an inventory moved into the set-aside area, once per pass.
fn push_set_aside_diagnostic(
    diagnostics: &mut Vec<RecoveryDiagnostic>,
    manifest_path: &Path,
    metrics: DraftManifestRepairMetrics,
) {
    if metrics.bodies_set_aside > 0 {
        push_repair_diagnostic(
            diagnostics,
            RecoveryDiagnostic::repaired(
                RecoveryMetadataClass::DraftManifest,
                manifest_path,
                format!(
                    "set aside {} draft bodies that had no manifest entry or session tab",
                    metrics.bodies_set_aside,
                ),
            ),
        );
    }
}

fn session_untitled_draft_ids(session: &SessionData) -> HashSet<DraftId> {
    session
        .tabs
        .iter()
        .filter(|tab| tab.path.is_none())
        .filter_map(|tab| tab.draft_id.clone())
        .collect()
}

/// Map each file-backed session tab's stable path hash to its path.
fn session_file_paths_by_draft_id(session: &SessionData) -> HashMap<DraftId, &PathBuf> {
    session
        .tabs
        .iter()
        .filter_map(|tab| tab.path.as_ref())
        .map(|path| (draft_id_for_path(path), path))
        .collect()
}

fn draft_id_from_draft_file_name(name: &str) -> Option<DraftId> {
    if name.starts_with('.') {
        return None;
    }
    let name_path = Path::new(name);
    if !name_path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("draft"))
    {
        return None;
    }
    name_path
        .file_stem()
        .and_then(OsStr::to_str)
        .filter(|stem| !stem.is_empty())
        .map(DraftId::new)
}

/// Apply synthetic repair diagnostics for the missing-manifest path.
///
/// Missing files do not pass through the malformed-file recovery hook, so startup
/// creates an equivalent context before trusting any rebuilt manifest entries.
fn apply_manifest_repair_to_missing_load(
    load: &mut RecoveryLoad<DraftManifest>,
    repair: RecoveryRepair<DraftManifest>,
) {
    match repair {
        RecoveryRepair::Unavailable => {}
        RecoveryRepair::Skipped { mut diagnostics } => {
            load.diagnostics.append(&mut diagnostics);
        }
        RecoveryRepair::Repaired {
            value,
            mut diagnostics,
        } => {
            load.value = value;
            load.outcome = RecoveryLoadOutcome::Partial;
            load.diagnostics.append(&mut diagnostics);
        }
    }
}

/// Classify one body and charge its size only after eager admission succeeds.
fn draft_preload_decision(
    data_dir: &Path,
    draft_id: &DraftId,
    preloaded_bytes: &mut Bytes,
    eager_limit: Bytes,
) -> DraftPreloadDecision {
    let path = draft_body_path(data_dir, draft_id);
    // Metadata is an eager-admission hint. Probe failures fall through so the
    // bounded reader can still recover a body while enforcing the hard cap.
    let Ok(facts) = fs_metadata::file_facts(&path) else {
        return DraftPreloadDecision::Read;
    };
    let size = Bytes::from_bytes(facts.byte_size);
    if size.as_bytes() > MAX_AUTOMATIC_DRAFT_BYTES {
        return DraftPreloadDecision::SkipOversized;
    }
    if preloaded_bytes.saturating_add(size) > eager_limit {
        return DraftPreloadDecision::SkipBudget;
    }
    *preloaded_bytes = preloaded_bytes.saturating_add(size);
    DraftPreloadDecision::Read
}

fn oversized_draft_size(data_dir: &Path, draft_id: &DraftId) -> Option<Bytes> {
    let path = draft_body_path(data_dir, draft_id);
    fs_metadata::file_facts(&path)
        .ok()
        .map(|facts| Bytes::from_bytes(facts.byte_size))
        .filter(|size| size.as_bytes() > MAX_AUTOMATIC_DRAFT_BYTES)
}

/// Resolve whether a file-backed draft is still safe to restore.
///
/// This helper keeps blocking metadata checks and draft-file reads inside the
/// service layer so both startup preload and later `check_draft_on_open()`
/// calls can share one decision path.
///
/// # Errors
///
/// Returns an error if the draft file exists but cannot be read as UTF-8 text.
pub fn resolve_file_draft_restore(
    data_dir: &Path,
    entry: &DraftEntry,
) -> Result<FileDraftRestoreResolution, DraftReadError> {
    let Some(path) = entry.original_path() else {
        return Ok(FileDraftRestoreResolution::Skip(
            FileDraftRestoreSkip::Unavailable,
        ));
    };

    if let Some(freshness) = entry.backing_freshness() {
        match freshness::verify_backing_freshness(path, &freshness) {
            BackingFreshnessVerdict::Fresh => {}
            BackingFreshnessVerdict::Stale | BackingFreshnessVerdict::NeedsContentDigest => {
                return Ok(FileDraftRestoreResolution::Skip(
                    FileDraftRestoreSkip::Stale,
                ));
            }
            BackingFreshnessVerdict::Unavailable => {
                return Ok(FileDraftRestoreResolution::Skip(
                    FileDraftRestoreSkip::Unavailable,
                ));
            }
        }
    }

    if oversized_draft_size(data_dir, &entry.draft_id).is_some() {
        return Ok(FileDraftRestoreResolution::Skip(
            FileDraftRestoreSkip::Oversized,
        ));
    }

    match read_draft(data_dir, &entry.draft_id)? {
        Some(content) => Ok(FileDraftRestoreResolution::restore(content)),
        None => Ok(FileDraftRestoreResolution::Skip(
            FileDraftRestoreSkip::MissingDraft,
        )),
    }
}

/// Resolve any manifest entry through the same bounded automatic-read policy.
///
/// File-backed entries retain mtime conflict checks; untitled entries need only
/// the shared size bound and durable body read. This is blocking service I/O.
///
/// # Errors
///
/// Returns an error when an eligible body cannot be read as bounded UTF-8 text.
pub fn resolve_draft_restore(
    data_dir: &Path,
    entry: &DraftEntry,
) -> Result<FileDraftRestoreResolution, DraftReadError> {
    if entry.is_file_backed() {
        return resolve_file_draft_restore(data_dir, entry);
    }
    if oversized_draft_size(data_dir, &entry.draft_id).is_some() {
        return Ok(FileDraftRestoreResolution::Skip(
            FileDraftRestoreSkip::Oversized,
        ));
    }
    match read_draft(data_dir, &entry.draft_id)? {
        Some(content) => Ok(FileDraftRestoreResolution::restore(content)),
        None => Ok(FileDraftRestoreResolution::Skip(
            FileDraftRestoreSkip::MissingDraft,
        )),
    }
}

/// Preserve, then retire, stale file-backed drafts after a confirmed
/// backing-file mismatch.
///
/// Each body is first kept durably (see [`preserve_stale_draft_body`]); only
/// a preserved body is deleted and its entry removed. A body whose
/// preservation fails keeps both its file and its entry. The returned map
/// gives each id's outcome, `None` meaning the body was already absent.
fn cleanup_stale_restore_entries(
    data_dir: &Path,
    session: &SessionData,
    authority: DraftManifestAuthority,
    manifest: &mut DraftManifest,
    stale_entries: &[DraftEntry],
) -> (
    DraftManifestAuthority,
    Vec<(DraftId, Option<StaleDraftPreservation>)>,
) {
    let mut outcomes = Vec::with_capacity(stale_entries.len());
    let mut retired_ids = Vec::new();
    for entry in stale_entries {
        // A confirmed backing mismatch: the journal core starts the deletion
        // with preservation, then the body, then (batched below) the entry.
        let owner = journal_core::ownership(journal_core::BodyFacts {
            body_present: true,
            entry: journal_core::EntryState::Current,
            restore_pending: false,
            backing_stale: true,
        });
        let mut preservation = None;
        journal_core::run_deletion(journal_core::deletion_start(owner), |step| match step {
            journal_core::DeletionStep::Preserve => {
                match preserve_stale_draft_body(data_dir, entry) {
                    Ok(kept) => {
                        // `None` means the body was already gone: there is
                        // nothing to warn about, and deleting it is a no-op.
                        preservation = Some(kept);
                        true
                    }
                    Err(error) => {
                        tracing::warn!(
                            "Could not preserve stale draft {}; it stays in the journal and was not restored: {error}",
                            entry.draft_id
                        );
                        preservation = Some(Some(StaleDraftPreservation::Kept));
                        false
                    }
                }
            }
            journal_core::DeletionStep::DeleteBody => {
                match delete_draft_file(data_dir, &entry.draft_id) {
                    Ok(()) => true,
                    Err(error) => {
                        tracing::warn!(
                            "Kept preserved stale draft {} in the journal: {error}",
                            entry.draft_id
                        );
                        false
                    }
                }
            }
            // Entry removal is batched into one manifest commit below.
            _ => {
                retired_ids.push(entry.draft_id.clone());
                true
            }
        });
        outcomes.push((entry.draft_id.clone(), preservation.flatten()));
    }
    if retired_ids.is_empty() {
        return (authority, outcomes);
    }

    let authority = match update_manifest(data_dir, session, authority, |manifest| {
        for draft_id in &retired_ids {
            manifest.remove_by_id(draft_id);
        }
    }) {
        Ok(commit) => {
            *manifest = commit.manifest;
            commit.authority
        }
        Err(e) => {
            tracing::warn!("Failed to persist stale draft cleanup: {e}");
            e.authority()
        }
    };
    (authority, outcomes)
}

/// Durably keep a stale file-backed draft's body before its journal record
/// retires.
///
/// The body is always copied byte-identically into the set-aside area first,
/// because local history prunes its oldest snapshots and a back-dated one can
/// go at the next capture; the set-aside copy is never pruned. The body then
/// also becomes a while-editing (`Periodic`) local-history snapshot of its
/// file, stamped with the draft's save time, whenever local history accepts it
/// byte-identically — that is where the user is pointed. The draft body itself
/// is left in place: retiring it stays the journal's job, so the body/manifest
/// deletion ordering is unchanged. `Ok(None)` means the body was already
/// absent and there is nothing to keep.
///
/// **Threading:** blocking I/O, call from a background thread.
///
/// # Errors
///
/// Returns an error when neither destination could durably accept the body;
/// the caller must then keep the draft and its entry.
pub fn preserve_stale_draft_body(
    data_dir: &Path,
    entry: &DraftEntry,
) -> Result<Option<StaleDraftPreservation>, PreserveStaleDraftError> {
    let body_path = draft_body_path(data_dir, &entry.draft_id);
    if !fs_metadata::path_status(&body_path)
        .map_err(|source| PreserveStaleDraftError::InspectBody {
            path: body_path.clone(),
            source,
        })?
        .is_present()
    {
        return Ok(None);
    }
    // The set-aside copy is the durable half; a local-history snapshot alone
    // can be pruned, so without the copy nothing counts as preserved.
    set_aside::keep_copy(data_dir, &entry.draft_id, entry.saved_at_secs)?;
    // An unreadable or oversized body is still covered by the set-aside copy.
    let text = read_draft(data_dir, &entry.draft_id).ok().flatten();
    let mut preservation = StaleDraftPreservation::SetAside;
    if let (Some(text), Some(path)) = (text.as_deref(), entry.original_path())
        && local_history_accepts_stale_body(path, text)
    {
        // A browsable view of the same edits for the file; the set-aside copy
        // above is what owns the bytes.
        match local_history_service::preserve_snapshot_for_path(
            data_dir,
            path,
            text,
            LocalHistorySnapshotOrigin::Periodic,
            UnixMillis::new(entry.saved_at_secs.get().saturating_mul(1000)),
        ) {
            Ok(local_history_service::SnapshotPreservation::Stored) => {
                preservation = StaleDraftPreservation::LocalHistory;
            }
            Ok(local_history_service::SnapshotPreservation::Skipped) => {}
            Err(error) => tracing::warn!(
                "Local history could not keep stale draft {}: {error}",
                entry.draft_id
            ),
        }
    }
    crate::instrumentation::kill_point::reach(
        crate::instrumentation::kill_point::KillWindow::StalePreservedBeforeRetire,
        entry.draft_id.as_str(),
    );
    Ok(Some(preservation))
}

/// Whether local-history size policy covers both the file and the stale body.
fn local_history_accepts_stale_body(path: &Path, text: &str) -> bool {
    let file_policy = fs_metadata::file_facts(path).map(|facts| {
        local_history_service::availability_for_scale(DocumentScale::for_total_bytes(
            Bytes::from_bytes(facts.byte_size),
        ))
    });
    matches!(file_policy, Ok(availability) if availability.allows_browsing())
        && local_history_service::availability_for_utf8_bytes(text.len()).allows_browsing()
}

/// Write a single draft body atomically (temp + rename). The draft content is
/// plain UTF-8 text, not wrapped in JSON.
///
/// Takes a [`RegisteredDraft`]: the body of a file-backed id is only ever
/// written once a manifest entry that explains it is durable, so no crash point
/// leaves a body the journal cannot attribute.
///
/// **Threading:** blocking I/O, call from background thread.
///
/// # Errors
///
/// Returns an error if the drafts directory cannot be created or the draft file
/// cannot be written, flushed, synced, or renamed into place.
pub fn write_draft(
    data_dir: &Path,
    registered: &RegisteredDraft,
    content: &str,
) -> Result<(), DraftBodyWriteError> {
    write_body_file(data_dir, &registered.draft_id, content)?;
    crate::instrumentation::kill_point::reach(
        crate::instrumentation::kill_point::KillWindow::DraftBodyBeforeCommit,
        registered.draft_id.as_str(),
    );
    Ok(())
}

/// The body write itself, shared by [`write_draft`] and the fixture seeder.
fn write_body_file(
    data_dir: &Path,
    draft_id: &DraftId,
    content: &str,
) -> Result<(), DraftBodyWriteError> {
    let dir = drafts_dir(data_dir);
    fs_write::create_dir_all_durable(&dir).map_err(|source| DraftBodyWriteError::CreateDir {
        path: dir.clone(),
        source,
    })?;

    let path = draft_body_path(data_dir, draft_id);
    let identity = fs_write::resolve_target_identity(&path).map_err(|source| {
        DraftBodyWriteError::ResolveTarget {
            path: path.clone(),
            source,
        }
    })?;
    let write_path = identity.as_path().to_path_buf();
    let _target_guard = fs_write::TargetWriteGuard::from_identity(identity);
    // The shared helper owns the temp-file-then-rename ordering, the full fsync
    // contract, and identity-metadata preservation when overwriting an existing
    // draft file.
    fs_write::atomic_replace(&write_path, WriteLabel::DRAFT, content.as_bytes())
        .map_err(|source| DraftBodyWriteError::Write { path, source })
}

/// Read a draft file's content. Returns `None` if the draft file
/// doesn't exist.
///
/// **Threading:** blocking I/O, call from background thread.
///
/// # Errors
///
/// Returns an error if an existing draft file cannot be read as UTF-8 text.
pub fn read_draft(data_dir: &Path, draft_id: &DraftId) -> Result<Option<String>, DraftReadError> {
    let path = draft_body_path(data_dir, draft_id);
    if let Some(size) = oversized_draft_size(data_dir, draft_id) {
        return Err(DraftReadError::Oversized {
            path,
            size,
            max: Bytes::from_bytes(MAX_AUTOMATIC_DRAFT_BYTES),
        });
    }
    read_draft_path_bounded(&path, Bytes::from_bytes(MAX_AUTOMATIC_DRAFT_BYTES))
}

/// Read one body with an allocation bound that remains valid after metadata races.
pub(super) fn read_draft_path_bounded(
    path: &Path,
    max_bytes: Bytes,
) -> Result<Option<String>, DraftReadError> {
    // One sentinel byte detects growth after the metadata probe without ever
    // allocating an unbounded body.
    let read_limit = usize::try_from(max_bytes.as_bytes())
        .unwrap_or(usize::MAX)
        .saturating_add(1);
    match fs_read::prefix_bytes(path, read_limit) {
        Ok(bytes) => {
            let observed_size = Bytes::from_usize_saturating(bytes.len());
            if observed_size > max_bytes {
                return Err(DraftReadError::Oversized {
                    path: path.to_path_buf(),
                    size: observed_size,
                    max: max_bytes,
                });
            }
            let content = simdutf8::basic::from_utf8(&bytes)
                .map_err(|error| DraftReadError::Read {
                    path: path.to_path_buf(),
                    detail: error.to_string(),
                })?
                .to_string();
            Ok(Some(content))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(DraftReadError::Read {
            path: path.to_path_buf(),
            detail: e.to_string(),
        }),
    }
}

/// Delete a single draft file from disk. No-op if the file doesn't exist.
///
/// **Threading:** blocking I/O, call from background thread.
///
/// # Errors
///
/// Returns an error if an existing draft file cannot be deleted.
pub fn delete_draft_file(data_dir: &Path, draft_id: &DraftId) -> Result<(), DraftDeleteError> {
    let path = draft_body_path(data_dir, draft_id);
    match fs_mutate::remove_file_if_exists(&path) {
        Ok(_) => Ok(()),
        Err(source) => Err(DraftDeleteError::Delete { path, source }),
    }
}

/// Inspect one bounded set of draft artifacts without mutating filesystem state.
///
/// **Threading:** performs blocking metadata and directory I/O, so callers must
/// run it on a background thread. A directory-level failure returns no plan;
/// per-entry status failures stay inside a non-destructive plan so unaffected
/// recovery evidence remains visible.
///
/// # Errors
///
/// Returns a typed scan error when the drafts directory cannot be identified or
/// traversed consistently. The caller must not execute cleanup after this error.
pub fn inspect_orphan_cleanup(
    data_dir: &Path,
    manifest: &DraftManifest,
) -> std::result::Result<DraftOrphanCleanupPlan, DraftOrphanCleanupScanError> {
    inspect_orphan_cleanup_from(data_dir, manifest, 0)
}

/// Inspect one bounded manifest page and one bounded draft-directory scan.
///
/// `manifest_offset` advances through the supplied manifest snapshot without
/// allocating evidence for every accepted entry at once.
///
/// **Threading:** performs blocking metadata and directory I/O; call from a
/// background thread. Inspection is side-effect free.
///
/// # Errors
///
/// Returns the same directory-level failures as [`inspect_orphan_cleanup`].
pub fn inspect_orphan_cleanup_from(
    data_dir: &Path,
    manifest: &DraftManifest,
    manifest_offset: usize,
) -> std::result::Result<DraftOrphanCleanupPlan, DraftOrphanCleanupScanError> {
    let dir = drafts_dir(data_dir);
    let inspected_directory_continuation = manifest.cleanup_continuation.clone();
    if let Some(continuation) = inspected_directory_continuation.as_ref()
        && !continuation.is_trusted()
    {
        return Err(DraftOrphanCleanupScanError::UntrustedContinuation {
            file_name: continuation.last_completed_file_name.clone(),
        });
    }
    let page_policy = DirectoryScanPolicy {
        max_entries: MAX_ORPHAN_CLEANUP_DRAFT_SCAN,
        include_hidden: false,
    };
    let (page, directory_wrapped) = match fs_metadata::path_status(&dir) {
        Ok(PathStatus::Missing) => (
            crate::filesystem::DirectoryPage {
                entries: Vec::new(),
                has_more: false,
                wrapped: false,
            },
            false,
        ),
        Ok(PathStatus::Directory) => {
            let wrap_if_exhausted = inspected_directory_continuation
                .as_ref()
                .is_some_and(|continuation| continuation.wraparound_pending);
            let page = fs_tree::scan_directory_page(
                &dir,
                inspected_directory_continuation
                    .as_ref()
                    .map(|continuation| continuation.last_completed_file_name.as_str()),
                wrap_if_exhausted,
                page_policy,
            )
            .map_err(|error| DraftOrphanCleanupScanError::Read {
                path: dir.clone(),
                detail: error.to_string(),
            })?;
            let wrapped = page.wrapped;
            (page, wrapped)
        }
        Ok(status) => {
            return Err(DraftOrphanCleanupScanError::NotDirectory { path: dir, status });
        }
        Err(error) => {
            return Err(DraftOrphanCleanupStatusError {
                path: dir,
                detail: error.to_string(),
            }
            .into());
        }
    };
    let next_directory_continuation = next_cleanup_continuation(
        inspected_directory_continuation.as_ref(),
        &page,
        directory_wrapped,
    );
    let entries = page.entries;

    let manifest_start = manifest_offset.min(manifest.drafts.len());
    let manifest_page_len = manifest
        .drafts
        .len()
        .saturating_sub(manifest_start)
        .min(MAX_ORPHAN_CLEANUP_DRAFT_SCAN);
    let manifest_entries = manifest
        .drafts
        .iter()
        .skip(manifest_start)
        .take(manifest_page_len)
        .collect::<Vec<_>>();
    let next_manifest_offset = manifest_start.saturating_add(manifest_page_len);
    let manifest_has_more = next_manifest_offset < manifest.drafts.len();
    let mut plan = DraftOrphanCleanupPlan {
        has_more_work: next_directory_continuation.is_some() || manifest_has_more,
        next_manifest_offset: if manifest_has_more {
            Some(next_manifest_offset)
        } else {
            None
        },
        inspected_directory_continuation,
        next_directory_continuation,
        directory_wrapped,
        ..DraftOrphanCleanupPlan::default()
    };
    let mut seen_fingerprints = HashSet::new();
    let mut id_counts = HashMap::<&DraftId, usize>::new();
    for entry in &manifest_entries {
        *id_counts.entry(&entry.draft_id).or_default() += 1;
    }

    for (draft_id, _) in id_counts.iter().filter(|(_, count)| **count > 1) {
        // Duplicate IDs are ambiguous even when fields match, so preserve every
        // entry instead of selecting one generation for destructive cleanup.
        plan.retained.push(DraftOrphanCleanupRetained {
            draft_id: Some((*draft_id).clone()),
            path: draft_body_path(data_dir, draft_id),
            reason: DraftOrphanCleanupRetentionReason::DuplicateManifestId,
        });
    }

    for entry in &manifest_entries {
        // Duplicate IDs are ambiguous even when their current persisted fields
        // match, so inspection preserves all generations instead of selecting one.
        if id_counts.get(&entry.draft_id).copied().unwrap_or(0) > 1 {
            continue;
        }
        let path = dir.join(format!("{}.draft", entry.draft_id));
        match fs_metadata::path_status(&path) {
            Ok(PathStatus::Missing) => {
                let fingerprint = DraftEntryFingerprint::from_entry(entry);
                if seen_fingerprints.insert(fingerprint.clone()) {
                    plan.missing_body_entries.push(fingerprint);
                }
            }
            Ok(PathStatus::File) => {}
            Ok(PathStatus::Directory | PathStatus::Other) => {
                plan.retained.push(DraftOrphanCleanupRetained {
                    draft_id: Some(entry.draft_id.clone()),
                    path,
                    reason: DraftOrphanCleanupRetentionReason::BodyNotRegularFile,
                });
            }
            Err(error) => {
                plan.retained.push(DraftOrphanCleanupRetained {
                    draft_id: Some(entry.draft_id.clone()),
                    path: path.clone(),
                    reason: DraftOrphanCleanupRetentionReason::StatusUncertain,
                });
                plan.failures.push(
                    DraftOrphanCleanupStatusError {
                        path,
                        detail: error.to_string(),
                    }
                    .into(),
                );
            }
        }
    }

    // This set covers only the current manifest page, so inspection may
    // nominate IDs found later. Execution rechecks the complete latest manifest.
    let manifest_ids = manifest_entries
        .iter()
        .map(|entry| entry.draft_id.as_str())
        .collect::<HashSet<_>>();

    for entry in entries {
        if entry.file_name == manifest_file_name() {
            continue;
        }
        let Some(draft_id) = draft_id_from_draft_file_name(&entry.file_name) else {
            plan.retained.push(DraftOrphanCleanupRetained {
                draft_id: None,
                path: entry.path,
                reason: DraftOrphanCleanupRetentionReason::UnknownFile,
            });
            continue;
        };
        if entry.kind != FileKind::File {
            plan.retained.push(DraftOrphanCleanupRetained {
                draft_id: Some(draft_id),
                path: entry.path,
                reason: DraftOrphanCleanupRetentionReason::BodyNotRegularFile,
            });
            continue;
        }
        if !manifest_ids.contains(draft_id.as_str()) {
            let inode = match fs_metadata::inode(&entry.path) {
                Ok(inode) => inode,
                Err(error) => {
                    plan.retained.push(DraftOrphanCleanupRetained {
                        draft_id: Some(draft_id),
                        path: entry.path.clone(),
                        reason: DraftOrphanCleanupRetentionReason::StatusUncertain,
                    });
                    plan.failures.push(
                        DraftOrphanCleanupStatusError {
                            path: entry.path,
                            detail: error.to_string(),
                        }
                        .into(),
                    );
                    continue;
                }
            };
            plan.orphan_bodies.push(DraftOrphanBodyCandidate {
                draft_id,
                path: entry.path,
                inode,
            });
        }
    }

    Ok(plan)
}

/// Inspect one bounded page against the **latest persisted** manifest,
/// loaded under the manifest write lock, rather than a caller's copy.
///
/// Every window of the process shares the data directory, so a window's own
/// manifest copy can lag a commit another window made since it was adopted;
/// the persisted manifest cannot. A manifest that does not load cleanly is
/// reported as a status failure, so the caller retries later instead of
/// inspecting against uncertain metadata.
///
/// **Threading:** blocking I/O; call from a background thread.
///
/// # Errors
///
/// Returns the same directory-level failures as [`inspect_orphan_cleanup`],
/// plus a status failure when the persisted manifest is not trusted.
///
/// # Panics
///
/// Panics if an earlier panic poisoned the process-wide manifest write lock.
pub fn inspect_orphan_cleanup_against_persisted(
    data_dir: &Path,
    manifest_offset: usize,
) -> std::result::Result<DraftOrphanCleanupPlan, DraftOrphanCleanupScanError> {
    let _guard = manifest_write_lock()
        .lock()
        .expect("draft manifest write lock poisoned");
    let manifest = load_trusted_manifest_for_cleanup(data_dir)?;
    inspect_orphan_cleanup_from(data_dir, &manifest, manifest_offset)
}

fn next_cleanup_continuation(
    current: Option<&DraftCleanupContinuation>,
    page: &crate::filesystem::DirectoryPage,
    wrapped: bool,
) -> Option<DraftCleanupContinuation> {
    let last_file_name = page.entries.last().map(|entry| entry.file_name.clone());
    if wrapped {
        return page.has_more.then(|| DraftCleanupContinuation {
            last_completed_file_name: last_file_name.expect("non-empty page when more work exists"),
            wraparound_pending: false,
        });
    }
    let last_completed_file_name = last_file_name?;
    match current {
        None if page.has_more => Some(DraftCleanupContinuation {
            last_completed_file_name,
            wraparound_pending: true,
        }),
        Some(current) if page.has_more => Some(DraftCleanupContinuation {
            last_completed_file_name,
            wraparound_pending: current.wraparound_pending,
        }),
        Some(current) if current.wraparound_pending => Some(DraftCleanupContinuation {
            last_completed_file_name,
            wraparound_pending: true,
        }),
        None | Some(_) => None,
    }
}

fn draft_body_path(data_dir: &Path, draft_id: &DraftId) -> PathBuf {
    drafts_dir(data_dir).join(format!("{draft_id}.draft"))
}

/// Execute a previously inspected cleanup plan against freshly loaded state.
///
/// **Threading:** performs blocking metadata, deletion, and durable manifest I/O;
/// callers must run it on a background thread. The existing process-wide
/// manifest lock covers latest-state revalidation and the final durable commit,
/// preventing manifest publication from interleaving between those phases.
///
/// # Panics
///
/// Panics if an earlier panic poisoned the process-wide manifest write lock.
#[must_use]
pub fn execute_orphan_cleanup(
    data_dir: &Path,
    plan: DraftOrphanCleanupPlan,
) -> DraftOrphanCleanupOutcome {
    execute_orphan_cleanup_impl(data_dir, plan, DraftOrphanCleanupFaults::default())
}

/// Execute orphan cleanup with one deterministic, test-only failure.
///
/// The injected failure follows the same retention and retry reporting path as
/// a real filesystem error, without relying on permissions that privileged CI
/// users may bypass.
#[cfg(any(test, feature = "property-tests", feature = "test-utils"))]
#[must_use]
pub fn execute_orphan_cleanup_with_fault_for_test(
    data_dir: &Path,
    plan: DraftOrphanCleanupPlan,
    fault: DraftOrphanCleanupFault,
) -> DraftOrphanCleanupOutcome {
    let faults = match fault {
        DraftOrphanCleanupFault::Delete => DraftOrphanCleanupFaults {
            fail_delete: true,
            fail_manifest: false,
        },
        DraftOrphanCleanupFault::Manifest => DraftOrphanCleanupFaults {
            fail_delete: false,
            fail_manifest: true,
        },
    };
    execute_orphan_cleanup_impl(data_dir, plan, faults)
}

/// Shared blocking cleanup implementation used by production and property tests.
///
/// Callers inherit [`execute_orphan_cleanup`]'s background-thread and manifest
/// lock requirements. `faults` is immutable per-invocation test control; the
/// production wrapper always supplies the no-fault default.
fn execute_orphan_cleanup_impl(
    data_dir: &Path,
    plan: DraftOrphanCleanupPlan,
    faults: DraftOrphanCleanupFaults,
) -> DraftOrphanCleanupOutcome {
    let DraftOrphanCleanupPlan {
        missing_body_entries,
        orphan_bodies,
        retained,
        failures,
        has_more_work,
        next_manifest_offset,
        inspected_directory_continuation,
        next_directory_continuation,
        directory_wrapped,
    } = plan;
    let retryable_inspection_failures = !failures.is_empty();
    let mut outcome = DraftOrphanCleanupOutcome {
        retained,
        failures,
        has_more_work: has_more_work || retryable_inspection_failures,
        next_manifest_offset,
        directory_wrapped,
        ..DraftOrphanCleanupOutcome::default()
    };

    let _guard = manifest_write_lock()
        .lock()
        .expect("draft manifest write lock poisoned");
    let mut latest = match load_trusted_manifest_for_cleanup(data_dir) {
        Ok(manifest) => manifest,
        Err(error) => {
            retain_unexecuted_plan(
                data_dir,
                &mut outcome,
                &missing_body_entries,
                &orphan_bodies,
                DraftOrphanCleanupRetentionReason::StatusUncertain,
            );
            outcome.failures.push(error.into());
            outcome.has_more_work = true;
            return outcome;
        }
    };
    // `Some` means the ID is unique; `None` marks ambiguous duplicates that
    // destructive cleanup must preserve.
    let mut latest_by_id = HashMap::<&str, Option<&DraftEntry>>::new();
    for entry in &latest.drafts {
        latest_by_id
            .entry(entry.draft_id.as_str())
            .and_modify(|value| *value = None)
            .or_insert(Some(entry));
    }
    for candidate in orphan_bodies {
        let expected_path = draft_body_path(data_dir, &candidate.draft_id);
        // The latest manifest loaded cleanly above, so the inventory is
        // trusted; the journal core decides from the remaining facts.
        let mut facts = journal_core::CleanupFacts {
            manifest_trusted: true,
            path_matches: candidate.path == expected_path,
            entry: if latest_by_id.contains_key(candidate.draft_id.as_str()) {
                journal_core::CleanupEntryState::Referenced
            } else {
                journal_core::CleanupEntryState::Unreferenced
            },
            write_guard_held: true,
            identity: journal_core::CleanupBodyIdentity::Inspected,
        };
        // Facts known before touching the body already decide most retentions.
        if let journal_core::OrphanBodyDecision::Retain(reason) =
            journal_core::orphan_body_decision(facts)
        {
            if reason == DraftOrphanCleanupRetentionReason::CandidatePathMismatch {
                outcome.has_more_work = true;
            }
            outcome.retained.push(DraftOrphanCleanupRetained {
                draft_id: Some(candidate.draft_id),
                path: candidate.path,
                reason,
            });
            continue;
        }

        // The stable target guard closes the gap between identity validation
        // and deletion. Atomic draft replacement uses the same guard, so either
        // cleanup observes the newer inode or the newer write happens afterward.
        let _body_guard = match fs_write::TargetWriteGuard::acquire(&candidate.path) {
            Ok(guard) => Some(guard),
            Err(error) => {
                facts.write_guard_held = false;
                outcome.failures.push(
                    DraftOrphanCleanupStatusError {
                        path: candidate.path.clone(),
                        detail: error.to_string(),
                    }
                    .into(),
                );
                outcome.has_more_work = true;
                None
            }
        };
        if facts.write_guard_held {
            facts.identity = match fs_metadata::path_status(&candidate.path) {
                Ok(PathStatus::Missing) => journal_core::CleanupBodyIdentity::Missing,
                Ok(PathStatus::File)
                    if fs_metadata::inode(&candidate.path).ok() != Some(candidate.inode) =>
                {
                    journal_core::CleanupBodyIdentity::Changed
                }
                Ok(PathStatus::File) => journal_core::CleanupBodyIdentity::Inspected,
                Ok(PathStatus::Directory | PathStatus::Other) => {
                    journal_core::CleanupBodyIdentity::NotRegularFile
                }
                Err(error) => {
                    outcome.failures.push(
                        DraftOrphanCleanupStatusError {
                            path: candidate.path.clone(),
                            detail: error.to_string(),
                        }
                        .into(),
                    );
                    outcome.has_more_work = true;
                    journal_core::CleanupBodyIdentity::Uncertain
                }
            };
        }
        match journal_core::orphan_body_decision(facts) {
            journal_core::OrphanBodyDecision::AlreadyAbsent => {
                outcome.already_absent_files.push(candidate.path);
            }
            journal_core::OrphanBodyDecision::Retain(reason) => {
                outcome.retained.push(DraftOrphanCleanupRetained {
                    draft_id: Some(candidate.draft_id),
                    path: candidate.path,
                    reason,
                });
            }
            journal_core::OrphanBodyDecision::Delete => match if faults.fail_delete {
                Err(std::io::Error::other(
                    "injected orphan cleanup deletion failure",
                ))
            } else {
                fs_mutate::remove_file_if_exists(&candidate.path)
            } {
                Ok(MutationOutcome::Changed) => outcome.deleted_files.push(candidate.path),
                Ok(MutationOutcome::AlreadyAbsent) => {
                    outcome.already_absent_files.push(candidate.path);
                }
                Err(error) => {
                    outcome.retained.push(DraftOrphanCleanupRetained {
                        draft_id: Some(candidate.draft_id.clone()),
                        path: candidate.path.clone(),
                        reason: DraftOrphanCleanupRetentionReason::DeleteFailed,
                    });
                    outcome.failures.push(
                        DraftOrphanCleanupDeleteError {
                            draft_id: candidate.draft_id,
                            path: candidate.path,
                            detail: error.to_string(),
                        }
                        .into(),
                    );
                    outcome.has_more_work = true;
                }
            },
        }
    }

    let mut pending_manifest_removals = HashMap::new();
    for fingerprint in missing_body_entries {
        let Some(entry) = latest_by_id.get(fingerprint.draft_id.as_str()) else {
            outcome.retained.push(DraftOrphanCleanupRetained {
                draft_id: Some(fingerprint.draft_id.clone()),
                path: draft_body_path(data_dir, &fingerprint.draft_id),
                reason: DraftOrphanCleanupRetentionReason::FingerprintChanged,
            });
            continue;
        };
        let Some(entry) = entry else {
            outcome.retained.push(DraftOrphanCleanupRetained {
                draft_id: Some(fingerprint.draft_id.clone()),
                path: draft_body_path(data_dir, &fingerprint.draft_id),
                reason: DraftOrphanCleanupRetentionReason::DuplicateManifestId,
            });
            continue;
        };
        if !fingerprint.matches(entry) {
            outcome.retained.push(DraftOrphanCleanupRetained {
                draft_id: Some(fingerprint.draft_id.clone()),
                path: draft_body_path(data_dir, &fingerprint.draft_id),
                reason: DraftOrphanCleanupRetentionReason::FingerprintChanged,
            });
            continue;
        }
        let path = draft_body_path(data_dir, &fingerprint.draft_id);
        match fs_metadata::path_status(&path) {
            Ok(PathStatus::Missing) => {
                pending_manifest_removals.insert(fingerprint.draft_id.clone(), fingerprint);
            }
            Ok(PathStatus::File | PathStatus::Directory | PathStatus::Other) => {
                outcome.retained.push(DraftOrphanCleanupRetained {
                    draft_id: Some(fingerprint.draft_id),
                    path,
                    reason: DraftOrphanCleanupRetentionReason::BodyReappeared,
                });
            }
            Err(error) => {
                outcome.retained.push(DraftOrphanCleanupRetained {
                    draft_id: Some(fingerprint.draft_id),
                    path: path.clone(),
                    reason: DraftOrphanCleanupRetentionReason::StatusUncertain,
                });
                outcome.failures.push(
                    DraftOrphanCleanupStatusError {
                        path,
                        detail: error.to_string(),
                    }
                    .into(),
                );
                outcome.has_more_work = true;
            }
        }
    }
    // Release the borrowed manifest index before retaining from the owned
    // manifest below; the explicit drop makes this mutation boundary visible.
    drop(latest_by_id);

    let persisted_continuation_before = latest.cleanup_continuation.clone();
    let continuation_current = persisted_continuation_before == inspected_directory_continuation;
    if continuation_current {
        latest.cleanup_continuation = next_directory_continuation;
    } else {
        outcome.has_more_work = true;
    }
    let continuation_changed = latest.cleanup_continuation != persisted_continuation_before;

    if pending_manifest_removals.is_empty() && !continuation_changed {
        outcome.directory_continuation = latest.cleanup_continuation.clone();
        outcome.latest_persisted_manifest = Some(latest);
        return outcome;
    }

    latest.drafts.retain(|entry| {
        !pending_manifest_removals
            .get(entry.draft_id.as_str())
            .is_some_and(|fingerprint| fingerprint.matches(entry))
    });

    let manifest_result = if faults.fail_manifest {
        Err(RecoveryMetadataError::Write {
            path: manifest_path(data_dir),
            source: std::io::Error::other("injected orphan cleanup manifest commit failure"),
        })
    } else {
        save_manifest_locked(data_dir, &latest)
    };
    match manifest_result {
        Ok(()) => {
            outcome.committed_manifest_removals = pending_manifest_removals.into_values().collect();
            if !outcome.committed_manifest_removals.is_empty()
                && outcome.next_manifest_offset.is_some()
            {
                // Removing the inspected page shifts later entries left; restart
                // the next bounded manifest page instead of skipping that prefix.
                outcome.next_manifest_offset = Some(0);
            }
            outcome.directory_continuation = latest.cleanup_continuation.clone();
            outcome.latest_persisted_manifest = Some(latest);
        }
        Err(error) => {
            for fingerprint in pending_manifest_removals.values() {
                outcome.retained.push(DraftOrphanCleanupRetained {
                    draft_id: Some(fingerprint.draft_id.clone()),
                    path: draft_body_path(data_dir, &fingerprint.draft_id),
                    reason: DraftOrphanCleanupRetentionReason::ManifestCommitFailed,
                });
            }
            outcome.failures.push(
                DraftOrphanCleanupManifestError::Write {
                    path: manifest_path(data_dir),
                    detail: error.to_string(),
                }
                .into(),
            );
            // A post-rename durability error cannot prove which manifest is the
            // latest durable state, so do not label the pre-write snapshot current.
            outcome.latest_persisted_manifest = None;
            outcome.has_more_work = true;
        }
    }
    outcome
}

/// Load only manifest states that are safe inputs to destructive cleanup.
fn load_trusted_manifest_for_cleanup(
    data_dir: &Path,
) -> std::result::Result<DraftManifest, DraftOrphanCleanupManifestError> {
    let load = load_manifest_recovering(data_dir);
    if matches!(
        load.outcome,
        RecoveryLoadOutcome::Loaded | RecoveryLoadOutcome::MissingDefault
    ) && load.diagnostics.is_empty()
        && load
            .value
            .cleanup_continuation
            .as_ref()
            .is_none_or(DraftCleanupContinuation::is_trusted)
    {
        return Ok(load.value);
    }

    let detail = if load
        .value
        .cleanup_continuation
        .as_ref()
        .is_some_and(|continuation| !continuation.is_trusted())
    {
        "persisted cleanup continuation was not trusted".to_string()
    } else if load.diagnostics.is_empty() {
        format!("recovery outcome {:?} was not trusted", load.outcome)
    } else {
        load.diagnostics
            .iter()
            .map(RecoveryDiagnostic::summary)
            .collect::<Vec<_>>()
            .join("; ")
    };
    Err(DraftOrphanCleanupManifestError::Load {
        path: manifest_path(data_dir),
        detail,
    })
}

/// Preserve every unexecuted candidate when latest manifest state is untrusted.
fn retain_unexecuted_plan(
    data_dir: &Path,
    outcome: &mut DraftOrphanCleanupOutcome,
    fingerprints: &[DraftEntryFingerprint],
    bodies: &[DraftOrphanBodyCandidate],
    reason: DraftOrphanCleanupRetentionReason,
) {
    outcome.retained.extend(
        fingerprints
            .iter()
            .map(|fingerprint| DraftOrphanCleanupRetained {
                draft_id: Some(fingerprint.draft_id.clone()),
                path: draft_body_path(data_dir, &fingerprint.draft_id),
                reason,
            }),
    );
    outcome
        .retained
        .extend(bodies.iter().map(|candidate| DraftOrphanCleanupRetained {
            draft_id: Some(candidate.draft_id.clone()),
            path: candidate.path.clone(),
            reason,
        }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filesystem::fixture;
    use lushtext_model::persistence::draft::{DraftEntry, FileDraftRestoreResolution};
    use lushtext_model::persistence::session::{SessionData, SessionTab};
    use lushtext_model::values::{FileTimestamp, LineIndex};
    use tempfile::TempDir;

    fn file_entry_with_backing(
        id: impl AsRef<str>,
        path: &Path,
        backing_freshness: BackingFreshness,
    ) -> DraftEntry {
        DraftEntry::file_backed(id.as_ref(), path, backing_freshness, UnixSecs::new(1))
    }

    fn file_entry(
        id: impl AsRef<str>,
        path: &Path,
        verified_mtime_secs: Option<UnixSecs>,
    ) -> DraftEntry {
        let backing = match verified_mtime_secs {
            Some(secs) => BackingFreshness::Verified {
                mtime: FileTimestamp::new(secs, 0),
                byte_size: Bytes::from_bytes(0),
                file_identity: None,
                backing_sha256: None,
            },
            None => BackingFreshness::UnknownAtSave,
        };
        file_entry_with_backing(id, path, backing)
    }

    fn session_tab(path: &Path) -> SessionTab {
        SessionTab {
            path: Some(path.to_path_buf()),
            draft_id: None,
            cursor_line: LineIndex::new(0),
            cursor_col: 0,
            scroll_line: 0,
            pinned: false,
        }
    }

    fn draft_path(data_dir: &Path, draft_id: impl std::fmt::Display) -> PathBuf {
        drafts_dir(data_dir).join(format!("{draft_id}.draft"))
    }

    #[test]
    fn draft_policy_constants_are_stable() {
        assert_eq!(manifest_file_name(), "manifest.json");
        assert_eq!(MAX_AUTOMATIC_DRAFT_BYTES, 64 * 1024 * 1024);
        assert_eq!(MAX_EAGER_DRAFT_PRELOAD_BYTES, 64 * 1024 * 1024);
        assert_eq!(MAX_MANIFEST_REPAIR_DRAFT_SCAN, 2048);
        assert_eq!(MAX_MANIFEST_REPAIR_PAGE_ENTRIES, 256);
        assert_eq!(MAX_MANIFEST_REPAIR_METADATA_BYTES, 512 * 1024);
        assert_eq!(MAX_MANIFEST_REPAIR_DIAGNOSTICS, 4);
        assert_eq!(MAX_ORPHAN_CLEANUP_DRAFT_SCAN, 2048);
    }

    #[test]
    fn draft_id_for_path_is_deterministic() {
        let path = Path::new("/home/user/project/src/main.rs");
        let id1 = draft_id_for_path(path);
        let id2 = draft_id_for_path(path);
        assert_eq!(id1, id2);
        assert_eq!(id1.as_str().len(), 32);
        assert_eq!(id1.as_str(), stable_path_hash(path));
    }

    #[test]
    fn draft_id_differs_for_different_paths() {
        let id1 = draft_id_for_path(Path::new("/a.rs"));
        let id2 = draft_id_for_path(Path::new("/b.rs"));
        assert_ne!(id1, id2);
    }

    #[test]
    fn draft_id_for_untitled_format() {
        let id = draft_id_for_untitled(42);
        assert!(id.as_str().starts_with("untitled-"));
        assert_eq!(id.as_str().len(), "untitled-".len() + 16);
    }

    #[test]
    fn new_untitled_draft_ids_are_distinct_from_legacy_startup_ids() {
        let first = new_untitled_draft_id();
        let second = new_untitled_draft_id();

        assert!(first.as_str().starts_with("untitled-"));
        assert_ne!(first, second);
        assert_ne!(first, draft_id_for_untitled(0));
        assert_ne!(second, draft_id_for_untitled(0));
    }

    #[test]
    fn write_and_read_draft_roundtrip() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let id = DraftId::from("abc123");
        let content = "fn main() {\n    println!(\"hello\");\n}\n";
        super::fixture::write_body(dir.path(), &id, content)
            .expect("expected operation to succeed");
        let read = read_draft(dir.path(), &id).expect("expected operation to succeed");
        assert_eq!(read, Some(content.to_string()));
    }

    #[test]
    fn draft_write_waits_for_the_orphan_cleanup_target_guard() {
        let dir = TempDir::new().expect("draft guard tempdir");
        let guarded = DraftId::from("guarded");
        super::fixture::write_body(dir.path(), &guarded, "old body").expect("seed guarded draft");
        let path = draft_path(dir.path(), &guarded);
        let guard = fs_write::TargetWriteGuard::acquire(&path).expect("hold cleanup guard");
        let data_dir = dir.path().to_path_buf();
        let guarded_thread = guarded.clone();
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (finished_tx, finished_rx) = std::sync::mpsc::channel();

        let writer = std::thread::spawn(move || {
            started_tx.send(()).expect("signal writer start");
            let result = super::fixture::write_body(&data_dir, &guarded_thread, "new body");
            finished_tx.send(result).expect("signal writer completion");
        });
        started_rx.recv().expect("writer started");
        assert!(
            finished_rx
                .recv_timeout(std::time::Duration::from_millis(100))
                .is_err(),
            "draft autosave must wait while orphan cleanup owns the target guard",
        );

        drop(guard);
        finished_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("writer resumed after guard release")
            .expect("guarded draft write succeeds");
        writer.join().expect("writer thread joins");
        assert_eq!(
            read_draft(dir.path(), &guarded).expect("read guarded body"),
            Some("new body".to_string())
        );
    }

    #[test]
    fn read_draft_missing_returns_none() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let result = read_draft(dir.path(), &DraftId::from("nonexistent"))
            .expect("expected operation to succeed");
        assert_eq!(result, None);
    }

    #[test]
    fn delete_draft_file_removes_file() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let id = DraftId::from("abc123");
        super::fixture::write_body(dir.path(), &id, "content")
            .expect("expected operation to succeed");
        delete_draft_file(dir.path(), &id).expect("expected operation to succeed");
        let result = read_draft(dir.path(), &id).expect("expected operation to succeed");
        assert_eq!(result, None);
    }

    #[test]
    fn delete_draft_file_missing_is_noop() {
        let dir = TempDir::new().expect("expected operation to succeed");
        delete_draft_file(dir.path(), &DraftId::from("nonexistent"))
            .expect("expected operation to succeed");
    }

    #[test]
    fn read_draft_reports_non_file_errors() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let path = drafts_dir(dir.path()).join("blocked.draft");
        fixture::create_dir_all(&path);

        let error = read_draft(dir.path(), &DraftId::from("blocked"))
            .expect_err("directory draft should fail");
        assert!(matches!(error, DraftReadError::Read { .. }));
        assert!(
            error.to_string().contains("failed to read draft"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn delete_draft_file_reports_non_file_errors() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let path = drafts_dir(dir.path()).join("blocked.draft");
        fixture::create_dir_all(&path);

        let error = delete_draft_file(dir.path(), &DraftId::from("blocked"))
            .expect_err("directory draft should fail");
        assert!(matches!(error, DraftDeleteError::Delete { .. }));
        assert!(
            error.to_string().contains("failed to delete draft"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn write_and_preserve_draft_return_structured_errors_on_blocked_dirs() {
        let dir = TempDir::new().expect("tempdir");
        fixture::write_text(&drafts_dir(dir.path()), "not a directory");
        let write_err =
            super::fixture::write_body(dir.path(), &DraftId::from("blocked"), "content")
                .expect_err("file blocking drafts dir should fail");
        assert!(matches!(write_err, DraftBodyWriteError::CreateDir { .. }));

        let dir2 = TempDir::new().expect("tempdir");
        super::fixture::write_body(dir2.path(), &DraftId::from("stale-id"), "edits")
            .expect("seed body");
        fixture::write_text(&set_aside_dir(dir2.path()), "not a directory");
        let entry = DraftEntry::file_backed(
            "stale-id".to_string(),
            dir2.path().join("notes.txt"),
            BackingFreshness::UnknownAtSave,
            UnixSecs::new(2),
        );
        let preserve_err = preserve_stale_draft_body(dir2.path(), &entry)
            .expect_err("file blocking set-aside dir should fail");
        assert!(matches!(
            preserve_err,
            PreserveStaleDraftError::SetAside(DraftSetAsideError::CreateDir { .. })
        ));
    }

    #[test]
    fn manifest_save_and_load_roundtrip() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let manifest = DraftManifest {
            drafts: vec![DraftEntry::file_backed(
                "abc",
                PathBuf::from("/a.rs"),
                BackingFreshness::Verified {
                    mtime: FileTimestamp::new(UnixSecs::new(1000), 123),
                    byte_size: Bytes::from_bytes(55),
                    file_identity: None,
                    backing_sha256: None,
                },
                UnixSecs::new(2000),
            )],
            cleanup_continuation: None,
        };
        save_manifest(dir.path(), &manifest).expect("expected operation to succeed");
        let text = fixture::read_text(&manifest_path(dir.path()));
        assert!(text.contains(r#""kind": "dev.cominotti.lushtext.draft-manifest""#));
        let loaded = load_manifest(dir.path()).expect("expected operation to succeed");
        assert_eq!(loaded, manifest);
    }

    #[test]
    fn load_manifest_missing_returns_default() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let manifest = load_manifest(dir.path()).expect("expected operation to succeed");
        assert_eq!(manifest, DraftManifest::default());
    }

    #[test]
    fn load_manifest_recovering_preserves_pre_public_manifest() {
        let dir = TempDir::new().expect("expected operation to succeed");
        fixture::create_dir_all(&drafts_dir(dir.path()));
        fixture::write_text(&manifest_path(dir.path()), r#"{"drafts":[]}"#);

        let load = load_manifest_recovering(dir.path());

        assert!(load.value.drafts.is_empty());
        assert!(matches!(
            load.diagnostics[0].problem,
            crate::persistence::recovery_metadata::RecoveryProblem::UnsupportedFormat { .. }
        ));
        assert!(load.replacement_allowed());
    }

    #[test]
    fn loaded_manifest_reconciles_bodies_omitted_by_an_older_repair() {
        let dir = TempDir::new().expect("expected operation to succeed");
        super::fixture::write_body(
            dir.path(),
            &DraftId::from("untitled-orphan"),
            "orphan content",
        )
        .expect("write orphan draft");
        let manifest = DraftManifest {
            drafts: vec![DraftEntry::untitled("manifest-entry", UnixSecs::new(1))],
            cleanup_continuation: None,
        };
        save_manifest(dir.path(), &manifest).expect("save manifest");

        let cancel = AtomicBool::new(false);
        let load = load_manifest_for_restore(dir.path(), &SessionData::default(), &cancel);

        assert_eq!(load.load.outcome, RecoveryLoadOutcome::Partial);
        assert_eq!(load.load.value.drafts.len(), 2);
        assert!(
            load.load
                .value
                .find_by_id(&DraftId::from("manifest-entry"))
                .is_some()
        );
        assert!(
            load.load
                .value
                .find_by_id(&DraftId::from("untitled-orphan"))
                .is_some()
        );
        assert!(!load.load.diagnostics.is_empty());
        assert_eq!(load.authority, DraftManifestAuthority::TRUSTED);
        assert_eq!(
            load_manifest(dir.path())
                .expect("load reconciled manifest")
                .drafts
                .len(),
            2
        );
    }

    #[test]
    fn manifest_repair_reaches_terminal_inventory_across_multiple_pages() {
        let dir = TempDir::new().expect("multi-page repair tempdir");
        fixture::create_dir_all(&drafts_dir(dir.path()));
        for index in 0..5 {
            fixture::write_text(
                &draft_path(dir.path(), format!("untitled-page-{index}")),
                "body",
            );
        }
        let cancel = AtomicBool::new(false);
        let load = load_manifest_for_restore_with_persist(
            dir.path(),
            &SessionData::default(),
            &cancel,
            DraftManifestRepairPolicy {
                page_entries: 2,
                max_entries: 8,
                max_metadata_bytes: Bytes::from_usize_saturating(
                    MAX_MANIFEST_REPAIR_METADATA_BYTES,
                ),
            },
            save_manifest,
        );

        assert_eq!(load.authority, DraftManifestAuthority::TRUSTED);
        assert_eq!(load.repair_metrics.pages_scanned, 3);
        assert_eq!(load.repair_metrics.raw_entries_visited, 5);
        assert_eq!(load.repair_metrics.entries_scanned, 5);
        assert_eq!(load.repair_metrics.manifest_entries_retained, 5);
        assert!(load.repair_metrics.reached_terminal_inventory);
        assert_eq!(load.load.value.drafts.len(), 5);
        assert_eq!(
            load_manifest(dir.path()).expect("repaired manifest is durable"),
            load.load.value
        );
    }

    #[test]
    fn manifest_repair_raw_visit_cap_is_one_pass_and_non_authoritative() {
        let dir = TempDir::new().expect("bounded repair tempdir");
        for index in 0..6 {
            super::fixture::write_body(
                dir.path(),
                &DraftId::from(format!("untitled-bounded-{index}")),
                "body",
            )
            .expect("write bounded body");
        }
        let cancel = AtomicBool::new(false);
        let load = load_manifest_for_restore_with_persist(
            dir.path(),
            &SessionData::default(),
            &cancel,
            DraftManifestRepairPolicy {
                page_entries: 2,
                max_entries: 3,
                max_metadata_bytes: Bytes::from_usize_saturating(
                    MAX_MANIFEST_REPAIR_METADATA_BYTES,
                ),
            },
            save_manifest,
        );

        assert_eq!(
            load.authority,
            DraftManifestAuthority::Untrusted(DraftManifestCompleteness::Partial)
        );
        assert!(!load.authority.is_trusted());
        assert_eq!(load.repair_metrics.raw_entries_visited, 4);
        assert_eq!(load.repair_metrics.entries_scanned, 4);
        assert_eq!(load.repair_metrics.manifest_entries_retained, 3);
        assert_eq!(load.repair_metrics.pages_scanned, 2);
        assert!(!load.repair_metrics.reached_terminal_inventory);
        assert!(!fixture::exists(&manifest_path(dir.path())));
        for index in 0..6 {
            assert!(fixture::exists(&draft_path(
                dir.path(),
                format!("untitled-bounded-{index}")
            )));
        }
    }

    #[test]
    fn manifest_repair_rejects_an_over_limit_candidate_without_truncating_it() {
        let dir = TempDir::new().expect("over-limit manifest tempdir");
        let manifest = DraftManifest {
            drafts: (0..4)
                .map(|index| {
                    DraftEntry::untitled(format!("untitled-candidate-{index}"), UnixSecs::new(1))
                })
                .collect(),
            cleanup_continuation: None,
        };
        save_manifest(dir.path(), &manifest).expect("save over-limit manifest");
        let cancel = AtomicBool::new(false);

        let load = load_manifest_for_restore_with_persist(
            dir.path(),
            &SessionData::default(),
            &cancel,
            DraftManifestRepairPolicy {
                page_entries: 2,
                max_entries: 3,
                max_metadata_bytes: Bytes::from_usize_saturating(
                    MAX_MANIFEST_REPAIR_METADATA_BYTES,
                ),
            },
            save_manifest,
        );

        assert_eq!(
            load.authority,
            DraftManifestAuthority::Untrusted(DraftManifestCompleteness::Partial)
        );
        assert!(!load.authority.is_trusted());
        assert_eq!(load.repair_metrics.manifest_entries_retained, 4);
        assert_eq!(load.load.value, manifest);
        assert_eq!(
            load_manifest(dir.path()).expect("preserved over-limit manifest"),
            manifest
        );
    }

    #[test]
    fn manifest_repair_scan_failure_is_failed_and_non_authoritative() {
        let dir = TempDir::new().expect("failed repair tempdir");
        fixture::write_text(&drafts_dir(dir.path()), "not a directory");
        let cancel = AtomicBool::new(false);

        let load = load_manifest_for_restore(dir.path(), &SessionData::default(), &cancel);

        assert_eq!(
            load.authority,
            DraftManifestAuthority::Untrusted(DraftManifestCompleteness::Failed)
        );
        assert!(!load.authority.is_trusted());
        assert!(!load.repair_metrics.reached_terminal_inventory);
    }

    #[test]
    fn manifest_repair_ambiguity_preserves_body_without_writing_subset() {
        let dir = TempDir::new().expect("ambiguous repair tempdir");
        // A non-regular `*.draft` entry is still ambiguous: it can be neither
        // attributed nor moved aside as a body.
        fixture::create_dir_all(&draft_path(dir.path(), "abcdef0123456789"));
        let cancel = AtomicBool::new(false);

        let load = load_manifest_for_restore(dir.path(), &SessionData::default(), &cancel);

        assert_eq!(
            load.authority,
            DraftManifestAuthority::Untrusted(DraftManifestCompleteness::Partial)
        );
        assert!(!load.authority.is_trusted());
        assert_eq!(load.repair_metrics.draft_bodies_seen, 1);
        assert!(load.repair_metrics.reached_terminal_inventory);
        assert!(!fixture::exists(&manifest_path(dir.path())));
        assert!(fixture::exists(&draft_path(dir.path(), "abcdef0123456789")));
    }

    #[test]
    fn manifest_repair_metadata_cap_preserves_every_body() {
        let dir = TempDir::new().expect("metadata cap tempdir");
        super::fixture::write_body(dir.path(), &DraftId::from("untitled-metadata-a"), "a")
            .expect("write first body");
        super::fixture::write_body(dir.path(), &DraftId::from("untitled-metadata-b"), "b")
            .expect("write second body");
        let cancel = AtomicBool::new(false);
        let load = load_manifest_for_restore_with_persist(
            dir.path(),
            &SessionData::default(),
            &cancel,
            DraftManifestRepairPolicy {
                page_entries: 2,
                max_entries: 8,
                max_metadata_bytes: Bytes::from_usize_saturating(
                    MANIFEST_REPAIR_ENTRY_OVERHEAD_BYTES + 4,
                ),
            },
            save_manifest,
        );

        assert_eq!(
            load.authority,
            DraftManifestAuthority::Untrusted(DraftManifestCompleteness::Partial)
        );
        assert!(!load.authority.is_trusted());
        assert!(!fixture::exists(&manifest_path(dir.path())));
        assert!(fixture::exists(&draft_path(
            dir.path(),
            "untitled-metadata-a"
        )));
        assert!(fixture::exists(&draft_path(
            dir.path(),
            "untitled-metadata-b"
        )));
    }

    #[test]
    fn failed_repair_write_stays_untrusted_until_later_reconciliation() {
        let dir = TempDir::new().expect("repair write failure tempdir");
        super::fixture::write_body(dir.path(), &DraftId::from("untitled-retry"), "retry body")
            .expect("write retry body");
        let cancel = AtomicBool::new(false);
        let failed = load_manifest_for_restore_with_persist(
            dir.path(),
            &SessionData::default(),
            &cancel,
            DraftManifestRepairPolicy::DEFAULT,
            |_, _| {
                Err(RecoveryMetadataError::Write {
                    path: PathBuf::from("manifest.json"),
                    source: std::io::Error::other("injected repair persistence failure"),
                })
            },
        );

        assert_eq!(
            failed.authority,
            DraftManifestAuthority::Untrusted(DraftManifestCompleteness::Complete)
        );
        assert!(!failed.authority.is_trusted());
        assert!(!fixture::exists(&manifest_path(dir.path())));
        assert!(fixture::exists(&draft_path(dir.path(), "untitled-retry")));

        let recovered = load_restore_state(dir.path());
        assert!(recovered.manifest_authority.is_trusted());
        assert!(
            recovered
                .manifest
                .find_by_id(&DraftId::from("untitled-retry"))
                .is_some()
        );
        assert!(fixture::exists(&draft_path(
            dir.path(),
            DraftId::from("untitled-retry")
        )));
    }

    #[test]
    fn manifest_update_cannot_publish_subset_while_ambiguous_body_survives() {
        let dir = TempDir::new().expect("untrusted update tempdir");
        fixture::create_dir_all(&draft_path(dir.path(), DraftId::from("abcdef0123456789")));
        super::fixture::write_body(dir.path(), &DraftId::from("untitled-new"), "new body")
            .expect("write new body");
        let new_entry = DraftEntry::untitled("untitled-new", UnixSecs::new(7));

        let error = update_manifest(
            dir.path(),
            &SessionData::default(),
            DraftManifestAuthority::default(),
            |manifest| manifest.upsert(new_entry.clone()),
        )
        .expect_err("partial inventory must reject manifest replacement");

        assert!(error.to_string().contains("remains untrusted"));
        assert!(!fixture::exists(&manifest_path(dir.path())));
        assert!(fixture::exists(&draft_path(
            dir.path(),
            DraftId::from("abcdef0123456789")
        )));
        assert!(fixture::exists(&draft_path(
            dir.path(),
            DraftId::from("untitled-new")
        )));

        fixture::remove_dir_all(&draft_path(dir.path(), DraftId::from("abcdef0123456789")));
        let commit = update_manifest(
            dir.path(),
            &SessionData::default(),
            DraftManifestAuthority::default(),
            |manifest| manifest.upsert(new_entry.clone()),
        )
        .expect("later complete reconciliation may commit");
        assert!(commit.authority.is_trusted());
        assert_eq!(
            commit.manifest.find_by_id(&DraftId::from("untitled-new")),
            Some(&new_entry)
        );
    }

    #[test]
    fn explicit_untitled_removal_is_not_reconstructed_after_body_delete_failure() {
        let dir = TempDir::new().expect("untitled removal retry tempdir");
        let draft_id = DraftId::from("untitled-delete-retry");
        super::fixture::write_body(dir.path(), &draft_id, "retained retry body")
            .expect("write retry body");
        let session = SessionData {
            tabs: vec![lushtext_model::persistence::session::SessionTab {
                path: None,
                draft_id: Some(draft_id.clone()),
                cursor_line: LineIndex::new(0),
                cursor_col: 0,
                scroll_line: 0,
                pinned: false,
            }],
            active_tab_index: Some(0),
        };

        let commit = remove_manifest_entry(
            dir.path(),
            &session,
            DraftManifestAuthority::default(),
            &draft_id,
        )
        .expect("explicit untitled removal remains trusted");

        assert!(commit.manifest.find_by_id(&draft_id).is_none());
        assert!(fixture::exists(&draft_path(dir.path(), &draft_id)));
    }

    #[test]
    fn explicit_file_backed_removal_is_not_ambiguous_after_body_delete_failure() {
        let dir = TempDir::new().expect("file-backed removal retry tempdir");
        let path = dir.path().join("file-backed.txt");
        fixture::write_text(&path, "disk body\n");
        let draft_id = draft_id_for_path(&path);
        super::fixture::write_body(dir.path(), &draft_id, "retained retry body")
            .expect("write retry body");
        let session = SessionData {
            tabs: vec![lushtext_model::persistence::session::SessionTab {
                path: Some(path),
                draft_id: None,
                cursor_line: LineIndex::new(0),
                cursor_col: 0,
                scroll_line: 0,
                pinned: false,
            }],
            active_tab_index: Some(0),
        };

        let commit = remove_manifest_entry(
            dir.path(),
            &session,
            DraftManifestAuthority::default(),
            &draft_id,
        )
        .expect("explicit file-backed removal remains trusted");

        assert!(commit.manifest.find_by_id(&draft_id).is_none());
        assert!(fixture::exists(&draft_path(dir.path(), &draft_id)));
    }

    #[test]
    fn unattributable_body_outside_a_loaded_manifest_is_set_aside_not_wedging_startup() {
        let dir = TempDir::new().expect("legacy subset tempdir");
        save_manifest(dir.path(), &DraftManifest::default()).expect("seed legacy subset");
        super::fixture::write_body(
            dir.path(),
            &DraftId::from("abcdef0123456789"),
            "omitted body",
        )
        .expect("write body omitted by legacy repair");

        for _ in 0..2 {
            let restored = load_restore_state(dir.path());
            assert!(restored.manifest_authority.is_trusted());
            assert!(!fixture::exists(&draft_path(
                dir.path(),
                DraftId::from("abcdef0123456789")
            )));
            assert!(
                load_manifest(dir.path())
                    .expect("manifest remains readable")
                    .drafts
                    .is_empty()
            );
        }
        let set_aside = fixture::entry_names(&set_aside_dir(dir.path()));
        assert_eq!(set_aside.len(), 1, "the body is preserved exactly once");
        fixture::assert_text(
            &set_aside_dir(dir.path()).join(&set_aside[0]),
            "omitted body",
        );
    }

    /// Rollback safety: the set-aside area is a subdirectory with no `.draft`
    /// extension, so this build's inventory (and an older build's, which shares
    /// this classification) neither counts it as a body nor treats it as
    /// ambiguous, and orphan cleanup only ever retains it.
    #[test]
    fn set_aside_area_is_invisible_to_inventory_and_orphan_cleanup() {
        let dir = TempDir::new().expect("set-aside tempdir");
        save_manifest(dir.path(), &DraftManifest::default()).expect("seed manifest");
        fixture::create_dir_all(&set_aside_dir(dir.path()));
        fixture::write_text(
            &set_aside_dir(dir.path()).join("abcdef0123456789.1.draft"),
            "kept aside",
        );
        assert_eq!(draft_id_from_draft_file_name("set-aside"), None);

        let restored = load_restore_state(dir.path());
        assert!(restored.manifest_authority.is_trusted());
        assert_eq!(restored.manifest_repair_metrics.draft_bodies_seen, 0);

        let plan = inspect_orphan_cleanup(dir.path(), &restored.manifest).expect("inspect");
        assert!(plan.orphan_bodies.is_empty());
        let outcome = execute_orphan_cleanup(dir.path(), plan);
        assert!(outcome.deleted_files.is_empty());
        fixture::assert_text(
            &set_aside_dir(dir.path()).join("abcdef0123456789.1.draft"),
            "kept aside",
        );
    }

    #[test]
    fn registration_is_trusted_when_complete_and_additive_while_the_journal_is_untrusted() {
        let dir = TempDir::new().expect("registration tempdir");
        let first = DraftEntry::untitled("untitled-first", UnixSecs::new(1));
        let registration = register_draft_entries(
            dir.path(),
            &SessionData::default(),
            DraftManifestAuthority::TRUSTED,
            std::slice::from_ref(&first),
        )
        .expect("register in a clean journal");
        assert!(matches!(
            registration,
            DraftRegistration::Committed { ref commit, .. } if commit.authority.is_trusted()
        ));

        // A non-regular `*.draft` entry keeps the inventory partial; the new id
        // is still registered before its body, without granting trust, and the
        // existing entry is not overwritten.
        fixture::create_dir_all(&draft_path(dir.path(), DraftId::from("abcdef0123456789")));
        let second = DraftEntry::untitled("untitled-second", first.saved_at_secs);
        let overwrite = DraftEntry::untitled(first.draft_id.clone(), UnixSecs::new(99));
        let registration = register_draft_entries(
            dir.path(),
            &SessionData::default(),
            DraftManifestAuthority::TRUSTED,
            &[second.clone(), overwrite],
        )
        .expect("additive registration");
        assert!(matches!(
            registration,
            DraftRegistration::Additive { authority, .. } if !authority.is_trusted()
        ));
        let persisted = load_manifest(dir.path()).expect("load manifest");
        assert_eq!(
            persisted.find_by_id(&DraftId::from("untitled-second")),
            Some(&second)
        );
        assert_eq!(
            persisted.find_by_id(&DraftId::from("untitled-first")),
            Some(&first)
        );
    }

    #[test]
    fn set_aside_listing_names_the_original_file_when_the_session_still_does() {
        let dir = TempDir::new().expect("set-aside listing tempdir");
        let file = dir.path().join("notes.md");
        let draft_id = draft_id_for_path(&file);
        super::fixture::write_body(dir.path(), &draft_id, "kept").expect("body");
        set_aside::keep_copy(dir.path(), &draft_id, UnixSecs::new(11)).expect("copy aside");
        let untitled_id = DraftId::from("untitled-00000000000000aa");
        super::fixture::write_body(dir.path(), &untitled_id, "untitled").expect("body");
        set_aside::keep_copy(dir.path(), &untitled_id, UnixSecs::new(12)).expect("copy aside");
        session_service::save(
            dir.path(),
            &SessionData {
                tabs: vec![SessionTab {
                    path: Some(file.clone()),
                    draft_id: None,
                    cursor_line: LineIndex::new(0),
                    cursor_col: 0,
                    scroll_line: 0,
                    pinned: false,
                }],
                ..SessionData::default()
            },
        )
        .expect("session");

        let listed = list_set_aside_drafts(dir.path()).expect("list").drafts;

        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].origin, SetAsideOrigin::Untitled);
        assert_eq!(listed[1].origin, SetAsideOrigin::File(file));
    }

    #[test]
    fn set_aside_copy_keeps_the_journal_body_in_place() {
        let dir = TempDir::new().expect("set-aside copy tempdir");
        let id = DraftId::from("abcdef0123456789");
        super::fixture::write_body(dir.path(), &id, "kept twice").expect("write body");

        let target = set_aside::keep_copy(dir.path(), &id, UnixSecs::new(7)).expect("copy aside");

        fixture::assert_text(&target, "kept twice");
        assert_eq!(
            read_draft(dir.path(), &id).expect("read body"),
            Some("kept twice".to_string()),
            "retiring the journal body stays the journal's job"
        );
        // A second copy for the same id and stamp is not duplicated.
        assert_eq!(
            set_aside::keep_copy(dir.path(), &id, UnixSecs::new(7)).expect("dedupe"),
            target
        );
        assert_eq!(fixture::entry_names(&set_aside_dir(dir.path())).len(), 1);
    }

    #[test]
    fn same_second_external_edit_is_detected_as_stale() {
        let dir = TempDir::new().expect("same-second stale tempdir");
        let path = dir.path().join("notes.md");
        fixture::write_text(&path, "v1");
        let t0 = std::time::UNIX_EPOCH
            + std::time::Duration::from_secs(1_700_000_000)
            + std::time::Duration::from_millis(100);
        fixture::set_modified(&path, t0);
        let draft_id = draft_id_for_path(&path);
        super::fixture::write_body(dir.path(), &draft_id, "unsaved draft").expect("write body");
        let entry = file_entry_with_backing(&draft_id, &path, capture_backing_freshness(&path));

        // External edit within the exact same whole second (1_700_000_000s + 500ms).
        fixture::write_text(&path, "v2");
        let t1 = std::time::UNIX_EPOCH
            + std::time::Duration::from_secs(1_700_000_000)
            + std::time::Duration::from_millis(500);
        fixture::set_modified(&path, t1);

        let resolution = resolve_file_draft_restore(dir.path(), &entry).expect("resolve");
        assert_eq!(
            resolution,
            FileDraftRestoreResolution::Skip(FileDraftRestoreSkip::Stale),
            "same-second external edit must be classified as Stale"
        );
    }

    #[test]
    fn portal_identity_drift_with_identical_digest_restores_fresh() {
        let dir = TempDir::new().expect("portal drift tempdir");
        let path = dir.path().join("notes.md");
        fixture::write_text(&path, "unchanged backing bytes");
        let t0 = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        fixture::set_modified(&path, t0);
        let draft_id = draft_id_for_path(&path);
        super::fixture::write_body(dir.path(), &draft_id, "unsaved draft").expect("write body");
        let captured = match capture_backing_freshness(&path) {
            BackingFreshness::Verified {
                mtime,
                byte_size,
                file_identity: _,
                backing_sha256,
            } => BackingFreshness::Verified {
                mtime,
                byte_size,
                // Simulate a synthetic FUSE/portal `(dev, ino)` remount difference.
                file_identity: Some(lushtext_model::values::FileIdentity {
                    device: u64::MAX - 1,
                    inode: u64::MAX - 2,
                }),
                backing_sha256,
            },
            other => panic!("expected Verified freshness, got {other:?}"),
        };
        let entry = file_entry_with_backing(&draft_id, &path, captured);

        let resolution = resolve_file_draft_restore(dir.path(), &entry).expect("resolve");
        assert_eq!(
            resolution,
            FileDraftRestoreResolution::restore("unsaved draft".to_string()),
            "portal identity drift with identical backing SHA-256 must still restore"
        );
    }

    #[test]
    fn registration_keeps_an_older_body_before_its_id_is_overwritten() {
        let dir = TempDir::new().expect("registration preserve tempdir");
        let path = dir.path().join("notes.md");
        fixture::write_text(&path, "disk");
        let draft_id = draft_id_for_path(&path);
        super::fixture::write_body(dir.path(), &draft_id, "edits from an earlier session")
            .expect("write body");
        save_manifest(
            dir.path(),
            &DraftManifest {
                drafts: vec![file_entry(&draft_id, &path, Some(UnixSecs::new(1)))],
                cleanup_continuation: None,
            },
        )
        .expect("seed stale entry");
        let fresh = DraftEntry::file_backed(
            draft_id,
            &path,
            capture_backing_freshness(&path),
            UnixSecs::new(9),
        );

        register_draft_entries(
            dir.path(),
            &SessionData::default(),
            DraftManifestAuthority::TRUSTED,
            std::slice::from_ref(&fresh),
        )
        .expect("register");

        let names = fixture::entry_names(&set_aside_dir(dir.path()));
        assert_eq!(
            names.len(),
            1,
            "the older body is kept before any overwrite"
        );
        fixture::assert_text(
            &set_aside_dir(dir.path()).join(&names[0]),
            "edits from an earlier session",
        );
    }

    #[test]
    fn registration_does_not_skip_preservation_when_initial_manifest_read_fails() {
        let dir = TempDir::new().expect("registration unreadable manifest tempdir");
        let path = dir.path().join("notes.md");
        fixture::write_text(&path, "disk");
        fixture::set_modified(
            &path,
            std::time::UNIX_EPOCH + std::time::Duration::from_secs(10),
        );
        let draft_id = draft_id_for_path(&path);
        super::fixture::write_body(dir.path(), &draft_id, "older stale edits").expect("write body");
        save_manifest(
            dir.path(),
            &DraftManifest {
                drafts: vec![file_entry(&draft_id, &path, Some(UnixSecs::new(1)))],
                cleanup_continuation: None,
            },
        )
        .expect("seed stale entry");
        let fresh = DraftEntry::file_backed(
            draft_id,
            &path,
            capture_backing_freshness(&path),
            UnixSecs::new(9),
        );

        let plan = crate::filesystem::backend_tap::TapPlan::record().inject(
            crate::filesystem::backend_tap::Address::ScopeWide { call: 0 },
            crate::filesystem::backend_tap::Injected::FAIL,
        );
        let guard = crate::filesystem::backend_tap::install(plan);
        let result = register_draft_entries(
            dir.path(),
            &SessionData::default(),
            DraftManifestAuthority::TRUSTED,
            std::slice::from_ref(&fresh),
        );
        let _trace = guard.finish();

        assert!(
            result.is_err(),
            "registration must fail rather than skip set-aside preservation when the manifest read fails"
        );
        assert!(
            !fixture::exists(&set_aside_dir(dir.path()))
                || fixture::entry_names(&set_aside_dir(dir.path())).is_empty()
        );
    }

    #[test]
    fn registration_does_not_retry_as_additive_when_complete_manifest_save_fails() {
        let dir = TempDir::new().expect("registration sync fail tempdir");
        let path = dir.path().join("notes.md");
        fixture::write_text(&path, "disk");
        let entry = DraftEntry::file_backed(
            draft_id_for_path(&path),
            path.clone(),
            capture_backing_freshness(&path),
            UnixSecs::new(5),
        );

        let plan = crate::filesystem::backend_tap::TapPlan::record().inject(
            crate::filesystem::backend_tap::Address::Destination {
                kind: crate::filesystem::backend_tap::ProtocolKind::Write,
                destination: manifest_path(dir.path()),
                action: "SyncDir",
                call: 0,
            },
            crate::filesystem::backend_tap::Injected::FAIL,
        );
        let guard = crate::filesystem::backend_tap::install(plan);
        let result = register_draft_entries(
            dir.path(),
            &SessionData::default(),
            DraftManifestAuthority::TRUSTED,
            std::slice::from_ref(&entry),
        );
        let _trace = guard.finish();

        let err = result
            .expect_err("failed SyncDir on complete commit must return Err, not retry as Additive");
        assert!(!err.authority().is_trusted());
    }

    #[test]
    fn set_aside_copy_of_a_changed_body_under_the_same_stamp_keeps_both() {
        let dir = TempDir::new().expect("set-aside changed body tempdir");
        let id = DraftId::from("abcdef0123456789");
        super::fixture::write_body(dir.path(), &id, "first").expect("body");
        let first = set_aside::keep_copy(dir.path(), &id, UnixSecs::new(7)).expect("copy");
        // The body changes while its entry's stamp does not (a crash between
        // a body write and its manifest commit).
        super::fixture::write_body(dir.path(), &id, "second").expect("body");

        let second = set_aside::keep_copy(dir.path(), &id, UnixSecs::new(7)).expect("copy");

        assert_ne!(second, first, "a different body must not count as kept");
        fixture::assert_text(&first, "first");
        fixture::assert_text(&second, "second");
        // Keeping the unchanged body again is still idempotent.
        assert_eq!(
            set_aside::keep_copy(dir.path(), &id, UnixSecs::new(7)).expect("dedupe"),
            second
        );
        assert_eq!(fixture::entry_names(&set_aside_dir(dir.path())).len(), 2);
    }

    /// E1 of the Quint vs TLA+ evaluation
    /// (`formal/evaluation/stateright/tests/e1_findings.rs`): an uncommitted
    /// newer body under an unchanged entry stamp must still be set aside
    /// before a second unapplied restore reports it kept.
    #[test]
    fn unapplied_restore_keeps_an_uncommitted_newer_body_under_the_same_stamp() {
        let dir = TempDir::new().expect("E1 tempdir");
        let path = PathBuf::from("/e1/file1.txt");
        let draft_id = draft_id_for_path(&path);
        let entry = DraftEntry::file_backed(
            draft_id.clone(),
            path,
            BackingFreshness::UnknownAtSave,
            UnixSecs::new(2),
        );
        super::fixture::write_body(dir.path(), &draft_id, "c2").expect("body c2");
        assert_eq!(
            preserve_stale_draft_body(dir.path(), &entry).expect("preserve c2"),
            Some(StaleDraftPreservation::SetAside)
        );
        // Autosave writes the next body; the process dies before the commit.
        super::fixture::write_body(dir.path(), &draft_id, "c4").expect("body c4");

        assert_eq!(
            preserve_stale_draft_body(dir.path(), &entry).expect("preserve c4"),
            Some(StaleDraftPreservation::SetAside)
        );

        let mut kept: Vec<String> = fixture::entry_names(&set_aside_dir(dir.path()))
            .into_iter()
            .map(|name| fixture::read_text(&set_aside_dir(dir.path()).join(name)))
            .collect();
        kept.sort();
        assert_eq!(kept, vec!["c2".to_string(), "c4".to_string()]);
    }

    #[test]
    fn stale_body_is_not_reported_preserved_by_prunable_local_history_alone() {
        let dir = TempDir::new().expect("backstop tempdir");
        let path = dir.path().join("notes.md");
        fixture::write_text(&path, "disk");
        let draft_id = draft_id_for_path(&path);
        super::fixture::write_body(dir.path(), &draft_id, "stale edits").expect("write body");
        // A file where the set-aside directory belongs makes the copy fail.
        fixture::write_text(&set_aside_dir(dir.path()), "not a directory");

        let outcome = preserve_stale_draft_body(
            dir.path(),
            &file_entry(&draft_id, &path, Some(UnixSecs::new(1))),
        );

        assert!(
            outcome.is_err(),
            "without the unprunable copy nothing is preserved"
        );
        assert_eq!(
            read_draft(dir.path(), &draft_id).expect("read body"),
            Some("stale edits".to_string())
        );
    }

    /// `verify-shell-conformance-against-proven-cores` D6: a stale body whose
    /// set-aside copy could not be made durable is not preserved, so the
    /// deletion that would follow stops and the body stays in the journal.
    #[test]
    fn stale_body_is_not_preserved_by_a_set_aside_copy_whose_sync_failed() {
        let dir = TempDir::new().expect("tempdir");
        let path = dir.path().join("notes.md");
        fixture::write_text(&path, "disk");
        let draft_id = draft_id_for_path(&path);
        super::fixture::write_body(dir.path(), &draft_id, "stale edits").expect("write body");
        // Create the area first, so its own creation takes no injected sync.
        fixture::create_dir_all(&set_aside_dir(dir.path()));
        crate::filesystem::write::fail_next_parent_sync_for_test(std::io::ErrorKind::Other);

        let outcome = preserve_stale_draft_body(
            dir.path(),
            &file_entry(&draft_id, &path, Some(UnixSecs::new(1))),
        );

        assert!(
            outcome.is_err(),
            "an unconfirmed copy preserves nothing: {outcome:?}"
        );
        assert_eq!(
            read_draft(dir.path(), &draft_id).expect("read body"),
            Some("stale edits".to_string())
        );
        // The retry confirms the copy it finds and preserves the body.
        assert!(
            preserve_stale_draft_body(
                dir.path(),
                &file_entry(&draft_id, &path, Some(UnixSecs::new(1)))
            )
            .expect("the retry preserves")
            .is_some()
        );
    }

    #[test]
    fn cancelled_manifest_repair_returns_partial_non_authority() {
        let dir = TempDir::new().expect("cancelled repair tempdir");
        let cancelled_id = DraftId::from("untitled-cancelled");
        super::fixture::write_body(dir.path(), &cancelled_id, "body").expect("write body");
        let cancel = AtomicBool::new(true);

        let load = load_manifest_for_restore(dir.path(), &SessionData::default(), &cancel);

        assert_eq!(
            load.authority,
            DraftManifestAuthority::Untrusted(DraftManifestCompleteness::Partial)
        );
        assert!(!load.authority.is_trusted());
        assert!(!fixture::exists(&manifest_path(dir.path())));
        assert!(fixture::exists(&draft_path(dir.path(), &cancelled_id)));
    }

    #[test]
    fn multi_start_multi_page_repair_preserves_all_bodies_through_cleanup() {
        let dir = TempDir::new().expect("multi-start repair tempdir");
        fixture::create_dir_all(&drafts_dir(dir.path()));
        for index in 0..MAX_MANIFEST_REPAIR_DRAFT_SCAN {
            fixture::write_text(
                &draft_path(
                    dir.path(),
                    DraftId::from(format!("untitled-scale-{index:04}")),
                ),
                "body",
            );
        }

        let first = load_restore_state(dir.path());
        assert!(first.manifest_authority.is_trusted());
        assert!(first.manifest_repair_metrics.pages_scanned > 1);
        assert!(first.manifest_repair_metrics.reached_terminal_inventory);
        assert_eq!(first.manifest.drafts.len(), MAX_MANIFEST_REPAIR_DRAFT_SCAN);

        let second = load_restore_state(dir.path());
        assert!(second.manifest_authority.is_trusted());
        assert_eq!(second.manifest.drafts.len(), MAX_MANIFEST_REPAIR_DRAFT_SCAN);

        let mut manifest = second.manifest;
        let mut manifest_offset = 0usize;
        let mut cleanup_pages = 0usize;
        loop {
            cleanup_pages = cleanup_pages.saturating_add(1);
            assert!(cleanup_pages <= 16, "cleanup continuation must terminate");
            let plan = inspect_orphan_cleanup_from(dir.path(), &manifest, manifest_offset)
                .expect("inspect cleanup page");
            let outcome = execute_orphan_cleanup(dir.path(), plan);
            assert!(outcome.deleted_files.is_empty());
            assert!(outcome.committed_manifest_removals.is_empty());
            manifest = load_manifest(dir.path()).expect("reload cleanup manifest");
            if !outcome.has_more_work {
                break;
            }
            manifest_offset = outcome.next_manifest_offset.unwrap_or(0);
        }
        assert!(cleanup_pages > 1);
        assert_eq!(manifest.drafts.len(), MAX_MANIFEST_REPAIR_DRAFT_SCAN);
        for entry in &manifest.drafts {
            assert!(fixture::exists(&draft_path(dir.path(), &entry.draft_id)));
        }
    }

    #[test]
    fn update_manifest_serializes_concurrent_read_modify_write() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let data_dir = dir.path().to_path_buf();
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let first_data_dir = data_dir.clone();

        let first = std::thread::spawn(move || {
            update_manifest(
                &first_data_dir,
                &SessionData::default(),
                DraftManifestAuthority::default(),
                |manifest| {
                    manifest.upsert(DraftEntry::file_backed(
                        "first",
                        PathBuf::from("/first.rs"),
                        BackingFreshness::UnknownAtSave,
                        UnixSecs::new(1),
                    ));
                    entered_tx.send(()).expect("expected operation to succeed");
                    // Hold the read-modify-write lock long enough for the second
                    // thread to prove it waits for the first saved snapshot.
                    std::thread::sleep(std::time::Duration::from_millis(150));
                },
            )
            .expect("expected operation to succeed");
        });

        entered_rx
            .recv_timeout(std::time::Duration::from_secs(1))
            .expect("expected first update to enter critical section");
        let second_data_dir = data_dir.clone();
        let second = std::thread::spawn(move || {
            update_manifest(
                &second_data_dir,
                &SessionData::default(),
                DraftManifestAuthority::default(),
                |manifest| {
                    manifest.upsert(DraftEntry::file_backed(
                        "second",
                        PathBuf::from("/second.rs"),
                        BackingFreshness::UnknownAtSave,
                        UnixSecs::new(2),
                    ));
                },
            )
            .expect("expected operation to succeed");
        });

        first.join().expect("first update should not panic");
        second.join().expect("second update should not panic");

        let manifest = load_manifest(&data_dir).expect("expected operation to succeed");
        assert_eq!(manifest.drafts.len(), 2);
        assert!(manifest.find_by_id(&DraftId::from("first")).is_some());
        assert!(manifest.find_by_id(&DraftId::from("second")).is_some());
    }

    #[test]
    fn resolve_file_draft_restore_returns_content_when_mtime_matches() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let path = dir.path().join("file.txt");
        fixture::write_text(&path, "disk content");
        let draft_id = DraftId::from("draft");
        super::fixture::write_body(dir.path(), &draft_id, "restored content")
            .expect("expected operation to succeed");
        let entry = file_entry_with_backing(&draft_id, &path, capture_backing_freshness(&path));

        let resolution =
            resolve_file_draft_restore(dir.path(), &entry).expect("expected operation to succeed");

        assert_eq!(
            resolution,
            FileDraftRestoreResolution::restore("restored content".to_string())
        );
    }

    #[test]
    fn resolve_file_draft_restore_skips_changed_file_mtime() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let path = dir.path().join("file.txt");
        fixture::write_text(&path, "disk content");
        let draft_id = DraftId::from("draft");
        super::fixture::write_body(dir.path(), &draft_id, "stale content")
            .expect("expected operation to succeed");
        let current_mtime = crate::editor_io::mtime_secs(&path).expect("expected mtime");
        let stale_mtime = UnixSecs::new(
            current_mtime
                .get()
                .checked_add(1)
                .unwrap_or_else(|| current_mtime.get().saturating_sub(1)),
        );

        let resolution = resolve_file_draft_restore(
            dir.path(),
            &file_entry(&draft_id, &path, Some(stale_mtime)),
        )
        .expect("expected operation to succeed");

        assert_eq!(
            resolution,
            FileDraftRestoreResolution::Skip(FileDraftRestoreSkip::Stale)
        );
    }

    #[test]
    fn resolve_file_draft_restore_allows_legacy_entries_without_stored_mtime() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let path = dir.path().join("file.txt");
        fixture::write_text(&path, "disk content");
        let draft_id = DraftId::from("draft");
        super::fixture::write_body(dir.path(), &draft_id, "legacy content")
            .expect("expected operation to succeed");

        let resolution =
            resolve_file_draft_restore(dir.path(), &file_entry(&draft_id, &path, None))
                .expect("expected operation to succeed");

        assert_eq!(
            resolution,
            FileDraftRestoreResolution::restore("legacy content".to_string())
        );
    }

    #[test]
    fn resolve_file_draft_restore_never_applies_a_reconstructed_entry() {
        // An entry rebuilt from a crash leftover records an mtime no file can
        // have, so it is preserved rather than applied over the file.
        let dir = TempDir::new().expect("expected operation to succeed");
        let path = dir.path().join("file.txt");
        fixture::write_text(&path, "disk content");
        let draft_id = DraftId::from("draft");
        super::fixture::write_body(dir.path(), &draft_id, "orphaned content").expect("write draft");

        let resolution = resolve_file_draft_restore(
            dir.path(),
            &file_entry_with_backing(&draft_id, &path, BackingFreshness::UnprovenLeftover),
        )
        .expect("expected operation to succeed");

        assert_eq!(
            resolution,
            FileDraftRestoreResolution::Skip(FileDraftRestoreSkip::Stale)
        );
    }

    #[test]
    fn resolve_file_draft_restore_skips_when_metadata_cannot_be_read() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let missing_path = dir.path().join("missing.txt");
        let draft_id = DraftId::from("draft");
        super::fixture::write_body(dir.path(), &draft_id, "content")
            .expect("expected operation to succeed");

        let resolution = resolve_file_draft_restore(
            dir.path(),
            &file_entry(&draft_id, &missing_path, Some(UnixSecs::new(123))),
        )
        .expect("expected operation to succeed");

        assert_eq!(
            resolution,
            FileDraftRestoreResolution::Skip(FileDraftRestoreSkip::Unavailable)
        );
    }

    #[test]
    fn resolve_file_draft_restore_handles_missing_draft_file() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let path = dir.path().join("file.txt");
        fixture::write_text(&path, "disk content");
        let draft_id = DraftId::from("draft");
        let entry = file_entry_with_backing(&draft_id, &path, capture_backing_freshness(&path));

        let resolution =
            resolve_file_draft_restore(dir.path(), &entry).expect("expected operation to succeed");

        assert_eq!(
            resolution,
            FileDraftRestoreResolution::Skip(FileDraftRestoreSkip::MissingDraft)
        );
    }

    #[test]
    fn resolve_file_draft_restore_skips_oversized_draft() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let path = dir.path().join("file.txt");
        fixture::write_text(&path, "disk content");
        let draft_id = DraftId::from("draft");
        let entry = file_entry_with_backing(&draft_id, &path, capture_backing_freshness(&path));
        fixture::create_dir_all(&drafts_dir(dir.path()));
        fixture::create_sparse_file(
            &draft_path(dir.path(), &draft_id),
            MAX_AUTOMATIC_DRAFT_BYTES + 1,
        );

        let resolution =
            resolve_file_draft_restore(dir.path(), &entry).expect("expected operation to succeed");

        assert_eq!(
            resolution,
            FileDraftRestoreResolution::Skip(FileDraftRestoreSkip::Oversized)
        );
    }

    #[test]
    fn draft_preload_decision_allows_exact_single_file_limit() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let draft_id = DraftId::from("exact-large");
        fixture::create_dir_all(&drafts_dir(dir.path()));
        fixture::create_sparse_file(
            &draft_path(dir.path(), &draft_id),
            MAX_AUTOMATIC_DRAFT_BYTES,
        );
        let mut preloaded_bytes = Bytes::ZERO;

        let decision = draft_preload_decision(
            dir.path(),
            &draft_id,
            &mut preloaded_bytes,
            Bytes::from_bytes(MAX_EAGER_DRAFT_PRELOAD_BYTES),
        );

        assert_eq!(decision, DraftPreloadDecision::Read);
        assert_eq!(
            preloaded_bytes,
            Bytes::from_bytes(MAX_EAGER_DRAFT_PRELOAD_BYTES)
        );
        assert_eq!(oversized_draft_size(dir.path(), &draft_id), None);
    }

    #[test]
    fn draft_preload_decision_allows_exact_cumulative_budget() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let draft_id = DraftId::from("last-byte");
        super::fixture::write_body(dir.path(), &draft_id, "x").expect("write small draft");
        let mut preloaded_bytes = Bytes::from_bytes(MAX_EAGER_DRAFT_PRELOAD_BYTES - 1);

        let decision = draft_preload_decision(
            dir.path(),
            &draft_id,
            &mut preloaded_bytes,
            Bytes::from_bytes(MAX_EAGER_DRAFT_PRELOAD_BYTES),
        );

        assert_eq!(decision, DraftPreloadDecision::Read);
        assert_eq!(
            preloaded_bytes,
            Bytes::from_bytes(MAX_EAGER_DRAFT_PRELOAD_BYTES)
        );
    }

    #[test]
    fn load_restore_state_marks_only_aggregate_cap_skips_for_lazy_restore() {
        let dir = TempDir::new().expect("tempdir");
        let first = DraftId::from("untitled-first");
        let second = DraftId::from("untitled-second");
        super::fixture::write_body(dir.path(), &first, "four").expect("write first draft");
        super::fixture::write_body(dir.path(), &second, "also").expect("write second draft");
        save_manifest(
            dir.path(),
            &DraftManifest {
                drafts: vec![
                    DraftEntry::untitled(first.clone(), UnixSecs::new(1)),
                    DraftEntry::untitled(second.clone(), UnixSecs::new(1)),
                ],
                cleanup_continuation: None,
            },
        )
        .expect("save manifest");
        session_service::save(
            dir.path(),
            &SessionData {
                tabs: vec![
                    SessionTab {
                        path: None,
                        draft_id: Some(first.clone()),
                        cursor_line: LineIndex::new(0),
                        cursor_col: 0,
                        scroll_line: 0,
                        pinned: false,
                    },
                    SessionTab {
                        path: None,
                        draft_id: Some(second.clone()),
                        cursor_line: LineIndex::new(0),
                        cursor_col: 0,
                        scroll_line: 0,
                        pinned: false,
                    },
                ],
                active_tab_index: Some(0),
            },
        )
        .expect("save session");

        let restore = load_restore_state_with_eager_limit(dir.path(), Bytes::from_bytes(4));

        assert_eq!(
            restore.preloaded_drafts.get(&first),
            Some(&PreloadedDraftRestore::content("four".to_string()))
        );
        assert_eq!(
            restore.preloaded_drafts.get(&second),
            Some(&PreloadedDraftRestore::Skip(
                PreloadedDraftSkip::LazyAggregateBudget
            ))
        );
        assert!(restore.manifest.find_by_id(&second).is_some());
        assert_eq!(
            read_draft(dir.path(), &second).expect("read preserved lazy draft"),
            Some("also".to_string())
        );
    }

    #[test]
    fn load_restore_state_preserves_then_removes_stale_file_draft_from_manifest_and_disk() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let path = dir.path().join("file.txt");
        fixture::write_text(&path, "disk content");
        let current_mtime = crate::editor_io::mtime_secs(&path).expect("expected mtime");
        let stale_mtime = UnixSecs::new(
            current_mtime
                .get()
                .checked_add(1)
                .unwrap_or_else(|| current_mtime.get().saturating_sub(1)),
        );
        let draft_id = draft_id_for_path(&path);

        super::fixture::write_body(dir.path(), &draft_id, "stale content")
            .expect("expected operation to succeed");
        save_manifest(
            dir.path(),
            &DraftManifest {
                drafts: vec![file_entry(&draft_id, &path, Some(stale_mtime))],
                cleanup_continuation: None,
            },
        )
        .expect("expected operation to succeed");
        session_service::save(
            dir.path(),
            &SessionData {
                tabs: vec![session_tab(&path)],
                active_tab_index: Some(0),
            },
        )
        .expect("expected operation to succeed");

        let restore = load_restore_state(dir.path());

        assert_eq!(
            restore.preloaded_drafts.get(&draft_id),
            Some(&PreloadedDraftRestore::Skip(PreloadedDraftSkip::StaleFile(
                StaleDraftPreservation::LocalHistory
            )))
        );
        assert!(restore.manifest.find_by_id(&draft_id).is_none());
        assert!(
            load_manifest(dir.path())
                .expect("expected operation to succeed")
                .find_by_id(&draft_id)
                .is_none()
        );
        assert_eq!(
            read_draft(dir.path(), &draft_id).expect("expected operation to succeed"),
            None
        );
    }

    #[test]
    fn load_restore_state_allows_orphan_cleanup_for_clean_loaded_manifest() {
        let dir = TempDir::new().expect("expected operation to succeed");
        save_manifest(dir.path(), &DraftManifest::default()).expect("save manifest");

        let restore = load_restore_state(dir.path());

        assert!(
            restore.manifest_authority.is_trusted(),
            "a clean loaded manifest may participate in normal orphan cleanup"
        );
        assert!(restore.diagnostics.is_empty());
    }

    #[test]
    fn load_restore_state_allows_orphan_cleanup_for_empty_missing_manifest() {
        let dir = TempDir::new().expect("expected operation to succeed");

        let restore = load_restore_state(dir.path());

        assert!(
            restore.manifest_authority.is_trusted(),
            "a missing manifest with no surviving draft evidence may run normal orphan cleanup"
        );
        assert!(restore.manifest.drafts.is_empty());
        assert!(restore.diagnostics.is_empty());
    }

    #[test]
    fn load_restore_state_sets_aside_unattributable_drafts_when_manifest_is_missing() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let ambiguous_id = DraftId::from("ambiguous-file-backed-id");
        super::fixture::write_body(dir.path(), &ambiguous_id, "ambiguous")
            .expect("write ambiguous draft");

        let restore = load_restore_state(dir.path());

        assert!(
            restore.manifest_authority.is_trusted(),
            "a body preserved in the set-aside area no longer blocks the journal"
        );
        assert!(restore.manifest.drafts.is_empty());
        assert!(!fixture::exists(&draft_path(dir.path(), &ambiguous_id)));
        let set_aside = fixture::entry_names(&set_aside_dir(dir.path()));
        assert_eq!(set_aside.len(), 1);
        fixture::assert_text(&set_aside_dir(dir.path()).join(&set_aside[0]), "ambiguous");
    }

    #[test]
    fn load_restore_state_skips_oversized_untitled_draft_without_deleting_it() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let draft_id = DraftId::from("untitled-large");
        fixture::create_dir_all(&drafts_dir(dir.path()));
        let draft_path = draft_path(dir.path(), &draft_id);
        fixture::create_sparse_file(&draft_path, MAX_AUTOMATIC_DRAFT_BYTES + 1);

        save_manifest(
            dir.path(),
            &DraftManifest {
                drafts: vec![DraftEntry::untitled(draft_id.clone(), UnixSecs::new(1))],
                cleanup_continuation: None,
            },
        )
        .expect("save manifest");
        session_service::save(
            dir.path(),
            &SessionData {
                tabs: vec![SessionTab {
                    path: None,
                    draft_id: Some(draft_id.clone()),
                    cursor_line: LineIndex::new(2),
                    cursor_col: 3,
                    scroll_line: 4,
                    pinned: false,
                }],
                active_tab_index: Some(0),
            },
        )
        .expect("save session");

        let restore = load_restore_state(dir.path());

        assert_eq!(
            restore.preloaded_drafts.get(&draft_id),
            Some(&PreloadedDraftRestore::Skip(PreloadedDraftSkip::Oversized))
        );
        assert_eq!(restore.session.tabs.len(), 1, "session tab still restores");
        assert_eq!(restore.session.tabs[0].draft_id.as_ref(), Some(&draft_id));
        assert!(
            restore.manifest.find_by_id(&draft_id).is_some(),
            "manifest entry should remain available for later recovery"
        );
        assert!(
            fs_metadata::exists(&draft_path),
            "oversized draft file must not be deleted"
        );
    }

    #[test]
    fn load_restore_state_repairs_corrupt_manifest_for_untitled_draft() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let draft_id = DraftId::from("untitled-0000000000000042");
        super::fixture::write_body(dir.path(), &draft_id, "restored untitled")
            .expect("expected operation to succeed");
        fixture::write_text(&manifest_path(dir.path()), "not json");
        session_service::save(
            dir.path(),
            &SessionData {
                tabs: vec![SessionTab {
                    path: None,
                    draft_id: Some(draft_id.clone()),
                    cursor_line: LineIndex::new(0),
                    cursor_col: 0,
                    scroll_line: 0,
                    pinned: false,
                }],
                active_tab_index: Some(0),
            },
        )
        .expect("save session");

        let restore = load_restore_state(dir.path());

        assert_eq!(
            restore.preloaded_drafts.get(&draft_id),
            Some(&PreloadedDraftRestore::content(
                "restored untitled".to_string()
            ))
        );
        assert!(
            restore.manifest.find_by_id(&draft_id).is_some(),
            "repaired manifest should include the safe untitled draft"
        );
        assert!(
            restore.manifest_authority.is_trusted(),
            "complete durable reconciliation restores cleanup authority"
        );
        assert!(restore.diagnostics.iter().any(|diagnostic| {
            diagnostic.class == RecoveryMetadataClass::DraftManifest
                && matches!(
                    diagnostic.problem,
                    crate::persistence::recovery_metadata::RecoveryProblem::Malformed { .. }
                )
        }));
        assert!(restore.diagnostics.iter().any(|diagnostic| {
            diagnostic.class == RecoveryMetadataClass::DraftManifest
                && matches!(
                    diagnostic.problem,
                    crate::persistence::recovery_metadata::RecoveryProblem::Repaired { .. }
                )
        }));
        assert!(
            load_manifest(dir.path())
                .expect("repaired manifest should be durable")
                .find_by_id(&draft_id)
                .is_some()
        );
    }

    #[test]
    fn load_restore_state_repairs_missing_manifest_for_session_untitled_legacy_draft_id() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let draft_id = DraftId::from("session-legacy-draft");
        super::fixture::write_body(dir.path(), &draft_id, "restored legacy untitled")
            .expect("write legacy draft");
        session_service::save(
            dir.path(),
            &SessionData {
                tabs: vec![SessionTab {
                    path: None,
                    draft_id: Some(draft_id.clone()),
                    cursor_line: LineIndex::new(0),
                    cursor_col: 0,
                    scroll_line: 0,
                    pinned: false,
                }],
                active_tab_index: Some(0),
            },
        )
        .expect("save session");

        let restore = load_restore_state(dir.path());

        assert_eq!(
            restore.preloaded_drafts.get(&draft_id),
            Some(&PreloadedDraftRestore::content(
                "restored legacy untitled".to_string()
            ))
        );
        assert!(restore.manifest.find_by_id(&draft_id).is_some());
        assert!(
            restore.manifest_authority.is_trusted(),
            "a complete repaired manifest becomes trusted only after durable persistence"
        );
    }

    #[test]
    fn load_restore_state_sets_aside_unattributable_draft_after_corrupt_manifest() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let draft_id = DraftId::from("abcdef0123456789");
        super::fixture::write_body(dir.path(), &draft_id, "ambiguous file-backed draft")
            .expect("expected operation to succeed");
        fixture::write_text(&manifest_path(dir.path()), "not json");
        session_service::save(
            dir.path(),
            &SessionData {
                tabs: Vec::new(),
                active_tab_index: None,
            },
        )
        .expect("save session");

        let restore = load_restore_state(dir.path());

        assert!(restore.manifest.drafts.is_empty());
        assert!(
            restore.manifest_authority.is_trusted(),
            "a body preserved in the set-aside area no longer blocks the journal"
        );
        assert_eq!(
            read_draft(dir.path(), &draft_id).expect("read draft"),
            None,
            "orphan cleanup can no longer reach the body"
        );
        let set_aside = fixture::entry_names(&set_aside_dir(dir.path()));
        assert_eq!(set_aside.len(), 1);
        fixture::assert_text(
            &set_aside_dir(dir.path()).join(&set_aside[0]),
            "ambiguous file-backed draft",
        );
        assert!(restore.diagnostics.iter().any(|diagnostic| {
            diagnostic.class == RecoveryMetadataClass::DraftManifest
                && format!("{:?}", diagnostic.problem).contains("set aside 1 draft bodies")
        }));
    }

    #[test]
    fn read_draft_rejects_oversized_draft_without_deleting_it() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let draft_id = DraftId::from("oversized-read");
        fixture::create_dir_all(&drafts_dir(dir.path()));
        let draft_path = draft_path(dir.path(), &draft_id);
        fixture::create_sparse_file(&draft_path, MAX_AUTOMATIC_DRAFT_BYTES + 1);

        let error = read_draft(dir.path(), &draft_id).expect_err("oversized draft should not load");

        assert!(matches!(error, DraftReadError::Oversized { .. }));
        assert!(
            error.to_string().contains("too large to restore"),
            "unexpected error: {error}"
        );
        assert!(
            fs_metadata::exists(&draft_path),
            "oversized draft file must remain available for manual recovery"
        );
    }

    #[test]
    fn bounded_read_rechecks_bytes_after_metadata_admission() {
        let dir = TempDir::new().expect("tempdir");
        let path = dir.path().join("racy-growth.draft");
        fixture::write_text(&path, "four");

        assert_eq!(
            read_draft_path_bounded(&path, Bytes::from_bytes(4)).expect("exact bound should load"),
            Some("four".to_string())
        );
        let error = read_draft_path_bounded(&path, Bytes::from_bytes(3))
            .expect_err("grown body must be rejected");
        assert!(matches!(
            error,
            DraftReadError::Oversized { size, max, .. }
                if size == Bytes::from_bytes(4) && max == Bytes::from_bytes(3)
        ));
        assert!(fs_metadata::exists(&path));
    }

    #[test]
    fn stale_restore_cleanup_failure_preserves_manifest_and_revokes_authority() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let stale_id = DraftId::from("stale");
        let keep_id = DraftId::from("keep");
        super::fixture::write_body(dir.path(), &stale_id, "stale content")
            .expect("expected operation to succeed");
        super::fixture::write_body(dir.path(), &keep_id, "keep content")
            .expect("expected operation to succeed");
        let keep = DraftEntry::file_backed(
            keep_id.clone(),
            PathBuf::from("/keep.rs"),
            BackingFreshness::UnknownAtSave,
            UnixSecs::new(2),
        );
        let stale = DraftEntry::file_backed(
            stale_id.clone(),
            PathBuf::from("/stale.rs"),
            BackingFreshness::UnknownAtSave,
            UnixSecs::new(1),
        );
        let mut manifest = DraftManifest {
            drafts: vec![stale.clone(), keep.clone()],
            cleanup_continuation: None,
        };
        fixture::create_dir_all(&drafts_dir(dir.path()).join(manifest_file_name()));

        let (authority, outcomes) = cleanup_stale_restore_entries(
            dir.path(),
            &SessionData::default(),
            DraftManifestAuthority::TRUSTED,
            &mut manifest,
            &[stale],
        );

        assert!(!authority.is_trusted());
        // `/stale.rs` has no local-history lineage, so the body was set aside
        // before the body was deleted.
        assert_eq!(
            outcomes,
            vec![(stale_id.clone(), Some(StaleDraftPreservation::SetAside))]
        );
        assert_eq!(fixture::entry_names(&set_aside_dir(dir.path())).len(), 1);
        assert_eq!(manifest.drafts.len(), 2);
        assert_eq!(manifest.find_by_id(&keep_id), Some(&keep));
        assert!(manifest.find_by_id(&stale_id).is_some());
        assert_eq!(
            read_draft(dir.path(), &stale_id).expect("expected operation to succeed"),
            None
        );
        assert_eq!(
            read_draft(dir.path(), &keep_id).expect("expected operation to succeed"),
            Some("keep content".to_string())
        );
    }

    #[test]
    fn orphan_inspection_plans_missing_entries_and_unreferenced_bodies() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let manifest = DraftManifest {
            drafts: vec![DraftEntry::file_backed(
                "ghost",
                PathBuf::from("/gone.rs"),
                BackingFreshness::UnknownAtSave,
                UnixSecs::new(1000),
            )],
            cleanup_continuation: None,
        };
        let orphan_id = DraftId::from("orphan");
        super::fixture::write_body(dir.path(), &orphan_id, "stale content")
            .expect("expected operation to succeed");

        let plan = inspect_orphan_cleanup(dir.path(), &manifest)
            .expect("inspection should produce a trusted plan");

        assert_eq!(
            plan.missing_body_entries,
            vec![DraftEntryFingerprint::from_entry(&manifest.drafts[0])]
        );
        assert_eq!(
            plan.orphan_bodies,
            vec![DraftOrphanBodyCandidate {
                draft_id: orphan_id.clone(),
                path: draft_body_path(dir.path(), &orphan_id),
                inode: fs_metadata::inode(&draft_body_path(dir.path(), &orphan_id))
                    .expect("orphan inode"),
            }]
        );
        assert!(plan.failures.is_empty());
        assert!(!plan.has_more_work);
    }

    #[test]
    fn orphan_inspection_against_persisted_reads_the_manifest_on_disk() {
        // Another window of the process registered "fresh" after this
        // caller's copy was adopted: inspection must see the persisted entry,
        // so the fresh body is not nominated as an orphan.
        let dir = TempDir::new().expect("expected operation to succeed");
        let fresh_id = DraftId::from("fresh");
        let entry = DraftEntry::untitled(fresh_id.clone(), UnixSecs::new(1000));
        save_manifest(
            dir.path(),
            &DraftManifest {
                drafts: vec![entry],
                cleanup_continuation: None,
            },
        )
        .expect("save manifest");
        super::fixture::write_body(dir.path(), &fresh_id, "window A's work")
            .expect("expected operation to succeed");

        let stale_copy = inspect_orphan_cleanup(dir.path(), &DraftManifest::default())
            .expect("inspection should produce a trusted plan");
        assert_eq!(
            stale_copy.orphan_bodies.len(),
            1,
            "the stale copy nominates it"
        );

        let plan = inspect_orphan_cleanup_against_persisted(dir.path(), 0)
            .expect("inspection should produce a trusted plan");
        assert!(plan.orphan_bodies.is_empty());
        assert!(plan.missing_body_entries.is_empty());
    }

    #[test]
    fn orphan_inspection_against_an_untrusted_persisted_manifest_fails() {
        let dir = TempDir::new().expect("expected operation to succeed");
        fixture::create_dir_all(&drafts_dir(dir.path()));
        fixture::write_text(&manifest_path(dir.path()), "{ not json");
        assert!(matches!(
            inspect_orphan_cleanup_against_persisted(dir.path(), 0),
            Err(DraftOrphanCleanupScanError::Manifest(_))
        ));
    }

    #[test]
    fn orphan_inspection_distinguishes_missing_from_status_errors() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let drafts = drafts_dir(dir.path());
        fixture::create_dir_all(&drafts);
        let loop_id = DraftId::from("loop");
        let loop_path = draft_body_path(dir.path(), &loop_id);
        fixture::symlink(Path::new("loop.draft"), &loop_path);
        let missing = DraftEntry::untitled("missing", UnixSecs::new(1));
        let loop_entry = DraftEntry::untitled(loop_id.clone(), UnixSecs::new(2));
        let manifest = DraftManifest {
            drafts: vec![missing.clone(), loop_entry],
            cleanup_continuation: None,
        };

        let plan = inspect_orphan_cleanup(dir.path(), &manifest)
            .expect("the directory scan itself should remain trusted");

        assert_eq!(
            plan.missing_body_entries,
            vec![DraftEntryFingerprint::from_entry(&missing)]
        );
        assert!(plan.failures.iter().any(|failure| matches!(
            failure,
            DraftOrphanCleanupFailure::Status(error) if error.path == loop_path
        )));
        assert!(plan.retained.iter().any(|retained| {
            retained.draft_id.as_ref() == Some(&loop_id)
                && retained.reason == DraftOrphanCleanupRetentionReason::StatusUncertain
        }));
    }

    #[test]
    fn orphan_inspection_preserves_unknown_files_and_duplicate_ids() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let drafts = drafts_dir(dir.path());
        fixture::create_dir_all(&drafts);
        fixture::write_text(&drafts.join("notes.txt"), "preserve me");
        let same_id = DraftId::from("same");
        let manifest = DraftManifest {
            drafts: vec![
                DraftEntry::untitled(same_id.clone(), UnixSecs::new(1)),
                DraftEntry::file_backed(
                    same_id.clone(),
                    PathBuf::from("/newer.rs"),
                    BackingFreshness::Verified {
                        mtime: FileTimestamp::new(UnixSecs::new(2), 0),
                        byte_size: Bytes::from_bytes(0),
                        file_identity: None,
                        backing_sha256: None,
                    },
                    UnixSecs::new(2),
                ),
            ],
            cleanup_continuation: None,
        };

        let plan = inspect_orphan_cleanup(dir.path(), &manifest)
            .expect("inspection should preserve ambiguous evidence");

        assert!(plan.missing_body_entries.is_empty());
        assert!(plan.retained.iter().any(|retained| {
            retained.path == drafts.join("notes.txt")
                && retained.reason == DraftOrphanCleanupRetentionReason::UnknownFile
        }));
        assert!(plan.retained.iter().any(|retained| {
            retained.draft_id.as_ref() == Some(&same_id)
                && retained.reason == DraftOrphanCleanupRetentionReason::DuplicateManifestId
        }));
    }

    #[test]
    fn orphan_inspection_reports_more_work_only_beyond_the_exact_cap() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let drafts = drafts_dir(dir.path());
        fixture::create_dir_all(&drafts);
        for index in 0..MAX_ORPHAN_CLEANUP_DRAFT_SCAN {
            fixture::write_text(&drafts.join(format!("orphan-{index:04}.draft")), "body");
        }

        let capped = inspect_orphan_cleanup(dir.path(), &DraftManifest::default())
            .expect("bounded scan should succeed");
        assert_eq!(capped.orphan_bodies.len(), MAX_ORPHAN_CLEANUP_DRAFT_SCAN);
        assert!(!capped.has_more_work);

        fixture::write_text(&drafts.join("orphan-extra.draft"), "body");
        let over_cap = inspect_orphan_cleanup(dir.path(), &DraftManifest::default())
            .expect("over-cap scan should succeed");
        assert_eq!(over_cap.orphan_bodies.len(), MAX_ORPHAN_CLEANUP_DRAFT_SCAN);
        assert!(over_cap.has_more_work);
        assert!(over_cap.next_directory_continuation.is_some());

        fixture::remove_file(&drafts.join("orphan-extra.draft"));
        fixture::remove_file(&drafts.join("orphan-0000.draft"));
        let below_cap = inspect_orphan_cleanup(dir.path(), &DraftManifest::default())
            .expect("below-cap scan should succeed");
        assert_eq!(
            below_cap.orphan_bodies.len(),
            MAX_ORPHAN_CLEANUP_DRAFT_SCAN - 1
        );
        assert!(!below_cap.has_more_work);
    }

    #[test]
    fn durable_directory_continuation_reaches_orphans_after_a_live_prefix_and_restart() {
        let dir = TempDir::new().expect("cleanup continuation tempdir");
        let drafts_dir = drafts_dir(dir.path());
        fixture::create_dir_all(&drafts_dir);
        let manifest = DraftManifest {
            drafts: (0..MAX_ORPHAN_CLEANUP_DRAFT_SCAN)
                .map(|index| {
                    let draft_id = format!("live-{index:04}");
                    fixture::write_text(&drafts_dir.join(format!("{draft_id}.draft")), "live");
                    DraftEntry::untitled(draft_id, UnixSecs::new(1))
                })
                .collect(),
            cleanup_continuation: None,
        };
        save_manifest(dir.path(), &manifest).expect("seed live-prefix manifest");

        let first_plan =
            inspect_orphan_cleanup(dir.path(), &manifest).expect("inspect first bounded live page");
        assert_eq!(
            first_plan.orphan_bodies.len(),
            0,
            "the first page should contain only manifest-backed bodies"
        );
        let first_outcome = execute_orphan_cleanup(dir.path(), first_plan);
        assert!(first_outcome.directory_continuation.is_some());

        fixture::write_text(
            &drafts_dir.join("aaa-late-orphan.draft"),
            "late before cursor",
        );
        fixture::write_text(
            &drafts_dir.join("zzz-late-orphan.draft"),
            "late after cursor",
        );
        fixture::rename(
            &drafts_dir.join("live-0000.draft"),
            &drafts_dir.join("aab-renamed-orphan.draft"),
        );
        fixture::remove_file(&drafts_dir.join("live-0001.draft"));

        let mut deleted = HashSet::new();
        let mut completed = false;
        for _ in 0..6 {
            // Reload every page to prove that only the durable v1 payload carries progress.
            let restarted_manifest = load_manifest(dir.path()).expect("reload manifest page");
            let plan = inspect_orphan_cleanup(dir.path(), &restarted_manifest)
                .expect("inspect continued cleanup page");
            assert!(plan.orphan_bodies.len() <= MAX_ORPHAN_CLEANUP_DRAFT_SCAN);
            let outcome = execute_orphan_cleanup(dir.path(), plan);
            deleted.extend(outcome.deleted_files.iter().filter_map(|path| {
                path.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
            }));
            if outcome.directory_continuation.is_none() {
                completed = true;
                break;
            }
        }

        assert!(completed, "the bounded wrap cycle should eventually finish");
        assert!(deleted.contains("aaa-late-orphan.draft"));
        assert!(deleted.contains("aab-renamed-orphan.draft"));
        assert!(deleted.contains("zzz-late-orphan.draft"));
        let completed_manifest = load_manifest(dir.path()).expect("reload completed manifest");
        assert!(completed_manifest.cleanup_continuation.is_none());
        assert!(
            completed_manifest
                .find_by_id(&DraftId::from("live-0000"))
                .is_none()
        );
        assert!(
            completed_manifest
                .find_by_id(&DraftId::from("live-0001"))
                .is_none()
        );
    }

    #[test]
    fn repeated_cleanup_faults_preserve_the_orphan_until_a_later_success() {
        let dir = TempDir::new().expect("cleanup fault tempdir");
        let retry_id = DraftId::from("retry-orphan");
        super::fixture::write_body(dir.path(), &retry_id, "body").expect("seed retry orphan");

        for _ in 0..3 {
            let plan = inspect_orphan_cleanup(dir.path(), &DraftManifest::default())
                .expect("inspect retry orphan");
            let outcome = execute_orphan_cleanup_with_fault_for_test(
                dir.path(),
                plan,
                DraftOrphanCleanupFault::Delete,
            );
            assert_eq!(outcome.confirmed_cleaned_count(), 0);
            assert!(outcome.has_more_work);
            assert!(
                outcome
                    .failures
                    .iter()
                    .any(|failure| matches!(failure, DraftOrphanCleanupFailure::Delete(_)))
            );
            assert!(fixture::exists(&draft_path(dir.path(), &retry_id)));
        }

        let plan = inspect_orphan_cleanup(dir.path(), &DraftManifest::default())
            .expect("inspect final retry");
        let outcome = execute_orphan_cleanup(dir.path(), plan);
        assert_eq!(outcome.deleted_files.len(), 1);
        assert!(!fixture::exists(&draft_path(dir.path(), &retry_id)));
    }

    #[test]
    fn continuation_commit_preserves_concurrent_manifest_upserts() {
        let dir = TempDir::new().expect("concurrent continuation tempdir");
        let drafts = drafts_dir(dir.path());
        fixture::create_dir_all(&drafts);
        for index in 0..=MAX_ORPHAN_CLEANUP_DRAFT_SCAN {
            fixture::write_text(&drafts.join(format!("orphan-{index:04}.draft")), "body");
        }
        save_manifest(dir.path(), &DraftManifest::default()).expect("seed manifest");
        let plan = inspect_orphan_cleanup(dir.path(), &DraftManifest::default())
            .expect("inspect first continuation page");
        assert!(plan.next_directory_continuation.is_some());

        let concurrent = DraftEntry::untitled("concurrent-autosave", UnixSecs::new(7));
        save_manifest(
            dir.path(),
            &DraftManifest {
                drafts: vec![concurrent.clone()],
                cleanup_continuation: None,
            },
        )
        .expect("simulate a concurrent manifest commit");
        let outcome = execute_orphan_cleanup(dir.path(), plan);

        assert!(outcome.directory_continuation.is_some());
        let persisted = load_manifest(dir.path()).expect("load concurrent manifest");
        assert_eq!(
            persisted.find_by_id(&concurrent.draft_id),
            Some(&concurrent)
        );
        assert_eq!(
            persisted.cleanup_continuation,
            outcome.directory_continuation
        );
    }

    #[test]
    fn continuation_does_not_advance_when_its_manifest_commit_fails() {
        let dir = TempDir::new().expect("continuation commit fault tempdir");
        let drafts = drafts_dir(dir.path());
        fixture::create_dir_all(&drafts);
        for index in 0..=MAX_ORPHAN_CLEANUP_DRAFT_SCAN {
            fixture::write_text(&drafts.join(format!("orphan-{index:04}.draft")), "body");
        }
        save_manifest(dir.path(), &DraftManifest::default()).expect("seed manifest");
        let plan = inspect_orphan_cleanup(dir.path(), &DraftManifest::default())
            .expect("inspect continuation fault page");
        assert!(plan.next_directory_continuation.is_some());

        let outcome = execute_orphan_cleanup_with_fault_for_test(
            dir.path(),
            plan,
            DraftOrphanCleanupFault::Manifest,
        );

        assert!(outcome.directory_continuation.is_none());
        assert!(outcome.latest_persisted_manifest.is_none());
        assert!(outcome.has_more_work);
        assert!(outcome.failures.iter().any(|failure| matches!(
            failure,
            DraftOrphanCleanupFailure::Manifest(DraftOrphanCleanupManifestError::Write { .. })
        )));
        assert!(
            load_manifest(dir.path())
                .expect("reload unadvanced manifest")
                .cleanup_continuation
                .is_none()
        );
    }

    #[test]
    fn invalid_persisted_continuation_is_cleared_after_complete_reconciliation() {
        let dir = TempDir::new().expect("invalid continuation tempdir");
        let manifest = DraftManifest {
            drafts: Vec::new(),
            cleanup_continuation: Some(DraftCleanupContinuation {
                last_completed_file_name: "../outside".to_string(),
                wraparound_pending: true,
            }),
        };
        save_manifest(dir.path(), &manifest).expect("persist invalid continuation fixture");

        let restore = load_restore_state(dir.path());

        assert!(restore.manifest_authority.is_trusted());
        assert!(restore.manifest.cleanup_continuation.is_none());
        assert!(
            load_manifest(dir.path())
                .expect("load repaired continuation")
                .cleanup_continuation
                .is_none()
        );
        inspect_orphan_cleanup(dir.path(), &restore.manifest)
            .expect("cleanup is safe after the repaired manifest is durable");
    }

    #[test]
    fn orphan_inspection_pages_large_manifest_without_revisiting_prefix() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let manifest = DraftManifest {
            drafts: (0..MAX_ORPHAN_CLEANUP_DRAFT_SCAN + 2)
                .map(|index| {
                    DraftEntry::untitled(
                        format!("manifest-{index}"),
                        UnixSecs::new(
                            u64::try_from(index).expect("bounded fixture index fits u64"),
                        ),
                    )
                })
                .collect(),
            cleanup_continuation: None,
        };

        let first = inspect_orphan_cleanup(dir.path(), &manifest)
            .expect("first manifest page should succeed");
        assert_eq!(
            first.missing_body_entries.len(),
            MAX_ORPHAN_CLEANUP_DRAFT_SCAN
        );
        assert_eq!(
            first.next_manifest_offset,
            Some(MAX_ORPHAN_CLEANUP_DRAFT_SCAN)
        );
        assert!(first.has_more_work);

        let second = inspect_orphan_cleanup_from(
            dir.path(),
            &manifest,
            first.next_manifest_offset.expect("continuation offset"),
        )
        .expect("second manifest page should succeed");
        assert_eq!(second.missing_body_entries.len(), 2);
        assert_eq!(
            second.missing_body_entries[0].draft_id.as_str(),
            "manifest-2048"
        );
        assert_eq!(second.next_manifest_offset, None);
    }

    #[test]
    fn orphan_execution_preserves_duplicate_id_split_across_manifest_pages() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let duplicate_id = DraftId::from("duplicate");
        let mut drafts = (0..MAX_ORPHAN_CLEANUP_DRAFT_SCAN)
            .map(|index| {
                DraftEntry::untitled(
                    format!("manifest-{index}"),
                    UnixSecs::new(u64::try_from(index).expect("fixture index fits u64")),
                )
            })
            .collect::<Vec<_>>();
        drafts[0].draft_id = duplicate_id.clone();
        drafts.push(DraftEntry::file_backed(
            duplicate_id.clone(),
            PathBuf::from("/newer.rs"),
            BackingFreshness::Verified {
                mtime: FileTimestamp::new(UnixSecs::new(2), 0),
                byte_size: Bytes::from_bytes(0),
                file_identity: None,
                backing_sha256: None,
            },
            UnixSecs::new(2),
        ));
        let manifest = DraftManifest {
            drafts,
            cleanup_continuation: None,
        };
        save_manifest(dir.path(), &manifest).expect("seed duplicate manifest");
        let plan =
            inspect_orphan_cleanup(dir.path(), &manifest).expect("inspect first bounded page");

        let outcome = execute_orphan_cleanup(dir.path(), plan);

        assert!(
            !outcome
                .committed_manifest_removals
                .iter()
                .any(|fingerprint| fingerprint.draft_id == duplicate_id)
        );
        assert!(outcome.retained.iter().any(|retained| {
            retained.draft_id.as_ref() == Some(&duplicate_id)
                && retained.reason == DraftOrphanCleanupRetentionReason::DuplicateManifestId
        }));
        assert_eq!(
            load_manifest(dir.path())
                .expect("load preserved manifest")
                .drafts
                .iter()
                .filter(|entry| entry.draft_id == duplicate_id)
                .count(),
            2
        );
    }

    #[cfg(unix)]
    #[test]
    fn orphan_inspection_directory_failure_returns_no_partial_plan() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let drafts = drafts_dir(dir.path());
        // A self-referential directory symlink fails deterministically even
        // when CI runs as root, unlike permission-based scan fixtures.
        fixture::symlink(Path::new("drafts"), &drafts);

        let result = inspect_orphan_cleanup(dir.path(), &DraftManifest::default());

        assert!(
            matches!(&result, Err(DraftOrphanCleanupScanError::Status(_))),
            "unexpected orphan inspection result: {result:?}"
        );
    }

    #[test]
    fn confirmed_cleanup_count_saturates() {
        assert_eq!(saturating_confirmed_cleanup_count(2, 3), 5);
        assert_eq!(
            saturating_confirmed_cleanup_count(usize::MAX, 1),
            usize::MAX
        );
    }

    #[test]
    fn orphan_inspection_keeps_valid_entries() {
        let dir = TempDir::new().expect("expected operation to succeed");
        super::fixture::write_body(dir.path(), &DraftId::from("valid"), "content")
            .expect("expected operation to succeed");
        let manifest = DraftManifest {
            drafts: vec![DraftEntry::file_backed(
                "valid",
                PathBuf::from("/a.rs"),
                BackingFreshness::UnknownAtSave,
                UnixSecs::new(1000),
            )],
            cleanup_continuation: None,
        };

        let plan = inspect_orphan_cleanup(dir.path(), &manifest)
            .expect("valid draft should produce an empty plan");

        assert!(plan.missing_body_entries.is_empty());
        assert!(plan.orphan_bodies.is_empty());
        assert!(plan.failures.is_empty());
    }

    #[test]
    fn orphan_inspection_ignores_hidden_draft_files() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let hidden_path = drafts_dir(dir.path()).join(".hidden.draft");
        fixture::create_dir_all(hidden_path.parent().expect("expected drafts dir"));
        fixture::write_text(&hidden_path, "editor swap");

        let plan = inspect_orphan_cleanup(dir.path(), &DraftManifest::default())
            .expect("hidden files should stay outside cleanup");

        assert!(plan.orphan_bodies.is_empty());
        assert!(fs_metadata::exists(&hidden_path));
    }

    #[test]
    fn write_draft_creates_directory() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let nested = dir.path().join("deep/path");
        let draft_id = DraftId::from("abc");
        super::fixture::write_body(&nested, &draft_id, "content")
            .expect("expected operation to succeed");
        let result = read_draft(&nested, &draft_id).expect("expected operation to succeed");
        assert_eq!(result, Some("content".to_string()));
    }

    #[test]
    fn write_draft_overwrites_existing() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let draft_id = DraftId::from("abc");
        super::fixture::write_body(dir.path(), &draft_id, "first")
            .expect("expected operation to succeed");
        super::fixture::write_body(dir.path(), &draft_id, "second")
            .expect("expected operation to succeed");
        let result = read_draft(dir.path(), &draft_id).expect("expected operation to succeed");
        assert_eq!(result, Some("second".to_string()));
    }

    #[test]
    fn registration_sets_aside_existing_unattributable_file_backed_body_before_writing() {
        let dir = TempDir::new().expect("tempdir");
        let file_path = dir.path().join("notes.txt");
        fixture::write_text(&file_path, "on disk\n");
        let draft_id = draft_id_for_path(&file_path);
        save_manifest(dir.path(), &DraftManifest::default()).expect("seed empty manifest");
        super::fixture::write_body(dir.path(), &draft_id, "unattributable work")
            .expect("seed unattributable body");

        let registration = register_draft_entries(
            dir.path(),
            &SessionData::default(),
            DraftManifestAuthority::default(),
            &[file_entry(&draft_id, &file_path, Some(UnixSecs::new(10)))],
        )
        .expect("register draft entry");
        let registered = match registration {
            DraftRegistration::Committed { registered, .. }
            | DraftRegistration::Additive { registered, .. } => registered,
        };
        assert_eq!(registered.len(), 1);
        write_draft(dir.path(), &registered[0], "newer replacement").expect("write new body");

        let preserved = set_aside::list(dir.path()).expect("list set-aside");
        assert!(
            preserved.rows.iter().any(|row| {
                set_aside::read(dir.path(), &row.path).ok().as_deref()
                    == Some("unattributable work")
            }),
            "pre-existing unattributable body must be set aside before new body write overwrites it"
        );
    }

    #[test]
    fn update_manifest_is_not_complete_when_attributed_body_set_aside_copy_fails() {
        use crate::filesystem::backend_tap::{self, Address, Injected, ProtocolKind, TapPlan};

        let dir = TempDir::new().expect("tempdir");
        let file_path = dir.path().join("notes.txt");
        fixture::write_text(&file_path, "on disk\n");
        let draft_id = draft_id_for_path(&file_path);
        save_manifest(dir.path(), &DraftManifest::default()).expect("seed empty manifest");
        super::fixture::write_body(dir.path(), &draft_id, "session attributed work")
            .expect("seed unregistered body");
        let session = SessionData {
            tabs: vec![session_tab(&file_path)],
            active_tab_index: Some(0),
        };

        let guard = backend_tap::install(TapPlan::record().inject(
            Address::Protocol {
                kind: ProtocolKind::Write,
                run: 0,
                ordinal: 0,
                call: 0,
            },
            Injected::FAIL,
        ));
        let err = update_manifest(
            dir.path(),
            &session,
            DraftManifestAuthority::TRUSTED,
            |_| {},
        )
        .expect_err("failed keep_copy for an attributed draft must keep manifest untrusted");
        let _trace = guard.finish();
        assert!(!err.authority().is_trusted());
    }
}
