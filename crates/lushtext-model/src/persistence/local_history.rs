// SPDX-License-Identifier: GPL-3.0-or-later

//! Persisted local-history metadata for one saved document.
//!
//! Local history stores full-text snapshots on disk, but the UI usually needs
//! lightweight metadata first so it can list timestamps and capture origins
//! without reading every snapshot body up front. This module keeps those value
//! types pure and serialization-friendly for the service layer.

use serde::{Deserialize, Serialize};

use super::sidecar_identity::{DocumentSidecarIdentity, next_record_id};
use crate::values::{Bytes, ContentSha256, SnapshotId, UnixMillis};

#[cfg(kani)]
mod kani_proofs;

/// Why one local-history snapshot was captured.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum LocalHistorySnapshotOrigin {
    /// Snapshot of the saved content that existed before the first unsaved edit.
    Baseline,
    /// Snapshot captured during a long unsaved editing session.
    Periodic,
    /// Snapshot captured after a successful save.
    Save,
    /// Snapshot captured immediately before restoring older history into the buffer.
    RestoreSafety,
    /// Snapshot reconstructed from a surviving text file after metadata repair.
    Recovered,
}

impl LocalHistorySnapshotOrigin {
    /// Human-friendly label shown in the history browser.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Baseline => "Before edits",
            Self::Periodic => "While editing",
            Self::Save => "Saved",
            Self::RestoreSafety => "Before restore",
            Self::Recovered => "Recovered snapshot",
        }
    }
}

/// Metadata for one stored local-history snapshot.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LocalHistorySnapshotMeta {
    /// Stable snapshot identifier used as the on-disk filename stem.
    pub snapshot_id: SnapshotId,
    /// Capture timestamp in epoch milliseconds so newest/oldest ordering stays stable.
    pub captured_at_millis: UnixMillis,
    /// Why this snapshot exists.
    pub origin: LocalHistorySnapshotOrigin,
    /// UTF-8 byte length of the normalized stored text.
    pub byte_len: Bytes,
    /// Validated SHA-256 digest of the stored text used for deduplication.
    pub content_sha256: ContentSha256,
}

impl LocalHistorySnapshotMeta {
    /// Create metadata for one freshly captured snapshot.
    #[must_use]
    pub fn new(
        origin: LocalHistorySnapshotOrigin,
        byte_len: Bytes,
        content_sha256: ContentSha256,
    ) -> Self {
        Self {
            snapshot_id: SnapshotId::new(next_record_id("history")),
            captured_at_millis: UnixMillis::now(),
            origin,
            byte_len,
            content_sha256,
        }
    }
}

/// Persisted local-history lineage for one saved document identity.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LocalHistoryDocument {
    /// Saved-file identity this lineage belongs to.
    pub identity: DocumentSidecarIdentity,
    /// Snapshot metadata stored newest-first after normalization.
    pub snapshots: Vec<LocalHistorySnapshotMeta>,
}

impl LocalHistoryDocument {
    /// Create an empty history lineage for a resolved saved-file identity.
    #[must_use]
    pub fn empty(identity: DocumentSidecarIdentity) -> Self {
        Self {
            identity,
            snapshots: Vec::new(),
        }
    }

    /// Keep snapshots ordered from newest to oldest for browse surfaces and pruning.
    pub fn sort_newest_first(&mut self) {
        retention_policy::sort_newest_first(&mut self.snapshots);
    }
}

/// Pure, `Arc`-free local-history deduplication, merge, and retention policy.
pub mod retention_policy {
    use super::{LocalHistoryDocument, LocalHistorySnapshotMeta};
    use crate::values::{Bytes, ContentSha256, SnapshotId, UnixMillis};
    use std::cmp::Ordering;
    use std::collections::HashSet;

