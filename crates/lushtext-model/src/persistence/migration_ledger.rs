// SPDX-License-Identifier: GPL-3.0-or-later

//! Durable retry state for post-rename sidecar, local-history, draft, and recent migrations.
//!
//! File and directory renames are user-visible filesystem operations. A 2-phase
//! write-ahead entry (`PreRename` -> `Committed`) records rename intent and the
//! expected `lstat` identity before the disk rename runs so crashes at any point
//! resolve conservatively without stranding sidecars, local history, closed drafts,
//! or recent-document entries.

pub mod protocol;

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::values::{FileIdentity, MigrationGeneration, SharedPath, SharedStr, UnixSecs};

/// App-owned data categories that can be migrated after an in-app rename.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub enum MigrationKind {
    /// Per-file line bookmark sidecars.
    Bookmarks,
    /// Per-file rich document-note sidecars.
    DocumentNotes,
    /// Workspace-folder rich note sidecars.
    // Preserve retry ledgers written before the note concept was renamed to folder notes.
    #[serde(alias = "WorkspaceNotes")]
    FolderNotes,
    /// Per-file local-history lineage directories.
    LocalHistory,
    /// Closed file-backed draft manifest entries and `.draft` body files.
    ClosedDrafts,
    /// Persisted `recent-documents.json` entries.
    RecentDocuments,
}

impl MigrationKind {
    /// All six app-owned data categories migrated sequentially for an in-app rename.
    pub const ALL: [Self; 6] = [
        Self::Bookmarks,
        Self::DocumentNotes,
        Self::FolderNotes,
        Self::LocalHistory,
        Self::ClosedDrafts,
        Self::RecentDocuments,
    ];

    /// Stable diagnostic label used in logs, UI rows, and tests.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Bookmarks => "bookmarks",
            Self::DocumentNotes => "document-notes",
            Self::FolderNotes => "folder-notes",
            Self::LocalHistory => "local-history",
            Self::ClosedDrafts => "closed-drafts",
            Self::RecentDocuments => "recent-documents",
        }
    }
}

/// Lifecycle phase of one tracked rename entry in `migration-ledger.json`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "stage", rename_all = "snake_case")]
pub enum MigrationStage {
    /// Recorded before the filesystem rename runs (`lstat` identity of `old_path`).
    PreRename {
        /// Device and inode identity of `old_path` captured before rename.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_identity: Option<FileIdentity>,
    },
    /// Filesystem rename completed; pending kinds may migrate.
    #[default]
    Committed,
    /// Startup crash recovery observed an ambiguous disk state and refused to move sidecars.
    NeedsAttention {
        /// Human-readable explanation of the ambiguous disk state.
        reason: SharedStr,
        /// Original `lstat` identity of `old_path`, retained for user Retry re-evaluation.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_identity: Option<FileIdentity>,
    },
}

/// Progress state for one migration kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MigrationKindOutcome {
    /// Migration has not succeeded yet and remains eligible for automatic retry.
    Pending {
        /// Number of failed attempts observed for this kind.
        attempts: u32,
        /// Last retry timestamp in epoch seconds, if any attempt has run.
        last_attempt_secs: Option<UnixSecs>,
        /// Last failure detail preserved for diagnostics.
        last_error: Option<SharedStr>,
    },
    /// Migration completed and no longer needs retry.
    Completed {
        /// Number of failed attempts before completion.
        attempts: u32,
        /// Completion timestamp in epoch seconds.
        last_attempt_secs: Option<UnixSecs>,
    },
    /// Automatic retries hit the cap (`MAX_MIGRATION_ATTEMPTS`); awaits explicit Retry or Dismiss.
    Exhausted {
        /// Total failed attempts observed before reaching exhaustion.
        attempts: u32,
        /// Timestamp of the attempt that hit the retry cap.
        last_attempt_secs: Option<UnixSecs>,
        /// Last failure detail preserved for `Preferences > Data`.
        last_error: Option<SharedStr>,
    },
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde skip_serializing_if passes &bool"
)]
const fn is_false(value: &bool) -> bool {
    !*value
}

/// Wire representation matching the on-disk `migration-ledger.json` schema.
#[derive(Serialize, Deserialize)]
struct MigrationKindStateWire {
    kind: MigrationKind,
    completed: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    exhausted: bool,
    attempts: u32,
    last_attempt_secs: Option<u64>,
    last_error: Option<SharedStr>,
}

