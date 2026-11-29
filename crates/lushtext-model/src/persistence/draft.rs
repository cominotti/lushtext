// SPDX-License-Identifier: GPL-3.0-or-later

//! Draft persistence model — tracks unsaved buffer content stored on disk.
//!
//! When a user has unsaved changes and the editor exits (or crashes), drafts
//! preserve the buffer content so it can be restored on the next session.
//! The manifest maps draft IDs to original file paths and metadata.

use crate::document::paragraph_boundary::DocumentProfile;
use crate::values::{DraftId, UnixSecs};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::path::{Path, PathBuf};

/// Whether a manifest inventory was proven complete during the current workflow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftManifestCompleteness {
    /// Every directory page reached a trusted terminal inventory.
    Complete,
    /// Bounded evidence was recovered, but at least one body remains unclassified.
    Partial,
    /// Inventory could not proceed because traversal or metadata inspection failed.
    Failed,
}

/// Plain recovery authority carried from startup through every manifest writer.
///
/// Only [`Self::Trusted`] allows destructive orphan cleanup and later manifest
/// replacement; [`Self::Untrusted`] makes cleanup eligibility unrepresentable
/// while preserving why completeness or durability was not established.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftManifestAuthority {
    /// Complete inventory that was durably accepted or needed no manifest write.
    Trusted,
    /// Manifest replacement and orphan cleanup are disallowed.
    Untrusted(DraftManifestCompleteness),
}

impl DraftManifestAuthority {
    /// Authority for a complete, durably accepted manifest inventory.
    pub const TRUSTED: Self = Self::Trusted;

    /// Build an untrusted authority value while preserving why completeness failed.
    #[must_use]
    pub const fn untrusted(completeness: DraftManifestCompleteness) -> Self {
        Self::Untrusted(completeness)
    }

    /// Return whether manifest replacement and orphan cleanup are safe.
    #[must_use]
    pub const fn is_trusted(self) -> bool {
        matches!(self, Self::Trusted)
    }
}

impl Default for DraftManifestAuthority {
    fn default() -> Self {
        Self::Untrusted(DraftManifestCompleteness::Failed)
    }
}

/// Backing-file mtime state captured for a file-backed draft entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BackingMtime {
    /// Captured `mtime` (seconds since Unix epoch) when the draft was saved.
    Known(UnixSecs),
    /// Backing file metadata was unavailable at save time (still eligible for restore).
    UnknownAtSave,
    /// Rebuilt from an unregistered crash-leftover body whose backing mtime is
    /// unprovable; restore preserves it as stale instead of overwriting disk.
    UnprovenLeftover,
}

/// Document origin metadata recorded inside a [`DraftEntry`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DraftOrigin {
    /// Untitled buffer with no original path on disk.
    Untitled,
    /// File-backed buffer together with its backing-file modification state.
    FileBacked {
        /// Original file path on disk.
        original_path: PathBuf,
        /// Recorded modification state for stale detection.
        backing_mtime: BackingMtime,
    },
}

/// One draft entry in the manifest. Maps a draft file on disk to the
/// original source file and tracks metadata for conflict detection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftEntry {
    /// Stable identifier for this draft, used as the filename stem.
    /// For path-backed files: hex-encoded hash of the absolute path.
    /// For untitled tabs: a generated unique ID.
    pub draft_id: DraftId,
    /// Whether the draft belongs to an untitled tab or a file-backed document.
    pub origin: DraftOrigin,
    /// When this draft was last written to disk (seconds since epoch).
    pub saved_at_secs: UnixSecs,
}

impl DraftEntry {
    /// Construct an untitled draft manifest entry.
    #[must_use]
    pub fn untitled(draft_id: impl Into<DraftId>, saved_at_secs: UnixSecs) -> Self {
        Self {
            draft_id: draft_id.into(),
            origin: DraftOrigin::Untitled,
            saved_at_secs,
        }
    }

    /// Construct a file-backed draft manifest entry.
    #[must_use]
    pub fn file_backed(
        draft_id: impl Into<DraftId>,
        original_path: impl Into<PathBuf>,
        backing_mtime: BackingMtime,
        saved_at_secs: UnixSecs,
    ) -> Self {
        Self {
            draft_id: draft_id.into(),
            origin: DraftOrigin::FileBacked {
                original_path: original_path.into(),
                backing_mtime,
            },
            saved_at_secs,
        }
    }

