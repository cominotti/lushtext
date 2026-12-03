// SPDX-License-Identifier: GPL-3.0-or-later

//! Seam value objects for the workspace tree workflow.
//!
//! Reified in the established Ticket/Facts/predicate shape: a `*Ticket` captures
//! the expectation at dispatch, a `*Facts` captures observed live state at
//! completion, and one predicate validates them together.

use lushtext_model::values::{ScanGeneration, SharedPath, TargetGeneration};
use lushtext_model::workspace::WorkspaceId;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Identity of the row an inline file operation was issued for.
///
/// # Why this exists
///
/// The rename completion used to re-read the section's **live** `context_target`
/// cell instead of the target the operation was issued for. `context_target` is
/// replaced by any right-click, by a new-item bind, and cleared on row recycling,
/// so when it changed while the rename worker ran, two things went wrong at once:
/// the renamed row's watch mirror kept the old path — silently ending
/// external-change detection for that file, so the next save overwrote another
/// program's edits — and, if the cell pointed at a *different* row, the renamed
/// path was written onto that unrelated row's item and inserted into the
/// directory-row index, so a later right-click Delete targeted the wrong file.
///
/// Capturing the row at dispatch and validating it at completion makes both
/// unrepresentable: the ticket carries the path the operation is *for*, and
/// [`FileOperationFacts`] carries the path the captured row *still has*.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct FileOperationTicket {
    /// Path the operation was issued against.
    path: SharedPath,
    /// Whether the target was a directory when the operation was issued.
    ///
    /// Captured rather than re-read, because the live cell can describe another
    /// row by the time the worker finishes, and directory renames take a
    /// different index-maintenance path from file renames.
    is_dir: bool,
    /// Whether this operation is committing a freshly created placeholder.
    is_new: bool,
}

/// What kind of target an inline file operation was issued against.
///
/// A named pair rather than two positional `bool` parameters. The production call
/// site derives `is_dir` from a multi-line `is_some_and` closure and then passes
/// `is_new` immediately after it, so a transposition would type-check, read
/// plausibly, and silently send directory renames down the file index-maintenance
/// path — the "a value must not be renamed while crossing a seam" defect this
/// module exists to make unrepresentable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FileOperationTargetKind {
    /// Whether the target was a directory when the operation was issued.
    pub(super) is_dir: bool,
    /// Whether this operation is committing a freshly created placeholder.
    pub(super) is_new: bool,
}

impl FileOperationTicket {
    /// Capture one inline file operation's target at dispatch time.
    pub(super) fn new(path: impl Into<SharedPath>, kind: FileOperationTargetKind) -> Self {
        Self {
            path: path.into(),
            is_dir: kind.is_dir,
            is_new: kind.is_new,
        }
    }

    /// Return the path this operation was issued against.
    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    /// Borrow the shared path wrapper for O(1) cloning across worker and completion seams.
    pub(super) const fn shared_path(&self) -> &SharedPath {
        &self.path
    }

    /// Return whether the captured target was a directory.
    pub(super) const fn is_dir(&self) -> bool {
        self.is_dir
    }

    /// Return whether this operation commits a new placeholder.
    pub(super) const fn is_new(&self) -> bool {
        self.is_new
    }

    /// Return whether the captured row still describes this operation's target.
    ///
    /// A `false` answer means the row was recycled, re-bound, or replaced while
    /// the worker ran. The filesystem operation has still happened — this
    /// predicate gates only the **row projection and index maintenance**, which
    /// must never be applied to a row that now describes a different file.
    pub(super) fn row_is_current(&self, facts: &FileOperationFacts) -> bool {
        facts.row_path.as_deref() == Some(self.path.as_path())
    }
}

/// Live state observed at one inline file operation's completion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct FileOperationFacts {
    /// Path the captured row's item reports **now**, or `None` if the row or its
    /// item is gone.
    pub(super) row_path: Option<SharedPath>,
}

impl FileOperationFacts {
    /// Record the live row identity one completion must be validated against.
    pub(super) const fn new(row_path: Option<SharedPath>) -> Self {
        Self { row_path }
    }
}

