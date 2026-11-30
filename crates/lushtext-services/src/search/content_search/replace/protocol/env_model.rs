// SPDX-License-Identifier: GPL-3.0-or-later

//! Abstract disk environment for the Replace All protocols, shared by the
//! Kani harnesses (`kani_proofs`) and the shell conformance driver
//! (`instrumentation::conformance::replace_shell`).
//!
//! Compiled only under `cfg(kani)`, `cfg(test)`, and the `test-utils` feature,
//! and never in shipping builds. Every nondeterministic choice (`outcome`,
//! `body_survives_unconfirmed`, `succeeded`) is supplied by the caller: Kani
//! harnesses pass `kani::any()` (guarded by [`apply_outcome_admitted`]), while
//! conformance replay passes the recorded backend outcomes and observed disk
//! state.

use super::{
    CurrentContent, FileAction, FileOutcome, ShrinkAction, ShrinkBodyDisposition, UndoAction,
    UndoOutcome,
};

/// Abstract state of one Replace All target file on disk.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Target {
    /// Holds the bytes present when this run started (or after restore).
    Original,
    /// Holds the bytes written by Replace All.
    Replaced,
    /// Modified externally after Replace All wrote it (or unreadable/past limit).
    Diverged,
}

/// Abstract disk state of one file's target, undo body, and journal entry.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct FileDisk {
    /// State of the target file itself.
    pub(crate) target: Target,
    /// Whether the `.body` file exists on disk.
    pub(crate) body: bool,
    /// Whether the `.json` journal entry exists on disk.
    pub(crate) entry: bool,
}

impl FileDisk {
    /// Fresh untouched target with no journal artifacts.
    #[must_use]
    pub(crate) const fn initial() -> Self {
        Self {
            target: Target::Original,
            body: false,
            entry: false,
        }
    }
}

/// Abstract disk across `FILES` Replace All targets and the shared journal state.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Disk<const FILES: usize> {
    /// Per-file abstract disk state.
    pub(crate) files: [FileDisk; FILES],
    /// Whether the incremental manifest is armed.
    pub(crate) armed: bool,
    /// Whether a previous run's journal is still on disk before preparation.
    pub(crate) previous_journal: bool,
}

impl<const FILES: usize> Disk<FILES> {
    /// Initial disk before an apply run with optional stale previous journal.
    #[must_use]
    pub(crate) const fn new(previous_journal: bool) -> Self {
        Self {
            files: [FileDisk::initial(); FILES],
            armed: false,
            previous_journal,
        }
    }

    /// Assert Replace All invariants 1–3 across all files:
    ///
    /// 1. a target holds its original or replaced bytes (or `Diverged` under Undo);
    /// 2. a replaced target has an armed manifest, an active entry, and its body;
    /// 3. no entry references a missing body.
    pub(crate) fn assert_invariants(&self) {
        for file in &self.files {
            if file.target == Target::Replaced {
                assert!(self.armed && file.entry && file.body);
            }
            if file.entry {
                assert!(file.body);
            }
        }
    }
}

/// Whether `action` can produce `outcome` according to the apply shell contract.
#[must_use]
pub(crate) const fn apply_outcome_admitted(action: FileAction, outcome: FileOutcome) -> bool {
    match action {
        FileAction::AcquireTarget => matches!(
            outcome,
            FileOutcome::Done | FileOutcome::Failed | FileOutcome::Defer
        ),
        FileAction::WriteBody => !matches!(outcome, FileOutcome::RenamedUnconfirmed),
        FileAction::WriteTarget => matches!(
            outcome,
            FileOutcome::Done
                | FileOutcome::Failed
                | FileOutcome::Cancelled
                | FileOutcome::RenamedUnconfirmed
        ),
        _ => matches!(outcome, FileOutcome::Done | FileOutcome::Failed),
    }
}

/// Execute one [`FileAction`] against `disk` for `files[index]` using the
/// caller-supplied `outcome` and `body_survives_unconfirmed`, asserting all
/// pre- and post-step invariants.
pub(crate) fn execute_apply<const FILES: usize>(
    disk: &mut Disk<FILES>,
    index: usize,
    action: FileAction,
    outcome: FileOutcome,
    body_survives_unconfirmed: bool,
) {
    assert!(
        apply_outcome_admitted(action, outcome),
        "outcome {outcome:?} is not admitted for {action:?}"
    );
    // A body is written only once the previous run's journal is gone,
    // so this run never writes into it (D3a).
    if action == FileAction::WriteBody {
        assert!(!disk.previous_journal);
    }
    // The target is rewritten only after body, entry and manifest.
    if action == FileAction::WriteTarget {
        let file = disk.files[index];
        assert!(disk.armed && file.entry && file.body);
    }

    let file = &mut disk.files[index];
    match (action, outcome) {
        (FileAction::PrepareJournal, FileOutcome::Done) => {
            disk.previous_journal = false;
            disk.armed = false;
        }
        (FileAction::WriteBody, FileOutcome::Done) => file.body = true,
        // Renamed, directory sync unconfirmed: the body may or may not survive.
        (FileAction::WriteBody, FileOutcome::BodyUnconfirmed) => {
            file.body = body_survives_unconfirmed;
        }
        (FileAction::WriteEntry, FileOutcome::Done) => {
            assert!(file.body, "an entry is written only after its body");
            file.entry = true;
        }
        (FileAction::ArmJournal, FileOutcome::Done) => disk.armed = true,
        (FileAction::WriteTarget, FileOutcome::Done | FileOutcome::RenamedUnconfirmed) => {
            file.target = Target::Replaced;
        }
        (FileAction::RemoveEntry, FileOutcome::Done) => file.entry = false,
        (FileAction::RemoveBody, FileOutcome::Done) => {
            // 5: cleanup never removes a body its entry may still reference.
            assert!(!file.entry, "a body is removed only after its entry");
            file.body = false;
        }
        _ => {}
    }

    disk.assert_invariants();
}

