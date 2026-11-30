// SPDX-License-Identifier: GPL-3.0-or-later

//! `execution` role for the workspace tree workflow's directory-scan stage order.
//!
//! # Role
//!
//! This is the **execution** coordination role for scanning: the child scan worker,
//! child-store identity, the mirror generation and its bounded `splice()`
//! reconciliation, directory-state clearing, and the deferred expansion restore. It
//! stays in the driving adapter layer because it constructs GTK models
//! (`gio::ListStore`) and schedules main-loop batch appends; the filesystem scan
//! itself lives in `services::file_tree` as plain Rust data.
//!
//! Renamed from the pre-convention `tree_loading.rs`, which was **not one
//! coordination job**. Its admission gate moved to `scan_admission.rs` and its
//! drag-hover shield to `reorder_execution.rs`; what remains here is one job.
//!
//! # This module no longer starts scans at create time
//!
//! `build_children_model` is the `GtkTreeListModel` create function, but it only
//! returns an empty `gio::ListStore` and queues a weak handle into
//! `materialization_execution`. The `Priority::HIGH` materialization drain is the
//! entry point that reaches `populate_child_store` for actually expanded rows
//! (ledger A135). The workflow's evidence surface MUST NOT reach either
//! `build_children_model` or `materialization_execution`, directly or transitively:
//! reading evidence must not materialize toolkit state, start a scan, or queue a
//! watcher restart. Derive observations from `expanded_paths` instead, which is
//! the authoritative live set.
//!
//! # Expansion-state contract
//!
//! `schedule_child_state_restore` defers a restore, and its `expanded_paths` borrow
//! lives **inside** the deferred closure rather than in the scheduling scope, so a
//! user collapse between scheduling and the callback is never resurrected. Keep that
//! placement.

use super::LushtextWorkspaceSection;
use super::imp::ItemLocation;
use super::scan_admission;
use crate::ui::accessibility;
use crate::ui::sidebar::policy::{
    WorkspaceScanFinish as ChildScanFinish, WorkspaceScanFlight,
    WorkspaceScanSubmission as ChildScanSubmission, WorkspaceScanTicket as ChildScanTicket,
};
use glib::subclass::prelude::ObjectSubclassIsExt;
use gtk4::prelude::*;
use gtk4::{gio, glib};
use lushtext_model::budgets::list_budget::turn_continues;
use lushtext_model::values::{MirrorGeneration, SharedPath};
use lushtext_model::workspace::workspace_visibility::WorkspaceEntryVisibility;
use lushtext_services::coordination::notifications::NotificationSeverity;
use lushtext_services::workspace::file_tree::{
    DirectoryEmptiness, DirectoryPlaceholder, DirectoryReconciliationPlan, DirectoryRowState,
    DirectoryScanStatus, plan_directory_reconciliation,
};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::super::file_tree_item::FileTreeItem;

struct ChildScanOutcome {
    cancelled: bool,
    error: Option<String>,
    /// The budget row's counts when the retained-byte budget cut the listing.
    limited: Option<(usize, usize)>,
    plan: Option<DirectoryReconciliationPlan>,
}

pub(super) struct ActiveChildScan {
    ticket: ChildScanTicket,
    path: SharedPath,
    token: Arc<AtomicBool>,
}

pub(super) struct PendingChildScan {
    ticket: ChildScanTicket,
    path: SharedPath,
    store: glib::WeakRef<gio::ListStore>,
    lookahead_cap: usize,
    visibility: WorkspaceEntryVisibility,
}

/// Phase of per-load stale cache purging and capacity reservation before splicing.
enum ReconcileCacheStep {
    PurgeStale(Vec<PathBuf>, usize),
    Reserve(usize),
    Ready,
}

/// How one multi-batch reconciliation splices around existing rows.
enum ReconcileSpliceMode {
    Replace(usize),
    AroundKept(usize, usize),
}

/// Batch cadence for multi-turn reconciliation.
#[derive(Clone, Copy, Eq, PartialEq)]
enum ReconcilePace {
    WarmUp,
    Steady,
}

/// Optional trailing loading placeholder shown while multi-turn batches remain.
enum ReconcileLoadingRow {
    None,
    Active(FileTreeItem, usize),
}

struct ChildReconcileProgress {
    position: usize,
    inserted: usize,
    replacement: VecDeque<DirectoryRowState>,
    mirror_generation: MirrorGeneration,
    loading_row: ReconcileLoadingRow,
    pace: ReconcilePace,
    cache_step: ReconcileCacheStep,
    splice_mode: ReconcileSpliceMode,
}

impl ChildReconcileProgress {
    /// Store position of the next inserted row: after the kept rows once the
    /// rows before them are in.
    fn insert_position(&self) -> usize {
        let skip = match self.splice_mode {
            ReconcileSpliceMode::AroundKept(before_kept, kept_rows)
                if self.inserted >= before_kept =>
            {
                kept_rows
            }
            _ => 0,
        };
        self.position
            .saturating_add(self.inserted)
            .saturating_add(skip)
    }

    /// At most `batch_rows`, and never across the kept rows: a batch ends
    /// where they start.
    fn batch_limit(&self, batch_rows: usize) -> usize {
        match self.splice_mode {
            ReconcileSpliceMode::AroundKept(before_kept, _) if self.inserted < before_kept => {
                batch_rows.min(before_kept - self.inserted)
            }
            _ => batch_rows,
        }
    }

    /// Rows the listing shows so far: the inserted ones plus the kept ones.
    fn listed_rows(&self) -> usize {
        let kept = match self.splice_mode {
            ReconcileSpliceMode::AroundKept(_, kept_rows) => kept_rows,
            ReconcileSpliceMode::Replace(_) => 0,
        };
        self.inserted.saturating_add(kept)
    }
}

/// The retained-byte budget a directory scan applies: the workflow policy's,
/// unless a widget test or a smoke binary lowers it.
fn directory_retained_bytes() -> u64 {
    let mut bytes = crate::ui::sidebar::policy::SIDEBAR_DIRECTORY_RETAINED_BYTES;
    if let Some(smoke) =
        lushtext_services::instrumentation::smoke_list_budgets::sidebar_directory_retained_bytes()
    {
        bytes = smoke;
    }
    #[cfg(feature = "test-utils")]
    if let Some(test) = crate::ui::sidebar::test_policy::directory_retained_bytes_override() {
        bytes = test;
    }
    bytes
}

/// Rows one batch splices when populating a directory tree. A turn applies
/// batches while `model::list_budget::turn_continues` holds; one batch splice
/// costs well under a millisecond however large the store (GTK axiom A88).
///
/// Kind: cap; a power of two, rounded down.
const CHILD_APPEND_BATCH_SIZE: usize = 256;
/// Stale cached rows one unit of a load's purge forgets (see
/// `ChildReconcileProgress::stale_cache_rows`).
///
/// Kind: cap; a power of two, rounded down.
const STALE_CACHE_ROWS_PER_UNIT: usize = 4 * 1024;

/// Items a retiring listing's store, or rows its mirror, drop per unit; a
/// turn runs units while `model::list_budget::turn_continues` holds.
///
/// Kind: cap; a power of two, rounded down.
const RETIRED_LISTING_ROWS_PER_UNIT: usize = 4 * 1024;

/// A collapsed directory's listing on its way out: the child store GTK no
/// longer shows, which nothing else holds, and the plain row mirror that
/// projected it. Both are emptied in slices, so no dispatch finalizes a
/// whole listing (ledger A91).
pub(super) struct RetiringListing {
    store: gio::ListStore,
    mirror: Vec<DirectoryRowState>,
}

/// Rows per batch, one batch per frame, while a directory that was empty
/// (or refilling around a kept run) receives its first
/// `CHILD_APPEND_BATCH_SIZE` rows (see `ChildReconcileProgress::warming_up`).
///
/// Kind: cap; a power of two, rounded down.
const FIRST_BATCH_ROWS: usize = 32;
/// Changed rows at or below one batch retain the calibrated direct splice path.
///
/// Kind: cap; a power of two, rounded down.
const CHILD_RECONCILE_DIRECT_ROWS: usize = CHILD_APPEND_BATCH_SIZE;

/// Build an empty child model for GTK's `GtkTreeListModel` create callback and
/// queue it for deferred materialization.
///
/// Only stores GTK installs via `set_expanded(true)` survive until the
/// `Priority::HIGH` drain runs; probe stores discarded by `is_expandable()`
/// never trigger registration or filesystem I/O (ledger A135).
pub(super) fn build_children_model(
    section: &LushtextWorkspaceSection,
    dir_path: &Path,
) -> gio::ListStore {
    if super::reorder_execution::folder_reorder_drag_is_active() {
        return super::reorder_execution::empty_children_model_for_drag_hover(section, dir_path);
    }

    // ListStore is GObject's observable list; TreeListModel/ListView react when
    // rows are appended or replaced.
    let store = gio::ListStore::new::<FileTreeItem>();
    super::materialization_execution::enqueue_child_store_materialization(
        section, dir_path, &store,
    );
    store
}

/// Reuse an existing child store when a refresh only needs to reload one subtree.
pub(super) fn populate_child_store(
    section: &LushtextWorkspaceSection,
    dir_path: &Path,
    store: &gio::ListStore,
) {
    let path = SharedPath::from(dir_path);
    {
        let refresh = &section.imp().refresh_runtime;
        refresh.update_metrics(|m| m.scan_submissions = m.scan_submissions.saturating_add(1));
        let mut diagnostics = refresh.diagnostics.borrow_mut();
        let count = diagnostics
            .scan_submissions_by_path
            .entry(path.to_path_buf())
            .or_insert(0);
        *count = count.saturating_add(1);
    }
    let store_key = child_store_key(store);
    ensure_child_store_identity(section, store);
    let lifetime = section.imp().flags().child_scan_lifetime.raw();
    let (submission, flight_metrics) = {
        let mut stores = section.imp().child_stores.borrow_mut();
        let slot = stores.slots.entry(store_key).or_default();
        slot.store_path = Some(path.to_path_buf());
        let flight = slot.flight.get_or_insert_with(WorkspaceScanFlight::default);
        let submission = flight.submit(lifetime);
        (submission, flight.metrics())
    };
    section
        .imp()
        .tree_state
        .borrow_mut()
        .dir_stores
        .insert(path.to_path_buf(), store.downgrade());
    let settings = crate::ui::settings_writes::shared();
    let lookahead_cap =
        settings.uint(crate::config::keys::WORKSPACE_EMPTY_FOLDER_LOOKAHEAD_CAP) as usize;
    let visibility = crate::ui::workspace_visibility::workspace_entry_visibility(&settings);
    section.imp().refresh_runtime.update_metrics(|m| {
        m.scan_active_per_store_high_water = m
            .scan_active_per_store_high_water
            .max(flight_metrics.active_high_water);
        m.scan_pending_per_store_high_water = m
            .scan_pending_per_store_high_water
            .max(flight_metrics.pending_high_water);
    });
    let ticket = match submission {
        ChildScanSubmission::Start(ticket) | ChildScanSubmission::QueueLatest { ticket, .. } => {
            ticket
        }
    };
    let request = PendingChildScan {
        ticket,
        path,
        store: store.downgrade(),
        lookahead_cap,
        visibility,
    };

    match submission {
        ChildScanSubmission::Start(_) => start_child_scan(section, store_key, request),
        ChildScanSubmission::QueueLatest { cancel_active, .. } => {
            let cancelled_before_admission = {
                let mut stores = section.imp().child_stores.borrow_mut();
                let slot = stores.slots.entry(store_key).or_default();
                slot.pending_scan = Some(request);
                let matches = slot
                    .admission_scan
                    .as_ref()
                    .is_some_and(|w| w.ticket == cancel_active);
                if matches {
                    slot.admission_scan = None;
                }
                matches
            };
            section.imp().refresh_runtime.update_metrics(|m| {
                m.scan_weak_pending_high_water = 1;
                m.scan_cancellation_requests = m.scan_cancellation_requests.saturating_add(1);
            });
            if cancelled_before_admission {
                finish_child_scan(section, store_key, cancel_active);
            } else {
                let token = section
                    .imp()
                    .child_stores
                    .borrow()
                    .slots
                    .get(&store_key)
                    .and_then(|s| s.active_scan.as_ref())
                    .filter(|active| active.ticket == cancel_active)
                    .map(|active| Arc::clone(&active.token));
                if let Some(token) = token {
                    token.store(true, Ordering::Release);
                }
                if cancel_store_reconciliation(section, store_key) {
                    finish_child_scan(section, store_key, cancel_active);
                } else {
                    sync_child_scan_busy_state(section);
                }
            }
        }
    }
}

