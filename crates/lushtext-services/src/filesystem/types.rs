// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared value types returned by the filesystem boundary.
//!
//! These names describe LushText workflows rather than backend calls. Keeping
//! the data plain and GTK-free lets services and tests share the same boundary
//! without pulling widget types into the service layer.

use std::path::PathBuf;

use lushtext_model::values::UnixSecs;

/// Subsecond modification timestamp captured from a single filesystem metadata read.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
    serde::Deserialize,
    serde::Serialize,
)]
pub struct FileTimestamp {
    /// Whole seconds since the Unix epoch.
    pub secs: UnixSecs,
    /// Subsecond nanoseconds in `0..1_000_000_000`.
    pub nanos: u32,
}

impl FileTimestamp {
    /// Unix epoch timestamp (`0s, 0ns`).
    pub const ZERO: Self = Self {
        secs: UnixSecs::ZERO,
        nanos: 0,
    };

    /// Construct a timestamp from Unix seconds and subsecond nanoseconds.
    #[must_use]
    pub const fn new(secs: UnixSecs, nanos: u32) -> Self {
        Self { secs, nanos }
    }

    /// Convert a [`std::time::SystemTime`] when it is at or after the Unix epoch.
    #[must_use]
    pub fn from_system_time(time: std::time::SystemTime) -> Option<Self> {
        let duration = time.duration_since(std::time::UNIX_EPOCH).ok()?;
        Some(Self {
            secs: UnixSecs::new(duration.as_secs()),
            nanos: duration.subsec_nanos(),
        })
    }

    /// Construct from total nanoseconds since the Unix epoch when representable.
    #[must_use]
    pub const fn from_unix_nanos(nanos: u128) -> Option<Self> {
        let whole_secs = nanos / 1_000_000_000;
        if whole_secs > u64::MAX as u128 {
            return None;
        }
        #[expect(
            clippy::cast_possible_truncation,
            reason = "whole_secs is bounded above by u64::MAX"
        )]
        let secs = whole_secs as u64;
        Some(Self {
            secs: UnixSecs::new(secs),
            nanos: (nanos % 1_000_000_000) as u32,
        })
    }

    /// Total nanoseconds since the Unix epoch.
    #[must_use]
    pub const fn as_unix_nanos(self) -> u128 {
        (self.secs.get() as u128) * 1_000_000_000 + (self.nanos as u128)
    }

    /// Whole seconds since the Unix epoch.
    #[must_use]
    pub const fn secs(self) -> UnixSecs {
        self.secs
    }
}

/// Coarse filesystem kind used by callers that should not inspect raw metadata.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileKind {
    /// Regular file.
    File,
    /// Directory.
    Directory,
    /// Symlink, socket, device, or another kind the caller should treat carefully.
    Other,
}

/// Cheap existence and kind status for callers that do not need rich metadata.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PathStatus {
    /// The path did not exist when inspected.
    Missing,
    /// The path exists and is a regular file.
    File,
    /// The path exists and is a directory.
    Directory,
    /// The existing target is neither a regular file nor a directory after following symlinks.
    Other,
}

impl PathStatus {
    /// Return whether the path existed when inspected.
    #[must_use]
    pub const fn is_present(self) -> bool {
        !matches!(self, Self::Missing)
    }

    /// Return whether the path existed as a directory.
    #[must_use]
    pub const fn is_directory(self) -> bool {
        matches!(self, Self::Directory)
    }
}

impl From<FileKind> for PathStatus {
    fn from(kind: FileKind) -> Self {
        match kind {
            FileKind::File => Self::File,
            FileKind::Directory => Self::Directory,
            FileKind::Other => Self::Other,
        }
    }
}

/// Platform stat attributes captured alongside [`FileFacts`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FilePlatformStat {
    /// Last modification timestamp captured from metadata, if available.
    pub modified_at: Option<FileTimestamp>,
    /// Stable platform identity when the backend can provide one.
    pub identity: Option<FileIdentity>,
}

/// Metadata facts most LushText workflows need before reading or writing a file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileFacts {
    /// Original path requested by the caller.
    pub path: PathBuf,
    /// Canonical path when the target was canonicalized and resolved.
    pub canonical_path: Option<PathBuf>,
    /// File kind derived from metadata.
    pub kind: FileKind,
    /// File length in bytes.
    pub byte_size: u64,
    /// Platform modification timestamp and stable identity from stat.
    pub stat: FilePlatformStat,
}

impl FileFacts {
    /// Last modification timestamp captured from metadata, if available.
    #[must_use]
    pub const fn modified_at(&self) -> Option<FileTimestamp> {
        self.stat.modified_at
    }

    /// Stable platform identity when the backend provided one.
    #[must_use]
    pub const fn identity(&self) -> Option<FileIdentity> {
        self.stat.identity
    }
}

/// Stable identity for one concrete filesystem object.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct FileIdentity {
    /// Filesystem device identifier.
    pub device: u64,
    /// Inode or equivalent object identifier within the device.
    pub inode: u64,
}

/// Bytes plus metadata captured from one file read.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileSnapshot {
    /// Metadata facts captured near the read.
    pub facts: FileFacts,
    /// File bytes read from disk.
    pub bytes: Vec<u8>,
}