/// Window-owned projection of file tabs that sidebar rows may render.
///
/// The sidebar treats these paths as display identities only. The window still
/// owns duplicate detection, active-tab selection, canonical reconciliation,
/// and failed-load handling.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct SidebarFileRowStateSnapshot {
    open_identities: HashSet<SharedPath>,
    active_identities: HashSet<SharedPath>,
}

impl SidebarFileRowStateSnapshot {
    /// Build a snapshot from the open and active file identities visible to the window.
    #[must_use]
    pub(crate) fn from_identities(
        open_identities: impl IntoIterator<Item = impl Into<SharedPath>>,
        active_identities: impl IntoIterator<Item = impl Into<SharedPath>>,
    ) -> Self {
        Self {
            open_identities: open_identities.into_iter().map(Into::into).collect(),
            active_identities: active_identities.into_iter().map(Into::into).collect(),
        }
    }

    /// Return whether a file-tree path is open in any tab.
    #[must_use]
    pub(crate) fn is_open(&self, path: &Path) -> bool {
        self.open_identities.contains(path)
    }

    /// Return whether a file-tree path is the active tab.
    #[must_use]
    pub(crate) fn is_active(&self, path: &Path) -> bool {
        self.active_identities.contains(path)
    }

    /// Borrow the open-tab identities, for the evidence surface.
    #[must_use]
    pub(crate) fn open_identities(&self) -> &HashSet<SharedPath> {
        &self.open_identities
    }

    /// Borrow the active-tab identities, for the evidence surface.
    #[must_use]
    pub(crate) fn active_identities(&self) -> &HashSet<SharedPath> {
        &self.active_identities
    }
}

/// Monotonic identity for one effective materialized watch-target set.
///
/// Moved here from `workspace_section/watch_targets.rs` by the workspace-tree
/// migration: that module was not one coordination job, and its two generation
/// newtypes are seam values — they exist to be captured at dispatch and compared
/// at completion, which is this module's whole subject.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct WatchTargetGeneration(u64);

impl WatchTargetGeneration {
    /// Advance to the next target generation.
    ///
    /// The mirror bookkeeping used to increment this by writing the tuple field
    /// directly. Moving the newtype into this module made that a privacy error,
    /// which is the encapsulation the original lacked: a generation may only ever
    /// move forward by one, and now nothing outside this module can set it to an
    /// arbitrary value.
    #[must_use]
    pub(super) fn next(self) -> Self {
        Self(self.0.wrapping_add(1))
    }

    /// Scalar generation for the evidence surface.
    ///
    /// Ungated on purpose: a monotonic identity is ordinary observable state, not
    /// test-only state, and the evidence surface needs it in a production build.
    #[must_use]
    pub(crate) const fn value_for_evidence(self) -> u64 {
        self.0
    }
}

/// Monotonic identity for one workspace-section object lifetime.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct WatchLifetimeGeneration(u64);

impl WatchLifetimeGeneration {
    #[must_use]
    pub(super) fn next(self) -> Self {
        Self(self.0.wrapping_add(1))
    }
}

/// Expectation captured when one workspace watch install is dispatched.
///
/// # Why this exists
///
/// The pair used to travel into the watch-install worker as a loose
/// `(section_weak, generation, lifetime)` tuple and was compared clause by clause
/// in the completion closure. Both halves are `u64`-backed monotonic counters, so
/// nothing but argument order distinguished them — and the two mismatches mean
/// **opposite things**: a stale *lifetime* means this section's watching has ended
/// and the worker's result must be retired, while a stale *targets* generation
/// means the target set moved on and the install must be **re-entered**. A single
/// `bool` predicate collapsing "this section is gone" into "this generation is
/// stale" would silently pick one of those two behaviours for both cases.
///
/// Constructing the pair once at dispatch and asking it for a *disposition* keeps
/// the two consequences distinguishable, and makes passing one generation where
/// the other belongs a type error rather than a reordered argument.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct WorkspaceWatchTicket {
    targets_generation: WatchTargetGeneration,
    lifetime_generation: WatchLifetimeGeneration,
}

/// Live watch state observed when one install worker completes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct WorkspaceWatchFacts {
    targets_generation: WatchTargetGeneration,
    lifetime_generation: WatchLifetimeGeneration,
}