/// Admit one compact request, upgrading its weak store and capturing the mirror now.
pub(super) fn start_child_scan(
    section: &LushtextWorkspaceSection,
    store_key: lushtext_model::values::StoreKey,
    request: PendingChildScan,
) {
    let lifetime = section.imp().flags().child_scan_lifetime.raw();
    let valid = {
        let stores = section.imp().child_stores.borrow();
        let slot = stores.slots.get(&store_key);
        let is_active = slot
            .and_then(|s| s.flight.as_ref())
            .is_some_and(|flight| flight.active() == Some(request.ticket));
        let matches_path = slot
            .and_then(|s| s.store_path.as_deref())
            .is_some_and(|path| path == request.path.as_path());
        is_active && request.ticket.lifetime == lifetime && matches_path
    };
    if !valid {
        finish_child_scan(section, store_key, request.ticket);
        return;
    }
    let Some(permit) = scan_admission::try_acquire_workspace_scan_permit() else {
        let mut stores = section.imp().child_stores.borrow_mut();
        stores.slots.entry(store_key).or_default().admission_scan = Some(request);
        drop(stores);
        scan_admission::arm_workspace_scan_admission_retry(section);
        sync_child_scan_busy_state(section);
        return;
    };
    if let Some(slot) = section
        .imp()
        .child_stores
        .borrow_mut()
        .slots
        .get_mut(&store_key)
    {
        slot.admission_scan = None;
    }
    let Some(store) = request.store.upgrade() else {
        drop(permit);
        finish_child_scan(section, store_key, request.ticket);
        return;
    };
    if !child_store_identity_matches(section, store_key, &store) {
        drop(permit);
        finish_child_scan(section, store_key, request.ticket);
        return;
    }

    // A load this scan supersedes may have left its loading row: remove it
    // before the mirror is captured, or the new plan would find no common
    // suffix past it and replace (deselect) every row after the change.
    retire_stale_loading_row(section, &store, store_key);
    let cancel = Arc::new(AtomicBool::new(false));
    let (current_rows, mirror_generation) = {
        let mut stores = section.imp().child_stores.borrow_mut();
        let slot = stores.slots.entry(store_key).or_default();
        if slot.row_mirror.is_none() {
            slot.row_mirror = Some(snapshot_child_rows(&store));
        }
        slot.active_scan = Some(ActiveChildScan {
            ticket: request.ticket,
            path: request.path.clone(),
            token: Arc::clone(&cancel),
        });
        (
            slot.row_mirror.clone().unwrap_or_default(),
            slot.mirror_generation,
        )
    };
    section.imp().refresh_runtime.update_metrics(|m| {
        m.scan_active_per_store_high_water = 1;
        m.scan_mirror_captures = m.scan_mirror_captures.saturating_add(1);
    });
    sync_child_scan_busy_state(section);

    let section_weak = section.downgrade();
    let path = request.path;
    let ticket = request.ticket;
    let lookahead_cap = request.lookahead_cap;
    let visibility = request.visibility;
    let scan_budget = crate::ui::sidebar::policy::sidebar_scan_budget(
        lushtext_model::values::Bytes::from_bytes(directory_retained_bytes()),
    );
    #[cfg(feature = "test-utils")]
    let scan_delay = section.imp().refresh_runtime.metrics().test_scan_delay;
    gtk_lush_tasks::spawn_blocking_then(
        (store, path.clone(), Arc::clone(&cancel), permit),
        move || {
            #[cfg(feature = "test-utils")]
            if !scan_delay.is_zero() {
                std::thread::sleep(scan_delay);
            }
            let scan = lushtext_services::workspace::file_tree::scan_sidebar_directory(
                &path,
                scan_budget,
                lookahead_cap,
                || cancel.load(Ordering::Acquire),
                &visibility,
            );
            let limited = scan
                .is_truncated()
                .then_some((scan.entries.len(), scan.examined_entries));
            let cancelled = scan.is_cancelled();
            let error = match scan.status {
                DirectoryScanStatus::Failed(error) => Some(error),
                _ => None,
            };
            let plan = (!cancelled && error.is_none()).then(|| {
                let desired_rows = desired_child_rows(scan.entries, limited);
                plan_directory_reconciliation(&current_rows, &desired_rows)
            });
            ChildScanOutcome {
                cancelled,
                error,
                limited,
                plan,
            }
        },
        move |(store, path, cancel, _permit), scan| {
            let Some(section) = section_weak.upgrade() else {
                return;
            };
            if scan.cancelled {
                section.imp().refresh_runtime.update_metrics(|m| {
                    m.scan_cancelled_terminals = m.scan_cancelled_terminals.saturating_add(1);
                });
                finish_child_scan(&section, store_key, ticket);
                return;
            }
            if !child_scan_is_active(&section, store_key, ticket, &store, &cancel) {
                section.imp().refresh_runtime.update_metrics(|m| {
                    m.scan_stale_completions = m.scan_stale_completions.saturating_add(1);
                });
                finish_child_scan(&section, store_key, ticket);
                return;
            }

            if let Some(error) = scan.error {
                section.report_refresh_error(&format!("Workspace refresh failed: {error}"));
                section.recache_child_store(&path, &store);
                finish_child_scan(&section, store_key, ticket);
                return;
            }

            let Some(plan) = scan.plan else {
                finish_child_scan(&section, store_key, ticket);
                return;
            };
            apply_scanned_children(
                &section,
                ScannedChildrenPlan {
                    store,
                    dir_path: path,
                    token: cancel,
                    ticket,
                    mirror_generation,
                    plan,
                    limited: scan.limited,
                },
            );
        },
    );
}

/// Retire cached rows, child stores, and in-flight scans for `roots` with one pass per state map.
pub(super) fn retire_dir_subtrees(section: &LushtextWorkspaceSection, roots: &[PathBuf]) {
    if roots.is_empty() {
        return;
    }
    let imp = section.imp();
    let root_set = roots.iter().cloned().collect::<HashSet<_>>();
    let under_removed_root =
        |path: &Path| path.ancestors().any(|ancestor| root_set.contains(ancestor));
    super::materialization_execution::retire_materializations_under_roots(section, &root_set);
    super::folder_execution::cancel_folder_empty_probes_under_roots(section, &root_set);
    let removed_store_keys = {
        let stores = imp.child_stores.borrow();
        stores
            .slots
            .iter()
            .filter_map(|(key, slot)| {
                slot.store_path
                    .as_deref()
                    .is_some_and(under_removed_root)
                    .then_some(*key)
            })
            .collect::<HashSet<_>>()
    };
    for store_key in &removed_store_keys {
        cancel_child_store_runtime(section, *store_key);
    }
    let dropped_slots = {
        let mut stores = imp.child_stores.borrow_mut();
        stores.cache_owners.retain(|p, _| !under_removed_root(p));
        removed_store_keys
            .iter()
            .filter_map(|key| stores.slots.remove(key))
            .collect::<Vec<_>>()
    };
    drop(dropped_slots);
    {
        let mut tree = imp.tree_state.borrow_mut();
        // Accepted removals retire expansion intent for the affected subtrees so a
        // later refresh cannot resurrect paths that no longer exist.
        tree.expanded_paths.retain(|p| !under_removed_root(p));
        let removed_child_paths: Vec<_> = tree
            .child_paths
            .iter()
            .filter(|(path, _)| under_removed_root(path))
            .flat_map(|(_, paths)| paths.clone())
            .collect();
        tree.child_paths.retain(|p, _| !under_removed_root(p));
        tree.dir_rows.retain(|p, _| !under_removed_root(p));
        tree.dir_stores.retain(|p, _| !under_removed_root(p));
        tree.item_locations
            .retain(|path, _| root_set.contains(path) || !under_removed_root(path));
        for path in removed_child_paths {
            tree.forget_visible_path_occurrence(&path);
        }
    }

    section.release_retained_child_stores(under_removed_root);

    sync_child_scan_busy_state(section);
}

/// Retire `store`, which the section held for a directory GTK no longer
/// shows through it. A store anyone else still holds (GTK through another
/// row, an in-flight scan, a load's next batch) is only let go, so whoever
/// holds it disposes it as before; a store only the section holds loses its
/// scan runtime and mirror bookkeeping now and is emptied in slices.
fn retire_child_store(section: &LushtextWorkspaceSection, store: gio::ListStore) {
    if store.ref_count() > 1 {
        return;
    }
    if super::materialization_execution::retire_materializations_for_store(section, &store) {
        sync_child_scan_busy_state(section);
    }
    let store_key = child_store_key(&store);
    cancel_child_store_runtime(section, store_key);
    let imp = section.imp();
    let needs_retirement_source = {
        let mut stores = imp.child_stores.borrow_mut();
        let mirror = stores
            .slots
            .remove(&store_key)
            .and_then(|s| s.row_mirror)
            .unwrap_or_default();
        stores
            .retiring_child_stores
            .push_back(RetiringListing { store, mirror });
        stores.retirement_source.is_none()
    };
    if !needs_retirement_source {
        return;
    }
    let section_weak = section.downgrade();
    // `G_PRIORITY_LOW`: one main-loop iteration dispatches every ready source
    // of its top priority together (ledger A81), so at the default priority a
    // retirement turn stacks onto a directory's load turn; re-expanding a
    // collapsed 131,072-entry directory measured 17.5–23.0 ms iterations that
    // way. At low priority it runs only in iterations nothing else needs.
    let source =
        glib::timeout_add_local_full(Duration::from_millis(1), glib::Priority::LOW, move || {
            let Some(section) = section_weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if drain_retiring_listings(&section) {
                return glib::ControlFlow::Continue;
            }
            section
                .imp()
                .child_stores
                .borrow_mut()
                .retirement_source
                .take();
            glib::ControlFlow::Break
        });
    imp.child_stores.borrow_mut().retirement_source = Some(source);
}

/// One turn of listing retirement: drop retired items and mirror rows in
/// units of `RETIRED_LISTING_ROWS_PER_UNIT` while the turn's slice lasts,
/// releasing each listing once empty. Returns whether any remain.
fn drain_retiring_listings(section: &LushtextWorkspaceSection) -> bool {
    let started_us = glib::monotonic_time();
    let mut units = 0usize;
    loop {
        let elapsed = lushtext_model::values::Micros::from_us(
            u64::try_from(glib::monotonic_time().saturating_sub(started_us)).unwrap_or(0),
        );
        if !turn_continues(elapsed, units) {
            return true;
        }
        // Take the listing out of the queue while its slice drops, so no
        // borrow is held across the store's `items-changed` or a drop.
        let Some(mut listing) = section
            .imp()
            .child_stores
            .borrow_mut()
            .retiring_child_stores
            .pop_front()
        else {
            return false;
        };
        let items = listing.store.n_items();
        if items > 0 {
            let unit = u32::try_from(RETIRED_LISTING_ROWS_PER_UNIT).unwrap_or(u32::MAX);
            let take = items.min(unit);
            listing
                .store
                .splice(items - take, take, &[] as &[glib::Object]);
        } else if !listing.mirror.is_empty() {
            let keep = listing
                .mirror
                .len()
                .saturating_sub(RETIRED_LISTING_ROWS_PER_UNIT);
            listing.mirror.truncate(keep);
        }
        units += 1;
        if listing.store.n_items() > 0 || !listing.mirror.is_empty() {
            section
                .imp()
                .child_stores
                .borrow_mut()
                .retiring_child_stores
                .push_front(listing);
        }
    }
}

/// Retire all cached tree-loading listings before reloading or disposing the section.
pub(super) fn retire_all_dir_listings(section: &LushtextWorkspaceSection) {
    let imp = section.imp();
    imp.update_flags(|f| f.child_scan_lifetime = f.child_scan_lifetime.wrapping_next());
    super::materialization_execution::retire_all_materializations(section);
    section.release_retained_child_stores(|_| true);

    let (slots, probe_slots, admission_source) = {
        let mut stores = imp.child_stores.borrow_mut();
        stores.cache_owners.clear();
        let slots = std::mem::take(&mut stores.slots);
        drop(stores);
        let mut probes = imp.folder_probes.borrow_mut();
        let probe_slots = std::mem::take(&mut probes.slots);
        let admission_source = probes.admission_source.take();
        (slots, probe_slots, admission_source)
    };
    if let Some(source) = admission_source {
        source.remove();
    }
    for (_, mut slot) in probe_slots {
        if let Some(mut flight) = slot.flight.take() {
            flight.cancel_all();
        }
    }
    for (_, mut slot) in slots {
        if let Some(active) = slot.active_scan.take() {
            active.token.store(true, Ordering::Release);
        }
        if let Some(mut flight) = slot.flight.take() {
            flight.cancel_all();
        }
        if let Some((_, source)) = slot.reconcile_source.take() {
            source.remove();
        }
    }
    imp.refresh_runtime.retire_dispatch();
    let cleared_tree_data = {
        let mut tree = imp.tree_state.borrow_mut();
        (
            std::mem::take(&mut tree.dir_rows),
            std::mem::take(&mut tree.dir_stores),
            std::mem::take(&mut tree.child_paths),
            std::mem::take(&mut tree.item_locations),
            std::mem::take(&mut tree.folder_paths),
        )
    };
    drop(cleared_tree_data);
    sync_child_scan_busy_state(section);
}

/// Release one active scan and admit only its latest weak pending request.
fn finish_child_scan(
    section: &LushtextWorkspaceSection,
    store_key: lushtext_model::values::StoreKey,
    ticket: ChildScanTicket,
) {
    let active_token = {
        let mut stores = section.imp().child_stores.borrow_mut();
        let Some(slot) = stores.slots.get_mut(&store_key) else {
            return;
        };
        if slot
            .active_scan
            .as_ref()
            .is_some_and(|active| active.ticket == ticket)
        {
            slot.active_scan.take().map(|a| a.token)
        } else {
            None
        }
    };
    if let Some(token) = active_token {
        cancel_store_reconciliation_if_token(section, store_key, &token);
    }
    let latest = {
        let mut stores = section.imp().child_stores.borrow_mut();
        let Some(slot) = stores.slots.get_mut(&store_key) else {
            return;
        };
        let finish = slot
            .flight
            .as_mut()
            .map_or(ChildScanFinish::Stale, |flight| flight.finish(ticket));
        match finish {
            ChildScanFinish::StartLatest(latest) => {
                let request = slot
                    .pending_scan
                    .take()
                    .filter(|request| request.ticket == latest);
                if request.is_none()
                    && let Some(flight) = slot.flight.as_mut()
                {
                    flight.cancel_all();
                }
                request
            }
            ChildScanFinish::Stale | ChildScanFinish::Terminal => None,
        }
    };
    sync_child_scan_busy_state(section);
    if let Some(request) = latest {
        start_child_scan(section, store_key, request);
    }
}