    const fn sha256_equal(left: &ContentSha256, right: &ContentSha256) -> bool {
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

    /// Return whether a candidate snapshot duplicates the latest stored snapshot
    /// on both UTF-8 byte length and SHA-256 content digest.
    #[must_use]
    pub const fn is_duplicate_latest(
        latest_len: Bytes,
        latest_sha256: &ContentSha256,
        candidate_len: Bytes,
        candidate_sha256: &ContentSha256,
    ) -> bool {
        latest_len.as_bytes() == candidate_len.as_bytes()
            && sha256_equal(latest_sha256, candidate_sha256)
    }

    /// Return whether `document`'s newest snapshot matches `(candidate_len, candidate_sha256)`.
    #[must_use]
    pub fn should_deduplicate_latest(
        document: &LocalHistoryDocument,
        candidate_len: Bytes,
        candidate_sha256: &ContentSha256,
    ) -> bool {
        document.snapshots.first().is_some_and(|latest| {
            is_duplicate_latest(
                latest.byte_len,
                &latest.content_sha256,
                candidate_len,
                candidate_sha256,
            )
        })
    }

    /// Compare two snapshot keys newest-first (`captured_at_millis` desc, `snapshot_id` desc).
    #[must_use]
    pub fn compare_snapshot_order(
        left: &LocalHistorySnapshotMeta,
        right: &LocalHistorySnapshotMeta,
    ) -> Ordering {
        right
            .captured_at_millis
            .cmp(&left.captured_at_millis)
            .then_with(|| right.snapshot_id.cmp(&left.snapshot_id))
    }

    /// Sort snapshot metadata newest-first in place.
    pub fn sort_newest_first(snapshots: &mut [LocalHistorySnapshotMeta]) {
        snapshots.sort_by(compare_snapshot_order);
    }

    /// Remove duplicate `snapshot_id` entries while preserving the first occurrence.
    pub fn deduplicate_snapshot_ids(snapshots: &mut Vec<LocalHistorySnapshotMeta>) {
        let mut seen = HashSet::new();
        snapshots.retain(|meta| seen.insert(meta.snapshot_id.clone()));
    }

    /// Sort `document` newest-first and drain any snapshots past `per_document_cap`.
    pub fn trim_document_to_cap(
        document: &mut LocalHistoryDocument,
        per_document_cap: usize,
    ) -> Vec<LocalHistorySnapshotMeta> {
        sort_newest_first(&mut document.snapshots);
        if document.snapshots.len() <= per_document_cap {
            return Vec::new();
        }
        document.snapshots.drain(per_document_cap..).collect()
    }

    /// Merge `migrated` snapshots into `target`, deduplicating ID collisions
    /// first-seen-wins (`target` precedes `migrated`), sorting newest-first, and
    /// trimming past `per_document_cap`. Returns the pruned snapshots.
    pub fn merge_lineage_snapshots(
        target: &mut LocalHistoryDocument,
        migrated: impl IntoIterator<Item = LocalHistorySnapshotMeta>,
        per_document_cap: usize,
    ) -> Vec<LocalHistorySnapshotMeta> {
        target.snapshots.extend(migrated);
        deduplicate_snapshot_ids(&mut target.snapshots);
        trim_document_to_cap(target, per_document_cap)
    }

    /// Select the indices into `entries` (each `(captured_at_millis, snapshot_id)`)
    /// that survive a `global_cap` newest-first trim.
    #[must_use]
    pub fn select_global_retained_indices(
        entries: &[(UnixMillis, &SnapshotId)],
        global_cap: usize,
    ) -> Vec<usize> {
        if entries.len() <= global_cap {
            return (0..entries.len()).collect();
        }
        let mut indices: Vec<usize> = (0..entries.len()).collect();
        indices.sort_by(|&left, &right| {
            entries[right]
                .0
                .cmp(&entries[left].0)
                .then_with(|| entries[right].1.cmp(entries[left].1))
        });
        indices.truncate(global_cap);
        indices
    }

    /// Fixed-size, allocation-free snapshot descriptor for exhaustive Kani verification.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    #[cfg_attr(kani, derive(kani::Arbitrary))]
    pub struct RetentionSlotKey {
        /// Whether this slot holds a real snapshot.
        pub present: bool,
        /// Capture timestamp in epoch milliseconds.
        pub captured_at_millis: UnixMillis,
        /// Monotonic tie-breaker representing `snapshot_id`.
        pub tie_id: u64,
    }

    /// Allocation-free pure core of collision deduplication plus newest-first cap enforcement.
    ///
    /// Mirrors [`merge_lineage_snapshots`] and [`select_global_retained_indices`]:
    /// among `present` entries sharing `tie_id`, only the first seen in scan order
    /// remains eligible, and at most `cap` newest eligible entries remain `true`.
    #[must_use]
    pub fn plan_retained_slots_fixed<const N: usize>(
        slots: &[RetentionSlotKey; N],
        cap: usize,
    ) -> [bool; N] {
        let mut eligible = [false; N];
        let mut idx = 0usize;
        while idx < N {
            if slots[idx].present {
                let mut duplicate = false;
                let mut prev = 0usize;
                while prev < idx {
                    if eligible[prev] && slots[prev].tie_id == slots[idx].tie_id {
                        duplicate = true;
                        break;
                    }
                    prev += 1;
                }
                eligible[idx] = !duplicate;
            }
            idx += 1;
        }

        let mut keep = [false; N];
        let mut kept = 0usize;
        while kept < cap {
            let mut best: Option<usize> = None;
            let mut probe = 0usize;
            while probe < N {
                if eligible[probe] && !keep[probe] {
                    best = Some(match best {
                        None => probe,
                        Some(current) => {
                            let probe_key =
                                (slots[probe].captured_at_millis.get(), slots[probe].tie_id);
                            let current_key = (
                                slots[current].captured_at_millis.get(),
                                slots[current].tie_id,
                            );
                            if probe_key.0 > current_key.0
                                || (probe_key.0 == current_key.0 && probe_key.1 > current_key.1)
                            {
                                probe
                            } else {
                                current
                            }
                        }
                    });
                }
                probe += 1;
            }
            let Some(chosen) = best else {
                break;
            };
            keep[chosen] = true;
            kept += 1;
        }
        keep
    }
}

/// One loaded local-history snapshot with its full text body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalHistorySnapshot {
    /// Metadata used in list rows and action routing.
    pub meta: LocalHistorySnapshotMeta,
    /// Full normalized UTF-8 text stored for restore and copy workflows.
    pub text: String,
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::persistence::sidecar_identity::DocumentSidecarIdentity;