/// What a completing watch install is allowed to do.
///
/// Named for the **decision** rather than as an `is_current` question, per the
/// naming lesson the notes migration recorded: the caller is not asking whether
/// something is current, it is asking what it may now do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WorkspaceWatchDisposition {
    /// Still the current install: adopt the worker's watcher.
    Install,
    /// This section's watch lifetime ended: retire the result and do not re-enter.
    Retire,
    /// Targets moved on while the worker ran: retire this result and restart.
    Restart,
}

impl WorkspaceWatchTicket {
    /// Capture one watch install's expectation at dispatch time.
    pub(super) const fn new(
        targets_generation: WatchTargetGeneration,
        lifetime_generation: WatchLifetimeGeneration,
    ) -> Self {
        Self {
            targets_generation,
            lifetime_generation,
        }
    }

    /// Return the target generation this install was dispatched for.
    pub(super) const fn targets_generation(self) -> WatchTargetGeneration {
        self.targets_generation
    }

    /// Decide what a completing install may do, validating both halves together.
    ///
    /// Lifetime is checked **first** and deliberately: a section whose watching has
    /// stopped must not be restarted just because its target generation also moved,
    /// which is the ordering the clause-by-clause comparison had and which this
    /// preserves exactly.
    pub(super) fn disposition(self, facts: &WorkspaceWatchFacts) -> WorkspaceWatchDisposition {
        if facts.lifetime_generation != self.lifetime_generation {
            return WorkspaceWatchDisposition::Retire;
        }
        if facts.targets_generation != self.targets_generation {
            return WorkspaceWatchDisposition::Restart;
        }
        WorkspaceWatchDisposition::Install
    }
}

impl WorkspaceWatchFacts {
    /// Record the live watch state one completion must be validated against.
    pub(super) const fn new(
        targets_generation: WatchTargetGeneration,
        lifetime_generation: WatchLifetimeGeneration,
    ) -> Self {
        Self {
            targets_generation,
            lifetime_generation,
        }
    }
}

/// Identity carried by one admitted or pending directory scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkspaceScanTicket {
    /// Section lifetime that admitted the request.
    pub lifetime: u64,
    /// Latest target generation for this store at submission time.
    pub target_generation: TargetGeneration,
    /// Unique scan generation within this store flight.
    pub scan_generation: ScanGeneration,
}

/// Result of submitting one new compact request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceScanSubmission {
    /// No scan was active, so this ticket receives worker admission now.
    Start(WorkspaceScanTicket),
    /// One scan remains active while this ticket replaces the pending request.
    QueueLatest {
        /// Latest ticket retained as the sole pending request.
        ticket: WorkspaceScanTicket,
        /// Active ticket whose cooperative cancellation should be requested.
        cancel_active: WorkspaceScanTicket,
        /// Whether this submission displaced an older pending ticket.
        replaced_pending: bool,
    },
}

/// Result of releasing one active ticket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceScanFinish {
    /// The completion was stale or already released.
    Stale,
    /// The latest pending ticket now receives worker admission.
    StartLatest(WorkspaceScanTicket),
    /// The current flight reached terminal idle state.
    Terminal,
}

/// Why a reveal was refused before any directory was expanded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceRevealRefusal {
    /// The path is relative, not normal, or under no configured folder.
    NotInWorkspace,
    /// Every folder containing the path belongs to a workspace outside the scope.
    OutsideScope,
    /// A component below the folder is not admitted by the visibility rule.
    HiddenByVisibility,
}

/// Where a reveal goes: the workspace and folder that own the target, and the
/// directories to expand on the way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceRevealPlan {
    /// Workspace whose section shows the target.
    pub workspace_id: WorkspaceId,
    /// Configured folder the target lies under (a top-level row).
    pub folder: PathBuf,
    /// Directories to expand, in order: the folder itself, then each directory
    /// down to the target's parent. Empty when the target is the folder.
    pub ancestors: Vec<PathBuf>,
    /// The path to select.
    pub target: PathBuf,
}

impl WorkspaceRevealPlan {
    /// Tree depth of the target row: `0` for a folder row, one more per
    /// directory below it.
    #[must_use]
    pub fn depth(&self) -> u32 {
        u32::try_from(self.ancestors.len()).unwrap_or(u32::MAX)
    }
}

