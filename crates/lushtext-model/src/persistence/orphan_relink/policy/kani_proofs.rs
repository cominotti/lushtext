// SPDX-License-Identifier: GPL-3.0-or-later

use std::time::Duration;

use super::{
    DualPathProbe, OrphanClassification, PathProbeState, RelinkConflictDecision, RelinkKind,
    SuggestionBudgetFacts, SuggestionLoopDisposition, TargetSidecarOccupancy,
    classify_orphan_paths, relink_conflict_decision, suggestion_budget_disposition,
};

fn any_probe_state() -> PathProbeState {
    match kani::any::<u8>() % 3 {
        0 => PathProbeState::Missing,
        1 => PathProbeState::Present,
        _ => PathProbeState::InaccessibleOrError,
    }
}

fn any_relink_kind() -> RelinkKind {
    match kani::any::<u8>() % 4 {
        0 => RelinkKind::LocalHistory,
        1 => RelinkKind::Bookmark,
        2 => RelinkKind::DocumentNote,
        _ => RelinkKind::FolderNote,
    }
}

fn any_target_occupancy() -> TargetSidecarOccupancy {
    match kani::any::<u8>() % 3 {
        0 => TargetSidecarOccupancy::Absent,
        1 => TargetSidecarOccupancy::ResolvableOrSameLineage,
        _ => TargetSidecarOccupancy::AmbiguousExistingNote,
    }
}

#[kani::proof]
fn orphan_relink_only_when_both_paths_missing() {
    let probe = DualPathProbe {
        display: any_probe_state(),
        canonical: any_probe_state(),
    };
    let decision = classify_orphan_paths(probe);
    let both_missing = matches!(
        (probe.display, probe.canonical),
        (PathProbeState::Missing, PathProbeState::Missing)
    );
    assert_eq!(decision == OrphanClassification::Orphaned, both_missing);
    kani::cover!(decision == OrphanClassification::Orphaned);
    kani::cover!(decision == OrphanClassification::ActiveOrAccessible);
}

#[kani::proof]
fn orphan_suggestion_scan_stops_at_candidate_or_time_budget() {
    let scanned_candidates: usize = kani::any();
    let elapsed_millis: u64 = kani::any();
    let max_candidates: usize = kani::any();
    let max_millis: u64 = kani::any();
    let elapsed = Duration::from_millis(elapsed_millis);
    let max_duration = Duration::from_millis(max_millis);
    let decision = suggestion_budget_disposition(SuggestionBudgetFacts {
        scanned_candidates,
        elapsed,
        max_candidates,
        max_duration,
    });
    if scanned_candidates >= max_candidates {
        assert_eq!(decision, SuggestionLoopDisposition::StopCandidateCap);
    } else if elapsed >= max_duration {
        assert_eq!(decision, SuggestionLoopDisposition::StopTimeBudget);
    } else {
        assert_eq!(decision, SuggestionLoopDisposition::Continue);
    }
    kani::cover!(decision == SuggestionLoopDisposition::Continue);
    kani::cover!(decision == SuggestionLoopDisposition::StopCandidateCap);
    kani::cover!(decision == SuggestionLoopDisposition::StopTimeBudget);
}

#[kani::proof]
fn orphan_relink_never_overwrites_ambiguous_note_conflict() {
    let kind = any_relink_kind();
    let target = any_target_occupancy();
    let decision = relink_conflict_decision(kind, target);
    if matches!(kind, RelinkKind::DocumentNote | RelinkKind::FolderNote)
        && target == TargetSidecarOccupancy::AmbiguousExistingNote
    {
        assert_eq!(decision, RelinkConflictDecision::KeepTargetRejectOverwrite);
    }
    kani::cover!(decision == RelinkConflictDecision::ReplaceOrWriteTarget);
    kani::cover!(decision == RelinkConflictDecision::MergeRecordsPreserveAll);
    kani::cover!(decision == RelinkConflictDecision::KeepTargetRejectOverwrite);
}
