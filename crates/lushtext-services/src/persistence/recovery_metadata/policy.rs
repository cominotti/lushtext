// SPDX-License-Identifier: GPL-3.0-or-later

//! Pure, `Arc`-free recovery disposition policy (`M-8`).
//!
//! Separates transient environmental read errors (`Unreadable`), non-regular
//! targets (`UnsupportedFileKind`), and newer-format data (`FutureVersion`)
//! from structural corruption (`Malformed`, `UnsupportedFormat`, older
//! `UnsupportedVersion`, `Oversized`). Only structural corruption enters
//! quarantine, and replacement writes are allowed only after the original
//! bytes were moved or durably copied into quarantine.

#[cfg(kani)]
mod kani_proofs;

/// High-level outcome of a recovery metadata load.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub enum RecoveryLoadOutcome {
    /// Metadata was present, valid, and loaded as-is.
    Loaded,
    /// Metadata was absent, so the documented default was used.
    MissingDefault,
    /// Metadata was bad, preserved in quarantine, and defaulted.
    QuarantinedDefault,
    /// Metadata was bad, left in place, and defaulted only with diagnostics.
    PreservedDefault,
    /// Metadata could not be loaded directly but a caller returned partial or repaired state.
    Partial,
}

/// Pure classification of a [`super::RecoveryProblem`] for policy dispatch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub enum RecoveryProblemKind {
    /// The file existed but could not be parsed as valid JSON.
    Malformed,
    /// The JSON parsed but did not match the expected envelope or payload shape.
    UnsupportedFormat,
    /// The JSON envelope used an older unsupported format version.
    UnsupportedVersion,
    /// The JSON envelope was written by a newer LushText (`version > supported`).
    FutureVersion,
    /// Inspecting or reading the live file failed with an I/O error.
    Unreadable,
    /// The path resolved to a directory or non-regular file.
    UnsupportedFileKind,
    /// The file exceeded the bounded read cap.
    Oversized,
    /// A secondary diagnostic recording deterministic repair.
    Repaired,
    /// A secondary diagnostic recording an intentionally skipped repair.
    RepairSkipped,
}

/// Pure outcome of attempting to preserve original metadata before recovery.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub enum PreservationAttempt {
    /// No preservation was needed for this diagnostic.
    NotNeeded,
    /// The original path was moved into quarantine.
    Quarantined,
    /// The original bytes were copied into quarantine during move-fallback.
    CopiedToQuarantine,
    /// The original bytes were copied into quarantine while the original stayed in place.
    CopiedKeepingOriginal,
    /// The original path remained untouched in place.
    PreservedInPlace,
    /// Preservation was attempted and failed.
    Failed,
}

/// Whether recovery may move or copy the live metadata path into quarantine.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShouldQuarantine {
    /// Keep the live metadata path untouched.
    No,
    /// Move (or durably copy on fallback) the broken metadata into quarantine.
    Yes,
}

impl ShouldQuarantine {
    /// Return `true` when the problem enters quarantine.
    #[must_use]
    pub const fn is_yes(self) -> bool {
        matches!(self, Self::Yes)
    }
}

/// Whether callers may write default/replacement metadata over the original path.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReplacementPermission {
    /// Callers MUST NOT overwrite the original path.
    Forbidden,
    /// Callers may safely write replacement metadata.
    Allowed,
}

impl ReplacementPermission {
    /// Return `true` when replacement writes are permitted.
    #[must_use]
    pub const fn is_allowed(self) -> bool {
        matches!(self, Self::Allowed)
    }
}

/// Algebraic decision bundle returned by [`decide_recovery_action`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecoveryDisposition {
    /// Whether the problem enters quarantine.
    pub quarantine: ShouldQuarantine,
    /// Resulting load outcome when no caller repair overrides it.
    pub load_outcome: RecoveryLoadOutcome,
    /// Whether callers may replace the original metadata file.
    pub replacement: ReplacementPermission,
}

/// Classify an envelope version mismatch as older `UnsupportedVersion` or `FutureVersion`.
///
/// When `supported_max` is `None` (unknown/unparseable supported set), fail
/// conservatively as [`RecoveryProblemKind::FutureVersion`] so live bytes are
/// never quarantined or overwritten.
#[must_use]
pub const fn classify_version_problem(
    found_version: u64,
    supported_max: Option<u64>,
) -> RecoveryProblemKind {
    match supported_max {
        Some(max) if found_version <= max => RecoveryProblemKind::UnsupportedVersion,
        Some(_) | None => RecoveryProblemKind::FutureVersion,
    }
}

/// Decide quarantine eligibility, load outcome, and replacement permission.
///
/// `Unreadable`, `UnsupportedFileKind`, and `FutureVersion` NEVER quarantine and
/// ALWAYS forbid replacement regardless of preservation state. Structural
/// corruption (`Malformed`, `UnsupportedFormat`, older `UnsupportedVersion`,
/// `Oversized`) enters quarantine and allows replacement only when quarantine
/// succeeded by moving (`Quarantined`) or durable fallback copy
/// (`CopiedToQuarantine`).
#[must_use]
pub const fn decide_recovery_action(
    problem: RecoveryProblemKind,
    preservation: PreservationAttempt,
) -> RecoveryDisposition {
    match problem {
        RecoveryProblemKind::Unreadable
        | RecoveryProblemKind::UnsupportedFileKind
        | RecoveryProblemKind::FutureVersion
        | RecoveryProblemKind::RepairSkipped => RecoveryDisposition {
            quarantine: ShouldQuarantine::No,
            load_outcome: RecoveryLoadOutcome::PreservedDefault,
            replacement: ReplacementPermission::Forbidden,
        },
        RecoveryProblemKind::Malformed
        | RecoveryProblemKind::UnsupportedFormat
        | RecoveryProblemKind::UnsupportedVersion
        | RecoveryProblemKind::Oversized => {
            let (load_outcome, replacement) = match preservation {
                PreservationAttempt::Quarantined | PreservationAttempt::CopiedToQuarantine => (
                    RecoveryLoadOutcome::QuarantinedDefault,
                    ReplacementPermission::Allowed,
                ),
                PreservationAttempt::NotNeeded
                | PreservationAttempt::CopiedKeepingOriginal
                | PreservationAttempt::PreservedInPlace
                | PreservationAttempt::Failed => (
                    RecoveryLoadOutcome::PreservedDefault,
                    ReplacementPermission::Forbidden,
                ),
            };
            RecoveryDisposition {
                quarantine: ShouldQuarantine::Yes,
                load_outcome,
                replacement,
            }
        }
        RecoveryProblemKind::Repaired => {
            let replacement = match preservation {
                PreservationAttempt::NotNeeded
                | PreservationAttempt::Quarantined
                | PreservationAttempt::CopiedToQuarantine => ReplacementPermission::Allowed,
                PreservationAttempt::CopiedKeepingOriginal
                | PreservationAttempt::PreservedInPlace
                | PreservationAttempt::Failed => ReplacementPermission::Forbidden,
            };
            RecoveryDisposition {
                quarantine: ShouldQuarantine::No,
                load_outcome: RecoveryLoadOutcome::Partial,
                replacement,
            }
        }
    }
}
