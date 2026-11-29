// SPDX-License-Identifier: GPL-3.0-or-later

//! Durable retry state for post-rename sidecar and local-history migrations.
//!
//! File and directory renames are user-visible filesystem operations. Related
//! bookmark, note, and local-history sidecars may be migrated afterward, so this
//! model records what still needs retry if that background work is interrupted.

use crate::values::{MigrationGeneration, UnixSecs};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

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
}

impl MigrationKind {
    /// Stable diagnostic label used in logs and tests.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Bookmarks => "bookmarks",
            Self::DocumentNotes => "document-notes",
            Self::FolderNotes => "folder-notes",
            Self::LocalHistory => "local-history",
        }
    }
}

/// Retry state for one migration kind inside a broader rename entry.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MigrationKindState {
    /// Data category tracked by this state record.
    pub kind: MigrationKind,
    /// Whether this kind has completed and no longer needs retry.
    pub completed: bool,
    /// Number of failed attempts observed for this kind.
    pub attempts: u32,
    /// Last retry timestamp in epoch seconds, if any attempt has run.
    pub last_attempt_secs: Option<u64>,
    /// Last failure detail preserved for diagnostics.
    pub last_error: Option<String>,
}

impl MigrationKindState {
    /// Create a pending kind state.
    #[must_use]
    pub const fn pending(kind: MigrationKind) -> Self {
        Self {
            kind,
            completed: false,
            attempts: 0,
            last_attempt_secs: None,
            last_error: None,
        }
    }
}

/// One source-to-target path migration created after an in-app rename.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MigrationEntry {
    /// Monotonic identity for stale completion protection.
    pub generation: MigrationGeneration,
    /// Path before the user-visible rename.
    pub old_path: PathBuf,
    /// Path after the user-visible rename.
    pub new_path: PathBuf,
    /// Creation timestamp in epoch seconds.
    pub created_at_secs: UnixSecs,
    /// Last mutation timestamp in epoch seconds.
    pub updated_at_secs: UnixSecs,
    /// Per-kind retry and completion state.
    pub kinds: Vec<MigrationKindState>,
}

impl MigrationEntry {
    /// Build a new pending migration entry.
    #[must_use]
    pub fn new(
        generation: MigrationGeneration,
        old_path: PathBuf,
        new_path: PathBuf,
        kinds: &[MigrationKind],
        now_secs: UnixSecs,
    ) -> Self {
        let mut entry = Self {
            generation,
            old_path,
            new_path,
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
        self.old_path == old_path && self.new_path == new_path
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

    /// Return incomplete kinds still eligible for retry.
    #[must_use]
    pub fn incomplete_kinds(&self) -> Vec<MigrationKind> {
        self.kinds
            .iter()
            .filter(|state| !state.completed)
            .map(|state| state.kind)
            .collect()
    }

    /// Return whether every tracked kind has completed.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.kinds.iter().all(|state| state.completed)
    }
}

/// Persisted migration ledger document.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MigrationLedgerDocument {
    /// Next generation to allocate for newly created entries.
    pub next_generation: MigrationGeneration,
    /// Pending or recently updated migration entries.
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

    /// Remove entries whose tracked kinds all completed.
    pub fn remove_completed(&mut self) {
        self.entries.retain(|entry| !entry.is_complete());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_kind_labels_are_stable() {
        assert_eq!(MigrationKind::Bookmarks.label(), "bookmarks");
        assert_eq!(MigrationKind::DocumentNotes.label(), "document-notes");
        assert_eq!(MigrationKind::FolderNotes.label(), "folder-notes");
        assert_eq!(MigrationKind::LocalHistory.label(), "local-history");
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
}
