// SPDX-License-Identifier: GPL-3.0-or-later

//! File tree scanning: read directory contents sorted for sidebar display.
//!
//! Pure I/O service with no GTK dependencies. Returns standard Rust types
//! that the UI layer converts into GObject models.

use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::collections::HashSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use unicase::UniCase;

use crate::filesystem::{DirectoryScanPolicy, FileKind, tree as fs_tree};
use lushtext_model::values::Bytes;
use lushtext_model::workspace::workspace_visibility::WorkspaceEntryVisibility;

/// Bounded lookahead state for whether a directory contains visible entries.
#[derive(Debug, Clone, Copy, Default, Eq, PartialEq)]
pub enum DirectoryEmptiness {
    /// Emptiness was not checked (non-directories, or directories past lookahead budget).
    #[default]
    Unchecked,
    /// Directory was checked and contained no visible entries.
    Empty,
    /// Directory was checked and contained at least one visible entry.
    NonEmpty,
}

impl DirectoryEmptiness {
    /// Convert a synchronous emptiness check result into a typed hint.
    #[must_use]
    pub const fn from_checked(is_empty: bool) -> Self {
        if is_empty {
            Self::Empty
        } else {
            Self::NonEmpty
        }
    }

    /// Return `true` only when the directory was checked and found empty.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        matches!(self, Self::Empty)
    }

    /// Return `true` when emptiness was explicitly verified (empty or non-empty).
    #[must_use]
    pub const fn is_checked(self) -> bool {
        !matches!(self, Self::Unchecked)
    }
}

/// A single sidebar-visible filesystem entry returned by a directory scan.
///
/// This stays in the service layer as plain Rust data so callers in the UI,
/// benchmarks, and other services can share one documented shape without
/// depending on tuple field positions.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct DirectoryEntry {
    /// Absolute filesystem path for the file or directory.
    pub path: PathBuf,
    /// True when the path points to a directory.
    pub is_dir: bool,
    /// Empty-directory hint for sidebar affordances.
    pub emptiness: DirectoryEmptiness,
    /// The entry itself is a symbolic link (`is_dir` follows it), from the
    /// directory entry's type: the file index resolves only these
    /// (`scale-file-index` D2).
    pub is_symlink: bool,
}

impl Ord for DirectoryEntry {
    fn cmp(&self, other: &Self) -> Ordering {
        compare_directory_entries(
            (self.path.as_path(), self.is_dir),
            (other.path.as_path(), other.is_dir),
        )
    }
}

impl PartialOrd for DirectoryEntry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// The synthetic row that may end a materialized directory listing
/// (`bound-lists-by-budget-not-count` D6).
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum DirectoryPlaceholder {
    /// The retained-byte budget cut the listing: `shown` of `total` visible
    /// entries are listed, the first `shown` in sort order.
    Budget {
        /// Entries listed above the row.
        shown: usize,
        /// Visible entries the scan examined.
        total: usize,
    },
    /// Rows are still being applied in time-sliced batches.
    Loading,
}

/// Plain projection retained for one materialized GTK child store.
#[derive(Debug, Clone, Eq, PartialEq)]
pub enum DirectoryRowState {
    /// A regular file (or non-directory entry) listed by an accepted scan.
    File {
        /// Filesystem path of the entry.
        path: PathBuf,
    },
    /// A subdirectory listed by an accepted scan.
    Directory {
        /// Filesystem path of the directory.
        path: PathBuf,
        /// Bounded empty-directory hint copied from the accepted scan.
        emptiness: DirectoryEmptiness,
    },
    /// A synthetic row ending a listing.
    Placeholder(DirectoryPlaceholder),
}

impl DirectoryRowState {
    /// Convert one scanned filesystem entry into its retained row projection.
    #[must_use]
    pub fn from_entry(entry: DirectoryEntry) -> Self {
        if entry.is_dir {
            Self::Directory {
                path: entry.path,
                emptiness: entry.emptiness,
            }
        } else {
            Self::File { path: entry.path }
        }
    }

    /// Build a file row projection for `path`.
    #[must_use]
    pub const fn file(path: PathBuf) -> Self {
        Self::File { path }
    }

    /// Build a directory row projection for `path` and emptiness hint.
    #[must_use]
    pub const fn directory(path: PathBuf, emptiness: DirectoryEmptiness) -> Self {
        Self::Directory { path, emptiness }
    }

    /// The synthetic row `placeholder` ends a listing with.
    #[must_use]
    pub const fn placeholder_row(placeholder: DirectoryPlaceholder) -> Self {
        Self::Placeholder(placeholder)
    }

    /// Whether this is a synthetic row rather than a filesystem entry.
    #[must_use]
    pub const fn is_placeholder(&self) -> bool {
        matches!(self, Self::Placeholder(_))
    }

    /// Filesystem path for a real row, or `None` for a placeholder.
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        match self {
            Self::File { path } | Self::Directory { path, .. } => Some(path.as_path()),
            Self::Placeholder(_) => None,
        }
    }

    /// Consume the row and return its filesystem path when it is a real row.
    #[must_use]
    pub fn into_path(self) -> Option<PathBuf> {
        match self {
            Self::File { path } | Self::Directory { path, .. } => Some(path),
            Self::Placeholder(_) => None,
        }
    }

    /// Directory path when this row represents a directory.
    #[must_use]
    pub fn directory_path(&self) -> Option<&Path> {
        match self {
            Self::Directory { path, .. } => Some(path.as_path()),
            Self::File { .. } | Self::Placeholder(_) => None,
        }
    }

    /// Update the filesystem path of a real row after an in-place rename.
    pub fn set_path(&mut self, new_path: PathBuf) {
        match self {
            Self::File { path } | Self::Directory { path, .. } => *path = new_path,
            Self::Placeholder(_) => {}
        }
    }

    /// Synthetic placeholder kind when this is a placeholder row.
    #[must_use]
    pub const fn placeholder(&self) -> Option<DirectoryPlaceholder> {
        match self {
            Self::Placeholder(placeholder) => Some(*placeholder),
            Self::File { .. } | Self::Directory { .. } => None,
        }
    }
}

/// Compact changed-middle plan computed without reading GTK objects.
#[derive(Debug, Clone, Eq, PartialEq)]
pub enum DirectoryReconciliationPlan {
    /// Current and desired row mirrors are already identical.
    Unchanged,
    /// Replace one middle range while preserving equal prefix and suffix rows.
    Splice {
        /// First changed row in the current and desired mirrors.
        position: usize,
        /// Current rows removed from that position.
        removed: usize,
        /// Desired changed rows inserted at that position.
        replacement: Vec<DirectoryRowState>,
        /// Removed directory roots whose materialized descendant state must retire.
        removed_directory_roots: Vec<PathBuf>,
        /// Where the removed current rows reappear, unchanged and in order,
        /// inside `replacement`: `Some(k)` when `replacement[k..k + removed]`
        /// equals them (and `removed` is not zero). An applier may then keep
        /// those rows and insert `replacement[..k]` before them and
        /// `replacement[k + removed..]` after them instead of replacing them,
        /// which preserves their row widgets and expansion state when entries
        /// are added before and after an already-materialized interior subset.
        kept_at: Option<usize>,
    },
}

/// Where `kept` appears whole, in order, inside `replacement`, if it does and
/// is not empty: the offset `k` with `replacement[k..k + kept.len()] == kept`.
/// Rows are unique by path, so the first row of `kept` can match at most one
/// position. Linear in `replacement`; it runs on the scan worker.
#[must_use]
pub fn kept_run_offset(
    kept: &[DirectoryRowState],
    replacement: &[DirectoryRowState],
) -> Option<usize> {
    let first = kept.first()?;
    let offset = replacement.iter().position(|row| row == first)?;
    let end = offset.checked_add(kept.len())?;
    (replacement.get(offset..end)? == kept).then_some(offset)
}

