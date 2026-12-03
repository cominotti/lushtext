// SPDX-License-Identifier: GPL-3.0-or-later

//! Recovery-aware metadata loading for app-owned JSON state.
//!
//! This service wraps selected persistence files that must never be silently
//! replaced after corruption. It stays GTK-free and depends on the shared
//! filesystem boundary so callers can use it from background workers.

use std::io;
use std::path::{Path, PathBuf};

pub mod policy;
mod quarantine;
mod save;

pub use policy::{
    PreservationAttempt, RecoveryDisposition, RecoveryLoadOutcome, RecoveryProblemKind,
    ReplacementPermission, ShouldQuarantine, classify_version_problem, decide_recovery_action,
};
pub use quarantine::copy_into_quarantine;
pub(crate) use save::{acquire_existing_parent_target_guard, acquire_guarded_parent_and_target};
pub use save::{
    prepare_enveloped_json_replacement, prepare_enveloped_json_replacement_accepting,
    save_enveloped_json_path, save_enveloped_json_path_accepting, save_enveloped_json_path_as,
    save_json_path,
};

use lushtext_model::values::Bytes;
use serde::de::DeserializeOwned;

pub use super::recovery_metadata_error::RecoveryMetadataError;
use crate::filesystem::{PathStatus, metadata as fs_metadata, read as fs_read};
use crate::persistence::app_data_layout::AppDataLocation;
use crate::persistence::json_format::{self, JsonFormatError};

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
pub(super) const MAX_QUARANTINE_NAME_ATTEMPTS: u32 = 64;

/// App-owned metadata category used in diagnostics and quarantine filenames.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecoveryMetadataClass {
    /// Persisted workspace folders and current workspace scope.
    WorkspaceState,
    /// Recently opened document history.
    RecentDocuments,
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
            Self::RecentDocuments => "recent-documents",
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
            Self::RecentDocuments => "recent documents",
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

    /// Map this problem (including older-vs-future version check) into the pure policy kind.
    #[must_use]
    pub fn policy_kind(&self) -> RecoveryProblemKind {
        match self {
            Self::Malformed { .. } => RecoveryProblemKind::Malformed,
            Self::UnsupportedFormat { .. } => RecoveryProblemKind::UnsupportedFormat,
            Self::UnsupportedVersion {
                version,
                supported_versions,
            } => {
                classify_version_problem(*version, parse_supported_max_version(supported_versions))
            }
            Self::Unreadable { .. } => RecoveryProblemKind::Unreadable,
            Self::UnsupportedFileKind { .. } => RecoveryProblemKind::UnsupportedFileKind,
            Self::Oversized { .. } => RecoveryProblemKind::Oversized,
            Self::Repaired { .. } => RecoveryProblemKind::Repaired,
            Self::RepairSkipped { .. } => RecoveryProblemKind::RepairSkipped,
        }
    }
}

