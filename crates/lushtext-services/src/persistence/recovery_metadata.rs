// SPDX-License-Identifier: GPL-3.0-or-later

//! Recovery-aware metadata loading for app-owned JSON state.
//!
//! This service wraps selected persistence files that must never be silently
//! replaced after corruption. It stays GTK-free and depends on the shared
//! filesystem boundary so callers can use it from background workers.

use std::collections::hash_map::DefaultHasher;
use std::ffi::OsStr;
use std::hash::{Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use lushtext_model::values::Bytes;
use serde::Serialize;
use serde::de::DeserializeOwned;

pub use super::recovery_metadata_error::RecoveryMetadataError;
use crate::filesystem::{
    PathStatus, WriteLabel, metadata as fs_metadata, read as fs_read, write as fs_write,
};
use crate::persistence::app_data_layout::AppDataLocation;
use crate::persistence::json_format::{self, JsonEnvelopeRef, JsonFormatError};

/// Default cap for app-owned metadata files loaded during recovery.
///
/// Recovery metadata should be small JSON indexes or manifests. Sixteen MiB is
/// generous for real state while preventing a damaged file from turning startup
/// into an unbounded read.
///
/// Kind: presentation cap; a power of two, never rounded down (`power-of-two-thresholds` D12).
pub const DEFAULT_MAX_METADATA_BYTES: u64 = 16 * 1024 * 1024;
/// App-data directory where damaged metadata is preserved for support triage.
///
/// Spelled by the app-data layout; kept as a name for callers outside
/// `services` (UI and tests).
pub const QUARANTINE_DIR: &str = AppDataLocation::RecoveryQuarantine.relative_str();
/// Maximum attempts to find a free quarantine filename before failing safely.
///
/// Hitting this would require repeated nanosecond timestamp/hash collisions or
/// a hostile prefilled quarantine directory, so a small bound keeps startup from
/// looping indefinitely.
///
/// Kind: retry budget; a power of two, rounded up.
const MAX_QUARANTINE_NAME_ATTEMPTS: u32 = 64;

/// App-owned metadata category used in diagnostics and quarantine filenames.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecoveryMetadataClass {
    /// Persisted workspace folders and current workspace scope.
    WorkspaceState,
    /// User-managed saved searches.
    SavedSearches,
    /// Low-stakes recent search history.
    SearchHistory,
    /// Global tab/session restore state.
    Session,
    /// Draft manifest that maps draft IDs to persisted draft bodies.
    DraftManifest,
    /// Saved-file line bookmark sidecar.
    BookmarkSidecar,
    /// Saved-file rich note sidecar.
    DocumentNoteSidecar,
    /// Workspace-folder rich note sidecar.
    FolderNoteSidecar,
    /// Local-history lineage index.
    LocalHistoryIndex,
    /// Replace All undo journal or legacy undo backup metadata.
    ReplaceAllUndoJournal,
    /// Pending post-rename sidecar migration ledger.
    MigrationLedger,
}

impl RecoveryMetadataClass {
    /// Return a stable lowercase slug for paths, logs, and smoke artifacts.
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::WorkspaceState => "workspace-state",
            Self::SavedSearches => "saved-searches",
            Self::SearchHistory => "search-history",
            Self::Session => "session",
            Self::DraftManifest => "draft-manifest",
            Self::BookmarkSidecar => "bookmark-sidecar",
            Self::DocumentNoteSidecar => "document-note-sidecar",
            Self::FolderNoteSidecar => "folder-note-sidecar",
            Self::LocalHistoryIndex => "local-history-index",
            Self::ReplaceAllUndoJournal => "replace-all-undo-journal",
            Self::MigrationLedger => "migration-ledger",
        }
    }

    /// Return a short user-facing label for grouped recovery summaries.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::WorkspaceState => "workspace state",
            Self::SavedSearches => "saved searches",
            Self::SearchHistory => "recent search history",
            Self::Session => "session",
            Self::DraftManifest => "draft manifest",
            Self::BookmarkSidecar => "bookmark sidecar",
            Self::DocumentNoteSidecar => "document note",
            Self::FolderNoteSidecar => "folder note",
            Self::LocalHistoryIndex => "local history",
            Self::ReplaceAllUndoJournal => "replace undo journal",
            Self::MigrationLedger => "migration ledger",
        }
    }
}

/// Integrity problem found while loading or repairing recovery metadata.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RecoveryProblem {
    /// The file existed but could not be parsed as the requested JSON shape.
    Malformed {
        /// Parser detail kept for logs and smoke artifacts.
        detail: String,
    },
    /// The JSON parsed but was not the supported envelope or payload shape.
    UnsupportedFormat {
        /// Format detail kept for logs and smoke artifacts.
        detail: String,
    },
    /// The JSON envelope used the right kind but an unsupported version.
    UnsupportedVersion {
        /// Version found in the file.
        version: u64,
        /// Supported version list used in diagnostics.
        supported_versions: String,
    },
    /// The file could not be inspected or read.
    Unreadable {
        /// Platform I/O detail kept for logs and smoke artifacts.
        detail: String,
    },
    /// The path exists but is not a regular file that recovery code may replace.
    UnsupportedFileKind {
        /// Coarse kind reported by the filesystem boundary.
        status: PathStatus,
    },
    /// The metadata file is too large to read on the recovery path.
    Oversized {
        /// Current file length in bytes.
        size_bytes: Bytes,
        /// Configured maximum allowed read size.
        max_bytes: Bytes,
    },
    /// A caller rebuilt deterministic state from surviving evidence.
    Repaired {
        /// Human-readable summary of what was rebuilt.
        detail: String,
    },
    /// A caller considered repair but could not do it safely.
    RepairSkipped {
        /// Human-readable reason repair was skipped.
        detail: String,
    },
}

impl RecoveryProblem {
    /// Return a stable category slug for filenames and grouped diagnostics.
    #[must_use]
    pub const fn category(&self) -> &'static str {
        match self {
            Self::Malformed { .. } => "malformed",
            Self::UnsupportedFormat { .. } => "unsupported-format",
            Self::UnsupportedVersion { .. } => "unsupported-version",
            Self::Unreadable { .. } => "unreadable",
            Self::UnsupportedFileKind { .. } => "unsupported-kind",
            Self::Oversized { .. } => "oversized",
            Self::Repaired { .. } => "repaired",
            Self::RepairSkipped { .. } => "repair-skipped",
        }
    }
}

/// How the original metadata was preserved before defaulting or repair.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RecoveryPreservation {
    /// No preservation was needed for this diagnostic.
    NotNeeded,
    /// The original path was moved into quarantine.
    Quarantined {
        /// App-owned quarantine path containing the original metadata.
        path: PathBuf,
    },
    /// The original bytes were copied into quarantine during move-fallback so callers may replace.
    CopiedToQuarantine {
        /// App-owned quarantine path containing the copied metadata bytes.
        path: PathBuf,
    },
    /// The original bytes were copied into quarantine while the original stays in place (replacement disallowed).
    CopiedKeepingOriginal {
        /// App-owned quarantine path containing the copied metadata bytes.
        path: PathBuf,
    },
    /// The original path remains untouched because it was unsafe to move or copy.
    PreservedInPlace,
    /// Preservation was attempted but failed.
    Failed {
        /// Failure detail kept for logs and smoke artifacts.
        detail: String,
    },
}

impl RecoveryPreservation {
    /// Return the quarantine path when the original evidence has one.
    #[must_use]
    pub fn quarantine_path(&self) -> Option<&Path> {
        match self {
            Self::Quarantined { path }
            | Self::CopiedToQuarantine { path }
            | Self::CopiedKeepingOriginal { path } => Some(path),
            Self::NotNeeded | Self::PreservedInPlace | Self::Failed { .. } => None,
        }
    }