/// Compute one prefix/middle/suffix plan from bounded plain row projections.
#[must_use]
pub fn plan_directory_reconciliation(
    current: &[DirectoryRowState],
    desired: &[DirectoryRowState],
) -> DirectoryReconciliationPlan {
    if current == desired {
        return DirectoryReconciliationPlan::Unchanged;
    }
    let prefix = current
        .iter()
        .zip(desired.iter())
        .take_while(|(left, right)| left == right)
        .count();
    let suffix = current[prefix..]
        .iter()
        .rev()
        .zip(desired[prefix..].iter().rev())
        .take_while(|(left, right)| left == right)
        .count();
    let removed = current.len().saturating_sub(prefix + suffix);
    let replacement_end = desired.len().saturating_sub(suffix);
    let desired_paths = desired
        .iter()
        .filter_map(DirectoryRowState::directory_path)
        .collect::<HashSet<_>>();
    let candidates = current[prefix..prefix.saturating_add(removed)]
        .iter()
        .filter_map(DirectoryRowState::directory_path)
        .filter(|path| !desired_paths.contains(*path))
        .map(Path::to_path_buf)
        .collect::<HashSet<_>>();
    let mut removed_directory_roots = candidates
        .iter()
        .filter(|path| {
            !path
                .ancestors()
                .skip(1)
                .any(|ancestor| candidates.contains(ancestor))
        })
        .cloned()
        .collect::<Vec<_>>();
    removed_directory_roots.sort_unstable();
    let replacement = desired[prefix..replacement_end].to_vec();
    let kept_at = kept_run_offset(&current[prefix..prefix + removed], &replacement);
    DirectoryReconciliationPlan::Splice {
        position: prefix,
        removed,
        replacement,
        removed_directory_roots,
        kept_at,
    }
}

pub use super::file_tree_types::{DirectoryScan, DirectoryScanStatus};

/// Scan a directory and return sorted entries (directories first, then alphabetical).
/// Skips hidden files (starting with `.`).
#[must_use]
pub fn scan_directory(dir_path: &Path) -> Vec<DirectoryEntry> {
    scan_directory_bounded(
        dir_path,
        usize::MAX,
        1000,
        None,
        &WorkspaceEntryVisibility::default(),
    )
    .entries
}

/// Peek into a directory to see if it contains any entry visible under `visibility`.
#[must_use]
pub fn is_dir_empty(path: &Path, visibility: &WorkspaceEntryVisibility) -> bool {
    let mut has_visible_entry = false;
    let scan = fs_tree::visit_directory_with_visibility(
        path,
        DirectoryScanPolicy {
            max_entries: 1,
            include_hidden: false,
        },
        visibility,
        |_| {
            has_visible_entry = true;
            std::ops::ControlFlow::Break(())
        },
    );
    if scan.is_err() {
        return false; // Assume not empty on error to allow user to try expanding it
    }
    !has_visible_entry
}

/// Scan a directory while bounding memory and allowing cooperative cancellation.
///
/// The result is still sorted directories-first and alphabetically, but for
/// very large folders only the best `max_entries` rows are retained in memory.
#[must_use]
pub fn scan_directory_bounded(
    dir_path: &Path,
    max_entries: usize,
    lookahead_cap: usize,
    cancel: Option<&AtomicBool>,
    visibility: &WorkspaceEntryVisibility,
) -> DirectoryScan {
    scan_directory_bounded_with_cancel(
        dir_path,
        max_entries,
        lookahead_cap,
        || cancel.is_some_and(|flag| flag.load(AtomicOrdering::Acquire)),
        visibility,
    )
}

/// Scan a directory with a workflow-owned cooperative cancellation predicate.
pub fn scan_directory_bounded_with_cancel<F>(
    dir_path: &Path,
    max_entries: usize,
    lookahead_cap: usize,
    is_cancelled: F,
    visibility: &WorkspaceEntryVisibility,
) -> DirectoryScan
where
    F: FnMut() -> bool,
{
    scan_directory_without_byte_limit(
        dir_path,
        max_entries,
        lookahead_cap,
        is_cancelled,
        visibility,
    )
}

/// Scan one directory under both row and complete retained-byte ceilings.
pub fn scan_directory_bounded_with_cancel_and_bytes<F>(
    dir_path: &Path,
    max_entries: usize,
    lookahead_cap: usize,
    max_retained_bytes: Bytes,
    mut is_cancelled: F,
    visibility: &WorkspaceEntryVisibility,
) -> DirectoryScan
where
    F: FnMut() -> bool,
{
    // Count-only scans do not need the file-index byte classifier's discovery
    // pass: top-k replacement is deterministic for a fixed row limit. Keeping
    // that common sidebar path single-pass avoids doubling directory I/O.
    if max_retained_bytes.as_bytes() == u64::MAX {
        return scan_directory_without_byte_limit(
            dir_path,
            max_entries,
            lookahead_cap,
            is_cancelled,
            visibility,
        );
    }

    // The backend does not promise enumeration order. First collect only scalar
    // evidence, then select a deterministic top-k on a second bounded pass.
    // Charging every retained row at the largest graph weight observed in the
    // first pass makes the byte-derived capacity independent of encounter order.
    let mut cancelled = false;
    let mut examined_entries = 0usize;
    let mut maximum_graph_bytes = 0u64;

    let scan = fs_tree::visit_directory_with_visibility(
        dir_path,
        DirectoryScanPolicy::visible_workspace(),
        visibility,
        |entry| {
            if is_cancelled() {
                cancelled = true;
                return std::ops::ControlFlow::Break(());
            }

            match entry.kind {
                FileKind::Directory | FileKind::File => {}
                FileKind::Other => return std::ops::ControlFlow::Continue(()),
            }
            examined_entries = examined_entries.saturating_add(1);
            maximum_graph_bytes = maximum_graph_bytes.max(directory_path_graph_bytes(&entry.path));
            std::ops::ControlFlow::Continue(())
        },
    );

    match scan {
        Ok(()) => {}
        Err(error) => {
            let message = format!("Cannot read {}: {}", dir_path.display(), error);
            tracing::warn!("{message}");
            return DirectoryScan {
                examined_entries,
                status: DirectoryScanStatus::Failed(message),
                ..DirectoryScan::default()
            };
        }
    }
    if cancelled {
        return DirectoryScan {
            examined_entries,
            status: DirectoryScanStatus::Cancelled,
            ..DirectoryScan::default()
        };
    }

    let mut selector = BoundedDirectorySelector::new(
        examined_entries,
        max_entries,
        max_retained_bytes.as_bytes(),
        maximum_graph_bytes,
    );
    let mut dirs_checked = 0usize;
    let scan = fs_tree::visit_directory_with_visibility(
        dir_path,
        DirectoryScanPolicy::visible_workspace(),
        visibility,
        |entry| {
            if is_cancelled() {
                cancelled = true;
                return std::ops::ControlFlow::Break(());
            }
            let is_dir = match entry.kind {
                FileKind::Directory => true,
                FileKind::File => false,
                FileKind::Other => return std::ops::ControlFlow::Continue(()),
            };
            let emptiness = if is_dir && dirs_checked < lookahead_cap {
                dirs_checked = dirs_checked.saturating_add(1);
                DirectoryEmptiness::from_checked(is_dir_empty(&entry.path, visibility))
            } else {
                DirectoryEmptiness::Unchecked
            };
            selector.consider(DirectoryEntry {
                is_symlink: entry.is_symlink,
                path: entry.path,
                is_dir,
                emptiness,
            });
            std::ops::ControlFlow::Continue(())
        },
    );
    if let Err(error) = scan {
        let message = format!("Cannot read {}: {}", dir_path.display(), error);
        tracing::warn!("{message}");
        return DirectoryScan {
            examined_entries,
            peak_retained_entries: selector.peak_retained_entries,
            peak_retained_bytes: Bytes::from_bytes(selector.peak_retained_bytes),
            status: DirectoryScanStatus::Failed(message),
            ..DirectoryScan::default()
        };
    }

    let selection = selector.finish();
    let status = match (cancelled, selection.truncated, selection.byte_truncated) {
        (true, _, _) => DirectoryScanStatus::Cancelled,
        (false, false, false) => DirectoryScanStatus::Complete,
        (false, by_entries, by_bytes) => DirectoryScanStatus::Truncated {
            by_entries,
            by_bytes,
        },
    };
    DirectoryScan {
        entries: selection.entries,
        examined_entries,
        peak_retained_entries: selection.peak_retained_entries,
        retained_bytes: Bytes::from_bytes(selection.retained_bytes),
        peak_retained_bytes: Bytes::from_bytes(selection.peak_retained_bytes),
        status,
    }
}

