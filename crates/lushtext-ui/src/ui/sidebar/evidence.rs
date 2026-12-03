// SPDX-License-Identifier: GPL-3.0-or-later

//! The workspace tree workflow's one typed evidence surface.
//!
//! # Role
//!
//! This is the **evidence** role, at the workflow's canonical role home. It is the
//! single source of this workflow's observable state: widget tests read it, and the
//! `window.workspace` automation snapshot projects from it, so the workflow and the
//! exported contract share one derivation.
//!
//! # No materialization — the reason this surface exists at all
//!
//! Reading evidence MUST NOT make the toolkit do work. This workflow is the hazard
//! that rule was written for, because its model is a lazily materialized
//! `GtkTreeListModel`: several innocuous-looking accessors *create* state.
//!
//! Seven such accessors are known and are recorded with line evidence in the change's
//! `evidence/evidence-surface-materialization.md`. **This surface reaches none of
//! them**, directly or transitively:
//!
//! | Hazard | Why it must not be reached |
//! | --- | --- |
//! | `scan_execution::build_children_model` | the `GtkTreeListModel` create function — creates an empty store and queues a weak handle into `materialization_execution` |
//! | `materialization_execution` | the `Priority::HIGH` materialization drain — the entry point that reaches `populate_child_store` for installed child stores |
//! | `find_store_for_dir` | calls `row.children()` **and inserts into** the `dir_stores` cache: a nominal read materializes a child store, starts a background scan, and mutates a cache |
//! | `find_dir_row` | **evicts** from `dir_rows` on a lookup |
//! | `visible_child_stores` | calls `row.children()` with **no `is_expanded()` filter**, materializing every flattened row's children |
//! | `derive_expanded_paths_from_model` | advances the `expansion_capture_scans` / `expansion_capture_rows` counters **this surface itself reports** — an observer that changes the metric it observes is not an observation |
//! | `set_expanded(true)` | materializes children **and** fires the `notify::expanded` hook that queues a watcher restart |
//!
//! Instead, every expansion figure is derived from **`expanded_paths`**, which
//! `.agents/rules/ui.md` already names the authoritative live set, kept current by
//! row `notify::expanded` transitions, accepted reconciliation retirement, and rename
//! prefix rewrites. Deriving from the authoritative set is not a workaround for the
//! hazard; it is the correct source, and avoiding the hazard is a consequence.
//!
//! # Child-collection honesty and disposal safety
//!
//! This workflow's state lives across a **variable-sized set of per-workspace section
//! widgets**, so every aggregated field here is bounded by the live section count and
//! answers honestly when there are **zero** workspaces.
//!
//! On disposal this surface is safe for a stronger reason than a guarded read: **it
//! reads no `TemplateChild` at all.** Every per-section field comes from a `Cell` or
//! `RefCell` on the subclass's imp struct, which outlives GTK's `dispose()`, and the
//! one widget call it makes — `is_visible()` — is valid on a disposed-but-alive
//! widget. So there is no panicking accessor to guard.
//!
//! An earlier draft of this surface carried a `disposed_sections_skipped` field and a
//! `header_box.try_get()` predicate to feed it. Both were removed, and the removal is
//! **correct for the reason above** — this surface reads no template child, so no
//! predicate over one can fire.
//!
//! **The reason originally recorded for the removal was wrong, and is corrected
//! here.** It said the section's `dispose()` does not call `dispose_template()`, so
//! its template children are *never cleared*. That inference does not hold: no imp in
//! this tree calls `dispose_template()` explicitly, and template children are cleared
//! on dispose regardless, by the `CompositeTemplate` teardown gtk4-rs installs. Three
//! sibling surfaces observed exactly that as a **panic** before shipping —
//! `ui/window/print/evidence.rs`, `ui/window/geometry/evidence.rs`, and
//! `ui/open_popover/evidence.rs`. Slot 7b then tried to drive the state for **this**
//! widget and got a sharper answer than it asked for: `run_dispose()` on a section
//! panics *inside the section's own `dispose()`*, on a cleared `GtkListView`
//! template child, before any surface read happens. The children are cleared — so
//! decisively that the teardown path itself trips on them. Recorded as **S7B-5** in
//! `docs/next/persistent-format-hardening.md`; it is not reachable through normal
//! refcount-driven teardown, which every window-closing test in the tree exercises.
//! So the guard is unnecessary because
//! of what this surface reads, not because of what the section's `dispose()` omits. A
//! future change that makes this surface read a template child must add the guard,
//! and the hazard is live rather than hypothetical.
//!
//! # Borrow discipline
//!
//! One accessor reads the whole surface through shared borrows, so **no field may be
//! read from inside a mutable borrow of the state it reads**. That is a runtime panic
//! rather than a compile error, so [`LushtextSidebar::workspace_tree_evidence`]
//! computes every derived scalar into a local and drops each `Ref` **before** building
//! the struct literal. Do not add a second, narrower accessor to make a nested read
//! possible: that reintroduces the scattered getters this surface replaced.
//!
//! `workspace_snapshot_evidence` is not such an accessor. It is the *single derivation*
//! of the thirteen fields the exported `window.workspace` snapshot serializes, and the full
//! surface builds itself from its result rather than repeating it — so the snapshot
//! avoids allocating every section's collections per D-Bus poll while the two values
//! still cannot drift. An earlier revision hand-copied the body into both, which is the
//! duplication this note now forbids.
//!
//! # Scope honesty for the scan counters
//!
//! `process_active_scan_tasks`, `process_scan_task_high_water`, and
//! `process_scan_task_limit` are **process-global**, shared by every section in every
//! window. They are named `process_*` deliberately: an earlier design would have
//! presented them as per-section state, and a window with zero workspaces would then
//! have reported scans belonging elsewhere.