/// Mirror child directory scan activity into the tree's accessible busy state.
pub(super) fn sync_child_scan_busy_state(section: &LushtextWorkspaceSection) {
    let busy = child_scan_blocks_readiness(section);
    let refresh = &section.imp().refresh_runtime;
    accessibility::set_busy(&*section.imp().file_tree_view, busy);
    if !busy
        && refresh.update_metrics(|m| {
            std::mem::replace(
                &mut m.manual_refresh,
                super::refresh_execution::RefreshAnnouncement::Silent,
            )
        }) == super::refresh_execution::RefreshAnnouncement::ManualPending
    {
        section.emit_message("Workspace folders refreshed", NotificationSeverity::Info);
    }
}

pub(super) fn child_scan_blocks_readiness(section: &LushtextWorkspaceSection) -> bool {
    let imp = section.imp();
    if super::materialization_execution::has_live_pending_materializations(section) {
        return true;
    }
    let child_busy = imp.child_stores.borrow().slots.values().any(|s| {
        s.active_scan.is_some()
            || s.pending_scan.is_some()
            || s.admission_scan.is_some()
            || s.reconcile_source.is_some()
    });
    if child_busy {
        return true;
    }
    let probe_busy = imp
        .folder_probes
        .borrow()
        .slots
        .values()
        .any(|s| s.active.is_some() || s.pending.is_some() || s.admission.is_some());
    probe_busy
        || !imp.refresh_runtime.scan_dispatch.borrow().queue.is_empty()
        || imp.refresh_runtime.is_dispatch_scheduled()
}

/// Check whether a pending child-scan callback still belongs to the current expanded row.
fn child_scan_is_active(
    section: &LushtextWorkspaceSection,
    store_key: lushtext_model::values::StoreKey,
    ticket: ChildScanTicket,
    store: &gio::ListStore,
    token: &Arc<AtomicBool>,
) -> bool {
    if token.load(Ordering::Acquire) {
        return false;
    }
    if child_store_key(store) != store_key
        || !child_store_identity_matches(section, store_key, store)
    {
        return false;
    }
    let lifetime = section.imp().flags().child_scan_lifetime.raw();
    let stores = section.imp().child_stores.borrow();
    let Some(slot) = stores.slots.get(&store_key) else {
        return false;
    };
    let owns_current_flight = slot
        .flight
        .as_ref()
        .is_some_and(|flight| flight.is_current(ticket, lifetime));
    let current_path = slot.store_path.as_deref();
    let owns_active_payload = slot.active_scan.as_ref().is_some_and(|active| {
        active.ticket == ticket
            && current_path == Some(active.path.as_path())
            && Arc::ptr_eq(&active.token, token)
    });
    owns_current_flight && owns_active_payload
}

pub(super) fn child_store_key(store: &gio::ListStore) -> lushtext_model::values::StoreKey {
    crate::ui::store_key(store)
}

/// Reject state left behind when GLib reuses a released store's raw address.
fn ensure_child_store_identity(section: &LushtextWorkspaceSection, store: &gio::ListStore) {
    let store_key = child_store_key(store);
    if child_store_identity_matches(section, store_key, store) {
        return;
    }

    cancel_child_store_runtime(section, store_key);
    // A new store at a recycled address owns no cache.
    {
        let mut stores = section.imp().child_stores.borrow_mut();
        stores.cache_owners.retain(|_, owner| *owner != store_key);
        let slot = stores.slots.entry(store_key).or_default();
        slot.row_mirror = None;
        slot.mirror_generation = MirrorGeneration::ZERO;
        slot.store_path = None;
        slot.store_ref = Some(store.downgrade());
    }
    sync_child_scan_busy_state(section);
}

pub(super) fn child_store_identity_matches(
    section: &LushtextWorkspaceSection,
    store_key: lushtext_model::values::StoreKey,
    store: &gio::ListStore,
) -> bool {
    let stores = section.imp().child_stores.borrow();
    stores
        .slots
        .get(&store_key)
        .and_then(|slot| slot.store_ref.as_ref())
        .and_then(glib::WeakRef::upgrade)
        .is_some_and(|registered| registered.as_ptr() == store.as_ptr())
}

fn cancel_child_store_runtime(
    section: &LushtextWorkspaceSection,
    store_key: lushtext_model::values::StoreKey,
) {
    let (active_token, flight, old_pending, old_admission) = {
        let mut stores = section.imp().child_stores.borrow_mut();
        let Some(slot) = stores.slots.get_mut(&store_key) else {
            return;
        };
        (
            slot.active_scan.take().map(|a| a.token),
            slot.flight.take(),
            slot.pending_scan.take(),
            slot.admission_scan.take(),
        )
    };
    drop((old_pending, old_admission));
    if let Some(token) = active_token {
        token.store(true, Ordering::Release);
    }
    if let Some(mut flight) = flight {
        flight.cancel_all();
    }
    cancel_store_reconciliation(section, store_key);
}

fn child_mirror_generation(
    section: &LushtextWorkspaceSection,
    store: &gio::ListStore,
) -> MirrorGeneration {
    let stores = section.imp().child_stores.borrow();
    stores
        .slots
        .get(&child_store_key(store))
        .map_or(MirrorGeneration::ZERO, |slot| slot.mirror_generation)
}

fn splice_child_store(
    section: &LushtextWorkspaceSection,
    store: &gio::ListStore,
    position: usize,
    removed: usize,
    rows: &[DirectoryRowState],
    items: &[FileTreeItem],
) -> MirrorGeneration {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "Directory child stores are capped below u32::MAX"
    )]
    store.splice(position as u32, removed as u32, items);
    let store_key = child_store_key(store);
    let (old_path_rows, removed_paths, parent) = {
        let mut stores = section.imp().child_stores.borrow_mut();
        let slot = stores.slots.entry(store_key).or_default();
        let mirror = slot.row_mirror.get_or_insert_with(Vec::new);
        let end = position.saturating_add(removed).min(mirror.len());
        let start = position.min(end);
        let old_path_rows = mirror.iter().filter(|row| row.path().is_some()).count();
        let removed_paths = mirror
            .splice(start..end, rows.iter().cloned())
            .filter_map(DirectoryRowState::into_path)
            .collect::<Vec<_>>();
        (old_path_rows, removed_paths, slot.store_path.clone())
    };
    // Keep the directory's path caches current per applied batch, so no
    // terminal rebuilds a whole directory in one dispatch
    // (`bound-lists-by-budget-not-count` D6). Placeholder rows only ever end
    // a listing, so a store position below the path rows is a path index.
    if let Some(parent) = parent
        && child_store_is_live(section, &parent, store_key)
    {
        let start = position.min(old_path_rows);
        let inserted_paths = rows
            .iter()
            .filter_map(|row| row.path().map(Path::to_path_buf))
            .collect::<Vec<_>>();
        section.splice_child_rows_cache(
            store_key,
            &parent,
            start,
            old_path_rows,
            &removed_paths,
            &inserted_paths,
        );
    }
    let generation = advance_child_mirror_generation(section, store_key);
    let changed_rows = removed.max(rows.len());
    section.imp().refresh_runtime.update_metrics(|m| {
        m.reconcile_batch_count = m.reconcile_batch_count.saturating_add(1);
        m.reconcile_max_batch_rows = m.reconcile_max_batch_rows.max(changed_rows);
    });
    generation
}

fn mutate_child_store_mirror(
    section: &LushtextWorkspaceSection,
    store: &gio::ListStore,
    mutate: impl FnOnce(&mut Vec<DirectoryRowState>) -> bool,
) {
    let store_key = child_store_key(store);
    let updated = {
        let mut stores = section.imp().child_stores.borrow_mut();
        let mirror = stores
            .slots
            .entry(store_key)
            .or_default()
            .row_mirror
            .get_or_insert_with(Vec::new);
        mutate(mirror)
    };
    if updated {
        advance_child_mirror_generation(section, store_key);
    }
}

pub(super) fn record_child_store_insert(
    section: &LushtextWorkspaceSection,
    store: &gio::ListStore,
    position: usize,
    items: &[FileTreeItem],
) {
    let rows = items.iter().map(row_state_from_item).collect::<Vec<_>>();
    mutate_child_store_mirror(section, store, |mirror| {
        let pos = position.min(mirror.len());
        mirror.splice(pos..pos, rows);
        true
    });
}

pub(super) fn record_child_store_remove(
    section: &LushtextWorkspaceSection,
    store: &gio::ListStore,
    position: usize,
    removed: usize,
) {
    mutate_child_store_mirror(section, store, |mirror| {
        let end = position.saturating_add(removed).min(mirror.len());
        if position < end {
            mirror.drain(position..end);
        }
        true
    });
}

pub(super) fn record_child_store_path_update(
    section: &LushtextWorkspaceSection,
    store: &gio::ListStore,
    position: usize,
    new_path: &Path,
) {
    mutate_child_store_mirror(section, store, |mirror| {
        let Some(row) = mirror.get_mut(position) else {
            return false;
        };
        row.set_path(new_path.to_path_buf());
        true
    });
}

/// Whether `store_key` is the store the section currently shows for
/// `parent`: the latest registered in `dir_stores`, of a directory the user
/// has expanded. A collapsed directory's rows are not in the flattened model,
/// so nothing locates them through the path caches; and GTK's expander probes
/// `is_expandable()` with a store it discards (A22), whose rows must not
/// enter the caches.
fn child_store_is_live(
    section: &LushtextWorkspaceSection,
    parent: &Path,
    store_key: lushtext_model::values::StoreKey,
) -> bool {
    let tree = section.imp().tree_state.borrow();
    tree.expanded_paths.contains(parent)
        && tree
            .dir_stores
            .get(parent)
            .and_then(glib::WeakRef::upgrade)
            .is_some_and(|store| child_store_key(&store) == store_key)
}

fn advance_child_mirror_generation(
    section: &LushtextWorkspaceSection,
    store_key: lushtext_model::values::StoreKey,
) -> MirrorGeneration {
    let mut stores = section.imp().child_stores.borrow_mut();
    let slot = stores.slots.entry(store_key).or_default();
    slot.mirror_generation = slot.mirror_generation.next();
    slot.mirror_generation
}

fn row_state_from_item(item: &FileTreeItem) -> DirectoryRowState {
    if let Some(placeholder) = item.placeholder() {
        DirectoryRowState::Placeholder(placeholder)
    } else if let Some(path) = item.path() {
        if item.is_dir() {
            DirectoryRowState::Directory {
                path,
                emptiness: item.emptiness(),
            }
        } else {
            DirectoryRowState::File { path }
        }
    } else {
        DirectoryRowState::Placeholder(DirectoryPlaceholder::Loading)
    }
}

fn cancel_store_reconciliation(
    section: &LushtextWorkspaceSection,
    store_key: lushtext_model::values::StoreKey,
) -> bool {
    let removed = section
        .imp()
        .child_stores
        .borrow_mut()
        .slots
        .get_mut(&store_key)
        .and_then(|slot| slot.reconcile_source.take());
    if let Some((_, source)) = removed {
        source.remove();
        section.imp().refresh_runtime.update_metrics(|m| {
            m.reconcile_superseded_count = m.reconcile_superseded_count.saturating_add(1);
        });
        true
    } else {
        false
    }
}

fn cancel_store_reconciliation_if_token(
    section: &LushtextWorkspaceSection,
    store_key: lushtext_model::values::StoreKey,
    token: &Arc<AtomicBool>,
) {
    let owns_source = section
        .imp()
        .child_stores
        .borrow()
        .slots
        .get(&store_key)
        .and_then(|slot| slot.reconcile_source.as_ref())
        .is_some_and(|(active, _)| Arc::ptr_eq(active, token));
    if owns_source {
        cancel_store_reconciliation(section, store_key);
    }
}

/// Owned worker result needed by one current direct or bounded GTK application.
struct ScannedChildrenPlan {
    store: gio::ListStore,
    dir_path: SharedPath,
    token: Arc<AtomicBool>,
    ticket: ChildScanTicket,
    mirror_generation: MirrorGeneration,
    plan: DirectoryReconciliationPlan,
    limited: Option<(usize, usize)>,
}

