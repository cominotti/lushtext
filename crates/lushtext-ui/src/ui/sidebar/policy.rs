// SPDX-License-Identifier: GPL-3.0-or-later

//! Pure decisions owned by the workspace tree workflow.
//!
//! This is the workflow's one pure policy module, at its canonical role home. It
//! imports no GTK-family crate, which is what keeps it inside the default
//! `cargo-mutants` `ui/**/policy.rs` scope — and this workflow's decisions are
//! exactly the ones that most need that coverage, because they **rename and
//! delete the user's own documents**.
//!
//! Policy constants are pinned to concrete literals in the units a reader would
//! sanity-check, and the tests assert against those literals rather than against
//! the constants they came from.

use std::cmp::Ordering;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use lushtext_model::budgets::list_budget::grouped_thousands;
use lushtext_model::values::{ScanGeneration, TargetGeneration};
use lushtext_model::workspace::workspace_visibility::WorkspaceEntryVisibility;
use lushtext_model::workspace::{WorkspaceId, WorkspaceScope, WorkspacesFile};
use lushtext_services::workspace::file_tree::{SidebarScanBudget, compare_directory_entries};

#[cfg(kani)]
mod kani_proofs;

pub use super::seams::{
    DestinationRelation, DestinationTargetState, MoveEntryKind, MoveRefusal, MoveSourceScope,
    MoveTargetFacts, MoveTargetVerdict, WorkspaceRevealMiss, WorkspaceRevealPlan,
    WorkspaceRevealRefusal, WorkspaceScanFinish, WorkspaceScanSubmission, WorkspaceScanTicket,
};

/// Attempts `create_unique` makes before giving up on a free name.
///
/// 1,000: far past any plausible number of `New File N` siblings a user would
/// accumulate, and small enough that the loop cannot become a visible stall on a
/// slow filesystem.
///
/// Kind: retry budget; 1,000 rounded up to a power of two
/// (`power-of-two-thresholds` D6).
pub const MAX_UNIQUE_NAME_ATTEMPTS: u32 = 1_024;

/// Path copies a sidebar row retains: the item, the store mirror, the sibling
/// cache, the location key and its parent, the visible-count key, and the
/// watch contribution, rounded up (`bound-lists-by-budget-not-count` D3).
///
/// Kind: coverage window; a power of two, rounded up.
pub const SIDEBAR_ROW_PATH_COPIES: u64 = 8;
/// Bytes a sidebar row retains beyond its path copies: its `FileTreeItem`,
/// tree row, mirror row and cache entries.
///
/// Kind: coverage window; rounded up to a power of two from the measured
/// per-row growth (`bound-lists-by-budget-not-count` task 2.4).
pub const SIDEBAR_ROW_FIXED_CHARGE: u64 = 1_024;
/// The per-path graph overhead the scanner charges beyond a path's bytes
/// (`directory_path_graph_bytes`: two `usize` words).
///
/// Kind: external fact; `2 * size_of::<usize>()` on the 64-bit targets.
pub const SIDEBAR_PATH_GRAPH_OVERHEAD: u64 = 16;
/// The entry count `main` listed before this budget (`MAX_DIR_ENTRIES`).
///
/// Kind: external fact; the retired cap the budget must not lose against.
pub const MAIN_SIDEBAR_CAP_ENTRIES: u64 = 10_000;
/// `main`'s worst case: 10,000 rows whose paths are near Linux `PATH_MAX`
/// (4,096 bytes: 255-byte names under a deep parent).
///
/// Kind: derived; computed from the constants it names, not rounded.
pub const MAIN_SIDEBAR_WORST_RETENTION: u64 = MAIN_SIDEBAR_CAP_ENTRIES
    * ((4_096 + SIDEBAR_PATH_GRAPH_OVERHEAD) * SIDEBAR_ROW_PATH_COPIES + SIDEBAR_ROW_FIXED_CHARGE);
/// The user-experience target: 131,072 rows whose names are 32 bytes under a
/// 256-byte parent path (a separator between them).
///
/// Kind: derived; computed from the constants it names, not rounded.
pub const SIDEBAR_TYPICAL_FLOOR_RETENTION: u64 = 128
    * 1024
    * ((256 + 1 + 32 + SIDEBAR_PATH_GRAPH_OVERHEAD) * SIDEBAR_ROW_PATH_COPIES
        + SIDEBAR_ROW_FIXED_CHARGE);
/// The retained-byte budget of one expanded sidebar directory.
///
/// The power of two at or above the larger of
/// [`MAIN_SIDEBAR_WORST_RETENTION`] and [`SIDEBAR_TYPICAL_FLOOR_RETENTION`], so
/// a directory never lists less than `main` listed and 131,072 typical entries
/// are listed in full. Past it the listing ends with a budget row.
///
/// Kind: presentation cap; up from `SIDEBAR_TYPICAL_FLOOR_RETENTION`
/// (`bound-lists-by-budget-not-count` D3).
pub const SIDEBAR_DIRECTORY_RETAINED_BYTES: u64 = 512 * 1024 * 1024;
const _: () = assert!(SIDEBAR_DIRECTORY_RETAINED_BYTES >= MAIN_SIDEBAR_WORST_RETENTION);
const _: () = assert!(SIDEBAR_DIRECTORY_RETAINED_BYTES >= SIDEBAR_TYPICAL_FLOOR_RETENTION);

/// The scan budget of one sidebar directory under `retained_bytes`.
#[must_use]
pub const fn sidebar_scan_budget(
    retained_bytes: lushtext_model::values::Bytes,
) -> SidebarScanBudget {
    SidebarScanBudget {
        retained_bytes,
        path_copies: SIDEBAR_ROW_PATH_COPIES,
        row_fixed_charge: SIDEBAR_ROW_FIXED_CHARGE,
    }
}

/// The label of the row that ends a directory the budget cut.
#[must_use]
pub fn budget_row_label(shown: usize, total: usize) -> String {
    format!(
        "Showing {} of {} entries",
        grouped_thousands(shown),
        grouped_thousands(total)
    )
}

/// The accessible description of the budget row: why, and how to reach the rest.
#[must_use]
pub fn budget_row_description() -> &'static str {
    "This folder has more entries than the sidebar keeps in memory; \
     open files past the list with Open (Ctrl+O)"
}

/// The label of the row that ends a directory still loading.
#[must_use]
pub fn loading_row_label(listed: usize, total: usize) -> String {
    format!(
        "Loading entries\u{2026} {} of {}",
        grouped_thousands(listed),
        grouped_thousands(total)
    )
}

/// The accessible description of the loading row.
#[must_use]
pub fn loading_row_description() -> &'static str {
    "Entries are still being added to this folder"
}

/// Debounce interval for persisting workspace changes to disk, in milliseconds.
///
/// 150 ms: long enough that a burst of folder reorders or a rename coalesces into
/// one write, and short enough that a user who changes their workspace list and
/// immediately closes the window is covered by the close-time flush rather than by
/// luck. Relocated out of the facade, because a cap the workflow owns is a policy
/// value, not narration.
pub const PERSIST_DEBOUNCE_MS: u64 = 150;

/// Maximum pending child-store materializations drained in one `Priority::HIGH`
/// idle dispatch.
///
/// 256 matches `CHILD_APPEND_BATCH_SIZE` (`scan_execution.rs`); draining one
/// entry is cheaper than splicing a row, so 256 entries stay well within the
/// 8 ms interaction budget while bounding a GTK turn against large programmatic
/// expansions.
///
/// Kind: cap; a power of two, rounded down.
pub const MATERIALIZATION_DRAIN_BATCH: usize = 256;

/// Live facts observed when the materialization drain inspects one queued
/// child-store entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "pure policy fact bundle for tree materialization"
)]
pub struct MaterializationFacts {
    /// Whether the weak store reference still upgrades (false for probes
    /// discarded inside `GtkTreeListRow::is_expandable`).
    pub store_is_alive: bool,
    /// Whether the entry's section lifetime matches `child_scan_lifetime` and
    /// the section has not been disposed.
    pub lifetime_is_current: bool,
    /// Whether the directory path was retired (for example by `clear_dir_states`)
    /// before the drain reached this entry.
    pub path_retired: bool,
    /// Whether `child_store_identity_matches` already holds (for example a
    /// refresh reached the installed store before the drain ran).
    pub already_materialized: bool,
}

/// What the materialization drain should do with one queued entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterializationDisposition {
    /// GTK already finalized the store (an `is_expandable` probe): drop and count.
    DiscardProbe,
    /// The section lifetime changed, the section disposed, or the path retired: drop.
    Retired,
    /// A refresh already registered and populated this live store: skip without double-scanning.
    AlreadyMaterialized,
    /// An installed, unregistered live store: run `populate_child_store`.
    Materialize,
}

/// Decide what the materialization drain does with one queued child-store entry.
#[must_use]
pub const fn materialization_disposition(
    facts: MaterializationFacts,
) -> MaterializationDisposition {
    if !facts.store_is_alive {
        return MaterializationDisposition::DiscardProbe;
    }
    if !facts.lifetime_is_current || facts.path_retired {
        return MaterializationDisposition::Retired;
    }
    if facts.already_materialized {
        return MaterializationDisposition::AlreadyMaterialized;
    }
    MaterializationDisposition::Materialize
}

/// How many queued materializations one drain dispatch takes and whether to re-arm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MaterializationDrainStep {
    /// Entries popped from the front of the queue in this dispatch (`<= MATERIALIZATION_DRAIN_BATCH`).
    pub take: usize,
    /// Whether more entries remain queued after taking `take`, requiring a re-arm.
    pub rearm: bool,
}

/// Compute the bounded batch take and re-arm decision for `queued` entries.
#[must_use]
pub fn materialization_drain_step(queued: usize) -> MaterializationDrainStep {
    MaterializationDrainStep {
        take: queued.min(MATERIALIZATION_DRAIN_BATCH),
        rearm: queued > MATERIALIZATION_DRAIN_BATCH,
    }
}

/// What an inline rename commit should actually do.
///
/// Naming the decision keeps the three outcomes distinguishable at the call
/// site. Before this existed, "cancel" and "rename" were an `if` chain and the
/// **collision case did not exist at all**: the only validation was
/// empty-or-unchanged, and `rename(2)` silently replaced whatever the typed name
/// already referred to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenameIntent {
    /// The typed name is empty, unchanged, or not a plain sibling name: restore
    /// the row and do nothing.
    Cancel,
    /// The typed name is a new sibling name in the same directory.
    Rename { new_path: PathBuf, new_name: String },
}