    /// Return whether it is safe for a caller to write replacement metadata.
    #[must_use]
    pub const fn allows_replacement(&self) -> bool {
        matches!(
            self,
            Self::NotNeeded | Self::Quarantined { .. } | Self::CopiedToQuarantine { .. }
        )
    }
}

/// Structured recovery diagnostic returned to services and later UI adapters.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecoveryDiagnostic {
    /// App-owned metadata class that failed or was repaired.
    pub class: RecoveryMetadataClass,
    /// Original path the caller attempted to load.
    pub original_path: PathBuf,
    /// Integrity problem or repair event.
    pub problem: RecoveryProblem,
    /// Preservation outcome for the original evidence.
    pub preservation: RecoveryPreservation,
}

impl RecoveryDiagnostic {
    /// Whether callers may safely replace the original metadata path.
    #[must_use]
    pub const fn replacement_allowed(&self) -> bool {
        self.preservation.allows_replacement()
    }

    /// Return heap bytes retained by this diagnostic's owned evidence.
    #[must_use]
    pub fn retained_heap_byte_weight(&self) -> u64 {
        let problem = match &self.problem {
            RecoveryProblem::Malformed { detail }
            | RecoveryProblem::UnsupportedFormat { detail }
            | RecoveryProblem::Unreadable { detail }
            | RecoveryProblem::Repaired { detail }
            | RecoveryProblem::RepairSkipped { detail } => detail.capacity(),
            RecoveryProblem::UnsupportedVersion {
                supported_versions, ..
            } => supported_versions.capacity(),
            RecoveryProblem::UnsupportedFileKind { .. } | RecoveryProblem::Oversized { .. } => 0,
        };
        let preservation = match &self.preservation {
            RecoveryPreservation::Quarantined { path }
            | RecoveryPreservation::CopiedToQuarantine { path }
            | RecoveryPreservation::CopiedKeepingOriginal { path } => path.capacity(),
            RecoveryPreservation::Failed { detail } => detail.capacity(),
            RecoveryPreservation::NotNeeded | RecoveryPreservation::PreservedInPlace => 0,
        };
        u64::try_from(
            self.original_path
                .capacity()
                .saturating_add(problem)
                .saturating_add(preservation),
        )
        .unwrap_or(u64::MAX)
    }

    /// Build a diagnostic from a preservation attempt.
    #[must_use]
    pub fn with_preservation(
        class: RecoveryMetadataClass,
        original_path: impl Into<PathBuf>,
        problem: RecoveryProblem,
        preservation: RecoveryPreservation,
    ) -> Self {
        Self {
            class,
            original_path: original_path.into(),
            problem,
            preservation,
        }
    }

    /// Build a diagnostic for deterministic repair output.
    #[must_use]
    pub fn repaired(
        class: RecoveryMetadataClass,
        original_path: impl Into<PathBuf>,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            class,
            original_path: original_path.into(),
            problem: RecoveryProblem::Repaired {
                detail: detail.into(),
            },
            preservation: RecoveryPreservation::NotNeeded,
        }
    }

    /// Build a diagnostic for an intentionally skipped repair attempt.
    #[must_use]
    pub fn repair_skipped(
        class: RecoveryMetadataClass,
        original_path: impl Into<PathBuf>,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            class,
            original_path: original_path.into(),
            problem: RecoveryProblem::RepairSkipped {
                detail: detail.into(),
            },
            preservation: RecoveryPreservation::PreservedInPlace,
        }
    }

    /// Return a concise line suitable for smoke artifacts and tracing.
    #[must_use]
    pub fn summary(&self) -> String {
        let quarantine = self
            .preservation
            .quarantine_path()
            .map_or_default(|path| format!(" quarantine={}", path.display()));
        format!(
            "{} recovery {} at {}{}",
            self.class.label(),
            self.problem.category(),
            self.original_path.display(),
            quarantine
        )
    }
}

/// High-level outcome of a recovery metadata load.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecoveryLoadOutcome {
    /// Metadata was present, valid, and loaded as-is.
    Loaded,
    /// Metadata was absent, so the documented default was used.
    MissingDefault,
    /// Metadata was bad, preserved in quarantine, and defaulted.
    QuarantinedDefault,
    /// Metadata was bad, left in place, and defaulted only with diagnostics.
    PreservedDefault,
    /// Metadata could not be loaded directly but a caller returned partial or repaired state.
    Partial,
}

/// Value plus integrity diagnostics from a recovery-aware load.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecoveryLoad<T> {
    /// Loaded, defaulted, or repaired value returned to the caller.
    pub value: T,
    /// Coarse outcome that callers and tests can branch on.
    pub outcome: RecoveryLoadOutcome,
    /// Diagnostics that must be surfaced or logged by higher layers.
    pub diagnostics: Vec<RecoveryDiagnostic>,
}

impl<T> RecoveryLoad<T> {
    /// Return whether all diagnostics allow replacement writes.
    #[must_use]
    pub fn replacement_allowed(&self) -> bool {
        self.diagnostics
            .iter()
            .all(RecoveryDiagnostic::replacement_allowed)
    }
}

/// Caller-supplied configuration for one metadata load.
pub struct RecoveryLoadConfig<'a> {
    /// App data directory used to locate the default quarantine directory.
    pub data_dir: &'a Path,
    /// Exact metadata path to inspect.
    pub path: &'a Path,
    /// Metadata class used in diagnostics and quarantine filenames.
    pub class: RecoveryMetadataClass,
    /// Maximum bytes to read from a regular metadata file.
    pub max_bytes: Bytes,
    /// Optional quarantine directory override used by tests and future tooling.
    pub quarantine_dir: Option<PathBuf>,
}

impl<'a> RecoveryLoadConfig<'a> {
    /// Build a config with the default metadata size cap and quarantine directory.
    #[must_use]
    pub const fn new(data_dir: &'a Path, path: &'a Path, class: RecoveryMetadataClass) -> Self {
        Self {
            data_dir,
            path,
            class,
            max_bytes: Bytes::from_bytes(DEFAULT_MAX_METADATA_BYTES),
            quarantine_dir: None,
        }
    }

    /// Override the byte cap for tests or unusually small metadata classes.
    #[must_use]
    pub const fn with_max_bytes(mut self, max_bytes: Bytes) -> Self {
        self.max_bytes = max_bytes;
        self
    }

    /// Override the quarantine directory for tests or host-specific smoke runs.
    #[must_use]
    pub fn with_quarantine_dir(mut self, quarantine_dir: impl Into<PathBuf>) -> Self {
        self.quarantine_dir = Some(quarantine_dir.into());
        self
    }

    fn quarantine_dir(&self) -> PathBuf {
        self.quarantine_dir
            .clone()
            .unwrap_or_else(|| self.data_dir.join(QUARANTINE_DIR))
    }
}

/// Context passed to a conservative repair hook after preservation is attempted.
pub struct RecoveryRepairContext<'a> {
    /// App-owned metadata class being repaired.
    pub class: RecoveryMetadataClass,
    /// Original metadata path.
    pub path: &'a Path,
    /// Original bytes when the file was readable and within the configured cap.
    pub bytes: Option<&'a [u8]>,
    /// Problem that made the direct load fail.
    pub problem: &'a RecoveryProblem,
    /// Preservation outcome that determines whether write-back is safe.
    pub preservation: &'a RecoveryPreservation,
}

