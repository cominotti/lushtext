// SPDX-License-Identifier: GPL-3.0-or-later

//! Domain value objects and pure policy for orphaned sidecar relinking.

pub mod policy;

use crate::persistence::folder_note::FolderNoteIdentity;
use crate::persistence::sidecar_identity::DocumentSidecarIdentity;
use crate::values::{
    CharCount, ContentSha256, FileIdentity, SharedPath, SharedStr, SidecarId, UnixSecs,
};
use std::path::Path;

/// Maximum number of workspace candidate files inspected when looking for
/// advisory relink suggestions for a single orphaned sidecar.
///
/// Kind: cap; bounded candidate scan cap.
pub const ORPHAN_SUGGESTION_MAX_CANDIDATES: usize = 512;

/// Maximum wall-clock milliseconds spent on bounded advisory candidate matching
/// for one orphaned sidecar.
///
/// Kind: out: time; time budget per orphan advisory scan.
pub const ORPHAN_SUGGESTION_MAX_MILLIS: u64 = 50;

/// Recorded target identity carried by an orphaned sidecar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OrphanIdentity {
    /// File-backed sidecar (local history, bookmarks, or document note).
    Document(DocumentSidecarIdentity),
    /// Folder-backed sidecar (folder note).
    Folder(FolderNoteIdentity),
}

impl OrphanIdentity {
    /// Stable sidecar directory or file identifier.
    #[must_use]
    pub fn sidecar_id(&self) -> &SidecarId {
        match self {
            Self::Document(id) => &id.sidecar_id,
            Self::Folder(id) => &id.sidecar_id,
        }
    }

    /// Originally recorded display path.
    #[must_use]
    pub fn display_path(&self) -> &Path {
        match self {
            Self::Document(id) => &id.display_path,
            Self::Folder(id) => &id.display_folder,
        }
    }

    /// Originally recorded canonical path.
    #[must_use]
    pub fn canonical_path(&self) -> &Path {
        match self {
            Self::Document(id) => &id.canonical_path,
            Self::Folder(id) => &id.canonical_folder,
        }
    }

    /// Recorded device/inode identity from when the file sidecar was last saved, if any.
    #[must_use]
    pub const fn last_file_identity(&self) -> Option<FileIdentity> {
        match self {
            Self::Document(id) => id.last_file_identity,
            Self::Folder(_) => None,
        }
    }

    /// Whether this orphan targets a folder rather than a document file.
    #[must_use]
    pub const fn is_folder(&self) -> bool {
        matches!(self, Self::Folder(_))
    }
}

/// Sidecar-specific summary and match inputs without flat multi-option bags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OrphanDetails {
    /// Local history lineage with one or more saved snapshots.
    LocalHistory {
        /// Number of retained snapshots in this lineage.
        snapshot_count: usize,
        /// SHA-256 content digest of the latest snapshot body, when known.
        latest_content_sha256: Option<ContentSha256>,
    },
    /// Saved line bookmarks for a file.
    Bookmark {
        /// Number of bookmarks recorded in the sidecar.
        count: usize,
    },
    /// Saved per-file document note.
    DocumentNote {
        /// Short single-line excerpt for list display.
        title_preview: SharedStr,
        /// Character length of the note text.
        char_count: CharCount,
    },
    /// Saved per-folder note.
    FolderNote {
        /// Short single-line excerpt for list display.
        title_preview: SharedStr,
        /// Character length of the note text.
        char_count: CharCount,
    },
}

impl OrphanDetails {
    /// Pure relink kind corresponding to this sidecar payload.
    #[must_use]
    pub const fn relink_kind(&self) -> policy::RelinkKind {
        match self {
            Self::LocalHistory { .. } => policy::RelinkKind::LocalHistory,
            Self::Bookmark { .. } => policy::RelinkKind::Bookmark,
            Self::DocumentNote { .. } => policy::RelinkKind::DocumentNote,
            Self::FolderNote { .. } => policy::RelinkKind::FolderNote,
        }
    }
}

/// Persisted sidecar confirmed orphaned on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrphanedSidecar {
    /// Original target identity and sidecar identifier.
    pub identity: OrphanIdentity,
    /// Kind-specific metadata used for presentation and advisory matching.
    pub details: OrphanDetails,
    /// Latest recorded sidecar timestamp when available.
    pub updated_at: Option<UnixSecs>,
}

/// Why a candidate workspace path matched an orphaned sidecar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SuggestionConfidence {
    /// Candidate matches the recorded device and inode identity.
    FileIdentityMatch,
    /// Candidate content SHA-256 matches the latest local-history snapshot.
    ContentHashMatch,
}

/// Read-only advisory candidate target surfaced to the user (never auto-applied).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdvisoryRelinkSuggestion {
    /// Existing candidate path inside open workspaces.
    pub candidate_path: SharedPath,
    /// Evidence signal explaining the match.
    pub confidence: SuggestionConfidence,
}

/// Summary returned by [`crate`] orphan sidecar discovery.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OrphanScanReport {
    /// Sidecars confirmed orphaned (both display and canonical paths missing).
    pub items: Vec<OrphanedSidecar>,
    /// Sidecar entries skipped due to unreadable or malformed files/probes.
    pub skipped_entries: usize,
}
