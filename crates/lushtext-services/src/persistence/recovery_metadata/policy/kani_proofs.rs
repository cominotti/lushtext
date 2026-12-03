// SPDX-License-Identifier: GPL-3.0-or-later

//! Kani proofs for the pure recovery disposition policy (`M-8`).
//!
//! Exhaustively verifies every `(RecoveryProblemKind, PreservationAttempt)`
//! pair and version-mismatch classification. Compiled only under `cfg(kani)`.

use super::{
    PreservationAttempt, RecoveryLoadOutcome, RecoveryProblemKind, ReplacementPermission,
    ShouldQuarantine, classify_version_problem, decide_recovery_action,
};

#[kani::proof]
fn recovery_policy_never_quarantines_or_allows_replacement_for_preserved_classes() {
    let problem: RecoveryProblemKind = kani::any();
    let preservation: PreservationAttempt = kani::any();

    let disposition = decide_recovery_action(problem, preservation);
    match problem {
        RecoveryProblemKind::Unreadable
        | RecoveryProblemKind::UnsupportedFileKind
        | RecoveryProblemKind::FutureVersion
        | RecoveryProblemKind::RepairSkipped => {
            assert_eq!(disposition.quarantine, ShouldQuarantine::No);
            assert_eq!(
                disposition.load_outcome,
                RecoveryLoadOutcome::PreservedDefault
            );
            assert_eq!(disposition.replacement, ReplacementPermission::Forbidden);
            assert!(!disposition.replacement.is_allowed());
        }
        RecoveryProblemKind::Malformed
        | RecoveryProblemKind::UnsupportedFormat
        | RecoveryProblemKind::UnsupportedVersion
        | RecoveryProblemKind::Oversized => {
            assert_eq!(disposition.quarantine, ShouldQuarantine::Yes);
            let quarantined_ok = matches!(
                preservation,
                PreservationAttempt::Quarantined | PreservationAttempt::CopiedToQuarantine
            );
            assert_eq!(disposition.replacement.is_allowed(), quarantined_ok);
            if quarantined_ok {
                assert_eq!(
                    disposition.load_outcome,
                    RecoveryLoadOutcome::QuarantinedDefault
                );
            } else {
                assert_eq!(
                    disposition.load_outcome,
                    RecoveryLoadOutcome::PreservedDefault
                );
            }
        }
        RecoveryProblemKind::Repaired => {
            assert_eq!(disposition.quarantine, ShouldQuarantine::No);
            assert_eq!(disposition.load_outcome, RecoveryLoadOutcome::Partial);
            let safe_repair = matches!(
                preservation,
                PreservationAttempt::NotNeeded
                    | PreservationAttempt::Quarantined
                    | PreservationAttempt::CopiedToQuarantine
            );
            assert_eq!(disposition.replacement.is_allowed(), safe_repair);
        }
    }

    kani::cover!(problem == RecoveryProblemKind::Unreadable);
    kani::cover!(problem == RecoveryProblemKind::UnsupportedFileKind);
    kani::cover!(problem == RecoveryProblemKind::FutureVersion);
    kani::cover!(disposition.load_outcome == RecoveryLoadOutcome::QuarantinedDefault);
    kani::cover!(disposition.load_outcome == RecoveryLoadOutcome::PreservedDefault);
    kani::cover!(disposition.load_outcome == RecoveryLoadOutcome::Partial);
    kani::cover!(disposition.replacement == ReplacementPermission::Allowed);
    kani::cover!(disposition.replacement == ReplacementPermission::Forbidden);
}

#[kani::proof]
fn recovery_version_classification_protects_future_versions() {
    let found_version: u64 = kani::any();
    let supported_max: Option<u64> = kani::any();
    let preservation: PreservationAttempt = kani::any();

    let kind = classify_version_problem(found_version, supported_max);
    let disposition = decide_recovery_action(kind, preservation);

    match supported_max {
        Some(max) if found_version <= max => {
            assert_eq!(kind, RecoveryProblemKind::UnsupportedVersion);
            assert_eq!(disposition.quarantine, ShouldQuarantine::Yes);
        }
        Some(_) | None => {
            assert_eq!(kind, RecoveryProblemKind::FutureVersion);
            assert_eq!(disposition.quarantine, ShouldQuarantine::No);
            assert_eq!(
                disposition.load_outcome,
                RecoveryLoadOutcome::PreservedDefault
            );
            assert_eq!(disposition.replacement, ReplacementPermission::Forbidden);
        }
    }

    kani::cover!(kind == RecoveryProblemKind::FutureVersion);
    kani::cover!(kind == RecoveryProblemKind::UnsupportedVersion);
}
