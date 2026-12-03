// SPDX-License-Identifier: GPL-3.0-or-later

//! Local-history state-machine conformance driver (`extend-shell-conformance-replace-and-history` D3):
//! drives `local_history_service` (`capture_snapshot_for_path_with_caps`,
//! `preserve_snapshot_for_path_with_caps`, `list_snapshots_for_path_recovering`,
//! `load_snapshot_for_path`, `move_path_tree_with_caps`,
//! `reconcile_lineages_with_budget`) against an abstract reference state
//! machine under `backend_tap` faults, `CrossDevice` rename fallback,
//! cleanup-retry failures, and corrupt/missing `index.json` injections.
//!
//! Compiled only under `cfg(test)` and `test-utils`. Names neither `proptest`
//! nor `tempfile`: callers supply the script and a directory they own.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::filesystem::backend_tap::{
    self as tap, Address, Call, Injected, ProtocolKind, TapPlan, TapTrace,
};
use crate::filesystem::leftovers::parse_durable_temp_name;
use crate::filesystem::types::PathStatus;
use crate::filesystem::{
    DirectoryScanPolicy, FileKind, fixture, metadata as fs_metadata, read as fs_read,
    tree as fs_tree,
};
use crate::persistence::app_data_layout::lineage_index_file_name;
use crate::persistence::local_history_service::{
    LocalHistoryCaptureOutcome, LocalHistoryCapturePolicy, LocalHistoryError,
    LocalHistoryReconcileBudget, LocalHistoryRetentionCaps, LocalHistorySnapshotListing,
    SnapshotPreservation, capture_snapshot_for_path_with_caps,
    fail_next_obsolete_lineage_cleanup_for_path_for_test, list_snapshots_for_path_recovering,
    load_snapshot_for_path, local_history_dir, move_path_tree_with_caps,
    preserve_snapshot_for_path_with_caps, reconcile_lineages_with_budget,
    resolve_document_identity,
};
use crate::persistence::recovery_metadata::RecoveryProblem;
use lushtext_model::persistence::local_history::{
    LocalHistoryDocument, LocalHistorySnapshotMeta, LocalHistorySnapshotOrigin,
};
use lushtext_model::persistence::sidecar_identity::{DocumentSidecarIdentity, sha256_digest};
use lushtext_model::values::Bytes;
use lushtext_model::values::{SnapshotId, UnixMillis};

/// Number of logical document slots managed by the local-history conformance sandbox.
pub const HISTORY_DOCS: usize = 4;

/// Default small retention caps used to exercise per-document and global pruning quickly.
pub const DEFAULT_TEST_CAPS: LocalHistoryRetentionCaps = LocalHistoryRetentionCaps {
    per_document: 3,
    global: 5,
};

const PAYLOADS: [&str; 6] = [
    "alpha\n",
    "alpha\r\nbeta\rgamma\n",
    "bravo — λ\n",
    "charlie\r\ndelta\n",
    "echo\n",
    "foxtrot\r",
];

const ORIGINS: [LocalHistorySnapshotOrigin; 4] = [
    LocalHistorySnapshotOrigin::Baseline,
    LocalHistorySnapshotOrigin::Periodic,
    LocalHistorySnapshotOrigin::Save,
    LocalHistorySnapshotOrigin::RestoreSafety,
];

fn normalize_text(text: &str) -> String {
    if !text.contains('\r') {
        return text.to_string();
    }
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Fault injected during one local-history operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryFault {
    None,
    /// Fail the `call`-th tap point inside the operation.
    ScopeWide(usize),
    /// Fail `Call::SyncDir` inside a nested `Write` `SyncDir` step.
    WriteSyncDir,
    /// Fail `Call::Rename` inside a nested `Write` step.
    WriteRename,
}

/// Corrupt or anomalous state injected into a lineage directory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CorruptionKind {
    /// Overwrite `index.json` with malformed JSON (repairable from `.txt` bodies).
    MalformedJson,
    /// Remove `index.json` while leaving `.txt` bodies intact.
    MissingIndex,
    /// Replace `index.json` with a directory (`UnsupportedFileKind`, `PreservedInPlace`).
    IndexIsDirectory,
    /// Add a non-`.txt` file alongside malformed `index.json` (ambiguous repair).
    AmbiguousExtraFile,
    /// Delete one `.txt` snapshot body while keeping `index.json`.
    DeleteOneBody,
    /// Move a valid lineage directory to a non-canonical path for `reconcile_lineages_with_budget`.
    MismatchedDirectory,
}

/// Rename/move scenario between logical workspace paths.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveRoute {
    FileAToB,
    FileBToA,
    DirSubToMoved,
    DirMovedToSub,
}

/// One step in a local-history conformance script.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalHistoryOp {
    Capture {
        doc_idx: usize,
        payload_idx: usize,
        dedup: bool,
        origin_idx: u8,
        fault: HistoryFault,
    },
    Preserve {
        doc_idx: usize,
        payload_idx: usize,
        backdate_ms: u64,
        fault: HistoryFault,
    },
    ListAndLoad {
        doc_idx: usize,
        snapshot_idx: usize,
    },
    MoveTree {
        route: MoveRoute,
        cross_device: bool,
        fail_cleanup: bool,
        fault: HistoryFault,
    },
    InjectCorruption {
        doc_idx: usize,
        kind: CorruptionKind,
    },
    Reconcile {
        max_lineages: usize,
        fail_cleanup: bool,
        fault: HistoryFault,
    },
    Crash,
}

/// Enabled-indexed operation for generated local-history conformance scripts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalHistoryIndexedOp {
    pub op_index: usize,
    pub doc_idx: usize,
    pub payload_idx: usize,
    pub dedup: bool,
    pub origin_idx: u8,
    pub backdate_ms: u64,
    pub snapshot_idx: usize,
    pub route: MoveRoute,
    pub cross_device: bool,
    pub fail_cleanup: bool,
    pub corruption: CorruptionKind,
    pub max_lineages: usize,
    pub fault: HistoryFault,
}

/// Coverage counters across one or more local-history conformance runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LocalHistoryReachCounts {
    pub total_ops: usize,
    pub captures_stored: usize,
    pub captures_deduped: usize,
    pub normalized_captures: usize,
    pub per_doc_prunes: usize,
    pub global_prunes: usize,
    pub preserves_stored: usize,
    pub preserves_skipped: usize,
    pub list_loads: usize,
    pub move_trees: usize,
    pub move_cross_device: usize,
    pub move_cleanup_failures: usize,
    pub corruptions_injected: usize,
    pub corrupt_repairs: usize,
    pub preserved_unwritable_verified: usize,
    pub reconciles: usize,
    pub crashes: usize,
    pub faults_injected: usize,
    pub leftovers_observed: usize,
}

impl LocalHistoryReachCounts {
    /// Accumulate counters from another run.
    pub fn add_assign(&mut self, other: &Self) {
        self.total_ops += other.total_ops;
        self.captures_stored += other.captures_stored;
        self.captures_deduped += other.captures_deduped;
        self.normalized_captures += other.normalized_captures;
        self.per_doc_prunes += other.per_doc_prunes;
        self.global_prunes += other.global_prunes;
        self.preserves_stored += other.preserves_stored;
        self.preserves_skipped += other.preserves_skipped;
        self.list_loads += other.list_loads;
        self.move_trees += other.move_trees;
        self.move_cross_device += other.move_cross_device;
        self.move_cleanup_failures += other.move_cleanup_failures;
        self.corruptions_injected += other.corruptions_injected;
        self.corrupt_repairs += other.corrupt_repairs;
        self.preserved_unwritable_verified += other.preserved_unwritable_verified;
        self.reconciles += other.reconciles;
        self.crashes += other.crashes;
        self.faults_injected += other.faults_injected;
        self.leftovers_observed += other.leftovers_observed;
    }
}