/// Retry state for one migration kind inside a broader rename entry.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(from = "MigrationKindStateWire", into = "MigrationKindStateWire")]
pub struct MigrationKindState {
    /// Data category tracked by this state record.
    pub kind: MigrationKind,
    /// Progress and retry state for this kind.
    pub outcome: MigrationKindOutcome,
}

impl From<MigrationKindStateWire> for MigrationKindState {
    fn from(wire: MigrationKindStateWire) -> Self {
        let last_attempt_secs = wire.last_attempt_secs.map(UnixSecs::new);
        let outcome = if wire.completed {
            MigrationKindOutcome::Completed {
                attempts: wire.attempts,
                last_attempt_secs,
            }
        } else if wire.exhausted {
            MigrationKindOutcome::Exhausted {
                attempts: wire.attempts,
                last_attempt_secs,
                last_error: wire.last_error,
            }
        } else {
            MigrationKindOutcome::Pending {
                attempts: wire.attempts,
                last_attempt_secs,
                last_error: wire.last_error,
            }
        };
        Self {
            kind: wire.kind,
            outcome,
        }
    }
}

impl From<MigrationKindState> for MigrationKindStateWire {
    fn from(state: MigrationKindState) -> Self {
        match state.outcome {
            MigrationKindOutcome::Pending {
                attempts,
                last_attempt_secs,
                last_error,
            } => Self {
                kind: state.kind,
                completed: false,
                exhausted: false,
                attempts,
                last_attempt_secs: last_attempt_secs.map(UnixSecs::get),
                last_error,
            },
            MigrationKindOutcome::Completed {
                attempts,
                last_attempt_secs,
            } => Self {
                kind: state.kind,
                completed: true,
                exhausted: false,
                attempts,
                last_attempt_secs: last_attempt_secs.map(UnixSecs::get),
                last_error: None,
            },
            MigrationKindOutcome::Exhausted {
                attempts,
                last_attempt_secs,
                last_error,
            } => Self {
                kind: state.kind,
                completed: false,
                exhausted: true,
                attempts,
                last_attempt_secs: last_attempt_secs.map(UnixSecs::get),
                last_error,
            },
        }
    }
}

impl MigrationKindState {
    /// Create a pending kind state.
    #[must_use]
    pub const fn pending(kind: MigrationKind) -> Self {
        Self {
            kind,
            outcome: MigrationKindOutcome::Pending {
                attempts: 0,
                last_attempt_secs: None,
                last_error: None,
            },
        }
    }

    /// Whether this kind has completed and no longer needs retry.
    #[must_use]
    pub const fn is_completed(&self) -> bool {
        matches!(self.outcome, MigrationKindOutcome::Completed { .. })
    }

    /// Whether this kind exhausted automatic retries and requires explicit user action.
    #[must_use]
    pub const fn is_exhausted(&self) -> bool {
        matches!(self.outcome, MigrationKindOutcome::Exhausted { .. })
    }

    /// Protocol status token for pure reconciliation classification.
    #[must_use]
    pub const fn proto_status(&self) -> protocol::ProtoKindStatus {
        match self.outcome {
            MigrationKindOutcome::Pending { .. } => protocol::ProtoKindStatus::Pending,
            MigrationKindOutcome::Completed { .. } => protocol::ProtoKindStatus::Completed,
            MigrationKindOutcome::Exhausted { .. } => protocol::ProtoKindStatus::Exhausted,
        }
    }

    /// Number of failed attempts observed for this kind.
    #[must_use]
    pub const fn attempts(&self) -> u32 {
        match &self.outcome {
            MigrationKindOutcome::Pending { attempts, .. }
            | MigrationKindOutcome::Completed { attempts, .. }
            | MigrationKindOutcome::Exhausted { attempts, .. } => *attempts,
        }
    }

    /// Last retry or completion timestamp, if any attempt ran.
    #[must_use]
    pub const fn last_attempt_secs(&self) -> Option<UnixSecs> {
        match &self.outcome {
            MigrationKindOutcome::Pending {
                last_attempt_secs, ..
            }
            | MigrationKindOutcome::Completed {
                last_attempt_secs, ..
            }
            | MigrationKindOutcome::Exhausted {
                last_attempt_secs, ..
            } => *last_attempt_secs,
        }
    }

    /// Last failure detail preserved for diagnostics while still incomplete.
    #[must_use]
    pub fn last_error(&self) -> Option<&str> {
        match &self.outcome {
            MigrationKindOutcome::Pending { last_error, .. }
            | MigrationKindOutcome::Exhausted { last_error, .. } => last_error.as_deref(),
            MigrationKindOutcome::Completed { .. } => None,
        }
    }