/// Result returned by a caller-specific repair hook.
pub enum RecoveryRepair<T> {
    /// No deterministic repair was available.
    Unavailable,
    /// Repair was considered but skipped, with diagnostics explaining why.
    Skipped {
        /// Diagnostics describing why repair was not safe.
        diagnostics: Vec<RecoveryDiagnostic>,
    },
    /// Caller rebuilt a deterministic value and supplied audit diagnostics.
    Repaired {
        /// Rebuilt value that should be treated as partial recovery.
        value: T,
        /// Repair diagnostics to append after the preservation diagnostic.
        diagnostics: Vec<RecoveryDiagnostic>,
    },
}

/// Load a JSON metadata file, defaulting with diagnostics when integrity fails.
#[must_use]
pub fn load_json_or_default<T>(config: &RecoveryLoadConfig<'_>) -> RecoveryLoad<T>
where
    T: DeserializeOwned + Default,
{
    load_json_with_repair(config, |_| RecoveryRepair::Unavailable)
}

/// Load a JSON metadata file and allow deterministic caller-specific repair.
#[must_use]
pub fn load_json_with_repair<T, F>(config: &RecoveryLoadConfig<'_>, repair: F) -> RecoveryLoad<T>
where
    T: DeserializeOwned + Default,
    F: FnOnce(RecoveryRepairContext<'_>) -> RecoveryRepair<T>,
{
    match fs_metadata::path_status(config.path) {
        Ok(PathStatus::Missing) => RecoveryLoad {
            value: T::default(),
            outcome: RecoveryLoadOutcome::MissingDefault,
            diagnostics: Vec::new(),
        },
        Ok(PathStatus::Directory | PathStatus::Other) => default_after_problem(
            config,
            &RecoveryProblem::UnsupportedFileKind {
                status: fs_metadata::path_status(config.path).unwrap_or(PathStatus::Other),
            },
            None,
            repair,
        ),
        Ok(PathStatus::File) => load_existing_json_file(config, repair),
        Err(error) => default_after_problem(
            config,
            &RecoveryProblem::Unreadable {
                detail: error.to_string(),
            },
            None,
            repair,
        ),
    }
}

/// Load an enveloped JSON metadata file, defaulting with diagnostics on failure.
#[must_use]
pub fn load_enveloped_json_or_default<T>(
    config: &RecoveryLoadConfig<'_>,
    expected_kind: &'static str,
) -> RecoveryLoad<T>
where
    T: DeserializeOwned + Default,
{
    load_enveloped_json_with_repair(config, expected_kind, |_| RecoveryRepair::Unavailable)
}

/// Load an optional enveloped JSON metadata file.
///
/// Missing files return `None` without diagnostics. Present files must still be
/// supported v1 envelopes; pre-public bare JSON is preserved and returned as
/// absent instead of being parsed as a compatibility shape.
#[must_use]
pub fn load_enveloped_json_optional<T>(
    config: &RecoveryLoadConfig<'_>,
    expected_kind: &'static str,
) -> RecoveryLoad<Option<T>>
where
    T: DeserializeOwned,
{
    load_enveloped_json_optional_accepting(config, expected_kind, &[])
}

/// Load an optional enveloped JSON metadata file with explicit legacy kinds.
///
/// This keeps compatibility decisions at the call site while preserving the
/// same recovery handling used by strict-kind loads.
#[must_use]
pub fn load_enveloped_json_optional_accepting<T>(
    config: &RecoveryLoadConfig<'_>,
    expected_kind: &'static str,
    accepted_legacy_kinds: &[&'static str],
) -> RecoveryLoad<Option<T>>
where
    T: DeserializeOwned,
{
    load_enveloped_json_with_repair_accepting(config, expected_kind, accepted_legacy_kinds, |_| {
        RecoveryRepair::Unavailable
    })
}

/// Load an enveloped JSON metadata file and allow deterministic repair.
#[must_use]
pub fn load_enveloped_json_with_repair<T, F>(
    config: &RecoveryLoadConfig<'_>,
    expected_kind: &'static str,
    repair: F,
) -> RecoveryLoad<T>
where
    T: DeserializeOwned + Default,
    F: FnOnce(RecoveryRepairContext<'_>) -> RecoveryRepair<T>,
{
    load_enveloped_json_with_repair_accepting(config, expected_kind, &[], repair)
}

/// Load an enveloped JSON metadata file while accepting explicit legacy kinds.
#[must_use]
pub fn load_enveloped_json_with_repair_accepting<T, F>(
    config: &RecoveryLoadConfig<'_>,
    expected_kind: &'static str,
    accepted_legacy_kinds: &[&'static str],
    repair: F,
) -> RecoveryLoad<T>
where
    T: DeserializeOwned + Default,
    F: FnOnce(RecoveryRepairContext<'_>) -> RecoveryRepair<T>,
{
    match fs_metadata::path_status(config.path) {
        Ok(PathStatus::Missing) => RecoveryLoad {
            value: T::default(),
            outcome: RecoveryLoadOutcome::MissingDefault,
            diagnostics: Vec::new(),
        },
        Ok(PathStatus::Directory | PathStatus::Other) => default_after_problem(
            config,
            &RecoveryProblem::UnsupportedFileKind {
                status: fs_metadata::path_status(config.path).unwrap_or(PathStatus::Other),
            },
            None,
            repair,
        ),
        Ok(PathStatus::File) => {
            load_existing_enveloped_json_file(config, expected_kind, accepted_legacy_kinds, repair)
        }
        Err(error) => default_after_problem(
            config,
            &RecoveryProblem::Unreadable {
                detail: error.to_string(),
            },
            None,
            repair,
        ),
    }
}

/// Write recovery metadata through the same durable JSON path as other state.
///
/// Callers should only use this after checking `replacement_allowed()` on the
/// load result that made the write necessary.
///
/// # Errors
///
/// Returns an error when the parent directory is absent or unwritable, the value
/// cannot serialize, or the durable replacement fails.
pub fn save_json_path<T: Serialize>(path: &Path, value: &T) -> Result<(), RecoveryMetadataError> {
    let parent = path
        .parent()
        .ok_or_else(|| RecoveryMetadataError::MissingParent {
            path: path.to_path_buf(),
        })?;
    fs_write::create_dir_all_durable(parent).map_err(|source| {
        RecoveryMetadataError::CreateDir {
            path: parent.to_path_buf(),
            source,
        }
    })?;
    fs_write::atomic_replace_stream(path, WriteLabel::JSON, |writer| {
        serde_json::to_writer_pretty(writer, value).map_err(io::Error::other)
    })
    .map_err(|error| RecoveryMetadataError::Write {
        path: path.to_path_buf(),
        source: error.into_io_error(),
    })
}

/// Write a v1 envelope after preserving unsupported current metadata if needed.
///
/// This helper is intentionally stricter than a plain atomic replace: callers
/// get an error when an existing unsupported file cannot be quarantined or
/// copied first, so default v1 state never overwrites the only evidence of old
/// or damaged metadata.
///
/// # Errors
///
/// Returns an error when the current file is unsafe to replace, the parent
/// directory cannot be created, serialization fails, or the durable write fails.
pub fn save_enveloped_json_path<T: Serialize + DeserializeOwned>(
    config: &RecoveryLoadConfig<'_>,
    expected_kind: &'static str,
    value: &T,
) -> Result<Vec<RecoveryDiagnostic>, RecoveryMetadataError> {
    save_enveloped_json_path_as::<T, T>(config, expected_kind, value)
}

/// Variant of [`save_enveloped_json_path`] allowing a borrowed serializable view
/// (`Value`) while validating existing files against `Expected`.
///
/// # Errors
///
/// Same failure modes as [`save_enveloped_json_path`].
pub fn save_enveloped_json_path_as<Expected: DeserializeOwned, Value: Serialize + ?Sized>(
    config: &RecoveryLoadConfig<'_>,
    expected_kind: &'static str,
    value: &Value,
) -> Result<Vec<RecoveryDiagnostic>, RecoveryMetadataError> {
    save_enveloped_json_inner::<Expected, Value>(config, expected_kind, &[], value)
}

/// Write a v1 envelope while accepting explicit legacy kinds for replacement.
///
/// The new file is always written with `expected_kind`; legacy kinds only make
/// an existing compatible envelope safe to replace.
///
/// # Errors
///
/// Returns an error when the current file is unsafe to replace, the parent
/// directory cannot be created, serialization fails, or the durable write fails.
pub fn save_enveloped_json_path_accepting<T: Serialize + DeserializeOwned>(
    config: &RecoveryLoadConfig<'_>,
    expected_kind: &'static str,
    accepted_legacy_kinds: &[&'static str],
    value: &T,
) -> Result<Vec<RecoveryDiagnostic>, RecoveryMetadataError> {
    save_enveloped_json_inner::<T, T>(config, expected_kind, accepted_legacy_kinds, value)
}

fn save_enveloped_json_inner<Expected: DeserializeOwned, Value: Serialize + ?Sized>(
    config: &RecoveryLoadConfig<'_>,
    expected_kind: &'static str,
    accepted_legacy_kinds: &[&'static str],
    value: &Value,
) -> Result<Vec<RecoveryDiagnostic>, RecoveryMetadataError> {
    let preparation = prepare_enveloped_json_replacement_accepting::<Expected>(
        config,
        expected_kind,
        accepted_legacy_kinds,
    );
    if !preparation.replacement_allowed() {
        let detail = preparation
            .diagnostics
            .iter()
            .map(RecoveryDiagnostic::summary)
            .collect::<Vec<_>>()
            .join("; ");
        return Err(RecoveryMetadataError::UnsafeReplacement {
            path: config.path.to_path_buf(),
            detail,
        });
    }

    let envelope = JsonEnvelopeRef::new(expected_kind, value);
    save_json_path(config.path, &envelope)?;
    Ok(preparation.diagnostics)
}

/// Check whether an existing path can be safely replaced by a v1 envelope.
#[must_use]
pub fn prepare_enveloped_json_replacement<T>(
    config: &RecoveryLoadConfig<'_>,
    expected_kind: &'static str,
) -> RecoveryLoad<()>
where
    T: DeserializeOwned,
{
    prepare_enveloped_json_replacement_accepting::<T>(config, expected_kind, &[])
}

/// Check whether an existing path can be safely replaced by a v1 envelope.
#[must_use]
pub fn prepare_enveloped_json_replacement_accepting<T>(
    config: &RecoveryLoadConfig<'_>,
    expected_kind: &'static str,
    accepted_legacy_kinds: &[&'static str],
) -> RecoveryLoad<()>
where
    T: DeserializeOwned,
{
    match fs_metadata::path_status(config.path) {
        Ok(PathStatus::Missing) => RecoveryLoad {
            value: (),
            outcome: RecoveryLoadOutcome::MissingDefault,
            diagnostics: Vec::new(),
        },
        Ok(PathStatus::Directory | PathStatus::Other) => default_after_problem(
            config,
            &RecoveryProblem::UnsupportedFileKind {
                status: fs_metadata::path_status(config.path).unwrap_or(PathStatus::Other),
            },
            None,
            |_| RecoveryRepair::Unavailable,
        ),
        Ok(PathStatus::File) => load_existing_enveloped_json_file_for_replacement::<T>(
            config,
            expected_kind,
            accepted_legacy_kinds,
        ),
        Err(error) => default_after_problem(
            config,
            &RecoveryProblem::Unreadable {
                detail: error.to_string(),
            },
            None,
            |_| RecoveryRepair::Unavailable,
        ),
    }
}

/// Load one existing JSON metadata file through the bounded recovery state machine.
fn load_existing_json_file<T, F>(config: &RecoveryLoadConfig<'_>, repair: F) -> RecoveryLoad<T>
where
    T: DeserializeOwned + Default,
    F: FnOnce(RecoveryRepairContext<'_>) -> RecoveryRepair<T>,
{
    match fs_metadata::file_facts(config.path) {
        Ok(facts) if facts.byte_size > config.max_bytes.as_bytes() => {
            return default_after_problem(
                config,
                &RecoveryProblem::Oversized {
                    size_bytes: Bytes::from_bytes(facts.byte_size),
                    max_bytes: config.max_bytes,
                },
                None,
                repair,
            );
        }
        Ok(_) => {}
        Err(error) => {
            return default_after_problem(
                config,
                &RecoveryProblem::Unreadable {
                    detail: error.to_string(),
                },
                None,
                repair,
            );
        }
    }

    let bytes = match fs_read::bytes(config.path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return RecoveryLoad {
                value: T::default(),
                outcome: RecoveryLoadOutcome::MissingDefault,
                diagnostics: Vec::new(),
            };
        }
        Err(error) => {
            return default_after_problem(
                config,
                &RecoveryProblem::Unreadable {
                    detail: error.to_string(),
                },
                None,
                repair,
            );
        }
    };

    match serde_json::from_slice(&bytes) {
        Ok(value) => RecoveryLoad {
            value,
            outcome: RecoveryLoadOutcome::Loaded,
            diagnostics: Vec::new(),
        },
        Err(error) => default_after_problem(
            config,
            &RecoveryProblem::Malformed {
                detail: error.to_string(),
            },
            Some(&bytes),
            repair,
        ),
    }
}

/// Load one existing v1 envelope through the bounded recovery state machine.
fn load_existing_enveloped_json_file<T, F>(
    config: &RecoveryLoadConfig<'_>,
    expected_kind: &'static str,
    accepted_legacy_kinds: &[&'static str],
    repair: F,
) -> RecoveryLoad<T>
where
    T: DeserializeOwned + Default,
    F: FnOnce(RecoveryRepairContext<'_>) -> RecoveryRepair<T>,
{
    match fs_metadata::file_facts(config.path) {
        Ok(facts) if facts.byte_size > config.max_bytes.as_bytes() => {
            return default_after_problem(
                config,
                &RecoveryProblem::Oversized {
                    size_bytes: Bytes::from_bytes(facts.byte_size),
                    max_bytes: config.max_bytes,
                },
                None,
                repair,
            );
        }
        Ok(_) => {}
        Err(error) => {
            return default_after_problem(
                config,
                &RecoveryProblem::Unreadable {
                    detail: error.to_string(),
                },
                None,
                repair,
            );
        }
    }

    let bytes = match fs_read::bytes(config.path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return RecoveryLoad {
                value: T::default(),
                outcome: RecoveryLoadOutcome::MissingDefault,
                diagnostics: Vec::new(),
            };
        }
        Err(error) => {
            return default_after_problem(
                config,
                &RecoveryProblem::Unreadable {
                    detail: error.to_string(),
                },
                None,
                repair,
            );
        }
    };

    match json_format::parse_v1_payload_accepting(&bytes, expected_kind, accepted_legacy_kinds) {
        Ok(value) => RecoveryLoad {
            value,
            outcome: RecoveryLoadOutcome::Loaded,
            diagnostics: Vec::new(),
        },
        Err(error) => {
            let problem = recovery_problem_from_json_format(error);
            default_after_problem(config, &problem, Some(&bytes), repair)
        }
    }
}

/// Validate an existing v1 envelope before allowing a save to replace it.
///
/// This uses the caller's concrete payload type instead of `serde_json::Value`
/// so correct-kind envelopes with damaged `data` still get preserved before a
/// v1 replacement is written.
fn load_existing_enveloped_json_file_for_replacement<T>(
    config: &RecoveryLoadConfig<'_>,
    expected_kind: &'static str,
    accepted_legacy_kinds: &[&'static str],
) -> RecoveryLoad<()>
where
    T: DeserializeOwned,
{
    match fs_metadata::file_facts(config.path) {
        Ok(facts) if facts.byte_size > config.max_bytes.as_bytes() => {
            return default_after_problem(
                config,
                &RecoveryProblem::Oversized {
                    size_bytes: Bytes::from_bytes(facts.byte_size),
                    max_bytes: config.max_bytes,
                },
                None,
                |_| RecoveryRepair::Unavailable,
            );
        }
        Ok(_) => {}
        Err(error) => {
            return default_after_problem(
                config,
                &RecoveryProblem::Unreadable {
                    detail: error.to_string(),
                },
                None,
                |_| RecoveryRepair::Unavailable,
            );
        }
    }

    let bytes = match fs_read::bytes(config.path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return RecoveryLoad {
                value: (),
                outcome: RecoveryLoadOutcome::MissingDefault,
                diagnostics: Vec::new(),
            };
        }
        Err(error) => {
            return default_after_problem(
                config,
                &RecoveryProblem::Unreadable {
                    detail: error.to_string(),
                },
                None,
                |_| RecoveryRepair::Unavailable,
            );
        }
    };

    match json_format::parse_v1_payload_accepting::<T>(&bytes, expected_kind, accepted_legacy_kinds)
    {
        Ok(_) => RecoveryLoad {
            value: (),
            outcome: RecoveryLoadOutcome::Loaded,
            diagnostics: Vec::new(),
        },
        Err(error) => {
            let problem = recovery_problem_from_json_format(error);
            default_after_problem(config, &problem, Some(&bytes), |_| {
                RecoveryRepair::Unavailable
            })
        }
    }
}

fn recovery_problem_from_json_format(error: JsonFormatError) -> RecoveryProblem {
    match error {
        JsonFormatError::Malformed { detail } => RecoveryProblem::Malformed { detail },
        JsonFormatError::UnsupportedFormat { detail } => {
            RecoveryProblem::UnsupportedFormat { detail }
        }
        JsonFormatError::UnsupportedVersion {
            version,
            supported_versions,
        } => RecoveryProblem::UnsupportedVersion {
            version,
            supported_versions,
        },
    }
}

/// Preserve damaged metadata, run the caller repair hook, and return a default or repaired value.
fn default_after_problem<T, F>(
    config: &RecoveryLoadConfig<'_>,
    problem: &RecoveryProblem,
    bytes: Option<&[u8]>,
    repair: F,
) -> RecoveryLoad<T>
where
    T: Default,
    F: FnOnce(RecoveryRepairContext<'_>) -> RecoveryRepair<T>,
{
    let preservation = preserve_original(config, problem, bytes);
    let base = RecoveryDiagnostic::with_preservation(
        config.class,
        config.path,
        problem.clone(),
        preservation.clone(),
    );

    let context = RecoveryRepairContext {
        class: config.class,
        path: config.path,
        bytes,
        problem,
        preservation: &preservation,
    };

    match repair(context) {
        RecoveryRepair::Unavailable => RecoveryLoad {
            value: T::default(),
            outcome: outcome_for_preservation(&preservation),
            diagnostics: vec![base],
        },
        RecoveryRepair::Skipped { mut diagnostics } => {
            let mut all = vec![base];
            all.append(&mut diagnostics);
            RecoveryLoad {
                value: T::default(),
                outcome: outcome_for_preservation(&preservation),
                diagnostics: all,
            }
        }
        RecoveryRepair::Repaired {
            value,
            mut diagnostics,
        } => {
            let mut all = vec![base];
            all.append(&mut diagnostics);
            RecoveryLoad {
                value,
                outcome: RecoveryLoadOutcome::Partial,
                diagnostics: all,
            }
        }
    }
}

fn outcome_for_preservation(preservation: &RecoveryPreservation) -> RecoveryLoadOutcome {
    if preservation.allows_replacement() {
        RecoveryLoadOutcome::QuarantinedDefault
    } else {
        RecoveryLoadOutcome::PreservedDefault
    }
}

/// Move damaged metadata out of the normal load path before callers write replacements.
///
/// If durable rename fails but bounded bytes were already read, copying those
/// bytes to quarantine still preserves evidence; callers must honor
/// `replacement_allowed()` before writing any repaired/default value.
fn preserve_original(
    config: &RecoveryLoadConfig<'_>,
    problem: &RecoveryProblem,
    bytes: Option<&[u8]>,
) -> RecoveryPreservation {
    if matches!(
        problem,
        RecoveryProblem::UnsupportedFileKind { .. } | RecoveryProblem::Unreadable { .. }
    ) {
        return RecoveryPreservation::PreservedInPlace;
    }

    let quarantine_dir = config.quarantine_dir();
    if let Err(error) = fs_write::create_dir_all_durable(&quarantine_dir) {
        return RecoveryPreservation::Failed {
            detail: format!(
                "failed to create quarantine directory {}: {error}",
                quarantine_dir.display()
            ),
        };
    }

    let quarantine_path = match next_quarantine_path(&quarantine_dir, config, problem) {
        Ok(path) => path,
        Err(error) => {
            return RecoveryPreservation::Failed {
                detail: format!("failed to allocate quarantine path: {error}"),
            };
        }
    };

    match fs_write::rename_durable(config.path, &quarantine_path) {
        Ok(()) => RecoveryPreservation::Quarantined {
            path: quarantine_path,
        },
        Err(rename_error) => match bytes {
            Some(bytes) => {
                match fs_write::atomic_replace(
                    &quarantine_path,
                    WriteLabel::RECOVERY_QUARANTINE,
                    bytes,
                ) {
                    Ok(()) => RecoveryPreservation::CopiedToQuarantine {
                        path: quarantine_path,
                    },
                    Err(copy_error) => RecoveryPreservation::Failed {
                        detail: format!(
                            "rename failed: {rename_error}; copy failed: {}",
                            copy_error.into_io_error()
                        ),
                    },
                }
            }
            None => RecoveryPreservation::Failed {
                detail: format!(
                    "rename failed and no bounded bytes were available: {rename_error}"
                ),
            },
        },
    }
}

/// Copy `config.path` into the quarantine as evidence of `problem`, leaving
/// the original where it is (at most `config.max_bytes`).
///
/// A caller that must keep the original in place, because a cleanup marker
/// or a later pass still reads it, records this preservation instead of
/// moving the file. Returns the diagnostic with its preservation outcome.
#[must_use]
pub fn copy_into_quarantine(
    config: &RecoveryLoadConfig<'_>,
    problem: RecoveryProblem,
) -> RecoveryDiagnostic {
    let preservation = copy_original_into_quarantine(config, &problem);
    RecoveryDiagnostic::with_preservation(config.class, config.path, problem, preservation)
}

fn copy_original_into_quarantine(
    config: &RecoveryLoadConfig<'_>,
    problem: &RecoveryProblem,
) -> RecoveryPreservation {
    let capacity_hint = fs_metadata::file_stat(config.path)
        .map_or(0, |facts| facts.byte_size)
        .min(config.max_bytes.as_bytes());
    let bytes = match fs_read::bounded_bytes(
        config.path,
        config.max_bytes.as_bytes(),
        capacity_hint,
        || false,
    ) {
        Ok(bytes) => bytes,
        Err(error) => {
            return RecoveryPreservation::Failed {
                detail: format!("failed to read the original for quarantine: {error}"),
            };
        }
    };
    let quarantine_dir = config.quarantine_dir();
    if let Err(error) = fs_write::create_dir_all_durable(&quarantine_dir) {
        return RecoveryPreservation::Failed {
            detail: format!(
                "failed to create quarantine directory {}: {error}",
                quarantine_dir.display()
            ),
        };
    }
    let quarantine_path = match next_quarantine_path(&quarantine_dir, config, problem) {
        Ok(path) => path,
        Err(error) => {
            return RecoveryPreservation::Failed {
                detail: format!("failed to allocate quarantine path: {error}"),
            };
        }
    };
    match fs_write::atomic_replace(&quarantine_path, WriteLabel::RECOVERY_QUARANTINE, &bytes) {
        Ok(()) => RecoveryPreservation::CopiedKeepingOriginal {
            path: quarantine_path,
        },
        Err(error) => RecoveryPreservation::Failed {
            detail: format!("copy failed: {}", error.into_io_error()),
        },
    }
}

/// Allocate a unique quarantine filename without overwriting earlier evidence.
fn next_quarantine_path(
    quarantine_dir: &Path,
    config: &RecoveryLoadConfig<'_>,
    problem: &RecoveryProblem,
) -> io::Result<PathBuf> {
    for attempt in 0..MAX_QUARANTINE_NAME_ATTEMPTS {
        let name = quarantine_file_name(config, problem, attempt);
        let candidate = quarantine_dir.join(name);
        match fs_metadata::path_status(&candidate) {
            Ok(PathStatus::Missing) => return Ok(candidate),
            Ok(PathStatus::File | PathStatus::Directory | PathStatus::Other) => {}
            Err(error) => return Err(error),
        }
    }

    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not find a free quarantine filename",
    ))
}

/// Build the human-inspectable quarantine filename for one recovery problem.
fn quarantine_file_name(
    config: &RecoveryLoadConfig<'_>,
    problem: &RecoveryProblem,
    attempt: u32,
) -> String {
    let now_nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let hash = quarantine_hash(config, problem);
    let extension = sanitized_extension(config.path);
    let suffix = if attempt == 0 {
        String::new()
    } else {
        format!("-{attempt}")
    };
    format!(
        "{now_nanos}-{}-{}-{hash:016x}{suffix}.{extension}",
        config.class.slug(),
        problem.category()
    )
}

fn quarantine_hash(config: &RecoveryLoadConfig<'_>, problem: &RecoveryProblem) -> u64 {
    let mut hasher = DefaultHasher::new();
    config.path.hash(&mut hasher);
    config.class.slug().hash(&mut hasher);
    problem.category().hash(&mut hasher);
    hasher.finish()
}

fn sanitized_extension(path: &Path) -> String {
    let extension = path
        .extension()
        .and_then(OsStr::to_str)
        .map(sanitize_component)
        .filter(|extension| !extension.is_empty());

    extension.unwrap_or_else(|| "metadata".to_string())
}

fn sanitize_component(component: &str) -> String {
    component
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '-'
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filesystem::fixture;
    use crate::persistence::json_format::KIND_SESSION;
    use serde::{Deserialize, Serialize};
    use tempfile::TempDir;

    #[derive(Debug, Default, Serialize, Deserialize, Eq, PartialEq)]
    struct TestMetadata {
        name: String,
        count: u32,
    }

    fn config<'a>(data_dir: &'a Path, path: &'a Path) -> RecoveryLoadConfig<'a> {
        RecoveryLoadConfig::new(data_dir, path, RecoveryMetadataClass::Session)
    }

    #[test]
    fn default_metadata_cap_is_sixteen_mib() {
        assert_eq!(DEFAULT_MAX_METADATA_BYTES, 16 * 1024 * 1024);
    }

    #[test]
    fn metadata_class_slugs_and_labels_are_stable_and_distinct() {
        let cases = [
            (
                RecoveryMetadataClass::WorkspaceState,
                "workspace-state",
                "workspace state",
            ),
            (
                RecoveryMetadataClass::SavedSearches,
                "saved-searches",
                "saved searches",
            ),
            (
                RecoveryMetadataClass::SearchHistory,
                "search-history",
                "recent search history",
            ),
            (RecoveryMetadataClass::Session, "session", "session"),
            (
                RecoveryMetadataClass::DraftManifest,
                "draft-manifest",
                "draft manifest",
            ),
            (
                RecoveryMetadataClass::BookmarkSidecar,
                "bookmark-sidecar",
                "bookmark sidecar",
            ),
            (
                RecoveryMetadataClass::DocumentNoteSidecar,
                "document-note-sidecar",
                "document note",
            ),
            (
                RecoveryMetadataClass::FolderNoteSidecar,
                "folder-note-sidecar",
                "folder note",
            ),
            (
                RecoveryMetadataClass::LocalHistoryIndex,
                "local-history-index",
                "local history",
            ),
            (
                RecoveryMetadataClass::ReplaceAllUndoJournal,
                "replace-all-undo-journal",
                "replace undo journal",
            ),
            (
                RecoveryMetadataClass::MigrationLedger,
                "migration-ledger",
                "migration ledger",
            ),
        ];
        let mut slugs = Vec::new();

        for (class, expected_slug, expected_label) in cases {
            let slug = class.slug();
            let label = class.label();

            assert_eq!(slug, expected_slug);
            assert_eq!(label, expected_label);
            assert!(!slug.is_empty());
            assert!(!label.is_empty());
            assert_eq!(slug, sanitize_component(slug));
            slugs.push(slug);
        }

        slugs.sort_unstable();
        slugs.dedup();
        assert_eq!(slugs.len(), cases.len());
    }

    #[test]
    fn missing_metadata_returns_default_without_diagnostic() {
        let dir = TempDir::new().expect("tempdir");
        let path = dir.path().join("session.json");

        let result: RecoveryLoad<TestMetadata> = load_json_or_default(&config(dir.path(), &path));

        assert_eq!(result.outcome, RecoveryLoadOutcome::MissingDefault);
        assert_eq!(result.value, TestMetadata::default());
        assert!(result.diagnostics.is_empty());
        assert!(result.replacement_allowed());
    }

    #[test]
    fn valid_metadata_loads_without_diagnostic() {
        let dir = TempDir::new().expect("tempdir");
        let path = dir.path().join("session.json");
        fixture::write_text(&path, r#"{"name":"ok","count":7}"#);

        let result: RecoveryLoad<TestMetadata> = load_json_or_default(&config(dir.path(), &path));

        assert_eq!(result.outcome, RecoveryLoadOutcome::Loaded);
        assert_eq!(
            result.value,
            TestMetadata {
                name: "ok".to_string(),
                count: 7
            }
        );
        assert!(result.diagnostics.is_empty());
    }

    #[test]
    fn valid_metadata_loads_at_exact_size_limit() {
        let dir = TempDir::new().expect("tempdir");
        let path = dir.path().join("session.json");
        let bytes = br#"{"name":"exact","count":8}"#;
        fixture::write_bytes(&path, bytes);

        let result: RecoveryLoad<TestMetadata> = load_json_or_default(
            &config(dir.path(), &path).with_max_bytes(Bytes::from_usize_saturating(bytes.len())),
        );

        assert_eq!(result.outcome, RecoveryLoadOutcome::Loaded);
        assert_eq!(
            result.value,
            TestMetadata {
                name: "exact".to_string(),
                count: 8
            }
        );
        assert!(result.diagnostics.is_empty());
        assert!(result.replacement_allowed());
    }

    #[test]
    fn malformed_metadata_is_quarantined_before_default() {
        let dir = TempDir::new().expect("tempdir");
        let path = dir.path().join("session.json");
        fixture::write_text(&path, "not json");

        let result: RecoveryLoad<TestMetadata> = load_json_or_default(&config(dir.path(), &path));

        assert_eq!(result.outcome, RecoveryLoadOutcome::QuarantinedDefault);
        assert_eq!(result.value, TestMetadata::default());
        assert_eq!(result.diagnostics.len(), 1);
        assert!(matches!(
            result.diagnostics[0].problem,
            RecoveryProblem::Malformed { .. }
        ));
        let quarantine_path = result.diagnostics[0]
            .preservation
            .quarantine_path()
            .expect("quarantine path");
        assert_eq!(fixture::read_text(quarantine_path), "not json");
        assert!(result.replacement_allowed());
    }

    #[test]
    fn quarantine_failure_preserves_original_and_disallows_replacement() {
        let dir = TempDir::new().expect("tempdir");
        let path = dir.path().join("session.json");
        let blocked_quarantine = dir.path().join("not-a-dir");
        fixture::write_text(&path, "not json");
        fixture::write_text(&blocked_quarantine, "blocks create_dir_all");

        let result: RecoveryLoad<TestMetadata> = load_json_or_default(
            &config(dir.path(), &path).with_quarantine_dir(&blocked_quarantine),
        );

        assert_eq!(result.outcome, RecoveryLoadOutcome::PreservedDefault);
        assert_eq!(fixture::read_text(&path), "not json");
        assert!(!result.replacement_allowed());
        assert!(matches!(
            result.diagnostics[0].preservation,
            RecoveryPreservation::Failed { .. }
        ));
    }

    #[test]
    fn non_file_metadata_path_is_rejected_without_overwrite() {
        let dir = TempDir::new().expect("tempdir");
        let path = dir.path().join("session.json");
        fixture::create_dir(&path);

        let result: RecoveryLoad<TestMetadata> = load_json_or_default(&config(dir.path(), &path));

        assert_eq!(result.outcome, RecoveryLoadOutcome::PreservedDefault);
        assert!(matches!(
            result.diagnostics[0].problem,
            RecoveryProblem::UnsupportedFileKind {
                status: PathStatus::Directory
            }
        ));
        assert!(!result.replacement_allowed());
        assert!(fs_metadata::path_status(&path).is_ok_and(PathStatus::is_directory));
    }

    #[test]
    fn metadata_errors_are_reported_as_unreadable() {
        let dir = TempDir::new().expect("tempdir");
        let file_parent = dir.path().join("not-a-directory");
        fixture::write_text(&file_parent, "parent is a file");
        let path = file_parent.join("session.json");

        let result: RecoveryLoad<TestMetadata> = load_json_or_default(&config(dir.path(), &path));

        assert_eq!(result.outcome, RecoveryLoadOutcome::PreservedDefault);
        assert!(matches!(
            result.diagnostics[0].problem,
            RecoveryProblem::Unreadable { .. }
        ));
        assert!(!result.replacement_allowed());
    }

    #[test]
    fn unreadable_existing_metadata_file_is_preserved_in_place_without_quarantine() {
        let dir = TempDir::new().expect("tempdir");
        let path = dir.path().join("manifest.json");
        fixture::write_text(&path, "{\"drafts\":[]}");

        let plan = crate::filesystem::backend_tap::TapPlan::record().inject(
            crate::filesystem::backend_tap::Address::ScopeWide { call: 0 },
            crate::filesystem::backend_tap::Injected::FAIL,
        );
        let guard = crate::filesystem::backend_tap::install(plan);
        let result: RecoveryLoad<TestMetadata> = load_json_or_default(&config(dir.path(), &path));
        let _trace = guard.finish();

        assert_eq!(result.outcome, RecoveryLoadOutcome::PreservedDefault);
        assert!(matches!(
            result.diagnostics[0].problem,
            RecoveryProblem::Unreadable { .. }
        ));
        assert_eq!(
            result.diagnostics[0].preservation,
            RecoveryPreservation::PreservedInPlace
        );
        assert!(!result.replacement_allowed());
        assert_eq!(fixture::read_text(&path), "{\"drafts\":[]}");
    }

    #[test]
    fn oversized_metadata_is_not_read_and_can_be_quarantined() {
        let dir = TempDir::new().expect("tempdir");
        let path = dir.path().join("session.json");
        fixture::write_text(&path, "123456789");

        let result: RecoveryLoad<TestMetadata> =
            load_json_or_default(&config(dir.path(), &path).with_max_bytes(Bytes::from_bytes(4)));

        assert_eq!(result.outcome, RecoveryLoadOutcome::QuarantinedDefault);
        assert!(matches!(
            result.diagnostics[0].problem,
            RecoveryProblem::Oversized {
                size_bytes,
                max_bytes,
            } if size_bytes == Bytes::from_bytes(9) && max_bytes == Bytes::from_bytes(4)
        ));
        let quarantine_path = result.diagnostics[0]
            .preservation
            .quarantine_path()
            .expect("quarantine path");
        assert_eq!(fixture::read_text(quarantine_path), "123456789");
    }

    #[test]
    fn enveloped_metadata_loads_at_exact_size_limit() {
        let dir = TempDir::new().expect("tempdir");
        let path = dir.path().join("session.json");
        let value = TestMetadata {
            name: "enveloped".to_string(),
            count: 9,
        };
        let bytes = serde_json::to_vec(&JsonEnvelopeRef::new(KIND_SESSION, &value))
            .expect("session envelope");
        fixture::write_bytes(&path, &bytes);

        let result: RecoveryLoad<TestMetadata> = load_enveloped_json_or_default(
            &config(dir.path(), &path).with_max_bytes(Bytes::from_usize_saturating(bytes.len())),
            KIND_SESSION,
        );

        assert_eq!(result.outcome, RecoveryLoadOutcome::Loaded);
        assert_eq!(result.value, value);
        assert!(result.diagnostics.is_empty());
        assert!(result.replacement_allowed());
    }

    #[test]
    fn repair_hook_can_return_partial_value_after_preservation() {
        let dir = TempDir::new().expect("tempdir");
        let path = dir.path().join("session.json");
        fixture::write_text(&path, "not json");

        let result: RecoveryLoad<TestMetadata> =
            load_json_with_repair(&config(dir.path(), &path), |context| {
                assert_eq!(context.class, RecoveryMetadataClass::Session);
                assert!(context.bytes.is_some());
                assert!(matches!(context.problem, RecoveryProblem::Malformed { .. }));
                assert!(context.preservation.allows_replacement());
                RecoveryRepair::Repaired {
                    value: TestMetadata {
                        name: "repaired".to_string(),
                        count: 1,
                    },
                    diagnostics: vec![RecoveryDiagnostic::repaired(
                        context.class,
                        context.path,
                        "rebuilt from deterministic evidence",
                    )],
                }
            });

        assert_eq!(result.outcome, RecoveryLoadOutcome::Partial);
        assert_eq!(result.value.name, "repaired");
        assert_eq!(result.diagnostics.len(), 2);
        assert!(matches!(
            result.diagnostics[1].problem,
            RecoveryProblem::Repaired { .. }
        ));
    }

    #[test]
    fn save_json_path_writes_pretty_recovery_metadata() {
        let dir = TempDir::new().expect("tempdir");
        let path = dir.path().join("nested").join("state.json");
        let value = TestMetadata {
            name: "saved".to_string(),
            count: 3,
        };

        save_json_path(&path, &value).expect("save recovery metadata");

        let text = fixture::read_text(&path);
        assert!(text.contains('\n'));
        let loaded: TestMetadata = serde_json::from_str(&text).expect("parse saved JSON");
        assert_eq!(loaded, value);
    }

    #[test]
    fn save_enveloped_json_path_preserves_matching_kind_with_bad_payload() {
        let dir = TempDir::new().expect("tempdir");
        let path = dir.path().join("session.json");
        fixture::write_text(
            &path,
            r#"{"kind":"dev.cominotti.lushtext.session","version":1,"data":"bad"}"#,
        );
        let value = TestMetadata {
            name: "replacement".to_string(),
            count: 4,
        };

        let diagnostics =
            save_enveloped_json_path(&config(dir.path(), &path), KIND_SESSION, &value)
                .expect("save replacement after preserving bad payload");

        assert!(matches!(
            diagnostics[0].problem,
            RecoveryProblem::UnsupportedFormat { .. }
        ));
        let quarantine_path = diagnostics[0]
            .preservation
            .quarantine_path()
            .expect("bad v1 payload quarantine path");
        assert!(fixture::read_text(quarantine_path).contains(r#""data":"bad""#));
        let loaded: TestMetadata =
            load_enveloped_json_or_default(&config(dir.path(), &path), KIND_SESSION).value;
        assert_eq!(loaded, value);
    }

    #[test]
    fn prepare_enveloped_replacement_allows_file_at_exact_size_limit() {
        let dir = TempDir::new().expect("tempdir");
        let path = dir.path().join("session.json");
        let existing = TestMetadata {
            name: "existing".to_string(),
            count: 5,
        };
        let bytes =
            serde_json::to_vec(&JsonEnvelopeRef::new(KIND_SESSION, &existing)).expect("envelope");
        fixture::write_bytes(&path, &bytes);

        let result: RecoveryLoad<()> = prepare_enveloped_json_replacement::<TestMetadata>(
            &config(dir.path(), &path).with_max_bytes(Bytes::from_usize_saturating(bytes.len())),
            KIND_SESSION,
        );

        assert_eq!(result.outcome, RecoveryLoadOutcome::Loaded);
        assert!(result.diagnostics.is_empty());
        assert!(result.replacement_allowed());
    }

    #[test]
    fn save_enveloped_json_path_preserves_oversized_current_file_before_replacement() {
        let dir = TempDir::new().expect("tempdir");
        let path = dir.path().join("session.json");
        fixture::write_text(&path, "123456789");
        let value = TestMetadata {
            name: "replacement".to_string(),
            count: 6,
        };

        let diagnostics = save_enveloped_json_path(
            &config(dir.path(), &path).with_max_bytes(Bytes::from_bytes(4)),
            KIND_SESSION,
            &value,
        )
        .expect("save replacement after preserving oversized metadata");

        assert!(matches!(
            diagnostics[0].problem,
            RecoveryProblem::Oversized {
                size_bytes,
                max_bytes,
            } if size_bytes == Bytes::from_bytes(9) && max_bytes == Bytes::from_bytes(4)
        ));
        let quarantine_path = diagnostics[0]
            .preservation
            .quarantine_path()
            .expect("oversized quarantine path");
        assert_eq!(fixture::read_text(quarantine_path), "123456789");
        let loaded: TestMetadata =
            load_enveloped_json_or_default(&config(dir.path(), &path), KIND_SESSION).value;
        assert_eq!(loaded, value);
    }

    #[test]
    fn quarantine_file_names_keep_class_problem_attempt_hash_and_extension() {
        let dir = TempDir::new().expect("tempdir");
        let path = dir.path().join("session.bad ext!?");
        let config = config(dir.path(), &path);
        let problem = RecoveryProblem::Malformed {
            detail: "bad json".to_string(),
        };
        let first = quarantine_file_name(&config, &problem, 0);
        let retry = quarantine_file_name(&config, &problem, 2);

        assert!(first.contains("-session-malformed-"));
        assert!(first.ends_with(".bad-ext--"));
        assert!(!first.contains("-0.bad-ext--"));
        assert!(retry.contains("-session-malformed-"));
        assert!(retry.ends_with("-2.bad-ext--"));
    }

    #[test]
    fn quarantine_hash_changes_with_path_class_and_problem_category() {
        let dir = TempDir::new().expect("tempdir");
        let path = dir.path().join("session.json");
        let other_path = dir.path().join("saved-searches.json");
        let session_config = config(dir.path(), &path);
        let other_path_config = config(dir.path(), &other_path);
        let other_class_config =
            RecoveryLoadConfig::new(dir.path(), &path, RecoveryMetadataClass::SavedSearches);
        let malformed = RecoveryProblem::Malformed {
            detail: "bad json".to_string(),
        };
        let oversized = RecoveryProblem::Oversized {
            size_bytes: Bytes::from_bytes(9),
            max_bytes: Bytes::from_bytes(4),
        };

        let base_hash = quarantine_hash(&session_config, &malformed);
        assert_ne!(base_hash, quarantine_hash(&other_path_config, &malformed));
        assert_ne!(base_hash, quarantine_hash(&other_class_config, &malformed));
        assert_ne!(base_hash, quarantine_hash(&session_config, &oversized));
    }

    #[test]
    fn sanitized_quarantine_extensions_preserve_safe_ascii_and_default_when_empty() {
        assert_eq!(
            sanitized_extension(Path::new("saved.search-json_1")),
            "search-json_1"
        );
        assert_eq!(
            sanitized_extension(Path::new("session.bad ext!?")),
            "bad-ext--"
        );
        assert_eq!(sanitized_extension(Path::new("session.")), "metadata");
        assert_eq!(
            sanitize_component("Alpha-09_beta space.dot/slash"),
            "Alpha-09_beta-space-dot-slash"
        );
    }

    #[test]
    fn save_json_path_without_parent_returns_missing_parent_error() {
        let error = save_json_path(Path::new(""), &TestMetadata::default())
            .expect_err("empty path lacks parent directory");
        assert!(matches!(error, RecoveryMetadataError::MissingParent { .. }));
    }

    #[test]
    fn save_enveloped_json_path_returns_unsafe_replacement_when_quarantine_is_blocked() {
        let dir = TempDir::new().expect("tempdir");
        let path = dir.path().join("session.json");
        fixture::write_text(&path, "not valid json");
        // Block quarantine directory creation with a regular file.
        let quarantine = dir.path().join("blocked-quarantine");
        fixture::write_text(&quarantine, "blocker");
        let config = RecoveryLoadConfig::new(dir.path(), &path, RecoveryMetadataClass::Session)
            .with_quarantine_dir(quarantine);

        let error = save_enveloped_json_path(&config, KIND_SESSION, &TestMetadata::default())
            .expect_err("blocked quarantine should prevent unsafe overwrite");
        assert!(matches!(
            error,
            RecoveryMetadataError::UnsafeReplacement { .. }
        ));
    }

    #[test]
    fn copy_into_quarantine_preserves_original_and_disallows_replacement() {
        let dir = TempDir::new().expect("tempdir");
        let path = dir.path().join("journal-entry.json");
        fixture::write_text(&path, "original evidence");
        let cfg = config(dir.path(), &path);

        let diag = copy_into_quarantine(
            &cfg,
            RecoveryProblem::Malformed {
                detail: "corrupt entry".to_string(),
            },
        );

        assert!(!diag.replacement_allowed());
        assert!(matches!(
            diag.preservation,
            RecoveryPreservation::CopiedKeepingOriginal { .. }
        ));
        assert!(diag.preservation.quarantine_path().is_some());
        assert_eq!(fixture::read_text(&path), "original evidence");
    }
}
