// SPDX-License-Identifier: GPL-3.0-or-later

//! Replace All lockstep conformance over generated scripts
//! (`extend-shell-conformance-replace-and-history` D2).
//!
//! Each generated script drives `apply_replacements_with`, `undo_replacements`,
//! `search_backup::shrink_journal_to`, `search_backup::load_recovering`, and
//! `search_backup::delete` under `backend_tap` faults, external target edits,
//! and simulated crashes, replaying every recorded `TapTrace` through
//! `ReplaceFileProtocol`, `ReplaceUndoProtocol`, `shrink_step`, and
//! `replace/protocol/env_model.rs`.

use lushtext_services::instrumentation::conformance::replace_shell::{
    CleanupTarget, ExternalEditKind, REPLACE_FILES, ReplaceFault, ReplaceIndexedOp,
    ReplaceReachCounts, check_replace_indexed_script,
};
use proptest::prelude::*;
use proptest::strategy::ValueTree;
use proptest::test_runner::{
    Config as ProptestConfig, RngAlgorithm, TestCaseError, TestRng, TestRunner,
};

use crate::support;

const DEFAULT_MAX_OPS: usize = 10;
const DEEP_MAX_OPS: usize = 20;

fn replace_conformance_config() -> ProptestConfig {
    let base = support::property_config();
    ProptestConfig {
        max_shrink_iters: 256,
        max_shrink_time: 45_000,
        ..base
    }
}

fn configured_max_ops() -> usize {
    if support::property_config().cases > support::DEFAULT_PROPERTY_CASES {
        DEEP_MAX_OPS
    } else {
        DEFAULT_MAX_OPS
    }
}

fn replace_fault_strategy() -> impl Strategy<Value = ReplaceFault> {
    prop_oneof![
        8 => Just(ReplaceFault::None),
        2 => (0usize..36).prop_map(ReplaceFault::ScopeWide),
        2 => Just(ReplaceFault::WriteSyncDir),
        1 => Just(ReplaceFault::WriteRename),
        1 => Just(ReplaceFault::RemoveEntryFile(CleanupTarget::ReplaceFile)),
        1 => Just(ReplaceFault::RemoveBodyFile(CleanupTarget::ReplaceFile)),
        1 => Just(ReplaceFault::RemoveEntryFile(CleanupTarget::ReplaceUndo)),
        1 => Just(ReplaceFault::RemoveBodyFile(CleanupTarget::ReplaceUndo)),
        1 => Just(ReplaceFault::RemoveEntryFile(CleanupTarget::Shrink)),
        1 => Just(ReplaceFault::RemoveBodyFile(CleanupTarget::Shrink)),
    ]
}

fn external_edit_kind_strategy() -> impl Strategy<Value = ExternalEditKind> {
    prop_oneof![
        1 => Just(ExternalEditKind::RewriteWithToken),
        4 => Just(ExternalEditKind::RewriteDiverged),
        1 => Just(ExternalEditKind::DeleteFile),
    ]
}

fn replace_indexed_op_strategy() -> impl Strategy<Value = ReplaceIndexedOp> {
    (
        any::<usize>(),
        1u8..8,
        0usize..REPLACE_FILES,
        prop::option::weighted(0.15, 0usize..REPLACE_FILES),
        prop::bool::weighted(0.12),
        prop::option::weighted(0.12, 0usize..REPLACE_FILES),
        0u8..8,
        external_edit_kind_strategy(),
        any::<bool>(),
        any::<bool>(),
        replace_fault_strategy(),
    )
        .prop_map(
            |(
                op_index,
                file_mask,
                file_slot,
                cancel_after_nth_write,
                modify_before_pass_b,
                unchanged_slot,
                keep_mask,
                edit_kind,
                reload_from_disk,
                prior_launch,
                fault,
            )| ReplaceIndexedOp {
                op_index,
                file_mask,
                file_slot,
                cancel_after_nth_write,
                modify_before_pass_b,
                unchanged_slot,
                keep_mask,
                edit_kind,
                reload_from_disk,
                prior_launch,
                fault,
            },
        )
}

fn replace_script_strategy(max_ops: usize) -> impl Strategy<Value = Vec<ReplaceIndexedOp>> {
    let min_long = 6.min(max_ops);
    prop_oneof![
        1 => prop::collection::vec(replace_indexed_op_strategy(), 1..=max_ops),
        3 => prop::collection::vec(replace_indexed_op_strategy(), min_long..=max_ops),
    ]
}

proptest! {
    #![proptest_config(replace_conformance_config())]

    /// Every generated Replace All script with faults, external edits, and
    /// simulated crashes runs in lockstep with `ReplaceFileProtocol`,
    /// `ReplaceUndoProtocol`, `shrink_step`, and `env_model`.
    #[test]
    fn generated_replace_scripts_conform_to_protocol_model(
        ops in replace_script_strategy(configured_max_ops())
    ) {
        let root = tempfile::tempdir().expect("tempdir");
        check_replace_indexed_script(root.path(), &ops)
            .map_err(|error| TestCaseError::fail(error.to_string()))?;
    }
}

/// Deterministic reach check over the fixed ChaCha seed: verifies that the
/// enabled-indexed Replace All generator reaches apply, cancel/rollback, undo
/// (restored, diverged, rearmed), shrink, reload, crash, and fault injections
/// within the default 64-case budget.
#[test]
fn replace_conformance_strategy_reaches_every_protocol_stage() {
    let strategy = replace_script_strategy(DEFAULT_MAX_OPS);
    let config = ProptestConfig {
        cases: support::DEFAULT_PROPERTY_CASES,
        ..replace_conformance_config()
    };
    let mut runner =
        TestRunner::new_with_rng(config, TestRng::deterministic_rng(RngAlgorithm::ChaCha));
    let mut totals = ReplaceReachCounts::default();

    for _ in 0..support::DEFAULT_PROPERTY_CASES {
        let tree = strategy
            .new_tree(&mut runner)
            .expect("generate replace script for reach check");
        let ops = tree.current();
        let root = tempfile::tempdir().expect("tempdir");
        let counts = check_replace_indexed_script(root.path(), &ops)
            .expect("reach script should conform to replace protocol model");
        totals.add_assign(&counts);
    }

    assert!(totals.apply_runs >= 64, "apply_runs={}", totals.apply_runs);
    assert!(
        totals.apply_replaced >= 40,
        "apply_replaced={}",
        totals.apply_replaced
    );
    assert!(
        totals.apply_cancelled >= 5,
        "apply_cancelled={}",
        totals.apply_cancelled
    );
    assert!(
        totals.undo_restored >= 20,
        "undo_restored={}",
        totals.undo_restored
    );
    assert!(
        totals.undo_diverged >= 5,
        "undo_diverged={}",
        totals.undo_diverged
    );
    assert!(
        totals.shrink_runs >= 10,
        "shrink_runs={}",
        totals.shrink_runs
    );
    assert!(totals.crashes >= 20, "crashes={}", totals.crashes);
    assert!(
        totals.faults_injected >= 15,
        "faults_injected={}",
        totals.faults_injected
    );
}