    /// Mark this kind as completed at `now`.
    pub fn mark_completed(&mut self, now: UnixSecs) {
        self.outcome = MigrationKindOutcome::Completed {
            attempts: self.attempts(),
            last_attempt_secs: Some(now),
        };
    }

    /// Transition an incomplete kind to [`MigrationKindOutcome::Exhausted`].
    pub fn mark_exhausted(&mut self, now: UnixSecs) {
        let last_error = match &self.outcome {
            MigrationKindOutcome::Pending { last_error, .. }
            | MigrationKindOutcome::Exhausted { last_error, .. } => last_error.clone(),
            MigrationKindOutcome::Completed { .. } => return,
        };
        self.outcome = MigrationKindOutcome::Exhausted {
            attempts: self.attempts(),
            last_attempt_secs: self.last_attempt_secs().or(Some(now)),
            last_error,
        };
    }

    /// Reset an `Exhausted` (or capped `Pending`) kind back to `Pending` with `0` attempts
    /// when the user explicitly selects **Retry**.
    pub fn reset_for_retry(&mut self, now: UnixSecs) {
        let last_error = match &self.outcome {
            MigrationKindOutcome::Exhausted { last_error, .. }
            | MigrationKindOutcome::Pending { last_error, .. } => last_error.clone(),
            MigrationKindOutcome::Completed { .. } => return,
        };
        self.outcome = MigrationKindOutcome::Pending {
            attempts: 0,
            last_attempt_secs: Some(now),
            last_error,
        };
    }

    /// Mark this kind as failed at `now`, incrementing the failure count without
    /// applying an exhaustion cap.
    pub fn record_failure(&mut self, now: UnixSecs, detail: impl Into<SharedStr>) {
        let attempts = self.attempts().saturating_add(1);
        self.outcome = MigrationKindOutcome::Pending {
            attempts,
            last_attempt_secs: Some(now),
            last_error: Some(detail.into()),
        };
    }

    /// Mark this kind as failed at `now`, transitioning to [`MigrationKindOutcome::Exhausted`]
    /// once `attempts >= max_attempts`.
    pub fn record_failure_with_limit(
        &mut self,
        now: UnixSecs,
        detail: impl Into<SharedStr>,
        max_attempts: u32,
    ) {
        let detail = Some(detail.into());
        match protocol::next_kind_failure_transition(self.attempts(), max_attempts) {
            protocol::KindFailureTransition::StayPending { attempts } => {
                self.outcome = MigrationKindOutcome::Pending {
                    attempts,
                    last_attempt_secs: Some(now),
                    last_error: detail,
                };
            }
            protocol::KindFailureTransition::BecomeExhausted { attempts } => {
                self.outcome = MigrationKindOutcome::Exhausted {
                    attempts,
                    last_attempt_secs: Some(now),
                    last_error: detail,
                };
            }
        }
    }
}

/// One source-to-target path migration created for an in-app rename.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MigrationEntry {
    /// Monotonic identity for stale completion protection.
    pub generation: MigrationGeneration,
    /// Path before the user-visible rename.
    pub old_path: SharedPath,
    /// Path after the user-visible rename.
    pub new_path: SharedPath,
    /// Two-phase write-ahead stage (`PreRename`, `Committed`, or `NeedsAttention`).
    #[serde(default)]
    pub stage: MigrationStage,
    /// Creation timestamp in epoch seconds.
    pub created_at_secs: UnixSecs,
    /// Last mutation timestamp in epoch seconds.
    pub updated_at_secs: UnixSecs,
    /// Per-kind retry and completion state.
    pub kinds: Vec<MigrationKindState>,
}

impl MigrationEntry {
    /// Build a new committed migration entry (used when disk rename is already established).
    #[must_use]
    pub fn new(
        generation: MigrationGeneration,
        old_path: impl Into<SharedPath>,
        new_path: impl Into<SharedPath>,
        kinds: &[MigrationKind],
        now_secs: UnixSecs,
    ) -> Self {
        let mut entry = Self {
            generation,
            old_path: old_path.into(),
            new_path: new_path.into(),
            stage: MigrationStage::Committed,
            created_at_secs: now_secs,
            updated_at_secs: now_secs,
            kinds: Vec::new(),
        };
        entry.ensure_kinds(kinds, now_secs);
        entry
    }