/// Apply one worker-computed plan through the direct or bounded GTK path.
fn apply_scanned_children(section: &LushtextWorkspaceSection, scanned: ScannedChildrenPlan) {
    let ScannedChildrenPlan {
        store,
        dir_path,
        token,
        ticket,
        mirror_generation,
        plan,
        limited,
    } = scanned;
    if let Some((shown, total)) = limited {
        tracing::warn!("Directory listing limited by its retained-byte budget: {shown} of {total}");
    }

    let store_key = child_store_key(&store);
    if !child_scan_is_active(section, store_key, ticket, &store, &token)
        || child_mirror_generation(section, &store) != mirror_generation
    {
        finish_child_scan(section, store_key, ticket);
        return;
    }
    retire_removed_child_subtrees(section, &plan);
    let mirror_was_empty = section
        .imp()
        .child_stores
        .borrow()
        .slots
        .get(&store_key)
        .and_then(|slot| slot.row_mirror.as_ref())
        .is_none_or(Vec::is_empty);

    match plan {
        DirectoryReconciliationPlan::Unchanged => {
            finish_child_reconciliation(section, &store, &dir_path, &token, ticket);
        }
        // The kept rows stay; at most one warm-up unit of rows goes in around them.
        DirectoryReconciliationPlan::Splice {
            position,
            removed,
            replacement,
            kept_at: Some(before),
            ..
        } if replacement.len().saturating_sub(removed) <= FIRST_BATCH_ROWS => {
            let after = &replacement[before.saturating_add(removed)..];
            let after_items = build_child_items(after);
            let after_position = position.saturating_add(removed);
            splice_child_store(section, &store, after_position, 0, after, &after_items);
            let head = &replacement[..before];
            let head_items = build_child_items(head);
            splice_child_store(section, &store, position, 0, head, &head_items);
            finish_child_reconciliation(section, &store, &dir_path, &token, ticket);
        }
        DirectoryReconciliationPlan::Splice {
            position,
            removed,
            replacement,
            kept_at: None,
            ..
        } if removed.saturating_add(replacement.len()) <= CHILD_RECONCILE_DIRECT_ROWS
            && !(mirror_was_empty && replacement.len() > FIRST_BATCH_ROWS) =>
        {
            let items = build_child_items(&replacement);
            splice_child_store(section, &store, position, removed, &replacement, &items);
            finish_child_reconciliation(section, &store, &dir_path, &token, ticket);
        }
        DirectoryReconciliationPlan::Splice {
            position,
            removed,
            mut replacement,
            kept_at,
            ..
        } => {
            // A kept run leaves the store untouched; only the rows around it go in.
            let kept = kept_at.map(|before| {
                replacement.drain(before..before.saturating_add(removed));
                (before, removed)
            });
            // A directory that takes several turns ends with a loading row
            // until its last batch; the row is part of the mirror, so a later
            // reconciliation removes it if this one is superseded.
            let total_rows = replacement
                .iter()
                .filter(|row| row.path().is_some())
                .count()
                .saturating_add(kept.map_or(0, |(_, rows)| rows));
            let stale_rows = take_over_child_cache(section, &store, &dir_path);
            // Reserving rehashes what the maps hold, so a takeover reserves
            // only once the previous store's rows are forgotten.
            let cache_step = if stale_rows.is_empty() {
                reserve_child_cache_capacity(section, &store, &dir_path, total_rows);
                ReconcileCacheStep::Ready
            } else {
                ReconcileCacheStep::PurgeStale(stale_rows, total_rows)
            };
            let mirror_generation =
                append_loading_row(section, &store, total_rows).unwrap_or(mirror_generation);
            let loading_row = store
                .item(store.n_items().saturating_sub(1))
                .and_downcast::<FileTreeItem>()
                .filter(|item| item.placeholder() == Some(DirectoryPlaceholder::Loading))
                .map_or(ReconcileLoadingRow::None, |item| {
                    ReconcileLoadingRow::Active(item, total_rows)
                });
            let pace = if mirror_was_empty || kept.is_some() {
                ReconcilePace::WarmUp
            } else {
                ReconcilePace::Steady
            };
            let splice_mode = kept.map_or(ReconcileSpliceMode::Replace(removed), |(b, k)| {
                ReconcileSpliceMode::AroundKept(b, k)
            });
            let progress = Rc::new(RefCell::new(ChildReconcileProgress {
                position,
                inserted: 0,
                replacement: VecDeque::from(replacement),
                mirror_generation,
                loading_row,
                pace,
                cache_step,
                splice_mode,
            }));
            apply_next_reconcile_batch(section, store, dir_path, token, ticket, progress);
        }
    }
}

/// Cancel materialized descendants that disappear from an accepted parent splice.
fn retire_removed_child_subtrees(
    section: &LushtextWorkspaceSection,
    plan: &DirectoryReconciliationPlan,
) {
    let DirectoryReconciliationPlan::Splice {
        removed_directory_roots,
        ..
    } = plan
    else {
        return;
    };
    retire_dir_subtrees(section, removed_directory_roots);
}

fn apply_next_reconcile_batch(
    section: &LushtextWorkspaceSection,
    store: gio::ListStore,
    dir_path: SharedPath,
    token: Arc<AtomicBool>,
    ticket: ChildScanTicket,
    progress: Rc<RefCell<ChildReconcileProgress>>,
) {
    let expected_generation = progress.borrow().mirror_generation;
    let store_key = child_store_key(&store);
    if !child_scan_is_active(section, store_key, ticket, &store, &token)
        || child_mirror_generation(section, &store) != expected_generation
    {
        retire_loading_row(section, &store, &progress);
        finish_child_scan(section, store_key, ticket);
        return;
    }

    let turn_started_us = glib::monotonic_time();
    let mut batches_this_turn = 0usize;
    let mut after_frame = false;
    let mut yield_for_purge = false;
    loop {
        let next_chunk = {
            let mut state = progress.borrow_mut();
            match &mut state.cache_step {
                ReconcileCacheStep::PurgeStale(stale_rows, reserve_rows) => {
                    if stale_rows.is_empty() {
                        state.cache_step = ReconcileCacheStep::Reserve(*reserve_rows);
                        None
                    } else {
                        let elapsed = lushtext_model::values::Micros::from_us(
                            u64::try_from(glib::monotonic_time().saturating_sub(turn_started_us))
                                .unwrap_or(0),
                        );
                        if !turn_continues(elapsed, batches_this_turn) {
                            yield_for_purge = true;
                            break;
                        }
                        let keep = stale_rows.len().saturating_sub(STALE_CACHE_ROWS_PER_UNIT);
                        Some(stale_rows.split_off(keep))
                    }
                }
                ReconcileCacheStep::Reserve(rows) => {
                    let rows = *rows;
                    state.cache_step = ReconcileCacheStep::Ready;
                    drop(state);
                    reserve_child_cache_capacity(section, &store, &dir_path, rows);
                    break;
                }
                ReconcileCacheStep::Ready => break,
            }
        };
        if let Some(chunk) = next_chunk {
            section.forget_stale_child_rows(&dir_path, &chunk);
            batches_this_turn += 1;
        }
    }
    if yield_for_purge {
        schedule_next_reconcile_batch(section, store, dir_path, token, ticket, progress, false);
        return;
    }
    loop {
        let elapsed = lushtext_model::values::Micros::from_us(
            u64::try_from(glib::monotonic_time().saturating_sub(turn_started_us)).unwrap_or(0),
        );
        if !turn_continues(elapsed, batches_this_turn) {
            break;
        }
        let (position, removed, rows, small_batch) = {
            let mut progress = progress.borrow_mut();
            if let ReconcileSpliceMode::Replace(remove_remaining) = &mut progress.splice_mode
                && *remove_remaining > 0
            {
                let removed = (*remove_remaining).min(CHILD_APPEND_BATCH_SIZE);
                *remove_remaining -= removed;
                (progress.position, removed, Vec::new(), false)
            } else {
                let batch_rows = if progress.pace == ReconcilePace::WarmUp
                    && progress.inserted < CHILD_APPEND_BATCH_SIZE
                {
                    FIRST_BATCH_ROWS
                } else {
                    CHILD_APPEND_BATCH_SIZE
                };
                let take = progress.batch_limit(batch_rows);
                let mut rows = Vec::with_capacity(take);
                for _ in 0..take {
                    let Some(row) = progress.replacement.pop_front() else {
                        break;
                    };
                    rows.push(row);
                }
                let position = progress.insert_position();
                progress.inserted = progress.inserted.saturating_add(rows.len());
                let small_batch = batch_rows == FIRST_BATCH_ROWS && !rows.is_empty();
                (position, 0, rows, small_batch)
            }
        };
        let items = build_child_items(&rows);
        let generation = splice_child_store(section, &store, position, removed, &rows, &items);
        progress.borrow_mut().mirror_generation = generation;
        batches_this_turn += 1;

        let complete = {
            let progress = progress.borrow();
            let pending_removals = matches!(
                progress.splice_mode,
                ReconcileSpliceMode::Replace(remove_remaining) if remove_remaining > 0
            );
            !pending_removals && progress.replacement.is_empty()
        };
        if complete {
            retire_loading_row(section, &store, &progress);
            finish_child_reconciliation(section, &store, &dir_path, &token, ticket);
            return;
        }
        if small_batch {
            after_frame = true;
            break;
        }
    }
    section.imp().refresh_runtime.update_metrics(|m| {
        m.reconcile_max_batches_per_turn = m.reconcile_max_batches_per_turn.max(batches_this_turn);
    });
    // The loading row's label moves at most once per turn.
    if let ReconcileLoadingRow::Active(item, total_rows) = &progress.borrow().loading_row {
        let listed = progress.borrow().listed_rows().min(*total_rows);
        item.set_placeholder_label(crate::ui::sidebar::policy::loading_row_label(
            listed,
            *total_rows,
        ));
        section.refresh_placeholder_row_accessibility(item);
    }
    schedule_next_reconcile_batch(
        section,
        store,
        dir_path,
        token,
        ticket,
        progress,
        after_frame,
    );
}

/// How long the load waits after each small warm-up batch: past one 60 Hz frame
/// interval, so the list is laid out in the slice bin's band before the next
/// batch (see `ChildReconcileProgress::warming_up`).
const AFTER_FIRST_BATCH_DELAY: Duration = Duration::from_millis(20);

fn schedule_next_reconcile_batch(
    section: &LushtextWorkspaceSection,
    store: gio::ListStore,
    dir_path: SharedPath,
    token: Arc<AtomicBool>,
    ticket: ChildScanTicket,
    progress: Rc<RefCell<ChildReconcileProgress>>,
    after_frame: bool,
) {
    let store_key = child_store_key(&store);
    let section_weak = section.downgrade();
    let callback_token = Arc::clone(&token);
    #[cfg(feature = "test-utils")]
    let batch_delay = {
        let configured = section
            .imp()
            .refresh_runtime
            .metrics()
            .test_reconcile_batch_delay;
        if configured.is_zero() {
            Duration::from_millis(1)
        } else {
            configured
        }
    };
    #[cfg(not(feature = "test-utils"))]
    let batch_delay = Duration::from_millis(1);
    let batch_delay = if after_frame {
        batch_delay.max(AFTER_FIRST_BATCH_DELAY)
    } else {
        batch_delay
    };
    let source = glib::timeout_add_local_once(batch_delay, move || {
        let Some(section) = section_weak.upgrade() else {
            return;
        };
        let owns_source = section
            .imp()
            .child_stores
            .borrow()
            .slots
            .get(&store_key)
            .and_then(|slot| slot.reconcile_source.as_ref())
            .is_some_and(|(active, _)| Arc::ptr_eq(active, &callback_token));
        if !owns_source {
            return;
        }
        if let Some(slot) = section
            .imp()
            .child_stores
            .borrow_mut()
            .slots
            .get_mut(&store_key)
        {
            slot.reconcile_source = None;
        }
        apply_next_reconcile_batch(&section, store, dir_path, callback_token, ticket, progress);
    });
    let mut stores = section.imp().child_stores.borrow_mut();
    let previous = stores
        .slots
        .entry(store_key)
        .or_default()
        .reconcile_source
        .replace((token, source));
    drop(stores);
    if let Some((_, previous)) = previous {
        previous.remove();
    }
}

fn finish_child_reconciliation(
    section: &LushtextWorkspaceSection,
    store: &gio::ListStore,
    dir_path: &Path,
    token: &Arc<AtomicBool>,
    ticket: ChildScanTicket,
) {
    let store_key = child_store_key(store);
    if !child_scan_is_active(section, store_key, ticket, store, token) {
        finish_child_scan(section, store_key, ticket);
        return;
    }
    // The path caches were maintained per applied batch
    // (`splice_child_store`), so the terminal does not grow with the
    // directory: it publishes, schedules the state restore and syncs the
    // realized rows (`bound-lists-by-budget-not-count` D6).
    let has_mirror = section
        .imp()
        .child_stores
        .borrow()
        .slots
        .get(&store_key)
        .is_some_and(|slot| slot.row_mirror.is_some());
    if !has_mirror {
        finish_child_scan(section, store_key, ticket);
        return;
    }
    let _ = dir_path;
    let terminal_started_us = glib::monotonic_time();
    schedule_child_state_restore(section);
    section.sync_file_row_states();
    section.imp().refresh_runtime.update_metrics(|m| {
        m.reconcile_last_terminal_us = lushtext_model::values::Micros::from_us(
            u64::try_from(glib::monotonic_time().saturating_sub(terminal_started_us)).unwrap_or(0),
        );
        m.reconcile_terminal_count = m.reconcile_terminal_count.saturating_add(1);
        m.scan_terminal_publications = m.scan_terminal_publications.saturating_add(1);
    });
    finish_child_scan(section, store_key, ticket);
}

/// Snapshot only when adopting a pre-existing store without a mirror.
fn snapshot_child_rows(store: &gio::ListStore) -> Vec<DirectoryRowState> {
    let mut rows = Vec::with_capacity(store.n_items() as usize);
    for index in 0..store.n_items() {
        if let Some(item) = store.item(index).and_downcast::<FileTreeItem>() {
            rows.push(row_state_from_item(&item));
        }
    }
    rows
}