    /// Original backing file path, or `None` for untitled entries.
    #[must_use]
    pub fn original_path(&self) -> Option<&Path> {
        match &self.origin {
            DraftOrigin::Untitled => None,
            DraftOrigin::FileBacked { original_path, .. } => Some(original_path.as_path()),
        }
    }

    /// Backing mtime state when this entry is file-backed.
    #[must_use]
    pub const fn backing_mtime(&self) -> Option<BackingMtime> {
        match &self.origin {
            DraftOrigin::Untitled => None,
            DraftOrigin::FileBacked { backing_mtime, .. } => Some(*backing_mtime),
        }
    }

    /// Return whether this entry belongs to a backing file on disk.
    #[must_use]
    pub const fn is_file_backed(&self) -> bool {
        matches!(self.origin, DraftOrigin::FileBacked { .. })
    }

    /// Return whether this entry was reconstructed with an unprovable mtime.
    #[must_use]
    pub const fn is_unproven_leftover(&self) -> bool {
        matches!(
            self.origin,
            DraftOrigin::FileBacked {
                backing_mtime: BackingMtime::UnprovenLeftover,
                ..
            }
        )
    }
}

#[derive(Serialize, Deserialize)]
struct RawDraftEntry {
    draft_id: DraftId,
    original_path: Option<PathBuf>,
    original_mtime_secs: Option<u64>,
    saved_at_secs: UnixSecs,
}

impl Serialize for DraftEntry {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let (original_path, original_mtime_secs) = match &self.origin {
            DraftOrigin::Untitled => (None, None),
            DraftOrigin::FileBacked {
                original_path,
                backing_mtime,
            } => (
                Some(original_path.clone()),
                match backing_mtime {
                    BackingMtime::Known(secs) => Some(secs.get()),
                    BackingMtime::UnknownAtSave => None,
                    BackingMtime::UnprovenLeftover => Some(u64::MAX),
                },
            ),
        };
        RawDraftEntry {
            draft_id: self.draft_id.clone(),
            original_path,
            original_mtime_secs,
            saved_at_secs: self.saved_at_secs,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for DraftEntry {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = RawDraftEntry::deserialize(deserializer)?;
        let origin = match (raw.original_path, raw.original_mtime_secs) {
            (None, None) => DraftOrigin::Untitled,
            (None, Some(_)) => {
                return Err(serde::de::Error::custom(
                    "untitled draft entry cannot carry original_mtime_secs",
                ));
            }
            (Some(original_path), mtime) => DraftOrigin::FileBacked {
                original_path,
                backing_mtime: match mtime {
                    None => BackingMtime::UnknownAtSave,
                    Some(u64::MAX) => BackingMtime::UnprovenLeftover,
                    Some(secs) => BackingMtime::Known(UnixSecs::new(secs)),
                },
            },
        };
        Ok(Self {
            draft_id: raw.draft_id,
            origin,
            saved_at_secs: raw.saved_at_secs,
        })
    }
}

/// The full draft manifest, stored as JSON alongside the draft files.
/// Loaded at startup and kept in memory; written atomically on each update.
#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DraftManifest {
    /// Persisted entries keyed logically by draft ID; `upsert` replaces generations.
    pub drafts: Vec<DraftEntry>,
    /// Durable bounded-cleanup cursor; absent manifests start a fresh cycle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleanup_continuation: Option<DraftCleanupContinuation>,
}

/// Durable lexicographic position for bounded draft-directory cleanup.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DraftCleanupContinuation {
    /// Last filename fully inspected by the accepted cleanup pass.
    pub last_completed_file_name: String,
    /// Whether reaching the directory end must start one conservative wrap cycle.
    #[serde(default)]
    pub wraparound_pending: bool,
}

impl DraftCleanupContinuation {
    /// Reject malformed persisted cursors before they can steer cleanup.
    #[must_use]
    pub fn is_trusted(&self) -> bool {
        let name = self.last_completed_file_name.as_str();
        !name.is_empty()
            && name != "."
            && name != ".."
            && !name.contains(['/', '\0'])
            && !name.contains('\\')
    }
}

/// Preloaded draft-restore data consumed exactly once during startup restore.
///
/// Untitled drafts and validated file-backed drafts preload their restored
/// content directly. File-backed drafts that were proven stale preload a
/// warning marker instead so the editor can show feedback without applying the
/// old content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreloadedDraftRestore {
    /// Restored content ready to apply once the target editor is available,
    /// with its paragraph profile computed by the preloading worker.
    Content(String, DocumentProfile),
    /// A body-free restore outcome; the reason says how the editor reacts.
    Skip(PreloadedDraftSkip),
}