    /// Build a 2-phase write-ahead `PreRename` entry before touching user files.
    #[must_use]
    pub fn pre_rename(
        generation: MigrationGeneration,
        old_path: impl Into<SharedPath>,
        new_path: impl Into<SharedPath>,
        expected_identity: Option<FileIdentity>,
        kinds: &[MigrationKind],
        now_secs: UnixSecs,
    ) -> Self {
        let mut entry = Self {
            generation,
            old_path: old_path.into(),
            new_path: new_path.into(),
            stage: MigrationStage::PreRename { expected_identity },
            created_at_secs: now_secs,
            updated_at_secs: now_secs,
            kinds: Vec::new(),
        };
        entry.ensure_kinds(kinds, now_secs);
        entry
    }

    /// Return whether this entry tracks the same source and target path.
    #[must_use]
    pub fn matches_paths(&self, old_path: &Path, new_path: &Path) -> bool {
        self.old_path.as_path() == old_path && self.new_path.as_path() == new_path
    }

    /// Whether this entry's disk rename has committed.
    #[must_use]
    pub const fn is_committed(&self) -> bool {
        matches!(self.stage, MigrationStage::Committed)
    }

    /// Whether this entry is still in the pre-rename write-ahead stage.
    #[must_use]
    pub const fn is_pre_rename(&self) -> bool {
        matches!(self.stage, MigrationStage::PreRename { .. })
    }

    /// Whether this entry is awaiting manual user intervention due to ambiguous disk state.
    #[must_use]
    pub const fn needs_attention(&self) -> bool {
        matches!(self.stage, MigrationStage::NeedsAttention { .. })
    }

    /// Whether any tracked kind has exhausted automatic retries.
    #[must_use]
    pub fn has_exhausted_kinds(&self) -> bool {
        self.kinds.iter().any(MigrationKindState::is_exhausted)
    }

    /// Whether this entry requires user-visible Retry / Dismiss surfacing in `Preferences > Data`.
    #[must_use]
    pub fn is_actionable(&self) -> bool {
        self.needs_attention() || self.has_exhausted_kinds()
    }

    /// Ensure all requested kinds have a state record on this entry.
    pub fn ensure_kinds(&mut self, kinds: &[MigrationKind], now_secs: UnixSecs) {
        for kind in kinds {
            if self.kinds.iter().any(|state| state.kind == *kind) {
                continue;
            }
            self.kinds.push(MigrationKindState::pending(*kind));
        }
        self.kinds.sort_by_key(|state| state.kind);
        self.updated_at_secs = now_secs;
    }

    /// Find a mutable kind state.
    pub fn kind_state_mut(&mut self, kind: MigrationKind) -> Option<&mut MigrationKindState> {
        self.kinds.iter_mut().find(|state| state.kind == kind)
    }

    /// Return incomplete kinds (both `Pending` and `Exhausted`).
    #[must_use]
    pub fn incomplete_kinds(&self) -> Vec<MigrationKind> {
        self.kinds
            .iter()
            .filter(|state| !state.is_completed())
            .map(|state| state.kind)
            .collect()
    }

    /// Return whether the rename committed and every tracked kind has completed.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.is_committed() && self.kinds.iter().all(MigrationKindState::is_completed)
    }
}

/// Persisted migration ledger document.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MigrationLedgerDocument {
    /// Next generation to allocate for newly created entries.
    pub next_generation: MigrationGeneration,
    /// Pending, exhausted, or attention-needing migration entries.
    pub entries: Vec<MigrationEntry>,
}

impl Default for MigrationLedgerDocument {
    fn default() -> Self {
        Self {
            next_generation: MigrationGeneration::new(1),
            entries: Vec::new(),
        }
    }
}

impl MigrationLedgerDocument {
    /// Allocate a monotonic generation.
    pub fn allocate_generation(&mut self) -> MigrationGeneration {
        let generation = MigrationGeneration::new(self.next_generation.get().max(1));
        self.next_generation = MigrationGeneration::new(generation.get().saturating_add(1));
        generation
    }

    /// Find an entry by generation.
    pub fn entry_mut(&mut self, generation: MigrationGeneration) -> Option<&mut MigrationEntry> {
        self.entries
            .iter_mut()
            .find(|entry| entry.generation == generation)
    }

    /// Remove an entry by generation, returning whether an entry was removed.
    pub fn remove_entry(&mut self, generation: MigrationGeneration) -> bool {
        let before = self.entries.len();
        self.entries.retain(|entry| entry.generation != generation);
        self.entries.len() < before
    }

