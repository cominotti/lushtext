// SPDX-License-Identifier: GPL-3.0-or-later

//! Pure, `Arc`-free decision policy for orphaned sidecar classification, bounded
//! advisory matching, and conflict-preserving relink transitions.

#[cfg(kani)]
mod kani_proofs;

use core::time::Duration;

/// Filesystem existence observation for a single path without following
/// unrecoverable I/O errors into an "orphaned" assumption.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PathProbeState {
    /// Confirmed absent on disk (`ErrorKind::NotFound`).
    Missing,
    /// Path still exists (or was reached cleanly).
    Present,
    /// Permission, I/O, non-directory prefix, or unmounted/offline error.
    InaccessibleOrError,
}

/// Pair of probes for a sidecar's recorded display and canonical paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DualPathProbe {
    /// Probe result for the recorded display path.
    pub display: PathProbeState,
    /// Probe result for the recorded canonical path.
    pub canonical: PathProbeState,
}

/// Classification of a persisted sidecar's target reachability.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OrphanClassification {
    /// At least one target path still exists or could not be safely read.
    ActiveOrAccessible,
    /// Both display and canonical paths are confirmed `NotFound`.
    Orphaned,
}

/// Classify whether a persisted sidecar is genuinely orphaned.
///
/// A sidecar is `Orphaned` **only** when both the display path and the
/// canonical path return confirmed missing status (`PathProbeState::Missing`).
#[must_use]
pub const fn classify_orphan_paths(probe: DualPathProbe) -> OrphanClassification {
    match (probe.display, probe.canonical) {
        (PathProbeState::Missing, PathProbeState::Missing) => OrphanClassification::Orphaned,
        _ => OrphanClassification::ActiveOrAccessible,
    }
}

/// Inputs governing whether bounded advisory candidate matching may inspect
/// another workspace file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SuggestionBudgetFacts {
    /// Number of candidate paths examined so far.
    pub scanned_candidates: usize,
    /// Elapsed wall-clock duration since the suggestion search started.
    pub elapsed: Duration,
    /// Maximum number of candidates this search may inspect.
    pub max_candidates: usize,
    /// Maximum elapsed duration allowed for this search.
    pub max_duration: Duration,
}

/// Next step for the bounded advisory candidate scan loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuggestionLoopDisposition {
    /// Budgets allow inspecting the next candidate.
    Continue,
    /// Candidate inspection cap reached.
    StopCandidateCap,
    /// Wall-clock time budget exhausted.
    StopTimeBudget,
}

/// Decide whether bounded advisory matching should continue or stop.
#[must_use]
pub fn suggestion_budget_disposition(facts: SuggestionBudgetFacts) -> SuggestionLoopDisposition {
    if facts.scanned_candidates >= facts.max_candidates {
        SuggestionLoopDisposition::StopCandidateCap
    } else if facts.elapsed >= facts.max_duration {
        SuggestionLoopDisposition::StopTimeBudget
    } else {
        SuggestionLoopDisposition::Continue
    }
}

/// Category of persisted sidecar being relinked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RelinkKind {
    /// Local history snapshot directory and index.
    LocalHistory,
    /// Line bookmarks JSON sidecar.
    Bookmark,
    /// Per-file document note JSON sidecar.
    DocumentNote,
    /// Per-folder note JSON sidecar.
    FolderNote,
}

/// State of any existing sidecar already bound to the user-selected destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TargetSidecarOccupancy {
    /// Destination currently has no sidecar of this kind.
    Absent,
    /// Destination sidecar can be merged cleanly (bookmarks or same lineage).
    ResolvableOrSameLineage,
    /// Destination already holds distinct user-authored note content.
    AmbiguousExistingNote,
}

/// Outcome mandated by conflict-preservation policy for explicit relinking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RelinkConflictDecision {
    /// Safe to write/move sidecar to the selected destination.
    ReplaceOrWriteTarget,
    /// Merge bookmark entries without losing either target or source items.
    MergeRecordsPreserveAll,
    /// Preserve both the existing destination note and the orphaned sidecar.
    KeepTargetRejectOverwrite,
}