    #[test]
    fn snapshot_origin_labels_match_browser_copy() {
        assert_eq!(LocalHistorySnapshotOrigin::Baseline.label(), "Before edits");
        assert_eq!(
            LocalHistorySnapshotOrigin::Periodic.label(),
            "While editing"
        );
        assert_eq!(LocalHistorySnapshotOrigin::Save.label(), "Saved");
        assert_eq!(
            LocalHistorySnapshotOrigin::RestoreSafety.label(),
            "Before restore"
        );
        assert_eq!(
            LocalHistorySnapshotOrigin::Recovered.label(),
            "Recovered snapshot"
        );
    }

    #[test]
    fn document_sort_keeps_newest_first() {
        let identity = DocumentSidecarIdentity::from_paths(
            PathBuf::from("/tmp/file.txt"),
            PathBuf::from("/tmp/file.txt"),
        );
        let mut document = LocalHistoryDocument::empty(identity);
        document.snapshots = vec![
            LocalHistorySnapshotMeta {
                snapshot_id: SnapshotId::from("history-b"),
                captured_at_millis: UnixMillis::new(10),
                origin: LocalHistorySnapshotOrigin::Save,
                byte_len: Bytes::from_bytes(10),
                content_sha256: ContentSha256::from_bytes([1; 32]),
            },
            LocalHistorySnapshotMeta {
                snapshot_id: SnapshotId::from("history-c"),
                captured_at_millis: UnixMillis::new(20),
                origin: LocalHistorySnapshotOrigin::Baseline,
                byte_len: Bytes::from_bytes(20),
                content_sha256: ContentSha256::from_bytes([2; 32]),
            },
            LocalHistorySnapshotMeta {
                snapshot_id: SnapshotId::from("history-a"),
                captured_at_millis: UnixMillis::new(20),
                origin: LocalHistorySnapshotOrigin::Periodic,
                byte_len: Bytes::from_bytes(20),
                content_sha256: ContentSha256::from_bytes([3; 32]),
            },
        ];

        document.sort_newest_first();

        assert_eq!(document.snapshots[0].snapshot_id.as_str(), "history-c");
        assert_eq!(document.snapshots[1].snapshot_id.as_str(), "history-a");
        assert_eq!(document.snapshots[2].snapshot_id.as_str(), "history-b");
    }