use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk4::prelude::*;

use super::LushtextSidebar;
use super::workspace_section::{self, LushtextWorkspaceSection};

/// Workspace scope observation carried by workflow evidence and snapshots.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkspaceScopeEvidence {
    /// All configured workspaces are in scope.
    All,
    /// Scope narrows to one workspace.
    Workspace {
        /// Concrete workspace identifier.
        id: String,
        /// User-visible name of the workspace, when known in `workspaces.json`.
        name: Option<String>,
    },
}

impl WorkspaceScopeEvidence {
    /// Wire token for the scope mode (`"all"` or `"workspace"`).
    #[must_use]
    pub const fn kind_name(&self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Workspace { .. } => "workspace",
        }
    }

    /// Concrete workspace id when scoped to a single workspace.
    #[must_use]
    pub fn workspace_id(&self) -> Option<&str> {
        match self {
            Self::All => None,
            Self::Workspace { id, .. } => Some(id.as_str()),
        }
    }

    /// User-visible workspace name when scoped and non-empty.
    #[must_use]
    pub fn workspace_name(&self) -> Option<&str> {
        match self {
            Self::All => None,
            Self::Workspace { name, .. } => name.as_deref(),
        }
    }
}

/// One complete observation of the workspace tree workflow's state.
///
/// Every field is a scalar or an owned value: the surface never hands out a borrow,
/// a widget, or a GTK collection.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "read-only workflow evidence DTO"
)]
pub struct WorkspaceTreeEvidence {
    // --- workspace list ---
    /// Persisted workspaces.
    pub workspace_count: usize,
    /// Configured folder memberships across all workspaces.
    pub folder_count: usize,
    /// Folder memberships covered by the current scope.
    pub scoped_folder_count: usize,
    /// Whether no workspace is persisted at all.
    pub no_workspaces: bool,
    /// Live section widgets, including any the filter has hidden.
    pub section_count: usize,
    /// Sections currently visible under the workspace scope filter.
    pub visible_section_count: usize,
    /// One observation per live section, in `sections` order.
    ///
    /// Bounded by the live section count, and empty with zero workspaces. The
    /// aggregates above are derived from exactly these, so a reader can always check an
    /// aggregate against its parts.
    pub sections: Vec<WorkspaceSectionEvidence>,

    // --- scope and its filter animation ---
    /// Current workspace scope (all workspaces or one scoped workspace).
    pub scope: WorkspaceScopeEvidence,
    /// Whether the scope filter fade sequence is running.
    pub filter_animation_active: bool,

