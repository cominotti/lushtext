// SPDX-License-Identifier: GPL-3.0-or-later

//! Format-upgrade conformance driver (`M-5`, `M-6`, `M-7`, `M-10`).
//!
//! Runs the real `format_upgrade` service against `backend_tap` I/O faults and
//! concurrent target writes, verifying every transition and outcome in lockstep
//! with the Kani-verified [`crate::persistence::format_upgrade::plan::policy`].
//!
//! Compiled only under `cfg(test)` and `test-utils`.

use std::path::Path;

use serde_json::json;

use crate::filesystem::backend_tap::{
    self as tap, ActionAt, Address, Injected, ProtocolKind, TapPlan,
};
use crate::filesystem::{WriteLabel, fixture, metadata as fs_metadata, write as fs_write};
use crate::persistence::format_upgrade::plan_policy::{
    BackupManifestRetention, FormatPlanGroupKind, GroupStagingStatus, ItemConversionStatus,
    StagedApplyDisposition, StartFreshProtocolState, StartFreshStep,
    decide_staged_apply_disposition, plan_is_clean, staged_group_write_allowed,
    step_start_fresh_protocol,
};
use crate::persistence::format_upgrade::{
    ConverterRegistry, FormatApplyError, FormatConverterError, FormatScanBounds,
    apply_plan_with_registry, build_plan_with_registry, scan_with_registry, start_fresh,
};
use crate::persistence::json_format::{
    KIND_DRAFT_MANIFEST, KIND_REPLACE_UNDO_STREAM_ENTRY, KIND_SAVED_SEARCHES, KIND_SESSION,
    KIND_WORKSPACE_STATE,
};

/// Typed divergence error returned by the format-upgrade conformance driver.
#[derive(Debug, thiserror::Error)]
pub enum FormatUpgradeConformanceError {
    /// Underlying format-apply command returned an unexpected top-level error.
    #[error("unexpected format-apply error: {0}")]
    Apply(#[from] FormatApplyError),
    /// Real service state diverged from `format_upgrade::plan::policy`.
    #[error("format-upgrade conformance divergence in {scenario}: {detail}")]
    PolicyDivergence {
        /// Conformance scenario name.
        scenario: &'static str,
        /// Specific mismatch detail.
        detail: String,
    },
}

/// Scenario selected for deterministic or property-driven conformance checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormatUpgradeConformanceScenario {
    /// `M-5`: unreadable/non-directory metadata root prevents clean status.
    BlockedDirectoryDiagnostics,
    /// `M-6`: mid-convert write fault preserves `converted_count`, `failures`, and `backup_manifest_path`.
    MidConvertWriteFault {
        /// `0`-based write run index to fail among the two independent v0 files.
        fail_first_write: bool,
    },
    /// `M-10`: `Guarded` group conversion error blocks every disk write in the group.
    GuardedGroupConversionFailure {
        /// Number of `ReplaceUndoStreamEntry` files in the guarded group (`2..=4`).
        group_len: usize,
        /// `0`-based member index that fails conversion.
        fail_index: usize,
    },
    /// `M-7`: `Start Fresh` holds `TargetWriteGuard` and rejects concurrent same-size atomic edits.
    StartFreshConcurrentTargetGuardAndIdentity,
}

fn convert_ws_v0(_bytes: &[u8]) -> Result<Vec<u8>, FormatConverterError> {
    Ok(serde_json::to_vec_pretty(&json!({
        "kind": KIND_WORKSPACE_STATE,
        "version": 1,
        "data": {"current_scope": {"kind": "all"}, "workspaces": []}
    }))?)
}

fn convert_saved_v0(_bytes: &[u8]) -> Result<Vec<u8>, FormatConverterError> {
    Ok(serde_json::to_vec_pretty(&json!({
        "kind": KIND_SAVED_SEARCHES,
        "version": 1,
        "data": []
    }))?)
}

fn convert_stream_entry_v0(bytes: &[u8]) -> Result<Vec<u8>, FormatConverterError> {
    let value: serde_json::Value = serde_json::from_slice(bytes)?;
    if value["data"]["fail"].as_bool() == Some(true) {
        return Err(std::io::Error::other("injected group conversion error").into());
    }
    Ok(serde_json::to_vec_pretty(&json!({
        "kind": KIND_REPLACE_UNDO_STREAM_ENTRY,
        "version": 1,
        "data": value["data"]
    }))?)
}

fn convert_session_v0(_bytes: &[u8]) -> Result<Vec<u8>, FormatConverterError> {
    Ok(serde_json::to_vec_pretty(&json!({
        "kind": KIND_SESSION,
        "version": 1,
        "data": {"tabs": []}
    }))?)
}

