// SPDX-License-Identifier: GPL-3.0-or-later

//! Explicit-retention wrappers for local-history conformance tests.

use std::path::Path;

use lushtext_model::persistence::local_history::LocalHistorySnapshotOrigin;
use lushtext_model::values::UnixMillis;

use super::{
    LocalHistoryCaptureOutcome, LocalHistoryCapturePolicy, LocalHistoryError, RetentionPolicy,
    SnapshotPreservation, capture_snapshot_for_path_with_retention, move_path_tree_with_retention,
    preserve_snapshot_for_path_with_retention,
};

/// Explicit retention caps for test/conformance runs without global state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalHistoryRetentionCaps {
    /// Maximum snapshots kept per document lineage.
    pub per_document: usize,
    /// Maximum snapshots kept across the entire local-history store.
    pub global: usize,
}

impl From<LocalHistoryRetentionCaps> for RetentionPolicy {
    fn from(caps: LocalHistoryRetentionCaps) -> Self {
        Self {
            per_document_cap: caps.per_document,
            global_cap: caps.global,
        }
    }
}

/// Capture one snapshot using explicit caller-supplied retention caps.
///
/// # Errors
///
/// Same as [`super::capture_snapshot_for_path`].
pub fn capture_snapshot_for_path_with_caps(
    data_dir: &Path,
    path: &Path,
    text: &str,
    origin: LocalHistorySnapshotOrigin,
    policy: LocalHistoryCapturePolicy,
    caps: LocalHistoryRetentionCaps,
) -> Result<LocalHistoryCaptureOutcome, LocalHistoryError> {
    capture_snapshot_for_path_with_retention(data_dir, path, text, origin, policy, caps.into())
}

/// Persist one already-stored snapshot copy under `data_dir` using explicit retention caps.
///
/// # Errors
///
/// Same as [`super::preserve_snapshot_for_path`].
pub fn preserve_snapshot_for_path_with_caps(
    data_dir: &Path,
    path: &Path,
    text: &str,
    origin: LocalHistorySnapshotOrigin,
    captured_at_millis: UnixMillis,
    caps: LocalHistoryRetentionCaps,
) -> Result<SnapshotPreservation, LocalHistoryError> {
    preserve_snapshot_for_path_with_retention(
        data_dir,
        path,
        text,
        origin,
        captured_at_millis,
        caps.into(),
    )
}

/// Move local-history lineages after an in-app rename using explicit retention caps.
///
/// # Errors
///
/// Same as [`super::move_path_tree`].
pub fn move_path_tree_with_caps(
    data_dir: &Path,
    old_path: &Path,
    new_path: &Path,
    caps: LocalHistoryRetentionCaps,
) -> Result<usize, LocalHistoryError> {
    move_path_tree_with_retention(data_dir, old_path, new_path, caps.into())
}