/// How a sidebar scan charges a retained row (`bound-lists-by-budget-not-count`
/// D3): the entry's graph weight once per path copy the sidebar keeps, plus a
/// fixed charge for its item, row and cache entries.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SidebarScanBudget {
    /// The directory's retained-byte budget.
    pub retained_bytes: Bytes,
    /// Path copies charged per row.
    pub path_copies: u64,
    /// Bytes charged per row beyond its path copies.
    pub row_fixed_charge: u64,
}

impl SidebarScanBudget {
    /// The charge of one row whose path has `graph_bytes` of graph weight.
    #[must_use]
    pub const fn row_charge(self, graph_bytes: Bytes) -> Bytes {
        Bytes::from_bytes(
            graph_bytes
                .as_bytes()
                .saturating_mul(self.path_copies)
                .saturating_add(self.row_fixed_charge),
        )
    }
}

/// Scan one sidebar directory against a retained-byte budget, with no entry
/// count cap (`bound-lists-by-budget-not-count` D6).
///
/// A directory that fits the budget is scanned **once**: every entry is
/// retained in that pass. Only when the running charge overflows does the scan
/// fall back to the deterministic two-pass top-k selection of
/// [`scan_directory_bounded_with_cancel_and_bytes`], and the overflowing pass
/// itself serves as its first, scalar pass (count and largest graph weight),
/// so an over-budget directory costs two passes, never three. Either way the
/// result is the first entries in sort order: all of them, or the prefix the
/// budget admits (`truncated`), with `examined_entries` the visible total.
pub fn scan_sidebar_directory<F>(
    dir_path: &Path,
    budget: SidebarScanBudget,
    lookahead_cap: usize,
    mut is_cancelled: F,
    visibility: &WorkspaceEntryVisibility,
) -> DirectoryScan
where
    F: FnMut() -> bool,
{
    let mut entries: Vec<DirectoryEntry> = Vec::new();
    let mut charged = 0u64;
    let mut overflowed = false;
    let mut cancelled = false;
    let mut examined_entries = 0usize;
    let mut maximum_graph_bytes = 0u64;
    let mut dirs_checked = 0usize;
    let mut peak_retained_bytes = 0u64;

    let scan = fs_tree::visit_directory_with_visibility(
        dir_path,
        DirectoryScanPolicy::visible_workspace(),
        visibility,
        |entry| {
            if is_cancelled() {
                cancelled = true;
                return std::ops::ControlFlow::Break(());
            }
            let is_dir = match entry.kind {
                FileKind::Directory => true,
                FileKind::File => false,
                FileKind::Other => return std::ops::ControlFlow::Continue(()),
            };
            examined_entries = examined_entries.saturating_add(1);
            let graph_bytes = directory_path_graph_bytes(&entry.path);
            maximum_graph_bytes = maximum_graph_bytes.max(graph_bytes);
            if overflowed {
                return std::ops::ControlFlow::Continue(());
            }
            let next = charged
                .saturating_add(budget.row_charge(Bytes::from_bytes(graph_bytes)).as_bytes());
            if next > budget.retained_bytes.as_bytes() {
                // Switch to the scalar first pass of the two-pass selection.
                overflowed = true;
                entries = Vec::new();
                return std::ops::ControlFlow::Continue(());
            }
            charged = next;
            peak_retained_bytes = peak_retained_bytes.max(charged);
            let emptiness = if is_dir && dirs_checked < lookahead_cap {
                dirs_checked = dirs_checked.saturating_add(1);
                DirectoryEmptiness::from_checked(is_dir_empty(&entry.path, visibility))
            } else {
                DirectoryEmptiness::Unchecked
            };
            entries.push(DirectoryEntry {
                is_symlink: entry.is_symlink,
                path: entry.path,
                is_dir,
                emptiness,
            });
            std::ops::ControlFlow::Continue(())
        },
    );
    if let Err(error) = scan {
        let message = format!("Cannot read {}: {}", dir_path.display(), error);
        tracing::warn!("{message}");
        return DirectoryScan {
            examined_entries,
            status: DirectoryScanStatus::Failed(message),
            ..DirectoryScan::default()
        };
    }
    if cancelled {
        return DirectoryScan {
            examined_entries,
            status: DirectoryScanStatus::Cancelled,
            ..DirectoryScan::default()
        };
    }
    if !overflowed {
        entries.sort_unstable();
        let retained = entries.len();
        return DirectoryScan {
            entries,
            examined_entries,
            peak_retained_entries: retained,
            retained_bytes: Bytes::from_bytes(charged),
            peak_retained_bytes: Bytes::from_bytes(peak_retained_bytes),
            status: DirectoryScanStatus::Complete,
        };
    }

    // Second pass: the deterministic top-k, every row charged at the largest
    // row charge the first pass saw, so the result does not depend on the
    // order the backend enumerates entries in.
    let mut selector = BoundedDirectorySelector::with_row_charge(
        examined_entries,
        usize::MAX,
        budget.retained_bytes.as_bytes(),
        maximum_graph_bytes,
        budget
            .row_charge(Bytes::from_bytes(maximum_graph_bytes))
            .as_bytes()
            .max(1),
    );
    let mut dirs_checked = 0usize;
    let scan = fs_tree::visit_directory_with_visibility(
        dir_path,
        DirectoryScanPolicy::visible_workspace(),
        visibility,
        |entry| {
            if is_cancelled() {
                cancelled = true;
                return std::ops::ControlFlow::Break(());
            }
            let is_dir = match entry.kind {
                FileKind::Directory => true,
                FileKind::File => false,
                FileKind::Other => return std::ops::ControlFlow::Continue(()),
            };
            let emptiness = if is_dir && dirs_checked < lookahead_cap {
                dirs_checked = dirs_checked.saturating_add(1);
                DirectoryEmptiness::from_checked(is_dir_empty(&entry.path, visibility))
            } else {
                DirectoryEmptiness::Unchecked
            };
            selector.consider(DirectoryEntry {
                is_symlink: entry.is_symlink,
                path: entry.path,
                is_dir,
                emptiness,
            });
            std::ops::ControlFlow::Continue(())
        },
    );
    if let Err(error) = scan {
        let message = format!("Cannot read {}: {}", dir_path.display(), error);
        tracing::warn!("{message}");
        return DirectoryScan {
            examined_entries,
            status: DirectoryScanStatus::Failed(message),
            ..DirectoryScan::default()
        };
    }
    if cancelled {
        return DirectoryScan {
            examined_entries,
            status: DirectoryScanStatus::Cancelled,
            ..DirectoryScan::default()
        };
    }
    let selection = selector.finish();
    let truncated = selection.entries.len() < examined_entries;
    DirectoryScan {
        entries: selection.entries,
        examined_entries,
        peak_retained_entries: selection.peak_retained_entries,
        retained_bytes: Bytes::from_bytes(selection.retained_bytes),
        peak_retained_bytes: Bytes::from_bytes(selection.peak_retained_bytes),
        status: DirectoryScanStatus::complete_or_entries_and_bytes(truncated),
    }
}