fn fail_draft_manifest_v0(_bytes: &[u8]) -> Result<Vec<u8>, FormatConverterError> {
    Err(std::io::Error::other("injected draft manifest error").into())
}

/// Run one format-upgrade conformance scenario inside `root`.
///
/// # Errors
///
/// Returns [`FormatUpgradeConformanceError`] on any policy mismatch.
pub fn check_format_upgrade_case(
    root: &Path,
    scenario: FormatUpgradeConformanceScenario,
    tag: &str,
) -> Result<(), FormatUpgradeConformanceError> {
    let data_dir = root.join("data");
    fixture::create_dir_all(&data_dir);
    match scenario {
        FormatUpgradeConformanceScenario::BlockedDirectoryDiagnostics => {
            check_blocked_directory(&data_dir)
        }
        FormatUpgradeConformanceScenario::MidConvertWriteFault { fail_first_write } => {
            check_mid_convert_fault(&data_dir, fail_first_write)
        }
        FormatUpgradeConformanceScenario::GuardedGroupConversionFailure {
            group_len,
            fail_index,
        } => check_guarded_group_failure(&data_dir, group_len, fail_index),
        FormatUpgradeConformanceScenario::StartFreshConcurrentTargetGuardAndIdentity => {
            check_start_fresh_guard_and_identity(&data_dir, tag)
        }
    }
}

fn check_blocked_directory(data_dir: &Path) -> Result<(), FormatUpgradeConformanceError> {
    fixture::write_text(&data_dir.join("bookmarks"), "blocked directory");
    let registry = ConverterRegistry::production();
    let inventory = scan_with_registry(data_dir, FormatScanBounds::default(), &registry);
    let plan = build_plan_with_registry(&inventory, &registry);
    let expected_clean = plan_is_clean(plan.has_planned_actions(), plan.diagnostics.len());
    if plan.diagnostics.is_empty() || plan.is_clean() != expected_clean || plan.is_clean() {
        return Err(FormatUpgradeConformanceError::PolicyDivergence {
            scenario: "BlockedDirectoryDiagnostics",
            detail: format!(
                "diagnostics={} is_clean={} expected={expected_clean}",
                plan.diagnostics.len(),
                plan.is_clean()
            ),
        });
    }
    Ok(())
}

fn check_mid_convert_fault(
    data_dir: &Path,
    fail_first_write: bool,
) -> Result<(), FormatUpgradeConformanceError> {
    fixture::write_text(
        &data_dir.join("workspaces.json"),
        &serde_json::to_string_pretty(
            &json!({"kind": KIND_WORKSPACE_STATE, "version": 0, "data": {}}),
        )
        .expect("json"),
    );
    fixture::write_text(
        &data_dir.join("saved-searches.json"),
        &serde_json::to_string_pretty(
            &json!({"kind": KIND_SAVED_SEARCHES, "version": 0, "data": []}),
        )
        .expect("json"),
    );
    let registry = ConverterRegistry::production()
        .with_converter(KIND_WORKSPACE_STATE, 0, 1, convert_ws_v0)
        .with_converter(KIND_SAVED_SEARCHES, 0, 1, convert_saved_v0);
    let inventory = scan_with_registry(data_dir, FormatScanBounds::default(), &registry);
    let plan = build_plan_with_registry(&inventory, &registry);

    // runs 0,1 = backup copies; run 2 = manifest; run 3 = workspaces; run 4 = saved-searches.
    let fail_run = if fail_first_write { 3 } else { 4 };
    let tap_plan = TapPlan::record().inject(
        Address::Protocol {
            kind: ProtocolKind::Write,
            run: fail_run,
            ordinal: 0,
            call: 0,
        },
        Injected::Kind(std::io::ErrorKind::Other, "EIO"),
    );
    let guard = tap::install(tap_plan);
    let outcome = apply_plan_with_registry(data_dir, &plan, &registry)?;
    let _trace = guard.finish();

    let expected = decide_staged_apply_disposition(true, outcome.failures.len());
    if expected
        != Some(StagedApplyDisposition::PartialOrFailed {
            manifest: BackupManifestRetention::Retained,
        })
        || outcome.converted_count() != 1
        || outcome.failures.len() != 1
    {
        return Err(FormatUpgradeConformanceError::PolicyDivergence {
            scenario: "MidConvertWriteFault",
            detail: format!(
                "converted={} failures={} expected={expected:?}",
                outcome.converted_count(),
                outcome.failures.len()
            ),
        });
    }
    let Some(manifest_rel) = outcome.backup_manifest_path.as_ref() else {
        return Err(FormatUpgradeConformanceError::PolicyDivergence {
            scenario: "MidConvertWriteFault",
            detail: "missing backup_manifest_path on partial Convert outcome".to_string(),
        });
    };
    if !fs_metadata::exists(&manifest_rel.absolute(data_dir)) {
        return Err(FormatUpgradeConformanceError::PolicyDivergence {
            scenario: "MidConvertWriteFault",
            detail: format!(
                "backup manifest does not exist at {}",
                manifest_rel.display()
            ),
        });
    }
    Ok(())
}