    // --- persistence ---
    /// Whether persistence remains dirty, active, failed, or retry-waiting.
    pub persistence_pending: bool,
    /// Whether one snapshot currently owns the worker slot.
    pub persistence_inflight: bool,
    /// Whether the newest requested generation retains a failed terminal.
    pub persistence_failed: bool,
    /// Newest requested persistence generation.
    pub persistence_requested_generation: lushtext_model::values::PersistenceGeneration,
    /// Newest durably accepted persistence generation.
    pub persistence_durable_generation: lushtext_model::values::PersistenceGeneration,
    /// Close-time flush callbacks still awaiting a terminal.
    pub persistence_flush_waiters: usize,
    /// Off-GTK workspace membership mutations currently in flight (`S5B-4`).
    pub in_flight_membership_ops: usize,

    // --- expansion, derived from the authoritative live set only ---
    /// Directories the user currently has expanded, summed across sections.
    pub expanded_path_count: usize,
    /// Full-derivation scans performed so far, summed across sections.
    ///
    /// Reading this surface must never increase it; that is the assertion the
    /// no-materialization proof is built on.
    pub expansion_capture_scans: u64,
    /// Rows visited by those full derivations, summed across sections.
    pub expansion_capture_rows: u64,

    // --- scan admission (process-global; see the module doc) ---
    /// Directory-scan tasks currently admitted **process-wide**.
    pub process_active_scan_tasks: usize,
    /// High-water mark of admitted scan tasks **process-wide**.
    pub process_scan_task_high_water: usize,
    /// The **process-wide** admitted-scan ceiling.
    pub process_scan_task_limit: usize,

    // --- watch and refresh readiness ---
    /// Whether any section still has watcher, mailbox, or refresh work pending.
    pub refresh_blocks_readiness: bool,
    /// Sections whose watch-install worker is in flight.
    pub sections_with_watch_worker_inflight: usize,
    /// Sections whose watcher settled as unavailable for the current targets.
    pub sections_with_watch_unavailable: usize,

    // --- workspace path reveal (`reveal_execution`) ---
    /// The latest reveal's status; `None` before any reveal in this window.
    pub reveal_status: super::policy::WorkspaceRevealStatus,
    /// The latest reveal's request generation; `0` before any reveal.
    pub reveal_generation: lushtext_model::values::RevealGeneration,
    /// Tree depth of the latest reveal's target row, once resolved.
    pub reveal_depth: Option<u32>,
    /// Expanded directories whose listing the retained-byte budget cut
    /// (`bound-lists-by-budget-not-count` D9).
    pub limited_directory_count: usize,
    /// Expanded directories still loading their rows in batches.
    pub loading_directory_count: usize,
    /// Reveals that ended `superseded` (by a newer reveal or by disposal).
    pub reveal_superseded_count: u64,
    /// Whether a reveal is still expanding, scanning, or settling.
    pub reveal_pending: bool,
}

