// SPDX-License-Identifier: GPL-3.0-or-later

//! `execution` role for the workspace tree workflow's **refresh** stage order:
//! coalescing targeted and full refresh requests, reconciling rows, and restoring
//! expansion and selection.
//!
//! # Role
//!
//! Coordination, `execution`, qualified by the stage order it serves, nested under the
//! workflow's canonical role home in `ui/sidebar/`. Renamed from `refresh.rs`, which
//! named the topic but not the job.
//!
//! Manual button clicks and automatic watcher updates both funnel through this module
//! so subtree reloads, whole-section rebuilds, and state restoration stay consistent no
//! matter what triggered the refresh.
//!
//! # Inversions to be aware of
//!
//! Refresh is deferred twice over: requests coalesce into a pending plan that a later
//! main-loop turn drains, and each directory's rows arrive from an admitted scan worker.
//! Control therefore resumes in the drain and again in each scan completion, and a plan
//! superseded in between must reach a superseded terminal rather than splicing stale rows.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
#[cfg(feature = "test-utils")]
use std::sync::Arc;
use std::time::Duration;

use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk_lush_settle::Debounce;
use gtk4::gio;
use gtk4::glib;
use gtk4::prelude::*;

use lushtext_model::workspace::{FolderTreeEntry, WorkspaceFolderId};
use lushtext_services::coordination::notifications::NotificationSeverity;
use lushtext_services::watch::workspace_watch::WORKSPACE_WATCH_PATH_CAP;

use super::super::file_tree_item::FileTreeItem;
use super::LushtextWorkspaceSection;
use super::WorkspaceScanPressureEvidence;

/// Pending refresh granularity queued in [`RefreshRuntimeState`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum PendingRefreshMode {
    /// No refresh work queued.
    #[default]
    Idle,
    /// Targeted directories in `pending_paths` await a refresh pass.
    Paths,
    /// Full section reload dominates any queued targeted paths.
    Full,
}

/// Bounded expanded-store scan dispatch phase for [`RefreshRuntimeState`].
#[derive(Debug, Default)]
pub(super) enum ScanDispatchPhase {
    /// No idle source is continuing an expanded-store batch dispatch.
    #[default]
    Idle,
    /// One idle source is scheduled to dispatch the next batch.
    Scheduled(glib::SourceId),
}

/// Whether the active refresh burst should announce manual completion.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum RefreshAnnouncement {
    /// Automatic or silent refresh.
    #[default]
    Silent,
    /// User-requested manual refresh waiting to announce completion.
    ManualPending,
}

/// Deduplicated scan-failure state for [`RefreshRuntimeState`].
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) enum RefreshErrorState {
    /// No active refresh error.
    #[default]
    Clear,
    /// Most recent refresh error already surfaced to the user.
    Reported(String),
}

/// Scalar refresh, cache, scan, and empty-probe metrics owned by [`RefreshRuntimeState`].
#[derive(Clone, Copy, Default)]
pub(in crate::ui::sidebar) struct RefreshMetrics {
    pub(super) pending_mode: PendingRefreshMode,
    pub(super) scan_dispatch_batch_high_water: usize,
    pub(super) scan_dispatch_queue_high_water: usize,
    pub(super) manual_refresh: RefreshAnnouncement,
    pub(in crate::ui::sidebar) reconcile_batch_count: u64,
    pub(in crate::ui::sidebar) reconcile_max_batch_rows: usize,
    pub(in crate::ui::sidebar) reconcile_terminal_count: u64,
    pub(in crate::ui::sidebar) reconcile_superseded_count: u64,
    pub(in crate::ui::sidebar) cache_rebuild_input_rows: usize,
    pub(in crate::ui::sidebar) cache_rebuild_operations: usize,
    pub(in crate::ui::sidebar) cache_full_rebuilds: u64,
    pub(in crate::ui::sidebar) cache_owner_resets: u64,
    pub(in crate::ui::sidebar) cache_batch_operations_high_water: usize,
    pub(in crate::ui::sidebar) reconcile_max_batches_per_turn: usize,
    pub(in crate::ui::sidebar) reconcile_last_terminal_us: lushtext_model::values::Micros,
    pub(super) scan_active_per_store_high_water: usize,
    pub(super) scan_pending_per_store_high_water: usize,
    pub(super) scan_weak_pending_high_water: usize,
    pub(super) scan_mirror_captures: u64,
    pub(super) scan_cancellation_requests: u64,
    pub(super) scan_cancelled_terminals: u64,
    pub(super) scan_stale_completions: u64,
    pub(super) scan_terminal_publications: u64,
    pub(super) child_model_creations: u64,
    pub(super) child_model_probes_discarded: u64,
    pub(super) child_materializations: u64,
    pub(super) scan_submissions: u64,
    pub(super) empty_probe_active_per_folder_high_water: usize,
    pub(super) empty_probe_pending_per_folder_high_water: usize,
    pub(super) empty_probe_stale_rejections: u64,
    pub(super) empty_probe_terminal_publications: u64,
    pub(in crate::ui::sidebar) expansion_capture_scans: u64,
    pub(in crate::ui::sidebar) expansion_capture_rows: u64,
    #[cfg(feature = "test-utils")]
    pub(super) test_reconcile_batch_delay: Duration,
    #[cfg(feature = "test-utils")]
    pub(super) test_scan_delay: Duration,
}