impl PreloadedDraftRestore {
    /// Preloaded content, profiled here (call on the preloading worker).
    #[must_use]
    pub fn content(text: String) -> Self {
        let profile = DocumentProfile::of_text(&text);
        Self::Content(text, profile)
    }
}

/// Body-free preload outcomes that never carry a document-sized payload.
///
/// Guarded transfer wrappers hold this type directly so their compact side
/// cannot represent a body by construction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreloadedDraftSkip {
    /// A file-backed draft was not restored because the backing file changed;
    /// the payload says where its unsaved edits were kept.
    StaleFile(StaleDraftPreservation),
    /// The draft remains on disk but is too large to apply automatically.
    Oversized,
    /// The draft is individually eligible but did not fit the eager startup budget.
    ///
    /// The window recreates the tab first, then admits this body through its
    /// serialized lazy-read queue so several large recovery bodies cannot pile up.
    LazyAggregateBudget,
}

/// Where the body of a stale file-backed draft was kept once the backing file
/// changed on disk.
///
/// A stale draft is never deleted before its content is durably preserved.
/// The body is always copied into the drafts set-aside area first, because
/// that copy is never pruned; local history, which owns "versions of this file
/// that are not its current on-disk content", additionally receives it as a
/// snapshot whenever it can, and that is where the user is pointed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StaleDraftPreservation {
    /// Kept in the set-aside area and also as a while-editing (`Periodic`)
    /// local-history snapshot of the file.
    LocalHistory,
    /// Kept byte-identically in the drafts set-aside area only.
    SetAside,
    /// Preservation failed or was not attempted; the draft body and its
    /// journal entry stay where they were, and nothing was restored.
    Kept,
}

/// Result of validating a file-backed draft against its current backing file.
///
/// The service layer computes this on a background thread so the GTK layer can
/// decide whether to apply content, warn once, or quietly skip restore without
/// touching blocking filesystem APIs on the main thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileDraftRestoreResolution {
    /// The draft is still safe to restore and includes ready-to-apply content,
    /// with its paragraph profile computed by the reading worker.
    Restore {
        content: String,
        profile: DocumentProfile,
    },
    /// A body-free resolution; the reason says how the editor reacts.
    Skip(FileDraftRestoreSkip),
}

impl FileDraftRestoreResolution {
    /// A restorable body, profiled here (call on the reading worker).
    #[must_use]
    pub fn restore(content: String) -> Self {
        let profile = DocumentProfile::of_text(&content);
        Self::Restore { content, profile }
    }
}

/// Body-free restore resolutions that never carry a document-sized payload.
///
/// Guarded transfer wrappers hold this type directly so their compact side
/// cannot represent a body by construction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileDraftRestoreSkip {
    /// The backing file's mtime changed, or could never be proven
    /// ([`BackingMtime::UnprovenLeftover`]), so restoring could overwrite newer data.
    Stale,
    /// The draft is too large to read into a GTK buffer automatically.
    Oversized,
    /// Automatic restore could not trust current file metadata for this attempt.
    Unavailable,
    /// The manifest entry existed, but the draft file itself was already gone.
    MissingDraft,
}

impl DraftManifest {
    /// Find a draft entry by original file path.
    #[must_use]
    pub fn find_by_path(&self, path: &std::path::Path) -> Option<&DraftEntry> {
        self.drafts.iter().find(|d| d.original_path() == Some(path))
    }

    /// Find a draft entry by draft ID.
    #[must_use]
    pub fn find_by_id(&self, draft_id: &DraftId) -> Option<&DraftEntry> {
        self.drafts.iter().find(|d| &d.draft_id == draft_id)
    }

    /// Remove a draft entry by draft ID. Returns `true` if an entry was removed.
    pub fn remove_by_id(&mut self, draft_id: &DraftId) -> bool {
        let before = self.drafts.len();
        self.drafts.retain(|d| &d.draft_id != draft_id);
        self.drafts.len() < before
    }

    /// Remove a draft entry by original path. Returns `true` if an entry was removed.
    pub fn remove_by_path(&mut self, path: &std::path::Path) -> bool {
        let before = self.drafts.len();
        self.drafts.retain(|d| d.original_path() != Some(path));
        self.drafts.len() < before
    }