impl LushtextSidebar {
    /// Derive the scalars the exported `window.workspace` snapshot serializes.
    ///
    /// **This is not a second derivation — it is *the* derivation of these thirteen fields.**
    /// [`LushtextSidebar::workspace_tree_evidence`] calls it and moves the result into
    /// its own struct, so there is exactly one place each of these values is computed
    /// and drift between the surface and the snapshot is not expressible. An earlier
    /// revision hand-copied the body into both accessors, which is precisely the
    /// scattered-getter regression the evidence rules forbid.
    ///
    /// **Why the snapshot stops here rather than reading the full surface.** The
    /// snapshot is read on every read-only D-Bus poll and serializes thirteen scalars, while
    /// the full surface additionally clones each section's watch-target vector,
    /// expansion set, and both file-row identity sets. Building all of that to serialize
    /// thirteen numbers turns an O(1) poll into O(sections x rows) allocation.
    ///
    /// Inert for the same reasons as the full surface: it reads `workspaces_file`,
    /// `current_scope`, the persistence state, the filter `Cell`, and the reveal's
    /// cells, and reaches none of the
    /// materializing accessors named in the module doc.
    #[must_use]
    pub(crate) fn workspace_snapshot_evidence(&self) -> WorkspaceSnapshotEvidence {
        let imp = self.imp();

        let (workspace_count, folder_count, no_workspaces, scope) = {
            let ws = imp.workspace_state.borrow();
            let scope = match &ws.current_scope {
                lushtext_model::workspace::WorkspaceScope::Workspace(id) => {
                    let name = ws
                        .workspaces_file
                        .workspaces
                        .iter()
                        .find(|w| w.id == *id)
                        .map_or_default(|w| w.name.clone());
                    WorkspaceScopeEvidence::Workspace {
                        id: id.as_str().to_string(),
                        name: (!name.is_empty()).then_some(name),
                    }
                }
                lushtext_model::workspace::WorkspaceScope::All => WorkspaceScopeEvidence::All,
            };
            (
                ws.workspaces_file.workspaces.len(),
                ws.workspaces_file.all_workspace_folder_paths().len(),
                ws.workspaces_file.workspaces.is_empty(),
                scope,
            )
        };
        let scoped_folder_count = self.current_scope_folder_paths().len();

        let (persistence_pending, persistence_inflight) = {
            let persistence = imp.persistence.borrow();
            (
                persistence.state.has_pending_work(),
                persistence.state.in_flight_generation().is_some(),
            )
        };
        // Cells only: reading a reveal neither polls it nor touches the tree.
        let reveal = self.workspace_reveal_observation();
        // The last mirror row of each materialized directory only.
        let (limited_directory_count, loading_directory_count) = imp
            .sections
            .borrow()
            .iter()
            .map(LushtextWorkspaceSection::directory_tail_counts)
            .fold(
                (0, 0),
                |(limited, loading), (more_limited, more_loading)| {
                    (limited + more_limited, loading + more_loading)
                },
            );

        WorkspaceSnapshotEvidence {
            scope,
            workspace_count,
            folder_count,
            scoped_folder_count,
            no_workspaces,
            persistence_inflight,
            persistence_pending,
            filter_animation_active: imp.flags().workspace_filter_animation_active,
            reveal_status: reveal.status,
            reveal_generation: reveal.generation,
            reveal_depth: reveal.depth,
            limited_directory_count,
            loading_directory_count,
        }
    }

    /// Read one complete observation of this workflow's state.
    ///
    /// Side-effect free by construction, and that is a contract rather than an
    /// aspiration: see the module doc for the seven accessors this must never reach and
    /// for the borrow discipline the body below follows.
    #[must_use]
    pub fn workspace_tree_evidence(&self) -> WorkspaceTreeEvidence {
        let imp = self.imp();

        // --- workspace list, scope, and the persistence booleans ---
        // Delegated, not repeated: these thirteen values have exactly one derivation, which
        // the exported snapshot also reads. Every borrow it takes is dropped before it
        // returns, so nothing here is read inside a live borrow.
        let shared = self.workspace_snapshot_evidence();

        // --- persistence generations, which the exported contract does not carry ---
        let (
            persistence_failed,
            persistence_requested_generation,
            persistence_durable_generation,
            persistence_flush_waiters,
            in_flight_membership_ops,
        ) = {
            let persistence = imp.persistence.borrow();
            (
                persistence.state.is_failed(),
                lushtext_model::values::PersistenceGeneration::new(
                    persistence.state.requested_generation().value(),
                ),
                lushtext_model::values::PersistenceGeneration::new(
                    persistence.state.durable_generation().value(),
                ),
                persistence.flush_waiters.len(),
                persistence.state.in_flight_membership_ops(),
            )
        };

        // --- per-section evidence, one pass over the live section set ---
        // The `sections` borrow is dropped before the struct literal is built.
        let section_evidence: Vec<WorkspaceSectionEvidence> = {
            let sections = imp.sections.borrow();
            sections
                .iter()
                .map(LushtextWorkspaceSection::workspace_section_evidence)
                .collect()
        };
        let visible_section_count = {
            let sections = imp.sections.borrow();
            sections
                .iter()
                .filter(|section| section.is_visible())
                .count()
        };
        // Every aggregate below derives from exactly those, so a reader can check an
        // aggregate against its parts.
        let section_count = section_evidence.len();
        let expanded_path_count: usize = section_evidence
            .iter()
            .map(|section| section.expanded_paths.len())
            .sum();
        let expansion_capture_scans: u64 = section_evidence
            .iter()
            .map(|section| section.expansion_capture_scans)
            .sum();
        let expansion_capture_rows: u64 = section_evidence
            .iter()
            .map(|section| section.expansion_capture_rows)
            .sum();
        let refresh_blocks_readiness = section_evidence
            .iter()
            .any(|section| section.refresh_blocks_readiness);
        let sections_with_watch_worker_inflight = section_evidence
            .iter()
            .filter(|section| section.watcher_worker_inflight)
            .count();
        let sections_with_watch_unavailable = section_evidence
            .iter()
            .filter(|section| section.watcher_unavailability_is_current)
            .count();
        let reveal = self.workspace_reveal_observation();

        WorkspaceTreeEvidence {
            workspace_count: shared.workspace_count,
            folder_count: shared.folder_count,
            scoped_folder_count: shared.scoped_folder_count,
            no_workspaces: shared.no_workspaces,
            section_count,
            visible_section_count,
            sections: section_evidence,
            scope: shared.scope,
            filter_animation_active: shared.filter_animation_active,
            persistence_pending: shared.persistence_pending,
            persistence_inflight: shared.persistence_inflight,
            persistence_failed,
            persistence_requested_generation,
            persistence_durable_generation,
            persistence_flush_waiters,
            in_flight_membership_ops,
            expanded_path_count,
            expansion_capture_scans,
            expansion_capture_rows,
            process_active_scan_tasks: workspace_section::process_active_scan_tasks(),
            process_scan_task_high_water: workspace_section::process_scan_task_high_water(),
            process_scan_task_limit: workspace_section::process_scan_task_limit(),
            refresh_blocks_readiness,
            sections_with_watch_worker_inflight,
            sections_with_watch_unavailable,
            reveal_status: shared.reveal_status,
            reveal_generation: shared.reveal_generation,
            reveal_depth: shared.reveal_depth,
            limited_directory_count: shared.limited_directory_count,
            loading_directory_count: shared.loading_directory_count,
            reveal_superseded_count: reveal.superseded_count,
            reveal_pending: reveal.pending,
        }
    }
}