/// Bounded expanded-store dispatch queue paired with its continuation source.
#[derive(Default)]
pub(super) struct ScanDispatchRuntime {
    pub(super) queue: VecDeque<(PathBuf, glib::WeakRef<gio::ListStore>)>,
    pub(super) phase: ScanDispatchPhase,
}

/// Deduplicated user-visible error and per-path submission counts for refresh.
#[derive(Default)]
pub(in crate::ui::sidebar) struct RefreshDiagnostics {
    pub(super) last_reported_error: RefreshErrorState,
    pub(in crate::ui::sidebar) scan_submissions_by_path: HashMap<PathBuf, u64>,
}

#[cfg(feature = "test-utils")]
#[derive(Default)]
pub(super) struct EmptyProbeReadCounter(std::sync::atomic::AtomicU64);

#[cfg(feature = "test-utils")]
impl EmptyProbeReadCounter {
    pub(super) fn increment(&self) {
        self.0.fetch_add(1, std::sync::atomic::Ordering::Release);
    }

    pub(super) fn load(&self) -> u64 {
        self.0.load(std::sync::atomic::Ordering::Acquire)
    }
}

/// Debounced refresh state for one workspace section.
#[derive(Default)]
pub struct RefreshRuntimeState {
    /// Debounce used to drop stale refresh callbacks.
    pub debounce: Debounce,
    /// Scalar refresh mode, announcement, metrics, and test delays.
    pub(super) metrics: Cell<RefreshMetrics>,
    /// Paths accumulated since the last refresh run, capped by watcher policy.
    pub pending_paths: RefCell<HashSet<PathBuf>>,
    /// Weak expanded-store refresh requests and the sole continuation source.
    pub(super) scan_dispatch: RefCell<ScanDispatchRuntime>,
    /// Last surfaced error and per-path submission counts.
    pub(in crate::ui::sidebar) diagnostics: RefCell<RefreshDiagnostics>,
    #[cfg(feature = "test-utils")]
    /// Empty-folder reads completed before their delayed worker handoff.
    pub(super) test_empty_probe_reads: Arc<EmptyProbeReadCounter>,
}

impl RefreshRuntimeState {
    pub(in crate::ui::sidebar) fn metrics(&self) -> RefreshMetrics {
        self.metrics.get()
    }

    pub(super) fn update_metrics<R>(&self, f: impl FnOnce(&mut RefreshMetrics) -> R) -> R {
        let mut metrics = self.metrics.get();
        let out = f(&mut metrics);
        self.metrics.set(metrics);
        out
    }

    /// Whether a pending full reload dominates any queued targeted paths.
    #[must_use]
    pub fn is_full_reload_pending(&self) -> bool {
        self.metrics.get().pending_mode == PendingRefreshMode::Full
    }

    /// Whether any refresh work is queued.
    pub(super) fn has_pending_work(&self) -> bool {
        self.metrics.get().pending_mode != PendingRefreshMode::Idle
            || !self.pending_paths.borrow().is_empty()
    }