/// Directory entry shape exposed by tree-oriented scans.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DirectoryEntryInfo {
    /// Absolute or caller-relative child path.
    pub path: PathBuf,
    /// Display name for sorting and UI rows.
    pub file_name: String,
    /// Coarse file kind.
    pub kind: FileKind,
    /// The entry itself is a symbolic link (`kind` is its target's).
    pub is_symlink: bool,
}

/// One lexicographically selected directory page with bounded retained rows.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DirectoryPage {
    /// Entries ordered by filename and strictly after the requested cursor.
    pub entries: Vec<DirectoryEntryInfo>,
    /// Whether at least one additional matching entry followed this page.
    pub has_more: bool,
    /// Whether selection exhausted the cursor suffix and restarted at the beginning.
    pub wrapped: bool,
}

/// Reason a bounded one-pass directory pagination traversal stopped.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum DirectoryVisitStopReason {
    /// Traversal reached the directory's natural terminal entry.
    #[default]
    ReachedTerminal,
    /// Raw or filtered entry ceiling stopped traversal.
    EntryLimit,
    /// Caller's page visitor callback requested stop.
    VisitorStopped,
}

/// Bounded one-pass directory pagination evidence.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DirectoryPageVisitMetrics {
    /// Raw backend entries that reached the boundary visitor.
    pub raw_entries_visited: usize,
    /// Filtered entries delivered to page callbacks.
    pub entries_delivered: usize,
    /// Non-empty pages delivered to the caller.
    pub pages_delivered: usize,
    /// Why this bounded traversal stopped.
    pub stop_reason: DirectoryVisitStopReason,
}

impl DirectoryPageVisitMetrics {
    /// Whether traversal reached the directory's natural terminal entry.
    #[must_use]
    pub const fn reached_terminal(&self) -> bool {
        matches!(self.stop_reason, DirectoryVisitStopReason::ReachedTerminal)
    }

    /// Whether the raw or filtered entry ceiling stopped traversal.
    #[must_use]
    pub const fn stopped_by_limit(&self) -> bool {
        matches!(self.stop_reason, DirectoryVisitStopReason::EntryLimit)
    }

    /// Whether the caller stopped after a delivered page.
    #[must_use]
    pub const fn stopped_by_visitor(&self) -> bool {
        matches!(self.stop_reason, DirectoryVisitStopReason::VisitorStopped)
    }
}

/// Readability-first policy for directory scans.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DirectoryScanPolicy {
    /// Maximum entries retained by the caller.
    pub max_entries: usize,
    /// Whether hidden dotfiles should be skipped.
    pub include_hidden: bool,
}

impl DirectoryScanPolicy {
    /// Policy for an unbounded visible workspace scan.
    #[must_use]
    pub const fn visible_workspace() -> Self {
        Self {
            max_entries: usize::MAX,
            include_hidden: false,
        }
    }
}

/// Human-readable label used in temp-file names and diagnostics.
///
/// The set is **closed**: the field is private and there is no conversion from
/// a string, so every label is one of the constants below, and [`Self::KNOWN`]
/// is generated from the same single list the constants are. The leftover
/// sweep removes a temp file only when its tag is in that set.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WriteLabel(&'static str);

/// Declare every write label once: the constant and its [`WriteLabel::KNOWN`]
/// entry both come from this list.
macro_rules! write_labels {
    ($( $(#[$doc:meta])* $name:ident = $tag:literal; )*) => {
        impl WriteLabel {
            $( $(#[$doc])* pub const $name: Self = Self($tag); )*

            /// Every label production code writes with, generated from the
            /// same list as the constants.
            pub const KNOWN: [Self; [$($tag),*].len()] = [$(Self::$name),*];
        }
    };
}

write_labels! {
    /// Editor save write label.
    SAVE = "save";
    /// JSON state write label.
    JSON = "json";
    /// Draft persistence write label.
    DRAFT = "draft";
    /// Replace All write label.
    REPLACE = "replace";
    /// Replace All undo body label: the raw original bytes of one replaced
    /// file, kept apart from `REPLACE` so the journal-owned sweep and a kill
    /// point narrowed to `@replace` match only target writes.
    REPLACE_UNDO_BODY = "replace-undo-body";
    /// Recovery quarantine copy label.
    ///
    /// Quarantine writes preserve broken app-owned metadata before any caller is
    /// allowed to replace it with a repaired or default file.
    RECOVERY_QUARANTINE = "recovery-quarantine";
    /// Local-history snapshot migration copy label.
    LOCAL_HISTORY_COPY = "local-history-copy";
    /// Format-upgrade backup copy label.
    FORMAT_UPGRADE_BACKUP = "format-upgrade-backup";
    /// Format-upgrade backup manifest label.
    FORMAT_UPGRADE_MANIFEST = "format-upgrade-manifest";
    /// Format-upgrade converted-file label.
    FORMAT_UPGRADE_CONVERT = "format-upgrade-convert";
    /// Custom GtkSourceView style-scheme label.
    STYLE_SCHEME = "style-scheme";
}

impl WriteLabel {
    /// Whether `tag` is one of the [`Self::KNOWN`] labels.
    #[must_use]
    pub fn is_known(tag: &str) -> bool {
        Self::KNOWN.iter().any(|label| label.0 == tag)
    }

    /// Return the stable label string used by durable write helpers.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

/// Small result summary for mutating filesystem commands.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MutationOutcome {
    /// The requested operation changed the filesystem.
    Changed,
    /// The target was already absent and no change was needed.
    AlreadyAbsent,
}