fn check_guarded_group_failure(
    data_dir: &Path,
    group_len: usize,
    fail_index: usize,
) -> Result<(), FormatUpgradeConformanceError> {
    let count = group_len.clamp(2, 4);
    let fail_idx = fail_index % count;
    let journal = data_dir.join("replace-backup-journal");
    fixture::create_dir_all(&journal);

    for idx in 0..count {
        let entry_path = journal.join(format!("entry-{idx}.json"));
        fixture::write_text(
            &entry_path,
            &serde_json::to_string_pretty(&json!({
                "kind": KIND_REPLACE_UNDO_STREAM_ENTRY,
                "version": 0,
                "data": {"fail": idx == fail_idx}
            }))
            .expect("json"),
        );
    }

    let registry = ConverterRegistry::production().with_converter(
        KIND_REPLACE_UNDO_STREAM_ENTRY,
        0,
        1,
        convert_stream_entry_v0,
    );
    let inventory = scan_with_registry(data_dir, FormatScanBounds::default(), &registry);
    let plan = build_plan_with_registry(&inventory, &registry);
    let outcome = apply_plan_with_registry(data_dir, &plan, &registry)?;

    let allowed = staged_group_write_allowed(
        FormatPlanGroupKind::Guarded,
        GroupStagingStatus::Incomplete,
        ItemConversionStatus::Converted,
    );
    if allowed || outcome.converted_count() != 0 || outcome.failures.len() != 1 {
        return Err(FormatUpgradeConformanceError::PolicyDivergence {
            scenario: "GuardedGroupConversionFailure",
            detail: format!(
                "allowed={allowed} converted={} failures={}",
                outcome.converted_count(),
                outcome.failures.len()
            ),
        });
    }
    for idx in 0..count {
        let content = fixture::read_text(&journal.join(format!("entry-{idx}.json")));
        if !content.contains(r#""version": 0"#) {
            return Err(FormatUpgradeConformanceError::PolicyDivergence {
                scenario: "GuardedGroupConversionFailure",
                detail: format!("guarded member entry-{idx}.json was partially modified"),
            });
        }
    }
    if outcome.backup_manifest_path.is_none() {
        return Err(FormatUpgradeConformanceError::PolicyDivergence {
            scenario: "GuardedGroupConversionFailure",
            detail: "missing backup_manifest_path after guarded conversion failure".to_string(),
        });
    }

    // Also verify cross-kind dependent batching (`Session` + `DraftManifest`).
    let cross_dir = data_dir.join("cross-kind");
    let cross_drafts = cross_dir.join("drafts");
    fixture::create_dir_all(&cross_drafts);
    let session_path = cross_dir.join("session.json");
    let manifest_path = cross_drafts.join("manifest.json");
    fixture::write_text(
        &session_path,
        &serde_json::to_string_pretty(
            &json!({"kind": KIND_SESSION, "version": 0, "data": {"tabs": []}}),
        )
        .expect("json"),
    );
    fixture::write_text(
        &manifest_path,
        &serde_json::to_string_pretty(
            &json!({"kind": KIND_DRAFT_MANIFEST, "version": 0, "data": {"drafts": []}}),
        )
        .expect("json"),
    );
    let cross_registry = ConverterRegistry::production()
        .with_converter(KIND_SESSION, 0, 1, convert_session_v0)
        .with_converter(KIND_DRAFT_MANIFEST, 0, 1, fail_draft_manifest_v0);
    let cross_inventory =
        scan_with_registry(&cross_dir, FormatScanBounds::default(), &cross_registry);
    let cross_plan = build_plan_with_registry(&cross_inventory, &cross_registry);
    let cross_outcome = apply_plan_with_registry(&cross_dir, &cross_plan, &cross_registry)?;
    if cross_outcome.converted_count() != 0
        || cross_outcome.failures.len() != 1
        || !fixture::read_text(&session_path).contains(r#""version": 0"#)
        || !fixture::read_text(&manifest_path).contains(r#""version": 0"#)
    {
        return Err(FormatUpgradeConformanceError::PolicyDivergence {
            scenario: "GuardedGroupConversionFailure",
            detail: format!(
                "cross-kind guarded failure leaked partial write: converted={} failures={}",
                cross_outcome.converted_count(),
                cross_outcome.failures.len()
            ),
        });
    }
    Ok(())
}

fn check_start_fresh_guard_and_identity(
    data_dir: &Path,
    tag: &str,
) -> Result<(), FormatUpgradeConformanceError> {
    let clean_tag: String = tag
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(8)
        .collect();
    let initial_tag = format!("a{clean_tag:0<8}");
    let replaced_tag = format!("b{clean_tag:0<8}");

    let session_path = data_dir.join("session.json");
    let make_session = |label: &str| {
        serde_json::to_vec_pretty(&json!({
            "kind": KIND_SESSION,
            "version": 2,
            "data": {"tag": label}
        }))
        .expect("json")
    };
    fixture::write_bytes(&session_path, make_session(&initial_tag));

    let registry = ConverterRegistry::production();
    let inventory = scan_with_registry(data_dir, FormatScanBounds::default(), &registry);
    let plan = build_plan_with_registry(&inventory, &registry);

    // Phase A: same-size concurrent atomic replace after scan must be rejected by Start Fresh
    // matching `step_start_fresh_protocol` (aborted with 0 removals).
    fs_write::atomic_replace(
        &session_path,
        WriteLabel::JSON,
        &make_session(&replaced_tag),
    )
    .expect("concurrent replace");
    let mut model = StartFreshProtocolState::default();
    model = step_start_fresh_protocol(model, StartFreshStep::AcquireGuards);
    model = step_start_fresh_protocol(model, StartFreshStep::CheckAndCopyAll { unchanged: false });
    let aborted_outcome = start_fresh(data_dir, &plan)?;
    if aborted_outcome.start_fresh_count() != usize::from(model.removed_count())
        || !fs_metadata::exists(&session_path)
    {
        return Err(FormatUpgradeConformanceError::PolicyDivergence {
            scenario: "StartFreshConcurrentTargetGuardAndIdentity",
            detail: "Start Fresh removed concurrently replaced file".to_string(),
        });
    }

    // Phase B: fresh scan with TargetWriteGuard contention check across copy -> manifest -> remove.
    let inventory2 = scan_with_registry(data_dir, FormatScanBounds::default(), &registry);
    let plan2 = build_plan_with_registry(&inventory2, &registry);
    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let (proceed_tx, proceed_rx) = std::sync::mpsc::channel();
    let data_dir_thread = data_dir.to_path_buf();
    let runner = std::thread::spawn(move || {
        let tap_plan = TapPlan::record().before_action(
            ActionAt::Ordinal {
                kind: ProtocolKind::Write,
                run: 1,
                ordinal: 0,
            },
            move || {
                let _ = entered_tx.send(());
                let _ = proceed_rx.recv();
            },
        );
        let guard = tap::install(tap_plan);
        let outcome = start_fresh(&data_dir_thread, &plan2);
        let _trace = guard.finish();
        outcome
    });

    entered_rx.recv().expect("entered start_fresh");
    let (writer_tx, writer_rx) = std::sync::mpsc::channel();
    let writer = std::thread::spawn(move || {
        let _guard = fs_write::TargetWriteGuard::acquire(&session_path).expect("target guard");
        let _ = writer_tx.send(());
    });
    let writer_blocked = writer_rx
        .recv_timeout(std::time::Duration::from_millis(80))
        .is_err();
    let _ = proceed_tx.send(());
    writer.join().expect("writer join");
    let outcome2 = runner.join().expect("runner join")?;
    if !writer_blocked || !outcome2.is_success() || outcome2.start_fresh_count() != 1 {
        return Err(FormatUpgradeConformanceError::PolicyDivergence {
            scenario: "StartFreshConcurrentTargetGuardAndIdentity",
            detail: format!(
                "writer_blocked={writer_blocked} start_fresh_count={}",
                outcome2.start_fresh_count()
            ),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn deterministic_format_upgrade_conformance_scenarios_pass() {
        let scenarios = [
            FormatUpgradeConformanceScenario::BlockedDirectoryDiagnostics,
            FormatUpgradeConformanceScenario::MidConvertWriteFault {
                fail_first_write: true,
            },
            FormatUpgradeConformanceScenario::MidConvertWriteFault {
                fail_first_write: false,
            },
            FormatUpgradeConformanceScenario::GuardedGroupConversionFailure {
                group_len: 2,
                fail_index: 0,
            },
            FormatUpgradeConformanceScenario::GuardedGroupConversionFailure {
                group_len: 3,
                fail_index: 2,
            },
            FormatUpgradeConformanceScenario::StartFreshConcurrentTargetGuardAndIdentity,
        ];
        for scenario in scenarios {
            let dir = TempDir::new().expect("temp dir");
            check_format_upgrade_case(dir.path(), scenario, "det")
                .unwrap_or_else(|error| panic!("failed {scenario:?}: {error}"));
        }
    }
}
