// SPDX-License-Identifier: GPL-3.0-or-later

//! Property tests for encoding, line-ending, and sidecar identity helpers.
//!
//! These domain helpers are pure and cheap, making them a good fit for
//! generated round-trip and determinism checks.

use std::path::{Path, PathBuf};

use lushtext_model::document::encoding::{DetectedLineEnding, DocumentEncoding, SaveLineEnding};
use lushtext_model::persistence::sidecar_identity::{sha256_digest, stable_path_hash};
use proptest::prelude::*;

use crate::support;

/// All document encodings exposed by the current picker.
const DOCUMENT_ENCODINGS: [DocumentEncoding; 6] = DocumentEncoding::COMMON;

proptest! {
    #![proptest_config(support::property_config())]

    #[test]
    fn document_encoding_ids_roundtrip(encoding in prop::sample::select(&DOCUMENT_ENCODINGS)) {
        prop_assert_eq!(DocumentEncoding::from_id(encoding.id()), Some(encoding));
        prop_assert!(!encoding.id().is_empty());
        prop_assert!(!encoding.label().is_empty());
        prop_assert_eq!(encoding.writes_bom(), matches!(
            encoding,
            DocumentEncoding::Utf8Bom | DocumentEncoding::Utf16Le | DocumentEncoding::Utf16Be
        ));
    }

    #[test]
    fn save_line_ending_ids_and_separators_are_stable(
        line_ending in prop::sample::select(&SaveLineEnding::ALL),
    ) {
        prop_assert_eq!(SaveLineEnding::from_id(line_ending.id()), Some(line_ending));
        prop_assert!(!line_ending.id().is_empty());
        prop_assert!(!line_ending.label().is_empty());
        prop_assert!(!line_ending.separator().is_empty());
    }

    #[test]
    fn detected_line_ending_ids_are_stable(
        detected in prop::sample::select(&DetectedLineEnding::ALL),
    ) {
        prop_assert_eq!(DetectedLineEnding::from_id(detected.id()), Some(detected));
        prop_assert!(!detected.id().is_empty());
        prop_assert!(!detected.label().is_empty());
        prop_assert_eq!(detected.is_mixed(), matches!(detected, DetectedLineEnding::Mixed));
    }

    #[test]
    fn sidecar_hashes_are_deterministic_and_content_sensitive(
        bytes in prop::collection::vec(any::<u8>(), 0..=support::MAX_BYTE_VECTOR_LEN),
        extra in any::<u8>(),
    ) {
        let mut changed = bytes.clone();
        changed.push(extra);

        prop_assert_eq!(sha256_digest(&bytes), sha256_digest(&bytes));
        prop_assert_ne!(sha256_digest(&bytes), sha256_digest(&changed));
    }

    #[test]
    fn path_hash_uses_lossless_sha256_prefix(suffix in support::path_suffix()) {
        let path = append_suffix(Path::new("/workspace/folder"), &suffix);
        let expected = sha256_digest(path.as_os_str().as_encoded_bytes()).to_hex();

        prop_assert_eq!(stable_path_hash(&path), &expected[..32]);
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_paths_with_identical_lossy_form_have_distinct_hashes(
        a in 0x80u8..=0xfeu8,
        b in 0x80u8..=0xfeu8,
    ) {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        prop_assume!(a != b);
        let bytes_a = [b'/', b'w', b'/', a];
        let bytes_b = [b'/', b'w', b'/', b];
        let path_a = Path::new(OsStr::from_bytes(&bytes_a));
        let path_b = Path::new(OsStr::from_bytes(&bytes_b));

        prop_assert_ne!(stable_path_hash(path_a), stable_path_hash(path_b));
    }
}

/// Append a generated relative suffix to a stable absolute folder.
fn append_suffix(folder: &Path, suffix: &Path) -> PathBuf {
    if suffix.as_os_str().is_empty() {
        folder.to_path_buf()
    } else {
        folder.join(suffix)
    }
}
