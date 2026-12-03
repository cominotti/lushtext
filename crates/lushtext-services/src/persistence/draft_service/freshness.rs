// SPDX-License-Identifier: GPL-3.0-or-later

//! Backing-file freshness capture and verification for file-backed drafts.

use std::path::Path;

use lushtext_model::persistence::draft::{
    BackingFreshness, BackingFreshnessVerdict, ObservedBackingState, freshness_policy,
};
use lushtext_model::persistence::sidecar_identity::Sha256Hasher;
use lushtext_model::values::{Bytes, ContentSha256};

use super::MAX_AUTOMATIC_DRAFT_BYTES;
use crate::filesystem::{
    metadata as fs_metadata,
    read::{self as fs_read, BoundedStreamError},
    types::FileKind,
};

pub(crate) fn bounded_file_sha256_until<F: FnMut() -> bool>(
    path: &Path,
    cancelled: F,
) -> Result<ContentSha256, BoundedStreamError<std::convert::Infallible>> {
    let mut hasher = Sha256Hasher::new();
    fs_read::stream_bounded(
        path,
        MAX_AUTOMATIC_DRAFT_BYTES,
        Bytes::kib(64),
        cancelled,
        |chunk| {
            hasher.update(chunk);
            Ok::<(), std::convert::Infallible>(())
        },
    )?;
    Ok(hasher.finalize())
}

pub(crate) fn bounded_file_sha256(
    path: &Path,
) -> Result<ContentSha256, BoundedStreamError<std::convert::Infallible>> {
    bounded_file_sha256_until(path, || false)
}

/// Capture backing-file freshness metadata for a file-backed draft save.
///
/// Uses a single metadata stat and streams a bounded (`<= MAX_AUTOMATIC_DRAFT_BYTES`)
/// SHA-256 digest when eligible. Falls back to [`BackingFreshness::UnknownAtSave`]
/// when the backing file metadata cannot be observed.
#[must_use]
pub fn capture_backing_freshness(path: &Path) -> BackingFreshness {
    let Ok(facts) = fs_metadata::file_stat(path) else {
        return BackingFreshness::UnknownAtSave;
    };
    if facts.kind != FileKind::File {
        return BackingFreshness::UnknownAtSave;
    }
    let Some(mtime) = facts.stat.modified_at else {
        return BackingFreshness::UnknownAtSave;
    };
    let backing_sha256 = if facts.byte_size == 0 {
        Some(Sha256Hasher::new().finalize())
    } else if facts.byte_size <= MAX_AUTOMATIC_DRAFT_BYTES {
        bounded_file_sha256(path).ok()
    } else {
        None
    };
    BackingFreshness::Verified {
        mtime,
        byte_size: Bytes::from_bytes(facts.byte_size),
        file_identity: facts.stat.identity,
        backing_sha256,
    }
}

/// Verify `freshness` against the current on-disk state at `path`, streaming a
/// bounded SHA-256 digest only when the pure policy requests one.
pub(super) fn verify_backing_freshness(
    path: &Path,
    freshness: &BackingFreshness,
) -> BackingFreshnessVerdict {
    let observed_stat = fs_metadata::file_stat(path).ok();
    let initial_observed = observed_stat
        .as_ref()
        .filter(|facts| facts.kind == FileKind::File)
        .and_then(|facts| {
            facts
                .stat
                .modified_at
                .map(|mtime| ObservedBackingState::Present {
                    mtime,
                    byte_size: Bytes::from_bytes(facts.byte_size),
                    file_identity: facts.stat.identity,
                    content_sha256: None,
                })
        })
        .unwrap_or(ObservedBackingState::Missing);
    match freshness_policy(freshness, initial_observed) {
        BackingFreshnessVerdict::NeedsContentDigest => {
            let Some(facts) = observed_stat else {
                return BackingFreshnessVerdict::Unavailable;
            };
            if facts.byte_size > MAX_AUTOMATIC_DRAFT_BYTES {
                return BackingFreshnessVerdict::Stale;
            }
            match bounded_file_sha256(path) {
                Ok(content_sha256) => {
                    let Some(mtime) = facts.stat.modified_at else {
                        return BackingFreshnessVerdict::Unavailable;
                    };
                    freshness_policy(
                        freshness,
                        ObservedBackingState::Present {
                            mtime,
                            byte_size: Bytes::from_bytes(facts.byte_size),
                            file_identity: facts.stat.identity,
                            content_sha256: Some(content_sha256),
                        },
                    )
                }
                Err(BoundedStreamError::LimitExceeded { .. }) => BackingFreshnessVerdict::Stale,
                Err(
                    BoundedStreamError::Io(_)
                    | BoundedStreamError::Cancelled
                    | BoundedStreamError::Consumer(_),
                ) => BackingFreshnessVerdict::Unavailable,
            }
        }
        other => other,
    }
}
