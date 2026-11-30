// SPDX-License-Identifier: GPL-3.0-or-later

//! Replace All lockstep conformance driver (`extend-shell-conformance-replace-and-history` D2):
//! drives the real Replace All shells (`replace/apply.rs`, `replace/undo.rs`,
//! and `search_backup.rs`) over a caller-owned sandbox directory under
//! `backend_tap` faults, external target mutations, and simulated crashes, and
//! replays every recorded `TapTrace` through `ReplaceFileProtocol`,
//! `ReplaceUndoProtocol`, `shrink_step`, and `replace/protocol/env_model.rs`.
//!
//! Compiled only under `cfg(test)` and `test-utils`. Names neither `proptest`
//! nor `tempfile`: callers supply the script and a directory they own.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::filesystem::backend_tap::{
    self as tap, ActionAt, Address, Call, Injected, ProtocolKind, StepRecord, TapPlan, TapTrace,
};
use crate::filesystem::leftovers::{LaunchId, parse_durable_temp_name};
use crate::filesystem::{
    DirectoryScanPolicy, fixture, metadata as fs_metadata, tree as fs_tree, write as fs_write,
};
use crate::search::content_search::replace::protocol::env_model::{
    Disk, Target, apply_outcome_admitted, execute_apply, execute_shrink, execute_undo,
};
use crate::search::content_search::replace::protocol::{
    CurrentContent, EntryRetirement, FileAction, FileEnd, FileOutcome, JournalRearm,
    ReplaceFileProtocol, ReplaceUndoProtocol, RunJournalState, ShrinkAction, ShrinkBodyDisposition,
    UndoAction, UndoEnd, UndoOutcome, shrink_step,
};
use crate::search::content_search::{
    ApplyReplacementsOutcome, ReplaceApplyError, ReplaceRunRequest, ReplaceUndoBackup,
    apply_replacements_with, undo_replacements,
};
use crate::search::search_backup::{self, SearchBackupError};
use lushtext_model::values::LineNumber;
use lushtext_model::workspace::content_search::{Replacement, SearchMatchId};

/// Number of workspace target files managed by the Replace All conformance sandbox.
pub const REPLACE_FILES: usize = 3;

const AMPLE_FREE_BYTES: u64 = 1 << 40;
const TOKEN_A: &str = "needle";
const TOKEN_B: &str = "thread";

/// Protocol selector for cleanup fault addressing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CleanupTarget {
    ReplaceFile,
    ReplaceUndo,
    Shrink,
}

impl CleanupTarget {
    const fn kind(self) -> ProtocolKind {
        match self {
            Self::ReplaceFile => ProtocolKind::ReplaceFile,
            Self::ReplaceUndo => ProtocolKind::ReplaceUndo,
            Self::Shrink => ProtocolKind::Shrink,
        }
    }
}

/// Fault injected during one Replace All service operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplaceFault {
    None,
    /// Fail the `call`-th backend call inside the operation (covers nested `Write` calls too).
    ScopeWide(usize),
    /// Fail `Call::SyncDir` inside a nested `Write` `SyncDir` step (exercises `BodyUnconfirmed` / `RenamedUnconfirmed`).
    WriteSyncDir,
    /// Fail `Call::Rename` inside a nested `Write` step.
    WriteRename,
    /// Fail `Call::RemoveFile` inside `RemoveEntry` of the targeted protocol.
    RemoveEntryFile(CleanupTarget),
    /// Fail `Call::RemoveFile` inside `RemoveBody` of the targeted protocol.
    RemoveBodyFile(CleanupTarget),
}

/// Kind of external modification applied between or during operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExternalEditKind {
    /// Rewrite the file with replacement-ready content (`needle` lines) outside Replace All.
    RewriteWithToken,
    /// Rewrite the file with non-matching content (`diverged`) outside Replace All.
    RewriteDiverged,
    /// Delete the target file externally.
    DeleteFile,
}

/// One step in a Replace All conformance script.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplaceOp {
    Apply {
        file_mask: u8,
        cancel_after_nth_write: Option<usize>,
        modify_before_pass_b: bool,
        unchanged_slot: Option<usize>,
        fault: ReplaceFault,
    },
    ExternalEdit {
        file_idx: usize,
        kind: ExternalEditKind,
    },
    Undo {
        reload_from_disk: bool,
        fault: ReplaceFault,
    },
    Shrink {
        keep_mask: u8,
        fault: ReplaceFault,
    },
    ReloadAndCheck,
    DeleteJournal {
        fault: ReplaceFault,
    },
    SimulateCrash {
        prior_launch: bool,
    },
}

/// Enabled-indexed operation for generated Replace All conformance scripts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReplaceIndexedOp {
    pub op_index: usize,
    pub file_mask: u8,
    pub file_slot: usize,
    pub cancel_after_nth_write: Option<usize>,
    pub modify_before_pass_b: bool,
    pub unchanged_slot: Option<usize>,
    pub keep_mask: u8,
    pub edit_kind: ExternalEditKind,
    pub reload_from_disk: bool,
    pub prior_launch: bool,
    pub fault: ReplaceFault,
}

/// Coverage counters across one or more Replace All conformance scripts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReplaceReachCounts {
    pub total_ops: usize,
    pub apply_runs: usize,
    pub apply_replaced: usize,
    pub apply_cancelled: usize,
    pub apply_unchanged: usize,
    pub apply_body_unconfirmed: usize,
    pub apply_renamed_unconfirmed: usize,
    pub changed_during_replace: usize,
    pub undo_runs: usize,
    pub undo_restored: usize,
    pub undo_diverged: usize,
    pub undo_failed: usize,
    pub undo_rearmed: usize,
    pub shrink_runs: usize,
    pub shrink_kept_body: usize,
    pub reload_checks: usize,
    pub delete_runs: usize,
    pub crashes: usize,
    pub faults_injected: usize,
    pub leftovers_observed: usize,
}

impl ReplaceReachCounts {
    /// Accumulate counters from another run.
    pub fn add_assign(&mut self, other: &Self) {
        self.total_ops += other.total_ops;
        self.apply_runs += other.apply_runs;
        self.apply_replaced += other.apply_replaced;
        self.apply_cancelled += other.apply_cancelled;
        self.apply_unchanged += other.apply_unchanged;
        self.apply_body_unconfirmed += other.apply_body_unconfirmed;
        self.apply_renamed_unconfirmed += other.apply_renamed_unconfirmed;
        self.changed_during_replace += other.changed_during_replace;
        self.undo_runs += other.undo_runs;
        self.undo_restored += other.undo_restored;
        self.undo_diverged += other.undo_diverged;
        self.undo_failed += other.undo_failed;
        self.undo_rearmed += other.undo_rearmed;
        self.shrink_runs += other.shrink_runs;
        self.shrink_kept_body += other.shrink_kept_body;
        self.reload_checks += other.reload_checks;
        self.delete_runs += other.delete_runs;
        self.crashes += other.crashes;
        self.faults_injected += other.faults_injected;
        self.leftovers_observed += other.leftovers_observed;
    }
}

/// Typed divergence returned when the real Replace All shells disagree with the
/// proven protocol cores, `env_model`, or disk/journal invariants.
#[derive(Debug, thiserror::Error)]
pub enum ReplaceConformanceError {
    #[error("step {step_idx} ({op}): {detail}")]
    Divergence {
        step_idx: usize,
        op: &'static str,
        detail: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum TrackedBytes {
    Present(Vec<u8>),
    Absent,
}

impl TrackedBytes {
    fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Self::Present(bytes) => Some(bytes),
            Self::Absent => None,
        }
    }
}

