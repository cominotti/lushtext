// SPDX-License-Identifier: GPL-3.0-or-later

//! Draft persistence model — tracks unsaved buffer content stored on disk.
//!
//! When a user has unsaved changes and the editor exits (or crashes), drafts
//! preserve the buffer content so it can be restored on the next session.
//! The manifest maps draft IDs to original file paths and metadata.

use crate::document::paragraph_boundary::DocumentProfile;
use crate::values::{Bytes, ContentSha256, DraftId, FileIdentity, FileTimestamp, UnixSecs};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::path::{Path, PathBuf};

#[cfg(kani)]
mod kani_proofs;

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

/// Tagged backing-file freshness metadata captured for a file-backed draft entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub enum BackingFreshness {
    /// Metadata captured from the backing file when the draft was saved.
    Verified {
        /// Subsecond modification timestamp on disk when the draft was saved.
        mtime: FileTimestamp,
        /// Byte size on disk when the draft was saved.
        byte_size: Bytes,
        /// Optional POSIX `(device_id, inode)` identity at save time.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file_identity: Option<FileIdentity>,
        /// Optional bounded SHA-256 digest of the backing file bytes at save time.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        backing_sha256: Option<ContentSha256>,
    },
    /// Backing file metadata was unavailable at save time (still eligible for restore).
    UnknownAtSave,
    /// Rebuilt from an unregistered crash-leftover body whose backing freshness is
    /// unprovable; restore preserves it as stale instead of overwriting disk.
    UnprovenLeftover,
}

/// Backing-file state currently observed on disk when validating a draft restore.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub enum ObservedBackingState {
    /// Backing file does not exist or cannot be stated on disk.
    Missing,
    /// Backing file metadata (and optional bounded content digest) observed on disk.
    Present {
        /// Current subsecond modification timestamp on disk.
        mtime: FileTimestamp,
        /// Current byte size on disk.
        byte_size: Bytes,
        /// Optional POSIX `(device_id, inode)` currently observed on disk.
        file_identity: Option<FileIdentity>,
        /// Bounded SHA-256 digest of the current backing file, when computed by a worker.
        content_sha256: Option<ContentSha256>,
    },
}

/// Pure freshness classification returned by [`freshness_policy`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackingFreshnessVerdict {
    /// Backing file is proven unchanged; the draft is safe to restore.
    Fresh,
    /// Metadata drifted on matching byte size and a saved digest is available;
    /// the worker must hash the bounded backing bytes and re-evaluate [`freshness_policy`].
    NeedsContentDigest,
    /// Backing file diverged or freshness is unprovable; restore as stale.
    Stale,
    /// Backing file could not be observed on disk.
    Unavailable,
}

const fn identities_compatible(left: Option<FileIdentity>, right: Option<FileIdentity>) -> bool {
    match (left, right) {
        (Some(left), Some(right)) => left.device == right.device && left.inode == right.inode,
        _ => true,
    }
}

const fn timestamps_equal(left: FileTimestamp, right: FileTimestamp) -> bool {
    left.secs.get() == right.secs.get() && left.nanos == right.nanos
}

const fn bytes_equal(left: Bytes, right: Bytes) -> bool {
    left.get() == right.get()
}

const fn sha256_equal(left: ContentSha256, right: ContentSha256) -> bool {
    let left_bytes = left.as_bytes();
    let right_bytes = right.as_bytes();
    let mut index = 0usize;
    while index < 32 {
        if left_bytes[index] != right_bytes[index] {
            return false;
        }
        index += 1;
    }
    true
}

/// Classify whether a recorded [`BackingFreshness`] remains fresh against `observed`.
///
/// Pure and I/O-free:
/// 1. [`BackingFreshness::UnprovenLeftover`] is always `Stale`.
/// 2. [`BackingFreshness::UnknownAtSave`] remains eligible (`Fresh`).
/// 3. [`BackingFreshness::Verified`] against [`ObservedBackingState::Missing`] is `Unavailable`.
/// 4. If `byte_size` changed, the backing file is `Stale` without reading file bytes.
/// 5. If `mtime`, `byte_size`, and compatible `file_identity` match, the backing file is `Fresh`
///    without reading file bytes.
/// 6. Otherwise (`mtime` or `file_identity` drifted while `byte_size` matches), a recorded
///    `backing_sha256` resolves to `Fresh`/`Stale` once `content_sha256` is supplied, or asks the
///    worker via `NeedsContentDigest`; without a recorded digest, drift is conservatively `Stale`.
#[must_use]
pub const fn freshness_policy(
    recorded: &BackingFreshness,
    observed: ObservedBackingState,
) -> BackingFreshnessVerdict {
    match recorded {
        BackingFreshness::UnprovenLeftover => BackingFreshnessVerdict::Stale,
        BackingFreshness::UnknownAtSave => BackingFreshnessVerdict::Fresh,
        BackingFreshness::Verified {
            mtime,
            byte_size,
            file_identity,
            backing_sha256,
        } => match observed {
            ObservedBackingState::Missing => BackingFreshnessVerdict::Unavailable,
            ObservedBackingState::Present {
                mtime: observed_mtime,
                byte_size: observed_size,
                file_identity: observed_identity,
                content_sha256,
            } => {
                if !bytes_equal(*byte_size, observed_size) {
                    return BackingFreshnessVerdict::Stale;
                }
                if timestamps_equal(*mtime, observed_mtime)
                    && identities_compatible(*file_identity, observed_identity)
                {
                    return BackingFreshnessVerdict::Fresh;
                }
                match (backing_sha256, content_sha256) {
                    (Some(recorded_digest), Some(observed_digest)) => {
                        if sha256_equal(*recorded_digest, observed_digest) {
                            BackingFreshnessVerdict::Fresh
                        } else {
                            BackingFreshnessVerdict::Stale
                        }
                    }
                    (Some(_), None) => BackingFreshnessVerdict::NeedsContentDigest,
                    (None, _) => BackingFreshnessVerdict::Stale,
                }
            }
        },
    }
}