    /// Whether a scan dispatch source is currently scheduled.
    pub(super) fn is_dispatch_scheduled(&self) -> bool {
        matches!(
            self.scan_dispatch.borrow().phase,
            ScanDispatchPhase::Scheduled(_)
        )
    }

    /// Whether a refresh error has been surfaced to the user.
    pub(super) fn has_reported_error(&self) -> bool {
        !matches!(
            self.diagnostics.borrow().last_reported_error,
            RefreshErrorState::Clear
        )
    }

    /// Cancel any queued expanded-store dispatch batch and drop its idle source.
    pub(super) fn retire_dispatch(&self) {
        let phase = {
            let mut dispatch = self.scan_dispatch.borrow_mut();
            dispatch.queue.clear();
            std::mem::take(&mut dispatch.phase)
        };
        if let ScanDispatchPhase::Scheduled(source) = phase {
            source.remove();
        }
    }

    /// Empty-probe reads issued, for the evidence surface.
    #[cfg_attr(
        not(feature = "test-utils"),
        expect(
            clippy::unused_self,
            reason = "the counter this reports is recorded only under `test-utils`, so \
                      the receiver is genuinely unused in a default-feature build. It \
                      stays a method because the evidence surface reaches it uniformly \
                      in both configurations. Gated with `cfg_attr` so the expectation \
                      is self-policing: it fires exactly where the receiver is unused, \
                      and fails the build if that stops being true."
        )
    )]
    pub(crate) fn empty_probe_reads_for_evidence(&self) -> u64 {
        #[cfg(feature = "test-utils")]
        {
            self.test_empty_probe_reads.load()
        }
        #[cfg(not(feature = "test-utils"))]
        {
            0
        }
    }
}

#[derive(Clone, Copy)]
enum RefreshTrigger {
    Auto,
    Manual,
}

/// Short debounce for automatic refresh bursts after the watcher already
/// coalesced backend events. This keeps rapid save/rename/remove sequences from
/// rebuilding the same subtree multiple times on the GTK thread.
const AUTO_REFRESH_DEBOUNCE_MS: u64 = 120;

/// Manual refreshes should feel immediate, but keeping a tiny timeout means the
/// button still participates in the same generation-guarded pipeline.
const MANUAL_REFRESH_DEBOUNCE_MS: u64 = 1;
/// Expanded stores submitted per GTK turn before yielding to rendering/input.
///
/// Kind: cap; a power of two, rounded down.
const REFRESH_SCAN_DISPATCH_BATCH: usize = 32;

enum RefreshPlan {
    Full,
    Directories(Vec<RefreshDirectory>),
}

struct RefreshDirectory {
    path: PathBuf,
    stores: Vec<gtk4::gio::ListStore>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct FolderRowState {
    path: PathBuf,
    is_dir: bool,
    emptiness: super::DirectoryEmptiness,
    workspace_folder_id: Option<WorkspaceFolderId>,
}

impl LushtextWorkspaceSection {
    /// Queue a whole-section refresh from the header button.
    pub(super) fn request_manual_refresh(&self) {
        self.clear_refresh_error();
        if !self.has_folders() {
            return;
        }
        self.imp()
            .refresh_runtime
            .update_metrics(|m| m.manual_refresh = RefreshAnnouncement::ManualPending);
        self.emit_message("Refreshing workspace folders", NotificationSeverity::Info);
        self.schedule_refresh(true, Vec::new(), RefreshTrigger::Manual);
    }

    /// Test helper for driving the automatic refresh path without filesystem events.
    #[cfg(feature = "test-utils")]
    pub fn queue_auto_refresh_for_test(&self, changed_paths: Vec<PathBuf>) {
        self.queue_auto_refresh(changed_paths);
    }

    /// Queue an automatic refresh from the filesystem watcher.
    pub(super) fn queue_auto_refresh(&self, changed_paths: Vec<PathBuf>) {
        if changed_paths.is_empty() {
            return;
        }
        self.schedule_refresh(false, changed_paths, RefreshTrigger::Auto);
    }

