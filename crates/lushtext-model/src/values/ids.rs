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
}
