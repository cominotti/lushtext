// SPDX-License-Identifier: GPL-3.0-or-later

//! Kani harnesses for the Replace All per-file protocols (shard
//! `core-replace-protocol`, design D11).
//!
//! The real [`ReplaceFileProtocol`], [`ReplaceUndoProtocol`] and
//! [`shrink_step`] drive [`env_model::Disk`]: each target holds its original or
//! its replaced bytes, and each file has an undo body, an entry and the run's
//! manifest. Every action's outcome is chosen by Kani among the outcomes the
//! durable write can produce, and the write-protocol shards' theorems are the
//! assumptions: a write that fails before its rename leaves the previous
//! bytes, and its temp file is gone. A crash can stop the run after any
//! action, so the invariants are asserted after every action:
//!
//! 1. a target holds its original or its replaced bytes;
//! 2. a replaced target has an active entry whose body holds the original;
//! 3. no entry references a missing body;
//! 4. Undo writes only to a target whose current bytes are the replaced ones;
//! 5. cleanup never removes a body before its entry.
//!
//! The application-wide refusal (design D3a) is the model's frame: one run or
//! one Undo mutates the journal at a time, so the harnesses drive one.

use super::env_model::{
    Disk, FileDisk, Target, apply_outcome_admitted, execute_apply, execute_shrink, execute_undo,
};
use super::{
    EntryRetirement, FileAction, FileEnd, FileOutcome, ReplaceFileProtocol, ReplaceUndoProtocol,
    RunJournalState, ShrinkAction, UndoAction, UndoEnd, shrink_step,
};

/// Files in one modelled run.
const FILES: usize = 2;
/// Steps one file can take: the longest path is nine actions plus `Finish`.
const MAX_FILE_STEPS: usize = 12;

fn apply_outcome(action: FileAction) -> FileOutcome {
    let outcome: FileOutcome = match kani::any::<u8>() % 7 {
        0 => FileOutcome::Done,
        1 => FileOutcome::Failed,
        2 => FileOutcome::BodyUnconfirmed,
        3 => FileOutcome::NoChange,
        4 => FileOutcome::Defer,
        5 => FileOutcome::Cancelled,
        _ => FileOutcome::RenamedUnconfirmed,
    };
    // Each action can only produce the outcomes its shell maps to it.
    kani::assume(apply_outcome_admitted(action, outcome));
    outcome
}

/// Every outcome sequence and every crash point of a two-file apply run.
#[kani::proof]
#[kani::unwind(14)]
fn an_apply_run_keeps_every_target_recoverable() {
    let mut disk = Disk::<FILES>::new(kani::any());
    let mut journal = RunJournalState::Unprepared;
    for index in 0..FILES {
        let (mut protocol, mut action) = ReplaceFileProtocol::start(journal);
        let mut finished = None;
        // A failed entry or body removal is the one way cleanup keeps either.
        let mut removal_failed = false;
        for _ in 0..MAX_FILE_STEPS {
            if let FileAction::Finish(end) = action {
                finished = Some(end);
                break;
            }
            let outcome = apply_outcome(action);
            let body_survives_unconfirmed: bool = kani::any();
            execute_apply(&mut disk, index, action, outcome, body_survives_unconfirmed);
            if matches!(action, FileAction::RemoveEntry | FileAction::RemoveBody)
                && outcome != FileOutcome::Done
            {
                removal_failed = true;
            }
            action = protocol.step(outcome);
        }
        let end = finished.expect("every file reaches Finish within its bound");
        let file = disk.files[index];
        match end {
            FileEnd::Replaced { .. } => assert_eq!(file.target, Target::Replaced),
            FileEnd::NotReplaced { cleaned } => {
                assert_eq!(file.target, Target::Original);
                if cleaned {
                    assert!(!file.entry && !file.body);
                }
            }
            FileEnd::Deferred | FileEnd::Unchanged => {
                assert_eq!(file.target, Target::Original);
                assert!(!file.entry && !file.body);
            }
            FileEnd::Cancelled => {
                assert_eq!(file.target, Target::Original);
                // Cleanup keeps nothing unless a removal failed; then the
                // invariants still hold (no entry without its body).
                assert!(removal_failed || (!file.entry && !file.body));
                kani::cover!(
                    removal_failed && file.entry,
                    "a cancelled file whose entry removal failed keeps its entry and body"
                );
            }
        }
        journal = protocol.journal();
        // The protocol's journal facts agree with the disk.
        assert_eq!(journal.is_armed(), disk.armed);
    }
}

/// Undo over every current content, outcome sequence and crash point.
#[kani::proof]
#[kani::unwind(10)]
fn undo_writes_only_to_a_file_holding_the_replaced_bytes() {
    let target = match kani::any::<u8>() % 3 {
        0 => Target::Original,
        1 => Target::Replaced,
        _ => Target::Diverged,
    };
    let mut file = FileDisk {
        target,
        body: true,
        entry: true,
    };
    let retire: EntryRetirement = kani::any();
    let (mut protocol, mut action) = ReplaceUndoProtocol::start(kani::any(), retire);
    let mut end = None;
    for _ in 0..8 {
        if let UndoAction::Finish(finish) = action {
            end = Some(finish);
            break;
        }
        let succeeded: bool = kani::any();
        let outcome = execute_undo(&mut file, action, succeeded);
        action = protocol.step(outcome);
    }
    match end.expect("every entry reaches Finish within its bound") {
        UndoEnd::Restored { retired } => {
            assert_eq!(file.target, Target::Original);
            assert_eq!(retired, !file.entry);
        }
        UndoEnd::Diverged | UndoEnd::Failed => {
            // Nothing was written, and the entry stays retryable.
            assert_eq!(file.target, target);
            assert!(file.entry && file.body);
        }
    }
}

/// A shrink removes a retired entry before its body, and keeps the body when
/// the entry removal fails.
#[kani::proof]
#[kani::unwind(4)]
fn shrink_removes_the_entry_before_the_body() {
    let mut entry = true;
    let mut body = true;
    let mut action = ShrinkAction::RemoveEntry;
    for _ in 0..3 {
        let succeeded: bool = kani::any();
        execute_shrink(&mut entry, &mut body, action, succeeded);
        if matches!(action, ShrinkAction::Finish(_)) {
            break;
        }
        action = shrink_step(action, succeeded);
    }
}