/// Typed divergence returned when `local_history_service` violates its contract.
#[derive(Debug, thiserror::Error)]
pub enum LocalHistoryConformanceError {
    #[error("step {step_idx} ({op}): {detail}")]
    Divergence {
        step_idx: usize,
        op: &'static str,
        detail: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IndexHealth {
    Clean,
    CorruptRepairable,
    CorruptAmbiguous,
    MissingIndexWithBodies,
    PreservedInPlace,
}

#[derive(Clone, Debug)]
struct ModelSnapshot {
    meta: LocalHistorySnapshotMeta,
    body_deleted: bool,
}

#[derive(Clone, Debug)]
struct LineageModel {
    identity: DocumentSidecarIdentity,
    health: IndexHealth,
    preserved_index_bytes: Option<Vec<u8>>,
    snapshots: Vec<ModelSnapshot>,
    /// Bodies written on disk whose `index.json` commit was missing or cleared.
    unindexed_bodies: Vec<(SnapshotId, String)>,
    has_ambiguous_file: bool,
}

impl LineageModel {
    fn new(identity: DocumentSidecarIdentity) -> Self {
        Self {
            identity,
            health: IndexHealth::Clean,
            preserved_index_bytes: None,
            snapshots: Vec::new(),
            unindexed_bodies: Vec::new(),
            has_ambiguous_file: false,
        }
    }

    fn sort_newest_first(&mut self) {
        self.snapshots.sort_by(|left, right| {
            right
                .meta
                .captured_at_millis
                .cmp(&left.meta.captured_at_millis)
                .then_with(|| right.meta.snapshot_id.cmp(&left.meta.snapshot_id))
        });
    }

    fn all_known_body_ids(&self) -> HashSet<SnapshotId> {
        let mut ids = HashSet::new();
        for snap in &self.snapshots {
            if !snap.body_deleted {
                ids.insert(snap.meta.snapshot_id.clone());
            }
        }
        for (id, _) in &self.unindexed_bodies {
            ids.insert(id.clone());
        }
        ids
    }
}

struct HistoryEnv {
    workspace_dir: PathBuf,
    data_dir: PathBuf,
    caps: LocalHistoryRetentionCaps,
    doc_paths: [PathBuf; HISTORY_DOCS],
    /// Abstract lineages keyed by canonical `sidecar_id`.
    lineages: BTreeMap<String, LineageModel>,
    /// Mismatched lineage directories injected for reconciliation testing.
    mismatched_dirs: BTreeMap<String, LineageModel>,
    /// Non-canonical cleanup-retry directories left by obsolete-cleanup faults.
    pending_cleanup_dirs: HashSet<PathBuf>,
    /// Snapshot IDs whose body was intentionally removed by `DeleteOneBody`.
    deleted_bodies: HashSet<SnapshotId>,
    seq: u64,
    counts: LocalHistoryReachCounts,
}

#[derive(Clone, Copy)]
struct MoveSpec {
    route: MoveRoute,
    cross_device: bool,
    fail_cleanup: bool,
    fault: HistoryFault,
}

impl HistoryEnv {
    fn new(root: &Path, caps: LocalHistoryRetentionCaps) -> Self {
        let canon_root = fs_metadata::canonical_path(root).unwrap_or_else(|_| root.to_path_buf());
        let workspace_dir = canon_root.join("workspace");
        let data_dir = canon_root.join("data");
        fixture::create_dir_all(&workspace_dir);
        fixture::create_dir_all(&data_dir);
        let doc_paths = [
            workspace_dir.join("a.txt"),
            workspace_dir.join("b.txt"),
            workspace_dir.join("sub").join("c.txt"),
            workspace_dir.join("moved").join("c.txt"),
        ];
        for path in &doc_paths {
            if let Some(parent) = path.parent() {
                fixture::create_dir_all(parent);
            }
            fixture::write_text(path, "seed\n");
        }
        Self {
            workspace_dir,
            data_dir,
            caps,
            doc_paths,
            lineages: BTreeMap::new(),
            mismatched_dirs: BTreeMap::new(),
            pending_cleanup_dirs: HashSet::new(),
            deleted_bodies: HashSet::new(),
            seq: 0,
            counts: LocalHistoryReachCounts::default(),
        }
    }

    fn err(
        step_idx: usize,
        op: &'static str,
        detail: impl Into<String>,
    ) -> LocalHistoryConformanceError {
        LocalHistoryConformanceError::Divergence {
            step_idx,
            op,
            detail: detail.into(),
        }
    }

    fn ensure_doc_present(&self, doc_idx: usize) -> &Path {
        let path = &self.doc_paths[doc_idx % HISTORY_DOCS];
        if !fs_metadata::exists(path) {
            if let Some(parent) = path.parent() {
                fixture::create_dir_all(parent);
            }
            fixture::write_text(path, "reseeded\n");
        }
        path
    }

    fn doc_dir_for_id(&self, sidecar_id: &str) -> PathBuf {
        local_history_dir(&self.data_dir).join(sidecar_id)
    }

    fn snapshot_body_path(doc_dir: &Path, snapshot_id: &SnapshotId) -> PathBuf {
        doc_dir.join(format!("{}.txt", snapshot_id.as_str()))
    }

    fn apply_fault(plan: TapPlan, fault: HistoryFault) -> TapPlan {
        match fault {
            HistoryFault::None => plan,
            HistoryFault::ScopeWide(call) => {
                plan.inject(Address::ScopeWide { call }, Injected::FAIL)
            }
            HistoryFault::WriteSyncDir => plan.inject(
                Address::NextInAction {
                    kind: ProtocolKind::Write,
                    action: "SyncDir",
                    call: Call::SyncDir,
                },
                Injected::FAIL,
            ),
            HistoryFault::WriteRename => plan.inject(
                Address::NextInAction {
                    kind: ProtocolKind::Write,
                    action: "Rename",
                    call: Call::Rename,
                },
                Injected::FAIL,
            ),
        }
    }

    fn record_injected(&mut self, trace: &TapTrace) {
        let step_hits = trace
            .steps
            .iter()
            .flat_map(|s| s.calls.iter())
            .filter(|c| c.injected)
            .count();
        let loose_hits = trace.loose_calls.iter().filter(|c| c.injected).count();
        self.counts.faults_injected += step_hits + loose_hits;
    }

    fn enforce_model_global_retention(&mut self) {
        let total: usize = self
            .lineages
            .values()
            .filter(|l| l.health == IndexHealth::Clean)
            .map(|l| l.snapshots.len())
            .sum();
        if total <= self.caps.global {
            return;
        }
        self.counts.global_prunes += total - self.caps.global;
        let mut all = Vec::new();
        for (id, lineage) in &self.lineages {
            if lineage.health != IndexHealth::Clean {
                continue;
            }
            for snap in &lineage.snapshots {
                all.push((
                    id.clone(),
                    snap.meta.captured_at_millis,
                    snap.meta.snapshot_id.clone(),
                ));
            }
        }
        all.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| right.2.cmp(&left.2)));
        let keep: HashSet<(String, SnapshotId)> = all
            .into_iter()
            .take(self.caps.global)
            .map(|(doc_id, _, snap_id)| (doc_id, snap_id))
            .collect();
        let mut drop_lineages = Vec::new();
        for (doc_id, lineage) in &mut self.lineages {
            if lineage.health != IndexHealth::Clean {
                continue;
            }
            lineage
                .snapshots
                .retain(|snap| keep.contains(&(doc_id.clone(), snap.meta.snapshot_id.clone())));
            if lineage.snapshots.is_empty()
                && lineage.unindexed_bodies.is_empty()
                && !lineage.has_ambiguous_file
            {
                drop_lineages.push(doc_id.clone());
            }
        }
        for doc_id in drop_lineages {
            self.lineages.remove(&doc_id);
        }
    }

    fn resync_model_from_disk(
        &mut self,
        step_idx: usize,
        op: &'static str,
    ) -> Result<(), LocalHistoryConformanceError> {
        let base_dir = local_history_dir(&self.data_dir);
        if !fs_metadata::exists(&base_dir) {
            self.lineages.clear();
            self.mismatched_dirs.clear();
            self.pending_cleanup_dirs.clear();
            return Ok(());
        }

        let entries = fs_tree::scan_directory(
            &base_dir,
            DirectoryScanPolicy {
                max_entries: 1024,
                include_hidden: true,
            },
        )
        .map_err(|e| Self::err(step_idx, op, format!("scan local-history root: {e}")))?;

        let mut next_lineages = BTreeMap::new();
        let mut next_mismatched = BTreeMap::new();
        let mut next_pending_cleanup = HashSet::new();

        for entry in entries {
            if Path::new(&entry.file_name)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("tmp"))
            {
                if parse_durable_temp_name(&entry.file_name).is_none() {
                    return Err(Self::err(
                        step_idx,
                        op,
                        format!("unsweepable temp leftover at root: {}", entry.file_name),
                    ));
                }
                self.counts.leftovers_observed += 1;
                continue;
            }
            if entry.kind != FileKind::Directory {
                continue;
            }

            let dir_name = entry.file_name.clone();
            let prev = self
                .lineages
                .get(&dir_name)
                .or_else(|| self.mismatched_dirs.get(&dir_name))
                .cloned();
            let index_path = entry.path.join(lineage_index_file_name());
            let dir_entries = fs_tree::scan_directory(
                &entry.path,
                DirectoryScanPolicy {
                    max_entries: 1024,
                    include_hidden: true,
                },
            )
            .map_err(|e| Self::err(step_idx, op, format!("scan {}: {e}", entry.path.display())))?;

            let mut disk_bodies: BTreeMap<SnapshotId, String> = BTreeMap::new();
            let mut has_ambiguous = false;
            for item in &dir_entries {
                if Path::new(&item.file_name)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("tmp"))
                {
                    if parse_durable_temp_name(&item.file_name).is_none() {
                        return Err(Self::err(
                            step_idx,
                            op,
                            format!("unsweepable temp leftover: {}", item.file_name),
                        ));
                    }
                    self.counts.leftovers_observed += 1;
                    continue;
                }
                if item.file_name == lineage_index_file_name() {
                    continue;
                }
                if item.kind == FileKind::File
                    && item.path.extension().and_then(|e| e.to_str()) == Some("txt")
                    && let Some(stem) = item.path.file_stem().and_then(|s| s.to_str())
                {
                    let text = fs_read::text(&item.path).map_err(|e| {
                        Self::err(
                            step_idx,
                            op,
                            format!(
                                "snapshot body {} is not valid UTF-8: {e}",
                                item.path.display()
                            ),
                        )
                    })?;
                    if text.contains('\r') {
                        return Err(Self::err(
                            step_idx,
                            op,
                            format!(
                                "snapshot body {} contains unnormalized CR",
                                item.path.display()
                            ),
                        ));
                    }
                    disk_bodies.insert(SnapshotId::new(stem), text);
                } else if item.kind == FileKind::File {
                    has_ambiguous = true;
                }
            }