/// Why a scanned directory did not contain the next component of a reveal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceRevealMiss {
    /// The component does not exist (or would have been kept had it existed).
    NotFound,
    /// The directory was truncated and the component may lie past the cap.
    BeyondEntryCap,
}

/// Whether a sidebar entry scheduled for `Move to Folder…` is a top-level
/// configured workspace folder or a nested workspace item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MoveSourceScope {
    /// Mounted top-level workspace folder (never movable as a filesystem child).
    TopLevelFolder,
    /// Non-root file or subdirectory inside a workspace folder.
    NestedWorkspaceItem,
}

/// Kind of filesystem entry targeted by `Move to Folder…`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MoveEntryKind {
    /// Regular file or symlink entry.
    File,
    /// Directory subtree entry.
    Directory,
}

/// Structural path relation between the moving item and the chosen folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DestinationRelation {
    /// Target folder differs from the current parent and is outside the moved subtree.
    DistinctFolder,
    /// Target folder is already the item's parent directory (no-op).
    SameParent,
    /// Target folder is the moved folder itself or one of its descendants.
    SelfOrDescendant,
}

/// Destination entry occupancy and filesystem locality at `destination_dir/<name>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DestinationTargetState {
    /// Destination path does not exist yet and shares the source filesystem.
    FreeSameFilesystem,
    /// Destination path does not exist yet and lies on another filesystem (`EXDEV`).
    FreeCrossDevice,
    /// An entry already exists at `destination_dir/<name>`.
    Occupied,
}

/// Pure seam facts needed to authorize or refuse an in-app `Move to Folder…` request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MoveTargetFacts {
    /// Whether the source item is a top-level workspace folder or nested entry.
    pub source_scope: MoveSourceScope,
    /// Whether the source entry is a file or directory.
    pub entry_kind: MoveEntryKind,
    /// Path containment relationship with the destination folder.
    pub relation: DestinationRelation,
    /// Destination slot occupancy and filesystem locality.
    pub target_state: DestinationTargetState,
}

/// User-facing refusal reason for an invalid `Move to Folder…` target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MoveRefusal {
    /// Top-level workspace folders must be managed via folder membership, not moved.
    TopLevelFolderCannotMove,
    /// Moving into the item's existing parent folder is a no-op.
    SameParentFolder,
    /// Moving a directory into itself or a descendant would create a cycle.
    SelfOrDescendantTarget,
    /// Destination already contains an entry with the same name.
    DestinationAlreadyExists,
    /// Directory moves across filesystems are refused rather than half-copied.
    CrossDeviceDirectoryUnsupported,
}

impl MoveRefusal {
    /// Concise user-facing explanation shown inline or in status toast feedback.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::TopLevelFolderCannotMove => {
                "Top-level workspace folders cannot be moved from the sidebar."
            }
            Self::SameParentFolder => "Item is already in the selected folder.",
            Self::SelfOrDescendantTarget => {
                "Cannot move a folder into itself or one of its subfolders."
            }
            Self::DestinationAlreadyExists => {
                "An item with the same name already exists in that folder."
            }
            Self::CrossDeviceDirectoryUnsupported => {
                "Moving a folder across different filesystems is not supported."
            }
        }
    }
}