/// Build the desired child-row state from a fresh scan: every listed entry,
/// then the budget row when the retained-byte budget cut the listing.
fn desired_child_rows(
    entries: Vec<lushtext_services::workspace::file_tree::DirectoryEntry>,
    limited: Option<(usize, usize)>,
) -> Vec<DirectoryRowState> {
    let mut rows = entries
        .into_iter()
        .map(DirectoryRowState::from_entry)
        .collect::<Vec<_>>();

    if let Some((shown, total)) = limited {
        rows.push(DirectoryRowState::placeholder_row(
            DirectoryPlaceholder::Budget { shown, total },
        ));
    }

    rows
}

/// The label a placeholder row of `placeholder` starts with.
fn placeholder_label(placeholder: DirectoryPlaceholder) -> String {
    match placeholder {
        DirectoryPlaceholder::Budget { shown, total } => {
            crate::ui::sidebar::policy::budget_row_label(shown, total)
        }
        DirectoryPlaceholder::Loading => crate::ui::sidebar::policy::loading_row_label(0, 0),
    }
}

/// Convert comparable row state back into GTK row objects for splicing.
fn build_child_items(rows: &[DirectoryRowState]) -> Vec<FileTreeItem> {
    rows.iter()
        .map(|row| match row {
            DirectoryRowState::File { path } => {
                FileTreeItem::new(path.clone(), false, DirectoryEmptiness::Unchecked)
            }
            DirectoryRowState::Directory { path, emptiness } => {
                FileTreeItem::new(path.clone(), true, *emptiness)
            }
            DirectoryRowState::Placeholder(placeholder) => {
                FileTreeItem::new_placeholder(placeholder_label(*placeholder), *placeholder)
            }
        })
        .collect()
}

/// Reserve room for `additional` rows in the directory's mirror and path
/// caches before its batches apply. Without it the two path-keyed maps grow
/// by doubling mid-load and rehash every entry in one batch: 23 ms and 41 ms
/// single dispatches at 131,072 entries (trace, `bound-lists-by-budget-not-count`).
/// Reserved here, the rehash costs only the entries other directories hold.
fn reserve_child_cache_capacity(
    section: &LushtextWorkspaceSection,
    store: &gio::ListStore,
    dir_path: &Path,
    additional: usize,
) {
    let store_key = child_store_key(store);
    let imp = section.imp();
    if let Some(mirror) = imp
        .child_stores
        .borrow_mut()
        .slots
        .get_mut(&store_key)
        .and_then(|slot| slot.row_mirror.as_mut())
    {
        mirror.reserve(additional.saturating_add(1));
    }
    if !child_store_is_live(section, dir_path, store_key) {
        return;
    }
    let mut tree = imp.tree_state.borrow_mut();
    tree.child_paths
        .entry(dir_path.to_path_buf())
        .or_default()
        .reserve(additional);
    tree.item_locations.reserve(additional);
    tree.visible_path_counts.reserve(additional);
}

/// Append the loading row to a directory about to load over several turns,
/// returning the new mirror generation; `None` when one batch suffices.
fn append_loading_row(
    section: &LushtextWorkspaceSection,
    store: &gio::ListStore,
    total_rows: usize,
) -> Option<MirrorGeneration> {
    if total_rows <= CHILD_APPEND_BATCH_SIZE {
        return None;
    }
    let row = DirectoryRowState::placeholder_row(DirectoryPlaceholder::Loading);
    let item = FileTreeItem::new_placeholder(
        crate::ui::sidebar::policy::loading_row_label(0, total_rows),
        DirectoryPlaceholder::Loading,
    );
    let end = usize::try_from(store.n_items()).unwrap_or(usize::MAX);
    Some(splice_child_store(
        section,
        store,
        end,
        0,
        std::slice::from_ref(&row),
        std::slice::from_ref(&item),
    ))
}

/// Make `store` the owner of `dir_path`'s path caches before its load, and
/// hand back the rows a previous store left there, to be forgotten in slices.
/// Nothing when the store already owns them or is not the live one.
fn take_over_child_cache(
    section: &LushtextWorkspaceSection,
    store: &gio::ListStore,
    dir_path: &Path,
) -> Vec<PathBuf> {
    let store_key = child_store_key(store);
    let imp = section.imp();
    if !child_store_is_live(section, dir_path, store_key) {
        return Vec::new();
    }
    {
        let mut stores = imp.child_stores.borrow_mut();
        if stores.cache_owners.get(dir_path) == Some(&store_key) {
            return Vec::new();
        }
        let mirror_paths = stores
            .slots
            .get(&store_key)
            .and_then(|slot| slot.row_mirror.as_ref())
            .map_or(0, |rows| {
                rows.iter().filter(|row| row.path().is_some()).count()
            });
        if mirror_paths != 0 {
            // The store already has rows the caches never followed: leave the
            // first batch's consistency check to rebuild from its mirror.
            return Vec::new();
        }
        stores
            .cache_owners
            .insert(dir_path.to_path_buf(), store_key);
    }
    let stale = imp
        .tree_state
        .borrow_mut()
        .child_paths
        .remove(dir_path)
        .unwrap_or_default();
    if !stale.is_empty() {
        imp.refresh_runtime
            .update_metrics(|m| m.cache_owner_resets = m.cache_owner_resets.saturating_add(1));
    }
    stale
}

/// Remove a loading row whose load no longer runs (it was superseded), so a
/// new scan plans against the listing alone.
fn retire_stale_loading_row(
    section: &LushtextWorkspaceSection,
    store: &gio::ListStore,
    store_key: lushtext_model::values::StoreKey,
) {
    let reconciling = section
        .imp()
        .child_stores
        .borrow()
        .slots
        .get(&store_key)
        .is_some_and(|s| s.reconcile_source.is_some());
    if reconciling {
        return;
    }
    let Some(last) = store.n_items().checked_sub(1) else {
        return;
    };
    let stale = store
        .item(last)
        .and_downcast::<FileTreeItem>()
        .is_some_and(|item| item.placeholder() == Some(DirectoryPlaceholder::Loading));
    if stale {
        let position = usize::try_from(last).unwrap_or(usize::MAX);
        splice_child_store(section, store, position, 1, &[], &[]);
    }
}

/// Remove the loading row a reconciliation added, at its terminal or when it
/// is abandoned, so no stale loading row outlives its load.
fn retire_loading_row(
    section: &LushtextWorkspaceSection,
    store: &gio::ListStore,
    progress: &Rc<RefCell<ChildReconcileProgress>>,
) {
    let ReconcileLoadingRow::Active(item, _) = std::mem::replace(
        &mut progress.borrow_mut().loading_row,
        ReconcileLoadingRow::None,
    ) else {
        return;
    };
    let last = store.n_items().checked_sub(1);
    if let Some(last) = last
        && store
            .item(last)
            .is_some_and(|object| object == item.clone().upcast::<glib::Object>())
    {
        let position = usize::try_from(last).unwrap_or(usize::MAX);
        splice_child_store(section, store, position, 1, &[], &[]);
    }
}

/// Restore expansion and pending selection after a refresh may replace rows.
///
/// Shared by watcher reconciliation and targeted in-place refresh; both defer
/// one main-loop tick so `GtkTreeListModel` row recycling settles first.
pub(super) fn schedule_child_state_restore(section: &LushtextWorkspaceSection) {
    {
        let tree = section.imp().tree_state.borrow();
        if tree.expanded_paths.is_empty() && tree.pending_selection.is_none() {
            return;
        }
    }

    let section_weak = section.downgrade();
    glib::timeout_add_local_once(Duration::from_millis(1), move || {
        if let Some(section) = section_weak.upgrade() {
            // Read expansion intent at apply time: the authoritative set is
            // live, so a collapse between scheduling and this callback must
            // not be resurrected by a stale snapshot.
            let expanded_paths = section.imp().tree_state.borrow().expanded_paths.clone();
            for path in expanded_paths {
                if let Some(row) = section.find_dir_row(&path) {
                    row.set_expanded(true);
                }
            }
            let pending_selection = section.imp().tree_state.borrow().pending_selection.clone();
            if let Some(path) = pending_selection {
                // A background restore keeps the focus where the user placed it
                // (e.g., an inline-rename entry or a row focused off the selection).
                section.restore_selection(&path);
            }
        }
    });
}

// ---------------------------------------------------------------------------
// Child-store index and item-cache maintenance.
//
// Dissolved in from the pre-convention `tree_index.rs`. Its recorded destination
// split this content between `policy.rs` (pure index arithmetic) and here (cache
// maintenance); re-reading the file found **no pure arithmetic left in it** — the
// splice planning and common prefix/suffix logic already live in
// `services::file_tree`. So the whole module lands here, in the one role that
// materializes child stores and therefore owns their caches.
//
// Two contracts in this block are load-bearing and easy to break by moving code:
//
// * `derive_expanded_paths_from_model` is the **full** derivation and is reserved
//   for bootstrap, pre-replacement capture, and the test oracle. A targeted
//   in-place refresh MUST NOT rewalk the flattened model to rediscover expansion,
//   and the evidence surface MUST NOT call it at all — it advances the very capture
//   counters the surface reports.
// * `find_store_for_dir` and `find_dir_row` **mutate** their caches on what looks
//   like a read, and `visible_child_stores` calls `row.children()` with no
//   `is_expanded()` filter, which materializes children. These are the reasons the
//   evidence surface derives from `expanded_paths` instead.
// ---------------------------------------------------------------------------

impl LushtextWorkspaceSection {
    /// Derive the complete expanded-path set by walking the flattened model.
    ///
    /// This full scan is reserved for bootstrap, pre-replacement capture, and
    /// the test oracle. Targeted in-place refresh relies on the live
    /// `expanded_paths` set maintained by row expansion transitions and
    /// accepted reconciliation instead.
    pub(super) fn derive_expanded_paths_from_model(&self) -> Option<HashSet<PathBuf>> {
        let tree_model = self.imp().tree_state.borrow().tree_model.as_ref()?.clone();
        self.imp().refresh_runtime.update_metrics(|m| {
            m.expansion_capture_scans = m.expansion_capture_scans.saturating_add(1);
            m.expansion_capture_rows = m
                .expansion_capture_rows
                .saturating_add(u64::from(tree_model.n_items()));
        });

        let mut expanded = HashSet::new();
        for i in 0..tree_model.n_items() {
            if let Some(row) = tree_model.item(i).and_downcast::<gtk4::TreeListRow>()
                && row.is_expanded()
                && let Some(item) = row.item().and_downcast::<FileTreeItem>()
                && let Some(path) = item.path()
            {
                expanded.insert(path);
            }
        }
        Some(expanded)
    }

    /// Replace the live expansion set with a full flattened-model derivation.
    ///
    /// Call this only before a genuine model replacement or broad reload. The
    /// snapshot replaces (never unions with) the current state so a rebuild
    /// cannot re-expand rows the user has since collapsed.
    pub(super) fn save_expanded_paths(&self) {
        if let Some(derived) = self.derive_expanded_paths_from_model() {
            self.imp().tree_state.borrow_mut().expanded_paths = derived;
        }
    }

    /// Mirror one live row expansion transition into the authoritative set.
    pub(super) fn record_row_expansion_transition(&self, row: &gtk4::TreeListRow) {
        // Rows being destroyed by a splice or an ancestor collapse can still
        // emit property notifications; only rows still present in the flattened
        // model carry user expansion intent. A row `GtkTreeListModel` is tearing
        // down reports `expanded = false` while `position()` still answers with
        // a stale index (observed: `0`, not `INVALID_LIST_POSITION`), so the
        // position alone cannot tell a destroyed row from a live collapse. The
        // row is live only if the model still hands it back at that position;
        // otherwise treating the teardown as a collapse prunes intent the
        // deferred restore was about to re-apply, and an expanded folder
        // silently collapses whenever a refresh splices its segment.
        let position = row.position();
        if position == gtk4::INVALID_LIST_POSITION {
            return;
        }
        // The model cell is mutably borrowed while a replacement model is being
        // installed; a transition arriving then belongs to that install, so keep
        // the pre-guard behaviour instead of panicking on a nested borrow.
        let row_is_live = match self.imp().tree_state.try_borrow() {
            Ok(tree) => tree
                .tree_model
                .as_ref()
                .and_then(|model| model.item(position))
                .and_downcast::<gtk4::TreeListRow>()
                .is_some_and(|live| live == *row),
            Err(_) => true,
        };
        if !row_is_live {
            return;
        }
        let Some(path) = row
            .item()
            .and_downcast::<FileTreeItem>()
            .filter(FileTreeItem::is_dir)
            .and_then(|item| item.path())
        else {
            return;
        };
        if row.is_expanded() {
            self.imp()
                .tree_state
                .borrow_mut()
                .expanded_paths
                .insert(path.clone());
            self.retain_shown_child_store(&path, row);
            return;
        }

        // Collapsing hides every descendant from the flattened model, which is
        // exactly what a whole-model expansion snapshot captures next:
        // descendant restoration intent does not survive an ancestor collapse.
        // Overlapping workspace folders can still show a pruned path through a
        // duplicate row, so ambiguous candidates fall back to a subtree-scoped
        // model reconciliation instead of a blind prefix prune.
        let needs_model_reconcile = {
            let mut tree = self.imp().tree_state.borrow_mut();
            let super::imp::SectionTreeState {
                expanded_paths,
                visible_path_counts,
                ..
            } = &mut *tree;
            let mut needs_model_reconcile = false;
            let subtree = expanded_paths
                .iter()
                .filter(|candidate| candidate.starts_with(&path))
                .cloned()
                .collect::<Vec<_>>();
            for candidate in subtree {
                if visible_path_counts.get(&candidate).copied().unwrap_or(0) > 1 {
                    needs_model_reconcile = true;
                } else {
                    expanded_paths.remove(&candidate);
                }
            }
            needs_model_reconcile
        };
        // The collapse unlinked this listing and every expanded descendant's:
        // retire them now that GTK holds none of them.
        self.release_retained_child_stores(|retained| retained.starts_with(&path));
        if needs_model_reconcile {
            self.reconcile_expanded_subtree_from_model(&path);
        }
    }