    /// Insert `entry` only when no entry has its draft ID; an existing entry
    /// already describes its body and wins. Returns `true` if inserted.
    pub fn insert_if_absent(&mut self, entry: DraftEntry) -> bool {
        if self.find_by_id(&entry.draft_id).is_some() {
            return false;
        }
        self.drafts.push(entry);
        true
    }

    /// Add or update a draft entry. If an entry with the same draft_id exists,
    /// it is replaced.
    pub fn upsert(&mut self, entry: DraftEntry) {
        if let Some(existing) = self
            .drafts
            .iter_mut()
            .find(|d| d.draft_id == entry.draft_id)
        {
            *existing = entry;
        } else {
            self.drafts.push(entry);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, path: Option<&str>) -> DraftEntry {
        match path {
            Some(path) => DraftEntry::file_backed(
                id,
                path,
                BackingMtime::Known(UnixSecs::new(1000)),
                UnixSecs::new(2000),
            ),
            None => DraftEntry::untitled(id, UnixSecs::new(2000)),
        }
    }

    #[test]
    fn find_by_path_returns_matching_entry() {
        let manifest = DraftManifest {
            drafts: vec![entry("abc", Some("/a.rs")), entry("def", Some("/b.rs"))],
            cleanup_continuation: None,
        };
        assert_eq!(
            manifest.find_by_path(std::path::Path::new("/b.rs")),
            Some(&entry("def", Some("/b.rs")))
        );
    }

    #[test]
    fn find_by_path_returns_none_for_missing() {
        let manifest = DraftManifest {
            drafts: vec![entry("abc", Some("/a.rs"))],
            cleanup_continuation: None,
        };
        assert_eq!(
            manifest.find_by_path(std::path::Path::new("/missing.rs")),
            None
        );
    }

    #[test]
    fn find_by_id_returns_matching_entry() {
        let manifest = DraftManifest {
            drafts: vec![entry("abc", Some("/a.rs"))],
            cleanup_continuation: None,
        };
        assert_eq!(
            manifest.find_by_id(&DraftId::from("abc")),
            Some(&entry("abc", Some("/a.rs")))
        );
    }

    #[test]
    fn remove_by_id_removes_and_returns_true() {
        let mut manifest = DraftManifest {
            drafts: vec![entry("abc", Some("/a.rs")), entry("def", Some("/b.rs"))],
            cleanup_continuation: None,
        };
        assert!(manifest.remove_by_id(&DraftId::from("abc")));
        assert_eq!(manifest.drafts.len(), 1);
        assert_eq!(manifest.drafts[0].draft_id.as_str(), "def");
    }

    #[test]
    fn remove_by_id_returns_false_for_missing() {
        let mut manifest = DraftManifest {
            drafts: vec![entry("abc", Some("/a.rs"))],
            cleanup_continuation: None,
        };
        assert!(!manifest.remove_by_id(&DraftId::from("missing")));
        assert_eq!(manifest.drafts.len(), 1);
    }

    #[test]
    fn remove_by_path_removes_matching_entry() {
        let mut manifest = DraftManifest {
            drafts: vec![entry("abc", Some("/a.rs")), entry("def", Some("/b.rs"))],
            cleanup_continuation: None,
        };
        assert!(manifest.remove_by_path(std::path::Path::new("/a.rs")));
        assert_eq!(manifest.drafts.len(), 1);
        assert_eq!(manifest.drafts[0], entry("def", Some("/b.rs")));
    }

    #[test]
    fn remove_by_path_returns_false_and_preserves_entries_when_missing() {
        let mut manifest = DraftManifest {
            drafts: vec![entry("abc", Some("/a.rs")), entry("untitled-1", None)],
            cleanup_continuation: None,
        };

        assert!(!manifest.remove_by_path(std::path::Path::new("/missing.rs")));
        assert_eq!(
            manifest.drafts,
            vec![entry("abc", Some("/a.rs")), entry("untitled-1", None)]
        );
    }

    #[test]
    fn insert_if_absent_keeps_the_existing_entry() {
        let mut manifest = DraftManifest::default();
        assert!(manifest.insert_if_absent(entry("abc", Some("/a.rs"))));
        assert!(!manifest.insert_if_absent(entry("abc", Some("/b.rs"))));
        assert_eq!(manifest.drafts, vec![entry("abc", Some("/a.rs"))]);
    }

    #[test]
    fn upsert_adds_new_entry() {
        let mut manifest = DraftManifest::default();
        manifest.upsert(entry("abc", Some("/a.rs")));
        assert_eq!(manifest.drafts.len(), 1);
    }

    #[test]
    fn upsert_replaces_existing_entry() {
        let mut manifest = DraftManifest {
            drafts: vec![entry("abc", Some("/a.rs"))],
            cleanup_continuation: None,
        };
        let updated = DraftEntry::file_backed(
            "abc",
            "/a.rs",
            BackingMtime::Known(UnixSecs::new(9999)),
            UnixSecs::new(9999),
        );
        manifest.upsert(updated);
        assert_eq!(manifest.drafts.len(), 1);
        assert_eq!(manifest.drafts[0].saved_at_secs, UnixSecs::new(9999));
    }

    #[test]
    fn default_manifest_is_empty() {
        let manifest = DraftManifest::default();
        assert!(manifest.drafts.is_empty());
    }

    #[test]
    fn serialization_roundtrip() {
        let manifest = DraftManifest {
            drafts: vec![entry("abc", Some("/a.rs")), entry("untitled-1", None)],
            cleanup_continuation: None,
        };
        let json = serde_json::to_string(&manifest).expect("expected operation to succeed");
        let deserialized: DraftManifest =
            serde_json::from_str(&json).expect("expected operation to succeed");
        assert_eq!(deserialized, manifest);
    }

    #[test]
    fn legacy_manifest_without_cleanup_continuation_stays_compatible() {
        let deserialized: DraftManifest = serde_json::from_str(r#"{"drafts":[]}"#)
            .expect("legacy manifest should remain readable");

        assert_eq!(deserialized, DraftManifest::default());
    }

    #[test]
    fn cleanup_continuation_roundtrips_in_the_v1_payload() {
        let manifest = DraftManifest {
            drafts: vec![entry("abc", Some("/a.rs"))],
            cleanup_continuation: Some(DraftCleanupContinuation {
                last_completed_file_name: "abc.draft".to_string(),
                wraparound_pending: true,
            }),
        };

        let json = serde_json::to_string(&manifest).expect("serialize continuation");
        let deserialized =
            serde_json::from_str::<DraftManifest>(&json).expect("deserialize continuation");

        assert_eq!(deserialized, manifest);
        assert!(
            deserialized
                .cleanup_continuation
                .as_ref()
                .is_some_and(DraftCleanupContinuation::is_trusted)
        );
    }

    #[test]
    fn malformed_cleanup_continuation_is_not_trusted() {
        assert!(
            !DraftCleanupContinuation {
                last_completed_file_name: "../draft".to_string(),
                wraparound_pending: true,
            }
            .is_trusted()
        );
    }

    #[test]
    fn manifest_authority_requires_trusted_variant() {
        assert!(DraftManifestAuthority::TRUSTED.is_trusted());
        assert!(
            !DraftManifestAuthority::untrusted(DraftManifestCompleteness::Partial).is_trusted()
        );
        assert!(
            !DraftManifestAuthority::Untrusted(DraftManifestCompleteness::Complete).is_trusted()
        );
        assert!(!DraftManifestAuthority::default().is_trusted());
    }

    #[test]
    fn draft_entry_legacy_json_roundtrips_unproven_leftover_and_rejects_untitled_mtime() {
        let legacy_json = format!(
            r#"{{"draft_id":"abc","original_path":"/a.rs","original_mtime_secs":{},"saved_at_secs":42}}"#,
            u64::MAX
        );
        let parsed: DraftEntry =
            serde_json::from_str(&legacy_json).expect("legacy u64::MAX mtime should parse");
        assert!(parsed.is_unproven_leftover());
        assert_eq!(parsed.backing_mtime(), Some(BackingMtime::UnprovenLeftover));
        let reserialized = serde_json::to_string(&parsed).expect("serialize DraftEntry");
        assert_eq!(reserialized, legacy_json);

        let untitled_with_mtime = r#"{"draft_id":"untitled-1","original_path":null,"original_mtime_secs":123,"saved_at_secs":42}"#;
        assert!(
            serde_json::from_str::<DraftEntry>(untitled_with_mtime).is_err(),
            "untitled draft carrying an mtime must be rejected on deserialize"
        );
    }

    #[test]
    fn find_by_path_skips_untitled_entries() {
        let manifest = DraftManifest {
            drafts: vec![entry("untitled-1", None), entry("abc", Some("/a.rs"))],
            cleanup_continuation: None,
        };
        assert_eq!(
            manifest.find_by_path(std::path::Path::new("/a.rs")),
            Some(&entry("abc", Some("/a.rs")))
        );
    }
}