    /// Reload every folder tree without announcing a manual refresh.
    ///
    /// The automatic path, not the manual one: neither a visibility toggle nor
    /// the user's attention returning may publish the "Refreshing workspace
    /// folders" message or its announcement. Named for what it does rather than
    /// for one of its callers, after a second caller arrived and copied it.
    pub(crate) fn refresh_folder_trees_silently(&self) {
        if !self.has_folders() {
            return;
        }
        self.schedule_refresh(true, Vec::new(), RefreshTrigger::Auto);
    }

    /// Queue a conservative automatic refresh after mailbox overflow.
    pub(super) fn queue_auto_full_refresh(&self) {
        self.schedule_refresh(true, Vec::new(), RefreshTrigger::Auto);
    }

    fn schedule_refresh(
        &self,
        full_reload: bool,
        changed_paths: Vec<PathBuf>,
        trigger: RefreshTrigger,
    ) {
        let manual = matches!(trigger, RefreshTrigger::Manual);
        let runtime = &self.imp().refresh_runtime;
        if full_reload {
            runtime.pending_paths.borrow_mut().clear();
            let previous = runtime.update_metrics(|m| {
                std::mem::replace(&mut m.pending_mode, PendingRefreshMode::Full)
            });
            if previous == PendingRefreshMode::Full && !manual {
                return;
            }
        } else if runtime.metrics().pending_mode == PendingRefreshMode::Full {
            return;
        } else {
            let mut pending_paths = runtime.pending_paths.borrow_mut();
            let mut hit_cap = false;
            for path in changed_paths {
                pending_paths.insert(path);
                if pending_paths.len() > WORKSPACE_WATCH_PATH_CAP {
                    pending_paths.clear();
                    runtime.update_metrics(|m| m.pending_mode = PendingRefreshMode::Full);
                    hit_cap = true;
                    break;
                }
            }
            if !hit_cap && !pending_paths.is_empty() {
                runtime.update_metrics(|m| {
                    if m.pending_mode != PendingRefreshMode::Full {
                        m.pending_mode = PendingRefreshMode::Paths;
                    }
                });
            }
        }

        let delay = if manual {
            MANUAL_REFRESH_DEBOUNCE_MS
        } else {
            AUTO_REFRESH_DEBOUNCE_MS
        };
        runtime
            .debounce
            .schedule(self, Duration::from_millis(delay), move |section, _| {
                section.apply_queued_refresh();
            });
    }

    /// Apply already-queued pressure immediately for deterministic supersession tests.
    #[cfg(feature = "test-utils")]
    pub fn apply_queued_refresh_for_test(&self) {
        self.apply_queued_refresh();
    }

    /// Set the section-local batch cadence used by lifecycle-sensitive tests.
    #[cfg(feature = "test-utils")]
    pub fn set_reconciliation_batch_delay_for_test(&self, delay: Duration) {
        self.imp()
            .refresh_runtime
            .update_metrics(|m| m.test_reconcile_batch_delay = delay);
    }

    /// Set a worker-side delay before directory and emptiness traversal.
    #[cfg(feature = "test-utils")]
    pub fn set_child_scan_delay_for_test(&self, delay: Duration) {
        self.imp()
            .refresh_runtime
            .update_metrics(|m| m.test_scan_delay = delay);
    }

