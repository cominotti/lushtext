// SPDX-License-Identifier: GPL-3.0-or-later

//! Typed domain identifiers generated via [`crate::define_id!`] plus persistence ID newtypes.

use core::borrow::Borrow;
use core::fmt;

crate::define_id!(
    /// Stable monotonic per-editor-page identifier within the running app.
    pub EditorId(usize)
);

crate::define_id!(
    /// Opaque pointer-derived key identifying a `gio::ListStore` instance on the GTK thread.
    pub StoreKey(usize)
);

crate::define_id!(
    /// Opaque pointer-derived key identifying a GTK widget or GLib object instance.
    pub WidgetPtrKey(usize)
);

macro_rules! define_string_id {
    ($(#[doc = $doc:literal])* $vis:vis $name:ident) => {
        $(#[doc = $doc])*
        #[repr(transparent)]
        #[derive(
            Clone,
            Debug,
            Default,
            PartialEq,
            Eq,
            PartialOrd,
            Ord,
            Hash,
            serde::Serialize,
            serde::Deserialize,
        )]
        #[serde(transparent)]
        $vis struct $name(String);

        const _: () = assert!(::core::mem::size_of::<$name>() == ::core::mem::size_of::<String>());

        impl $name {
            /// Wrap a raw owned/borrowed identifier string.
            #[must_use]
            pub fn new(raw: impl Into<String>) -> Self {
                Self(raw.into())
            }

            /// Borrow as `&str`.
            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }

            /// Return `true` when the underlying ID string is empty.
            #[must_use]
            pub fn is_empty(&self) -> bool {
                self.0.is_empty()
            }

            /// Return the heap buffer capacity in bytes of the underlying `String`.
            #[must_use]
            pub fn capacity(&self) -> usize {
                self.0.capacity()
            }

            /// Unwrap into the underlying `String`.
            #[must_use]
            pub fn into_string(self) -> String {
                self.0
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                &self.0
            }
        }

        impl Borrow<str> for $name {
            fn borrow(&self) -> &str {
                &self.0
            }
        }

        impl From<String> for $name {
            fn from(value: String) -> Self {
                Self(value)
            }
        }

        impl From<&str> for $name {
            fn from(value: &str) -> Self {
                Self(value.to_owned())
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(&self.0, f)
            }
        }
    };
}

define_string_id!(
    /// Persistent identifier for a draft body/manifest entry (`"untitled-..."` or path digest).
    pub DraftId
);

impl DraftId {
    /// Return `true` if this draft ID identifies an untitled tab rather than a file-backed one.
    #[must_use]
    pub fn is_untitled(&self) -> bool {
        self.0.starts_with("untitled-")
    }
}

define_string_id!(
    /// Persistent identifier for a local-history snapshot record.
    pub SnapshotId
);

define_string_id!(
    /// Persistent deterministic digest identifier for a document sidecar stem.
    pub SidecarId
);

/// Stable platform identity for one concrete filesystem object.
#[derive(
    Clone, Copy, Debug, Default, Eq, Hash, PartialEq, serde::Serialize, serde::Deserialize,
)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub struct FileIdentity {
    /// Filesystem device identifier.
    pub device: u64,
    /// Inode or equivalent object identifier within the device.
    pub inode: u64,
}

/// Validation error returned when parsing a [`ContentSha256`] hex string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidContentSha256 {
    /// Observed string byte length.
    pub len: usize,
}

impl fmt::Display for InvalidContentSha256 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "invalid SHA-256 hex digest (expected 64 hex characters, got length {})",
            self.len
        )
    }
}

impl std::error::Error for InvalidContentSha256 {}

const fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Validated 256-bit SHA-256 content digest (`#[repr(transparent)]` over `[u8; 32]`).
///
/// Serializes as a 64-character lowercase hexadecimal string and validates exact
/// 64-character hex syntax on deserialization.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub struct ContentSha256([u8; 32]);

const _: () = assert!(core::mem::size_of::<ContentSha256>() == core::mem::size_of::<[u8; 32]>());

impl ContentSha256 {
    /// All-zero SHA-256 digest placeholder.
    pub const ZERO: Self = Self([0u8; 32]);