    /// Remove entries whose tracked kinds all completed.
    pub fn remove_completed(&mut self) {
        self.entries.retain(|entry| !entry.is_complete());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn migration_kind_labels_are_stable() {
        assert_eq!(MigrationKind::Bookmarks.label(), "bookmarks");
        assert_eq!(MigrationKind::DocumentNotes.label(), "document-notes");
        assert_eq!(MigrationKind::FolderNotes.label(), "folder-notes");
        assert_eq!(MigrationKind::LocalHistory.label(), "local-history");
        assert_eq!(MigrationKind::ClosedDrafts.label(), "closed-drafts");
        assert_eq!(MigrationKind::RecentDocuments.label(), "recent-documents");
        assert_eq!(MigrationKind::ALL.len(), 6);
    }

    #[test]
    fn migration_entry_matches_both_old_and_new_paths_exactly() {
        let entry = MigrationEntry::new(
            MigrationGeneration::new(7),
            PathBuf::from("/old"),
            PathBuf::from("/new"),
            &[MigrationKind::Bookmarks],
            UnixSecs::new(42),
        );

        assert!(entry.matches_paths(Path::new("/old"), Path::new("/new")));
        assert!(!entry.matches_paths(Path::new("/other-old"), Path::new("/new")));
        assert!(!entry.matches_paths(Path::new("/old"), Path::new("/other-new")));
    }

    #[test]
    fn migration_ledger_allocates_monotonic_nonzero_generations() {
        let mut ledger = MigrationLedgerDocument::default();

        assert_eq!(ledger.allocate_generation(), MigrationGeneration::new(1));
        assert_eq!(ledger.allocate_generation(), MigrationGeneration::new(2));

        ledger.next_generation = MigrationGeneration::ZERO;
        assert_eq!(ledger.allocate_generation(), MigrationGeneration::new(1));
        assert_eq!(ledger.next_generation, MigrationGeneration::new(2));
    }

    #[test]
    fn migration_kind_state_wire_json_round_trip_preserves_schema() {
        let mut state = MigrationKindState::pending(MigrationKind::Bookmarks);
        state.record_failure(UnixSecs::new(55), "io boom");
        let json = serde_json::to_string(&state).expect("serialize");
        assert_eq!(
            json,
            r#"{"kind":"Bookmarks","completed":false,"attempts":1,"last_attempt_secs":55,"last_error":"io boom"}"#
        );
        let parsed: MigrationKindState = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(parsed, state);

        state.mark_completed(UnixSecs::new(60));
        let done_json = serde_json::to_string(&state).expect("serialize done");
        assert_eq!(
            done_json,
            r#"{"kind":"Bookmarks","completed":true,"attempts":1,"last_attempt_secs":60,"last_error":null}"#
        );
    }

    #[test]
    fn migration_kind_state_exhausted_round_trips_and_resets_for_retry() {
        let mut state = MigrationKindState::pending(MigrationKind::Bookmarks);
        for attempt in 1..=4 {
            state.record_failure_with_limit(UnixSecs::new(100 + attempt), "blocked", 4);
        }
        assert!(state.is_exhausted());
        assert_eq!(state.attempts(), 4);

        let json = serde_json::to_string(&state).expect("serialize exhausted");
        let parsed: MigrationKindState = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(parsed, state);

        state.reset_for_retry(UnixSecs::new(200));
        assert!(!state.is_exhausted());
        assert_eq!(state.attempts(), 0);
        assert_eq!(state.last_error(), Some("blocked"));
    }

    #[test]
    fn pre_rename_entry_is_not_complete_even_with_empty_kinds() {
        let entry = MigrationEntry::pre_rename(
            MigrationGeneration::new(1),
            "/old",
            "/new",
            Some(FileIdentity {
                device: 1,
                inode: 2,
            }),
            &[],
            UnixSecs::new(10),
        );
        assert!(entry.is_pre_rename());
        assert!(!entry.is_complete());
    }

    #[test]
    fn legacy_entry_without_stage_deserializes_as_committed() {
        let legacy_json = r#"{
            "generation": 1,
            "old_path": "/old.rs",
            "new_path": "/new.rs",
            "created_at_secs": 10,
            "updated_at_secs": 10,
            "kinds": []
        }"#;
        let entry: MigrationEntry = serde_json::from_str(legacy_json).expect("parse legacy entry");
        assert!(entry.is_committed());
    }
}