/// The scalar subset of this workflow's state that the exported snapshot serializes.
///
/// [`WorkspaceTreeEvidence`] is built **from** one of these, so these fields have a
/// single derivation and the two cannot disagree. It exists only so a polled snapshot
/// need not allocate the full surface's per-section collections.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "read-only workflow evidence DTO"
)]
pub(crate) struct WorkspaceSnapshotEvidence {
    pub(crate) scope: WorkspaceScopeEvidence,
    pub(crate) workspace_count: usize,
    pub(crate) folder_count: usize,
    pub(crate) scoped_folder_count: usize,
    pub(crate) no_workspaces: bool,
    pub(crate) persistence_inflight: bool,
    pub(crate) persistence_pending: bool,
    pub(crate) filter_animation_active: bool,
    pub(crate) reveal_status: super::policy::WorkspaceRevealStatus,
    pub(crate) reveal_generation: lushtext_model::values::RevealGeneration,
    pub(crate) reveal_depth: Option<u32>,
    /// Expanded directories whose listing ends in a budget row.
    pub(crate) limited_directory_count: usize,
    /// Expanded directories still loading (ending in a loading row).
    pub(crate) loading_directory_count: usize,
}

/// One materialized directory listing, read from its plain store mirror.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectoryListingEvidence {
    /// The directory.
    pub path: std::path::PathBuf,
    /// Entries listed (rows with a path).
    pub directory_retained_entries: usize,
    /// The directory's visible entries: the budget row's total when the
    /// budget cut the listing, the listed entries otherwise.
    pub directory_total_entries: usize,
    /// Whether a budget row ends the listing.
    pub directory_limited: bool,
    /// Loading rows ending the listing (zero or one).
    pub loading_tail_rows: usize,
}

/// One complete observation of a single workspace **section**'s state.
///
/// The workflow owns one evidence *module*, and this is its second granularity: the
/// workflow's state genuinely lives at two levels, because a sidebar holds N sections
/// and most of what a reader wants to know — scan pressure, watch targets, expansion —
/// is per-section. [`WorkspaceTreeEvidence`] aggregates from these, and tests that hold
/// only a section read this directly.
///
/// The same rules apply here as to the sidebar surface: reads are inert (no accessor
/// below materializes toolkit state or advances a metric this type reports), every
/// derived scalar is computed into a local before the struct literal so no field is read
/// from inside a mutable borrow, and nothing here is a `TemplateChild`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "read-only workflow evidence DTO"
)]
pub struct WorkspaceSectionEvidence {
    /// Whether this section still has watcher, mailbox, or refresh work pending.
    pub refresh_blocks_readiness: bool,