    /// Return direct active/latest ownership and terminal-publication evidence.
    #[must_use]
    pub(crate) fn child_scan_pressure_evidence(&self) -> WorkspaceScanPressureEvidence {
        let imp = self.imp();
        let refresh = &imp.refresh_runtime;
        let metrics = refresh.metrics();
        let stores = imp.child_stores.borrow();
        let probes = imp.folder_probes.borrow();
        WorkspaceScanPressureEvidence {
            active_scans: stores.active_scan_count(),
            pending_scans: stores.pending_scan_count(),
            admission_waiting_scans: stores.admission_scan_count() + probes.admission_count(),
            process_active_scan_tasks: super::scan_admission::active_scan_tasks(),
            process_scan_task_limit: super::scan_admission::WORKSPACE_SCAN_TASK_LIMIT,
            process_scan_task_high_water: super::scan_admission::scan_task_high_water(),
            dispatch_queue: refresh.scan_dispatch.borrow().queue.len(),
            dispatch_queue_high_water: metrics.scan_dispatch_queue_high_water,
            dispatch_batch_high_water: metrics.scan_dispatch_batch_high_water,
            active_per_store_high_water: metrics.scan_active_per_store_high_water,
            pending_per_store_high_water: metrics.scan_pending_per_store_high_water,
            weak_pending_high_water: metrics.scan_weak_pending_high_water,
            mirror_captures: metrics.scan_mirror_captures,
            cancellation_requests: metrics.scan_cancellation_requests,
            cancelled_terminals: metrics.scan_cancelled_terminals,
            stale_completions: metrics.scan_stale_completions,
            terminal_publications: metrics.scan_terminal_publications,
            active_empty_probes: probes.active_count(),
            pending_empty_probes: probes.pending_count(),
            empty_probe_stale_rejections: metrics.empty_probe_stale_rejections,
            empty_probe_terminal_publications: metrics.empty_probe_terminal_publications,
            child_model_creations: metrics.child_model_creations,
            child_model_probes_discarded: metrics.child_model_probes_discarded,
            child_materializations: metrics.child_materializations,
            pending_materializations: stores.pending_materializations.len(),
            scan_submissions: metrics.scan_submissions,
            registered_child_stores: stores.registered_store_count(),
        }
    }

    fn apply_queued_refresh(&self) {
        let pending_paths = self.take_pending_refresh_paths();
        let mode = self
            .imp()
            .refresh_runtime
            .update_metrics(|m| std::mem::replace(&mut m.pending_mode, PendingRefreshMode::Idle));
        match mode {
            PendingRefreshMode::Idle => return,
            PendingRefreshMode::Paths if pending_paths.is_empty() => return,
            PendingRefreshMode::Full => {
                self.snapshot_refresh_state();
                self.refresh_materialized_view();
                return;
            }
            PendingRefreshMode::Paths => {}
        }

        self.snapshot_refresh_state();

        match self.plan_refresh(&pending_paths) {
            RefreshPlan::Full => self.reload_current_view(),
            RefreshPlan::Directories(directories) => {
                self.queue_refresh_directories(directories);
            }
        }
    }

    /// Surface one recoverable scan failure without repeating the same warning.
    pub(super) fn report_refresh_error(&self, message: &str) {
        {
            let mut diagnostics = self.imp().refresh_runtime.diagnostics.borrow_mut();
            if matches!(
                &diagnostics.last_reported_error,
                RefreshErrorState::Reported(existing) if existing == message
            ) {
                return;
            }
            diagnostics.last_reported_error = RefreshErrorState::Reported(message.to_string());
        }
        self.sync_file_tree_error_state();
        self.emit_message(message, NotificationSeverity::Warning);
    }

    fn clear_refresh_error(&self) {
        self.imp()
            .refresh_runtime
            .diagnostics
            .borrow_mut()
            .last_reported_error = RefreshErrorState::Clear;
        self.sync_file_tree_error_state();
    }

    fn take_pending_refresh_paths(&self) -> HashSet<PathBuf> {
        self.imp().refresh_runtime.pending_paths.take()
    }

    fn snapshot_refresh_state(&self) {
        // Expansion context is maintained live by row transitions and accepted
        // reconciliation, so an in-place refresh only snapshots scalar
        // selection and resets per-run metrics. The full flattened-model
        // derivation remains reserved for genuine model replacement.
        let selected = self.selected_tree_path();
        self.imp().tree_state.borrow_mut().pending_selection = selected;
        self.imp().refresh_runtime.update_metrics(|m| {
            m.reconcile_batch_count = 0;
            m.reconcile_max_batch_rows = 0;
        });
    }

    fn selected_tree_path(&self) -> Option<PathBuf> {
        self.imp()
            .file_tree_view
            .model()
            .and_downcast::<gtk4::SingleSelection>()
            .and_then(|selection| selection.selected_item())
            .and_then(|row| row.downcast::<gtk4::TreeListRow>().ok())
            .and_then(|row| row.item())
            .and_then(|item| item.downcast::<FileTreeItem>().ok())
            .and_then(|item| item.path())
    }

    fn reload_current_view(&self) {
        let folders = self.current_visible_folders();
        let auto_expand = !self.imp().tree_state.borrow().drilldown_stack.is_empty();
        self.load_folder_model(&folders, auto_expand);
    }