/// Stateful sandbox + abstract model for driving Replace All conformance ops.
struct ReplaceEnv {
    targets_dir: PathBuf,
    data_dir: PathBuf,
    files: [PathBuf; REPLACE_FILES],
    disk: Disk<REPLACE_FILES>,
    /// Bytes currently on disk (or expected on disk when non-replaced/diverged).
    current_bytes: [TrackedBytes; REPLACE_FILES],
    /// Pre-replace original bytes for files that still have an active journal pair.
    journal_original: [Option<Vec<u8>>; REPLACE_FILES],
    /// Expected replaced bytes for files replaced by the active journal.
    journal_replaced: [Option<Vec<u8>>; REPLACE_FILES],
    /// In-memory undo owner currently held by the UI/caller.
    in_memory_backup: Option<ReplaceUndoBackup>,
    /// Whether any journal directory currently exists on disk (active or stale/marked).
    journal_dir_present: bool,
    /// Whether the journal is currently flagged as written by a prior launch.
    prior_launch_journal: bool,
    seq: u64,
    counts: ReplaceReachCounts,
}

impl ReplaceEnv {
    fn new(root: &Path) -> Self {
        let targets_dir = root.join("targets");
        let data_dir = root.join("data");
        fixture::create_dir_all(&targets_dir);
        fixture::create_dir_all(&data_dir);
        let files = std::array::from_fn(|index| targets_dir.join(format!("f{index}.txt")));
        let mut current_bytes = std::array::from_fn(|_| TrackedBytes::Absent);
        for (index, path) in files.iter().enumerate() {
            let text = format!("line one {TOKEN_A} file{index}\nline two {TOKEN_A}\n");
            fixture::write_text(path, &text);
            current_bytes[index] = TrackedBytes::Present(text.into_bytes());
        }
        Self {
            targets_dir,
            data_dir,
            files,
            disk: Disk::new(false),
            current_bytes,
            journal_original: std::array::from_fn(|_| None),
            journal_replaced: std::array::from_fn(|_| None),
            in_memory_backup: None,
            journal_dir_present: false,
            prior_launch_journal: false,
            seq: 0,
            counts: ReplaceReachCounts::default(),
        }
    }

    fn err(
        step_idx: usize,
        op: &'static str,
        detail: impl Into<String>,
    ) -> ReplaceConformanceError {
        ReplaceConformanceError::Divergence {
            step_idx,
            op,
            detail: detail.into(),
        }
    }

    fn read_disk_bytes(path: &Path) -> TrackedBytes {
        if fs_metadata::exists(path) {
            TrackedBytes::Present(fixture::read_bytes(path))
        } else {
            TrackedBytes::Absent
        }
    }

    fn file_index_from_path(&self, path: &Path) -> Option<usize> {
        self.files.iter().position(|candidate| candidate == path)
    }

    fn file_index_from_entry_path(&self, path: &Path) -> Option<usize> {
        self.files
            .iter()
            .position(|candidate| search_backup::entry_path(&self.data_dir, candidate) == path)
    }

    fn apply_fault_to_plan(plan: TapPlan, fault: ReplaceFault) -> TapPlan {
        match fault {
            ReplaceFault::None => plan,
            ReplaceFault::ScopeWide(call) => {
                plan.inject(Address::ScopeWide { call }, Injected::FAIL)
            }
            ReplaceFault::WriteSyncDir => plan.inject(
                Address::NextInAction {
                    kind: ProtocolKind::Write,
                    action: "SyncDir",
                    call: Call::SyncDir,
                },
                Injected::FAIL,
            ),
            ReplaceFault::WriteRename => plan.inject(
                Address::NextInAction {
                    kind: ProtocolKind::Write,
                    action: "Rename",
                    call: Call::Rename,
                },
                Injected::FAIL,
            ),
            ReplaceFault::RemoveEntryFile(target) => plan.inject(
                Address::NextInAction {
                    kind: target.kind(),
                    action: "RemoveEntry",
                    call: Call::RemoveFile,
                },
                Injected::FAIL,
            ),
            ReplaceFault::RemoveBodyFile(target) => plan.inject(
                Address::NextInAction {
                    kind: target.kind(),
                    action: "RemoveBody",
                    call: Call::RemoveFile,
                },
                Injected::FAIL,
            ),
        }
    }

    fn build_replacements_for_file(&self, index: usize) -> (Vec<Replacement>, Option<Vec<u8>>) {
        let Some(raw) = self.current_bytes[index].as_bytes() else {
            return (Vec::new(), None);
        };
        let Ok(text) = std::str::from_utf8(raw) else {
            return (Vec::new(), None);
        };
        let (needle, replacement_str) = if text.contains(TOKEN_A) {
            (TOKEN_A, TOKEN_B)
        } else if text.contains(TOKEN_B) {
            (TOKEN_B, TOKEN_A)
        } else {
            return (Vec::new(), None);
        };

        let mut rows = Vec::new();
        let mut expected_out = String::new();
        for (line_idx, segment) in text.split_inclusive('\n').enumerate() {
            let line_no = LineNumber::try_new(u64::try_from(line_idx + 1).unwrap_or(1))
                .unwrap_or(LineNumber::ONE);
            let has_lf = segment.ends_with('\n');
            let line = segment.strip_suffix('\n').unwrap_or(segment);
            if let Some(pos) = line.find(needle) {
                let range = pos..pos + needle.len();
                let mut replaced_line = line.to_string();
                replaced_line.replace_range(range.clone(), replacement_str);
                rows.push(Replacement {
                    match_id: SearchMatchId::from_index(rows.len()),
                    path: self.files[index].clone(),
                    line_number: line_no,
                    original_line: line.into(),
                    replaced_line: replaced_line.clone(),
                    replacement: replacement_str.into(),
                    match_range: range,
                });
                expected_out.push_str(&replaced_line);
            } else {
                expected_out.push_str(line);
            }
            if has_lf {
                expected_out.push('\n');
            }
        }
        (rows, Some(expected_out.into_bytes()))
    }

    fn verify_disk_invariants(
        &self,
        step_idx: usize,
        op: &'static str,
    ) -> Result<(), ReplaceConformanceError> {
        let journal_dir = search_backup::journal_dir(&self.data_dir);
        let manifest_present = fs_metadata::exists(&journal_dir.join("manifest.json"));
        let cleanup_marker_present =
            fs_metadata::exists(&journal_dir.join("cleanup-in-progress.json"));

        for index in 0..REPLACE_FILES {
            let entry_path = search_backup::entry_path(&self.data_dir, &self.files[index]);
            let body_path = search_backup::body_path(&self.data_dir, &self.files[index]);
            let entry_present = fs_metadata::exists(&entry_path);
            let body_present = fs_metadata::exists(&body_path);

            // Invariant 3: no journal entry may exist on disk without its body file.
            if entry_present && !body_present {
                return Err(Self::err(
                    step_idx,
                    op,
                    format!(
                        "invariant 3 violated on disk for {}: entry exists without body",
                        self.files[index].display()
                    ),
                ));
            }

            // Invariant 2: a Replaced target has an armed manifest (without cleanup marker),
            // active entry, and body holding its original bytes.
            if self.disk.files[index].target == Target::Replaced {
                if !manifest_present || cleanup_marker_present || !entry_present || !body_present {
                    return Err(Self::err(
                        step_idx,
                        op,
                        format!(
                            "invariant 2 violated on disk for {}: manifest={manifest_present} cleanup={cleanup_marker_present} entry={entry_present} body={body_present}",
                            self.files[index].display()
                        ),
                    ));
                }
                let body_bytes = fixture::read_bytes(&body_path);
                if Some(body_bytes.as_slice()) != self.journal_original[index].as_deref() {
                    return Err(Self::err(
                        step_idx,
                        op,
                        format!("body bytes mismatch for {}", self.files[index].display()),
                    ));
                }
            }

            // Invariant 1 + content alignment with current tracked bytes.
            let actual = Self::read_disk_bytes(&self.files[index]);
            if actual != self.current_bytes[index] {
                return Err(Self::err(
                    step_idx,
                    op,
                    format!(
                        "target content mismatch for {}: expected {:?}, found {:?}",
                        self.files[index].display(),
                        self.current_bytes[index],
                        actual
                    ),
                ));
            }
        }
        Ok(())
    }