    // --- directory-scan pressure and admission ---
    /// Per-store scan flight pressure, plus the process-global admission counters.
    pub scan_pressure: workspace_section::WorkspaceScanPressureEvidence,
    /// Liveness of every `dir_stores` weak entry (`true` if the store upgrades),
    /// read from `RefCell` state only without invoking `find_store_for_dir`.
    pub dir_store_liveness: std::collections::BTreeMap<std::path::PathBuf, bool>,
    /// Directory paths currently registered in `child_store_paths`.
    pub registered_child_store_paths: std::collections::HashSet<std::path::PathBuf>,
    /// Cumulative `populate_child_store` scan submissions per directory path.
    pub scan_submissions_by_path: std::collections::BTreeMap<std::path::PathBuf, u64>,

    // --- refresh planning ---
    /// Targeted paths queued for the next refresh pass.
    pub refresh_pending_paths: usize,
    /// Whether a pending full reload dominates the queued targeted paths.
    pub refresh_pending_full_reload: bool,
    /// Batched reconciliation passes completed.
    pub reconcile_batch_count: u64,
    /// Largest single reconciliation batch, in rows.
    pub reconcile_max_batch_rows: usize,
    /// Reconciliations that reached a terminal.
    pub reconcile_terminal_count: u64,
    /// Reconciliations superseded before their terminal.
    pub reconcile_superseded_count: u64,
    /// Child stores currently sourcing a reconciliation.
    pub child_reconcile_sources: usize,
    /// Rows fed into child-cache rebuilds.
    pub cache_rebuild_input_rows: usize,
    /// Child-cache rebuild operations performed.
    pub cache_rebuild_operations: usize,
    /// Full child-cache rebuilds a batch fell back to (zero in normal flows).
    pub cache_full_rebuilds: u64,
    /// Cache resets because a new live store took over a directory.
    pub cache_owner_resets: u64,
    /// Largest cache operation count one applied batch performed.
    pub cache_batch_operations_high_water: usize,
    /// Largest number of row batches one GTK turn applied.
    pub reconcile_max_batches_per_turn: usize,
    /// Wall time of the latest reconciliation terminal, microseconds.
    pub reconcile_last_terminal_us: u64,
    /// Every materialized directory listing: what it lists, of how many, and
    /// whether a budget row or a loading row ends it
    /// (`bound-lists-by-budget-not-count` D8).
    pub directory_listings: Vec<DirectoryListingEvidence>,
    /// Empty-probe reads issued for top-level folder rows.
    pub empty_probe_reads: u64,

    // --- watch ---
    /// The effective materialized watch target set.
    pub watch_targets: Vec<lushtext_services::watch::workspace_watch::WorkspaceWatchTarget>,
    /// Monotonic identity of that target set.
    pub watch_target_generation: lushtext_model::values::TargetGeneration,
    /// Whether the installed watcher matches the current target generation.
    pub watcher_is_current: bool,
    /// Whether terminal unavailability belongs to the latest effective targets.
    pub watcher_unavailability_is_current: bool,
    /// Whether the install worker is in flight.
    pub watcher_worker_inflight: bool,
    /// Install workers started, for restart-churn assertions.
    pub watcher_worker_starts: usize,
    /// The installed handle's bounded coalescing mailbox, if a watcher is installed.
    pub watch_mailbox:
        Option<lushtext_services::watch::workspace_watch::WorkspaceWatchMailboxSnapshot>,
    /// Notices GTK consumed on the most recent poll.
    pub watch_last_poll_notices: usize,
    /// Flattened rows the mirror has touched since the last reset.
    ///
    /// **Non-destructive.** The pre-convention seam this replaces was a `take`, so
    /// counting mutated. Resetting is now a separate test-only drive, which is what the
    /// evidence rules mean by "the reset must be separated from its observation".
    ///
    /// **Instrumentation, and honest about it: always `0` without `test-utils`.** The
    /// counter is recorded only under that feature, because incrementing it on every
    /// mirror splice is churn a production build should not pay for a number nothing
    /// reads. Recorded here rather than left for a reader to discover, which is the
    /// same honesty the `process_*` scan counters owe about their scope.
    pub watch_target_rows_touched: usize,