    fn refresh_materialized_view(&self) {
        if !self.reconcile_top_level_store_in_place() {
            self.reload_current_view();
            return;
        }

        let mut expanded = self.expanded_store_index().into_iter().collect::<Vec<_>>();
        expanded.sort_by_key(|(path, _)| path.components().count());
        self.queue_refresh_directories(
            expanded
                .into_iter()
                .map(|(path, stores)| RefreshDirectory { path, stores })
                .collect(),
        );
    }

    fn queue_refresh_directories(&self, directories: Vec<RefreshDirectory>) {
        let runtime = &self.imp().refresh_runtime;
        runtime.retire_dispatch();
        let queue_len = {
            let mut dispatch = runtime.scan_dispatch.borrow_mut();
            dispatch
                .queue
                .extend(directories.into_iter().flat_map(|directory| {
                    directory
                        .stores
                        .into_iter()
                        .map(move |store| (directory.path.clone(), store.downgrade()))
                }));
            dispatch.queue.len()
        };
        runtime.update_metrics(|m| {
            m.scan_dispatch_queue_high_water = m.scan_dispatch_queue_high_water.max(queue_len);
        });
        self.dispatch_refresh_scan_batch();
    }

    fn dispatch_refresh_scan_batch(&self) {
        let mut dispatched = 0usize;
        for _ in 0..REFRESH_SCAN_DISPATCH_BATCH {
            let next = self
                .imp()
                .refresh_runtime
                .scan_dispatch
                .borrow_mut()
                .queue
                .pop_front();
            let Some((path, store)) = next else {
                break;
            };
            if let Some(store) = store.upgrade() {
                super::scan_execution::populate_child_store(self, &path, &store);
            }
            dispatched = dispatched.saturating_add(1);
        }
        let refresh = &self.imp().refresh_runtime;
        refresh.update_metrics(|m| {
            m.scan_dispatch_batch_high_water = m.scan_dispatch_batch_high_water.max(dispatched);
        });
        if refresh.scan_dispatch.borrow().queue.is_empty() {
            refresh.scan_dispatch.borrow_mut().phase = ScanDispatchPhase::Idle;
            super::scan_execution::sync_child_scan_busy_state(self);
            return;
        }
        let section_weak = self.downgrade();
        let source = glib::idle_add_local_once(move || {
            if let Some(section) = section_weak.upgrade() {
                section
                    .imp()
                    .refresh_runtime
                    .scan_dispatch
                    .borrow_mut()
                    .phase = ScanDispatchPhase::Idle;
                section.dispatch_refresh_scan_batch();
            }
        });
        self.imp().refresh_runtime.scan_dispatch.borrow_mut().phase =
            ScanDispatchPhase::Scheduled(source);
        super::scan_execution::sync_child_scan_busy_state(self);
    }

    fn plan_refresh(&self, changed_paths: &HashSet<PathBuf>) -> RefreshPlan {
        let current_folder_paths: HashSet<PathBuf> = self
            .current_visible_folders()
            .into_iter()
            .map(|entry| entry.path().to_path_buf())
            .collect();

        let mut expanded_stores = self.expanded_store_index();
        let mut directories = Vec::new();
        for changed_path in changed_paths {
            let Some(dir_path) = Self::refresh_directory_for_path(
                changed_path,
                &current_folder_paths,
                &expanded_stores,
            ) else {
                return RefreshPlan::Full;
            };
            directories.push(dir_path);
        }

        RefreshPlan::Directories(
            minimize_refresh_directories(directories)
                .into_iter()
                .filter_map(|path| {
                    expanded_stores
                        .remove(&path)
                        .map(|stores| RefreshDirectory { path, stores })
                })
                .collect(),
        )
    }

    fn refresh_directory_for_path(
        changed_path: &Path,
        current_folder_paths: &HashSet<PathBuf>,
        expanded_stores: &HashMap<PathBuf, Vec<gtk4::gio::ListStore>>,
    ) -> Option<PathBuf> {
        let mut candidate = Some(changed_path);
        while let Some(path) = candidate {
            let is_workspace_folder = current_folder_paths.contains(path);
            if is_workspace_folder && path == changed_path {
                return None;
            }
            if expanded_stores.contains_key(path) {
                return Some(path.to_path_buf());
            }
            if is_workspace_folder {
                return None;
            }
            candidate = path.parent();
        }
        None
    }

