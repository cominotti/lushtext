// SPDX-License-Identifier: GPL-3.0-or-later

//! Pure, `Arc`-free planning and staged-apply protocol policies (`M-5`, `M-6`, `M-10`).
//!
//! All decision cores in this module operate exclusively on `Copy` enums and
//! counters with zero heap allocation, zero `Arc`, and zero I/O, so Kani can
//! verify them exhaustively and both `plan` and `apply` drive them directly.

#[cfg(kani)]
mod kani_proofs;

/// Pure classification kind projected from `FormatClassification`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub enum ItemClassificationKind {
    /// Expected path is absent.
    Missing,
    /// Path holds the latest supported format.
    Current,
    /// Path holds a convertible older format.
    Upgradeable,
    /// Path was written by a newer LushText.
    FutureVersion,
    /// Path holds an older format without a converter.
    UnsupportedOld,
    /// Path could not be parsed or inspected.
    Damaged,
    /// Path cannot be safely preserved or replaced.
    UnsafeToReplace,
}

/// Dependency role of a metadata item for Start Fresh body pairing (`M-10`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub enum ItemDependencyRole {
    /// No cross-item pairing obligation.
    Independent,
    /// Session or draft manifest whose Start Fresh pairs all draft bodies.
    SessionOrDraftManifest,
    /// Plain draft body paired with Session/DraftManifest Start Fresh.
    DraftBody,
    /// Replace All undo manifest, entry, or stream entry whose Start Fresh pairs undo bodies.
    ReplaceUndoHeaderOrEntry,
    /// Plain Replace All undo body paired with ReplaceUndo* Start Fresh.
    ReplaceUndoBody,
    /// Replace All cleanup marker.
    ReplaceUndoCleanupMarker,
}

/// Pure action kind projected onto `FormatPlanAction`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub enum PlanActionKind {
    /// No command needed.
    NoAction,
    /// Deterministic upgrade path to latest.
    ConvertToLatest,
    /// Preserve and remove from active app data.
    StartFreshOnly,
    /// Surface diagnostic without exposing Convert.
    ReportOnly,
}

/// How tightly items in a plan group are coupled.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub enum FormatPlanGroupKind {
    /// Items may be preserved or converted independently.
    Independent,
    /// Items must all preserve and convert in memory before any group member is replaced.
    Guarded,
}

/// Whether current draft bodies must pair with a Start Fresh session/manifest move.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub enum DraftBodyPreservation {
    /// Session and draft manifest keep their active path.
    KeepActive,
    /// Session or draft manifest moves aside, so current draft bodies must pair with it.
    PreserveWithSession,
}

/// Whether current Replace All undo bodies must pair with a Start Fresh manifest/entry move.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub enum UndoBodyPreservation {
    /// Replace All manifest/entries keep their active path.
    KeepActive,
    /// Replace All manifest/entries move aside, so current undo bodies must pair with them.
    PreserveWithManifest,
}

/// Whether every convertible member in a group succeeded in-memory staging and validation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub enum GroupStagingStatus {
    /// At least one member failed in-memory conversion or validation.
    Incomplete,
    /// Every member succeeded in-memory conversion and envelope validation.
    AllConverted,
}

/// Whether one member's in-memory conversion and validation succeeded.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub enum ItemConversionStatus {
    /// Conversion or envelope validation failed for this item.
    Failed,
    /// Conversion and envelope validation succeeded for this item.
    Converted,
}