/// Authorization outcome for `Move to Folder…`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MoveTargetVerdict {
    /// Same-filesystem move/rename can proceed atomically.
    AllowSameFilesystem,
    /// Single-file move across filesystems can use `move_durable`.
    AllowCrossDeviceFile,
    /// Request must be refused before any filesystem mutation.
    Refuse(MoveRefusal),
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn ticket() -> FileOperationTicket {
        FileOperationTicket::new(
            SharedPath::from("/w/notes.md"),
            FileOperationTargetKind {
                is_dir: false,
                is_new: false,
            },
        )
    }

    #[test]
    fn row_is_current_when_the_captured_row_still_holds_the_issued_path() {
        assert!(
            ticket().row_is_current(&FileOperationFacts::new(Some(SharedPath::from(
                "/w/notes.md"
            ))))
        );
    }

    #[test]
    fn a_recycled_row_is_not_current() {
        // The regression this seam exists for: the row now describes another
        // file, so its projection and index entries must not be rewritten.
        assert!(
            !ticket().row_is_current(&FileOperationFacts::new(Some(SharedPath::from(
                "/w/other.md"
            ))))
        );
    }

    #[test]
    fn a_vanished_row_is_not_current() {
        assert!(!ticket().row_is_current(&FileOperationFacts::new(None)));
    }

    #[test]
    fn the_ticket_reports_the_captured_target_rather_than_live_state() {
        let directory = FileOperationTicket::new(
            SharedPath::from("/w/sub"),
            FileOperationTargetKind {
                is_dir: true,
                is_new: true,
            },
        );
        assert_eq!(directory.path(), Path::new("/w/sub"));
        assert!(directory.is_dir());
        assert!(directory.is_new());
        let file = ticket();
        assert!(!file.is_dir());
        assert!(!file.is_new());
        let cloned = file.clone();
        assert!(SharedPath::ptr_eq(file.shared_path(), cloned.shared_path()));
    }

    #[test]
    fn row_state_snapshot_shares_immutable_identities_across_clones() {
        let open = SharedPath::from("/w/open.rs");
        let active = SharedPath::from("/w/active.rs");
        let snapshot =
            SidebarFileRowStateSnapshot::from_identities([open.clone(), active.clone()], [active]);
        assert!(snapshot.is_open(Path::new("/w/open.rs")));
        assert!(snapshot.is_active(Path::new("/w/active.rs")));
        let cloned = snapshot.clone();
        let stored_open = cloned
            .open_identities()
            .get(Path::new("/w/open.rs"))
            .expect("open identity stored");
        assert!(SharedPath::ptr_eq(&open, stored_open));
        let original_active = snapshot
            .active_identities()
            .get(Path::new("/w/active.rs"))
            .expect("original active identity stored");
        let cloned_active = cloned
            .active_identities()
            .get(Path::new("/w/active.rs"))
            .expect("cloned active identity stored");
        assert!(SharedPath::ptr_eq(original_active, cloned_active));
    }

    // --- Workspace watch install ---

    fn generations(
        targets: u64,
        lifetime: u64,
    ) -> (WatchTargetGeneration, WatchLifetimeGeneration) {
        let mut target_generation = WatchTargetGeneration::default();
        for _ in 0..targets {
            target_generation = target_generation.next();
        }
        let mut lifetime_generation = WatchLifetimeGeneration::default();
        for _ in 0..lifetime {
            lifetime_generation = lifetime_generation.next();
        }
        (target_generation, lifetime_generation)
    }

    #[test]
    fn an_unchanged_install_may_adopt_its_watcher() {
        let (targets, lifetime) = generations(3, 2);
        let ticket = WorkspaceWatchTicket::new(targets, lifetime);
        assert_eq!(
            ticket.disposition(&WorkspaceWatchFacts::new(targets, lifetime)),
            WorkspaceWatchDisposition::Install
        );
    }

    #[test]
    fn a_stale_lifetime_retires_rather_than_restarting() {
        // The distinction this seam exists for: the section stopped watching, so
        // the result must be dropped and the install must NOT be re-entered.
        let (targets, lifetime) = generations(3, 2);
        let facts = WorkspaceWatchFacts::new(targets, lifetime.next());
        assert_eq!(
            WorkspaceWatchTicket::new(targets, lifetime).disposition(&facts),
            WorkspaceWatchDisposition::Retire
        );
    }

    #[test]
    fn a_stale_target_generation_restarts_rather_than_retiring() {
        let (targets, lifetime) = generations(3, 2);
        let (newer_targets, _) = generations(4, 2);
        let facts = WorkspaceWatchFacts::new(newer_targets, lifetime);
        assert_eq!(
            WorkspaceWatchTicket::new(targets, lifetime).disposition(&facts),
            WorkspaceWatchDisposition::Restart
        );
    }

    #[test]
    fn a_stale_lifetime_wins_over_a_stale_target_generation() {
        // Ordering is load-bearing and preserves the clause-by-clause original: a
        // section whose watching has stopped must not be restarted merely because
        // its targets also moved on.
        let (targets, lifetime) = generations(3, 2);
        let (newer_targets, _) = generations(4, 2);
        let facts = WorkspaceWatchFacts::new(newer_targets, lifetime.next());
        assert_eq!(
            WorkspaceWatchTicket::new(targets, lifetime).disposition(&facts),
            WorkspaceWatchDisposition::Retire
        );
    }
}