fn scan_directory_without_byte_limit<F>(
    dir_path: &Path,
    max_entries: usize,
    lookahead_cap: usize,
    mut is_cancelled: F,
    visibility: &WorkspaceEntryVisibility,
) -> DirectoryScan
where
    F: FnMut() -> bool,
{
    let mut heap = BinaryHeap::with_capacity(max_entries.min(256));
    let mut retained_graph_bytes = 0u64;
    let mut retained_shell_bytes = retained_heap_shell_bytes(&heap);
    let mut truncated = false;
    let mut dirs_checked = 0usize;
    let mut cancelled = false;
    let mut examined_entries = 0usize;
    let mut peak_retained_entries = 0usize;
    let mut peak_retained_bytes = retained_shell_bytes;

    let scan = fs_tree::visit_directory_with_visibility(
        dir_path,
        DirectoryScanPolicy::visible_workspace(),
        visibility,
        |entry| {
            if is_cancelled() {
                cancelled = true;
                return std::ops::ControlFlow::Break(());
            }

            let is_dir = match entry.kind {
                FileKind::Directory => true,
                FileKind::File => false,
                FileKind::Other => return std::ops::ControlFlow::Continue(()),
            };
            examined_entries = examined_entries.saturating_add(1);

            let emptiness = if is_dir && dirs_checked < lookahead_cap {
                dirs_checked = dirs_checked.saturating_add(1);
                DirectoryEmptiness::from_checked(is_dir_empty(&entry.path, visibility))
            } else {
                DirectoryEmptiness::Unchecked
            };
            let candidate = DirectoryEntry {
                is_symlink: entry.is_symlink,
                path: entry.path,
                is_dir,
                emptiness,
            };

            if heap.len() == max_entries {
                truncated = true;
                if heap.peek().is_none_or(|worst| candidate >= *worst) {
                    return std::ops::ControlFlow::Continue(());
                }
                let removed = heap.pop().expect("nonzero full scan heap");
                retained_graph_bytes =
                    retained_graph_bytes.saturating_sub(directory_entry_graph_bytes(&removed));
            }

            retained_graph_bytes =
                retained_graph_bytes.saturating_add(directory_entry_graph_bytes(&candidate));
            heap.push(candidate);
            retained_shell_bytes = retained_heap_shell_bytes(&heap);
            peak_retained_entries = peak_retained_entries.max(heap.len());
            peak_retained_bytes =
                peak_retained_bytes.max(retained_shell_bytes.saturating_add(retained_graph_bytes));
            std::ops::ControlFlow::Continue(())
        },
    );

    if let Err(error) = scan {
        let message = format!("Cannot read {}: {}", dir_path.display(), error);
        tracing::warn!("{message}");
        return DirectoryScan {
            examined_entries,
            peak_retained_entries,
            peak_retained_bytes: Bytes::from_bytes(peak_retained_bytes),
            status: DirectoryScanStatus::Failed(message),
            ..DirectoryScan::default()
        };
    }

    let retained_bytes = retained_shell_bytes.saturating_add(retained_graph_bytes);
    let status = if cancelled {
        DirectoryScanStatus::Cancelled
    } else {
        DirectoryScanStatus::complete_or_entries(truncated)
    };
    DirectoryScan {
        entries: drain_sorted_entries(heap),
        examined_entries,
        peak_retained_entries,
        retained_bytes: Bytes::from_bytes(retained_bytes),
        peak_retained_bytes: Bytes::from_bytes(peak_retained_bytes.max(retained_bytes)),
        status,
    }
}

struct BoundedDirectorySelector {
    heap: BinaryHeap<DirectoryEntry>,
    retained_shell_bytes: u64,
    retained_graph_bytes: u64,
    maximum_graph_bytes: u64,
    truncated: bool,
    byte_truncated: bool,
    peak_retained_entries: usize,
    peak_retained_bytes: u64,
}

struct BoundedDirectorySelection {
    entries: Vec<DirectoryEntry>,
    retained_bytes: u64,
    peak_retained_entries: usize,
    peak_retained_bytes: u64,
    truncated: bool,
    byte_truncated: bool,
}

impl BoundedDirectorySelector {
    fn new(
        eligible_entries: usize,
        max_entries: usize,
        max_retained_bytes: u64,
        maximum_graph_bytes: u64,
    ) -> Self {
        let row_charge = retained_u64(std::mem::size_of::<DirectoryEntry>())
            .saturating_add(maximum_graph_bytes)
            .max(1);
        Self::with_row_charge(
            eligible_entries,
            max_entries,
            max_retained_bytes,
            maximum_graph_bytes,
            row_charge,
        )
    }

    /// A selector charging every retained row `row_charge` bytes.
    fn with_row_charge(
        eligible_entries: usize,
        max_entries: usize,
        max_retained_bytes: u64,
        maximum_graph_bytes: u64,
        row_charge: u64,
    ) -> Self {
        let byte_capacity = usize::try_from(max_retained_bytes / row_charge).unwrap_or(usize::MAX);
        let desired_capacity = eligible_entries.min(max_entries);
        let capacity = desired_capacity.min(byte_capacity);
        let heap = BinaryHeap::from(Vec::with_capacity(capacity));
        let retained_shell_bytes = retained_heap_shell_bytes(&heap);
        Self {
            heap,
            retained_shell_bytes,
            retained_graph_bytes: 0,
            maximum_graph_bytes,
            truncated: eligible_entries > max_entries,
            byte_truncated: capacity < desired_capacity,
            peak_retained_entries: 0,
            peak_retained_bytes: retained_shell_bytes,
        }
    }

    fn consider(&mut self, entry: DirectoryEntry) {
        let graph_bytes = directory_entry_graph_bytes(&entry);
        if graph_bytes > self.maximum_graph_bytes {
            self.byte_truncated = true;
            return;
        }
        if self.heap.capacity() == 0 {
            self.byte_truncated = true;
            return;
        }
        if self.heap.len() == self.heap.capacity() {
            if self.heap.peek().is_some_and(|worst| entry < *worst) {
                let removed = self.heap.pop().expect("full selector has a worst row");
                self.retained_graph_bytes = self
                    .retained_graph_bytes
                    .saturating_sub(directory_entry_graph_bytes(&removed));
            } else {
                self.truncated = true;
                return;
            }
            self.truncated = true;
        }
        self.retained_graph_bytes = self.retained_graph_bytes.saturating_add(graph_bytes);
        self.heap.push(entry);
        self.peak_retained_entries = self.peak_retained_entries.max(self.heap.len());
        self.peak_retained_bytes = self.peak_retained_bytes.max(
            self.retained_shell_bytes
                .saturating_add(self.retained_graph_bytes),
        );
    }

    fn finish(self) -> BoundedDirectorySelection {
        let entries = drain_sorted_entries(self.heap);
        let retained_bytes = self
            .retained_shell_bytes
            .saturating_add(self.retained_graph_bytes);
        BoundedDirectorySelection {
            entries,
            retained_bytes,
            peak_retained_entries: self.peak_retained_entries,
            peak_retained_bytes: self.peak_retained_bytes.max(retained_bytes),
            truncated: self.truncated,
            byte_truncated: self.byte_truncated,
        }
    }
}

fn retained_u64(bytes: usize) -> u64 {
    u64::try_from(bytes).unwrap_or(u64::MAX)
}

fn retained_heap_shell_bytes(heap: &BinaryHeap<DirectoryEntry>) -> u64 {
    retained_u64(
        heap.capacity()
            .saturating_mul(std::mem::size_of::<DirectoryEntry>()),
    )
}

fn directory_entry_graph_bytes(entry: &DirectoryEntry) -> u64 {
    directory_path_graph_bytes(&entry.path)
}

