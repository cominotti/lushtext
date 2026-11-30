// SPDX-License-Identifier: GPL-3.0-or-later

//! Domain outcome types for bounded directory scans in [`super::file_tree`].

use lushtext_model::values::Bytes;

use super::file_tree::DirectoryEntry;

/// Outcome status of a [`DirectoryScan`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum DirectoryScanStatus {
    /// Completed without hitting an entry or byte cap, cancellation, or error.
    #[default]
    Complete,
    /// Stopped or shed entries due to an entry-count or byte-budget limit.
    Truncated {
        /// True when the entry-count cap omitted rows.
        by_entries: bool,
        /// True when the retained-byte budget omitted rows.
        by_bytes: bool,
    },
    /// Cooperative cancellation stopped the traversal before completion.
    Cancelled,
    /// Directory could not be read.
    Failed(String),
}

impl DirectoryScanStatus {
    /// Build a completion status when only the entry-count cap may truncate.
    #[must_use]
    pub const fn complete_or_entries(truncated: bool) -> Self {
        if truncated {
            Self::Truncated {
                by_entries: true,
                by_bytes: false,
            }
        } else {
            Self::Complete
        }
    }

    /// Build a completion status when both caps share one truncation flag.
    #[must_use]
    pub const fn complete_or_entries_and_bytes(truncated: bool) -> Self {
        if truncated {
            Self::Truncated {
                by_entries: true,
                by_bytes: true,
            }
        } else {
            Self::Complete
        }
    }
}

/// Result of a bounded directory scan.
#[derive(Debug, Default)]
pub struct DirectoryScan {
    /// Sorted entries for the directory, directories-first then alphabetical.
    pub entries: Vec<DirectoryEntry>,
    /// Visible filesystem entries examined before completion or cancellation.
    pub examined_entries: usize,
    /// Largest number of directory rows retained during bounded selection.
    pub peak_retained_entries: usize,
    /// Complete retained heap weight of the returned entry batch.
    pub retained_bytes: Bytes,
    /// Largest conservatively charged heap weight during selection.
    pub peak_retained_bytes: Bytes,
    /// Mutually exclusive completion status of this scan.
    pub status: DirectoryScanStatus,
}

impl DirectoryScan {
    /// True if the directory had more entries than the entry-count budget admitted.
    #[must_use]
    pub const fn is_truncated(&self) -> bool {
        matches!(
            self.status,
            DirectoryScanStatus::Truncated {
                by_entries: true,
                ..
            }
        )
    }

    /// True if the retained-byte budget omitted entries.
    #[must_use]
    pub const fn is_byte_truncated(&self) -> bool {
        matches!(
            self.status,
            DirectoryScanStatus::Truncated { by_bytes: true, .. }
        )
    }

    /// True if the cancellation token stopped the scan.
    #[must_use]
    pub const fn is_cancelled(&self) -> bool {
        matches!(self.status, DirectoryScanStatus::Cancelled)
    }

    /// Human-readable error when the directory could not be read.
    #[must_use]
    pub fn error(&self) -> Option<&str> {
        match &self.status {
            DirectoryScanStatus::Failed(message) => Some(message.as_str()),
            _ => None,
        }
    }
}