    // --- expansion, from the authoritative live set only ---
    /// Directories the user currently has expanded.
    pub expanded_paths: std::collections::HashSet<std::path::PathBuf>,
    /// Full-derivation scans performed. Reading this must never increase it.
    pub expansion_capture_scans: u64,
    /// Rows visited across those full derivations.
    pub expansion_capture_rows: u64,

    // --- context menu target ---
    /// Path the most recent context-menu interaction targeted.
    pub context_target_path: Option<std::path::PathBuf>,
    /// Workspace folder id of that target, when it is a top-level folder row.
    pub context_target_workspace_folder_id: Option<lushtext_model::workspace::WorkspaceFolderId>,

    // --- reorder drag ---
    /// Times the reorder drag fell back to the inert row shield.
    pub reorder_drag_hover_fallback_count: usize,

    // --- the window's file-row projection, as this section sees it ---
    /// Paths this section renders with the open-tab marker.
    pub open_row_paths: std::collections::HashSet<std::path::PathBuf>,
    /// Paths this section renders with the active-tab marker.
    pub active_row_paths: std::collections::HashSet<std::path::PathBuf>,
}

impl LushtextWorkspaceSection {
    /// Read one complete observation of this section's state.
    ///
    /// Inert: no accessor reached here materializes a child store, runs the
    /// `GtkTreeListModel` create function, advances an expansion-capture counter, or
    /// mutates a cache. Expansion comes from `expanded_paths`, the authoritative live
    /// set.
    #[must_use]
    pub fn workspace_section_evidence(&self) -> WorkspaceSectionEvidence {
        let imp = self.imp();

        let refresh_blocks_readiness = self.workspace_refresh_blocks_readiness();
        let scan_pressure = self.child_scan_pressure_evidence();
        let (dir_store_liveness, expanded_paths, file_row_state_snapshot) = {
            let tree = imp.tree_state.borrow();
            (
                tree.dir_stores
                    .iter()
                    .map(|(path, weak)| (path.clone(), weak.upgrade().is_some()))
                    .collect(),
                tree.expanded_paths.clone(),
                tree.file_row_state_snapshot.clone(),
            )
        };
        let (registered_child_store_paths, child_reconcile_sources) = {
            let stores = imp.child_stores.borrow();
            (
                stores.registered_store_paths().into_iter().collect(),
                stores.reconcile_source_count(),
            )
        };
        let scan_submissions_by_path = imp
            .refresh_runtime
            .diagnostics
            .borrow()
            .scan_submissions_by_path
            .iter()
            .map(|(path, count)| (path.clone(), *count))
            .collect();

        let (refresh_pending_paths, refresh_pending_full_reload) = {
            let runtime = &imp.refresh_runtime;
            (
                runtime.pending_paths.borrow().len(),
                runtime.is_full_reload_pending(),
            )
        };
        let refresh = &imp.refresh_runtime;
        let metrics = refresh.metrics();
        let reconcile_batch_count = metrics.reconcile_batch_count;
        let reconcile_max_batch_rows = metrics.reconcile_max_batch_rows;
        let reconcile_terminal_count = metrics.reconcile_terminal_count;
        let reconcile_superseded_count = metrics.reconcile_superseded_count;
        let cache_rebuild_input_rows = metrics.cache_rebuild_input_rows;
        let cache_rebuild_operations = metrics.cache_rebuild_operations;
        let cache_full_rebuilds = metrics.cache_full_rebuilds;
        let cache_owner_resets = metrics.cache_owner_resets;
        let cache_batch_operations_high_water = metrics.cache_batch_operations_high_water;
        let reconcile_max_batches_per_turn = metrics.reconcile_max_batches_per_turn;
        let reconcile_last_terminal_us = metrics.reconcile_last_terminal_us.as_us();
        let directory_listings = self.directory_listing_evidence();
        let empty_probe_reads = refresh.empty_probe_reads_for_evidence();

        let (
            watch_targets,
            watch_target_generation,
            watch_target_rows_touched,
            watcher_is_current,
            watcher_unavailability_is_current,
            watch_mailbox,
        ) = imp.watch_runtime.watch_evidence();
        let watcher_worker_inflight = imp.watch_runtime.watch_worker_inflight_for_evidence();
        let watcher_worker_starts = imp.watch_runtime.worker_starts_for_evidence();
        let watch_last_poll_notices = imp.watch_runtime.last_poll_notices_for_evidence();

        let expansion_capture_scans = metrics.expansion_capture_scans;
        let expansion_capture_rows = metrics.expansion_capture_rows;

        let (context_target_path, context_target_workspace_folder_id) =
            imp.context_target_evidence();

        let reorder_drag_hover_fallback_count = workspace_section::drag_hover_child_model_count();

        let (open_row_paths, active_row_paths) = (
            file_row_state_snapshot
                .open_identities()
                .iter()
                .map(lushtext_model::values::SharedPath::to_path_buf)
                .collect(),
            file_row_state_snapshot
                .active_identities()
                .iter()
                .map(lushtext_model::values::SharedPath::to_path_buf)
                .collect(),
        );

        WorkspaceSectionEvidence {
            refresh_blocks_readiness,
            scan_pressure,
            dir_store_liveness,
            registered_child_store_paths,
            scan_submissions_by_path,
            refresh_pending_paths,
            refresh_pending_full_reload,
            reconcile_batch_count,
            reconcile_max_batch_rows,
            reconcile_terminal_count,
            reconcile_superseded_count,
            child_reconcile_sources,
            cache_rebuild_input_rows,
            cache_rebuild_operations,
            cache_full_rebuilds,
            cache_owner_resets,
            cache_batch_operations_high_water,
            reconcile_max_batches_per_turn,
            reconcile_last_terminal_us,
            directory_listings,
            empty_probe_reads,
            watch_targets,
            watch_target_generation,
            watcher_is_current,
            watcher_unavailability_is_current,
            watcher_worker_inflight,
            watcher_worker_starts,
            watch_mailbox,
            watch_last_poll_notices,
            watch_target_rows_touched,
            expanded_paths,
            expansion_capture_scans,
            expansion_capture_rows,
            context_target_path,
            context_target_workspace_folder_id,
            reorder_drag_hover_fallback_count,
            open_row_paths,
            active_row_paths,
        }
    }