    /// Hold the child store the expanded row at `path` shows, retiring the
    /// one held for that path before (a refresh's replacement row).
    fn retain_shown_child_store(&self, path: &Path, row: &gtk4::TreeListRow) {
        let Some(store) = row.children().and_downcast::<gio::ListStore>() else {
            return;
        };
        let previous = self
            .imp()
            .child_stores
            .borrow_mut()
            .retained_child_stores
            .insert(path.to_path_buf(), store.clone());
        if let Some(previous) = previous
            && previous != store
        {
            retire_child_store(self, previous);
        }
    }

    /// Stop holding every retained store whose directory matches `released`,
    /// retiring each one nothing else holds.
    pub(super) fn release_retained_child_stores(&self, released: impl Fn(&Path) -> bool) {
        let stores = {
            let mut stores = self.imp().child_stores.borrow_mut();
            let paths: Vec<_> = stores
                .retained_child_stores
                .keys()
                .filter(|path| released(path))
                .cloned()
                .collect();
            paths
                .into_iter()
                .filter_map(|path| stores.retained_child_stores.remove(&path))
                .collect::<Vec<_>>()
        };
        for store in stores {
            retire_child_store(self, store);
        }
    }

    /// Re-derive expansion intent under one prefix from the flattened model.
    ///
    /// This duplicate-aware fallback runs only when a collapsed subtree
    /// contains paths that other visible rows may still show expanded.
    fn reconcile_expanded_subtree_from_model(&self, prefix: &Path) {
        let Some(tree_model) = self.imp().tree_state.borrow().tree_model.as_ref().cloned() else {
            return;
        };
        let mut tree = self.imp().tree_state.borrow_mut();
        tree.expanded_paths
            .retain(|candidate| !candidate.starts_with(prefix));
        for i in 0..tree_model.n_items() {
            if let Some(row) = tree_model.item(i).and_downcast::<gtk4::TreeListRow>()
                && row.is_expanded()
                && let Some(item) = row.item().and_downcast::<FileTreeItem>()
                && let Some(path) = item.path()
                && path.starts_with(prefix)
            {
                tree.expanded_paths.insert(path);
            }
        }
    }

    /// Rewrite expansion intent for a renamed directory subtree.
    ///
    /// The renamed rows stay expanded in place because inline rename mutates
    /// item paths without a splice, so their restoration intent must follow
    /// the new prefix instead of being retired with the old one.
    pub(super) fn rename_expanded_subtree(&self, old_path: &Path, new_path: &Path) {
        let mut tree = self.imp().tree_state.borrow_mut();
        let moved = tree
            .expanded_paths
            .iter()
            .filter(|path| path.starts_with(old_path))
            .cloned()
            .collect::<Vec<_>>();
        for path in moved {
            tree.expanded_paths.remove(&path);
            match path.strip_prefix(old_path) {
                Ok(suffix) if suffix.as_os_str().is_empty() => {
                    tree.expanded_paths.insert(new_path.to_path_buf());
                }
                Ok(suffix) => {
                    tree.expanded_paths.insert(new_path.join(suffix));
                }
                Err(_) => {
                    tree.expanded_paths.insert(path);
                }
            }
        }
    }

    /// Run the full flattened-model expansion derivation as a test oracle.
    #[cfg(feature = "test-utils")]
    #[must_use]
    pub fn derived_expanded_paths_for_test(&self) -> Option<HashSet<PathBuf>> {
        self.derive_expanded_paths_from_model()
    }

    pub(super) fn reset_item_cache(&self) {
        self.imp().tree_state.borrow_mut().reset_item_cache();
    }

    pub(super) fn cache_top_level_item(&self, path: PathBuf, index: usize) {
        let mut tree = self.imp().tree_state.borrow_mut();
        let insert_at = index.min(tree.folder_paths.len());
        tree.folder_paths.insert(insert_at, path.clone());
        tree.shift_cached_indices(None, insert_at, 1);
        tree.cache_item_location(
            path,
            ItemLocation {
                parent_dir: None,
                index: insert_at,
            },
        );
    }

    /// Rebuild the item cache from the current top-level folder `ListStore` contents.
    pub(super) fn recache_top_level_store(&self, store: &gio::ListStore) {
        {
            let mut tree = self.imp().tree_state.borrow_mut();
            let old_paths = std::mem::take(&mut tree.folder_paths);
            tree.item_locations
                .retain(|_, location| location.parent_dir.is_some());
            for path in old_paths {
                tree.forget_visible_path_occurrence(&path);
            }
        }
        for index in 0..store.n_items() {
            if let Some(item) = store.item(index).and_downcast::<FileTreeItem>()
                && let Some(path) = item.path()
            {
                self.cache_top_level_item(path, index as usize);
            }
        }
    }

    /// Cache a child row's parent directory and index for O(1) later lookup.
    pub(super) fn cache_child_item(&self, parent_dir: &Path, path: PathBuf, index: usize) {
        let mut tree = self.imp().tree_state.borrow_mut();
        let parent_key = parent_dir.to_path_buf();
        let siblings = tree.child_paths.entry(parent_key.clone()).or_default();
        let insert_at = index.min(siblings.len());
        siblings.insert(insert_at, path.clone());
        tree.shift_cached_indices(Some(parent_dir), insert_at, 1);
        tree.cache_item_location(
            path,
            ItemLocation {
                parent_dir: Some(parent_key),
                index: insert_at,
            },
        );
    }

    /// Rebuild the direct-child cache for one directory from the current
    /// `ListStore` contents after a refresh splice.
    pub(super) fn recache_child_store(&self, parent_dir: &Path, store: &gio::ListStore) {
        let rows = (0..store.n_items())
            .filter_map(|index| store.item(index).and_downcast::<FileTreeItem>())
            .map(|item| row_state_from_item(&item))
            .collect::<Vec<_>>();
        self.recache_child_rows_from_mirror(parent_dir, &rows);
    }

    /// Rebuild direct-child path caches from the accepted plain store mirror.
    pub(super) fn recache_child_rows_from_mirror(
        &self,
        parent_dir: &Path,
        rows: &[DirectoryRowState],
    ) {
        let new_occurrences = rows
            .iter()
            .enumerate()
            .filter_map(|(index, row)| row.path().map(|path| (index, path.to_path_buf())))
            .collect::<Vec<_>>();
        let imp = self.imp();
        let metrics = {
            let mut tree = imp.tree_state.borrow_mut();
            let super::imp::SectionTreeState {
                folder_paths,
                child_paths,
                visible_path_counts,
                item_locations,
                ..
            } = &mut *tree;
            replace_child_cache(
                folder_paths,
                child_paths,
                visible_path_counts,
                item_locations,
                parent_dir,
                &new_occurrences,
            )
        };
        imp.refresh_runtime.update_metrics(|m| {
            m.cache_rebuild_input_rows = metrics.input_rows;
            m.cache_rebuild_operations = metrics.operations;
        });
    }

    /// Apply one store splice to a directory's path caches: O(batch) plus
    /// the siblings after the splice, never the whole workspace. Falls back to
    /// the full rebuild only when the caches disagree with the mirror they
    /// project (counted in `cache_full_rebuilds`).
    /// Forget one chunk of a previous store's cached rows of `parent_dir`.
    fn forget_stale_child_rows(&self, parent_dir: &Path, rows: &[PathBuf]) {
        let mut tree = self.imp().tree_state.borrow_mut();
        let super::imp::SectionTreeState {
            folder_paths,
            child_paths,
            visible_path_counts,
            item_locations,
            ..
        } = &mut *tree;
        forget_child_occurrences(
            folder_paths,
            child_paths,
            visible_path_counts,
            item_locations,
            parent_dir,
            rows,
        );
    }

    pub(super) fn splice_child_rows_cache(
        &self,
        store_key: lushtext_model::values::StoreKey,
        parent_dir: &Path,
        path_start: usize,
        old_path_rows: usize,
        removed: &[PathBuf],
        inserted: &[PathBuf],
    ) {
        let imp = self.imp();
        let owner = imp
            .child_stores
            .borrow()
            .cache_owners
            .get(parent_dir)
            .copied();
        let owned = owner == Some(store_key);
        let consistent = owned
            && imp
                .tree_state
                .borrow()
                .child_paths
                .get(parent_dir)
                .map_or(0, Vec::len)
                == old_path_rows;
        if !consistent {
            // A new live store took over (or the caches drifted): project
            // this store's whole mirror once, then follow it per batch.
            let rows = imp
                .child_stores
                .borrow()
                .slots
                .get(&store_key)
                .and_then(|s| s.row_mirror.clone())
                .unwrap_or_default();
            self.recache_child_rows_from_mirror(parent_dir, &rows);
            imp.child_stores
                .borrow_mut()
                .cache_owners
                .insert(parent_dir.to_path_buf(), store_key);
            imp.refresh_runtime.update_metrics(|m| {
                if owned {
                    m.cache_full_rebuilds = m.cache_full_rebuilds.saturating_add(1);
                } else if owner.is_some() {
                    m.cache_owner_resets = m.cache_owner_resets.saturating_add(1);
                }
            });
            return;
        }
        let operations = {
            let mut tree = imp.tree_state.borrow_mut();
            let super::imp::SectionTreeState {
                folder_paths,
                child_paths,
                visible_path_counts,
                item_locations,
                ..
            } = &mut *tree;
            splice_child_cache(
                folder_paths,
                child_paths,
                visible_path_counts,
                item_locations,
                parent_dir,
                path_start,
                removed,
                inserted,
            )
        };
        imp.refresh_runtime.update_metrics(|m| {
            m.cache_batch_operations_high_water =
                m.cache_batch_operations_high_water.max(operations);
        });
    }

    pub(super) fn rename_cached_item(&self, old_path: &Path, new_path: &Path) {
        let Some(location) = self
            .imp()
            .tree_state
            .borrow_mut()
            .item_locations
            .remove(old_path)
        else {
            return;
        };

        {
            let mut tree = self.imp().tree_state.borrow_mut();
            let slot = match location.parent_dir.as_deref() {
                None => tree.folder_paths.get_mut(location.index),
                Some(parent_dir) => tree
                    .child_paths
                    .get_mut(parent_dir)
                    .and_then(|siblings| siblings.get_mut(location.index)),
            };
            if let Some(cached) = slot {
                *cached = new_path.to_path_buf();
            }
        }

        if let Some(parent_dir) = location.parent_dir.as_deref()
            && let Some(store) = self.find_store_for_dir(parent_dir)
        {
            record_child_store_path_update(self, &store, location.index, new_path);
        }
        let mut tree = self.imp().tree_state.borrow_mut();
        tree.forget_visible_path_occurrence(old_path);
        tree.cache_item_location(new_path.to_path_buf(), location);
    }

    pub(super) fn append_item_preserving_placeholder(
        &self,
        store: &gio::ListStore,
        parent_dir: &Path,
        item: &FileTreeItem,
    ) {
        let insert_pos = store
            .n_items()
            .checked_sub(1)
            .and_then(|idx| store.item(idx))
            .and_then(|obj| obj.downcast::<FileTreeItem>().ok())
            .filter(FileTreeItem::is_placeholder)
            .map_or_else(|| store.n_items(), |_| store.n_items() - 1);

        if insert_pos == store.n_items() {
            store.append(item);
        } else {
            store.insert(insert_pos, item);
        }
        record_child_store_insert(self, store, insert_pos as usize, std::slice::from_ref(item));

        if let Some(path) = item.path() {
            self.cache_child_item(parent_dir, path, insert_pos as usize);
        }
    }

    /// Resolve the live `TreeListRow` for a directory path, reusing the weak cache when possible.
    pub(super) fn find_dir_row(&self, dir_path: &Path) -> Option<gtk4::TreeListRow> {
        let cached = self
            .imp()
            .tree_state
            .borrow()
            .dir_rows
            .get(dir_path)
            .cloned()
            .and_then(|weak| weak.upgrade());
        if let Some(row) = cached {
            if row
                .item()
                .and_downcast::<FileTreeItem>()
                .is_some_and(|item| item.is_dir() && item.path().as_deref() == Some(dir_path))
            {
                return Some(row);
            }
            self.imp().tree_state.borrow_mut().dir_rows.remove(dir_path);
        }

        let tree_model = self.imp().tree_state.borrow().tree_model.as_ref()?.clone();
        for i in 0..tree_model.n_items() {
            let row = tree_model.item(i).and_downcast::<gtk4::TreeListRow>()?;
            let item = row.item().and_downcast::<FileTreeItem>()?;
            if item.is_dir() && item.path().as_deref() == Some(dir_path) {
                self.imp()
                    .tree_state
                    .borrow_mut()
                    .dir_rows
                    .insert(dir_path.to_path_buf(), row.downgrade());
                return Some(row);
            }
        }
        None
    }