/// Pure conflict decision for explicit user-confirmed sidecar relinking.
#[must_use]
pub const fn relink_conflict_decision(
    kind: RelinkKind,
    target: TargetSidecarOccupancy,
) -> RelinkConflictDecision {
    match (kind, target) {
        (
            RelinkKind::DocumentNote | RelinkKind::FolderNote,
            TargetSidecarOccupancy::AmbiguousExistingNote,
        ) => RelinkConflictDecision::KeepTargetRejectOverwrite,
        (
            RelinkKind::Bookmark,
            TargetSidecarOccupancy::ResolvableOrSameLineage
            | TargetSidecarOccupancy::AmbiguousExistingNote,
        ) => RelinkConflictDecision::MergeRecordsPreserveAll,
        (
            RelinkKind::LocalHistory,
            TargetSidecarOccupancy::Absent
            | TargetSidecarOccupancy::ResolvableOrSameLineage
            | TargetSidecarOccupancy::AmbiguousExistingNote,
        )
        | (
            RelinkKind::Bookmark | RelinkKind::DocumentNote | RelinkKind::FolderNote,
            TargetSidecarOccupancy::Absent,
        )
        | (
            RelinkKind::DocumentNote | RelinkKind::FolderNote,
            TargetSidecarOccupancy::ResolvableOrSameLineage,
        ) => RelinkConflictDecision::ReplaceOrWriteTarget,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_orphan_paths_is_orphaned_only_when_both_paths_missing() {
        let states = [
            PathProbeState::Missing,
            PathProbeState::Present,
            PathProbeState::InaccessibleOrError,
        ];
        for display in states {
            for canonical in states {
                let got = classify_orphan_paths(DualPathProbe { display, canonical });
                let expected = if matches!(
                    (display, canonical),
                    (PathProbeState::Missing, PathProbeState::Missing)
                ) {
                    OrphanClassification::Orphaned
                } else {
                    OrphanClassification::ActiveOrAccessible
                };
                assert_eq!(got, expected, "display={display:?} canonical={canonical:?}");
            }
        }
    }

    #[test]
    fn suggestion_budget_stops_at_candidate_and_time_bounds() {
        assert_eq!(
            suggestion_budget_disposition(SuggestionBudgetFacts {
                scanned_candidates: 511,
                elapsed: Duration::from_millis(49),
                max_candidates: 512,
                max_duration: Duration::from_millis(50),
            }),
            SuggestionLoopDisposition::Continue
        );
        assert_eq!(
            suggestion_budget_disposition(SuggestionBudgetFacts {
                scanned_candidates: 512,
                elapsed: Duration::from_millis(10),
                max_candidates: 512,
                max_duration: Duration::from_millis(50),
            }),
            SuggestionLoopDisposition::StopCandidateCap
        );
        assert_eq!(
            suggestion_budget_disposition(SuggestionBudgetFacts {
                scanned_candidates: 5,
                elapsed: Duration::from_millis(50),
                max_candidates: 512,
                max_duration: Duration::from_millis(50),
            }),
            SuggestionLoopDisposition::StopTimeBudget
        );
    }

    #[test]
    fn relink_conflict_preserves_ambiguous_notes_and_merges_bookmarks() {
        assert_eq!(
            relink_conflict_decision(
                RelinkKind::DocumentNote,
                TargetSidecarOccupancy::AmbiguousExistingNote
            ),
            RelinkConflictDecision::KeepTargetRejectOverwrite
        );
        assert_eq!(
            relink_conflict_decision(
                RelinkKind::FolderNote,
                TargetSidecarOccupancy::AmbiguousExistingNote
            ),
            RelinkConflictDecision::KeepTargetRejectOverwrite
        );
        assert_eq!(
            relink_conflict_decision(
                RelinkKind::Bookmark,
                TargetSidecarOccupancy::AmbiguousExistingNote
            ),
            RelinkConflictDecision::MergeRecordsPreserveAll
        );
        assert_eq!(
            relink_conflict_decision(RelinkKind::LocalHistory, TargetSidecarOccupancy::Absent),
            RelinkConflictDecision::ReplaceOrWriteTarget
        );
    }
}