    #[test]
    fn retention_policy_dedup_requires_both_size_and_sha256() {
        let digest = ContentSha256::from_bytes([0x11; 32]);
        let other = ContentSha256::from_bytes([0x22; 32]);
        assert!(retention_policy::is_duplicate_latest(
            Bytes::from_bytes(5),
            &digest,
            Bytes::from_bytes(5),
            &digest,
        ));
        assert!(!retention_policy::is_duplicate_latest(
            Bytes::from_bytes(5),
            &digest,
            Bytes::from_bytes(6),
            &digest,
        ));
        assert!(!retention_policy::is_duplicate_latest(
            Bytes::from_bytes(5),
            &digest,
            Bytes::from_bytes(5),
            &other,
        ));
    }

    #[test]
    fn retention_policy_merge_deduplicates_first_seen_and_enforces_caps() {
        let identity = DocumentSidecarIdentity::from_paths(
            PathBuf::from("/tmp/file.txt"),
            PathBuf::from("/tmp/file.txt"),
        );
        let mut target = LocalHistoryDocument::empty(identity);
        target.snapshots.push(LocalHistorySnapshotMeta {
            snapshot_id: SnapshotId::from("history-a"),
            captured_at_millis: UnixMillis::new(10),
            origin: LocalHistorySnapshotOrigin::Save,
            byte_len: Bytes::from_bytes(3),
            content_sha256: ContentSha256::from_bytes([0xAA; 32]),
        });
        let migrated = vec![
            LocalHistorySnapshotMeta {
                snapshot_id: SnapshotId::from("history-a"),
                captured_at_millis: UnixMillis::new(99),
                origin: LocalHistorySnapshotOrigin::Baseline,
                byte_len: Bytes::from_bytes(3),
                content_sha256: ContentSha256::from_bytes([0xBB; 32]),
            },
            LocalHistorySnapshotMeta {
                snapshot_id: SnapshotId::from("history-b"),
                captured_at_millis: UnixMillis::new(30),
                origin: LocalHistorySnapshotOrigin::Periodic,
                byte_len: Bytes::from_bytes(4),
                content_sha256: ContentSha256::from_bytes([0xCC; 32]),
            },
            LocalHistorySnapshotMeta {
                snapshot_id: SnapshotId::from("history-c"),
                captured_at_millis: UnixMillis::new(20),
                origin: LocalHistorySnapshotOrigin::Save,
                byte_len: Bytes::from_bytes(5),
                content_sha256: ContentSha256::from_bytes([0xDD; 32]),
            },
        ];

        let pruned = retention_policy::merge_lineage_snapshots(&mut target, migrated, 2);
        assert_eq!(target.snapshots.len(), 2);
        assert_eq!(target.snapshots[0].snapshot_id.as_str(), "history-b");
        assert_eq!(target.snapshots[1].snapshot_id.as_str(), "history-c");
        assert_eq!(pruned.len(), 1);
        assert_eq!(pruned[0].snapshot_id.as_str(), "history-a");
        // The kept collision inside pruned came from target, not migrated.
        assert_eq!(
            pruned[0].content_sha256,
            ContentSha256::from_bytes([0xAA; 32])
        );
    }
}
