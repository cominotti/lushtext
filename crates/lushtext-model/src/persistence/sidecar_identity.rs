// SPDX-License-Identifier: GPL-3.0-or-later

//! Stable document identity helpers for bookmark, note, and history sidecars.
//!
//! The UI and services reason about notes as "belonging to a saved file path",
//! but persistence needs a filesystem-safe filename that survives restarts.
//! This module keeps that identity shaping explicit and deterministic without
//! pulling GTK or blocking I/O into the model layer.

use crate::values::{ContentSha256, FileIdentity, SidecarId, UnixMillis, UnixSecs};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Stable identity for one file-backed note sidecar document.
///
/// `display_path` preserves the human-readable path shown in UI and export
/// flows, while `canonical_path` is the deduplicated filesystem identity used
/// to derive the sidecar filename.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DocumentSidecarIdentity {
    /// Original absolute path shown back to the user.
    pub display_path: PathBuf,
    /// Canonical absolute path used for identity and rename migration.
    pub canonical_path: PathBuf,
    /// Deterministic hash of `canonical_path`, used as the sidecar filename stem.
    pub sidecar_id: SidecarId,
    /// Advisory platform `(device, inode)` captured from the canonical target when available.
    ///
    /// Strictly informational for future manual orphan-relink UI; never used for
    /// automatic migration or pathless matching.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_file_identity: Option<FileIdentity>,
}

impl DocumentSidecarIdentity {
    /// Build a stable identity from a display path and its already-resolved
    /// canonical filesystem path.
    #[must_use]
    pub fn from_paths(display_path: PathBuf, canonical_path: PathBuf) -> Self {
        Self::from_paths_with_identity(display_path, canonical_path, None)
    }

    /// Build a stable identity carrying an optional advisory [`FileIdentity`].
    #[must_use]
    pub fn from_paths_with_identity(
        display_path: PathBuf,
        canonical_path: PathBuf,
        last_file_identity: Option<FileIdentity>,
    ) -> Self {
        Self {
            sidecar_id: SidecarId::new(stable_path_hash(&canonical_path)),
            display_path,
            canonical_path,
            last_file_identity,
        }
    }

    /// Attach an optional advisory [`FileIdentity`] to this sidecar identity.
    #[must_use]
    pub const fn with_last_file_identity(mut self, identity: Option<FileIdentity>) -> Self {
        self.last_file_identity = identity;
        self
    }

    /// Return heap bytes retained by owned paths and the stable identifier.
    #[must_use]
    pub fn retained_heap_byte_weight(&self) -> u64 {
        u64::try_from(
            self.display_path
                .capacity()
                .saturating_add(self.canonical_path.capacity())
                .saturating_add(self.sidecar_id.as_str().len()),
        )
        .unwrap_or(u64::MAX)
    }
}