/// Document origin metadata recorded inside a [`DraftEntry`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DraftOrigin {
    /// Untitled buffer with no original path on disk.
    Untitled,
    /// File-backed buffer together with its backing-file freshness metadata.
    FileBacked {
        /// Original file path on disk.
        original_path: PathBuf,
        /// Recorded freshness metadata for stale detection.
        backing_freshness: BackingFreshness,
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
        backing_freshness: BackingFreshness,
        saved_at_secs: UnixSecs,
    ) -> Self {
        Self {
            draft_id: draft_id.into(),
            origin: DraftOrigin::FileBacked {
                original_path: original_path.into(),
                backing_freshness,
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

    /// Backing freshness metadata when this entry is file-backed.
    #[must_use]
    pub const fn backing_freshness(&self) -> Option<BackingFreshness> {
        match &self.origin {
            DraftOrigin::Untitled => None,
            DraftOrigin::FileBacked {
                backing_freshness, ..
            } => Some(*backing_freshness),
        }
    }

    /// Return whether this entry belongs to a backing file on disk.
    #[must_use]
    pub const fn is_file_backed(&self) -> bool {
        matches!(self.origin, DraftOrigin::FileBacked { .. })
    }

    /// Return whether this entry was reconstructed with unprovable freshness.
    #[must_use]
    pub const fn is_unproven_leftover(&self) -> bool {
        matches!(
            self.origin,
            DraftOrigin::FileBacked {
                backing_freshness: BackingFreshness::UnprovenLeftover,
                ..
            }
        )
    }
}

#[derive(Serialize, Deserialize)]
struct RawDraftEntry {
    draft_id: DraftId,
    original_path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    backing_freshness: Option<BackingFreshness>,
    saved_at_secs: UnixSecs,
}

impl Serialize for DraftEntry {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let (original_path, backing_freshness) = match &self.origin {
            DraftOrigin::Untitled => (None, None),
            DraftOrigin::FileBacked {
                original_path,
                backing_freshness,
            } => (Some(original_path.clone()), Some(*backing_freshness)),
        };
        RawDraftEntry {
            draft_id: self.draft_id.clone(),
            original_path,
            backing_freshness,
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
        let origin = match (raw.original_path, raw.backing_freshness) {
            (None, None) => DraftOrigin::Untitled,
            (None, Some(_)) => {
                return Err(serde::de::Error::custom(
                    "untitled draft entry cannot carry backing_freshness",
                ));
            }
            (Some(_), None) => {
                return Err(serde::de::Error::custom(
                    "file-backed draft entry must carry backing_freshness",
                ));
            }
            (Some(original_path), Some(backing_freshness)) => DraftOrigin::FileBacked {
                original_path,
                backing_freshness,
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
    /// The backing file changed, could not be proven unchanged, or was rebuilt
    /// as [`BackingFreshness::UnprovenLeftover`], so restoring could overwrite newer data.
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
                BackingFreshness::Verified {
                    mtime: FileTimestamp::new(UnixSecs::new(1000), 250),
                    byte_size: Bytes::from_bytes(42),
                    file_identity: Some(FileIdentity {
                        device: 7,
                        inode: 99,
                    }),
                    backing_sha256: None,
                },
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
            BackingFreshness::Verified {
                mtime: FileTimestamp::new(UnixSecs::new(9999), 0),
                byte_size: Bytes::from_bytes(10),
                file_identity: None,
                backing_sha256: None,
            },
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
    fn draft_entry_tagged_json_roundtrips_unproven_leftover_and_rejects_mismatched_origins() {
        let leftover_json = r#"{"draft_id":"abc","original_path":"/a.rs","backing_freshness":{"kind":"unproven_leftover"},"saved_at_secs":42}"#;
        let parsed: DraftEntry = serde_json::from_str(leftover_json)
            .expect("tagged unproven_leftover freshness should parse");
        assert!(parsed.is_unproven_leftover());
        assert_eq!(
            parsed.backing_freshness(),
            Some(BackingFreshness::UnprovenLeftover)
        );
        let reserialized = serde_json::to_string(&parsed).expect("serialize DraftEntry");
        assert_eq!(reserialized, leftover_json);

        let untitled_with_freshness = r#"{"draft_id":"untitled-1","original_path":null,"backing_freshness":{"kind":"unknown_at_save"},"saved_at_secs":42}"#;
        assert!(
            serde_json::from_str::<DraftEntry>(untitled_with_freshness).is_err(),
            "untitled draft carrying backing_freshness must be rejected on deserialize"
        );

        let file_without_freshness =
            r#"{"draft_id":"abc","original_path":"/a.rs","saved_at_secs":42}"#;
        assert!(
            serde_json::from_str::<DraftEntry>(file_without_freshness).is_err(),
            "file-backed draft missing backing_freshness must be rejected on deserialize"
        );
    }

    #[test]
    fn freshness_policy_handles_subsecond_drift_and_portal_identity_drift() {
        let digest = ContentSha256::from_bytes([0xAB; 32]);
        let other_digest = ContentSha256::from_bytes([0xCD; 32]);
        let mtime = FileTimestamp::new(UnixSecs::new(1_700_000_000), 123_456_789);
        let identity = FileIdentity {
            device: 10,
            inode: 20,
        };
        let recorded = BackingFreshness::Verified {
            mtime,
            byte_size: Bytes::from_bytes(64),
            file_identity: Some(identity),
            backing_sha256: Some(digest),
        };

        // Fast path: matching subsecond mtime, size, and identity -> Fresh with zero digest check.
        assert_eq!(
            freshness_policy(
                &recorded,
                ObservedBackingState::Present {
                    mtime,
                    byte_size: Bytes::from_bytes(64),
                    file_identity: Some(identity),
                    content_sha256: None,
                },
            ),
            BackingFreshnessVerdict::Fresh
        );

        // Byte-size change is Stale immediately with no digest needed.
        assert_eq!(
            freshness_policy(
                &recorded,
                ObservedBackingState::Present {
                    mtime,
                    byte_size: Bytes::from_bytes(65),
                    file_identity: Some(identity),
                    content_sha256: None,
                },
            ),
            BackingFreshnessVerdict::Stale
        );

        // Same whole-second mtime, changed nanoseconds -> NeedsContentDigest -> Stale on mismatch.
        let subsecond_mtime = FileTimestamp::new(UnixSecs::new(1_700_000_000), 999_999_999);
        assert_eq!(
            freshness_policy(
                &recorded,
                ObservedBackingState::Present {
                    mtime: subsecond_mtime,
                    byte_size: Bytes::from_bytes(64),
                    file_identity: Some(identity),
                    content_sha256: None,
                },
            ),
            BackingFreshnessVerdict::NeedsContentDigest
        );
        assert_eq!(
            freshness_policy(
                &recorded,
                ObservedBackingState::Present {
                    mtime: subsecond_mtime,
                    byte_size: Bytes::from_bytes(64),
                    file_identity: Some(identity),
                    content_sha256: Some(other_digest),
                },
            ),
            BackingFreshnessVerdict::Stale
        );

        // Portal `(dev, ino)` drift with identical SHA-256 -> Fresh.
        assert_eq!(
            freshness_policy(
                &recorded,
                ObservedBackingState::Present {
                    mtime,
                    byte_size: Bytes::from_bytes(64),
                    file_identity: Some(FileIdentity {
                        device: 99,
                        inode: 100,
                    }),
                    content_sha256: Some(digest),
                },
            ),
            BackingFreshnessVerdict::Fresh
        );

        // Conservative fallback when no backing digest was captured (e.g. oversized backing file).
        let undigested = BackingFreshness::Verified {
            mtime,
            byte_size: Bytes::from_bytes(64),
            file_identity: Some(identity),
            backing_sha256: None,
        };
        assert_eq!(
            freshness_policy(
                &undigested,
                ObservedBackingState::Present {
                    mtime: subsecond_mtime,
                    byte_size: Bytes::from_bytes(64),
                    file_identity: Some(identity),
                    content_sha256: None,
                },
            ),
            BackingFreshnessVerdict::Stale
        );

        assert_eq!(
            freshness_policy(&recorded, ObservedBackingState::Missing),
            BackingFreshnessVerdict::Unavailable
        );
        assert_eq!(
            freshness_policy(
                &BackingFreshness::UnprovenLeftover,
                ObservedBackingState::Missing,
            ),
            BackingFreshnessVerdict::Stale
        );
        assert_eq!(
            freshness_policy(
                &BackingFreshness::UnknownAtSave,
                ObservedBackingState::Missing,
            ),
            BackingFreshnessVerdict::Fresh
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