/// Decide the plan action for one item given its classification, dependency role,
/// and whether sibling Start Fresh triggers pair its raw bodies.
#[must_use]
pub const fn plan_item_action(
    classification: ItemClassificationKind,
    role: ItemDependencyRole,
    draft_bodies: DraftBodyPreservation,
    undo_bodies: UndoBodyPreservation,
) -> PlanActionKind {
    let base = match classification {
        ItemClassificationKind::Missing | ItemClassificationKind::Current => {
            PlanActionKind::NoAction
        }
        ItemClassificationKind::Upgradeable => PlanActionKind::ConvertToLatest,
        ItemClassificationKind::FutureVersion => PlanActionKind::StartFreshOnly,
        ItemClassificationKind::UnsupportedOld
        | ItemClassificationKind::Damaged
        | ItemClassificationKind::UnsafeToReplace => PlanActionKind::ReportOnly,
    };

    let paired_body = (matches!(draft_bodies, DraftBodyPreservation::PreserveWithSession)
        && matches!(role, ItemDependencyRole::DraftBody))
        || (matches!(undo_bodies, UndoBodyPreservation::PreserveWithManifest)
            && matches!(role, ItemDependencyRole::ReplaceUndoBody));
    if paired_body && matches!(classification, ItemClassificationKind::Current) {
        PlanActionKind::StartFreshOnly
    } else {
        base
    }
}

/// Whether a format plan represents a completely clean, warning-free state (`M-5`).
///
/// Any non-empty `diagnostic_count` prevents a clean status even when no file
/// items produced planned actions.
#[must_use]
pub const fn plan_is_clean(has_planned_actions: bool, diagnostic_count: usize) -> bool {
    !has_planned_actions && diagnostic_count == 0
}

/// Whether a plan group allows writing one member to disk after in-memory conversion (`M-10`).
///
/// For `Guarded` groups, ALL members must have succeeded in-memory conversion
/// and validation (`GroupStagingStatus::AllConverted`) before ANY disk
/// replacement write may occur. For `Independent` groups, each item depends
/// only on its own conversion result.
#[must_use]
pub const fn staged_group_write_allowed(
    group_kind: FormatPlanGroupKind,
    group_status: GroupStagingStatus,
    item_status: ItemConversionStatus,
) -> bool {
    let item_ok = matches!(item_status, ItemConversionStatus::Converted);
    match group_kind {
        FormatPlanGroupKind::Guarded => {
            matches!(group_status, GroupStagingStatus::AllConverted) && item_ok
        }
        FormatPlanGroupKind::Independent => item_ok,
    }
}

/// Whether an `apply` run keeps a durable backup manifest handle after backup finishes (`M-6`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BackupManifestRetention {
    /// Backup manifest was written durably and MUST remain attached to the returned outcome.
    Retained,
}

/// Outcome disposition of an `apply` command after backup manifest durability (`M-6`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StagedApplyDisposition {
    /// All items completed with zero failures; backup manifest retained.
    Succeeded { manifest: BackupManifestRetention },
    /// Some or all items failed conversion or disk replacement; outcome still
    /// returns `Ok(...)` with `converted_count`, `failures`, and backup manifest path.
    PartialOrFailed { manifest: BackupManifestRetention },
}

/// Decide the staged apply disposition after the backup manifest is durable (`M-6`).
///
/// Regardless of write failures (`failed_count > 0`), the backup manifest is
/// always retained and returned rather than discarded.
#[must_use]
pub const fn decide_staged_apply_disposition(
    manifest_written: bool,
    failed_count: usize,
) -> Option<StagedApplyDisposition> {
    if !manifest_written {
        return None;
    }
    if failed_count == 0 {
        Some(StagedApplyDisposition::Succeeded {
            manifest: BackupManifestRetention::Retained,
        })
    } else {
        Some(StagedApplyDisposition::PartialOrFailed {
            manifest: BackupManifestRetention::Retained,
        })
    }
}

/// Sequential state machine for Start Fresh check-copy-remove atomicity (`M-7`).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub enum StartFreshProtocolState {
    /// Initial state before `TargetWriteGuard`s are acquired.
    #[default]
    Initial,
    /// `TargetWriteGuard`s are held for all target items.
    GuardsHeld,
    /// Every item passed unchanged check and was copied to backup under guards.
    CopiedUnderGuards,
    /// Backup manifest is durable on disk; originals may be unlinked while guarded.
    ManifestDurable {
        /// Number of original items unlinked from active app data.
        removed_count: u8,
    },
    /// Guards released after finishing.
    Released {
        /// Number of original items unlinked before guard release.
        removed_count: u8,
    },
    /// An error or `ChangedAfterScan` aborted before completion.
    Aborted,
}