fn parse_supported_max_version(supported_versions: &str) -> Option<u64> {
    supported_versions
        .split(|ch: char| ch == ',' || ch.is_ascii_whitespace())
        .filter(|token| !token.is_empty())
        .filter_map(|token| token.parse::<u64>().ok())
        .max()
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

    /// Project this preservation result into the pure [`PreservationAttempt`] enum.
    #[must_use]
    pub const fn as_attempt(&self) -> PreservationAttempt {
        match self {
            Self::NotNeeded => PreservationAttempt::NotNeeded,
            Self::Quarantined { .. } => PreservationAttempt::Quarantined,
            Self::CopiedToQuarantine { .. } => PreservationAttempt::CopiedToQuarantine,
            Self::CopiedKeepingOriginal { .. } => PreservationAttempt::CopiedKeepingOriginal,
            Self::PreservedInPlace => PreservationAttempt::PreservedInPlace,
            Self::Failed { .. } => PreservationAttempt::Failed,
        }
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
    /// Evaluate the pure recovery disposition for this diagnostic.
    #[must_use]
    pub fn disposition(&self) -> RecoveryDisposition {
        decide_recovery_action(self.problem.policy_kind(), self.preservation.as_attempt())
    }

    /// Whether callers may safely replace the original metadata path.
    #[must_use]
    pub fn replacement_allowed(&self) -> bool {
        self.disposition().replacement.is_allowed()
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
        Ok(status @ (PathStatus::Directory | PathStatus::Other)) => default_after_problem(
            config,
            &RecoveryProblem::UnsupportedFileKind { status },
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
        Ok(status @ (PathStatus::Directory | PathStatus::Other)) => default_after_problem(
            config,
            &RecoveryProblem::UnsupportedFileKind { status },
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

pub(super) fn recovery_problem_from_json_format(error: JsonFormatError) -> RecoveryProblem {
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
pub(super) fn default_after_problem<T, F>(
    config: &RecoveryLoadConfig<'_>,
    problem: &RecoveryProblem,
    bytes: Option<&[u8]>,
    repair: F,
) -> RecoveryLoad<T>
where
    T: Default,
    F: FnOnce(RecoveryRepairContext<'_>) -> RecoveryRepair<T>,
{
    let preservation = quarantine::preserve_original(config, problem, bytes);
    let base = RecoveryDiagnostic::with_preservation(
        config.class,
        config.path,
        problem.clone(),
        preservation.clone(),
    );
    let disposition = base.disposition();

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
            outcome: disposition.load_outcome,
            diagnostics: vec![base],
        },
        RecoveryRepair::Skipped { mut diagnostics } => {
            let mut all = vec![base];
            all.append(&mut diagnostics);
            RecoveryLoad {
                value: T::default(),
                outcome: disposition.load_outcome,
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

#[cfg(test)]
mod tests {
    use super::quarantine::{
        quarantine_file_name, quarantine_hash, sanitize_component, sanitized_extension,
    };
    use super::*;
    use crate::filesystem::fixture;
    use crate::persistence::json_format::{JsonEnvelopeRef, KIND_SESSION};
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
                RecoveryMetadataClass::RecentDocuments,
                "recent-documents",
                "recent documents",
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

    #[test]
    fn future_version_enveloped_metadata_is_preserved_in_place_without_quarantine() {
        let dir = TempDir::new().expect("tempdir");
        let path = dir.path().join("workspaces.json");
        let future_json = r#"{"kind":"dev.cominotti.lushtext.workspace-state","version":2,"data":{"current_scope":{"kind":"all"},"workspaces":[]}}"#;
        fixture::write_text(&path, future_json);

        let result: RecoveryLoad<serde_json::Value> = load_enveloped_json_or_default(
            &RecoveryLoadConfig::new(dir.path(), &path, RecoveryMetadataClass::WorkspaceState),
            crate::persistence::json_format::KIND_WORKSPACE_STATE,
        );

        assert_eq!(result.outcome, RecoveryLoadOutcome::PreservedDefault);
        assert_eq!(
            result.diagnostics[0].preservation,
            RecoveryPreservation::PreservedInPlace
        );
        assert!(!result.replacement_allowed());
        assert_eq!(fixture::read_text(&path), future_json);
    }

    #[test]
    fn older_unsupported_version_is_quarantined_and_allows_replacement() {
        let dir = TempDir::new().expect("tempdir");
        let path = dir.path().join("workspaces.json");
        let older_json = r#"{"kind":"dev.cominotti.lushtext.workspace-state","version":0,"data":{"current_scope":{"kind":"all"},"workspaces":[]}}"#;
        fixture::write_text(&path, older_json);

        let result: RecoveryLoad<serde_json::Value> = load_enveloped_json_or_default(
            &RecoveryLoadConfig::new(dir.path(), &path, RecoveryMetadataClass::WorkspaceState),
            crate::persistence::json_format::KIND_WORKSPACE_STATE,
        );

        assert_eq!(result.outcome, RecoveryLoadOutcome::QuarantinedDefault);
        assert!(result.replacement_allowed());
        let quarantine_path = result.diagnostics[0]
            .preservation
            .quarantine_path()
            .expect("older version quarantined");
        assert_eq!(fixture::read_text(quarantine_path), older_json);
    }

    #[test]
    fn unreadable_enveloped_metadata_under_eacces_and_eio_preserves_live_file() {
        use crate::filesystem::backend_tap::{self as tap, Address, Injected, TapPlan};

        let dir = TempDir::new().expect("tempdir");
        let path = dir.path().join("workspaces.json");
        let live = r#"{"kind":"dev.cominotti.lushtext.workspace-state","version":1,"data":{"current_scope":{"kind":"all"},"workspaces":[]}}"#;
        fixture::write_text(&path, live);

        // Call 0 = path_status (Metadata); Call 1 = file_facts (Metadata); Call 4 = fs_read::bytes (Read).
        for (call_idx, error) in [
            (
                0usize,
                Injected::Kind(io::ErrorKind::PermissionDenied, "EACCES"),
            ),
            (1usize, Injected::Kind(io::ErrorKind::Other, "EIO")),
            (
                4usize,
                Injected::Kind(io::ErrorKind::PermissionDenied, "EACCES"),
            ),
        ] {
            let plan = TapPlan::record().inject(Address::ScopeWide { call: call_idx }, error);
            let guard = tap::install(plan);
            let result: RecoveryLoad<serde_json::Value> = load_enveloped_json_or_default(
                &RecoveryLoadConfig::new(dir.path(), &path, RecoveryMetadataClass::WorkspaceState),
                crate::persistence::json_format::KIND_WORKSPACE_STATE,
            );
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
            assert_eq!(fixture::read_text(&path), live);
        }
    }
}