/// Decide what an inline rename commit means, without touching the filesystem.
///
/// Whether the destination already exists is deliberately **not** decided here:
/// it is a live filesystem fact that must be checked inside the worker while the
/// write guard is held — and the rename itself uses `RENAME_NOREPLACE` so the
/// check and the rename are one kernel operation. A decision taken on the GTK
/// thread would be stale by the time the rename runs.
///
/// A typed name containing a path separator is **refused**, not silently
/// reinterpreted. `Path::with_file_name("sub/x")` would move the file into a
/// different directory, which is not what an inline rename in a tree row means:
/// the user typed into a cell that shows one name, and the visible affordance
/// promises a rename within that directory. `..` is refused for the same reason.
/// Refusing by cancelling restores the row, which is the same thing an empty name
/// does — the user sees their edit not take rather than a file appear somewhere
/// they did not look.
///
/// Case-folding collisions are **not** refused here: on a case-insensitive
/// filesystem `notes.md` -> `Notes.md` is a legitimate rename whose destination
/// "exists" only in the sense that it is the same file. The kernel's
/// `RENAME_NOREPLACE` answers that correctly for the platform actually in use,
/// which a pure function cannot.
#[must_use]
pub fn rename_intent(old_path: &Path, typed_name: &str) -> RenameIntent {
    let new_name = typed_name.trim();
    let old_name = old_path
        .file_name()
        .map_or_default(|name| name.to_string_lossy().into_owned());

    if new_name.is_empty() || new_name == old_name {
        return RenameIntent::Cancel;
    }
    if name_is_not_a_plain_sibling(new_name) {
        return RenameIntent::Cancel;
    }

    RenameIntent::Rename {
        new_path: old_path.with_file_name(new_name),
        new_name: new_name.to_string(),
    }
}

/// Return whether a typed name would leave the row's own directory.
fn name_is_not_a_plain_sibling(name: &str) -> bool {
    name == "."
        || name == ".."
        || name.contains('/')
        || std::path::MAIN_SEPARATOR != '/' && name.contains(std::path::MAIN_SEPARATOR)
}

/// Why a rename could not be performed, in the workflow's own vocabulary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkspaceRenameRefusal {
    /// Something already exists at the typed name.
    ///
    /// The rename is refused rather than performed, because the platform rename
    /// silently replaces a regular destination and the replaced file's contents
    /// are unrecoverable.
    DestinationExists { name: String },
}

impl WorkspaceRenameRefusal {
    /// Return the user-facing explanation for this refusal.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::DestinationExists { name } => {
                format!("A file named '{name}' already exists in this folder")
            }
        }
    }
}

/// Whether a completed workspace rename is known to be durable.
///
/// A rename that took effect but whose parent-directory sync failed is still a
/// completed rename: the entry has its new name, so the row, the cache, the
/// watch targets, and open tabs must follow it. Only its survival across a
/// power loss is unconfirmed (`rust-1-100-adoption` A8).
#[derive(Debug)]
pub enum RenameDurability {
    /// Every directory the rename mutated was synced.
    Confirmed,
    /// The rename took effect, but a directory sync failed with this error.
    Unconfirmed(std::io::Error),
}

/// The warning a completed rename owes the user, if any.
///
/// A confirmed rename owes none. An unconfirmed one names the new name and says
/// the change is not yet confirmed on disk, in the wording an unconfirmed save
/// uses; it is a warning, never an error, because the rename happened. The
/// caller shows it at [`RENAME_DURABILITY_WARNING_SEVERITY`].
#[must_use]
pub fn rename_durability_warning(durability: &RenameDurability, new_name: &str) -> Option<String> {
    match durability {
        RenameDurability::Confirmed => None,
        RenameDurability::Unconfirmed(_) => Some(format!(
            "Renamed to '{new_name}', but the change is not yet confirmed on disk"
        )),
    }
}

/// The severity of [`rename_durability_warning`]'s message.
pub const RENAME_DURABILITY_WARNING_SEVERITY:
    lushtext_services::coordination::notifications::NotificationSeverity =
    lushtext_services::coordination::notifications::NotificationSeverity::Warning;

/// Build the candidate name for one `create_unique` attempt.
///
/// Attempt 1 uses the bare base name; later attempts append the attempt number,
/// which is what produces `New File`, `New File 2`, `New File 3`.
#[must_use]
pub fn unique_name_candidate(base: &str, attempt: u32) -> String {
    if attempt <= 1 {
        return base.to_string();
    }
    format!("{base} {attempt}")
}

/// Stable serialized name for one workspace scope kind.
///
/// Extracted out of the automation adapter so the evidence surface and the exported
/// snapshot cannot drift: `scope_kind` is a documented contract value, and two
/// independent `match`es over the same enum is exactly how a contract string changes
/// on one side only. Returns `&'static str` because these are protocol tokens, not
/// user-facing text, and must never be localized.
#[must_use]
pub fn workspace_scope_kind_name(scope: &WorkspaceScope) -> &'static str {
    match scope {
        WorkspaceScope::All => "all",
        WorkspaceScope::Workspace(_) => "workspace",
    }
}

/// What a completed workspace load may do when a mutation superseded it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SupersededLoadAction {
    /// Memory already holds the full list: keep it and let the pending write stand.
    KeepMemory,
    /// Memory is only a mutation on top of the empty initial file: merge, then persist.
    MergeAndPersist,
}

/// Decide what a superseded workspace load may do.
///
/// # Why one bit decides it
///
/// When a mutation supersedes a load, neither side may simply win, and which side is
/// *safe* depends entirely on what "absent from memory" means:
///
/// * **A load has already been adopted** — memory holds the full list, so a workspace
///   absent from it is one the user **deleted**. Merging would resurrect it.
/// * **No load has been adopted yet** — `workspaces_file` is still the empty initial
///   value, so memory is one mutation on top of nothing. Discarding the load lets the
///   already-scheduled write commit that empty-plus-one state over every workspace on
///   disk, which is worse than the revert the guard exists to prevent.
#[must_use]
pub const fn superseded_load_action(any_load_adopted: bool) -> SupersededLoadAction {
    if any_load_adopted {
        SupersededLoadAction::KeepMemory
    } else {
        SupersededLoadAction::MergeAndPersist
    }
}

/// Merge a completed load with the in-memory state that superseded it.
///
/// The loaded file is the **base**, because it is the only source carrying every
/// workspace already on disk. In-memory workspaces are layered on top and win on id
/// collision, because a mutation that bumped the persistence generation is newer than
/// the snapshot the worker read.
///
/// Only ever called under [`SupersededLoadAction::MergeAndPersist`]: this function
/// cannot express a deletion, so applying it when memory is authoritative would
/// resurrect workspaces the user removed.
#[must_use]
pub fn merge_superseded_workspace_load(
    loaded: WorkspacesFile,
    in_memory: WorkspacesFile,
) -> WorkspacesFile {
    let mut merged = loaded;
    for workspace in in_memory.workspaces {
        if let Some(slot) = merged
            .workspaces
            .iter_mut()
            .find(|candidate| candidate.id == workspace.id)
        {
            *slot = workspace;
        } else {
            merged.workspaces.push(workspace);
        }
    }
    merged
}

/// Whether a directory operation on `changed` affects an open tab at `open`.
///
/// Prefix matching, not equality: renaming or deleting a directory must reach
/// every open tab beneath it.
#[must_use]
pub fn directory_operation_affects_open_path(changed: &Path, open: &Path) -> bool {
    open.starts_with(changed)
}

/// Whether a user-confirmed delete may act on the object the dialog named.
///
/// Naming the two outcomes keeps a **safety refusal** distinguishable from a
/// **failure** at the call site: a refusal destroyed nothing and must leave the
/// tree row alone, while a failure attempted the delete and could not finish it.
/// Collapsing them into one `bool` or one `Result` loses that difference, and the
/// difference is what decides whether the delete callback fires.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmedDeleteVerdict {
    /// The name still refers to the confirmed object: the delete may proceed.
    Proceed,
    /// The confirmed object is already gone: destroy nothing, reconcile the row.
    ///
    /// Distinct from a refusal because the user's intent was *satisfied*, not
    /// declined. Collapsing it into `RefuseIdentityChanged` regressed the behavior
    /// this workflow had before the identity recheck existed: `remove_*_if_exists`
    /// returned `Ok` for a vanished target and the row was reconciled, whereas the
    /// refusal leaves a stale row behind and tells the user their delete did not
    /// happen — for an object that is not there.
    ReconcileAlreadyGone,
    /// The name refers to a **different** object, or the confirmed object's identity
    /// was never readable: delete nothing and leave the row alone.
    RefuseIdentityChanged,
}

/// Decide whether a confirmed delete still describes the object the user saw.
///
/// # Why identity rather than the path
///
/// A delete confirmation is **user-paced**, so an unbounded amount of time passes
/// between the dialog naming an object and the answer arriving. The path is only a
/// *name*, and over that window the sidebar's own inline rename, an editor
/// Save As, or an external `mv` can make the name refer to a different object.
/// Acting on the name would then destroy whatever now answers to it — and the
/// confirmed-directory branch is deliberately recursive, so the blast radius is a
/// whole unrelated subtree with no undo.
///
/// Kind substitution alone fails safe, because `remove_dir_all` on a regular file
/// is `ENOTDIR` and `remove_file` on a directory is `EISDIR`. The dangerous case is
/// **same-kind** substitution, and comparing identity is what catches it.
///
/// A missing `expected` is refused rather than treated as "nothing to do": if the
/// object's identity could not be read when the user was asked, there is nothing to
/// prove the name still means what the dialog said, and `remove_*_if_exists` would
/// otherwise delete whatever appeared there afterwards.
///
/// A missing `current` under a known `expected` is a **third** outcome, not a refusal.
/// The confirmed object is gone, so there is nothing to destroy and nothing to protect;
/// refusing there would leave a stale tree row and report a failed delete for an object
/// that is not there, which is what `remove_*_if_exists` correctly avoided before this
/// recheck existed.
///
/// This mirrors the rule the repository already states for the analogous draft
/// orphan-body case, and which the placeholder-cleanup path already follows:
/// record the candidate inode, take the stable write guard, recheck the inode,
/// then delete. Never delete by path alone.
#[must_use]
pub fn confirmed_delete_verdict(
    expected_inode: Option<u64>,
    current_inode: Option<u64>,
) -> ConfirmedDeleteVerdict {
    match (expected_inode, current_inode) {
        (Some(expected), Some(current)) if expected == current => ConfirmedDeleteVerdict::Proceed,
        (Some(_), None) => ConfirmedDeleteVerdict::ReconcileAlreadyGone,
        _ => ConfirmedDeleteVerdict::RefuseIdentityChanged,
    }
}