    pub(super) fn find_store_for_dir(&self, dir_path: &Path) -> Option<gio::ListStore> {
        let cached = self
            .imp()
            .tree_state
            .borrow()
            .dir_stores
            .get(dir_path)
            .and_then(glib::WeakRef::upgrade);
        if cached.is_some() {
            return cached;
        }
        let store = self
            .find_dir_row(dir_path)?
            .children()
            .and_then(|m| m.downcast::<gio::ListStore>().ok())?;
        self.imp()
            .tree_state
            .borrow_mut()
            .dir_stores
            .insert(dir_path.to_path_buf(), store.downgrade());
        Some(store)
    }

    /// Remove an item from the tree model by path. Returns true if found and removed.
    #[must_use]
    pub fn remove_from_model(&self, target_path: &Path) -> bool {
        let imp = self.imp();
        retire_dir_subtrees(self, &[target_path.to_path_buf()]);
        let mut removed_any = false;
        let may_have_multiple_visible_rows = imp
            .tree_state
            .borrow()
            .visible_path_is_ambiguous(target_path);

        let removed_location = imp.tree_state.borrow_mut().remove_cached_item(target_path);
        if let Some(location) = removed_location {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "The sidebar child store is bounded to realistic directory sizes before converting to u32"
            )]
            let idx = location.index as u32;
            match location.parent_dir.as_deref() {
                None => {
                    let top_level_store = imp.tree_state.borrow().top_level_store.clone();
                    if let Some(top_level_store) = top_level_store
                        && idx < top_level_store.n_items()
                    {
                        top_level_store.remove(idx);
                        removed_any = true;
                    }
                }
                Some(parent_dir)
                    if let Some(store) = self.find_store_for_dir(parent_dir)
                        && idx < store.n_items() =>
                {
                    store.remove(idx);
                    record_child_store_remove(self, &store, idx as usize, 1);
                    removed_any = true;
                }
                _ => {}
            }
        }

        if may_have_multiple_visible_rows || !removed_any {
            let top_level_store = imp.tree_state.borrow().top_level_store.clone();
            if let Some(top_level_store) = top_level_store
                && remove_matching_items(self, &top_level_store, target_path, false)
            {
                self.recache_top_level_store(&top_level_store);
                removed_any = true;
            }

            let stores: Vec<_> = imp
                .tree_state
                .borrow()
                .dir_stores
                .iter()
                .filter_map(|(dir, weak)| weak.upgrade().map(|s| (dir.clone(), s)))
                .collect();
            let remove_from_stores = |stores: Vec<(PathBuf, gio::ListStore)>| {
                let mut hit = false;
                for (parent_dir, store) in stores {
                    if remove_matching_items(self, &store, target_path, true) {
                        self.recache_child_store(&parent_dir, &store);
                        hit = true;
                    }
                }
                hit
            };
            removed_any |= remove_from_stores(stores);
            if !removed_any {
                removed_any |= remove_from_stores(self.visible_child_stores());
            }
        }

        removed_any
    }

    fn visible_child_stores(&self) -> Vec<(PathBuf, gio::ListStore)> {
        let Some(tree_model) = self.imp().tree_state.borrow().tree_model.as_ref().cloned() else {
            return Vec::new();
        };
        let mut stores = Vec::new();
        for index in 0..tree_model.n_items() {
            let Some(row) = tree_model.item(index).and_downcast::<gtk4::TreeListRow>() else {
                continue;
            };
            let Some(item) = row.item().and_downcast::<FileTreeItem>() else {
                continue;
            };
            let Some(parent_dir) = item.path() else {
                continue;
            };
            let Some(store) = row
                .children()
                .and_then(|model| model.downcast::<gio::ListStore>().ok())
            else {
                continue;
            };
            stores.push((parent_dir, store));
        }
        stores
    }
}

fn remove_cached_path_at(paths: &mut Vec<PathBuf>, expected: usize, target: &Path) -> usize {
    if paths.get(expected).is_some_and(|p| p == target) {
        paths.remove(expected);
        expected
    } else if let Some(pos) = paths.iter().position(|p| p == target) {
        paths.remove(pos);
        pos
    } else {
        expected
    }
}

impl super::imp::SectionTreeState {
    pub(super) fn reset_item_cache(&mut self) {
        self.folder_paths.clear();
        self.child_paths.clear();
        self.visible_path_counts.clear();
        self.item_locations.clear();
    }

    fn shift_cached_indices(&mut self, parent_dir: Option<&Path>, start: usize, delta: isize) {
        for location in self.item_locations.values_mut() {
            if location.parent_dir.as_deref() == parent_dir && location.index >= start {
                location.index = location.index.saturating_add_signed(delta);
            }
        }
    }

    fn remove_cached_item(&mut self, target_path: &Path) -> Option<ItemLocation> {
        let removed = self.item_locations.remove(target_path)?;
        let parent_dir = removed.parent_dir.clone();
        let removed_index = match parent_dir.as_deref() {
            None => Some(remove_cached_path_at(
                &mut self.folder_paths,
                removed.index,
                target_path,
            )),
            Some(dir) => {
                let idx = self
                    .child_paths
                    .get_mut(dir)
                    .map(|siblings| remove_cached_path_at(siblings, removed.index, target_path));
                if self.child_paths.get(dir).is_some_and(Vec::is_empty) {
                    self.child_paths.remove(dir);
                }
                idx
            }
        };
        if let Some(removed_index) = removed_index {
            self.shift_cached_indices(parent_dir.as_deref(), removed_index.saturating_add(1), -1);
        }
        self.forget_visible_path_occurrence(target_path);
        Some(removed)
    }

    fn cache_item_location(&mut self, path: PathBuf, location: ItemLocation) {
        let count = {
            let count = self.visible_path_counts.entry(path.clone()).or_insert(0);
            *count += 1;
            *count
        };
        if count == 1 {
            self.item_locations.insert(path, location);
        } else {
            self.item_locations.remove(&path);
        }
    }

    pub(super) fn forget_visible_path_occurrence(&mut self, path: &Path) {
        let Some(count) = self.visible_path_counts.get_mut(path) else {
            return;
        };
        let remaining = if *count <= 1 {
            self.visible_path_counts.remove(path);
            0
        } else {
            *count -= 1;
            *count
        };
        self.item_locations.remove(path);
        if remaining == 1 {
            resolve_unique_occurrences(
                &self.folder_paths,
                &self.child_paths,
                &self.visible_path_counts,
                &mut self.item_locations,
                vec![path.to_path_buf()],
            );
        }
    }

    fn visible_path_is_ambiguous(&self, path: &Path) -> bool {
        self.visible_path_counts.get(path).copied().unwrap_or(0) > 1
    }
}

/// Bounded-cost evidence for one child-cache replacement.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct ChildCacheRebuildMetrics {
    input_rows: usize,
    operations: usize,
}

/// Atomically replace one accepted child mirror's cache projection.
///
/// Old and new sibling rows are each visited a bounded number of times. A
/// duplicate path that becomes globally unique may require one linear pass over
/// the other already-materialized rows to recover its sole location; crucially,
/// that recovery is shared rather than repeated once per inserted row.
fn replace_child_cache(
    folder_paths: &[PathBuf],
    child_paths: &mut HashMap<PathBuf, Vec<PathBuf>>,
    visible_path_counts: &mut HashMap<PathBuf, usize>,
    item_locations: &mut HashMap<PathBuf, ItemLocation>,
    parent_dir: &Path,
    new_occurrences: &[(usize, PathBuf)],
) -> ChildCacheRebuildMetrics {
    let old_paths = child_paths.remove(parent_dir).unwrap_or_default();
    let input_rows = old_paths.len().saturating_add(new_occurrences.len());
    let mut operations = old_paths.len();
    let new_paths = new_occurrences
        .iter()
        .map(|(_, path)| path.clone())
        .collect::<Vec<_>>();
    operations = operations.saturating_add(new_occurrences.len());

    let mut old_counts = HashMap::<PathBuf, usize>::new();
    for path in old_paths {
        *old_counts.entry(path).or_default() += 1;
    }
    let mut new_counts = HashMap::<PathBuf, usize>::new();
    for (_, path) in new_occurrences {
        *new_counts.entry(path.clone()).or_default() += 1;
    }
    operations = operations.saturating_add(new_occurrences.len());
    let affected = old_counts
        .keys()
        .chain(new_counts.keys())
        .cloned()
        .collect::<HashSet<_>>();

    for path in &affected {
        let previous = visible_path_counts.get(path).copied().unwrap_or(0);
        let next = previous
            .saturating_sub(old_counts.get(path).copied().unwrap_or(0))
            .saturating_add(new_counts.get(path).copied().unwrap_or(0));
        if next == 0 {
            visible_path_counts.remove(path);
        } else {
            visible_path_counts.insert(path.clone(), next);
        }
    }
    operations = operations.saturating_add(affected.len());

    for path in &affected {
        item_locations.remove(path);
    }
    operations = operations.saturating_add(affected.len());
    if !new_paths.is_empty() {
        child_paths.insert(parent_dir.to_path_buf(), new_paths);
    }

    let mut unresolved_unique = affected
        .into_iter()
        .filter(|path| visible_path_counts.get(path) == Some(&1))
        .collect::<HashSet<_>>();
    operations = operations.saturating_add(old_counts.len().saturating_add(new_counts.len()));
    for (index, path) in new_occurrences {
        if unresolved_unique.remove(path) {
            item_locations.insert(
                path.clone(),
                ItemLocation {
                    parent_dir: Some(parent_dir.to_path_buf()),
                    index: *index,
                },
            );
        }
    }
    operations = operations.saturating_add(new_occurrences.len());

    if unresolved_unique.is_empty() {
        return ChildCacheRebuildMetrics {
            input_rows,
            operations,
        };
    }
    for (index, path) in folder_paths.iter().enumerate() {
        operations = operations.saturating_add(1);
        if unresolved_unique.remove(path) {
            item_locations.insert(
                path.clone(),
                ItemLocation {
                    parent_dir: None,
                    index,
                },
            );
        }
    }
    for (other_parent, siblings) in child_paths.iter() {
        // Nothing ever re-enters `unresolved_unique`, so an empty set ends the
        // search rather than merely skipping this parent.
        if unresolved_unique.is_empty() {
            break;
        }
        if other_parent == parent_dir {
            continue;
        }
        for (index, path) in siblings.iter().enumerate() {
            operations = operations.saturating_add(1);
            if unresolved_unique.remove(path) {
                item_locations.insert(
                    path.clone(),
                    ItemLocation {
                        parent_dir: Some(other_parent.clone()),
                        index,
                    },
                );
            }
        }
    }
    debug_assert!(
        unresolved_unique.is_empty(),
        "visible occurrence counts must resolve every globally unique path"
    );
    ChildCacheRebuildMetrics {
        input_rows,
        operations,
    }
}

pub(super) fn child_cache_rebuild_operation_evidence(row_count: usize) -> (usize, usize) {
    let parent = PathBuf::from("/benchmark/parent");
    let old_paths = (0..row_count)
        .map(|index| PathBuf::from(format!("/benchmark/old-{index}")))
        .collect::<Vec<_>>();
    let new_occurrences = (0..row_count)
        .map(|index| (index, PathBuf::from(format!("/benchmark/new-{index}"))))
        .collect::<Vec<_>>();
    let mut child_paths = HashMap::from([(parent.clone(), old_paths.clone())]);
    let mut visible_path_counts = old_paths
        .iter()
        .map(|path| (path.clone(), 1usize))
        .collect::<HashMap<_, _>>();
    let mut item_locations = old_paths
        .into_iter()
        .enumerate()
        .map(|(index, path)| {
            (
                path,
                ItemLocation {
                    parent_dir: Some(parent.clone()),
                    index,
                },
            )
        })
        .collect::<HashMap<_, _>>();
    let metrics = replace_child_cache(
        &[],
        &mut child_paths,
        &mut visible_path_counts,
        &mut item_locations,
        &parent,
        &new_occurrences,
    );
    (metrics.input_rows, metrics.operations)
}

fn remove_matching_items(
    section: &LushtextWorkspaceSection,
    store: &gio::ListStore,
    target_path: &Path,
    child_store: bool,
) -> bool {
    let mut removed_any = false;
    // Remove from the tail so each deletion cannot shift an unvisited row's index.
    for index in (0..store.n_items()).rev() {
        if let Some(item) = store.item(index).and_downcast::<FileTreeItem>()
            && item.path().as_deref() == Some(target_path)
        {
            store.remove(index);
            if child_store {
                record_child_store_remove(section, store, index as usize, 1);
            }
            removed_any = true;
        }
    }
    removed_any
}