            if !fs_metadata::exists(&index_path) {
                let mut model = prev.unwrap_or_else(|| {
                    LineageModel::new(DocumentSidecarIdentity::from_paths(
                        self.doc_paths[0].clone(),
                        self.doc_paths[0].clone(),
                    ))
                });
                model.health = if disk_bodies.is_empty() && !has_ambiguous {
                    IndexHealth::Clean
                } else {
                    IndexHealth::MissingIndexWithBodies
                };
                model.snapshots.clear();
                model.unindexed_bodies = disk_bodies.into_iter().collect();
                model.has_ambiguous_file = has_ambiguous;
                next_lineages.insert(dir_name, model);
                continue;
            }

            if fs_metadata::path_status(&index_path)
                .is_ok_and(|s| !matches!(s, crate::filesystem::PathStatus::File))
            {
                let mut model = prev.unwrap_or_else(|| {
                    LineageModel::new(DocumentSidecarIdentity::from_paths(
                        self.doc_paths[0].clone(),
                        self.doc_paths[0].clone(),
                    ))
                });
                model.health = IndexHealth::PreservedInPlace;
                model.preserved_index_bytes = None;
                model.unindexed_bodies = disk_bodies.into_iter().collect();
                model.has_ambiguous_file = has_ambiguous;
                next_lineages.insert(dir_name, model);
                continue;
            }

            let raw_bytes = fixture::read_bytes(&index_path);
            let parsed = serde_json::from_slice::<serde_json::Value>(&raw_bytes);

            let env_doc = parsed.ok().and_then(|v| {
                let data = v.get("data")?.clone();
                serde_json::from_value::<LocalHistoryDocument>(data).ok()
            });

            let Some(doc) = env_doc else {
                let mut model = prev.unwrap_or_else(|| {
                    LineageModel::new(DocumentSidecarIdentity::from_paths(
                        self.doc_paths[0].clone(),
                        self.doc_paths[0].clone(),
                    ))
                });
                model.health = if has_ambiguous {
                    IndexHealth::CorruptAmbiguous
                } else {
                    IndexHealth::CorruptRepairable
                };
                model.has_ambiguous_file = has_ambiguous;
                model.unindexed_bodies = disk_bodies.into_iter().collect();
                next_lineages.insert(dir_name, model);
                continue;
            };

            // Verify newest-first ordering and no duplicate IDs in valid index.json.
            let mut seen_ids = HashSet::new();
            for pair in doc.snapshots.windows(2) {
                let ordering_ok = pair[0].captured_at_millis > pair[1].captured_at_millis
                    || (pair[0].captured_at_millis == pair[1].captured_at_millis
                        && pair[0].snapshot_id >= pair[1].snapshot_id);
                if !ordering_ok {
                    return Err(Self::err(
                        step_idx,
                        op,
                        format!("index {} is not sorted newest-first", index_path.display()),
                    ));
                }
            }
            for meta in &doc.snapshots {
                if !seen_ids.insert(meta.snapshot_id.clone()) {
                    return Err(Self::err(
                        step_idx,
                        op,
                        format!(
                            "duplicate snapshot_id {} in {}",
                            meta.snapshot_id,
                            index_path.display()
                        ),
                    ));
                }
            }

            let is_pending_cleanup = self.pending_cleanup_dirs.contains(&entry.path);

            let mut model_snaps = Vec::with_capacity(doc.snapshots.len());
            for meta in &doc.snapshots {
                if let Some(body_text) = disk_bodies.get(&meta.snapshot_id) {
                    if Bytes::from_usize_saturating(body_text.len()) != meta.byte_len {
                        return Err(Self::err(
                            step_idx,
                            op,
                            format!("byte_len mismatch for snapshot {}", meta.snapshot_id),
                        ));
                    }
                    if sha256_digest(body_text.as_bytes()) != meta.content_sha256 {
                        return Err(Self::err(
                            step_idx,
                            op,
                            format!("content_sha256 mismatch for snapshot {}", meta.snapshot_id),
                        ));
                    }
                    model_snaps.push(ModelSnapshot {
                        meta: meta.clone(),
                        body_deleted: false,
                    });
                } else if self.deleted_bodies.contains(&meta.snapshot_id) || is_pending_cleanup {
                    model_snaps.push(ModelSnapshot {
                        meta: meta.clone(),
                        body_deleted: true,
                    });
                } else {
                    return Err(Self::err(
                        step_idx,
                        op,
                        format!(
                            "valid index {} references missing body {}",
                            index_path.display(),
                            meta.snapshot_id
                        ),
                    ));
                }
            }

            let listed_ids: HashSet<SnapshotId> = doc
                .snapshots
                .iter()
                .map(|s| s.snapshot_id.clone())
                .collect();
            let unindexed = disk_bodies
                .into_iter()
                .filter(|(id, _)| !listed_ids.contains(id))
                .collect();

            let model = LineageModel {
                identity: doc.identity.clone(),
                health: IndexHealth::Clean,
                preserved_index_bytes: None,
                snapshots: model_snaps,
                unindexed_bodies: unindexed,
                has_ambiguous_file: has_ambiguous,
            };