// ---------------------------------------------------------------------------
// Workspace JSON persistence: plain latest-generation policy.
//
// Relocated from `model/workspace_persistence.rs` by the workspace-tree
// migration. Its only consumers were this workflow — `ui/sidebar/imp.rs` and the
// former `ui/sidebar/workspaces.rs`, which the same migration dissolved into the
// four `execution` roles, so the persistence consumer is now
// `ui/sidebar/persist_execution.rs`. Single-workflow pure policy, and it belongs
// beside the workflow it serves. It lands in `policy.rs` specifically: the
// default mutation scope reaches pure policy through the literal
// `ui/**/policy.rs` convention, so any other file name under `ui/sidebar/`
// would leave the scope, which the mutation-testing capability classifies as a
// coverage regression that blocks the relocation.
//
// This is NOT a journal: no generation is written to the file, there is no
// stale-record cleanup, a failed write leaves the previous file intact, and the
// read-back is an ordinary next-launch load rather than recovery from failure.
// ---------------------------------------------------------------------------

const RETRY_DELAYS: [Duration; 4] = [
    Duration::from_millis(250),
    Duration::from_millis(500),
    Duration::from_secs(1),
    Duration::from_secs(2),
];

/// Typed identity for one requested workspace snapshot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorkspacePersistenceGeneration(u64);

impl WorkspacePersistenceGeneration {
    /// Return the scalar generation for diagnostics and deterministic tests.
    #[must_use]
    pub fn value(self) -> u64 {
        self.0
    }

    fn next(self) -> Self {
        let next = self.0.wrapping_add(1);
        Self(if next == 0 { 1 } else { next })
    }
}

/// User-safe failed terminal retained until a newer durable success.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspacePersistenceFailure {
    /// Generation whose write failed.
    pub generation: WorkspacePersistenceGeneration,
    /// Consecutive failures for the current requested snapshot.
    pub attempts: usize,
    /// Sanitized summary suitable for application feedback.
    pub summary: String,
}

/// Reason a pending generation is allowed to enter the one worker slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspacePersistenceStartReason {
    /// The normal mutation debounce elapsed.
    Debounce,
    /// A bounded automatic retry delay elapsed.
    RetryWakeup,
    /// Window close is flushing the newest state without debounce.
    CloseFlush,
}

/// Effect of applying one matching worker terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspacePersistenceTerminalEffect {
    /// The terminal did not match the current in-flight generation.
    IgnoredStale,
    /// No pending generation remains.
    Settled,
    /// A newer requested generation is ready to start immediately.
    StartNewest,
    /// Retry the current generation after the bounded delay.
    RetryAfter(Duration),
    /// Automatic retries are exhausted; wait for a new mutation or close flush.
    AwaitExplicitRetry,
}

/// Decision used by asynchronous close coordination.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspacePersistenceCloseDecision {
    /// The newest requested generation is already durable.
    Durable,
    /// A save worker or off-GTK membership op must finish before deciding again.
    WaitForInFlight(Option<WorkspacePersistenceGeneration>),
    /// Start the newest requested generation immediately, bypassing debounce.
    StartNow(WorkspacePersistenceGeneration),
}

/// Requested, in-flight, durable, and failed workspace-persistence state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkspacePersistenceState {
    requested: WorkspacePersistenceGeneration,
    durable: WorkspacePersistenceGeneration,
    in_flight: Option<WorkspacePersistenceGeneration>,
    failed: Option<WorkspacePersistenceFailure>,
    in_flight_membership_ops: usize,
}

impl WorkspacePersistenceState {
    /// Record an in-flight off-GTK membership mutation.
    pub fn begin_membership_op(&mut self) {
        self.in_flight_membership_ops = self.in_flight_membership_ops.saturating_add(1);
    }
    /// Record completion or abort of an off-GTK membership mutation.
    pub fn finish_membership_op(&mut self) {
        self.in_flight_membership_ops = self.in_flight_membership_ops.saturating_sub(1);
    }
    /// Count of off-GTK membership operations currently in flight.
    #[must_use]
    pub fn in_flight_membership_ops(&self) -> usize {
        self.in_flight_membership_ops
    }
    /// Advance the newest requested snapshot and wake it independently of old failure state.
    pub fn request_mutation(&mut self) -> WorkspacePersistenceGeneration {
        self.requested = self.requested.next();
        if self
            .failed
            .as_ref()
            .is_some_and(|failure| failure.generation != self.requested)
        {
            self.failed = None;
        }
        self.requested
    }

    /// Start the newest pending generation while preserving non-durable state.
    pub fn start(
        &mut self,
        reason: WorkspacePersistenceStartReason,
    ) -> Option<WorkspacePersistenceGeneration> {
        if self.in_flight.is_some() || self.requested == self.durable {
            return None;
        }
        if self.failed.is_some() && reason == WorkspacePersistenceStartReason::Debounce {
            return None;
        }

        let generation = self.requested;
        self.in_flight = Some(generation);
        Some(generation)
    }

    /// Apply one successful terminal only when it owns the current worker slot.
    pub fn apply_success(
        &mut self,
        generation: WorkspacePersistenceGeneration,
    ) -> WorkspacePersistenceTerminalEffect {
        if self.in_flight != Some(generation) {
            return WorkspacePersistenceTerminalEffect::IgnoredStale;
        }
        self.in_flight = None;
        self.durable = generation;
        self.failed = None;
        if self.requested == self.durable {
            WorkspacePersistenceTerminalEffect::Settled
        } else {
            WorkspacePersistenceTerminalEffect::StartNewest
        }
    }

    /// Apply one failed terminal and choose bounded retry or newest-state progress.
    pub fn apply_failure(
        &mut self,
        generation: WorkspacePersistenceGeneration,
        summary: impl Into<String>,
    ) -> WorkspacePersistenceTerminalEffect {
        if self.in_flight != Some(generation) {
            return WorkspacePersistenceTerminalEffect::IgnoredStale;
        }
        self.in_flight = None;
        if self.requested != generation {
            self.failed = None;
            return WorkspacePersistenceTerminalEffect::StartNewest;
        }

        let attempts = self
            .failed
            .as_ref()
            .filter(|failure| failure.generation == generation)
            .map_or(1, |failure| failure.attempts.saturating_add(1));
        self.failed = Some(WorkspacePersistenceFailure {
            generation,
            attempts,
            summary: summary.into(),
        });
        RETRY_DELAYS
            .get(attempts.saturating_sub(1))
            .copied()
            .map_or(
                WorkspacePersistenceTerminalEffect::AwaitExplicitRetry,
                WorkspacePersistenceTerminalEffect::RetryAfter,
            )
    }

    /// Return whether dirty, in-flight, failed, or retry-waiting work remains.
    #[must_use]
    pub fn has_pending_work(&self) -> bool {
        self.requested != self.durable || self.in_flight.is_some() || self.failed.is_some()
    }

    /// Return whether the current requested generation retains a failed terminal.
    #[must_use]
    pub fn is_failed(&self) -> bool {
        self.failed.is_some()
    }

    /// Return the newest requested generation.
    #[must_use]
    pub fn requested_generation(&self) -> WorkspacePersistenceGeneration {
        self.requested
    }

    /// Return the newest durably accepted generation.
    #[must_use]
    pub fn durable_generation(&self) -> WorkspacePersistenceGeneration {
        self.durable
    }

    /// Return the generation currently occupying the worker slot.
    #[must_use]
    pub fn in_flight_generation(&self) -> Option<WorkspacePersistenceGeneration> {
        self.in_flight
    }

    /// Return the retained current failure, if any.
    #[must_use]
    pub fn failure(&self) -> Option<&WorkspacePersistenceFailure> {
        self.failed.as_ref()
    }

    /// Decide how close should flush the newest requested snapshot.
    #[must_use]
    pub fn close_decision(&self) -> WorkspacePersistenceCloseDecision {
        if let Some(generation) = self.in_flight {
            WorkspacePersistenceCloseDecision::WaitForInFlight(Some(generation))
        } else if self.in_flight_membership_ops > 0 {
            WorkspacePersistenceCloseDecision::WaitForInFlight(None)
        } else if self.requested == self.durable {
            WorkspacePersistenceCloseDecision::Durable
        } else {
            WorkspacePersistenceCloseDecision::StartNow(self.requested)
        }
    }
}

// ---------------------------------------------------------------------------
// Directory-scan flight: plain ownership policy for one workspace dir scan.
//
// Relocated from `model/workspace_scan.rs` into `policy.rs` for the `ui/**/policy.rs`
// mutation scope. GTK payloads and scan ticket/result types remain in `seams.rs`;
// `WorkspaceScanFlight` and `WorkspaceScanFlightMetrics` stay `pub` for `lushtext-ui`
// benchmarks.
// ---------------------------------------------------------------------------

/// Direct scalar ownership evidence for one store flight.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WorkspaceScanFlightMetrics {
    /// Maximum simultaneous active tickets; always at most one.
    pub active_high_water: usize,
    /// Maximum simultaneous pending tickets; always at most one.
    pub pending_high_water: usize,
    /// Tickets that received worker admission.
    pub starts: u64,
    /// Requests that superseded an active ticket.
    pub cancellation_requests: u64,
    /// Pending tickets replaced before admission.
    pub pending_replacements: u64,
    /// Current flights that reached terminal idle state.
    pub terminals: u64,
    /// Late or duplicate completions rejected by ticket identity.
    pub stale_completions: u64,
}

/// One-active plus one-latest policy for a materialized child store.
#[derive(Debug, Default)]
pub struct WorkspaceScanFlight {
    next_scan_generation: ScanGeneration,
    next_target_generation: TargetGeneration,
    active: Option<WorkspaceScanTicket>,
    pending: Option<WorkspaceScanTicket>,
    metrics: WorkspaceScanFlightMetrics,
}

impl WorkspaceScanFlight {
    /// Submit a request and either admit it or replace the sole pending ticket.
    pub fn submit(&mut self, lifetime: u64) -> WorkspaceScanSubmission {
        self.next_scan_generation = self.next_scan_generation.next();
        self.next_target_generation = self.next_target_generation.next();
        let ticket = WorkspaceScanTicket {
            lifetime,
            target_generation: self.next_target_generation,
            scan_generation: self.next_scan_generation,
        };

        let Some(active) = self.active else {
            self.active = Some(ticket);
            self.metrics.starts = self.metrics.starts.saturating_add(1);
            self.metrics.active_high_water = 1;
            return WorkspaceScanSubmission::Start(ticket);
        };

        let replaced_pending = self.pending.replace(ticket).is_some();
        self.metrics.cancellation_requests = self.metrics.cancellation_requests.saturating_add(1);
        self.metrics.pending_high_water = 1;
        if replaced_pending {
            self.metrics.pending_replacements = self.metrics.pending_replacements.saturating_add(1);
        }
        WorkspaceScanSubmission::QueueLatest {
            ticket,
            cancel_active: active,
            replaced_pending,
        }
    }

    /// Return whether `ticket` is the active and latest request for this lifetime.
    #[must_use]
    pub fn is_current(&self, ticket: WorkspaceScanTicket, lifetime: u64) -> bool {
        self.active == Some(ticket)
            && ticket.lifetime == lifetime
            && ticket.target_generation == self.next_target_generation
    }