impl StartFreshProtocolState {
    /// Return `true` when target guards are currently held.
    #[cfg(kani)]
    #[must_use]
    pub const fn guards_held(self) -> bool {
        matches!(
            self,
            Self::GuardsHeld | Self::CopiedUnderGuards | Self::ManifestDurable { .. }
        )
    }

    /// Return `true` when all planned items have passed unchanged check and backup copy.
    #[must_use]
    pub const fn all_copied(self) -> bool {
        matches!(self, Self::CopiedUnderGuards | Self::ManifestDurable { .. })
    }

    /// Return `true` when the backup manifest is durable under held guards.
    #[cfg(kani)]
    #[must_use]
    pub const fn manifest_durable(self) -> bool {
        matches!(self, Self::ManifestDurable { .. })
    }

    /// Return `true` when the protocol aborted due to an error or concurrent edit.
    #[cfg(kani)]
    #[must_use]
    pub const fn is_aborted(self) -> bool {
        matches!(self, Self::Aborted)
    }

    /// Return the count of unlinked original items.
    #[cfg(any(kani, test, feature = "test-utils"))]
    #[must_use]
    pub const fn removed_count(self) -> u8 {
        match self {
            Self::ManifestDurable { removed_count } | Self::Released { removed_count } => {
                removed_count
            }
            Self::Initial | Self::GuardsHeld | Self::CopiedUnderGuards | Self::Aborted => 0,
        }
    }
}

/// Discrete steps in the Start Fresh protocol.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub enum StartFreshStep {
    /// Acquire `TargetWriteGuard`s across all targets.
    AcquireGuards,
    /// Check subsecond `FileTimestamp` + `FileIdentity` + `Bytes` and copy all items.
    CheckAndCopyAll { unchanged: bool },
    /// Write durable backup manifest.
    FinishManifest,
    /// Unlink one copied original while guards are still held.
    RemoveCopiedOriginal { still_unchanged: bool },
    /// Release `TargetWriteGuard`s on drop.
    ReleaseGuards,
}

/// Advance the Start Fresh protocol one step, refusing any unguarded or uncopied removal (`M-7`).
#[must_use]
pub const fn step_start_fresh_protocol(
    state: StartFreshProtocolState,
    step: StartFreshStep,
) -> StartFreshProtocolState {
    match step {
        StartFreshStep::AcquireGuards => match state {
            StartFreshProtocolState::Initial => StartFreshProtocolState::GuardsHeld,
            other => other,
        },
        StartFreshStep::CheckAndCopyAll { unchanged } => match state {
            StartFreshProtocolState::GuardsHeld if unchanged => {
                StartFreshProtocolState::CopiedUnderGuards
            }
            _ => StartFreshProtocolState::Aborted,
        },
        StartFreshStep::FinishManifest => match state {
            StartFreshProtocolState::CopiedUnderGuards => {
                StartFreshProtocolState::ManifestDurable { removed_count: 0 }
            }
            _ => StartFreshProtocolState::Aborted,
        },
        StartFreshStep::RemoveCopiedOriginal { still_unchanged } => match state {
            StartFreshProtocolState::ManifestDurable { removed_count } if still_unchanged => {
                StartFreshProtocolState::ManifestDurable {
                    removed_count: removed_count.saturating_add(1),
                }
            }
            _ => StartFreshProtocolState::Aborted,
        },
        StartFreshStep::ReleaseGuards => match state {
            StartFreshProtocolState::Aborted => StartFreshProtocolState::Aborted,
            StartFreshProtocolState::ManifestDurable { removed_count }
            | StartFreshProtocolState::Released { removed_count } => {
                StartFreshProtocolState::Released { removed_count }
            }
            StartFreshProtocolState::Initial
            | StartFreshProtocolState::GuardsHeld
            | StartFreshProtocolState::CopiedUnderGuards => {
                StartFreshProtocolState::Released { removed_count: 0 }
            }
        },
    }
}