    /// Construct from a raw 32-byte SHA-256 digest.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Borrow the raw 32-byte digest.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Parse a 64-character hexadecimal SHA-256 string.
    ///
    /// # Errors
    ///
    /// Returns [`InvalidContentSha256`] when `hex` is not exactly 64 ASCII hex digits.
    pub const fn try_from_hex(hex: &str) -> Result<Self, InvalidContentSha256> {
        let raw = hex.as_bytes();
        if raw.len() != 64 {
            return Err(InvalidContentSha256 { len: raw.len() });
        }
        let mut bytes = [0u8; 32];
        let mut idx = 0;
        while idx < 32 {
            let Some(high) = hex_nibble(raw[idx * 2]) else {
                return Err(InvalidContentSha256 { len: raw.len() });
            };
            let Some(low) = hex_nibble(raw[idx * 2 + 1]) else {
                return Err(InvalidContentSha256 { len: raw.len() });
            };
            bytes[idx] = (high << 4) | low;
            idx += 1;
        }
        Ok(Self(bytes))
    }

    /// Format the digest as a 64-character lowercase hex string.
    #[must_use]
    pub fn to_hex(self) -> String {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut out = String::with_capacity(64);
        for byte in self.0 {
            out.push(char::from(HEX[usize::from(byte >> 4)]));
            out.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
        out
    }
}

impl fmt::Display for ContentSha256 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut buf = [0u8; 64];
        for (idx, byte) in self.0.iter().enumerate() {
            buf[idx * 2] = HEX[usize::from(*byte >> 4)];
            buf[idx * 2 + 1] = HEX[usize::from(*byte & 0x0f)];
        }
        // SAFETY: `buf` contains only ASCII hex bytes from `HEX`.
        let text = core::str::from_utf8(&buf).unwrap_or("");
        f.write_str(text)
    }
}

impl serde::Serialize for ContentSha256 {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_hex())
    }
}

impl<'de> serde::Deserialize<'de> for ContentSha256 {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Sha256Visitor;

        impl serde::de::Visitor<'_> for Sha256Visitor {
            type Value = ContentSha256;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a 64-character hexadecimal SHA-256 digest string")
            }

            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
                ContentSha256::try_from_hex(value).map_err(serde::de::Error::custom)
            }
        }

        deserializer.deserialize_str(Sha256Visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn string_and_pointer_ids_preserve_semantics_and_serde() {
        let untitled = DraftId::new("untitled-001");
        assert!(untitled.is_untitled());
        assert!(!DraftId::new("a1b2c3").is_untitled());
        assert_eq!(
            serde_json::to_string(&untitled).expect("serialize draft id"),
            "\"untitled-001\""
        );
        let roundtrip: DraftId = serde_json::from_str("\"abc\"").expect("deserialize draft id");
        assert_eq!(roundtrip.as_str(), "abc");

        let snap = SnapshotId::from("snap-1");
        assert_eq!(snap.as_ref(), "snap-1");

        let key = StoreKey::new(42);
        let ptr = WidgetPtrKey::new(42);
        assert_eq!(key.get(), ptr.get());
    }

    #[test]
    fn content_sha256_validates_hex_and_roundtrips_json() {
        let valid = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        let digest = ContentSha256::try_from_hex(valid).expect("valid 64-hex digest");
        assert_eq!(digest.to_hex(), valid);
        assert_eq!(digest.to_string(), valid);

        let upper = "E3B0C44298FC1C149AFBF4C8996FB92427AE41E4649B934CA495991B7852B855";
        assert_eq!(
            ContentSha256::try_from_hex(upper).expect("uppercase hex normalizes"),
            digest
        );

        assert!(ContentSha256::try_from_hex("abc").is_err());
        assert!(ContentSha256::try_from_hex(&"z".repeat(64)).is_err());

        let json = serde_json::to_string(&digest).expect("serialize sha256");
        assert_eq!(json, format!("\"{valid}\""));
        let decoded: ContentSha256 = serde_json::from_str(&json).expect("deserialize sha256");
        assert_eq!(decoded, digest);
        assert!(serde_json::from_str::<ContentSha256>("\"short\"").is_err());
    }
}