fn directory_path_graph_bytes(path: &PathBuf) -> u64 {
    retained_u64(
        path.capacity()
            .saturating_add(std::mem::size_of::<usize>().saturating_mul(2)),
    )
}

fn drain_sorted_entries(heap: BinaryHeap<DirectoryEntry>) -> Vec<DirectoryEntry> {
    heap.into_sorted_vec()
}

/// Sort order: directories before files, then case-insensitive alphabetical.
/// Uses `UniCase` for Unicode-aware comparison without allocation.
///
/// Public because the bounded scan keeps the *first* `max_entries` entries in
/// exactly this order, so a caller deciding whether a missing entry could lie
/// past the cap (the sidebar's path reveal) must compare in the same order.
#[must_use]
pub fn compare_directory_entries(
    (path_a, is_dir_a): (&Path, bool),
    (path_b, is_dir_b): (&Path, bool),
) -> Ordering {
    is_dir_b.cmp(&is_dir_a).then_with(|| {
        let a = path_a.file_name().map_or_default(OsStr::to_string_lossy);
        let b = path_b.file_name().map_or_default(OsStr::to_string_lossy);
        UniCase::new(a)
            .cmp(&UniCase::new(b))
            .then_with(|| path_a.cmp(path_b))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filesystem::fixture;

    fn visibility() -> WorkspaceEntryVisibility {
        WorkspaceEntryVisibility::default()
    }
    use tempfile::TempDir;

    /// Helper: extract file names from scan results.
    fn names(entries: &[DirectoryEntry]) -> Vec<String> {
        entries
            .iter()
            .map(|entry| {
                entry
                    .path
                    .file_name()
                    .expect("expected operation to succeed")
                    .to_string_lossy()
                    .into_owned()
            })
            .collect()
    }

    fn row(name: impl Into<String>) -> DirectoryRowState {
        DirectoryRowState::file(PathBuf::from(name.into()))
    }

    fn directory_row(name: impl Into<String>) -> DirectoryRowState {
        DirectoryRowState::directory(PathBuf::from(name.into()), DirectoryEmptiness::Unchecked)
    }

    fn apply_plan(
        mut current: Vec<DirectoryRowState>,
        plan: DirectoryReconciliationPlan,
    ) -> Vec<DirectoryRowState> {
        if let DirectoryReconciliationPlan::Splice {
            position,
            removed,
            replacement,
            ..
        } = plan
        {
            current.splice(position..position + removed, replacement);
        }
        current
    }

    fn sidebar_budget(retained_bytes: u64) -> SidebarScanBudget {
        SidebarScanBudget {
            retained_bytes: Bytes::from_bytes(retained_bytes),
            path_copies: 8,
            row_fixed_charge: 1_024,
        }
    }

    /// A directory that fits its budget is scanned in one pass and listed in
    /// full, in sort order, with its visible total.
    #[test]
    fn a_sidebar_directory_within_its_budget_is_listed_in_full() {
        let dir = TempDir::new().expect("tempdir");
        for index in (0..300).rev() {
            fixture::write_text(&dir.path().join(format!("f{index:03}")), "");
        }
        fixture::create_dir_all(&dir.path().join("zdir"));
        let scan = scan_sidebar_directory(
            dir.path(),
            sidebar_budget(u64::MAX),
            8,
            || false,
            &visibility(),
        );
        assert!(!scan.is_truncated() && !scan.is_byte_truncated());
        assert_eq!(scan.examined_entries, 301);
        assert_eq!(scan.entries.len(), 301);
        let full = scan_directory(dir.path());
        assert_eq!(names(&scan.entries), names(&full));
        assert_eq!(names(&scan.entries)[0], "zdir", "directories first");
    }

    /// Past its budget the scan keeps a deterministic prefix of the sorted
    /// listing, the same on every run, and reports the visible total.
    #[test]
    fn a_sidebar_directory_past_its_budget_keeps_a_sorted_prefix() {
        let dir = TempDir::new().expect("tempdir");
        for index in 0..500 {
            fixture::write_text(&dir.path().join(format!("f{index:03}")), "");
        }
        let full = names(&scan_directory(dir.path()));
        let budget = sidebar_budget(64 * 1024);
        let first = scan_sidebar_directory(dir.path(), budget, 8, || false, &visibility());
        let second = scan_sidebar_directory(dir.path(), budget, 8, || false, &visibility());
        assert!(first.is_truncated() && first.is_byte_truncated());
        assert_eq!(first.examined_entries, 500);
        let kept = names(&first.entries);
        assert!(!kept.is_empty() && kept.len() < 500);
        assert_eq!(kept, full[..kept.len()].to_vec(), "a prefix in sort order");
        assert_eq!(kept, names(&second.entries), "deterministic");
        let charge = budget.row_charge(Bytes::from_bytes(directory_path_graph_bytes(
            &first.entries[0].path,
        )));
        assert!(kept.len() as u64 * charge.as_bytes() <= budget.retained_bytes.as_bytes());
    }

    #[test]
    fn a_cancelled_sidebar_scan_reports_cancellation() {
        let dir = TempDir::new().expect("tempdir");
        fixture::write_text(&dir.path().join("a"), "");
        let scan = scan_sidebar_directory(
            dir.path(),
            sidebar_budget(u64::MAX),
            8,
            || true,
            &visibility(),
        );
        assert!(scan.is_cancelled());
        assert!(scan.entries.is_empty());
    }

    #[test]
    fn test_empty_directory() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let entries = scan_directory(dir.path());
        assert!(entries.is_empty());
    }

    #[test]
    fn test_hidden_files_skipped() {
        let dir = TempDir::new().expect("expected operation to succeed");
        fixture::write_text(&dir.path().join(".hidden"), "");
        fixture::write_text(&dir.path().join(".gitignore"), "");
        fixture::write_text(&dir.path().join("visible.txt"), "");

        let entries = scan_directory(dir.path());
        assert_eq!(entries.len(), 1);
        assert_eq!(names(&entries), vec!["visible.txt"]);
    }

    #[test]
    fn test_hidden_directories_skipped() {
        let dir = TempDir::new().expect("expected operation to succeed");
        fixture::create_dir(&dir.path().join(".git"));
        fixture::create_dir(&dir.path().join("src"));

        let entries = scan_directory(dir.path());
        assert_eq!(entries.len(), 1);
        assert_eq!(names(&entries), vec!["src"]);
    }

    #[test]
    fn test_files_marked_not_dir() {
        let dir = TempDir::new().expect("expected operation to succeed");
        fixture::write_text(&dir.path().join("file.txt"), "hello");

        let entries = scan_directory(dir.path());
        assert_eq!(entries.len(), 1);
        assert!(!entries[0].is_dir);
    }

    #[test]
    fn test_directories_marked_as_dir() {
        let dir = TempDir::new().expect("expected operation to succeed");
        fixture::create_dir(&dir.path().join("subdir"));

        let entries = scan_directory(dir.path());
        assert_eq!(entries.len(), 1);
        assert!(entries[0].is_dir);
    }

    #[test]
    fn test_directories_sorted_before_files() {
        let dir = TempDir::new().expect("expected operation to succeed");
        // File sorts alphabetically before directory, but dirs should come first
        fixture::write_text(&dir.path().join("aaa.txt"), "");
        fixture::create_dir(&dir.path().join("zzz_dir"));

        let entries = scan_directory(dir.path());
        assert_eq!(entries.len(), 2);
        assert!(entries[0].is_dir, "first entry should be directory");
        assert!(!entries[1].is_dir, "second entry should be file");
    }

    #[test]
    fn test_alphabetical_case_insensitive_sort() {
        let dir = TempDir::new().expect("expected operation to succeed");
        fixture::write_text(&dir.path().join("Banana.txt"), "");
        fixture::write_text(&dir.path().join("apple.txt"), "");
        fixture::write_text(&dir.path().join("Cherry.txt"), "");

        let entries = scan_directory(dir.path());
        assert_eq!(
            names(&entries),
            vec!["apple.txt", "Banana.txt", "Cherry.txt"]
        );
    }

    #[test]
    fn test_nonexistent_directory_returns_empty() {
        let entries = scan_directory(Path::new("/nonexistent/path/that/does/not/exist"));
        assert!(entries.is_empty());
    }

    #[test]
    fn test_mixed_entries_sorted_correctly() {
        let dir = TempDir::new().expect("expected operation to succeed");
        fixture::write_text(&dir.path().join("readme.md"), "");
        fixture::create_dir(&dir.path().join("src"));
        fixture::write_text(&dir.path().join("Cargo.toml"), "");
        fixture::create_dir(&dir.path().join("docs"));

        let entries = scan_directory(dir.path());
        assert_eq!(
            names(&entries),
            vec!["docs", "src", "Cargo.toml", "readme.md"]
        );
    }

    #[test]
    fn test_all_hidden_entries_produces_empty() {
        let dir = TempDir::new().expect("expected operation to succeed");
        fixture::write_text(&dir.path().join(".gitignore"), "");
        fixture::create_dir(&dir.path().join(".git"));
        fixture::write_text(&dir.path().join(".env"), "");

        let entries = scan_directory(dir.path());
        assert!(entries.is_empty());
    }

    #[test]
    fn test_is_dir_empty_ignores_hidden_entries_and_detects_visible_entries() {
        let dir = TempDir::new().expect("expected operation to succeed");

        assert!(is_dir_empty(dir.path(), &visibility()));
        fixture::write_text(&dir.path().join(".hidden"), "");
        assert!(
            is_dir_empty(dir.path(), &visibility()),
            "hidden files should not count"
        );
        fixture::write_text(&dir.path().join("visible.txt"), "");
        assert!(
            !is_dir_empty(dir.path(), &visibility()),
            "visible files should count"
        );
        assert!(!is_dir_empty(&dir.path().join("missing"), &visibility()));
    }

    #[test]
    fn test_paths_are_absolute() {
        let dir = TempDir::new().expect("expected operation to succeed");
        fixture::write_text(&dir.path().join("file.txt"), "");

        let entries = scan_directory(dir.path());
        assert!(entries[0].path.is_absolute());
    }

    #[cfg(unix)]
    #[test]
    fn test_broken_symlinks_skipped() {
        let dir = TempDir::new().expect("expected operation to succeed");
        fixture::write_text(&dir.path().join("real.txt"), "");
        fixture::symlink(Path::new("/nonexistent/target"), &dir.path().join("broken"));

        let entries = scan_directory(dir.path());
        let result_names = names(&entries);
        assert_eq!(result_names, vec!["real.txt"]);
    }

    #[cfg(unix)]
    #[test]
    fn test_valid_symlinks_included() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let real = dir.path().join("real.txt");
        fixture::write_text(&real, "content");
        fixture::symlink(&real, &dir.path().join("link.txt"));

        let entries = scan_directory(dir.path());
        assert_eq!(entries.len(), 2);
        let result_names = names(&entries);
        assert!(result_names.contains(&"real.txt".to_string()));
        assert!(result_names.contains(&"link.txt".to_string()));
    }

    #[test]
    fn test_bounded_scan_keeps_sorted_top_entries_and_marks_truncated() {
        let dir = TempDir::new().expect("expected operation to succeed");
        for name in ["zeta.txt", "alpha.txt", "docs", "src", "notes.md"] {
            let path = dir.path().join(name);
            if name.contains('.') {
                fixture::write_text(&path, "");
            } else {
                fixture::create_dir(&path);
            }
        }

        let scan = scan_directory_bounded(dir.path(), 3, 1000, None, &visibility());
        assert!(scan.is_truncated());
        assert!(!scan.is_cancelled());
        assert_eq!(names(&scan.entries), vec!["docs", "src", "alpha.txt"]);
    }

    #[test]
    fn test_bounded_scan_checks_only_directory_lookahead_cap() {
        let dir = TempDir::new().expect("expected operation to succeed");
        fixture::create_dir(&dir.path().join("alpha"));
        fixture::create_dir(&dir.path().join("beta"));
        fixture::write_text(&dir.path().join("file.txt"), "");

        let scan = scan_directory_bounded(dir.path(), 10, 1, None, &visibility());
        let checked_dirs = scan
            .entries
            .iter()
            .filter(|entry| entry.is_dir && entry.emptiness.is_checked())
            .count();

        assert_eq!(checked_dirs, 1);
        assert!(
            scan.entries
                .iter()
                .filter(|entry| !entry.is_dir)
                .all(|entry| !entry.emptiness.is_checked()),
            "file entries should never consume directory lookahead"
        );
    }

    #[test]
    fn test_bounded_scan_honors_cancel_token() {
        let dir = TempDir::new().expect("expected operation to succeed");
        fixture::write_text(&dir.path().join("visible.txt"), "");
        let cancel = AtomicBool::new(true);

        let scan = scan_directory_bounded(dir.path(), 10, 1000, Some(&cancel), &visibility());
        assert!(scan.is_cancelled());
        assert!(scan.entries.is_empty());
    }

    #[test]
    fn test_bounded_scan_reports_read_errors() {
        let dir = TempDir::new().expect("expected operation to succeed");
        let missing = dir.path().join("missing");

        let scan = scan_directory_bounded(&missing, 10, 1000, None, &visibility());

        assert!(scan.entries.is_empty());
        assert!(!scan.is_cancelled());
        assert!(
            scan.error()
                .is_some_and(|message| message.contains(missing.to_string_lossy().as_ref())),
            "scan error should identify the unreadable folder"
        );
    }

    #[test]
    fn byte_bounded_scan_accepts_its_exact_peak_and_rejects_one_byte_less() {
        let dir = TempDir::new().expect("byte-bounded directory scan tempdir");
        fixture::write_text(&dir.path().join("unicode-界-🙂.rs"), "");

        let baseline = scan_directory_bounded_with_cancel_and_bytes(
            dir.path(),
            1,
            0,
            Bytes::from_bytes(u64::MAX),
            || false,
            &visibility(),
        );
        assert_eq!(baseline.entries.len(), 1);
        let exact_limit = baseline.peak_retained_bytes;

        let exact = scan_directory_bounded_with_cancel_and_bytes(
            dir.path(),
            1,
            0,
            exact_limit,
            || false,
            &visibility(),
        );
        assert_eq!(names(&exact.entries), vec!["unicode-界-🙂.rs"]);
        assert!(!exact.is_byte_truncated());
        assert!(exact.peak_retained_bytes <= exact_limit);
        assert!(exact.retained_bytes <= exact_limit);

        let one_under = scan_directory_bounded_with_cancel_and_bytes(
            dir.path(),
            1,
            0,
            exact_limit.saturating_sub(Bytes::from_bytes(1)),
            || false,
            &visibility(),
        );
        assert!(one_under.is_byte_truncated());
        assert!(one_under.entries.is_empty());
        assert!(one_under.peak_retained_bytes < exact_limit);
    }

    #[test]
    fn byte_bounded_selector_is_identical_for_reversed_encounter_order() {
        let entries = ["d.txt", "b.txt", "a.txt", "c.txt"]
            .into_iter()
            .map(|name| DirectoryEntry {
                path: PathBuf::from(name),
                is_dir: false,
                emptiness: DirectoryEmptiness::Unchecked,
                is_symlink: false,
            })
            .collect::<Vec<_>>();
        let maximum_graph = entries
            .iter()
            .map(directory_entry_graph_bytes)
            .max()
            .expect("fixture entries");
        let two_row_limit =
            retained_u64(2usize.saturating_mul(std::mem::size_of::<DirectoryEntry>()))
                .saturating_add(maximum_graph.saturating_mul(2));
        let select = |input: Vec<DirectoryEntry>, limit| {
            let mut selector =
                BoundedDirectorySelector::new(input.len(), input.len(), limit, maximum_graph);
            for entry in input {
                selector.consider(entry);
            }
            selector.finish()
        };

        let exact_forward = select(entries.clone(), two_row_limit);
        let exact_reverse = select(entries.iter().rev().cloned().collect(), two_row_limit);
        assert_eq!(names(&exact_forward.entries), vec!["a.txt", "b.txt"]);
        assert_eq!(exact_forward.entries, exact_reverse.entries);
        assert_eq!(exact_forward.byte_truncated, exact_reverse.byte_truncated);

        let one_under_forward = select(entries.clone(), two_row_limit - 1);
        let one_under_reverse = select(entries.iter().rev().cloned().collect(), two_row_limit - 1);
        assert_eq!(names(&one_under_forward.entries), vec!["a.txt"]);
        assert_eq!(one_under_forward.entries, one_under_reverse.entries);
        assert!(one_under_forward.byte_truncated);
        assert_eq!(
            one_under_forward.byte_truncated,
            one_under_reverse.byte_truncated
        );
    }

    #[test]
    fn reconciliation_plan_compacts_a_ten_thousand_row_prefix_change() {
        let current = (0..10_000)
            .map(|index| row(format!("row-{index:05}")))
            .collect::<Vec<_>>();
        let mut desired = Vec::with_capacity(current.len() + 1);
        desired.push(row("prefix-new"));
        desired.extend(current.iter().cloned());

        let plan = plan_directory_reconciliation(&current, &desired);

        assert_eq!(
            plan,
            DirectoryReconciliationPlan::Splice {
                position: 0,
                removed: 0,
                replacement: vec![row("prefix-new")],
                removed_directory_roots: Vec::new(),
                kept_at: None,
            }
        );
        assert_eq!(apply_plan(current, plan), desired);
    }

    #[test]
    fn reconciliation_plan_compacts_a_ten_thousand_row_middle_change() {
        let current = (0..10_000)
            .map(|index| row(format!("row-{index:05}")))
            .collect::<Vec<_>>();
        let mut desired = current.clone();
        desired.splice(
            2_500..7_500,
            (0..5_000).map(|index| row(format!("changed-{index:05}"))),
        );

        let plan = plan_directory_reconciliation(&current, &desired);

        let DirectoryReconciliationPlan::Splice {
            position,
            removed,
            replacement,
            removed_directory_roots,
            kept_at,
        } = &plan
        else {
            panic!("middle change should produce a splice");
        };
        assert_eq!(*position, 2_500);
        assert_eq!(*removed, 5_000);
        assert_eq!(replacement.len(), 5_000);
        assert!(removed_directory_roots.is_empty());
        assert_eq!(*kept_at, None);
        assert_eq!(apply_plan(current, plan), desired);
    }

    fn apply_plan_keeping(
        mut rows: Vec<DirectoryRowState>,
        plan: DirectoryReconciliationPlan,
    ) -> Vec<DirectoryRowState> {
        if let DirectoryReconciliationPlan::Splice {
            position,
            removed,
            replacement,
            kept_at: Some(kept),
            ..
        } = plan
        {
            let after = replacement[kept + removed..].to_vec();
            rows.splice(position + removed..position + removed, after);
            rows.splice(position..position, replacement[..kept].to_vec());
            return rows;
        }
        apply_plan(rows, plan)
    }

    #[test]
    fn reconciliation_plan_keeps_contiguous_interior_rows_across_refill() {
        let desired = (0..256)
            .map(|index| row(format!("row-{index:05}")))
            .collect::<Vec<_>>();
        let current = desired[128..192].to_vec();

        let plan = plan_directory_reconciliation(&current, &desired);

        let DirectoryReconciliationPlan::Splice {
            position,
            removed,
            kept_at,
            ..
        } = &plan
        else {
            panic!("a refill should produce a splice");
        };
        assert_eq!((*position, *removed, *kept_at), (0, 64, Some(128)));
        assert_eq!(apply_plan(current.clone(), plan.clone()), desired);
        assert_eq!(apply_plan_keeping(current, plan), desired);
    }

    #[test]
    fn reconciliation_plan_keeps_interior_run_with_unchanged_prefix_and_suffix() {
        let desired = (0..12)
            .map(|index| row(format!("row-{index:02}")))
            .collect::<Vec<_>>();
        // Keep shared prefix `row-00..02`, shared suffix `row-10..12`, and
        // interior subset `row-04..07` while `row-02..04` and `row-07..10` arrive.
        let mut current = desired[0..2].to_vec();
        current.extend_from_slice(&desired[4..7]);
        current.extend_from_slice(&desired[10..12]);

        let plan = plan_directory_reconciliation(&current, &desired);

        let DirectoryReconciliationPlan::Splice {
            position,
            removed,
            kept_at,
            ..
        } = &plan
        else {
            panic!("middle refill should produce a splice");
        };
        assert_eq!((*position, *removed, *kept_at), (2, 3, Some(2)));
        assert_eq!(apply_plan(current.clone(), plan.clone()), desired);
        assert_eq!(apply_plan_keeping(current, plan), desired);
    }

    #[test]
    fn reconciliation_plan_keeps_nothing_when_the_removed_rows_changed() {
        let current = vec![row("b"), row("c")];
        let desired = vec![row("a"), row("b"), row("x"), row("d")];
        let plan = plan_directory_reconciliation(&current, &desired);
        let DirectoryReconciliationPlan::Splice { kept_at, .. } = &plan else {
            panic!("a change should produce a splice");
        };
        assert_eq!(*kept_at, None);
        assert_eq!(apply_plan_keeping(current, plan), desired);
    }

    #[test]
    fn kept_run_offset_finds_only_a_whole_ordered_run() {
        let rows = |names: &[&str]| names.iter().map(|name| row(*name)).collect::<Vec<_>>();
        let replacement = rows(&["a", "b", "c", "d"]);
        assert_eq!(kept_run_offset(&rows(&["a", "b"]), &replacement), Some(0));
        assert_eq!(kept_run_offset(&rows(&["b", "c"]), &replacement), Some(1));
        assert_eq!(kept_run_offset(&rows(&["c", "d"]), &replacement), Some(2));
        assert_eq!(
            kept_run_offset(&rows(&["a", "b", "c", "d"]), &replacement),
            Some(0)
        );
        assert_eq!(kept_run_offset(&rows(&["b", "d"]), &replacement), None);
        assert_eq!(kept_run_offset(&rows(&["d", "e"]), &replacement), None);
        assert_eq!(kept_run_offset(&rows(&["e"]), &replacement), None);
        assert_eq!(
            kept_run_offset(&rows(&["a", "b", "c", "d", "e"]), &replacement),
            None
        );
        assert_eq!(kept_run_offset(&[], &replacement), None);
        assert_eq!(kept_run_offset(&rows(&["a"]), &[]), None);
    }

    proptest::proptest! {
        /// Applying a plan by keeping `kept_at`'s rows yields the desired rows,
        /// as replacing them does, for any current listing that is a run of
        /// the desired one or an arbitrary other listing, with no duplicate paths.
        #[test]
        fn keeping_the_kept_run_reaches_the_desired_rows(
            total in 0usize..64,
            start in 0usize..64,
            len in 0usize..64,
            noise in proptest::collection::vec(0usize..96, 0..8),
        ) {
            let desired = (0..total)
                .map(|index| row(format!("row-{index:03}")))
                .collect::<Vec<_>>();
            let start = start.min(total);
            let end = start.saturating_add(len).min(total);
            let mut current = desired[start..end].to_vec();
            for (step, index) in noise.into_iter().enumerate() {
                let at = index.min(current.len());
                current.insert(at, row(format!("row-{index:03}-gone-{step}")));
            }
            let plan = plan_directory_reconciliation(&current, &desired);
            let applied = apply_plan(current.clone(), plan.clone());
            let kept_applied = apply_plan_keeping(current, plan);
            proptest::prop_assert_eq!(&applied, &desired);
            proptest::prop_assert_eq!(&kept_applied, &desired);
            let unique_paths: HashSet<_> = kept_applied.iter().filter_map(DirectoryRowState::path).collect();
            proptest::prop_assert_eq!(unique_paths.len(), kept_applied.len());
        }
    }

    #[test]
    fn reconciliation_plan_derives_ten_thousand_removed_roots_on_worker_data() {
        let current = (0..10_000)
            .map(|index| directory_row(format!("old/dir-{index:05}")))
            .collect::<Vec<_>>();
        let desired = (0..10_000)
            .map(|index| directory_row(format!("new/dir-{index:05}")))
            .collect::<Vec<_>>();

        let plan = plan_directory_reconciliation(&current, &desired);
        let DirectoryReconciliationPlan::Splice {
            removed,
            replacement,
            removed_directory_roots,
            ..
        } = &plan
        else {
            panic!("full directory churn should produce one splice");
        };

        assert_eq!(*removed, 10_000);
        assert_eq!(replacement.len(), 10_000);
        assert_eq!(removed_directory_roots.len(), 10_000);
        assert_eq!(apply_plan(current, plan), desired);
    }

    #[test]
    fn reconciliation_retires_directory_state_when_same_path_becomes_a_file() {
        let current = vec![directory_row("shared")];
        let desired = vec![row("shared")];

        let DirectoryReconciliationPlan::Splice {
            removed_directory_roots,
            ..
        } = plan_directory_reconciliation(&current, &desired)
        else {
            panic!("kind replacement should produce a splice");
        };

        assert_eq!(removed_directory_roots, vec![PathBuf::from("shared")]);
    }

    // --- Triage of the inherited byte-bounded early-return survivors (slot 5b) ---
    //
    // `services/file_tree.rs` carries 12 struct-field-deletion mutants in the
    // early-return `DirectoryScan` literals of its two scan functions. Slots 4 and
    // 5a handed 11 of them on as surviving baseline; slot 5b owns the triage.
    //
    // Reachability, established from the backend rather than assumed: the only
    // deterministically reachable error in `sys::visit_directory_entries` is the
    // initial `openat`, which fails *before any entry is visited*, and a per-entry
    // `statat` failure `continue`s rather than erroring. So on every reachable error
    // path `examined_entries`, `peak_retained_entries`, and `peak_retained_bytes` are
    // all **already zero**, which is exactly what deleting them yields — those
    // mutants are equivalent without a fault-injection seam. The three tests below
    // cover the mutants that *are* distinguishable: the byte-bounded path's `error`
    // flag, and its cancellation path's `cancelled` flag and entry count.

    #[test]
    fn byte_bounded_scan_reports_read_errors_on_its_own_path() {
        // The pre-existing error test uses `scan_directory_bounded`, which routes to
        // the no-byte-limit variant, so the byte-bounded function's own error
        // literal was never asserted.
        let dir = TempDir::new().expect("expected operation to succeed");
        let missing = dir.path().join("missing");

        let scan = scan_directory_bounded_with_cancel_and_bytes(
            &missing,
            10,
            1000,
            Bytes::from_bytes(4096),
            || false,
            &visibility(),
        );

        assert!(
            scan.error()
                .is_some_and(|message| message.contains(missing.to_string_lossy().as_ref())),
            "the byte-bounded scan must report which folder it could not read"
        );
        assert!(scan.entries.is_empty());
        assert!(!scan.is_cancelled(), "a read error is not a cancellation");
        // Zero because `openat` fails before any entry is visited. Asserted so the
        // reachability argument above is checked rather than merely written down.
        assert_eq!(scan.examined_entries, 0);
    }

    #[test]
    fn byte_bounded_scan_reports_cancellation_with_the_entries_it_had_examined() {
        // Cancelling *mid-walk* rather than pre-cancelling is what makes
        // `examined_entries` observable on this path: the cancel check runs before
        // the counter increments, so allowing two entries through and refusing the
        // third leaves exactly two examined.
        let dir = TempDir::new().expect("expected operation to succeed");
        for name in ["a.txt", "b.txt", "c.txt", "d.txt"] {
            fixture::write_text(&dir.path().join(name), "");
        }

        let mut checks = 0usize;
        let scan = scan_directory_bounded_with_cancel_and_bytes(
            dir.path(),
            10,
            1000,
            Bytes::from_bytes(64 * 1024),
            || {
                let seen = checks;
                checks += 1;
                seen >= 2
            },
            &visibility(),
        );

        assert!(
            scan.is_cancelled(),
            "the scan must report that it was cancelled"
        );
        assert_eq!(
            scan.examined_entries, 2,
            "a mid-walk cancellation reports the entries examined before it"
        );
        assert!(
            scan.entries.is_empty(),
            "a cancelled byte-bounded scan publishes no entries"
        );
        assert!(scan.error().is_none(), "a cancellation is not a read error");
    }

    #[test]
    fn a_pre_cancelled_byte_bounded_scan_examines_nothing() {
        // The boundary case of the test above, and the shape the pre-existing
        // no-byte-limit cancel test already covers: cancelling before the first
        // entry leaves the counter at zero.
        let dir = TempDir::new().expect("expected operation to succeed");
        fixture::write_text(&dir.path().join("visible.txt"), "");

        let scan = scan_directory_bounded_with_cancel_and_bytes(
            dir.path(),
            10,
            1000,
            Bytes::from_bytes(4096),
            || true,
            &visibility(),
        );

        assert!(scan.is_cancelled());
        assert_eq!(scan.examined_entries, 0);
        assert!(scan.entries.is_empty());
    }

    #[test]
    fn scan_applies_visibility_rule_to_entries_and_empty_probe() {
        let dir = TempDir::new().expect("expected operation to succeed");
        fixture::write_text(&dir.path().join(".env"), "");
        fixture::write_text(&dir.path().join("main.rs"), "");
        fixture::create_dir(&dir.path().join(".git"));
        fixture::create_dir(&dir.path().join("dot_only"));
        fixture::write_text(&dir.path().join("dot_only").join(".gitkeep"), "");
        fixture::create_dir(&dir.path().join("vendor"));

        let hidden_off = scan_directory_bounded(dir.path(), 100, 1000, None, &visibility());
        assert_eq!(
            names(&hidden_off.entries),
            vec!["dot_only", "vendor", "main.rs"]
        );
        let dot_only = hidden_off
            .entries
            .iter()
            .find(|entry| entry.path.ends_with("dot_only"))
            .expect("dot_only row");
        assert_eq!(
            dot_only.emptiness,
            DirectoryEmptiness::Empty,
            "dot-only folder is empty with hidden off"
        );

        let hidden_on = WorkspaceEntryVisibility::new(true, [".git"]);
        let scan = scan_directory_bounded(dir.path(), 100, 1000, None, &hidden_on);
        assert_eq!(
            names(&scan.entries),
            vec!["dot_only", "vendor", ".env", "main.rs"]
        );
        let dot_only = scan
            .entries
            .iter()
            .find(|entry| entry.path.ends_with("dot_only"))
            .expect("dot_only row");
        assert_eq!(
            dot_only.emptiness,
            DirectoryEmptiness::NonEmpty,
            "dot-only folder is not empty with hidden on"
        );

        let excluded = WorkspaceEntryVisibility::new(true, [".git", "vendor"]);
        let scan = scan_directory_bounded(dir.path(), 100, 1000, None, &excluded);
        assert_eq!(names(&scan.entries), vec!["dot_only", ".env", "main.rs"]);
    }
}