/// Execute one [`UndoAction`] against `file` using the caller-supplied
/// `succeeded` flag, asserting invariants 3, 4, and 5 and returning the
/// corresponding [`UndoOutcome`].
pub(crate) fn execute_undo(
    file: &mut FileDisk,
    action: UndoAction,
    succeeded: bool,
) -> UndoOutcome {
    let outcome = match action {
        UndoAction::HashCurrent => {
            // A read failure, or a file past the limit, reads as diverged.
            let observed = if succeeded {
                match file.target {
                    Target::Original => CurrentContent::Original,
                    Target::Replaced => CurrentContent::Replaced,
                    Target::Diverged => CurrentContent::Diverged,
                }
            } else {
                CurrentContent::Diverged
            };
            UndoOutcome::Current(observed)
        }
        UndoAction::WriteRestore => {
            // 4: the restore is written only over the replaced bytes (the
            // producer's identity check holds the target to what U1 hashed).
            assert_eq!(file.target, Target::Replaced);
            if succeeded {
                file.target = Target::Original;
                UndoOutcome::Done
            } else {
                UndoOutcome::Failed
            }
        }
        UndoAction::RemoveEntry => {
            if succeeded {
                file.entry = false;
                UndoOutcome::Done
            } else {
                UndoOutcome::Failed
            }
        }
        UndoAction::RemoveBody => {
            assert!(!file.entry, "a body is removed only after its entry");
            if succeeded {
                file.body = false;
                UndoOutcome::Done
            } else {
                UndoOutcome::Failed
            }
        }
        _ => {
            if succeeded {
                UndoOutcome::Done
            } else {
                UndoOutcome::Failed
            }
        }
    };
    // 3 holds through every crash point.
    if file.entry {
        assert!(file.body);
    }
    outcome
}

/// Execute one [`ShrinkAction`] against `(entry, body)`, asserting invariant 5
/// (entry is removed before body, and body stays when entry removal fails).
pub(crate) fn execute_shrink(
    entry: &mut bool,
    body: &mut bool,
    action: ShrinkAction,
    succeeded: bool,
) {
    match action {
        ShrinkAction::RemoveEntry => {
            if succeeded {
                *entry = false;
            }
        }
        ShrinkAction::RemoveBody => {
            assert!(!*entry, "a body is removed only after its entry");
            if succeeded {
                *body = false;
            }
        }
        ShrinkAction::Finish(disposition) => {
            assert_eq!(disposition == ShrinkBodyDisposition::Kept, *entry);
        }
    }
    if *entry {
        assert!(*body);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::content_search::replace::protocol::{
        EntryRetirement, FileEnd, JournalRearm, ReplaceFileProtocol, ReplaceUndoProtocol,
        RunJournalState, UndoEnd, shrink_step,
    };

    #[test]
    fn fault_free_apply_and_undo_keep_invariants() {
        let mut disk = Disk::<2>::new(true);
        let mut journal = RunJournalState::Unprepared;
        for index in 0..2 {
            let (mut protocol, mut action) = ReplaceFileProtocol::start(journal);
            while !matches!(action, FileAction::Finish(_)) {
                execute_apply(&mut disk, index, action, FileOutcome::Done, false);
                action = protocol.step(FileOutcome::Done);
            }
            assert_eq!(
                action,
                FileAction::Finish(FileEnd::Replaced { durable: true })
            );
            journal = protocol.journal();
        }
        assert!(disk.armed);
        assert!(!disk.previous_journal);

        for file in &mut disk.files {
            let (mut protocol, mut action) =
                ReplaceUndoProtocol::start(JournalRearm::NotNeeded, EntryRetirement::Retire);
            while !matches!(action, UndoAction::Finish(_)) {
                let outcome = execute_undo(file, action, true);
                action = protocol.step(outcome);
            }
            assert_eq!(
                action,
                UndoAction::Finish(UndoEnd::Restored { retired: true })
            );
            assert_eq!(file.target, Target::Original);
            assert!(!file.entry && !file.body);
        }
    }

    #[test]
    fn shrink_keeps_body_when_entry_removal_fails() {
        let mut entry = true;
        let mut body = true;
        let mut action = ShrinkAction::RemoveEntry;
        execute_shrink(&mut entry, &mut body, action, false);
        action = shrink_step(action, false);
        execute_shrink(&mut entry, &mut body, action, true);
        assert_eq!(action, ShrinkAction::Finish(ShrinkBodyDisposition::Kept));
        assert!(entry && body);
    }
}