/// Apply one splice of a directory's path rows to the caches, as
/// [`replace_child_cache`] would after the same splice, without visiting the
/// unchanged rows before it: the removed and inserted paths, then the
/// siblings after the splice when their indices move. A path whose occurrences
/// drop back to one elsewhere is resolved by the same shared recovery walk.
/// Returns the operations performed.
#[expect(
    clippy::too_many_arguments,
    reason = "the four caches are separate RefCell borrows owned by the section"
)]
fn splice_child_cache(
    folder_paths: &[PathBuf],
    child_paths: &mut HashMap<PathBuf, Vec<PathBuf>>,
    visible_path_counts: &mut HashMap<PathBuf, usize>,
    item_locations: &mut HashMap<PathBuf, ItemLocation>,
    parent_dir: &Path,
    path_start: usize,
    removed: &[PathBuf],
    inserted: &[PathBuf],
) -> usize {
    let mut operations = removed.len().saturating_add(inserted.len());
    let siblings = child_paths.entry(parent_dir.to_path_buf()).or_default();
    let start = path_start.min(siblings.len());
    let end = start.saturating_add(removed.len()).min(siblings.len());
    siblings.splice(start..end, inserted.iter().cloned());
    let tail_start = start.saturating_add(inserted.len());
    let moved = inserted.len() != removed.len();
    let recover =
        release_child_occurrences(visible_path_counts, item_locations, parent_dir, removed);
    for (offset, path) in inserted.iter().enumerate() {
        let next = visible_path_counts
            .get(path)
            .copied()
            .unwrap_or(0)
            .saturating_add(1);
        visible_path_counts.insert(path.clone(), next);
        if next == 1 {
            item_locations.insert(
                path.clone(),
                ItemLocation {
                    parent_dir: Some(parent_dir.to_path_buf()),
                    index: start.saturating_add(offset),
                },
            );
        } else {
            item_locations.remove(path);
        }
    }
    let siblings = child_paths.get(parent_dir).map_or_default(Vec::as_slice);
    if moved {
        for (offset, path) in siblings.iter().enumerate().skip(tail_start) {
            operations = operations.saturating_add(1);
            if let Some(location) = item_locations.get_mut(path)
                && location.parent_dir.as_deref() == Some(parent_dir)
            {
                location.index = offset;
            }
        }
    }
    if siblings.is_empty() {
        child_paths.remove(parent_dir);
    }
    operations.saturating_add(resolve_unique_occurrences(
        folder_paths,
        child_paths,
        visible_path_counts,
        item_locations,
        recover,
    ))
}

/// Forget `removed`, rows of `parent_dir` that left the caches' sibling list
/// already (a superseded store's rows, purged in slices): their occurrence
/// counts and locations, resolving any path left unique elsewhere.
fn forget_child_occurrences(
    folder_paths: &[PathBuf],
    child_paths: &HashMap<PathBuf, Vec<PathBuf>>,
    visible_path_counts: &mut HashMap<PathBuf, usize>,
    item_locations: &mut HashMap<PathBuf, ItemLocation>,
    parent_dir: &Path,
    removed: &[PathBuf],
) -> usize {
    let recover =
        release_child_occurrences(visible_path_counts, item_locations, parent_dir, removed);
    removed.len().saturating_add(resolve_unique_occurrences(
        folder_paths,
        child_paths,
        visible_path_counts,
        item_locations,
        recover,
    ))
}

/// Drop one occurrence of each of `removed` (rows of `parent_dir`), returning
/// the paths left with exactly one occurrence elsewhere.
fn release_child_occurrences(
    visible_path_counts: &mut HashMap<PathBuf, usize>,
    item_locations: &mut HashMap<PathBuf, ItemLocation>,
    parent_dir: &Path,
    removed: &[PathBuf],
) -> Vec<PathBuf> {
    let mut recover = Vec::new();
    for path in removed {
        let next = visible_path_counts
            .get(path)
            .copied()
            .unwrap_or(0)
            .saturating_sub(1);
        if next == 0 {
            visible_path_counts.remove(path);
            item_locations.remove(path);
        } else {
            visible_path_counts.insert(path.clone(), next);
            if item_locations
                .get(path)
                .is_some_and(|location| location.parent_dir.as_deref() == Some(parent_dir))
            {
                item_locations.remove(path);
            }
            if next == 1 {
                recover.push(path.clone());
            }
        }
    }
    recover
}

/// Find the sole location of each path in `recover` that has exactly one
/// occurrence left and no location: one shared walk of the folder rows and
/// the materialized child rows, as `replace_child_cache` does.
fn resolve_unique_occurrences(
    folder_paths: &[PathBuf],
    child_paths: &HashMap<PathBuf, Vec<PathBuf>>,
    visible_path_counts: &HashMap<PathBuf, usize>,
    item_locations: &mut HashMap<PathBuf, ItemLocation>,
    recover: Vec<PathBuf>,
) -> usize {
    let mut unresolved = recover
        .into_iter()
        .filter(|path| {
            visible_path_counts.get(path) == Some(&1) && !item_locations.contains_key(path)
        })
        .collect::<HashSet<_>>();
    if unresolved.is_empty() {
        return 0;
    }
    let mut operations = 0usize;
    for (index, path) in folder_paths.iter().enumerate() {
        operations = operations.saturating_add(1);
        if unresolved.remove(path) {
            item_locations.insert(
                path.clone(),
                ItemLocation {
                    parent_dir: None,
                    index,
                },
            );
        }
    }
    for (other_parent, siblings) in child_paths {
        if unresolved.is_empty() {
            break;
        }
        for (index, path) in siblings.iter().enumerate() {
            operations = operations.saturating_add(1);
            if unresolved.remove(path) {
                item_locations.insert(
                    path.clone(),
                    ItemLocation {
                        parent_dir: Some(other_parent.clone()),
                        index,
                    },
                );
            }
        }
    }
    operations
}

#[cfg(test)]
mod index_tests {
    use super::*;
    use proptest::prelude::*;

    /// Rows the sidebar plans for a directory of `count` files under
    /// `retained_bytes`, and the budget row's counts if it is planned.
    fn directory_rows(count: usize, retained_bytes: u64) -> (usize, Option<(usize, usize)>) {
        let dir = tempfile::tempdir().expect("tempdir");
        for index in 0..count {
            lushtext_services::filesystem::fixture::write_text(
                &dir.path().join(format!("f{index:05}")),
                "",
            );
        }
        let scan = lushtext_services::workspace::file_tree::scan_sidebar_directory(
            dir.path(),
            crate::ui::sidebar::policy::sidebar_scan_budget(
                lushtext_model::values::Bytes::from_bytes(retained_bytes),
            ),
            8,
            || false,
            &lushtext_model::workspace::workspace_visibility::WorkspaceEntryVisibility::default(),
        );
        let limited = scan
            .is_truncated()
            .then_some((scan.entries.len(), scan.examined_entries));
        let rows = desired_child_rows(scan.entries, limited);
        let budget = rows.iter().find_map(|row| match row.placeholder() {
            Some(DirectoryPlaceholder::Budget { shown, total }) => Some((shown, total)),
            _ => None,
        });
        (
            rows.iter().filter(|row| row.path().is_some()).count(),
            budget,
        )
    }

    /// No count cap (`bound-lists-by-budget-not-count`): a directory past
    /// `main`'s 10,000 entries is listed in full, and a budget cut states
    /// exactly how many entries are shown of how many.
    #[test]
    fn no_loss_a_directory_past_mains_cap_lists_every_entry() {
        let budget = crate::ui::sidebar::policy::SIDEBAR_DIRECTORY_RETAINED_BYTES;
        assert_eq!(directory_rows(10_001, budget), (10_001, None));
        let (shown, limited) = directory_rows(500, 64 * 1024);
        assert!(shown < 500);
        assert_eq!(limited, Some((shown, 500)));
    }

    proptest! {
        /// Per-batch cache maintenance equals the full rebuild after the same
        /// splice, across duplicates in other parents and top-level folders.
        #[test]
        fn spliced_child_cache_matches_the_full_rebuild(
            folder_ids in prop::collection::vec(0u8..8, 0..12),
            other_ids in prop::collection::vec(0u8..8, 0..24),
            old_ids in prop::collection::vec(0u8..8, 0..40),
            start in 0usize..40,
            removed in 0usize..40,
            inserted_ids in prop::collection::vec(0u8..8, 0..40),
        ) {
            let parent = PathBuf::from("/workspace/parent");
            let other_parent = PathBuf::from("/workspace/other");
            let folder_paths = folder_ids.into_iter().map(test_path).collect::<Vec<_>>();
            let old = old_ids.into_iter().map(test_path).collect::<Vec<_>>();
            let start = start.min(old.len());
            let end = start.saturating_add(removed).min(old.len());
            let inserted = inserted_ids.into_iter().map(test_path).collect::<Vec<_>>();
            let mut new = old.clone();
            let removed_paths = new.splice(start..end, inserted.iter().cloned()).collect::<Vec<_>>();
            let other_rows = other_ids
                .into_iter()
                .enumerate()
                .map(|(index, id)| (index, test_path(id)))
                .collect::<Vec<_>>();
            let indexed = |rows: &[PathBuf]| {
                rows.iter().cloned().enumerate().collect::<Vec<_>>()
            };

            let (mut counts, mut locations) = oracle(
                &folder_paths,
                &[
                    (parent.clone(), indexed(&old)),
                    (other_parent.clone(), other_rows.clone()),
                ],
            );
            let mut child_paths = HashMap::from([(
                other_parent.clone(),
                other_rows.iter().map(|(_, path)| path.clone()).collect::<Vec<_>>(),
            )]);
            if !old.is_empty() {
                child_paths.insert(parent.clone(), old);
            }
            splice_child_cache(
                &folder_paths,
                &mut child_paths,
                &mut counts,
                &mut locations,
                &parent,
                start,
                &removed_paths,
                &inserted,
            );
            let (expected_counts, expected_locations) = oracle(
                &folder_paths,
                &[(parent.clone(), indexed(&new)), (other_parent, other_rows)],
            );
            prop_assert_eq!(counts, expected_counts);
            prop_assert_eq!(locations, expected_locations);
            if new.is_empty() {
                prop_assert!(!child_paths.contains_key(&parent));
            } else {
                prop_assert_eq!(child_paths.get(&parent), Some(&new));
            }
        }
    }

    fn test_path(id: u8) -> PathBuf {
        PathBuf::from(format!("/workspace/path-{id}"))
    }

    fn oracle(
        folder_paths: &[PathBuf],
        child_rows: &[(PathBuf, Vec<(usize, PathBuf)>)],
    ) -> (HashMap<PathBuf, usize>, HashMap<PathBuf, ItemLocation>) {
        let mut occurrences = HashMap::<PathBuf, Vec<ItemLocation>>::new();
        for (index, path) in folder_paths.iter().enumerate() {
            occurrences
                .entry(path.clone())
                .or_default()
                .push(ItemLocation {
                    parent_dir: None,
                    index,
                });
        }
        for (parent, rows) in child_rows {
            for (index, path) in rows {
                occurrences
                    .entry(path.clone())
                    .or_default()
                    .push(ItemLocation {
                        parent_dir: Some(parent.clone()),
                        index: *index,
                    });
            }
        }
        let counts = occurrences
            .iter()
            .map(|(path, locations)| (path.clone(), locations.len()))
            .collect();
        let locations = occurrences
            .into_iter()
            .filter_map(|(path, locations)| {
                (locations.len() == 1).then(|| (path, locations[0].clone()))
            })
            .collect();
        (counts, locations)
    }

    proptest! {
        #[test]
        fn bulk_child_cache_matches_occurrence_oracle_across_duplicates_and_reorders(
            folder_ids in prop::collection::vec(0u8..8, 0..12),
            other_ids in prop::collection::vec(0u8..8, 0..24),
            old_ids in prop::collection::vec(prop::option::of(0u8..8), 0..40),
            new_ids in prop::collection::vec(prop::option::of(0u8..8), 0..40),
        ) {
            let parent = PathBuf::from("/workspace/parent");
            let other_parent = PathBuf::from("/workspace/other");
            let folder_paths = folder_ids.into_iter().map(test_path).collect::<Vec<_>>();
            let old_rows = old_ids
                .into_iter()
                .enumerate()
                .filter_map(|(index, id)| id.map(|id| (index, test_path(id))))
                .collect::<Vec<_>>();
            let new_rows = new_ids
                .into_iter()
                .enumerate()
                .filter_map(|(index, id)| id.map(|id| (index, test_path(id))))
                .collect::<Vec<_>>();
            let other_rows = other_ids
                .into_iter()
                .enumerate()
                .map(|(index, id)| (index, test_path(id)))
                .collect::<Vec<_>>();

            let (mut counts, mut locations) = oracle(
                &folder_paths,
                &[
                    (parent.clone(), old_rows.clone()),
                    (other_parent.clone(), other_rows.clone()),
                ],
            );
            let mut child_paths = HashMap::from([
                (
                    parent.clone(),
                    old_rows.iter().map(|(_, path)| path.clone()).collect(),
                ),
                (
                    other_parent.clone(),
                    other_rows.iter().map(|(_, path)| path.clone()).collect(),
                ),
            ]);

            replace_child_cache(
                &folder_paths,
                &mut child_paths,
                &mut counts,
                &mut locations,
                &parent,
                &new_rows,
            );

            let (expected_counts, expected_locations) = oracle(
                &folder_paths,
                &[
                    (parent.clone(), new_rows.clone()),
                    (other_parent.clone(), other_rows.clone()),
                ],
            );
            prop_assert_eq!(counts, expected_counts);
            prop_assert_eq!(locations, expected_locations);
            prop_assert_eq!(
                child_paths.get(&other_parent),
                Some(&other_rows.iter().map(|(_, path)| path.clone()).collect::<Vec<_>>())
            );
            if new_rows.is_empty() {
                prop_assert!(!child_paths.contains_key(&parent));
            } else {
                prop_assert_eq!(
                    child_paths.get(&parent),
                    Some(&new_rows.iter().map(|(_, path)| path.clone()).collect::<Vec<_>>())
                );
            }
        }
    }
}