            if doc.identity.sidecar_id.as_str() != dir_name {
                if is_pending_cleanup {
                    next_pending_cleanup.insert(entry.path);
                }
                next_mismatched.insert(dir_name, model);
            } else if is_pending_cleanup {
                next_pending_cleanup.insert(entry.path);
                next_lineages.insert(dir_name, model);
            } else {
                next_lineages.insert(dir_name, model);
            }
        }

        self.lineages = next_lineages;
        self.mismatched_dirs = next_mismatched;
        self.pending_cleanup_dirs = next_pending_cleanup;
        let active_ids: HashSet<SnapshotId> = self
            .lineages
            .values()
            .chain(self.mismatched_dirs.values())
            .flat_map(|p| p.snapshots.iter())
            .filter(|s| s.body_deleted)
            .map(|s| s.meta.snapshot_id.clone())
            .collect();
        self.deleted_bodies.retain(|id| active_ids.contains(id));
        Ok(())
    }

    fn verify_caps_after_store(
        &self,
        step_idx: usize,
        op: &'static str,
        written_sidecar_id: Option<&str>,
    ) -> Result<(), LocalHistoryConformanceError> {
        if let Some(dir_name) = written_sidecar_id
            && let Some(lineage) = self.lineages.get(dir_name)
            && lineage.health == IndexHealth::Clean
            && lineage.snapshots.len() > self.caps.per_document
        {
            return Err(Self::err(
                step_idx,
                op,
                format!(
                    "lineage {dir_name} exceeded per_document cap ({} > {})",
                    lineage.snapshots.len(),
                    self.caps.per_document
                ),
            ));
        }

        if self.mismatched_dirs.is_empty()
            && self.pending_cleanup_dirs.is_empty()
            && self
                .lineages
                .values()
                .all(|l| l.health == IndexHealth::Clean)
        {
            let total_clean: usize = self.lineages.values().map(|l| l.snapshots.len()).sum();
            if total_clean > self.caps.global {
                return Err(Self::err(
                    step_idx,
                    op,
                    format!(
                        "store exceeded global cap ({total_clean} > {})",
                        self.caps.global
                    ),
                ));
            }
        }
        Ok(())
    }

    fn step_capture(
        &mut self,
        step_idx: usize,
        doc_idx: usize,
        payload_idx: usize,
        dedup: bool,
        origin_idx: u8,
        fault: HistoryFault,
    ) -> Result<(), LocalHistoryConformanceError> {
        let op = "Capture";
        let path = self.ensure_doc_present(doc_idx).to_path_buf();
        let identity = resolve_document_identity(&path)
            .map_err(|e| Self::err(step_idx, op, format!("resolve identity: {e}")))?;
        let sidecar_id = identity.sidecar_id.as_str().to_string();
        let raw_text = PAYLOADS[payload_idx % PAYLOADS.len()];
        let normalized = normalize_text(raw_text);
        let origin = ORIGINS[usize::from(origin_idx) % ORIGINS.len()];
        let policy = if dedup {
            LocalHistoryCapturePolicy::DeduplicateLatest
        } else {
            LocalHistoryCapturePolicy::PreserveDuplicate
        };

        let existing = self
            .lineages
            .get(&sidecar_id)
            .or_else(|| self.mismatched_dirs.get(&sidecar_id));
        let was_preserved = existing.is_some_and(|l| l.health == IndexHealth::PreservedInPlace);
        let was_repairable = existing.is_some_and(|l| {
            l.health == IndexHealth::CorruptRepairable && !l.unindexed_bodies.is_empty()
        });
        let candidate_byte_len = Bytes::from_usize_saturating(normalized.len());
        let content_sha256 = sha256_digest(normalized.as_bytes());
        let expected_dup = fault == HistoryFault::None
            && dedup
            && existing.is_some_and(|l| match l.health {
                IndexHealth::Clean => l.snapshots.first().is_some_and(|s| {
                    s.meta.byte_len == candidate_byte_len && s.meta.content_sha256 == content_sha256
                }),
                IndexHealth::CorruptRepairable => l
                    .unindexed_bodies
                    .iter()
                    .max_by(|a, b| a.0.cmp(&b.0))
                    .is_some_and(|(_, text)| {
                        Bytes::from_usize_saturating(text.len()) == candidate_byte_len
                            && sha256_digest(text.as_bytes()) == content_sha256
                    }),
                _ => false,
            });
        let prev_len = existing
            .filter(|l| l.health == IndexHealth::Clean)
            .map_or(0, |l| l.snapshots.len());

        let plan = Self::apply_fault(TapPlan::record(), fault);
        let guard = tap::install(plan);
        let result = capture_snapshot_for_path_with_caps(
            &self.data_dir,
            &path,
            raw_text,
            origin,
            policy,
            self.caps,
        );
        let trace = guard.finish();
        self.record_injected(&trace);

        let mut stored = false;
        match result {
            Ok(LocalHistoryCaptureOutcome::SkippedDuplicate) => {
                if was_repairable {
                    self.counts.corrupt_repairs += 1;
                }
                self.counts.captures_deduped += 1;
                if fault == HistoryFault::None && !expected_dup {
                    return Err(Self::err(
                        step_idx,
                        op,
                        "capture skipped duplicate when model expected store",
                    ));
                }
            }
            Ok(LocalHistoryCaptureOutcome::Stored(meta)) => {
                if was_repairable {
                    self.counts.corrupt_repairs += 1;
                }
                if was_preserved {
                    return Err(Self::err(
                        step_idx,
                        op,
                        "capture overwrote preserved future-version index",
                    ));
                }
                if expected_dup {
                    return Err(Self::err(
                        step_idx,
                        op,
                        "capture stored snapshot when DeduplicateLatest should have skipped",
                    ));
                }
                self.counts.captures_stored += 1;
                stored = true;
                if raw_text.contains('\r') {
                    self.counts.normalized_captures += 1;
                }
                let entry = self
                    .lineages
                    .entry(sidecar_id.clone())
                    .or_insert_with(|| LineageModel::new(identity));
                entry.health = IndexHealth::Clean;
                entry.snapshots.push(ModelSnapshot {
                    meta,
                    body_deleted: false,
                });
                entry.sort_newest_first();
                if entry.snapshots.len() > self.caps.per_document {
                    self.counts.per_doc_prunes += 1;
                    entry.snapshots.truncate(self.caps.per_document);
                }
                if prev_len == self.caps.per_document
                    && entry.snapshots.len() == self.caps.per_document
                {
                    self.counts.per_doc_prunes += 1;
                }
                self.enforce_model_global_retention();
            }
            Err(err) => {
                if was_preserved {
                    let index_path = self
                        .doc_dir_for_id(&sidecar_id)
                        .join(lineage_index_file_name());
                    if !fs_metadata::path_status(&index_path).is_ok_and(PathStatus::is_directory) {
                        return Err(Self::err(
                            step_idx,
                            op,
                            "preserved directory index was modified on failed capture",
                        ));
                    }
                    self.counts.preserved_unwritable_verified += 1;
                } else if fault == HistoryFault::None
                    && self.mismatched_dirs.is_empty()
                    && self.pending_cleanup_dirs.is_empty()
                {
                    // Note: fault-free capture can legitimately fail only if an unreadable/corrupt
                    // non-canonical lineage exists during global retention or if preserved.
                    return Err(Self::err(
                        step_idx,
                        op,
                        format!("unexpected fault-free capture error: {err}"),
                    ));
                }
            }
        }

        self.resync_model_from_disk(step_idx, op)?;
        if fault == HistoryFault::None && stored {
            self.verify_caps_after_store(step_idx, op, Some(&sidecar_id))?;
        }
        Ok(())
    }

    fn step_preserve(
        &mut self,
        step_idx: usize,
        doc_idx: usize,
        payload_idx: usize,
        backdate_ms: u64,
        fault: HistoryFault,
    ) -> Result<(), LocalHistoryConformanceError> {
        let op = "Preserve";
        let path = self.ensure_doc_present(doc_idx).to_path_buf();
        let identity = resolve_document_identity(&path)
            .map_err(|e| Self::err(step_idx, op, format!("resolve identity: {e}")))?;
        let sidecar_id = identity.sidecar_id.as_str().to_string();
        let raw_text = PAYLOADS[payload_idx % PAYLOADS.len()];
        let now_ms = UnixMillis::now().get();
        let captured_at = UnixMillis::new(now_ms.saturating_sub(backdate_ms));

        let plan = Self::apply_fault(TapPlan::record(), fault);
        let guard = tap::install(plan);
        let result = preserve_snapshot_for_path_with_caps(
            &self.data_dir,
            &path,
            raw_text,
            LocalHistorySnapshotOrigin::RestoreSafety,
            captured_at,
            self.caps,
        );
        let trace = guard.finish();
        self.record_injected(&trace);

        let stored = matches!(result, Ok(SnapshotPreservation::Stored));
        match result {
            Ok(SnapshotPreservation::Skipped) => {
                self.counts.preserves_skipped += 1;
            }
            Ok(SnapshotPreservation::Stored) => {
                if raw_text.contains('\r') {
                    return Err(Self::err(
                        step_idx,
                        op,
                        "preserve_snapshot_for_path stored text containing CR",
                    ));
                }
                self.counts.preserves_stored += 1;
            }
            Err(err) => {
                if fault == HistoryFault::None
                    && self
                        .lineages
                        .values()
                        .all(|l| l.health != IndexHealth::PreservedInPlace)
                {
                    return Err(Self::err(
                        step_idx,
                        op,
                        format!("unexpected fault-free preserve error: {err}"),
                    ));
                }
            }
        }

        self.resync_model_from_disk(step_idx, op)?;
        if fault == HistoryFault::None && stored {
            self.verify_caps_after_store(step_idx, op, Some(&sidecar_id))?;
        }
        Ok(())
    }

    fn step_list_and_load(
        &mut self,
        step_idx: usize,
        doc_idx: usize,
        snapshot_idx: usize,
    ) -> Result<(), LocalHistoryConformanceError> {
        let op = "ListAndLoad";
        self.counts.list_loads += 1;
        let path = self.ensure_doc_present(doc_idx).to_path_buf();
        let identity = resolve_document_identity(&path)
            .map_err(|e| Self::err(step_idx, op, format!("resolve identity: {e}")))?;
        let sidecar_id = identity.sidecar_id.as_str().to_string();
        let doc_dir = self.doc_dir_for_id(&sidecar_id);

        let before = self.lineages.get(&sidecar_id).cloned();
        let listing: LocalHistorySnapshotListing =
            list_snapshots_for_path_recovering(&self.data_dir, &path)
                .map_err(|e| Self::err(step_idx, op, format!("list_recovering failed: {e}")))?;

        if let Some(prev) = &before {
            match prev.health {
                IndexHealth::PreservedInPlace => {
                    if !listing.snapshots.is_empty() {
                        return Err(Self::err(
                            step_idx,
                            op,
                            "preserved directory index exposed snapshots",
                        ));
                    }
                    let index_path = doc_dir.join(lineage_index_file_name());
                    if !fs_metadata::path_status(&index_path).is_ok_and(PathStatus::is_directory) {
                        return Err(Self::err(
                            step_idx,
                            op,
                            "preserved directory index was removed during list",
                        ));
                    }
                    for body_id in prev.all_known_body_ids() {
                        if !fs_metadata::exists(&Self::snapshot_body_path(&doc_dir, &body_id)) {
                            return Err(Self::err(
                                step_idx,
                                op,
                                format!("snapshot body {body_id} vanished under preserved index"),
                            ));
                        }
                    }
                    self.counts.preserved_unwritable_verified += 1;
                }
                IndexHealth::CorruptAmbiguous => {
                    if !listing.snapshots.is_empty() {
                        return Err(Self::err(
                            step_idx,
                            op,
                            "ambiguous corrupt lineage exposed guessed snapshots",
                        ));
                    }
                    for body_id in prev.all_known_body_ids() {
                        if !fs_metadata::exists(&Self::snapshot_body_path(&doc_dir, &body_id)) {
                            return Err(Self::err(
                                step_idx,
                                op,
                                format!(
                                    "snapshot body {body_id} vanished during ambiguous repair skip"
                                ),
                            ));
                        }
                    }
                }
                IndexHealth::CorruptRepairable => {
                    let expected_bodies: HashSet<SnapshotId> = prev
                        .unindexed_bodies
                        .iter()
                        .map(|(id, _)| id.clone())
                        .collect();
                    let repaired_ids: HashSet<SnapshotId> = listing
                        .snapshots
                        .iter()
                        .map(|s| s.snapshot_id.clone())
                        .collect();
                    if repaired_ids != expected_bodies {
                        return Err(Self::err(
                            step_idx,
                            op,
                            format!(
                                "repaired snapshots {repaired_ids:?} did not match bodies {expected_bodies:?}"
                            ),
                        ));
                    }
                    if !listing
                        .snapshots
                        .iter()
                        .all(|s| s.origin == LocalHistorySnapshotOrigin::Recovered)
                    {
                        return Err(Self::err(
                            step_idx,
                            op,
                            "repaired snapshots must carry Recovered origin",
                        ));
                    }
                    if !expected_bodies.is_empty() {
                        self.counts.corrupt_repairs += 1;
                    }
                }
                IndexHealth::MissingIndexWithBodies => {
                    if !listing.snapshots.is_empty() {
                        return Err(Self::err(
                            step_idx,
                            op,
                            "missing index should return empty without guessing",
                        ));
                    }
                    for body_id in prev.all_known_body_ids() {
                        if !fs_metadata::exists(&Self::snapshot_body_path(&doc_dir, &body_id)) {
                            return Err(Self::err(
                                step_idx,
                                op,
                                format!("body {body_id} vanished on missing-index list"),
                            ));
                        }
                    }
                }
                IndexHealth::Clean => {
                    if listing.snapshots.len() != prev.snapshots.len() {
                        return Err(Self::err(
                            step_idx,
                            op,
                            format!(
                                "clean listing count {} != model {}",
                                listing.snapshots.len(),
                                prev.snapshots.len()
                            ),
                        ));
                    }
                }
            }
        }

        if !listing.snapshots.is_empty() {
            let chosen = &listing.snapshots[snapshot_idx % listing.snapshots.len()];
            let model_deleted = before.as_ref().is_some_and(|p| {
                p.snapshots
                    .iter()
                    .any(|s| s.meta.snapshot_id == chosen.snapshot_id && s.body_deleted)
            });
            let loaded = load_snapshot_for_path(&self.data_dir, &path, &chosen.snapshot_id);
            if model_deleted {
                if loaded.is_ok() {
                    return Err(Self::err(
                        step_idx,
                        op,
                        "load_snapshot_for_path succeeded for deleted body",
                    ));
                }
            } else {
                let snap = loaded
                    .map_err(|e| Self::err(step_idx, op, format!("load_snapshot_for_path: {e}")))?
                    .ok_or_else(|| {
                        Self::err(
                            step_idx,
                            op,
                            format!("listed snapshot {} missing on load", chosen.snapshot_id),
                        )
                    })?;
                if snap.text.contains('\r') {
                    return Err(Self::err(step_idx, op, "loaded snapshot contains CR"));
                }
                if sha256_digest(snap.text.as_bytes()) != chosen.content_sha256 {
                    return Err(Self::err(step_idx, op, "loaded snapshot hash mismatch"));
                }
            }
        }

        self.resync_model_from_disk(step_idx, op)
    }

    fn step_move_tree(
        &mut self,
        step_idx: usize,
        spec: MoveSpec,
    ) -> Result<(), LocalHistoryConformanceError> {
        let MoveSpec {
            route,
            cross_device,
            fail_cleanup,
            fault,
        } = spec;
        let op = "MoveTree";
        self.counts.move_trees += 1;

        let (old_path, new_path) = match route {
            MoveRoute::FileAToB => (self.doc_paths[0].clone(), self.doc_paths[1].clone()),
            MoveRoute::FileBToA => (self.doc_paths[1].clone(), self.doc_paths[0].clone()),
            MoveRoute::DirSubToMoved => (
                self.workspace_dir.join("sub"),
                self.workspace_dir.join("moved"),
            ),
            MoveRoute::DirMovedToSub => (
                self.workspace_dir.join("moved"),
                self.workspace_dir.join("sub"),
            ),
        };

        if !fs_metadata::exists(&old_path) {
            if matches!(route, MoveRoute::DirSubToMoved | MoveRoute::DirMovedToSub) {
                fixture::create_dir_all(&old_path);
                fixture::write_text(&old_path.join("c.txt"), "reseeded\n");
            } else {
                fixture::write_text(&old_path, "reseeded\n");
            }
        }
        if !fs_metadata::exists(&new_path) {
            fixture::rename(&old_path, &new_path);
        }

        let mut preexisting_unindexed_bodies: BTreeMap<String, HashSet<SnapshotId>> =
            BTreeMap::new();
        for (sidecar_id, lineage) in self.lineages.iter().chain(self.mismatched_dirs.iter()) {
            let ids: Vec<SnapshotId> =
                if lineage.health == IndexHealth::Clean && !lineage.unindexed_bodies.is_empty() {
                    lineage
                        .unindexed_bodies
                        .iter()
                        .map(|(id, _)| id.clone())
                        .collect()
                } else if matches!(
                    lineage.health,
                    IndexHealth::MissingIndexWithBodies | IndexHealth::CorruptAmbiguous
                ) {
                    lineage.all_known_body_ids().into_iter().collect()
                } else {
                    Vec::new()
                };
            if ids.is_empty() {
                continue;
            }
            preexisting_unindexed_bodies
                .entry(sidecar_id.clone())
                .or_default()
                .extend(ids.iter().cloned());
            if let Some((d, c)) = crate::notes::note_storage::rebase_identity_paths(
                &lineage.identity,
                &old_path,
                &new_path,
            ) {
                let target_id = DocumentSidecarIdentity::from_paths(d, c);
                preexisting_unindexed_bodies
                    .entry(target_id.sidecar_id.as_str().to_string())
                    .or_default()
                    .extend(ids);
            }
        }

        // Only the merge branch in `migrate_loaded_document` triggers `remove_obsolete_lineage`
        // (and `CrossDevice` per-snapshot copy fallback). Determine if merge branch applies.
        let mut armed_cleanup_dir = None;
        if fail_cleanup && fault == HistoryFault::None {
            for (sidecar_id, lineage) in &self.lineages {
                if lineage.health != IndexHealth::Clean {
                    continue;
                }
                if let Some((d, c)) = crate::notes::note_storage::rebase_identity_paths(
                    &lineage.identity,
                    &old_path,
                    &new_path,
                ) {
                    let target_id = DocumentSidecarIdentity::from_paths(d, c);
                    let target_sidecar = target_id.sidecar_id.as_str();
                    let target_dir = self.doc_dir_for_id(target_sidecar);
                    let src_dir = self.doc_dir_for_id(sidecar_id);
                    let target_preserved = self
                        .lineages
                        .get(target_sidecar)
                        .is_some_and(|l| l.health == IndexHealth::PreservedInPlace);
                    if src_dir != target_dir
                        && fs_metadata::exists(&target_dir)
                        && !target_preserved
                    {
                        fail_next_obsolete_lineage_cleanup_for_path_for_test(&src_dir);
                        armed_cleanup_dir = Some(src_dir);
                        break;
                    }
                }
            }
        }

        let mut plan = Self::apply_fault(TapPlan::record(), fault);
        if cross_device && fault == HistoryFault::None {
            plan = plan.inject(
                Address::NextInAction {
                    kind: ProtocolKind::Rename,
                    action: "Rename",
                    call: Call::Rename,
                },
                Injected::CrossDevice,
            );
        }

        let guard = tap::install(plan);
        let result = move_path_tree_with_caps(&self.data_dir, &old_path, &new_path, self.caps);
        let trace = guard.finish();
        if armed_cleanup_dir.is_some()
            && !matches!(
                result,
                Err(LocalHistoryError::ObsoleteLineageCleanup { .. })
            )
        {
            // Disarm an unconsumed cleanup failure so it cannot bleed into a later Reconcile step.
            fail_next_obsolete_lineage_cleanup_for_path_for_test(Path::new(
                "/__lushtext_disarm_obsolete_lineage_cleanup__",
            ));
        }
        self.record_injected(&trace);

        if cross_device
            && trace
                .steps
                .iter()
                .flat_map(|s| s.calls.iter())
                .any(|c| c.injected && c.call == Call::Rename)
        {
            self.counts.move_cross_device += 1;
        }

        let move_succeeded = result.is_ok();
        match result {
            Ok(_migrated) => {}
            Err(LocalHistoryError::ObsoleteLineageCleanup { path, .. }) => {
                self.counts.move_cleanup_failures += 1;
                if !fs_metadata::exists(&path) {
                    return Err(Self::err(
                        step_idx,
                        op,
                        "cleanup failure reported for nonexistent obsolete lineage",
                    ));
                }
                self.pending_cleanup_dirs.insert(path);
            }
            Err(err) => {
                // Any mid-migration failure during merge/move can leave the obsolete source
                // directory with its old `index.json` while some `.txt` bodies already moved
                // to the target directory for retry. This applies to both canonical
                // lineages and mismatched directories whose identity matched `old_path`.
                for (sidecar_id, lineage) in self.lineages.iter().chain(self.mismatched_dirs.iter())
                {
                    if lineage.health == IndexHealth::Clean
                        && let Some((d, c)) = crate::notes::note_storage::rebase_identity_paths(
                            &lineage.identity,
                            &old_path,
                            &new_path,
                        )
                    {
                        let src_dir = self.doc_dir_for_id(sidecar_id);
                        if self.pending_cleanup_dirs.contains(&src_dir) {
                            let target_id = DocumentSidecarIdentity::from_paths(d, c);
                            self.pending_cleanup_dirs
                                .insert(self.doc_dir_for_id(target_id.sidecar_id.as_str()));
                        }
                        self.pending_cleanup_dirs.insert(src_dir);
                    }
                }
                if fault == HistoryFault::None
                    && !cross_device
                    && armed_cleanup_dir.is_none()
                    && self
                        .lineages
                        .values()
                        .all(|l| l.health != IndexHealth::PreservedInPlace)
                {
                    return Err(Self::err(
                        step_idx,
                        op,
                        format!("unexpected fault-free move_path_tree error: {err}"),
                    ));
                }
            }
        }

        self.resync_model_from_disk(step_idx, op)?;
        if move_succeeded && fault == HistoryFault::None && armed_cleanup_dir.is_none() {
            for (sidecar_id, lineage) in &self.lineages {
                if lineage.health == IndexHealth::Clean
                    && !lineage.has_ambiguous_file
                    && !self
                        .pending_cleanup_dirs
                        .contains(&self.doc_dir_for_id(sidecar_id))
                {
                    let allowed = preexisting_unindexed_bodies.get(sidecar_id);
                    let unexpected = lineage
                        .unindexed_bodies
                        .iter()
                        .filter(|(id, _)| !allowed.is_some_and(|set| set.contains(id)))
                        .count();
                    if unexpected > 0 {
                        return Err(Self::err(
                            step_idx,
                            op,
                            format!(
                                "fault-free move_path_tree left {unexpected} unindexed snapshot body(ies) in clean lineage {sidecar_id}"
                            ),
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    fn step_inject_corruption(
        &mut self,
        step_idx: usize,
        doc_idx: usize,
        kind: CorruptionKind,
    ) -> Result<(), LocalHistoryConformanceError> {
        let op = "InjectCorruption";
        let path = self.ensure_doc_present(doc_idx).to_path_buf();
        let identity = resolve_document_identity(&path)
            .map_err(|e| Self::err(step_idx, op, format!("resolve identity: {e}")))?;
        let sidecar_id = identity.sidecar_id.as_str().to_string();
        let doc_dir = self.doc_dir_for_id(&sidecar_id);
        let index_path = doc_dir.join(lineage_index_file_name());

        if !fs_metadata::exists(&doc_dir) {
            return Ok(());
        }
        let index_is_dir =
            fs_metadata::path_status(&index_path).is_ok_and(PathStatus::is_directory);
        if index_is_dir
            && matches!(
                kind,
                CorruptionKind::MalformedJson
                    | CorruptionKind::MissingIndex
                    | CorruptionKind::AmbiguousExtraFile
                    | CorruptionKind::IndexIsDirectory
            )
        {
            return Ok(());
        }
        self.counts.corruptions_injected += 1;

        match kind {
            CorruptionKind::MalformedJson => {
                fixture::write_text(&index_path, "{malformed local-history index");
            }
            CorruptionKind::MissingIndex => {
                fixture::remove_file(&index_path);
            }
            CorruptionKind::IndexIsDirectory => {
                fixture::remove_file(&index_path);
                fixture::create_dir_all(&index_path);
            }
            CorruptionKind::AmbiguousExtraFile => {
                fixture::write_text(&index_path, "{malformed local-history index");
                fixture::write_text(&doc_dir.join("ambiguous.bin"), "keep me");
            }
            CorruptionKind::DeleteOneBody => {
                if let Some(lineage) = self.lineages.get_mut(&sidecar_id)
                    && let Some(snap) = lineage.snapshots.iter_mut().find(|s| !s.body_deleted)
                {
                    fixture::remove_file(&Self::snapshot_body_path(
                        &doc_dir,
                        &snap.meta.snapshot_id,
                    ));
                    snap.body_deleted = true;
                    self.deleted_bodies.insert(snap.meta.snapshot_id.clone());
                }
            }
            CorruptionKind::MismatchedDirectory => {
                if self
                    .lineages
                    .get(&sidecar_id)
                    .is_some_and(|l| l.health == IndexHealth::Clean)
                {
                    self.seq += 1;
                    let mismatched_name = format!("mismatched-{}", self.seq);
                    let mismatched_dir = local_history_dir(&self.data_dir).join(&mismatched_name);
                    if !fs_metadata::exists(&mismatched_dir) {
                        fixture::rename(&doc_dir, &mismatched_dir);
                        if self.pending_cleanup_dirs.remove(&doc_dir) {
                            self.pending_cleanup_dirs.insert(mismatched_dir);
                        }
                        if let Some(lineage) = self.lineages.remove(&sidecar_id) {
                            self.mismatched_dirs.insert(mismatched_name, lineage);
                        }
                    }
                }
            }
        }

        self.resync_model_from_disk(step_idx, op)
    }

    fn step_reconcile(
        &mut self,
        step_idx: usize,
        max_lineages: usize,
        _fail_cleanup: bool,
        fault: HistoryFault,
    ) -> Result<(), LocalHistoryConformanceError> {
        let op = "Reconcile";
        self.counts.reconciles += 1;
        let max_lineages = (max_lineages % 6).max(1);

        let plan = Self::apply_fault(TapPlan::record(), fault);
        let guard = tap::install(plan);
        let report = reconcile_lineages_with_budget(
            &self.data_dir,
            LocalHistoryReconcileBudget::new(max_lineages, Duration::from_secs(30)),
        );
        let trace = guard.finish();
        self.record_injected(&trace);

        match report {
            Ok(report) => {
                if report.scanned_lineages > max_lineages {
                    return Err(Self::err(
                        step_idx,
                        op,
                        format!(
                            "scanned_lineages {} exceeded budget {max_lineages}",
                            report.scanned_lineages
                        ),
                    ));
                }
                for diagnostic in &report.diagnostics {
                    if let RecoveryProblem::RepairSkipped { detail } = &diagnostic.problem
                        && detail.starts_with("lineage reconciliation was incomplete:")
                        && let Some(dir) = diagnostic.original_path.parent()
                    {
                        let dir_buf = dir.to_path_buf();
                        if self.pending_cleanup_dirs.contains(&dir_buf)
                            && let Some(name) = dir.file_name().and_then(|n| n.to_str())
                            && let Some(lineage) = self.mismatched_dirs.get(name)
                        {
                            self.pending_cleanup_dirs
                                .insert(self.doc_dir_for_id(lineage.identity.sidecar_id.as_str()));
                        }
                        self.pending_cleanup_dirs.insert(dir_buf);
                    }
                }
                if report
                    .diagnostics
                    .iter()
                    .any(|d| matches!(d.problem, RecoveryProblem::Repaired { .. }))
                {
                    self.counts.corrupt_repairs += 1;
                }
            }
            Err(err) => {
                for dir_name in self.mismatched_dirs.keys() {
                    self.pending_cleanup_dirs
                        .insert(self.doc_dir_for_id(dir_name));
                }
                if fault == HistoryFault::None {
                    return Err(Self::err(
                        step_idx,
                        op,
                        format!("unexpected fault-free reconcile error: {err}"),
                    ));
                }
            }
        }

        self.resync_model_from_disk(step_idx, op)
    }

    fn step_crash(&mut self, step_idx: usize) -> Result<(), LocalHistoryConformanceError> {
        self.counts.crashes += 1;
        self.resync_model_from_disk(step_idx, "Crash")
    }
}

/// Execute `ops` inside caller-owned `root` against `local_history_service`
/// using `caps` and verify all metadata, body, retention, migration, and
/// corruption-recovery invariants after every step.
///
/// # Errors
///
/// Returns the first conformance or invariant divergence.
pub fn check_local_history_script(
    root: &Path,
    caps: LocalHistoryRetentionCaps,
    ops: &[LocalHistoryOp],
) -> Result<LocalHistoryReachCounts, LocalHistoryConformanceError> {
    let mut env = HistoryEnv::new(root, caps);
    for (step_idx, &op) in ops.iter().enumerate() {
        env.counts.total_ops += 1;
        run_history_op(&mut env, step_idx, op)?;
    }
    Ok(env.counts)
}

/// Execute an enabled-indexed local-history conformance script inside
/// caller-owned `root`.
///
/// # Errors
///
/// Returns the first conformance or invariant divergence.
pub fn check_local_history_indexed_script(
    root: &Path,
    caps: LocalHistoryRetentionCaps,
    ops: &[LocalHistoryIndexedOp],
) -> Result<LocalHistoryReachCounts, LocalHistoryConformanceError> {
    let mut env = HistoryEnv::new(root, caps);
    for (step_idx, &indexed) in ops.iter().enumerate() {
        env.counts.total_ops += 1;
        let op = pick_enabled_history_op(&env, indexed);
        run_history_op(&mut env, step_idx, op)?;
    }
    Ok(env.counts)
}

fn pick_enabled_history_op(env: &HistoryEnv, indexed: LocalHistoryIndexedOp) -> LocalHistoryOp {
    #[derive(Clone, Copy)]
    enum Kind {
        Capture,
        Preserve,
        ListAndLoad,
        MoveTree,
        InjectCorruption,
        Reconcile,
        Crash,
    }
    let has_lineages = !env.lineages.is_empty();
    let has_mismatched_or_corrupt = !env.mismatched_dirs.is_empty()
        || env
            .lineages
            .values()
            .any(|l| l.health != IndexHealth::Clean);

    let mut choices = Vec::new();
    let push_n = |vec: &mut Vec<Kind>, kind: Kind, n: usize| {
        for _ in 0..n {
            vec.push(kind);
        }
    };
    if has_lineages {
        push_n(&mut choices, Kind::Capture, 6);
        push_n(&mut choices, Kind::Preserve, 2);
        push_n(
            &mut choices,
            Kind::ListAndLoad,
            if has_mismatched_or_corrupt { 6 } else { 3 },
        );
        push_n(&mut choices, Kind::MoveTree, 3);
        push_n(&mut choices, Kind::InjectCorruption, 2);
        push_n(
            &mut choices,
            Kind::Reconcile,
            if has_mismatched_or_corrupt { 4 } else { 1 },
        );
        push_n(&mut choices, Kind::Crash, 1);
    } else {
        push_n(&mut choices, Kind::Capture, 7);
        push_n(&mut choices, Kind::Preserve, 2);
        push_n(&mut choices, Kind::Crash, 1);
    }

    match choices[indexed.op_index % choices.len()] {
        Kind::Capture => LocalHistoryOp::Capture {
            doc_idx: indexed.doc_idx,
            payload_idx: indexed.payload_idx,
            dedup: indexed.dedup,
            origin_idx: indexed.origin_idx,
            fault: indexed.fault,
        },
        Kind::Preserve => LocalHistoryOp::Preserve {
            doc_idx: indexed.doc_idx,
            payload_idx: indexed.payload_idx,
            backdate_ms: indexed.backdate_ms,
            fault: indexed.fault,
        },
        Kind::ListAndLoad => {
            let doc_idx = (0..HISTORY_DOCS)
                .find(|&i| {
                    resolve_document_identity(&env.doc_paths[i])
                        .ok()
                        .and_then(|id| env.lineages.get(id.sidecar_id.as_str()))
                        .is_some_and(|l| l.health != IndexHealth::Clean)
                })
                .filter(|_| indexed.doc_idx.is_multiple_of(2))
                .unwrap_or(indexed.doc_idx);
            LocalHistoryOp::ListAndLoad {
                doc_idx,
                snapshot_idx: indexed.snapshot_idx,
            }
        }
        Kind::MoveTree => LocalHistoryOp::MoveTree {
            route: indexed.route,
            cross_device: indexed.cross_device,
            fail_cleanup: indexed.fail_cleanup,
            fault: indexed.fault,
        },
        Kind::InjectCorruption => {
            let clean_docs: Vec<usize> = (0..HISTORY_DOCS)
                .filter(|&i| {
                    resolve_document_identity(&env.doc_paths[i])
                        .ok()
                        .and_then(|id| env.lineages.get(id.sidecar_id.as_str()))
                        .is_some_and(|l| l.health == IndexHealth::Clean && !l.snapshots.is_empty())
                })
                .collect();
            let doc_idx = if clean_docs.is_empty() {
                indexed.doc_idx
            } else {
                clean_docs[indexed.doc_idx % clean_docs.len()]
            };
            LocalHistoryOp::InjectCorruption {
                doc_idx,
                kind: indexed.corruption,
            }
        }
        Kind::Reconcile => LocalHistoryOp::Reconcile {
            max_lineages: indexed.max_lineages,
            fail_cleanup: indexed.fail_cleanup,
            fault: indexed.fault,
        },
        Kind::Crash => LocalHistoryOp::Crash,
    }
}

fn run_history_op(
    env: &mut HistoryEnv,
    step_idx: usize,
    op: LocalHistoryOp,
) -> Result<(), LocalHistoryConformanceError> {
    match op {
        LocalHistoryOp::Capture {
            doc_idx,
            payload_idx,
            dedup,
            origin_idx,
            fault,
        } => env.step_capture(step_idx, doc_idx, payload_idx, dedup, origin_idx, fault),
        LocalHistoryOp::Preserve {
            doc_idx,
            payload_idx,
            backdate_ms,
            fault,
        } => env.step_preserve(step_idx, doc_idx, payload_idx, backdate_ms, fault),
        LocalHistoryOp::ListAndLoad {
            doc_idx,
            snapshot_idx,
        } => env.step_list_and_load(step_idx, doc_idx, snapshot_idx),
        LocalHistoryOp::MoveTree {
            route,
            cross_device,
            fail_cleanup,
            fault,
        } => env.step_move_tree(
            step_idx,
            MoveSpec {
                route,
                cross_device,
                fail_cleanup,
                fault,
            },
        ),
        LocalHistoryOp::InjectCorruption { doc_idx, kind } => {
            env.step_inject_corruption(step_idx, doc_idx, kind)
        }
        LocalHistoryOp::Reconcile {
            max_lineages,
            fail_cleanup,
            fault,
        } => env.step_reconcile(step_idx, max_lineages, fail_cleanup, fault),
        LocalHistoryOp::Crash => env.step_crash(step_idx),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn cross_device_cleanup_retry_and_retention_script_conforms() {
        let root = TempDir::new().expect("tempdir");
        let ops = [
            LocalHistoryOp::Capture {
                doc_idx: 0,
                payload_idx: 1,
                dedup: true,
                origin_idx: 0,
                fault: HistoryFault::None,
            },
            LocalHistoryOp::Capture {
                doc_idx: 0,
                payload_idx: 1,
                dedup: true,
                origin_idx: 2,
                fault: HistoryFault::None,
            },
            LocalHistoryOp::Capture {
                doc_idx: 0,
                payload_idx: 2,
                dedup: true,
                origin_idx: 2,
                fault: HistoryFault::None,
            },
            LocalHistoryOp::Capture {
                doc_idx: 0,
                payload_idx: 4,
                dedup: true,
                origin_idx: 2,
                fault: HistoryFault::None,
            },
            LocalHistoryOp::Capture {
                doc_idx: 0,
                payload_idx: 5,
                dedup: true,
                origin_idx: 2,
                fault: HistoryFault::None,
            },
            LocalHistoryOp::Capture {
                doc_idx: 1,
                payload_idx: 0,
                dedup: true,
                origin_idx: 2,
                fault: HistoryFault::None,
            },
            LocalHistoryOp::MoveTree {
                route: MoveRoute::FileAToB,
                cross_device: true,
                fail_cleanup: true,
                fault: HistoryFault::None,
            },
            LocalHistoryOp::MoveTree {
                route: MoveRoute::FileAToB,
                cross_device: true,
                fail_cleanup: false,
                fault: HistoryFault::None,
            },
            LocalHistoryOp::ListAndLoad {
                doc_idx: 1,
                snapshot_idx: 0,
            },
        ];
        let counts = check_local_history_script(root.path(), DEFAULT_TEST_CAPS, &ops)
            .expect("script conforms");
        assert_eq!(counts.captures_stored, 5);
        assert_eq!(counts.captures_deduped, 1);
        assert!(counts.normalized_captures >= 1);
        assert!(counts.per_doc_prunes >= 1);
        assert_eq!(counts.move_cross_device, 1);
        assert_eq!(counts.move_cleanup_failures, 1);
    }

    #[test]
    fn corrupt_index_repair_vs_preservation_script_conforms() {
        let root = TempDir::new().expect("tempdir");
        let ops = [
            LocalHistoryOp::Capture {
                doc_idx: 0,
                payload_idx: 2,
                dedup: true,
                origin_idx: 2,
                fault: HistoryFault::None,
            },
            LocalHistoryOp::InjectCorruption {
                doc_idx: 0,
                kind: CorruptionKind::MalformedJson,
            },
            LocalHistoryOp::ListAndLoad {
                doc_idx: 0,
                snapshot_idx: 0,
            },
            LocalHistoryOp::InjectCorruption {
                doc_idx: 0,
                kind: CorruptionKind::IndexIsDirectory,
            },
            LocalHistoryOp::ListAndLoad {
                doc_idx: 0,
                snapshot_idx: 0,
            },
            LocalHistoryOp::Capture {
                doc_idx: 0,
                payload_idx: 4,
                dedup: true,
                origin_idx: 2,
                fault: HistoryFault::None,
            },
            LocalHistoryOp::Capture {
                doc_idx: 2,
                payload_idx: 0,
                dedup: true,
                origin_idx: 2,
                fault: HistoryFault::None,
            },
            LocalHistoryOp::InjectCorruption {
                doc_idx: 2,
                kind: CorruptionKind::MismatchedDirectory,
            },
            LocalHistoryOp::Reconcile {
                max_lineages: 4,
                fail_cleanup: false,
                fault: HistoryFault::None,
            },
        ];
        let counts = check_local_history_script(root.path(), DEFAULT_TEST_CAPS, &ops)
            .expect("corrupt-index and reconcile script conforms");
        assert_eq!(counts.corrupt_repairs, 1);
        assert!(counts.preserved_unwritable_verified >= 2);
        assert_eq!(counts.reconciles, 1);
    }

    #[test]
    fn capture_with_unreadable_index_preserves_existing_history() {
        let root = TempDir::new().expect("tempdir");
        let ops = [
            LocalHistoryOp::Capture {
                doc_idx: 0,
                payload_idx: 0,
                dedup: false,
                origin_idx: 0,
                fault: HistoryFault::None,
            },
            LocalHistoryOp::Capture {
                doc_idx: 0,
                payload_idx: 1,
                dedup: false,
                origin_idx: 2,
                fault: HistoryFault::ScopeWide(2),
            },
            LocalHistoryOp::ListAndLoad {
                doc_idx: 0,
                snapshot_idx: 0,
            },
        ];
        let counts = check_local_history_script(root.path(), DEFAULT_TEST_CAPS, &ops)
            .expect("unreadable index read failure must preserve existing snapshots");
        assert_eq!(counts.captures_stored, 1);
        assert_eq!(counts.list_loads, 1);
    }

    #[test]
    fn reconcile_drops_entries_already_moved_by_interrupted_merge() {
        let root = TempDir::new().expect("tempdir");
        let ops = [
            LocalHistoryOp::Capture {
                doc_idx: 3,
                payload_idx: 0,
                dedup: false,
                origin_idx: 0,
                fault: HistoryFault::None,
            },
            LocalHistoryOp::InjectCorruption {
                doc_idx: 3,
                kind: CorruptionKind::MismatchedDirectory,
            },
            LocalHistoryOp::Capture {
                doc_idx: 2,
                payload_idx: 3,
                dedup: false,
                origin_idx: 1,
                fault: HistoryFault::None,
            },
            LocalHistoryOp::MoveTree {
                route: MoveRoute::DirMovedToSub,
                cross_device: false,
                fail_cleanup: true,
                fault: HistoryFault::WriteRename,
            },
            LocalHistoryOp::Reconcile {
                max_lineages: 3,
                fail_cleanup: false,
                fault: HistoryFault::None,
            },
        ];
        let counts = check_local_history_script(root.path(), DEFAULT_TEST_CAPS, &ops)
            .expect("reconcile after interrupted move must not leave dangling index entry");
        assert_eq!(counts.reconciles, 1);
    }

    #[test]
    fn move_path_tree_after_interrupted_rename_does_not_clobber_merged_index() {
        let root = TempDir::new().expect("tempdir");
        let ops = [
            LocalHistoryOp::Capture {
                doc_idx: 1,
                payload_idx: 0,
                dedup: false,
                origin_idx: 0,
                fault: HistoryFault::None,
            },
            LocalHistoryOp::Capture {
                doc_idx: 1,
                payload_idx: 1,
                dedup: false,
                origin_idx: 1,
                fault: HistoryFault::None,
            },
            LocalHistoryOp::Capture {
                doc_idx: 1,
                payload_idx: 2,
                dedup: false,
                origin_idx: 2,
                fault: HistoryFault::None,
            },
            LocalHistoryOp::MoveTree {
                route: MoveRoute::FileBToA,
                cross_device: true,
                fail_cleanup: false,
                fault: HistoryFault::WriteRename,
            },
            LocalHistoryOp::Capture {
                doc_idx: 1,
                payload_idx: 4,
                dedup: false,
                origin_idx: 2,
                fault: HistoryFault::None,
            },
            LocalHistoryOp::MoveTree {
                route: MoveRoute::FileBToA,
                cross_device: false,
                fail_cleanup: false,
                fault: HistoryFault::None,
            },
            LocalHistoryOp::ListAndLoad {
                doc_idx: 0,
                snapshot_idx: 0,
            },
        ];
        let counts = check_local_history_script(root.path(), DEFAULT_TEST_CAPS, &ops)
            .expect("move after interrupted rename must preserve merged index");
        assert_eq!(counts.move_trees, 2);
        assert_eq!(counts.list_loads, 1);
    }

    #[test]
    fn capture_at_cap_with_index_write_fault_preserves_existing_snapshot_bodies() {
        for call in 0..24 {
            let root = TempDir::new().expect("tempdir");
            let ops = [
                LocalHistoryOp::Capture {
                    doc_idx: 0,
                    payload_idx: 0,
                    dedup: true,
                    origin_idx: 2,
                    fault: HistoryFault::None,
                },
                LocalHistoryOp::Capture {
                    doc_idx: 0,
                    payload_idx: 2,
                    dedup: true,
                    origin_idx: 2,
                    fault: HistoryFault::None,
                },
                LocalHistoryOp::Capture {
                    doc_idx: 0,
                    payload_idx: 4,
                    dedup: true,
                    origin_idx: 2,
                    fault: HistoryFault::None,
                },
                LocalHistoryOp::Capture {
                    doc_idx: 0,
                    payload_idx: 5,
                    dedup: true,
                    origin_idx: 2,
                    fault: HistoryFault::ScopeWide(call),
                },
            ];
            check_local_history_script(root.path(), DEFAULT_TEST_CAPS, &ops)
                .unwrap_or_else(|e| panic!("fault at ScopeWide({call}) failed: {e}"));
        }
    }

    #[test]
    fn regression_move_tree_preserves_preexisting_unindexed_body_across_dir_rename() {
        let root = TempDir::new().expect("tempdir");
        let ops = [
            LocalHistoryIndexedOp {
                op_index: 367_241_921_449_770,
                doc_idx: 0,
                payload_idx: 0,
                dedup: false,
                origin_idx: 0,
                backdate_ms: 0,
                snapshot_idx: 0,
                route: MoveRoute::FileAToB,
                cross_device: false,
                fail_cleanup: false,
                corruption: CorruptionKind::MalformedJson,
                max_lineages: 1,
                fault: HistoryFault::None,
            },
            LocalHistoryIndexedOp {
                op_index: 10_333_663_595_222_615_568,
                doc_idx: 3,
                payload_idx: 0,
                dedup: false,
                origin_idx: 0,
                backdate_ms: 0,
                snapshot_idx: 5_573_237,
                route: MoveRoute::DirSubToMoved,
                cross_device: false,
                fail_cleanup: true,
                corruption: CorruptionKind::MissingIndex,
                max_lineages: 4,
                fault: HistoryFault::WriteSyncDir,
            },
            LocalHistoryIndexedOp {
                op_index: 3_102_996_904_338_218_104,
                doc_idx: 1,
                payload_idx: 3,
                dedup: true,
                origin_idx: 2,
                backdate_ms: 86_400_000,
                snapshot_idx: 15_194_668_812_616_070_841,
                route: MoveRoute::DirSubToMoved,
                cross_device: false,
                fail_cleanup: true,
                corruption: CorruptionKind::MissingIndex,
                max_lineages: 4,
                fault: HistoryFault::None,
            },
            LocalHistoryIndexedOp {
                op_index: 14_261_862_679_419_354_791,
                doc_idx: 1,
                payload_idx: 4,
                dedup: true,
                origin_idx: 0,
                backdate_ms: 5_000,
                snapshot_idx: 1_236_969_912_963_595_139,
                route: MoveRoute::FileAToB,
                cross_device: true,
                fail_cleanup: false,
                corruption: CorruptionKind::MismatchedDirectory,
                max_lineages: 3,
                fault: HistoryFault::None,
            },
            LocalHistoryIndexedOp {
                op_index: 12_340_448_208_592_640_975,
                doc_idx: 3,
                payload_idx: 1,
                dedup: true,
                origin_idx: 0,
                backdate_ms: 0,
                snapshot_idx: 11_881_458_384_017_205_813,
                route: MoveRoute::DirSubToMoved,
                cross_device: true,
                fail_cleanup: false,
                corruption: CorruptionKind::MalformedJson,
                max_lineages: 4,
                fault: HistoryFault::None,
            },
            LocalHistoryIndexedOp {
                op_index: 725_332_979_234_270_939,
                doc_idx: 3,
                payload_idx: 1,
                dedup: false,
                origin_idx: 1,
                backdate_ms: 86_400_000,
                snapshot_idx: 13_503_529_715_356_712_149,
                route: MoveRoute::DirMovedToSub,
                cross_device: false,
                fail_cleanup: false,
                corruption: CorruptionKind::MalformedJson,
                max_lineages: 3,
                fault: HistoryFault::ScopeWide(17),
            },
            LocalHistoryIndexedOp {
                op_index: 18_084_160_518_530_629_865,
                doc_idx: 1,
                payload_idx: 2,
                dedup: false,
                origin_idx: 1,
                backdate_ms: 86_400_000,
                snapshot_idx: 15_625_022_444_339_697_275,
                route: MoveRoute::FileBToA,
                cross_device: true,
                fail_cleanup: false,
                corruption: CorruptionKind::MalformedJson,
                max_lineages: 2,
                fault: HistoryFault::None,
            },
            LocalHistoryIndexedOp {
                op_index: 3_331_652_025_211_277_304,
                doc_idx: 3,
                payload_idx: 2,
                dedup: false,
                origin_idx: 2,
                backdate_ms: 86_400_000,
                snapshot_idx: 17_282_685_110_730_174_470,
                route: MoveRoute::DirMovedToSub,
                cross_device: false,
                fail_cleanup: false,
                corruption: CorruptionKind::DeleteOneBody,
                max_lineages: 1,
                fault: HistoryFault::None,
            },
            LocalHistoryIndexedOp {
                op_index: 2_426_503_545_242_159_702,
                doc_idx: 2,
                payload_idx: 3,
                dedup: true,
                origin_idx: 3,
                backdate_ms: 5_000,
                snapshot_idx: 12_985_823_687_083_078_427,
                route: MoveRoute::DirMovedToSub,
                cross_device: false,
                fail_cleanup: false,
                corruption: CorruptionKind::MalformedJson,
                max_lineages: 2,
                fault: HistoryFault::None,
            },
            LocalHistoryIndexedOp {
                op_index: 1_174_273_059_922_031_627,
                doc_idx: 1,
                payload_idx: 4,
                dedup: true,
                origin_idx: 1,
                backdate_ms: 0,
                snapshot_idx: 1_595_867_749_134_050_553,
                route: MoveRoute::FileAToB,
                cross_device: true,
                fail_cleanup: false,
                corruption: CorruptionKind::MismatchedDirectory,
                max_lineages: 4,
                fault: HistoryFault::None,
            },
        ];
        check_local_history_indexed_script(root.path(), DEFAULT_TEST_CAPS, &ops)
            .expect("rebased dir rename preserves pre-existing unindexed crash evidence");
    }
}
