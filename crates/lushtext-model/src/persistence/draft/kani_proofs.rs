// SPDX-License-Identifier: GPL-3.0-or-later

//! Kani proofs over [`super::freshness_policy`].
//!
//! These harnesses prove exhaustively that file-backed draft restore
//! validation never misclassifies `UnprovenLeftover`, missing files, byte-size
//! mismatches, subsecond timestamp drift, portal `(dev, ino)` drift, or
//! conservative undigested drift. Compiled only under `cfg(kani)`.

use super::{BackingFreshness, BackingFreshnessVerdict, ObservedBackingState, freshness_policy};
use crate::values::{Bytes, ContentSha256, FileIdentity, FileTimestamp, UnixSecs};

fn any_freshness() -> BackingFreshness {
    let kind: u8 = kani::any();
    kani::assume(kind < 3);
    match kind {
        0 => BackingFreshness::UnknownAtSave,
        1 => BackingFreshness::UnprovenLeftover,
        _ => BackingFreshness::Verified {
            mtime: FileTimestamp::new(UnixSecs::new(kani::any()), kani::any()),
            byte_size: Bytes::from_bytes(kani::any()),
            file_identity: kani::any(),
            backing_sha256: kani::any(),
        },
    }
}

fn any_observed() -> ObservedBackingState {
    if kani::any() {
        ObservedBackingState::Missing
    } else {
        ObservedBackingState::Present {
            mtime: FileTimestamp::new(UnixSecs::new(kani::any()), kani::any()),
            byte_size: Bytes::from_bytes(kani::any()),
            file_identity: kani::any(),
            content_sha256: kani::any(),
        }
    }
}

#[kani::proof]
fn freshness_policy_non_verified_and_missing_states_are_total() {
    let recorded = any_freshness();
    let observed = any_observed();
    let verdict = freshness_policy(&recorded, observed);

    match recorded {
        BackingFreshness::UnprovenLeftover => {
            assert_eq!(verdict, BackingFreshnessVerdict::Stale);
        }
        BackingFreshness::UnknownAtSave => {
            assert_eq!(verdict, BackingFreshnessVerdict::Fresh);
        }
        BackingFreshness::Verified { .. } => {
            if matches!(observed, ObservedBackingState::Missing) {
                assert_eq!(verdict, BackingFreshnessVerdict::Unavailable);
            }
        }
    }

    kani::cover!(verdict == BackingFreshnessVerdict::Fresh);
    kani::cover!(verdict == BackingFreshnessVerdict::NeedsContentDigest);
    kani::cover!(verdict == BackingFreshnessVerdict::Stale);
    kani::cover!(verdict == BackingFreshnessVerdict::Unavailable);
}

#[kani::proof]
fn freshness_policy_verified_byte_size_and_digest_invariants() {
    let rec_mtime = FileTimestamp::new(UnixSecs::new(kani::any()), kani::any());
    let rec_size = Bytes::from_bytes(kani::any());
    let rec_id: Option<FileIdentity> = kani::any();
    let rec_sha: Option<ContentSha256> = kani::any();

    let obs_mtime = FileTimestamp::new(UnixSecs::new(kani::any()), kani::any());
    let obs_size = Bytes::from_bytes(kani::any());
    let obs_id: Option<FileIdentity> = kani::any();
    let obs_sha: Option<ContentSha256> = kani::any();

    let recorded = BackingFreshness::Verified {
        mtime: rec_mtime,
        byte_size: rec_size,
        file_identity: rec_id,
        backing_sha256: rec_sha,
    };
    let observed = ObservedBackingState::Present {
        mtime: obs_mtime,
        byte_size: obs_size,
        file_identity: obs_id,
        content_sha256: obs_sha,
    };
    let verdict = freshness_policy(&recorded, observed);

    let id_ok = match (rec_id, obs_id) {
        (Some(a), Some(b)) => a == b,
        _ => true,
    };

    if rec_size != obs_size {
        assert_eq!(verdict, BackingFreshnessVerdict::Stale);
    } else if rec_mtime == obs_mtime && id_ok {
        assert_eq!(verdict, BackingFreshnessVerdict::Fresh);
    } else {
        match (rec_sha, obs_sha) {
            (Some(a), Some(b)) if a == b => {
                assert_eq!(verdict, BackingFreshnessVerdict::Fresh);
            }
            (Some(_), Some(_)) => {
                assert_eq!(verdict, BackingFreshnessVerdict::Stale);
            }
            (Some(_), None) => {
                assert_eq!(verdict, BackingFreshnessVerdict::NeedsContentDigest);
            }
            (None, _) => {
                assert_eq!(verdict, BackingFreshnessVerdict::Stale);
            }
        }
    }

    kani::cover!(rec_size != obs_size && verdict == BackingFreshnessVerdict::Stale);
    kani::cover!(
        rec_size == obs_size
            && rec_mtime == obs_mtime
            && !id_ok
            && verdict == BackingFreshnessVerdict::Fresh
    );
    kani::cover!(
        rec_size == obs_size
            && rec_mtime == obs_mtime
            && !id_ok
            && verdict == BackingFreshnessVerdict::Stale
    );
    kani::cover!(
        rec_size == obs_size
            && rec_mtime != obs_mtime
            && rec_sha.is_none()
            && verdict == BackingFreshnessVerdict::Stale
    );
    kani::cover!(verdict == BackingFreshnessVerdict::NeedsContentDigest);
}
