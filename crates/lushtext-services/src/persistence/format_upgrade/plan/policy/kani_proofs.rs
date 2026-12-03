// SPDX-License-Identifier: GPL-3.0-or-later

//! Kani proofs for `format_upgrade::plan::policy` (`M-5`, `M-6`, `M-7`, `M-10`).
//!
//! Compiled only under `cfg(kani)`.

use super::{
    BackupManifestRetention, DraftBodyPreservation, FormatPlanGroupKind, GroupStagingStatus,
    ItemClassificationKind, ItemConversionStatus, ItemDependencyRole, PlanActionKind,
    StagedApplyDisposition, StartFreshProtocolState, StartFreshStep, UndoBodyPreservation,
    decide_staged_apply_disposition, plan_is_clean, plan_item_action, staged_group_write_allowed,
    step_start_fresh_protocol,
};

#[kani::proof]
fn plan_policy_enforces_diagnostics_future_version_and_body_pairing() {
    let class: ItemClassificationKind = kani::any();
    let role: ItemDependencyRole = kani::any();
    let draft_bodies: DraftBodyPreservation = kani::any();
    let undo_bodies: UndoBodyPreservation = kani::any();
    let has_actions: bool = kani::any();
    let diagnostic_count: usize = kani::any();

    let action = plan_item_action(class, role, draft_bodies, undo_bodies);

    // FutureVersion NEVER offers ConvertToLatest.
    if class == ItemClassificationKind::FutureVersion {
        assert_eq!(action, PlanActionKind::StartFreshOnly);
        assert_ne!(action, PlanActionKind::ConvertToLatest);
    }

    // StartFreshOnly on Session/DraftManifest pairs current DraftBody; ReplaceUndo* pairs ReplaceUndoBody.
    if class == ItemClassificationKind::Current {
        let paired_body = (draft_bodies == DraftBodyPreservation::PreserveWithSession
            && role == ItemDependencyRole::DraftBody)
            || (undo_bodies == UndoBodyPreservation::PreserveWithManifest
                && role == ItemDependencyRole::ReplaceUndoBody);
        if paired_body {
            assert_eq!(action, PlanActionKind::StartFreshOnly);
        } else {
            assert_eq!(action, PlanActionKind::NoAction);
        }
    }

    // Non-empty diagnostics NEVER report a clean plan.
    let clean = plan_is_clean(has_actions, diagnostic_count);
    if diagnostic_count > 0 || has_actions {
        assert!(!clean);
    } else {
        assert!(clean);
    }

    kani::cover!(action == PlanActionKind::ConvertToLatest);
    kani::cover!(action == PlanActionKind::StartFreshOnly);
    kani::cover!(action == PlanActionKind::ReportOnly);
    kani::cover!(class == ItemClassificationKind::Current && action == PlanActionKind::NoAction);
    kani::cover!(clean);
    kani::cover!(!clean && diagnostic_count > 0);
}

#[kani::proof]
fn staged_guarded_apply_blocks_partial_group_writes_and_retains_backup_manifest() {
    let group_kind: FormatPlanGroupKind = kani::any();
    let group_status: GroupStagingStatus = kani::any();
    let item_status: ItemConversionStatus = kani::any();

    let write_allowed = staged_group_write_allowed(group_kind, group_status, item_status);
    if group_kind == FormatPlanGroupKind::Guarded
        && group_status != GroupStagingStatus::AllConverted
    {
        assert!(!write_allowed);
    }
    if item_status != ItemConversionStatus::Converted {
        assert!(!write_allowed);
    }

    let failed_count: usize = kani::any();
    let disposition = decide_staged_apply_disposition(true, failed_count);
    match disposition {
        Some(StagedApplyDisposition::Succeeded { manifest }) => {
            assert_eq!(failed_count, 0);
            assert_eq!(manifest, BackupManifestRetention::Retained);
        }
        Some(StagedApplyDisposition::PartialOrFailed { manifest }) => {
            assert!(failed_count > 0);
            assert_eq!(manifest, BackupManifestRetention::Retained);
        }
        None => unreachable!("manifest_written = true always returns Some"),
    }

    kani::cover!(group_kind == FormatPlanGroupKind::Guarded && !write_allowed);
    kani::cover!(group_kind == FormatPlanGroupKind::Guarded && write_allowed);
    kani::cover!(matches!(
        disposition,
        Some(StagedApplyDisposition::PartialOrFailed { .. })
    ));
}

#[kani::proof]
#[kani::unwind(7)]
fn start_fresh_protocol_never_removes_without_guards_backup_and_unchanged_facts() {
    let mut state = StartFreshProtocolState::default();
    let steps: [StartFreshStep; 5] = [
        kani::any(),
        kani::any(),
        kani::any(),
        kani::any(),
        kani::any(),
    ];

    for step in steps {
        let prev_removed = state.removed_count();
        let pre_ok = state.guards_held()
            && state.all_copied()
            && state.manifest_durable()
            && !state.is_aborted();
        state = step_start_fresh_protocol(state, step);
        if matches!(step, StartFreshStep::CheckAndCopyAll { unchanged: false }) {
            assert!(state.is_aborted());
        }
        if state.removed_count() > prev_removed {
            assert!(pre_ok);
            assert!(matches!(
                step,
                StartFreshStep::RemoveCopiedOriginal {
                    still_unchanged: true
                }
            ));
        }
    }

    kani::cover!(state.removed_count() > 0);
    kani::cover!(state.is_aborted() && state.removed_count() == 0);
}