    fn expanded_store_index(&self) -> HashMap<PathBuf, Vec<gtk4::gio::ListStore>> {
        let Some(tree_model) = self.imp().tree_state.borrow().tree_model.as_ref().cloned() else {
            return HashMap::new();
        };

        let mut stores = HashMap::<PathBuf, Vec<gtk4::gio::ListStore>>::new();
        for index in 0..tree_model.n_items() {
            let Some(row) = tree_model.item(index).and_downcast::<gtk4::TreeListRow>() else {
                continue;
            };
            if !row.is_expanded() {
                continue;
            }
            let Some(item) = row.item().and_downcast::<FileTreeItem>() else {
                continue;
            };
            if !item.is_dir() {
                continue;
            }
            let Some(path) = item.path() else {
                continue;
            };
            let Some(store) = row
                .children()
                .and_then(|children| children.downcast::<gtk4::gio::ListStore>().ok())
            else {
                continue;
            };
            stores.entry(path).or_default().push(store);
        }
        stores
    }

    pub(super) fn current_visible_folders(&self) -> Vec<FolderTreeEntry> {
        let tree = self.imp().tree_state.borrow();
        tree.drilldown_stack.last().cloned().map_or_else(
            || tree.original_folders.clone(),
            |path| vec![FolderTreeEntry::Directory { path }],
        )
    }

    fn reconcile_top_level_store_in_place(&self) -> bool {
        let Some(top_level_store) = self
            .imp()
            .tree_state
            .borrow()
            .top_level_store
            .as_ref()
            .cloned()
        else {
            return false;
        };

        let current_folders = snapshot_folder_rows(&top_level_store);
        let desired_folders = {
            let tree = self.imp().tree_state.borrow();
            let visible_folders = tree.drilldown_stack.last().cloned().map_or_else(
                || tree.original_folders.clone(),
                |path| vec![FolderTreeEntry::Directory { path }],
            );
            desired_folder_rows(
                &visible_folders,
                &current_folders,
                &tree.workspace_folder_ids,
                tree.drilldown_stack.is_empty(),
            )
        };
        if current_folders != desired_folders {
            let removed_paths = current_folders
                .iter()
                .filter(|current| {
                    !desired_folders
                        .iter()
                        .any(|desired| desired.path == current.path)
                })
                .map(|row| row.path.clone())
                .collect::<Vec<_>>();

            super::scan_execution::retire_dir_subtrees(self, &removed_paths);

            let prefix = common_folder_prefix_len(&current_folders, &desired_folders);
            let suffix =
                common_folder_suffix_len(&current_folders[prefix..], &desired_folders[prefix..]);
            let removed = current_folders.len().saturating_sub(prefix + suffix);
            let replacement = build_folder_items(
                &desired_folders[prefix..desired_folders.len().saturating_sub(suffix)],
            );
            #[expect(
                clippy::cast_possible_truncation,
                reason = "The visible folder-row store is bounded to realistic workspace sizes before converting to u32"
            )]
            top_level_store.splice(prefix as u32, removed as u32, &replacement);
            self.recache_top_level_store(&top_level_store);
            super::scan_execution::schedule_child_state_restore(self);
        }

        self.schedule_top_level_folder_empty_checks(&top_level_store);
        self.sync_workspace_folder_reorder_handles();
        self.sync_file_row_states();
        true
    }

    fn schedule_top_level_folder_empty_checks(&self, top_level_store: &gtk4::gio::ListStore) {
        if !self.imp().tree_state.borrow().drilldown_stack.is_empty() {
            return;
        }

        let visibility = super::folder_execution::current_entry_visibility();
        for index in 0..top_level_store.n_items() {
            if let Some(item) = top_level_store.item(index).and_downcast::<FileTreeItem>()
                && item.is_dir()
                && let Some(folder_path) = item.shared_path()
            {
                if super::folder_execution::top_level_folder_row_is_expanded(self, index) {
                    continue;
                }
                super::folder_execution::schedule_folder_empty_check(
                    self,
                    top_level_store,
                    &item,
                    folder_path,
                    index,
                    visibility.clone(),
                );
            }
        }
    }
}