/// Generate a deterministic sidecar hash from lossless path bytes.
///
/// Uses the first 16 bytes (128-bit lowercase hex prefix) of SHA-256 over
/// `path.as_os_str().as_encoded_bytes()`, eliminating lossy UTF-8 collisions
/// while keeping filenames compact inside deep data directories.
#[must_use]
pub fn stable_path_hash(path: &Path) -> String {
    let digest = Sha256::digest(path.as_os_str().as_encoded_bytes());
    let mut out = String::with_capacity(32);
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for &byte in &digest[..16] {
        out.push(char::from(HEX[usize::from(byte >> 4)]));
        out.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    out
}

/// Streaming SHA-256 accumulator returning a validated [`ContentSha256`].
#[derive(Clone, Debug, Default)]
pub struct Sha256Hasher(Sha256);

impl Sha256Hasher {
    /// Create a fresh SHA-256 hasher.
    #[must_use]
    pub fn new() -> Self {
        Self(Sha256::new())
    }

    /// Feed a chunk of bytes into the digest.
    pub fn update(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    /// Finalize the stream into a validated [`ContentSha256`].
    #[must_use]
    pub fn finalize(self) -> ContentSha256 {
        let digest: [u8; 32] = self.0.finalize().into();
        ContentSha256::from_bytes(digest)
    }
}

/// Compute the full validated SHA-256 [`ContentSha256`] digest of `bytes`.
#[must_use]
pub fn sha256_digest(bytes: &[u8]) -> ContentSha256 {
    let digest: [u8; 32] = Sha256::digest(bytes).into();
    ContentSha256::from_bytes(digest)
}

/// Generate a collision-resistant ID for newly persisted records.
///
/// The timestamp keeps IDs roughly time ordered for debugging, while the
/// monotonic counter avoids collisions when several records are created in the
/// same system-time tick. Callers use the requested prefix to keep bookmark,
/// note, history, and untitled-draft identities recognizable and filesystem-safe.
#[must_use]
pub fn next_record_id(prefix: &str) -> String {
    static NEXT_ID_COUNTER: AtomicU64 = AtomicU64::new(1);

    let now_nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let counter = NEXT_ID_COUNTER.fetch_add(1, Ordering::Relaxed);

    format!("{prefix}-{now_nanos:032x}-{counter:016x}")
}

/// Current UNIX timestamp in seconds for persisted note metadata.
#[must_use]
pub fn now_epoch_secs() -> UnixSecs {
    UnixSecs::now()
}

/// Current UNIX timestamp in milliseconds for persisted snapshot ordering.
#[must_use]
pub fn now_epoch_millis() -> UnixMillis {
    UnixMillis::now()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_hash_is_deterministic() {
        let path = Path::new("/tmp/project/src/main.rs");
        assert_eq!(stable_path_hash(path), stable_path_hash(path));
    }

    #[test]
    fn stable_hash_changes_with_path() {
        assert_ne!(
            stable_path_hash(Path::new("/tmp/a.rs")),
            stable_path_hash(Path::new("/tmp/b.rs"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn distinct_non_utf8_paths_produce_distinct_sidecar_ids() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let path_a = Path::new(OsStr::from_bytes(b"/tmp/\xff/note.txt"));
        let path_b = Path::new(OsStr::from_bytes(b"/tmp/\xfe/note.txt"));
        let id_a = DocumentSidecarIdentity::from_paths(path_a.to_path_buf(), path_a.to_path_buf());
        let id_b = DocumentSidecarIdentity::from_paths(path_b.to_path_buf(), path_b.to_path_buf());
        assert_ne!(id_a.sidecar_id, id_b.sidecar_id);
    }

    #[test]
    fn sha256_digest_changes_with_content() {
        assert_ne!(sha256_digest(b"alpha"), sha256_digest(b"beta"));
    }

    #[test]
    fn next_record_id_uses_requested_prefix() {
        assert!(next_record_id("bookmark").starts_with("bookmark-"));
        assert!(next_record_id("document-note").starts_with("document-note-"));
    }

    #[test]
    fn identity_uses_canonical_hash() {
        let identity = DocumentSidecarIdentity::from_paths(
            PathBuf::from("/tmp/link.rs"),
            PathBuf::from("/tmp/real.rs"),
        );

        assert_eq!(
            identity.sidecar_id.as_str(),
            stable_path_hash(Path::new("/tmp/real.rs"))
        );
        assert_eq!(identity.sidecar_id.as_str().len(), 32);
        assert_eq!(identity.last_file_identity, None);

        let with_id = identity.with_last_file_identity(Some(FileIdentity {
            device: 7,
            inode: 42,
        }));
        let json = serde_json::to_string(&with_id).expect("serialize identity");
        let parsed: DocumentSidecarIdentity =
            serde_json::from_str(&json).expect("deserialize identity");
        assert_eq!(parsed, with_id);
    }

    #[test]
    fn sha256_digest_matches_known_empty_vector() {
        assert_eq!(
            sha256_digest(b"").to_hex(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn epoch_helpers_return_current_nonzero_time_units() {
        let secs = now_epoch_secs();
        let millis = now_epoch_millis();

        assert!(secs.get() > 1_700_000_000);
        assert!(millis.get() >= secs.get() * 1000);
    }
}