    /// Release the matching active ticket and hand off only the latest pending one.
    pub fn finish(&mut self, ticket: WorkspaceScanTicket) -> WorkspaceScanFinish {
        if self.active != Some(ticket) {
            self.metrics.stale_completions = self.metrics.stale_completions.saturating_add(1);
            return WorkspaceScanFinish::Stale;
        }

        self.active = None;
        if let Some(latest) = self.pending.take() {
            self.active = Some(latest);
            self.metrics.starts = self.metrics.starts.saturating_add(1);
            WorkspaceScanFinish::StartLatest(latest)
        } else {
            self.metrics.terminals = self.metrics.terminals.saturating_add(1);
            WorkspaceScanFinish::Terminal
        }
    }

    /// Invalidate all ownership when a store or section lifetime ends.
    pub fn cancel_all(&mut self) {
        if self.active.take().is_some() {
            self.metrics.cancellation_requests =
                self.metrics.cancellation_requests.saturating_add(1);
        }
        self.pending = None;
        self.next_target_generation = self.next_target_generation.next();
    }

    /// Return the active ticket without exposing any adapter payload.
    #[must_use]
    pub fn active(&self) -> Option<WorkspaceScanTicket> {
        self.active
    }

    /// Return the sole latest pending ticket, if one exists.
    #[must_use]
    pub fn pending(&self) -> Option<WorkspaceScanTicket> {
        self.pending
    }

    /// Return direct scalar ownership and terminal evidence.
    #[must_use]
    pub fn metrics(&self) -> WorkspaceScanFlightMetrics {
        self.metrics
    }
}

// --- workspace path reveal ---

/// Frame ticks a reveal waits for its row to come to rest before it ends
/// `unsettled`.
///
/// 60: one second at a 60 Hz frame clock. The bin's forwarded request lands one
/// idle after the frame that recorded it and the re-slice one frame after that,
/// so a healthy reveal settles within a handful of ticks; the rest is headroom
/// for a loaded compositor. Reaching the budget is a real finding, never
/// retried.
///
/// Kind: coverage window; 60 frames rounded up to a power of two
/// (`power-of-two-thresholds` D5).
pub const REVEAL_SETTLE_FRAME_BUDGET: u32 = 64;

/// The latest workspace path reveal's observable status.
///
/// Serialized through `as_str` into `window.workspace.reveal_status`; the
/// strings are a documented automation contract.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WorkspaceRevealStatus {
    /// No reveal has been requested in this window.
    #[default]
    None,
    /// A reveal is expanding ancestors, awaiting a scan, or settling.
    Pending,
    /// The row is selected, drawn inside the sidebar viewport, and at rest.
    Revealed,
    /// The path lies under no configured workspace folder.
    NotInWorkspace,
    /// The path's workspace is hidden by the current workspace scope.
    OutsideScope,
    /// A path component does not exist.
    NotFound,
    /// A path component is excluded by the workspace entry visibility rule.
    HiddenByVisibility,
    /// A path component lies past the per-directory entry cap.
    BeyondEntryCap,
    /// A newer reveal replaced this one, or the sidebar was disposed.
    Superseded,
    /// The row did not come to rest within `REVEAL_SETTLE_FRAME_BUDGET`.
    Unsettled,
}

impl WorkspaceRevealStatus {
    /// Stable snapshot and documentation name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Pending => "pending",
            Self::Revealed => "revealed",
            Self::NotInWorkspace => "not-in-workspace",
            Self::OutsideScope => "outside-scope",
            Self::NotFound => "not-found",
            Self::HiddenByVisibility => "hidden-by-visibility",
            Self::BeyondEntryCap => "beyond-entry-cap",
            Self::Superseded => "superseded",
            Self::Unsettled => "unsettled",
        }
    }

    /// Whether this status is one of the typed failures.
    #[must_use]
    pub const fn is_failure(self) -> bool {
        !matches!(self, Self::None | Self::Pending | Self::Revealed)
    }
}

impl From<WorkspaceRevealRefusal> for WorkspaceRevealStatus {
    fn from(refusal: WorkspaceRevealRefusal) -> Self {
        match refusal {
            WorkspaceRevealRefusal::NotInWorkspace => Self::NotInWorkspace,
            WorkspaceRevealRefusal::OutsideScope => Self::OutsideScope,
            WorkspaceRevealRefusal::HiddenByVisibility => Self::HiddenByVisibility,
        }
    }
}

/// Resolve a reveal target to its workspace, folder, and ancestor chain.
///
/// Pure: it reads no filesystem state, so whether each component exists is
/// learned later from the section's own bounded scans. The folder is the
/// deepest configured folder containing the target among workspaces the scope
/// covers (the first such workspace on a tie), so nested folder memberships
/// reveal in the section that shows the row with the shortest chain.
///
/// # Errors
///
/// `NotInWorkspace` for a relative or non-normal path or one under no folder;
/// `OutsideScope` when only out-of-scope workspaces contain it;
/// `HiddenByVisibility` when a component below the folder is not admitted.
pub fn resolve_workspace_reveal(
    workspaces: &WorkspacesFile,
    scope: &WorkspaceScope,
    visibility: &WorkspaceEntryVisibility,
    target: &Path,
) -> Result<WorkspaceRevealPlan, WorkspaceRevealRefusal> {
    let normal = target.is_absolute()
        && target
            .components()
            .all(|component| !matches!(component, Component::CurDir | Component::ParentDir));
    if !normal {
        return Err(WorkspaceRevealRefusal::NotInWorkspace);
    }

    let mut contained = false;
    let mut best: Option<(&WorkspaceId, &Path)> = None;
    for workspace in &workspaces.workspaces {
        let in_scope = match scope {
            WorkspaceScope::All => true,
            WorkspaceScope::Workspace(id) => *id == workspace.id,
        };
        for folder in &workspace.folders {
            if !target.starts_with(&folder.path) {
                continue;
            }
            contained = true;
            let deeper = best.is_none_or(|(_, current)| {
                folder.path.components().count() > current.components().count()
            });
            if in_scope && deeper {
                best = Some((&workspace.id, folder.path.as_path()));
            }
        }
    }
    let Some((workspace_id, folder)) = best else {
        return Err(if contained {
            WorkspaceRevealRefusal::OutsideScope
        } else {
            WorkspaceRevealRefusal::NotInWorkspace
        });
    };

    let relative = target
        .strip_prefix(folder)
        .map_err(|_| WorkspaceRevealRefusal::NotInWorkspace)?;
    let mut ancestors = Vec::new();
    let mut current = folder.to_path_buf();
    for component in relative.components() {
        let name = component.as_os_str();
        if !visibility.admits(name) {
            return Err(WorkspaceRevealRefusal::HiddenByVisibility);
        }
        ancestors.push(current.clone());
        current.push(name);
    }
    Ok(WorkspaceRevealPlan {
        workspace_id: workspace_id.clone(),
        folder: folder.to_path_buf(),
        ancestors,
        target: target.to_path_buf(),
    })
}

impl From<WorkspaceRevealMiss> for WorkspaceRevealStatus {
    fn from(miss: WorkspaceRevealMiss) -> Self {
        match miss {
            WorkspaceRevealMiss::NotFound => Self::NotFound,
            WorkspaceRevealMiss::BeyondEntryCap => Self::BeyondEntryCap,
        }
    }
}

/// Classify a component a completed directory scan did not list.
///
/// `last_kept` is the last entry the scan kept when it truncated the directory,
/// `None` when it listed everything. The bounded scan keeps the first entries in
/// `compare_directory_entries` order, so a missing component that sorts at or
/// before the last kept entry would have been listed had it existed: that is
/// `NotFound` even in a truncated directory. Only one that could sort after it
/// is `BeyondEntryCap`. A component not known to be a directory (the target
/// itself) is checked as either kind.
#[must_use]
pub fn classify_missing_reveal_component(
    missing: &Path,
    known_directory: bool,
    last_kept: Option<(&Path, bool)>,
) -> WorkspaceRevealMiss {
    let Some(last_kept) = last_kept else {
        return WorkspaceRevealMiss::NotFound;
    };
    let kinds: &[bool] = if known_directory {
        &[true]
    } else {
        &[true, false]
    };
    let could_lie_past_cap = kinds.iter().any(|&is_dir| {
        compare_directory_entries((missing, is_dir), last_kept) == Ordering::Greater
    });
    if could_lie_past_cap {
        WorkspaceRevealMiss::BeyondEntryCap
    } else {
        WorkspaceRevealMiss::NotFound
    }
}

/// Pure policy deciding whether `Move to Folder…` may proceed for `facts`.
#[must_use]
pub const fn move_target_disposition(facts: MoveTargetFacts) -> MoveTargetVerdict {
    if matches!(facts.source_scope, MoveSourceScope::TopLevelFolder) {
        return MoveTargetVerdict::Refuse(MoveRefusal::TopLevelFolderCannotMove);
    }
    if matches!(facts.relation, DestinationRelation::SameParent) {
        return MoveTargetVerdict::Refuse(MoveRefusal::SameParentFolder);
    }
    if matches!(facts.relation, DestinationRelation::SelfOrDescendant) {
        return MoveTargetVerdict::Refuse(MoveRefusal::SelfOrDescendantTarget);
    }
    match facts.target_state {
        DestinationTargetState::Occupied => {
            MoveTargetVerdict::Refuse(MoveRefusal::DestinationAlreadyExists)
        }
        DestinationTargetState::FreeCrossDevice => match facts.entry_kind {
            MoveEntryKind::File => MoveTargetVerdict::AllowCrossDeviceFile,
            MoveEntryKind::Directory => {
                MoveTargetVerdict::Refuse(MoveRefusal::CrossDeviceDirectoryUnsupported)
            }
        },
        DestinationTargetState::FreeSameFilesystem => MoveTargetVerdict::AllowSameFilesystem,
    }
}

/// Pure path classification between `source_path` and `destination_dir` (lexical).
#[must_use]
pub fn classify_destination_relation(
    source_path: &Path,
    destination_dir: &Path,
) -> DestinationRelation {
    if source_path
        .parent()
        .is_some_and(|parent| parent == destination_dir)
    {
        DestinationRelation::SameParent
    } else if destination_dir == source_path || destination_dir.starts_with(source_path) {
        DestinationRelation::SelfOrDescendant
    } else {
        DestinationRelation::DistinctFolder
    }
}

#[cfg(test)]
mod directory_budget_tests {
    use super::*;

    #[test]
    fn the_budget_is_the_power_of_two_above_the_larger_floor() {
        assert_eq!(MAIN_SIDEBAR_WORST_RETENTION, 10_000 * (4_112 * 8 + 1_024));
        assert_eq!(
            SIDEBAR_TYPICAL_FLOOR_RETENTION,
            128 * 1024 * (305 * 8 + 1_024)
        );
        let floor = MAIN_SIDEBAR_WORST_RETENTION.max(SIDEBAR_TYPICAL_FLOOR_RETENTION);
        let budget = SIDEBAR_DIRECTORY_RETAINED_BYTES;
        assert!(budget.is_power_of_two() && budget >= floor && budget / 2 < floor);
    }