    /// Every materialized directory listing, from the plain mirrors only
    /// (inert: no store is read and nothing is materialized).
    fn directory_listing_evidence(&self) -> Vec<DirectoryListingEvidence> {
        use lushtext_services::workspace::file_tree::DirectoryPlaceholder;
        let stores = self.imp().child_stores.borrow();
        let mut listings = stores
            .slots
            .values()
            .filter_map(|slot| {
                let path = slot.store_path.as_ref()?.clone();
                let rows = slot.row_mirror.as_ref()?;
                let listed = rows.iter().filter(|row| row.path().is_some()).count();
                let budget = rows.iter().rev().find_map(|row| match row.placeholder() {
                    Some(DirectoryPlaceholder::Budget { total, .. }) => Some(total),
                    _ => None,
                });
                let loading = rows
                    .iter()
                    .filter(|row| row.placeholder() == Some(DirectoryPlaceholder::Loading))
                    .count();
                Some(DirectoryListingEvidence {
                    path,
                    directory_retained_entries: listed,
                    directory_total_entries: budget.unwrap_or(listed),
                    directory_limited: budget.is_some(),
                    loading_tail_rows: loading,
                })
            })
            .collect::<Vec<_>>();
        listings.sort_by(|left, right| left.path.cmp(&right.path));
        listings
    }

    /// Expanded directories whose listing ends in a budget row, and those
    /// still loading: their last mirror row only, for the polled snapshot.
    pub(crate) fn directory_tail_counts(&self) -> (usize, usize) {
        use lushtext_services::workspace::file_tree::DirectoryPlaceholder;
        let stores = self.imp().child_stores.borrow();
        let mut limited = 0;
        let mut loading = 0;
        for rows in stores
            .slots
            .values()
            .filter_map(|slot| slot.row_mirror.as_ref())
        {
            match rows
                .last()
                .and_then(lushtext_services::workspace::file_tree::DirectoryRowState::placeholder)
            {
                Some(DirectoryPlaceholder::Budget { .. }) => limited += 1,
                Some(DirectoryPlaceholder::Loading) => loading += 1,
                None => {}
            }
        }
        (limited, loading)
    }
}