fn minimize_refresh_directories(mut directories: Vec<PathBuf>) -> Vec<PathBuf> {
    directories.sort_unstable();
    directories.dedup();

    let mut unique = Vec::<PathBuf>::new();
    for dir in directories {
        if unique
            .last()
            .is_some_and(|existing| dir.starts_with(existing))
        {
            continue;
        }
        unique.push(dir);
    }
    unique
}

fn snapshot_folder_rows(store: &gtk4::gio::ListStore) -> Vec<FolderRowState> {
    let mut rows = Vec::with_capacity(store.n_items() as usize);
    for index in 0..store.n_items() {
        if let Some(item) = store
            .item(index)
            .and_then(|obj| obj.downcast::<FileTreeItem>().ok())
            && let Some(path) = item.path()
        {
            rows.push(FolderRowState {
                path,
                is_dir: item.is_dir(),
                emptiness: item.emptiness(),
                workspace_folder_id: item.workspace_folder_id(),
            });
        }
    }
    rows
}

fn desired_folder_rows(
    folders: &[FolderTreeEntry],
    current_rows: &[FolderRowState],
    workspace_folder_ids: &HashMap<PathBuf, WorkspaceFolderId>,
    include_workspace_folder_ids: bool,
) -> Vec<FolderRowState> {
    folders
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let workspace_folder_id = if include_workspace_folder_ids && entry.is_dir() {
                workspace_folder_ids.get(entry.path()).cloned()
            } else {
                None
            };
            FolderRowState {
                path: entry.path().to_path_buf(),
                is_dir: entry.is_dir(),
                emptiness: if let Some(current) = current_rows.get(index)
                    && current.path == entry.path()
                    && current.is_dir == entry.is_dir()
                {
                    current.emptiness
                } else {
                    super::DirectoryEmptiness::Unchecked
                },
                workspace_folder_id,
            }
        })
        .collect()
}

fn build_folder_items(rows: &[FolderRowState]) -> Vec<FileTreeItem> {
    rows.iter()
        .map(|row| {
            if row.is_dir
                && let Some(folder_id) = row.workspace_folder_id.as_ref()
            {
                FileTreeItem::new_workspace_folder(
                    row.path.clone(),
                    folder_id.clone(),
                    row.emptiness,
                )
            } else {
                FileTreeItem::new(row.path.clone(), row.is_dir, row.emptiness)
            }
        })
        .collect()
}

fn common_folder_prefix_len(current: &[FolderRowState], desired: &[FolderRowState]) -> usize {
    current
        .iter()
        .zip(desired.iter())
        .take_while(|(left, right)| left == right)
        .count()
}

fn common_folder_suffix_len(current: &[FolderRowState], desired: &[FolderRowState]) -> usize {
    current
        .iter()
        .rev()
        .zip(desired.iter().rev())
        .take_while(|(left, right)| left == right)
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refresh_directory_minimization_keeps_only_shallowest_ancestors() {
        let directories = vec![
            PathBuf::from("/workspace/zeta"),
            PathBuf::from("/workspace/alpha/nested"),
            PathBuf::from("/workspace/alpha"),
            PathBuf::from("/workspace/zeta/deep/file"),
            PathBuf::from("/workspace/alpha"),
        ];

        assert_eq!(
            minimize_refresh_directories(directories),
            vec![
                PathBuf::from("/workspace/alpha"),
                PathBuf::from("/workspace/zeta")
            ]
        );
    }

    #[test]
    fn refresh_directory_minimization_handles_the_shared_path_cap() {
        let directories = (0..WORKSPACE_WATCH_PATH_CAP)
            .rev()
            .map(|index| PathBuf::from(format!("/workspace/{index:04}")))
            .collect();

        let minimized = minimize_refresh_directories(directories);

        assert_eq!(minimized.len(), WORKSPACE_WATCH_PATH_CAP);
        assert!(minimized.windows(2).all(|pair| pair[0] < pair[1]));
    }
}