    #[test]
    fn the_rows_state_counts_and_how_to_reach_the_rest() {
        assert_eq!(
            budget_row_label(12_345, 200_000),
            "Showing 12,345 of 200,000 entries"
        );
        assert_eq!(
            loading_row_label(256, 128 * 1024),
            "Loading entries\u{2026} 256 of 131,072"
        );
        assert!(budget_row_description().contains("Ctrl+O"));
        assert!(!loading_row_description().is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rename_intent_cancels_an_empty_or_unchanged_name() {
        let path = Path::new("/w/notes.md");
        assert_eq!(rename_intent(path, ""), RenameIntent::Cancel);
        assert_eq!(rename_intent(path, "   "), RenameIntent::Cancel);
        assert_eq!(rename_intent(path, "notes.md"), RenameIntent::Cancel);
        // Trimming happens before the unchanged comparison.
        assert_eq!(rename_intent(path, "  notes.md  "), RenameIntent::Cancel);
    }

    #[test]
    fn rename_intent_keeps_the_new_name_in_the_same_directory() {
        assert_eq!(
            rename_intent(Path::new("/w/sub/notes.md"), " final.md "),
            RenameIntent::Rename {
                new_path: PathBuf::from("/w/sub/final.md"),
                new_name: "final.md".to_string(),
            }
        );
    }

    #[test]
    fn rename_intent_refuses_a_name_that_would_leave_the_directory() {
        let path = Path::new("/w/notes.md");
        // A separator would turn a rename into a move.
        assert_eq!(rename_intent(path, "sub/final.md"), RenameIntent::Cancel);
        assert_eq!(rename_intent(path, "/absolute.md"), RenameIntent::Cancel);
        assert_eq!(rename_intent(path, "../escape.md"), RenameIntent::Cancel);
        assert_eq!(rename_intent(path, ".."), RenameIntent::Cancel);
        assert_eq!(rename_intent(path, "."), RenameIntent::Cancel);
        // Trailing separators are refused too, not silently trimmed.
        assert_eq!(rename_intent(path, "final.md/"), RenameIntent::Cancel);
        // A plain sibling name with dots in it is still fine.
        assert_eq!(
            rename_intent(path, "final.tar.gz"),
            RenameIntent::Rename {
                new_path: PathBuf::from("/w/final.tar.gz"),
                new_name: "final.tar.gz".to_string(),
            }
        );
        // A leading dot is a hidden file, not an escape.
        assert_eq!(
            rename_intent(path, ".hidden"),
            RenameIntent::Rename {
                new_path: PathBuf::from("/w/.hidden"),
                new_name: ".hidden".to_string(),
            }
        );
    }

    #[test]
    fn rename_intent_allows_a_case_only_change() {
        // Deliberately not refused: on a case-insensitive filesystem this is a
        // real rename whose destination "exists" only as the same file, and the
        // kernel's RENAME_NOREPLACE answers that for the platform in use.
        assert_eq!(
            rename_intent(Path::new("/w/notes.md"), "Notes.md"),
            RenameIntent::Rename {
                new_path: PathBuf::from("/w/Notes.md"),
                new_name: "Notes.md".to_string(),
            }
        );
    }

    #[test]
    fn rename_intent_of_a_root_like_path_does_not_panic() {
        // `file_name()` is `None` for `/`, so the old name is empty and any typed
        // name is a change.
        assert_eq!(
            rename_intent(Path::new("/"), "anything"),
            RenameIntent::Rename {
                new_path: PathBuf::from("/anything"),
                new_name: "anything".to_string(),
            }
        );
        assert_eq!(rename_intent(Path::new("/"), ""), RenameIntent::Cancel);
    }

    #[test]
    fn destination_collision_names_the_file_the_user_typed() {
        let refusal = WorkspaceRenameRefusal::DestinationExists {
            name: "final.md".to_string(),
        };
        assert_eq!(
            refusal.message(),
            "A file named 'final.md' already exists in this folder"
        );
    }

    #[test]
    fn a_confirmed_rename_owes_no_warning() {
        assert_eq!(
            rename_durability_warning(&RenameDurability::Confirmed, "final.md"),
            None
        );
    }

    #[test]
    fn an_unconfirmed_rename_warns_with_the_new_name() {
        let durability =
            RenameDurability::Unconfirmed(std::io::Error::from(std::io::ErrorKind::Unsupported));
        assert_eq!(
            rename_durability_warning(&durability, "final.md").as_deref(),
            Some("Renamed to 'final.md', but the change is not yet confirmed on disk")
        );
        assert_eq!(
            RENAME_DURABILITY_WARNING_SEVERITY,
            lushtext_services::coordination::notifications::NotificationSeverity::Warning
        );
    }

    #[test]
    fn unique_name_candidates_produce_the_documented_sequence() {
        assert_eq!(unique_name_candidate("New File", 0), "New File");
        assert_eq!(unique_name_candidate("New File", 1), "New File");
        assert_eq!(unique_name_candidate("New File", 2), "New File 2");
        assert_eq!(unique_name_candidate("New File", 17), "New File 17");
        assert_eq!(unique_name_candidate("New Folder", 3), "New Folder 3");
    }

    #[test]
    fn unique_name_attempt_ceiling_is_pinned() {
        assert_eq!(MAX_UNIQUE_NAME_ATTEMPTS, 1_024);
    }

    #[test]
    fn directory_operations_match_open_tabs_by_prefix_not_equality() {
        let dir = Path::new("/w/sub");
        assert!(directory_operation_affects_open_path(dir, dir));
        assert!(directory_operation_affects_open_path(
            dir,
            Path::new("/w/sub/deep/notes.md")
        ));
        assert!(!directory_operation_affects_open_path(
            dir,
            Path::new("/w/other/notes.md")
        ));
        // A sibling whose name merely starts with the same characters must not
        // match: `starts_with` is component-wise, not byte-wise.
        assert!(!directory_operation_affects_open_path(
            dir,
            Path::new("/w/subtle/notes.md")
        ));
    }

    #[test]
    fn a_confirmed_delete_proceeds_only_against_the_identity_the_user_was_shown() {
        assert_eq!(
            confirmed_delete_verdict(Some(42), Some(42)),
            ConfirmedDeleteVerdict::Proceed
        );
    }

    #[test]
    fn a_same_name_different_object_is_refused() {
        // The defect this exists for: between the dialog and the answer, an
        // inline rename, a Save As, or an external `mv` put a different object
        // under the same name. Acting on the name destroys the wrong file, and
        // recursively so for a directory.
        assert_eq!(
            confirmed_delete_verdict(Some(42), Some(43)),
            ConfirmedDeleteVerdict::RefuseIdentityChanged
        );
    }

    #[test]
    fn a_vanished_target_reconciles_the_row_instead_of_reporting_a_refusal() {
        // Not a refusal: the confirmed object is gone, so there is nothing to
        // destroy and nothing to protect. Refusing here regressed the behavior the
        // workflow had before the identity recheck — `remove_*_if_exists` returned
        // `Ok` and the row was reconciled — and told the user their delete failed
        // for an object that is not there.
        assert_eq!(
            confirmed_delete_verdict(Some(42), None),
            ConfirmedDeleteVerdict::ReconcileAlreadyGone
        );
    }

    #[test]
    fn a_vanished_target_is_still_distinguished_from_a_substituted_one() {
        // The pair that must never collapse: both have "the identity we recorded is
        // not there now", and only one of them has something else standing in its
        // place. Only the second may leave the row alone and warn.
        assert_ne!(
            confirmed_delete_verdict(Some(42), None),
            confirmed_delete_verdict(Some(42), Some(43))
        );
    }

    #[test]
    fn an_unreadable_original_identity_is_refused() {
        // Without a recorded identity there is nothing to prove the name still
        // means what the dialog said, so `remove_*_if_exists` must not run and
        // delete whatever appeared there afterwards.
        assert_eq!(
            confirmed_delete_verdict(None, Some(42)),
            ConfirmedDeleteVerdict::RefuseIdentityChanged
        );
        assert_eq!(
            confirmed_delete_verdict(None, None),
            ConfirmedDeleteVerdict::RefuseIdentityChanged
        );
    }

    // --- Workspace JSON persistence (relocated with the module) ---

    #[test]
    fn starting_a_write_does_not_make_it_durable() {
        let mut state = WorkspacePersistenceState::default();
        let generation = state.request_mutation();
        assert_eq!(
            state.start(WorkspacePersistenceStartReason::Debounce),
            Some(generation)
        );
        assert!(state.has_pending_work());
        assert_eq!(
            state.durable_generation(),
            WorkspacePersistenceGeneration::default()
        );
    }

    #[test]
    fn older_success_schedules_the_newest_requested_generation() {
        let mut state = WorkspacePersistenceState::default();
        let older = state.request_mutation();
        assert_eq!(
            state.start(WorkspacePersistenceStartReason::Debounce),
            Some(older)
        );
        let newer = state.request_mutation();
        assert_eq!(
            state.apply_success(older),
            WorkspacePersistenceTerminalEffect::StartNewest
        );
        assert_eq!(state.requested_generation(), newer);
        assert_eq!(
            state.start(WorkspacePersistenceStartReason::Debounce),
            Some(newer)
        );
    }

    #[test]
    fn current_failure_stays_pending_and_uses_bounded_backoff() {
        let mut state = WorkspacePersistenceState::default();
        let generation = state.request_mutation();
        for expected_delay in RETRY_DELAYS {
            assert_eq!(
                state.start(if state.failure().is_some() {
                    WorkspacePersistenceStartReason::RetryWakeup
                } else {
                    WorkspacePersistenceStartReason::Debounce
                }),
                Some(generation)
            );
            assert_eq!(
                state.apply_failure(generation, "Workspace changes could not be saved."),
                WorkspacePersistenceTerminalEffect::RetryAfter(expected_delay)
            );
            assert!(state.has_pending_work());
            assert!(state.is_failed());
            assert_eq!(state.start(WorkspacePersistenceStartReason::Debounce), None);
        }

        assert_eq!(
            state.start(WorkspacePersistenceStartReason::RetryWakeup),
            Some(generation)
        );
        assert_eq!(
            state.apply_failure(generation, "Workspace changes could not be saved."),
            WorkspacePersistenceTerminalEffect::AwaitExplicitRetry
        );
        assert_eq!(state.failure().map(|failure| failure.attempts), Some(5));
    }

    #[test]
    fn newer_mutation_wakes_progress_after_an_older_failure() {
        let mut state = WorkspacePersistenceState::default();
        let failed = state.request_mutation();
        state.start(WorkspacePersistenceStartReason::Debounce);
        state.apply_failure(failed, "failed");
        let newest = state.request_mutation();
        assert!(!state.is_failed());
        assert_eq!(
            state.start(WorkspacePersistenceStartReason::Debounce),
            Some(newest)
        );
    }

    #[test]
    fn close_bypasses_debounce_and_waits_for_inflight_work() {
        let mut state = WorkspacePersistenceState::default();
        let generation = state.request_mutation();
        assert_eq!(
            state.close_decision(),
            WorkspacePersistenceCloseDecision::StartNow(generation)
        );
        state.start(WorkspacePersistenceStartReason::CloseFlush);
        assert_eq!(
            state.close_decision(),
            WorkspacePersistenceCloseDecision::WaitForInFlight(Some(generation))
        );
        state.apply_success(generation);
        assert_eq!(
            state.close_decision(),
            WorkspacePersistenceCloseDecision::Durable
        );
    }

    #[test]
    fn close_waits_while_membership_op_is_in_flight_even_before_mutation() {
        let mut state = WorkspacePersistenceState::default();
        assert_eq!(state.in_flight_membership_ops(), 0);
        state.begin_membership_op();
        assert_eq!(state.in_flight_membership_ops(), 1);
        assert_eq!(
            state.close_decision(),
            WorkspacePersistenceCloseDecision::WaitForInFlight(None)
        );

        // Concurrent membership op increments independently and keeps blocking until the last finishes.
        state.begin_membership_op();
        assert_eq!(state.in_flight_membership_ops(), 2);
        state.finish_membership_op();
        assert_eq!(state.in_flight_membership_ops(), 1);
        assert_eq!(
            state.close_decision(),
            WorkspacePersistenceCloseDecision::WaitForInFlight(None)
        );

        let generation = state.request_mutation();
        assert_eq!(
            state.close_decision(),
            WorkspacePersistenceCloseDecision::WaitForInFlight(None),
            "pending membership op must finish before close flushes"
        );
        state.finish_membership_op();
        assert_eq!(state.in_flight_membership_ops(), 0);
        assert_eq!(
            state.close_decision(),
            WorkspacePersistenceCloseDecision::StartNow(generation)
        );

        // Extra finish saturates safely at zero.
        state.finish_membership_op();
        assert_eq!(state.in_flight_membership_ops(), 0);
    }

    #[test]
    fn stale_terminals_cannot_mutate_current_state() {
        let mut state = WorkspacePersistenceState::default();
        let generation = state.request_mutation();
        state.start(WorkspacePersistenceStartReason::Debounce);
        let stale = WorkspacePersistenceGeneration(generation.value().saturating_add(1));
        assert_eq!(
            state.apply_success(stale),
            WorkspacePersistenceTerminalEffect::IgnoredStale
        );
        assert_eq!(state.in_flight_generation(), Some(generation));
    }

    // --- Directory-scan flight (relocated with the module) ---

    #[test]
    fn rapid_submissions_keep_one_active_and_only_the_latest_pending_ticket() {
        let mut flight = WorkspaceScanFlight::default();
        let WorkspaceScanSubmission::Start(first) = flight.submit(7) else {
            panic!("first request should start");
        };
        let WorkspaceScanSubmission::QueueLatest { ticket: second, .. } = flight.submit(7) else {
            panic!("second request should wait");
        };
        let WorkspaceScanSubmission::QueueLatest {
            ticket: latest,
            cancel_active,
            replaced_pending,
        } = flight.submit(7)
        else {
            panic!("latest request should replace pending work");
        };

        assert_eq!(cancel_active, first);
        assert!(replaced_pending);
        assert_eq!(flight.active(), Some(first));
        assert_eq!(flight.pending(), Some(latest));
        assert_ne!(second, latest);
        assert_eq!(flight.metrics().active_high_water, 1);
        assert_eq!(flight.metrics().pending_high_water, 1);
        assert_eq!(flight.metrics().pending_replacements, 1);
    }

    #[test]
    fn active_completion_starts_latest_and_only_current_ticket_reaches_terminal() {
        let mut flight = WorkspaceScanFlight::default();
        let WorkspaceScanSubmission::Start(first) = flight.submit(3) else {
            panic!("first request should start");
        };
        let WorkspaceScanSubmission::QueueLatest { ticket: latest, .. } = flight.submit(3) else {
            panic!("latest request should wait");
        };

        assert!(!flight.is_current(first, 3));
        assert_eq!(
            flight.finish(first),
            WorkspaceScanFinish::StartLatest(latest)
        );
        assert!(flight.is_current(latest, 3));
        assert_eq!(flight.finish(first), WorkspaceScanFinish::Stale);
        assert_eq!(flight.finish(latest), WorkspaceScanFinish::Terminal);
        assert_eq!(flight.metrics().starts, 2);
        assert_eq!(flight.metrics().terminals, 1);
        assert_eq!(flight.metrics().stale_completions, 1);
    }

    #[test]
    fn lifetime_change_and_cancel_all_fail_closed() {
        let mut flight = WorkspaceScanFlight::default();
        let WorkspaceScanSubmission::Start(ticket) = flight.submit(11) else {
            panic!("first request should start");
        };

        assert!(!flight.is_current(ticket, 12));
        flight.cancel_all();

        assert_eq!(flight.active(), None);
        assert_eq!(flight.pending(), None);
        assert_eq!(flight.finish(ticket), WorkspaceScanFinish::Stale);
    }

    // --- Triage of the seven inherited persistence survivors (slot 5b) ---
    //
    // These seven field/operator mutants survived at the module's previous home in
    // `model/workspace_persistence.rs` and were carried here unchanged by the
    // relocation, so they are baseline rather than regressions. The relocation put
    // them in a file this change owns, and the mutation-testing capability requires
    // the owning change to triage rather than pass them on again. Each survived
    // because an existing assertion was satisfied by the mutant's own value — the
    // classic weak-assertion shape — so the fix is step two of the documented
    // order: tighten the tests, no production change and no exclusion.

    #[test]
    fn a_generation_reports_its_own_ordinal_rather_than_a_constant() {
        // `value()` was only ever asserted against another `value()` or against a
        // freshly defaulted generation, both of which a constant satisfies.
        let mut state = WorkspacePersistenceState::default();
        assert_eq!(state.request_mutation().value(), 1);
        assert_eq!(state.request_mutation().value(), 2);
        assert_eq!(state.request_mutation().value(), 3);
        assert_eq!(
            WorkspacePersistenceGeneration::default().value(),
            0,
            "a default generation is the zeroth, not the first"
        );
    }

    #[test]
    fn a_busy_worker_refuses_a_second_start_even_with_newer_work_pending() {
        // Kills `in_flight.is_some() || requested == durable` -> `&&`: with the
        // conjunction, a state that is BOTH busy and newly dirty would start a
        // second concurrent write of the same file.
        let mut state = WorkspacePersistenceState::default();
        let first = state.request_mutation();
        assert_eq!(
            state.start(WorkspacePersistenceStartReason::Debounce),
            Some(first)
        );
        state.request_mutation();
        assert_eq!(
            state.start(WorkspacePersistenceStartReason::Debounce),
            None,
            "a write already occupies the worker slot"
        );
    }

    #[test]
    fn a_settled_state_reports_no_pending_work() {
        // Kills `has_pending_work -> true` and the `!=` -> `==` inversion: a freshly
        // defaulted state has requested == durable and no in-flight or failed work.
        assert!(!WorkspacePersistenceState::default().has_pending_work());
    }

    #[test]
    fn dirty_work_alone_is_pending_work_without_a_failure_or_a_worker() {
        // Kills both `||` -> `&&` mutations in `has_pending_work`: with either
        // conjunction, a merely-dirty state reports settled and the close flush
        // would let the window close over an unwritten workspace list.
        let mut state = WorkspacePersistenceState::default();
        state.request_mutation();
        assert!(state.in_flight_generation().is_none());
        assert!(!state.is_failed());
        assert!(
            state.has_pending_work(),
            "a requested generation that is not durable is pending work on its own"
        );
    }

    #[test]
    fn the_durable_generation_advances_past_the_default_on_success() {
        // Kills `durable_generation -> Default::default()`: the only prior
        // assertion compared it against a defaulted generation, which the mutant
        // returns verbatim.
        let mut state = WorkspacePersistenceState::default();
        let generation = state.request_mutation();
        assert_eq!(
            state.start(WorkspacePersistenceStartReason::Debounce),
            Some(generation)
        );
        state.apply_success(generation);
        assert_eq!(state.durable_generation().value(), 1);
        assert_ne!(
            state.durable_generation(),
            WorkspacePersistenceGeneration::default()
        );
    }

    #[test]
    fn an_in_flight_write_and_a_recorded_failure_are_mutually_exclusive_and_both_imply_dirt() {
        // Documents the invariant that makes the last `||` in `has_pending_work`
        // defensive rather than live, and which is why the mutation replacing it
        // with `&&` is *equivalent* rather than a coverage gap (see the narrow
        // `exclude_re` entry in `.cargo/mutants.toml`).
        //
        // No test can kill that mutant, because `a || b || c` and `a || (b && c)`
        // differ only when `a` is false and exactly one of `b`/`c` is true — and
        // both of those states are unreachable. This test fails if a future change
        // makes either reachable, which is the protection the exclusion needs.
        let mut state = WorkspacePersistenceState::default();
        let generation = state.request_mutation();
        assert_eq!(
            state.start(WorkspacePersistenceStartReason::Debounce),
            Some(generation)
        );

        // In flight: `failed` is clear, and the state is dirty.
        assert!(state.in_flight_generation().is_some());
        assert!(
            !state.is_failed(),
            "a started write clears any prior failure"
        );
        assert_ne!(
            state.requested_generation(),
            state.durable_generation(),
            "an in-flight write always implies requested != durable"
        );

        // Failed: `in_flight` is cleared before `failed` is recorded, and the
        // state is still dirty because the write never became durable.
        state.apply_failure(generation, "disk full");
        assert!(
            state.in_flight_generation().is_none(),
            "a terminal clears the worker slot before recording the failure"
        );
        assert!(state.is_failed());
        assert_ne!(
            state.requested_generation(),
            state.durable_generation(),
            "a recorded failure always implies requested != durable"
        );

        // Success is the only path that advances `durable`, and it clears both.
        let retry = state.request_mutation();
        assert_eq!(
            state.start(WorkspacePersistenceStartReason::RetryWakeup),
            Some(retry)
        );
        state.apply_success(retry);
        assert!(state.in_flight_generation().is_none());
        assert!(!state.is_failed());
        assert_eq!(state.requested_generation(), state.durable_generation());
        assert!(!state.has_pending_work());
    }

    #[test]
    fn scope_kind_names_are_the_documented_protocol_tokens() {
        // These two strings are a documented automation contract (`workspace.scope_kind`),
        // not user-facing text. Extracting this out of the automation adapter is what
        // stopped the evidence surface and the exported snapshot from matching over the
        // same enum twice; asserting the literals is what stops the surviving value from
        // drifting on both sides at once.
        use lushtext_model::workspace::{WorkspaceId, WorkspaceScope};

        assert_eq!(
            workspace_scope_kind_name(&WorkspaceScope::All),
            "all",
            "the unscoped kind is the literal `all`"
        );
        assert_eq!(
            workspace_scope_kind_name(&WorkspaceScope::Workspace(WorkspaceId::new("ws-1"))),
            "workspace",
            "a scoped kind is the literal `workspace`, independent of which workspace"
        );
        // Different workspaces share one kind token: the id travels in its own field.
        assert_eq!(
            workspace_scope_kind_name(&WorkspaceScope::Workspace(WorkspaceId::new("other"))),
            workspace_scope_kind_name(&WorkspaceScope::Workspace(WorkspaceId::new("ws-1")))
        );
    }

    // --- Superseded workspace load ---

    fn workspaces(names: &[&str]) -> WorkspacesFile {
        use lushtext_model::workspace::{WorkspaceConfig, WorkspaceId, WorkspacesFile};
        let mut file = WorkspacesFile::default();
        for name in names {
            file.workspaces.push(WorkspaceConfig::with_one_folder(
                WorkspaceId::new(*name),
                *name,
                PathBuf::from(format!("/w/{name}")),
            ));
        }
        file
    }

    fn names(file: &WorkspacesFile) -> Vec<String> {
        let mut names: Vec<String> = file
            .workspaces
            .iter()
            .map(|workspace| workspace.name.clone())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_superseded_load_merges_only_before_the_first_adoption() {
        assert_eq!(
            superseded_load_action(false),
            SupersededLoadAction::MergeAndPersist
        );
        assert_eq!(
            superseded_load_action(true),
            SupersededLoadAction::KeepMemory
        );
    }

    #[test]
    fn merging_before_the_first_load_keeps_both_the_stored_list_and_the_new_workspace() {
        // The catastrophic case: memory is one mutation on top of the *empty* initial
        // file, and the already-scheduled write would otherwise commit that alone,
        // destroying every stored workspace.
        let merged = merge_superseded_workspace_load(
            workspaces(&["one", "two", "three"]),
            workspaces(&["created-during-load"]),
        );
        assert_eq!(
            names(&merged),
            vec!["created-during-load", "one", "three", "two"]
        );
    }

    #[test]
    fn a_newer_in_memory_workspace_wins_on_id_collision() {
        use lushtext_model::workspace::{WorkspaceConfig, WorkspaceId};
        let mut in_memory = workspaces(&["one"]);
        in_memory.workspaces[0] = WorkspaceConfig::with_one_folder(
            WorkspaceId::new("one"),
            "renamed",
            PathBuf::from("/w/one"),
        );

        let merged = merge_superseded_workspace_load(workspaces(&["one", "two"]), in_memory);

        assert_eq!(names(&merged), vec!["renamed", "two"]);
        assert_eq!(
            merged.workspaces.len(),
            2,
            "a collision replaces rather than duplicates"
        );
    }

    #[test]
    fn merging_cannot_express_a_deletion_which_is_why_it_is_gated() {
        // This is the bug the pass-2 audit's fix introduced and this test pins: merge
        // has no way to represent "the user removed this", so applying it once memory
        // is authoritative resurrects a deleted workspace. `superseded_load_action`
        // returning `KeepMemory` after the first adoption is what prevents that, and
        // this asserts the hazard is real rather than theoretical.
        let merged =
            merge_superseded_workspace_load(workspaces(&["one", "two"]), workspaces(&["one"]));
        assert_eq!(
            names(&merged),
            vec!["one", "two"],
            "the merge resurrects `two`, which is correct only before the first adoption"
        );
    }

    // --- workspace path reveal ---

    fn reveal_workspaces() -> WorkspacesFile {
        use lushtext_model::workspace::WorkspaceConfig;
        let mut file = WorkspacesFile::default();
        file.workspaces.push(WorkspaceConfig::with_one_folder(
            WorkspaceId::new("a"),
            "a",
            PathBuf::from("/w/a"),
        ));
        file.workspaces.push(WorkspaceConfig::with_one_folder(
            WorkspaceId::new("b"),
            "b",
            PathBuf::from("/w/b"),
        ));
        file
    }

    fn hidden_off() -> WorkspaceEntryVisibility {
        WorkspaceEntryVisibility::new(false, [".git"])
    }

    #[test]
    fn reveal_resolves_the_folder_and_every_ancestor_in_order() {
        let plan = resolve_workspace_reveal(
            &reveal_workspaces(),
            &WorkspaceScope::All,
            &hidden_off(),
            Path::new("/w/b/x/y/file.txt"),
        )
        .expect("resolves");
        assert_eq!(plan.workspace_id, WorkspaceId::new("b"));
        assert_eq!(plan.folder, PathBuf::from("/w/b"));
        assert_eq!(
            plan.ancestors,
            vec![
                PathBuf::from("/w/b"),
                PathBuf::from("/w/b/x"),
                PathBuf::from("/w/b/x/y")
            ]
        );
        assert_eq!(plan.depth(), 3);
    }

    #[test]
    fn revealing_a_folder_itself_needs_no_expansion() {
        let plan = resolve_workspace_reveal(
            &reveal_workspaces(),
            &WorkspaceScope::All,
            &hidden_off(),
            Path::new("/w/a"),
        )
        .expect("resolves");
        assert!(plan.ancestors.is_empty());
        assert_eq!(plan.depth(), 0);
    }

    #[test]
    fn reveal_refuses_paths_outside_every_folder() {
        for target in [
            "/elsewhere/file",
            "/w/ab/file",
            "relative/file",
            "/w/a/../b/file",
        ] {
            assert_eq!(
                resolve_workspace_reveal(
                    &reveal_workspaces(),
                    &WorkspaceScope::All,
                    &hidden_off(),
                    Path::new(target),
                ),
                Err(WorkspaceRevealRefusal::NotInWorkspace),
                "{target}"
            );
        }
    }

    #[test]
    fn reveal_refuses_a_workspace_the_scope_hides() {
        assert_eq!(
            resolve_workspace_reveal(
                &reveal_workspaces(),
                &WorkspaceScope::Workspace(WorkspaceId::new("a")),
                &hidden_off(),
                Path::new("/w/b/file"),
            ),
            Err(WorkspaceRevealRefusal::OutsideScope)
        );
    }

    #[test]
    fn reveal_refuses_hidden_and_excluded_components_but_not_the_folder_name() {
        let mut file = WorkspacesFile::default();
        file.workspaces
            .push(lushtext_model::workspace::WorkspaceConfig::with_one_folder(
                WorkspaceId::new("dot"),
                "dot",
                PathBuf::from("/w/.config"),
            ));
        // A configured folder is always visible as a root, dot-named or not.
        assert!(
            resolve_workspace_reveal(
                &file,
                &WorkspaceScope::All,
                &hidden_off(),
                Path::new("/w/.config/app.toml")
            )
            .is_ok()
        );
        for target in ["/w/a/.secret/file", "/w/a/.git", "/w/a/sub/.env"] {
            assert_eq!(
                resolve_workspace_reveal(
                    &reveal_workspaces(),
                    &WorkspaceScope::All,
                    &hidden_off(),
                    Path::new(target),
                ),
                Err(WorkspaceRevealRefusal::HiddenByVisibility),
                "{target}"
            );
        }
        // Hidden files on admits dot-names but still not excluded names.
        let shown = WorkspaceEntryVisibility::new(true, [".git"]);
        assert!(
            resolve_workspace_reveal(
                &reveal_workspaces(),
                &WorkspaceScope::All,
                &shown,
                Path::new("/w/a/.secret/file")
            )
            .is_ok()
        );
        assert_eq!(
            resolve_workspace_reveal(
                &reveal_workspaces(),
                &WorkspaceScope::All,
                &shown,
                Path::new("/w/a/.git/config")
            ),
            Err(WorkspaceRevealRefusal::HiddenByVisibility)
        );
    }

    #[test]
    fn reveal_prefers_the_deepest_in_scope_folder() {
        let mut file = reveal_workspaces();
        file.workspaces
            .push(lushtext_model::workspace::WorkspaceConfig::with_one_folder(
                WorkspaceId::new("nested"),
                "nested",
                PathBuf::from("/w/a/deep"),
            ));
        let plan = resolve_workspace_reveal(
            &file,
            &WorkspaceScope::All,
            &hidden_off(),
            Path::new("/w/a/deep/file"),
        )
        .expect("resolves");
        assert_eq!(plan.workspace_id, WorkspaceId::new("nested"));
        assert_eq!(plan.ancestors, vec![PathBuf::from("/w/a/deep")]);
        // Scoped to the outer workspace, the outer folder wins.
        let plan = resolve_workspace_reveal(
            &file,
            &WorkspaceScope::Workspace(WorkspaceId::new("a")),
            &hidden_off(),
            Path::new("/w/a/deep/file"),
        )
        .expect("resolves");
        assert_eq!(plan.workspace_id, WorkspaceId::new("a"));
        assert_eq!(plan.depth(), 2);
    }

    #[test]
    fn reveal_status_names_are_the_documented_contract() {
        let names: Vec<&str> = [
            WorkspaceRevealStatus::None,
            WorkspaceRevealStatus::Pending,
            WorkspaceRevealStatus::Revealed,
            WorkspaceRevealStatus::NotInWorkspace,
            WorkspaceRevealStatus::OutsideScope,
            WorkspaceRevealStatus::NotFound,
            WorkspaceRevealStatus::HiddenByVisibility,
            WorkspaceRevealStatus::BeyondEntryCap,
            WorkspaceRevealStatus::Superseded,
            WorkspaceRevealStatus::Unsettled,
        ]
        .into_iter()
        .map(WorkspaceRevealStatus::as_str)
        .collect();
        assert_eq!(
            names,
            [
                "none",
                "pending",
                "revealed",
                "not-in-workspace",
                "outside-scope",
                "not-found",
                "hidden-by-visibility",
                "beyond-entry-cap",
                "superseded",
                "unsettled"
            ]
        );
        assert!(!WorkspaceRevealStatus::None.is_failure());
        assert!(!WorkspaceRevealStatus::Pending.is_failure());
        assert!(!WorkspaceRevealStatus::Revealed.is_failure());
        assert!(WorkspaceRevealStatus::Unsettled.is_failure());
        assert!(WorkspaceRevealStatus::Superseded.is_failure());
        assert_eq!(REVEAL_SETTLE_FRAME_BUDGET, 64);
    }

    #[test]
    fn a_missing_component_in_a_complete_listing_is_not_found() {
        assert_eq!(
            classify_missing_reveal_component(Path::new("/d/zzz"), false, None),
            WorkspaceRevealMiss::NotFound
        );
    }

    #[test]
    fn a_missing_component_sorting_past_the_last_kept_entry_is_beyond_the_cap() {
        let last = (Path::new("/d/row-09999.txt"), false);
        assert_eq!(
            classify_missing_reveal_component(Path::new("/d/row-10040.txt"), false, Some(last)),
            WorkspaceRevealMiss::BeyondEntryCap
        );
        // It would have been kept had it existed.
        assert_eq!(
            classify_missing_reveal_component(Path::new("/d/row-00001.txt"), false, Some(last)),
            WorkspaceRevealMiss::NotFound
        );
        // A directory sorts before every file, so a missing directory never
        // lies past a file.
        assert_eq!(
            classify_missing_reveal_component(Path::new("/d/zzz"), true, Some(last)),
            WorkspaceRevealMiss::NotFound
        );
        // Unknown kind: as a file it could lie past the cap.
        assert_eq!(
            classify_missing_reveal_component(Path::new("/d/zzz"), false, Some(last)),
            WorkspaceRevealMiss::BeyondEntryCap
        );
    }

    proptest::proptest! {
        #[test]
        fn reveal_ancestor_chain_always_lies_inside_the_chosen_folder(
            folder in proptest::collection::vec("[a-z]{1,6}", 1..4),
            relative in proptest::collection::vec("[a-z][a-z0-9.]{0,6}", 0..6),
        ) {
            let folder_path: PathBuf = std::iter::once("/".to_string()).chain(folder).collect();
            let target: PathBuf = relative.iter().fold(folder_path.clone(), |path, part| path.join(part));
            let mut file = WorkspacesFile::default();
            file.workspaces.push(lushtext_model::workspace::WorkspaceConfig::with_one_folder(
                WorkspaceId::new("p"),
                "p",
                folder_path.clone(),
            ));
            let plan = resolve_workspace_reveal(
                &file,
                &WorkspaceScope::All,
                &WorkspaceEntryVisibility::new(true, Vec::<String>::new()),
                &target,
            ).expect("every generated target lies under the folder");
            proptest::prop_assert_eq!(&plan.folder, &folder_path);
            proptest::prop_assert_eq!(plan.ancestors.len(), relative.len());
            for (index, ancestor) in plan.ancestors.iter().enumerate() {
                proptest::prop_assert!(ancestor.starts_with(&plan.folder));
                proptest::prop_assert!(target.starts_with(ancestor) && ancestor != &target);
                proptest::prop_assert_eq!(ancestor.components().count(), folder_path.components().count() + index);
            }
        }
    }

    #[test]
    fn materialization_disposition_matches_exhaustive_truth_table() {
        // Every combination of (store_is_alive, lifetime_is_current, path_retired, already_materialized)
        // in 2^4 = 16 states, verified against an explicit reference table.
        let expected: [(MaterializationFacts, MaterializationDisposition); 16] = [
            // store_is_alive = false -> always DiscardProbe
            (
                MaterializationFacts {
                    store_is_alive: false,
                    lifetime_is_current: false,
                    path_retired: false,
                    already_materialized: false,
                },
                MaterializationDisposition::DiscardProbe,
            ),
            (
                MaterializationFacts {
                    store_is_alive: false,
                    lifetime_is_current: false,
                    path_retired: false,
                    already_materialized: true,
                },
                MaterializationDisposition::DiscardProbe,
            ),
            (
                MaterializationFacts {
                    store_is_alive: false,
                    lifetime_is_current: false,
                    path_retired: true,
                    already_materialized: false,
                },
                MaterializationDisposition::DiscardProbe,
            ),
            (
                MaterializationFacts {
                    store_is_alive: false,
                    lifetime_is_current: false,
                    path_retired: true,
                    already_materialized: true,
                },
                MaterializationDisposition::DiscardProbe,
            ),
            (
                MaterializationFacts {
                    store_is_alive: false,
                    lifetime_is_current: true,
                    path_retired: false,
                    already_materialized: false,
                },
                MaterializationDisposition::DiscardProbe,
            ),
            (
                MaterializationFacts {
                    store_is_alive: false,
                    lifetime_is_current: true,
                    path_retired: false,
                    already_materialized: true,
                },
                MaterializationDisposition::DiscardProbe,
            ),
            (
                MaterializationFacts {
                    store_is_alive: false,
                    lifetime_is_current: true,
                    path_retired: true,
                    already_materialized: false,
                },
                MaterializationDisposition::DiscardProbe,
            ),
            (
                MaterializationFacts {
                    store_is_alive: false,
                    lifetime_is_current: true,
                    path_retired: true,
                    already_materialized: true,
                },
                MaterializationDisposition::DiscardProbe,
            ),
            // store_is_alive = true, lifetime_is_current = false -> always Retired
            (
                MaterializationFacts {
                    store_is_alive: true,
                    lifetime_is_current: false,
                    path_retired: false,
                    already_materialized: false,
                },
                MaterializationDisposition::Retired,
            ),
            (
                MaterializationFacts {
                    store_is_alive: true,
                    lifetime_is_current: false,
                    path_retired: false,
                    already_materialized: true,
                },
                MaterializationDisposition::Retired,
            ),
            (
                MaterializationFacts {
                    store_is_alive: true,
                    lifetime_is_current: false,
                    path_retired: true,
                    already_materialized: false,
                },
                MaterializationDisposition::Retired,
            ),
            (
                MaterializationFacts {
                    store_is_alive: true,
                    lifetime_is_current: false,
                    path_retired: true,
                    already_materialized: true,
                },
                MaterializationDisposition::Retired,
            ),
            // store_is_alive = true, lifetime_is_current = true, path_retired = true -> Retired
            (
                MaterializationFacts {
                    store_is_alive: true,
                    lifetime_is_current: true,
                    path_retired: true,
                    already_materialized: false,
                },
                MaterializationDisposition::Retired,
            ),
            (
                MaterializationFacts {
                    store_is_alive: true,
                    lifetime_is_current: true,
                    path_retired: true,
                    already_materialized: true,
                },
                MaterializationDisposition::Retired,
            ),
            // Live, current, not retired: AlreadyMaterialized vs Materialize
            (
                MaterializationFacts {
                    store_is_alive: true,
                    lifetime_is_current: true,
                    path_retired: false,
                    already_materialized: true,
                },
                MaterializationDisposition::AlreadyMaterialized,
            ),
            (
                MaterializationFacts {
                    store_is_alive: true,
                    lifetime_is_current: true,
                    path_retired: false,
                    already_materialized: false,
                },
                MaterializationDisposition::Materialize,
            ),
        ];

        for (index, (facts, want)) in expected.iter().enumerate() {
            assert_eq!(
                materialization_disposition(*facts),
                *want,
                "case {index}: {facts:?}"
            );
        }
        assert_eq!(expected.len(), 16);
    }

    #[test]
    fn materialization_drain_step_bounds_every_boundary() {
        assert_eq!(MATERIALIZATION_DRAIN_BATCH, 256);
        let n = 256usize;
        assert_eq!(
            materialization_drain_step(0),
            MaterializationDrainStep {
                take: 0,
                rearm: false
            }
        );
        assert_eq!(
            materialization_drain_step(1),
            MaterializationDrainStep {
                take: 1,
                rearm: false
            }
        );
        assert_eq!(
            materialization_drain_step(n - 1),
            MaterializationDrainStep {
                take: 255,
                rearm: false
            }
        );
        assert_eq!(
            materialization_drain_step(n),
            MaterializationDrainStep {
                take: 256,
                rearm: false
            }
        );
        assert_eq!(
            materialization_drain_step(n + 1),
            MaterializationDrainStep {
                take: 256,
                rearm: true
            }
        );
        assert_eq!(
            materialization_drain_step(3 * n),
            MaterializationDrainStep {
                take: 256,
                rearm: true
            }
        );
    }

    #[test]
    fn move_target_disposition_enforces_root_cycle_collision_and_exdev_rules() {
        let base = MoveTargetFacts {
            source_scope: MoveSourceScope::NestedWorkspaceItem,
            entry_kind: MoveEntryKind::File,
            relation: DestinationRelation::DistinctFolder,
            target_state: DestinationTargetState::FreeSameFilesystem,
        };
        assert_eq!(
            move_target_disposition(base),
            MoveTargetVerdict::AllowSameFilesystem
        );
        assert_eq!(
            move_target_disposition(MoveTargetFacts {
                target_state: DestinationTargetState::FreeCrossDevice,
                ..base
            }),
            MoveTargetVerdict::AllowCrossDeviceFile
        );
        assert_eq!(
            move_target_disposition(MoveTargetFacts {
                entry_kind: MoveEntryKind::Directory,
                target_state: DestinationTargetState::FreeCrossDevice,
                ..base
            }),
            MoveTargetVerdict::Refuse(MoveRefusal::CrossDeviceDirectoryUnsupported)
        );
        assert_eq!(
            move_target_disposition(MoveTargetFacts {
                source_scope: MoveSourceScope::TopLevelFolder,
                ..base
            }),
            MoveTargetVerdict::Refuse(MoveRefusal::TopLevelFolderCannotMove)
        );
        assert_eq!(
            move_target_disposition(MoveTargetFacts {
                relation: DestinationRelation::SameParent,
                ..base
            }),
            MoveTargetVerdict::Refuse(MoveRefusal::SameParentFolder)
        );
        assert_eq!(
            move_target_disposition(MoveTargetFacts {
                entry_kind: MoveEntryKind::Directory,
                relation: DestinationRelation::SelfOrDescendant,
                ..base
            }),
            MoveTargetVerdict::Refuse(MoveRefusal::SelfOrDescendantTarget)
        );
        assert_eq!(
            move_target_disposition(MoveTargetFacts {
                target_state: DestinationTargetState::Occupied,
                ..base
            }),
            MoveTargetVerdict::Refuse(MoveRefusal::DestinationAlreadyExists)
        );
    }

    #[test]
    fn classify_destination_relation_detects_same_parent_and_descendant_cycles() {
        let src_dir = Path::new("/ws/alpha/sub");
        assert_eq!(
            classify_destination_relation(src_dir, Path::new("/ws/alpha")),
            DestinationRelation::SameParent
        );
        assert_eq!(
            classify_destination_relation(src_dir, src_dir),
            DestinationRelation::SelfOrDescendant
        );
        assert_eq!(
            classify_destination_relation(src_dir, Path::new("/ws/alpha/sub/deep")),
            DestinationRelation::SelfOrDescendant
        );
        assert_eq!(
            classify_destination_relation(src_dir, Path::new("/ws/alpha/sub-other")),
            DestinationRelation::DistinctFolder
        );
    }
}