    fn verify_temp_leftovers(
        &mut self,
        step_idx: usize,
        op: &'static str,
    ) -> Result<(), ReplaceConformanceError> {
        for dir in [&self.targets_dir, &self.data_dir] {
            if !fs_metadata::exists(dir) {
                continue;
            }
            let entries = fs_tree::scan_directory(
                dir,
                DirectoryScanPolicy {
                    max_entries: 1024,
                    include_hidden: true,
                },
            )
            .map_err(|e| Self::err(step_idx, op, format!("scan {}: {e}", dir.display())))?;
            for entry in entries {
                if Path::new(&entry.file_name)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("tmp"))
                {
                    if parse_durable_temp_name(&entry.file_name).is_none() {
                        return Err(Self::err(
                            step_idx,
                            op,
                            format!("unsweepable temp leftover {}", entry.file_name),
                        ));
                    }
                    self.counts.leftovers_observed += 1;
                }
            }
        }
        Ok(())
    }

    fn step_apply(
        &mut self,
        step_idx: usize,
        file_mask: u8,
        cancel_after_nth_write: Option<usize>,
        modify_before_pass_b: bool,
        unchanged_slot: Option<usize>,
        fault: ReplaceFault,
    ) -> Result<(), ReplaceConformanceError> {
        let op = "Apply";
        self.counts.apply_runs += 1;
        let _free = fs_metadata::fake_free_space_for_test(AMPLE_FREE_BYTES);

        let mut replacements = Vec::new();
        let mut skip_paths = HashSet::new();
        let mut expected_replaced: [Option<Vec<u8>>; REPLACE_FILES] = std::array::from_fn(|_| None);
        let mut selected_any = false;
        for (index, slot) in expected_replaced.iter_mut().enumerate() {
            if (file_mask & (1 << index)) == 0 {
                continue;
            }
            let (rows, out) = self.build_replacements_for_file(index);
            if !rows.is_empty() {
                selected_any = true;
                replacements.extend(rows);
                if unchanged_slot == Some(index) {
                    skip_paths.insert(self.files[index].clone());
                    self.counts.apply_unchanged += 1;
                } else {
                    *slot = out;
                }
            }
        }
        if !selected_any {
            let (rows, out) = self.build_replacements_for_file(0);
            replacements.extend(rows);
            expected_replaced[0] = out;
        }

        let cancel = Arc::new(AtomicBool::new(false));
        let mut plan = Self::apply_fault_to_plan(TapPlan::record(), fault);

        if let Some(nth) = cancel_after_nth_write {
            let cancel_flag = Arc::clone(&cancel);
            plan = plan.before_action(
                ActionAt::Named {
                    kind: ProtocolKind::ReplaceFile,
                    name: "WriteTarget",
                    nth: nth % REPLACE_FILES,
                },
                move || {
                    cancel_flag.store(true, Ordering::Relaxed);
                },
            );
        }

        type MutatedSlot = Arc<std::sync::Mutex<Option<(usize, Vec<u8>)>>>;
        let mutated_slot: MutatedSlot = Arc::new(std::sync::Mutex::new(None));
        if modify_before_pass_b && cancel_after_nth_write.is_none() {
            let target_slot = (0..REPLACE_FILES)
                .find(|&idx| expected_replaced[idx].is_some())
                .unwrap_or(0);
            let path = self.files[target_slot].clone();
            self.seq += 1;
            let new_bytes = format!("concurrent external write {}\n", self.seq).into_bytes();
            let recorded_bytes = new_bytes.clone();
            let slot_handle = Arc::clone(&mutated_slot);
            plan = plan.before_action(
                ActionAt::Named {
                    kind: ProtocolKind::ReplaceFile,
                    name: "WriteTarget",
                    nth: 0,
                },
                move || {
                    if fs_metadata::exists(&path) {
                        fixture::write_bytes(&path, &new_bytes);
                        *slot_handle.lock().expect("mutated slot lock") =
                            Some((target_slot, recorded_bytes));
                    }
                },
            );
        }

        let had_journal_dir = fs_metadata::exists(&search_backup::journal_dir(&self.data_dir));
        let baseline_bytes = self.current_bytes.clone();

        let guard = tap::install(plan);
        let result = apply_replacements_with(ReplaceRunRequest {
            replacements: &replacements,
            skip_paths: &skip_paths,
            open_canonical_identities: &HashSet::new(),
            ineligible: &[],
            cancel: &cancel,
            progress: None,
            journal_data_dir: &self.data_dir,
        });
        let trace = guard.finish();

        if let Some((slot, bytes)) = mutated_slot.lock().expect("mutated slot lock").take() {
            self.current_bytes[slot] = TrackedBytes::Present(bytes);
            self.counts.changed_during_replace += 1;
        }

        self.record_injected(&trace);
        let mut run_disk = Disk::<REPLACE_FILES>::new(had_journal_dir);
        let mut run_journal = RunJournalState::Unprepared;
        let mut file_ends: [Option<FileEnd>; REPLACE_FILES] = std::array::from_fn(|_| None);
        let mut rollback_ends: [Option<UndoEnd>; REPLACE_FILES] = std::array::from_fn(|_| None);

        self.replay_apply_trace(
            step_idx,
            &trace,
            &mut run_disk,
            &mut run_journal,
            &mut file_ends,
            &mut rollback_ends,
        )?;

        self.reconcile_post_apply_state(
            step_idx,
            op,
            &result,
            &mut run_disk,
            &baseline_bytes,
            &expected_replaced,
        )?;
        self.verify_disk_invariants(step_idx, op)?;
        self.verify_temp_leftovers(step_idx, op)
    }

    fn replay_apply_trace(
        &mut self,
        step_idx: usize,
        trace: &TapTrace,
        run_disk: &mut Disk<REPLACE_FILES>,
        run_journal: &mut RunJournalState,
        file_ends: &mut [Option<FileEnd>; REPLACE_FILES],
        rollback_ends: &mut [Option<UndoEnd>; REPLACE_FILES],
    ) -> Result<(), ReplaceConformanceError> {
        let op = "Apply";
        let mut steps_by_run: BTreeMap<usize, Vec<&StepRecord>> = BTreeMap::new();
        for step in &trace.steps {
            if matches!(
                step.kind,
                ProtocolKind::ReplaceFile | ProtocolKind::ReplaceUndo
            ) {
                steps_by_run.entry(step.run).or_default().push(step);
            }
        }

        let mut rollback_rearm_needed = false;
        for (run_id, steps) in steps_by_run {
            let kind = trace.runs[run_id].kind;
            match kind {
                ProtocolKind::ReplaceFile => {
                    let file_idx = self.identify_file_from_steps(step_idx, op, &steps)?;
                    let (mut proto, mut expected) = ReplaceFileProtocol::start(*run_journal);
                    for step in steps {
                        let action = step.action::<FileAction>().ok_or_else(|| {
                            Self::err(step_idx, op, "missing FileAction in StepRecord")
                        })?;
                        if action != expected {
                            return Err(Self::err(
                                step_idx,
                                op,
                                format!(
                                    "FileAction mismatch: expected {expected:?}, got {action:?}"
                                ),
                            ));
                        }
                        let outcome = step.outcome::<FileOutcome>().ok_or_else(|| {
                            Self::err(step_idx, op, "missing FileOutcome in StepRecord")
                        })?;
                        if !apply_outcome_admitted(action, outcome) {
                            return Err(Self::err(
                                step_idx,
                                op,
                                format!("inadmissible FileOutcome {outcome:?} for {action:?}"),
                            ));
                        }
                        if outcome == FileOutcome::BodyUnconfirmed {
                            self.counts.apply_body_unconfirmed += 1;
                        }
                        if outcome == FileOutcome::RenamedUnconfirmed {
                            self.counts.apply_renamed_unconfirmed += 1;
                        }
                        Self::check_cleanup_calls_aligned(
                            step_idx,
                            op,
                            step,
                            outcome == FileOutcome::Done,
                        )?;
                        let body_survives = outcome == FileOutcome::BodyUnconfirmed
                            && fs_metadata::exists(&search_backup::body_path(
                                &self.data_dir,
                                &self.files[file_idx],
                            ));
                        execute_apply(run_disk, file_idx, action, outcome, body_survives);
                        expected = proto.step(outcome);
                    }
                    let FileAction::Finish(end) = expected else {
                        return Err(Self::err(
                            step_idx,
                            op,
                            format!("ReplaceFileProtocol did not reach Finish: {expected:?}"),
                        ));
                    };
                    if matches!(end, FileEnd::Replaced { .. }) {
                        self.counts.apply_replaced += 1;
                    } else if matches!(end, FileEnd::Cancelled) {
                        self.counts.apply_cancelled += 1;
                    }
                    file_ends[file_idx] = Some(end);
                    *run_journal = proto.journal();
                    if run_journal.is_armed() != run_disk.armed {
                        return Err(Self::err(
                            step_idx,
                            op,
                            format!(
                                "journal armed mismatch: proto={} disk={}",
                                run_journal.is_armed(),
                                run_disk.armed
                            ),
                        ));
                    }
                }
                ProtocolKind::ReplaceUndo => {
                    let file_idx = self.identify_file_from_steps(step_idx, op, &steps)?;
                    let end = Self::replay_undo_run(
                        step_idx,
                        op,
                        file_idx,
                        &steps,
                        &mut run_disk.files[file_idx],
                        &mut rollback_rearm_needed,
                        EntryRetirement::Retire,
                    )?;
                    rollback_ends[file_idx] = Some(end);
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn reconcile_post_apply_state(
        &mut self,
        step_idx: usize,
        op: &'static str,
        result: &Result<ApplyReplacementsOutcome, ReplaceApplyError>,
        run_disk: &mut Disk<REPLACE_FILES>,
        baseline_bytes: &[TrackedBytes; REPLACE_FILES],
        expected_replaced: &[Option<Vec<u8>>; REPLACE_FILES],
    ) -> Result<(), ReplaceConformanceError> {
        let journal_dir = search_backup::journal_dir(&self.data_dir);
        let manifest_present = fs_metadata::exists(&journal_dir.join("manifest.json"));
        let cleanup_marker_present =
            fs_metadata::exists(&journal_dir.join("cleanup-in-progress.json"));
        let untouched_run_disk = run_disk
            .files
            .iter()
            .all(|f| !f.entry && !f.body && f.target == Target::Original);
        if untouched_run_disk
            && run_disk.previous_journal
            && manifest_present
            && !cleanup_marker_present
        {
            // This Apply did not disarm/delete the prior journal on disk (e.g. a
            // fault aborted AcquireTarget, PrepareJournal, or empty-run cleanup),
            // so the prior journal and its original/replaced hashes stay intact.
            if result.is_ok() {
                // On an Ok empty-backup run, the UI handle is retired even if
                // disk cleanup failed (reload_from_disk/Crash recovers from disk).
                self.in_memory_backup = None;
            }
            return Ok(());
        }

        let mut next_orig: [Option<Vec<u8>>; REPLACE_FILES] = std::array::from_fn(|_| None);
        let mut next_repl: [Option<Vec<u8>>; REPLACE_FILES] = std::array::from_fn(|_| None);

        for index in 0..REPLACE_FILES {
            if run_disk.files[index].target == Target::Replaced {
                let Some(orig) = baseline_bytes[index].as_bytes() else {
                    return Err(Self::err(step_idx, op, "replaced an absent file"));
                };
                let Some(repl) = expected_replaced[index].as_ref() else {
                    return Err(Self::err(step_idx, op, "replaced without expected output"));
                };
                self.current_bytes[index] = TrackedBytes::Present(repl.clone());
                next_orig[index] = Some(orig.to_vec());
                next_repl[index] = Some(repl.clone());
            } else if run_disk.files[index].entry {
                // An unretired entry survived rollback (e.g. RemoveEntry failed after
                // ChangedDuringReplace or Cancelled): preserve its baseline/replaced
                // hashes so a subsequent load_recovering + Undo tracks divergence accurately.
                if let Some(orig) = baseline_bytes[index].as_bytes() {
                    next_orig[index] = Some(orig.to_vec());
                }
                if let Some(repl) = expected_replaced[index].as_ref() {
                    next_repl[index] = Some(repl.clone());
                }
            }
        }

        match result {
            Ok(outcome) => {
                if outcome.cancelled {
                    self.counts.apply_cancelled += 1;
                }
                for index in 0..REPLACE_FILES {
                    let expected_in_backup = run_disk.files[index].target == Target::Replaced;
                    if outcome.undo_backup.contains_key(&self.files[index]) != expected_in_backup {
                        return Err(Self::err(
                            step_idx,
                            op,
                            format!(
                                "undo_backup membership mismatch for {}: expected {expected_in_backup}",
                                self.files[index].display()
                            ),
                        ));
                    }
                }
                if outcome.undo_backup.is_empty() {
                    run_disk.armed = false;
                    self.in_memory_backup = None;
                } else {
                    self.in_memory_backup = Some(outcome.undo_backup.clone());
                }
            }
            Err(ReplaceApplyError::Cancelled) => {
                self.counts.apply_cancelled += 1;
                for file in &run_disk.files {
                    if file.target == Target::Replaced {
                        return Err(Self::err(
                            step_idx,
                            op,
                            "Cancelled returned while a target remained Replaced",
                        ));
                    }
                }
                run_disk.armed = false;
                self.in_memory_backup = None;
            }
            Err(ReplaceApplyError::CancelledCleanupFailed { .. }) => {
                self.counts.apply_cancelled += 1;
                run_disk.armed = false;
                self.in_memory_backup = None;
            }
            Err(ReplaceApplyError::AllFilesFailed { .. }) => {
                run_disk.armed = false;
                self.in_memory_backup = None;
            }
            Err(other) => {
                return Err(Self::err(
                    step_idx,
                    op,
                    format!("unexpected Apply error: {other}"),
                ));
            }
        }

        self.disk = *run_disk;
        self.journal_original = next_orig;
        self.journal_replaced = next_repl;
        self.journal_dir_present = fs_metadata::exists(&search_backup::journal_dir(&self.data_dir));
        self.prior_launch_journal = false;
        Ok(())
    }

    fn step_external_edit(
        &mut self,
        step_idx: usize,
        file_idx: usize,
        kind: ExternalEditKind,
    ) -> Result<(), ReplaceConformanceError> {
        let op = "ExternalEdit";
        let idx = file_idx % REPLACE_FILES;
        let path = &self.files[idx];
        match kind {
            ExternalEditKind::RewriteWithToken => {
                self.seq += 1;
                let text = format!("ext line {TOKEN_A} seq {}\n", self.seq);
                fixture::write_text(path, &text);
                self.current_bytes[idx] = TrackedBytes::Present(text.into_bytes());
            }
            ExternalEditKind::RewriteDiverged => {
                self.seq += 1;
                let text = if self.seq.is_multiple_of(2)
                    && let Some(repl) = &self.journal_replaced[idx]
                {
                    "x".repeat(repl.len())
                } else {
                    format!("diverged content seq {}\n", self.seq)
                };
                fixture::write_text(path, &text);
                self.current_bytes[idx] = TrackedBytes::Present(text.into_bytes());
            }
            ExternalEditKind::DeleteFile => {
                fixture::remove_file(path);
                self.current_bytes[idx] = TrackedBytes::Absent;
            }
        }
        if self.disk.files[idx].target == Target::Replaced
            && self.current_bytes[idx].as_bytes() != self.journal_replaced[idx].as_deref()
        {
            self.disk.files[idx].target = Target::Diverged;
        }
        self.verify_disk_invariants(step_idx, op)
    }

    fn step_undo(
        &mut self,
        step_idx: usize,
        reload_from_disk: bool,
        fault: ReplaceFault,
    ) -> Result<(), ReplaceConformanceError> {
        let op = "Undo";
        let backup = if reload_from_disk || self.in_memory_backup.is_none() {
            match search_backup::load_recovering(&self.data_dir).active_backup {
                Some(loaded) => loaded,
                None => return Ok(()),
            }
        } else {
            self.in_memory_backup.clone().unwrap_or_default()
        };
        if backup.is_empty() {
            return Ok(());
        }

        self.counts.undo_runs += 1;
        let _free = fs_metadata::fake_free_space_for_test(AMPLE_FREE_BYTES);
        let plan = Self::apply_fault_to_plan(TapPlan::record(), fault);
        let guard = tap::install(plan);
        let outcome = undo_replacements(&backup);
        let trace = guard.finish();
        self.record_injected(&trace);

        let current_launch = LaunchId::current();
        let mut rearm_needed = backup.values().any(|entry| entry.launch != current_launch);
        if rearm_needed {
            self.counts.undo_rearmed += 1;
        }

        let mut steps_by_run: BTreeMap<usize, Vec<&StepRecord>> = BTreeMap::new();
        for step in &trace.steps {
            if step.kind == ProtocolKind::ReplaceUndo {
                steps_by_run.entry(step.run).or_default().push(step);
            }
        }

        let mut expected_restored = 0usize;
        let mut expected_skipped = 0usize;
        let mut expected_failed = 0usize;
        let mut expected_remaining = HashSet::new();

        for (_run_id, steps) in steps_by_run {
            let file_idx = self.identify_file_from_steps(step_idx, op, &steps)?;
            let mut file_model = self.disk.files[file_idx];
            // Align `file_model.target` with concrete reality if a prior step left it
            // Original while a recovered orphan entry still existed.
            if self.current_bytes[file_idx].as_bytes() == self.journal_original[file_idx].as_deref()
                && self.journal_original[file_idx].is_some()
            {
                file_model.target = Target::Original;
            } else if self.current_bytes[file_idx].as_bytes()
                == self.journal_replaced[file_idx].as_deref()
                && self.journal_replaced[file_idx].is_some()
            {
                file_model.target = Target::Replaced;
            } else if self.journal_original[file_idx].is_some()
                || self.journal_replaced[file_idx].is_some()
            {
                file_model.target = Target::Diverged;
            }

            let end = Self::replay_undo_run(
                step_idx,
                op,
                file_idx,
                &steps,
                &mut file_model,
                &mut rearm_needed,
                EntryRetirement::Retire,
            )?;

            match end {
                UndoEnd::Restored { .. } => {
                    expected_restored += 1;
                    self.counts.undo_restored += 1;
                    if let Some(orig) = &self.journal_original[file_idx] {
                        self.current_bytes[file_idx] = TrackedBytes::Present(orig.clone());
                    }
                }
                UndoEnd::Diverged => {
                    expected_skipped += 1;
                    self.counts.undo_diverged += 1;
                    expected_remaining.insert(self.files[file_idx].clone());
                }
                UndoEnd::Failed => {
                    expected_failed += 1;
                    self.counts.undo_failed += 1;
                    expected_remaining.insert(self.files[file_idx].clone());
                }
            }
            self.disk.files[file_idx] = file_model;
        }

        if outcome.restored_count != expected_restored
            || outcome.skipped_count != expected_skipped
            || outcome.failed_count != expected_failed
        {
            return Err(Self::err(
                step_idx,
                op,
                format!(
                    "UndoReplaceOutcome mismatch: got ({}, {}, {}), replayed ({expected_restored}, {expected_skipped}, {expected_failed})",
                    outcome.restored_count, outcome.skipped_count, outcome.failed_count
                ),
            ));
        }
        let actual_remaining: HashSet<PathBuf> = outcome.remaining_backup.keys().cloned().collect();
        if actual_remaining != expected_remaining {
            return Err(Self::err(
                step_idx,
                op,
                format!(
                    "remaining_backup keys mismatch: got {actual_remaining:?}, expected {expected_remaining:?}"
                ),
            ));
        }

        if !rearm_needed {
            self.prior_launch_journal = false;
        }
        self.in_memory_backup =
            (!outcome.remaining_backup.is_empty()).then_some(outcome.remaining_backup);
        self.verify_disk_invariants(step_idx, op)?;
        self.verify_temp_leftovers(step_idx, op)
    }

    fn replay_undo_run(
        step_idx: usize,
        op: &'static str,
        file_idx: usize,
        steps: &[&StepRecord],
        file_model: &mut crate::search::content_search::replace::protocol::env_model::FileDisk,
        rearm_needed: &mut bool,
        retire: EntryRetirement,
    ) -> Result<UndoEnd, ReplaceConformanceError> {
        let rearm = if *rearm_needed {
            JournalRearm::Needed
        } else {
            JournalRearm::NotNeeded
        };
        let (mut proto, mut expected) = ReplaceUndoProtocol::start(rearm, retire);
        for step in steps {
            let action = step
                .action::<UndoAction>()
                .ok_or_else(|| Self::err(step_idx, op, "missing UndoAction in StepRecord"))?;
            if action != expected {
                return Err(Self::err(
                    step_idx,
                    op,
                    format!("UndoAction mismatch: expected {expected:?}, got {action:?}"),
                ));
            }
            let outcome = step
                .outcome::<UndoOutcome>()
                .ok_or_else(|| Self::err(step_idx, op, "missing UndoOutcome in StepRecord"))?;
            let any_failed = step.calls.iter().any(|c| c.failed.is_some());
            let succeeded = match action {
                UndoAction::HashCurrent => match outcome {
                    UndoOutcome::Current(CurrentContent::Original) => {
                        if file_model.target != Target::Original {
                            return Err(Self::err(
                                step_idx,
                                op,
                                format!(
                                    "HashCurrent saw Original when model was {:?}",
                                    file_model.target
                                ),
                            ));
                        }
                        true
                    }
                    UndoOutcome::Current(CurrentContent::Replaced) => {
                        if file_model.target != Target::Replaced {
                            return Err(Self::err(
                                step_idx,
                                op,
                                format!(
                                    "HashCurrent saw Replaced when model was {:?}",
                                    file_model.target
                                ),
                            ));
                        }
                        true
                    }
                    UndoOutcome::Current(CurrentContent::Diverged) => {
                        if file_model.target != Target::Diverged && !any_failed {
                            return Err(Self::err(
                                step_idx,
                                op,
                                format!(
                                    "HashCurrent saw Diverged without fault when model was {:?}",
                                    file_model.target
                                ),
                            ));
                        }
                        file_model.target == Target::Diverged
                    }
                    _ => {
                        return Err(Self::err(
                            step_idx,
                            op,
                            format!("unexpected HashCurrent outcome {outcome:?}"),
                        ));
                    }
                },
                UndoAction::WriteRestore => {
                    // Invariant 4: Undo writes ONLY when target holds replaced bytes.
                    if file_model.target != Target::Replaced {
                        return Err(Self::err(
                            step_idx,
                            op,
                            format!(
                                "invariant 4 violated: WriteRestore called when target is {:?}",
                                file_model.target
                            ),
                        ));
                    }
                    outcome == UndoOutcome::Done
                }
                UndoAction::RemoveEntry | UndoAction::RemoveBody => {
                    Self::check_cleanup_calls_aligned(
                        step_idx,
                        op,
                        step,
                        outcome == UndoOutcome::Done,
                    )?;
                    outcome == UndoOutcome::Done
                }
                _ => outcome == UndoOutcome::Done,
            };
            let model_outcome = execute_undo(file_model, action, succeeded);
            if model_outcome != outcome {
                return Err(Self::err(
                    step_idx,
                    op,
                    format!(
                        "UndoOutcome mismatch on {action:?}: real={outcome:?}, model={model_outcome:?}"
                    ),
                ));
            }
            expected = proto.step(outcome);
        }
        let UndoAction::Finish(end) = expected else {
            return Err(Self::err(
                step_idx,
                op,
                format!("ReplaceUndoProtocol did not reach Finish: {expected:?}"),
            ));
        };
        if matches!(end, UndoEnd::Restored { .. }) && file_model.target != Target::Original {
            return Err(Self::err(
                step_idx,
                op,
                format!(
                    "Restored but model target for file {file_idx} is {:?}",
                    file_model.target
                ),
            ));
        }
        *rearm_needed = proto.rearm_needed();
        Ok(end)
    }

    fn step_shrink(
        &mut self,
        step_idx: usize,
        keep_mask: u8,
        fault: ReplaceFault,
    ) -> Result<(), ReplaceConformanceError> {
        let op = "Shrink";
        let Some(current) = self.in_memory_backup.clone() else {
            return Ok(());
        };
        if current.is_empty() {
            return Ok(());
        }

        let mut subset = ReplaceUndoBackup::new();
        for (index, path) in self.files.iter().enumerate() {
            if (keep_mask & (1 << index)) != 0
                && let Some(entry) = current.get(path)
            {
                subset.insert(path.clone(), entry.clone());
            }
        }
        // Only shrink to a strict subset of what exists; if keep_mask kept all, drop the first entry.
        if subset.len() == current.len()
            && let Some(first_key) = subset.keys().next().cloned()
        {
            subset.remove(&first_key);
        }

        self.counts.shrink_runs += 1;
        let plan = Self::apply_fault_to_plan(TapPlan::record(), fault);
        let guard = tap::install(plan);
        let res = search_backup::shrink_journal_to(&self.data_dir, &subset);
        let trace = guard.finish();
        self.record_injected(&trace);

        if subset.is_empty() {
            let cleanup_marker_present = fs_metadata::exists(
                &search_backup::journal_dir(&self.data_dir).join("cleanup-in-progress.json"),
            );
            if res.is_ok() || cleanup_marker_present {
                for index in 0..REPLACE_FILES {
                    if res.is_ok() {
                        self.disk.files[index].entry = false;
                        self.disk.files[index].body = false;
                    }
                    if self.disk.files[index].target == Target::Replaced {
                        self.disk.files[index].target = Target::Original;
                        self.journal_original[index] = None;
                        self.journal_replaced[index] = None;
                    }
                }
                self.disk.armed = false;
                self.in_memory_backup = None;
                self.journal_dir_present =
                    fs_metadata::exists(&search_backup::journal_dir(&self.data_dir));
            }
            self.verify_disk_invariants(step_idx, op)?;
            return self.verify_temp_leftovers(step_idx, op);
        }

        let mut steps_by_run: BTreeMap<usize, Vec<&StepRecord>> = BTreeMap::new();
        for step in &trace.steps {
            if step.kind == ProtocolKind::Shrink {
                steps_by_run.entry(step.run).or_default().push(step);
            }
        }

        for (_run_id, steps) in steps_by_run {
            let entry_path = steps
                .iter()
                .flat_map(|s| s.calls.iter())
                .find(|c| c.call == Call::RemoveFile)
                .map(|c| c.path.clone())
                .ok_or_else(|| Self::err(step_idx, op, "Shrink run had no RemoveFile call"))?;
            let file_idx = self
                .file_index_from_entry_path(&entry_path)
                .ok_or_else(|| {
                    Self::err(
                        step_idx,
                        op,
                        format!(
                            "unrecognized entry path in Shrink: {}",
                            entry_path.display()
                        ),
                    )
                })?;
            let mut action = ShrinkAction::RemoveEntry;
            let mut entry = true;
            let mut body = true;
            for step in steps {
                let recorded = step
                    .action::<ShrinkAction>()
                    .ok_or_else(|| Self::err(step_idx, op, "missing ShrinkAction"))?;
                if recorded != action {
                    return Err(Self::err(
                        step_idx,
                        op,
                        format!("ShrinkAction mismatch: expected {action:?}, got {recorded:?}"),
                    ));
                }
                let succeeded = step
                    .outcome::<bool>()
                    .ok_or_else(|| Self::err(step_idx, op, "missing Shrink outcome"))?;
                Self::check_cleanup_calls_aligned(step_idx, op, step, succeeded)?;
                execute_shrink(&mut entry, &mut body, recorded, succeeded);
                action = shrink_step(action, succeeded);
            }
            execute_shrink(&mut entry, &mut body, action, true);
            if matches!(action, ShrinkAction::Finish(ShrinkBodyDisposition::Kept)) {
                self.counts.shrink_kept_body += 1;
            }
            self.disk.files[file_idx].entry = entry;
            self.disk.files[file_idx].body = body;
        }

        if let Err(err) = res {
            // `MissingRetainedEntry` can legitimately happen if a previous faulted run left
            // an entry unretried; otherwise unexpected errors are surfaced.
            if !matches!(err, SearchBackupError::MissingRetainedEntry)
                && self.counts.faults_injected == 0
            {
                return Err(Self::err(
                    step_idx,
                    op,
                    format!("unexpected shrink_journal_to error: {err}"),
                ));
            }
        } else {
            self.in_memory_backup = Some(subset);
            // If a target was Replaced in the model but dropped from `subset`, mark its
            // abstract journal expectation cleared cleanly (it's no longer undoable).
            for index in 0..REPLACE_FILES {
                let retained = self
                    .in_memory_backup
                    .as_ref()
                    .is_some_and(|b| b.contains_key(&self.files[index]));
                if !retained
                    && !self.disk.files[index].entry
                    && self.disk.files[index].target == Target::Replaced
                {
                    self.disk.files[index].target = Target::Original;
                    self.journal_original[index] = None;
                    self.journal_replaced[index] = None;
                }
            }
        }

        self.verify_disk_invariants(step_idx, op)?;
        self.verify_temp_leftovers(step_idx, op)
    }

    fn step_reload_and_check(&mut self, step_idx: usize) -> Result<(), ReplaceConformanceError> {
        let op = "ReloadAndCheck";
        self.counts.reload_checks += 1;
        let load = search_backup::load_recovering(&self.data_dir);
        if let Some(backup) = load.active_backup {
            for (path, entry) in &backup {
                let Some(idx) = self.file_index_from_path(path) else {
                    return Err(Self::err(
                        step_idx,
                        op,
                        format!("unexpected path in loaded backup: {}", path.display()),
                    ));
                };
                if !fs_metadata::exists(&entry.entry_file) {
                    return Err(Self::err(
                        step_idx,
                        op,
                        format!(
                            "loaded backup references missing entry {}",
                            entry.entry_file.display()
                        ),
                    ));
                }
                let crate::search::content_search::UndoOriginal::Body(body_path) =
                    &entry.original_source
                else {
                    return Err(Self::err(step_idx, op, "expected Body original_source"));
                };
                if !fs_metadata::exists(body_path) {
                    return Err(Self::err(
                        step_idx,
                        op,
                        format!(
                            "loaded backup references missing body {}",
                            body_path.display()
                        ),
                    ));
                }
                if let Some(orig) = &self.journal_original[idx]
                    && entry.original.len != u64::try_from(orig.len()).unwrap_or(u64::MAX)
                {
                    return Err(Self::err(
                        step_idx,
                        op,
                        format!(
                            "loaded entry original length mismatch for {}",
                            path.display()
                        ),
                    ));
                }
            }
        } else {
            for index in 0..REPLACE_FILES {
                if self.disk.files[index].target == Target::Replaced {
                    return Err(Self::err(
                        step_idx,
                        op,
                        format!(
                            "load_recovering returned inactive journal while {} was Replaced: {:?}",
                            self.files[index].display(),
                            load.diagnostics
                        ),
                    ));
                }
            }
        }
        self.verify_disk_invariants(step_idx, op)
    }

    fn step_delete_journal(
        &mut self,
        step_idx: usize,
        fault: ReplaceFault,
    ) -> Result<(), ReplaceConformanceError> {
        let op = "DeleteJournal";
        self.counts.delete_runs += 1;
        let plan = Self::apply_fault_to_plan(TapPlan::record(), fault);
        let guard = tap::install(plan);
        let res = search_backup::delete(&self.data_dir);
        let trace = guard.finish();
        self.record_injected(&trace);

        let cleanup_marker_present = fs_metadata::exists(
            &search_backup::journal_dir(&self.data_dir).join("cleanup-in-progress.json"),
        );
        if res.is_ok() || cleanup_marker_present {
            for index in 0..REPLACE_FILES {
                if res.is_ok() {
                    self.disk.files[index].entry = false;
                    self.disk.files[index].body = false;
                }
                if self.disk.files[index].target == Target::Replaced {
                    self.disk.files[index].target = Target::Original;
                    self.journal_original[index] = None;
                    self.journal_replaced[index] = None;
                }
            }
            self.disk.armed = false;
            self.in_memory_backup = None;
            self.journal_dir_present =
                fs_metadata::exists(&search_backup::journal_dir(&self.data_dir));
            if res.is_ok() {
                self.prior_launch_journal = false;
            }
        }
        self.verify_disk_invariants(step_idx, op)?;
        self.verify_temp_leftovers(step_idx, op)
    }

    fn step_simulate_crash(
        &mut self,
        step_idx: usize,
        prior_launch: bool,
    ) -> Result<(), ReplaceConformanceError> {
        let op = "SimulateCrash";
        self.counts.crashes += 1;
        self.in_memory_backup = None;
        self.verify_temp_leftovers(step_idx, op)?;

        let manifest_path = search_backup::journal_dir(&self.data_dir).join("manifest.json");
        if prior_launch && fs_metadata::exists(&manifest_path) {
            let raw = fixture::read_text(&manifest_path);
            if let Ok(mut json) = serde_json::from_str::<serde_json::Value>(&raw)
                && let Some(data) = json.get_mut("data").and_then(|v| v.as_object_mut())
            {
                let foreign_pid = std::process::id().wrapping_add(777).max(1);
                data.insert("pid".to_string(), serde_json::json!(foreign_pid));
                data.insert("launch_nonce".to_string(), serde_json::json!(42u32));
                if let Ok(updated) = serde_json::to_vec(&json) {
                    let _ = fs_write::atomic_replace(
                        &manifest_path,
                        crate::filesystem::WriteLabel::JSON,
                        &updated,
                    );
                    self.prior_launch_journal = true;
                }
            }
        }

        let load = search_backup::load_recovering(&self.data_dir);
        self.in_memory_backup = load.active_backup;
        if self.in_memory_backup.is_none() {
            for index in 0..REPLACE_FILES {
                if self.disk.files[index].target == Target::Replaced {
                    return Err(Self::err(
                        step_idx,
                        op,
                        format!(
                            "crash lost active journal while {} was Replaced: {:?}",
                            self.files[index].display(),
                            load.diagnostics
                        ),
                    ));
                }
            }
        }
        self.verify_disk_invariants(step_idx, op)
    }

    fn identify_file_from_steps(
        &self,
        step_idx: usize,
        op: &'static str,
        steps: &[&StepRecord],
    ) -> Result<usize, ReplaceConformanceError> {
        for step in steps {
            for call in &step.calls {
                if let Some(idx) = self.file_index_from_path(&call.path) {
                    return Ok(idx);
                }
            }
        }
        Err(Self::err(
            step_idx,
            op,
            "could not identify target file from protocol run calls",
        ))
    }

    fn check_cleanup_calls_aligned(
        step_idx: usize,
        op: &'static str,
        step: &StepRecord,
        reported_ok: bool,
    ) -> Result<(), ReplaceConformanceError> {
        if !matches!(step.action_name.as_str(), "RemoveEntry" | "RemoveBody") {
            return Ok(());
        }
        let calls_ok = !step.calls.iter().any(|c| {
            c.failed
                .is_some_and(|kind| c.injected || kind != std::io::ErrorKind::NotFound)
        });
        if calls_ok != reported_ok {
            return Err(Self::err(
                step_idx,
                op,
                format!(
                    "{} fed {reported_ok} while backend calls say {calls_ok}",
                    step.action_name
                ),
            ));
        }
        Ok(())
    }

    fn record_injected(&mut self, trace: &TapTrace) {
        let fired_in_steps = trace
            .steps
            .iter()
            .flat_map(|s| s.calls.iter())
            .filter(|c| c.injected)
            .count();
        let fired_loose = trace.loose_calls.iter().filter(|c| c.injected).count();
        self.counts.faults_injected += fired_in_steps + fired_loose;
    }
}

/// Execute `ops` inside caller-owned `root` in lockstep with `ReplaceFileProtocol`,
/// `ReplaceUndoProtocol`, `shrink_step`, and `replace/protocol/env_model.rs`.
///
/// # Errors
///
/// Returns the first conformance or invariant divergence.
pub fn check_replace_script(
    root: &Path,
    ops: &[ReplaceOp],
) -> Result<ReplaceReachCounts, ReplaceConformanceError> {
    let mut env = ReplaceEnv::new(root);
    for (step_idx, &op) in ops.iter().enumerate() {
        env.counts.total_ops += 1;
        run_replace_op(&mut env, step_idx, op)?;
    }
    Ok(env.counts)
}

/// Execute an enabled-indexed Replace All conformance script inside caller-owned `root`.
///
/// # Errors
///
/// Returns the first conformance or invariant divergence.
pub fn check_replace_indexed_script(
    root: &Path,
    ops: &[ReplaceIndexedOp],
) -> Result<ReplaceReachCounts, ReplaceConformanceError> {
    let mut env = ReplaceEnv::new(root);
    for (step_idx, &indexed) in ops.iter().enumerate() {
        env.counts.total_ops += 1;
        let op = pick_enabled_op(&env, indexed);
        run_replace_op(&mut env, step_idx, op)?;
    }
    Ok(env.counts)
}

fn pick_enabled_op(env: &ReplaceEnv, indexed: ReplaceIndexedOp) -> ReplaceOp {
    #[derive(Clone, Copy)]
    enum Kind {
        Apply,
        ExternalEdit,
        Undo,
        Shrink,
        Reload,
        Delete,
        Crash,
    }
    let has_active_backup = env.in_memory_backup.as_ref().is_some_and(|b| !b.is_empty());
    let has_replaced = env.disk.files.iter().any(|f| f.target == Target::Replaced);
    let mut choices = Vec::new();
    let push_n = |vec: &mut Vec<Kind>, kind: Kind, n: usize| {
        for _ in 0..n {
            vec.push(kind);
        }
    };
    if !has_active_backup && !has_replaced {
        push_n(&mut choices, Kind::Apply, 6);
        push_n(&mut choices, Kind::ExternalEdit, 1);
        push_n(&mut choices, Kind::Reload, 1);
        push_n(&mut choices, Kind::Crash, 1);
    } else {
        push_n(&mut choices, Kind::Undo, 4);
        push_n(&mut choices, Kind::Shrink, 3);
        push_n(
            &mut choices,
            Kind::ExternalEdit,
            if has_replaced { 3 } else { 1 },
        );
        push_n(&mut choices, Kind::Crash, 2);
        push_n(&mut choices, Kind::Apply, 2);
        push_n(&mut choices, Kind::Reload, 1);
        push_n(&mut choices, Kind::Delete, 1);
    }
    let kind = choices[indexed.op_index % choices.len()];
    match kind {
        Kind::Apply => ReplaceOp::Apply {
            file_mask: indexed.file_mask,
            cancel_after_nth_write: indexed.cancel_after_nth_write,
            modify_before_pass_b: indexed.modify_before_pass_b,
            unchanged_slot: indexed.unchanged_slot,
            fault: indexed.fault,
        },
        Kind::ExternalEdit => {
            let replaced_slots: Vec<usize> = (0..REPLACE_FILES)
                .filter(|&i| env.disk.files[i].target == Target::Replaced)
                .collect();
            let file_idx = if replaced_slots.is_empty() {
                indexed.file_slot % REPLACE_FILES
            } else {
                replaced_slots[indexed.file_slot % replaced_slots.len()]
            };
            ReplaceOp::ExternalEdit {
                file_idx,
                kind: indexed.edit_kind,
            }
        }
        Kind::Undo => ReplaceOp::Undo {
            reload_from_disk: indexed.reload_from_disk,
            fault: indexed.fault,
        },
        Kind::Shrink => ReplaceOp::Shrink {
            keep_mask: indexed.keep_mask,
            fault: indexed.fault,
        },
        Kind::Reload => ReplaceOp::ReloadAndCheck,
        Kind::Delete => ReplaceOp::DeleteJournal {
            fault: indexed.fault,
        },
        Kind::Crash => ReplaceOp::SimulateCrash {
            prior_launch: indexed.prior_launch,
        },
    }
}

fn run_replace_op(
    env: &mut ReplaceEnv,
    step_idx: usize,
    op: ReplaceOp,
) -> Result<(), ReplaceConformanceError> {
    match op {
        ReplaceOp::Apply {
            file_mask,
            cancel_after_nth_write,
            modify_before_pass_b,
            unchanged_slot,
            fault,
        } => env.step_apply(
            step_idx,
            file_mask,
            cancel_after_nth_write,
            modify_before_pass_b,
            unchanged_slot,
            fault,
        ),
        ReplaceOp::ExternalEdit { file_idx, kind } => {
            env.step_external_edit(step_idx, file_idx, kind)
        }
        ReplaceOp::Undo {
            reload_from_disk,
            fault,
        } => env.step_undo(step_idx, reload_from_disk, fault),
        ReplaceOp::Shrink { keep_mask, fault } => env.step_shrink(step_idx, keep_mask, fault),
        ReplaceOp::ReloadAndCheck => env.step_reload_and_check(step_idx),
        ReplaceOp::DeleteJournal { fault } => env.step_delete_journal(step_idx, fault),
        ReplaceOp::SimulateCrash { prior_launch } => {
            env.step_simulate_crash(step_idx, prior_launch)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn apply_undo_diverged_shrink_and_crash_script_conforms() {
        let root = TempDir::new().expect("tempdir");
        let ops = [
            ReplaceOp::Apply {
                file_mask: 0b111,
                cancel_after_nth_write: None,
                modify_before_pass_b: false,
                unchanged_slot: None,
                fault: ReplaceFault::None,
            },
            ReplaceOp::ExternalEdit {
                file_idx: 1,
                kind: ExternalEditKind::RewriteDiverged,
            },
            ReplaceOp::SimulateCrash { prior_launch: true },
            ReplaceOp::Undo {
                reload_from_disk: true,
                fault: ReplaceFault::None,
            },
            ReplaceOp::Shrink {
                keep_mask: 0,
                fault: ReplaceFault::None,
            },
            ReplaceOp::ReloadAndCheck,
        ];
        let counts = check_replace_script(root.path(), &ops).expect("script conforms");
        assert_eq!(counts.apply_replaced, 3);
        assert_eq!(counts.undo_restored, 2);
        assert_eq!(counts.undo_diverged, 1);
        assert_eq!(counts.undo_rearmed, 1);
    }

    #[test]
    fn apply_cancel_rollback_and_cleanup_faults_conform() {
        let root = TempDir::new().expect("tempdir");
        let ops = [
            ReplaceOp::Apply {
                file_mask: 0b111,
                cancel_after_nth_write: Some(1),
                modify_before_pass_b: false,
                unchanged_slot: None,
                fault: ReplaceFault::RemoveEntryFile(CleanupTarget::ReplaceUndo),
            },
            ReplaceOp::ReloadAndCheck,
            ReplaceOp::Apply {
                file_mask: 0b111,
                cancel_after_nth_write: None,
                modify_before_pass_b: true,
                unchanged_slot: None,
                fault: ReplaceFault::WriteSyncDir,
            },
            ReplaceOp::Shrink {
                keep_mask: 0b010,
                fault: ReplaceFault::RemoveEntryFile(CleanupTarget::Shrink),
            },
            ReplaceOp::DeleteJournal {
                fault: ReplaceFault::None,
            },
        ];
        let counts = check_replace_script(root.path(), &ops).expect("script conforms");
        assert!(counts.apply_cancelled >= 1);
        assert!(counts.changed_during_replace >= 1);
        assert!(counts.faults_injected >= 1);
    }
}
